//! Civil date conversion and timestamp parsing, UTC only. Dashboard
//! exports that carry offsets are converted to UTC at ingest so the
//! seasonal buckets never depend on the export timezone.

/// Days since epoch for a civil date (Howard Hinnant algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

// Parsing directly as an integer would allow signs inside a date or clock field.
fn digits_at(s: &str, start: usize, len: usize) -> Option<i64> {
    let part = s.get(start..start + len)?;
    if !part.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// Parse `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]`, with optional `Z` or
/// `+HH:MM` / `-HH:MM` offset, or a bare epoch second count. A space
/// may replace the `T`. Offsets are limited to 14 hours in either
/// direction. Leap seconds cannot be represented. Returns epoch seconds UTC.
pub fn parse_timestamp(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Bare epoch seconds (at least 9 digits, optional sign).
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.len() >= 9 && digits.bytes().all(|b| b.is_ascii_digit()) {
        return s.parse::<i64>().ok();
    }
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let year = digits_at(s, 0, 4)?;
    let month = digits_at(s, 5, 2)? as u32;
    let day = digits_at(s, 8, 2)? as u32;
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    let mut secs = days_from_civil(year, month, day) * 86_400;
    let rest = &s[10..];
    if rest.is_empty() {
        return Some(secs);
    }
    let rest = rest.strip_prefix(['T', ' '])?;
    if rest.len() < 5 || rest.as_bytes()[2] != b':' {
        return None;
    }
    let hour = digits_at(rest, 0, 2)?;
    let minute = digits_at(rest, 3, 2)?;
    if hour > 23 || minute > 59 {
        return None;
    }
    secs += hour * 3_600 + minute * 60;
    let mut tail = &rest[5..];
    if let Some(t) = tail.strip_prefix(':') {
        // Seconds, with optional fractional part that is truncated:
        // dashboard buckets are minute grain or coarser in practice,
        // and truncation keeps ordering stable.
        let second = digits_at(t, 0, 2)?;
        if second > 59 {
            return None;
        }
        secs += second;
        tail = &t[2..];
        if let Some(t2) = tail.strip_prefix('.') {
            let frac_len = t2.bytes().take_while(|c| c.is_ascii_digit()).count();
            if frac_len == 0 {
                return None;
            }
            tail = &t2[frac_len..];
        }
    }
    if tail.is_empty() || tail == "Z" || tail == "z" {
        return Some(secs);
    }
    // Offset +HH:MM, -HH:MM, +HHMM, +HH.
    let sign = match tail.as_bytes()[0] {
        b'+' => 1i64,
        b'-' => -1i64,
        _ => return None,
    };
    let body = &tail[1..];
    let (oh, om) = if body.len() == 5 && body.as_bytes()[2] == b':' {
        (digits_at(body, 0, 2)?, digits_at(body, 3, 2)?)
    } else if body.len() == 4 {
        (digits_at(body, 0, 2)?, digits_at(body, 2, 2)?)
    } else if body.len() == 2 {
        (digits_at(body, 0, 2)?, 0)
    } else {
        return None;
    };
    if oh > 14 || om > 59 || (oh == 14 && om != 0) {
        return None;
    }
    Some(secs - sign * (oh * 3_600 + om * 60))
}

pub fn format_timestamp(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    if secs == 0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
            secs / 3_600,
            (secs % 3_600) / 60,
            secs % 60
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(parse_timestamp("1970-01-01"), Some(0));
        assert_eq!(parse_timestamp("1970-01-02"), Some(86_400));
        assert_eq!(parse_timestamp("2026-09-07"), Some(1_788_739_200));
        assert_eq!(format_timestamp(1_788_739_200), "2026-09-07");
        assert_eq!(
            parse_timestamp("2026-09-07T05:30:00+05:30"),
            parse_timestamp("2026-09-07T00:00:00Z")
        );
        assert_eq!(parse_timestamp("2026-02-29"), None);
        assert_eq!(parse_timestamp("2024-02-29").map(format_timestamp).as_deref(), Some("2024-02-29"));
        assert_eq!(parse_timestamp("not a date"), None);
        assert_eq!(parse_timestamp("1788739200"), Some(1_788_739_200));
    }

    #[test]
    fn round_trip() {
        for ts in [0i64, 86_400, 1_788_739_200, -86_400, 1_800_000_000] {
            assert_eq!(parse_timestamp(&format_timestamp(ts)), Some(ts));
        }
    }
}
