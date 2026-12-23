//! Robust statistics. Median and MAD are the baseline workhorses:
//! a planted spike inside the baseline window moves them barely,
//! where a mean and standard deviation would chase the anomaly and
//! then call the recovery anomalous instead.

pub fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    quantile_sorted(&sorted, 0.5)
}

pub fn quantile_sorted(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
    }
}

/// Median absolute deviation, scaled to a standard deviation estimate
/// for normal data.
pub fn mad_sigma(values: &[f64], center: f64) -> f64 {
    let devs: Vec<f64> = values.iter().map(|v| (v - center).abs()).collect();
    median(&devs) * 1.4826
}

/// Robust scale with fallbacks. A flat baseline (MAD zero) falls back
/// to the interquartile range, then to a small fraction of the level,
/// so a step away from a constant series still scores while exact
/// repeats score zero.
pub fn robust_scale(values: &[f64], center: f64) -> f64 {
    let mad = mad_sigma(values, center);
    if mad > 0.0 {
        return mad;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let iqr = (quantile_sorted(&sorted, 0.75) - quantile_sorted(&sorted, 0.25)) / 1.349;
    if iqr > 0.0 {
        return iqr;
    }
    (center.abs() * 0.01).max(1e-9)
}

pub fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// Exponentially weighted moving average step. `state` starts at the
/// first residual; alpha in (0, 1].
pub fn ewma_step(state: f64, x: f64, alpha: f64) -> f64 {
    alpha * x + (1.0 - alpha) * state
}

/// Two sided CUSUM step on a standardized residual. `k` is the drift
/// allowance in sigma units; returns (upper, lower) accumulators,
/// both kept non-negative.
pub fn cusum_step(upper: f64, lower: f64, z: f64, k: f64) -> (f64, f64) {
    (
        (upper + z - k).max(0.0),
        (lower - z - k).max(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_and_mad_ignore_spike() {
        let clean = [10.0, 11.0, 9.0, 10.5, 9.5, 10.0, 11.0];
        let spiked = [10.0, 11.0, 9.0, 10.5, 9.5, 10.0, 500.0];
        assert!((median(&clean) - median(&spiked)).abs() < 1.0);
        assert!(robust_scale(&spiked, median(&spiked)) < 5.0);
        assert_eq!(median(&[1.0, 2.0, 3.0, 4.0]), 2.5);
    }

    #[test]
    fn flat_series_scale_fallback() {
        let flat = [100.0; 8];
        assert!((robust_scale(&flat, 100.0) - 1.0).abs() < 1e-9);
        let zero = [0.0; 4];
        assert!(robust_scale(&zero, 0.0) > 0.0);
    }

    #[test]
    fn ewma_and_cusum_steps() {
        assert!((ewma_step(0.0, 10.0, 0.3) - 3.0).abs() < 1e-9);
        let (mut up, mut lo) = (0.0, 0.0);
        for _ in 0..6 {
            let next = cusum_step(up, lo, 1.5, 0.5);
            up = next.0;
            lo = next.1;
        }
        assert!((up - 6.0).abs() < 1e-9);
        assert_eq!(lo, 0.0);
    }
}
