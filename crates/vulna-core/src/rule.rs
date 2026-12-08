//! Rule definitions (as written in `vulna.toml`) and their compiled form.

use std::{fmt, sync::Arc, time::Duration};

use globset::{GlobBuilder, GlobMatcher};
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use serde::{Deserialize, Serialize};

/// A probability expressed in percent, `0.0..=100.0`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Percent(f64);

impl Percent {
    pub const ALWAYS: Self = Self(100.0);
    pub const NEVER: Self = Self(0.0);

    pub fn new(value: f64) -> Result<Self, RuleError> {
        if (0.0..=100.0).contains(&value) {
            Ok(Self(value))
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeaderMatch {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// What a rule does once it fires.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "module", rename_all = "snake_case")]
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
        body: Option<String>,
    },
}

impl Module {
    #[must_use]
    pub fn kind(&self) -> ModuleKind {
        match self {
            Self::Latency { .. } => ModuleKind::Latency,
            Self::Error { .. } => ModuleKind::Error,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleKind {
    Latency,
    Error,
}

impl ModuleKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Latency => "latency",
            Self::Error => "error",
        }
    }
}

impl fmt::Display for ModuleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A rule as it appears in `vulna.toml` and in the control API.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleConfig {
    pub id: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// HTTP method to match; any method when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Glob over the request path (query excluded). `*` stays within one segment,
    /// `**` crosses segments.
    #[serde(default = "match_all_paths")]
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<HeaderMatch>,
    #[serde(default)]
    pub probability: Percent,
    #[serde(flatten)]
    pub module: Module,
}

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
    #[error("rule `{id}`: error status must be within 400..=599, got {status}")]
    Status { id: String, status: u16 },
}

#[derive(Clone, Debug)]
struct Matcher {
    method: Option<Method>,
    path: GlobMatcher,
    header: Option<(HeaderName, Option<HeaderValue>)>,
}

impl Matcher {
    fn matches(&self, method: &Method, path: &str, headers: &HeaderMap) -> bool {
        if self.method.as_ref().is_some_and(|m| m != method) {
            return false;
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

/// A validated, compiled rule.
#[derive(Clone, Debug)]
pub struct Rule {
    id: Arc<str>,
    enabled: bool,
    matcher: Matcher,
    probability: Percent,
    module: CompiledModule,
}

#[derive(Clone, Debug)]
pub(crate) enum CompiledModule {
    Latency { delay: Duration, jitter: Duration },
    Error { status: StatusCode, body: Arc<str> },
}

impl Rule {
    pub fn compile(config: &RuleConfig) -> Result<Self, RuleError> {
        let id = config.id.trim();
        if id.is_empty() {
            return Err(RuleError::EmptyId);
        }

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

        let path = GlobBuilder::new(&config.path)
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
                    .map(HeaderValue::from_str)
                    .transpose()
                    .map_err(|e| invalid(format!("value: {e}")))?;
                Ok((name, value))
            })
            .transpose()?;

        let module = match &config.module {
            &Module::Latency {
                delay_ms,
                jitter_ms,
            } => CompiledModule::Latency {
                delay: Duration::from_millis(delay_ms),
                jitter: Duration::from_millis(jitter_ms),
            },
            Module::Error { status, body } => {
                let code = StatusCode::from_u16(*status)
                    .ok()
                    .filter(|s| s.is_client_error() || s.is_server_error())
                    .ok_or_else(|| RuleError::Status {
                        id: id.to_owned(),
                        status: *status,
                    })?;
                let body = body.clone().unwrap_or_else(|| default_error_body(code));
                CompiledModule::Error {
                    status: code,
                    body: body.into(),
                }
            }
        };

        Ok(Self {
            id: id.into(),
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
        }
    }

    pub(crate) fn module(&self) -> &CompiledModule {
        &self.module
    }

    /// Whether the rule's matcher accepts the request, ignoring `enabled` and probability.
    pub fn matches<B>(&self, req: &Request<B>) -> bool {
        self.matcher
            .matches(req.method(), req.uri().path(), req.headers())
    }
}

fn default_error_body(status: StatusCode) -> String {
    let reason = status.canonical_reason().unwrap_or("Error");
    format!(r#"{{"error":"{reason}","status":{}}}"#, status.as_u16())
}

/// An ordered, validated set of rules. Earlier rules take precedence when several
/// rules of the same module kind would fire.
#[derive(Clone, Debug, Default)]
pub struct RuleSet {
    configs: Vec<RuleConfig>,
    rules: Vec<Rule>,
}

impl RuleSet {
    pub fn new(configs: Vec<RuleConfig>) -> Result<Self, RuleError> {
        let mut rules = Vec::with_capacity(configs.len());
        for config in &configs {
            let rule = Rule::compile(config)?;
            if rules.iter().any(|r: &Rule| r.id == rule.id) {
                return Err(RuleError::DuplicateId(rule.id.to_string()));
            }
            rules.push(rule);
        }
        Ok(Self { configs, rules })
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

        let mut cfg = rule("**");
        cfg.id = "  ".into();
        assert_eq!(Rule::compile(&cfg).unwrap_err(), RuleError::EmptyId);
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
