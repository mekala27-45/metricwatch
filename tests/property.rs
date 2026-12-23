use metricwatch::config::Config;
use metricwatch::detect::analyze;
use metricwatch::model::{Point, Series};
use metricwatch::sample;

/// Deterministic pseudo random generator for property cases.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (self.next() % 10_000) as f64 / 10_000.0 * (hi - lo)
    }
}

fn noisy_series(seed: u64, days: usize, level: f64, noise: f64) -> Series {
    let mut rng = Rng(seed);
    Series {
        metric: "prop".to_string(),
        points: (0..days)
            .map(|d| Point {
                ts: sample::day_ts(d),
                value: level + rng.range(-noise, noise),
            })
            .collect(),
    }
}

#[test]
fn bounded_noise_never_pages() {
    // Noise bounded at 2 percent of level with a 12 percent relative
    // gate: no detector combination may fire, for any seed.
    for seed in 1..40u64 {
        let series = noisy_series(seed * 7919, 120, 1000.0, 20.0);
        let analysis = analyze(&series, &Config::default()).unwrap();
        assert!(
            analysis.incidents.is_empty(),
            "seed {seed} produced {:?}",
            analysis.incidents
        );
    }
}

#[test]
fn scaling_values_scales_expected_not_verdicts() {
    // Multiplying every value by a constant multiplies expected and
    // peak but keeps kinds, starts, and ranking.
    let base = analyze(&sample::planted_series(), &Config::default()).unwrap();
    let mut scaled = sample::planted_series();
    for p in &mut scaled.points {
        p.value *= 7.0;
    }
    let scaled = analyze(&scaled, &Config::default()).unwrap();
    assert_eq!(base.incidents.len(), scaled.incidents.len());
    for (a, b) in base.incidents.iter().zip(scaled.incidents.iter()) {
        assert_eq!(a.kind, b.kind);
        assert_eq!(a.start_ts, b.start_ts);
        if a.kind != metricwatch::model::IncidentKind::Gap {
            assert!((b.expected - a.expected * 7.0).abs() < 1e-6);
        }
    }
}

#[test]
fn incidents_are_chronological_and_ranked_descending() {
    for seed in 1..20u64 {
        let mut series = noisy_series(seed * 104729, 140, 500.0, 15.0);
        // Plant a few large moves at seed dependent positions.
        for k in 0..3 {
            let idx = 60 + ((seed as usize * (k + 3)) % 60);
            series.points[idx].value += if k % 2 == 0 { 400.0 } else { -350.0 };
        }
        let analysis = analyze(&series, &Config::default()).unwrap();
        assert!(analysis
            .incidents
            .windows(2)
            .all(|w| w[0].start_ts <= w[1].start_ts));
        let ranked = analysis.ranked();
        assert!(ranked.windows(2).all(|w| w[0].score >= w[1].score));
        // Deduplication invariant: no two incidents start within the
        // cooldown of each other unless one is a gap.
        for w in analysis.incidents.windows(2) {
            if w[0].kind != metricwatch::model::IncidentKind::Gap
                && w[1].kind != metricwatch::model::IncidentKind::Gap
            {
                assert!(w[1].start_ts - w[0].end_ts > 86_400);
            }
        }
    }
}

#[test]
fn constant_series_is_silent_until_it_steps() {
    let mut series = Series {
        metric: "flat".to_string(),
        points: (0..90)
            .map(|d| Point {
                ts: sample::day_ts(d),
                value: 250.0,
            })
            .collect(),
    };
    let analysis = analyze(&series, &Config::default()).unwrap();
    assert!(analysis.incidents.is_empty());
    for p in series.points.iter_mut().skip(70) {
        p.value = 400.0;
    }
    let analysis = analyze(&series, &Config::default()).unwrap();
    assert_eq!(analysis.incidents.len(), 1);
    assert_eq!(analysis.incidents[0].start_ts, sample::day_ts(70));
}

#[test]
fn repeat_runs_are_identical() {
    let a = analyze(&sample::planted_series(), &Config::default()).unwrap();
    let b = analyze(&sample::planted_series(), &Config::default()).unwrap();
    assert_eq!(a.incidents, b.incidents);
    assert_eq!(
        metricwatch::report::to_json(&a),
        metricwatch::report::to_json(&b)
    );
}
