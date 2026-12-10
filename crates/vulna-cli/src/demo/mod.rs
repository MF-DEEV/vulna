//! `vulna --demo`: a small app inside Vulna, so there is something to break
//! before your own app is connected.
//!
//! One server on a free loopback port is both the upstream (its JSON API
//! under `/api`) and the frontend (a page that calls that API through the
//! proxy). A few requests a second go through the proxy on their own, so the
//! panel has traffic even before the page is open anywhere.

mod catalog;
mod traffic;

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use anyhow::Context as _;
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Path, Request, State},
    http::{HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::json;
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_util::sync::CancellationToken;

/// The rules the demo starts with, all switched off.
pub(crate) const CONFIG: &str = include_str!("demo.toml");

/// The upstream's name in the status and the banner.
pub(crate) const UPSTREAM: &str = "demo";

#[derive(RustEmbed)]
#[folder = "demo"]
struct Assets;

/// The demo's listener, bound before the config is resolved so the config
/// can point at it.
#[derive(Debug)]
pub(crate) struct Demo {
    listener: TcpListener,
    addr: SocketAddr,
}

impl Demo {
    /// Binds a free port on loopback.
    pub(crate) async fn bind() -> anyhow::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .context("failed to bind the demo app")?;
        let addr = listener.local_addr()?;
        Ok(Self { listener, addr })
    }

    pub(crate) fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Serves the app, and sends its background traffic to `proxy`, until
    /// `shutdown` is cancelled.
    pub(crate) fn spawn(
        self,
        proxy: SocketAddr,
        shutdown: &CancellationToken,
    ) -> JoinHandle<anyhow::Result<()>> {
        let state = Arc::new(AppState {
            proxy_port: proxy.port(),
            proxy_host: Some(proxy.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified()),
            orders: AtomicU64::new(0),
            started: Instant::now(),
        });
        let traffic = tokio::spawn(traffic::run(proxy, shutdown.clone()));
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            let result = vulna_api::serve(
                self.listener,
                router(state),
                shutdown.clone().cancelled_owned(),
            )
            .await
            .context("demo app failed");
            // Without the app there is nothing to break; stop as with the proxy.
            shutdown.cancel();
            let _ = traffic.await;
            result
        })
    }
}

#[derive(Debug)]
struct AppState {
    proxy_port: u16,
    /// The proxy's address when it listens on one address of its own (not
    /// loopback, not every address); the page calls it there.
    proxy_host: Option<IpAddr>,
    orders: AtomicU64,
    started: Instant,
}

type Shared = State<Arc<AppState>>;

fn router(state: Arc<AppState>) -> Router {
    let api = Router::new()
        .route("/items", get(items))
        .route("/items/{id}", get(item))
        .route("/images/{file}", get(image))
        .route("/orders", post(order))
        .route("/stats", get(stats))
        .fallback(|| async { error(StatusCode::NOT_FOUND, "Not Found") })
        .layer(middleware::from_fn(cors));
    Router::new()
        .nest("/api", api)
        .route("/config.json", get(config))
        .fallback(asset)
        .with_state(state)
}

/// The page calls the API on the proxy's port, a different origin.
async fn cors(req: Request, next: Next) -> Response {
    let mut res = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let headers = res.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    res
}

fn error(status: StatusCode, message: &str) -> Response {
    (
        status,
        axum::Json(json!({ "error": message, "status": status.as_u16() })),
    )
        .into_response()
}

async fn items() -> Response {
    let items: Vec<_> = catalog::ITEMS.iter().map(catalog::Listed::new).collect();
    axum::Json(json!({ "count": items.len(), "items": items })).into_response()
}

async fn item(Path(id): Path<String>) -> Response {
    match id.parse().ok().and_then(catalog::item) {
        Some(item) => axum::Json(catalog::Listed::new(item)).into_response(),
        None => error(StatusCode::NOT_FOUND, "No such item"),
    }
}

async fn image(Path(file): Path<String>) -> Response {
    let svg = file
        .strip_suffix(".svg")
        .and_then(|id| id.parse().ok())
        .and_then(catalog::image);
    match svg {
        Some(svg) => ([(header::CONTENT_TYPE, "image/svg+xml")], svg).into_response(),
        None => error(StatusCode::NOT_FOUND, "No such image"),
    }
}

#[derive(Debug, Deserialize)]
struct OrderRequest {
    item_id: u32,
    #[serde(default = "one")]
    quantity: u32,
}

const fn one() -> u32 {
    1
}

async fn order(State(state): Shared, body: Bytes) -> Response {
    let Ok(request) = serde_json::from_slice::<OrderRequest>(&body) else {
        return error(
            StatusCode::BAD_REQUEST,
            "Send {\"item_id\": 1, \"quantity\": 1}",
        );
    };
    let Some(item) = catalog::item(request.item_id) else {
        return error(StatusCode::NOT_FOUND, "No such item");
    };
    if request.quantity == 0 || request.quantity > item.stock {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "Not that many in stock");
    }
    let number = state.orders.fetch_add(1, Ordering::Relaxed) + 1;
    (
        StatusCode::CREATED,
        axum::Json(json!({
            "order": number,
            "item_id": item.id,
            "quantity": request.quantity,
            "total_cents": u64::from(item.price_cents) * u64::from(request.quantity),
        })),
    )
        .into_response()
}

async fn stats(State(state): Shared) -> Response {
    axum::Json(json!({
        "orders": state.orders.load(Ordering::Relaxed),
        "items": catalog::ITEMS.len(),
        "in_stock": catalog::ITEMS.iter().map(|item| item.stock).sum::<u32>(),
        "uptime_s": state.started.elapsed().as_secs(),
    }))
    .into_response()
}

/// Where the page sends its API calls: the proxy's port, on whatever host
/// the page was opened on.
async fn config(State(state): Shared) -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(json!({ "proxy_port": state.proxy_port, "proxy_host": state.proxy_host })),
    )
        .into_response()
}

async fn asset(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response();
    }
    let path = match uri.path().trim_start_matches('/') {
        "" => "index.html",
        path => path,
    };
    let Some(file) = Assets::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = match file.metadata.mimetype() {
        "text/html" => "text/html; charset=utf-8",
        "text/css" => "text/css; charset=utf-8",
        "text/javascript" | "application/javascript" => "text/javascript; charset=utf-8",
        other => other,
    };
    let mut res = Response::new(Body::from(file.data.into_owned()));
    let headers = res.headers_mut();
    if let Ok(mime) = HeaderValue::from_str(mime) {
        headers.insert(header::CONTENT_TYPE, mime);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    res
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use tower::ServiceExt as _;

    use super::*;

    fn app() -> Router {
        router(Arc::new(AppState {
            proxy_port: 8080,
            proxy_host: None,
            orders: AtomicU64::new(0),
            started: Instant::now(),
        }))
    }

    async fn send(app: &Router, method: &str, path: &str, body: &str) -> (StatusCode, Response) {
        let res = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method(method)
                    .uri(path)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        (res.status(), res)
    }

    async fn json(res: Response) -> serde_json::Value {
        serde_json::from_slice(&to_bytes(res.into_body(), 1 << 20).await.unwrap()).unwrap()
    }

    #[test]
    fn the_config_parses_with_every_rule_off() {
        let config = vulna_core::Config::from_toml(CONFIG).unwrap();
        assert!(config.rules.len() >= 5);
        assert!(config.rules.iter().all(|rule| !rule.enabled));
        assert!(config.capture.enabled);
        assert!(config.upstreams.is_empty(), "the demo adds its own");
    }

    #[tokio::test]
    async fn serves_the_api_with_cors() {
        let app = app();
        let (status, res) = send(&app, "GET", "/api/items", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let body = json(res).await;
        assert_eq!(body["count"], 8);
        assert_eq!(body["items"][0]["image"], "/api/images/1.svg");
        assert_eq!(body["items"][0]["name"], "Orbit lamp");

        let (status, res) = send(&app, "OPTIONS", "/api/orders", "").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(
            res.headers()[header::ACCESS_CONTROL_ALLOW_METHODS],
            "GET, POST, OPTIONS"
        );

        let (status, res) = send(&app, "GET", "/api/items/3", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json(res).await["name"], "Wave speaker");
        for missing in [
            "/api/items/0",
            "/api/items/x",
            "/api/images/9.svg",
            "/api/nope",
        ] {
            let (status, res) = send(&app, "GET", missing, "").await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
            assert_eq!(res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        }

        let (status, res) = send(&app, "GET", "/api/images/4.svg", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "image/svg+xml");
    }

    #[tokio::test]
    async fn orders_count_in_the_stats() {
        let app = app();
        let (status, res) =
            send(&app, "POST", "/api/orders", r#"{"item_id":2,"quantity":3}"#).await;
        assert_eq!(status, StatusCode::CREATED);
        let order = json(res).await;
        assert_eq!(order["order"], 1);
        assert_eq!(order["total_cents"], 4800);
        for (body, expected) in [
            ("nope", StatusCode::BAD_REQUEST),
            (r#"{"item_id":42}"#, StatusCode::NOT_FOUND),
            (
                r#"{"item_id":4,"quantity":0}"#,
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                r#"{"item_id":4,"quantity":4}"#,
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
        ] {
            assert_eq!(
                send(&app, "POST", "/api/orders", body).await.0,
                expected,
                "{body}"
            );
        }
        let (_, res) = send(&app, "GET", "/api/stats", "").await;
        let numbers = json(res).await;
        assert_eq!(numbers["orders"], 1);
        assert_eq!(numbers["items"], 8);
    }

    #[tokio::test]
    async fn serves_the_page_and_where_the_proxy_is() {
        let app = app();
        let (status, res) = send(&app, "GET", "/", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            res.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        let page = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        assert!(String::from_utf8_lossy(&page).contains("Vulna demo app"));
        let (status, res) = send(&app, "GET", "/config.json", "").await;
        assert_eq!(status, StatusCode::OK);
        let config = json(res).await;
        assert_eq!(config["proxy_port"], 8080);
        assert_eq!(config["proxy_host"], serde_json::Value::Null);
        assert_eq!(send(&app, "GET", "/app.js", "").await.0, StatusCode::OK);
        assert_eq!(
            send(&app, "GET", "/missing.js", "").await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(&app, "POST", "/", "").await.0,
            StatusCode::METHOD_NOT_ALLOWED
        );
    }
}
