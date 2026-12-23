//! Validate the complete target set before writing any report.
use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("metricwatch-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let rows: String = (0..56)
            .map(|i| format!("{{\"timestamp\":{},\"value\":100}}\n", 1_704_067_200 + 86_400 * i))
            .collect();
        fs::write(dir.join("series.jsonl"), rows).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str], code: i32) {
        let result = Command::new(env!("CARGO_BIN_EXE_metricwatch"))
            .current_dir(&self.0)
            .arg("analyze")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
        if code == 2 {
            assert!(result.stdout.is_empty(), "unexpected report for {args:?}");
        }
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn missing_values_never_fall_back_to_defaults() {
    let f = Fixture::new("flags");
    for flag in ["--config", "--out", "--metric"] {
        f.run(&["series.jsonl", flag], 2);
        f.run(&["series.jsonl", flag, "  "], 2);
        f.run(&["series.jsonl", flag, "--out", "results"], 2);
    }
    assert!(!f.0.join("results").exists());
}

#[test]
fn data_and_config_are_reserved_before_the_first_write() {
    let f = Fixture::new("inputs");
    fs::copy(f.0.join("series.jsonl"), f.0.join("report.json")).unwrap();
    fs::write(f.0.join("report.md"), "old markdown").unwrap();
    f.run(&["./report.json", "--out", "."], 2);
    assert_eq!(f.read("report.json"), f.read("series.jsonl"));
    fs::write(f.0.join("report.json"), "{}").unwrap();
    f.run(&["series.jsonl", "--config", "report.json", "--out", "./"], 2);
    assert_eq!(f.read("report.json"), "{}");
    assert_eq!(f.read("report.md"), "old markdown");
    assert!(!f.0.join("report.html").exists());
}

#[cfg(unix)]
#[test]
fn hard_links_cannot_alias_inputs_or_another_output() {
    let f = Fixture::new("links");
    let original = f.read("series.jsonl");
    let last = f.0.join("report.json");
    fs::hard_link(f.0.join("series.jsonl"), &last).unwrap();
    f.run(&["series.jsonl", "--out", "."], 2);
    assert_eq!(f.read("series.jsonl"), original);
    assert!(!f.0.join("report.md").exists());
    fs::remove_file(&last).unwrap();
    fs::write(&last, "saved").unwrap();
    fs::hard_link(&last, f.0.join("report.html")).unwrap();
    f.run(&["series.jsonl", "--out", "."], 2);
    assert_eq!(f.read("report.json"), "saved");
    assert!(!f.0.join("report.md").exists());
}

#[cfg(unix)]
#[test]
fn dangling_report_symlinks_are_refused() {
    let f = Fixture::new("dangling");
    std::os::unix::fs::symlink("elsewhere", f.0.join("report.json")).unwrap();
    f.run(&["series.jsonl", "--out", "."], 2);
    assert!(!f.0.join("elsewhere").exists());
    assert!(!f.0.join("report.md").exists());
}

#[test]
fn ordinary_reports_can_be_refreshed() {
    let f = Fixture::new("refresh");
    for metric in ["signups", "refunds"] {
        f.run(&["series.jsonl", "--metric", metric, "--out", "results"], 0);
        for ext in ["md", "html", "json"] {
            assert!(f.read(&format!("results/report.{ext}")).contains(metric));
        }
    }
}
