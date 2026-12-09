//! `/api/device`: the device behind the Device view (Chromium or Android),
//! its screen and the screenshots taken when modules fire.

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
use tokio::sync::{broadcast::error::RecvError, mpsc::error::TrySendError};
use tracing::debug;
use vulna_device::{
    CLIP_TYPE, DeviceCommand, DeviceError, DeviceStatus, Pick, ScreenshotInfo, ScreenshotsRequest,
    StartAndroidRequest, StartBrowserRequest, StartIosRequest, StreamItem, android::AndroidDevice,
    ios::IosDevice, video::CLIP_MAGIC,
};

use crate::{
    AppState,
    error::ApiError,
    routes::{ApiJson, ApiPath, ApiQuery},
};

/// The time of the frame a JPEG response carries, in Unix milliseconds.
pub const FRAME_AT_HEADER: &str = "x-vulna-frame-at";
const SEND_TIMEOUT: Duration = Duration::from_secs(5);
/// Input waiting for the browser before more is dropped.
const COMMAND_QUEUE: usize = 256;

impl From<DeviceError> for ApiError {
    fn from(err: DeviceError) -> Self {
        let status = match &err {
            DeviceError::Running
            | DeviceError::NotRunning
            | DeviceError::Stopped
            | DeviceError::NoChromium
            | DeviceError::NoAndroid
            | DeviceError::NoIos => StatusCode::CONFLICT,
            DeviceError::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            DeviceError::Launch(_)
            | DeviceError::Android(_)
            | DeviceError::Ios(_)
            | DeviceError::Browser(_) => StatusCode::BAD_GATEWAY,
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

pub(crate) async fn start_android(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<StartAndroidRequest>,
) -> Result<Json<DeviceStatus>, ApiError> {
    Ok(Json(state.device.start_android(request).await?))
}

pub(crate) async fn android_devices(
    State(state): State<AppState>,
) -> Result<Json<Vec<AndroidDevice>>, ApiError> {
    Ok(Json(state.device.android_devices().await?))
}

pub(crate) async fn start_ios(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<StartIosRequest>,
) -> Result<Json<DeviceStatus>, ApiError> {
    Ok(Json(state.device.start_ios(request).await?))
}

pub(crate) async fn ios_devices(
    State(state): State<AppState>,
) -> Result<Json<Vec<IosDevice>>, ApiError> {
    Ok(Json(state.device.ios_devices().await?))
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

/// The frame painted at (or just before, or after) a moment: a JPEG from
/// Chromium, a clip to decode from Android.
pub(crate) async fn frame(
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<FrameQuery>,
) -> Result<Response, ApiError> {
    let pick = match query.pick.unwrap_or(PickQuery::At) {
        PickQuery::At => Pick::At,
        PickQuery::Prev => Pick::Prev,
        PickQuery::Next => Pick::Next,
    };
    let moment = state
        .device
        .moment(query.at, pick)
        .ok_or_else(|| ApiError::not_found("the recording has no frame there"))?;
    Ok(image(moment.data, moment.mime, Some(moment.at_ms)))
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

#[derive(Debug, Deserialize)]
pub(crate) struct ScreenshotQuery {
    /// The `run_id` the screenshot was taken in: ids start over with each
    /// run, and an old one must not find a new image.
    #[serde(default)]
    run: Option<u64>,
}

pub(crate) async fn screenshot(
    State(state): State<AppState>,
    ApiPath(id): ApiPath<u64>,
    ApiQuery(query): ApiQuery<ScreenshotQuery>,
) -> Result<Response, ApiError> {
    let (_, image) = state
        .device
        .screenshot(id)
        .filter(|(info, _)| query.run.is_none_or(|run| run == info.run_id))
        .ok_or_else(|| ApiError::not_found(format!("screenshot {id} is gone")))?;
    let mime = if image.starts_with(CLIP_MAGIC) {
        CLIP_TYPE
    } else {
        "image/jpeg"
    };
    Ok(self::image(image, mime, None))
}

pub(crate) async fn set_screenshots(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<ScreenshotsRequest>,
) -> Json<DeviceStatus> {
    let _guard = state.switch_lock.lock().await;
    Json(state.device.set_screenshots(request.enabled))
}

fn image(image: Bytes, mime: &'static str, at_ms: Option<u64>) -> Response {
    let mut res = image.into_response();
    let headers = res.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CACHE_CONTROL, cache(at_ms));
    if let Some(at) = at_ms {
        headers.insert(FRAME_AT_HEADER, HeaderValue::from(at));
    }
    res
}

/// `GET /api/device/stream`: the screen goes out as binary messages and
/// [`DeviceCommand`]s come in as text. Each message is a kind byte and the
/// time (`u64` Unix milliseconds, little-endian), then:
/// - kind 0, a JPEG frame from Chromium: the JPEG;
/// - kind 1, an Android stream's configuration: width and height (`u32`),
///   the codec string (length byte, then ASCII) and the SPS and PPS;
/// - kind 2, an encoded Android frame: a key frame byte, then the H.264.
pub(crate) async fn stream(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| session(socket, state))
}

fn stream_message(item: &StreamItem) -> Message {
    let mut out = Vec::new();
    match item {
        StreamItem::Jpeg(frame) => {
            out.reserve(9 + frame.jpeg.len());
            out.push(0);
            out.extend_from_slice(&frame.at_ms.to_le_bytes());
            out.extend_from_slice(&frame.jpeg);
        }
        StreamItem::Config(config) => {
            let codec = &config.codec.as_bytes()[..config.codec.len().min(255)];
            out.push(1);
            out.extend_from_slice(&config.at_ms.to_le_bytes());
            out.extend_from_slice(&config.width.to_le_bytes());
            out.extend_from_slice(&config.height.to_le_bytes());
            out.push(u8::try_from(codec.len()).unwrap_or(u8::MAX));
            out.extend_from_slice(codec);
            out.extend_from_slice(&config.data);
        }
        StreamItem::Packet(packet) => {
            out.reserve(10 + packet.data.len());
            out.push(2);
            out.extend_from_slice(&packet.at_ms.to_le_bytes());
            out.push(u8::from(packet.key));
            out.extend_from_slice(&packet.data);
        }
    }
    Message::Binary(out.into())
}

fn is_move(command: &DeviceCommand) -> bool {
    matches!(
        command,
        DeviceCommand::Mouse {
            action: vulna_device::types::MouseAction::Move,
            ..
        }
    )
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, socket.send(message)).await,
        Ok(Ok(()))
    )
}

async fn session(mut socket: WebSocket, state: AppState) {
    let device = Arc::clone(&state.device);
    // Commands run in order on their own, so a slow one (a page busy with a
    // long task) doesn't hold up the frames going out.
    let (commands, mut queued) = tokio::sync::mpsc::channel::<DeviceCommand>(COMMAND_QUEUE);
    let (failed, mut errors) = tokio::sync::mpsc::unbounded_channel::<String>();
    let worker = Arc::clone(&device);
    tokio::spawn(async move {
        while let Some(command) = queued.recv().await {
            if let Err(err) = worker.command(command).await {
                debug!(error = %err, "device command failed");
                let _ = failed.send(err.to_string());
            }
        }
    });
    let (start, mut frames) = device.stream_start();
    for item in start {
        if !send(&mut socket, stream_message(&item)).await {
            return;
        }
    }
    'session: loop {
        tokio::select! {
            frame = frames.recv() => match frame {
                Ok(item) => {
                    if !send(&mut socket, stream_message(&item)).await {
                        break;
                    }
                }
                // A slow viewer skips frames. JPEG frames stand alone; a
                // video viewer starts again from the last key frame, and
                // what the channel still holds from before it is dropped
                // with the old receiver.
                Err(RecvError::Lagged(_)) => {
                    let (start, fresh) = device.stream_start();
                    frames = fresh;
                    for item in start {
                        if !send(&mut socket, stream_message(&item)).await {
                            break 'session;
                        }
                    }
                }
                Err(RecvError::Closed) => break,
            },
            Some(error) = errors.recv() => {
                let body = serde_json::json!({ "error": error }).to_string();
                if !send(&mut socket, Message::Text(body.into())).await {
                    break;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<DeviceCommand>(&text) {
                    // A full queue drops pointer moves rather than holding
                    // frames up; anything else waits its turn.
                    Ok(command) => match commands.try_send(command) {
                        Err(TrySendError::Full(command)) if !is_move(&command) => {
                            if commands.send(command).await.is_err() {
                                break;
                            }
                        }
                        Ok(()) | Err(_) => {}
                    },
                    Err(err) => {
                        let body = serde_json::json!({ "error": format!("not a device command: {err}") })
                            .to_string();
                        if !send(&mut socket, Message::Text(body.into())).await {
                            break;
                        }
                    }
                },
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vulna_device::{
        Frame,
        video::{Packet, VideoConfig},
    };

    use super::*;

    fn bytes(message: Message) -> Vec<u8> {
        match message {
            Message::Binary(data) => data.to_vec(),
            other => panic!("binary expected, got {other:?}"),
        }
    }

    #[test]
    fn writes_the_stream_formats() {
        let jpeg = bytes(stream_message(&StreamItem::Jpeg(Arc::new(Frame {
            at_ms: 0x0102,
            jpeg: Bytes::from_static(&[0xff, 0xd8]),
        }))));
        assert_eq!(jpeg, [0, 2, 1, 0, 0, 0, 0, 0, 0, 0xff, 0xd8]);

        let config = bytes(stream_message(&StreamItem::Config(Arc::new(VideoConfig {
            at_ms: 1,
            codec: "avc1.42c029".into(),
            width: 576,
            height: 1280,
            data: Bytes::from_static(&[0x67]),
        }))));
        assert_eq!(config[0], 1);
        assert_eq!(config[9..13], 576u32.to_le_bytes());
        assert_eq!(config[13..17], 1280u32.to_le_bytes());
        assert_eq!(config[17], 11);
        assert_eq!(&config[18..29], b"avc1.42c029");
        assert_eq!(config[29..], [0x67]);

        let packet = bytes(stream_message(&StreamItem::Packet(Arc::new(Packet {
            at_ms: 2,
            key: true,
            data: Bytes::from_static(&[7, 8]),
        }))));
        assert_eq!(packet, [2, 2, 0, 0, 0, 0, 0, 0, 0, 1, 7, 8]);
    }
}
