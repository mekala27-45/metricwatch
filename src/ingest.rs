use crate::json::{self, Value};
use crate::model::{Point, Refusal, Series};
use crate::time::parse_timestamp;

/// Load a series from CSV, a JSON array, or JSON lines. Format is
/// detected from the first non-whitespace character. Rows may arrive
/// out of order and are sorted; duplicate timestamps with the same
/// value collapse, conflicting duplicates refuse the load, because
/// silently picking one would invent data. Empty values are refused
/// too: a missing point should be absent, so gap detection sees it.
pub fn load(text: &str, metric: &str) -> Result<Series, Refusal> {
    let trimmed = text.trim_start();
    let mut points = if trimmed.starts_with('[') {
        load_json_array(text)?
    } else if trimmed.starts_with('{') {
        load_json_lines(text)?
    } else {
        load_csv(text)?
    };
    let mut problems = Vec::new();
    points.sort_by_key(|p| p.ts);
    let mut deduped: Vec<Point> = Vec::with_capacity(points.len());
    for point in points {
        match deduped.last() {
            Some(last) if last.ts == point.ts => {
                if last.value != point.value {
                    problems.push(format!(
                        "conflicting values at {}: {} and {}",
                        crate::time::format_timestamp(point.ts),
                        last.value,
                        point.value
                    ));
                }
            }
            _ => deduped.push(point),
        }
    }
    if deduped.len() < 14 {
        problems.push(format!(
            "series has {} distinct timestamps; at least 14 are needed for a baseline",
            deduped.len()
        ));
    }
    if problems.is_empty() {
        Ok(Series {
            metric: metric.to_string(),
            points: deduped,
        })
    } else {
        Err(Refusal(problems))
    }
}

fn point_from(ts_raw: &str, value: f64, where_: &str, problems: &mut Vec<String>) -> Option<Point> {
    if !value.is_finite() {
        problems.push(format!("{where_}: value is not finite"));
        return None;
    }
    match parse_timestamp(ts_raw) {
        Some(ts) => Some(Point { ts, value }),
        None => {
            problems.push(format!("{where_}: unparseable timestamp '{ts_raw}'"));
            None
        }
    }
}

fn load_csv(text: &str) -> Result<Vec<Point>, Refusal> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().ok_or_else(|| Refusal(vec!["empty input".to_string()]))?;
    let cols: Vec<String> = split_csv_row(header)
        .iter()
        .map(|c| c.trim().to_lowercase())
        .collect();
    let ts_idx = cols
        .iter()
        .position(|c| ["timestamp", "time", "date", "ts", "day"].contains(&c.as_str()));
    let val_idx = cols
        .iter()
        .position(|c| ["value", "metric", "count", "y"].contains(&c.as_str()));
    let (ts_idx, val_idx) = match (ts_idx, val_idx) {
        (Some(t), Some(v)) => (t, v),
        _ => {
            return Err(Refusal(vec![format!(
                "CSV header must name a timestamp column and a value column, got: {header}"
            )]))
        }
    };
    let mut problems = Vec::new();
    let mut points = Vec::new();
    for (i, line) in lines.enumerate() {
        let row = split_csv_row(line);
        let where_ = format!("line {}", i + 2);
        if row.len() != cols.len() {
            problems.push(format!(
                "{where_}: expected {} fields, got {}",
                cols.len(),
                row.len()
            ));
            continue;
        }
        let raw_value = row[val_idx].trim();
        if raw_value.is_empty() {
            problems.push(format!(
                "{where_}: empty value; omit the row so the gap is visible"
            ));
            continue;
        }
        match raw_value.parse::<f64>() {
            Ok(v) => {
                if let Some(p) = point_from(row[ts_idx].trim(), v, &where_, &mut problems) {
                    points.push(p);
                }
            }
            Err(_) => problems.push(format!("{where_}: value '{raw_value}' is not a number")),
        }
    }
    if problems.is_empty() {
        Ok(points)
    } else {
        Err(Refusal(problems))
    }
}

/// Split one CSV row honoring double quoted fields and escaped quotes.
pub fn split_csv_row(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    fields.push(cur);
    fields
}

fn point_from_json(value: &Value, where_: &str, problems: &mut Vec<String>) -> Option<Point> {
    let ts_val = ["timestamp", "time", "date", "ts"]
        .iter()
        .find_map(|k| value.get(k));
    let num_val = ["value", "metric", "count", "y"]
        .iter()
        .find_map(|k| value.get(k));
    let (ts_val, num_val) = match (ts_val, num_val) {
        (Some(t), Some(v)) => (t, v),
        _ => {
            problems.push(format!("{where_}: object needs a timestamp and a value"));
            return None;
        }
    };
    let value = match num_val.as_f64() {
        Some(v) => v,
        None => {
            problems.push(format!("{where_}: value must be a number"));
            return None;
        }
    };
    match ts_val {
        Value::Str(s) => point_from(s, value, where_, problems),
        Value::Num(n) => {
            if n.fract() == 0.0 {
                Some(Point {
                    ts: *n as i64,
                    value,
                })
            } else {
                problems.push(format!("{where_}: epoch timestamp must be whole seconds"));
                None
            }
        }
        _ => {
            problems.push(format!("{where_}: timestamp must be a string or epoch seconds"));
            None
        }
    }
}

fn load_json_array(text: &str) -> Result<Vec<Point>, Refusal> {
    let value = json::parse(text).map_err(|e| Refusal(vec![format!("invalid JSON: {e}")]))?;
    let items = match value {
        Value::Arr(items) => items,
        _ => return Err(Refusal(vec!["JSON input must be an array of points".to_string()])),
    };
    let mut problems = Vec::new();
    let mut points = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if let Some(p) = point_from_json(item, &format!("item {i}"), &mut problems) {
            points.push(p);
        }
    }
    if problems.is_empty() {
        Ok(points)
    } else {
        Err(Refusal(problems))
    }
}

fn load_json_lines(text: &str) -> Result<Vec<Point>, Refusal> {
    let mut problems = Vec::new();
    let mut points = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match json::parse(line) {
            Ok(v) => {
                if let Some(p) = point_from_json(&v, &format!("line {}", i + 1), &mut problems) {
                    points.push(p);
                }
            }
            Err(e) => problems.push(format!("line {}: invalid JSON: {e}", i + 1)),
        }
    }
    if problems.is_empty() {
        Ok(points)
    } else {
        Err(Refusal(problems))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(n: usize) -> String {
        let mut s = String::from("timestamp,value\n");
        for i in 0..n {
            s.push_str(&format!("2026-09-{:02},{}\n", i + 1, 100 + i));
        }
        s
    }

    #[test]
    fn csv_loads_and_sorts() {
        let mut text = csv(20);
        text.push_str("2026-09-01,100\n"); // exact duplicate collapses
        let series = load(&text, "signups").unwrap();
        assert_eq!(series.points.len(), 20);
        assert!(series.points.windows(2).all(|w| w[0].ts < w[1].ts));
    }

    #[test]
    fn retries_cannot_fill_a_short_series() {
        let mut text = csv(13);
        text.push_str("2026-09-01,100.0\n");
        assert!(load(&text, "x").is_err());
    }

    #[test]
    fn small_but_distinct_values_conflict_at_the_same_timestamp() {
        let mut text = csv(14);
        text.push_str("2026-09-15,0\n2026-09-15,0.0000000000001\n");
        assert!(load(&text, "x").is_err());
    }

    #[test]
    fn conflicting_duplicate_refused() {
        let mut text = csv(20);
        text.push_str("2026-09-01,999\n");
        assert!(load(&text, "x").is_err());
    }

    #[test]
    fn json_forms_load() {
        let arr: Vec<String> = (0..20)
            .map(|i| format!("{{\"timestamp\":\"2026-09-{:02}\",\"value\":{}}}", i + 1, 50 + i))
            .collect();
        let series = load(&format!("[{}]", arr.join(",")), "x").unwrap();
        assert_eq!(series.points.len(), 20);
        let lines = arr.join("\n");
        assert_eq!(load(&lines, "x").unwrap().points.len(), 20);
    }

    #[test]
    fn short_series_refused() {
        assert!(load(&csv(5), "x").is_err());
    }
}
