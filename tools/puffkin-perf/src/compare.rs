//! Decides whether one build is faster than another.

use serde::Serialize;

use crate::run::Metrics;

pub const MIN_PAIRS: usize = 3;
/// Differences below this are not worth reporting even when they are certain.
const MIN_CHANGE: f64 = 0.01;
/// Builds whose finished work differs by more than this did not run the same test.
const MAX_WORK_CHANGE: f64 = 0.03;
/// Two-sided 99% quantiles of Student's t distribution for 1 to 30 degrees of freedom.
/// Several metrics are judged at once, so 95% would report noise too often.
const T_99: [f64; 30] = [
    63.657, 9.925, 5.841, 4.604, 4.032, 3.707, 3.499, 3.355, 3.250, 3.169, 3.106, 3.055, 3.012,
    2.977, 2.947, 2.921, 2.898, 2.878, 2.861, 2.845, 2.831, 2.819, 2.807, 2.797, 2.787, 2.779,
    2.771, 2.763, 2.756, 2.750,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// The candidate uses less.
    Better,
    /// The candidate uses more.
    Worse,
    Inconclusive,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub metric: &'static str,
    pub base_median: f64,
    pub candidate_median: f64,
    /// Change of the candidate against the base, where -0.1 is 10% less.
    pub change: f64,
    /// 99% confidence interval of the change.
    pub interval: (f64, f64),
    pub verdict: Verdict,
}

type Metric = (&'static str, fn(&Metrics) -> f64);

const COSTS: [Metric; 5] = [
    ("mean tick ms", |metrics| metrics.mean_tick_ms),
    ("median tick ms", |metrics| metrics.median_tick_ms),
    ("95% tick ms", |metrics| metrics.p95_tick_ms),
    ("CPU cores", |metrics| metrics.cpu_cores),
    ("memory MiB", |metrics| metrics.memory_mib),
];
const WORK: [Metric; 2] = [
    ("TPS", |metrics| metrics.tps),
    ("chunks per second", |metrics| metrics.chunks_per_second),
];

/// Compares pairs of runs that were made right after each other.
pub fn compare(pairs: &[(Metrics, Metrics)]) -> Vec<Comparison> {
    COSTS
        .iter()
        .map(|(metric, value)| {
            let values: Vec<_> = pairs
                .iter()
                .map(|(base, candidate)| (value(base), value(candidate)))
                .collect();
            judge(metric, &values)
        })
        .collect()
}

/// Work that one build finished and the other did not.
pub fn work_problems(pairs: &[(Metrics, Metrics)]) -> Vec<String> {
    WORK.iter()
        .filter_map(|(metric, value)| {
            let base = median(pairs.iter().map(|(base, _)| value(base)).collect());
            let candidate = median(
                pairs
                    .iter()
                    .map(|(_, candidate)| value(candidate))
                    .collect(),
            );
            let differs = (candidate - base).abs() > MAX_WORK_CHANGE * base.max(1.0);
            differs.then(|| format!("{metric}: {base:.1} against {candidate:.1}"))
        })
        .collect()
}

fn judge(metric: &'static str, values: &[(f64, f64)]) -> Comparison {
    let ratios: Vec<f64> = values
        .iter()
        .map(|(base, candidate)| {
            (candidate.max(f64::MIN_POSITIVE) / base.max(f64::MIN_POSITIVE)).ln()
        })
        .collect();
    let count = ratios.len() as f64;
    let mean = ratios.iter().sum::<f64>() / count;
    let variance = ratios
        .iter()
        .map(|ratio| (ratio - mean).powi(2))
        .sum::<f64>()
        / (count - 1.0);
    let quantile = T_99[(ratios.len() - 2).min(T_99.len() - 1)];
    let margin = quantile * (variance / count).sqrt();
    let change = mean.exp_m1();
    let interval = ((mean - margin).exp_m1(), (mean + margin).exp_m1());
    let verdict = if interval.1 < 0.0 && change <= -MIN_CHANGE {
        Verdict::Better
    } else if interval.0 > 0.0 && change >= MIN_CHANGE {
        Verdict::Worse
    } else {
        Verdict::Inconclusive
    };
    Comparison {
        metric,
        base_median: median(values.iter().map(|(base, _)| *base).collect()),
        candidate_median: median(values.iter().map(|(_, candidate)| *candidate).collect()),
        change,
        interval,
        verdict,
    }
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(values: &[(f64, f64)]) -> Verdict {
        judge("test", values).verdict
    }

    #[test]
    fn a_steady_difference_is_reported() {
        let faster = [
            (10.0, 8.0),
            (10.4, 8.4),
            (9.8, 7.9),
            (10.1, 8.1),
            (10.2, 8.1),
        ];
        assert_eq!(verdict(&faster), Verdict::Better);
        assert_eq!(verdict(&faster.map(|(a, b)| (b, a))), Verdict::Worse);
    }

    #[test]
    fn a_shared_slowdown_does_not_hide_the_difference() {
        // The machine got slower during the test, and both builds with it.
        let drifting = [(10.0, 9.0), (14.0, 12.5), (20.0, 18.1), (30.0, 27.0)];
        assert_eq!(verdict(&drifting), Verdict::Better);
    }

    #[test]
    fn noise_and_tiny_differences_are_inconclusive() {
        let noise = [
            (10.0, 8.0),
            (9.0, 9.5),
            (11.0, 9.0),
            (10.0, 10.5),
            (9.5, 9.0),
        ];
        assert_eq!(verdict(&noise), Verdict::Inconclusive);
        assert_eq!(verdict(&[(10.0, 10.0); 4]), Verdict::Inconclusive);
        assert_eq!(verdict(&[(10.0, 9.99); 4]), Verdict::Inconclusive);
    }

    #[test]
    fn three_lucky_runs_are_not_enough() {
        assert_eq!(
            verdict(&[(10.0, 9.5), (10.0, 8.0), (10.0, 9.0)]),
            Verdict::Inconclusive
        );
    }

    #[test]
    fn doing_less_work_is_noticed() {
        let metrics = |tps, chunks_per_second| Metrics {
            mean_tick_ms: 1.0,
            median_tick_ms: 1.0,
            p95_tick_ms: 1.0,
            cpu_cores: 1.0,
            memory_mib: 1.0,
            tps,
            chunks_per_second,
        };
        assert!(work_problems(&[(metrics(20.0, 90.0), metrics(19.9, 91.0))]).is_empty());
        let problems = work_problems(&[(metrics(20.0, 90.0), metrics(20.0, 60.0))]);
        assert_eq!(problems, ["chunks per second: 90.0 against 60.0"]);
    }
}
