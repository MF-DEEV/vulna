mod cli;
mod log;

use std::sync::Arc;

use anyhow::Context as _;
use clap::Parser as _;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use vulna_core::{Engine, EventSink};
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

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("failed to start the async runtime")?
        .block_on(run(cli))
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
    let proxy = Proxy::new(Arc::clone(&engine), upstreams);

    let listen = config.proxy.listen;
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("failed to bind the proxy to {listen}"))?;
    let listen = listener.local_addr()?;

    log::banner(&listen, proxy.upstreams(), &engine, cli.config_source());

    let sink: Arc<dyn EventSink> = if cli.quiet {
        Arc::new(vulna_core::event::NoopSink)
    } else {
        Arc::new(log::TerminalLog::spawn())
    };
    proxy.serve(listener, sink, shutdown_signal()).await?;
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
