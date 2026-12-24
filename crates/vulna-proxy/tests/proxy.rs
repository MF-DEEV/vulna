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
use tokio::{
    net::{TcpListener, TcpSocket},
    sync::oneshot,
};
use tokio_tungstenite::tungstenite::Message;
use vulna_core::{
    BodyState, Engine, EventSink, Exchange, Module, Percent, RequestEvent, RuleConfig, RuleSet,
    UpstreamConfig,
};
use vulna_proxy::{Proxy, Upstreams};

type TestBody = UnsyncBoxBody<Bytes, Infallible>;

fn full(s: impl Into<Bytes>) -> TestBody {
    Full::new(s.into()).boxed_unsync()
}

/// Every request target the HTTP upstreams got. Tests run side by side, so one
/// that waits for its request gives it a query of its own.
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Waits until an upstream has `target`, so the request is surely in flight.
async fn upstream_has(target: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !SEEN.lock().unwrap().iter().any(|t| t == target) {
        assert!(Instant::now() < deadline, "{target} never got there");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Echoes the request as `METHOD path host xff body`, and streams three SSE events
/// 200 ms apart on `/sse` (the same as plain text on `/stream`).
async fn upstream_handler(req: Request<Incoming>) -> Result<Response<TestBody>, Infallible> {
    SEEN.lock().unwrap().push(req.uri().to_string());
    if req.uri().path() == "/sse" || req.uri().path() == "/stream" {
        let content_type = if req.uri().path() == "/sse" {
            "text/event-stream"
        } else {
            "text/plain"
        };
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
            .header("content-type", content_type)
            .body(body.boxed_unsync())
            .unwrap();
        return Ok(res);
    }

    if req.uri().path() == "/slow" {
        tokio::time::sleep(Duration::from_secs(2)).await;
        return Ok(Response::new(full("late")));
    }

    if req.uri().path() == "/big" {
        return Ok(Response::builder()
            .header("content-length", 256 * 1024)
            .body(full(vec![b'x'; 256 * 1024]))
            .unwrap());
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

/// Keeps every event, updated in place when its body ends, plus captured exchanges.
#[derive(Default)]
struct Sink {
    events: Mutex<Vec<RequestEvent>>,
    exchanges: Mutex<Vec<(u64, Arc<Exchange>)>>,
}

impl EventSink for Sink {
    fn record(&self, event: RequestEvent) {
        self.events.lock().unwrap().push(event);
    }

    fn record_captured(&self, event: RequestEvent, exchange: Arc<Exchange>) {
        self.exchanges.lock().unwrap().push((event.id, exchange));
        self.record(event);
    }

    fn finish(&self, event: RequestEvent) {
        let mut events = self.events.lock().unwrap();
        if let Some(slot) = events.iter_mut().find(|e| e.id == event.id) {
            *slot = event;
        }
    }
}

struct Harness {
    addr: SocketAddr,
    sink: Arc<Sink>,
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
        let sink = Arc::new(Sink::default());
        let proxy_sink = Arc::clone(&sink) as Arc<dyn EventSink>;
        let (tx, rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            proxy
                .serve(listener, proxy_sink, async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        Self {
            addr,
            sink,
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
        self.sink.events.lock().unwrap().clone()
    }

    fn exchange(&self, id: u64) -> Arc<Exchange> {
        let exchanges = self.sink.exchanges.lock().unwrap();
        let (_, exchange) = exchanges.iter().find(|(i, _)| *i == id).unwrap();
        Arc::clone(exchange)
    }

    /// Waits up to two seconds for `done` to hold for the recorded events.
    async fn wait_for(&self, done: impl Fn(&[RequestEvent]) -> bool) -> Vec<RequestEvent> {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let events = self.events();
            if done(&events) || Instant::now() > deadline {
                return events;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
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
    let (_refusing, dead) = refusing_addr();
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
    let (_refusing, dead) = refusing_addr();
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

    let events = h.wait_for(|e| !e.is_empty()).await;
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

/// Answers every request with a 100-byte `content-length` but sends only `sent`
/// bytes before closing the connection.
async fn spawn_truncating_upstream(sent: usize) -> SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n";
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&vec![b'x'; sent]).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    addr
}

#[tokio::test]
async fn a_body_the_upstream_cuts_short_is_logged_as_failed() {
    let up = spawn_truncating_upstream(10).await;
    let h = Harness::start(vec![upstream("api", up, "/")], vec![], 0).await;
    let req = Request::get(h.url("/api/feed"))
        .body(Full::default())
        .unwrap();
    let (res, _) = h.request(req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.into_body().collect().await.is_err());

    let events = h
        .wait_for(|e| {
            e.first()
                .and_then(|e| e.body.as_ref())
                .is_some_and(|b| b.state != BodyState::Streaming)
        })
        .await;
    let event = &events[0];
    assert_eq!(event.status, Some(200));
    let body = event.body.as_ref().unwrap();
    assert_eq!(body.state, BodyState::Failed, "{body:?}");
    assert_eq!(body.bytes, 10);
    assert!(body.error.is_some());
}

#[tokio::test]
async fn complete_bodies_are_counted() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    let (_, text, _) = h.get("/api/x").await;
    let events = h
        .wait_for(|e| {
            e.first()
                .and_then(|e| e.body.as_ref())
                .is_some_and(|b| b.state == BodyState::Complete)
        })
        .await;
    let body = events[0].body.clone().unwrap();
    assert_eq!(body.state, BodyState::Complete);
    assert_eq!(body.bytes, text.len() as u64);
}

#[tokio::test]
async fn a_client_leaving_mid_stream_abandons_the_body() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    for path in ["/stream", "/sse"] {
        let req = Request::get(h.url(path)).body(Full::default()).unwrap();
        let (res, _) = h.request(req).await;
        let mut body = res.into_body();
        body.frame().await.unwrap().unwrap();
        drop(body);
    }
    let events = h
        .wait_for(|e| {
            e.len() == 2
                && e.iter().all(|e| {
                    e.body
                        .as_ref()
                        .is_some_and(|b| b.state != BodyState::Streaming)
                })
        })
        .await;
    let body = events[0].body.clone().unwrap();
    assert_eq!(body.state, BodyState::Abandoned, "{body:?}");
    assert_eq!(body.bytes, "data: tick 0\n\n".len() as u64);
    // Closing an event stream is how it ends, not a failure.
    let sse = events[1].body.clone().unwrap();
    assert_eq!(sse.state, BodyState::Complete, "{sse:?}");
    assert_eq!(sse.error, None);
}

async fn gzip_handler(req: Request<Incoming>) -> Result<Response<TestBody>, Infallible> {
    use std::io::Write as _;

    let sent = req.into_body().collect().await.unwrap().to_bytes();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    write!(
        gz,
        r#"{{"echo":{},"items":[1,2,3]}}"#,
        String::from_utf8_lossy(&sent)
    )
    .unwrap();
    Ok(Response::builder()
        .header("content-type", "application/json")
        .header("content-encoding", "gzip")
        .body(full(gz.finish().unwrap()))
        .unwrap())
}

#[tokio::test]
async fn captures_compressed_bodies_end_to_end() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(
                TokioIo::new(stream),
                hyper::service::service_fn(gzip_handler),
            ));
        }
    });
    let h = Harness::start(vec![upstream("api", up, "/")], vec![], 0).await;
    h.engine.set_capture(true);

    let req = Request::post(h.url("/api/orders"))
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from_static(b"\"qty\"")))
        .unwrap();
    let (res, _) = h.request(req).await;
    assert_eq!(res.headers()["content-encoding"], "gzip");
    let wire = res.into_body().collect().await.unwrap().to_bytes();

    let events = h
        .wait_for(|e| {
            e.first()
                .and_then(|e| e.body.as_ref())
                .is_some_and(|b| b.state == BodyState::Complete)
        })
        .await;
    assert!(events[0].captured);
    let snap = h.exchange(events[0].id).snapshot();
    assert_eq!(snap.request.body.text.as_deref(), Some("\"qty\""));
    assert!(
        snap.request
            .headers
            .iter()
            .any(|x| x.name == "content-type" && x.value == "application/json")
    );
    let expected = r#"{"echo":"qty","items":[1,2,3]}"#;
    for message in [snap.upstream.unwrap(), snap.delivered.unwrap()] {
        assert_eq!(message.status, Some(200));
        assert_eq!(message.body.text.as_deref(), Some(expected));
        assert!(message.body.decoded);
        assert_eq!(message.body.encoding.as_deref(), Some("gzip"));
        assert_eq!(message.body.size, wire.len() as u64);
        assert_eq!(message.body.state, BodyState::Complete);
    }
}

#[tokio::test]
async fn mutates_compressed_json_end_to_end() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(
                TokioIo::new(stream),
                hyper::service::service_fn(gzip_handler),
            ));
        }
    });
    let h = Harness::start(
        vec![upstream("api", up, "/")],
        vec![rule(
            "mangle",
            "/api/**",
            100.0,
            Module::Mutate {
                mutations: vec![vulna_core::Mutation::Null],
                rate: Percent::ALWAYS,
                seed: Some(3),
            },
        )],
        0,
    )
    .await;
    h.engine.set_capture(true);

    let req = Request::post(h.url("/api/orders"))
        .body(Full::new(Bytes::from_static(b"\"qty\"")))
        .unwrap();
    let (res, _) = h.request(req).await;
    assert!(!res.headers().contains_key("content-encoding"));
    let length: usize = res.headers()["content-length"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.len(), length);
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["echo"], serde_json::Value::Null);

    let events = h
        .wait_for(|e| {
            e.first()
                .and_then(|e| e.body.as_ref())
                .is_some_and(|b| b.state == BodyState::Complete)
        })
        .await;
    let report = events[0].mutation.clone().unwrap();
    assert!(report.total >= 1);
    assert_eq!(
        events[0].applied[0].tag,
        format!("mutated {}", report.total)
    );
    let snap = h.exchange(events[0].id).snapshot();
    assert_eq!(
        snap.upstream.unwrap().body.text.as_deref(),
        Some(r#"{"echo":"qty","items":[1,2,3]}"#)
    );
    let delivered = snap.delivered.unwrap();
    assert_eq!(delivered.body.encoding, None);
    assert_eq!(
        delivered.body.text.as_deref(),
        std::str::from_utf8(&body).ok()
    );
}

#[tokio::test]
async fn a_body_cut_under_a_mutate_rule_still_delivers_what_arrived() {
    let up = spawn_truncating_upstream(59).await;
    let h = Harness::start(
        vec![upstream("api", up, "/")],
        vec![rule(
            "mangle",
            "**",
            100.0,
            Module::Mutate {
                mutations: vec![vulna_core::Mutation::Null],
                rate: Percent::ALWAYS,
                seed: None,
            },
        )],
        0,
    )
    .await;
    let req = Request::get(h.url("/api/feed"))
        .body(Full::default())
        .unwrap();
    let (res, _) = h.request(req).await;
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    let mut received = 0;
    let mut failed = false;
    while let Some(frame) = body.frame().await {
        if let Ok(frame) = frame {
            received += frame.into_data().map_or(0, |d| d.len());
        } else {
            failed = true;
            break;
        }
    }
    assert!(failed, "the cut must reach the client");
    assert_eq!(received, 59);
    let events = h
        .wait_for(|e| {
            e.first()
                .and_then(|e| e.body.as_ref())
                .is_some_and(|b| b.state != BodyState::Streaming)
        })
        .await;
    let report = events[0].mutation.clone().unwrap();
    assert!(report.skipped.unwrap().contains("broke off"));
    assert_eq!(events[0].body.as_ref().unwrap().state, BodyState::Failed);
    assert_eq!(events[0].applied, []);
}

fn drop_rule(mode: vulna_core::DropMode, after_bytes: Option<u64>) -> RuleConfig {
    rule("drop", "/api/**", 100.0, Module::Drop { mode, after_bytes })
}

/// Sends a raw HTTP/1.1 request and returns everything the proxy wrote back
/// before closing, or `None` if nothing arrived within `wait`.
async fn raw_get(addr: SocketAddr, path: &str, wait: Duration) -> Option<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let mut out = Vec::new();
    match tokio::time::timeout(wait, stream.read_to_end(&mut out)).await {
        Ok(_) => Some(out),
        Err(_) => None,
    }
}

#[tokio::test]
async fn drop_before_headers_closes_without_a_response() {
    let h = Harness::with_http_upstream(
        vec![drop_rule(vulna_core::DropMode::BeforeHeaders, None)],
        0,
    )
    .await;
    let written = raw_get(h.addr, "/api/orders", Duration::from_secs(2)).await;
    assert_eq!(written.as_deref(), Some(&b""[..]), "nothing but a close");
    // The connection is gone, but the proxy keeps serving.
    let (status, _, _) = h.get("/health").await;
    assert_eq!(status, StatusCode::OK);

    let events = h.events();
    assert_eq!(events[0].status, None);
    assert_eq!(events[0].upstream_status, Some(200));
    assert_eq!(events[0].applied[0].tag, "dropped");
}

#[tokio::test]
async fn drop_mid_body_cuts_the_body_on_the_wire() {
    let h =
        Harness::with_http_upstream(vec![drop_rule(vulna_core::DropMode::MidBody, Some(10))], 0)
            .await;
    let written = raw_get(h.addr, "/api/orders", Duration::from_secs(2))
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&written);
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(body.len(), 10);
    assert!(length > 10);

    let events = h
        .wait_for(|e| {
            e.first()
                .and_then(|e| e.body.as_ref())
                .is_some_and(|b| b.state != BodyState::Streaming)
        })
        .await;
    let body = events[0].body.clone().unwrap();
    assert_eq!(body.state, BodyState::Failed);
    assert_eq!(body.bytes, 10);
    assert_eq!(
        body.error.as_deref(),
        Some("Vulna cut the connection after sending 10 bytes")
    );
}

#[tokio::test]
async fn drop_hang_holds_the_connection_and_logs_right_away() {
    let h = Harness::with_http_upstream(vec![drop_rule(vulna_core::DropMode::Hang, None)], 0).await;
    let started = Instant::now();
    assert_eq!(
        raw_get(h.addr, "/api/orders", Duration::from_millis(500)).await,
        None,
        "nothing may arrive"
    );
    assert!(started.elapsed() >= Duration::from_millis(500));
    // Logged while the connection is still held, not only when the app gives up.
    let events = h.events();
    assert_eq!(events.len(), 1);
    assert!(events[0].error.as_deref().unwrap().contains("holding"));
    assert_eq!(events[0].applied[0].tag, "hung");
}

#[tokio::test]
async fn timeout_holds_a_fast_answer_until_the_limit() {
    let h = Harness::with_http_upstream(
        vec![rule(
            "gw",
            "/sse",
            100.0,
            Module::Timeout {
                after_ms: 300,
                status: 504,
            },
        )],
        0,
    )
    .await;
    // `/sse` answers at once; the timeout still holds it to 300 ms.
    let (status, body, took) = h.get("/sse").await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert!(body.contains("Gateway Timeout"));
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_millis(1000), "{took:?}");
    let e = &h.events()[0];
    assert_eq!(e.upstream_status, Some(200));
    assert_eq!(e.applied[0].tag, "timeout 300ms");
}

#[tokio::test]
async fn timeout_abandons_a_slow_upstream_and_lets_the_page_read_it() {
    let h = Harness::with_http_upstream(
        vec![rule(
            "gw",
            "/slow",
            100.0,
            Module::Timeout {
                after_ms: 300,
                status: 504,
            },
        )],
        0,
    )
    .await;
    let req = Request::get(h.url("/slow"))
        .header("origin", "http://localhost:5173")
        .body(Full::default())
        .unwrap();
    let (res, took) = h.request(req).await;
    assert_eq!(res.status(), StatusCode::GATEWAY_TIMEOUT);
    assert!(took < Duration::from_millis(1500), "{took:?}");
    assert_eq!(
        res.headers()["access-control-allow-origin"],
        "http://localhost:5173"
    );
    assert_eq!(res.headers()["access-control-allow-credentials"], "true");
    let e = &h.events()[0];
    assert_eq!(e.upstream_status, None);
    assert!(e.error.as_deref().unwrap().contains("had not answered"));
}

#[tokio::test]
async fn a_large_cut_delivers_every_byte_up_to_the_cut() {
    let cut = rule(
        "cut",
        "/big",
        100.0,
        Module::Drop {
            mode: vulna_core::DropMode::MidBody,
            after_bytes: None,
        },
    );
    let h = Harness::with_http_upstream(vec![cut], 0).await;
    for http2 in [false, true] {
        let client = Client::builder(TokioExecutor::new())
            .http2_only(http2)
            .build_http::<Full<Bytes>>();
        let res = client
            .request(Request::get(h.url("/big")).body(Full::default()).unwrap())
            .await
            .unwrap();
        let mut body = res.into_body();
        let mut received = 0;
        // A slow reader, so the proxy still holds bytes when it reaches the cut.
        while let Some(Ok(frame)) = body.frame().await {
            received += frame.into_data().map_or(0, |d| d.len());
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert_eq!(received, 128 * 1024, "http2: {http2}");
    }
}

#[tokio::test]
async fn shutdown_lets_go_of_held_connections() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let h = Harness::with_http_upstream(vec![drop_rule(vulna_core::DropMode::Hang, None)], 0).await;
    let mut stream = tokio::net::TcpStream::connect(h.addr).await.unwrap();
    // An answered request first: the proxy has the connection by then.
    stream
        .write_all(b"GET /ready HTTP/1.1\r\nhost: x\r\n\r\n")
        .await
        .unwrap();
    let mut answer = Vec::new();
    while !answer.ends_with(b" 127.0.0.1 - ") {
        assert_ne!(stream.read_buf(&mut answer).await.unwrap(), 0);
    }
    stream
        .write_all(b"GET /api/x HTTP/1.1\r\nhost: x\r\n\r\n")
        .await
        .unwrap();
    let mut written = Vec::new();
    let held = tokio::time::timeout(Duration::from_millis(200), stream.read_to_end(&mut written));
    assert!(held.await.is_err(), "the rule holds the connection");
    let started = Instant::now();
    drop(h);
    stream.read_to_end(&mut written).await.unwrap();
    assert!(written.is_empty(), "closed without an answer");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn offline_resets_new_connections_before_any_request() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let h =
        Harness::with_http_upstream(vec![rule("net-down", "**", 100.0, Module::Offline)], 0).await;
    let mut stream = tokio::net::TcpStream::connect(h.addr).await.unwrap();
    // The connect itself works; the first read sees the reset.
    let _ = stream.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n").await;
    let mut buf = [0u8; 64];
    let read = stream.read(&mut buf).await;
    assert!(
        matches!(&read, Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset),
        "{read:?}"
    );
    let events = h.wait_for(|e| !e.is_empty()).await;
    assert_eq!(events[0].method, "-");
    assert_eq!(events[0].path, "(new connection)");

    // A client that sends nothing is reset after a second.
    let mut silent = tokio::net::TcpStream::connect(h.addr).await.unwrap();
    let started = Instant::now();
    let read = silent.read(&mut buf).await;
    assert!(
        matches!(&read, Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset),
        "{read:?}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(events[0].status, None);
    assert_eq!(events[0].applied[0].tag, "offline");

    // Once the rule is off, connections go through again.
    h.engine.set_armed(false);
    assert_eq!(h.get("/api/x").await.0, StatusCode::OK);
}

#[tokio::test]
async fn going_offline_resets_open_connections() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    let req = Request::get(h.url("/sse")).body(Full::default()).unwrap();
    let (res, _) = h.request(req).await;
    let mut body = res.into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(&first[..], b"data: tick 0\n\n");

    let mut offline = rule("net-down", "**", 100.0, Module::Offline);
    h.engine
        .replace_rules(RuleSet::new(vec![offline.clone()]).unwrap());
    let next = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("the stream ended instead of hanging");
    assert!(matches!(next, Some(Err(_))), "{next:?}");
    let events = h
        .wait_for(|e| e.iter().any(|e| e.path == "(open connection)"))
        .await;
    assert!(
        events.iter().any(|e| e.path == "(open connection)"),
        "{events:?}"
    );
    // The stream that was cut is not taken for the app hanging up.
    let events = h
        .wait_for(|e| {
            e.iter().any(|e| {
                e.path == "/sse"
                    && e.body
                        .as_ref()
                        .is_some_and(|b| b.state != BodyState::Streaming)
            })
        })
        .await;
    let sse = events.iter().find(|e| e.path == "/sse").unwrap();
    let body = sse.body.as_ref().unwrap();
    assert_eq!(body.state, BodyState::Failed, "{sse:?}");
    assert_eq!(
        body.error.as_deref(),
        Some("an Offline rule reset the connection")
    );

    // Back online: new connections work again.
    offline.enabled = false;
    h.engine.replace_rules(RuleSet::new(vec![offline]).unwrap());
    assert_eq!(h.get("/api/x").await.0, StatusCode::OK);
}

#[tokio::test]
async fn going_offline_resets_open_websockets() {
    let http = spawn_http_upstream().await;
    let ws = spawn_ws_upstream().await;
    let h = Harness::start(
        vec![upstream("api", http, "/"), upstream("live", ws, "/ws")],
        vec![],
        0,
    )
    .await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", h.addr))
        .await
        .unwrap();
    socket.send(Message::text("hi")).await.unwrap();
    assert!(socket.next().await.unwrap().is_ok());

    h.engine
        .replace_rules(RuleSet::new(vec![rule("net-down", "**", 100.0, Module::Offline)]).unwrap());
    let next = tokio::time::timeout(Duration::from_secs(2), socket.next())
        .await
        .expect("the socket stayed open");
    let reset = matches!(
        &next,
        Some(Err(tokio_tungstenite::tungstenite::Error::Io(e)))
            if e.kind() == std::io::ErrorKind::ConnectionReset
    );
    assert!(reset, "{next:?}");
    let events = h
        .wait_for(|e| e.iter().any(|e| e.path == "(open connection)"))
        .await;
    assert!(
        events.iter().any(|e| e.path == "(open connection)"),
        "{events:?}"
    );
}

#[tokio::test]
async fn offline_on_some_paths_resets_those_requests_and_their_connection() {
    let h =
        Harness::with_http_upstream(vec![rule("down", "/api/**", 100.0, Module::Offline)], 0).await;
    assert_eq!(h.get("/health").await.0, StatusCode::OK);

    for http2 in [false, true] {
        let client = Client::builder(TokioExecutor::new())
            .http2_only(http2)
            .build_http::<Full<Bytes>>();
        let err = client
            .request(
                Request::get(h.url("/api/orders"))
                    .body(Full::default())
                    .unwrap(),
            )
            .await
            .unwrap_err();
        let text = format!("{err:?}");
        assert!(
            text.contains("reset") || text.contains("Reset") || text.contains("closed"),
            "http2 {http2}: {text}"
        );
    }
    let events = h.events();
    let offline: Vec<_> = events.iter().filter(|e| e.path == "/api/orders").collect();
    assert_eq!(offline.len(), 2);
    assert!(
        offline
            .iter()
            .all(|e| e.upstream.is_none() && e.status.is_none())
    );
}

#[tokio::test]
async fn bandwidth_paces_a_real_download() {
    let h = Harness::with_http_upstream(
        vec![rule(
            "slow-net",
            "/big",
            100.0,
            Module::Bandwidth {
                profile: vulna_core::NetworkProfile::Custom,
                down_kbps: Some(1000),
                up_kbps: None,
                latency_ms: Some(100),
            },
        )],
        0,
    )
    .await;
    // 262 144 bytes at 125 000 bytes a second, plus the 100 ms round trip.
    let started = Instant::now();
    let (status, body, headers_after) = h.get("/big").await;
    let took = started.elapsed();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), 256 * 1024);
    assert!(
        headers_after >= Duration::from_millis(100),
        "{headers_after:?}"
    );
    let expected = Duration::from_millis(100 + 2097);
    assert!(
        took > expected.mul_f64(0.95) && took < expected.mul_f64(1.10),
        "{took:?}"
    );
    assert_eq!(h.events()[0].applied[0].tag, "throttled 1000 kbps");
}

#[tokio::test]
async fn bandwidth_paces_a_real_upload_and_shares_the_link() {
    let h = Harness::with_http_upstream(
        vec![rule(
            "slow-net",
            "**",
            100.0,
            Module::Bandwidth {
                profile: vulna_core::NetworkProfile::Custom,
                down_kbps: Some(8000),
                up_kbps: Some(800),
                latency_ms: None,
            },
        )],
        0,
    )
    .await;
    // 100 000 bytes up at 100 000 bytes a second; the echo comes back fast.
    let req = Request::post(h.url("/echo"))
        .body(Full::new(Bytes::from(vec![b'u'; 100_000])))
        .unwrap();
    let (res, took) = h.request(req).await;
    let echoed = res.into_body().collect().await.unwrap().to_bytes();
    assert!(echoed.len() > 100_000);
    assert!(
        took > Duration::from_millis(950) && took < Duration::from_millis(1150),
        "{took:?}"
    );

    // Two downloads at once share the 1 000 000 bytes a second.
    let started = Instant::now();
    let (a, b) = tokio::join!(h.get("/big"), h.get("/big"));
    let both = started.elapsed();
    assert_eq!(a.1.len() + b.1.len(), 2 * 256 * 1024);
    let alone = Duration::from_micros(256 * 1024);
    assert!(
        both > alone.mul_f64(1.9) && both < alone.mul_f64(2.2),
        "{both:?}"
    );
}

#[tokio::test]
async fn requests_in_flight_when_offline_resets_name_the_rule() {
    let h = Harness::with_http_upstream(vec![], 0).await;
    // `/slow` answers after two seconds; the network goes down meanwhile.
    let slow = tokio::spawn({
        let url = h.url("/slow?in-flight");
        async move {
            Client::builder(TokioExecutor::new())
                .build_http::<Full<Bytes>>()
                .request(Request::get(url).body(Full::default()).unwrap())
                .await
        }
    });
    upstream_has("/slow?in-flight").await;
    h.engine
        .replace_rules(RuleSet::new(vec![rule("net-down", "**", 100.0, Module::Offline)]).unwrap());
    assert!(slow.await.unwrap().is_err());
    let events = h
        .wait_for(|e| {
            let has = |path: &str| e.iter().any(|e| e.path == path);
            has("/slow?in-flight") && has("(open connection)")
        })
        .await;
    let slow = events.iter().find(|e| e.path == "/slow?in-flight").unwrap();
    assert_eq!(slow.status, None);
    assert_eq!(
        slow.error.as_deref(),
        Some("an Offline rule reset the connection")
    );
    assert_eq!(slow.applied.len(), 1, "{slow:?}");
    assert_eq!(slow.applied[0].rule_id, "net-down");
    assert_eq!(slow.connection, None);
    let open = events
        .iter()
        .find(|e| e.path == "(open connection)")
        .unwrap();
    assert_eq!(open.connection, Some(vulna_core::ConnectionState::Open));
}

#[tokio::test]
async fn an_offline_request_takes_its_http2_siblings_down_with_it() {
    let h =
        Harness::with_http_upstream(vec![rule("down", "/api/**", 100.0, Module::Offline)], 0).await;
    let client = Client::builder(TokioExecutor::new())
        .http2_only(true)
        .build_http::<Full<Bytes>>();
    let slow = client.request(
        Request::get(h.url("/slow?sibling"))
            .body(Full::default())
            .unwrap(),
    );
    let offline = async {
        upstream_has("/slow?sibling").await;
        client
            .request(Request::get(h.url("/api/x")).body(Full::default()).unwrap())
            .await
    };
    let (slow, offline) = tokio::join!(slow, offline);
    assert!(slow.is_err() && offline.is_err());
    let events = h
        .wait_for(|e| e.iter().filter(|e| e.status.is_none()).count() == 2)
        .await;
    let slow = events.iter().find(|e| e.path == "/slow?sibling").unwrap();
    assert_eq!(slow.applied.len(), 1, "{slow:?}");
    assert_eq!(slow.applied[0].rule_id, "down");
}

#[tokio::test]
async fn a_connection_that_waits_out_a_short_outage_is_served() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut offline = rule("net-down", "**", 100.0, Module::Offline);
    let h = Harness::with_http_upstream(vec![offline.clone()], 0).await;
    let mut stream = tokio::net::TcpStream::connect(h.addr).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    offline.enabled = false;
    h.engine.replace_rules(RuleSet::new(vec![offline]).unwrap());
    stream
        .write_all(b"GET /x HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).await.unwrap();
    assert!(
        reply.starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&reply)
    );
    assert!(h.events().iter().all(|e| e.connection.is_none()));
}

/// A real proxy and upstream, a scenario on the wall clock: 0-400 ms slow,
/// 400-800 ms 503s, then nothing until the pass ends at 1000 ms.
#[tokio::test]
async fn a_scenario_changes_traffic_at_its_block_times() {
    let h = Harness::with_http_upstream(vec![], 5).await;
    let scenario: vulna_core::ScenarioConfig = serde_json::from_value(serde_json::json!({
        "id": "steps",
        "length_ms": 1000,
        "block": [
            { "track": "network", "start_ms": 0, "duration_ms": 400, "module": "latency", "delay_ms": 150 },
            { "track": "api", "start_ms": 400, "duration_ms": 400, "module": "error", "status": 503 },
        ]
    }))
    .unwrap();
    let player = vulna_core::Player::new(Arc::clone(&h.engine), |_| {});
    tokio::spawn(Arc::clone(&player).run(std::future::pending()));
    let started = Instant::now();
    player.start(scenario, None, None).unwrap();

    let at = |ms: u64| tokio::time::sleep_until((started + Duration::from_millis(ms)).into());
    let (status, _, took) = h.get("/a").await;
    assert_eq!(status, StatusCode::OK);
    assert!(took >= Duration::from_millis(150), "{took:?}");

    at(500).await;
    let (status, _, took) = h.get("/b").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(took < Duration::from_millis(150), "{took:?}");

    at(850).await;
    let (status, _, took) = h.get("/c").await;
    assert_eq!(status, StatusCode::OK);
    assert!(took < Duration::from_millis(150), "{took:?}");

    let events = h.wait_for(|e| e.len() == 3).await;
    let sources: Vec<Option<(String, u32)>> = events
        .iter()
        .map(|e| {
            e.applied
                .first()
                .and_then(|a| a.scenario.as_ref())
                .map(|s| (s.scenario.clone(), s.block))
        })
        .collect();
    assert_eq!(
        sources,
        [Some(("steps".into(), 0)), Some(("steps".into(), 1)), None]
    );
    assert_eq!(events[1].applied[0].rule_id, "steps/2");

    at(1050).await;
    assert_eq!(player.playback().state, vulna_core::PlaybackState::Stopped);
}

/// An address that refuses connections while the socket lives: bound but never
/// listening, so no other test can take the port in the meantime.
fn refusing_addr() -> (TcpSocket, SocketAddr) {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = socket.local_addr().unwrap();
    (socket, addr)
}
