//! Control API: REST and a WebSocket feed, served next to the panel.
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET | `/api/status` | version, ARM and capture state, proxy and upstream addresses |
//! | PUT | `/api/arm` | `{"armed": bool}` |
//! | GET, POST, PUT | `/api/rules` | list, create, replace the whole list (reorder) |
//! | GET, PUT, DELETE | `/api/rules/{id}` | read, replace (may rename), delete |
//! | GET | `/api/events?limit=N&after=SEQ` | newest requests, or the page after `SEQ` |
//! | GET | `/api/events/{seq}/body?run=RUN_ID` | captured headers and bodies of one request |
//! | PUT | `/api/capture` | `{"enabled": bool}` |
//! | POST | `/api/mutate/preview` | a Mutate rule's settings applied to a sample document |
//! | GET | `/api/ws` | [`ServerMessage`] stream |
//!
//! Rule changes are validated, written to `vulna.toml` and then applied to the
//! running proxy, in that order.

mod error;
mod events;
mod guard;
mod har;
mod routes;
mod store;
pub mod types;
mod ws;

use std::{future::Future, io, path::PathBuf, sync::Arc};

use axum::{
    Router, middleware,
    routing::{get, post, put},
};
use tokio::{net::TcpListener, sync::broadcast};
use tokio_util::sync::CancellationToken;
use vulna_core::{Engine, EventSink};

pub use error::ApiError;
pub use events::{CAPTURE_BUDGET_BYTES, EventLog, MissingExchange};
pub use store::{PersistError, RuleStore, persist};
pub use types::{CaptureRequest, MutatePreviewRequest, ServerMessage, Status, UpstreamInfo};

/// Default number of events kept for panels that connect later.
pub const DEFAULT_EVENT_CAPACITY: usize = 5000;
const HUB_CAPACITY: usize = 4096;

/// What the API reports about the proxy it controls.
#[derive(Clone, Debug)]
pub struct ProxyInfo {
    pub proxy_url: String,
    pub upstreams: Vec<UpstreamInfo>,
}

#[derive(Clone, Debug)]
pub struct AppState {
    engine: Arc<Engine>,
    store: Arc<RuleStore>,
    events: Arc<EventLog>,
    hub: broadcast::Sender<ServerMessage>,
    info: Arc<ProxyInfo>,
    /// Keeps the broadcast order of ARM and capture switches equal to the order
    /// they were flipped in.
    switch_lock: Arc<tokio::sync::Mutex<()>>,
    /// Lets one HAR export run at a time.
    exports: Arc<tokio::sync::Semaphore>,
    run_id: u64,
    shutdown: CancellationToken,
}

impl AppState {
    /// `config_path` is where rule edits are saved; `None` keeps them in memory.
    #[must_use]
    pub fn new(
        engine: Arc<Engine>,
        info: ProxyInfo,
        config_path: Option<PathBuf>,
        event_capacity: usize,
        shutdown: CancellationToken,
    ) -> Self {
        let (hub, _) = broadcast::channel(HUB_CAPACITY);
        Self {
            store: Arc::new(RuleStore::new(
                Arc::clone(&engine),
                config_path,
                hub.clone(),
            )),
            events: Arc::new(EventLog::new(event_capacity, hub.clone())),
            engine,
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
            config_path: self.store.path().map(|p| p.display().to_string()),
            capture: self.engine.capture(),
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
