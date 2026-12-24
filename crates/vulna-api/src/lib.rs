//! Control API: REST and a WebSocket feed, served next to the panel.
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET | `/api/status` | version, ARM and capture state, proxy, upstream and frontend addresses, the device |
//! | PUT | `/api/arm` | `{"armed": bool}` |
//! | GET, POST, PUT | `/api/rules` | list, create, replace the whole list (reorder) |
//! | GET, PUT, DELETE | `/api/rules/{id}` | read, replace (may rename), delete |
//! | GET | `/api/events?limit=N&after=SEQ` | newest requests, or the page after `SEQ` |
//! | GET | `/api/events/{seq}/body?run=RUN_ID` | captured headers and bodies of one request |
//! | PUT | `/api/capture` | `{"enabled": bool}` |
//! | GET | `/api/har?broken=true` | the request log as a HAR file |
//! | GET, POST | `/api/scenarios` | list, create |
//! | GET, PUT, DELETE | `/api/scenarios/{id}` | read (presets too), replace (may rename), delete |
//! | GET | `/api/scenarios/{id}/export?format=toml` | the scenario and the rules it uses, as a file |
//! | POST | `/api/import` | a scenario file, with the rules it uses, in one step (`rename` takes free ids) |
//! | GET | `/api/presets` | the built-in scenarios |
//! | GET | `/api/playback` | where the player is |
//! | POST | `/api/playback/{start,pause,resume,stop,seek,loop}` | drive the player |
//! | POST | `/api/mutate/preview` | a Mutate rule's settings applied to a sample document |
//! | GET | `/api/report?format=json` | the session report: JSON, `markdown` or `junit` |
//! | GET | `/api/device` | the Device view's device, recording and screenshots |
//! | POST, DELETE | `/api/device/browser` | start Chromium, stop whichever device runs |
//! | POST, DELETE | `/api/device/android` | mirror an Android device, stop whichever runs |
//! | GET | `/api/device/android/devices` | the Android devices adb sees |
//! | POST, DELETE | `/api/device/ios` | mirror an iOS Simulator, stop whichever runs |
//! | GET | `/api/device/ios/devices` | the iOS Simulators `simctl` knows |
//! | POST | `/api/device/command` | input and navigation for the device |
//! | GET | `/api/device/frame?at=MS&pick=at` | the recorded frame at a moment, a JPEG or a clip |
//! | GET, PUT | `/api/device/screenshots` | list them, switch them on or off |
//! | GET | `/api/device/screenshots/{id}` | one screenshot, a JPEG or a clip |
//! | GET | `/api/device/stream` | live frames out, commands in (WebSocket) |
//! | GET | `/api/ws` | [`ServerMessage`] stream |
//!
//! Rule and scenario changes are validated, written to `vulna.toml` and then
//! applied to the running proxy, in that order.

mod device;
mod error;
mod events;
mod guard;
mod har;
mod lan;
pub mod report;
mod routes;
mod store;
pub mod transfer;
pub mod types;
mod ws;

use std::{future::Future, io, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{
    Router, middleware,
    routing::{get, post, put},
};
use tokio::{
    net::TcpListener,
    sync::{broadcast, watch},
};
use tokio_util::sync::CancellationToken;
use vulna_core::{Engine, EventSink, Playback, Player, ScenarioConfig, scenario::presets};
use vulna_device::{Device, DeviceUpdate};

pub use device::FRAME_AT_HEADER;
pub use error::ApiError;
pub use events::{CAPTURE_BUDGET_BYTES, EventLog, MissingExchange};
pub use lan::lan_urls;
pub use report::SessionReport;
pub use store::{ConfigStore, PersistError, Saved, persist};
pub use types::{
    CaptureRequest, FrontendInfo, LoopRequest, MutatePreviewRequest, SeekRequest, ServerMessage,
    StartRequest, Status, UpstreamInfo,
};

/// Default number of events kept for panels that connect later.
pub const DEFAULT_EVENT_CAPACITY: usize = 5000;
const HUB_CAPACITY: usize = 4096;

/// What the API reports about the proxy it controls.
#[derive(Clone, Debug)]
pub struct ProxyInfo {
    pub proxy_url: String,
    /// Where the proxy listens, and the frontend when there is one.
    pub proxy_addr: SocketAddr,
    pub frontend_addr: Option<SocketAddr>,
    pub upstreams: Vec<UpstreamInfo>,
    pub frontend: Option<FrontendInfo>,
    /// Whether this is `vulna --demo`, with the built-in demo app as the
    /// upstream and the frontend.
    pub demo: bool,
}

#[derive(Clone, Debug)]
pub struct AppState {
    engine: Arc<Engine>,
    player: Arc<Player>,
    device: Arc<Device>,
    store: Arc<ConfigStore>,
    events: Arc<EventLog>,
    hub: broadcast::Sender<ServerMessage>,
    playback: watch::Receiver<Playback>,
    info: Arc<ProxyInfo>,
    /// Keeps the broadcast order of ARM, capture and player switches equal to
    /// the order they were flipped in.
    switch_lock: Arc<tokio::sync::Mutex<()>>,
    /// Lets one HAR export run at a time.
    exports: Arc<tokio::sync::Semaphore>,
    run_id: u64,
    shutdown: CancellationToken,
}

impl AppState {
    /// `config_path` is where rule and scenario edits are saved; `None` keeps
    /// them in memory. `scenarios` are the user's scenarios as loaded. Must be
    /// called inside a Tokio runtime: it starts the scenario player and
    /// connects `device` to the event feed.
    #[must_use]
    pub fn new(
        engine: Arc<Engine>,
        info: ProxyInfo,
        config_path: Option<PathBuf>,
        scenarios: Vec<ScenarioConfig>,
        event_capacity: usize,
        device: Arc<Device>,
        shutdown: CancellationToken,
    ) -> Self {
        let (hub, _) = broadcast::channel(HUB_CAPACITY);
        let events = Arc::new(EventLog::new(event_capacity, hub.clone()));
        let (playback_tx, playback) = watch::channel(Playback::default());
        let player = Player::new(Arc::clone(&engine), {
            let hub = hub.clone();
            let recorder = Arc::clone(events.recorder());
            move |playback| {
                recorder.playback(playback);
                playback_tx.send_replace(playback.clone());
                let _ = hub.send(ServerMessage::Playback {
                    playback: playback.clone(),
                });
            }
        });
        tokio::spawn(Arc::clone(&player).run(shutdown.clone().cancelled_owned()));
        // Start time in microseconds: unique per run and needs no RNG.
        let run_id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_micros() % (1 << 53)).unwrap_or(0));
        tokio::spawn(connect_device(
            Arc::clone(&device),
            hub.clone(),
            run_id,
            shutdown.clone(),
        ));
        Self {
            store: Arc::new(ConfigStore::new(
                Arc::clone(&engine),
                Arc::clone(&player),
                scenarios,
                config_path,
                hub.clone(),
            )),
            events,
            engine,
            player,
            device,
            hub,
            playback,
            info: Arc::new(info),
            switch_lock: Arc::default(),
            exports: Arc::new(tokio::sync::Semaphore::new(1)),
            run_id,
            shutdown,
        }
    }

    /// The sink to hand to the proxy so its requests show up in the panel.
    #[must_use]
    pub fn event_sink(&self) -> Arc<dyn EventSink> {
        Arc::clone(&self.events) as Arc<dyn EventSink>
    }

    #[must_use]
    pub fn status(&self) -> Status {
        Status {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            run_id: self.run_id,
            armed: self.engine.is_armed(),
            proxy_url: self.info.proxy_url.clone(),
            proxy_lan_urls: lan_urls(self.info.proxy_addr),
            frontend_lan_urls: self.info.frontend_addr.map(lan_urls).unwrap_or_default(),
            upstreams: self.info.upstreams.clone(),
            frontend: self.info.frontend.clone(),
            demo: self.info.demo,
            config_path: self.store.path().map(|p| p.display().to_string()),
            capture: self.engine.capture(),
            playback: self.player.playback(),
            device: self.device.status(),
        }
    }

    /// The device behind the Device view.
    #[must_use]
    pub fn device(&self) -> &Arc<Device> {
        &self.device
    }

    /// The player's state, updated on every change.
    #[must_use]
    pub fn watch_playback(&self) -> watch::Receiver<Playback> {
        self.playback.clone()
    }

    /// Plays the user scenario or preset `id`, as `POST /api/playback/start`
    /// does: it arms a SAFE Vulna.
    pub async fn start_scenario(
        &self,
        id: &str,
        looping: Option<bool>,
    ) -> Result<Playback, ApiError> {
        let _guard = self.switch_lock.lock().await;
        let playback = self.store.start(id, None, looping).await?;
        routes::arm_if_safe(self);
        Ok(playback)
    }

    /// Stops the scenario, as `POST /api/playback/stop` does.
    pub async fn stop_scenario(&self) -> Playback {
        let _guard = self.switch_lock.lock().await;
        self.player.stop()
    }

    /// The session report as of now, without a [`report::RunSummary`].
    #[must_use]
    pub fn report(&self) -> SessionReport {
        let scenarios = self.store.scenarios();
        self.events
            .recorder()
            .report(self.run_id, self.engine.seed(), |id| {
                presets::get(id)
                    .cloned()
                    .or_else(|| scenarios.iter().find(|s| s.id == id).cloned())
            })
    }

    /// Writes the requests in the log as a HAR file, as `GET /api/har` serves
    /// it. Blocks while it decodes captured bodies.
    pub fn write_har(&self, out: &mut impl io::Write) -> io::Result<()> {
        let (requests, connections) = self.events.requests(false);
        let recorded = requests.into_iter().map(|(event, exchange)| har::Recorded {
            event,
            exchange: exchange.and_then(|x| x.upgrade()).map(|x| x.snapshot()),
        });
        let mut failed = None;
        har::write(
            recorded,
            &self.info.proxy_url,
            connections,
            |piece| match out.write_all(&piece) {
                Ok(()) => true,
                Err(err) => {
                    failed = Some(err);
                    false
                }
            },
        )?;
        failed.map_or(Ok(()), Err)
    }
}

/// Passes the device's updates to panels, and requests a module fired on to
/// the device for its screenshots.
async fn connect_device(
    device: Arc<Device>,
    hub: broadcast::Sender<ServerMessage>,
    run_id: u64,
    shutdown: CancellationToken,
) {
    let mut events = hub.subscribe();
    let mut updates = device.updates();
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(ServerMessage::Event { event }) => device.on_request(&event, run_id),
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            update = updates.recv() => match update {
                Ok(DeviceUpdate::Status(device)) => {
                    let _ = hub.send(ServerMessage::Device { device: *device });
                }
                Ok(DeviceUpdate::Screenshot(screenshot)) => {
                    let _ = hub.send(ServerMessage::Screenshot { screenshot });
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            () = shutdown.cancelled() => break,
        }
    }
}

/// The `/api` routes, guarded against cross-site use.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/status", get(routes::status))
        .route("/arm", put(routes::arm))
        .route("/capture", put(routes::capture))
        .route(
            "/rules",
            get(routes::list_rules)
                .post(routes::create_rule)
                .put(routes::replace_rules),
        )
        .route(
            "/rules/{id}",
            get(routes::get_rule)
                .put(routes::update_rule)
                .delete(routes::delete_rule),
        )
        .route(
            "/scenarios",
            get(routes::list_scenarios).post(routes::create_scenario),
        )
        .route(
            "/scenarios/{id}",
            get(routes::get_scenario)
                .put(routes::update_scenario)
                .delete(routes::delete_scenario),
        )
        .route("/scenarios/{id}/export", get(routes::export_scenario))
        .route("/import", post(routes::import_scenario))
        .route("/presets", get(routes::list_presets))
        .route("/playback", get(routes::playback))
        .route("/playback/start", post(routes::start))
        .route("/playback/pause", post(routes::pause))
        .route("/playback/resume", post(routes::resume))
        .route("/playback/stop", post(routes::stop))
        .route("/playback/seek", post(routes::seek))
        .route("/playback/loop", post(routes::set_loop))
        .route("/events", get(routes::list_events))
        .route("/events/{seq}/body", get(routes::event_body))
        .route("/har", get(routes::har))
        .route("/mutate/preview", post(routes::mutate_preview))
        .route("/report", get(routes::report))
        .route("/device", get(device::status))
        .route("/device/browser", post(device::start).delete(device::stop))
        .route(
            "/device/android",
            post(device::start_android).delete(device::stop),
        )
        .route("/device/android/devices", get(device::android_devices))
        .route("/device/ios", post(device::start_ios).delete(device::stop))
        .route("/device/ios/devices", get(device::ios_devices))
        .route("/device/command", post(device::command))
        .route("/device/frame", get(device::frame))
        .route(
            "/device/screenshots",
            get(device::screenshots).put(device::set_screenshots),
        )
        .route("/device/screenshots/{id}", get(device::screenshot))
        .route("/device/stream", get(device::stream))
        .route("/ws", get(ws::upgrade))
        .fallback(routes::not_found)
        .with_state(state);
    Router::new()
        .nest("/api", api)
        .layer(middleware::from_fn(guard::same_origin_only))
}

/// Serves `app` until `shutdown` resolves.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
}
