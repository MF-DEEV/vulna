use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use http::Request;
use proptest::prelude::*;

use super::*;
use crate::{Config, ConfigError, Engine, ModuleKind};

fn parse(toml_src: &str) -> Result<Config, ConfigError> {
    Config::from_toml(toml_src)
}

fn scenario(toml_src: &str) -> ScenarioConfig {
    parse(toml_src).unwrap().scenarios.remove(0)
}

const TUNNEL: &str = r#"
[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
status = 500
enabled = false

[[scenario]]
id = "tunnel"
name = "Tunnel"
loop = true

[[scenario.block]]
name = "dark"
track = "network"
start_ms = 1000
duration_ms = 500
module = "offline"

[[scenario.block]]
track = "network"
start_ms = 1500
duration_ms = 1000
module = "latency"
delay_ms = 200
path = "/api/**"

[[scenario.block]]
track = "api"
start_ms = 0
duration_ms = 2000
rules = ["orders-500"]
"#;

#[test]
fn parses_inline_and_referencing_blocks() {
    let config = parse(TUNNEL).unwrap();
    let s = &config.scenarios[0];
    assert_eq!(s.label(), "Tunnel");
    assert!(s.looping);
    assert_eq!(s.length_ms(), 2500);
    assert_eq!(s.blocks.len(), 3);
    let BlockAction::Inline(dark) = &s.blocks[0].action else {
        panic!("inline block expected");
    };
    assert_eq!(dark.module, Module::Offline);
    assert_eq!(dark.path, "**");
    assert_eq!(dark.probability, Percent::ALWAYS);
    let BlockAction::Inline(slow) = &s.blocks[1].action else {
        panic!("inline block expected");
    };
    assert_eq!(
        slow.module,
        Module::Latency {
            delay_ms: 200,
            jitter_ms: 0
        }
    );
    assert_eq!(
        s.blocks[2].action,
        BlockAction::Rules {
            rules: vec!["orders-500".into()]
        }
    );
}

#[test]
fn round_trips_through_toml_and_json() {
    let config = parse(TUNNEL).unwrap();
    let written = toml::to_string(&config).unwrap();
    assert!(written.contains("[[scenario.block]]"), "{written}");
    assert_eq!(parse(&written).unwrap(), config);

    let json = serde_json::to_string(&config.scenarios).unwrap();
    let back: Vec<ScenarioConfig> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, config.scenarios);
    assert!(json.contains(r#""loop":true"#), "{json}");
    assert!(json.contains(r#""block":["#), "{json}");
}

#[test]
fn block_keys_are_strict() {
    let block = |body: &str| {
        let src = format!(
            "[[scenario]]\nid = \"s\"\n[[scenario.block]]\ntrack = \"api\"\nstart_ms = 0\nduration_ms = 10\n{body}"
        );
        parse(&src).map(|_| ()).map_err(|e| e.to_string())
    };
    assert!(block("module = \"offline\"\n").is_ok());
    assert!(
        block("")
            .unwrap_err()
            .contains("block: needs `module` or `rules`")
    );
    assert!(
        block("module = \"latency\"\n")
            .unwrap_err()
            .contains("`delay_ms` is required for latency blocks")
    );
    assert!(
        block("module = \"offline\"\nstatus = 500\n")
            .unwrap_err()
            .contains("`status` does not apply to offline blocks")
    );
    assert!(
        block("name = \"x\"\nmodule = \"offline\"\nrules = [\"a\"]\n")
            .unwrap_err()
            .contains("block `x`: `rules` and `module` don't go together")
    );
    assert!(
        block("rules = [\"a\"]\npath = \"/x\"\n")
            .unwrap_err()
            .contains("`path` does not apply to a block that references rules")
    );
    assert!(
        block("rules = [\"a\"]\ndelay_ms = 4\n")
            .unwrap_err()
            .contains("`delay_ms` does not apply to a block that references rules")
    );
    assert!(block("module = \"offline\"\nstart = 4\n").is_err());
    assert!(
        parse("[[scenario]]\nid = \"s\"\nloops = true\n")
            .unwrap_err()
            .to_string()
            .contains("loops")
    );
}

#[test]
#[allow(clippy::too_many_lines)] // one check per field
fn validation_names_the_field() {
    let check = |src: &str| match parse(src) {
        Err(ConfigError::Scenario(e)) => e.to_string(),
        other => panic!("expected a scenario error, got {other:?}"),
    };
    let head = "[[scenario]]\nid = \"s\"\n";
    let block = |track: &str, start: u64, duration: u64, rest: &str| {
        format!(
            "[[scenario.block]]\ntrack = \"{track}\"\nstart_ms = {start}\nduration_ms = {duration}\n{rest}\n"
        )
    };
    let offline = "module = \"offline\"";

    assert_eq!(
        check(&format!("{head}{}", block("network", 0, 0, offline))),
        "scenario `s`, block 1: `duration_ms` must be within 1..=86400000, got 0"
    );
    assert_eq!(
        check(&format!(
            "{head}{}",
            block("network", 86_400_000, 1, offline)
        )),
        "scenario `s`, block 1: the block ends at 86400001, past the 86400000 ms limit"
    );
    assert_eq!(
        check(&format!(
            "{head}{}{}",
            block("network", 0, 100, offline),
            block("network", 99, 10, offline)
        )),
        "scenario `s`: blocks 1 and 2 overlap on the network track"
    );
    // Touching blocks and other tracks are fine.
    assert!(
        parse(&format!(
            "{head}{}{}{}",
            block("network", 0, 100, offline),
            block("network", 100, 10, offline),
            block("api", 50, 10, offline)
        ))
        .is_ok()
    );
    assert_eq!(
        check(&format!(
            "{head}{}",
            block("api", 0, 10, "module = \"error\"\nstatus = 302")
        )),
        "scenario `s`, block 1: status must be within 400..=599, got 302"
    );
    assert_eq!(
        check(&format!(
            "{head}{}",
            block(
                "api",
                0,
                10,
                "module = \"latency\"\ndelay_ms = 5\npath = \"api\""
            )
        )),
        "scenario `s`, block 1: invalid path glob `api`: must start with `/`, `*` or `{`"
    );
    assert_eq!(
        check(&format!(
            "{head}{}",
            block("api", 0, 10, "rules = [\"nope\"]")
        )),
        "scenario `s`, block 1: there is no rule `nope`"
    );
    assert_eq!(
        check(&format!("{head}{}", block("api", 0, 10, "rules = []"))),
        "scenario `s`, block 1: `rules` must list at least one rule"
    );
    assert_eq!(
        check(&format!(
            "{head}length_ms = 5\n{}",
            block("api", 0, 10, offline)
        )),
        "scenario `s`: `length_ms` is 5, but the last block ends at 10"
    );
    assert_eq!(
        check(&format!("{head}seed = 9007199254740992\n")),
        "scenario `s`: `seed` must be at most 9007199254740991, got 9007199254740992"
    );
    assert_eq!(
        check(&format!("{head}name = \"  \"\n")),
        "scenario `s`: `name` must not be blank"
    );
    // Joiners alone show nothing; between emoji they are fine.
    assert_eq!(
        check(&format!("{head}name = \"\u{200d} \u{200c}\"\n")),
        "scenario `s`: `name` must not be blank"
    );
    assert_eq!(
        check(&format!("{head}name = \"Bad\u{200b}ride\"\n")),
        "scenario `s`: `name` must not contain invisible characters (U+200B)"
    );
    assert_eq!(
        check(&format!("{head}name = \"\u{202e}edir\"\n")),
        "scenario `s`: `name` must not contain invisible characters (U+202E)"
    );
    assert_eq!(
        check("[[scenario]]\nid = \"preset:mine\"\n"),
        "scenario id `preset:mine` may not start with `preset:`, which is kept for the presets"
    );
    assert_eq!(
        check("[[scenario]]\nid = \"a b\"\n"),
        "scenario id `a b` may only use letters, digits, `-`, `_`, `.` and `:` (at most 64)"
    );
    assert_eq!(
        check("[[scenario]]\nid = \"a\"\n[[scenario]]\nid = \"a\"\n"),
        "duplicate scenario id `a`"
    );
    // An empty scenario is allowed; it just has nothing to play.
    assert_eq!(scenario("[[scenario]]\nid = \"empty\"\n").length_ms(), 0);
}

#[test]
fn errors_name_the_field_and_block() {
    let located = |src: &str| match parse(src) {
        Err(ConfigError::Scenario(e)) => (e.field(), e.block()),
        other => panic!("expected a scenario error, got {other:?}"),
    };
    let head = "[[scenario]]\nid = \"s\"\n";
    let block = |rest: &str| {
        format!("[[scenario.block]]\ntrack = \"api\"\nstart_ms = 0\nduration_ms = 10\n{rest}\n")
    };
    let ok = block("module = \"offline\"");
    assert_eq!(
        located(&format!(
            "{head}{ok}{}",
            block("module = \"error\"\nstatus = 200")
                .replace("track = \"api\"", "track = \"data\"")
        )),
        (Some("status"), Some(1))
    );
    assert_eq!(
        located(&format!(
            "{head}{ok}{}",
            block("module = \"latency\"\ndelay_ms = 5\nmethod = \"G T\"")
                .replace("track = \"api\"", "track = \"data\"")
        )),
        (Some("method"), Some(1))
    );
    assert_eq!(
        located(&format!("{head}{ok}{ok}")),
        (Some("start_ms"), Some(1))
    );
    assert_eq!(
        located(&format!("{head}{}", block("rules = [\"x\"]"))),
        (Some("rules"), Some(0))
    );
    assert_eq!(
        located(&format!("{head}seed = 9007199254740992\n")),
        (Some("seed"), None)
    );
    assert_eq!(located("[[scenario]]\nid = \"\"\n"), (Some("id"), None));
}

#[test]
fn presets_are_valid_and_reserved() {
    let ids: Vec<&str> = presets::all().iter().map(|s| s.id.as_str()).collect();
    for wanted in [
        "preset:subway-tunnel",
        "preset:black-friday",
        "preset:bad-deploy",
    ] {
        assert!(ids.contains(&wanted), "{ids:?}");
    }
    for preset in presets::all() {
        assert!(preset.is_preset());
        preset.validate(&RuleSet::default()).unwrap();
        assert!(preset.length_ms() > 0, "{}", preset.id);
        assert!(preset.name.is_some() && preset.description.is_some());
    }
    let subway = presets::get("preset:subway-tunnel").unwrap();
    assert_eq!(subway.length_ms(), 60_000);
    assert_eq!(subway.active_at(29_999), Vec::<usize>::new());
    assert_eq!(subway.active_at(30_000), [0]);
    assert_eq!(subway.active_at(40_000), [1]);
}

#[test]
fn active_blocks_come_in_track_order() {
    let s = scenario(&TUNNEL.replace("track = \"api\"", "track = \"data\""));
    // Block 3 (data) is listed last but block 2 (network) still comes first.
    assert_eq!(s.active_at(1600), [1, 2]);
    let s = scenario(TUNNEL);
    assert_eq!(s.active_at(0), [2]);
    assert_eq!(s.active_at(1000), [0, 2]);
    assert_eq!(s.active_at(2000), [1]);
    assert_eq!(s.active_at(2500), Vec::<usize>::new());
    assert_eq!(s.next_change_after(0), Some(1000));
    assert_eq!(s.next_change_after(1000), Some(1500));
    assert_eq!(s.next_change_after(1999), Some(2000));
    assert_eq!(s.next_change_after(2000), Some(2500));
    assert_eq!(s.next_change_after(2500), None);
}

fn arb_scenario() -> impl Strategy<Value = ScenarioConfig> {
    let block = (0usize..3, 0u64..5_000, 1u64..3_000).prop_map(|(track, start_ms, duration_ms)| {
        BlockConfig {
            name: None,
            track: Track::ALL[track],
            start_ms,
            duration_ms,
            action: BlockAction::Inline(Disturbance {
                method: None,
                path: "**".into(),
                header: None,
                probability: Percent::ALWAYS,
                module: Module::Offline,
            }),
        }
    });
    (
        prop::collection::vec(block, 0..8),
        prop::option::of(0u64..12_000),
    )
        .prop_map(|(blocks, extra)| {
            let mut s = ScenarioConfig {
                id: "p".into(),
                name: None,
                description: None,
                looping: false,
                length_ms: None,
                seed: None,
                blocks,
            };
            s.length_ms = extra.map(|extra| s.end_ms() + extra).filter(|l| *l > 0);
            s
        })
}

proptest! {
    #[test]
    fn active_at_matches_the_block_spans(s in arb_scenario(), t in 0u64..20_000) {
        let active = s.active_at(t);
        for (i, b) in s.blocks.iter().enumerate() {
            prop_assert_eq!(active.contains(&i), b.start_ms <= t && t < b.start_ms + b.duration_ms);
        }
        prop_assert!(active.windows(2).all(|w| s.blocks[w[0]].track <= s.blocks[w[1]].track));
    }

    /// Nothing changes strictly between a position and the next change, and
    /// something does change at it (or the pass ends there).
    #[test]
    fn next_change_is_the_first_change(s in arb_scenario(), t in 0u64..20_000) {
        let length = s.length_ms();
        match s.next_change_after(t) {
            None => prop_assert!(t >= length),
            Some(next) => {
                prop_assert!(t < next && next <= length);
                let here = s.active_at(t);
                for u in t..next {
                    prop_assert_eq!(&s.active_at(u), &here);
                }
                prop_assert!(next == length || s.active_at(next) != here);
            }
        }
    }
}

// The player, on tokio's paused clock: boundaries land exactly on time.

fn get(path: &str) -> Request<()> {
    Request::get(path).body(()).unwrap()
}

struct Rig {
    engine: Arc<Engine>,
    player: Arc<Player>,
    heard: Arc<Mutex<Vec<Playback>>>,
}

fn rig(config: &str, seed: Option<u64>) -> (Rig, Config) {
    let config = parse(config).unwrap();
    let engine = Arc::new(Engine::new(config.rule_set().unwrap(), seed));
    engine.set_armed(true);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let player = Player::new(Arc::clone(&engine), {
        let heard = Arc::clone(&heard);
        move |p: &Playback| heard.lock().unwrap().push(p.clone())
    });
    tokio::spawn(Arc::clone(&player).run(std::future::pending()));
    (
        Rig {
            engine,
            player,
            heard,
        },
        config,
    )
}

fn quiet() -> Vec<(ModuleKind, String)> {
    Vec::new()
}

impl Rig {
    fn kinds(&self, path: &str) -> Vec<(ModuleKind, String)> {
        self.engine
            .decide(&get(path))
            .applied()
            .iter()
            .map(|a| (a.kind, a.rule_id.to_string()))
            .collect()
    }
}

async fn advance_to(ms: u64, start: tokio::time::Instant) {
    tokio::time::sleep_until(start + Duration::from_millis(ms)).await;
    // Let the driver run.
    for _ in 0..4 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn plays_blocks_at_their_times_and_loops() {
    let (rig, config) = rig(TUNNEL, Some(1));
    let start = tokio::time::Instant::now();
    let playback = rig
        .player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    assert_eq!(playback.state, PlaybackState::Playing);
    assert_eq!(playback.active, [2]);
    assert_eq!(playback.length_ms, 2500);
    assert!(playback.looping);

    // The referenced rule fires though it is off in the Rack.
    assert_eq!(
        rig.kinds("/api/orders/1"),
        [(ModuleKind::Error, "orders-500".into())]
    );
    assert_eq!(rig.kinds("/other"), quiet());

    advance_to(999, start).await;
    assert!(rig.engine.offline_everywhere().is_none());
    advance_to(1000, start).await;
    let offline = rig.engine.offline_everywhere().unwrap();
    assert_eq!(offline.rule_id, "tunnel/1");
    let source = offline.scenario.unwrap();
    assert_eq!(source.scenario, "tunnel");
    assert_eq!(source.block, 0);
    assert_eq!(source.name.as_deref(), Some("dark"));

    advance_to(1500, start).await;
    assert!(rig.engine.offline_everywhere().is_none());
    assert_eq!(
        rig.kinds("/api/orders/1"),
        [
            (ModuleKind::Latency, "tunnel/2".into()),
            (ModuleKind::Error, "orders-500".into())
        ]
    );
    advance_to(2000, start).await;
    assert_eq!(
        rig.kinds("/api/orders/1"),
        [(ModuleKind::Latency, "tunnel/2".into())]
    );
    // Loops: the second pass starts at 2500.
    advance_to(2500, start).await;
    let playback = rig.player.playback();
    assert_eq!(playback.iteration, 1);
    assert_eq!(playback.position_ms, 0);
    assert_eq!(playback.active, [2]);
    advance_to(3500, start).await;
    assert!(rig.engine.offline_everywhere().is_some());

    // Every boundary was announced.
    let heard = rig.heard.lock().unwrap();
    let actives: Vec<Vec<u32>> = heard.iter().map(|p| p.active.clone()).collect();
    assert!(
        actives
            .windows(5)
            .any(|w| w == [vec![2], vec![0, 2], vec![1, 2], vec![1], vec![2]]),
        "{actives:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn stops_at_the_end_without_loop() {
    let (rig, config) = rig(TUNNEL, Some(1));
    let start = tokio::time::Instant::now();
    rig.player
        .start(config.scenarios[0].clone(), Some(2400), Some(false))
        .unwrap();
    assert_eq!(rig.kinds("/api/x").len(), 1);
    advance_to(100, start).await;
    let playback = rig.player.playback();
    assert_eq!(playback.state, PlaybackState::Stopped);
    assert_eq!(playback.scenario, None);
    assert_eq!(rig.kinds("/api/x"), quiet());
    assert_eq!(
        rig.heard.lock().unwrap().last().unwrap().state,
        PlaybackState::Stopped
    );
}

#[tokio::test(start_paused = true)]
async fn pause_holds_the_blocks_and_seek_moves_them() {
    let (rig, config) = rig(TUNNEL, Some(1));
    let start = tokio::time::Instant::now();
    rig.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    advance_to(1200, start).await;
    let paused = rig.player.pause().unwrap();
    assert_eq!(paused.state, PlaybackState::Paused);
    assert_eq!(paused.position_ms, 1200);
    advance_to(60_000, start).await;
    let playback = rig.player.playback();
    assert_eq!(playback.position_ms, 1200);
    assert!(
        rig.engine.offline_everywhere().is_some(),
        "held while paused"
    );

    let moved = rig.player.seek(1600).unwrap();
    assert_eq!(moved.state, PlaybackState::Paused);
    assert_eq!(moved.active, [1, 2]);
    assert!(rig.engine.offline_everywhere().is_none());

    let resumed = rig.player.resume().unwrap();
    assert_eq!(resumed.state, PlaybackState::Playing);
    advance_to(60_400, start).await;
    assert_eq!(rig.player.playback().position_ms, 2000);
    assert_eq!(rig.player.playback().active, [1]);

    assert_eq!(
        rig.player.seek(2500),
        Err(PlayerError::OutOfRange {
            at_ms: 2500,
            length_ms: 2500
        })
    );
    let stopped = rig.player.stop();
    assert_eq!(stopped.state, PlaybackState::Stopped);
    assert_eq!(rig.kinds("/api/orders/1"), quiet());
    assert_eq!(rig.player.pause(), Err(PlayerError::NotLoaded));
    assert_eq!(rig.player.seek(0), Err(PlayerError::NotLoaded));
}

#[tokio::test(start_paused = true)]
async fn refuses_an_empty_scenario() {
    let (rig, _) = rig("", None);
    let empty = scenario("[[scenario]]\nid = \"e\"\n");
    assert_eq!(
        rig.player.start(empty, None, None),
        Err(PlayerError::Empty("e".into()))
    );
}

#[tokio::test(start_paused = true)]
async fn scenario_blocks_go_before_the_rack() {
    let src = r#"
[[rule]]
id = "rack-slow"
module = "latency"
delay_ms = 5

[[rule]]
id = "rack-500"
module = "error"
status = 500

[[scenario]]
id = "s"
[[scenario.block]]
track = "network"
start_ms = 0
duration_ms = 1000
module = "latency"
delay_ms = 900
"#;
    let (rig, config) = rig(src, Some(3));
    assert_eq!(
        rig.kinds("/x"),
        [
            (ModuleKind::Latency, "rack-slow".into()),
            (ModuleKind::Error, "rack-500".into())
        ]
    );
    rig.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    // The block wins its kind; the Rack keeps the kinds the block leaves alone.
    let decision = rig.engine.decide(&get("/x"));
    assert_eq!(decision.delay(), Some(Duration::from_millis(900)));
    assert_eq!(
        decision
            .get(ModuleKind::Latency)
            .unwrap()
            .to_event()
            .scenario
            .unwrap()
            .scenario,
        "s"
    );
    assert!(
        decision
            .get(ModuleKind::Error)
            .unwrap()
            .to_event()
            .scenario
            .is_none()
    );
    // SAFE turns the scenario's blocks off too.
    rig.engine.set_armed(false);
    assert!(rig.engine.decide(&get("/x")).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_referenced_rule_rolls_once() {
    let src = r#"
[[rule]]
id = "flaky"
module = "error"
status = 503
probability = 50

[[scenario]]
id = "s"
[[scenario.block]]
track = "api"
start_ms = 0
duration_ms = 1000
rules = ["flaky"]
"#;
    let (rig, config) = rig(src, Some(11));
    rig.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    let n = 4000;
    let fired = (0..n)
        .filter(|_| !rig.engine.decide(&get("/x")).is_empty())
        .count();
    #[allow(clippy::cast_precision_loss)]
    let rate = fired as f64 / f64::from(n);
    // Rolling twice would make it about 75%.
    assert!((rate - 0.5).abs() < 0.04, "rate {rate}");
}

#[tokio::test(start_paused = true)]
async fn a_seeded_scenario_rolls_the_same_every_pass() {
    let src = r#"
[[scenario]]
id = "s"
seed = 99
[[scenario.block]]
track = "api"
start_ms = 0
duration_ms = 1000
module = "error"
status = 503
probability = 50
[[scenario.block]]
track = "network"
start_ms = 0
duration_ms = 1000
module = "latency"
delay_ms = 100
jitter_ms = 90
"#;
    let run = |rig: &Rig| {
        (0..50)
            .map(|_| {
                let d = rig.engine.decide(&get("/x"));
                (d.replacement().map(|(s, _)| s), d.delay())
            })
            .collect::<Vec<_>>()
    };
    // Different global seeds and different Rack history: the scenario's own
    // seed decides.
    let (a, config) = rig(src, Some(1));
    a.player
        .start(config.scenarios[0].clone(), None, Some(true))
        .unwrap();
    let first = run(&a);
    let (b, _) = rig(src, None);
    for _ in 0..7 {
        b.engine.decide(&get("/x"));
    }
    b.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    assert_eq!(run(&b), first);

    // The next pass starts its dice over too, though differently.
    let start = tokio::time::Instant::now();
    advance_to(1000, start).await;
    assert_eq!(a.player.playback().iteration, 1);
    let second = run(&a);
    assert_ne!(second, first);
    a.player.seek(0).unwrap();
    assert_eq!(run(&a), second);
}

#[tokio::test(start_paused = true)]
async fn follows_edits_and_deletions() {
    let (rig, config) = rig(TUNNEL, Some(1));
    let start = tokio::time::Instant::now();
    rig.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    advance_to(1200, start).await;
    assert!(rig.engine.offline_everywhere().is_some());

    // The tunnel becomes a latency block; the playhead stays.
    let mut edited = config.scenarios[0].clone();
    let BlockAction::Inline(dark) = &mut edited.blocks[0].action else {
        unreachable!()
    };
    dark.module = Module::Latency {
        delay_ms: 7,
        jitter_ms: 0,
    };
    rig.player
        .refresh(std::slice::from_ref(&edited), None, false);
    assert!(rig.engine.offline_everywhere().is_none());
    assert_eq!(
        rig.engine.decide(&get("/x")).delay(),
        Some(Duration::from_millis(7))
    );
    assert_eq!(rig.player.playback().position_ms, 1200);

    // Shortened under the playhead, without loop: it ends.
    edited.looping = false;
    edited.blocks.truncate(1);
    edited.blocks[0].start_ms = 0;
    edited.blocks[0].duration_ms = 1000;
    rig.player
        .refresh(std::slice::from_ref(&edited), None, false);
    assert_eq!(rig.player.playback().state, PlaybackState::Stopped);

    rig.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    // A rename keeps it playing under the new id.
    let mut moved = config.scenarios[0].clone();
    moved.id = "moved".into();
    rig.player.refresh(
        std::slice::from_ref(&moved),
        Some(("tunnel", "moved")),
        false,
    );
    assert_eq!(rig.player.playback().scenario.as_deref(), Some("moved"));
    assert_eq!(rig.player.playback().state, PlaybackState::Playing);

    rig.player.refresh(&[], None, false);
    assert_eq!(rig.player.playback().state, PlaybackState::Stopped);
    assert_eq!(rig.kinds("/api/orders/1"), quiet());
}

#[tokio::test(start_paused = true)]
async fn scenario_dice_are_independent_of_the_racks() {
    let src = r#"
[[rule]]
id = "rack-500"
module = "error"
status = 500
probability = 50

[[scenario]]
id = "s"
[[scenario.block]]
track = "network"
start_ms = 0
duration_ms = 1000
module = "latency"
delay_ms = 10
probability = 50
"#;
    // Same global seed for both, and the scenario starts before the Rack has
    // rolled once.
    let (rig, config) = rig(src, Some(42));
    rig.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    let n = 2000;
    let both = (0..n).filter(|_| rig.kinds("/x").len() == 2).count();
    #[allow(clippy::cast_precision_loss)]
    let rate = both as f64 / f64::from(n);
    assert!((rate - 0.25).abs() < 0.04, "both fired on {rate}");
}

#[tokio::test(start_paused = true)]
async fn bandwidth_links_carry_across_blocks_and_the_rack() {
    let src = r#"
[[rule]]
id = "bw"
module = "bandwidth"
profile = "3g"

[[scenario]]
id = "s"
[[scenario.block]]
track = "network"
start_ms = 1000
duration_ms = 1000
rules = ["bw"]
[[scenario.block]]
track = "api"
start_ms = 1500
duration_ms = 100
module = "latency"
delay_ms = 1
"#;
    let (rig, config) = rig(src, Some(1));
    let link = |rig: &Rig| Arc::clone(rig.engine.decide(&get("/x")).bandwidth().unwrap());
    let rack = link(&rig);
    let start = tokio::time::Instant::now();
    rig.player
        .start(config.scenarios[0].clone(), None, None)
        .unwrap();
    advance_to(1000, start).await;
    let in_block = link(&rig);
    assert!(
        Arc::ptr_eq(&rack, &in_block),
        "the block shares the Rack's link"
    );
    // Another block starting reinstalls the set; the link stays.
    advance_to(1500, start).await;
    assert_eq!(rig.player.playback().active, [0, 1]);
    assert!(Arc::ptr_eq(&in_block, &link(&rig)));
}
