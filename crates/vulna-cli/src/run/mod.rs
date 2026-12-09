//! `vulna run`: a scenario played around a test command, and a report of the
//! session at the end.

mod child;
mod expect;
mod output;

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
};

use tokio::sync::watch;
use vulna_api::{
    AppState,
    report::{CheckResult, CommandExit, RunEnd, RunSummary},
};
use vulna_core::{Playback, PlaybackState};

use self::{child::Child, output::Format};
pub(crate) use self::{expect::Check, output::ReportTarget};
use crate::{
    cli::{Options, RunArgs},
    session::{Session, Signal, Signals},
};

/// The `--expect` checks were not met.
pub(crate) const EXIT_CHECKS: u8 = 69;
/// Vulna itself failed: it didn't start, a server stopped, or a report
/// couldn't be written.
pub(crate) const EXIT_VULNA: u8 = 70;
/// The command was found but couldn't be started.
const EXIT_CANNOT_EXECUTE: u8 = 126;
/// The command wasn't found.
const EXIT_NOT_FOUND: u8 = 127;

/// How the run ended, before the report is made.
#[derive(Debug)]
struct Ending {
    by: RunEnd,
    command: Option<CommandExit>,
    signal: Option<Signal>,
    error: Option<(anyhow::Error, u8)>,
}

impl Ending {
    fn by(by: RunEnd) -> Self {
        Self {
            by,
            command: None,
            signal: None,
            error: None,
        }
    }

    fn failed(error: anyhow::Error, code: u8) -> Self {
        Self {
            error: Some((error, code)),
            ..Self::by(RunEnd::Error)
        }
    }
}

/// Runs `vulna run` and returns its exit code.
pub(crate) async fn run(options: Options, args: RunArgs) -> u8 {
    let mut signals = match Signals::new() {
        Ok(signals) => signals,
        Err(err) => {
            eprintln!("Error: {err:?}");
            return EXIT_VULNA;
        }
    };
    if let Some(path) = &args.ready_file {
        remove_ready_file(path);
    }
    // A run never writes the config file: tests toggling rules through the
    // control API must not leave the checkout changed.
    let session = match Session::start(&options, None).await {
        Ok(session) => session,
        Err(err) => {
            eprintln!("Error: {err:?}");
            return EXIT_VULNA;
        }
    };
    let state = session.state.clone();
    let ending = drive(&session, &args, &mut signals).await;
    // The timeline ends with the run, not with whatever still played.
    state.stop_scenario().await;
    let stopped = session.stop().await;
    if let Some(path) = &args.ready_file {
        remove_ready_file(path);
    }
    finish(&state, &args, ending, stopped)
}

/// Plays the scenario, runs the command and waits for whatever ends the run.
async fn drive(session: &Session, args: &RunArgs, signals: &mut Signals) -> Ending {
    let state = &session.state;
    let mut playback = state.watch_playback();
    if let Some(id) = &args.scenario
        && let Err(err) = state.start_scenario(id, Some(args.looping)).await
    {
        return Ending::failed(anyhow::anyhow!("can't play `{id}`: {err}"), EXIT_VULNA);
    }
    let env = match announce(session, args) {
        Ok(env) => env,
        Err(ending) => return ending,
    };
    let mut child = match spawn(args, &env) {
        Ok(child) => child,
        Err(ending) => return ending,
    };

    let mut scenario_over = args.scenario.is_none();
    let mut duration_over = args.duration.is_none();
    let duration = tokio::time::sleep(args.duration.unwrap_or_default());
    let mut duration = std::pin::pin!(duration);
    loop {
        tokio::select! {
            status = wait(child.as_mut()) => {
                let mut child = child.take().expect("only a running command exits");
                return match status {
                    Ok(status) => {
                        child.reap(args.grace, signals).await;
                        Ending {
                            command: Some(child::exit_of(status)),
                            ..Ending::by(RunEnd::Command)
                        }
                    }
                    Err(err) => Ending::failed(
                        anyhow::Error::from(err).context("failed to wait for the command"),
                        EXIT_VULNA,
                    ),
                };
            }
            () = ended(&mut playback), if !scenario_over => {
                scenario_over = true;
                if child.is_none() {
                    return Ending::by(RunEnd::Scenario);
                }
                eprintln!("vulna: the scenario ended; the proxy runs until the command exits");
            }
            () = &mut duration, if !duration_over => {
                duration_over = true;
                if !scenario_over {
                    state.stop_scenario().await;
                    scenario_over = true;
                }
                if child.is_none() {
                    return Ending::by(RunEnd::Duration);
                }
            }
            signal = signals.recv() => {
                eprintln!("vulna: {}, stopping", match signal {
                    Signal::Interrupt => "interrupted",
                    Signal::Terminate => "terminated",
                });
                let command = match child.as_mut() {
                    Some(child) => match child.stop(signal, args.grace, signals).await {
                        Ok(status) => Some(child::exit_of(status)),
                        Err(err) => {
                            tracing::warn!(error = %err, "failed to wait for the command");
                            None
                        }
                    },
                    None => None,
                };
                return Ending {
                    command,
                    signal: Some(signal),
                    ..Ending::by(RunEnd::Signal)
                };
            }
            () = session.shutdown.cancelled() => {
                // A server failed; its error comes from `Session::stop`.
                let command = match child.as_mut() {
                    Some(child) => child
                        .stop(Signal::Terminate, args.grace, signals)
                        .await
                        .ok()
                        .map(child::exit_of),
                    None => None,
                };
                return Ending {
                    command,
                    ..Ending::by(RunEnd::Error)
                };
            }
        }
    }
}

/// Prints the ready line and writes the ready file. Returns the variables
/// that tell the command where Vulna is.
fn announce(session: &Session, args: &RunArgs) -> Result<Vec<(&'static str, String)>, Ending> {
    let proxy_url = url(session.proxy_addr);
    let panel_url = url(session.panel_addr);
    let frontend_url = session.frontend_addr.map(url);
    if let Some(path) = &args.ready_file {
        let ready = serde_json::json!({
            "proxy_url": proxy_url,
            "panel_url": panel_url,
            "frontend_url": frontend_url,
            "pid": std::process::id(),
        });
        write_ready_file(path, &ready).map_err(|err| {
            Ending::failed(
                anyhow::Error::from(err)
                    .context(format!("failed to write the ready file {}", path.display())),
                EXIT_VULNA,
            )
        })?;
    }
    match &args.scenario {
        Some(id) => eprintln!("vulna: ready, playing {id}, proxy {proxy_url}, panel {panel_url}"),
        None => eprintln!("vulna: ready, proxy {proxy_url}, panel {panel_url}"),
    }
    let mut env = vec![
        ("VULNA_PROXY_URL", proxy_url),
        ("VULNA_PANEL_URL", panel_url),
    ];
    env.extend(frontend_url.map(|url| ("VULNA_FRONTEND_URL", url)));
    Ok(env)
}

/// Starts the command, if there is one.
fn spawn(args: &RunArgs, env: &[(&str, String)]) -> Result<Option<Child>, Ending> {
    if args.command.is_empty() {
        return Ok(None);
    }
    Child::spawn(&args.command, env).map(Some).map_err(|err| {
        let code = if err.kind() == io::ErrorKind::NotFound {
            EXIT_NOT_FOUND
        } else {
            EXIT_CANNOT_EXECUTE
        };
        let command = args.command[0].to_string_lossy().into_owned();
        Ending::failed(
            anyhow::Error::from(err).context(format!("failed to run `{command}`")),
            code,
        )
    })
}

async fn wait(child: Option<&mut Child>) -> io::Result<std::process::ExitStatus> {
    match child {
        Some(child) => child.wait().await,
        None => std::future::pending().await,
    }
}

/// Resolves once the player stops.
async fn ended(playback: &mut watch::Receiver<Playback>) {
    let _ = playback
        .wait_for(|p| p.state == PlaybackState::Stopped)
        .await;
}

/// Makes the report, writes it and works out the exit code.
fn finish(state: &AppState, args: &RunArgs, ending: Ending, stopped: anyhow::Result<()>) -> u8 {
    let mut failed = None;
    if let Some((err, code)) = ending.error {
        eprintln!("Error: {err:?}");
        failed = Some(code);
    }
    if let Err(err) = stopped {
        eprintln!("Error: {err:?}");
        failed.get_or_insert(EXIT_VULNA);
    }
    if ending.by == RunEnd::Error {
        failed.get_or_insert(EXIT_VULNA);
    }

    let mut report = state.report();
    let checks: Vec<CheckResult> = args.expect.iter().map(|c| c.evaluate(&report)).collect();
    let command_code = ending.command.map(child::exit_code).filter(|&c| c != 0);
    let code = if let Some(signal) = ending.signal {
        128 + signal.number()
    } else if let Some(code) = failed {
        code
    } else if let Some(code) = command_code {
        code
    } else if checks.iter().any(|c| !c.passed) {
        EXIT_CHECKS
    } else {
        0
    };
    report.run = Some(RunSummary {
        scenario: args.scenario.clone(),
        ended_by: if failed.is_some() && ending.signal.is_none() {
            RunEnd::Error
        } else {
            ending.by
        },
        command: ending.command,
        checks,
        exit_code: code,
        har: args
            .report
            .iter()
            .find(|t| t.format == Format::Har)
            .map(|t| t.path.display().to_string()),
    });

    let t = &report.totals;
    eprintln!(
        "vulna: {} requests, {} disturbed, {} failed, p95 {} ms",
        t.requests, t.disturbed, t.failed, t.latency.p95_ms
    );
    for check in report.run.iter().flat_map(|r| &r.checks) {
        if !check.passed {
            eprintln!("vulna: expected {}, got {}", check.expect, check.actual);
        }
    }
    let mut code = code;
    for target in &args.report {
        match output::write(target, &report, state) {
            Ok(()) => eprintln!("vulna: wrote {}", target.path.display()),
            Err(err) => {
                eprintln!("Error: {err:?}");
                if ending.signal.is_none() {
                    code = EXIT_VULNA;
                }
            }
        }
    }
    code
}

/// An address to reach a listener at: loopback for one that listens on
/// every address.
fn url(addr: SocketAddr) -> String {
    let ip = match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    format!("http://{}", SocketAddr::new(ip, addr.port()))
}

/// Writes the ready file whole, so a reader never sees half of it.
fn write_ready_file(path: &Path, ready: &serde_json::Value) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    std::fs::write(&temp, format!("{ready}\n"))?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

fn remove_ready_file(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => tracing::warn!(error = %err, "failed to remove the ready file"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_reach_the_listener() {
        assert_eq!(
            url("0.0.0.0:8080".parse().unwrap()),
            "http://127.0.0.1:8080"
        );
        assert_eq!(url("[::]:8080".parse().unwrap()), "http://[::1]:8080");
        assert_eq!(
            url("192.168.1.2:80".parse().unwrap()),
            "http://192.168.1.2:80"
        );
        assert_eq!(url("[::1]:9".parse().unwrap()), "http://[::1]:9");
    }

    #[test]
    fn command_exit_codes_follow_the_shell() {
        let exit = |code, signal| child::exit_code(CommandExit { code, signal });
        assert_eq!(exit(Some(3), None), 3);
        assert_eq!(exit(None, Some(9)), 137);
        assert_eq!(exit(None, Some(15)), 143);
        assert_eq!(exit(Some(256), None), 1, "never a failure read as success");
    }
}
