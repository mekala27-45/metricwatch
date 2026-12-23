use crate::json::{self, Value};
use crate::model::{Direction, Refusal, Seasonality};

/// Detector configuration. Every field has a default tuned for daily
/// or hourly dashboard metrics; a config file overrides by name and
/// is validated as a whole, so an invalid file is refused with every
/// problem listed instead of being partially applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub seasonality: Seasonality,
    /// Points of history considered for each baseline.
    pub baseline_window: usize,
    /// Minimum history before a point can be scored.
    pub min_baseline: usize,
    /// Minimum same-season points before the seasonal subset is
    /// trusted over the full window.
    pub min_seasonal: usize,
    /// Point detector threshold on the robust z score.
    pub z_threshold: f64,
    pub ewma_alpha: f64,
    /// EWMA threshold on the smoothed standardized residual.
    pub ewma_threshold: f64,
    /// CUSUM drift allowance and decision interval, in sigma units.
    pub cusum_k: f64,
    pub cusum_h: f64,
    /// Change point threshold on the before/after median shift,
    /// in baseline sigma units.
    pub change_threshold: f64,
    /// A flag also needs this relative move from expected, so a
    /// statistically odd but business-irrelevant wiggle stays quiet.
    pub min_relative_change: f64,
    /// Flags this many points apart or closer merge into one incident.
    pub cooldown_points: usize,
    pub direction: Direction,
    /// Expected spacing in seconds. Zero means infer the median gap.
    pub expected_interval_seconds: i64,
    /// A gap of at least this many missing intervals becomes an
    /// incident; smaller gaps are listed but do not page.
    pub gap_alert_missing: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            seasonality: Seasonality::DayOfWeek,
            baseline_window: 56,
            min_baseline: 21,
            min_seasonal: 4,
            z_threshold: 4.0,
            ewma_alpha: 0.3,
            ewma_threshold: 3.0,
            cusum_k: 0.5,
            cusum_h: 5.0,
            change_threshold: 4.0,
            min_relative_change: 0.12,
            cooldown_points: 3,
            direction: Direction::Both,
            expected_interval_seconds: 0,
            gap_alert_missing: 2,
        }
    }
}

const KEYS: &[&str] = &[
    "seasonality",
    "baseline_window",
    "min_baseline",
    "min_seasonal",
    "z_threshold",
    "ewma_alpha",
    "ewma_threshold",
    "cusum_k",
    "cusum_h",
    "change_threshold",
    "min_relative_change",
    "cooldown_points",
    "direction",
    "expected_interval_seconds",
    "gap_alert_missing",
];

impl Config {
    pub fn from_json(text: &str) -> Result<Config, Refusal> {
        let value = json::parse(text).map_err(|e| Refusal(vec![format!("config is not valid JSON: {e}")]))?;
        let pairs = match &value {
            Value::Obj(pairs) => pairs,
            _ => return Err(Refusal(vec!["config must be a JSON object".to_string()])),
        };
        let mut cfg = Config::default();
        let mut problems: Vec<String> = Vec::new();
        for (key, val) in pairs {
            if !KEYS.contains(&key.as_str()) {
                problems.push(format!("unknown key '{key}'"));
                continue;
            }
            match key.as_str() {
                "seasonality" => match val.as_str().and_then(Seasonality::parse) {
                    Some(s) => cfg.seasonality = s,
                    None => problems.push(
                        "seasonality must be one of none, hour_of_day, day_of_week, hour_of_week"
                            .to_string(),
                    ),
                },
                "direction" => match val.as_str().and_then(Direction::parse) {
                    Some(d) => cfg.direction = d,
                    None => problems.push("direction must be one of both, up, down".to_string()),
                },
                "baseline_window" => set_usize(&mut cfg.baseline_window, val, key, &mut problems),
                "min_baseline" => set_usize(&mut cfg.min_baseline, val, key, &mut problems),
                "min_seasonal" => set_usize(&mut cfg.min_seasonal, val, key, &mut problems),
                "cooldown_points" => set_usize(&mut cfg.cooldown_points, val, key, &mut problems),
                "gap_alert_missing" => set_usize(&mut cfg.gap_alert_missing, val, key, &mut problems),
                "expected_interval_seconds" => match val.as_f64() {
                    Some(n) if n >= 0.0 && n.fract() == 0.0 => {
                        cfg.expected_interval_seconds = n as i64
                    }
                    _ => problems
                        .push("expected_interval_seconds must be a non-negative integer".to_string()),
                },
                "z_threshold" => set_f64(&mut cfg.z_threshold, val, key, &mut problems),
                "ewma_alpha" => set_f64(&mut cfg.ewma_alpha, val, key, &mut problems),
                "ewma_threshold" => set_f64(&mut cfg.ewma_threshold, val, key, &mut problems),
                "cusum_k" => set_f64(&mut cfg.cusum_k, val, key, &mut problems),
                "cusum_h" => set_f64(&mut cfg.cusum_h, val, key, &mut problems),
                "change_threshold" => set_f64(&mut cfg.change_threshold, val, key, &mut problems),
                "min_relative_change" => {
                    set_f64(&mut cfg.min_relative_change, val, key, &mut problems)
                }
                _ => unreachable!(),
            }
        }
        problems.extend(cfg.validate());
        if problems.is_empty() {
            Ok(cfg)
        } else {
            Err(Refusal(problems))
        }
    }

    pub fn validate(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.min_baseline < 7 {
            p.push("min_baseline must be at least 7".to_string());
        }
        if self.baseline_window < self.min_baseline {
            p.push("baseline_window must be at least min_baseline".to_string());
        }
        if self.min_seasonal < 3 {
            p.push("min_seasonal must be at least 3".to_string());
        }
        if !(self.z_threshold > 0.0) {
            p.push("z_threshold must be positive".to_string());
        }
        if !(self.ewma_alpha > 0.0 && self.ewma_alpha <= 1.0) {
            p.push("ewma_alpha must be in (0, 1]".to_string());
        }
        if !(self.ewma_threshold > 0.0) {
            p.push("ewma_threshold must be positive".to_string());
        }
        if !(self.cusum_k >= 0.0) {
            p.push("cusum_k must be non-negative".to_string());
        }
        if !(self.cusum_h > 0.0) {
            p.push("cusum_h must be positive".to_string());
        }
        if !(self.change_threshold > 0.0) {
            p.push("change_threshold must be positive".to_string());
        }
        if !(self.min_relative_change >= 0.0 && self.min_relative_change < 10.0) {
            p.push("min_relative_change must be in [0, 10)".to_string());
        }
        if self.gap_alert_missing == 0 {
            p.push("gap_alert_missing must be at least 1".to_string());
        }
        if self.expected_interval_seconds < 0 {
            p.push("expected_interval_seconds must be non-negative".to_string());
        }
        p
    }
}

fn set_usize(slot: &mut usize, val: &Value, key: &str, problems: &mut Vec<String>) {
    match val.as_f64() {
        Some(n) if n >= 0.0 && n.fract() == 0.0 && n <= 1_000_000.0 => *slot = n as usize,
        _ => problems.push(format!("{key} must be a non-negative integer")),
    }
}

fn set_f64(slot: &mut f64, val: &Value, key: &str, problems: &mut Vec<String>) {
    match val.as_f64() {
        Some(n) if n.is_finite() => *slot = n,
        _ => problems.push(format!("{key} must be a number")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert!(Config::default().validate().is_empty());
    }

    #[test]
    fn invalid_config_lists_every_problem() {
        let err = Config::from_json(
            r#"{"seasonality":"weekly","z_threshold":-1,"ewma_alpha":2,"bogus":1,"min_baseline":3}"#,
        )
        .unwrap_err();
        assert!(err.0.len() >= 5, "{err}");
    }

    #[test]
    fn overrides_apply() {
        let cfg = Config::from_json(r#"{"seasonality":"hour_of_week","z_threshold":5}"#).unwrap();
        assert_eq!(cfg.seasonality, Seasonality::HourOfWeek);
        assert_eq!(cfg.z_threshold, 5.0);
    }
}
