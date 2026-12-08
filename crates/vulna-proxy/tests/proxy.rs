//! End-to-end tests: a real proxy on a loopback port in front of real upstreams.

use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http::{Method, Request, Response, StatusCode};
use http_body_util::{BodyExt, Channel, Full, combinators::UnsyncBoxBody};
use hyper::body::Incoming;
use hyper_util::{
    client::legacy::Client,
    rt::{TokioExecutor, TokioIo},
};
use tokio::{net::TcpListener, sync::oneshot};
use tokio_tungstenite::tungstenite::Message;
use vulna_core::{Engine, Module, Percent, RequestEvent, RuleConfig, RuleSet, UpstreamConfig};
use vulna_proxy::{Proxy, Upstreams};

type TestBody = UnsyncBoxBody<Bytes, Infallible>;

fn full(s: impl Into<Bytes>) -> TestBody {
    Full::new(s.into()).boxed_unsync()
}

/// Echoes the request as `METHOD path host xff body`, and streams three SSE events
/// 200 ms apart on `/sse`.
async fn upstream_handler(req: Request<Incoming>) -> Result<Response<TestBody>, Infallible> {
    if req.uri().path() == "/sse" {
        let (mut tx, body) = Channel::<Bytes, Infallible>::new(1);
        tokio::spawn(async move {
            for i in 0..3 {
                if tx
                    .send_data(Bytes::from(format!("data: tick {i}\n\n")))
                    .await
                    .is_err()
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
        let res = Response::builder()
            .header("content-type", "text/event-stream")
            .body(body.boxed_unsync())
            .unwrap();
        return Ok(res);
    }

    if req.uri().path() == "/count" {
        let mut body = req.into_body();
        let (mut bytes, mut frames) = (0usize, 0usize);
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.unwrap().into_data() {
                bytes += data.len();
                frames += 1;
            }
        }
        return Ok(Response::new(full(format!(
            "{bytes} bytes in {frames} frames"
        ))));
    }

    let header = |name: &str| {
        req.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("-")
            .to_owned()
    };
    let head = format!(
        "{} {} {} {} {}",
        req.method(),
        req.uri(),
        header("host"),
        header("x-forwarded-for"),
        header("x-secret"),
    );
    let body = req.into_body().collect().await.unwrap().to_bytes();
    let text = format!("{head} {}", String::from_utf8_lossy(&body));
    Ok(Response::builder()
        .header("x-upstream", "1")
        .header("connection", "x-hop")
        .header("x-hop", "1")
        .header("keep-alive", "timeout=5")
        .body(full(text))
        .unwrap())
}

async fn spawn_http_upstream() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(
                        TokioIo::new(stream),
                        hyper::service::service_fn(upstream_handler),
                    )
                    .await;
            });
        }
    });
    addr
}

async fn spawn_ws_upstream() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(msg)) = ws.next().await {
                    if msg.is_text() {
                        let reply = format!("echo: {}", msg.into_text().unwrap());
                        ws.send(Message::text(reply)).await.unwrap();
                    }
                }
            });
        }
    });
    addr
}

struct Harness {
    addr: SocketAddr,
    events: Arc<Mutex<Vec<RequestEvent>>>,
    engine: Arc<Engine>,
    _shutdown: oneshot::Sender<()>,
}

impl Harness {
    async fn start(upstreams: Vec<UpstreamConfig>, rules: Vec<RuleConfig>, seed: u64) -> Self {
        let engine = Arc::new(Engine::new(RuleSet::new(rules).unwrap(), Some(seed)));
        engine.set_armed(true);
        let proxy = Proxy::new(Arc::clone(&engine), Upstreams::new(&upstreams).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = Arc::clone(&events);
        let (tx, rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            proxy
                .serve(
                    listener,
                    Arc::new(move |e| sink_events.lock().unwrap().push(e)),
                    async {
                        let _ = rx.await;
                    },
                )
                .await
                .unwrap();
        });
        Self {
            addr,
            events,
            engine,
            _shutdown: tx,
        }
    }

    async fn with_http_upstream(rules: Vec<RuleConfig>, seed: u64) -> Self {
        let up = spawn_http_upstream().await;
        Self::start(vec![upstream("api", up, "/")], rules, seed).await
    }

    fn client() -> Client<hyper_util::client::legacy::connect::HttpConnector, TestBody> {
        Client::builder(TokioExecutor::new()).build_http()
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    async fn request(&self, req: Request<Full<Bytes>>) -> (Response<Incoming>, Duration) {
        let client = Client::builder(TokioExecutor::new()).build_http::<Full<Bytes>>();
        let started = Instant::now();
        let res = client.request(req).await.unwrap();
        (res, started.elapsed())
    }

    async fn get(&self, path: &str) -> (StatusCode, String, Duration) {
        let req = Request::get(self.url(path)).body(Full::default()).unwrap();
        let (res, took) = self.request(req).await;
        let status = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap(), took)
    }

    fn events(&self) -> Vec<RequestEvent> {
        self.events.lock().unwrap().clone()
    }
}

fn upstream(name: &str, addr: SocketAddr, prefix: &str) -> UpstreamConfig {
    UpstreamConfig {
        name: name.into(),
        url: format!("http://{addr}"),
        prefix: prefix.into(),
        strip_prefix: false,
    }
}

fn rule(id: &str, path: &str, probability: f64, module: Module) -> RuleConfig {
    RuleConfig {
        id: id.into(),
        enabled: true,
        method: None,
        path: path.into(),
        header: None,
        probability: Percent::new(probability).unwrap(),
        module,
    }
}

#[tokio::test]
async fn passes_requests_through() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    let req = Request::builder()
        .method(Method::POST)
        .uri(h.url("/api/orders?page=2"))
        .header("connection", "x-secret")
        .header("x-secret", "hop-by-hop")
        .body(Full::new(Bytes::from_static(b"{\"qty\":1}")))
        .unwrap();
    let (res, _) = h.request(req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["x-upstream"], "1");
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let up_addr = h.events()[0].upstream.clone();
    assert_eq!(up_addr.as_deref(), Some("api"));
    let text = String::from_utf8(body.to_vec()).unwrap();
    let mut parts = text.split(' ');
    assert_eq!(parts.next(), Some("POST"));
    assert_eq!(parts.next(), Some("/api/orders?page=2"));
    assert!(
        parts.next().unwrap().starts_with("127.0.0.1:"),
        "host rewritten: {text}"
    );
    assert_eq!(parts.next(), Some("127.0.0.1"));
    assert_eq!(
        parts.next(),
        Some("-"),
        "connection-listed header leaked: {text}"
    );
    assert_eq!(parts.next(), Some("{\"qty\":1}"));

    let events = h.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].method, "POST");
    assert_eq!(events[0].path, "/api/orders?page=2");
    assert_eq!(events[0].upstream_status, Some(200));
    assert!(!events[0].is_disturbed());
}

#[tokio::test]
async fn injects_latency() {
    let h = Harness::with_http_upstream(
        vec![rule(
            "slow",
            "/api/**",
            100.0,
            Module::Latency {
                delay_ms: 400,
                jitter_ms: 0,
            },
        )],
        0,
    )
    .await;
    let (status, _, took) = h.get("/api/feed").await;
    assert_eq!(status, StatusCode::OK);
    assert!(took >= Duration::from_millis(400), "took {took:?}");

    let (_, _, fast) = h.get("/health").await;
    assert!(
        fast < Duration::from_millis(200),
        "unmatched path was slow: {fast:?}"
    );

    let events = h.events();
    assert_eq!(events[0].applied[0].tag, "+400ms");
    assert!(events[0].total_ms >= 400.0);
    assert_eq!(events[1].applied, Vec::new());
}

#[tokio::test]
async fn injects_errors_reproducibly_with_a_seed() {
    let rules = || {
        vec![rule(
            "orders-500",
            "/api/orders",
            30.0,
            Module::Error {
                status: 500,
                body: None,
            },
        )]
    };
    let h = Harness::with_http_upstream(rules(), 42).await;

    let reference = Engine::new(RuleSet::new(rules()).unwrap(), Some(42));
    reference.set_armed(true);
    let probe = Request::get("/api/orders").body(()).unwrap();

    let mut injected = 0;
    for _ in 0..60 {
        let expected = reference.decide(&probe).replacement().is_some();
        let (status, body, _) = h.get("/api/orders").await;
        if expected {
            injected += 1;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(body, r#"{"error":"Internal Server Error","status":500}"#);
        } else {
            assert_eq!(status, StatusCode::OK);
        }
    }
    assert!((8..=30).contains(&injected), "injected {injected} of 60");

    let events = h.events();
    let failed = events.iter().filter(|e| e.status == Some(500)).count();
    assert_eq!(failed, injected);
    assert!(
        events
            .iter()
            .filter(|e| e.status == Some(500))
            .all(|e| e.upstream_status == Some(200) && e.applied[0].rule_id == "orders-500")
    );
}

#[tokio::test]
async fn safe_mode_leaves_traffic_alone() {
    let h = Harness::with_http_upstream(
        vec![rule(
            "boom",
            "**",
            100.0,
            Module::Error {
                status: 503,
                body: None,
            },
        )],
        0,
    )
    .await;
    h.engine.set_armed(false);
    assert_eq!(h.get("/").await.0, StatusCode::OK);
    h.engine.set_armed(true);
    assert_eq!(h.get("/").await.0, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn reports_unreachable_upstreams() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = closed.local_addr().unwrap();
    drop(closed);
    let live = spawn_http_upstream().await;
    let h = Harness::start(
        vec![
            upstream("dead", dead, "/dead"),
            upstream("api", live, "/api"),
        ],
        vec![],
        0,
    )
    .await;

    let (status, body, _) = h.get("/dead/x").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(body.contains("upstream `dead` failed"), "{body}");

    let (status, body, _) = h.get("/nowhere").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(body.contains("no upstream matches /nowhere"), "{body}");

    let (status, _, _) = h.get("/api/ok").await;
    assert_eq!(status, StatusCode::OK);

    let events = h.events();
    assert_eq!(events[0].upstream.as_deref(), Some("dead"));
    assert_eq!(events[0].upstream_status, None);
    assert!(events[0].error.is_some());
    assert_eq!(events[1].upstream, None);
}

#[tokio::test]
async fn streams_server_sent_events() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    let req = Request::get(h.url("/sse")).body(Full::default()).unwrap();
    let (res, _) = h.request(req).await;
    assert_eq!(res.headers()["content-type"], "text/event-stream");

    let started = Instant::now();
    let mut body = res.into_body();
    let mut arrivals = Vec::new();
    while let Some(frame) = body.frame().await {
        if let Ok(data) = frame.unwrap().into_data() {
            arrivals.push((started.elapsed(), data));
        }
    }
    let text: String = arrivals
        .iter()
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .collect();
    assert_eq!(text, "data: tick 0\n\ndata: tick 1\n\ndata: tick 2\n\n");
    let first = arrivals.first().unwrap().0;
    let last = arrivals.last().unwrap().0;
    assert!(
        last.saturating_sub(first) >= Duration::from_millis(300),
        "events were buffered, not streamed: {arrivals:?}"
    );
}

#[tokio::test]
async fn tunnels_websockets() {
    let http = spawn_http_upstream().await;
    let ws = spawn_ws_upstream().await;
    let h = Harness::start(
        vec![upstream("api", http, "/"), upstream("live", ws, "/ws")],
        vec![rule(
            "slow-ws",
            "/ws",
            100.0,
            Module::Latency {
                delay_ms: 150,
                jitter_ms: 0,
            },
        )],
        0,
    )
    .await;

    let started = Instant::now();
    let (mut socket, res) = tokio_tungstenite::connect_async(format!("ws://{}/ws", h.addr))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SWITCHING_PROTOCOLS);
    assert!(started.elapsed() >= Duration::from_millis(150));

    for i in 0..3 {
        socket.send(Message::text(format!("hi {i}"))).await.unwrap();
        let reply = socket.next().await.unwrap().unwrap();
        assert_eq!(reply.into_text().unwrap().as_str(), format!("echo: hi {i}"));
    }
    socket.close(None).await.unwrap();

    let events = h.events();
    assert_eq!(events.len(), 1);
    assert!(events[0].upgrade);
    assert_eq!(events[0].status, Some(101));
    assert_eq!(events[0].upstream.as_deref(), Some("live"));
}

#[tokio::test]
async fn streams_request_bodies() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    let (mut tx, body) = Channel::<Bytes, Infallible>::new(1);
    let sender = tokio::spawn(async move {
        for _ in 0..16 {
            tx.send_data(Bytes::from(vec![b'x'; 64 * 1024]))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let req = Request::post(h.url("/count"))
        .body(body.boxed_unsync())
        .unwrap();
    let res = Harness::client().request(req).await.unwrap();
    sender.await.unwrap();
    let text = res.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(text.to_vec()).unwrap();
    let (bytes, frames) = text.split_once(" bytes in ").unwrap();
    assert_eq!(bytes, (16 * 64 * 1024).to_string());
    // Buffering the whole upload would arrive as one or two frames.
    let frames: usize = frames.trim_end_matches(" frames").parse().unwrap();
    assert!(frames >= 8, "{text}");
}

#[tokio::test]
async fn matches_on_method_and_header_end_to_end() {
    let mut beta_only = rule(
        "beta-503",
        "/api/**",
        100.0,
        Module::Error {
            status: 503,
            body: None,
        },
    );
    beta_only.method = Some("post".into());
    beta_only.header = Some(vulna_core::HeaderMatch {
        name: "x-beta".into(),
        value: Some("1".into()),
    });
    let h = Harness::with_http_upstream(vec![beta_only], 0).await;
    let send = |method: Method, beta: Option<&'static str>| {
        let mut req = Request::builder().method(method).uri(h.url("/api/orders"));
        if let Some(v) = beta {
            req = req.header("x-beta", v);
        }
        h.request(req.body(Full::default()).unwrap())
    };
    assert_eq!(send(Method::POST, Some("1")).await.0.status(), 503);
    assert_eq!(send(Method::POST, Some("0")).await.0.status(), 200);
    assert_eq!(send(Method::POST, None).await.0.status(), 200);
    assert_eq!(send(Method::GET, Some("1")).await.0.status(), 200);
}

#[tokio::test]
async fn serves_h2c_clients() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    let client = Client::builder(TokioExecutor::new())
        .http2_only(true)
        .build_http::<Full<Bytes>>();
    let req = Request::get(h.url("/api/h2"))
        .header("cookie", "a=1")
        .header("cookie", "b=2")
        .body(Full::default())
        .unwrap();
    let res = client.request(req).await.unwrap();
    assert_eq!(res.version(), http::Version::HTTP_2);
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).starts_with("GET /api/h2 127.0.0.1:"));
}

#[tokio::test]
async fn strips_upstream_prefixes() {
    let up = spawn_http_upstream().await;
    let mut auth = upstream("auth", up, "/auth");
    auth.strip_prefix = true;
    let h = Harness::start(vec![auth], vec![], 0).await;
    let (status, body, _) = h.get("/auth/login?next=%2F").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.starts_with("GET /login?next=%2F "), "{body}");
}

#[tokio::test]
async fn injected_error_on_a_websocket_is_a_plain_response() {
    let ws = spawn_ws_upstream().await;
    let h = Harness::start(
        vec![upstream("live", ws, "/")],
        vec![rule(
            "ws-503",
            "/ws",
            100.0,
            Module::Error {
                status: 503,
                body: None,
            },
        )],
        0,
    )
    .await;
    let err = tokio_tungstenite::connect_async(format!("ws://{}/ws", h.addr))
        .await
        .unwrap_err();
    match err {
        tokio_tungstenite::tungstenite::Error::Http(res) => {
            assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
        other => panic!("expected an HTTP error, got {other:?}"),
    }
    let events = h.events();
    assert!(events[0].upgrade);
    assert_eq!(events[0].status, Some(503));
    assert_eq!(events[0].upstream_status, Some(101));
}

#[tokio::test]
async fn injected_error_still_applies_when_the_upstream_is_down() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = closed.local_addr().unwrap();
    drop(closed);
    let h = Harness::start(
        vec![upstream("dead", dead, "/")],
        vec![rule(
            "boom",
            "**",
            100.0,
            Module::Error {
                status: 429,
                body: None,
            },
        )],
        0,
    )
    .await;
    assert_eq!(h.get("/x").await.0, StatusCode::TOO_MANY_REQUESTS);
    let e = &h.events()[0];
    assert_eq!(e.status, Some(429));
    assert_eq!(e.upstream_status, None);
    assert!(e.error.is_some());
}

#[tokio::test]
async fn records_requests_the_client_abandons() {
    use tokio::io::AsyncWriteExt;

    let h = Harness::with_http_upstream(
        vec![rule(
            "slow",
            "**",
            100.0,
            Module::Latency {
                delay_ms: 2000,
                jitter_ms: 0,
            },
        )],
        0,
    )
    .await;
    let mut stream = tokio::net::TcpStream::connect(h.addr).await.unwrap();
    stream
        .write_all(b"GET /api/feed HTTP/1.1\r\nhost: x\r\n\r\n")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(stream);

    let deadline = Instant::now() + Duration::from_secs(1);
    while h.events().is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let events = h.events();
    assert_eq!(events.len(), 1, "abandoned request was not recorded");
    assert_eq!(events[0].status, None);
    assert_eq!(events[0].applied[0].rule_id, "slow");
}

#[tokio::test]
async fn strips_hop_by_hop_headers_from_responses() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    let req = Request::get(h.url("/api/x")).body(Full::default()).unwrap();
    let (res, _) = h.request(req).await;
    assert!(!res.headers().contains_key("keep-alive"));
    assert!(!res.headers().contains_key("x-hop"));
    assert_eq!(res.headers()["x-upstream"], "1");
}
