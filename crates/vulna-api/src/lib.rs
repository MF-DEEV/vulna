//! Control API: REST and a WebSocket feed, served next to the panel.
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET | `/api/status` | version, ARM and capture state, proxy, upstream and frontend addresses |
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
//! | GET | `/api/ws` | [`ServerMessage`] stream |
//!
//! Rule and scenario changes are validated, written to `vulna.toml` and then
//! applied to the running proxy, in that order.

mod error;
mod events;
mod guard;
mod har;
mod routes;
mod store;
pub mod transfer;
pub mod types;
mod ws;

use std::{future::Future, io, path::PathBuf, sync::Arc};

use axum::{
    Router, middleware,
    routing::{get, post, put},
};
use tokio::{net::TcpListener, sync::broadcast};
use tokio_util::sync::CancellationToken;
use vulna_core::{Engine, EventSink, Player, ScenarioConfig};

pub use error::ApiError;
pub use events::{CAPTURE_BUDGET_BYTES, EventLog, MissingExchange};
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
    pub upstreams: Vec<UpstreamInfo>,
    pub frontend: Option<FrontendInfo>,
}

#[derive(Clone, Debug)]
pub struct AppState {
    engine: Arc<Engine>,
    player: Arc<Player>,
    store: Arc<ConfigStore>,
    events: Arc<EventLog>,
    hub: broadcast::Sender<ServerMessage>,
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
    /// called inside a Tokio runtime: it starts the scenario player.
    #[must_use]
    pub fn new(
        engine: Arc<Engine>,
        info: ProxyInfo,
        config_path: Option<PathBuf>,
        scenarios: Vec<ScenarioConfig>,
        event_capacity: usize,
        shutdown: CancellationToken,
    ) -> Self {
        let (hub, _) = broadcast::channel(HUB_CAPACITY);
        let player = Player::new(Arc::clone(&engine), {
            let hub = hub.clone();
            move |playback| {
                let _ = hub.send(ServerMessage::Playback {
                    playback: playback.clone(),
                });
            }
        });
        tokio::spawn(Arc::clone(&player).run(shutdown.clone().cancelled_owned()));
        Self {
            store: Arc::new(ConfigStore::new(
                Arc::clone(&engine),
                Arc::clone(&player),
                scenarios,
                config_path,
                hub.clone(),
            )),
            events: Arc::new(EventLog::new(event_capacity, hub.clone())),
            engine,
            player,
            hub,
            info: Arc::new(info),
            switch_lock: Arc::default(),
            exports: Arc::new(tokio::sync::Semaphore::new(1)),
            // Start time in microseconds: unique per run and needs no RNG.
            run_id: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_micros() % (1 << 53)).unwrap_or(0)),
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
            upstreams: self.info.upstreams.clone(),
            frontend: self.info.frontend.clone(),
            config_path: self.store.path().map(|p| p.display().to_string()),
            capture: self.engine.capture(),
            playback: self.player.playback(),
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
