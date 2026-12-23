use metricwatch::config::Config;
use metricwatch::detect::analyze;
use metricwatch::model::Series;
use metricwatch::{eval, ingest, report, sample};
use std::io;
use std::path::{Path, PathBuf};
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

fn same_file(left: &Path, right: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let a = left.metadata()?;
        let b = right.metadata()?;
        Ok(a.dev() == b.dev() && a.ino() == b.ino())
    }
    #[cfg(not(unix))]
    {
        Ok(left.canonicalize()? == right.canonicalize()?)
    }
}

// Check every output before truncating even the first report. Existing
// regular files can be refreshed, but never follow a report symlink.
fn report_paths(dir: &str, input: &str, config: Option<&str>) -> io::Result<[PathBuf; 3]> {
    std::fs::create_dir_all(dir)?;
    let paths = ["report.md", "report.html", "report.json"].map(|name| Path::new(dir).join(name));
    let mut reserved = vec![Path::new(input)];
    if let Some(path) = config {
        reserved.push(Path::new(path));
    }
    for path in &paths {
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
            Ok(meta) if !meta.is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("expected a regular report file at {}", path.display()),
                ));
            }
            Ok(_) => {}
        }
        for prior in &reserved {
            if same_file(path, prior)? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("conflicting input or report path: {}", path.display()),
                ));
            }
        }
        reserved.push(path);
    }
    Ok(paths)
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
    let cfg = match config_path.as_deref() {
        Some(path) => match std::fs::read_to_string(path) {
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
    let paths = match out_dir {
        Some(dir) => match report_paths(&dir, &file, config_path.as_deref()) {
            Ok(paths) => Some(paths),
            Err(e) => {
                eprintln!("cannot use output directory {dir}: {e}");
                return 2;
            }
        },
        None => None,
    };
    let markdown = report::to_markdown(&analysis);
    print!("{markdown}");
    if let Some(paths) = paths {
        let bodies = [markdown, report::to_html(&analysis), report::to_json(&analysis)];
        for (path, body) in paths.into_iter().zip(bodies) {
            if let Err(e) = std::fs::write(&path, body) {
                eprintln!("cannot write {}: {e}", path.display());
                return 2;
            }
            println!("wrote {}", path.display());
        }
    }
    if analysis.incidents.is_empty() {
        0
    } else {
        1
    }
}
