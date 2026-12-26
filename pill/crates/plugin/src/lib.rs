//! Channel plugins.
//!
//! A channel plugin is a package: a manifest ([`manifest`]) and a program
//! that speaks the channel protocol ([`protocol`]) as JSON-RPC 2.0 over its
//! standard input and output, so it can be written in any language. The
//! [`host`] runs one process per configured channel, gives it only the
//! hosts its approved permissions name ([`proxy`]), passes secrets only at
//! `configure`, checks every webhook before the plugin sees it ([`hooks`]),
//! keeps its health and turns what it receives into messages for the
//! record through a narrow trait ([`book::Book`]). Built-in plugins use
//! exactly this contract.
//!
//! [`pairing`] is the claim of a line by a phrase the member texts to
//! it, shared by the iMessage plugins.
//!
//! [`conformance`] runs a package against a stand-in hub and checks every
//! capability it declares: `pill plugin test <path>`.
//!
//! The specification is `docs/plugins/channel.md`.

pub mod book;
pub mod brief;
pub mod card_text;
mod confine;
pub mod conformance;
pub mod hooks;
pub mod host;
pub mod installer;
pub mod integration;
pub mod manifest;
pub mod pairing;
pub mod protocol;
pub mod proxy;
pub mod rpc;
pub mod runner;
pub mod style;

/// Lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64, with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64, padding optional; whitespace is skipped.
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("not base64".into()),
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// Compares in the same time whatever the bytes.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_there_and_back() {
        for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(base64_decode(&base64_encode(text.as_bytes())).unwrap(), text.as_bytes());
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }
}
