use std::time::Duration;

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
/// A client that takes longer than this to accept a message is disconnected, so a
/// stalled tab cannot pin messages in the broadcast buffer.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) async fn upgrade(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| session(socket, state))
}

fn hello(state: &AppState) -> ServerMessage {
    ServerMessage::Hello {
        status: Box::new(state.status()),
        rules: state.store.rules(),
        scenarios: state.store.scenarios().to_vec(),
        events: state.events.recent(SNAPSHOT_EVENTS),
    }
}

async fn session(mut socket: WebSocket, state: AppState) {
    // Subscribe before taking the snapshot so nothing falls in between.
    let mut rx = state.hub.subscribe();
    if send(&mut socket, &hello(&state)).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            message = rx.recv() => {
                let sent = match message {
                    Ok(message) => send(&mut socket, &message).await,
                    // Rule, ARM, capture or body updates may be among the
                    // skipped messages, so follow up with a fresh snapshot.
                    Err(RecvError::Lagged(skipped)) => {
                        // Drop the rest of the backlog; the snapshot replaces it.
                        rx = rx.resubscribe();
                        match send(&mut socket, &ServerMessage::Lagged { skipped }).await {
                            Ok(()) => send(&mut socket, &hello(&state)).await,
                            Err(err) => Err(err),
                        }
                    }
                    Err(RecvError::Closed) => break,
                };
                if sent.is_err() {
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

async fn send(socket: &mut WebSocket, message: &ServerMessage) -> Result<(), SendError> {
    let text = match serde_json::to_string(message) {
        Ok(text) => text,
        Err(err) => {
            debug!(error = %err, "failed to serialize a panel message");
            return Ok(());
        }
    };
    match tokio::time::timeout(SEND_TIMEOUT, socket.send(Message::Text(text.into()))).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) => Err(SendError),
        Err(_) => {
            debug!("panel client stopped reading, disconnecting it");
            Err(SendError)
        }
    }
}

#[derive(Debug)]
struct SendError;
