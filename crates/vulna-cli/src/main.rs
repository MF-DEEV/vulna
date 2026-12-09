mod cli;
mod log;
mod panel;
mod run;
mod session;

use std::process::ExitCode;

use anyhow::Context as _;
use clap::Parser as _;
use tracing_subscriber::EnvFilter;

use crate::{
    cli::{Cli, Command, Options},
    session::{Session, Signals},
};

fn main() -> ExitCode {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("failed to start the async runtime")
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("Error: {err:?}");
            return match cli.command {
                None => ExitCode::FAILURE,
                Some(Command::Run(_)) => ExitCode::from(run::EXIT_VULNA),
            };
        }
    };
    let code = match cli.command {
        None => match runtime.block_on(serve(&cli.options)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Error: {err:?}");
                ExitCode::FAILURE
            }
        },
        Some(Command::Run(args)) => ExitCode::from(runtime.block_on(run::run(cli.options, args))),
    };
    // A save stuck on a slow filesystem must not keep the process alive forever.
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    code
}

/// Runs until Ctrl-C or SIGTERM, or until a server fails.
async fn serve(options: &Options) -> anyhow::Result<()> {
    // Listening before the banner goes out, so a signal sent as soon as it
    // shows stops Vulna cleanly instead of killing it.
    let mut signals = Signals::new()
        .inspect_err(|err| tracing::error!(error = %err, "failed to listen for signals"))
        .ok();
    let session = Session::start(options, options.save_path(), false).await?;
    let signal = async {
        match &mut signals {
            Some(signals) => {
                signals.recv().await;
            }
            None => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        () = signal => {}
        () = session.shutdown.cancelled() => {}
    }
    session.stop().await?;
    eprintln!("vulna: stopped");
    Ok(())
}
