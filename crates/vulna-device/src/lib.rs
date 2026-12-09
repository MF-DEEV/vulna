//! The Device view's screens.
//!
//! A [`Device`] launches a headless Chromium ([`chromium`]) with a fresh
//! profile and drives it over the devtools protocol ([`cdp`]), mirrors an
//! Android device with scrcpy's server ([`android`]), or shows an iOS
//! Simulator through `simctl` screenshots ([`ios`]). It streams the screen
//! and records it, as JPEG frames ([`Recording`]) or as H.264 ([`video`]), so
//! the panel can show what the app looked like at the moment of any request.
//! With screenshots on, it also keeps the screen from just after each request
//! a module fired on.

pub mod android;
pub mod cdp;
pub mod chromium;
mod cleanup;
mod device;
pub mod ios;
pub mod recording;
pub mod types;
pub mod video;

pub use device::{
    CLIP_TYPE, Device, DeviceError, DeviceOptions, DeviceUpdate, Moment, SCREENSHOT_INTERVAL,
    SCREENSHOT_SETTLE, StreamItem,
};
pub use recording::{Frame, Pick, Recording};
pub use types::{
    AndroidTools, BrowserState, DeviceCommand, DeviceSource, DeviceStatus, IosTools, RecordingInfo,
    ScreenshotInfo, ScreenshotSettings, ScreenshotsRequest, StartAndroidRequest,
    StartBrowserRequest, StartIosRequest, Viewport,
};
