//! `vulna.toml`.

use std::{
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    capture::{DEFAULT_MAX_BODY_BYTES, MAX_BODY_BYTES},
    rule::{RuleConfig, RuleError, RuleSet},
    scenario::{self, ScenarioConfig, ScenarioError},
};

pub const DEFAULT_PROXY_PORT: u16 = 8080;
pub const DEFAULT_PANEL_PORT: u16 = 8090;
pub const DEFAULT_FRONTEND_PORT: u16 = 8070;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Start with the ARM switch on.
    #[serde(default)]
    pub armed: bool,
    /// Seed for the random source, for reproducible runs. Scenarios without a
    /// seed of their own use it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(default)]
    pub proxy: ProxyConfig,
    #[serde(default)]
    pub panel: PanelConfig,
    #[serde(default)]
    pub capture: CaptureConfig,
    #[serde(default)]
    pub frontend: FrontendConfig,
    #[serde(default)]
    pub device: DeviceConfig,
    #[serde(default, rename = "upstream", skip_serializing_if = "Vec::is_empty")]
    pub upstreams: Vec<UpstreamConfig>,
    #[serde(default, rename = "rule", skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RuleConfig>,
    #[serde(default, rename = "scenario", skip_serializing_if = "Vec::is_empty")]
    pub scenarios: Vec<ScenarioConfig>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyConfig {
    #[serde(default = "default_proxy_listen")]
    pub listen: SocketAddr,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            listen: default_proxy_listen(),
        }
    }
}

fn default_proxy_listen() -> SocketAddr {
    (Ipv4Addr::LOCALHOST, DEFAULT_PROXY_PORT).into()
}

/// Where the panel and the control API listen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelConfig {
    #[serde(default = "default_panel_listen")]
    pub listen: SocketAddr,
}

impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            listen: default_panel_listen(),
        }
    }
}

fn default_panel_listen() -> SocketAddr {
    (Ipv4Addr::LOCALHOST, DEFAULT_PANEL_PORT).into()
}

/// The app's own frontend (usually its dev server), served by Vulna on a port
/// of its own so the panel's Device view can frame it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontendConfig {
    /// `http://` or `https://` URL of the frontend. Nothing is served without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default = "default_frontend_listen")]
    pub listen: SocketAddr,
}

impl Default for FrontendConfig {
    fn default() -> Self {
        Self {
            url: None,
            listen: default_frontend_listen(),
        }
    }
}

fn default_frontend_listen() -> SocketAddr {
    (Ipv4Addr::LOCALHOST, DEFAULT_FRONTEND_PORT).into()
}

/// The Device view's browser and screenshots.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceConfig {
    /// The Chromium to launch; the newest one Playwright downloaded when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chromium: Option<PathBuf>,
    /// adb, for Android devices; the Android SDK's or the one on `PATH` when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb: Option<PathBuf>,
    /// The `scrcpy-server` that comes with scrcpy; found beside scrcpy when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrcpy_server: Option<PathBuf>,
    /// The `idb` client, for iOS Simulators; the one on `PATH` or in
    /// `~/.local/bin` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idb: Option<PathBuf>,
    /// `idb_companion`, for iOS Simulators; the one on `PATH` or Homebrew's
    /// when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idb_companion: Option<PathBuf>,
    /// Start with screenshots on: the screen is kept whenever a module fires.
    #[serde(default)]
    pub screenshots: bool,
}

/// Capture of headers and bodies, for the panel's body diff and HAR export.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureConfig {
    /// Start with capture on. It can be switched at runtime from the panel.
    #[serde(default)]
    pub enabled: bool,
    /// How much of each body is kept, in KiB. The rest is counted, not kept.
    #[serde(default = "default_max_body_kb")]
    pub max_body_kb: u64,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_body_kb: default_max_body_kb(),
        }
    }
}

impl CaptureConfig {
    /// The per-body limit in bytes.
    #[must_use]
    pub fn max_body_bytes(&self) -> usize {
        usize::try_from(self.max_body_kb.saturating_mul(1024)).unwrap_or(usize::MAX)
    }
}

fn default_max_body_kb() -> u64 {
    (DEFAULT_MAX_BODY_BYTES / 1024) as u64
}

/// A server the proxy forwards to. Requests are routed by the longest matching
/// path `prefix`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpstreamConfig {
    pub name: String,
    /// `http://` or `https://` base URL. A path in the URL is prepended to every
    /// forwarded request path.
    pub url: String,
    #[serde(default = "default_prefix")]
    pub prefix: String,
    /// Remove `prefix` from the path before forwarding.
    #[serde(default)]
    pub strip_prefix: bool,
}

fn default_prefix() -> String {
    "/".to_owned()
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse config: {0}")]
    Parse(#[from] toml::de::Error),
    #[error(transparent)]
    Rule(#[from] RuleError),
    #[error(transparent)]
    Scenario(#[from] ScenarioError),
    #[error("duplicate upstream name `{0}`")]
    DuplicateUpstream(String),
    #[error("capture.max_body_kb must be within 1..={max}, got {0}", max = MAX_BODY_BYTES / 1024)]
    CaptureLimit(u64),
}

impl Config {
    pub fn from_toml(input: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(input)?;
        config.validate()?;
        Ok(config)
    }

    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let input = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.display().to_string(),
            source,
        })?;
        Self::from_toml(&input)
    }

    /// Checks everything that can be checked without touching the network.
    /// Upstream URLs are validated by the transport.
    pub fn validate(&self) -> Result<(), ConfigError> {
        for (i, upstream) in self.upstreams.iter().enumerate() {
            if self.upstreams[..i].iter().any(|u| u.name == upstream.name) {
                return Err(ConfigError::DuplicateUpstream(upstream.name.clone()));
            }
        }
        let limit = self.capture.max_body_kb;
        if limit == 0 || self.capture.max_body_bytes() > MAX_BODY_BYTES {
            return Err(ConfigError::CaptureLimit(limit));
        }
        let rules = self.rule_set()?;
        scenario::validate_all(&self.scenarios, &rules)?;
        Ok(())
    }

    pub fn rule_set(&self) -> Result<RuleSet, RuleError> {
        RuleSet::new(self.rules.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule::{HeaderMatch, Module, Percent};

    const SAMPLE: &str = r#"
armed = true
seed = 42

[proxy]
listen = "0.0.0.0:9000"

[panel]
listen = "127.0.0.1:9001"

[capture]
enabled = true
max_body_kb = 16

[frontend]
url = "http://localhost:5173"
listen = "127.0.0.1:9002"

[device]
chromium = "/opt/chromium/chrome"
adb = "/opt/android/platform-tools/adb"
scrcpy_server = "/opt/scrcpy/scrcpy-server"
idb = "/opt/idb/bin/idb"
idb_companion = "/opt/idb/bin/idb_companion"
screenshots = true

[[upstream]]
name = "api"
url = "http://localhost:3000"

[[upstream]]
name = "auth"
url = "https://auth.example.com/v2"
prefix = "/auth"
strip_prefix = true

[[rule]]
id = "slow-feed"
module = "latency"
method = "GET"
path = "/api/feed"
delay_ms = 1200
jitter_ms = 300

[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
probability = 30
status = 500
header = { name = "x-beta", value = "1" }
"#;

    #[test]
    fn parses_a_full_config() {
        let config = Config::from_toml(SAMPLE).unwrap();
        assert!(config.armed);
        assert_eq!(config.seed, Some(42));
        assert_eq!(config.proxy.listen, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(config.panel.listen, "127.0.0.1:9001".parse().unwrap());
        assert!(config.capture.enabled);
        assert_eq!(config.capture.max_body_bytes(), 16 * 1024);
        assert_eq!(
            config.frontend.url.as_deref(),
            Some("http://localhost:5173")
        );
        assert_eq!(config.frontend.listen, "127.0.0.1:9002".parse().unwrap());
        assert_eq!(
            config.device.chromium.as_deref(),
            Some(Path::new("/opt/chromium/chrome"))
        );
        assert!(config.device.screenshots);
        assert_eq!(
            config.device.scrcpy_server.as_deref(),
            Some(Path::new("/opt/scrcpy/scrcpy-server"))
        );
        assert_eq!(
            config.device.idb_companion.as_deref(),
            Some(Path::new("/opt/idb/bin/idb_companion"))
        );
        assert_eq!(config.upstreams.len(), 2);
        assert_eq!(config.upstreams[0].prefix, "/");
        assert!(!config.upstreams[0].strip_prefix);
        assert!(config.upstreams[1].strip_prefix);

        let slow = &config.rules[0];
        assert!(slow.enabled);
        assert_eq!(slow.probability, Percent::ALWAYS);
        assert_eq!(
            slow.module,
            Module::Latency {
                delay_ms: 1200,
                jitter_ms: 300
            }
        );

        let orders = &config.rules[1];
        assert_eq!(orders.probability.get(), 30.0);
        assert_eq!(
            orders.header,
            Some(HeaderMatch {
                name: "x-beta".into(),
                value: Some("1".into())
            })
        );
        assert_eq!(
            orders.module,
            Module::Error {
                status: 500,
                body: None
            }
        );
    }

    #[test]
    fn round_trips_through_toml() {
        let config = Config::from_toml(SAMPLE).unwrap();
        let written = toml::to_string(&config).unwrap();
        assert_eq!(Config::from_toml(&written).unwrap(), config);
    }

    #[test]
    fn empty_config_uses_defaults() {
        let config = Config::from_toml("").unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.proxy.listen.port(), DEFAULT_PROXY_PORT);
        assert_eq!(config.panel.listen.port(), DEFAULT_PANEL_PORT);
        assert!(!config.capture.enabled);
        assert_eq!(config.capture.max_body_bytes(), DEFAULT_MAX_BODY_BYTES);
        assert_eq!(config.frontend.url, None);
        assert_eq!(config.frontend.listen.port(), DEFAULT_FRONTEND_PORT);
    }

    #[test]
    fn reports_bad_input() {
        let bad_probability =
            "[[rule]]\nid = \"x\"\nmodule = \"error\"\nstatus = 500\nprobability = 150\n";
        assert!(matches!(
            Config::from_toml(bad_probability),
            Err(ConfigError::Parse(_))
        ));

        let unknown_module = "[[rule]]\nid = \"x\"\nmodule = \"teleport\"\n";
        assert!(matches!(
            Config::from_toml(unknown_module),
            Err(ConfigError::Parse(_))
        ));

        let bad_status = "[[rule]]\nid = \"x\"\nmodule = \"error\"\nstatus = 302\n";
        assert!(matches!(
            Config::from_toml(bad_status),
            Err(ConfigError::Rule(RuleError::Status { status: 302, .. }))
        ));

        let dup = "[[upstream]]\nname = \"a\"\nurl = \"http://x\"\n[[upstream]]\nname = \"a\"\nurl = \"http://y\"\nprefix = \"/y\"\n";
        assert!(matches!(
            Config::from_toml(dup),
            Err(ConfigError::DuplicateUpstream(name)) if name == "a"
        ));

        assert!(matches!(
            Config::from_toml("typo = 1"),
            Err(ConfigError::Parse(_))
        ));

        for bad in ["0", "8193", "18446744073709551615"] {
            assert!(matches!(
                Config::from_toml(&format!("[capture]\nmax_body_kb = {bad}\n")),
                Err(ConfigError::CaptureLimit(_))
            ));
        }
        assert!(Config::from_toml("[capture]\nmax_body_kb = 8192\n").is_ok());
    }
}
