use crate::config::Config;
use crate::model::{Detector, Gap, Incident, IncidentKind, Refusal, Series, Severity};
use crate::stats;

#[derive(Debug, Clone, PartialEq)]
pub struct ScoredPoint {
    pub index: usize,
    pub ts: i64,
    pub value: f64,
    pub expected: f64,
    pub scale: f64,
    pub z: f64,
    pub relative_change: f64,
    pub seasonal_baseline: bool,
    pub detectors: Vec<Detector>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub metric: String,
    pub total_points: usize,
    pub scored: Vec<ScoredPoint>,
    pub interval_seconds: i64,
    pub gaps: Vec<Gap>,
    /// Chronological.
    pub incidents: Vec<Incident>,
    /// Point threshold after the multiple testing adjustment.
    pub effective_z_threshold: f64,
}

impl Analysis {
    /// Incidents ranked for paging: score descending, earliest first
    /// on ties.
    pub fn ranked(&self) -> Vec<Incident> {
        let mut ranked = self.incidents.clone();
        ranked.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.start_ts.cmp(&b.start_ts))
        });
        ranked
    }
}

/// Analyze a series. Refuses when the config is invalid or the series
/// is too short to score any point, listing every problem found.
///
/// Method, per scored point:
/// 1. Baseline pool is the previous `baseline_window` points, narrowed
///    to the same seasonal bucket when at least `min_seasonal` such
///    points exist. Weekend peaks then compare against weekends.
/// 2. Expected level is the pool median projected forward by a robust
///    trend slope (last third median minus first third median), so a
///    steadily growing metric does not read as a permanent drift.
/// 3. Scale is the MAD of detrended pool residuals, with IQR and
///    level fraction fallbacks for flat baselines.
/// 4. The standardized residual feeds four detectors: point z, EWMA
///    drift, two sided CUSUM level shift, and a before/after median
///    change point scan.
/// 5. False alarm control is layered: the point threshold rises with
///    series length (a Bonferroni flavored sqrt(2 ln n) floor), every
///    flag needs a minimum relative move, and raw flags within the
///    cooldown merge into one incident instead of paging per point.
pub fn analyze(series: &Series, cfg: &Config) -> Result<Analysis, Refusal> {
    let mut problems = cfg.validate();
    if series.points.len() <= cfg.min_baseline {
        problems.push(format!(
            "series has {} points; more than min_baseline ({}) are needed to score any point",
            series.points.len(),
            cfg.min_baseline
        ));
    }
    if !problems.is_empty() {
        return Err(Refusal(problems));
    }

    let interval = infer_interval(series, cfg);
    let gaps = find_gaps(series, interval);

    let scored_count = series.points.len() - cfg.min_baseline;
    let effective_z = cfg
        .z_threshold
        .max((2.0 * (scored_count.max(2) as f64).ln()).sqrt());

    let mut scored: Vec<ScoredPoint> = Vec::with_capacity(scored_count);
    let mut ewma: Option<f64> = None;
    let (mut cusum_up, mut cusum_lo) = (0.0f64, 0.0f64);

    for i in cfg.min_baseline..series.points.len() {
        let point = &series.points[i];
        let window_start = i.saturating_sub(cfg.baseline_window);
        let window = &series.points[window_start..i];
        let (pool, seasonal) = seasonal_pool(window, point.ts, cfg);
        // When seasonality is configured but this bucket does not yet
        // have enough history, the point is not scored at all. Falling
        // back to the full window would compare a Saturday peak with
        // the weekly median and feed pattern residuals into EWMA and
        // CUSUM, which then page on the calendar.
        if cfg.seasonality != crate::model::Seasonality::None && !seasonal {
            continue;
        }
        let (expected, scale) = baseline(&pool, point.ts);
        let z = (point.value - expected) / scale;
        let relative = (point.value - expected) / expected.abs().max(scale);

        let mut detectors = Vec::new();
        let gated = cfg.direction.allows(z) && relative.abs() >= cfg.min_relative_change;
        if gated && z.abs() >= effective_z {
            detectors.push(Detector::Point);
        }
        // EWMA and CUSUM run on every scored residual, flagged or
        // not, so slow drift accumulates evidence across quiet points.
        let ewma_state = match ewma {
            None => z,
            Some(prev) => stats::ewma_step(prev, z, cfg.ewma_alpha),
        };
        ewma = Some(ewma_state);
        if gated && ewma_state.abs() >= cfg.ewma_threshold && ewma_state.signum() == z.signum() {
            detectors.push(Detector::Ewma);
        }
        let (up, lo) = stats::cusum_step(cusum_up, cusum_lo, z, cfg.cusum_k);
        cusum_up = up;
        cusum_lo = lo;
        // A suppressed move can leave the opposite side over threshold.
        // Only credit evidence in the direction of this residual.
        if gated && z > 0.0 && cusum_up >= cfg.cusum_h {
            detectors.push(Detector::Cusum);
            cusum_up = 0.0;
        } else if gated && z < 0.0 && cusum_lo >= cfg.cusum_h {
            detectors.push(Detector::Cusum);
            cusum_lo = 0.0;
        }

        scored.push(ScoredPoint {
            index: i,
            ts: point.ts,
            value: point.value,
            expected,
            scale,
            z,
            relative_change: relative,
            seasonal_baseline: seasonal,
            detectors,
        });
    }

    if scored.is_empty() {
        return Err(Refusal(vec![format!(
            "no points scored: {} needs {} prior observations in the same bucket within \
             baseline_window ({} points). Provide more history or adjust seasonality and window",
            cfg.seasonality.name(), cfg.min_seasonal, cfg.baseline_window
        )]));
    }

    flag_change_points(series, cfg, &mut scored);

    let mut incidents = merge_incidents(&scored, cfg);
    for gap in &gaps {
        if gap.missing >= cfg.gap_alert_missing {
            incidents.push(gap_incident(gap, interval));
        }
    }
    incidents.sort_by_key(|i| i.start_ts);

    Ok(Analysis {
        metric: series.metric.clone(),
        total_points: series.points.len(),
        scored,
        interval_seconds: interval,
        gaps,
        incidents,
        effective_z_threshold: effective_z,
    })
}

fn seasonal_pool<'a>(
    window: &'a [crate::model::Point],
    ts: i64,
    cfg: &Config,
) -> (Vec<&'a crate::model::Point>, bool) {
    if let Some(key) = cfg.seasonality.key(ts) {
        let subset: Vec<&crate::model::Point> = window
            .iter()
            .filter(|p| cfg.seasonality.key(p.ts) == Some(key))
            .collect();
        if subset.len() >= cfg.min_seasonal {
            return (subset, true);
        }
    }
    (window.iter().collect(), false)
}

/// Expected level and robust scale at `ts` from a baseline pool.
fn baseline(pool: &[&crate::model::Point], ts: i64) -> (f64, f64) {
    let values: Vec<f64> = pool.iter().map(|p| p.value).collect();
    let center = stats::median(&values);
    let times: Vec<f64> = pool.iter().map(|p| p.ts as f64).collect();
    let t_center = stats::median(&times);
    let slope = robust_slope(pool);
    let expected = center + slope * (ts as f64 - t_center);
    let residuals: Vec<f64> = pool
        .iter()
        .map(|p| p.value - (center + slope * (p.ts as f64 - t_center)))
        .collect();
    let scale = stats::robust_scale(&residuals, 0.0).max(1e-9);
    // A near-zero residual scale on a large level would turn rounding
    // noise into huge z scores; floor the scale at 1 percent of the
    // expected level.
    let scale = scale.max(expected.abs() * 0.01);
    (expected, scale)
}

/// Slope per second from first third versus last third medians. Using
/// thirds keeps one spike from tilting the trend the way a least
/// squares fit would.
fn robust_slope(pool: &[&crate::model::Point]) -> f64 {
    let n = pool.len();
    if n < 6 {
        return 0.0;
    }
    let third = n / 3;
    let first = &pool[..third];
    let last = &pool[n - third..];
    let first_v = stats::median(&first.iter().map(|p| p.value).collect::<Vec<_>>());
    let last_v = stats::median(&last.iter().map(|p| p.value).collect::<Vec<_>>());
    let first_t = stats::median(&first.iter().map(|p| p.ts as f64).collect::<Vec<_>>());
    let last_t = stats::median(&last.iter().map(|p| p.ts as f64).collect::<Vec<_>>());
    if last_t <= first_t {
        0.0
    } else {
        (last_v - first_v) / (last_t - first_t)
    }
}

/// Change point scan over residuals. A split at scored position s
/// fires when the median residual of the next 7 points shifts from
/// the previous 14 by at least the threshold in sigma units, the
/// split point itself is already deviant in the shift direction
/// (which pins the start to the first shifted point, not a few points
/// early), and at least 5 of the 7 following residuals agree in sign.
fn flag_change_points(series: &Series, cfg: &Config, scored: &mut [ScoredPoint]) {
    let residuals: Vec<f64> = scored.iter().map(|s| s.value - s.expected).collect();
    for s in 0..scored.len() {
        if s < 7 || s + 7 > scored.len() {
            continue;
        }
        let before = &residuals[s.saturating_sub(14)..s];
        let after = &residuals[s..s + 7];
        let shift = stats::median(after) - stats::median(before);
        let shift_z = shift / scored[s].scale;
        let agreeing = after
            .iter()
            .filter(|r| r.signum() == shift.signum() && r.abs() > scored[s].scale)
            .count();
        let point = &scored[s];
        let gated = cfg.direction.allows(shift)
            && point.relative_change.abs() >= cfg.min_relative_change
            && point.z.signum() == shift.signum()
            && point.z.abs() >= 2.0;
        if gated && shift_z.abs() >= cfg.change_threshold && agreeing >= 5 {
            let _ = series;
            if !scored[s].detectors.contains(&Detector::ChangePoint) {
                scored[s].detectors.push(Detector::ChangePoint);
            }
        }
    }
}

fn merge_incidents(scored: &[ScoredPoint], cfg: &Config) -> Vec<Incident> {
    let mut incidents = Vec::new();
    let mut current: Vec<&ScoredPoint> = Vec::new();
    for point in scored {
        if point.detectors.is_empty() {
            continue;
        }
        match current.last() {
            Some(last) if point.index - last.index <= cfg.cooldown_points + 1 => {
                current.push(point);
            }
            _ => {
                if !current.is_empty() {
                    incidents.push(build_incident(&current));
                }
                current = vec![point];
            }
        }
    }
    if !current.is_empty() {
        incidents.push(build_incident(&current));
    }
    incidents
}

fn build_incident(points: &[&ScoredPoint]) -> Incident {
    let peak = points
        .iter()
        .max_by(|a, b| a.z.abs().partial_cmp(&b.z.abs()).unwrap_or(std::cmp::Ordering::Equal))
        .expect("incident has points");
    let mut detectors: Vec<Detector> = Vec::new();
    for p in points {
        for d in &p.detectors {
            if !detectors.contains(d) {
                detectors.push(*d);
            }
        }
    }
    detectors.sort();
    let kind = if detectors.contains(&Detector::ChangePoint)
        || (detectors.contains(&Detector::Cusum) && points.len() >= 3)
    {
        IncidentKind::LevelShift
    } else if detectors.contains(&Detector::Ewma) && !detectors.contains(&Detector::Point) {
        IncidentKind::Drift
    } else if peak.z >= 0.0 {
        IncidentKind::Spike
    } else {
        IncidentKind::Drop
    };
    let score = incident_score(peak.z.abs(), detectors.len(), points.len(), peak.relative_change.abs());
    Incident {
        kind,
        severity: severity(score),
        score,
        start_ts: points.first().expect("points").ts,
        end_ts: points.last().expect("points").ts,
        flagged_points: points.len(),
        detectors,
        peak_ts: peak.ts,
        peak_value: peak.value,
        expected: peak.expected,
        peak_z: peak.z,
        relative_change: peak.relative_change,
    }
}

/// Ranking score: peak strength capped so one wild point cannot bury
/// a sustained shift, plus corroboration from multiple detectors,
/// duration, and business size of the move.
fn incident_score(peak_z_abs: f64, detector_count: usize, flagged: usize, relative_abs: f64) -> f64 {
    peak_z_abs.min(30.0)
        + 2.0 * detector_count.saturating_sub(1) as f64
        + (flagged.min(10) as f64) * 0.5
        + relative_abs.min(2.0) * 5.0
}

fn severity(score: f64) -> Severity {
    if score >= 18.0 {
        Severity::Critical
    } else if score >= 11.0 {
        Severity::High
    } else {
        Severity::Medium
    }
}

fn gap_incident(gap: &Gap, _interval: i64) -> Incident {
    let score = 8.0 + (gap.missing.min(10) as f64) * 2.0;
    Incident {
        kind: IncidentKind::Gap,
        severity: severity(score),
        score,
        start_ts: gap.start_ts,
        end_ts: gap.end_ts,
        flagged_points: gap.missing,
        detectors: vec![Detector::Gap],
        peak_ts: gap.start_ts,
        peak_value: 0.0,
        expected: 0.0,
        peak_z: gap.missing as f64,
        relative_change: 0.0,
    }
}

pub fn infer_interval(series: &Series, cfg: &Config) -> i64 {
    if cfg.expected_interval_seconds > 0 {
        return cfg.expected_interval_seconds;
    }
    let mut diffs: Vec<i128> = series
        .points
        .windows(2)
        .map(|w| i128::from(w[1].ts) - i128::from(w[0].ts))
        .filter(|d| *d > 0)
        .collect();
    if diffs.is_empty() {
        return 0;
    }
    diffs.sort_unstable();
    let median = (diffs[(diffs.len() - 1) / 2] + diffs[diffs.len() / 2]) / 2;
    i64::try_from(median).unwrap_or(i64::MAX)
}

pub fn find_gaps(series: &Series, interval: i64) -> Vec<Gap> {
    if interval <= 0 {
        return Vec::new();
    }
    let mut gaps = Vec::new();
    let step = i128::from(interval);
    for w in series.points.windows(2) {
        let prev = i128::from(w[0].ts);
        let diff = i128::from(w[1].ts) - prev;
        if 2 * diff <= 3 * step {
            continue;
        }
        // Round to the nearest cadence. Anchor both ends to the same
        // observation so jitter cannot invert a single missing slot.
        let missing = (diff + step / 2) / step - 1;
        gaps.push(Gap {
            start_ts: w[0].ts + interval,
            end_ts: (prev + missing * step) as i64,
            missing: usize::try_from(missing).unwrap_or(usize::MAX),
        });
    }
    gaps
}
