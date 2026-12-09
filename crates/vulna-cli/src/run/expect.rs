//! `--expect` checks on the session report.

use std::{fmt, str::FromStr};

use vulna_api::{SessionReport, report::CheckResult};

/// A threshold on one number in the report, such as `failed<=10`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Check {
    metric: Metric,
    op: Op,
    value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Metric {
    Requests,
    Disturbed,
    Failed,
    NoResponse,
    BodiesCut,
    Mutated,
    ConnectionsReset,
    ScenarioFired,
    P50Ms,
    P95Ms,
    P99Ms,
}

impl Metric {
    const ALL: [(Self, &'static str); 11] = [
        (Self::Requests, "requests"),
        (Self::Disturbed, "disturbed"),
        (Self::Failed, "failed"),
        (Self::NoResponse, "no_response"),
        (Self::BodiesCut, "bodies_cut"),
        (Self::Mutated, "mutated"),
        (Self::ConnectionsReset, "connections_reset"),
        (Self::ScenarioFired, "scenario_fired"),
        (Self::P50Ms, "p50_ms"),
        (Self::P95Ms, "p95_ms"),
        (Self::P99Ms, "p99_ms"),
    ];

    fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(m, _)| *m == self)
            .map_or("", |(_, name)| name)
    }

    #[allow(clippy::cast_precision_loss, reason = "counts stay far below 2^52")]
    fn read(self, report: &SessionReport) -> f64 {
        let t = &report.totals;
        match self {
            Self::Requests => t.requests as f64,
            Self::Disturbed => t.disturbed as f64,
            Self::Failed => t.failed as f64,
            Self::NoResponse => t.no_response as f64,
            Self::BodiesCut => t.bodies_cut as f64,
            Self::Mutated => t.mutated as f64,
            Self::ConnectionsReset => t.connections_reset as f64,
            Self::ScenarioFired => report
                .rules
                .iter()
                .filter(|r| r.scenario.is_some())
                .map(|r| r.fired)
                .sum::<u64>() as f64,
            Self::P50Ms => t.latency.p50_ms,
            Self::P95Ms => t.latency.p95_ms,
            Self::P99Ms => t.latency.p99_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
    Ne,
}

impl Op {
    /// Longest first, so `>=` isn't read as `>`.
    const ALL: [(Self, &'static str); 6] = [
        (Self::Ge, ">="),
        (Self::Le, "<="),
        (Self::Eq, "=="),
        (Self::Ne, "!="),
        (Self::Gt, ">"),
        (Self::Lt, "<"),
    ];

    fn symbol(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(o, _)| *o == self)
            .map_or("", |(_, symbol)| symbol)
    }

    fn holds(self, actual: f64, value: f64) -> bool {
        match self {
            Self::Ge => actual >= value,
            Self::Le => actual <= value,
            Self::Gt => actual > value,
            Self::Lt => actual < value,
            Self::Eq => (actual - value).abs() < f64::EPSILON,
            Self::Ne => (actual - value).abs() >= f64::EPSILON,
        }
    }
}

impl FromStr for Check {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let names = || {
            Metric::ALL
                .iter()
                .map(|(_, name)| *name)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let Some((at, op, symbol)) = s.char_indices().find_map(|(at, _)| {
            Op::ALL
                .iter()
                .find(|(_, symbol)| s[at..].starts_with(symbol))
                .map(|&(op, symbol)| (at, op, symbol))
        }) else {
            return Err(format!(
                "`{s}` has no comparison; write it like failed<=10, with >=, <=, >, <, == or !="
            ));
        };
        let name = s[..at].trim();
        let metric = Metric::ALL
            .iter()
            .find(|(_, n)| *n == name)
            .map(|&(m, _)| m)
            .ok_or_else(|| format!("unknown metric `{name}`; use one of {}", names()))?;
        let raw = s[at + symbol.len()..].trim();
        let value: f64 = raw
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite() && *v >= 0.0)
            .ok_or_else(|| format!("`{raw}` is not a number of zero or more"))?;
        Ok(Self { metric, op, value })
    }
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}{}",
            self.metric.name(),
            self.op.symbol(),
            self.value
        )
    }
}

impl Check {
    pub(crate) fn evaluate(&self, report: &SessionReport) -> CheckResult {
        let actual = self.metric.read(report);
        CheckResult {
            expect: self.to_string(),
            actual,
            passed: self.op.holds(actual, self.value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_checks() {
        let check: Check = "failed <= 10".parse().unwrap();
        assert_eq!(
            check,
            Check {
                metric: Metric::Failed,
                op: Op::Le,
                value: 10.0
            }
        );
        assert_eq!(check.to_string(), "failed<=10");
        assert_eq!(
            "p95_ms<1500.5".parse::<Check>().unwrap().to_string(),
            "p95_ms<1500.5"
        );
        assert_eq!(
            "scenario_fired>0".parse::<Check>().unwrap().op,
            Op::Gt,
            "not read as >= or as part of the name"
        );
        assert_eq!("requests!=0".parse::<Check>().unwrap().op, Op::Ne);
        for bad in [
            "failed",
            "speed>1",
            "failed<=x",
            "failed<=-1",
            "failed<=inf",
            "<=1",
        ] {
            assert!(bad.parse::<Check>().is_err(), "{bad}");
        }
        assert!(
            "speed>1"
                .parse::<Check>()
                .unwrap_err()
                .contains("scenario_fired")
        );
    }
}
