//! SMTP's turn to TLS (RFC 3207), as a proxied run's tunnel lets it through
//! on a port its manifest declares `smtp_starttls`
//! ([`super::EgressPortSecurity::SmtpStarttls`]): the server speaks first
//! and both sides speak in the clear, so a tunnel that wants a TLS record at
//! once would never start, and one that waits for none would carry a
//! password or a message in the clear.
//!
//! The exchange is held step by step, each side's words checked before the
//! other is sent any of them:
//!
//! 1. the server's `220` greeting;
//! 2. the client's `EHLO`, naming a plain host or an address in brackets;
//! 3. the server's `250` answer, which must offer `STARTTLS`;
//! 4. the client's `STARTTLS`, no argument;
//! 5. the server's `220`, one line.
//!
//! What the client says next is held to a ClientHello for the tunnel's own
//! host ([`super::hello_for`]), as on any other port: the exchange names no
//! host the proxy could check, the TLS behind it does. Anything else ends the
//! tunnel with nothing of it sent on: another command (`AUTH`, `MAIL`, `HELO`, a second `EHLO`), one
//! sent with or behind another (pipelined), a server that offers no
//! `STARTTLS` or says more than was asked, a line too long or not ended by
//! `CRLF`, or a step that takes too long.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The longest command line, its `CRLF` included (RFC 5321 4.5.3.1.4).
const COMMAND_MOST: usize = 512;
/// The longest answer of the server's, and the most lines in one.
const REPLY_MOST: usize = 8 * 1024;
const REPLY_LINES_MOST: usize = 64;

/// Why the exchange was ended: names nothing either side said.
type Ended = &'static str;

/// A side did not take its step in its time, or the whole exchange its own.
const TOO_LONG: Ended = "a side took too long";

/// The whole exchange, and the ClientHello for `host` the client sends after
/// it (with what came along behind it; not sent on: the caller's to). All of
/// it within `total`, each step within `wait` but the server's greeting,
/// which may take what `total` leaves (RFC 5321 4.5.3.2.1 asks for patience
/// there). `Err`, and nothing more may be sent either way.
pub(super) async fn turn<C, S>(client: &mut C, server: &mut S, host: &str, wait: Duration, total: Duration) -> Result<Vec<u8>, Ended>
where
    C: AsyncRead + AsyncWrite + Unpin,
    S: AsyncRead + AsyncWrite + Unpin,
{
    tokio::time::timeout(total, exchange(client, server, host, wait, total)).await.unwrap_or(Err(TOO_LONG))
}

async fn exchange<C, S>(client: &mut C, server: &mut S, host: &str, wait: Duration, greeted: Duration) -> Result<Vec<u8>, Ended>
where
    C: AsyncRead + AsyncWrite + Unpin,
    S: AsyncRead + AsyncWrite + Unpin,
{
    let greeting = reply(server, b"220", REPLY_LINES_MOST, greeted).await?;
    send(client, &greeting, wait).await?;

    let hello = command(client, wait).await?;
    if !is_ehlo(&hello) {
        return Err("the client's first command was not one plain EHLO");
    }
    send(server, &hello, wait).await?;

    let offer = reply(server, b"250", REPLY_LINES_MOST, wait).await?;
    if !offers_starttls(&offer) {
        return Err("the server offers no STARTTLS");
    }
    send(client, &offer, wait).await?;

    if !command(client, wait).await?.eq_ignore_ascii_case(b"STARTTLS\r\n") {
        return Err("the client's second command was not STARTTLS alone");
    }
    send(server, b"STARTTLS\r\n", wait).await?;

    let ready = reply(server, b"220", 1, wait).await?;
    send(client, &ready, wait).await?;

    match tokio::time::timeout(wait, super::hello_for(client, host)).await {
        Ok(hello) => hello.ok_or("the client began no TLS for the tunnel's host"),
        Err(_) => Err(TOO_LONG),
    }
}

async fn send<W: AsyncWrite + Unpin>(to: &mut W, bytes: &[u8], wait: Duration) -> Result<(), Ended> {
    let sent = async {
        to.write_all(bytes).await?;
        to.flush().await
    };
    match tokio::time::timeout(wait, sent).await {
        Ok(Ok(())) => Ok(()),
        _ => Err("a side stopped reading"),
    }
}

/// What `from` sends until `whole` says it is one whole message, at most
/// `most` bytes of it, all within `wait`.
async fn read_until<R: AsyncRead + Unpin>(from: &mut R, most: usize, wait: Duration, whole: impl Fn(&[u8]) -> Result<bool, Ended>) -> Result<Vec<u8>, Ended> {
    let reading = async {
        let mut got = Vec::new();
        let mut chunk = [0u8; COMMAND_MOST];
        loop {
            match from.read(&mut chunk).await {
                Ok(0) | Err(_) => return Err("a side left before TLS"),
                Ok(read) => got.extend_from_slice(&chunk[..read]),
            }
            if got.len() > most {
                return Err("a side said more than the exchange takes");
            }
            if whole(&got)? {
                return Ok(got);
            }
        }
    };
    tokio::time::timeout(wait, reading).await.unwrap_or(Err(TOO_LONG))
}

/// One line the client sent, its `CRLF` included, with nothing after it.
async fn command<R: AsyncRead + Unpin>(client: &mut R, wait: Duration) -> Result<Vec<u8>, Ended> {
    read_until(client, COMMAND_MOST, wait, |got| {
        let Some(end) = got.iter().position(|b| *b == b'\n') else {
            // No command, and it would only be waited out: a TLS handshake
            // begun too soon.
            return if got.iter().any(|b| b.is_ascii_control() && !matches!(b, b'\r' | b'\t')) { Err("the client sent no command") } else { Ok(false) };
        };
        if end + 1 != got.len() {
            return Err("the client sent more behind its command");
        }
        line_text(got).map(|_| true)
    })
    .await
}

/// One whole answer of the server's, every line of it `code`'s, at most
/// `lines_most` of them, with nothing after it.
async fn reply<R: AsyncRead + Unpin>(server: &mut R, code: &[u8; 3], lines_most: usize, wait: Duration) -> Result<Vec<u8>, Ended> {
    read_until(server, REPLY_MOST, wait, |got| {
        let mut said = 0;
        for (at, line) in got.split_inclusive(|b| *b == b'\n').enumerate() {
            said += line.len();
            if !line.ends_with(b"\n") {
                return Ok(false);
            }
            if at >= lines_most {
                return Err("the server's answer has too many lines");
            }
            let Some(rest) = line_text(line)?.strip_prefix(code) else { return Err("the server's answer is not the one the exchange takes") };
            match rest.first() {
                Some(b'-') => {}
                None | Some(b' ') if said == got.len() => return Ok(true),
                None | Some(b' ') => return Err("the server sent more behind its answer"),
                Some(_) => return Err("the server's answer is not SMTP's"),
            }
        }
        Ok(false)
    })
    .await
}

/// A line's text without its `CRLF`: refused without one, or holding any
/// other control character but a tab.
fn line_text(line: &[u8]) -> Result<&[u8], Ended> {
    let text = line.strip_suffix(b"\r\n").ok_or("a line does not end in CRLF")?;
    if text.iter().any(|b| b.is_ascii_control() && *b != b'\t') {
        return Err("a line holds a control character");
    }
    Ok(text)
}

/// `EHLO`, one space, and a host's plain name or an address in brackets
/// (`[127.0.0.1]`, `[IPv6:::1]`).
fn is_ehlo(line: &[u8]) -> bool {
    let Some(line) = line.strip_suffix(b"\r\n").and_then(|line| std::str::from_utf8(line).ok()) else { return false };
    let Some((verb, name)) = line.split_once(' ') else { return false };
    if !verb.eq_ignore_ascii_case("EHLO") {
        return false;
    }
    if let Some(address) = name.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        return match address.split_at_checked(5) {
            Some((tag, v6)) if tag.eq_ignore_ascii_case("IPv6:") => v6.parse::<std::net::Ipv6Addr>().is_ok(),
            _ => address.parse::<std::net::Ipv4Addr>().is_ok(),
        };
    }
    name.len() <= 255 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Whether an `EHLO`'s answer names `STARTTLS` among its extensions (every
/// line but the first, which greets).
fn offers_starttls(reply: &[u8]) -> bool {
    reply.split_inclusive(|b| *b == b'\n').skip(1).filter_map(|line| line.get(4..)?.strip_suffix(b"\r\n")).any(|word| word.eq_ignore_ascii_case(b"STARTTLS"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ehlo_names_one_plain_host_or_address() {
        for good in ["EHLO [127.0.0.1]", "ehlo mail.example.com", "EHLO localhost", "EHLO my_laptop-1", "EHLO [IPv6:::1]", "EHLO [ipv6:2001:db8::1]"] {
            assert!(is_ehlo(format!("{good}\r\n").as_bytes()), "{good}");
        }
        for bad in ["HELO a.example.com", "EHLO", "EHLO ", "EHLO  a", "EHLO a b", "EHLO a ", "EHLO [a]", "EHLO []", "EHLO [127.0.0.1", "EHLO -a", "EHLO a@b", "EHLO a;b", "EHLO dXNlcg==", "EHLO \u{e9}", "AUTH PLAIN AGEAYg==", "EHLOa.example.com"] {
            assert!(!is_ehlo(format!("{bad}\r\n").as_bytes()), "{bad}");
        }
        assert!(!is_ehlo(format!("EHLO {}\r\n", "a".repeat(256)).as_bytes()));
        assert!(!is_ehlo(b"EHLO a"), "no CRLF");
    }

    #[test]
    fn starttls_is_offered_on_a_line_of_its_own_after_the_greeting() {
        for offer in ["250-mx.example.com\r\n250-SIZE 1\r\n250 STARTTLS\r\n", "250-mx\r\n250-starttls\r\n250 HELP\r\n"] {
            assert!(offers_starttls(offer.as_bytes()), "{offer}");
        }
        for none in ["250 mx.example.com\r\n", "250 STARTTLS\r\n", "250-STARTTLS\r\n250 SIZE 1\r\n", "250-mx\r\n250 XSTARTTLS\r\n", "250-mx\r\n250 AUTH STARTTLS\r\n", "250-mx\r\n250\r\n", "250-mx\r\n250 STARTTLS \r\n", "250-mx\r\n250-STARTTLS \t\r\n250 HELP\r\n", "250-mx\r\n250 STARTTLS\n"] {
            assert!(!offers_starttls(none.as_bytes()), "{none}");
        }
    }

    const WAIT: Duration = Duration::from_secs(10);
    const TOTAL: Duration = Duration::from_secs(30);
    const GREETS: (u64, &[u8]) = (1, b"220 hi\r\n");
    const HOST: &str = "mx.example.com";

    fn hello() -> Vec<u8> {
        pill_proto::client_hello::for_tests(Some(HOST), &[], 1 << 14)
    }

    /// An exchange in paused time: what each side says and the second it
    /// says it at. How it ended and when, and what each side was sent.
    async fn turned(server: &[(u64, &[u8])], client: &[(u64, &[u8])]) -> (Result<Vec<u8>, Ended>, u64, String, String) {
        async fn speaks(mut end: tokio::io::DuplexStream, words: Vec<(u64, Vec<u8>)>) -> String {
            let began = tokio::time::Instant::now();
            for (at, word) in words {
                tokio::time::sleep_until(began + Duration::from_secs(at)).await;
                let _ = end.write_all(&word).await;
            }
            let mut got = Vec::new();
            let _ = end.read_to_end(&mut got).await;
            String::from_utf8(got).unwrap()
        }
        let owned = |words: &[(u64, &[u8])]| words.iter().map(|(at, word)| (*at, word.to_vec())).collect::<Vec<_>>();
        let (mut to_client, client_end) = tokio::io::duplex(64 * 1024);
        let (mut to_server, server_end) = tokio::io::duplex(64 * 1024);
        let began = tokio::time::Instant::now();
        let client = tokio::spawn(speaks(client_end, owned(client)));
        let server = tokio::spawn(speaks(server_end, owned(server)));
        let done = turn(&mut to_client, &mut to_server, HOST, WAIT, TOTAL).await;
        let took = began.elapsed().as_secs();
        drop((to_client, to_server));
        (done, took, client.await.unwrap(), server.await.unwrap())
    }

    /// A side that says nothing, one that drips its line, and one that never
    /// ends its answer are given up on; nothing is sent on.
    #[tokio::test(start_paused = true)]
    async fn a_slow_or_endless_side_is_given_up_on() {
        let nothing = |why, took| (Err(why), took, String::new(), String::new());
        assert_eq!(turned(&[], &[]).await, nothing(TOO_LONG, 30));
        // A byte every four seconds never makes a step any longer.
        let drip: Vec<(u64, &[u8])> = b"220 slow.example.com\r\n".chunks(1).enumerate().map(|(n, byte)| (4 * n as u64, byte)).collect();
        assert_eq!(turned(&drip, &[]).await, nothing(TOO_LONG, 30));
        let long = [b"220 ".to_vec(), vec![b'a'; REPLY_MOST]].concat();
        assert_eq!(turned(&[(0, &long)], &[]).await, nothing("a side said more than the exchange takes", 0));
        let many = b"220-hello\r\n".repeat(REPLY_LINES_MOST + 1);
        assert_eq!(turned(&[(0, &many)], &[]).await, nothing("the server's answer has too many lines", 0));
        let command = [b"EHLO ".to_vec(), vec![b'a'; COMMAND_MOST]].concat();
        let (done, _, _, sent) = turned(&[GREETS], &[(2, &command)]).await;
        assert_eq!((done, sent), (Err("a side said more than the exchange takes"), String::new()));
        // A handshake begun at once is no command: ended, never waited out.
        let (done, took, _, sent) = turned(&[GREETS], &[(2, b"\x16\x03\x01\x00\xfa\x01")]).await;
        assert_eq!((done, took, sent), (Err("the client sent no command"), 2, String::new()));
    }

    /// A server that waits before it greets is waited for, as far as the
    /// whole exchange's time goes; every later step has its own, shorter one.
    #[tokio::test(start_paused = true)]
    async fn a_server_slow_to_greet_is_waited_for_and_no_later_step_is() {
        let offer: &[u8] = b"250-mx\r\n250 STARTTLS\r\n";
        let hello = hello();
        let slow = turned(&[(25, b"220 hi\r\n"), (27, offer), (28, b"220 go\r\n")], &[(26, b"EHLO a\r\n"), (27, b"STARTTLS\r\n"), (29, &hello)]).await;
        assert_eq!(slow, (Ok(hello.clone()), 29, "220 hi\r\n250-mx\r\n250 STARTTLS\r\n220 go\r\n".into(), "EHLO a\r\nSTARTTLS\r\n".into()));
        let (done, took, ..) = turned(&[(31, b"220 hi\r\n")], &[]).await;
        assert_eq!((done, took), (Err(TOO_LONG), 30));
        // Greeted at 1: an EHLO, an offer, a STARTTLS, an answer or a
        // handshake more than ten seconds after the step before it.
        let steps: [(u64, bool, &[u8]); 5] = [(2, true, b"EHLO a\r\n"), (3, false, offer), (4, true, b"STARTTLS\r\n"), (5, false, b"220 go\r\n"), (6, true, &hello)];
        for late in 0..steps.len() {
            let said = |by_client: bool| steps.iter().enumerate().filter(|(_, step)| step.1 == by_client).map(|(n, step)| (step.0 + if n >= late { 10 } else { 0 }, step.2)).collect::<Vec<_>>();
            let server: Vec<(u64, &[u8])> = std::iter::once(GREETS).chain(said(false)).collect();
            let (done, took, ..) = turned(&server, &said(true)).await;
            assert_eq!((done, took), (Err(TOO_LONG), steps[late].0 - 1 + 10), "step {late}");
        }
    }

    /// Sides that each take their step just in time hold a connection no
    /// longer than the whole exchange may take, the handshake's first bytes
    /// included.
    #[tokio::test(start_paused = true)]
    async fn the_whole_exchange_has_one_time_however_its_steps_share_it() {
        let offer: &[u8] = b"250-mx\r\n250 STARTTLS\r\n";
        let (done, took, _, sent) = turned(&[(9, b"220 hi\r\n"), (25, offer), (33, b"220 go\r\n")], &[(17, b"EHLO a\r\n"), (29, b"STARTTLS\r\n")]).await;
        assert_eq!((done, took, sent.as_str()), (Err(TOO_LONG), 30, "EHLO a\r\nSTARTTLS\r\n"));
        // The ClientHello included, one begun in time and left unfinished too.
        let hello = hello();
        for last in [(31, &hello[..]), (29, &hello[..40])] {
            let (done, took, heard, _) = turned(&[GREETS, (17, offer), (28, b"220 go\r\n")], &[(9, b"EHLO a\r\n"), (22, b"STARTTLS\r\n"), last]).await;
            assert_eq!((done, took, heard.ends_with("220 go\r\n")), (Err(TOO_LONG), 30, true));
        }
    }

    /// The ClientHello after the exchange is for the tunnel's host or the
    /// tunnel ends; the server is sent none of it.
    #[tokio::test(start_paused = true)]
    async fn the_hello_after_the_exchange_is_for_the_tunnels_host() {
        use pill_proto::client_hello::for_tests;
        let whole = 1 << 14;
        for bad in [for_tests(Some("evil.example.net"), &[], whole), for_tests(None, &[(43, vec![2, 3, 4])], whole), for_tests(Some(HOST), &[(0xfe0d, vec![0; 64])], whole), b"\x16\x03\x01AUTH PLAIN x\r\n".to_vec(), b"AUTH PLAIN x\r\n".to_vec()] {
            let (done, took, _, sent) = turned(&[GREETS, (3, b"250-mx\r\n250 STARTTLS\r\n"), (5, b"220 go\r\n")], &[(2, b"EHLO a\r\n"), (4, b"STARTTLS\r\n"), (6, &bad)]).await;
            assert_eq!((done, took, sent.as_str()), (Err("the client began no TLS for the tunnel's host"), 6, "EHLO a\r\nSTARTTLS\r\n"), "{:?}", String::from_utf8_lossy(&bad));
        }
    }
}
