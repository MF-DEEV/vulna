use std::{convert::Infallible, future::Future, io, time::Duration};

use http::{Request, Response};
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::{conn::auto, graceful::GracefulShutdown},
};
use tokio::net::TcpListener;
use tower::{Service, ServiceExt};
use tracing::{debug, warn};
use vulna_core::{ConnectionFate, ProxyBody};

use crate::forward::ClientAddr;

/// How long in-flight connections may keep running after shutdown is requested.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Accepts connections on `listener` (HTTP/1.1 and h2c) until `shutdown` resolves,
/// then drains open connections.
pub async fn serve<S>(
    listener: TcpListener,
    service: S,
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
    let mut shutdown = std::pin::pin!(shutdown);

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
            () = &mut shutdown => break,
        };
        if let Err(err) = stream.set_nodelay(true) {
            debug!(error = %err, "set_nodelay failed");
        }

        let service = service.clone();
        let hyper_service = hyper::service::service_fn(move |mut req: Request<Incoming>| {
            req.extensions_mut().insert(ClientAddr(remote));
            let call = service.clone().oneshot(req);
            async move {
                let Ok(res) = call.await;
                match res.extensions().get::<ConnectionFate>() {
                    None => Ok(res),
                    // hyper closes the connection when the service fails,
                    // without writing a response.
                    Some(ConnectionFate::Close) => Err(Dropped),
                    // Held until the client gives up or Vulna shuts down.
                    Some(ConnectionFate::Hang) => std::future::pending().await,
                }
            }
        });
        let conn = builder
            .serve_connection_with_upgrades(TokioIo::new(stream), hyper_service)
            .into_owned();
        let conn = graceful.watch(conn);
        tokio::spawn(async move {
            if let Err(err) = conn.await {
                debug!(client = %remote, error = %err, "connection closed with error");
            }
        });
    }

    drop(listener);
    tokio::select! {
        () = graceful.shutdown() => {}
        () = tokio::time::sleep(DRAIN_TIMEOUT) => debug!("drain timeout elapsed"),
    }
    Ok(())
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
