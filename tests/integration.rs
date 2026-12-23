use metricwatch::config::Config;
use metricwatch::detect::analyze;
use metricwatch::model::{Direction, IncidentKind, Seasonality};
use metricwatch::{ingest, report, sample};

#[test]
fn planted_series_exact_incidents() {
    let analysis = analyze(&sample::planted_series(), &Config::default()).unwrap();
    let kinds: Vec<IncidentKind> = analysis.incidents.iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds,
        vec![
            IncidentKind::Gap,
            IncidentKind::Spike,
            IncidentKind::Drop,
            IncidentKind::LevelShift
        ]
    );
    assert_eq!(analysis.incidents[1].start_ts, sample::day_ts(sample::SPIKE_DAY));
    assert_eq!(analysis.incidents[3].start_ts, sample::day_ts(sample::SHIFT_DAY));
}

#[test]
fn clean_series_silent_and_reports_render() {
    let analysis = analyze(&sample::clean_series(), &Config::default()).unwrap();
    assert!(analysis.incidents.is_empty());
    assert!(report::to_markdown(&analysis).contains("No incidents"));
    assert!(report::to_json(&analysis).contains("\"incidents_ranked\": []"));
    assert!(report::to_html(&analysis).contains("No incidents"));
}

#[test]
fn planted_reports_carry_evidence() {
    let analysis = analyze(&sample::planted_series(), &Config::default()).unwrap();
    let md = report::to_markdown(&analysis);
    assert!(md.contains("level_shift"));
    assert!(md.contains("2026-11-18"));
    let json = report::to_json(&analysis);
    assert!(json.contains("\"kind\":\"gap\""));
    // JSON report parses back with the built in reader.
    assert!(metricwatch::json::parse(&json).is_ok());
    let html = report::to_html(&analysis);
    assert!(!html.contains("<script"));
}

#[test]
fn direction_filter_suppresses_drops() {
    let mut cfg = Config::default();
    cfg.direction = Direction::Up;
    let analysis = analyze(&sample::planted_series(), &cfg).unwrap();
    assert!(analysis
        .incidents
        .iter()
        .all(|i| i.kind != IncidentKind::Drop));
    assert!(analysis
        .incidents
        .iter()
        .any(|i| i.kind == IncidentKind::Spike));
}

#[test]
fn csv_json_and_jsonl_agree() {
    let series = sample::planted_series();
    let mut csv = String::from("timestamp,value\n");
    let mut json_items = Vec::new();
    for p in &series.points {
        let ts = metricwatch::time::format_timestamp(p.ts);
        csv.push_str(&format!("{ts},{}\n", p.value));
        json_items.push(format!("{{\"timestamp\":\"{ts}\",\"value\":{}}}", p.value));
    }
    let from_csv = ingest::load(&csv, "daily_signups").unwrap();
    let from_json = ingest::load(&format!("[{}]", json_items.join(",")), "daily_signups").unwrap();
    let from_lines = ingest::load(&json_items.join("\n"), "daily_signups").unwrap();
    assert_eq!(from_csv.points, from_json.points);
    assert_eq!(from_csv.points, from_lines.points);
    let a = analyze(&from_csv, &Config::default()).unwrap();
    assert_eq!(a.incidents.len(), 4);
}

#[test]
fn example_files_analyze() {
    let csv = include_str!("../examples/daily_signups.csv");
    let cfg_text = include_str!("../examples/config.json");
    let cfg = Config::from_json(cfg_text).unwrap();
    let series = ingest::load(csv, "daily_signups").unwrap();
    let analysis = analyze(&series, &cfg).unwrap();
    assert_eq!(analysis.incidents.len(), 4);
}

#[test]
fn hourly_seasonality_config() {
    let mut cfg = Config::default();
    cfg.seasonality = Seasonality::HourOfWeek;
    cfg.baseline_window = 24 * 7 * 4;
    cfg.min_baseline = 24 * 7 * 2;
    let analysis = analyze(&sample::hourly_clean_series(), &cfg).unwrap();
    assert!(analysis.incidents.is_empty());
    assert_eq!(analysis.interval_seconds, 3600);
}

#[test]
fn short_series_refused_by_analyze() {
    let mut series = sample::clean_series();
    series.points.truncate(10);
    assert!(analyze(&series, &Config::default()).is_err());
}
