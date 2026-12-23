//! Startup banner and the per-request terminal log.

use std::{
    fmt::Write as _,
    io::{IsTerminal, Write as _},
    net::SocketAddr,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use jiff::{Timestamp, tz::TimeZone};
use tokio::sync::mpsc;
use vulna_core::{BodyState, Engine, EventSink, RequestEvent};
use vulna_proxy::{Frontend, Upstreams};

/// Events waiting to be printed before new ones are dropped.
const BACKLOG: usize = 4096;

pub(crate) struct Banner<'a> {
    pub(crate) proxy: &'a SocketAddr,
    pub(crate) panel: &'a SocketAddr,
    /// Whether the binary carries the panel UI or only the API.
    pub(crate) panel_ui: bool,
    pub(crate) upstreams: &'a Upstreams,
    /// The frontend for the Device view and where it is served.
    pub(crate) frontend: Option<(&'a Frontend, &'a SocketAddr)>,
    /// What the Device view can run: Chromium, adb and scrcpy's server, and
    /// iOS Simulators.
    pub(crate) device: &'a vulna_device::DeviceStatus,
    pub(crate) engine: &'a Engine,
    pub(crate) scenarios: usize,
    pub(crate) config: Option<&'a Path>,
    pub(crate) save: Option<&'a Path>,
    /// Whether this is `vulna --demo`.
    pub(crate) demo: bool,
}

/// Prints the banner to stdout, or to stderr where stdout belongs to
/// someone else.
pub(crate) fn banner(b: &Banner<'_>, to_stderr: bool) {
    let mut out = String::new();
    let _ = writeln!(out, "vulna {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "  proxy     http://{}", display_addr(b.proxy));
    lan_lines(&mut out, b.proxy);
    let _ = writeln!(
        out,
        "  panel     http://{}{}",
        display_addr(b.panel),
        if b.panel_ui {
            ""
        } else {
            "  (API only, built without the panel UI)"
        }
    );
    if !b.panel.ip().is_loopback() {
        let _ = writeln!(
            out,
            "            the panel has no login; anyone who can reach {} can change the rules",
            b.panel
        );
    }
    for upstream in b.upstreams.iter() {
        let _ = writeln!(
            out,
            "  upstream  {} -> {} ({})",
            upstream.prefix(),
            upstream.url(),
            upstream.name()
        );
    }
    if let Some((frontend, addr)) = b.frontend {
        let _ = writeln!(
            out,
            "  frontend  http://{} -> {} (for the Device view)",
            display_addr(addr),
            frontend.upstream().url()
        );
        lan_lines(&mut out, addr);
        if !addr.ip().is_loopback() {
            let _ = writeln!(
                out,
                "            anyone who can reach {addr} can load your frontend through it"
            );
        }
    }
    if let Some(path) = &b.device.chromium {
        let _ = writeln!(out, "  chromium  {path} (for the Device view)");
    }
    if let (Some(adb), Some(server)) = (&b.device.android.adb, &b.device.android.scrcpy_server) {
        let _ = writeln!(out, "  android   {adb}, {server}");
    }
    if b.device.ios.available {
        let _ = writeln!(out, "  ios       Xcode's simctl (view-only)");
    }
    if b.demo {
        let _ = writeln!(out, "  demo      built-in demo app, nothing is saved");
    }
    if let Some(path) = b.config {
        let _ = writeln!(out, "  config    {}", path.display());
    }
    match b.save {
        Some(path) => {
            let _ = writeln!(out, "  saving    edits to {}", path.display());
        }
        None => {
            let _ = writeln!(out, "  saving    off, edits stay in memory");
        }
    }
    let capture = b.engine.capture();
    if capture.enabled {
        let _ = writeln!(
            out,
            "  capture   on, first {} of every body",
            format_bytes(capture.max_body_bytes)
        );
    }
    let state = if b.engine.is_armed() {
        "ARMED, rules apply"
    } else {
        "SAFE, traffic untouched (arm in the panel or pass --arm)"
    };
    let _ = writeln!(
        out,
        "  rules     {} loaded, {state}",
        b.engine.rules().len()
    );
    if b.scenarios > 0 {
        let _ = writeln!(out, "  scenarios {} loaded", b.scenarios);
    }
    if to_stderr {
        eprint!("{out}");
    } else {
        print!("{out}");
    }
}

/// Where another device reaches a listener that takes every address.
fn lan_lines(out: &mut String, addr: &SocketAddr) {
    if addr.ip().is_unspecified() {
        for url in vulna_api::lan_urls(*addr) {
            let _ = writeln!(out, "            {url} from a phone on your network");
        }
    }
}

/// Shows `localhost` for loopback binds, since that is what users type.
pub(crate) fn display_addr(addr: &SocketAddr) -> String {
    if addr.ip().is_loopback() {
        format!("localhost:{}", addr.port())
    } else {
        addr.to_string()
    }
}

/// What the terminal log prints a line for.
#[derive(Debug)]
enum Line {
    /// Response headers went out (or the client left first).
    Request(RequestEvent),
    /// The body broke off after the request line was printed.
    Body(RequestEvent),
}

/// Prints one line per request from a background task, so request handling never
/// waits on the terminal. A response body that does not arrive in full gets a
/// second line when it breaks off.
#[derive(Debug)]
pub(crate) struct TerminalLog {
    tx: mpsc::Sender<Line>,
    dropped: AtomicU64,
}

impl TerminalLog {
    /// Prints to stdout, or to stderr where stdout belongs to someone else.
    pub(crate) fn spawn(to_stderr: bool) -> Self {
        let (tx, mut rx) = mpsc::channel::<Line>(BACKLOG);
        let style = Style::detect(to_stderr);
        let tz = TimeZone::system();
        tokio::spawn(async move {
            let mut line = String::new();
            while let Some(next) = rx.recv().await {
                line.clear();
                match next {
                    Line::Request(event) => format_event(&mut line, &event, &tz, style),
                    Line::Body(event) => format_body(&mut line, &event, &tz, style),
                }
                let written = if to_stderr {
                    writeln!(std::io::stderr().lock(), "{line}")
                } else {
                    writeln!(std::io::stdout().lock(), "{line}")
                };
                if written.is_err() {
                    break;
                }
            }
        });
        Self {
            tx,
            dropped: AtomicU64::new(0),
        }
    }
}

impl TerminalLog {
    fn send(&self, line: Line) {
        // A closed channel means the output went away (e.g. piped into `head`); there
        // is nobody left to warn.
        if let Err(mpsc::error::TrySendError::Full(_)) = self.tx.try_send(line) {
            let dropped = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped.is_power_of_two() {
                tracing::warn!(dropped, "terminal log is falling behind, skipping lines");
            }
        }
    }
}

impl EventSink for TerminalLog {
    fn record(&self, event: RequestEvent) {
        self.send(Line::Request(event));
    }

    fn finish(&self, event: RequestEvent) {
        let broken = event
            .body
            .as_ref()
            .is_some_and(|b| matches!(b.state, BodyState::Failed | BodyState::Abandoned));
        if broken {
            self.send(Line::Body(event));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Plain,
    Ansi,
}

impl Style {
    fn detect(stderr: bool) -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        let terminal = if stderr {
            std::io::stderr().is_terminal()
        } else {
            std::io::stdout().is_terminal()
        };
        if !no_color && terminal {
            Self::Ansi
        } else {
            Self::Plain
        }
    }
}

/// `14:02:11.381  GET     500  1.31s  /api/orders  << 500 error:orders-500 (upstream 200)`
///
/// Disturbed requests are marked with `<<` and a text tag per module, never by
/// colour alone.
pub(crate) fn format_event(out: &mut String, event: &RequestEvent, tz: &TimeZone, style: Style) {
    let time = clock(event.started_at_ms, tz);
    let status = event
        .status
        .map_or_else(|| "---".to_owned(), |s| s.to_string());
    let disturbed = event.is_disturbed();
    let (bold, dim, reset) = match style {
        Style::Ansi => ("\x1b[1m", "\x1b[2m", "\x1b[0m"),
        Style::Plain => ("", "", ""),
    };
    let (open, close) = if disturbed { (bold, reset) } else { ("", "") };

    let _ = write!(
        out,
        "{dim}{time}{reset}  {open}{method:<7} {status:>3}  {took:>7}  {path}{close}",
        method = event.method,
        took = format_duration(event.total_ms),
        path = event.path,
    );
    if disturbed {
        out.push_str("  << ");
        for (i, applied) in event.applied.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let _ = write!(
                out,
                "{} {}:{}",
                applied.tag, applied.module, applied.rule_id
            );
            // A block's own disturbance is named after the block already.
            if let Some(source) = &applied.scenario
                && !applied
                    .rule_id
                    .starts_with(&format!("{}/", source.scenario))
            {
                let _ = write!(
                    out,
                    " via {}",
                    vulna_core::scenario::block_rule_id(&source.scenario, source.block as usize)
                );
            }
        }
        if let Some(original) = event
            .upstream_status
            .filter(|s| event.status.is_some_and(|delivered| delivered != *s))
        {
            let _ = write!(out, " (upstream {original})");
        }
    }
    if let Some(error) = &event.error {
        let _ = write!(out, "  {dim}{error}{reset}");
    }
}

/// `14:02:11.381  GET     200    1.31s  /api/orders  body cut off after 1.2 KiB: unexpected end of file`
pub(crate) fn format_body(out: &mut String, event: &RequestEvent, tz: &TimeZone, style: Style) {
    let Some(body) = &event.body else { return };
    let (dim, reset) = match style {
        Style::Ansi => ("\x1b[2m", "\x1b[0m"),
        Style::Plain => ("", ""),
    };
    let what = match body.state {
        BodyState::Failed => "body cut off",
        BodyState::Abandoned => "client left during the body",
        BodyState::Streaming | BodyState::Complete => return,
    };
    let _ = write!(
        out,
        "{dim}{time}{reset}  {method:<7} {status:>3}  {took:>7}  {path}  << {what} after {bytes}",
        time = clock(event.started_at_ms, tz),
        method = event.method,
        status = event
            .status
            .map_or_else(|| "---".to_owned(), |s| s.to_string()),
        took = format_duration(event.total_ms + body.ms),
        path = event.path,
        bytes = format_bytes(body.bytes),
    );
    if let (BodyState::Failed, Some(error)) = (body.state, &body.error) {
        let _ = write!(out, ": {dim}{error}{reset}");
    }
}

fn clock(started_at_ms: u64, tz: &TimeZone) -> String {
    i64::try_from(started_at_ms)
        .ok()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map_or_else(
            || "--:--:--.---".to_owned(),
            |ts| {
                ts.to_zoned_datetime(tz.clone())
                    .strftime("%H:%M:%S%.3f")
                    .to_string()
            },
        )
}

/// `512 B`, `1.2 KiB`, `64 KiB`, `3.4 MiB`.
#[allow(clippy::cast_precision_loss)]
fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 && bytes.is_multiple_of(1024) {
        format!("{} KiB", bytes / 1024)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_duration(ms: f64) -> String {
    if ms >= 999.5 {
        format!("{:.2}s", ms / 1000.0)
    } else if ms < 1.0 {
        "<1ms".to_owned()
    } else {
        format!("{ms:.0}ms")
    }
}

#[cfg(test)]
mod tests {
    use vulna_core::{AppliedModule, BodyOutcome, ModuleKind};

    use super::*;

    fn event() -> RequestEvent {
        RequestEvent {
            id: 1,
            seq: 0,
            started_at_ms: 1_765_000_000_123,
            method: "GET".into(),
            version: "HTTP/1.1".into(),
            path: "/api/orders?page=2".into(),
            connection: None,
            upstream: Some("api".into()),
            upstream_status: Some(200),
            status: Some(200),
            upstream_ms: 12.0,
            injected_ms: 0.0,
            total_ms: 12.4,
            applied: vec![],
            error: None,
            upgrade: false,
            body: None,
            captured: false,
            mutation: None,
        }
    }

    fn line(event: &RequestEvent) -> String {
        let mut out = String::new();
        format_event(&mut out, event, &TimeZone::UTC, Style::Plain);
        out
    }

    #[test]
    fn plain_request() {
        assert_eq!(
            line(&event()),
            "05:46:40.123  GET     200     12ms  /api/orders?page=2"
        );
    }

    #[test]
    fn disturbed_request_carries_text_tags() {
        let mut e = event();
        e.status = Some(500);
        e.total_ms = 1310.0;
        e.applied = vec![
            AppliedModule {
                rule_id: "slow".into(),
                module: ModuleKind::Latency,
                tag: "+1300ms".into(),
                path: "/api/**".into(),
                method: None,
                probability: 100.0,
                scenario: None,
            },
            AppliedModule {
                rule_id: "orders-500".into(),
                module: ModuleKind::Error,
                tag: "500".into(),
                path: "/api/orders".into(),
                method: Some("GET".into()),
                probability: 30.0,
                scenario: Some(vulna_core::ScenarioSource {
                    scenario: "bad-deploy".into(),
                    block: 1,
                    track: vulna_core::Track::Api,
                    name: None,
                }),
            },
        ];
        assert_eq!(
            line(&e),
            "05:46:40.123  GET     500    1.31s  /api/orders?page=2  << +1300ms latency:slow, 500 error:orders-500 via bad-deploy/2 (upstream 200)"
        );
    }

    #[test]
    fn a_body_that_breaks_off_gets_its_own_line() {
        let mut e = event();
        e.body = Some(BodyOutcome {
            state: BodyState::Failed,
            bytes: 1229,
            ms: 3.6,
            error: Some("error reading a body from connection".into()),
        });
        let mut out = String::new();
        format_body(&mut out, &e, &TimeZone::UTC, Style::Plain);
        assert_eq!(
            out,
            "05:46:40.123  GET     200     16ms  /api/orders?page=2  << body cut off after 1.2 KiB: error reading a body from connection"
        );

        e.body = Some(BodyOutcome {
            state: BodyState::Abandoned,
            bytes: 10,
            ms: 0.0,
            error: Some("client closed the connection before the body ended".into()),
        });
        out.clear();
        format_body(&mut out, &e, &TimeZone::UTC, Style::Plain);
        assert!(
            out.ends_with("<< client left during the body after 10 B"),
            "{out}"
        );

        e.body = Some(BodyOutcome {
            state: BodyState::Complete,
            ..BodyOutcome::default()
        });
        out.clear();
        format_body(&mut out, &e, &TimeZone::UTC, Style::Plain);
        assert_eq!(out, "");
    }

    #[test]
    fn byte_counts_are_compact() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1 KiB");
        assert_eq!(format_bytes(64 * 1024), "64 KiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 + 400_000), "3.4 MiB");
    }

    #[test]
    fn durations_are_compact() {
        assert_eq!(format_duration(0.4), "<1ms");
        assert_eq!(format_duration(12.4), "12ms");
        assert_eq!(format_duration(999.4), "999ms");
        assert_eq!(format_duration(999.6), "1.00s");
        assert_eq!(format_duration(1310.0), "1.31s");
    }

    #[test]
    fn abandoned_request_has_no_status() {
        let mut e = event();
        e.status = None;
        e.error = Some("client closed the connection before the response".into());
        assert_eq!(
            line(&e),
            "05:46:40.123  GET     ---     12ms  /api/orders?page=2  client closed the connection before the response"
        );
    }

    #[test]
    fn upstream_failure_shows_the_error() {
        let mut e = event();
        e.status = Some(502);
        e.upstream_status = None;
        e.error = Some("connection refused".into());
        assert!(line(&e).ends_with("502     12ms  /api/orders?page=2  connection refused"));
    }
}
