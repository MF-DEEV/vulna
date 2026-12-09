//! The device the Device view shows: a headless Chromium driven over CDP, or
//! an Android device mirrored with scrcpy. Its screen is streamed and
//! recorded, and screenshots are taken when modules fire.

use std::{
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::{
    sync::{broadcast, mpsc},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;
use tracing::debug;
use vulna_core::RequestEvent;

use crate::{
    android::{self, AndroidDevice, Mirror, Tools, Touch, VideoEvent},
    cdp::{Cdp, CdpError, CdpEvent},
    chromium::Chromium,
    cleanup,
    ios::{self, IosDevice, Simulator},
    recording::{Frame, Pick, RECORDING_BUDGET, Recording, Screenshots},
    types::{
        AndroidTools, BrowserState, DeviceCommand, DeviceSource, DeviceStatus, IosTools, KeyAction,
        MouseAction, MouseButton, ScreenshotInfo, ScreenshotSettings, StartAndroidRequest,
        StartBrowserRequest, StartIosRequest, Viewport,
    },
    video::{self, Packet, VideoConfig, VideoRecording},
};

/// How long after a module fires the screen is taken: time for the app to
/// show what it does with the answer.
pub const SCREENSHOT_SETTLE: Duration = Duration::from_millis(600);
/// At most one screenshot this often.
pub const SCREENSHOT_INTERVAL: Duration = Duration::from_secs(1);
/// How often the recording's span is reported while frames come in.
const RECORDING_REPORT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// The most device pixels a recorded frame has, about a phone at 2x.
const MAX_FRAME_PIXELS: f64 = 1_400_000.0;

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error(
        "no Chromium found; install one with `npx playwright install chromium`, or pass --chromium"
    )]
    NoChromium,
    #[error(
        "Android mirroring needs adb and scrcpy; install them with `brew install scrcpy` and \
         `brew install --cask android-platform-tools`, or pass --adb and --scrcpy-server"
    )]
    NoAndroid,
    #[error(
        "iOS Simulators need a Mac with Xcode; install it, or pick its command line tools with \
         `xcode-select`"
    )]
    NoIos,
    #[error("the device is already running")]
    Running,
    #[error("the device is not running")]
    NotRunning,
    #[error("the device was stopped before it finished starting")]
    Stopped,
    #[error("{0}")]
    Invalid(String),
    #[error("Chromium failed to start: {0}")]
    Launch(String),
    #[error("the Android device could not be mirrored: {0}")]
    Android(String),
    #[error("the iOS Simulator could not be shown: {0}")]
    Ios(String),
    #[error(transparent)]
    Browser(#[from] CdpError),
}

/// Sent to whoever listens, for the panel.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceUpdate {
    Status(Box<DeviceStatus>),
    Screenshot(ScreenshotInfo),
}

/// What goes out to the panels watching the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamItem {
    /// A frame Chromium painted.
    Jpeg(Arc<Frame>),
    /// How the Android stream is encoded, from here on.
    Config(Arc<VideoConfig>),
    /// An encoded Android frame.
    Packet(Arc<Packet>),
}

/// A frame of the recording, as the API serves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    pub at_ms: u64,
    pub data: Bytes,
    /// `image/jpeg`, or [`CLIP_TYPE`] for a clip to decode.
    pub mime: &'static str,
}

/// The media type of a [`video`] clip.
pub const CLIP_TYPE: &str = "application/x-vulna-clip";

/// What a [`Device`] can use.
#[derive(Clone, Debug, Default)]
pub struct DeviceOptions {
    /// The Chromium to launch, if one was found.
    pub chromium: Option<PathBuf>,
    /// adb and scrcpy's server, if both were found.
    pub android: Option<Tools>,
    /// Ports an Android device gets as its own `localhost`: the proxy's and
    /// the frontend's.
    pub reverse: Vec<u16>,
    /// Xcode's `simctl` and `sips`, on a Mac with Xcode.
    pub ios: Option<ios::Tools>,
    /// Whether screenshots start switched on.
    pub screenshots: bool,
}

#[derive(Debug, Default)]
struct State {
    source: Option<DeviceSource>,
    browser: BrowserState,
    error: Option<String>,
    url: Option<String>,
    viewport: Option<Viewport>,
    /// The Android device or iOS Simulator mirrored now (its serial or
    /// UDID), and its name.
    serial: Option<String>,
    name: Option<String>,
}

#[derive(Debug)]
struct Running {
    engine: Engine,
    pump: JoinHandle<()>,
    generation: u64,
}

#[derive(Debug)]
enum Engine {
    Chromium(Box<Browser>),
    Android(Arc<Mirror>),
    Ios(Arc<Simulator>),
}

#[derive(Debug)]
struct Browser {
    cdp: Arc<Cdp>,
    session: String,
    chromium: Chromium,
    /// Chromium's own user agent, without "Headless".
    agent: Agent,
}

/// A running source's handle for commands, without holding the lock.
#[derive(Clone)]
enum Handle {
    Chromium {
        cdp: Arc<Cdp>,
        session: String,
        agent: Agent,
    },
    Android(Arc<Mirror>),
    Ios(Arc<Simulator>),
}

#[derive(Clone, Debug)]
struct Agent {
    desktop: String,
    mobile: String,
}

impl Agent {
    fn from_version(user_agent: &str) -> Self {
        let desktop = user_agent.replace("HeadlessChrome/", "Chrome/");
        let chrome = desktop
            .split_whitespace()
            .find(|part| part.starts_with("Chrome/"))
            .unwrap_or("Chrome/130.0.0.0");
        Self {
            mobile: format!(
                "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
                 {chrome} Mobile Safari/537.36"
            ),
            desktop,
        }
    }

    fn for_viewport(&self, viewport: &Viewport) -> &str {
        if viewport.mobile {
            &self.mobile
        } else {
            &self.desktop
        }
    }
}

/// The device behind the Device view.
#[derive(Debug)]
pub struct Device {
    chromium: Option<PathBuf>,
    android: Option<Tools>,
    reverse: Vec<u16>,
    ios: Option<ios::Tools>,
    running: tokio::sync::Mutex<Option<Running>>,
    /// Cancels the launch under way, if one is.
    launching: Mutex<Option<CancellationToken>>,
    /// Launches not finished yet, cancelled ones included.
    launches: AtomicU64,
    /// Stops under way. A start waits until none is, so a stop never waits
    /// on a launch it didn't cancel.
    stopping: AtomicU64,
    /// Set as Vulna shuts down: nothing starts any more.
    closed: AtomicBool,
    /// One viewport change at a time: each is several calls.
    resizing: tokio::sync::Mutex<()>,
    state: Mutex<State>,
    recording: Mutex<Recording>,
    /// An iOS Simulator's screenshots, kept apart from Chromium's frames.
    ios_recording: Mutex<Recording>,
    video: Mutex<VideoRecording>,
    screenshots: Mutex<Screenshots>,
    screenshots_on: AtomicBool,
    /// A finger is down on a touch screen.
    touching: AtomicBool,
    /// Android key codes pressed as shortcuts, to release whatever modifier
    /// is let go first.
    keys_down: Mutex<std::collections::HashSet<u32>>,
    last_shot: Mutex<Option<Instant>>,
    generation: AtomicU64,
    frames: broadcast::Sender<StreamItem>,
    updates: broadcast::Sender<DeviceUpdate>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Device {
    #[must_use]
    pub fn new(options: DeviceOptions) -> Arc<Self> {
        Arc::new(Self {
            chromium: options.chromium,
            android: options.android,
            ios: options.ios,
            reverse: options.reverse,
            running: tokio::sync::Mutex::new(None),
            launching: Mutex::new(None),
            launches: AtomicU64::new(0),
            stopping: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            resizing: tokio::sync::Mutex::new(()),
            state: Mutex::default(),
            recording: Mutex::default(),
            ios_recording: Mutex::default(),
            video: Mutex::new(VideoRecording::with_budget(RECORDING_BUDGET)),
            screenshots: Mutex::default(),
            screenshots_on: AtomicBool::new(options.screenshots),
            touching: AtomicBool::new(false),
            keys_down: Mutex::default(),
            last_shot: Mutex::new(None),
            generation: AtomicU64::new(0),
            frames: broadcast::channel(64).0,
            updates: broadcast::channel(64).0,
        })
    }

    #[must_use]
    pub fn status(&self) -> DeviceStatus {
        let recorded = self.recorded();
        let state = lock(&self.state);
        let recording = match recorded {
            Some(source) if source.is_video() => lock(&self.video).info(),
            Some(source) => lock(self.jpeg(source)).info(),
            None => lock(&self.recording).info(),
        };
        DeviceStatus {
            source: state.source,
            recorded,
            browser: state.browser,
            error: state.error.clone(),
            chromium: self.chromium.as_ref().map(|p| p.display().to_string()),
            url: state.url.clone(),
            viewport: state.viewport,
            recording,
            screenshots: ScreenshotSettings {
                enabled: self.screenshots_on.load(Ordering::Relaxed),
                count: u32::try_from(lock(&self.screenshots).len()).unwrap_or(u32::MAX),
            },
            android: AndroidTools {
                adb: self.android.as_ref().map(|t| t.adb.display().to_string()),
                scrcpy_server: self
                    .android
                    .as_ref()
                    .map(|t| t.server.display().to_string()),
                serial: (state.source == Some(DeviceSource::Android))
                    .then(|| state.serial.clone())
                    .flatten(),
                name: (state.source == Some(DeviceSource::Android))
                    .then(|| state.name.clone())
                    .flatten(),
            },
            ios: IosTools {
                available: self.ios.is_some(),
                udid: (state.source == Some(DeviceSource::Ios))
                    .then(|| state.serial.clone())
                    .flatten(),
                name: (state.source == Some(DeviceSource::Ios))
                    .then(|| state.name.clone())
                    .flatten(),
            },
        }
    }

    /// Status changes and new screenshots.
    #[must_use]
    pub fn updates(&self) -> broadcast::Receiver<DeviceUpdate> {
        self.updates.subscribe()
    }

    /// The screen as it changes.
    #[must_use]
    pub fn frames(&self) -> broadcast::Receiver<StreamItem> {
        self.frames.subscribe()
    }

    /// The screen for a viewer joining now: what it needs first (the newest
    /// frame, or the stream's configuration and the packets since its last
    /// key frame), and the screen as it changes after that. The two meet
    /// exactly: a packet missed or decoded twice would break the picture
    /// until the next key frame.
    #[must_use]
    pub fn stream_start(&self) -> (Vec<StreamItem>, broadcast::Receiver<StreamItem>) {
        // Frames are recorded and sent under these locks, so subscribing
        // under them splits the stream between the two parts.
        if self.source().is_some_and(DeviceSource::is_video) {
            let video = lock(&self.video);
            let frames = self.frames.subscribe();
            let mut items = Vec::new();
            let mut config = None;
            if let Some((first, packets)) = video.since_key() {
                items.push(StreamItem::Config(Arc::clone(&first)));
                items.extend(packets.into_iter().map(StreamItem::Packet));
                config = Some(first);
            }
            // A configuration whose key frame is yet to come (the stream just
            // started, or the screen turned) has been sent already.
            if let Some(latest) = video.latest_config()
                && config.is_none_or(|c| !Arc::ptr_eq(&c, &latest))
            {
                items.push(StreamItem::Config(latest));
            }
            (items, frames)
        } else {
            let recording = lock(self.jpeg(self.source().unwrap_or(DeviceSource::Chromium)));
            let frames = self.frames.subscribe();
            (
                recording
                    .latest()
                    .map(StreamItem::Jpeg)
                    .into_iter()
                    .collect(),
                frames,
            )
        }
    }

    fn source(&self) -> Option<DeviceSource> {
        lock(&self.state).source
    }

    /// The JPEG recording of `source`: Chromium's, or the iOS Simulator's.
    /// Android records H.264 in `video`.
    fn jpeg(&self, source: DeviceSource) -> &Mutex<Recording> {
        if source == DeviceSource::Ios {
            &self.ios_recording
        } else {
            &self.recording
        }
    }

    /// Whose recording to serve: the source's, unless it recorded nothing and
    /// another one did. Each source keeps its own.
    fn recorded(&self) -> Option<DeviceSource> {
        let has = |source: DeviceSource| {
            if source.is_video() {
                lock(&self.video).info().frames > 0
            } else {
                lock(self.jpeg(source)).info().frames > 0
            }
        };
        let source = self.source()?;
        if has(source) {
            return Some(source);
        }
        let others = [
            DeviceSource::Chromium,
            DeviceSource::Android,
            DeviceSource::Ios,
        ];
        Some(
            others
                .into_iter()
                .find(|&other| other != source && has(other))
                .unwrap_or(source),
        )
    }

    /// The screen as a request left it, for its screenshot. Chromium sends
    /// a frame as it paints, so the newest one is the screen now. A
    /// simulator's screenshot arrives some 0.3 s after the moment it shows,
    /// so the moment waits for the first one from after it (or 1.5 s).
    async fn settled_moment(&self) -> Option<Moment> {
        if self.source() != Some(DeviceSource::Ios) {
            return self.moment(u64::MAX, Pick::At);
        }
        let target = now_ms();
        // A screenshot is passed on once the next one is taken: up to about
        // twice the time one takes after the moment it shows.
        let deadline = Instant::now() + Duration::from_millis(1500);
        while lock(&self.ios_recording)
            .latest()
            .is_none_or(|f| f.at_ms < target)
            && Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.moment(target, Pick::At)
    }

    #[must_use]
    pub fn frame(&self, at_ms: u64, pick: Pick) -> Option<Arc<Frame>> {
        let source = self.recorded().unwrap_or(DeviceSource::Chromium);
        lock(self.jpeg(source)).pick(at_ms, pick)
    }

    /// The recorded screen at a moment: a JPEG for Chromium and an iOS
    /// Simulator, a clip to decode for Android.
    #[must_use]
    pub fn moment(&self, at_ms: u64, pick: Pick) -> Option<Moment> {
        if self.recorded().is_some_and(DeviceSource::is_video) {
            let (at_ms, data) = lock(&self.video).clip(at_ms, pick)?;
            Some(Moment {
                at_ms,
                data,
                mime: CLIP_TYPE,
            })
        } else {
            let frame = self.frame(at_ms, pick)?;
            Some(Moment {
                at_ms: frame.at_ms,
                data: frame.jpeg.clone(),
                mime: "image/jpeg",
            })
        }
    }

    /// The Android devices adb sees.
    pub async fn android_devices(&self) -> Result<Vec<AndroidDevice>, DeviceError> {
        let tools = self.android.as_ref().ok_or(DeviceError::NoAndroid)?;
        android::devices(&tools.adb)
            .await
            .map_err(DeviceError::Android)
    }

    /// Chromium's newest frame.
    #[must_use]
    pub fn latest_frame(&self) -> Option<Arc<Frame>> {
        lock(&self.recording).latest()
    }

    #[must_use]
    pub fn screenshots(&self) -> Vec<ScreenshotInfo> {
        lock(&self.screenshots).list()
    }

    #[must_use]
    pub fn screenshot(&self, id: u64) -> Option<(ScreenshotInfo, Bytes)> {
        lock(&self.screenshots).get(id)
    }

    pub fn set_screenshots(&self, enabled: bool) -> DeviceStatus {
        self.screenshots_on.store(enabled, Ordering::Relaxed);
        self.announce()
    }

    fn announce(&self) -> DeviceStatus {
        let status = self.status();
        let _ = self
            .updates
            .send(DeviceUpdate::Status(Box::new(status.clone())));
        status
    }

    fn set_state(&self, change: impl FnOnce(&mut State)) -> DeviceStatus {
        change(&mut lock(&self.state));
        self.announce()
    }

    /// Launches Chromium on `request.url`. The launch runs on its own, so a
    /// caller that goes away doesn't leave it half done, and [`Device::stop`]
    /// cancels it.
    pub async fn start(
        self: &Arc<Self>,
        request: StartBrowserRequest,
    ) -> Result<DeviceStatus, DeviceError> {
        request.viewport.validate().map_err(DeviceError::Invalid)?;
        let url = match &request.url {
            Some(url) => checked_url(url)?,
            None => "about:blank".to_owned(),
        };
        let path = self.chromium.clone().ok_or(DeviceError::NoChromium)?;
        let cancel = self
            .begin(DeviceSource::Chromium, Some(request.viewport))
            .await?;
        let device = Arc::clone(self);
        let launch = {
            let device = Arc::clone(self);
            let url = url.clone();
            async move { device.launch(&path, &url, request.viewport).await }
        };
        tokio::spawn(async move { device.launch_into(launch, Some(url), cancel).await })
            .await
            .unwrap_or_else(|err| Err(DeviceError::Launch(err.to_string())))
    }

    /// Mirrors an Android device, opening `request.url` in its browser.
    pub async fn start_android(
        self: &Arc<Self>,
        request: StartAndroidRequest,
    ) -> Result<DeviceStatus, DeviceError> {
        let url = request.url.as_deref().map(checked_url).transpose()?;
        let tools = self.android.clone().ok_or(DeviceError::NoAndroid)?;
        let serial = match request.serial.filter(|s| !s.trim().is_empty()) {
            Some(serial) => serial,
            None => only_device(
                &android::devices(&tools.adb)
                    .await
                    .map_err(DeviceError::Android)?,
            )?,
        };
        let cancel = self.begin(DeviceSource::Android, None).await?;
        let device = Arc::clone(self);
        let launch = {
            let device = Arc::clone(self);
            let url = url.clone();
            async move { device.launch_android(&tools, &serial, url.as_deref()).await }
        };
        tokio::spawn(async move { device.launch_into(launch, url, cancel).await })
            .await
            .unwrap_or_else(|err| Err(DeviceError::Android(err.to_string())))
    }

    /// The iOS Simulators `simctl` knows.
    pub async fn ios_devices(&self) -> Result<Vec<IosDevice>, DeviceError> {
        let tools = self.ios.as_ref().ok_or(DeviceError::NoIos)?;
        ios::devices(&tools.simctl).await.map_err(DeviceError::Ios)
    }

    /// Shows an iOS Simulator, booting it if it isn't running, and opens
    /// `request.url` in its Safari.
    pub async fn start_ios(
        self: &Arc<Self>,
        request: StartIosRequest,
    ) -> Result<DeviceStatus, DeviceError> {
        let url = request.url.as_deref().map(checked_url).transpose()?;
        let tools = self.ios.clone().ok_or(DeviceError::NoIos)?;
        // A simulator the last start booted may still be shutting down; the
        // list would call it running.
        cleanup::settle(Duration::from_secs(10)).await;
        let devices = ios::devices(&tools.simctl)
            .await
            .map_err(DeviceError::Ios)?;
        let device = match request.udid.filter(|u| !u.trim().is_empty()) {
            Some(udid) => devices
                .iter()
                .find(|d| d.udid.eq_ignore_ascii_case(udid.trim()))
                .ok_or_else(|| DeviceError::Invalid(format!("no iOS Simulator {udid}")))?,
            None => ios::only_device(&devices).map_err(DeviceError::Invalid)?,
        }
        .clone();
        let cancel = self.begin(DeviceSource::Ios, None).await?;
        let device_arc = Arc::clone(self);
        let launch = {
            let this = Arc::clone(self);
            let url = url.clone();
            async move { this.launch_ios(&tools, &device, url.as_deref()).await }
        };
        tokio::spawn(async move { device_arc.launch_into(launch, url, cancel).await })
            .await
            .unwrap_or_else(|err| Err(DeviceError::Ios(err.to_string())))
    }

    /// Marks `source` as starting, unless something runs or starts already.
    async fn begin(
        &self,
        source: DeviceSource,
        viewport: Option<Viewport>,
    ) -> Result<CancellationToken, DeviceError> {
        let cancel = CancellationToken::new();
        {
            let running = self.running.lock().await;
            let mut launching = lock(&self.launching);
            if self.closed.load(Ordering::Acquire) || self.stopping.load(Ordering::Acquire) > 0 {
                return Err(DeviceError::Stopped);
            }
            if running.is_some() || launching.is_some() {
                return Err(DeviceError::Running);
            }
            *launching = Some(cancel.clone());
            self.launches.fetch_add(1, Ordering::AcqRel);
            // Under the same locks, so a stop can't slip in before it.
            let mut state = lock(&self.state);
            state.source = Some(source);
            state.browser = BrowserState::Starting;
            state.error = None;
            state.viewport = viewport;
            state.serial = None;
            state.name = None;
            // The last device's address isn't this one's, to reload.
            state.url = None;
        }
        // A finger or key left down on the last device is not down on this one.
        self.touching.store(false, Ordering::Relaxed);
        lock(&self.keys_down).clear();
        self.announce();
        Ok(cancel)
    }

    async fn launch_into(
        self: Arc<Self>,
        launch: impl Future<Output = Result<Running, DeviceError>>,
        url: Option<String>,
        cancel: CancellationToken,
    ) -> Result<DeviceStatus, DeviceError> {
        // Counted from `begin` until this returns, a panic included, so a
        // stop waits for a cancelled launch to let go of what it set up.
        let _counted = Counted(&self.launches);
        let launched = tokio::select! {
            launched = launch => Some(launched),
            // Dropping the launch kills the browser or the mirror.
            () = cancel.cancelled() => None,
        };
        let mut running = self.running.lock().await;
        lock(&self.launching).take();
        match launched {
            Some(Ok(started)) if !cancel.is_cancelled() => {
                *running = Some(started);
                Ok(self.set_state(|s| {
                    s.browser = BrowserState::Running;
                    if url.is_some() {
                        s.url = url;
                    }
                }))
            }
            Some(Ok(started)) => {
                drop(running);
                shut(started).await;
                Err(DeviceError::Stopped)
            }
            None => Err(DeviceError::Stopped),
            Some(Err(err)) => {
                let message = match &err {
                    DeviceError::Launch(message)
                    | DeviceError::Android(message)
                    | DeviceError::Ios(message) => message.clone(),
                    other => other.to_string(),
                };
                self.set_state(|s| {
                    s.browser = BrowserState::Failed;
                    s.error = Some(message);
                });
                Err(err)
            }
        }
    }

    async fn launch_android(
        self: &Arc<Self>,
        tools: &Tools,
        serial: &str,
        url: Option<&str>,
    ) -> Result<Running, DeviceError> {
        let version = android::server_version(&tools.server)
            .await
            .map_err(DeviceError::Android)?;
        let (mirror, events) = Mirror::start(tools, &version, serial, &self.reverse)
            .await
            .map_err(DeviceError::Android)?;
        let mirror = Arc::new(mirror);
        self.set_state(|s| {
            s.serial = Some(mirror.serial.clone());
            s.name = Some(mirror.name.clone());
        });
        if let Some(url) = url
            && let Err(err) = mirror.open(url).await
        {
            mirror.stop().await;
            return Err(DeviceError::Android(err));
        }
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let pump = tokio::spawn(Arc::clone(self).android_pump(events, generation));
        Ok(Running {
            engine: Engine::Android(mirror),
            pump,
            generation,
        })
    }

    async fn launch_ios(
        self: &Arc<Self>,
        tools: &ios::Tools,
        device: &IosDevice,
        url: Option<&str>,
    ) -> Result<Running, DeviceError> {
        let (simulator, events) = Simulator::start(tools, device)
            .await
            .map_err(DeviceError::Ios)?;
        let simulator = Arc::new(simulator);
        self.set_state(|s| {
            s.serial = Some(simulator.udid.clone());
            s.name = Some(simulator.name.clone());
        });
        if let Some(url) = url
            && let Err(err) = simulator.open(url).await
        {
            simulator.stop().await;
            return Err(DeviceError::Ios(err));
        }
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let pump = tokio::spawn(Arc::clone(self).ios_pump(events, generation));
        Ok(Running {
            engine: Engine::Ios(simulator),
            pump,
            generation,
        })
    }

    /// Records the simulator's screenshots until they stop coming.
    async fn ios_pump(
        self: Arc<Self>,
        mut shots: mpsc::Receiver<Result<ios::Shot, String>>,
        generation: u64,
    ) {
        let mut reported = Instant::now();
        let mut ended = None;
        while let Some(shot) = shots.recv().await {
            match shot {
                Ok(shot) => {
                    if let Some((width, height)) = jpeg_size(&shot.jpeg) {
                        let size = Viewport {
                            width,
                            height,
                            scale: 1.0,
                            mobile: true,
                        };
                        if lock(&self.state).viewport != Some(size) {
                            self.set_state(|s| s.viewport = Some(size));
                        }
                    }
                    {
                        let mut recording = lock(&self.ios_recording);
                        let frame = recording.push(Frame {
                            at_ms: shot.at_ms,
                            jpeg: shot.jpeg,
                        });
                        let _ = self.frames.send(StreamItem::Jpeg(frame));
                    }
                    if reported.elapsed() >= RECORDING_REPORT {
                        reported = Instant::now();
                        self.announce();
                    }
                }
                Err(err) => {
                    ended = Some(err);
                    break;
                }
            }
        }
        let device = Arc::clone(&self);
        let why = ended.unwrap_or_else(|| "the simulator's screen stopped".to_owned());
        tokio::spawn(async move { device.lost(generation, why).await });
    }

    /// Records what the device sends until its stream ends.
    async fn android_pump(
        self: Arc<Self>,
        mut events: mpsc::Receiver<Result<VideoEvent, String>>,
        generation: u64,
    ) {
        let mut size = (0, 0);
        let mut reported = Instant::now();
        let mut ended = None;
        while let Some(event) = events.recv().await {
            match event {
                Ok(VideoEvent::Session { width, height }) => {
                    size = (width, height);
                    self.touching.store(false, Ordering::Relaxed);
                    self.set_state(|s| {
                        s.viewport = Some(Viewport {
                            width,
                            height,
                            scale: 1.0,
                            mobile: true,
                        });
                    });
                }
                Ok(VideoEvent::Config(data)) => {
                    let Some(codec) = video::h264_codec(&data) else {
                        debug!("a configuration without an SPS");
                        continue;
                    };
                    // Sent under the recording's lock, as every packet is, so
                    // a viewer joining gets each once (see `stream_start`).
                    let mut video = lock(&self.video);
                    let config = video.push_config(VideoConfig {
                        at_ms: now_ms(),
                        codec,
                        width: size.0,
                        height: size.1,
                        data,
                    });
                    let _ = self.frames.send(StreamItem::Config(config));
                }
                Ok(VideoEvent::Packet { key, data }) => {
                    {
                        let mut video = lock(&self.video);
                        let packet = video.push(Packet {
                            at_ms: now_ms(),
                            key,
                            data,
                        });
                        if let Some(packet) = packet {
                            let _ = self.frames.send(StreamItem::Packet(packet));
                        }
                    }
                    if reported.elapsed() >= RECORDING_REPORT {
                        reported = Instant::now();
                        self.announce();
                    }
                }
                Err(err) => {
                    ended = Some(err);
                    break;
                }
            }
        }
        let device = Arc::clone(&self);
        let why = ended.unwrap_or_else(|| "the device stopped sending its screen".to_owned());
        tokio::spawn(async move { device.lost(generation, why).await });
    }

    async fn launch(
        self: &Arc<Self>,
        path: &std::path::Path,
        url: &str,
        viewport: Viewport,
    ) -> Result<Running, DeviceError> {
        let (chromium, endpoint) = Chromium::launch(path, &viewport)
            .await
            .map_err(|e| DeviceError::Launch(e.to_string()))?;
        let (cdp, events) = Cdp::connect(&endpoint).await?;
        let version = cdp.call("Browser.getVersion", json!({}), None).await?;
        let agent = Agent::from_version(version["userAgent"].as_str().unwrap_or_default());
        let targets = cdp.call("Target.getTargets", json!({}), None).await?;
        let target = targets["targetInfos"]
            .as_array()
            .and_then(|all| all.iter().find(|t| t["type"] == "page"))
            .and_then(|t| t["targetId"].as_str())
            .ok_or_else(|| DeviceError::Launch("Chromium opened no page".to_owned()))?
            .to_owned();
        let attached = cdp
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target, "flatten": true }),
                None,
            )
            .await?;
        let session = attached["sessionId"]
            .as_str()
            .ok_or_else(|| DeviceError::Launch("no DevTools session".to_owned()))?
            .to_owned();
        let page = Some(session.as_str());
        cdp.call("Page.enable", json!({}), page).await?;
        // For crash reports; a browser without it still works.
        let _ = cdp.call("Inspector.enable", json!({}), page).await;
        let tree = cdp.call("Page.getFrameTree", json!({}), page).await?;
        let main_frame = tree["frameTree"]["frame"]["id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        apply_viewport(&cdp, &session, &viewport, &agent).await?;
        cdp.call("Page.navigate", json!({ "url": url }), page)
            .await?;

        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let pump = tokio::spawn(Arc::clone(self).pump(
            Arc::clone(&cdp),
            session.clone(),
            main_frame,
            events,
            generation,
        ));
        Ok(Running {
            engine: Engine::Chromium(Box::new(Browser {
                cdp,
                session,
                chromium,
                agent,
            })),
            pump,
            generation,
        })
    }

    /// Handles what Chromium reports until the connection goes.
    async fn pump(
        self: Arc<Self>,
        cdp: Arc<Cdp>,
        session: String,
        main_frame: String,
        mut events: mpsc::UnboundedReceiver<CdpEvent>,
        generation: u64,
    ) {
        let mut reported = Instant::now();
        let mut crashed = false;
        while let Some(event) = events.recv().await {
            if event.session.as_deref() != Some(session.as_str()) {
                if event.method == "Target.detachedFromTarget"
                    && event.params["sessionId"] == session.as_str()
                {
                    break;
                }
                continue;
            }
            match event.method.as_str() {
                "Page.screencastFrame" => {
                    let params = &event.params;
                    let ack = params["sessionId"].clone();
                    let painted = params["metadata"]["timestamp"]
                        .as_f64()
                        .filter(|t| t.is_finite() && *t > 0.0)
                        .map_or_else(now_ms, seconds_to_ms);
                    if let Some(jpeg) = params["data"]
                        .as_str()
                        .and_then(|data| STANDARD.decode(data).ok())
                    {
                        let mut recording = lock(&self.recording);
                        let frame = recording.push(Frame {
                            at_ms: painted,
                            jpeg: jpeg.into(),
                        });
                        let _ = self.frames.send(StreamItem::Jpeg(frame));
                    }
                    if let Err(err) = cdp
                        .call(
                            "Page.screencastFrameAck",
                            json!({ "sessionId": ack }),
                            Some(&session),
                        )
                        .await
                    {
                        debug!(error = %err, "screencast ack failed");
                    }
                    if reported.elapsed() >= RECORDING_REPORT {
                        reported = Instant::now();
                        self.announce();
                    }
                }
                "Page.frameNavigated" if event.params["frame"]["parentId"].is_null() => {
                    if std::mem::take(&mut crashed) {
                        self.recover(&cdp, &session).await;
                    }
                    let frame = &event.params["frame"];
                    let url = format!(
                        "{}{}",
                        frame["url"].as_str().unwrap_or_default(),
                        frame["urlFragment"].as_str().unwrap_or_default()
                    );
                    self.set_state(|s| s.url = Some(url));
                }
                "Page.navigatedWithinDocument"
                    if event.params["frameId"] == main_frame.as_str() =>
                {
                    let url = event.params["url"].as_str().map(str::to_owned);
                    self.set_state(|s| s.url = url);
                }
                // Nobody can answer a dialog in a headless browser, and while
                // one is open the page takes no input: every input call would
                // wait for its timeout. Accept it, as a person mostly would.
                "Page.javascriptDialogOpening" => {
                    if let Err(err) = cdp
                        .call(
                            "Page.handleJavaScriptDialog",
                            json!({ "accept": true }),
                            Some(&session),
                        )
                        .await
                    {
                        debug!(error = %err, "could not answer a dialog");
                    }
                }
                "Inspector.targetCrashed" => {
                    crashed = true;
                    self.set_state(|s| {
                        s.error = Some("the page crashed; Reload brings it back".to_owned());
                    });
                }
                _ => {}
            }
        }
        let device = Arc::clone(&self);
        tokio::spawn(async move { device.lost(generation, "Chromium exited".to_owned()).await });
    }

    /// The connection to the device went away without being asked to.
    async fn lost(&self, generation: u64, why: String) {
        let mut running = self.running.lock().await;
        if running.as_ref().is_none_or(|r| r.generation != generation) {
            return;
        }
        if let Some(gone) = running.take() {
            shut(gone).await;
        }
        self.set_state(|s| {
            s.browser = BrowserState::Failed;
            s.error = Some(why);
            s.serial = None;
            s.name = None;
        });
    }

    /// A page that crashed came back on a fresh renderer, without the
    /// emulated screen; lays it out again.
    async fn recover(&self, cdp: &Cdp, session: &str) {
        let viewport = lock(&self.state).viewport;
        let agent = match self.running.lock().await.as_ref().map(|r| &r.engine) {
            Some(Engine::Chromium(browser)) => Some(browser.agent.clone()),
            _ => None,
        };
        if let (Some(viewport), Some(agent)) = (viewport, agent) {
            let _resizing = self.resizing.lock().await;
            if let Err(err) = apply_viewport(cdp, session, &viewport, &agent).await {
                debug!(error = %err, "could not lay the page out again after a crash");
            }
        }
        self.set_state(|s| s.error = None);
    }

    /// The browser's process id, while it runs.
    pub async fn browser_pid(&self) -> Option<u32> {
        match self.running.lock().await.as_ref().map(|r| &r.engine) {
            Some(Engine::Chromium(browser)) => browser.chromium.pid(),
            _ => None,
        }
    }

    /// Stops the device for good, as Vulna shuts down: a start that is
    /// still on its way is refused rather than left running.
    pub async fn close(&self) -> DeviceStatus {
        self.closed.store(true, Ordering::Release);
        self.stop().await
    }

    /// Closes the browser, or cancels its launch. The recording and
    /// screenshots stay.
    pub async fn stop(&self) -> DeviceStatus {
        // Taken under the lock `begin` holds, so no start gets past it now.
        let _stopping = {
            let _launching = lock(&self.launching);
            self.stopping.fetch_add(1, Ordering::AcqRel);
            Counted(&self.stopping)
        };
        if let Some(launch) = lock(&self.launching).take() {
            launch.cancel();
        }
        let mut running = self.running.lock().await;
        if let Some(gone) = running.take() {
            shut(gone).await;
        }
        drop(running);
        // A cancelled launch lets go of what it set up as it ends, and an
        // Android one cleans up on a thread of its own: wait for both, so
        // quitting right after doesn't cut them short.
        let deadline = tokio::time::Instant::now() + STOP_TIMEOUT;
        while self.launches.load(Ordering::Acquire) > 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        cleanup::settle(deadline.saturating_duration_since(tokio::time::Instant::now())).await;
        self.set_state(|s| {
            s.browser = BrowserState::Stopped;
            s.error = None;
            s.url = None;
            s.serial = None;
            s.name = None;
        })
    }

    /// Passes input or navigation to the device.
    pub async fn command(&self, command: DeviceCommand) -> Result<(), DeviceError> {
        let handle = {
            let running = self.running.lock().await;
            match &running.as_ref().ok_or(DeviceError::NotRunning)?.engine {
                Engine::Chromium(browser) => Handle::Chromium {
                    cdp: Arc::clone(&browser.cdp),
                    session: browser.session.clone(),
                    agent: browser.agent.clone(),
                },
                Engine::Android(mirror) => Handle::Android(Arc::clone(mirror)),
                Engine::Ios(simulator) => Handle::Ios(Arc::clone(simulator)),
            }
        };
        match handle {
            Handle::Chromium {
                cdp,
                session,
                agent,
            } => self.browser_command(&cdp, &session, &agent, command).await,
            Handle::Android(mirror) => self.android_command(&mirror, command).await,
            Handle::Ios(simulator) => self.ios_command(&simulator, command).await,
        }
    }

    async fn android_command(
        &self,
        mirror: &Mirror,
        command: DeviceCommand,
    ) -> Result<(), DeviceError> {
        let screen = lock(&self.state).viewport;
        let messages = android_input(&command, screen, &self.touching, &self.keys_down)?;
        for message in messages {
            mirror.send(&message).await.map_err(DeviceError::Android)?;
        }
        if let DeviceCommand::Navigate { url } = command {
            let url = checked_url(&url)?;
            mirror.open(&url).await.map_err(DeviceError::Android)?;
            self.set_state(|s| s.url = Some(url));
        }
        Ok(())
    }

    async fn ios_command(
        &self,
        simulator: &Simulator,
        command: DeviceCommand,
    ) -> Result<(), DeviceError> {
        let url = match &command {
            DeviceCommand::Navigate { url } => checked_url(url)?,
            DeviceCommand::Reload => lock(&self.state).url.clone().ok_or_else(|| {
                DeviceError::Invalid("open an address first, to have one to reload".to_owned())
            })?,
            _ => {
                return Err(DeviceError::Invalid(
                    "an iOS Simulator is view-only: Vulna can't send it taps or keys".to_owned(),
                ));
            }
        };
        simulator.open(&url).await.map_err(DeviceError::Ios)?;
        self.set_state(|s| s.url = Some(url));
        Ok(())
    }

    async fn browser_command(
        &self,
        cdp: &Cdp,
        session: &str,
        agent: &Agent,
        command: DeviceCommand,
    ) -> Result<(), DeviceError> {
        let page = Some(session);
        let touch = lock(&self.state).viewport.is_some_and(|v| v.mobile);
        let input = if touch {
            touch_input(&command, &self.touching)
        } else {
            input(&command).map(Dispatch::from)
        };
        match input {
            Some(Dispatch::Send(method, params)) => {
                cdp.call(method, params, page).await?;
                return Ok(());
            }
            Some(Dispatch::Skip) => return Ok(()),
            None => {}
        }
        match command {
            DeviceCommand::Mouse { .. } | DeviceCommand::Key { .. } => {}
            DeviceCommand::Navigate { url } => {
                let url = checked_url(&url)?;
                cdp.call("Page.navigate", json!({ "url": url }), page)
                    .await?;
            }
            DeviceCommand::Reload => {
                cdp.call("Page.reload", json!({}), page).await?;
            }
            DeviceCommand::Back | DeviceCommand::Forward => {
                let step: i64 = if matches!(command, DeviceCommand::Back) {
                    -1
                } else {
                    1
                };
                let history = cdp
                    .call("Page.getNavigationHistory", json!({}), page)
                    .await?;
                let current = history["currentIndex"].as_i64().unwrap_or(0);
                if let Some(entry) = history["entries"]
                    .as_array()
                    .and_then(|all| all.get(usize::try_from(current + step).ok()?))
                {
                    cdp.call(
                        "Page.navigateToHistoryEntry",
                        json!({ "entryId": entry["id"] }),
                        page,
                    )
                    .await?;
                }
            }
            DeviceCommand::Viewport { viewport } => {
                viewport.validate().map_err(DeviceError::Invalid)?;
                let _resizing = self.resizing.lock().await;
                self.touching.store(false, Ordering::Relaxed);
                apply_viewport(cdp, session, &viewport, agent).await?;
                self.set_state(|s| s.viewport = Some(viewport));
            }
        }
        Ok(())
    }

    /// Takes a screenshot of what the screen shows a moment after `event`,
    /// when screenshots are on, the browser runs, a module fired on the
    /// request and the last screenshot is old enough.
    pub fn on_request(self: &Arc<Self>, event: &RequestEvent, run_id: u64) {
        if !self.screenshots_on.load(Ordering::Relaxed)
            || event.applied.is_empty()
            || lock(&self.state).browser != BrowserState::Running
        {
            return;
        }
        {
            let mut last = lock(&self.last_shot);
            if last.is_some_and(|at| at.elapsed() < SCREENSHOT_INTERVAL) {
                return;
            }
            *last = Some(Instant::now());
        }
        let info = ScreenshotInfo {
            id: 0,
            seq: event.seq,
            run_id,
            request_ms: event.started_at_ms,
            at_ms: 0,
            method: event.method.clone(),
            path: event.path.clone(),
            status: event.status,
            tags: event.applied.iter().map(|a| a.tag.clone()).collect(),
            bytes: 0,
        };
        let device = Arc::clone(self);
        let generation = self.generation.load(Ordering::Relaxed);
        tokio::spawn(async move {
            tokio::time::sleep(SCREENSHOT_SETTLE).await;
            // Switched off, stopped or restarted meanwhile: the screen isn't
            // what the request led to.
            if !device.screenshots_on.load(Ordering::Relaxed)
                || lock(&device.state).browser != BrowserState::Running
                || device.generation.load(Ordering::Relaxed) != generation
            {
                return;
            }
            let Some(now) = device.settled_moment().await else {
                return;
            };
            let info = lock(&device.screenshots).push(
                ScreenshotInfo {
                    at_ms: now.at_ms,
                    ..info
                },
                now.data,
            );
            let _ = device.updates.send(DeviceUpdate::Screenshot(info));
            device.announce();
        });
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a finite, positive Unix time in seconds fits in u64 milliseconds"
)]
fn seconds_to_ms(seconds: f64) -> u64 {
    (seconds * 1000.0) as u64
}

/// Asks a browser to close, or stops mirroring, and makes sure it does.
async fn shut(gone: Running) {
    gone.pump.abort();
    match gone.engine {
        Engine::Chromium(browser) => {
            let _ = tokio::time::timeout(
                STOP_TIMEOUT,
                browser.cdp.call("Browser.close", json!({}), None),
            )
            .await;
            browser.chromium.close().await;
        }
        Engine::Android(mirror) => mirror.stop().await,
        Engine::Ios(simulator) => simulator.stop().await,
    }
}

/// The one device adb lists as ready.
fn only_device(devices: &[AndroidDevice]) -> Result<String, DeviceError> {
    let ready: Vec<&AndroidDevice> = devices.iter().filter(|d| d.state == "device").collect();
    match ready.as_slice() {
        [one] => Ok(one.serial.clone()),
        [] => Err(DeviceError::Invalid(
            "adb sees no device; start an emulator or plug a phone in with USB debugging on"
                .to_owned(),
        )),
        _ => Err(DeviceError::Invalid(format!(
            "adb sees {} devices; pick one by serial",
            ready.len()
        ))),
    }
}

/// A JPEG's width and height, from its frame header.
fn jpeg_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    while at + 9 < jpeg.len() {
        if jpeg[at] != 0xff {
            return None;
        }
        // Fill bytes may come before a marker.
        if jpeg[at + 1] == 0xff {
            at += 1;
            continue;
        }
        let marker = jpeg[at + 1];
        let length = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        // SOF0 to SOF15, other than DHT (C4), JPG (C8) and DAC (CC).
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let height = u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]]);
            let width = u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]);
            return (width > 0 && height > 0).then(|| (u32::from(width), u32::from(height)));
        }
        at += 2 + length;
    }
    None
}

/// Takes one off a count when dropped.
struct Counted<'a>(&'a AtomicU64);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The control messages for a command on an Android screen of `screen`'s
/// size: pointer input is a finger, keys are key codes or typed text.
fn android_input(
    command: &DeviceCommand,
    screen: Option<Viewport>,
    touching: &AtomicBool,
    keys_down: &Mutex<std::collections::HashSet<u32>>,
) -> Result<Vec<Vec<u8>>, DeviceError> {
    let size = || -> Result<(u16, u16), DeviceError> {
        let screen = screen.ok_or_else(|| DeviceError::Invalid("no screen yet".to_owned()))?;
        Ok((
            u16::try_from(screen.width).unwrap_or(u16::MAX),
            u16::try_from(screen.height).unwrap_or(u16::MAX),
        ))
    };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "clamped to the screen first"
    )]
    let pixel = |value: f64, max: u16| finite(value).clamp(0.0, f64::from(max)).round() as i32;
    Ok(match command {
        DeviceCommand::Mouse {
            action,
            x,
            y,
            delta_x,
            delta_y,
            ..
        } => {
            let (w, h) = size()?;
            let (px, py) = (pixel(*x, w), pixel(*y, h));
            let finger = |touch| android::touch(touch, px, py, w, h).to_vec();
            match action {
                MouseAction::Down => {
                    touching.store(true, Ordering::Relaxed);
                    vec![finger(Touch::Down)]
                }
                MouseAction::Move if touching.load(Ordering::Relaxed) => vec![finger(Touch::Move)],
                MouseAction::Up if touching.swap(false, Ordering::Relaxed) => {
                    vec![finger(Touch::Up)]
                }
                MouseAction::Move | MouseAction::Up => Vec::new(),
                // A wheel notch is about 100 pixels; Android scrolls up for
                // positive values.
                MouseAction::Wheel => vec![
                    android::scroll(
                        px,
                        py,
                        w,
                        h,
                        -finite(delta_x.unwrap_or(0.0)) / 100.0,
                        -finite(delta_y.unwrap_or(0.0)) / 100.0,
                    )
                    .to_vec(),
                ],
            }
        }
        DeviceCommand::Key {
            action,
            key,
            text,
            modifiers,
            ..
        } => {
            let meta = android::meta_state(modifiers.unwrap_or(0));
            let down = *action == KeyAction::Down;
            match (
                android::keycode(key),
                text.as_deref().filter(|t| !t.is_empty()),
            ) {
                (Some(code), _) => vec![android::key(down, code, meta).to_vec()],
                (None, Some(text)) if down => android::type_text(text),
                // A shortcut such as Ctrl+A types nothing; it is a key press,
                // and its release follows even when Ctrl went up first.
                (None, None) => match android::shortcut_keycode(key) {
                    Some(code) if down && modifiers.unwrap_or(0) & 0b111 != 0 => {
                        lock(keys_down).insert(code);
                        vec![android::key(true, code, meta).to_vec()]
                    }
                    Some(code) if !down && lock(keys_down).remove(&code) => {
                        vec![android::key(false, code, meta).to_vec()]
                    }
                    // Browsers on a Mac send no key-up for a key let go while
                    // ⌘ is held, so letting go of the modifier releases them.
                    None if !down && matches!(key.as_str(), "Control" | "Meta" | "Alt") => {
                        lock(keys_down)
                            .drain()
                            .map(|code| android::key(false, code, meta).to_vec())
                            .collect()
                    }
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            }
        }
        DeviceCommand::Back => vec![android::back(true).to_vec(), android::back(false).to_vec()],
        DeviceCommand::Forward => vec![
            android::key(true, 125, 0).to_vec(),
            android::key(false, 125, 0).to_vec(),
        ],
        // F5 reloads in Chrome for Android.
        DeviceCommand::Reload => vec![
            android::key(true, 135, 0).to_vec(),
            android::key(false, 135, 0).to_vec(),
        ],
        DeviceCommand::Navigate { .. } => Vec::new(),
        DeviceCommand::Viewport { .. } => {
            return Err(DeviceError::Invalid(
                "an Android device keeps its own screen size".to_owned(),
            ));
        }
    })
}

fn finite(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

/// What to send for a piece of input.
#[derive(Debug, PartialEq)]
enum Dispatch {
    Send(&'static str, Value),
    /// Input that means nothing here, such as hovering on a touch screen.
    Skip,
}

impl From<(&'static str, Value)> for Dispatch {
    fn from((method, params): (&'static str, Value)) -> Self {
        Self::Send(method, params)
    }
}

/// What a mouse or keyboard command does on a touch screen: presses and
/// drags are a finger (synthesised touch for mouse events hangs Chromium's
/// input queue), hovering does nothing, and the wheel still scrolls. `None`
/// for other commands.
fn touch_input(command: &DeviceCommand, touching: &AtomicBool) -> Option<Dispatch> {
    let DeviceCommand::Mouse {
        action,
        x,
        y,
        modifiers,
        ..
    } = command
    else {
        return input(command).map(Dispatch::from);
    };
    let point = json!([{ "x": finite(*x), "y": finite(*y) }]);
    let modifiers = modifiers.unwrap_or(0);
    let touch = |kind: &str, points: Value| {
        Dispatch::Send(
            "Input.dispatchTouchEvent",
            json!({ "type": kind, "touchPoints": points, "modifiers": modifiers }),
        )
    };
    Some(match action {
        MouseAction::Down => {
            touching.store(true, Ordering::Relaxed);
            touch("touchStart", point)
        }
        MouseAction::Move if touching.load(Ordering::Relaxed) => touch("touchMove", point),
        MouseAction::Up if touching.swap(false, Ordering::Relaxed) => touch("touchEnd", json!([])),
        MouseAction::Move | MouseAction::Up => Dispatch::Skip,
        MouseAction::Wheel => input(command).map_or(Dispatch::Skip, Dispatch::from),
    })
}

/// The CDP call for a mouse or keyboard command.
fn input(command: &DeviceCommand) -> Option<(&'static str, Value)> {
    match command {
        DeviceCommand::Mouse {
            action,
            x,
            y,
            button,
            click_count,
            modifiers,
            delta_x,
            delta_y,
        } => {
            let kind = match action {
                MouseAction::Down => "mousePressed",
                MouseAction::Up => "mouseReleased",
                MouseAction::Move => "mouseMoved",
                MouseAction::Wheel => "mouseWheel",
            };
            let button = match button.unwrap_or_default() {
                MouseButton::None => "none",
                MouseButton::Left => "left",
                MouseButton::Middle => "middle",
                MouseButton::Right => "right",
            };
            let pressing = matches!(action, MouseAction::Down | MouseAction::Up);
            Some((
                "Input.dispatchMouseEvent",
                json!({
                    "type": kind,
                    "x": finite(*x),
                    "y": finite(*y),
                    "button": button,
                    "clickCount": click_count.unwrap_or(u32::from(pressing)),
                    "modifiers": modifiers.unwrap_or(0),
                    "deltaX": finite(delta_x.unwrap_or(0.0)),
                    "deltaY": finite(delta_y.unwrap_or(0.0)),
                }),
            ))
        }
        DeviceCommand::Key {
            action,
            key,
            code,
            text,
            key_code,
            modifiers,
        } => {
            let text = text.as_deref().filter(|t| !t.is_empty());
            let kind = match (action, text) {
                (KeyAction::Up, _) => "keyUp",
                (KeyAction::Down, Some(_)) => "keyDown",
                (KeyAction::Down, None) => "rawKeyDown",
            };
            let mut params = json!({
                "type": kind,
                "key": key,
                "code": code,
                "modifiers": modifiers.unwrap_or(0),
                "windowsVirtualKeyCode": key_code.unwrap_or(0),
            });
            if let Some(text) = text {
                params["text"] = Value::from(text);
                params["unmodifiedText"] = Value::from(text);
            }
            Some(("Input.dispatchKeyEvent", params))
        }
        _ => None,
    }
}

/// Lays the page out for `viewport` and restarts the screencast at its size.
async fn apply_viewport(
    cdp: &Cdp,
    session: &str,
    viewport: &Viewport,
    agent: &Agent,
) -> Result<(), CdpError> {
    let page = Some(session);
    cdp.call(
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": viewport.width,
            "height": viewport.height,
            "deviceScaleFactor": viewport.scale,
            "mobile": viewport.mobile,
        }),
        page,
    )
    .await?;
    cdp.call(
        "Emulation.setTouchEmulationEnabled",
        json!({ "enabled": viewport.mobile, "maxTouchPoints": 5 }),
        page,
    )
    .await?;
    cdp.call(
        "Emulation.setUserAgentOverride",
        json!({ "userAgent": agent.for_viewport(viewport) }),
        page,
    )
    .await?;
    let _ = cdp.call("Page.stopScreencast", json!({}), page).await;
    // Twice the CSS size at most keeps text sharp on a dense screen without
    // recording a phone at three times its size, and a pixel budget keeps a
    // big screen from filling the recording in seconds.
    let pixels = f64::from(viewport.width) * f64::from(viewport.height);
    let density = viewport
        .scale
        .min(2.0)
        .min((MAX_FRAME_PIXELS / pixels).sqrt())
        .max(0.25);
    cdp.call(
        "Page.startScreencast",
        json!({
            "format": "jpeg",
            "quality": 70,
            "maxWidth": (f64::from(viewport.width) * density).round(),
            "maxHeight": (f64::from(viewport.height) * density).round(),
            "everyNthFrame": 1,
        }),
        page,
    )
    .await?;
    Ok(())
}

/// An `http` or `https` URL with a host, or `about:blank`. Chromium parses
/// the rest; this keeps out other schemes and URLs without a host.
fn checked_url(url: &str) -> Result<String, DeviceError> {
    let url = url.trim();
    if url == "about:blank" {
        return Ok(url.to_owned());
    }
    let refuse = || {
        DeviceError::Invalid(format!(
            "the browser opens http and https addresses with a host, got `{url}`"
        ))
    };
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(refuse());
    }
    let lower = url.to_ascii_lowercase();
    let scheme = if lower.starts_with("http://") {
        "http://".len()
    } else if lower.starts_with("https://") {
        "https://".len()
    } else {
        return Err(refuse());
    };
    let rest = &url[scheme..];
    let authority = &rest[..rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len())];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        bracketed
            .split_once(']')
            .map(|(h, _)| h)
            .ok_or_else(refuse)?
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    if host.is_empty() || host.contains(['%', '[', ']', '"', '<', '>', '`', '{', '}', '|', '^']) {
        return Err(refuse());
    }
    Ok(url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_input_into_cdp_calls() {
        let (method, params) = input(&DeviceCommand::Mouse {
            action: MouseAction::Down,
            x: 10.5,
            y: f64::NAN,
            button: Some(MouseButton::Left),
            click_count: None,
            modifiers: Some(8),
            delta_x: None,
            delta_y: None,
        })
        .unwrap();
        assert_eq!(method, "Input.dispatchMouseEvent");
        assert_eq!(params["type"], "mousePressed");
        assert_eq!(params["clickCount"], 1);
        assert_eq!(params["y"], 0.0);
        assert_eq!(params["modifiers"], 8);

        let key = |action, text: Option<&str>| {
            input(&DeviceCommand::Key {
                action,
                key: "a".into(),
                code: "KeyA".into(),
                text: text.map(str::to_owned),
                key_code: Some(65),
                modifiers: None,
            })
            .unwrap()
            .1
        };
        let typed = key(KeyAction::Down, Some("a"));
        assert_eq!(
            (typed["type"].as_str(), typed["text"].as_str()),
            (Some("keyDown"), Some("a"))
        );
        assert_eq!(key(KeyAction::Down, None)["type"], "rawKeyDown");
        assert_eq!(key(KeyAction::Up, Some("a"))["type"], "keyUp");
        assert!(input(&DeviceCommand::Reload).is_none());
    }

    #[test]
    fn a_touch_screen_gets_a_finger() {
        let touching = AtomicBool::new(false);
        let mouse = |action| DeviceCommand::Mouse {
            action,
            x: 5.0,
            y: 6.0,
            button: Some(MouseButton::Left),
            click_count: None,
            modifiers: None,
            delta_x: None,
            delta_y: Some(100.0),
        };
        let kind = |command: &DeviceCommand| match touch_input(command, &touching).unwrap() {
            Dispatch::Send(method, params) => {
                Some((method, params["type"].as_str().unwrap().to_owned()))
            }
            Dispatch::Skip => None,
        };
        assert_eq!(
            kind(&mouse(MouseAction::Move)),
            None,
            "no hover on a touch screen"
        );
        assert_eq!(
            kind(&mouse(MouseAction::Down)),
            Some(("Input.dispatchTouchEvent", "touchStart".to_owned()))
        );
        assert_eq!(
            kind(&mouse(MouseAction::Move)),
            Some(("Input.dispatchTouchEvent", "touchMove".to_owned()))
        );
        assert_eq!(
            kind(&mouse(MouseAction::Up)),
            Some(("Input.dispatchTouchEvent", "touchEnd".to_owned()))
        );
        assert_eq!(kind(&mouse(MouseAction::Up)), None, "no finger to lift");
        assert_eq!(
            kind(&mouse(MouseAction::Wheel)),
            Some(("Input.dispatchMouseEvent", "mouseWheel".to_owned()))
        );
        assert!(touch_input(&DeviceCommand::Reload, &touching).is_none());
    }

    fn listed(serial: &str, state: &str) -> AndroidDevice {
        AndroidDevice {
            serial: serial.into(),
            state: state.into(),
            model: None,
        }
    }

    #[test]
    fn picks_the_only_ready_device() {
        assert_eq!(
            only_device(&[listed("a", "unauthorized"), listed("b", "device")]).unwrap(),
            "b"
        );
        assert!(matches!(only_device(&[]), Err(DeviceError::Invalid(_))));
        assert!(matches!(
            only_device(&[listed("a", "device"), listed("b", "device")]),
            Err(DeviceError::Invalid(_))
        ));
    }

    #[test]
    fn android_input_is_a_finger_and_key_codes() {
        let touching = AtomicBool::new(false);
        let phone = Viewport {
            width: 576,
            height: 1280,
            scale: 1.0,
            mobile: true,
        };
        let screen = Some(phone);
        let mouse = |action| DeviceCommand::Mouse {
            action,
            x: 10.4,
            y: 5000.0,
            button: None,
            click_count: None,
            modifiers: None,
            delta_x: None,
            delta_y: Some(100.0),
        };
        let keys_down = Mutex::default();
        let sent = |command| android_input(&command, screen, &touching, &keys_down).unwrap();
        assert_eq!(sent(mouse(MouseAction::Move)), Vec::<Vec<u8>>::new());
        let down = sent(mouse(MouseAction::Down));
        assert_eq!(down[0][..2], [2, 0]);
        assert_eq!(down[0][10..14], 10i32.to_be_bytes(), "rounded");
        assert_eq!(down[0][14..18], 1280i32.to_be_bytes(), "kept on the screen");
        assert_eq!(sent(mouse(MouseAction::Move))[0][1], 2);
        assert_eq!(sent(mouse(MouseAction::Up))[0][1], 1);
        assert_eq!(sent(mouse(MouseAction::Up)), Vec::<Vec<u8>>::new());
        let wheel = sent(mouse(MouseAction::Wheel));
        assert_eq!(wheel[0][0], 3);

        let key = |action, key: &str, text: Option<&str>| DeviceCommand::Key {
            action,
            key: key.into(),
            code: String::new(),
            text: text.map(str::to_owned),
            key_code: None,
            modifiers: None,
        };
        assert_eq!(
            sent(key(KeyAction::Down, "a", Some("a"))),
            [android::text("a")]
        );
        assert_eq!(sent(key(KeyAction::Up, "a", None)), Vec::<Vec<u8>>::new());
        assert_eq!(
            sent(key(KeyAction::Down, "Enter", Some("\r")))[0][..6],
            [0, 0, 0, 0, 0, 66]
        );
        // Ctrl+A is a key press with Ctrl's meta state.
        let held = |action, key: &str, modifiers| DeviceCommand::Key {
            action,
            key: key.into(),
            code: String::new(),
            text: None,
            key_code: None,
            modifiers,
        };
        let ctrl_a = sent(held(KeyAction::Down, "a", Some(2)));
        assert_eq!(ctrl_a[0][..6], [0, 0, 0, 0, 0, 29]);
        assert_eq!(ctrl_a[0][10..14], 0x1000u32.to_be_bytes());
        // Ctrl let go first releases A, and A's own key-up then sends nothing.
        assert_eq!(
            sent(held(KeyAction::Up, "Control", None))[0][..6],
            [0, 1, 0, 0, 0, 29]
        );
        assert_eq!(sent(held(KeyAction::Up, "a", None)), Vec::<Vec<u8>>::new());
        // A in the usual order comes up once.
        sent(held(KeyAction::Down, "a", Some(2)));
        assert_eq!(
            sent(held(KeyAction::Up, "a", Some(2)))[0][..6],
            [0, 1, 0, 0, 0, 29]
        );
        assert_eq!(
            sent(held(KeyAction::Up, "Control", None)),
            Vec::<Vec<u8>>::new()
        );
        // ⌘ is Ctrl. A Mac sends no key-up for A while ⌘ is held, and
        // letting go of ⌘ releases it.
        let cmd_a = sent(held(KeyAction::Down, "a", Some(4)));
        assert_eq!(cmd_a[0][10..14], 0x1000u32.to_be_bytes());
        assert_eq!(
            sent(held(KeyAction::Up, "Meta", None))[0][..6],
            [0, 1, 0, 0, 0, 29]
        );
        // A letter with no modifier, and no text, is not a shortcut.
        assert_eq!(
            sent(held(KeyAction::Down, "a", None)),
            Vec::<Vec<u8>>::new()
        );
        assert_eq!(sent(DeviceCommand::Back).len(), 2);
        assert!(matches!(
            android_input(
                &DeviceCommand::Viewport { viewport: phone },
                screen,
                &touching,
                &keys_down
            ),
            Err(DeviceError::Invalid(_))
        ));
        assert!(android_input(&mouse(MouseAction::Down), None, &touching, &keys_down).is_err());
    }

    #[test]
    fn each_source_keeps_its_own_recording() {
        let device = Device::new(DeviceOptions::default());
        let shot = |at_ms| Frame {
            at_ms,
            jpeg: Bytes::from_static(b"jpeg"),
        };
        lock(&device.state).source = Some(DeviceSource::Ios);
        assert_eq!(device.recorded(), Some(DeviceSource::Ios), "nothing yet");
        lock(&device.recording).push(shot(10));
        // An iOS start that showed nothing serves Chromium's, and says so.
        assert_eq!(device.recorded(), Some(DeviceSource::Chromium));
        assert_eq!(device.frame(10, Pick::At).unwrap().at_ms, 10);
        lock(&device.ios_recording).push(shot(20));
        assert_eq!(device.recorded(), Some(DeviceSource::Ios));
        assert_eq!(device.frame(15, Pick::At), None, "not Chromium's frame");
        assert_eq!(device.frame(20, Pick::At).unwrap().at_ms, 20);
        assert_eq!(device.status().recording.frames, 1);
        lock(&device.state).source = Some(DeviceSource::Chromium);
        assert_eq!(device.frame(25, Pick::At).unwrap().at_ms, 10);
        // A device's serial or UDID shows under its own source only.
        {
            let mut state = lock(&device.state);
            state.source = Some(DeviceSource::Ios);
            state.serial = Some("UDID".into());
        }
        let status = device.status();
        assert_eq!(status.ios.udid.as_deref(), Some("UDID"));
        assert_eq!(status.android.serial, None);
        assert!(!status.ios.available);
    }

    #[tokio::test]
    async fn an_ios_simulator_takes_addresses_only() {
        let device = Device::new(DeviceOptions::default());
        let simulator = ios::Simulator::idle("UDID");
        let refused = |result: Result<(), DeviceError>| match result {
            Err(DeviceError::Invalid(message)) => message,
            other => panic!("{other:?}"),
        };
        let message = refused(
            device
                .ios_command(
                    &simulator,
                    DeviceCommand::Mouse {
                        action: MouseAction::Down,
                        x: 1.0,
                        y: 1.0,
                        button: None,
                        click_count: None,
                        modifiers: None,
                        delta_x: None,
                        delta_y: None,
                    },
                )
                .await,
        );
        assert!(message.contains("view-only"), "{message}");
        refused(device.ios_command(&simulator, DeviceCommand::Back).await);
        let message = refused(device.ios_command(&simulator, DeviceCommand::Reload).await);
        assert!(message.contains("open an address first"), "{message}");
        refused(
            device
                .ios_command(
                    &simulator,
                    DeviceCommand::Navigate {
                        url: "file:///etc/passwd".into(),
                    },
                )
                .await,
        );
        // A real address reaches simctl, which here is `false`.
        assert!(matches!(
            device
                .ios_command(
                    &simulator,
                    DeviceCommand::Navigate {
                        url: "http://localhost:8070/".into(),
                    },
                )
                .await,
            Err(DeviceError::Ios(_))
        ));
    }

    #[test]
    fn reads_a_jpegs_size() {
        // SOI, an APP0 segment, then SOF0 with height 1310 and width 602.
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x4a, 0x46, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x05,
            0x1e, 0x02, 0x5a, 0x03, 0x01, 0x22, 0x00,
        ];
        assert_eq!(jpeg_size(&jpeg), Some((602, 1310)));
        assert_eq!(jpeg_size(&jpeg[..12]), None, "cut short");
        let filled = [&jpeg[..8], &[0xff, 0xff][..], &jpeg[8..]].concat();
        assert_eq!(jpeg_size(&filled), Some((602, 1310)), "fill bytes");
        assert_eq!(jpeg_size(b"not a jpeg"), None);
    }

    #[test]
    fn opens_web_addresses_only() {
        assert!(checked_url("http://localhost:8070/").is_ok());
        assert!(checked_url("http://127.0.0.1:1/?q=\"hi\"#`x`").is_ok());
        assert!(checked_url("http://bücher.de/").is_ok());
        assert!(checked_url("http://user:pw@[::1]:8080/").is_ok());
        assert!(checked_url(" HTTPS://example.com ").is_ok());
        assert!(checked_url("about:blank").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "http://",
            "http:///x",
            "http://a b",
            "chrome://settings",
            "http://@",
            "http://[::1",
            "http://%",
            "",
        ] {
            assert!(checked_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn makes_a_mobile_agent_from_the_desktop_one() {
        let agent = Agent::from_version(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/159.0.0.0 Safari/537.36",
        );
        assert!(!agent.desktop.contains("Headless"));
        assert!(agent.desktop.contains("Chrome/159.0.0.0"));
        assert!(agent.mobile.contains("Android"));
        assert!(agent.mobile.contains("Chrome/159.0.0.0 Mobile Safari"));
    }

    fn event(applied: bool) -> RequestEvent {
        let mut event = RequestEvent::reset_connection(
            vulna_core::AppliedModule {
                rule_id: "r".into(),
                module: vulna_core::ModuleKind::Error,
                tag: "500".into(),
                path: "**".into(),
                method: None,
                probability: 100.0,
                scenario: None,
            },
            vulna_core::ConnectionState::New,
        );
        if !applied {
            event.applied.clear();
        }
        event
    }

    #[tokio::test(start_paused = true)]
    async fn screenshots_what_the_screen_shows_after_a_break() {
        let device = Device::new(DeviceOptions {
            screenshots: true,
            ..DeviceOptions::default()
        });
        let mut updates = device.updates();
        lock(&device.state).browser = BrowserState::Running;
        lock(&device.recording).push(Frame {
            at_ms: 10,
            jpeg: Bytes::from_static(b"before"),
        });

        device.on_request(&event(false), 1);
        device.on_request(&event(true), 1);
        // The app gets a moment to show the error.
        lock(&device.recording).push(Frame {
            at_ms: 20,
            jpeg: Bytes::from_static(b"error"),
        });
        tokio::time::sleep(SCREENSHOT_SETTLE + Duration::from_millis(10)).await;
        let shot = loop {
            if let DeviceUpdate::Screenshot(shot) = updates.recv().await.unwrap() {
                break shot;
            }
        };
        assert_eq!((shot.id, shot.at_ms, shot.run_id), (1, 20, 1));
        assert_eq!(shot.tags, ["500"]);
        assert_eq!(device.screenshot(1).unwrap().1, &b"error"[..]);

        // Too soon after the last one.
        device.on_request(&event(true), 1);
        tokio::time::sleep(SCREENSHOT_SETTLE * 2).await;
        assert_eq!(device.screenshots().len(), 1);

        // Off, or with no browser, nothing is taken.
        tokio::time::sleep(SCREENSHOT_INTERVAL).await;
        device.set_screenshots(false);
        device.on_request(&event(true), 1);
        device.set_screenshots(true);
        lock(&device.state).browser = BrowserState::Stopped;
        device.on_request(&event(true), 1);
        tokio::time::sleep(SCREENSHOT_SETTLE * 2).await;
        assert_eq!(device.status().screenshots.count, 1);
    }

    #[cfg(unix)]
    fn fake_chromium(dir: &std::path::Path, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("chrome");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn phone() -> StartBrowserRequest {
        StartBrowserRequest {
            url: None,
            viewport: Viewport {
                width: 390,
                height: 844,
                scale: 3.0,
                mobile: true,
            },
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stop_cancels_a_launch_and_a_second_start_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let device = Device::new(DeviceOptions {
            chromium: Some(fake_chromium(dir.path(), "exec sleep 60")),
            ..DeviceOptions::default()
        });
        let starting = tokio::spawn({
            let device = Arc::clone(&device);
            async move { device.start(phone()).await }
        });
        while device.status().browser != BrowserState::Starting {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(matches!(
            device.start(phone()).await,
            Err(DeviceError::Running)
        ));
        assert!(matches!(
            device.command(DeviceCommand::Reload).await,
            Err(DeviceError::NotRunning)
        ));
        let stopped = tokio::time::timeout(Duration::from_secs(5), device.stop())
            .await
            .expect("stop doesn't wait for the launch");
        assert_eq!(stopped.browser, BrowserState::Stopped);
        assert!(matches!(starting.await.unwrap(), Err(DeviceError::Stopped)));
        assert_eq!(device.status().browser, BrowserState::Stopped);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_launch_says_why_once() {
        let dir = tempfile::tempdir().unwrap();
        let script = "printf 'bad \\377 byte\\nno display\\n' >&2; exit 1";
        let device = Device::new(DeviceOptions {
            chromium: Some(fake_chromium(dir.path(), script)),
            ..DeviceOptions::default()
        });
        let err = device.start(phone()).await.unwrap_err().to_string();
        assert!(err.contains("no display"), "{err}");
        assert_eq!(err.matches("failed to start").count(), 1, "{err}");
        let status = device.status();
        assert_eq!(status.browser, BrowserState::Failed);
        assert!(status.error.unwrap().contains("no display"));
        // A failed browser can start again.
        assert!(matches!(
            device.start(phone()).await,
            Err(DeviceError::Launch(_))
        ));
    }

    #[tokio::test]
    async fn refuses_commands_without_a_browser() {
        let device = Device::new(DeviceOptions::default());
        assert!(matches!(
            device.command(DeviceCommand::Reload).await,
            Err(DeviceError::NotRunning)
        ));
        let viewport = Viewport {
            width: 390,
            height: 844,
            scale: 3.0,
            mobile: true,
        };
        assert!(matches!(
            device
                .start(StartBrowserRequest {
                    url: None,
                    viewport,
                })
                .await,
            Err(DeviceError::NoChromium)
        ));
        assert!(matches!(
            device
                .start(StartBrowserRequest {
                    url: Some("file:///etc/passwd".into()),
                    viewport,
                })
                .await,
            Err(DeviceError::Invalid(_))
        ));
        assert_eq!(device.stop().await.browser, BrowserState::Stopped);
    }

    /// What a viewer joining gets first, and then each later item once.
    #[tokio::test]
    async fn a_viewer_joining_gets_the_stream_once() {
        async fn feed(
            events: &mpsc::Sender<Result<VideoEvent, String>>,
            watch: &mut broadcast::Receiver<StreamItem>,
            event: VideoEvent,
        ) {
            let sent_on = !matches!(event, VideoEvent::Session { .. });
            events.send(Ok(event)).await.unwrap();
            if sent_on {
                watch.recv().await.unwrap();
            }
        }
        let device = Device::new(DeviceOptions::default());
        lock(&device.state).source = Some(DeviceSource::Android);
        let (events, received) = mpsc::channel(16);
        tokio::spawn(Arc::clone(&device).android_pump(received, 1));
        // `feed` waits for the pump to send on what it records, so each
        // step is in before the next.
        let mut watch = device.frames();
        let kinds = |items: &[StreamItem]| -> Vec<&'static str> {
            items
                .iter()
                .map(|item| match item {
                    StreamItem::Jpeg(_) => "jpeg",
                    StreamItem::Config(_) => "config",
                    StreamItem::Packet(p) if p.key => "key",
                    StreamItem::Packet(_) => "delta",
                })
                .collect()
        };
        let sps = |level: u8| Bytes::from(vec![0, 0, 0, 1, 0x67, 0x42, 0xc0, level]);
        let packet = |key: bool| VideoEvent::Packet {
            key,
            data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
        };

        feed(
            &events,
            &mut watch,
            VideoEvent::Session {
                width: 720,
                height: 1280,
            },
        )
        .await;
        feed(&events, &mut watch, VideoEvent::Config(sps(0x1f))).await;
        // The configuration came before any key frame: it isn't lost.
        let (start, _) = device.stream_start();
        assert_eq!(kinds(&start), ["config"]);

        feed(&events, &mut watch, packet(true)).await;
        feed(&events, &mut watch, packet(false)).await;
        let (start, mut frames) = device.stream_start();
        assert_eq!(kinds(&start), ["config", "key", "delta"]);

        // The screen turns: the new configuration waits for its key frame.
        feed(&events, &mut watch, packet(false)).await;
        feed(
            &events,
            &mut watch,
            VideoEvent::Session {
                width: 1280,
                height: 720,
            },
        )
        .await;
        feed(&events, &mut watch, VideoEvent::Config(sps(0x28))).await;
        let (start, _) = device.stream_start();
        assert_eq!(kinds(&start), ["config", "key", "delta", "delta", "config"]);

        // The earlier viewer gets what came after it joined, each once.
        let mut later = Vec::new();
        while let Ok(item) = frames.try_recv() {
            later.push(item);
        }
        assert_eq!(kinds(&later), ["delta", "config"]);
    }
}
