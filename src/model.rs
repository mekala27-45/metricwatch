use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Seconds since the Unix epoch, UTC.
    pub ts: i64,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub metric: String,
    /// Sorted by timestamp, strictly increasing. Ingest enforces this.
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Seasonality {
    None,
    HourOfDay,
    DayOfWeek,
    HourOfWeek,
}

impl Seasonality {
    pub fn parse(s: &str) -> Option<Seasonality> {
        match s {
            "none" => Some(Seasonality::None),
            "hour_of_day" => Some(Seasonality::HourOfDay),
            "day_of_week" => Some(Seasonality::DayOfWeek),
            "hour_of_week" => Some(Seasonality::HourOfWeek),
            _ => None,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Seasonality::None => "none",
            Seasonality::HourOfDay => "hour_of_day",
            Seasonality::DayOfWeek => "day_of_week",
            Seasonality::HourOfWeek => "hour_of_week",
        }
    }
    /// Bucket key for a timestamp, or None when seasonality is off.
    pub fn key(&self, ts: i64) -> Option<i64> {
        let days = ts.div_euclid(86_400);
        let secs = ts.rem_euclid(86_400);
        let hour = secs / 3_600;
        // 1970-01-01 was a Thursday; shift so Monday is 0.
        let dow = (days + 3).rem_euclid(7);
        match self {
            Seasonality::None => None,
            Seasonality::HourOfDay => Some(hour),
            Seasonality::DayOfWeek => Some(dow),
            Seasonality::HourOfWeek => Some(dow * 24 + hour),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Both,
    Up,
    Down,
}

impl Direction {
    pub fn parse(s: &str) -> Option<Direction> {
        match s {
            "both" => Some(Direction::Both),
            "up" => Some(Direction::Up),
            "down" => Some(Direction::Down),
            _ => None,
        }
    }
    pub fn allows(&self, sign: f64) -> bool {
        match self {
            Direction::Both => sign != 0.0,
            Direction::Up => sign > 0.0,
            Direction::Down => sign < 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Detector {
    Point,
    Ewma,
    Cusum,
    ChangePoint,
    Gap,
}

impl Detector {
    pub fn name(&self) -> &'static str {
        match self {
            Detector::Point => "point",
            Detector::Ewma => "ewma",
            Detector::Cusum => "cusum",
            Detector::ChangePoint => "change_point",
            Detector::Gap => "gap",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncidentKind {
    Spike,
    Drop,
    LevelShift,
    Drift,
    Gap,
}

impl IncidentKind {
    pub fn name(&self) -> &'static str {
        match self {
            IncidentKind::Spike => "spike",
            IncidentKind::Drop => "drop",
            IncidentKind::LevelShift => "level_shift",
            IncidentKind::Drift => "drift",
            IncidentKind::Gap => "gap",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn name(&self) -> &'static str {
        match self {
            Severity::Medium => "medium",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }
}

/// One deduplicated incident: consecutive or near-consecutive raw flags
/// merged under the cooldown rule, with the peak point kept as evidence.
#[derive(Debug, Clone, PartialEq)]
pub struct Incident {
    pub kind: IncidentKind,
    pub severity: Severity,
    /// Ranking score. Higher pages first. See detect::score.
    pub score: f64,
    pub start_ts: i64,
    pub end_ts: i64,
    /// Number of flagged points merged into this incident. For a gap,
    /// the number of missing intervals.
    pub flagged_points: usize,
    pub detectors: Vec<Detector>,
    /// Peak point evidence. For a gap these describe the interval after
    /// the gap and peak_z is the gap length in intervals.
    pub peak_ts: i64,
    pub peak_value: f64,
    pub expected: f64,
    pub peak_z: f64,
    pub relative_change: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    pub start_ts: i64,
    pub end_ts: i64,
    pub missing: usize,
}

#[derive(Debug, Clone)]
pub struct Refusal(pub Vec<String>);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "refused: {} problem(s)", self.0.len())?;
        for p in &self.0 {
            writeln!(f, "  - {p}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Refusal {}
