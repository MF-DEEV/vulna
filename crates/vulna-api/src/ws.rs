use axum::{
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
};
use tokio::sync::broadcast::error::RecvError;
use tracing::debug;

use crate::{AppState, types::ServerMessage};

/// Events included in the `hello` snapshot.
const SNAPSHOT_EVENTS: usize = 500;

pub(crate) async fn upgrade(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| session(socket, state))
}

async fn session(mut socket: WebSocket, state: AppState) {
    // Subscribe before taking the snapshot so nothing falls in between.
    let mut rx = state.hub.subscribe();
    let hello = ServerMessage::Hello {
        status: state.status(),
        rules: state.store.rules(),
        events: state.events.recent(SNAPSHOT_EVENTS),
    };
    if send(&mut socket, &hello).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            message = rx.recv() => {
                let message = match message {
                    Ok(message) => message,
                    Err(RecvError::Lagged(skipped)) => ServerMessage::Lagged { skipped },
                    Err(RecvError::Closed) => break,
                };
                if send(&mut socket, &message).await.is_err() {
                    break;
                }
            }
            incoming = socket.recv() => match incoming {
                None | Some(Err(_) | Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
            },
            () = state.shutdown.cancelled() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
        }
    }
}

async fn send(socket: &mut WebSocket, message: &ServerMessage) -> Result<(), axum::Error> {
    let text = match serde_json::to_string(message) {
        Ok(text) => text,
        Err(err) => {
            debug!(error = %err, "failed to serialize a panel message");
            return Ok(());
        }
    };
    socket.send(Message::Text(text.into())).await
}
