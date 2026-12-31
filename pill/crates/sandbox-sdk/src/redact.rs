//! Secrets never printed: a key, a header's value, or a URL's `_token=`,
//! hidden from stdout, stderr and every error.

/// The shortest secret hidden: anything shorter would hide ordinary text.
pub const SECRET_LEAST: usize = 4;

/// `text` with every occurrence of `secret` hidden.
pub fn redact(text: &str, secret: Option<&str>) -> String {
    match secret.filter(|s| s.len() >= SECRET_LEAST) {
        Some(secret) => text.replace(secret, "[redacted]"),
        None => text.to_owned(),
    }
}

/// `text` with every one of `secrets` hidden (an API key, a token's id and
/// its secret, a private endpoint's header values): the longest first, so
/// one that holds another is hidden whole.
pub fn redact_secrets(text: &str, secrets: &[&str]) -> String {
    let mut held: Vec<&str> = secrets.iter().copied().filter(|s| s.len() >= SECRET_LEAST).collect();
    held.sort_by_key(|s| std::cmp::Reverse(s.len()));
    held.dedup();
    let mut out = text.to_owned();
    for secret in held {
        if out.contains(secret) {
            out = out.replace(secret, "[redacted]");
        }
    }
    out
}

/// How a URL's key starts, in any case, plain or percent-encoded.
const TOKEN_MARKS: [&str; 4] = ["_token=", "_token%3d", "%5ftoken=", "%5ftoken%3d"];

/// Whether a URL carries a key (`_token=`, in any case or encoding).
pub fn has_url_token(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    TOKEN_MARKS.iter().any(|m| lower.contains(m))
}

/// `text` with the value of every `_token=` query parameter hidden, in
/// any case and percent-encoded too: a private endpoint's URL is its key,
/// shown on stdout alone. Hiding too much is fine.
pub fn redact_url_tokens(text: &str) -> String {
    // ASCII lowercasing keeps every byte where it was.
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut marks = Marks::new(text.as_bytes());
    let mut at = 0;
    while let Some((start, mark)) = marks.next_from(at) {
        let value = start + mark;
        out.push_str(&text[at..value]);
        let tail = &lower[value..];
        let end = tail
            .char_indices()
            .find(|(i, c)| matches!(c, '&' | '#' | '"' | '\'' | '<' | '>' | '\\') || c.is_whitespace() || tail[*i..].starts_with("%26"))
            .map(|(i, _)| i)
            .unwrap_or(tail.len());
        if end > 0 {
            out.push_str("[redacted]");
        }
        at = value + end;
    }
    out.push_str(&text[at..]);
    out
}

/// Where each of [`TOKEN_MARKS`] next sits in a text, in any ASCII case,
/// in one pass: a mark's next hit is searched for again only once the
/// scan has passed it, and a mark no longer there is never searched for
/// again, so finding every hit costs O(marks × bytes), never O(hits × bytes).
struct Marks<'a> {
    hay: &'a [u8],
    /// Per mark: its next hit at or past the last `at` asked, or `None`
    /// once it has none left.
    next: [Option<usize>; TOKEN_MARKS.len()],
    /// Per mark: whether `next` was searched for since `at` passed it.
    fresh: [bool; TOKEN_MARKS.len()],
}

impl<'a> Marks<'a> {
    fn new(hay: &'a [u8]) -> Marks<'a> {
        Marks { hay, next: [None; TOKEN_MARKS.len()], fresh: [false; TOKEN_MARKS.len()] }
    }

    /// The first mark at or past `at` (`at` never goes back): where it
    /// starts, and its length.
    fn next_from(&mut self, at: usize) -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        for (k, mark) in TOKEN_MARKS.iter().enumerate() {
            let stale = match self.next[k] {
                Some(i) => i < at,
                None => !self.fresh[k],
            };
            if stale {
                self.next[k] = find_ci(self.hay, mark.as_bytes(), at);
                self.fresh[k] = true;
            }
            if let Some(i) = self.next[k] {
                if best.is_none_or(|(b, _)| i < b) {
                    best = Some((i, mark.len()));
                }
            }
        }
        best
    }
}

/// The shortest derived form of a secret (percent-encoded, escaped, a
/// base64 fragment) hidden: shorter ones would match ordinary bytes.
const DERIVED_LEAST: usize = 6;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_of(bytes: &[u8], url_safe: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        let take = chunk.len() + 1;
        for i in 0..take {
            let c = B64[((n >> (18 - 6 * i)) & 63) as usize];
            out.push(match (url_safe, c) {
                (true, b'+') => b'-',
                (true, b'/') => b'_',
                _ => c,
            });
        }
    }
    out
}

/// `bytes` in standard base64, padded.
pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = base64_of(bytes, false);
    out.resize(out.len().div_ceil(4) * 4, b'=');
    String::from_utf8(out).unwrap_or_default()
}

/// Every shape `secret` may be printed in: as is, percent-encoded, JSON
/// `\uXXXX`-escaped, and base64 (standard and url-safe) at each of the 3
/// byte alignments it can sit at inside a longer encoded value (as
/// `Basic base64("api:" + key)` holds it), cut to the characters the
/// secret's own bytes decide. The same shapes the E2E suite looks for.
fn variants(secret: &str) -> Vec<Vec<u8>> {
    let raw = secret.as_bytes();
    let mut out: Vec<Vec<u8>> = vec![raw.to_vec()];
    let mut pct = Vec::with_capacity(raw.len() * 3);
    for &b in raw {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            pct.push(b);
        } else {
            pct.extend_from_slice(format!("%{b:02X}").as_bytes());
        }
    }
    out.push(pct);
    let escaped: String = secret.encode_utf16().map(|u| format!("\\u{u:04x}")).collect();
    out.push(escaped.into_bytes());
    for k in 0..3usize {
        let mut padded = vec![0u8; k];
        padded.extend_from_slice(raw);
        let start = (8 * k).div_ceil(6);
        let end = (8 * (k + raw.len())) / 6;
        for url_safe in [false, true] {
            let enc = base64_of(&padded, url_safe);
            if start < end && end <= enc.len() {
                out.push(enc[start..end].to_vec());
            }
        }
    }
    let mut kept: Vec<Vec<u8>> = out.into_iter().enumerate().filter(|(i, v)| *i == 0 || v.len() >= DERIVED_LEAST).map(|(_, v)| v).collect();
    kept.sort();
    kept.dedup();
    kept
}

/// Where `needle` next sits in `hay` from `at`, in any ASCII case.
fn find_ci(hay: &[u8], needle: &[u8], at: usize) -> Option<usize> {
    let first = needle.first()?;
    if hay.len() < needle.len() {
        return None;
    }
    (at..=hay.len() - needle.len()).find(|&i| hay[i].eq_ignore_ascii_case(first) && hay[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

/// `data` with every one of `secrets` hidden in every shape it may be
/// printed in (as is, percent-encoded, JSON-escaped, base64 at any
/// alignment, in any ASCII case), and every `_token=` query value hidden
/// too: for bytes passed through as they are (`exec`'s stdout and stderr),
/// which need not be UTF-8. Bytes outside what is hidden are kept exactly.
pub fn redact_bytes(data: &[u8], secrets: &[&str]) -> Vec<u8> {
    let mut held: Vec<Vec<u8>> = secrets.iter().copied().filter(|s| s.len() >= SECRET_LEAST).flat_map(variants).collect();
    held.sort_by_key(|v| std::cmp::Reverse(v.len()));
    held.dedup();
    let mut out = data.to_vec();
    for needle in &held {
        if find_ci(&out, needle, 0).is_none() {
            continue;
        }
        let mut next = Vec::with_capacity(out.len());
        let mut at = 0;
        while let Some(i) = find_ci(&out, needle, at) {
            next.extend_from_slice(&out[at..i]);
            next.extend_from_slice(b"[redacted]");
            at = i + needle.len();
        }
        next.extend_from_slice(&out[at..]);
        out = next;
    }
    redact_url_token_bytes(&out)
}

/// [`redact_url_tokens`] over bytes that need not be UTF-8.
fn redact_url_token_bytes(data: &[u8]) -> Vec<u8> {
    let mut marks = Marks::new(data);
    let mut out = Vec::with_capacity(data.len());
    let mut at = 0;
    while let Some((start, len)) = marks.next_from(at) {
        let value = start + len;
        out.extend_from_slice(&data[at..value]);
        let tail = &data[value..];
        let end = (0..tail.len())
            .find(|&i| matches!(tail[i], b'&' | b'#' | b'"' | b'\'' | b'<' | b'>' | b'\\') || tail[i].is_ascii_whitespace() || tail[i..].starts_with(b"%26"))
            .unwrap_or(tail.len());
        if end > 0 {
            out.extend_from_slice(b"[redacted]");
        }
        at = value + end;
    }
    out.extend_from_slice(&data[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_secret_is_hidden_the_longest_first() {
        assert_eq!(redact("bad key boat_abcdef", Some("boat_abcdef")), "bad key [redacted]");
        assert_eq!(redact("x", None), "x");
        assert_eq!(redact("abc", Some("abc")), "abc", "too short to hide");
        assert_eq!(redact_secrets("id tok_1234 secret tok_1234_SECRET", &["tok_1234", "tok_1234_SECRET"]), "id [redacted] secret [redacted]");
        assert_eq!(redact_secrets("a b", &[]), "a b");
        assert_eq!(redact_secrets("xyz", &["", "xy"]), "xyz");
    }

    #[test]
    fn url_tokens_are_hidden() {
        assert_eq!(redact_url_tokens("see https://a-3000.on.boat.dev?_token=s3cr3t&x=1 now"), "see https://a-3000.on.boat.dev?_token=[redacted]&x=1 now");
        assert_eq!(redact_url_tokens("next=https%3A%2F%2Fa%3F_token%3Ds3cr3t%26x%3D1"), "next=https%3A%2F%2Fa%3F_token%3D[redacted]%26x%3D1");
        assert_eq!(redact_url_tokens("no token here, _token= alone"), "no token here, _token= alone");
        assert!(has_url_token("https://a?_Token%3Dx") && !has_url_token("https://a?token=x"));
    }

    #[test]
    fn bytes_lose_every_shape_of_a_secret_and_keep_the_rest_exactly() {
        let key = "sk_live_Abc123+/xyz";
        // Arbitrary binary bytes (not UTF-8) around each shape.
        let mut data: Vec<u8> = vec![0xff, 0x00, 0xfe, 0x80];
        data.extend_from_slice(key.as_bytes());
        data.extend_from_slice(&[0xc3, 0x28, b' ']);
        data.extend_from_slice(key.to_ascii_uppercase().as_bytes());
        data.push(b' ');
        data.extend_from_slice(b"sk_live_Abc123%2B%2Fxyz ");
        let esc: String = key.chars().map(|c| format!("\\u{:04x}", c as u32)).collect();
        data.extend_from_slice(esc.as_bytes());
        data.push(b' ');
        for k in 0..3 {
            let mut padded = b"api:".to_vec();
            padded.truncate(k);
            padded.extend_from_slice(key.as_bytes());
            data.extend_from_slice(&base64_of(&padded, false));
            data.push(b' ');
            data.extend_from_slice(&base64_of(&padded, true));
            data.push(b' ');
        }
        data.extend_from_slice(b"https://a?_token=abc&x=1 ");
        data.extend_from_slice(&[0x00, 0xff]);
        let out = redact_bytes(&data, &[key]);
        let lower = out.to_ascii_lowercase();
        for v in variants(key) {
            assert!(find_ci(&out, &v, 0).is_none(), "a shape survived: {:?}", String::from_utf8_lossy(&v));
        }
        assert!(find_ci(&lower, b"abc&", 0).is_none(), "the _token= value survived");
        assert!(out.starts_with(&[0xff, 0x00, 0xfe, 0x80]) && out.ends_with(&[b' ', 0x00, 0xff]), "binary bytes changed");
        assert!(out.windows(3).any(|w| w == [0xc3, 0x28, b' ']));
    }

    #[test]
    fn bytes_without_a_secret_pass_through_whole() {
        let data: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
        assert_eq!(redact_bytes(&data, &["s3cr3t-key-0001"]), data);
        assert_eq!(redact_bytes(&data, &[]), data);
        assert_eq!(redact_bytes(b"abc", &["abc"]), b"abc", "too short to hide");
        assert_eq!(redact_bytes(b"tok_1234 tok_1234_SECRET", &["tok_1234", "tok_1234_SECRET"]), b"[redacted] [redacted]");
    }

    #[test]
    fn base64_matches_the_standard_alphabets() {
        assert_eq!(base64_of(b"api:key", false), b"YXBpOmtleQ");
        assert_eq!(base64_of(&[0xfb, 0xff], false), b"+/8");
        assert_eq!(base64_of(&[0xfb, 0xff], true), b"-_8");
    }

    #[test]
    fn many_token_marks_scrub_in_one_pass() {
        // 4 MiB of `_token=&`: 524288 marks, none with a value. Rescanning
        // every mark from each hit was O(hits × bytes): minutes, not ms.
        let data: Vec<u8> = b"_token=&".iter().copied().cycle().take(4 << 20).collect();
        let started = std::time::Instant::now();
        assert_eq!(redact_url_token_bytes(&data), data, "no value: nothing hidden");
        let text = String::from_utf8(data).unwrap();
        assert_eq!(redact_url_tokens(&text), text);
        // Debug builds on a loaded CI box are slow; the quadratic scan took minutes.
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "took {:?}", started.elapsed());
        // Mixed marks and cases still find the first of each, in order.
        assert_eq!(redact_url_tokens("a?_TOKEN%3Dx&b=_token=y c %5ftoken=z"), "a?_TOKEN%3D[redacted]&b=_token=[redacted] c %5ftoken=[redacted]");
        assert_eq!(redact_url_token_bytes(b"\xff_token=v\xfe&"), b"\xff_token=[redacted]&");
    }
}
