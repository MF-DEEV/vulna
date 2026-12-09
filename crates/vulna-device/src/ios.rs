//! iOS Simulators, mirrored with idb.
//!
//! Vulna starts an `idb_companion` of its own for the simulator, on a port
//! the system picks, and drives it with the `idb` client: `video-stream`
//! brings the screen as H.264 (Annex B, a frame whenever the screen
//! changes), and `ui` taps, swipes and types. The simulator shares the
//! Mac's network, so the app on it reaches Vulna's ports as `localhost`.
//! `xcrun simctl` lists, boots and shuts down simulators and opens addresses
//! in Safari.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use bytes::{Bytes, BytesMut};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader},
    process::{Child, Command},
    sync::{Mutex, mpsc, oneshot},
};
use tracing::debug;
use ts_rs::TS;

use crate::{android::VideoEvent, cleanup::Busy, video};

/// How long a simulator gets to boot.
const BOOT_TIMEOUT: Duration = Duration::from_secs(180);
/// How long the companion gets to say which port it listens on.
const COMPANION_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an `idb` or `simctl` call gets.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// idb writes each frame in one go; data that stops this long is a whole
/// frame, even with no start code after it yet.
const FRAME_GAP: Duration = Duration::from_millis(30);
/// The share of the simulator's pixels the stream keeps: an iPhone's
/// 1206x2622 becomes about 600x1310.
const SCALE: &str = "0.5";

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

/// `xcrun`, idb and its companion, as found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    pub xcrun: PathBuf,
    pub idb: PathBuf,
    pub companion: PathBuf,
}

/// `xcrun`, on a Mac.
#[must_use]
pub fn find_xcrun() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    Some(PathBuf::from("/usr/bin/xcrun")).filter(|p| p.is_file())
}

/// The `idb` client: the configured path, else the one on `PATH`, else where
/// `pipx` puts it.
#[must_use]
pub fn find_idb(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return path.is_file().then(|| path.to_path_buf());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    crate::android::on_path("idb")
        .chain(home.map(|h| h.join(".local/bin/idb")))
        .find(|p| p.is_file())
}

/// `idb_companion`: the configured path, else the one on `PATH`, else where
/// Homebrew puts it.
#[must_use]
pub fn find_companion(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return path.is_file().then(|| path.to_path_buf());
    }
    crate::android::on_path("idb_companion")
        .chain(
            [
                "/opt/homebrew/bin/idb_companion",
                "/usr/local/bin/idb_companion",
            ]
            .map(PathBuf::from),
        )
        .find(|p| p.is_file())
}

/// The iOS Simulators `simctl` can run, booted ones first.
pub async fn devices(xcrun: &Path) -> Result<Vec<IosDevice>, String> {
    let out = run(
        xcrun,
        &["simctl", "list", "devices", "available", "-j"],
        "simctl",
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

/// A mirrored simulator. Dropping it stops the companion and the stream, and
/// shuts the simulator down when Vulna booted it.
#[derive(Debug)]
pub struct Simulator {
    pub udid: String,
    pub name: String,
    tools: Tools,
    /// The companion's address, for the `idb` client.
    companion_at: String,
    /// The screen in points, which `idb ui` takes.
    points: (f64, f64),
    companion: Mutex<Option<Child>>,
    stream: Mutex<Option<Child>>,
    /// One `idb ui` call at a time, so input lands in order.
    input: Mutex<()>,
    booted: Mutex<Option<Booted>>,
}

impl Simulator {
    /// Boots `udid` if it isn't, starts a companion for it and its screen
    /// stream. Video events arrive on the receiver until the stream ends.
    pub async fn start(
        tools: &Tools,
        device: &IosDevice,
    ) -> Result<(Self, mpsc::Receiver<Result<VideoEvent, String>>), String> {
        let booted = boot_whole(tools, device).await?;
        let mut companion = Command::new(&tools.companion)
            .args(["--udid", &device.udid, "--grpc-port", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("could not start idb_companion: {e}"))?;
        let said = keep_last(companion.stderr.take(), "companion");
        let out = companion.stdout.take();
        let port = tokio::select! {
            port = tokio::time::timeout(COMPANION_TIMEOUT, companion_port(out)) => port.ok().flatten(),
            _ = companion.wait() => None,
        };
        let Some(port) = port else {
            let _ = companion.start_kill();
            return Err(failure("idb_companion did not start", &said).await);
        };
        let companion_at = format!("localhost:{port}");
        let points = screen_points(tools, &companion_at).await?;
        let mut stream = Command::new(&tools.idb)
            .args(["--companion", &companion_at, "video-stream"])
            .args(["--format", "h264", "--fps", "30", "--scale-factor", SCALE])
            // idb writes the stream without flushing: unbuffered, each frame
            // leaves as it comes.
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("could not run idb: {e}"))?;
        let stream_said = keep_last(stream.stderr.take(), "idb video-stream");
        let out = stream.stdout.take().ok_or("idb gave no output")?;
        let (events, received) = mpsc::channel(256);
        tokio::spawn(read_stream(out, events, stream_said));
        Ok((
            Self {
                udid: device.udid.clone(),
                name: device.name.clone(),
                tools: tools.clone(),
                companion_at,
                points,
                companion: Mutex::new(Some(companion)),
                stream: Mutex::new(Some(stream)),
                input: Mutex::new(()),
                booted: Mutex::new(booted),
            },
            received,
        ))
    }

    /// The screen's size in points.
    #[must_use]
    pub fn points(&self) -> (f64, f64) {
        self.points
    }

    /// Plays gestures and keys, in order.
    pub async fn send(&self, input: &[Input]) -> Result<(), String> {
        let _turn = self.input.lock().await;
        for one in input {
            let args = one.args();
            let mut all = vec!["--companion", self.companion_at.as_str(), "ui"];
            all.extend(args.iter().map(String::as_str));
            run(&self.tools.idb, &all, "idb ui").await?;
        }
        Ok(())
    }

    /// Opens `url` in the simulator's Safari.
    pub async fn open(&self, url: &str) -> Result<(), String> {
        run(
            &self.tools.xcrun,
            &["simctl", "openurl", &self.udid, url],
            "simctl openurl",
        )
        .await
        .map(drop)
    }

    /// Stops the stream and the companion, and shuts the simulator down when
    /// Vulna booted it.
    pub async fn stop(&self) {
        for child in [&self.stream, &self.companion] {
            if let Some(mut child) = child.lock().await.take() {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(CALL_TIMEOUT, child.wait()).await;
            }
        }
        if let Some(mut booted) = self.booted.lock().await.take() {
            booted.shut_down().await;
        }
    }
}

/// Reads `{"grpc_port": N}` off the companion's output, then keeps reading
/// so the companion never blocks on a full pipe.
async fn companion_port(out: Option<tokio::process::ChildStdout>) -> Option<u16> {
    let mut lines = BufReader::new(out?).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let port = serde_json::from_str::<serde_json::Value>(&line)
            .ok()
            .and_then(|v| v.get("grpc_port")?.as_u64())
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p > 0);
        if port.is_some() {
            tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
            return port;
        }
    }
    None
}

/// The screen's size in points, from `idb describe`.
async fn screen_points(tools: &Tools, companion_at: &str) -> Result<(f64, f64), String> {
    let out = run(
        &tools.idb,
        &["--companion", companion_at, "describe", "--json"],
        "idb describe",
    )
    .await?;
    let json: serde_json::Value =
        serde_json::from_str(&out).map_err(|e| format!("idb describe: {e}"))?;
    let dims = &json["screen_dimensions"];
    match (
        dims["width_points"].as_f64(),
        dims["height_points"].as_f64(),
    ) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Ok((w, h)),
        _ => Err("idb did not say how big the screen is".to_owned()),
    }
}

/// Splits the stream into video events until it ends, then says why.
async fn read_stream(
    mut out: impl AsyncRead + Unpin,
    events: mpsc::Sender<Result<VideoEvent, String>>,
    said: Arc<std::sync::Mutex<VecDeque<String>>>,
) {
    let mut split = AnnexB::default();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let read = match tokio::time::timeout(FRAME_GAP, out.read(&mut chunk)).await {
            Ok(Ok(0) | Err(_)) => break,
            Ok(Ok(n)) => split.push(&chunk[..n]),
            Err(_) => split.flush(),
        };
        for event in read {
            if events.send(Ok(event)).await.is_err() {
                return;
            }
        }
    }
    let why = last_lines(&said).unwrap_or_else(|| "the stream ended".to_owned());
    let _ = events
        .send(Err(format!("idb's video stream stopped: {why}")))
        .await;
}

/// Splits an H.264 Annex B byte stream into configurations and frames.
#[derive(Debug, Default)]
pub struct AnnexB {
    pending: BytesMut,
    sps: Option<Bytes>,
    pps: Option<Bytes>,
    sent: Option<Bytes>,
    size: Option<(u32, u32)>,
}

impl AnnexB {
    /// The units `data` completes: each one ends where the next starts.
    pub fn push(&mut self, data: &[u8]) -> Vec<VideoEvent> {
        self.pending.extend_from_slice(data);
        let mut out = Vec::new();
        while let Some(first) = start_code(&self.pending, 0) {
            let Some(next) = start_code(&self.pending, first.1) else {
                break;
            };
            let unit = self.pending.split_to(next.0).freeze();
            self.unit(&unit[first.1..], &mut out);
        }
        out
    }

    /// The unit still pending, taken as whole: no more data came for now.
    pub fn flush(&mut self) -> Vec<VideoEvent> {
        let mut out = Vec::new();
        if let Some((_, body)) = start_code(&self.pending, 0) {
            let unit = self.pending.split().freeze();
            if body < unit.len() {
                self.unit(&unit[body..], &mut out);
            }
        }
        out
    }

    fn unit(&mut self, nal: &[u8], out: &mut Vec<VideoEvent>) {
        let Some(&header) = nal.first() else {
            return;
        };
        let with_code = || Bytes::from([&[0, 0, 0, 1][..], nal].concat());
        match header & 0x1f {
            7 => self.sps = Some(with_code()),
            8 => self.pps = Some(with_code()),
            kind @ (1 | 5) => {
                self.config(out);
                out.push(VideoEvent::Packet {
                    key: kind == 5,
                    data: with_code(),
                });
            }
            // Delimiters, SEI and the rest: the browser's decoder needs none.
            _ => {}
        }
    }

    /// Sends the configuration before the frame that follows it, when it is
    /// new, with the size first when that changed.
    fn config(&mut self, out: &mut Vec<VideoEvent>) {
        let (Some(sps), Some(pps)) = (&self.sps, &self.pps) else {
            return;
        };
        let config = Bytes::from([&sps[..], &pps[..]].concat());
        if self.sent.as_ref() == Some(&config) {
            return;
        }
        if let Some(size) = video::h264_size(&config)
            && self.size != Some(size)
        {
            self.size = Some(size);
            out.push(VideoEvent::Session {
                width: size.0,
                height: size.1,
            });
        }
        out.push(VideoEvent::Config(config.clone()));
        self.sent = Some(config);
    }
}

/// The next start code at or after `from`: where it begins, and where the
/// unit after it does.
fn start_code(data: &[u8], from: usize) -> Option<(usize, usize)> {
    let at = from + data.get(from..)?.windows(3).position(|w| w == [0, 0, 1])?;
    let begins = if at > from && data[at - 1] == 0 {
        at - 1
    } else {
        at
    };
    Some((begins, at + 3))
}

/// What `idb ui` plays, in points.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Tap {
        x: f64,
        y: f64,
        /// Held this long, in seconds: a long press.
        hold: Option<f64>,
    },
    Swipe {
        from: (f64, f64),
        to: (f64, f64),
        seconds: f64,
    },
    Text(String),
    /// A USB HID usage on the keyboard page, such as 40 for Return.
    Key(u32),
}

impl Input {
    fn args(&self) -> Vec<String> {
        let n = |v: f64| format!("{}", v.round());
        match self {
            Self::Tap { x, y, hold } => {
                let mut args = vec!["tap".to_owned(), n(*x), n(*y)];
                if let Some(hold) = hold {
                    args.extend(["--duration".to_owned(), format!("{hold:.2}")]);
                }
                args
            }
            Self::Swipe { from, to, seconds } => vec![
                "swipe".to_owned(),
                n(from.0),
                n(from.1),
                n(to.0),
                n(to.1),
                "--duration".to_owned(),
                format!("{seconds:.2}"),
            ],
            Self::Text(text) => vec!["text".to_owned(), text.clone()],
            Self::Key(code) => vec!["key".to_owned(), code.to_string()],
        }
    }
}

/// The HID usage for a DOM key the simulator's keyboard takes as a key
/// rather than text.
#[must_use]
pub fn hid_key(key: &str) -> Option<u32> {
    Some(match key {
        "Enter" => 40,
        "Escape" => 41,
        "Backspace" => 42,
        "Tab" => 43,
        "Home" => 74,
        "PageUp" => 75,
        "Delete" => 76,
        "End" => 77,
        "PageDown" => 78,
        "ArrowRight" => 79,
        "ArrowLeft" => 80,
        "ArrowDown" => 81,
        "ArrowUp" => 82,
        _ => return None,
    })
}

/// A simulator Vulna booted, shut down again when dropped (a cancelled
/// start, say), on a thread of its own.
#[derive(Debug)]
struct Booted {
    xcrun: PathBuf,
    udid: Option<String>,
}

impl Booted {
    async fn shut_down(&mut self) {
        if let Some(udid) = self.udid.take() {
            let _ = run(&self.xcrun, &["simctl", "shutdown", &udid], "simctl").await;
        }
    }
}

impl Drop for Booted {
    fn drop(&mut self) {
        let Some(udid) = self.udid.take() else {
            return;
        };
        let xcrun = self.xcrun.clone();
        let busy = Busy::new();
        std::thread::spawn(move || {
            let _busy = busy;
            let _ = std::process::Command::new(xcrun)
                .args(["simctl", "shutdown", &udid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }
}

/// Boots `device` unless it runs already, to the end even when the start
/// is cancelled; a simulator booted for a start that went away is shut
/// down again.
async fn boot_whole(tools: &Tools, device: &IosDevice) -> Result<Option<Booted>, String> {
    if device.state == "Booted" {
        return Ok(None);
    }
    let (xcrun, udid) = (tools.xcrun.clone(), device.udid.clone());
    let (done, booted) = oneshot::channel();
    let busy = Busy::new();
    tokio::spawn(async move {
        let _busy = busy;
        let mut guard = Booted {
            xcrun: xcrun.clone(),
            udid: Some(udid.clone()),
        };
        let result = async {
            if device_state(&xcrun, &udid).await.as_deref() != Some("Booting") {
                run(&xcrun, &["simctl", "boot", &udid], "simctl boot").await?;
            }
            let waited = Command::new(&xcrun)
                .args(["simctl", "bootstatus", &udid])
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
        .await;
        match result {
            Ok(()) => drop(done.send(Ok(Some(guard)))),
            Err(err) => {
                guard.shut_down().await;
                drop(done.send(Err(err)));
            }
        }
    });
    booted
        .await
        .map_err(|_| "booting the simulator stopped".to_owned())?
}

async fn device_state(xcrun: &Path, udid: &str) -> Option<String> {
    devices(xcrun)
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
/// a Python traceback frame or an Objective-C runtime warning.
fn last_error(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|l| {
            !l.is_empty()
                && !l.starts_with("File \"")
                && !l.starts_with("objc[")
                && !l.starts_with("Traceback")
                && !l.starts_with('^')
        })
        .unwrap_or_default()
        .to_owned()
}

/// Keeps the last lines a child writes to `pipe`.
fn keep_last(
    pipe: Option<impl AsyncRead + Unpin + Send + 'static>,
    name: &'static str,
) -> Arc<std::sync::Mutex<VecDeque<String>>> {
    let kept = Arc::new(std::sync::Mutex::new(VecDeque::new()));
    if let Some(pipe) = pipe {
        let kept = Arc::clone(&kept);
        tokio::spawn(async move {
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                debug!("[{name}] {line}");
                let mut kept = kept
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if kept.len() == 20 {
                    kept.pop_front();
                }
                kept.push_back(line);
            }
        });
    }
    kept
}

fn last_lines(kept: &std::sync::Mutex<VecDeque<String>>) -> Option<String> {
    let kept = kept
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = kept.iter().cloned().collect::<Vec<_>>().join("\n");
    Some(last_error(&text)).filter(|l| !l.is_empty())
}

async fn failure(what: &str, said: &std::sync::Mutex<VecDeque<String>>) -> String {
    // Its last words may still be on their way.
    tokio::time::sleep(Duration::from_millis(100)).await;
    match last_lines(said) {
        Some(why) => format!("{what}: {why}"),
        None => what.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nal(kind: u8, body: &[u8]) -> Vec<u8> {
        [&[0, 0, 0, 1, kind][..], body].concat()
    }

    #[test]
    fn splits_the_stream_into_configs_and_frames() {
        let sps = [
            &[0x27][..],
            &[
                0x64, 0x00, 0x20, 0xac, 0x13, 0x14, 0x70, 0x26, 0x02, 0x97, 0x92, 0xa6, 0xa0, 0x40,
                0x40, 0x54, 0x83, 0xc2, 0x01, 0x09, 0xe0,
            ],
        ]
        .concat();
        let stream = [
            [&[0, 0, 0, 1][..], &sps].concat(),
            nal(0x28, &[0xee, 0x3c, 0xb0]),
            nal(0x25, &[1, 2, 3]),
            nal(0x21, &[4, 5]),
        ]
        .concat();
        let mut split = AnnexB::default();
        // In two pieces, the second frame's start code cut in half: the key
        // frame can't end before it.
        let cut = stream.len() - 4;
        assert_eq!(split.push(&stream[..cut]), []);
        let events = split.push(&stream[cut..]);
        assert_eq!(events.len(), 3, "{events:?}");
        assert_eq!(
            events[0],
            VideoEvent::Session {
                width: 602,
                height: 1310
            }
        );
        let VideoEvent::Config(config) = &events[1] else {
            panic!("{events:?}");
        };
        assert_eq!(video::h264_codec(config).as_deref(), Some("avc1.640020"));
        assert_eq!(
            events[2],
            VideoEvent::Packet {
                key: true,
                data: Bytes::from(nal(0x25, &[1, 2, 3]))
            }
        );
        // The last frame has no start code after it: it waits for a gap.
        assert_eq!(
            split.flush(),
            [VideoEvent::Packet {
                key: false,
                data: Bytes::from(nal(0x21, &[4, 5]))
            }]
        );
        assert_eq!(split.flush(), [], "nothing left");
        // The same configuration again isn't sent again; three-byte start
        // codes count too.
        let again = [
            [&[0, 0, 0, 1][..], &sps].concat(),
            nal(0x28, &[0xee, 0x3c, 0xb0]),
            vec![0, 0, 1, 0x25, 9],
        ]
        .concat();
        split.push(&again);
        assert_eq!(
            split.flush(),
            [VideoEvent::Packet {
                key: true,
                data: Bytes::from(nal(0x25, &[9]))
            }]
        );
    }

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
    fn writes_idb_ui_arguments() {
        assert_eq!(
            Input::Tap {
                x: 10.4,
                y: 20.6,
                hold: None
            }
            .args(),
            ["tap", "10", "21"]
        );
        assert_eq!(
            Input::Tap {
                x: 1.0,
                y: 2.0,
                hold: Some(0.8)
            }
            .args(),
            ["tap", "1", "2", "--duration", "0.80"]
        );
        assert_eq!(
            Input::Swipe {
                from: (1.0, 2.0),
                to: (3.0, 4.0),
                seconds: 0.3
            }
            .args(),
            ["swipe", "1", "2", "3", "4", "--duration", "0.30"]
        );
        assert_eq!(Input::Key(40).args(), ["key", "40"]);
        assert_eq!(hid_key("Enter"), Some(40));
        assert_eq!(hid_key("a"), None);
    }

    #[test]
    fn shows_the_line_that_says_what_went_wrong() {
        let said = "objc[1]: Class FBProcess is implemented in both\nTraceback (most recent call last):\n  File \"x.py\", line 1\nidb.common.types.IdbException: Target not found\n";
        assert_eq!(
            last_error(said),
            "idb.common.types.IdbException: Target not found"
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
