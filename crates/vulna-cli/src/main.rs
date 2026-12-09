mod cli;
mod log;
mod panel;

use std::{net::SocketAddr, sync::Arc};

use anyhow::Context as _;
use clap::Parser as _;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;
use vulna_api::{AppState, DEFAULT_EVENT_CAPACITY, ProxyInfo, UpstreamInfo};
use vulna_core::{Engine, EventSink, Tee};
use vulna_proxy::{Proxy, Upstreams};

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

/// How long open panel requests get to finish after Ctrl-C.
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
    let rules = config.rule_set()?;
    let upstreams = Upstreams::new(&config.upstreams).map_err(|e| match e {
        vulna_proxy::UpstreamError::Empty => anyhow::anyhow!(
            "no upstream configured: pass --target <URL> or add an [[upstream]] to vulna.toml"
        ),
        other => other.into(),
    })?;

    let engine = Arc::new(Engine::new(rules, config.seed));
    engine.set_armed(config.armed);
    engine.set_capture(config.capture.enabled);
    engine.set_max_body_bytes(config.capture.max_body_bytes());
    let proxy = Proxy::new(Arc::clone(&engine), upstreams);

    let (proxy_listener, proxy_addr) = bind(config.proxy.listen, "proxy").await?;
    let (panel_listener, panel_addr) = bind(config.panel.listen, "panel").await?;

    let shutdown = CancellationToken::new();
    let state = AppState::new(
        Arc::clone(&engine),
        ProxyInfo {
            proxy_url: format!("http://{}", log::display_addr(&proxy_addr)),
            upstreams: proxy
                .upstreams()
                .iter()
                .map(|u| UpstreamInfo {
                    name: u.name().to_string(),
                    url: u.url(),
                    prefix: u.prefix().to_owned(),
                })
                .collect(),
        },
        cli.save_path(),
        config.scenarios.clone(),
        DEFAULT_EVENT_CAPACITY,
        shutdown.clone(),
    );

    log::banner(&log::Banner {
        proxy: &proxy_addr,
        panel: &panel_addr,
        panel_ui: panel::available(),
        upstreams: proxy.upstreams(),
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

    let panel = tokio::spawn(vulna_api::serve(
        panel_listener,
        vulna_api::router(state).merge(panel::router()),
        shutdown.clone().cancelled_owned(),
    ));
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
    // The proxy only returns early on an error; make sure the panel stops too.
    shutdown.cancel();
    signal.abort();
    // A request stuck on a slow save would hold the panel's graceful shutdown.
    let panel_result = if let Ok(joined) = tokio::time::timeout(PANEL_DRAIN, panel).await {
        joined.context("panel task failed")?
    } else {
        tracing::warn!("panel did not stop in time, closing it");
        Ok(())
    };
    proxy_result.context("proxy failed")?;
    panel_result.context("panel failed")?;
    eprintln!("vulna: stopped");
    Ok(())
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
