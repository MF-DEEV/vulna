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
