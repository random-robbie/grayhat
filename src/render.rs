use anyhow::Result;
use comfy_table::{presets, Table};
use serde_json::{json, Value};

pub fn table(headers: &[&str], rows: Vec<Vec<String>>) -> Table {
    let mut t = Table::new();
    t.load_preset(presets::NOTHING);
    t.set_header(headers.to_vec());
    for row in rows {
        t.add_row(row);
    }
    t
}

/// Lenient integer extraction: the v1 API sometimes returns numbers as strings.
pub fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Display form of a possibly-string-or-number JSON value.
/// String ids (e.g. shorteners' Mongo ObjectIds) print unquoted.
pub fn fmt_i64(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "-".to_string(),
        other => match as_i64(other) {
            Some(n) => n.to_string(),
            None => other.to_string(),
        },
    }
}

pub fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        None | Some(Value::Null) => "-".to_string(),
        Some(Value::String(x)) => x.clone(),
        Some(other) => other.to_string(),
    }
}

pub fn human_size(bytes: i64) -> String {
    if bytes < 0 {
        // shorteners uses -1 when the size is unknown
        return "unknown".to_string();
    }
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut b = bytes as f64;
    let mut u = 0usize;
    while b >= 1024.0 && u < UNITS.len() - 1 {
        b /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{b:.1} {}", UNITS[u])
    }
}

pub fn fmt_unix(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    let sod = ts.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}

/// Days since 1970-01-01 → (year, month, day); Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Emit a result list: pretty JSON with --json, otherwise a table.
/// `total`/notices go to stderr so stdout stays pipeable.
pub fn emit_list(
    ctx: &crate::client::Ctx,
    items_key: &str,
    items: &[Value],
    total: Option<i64>,
    headers: &[&str],
    rows: Vec<Vec<String>>,
) -> Result<()> {
    if ctx.json {
        let mut obj = serde_json::Map::new();
        if let Some(t) = total {
            obj.insert("meta".into(), json!({ "results": t }));
        }
        obj.insert(items_key.to_string(), Value::Array(items.to_vec()));
        println!("{}", serde_json::to_string_pretty(&Value::Object(obj))?);
    } else {
        if items.is_empty() {
            println!("no results");
            return Ok(());
        }
        if let Some(t) = total {
            eprintln!("{t} results");
        }
        println!("{}", table(headers, rows));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_dates() {
        assert_eq!(fmt_unix(0), "1970-01-01 00:00:00 UTC");
        // docs example: expirationTimestamp 1681738023 == 2023-04-17T16:27:03+0300
        assert_eq!(fmt_unix(1681738023), "2023-04-17 13:27:03 UTC");
        assert_eq!(fmt_unix(1713360344), "2024-04-17 13:25:44 UTC");
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1726), "1.7 KiB");
        assert_eq!(human_size(314572800), "300.0 MiB");
        assert_eq!(human_size(-1), "unknown");
    }

    #[test]
    fn lenient_numbers() {
        assert_eq!(as_i64(&json!("10137")), Some(10137));
        assert_eq!(as_i64(&json!(10137)), Some(10137));
        assert_eq!(as_i64(&json!(null)), None);
        assert_eq!(fmt_i64(&json!("10137")), "10137");
    }
}