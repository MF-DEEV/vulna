//! The test command, in a process group of its own so that everything it
//! starts can be stopped with it.

use std::{
    ffi::OsString,
    io::{self, IsTerminal as _},
    process::{ExitStatus, Stdio},
    time::Duration,
};

use tokio::{process::Command, time::Instant};
use vulna_api::report::CommandExit;

use crate::session::{Signal, Signals};

/// How often a process group that should be gone is looked at again.
const POLL: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub(crate) struct Child {
    process: tokio::process::Child,
    group: group::Group,
}

impl Child {
    /// Starts `argv` with `env` added to Vulna's own environment.
    pub(crate) fn spawn(argv: &[OsString], env: &[(&str, String)]) -> io::Result<Self> {
        let (program, rest) = argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no command"))?;
        let mut command = Command::new(program);
        command
            .args(rest)
            .envs(env.iter().map(|(k, v)| (k, v)))
            // The command's process group isn't the terminal's, so reading
            // the terminal, or setting it up, would stop the command for good.
            .stdin(if io::stdin().is_terminal() {
                Stdio::null()
            } else {
                Stdio::inherit()
            })
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        group::isolate(&mut command);
        let process = command.spawn()?;
        let group = group::Group::of(&process);
        Ok(Self { process, group })
    }

    pub(crate) async fn wait(&mut self) -> io::Result<ExitStatus> {
        self.process.wait().await
    }

    /// Stops the command: `signal` to its process group, SIGTERM to what is
    /// left once the command exits, then SIGKILL to whatever is still there
    /// once `grace` runs out, or at once on another signal.
    pub(crate) async fn stop(
        &mut self,
        signal: Signal,
        grace: Duration,
        signals: &mut Signals,
    ) -> io::Result<ExitStatus> {
        let deadline = Instant::now() + grace;
        self.group.send(signal);
        let status = tokio::select! {
            status = self.process.wait() => Some(status?),
            () = tokio::time::sleep_until(deadline) => None,
            _ = signals.recv() => None,
        };
        let status = if let Some(status) = status {
            // Background jobs of a shell ignore SIGINT, so what outlives the
            // command after Ctrl-C gets SIGTERM before the grace runs out.
            if signal == Signal::Interrupt && self.group.alive() {
                self.group.send(Signal::Terminate);
            }
            let _ = self.group.drain(deadline, signals).await;
            status
        } else {
            self.group.kill();
            let _ = self.process.start_kill();
            self.process.wait().await?
        };
        Ok(status)
    }

    /// After the command exited on its own: ends what it left running in its
    /// process group, with SIGTERM and then, after `grace`, SIGKILL. Returns
    /// a signal Vulna got meanwhile.
    pub(crate) async fn reap(&mut self, grace: Duration, signals: &mut Signals) -> Option<Signal> {
        if !self.group.alive() {
            return None;
        }
        self.group.send(Signal::Terminate);
        self.group.drain(Instant::now() + grace, signals).await
    }
}

/// How the command ended, for the report and the exit code.
pub(crate) fn exit_of(status: ExitStatus) -> CommandExit {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None;
    CommandExit {
        code: status.code(),
        signal,
    }
}

/// The exit code a shell would give: the command's own, or 128 plus the
/// signal that killed it.
pub(crate) fn exit_code(exit: CommandExit) -> u8 {
    match (exit.code, exit.signal) {
        (Some(code), _) => u8::try_from(code).unwrap_or(1),
        (None, Some(signal)) => u8::try_from(128 + (signal & 0x7f)).unwrap_or(1),
        (None, None) => 1,
    }
}

#[cfg(unix)]
mod group {
    use rustix::process::{Pid, Signal as Sig, kill_process_group, test_kill_process_group};
    use tokio::time::Instant;

    use super::POLL;
    use crate::session::{Signal, Signals};

    /// The command's process group, whose id is the command's pid.
    #[derive(Debug)]
    pub(super) struct Group(Option<Pid>);

    pub(super) fn isolate(command: &mut tokio::process::Command) {
        command.process_group(0);
    }

    impl Group {
        pub(super) fn of(process: &tokio::process::Child) -> Self {
            Self(
                process
                    .id()
                    .and_then(|id| i32::try_from(id).ok())
                    .and_then(Pid::from_raw),
            )
        }

        pub(super) fn send(&self, signal: Signal) {
            let signal = match signal {
                Signal::Interrupt => Sig::INT,
                Signal::Terminate => Sig::TERM,
                Signal::Hangup => Sig::HUP,
            };
            self.raw(signal);
        }

        pub(super) fn kill(&self) {
            self.raw(Sig::KILL);
        }

        fn raw(&self, signal: Sig) {
            if let Some(pid) = self.0
                && let Err(err) = kill_process_group(pid, signal)
                && err != rustix::io::Errno::SRCH
            {
                tracing::warn!(error = %err, "failed to signal the command's process group");
            }
        }

        /// Some process is still in the group.
        pub(super) fn alive(&self) -> bool {
            self.0
                .is_some_and(|pid| test_kill_process_group(pid).is_ok())
        }

        /// Waits for the group to empty until `deadline`, or until another
        /// signal, then kills what is left.
        pub(super) async fn drain(
            &self,
            deadline: Instant,
            signals: &mut Signals,
        ) -> Option<Signal> {
            let mut interrupted = None;
            while self.alive() && interrupted.is_none() && Instant::now() < deadline {
                tokio::select! {
                    () = tokio::time::sleep(POLL) => {}
                    signal = signals.recv() => interrupted = Some(signal),
                }
            }
            if self.alive() {
                self.kill();
            }
            interrupted
        }
    }
}

/// Without process groups, only the command itself is stopped.
#[cfg(not(unix))]
mod group {
    use tokio::time::Instant;

    use crate::session::{Signal, Signals};

    #[derive(Debug)]
    pub(super) struct Group;

    pub(super) fn isolate(_: &mut tokio::process::Command) {}

    impl Group {
        pub(super) fn of(_: &tokio::process::Child) -> Self {
            Self
        }

        pub(super) fn send(&self, _: Signal) {}

        pub(super) fn kill(&self) {}

        pub(super) fn alive(&self) -> bool {
            false
        }

        pub(super) async fn drain(&self, _: Instant, _: &mut Signals) -> Option<Signal> {
            None
        }
    }
}
