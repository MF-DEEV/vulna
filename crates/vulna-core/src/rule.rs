//! Rule definitions (as written in `vulna.toml`) and their compiled form.

use std::{collections::HashSet, fmt, sync::Arc, time::Duration};

use globset::{GlobBuilder, GlobMatcher};

use crate::{bandwidth::Link, mutate::Mutation};
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A probability expressed in percent, `0.0..=100.0`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize, TS)]
#[serde(try_from = "f64", into = "f64")]
#[ts(export)]
pub struct Percent(f64);

impl Percent {
    pub const ALWAYS: Self = Self(100.0);
    pub const NEVER: Self = Self(0.0);

    pub fn new(value: f64) -> Result<Self, RuleError> {
        if (0.0..=100.0).contains(&value) {
            // `-0.0` is stored as `0.0`.
            Ok(Self(value + 0.0))
        } else {
            Err(RuleError::Probability(value))
        }
    }

    #[must_use]
    pub fn get(self) -> f64 {
        self.0
    }

    /// The same probability as a fraction in `0.0..=1.0`.
    #[must_use]
    pub fn fraction(self) -> f64 {
        self.0 / 100.0
    }
}

impl Default for Percent {
    fn default() -> Self {
        Self::ALWAYS
    }
}

impl TryFrom<f64> for Percent {
    type Error = RuleError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Percent> for f64 {
    fn from(value: Percent) -> Self {
        value.0
    }
}

/// Matches a request header by name and, optionally, by exact value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HeaderMatch {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub value: Option<String>,
}

/// What a rule does once it fires.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "module", rename_all = "snake_case")]
#[ts(export)]
pub enum Module {
    /// Holds the response for `delay_ms ± jitter_ms` before passing it on.
    Latency {
        delay_ms: u64,
        #[serde(default)]
        jitter_ms: u64,
    },
    /// Replaces the upstream response with `status` and an optional body.
    Error {
        status: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        body: Option<String>,
    },
    /// Breaks the connection: closes it before the response, cuts the body
    /// halfway (or after `after_bytes`), or holds it open without answering.
    Drop {
        #[serde(default)]
        mode: DropMode,
        /// Body bytes sent before a `mid_body` cut; halfway when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        after_bytes: Option<u64>,
    },
    /// Gives up `after_ms` after the request arrived and answers `status`
    /// (504 by default), whether or not the upstream answered in time.
    Timeout {
        after_ms: u64,
        #[serde(default = "gateway_timeout")]
        status: u16,
    },
    /// Slows the connection to a network profile: bytes in both directions
    /// are paced to its rate, and its round trip is added before the response.
    Bandwidth {
        #[serde(default)]
        profile: NetworkProfile,
        /// Download rate for `custom`, in kilobits per second.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        down_kbps: Option<u64>,
        /// Upload rate for `custom`; the download rate when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        up_kbps: Option<u64>,
        /// Round trip for `custom`; none when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        latency_ms: Option<u64>,
    },
    /// Acts as if the network were gone: matching requests get their
    /// connection reset without reaching the upstream.
    Offline,
    /// Corrupts JSON response bodies. Other bodies pass through untouched.
    Mutate {
        /// Which corruptions to pick from; all of them by default.
        #[serde(default = "all_mutations")]
        mutations: Vec<Mutation>,
        /// Share of the values in a body that change, in percent. At least one
        /// value changes whenever the rule fires.
        #[serde(default = "default_rate")]
        rate: Percent,
        /// Makes every response change the same way. Without it, the changes
        /// follow the global seed (if any).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        seed: Option<u64>,
    },
}

/// How a Drop rule breaks the connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DropMode {
    /// Close the connection without sending a response.
    #[default]
    BeforeHeaders,
    /// Send the headers and part of the body, then close the connection.
    MidBody,
    /// Keep the connection open and never answer.
    Hang,
}

impl DropMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BeforeHeaders => "before_headers",
            Self::MidBody => "mid_body",
            Self::Hang => "hang",
        }
    }
}

/// A network to slow traffic down to. The presets follow Apple's Network Link
/// Conditioner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum NetworkProfile {
    /// 240 kbps down, 200 up, 400 ms.
    Edge,
    /// 780 kbps down, 330 up, 100 ms.
    #[default]
    #[serde(rename = "3g")]
    ThreeG,
    /// LTE: 50 Mbps down, 10 up, 50 ms.
    #[serde(rename = "4g")]
    FourG,
    /// 40 Mbps down, 33 up, 1 ms.
    Wifi,
    /// The rates and round trip given on the rule.
    Custom,
}

/// Rates in kilobits per second and the round trip of a network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Network {
    pub down_kbps: u64,
    pub up_kbps: u64,
    pub latency: Duration,
}

impl NetworkProfile {
    /// The preset's numbers; `None` for `custom`.
    #[must_use]
    pub fn preset(self) -> Option<Network> {
        let (down_kbps, up_kbps, ms) = match self {
            Self::Edge => (240, 200, 400),
            Self::ThreeG => (780, 330, 100),
            Self::FourG => (50_000, 10_000, 50),
            Self::Wifi => (40_000, 33_000, 1),
            Self::Custom => return None,
        };
        Some(Network {
            down_kbps,
            up_kbps,
            latency: Duration::from_millis(ms),
        })
    }

    /// `EDGE`, `3G`, `4G`, `Wi-Fi`, or `custom`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Edge => "EDGE",
            Self::ThreeG => "3G",
            Self::FourG => "4G",
            Self::Wifi => "Wi-Fi",
            Self::Custom => "custom",
        }
    }
}

/// The Bandwidth part of a flat rule: custom numbers only go with `custom`,
/// which needs at least the download rate.
fn bandwidth_module(
    subject: &str,
    profile: Option<NetworkProfile>,
    [down_kbps, up_kbps, latency_ms]: [Option<u64>; 3],
) -> Result<Module, String> {
    let profile = profile.unwrap_or_default();
    if profile != NetworkProfile::Custom {
        let numbers = [
            ("down_kbps", down_kbps),
            ("up_kbps", up_kbps),
            ("latency_ms", latency_ms),
        ];
        if let Some((field, _)) = numbers.iter().find(|(_, n)| n.is_some()) {
            return Err(format!(
                "{subject}: `{field}` only applies to `profile = \"custom\"`"
            ));
        }
    } else if down_kbps.is_none() {
        return Err(format!(
            "{subject}: `down_kbps` is required for `profile = \"custom\"`"
        ));
    }
    Ok(Module::Bandwidth {
        profile,
        down_kbps,
        up_kbps,
        latency_ms,
    })
}

/// Upper bound for a custom rate: 10 Gbps.
pub const MAX_KBPS: u64 = 10_000_000;

fn gateway_timeout() -> u16 {
    504
}

fn all_mutations() -> Vec<Mutation> {
    Mutation::ALL.to_vec()
}

fn default_rate() -> Percent {
    Percent(10.0)
}

impl Module {
    #[must_use]
    pub fn kind(&self) -> ModuleKind {
        match self {
            Self::Latency { .. } => ModuleKind::Latency,
            Self::Error { .. } => ModuleKind::Error,
            Self::Drop { .. } => ModuleKind::Drop,
            Self::Timeout { .. } => ModuleKind::Timeout,
            Self::Bandwidth { .. } => ModuleKind::Bandwidth,
            Self::Offline => ModuleKind::Offline,
            Self::Mutate { .. } => ModuleKind::Mutate,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ModuleKind {
    Latency,
    Error,
    Drop,
    Timeout,
    Bandwidth,
    Offline,
    Mutate,
}

impl ModuleKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Latency => "latency",
            Self::Error => "error",
            Self::Drop => "drop",
            Self::Timeout => "timeout",
            Self::Bandwidth => "bandwidth",
            Self::Offline => "offline",
            Self::Mutate => "mutate",
        }
    }
}

impl fmt::Display for ModuleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A rule as it appears in `vulna.toml` and in the control API.
///
/// Module parameters sit next to the common fields (`module = "latency"`,
/// `delay_ms = 1200`). Unknown keys and parameters of another module are rejected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(try_from = "RawRule")]
#[ts(export)]
pub struct RuleConfig {
    pub id: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// HTTP method to match; any method when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub method: Option<String>,
    /// Glob over the request path (query excluded). `*` stays within one segment,
    /// `**` crosses segments.
    #[serde(default = "match_all_paths")]
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub header: Option<HeaderMatch>,
    #[serde(default)]
    pub probability: Percent,
    #[serde(flatten)]
    pub module: Module,
}

/// Flat, strict shape of a rule on the wire. Every module parameter is listed here,
/// and [`RuleConfig::try_from`] checks that only the ones belonging to `module` are set.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    id: String,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    #[serde(default)]
    method: Option<String>,
    #[serde(default = "match_all_paths")]
    path: String,
    #[serde(default)]
    header: Option<HeaderMatch>,
    #[serde(default)]
    probability: Percent,
    module: ModuleKind,
    delay_ms: Option<u64>,
    jitter_ms: Option<u64>,
    status: Option<u16>,
    body: Option<String>,
    mutations: Option<Vec<Mutation>>,
    /// Plain number here, so a bad value is reported as `rate`, not as a
    /// probability.
    rate: Option<f64>,
    seed: Option<u64>,
    mode: Option<DropMode>,
    after_bytes: Option<u64>,
    after_ms: Option<u64>,
    profile: Option<NetworkProfile>,
    down_kbps: Option<u64>,
    up_kbps: Option<u64>,
    latency_ms: Option<u64>,
}

impl TryFrom<RawRule> for RuleConfig {
    type Error = String;

    fn try_from(raw: RawRule) -> Result<Self, Self::Error> {
        let module = ModuleFields {
            delay_ms: raw.delay_ms,
            jitter_ms: raw.jitter_ms,
            status: raw.status,
            body: raw.body,
            mutations: raw.mutations,
            rate: raw.rate,
            seed: raw.seed,
            mode: raw.mode,
            after_bytes: raw.after_bytes,
            after_ms: raw.after_ms,
            profile: raw.profile,
            down_kbps: raw.down_kbps,
            up_kbps: raw.up_kbps,
            latency_ms: raw.latency_ms,
        }
        .build(raw.module, &format!("rule `{}`", raw.id), "rules")?;
        Ok(Self {
            id: raw.id,
            enabled: raw.enabled,
            method: raw.method,
            path: raw.path,
            header: raw.header,
            probability: raw.probability,
            module,
        })
    }
}

/// Every module parameter of a flat rule or scenario block, before it is
/// checked against the module kind.
#[derive(Debug, Default)]
pub(crate) struct ModuleFields {
    pub(crate) delay_ms: Option<u64>,
    pub(crate) jitter_ms: Option<u64>,
    pub(crate) status: Option<u16>,
    pub(crate) body: Option<String>,
    pub(crate) mutations: Option<Vec<Mutation>>,
    pub(crate) rate: Option<f64>,
    pub(crate) seed: Option<u64>,
    pub(crate) mode: Option<DropMode>,
    pub(crate) after_bytes: Option<u64>,
    pub(crate) after_ms: Option<u64>,
    pub(crate) profile: Option<NetworkProfile>,
    pub(crate) down_kbps: Option<u64>,
    pub(crate) up_kbps: Option<u64>,
    pub(crate) latency_ms: Option<u64>,
}

impl ModuleFields {
    /// The names of the parameters that are set.
    pub(crate) fn present(&self) -> impl Iterator<Item = &'static str> {
        [
            ("delay_ms", self.delay_ms.is_some()),
            ("jitter_ms", self.jitter_ms.is_some()),
            ("status", self.status.is_some()),
            ("body", self.body.is_some()),
            ("mutations", self.mutations.is_some()),
            ("rate", self.rate.is_some()),
            ("seed", self.seed.is_some()),
            ("mode", self.mode.is_some()),
            ("after_bytes", self.after_bytes.is_some()),
            ("after_ms", self.after_ms.is_some()),
            ("profile", self.profile.is_some()),
            ("down_kbps", self.down_kbps.is_some()),
            ("up_kbps", self.up_kbps.is_some()),
            ("latency_ms", self.latency_ms.is_some()),
        ]
        .into_iter()
        .filter_map(|(field, present)| present.then_some(field))
    }

    /// Checks that only `kind`'s parameters are set and builds the module.
    /// Errors read `{subject}: ...`, and name the kind as `{kind} {noun}`.
    pub(crate) fn build(
        self,
        kind: ModuleKind,
        subject: &str,
        noun: &str,
    ) -> Result<Module, String> {
        let unexpected =
            |field: &str| format!("{subject}: `{field}` does not apply to {kind} {noun}");
        let missing = |field: &str| format!("{subject}: `{field}` is required for {kind} {noun}");

        let allowed: &[&str] = match kind {
            ModuleKind::Latency => &["delay_ms", "jitter_ms"],
            ModuleKind::Error => &["status", "body"],
            ModuleKind::Drop => &["mode", "after_bytes"],
            ModuleKind::Timeout => &["after_ms", "status"],
            ModuleKind::Bandwidth => &["profile", "down_kbps", "up_kbps", "latency_ms"],
            ModuleKind::Offline => &[],
            ModuleKind::Mutate => &["mutations", "rate", "seed"],
        };
        if let Some(field) = self.present().find(|field| !allowed.contains(field)) {
            return Err(unexpected(field));
        }

        Ok(match kind {
            ModuleKind::Latency => Module::Latency {
                delay_ms: self.delay_ms.ok_or_else(|| missing("delay_ms"))?,
                jitter_ms: self.jitter_ms.unwrap_or(0),
            },
            ModuleKind::Error => Module::Error {
                status: self.status.ok_or_else(|| missing("status"))?,
                body: self.body,
            },
            ModuleKind::Drop => {
                if self.after_bytes.is_some() && self.mode != Some(DropMode::MidBody) {
                    return Err(format!(
                        "{subject}: `after_bytes` only applies to `mode = \"mid_body\"`"
                    ));
                }
                Module::Drop {
                    mode: self.mode.unwrap_or_default(),
                    after_bytes: self.after_bytes,
                }
            }
            ModuleKind::Timeout => Module::Timeout {
                after_ms: self.after_ms.ok_or_else(|| missing("after_ms"))?,
                status: self.status.unwrap_or_else(gateway_timeout),
            },
            ModuleKind::Bandwidth => bandwidth_module(
                subject,
                self.profile,
                [self.down_kbps, self.up_kbps, self.latency_ms],
            )?,
            ModuleKind::Offline => Module::Offline,
            ModuleKind::Mutate => Module::Mutate {
                mutations: self.mutations.unwrap_or_else(all_mutations),
                rate: self
                    .rate
                    .map(Percent::new)
                    .transpose()
                    .map_err(|_| format!("{subject}: `rate` must be within 0..=100"))?
                    .unwrap_or_else(default_rate),
                seed: self.seed,
            },
        })
    }
}

/// Upper bound for a Mutate rule's `seed`, so it stays exact as a JavaScript
/// number in the panel.
pub const MAX_SEED: u64 = (1 << 53) - 1;

/// Upper bound for `delay_ms` and `jitter_ms`. Longer holds belong to a timeout
/// module, and the bound keeps values exact as JavaScript numbers in the panel.
pub const MAX_DELAY_MS: u64 = 3_600_000;

fn enabled_by_default() -> bool {
    true
}

fn match_all_paths() -> String {
    "**".to_owned()
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum RuleError {
    #[error("probability must be within 0..=100, got {0}")]
    Probability(f64),
    #[error("rule id must not be empty")]
    EmptyId,
    #[error("rule id `{0}` may only use letters, digits, `-`, `_`, `.` and `:` (at most 64)")]
    InvalidId(String),
    #[error("duplicate rule id `{0}`")]
    DuplicateId(String),
    #[error("rule `{id}`: invalid method `{method}`")]
    Method { id: String, method: String },
    #[error("rule `{id}`: invalid path glob `{glob}`: {reason}")]
    Path {
        id: String,
        glob: String,
        reason: String,
    },
    #[error("rule `{id}`: invalid header matcher: {reason}")]
    Header { id: String, reason: String },
    #[error("rule `{id}`: {field} must be at most {MAX_DELAY_MS} ms (one hour), got {value}")]
    Delay {
        id: String,
        field: &'static str,
        value: u64,
    },
    #[error("rule `{id}`: status must be within 400..=599, got {status}")]
    Status { id: String, status: u16 },
    #[error("rule `{id}`: mutations must list at least one mutation, each once")]
    Mutations { id: String },
    #[error("rule `{id}`: seed must be at most {MAX_SEED}, got {seed}")]
    Seed { id: String, seed: u64 },
    #[error("rule `{id}`: after_bytes must be at most {MAX_SEED}, got {value}")]
    AfterBytes { id: String, value: u64 },
    #[error("rule `{id}`: after_ms must be within 1..={MAX_DELAY_MS} ms, got {value}")]
    AfterMs { id: String, value: u64 },
    #[error("rule `{id}`: {field} must be within 1..={MAX_KBPS} kbps, got {value}")]
    Kbps {
        id: String,
        field: &'static str,
        value: u64,
    },
    #[error("rule `{id}`: latency_ms must be at most {MAX_DELAY_MS} ms (one hour), got {value}")]
    NetworkLatency { id: String, value: u64 },
}

impl RuleError {
    /// The key at fault, as written in `vulna.toml`.
    #[must_use]
    pub fn field(&self) -> Option<&'static str> {
        Some(match self {
            Self::Probability(_) => "probability",
            Self::EmptyId | Self::InvalidId(_) | Self::DuplicateId(_) => "id",
            Self::Method { .. } => "method",
            Self::Path { .. } => "path",
            Self::Header { .. } => "header",
            Self::Delay { field, .. } | Self::Kbps { field, .. } => field,
            Self::Status { .. } => "status",
            Self::Mutations { .. } => "mutations",
            Self::Seed { .. } => "seed",
            Self::AfterBytes { .. } => "after_bytes",
            Self::AfterMs { .. } => "after_ms",
            Self::NetworkLatency { .. } => "latency_ms",
        })
    }
}

#[derive(Clone, Debug)]
struct Matcher {
    method: Option<Method>,
    path: GlobMatcher,
    header: Option<(HeaderName, Option<HeaderValue>)>,
}

impl Matcher {
    fn matches(&self, method: &Method, path: &str, headers: &HeaderMap) -> bool {
        match &self.method {
            Some(expected) if expected != method => return false,
            // Breaking a CORS preflight makes the browser report a network error, so
            // the app never sees the injected failure. Preflights are only touched by
            // rules that ask for OPTIONS explicitly.
            None if is_cors_preflight(method, headers) => return false,
            _ => {}
        }
        if !self.path.is_match(path) {
            return false;
        }
        match &self.header {
            None => true,
            Some((name, None)) => headers.contains_key(name),
            Some((name, Some(value))) => headers.get_all(name).iter().any(|v| v == value),
        }
    }
}

fn is_cors_preflight(method: &Method, headers: &HeaderMap) -> bool {
    method == Method::OPTIONS
        && headers.contains_key(http::header::ORIGIN)
        && headers.contains_key(http::header::ACCESS_CONTROL_REQUEST_METHOD)
}

/// A validated, compiled rule.
#[derive(Clone, Debug)]
pub struct Rule {
    id: Arc<str>,
    /// The path glob and method as written, for describing the rule in events.
    path_glob: Arc<str>,
    method_name: Option<Arc<str>>,
    enabled: bool,
    matcher: Matcher,
    probability: Percent,
    module: CompiledModule,
}

#[derive(Clone, Debug)]
pub(crate) enum CompiledModule {
    Latency {
        delay: Duration,
        jitter: Duration,
    },
    Error {
        status: StatusCode,
        body: Arc<str>,
    },
    Drop {
        mode: DropMode,
        after_bytes: Option<u64>,
    },
    Timeout {
        after: Duration,
        status: StatusCode,
    },
    Bandwidth {
        link: Arc<Link>,
        label: Arc<str>,
    },
    Offline,
    Mutate {
        mutations: Arc<[Mutation]>,
        rate: Percent,
        seed: Option<u64>,
    },
}

impl Rule {
    pub fn compile(config: &RuleConfig) -> Result<Self, RuleError> {
        validate_id(&config.id)?;
        Self::compile_unchecked(config)
    }

    /// Compiles a rule whose id is not one a user wrote, such as the id of a
    /// scenario block, which carries the scenario's id and the block's number.
    pub(crate) fn compile_unchecked(config: &RuleConfig) -> Result<Self, RuleError> {
        let id = config.id.as_str();
        let method = config
            .method
            .as_deref()
            .map(|m| {
                Method::from_bytes(m.trim().to_ascii_uppercase().as_bytes()).map_err(|_| {
                    RuleError::Method {
                        id: id.to_owned(),
                        method: m.to_owned(),
                    }
                })
            })
            .transpose()?;

        let glob = config.path.trim();
        if !glob.starts_with(['/', '*', '{']) {
            return Err(RuleError::Path {
                id: id.to_owned(),
                glob: config.path.clone(),
                reason: "must start with `/`, `*` or `{`".to_owned(),
            });
        }
        let path = GlobBuilder::new(glob)
            .literal_separator(true)
            .build()
            .map_err(|e| RuleError::Path {
                id: id.to_owned(),
                glob: config.path.clone(),
                reason: e.kind().to_string(),
            })?
            .compile_matcher();

        let header = config
            .header
            .as_ref()
            .map(|h| {
                let invalid = |reason: String| RuleError::Header {
                    id: id.to_owned(),
                    reason,
                };
                let name = HeaderName::from_bytes(h.name.trim().as_bytes())
                    .map_err(|e| invalid(format!("name `{}`: {e}", h.name)))?;
                let value = h
                    .value
                    .as_deref()
                    .map(|v| HeaderValue::from_str(v.trim()))
                    .transpose()
                    .map_err(|e| invalid(format!("value: {e}")))?;
                Ok((name, value))
            })
            .transpose()?;

        let module = compile_module(id, &config.module)?;

        Ok(Self {
            id: id.into(),
            path_glob: glob.into(),
            method_name: method.as_ref().map(|m| m.as_str().into()),
            enabled: config.enabled,
            matcher: Matcher {
                method,
                path,
                header,
            },
            probability: config.probability,
            module,
        })
    }

    #[must_use]
    pub fn id(&self) -> &Arc<str> {
        &self.id
    }

    #[must_use]
    pub fn path_glob(&self) -> &Arc<str> {
        &self.path_glob
    }

    #[must_use]
    pub fn method_name(&self) -> Option<&Arc<str>> {
        self.method_name.as_ref()
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    #[must_use]
    pub fn probability(&self) -> Percent {
        self.probability
    }

    #[must_use]
    pub fn kind(&self) -> ModuleKind {
        match self.module {
            CompiledModule::Latency { .. } => ModuleKind::Latency,
            CompiledModule::Error { .. } => ModuleKind::Error,
            CompiledModule::Drop { .. } => ModuleKind::Drop,
            CompiledModule::Timeout { .. } => ModuleKind::Timeout,
            CompiledModule::Bandwidth { .. } => ModuleKind::Bandwidth,
            CompiledModule::Offline => ModuleKind::Offline,
            CompiledModule::Mutate { .. } => ModuleKind::Mutate,
        }
    }

    pub(crate) fn module(&self) -> &CompiledModule {
        &self.module
    }

    /// Whether the rule matches every request: any method, `**`, no header.
    #[must_use]
    pub fn matches_everything(&self) -> bool {
        self.matcher.method.is_none() && self.matcher.header.is_none() && &*self.path_glob == "**"
    }

    /// Whether the rule's matcher accepts the request, ignoring `enabled` and probability.
    pub fn matches<B>(&self, req: &Request<B>) -> bool {
        self.matcher
            .matches(req.method(), req.uri().path(), req.headers())
    }
}

pub(crate) fn validate_id(id: &str) -> Result<(), RuleError> {
    if id.is_empty() {
        return Err(RuleError::EmptyId);
    }
    // Ids end up in URLs (`/api/rules/{id}`) and in the terminal log, so they are
    // kept to a plain, printable set.
    let plain = id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        && id != "."
        && id != "..";
    if plain {
        Ok(())
    } else {
        Err(RuleError::InvalidId(id.to_owned()))
    }
}

fn custom_network(
    id: &str,
    down_kbps: Option<u64>,
    up_kbps: Option<u64>,
    latency_ms: Option<u64>,
) -> Result<Network, RuleError> {
    let kbps = |field: &'static str, value: u64| {
        if (1..=MAX_KBPS).contains(&value) {
            Ok(value)
        } else {
            Err(RuleError::Kbps {
                id: id.to_owned(),
                field,
                value,
            })
        }
    };
    let down = kbps("down_kbps", down_kbps.unwrap_or(0))?;
    let up = kbps("up_kbps", up_kbps.unwrap_or(down))?;
    let ms = latency_ms.unwrap_or(0);
    if ms > MAX_DELAY_MS {
        return Err(RuleError::NetworkLatency {
            id: id.to_owned(),
            value: ms,
        });
    }
    Ok(Network {
        down_kbps: down,
        up_kbps: up,
        latency: Duration::from_millis(ms),
    })
}

fn compile_module(id: &str, module: &Module) -> Result<CompiledModule, RuleError> {
    Ok(match module {
        &Module::Latency {
            delay_ms,
            jitter_ms,
        } => {
            for (field, value) in [("delay_ms", delay_ms), ("jitter_ms", jitter_ms)] {
                if value > MAX_DELAY_MS {
                    return Err(RuleError::Delay {
                        id: id.to_owned(),
                        field,
                        value,
                    });
                }
            }
            CompiledModule::Latency {
                delay: Duration::from_millis(delay_ms),
                jitter: Duration::from_millis(jitter_ms),
            }
        }
        &Module::Drop { mode, after_bytes } => {
            if let Some(value) = after_bytes.filter(|v| *v > MAX_SEED) {
                return Err(RuleError::AfterBytes {
                    id: id.to_owned(),
                    value,
                });
            }
            CompiledModule::Drop { mode, after_bytes }
        }
        &Module::Timeout { after_ms, status } => {
            if after_ms == 0 || after_ms > MAX_DELAY_MS {
                return Err(RuleError::AfterMs {
                    id: id.to_owned(),
                    value: after_ms,
                });
            }
            CompiledModule::Timeout {
                after: Duration::from_millis(after_ms),
                status: error_status(id, status)?,
            }
        }
        &Module::Bandwidth {
            profile,
            down_kbps,
            up_kbps,
            latency_ms,
        } => {
            let network = match profile.preset() {
                Some(network) => network,
                None => custom_network(id, down_kbps, up_kbps, latency_ms)?,
            };
            let label = match profile {
                NetworkProfile::Custom => format!("throttled {} kbps", network.down_kbps),
                preset => format!("throttled {}", preset.label()),
            };
            CompiledModule::Bandwidth {
                link: Arc::new(Link::new(network)),
                label: label.into(),
            }
        }
        Module::Offline => CompiledModule::Offline,
        Module::Error { status, body } => {
            let code = error_status(id, *status)?;
            let body = body.clone().unwrap_or_else(|| default_error_body(code));
            CompiledModule::Error {
                status: code,
                body: body.into(),
            }
        }
        Module::Mutate {
            mutations,
            rate,
            seed,
        } => {
            let unique = mutations
                .iter()
                .enumerate()
                .all(|(i, m)| !mutations[..i].contains(m));
            if mutations.is_empty() || !unique {
                return Err(RuleError::Mutations { id: id.to_owned() });
            }
            if let Some(seed) = seed.filter(|s| *s > MAX_SEED) {
                return Err(RuleError::Seed {
                    id: id.to_owned(),
                    seed,
                });
            }
            // A seed picks kinds by position, so the order in the file must not
            // matter.
            let mut sorted = mutations.clone();
            sorted.sort_by_key(|m| Mutation::ALL.iter().position(|a| a == m));
            CompiledModule::Mutate {
                mutations: sorted.into(),
                rate: *rate,
                seed: *seed,
            }
        }
    })
}

/// A 4xx or 5xx status.
fn error_status(id: &str, status: u16) -> Result<StatusCode, RuleError> {
    StatusCode::from_u16(status)
        .ok()
        .filter(|s| s.is_client_error() || s.is_server_error())
        .ok_or_else(|| RuleError::Status {
            id: id.to_owned(),
            status,
        })
}

pub(crate) fn default_error_body(status: StatusCode) -> String {
    let reason = status.canonical_reason().unwrap_or("Error");
    format!(r#"{{"error":"{reason}","status":{}}}"#, status.as_u16())
}

/// An ordered, validated set of rules. Earlier rules take precedence when several
/// rules of the same module kind would fire.
#[derive(Clone, Debug, Default)]
pub struct RuleSet {
    configs: Vec<RuleConfig>,
    rules: Vec<Rule>,
    /// The ids of `rules`.
    ids: HashSet<Arc<str>>,
}

impl RuleSet {
    /// Takes over the links of `old` for Bandwidth rules whose id and network
    /// did not change, so the requests already on a link keep sharing it with
    /// new ones after an unrelated edit.
    pub(crate) fn keep_links(&mut self, old: &RuleSet) {
        keep_links(&mut self.rules, &old.rules);
    }
}

/// [`RuleSet::keep_links`] over plain slices of rules.
pub(crate) fn keep_links(rules: &mut [Rule], old: &[Rule]) {
    for rule in rules {
        let CompiledModule::Bandwidth { link, .. } = &mut rule.module else {
            continue;
        };
        let kept = old.iter().find_map(|o| match &o.module {
            CompiledModule::Bandwidth { link: old_link, .. }
                if o.id == rule.id && **old_link == **link =>
            {
                Some(old_link)
            }
            _ => None,
        });
        if let Some(kept) = kept {
            *link = Arc::clone(kept);
        }
    }
}

impl RuleSet {
    pub fn new(configs: Vec<RuleConfig>) -> Result<Self, RuleError> {
        let mut rules = Vec::with_capacity(configs.len());
        let mut ids = HashSet::with_capacity(configs.len());
        for config in &configs {
            let rule = Rule::compile(config)?;
            if !ids.insert(Arc::clone(&rule.id)) {
                return Err(RuleError::DuplicateId(rule.id.to_string()));
            }
            rules.push(rule);
        }
        Ok(Self {
            configs,
            rules,
            ids,
        })
    }

    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The source definitions, in the same order as [`RuleSet::rules`].
    #[must_use]
    pub fn configs(&self) -> &[RuleConfig] {
        &self.configs
    }

    /// Whether a rule has the id `id`.
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutate::Mutation;

    fn rule(path: &str) -> RuleConfig {
        RuleConfig {
            id: "r".into(),
            enabled: true,
            method: None,
            path: path.into(),
            header: None,
            probability: Percent::ALWAYS,
            module: Module::Latency {
                delay_ms: 10,
                jitter_ms: 0,
            },
        }
    }

    fn req(method: &str, uri: &str) -> Request<()> {
        Request::builder().method(method).uri(uri).body(()).unwrap()
    }

    #[test]
    fn single_star_stays_within_a_segment() {
        let r = Rule::compile(&rule("/api/user/*")).unwrap();
        assert!(r.matches(&req("GET", "/api/user/me")));
        assert!(!r.matches(&req("GET", "/api/user/me/avatar")));
        assert!(!r.matches(&req("GET", "/api/user")));
    }

    #[test]
    fn double_star_crosses_segments() {
        let r = Rule::compile(&rule("/api/**")).unwrap();
        assert!(r.matches(&req("GET", "/api/orders/7/items")));
        assert!(!r.matches(&req("GET", "/health")));
        let all = Rule::compile(&rule("**")).unwrap();
        assert!(all.matches(&req("GET", "/")));
        assert!(all.matches(&req("GET", "/a/b/c")));
    }

    #[test]
    fn query_string_is_ignored() {
        let r = Rule::compile(&rule("/api/orders")).unwrap();
        assert!(r.matches(&req("GET", "/api/orders?page=2")));
    }

    #[test]
    fn method_is_case_insensitive() {
        let mut cfg = rule("**");
        cfg.method = Some("post".into());
        let r = Rule::compile(&cfg).unwrap();
        assert!(r.matches(&req("POST", "/x")));
        assert!(!r.matches(&req("GET", "/x")));
    }

    #[test]
    fn header_presence_and_value() {
        let mut cfg = rule("**");
        cfg.header = Some(HeaderMatch {
            name: "X-Feature".into(),
            value: None,
        });
        let present = Rule::compile(&cfg).unwrap();
        cfg.header = Some(HeaderMatch {
            name: "x-feature".into(),
            value: Some("beta".into()),
        });
        let exact = Rule::compile(&cfg).unwrap();

        let with = |v: &str| {
            Request::builder()
                .uri("/")
                .header("x-feature", v)
                .body(())
                .unwrap()
        };
        assert!(present.matches(&with("anything")));
        assert!(!present.matches(&req("GET", "/")));
        assert!(exact.matches(&with("beta")));
        assert!(!exact.matches(&with("stable")));
    }

    #[test]
    fn rejects_invalid_definitions() {
        assert_eq!(Percent::new(100.5), Err(RuleError::Probability(100.5)));
        assert!(Percent::new(-1.0).is_err());
        assert!(Percent::new(f64::NAN).is_err());

        let mut cfg = rule("**");
        cfg.method = Some("GE T".into());
        assert!(matches!(Rule::compile(&cfg), Err(RuleError::Method { .. })));

        let mut cfg = rule("/api/[");
        cfg.id = "bad".into();
        assert!(matches!(Rule::compile(&cfg), Err(RuleError::Path { .. })));

        let mut cfg = rule("**");
        cfg.module = Module::Error {
            status: 200,
            body: None,
        };
        assert!(matches!(
            Rule::compile(&cfg),
            Err(RuleError::Status { status: 200, .. })
        ));

        assert!(matches!(
            Rule::compile(&rule("")),
            Err(RuleError::Path { .. })
        ));
        assert!(matches!(
            Rule::compile(&rule("api/**")),
            Err(RuleError::Path { .. })
        ));

        let mut cfg = rule("**");
        cfg.module = Module::Latency {
            delay_ms: MAX_DELAY_MS + 1,
            jitter_ms: 0,
        };
        assert!(matches!(
            Rule::compile(&cfg),
            Err(RuleError::Delay {
                field: "delay_ms",
                ..
            })
        ));
        cfg.module = Module::Latency {
            delay_ms: MAX_DELAY_MS,
            jitter_ms: MAX_DELAY_MS,
        };
        assert!(Rule::compile(&cfg).is_ok());

        for bad in [
            "  ",
            " sp ",
            "a/b",
            "..",
            ".",
            "x\u{1b}[2J",
            &"x".repeat(65),
        ] {
            let mut cfg = rule("**");
            cfg.id = bad.into();
            assert!(
                matches!(Rule::compile(&cfg), Err(RuleError::InvalidId(_))),
                "{bad:?}"
            );
        }
        let mut cfg = rule("**");
        cfg.id = String::new();
        assert_eq!(Rule::compile(&cfg).unwrap_err(), RuleError::EmptyId);
        cfg.id = "LAT-01:feed_v2.1".into();
        assert!(Rule::compile(&cfg).is_ok());
    }

    #[test]
    fn double_star_needs_something_after_the_prefix() {
        let r = Rule::compile(&rule("/api/**")).unwrap();
        assert!(!r.matches(&req("GET", "/api")));
        assert!(r.matches(&req("GET", "/api/")));
    }

    #[test]
    fn cors_preflights_need_an_explicit_options_rule() {
        let preflight = Request::builder()
            .method("OPTIONS")
            .uri("/api/orders")
            .header("origin", "http://localhost:5173")
            .header("access-control-request-method", "POST")
            .body(())
            .unwrap();
        let any = Rule::compile(&rule("**")).unwrap();
        assert!(!any.matches(&preflight));
        assert!(any.matches(&req("OPTIONS", "/api/orders")));

        let mut cfg = rule("**");
        cfg.method = Some("OPTIONS".into());
        assert!(Rule::compile(&cfg).unwrap().matches(&preflight));
    }

    #[test]
    fn unknown_and_misplaced_keys_are_rejected() {
        let parse =
            |toml_src: &str| toml::from_str::<RuleConfig>(toml_src).map_err(|e| e.to_string());
        let ok = parse("id = \"a\"\nmodule = \"latency\"\ndelay_ms = 5\n").unwrap();
        assert_eq!(
            ok.module,
            Module::Latency {
                delay_ms: 5,
                jitter_ms: 0
            }
        );

        let typo = parse("id = \"a\"\nmodule = \"error\"\nstatus = 500\nprobabilty = 5\n");
        assert!(typo.unwrap_err().contains("probabilty"));

        let misplaced = parse("id = \"a\"\nmodule = \"latency\"\ndelay_ms = 5\nstatus = 500\n");
        assert!(
            misplaced
                .unwrap_err()
                .contains("`status` does not apply to latency rules")
        );

        let missing = parse("id = \"a\"\nmodule = \"error\"\n");
        assert!(
            missing
                .unwrap_err()
                .contains("`status` is required for error rules")
        );
    }

    #[test]
    fn mutate_rules_parse_with_defaults_and_validate() {
        let parse =
            |toml_src: &str| toml::from_str::<RuleConfig>(toml_src).map_err(|e| e.to_string());
        let rule = parse("id = \"m\"\nmodule = \"mutate\"\n").unwrap();
        assert_eq!(
            rule.module,
            Module::Mutate {
                mutations: Mutation::ALL.to_vec(),
                rate: Percent::new(10.0).unwrap(),
                seed: None
            }
        );
        let rule = parse(
            "id = \"m\"\nmodule = \"mutate\"\nmutations = [\"null\", \"odd_chars\"]\nrate = 50\nseed = 7\n",
        )
        .unwrap();
        assert_eq!(
            rule.module,
            Module::Mutate {
                mutations: vec![Mutation::Null, Mutation::OddChars],
                rate: Percent::new(50.0).unwrap(),
                seed: Some(7)
            }
        );
        let text = toml::to_string(&rule).unwrap();
        assert_eq!(parse(&text).unwrap(), rule);

        assert!(
            parse("id = \"m\"\nmodule = \"mutate\"\nstatus = 500\n")
                .unwrap_err()
                .contains("`status` does not apply to mutate rules")
        );
        assert!(
            parse("id = \"m\"\nmodule = \"error\"\nstatus = 500\nrate = 5\n")
                .unwrap_err()
                .contains("`rate` does not apply to error rules")
        );
        assert!(parse("id = \"m\"\nmodule = \"mutate\"\nmutations = [\"explode\"]\n").is_err());
        assert!(
            parse("id = \"m\"\nmodule = \"mutate\"\nrate = 101\n")
                .unwrap_err()
                .contains("`rate` must be within 0..=100")
        );

        let mut cfg = rule.clone();
        cfg.module = Module::Mutate {
            mutations: vec![],
            rate: Percent::ALWAYS,
            seed: None,
        };
        assert!(matches!(
            Rule::compile(&cfg),
            Err(RuleError::Mutations { .. })
        ));
        cfg.module = Module::Mutate {
            mutations: vec![Mutation::Null, Mutation::Null],
            rate: Percent::ALWAYS,
            seed: None,
        };
        assert!(matches!(
            Rule::compile(&cfg),
            Err(RuleError::Mutations { .. })
        ));
        cfg.module = Module::Mutate {
            mutations: vec![Mutation::Null],
            rate: Percent::ALWAYS,
            seed: Some(MAX_SEED + 1),
        };
        assert!(matches!(Rule::compile(&cfg), Err(RuleError::Seed { .. })));
    }

    #[test]
    fn drop_and_timeout_rules_parse_and_validate() {
        let parse =
            |toml_src: &str| toml::from_str::<RuleConfig>(toml_src).map_err(|e| e.to_string());
        let rule = parse("id = \"d\"\nmodule = \"drop\"\n").unwrap();
        assert_eq!(
            rule.module,
            Module::Drop {
                mode: DropMode::BeforeHeaders,
                after_bytes: None
            }
        );
        let rule = parse("id = \"d\"\nmodule = \"drop\"\nmode = \"mid_body\"\nafter_bytes = 512\n")
            .unwrap();
        assert_eq!(
            rule.module,
            Module::Drop {
                mode: DropMode::MidBody,
                after_bytes: Some(512)
            }
        );
        assert_eq!(parse(&toml::to_string(&rule).unwrap()).unwrap(), rule);
        assert!(
            parse("id = \"d\"\nmodule = \"drop\"\nmode = \"hang\"\nafter_bytes = 5\n")
                .unwrap_err()
                .contains("only applies to `mode = \"mid_body\"`")
        );
        assert!(parse("id = \"d\"\nmodule = \"drop\"\nmode = \"sideways\"\n").is_err());

        let rule = parse("id = \"t\"\nmodule = \"timeout\"\nafter_ms = 3000\n").unwrap();
        assert_eq!(
            rule.module,
            Module::Timeout {
                after_ms: 3000,
                status: 504
            }
        );
        assert_eq!(parse(&toml::to_string(&rule).unwrap()).unwrap(), rule);
        assert!(
            parse("id = \"t\"\nmodule = \"timeout\"\n")
                .unwrap_err()
                .contains("`after_ms` is required for timeout rules")
        );
        assert!(
            parse("id = \"t\"\nmodule = \"timeout\"\nafter_ms = 5\nbody = \"x\"\n")
                .unwrap_err()
                .contains("`body` does not apply to timeout rules")
        );

        let compile = |module: Module| {
            let mut cfg = rule.clone();
            cfg.module = module;
            Rule::compile(&cfg)
        };
        assert!(matches!(
            compile(Module::Timeout {
                after_ms: 0,
                status: 504
            }),
            Err(RuleError::AfterMs { .. })
        ));
        assert!(matches!(
            compile(Module::Timeout {
                after_ms: MAX_DELAY_MS + 1,
                status: 504
            }),
            Err(RuleError::AfterMs { .. })
        ));
        assert!(matches!(
            compile(Module::Timeout {
                after_ms: 10,
                status: 200
            }),
            Err(RuleError::Status { status: 200, .. })
        ));
        assert!(matches!(
            compile(Module::Drop {
                mode: DropMode::MidBody,
                after_bytes: Some(MAX_SEED + 1)
            }),
            Err(RuleError::AfterBytes { .. })
        ));
    }

    #[test]
    fn bandwidth_and_offline_rules_parse_and_validate() {
        let parse =
            |toml_src: &str| toml::from_str::<RuleConfig>(toml_src).map_err(|e| e.to_string());
        let rule = parse("id = \"b\"\nmodule = \"bandwidth\"\n").unwrap();
        assert_eq!(
            rule.module,
            Module::Bandwidth {
                profile: NetworkProfile::ThreeG,
                down_kbps: None,
                up_kbps: None,
                latency_ms: None
            }
        );
        for (name, profile) in [
            ("edge", NetworkProfile::Edge),
            ("3g", NetworkProfile::ThreeG),
            ("4g", NetworkProfile::FourG),
            ("wifi", NetworkProfile::Wifi),
        ] {
            let rule = parse(&format!(
                "id = \"b\"\nmodule = \"bandwidth\"\nprofile = \"{name}\"\n"
            ))
            .unwrap();
            assert!(matches!(rule.module, Module::Bandwidth { profile: p, .. } if p == profile));
            assert_eq!(parse(&toml::to_string(&rule).unwrap()).unwrap(), rule);
            assert!(Rule::compile(&rule).is_ok());
        }
        let custom = parse(
            "id = \"b\"\nmodule = \"bandwidth\"\nprofile = \"custom\"\ndown_kbps = 512\nlatency_ms = 80\n",
        )
        .unwrap();
        assert_eq!(parse(&toml::to_string(&custom).unwrap()).unwrap(), custom);
        let compiled = Rule::compile(&custom).unwrap();
        let CompiledModule::Bandwidth { link, label } = compiled.module() else {
            panic!("expected bandwidth");
        };
        assert_eq!(&**label, "throttled 512 kbps");
        assert_eq!(
            link.network(),
            Network {
                down_kbps: 512,
                up_kbps: 512,
                latency: Duration::from_millis(80)
            }
        );

        assert!(
            parse("id = \"b\"\nmodule = \"bandwidth\"\nprofile = \"custom\"\n")
                .unwrap_err()
                .contains("`down_kbps` is required")
        );
        assert!(
            parse("id = \"b\"\nmodule = \"bandwidth\"\nprofile = \"edge\"\nup_kbps = 5\n")
                .unwrap_err()
                .contains("only applies to `profile = \"custom\"`")
        );
        assert!(parse("id = \"b\"\nmodule = \"bandwidth\"\nprofile = \"5g\"\n").is_err());
        let mut zero = custom.clone();
        zero.module = Module::Bandwidth {
            profile: NetworkProfile::Custom,
            down_kbps: Some(0),
            up_kbps: None,
            latency_ms: None,
        };
        assert!(matches!(Rule::compile(&zero), Err(RuleError::Kbps { .. })));

        let offline = parse("id = \"o\"\nmodule = \"offline\"\n").unwrap();
        assert_eq!(offline.module, Module::Offline);
        assert_eq!(parse(&toml::to_string(&offline).unwrap()).unwrap(), offline);
        assert!(Rule::compile(&offline).unwrap().matches_everything());
        assert!(
            parse("id = \"o\"\nmodule = \"offline\"\nstatus = 500\n")
                .unwrap_err()
                .contains("`status` does not apply to offline rules")
        );
        let narrow = parse("id = \"o\"\nmodule = \"offline\"\npath = \"/api/**\"\n").unwrap();
        assert!(!Rule::compile(&narrow).unwrap().matches_everything());
    }

    #[test]
    fn serializes_back_to_the_flat_shape() {
        let mut cfg = rule("/x");
        cfg.module = Module::Error {
            status: 503,
            body: None,
        };
        let text = toml::to_string(&cfg).unwrap();
        assert!(text.contains("module = \"error\""), "{text}");
        assert!(text.contains("status = 503"), "{text}");
        assert_eq!(toml::from_str::<RuleConfig>(&text).unwrap(), cfg);
    }

    proptest::proptest! {
        #[test]
        fn matching_never_panics(glob in "[/a-z*?{},\\[\\]!.-]{0,24}", path in "\\PC{0,64}") {
            let mut cfg = rule("**");
            cfg.path = glob;
            if let Ok(r) = Rule::compile(&cfg)
                && let Ok(req) = Request::get(format!("/{}", path.trim_start_matches('/'))).body(())
            {
                let _ = r.matches(&req);
            }
        }
    }

    #[test]
    fn rule_set_rejects_duplicate_ids() {
        let err = RuleSet::new(vec![rule("**"), rule("/a")]).unwrap_err();
        assert_eq!(err, RuleError::DuplicateId("r".into()));
    }

    #[test]
    fn error_module_gets_a_json_body_by_default() {
        let mut cfg = rule("**");
        cfg.module = Module::Error {
            status: 503,
            body: None,
        };
        let r = Rule::compile(&cfg).unwrap();
        let CompiledModule::Error { status, body } = r.module() else {
            panic!("expected error module");
        };
        assert_eq!(*status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(&**body, r#"{"error":"Service Unavailable","status":503}"#);
    }
}
