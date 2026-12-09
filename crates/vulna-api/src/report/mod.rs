//! The session report: what happened to the traffic over a whole run.
//!
//! A [`Recorder`] tallies every event as it is recorded, so the totals hold
//! for runs far longer than the event log keeps. It also follows the player,
//! for the scenario timeline. [`SessionReport`] is the result, as JSON, and
//! [`markdown`] and [`junit`] render it for people and CI.

mod histogram;
mod junit;
mod markdown;
mod tally;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vulna_core::{AppliedModule, BodyState, ModuleKind, ScenarioSource, Track};

pub use junit::junit;
pub use markdown::markdown;
pub use tally::Recorder;

/// The report's schema version. It goes up when a field changes meaning or
/// goes away; new fields can appear without it.
pub const REPORT_VERSION: u32 = 1;

/// Distinct endpoints counted on their own; the rest share one row.
pub const MAX_ENDPOINTS: usize = 500;
/// Requests listed in [`SessionReport::slowest`].
pub const MAX_SLOWEST: usize = 10;
/// Failed requests listed in [`SessionReport::failures`], the first ones.
pub const MAX_FAILURES: usize = 50;
/// Block spans kept in [`SessionReport::timeline`], the first ones.
pub const MAX_TIMELINE: usize = 1000;

/// Everything Vulna saw since it started. Times named `*_ms` without `_at`
/// are milliseconds since `started_at_ms`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SessionReport {
    /// The schema's version, 1 for now. It goes up when a field changes
    /// meaning or goes away; new fields can appear without it.
    pub report_version: u32,
    pub vulna_version: String,
    /// The `run_id` of `/api/status`; event `seq` numbers belong to it.
    pub run_id: u64,
    /// Unix time in milliseconds.
    pub started_at_ms: u64,
    /// Unix time in milliseconds at which the report was made.
    pub ended_at_ms: u64,
    /// The global seed, when set.
    pub seed: Option<u64>,
    pub totals: Totals,
    /// By method and route, most requests first. A route is the path without
    /// its query, with numeric, UUID and long hex segments as `:id`. Past
    /// 500 endpoints, the rest share a row with method `*` and route
    /// `(other)`.
    pub endpoints: Vec<EndpointStats>,
    /// The rules and scenario blocks that fired, most first.
    pub rules: Vec<RuleStats>,
    /// Each scenario that played, in order.
    pub plays: Vec<PlaySpan>,
    /// Each stretch a scenario block was on, in the order they started.
    pub timeline: Vec<BlockSpan>,
    /// Block spans past the first 1000, left out of `timeline`.
    pub timeline_omitted: u64,
    /// The 10 slowest requests, slowest first.
    pub slowest: Vec<RequestSummary>,
    /// The first 50 failed requests, in order; `totals.failed` counts them
    /// all.
    pub failures: Vec<RequestSummary>,
    /// How `vulna run` went; absent from `/api/report`.
    pub run: Option<RunSummary>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Totals {
    /// Requests, without the connections an Offline rule reset as a whole.
    pub requests: u64,
    /// Requests a module fired on.
    pub disturbed: u64,
    /// Requests a scenario block fired on.
    pub scenario_fired: u64,
    /// Requests the app got no whole answer to: no response, a 5xx, a 4xx a
    /// module sent, or a body that broke off.
    pub failed: u64,
    /// Requests that got no response at all.
    pub no_response: u64,
    /// Bodies that broke off before their end.
    pub bodies_cut: u64,
    /// Bodies the app stopped reading before their end.
    pub bodies_abandoned: u64,
    /// Responses a Mutate rule changed.
    pub mutated: u64,
    /// Connections an Offline rule reset as a whole.
    pub connections_reset: u64,
    /// Responses whose body was still arriving when the report was made.
    pub in_flight: u64,
    /// Delay Vulna added, summed over all requests.
    pub injected_ms: f64,
    /// Statuses the app received, lowest first.
    pub statuses: Vec<StatusCount>,
    pub latency: Latency,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StatusCount {
    pub status: u16,
    pub count: u64,
}

/// Time from the request to the end of its body. Percentiles are within
/// about 2% of the exact value; all zero without requests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Latency {
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct EndpointStats {
    pub method: String,
    pub route: String,
    pub requests: u64,
    pub disturbed: u64,
    pub failed: u64,
    pub no_response: u64,
    pub statuses: Vec<StatusCount>,
    pub latency: Latency,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleStats {
    /// The Rack rule, or `scenario/n` for a block's own disturbance.
    pub rule_id: String,
    pub module: ModuleKind,
    /// The block that turned the rule on; absent for the Rack's rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub scenario: Option<ScenarioSource>,
    /// Requests (and reset connections) it fired on.
    pub fired: u64,
    /// Of those, the ones that failed.
    pub failed: u64,
}

/// A scenario playing, from start to stop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PlaySpan {
    pub scenario: String,
    /// Its display name, when it is known.
    pub name: Option<String>,
    pub start_ms: u64,
    /// `null` while it still plays.
    pub end_ms: Option<u64>,
    /// Passes completed, when it loops.
    pub passes: u64,
}

/// A stretch of time a scenario block was on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BlockSpan {
    pub scenario: String,
    /// The block's index in the scenario's `block` list, from 0.
    pub block: u32,
    /// The pass it belongs to, from 0.
    pub pass: u64,
    /// The block's label, track and what it turns on, when the scenario is
    /// still known when the report is made.
    pub name: Option<String>,
    pub track: Option<Track>,
    /// Its own disturbance's module; absent for a block of Rack rules.
    pub module: Option<ModuleKind>,
    /// The Rack rules it turns on; empty for its own disturbance.
    pub rules: Vec<String>,
    pub start_ms: u64,
    /// `null` while it is still on.
    pub end_ms: Option<u64>,
    /// Requests (and reset connections) the block fired on during the span.
    pub fired: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RequestSummary {
    /// The event's `seq`, for `/api/events` and the HAR file.
    pub seq: u64,
    /// When the request started.
    pub at_ms: u64,
    pub method: String,
    /// The path without its query, which may hold secrets.
    pub path: String,
    /// What the app received; `null` when it got no response.
    pub status: Option<u16>,
    pub upstream_status: Option<u16>,
    /// From the request to the end of its body.
    pub duration_ms: f64,
    /// Delay Vulna added.
    pub injected_ms: f64,
    /// How the body ended; `null` without a response.
    pub body: Option<BodyState>,
    pub applied: Vec<AppliedModule>,
    pub error: Option<String>,
}

/// How `vulna run` went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RunSummary {
    /// The scenario it played.
    pub scenario: Option<String>,
    pub ended_by: RunEnd,
    /// The command's exit; absent without a command, or when it never ran.
    pub command: Option<CommandExit>,
    /// The `--expect` checks.
    pub checks: Vec<CheckResult>,
    /// What `vulna run` exits with.
    pub exit_code: u8,
    /// The HAR file written next to the report, if any.
    pub har: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RunEnd {
    /// The command exited.
    Command,
    /// The scenario played to its end.
    Scenario,
    /// The scenario was stopped through the control API, or deleted.
    Stopped,
    /// `--duration` ran out.
    Duration,
    /// Vulna got Ctrl-C, SIGTERM or SIGHUP.
    Signal,
    /// Vulna failed.
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CommandExit {
    /// Its exit code, when it exited on its own.
    pub code: Option<i32>,
    /// The signal that killed it, otherwise.
    pub signal: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CheckResult {
    /// The check as given, e.g. `failed<=3`.
    pub expect: String,
    pub actual: f64,
    pub passed: bool,
}

impl SessionReport {
    /// The share of requests a module fired on, from 0 to 1.
    #[must_use]
    pub fn disturbed_share(&self) -> f64 {
        share(self.totals.disturbed, self.totals.requests)
    }
}

#[allow(clippy::cast_precision_loss, reason = "counts stay far below 2^52")]
fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

#[cfg(test)]
mod tests;
