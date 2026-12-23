use crate::config::Config;
use crate::detect::analyze;
use crate::ingest;
use crate::model::{IncidentKind, Seasonality};
use crate::sample;

pub struct EvalReport {
    pub lines: Vec<String>,
    pub passed: bool,
}

/// Labeled evaluation. The planted series has exactly four incidents
/// at known days; the clean seasonal series must stay silent, which
/// is the false alarm gate that matters on real dashboards.
pub fn run_eval() -> EvalReport {
    let mut lines = Vec::new();
    let mut passed = true;
    let mut check = |name: &str, ok: bool, detail: String, lines: &mut Vec<String>| {
        lines.push(format!("{} {}: {}", if ok { "PASS" } else { "FAIL" }, name, detail));
        if !ok {
            passed = false;
        }
    };

    let cfg = Config::default();

    // Clean seasonal series: no incidents despite Saturday peaks.
    let clean = analyze(&sample::clean_series(), &cfg).expect("clean analyzes");
    check(
        "clean_seasonal_silent",
        clean.scored.len() == sample::SAMPLE_DAYS - 7 * cfg.min_seasonal && clean.incidents.is_empty(),
        format!(
            "{} incidents on {} scored points in clean weekly seasonal series",
            clean.incidents.len(),
            clean.scored.len()
        ),
        &mut lines,
    );

    // The seasonal baseline must also be far more accurate than a
    // flat one on the same data: mean absolute residual at most half.
    // A flat robust baseline stays silent only by inflating its
    // scale, which is sensitivity thrown away.
    let mut flat_cfg = cfg.clone();
    flat_cfg.seasonality = Seasonality::None;
    flat_cfg.baseline_window = 28;
    let flat = analyze(&sample::clean_series(), &flat_cfg).expect("flat analyzes");
    let mean_abs = |a: &crate::detect::Analysis| {
        a.scored.iter().map(|s| (s.value - s.expected).abs()).sum::<f64>()
            / a.scored.len().max(1) as f64
    };
    check(
        "seasonal_baseline_accuracy",
        mean_abs(&clean) * 2.0 < mean_abs(&flat),
        format!(
            "mean absolute residual seasonal {:.1} against flat {:.1}",
            mean_abs(&clean),
            mean_abs(&flat)
        ),
        &mut lines,
    );

    // Planted incidents: exact kinds at exact start days.
    let planted = analyze(&sample::planted_series(), &cfg).expect("planted analyzes");
    let expected = [
        (IncidentKind::Gap, sample::GAP_START_DAY),
        (IncidentKind::Spike, sample::SPIKE_DAY),
        (IncidentKind::Drop, sample::DROP_DAY),
        (IncidentKind::LevelShift, sample::SHIFT_DAY),
    ];
    let found: Vec<(IncidentKind, i64)> = planted
        .incidents
        .iter()
        .map(|i| (i.kind, i.start_ts))
        .collect();
    let exact = planted.incidents.len() == expected.len()
        && expected
            .iter()
            .all(|(kind, day)| found.contains(&(*kind, sample::day_ts(*day))));
    let precision = if planted.incidents.is_empty() {
        0.0
    } else {
        expected
            .iter()
            .filter(|(kind, day)| found.contains(&(*kind, sample::day_ts(*day))))
            .count() as f64
            / planted.incidents.len() as f64
    };
    let recall = expected
        .iter()
        .filter(|(kind, day)| found.contains(&(*kind, sample::day_ts(*day))))
        .count() as f64
        / expected.len() as f64;
    check(
        "planted_exact",
        exact,
        format!(
            "{} incidents, precision {:.3}, recall {:.3}",
            planted.incidents.len(),
            precision,
            recall
        ),
        &mut lines,
    );

    // Gap accounting: one gap, three missing days, no interpolation.
    let gap_ok = planted.gaps.len() == 1 && planted.gaps[0].missing == sample::GAP_DAYS;
    check(
        "gap_accounting",
        gap_ok,
        format!(
            "{} gaps, missing {:?}",
            planted.gaps.len(),
            planted.gaps.iter().map(|g| g.missing).collect::<Vec<_>>()
        ),
        &mut lines,
    );

    // Deduplication: the sustained shift is one incident, and the
    // spike and drop are single point incidents.
    let shift = planted
        .incidents
        .iter()
        .find(|i| i.kind == IncidentKind::LevelShift);
    let dedup_ok = planted.incidents.len() == 4
        && shift.map(|s| s.flagged_points >= 3).unwrap_or(false);
    check(
        "deduplication",
        dedup_ok,
        format!(
            "shift merged {} flagged points into one incident",
            shift.map(|s| s.flagged_points).unwrap_or(0)
        ),
        &mut lines,
    );

    // Ranking: the level shift or the spike pages first, the gap does
    // not outrank a value anomaly of this size.
    let ranked = planted.ranked();
    let ranking_ok = ranked
        .first()
        .map(|i| i.kind != IncidentKind::Gap)
        .unwrap_or(false)
        && ranked.windows(2).all(|w| w[0].score >= w[1].score);
    check(
        "alert_ranking",
        ranking_ok,
        format!(
            "top incident {} score {:.1}",
            ranked.first().map(|i| i.kind.name()).unwrap_or("none"),
            ranked.first().map(|i| i.score).unwrap_or(0.0)
        ),
        &mut lines,
    );

    // Hourly hour-of-week seasonality stays silent on clean data.
    let mut hourly_cfg = cfg.clone();
    hourly_cfg.seasonality = Seasonality::HourOfWeek;
    hourly_cfg.baseline_window = 24 * 7 * 4;
    hourly_cfg.min_baseline = 24 * 7 * 2;
    let hourly = analyze(&sample::hourly_clean_series(), &hourly_cfg).expect("hourly analyzes");
    check(
        "hourly_seasonal_silent",
        hourly.scored.len() == 24 * 7 * 2 && hourly.incidents.is_empty(),
        format!(
            "{} incidents on {} scored points in clean hourly series",
            hourly.incidents.len(),
            hourly.scored.len()
        ),
        &mut lines,
    );

    // Refusals: invalid config and conflicting duplicate input.
    let bad_cfg = Config::from_json(r#"{"z_threshold":-2,"seasonality":"weekly"}"#);
    check(
        "invalid_config_refused",
        bad_cfg.is_err(),
        "negative threshold and unknown seasonality refused together".to_string(),
        &mut lines,
    );
    let mut dup = String::from("timestamp,value\n");
    for day in 0..20 {
        dup.push_str(&format!("2026-09-{:02},{}\n", day + 1, 100 + day));
    }
    dup.push_str("2026-09-01,999\n");
    check(
        "conflicting_duplicate_refused",
        ingest::load(&dup, "x").is_err(),
        "conflicting duplicate timestamp refused".to_string(),
        &mut lines,
    );

    lines.push(format!(
        "eval gates {}",
        if passed { "pass" } else { "FAIL" }
    ));
    EvalReport { lines, passed }
}
