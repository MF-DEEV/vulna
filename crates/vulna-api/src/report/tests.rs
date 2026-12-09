use vulna_core::{
    AppliedModule, BodyOutcome, BodyState, ConnectionState, ModuleKind, Playback, PlaybackState,
    RequestEvent, ScenarioConfig, ScenarioSource, Track, scenario::presets,
};

use super::{
    MAX_ENDPOINTS, MAX_FAILURES, MAX_SLOWEST, MAX_TIMELINE, Recorder, RunEnd, RunSummary,
    SessionReport, junit, markdown, tally::route,
};
use crate::report::CheckResult;

const START: u64 = 1_000_000;

fn event(id: u64, path: &str, status: Option<u16>, total_ms: f64) -> RequestEvent {
    RequestEvent {
        id,
        seq: id,
        started_at_ms: START + id,
        method: "GET".into(),
        version: "HTTP/1.1".into(),
        path: path.into(),
        connection: None,
        upstream: Some("api".into()),
        upstream_status: status,
        status,
        upstream_ms: total_ms,
        injected_ms: 0.0,
        total_ms,
        applied: vec![],
        error: None,
        upgrade: false,
        body: None,
        captured: false,
        mutation: None,
    }
}

fn applied(rule: &str, module: ModuleKind, scenario: Option<(&str, u32)>) -> AppliedModule {
    AppliedModule {
        rule_id: rule.into(),
        module,
        tag: module.as_str().into(),
        path: "**".into(),
        method: None,
        probability: 100.0,
        scenario: scenario.map(|(scenario, block)| ScenarioSource {
            scenario: scenario.into(),
            block,
            track: Track::Network,
            name: None,
        }),
    }
}

fn body(state: BodyState, ms: f64) -> BodyOutcome {
    BodyOutcome {
        state,
        bytes: 10,
        ms,
        error: None,
    }
}

fn report(recorder: &Recorder) -> SessionReport {
    recorder.report(7, Some(3), |id| presets::get(id).cloned())
}

#[test]
fn counts_requests_failures_and_endpoints() {
    let r = Recorder::starting_at(START);
    r.record(&event(1, "/users/42?token=secret", Some(200), 10.0));
    r.record(&event(2, "/users/7", Some(503), 20.0));
    let mut injected = event(3, "/orders", Some(429), 5.0);
    injected.upstream_status = Some(200);
    injected.applied = vec![applied("limit", ModuleKind::Error, None)];
    r.record(&injected);
    // A 404 from the upstream is the app's business, not a failure.
    r.record(&event(4, "/missing", Some(404), 1.0));
    let mut dropped = event(5, "/orders", None, 2.0);
    dropped.applied = vec![applied("flaky", ModuleKind::Drop, None)];
    dropped.error = Some("Vulna closed the connection without a response".into());
    r.record(&dropped);

    let report = report(&r);
    let t = &report.totals;
    assert_eq!(report.report_version, 1);
    assert_eq!((report.run_id, report.seed), (7, Some(3)));
    assert_eq!(t.requests, 5);
    assert_eq!(t.disturbed, 2);
    assert_eq!(t.failed, 3, "503, injected 429, no response");
    assert_eq!(t.no_response, 1);
    assert_eq!(
        t.statuses
            .iter()
            .map(|s| (s.status, s.count))
            .collect::<Vec<_>>(),
        [(200, 1), (404, 1), (429, 1), (503, 1)]
    );
    let users = report
        .endpoints
        .iter()
        .find(|e| e.route == "/users/:id")
        .unwrap();
    assert_eq!((users.requests, users.failed), (2, 1));
    assert_eq!(report.endpoints[0].requests, 2, "busiest first");
    assert_eq!(
        report.failures.iter().map(|f| f.seq).collect::<Vec<_>>(),
        [2, 3, 5]
    );
    assert_eq!(report.slowest[0].seq, 2);
    assert_eq!(report.slowest[0].path, "/users/7");
    assert!(
        !serde_json::to_string(&report).unwrap().contains("secret"),
        "queries stay out of the report"
    );
    let limit = report.rules.iter().find(|r| r.rule_id == "limit").unwrap();
    assert_eq!((limit.fired, limit.failed), (1, 1));
}

#[test]
fn a_body_counts_once_it_ends() {
    let r = Recorder::starting_at(START);
    let mut streaming = event(1, "/feed", Some(200), 10.0);
    streaming.body = Some(body(BodyState::Streaming, 0.0));
    r.record(&streaming);

    let early = report(&r);
    assert_eq!(early.totals.requests, 1, "counted as it stands");
    assert_eq!(early.totals.in_flight, 1);
    assert_eq!(early.totals.failed, 0);

    // The body breaks off, and an Offline rule joins the fired rules.
    let mut ended = streaming.clone();
    ended.seq = 0;
    ended.body = Some(body(BodyState::Failed, 90.0));
    ended.applied = vec![applied("down", ModuleKind::Offline, None)];
    r.finish(&ended);
    r.finish(&ended);

    let report = report(&r);
    let t = &report.totals;
    assert_eq!(
        (t.requests, t.in_flight, t.failed, t.bodies_cut),
        (1, 0, 1, 1)
    );
    assert_eq!(t.disturbed, 1);
    assert_eq!(
        report.failures[0].seq, 1,
        "the seq from when it was recorded"
    );
    assert!((report.failures[0].duration_ms - 100.0).abs() < f64::EPSILON);
    assert_eq!(report.rules[0].rule_id, "down");
}

#[test]
fn reset_connections_are_not_requests() {
    let r = Recorder::starting_at(START);
    r.record(&RequestEvent::reset_connection(
        applied(
            "down",
            ModuleKind::Offline,
            Some(("preset:subway-tunnel", 0)),
        ),
        ConnectionState::Open,
    ));
    let report = report(&r);
    assert_eq!(report.totals.requests, 0);
    assert_eq!(report.totals.connections_reset, 1);
    assert_eq!(report.rules[0].fired, 1);
    assert_eq!(report.totals.latency.p95_ms, 0.0);
}

#[test]
fn keeps_totals_past_every_cap() {
    let r = Recorder::starting_at(START);
    let n = 20_000;
    for id in 1..=n {
        let path = format!("/e/{}x", id % (MAX_ENDPOINTS as u64 + 100));
        r.record(&event(
            id,
            &path,
            Some(500),
            f64::from(u32::try_from(id % 1000).unwrap()),
        ));
    }
    let report = report(&r);
    assert_eq!(report.totals.requests, n);
    assert_eq!(report.totals.failed, n);
    assert_eq!(report.failures.len(), MAX_FAILURES);
    assert_eq!(report.slowest.len(), MAX_SLOWEST);
    assert!(
        report
            .slowest
            .windows(2)
            .all(|w| w[0].duration_ms >= w[1].duration_ms)
    );
    assert_eq!(report.slowest[0].duration_ms, 999.0);
    assert_eq!(report.endpoints.len(), MAX_ENDPOINTS + 1);
    let other = report.endpoints.last().unwrap();
    assert_eq!(
        (other.method.as_str(), other.route.as_str()),
        ("*", "(other)")
    );
    assert_eq!(
        report.endpoints.iter().map(|e| e.requests).sum::<u64>(),
        n,
        "every request lands in a row"
    );
}

fn playback(state: PlaybackState, iteration: u64, active: &[u32], at_ms: u64) -> Playback {
    Playback {
        state,
        scenario: (state != PlaybackState::Stopped).then(|| "preset:subway-tunnel".to_owned()),
        position_ms: 0,
        length_ms: 60_000,
        looping: true,
        iteration,
        active: active.to_vec(),
        at_ms: START + at_ms,
    }
}

#[test]
fn follows_the_scenario_timeline() {
    use PlaybackState::{Paused, Playing, Stopped};
    let r = Recorder::starting_at(START);
    r.playback(&playback(Playing, 0, &[], 100));
    r.playback(&playback(Playing, 0, &[0], 30_100));
    let mut offline = event(1, "/a", None, 0.0);
    offline.applied = vec![applied(
        "preset:subway-tunnel/1",
        ModuleKind::Offline,
        Some(("preset:subway-tunnel", 0)),
    )];
    r.record(&offline);
    r.record(&offline);
    r.playback(&playback(Paused, 0, &[0], 31_000));
    r.playback(&playback(Playing, 0, &[1], 40_100));
    r.playback(&playback(Playing, 1, &[], 60_100));
    r.playback(&playback(Playing, 1, &[0], 90_100));
    r.playback(&playback(Stopped, 0, &[], 95_000));

    let report = report(&r);
    assert_eq!(report.plays.len(), 1);
    let play = &report.plays[0];
    assert_eq!(play.name.as_deref(), Some("Subway tunnel"));
    assert_eq!(
        (play.start_ms, play.end_ms, play.passes),
        (100, Some(95_000), 1)
    );
    let spans: Vec<_> = report
        .timeline
        .iter()
        .map(|s| (s.block, s.pass, s.start_ms, s.end_ms, s.fired))
        .collect();
    assert_eq!(
        spans,
        [
            (0, 0, 30_100, Some(40_100), 2),
            (1, 0, 40_100, Some(60_100), 0),
            (0, 1, 90_100, Some(95_000), 0),
        ]
    );
    let tunnel = &report.timeline[0];
    assert_eq!(tunnel.name.as_deref(), Some("tunnel"));
    assert_eq!(tunnel.track, Some(Track::Network));
    assert_eq!(tunnel.module, Some(ModuleKind::Offline));
}

#[test]
fn a_still_playing_scenario_is_open_ended() {
    let r = Recorder::starting_at(START);
    r.playback(&playback(PlaybackState::Playing, 0, &[0], 0));
    let report = report(&r);
    assert_eq!(report.plays[0].end_ms, None);
    assert_eq!(report.timeline[0].end_ms, None);
    assert!(markdown(&report).contains("still on"));
}

#[test]
fn caps_the_timeline() {
    let r = Recorder::starting_at(START);
    let spans = MAX_TIMELINE as u64 + 5;
    for pass in 0..spans {
        r.playback(&playback(PlaybackState::Playing, pass, &[0], pass));
    }
    // Pausing, resuming or a block ending doesn't count a left-out span again.
    let last = spans - 1;
    r.playback(&playback(PlaybackState::Paused, last, &[0], spans));
    r.playback(&playback(PlaybackState::Playing, last, &[0], spans + 1));
    r.playback(&playback(PlaybackState::Playing, last, &[0, 1], spans + 2));
    r.playback(&playback(PlaybackState::Playing, last, &[1], spans + 3));
    let report = report(&r);
    assert_eq!(report.timeline.len(), MAX_TIMELINE);
    assert_eq!(report.timeline_omitted, 6);
}

#[test]
fn an_unknown_scenario_still_shows_its_spans() {
    let r = Recorder::starting_at(START);
    r.playback(&Playback {
        scenario: Some("gone".into()),
        ..playback(PlaybackState::Playing, 0, &[2], 0)
    });
    let report = r.report(1, None, |_| None::<ScenarioConfig>);
    assert_eq!(report.timeline[0].block, 2);
    assert_eq!(report.timeline[0].name, None);
    assert!(markdown(&report).contains("`gone/3`"));
}

#[test]
fn routes_stand_ids_in() {
    assert_eq!(route("/users/42/posts?x=1"), "/users/:id/posts");
    assert_eq!(route("/o/3f2504e0-4f89-11d3-9a0c-0305e82c3301"), "/o/:id");
    assert_eq!(route("/o/507f1f77bcf86cd799439011#x"), "/o/:id");
    assert_eq!(route("/v2/cafe"), "/v2/cafe");
    assert_eq!(route("/"), "/");
    assert_eq!(route(""), "");
    assert_eq!(route("//a"), "//a");
}

#[test]
fn renders_markdown_and_junit() {
    let r = Recorder::starting_at(START);
    let mut bad = event(1, "/a|b/<script>", Some(502), 1500.0);
    bad.applied = vec![applied("orders-500", ModuleKind::Error, Some(("ride", 2)))];
    bad.upstream_status = Some(200);
    r.record(&bad);
    let mut report = report(&r);
    report.run = Some(RunSummary {
        scenario: Some("preset:subway-tunnel".into()),
        ended_by: RunEnd::Command,
        command: Some(super::CommandExit {
            code: Some(1),
            signal: None,
        }),
        checks: vec![
            CheckResult {
                expect: "failed<=0".into(),
                actual: 1.0,
                passed: false,
            },
            CheckResult {
                expect: "requests>=1".into(),
                actual: 1.0,
                passed: true,
            },
        ],
        exit_code: 1,
        har: Some("out/run.har".into()),
    });

    let md = markdown(&report);
    assert!(md.starts_with("## Vulna report\n\n"));
    assert!(
        md.contains("The command exited with 1. Vulna exited with 1."),
        "{md}"
    );
    assert!(md.contains("| `failed<=0` | 1 | **failed** |"), "{md}");
    assert!(md.contains("`GET /a\\|b/<script>`"), "{md}");
    assert!(md.contains("502 (upstream 200)"), "{md}");
    assert!(md.contains("`orders-500` via `ride/3`"), "{md}");
    assert!(md.contains("`out/run.har`"), "{md}");
    for line in md.lines().filter(|l| l.starts_with('|')) {
        let cells = line.replace("\\|", "").matches('|').count();
        assert!(cells >= 4, "a table row: {line}");
    }

    let xml = junit(&report);
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites"));
    assert!(xml.contains("tests=\"3\" failures=\"2\""), "{xml}");
    assert!(
        xml.contains("<failure message=\"the command exited with 1; vulna run exited with 1\"/>"),
        "{xml}"
    );
    assert!(
        xml.contains("name=\"vulna: preset:subway-tunnel\""),
        "{xml}"
    );
    assert!(
        xml.contains("<testcase classname=\"vulna.expect\" name=\"requests&gt;=1\" time=\"0\"/>")
    );
    assert!(xml.contains("<failure message=\"expected failed&lt;=0, got 1\"/>"));
    assert!(!xml.contains("<script>"), "escaped");
    assert!(xml.trim_end().ends_with("</testsuites>"));

    report.run = None;
    let xml = junit(&report);
    assert!(xml.contains("tests=\"1\" failures=\"0\""));
    assert!(xml.contains("name=\"session\""));
}

#[test]
fn json_round_trips() {
    let r = Recorder::starting_at(START);
    r.record(&event(1, "/a", Some(200), 1.0));
    let report = report(&r);
    let json = serde_json::to_value(&report).unwrap();
    for key in [
        "report_version",
        "vulna_version",
        "run_id",
        "started_at_ms",
        "ended_at_ms",
        "seed",
        "totals",
        "endpoints",
        "rules",
        "plays",
        "timeline",
        "timeline_omitted",
        "slowest",
        "failures",
        "run",
    ] {
        assert!(json.get(key).is_some(), "{key}");
    }
    let back: SessionReport = serde_json::from_value(json).unwrap();
    assert_eq!(back, report);
}

#[test]
fn junit_fails_the_run_case_only_when_the_run_went_wrong() {
    let r = Recorder::starting_at(START);
    let mut report = report(&r);
    let check = |passed| CheckResult {
        expect: "requests>=1".into(),
        actual: 0.0,
        passed,
    };
    let run = |ended_by, code: Option<i32>, exit_code, checks| RunSummary {
        scenario: None,
        ended_by,
        command: code.map(|code| super::CommandExit {
            code: Some(code),
            signal: None,
        }),
        checks,
        exit_code,
        har: None,
    };
    let failures = |report: &SessionReport| {
        let xml = junit(report);
        let run_failed = xml.contains("name=\"run\" time=\"0\">");
        (xml.matches("<failure").count(), run_failed)
    };

    report.run = Some(run(RunEnd::Command, Some(0), 0, vec![check(true)]));
    assert_eq!(failures(&report), (0, false));
    report.run = Some(run(RunEnd::Command, Some(0), 69, vec![check(false)]));
    assert_eq!(failures(&report), (1, false), "the check carries it");
    report.run = Some(run(RunEnd::Command, Some(2), 2, vec![check(false)]));
    assert_eq!(failures(&report), (2, true));
    report.run = Some(run(RunEnd::Signal, None, 143, vec![]));
    assert_eq!(failures(&report), (1, true));
    report.run = Some(run(RunEnd::Error, None, 70, vec![]));
    assert_eq!(failures(&report), (1, true));
    report.run = Some(run(RunEnd::Scenario, None, 0, vec![]));
    assert!(junit(&report).contains("<testcase classname=\"vulna\" name=\"run\" time=\"0\"/>"));
}

#[test]
fn a_restart_is_a_play_of_its_own() {
    use PlaybackState::{Playing, Stopped};
    let r = Recorder::starting_at(START);
    r.playback(&playback(Playing, 0, &[], 0));
    r.playback(&playback(Playing, 3, &[], 1000));
    r.playback(&playback(Playing, 0, &[], 2000));
    r.playback(&playback(Stopped, 0, &[], 4000));
    let plays: Vec<_> = report(&r)
        .plays
        .iter()
        .map(|p| (p.start_ms, p.end_ms, p.passes))
        .collect();
    assert_eq!(plays, [(0, Some(2000), 3), (2000, Some(4000), 0)]);
}

#[test]
fn scenario_fired_counts_requests() {
    let r = Recorder::starting_at(START);
    let mut both = event(1, "/a", Some(503), 1.0);
    both.applied = vec![
        applied("s/1", ModuleKind::Latency, Some(("s", 0))),
        applied("s/2", ModuleKind::Error, Some(("s", 1))),
    ];
    r.record(&both);
    let mut rack = event(2, "/a", Some(503), 1.0);
    rack.applied = vec![applied("down", ModuleKind::Error, None)];
    r.record(&rack);
    let report = report(&r);
    assert_eq!(report.totals.scenario_fired, 1);
    assert_eq!(report.totals.disturbed, 2);
}

#[test]
fn a_body_that_ends_in_a_later_pass_counts_for_its_own() {
    use PlaybackState::Playing;
    let r = Recorder::starting_at(START);
    r.playback(&playback(Playing, 0, &[0], 0));
    let mut slow = event(1, "/feed", Some(200), 1.0);
    slow.started_at_ms = START + 10;
    slow.body = Some(body(BodyState::Streaming, 0.0));
    slow.applied = vec![applied(
        "preset:subway-tunnel/1",
        ModuleKind::Latency,
        Some(("preset:subway-tunnel", 0)),
    )];
    r.record(&slow);
    r.playback(&playback(Playing, 1, &[], 60_000));
    r.playback(&playback(Playing, 1, &[0], 90_000));
    let mut ended = slow.clone();
    ended.body = Some(body(BodyState::Complete, 95_000.0));
    r.finish(&ended);
    let fired: Vec<_> = report(&r)
        .timeline
        .iter()
        .map(|s| (s.pass, s.fired))
        .collect();
    assert_eq!(fired, [(0, 1), (1, 0)]);
}
