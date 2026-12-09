//! `/api/device`: the browser behind the Device view, its screen and the
//! screenshots taken when modules fire.

use std::{sync::Arc, time::Duration};

use axum::{
    Json,
    body::Bytes,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tracing::debug;
use vulna_device::{
    DeviceCommand, DeviceError, DeviceStatus, Frame, Pick, ScreenshotInfo, ScreenshotsRequest,
    StartBrowserRequest,
};

use crate::{
    AppState,
    error::ApiError,
    routes::{ApiJson, ApiPath, ApiQuery},
};

/// The time of the frame a JPEG response carries, in Unix milliseconds.
pub const FRAME_AT_HEADER: &str = "x-vulna-frame-at";
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

impl From<DeviceError> for ApiError {
    fn from(err: DeviceError) -> Self {
        let status = match &err {
            DeviceError::Running | DeviceError::NotRunning | DeviceError::NoChromium => {
                StatusCode::CONFLICT
            }
            DeviceError::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            DeviceError::Launch(_) | DeviceError::Browser(_) => StatusCode::BAD_GATEWAY,
        };
        ApiError::new(status, err.to_string())
    }
}

pub(crate) async fn status(State(state): State<AppState>) -> Json<DeviceStatus> {
    Json(state.device.status())
}

pub(crate) async fn start(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<StartBrowserRequest>,
) -> Result<Json<DeviceStatus>, ApiError> {
    Ok(Json(state.device.start(request).await?))
}

pub(crate) async fn stop(State(state): State<AppState>) -> Json<DeviceStatus> {
    Json(state.device.stop().await)
}

pub(crate) async fn command(
    State(state): State<AppState>,
    ApiJson(command): ApiJson<DeviceCommand>,
) -> Result<StatusCode, ApiError> {
    state.device.command(command).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PickQuery {
    At,
    Prev,
    Next,
}

#[derive(Debug, Deserialize)]
pub(crate) struct FrameQuery {
    /// Unix milliseconds.
    at: u64,
    #[serde(default)]
    pick: Option<PickQuery>,
}

/// The frame painted at (or just before, or after) a moment, as a JPEG.
pub(crate) async fn frame(
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<FrameQuery>,
) -> Result<Response, ApiError> {
    let pick = match query.pick.unwrap_or(PickQuery::At) {
        PickQuery::At => Pick::At,
        PickQuery::Prev => Pick::Prev,
        PickQuery::Next => Pick::Next,
    };
    let frame = state
        .device
        .frame(query.at, pick)
        .ok_or_else(|| ApiError::not_found("the recording has no frame there"))?;
    Ok(jpeg(frame.jpeg.clone(), Some(frame.at_ms)))
}

/// What may be cached of a JPEG: a screenshot never changes, but the frame
/// for a moment can, while the recording hasn't reached that moment yet.
fn cache(at_ms: Option<u64>) -> HeaderValue {
    HeaderValue::from_static(if at_ms.is_some() {
        "no-store"
    } else {
        "private, max-age=86400, immutable"
    })
}

pub(crate) async fn screenshots(State(state): State<AppState>) -> Json<Vec<ScreenshotInfo>> {
    Json(state.device.screenshots())
}

pub(crate) async fn screenshot(
    State(state): State<AppState>,
    ApiPath(id): ApiPath<u64>,
) -> Result<Response, ApiError> {
    let image = state
        .device
        .screenshot(id)
        .ok_or_else(|| ApiError::not_found(format!("screenshot {id} is gone")))?;
    Ok(jpeg(image, None))
}

pub(crate) async fn set_screenshots(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<ScreenshotsRequest>,
) -> Json<DeviceStatus> {
    let _guard = state.switch_lock.lock().await;
    Json(state.device.set_screenshots(request.enabled))
}

fn jpeg(image: Bytes, at_ms: Option<u64>) -> Response {
    let mut res = image.into_response();
    let headers = res.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    headers.insert(header::CACHE_CONTROL, cache(at_ms));
    if let Some(at) = at_ms {
        headers.insert(FRAME_AT_HEADER, HeaderValue::from(at));
    }
    res
}

/// `GET /api/device/stream`: frames go out as binary messages (the frame's
/// time as a little-endian `u64` of Unix milliseconds, then the JPEG), and
/// [`DeviceCommand`]s come in as text.
pub(crate) async fn stream(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| session(socket, state))
}

fn frame_message(frame: &Frame) -> Message {
    let mut out = Vec::with_capacity(8 + frame.jpeg.len());
    out.extend_from_slice(&frame.at_ms.to_le_bytes());
    out.extend_from_slice(&frame.jpeg);
    Message::Binary(out.into())
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, socket.send(message)).await,
        Ok(Ok(()))
    )
}

async fn session(mut socket: WebSocket, state: AppState) {
    let device = Arc::clone(&state.device);
    let mut frames = device.frames();
    if let Some(latest) = device.latest_frame()
        && !send(&mut socket, frame_message(&latest)).await
    {
        return;
    }
    loop {
        tokio::select! {
            frame = frames.recv() => match frame {
                Ok(frame) => {
                    if !send(&mut socket, frame_message(&frame)).await {
                        break;
                    }
                }
                // A slow viewer skips frames; the newest one is what counts.
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    let reply = match serde_json::from_str::<DeviceCommand>(&text) {
                        Ok(command) => device.command(command).await.err().map(|e| e.to_string()),
                        Err(err) => Some(format!("not a device command: {err}")),
                    };
                    if let Some(error) = reply {
                        debug!(%error, "device command failed");
                        let body = serde_json::json!({ "error": error }).to_string();
                        if !send(&mut socket, Message::Text(body.into())).await {
                            break;
                        }
                    }
                }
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
