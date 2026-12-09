//! Wire types of the device API, exported to TypeScript for the panel.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Where the device that shows the app is: Chromium, or the Android mirror.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BrowserState {
    #[default]
    Stopped,
    Starting,
    Running,
    /// It failed to start, crashed or exited; `error` says why.
    Failed,
}

/// The screen the page is laid out for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct Viewport {
    /// CSS pixels, `200..=4096`.
    pub width: u32,
    /// CSS pixels, `200..=4096`.
    pub height: u32,
    /// Device pixels per CSS pixel, `1..=4`.
    pub scale: f64,
    /// A phone or tablet: mobile layout rules, touch input and a mobile user
    /// agent.
    pub mobile: bool,
}

impl Viewport {
    pub const SIDE: std::ops::RangeInclusive<u32> = 200..=4096;

    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [("width", self.width), ("height", self.height)] {
            if !Self::SIDE.contains(&value) {
                return Err(format!(
                    "viewport {name} must be within {}..={}, got {value}",
                    Self::SIDE.start(),
                    Self::SIDE.end()
                ));
            }
        }
        if !(1.0..=4.0).contains(&self.scale) {
            return Err(format!(
                "viewport scale must be within 1..=4, got {}",
                self.scale
            ));
        }
        Ok(())
    }
}

/// What shows the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DeviceSource {
    /// Vulna's own headless Chromium.
    Chromium,
    /// An Android phone or emulator, mirrored with scrcpy.
    Android,
    /// An iOS Simulator, shown with `simctl`: view-only.
    Ios,
}

impl DeviceSource {
    /// Whether its screen comes as H.264, which the panel decodes.
    #[must_use]
    pub fn is_video(self) -> bool {
        self == Self::Android
    }
}

/// What Android mirroring needs, as found on this machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AndroidTools {
    pub adb: Option<String>,
    /// scrcpy's server, which Vulna runs on the device.
    pub scrcpy_server: Option<String>,
    /// The device being mirrored, by serial, and its name.
    pub serial: Option<String>,
    pub name: Option<String>,
}

/// iOS Simulators: whether this machine can show them (a Mac with Xcode).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IosTools {
    pub available: bool,
    /// The simulator being shown, by UDID, and its name.
    pub udid: Option<String>,
    pub name: Option<String>,
}

/// What the recording of the screen holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecordingInfo {
    pub frames: u32,
    pub bytes: u64,
    /// Unix milliseconds of the oldest frame kept.
    pub from_ms: Option<u64>,
    /// Unix milliseconds of the newest frame.
    pub to_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScreenshotSettings {
    /// Take a screenshot whenever a module fires on a request.
    pub enabled: bool,
    /// Screenshots kept.
    pub count: u32,
}

/// The device the Device view shows, as the panel sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DeviceStatus {
    /// What shows the app now, or showed it last.
    pub source: Option<DeviceSource>,
    /// The state of that source: Chromium, or the Android mirror.
    pub browser: BrowserState,
    /// Why the device failed, when it did.
    pub error: Option<String>,
    /// The Chromium Vulna launches; `null` when none was found.
    pub chromium: Option<String>,
    /// The page the browser shows, or the address last opened on Android or
    /// an iOS Simulator.
    pub url: Option<String>,
    pub viewport: Option<Viewport>,
    /// Whose recording `recording` is: the source's, or, when it recorded
    /// nothing (it failed to start, say), another source's. Each keeps its
    /// own.
    pub recorded: Option<DeviceSource>,
    pub recording: RecordingInfo,
    pub screenshots: ScreenshotSettings,
    pub android: AndroidTools,
    pub ios: IosTools,
}

/// Mirrors an Android device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StartAndroidRequest {
    /// The device's adb serial; the only device connected when absent.
    #[serde(default)]
    #[ts(optional)]
    pub serial: Option<String>,
    /// An `http` or `https` address to open in the device's browser.
    #[serde(default)]
    #[ts(optional)]
    pub url: Option<String>,
}

/// Shows an iOS Simulator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StartIosRequest {
    /// The simulator's UDID; the booted one, or the only one, when absent.
    #[serde(default)]
    #[ts(optional)]
    pub udid: Option<String>,
    /// An `http` or `https` address to open in the simulator's Safari.
    #[serde(default)]
    #[ts(optional)]
    pub url: Option<String>,
}

/// Starts Chromium on `url`, laid out for `viewport`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StartBrowserRequest {
    /// An `http` or `https` URL; `about:blank` when absent.
    #[serde(default)]
    #[ts(optional)]
    pub url: Option<String>,
    pub viewport: Viewport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MouseAction {
    Down,
    Up,
    Move,
    Wheel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MouseButton {
    #[default]
    None,
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum KeyAction {
    Down,
    Up,
}

/// Input and navigation for the device, from the panel.
///
/// Coordinates are CSS pixels in the viewport. `modifiers` is a bit set: Alt
/// 1, Control 2, Meta 4, Shift 8.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
#[ts(export)]
pub enum DeviceCommand {
    Mouse {
        action: MouseAction,
        x: f64,
        y: f64,
        #[serde(default)]
        #[ts(optional)]
        button: Option<MouseButton>,
        #[serde(default)]
        #[ts(optional)]
        click_count: Option<u32>,
        #[serde(default)]
        #[ts(optional)]
        modifiers: Option<u32>,
        #[serde(default)]
        #[ts(optional)]
        delta_x: Option<f64>,
        #[serde(default)]
        #[ts(optional)]
        delta_y: Option<f64>,
    },
    Key {
        action: KeyAction,
        /// `KeyboardEvent.key`.
        key: String,
        /// `KeyboardEvent.code`.
        code: String,
        /// What the key types, if anything.
        #[serde(default)]
        #[ts(optional)]
        text: Option<String>,
        /// `KeyboardEvent.keyCode`.
        #[serde(default)]
        #[ts(optional)]
        key_code: Option<u32>,
        #[serde(default)]
        #[ts(optional)]
        modifiers: Option<u32>,
    },
    /// Loads an `http` or `https` URL.
    Navigate {
        url: String,
    },
    Reload,
    Back,
    Forward,
    Viewport {
        viewport: Viewport,
    },
}

/// A screenshot taken because a module fired on a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ScreenshotInfo {
    pub id: u64,
    /// The request's `seq` in the event log.
    pub seq: u64,
    /// The `run_id` the request belongs to.
    pub run_id: u64,
    /// Unix milliseconds the request started.
    pub request_ms: u64,
    /// Unix milliseconds of the frame: what the screen showed then.
    pub at_ms: u64,
    pub method: String,
    pub path: String,
    pub status: Option<u16>,
    /// The fired rules' tags, such as `500` or `+1200ms`.
    pub tags: Vec<String>,
    pub bytes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ScreenshotsRequest {
    pub enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_viewports() {
        let ok = Viewport {
            width: 390,
            height: 844,
            scale: 3.0,
            mobile: true,
        };
        assert!(ok.validate().is_ok());
        assert!(Viewport { width: 100, ..ok }.validate().is_err());
        assert!(Viewport { height: 5000, ..ok }.validate().is_err());
        assert!(Viewport { scale: 0.5, ..ok }.validate().is_err());
        assert!(
            Viewport {
                scale: f64::NAN,
                ..ok
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn reads_commands() {
        let cmd: DeviceCommand = serde_json::from_str(
            r#"{"type":"mouse","action":"down","x":10,"y":20,"button":"left","click_count":1}"#,
        )
        .unwrap();
        assert!(matches!(
            cmd,
            DeviceCommand::Mouse {
                action: MouseAction::Down,
                button: Some(MouseButton::Left),
                ..
            }
        ));
        let cmd: DeviceCommand = serde_json::from_str(r#"{"type":"reload"}"#).unwrap();
        assert_eq!(cmd, DeviceCommand::Reload);
        assert!(
            serde_json::from_str::<DeviceCommand>(r#"{"type":"navigate","url":"x","y":1}"#)
                .is_err()
        );
    }
}
