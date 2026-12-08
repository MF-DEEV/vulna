//! Decides, once per request, which rules fire and what they do.

use std::{
    fmt,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use arc_swap::ArcSwap;
use bytes::Bytes;
use http::{Request, StatusCode};
use rand::{Rng, RngExt, SeedableRng, rngs::StdRng};

use crate::rule::{CompiledModule, ModuleKind, Percent, RuleSet};

/// The concrete effect of a fired rule, with randomness already resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Delay(Duration),
    Replace { status: StatusCode, body: Bytes },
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
}

impl Applied {
    /// Short human-readable label, e.g. `+1200ms` or `500`.
    #[must_use]
    pub fn tag(&self) -> String {
        match &self.effect {
            Effect::Delay(d) => format!("+{}ms", d.as_millis()),
            Effect::Replace { status, .. } => status.as_str().to_owned(),
        }
    }
}

/// Everything the engine decided for one request. Stored in the request extensions
/// so each disturbance layer can pick up its own effect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decision {
    applied: Vec<Applied>,
}

impl Decision {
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
            Effect::Replace { .. } => None,
        })
    }

    #[must_use]
    pub fn replacement(&self) -> Option<(StatusCode, &Bytes)> {
        self.applied.iter().find_map(|a| match &a.effect {
            Effect::Replace { status, body } => Some((*status, body)),
            Effect::Delay(_) => None,
        })
    }
}

type DynRng = Box<dyn Rng + Send>;

/// Holds the live rule set, the ARM switch and the random source.
///
/// Rules are evaluated in order. Each enabled rule that matches rolls its own
/// probability; at most one rule per module kind fires, so a request can be delayed
/// and fail, but is never delayed twice.
pub struct Engine {
    rules: ArcSwap<RuleSet>,
    armed: AtomicBool,
    rng: Mutex<DynRng>,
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
            armed: AtomicBool::new(false),
            rng: Mutex::new(Box::new(rng)),
        }
    }

    /// Creates an engine seeded with `seed`, or from OS entropy when `None`.
    #[must_use]
    pub fn new(rules: RuleSet, seed: Option<u64>) -> Self {
        let rng = seed.map_or_else(rand::make_rng::<StdRng>, StdRng::seed_from_u64);
        Self::with_rng(rules, rng)
    }

    #[must_use]
    pub fn is_armed(&self) -> bool {
        self.armed.load(Ordering::Relaxed)
    }

    pub fn set_armed(&self, armed: bool) {
        self.armed.store(armed, Ordering::Relaxed);
    }

    #[must_use]
    pub fn rules(&self) -> Arc<RuleSet> {
        self.rules.load_full()
    }

    pub fn replace_rules(&self, rules: RuleSet) {
        self.rules.store(Arc::new(rules));
    }

    pub fn decide<B>(&self, req: &Request<B>) -> Decision {
        if !self.is_armed() {
            return Decision::default();
        }
        let rules = self.rules.load();
        let mut applied: Vec<Applied> = Vec::new();
        let mut rng = self.rng.lock().unwrap_or_else(PoisonError::into_inner);

        for rule in rules.rules() {
            if !rule.enabled()
                || applied.iter().any(|a| a.kind == rule.kind())
                || !rule.matches(req)
            {
                continue;
            }
            let p = rule.probability().fraction();
            let fires = p >= 1.0 || (p > 0.0 && rng.random::<f64>() < p);
            if !fires {
                continue;
            }
            let effect = match rule.module() {
                CompiledModule::Latency { delay, jitter } => {
                    Effect::Delay(jittered(*delay, *jitter, &mut **rng))
                }
                CompiledModule::Error { status, body } => Effect::Replace {
                    status: *status,
                    body: Bytes::copy_from_slice(body.as_bytes()),
                },
            };
            applied.push(Applied {
                rule_id: Arc::clone(rule.id()),
                kind: rule.kind(),
                effect,
                path: Arc::clone(rule.path_glob()),
                method: rule.method_name().cloned(),
                probability: rule.probability(),
            });
        }

        Decision { applied }
    }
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
