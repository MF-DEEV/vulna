use std::{
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};

use http::{Request, Response, StatusCode};
use http_body_util::BodyExt;
use tower::{ServiceExt, service_fn};

use super::pipeline;
use crate::{
    body::{self, BoxError, ProxyBody},
    capture::Exchange,
    engine::Engine,
    event::{BodyState, EventSink, RequestEvent, UpstreamOutcome},
    mutate::Mutation,
    rule::{Module, ModuleKind, Percent, RuleConfig, RuleSet},
};

fn rule(id: &str, module: Module) -> RuleConfig {
    RuleConfig {
        id: id.into(),
        enabled: true,
        method: None,
        path: "/api/**".into(),
        header: None,
        probability: Percent::ALWAYS,
        module,
    }
}

/// Upstream stub that answers 200 after 5 ms and reports its outcome like the
/// real transport does.
async fn upstream(_: Request<ProxyBody>) -> Result<Response<ProxyBody>, Infallible> {
    tokio::time::sleep(Duration::from_millis(5)).await;
    let mut res = Response::new(body::full(r#"{"ok":true}"#));
    res.headers_mut().insert(
        "access-control-allow-origin",
        http::HeaderValue::from_static("http://localhost:5173"),
    );
    res.headers_mut()
        .insert("x-upstream-only", http::HeaderValue::from_static("1"));
    res.extensions_mut().insert(UpstreamOutcome {
        upstream: Some("api".into()),
        status: Some(200),
        elapsed: Duration::from_millis(5),
        error: None,
    });
    Ok(res)
}

fn setup(rules: Vec<RuleConfig>) -> (Arc<Engine>, Arc<Mutex<Vec<RequestEvent>>>) {
    let engine = Arc::new(Engine::new(RuleSet::new(rules).unwrap(), Some(9)));
    engine.set_armed(true);
    (engine, Arc::new(Mutex::new(Vec::new())))
}

async fn call(
    engine: &Arc<Engine>,
    events: &Arc<Mutex<Vec<RequestEvent>>>,
    path: &str,
) -> (StatusCode, String) {
    let events = Arc::clone(events);
    let svc = pipeline(
        Arc::clone(engine),
        Arc::new(move |e| events.lock().unwrap().push(e)),
    )
    .service(service_fn(upstream));
    let res = svc
        .oneshot(Request::get(path).body(body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test(start_paused = true)]
async fn untouched_requests_pass_through() {
    let (engine, events) = setup(vec![rule(
        "e",
        Module::Error {
            status: 500,
            body: None,
        },
    )]);
    let (status, body) = call(&engine, &events, "/health").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, r#"{"ok":true}"#);

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert!(!events[0].is_disturbed());
    assert_eq!(events[0].upstream_status, Some(200));
    assert_eq!(events[0].upstream.as_deref(), Some("api"));
}

#[tokio::test(start_paused = true)]
async fn latency_holds_the_response() {
    let (engine, events) = setup(vec![rule(
        "slow",
        Module::Latency {
            delay_ms: 1500,
            jitter_ms: 0,
        },
    )]);
    let before = tokio::time::Instant::now();
    let (status, _) = call(&engine, &events, "/api/feed?x=1").await;
    let took = before.elapsed();
    assert_eq!(status, StatusCode::OK);
    assert!(took >= Duration::from_millis(1505), "took {took:?}");

    let events = events.lock().unwrap();
    let e = &events[0];
    assert_eq!(e.path, "/api/feed?x=1");
    assert_eq!(e.injected_ms, 1500.0);
    assert!(e.total_ms >= 1505.0);
    assert_eq!(e.applied[0].module, ModuleKind::Latency);
    assert_eq!(e.applied[0].tag, "+1500ms");
    assert_eq!(e.applied[0].path, "/api/**");
    assert_eq!(e.applied[0].method, None);
    assert_eq!(e.applied[0].probability, 100.0);
}

#[tokio::test(start_paused = true)]
async fn error_replaces_status_and_keeps_the_original() {
    let (engine, events) = setup(vec![rule(
        "boom",
        Module::Error {
            status: 503,
            body: Some("down for maintenance".into()),
        },
    )]);
    let (status, body) = call(&engine, &events, "/api/orders").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, "down for maintenance");

    let events = events.lock().unwrap();
    assert_eq!(events[0].status, Some(503));
    assert_eq!(events[0].upstream_status, Some(200));
    assert_eq!(events[0].applied[0].rule_id, "boom");
}

#[tokio::test(start_paused = true)]
async fn latency_and_error_combine() {
    let (engine, events) = setup(vec![
        rule(
            "slow",
            Module::Latency {
                delay_ms: 300,
                jitter_ms: 0,
            },
        ),
        rule(
            "boom",
            Module::Error {
                status: 429,
                body: None,
            },
        ),
    ]);
    let before = tokio::time::Instant::now();
    let (status, body) = call(&engine, &events, "/api/x").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body.contains("Too Many Requests"));
    assert!(before.elapsed() >= Duration::from_millis(305));
    assert_eq!(events.lock().unwrap()[0].applied.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn event_ids_increase() {
    let (engine, events) = setup(vec![]);
    let events2 = Arc::clone(&events);
    let svc = pipeline(engine, Arc::new(move |e| events2.lock().unwrap().push(e)))
        .service(service_fn(upstream));
    for _ in 0..3 {
        svc.clone()
            .oneshot(Request::get("/").body(body::empty()).unwrap())
            .await
            .unwrap();
    }
    let ids: Vec<u64> = events.lock().unwrap().iter().map(|e| e.id).collect();
    assert_eq!(ids, [1, 2, 3]);
}

#[tokio::test(start_paused = true)]
async fn injected_errors_keep_cors_headers_only() {
    let (engine, events) = setup(vec![rule(
        "boom",
        Module::Error {
            status: 500,
            body: None,
        },
    )]);
    let svc = pipeline(engine, Arc::new(move |e| events.lock().unwrap().push(e)))
        .service(service_fn(upstream));
    let res = svc
        .oneshot(Request::get("/api/x").body(body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        res.headers()["access-control-allow-origin"],
        "http://localhost:5173"
    );
    assert!(!res.headers().contains_key("x-upstream-only"));
    assert_eq!(res.headers()["content-type"], "application/json");
}

#[tokio::test(start_paused = true)]
async fn dropped_requests_are_still_recorded() {
    let (engine, events) = setup(vec![rule(
        "slow",
        Module::Latency {
            delay_ms: 10_000,
            jitter_ms: 0,
        },
    )]);
    let sink_events = Arc::clone(&events);
    let svc = pipeline(
        engine,
        Arc::new(move |e| sink_events.lock().unwrap().push(e)),
    )
    .service(service_fn(upstream));
    let call = svc.oneshot(Request::get("/api/feed").body(body::empty()).unwrap());
    // The client gives up after one second, long before the 10 s delay ends.
    assert!(
        tokio::time::timeout(Duration::from_secs(1), call)
            .await
            .is_err()
    );

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 1);
    let e = &events[0];
    assert_eq!(e.status, None);
    assert_eq!(e.applied[0].rule_id, "slow");
    assert!(e.error.as_deref().unwrap().contains("client closed"));
    assert!((1000.0..1100.0).contains(&e.total_ms), "{}", e.total_ms);
    assert!(e.injected_ms <= e.total_ms);
}

#[derive(Default)]
struct Recorder {
    recorded: Mutex<Vec<RequestEvent>>,
    finished: Mutex<Vec<RequestEvent>>,
    exchanges: Mutex<Vec<Arc<Exchange>>>,
}

impl EventSink for Recorder {
    fn record(&self, event: RequestEvent) {
        self.recorded.lock().unwrap().push(event);
    }

    fn record_captured(&self, event: RequestEvent, exchange: Arc<Exchange>) {
        self.exchanges.lock().unwrap().push(exchange);
        self.record(event);
    }

    fn finish(&self, event: RequestEvent) {
        self.finished.lock().unwrap().push(event);
    }
}

/// A body that yields `chunks` and then, if given, fails with `error`.
struct Chunks {
    chunks: std::collections::VecDeque<&'static str>,
    error: Option<&'static str>,
}

impl http_body::Body for Chunks {
    type Data = bytes::Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<bytes::Bytes>, BoxError>>> {
        std::task::Poll::Ready(match self.chunks.pop_front() {
            Some(chunk) => Some(Ok(http_body::Frame::data(bytes::Bytes::from_static(
                chunk.as_bytes(),
            )))),
            None => self.error.take().map(|e| Err(e.into())),
        })
    }
}

fn chunked(chunks: &[&'static str], error: Option<&'static str>) -> ProxyBody {
    Chunks {
        chunks: chunks.iter().copied().collect(),
        error,
    }
    .boxed_unsync()
}

/// Answers with `{"items":` ... `]}` in three chunks, or fails after the first
/// one on `/broken`. Echoes the request body's length in a header.
async fn streaming_upstream(req: Request<ProxyBody>) -> Result<Response<ProxyBody>, Infallible> {
    let broken = req.uri().path().ends_with("/broken");
    let sent = req.into_body().collect().await.unwrap().to_bytes().len();
    let body = if broken {
        chunked(&[r#"{"items":"#], Some("upstream went away"))
    } else {
        chunked(&[r#"{"items":"#, "[1,2,3]", "}"], None)
    };
    let mut res = Response::new(body);
    res.headers_mut()
        .insert("x-request-bytes", sent.to_string().parse().unwrap());
    res.extensions_mut().insert(UpstreamOutcome {
        upstream: Some("api".into()),
        status: Some(200),
        elapsed: Duration::from_millis(1),
        error: None,
    });
    Ok(res)
}

async fn run(
    engine: &Arc<Engine>,
    sink: &Arc<Recorder>,
    req: Request<ProxyBody>,
) -> Result<bytes::Bytes, BoxError> {
    let svc = pipeline(Arc::clone(engine), Arc::clone(sink) as Arc<dyn EventSink>)
        .service(service_fn(streaming_upstream));
    let res = svc.oneshot(req).await.unwrap();
    res.into_body()
        .collect()
        .await
        .map(http_body_util::Collected::to_bytes)
}

#[tokio::test(start_paused = true)]
async fn body_outcome_follows_the_stream() {
    let (engine, _) = setup(vec![]);
    let sink = Arc::new(Recorder::default());

    let bytes = run(
        &engine,
        &sink,
        Request::get("/api/ok").body(body::empty()).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(&bytes[..], br#"{"items":[1,2,3]}"#);
    let recorded = sink.recorded.lock().unwrap()[0].clone();
    assert_eq!(recorded.body.as_ref().unwrap().state, BodyState::Streaming);
    assert!(!recorded.captured);
    let finished = sink.finished.lock().unwrap()[0].clone();
    assert_eq!(finished.id, recorded.id);
    let body = finished.body.unwrap();
    assert_eq!(body.state, BodyState::Complete);
    assert_eq!(body.bytes, 17);
    assert_eq!(body.error, None);
}

#[tokio::test(start_paused = true)]
async fn a_body_cut_by_the_upstream_is_not_a_clean_response() {
    let (engine, _) = setup(vec![]);
    let sink = Arc::new(Recorder::default());
    let result = run(
        &engine,
        &sink,
        Request::get("/api/broken").body(body::empty()).unwrap(),
    )
    .await;
    assert!(result.is_err());
    let finished = sink.finished.lock().unwrap()[0].clone();
    assert_eq!(finished.status, Some(200));
    let body = finished.body.unwrap();
    assert_eq!(body.state, BodyState::Failed);
    assert_eq!(body.bytes, 9);
    assert_eq!(body.error.as_deref(), Some("upstream went away"));
}

#[tokio::test(start_paused = true)]
async fn a_client_that_stops_reading_abandons_the_body() {
    let (engine, _) = setup(vec![]);
    let sink = Arc::new(Recorder::default());
    let svc = pipeline(Arc::clone(&engine), Arc::clone(&sink) as Arc<dyn EventSink>)
        .service(service_fn(streaming_upstream));
    let res = svc
        .oneshot(Request::get("/api/ok").body(body::empty()).unwrap())
        .await
        .unwrap();
    let mut body = res.into_body();
    body.frame().await.unwrap().unwrap();
    drop(body);
    let body = sink.finished.lock().unwrap()[0].body.clone().unwrap();
    assert_eq!(body.state, BodyState::Abandoned);
    assert_eq!(body.bytes, 9);
}

#[tokio::test(start_paused = true)]
async fn captures_request_upstream_and_delivered_bodies() {
    let (engine, _) = setup(vec![]);
    engine.set_capture(true);
    engine.set_max_body_bytes(12);
    let sink = Arc::new(Recorder::default());
    let req = Request::post("/api/ok")
        .header("x-app", "1")
        .body(chunked(&["hello ", "world"], None))
        .unwrap();
    run(&engine, &sink, req).await.unwrap();

    assert!(sink.recorded.lock().unwrap()[0].captured);
    let exchange = Arc::clone(&sink.exchanges.lock().unwrap()[0]);
    let snap = exchange.snapshot();
    assert!(snap.request.headers.iter().any(|h| h.name == "x-app"));
    assert_eq!(snap.request.body.text.as_deref(), Some("hello world"));
    assert_eq!(snap.request.body.state, BodyState::Complete);
    let upstream = snap.upstream.unwrap();
    assert_eq!(upstream.status, Some(200));
    assert_eq!(upstream.body.text.as_deref(), Some(r#"{"items":[1,"#));
    assert!(upstream.body.partial);
    assert_eq!(upstream.body.size, 17);
    let delivered = snap.delivered.unwrap();
    assert!(
        delivered
            .headers
            .iter()
            .any(|h| h.name == "x-request-bytes" && h.value == "11")
    );
    assert_eq!(delivered.body.state, BodyState::Complete);
    assert_eq!(engine.capture_usage().bytes(), 11 + 12 + 12);

    sink.exchanges.lock().unwrap().clear();
    drop(exchange);
    assert_eq!(engine.capture_usage().bytes(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_injected_error_still_captures_what_the_upstream_sent() {
    let (engine, _) = setup(vec![rule(
        "boom",
        Module::Error {
            status: 503,
            body: None,
        },
    )]);
    engine.set_capture(true);
    let sink = Arc::new(Recorder::default());
    run(
        &engine,
        &sink,
        Request::get("/api/ok").body(body::empty()).unwrap(),
    )
    .await
    .unwrap();
    let exchange = Arc::clone(&sink.exchanges.lock().unwrap()[0]);
    // The upstream body is read in the background.
    tokio::task::yield_now().await;
    tokio::time::sleep(Duration::from_millis(1)).await;
    let snap = exchange.snapshot();
    let upstream = snap.upstream.unwrap();
    assert_eq!(upstream.status, Some(200));
    assert_eq!(upstream.body.text.as_deref(), Some(r#"{"items":[1,2,3]}"#));
    assert_eq!(upstream.body.state, BodyState::Complete);
    let delivered = snap.delivered.unwrap();
    assert_eq!(delivered.status, Some(503));
    assert!(delivered.body.text.unwrap().contains("Service Unavailable"));
}

#[tokio::test(start_paused = true)]
async fn capture_is_off_by_default_and_independent_of_arm() {
    let (engine, _) = setup(vec![]);
    engine.set_armed(false);
    let sink = Arc::new(Recorder::default());
    run(
        &engine,
        &sink,
        Request::get("/api/ok").body(body::empty()).unwrap(),
    )
    .await
    .unwrap();
    assert!(sink.exchanges.lock().unwrap().is_empty());

    engine.set_capture(true);
    run(
        &engine,
        &sink,
        Request::get("/api/ok").body(body::empty()).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(sink.exchanges.lock().unwrap().len(), 1);
    assert!(sink.recorded.lock().unwrap()[1].captured);
}

#[tokio::test(start_paused = true)]
async fn the_replaced_upstream_body_is_read_to_the_end_past_the_limit() {
    let (engine, _) = setup(vec![rule(
        "boom",
        Module::Error {
            status: 500,
            body: None,
        },
    )]);
    engine.set_capture(true);
    engine.set_max_body_bytes(4);
    let sink = Arc::new(Recorder::default());
    run(
        &engine,
        &sink,
        Request::get("/api/ok").body(body::empty()).unwrap(),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1)).await;
    let exchange = Arc::clone(&sink.exchanges.lock().unwrap()[0]);
    let upstream = exchange.snapshot().upstream.unwrap().body;
    assert_eq!(upstream.state, BodyState::Complete);
    assert_eq!(upstream.size, 17);
    assert_eq!(upstream.kept, 4);
}

#[tokio::test(start_paused = true)]
async fn a_head_response_dropped_unread_is_complete() {
    let (engine, _) = setup(vec![rule(
        "boom",
        Module::Error {
            status: 500,
            body: None,
        },
    )]);
    let sink = Arc::new(Recorder::default());
    let svc = pipeline(Arc::clone(&engine), Arc::clone(&sink) as Arc<dyn EventSink>)
        .service(service_fn(streaming_upstream));
    for method in ["HEAD", "GET"] {
        let res = svc
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri("/api/ok")
                    .body(body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        // hyper drops a HEAD response body without reading it.
        drop(res);
    }
    let finished = sink.finished.lock().unwrap().clone();
    assert_eq!(
        finished[0].body.as_ref().unwrap().state,
        BodyState::Complete
    );
    assert_eq!(finished[0].body.as_ref().unwrap().error, None);
    assert_eq!(
        finished[1].body.as_ref().unwrap().state,
        BodyState::Abandoned
    );
}

fn mutate(mutations: &[Mutation], seed: Option<u64>) -> Module {
    Module::Mutate {
        mutations: mutations.to_vec(),
        rate: Percent::ALWAYS,
        seed,
    }
}

/// Answers with `body` and `content-type`, optionally gzipped, like a real
/// upstream: with a `content-length` and an `etag`.
fn typed(body: &'static [u8], content_type: &'static str, gzip: bool) -> Response<ProxyBody> {
    use std::io::Write as _;

    let bytes = if gzip {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(body).unwrap();
        gz.finish().unwrap()
    } else {
        body.to_vec()
    };
    let mut res = Response::builder()
        .header("content-type", content_type)
        .header("content-length", bytes.len())
        .header("etag", "\"v1\"");
    if gzip {
        res = res.header("content-encoding", "gzip");
    }
    let mut res = res.body(body::full(bytes)).unwrap();
    res.extensions_mut().insert(UpstreamOutcome {
        upstream: Some("api".into()),
        status: Some(200),
        elapsed: Duration::from_millis(1),
        error: None,
    });
    res
}

async fn json_upstream(req: Request<ProxyBody>) -> Result<Response<ProxyBody>, Infallible> {
    const DOC: &[u8] = br#"{"user":{"id":7,"name":"Ola"},"tags":["a","b"]}"#;
    Ok(match req.uri().path() {
        "/api/gz" => typed(DOC, "application/json; charset=utf-8", true),
        "/api/html" => typed(b"<p>hi</p>", "text/html", false),
        "/api/problem" => typed(br#"{"title":"x"}"#, "application/problem+json", false),
        "/api/bad" => typed(b"{not json", "application/json", false),
        _ => typed(DOC, "application/json", false),
    })
}

async fn mutated(
    rules: Vec<RuleConfig>,
    method: &str,
    path: &str,
) -> (Response<bytes::Bytes>, RequestEvent) {
    let (engine, _) = setup(rules);
    let sink = Arc::new(Recorder::default());
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>)
        .service(service_fn(json_upstream));
    let res = svc
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .body(body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (parts, body) = res.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let event = sink.recorded.lock().unwrap()[0].clone();
    (Response::from_parts(parts, bytes), event)
}

#[tokio::test(start_paused = true)]
async fn mutate_corrupts_json_and_fixes_the_headers() {
    let (res, event) = mutated(
        vec![rule("m", mutate(&[Mutation::Null], Some(1)))],
        "GET",
        "/api/user",
    )
    .await;
    let value: serde_json::Value = serde_json::from_slice(res.body()).unwrap();
    assert!(value.to_string().contains("null"), "{value}");
    assert_eq!(
        res.headers()["content-length"],
        res.body().len().to_string().as_str()
    );
    assert!(!res.headers().contains_key("etag"));
    let report = event.mutation.unwrap();
    assert!(report.total >= 1);
    assert_eq!(report.skipped, None);
    assert_eq!(event.applied[0].tag, format!("mutated {}", report.total));
}

#[tokio::test(start_paused = true)]
async fn mutate_decodes_compressed_json_and_sends_it_plain() {
    let (res, event) = mutated(
        vec![rule("m", mutate(&[Mutation::EmptyArray], None))],
        "GET",
        "/api/gz",
    )
    .await;
    assert!(!res.headers().contains_key("content-encoding"));
    assert_eq!(
        std::str::from_utf8(res.body()).unwrap(),
        r#"{"user":{"id":7,"name":"Ola"},"tags":[]}"#
    );
    assert_eq!(event.mutation.unwrap().changes[0].pointer, "/tags");
}

#[tokio::test(start_paused = true)]
async fn mutate_leaves_other_bodies_alone_and_says_why() {
    let rules = || vec![rule("m", mutate(&Mutation::ALL, None))];
    for (method, path, reason) in [
        ("GET", "/api/html", "not JSON (`text/html`)"),
        ("GET", "/api/bad", "not valid JSON"),
        ("HEAD", "/api/user", "no body"),
    ] {
        let (res, event) = mutated(rules(), method, path).await;
        let report = event.mutation.unwrap();
        assert!(report.skipped.unwrap().contains(reason), "{path}");
        assert!(
            event.applied.is_empty(),
            "{path}: a skipped mutation is not a disturbance"
        );
        assert!(res.headers().contains_key("etag"), "{path}");
        if path == "/api/html" {
            assert_eq!(&res.body()[..], b"<p>hi</p>");
        }
    }
    let (res, event) = mutated(rules(), "GET", "/api/problem").await;
    assert!(event.mutation.unwrap().skipped.is_none());
    assert!(serde_json::from_slice::<serde_json::Value>(res.body()).is_ok());
}

#[tokio::test(start_paused = true)]
async fn an_injected_error_wins_over_mutate() {
    let (res, event) = mutated(
        vec![
            rule("m", mutate(&Mutation::ALL, None)),
            rule(
                "boom",
                Module::Error {
                    status: 503,
                    body: None,
                },
            ),
        ],
        "GET",
        "/api/user",
    )
    .await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        event
            .mutation
            .unwrap()
            .skipped
            .unwrap()
            .contains("Error rule")
    );
    assert_eq!(event.applied.len(), 1);
    assert_eq!(event.applied[0].module, ModuleKind::Error);
}

#[tokio::test(start_paused = true)]
async fn a_seeded_mutate_rule_changes_every_response_the_same_way() {
    let rules = || vec![rule("m", mutate(&Mutation::ALL, Some(99)))];
    let (a, _) = mutated(rules(), "GET", "/api/user").await;
    let (b, _) = mutated(rules(), "GET", "/api/user").await;
    assert_eq!(a.body(), b.body());
}

#[tokio::test(start_paused = true)]
async fn a_body_too_large_to_mutate_still_streams_through() {
    let (engine, _) = setup(vec![rule("m", mutate(&Mutation::ALL, None))]);
    let sink = Arc::new(Recorder::default());
    let big = vec![b' '; crate::mutate::MAX_MUTATE_BYTES + 10];
    let upstream = service_fn(move |_: Request<ProxyBody>| {
        let big = big.clone();
        async move {
            // No content-length, so the size shows only while reading.
            let half = big.len() / 2;
            let mut res = Response::new(chunked_owned(vec![
                big[..half].to_vec(),
                big[half..].to_vec(),
            ]));
            res.headers_mut().insert(
                "content-type",
                http::HeaderValue::from_static("application/json"),
            );
            Ok::<_, Infallible>(res)
        }
    });
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(upstream);
    let res = svc
        .oneshot(Request::get("/api/big").body(body::empty()).unwrap())
        .await
        .unwrap();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.len(), crate::mutate::MAX_MUTATE_BYTES + 10);
    let event = sink.recorded.lock().unwrap()[0].clone();
    assert!(
        event
            .mutation
            .unwrap()
            .skipped
            .unwrap()
            .contains("larger than")
    );
}

fn chunked_owned(chunks: Vec<Vec<u8>>) -> ProxyBody {
    struct Owned(std::collections::VecDeque<Vec<u8>>);

    impl http_body::Body for Owned {
        type Data = bytes::Bytes;
        type Error = BoxError;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<http_body::Frame<bytes::Bytes>, BoxError>>> {
            std::task::Poll::Ready(
                self.0
                    .pop_front()
                    .map(|c| Ok(http_body::Frame::data(bytes::Bytes::from(c)))),
            )
        }
    }

    Owned(chunks.into()).boxed_unsync()
}

#[tokio::test(start_paused = true)]
async fn a_mutated_response_is_not_cached() {
    let (engine, _) = setup(vec![rule("m", mutate(&[Mutation::Null], Some(1)))]);
    let sink = Arc::new(Recorder::default());
    let upstream = service_fn(|_: Request<ProxyBody>| async {
        let mut res = typed(br#"{"a":1}"#, "application/json", false);
        let h = res.headers_mut();
        h.insert("cache-control", "public, max-age=3600".parse().unwrap());
        h.insert(
            "last-modified",
            "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap(),
        );
        h.insert("expires", "Thu, 22 Oct 2026 07:28:00 GMT".parse().unwrap());
        Ok::<_, Infallible>(res)
    });
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(upstream);
    let res = svc
        .oneshot(Request::get("/api/x").body(body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.headers()["cache-control"], "no-store");
    for gone in ["last-modified", "expires", "etag"] {
        assert!(!res.headers().contains_key(gone), "{gone}");
    }
}

#[tokio::test(start_paused = true)]
async fn partial_content_is_left_alone() {
    let (engine, _) = setup(vec![rule("m", mutate(&Mutation::ALL, None))]);
    let sink = Arc::new(Recorder::default());
    let upstream = service_fn(|_: Request<ProxyBody>| async {
        let mut res = typed(br#"{"a":1}"#, "application/json", false);
        *res.status_mut() = StatusCode::PARTIAL_CONTENT;
        Ok::<_, Infallible>(res)
    });
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(upstream);
    let res = svc
        .oneshot(Request::get("/api/x").body(body::empty()).unwrap())
        .await
        .unwrap();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], br#"{"a":1}"#);
    let event = sink.recorded.lock().unwrap()[0].clone();
    assert!(event.mutation.unwrap().skipped.unwrap().contains("206"));
    assert_eq!(event.applied, []);
}

#[tokio::test(start_paused = true)]
async fn an_open_json_stream_is_passed_on_after_the_wait() {
    struct Pending(bool);

    impl http_body::Body for Pending {
        type Data = bytes::Bytes;
        type Error = BoxError;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<http_body::Frame<bytes::Bytes>, BoxError>>> {
            if self.0 {
                std::task::Poll::Pending
            } else {
                self.0 = true;
                std::task::Poll::Ready(Some(Ok(http_body::Frame::data(bytes::Bytes::from_static(
                    b"{\"event\":1}\n",
                )))))
            }
        }
    }

    let (engine, _) = setup(vec![rule("m", mutate(&Mutation::ALL, None))]);
    let sink = Arc::new(Recorder::default());
    let upstream = service_fn(|_: Request<ProxyBody>| async {
        let mut res = Response::new(Pending(false).boxed_unsync());
        res.headers_mut()
            .insert("content-type", "application/json".parse().unwrap());
        Ok::<_, Infallible>(res)
    });
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(upstream);
    let started = tokio::time::Instant::now();
    let res = svc
        .oneshot(Request::get("/api/watch").body(body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(started.elapsed(), crate::layer::MUTATE_WAIT);
    let mut body = res.into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(&first[..], b"{\"event\":1}\n");
    let event = sink.recorded.lock().unwrap()[0].clone();
    assert!(
        event
            .mutation
            .unwrap()
            .skipped
            .unwrap()
            .contains("still streaming")
    );
}

#[tokio::test(start_paused = true)]
async fn latency_and_mutate_combine() {
    let (res, event) = mutated(
        vec![
            rule(
                "slow",
                Module::Latency {
                    delay_ms: 200,
                    jitter_ms: 0,
                },
            ),
            rule("m", mutate(&[Mutation::EmptyArray], None)),
        ],
        "GET",
        "/api/user",
    )
    .await;
    assert!(
        std::str::from_utf8(res.body())
            .unwrap()
            .contains(r#""tags":[]"#)
    );
    let tags: Vec<&str> = event.applied.iter().map(|a| a.tag.as_str()).collect();
    assert_eq!(tags, ["+200ms", "mutated 1"]);
}

#[tokio::test(start_paused = true)]
async fn the_global_seed_reproduces_unseeded_mutations() {
    // `setup` seeds every engine with 9, so two runs see the same choices.
    let rules = || vec![rule("m", mutate(&Mutation::ALL, None))];
    let (a, _) = mutated(rules(), "GET", "/api/user").await;
    let (b, _) = mutated(rules(), "GET", "/api/user").await;
    assert_eq!(a.body(), b.body());
}

fn drop_rule(mode: crate::rule::DropMode, after_bytes: Option<u64>) -> RuleConfig {
    rule("drop", Module::Drop { mode, after_bytes })
}

/// Sends `body` with the given status, with or without a content-length.
fn sized(status: u16, body: &'static str, with_length: bool) -> Response<ProxyBody> {
    let mut res = Response::new(if with_length {
        body::full(body)
    } else {
        chunked_owned(body.as_bytes().chunks(4).map(<[u8]>::to_vec).collect())
    });
    *res.status_mut() = StatusCode::from_u16(status).unwrap();
    if with_length {
        res.headers_mut()
            .insert("content-length", body.len().to_string().parse().unwrap());
    }
    res.extensions_mut().insert(UpstreamOutcome {
        upstream: Some("api".into()),
        status: Some(status),
        elapsed: Duration::from_millis(1),
        error: None,
    });
    res
}

async fn send(
    rules: Vec<RuleConfig>,
    method: &str,
    upstream: impl Fn() -> Response<ProxyBody> + Clone + Send + 'static,
) -> (Response<ProxyBody>, Arc<Recorder>) {
    let (engine, _) = setup(rules);
    let sink = Arc::new(Recorder::default());
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(service_fn(
        move |_: Request<ProxyBody>| {
            let upstream = upstream.clone();
            async move { Ok::<_, Infallible>(upstream()) }
        },
    ));
    let res = svc
        .oneshot(
            Request::builder()
                .method(method)
                .uri("/api/x")
                .body(body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    (res, sink)
}

/// Reads a body to its end or its error: the bytes, and the error if any.
async fn drain(mut body: ProxyBody) -> (Vec<u8>, Option<String>) {
    let mut out = Vec::new();
    while let Some(frame) = body.frame().await {
        match frame {
            Ok(frame) => out.extend_from_slice(&frame.into_data().unwrap_or_default()),
            Err(e) => return (out, Some(e.to_string())),
        }
    }
    (out, None)
}

#[tokio::test(start_paused = true)]
async fn drop_before_headers_and_hang_hand_the_connection_to_the_server() {
    use crate::{connection::ConnectionFate, rule::DropMode};

    for (mode, fate, text) in [
        (
            DropMode::BeforeHeaders,
            ConnectionFate::Close,
            "closed the connection",
        ),
        (
            DropMode::Hang,
            ConnectionFate::Hang,
            "holding the connection",
        ),
    ] {
        let (res, sink) = send(vec![drop_rule(mode, None)], "GET", || {
            sized(200, r#"{"ok":true}"#, true)
        })
        .await;
        assert_eq!(res.extensions().get::<ConnectionFate>(), Some(&fate));
        let event = sink.recorded.lock().unwrap()[0].clone();
        assert_eq!(event.status, None);
        assert_eq!(
            event.upstream_status,
            Some(200),
            "the upstream was still called"
        );
        assert!(event.error.unwrap().contains(text));
        assert_eq!(event.body, None);
        assert_eq!(event.applied[0].module, ModuleKind::Drop);
    }
}

#[tokio::test(start_paused = true)]
async fn drop_mid_body_cuts_halfway_or_after_the_given_bytes() {
    use crate::rule::DropMode;

    let body = "0123456789abcdef";
    let (res, _) = send(vec![drop_rule(DropMode::MidBody, None)], "GET", move || {
        sized(200, body, true)
    })
    .await;
    assert_eq!(res.headers()["content-length"], "16");
    let (bytes, error) = drain(res.into_body()).await;
    assert_eq!(bytes, b"01234567");
    assert_eq!(
        error.as_deref(),
        Some("Vulna cut the connection after sending 8 bytes")
    );

    let (res, sink) = send(
        vec![drop_rule(DropMode::MidBody, Some(3))],
        "GET",
        move || sized(200, body, true),
    )
    .await;
    let (bytes, _) = drain(res.into_body()).await;
    assert_eq!(bytes, b"012");
    let finished = sink.finished.lock().unwrap()[0].body.clone().unwrap();
    assert_eq!(finished.state, BodyState::Failed);
    assert_eq!(finished.bytes, 3);

    // `after_bytes` past the end still holds back the last byte.
    let (res, _) = send(
        vec![drop_rule(DropMode::MidBody, Some(100))],
        "GET",
        move || sized(200, body, true),
    )
    .await;
    assert_eq!(drain(res.into_body()).await.0.len(), 15);

    // Without a length, everything but the end goes out.
    let (res, sink) = send(vec![drop_rule(DropMode::MidBody, None)], "GET", move || {
        sized(200, body, false)
    })
    .await;
    assert_eq!(
        sink.recorded.lock().unwrap()[0].applied[0].tag,
        "cut before the end"
    );
    let (bytes, error) = drain(res.into_body()).await;
    assert_eq!(bytes, body.as_bytes());
    assert!(error.is_some());

    // An empty body loses its length so the cut can show.
    let (res, _) = send(vec![drop_rule(DropMode::MidBody, None)], "GET", || {
        sized(200, "", true)
    })
    .await;
    assert!(!res.headers().contains_key("content-length"));
    assert!(drain(res.into_body()).await.1.is_some());
}

#[tokio::test(start_paused = true)]
async fn drop_mid_body_without_a_body_closes_the_connection() {
    use crate::{connection::ConnectionFate, rule::DropMode};

    for (method, status) in [("HEAD", 200), ("GET", 204), ("GET", 304)] {
        let (res, _) = send(
            vec![drop_rule(DropMode::MidBody, None)],
            method,
            move || sized(status, "", false),
        )
        .await;
        assert_eq!(
            res.extensions().get::<ConnectionFate>(),
            Some(&ConnectionFate::Close),
            "{method} {status}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn timeout_answers_at_the_limit_whether_or_not_the_upstream_did() {
    let timeout = |after_ms| {
        rule(
            "slow-gw",
            Module::Timeout {
                after_ms,
                status: 504,
            },
        )
    };

    // The upstream answers after 5 ms; Vulna still waits for the full second.
    let (engine, events) = setup(vec![timeout(1000)]);
    let started = tokio::time::Instant::now();
    let (status, body) = call(&engine, &events, "/api/x").await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(body, r#"{"error":"Gateway Timeout","status":504}"#);
    assert_eq!(started.elapsed(), Duration::from_secs(1));
    let e = events.lock().unwrap()[0].clone();
    assert_eq!(e.upstream_status, Some(200));
    assert_eq!(e.injected_ms, 995.0);
    assert_eq!(e.applied[0].tag, "timeout 1000ms");

    // The upstream is slower than the limit: it is abandoned.
    let (engine, _) = setup(vec![timeout(50)]);
    let sink = Arc::new(Recorder::default());
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(service_fn(
        |_: Request<ProxyBody>| async {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            Ok::<_, Infallible>(sized(200, "late", true))
        },
    ));
    let started = tokio::time::Instant::now();
    let res = svc
        .oneshot(
            Request::get("/api/x")
                .header("origin", "http://localhost:5173")
                .body(body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(started.elapsed(), Duration::from_millis(50));
    assert_eq!(res.status(), StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(
        res.headers()["access-control-allow-origin"],
        "http://localhost:5173"
    );
    let e = sink.recorded.lock().unwrap()[0].clone();
    assert_eq!(e.upstream_status, None);
    assert_eq!(e.injected_ms, 50.0);
    assert!(e.error.unwrap().contains("had not answered after 50 ms"));
}

#[tokio::test(start_paused = true)]
async fn timeout_wins_over_error_and_latency_adds_to_it() {
    let (engine, events) = setup(vec![
        rule(
            "gw",
            Module::Timeout {
                after_ms: 100,
                status: 408,
            },
        ),
        rule(
            "boom",
            Module::Error {
                status: 500,
                body: None,
            },
        ),
        rule(
            "slow",
            Module::Latency {
                delay_ms: 200,
                jitter_ms: 0,
            },
        ),
    ]);
    let started = tokio::time::Instant::now();
    let (status, _) = call(&engine, &events, "/api/x").await;
    assert_eq!(status, StatusCode::REQUEST_TIMEOUT);
    assert_eq!(started.elapsed(), Duration::from_millis(300));
    assert_eq!(events.lock().unwrap()[0].injected_ms, 295.0);
}

#[tokio::test(start_paused = true)]
async fn a_cut_on_http_1_0_without_a_length_closes_before_the_headers() {
    use crate::{connection::ConnectionFate, rule::DropMode};

    let (engine, _) = setup(vec![drop_rule(DropMode::MidBody, None)]);
    let sink = Arc::new(Recorder::default());
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(service_fn(
        |_: Request<ProxyBody>| async { Ok::<_, Infallible>(sized(200, "abcdefgh", false)) },
    ));
    let res = svc
        .oneshot(
            Request::get("/api/x")
                .version(http::Version::HTTP_10)
                .body(body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.extensions().get::<ConnectionFate>(),
        Some(&ConnectionFate::Close)
    );
    assert_eq!(sink.recorded.lock().unwrap()[0].applied[0].tag, "dropped");
}

#[tokio::test(start_paused = true)]
async fn tags_only_list_what_reached_the_app() {
    use crate::rule::DropMode;

    let error = || {
        rule(
            "boom",
            Module::Error {
                status: 500,
                body: None,
            },
        )
    };
    let timeout = || {
        rule(
            "gw",
            Module::Timeout {
                after_ms: 100,
                status: 408,
            },
        )
    };
    let tags = |sink: &Arc<Recorder>| -> Vec<String> {
        sink.recorded.lock().unwrap()[0]
            .applied
            .iter()
            .map(|a| a.tag.clone())
            .collect()
    };

    // A timeout answers instead of the error, and the mutation never shows.
    let (res, sink) = send(
        vec![
            timeout(),
            error(),
            rule("m", mutate(&[Mutation::Null], None)),
        ],
        "GET",
        || sized(200, r#"{"a":1}"#, true),
    )
    .await;
    assert_eq!(res.status(), StatusCode::REQUEST_TIMEOUT);
    assert_eq!(tags(&sink), ["timeout 100ms"]);
    let report = sink.recorded.lock().unwrap()[0].mutation.clone().unwrap();
    assert!(report.skipped.unwrap().contains("Timeout"));

    // A dropped connection hides everything but the drop (and a delay).
    let (_, sink) = send(
        vec![
            drop_rule(DropMode::BeforeHeaders, None),
            error(),
            timeout(),
            rule(
                "slow",
                Module::Latency {
                    delay_ms: 10,
                    jitter_ms: 0,
                },
            ),
        ],
        "GET",
        || sized(200, "x", true),
    )
    .await;
    assert_eq!(tags(&sink), ["dropped", "timeout 100ms", "+10ms"]);

    // Without a length, a cut point past the end can only be an upper bound.
    let (_, sink) = send(vec![drop_rule(DropMode::MidBody, Some(500))], "GET", || {
        sized(200, "0123456789", false)
    })
    .await;
    assert_eq!(tags(&sink), ["cut by 500 B"]);

    // A mid-body drop on a response without a body says it dropped it.
    let (_, sink) = send(vec![drop_rule(DropMode::MidBody, None)], "GET", || {
        sized(204, "", false)
    })
    .await;
    assert_eq!(tags(&sink), ["dropped"]);
}

#[tokio::test(start_paused = true)]
async fn offline_resets_without_calling_the_upstream() {
    use crate::connection::ConnectionFate;

    let called = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (engine, _) = setup(vec![
        rule("off", Module::Offline),
        rule(
            "slow",
            Module::Latency {
                delay_ms: 500,
                jitter_ms: 0,
            },
        ),
    ]);
    let sink = Arc::new(Recorder::default());
    let seen = Arc::clone(&called);
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(service_fn(
        move |_: Request<ProxyBody>| {
            seen.store(true, std::sync::atomic::Ordering::Relaxed);
            async { Ok::<_, Infallible>(sized(200, "x", true)) }
        },
    ));
    let started = tokio::time::Instant::now();
    let res = svc
        .oneshot(Request::get("/api/x").body(body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(started.elapsed(), Duration::ZERO, "no delay before a reset");
    assert_eq!(
        res.extensions().get::<ConnectionFate>(),
        Some(&ConnectionFate::Reset)
    );
    assert!(!called.load(std::sync::atomic::Ordering::Relaxed));
    let e = sink.recorded.lock().unwrap()[0].clone();
    assert_eq!(e.status, None);
    assert_eq!(e.upstream, None);
    assert_eq!(e.injected_ms, 0.0);
    let tags: Vec<&str> = e.applied.iter().map(|a| a.tag.as_str()).collect();
    assert_eq!(tags, ["offline"]);
}

#[tokio::test(start_paused = true)]
async fn bandwidth_paces_both_ways_and_adds_the_round_trip() {
    use crate::rule::NetworkProfile;

    let (engine, _) = setup(vec![rule(
        "slow-net",
        Module::Bandwidth {
            profile: NetworkProfile::Custom,
            down_kbps: Some(800),
            up_kbps: Some(400),
            latency_ms: Some(100),
        },
    )]);
    let sink = Arc::new(Recorder::default());
    // The upstream reads the whole upload before it answers.
    let svc = pipeline(engine, Arc::clone(&sink) as Arc<dyn EventSink>).service(service_fn(
        |req: Request<ProxyBody>| async move {
            let up = req.into_body().collect().await.unwrap().to_bytes().len();
            assert_eq!(up, 50_000);
            Ok::<_, Infallible>(sized(200, "", true).map(|_| body::full(vec![b'x'; 200_000])))
        },
    ));
    let started = tokio::time::Instant::now();
    let res = svc
        .oneshot(
            Request::post("/api/x")
                .body(body::full(vec![b'u'; 50_000]))
                .unwrap(),
        )
        .await
        .unwrap();
    // 50 000 bytes up at 50 000 bytes a second, then the 100 ms round trip.
    assert_eq!(started.elapsed(), Duration::from_millis(1100));
    let started = tokio::time::Instant::now();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.len(), 200_000);
    // 200 000 bytes down at 100 000 bytes a second.
    assert_eq!(started.elapsed(), Duration::from_secs(2));

    let e = sink.recorded.lock().unwrap()[0].clone();
    assert_eq!(e.applied[0].tag, "throttled 800 kbps");
    assert_eq!(e.injected_ms, 100.0);
}
