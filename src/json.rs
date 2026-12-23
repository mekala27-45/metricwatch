//! Minimal JSON reader for config and series input, plus string
//! escaping for report output. Depth capped so hostile nesting ends
//! with an error instead of a stack overflow.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(pairs) => pairs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
}

const MAX_DEPTH: usize = 64;

pub fn parse(input: &str) -> Result<Value, String> {
    let bytes = input.as_bytes();
    let mut pos = 0usize;
    let value = parse_value(bytes, &mut pos, 0)?;
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return Err(format!("trailing characters at byte {pos}"));
    }
    Ok(value)
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && matches!(b[*pos], b' ' | b'\t' | b'\n' | b'\r') {
        *pos += 1;
    }
}

fn parse_value(b: &[u8], pos: &mut usize, depth: usize) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err("nesting too deep".to_string());
    }
    skip_ws(b, pos);
    let c = *b.get(*pos).ok_or("unexpected end of input")?;
    match c {
        b'{' => {
            *pos += 1;
            let mut pairs = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b'}') {
                *pos += 1;
                return Ok(Value::Obj(pairs));
            }
            loop {
                skip_ws(b, pos);
                let key = match parse_value(b, pos, depth + 1)? {
                    Value::Str(s) => s,
                    _ => return Err(format!("object key must be a string at byte {pos}")),
                };
                skip_ws(b, pos);
                if b.get(*pos) != Some(&b':') {
                    return Err(format!("expected ':' at byte {pos}"));
                }
                *pos += 1;
                let value = parse_value(b, pos, depth + 1)?;
                pairs.push((key, value));
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b'}') => {
                        *pos += 1;
                        return Ok(Value::Obj(pairs));
                    }
                    _ => return Err(format!("expected ',' or '}}' at byte {pos}")),
                }
            }
        }
        b'[' => {
            *pos += 1;
            let mut items = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b']') {
                *pos += 1;
                return Ok(Value::Arr(items));
            }
            loop {
                items.push(parse_value(b, pos, depth + 1)?);
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b']') => {
                        *pos += 1;
                        return Ok(Value::Arr(items));
                    }
                    _ => return Err(format!("expected ',' or ']' at byte {pos}")),
                }
            }
        }
        b'"' => Ok(Value::Str(parse_string(b, pos)?)),
        b't' => literal(b, pos, "true", Value::Bool(true)),
        b'f' => literal(b, pos, "false", Value::Bool(false)),
        b'n' => literal(b, pos, "null", Value::Null),
        b'-' | b'0'..=b'9' => parse_number(b, pos),
        _ => Err(format!("unexpected character at byte {pos}")),
    }
}

fn literal(b: &[u8], pos: &mut usize, word: &str, value: Value) -> Result<Value, String> {
    if b[*pos..].starts_with(word.as_bytes()) {
        *pos += word.len();
        Ok(value)
    } else {
        Err(format!("invalid literal at byte {pos}"))
    }
}

fn parse_number(b: &[u8], pos: &mut usize) -> Result<Value, String> {
    let start = *pos;
    if b.get(*pos) == Some(&b'-') {
        *pos += 1;
    }
    while *pos < b.len() && matches!(b[*pos], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
        *pos += 1;
    }
    let text = std::str::from_utf8(&b[start..*pos]).map_err(|_| "bad number".to_string())?;
    let n: f64 = text.parse().map_err(|_| format!("bad number '{text}'"))?;
    if !n.is_finite() {
        return Err(format!("number out of range '{text}'"));
    }
    Ok(Value::Num(n))
}

fn parse_string(b: &[u8], pos: &mut usize) -> Result<String, String> {
    // Caller guarantees b[*pos] == '"'.
    *pos += 1;
    let mut out = String::new();
    loop {
        let c = *b.get(*pos).ok_or("unterminated string")?;
        match c {
            b'"' => {
                *pos += 1;
                return Ok(out);
            }
            b'\\' => {
                *pos += 1;
                let esc = *b.get(*pos).ok_or("unterminated escape")?;
                *pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = hex4(b, pos)?;
                        if (0xD800..0xDC00).contains(&hi) {
                            // Surrogate pair.
                            if b.get(*pos) == Some(&b'\\') && b.get(*pos + 1) == Some(&b'u') {
                                *pos += 2;
                                let lo = hex4(b, pos)?;
                                let cp = 0x1_0000 + ((hi - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else {
                            out.push(char::from_u32(hi).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => return Err(format!("bad escape at byte {}", *pos - 1)),
                }
            }
            0..=0x1f => return Err("control character in string".to_string()),
            _ => {
                // Validate each plain span once, without rescanning the rest of the document.
                let start = *pos;
                while *pos < b.len() && !matches!(b[*pos], b'"' | b'\\' | 0..=0x1f) {
                    *pos += 1;
                }
                let span = std::str::from_utf8(&b[start..*pos]).map_err(|_| "invalid utf-8")?;
                out.push_str(span);
            }
        }
    }
}

fn hex4(b: &[u8], pos: &mut usize) -> Result<u32, String> {
    let text = b.get(*pos..*pos + 4).ok_or("bad unicode escape")?;
    let text = std::str::from_utf8(text).map_err(|_| "bad unicode escape".to_string())?;
    *pos += 4;
    u32::from_str_radix(text, 16).map_err(|_| "bad unicode escape".to_string())
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Format a finite f64 for JSON and reports: integers without a
/// decimal tail, otherwise up to 6 significant decimals, trimmed.
pub fn fmt_num(n: f64) -> String {
    if !n.is_finite() {
        return "null".to_string();
    }
    if n == n.trunc() && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    let mut s = format!("{n:.6}");
    while s.contains('.') && s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_escapes() {
        let v = parse(r#"{"a":[1,-2.5e2,"x\ny",true,null],"b":{"c":"é"}}"#).unwrap();
        assert_eq!(v.get("a").map(|a| matches!(a, Value::Arr(_))), Some(true));
        assert_eq!(escape("a\"b\nc"), "a\\\"b\\nc");
        assert!(parse("{").is_err());
        assert!(parse("[1,]").is_err());
        assert_eq!(fmt_num(1000.0), "1000");
        assert_eq!(fmt_num(0.125), "0.125");
    }
}
