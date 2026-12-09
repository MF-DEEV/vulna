use std::{
    convert::Infallible,
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use http::{Request, Response};
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::{conn::auto, graceful::GracefulShutdown},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{Notify, mpsc, watch},
};
use tower::{Service, ServiceExt};
use tracing::{debug, warn};
use vulna_core::{
    AppliedModule, BoxError, ConnectionFate, ConnectionState, OfflineReset, ProxyBody,
};

use crate::forward::{ClientAddr, GoingOffline};

/// How long in-flight connections may keep running after shutdown is requested.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a connection that opens while the network is offline may take to
/// send its first bytes before it is reset anyway.
const FIRST_BYTES_WAIT: Duration = Duration::from_secs(1);
/// The longest a Drop rule holds a connection. hyper doesn't read a held
/// connection, so a client that pipelines and leaves would otherwise keep it
/// open until shutdown.
const HANG_LIMIT: Duration = Duration::from_secs(10 * 60);

/// The rule that takes the whole network down, while there is one.
pub type OfflineRule = watch::Receiver<Option<AppliedModule>>;

/// Told about each connection reset because the network is down.
pub type OnReset = Arc<dyn Fn(ConnectionState, &AppliedModule) + Send + Sync>;

/// Takes the whole network down while `offline` holds a rule: connections are
/// reset as they open, and open ones are reset when it gets one.
pub struct Gate {
    pub offline: OfflineRule,
    pub on_reset: OnReset,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate")
            .field("offline", &*self.offline.borrow())
            .finish_non_exhaustive()
    }
}

/// Accepts connections on `listener` (HTTP/1.1 and h2c) until `shutdown` resolves,
/// then drains open connections.
pub async fn serve<S>(
    listener: TcpListener,
    service: S,
    gate: Gate,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()>
where
    S: Service<Request<Incoming>, Response = Response<ProxyBody>, Error = Infallible>
        + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    let builder = auto::Builder::new(TokioExecutor::new());
    let graceful = GracefulShutdown::new();
    // Held connections let go when shutdown starts, instead of running out
    // the drain timeout.
    let (stopping, stop) = tokio::sync::watch::channel(false);
    let mut shutdown = std::pin::pin!(shutdown);
    // Connections that opened while the network was down and found it back
    // up by the time they sent something.
    let (readmit, mut readmitted) = mpsc::unbounded_channel::<(TcpStream, SocketAddr)>();

    loop {
        let (stream, remote) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(pair) => pair,
                Err(err) => {
                    // Usually EMFILE; back off instead of spinning.
                    warn!(error = %err, "accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
            Some(pair) = readmitted.recv() => pair,
            () = &mut shutdown => break,
        };
        if gate.offline.borrow().is_some() {
            tokio::spawn(turn_away(
                stream,
                remote,
                gate.offline.clone(),
                Arc::clone(&gate.on_reset),
                readmit.clone(),
            ));
            continue;
        }
        if let Err(err) = stream.set_nodelay(true) {
            debug!(error = %err, "set_nodelay failed");
        }

        let service = service.clone();
        let stop = stop.clone();
        let reset = OfflineReset::default();
        let kill = Arc::new(Notify::new());
        let io = Resettable {
            inner: stream,
            reset: reset.clone(),
        };
        let going_offline = GoingOffline {
            offline: gate.offline.clone(),
            reset: reset.clone(),
            on_reset: Arc::clone(&gate.on_reset),
        };
        let connection_kill = Arc::clone(&kill);
        let hyper_service = hyper::service::service_fn(move |mut req: Request<Incoming>| {
            req.extensions_mut().insert(ClientAddr(remote));
            req.extensions_mut().insert(going_offline.reset.clone());
            req.extensions_mut().insert(going_offline.clone());
            let call = service.clone().oneshot(req);
            let mut stop = stop.clone();
            let kill = Arc::clone(&connection_kill);
            async move {
                let Ok(res) = call.await;
                carry_out(res, &kill, &mut stop).await
            }
        });
        let conn = builder
            .serve_connection_with_upgrades(TokioIo::new(io), hyper_service)
            .into_owned();
        let conn = graceful.watch(conn);
        tokio::spawn(watch_connection(
            conn,
            remote,
            kill,
            GoingOffline {
                offline: gate.offline.clone(),
                reset,
                on_reset: Arc::clone(&gate.on_reset),
            },
        ));
    }

    drop(listener);
    let _ = stopping.send(true);
    tokio::select! {
        () = graceful.shutdown() => {}
        () = tokio::time::sleep(DRAIN_TIMEOUT) => debug!("drain timeout elapsed"),
    }
    Ok(())
}

/// Resets a connection that opened while the network was down, once it has
/// sent its first bytes, or hands it back to be served if the network came
/// back meanwhile.
async fn turn_away(
    stream: TcpStream,
    remote: SocketAddr,
    offline: OfflineRule,
    on_reset: OnReset,
    readmit: mpsc::UnboundedSender<(TcpStream, SocketAddr)>,
) {
    // A reset that lands while the client is still setting up the socket
    // trips some clients up (Node's fetch throws EINVAL from a socket option
    // call); once it has written, it gets the reset.
    let _ = tokio::time::timeout(FIRST_BYTES_WAIT, stream.peek(&mut [0; 1])).await;
    let Some(rule) = offline.borrow().clone() else {
        // The accept loop is gone only during shutdown, which drops it anyway.
        let _ = readmit.send((stream, remote));
        return;
    };
    // With no linger, closing sends a reset instead of a FIN.
    if let Err(err) = stream.set_zero_linger() {
        debug!(error = %err, "set_zero_linger failed");
    }
    drop(stream);
    on_reset(ConnectionState::New, &rule);
}

/// Sends `res`, or does what its [`ConnectionFate`] says instead.
async fn carry_out(
    res: Response<ProxyBody>,
    kill: &Notify,
    stop: &mut watch::Receiver<bool>,
) -> Result<Response<ProxyBody>, Dropped> {
    match res.extensions().get::<ConnectionFate>() {
        None => Ok(res),
        // The whole connection goes, HTTP/2 streams included. The Offline
        // layer has marked it, so dropping the socket sends a TCP reset.
        Some(ConnectionFate::Reset) => {
            kill.notify_one();
            Err(Dropped)
        }
        // When the service fails, hyper drops an HTTP/1 connection without
        // writing a response; on HTTP/2 it resets the stream.
        Some(ConnectionFate::Close) => Err(Dropped),
        // Held until the client gives up, Vulna shuts down or `HANG_LIMIT`
        // passes.
        Some(ConnectionFate::Hang) => {
            let _ = tokio::time::timeout(HANG_LIMIT, stop.wait_for(|stopping| *stopping)).await;
            Err(Dropped)
        }
    }
}

/// Runs `conn` until it ends, a request on it resets it (`kill`), or the
/// network goes offline. Dropping it drops the socket, which then resets.
async fn watch_connection<C>(conn: C, remote: SocketAddr, kill: Arc<Notify>, offline: GoingOffline)
where
    C: Future<Output = Result<(), BoxError>>,
{
    tokio::select! {
        result = conn => {
            if let Err(err) = result {
                debug!(client = %remote, error = %err, "connection closed with error");
            }
        }
        () = kill.notified() => debug!(client = %remote, "connection reset"),
        () = offline.wait() => debug!(client = %remote, "connection reset, the network is offline"),
    }
}

/// Returned to hyper to make it close a connection without answering.
#[derive(Debug)]
struct Dropped;

impl std::fmt::Display for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a Drop rule closed the connection")
    }
}

impl std::error::Error for Dropped {}

/// A TCP stream that closes with a reset instead of a FIN once asked to.
struct Resettable {
    inner: TcpStream,
    reset: OfflineReset,
}

impl Drop for Resettable {
    fn drop(&mut self) {
        if self.reset.is_set()
            && let Err(err) = self.inner.set_zero_linger()
        {
            debug!(error = %err, "set_zero_linger failed");
        }
    }
}

impl AsyncRead for Resettable {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for Resettable {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
