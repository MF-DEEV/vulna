//! Android phones and emulators over adb, mirrored with scrcpy's server.
//!
//! Vulna speaks scrcpy's protocol itself (that of scrcpy 4 and 5): it pushes
//! the `scrcpy-server` that comes with scrcpy to the device, forwards a local
//! port to it, reads the H.264 stream from the first socket and writes touch
//! and key events to the second. The protocol is internal to scrcpy, so the
//! server must be the one Vulna was tested with or a release that keeps it.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{
        TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    process::{Child, Command},
    sync::{Mutex, mpsc, oneshot},
};
use tracing::debug;
use ts_rs::TS;

/// Where the server is pushed on the device, one file per connection: the
/// server deletes its file as it starts, and another Vulna's must survive.
fn device_jar(id: u32) -> String {
    format!("/data/local/tmp/vulna-scrcpy-{id:08x}.jar")
}
/// How long the server gets to start listening.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The lowest scrcpy release whose protocol Vulna speaks.
const MIN_MAJOR: u32 = 4;
const CODEC_H264: u32 = u32::from_be_bytes(*b"h264");
/// scrcpy's pointer id for a finger that isn't the mouse.
const FINGER: i64 = -2;
/// The longest text scrcpy injects in one message.
const MAX_TEXT: usize = 300;

/// An Android device adb sees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AndroidDevice {
    pub serial: String,
    /// `device` when it can be used; `unauthorized`, `offline` and so on
    /// otherwise.
    pub state: String,
    pub model: Option<String>,
}

/// adb and scrcpy's server, as found on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    pub adb: PathBuf,
    pub server: PathBuf,
}

/// `adb`: the configured path, else the SDK's (`ANDROID_HOME`,
/// `ANDROID_SDK_ROOT`, the usual SDK folder), else the one on `PATH`.
#[must_use]
pub fn find_adb(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return path.is_file().then(|| path.to_path_buf());
    }
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let sdks = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain(
            home.iter()
                .flat_map(|h| [h.join("Library/Android/sdk"), h.join("Android/Sdk")]),
        );
    sdks.map(|sdk| sdk.join("platform-tools").join(exe))
        .chain(on_path(exe))
        .find(|p| p.is_file())
}

/// scrcpy's server: the configured path, else `SCRCPY_SERVER_PATH`, else
/// where package managers put it next to `scrcpy`.
#[must_use]
pub fn find_server(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return path.is_file().then(|| path.to_path_buf());
    }
    let from_env = std::env::var_os("SCRCPY_SERVER_PATH").map(PathBuf::from);
    let beside_scrcpy = on_path("scrcpy")
        .filter_map(|bin| Some(bin.parent()?.parent()?.join("share/scrcpy/scrcpy-server")));
    from_env
        .into_iter()
        .chain(beside_scrcpy)
        .chain(
            [
                "/opt/homebrew/share/scrcpy/scrcpy-server",
                "/usr/local/share/scrcpy/scrcpy-server",
                "/usr/share/scrcpy/scrcpy-server",
            ]
            .map(PathBuf::from),
        )
        .find(|p| p.is_file())
}

fn on_path(exe: &str) -> impl Iterator<Item = PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .map(|dir| dir.join(exe))
        .collect::<Vec<_>>()
        .into_iter()
}

/// The scrcpy release `server` belongs to: in its file name, as releases
/// name it (`scrcpy-server-v5.0.1`), else from `scrcpy --version` beside it
/// (or on `PATH`). The server refuses a client that names another.
pub async fn server_version(server: &Path) -> Result<String, String> {
    if let Some(version) = server
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("scrcpy-server-v"))
        .filter(|v| {
            v.split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
    {
        return check_major(version.to_owned());
    }
    let beside = server
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(|prefix| prefix.join("bin/scrcpy"))
        .filter(|p| p.is_file());
    let scrcpy = beside.unwrap_or_else(|| PathBuf::from("scrcpy"));
    let out = Command::new(&scrcpy)
        .arg("--version")
        .output()
        .await
        .map_err(|e| {
            format!(
                "could not run {} to learn its version: {e}",
                scrcpy.display()
            )
        })?;
    let text = String::from_utf8_lossy(&out.stdout);
    let version =
        parse_version(&text).ok_or_else(|| format!("{} printed no version", scrcpy.display()))?;
    check_major(version)
}

fn check_major(version: String) -> Result<String, String> {
    let major: u32 = version
        .split('.')
        .next()
        .and_then(|m| m.parse().ok())
        .unwrap_or(0);
    if major < MIN_MAJOR {
        return Err(format!(
            "scrcpy {version} is too old; Vulna needs scrcpy {MIN_MAJOR} or later"
        ));
    }
    Ok(version)
}

fn parse_version(text: &str) -> Option<String> {
    let line = text.lines().next()?;
    let mut words = line.split_whitespace();
    (words.next()? == "scrcpy").then_some(())?;
    words.next().map(str::to_owned)
}

/// What `adb devices -l` lists.
pub async fn devices(adb: &Path) -> Result<Vec<AndroidDevice>, String> {
    let out = adb_output(adb, &["devices", "-l"]).await?;
    Ok(parse_devices(&out))
}

fn parse_devices(text: &str) -> Vec<AndroidDevice> {
    text.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let serial = words.next()?.to_owned();
            let state = words.next()?.to_owned();
            let model = words
                .find_map(|w| w.strip_prefix("model:"))
                .map(|m| m.replace('_', " "));
            Some(AndroidDevice {
                serial,
                state,
                model,
            })
        })
        .collect()
}

async fn adb_output(adb: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(adb)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("could not run adb: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.trim();
        Err(format!(
            "adb {} failed{}",
            args.join(" "),
            if said.is_empty() {
                String::new()
            } else {
                format!(": {said}")
            }
        ))
    }
}

/// What the video socket brings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoEvent {
    /// A capture session started, at this size: the first one, or the screen
    /// turned.
    Session {
        width: u32,
        height: u32,
    },
    /// The encoder's configuration (SPS and PPS).
    Config(Bytes),
    Packet {
        key: bool,
        data: Bytes,
    },
}

/// A mirrored device. Dropping it stops the server.
#[derive(Debug)]
pub struct Mirror {
    pub serial: String,
    pub name: String,
    adb: PathBuf,
    tunnels: Mutex<Tunnels>,
    server: Mutex<Child>,
    control: Mutex<OwnedWriteHalf>,
}

impl Mirror {
    /// Starts mirroring `serial`. `reverse` are local ports the device can
    /// then reach as its own `localhost` (the proxy and the frontend).
    pub async fn start(
        tools: &Tools,
        version: &str,
        serial: &str,
        reverse: &[u16],
    ) -> Result<(Self, mpsc::Receiver<Result<VideoEvent, String>>), String> {
        let adb = tools.adb.as_path();
        let (id, tunnels) = prepare_whole(tools, serial, reverse).await?;
        let port = tunnels.port.unwrap_or_default();
        let mut server = Command::new(adb)
            .args(["-s", serial, "shell"])
            .arg(format!("CLASSPATH={}", device_jar(id)))
            .args(["app_process", "/", "com.genymobile.scrcpy.Server", version])
            .arg(format!("scid={id:08x}"))
            .args([
                "log_level=info",
                "tunnel_forward=true",
                "audio=false",
                "control=true",
                "video_codec=h264",
                "max_size=1280",
                "video_bit_rate=4000000",
                "max_fps=30",
                // A key frame a second keeps every moment a short decode away.
                "video_codec_options=i-frame-interval=1",
                "clipboard_autosync=false",
                "cleanup=true",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("could not start scrcpy's server: {e}"))?;
        let server_log = drain(&mut server);

        // A server that exits (a version it refuses, say) says why at once.
        let connected = tokio::select! {
            connected = tokio::time::timeout(CONNECT_TIMEOUT, connect(port)) => connected.ok(),
            _ = server.wait() => {
                tokio::time::sleep(Duration::from_millis(200)).await;
                None
            }
        };
        let (mut video, control) = match connected {
            Some(Ok(pair)) => pair,
            Some(Err(err)) => return Err(err),
            None => {
                let _ = server.kill().await;
                let log = server_log.lock().await.join(" ");
                return Err(format!(
                    "scrcpy's server did not start on {serial}{}",
                    if log.is_empty() {
                        String::new()
                    } else {
                        format!(": {log}")
                    }
                ));
            }
        };
        let mut name = [0; 64];
        video
            .read_exact(&mut name)
            .await
            .map_err(|e| format!("scrcpy's server closed the stream: {e}"))?;
        let name_end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        let name = String::from_utf8_lossy(&name[..name_end]).into_owned();
        let codec = video
            .read_u32()
            .await
            .map_err(|e| format!("scrcpy's server closed the stream: {e}"))?;
        if codec != CODEC_H264 {
            return Err(format!(
                "scrcpy's server sent codec {codec:#010x}, not H.264"
            ));
        }

        let (control_read, control_write) = control.into_split();
        tokio::spawn(discard(control_read));
        let (events, received) = mpsc::channel(256);
        tokio::spawn(read_video(video, events));
        Ok((
            Self {
                serial: serial.to_owned(),
                name,
                adb: tools.adb.clone(),
                tunnels: Mutex::new(tunnels),
                server: Mutex::new(server),
                control: Mutex::new(control_write),
            },
            received,
        ))
    }

    /// Writes a control message.
    pub async fn send(&self, message: &[u8]) -> Result<(), String> {
        self.control
            .lock()
            .await
            .write_all(message)
            .await
            .map_err(|e| format!("the device stopped taking input: {e}"))
    }

    /// Opens `url` in the device's browser.
    pub async fn open(&self, url: &str) -> Result<(), String> {
        adb_output(
            &self.adb,
            &[
                "-s",
                &self.serial,
                "shell",
                "am",
                "start",
                "-a",
                "android.intent.action.VIEW",
                "-d",
                &shell_quote(url),
                // Browsers reuse the tab an app opened before.
                "--es",
                "com.android.browser.application_id",
                "vulna",
            ],
        )
        .await
        .map(drop)
    }

    /// Stops the server and removes the port forwards.
    pub async fn stop(&self) {
        let _ = self.server.lock().await.kill().await;
        self.tunnels.lock().await.remove().await;
    }
}

/// The port forwarded to the server and the ports reversed to this machine.
/// They are removed when dropped too, so a mirror that fails to start or
/// whose launch is cancelled leaves none behind.
#[derive(Debug)]
struct Tunnels {
    adb: PathBuf,
    serial: String,
    port: Option<u16>,
    reversed: Vec<u16>,
    /// The server pushed to the device. It deletes itself as it starts; one
    /// that never started leaves it behind.
    jar: Option<String>,
}

impl Tunnels {
    /// The adb calls that remove what is still in place, which is then no
    /// longer counted.
    fn removals(&mut self) -> Vec<Vec<String>> {
        let on = |args: &[&str]| {
            ["-s", self.serial.as_str()]
                .iter()
                .chain(args)
                .map(|a| (*a).to_owned())
                .collect::<Vec<_>>()
        };
        let mut calls: Vec<Vec<String>> = Vec::new();
        if let Some(port) = self.port.take() {
            calls.push(on(&["forward", "--remove", &format!("tcp:{port}")]));
        }
        for local in std::mem::take(&mut self.reversed) {
            calls.push(on(&["reverse", "--remove", &format!("tcp:{local}")]));
        }
        if let Some(jar) = self.jar.take() {
            calls.push(on(&["shell", "rm", "-f", &jar]));
        }
        calls
    }

    async fn remove(&mut self) {
        for call in self.removals() {
            let refs: Vec<&str> = call.iter().map(String::as_str).collect();
            let _ = adb_output(&self.adb, &refs).await;
        }
    }
}

/// Setups and removals still running on their own, which shutdown waits for.
static CLEANING: AtomicUsize = AtomicUsize::new(0);

/// Counts as cleaning while held.
struct Busy;

impl Busy {
    fn new() -> Self {
        CLEANING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        CLEANING.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Waits, up to `limit`, for removals still running after a mirror was
/// dropped (a cancelled start, say), so quitting doesn't cut them short.
pub async fn settle(limit: Duration) {
    let deadline = tokio::time::Instant::now() + limit;
    while CLEANING.load(Ordering::Acquire) > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

impl Drop for Tunnels {
    fn drop(&mut self) {
        let calls = self.removals();
        if calls.is_empty() {
            return;
        }
        // Dropped where nothing can be awaited: adb runs on a thread of its own.
        let adb = self.adb.clone();
        let busy = Busy::new();
        std::thread::spawn(move || {
            let _busy = busy;
            for call in calls {
                let _ = std::process::Command::new(&adb)
                    .args(call)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        });
    }
}

/// [`prepare`], run to the end even when the start is cancelled: an adb
/// call cut off halfway still lands on the device, after the guard has
/// cleaned up. Whatever a cancelled start set up is removed once it is done.
async fn prepare_whole(
    tools: &Tools,
    serial: &str,
    reverse: &[u16],
) -> Result<(u32, Tunnels), String> {
    let (tools, serial, reverse) = (tools.clone(), serial.to_owned(), reverse.to_vec());
    let (done, prepared) = oneshot::channel();
    let busy = Busy::new();
    tokio::spawn(async move {
        let _busy = busy;
        // With nobody waiting, the result drops here, and its guard with it.
        drop(done.send(prepare(&tools, &serial, &reverse).await));
    });
    prepared
        .await
        .map_err(|_| "preparing the device stopped".to_owned())?
}

/// Pushes the server, forwards a local port to its socket and reverses
/// `reverse` to the device. Returns the connection id, and the forward and
/// the ports reversed.
async fn prepare(tools: &Tools, serial: &str, reverse: &[u16]) -> Result<(u32, Tunnels), String> {
    let adb = tools.adb.as_path();
    let run = |args: &[&str]| {
        let mut all = vec!["-s", serial];
        all.extend_from_slice(args);
        let all: Vec<String> = all.into_iter().map(str::to_owned).collect();
        async move {
            let refs: Vec<&str> = all.iter().map(String::as_str).collect();
            adb_output(adb, &refs).await
        }
    };
    let server_path = tools.server.display().to_string();
    let id = scid();
    let mut tunnels = Tunnels {
        adb: tools.adb.clone(),
        serial: serial.to_owned(),
        port: None,
        reversed: Vec::new(),
        jar: None,
    };
    run(&["push", &server_path, &device_jar(id)]).await?;
    tunnels.jar = Some(device_jar(id));
    let socket = format!("localabstract:scrcpy_{id:08x}");
    let port: u16 = run(&["forward", "tcp:0", &socket])
        .await?
        .trim()
        .parse()
        .map_err(|_| "adb did not say which port it forwarded".to_owned())?;
    tunnels.port = Some(port);
    for &local in reverse {
        let spec = format!("tcp:{local}");
        if run(&["reverse", &spec, &spec]).await.is_ok() {
            tunnels.reversed.push(local);
        }
    }
    Ok((id, tunnels))
}

/// A 31-bit id for this connection, so two at once don't collide.
fn scid() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    (nanos ^ std::process::id().rotate_left(16)) & 0x7fff_ffff
}

/// `adb shell` joins its arguments with spaces for the device's shell.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Keeps the last lines the server printed, for errors.
fn drain(child: &mut Child) -> std::sync::Arc<Mutex<Vec<String>>> {
    let said = std::sync::Arc::new(Mutex::new(Vec::new()));
    for pipe in [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
    ]
    .into_iter()
    .flatten()
    {
        let said = std::sync::Arc::clone(&said);
        tokio::spawn(async move {
            let mut lines = BufReader::new(pipe);
            let mut line = Vec::new();
            while matches!(lines.read_until(b'\n', &mut line).await, Ok(n) if n > 0) {
                let text = String::from_utf8_lossy(&line).trim().to_owned();
                line.clear();
                debug!(target: "vulna_device::android", "{text}");
                // A Java stack's frames would push out the error they follow.
                if text.is_empty() || text.starts_with("at ") || text.starts_with("... ") {
                    continue;
                }
                let mut kept = said.lock().await;
                kept.push(text);
                if kept.len() > 5 {
                    kept.remove(0);
                }
            }
        });
    }
    said
}

/// Opens the video socket and then the control socket. Through an adb
/// forward a connection succeeds even before the server listens, so the
/// server's first byte is what says it is there.
async fn connect(port: u16) -> Result<(TcpStream, TcpStream), String> {
    loop {
        if let Ok(mut video) = TcpStream::connect(("127.0.0.1", port)).await {
            let mut dummy = [0; 1];
            if matches!(video.read(&mut dummy).await, Ok(1)) {
                let control = TcpStream::connect(("127.0.0.1", port))
                    .await
                    .map_err(|e| format!("could not open the control socket: {e}"))?;
                return Ok((video, control));
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The device's messages (clipboard), which Vulna doesn't use.
async fn discard(mut control: OwnedReadHalf) {
    let mut sink = [0; 4096];
    while matches!(control.read(&mut sink).await, Ok(n) if n > 0) {}
}

async fn read_video(mut video: TcpStream, events: mpsc::Sender<Result<VideoEvent, String>>) {
    loop {
        let event = read_packet(&mut video).await;
        let end = event.is_err();
        if events.send(event).await.is_err() || end {
            return;
        }
    }
}

const SESSION: u64 = 1 << 63;
const CONFIG: u64 = 1 << 62;
const KEY_FRAME: u64 = 1 << 61;

async fn read_packet<R: AsyncReadExt + Unpin>(video: &mut R) -> Result<VideoEvent, String> {
    let mut header = [0; 12];
    video
        .read_exact(&mut header)
        .await
        .map_err(|_| "the device stopped sending its screen".to_owned())?;
    parse_header(&header, |len| async move {
        let mut data = vec![0; len];
        video
            .read_exact(&mut data)
            .await
            .map_err(|_| "the device stopped sending its screen".to_owned())?;
        Ok(Bytes::from(data))
    })
    .await
}

async fn parse_header<F, Fut>(header: &[u8; 12], body: F) -> Result<VideoEvent, String>
where
    F: FnOnce(usize) -> Fut,
    Fut: std::future::Future<Output = Result<Bytes, String>>,
{
    let flags = u64::from_be_bytes(header[..8].try_into().expect("eight bytes"));
    let tail = u32::from_be_bytes(header[8..].try_into().expect("four bytes"));
    if flags & SESSION != 0 {
        let width = u32::from_be_bytes(header[4..8].try_into().expect("four bytes"));
        return Ok(VideoEvent::Session {
            width,
            height: tail,
        });
    }
    let len = usize::try_from(tail).map_err(|_| "packet too big".to_owned())?;
    if len > 32 << 20 {
        return Err(format!("a packet of {len} bytes is not a video frame"));
    }
    let data = body(len).await?;
    Ok(if flags & CONFIG != 0 {
        VideoEvent::Config(data)
    } else {
        VideoEvent::Packet {
            key: flags & KEY_FRAME != 0,
            data,
        }
    })
}

/// Android's `MotionEvent` actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Down = 0,
    Up = 1,
    Move = 2,
}

/// A finger on the screen, `x` and `y` in pixels of a `width` × `height`
/// video.
#[must_use]
pub fn touch(action: Touch, x: i32, y: i32, width: u16, height: u16) -> [u8; 32] {
    let mut out = [0; 32];
    out[0] = 2;
    out[1] = action as u8;
    out[2..10].copy_from_slice(&FINGER.to_be_bytes());
    out[10..14].copy_from_slice(&x.to_be_bytes());
    out[14..18].copy_from_slice(&y.to_be_bytes());
    out[18..20].copy_from_slice(&width.to_be_bytes());
    out[20..22].copy_from_slice(&height.to_be_bytes());
    let pressure: u16 = if action == Touch::Up { 0 } else { u16::MAX };
    out[22..24].copy_from_slice(&pressure.to_be_bytes());
    // Action button and buttons stay 0: a finger has none.
    out
}

/// A scroll by `h` and `v` notches at a point: positive scrolls Chrome on
/// Android up and to the left.
#[must_use]
pub fn scroll(x: i32, y: i32, width: u16, height: u16, h: f64, v: f64) -> [u8; 21] {
    // scrcpy reads i16 fixed point over [-16, 16].
    let fixed = |notches: f64| -> i16 {
        let unit = (notches / 16.0).clamp(-1.0, 1.0);
        #[allow(clippy::cast_possible_truncation, reason = "clamped to i16 above")]
        let value = (unit * f64::from(i16::MAX)).round() as i16;
        value
    };
    let mut out = [0; 21];
    out[0] = 3;
    out[1..5].copy_from_slice(&x.to_be_bytes());
    out[5..9].copy_from_slice(&y.to_be_bytes());
    out[9..11].copy_from_slice(&width.to_be_bytes());
    out[11..13].copy_from_slice(&height.to_be_bytes());
    out[13..15].copy_from_slice(&fixed(h).to_be_bytes());
    out[15..17].copy_from_slice(&fixed(v).to_be_bytes());
    out
}

/// A key press or release, as an Android key code.
#[must_use]
pub fn key(down: bool, keycode: u32, meta: u32) -> [u8; 14] {
    let mut out = [0; 14];
    out[1] = u8::from(!down);
    out[2..6].copy_from_slice(&keycode.to_be_bytes());
    out[10..14].copy_from_slice(&meta.to_be_bytes());
    out
}

/// Text typed into the focused field. scrcpy types ASCII key by key, in
/// messages of up to 300 bytes; anything else (accents, emoji) it can't type,
/// so it goes through the clipboard and is pasted.
#[must_use]
pub fn type_text(text: &str) -> Vec<Vec<u8>> {
    if !text.is_ascii() {
        return vec![paste(text)];
    }
    text.as_bytes()
        .chunks(MAX_TEXT)
        .map(|chunk| self::text(std::str::from_utf8(chunk).unwrap_or_default()))
        .collect()
}

/// Sets the device's clipboard to `text` and pastes it.
#[must_use]
pub fn paste(text: &str) -> Vec<u8> {
    const MAX_CLIPBOARD: usize = 256 * 1024;
    let mut end = text.len().min(MAX_CLIPBOARD);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &text.as_bytes()[..end];
    let mut out = Vec::with_capacity(14 + bytes.len());
    out.push(9);
    // Sequence 0: no acknowledgement wanted.
    out.extend_from_slice(&0u64.to_be_bytes());
    out.push(1);
    out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(0).to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

/// Text typed as it is, up to scrcpy's limit per message.
#[must_use]
pub fn text(text: &str) -> Vec<u8> {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &text.as_bytes()[..end];
    let mut out = Vec::with_capacity(5 + bytes.len());
    out.push(1);
    out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(0).to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

/// Back, which also wakes a sleeping screen.
#[must_use]
pub fn back(down: bool) -> [u8; 2] {
    [4, u8::from(!down)]
}

/// Android key codes for keys that type nothing, by `KeyboardEvent.key`.
#[must_use]
pub fn keycode(key: &str) -> Option<u32> {
    Some(match key {
        "Enter" => 66,
        "Backspace" => 67,
        "Tab" => 61,
        "Escape" => 111,
        "Delete" => 112,
        "ArrowLeft" => 21,
        "ArrowRight" => 22,
        "ArrowUp" => 19,
        "ArrowDown" => 20,
        "Home" => 122,
        "End" => 123,
        "PageUp" => 92,
        "PageDown" => 93,
        "BrowserBack" => 4,
        "BrowserForward" => 125,
        _ => return None,
    })
}

/// Android key codes for letters and digits, for shortcuts such as Ctrl+A
/// that type nothing.
#[must_use]
pub fn shortcut_keycode(key: &str) -> Option<u32> {
    let [byte] = key.as_bytes() else {
        return None;
    };
    match byte.to_ascii_lowercase() {
        c @ b'a'..=b'z' => Some(29 + u32::from(c - b'a')),
        c @ b'0'..=b'9' => Some(7 + u32::from(c - b'0')),
        _ => None,
    }
}

/// Android's meta state for the CDP-style modifier bits (Alt 1, Control 2,
/// Meta 4, Shift 8). Meta (⌘ on a Mac) counts as Control, which is what
/// Android's text fields take for select all, copy and paste.
#[must_use]
pub fn meta_state(modifiers: u32) -> u32 {
    let mut meta = 0;
    if modifiers & 1 != 0 {
        meta |= 0x02; // ALT_ON
    }
    if modifiers & 0b110 != 0 {
        meta |= 0x1000; // CTRL_ON
    }
    if modifiers & 8 != 0 {
        meta |= 0x01; // SHIFT_ON
    }
    meta
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_versions_and_devices() {
        assert_eq!(
            parse_version("scrcpy 5.0.1 <https://github.com/Genymobile/scrcpy>\n\nDeps").as_deref(),
            Some("5.0.1")
        );
        assert_eq!(parse_version("adb 1.0"), None);
        let listed = parse_devices(
            "* daemon started successfully\nList of devices attached\n\
             emulator-5600          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1\n\
             R5CT1234      unauthorized usb:1-1 transport_id:2\n\n",
        );
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].serial, "emulator-5600");
        assert_eq!(listed[0].state, "device");
        assert_eq!(listed[0].model.as_deref(), Some("sdk gphone64 arm64"));
        assert_eq!(listed[1].state, "unauthorized");
        assert_eq!(listed[1].model, None);
        assert_eq!(parse_devices("List of devices attached\n\n"), []);
    }

    #[tokio::test]
    async fn reads_the_version_from_a_release_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let named = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"").unwrap();
            path
        };
        assert_eq!(
            server_version(&named("scrcpy-server-v5.0.1"))
                .await
                .as_deref(),
            Ok("5.0.1")
        );
        let old = server_version(&named("scrcpy-server-v3.3.4"))
            .await
            .unwrap_err();
        assert!(old.contains("too old"), "{old}");
    }

    async fn parse(bytes: &[u8]) -> Result<VideoEvent, String> {
        let mut reader = bytes;
        read_packet(&mut reader).await
    }

    #[tokio::test]
    async fn reads_the_stream() {
        let mut session = vec![0x80, 0, 0, 0];
        session.extend_from_slice(&720u32.to_be_bytes());
        session.extend_from_slice(&1280u32.to_be_bytes());
        assert_eq!(
            parse(&session).await,
            Ok(VideoEvent::Session {
                width: 720,
                height: 1280
            })
        );

        let mut config = (CONFIG).to_be_bytes().to_vec();
        config.extend_from_slice(&3u32.to_be_bytes());
        config.extend_from_slice(&[0, 0, 1]);
        assert_eq!(
            parse(&config).await,
            Ok(VideoEvent::Config(Bytes::from_static(&[0, 0, 1])))
        );

        let mut frame = (KEY_FRAME | 0x3039).to_be_bytes().to_vec();
        frame.extend_from_slice(&2u32.to_be_bytes());
        frame.extend_from_slice(&[9, 9]);
        assert_eq!(
            parse(&frame).await,
            Ok(VideoEvent::Packet {
                key: true,
                data: Bytes::from_static(&[9, 9])
            })
        );

        let mut short = 7u64.to_be_bytes().to_vec();
        short.extend_from_slice(&10u32.to_be_bytes());
        short.extend_from_slice(&[1, 2]);
        assert!(parse(&short).await.is_err(), "a packet that breaks off");
        let mut huge = 7u64.to_be_bytes().to_vec();
        huge.extend_from_slice(&u32::MAX.to_be_bytes());
        assert!(parse(&huge).await.is_err());
        assert!(parse(&[1, 2, 3]).await.is_err());
    }

    #[test]
    fn writes_control_messages() {
        let down = touch(Touch::Down, 100, 200, 720, 1280);
        assert_eq!(down[0], 2);
        assert_eq!(down[1], 0);
        assert_eq!(&down[2..10], &(-2i64).to_be_bytes());
        assert_eq!(&down[10..14], &100i32.to_be_bytes());
        assert_eq!(&down[14..18], &200i32.to_be_bytes());
        assert_eq!(&down[18..22], &[0x02, 0xd0, 0x05, 0x00]);
        assert_eq!(&down[22..24], &[0xff, 0xff]);
        assert_eq!(&down[24..], &[0; 8]);
        assert_eq!(touch(Touch::Up, 0, 0, 1, 1)[22..24], [0, 0]);

        let wheel = scroll(1, 2, 3, 4, 0.0, -32.0);
        assert_eq!(wheel[0], 3);
        assert_eq!(&wheel[15..17], &(-i16::MAX).to_be_bytes(), "clamped");
        assert_eq!(&wheel[17..], &[0; 4]);

        assert_eq!(
            key(true, 66, 1),
            [0, 0, 0, 0, 0, 66, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(key(false, 66, 0)[1], 1);
        assert_eq!(text("hi"), [1, 0, 0, 0, 2, b'h', b'i']);
        let long = "ł".repeat(200);
        let cut = text(&long);
        assert_eq!(cut.len(), 5 + 300);
        assert!(std::str::from_utf8(&cut[5..]).is_ok(), "cut on a character");
        assert_eq!(back(true), [4, 0]);
        assert_eq!(type_text("hi"), [text("hi")]);
        assert_eq!(type_text(&"a".repeat(650)).len(), 3, "split, not cut");
        let pasted = type_text("zażółć 😀");
        assert_eq!(pasted.len(), 1);
        assert_eq!(pasted[0][0], 9);
        assert_eq!(pasted[0][9], 1, "pasted");
        assert_eq!(&pasted[0][14..], "zażółć 😀".as_bytes());
        assert_eq!(shortcut_keycode("a"), Some(29));
        assert_eq!(shortcut_keycode("Z"), Some(54));
        assert_eq!(shortcut_keycode("0"), Some(7));
        assert_eq!(shortcut_keycode("Enter"), None);
        assert_eq!(keycode("Enter"), Some(66));
        assert_eq!(keycode("a"), None);
        assert_eq!(meta_state(8 | 2), 0x1001);
        assert_eq!(meta_state(4), 0x1000, "Cmd is Ctrl");
        assert_eq!(
            shell_quote("http://x/?a='b'&c"),
            r"'http://x/?a='\''b'\''&c'"
        );
    }
}
