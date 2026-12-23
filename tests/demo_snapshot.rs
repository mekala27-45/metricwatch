//! Keep the self-contained demo in sync with the detector. On a mismatch
//! print the replacement block for docs/index.html, without editing it.
use metricwatch::{analyze, sample, time::format_timestamp, Config};
use std::fmt::Write;

#[test]
fn browser_samples_match_the_default_detector() {
    let cfg = Config::default();
    let mut js = String::new();
    for (name, series) in [
        ("CLEAN", sample::clean_series()),
        ("PLANTED", sample::planted_series()),
    ] {
        let result = analyze(&series, &cfg).unwrap();
        let mut scores = result.scored.iter().peekable();
        writeln!(js, "const {name} = [").unwrap();
        for (i, point) in series.points.iter().enumerate() {
            let day = (point.ts - sample::day_ts(0)) / 86_400;
            write!(js, "  {{d:{day}, v:{:.2}", point.value).unwrap();
            if let Some(p) = scores.next_if(|p| p.index == i) {
                write!(
                    js, ", e:{:.6}, z:{:.6}, gate:{}",
                    p.expected, p.z, p.relative_change.abs() >= cfg.min_relative_change
                ).unwrap();
            }
            writeln!(js, "}},").unwrap();
        }
        assert!(scores.next().is_none());
        writeln!(js, "];").unwrap();
        if name == "CLEAN" {
            assert!(result.incidents.is_empty());
            continue;
        }
        writeln!(js, "const INCIDENTS = [").unwrap();
        for incident in result.ranked() {
            writeln!(
                js,
                "  {{kind:\"{}\", severity:\"{}\", score:{:.1}, start:\"{}\", day:{}, count:{}, peak:{:.2}, expected:{:.6}}},",
                incident.kind.name().replace('_', " "),
                incident.severity.name(),
                incident.score,
                format_timestamp(incident.start_ts),
                (incident.start_ts - sample::day_ts(0)) / 86_400,
                incident.flagged_points,
                incident.peak_value,
                incident.expected,
            ).unwrap();
        }
        writeln!(js, "];").unwrap();
    }
    let html = include_str!("../docs/index.html").replace("\r\n", "\n");
    assert!(html.contains(&js), "Refresh the demo data with:\n{js}");
}
