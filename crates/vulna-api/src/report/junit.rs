//! The report as `JUnit` XML, for CI systems that show test results.

use std::fmt::Write as _;

use super::{SessionReport, markdown};

/// Renders `report` as a `JUnit` test suite: a test case per `--expect`
/// check, or a single passing `session` case without checks. The totals go
/// in as properties and the Markdown report as the suite's output.
#[must_use]
pub fn junit(report: &SessionReport) -> String {
    let checks = report.run.as_ref().map_or(&[][..], |r| &r.checks[..]);
    let failures = checks.iter().filter(|c| !c.passed).count();
    let tests = checks.len().max(1);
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
    let properties: [(&str, String); 9] = [
        ("requests", t.requests.to_string()),
        ("disturbed", t.disturbed.to_string()),
        ("failed", t.failed.to_string()),
        ("no_response", t.no_response.to_string()),
        ("bodies_cut", t.bodies_cut.to_string()),
        ("mutated", t.mutated.to_string()),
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
    if checks.is_empty() {
        out.push_str("    <testcase classname=\"vulna\" name=\"session\" time=\"0\"/>\n");
    }
    for check in checks {
        let _ = write!(
            out,
            "    <testcase classname=\"vulna.expect\" name=\"{}\" time=\"0\"",
            escape(&check.expect)
        );
        if check.passed {
            out.push_str("/>\n");
        } else {
            let _ = writeln!(
                out,
                ">\n      <failure message=\"expected {}, got {}\" type=\"expect\"/>\n    </testcase>",
                escape(&check.expect),
                check.actual
            );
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
