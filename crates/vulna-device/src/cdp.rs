//! A minimal Chrome devtools protocol client over one WebSocket, in flat
//! session mode: commands for a page carry its `sessionId`.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
use tracing::debug;

/// How long a command may take before it counts as failed.
const CALL_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum CdpError {
    #[error("could not connect to Chromium: {0}")]
    Connect(String),
    #[error("Chromium closed the DevTools connection")]
    Closed,
    #[error("Chromium did not answer {0} in time")]
    Timeout(String),
    #[error("{method} failed: {message}")]
    Protocol { method: String, message: String },
}

/// Something Chromium reported without being asked.
#[derive(Clone, Debug, PartialEq)]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
    pub session: Option<String>,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// A devtools connection. Dropping it closes the connection.
#[derive(Debug)]
pub struct Cdp {
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
    /// The reader stopped: no answer comes any more.
    closed: Arc<AtomicBool>,
    next: AtomicU64,
}

impl Cdp {
    /// Connects to a browser's devtools endpoint. Events arrive on the
    /// receiver, which ends when the connection does.
    pub async fn connect(
        url: &str,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<CdpEvent>), CdpError> {
        let mut config = WebSocketConfig::default();
        // Screencast frames come base64-encoded; a 4K frame is a few MiB.
        config.max_message_size = Some(64 << 20);
        config.max_frame_size = Some(64 << 20);
        let (socket, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), false)
            .await
            .map_err(|e| CdpError::Connect(e.to_string()))?;
        let (mut sink, mut stream) = socket.split();
        let (out, mut outgoing) = mpsc::unbounded_channel::<Message>();
        let (events, received) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));

        tokio::spawn(async move {
            while let Some(message) = outgoing.recv().await {
                if sink.send(message).await.is_err() {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        let answers = Arc::clone(&pending);
        let reader_closed = Arc::clone(&closed);
        tokio::spawn(async move {
            while let Some(Ok(message)) = stream.next().await {
                let Message::Text(text) = message else {
                    continue;
                };
                match serde_json::from_str::<Value>(&text) {
                    Ok(value) => dispatch(&value, &answers, &events),
                    Err(err) => debug!(error = %err, "unreadable DevTools message"),
                }
            }
            // Whoever still waits learns the connection is gone, and so does
            // whoever calls later.
            reader_closed.store(true, Ordering::SeqCst);
            answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        });

        Ok((
            Arc::new(Self {
                out,
                pending,
                closed,
                next: AtomicU64::new(1),
            }),
            received,
        ))
    }

    /// Sends `method` and waits for its result.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, CdpError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = Value::from(session);
        }
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, tx);
        // Checked after the insert: the reader sets the flag before it clears
        // the waiters, so a call is either cleared or sees the flag.
        if self.closed.load(Ordering::SeqCst)
            || self
                .out
                .send(Message::Text(message.to_string().into()))
                .is_err()
        {
            self.forget(id);
            return Err(CdpError::Closed);
        }
        match tokio::time::timeout(CALL_TIMEOUT, rx).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(message))) => Err(CdpError::Protocol {
                method: method.to_owned(),
                message,
            }),
            Ok(Err(_)) => Err(CdpError::Closed),
            Err(_) => {
                self.forget(id);
                Err(CdpError::Timeout(method.to_owned()))
            }
        }
    }

    fn forget(&self, id: u64) {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }
}

fn dispatch(value: &Value, pending: &Pending, events: &mpsc::UnboundedSender<CdpEvent>) {
    if let Some(id) = value.get("id").and_then(Value::as_u64) {
        let waiter = pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if let Some(waiter) = waiter {
            let answer = match value.get("error") {
                Some(error) => Err(error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
                    .to_owned()),
                None => Ok(value.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = waiter.send(answer);
        }
        return;
    }
    if let Some(method) = value.get("method").and_then(Value::as_str) {
        let _ = events.send(CdpEvent {
            method: method.to_owned(),
            params: value.get("params").cloned().unwrap_or(Value::Null),
            session: value
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_answers_and_events() {
        let pending: Pending = Arc::default();
        let (events, mut received) = mpsc::unbounded_channel();
        let (tx, mut rx) = oneshot::channel();
        pending.lock().unwrap().insert(7, tx);
        dispatch(&json!({"id": 7, "result": {"ok": true}}), &pending, &events);
        assert_eq!(rx.try_recv().unwrap(), Ok(json!({"ok": true})));

        let (tx, mut rx) = oneshot::channel();
        pending.lock().unwrap().insert(8, tx);
        dispatch(
            &json!({"id": 8, "error": {"code": -32000, "message": "No target"}}),
            &pending,
            &events,
        );
        assert_eq!(rx.try_recv().unwrap(), Err("No target".to_owned()));

        dispatch(
            &json!({"method": "Page.frameNavigated", "params": {"x": 1}, "sessionId": "S"}),
            &pending,
            &events,
        );
        let event = received.try_recv().unwrap();
        assert_eq!(event.method, "Page.frameNavigated");
        assert_eq!(event.session.as_deref(), Some("S"));
        assert!(pending.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_call_after_the_connection_went_fails_at_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            socket.close(None).await.unwrap();
        });
        let (cdp, mut events) = Cdp::connect(&format!("ws://{addr}")).await.unwrap();
        // The event stream ends with the reader.
        assert!(events.recv().await.is_none());
        let started = std::time::Instant::now();
        let result = cdp.call("Browser.getVersion", json!({}), None).await;
        assert!(matches!(result, Err(CdpError::Closed)), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
