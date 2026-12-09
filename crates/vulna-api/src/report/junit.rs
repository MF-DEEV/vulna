//! The report as `JUnit` XML, for CI systems that show test results.

use std::fmt::Write as _;

use super::{RunEnd, RunSummary, SessionReport, markdown};

/// A test case: its class, its name, and why it failed.
type Case = (&'static str, String, Option<String>);

/// Renders `report` as a `JUnit` test suite. A `vulna run` report has a
/// `run` case that fails when the run ended badly, other than by a failed
/// check, and a case per `--expect` check; a report without either has a
/// single passing `session` case. The totals go in as properties and the
/// Markdown report as the suite's output.
#[must_use]
pub fn junit(report: &SessionReport) -> String {
    let cases = cases(report);
    let failures = cases
        .iter()
        .filter(|(_, _, failure)| failure.is_some())
        .count();
    let tests = cases.len();
    #[allow(clippy::cast_precision_loss, reason = "exact up to 2^53 ms")]
    let seconds = report.ended_at_ms.saturating_sub(report.started_at_ms) as f64 / 1000.0;
    let name = match report.run.as_ref().and_then(|r| r.scenario.as_deref()) {
        Some(id) => format!("vulna: {id}"),
        None => "vulna".to_owned(),
    };
    let started = timestamp(report.started_at_ms);

    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        out,
        "<testsuites name=\"vulna\" tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" time=\"{seconds:.3}\">"
    );
    let _ = writeln!(
        out,
        "  <testsuite name=\"{}\" tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" skipped=\"0\" time=\"{seconds:.3}\" timestamp=\"{started}\">",
        escape(&name)
    );
    out.push_str("    <properties>\n");
    let t = &report.totals;
    let properties: [(&str, String); 10] = [
        ("requests", t.requests.to_string()),
        ("disturbed", t.disturbed.to_string()),
        ("failed", t.failed.to_string()),
        ("no_response", t.no_response.to_string()),
        ("bodies_cut", t.bodies_cut.to_string()),
        ("mutated", t.mutated.to_string()),
        ("connections_reset", t.connections_reset.to_string()),
        ("p95_ms", t.latency.p95_ms.to_string()),
        (
            "seed",
            report.seed.map_or_else(String::new, |s| s.to_string()),
        ),
        ("vulna_version", report.vulna_version.clone()),
    ];
    for (key, value) in properties {
        let _ = writeln!(
            out,
            "      <property name=\"{key}\" value=\"{}\"/>",
            escape(&value)
        );
    }
    out.push_str("    </properties>\n");
    for (class, name, failure) in &cases {
        let _ = write!(
            out,
            "    <testcase classname=\"{class}\" name=\"{}\" time=\"0\"",
            escape(name)
        );
        match failure {
            None => out.push_str("/>\n"),
            Some(message) => {
                let _ = writeln!(
                    out,
                    ">\n      <failure message=\"{}\"/>\n    </testcase>",
                    escape(message)
                );
            }
        }
    }
    let _ = writeln!(
        out,
        "    <system-out>{}</system-out>",
        escape(&markdown(report))
    );
    out.push_str("  </testsuite>\n</testsuites>\n");
    out
}

fn cases(report: &SessionReport) -> Vec<Case> {
    let Some(run) = &report.run else {
        return vec![("vulna", "session".to_owned(), None)];
    };
    let mut cases = vec![("vulna", "run".to_owned(), run_failure(run))];
    cases.extend(run.checks.iter().map(|check| {
        let failure =
            (!check.passed).then(|| format!("expected {}, got {}", check.expect, check.actual));
        ("vulna.expect", check.expect.clone(), failure)
    }));
    cases
}

/// Why the run went wrong, unless all that failed was a check, which has a
/// case of its own.
fn run_failure(run: &RunSummary) -> Option<String> {
    let checks_only = run.checks.iter().any(|c| !c.passed)
        && run.ended_by != RunEnd::Error
        && run.command.is_none_or(|c| c.code == Some(0));
    if run.exit_code == 0 || checks_only && run.ended_by != RunEnd::Signal {
        return None;
    }
    let why = match (run.ended_by, run.command) {
        (RunEnd::Signal, _) => "Vulna was stopped by a signal".to_owned(),
        (RunEnd::Error, _) => "Vulna failed".to_owned(),
        (_, Some(exit)) => match (exit.code, exit.signal) {
            (Some(code), _) => format!("the command exited with {code}"),
            (None, Some(signal)) => format!("the command was killed by signal {signal}"),
            (None, None) => "the command failed".to_owned(),
        },
        _ => "the run failed".to_owned(),
    };
    Some(format!("{why}; vulna run exited with {}", run.exit_code))
}

/// `2026-12-09T10:00:00`, in UTC, as `JUnit`'s `timestamp` wants it.
fn timestamp(unix_ms: u64) -> String {
    i64::try_from(unix_ms)
        .ok()
        .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .strftime("%Y-%m-%dT%H:%M:%S")
        .to_string()
}

/// Text for an attribute or element, without characters XML 1.0 forbids.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_and_escaping() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00");
        assert_eq!(timestamp(1_765_274_400_000), "2025-12-09T10:00:00");
        assert_eq!(timestamp(951_782_400_000), "2000-02-29T00:00:00");
        assert_eq!(escape("a<b>&\"'\u{1}c"), "a&lt;b&gt;&amp;&quot;&apos;c");
    }
}
