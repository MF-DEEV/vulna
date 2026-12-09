mod cli;
mod log;
mod panel;

use std::{net::SocketAddr, sync::Arc};

use anyhow::Context as _;
use clap::Parser as _;
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;
use vulna_api::{AppState, DEFAULT_EVENT_CAPACITY, FrontendInfo, ProxyInfo, UpstreamInfo};
use vulna_core::{Engine, EventSink, Tee};
use vulna_device::{Device, DeviceOptions};
use vulna_proxy::{Frontend, Proxy, Upstreams};

use crate::cli::Cli;

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("failed to start the async runtime")?;
    let result = runtime.block_on(run(cli));
    // A save stuck on a slow filesystem must not keep the process alive forever.
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    result
}

/// How long open panel and frontend requests get to finish after Ctrl-C.
const PANEL_DRAIN: std::time::Duration = std::time::Duration::from_secs(5);

async fn bind(addr: SocketAddr, what: &str) -> anyhow::Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed to bind the {what} to {addr}"))?;
    let local = listener.local_addr()?;
    Ok((listener, local))
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    let config = cli.resolve_config()?;
    let upstreams = Upstreams::new(&config.upstreams).map_err(|e| match e {
        vulna_proxy::UpstreamError::Empty => anyhow::anyhow!(
            "no upstream configured: pass --target <URL> or add an [[upstream]] to vulna.toml"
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
        ),
        cli.save_path(),
        config.scenarios.clone(),
        DEFAULT_EVENT_CAPACITY,
        Arc::clone(&device),
        shutdown.clone(),
    );

    log::banner(&log::Banner {
        proxy: &proxy_addr,
        panel: &panel_addr,
        panel_ui: panel::available(),
        upstreams: proxy.upstreams(),
        frontend: frontend.as_ref().map(|(f, _, addr)| (f, addr)),
        device: &device.status(),
        engine: &engine,
        scenarios: config.scenarios.len(),
        config: cli.config_source(),
        save: cli.save_path().as_deref(),
    });

    let mut sinks: Vec<Arc<dyn EventSink>> = vec![state.event_sink()];
    if !cli.quiet {
        sinks.push(Arc::new(log::TerminalLog::spawn()));
    }
    let sink: Arc<dyn EventSink> = Arc::new(Tee(sinks));

    let app = vulna_api::router(state).merge(panel::router(
        frontend.as_ref().map(|(_, _, addr)| addr.port()),
    ));
    let stopped = shutdown.clone().cancelled_owned();
    let panel = tokio::spawn(async move {
        vulna_api::serve(panel_listener, app, stopped)
            .await
            .context("panel failed")
    });
    let frontend = frontend.map(|(frontend, listener, _)| {
        spawn_frontend(frontend, listener, panel_addr.port(), &shutdown)
    });
    let signal = {
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            shutdown_signal().await;
            shutdown.cancel();
        })
    };

    let proxy_result = proxy
        .serve(proxy_listener, sink, shutdown.clone().cancelled_owned())
        .await;
    // The proxy only returns early on an error; make sure the rest stops too.
    shutdown.cancel();
    signal.abort();
    // The browser goes before Vulna does, with its temporary profile.
    if tokio::time::timeout(PANEL_DRAIN, device.close())
        .await
        .is_err()
    {
        tracing::warn!("the Device view's browser did not stop in time");
    }
    let panel_result = drained(panel, "panel").await;
    let frontend_result = match frontend {
        Some(task) => drained(task, "frontend").await,
        None => Ok(()),
    };
    proxy_result.context("proxy failed")?;
    panel_result?;
    frontend_result?;
    eprintln!("vulna: stopped");
    Ok(())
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
/// the config names, else what Playwright, the Android SDK, scrcpy and idb
/// installed. An Android device reaches the proxy and the frontend as its
/// own localhost, through adb; an iOS Simulator shares the Mac's network.
fn device(config: &vulna_core::Config, proxy: u16, frontend: Option<u16>) -> Arc<Device> {
    let reverse = std::iter::once(proxy).chain(frontend).collect();
    let chromium = vulna_device::chromium::find(config.device.chromium.as_deref());
    let android = vulna_device::android::find_adb(config.device.adb.as_deref()).zip(
        vulna_device::android::find_server(config.device.scrcpy_server.as_deref()),
    );
    let ios = vulna_device::ios::find_xcrun()
        .zip(vulna_device::ios::find_idb(config.device.idb.as_deref()))
        .zip(vulna_device::ios::find_companion(
            config.device.idb_companion.as_deref(),
        ))
        .map(|((xcrun, idb), companion)| vulna_device::ios::Tools {
            xcrun,
            idb,
            companion,
        });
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
) -> ProxyInfo {
    ProxyInfo {
        proxy_url: format!("http://{}", log::display_addr(proxy_addr)),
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

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}
