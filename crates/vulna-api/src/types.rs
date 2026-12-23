//! Wire types of the control API, exported to TypeScript for the panel.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vulna_core::{
    AppliedModule, BodyOutcome, CaptureSettings, Mutation, Playback, RequestEvent, RuleConfig,
    ScenarioConfig,
};
use vulna_device::{DeviceStatus, ScreenshotInfo};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UpstreamInfo {
    pub name: String,
    pub url: String,
    pub prefix: String,
}

/// The app's frontend, served by Vulna for the panel's Device view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FrontendInfo {
    /// Where the frontend itself runs, e.g. `http://localhost:5173`.
    pub upstream: String,
    /// Where Vulna serves it, e.g. `http://localhost:8070`. The host is
    /// `0.0.0.0` or `[::]` when it listens on every address.
    pub url: String,
}

/// Everything the panel shows in its top bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Status {
    pub version: String,
    /// Identifies this run of the process. Event `seq` numbers restart with it,
    /// so a panel that sees a new value drops what it had.
    pub run_id: u64,
    pub armed: bool,
    pub proxy_url: String,
    /// Where a phone on the same network reaches the proxy, the likeliest
    /// address first, e.g. `http://192.168.1.20:8080`; empty when it listens on
    /// this computer only.
    pub proxy_lan_urls: Vec<String>,
    /// The same for the frontend.
    pub frontend_lan_urls: Vec<String>,
    pub upstreams: Vec<UpstreamInfo>,
    /// The frontend the Device view frames; `null` without `--frontend`.
    pub frontend: Option<FrontendInfo>,
    /// Whether Vulna runs with `--demo`: the built-in demo app is the
    /// upstream and the frontend, and nothing is saved.
    pub demo: bool,
    /// File that rule and scenario changes are written to; `null` when saving
    /// is off.
    pub config_path: Option<String>,
    pub capture: CaptureSettings,
    pub playback: Playback,
    /// The device behind the Device view, its recording and screenshots.
    pub device: DeviceStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ArmRequest {
    pub armed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CaptureRequest {
    pub enabled: bool,
}

/// Plays a scenario, replacing whatever was playing. Arms Vulna if it is SAFE.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StartRequest {
    /// A user scenario's id or a preset's (`preset:...`).
    pub scenario: String,
    /// Where to start; the beginning when absent.
    #[serde(default)]
    #[ts(optional)]
    pub at_ms: Option<u64>,
    /// Overrides the scenario's `loop` for this run.
    #[serde(default, rename = "loop")]
    #[ts(optional)]
    pub looping: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SeekRequest {
    pub at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct LoopRequest {
    #[serde(rename = "loop")]
    pub looping: bool,
}

/// A sample document to run a Mutate rule's settings on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct MutatePreviewRequest {
    pub mutations: Vec<Mutation>,
    /// Percent of the values to change, `0..=100`.
    pub rate: f64,
    /// A fresh seed is picked when absent; the response says which.
    #[serde(default)]
    #[ts(optional)]
    pub seed: Option<u64>,
    /// The JSON document, as text.
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ApiErrorBody {
    pub error: String,
    /// The key at fault, as written in `vulna.toml` (`duration_ms`, `status`),
    /// when the error is about one key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub field: Option<String>,
    /// The scenario block at fault, by position in its `block` list from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub block: Option<u32>,
}

/// Messages pushed over `GET /api/ws`.
///
/// `hello` comes first and carries a snapshot. Events recorded while the snapshot
/// was taken may arrive again as `event` messages; deduplicate by `id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum ServerMessage {
    Hello {
        status: Box<Status>,
        rules: Vec<RuleConfig>,
        scenarios: Vec<ScenarioConfig>,
        events: Vec<RequestEvent>,
    },
    Event {
        event: RequestEvent,
    },
    /// The response body of request `seq` ended. `applied` is the request's
    /// final list of fired rules: an Offline rule that reset the connection
    /// under the body joins it then.
    Body {
        seq: u64,
        body: BodyOutcome,
        applied: Vec<AppliedModule>,
    },
    Armed {
        armed: bool,
    },
    Capture {
        capture: CaptureSettings,
    },
    Rules {
        rules: Vec<RuleConfig>,
    },
    Scenarios {
        scenarios: Vec<ScenarioConfig>,
    },
    /// The player started, stopped, paused, moved or crossed a block boundary.
    Playback {
        playback: Playback,
    },
    /// The Device view's browser changed state, or its recording grew.
    Device {
        device: DeviceStatus,
    },
    /// A screenshot was taken because a module fired.
    Screenshot {
        screenshot: ScreenshotInfo,
    },
    /// The client fell behind and `skipped` messages were dropped. A fresh
    /// `hello` follows right away.
    Lagged {
        skipped: u64,
    },
}
