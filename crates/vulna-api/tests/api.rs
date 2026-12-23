use std::{path::PathBuf, sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use vulna_api::{AppState, EventLog, FrontendInfo, ProxyInfo, ServerMessage, UpstreamInfo, router};
use vulna_core::{
    BodyState, Config, Engine, EventSink, ProxyBody, RequestEvent, RuleSet, UpstreamOutcome, body,
    pipeline,
};
use vulna_device::{Device, DeviceOptions};

struct Api {
    state: AppState,
    engine: Arc<Engine>,
    app: Router,
    config: Option<PathBuf>,
    shutdown: CancellationToken,
    _dir: TempDir,
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(name: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("vulna-api-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

impl Api {
    fn new(name: &str) -> Self {
        let dir = temp_dir(name);
        let config = dir.0.join("vulna.toml");
        std::fs::write(
            &config,
            "# my rules\n[[upstream]]\nname = \"api\"\nurl = \"http://localhost:3000\"\n",
        )
        .unwrap();
        Self::with_path(dir, Some(config))
    }

    fn with_path(dir: TempDir, config: Option<PathBuf>) -> Self {
        let engine = Arc::new(Engine::new(RuleSet::default(), Some(1)));
        let shutdown = CancellationToken::new();
        let state = AppState::new(
            Arc::clone(&engine),
            ProxyInfo {
                proxy_url: "http://localhost:8080".into(),
                proxy_addr: "192.168.1.20:8080".parse().unwrap(),
                frontend_addr: Some("127.0.0.1:8070".parse().unwrap()),
                upstreams: vec![UpstreamInfo {
                    name: "api".into(),
                    url: "http://localhost:3000".into(),
                    prefix: "/".into(),
                }],
                frontend: Some(FrontendInfo {
                    upstream: "http://localhost:5173".into(),
                    url: "http://localhost:8070".into(),
                }),
                demo: false,
            },
            config.clone(),
            Vec::new(),
            100,
            Device::new(DeviceOptions::default()),
            shutdown.clone(),
        );
        Self {
            app: router(state.clone()),
            state,
            engine,
            config,
            shutdown,
            _dir: dir,
        }
    }

    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "localhost:8090");
        let body = match body {
            Some(json) => {
                req = req.header("content-type", "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        let res = self
            .app
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, json)
    }

    fn saved(&self) -> Config {
        Config::load(self.config.as_ref().unwrap()).unwrap()
    }
}

fn latency(id: &str, delay_ms: u64) -> Value {
    json!({ "id": id, "module": "latency", "path": "/api/**", "delay_ms": delay_ms, "jitter_ms": 0 })
}

fn event(id: u64) -> RequestEvent {
    RequestEvent {
        id,
        seq: 0,
        started_at_ms: 1,
        method: "GET".into(),
        version: "HTTP/1.1".into(),
        path: "/x".into(),
        connection: None,
        upstream: Some("api".into()),
        upstream_status: Some(200),
        status: Some(200),
        upstream_ms: 1.0,
        injected_ms: 0.0,
        total_ms: 1.0,
        applied: vec![],
        error: None,
        upgrade: false,
        body: None,
        captured: false,
        mutation: None,
    }
}

#[tokio::test]
async fn reports_status_and_toggles_arm() {
    let api = Api::new("status");
    let (status, body) = api.call("GET", "/api/status", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["armed"], false);
    assert_eq!(body["proxy_url"], "http://localhost:8080");
    assert_eq!(body["proxy_lan_urls"][0], "http://192.168.1.20:8080");
    assert_eq!(body["frontend_lan_urls"].as_array().unwrap().len(), 0);
    assert_eq!(body["upstreams"][0]["name"], "api");
    assert_eq!(body["frontend"]["upstream"], "http://localhost:5173");
    assert_eq!(body["frontend"]["url"], "http://localhost:8070");
    assert_eq!(body["demo"], false);
    assert!(
        body["config_path"]
            .as_str()
            .unwrap()
            .ends_with("vulna.toml")
    );

    let (status, body) = api
        .call("PUT", "/api/arm", Some(json!({ "armed": true })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["armed"], true);
    assert!(api.engine.is_armed());

    let (status, body) = api
        .call("PUT", "/api/arm", Some(json!({ "armed": "yes" })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn rule_crud_is_saved_and_applied() {
    let api = Api::new("crud");

    let (status, body) = api
        .call("POST", "/api/rules", Some(latency("slow", 500)))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["id"], "slow");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["probability"], 100.0);
    assert_eq!(api.engine.rules().len(), 1);
    let saved = api.saved();
    assert_eq!(saved.rules.len(), 1);
    assert_eq!(saved.upstreams.len(), 1, "other sections must survive");
    let text = std::fs::read_to_string(api.config.as_ref().unwrap()).unwrap();
    assert!(text.starts_with("# my rules"), "{text}");

    let (status, body) = api
        .call("POST", "/api/rules", Some(latency("slow", 1)))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "rule `slow` already exists");

    let error_rule = json!({ "id": "boom", "module": "error", "status": 503, "probability": 30, "method": "POST" });
    assert_eq!(
        api.call("POST", "/api/rules", Some(error_rule)).await.0,
        StatusCode::CREATED
    );

    let (status, body) = api.call("GET", "/api/rules", None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["slow", "boom"]);

    let (status, body) = api
        .call("PUT", "/api/rules/slow", Some(latency("slower", 900)))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["delay_ms"], 900);
    assert_eq!(
        api.call("GET", "/api/rules/slow", None).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, body) = api.call("GET", "/api/rules/slower", None).await;
    assert_eq!(body["delay_ms"], 900);
    assert_eq!(
        api.saved().rules[0].id,
        "slower",
        "rename keeps the position"
    );

    let (status, _) = api
        .call("PUT", "/api/rules/slower", Some(latency("boom", 1)))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    assert_eq!(
        api.call("DELETE", "/api/rules/slower", None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api.call("DELETE", "/api/rules/slower", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(api.engine.rules().len(), 1);
    assert_eq!(api.saved().rules.len(), 1);
}

#[tokio::test]
async fn whole_list_replace_reorders_rules() {
    let api = Api::new("reorder");
    for rule in [latency("a", 1), latency("b", 2)] {
        api.call("POST", "/api/rules", Some(rule)).await;
    }
    let (status, body) = api
        .call(
            "PUT",
            "/api/rules",
            Some(json!([latency("b", 2), latency("a", 1), latency("c", 3)])),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ids: Vec<String> = api.saved().rules.into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["b", "a", "c"]);
    assert_eq!(&**api.engine.rules().rules()[0].id(), "b");

    let (status, body) = api
        .call(
            "PUT",
            "/api/rules",
            Some(json!([latency("x", 1), latency("x", 2)])),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(api.engine.rules().len(), 3);
}

#[tokio::test]
async fn invalid_rules_change_nothing() {
    let api = Api::new("invalid");
    let cases = [
        json!({ "id": "a", "module": "error", "status": 500, "probability": 150 }),
        json!({ "id": "a", "module": "error", "status": 200 }),
        json!({ "id": "a", "module": "error", "status": 500, "probabilty": 5 }),
        json!({ "id": "a", "module": "latency", "delay_ms": 5, "status": 500 }),
        json!({ "id": "a", "module": "latency", "delay_ms": 5, "path": "api" }),
        json!({ "id": "a", "module": "teleport" }),
        json!({ "id": " a ", "module": "latency", "delay_ms": 5 }),
        json!({ "id": "..", "module": "latency", "delay_ms": 5 }),
        json!({ "id": "a", "module": "latency", "delay_ms": 18_446_744_073_709_551_615_u64 }),
        json!({ "id": "a", "module": "latency", "delay_ms": 3_600_001 }),
    ];
    for case in cases {
        let (status, body) = api.call("POST", "/api/rules", Some(case.clone())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{case} -> {body}");
        assert!(body["error"].is_string(), "{body}");
    }
    assert!(api.engine.rules().is_empty());
    assert_eq!(api.saved().rules, Vec::new());

    let (status, _) = api.call("POST", "/api/rules", None).await;
    assert!(status.is_client_error());
}

#[tokio::test]
async fn hand_edited_rules_are_not_overwritten() {
    let api = Api::new("handedit");
    api.call("POST", "/api/rules", Some(latency("a", 1))).await;
    let path = api.config.clone().unwrap();
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n[[rule]]\nid = \"handmade\"\nmodule = \"latency\"\ndelay_ms = 5\n");
    std::fs::write(&path, &text).unwrap();

    let (status, body) = api.call("POST", "/api/rules", Some(latency("b", 1))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("changed outside Vulna"),
        "{body}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert_eq!(api.engine.rules().len(), 1);
}

#[tokio::test]
async fn an_abandoned_request_still_lands_in_file_and_engine() {
    let api = Api::new("abandon");
    let request = Request::post("/api/rules")
        .header("host", "localhost:8090")
        .header("content-type", "application/json")
        .body(Body::from(latency("a", 1).to_string()))
        .unwrap();
    // Poll the handler once, then drop it, as hyper does when a client goes away.
    let _ = tokio::time::timeout(Duration::ZERO, api.app.clone().oneshot(request)).await;
    for _ in 0..100 {
        if api.engine.rules().len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(api.engine.rules().len(), 1);
    assert_eq!(api.saved().rules.len(), 1);
    assert_eq!(
        api.call("POST", "/api/rules", Some(latency("b", 1)))
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(api.saved().rules.len(), 2);
}

#[tokio::test]
async fn failed_save_leaves_the_running_rules_alone() {
    let dir = temp_dir("readonly");
    let unwritable = dir.0.join("missing-dir").join("vulna.toml");
    let api = Api::with_path(dir, Some(unwritable));
    let (status, body) = api
        .call("POST", "/api/rules", Some(latency("slow", 5)))
        .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .starts_with("failed to save rules")
    );
    assert!(api.engine.rules().is_empty());
}

#[tokio::test]
async fn in_memory_mode_skips_the_file() {
    let api = Api::with_path(temp_dir("memory"), None);
    let (status, body) = api.call("GET", "/api/status", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["config_path"].is_null());
    assert_eq!(
        api.call("POST", "/api/rules", Some(latency("slow", 5)))
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(api.engine.rules().len(), 1);
}

#[tokio::test]
async fn lists_recent_events() {
    let api = Api::new("events");
    let sink = api.state.event_sink();
    for id in 1..=5 {
        sink.record(event(id));
    }
    let (status, body) = api.call("GET", "/api/events?limit=2", None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<u64> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, [4, 5]);
    let (_, body) = api.call("GET", "/api/events?after=2", None).await;
    let ids: Vec<u64> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, [3, 4, 5]);
    let (status, _) = api.call("GET", "/api/events?limit=x", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn rejects_foreign_hosts_and_origins() {
    let api = Api::new("guard");
    let send = |host: &'static str, origin: Option<&'static str>| {
        let mut req = Request::get("/api/status").header("host", host);
        if let Some(origin) = origin {
            req = req.header("origin", origin);
        }
        api.app.clone().oneshot(req.body(Body::empty()).unwrap())
    };
    assert_eq!(
        send("rebind.evil.example:8090", None)
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send("localhost:8090", Some("https://evil.example"))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send("localhost:8090", Some("http://localhost:8090"))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        api.call("GET", "/api/nope", None).await.0,
        StatusCode::NOT_FOUND
    );
}

async fn next_message(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> ServerMessage {
    let message = tokio::time::timeout(Duration::from_secs(2), socket.next())
        .await
        .expect("message within 2s")
        .unwrap()
        .unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

#[tokio::test]
async fn websocket_streams_snapshot_events_and_changes() {
    let api = Api::new("ws");
    let sink = api.state.event_sink();
    sink.record(event(1));
    api.call("POST", "/api/rules", Some(latency("slow", 5)))
        .await;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = api.shutdown.clone();
    let server = tokio::spawn(vulna_api::serve(
        listener,
        api.app.clone(),
        shutdown.clone().cancelled_owned(),
    ));

    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/ws"))
        .await
        .unwrap();
    match next_message(&mut socket).await {
        ServerMessage::Hello {
            status,
            rules,
            events,
            ..
        } => {
            assert!(!status.armed);
            assert_eq!(rules.len(), 1);
            assert_eq!(events.len(), 1);
        }
        other => panic!("expected hello, got {other:?}"),
    }

    sink.record(event(2));
    assert!(matches!(
        next_message(&mut socket).await,
        ServerMessage::Event { event } if event.id == 2
    ));

    api.call("PUT", "/api/capture", Some(json!({ "enabled": true })))
        .await;
    assert!(matches!(
        next_message(&mut socket).await,
        ServerMessage::Capture { capture } if capture.enabled
    ));
    through_pipeline(&api.engine, &sink, "/api/x").await;
    assert!(matches!(
        next_message(&mut socket).await,
        ServerMessage::Event { event } if event.captured && event.body.as_ref().is_some_and(|b| b.state == BodyState::Streaming)
    ));
    match next_message(&mut socket).await {
        ServerMessage::Body { seq, body, .. } => {
            assert_eq!(seq, 3);
            assert_eq!(body.state, BodyState::Complete);
            assert_eq!(body.bytes, 17);
        }
        other => panic!("expected body, got {other:?}"),
    }

    api.call("PUT", "/api/arm", Some(json!({ "armed": true })))
        .await;
    assert!(matches!(
        next_message(&mut socket).await,
        ServerMessage::Armed { armed: true }
    ));

    api.call("DELETE", "/api/rules/slow", None).await;
    assert!(matches!(
        next_message(&mut socket).await,
        ServerMessage::Rules { rules } if rules.is_empty()
    ));

    let mut foreign = format!("ws://{addr}/api/ws").into_client_request().unwrap();
    foreign
        .headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    match tokio_tungstenite::connect_async(foreign).await {
        Err(tungstenite::Error::Http(res)) => assert_eq!(res.status(), StatusCode::FORBIDDEN),
        other => panic!("foreign origin was let in: {other:?}"),
    }

    shutdown.cancel();
    let closed = tokio::time::timeout(Duration::from_secs(2), socket.next())
        .await
        .expect("socket closes on shutdown");
    assert!(matches!(closed, Some(Ok(Message::Close(_))) | None));
    tokio::time::timeout(Duration::from_secs(2), server)
        .await
        .expect("server stops")
        .unwrap()
        .unwrap();
}

/// Answers `{"path":"<path>"}` and reports itself like the real transport does.
async fn echo_upstream(
    req: axum::http::Request<ProxyBody>,
) -> Result<axum::http::Response<ProxyBody>, std::convert::Infallible> {
    let path = req.uri().path().to_owned();
    req.into_body().collect().await.unwrap();
    let mut res = axum::http::Response::new(body::full(format!(r#"{{"path":"{path}"}}"#)));
    res.extensions_mut().insert(UpstreamOutcome {
        upstream: Some("api".into()),
        status: Some(200),
        elapsed: Duration::from_millis(1),
        error: None,
    });
    Ok(res)
}

/// Sends one request through the real pipeline into `sink`, reading the whole
/// response.
async fn through_pipeline(engine: &Arc<Engine>, sink: &Arc<dyn EventSink>, path: &str) {
    let svc =
        pipeline(Arc::clone(engine), Arc::clone(sink)).service(tower::service_fn(echo_upstream));
    let req = axum::http::Request::post(path)
        .header("x-app", "1")
        .body(body::full("ping"))
        .unwrap();
    let res = svc.oneshot(req).await.unwrap();
    res.into_body().collect().await.unwrap();
}

#[tokio::test]
async fn serves_captured_bodies_by_seq() {
    let api = Api::new("bodies");
    let sink = api.state.event_sink();
    through_pipeline(&api.engine, &sink, "/off").await;

    let (status, body) = api
        .call("PUT", "/api/capture", Some(json!({ "enabled": true })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["capture"]["enabled"], true);
    assert_eq!(body["capture"]["max_body_bytes"], 65536);
    through_pipeline(&api.engine, &sink, "/on").await;

    let (status, events) = api.call("GET", "/api/events", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(events[0]["captured"], false);
    assert_eq!(events[1]["captured"], true);
    assert_eq!(events[1]["body"]["state"], "complete");
    assert_eq!(events[1]["body"]["bytes"], 14);

    let (_, status_body) = api.call("GET", "/api/status", None).await;
    let run = status_body["run_id"].as_u64().unwrap();
    let (status, body) = api
        .call("GET", &format!("/api/events/2/body?run={}", run + 1), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].as_str().unwrap().contains("earlier run"));
    let (status, exchange) = api
        .call("GET", &format!("/api/events/2/body?run={run}"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{exchange}");
    assert_eq!(exchange["request"]["body"]["text"], "ping");
    assert_eq!(exchange["request"]["headers"][0]["name"], "x-app");
    assert_eq!(exchange["upstream"]["status"], 200);
    assert_eq!(exchange["upstream"]["body"]["text"], r#"{"path":"/on"}"#);
    assert_eq!(exchange["delivered"]["body"]["text"], r#"{"path":"/on"}"#);
    assert_eq!(exchange["delivered"]["body"]["state"], "complete");
    assert_eq!(exchange["limit"], 65536);

    let (status, body) = api.call("GET", "/api/events/1/body", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].as_str().unwrap().contains("capture was off"));
    let (status, body) = api.call("GET", "/api/events/99/body", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].as_str().unwrap().contains("not in the log"));
    let (status, body) = api.call("GET", "/api/events/x/body", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].is_string());

    let (status, _) = api
        .call("PUT", "/api/capture", Some(json!({ "enabled": 1 })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, body) = api
        .call("PUT", "/api/capture", Some(json!({ "enabled": false })))
        .await;
    assert_eq!(body["capture"]["enabled"], false);
    assert!(!api.engine.capture().enabled);
}

#[tokio::test]
async fn old_captures_are_let_go_to_stay_within_the_budget() {
    let engine = Arc::new(Engine::new(RuleSet::default(), Some(1)));
    engine.set_capture(true);
    let (hub, _) = tokio::sync::broadcast::channel(64);
    // Each request keeps 4 + 15 + 15 bytes; room for three of them.
    let log = Arc::new(EventLog::with_budget(100, 102, hub));
    let sink = Arc::clone(&log) as Arc<dyn EventSink>;
    for path in ["/one", "/two", "/abc", "/xyz"] {
        through_pipeline(&engine, &sink, path).await;
    }
    assert!(engine.capture_usage().bytes() <= 102);
    assert_eq!(
        log.exchange(1).unwrap_err(),
        vulna_api::MissingExchange::Evicted
    );
    for seq in 2..=4 {
        assert!(log.exchange(seq).is_ok(), "{seq}");
    }
    drop(log);
    drop(sink);
    assert_eq!(engine.capture_usage().bytes(), 0);
}

#[tokio::test]
async fn captures_still_streaming_are_not_let_go() {
    let engine = Arc::new(Engine::new(RuleSet::default(), Some(1)));
    engine.set_capture(true);
    let (hub, _) = tokio::sync::broadcast::channel(64);
    let log = Arc::new(EventLog::with_budget(100, 40, hub));
    let sink = Arc::clone(&log) as Arc<dyn EventSink>;
    // A response whose body nobody has read yet keeps its exchange alive.
    let svc =
        pipeline(Arc::clone(&engine), Arc::clone(&sink)).service(tower::service_fn(echo_upstream));
    let held = svc
        .oneshot(
            axum::http::Request::post("/two")
                .body(body::full("ping"))
                .unwrap(),
        )
        .await
        .unwrap();
    through_pipeline(&engine, &sink, "/one").await;
    // Over budget now: the finished capture goes, the streaming one stays.
    through_pipeline(&engine, &sink, "/abc").await;
    assert!(log.exchange(1).is_ok(), "an in-flight capture was let go");
    assert_eq!(
        log.exchange(2).unwrap_err(),
        vulna_api::MissingExchange::Evicted
    );
    assert!(log.exchange(3).is_ok());
    drop(held);
}

#[tokio::test]
async fn previews_mutations_on_a_sample() {
    let api = Api::new("preview");
    let sample = r#"{"user":{"name":"Ola"},"tags":["a"]}"#;
    let (status, body) = api
        .call(
            "POST",
            "/api/mutate/preview",
            Some(json!({ "mutations": ["empty_array"], "rate": 100, "seed": 5, "body": sample })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["seed"], 5);
    assert_eq!(body["report"]["total"], 1);
    assert_eq!(body["report"]["changes"][0]["pointer"], "/tags");
    let out: Value = serde_json::from_str(body["body"].as_str().unwrap()).unwrap();
    assert_eq!(out["tags"], json!([]));
    assert_eq!(out["user"]["name"], "Ola");

    let (_, again) = api
        .call(
            "POST",
            "/api/mutate/preview",
            Some(json!({ "mutations": ["null", "odd_chars"], "rate": 50, "body": sample })),
        )
        .await;
    assert!(again["seed"].as_u64().unwrap() < (1 << 53));

    for (request, expected) in [
        (
            json!({ "mutations": [], "rate": 10, "body": sample }),
            "at least one mutation",
        ),
        (
            json!({ "mutations": ["null"], "rate": 10, "body": "<html>" }),
            "not valid JSON",
        ),
        (
            json!({ "mutations": ["null"], "rate": 10, "seed": 1u64 << 60, "body": sample }),
            "seed must be at most",
        ),
    ] {
        let (status, body) = api.call("POST", "/api/mutate/preview", Some(request)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(body["error"].as_str().unwrap().contains(expected), "{body}");
    }
    let (status, _) = api
        .call(
            "POST",
            "/api/mutate/preview",
            Some(json!({ "mutations": ["teleport"], "rate": 10, "body": sample })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn mutate_rules_go_through_the_api_and_the_file() {
    let api = Api::new("mutate-rule");
    let rule = json!({ "id": "MUT-01", "module": "mutate", "enabled": false, "mutations": ["null", "missing_key"], "rate": 25 });
    let (status, body) = api.call("POST", "/api/rules", Some(rule)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["mutations"], json!(["null", "missing_key"]));
    assert_eq!(body["rate"], 25.0);
    let saved = api.saved();
    assert_eq!(saved.rules[0].module.kind(), vulna_core::ModuleKind::Mutate);
    let text = std::fs::read_to_string(api.config.as_ref().unwrap()).unwrap();
    assert!(
        text.contains("mutations = [\"null\", \"missing_key\"]"),
        "{text}"
    );
}

#[tokio::test]
async fn drop_and_timeout_rules_go_through_the_api_and_the_file() {
    let api = Api::new("drop-timeout");
    for rule in [
        json!({ "id": "DRP-01", "module": "drop", "mode": "mid_body", "after_bytes": 512 }),
        json!({ "id": "TMO-01", "module": "timeout", "after_ms": 3000 }),
    ] {
        let (status, body) = api.call("POST", "/api/rules", Some(rule)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, rules) = api.call("GET", "/api/rules", None).await;
    assert_eq!(rules[0]["mode"], "mid_body");
    assert_eq!(rules[0]["after_bytes"], 512);
    assert_eq!(rules[1]["status"], 504);
    let text = std::fs::read_to_string(api.config.as_ref().unwrap()).unwrap();
    assert!(text.contains("mode = \"mid_body\""), "{text}");
    assert!(text.contains("after_ms = 3000"), "{text}");

    let (status, body) = api
        .call(
            "PUT",
            "/api/rules/TMO-01",
            Some(json!({ "id": "TMO-01", "module": "timeout", "after_ms": 0 })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].as_str().unwrap().contains("after_ms"));
    let (status, _) = api
        .call(
            "PUT",
            "/api/rules/DRP-01",
            Some(json!({ "id": "DRP-01", "module": "drop", "mode": "hang", "after_bytes": 5 })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn bandwidth_and_offline_rules_go_through_the_api_and_the_file() {
    let api = Api::new("bandwidth-offline");
    for rule in [
        json!({ "id": "NET-01", "module": "bandwidth", "profile": "edge" }),
        json!({ "id": "NET-02", "module": "bandwidth", "profile": "custom", "down_kbps": 512, "latency_ms": 80 }),
        json!({ "id": "OFF-01", "module": "offline", "enabled": false }),
    ] {
        let (status, body) = api.call("POST", "/api/rules", Some(rule)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, rules) = api.call("GET", "/api/rules", None).await;
    assert_eq!(rules[0]["profile"], "edge");
    assert!(rules[0].get("down_kbps").is_none());
    assert_eq!(rules[1]["down_kbps"], 512);
    assert_eq!(rules[2]["module"], "offline");
    let text = std::fs::read_to_string(api.config.as_ref().unwrap()).unwrap();
    assert!(text.contains("profile = \"edge\""), "{text}");
    assert!(text.contains("module = \"offline\""), "{text}");

    for (rule, field) in [
        (
            json!({ "id": "NET-02", "module": "bandwidth", "profile": "custom", "down_kbps": 0 }),
            "down_kbps",
        ),
        (
            json!({ "id": "NET-02", "module": "bandwidth", "profile": "custom" }),
            "down_kbps",
        ),
        (
            json!({ "id": "NET-02", "module": "bandwidth", "profile": "3g", "latency_ms": 5 }),
            "latency_ms",
        ),
        (
            json!({ "id": "NET-02", "module": "bandwidth", "profile": "custom", "down_kbps": 5, "latency_ms": 3_600_001 }),
            "latency_ms",
        ),
    ] {
        let (status, body) = api.call("PUT", "/api/rules/NET-02", Some(rule)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(body["error"].as_str().unwrap().contains(field), "{body}");
    }
}

#[tokio::test]
async fn exports_the_log_as_har() {
    let api = Api::new("har");
    let sink = api.state.event_sink();
    through_pipeline(&api.engine, &sink, "/plain?a=1&b=two").await;
    api.call("PUT", "/api/capture", Some(json!({ "enabled": true })))
        .await;
    let (status, _) = api
        .call(
            "POST",
            "/api/rules",
            Some(json!({ "id": "boom", "module": "error", "path": "/api/**", "status": 503 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    api.engine.set_armed(true);
    through_pipeline(&api.engine, &sink, "/api/orders").await;
    sink.record(RequestEvent::reset_connection(
        vulna_core::AppliedModule {
            rule_id: "net-down".into(),
            module: vulna_core::ModuleKind::Offline,
            tag: "offline".into(),
            path: "**".into(),
            method: None,
            probability: 100.0,
            scenario: None,
        },
        vulna_core::ConnectionState::New,
    ));

    // The upstream's body behind the injected 503 is read in the background;
    // on a busy machine it can still be arriving right after the response.
    let mut har = Value::Null;
    for _ in 0..100 {
        let (status, body) = api.call("GET", "/api/har", None).await;
        assert_eq!(status, StatusCode::OK);
        har = body;
        if har["log"]["entries"][1]["_vulna"]["upstreamResponse"]["content"]["text"]
            .as_str()
            .is_some_and(|t| !t.is_empty())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let log = &har["log"];
    assert_eq!(log["version"], "1.2");
    assert_eq!(log["creator"]["name"], "Vulna");
    assert!(log["comment"].as_str().unwrap().contains("1 connection(s)"));
    let entries = log["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);

    // Not captured: what the event knows.
    let plain = &entries[0];
    assert_eq!(plain["request"]["method"], "POST");
    assert_eq!(
        plain["request"]["url"],
        "http://localhost:8080/plain?a=1&b=two"
    );
    assert_eq!(plain["request"]["queryString"][1]["value"], "two");
    assert_eq!(plain["request"]["bodySize"], -1);
    assert_eq!(plain["response"]["status"], 200);
    assert_eq!(plain["response"]["statusText"], "OK");
    assert!(plain["response"]["content"]["comment"].is_string());
    assert!(plain["startedDateTime"].as_str().unwrap().ends_with('Z'));

    // Captured and replaced: the app's 503, with the upstream's 200 alongside.
    let broken = &entries[1];
    assert_eq!(broken["request"]["postData"]["text"], "ping");
    assert_eq!(broken["request"]["bodySize"], 4);
    assert_eq!(broken["response"]["status"], 503);
    assert_eq!(broken["response"]["statusText"], "Service Unavailable");
    assert!(
        broken["response"]["content"]["text"]
            .as_str()
            .unwrap()
            .contains("503")
    );
    assert_eq!(broken["_vulna"]["applied"][0]["rule_id"], "boom");
    assert_eq!(broken["_vulna"]["applied"][0].get("scenario"), None);
    assert_eq!(broken["_vulna"]["upstreamStatus"], 200);
    assert_eq!(broken["_vulna"]["upstreamResponse"]["status"], 200);
    assert_eq!(
        broken["_vulna"]["upstreamResponse"]["content"]["text"],
        r#"{"path":"/api/orders"}"#
    );
    let time = broken["time"].as_f64().unwrap();
    let timings = &broken["timings"];
    assert!(
        (timings["send"].as_f64().unwrap()
            + timings["wait"].as_f64().unwrap()
            + timings["receive"].as_f64().unwrap()
            - time)
            .abs()
            < 1e-9
    );

    let (_, only) = api.call("GET", "/api/har?broken=true", None).await;
    let entries = only["log"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["response"]["status"], 503);
    let (status, _) = api.call("GET", "/api/har?broken=maybe", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

fn tunnel() -> Value {
    json!({
        "id": "tunnel",
        "name": "Tunnel",
        "loop": false,
        "block": [
            { "name": "dark", "track": "network", "start_ms": 0, "duration_ms": 60000, "module": "offline" },
            { "track": "api", "start_ms": 0, "duration_ms": 30000, "rules": ["slow"] },
        ]
    })
}

#[tokio::test]
async fn scenario_crud_is_saved_and_checked() {
    let api = Api::new("scenarios");
    // A reference needs the rule to exist.
    let (status, body) = api.call("POST", "/api/scenarios", Some(tunnel())).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"],
        "scenario `tunnel`, block 2: there is no rule `slow`"
    );
    assert_eq!(
        (&body["field"], &body["block"]),
        (&json!("rules"), &json!(1))
    );
    assert_eq!(api.saved().scenarios.len(), 0);

    api.call("POST", "/api/rules", Some(latency("slow", 5)))
        .await;
    let (status, body) = api.call("POST", "/api/scenarios", Some(tunnel())).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["block"][0]["path"], "**");
    let saved = api.saved();
    assert_eq!(saved.scenarios.len(), 1);
    assert_eq!(saved.rules.len(), 1);
    assert_eq!(saved.upstreams.len(), 1);
    let text = std::fs::read_to_string(api.config.as_ref().unwrap()).unwrap();
    assert!(text.starts_with("# my rules"), "{text}");
    assert!(text.contains("[[scenario.block]]"), "{text}");

    let (status, body) = api.call("POST", "/api/scenarios", Some(tunnel())).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["field"], "id");
    let (status, body) = api.call("GET", "/api/scenarios/tunnel", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "Tunnel");
    let (_, list) = api.call("GET", "/api/scenarios", None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    // Field-named validation.
    let mut overlapping = tunnel();
    overlapping["block"][1]["track"] = json!("network");
    let (status, body) = api
        .call("PUT", "/api/scenarios/tunnel", Some(overlapping))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"],
        "scenario `tunnel`: blocks 1 and 2 overlap on the network track"
    );
    assert_eq!(
        (&body["field"], &body["block"]),
        (&json!("start_ms"), &json!(1))
    );
    let mut too_slow = tunnel();
    too_slow["block"][0] = json!({ "track": "network", "start_ms": 0, "duration_ms": 10, "module": "latency", "delay_ms": 3_600_001 });
    let (status, body) = api
        .call("PUT", "/api/scenarios/tunnel", Some(too_slow))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        (&body["field"], &body["block"]),
        (&json!("delay_ms"), &json!(0))
    );
    let mut long = tunnel();
    long["length_ms"] = json!(5);
    let (_, body) = api.call("PUT", "/api/scenarios/tunnel", Some(long)).await;
    assert_eq!(body["field"], "length_ms");
    assert_eq!(body.get("block"), None);
    let mut typo = tunnel();
    typo["block"][0]["duration"] = json!(5);
    assert_eq!(
        api.call("PUT", "/api/scenarios/tunnel", Some(typo)).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // A rule a scenario uses can't go away under it.
    let (status, body) = api.call("DELETE", "/api/rules/slow", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["error"],
        "rule `slow` is used by scenario `tunnel` (block 2); take it out of the scenario first"
    );
    let mut renamed = latency("slower", 5);
    renamed["path"] = json!("/api/**");
    assert_eq!(
        api.call("PUT", "/api/rules/slow", Some(renamed)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(api.engine.rules().len(), 1);

    // Rename the scenario, then delete it.
    let mut moved = tunnel();
    moved["id"] = json!("subway");
    let (status, _) = api.call("PUT", "/api/scenarios/tunnel", Some(moved)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(api.saved().scenarios[0].id, "subway");
    assert_eq!(
        api.call("DELETE", "/api/scenarios/tunnel", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api.call("DELETE", "/api/scenarios/subway", None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(api.saved().scenarios.len(), 0);
    assert_eq!(
        api.call("DELETE", "/api/rules/slow", None).await.0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn presets_are_listed_and_read_only() {
    let api = Api::new("presets");
    let (status, presets) = api.call("GET", "/api/presets", None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = presets
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"preset:subway-tunnel"), "{ids:?}");
    let (status, subway) = api
        .call("GET", "/api/scenarios/preset:subway-tunnel", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(subway["name"], "Subway tunnel");

    let (status, body) = api
        .call(
            "PUT",
            "/api/scenarios/preset:subway-tunnel",
            Some(subway.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("is a preset"));
    assert_eq!(
        api.call("DELETE", "/api/scenarios/preset:subway-tunnel", None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    // A copy under the preset's id is refused; under another id it is a
    // scenario like any other.
    let (status, body) = api
        .call("POST", "/api/scenarios", Some(subway.clone()))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("kept for the presets")
    );
    let mut copy = subway;
    copy["id"] = json!("my-subway");
    assert_eq!(
        api.call("POST", "/api/scenarios", Some(copy)).await.0,
        StatusCode::CREATED
    );
    assert_eq!(api.saved().scenarios[0].blocks.len(), 2);
}

#[tokio::test]
async fn playback_arms_moves_and_stops() {
    let api = Api::new("playback");
    api.call("POST", "/api/rules", Some(latency("slow", 5)))
        .await;
    api.call("POST", "/api/scenarios", Some(tunnel())).await;
    let (_, status) = api.call("GET", "/api/status", None).await;
    assert_eq!(status["playback"]["state"], "stopped");

    let (status, body) = api
        .call(
            "POST",
            "/api/playback/start",
            Some(json!({ "scenario": "nope" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, _) = api
        .call(
            "POST",
            "/api/playback/start",
            Some(json!({ "scenario": "tunnel", "at_ms": 60000 })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!api.engine.is_armed(), "a refused start leaves SAFE alone");
    assert_eq!(
        api.call("POST", "/api/playback/pause", None).await.0,
        StatusCode::CONFLICT
    );

    let (status, playback) = api
        .call(
            "POST",
            "/api/playback/start",
            Some(json!({ "scenario": "tunnel", "at_ms": 1000, "loop": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{playback}");
    assert_eq!(playback["state"], "playing");
    assert_eq!(playback["scenario"], "tunnel");
    assert_eq!(playback["loop"], true);
    assert_eq!(playback["active"], json!([0, 1]));
    assert!(playback["position_ms"].as_u64().unwrap() >= 1000);
    assert!(api.engine.is_armed(), "play arms");
    assert_eq!(
        api.engine
            .offline_everywhere()
            .unwrap()
            .scenario
            .unwrap()
            .scenario,
        "tunnel"
    );

    let (_, playback) = api
        .call(
            "POST",
            "/api/playback/seek",
            Some(json!({ "at_ms": 45000 })),
        )
        .await;
    assert_eq!(playback["active"], json!([0]));
    assert!(playback["position_ms"].as_u64().unwrap() >= 45000);
    let (_, playback) = api
        .call("POST", "/api/playback/loop", Some(json!({ "loop": false })))
        .await;
    assert_eq!(playback["loop"], false);

    // SAFE holds the scenario; resume arms again.
    let (_, status) = api
        .call("PUT", "/api/arm", Some(json!({ "armed": false })))
        .await;
    assert_eq!(status["playback"]["state"], "paused");
    assert!(api.engine.offline_everywhere().is_none());
    let (_, playback) = api.call("POST", "/api/playback/resume", None).await;
    assert_eq!(playback["state"], "playing");
    assert!(api.engine.is_armed());

    // Renaming the playing scenario keeps it playing under the new id.
    let mut moved = tunnel();
    moved["id"] = json!("subway");
    api.call("PUT", "/api/scenarios/tunnel", Some(moved)).await;
    let (_, playback) = api.call("GET", "/api/playback", None).await;
    assert_eq!(playback["state"], "playing");
    assert_eq!(playback["scenario"], "subway");

    // Deleting the playing scenario stops it.
    api.call("DELETE", "/api/scenarios/subway", None).await;
    let (_, playback) = api.call("GET", "/api/playback", None).await;
    assert_eq!(playback["state"], "stopped");
    assert!(api.engine.offline_everywhere().is_none());
}

#[tokio::test]
async fn playback_plays_presets() {
    let api = Api::new("playback-presets");
    let (status, playback) = api
        .call(
            "POST",
            "/api/playback/start",
            Some(json!({ "scenario": "preset:bad-deploy" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(playback["length_ms"], 40000);
    let (_, playback) = api.call("POST", "/api/playback/stop", None).await;
    assert_eq!(playback["state"], "stopped");
    assert_eq!(playback["scenario"], Value::Null);

    let (status, _) = api
        .call(
            "POST",
            "/api/playback/start",
            Some(json!({ "scenario": "tunnel", "speed": 2 })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn hand_edited_scenarios_are_not_overwritten() {
    let api = Api::new("scenario-diverged");
    api.call(
        "POST",
        "/api/scenarios",
        Some(json!({ "id": "a", "block": [] })),
    )
    .await;
    let path = api.config.clone().unwrap();
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n[[scenario]]\nid = \"handmade\"\n");
    std::fs::write(&path, &text).unwrap();
    let (status, body) = api
        .call(
            "POST",
            "/api/scenarios",
            Some(json!({ "id": "b", "block": [] })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["error"].as_str().unwrap().contains("scenarios in"),
        "{body}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[tokio::test]
async fn websocket_carries_scenarios_and_playback() {
    let api = Api::new("ws-scenarios");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(vulna_api::serve(
        listener,
        api.app.clone(),
        api.shutdown.clone().cancelled_owned(),
    ));
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/ws"))
        .await
        .unwrap();
    match next_message(&mut socket).await {
        ServerMessage::Hello {
            scenarios, status, ..
        } => {
            assert_eq!(scenarios.len(), 0);
            assert_eq!(status.playback.state, vulna_core::PlaybackState::Stopped);
        }
        other => panic!("expected hello, got {other:?}"),
    }
    let short = json!({
        "id": "short",
        "block": [{ "track": "network", "start_ms": 0, "duration_ms": 300, "module": "latency", "delay_ms": 5 }]
    });
    api.call("POST", "/api/scenarios", Some(short)).await;
    assert!(matches!(
        next_message(&mut socket).await,
        ServerMessage::Scenarios { scenarios } if scenarios.len() == 1
    ));
    api.call(
        "POST",
        "/api/playback/start",
        Some(json!({ "scenario": "short" })),
    )
    .await;
    match next_message(&mut socket).await {
        ServerMessage::Playback { playback } => {
            assert_eq!(playback.state, vulna_core::PlaybackState::Playing);
            assert_eq!(playback.active, [0]);
        }
        other => panic!("expected playback, got {other:?}"),
    }
    assert!(matches!(
        next_message(&mut socket).await,
        ServerMessage::Armed { armed: true }
    ));
    // The end of the pass comes on its own.
    match next_message(&mut socket).await {
        ServerMessage::Playback { playback } => {
            assert_eq!(playback.state, vulna_core::PlaybackState::Stopped);
        }
        other => panic!("expected playback, got {other:?}"),
    }
    api.shutdown.cancel();
}

#[tokio::test]
async fn events_and_har_name_the_scenario_block() {
    let api = Api::new("scenario-events");
    let sink = api.state.event_sink();
    api.call("POST", "/api/rules", Some(latency("slow", 1)))
        .await;
    let scenario = json!({
        "id": "s",
        "block": [
            { "track": "network", "start_ms": 0, "duration_ms": 60000, "rules": ["slow"] },
            { "track": "api", "start_ms": 0, "duration_ms": 60000, "module": "error", "status": 503 },
        ]
    });
    api.call("POST", "/api/scenarios", Some(scenario)).await;
    api.call(
        "POST",
        "/api/playback/start",
        Some(json!({ "scenario": "s" })),
    )
    .await;
    through_pipeline(&api.engine, &sink, "/api/x").await;

    let (_, events) = api.call("GET", "/api/events", None).await;
    let applied = &events[0]["applied"];
    assert_eq!(applied[0]["rule_id"], "slow");
    assert_eq!(
        applied[0]["scenario"],
        json!({ "scenario": "s", "block": 0, "track": "network" })
    );
    assert_eq!(applied[1]["rule_id"], "s/2");
    assert_eq!(applied[1]["scenario"]["block"], 1);

    let (_, har) = api.call("GET", "/api/har", None).await;
    let fired = &har["log"]["entries"][0]["_vulna"]["applied"];
    assert_eq!(fired[1]["scenario"]["scenario"], "s");
    assert_eq!(fired[1]["scenario"]["track"], "api");
}

#[tokio::test]
async fn reports_the_whole_session_past_the_log() {
    let api = Api::new("report");
    let sink = api.state.event_sink();
    api.call("POST", "/api/rules", Some(latency("slow", 1)))
        .await;
    let scenario = json!({
        "id": "s",
        "name": "Bad day",
        "block": [
            { "track": "network", "start_ms": 0, "duration_ms": 60000, "rules": ["slow"] },
            { "name": "down", "track": "api", "start_ms": 0, "duration_ms": 60000, "module": "error", "status": 503 },
        ]
    });
    api.call("POST", "/api/scenarios", Some(scenario)).await;
    api.call(
        "POST",
        "/api/playback/start",
        Some(json!({ "scenario": "s" })),
    )
    .await;
    // The log keeps 100 events; the report counts them all.
    for i in 0..150 {
        through_pipeline(&api.engine, &sink, &format!("/api/items/{i}?k=v")).await;
    }
    api.call("POST", "/api/playback/stop", None).await;

    let (status, report) = api.call("GET", "/api/report", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["report_version"], 1);
    assert_eq!(report["totals"]["requests"], 150);
    assert_eq!(report["totals"]["failed"], 150);
    assert_eq!(
        report["totals"]["statuses"],
        json!([{ "status": 503, "count": 150 }])
    );
    assert_eq!(report["endpoints"][0]["route"], "/api/items/:id");
    assert_eq!(report["endpoints"][0]["method"], "POST");
    assert_eq!(report["plays"][0]["scenario"], "s");
    assert_eq!(report["plays"][0]["name"], "Bad day");
    assert!(report["plays"][0]["end_ms"].is_u64());
    let timeline = report["timeline"].as_array().unwrap();
    assert_eq!(timeline.len(), 2);
    assert_eq!(timeline[0]["rules"], json!(["slow"]));
    assert_eq!(timeline[1]["name"], "down");
    assert_eq!(timeline[1]["module"], "error");
    assert!(timeline.iter().all(|s| s["fired"] == 150));
    let rules = report["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    assert!(
        rules
            .iter()
            .all(|r| r["fired"] == 150 && r["failed"] == 150)
    );
    assert_eq!(report["failures"].as_array().unwrap().len(), 50);
    assert_eq!(report["run"], Value::Null);
    assert_eq!(report["seed"], 1);

    let res = api
        .app
        .clone()
        .oneshot(
            Request::get("/api/report?format=markdown")
                .header("host", "localhost:8090")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.headers()["content-type"],
        "text/markdown; charset=utf-8"
    );
    let md = res.into_body().collect().await.unwrap().to_bytes();
    let md = std::str::from_utf8(&md).unwrap();
    assert!(md.contains("| 150 | 150 (100.0%) | 150 | 0 | 0 |"), "{md}");
    assert!(md.contains("down `s/2`"), "{md}");

    let res = api
        .app
        .clone()
        .oneshot(
            Request::get("/api/report?format=junit")
                .header("host", "localhost:8090")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.headers()["content-type"],
        "application/xml; charset=utf-8"
    );

    let (status, _) = api.call("GET", "/api/report?format=pdf", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let mut har = Vec::new();
    api.state.write_har(&mut har).unwrap();
    let har: Value = serde_json::from_slice(&har).unwrap();
    assert_eq!(har["log"]["entries"].as_array().unwrap().len(), 100);
}

#[tokio::test]
async fn scenarios_export_and_import_with_their_rules() {
    let from = Api::new("export");
    from.call("POST", "/api/rules", Some(latency("slow", 5)))
        .await;
    from.call("POST", "/api/scenarios", Some(tunnel())).await;

    let res = from
        .app
        .clone()
        .oneshot(
            Request::get("/api/scenarios/tunnel/export?format=toml")
                .header("host", "localhost:8090")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()["content-disposition"],
        "attachment; filename=\"vulna-scenario-tunnel.toml\""
    );
    let toml_text =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(toml_text.contains("[[rule]]\nid = \"slow\""), "{toml_text}");
    assert!(toml_text.contains("[[scenario.block]]"), "{toml_text}");
    let (status, json_export) = from
        .call("GET", "/api/scenarios/tunnel/export?format=json", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_export["rule"][0]["id"], "slow");
    assert_eq!(
        from.call("GET", "/api/scenarios/nope/export", None).await.0,
        StatusCode::NOT_FOUND
    );

    // Into an empty project: the scenario and its rule, the rule switched off.
    let to = Api::new("import");
    let (status, body) = to
        .call("POST", "/api/import", Some(json!({ "text": toml_text })))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["scenario"]["id"], "tunnel");
    assert_eq!(body["added_rules"][0]["enabled"], false);
    let saved = to.saved();
    assert_eq!(saved.scenarios[0].id, "tunnel");
    assert_eq!(saved.rules[0].id, "slow");
    assert!(!saved.rules[0].enabled);
    assert_eq!(to.engine.rules().len(), 1);

    // The same file again changes nothing.
    let (status, _) = to
        .call("POST", "/api/import", Some(json!({ "text": toml_text })))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(to.saved().scenarios.len(), 1);

    // A changed copy, as JSON: the id is taken.
    let mut changed = json_export.clone();
    changed["scenario"][0]["name"] = json!("Tunnel, longer");
    let text = changed.to_string();
    let (status, body) = to
        .call("POST", "/api/import", Some(json!({ "text": text })))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["field"], "id");
    let (status, body) = to
        .call(
            "POST",
            "/api/import",
            Some(json!({ "text": text, "rename": true })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["scenario"]["id"], "tunnel-2");
    assert_eq!(body["reused_rules"][0], "slow");
    assert_eq!(to.saved().scenarios.len(), 2);

    // A rule nobody has: refused, nothing changes.
    let orphan = "[[scenario]]\nid = \"o\"\n[[scenario.block]]\ntrack = \"api\"\nstart_ms = 0\nduration_ms = 5\nrules = [\"ghost\"]\n";
    let (status, body) = to
        .call("POST", "/api/import", Some(json!({ "text": orphan })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        (&body["field"], &body["block"]),
        (&json!("rules"), &json!(0))
    );
    assert_eq!(to.saved().scenarios.len(), 2);
}

#[tokio::test]
async fn device_answers_without_a_browser() {
    let api = Api::new("device");
    let (status, body) = api.call("GET", "/api/device", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["browser"], "stopped");
    assert_eq!(body["chromium"], Value::Null);
    assert_eq!(body["recording"]["frames"], 0);
    let (_, status_body) = api.call("GET", "/api/status", None).await;
    assert_eq!(status_body["device"]["browser"], "stopped");

    let viewport = json!({"width": 390, "height": 844, "scale": 3, "mobile": true});
    let (status, body) = api
        .call(
            "POST",
            "/api/device/browser",
            Some(json!({ "viewport": viewport })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("no Chromium found")
    );
    let (status, _) = api
        .call(
            "POST",
            "/api/device/browser",
            Some(json!({ "viewport": {"width": 10, "height": 844, "scale": 1, "mobile": false} })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _) = api
        .call(
            "POST",
            "/api/device/command",
            Some(json!({ "type": "reload" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = api
        .call(
            "POST",
            "/api/device/command",
            Some(json!({ "type": "teleport" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _) = api.call("GET", "/api/device/frame?at=1", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = api.call("GET", "/api/device/frame", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = api.call("GET", "/api/device/screenshots/1", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = api.call("GET", "/api/device/screenshots", None).await;
    assert_eq!((status, body), (StatusCode::OK, json!([])));

    let (status, body) = api
        .call(
            "PUT",
            "/api/device/screenshots",
            Some(json!({ "enabled": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["screenshots"]["enabled"], true);
    let (status, body) = api.call("DELETE", "/api/device/browser", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["browser"], "stopped");

    // No adb or scrcpy here.
    let (status, body) = api
        .call("POST", "/api/device/android", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("adb"), "{body}");
    let (status, _) = api
        .call(
            "POST",
            "/api/device/android",
            Some(json!({ "url": "file:///etc/passwd" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = api.call("GET", "/api/device/android/devices", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = api.call("DELETE", "/api/device/android", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["android"]["serial"], Value::Null);
}

#[tokio::test]
async fn ios_routes_say_what_is_missing() {
    let api = Api::new("device-ios");
    // No Xcode here (no tools were given).
    let (status, body) = api.call("POST", "/api/device/ios", Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("Xcode"), "{body}");
    let (status, _) = api
        .call("POST", "/api/device/ios", Some(json!({ "udid": 1 })))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = api
        .call(
            "POST",
            "/api/device/ios",
            Some(json!({ "url": "javascript:alert(1)" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = api.call("GET", "/api/device/ios/devices", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = api.call("DELETE", "/api/device/ios", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ios"]["udid"], Value::Null);
    assert_eq!(body["ios"]["available"], false);
}

#[tokio::test]
async fn device_changes_reach_the_feed() {
    let api = Api::new("device-ws");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = api.app.clone();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/ws"))
        .await
        .unwrap();
    let ServerMessage::Hello { status, .. } = next_message(&mut socket).await else {
        panic!("hello first");
    };
    assert!(!status.device.screenshots.enabled);
    api.call(
        "PUT",
        "/api/device/screenshots",
        Some(json!({ "enabled": true })),
    )
    .await;
    loop {
        if let ServerMessage::Device { device } = next_message(&mut socket).await {
            assert!(device.screenshots.enabled);
            break;
        }
    }
}
