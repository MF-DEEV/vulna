//! The Device view's screens.
//!
//! A [`Device`] launches a headless Chromium ([`chromium`]) with a fresh
//! profile, drives it over the devtools protocol ([`cdp`]), streams the frames
//! it paints and keeps them in a [`Recording`], so the panel can show what the
//! app looked like at the moment of any request. With screenshots on, it also
//! keeps the screen from just after each request a module fired on.

pub mod cdp;
pub mod chromium;
mod device;
pub mod recording;
pub mod types;

pub use device::{Device, DeviceError, DeviceUpdate, SCREENSHOT_INTERVAL, SCREENSHOT_SETTLE};
pub use recording::{Frame, Pick, Recording};
pub use types::{
    BrowserState, DeviceCommand, DeviceStatus, RecordingInfo, ScreenshotInfo, ScreenshotSettings,
    ScreenshotsRequest, StartBrowserRequest, Viewport,
};
