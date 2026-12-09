use std::{
    net::IpAddr,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use clap::Parser;
use vulna_core::{Config, UpstreamConfig};

const DEFAULT_CONFIG: &str = "vulna.toml";

/// Break your app's API traffic on purpose and watch how it copes.
#[derive(Debug, Parser)]
#[command(name = "vulna", version)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent switch"
)]
pub(crate) struct Cli {
    #[arg(
        short,
        long,
        value_name = "URL",
        env = "VULNA_TARGET",
        help = "Upstream to forward to, e.g. https://api.example.com. Replaces the upstream mounted at / in the config file, if any"
    )]
    pub(crate) target: Option<String>,

    /// Config file. Defaults to ./vulna.toml when it exists.
    #[arg(short, long, value_name = "PATH", env = "VULNA_CONFIG")]
    pub(crate) config: Option<PathBuf>,

    /// Proxy port [default: 8080, or the port in vulna.toml].
    #[arg(short, long, value_name = "PORT", env = "VULNA_PORT")]
    pub(crate) port: Option<u16>,

    /// Address the proxy binds to [default: 127.0.0.1, or the address in
    /// vulna.toml]. Use 0.0.0.0 to reach it from another device.
    #[arg(long, value_name = "IP", env = "VULNA_HOST")]
    pub(crate) host: Option<IpAddr>,

    /// Address the panel and control API bind to [default: 127.0.0.1, or the
    /// address in vulna.toml]. The API has no authentication; only expose it on
    /// a network you trust.
    #[arg(long, value_name = "IP", env = "VULNA_PANEL_HOST")]
    pub(crate) panel_host: Option<IpAddr>,

    /// Panel and control API port [default: 8090, or the port in vulna.toml].
    #[arg(long, value_name = "PORT", env = "VULNA_PANEL_PORT")]
    pub(crate) panel_port: Option<u16>,

    #[arg(
        long,
        value_name = "URL",
        env = "VULNA_FRONTEND",
        help = "Your app's frontend, usually its dev server, e.g. http://localhost:5173. Vulna serves it on the frontend port, ready to be framed in the panel's Device view"
    )]
    pub(crate) frontend: Option<String>,

    /// Address the frontend is served on [default: 127.0.0.1, or the address
    /// in vulna.toml]. Use 0.0.0.0 to open the Device view from another device.
    #[arg(long, value_name = "IP", env = "VULNA_FRONTEND_HOST")]
    pub(crate) frontend_host: Option<IpAddr>,

    /// Frontend port [default: 8070, or the port in vulna.toml].
    #[arg(long, value_name = "PORT", env = "VULNA_FRONTEND_PORT")]
    pub(crate) frontend_port: Option<u16>,

    /// Chromium for the Device view's browser [default: `[device] chromium`
    /// in vulna.toml, else the newest Chromium Playwright downloaded].
    #[arg(long, value_name = "PATH", env = "VULNA_CHROMIUM")]
    pub(crate) chromium: Option<PathBuf>,

    /// adb, for the Device view's Android devices [default: `[device] adb` in
    /// vulna.toml, else the Android SDK's, else the one on PATH].
    #[arg(long, value_name = "PATH", env = "VULNA_ADB")]
    pub(crate) adb: Option<PathBuf>,

    /// The scrcpy-server that comes with scrcpy, for Android devices
    /// [default: `[device] scrcpy_server` in vulna.toml, else
    /// `SCRCPY_SERVER_PATH`, else the one beside scrcpy or in share/scrcpy].
    #[arg(long, value_name = "PATH", env = "VULNA_SCRCPY_SERVER")]
    pub(crate) scrcpy_server: Option<PathBuf>,

    /// The idb client, for the Device view's iOS Simulators [default:
    /// `[device] idb` in vulna.toml, else the one on PATH or in ~/.local/bin].
    #[arg(long, value_name = "PATH", env = "VULNA_IDB")]
    pub(crate) idb: Option<PathBuf>,

    /// The idb companion, for iOS Simulators [default: `[device] idb_companion`
    /// in vulna.toml, else the one on PATH or Homebrew's].
    #[arg(long, value_name = "PATH", env = "VULNA_IDB_COMPANION")]
    pub(crate) idb_companion: Option<PathBuf>,

    /// Keep the Device view's screen whenever a module fires on a request.
    #[arg(long)]
    pub(crate) screenshots: bool,

    /// Keep rule and scenario edits made in the panel in memory instead of
    /// saving them to the config file.
    #[arg(long)]
    pub(crate) no_save: bool,

    /// Seed for rule probabilities, jitter and the values Mutate rules change,
    /// in the Rack and in scenarios, for reproducible runs.
    #[arg(long, value_name = "N", env = "VULNA_SEED")]
    pub(crate) seed: Option<u64>,

    /// Start armed, so rules apply right away.
    #[arg(long)]
    pub(crate) arm: bool,

    /// Capture request and response headers and bodies for the panel's body
    /// diff (the first 64 KiB of each body, or `[capture] max_body_kb`).
    #[arg(long)]
    pub(crate) capture: bool,

    /// Don't print the request log.
    #[arg(short, long)]
    pub(crate) quiet: bool,
}

impl Cli {
    /// The config file that will be read, if any.
    pub(crate) fn config_source(&self) -> Option<&Path> {
        match &self.config {
            Some(path) => Some(path),
            None => Path::new(DEFAULT_CONFIG)
                .is_file()
                .then_some(Path::new(DEFAULT_CONFIG)),
        }
    }

    /// Where rule and scenario edits are saved: the loaded config file, or
    /// `./vulna.toml`, which is created on the first edit. `None` with
    /// `--no-save`.
    pub(crate) fn save_path(&self) -> Option<PathBuf> {
        if self.no_save {
            return None;
        }
        Some(
            self.config_source()
                .map_or_else(|| PathBuf::from(DEFAULT_CONFIG), Path::to_path_buf),
        )
    }

    /// Loads the config file (if any) and applies command-line overrides.
    pub(crate) fn resolve_config(&self) -> anyhow::Result<Config> {
        let mut config = match self.config_source() {
            Some(path) => {
                Config::load(path).with_context(|| format!("invalid config {}", path.display()))?
            }
            None => Config::default(),
        };
        self.apply(&mut config);
        config.validate()?;
        check_listeners(&config)?;
        check_device_paths(&config)?;
        Ok(config)
    }

    fn apply(&self, config: &mut Config) {
        if let Some(target) = &self.target {
            let is_root = |u: &UpstreamConfig| u.prefix.trim().trim_end_matches('/').is_empty();
            if let Some(root) = config.upstreams.iter_mut().find(|u| is_root(u)) {
                root.url.clone_from(target);
            } else {
                // n names are taken at most, so one of the first n + 1 candidates is free.
                let name = (1..=config.upstreams.len() + 1)
                    .map(|n| {
                        if n == 1 {
                            "target".to_owned()
                        } else {
                            format!("target-{n}")
                        }
                    })
                    .find(|name| config.upstreams.iter().all(|u| &u.name != name))
                    .expect("a free name exists among n + 1 candidates");
                config.upstreams.push(UpstreamConfig {
                    name,
                    url: target.clone(),
                    prefix: "/".to_owned(),
                    strip_prefix: false,
                });
            }
        }
        if let Some(host) = self.host {
            config.proxy.listen.set_ip(host);
        }
        if let Some(host) = self.frontend_host {
            config.frontend.listen.set_ip(host);
        }
        if let Some(host) = self.panel_host {
            config.panel.listen.set_ip(host);
        }
        if let Some(port) = self.port {
            config.proxy.listen.set_port(port);
        }
        if let Some(port) = self.panel_port {
            config.panel.listen.set_port(port);
        }
        if let Some(url) = &self.frontend {
            config.frontend.url = Some(url.clone());
        }
        if let Some(port) = self.frontend_port {
            config.frontend.listen.set_port(port);
        }
        if self.seed.is_some() {
            config.seed = self.seed;
        }
        if self.arm {
            config.armed = true;
        }
        if self.capture {
            config.capture.enabled = true;
        }
        if let Some(path) = &self.chromium {
            config.device.chromium = Some(path.clone());
        }
        if self.screenshots {
            config.device.screenshots = true;
        }
        if let Some(path) = &self.adb {
            config.device.adb = Some(path.clone());
        }
        if let Some(path) = &self.scrcpy_server {
            config.device.scrcpy_server = Some(path.clone());
        }
        if let Some(path) = &self.idb {
            config.device.idb = Some(path.clone());
        }
        if let Some(path) = &self.idb_companion {
            config.device.idb_companion = Some(path.clone());
        }
    }
}

/// Paths named in the config or on the command line have to exist.
fn check_device_paths(config: &vulna_core::Config) -> anyhow::Result<()> {
    let named = [
        ("Chromium", config.device.chromium.as_deref()),
        ("adb", config.device.adb.as_deref()),
        ("scrcpy server", config.device.scrcpy_server.as_deref()),
        ("idb", config.device.idb.as_deref()),
        ("idb_companion", config.device.idb_companion.as_deref()),
    ];
    for (what, path) in named {
        if let Some(path) = path
            && !path.is_file()
        {
            anyhow::bail!("no {what} at {}", path.display());
        }
    }
    Ok(())
}

/// Rejects two listeners on the same port with overlapping addresses. Some
/// platforms let `0.0.0.0:p` and `127.0.0.1:p` both bind, and local requests then
/// silently reach the wrong one.
fn check_listeners(config: &Config) -> anyhow::Result<()> {
    let mut listeners = vec![
        ("proxy", config.proxy.listen, "--port"),
        ("panel", config.panel.listen, "--panel-port"),
    ];
    if config.frontend.url.is_some() {
        listeners.push(("frontend", config.frontend.listen, "--frontend-port"));
    }
    for (i, &(first, a, _)) in listeners.iter().enumerate() {
        for &(second, b, flag) in &listeners[i + 1..] {
            let overlap = a.ip() == b.ip()
                || a.ip().is_unspecified()
                || b.ip().is_unspecified()
                // `localhost` resolves to both families.
                || (a.ip().is_loopback() && b.ip().is_loopback());
            if a.port() != 0 && a.port() == b.port() && overlap {
                anyhow::bail!(
                    "the {first} ({a}) and the {second} ({b}) would share a port; pick another {flag}"
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("vulna").chain(args.iter().copied())).unwrap()
    }

    #[test]
    fn rejects_overlapping_listeners() {
        let mut config = Config::default();
        parse(&["--host", "0.0.0.0", "-p", "9000", "--panel-port", "9000"]).apply(&mut config);
        assert!(check_listeners(&config).is_err());

        let mut config = Config::default();
        parse(&["--host", "::1", "-p", "9000", "--panel-port", "9000"]).apply(&mut config);
        assert!(check_listeners(&config).is_err());

        let mut config = Config::default();
        parse(&[
            "--panel-host",
            "192.168.1.2",
            "-p",
            "9000",
            "--panel-port",
            "9000",
        ])
        .apply(&mut config);
        assert!(check_listeners(&config).is_ok());

        let mut config = Config::default();
        parse(&["-p", "0", "--panel-port", "0"]).apply(&mut config);
        assert!(check_listeners(&config).is_ok());

        let mut config = Config::default();
        parse(&["--frontend-port", "8080"]).apply(&mut config);
        assert!(check_listeners(&config).is_ok(), "no frontend, no listener");
        parse(&[
            "--frontend",
            "http://localhost:5173",
            "--frontend-port",
            "8080",
        ])
        .apply(&mut config);
        let err = check_listeners(&config).unwrap_err().to_string();
        assert!(
            err.contains("frontend") && err.contains("--frontend-port"),
            "{err}"
        );

        let mut config = Config::default();
        parse(&[
            "--frontend",
            "http://localhost:5173",
            "--frontend-port",
            "8090",
        ])
        .apply(&mut config);
        assert!(check_listeners(&config).is_err());
    }

    #[test]
    fn frontend_flags_fill_the_frontend_section() {
        let mut config =
            Config::from_toml("[frontend]\nurl = \"http://old:1\"\nlisten = \"127.0.0.1:7100\"\n")
                .unwrap();
        parse(&["--host", "0.0.0.0"]).apply(&mut config);
        assert_eq!(
            config.frontend.listen,
            "127.0.0.1:7100".parse().unwrap(),
            "--host moves only the proxy"
        );
        assert_eq!(config.frontend.url.as_deref(), Some("http://old:1"));
        parse(&[
            "--frontend",
            "http://localhost:5173",
            "--frontend-host",
            "0.0.0.0",
            "--frontend-port",
            "7200",
        ])
        .apply(&mut config);
        assert_eq!(
            config.frontend.url.as_deref(),
            Some("http://localhost:5173")
        );
        assert_eq!(config.frontend.listen, "0.0.0.0:7200".parse().unwrap());
    }

    #[test]
    fn save_path_defaults_to_vulna_toml() {
        assert_eq!(
            parse(&["-c", "team.toml"]).save_path(),
            Some(PathBuf::from("team.toml"))
        );
        assert_eq!(parse(&["-c", "team.toml", "--no-save"]).save_path(), None);
    }

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn target_adds_a_root_upstream() {
        let mut config = Config::default();
        parse(&[
            "--target",
            "http://localhost:3000",
            "-p",
            "9000",
            "--arm",
            "--seed",
            "7",
            "--capture",
            "--screenshots",
            "--chromium",
            "/opt/chrome",
            "--adb",
            "/opt/adb",
            "--scrcpy-server",
            "/opt/scrcpy-server",
            "--idb",
            "/opt/idb",
            "--idb-companion",
            "/opt/idb_companion",
        ])
        .apply(&mut config);
        assert_eq!(config.device.adb, Some(PathBuf::from("/opt/adb")));
        assert_eq!(config.device.idb, Some(PathBuf::from("/opt/idb")));
        assert_eq!(
            config.device.idb_companion,
            Some(PathBuf::from("/opt/idb_companion"))
        );
        assert_eq!(
            config.device.scrcpy_server,
            Some(PathBuf::from("/opt/scrcpy-server"))
        );
        assert!(config.device.screenshots);
        assert_eq!(config.device.chromium, Some(PathBuf::from("/opt/chrome")));
        assert_eq!(config.upstreams.len(), 1);
        assert_eq!(config.upstreams[0].url, "http://localhost:3000");
        assert_eq!(config.upstreams[0].prefix, "/");
        assert_eq!(config.proxy.listen, "127.0.0.1:9000".parse().unwrap());
        assert!(config.armed);
        assert!(config.capture.enabled);
        assert_eq!(config.seed, Some(7));
    }

    #[test]
    fn target_recognises_any_spelling_of_the_root_prefix() {
        let mut config = Config::from_toml(
            "[[upstream]]\nname = \"api\"\nurl = \"http://old\"\nprefix = \"//\"\n[[upstream]]\nname = \"target\"\nurl = \"http://t\"\nprefix = \"/t\"\n",
        )
        .unwrap();
        parse(&["-t", "http://new"]).apply(&mut config);
        assert_eq!(config.upstreams.len(), 2);
        assert_eq!(config.upstreams[0].url, "http://new");

        let mut config = Config::from_toml(
            "[[upstream]]\nname = \"target\"\nurl = \"http://t\"\nprefix = \"/t\"\n",
        )
        .unwrap();
        parse(&["-t", "http://new"]).apply(&mut config);
        assert_eq!(config.upstreams[1].name, "target-2");
    }

    #[test]
    fn target_replaces_the_root_upstream_only() {
        let mut config = Config::from_toml(
            r#"
[[upstream]]
name = "api"
url = "http://old"
[[upstream]]
name = "auth"
url = "http://auth"
prefix = "/auth"
"#,
        )
        .unwrap();
        parse(&["-t", "http://new", "--host", "0.0.0.0"]).apply(&mut config);
        assert_eq!(config.upstreams.len(), 2);
        assert_eq!(config.panel.listen, "127.0.0.1:8090".parse().unwrap());
        assert_eq!(config.upstreams[0].url, "http://new");
        assert_eq!(config.upstreams[1].url, "http://auth");
        assert_eq!(config.proxy.listen, "0.0.0.0:8080".parse().unwrap());
    }
}
