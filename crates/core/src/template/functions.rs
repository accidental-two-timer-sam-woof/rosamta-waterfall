//! The filters, tests, and functions templates may use (SDS §4.5). This
//! list is the public interface of the template language: within a major
//! version names are only added, never removed (MNT-001).

use std::fmt::Write as _;

use minijinja::value::{Value, ValueKind};
use minijinja::{Environment, Error, ErrorKind, State};

/// Registered functions. `host` is the only other global name.
pub(super) const FUNCTIONS: &[&str] = &["rgb", "rgb_unit"];
pub(super) const FILTERS: &[&str] = &[
    "items", "join", "length", "lower", "ps_quote", "replace", "sh_quote", "split", "tojson",
    "upper",
];
pub(super) const TESTS: &[&str] = &["none"];

/// The attributes of `host`.
pub(super) const HOST_ATTRIBUTES: &[&str] = &["hostname", "os", "tags"];

/// Registers every name in [`FUNCTIONS`], [`FILTERS`], and [`TESTS`].
pub(super) fn register(env: &mut Environment<'static>) {
    env.add_function("rgb", rgb);
    env.add_function("rgb_unit", rgb_unit);

    env.add_test("none", minijinja::tests::is_none);

    env.add_filter("lower", minijinja::filters::lower);
    env.add_filter("upper", minijinja::filters::upper);
    env.add_filter("replace", minijinja::filters::replace);
    env.add_filter("split", split);
    env.add_filter("join", join);
    env.add_filter("items", items);
    env.add_filter("length", minijinja::filters::length);
    env.add_filter("tojson", tojson);
    env.add_filter("sh_quote", sh_quote);
    env.add_filter("ps_quote", ps_quote);
}

fn invalid(detail: String) -> Error {
    Error::new(ErrorKind::InvalidOperation, detail)
}

/// `#rrggbb`, in either case, as three bytes.
fn parse_color(name: &str, value: &Value) -> Result<[u8; 3], Error> {
    let bad = || {
        invalid(format!(
            "{name} expects a color such as \"#ff8000\", got {value:?}"
        ))
    };
    let hex = value
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(bad)?;
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
    Ok([byte(0)?, byte(2)?, byte(4)?])
}

/// `rgb(color)`: the red, green, and blue components as integers 0–255
/// (FR-TPL-007).
fn rgb(color: &Value) -> Result<Value, Error> {
    let c = parse_color("rgb", color)?;
    Ok(c.iter().map(|&b| Value::from(b)).collect())
}

/// `rgb_unit(color)`: the components as decimals 0–1 (FR-TPL-008).
fn rgb_unit(color: &Value) -> Result<Value, Error> {
    let c = parse_color("rgb_unit", color)?;
    Ok(c.iter()
        .map(|&b| Value::from(f64::from(b) / 255.0))
        .collect())
}

/// `split(sep)`: the parts of a string between each `sep`.
fn split(value: &Value, sep: &str) -> Result<Value, Error> {
    let text = value
        .as_str()
        .ok_or_else(|| invalid(format!("split expects a string, got {}", value.kind())))?;
    if sep.is_empty() {
        return Err(invalid("split needs a non-empty separator".to_owned()));
    }
    Ok(text.split(sep).map(Value::from).collect())
}

/// `join(sep)`: the items of a list joined with `sep`.
fn join(state: &State, value: &Value, sep: &str) -> Result<String, Error> {
    if !matches!(value.kind(), ValueKind::Seq | ValueKind::Iterable) {
        return Err(invalid(format!(
            "join expects a list, got {}",
            value.kind()
        )));
    }
    let mut out = String::new();
    for (i, item) in value.try_iter()?.enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        let _ = write!(out, "{item}");
        state.consume_fuel(1)?;
    }
    Ok(out)
}

/// `items`: the `[key, value]` pairs of a map, sorted by key.
fn items(state: &State, value: &Value) -> Result<Value, Error> {
    if value.kind() != ValueKind::Map {
        return Err(invalid(format!(
            "items expects a map, got {}",
            value.kind()
        )));
    }
    let mut pairs = Vec::new();
    for key in value.try_iter()? {
        let item = value.get_item(&key)?;
        pairs.push((key, item));
        state.consume_fuel(1)?;
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(pairs
        .into_iter()
        .map(|(k, v)| Value::from(vec![k, v]))
        .collect())
}

/// `tojson`: compact JSON. Every control character, U+007F included, is
/// written as `\uXXXX`, so a string's result is also a valid TOML basic
/// string.
fn tojson(state: &State, value: &Value) -> Result<String, Error> {
    let mut out = String::new();
    write_json(state, value, &mut out)?;
    Ok(out)
}

fn write_json(state: &State, value: &Value, out: &mut String) -> Result<(), Error> {
    state.consume_fuel(1)?;
    match value.kind() {
        ValueKind::None => out.push_str("null"),
        ValueKind::Bool => out.push_str(if value.is_true() { "true" } else { "false" }),
        ValueKind::Number => {
            let text = value.to_string();
            if !value.is_integer() && (text.contains("inf") || text.contains("NaN")) {
                return Err(invalid(format!("tojson cannot write {text}")));
            }
            out.push_str(&text);
        }
        ValueKind::String => write_json_string(value.as_str().unwrap_or_default(), out),
        ValueKind::Seq | ValueKind::Iterable => {
            out.push('[');
            for (i, item) in value.try_iter()?.enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(state, &item, out)?;
            }
            out.push(']');
        }
        ValueKind::Map => {
            out.push('{');
            for (i, key) in value.try_iter()?.enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match key.as_str() {
                    Some(k) => write_json_string(k, out),
                    None => write_json_string(&key.to_string(), out),
                }
                out.push(':');
                write_json(state, &value.get_item(&key)?, out)?;
            }
            out.push('}');
        }
        kind => {
            return Err(invalid(format!(
                "tojson cannot write a value of type {kind}"
            )));
        }
    }
    Ok(())
}

fn write_json_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                // Covers C0, U+007F, and C1; BMP code points fit in 4 digits.
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The text of a string, number, or boolean for the quoting filters.
fn quotable(name: &str, value: &Value) -> Result<String, Error> {
    match value.kind() {
        ValueKind::String | ValueKind::Number | ValueKind::Bool => Ok(value.to_string()),
        kind => Err(invalid(format!("{name} expects a string, got {kind}"))),
    }
}

/// `sh_quote`: a POSIX shell single-quoted word. `'` becomes `'\''`.
fn sh_quote(value: &Value) -> Result<String, Error> {
    let text = quotable("sh_quote", value)?;
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

/// `ps_quote`: a PowerShell single-quoted string. PowerShell also ends a
/// single-quoted string at the typographic quotes U+2018–U+201B, so every
/// quote is doubled.
fn ps_quote(value: &Value) -> Result<String, Error> {
    let text = quotable("ps_quote", value)?;
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    Ok(out)
}
