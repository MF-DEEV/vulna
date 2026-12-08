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
    body::{self, ProxyBody},
    engine::Engine,
    event::{RequestEvent, UpstreamOutcome},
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
async fn upstream(_: Request<()>) -> Result<Response<ProxyBody>, Infallible> {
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
        .oneshot(Request::get(path).body(()).unwrap())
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
            .oneshot(Request::get("/").body(()).unwrap())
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
        .oneshot(Request::get("/api/x").body(()).unwrap())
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
    let call = svc.oneshot(Request::get("/api/feed").body(()).unwrap());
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
