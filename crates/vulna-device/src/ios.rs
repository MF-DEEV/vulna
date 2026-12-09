//! iOS Simulators, shown with `simctl`.
//!
//! Vulna takes screenshots of the simulator one after another with `simctl
//! io screenshot`, about three a second, shrinks them with `sips` and
//! records them as JPEG frames, as it does Chromium's. A screenshot shows the
//! screen as it was about halfway through the call (measured against
//! requests that changed the screen during one: always between 50% and 64%
//! of the way), so each frame is timed at the call's midpoint. The simulator
//! shares the Mac's network, so the app on it reaches Vulna's ports as
//! `localhost`, and `simctl openurl` opens addresses in its Safari. There is
//! no input: Apple's tools offer none.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use tokio::{
    process::Command,
    sync::{Mutex, mpsc, oneshot},
    task::JoinHandle,
};
use ts_rs::TS;

use crate::cleanup::Busy;

/// How long a simulator gets to boot.
const BOOT_TIMEOUT: Duration = Duration::from_secs(180);
/// How long a `simctl` or `sips` call gets.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// The longest side of a recorded frame, in pixels: an iPhone's 1206x2622
/// screen becomes 602x1310, about half a phone's pixels at 2x.
const MAX_SIDE: &str = "1310";
const JPEG_QUALITY: &str = "75";
/// Screenshots taken in a row that may fail before the screen counts as
/// gone.
const MAX_FAILURES: u32 = 5;

/// An iOS Simulator `simctl` knows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IosDevice {
    pub udid: String,
    pub name: String,
    /// Such as `iOS 26.5`.
    pub runtime: String,
    /// `Booted`, `Shutdown`, `Booting` and so on.
    pub state: String,
}

/// What showing a simulator needs: Xcode's `simctl`, and `sips`, which
/// comes with macOS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    pub simctl: PathBuf,
    pub sips: PathBuf,
}

/// `simctl` from the Xcode `xcode-select` picks (or `DEVELOPER_DIR`), and
/// `sips`, on a Mac. Only the command line tools, or none, is no Xcode:
/// `simctl` comes with Xcode alone.
#[must_use]
pub fn find() -> Option<Tools> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let sips = PathBuf::from("/usr/bin/sips");
    let developer = std::env::var_os("DEVELOPER_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            // Asks nothing of the user: without developer tools it fails.
            let out = std::process::Command::new("/usr/bin/xcode-select")
                .arg("--print-path")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())?;
            let path = String::from_utf8(out.stdout).ok()?;
            Some(PathBuf::from(path.trim()))
        })?;
    let simctl = developer.join("usr/bin/simctl");
    (simctl.is_file() && sips.is_file()).then_some(Tools { simctl, sips })
}

/// The iOS Simulators `simctl` can run, booted ones first.
pub async fn devices(simctl: &Path) -> Result<Vec<IosDevice>, String> {
    let out = run(
        simctl,
        &["list", "devices", "available", "-j"],
        "simctl list",
    )
    .await?;
    let mut devices = parse_devices(&out)?;
    devices.sort_by_key(|d| d.state != "Booted");
    Ok(devices)
}

fn parse_devices(json: &str) -> Result<Vec<IosDevice>, String> {
    #[derive(Deserialize)]
    struct List {
        devices: std::collections::BTreeMap<String, Vec<Entry>>,
    }
    #[derive(Deserialize)]
    struct Entry {
        udid: String,
        name: String,
        state: String,
        #[serde(rename = "isAvailable", default = "yes")]
        available: bool,
    }
    fn yes() -> bool {
        true
    }
    let list: List =
        serde_json::from_str(json).map_err(|e| format!("simctl's device list: {e}"))?;
    Ok(list
        .devices
        .into_iter()
        .filter_map(|(runtime, entries)| Some((runtime_name(&runtime)?, entries)))
        .flat_map(|(runtime, entries)| {
            entries
                .into_iter()
                .filter(|e| e.available)
                .map(move |e| IosDevice {
                    udid: e.udid,
                    name: e.name,
                    runtime: runtime.clone(),
                    state: e.state,
                })
        })
        .collect())
}

/// `iOS 26.5` for `com.apple.CoreSimulator.SimRuntime.iOS-26-5`; `None`
/// for watchOS, tvOS and visionOS.
fn runtime_name(id: &str) -> Option<String> {
    let version = id.rsplit('.').next()?.strip_prefix("iOS-")?;
    Some(format!("iOS {}", version.replace('-', ".")))
}

/// The one booted simulator, else the only one there is.
pub fn only_device(devices: &[IosDevice]) -> Result<&IosDevice, String> {
    let booted: Vec<&IosDevice> = devices.iter().filter(|d| d.state == "Booted").collect();
    match (booted.as_slice(), devices) {
        ([one], _) => Ok(one),
        ([], [one]) => Ok(one),
        ([], []) => Err("no iOS Simulator found; create one in Xcode".to_owned()),
        _ => Err("several iOS Simulators; pick one".to_owned()),
    }
}

/// A frame of the simulator's screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    /// Unix milliseconds the screen looked like this: the middle of the
    /// screenshot call.
    pub at_ms: u64,
    pub jpeg: Bytes,
}

/// A simulator being shown. Dropping it stops the screenshots, and shuts the
/// simulator down when Vulna booted it.
#[derive(Debug)]
pub struct Simulator {
    pub udid: String,
    pub name: String,
    tools: Tools,
    shooting: Mutex<Option<JoinHandle<()>>>,
    booted: Mutex<Option<Booted>>,
}

impl Simulator {
    /// Boots `device` if it isn't running and starts taking screenshots of
    /// it. They arrive on the receiver until the screen can't be read.
    pub async fn start(
        tools: &Tools,
        device: &IosDevice,
    ) -> Result<(Self, mpsc::Receiver<Result<Shot, String>>), String> {
        let booted = boot_whole(tools, device).await?;
        let dir = tempfile::Builder::new()
            .prefix("vulna-simulator-")
            .tempdir()
            .map_err(|e| format!("no temporary folder for screenshots: {e}"))?;
        // The first screenshot says whether the screen can be read at all. A
        // simulator that has only just booted may refuse one or two.
        let mut first = shoot(tools, &device.udid, dir.path(), 0).await;
        for _ in 0..2 {
            if first.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            first = shoot(tools, &device.udid, dir.path(), 0).await;
        }
        let first = first?;
        let (shots, received) = mpsc::channel(8);
        let _ = shots.try_send(Ok(first));
        let shooting = tokio::spawn(keep_shooting(
            tools.clone(),
            device.udid.clone(),
            dir,
            shots,
        ));
        Ok((
            Self {
                udid: device.udid.clone(),
                name: device.name.clone(),
                tools: tools.clone(),
                shooting: Mutex::new(Some(shooting)),
                booted: Mutex::new(booted),
            },
            received,
        ))
    }

    /// Opens `url` in the simulator's Safari.
    pub async fn open(&self, url: &str) -> Result<(), String> {
        run(
            &self.tools.simctl,
            &["openurl", &self.udid, url],
            "simctl openurl",
        )
        .await
        .map(drop)
    }

    /// Stops the screenshots, and shuts the simulator down when Vulna booted
    /// it.
    pub async fn stop(&self) {
        if let Some(shooting) = self.shooting.lock().await.take() {
            shooting.abort();
            let _ = shooting.await;
        }
        if let Some(mut booted) = self.booted.lock().await.take() {
            booted.shut_down().await;
        }
    }
}

#[cfg(test)]
impl Simulator {
    /// A simulator that was never started, whose tools do nothing.
    pub(crate) fn idle(udid: &str) -> Self {
        Self {
            udid: udid.to_owned(),
            name: "test".to_owned(),
            tools: Tools {
                simctl: PathBuf::from("/usr/bin/false"),
                sips: PathBuf::from("/usr/bin/false"),
            },
            shooting: Mutex::new(None),
            booted: Mutex::new(None),
        }
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        if let Some(shooting) = self.shooting.get_mut().take() {
            shooting.abort();
        }
    }
}

/// Takes screenshots one after another until nobody listens or several
/// fail in a row. Each is shrunk while the next one is taken, in this one
/// task, so stopping it stops both, before the folder goes.
async fn keep_shooting(
    tools: Tools,
    udid: String,
    dir: tempfile::TempDir,
    shots: mpsc::Sender<Result<Shot, String>>,
) {
    let mut failures = 0;
    let mut turn = 1u64;
    let mut taken: Option<(u64, PathBuf)> = None;
    loop {
        let previous = taken.take();
        let (next, shrunk) = tokio::join!(take(&tools, &udid, dir.path(), turn), async {
            match &previous {
                Some((at_ms, path)) => Some(shrink(&tools, path, *at_ms).await),
                None => None,
            }
        });
        turn += 1;
        if let Some(shot) = shrunk
            && !send(&shots, shot, &mut failures).await
        {
            return;
        }
        match next {
            Ok(next) => taken = Some(next),
            Err(err) => {
                if !send(&shots, Err(err), &mut failures).await {
                    return;
                }
            }
        }
    }
}

/// Passes a screenshot on, or counts a failure; false once it's over.
async fn send(
    shots: &mpsc::Sender<Result<Shot, String>>,
    shot: Result<Shot, String>,
    failures: &mut u32,
) -> bool {
    match shot {
        Ok(shot) => {
            *failures = 0;
            shots.send(Ok(shot)).await.is_ok()
        }
        Err(err) => {
            *failures += 1;
            if *failures < MAX_FAILURES {
                // A simulator still starting up can refuse a few.
                tokio::time::sleep(Duration::from_millis(200)).await;
                return !shots.is_closed();
            }
            let _ = shots
                .send(Err(format!("the simulator's screen can't be read: {err}")))
                .await;
            false
        }
    }
}

/// One screenshot, shrunk.
async fn shoot(tools: &Tools, udid: &str, dir: &Path, turn: u64) -> Result<Shot, String> {
    let (at_ms, path) = take(tools, udid, dir, turn).await?;
    shrink(tools, &path, at_ms).await
}

/// Takes a screenshot into `dir`, timed at the middle of the call. Files
/// take turns among three names, so the one being shrunk is never
/// overwritten.
async fn take(tools: &Tools, udid: &str, dir: &Path, turn: u64) -> Result<(u64, PathBuf), String> {
    let path = dir.join(format!("screen-{}.jpg", turn % 3));
    let file = path.to_string_lossy();
    let before = now_ms();
    run(
        &tools.simctl,
        &["io", udid, "screenshot", "--type=jpeg", &file],
        "simctl io screenshot",
    )
    .await?;
    let after = now_ms();
    Ok((before + (after.saturating_sub(before)) / 2, path))
}

/// Shrinks a screenshot to [`MAX_SIDE`] and reads it.
async fn shrink(tools: &Tools, path: &Path, at_ms: u64) -> Result<Shot, String> {
    let out = path.with_extension("small.jpg");
    let (from, to) = (path.to_string_lossy(), out.to_string_lossy());
    run(
        &tools.sips,
        &[
            "-Z",
            MAX_SIDE,
            "-s",
            "format",
            "jpeg",
            "-s",
            "formatOptions",
            JPEG_QUALITY,
            &from,
            "--out",
            &to,
        ],
        "sips",
    )
    .await?;
    let jpeg = tokio::task::spawn_blocking(move || std::fs::read(out))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("could not read the screenshot: {e}"))?;
    Ok(Shot {
        at_ms,
        jpeg: jpeg.into(),
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// A simulator Vulna booted, shut down again when dropped (a cancelled
/// start, say), on a thread of its own.
#[derive(Debug)]
struct Booted {
    simctl: PathBuf,
    udid: Option<String>,
}

impl Booted {
    async fn shut_down(&mut self) {
        if let Some(udid) = self.udid.take() {
            let _ = run(&self.simctl, &["shutdown", &udid], "simctl shutdown").await;
        }
    }
}

impl Drop for Booted {
    fn drop(&mut self) {
        let Some(udid) = self.udid.take() else {
            return;
        };
        let simctl = self.simctl.clone();
        let busy = Busy::new();
        std::thread::spawn(move || {
            let _busy = busy;
            let _ = std::process::Command::new(simctl)
                .args(["shutdown", &udid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }
}

/// Boots `device` unless it runs, or is booting, already: only a simulator
/// Vulna booted itself is shut down again. A start that goes away while it
/// boots shuts it down at once, not after the boot, so a start right after
/// finds it shut down (or shutting down, which it waits out).
async fn boot_whole(tools: &Tools, device: &IosDevice) -> Result<Option<Booted>, String> {
    match device.state.as_str() {
        "Booted" => return Ok(None),
        // Someone else is booting it.
        "Booting" => {
            return wait_booted(&tools.simctl, &device.udid)
                .await
                .map(|()| None);
        }
        _ => {}
    }
    let (simctl, udid) = (tools.simctl.clone(), device.udid.clone());
    let (mut done, booted) = oneshot::channel();
    let busy = Busy::new();
    tokio::spawn(async move {
        let _busy = busy;
        let outcome = tokio::select! {
            outcome = boot(&simctl, &udid) => outcome,
            () = done.closed() => Err(String::new()),
        };
        // With nobody waiting any more, a simulator Vulna booted goes again.
        if let Err(Ok(Some(mut guard))) = done.send(outcome) {
            guard.shut_down().await;
        }
    });
    booted
        .await
        .map_err(|_| "booting the simulator stopped".to_owned())?
}

/// Boots the simulator and waits until it has. `None` when someone else
/// booted it meanwhile; a failed or cut-short boot of Vulna's own shuts it
/// down again (the guard's drop does, when cut short).
async fn boot(simctl: &Path, udid: &str) -> Result<Option<Booted>, String> {
    wait_while(simctl, udid, "Shutting Down").await;
    // Armed before the boot: a boot cut short may still go on.
    let mut guard = Booted {
        simctl: simctl.to_path_buf(),
        udid: Some(udid.to_owned()),
    };
    if let Err(err) = run(simctl, &["boot", udid], "simctl boot").await {
        let state = device_state(simctl, udid).await;
        if err.contains("in current state") {
            // Someone else booted it meanwhile: not Vulna's to shut down.
            guard.udid = None;
            if matches!(state.as_deref(), Some("Booted" | "Booting")) {
                return wait_booted(simctl, udid).await.map(|()| None);
            }
            return Err(err);
        }
        // A boot that didn't answer in time may still be going: it's
        // Vulna's, and the guard shuts it down if it doesn't finish.
        if state.as_deref() != Some("Booting") {
            return Err(err);
        }
    }
    match wait_booted(simctl, udid).await {
        Ok(()) => Ok(Some(guard)),
        Err(err) => {
            guard.shut_down().await;
            Err(err)
        }
    }
}

/// Waits until the simulator has booted.
async fn wait_booted(simctl: &Path, udid: &str) -> Result<(), String> {
    let waited = Command::new(simctl)
        .args(["bootstatus", udid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    match tokio::time::timeout(BOOT_TIMEOUT, waited).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(_) => Err("the simulator did not boot".to_owned()),
        Err(_) => Err("the simulator took too long to boot".to_owned()),
    }
}

/// Waits, up to half a minute, while the simulator is in `state`.
async fn wait_while(simctl: &Path, udid: &str, state: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while device_state(simctl, udid).await.as_deref() == Some(state)
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn device_state(simctl: &Path, udid: &str) -> Option<String> {
    devices(simctl)
        .await
        .ok()?
        .into_iter()
        .find(|d| d.udid == udid)
        .map(|d| d.state)
}

/// Runs a tool to the end, its output on success and its complaint on
/// failure.
async fn run(program: &Path, args: &[&str], name: &str) -> Result<String, String> {
    let call = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(CALL_TIMEOUT, call)
        .await
        .map_err(|_| format!("{name} did not answer"))?
        .map_err(|e| format!("could not run {name}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said = last_error(&said);
    Err(if said.is_empty() {
        format!("{name} failed")
    } else {
        format!("{name} failed: {said}")
    })
}

/// The line worth showing from a tool's complaint: the last one that isn't
/// an Objective-C runtime warning.
fn last_error(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("objc["))
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_ios_simulators() {
        let json = r#"{"devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [
                {"udid": "A", "name": "iPhone 17", "state": "Shutdown", "isAvailable": true},
                {"udid": "B", "name": "Gone", "state": "Shutdown", "isAvailable": false}
            ],
            "com.apple.CoreSimulator.SimRuntime.watchOS-12-0": [
                {"udid": "W", "name": "Watch", "state": "Booted", "isAvailable": true}
            ]
        }}"#;
        let devices = parse_devices(json).unwrap();
        assert_eq!(
            devices,
            [IosDevice {
                udid: "A".into(),
                name: "iPhone 17".into(),
                runtime: "iOS 26.5".into(),
                state: "Shutdown".into(),
            }]
        );
        assert!(parse_devices("not json").is_err());
    }

    #[test]
    fn picks_the_booted_simulator() {
        let device = |udid: &str, state: &str| IosDevice {
            udid: udid.into(),
            name: udid.into(),
            runtime: "iOS 26.5".into(),
            state: state.into(),
        };
        let a = device("A", "Shutdown");
        let b = device("B", "Booted");
        assert_eq!(only_device(&[a.clone(), b.clone()]).unwrap().udid, "B");
        assert_eq!(only_device(std::slice::from_ref(&a)).unwrap().udid, "A");
        assert!(only_device(&[a.clone(), device("C", "Shutdown")]).is_err());
        assert!(only_device(&[b.clone(), device("C", "Booted")]).is_err());
        assert!(only_device(&[]).is_err());
    }

    #[test]
    fn shows_the_line_that_says_what_went_wrong() {
        let said = "objc[1]: Class X is implemented in both\nAn error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=405):\nUnable to boot device in current state: Booted\n\n";
        assert_eq!(
            last_error(said),
            "Unable to boot device in current state: Booted"
        );
        assert_eq!(
            runtime_name("com.apple.CoreSimulator.SimRuntime.iOS-27-0").as_deref(),
            Some("iOS 27.0")
        );
        assert_eq!(
            runtime_name("com.apple.CoreSimulator.SimRuntime.tvOS-26-0"),
            None
        );
    }
}
