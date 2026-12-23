use metricwatch::{json, time::parse_timestamp};
use std::process::Command;

#[test]
fn missing_option_values_refuse_before_reading_input() {
    for flag in ["--config", "--metric", "--out"] {
        for tail in [&[][..], &[""][..], &["--metric", "next"][..]] {
            let output = Command::new(env!("CARGO_BIN_EXE_metricwatch"))
                .args(["analyze", "unused.csv", flag])
                .args(tail)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(2));
            assert_eq!(
                String::from_utf8(output.stderr).unwrap().trim(),
                format!("{flag} requires a value")
            );
        }
    }
}

#[test]
fn malformed_clocks_cannot_move_points_into_another_bucket() {
    for clock in [
        "-1:00", "00:+1", "00:00:-1", "00:00:60", "00:00++1", "00:00+01:-1", "00:00-1401",
    ] {
        assert_eq!(parse_timestamp(&format!("2026-01-02T{clock}")), None, "{clock}");
    }
    for offset in ["+14", "+1400", "+14:00"] {
        assert_eq!(
            parse_timestamp(&format!("2026-01-02T14:00:00.5{offset}")),
            parse_timestamp("2026-01-02")
        );
    }
}

#[test]
fn json_preserves_long_utf8_spans_and_escape_boundaries() {
    let label = "café 東京".repeat(8192);
    let doc = format!(r#"["{label}\n\"tail\"","next"]"#);
    assert_eq!(
        json::parse(&doc).unwrap(),
        json::Value::Arr(vec![
            json::Value::Str(format!("{label}\n\"tail\"")),
            json::Value::Str("next".into()),
        ])
    );
    assert!(json::parse("\"bad\nline\"").is_err());
    assert!(json::parse("\"unterminated").is_err());
}
