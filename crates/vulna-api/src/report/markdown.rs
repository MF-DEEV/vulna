//! The report as GitHub-flavoured Markdown, short enough for a job summary.

use std::fmt::Write as _;

use vulna_core::{AppliedModule, BodyState, Track, scenario::block_rule_id};

use super::{
    BlockSpan, CommandExit, EndpointStats, RequestSummary, RunEnd, SessionReport, StatusCount,
};

/// Endpoints listed in Markdown; the JSON report has them all.
const ENDPOINT_ROWS: usize = 50;

/// Renders `report` as Markdown that reads well in `$GITHUB_STEP_SUMMARY`.
#[must_use]
pub fn markdown(report: &SessionReport) -> String {
    let mut out = String::new();
    out.push_str("## Vulna report\n\n");
    out.push_str(&headline(report));
    out.push_str("\n\n");
    totals(&mut out, report);
    checks(&mut out, report);
    timeline(&mut out, report);
    rules(&mut out, report);
    lists(&mut out, report);
    if let Some(har) = report.run.as_ref().and_then(|r| r.har.as_deref()) {
        let _ = writeln!(
            out,
            "The requests Vulna still held in its log are in {}.\n",
            code(har)
        );
    }
    out
}

fn totals(out: &mut String, report: &SessionReport) {
    let t = &report.totals;
    out.push_str(
        "| Requests | Disturbed | Failed | No response | Reset connections | Bodies cut | Mutated | p50 | p95 | p99 | Max |\n",
    );
    out.push_str("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    let _ = writeln!(
        out,
        "| {} | {} ({:.1}%) | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
        t.requests,
        t.disturbed,
        report.disturbed_share() * 100.0,
        t.failed,
        t.no_response,
        t.connections_reset,
        t.bodies_cut,
        t.mutated,
        duration(t.latency.p50_ms),
        duration(t.latency.p95_ms),
        duration(t.latency.p99_ms),
        duration(t.latency.max_ms),
    );
    out.push('\n');
    let mut notes = Vec::new();
    if !t.statuses.is_empty() {
        notes.push(format!("Statuses: {}.", statuses(&t.statuses)));
    }
    if t.injected_ms > 0.0 {
        notes.push(format!("Vulna added {} of delay.", duration(t.injected_ms)));
    }
    if t.connections_reset > 0 {
        notes.push(
            "Connections an Offline rule reset as a whole are counted apart from requests."
                .to_owned(),
        );
    }
    if t.in_flight > 0 {
        notes.push(format!(
            "{} response{} still streaming.",
            t.in_flight,
            if t.in_flight == 1 { " was" } else { "s were" }
        ));
    }
    if !notes.is_empty() {
        out.push_str(&notes.join(" "));
        out.push_str("\n\n");
    }
}

fn checks(out: &mut String, report: &SessionReport) {
    let Some(run) = report.run.as_ref().filter(|r| !r.checks.is_empty()) else {
        return;
    };
    out.push_str("### Checks\n\n| Check | Actual | Result |\n|---|---:|---|\n");
    for check in &run.checks {
        let _ = writeln!(
            out,
            "| {} | {} | {} |",
            code(&check.expect),
            number(check.actual),
            if check.passed { "passed" } else { "**failed**" }
        );
    }
    out.push('\n');
}

fn timeline(out: &mut String, report: &SessionReport) {
    if report.timeline.is_empty() {
        return;
    }
    out.push_str("### Scenario timeline\n\n");
    out.push_str("| From | To | Block | Track | Turns on | Fired |\n");
    out.push_str("|---:|---:|---|---|---|---:|\n");
    for span in &report.timeline {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} |",
            clock(span.start_ms),
            span.end_ms.map_or_else(|| "still on".to_owned(), clock),
            block(span),
            span.track.map_or("", Track::as_str),
            turns_on(span),
            span.fired,
        );
    }
    if report.timeline_omitted > 0 {
        let _ = writeln!(
            out,
            "\n{} later block span{} left out.",
            report.timeline_omitted,
            if report.timeline_omitted == 1 {
                " is"
            } else {
                "s are"
            }
        );
    }
    out.push('\n');
}

fn rules(out: &mut String, report: &SessionReport) {
    if report.rules.is_empty() {
        return;
    }
    out.push_str("### Rules that fired\n\n| Rule | Module | Fired | Failed |\n");
    out.push_str("|---|---|---:|---:|\n");
    for rule in &report.rules {
        let via = rule
            .scenario
            .as_ref()
            .filter(|s| !rule.rule_id.starts_with(&format!("{}/", s.scenario)))
            .map(|s| {
                format!(
                    " via {}",
                    code(&block_rule_id(&s.scenario, s.block as usize))
                )
            })
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "| {}{via} | {} | {} | {} |",
            code(&rule.rule_id),
            rule.module,
            rule.fired,
            rule.failed
        );
    }
    out.push('\n');
}

/// Endpoints, the slowest and the failed requests, folded away.
fn lists(out: &mut String, report: &SessionReport) {
    if !report.endpoints.is_empty() {
        let all = report.endpoints.len();
        let shown = all.min(ENDPOINT_ROWS);
        let title = if shown < all {
            format!("Endpoints (the {shown} busiest of {all})")
        } else {
            format!("Endpoints ({all})")
        };
        details(out, &title, |out| {
            out.push_str("| Endpoint | Requests | Disturbed | Failed | Statuses | p95 | Max |\n");
            out.push_str("|---|---:|---:|---:|---|---:|---:|\n");
            for e in &report.endpoints[..shown] {
                endpoint_row(out, e);
            }
        });
    }
    if !report.slowest.is_empty() {
        details(out, "Slowest requests", |out| {
            requests_table(out, &report.slowest);
        });
    }
    if !report.failures.is_empty() {
        let failed = report.totals.failed;
        let title = if (report.failures.len() as u64) < failed {
            format!(
                "Failed requests (the first {} of {failed})",
                report.failures.len()
            )
        } else {
            format!("Failed requests ({failed})")
        };
        details(out, &title, |out| requests_table(out, &report.failures));
    }
}

fn headline(report: &SessionReport) -> String {
    #[allow(clippy::cast_precision_loss, reason = "exact up to 2^53 ms")]
    let length = duration(report.ended_at_ms.saturating_sub(report.started_at_ms) as f64);
    let scenario = report
        .run
        .as_ref()
        .and_then(|r| r.scenario.as_deref())
        .map(|id| {
            let name = report
                .plays
                .iter()
                .find(|p| p.scenario == id)
                .and_then(|p| p.name.as_deref());
            match name {
                Some(name) => format!("Played {} ({})", text(name), code(id)),
                None => format!("Played {}", code(id)),
            }
        });
    let mut line = match scenario {
        Some(played) => format!("{played} for {length}."),
        None => format!("A session of {length}."),
    };
    if let Some(run) = &report.run {
        let ending = match (run.ended_by, run.command) {
            (RunEnd::Command, Some(exit)) => format!("The command {}.", exited(exit)),
            (RunEnd::Scenario, _) => "The scenario played to its end.".to_owned(),
            (RunEnd::Stopped, _) => "The scenario was stopped through the control API.".to_owned(),
            (RunEnd::Duration, _) => "The run reached its `--duration`.".to_owned(),
            (RunEnd::Signal, _) => "The run was interrupted.".to_owned(),
            (RunEnd::Error, _) => "Vulna failed during the run.".to_owned(),
            (RunEnd::Command, None) => "The command ended.".to_owned(),
        };
        let _ = write!(line, " {ending} Vulna exited with {}.", run.exit_code);
    }
    line
}

fn exited(exit: CommandExit) -> String {
    match (exit.code, exit.signal) {
        (Some(code), _) => format!("exited with {code}"),
        (None, Some(signal)) => format!("was killed by signal {signal}"),
        (None, None) => "ended".to_owned(),
    }
}

fn details(out: &mut String, summary: &str, body: impl FnOnce(&mut String)) {
    let _ = write!(
        out,
        "<details><summary>{}</summary>\n\n",
        summary.replace('<', "&lt;")
    );
    body(out);
    out.push_str("\n</details>\n\n");
}

fn endpoint_row(out: &mut String, e: &EndpointStats) {
    let mut statuses = statuses(&e.statuses);
    if e.no_response > 0 {
        if !statuses.is_empty() {
            statuses.push_str(", ");
        }
        let _ = write!(statuses, "none × {}", e.no_response);
    }
    let _ = writeln!(
        out,
        "| {} | {} | {} | {} | {} | {} | {} |",
        code(&format!("{} {}", e.method, e.route)),
        e.requests,
        e.disturbed,
        e.failed,
        statuses,
        duration(e.latency.p95_ms),
        duration(e.latency.max_ms),
    );
}

fn requests_table(out: &mut String, requests: &[RequestSummary]) {
    out.push_str("| At | Request | Status | Took | What happened |\n");
    out.push_str("|---:|---|---|---:|---|\n");
    for r in requests {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            clock(r.at_ms),
            code(&format!("{} {}", r.method, r.path)),
            status(r),
            duration(r.duration_ms),
            happened(r),
        );
    }
}

fn status(r: &RequestSummary) -> String {
    let delivered = r
        .status
        .map_or_else(|| "none".to_owned(), |s| s.to_string());
    match r.upstream_status {
        Some(upstream) if r.status != Some(upstream) => {
            format!("{delivered} (upstream {upstream})")
        }
        _ => delivered,
    }
}

fn happened(r: &RequestSummary) -> String {
    let mut parts: Vec<String> = r.applied.iter().map(fired).collect();
    match r.body {
        Some(BodyState::Failed) if parts.is_empty() => parts.push("body cut off".to_owned()),
        Some(BodyState::Abandoned) => parts.push("app stopped reading".to_owned()),
        _ => {}
    }
    if parts.is_empty()
        && let Some(error) = &r.error
    {
        parts.push(text(error));
    }
    parts.join(", ")
}

fn fired(a: &AppliedModule) -> String {
    format!("{} {}", text(&a.tag), code(&a.rule_id))
}

fn block(span: &BlockSpan) -> String {
    let id = code(&block_rule_id(&span.scenario, span.block as usize));
    match &span.name {
        Some(name) => format!("{} {id}", text(name)),
        None => id,
    }
}

fn turns_on(span: &BlockSpan) -> String {
    match (span.module, span.rules.as_slice()) {
        (Some(module), _) => module.to_string(),
        (None, []) => String::new(),
        (None, rules) => rules.iter().map(|r| code(r)).collect::<Vec<_>>().join(", "),
    }
}

fn statuses(statuses: &[StatusCount]) -> String {
    statuses
        .iter()
        .map(|s| format!("{} × {}", s.status, s.count))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `840 ms`, `1.2 s`, `1m 02s`.
fn duration(ms: f64) -> String {
    if ms < 10.0 {
        format!("{ms:.1} ms")
    } else if ms < 1000.0 {
        format!("{} ms", number(ms.round()))
    } else if ms < 60_000.0 {
        format!("{:.1} s", ms / 1000.0)
    } else {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive duration in whole seconds"
        )]
        let secs = (ms / 1000.0).round() as u64;
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}

/// An offset as `m:ss.s`.
fn clock(ms: u64) -> String {
    let tenths = ms / 100;
    format!("{}:{:02}.{}", tenths / 600, (tenths / 10) % 60, tenths % 10)
}

fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    }
}

/// Plain text in a table cell, with Markdown and HTML taken literally.
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '#' | '~' | '!' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// A code span in a table cell. Backslash escapes don't work in code spans,
/// except that GitHub reads `\|` as a pipe inside a table.
fn code(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .replace('|', "\\|");
    let longest = s
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest + 1);
    let pad = if s.starts_with('`') || s.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{s}{pad}{fence}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_durations_and_offsets() {
        assert_eq!(duration(0.04), "0.0 ms");
        assert_eq!(duration(3.25), "3.2 ms");
        assert_eq!(duration(12.4), "12 ms");
        assert_eq!(duration(840.2), "840 ms");
        assert_eq!(duration(1234.0), "1.2 s");
        assert_eq!(duration(62_000.0), "1m 02s");
        assert_eq!(clock(0), "0:00.0");
        assert_eq!(clock(30_049), "0:30.0");
        assert_eq!(clock(61_500), "1:01.5");
    }

    #[test]
    fn escapes_cells() {
        assert_eq!(code("GET /a|b"), "`GET /a\\|b`");
        assert_eq!(code("a`b"), "``a`b``");
        assert_eq!(code("`a"), "`` `a ``");
        assert_eq!(code("a\nb"), "`a b`");
        assert_eq!(text("<b>|*x*"), "\\<b\\>\\|\\*x\\*");
        assert_eq!(text("&lt;"), "&amp;lt;");
    }
}
