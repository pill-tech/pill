//! Small things every provider reads or makes alike: its environment, an
//! API's times and names, and idempotency keys.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// An environment variable, trimmed, if it is set and not blank.
pub fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// An environment variable read as milliseconds, else `default`.
pub fn millis(name: &str, default: u64) -> Duration {
    Duration::from_millis(var(name).and_then(|v| v.parse().ok()).unwrap_or(default))
}

/// The first of `names` that is set: a key declared under the provider's
/// own name, else pill's `PILL_SANDBOX_CREDENTIAL`.
pub fn first_var(names: &[&str]) -> Option<String> {
    names.iter().find_map(|n| var(n))
}

/// Seconds since 1970 now.
pub fn now_s() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Seconds since 1970 for an RFC 3339 time (`2026-11-25T10:00:00.123Z`,
/// or with an offset), or for a number of seconds or milliseconds.
pub fn epoch_s(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    let s = v.as_str()?.trim();
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r).and_then(|t| t.parse::<i64>().ok());
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        rest = frac.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest {
        "Z" | "z" | "" => 0,
        o if o.len() == 6 && o.is_ascii() && (o.starts_with('+') || o.starts_with('-')) && &o[3..4] == ":" => {
            let mins = o[1..3].parse::<i64>().ok()? * 60 + o[4..6].parse::<i64>().ok()?;
            if o.starts_with('-') {
                -mins * 60
            } else {
                mins * 60
            }
        }
        _ => return None,
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se - offset)
}

/// A sandbox's name as shown: control, bidi and zero-width characters
/// dropped, at most 120 characters, spaces trimmed after the cut too.
pub fn clean_name(raw: &str) -> String {
    let shown = |c: &char| !c.is_control() && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}');
    let kept: String = raw.chars().filter(shown).collect();
    kept.trim().chars().take(120).collect::<String>().trim_end().to_owned()
}

/// A positive number an API gave, whole numbers kept whole.
pub fn positive(v: Option<&Value>) -> Option<Value> {
    let v = v?;
    if let Some(n) = v.as_u64().filter(|n| *n > 0) {
        return Some(json!(n));
    }
    let f = v.as_f64().filter(|f| f.is_finite() && *f > 0.0)?;
    Some(if f.fract() == 0.0 && f <= u64::MAX as f64 { json!(f as u64) } else { json!(f) })
}

/// A key a request is sent once with, and again with if it is asked again:
/// `prefix` and 32 hex digits from the system's randomness.
pub fn idempotency_key(prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut key = String::from(prefix);
    for salt in 0..2u64 {
        // Each `RandomState` is keyed from the system's randomness.
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u32(std::process::id());
        h.write_u64(salt);
        key.push_str(&format!("{:016x}", h.finish()));
    }
    key
}

/// `bytes` in lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of `data`, in lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_lowercase_hex() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn times_are_read() {
        assert_eq!(epoch_s(&json!("1970-01-01T00:00:00Z")), Some(0));
        assert_eq!(epoch_s(&json!("2026-11-25T14:00:00+04:00")), Some(1_795_600_800));
        assert_eq!(epoch_s(&json!(1_795_600_800_000i64)), Some(1_795_600_800));
        assert_eq!(epoch_s(&json!("yesterday")), None);
    }

    #[test]
    fn names_numbers_and_keys() {
        assert_eq!(clean_name("  \u{202E}evil\u{200B}-box\u{2066}\u{FEFF} "), "evil-box");
        assert_eq!((positive(Some(&json!(3.0))), positive(Some(&json!(7.5))), positive(Some(&json!(0))), positive(None)), (Some(json!(3)), Some(json!(7.5)), None, None));
        let (a, b) = (idempotency_key("x-"), idempotency_key("x-"));
        assert!(a != b && a.len() == 34 && a.starts_with("x-"));
    }
}
