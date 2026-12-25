//! Ranks: sort keys kept as strings, so moving one row changes one row.
//!
//! A rank is six base-62 digits (a whole number, so adding at the end is one
//! step and never grows the key) followed by an optional fraction that makes
//! room between two neighbours. Ranks compare as plain strings.

use std::borrow::Cow;
use std::fmt;

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const WHOLE: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "`{0}` is not a rank: six base-62 digits, then an optional fraction that does not end in 0"
)]
pub struct RankError(pub String);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rank(String);

fn digit(byte: u8) -> Option<u64> {
    match byte {
        b'0'..=b'9' => Some((byte - b'0') as u64),
        b'A'..=b'Z' => Some((byte - b'A') as u64 + 10),
        b'a'..=b'z' => Some((byte - b'a') as u64 + 36),
        _ => None,
    }
}

fn whole_of(text: &[u8]) -> u64 {
    text[..WHOLE]
        .iter()
        .fold(0u64, |acc, b| acc * 62 + digit(*b).unwrap_or(0))
}

fn whole_text(mut value: u64) -> [u8; WHOLE] {
    let mut out = [b'0'; WHOLE];
    for slot in out.iter_mut().rev() {
        *slot = DIGITS[(value % 62) as usize];
        value /= 62;
    }
    out
}

const WHOLE_MAX: u64 = 62u64.pow(WHOLE as u32) - 1;

/// A fraction strictly between `a` and `b`. `a` may be empty (zero); `b` of
/// `None` is one. Neither ends in `0`, and neither does the result.
fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    if let Some(b) = b {
        let mut same = 0;
        while same < b.len() && a.get(same).copied().unwrap_or(b'0') == b[same] {
            same += 1;
        }
        if same > 0 {
            let mut out = b[..same].to_vec();
            let rest_a = if same < a.len() { &a[same..] } else { &[][..] };
            let rest_b = &b[same..];
            out.extend(midpoint(
                rest_a,
                if rest_b.is_empty() {
                    None
                } else {
                    Some(rest_b)
                },
            ));
            return out;
        }
    }
    let low = a.first().and_then(|d| digit(*d)).unwrap_or(0);
    let high = b
        .and_then(|b| b.first())
        .and_then(|d| digit(*d))
        .unwrap_or(62);
    if high > low + 1 {
        return vec![DIGITS[((low + high) / 2) as usize]];
    }
    match b {
        Some(b) if b.len() > 1 => b[..1].to_vec(),
        _ => {
            let mut out = vec![DIGITS[low as usize]];
            let rest_a = if a.len() > 1 { &a[1..] } else { &[][..] };
            out.extend(midpoint(rest_a, None));
            out
        }
    }
}

impl Rank {
    pub fn parse(text: &str) -> Result<Self, RankError> {
        let bytes = text.as_bytes();
        let fine = bytes.len() >= WHOLE
            && bytes.iter().all(|b| digit(*b).is_some())
            && (bytes.len() == WHOLE || bytes[bytes.len() - 1] != b'0');
        if fine {
            Ok(Self(text.to_owned()))
        } else {
            Err(RankError(text.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The rank of the first row in an empty list.
    pub fn first() -> Self {
        Self::build(WHOLE_MAX / 2, &[])
    }

    /// A rank after `a`, with nothing known to follow it.
    pub fn after(a: &Rank) -> Self {
        Self::between(Some(a), None)
    }

    /// A rank before `b`, with nothing known to precede it.
    pub fn before(b: &Rank) -> Self {
        Self::between(None, Some(b))
    }

    /// A rank that sorts after `a` and before `b`. Either side may be open.
    /// If `a` is not before `b`, `b` is ignored.
    pub fn between(a: Option<&Rank>, b: Option<&Rank>) -> Self {
        let b = match (a, b) {
            (Some(a), Some(b)) if a >= b => None,
            _ => b,
        };
        match (a, b) {
            (None, None) => Self::first(),
            (Some(a), None) => {
                let bytes = a.0.as_bytes();
                let whole = whole_of(bytes);
                if whole < WHOLE_MAX {
                    Self::build(whole + 1, &[])
                } else {
                    Self::build(whole, &midpoint(&bytes[WHOLE..], None))
                }
            }
            (None, Some(b)) => {
                let bytes = b.0.as_bytes();
                let whole = whole_of(bytes);
                if whole > 0 {
                    Self::build(whole - 1, &[])
                } else {
                    // Nothing below whole zero except a smaller fraction.
                    let frac = &bytes[WHOLE..];
                    if frac.is_empty() {
                        // The very lowest rank is taken; nothing sorts before
                        // it, so share its place.
                        Self(b.0.clone())
                    } else {
                        Self::build(0, &midpoint(&[], Some(frac)))
                    }
                }
            }
            (Some(a), Some(b)) => {
                let (ab, bb) = (a.0.as_bytes(), b.0.as_bytes());
                let (aw, bw) = (whole_of(ab), whole_of(bb));
                if aw == bw {
                    Self::build(aw, &midpoint(&ab[WHOLE..], Some(&bb[WHOLE..])))
                } else if bw - aw > 1 {
                    Self::build(aw + (bw - aw) / 2, &[])
                } else {
                    Self::build(aw, &midpoint(&ab[WHOLE..], None))
                }
            }
        }
    }

    fn build(whole: u64, frac: &[u8]) -> Self {
        let mut bytes = whole_text(whole).to_vec();
        bytes.extend_from_slice(frac);
        Self(String::from_utf8(bytes).expect("base-62 digits are ASCII"))
    }
}

impl fmt::Display for Rank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl serde::Serialize for Rank {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for Rank {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <Cow<'de, str> as serde::Deserialize>::deserialize(d)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

impl schemars::JsonSchema for Rank {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("Rank")
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "description": "A sort key, compared as text.",
            "pattern": "^[0-9A-Za-z]{6}([0-9A-Za-z]*[1-9A-Za-z])?$",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_at_the_end_keeps_the_key_short() {
        let mut rank = Rank::first();
        for _ in 0..10_000 {
            let next = Rank::after(&rank);
            assert!(next > rank);
            rank = next;
        }
        assert_eq!(rank.as_str().len(), 6);
    }

    #[test]
    fn adding_at_the_start_keeps_the_key_short() {
        let mut rank = Rank::first();
        for _ in 0..10_000 {
            let next = Rank::before(&rank);
            assert!(next < rank);
            rank = next;
        }
        assert_eq!(rank.as_str().len(), 6);
    }

    #[test]
    fn there_is_always_room_between_two_neighbours() {
        let low = Rank::first();
        let mut high = Rank::after(&low);
        for _ in 0..200 {
            let mid = Rank::between(Some(&low), Some(&high));
            assert!(low < mid && mid < high, "{low} < {mid} < {high}");
            assert!(Rank::parse(mid.as_str()).is_ok());
            high = mid;
        }
        let mut low = Rank::first();
        let high = Rank::after(&low);
        for _ in 0..200 {
            let mid = Rank::between(Some(&low), Some(&high));
            assert!(low < mid && mid < high, "{low} < {mid} < {high}");
            low = mid;
        }
    }

    #[test]
    fn a_rank_that_is_not_one_is_refused() {
        assert!(Rank::parse("abc").is_err());
        assert!(Rank::parse("V0000-").is_err());
        assert!(Rank::parse("V000000").is_err());
        assert!(Rank::parse("V00000").is_ok());
        assert!(Rank::parse("V000001").is_ok());
    }
}
