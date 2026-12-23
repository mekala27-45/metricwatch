use metricwatch::detect::{find_gaps, infer_interval};
use metricwatch::model::{Detector, Direction, Seasonality};
use metricwatch::{analyze, sample, Config, Point, Series};

fn daily(values: &[f64]) -> Series {
    Series {
        metric: "daily".to_string(),
        points: values
            .iter()
            .enumerate()
            .map(|(day, &value)| Point {
                ts: sample::day_ts(day),
                value,
            })
            .collect(),
    }
}

#[test]
fn weekly_buckets_need_four_prior_observations() {
    let cfg = Config::default();
    let mut values = [100.0; 29];
    values[27] = 500.0;
    let err = analyze(&daily(&values[..28]), &cfg).unwrap_err();
    assert!(err.to_string().contains("no points scored"));

    values[28] = 500.0;
    let result = analyze(&daily(&values), &cfg).unwrap();
    assert_eq!(result.scored.len(), 1);
    assert_eq!(result.scored[0].index, 28);
    assert!(result.scored[0].detectors.contains(&Detector::Point));
}

#[test]
fn a_window_shorter_than_the_season_cannot_report_a_clean_series() {
    let cfg = Config {
        seasonality: Seasonality::HourOfWeek,
        ..Config::default()
    };
    assert!(analyze(&sample::hourly_clean_series(), &cfg).is_err());
}

#[test]
fn suppressed_cusum_does_not_fire_on_a_small_reversal() {
    for (direction, sign) in [(Direction::Up, 1.0), (Direction::Down, -1.0)] {
        let cfg = Config {
            direction,
            min_relative_change: 0.01,
            ..Config::default()
        };
        let mut values = [100.0; 31];
        values[28] -= sign * 100.0;
        values[29] += sign * 2.0;
        values[30] += sign * 8.0;
        let result = analyze(&daily(&values), &cfg).unwrap();
        assert!(result.scored[0].detectors.is_empty());
        assert!(result.scored[1].detectors.is_empty());
        assert!(result.scored[2].detectors.contains(&Detector::Cusum));
    }
}

fn pair(start: i64, end: i64) -> Series {
    Series {
        metric: "jitter".to_string(),
        points: vec![
            Point { ts: start, value: 1.0 },
            Point { ts: end, value: 1.0 },
        ],
    }
}

#[test]
fn gaps_follow_the_cadence_even_when_the_next_sample_is_early() {
    assert!(find_gaps(&pair(0, 150), 100).is_empty());
    for (end, count) in [(151, 1), (160, 1), (249, 1), (250, 2), (300, 2)] {
        let gaps = find_gaps(&pair(0, end), 100);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].missing, count);
        assert_eq!(gaps[0].start_ts, 100);
        assert_eq!(gaps[0].end_ts, count as i64 * 100);
    }
}

#[test]
fn cadence_math_preserves_large_differences_and_wide_timestamp_spans() {
    let step = (1_i64 << 53) + 1;
    assert_eq!(infer_interval(&pair(0, step), &Config::default()), step);
    let span = pair(i64::MIN, i64::MAX);
    assert_eq!(infer_interval(&span, &Config::default()), i64::MAX);
    let gaps = find_gaps(&span, i64::MAX);
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].missing, 1);
    assert_eq!((gaps[0].start_ts, gaps[0].end_ts), (-1, -1));
}
