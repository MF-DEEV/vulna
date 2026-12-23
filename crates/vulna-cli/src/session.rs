//! Starting and stopping the proxy, the panel and the frontend together.

use std::{net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Context as _;
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_util::sync::CancellationToken;
use vulna_api::{AppState, DEFAULT_EVENT_CAPACITY, FrontendInfo, ProxyInfo, UpstreamInfo};
use vulna_core::{Engine, EventSink, Tee};
use vulna_device::{Device, DeviceOptions};
use vulna_proxy::{Frontend, Proxy, Upstreams};

use crate::{cli::Options, demo::Demo, log, panel};

/// How long open panel and frontend requests get to finish after Ctrl-C.
const PANEL_DRAIN: Duration = Duration::from_secs(5);

/// A running Vulna: the proxy, the panel with the control API, and the
/// frontend when there is one.
pub(crate) struct Session {
    pub(crate) state: AppState,
    pub(crate) proxy_addr: SocketAddr,
    pub(crate) panel_addr: SocketAddr,
    pub(crate) frontend_addr: Option<SocketAddr>,
    /// Cancelled when Vulna is told to stop, or when a server fails.
    pub(crate) shutdown: CancellationToken,
    device: Arc<Device>,
    proxy: JoinHandle<anyhow::Result<()>>,
    panel: JoinHandle<anyhow::Result<()>>,
    frontend: Option<JoinHandle<anyhow::Result<()>>>,
    /// The demo app, with `--demo`.
    demo: Option<JoinHandle<anyhow::Result<()>>>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("proxy", &self.proxy_addr)
            .field("panel", &self.panel_addr)
            .finish_non_exhaustive()
    }
}

async fn bind(addr: SocketAddr, what: &str) -> anyhow::Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed to bind the {what} to {addr}"))?;
    let local = listener.local_addr()?;
    Ok((listener, local))
}

impl Session {
    /// Loads the config, binds every listener, prints the banner and starts
    /// serving. `save` is where rule and scenario edits go. A run keeps
    /// stdout for its command.
    pub(crate) async fn start(
        options: &Options,
        save: Option<PathBuf>,
        run: bool,
    ) -> anyhow::Result<Self> {
        let (config, demo) = config(options).await?;
        let upstreams = Upstreams::new(&config.upstreams).map_err(|e| match e {
            vulna_proxy::UpstreamError::Empty => anyhow::anyhow!(
                "no upstream configured: pass --target <URL>, add an [[upstream]] to vulna.toml, or try vulna --demo"
            ),
            other => other.into(),
        })?;
        let frontend = frontend(&config)?;
        let engine = engine(&config)?;
        let proxy = Proxy::new(Arc::clone(&engine), upstreams);

        let (proxy_listener, proxy_addr) = bind(config.proxy.listen, "proxy").await?;
        let (panel_listener, panel_addr) = bind(config.panel.listen, "panel").await?;
        let frontend = match frontend {
            Some(frontend) => {
                let (listener, addr) = bind(config.frontend.listen, "frontend").await?;
                Some((frontend, listener, addr))
            }
            None => None,
        };

        let device = device(
            &config,
            proxy_addr.port(),
            frontend.as_ref().map(|(_, _, addr)| addr.port()),
        );
        let shutdown = CancellationToken::new();
        let state = AppState::new(
            Arc::clone(&engine),
            proxy_info(
                &proxy,
                &proxy_addr,
                frontend.as_ref().map(|(f, _, addr)| (f, addr)),
                demo.is_some(),
            ),
            save.clone(),
            config.scenarios.clone(),
            DEFAULT_EVENT_CAPACITY,
            Arc::clone(&device),
            shutdown.clone(),
        );

        log::banner(
            &log::Banner {
                proxy: &proxy_addr,
                panel: &panel_addr,
                panel_ui: panel::available(),
                upstreams: proxy.upstreams(),
                frontend: frontend.as_ref().map(|(f, _, addr)| (f, addr)),
                device: &device.status(),
                engine: &engine,
                scenarios: config.scenarios.len(),
                config: options.config_source(),
                save: save.as_deref(),
                demo: demo.is_some(),
            },
            run,
        );

        let mut sinks: Vec<Arc<dyn EventSink>> = vec![state.event_sink()];
        if !options.quiet {
            sinks.push(Arc::new(log::TerminalLog::spawn(run)));
        }
        let sink: Arc<dyn EventSink> = Arc::new(Tee(sinks));

        let app = vulna_api::router(state.clone()).merge(panel::router(
            frontend.as_ref().map(|(_, _, addr)| addr.port()),
        ));
        let stopped = shutdown.clone().cancelled_owned();
        let panel = tokio::spawn(async move {
            vulna_api::serve(panel_listener, app, stopped)
                .await
                .context("panel failed")
        });
        let frontend_addr = frontend.as_ref().map(|(_, _, addr)| *addr);
        let frontend = frontend.map(|(frontend, listener, _)| {
            spawn_frontend(frontend, listener, panel_addr.port(), &shutdown)
        });
        let proxy = {
            let shutdown = shutdown.clone();
            tokio::spawn(async move {
                let result = proxy
                    .serve(proxy_listener, sink, shutdown.clone().cancelled_owned())
                    .await
                    .context("proxy failed");
                // The proxy only returns early on an error; make sure the rest stops too.
                shutdown.cancel();
                result
            })
        };

        let demo = demo.map(|demo| demo.spawn(proxy_addr, &shutdown));

        Ok(Self {
            state,
            proxy_addr,
            panel_addr,
            frontend_addr,
            shutdown,
            device,
            proxy,
            panel,
            frontend,
            demo,
        })
    }

    /// Stops every server and waits for them, the proxy first.
    pub(crate) async fn stop(self) -> anyhow::Result<()> {
        self.shutdown.cancel();
        let proxy_result = match self.proxy.await {
            Ok(result) => result,
            Err(err) => Err(err).context("proxy task failed"),
        };
        // The browser goes before Vulna does, with its temporary profile.
        if tokio::time::timeout(PANEL_DRAIN, self.device.close())
            .await
            .is_err()
        {
            tracing::warn!("the Device view's browser did not stop in time");
        }
        let panel_result = drained(self.panel, "panel").await;
        let frontend_result = match self.frontend {
            Some(task) => drained(task, "frontend").await,
            None => Ok(()),
        };
        let demo_result = match self.demo {
            Some(task) => drained(task, "demo app").await,
            None => Ok(()),
        };
        proxy_result?;
        panel_result?;
        frontend_result?;
        demo_result
    }
}

/// The config, and with `--demo` the demo app it points at.
async fn config(options: &Options) -> anyhow::Result<(vulna_core::Config, Option<Demo>)> {
    let demo = if options.demo {
        Some(Demo::bind().await?)
    } else {
        None
    };
    let config = options.resolve_config(demo.as_ref().map(Demo::url).as_deref())?;
    Ok((config, demo))
}

/// The frontend for the Device view, when one is configured.
fn frontend(config: &vulna_core::Config) -> anyhow::Result<Option<Frontend>> {
    let Some(url) = config.frontend.url.as_deref() else {
        return Ok(None);
    };
    let frontend = Frontend::new(url).context("invalid frontend")?;
    if frontend.upstream().is_served_at(config.frontend.listen) {
        anyhow::bail!(
            "the frontend {} is Vulna's own frontend port; pass your dev server's address",
            frontend.upstream().url()
        );
    }
    Ok(Some(frontend))
}

/// The rule engine, as the config starts it.
fn engine(config: &vulna_core::Config) -> anyhow::Result<Arc<Engine>> {
    let engine = Arc::new(Engine::new(config.rule_set()?, config.seed));
    engine.set_armed(config.armed);
    engine.set_capture(config.capture.enabled);
    engine.set_max_body_bytes(config.capture.max_body_bytes());
    Ok(engine)
}

/// The Device view's browser, Android and iOS tools and screenshots: what
/// the config names, else what Playwright, the Android SDK and scrcpy
/// installed, and Xcode's simctl on a Mac. An Android device reaches the
/// proxy and the frontend as its own localhost, through adb; an iOS
/// Simulator shares the Mac's network.
fn device(config: &vulna_core::Config, proxy: u16, frontend: Option<u16>) -> Arc<Device> {
    let reverse = std::iter::once(proxy).chain(frontend).collect();
    let chromium = vulna_device::chromium::find(config.device.chromium.as_deref());
    if chromium.is_some() {
        // A browser left running by a Vulna that was killed, and its profile.
        tokio::task::spawn_blocking(vulna_device::chromium::sweep_orphans);
    }
    let android = vulna_device::android::find_adb(config.device.adb.as_deref()).zip(
        vulna_device::android::find_server(config.device.scrcpy_server.as_deref()),
    );
    let ios = vulna_device::ios::find();
    Device::new(DeviceOptions {
        chromium,
        android: android.map(|(adb, server)| vulna_device::android::Tools { adb, server }),
        reverse,
        ios,
        screenshots: config.device.screenshots,
    })
}

/// What the control API reports about the proxy and the frontend.
fn proxy_info(
    proxy: &Proxy,
    proxy_addr: &SocketAddr,
    frontend: Option<(&Frontend, &SocketAddr)>,
    demo: bool,
) -> ProxyInfo {
    ProxyInfo {
        proxy_url: format!("http://{}", log::display_addr(proxy_addr)),
        proxy_addr: *proxy_addr,
        frontend_addr: frontend.map(|(_, addr)| *addr),
        upstreams: proxy
            .upstreams()
            .iter()
            .map(|u| UpstreamInfo {
                name: u.name().to_string(),
                url: u.url(),
                prefix: u.prefix().to_owned(),
            })
            .collect(),
        // The real address, not `localhost`: the panel has to know which
        // loopback family the frontend listens on.
        frontend: frontend.map(|(frontend, addr)| FrontendInfo {
            upstream: frontend.upstream().url(),
            url: format!("http://{addr}"),
        }),
        demo,
    }
}

fn spawn_frontend(
    frontend: Frontend,
    listener: TcpListener,
    panel_port: u16,
    shutdown: &CancellationToken,
) -> JoinHandle<anyhow::Result<()>> {
    let shutdown = shutdown.clone();
    tokio::spawn(async move {
        let result = frontend
            .serve(listener, panel_port, shutdown.clone().cancelled_owned())
            .await
            .context("frontend failed");
        // Without its frontend, Vulna stops as a whole, as it does without its proxy.
        shutdown.cancel();
        result
    })
}

/// Waits for a server that was told to stop. A request stuck on a slow save
/// would otherwise hold the panel's graceful shutdown forever.
async fn drained(task: JoinHandle<anyhow::Result<()>>, what: &str) -> anyhow::Result<()> {
    if let Ok(joined) = tokio::time::timeout(PANEL_DRAIN, task).await {
        joined.with_context(|| format!("{what} task failed"))?
    } else {
        tracing::warn!("{what} did not stop in time, closing it");
        Ok(())
    }
}

/// What stopped Vulna from the outside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Interrupt,
    Terminate,
    Hangup,
}

impl Signal {
    /// The signal's number, for `128 + n` exit codes.
    pub(crate) fn number(self) -> u8 {
        match self {
            Self::Hangup => 1,
            Self::Interrupt => 2,
            Self::Terminate => 15,
        }
    }
}

/// Ctrl-C and, on Unix, SIGTERM and SIGHUP (the terminal went away),
/// listened for from creation on, so none is missed between two waits.
pub(crate) struct Signals {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
    #[cfg(unix)]
    hangup: tokio::signal::unix::Signal,
}

impl std::fmt::Debug for Signals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signals").finish_non_exhaustive()
    }
}

impl Signals {
    pub(crate) fn new() -> anyhow::Result<Self> {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            Ok(Self {
                interrupt: signal(SignalKind::interrupt())
                    .context("failed to listen for Ctrl-C")?,
                terminate: signal(SignalKind::terminate())
                    .context("failed to listen for SIGTERM")?,
                hangup: signal(SignalKind::hangup()).context("failed to listen for SIGHUP")?,
            })
        }
        #[cfg(not(unix))]
        Ok(Self {})
    }

    /// The next signal.
    pub(crate) async fn recv(&mut self) -> Signal {
        #[cfg(unix)]
        {
            tokio::select! {
                Some(()) = self.interrupt.recv() => Signal::Interrupt,
                Some(()) = self.terminate.recv() => Signal::Terminate,
                Some(()) = self.hangup.recv() => Signal::Hangup,
                else => std::future::pending().await,
            }
        }
        #[cfg(not(unix))]
        {
            match tokio::signal::ctrl_c().await {
                Ok(()) => Signal::Interrupt,
                Err(_) => std::future::pending().await,
            }
        }
    }
}
