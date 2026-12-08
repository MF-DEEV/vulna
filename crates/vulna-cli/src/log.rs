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
use vulna_core::{Engine, EventSink, RequestEvent};
use vulna_proxy::Upstreams;

/// Events waiting to be printed before new ones are dropped.
const BACKLOG: usize = 4096;

pub(crate) struct Banner<'a> {
    pub(crate) proxy: &'a SocketAddr,
    pub(crate) panel: &'a SocketAddr,
    /// Whether the binary carries the panel UI or only the API.
    pub(crate) panel_ui: bool,
    pub(crate) upstreams: &'a Upstreams,
    pub(crate) engine: &'a Engine,
    pub(crate) config: Option<&'a Path>,
    pub(crate) save: Option<&'a Path>,
}

pub(crate) fn banner(b: &Banner<'_>) {
    let mut out = String::new();
    let _ = writeln!(out, "vulna {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "  proxy     http://{}", display_addr(b.proxy));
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
    if let Some(path) = b.config {
        let _ = writeln!(out, "  config    {}", path.display());
    }
    match b.save {
        Some(path) => {
            let _ = writeln!(out, "  saving    rule edits to {}", path.display());
        }
        None => {
            let _ = writeln!(out, "  saving    off, rule edits stay in memory");
        }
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
    print!("{out}");
}

/// Shows `localhost` for loopback binds, since that is what users type.
pub(crate) fn display_addr(addr: &SocketAddr) -> String {
    if addr.ip().is_loopback() {
        format!("localhost:{}", addr.port())
    } else {
        addr.to_string()
    }
}

/// Prints one line per request from a background task, so request handling never
/// waits on stdout.
#[derive(Debug)]
pub(crate) struct TerminalLog {
    tx: mpsc::Sender<RequestEvent>,
    dropped: AtomicU64,
}

impl TerminalLog {
    pub(crate) fn spawn() -> Self {
        let (tx, mut rx) = mpsc::channel::<RequestEvent>(BACKLOG);
        let style = Style::detect();
        let tz = TimeZone::system();
        tokio::spawn(async move {
            let mut line = String::new();
            while let Some(event) = rx.recv().await {
                line.clear();
                format_event(&mut line, &event, &tz, style);
                let mut stdout = std::io::stdout().lock();
                if writeln!(stdout, "{line}").is_err() {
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

impl EventSink for TerminalLog {
    fn record(&self, event: RequestEvent) {
        // A closed channel means stdout went away (e.g. piped into `head`); there
        // is nobody left to warn.
        if let Err(mpsc::error::TrySendError::Full(_)) = self.tx.try_send(event) {
            let dropped = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped.is_power_of_two() {
                tracing::warn!(dropped, "terminal log is falling behind, skipping lines");
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Plain,
    Ansi,
}

impl Style {
    fn detect() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        if !no_color && std::io::stdout().is_terminal() {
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
    let time = i64::try_from(event.started_at_ms)
        .ok()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map_or_else(
            || "--:--:--.---".to_owned(),
            |ts| {
                ts.to_zoned_datetime(tz.clone())
                    .strftime("%H:%M:%S%.3f")
                    .to_string()
            },
        );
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
    use vulna_core::{AppliedModule, ModuleKind};

    use super::*;

    fn event() -> RequestEvent {
        RequestEvent {
            id: 1,
            seq: 0,
            started_at_ms: 1_765_000_000_123,
            method: "GET".into(),
            path: "/api/orders?page=2".into(),
            upstream: Some("api".into()),
            upstream_status: Some(200),
            status: Some(200),
            upstream_ms: 12.0,
            injected_ms: 0.0,
            total_ms: 12.4,
            applied: vec![],
            error: None,
            upgrade: false,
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
            },
            AppliedModule {
                rule_id: "orders-500".into(),
                module: ModuleKind::Error,
                tag: "500".into(),
                path: "/api/orders".into(),
                method: Some("GET".into()),
                probability: 30.0,
            },
        ];
        assert_eq!(
            line(&e),
            "05:46:40.123  GET     500    1.31s  /api/orders?page=2  << +1300ms latency:slow, 500 error:orders-500 (upstream 200)"
        );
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
