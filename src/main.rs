use metricwatch::config::Config;
use metricwatch::detect::analyze;
use metricwatch::model::Series;
use metricwatch::{eval, ingest, report, sample};
use std::process::ExitCode;

fn usage() -> String {
    [
        "metricwatch: dashboard anomaly detector",
        "",
        "Usage:",
        "  metricwatch demo",
        "  metricwatch eval",
        "  metricwatch analyze <file.csv|file.json|file.jsonl> [--config config.json] [--metric name] [--out dir]",
        "",
        "Exit codes: 0 no incidents, 1 incidents found or eval failure, 2 refused input.",
    ]
    .join("\n")
}

fn print_summary(series: &Series, cfg: &Config) -> i32 {
    match analyze(series, cfg) {
        Ok(analysis) => {
            println!(
                "{}: {} points, {} scored, interval {}s, threshold {:.2} sigma",
                analysis.metric,
                analysis.total_points,
                analysis.scored.len(),
                analysis.interval_seconds,
                analysis.effective_z_threshold
            );
            if analysis.incidents.is_empty() {
                println!("no incidents");
                0
            } else {
                for (i, incident) in analysis.ranked().iter().enumerate() {
                    println!(
                        "{}. {} {} score {:.1} start {} flagged {} peak {} expected {} z {:.2} change {:+.1}%",
                        i + 1,
                        incident.kind.name(),
                        incident.severity.name(),
                        incident.score,
                        metricwatch::time::format_timestamp(incident.start_ts),
                        incident.flagged_points,
                        metricwatch::json::fmt_num(incident.peak_value),
                        metricwatch::json::fmt_num(incident.expected),
                        incident.peak_z,
                        incident.relative_change * 100.0
                    );
                }
                1
            }
        }
        Err(refusal) => {
            eprint!("{refusal}");
            2
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(|s| s.as_str()) {
        Some("demo") => {
            let cfg = Config::default();
            println!("clean seasonal sample:");
            let clean_code = print_summary(&sample::clean_series(), &cfg);
            println!("\nplanted sample (gap, spike, drop, level shift):");
            let planted_code = print_summary(&sample::planted_series(), &cfg);
            // Demo succeeds when the clean series is silent and the
            // planted series pages.
            if clean_code == 0 && planted_code == 1 {
                0
            } else {
                1
            }
        }
        Some("eval") => {
            let report = eval::run_eval();
            for line in &report.lines {
                println!("{line}");
            }
            if report.passed {
                0
            } else {
                1
            }
        }
        Some("analyze") => run_analyze(&args[1..]),
        _ => {
            println!("{}", usage());
            2
        }
    };
    ExitCode::from(code as u8)
}

fn run_analyze(args: &[String]) -> i32 {
    let mut file: Option<String> = None;
    let mut config_path: Option<String> = None;
    let mut metric = "metric".to_string();
    let mut out_dir: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            flag @ ("--config" | "--metric" | "--out") => {
                i += 1;
                let Some(value) = args.get(i).filter(|s| {
                    !s.trim().is_empty() && !s.starts_with("--")
                }) else {
                    eprintln!("{flag} requires a value");
                    return 2;
                };
                match flag {
                    "--config" => config_path = Some(value.clone()),
                    "--metric" => metric = value.clone(),
                    "--out" => out_dir = Some(value.clone()),
                    _ => unreachable!(),
                }
            }
            other if !other.starts_with("--") && file.is_none() => {
                file = Some(other.to_string());
            }
            other => {
                eprintln!("unknown argument: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let file = match file {
        Some(f) => f,
        None => {
            eprintln!("{}", usage());
            return 2;
        }
    };
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("cannot read {file}: {e}");
            return 2;
        }
    };
    let cfg = match config_path {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => match Config::from_json(&text) {
                Ok(cfg) => cfg,
                Err(refusal) => {
                    eprint!("{refusal}");
                    return 2;
                }
            },
            Err(e) => {
                eprintln!("cannot read {path}: {e}");
                return 2;
            }
        },
        None => Config::default(),
    };
    let series = match ingest::load(&text, &metric) {
        Ok(s) => s,
        Err(refusal) => {
            eprint!("{refusal}");
            return 2;
        }
    };
    let analysis = match analyze(&series, &cfg) {
        Ok(a) => a,
        Err(refusal) => {
            eprint!("{refusal}");
            return 2;
        }
    };
    print!("{}", report::to_markdown(&analysis));
    if let Some(dir) = out_dir {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("cannot create {dir}: {e}");
            return 2;
        }
        for (name, body) in [
            ("report.md", report::to_markdown(&analysis)),
            ("report.html", report::to_html(&analysis)),
            ("report.json", report::to_json(&analysis)),
        ] {
            let path = format!("{dir}/{name}");
            if let Err(e) = std::fs::write(&path, body) {
                eprintln!("cannot write {path}: {e}");
                return 2;
            }
            println!("wrote {path}");
        }
    }
    if analysis.incidents.is_empty() {
        0
    } else {
        1
    }
}
