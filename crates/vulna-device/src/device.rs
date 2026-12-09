//! The device the Device view shows: a headless Chromium driven over CDP,
//! its screen streamed and recorded, and screenshots taken when modules fire.

use std::{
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
    cdp::{Cdp, CdpError, CdpEvent},
    chromium::Chromium,
    recording::{Frame, Pick, Recording, Screenshots},
    types::{
        BrowserState, DeviceCommand, DeviceStatus, KeyAction, MouseAction, MouseButton,
        ScreenshotInfo, ScreenshotSettings, StartBrowserRequest, Viewport,
    },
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
    #[error("the browser is already running")]
    Running,
    #[error("the browser is not running")]
    NotRunning,
    #[error("the browser was stopped before it finished starting")]
    Stopped,
    #[error("{0}")]
    Invalid(String),
    #[error("Chromium failed to start: {0}")]
    Launch(String),
    #[error(transparent)]
    Browser(#[from] CdpError),
}

/// Sent to whoever listens, for the panel.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceUpdate {
    Status(DeviceStatus),
    Screenshot(ScreenshotInfo),
}

#[derive(Debug, Default)]
struct State {
    browser: BrowserState,
    error: Option<String>,
    url: Option<String>,
    viewport: Option<Viewport>,
}

#[derive(Debug)]
struct Running {
    cdp: Arc<Cdp>,
    session: String,
    chromium: Chromium,
    pump: JoinHandle<()>,
    generation: u64,
    /// Chromium's own user agent, without "Headless".
    agent: Agent,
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
    running: tokio::sync::Mutex<Option<Running>>,
    /// Cancels the launch under way, if one is.
    launching: Mutex<Option<CancellationToken>>,
    /// One viewport change at a time: each is several calls.
    resizing: tokio::sync::Mutex<()>,
    state: Mutex<State>,
    recording: Mutex<Recording>,
    screenshots: Mutex<Screenshots>,
    screenshots_on: AtomicBool,
    /// A finger is down on a touch screen.
    touching: AtomicBool,
    last_shot: Mutex<Option<Instant>>,
    generation: AtomicU64,
    frames: broadcast::Sender<Arc<Frame>>,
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
    /// `chromium` is the browser to launch, if one was found; `screenshots`
    /// whether screenshots start switched on.
    #[must_use]
    pub fn new(chromium: Option<PathBuf>, screenshots: bool) -> Arc<Self> {
        Arc::new(Self {
            chromium,
            running: tokio::sync::Mutex::new(None),
            launching: Mutex::new(None),
            resizing: tokio::sync::Mutex::new(()),
            state: Mutex::default(),
            recording: Mutex::default(),
            screenshots: Mutex::default(),
            screenshots_on: AtomicBool::new(screenshots),
            touching: AtomicBool::new(false),
            last_shot: Mutex::new(None),
            generation: AtomicU64::new(0),
            frames: broadcast::channel(16).0,
            updates: broadcast::channel(64).0,
        })
    }

    #[must_use]
    pub fn status(&self) -> DeviceStatus {
        let state = lock(&self.state);
        DeviceStatus {
            browser: state.browser,
            error: state.error.clone(),
            chromium: self.chromium.as_ref().map(|p| p.display().to_string()),
            url: state.url.clone(),
            viewport: state.viewport,
            recording: lock(&self.recording).info(),
            screenshots: ScreenshotSettings {
                enabled: self.screenshots_on.load(Ordering::Relaxed),
                count: u32::try_from(lock(&self.screenshots).len()).unwrap_or(u32::MAX),
            },
        }
    }

    /// Status changes and new screenshots.
    #[must_use]
    pub fn updates(&self) -> broadcast::Receiver<DeviceUpdate> {
        self.updates.subscribe()
    }

    /// Frames as they are painted.
    #[must_use]
    pub fn frames(&self) -> broadcast::Receiver<Arc<Frame>> {
        self.frames.subscribe()
    }

    #[must_use]
    pub fn frame(&self, at_ms: u64, pick: Pick) -> Option<Arc<Frame>> {
        lock(&self.recording).pick(at_ms, pick)
    }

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
        let _ = self.updates.send(DeviceUpdate::Status(status.clone()));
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
        let cancel = CancellationToken::new();
        {
            let running = self.running.lock().await;
            let mut launching = lock(&self.launching);
            if running.is_some() || launching.is_some() {
                return Err(DeviceError::Running);
            }
            *launching = Some(cancel.clone());
            // Under the same locks, so a stop can't slip in before it.
            let mut state = lock(&self.state);
            state.browser = BrowserState::Starting;
            state.error = None;
            state.viewport = Some(request.viewport);
        }
        // A finger left down on the last browser is not down on this one.
        self.touching.store(false, Ordering::Relaxed);
        self.announce();
        let device = Arc::clone(self);
        tokio::spawn(async move {
            device
                .launch_into(path, url, request.viewport, cancel)
                .await
        })
        .await
        .unwrap_or_else(|err| Err(DeviceError::Launch(err.to_string())))
    }

    async fn launch_into(
        self: Arc<Self>,
        path: PathBuf,
        url: String,
        viewport: Viewport,
        cancel: CancellationToken,
    ) -> Result<DeviceStatus, DeviceError> {
        let launched = tokio::select! {
            launched = self.launch(&path, &url, viewport) => Some(launched),
            // Dropping the launch kills the browser and removes its profile.
            () = cancel.cancelled() => None,
        };
        let mut running = self.running.lock().await;
        lock(&self.launching).take();
        match launched {
            Some(Ok(started)) if !cancel.is_cancelled() => {
                *running = Some(started);
                Ok(self.set_state(|s| {
                    s.browser = BrowserState::Running;
                    s.url = Some(url);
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
                    DeviceError::Launch(message) => message.clone(),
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
            cdp,
            session,
            chromium,
            pump,
            generation,
            agent,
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
                        let frame = lock(&self.recording).push(Frame {
                            at_ms: painted,
                            jpeg: jpeg.into(),
                        });
                        let _ = self.frames.send(frame);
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
        tokio::spawn(async move { device.lost(generation).await });
    }

    /// The connection to a browser went away without being asked to.
    async fn lost(&self, generation: u64) {
        let mut running = self.running.lock().await;
        if running.as_ref().is_none_or(|r| r.generation != generation) {
            return;
        }
        if let Some(gone) = running.take() {
            gone.chromium.close().await;
        }
        self.set_state(|s| {
            s.browser = BrowserState::Failed;
            s.error = Some("Chromium exited".to_owned());
        });
    }

    /// A page that crashed came back on a fresh renderer, without the
    /// emulated screen; lays it out again.
    async fn recover(&self, cdp: &Cdp, session: &str) {
        let viewport = lock(&self.state).viewport;
        let agent = self.running.lock().await.as_ref().map(|r| r.agent.clone());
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
        self.running
            .lock()
            .await
            .as_ref()
            .and_then(|r| r.chromium.pid())
    }

    /// Closes the browser, or cancels its launch. The recording and
    /// screenshots stay.
    pub async fn stop(&self) -> DeviceStatus {
        if let Some(launch) = lock(&self.launching).take() {
            launch.cancel();
        }
        let mut running = self.running.lock().await;
        if let Some(gone) = running.take() {
            shut(gone).await;
        }
        self.set_state(|s| {
            s.browser = BrowserState::Stopped;
            s.error = None;
            s.url = None;
        })
    }

    /// Passes input or navigation to the browser.
    pub async fn command(&self, command: DeviceCommand) -> Result<(), DeviceError> {
        let (cdp, session, agent) = {
            let running = self.running.lock().await;
            let running = running.as_ref().ok_or(DeviceError::NotRunning)?;
            (
                Arc::clone(&running.cdp),
                running.session.clone(),
                running.agent.clone(),
            )
        };
        let page = Some(session.as_str());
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
                apply_viewport(&cdp, &session, &viewport, &agent).await?;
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
            let Some(frame) = device.latest_frame() else {
                return;
            };
            let info = lock(&device.screenshots).push(
                ScreenshotInfo {
                    at_ms: frame.at_ms,
                    ..info
                },
                frame.jpeg.clone(),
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

/// Asks a browser to close, and makes sure it does.
async fn shut(gone: Running) {
    let _ = tokio::time::timeout(
        STOP_TIMEOUT,
        gone.cdp.call("Browser.close", json!({}), None),
    )
    .await;
    gone.pump.abort();
    gone.chromium.close().await;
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
        let device = Device::new(None, true);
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
        let device = Device::new(Some(fake_chromium(dir.path(), "exec sleep 60")), false);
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
        let device = Device::new(Some(fake_chromium(dir.path(), script)), false);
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
        let device = Device::new(None, false);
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
}
