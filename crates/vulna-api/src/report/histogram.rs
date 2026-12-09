//! Durations on a log scale, for percentiles without keeping every sample.

use std::collections::BTreeMap;

use super::Latency;

/// Buckets per doubling: each bucket is about 2.2% wide.
const STEPS: f64 = 32.0;

/// Counts durations in buckets that grow by 2^(1/32), so a percentile read
/// back is within about 2% of the exact one. Sparse, since traffic usually
/// fills only a few dozen buckets.
#[derive(Clone, Debug, Default)]
pub(super) struct Histogram {
    buckets: BTreeMap<u32, u64>,
    count: u64,
    max: f64,
}

impl Histogram {
    pub(super) fn add(&mut self, ms: f64) {
        let ms = if ms.is_finite() { ms.max(0.0) } else { 0.0 };
        *self.buckets.entry(bucket(ms)).or_default() += 1;
        self.count += 1;
        self.max = self.max.max(ms);
    }

    /// The smallest bucket bound that `q` of the durations fit under, capped
    /// at the largest duration seen.
    pub(super) fn quantile(&self, q: f64) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "the rank lies within 1..=count"
        )]
        let rank = ((q * self.count as f64).ceil() as u64).clamp(1, self.count);
        let mut seen = 0;
        for (&bucket, &n) in &self.buckets {
            seen += n;
            if seen >= rank {
                return upper_bound(bucket).min(self.max);
            }
        }
        self.max
    }

    pub(super) fn latency(&self) -> Latency {
        Latency {
            p50_ms: round(self.quantile(0.50)),
            p95_ms: round(self.quantile(0.95)),
            p99_ms: round(self.quantile(0.99)),
            max_ms: round(self.max),
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a day in milliseconds is bucket 870"
)]
fn bucket(ms: f64) -> u32 {
    ((ms + 1.0).log2() * STEPS).floor() as u32
}

fn upper_bound(bucket: u32) -> f64 {
    (f64::from(bucket + 1) / STEPS).exp2() - 1.0
}

/// To a tenth of a millisecond, which is all a report needs.
pub(super) fn round(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_are_within_two_percent() {
        let mut h = Histogram::default();
        for ms in 1..=1000 {
            h.add(f64::from(ms));
        }
        for (q, exact) in [(0.5, 500.0), (0.95, 950.0), (0.99, 990.0)] {
            let got = h.quantile(q);
            assert!(
                (got - exact).abs() / exact < 0.025,
                "p{q}: {got} vs {exact}"
            );
            assert!(got >= exact, "a bound, never below: {got} vs {exact}");
        }
        assert!((h.quantile(1.0) - 1000.0).abs() < f64::EPSILON);
    }

    #[test]
    fn empty_and_odd_values() {
        let mut h = Histogram::default();
        assert_eq!(h.latency(), Latency::default());
        h.add(f64::NAN);
        h.add(-5.0);
        h.add(0.0);
        assert_eq!(h.count, 3);
        assert!(h.quantile(0.99).abs() < f64::EPSILON);
        h.add(86_400_000.0);
        assert!((h.quantile(1.0) - 86_400_000.0).abs() < f64::EPSILON);
    }
}
