//! The host a TLS client says it wants, read from its first message.
//!
//! A proxy that lets a program reach only named hosts sees `CONNECT
//! host:443` and then an opaque stream. Many hosts share one CDN address, so
//! the address alone does not hold the program to the host it named: its
//! ClientHello's `server_name` (SNI, RFC 6066) says which one it will really
//! talk to. [`read`] reads it from the bytes sent so far, and
//! [`ClientHello::is_for`] holds it to the host the tunnel was opened for.
//! Nothing here reads past the ClientHello, which goes in the clear.

/// The most of a client's first bytes read for its ClientHello: several times
/// the largest real one (post-quantum key shares included).
pub const MOST: usize = 64 << 10;

/// The longest plaintext a TLS record carries (RFC 8446, 5.1).
const RECORD_MOST: usize = 1 << 14;
const HANDSHAKE: u8 = 22;
const CLIENT_HELLO: u8 = 1;
const SERVER_NAME: u16 = 0;
/// `encrypted_client_hello`, and the drafts' `encrypted_server_name`.
const ENCRYPTED: [u16; 2] = [0xfe0d, 0xffce];

/// What a ClientHello says of the host it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientHello {
    /// Its one `host_name`, as sent; none when it sent no `server_name`.
    pub server_name: Option<String>,
    /// Whether it carries an encrypted ClientHello, whose own `server_name`
    /// (the one that counts, where the server can read it) is not seen here.
    pub encrypted: bool,
}

impl ClientHello {
    /// Whether it is for `host` (a name, or an address, which a client never
    /// sends as `server_name`), and why not.
    pub fn is_for(&self, host: &str) -> Result<(), &'static str> {
        if self.encrypted {
            return Err("its real host is encrypted");
        }
        let host = host.strip_suffix('.').unwrap_or(host);
        let address = host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().is_ok();
        match &self.server_name {
            None if address => Ok(()),
            None => Err("it names no host"),
            Some(name) if name.strip_suffix('.').unwrap_or(name).eq_ignore_ascii_case(host) => Ok(()),
            Some(_) => Err("it names another host"),
        }
    }
}

/// The ClientHello `bytes` (all a client sent so far) start with: `None`
/// while there is less than the whole of it, `Err` as soon as they cannot be
/// one, or are more than [`MOST`] without being one.
pub fn read(bytes: &[u8]) -> Result<Option<ClientHello>, &'static str> {
    let mut message: Vec<u8> = Vec::new();
    let mut rest = bytes;
    loop {
        // Each byte checked as it comes: what is no TLS is known by its first.
        if rest.first().is_some_and(|kind| *kind != HANDSHAKE) || rest.get(1).is_some_and(|major| *major != 3) || rest.get(2).is_some_and(|minor| *minor > 4) {
            return Err("it is not a TLS handshake");
        }
        let more = || if bytes.len() >= MOST { Err("its first message is too long") } else { Ok(None) };
        let Some((head, after)) = rest.split_at_checked(5) else { return more() };
        let length = usize::from(u16::from_be_bytes([head[3], head[4]]));
        if length == 0 || length > RECORD_MOST {
            return Err("its first record is malformed");
        }
        message.extend_from_slice(&after[..after.len().min(length)]);
        if message.first().is_some_and(|kind| *kind != CLIENT_HELLO) {
            return Err("its first message is not a ClientHello");
        }
        if let Some(size) = message.get(1..4) {
            let whole = 4 + usize::from(size[0]) * 65536 + usize::from(size[1]) * 256 + usize::from(size[2]);
            if whole > MOST {
                return Err("its first message is too long");
            }
            // Nothing else may share its last record (RFC 8446, 5.1).
            if message.len() > whole {
                return Err("its first message is malformed");
            }
            if message.len() == whole && after.len() >= length {
                return hello(&message[4..]).map(Some).ok_or("its first message is malformed");
            }
        }
        if after.len() < length {
            return more();
        }
        rest = &after[length..];
    }
}

/// Takes `n` bytes off the front of `bytes`.
fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (taken, rest) = bytes.split_at_checked(n)?;
    *bytes = rest;
    Some(taken)
}

fn number(bytes: &mut &[u8]) -> Option<u16> {
    take(bytes, 2).map(|two| u16::from_be_bytes([two[0], two[1]]))
}

/// A vector with a two-byte length before it.
fn vector<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = number(bytes)?;
    take(bytes, usize::from(length))
}

/// A ClientHello's body (RFC 8446, 4.1.2), all of it.
fn hello(mut body: &[u8]) -> Option<ClientHello> {
    take(&mut body, 2 + 32)?; // the version, the random
    let session = take(&mut body, 1)?[0];
    take(&mut body, usize::from(session)).filter(|session| session.len() <= 32)?;
    vector(&mut body).filter(|suites| !suites.is_empty() && suites.len() % 2 == 0)?;
    let compression = take(&mut body, 1)?[0];
    take(&mut body, usize::from(compression)).filter(|methods| !methods.is_empty())?;
    let mut found = ClientHello { server_name: None, encrypted: false };
    if body.is_empty() {
        return Some(found); // no extensions at all (TLS 1.2 and before)
    }
    let mut extensions = vector(&mut body)?;
    if !body.is_empty() {
        return None;
    }
    let mut seen: Vec<u16> = Vec::new();
    while !extensions.is_empty() {
        let kind = number(&mut extensions)?;
        let data = vector(&mut extensions)?;
        // Twice is another reader's other answer.
        if seen.contains(&kind) {
            return None;
        }
        seen.push(kind);
        if kind == SERVER_NAME {
            found.server_name = Some(host_name(data)?);
        }
        found.encrypted |= ENCRYPTED.contains(&kind);
    }
    Some(found)
}

/// The one `host_name` in a `server_name` extension.
fn host_name(mut data: &[u8]) -> Option<String> {
    let mut list = vector(&mut data)?;
    let kind = take(&mut list, 1)?[0];
    let name = vector(&mut list)?;
    let sound = data.is_empty() && list.is_empty() && kind == 0 && (1..=255).contains(&name.len()) && name.iter().all(u8::is_ascii_graphic);
    if !sound {
        return None;
    }
    String::from_utf8(name.to_vec()).ok()
}

/// A ClientHello for tests: the records a client asking for `server_name`
/// sends, with `extensions` (kind and data) after it, `record` bytes in each.
#[doc(hidden)]
pub fn for_tests(server_name: Option<&str>, extensions: &[(u16, Vec<u8>)], record: usize) -> Vec<u8> {
    let sized = |bytes: &[u8]| [&(bytes.len() as u16).to_be_bytes()[..], bytes].concat();
    let mut all: Vec<u8> = Vec::new();
    if let Some(name) = server_name {
        let entry = [&[0u8][..], &sized(name.as_bytes())].concat();
        all.extend([&SERVER_NAME.to_be_bytes()[..], &sized(&sized(&entry))].concat());
    }
    for (kind, data) in extensions {
        all.extend([&kind.to_be_bytes()[..], &sized(data)].concat());
    }
    let mut body = vec![3u8, 3];
    body.extend([7u8; 32]);
    body.push(0);
    body.extend(sized(&[0x13, 0x01]));
    body.extend([1u8, 0]);
    body.extend(sized(&all));
    let mut message = vec![CLIENT_HELLO];
    message.extend(&(body.len() as u32).to_be_bytes()[1..]);
    message.extend(body);
    message.chunks(record.max(1)).flat_map(|part| [&[HANDSHAKE, 3, 1][..], &sized(part)].concat()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: usize = 1 << 14;

    fn named(name: &str) -> ClientHello {
        ClientHello { server_name: Some(name.to_owned()), encrypted: false }
    }

    #[test]
    fn a_hello_is_read_whole_however_it_is_cut() {
        let extra = [(43u16, vec![2, 3, 4]), (51, vec![0; 1300])];
        for record in [WHOLE, 700, 5, 1] {
            let sent = for_tests(Some("api.example.com"), &extra, record);
            assert_eq!(read(&sent), Ok(Some(named("api.example.com"))), "records of {record}");
            // Any part of it is asked for more, never refused or taken.
            for cut in (0..sent.len()).step_by(if record < 10 { 97 } else { 1 }) {
                assert_eq!(read(&sent[..cut]), Ok(None), "{cut} of {} in records of {record}", sent.len());
            }
        }
        // What follows it (early data) is not read.
        let sent = [for_tests(Some("a.example"), &[], WHOLE), b"\x17\x03\x03\x00\x01x".to_vec()].concat();
        assert_eq!(read(&sent), Ok(Some(named("a.example"))));
    }

    #[test]
    fn what_is_no_tls_is_known_by_its_first_bytes() {
        for bytes in [&b"G"[..], b"GET / HTTP/1.1\r\n", b"\x17\x03\x03", b"\x16\x02", b"\x16\x03\x05", b"\x80\x2e\x01", b"\x16\x03\x01\x00\x00", b"\x16\x03\x01\x40\x01", b"\x16\x03\x01\x00\x04\x02"] {
            assert!(read(bytes).is_err(), "{bytes:?}");
        }
        assert_eq!(read(b""), Ok(None));
        assert_eq!(read(b"\x16\x03\x01"), Ok(None));
    }

    #[test]
    fn a_malformed_hello_is_refused() {
        let good = for_tests(Some("a.example"), &[(43, vec![2, 3, 4])], WHOLE);
        // Its server_name twice, empty, of another kind, two in one, and odd bytes.
        let entry = |kind: u8, name: &[u8]| [&[kind][..], &(name.len() as u16).to_be_bytes(), name].concat();
        let list = |entries: &[u8]| [&(entries.len() as u16).to_be_bytes()[..], entries].concat();
        for data in [vec![], list(&[]), list(&entry(1, b"a.example")), list(&entry(0, b"")), list(&[entry(0, b"a.example"), entry(0, b"b.example")].concat()), list(&entry(0, b"a.example\0")), [list(&entry(0, b"a.example")), vec![0]].concat()] {
            assert!(read(&for_tests(None, &[(0, data.clone())], WHOLE)).is_err(), "{data:?}");
        }
        assert!(read(&for_tests(Some("a.example"), &[(0, list(&entry(0, b"b.example")))], WHOLE)).is_err(), "two server_name extensions");
        // More in the record than the message.
        let mut longer = good.clone();
        longer.push(0);
        let length = u16::from_be_bytes([longer[3], longer[4]]) + 1;
        longer[3..5].copy_from_slice(&length.to_be_bytes());
        assert!(read(&longer).is_err());
        // Every byte changed, one at a time: read or refused, never a panic.
        for at in 0..good.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bent = good.clone();
                bent[at] = value;
                let _ = read(&bent);
            }
        }
        // One that says it is longer than any is.
        assert!(read(b"\x16\x03\x01\x40\x00\x01\xff\xff\xff").is_err());
        // And one that never ends.
        let mut endless = for_tests(None, &[(21, vec![0; 60_000]), (22, vec![0; 5_000])], 1);
        endless.truncate(MOST);
        assert!(read(&endless).is_err());
    }

    #[test]
    fn it_is_for_the_host_it_names_alone() {
        let hello = named("API.example.com");
        assert_eq!(hello.is_for("api.example.com"), Ok(()));
        assert_eq!(hello.is_for("api.EXAMPLE.com."), Ok(()));
        for other in ["example.com", "evil.api.example.com", "api.example.com.evil.test", "api.example.co", "1.2.3.4", ""] {
            assert!(hello.is_for(other).is_err(), "{other}");
        }
        let none = read(&for_tests(None, &[(43, vec![2, 3, 4])], WHOLE)).unwrap().unwrap();
        assert!(none.is_for("api.example.com").is_err());
        assert!(none.is_for("127.0.0.1").is_ok() && none.is_for("[::1]").is_ok() && none.is_for("::1").is_ok());
        for encrypted in ENCRYPTED {
            let hidden = read(&for_tests(Some("api.example.com"), &[(encrypted, vec![0; 40])], WHOLE)).unwrap().unwrap();
            assert!(hidden.is_for("api.example.com").is_err());
        }
    }
}
