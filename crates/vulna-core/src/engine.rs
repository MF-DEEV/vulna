//! Decides, once per request, which rules fire and what they do.

use std::{
    fmt,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use arc_swap::{ArcSwap, ArcSwapOption};
use bytes::Bytes;
use http::{Request, StatusCode};
use rand::{Rng, RngExt, SeedableRng, rngs::StdRng};
use tokio::sync::watch;

use crate::{
    bandwidth::Link,
    capture::{CaptureSettings, CaptureUsage, DEFAULT_MAX_BODY_BYTES, MAX_BODY_BYTES},
    event::AppliedModule,
    mutate::Mutation,
    rule::{self, CompiledModule, DropMode, ModuleKind, Percent, Rule, RuleSet},
    scenario::ScenarioSource,
};

/// The concrete effect of a fired rule, with randomness already resolved.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Delay(Duration),
    Replace {
        status: StatusCode,
        body: Bytes,
    },
    /// Break the connection.
    Drop {
        mode: DropMode,
        after_bytes: Option<u64>,
    },
    /// Answer `status` once `after` has passed since the request arrived.
    Timeout {
        after: Duration,
        status: StatusCode,
    },
    /// Pace bodies through `link` and add its round trip.
    Bandwidth {
        link: Arc<Link>,
        label: Arc<str>,
    },
    /// Reset the connection without calling the upstream.
    Offline,
    /// Corrupt a JSON body, changing about `rate` (0.0..=1.0) of its values,
    /// with randomness from `seed`.
    Mutate {
        mutations: Arc<[Mutation]>,
        rate: f64,
        seed: u64,
    },
}

/// A rule that fired for a request.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub rule_id: Arc<str>,
    pub kind: ModuleKind,
    pub effect: Effect,
    /// The rule as it was when it fired, so it can be described later even if it
    /// is edited or removed.
    pub path: Arc<str>,
    pub method: Option<Arc<str>>,
    pub probability: Percent,
    /// The scenario block that turned the rule on, if it was not the Rack.
    pub source: Option<Arc<ScenarioSource>>,
}

impl Applied {
    /// The rule as it appears in an event, with its provisional tag.
    #[must_use]
    pub fn to_event(&self) -> AppliedModule {
        AppliedModule {
            rule_id: self.rule_id.to_string(),
            module: self.kind,
            tag: self.tag(),
            path: self.path.to_string(),
            method: self.method.as_deref().map(str::to_owned),
            probability: self.probability.get(),
            scenario: self.source.as_deref().cloned(),
        }
    }

    /// Short human-readable label, e.g. `+1200ms` or `500`.
    #[must_use]
    pub fn tag(&self) -> String {
        match &self.effect {
            Effect::Delay(d) => format!("+{}ms", d.as_millis()),
            Effect::Replace { status, .. } => status.as_str().to_owned(),
            Effect::Mutate { .. } => "mutated".to_owned(),
            // The observer replaces these with what actually happened.
            Effect::Drop { mode, .. } => match mode {
                DropMode::BeforeHeaders => "dropped",
                DropMode::MidBody => "cut mid-body",
                DropMode::Hang => "hung",
            }
            .to_owned(),
            Effect::Timeout { after, .. } => format!("timeout {}ms", after.as_millis()),
            Effect::Bandwidth { label, .. } => label.to_string(),
            Effect::Offline => "offline".to_owned(),
        }
    }
}

/// Everything the engine decided for one request. Stored in the request extensions
/// so each disturbance layer can pick up its own effect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decision {
    applied: Vec<Applied>,
    /// Per-body limit when headers and bodies are captured for this request.
    capture: Option<(usize, CaptureUsage)>,
}

impl Decision {
    pub(crate) fn capture(&self) -> Option<&(usize, CaptureUsage)> {
        self.capture.as_ref()
    }

    #[must_use]
    pub fn applied(&self) -> &[Applied] {
        &self.applied
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.applied.is_empty()
    }

    #[must_use]
    pub fn get(&self, kind: ModuleKind) -> Option<&Applied> {
        self.applied.iter().find(|a| a.kind == kind)
    }

    #[must_use]
    pub fn delay(&self) -> Option<Duration> {
        self.applied.iter().find_map(|a| match a.effect {
            Effect::Delay(d) => Some(d),
            _ => None,
        })
    }

    #[must_use]
    pub fn replacement(&self) -> Option<(StatusCode, &Bytes)> {
        self.applied.iter().find_map(|a| match &a.effect {
            Effect::Replace { status, body } => Some((*status, body)),
            _ => None,
        })
    }

    /// The slow link, if a Bandwidth rule fired.
    #[must_use]
    pub fn bandwidth(&self) -> Option<&Arc<Link>> {
        self.applied.iter().find_map(|a| match &a.effect {
            Effect::Bandwidth { link, .. } => Some(link),
            _ => None,
        })
    }

    /// Whether an Offline rule fired.
    #[must_use]
    pub fn offline(&self) -> bool {
        self.applied.iter().any(|a| a.effect == Effect::Offline)
    }

    /// Time added before the response: a Latency delay plus a slow network's
    /// round trip.
    #[must_use]
    pub fn added_latency(&self) -> Duration {
        self.delay().unwrap_or_default()
            + self
                .bandwidth()
                .map_or(Duration::ZERO, |link| link.network().latency)
    }

    /// How to break the connection, if a Drop rule fired.
    #[must_use]
    pub fn drop_mode(&self) -> Option<(DropMode, Option<u64>)> {
        self.applied.iter().find_map(|a| match a.effect {
            Effect::Drop { mode, after_bytes } => Some((mode, after_bytes)),
            _ => None,
        })
    }

    /// When to give up and what to answer, if a Timeout rule fired.
    #[must_use]
    pub fn timeout(&self) -> Option<(Duration, StatusCode)> {
        self.applied.iter().find_map(|a| match a.effect {
            Effect::Timeout { after, status } => Some((after, status)),
            _ => None,
        })
    }

    /// The mutations to apply, how much of the body to change, and the seed.
    #[must_use]
    pub fn mutation(&self) -> Option<(&Arc<[Mutation]>, f64, u64)> {
        self.applied.iter().find_map(|a| match &a.effect {
            Effect::Mutate {
                mutations,
                rate,
                seed,
            } => Some((mutations, *rate, *seed)),
            _ => None,
        })
    }
}

pub(crate) type DynRng = Box<dyn Rng + Send>;

/// The rules of the scenario blocks active right now, each with the block it
/// came from, in precedence order, and the dice they roll. The dice travel
/// with the rules, so a request never rolls one pass's blocks with the next
/// pass's dice.
pub(crate) struct ScenarioRules {
    pub(crate) rules: Vec<(Rule, Arc<ScenarioSource>)>,
    pub(crate) rng: Arc<Mutex<DynRng>>,
}

impl fmt::Debug for ScenarioRules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScenarioRules")
            .field("rules", &self.rules)
            .finish_non_exhaustive()
    }
}

/// Holds the live rule set, the rules of the playing scenario, the ARM switch,
/// the body capture switch and the random sources.
///
/// Rules are evaluated in order, the active scenario blocks first and then the
/// Rack. Each enabled rule that matches rolls its own probability; at most one
/// rule per module kind fires, so a request can be delayed and fail, but is
/// never delayed twice. A Rack rule that an active block references rolls only
/// once, as the block's. Capture does not depend on ARM.
pub struct Engine {
    rules: ArcSwap<RuleSet>,
    scenario: ArcSwapOption<ScenarioRules>,
    seed: Option<u64>,
    armed: AtomicBool,
    capture: AtomicBool,
    max_body_bytes: AtomicUsize,
    capture_usage: CaptureUsage,
    rng: Mutex<DynRng>,
    /// The Offline rule that takes the whole network down right now, if any.
    offline: watch::Sender<Option<AppliedModule>>,
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine")
            .field("rules", &self.rules.load().len())
            .field("armed", &self.is_armed())
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Creates an engine with an explicit random source, for deterministic tests.
    pub fn with_rng(rules: RuleSet, rng: impl Rng + Send + 'static) -> Self {
        Self {
            rules: ArcSwap::from_pointee(rules),
            scenario: ArcSwapOption::empty(),
            seed: None,
            armed: AtomicBool::new(false),
            capture: AtomicBool::new(false),
            max_body_bytes: AtomicUsize::new(DEFAULT_MAX_BODY_BYTES),
            capture_usage: CaptureUsage::default(),
            rng: Mutex::new(Box::new(rng)),
            offline: watch::Sender::new(None),
        }
    }

    /// Creates an engine seeded with `seed`, or from OS entropy when `None`.
    #[must_use]
    pub fn new(rules: RuleSet, seed: Option<u64>) -> Self {
        let rng = seed.map_or_else(rand::make_rng::<StdRng>, StdRng::seed_from_u64);
        Self {
            seed,
            ..Self::with_rng(rules, rng)
        }
    }

    /// The global seed, if one was given.
    #[must_use]
    pub fn seed(&self) -> Option<u64> {
        self.seed
    }

    /// Puts the rules of the active scenario blocks in front of the Rack's,
    /// or takes them away.
    ///
    /// A Bandwidth block keeps the link of the block it replaces, and a block
    /// that runs a Rack rule shares that rule's link, so the requests a rule
    /// slows keep sharing one rate across block boundaries.
    pub(crate) fn set_scenario(&self, rules: Option<ScenarioRules>) {
        let rules = rules.map(|mut new| {
            let mut fresh: Vec<Rule> = new.rules.iter().map(|(r, _)| r.clone()).collect();
            if let Some(old) = self.scenario.load().as_deref() {
                let old: Vec<Rule> = old.rules.iter().map(|(r, _)| r.clone()).collect();
                rule::keep_links(&mut fresh, &old);
            }
            rule::keep_links(&mut fresh, self.rules.load().rules());
            for ((slot, _), kept) in new.rules.iter_mut().zip(fresh) {
                *slot = kept;
            }
            Arc::new(new)
        });
        self.scenario.store(rules);
        self.update_offline();
    }

    #[must_use]
    pub fn is_armed(&self) -> bool {
        self.armed.load(Ordering::Relaxed)
    }

    pub fn set_armed(&self, armed: bool) {
        self.armed.store(armed, Ordering::Relaxed);
        self.update_offline();
    }

    #[must_use]
    pub fn capture(&self) -> CaptureSettings {
        CaptureSettings {
            enabled: self.capture.load(Ordering::Relaxed),
            max_body_bytes: self.max_body_bytes.load(Ordering::Relaxed) as u64,
        }
    }

    /// Turns capture on or off for requests that start from now on.
    pub fn set_capture(&self, enabled: bool) {
        self.capture.store(enabled, Ordering::Relaxed);
    }

    /// Sets the per-body limit, clamped to `1..=`[`MAX_BODY_BYTES`].
    pub fn set_max_body_bytes(&self, bytes: usize) {
        self.max_body_bytes
            .store(bytes.clamp(1, MAX_BODY_BYTES), Ordering::Relaxed);
    }

    /// Bytes kept by the exchanges this engine's requests captured.
    #[must_use]
    pub fn capture_usage(&self) -> &CaptureUsage {
        &self.capture_usage
    }

    #[must_use]
    pub fn rules(&self) -> Arc<RuleSet> {
        self.rules.load_full()
    }

    pub fn replace_rules(&self, mut rules: RuleSet) {
        rules.keep_links(&self.rules.load());
        self.rules.store(Arc::new(rules));
        self.update_offline();
    }

    /// The Offline rule that takes the whole network down: enabled, matching
    /// every request, firing every time, with Vulna armed. While there is one,
    /// connections are reset as soon as they open, and open ones are reset too.
    #[must_use]
    pub fn offline_everywhere(&self) -> Option<AppliedModule> {
        if !self.is_armed() {
            return None;
        }
        let scenario = self.scenario.load();
        let rules = self.rules.load();
        let (rule, source) = candidates(scenario.as_deref(), &rules).find(|(r, _)| {
            r.enabled()
                && r.kind() == ModuleKind::Offline
                && r.matches_everything()
                && r.probability().fraction() >= 1.0
        })?;
        let applied = Applied {
            rule_id: Arc::clone(rule.id()),
            kind: ModuleKind::Offline,
            effect: Effect::Offline,
            path: Arc::clone(rule.path_glob()),
            method: None,
            probability: rule.probability(),
            source: source.cloned(),
        };
        Some(applied.to_event())
    }

    /// Follows [`Engine::offline_everywhere`] as rules and ARM change.
    #[must_use]
    pub fn watch_offline(&self) -> watch::Receiver<Option<AppliedModule>> {
        self.offline.subscribe()
    }

    fn update_offline(&self) {
        // Worked out under the watch's lock: a rule save and an ARM change at
        // the same time must not leave the older answer in place.
        self.offline.send_if_modified(|was| {
            let now = self.offline_everywhere();
            let changed = *was != now;
            *was = now;
            changed
        });
    }

    pub fn decide<B>(&self, req: &Request<B>) -> Decision {
        let capture = self.capture.load(Ordering::Relaxed).then(|| {
            (
                self.max_body_bytes.load(Ordering::Relaxed),
                self.capture_usage.clone(),
            )
        });
        if !self.is_armed() {
            return Decision {
                applied: Vec::new(),
                capture,
            };
        }
        let scenario = self.scenario.load();
        let rules = self.rules.load();
        let mut scenario_rng = scenario
            .as_deref()
            .map(|s| s.rng.lock().unwrap_or_else(PoisonError::into_inner));
        let mut rng = self.rng.lock().unwrap_or_else(PoisonError::into_inner);
        let mut applied: Vec<Applied> = Vec::new();
        for (rule, source) in candidates(scenario.as_deref(), &rules) {
            let rng = match (&mut scenario_rng, source) {
                (Some(scenario_rng), Some(_)) => &mut **scenario_rng,
                _ => &mut *rng,
            };
            roll(rule, source, req, &mut applied, &mut **rng);
        }

        Decision { applied, capture }
    }
}

/// The rules in evaluation order: the active scenario blocks, then the Rack's
/// rules that no block has taken.
fn candidates<'a>(
    scenario: Option<&'a ScenarioRules>,
    rules: &'a RuleSet,
) -> impl Iterator<Item = (&'a Rule, Option<&'a Arc<ScenarioSource>>)> {
    let blocks = scenario.map(|s| s.rules.as_slice()).unwrap_or_default();
    blocks.iter().map(|(r, s)| (r, Some(s))).chain(
        rules
            .rules()
            .iter()
            .filter(move |rule| !blocks.iter().any(|(r, _)| r.id() == rule.id()))
            .map(|r| (r, None)),
    )
}

/// Rolls `rule` for `req` and adds it to `applied` if it fires. A rule of a
/// kind that already fired is skipped.
fn roll<B>(
    rule: &Rule,
    source: Option<&Arc<ScenarioSource>>,
    req: &Request<B>,
    applied: &mut Vec<Applied>,
    rng: &mut (impl Rng + ?Sized),
) {
    if !rule.enabled() || applied.iter().any(|a| a.kind == rule.kind()) || !rule.matches(req) {
        return;
    }
    let p = rule.probability().fraction();
    let fires = p >= 1.0 || (p > 0.0 && rng.random::<f64>() < p);
    if !fires {
        return;
    }
    let effect = match rule.module() {
        CompiledModule::Latency { delay, jitter } => Effect::Delay(jittered(*delay, *jitter, rng)),
        CompiledModule::Error { status, body } => Effect::Replace {
            status: *status,
            body: Bytes::copy_from_slice(body.as_bytes()),
        },
        &CompiledModule::Drop { mode, after_bytes } => Effect::Drop { mode, after_bytes },
        &CompiledModule::Timeout { after, status } => Effect::Timeout { after, status },
        CompiledModule::Bandwidth { link, label } => Effect::Bandwidth {
            link: Arc::clone(link),
            label: Arc::clone(label),
        },
        CompiledModule::Offline => Effect::Offline,
        CompiledModule::Mutate {
            mutations,
            rate,
            seed,
        } => Effect::Mutate {
            mutations: Arc::clone(mutations),
            rate: rate.fraction(),
            seed: seed.unwrap_or_else(|| rng.random()),
        },
    };
    applied.push(Applied {
        rule_id: Arc::clone(rule.id()),
        kind: rule.kind(),
        effect,
        path: Arc::clone(rule.path_glob()),
        method: rule.method_name().cloned(),
        probability: rule.probability(),
        source: source.cloned(),
    });
}

/// `delay ± jitter`, uniformly distributed and clamped at zero.
fn jittered(delay: Duration, jitter: Duration, rng: &mut (impl Rng + ?Sized)) -> Duration {
    if jitter.is_zero() {
        return delay;
    }
    let jitter_ms = i64::try_from(jitter.as_millis()).unwrap_or(i64::MAX);
    let offset = rng.random_range(-jitter_ms..=jitter_ms);
    if offset >= 0 {
        delay.saturating_add(Duration::from_millis(offset.unsigned_abs()))
    } else {
        delay.saturating_sub(Duration::from_millis(offset.unsigned_abs()))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::rule::{Module, Percent, RuleConfig};

    fn latency(id: &str, path: &str, delay_ms: u64, jitter_ms: u64, p: f64) -> RuleConfig {
        RuleConfig {
            id: id.into(),
            enabled: true,
            method: None,
            path: path.into(),
            header: None,
            probability: Percent::new(p).unwrap(),
            module: Module::Latency {
                delay_ms,
                jitter_ms,
            },
        }
    }

    fn error(id: &str, path: &str, status: u16, p: f64) -> RuleConfig {
        RuleConfig {
            module: Module::Error { status, body: None },
            ..latency(id, path, 0, 0, p)
        }
    }

    fn get(path: &str) -> Request<()> {
        Request::get(path).body(()).unwrap()
    }

    fn armed(rules: Vec<RuleConfig>, seed: u64) -> Engine {
        let engine = Engine::new(RuleSet::new(rules).unwrap(), Some(seed));
        engine.set_armed(true);
        engine
    }

    #[test]
    fn safe_engine_never_fires() {
        let engine = Engine::new(
            RuleSet::new(vec![error("e", "**", 500, 100.0)]).unwrap(),
            Some(1),
        );
        assert!(engine.decide(&get("/")).is_empty());
        engine.set_armed(true);
        assert!(!engine.decide(&get("/")).is_empty());
    }

    #[test]
    fn probability_bounds_are_exact() {
        let always = armed(vec![error("e", "**", 500, 100.0)], 7);
        let never = armed(vec![error("e", "**", 500, 0.0)], 7);
        for _ in 0..1000 {
            assert!(always.decide(&get("/")).replacement().is_some());
            assert!(never.decide(&get("/")).is_empty());
        }
    }

    #[test]
    fn same_seed_gives_same_decisions() {
        let rules = || {
            vec![
                latency("l", "**", 100, 50, 50.0),
                error("e", "**", 503, 30.0),
            ]
        };
        let a = armed(rules(), 42);
        let b = armed(rules(), 42);
        let run = |e: &Engine| (0..200).map(|_| e.decide(&get("/x"))).collect::<Vec<_>>();
        assert_eq!(run(&a), run(&b));
    }

    #[test]
    fn fire_rate_follows_probability() {
        let engine = armed(vec![error("e", "**", 500, 30.0)], 1234);
        let n = 20_000;
        let fired = (0..n)
            .filter(|_| !engine.decide(&get("/")).is_empty())
            .count();
        #[allow(clippy::cast_precision_loss)]
        let rate = fired as f64 / f64::from(n);
        assert!((rate - 0.30).abs() < 0.02, "rate {rate}");
    }

    #[test]
    fn one_rule_per_module_kind_and_kinds_combine() {
        let engine = armed(
            vec![
                latency("slow", "/api/**", 1000, 0, 100.0),
                latency("slower", "**", 5000, 0, 100.0),
                error("boom", "**", 502, 100.0),
            ],
            3,
        );
        let d = engine.decide(&get("/api/feed"));
        assert_eq!(d.applied().len(), 2);
        assert_eq!(&*d.get(ModuleKind::Latency).unwrap().rule_id, "slow");
        assert_eq!(d.delay(), Some(Duration::from_secs(1)));
        assert_eq!(d.replacement().unwrap().0, StatusCode::BAD_GATEWAY);

        let d = engine.decide(&get("/health"));
        assert_eq!(&*d.get(ModuleKind::Latency).unwrap().rule_id, "slower");
    }

    #[test]
    fn disabled_rules_are_skipped() {
        let mut cfg = error("e", "**", 500, 100.0);
        cfg.enabled = false;
        assert!(armed(vec![cfg], 0).decide(&get("/")).is_empty());
    }

    #[test]
    fn rules_can_be_swapped_live() {
        let engine = armed(vec![], 0);
        assert!(engine.decide(&get("/")).is_empty());
        engine.replace_rules(RuleSet::new(vec![error("e", "**", 429, 100.0)]).unwrap());
        assert_eq!(
            engine.decide(&get("/")).applied()[0].tag(),
            "429".to_owned()
        );
    }

    #[test]
    fn applied_rules_carry_a_snapshot() {
        let mut cfg = error("orders", "/api/orders/**", 503, 100.0);
        cfg.method = Some("post".into());
        let engine = armed(vec![cfg], 0);
        let decision = engine.decide(&Request::post("/api/orders/7").body(()).unwrap());
        engine.replace_rules(RuleSet::default());

        let applied = &decision.applied()[0];
        assert_eq!(&*applied.rule_id, "orders");
        assert_eq!(&*applied.path, "/api/orders/**");
        assert_eq!(applied.method.as_deref(), Some("POST"));
        assert_eq!(applied.probability, Percent::ALWAYS);
    }

    #[test]
    fn only_a_sure_catch_all_offline_rule_takes_the_network_down() {
        let offline = |id: &str, path: &str, p: f64| RuleConfig {
            module: Module::Offline,
            ..latency(id, path, 0, 0, p)
        };
        let engine = armed(vec![offline("narrow", "/api/**", 100.0)], 1);
        assert!(engine.offline_everywhere().is_none());
        assert!(engine.decide(&get("/api/x")).offline());
        // At lower odds each request rolls; connections are left alone.
        assert!(
            armed(vec![offline("flaky", "**", 50.0)], 1)
                .offline_everywhere()
                .is_none()
        );

        let engine = armed(vec![offline("all", "**", 100.0)], 1);
        let mut watch = engine.watch_offline();
        assert_eq!(watch.borrow_and_update().as_ref().unwrap().rule_id, "all");
        assert_eq!(engine.offline_everywhere().unwrap().tag, "offline");
        engine.set_armed(false);
        assert!(engine.offline_everywhere().is_none());
        assert!(watch.has_changed().unwrap());
        assert!(watch.borrow_and_update().is_none());

        let mut off = offline("all", "**", 100.0);
        off.enabled = false;
        engine.replace_rules(RuleSet::new(vec![off]).unwrap());
        engine.set_armed(true);
        assert!(!watch.has_changed().unwrap());
        engine.replace_rules(RuleSet::new(vec![offline("all", "**", 100.0)]).unwrap());
        assert!(watch.borrow_and_update().is_some());
    }

    #[test]
    fn a_rule_save_racing_a_disarm_leaves_the_network_up() {
        let offline = RuleConfig {
            module: Module::Offline,
            ..latency("all", "**", 0, 0, 100.0)
        };
        for _ in 0..5_000 {
            let engine = Arc::new(armed(vec![], 1));
            let watch = engine.watch_offline();
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let save = {
                let (engine, barrier) = (Arc::clone(&engine), Arc::clone(&barrier));
                let rules = RuleSet::new(vec![offline.clone()]).unwrap();
                std::thread::spawn(move || {
                    barrier.wait();
                    engine.replace_rules(rules);
                })
            };
            barrier.wait();
            engine.set_armed(false);
            save.join().unwrap();
            assert_eq!(*watch.borrow(), engine.offline_everywhere());
        }
    }

    #[test]
    fn an_unrelated_edit_keeps_bandwidth_links() {
        let net = |id: &str, kbps: u64| RuleConfig {
            module: Module::Bandwidth {
                profile: crate::rule::NetworkProfile::Custom,
                down_kbps: Some(kbps),
                up_kbps: None,
                latency_ms: None,
            },
            ..latency(id, "**", 0, 0, 100.0)
        };
        let link = |engine: &Engine| Arc::clone(engine.decide(&get("/x")).bandwidth().unwrap());
        let engine = armed(vec![net("slow", 800)], 1);
        let before = link(&engine);
        engine.replace_rules(
            RuleSet::new(vec![
                net("slow", 800),
                latency("other", "/zzz", 5, 0, 100.0),
            ])
            .unwrap(),
        );
        assert!(Arc::ptr_eq(&before, &link(&engine)));
        // A new rate is a new link.
        engine.replace_rules(RuleSet::new(vec![net("slow", 400)]).unwrap());
        assert!(!Arc::ptr_eq(&before, &link(&engine)));
    }

    proptest! {
        #[test]
        fn jitter_stays_within_bounds(delay in 0u64..10_000, jitter in 0u64..10_000, seed: u64) {
            let mut rng = StdRng::seed_from_u64(seed);
            let d = jittered(Duration::from_millis(delay), Duration::from_millis(jitter), &mut rng);
            let ms = u64::try_from(d.as_millis()).unwrap();
            prop_assert!(ms >= delay.saturating_sub(jitter));
            prop_assert!(ms <= delay + jitter);
        }
    }
}
