use crate::model::{Point, Series};
use crate::time::days_from_civil;

/// Deterministic sample series: daily signups with a weekly pattern
/// (Saturday peak, Sunday trough), steady growth, and bounded noise
/// from a fixed hash so every run and every machine sees the same
/// numbers. The planted variant adds a three day gap, a spike, a
/// drop, and a sustained level shift at known positions, which the
/// evaluation checks exactly.

pub const SAMPLE_DAYS: usize = 84;
pub const GAP_START_DAY: usize = 50;
pub const GAP_DAYS: usize = 3;
pub const SPIKE_DAY: usize = 60;
pub const DROP_DAY: usize = 66;
pub const SHIFT_DAY: usize = 72;

fn start_ts() -> i64 {
    // 2026-09-07 is a Monday.
    days_from_civil(2026, 9, 7) * 86_400
}

fn noise(day: usize) -> f64 {
    // SplitMix64 style hash mapped to [-12, 12].
    let mut x = (day as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x % 2401) as f64 / 100.0) - 12.0
}

fn base_value(day: usize) -> f64 {
    // Monday first weekly pattern.
    let dow_effect = [-180.0, -60.0, 0.0, 60.0, 120.0, 220.0, -120.0][day % 7];
    1000.0 + dow_effect + 1.5 * day as f64 + noise(day)
}

pub fn clean_series() -> Series {
    Series {
        metric: "daily_signups".to_string(),
        points: (0..SAMPLE_DAYS)
            .map(|day| Point {
                ts: start_ts() + day as i64 * 86_400,
                value: base_value(day),
            })
            .collect(),
    }
}

pub fn planted_series() -> Series {
    let mut points = Vec::new();
    for day in 0..SAMPLE_DAYS {
        if (GAP_START_DAY..GAP_START_DAY + GAP_DAYS).contains(&day) {
            continue;
        }
        let mut value = base_value(day);
        if day == SPIKE_DAY {
            value += 650.0;
        }
        if day == DROP_DAY {
            value -= 550.0;
        }
        if day >= SHIFT_DAY {
            value += 380.0;
        }
        points.push(Point {
            ts: start_ts() + day as i64 * 86_400,
            value,
        });
    }
    Series {
        metric: "daily_signups".to_string(),
        points,
    }
}

pub fn day_ts(day: usize) -> i64 {
    start_ts() + day as i64 * 86_400
}

/// Hourly series with an hour of week pattern, used to prove the
/// seasonal bucket works below daily grain: weekday business hours
/// peak, nights and weekends trough, no anomalies planted.
pub fn hourly_clean_series() -> Series {
    let mut points = Vec::new();
    for hour in 0..(24 * 7 * 6) {
        let dow = (hour / 24) % 7;
        let hod = hour % 24;
        let weekday = dow < 5;
        let day_curve = if (9..=17).contains(&hod) {
            300.0
        } else if (7..=20).contains(&hod) {
            120.0
        } else {
            -160.0
        };
        let weekend = if weekday { 0.0 } else { -220.0 };
        let value = 600.0 + day_curve + weekend + noise(hour) * 0.8;
        points.push(Point {
            ts: start_ts() + hour as i64 * 3_600,
            value,
        });
    }
    Series {
        metric: "hourly_requests".to_string(),
        points,
    }
}
