//! The only way out a plugin is given: an HTTP proxy on the host's own
//! loopback (or the plugin's, [`crate::confine`]) that lets it reach the
//! hosts its approved permissions name and refuses every other, saying which
//! it tried.
//!
//! A plugin's environment carries `HTTPS_PROXY`, `HTTP_PROXY` and
//! `ALL_PROXY` set to it (and `NODE_USE_ENV_PROXY=1`, for Node's own
//! fetch). It takes `CONNECT host:port` for TLS and absolute-URI requests
//! for plain HTTP. What a refused attempt was is kept, for the channel's
//! health and for the conformance test.
//!
//! What an approved host is held to:
//! - its name is looked up here, once, every address it gives must be a
//!   public one ([`ip_is_public`]), and the connection goes to those very
//!   addresses: a name that turns to this machine or its network leads
//!   nowhere. This machine's own services are reached only where the
//!   approved list says `localhost` or `127.0.0.1` itself.
//! - ports 443 (`CONNECT`) and 80 (plain HTTP), or one the approved entry
//!   names (`host:8443`).
//! - a tunnel carries TLS to that host alone: its ClientHello is read whole
//!   before anything goes on ([`pill_proto::client_hello`]), so an address
//!   many sites share leads to no other of them. Not so for this machine's
//!   own services, which speak what they like.
//! - a plain request's `Host` is the host it goes to, and its connection
//!   carries that one request.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::client_hello;
use pill_proto::integrations_exec::ip_is_public;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

use crate::manifest::Permissions;

/// The longest request head read.
const HEAD_MOST: usize = 16 << 10;
/// How long a request's head, a name's lookup, a connection and a tunnel's
/// ClientHello may each take.
const WAIT: Duration = Duration::from_secs(15);

/// What was refused: each host once, and how many times in all.
#[derive(Default)]
struct Refusals {
    hosts: Mutex<Vec<String>>,
    times: AtomicU64,
}

impl Refusals {
    fn keep(&self, host: &str) {
        let mut hosts = self.hosts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !hosts.iter().any(|kept| kept == host) {
            hosts.push(host.to_owned());
        }
        self.times.fetch_add(1, Ordering::Release);
    }
}

/// What every connection of one proxy is held to.
struct Rules {
    allowed: Permissions,
    refused: Arc<Refusals>,
    /// A test's own names, and where its connections really go.
    #[cfg(test)]
    test: Option<TestNet>,
}

#[cfg(test)]
struct TestNet {
    names: std::collections::HashMap<String, Vec<IpAddr>>,
    dial: SocketAddr,
}

/// Dropped, it takes no more connections and ends those it has: what a plugin
/// left behind has no way out.
pub struct Proxy {
    pub addr: SocketAddr,
    refused: Arc<Refusals>,
    task: JoinHandle<()>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Proxy {
    pub async fn start(allowed: Permissions) -> Result<Proxy, String> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|err| format!("the proxy: {err}"))?;
        Proxy::on(listener, allowed)
    }

    /// One that listens on `listener`: a plugin's own loopback, where it has
    /// one.
    pub(crate) fn on(listener: std::net::TcpListener, allowed: Permissions) -> Result<Proxy, String> {
        Proxy::with(listener, |refused| Rules {
            allowed,
            refused,
            #[cfg(test)]
            test: None,
        })
    }

    fn with(listener: std::net::TcpListener, rules: impl FnOnce(Arc<Refusals>) -> Rules) -> Result<Proxy, String> {
        let failed = |err: std::io::Error| format!("the proxy: {err}");
        listener.set_nonblocking(true).map_err(failed)?;
        let listener = TcpListener::from_std(listener).map_err(failed)?;
        let addr = listener.local_addr().map_err(failed)?;
        let refused: Arc<Refusals> = Arc::default();
        let rules = Arc::new(rules(refused.clone()));
        let task = tokio::spawn(async move {
            // Its connections are its own: they end when it does.
            let mut open = JoinSet::new();
            loop {
                let accepted = tokio::select! {
                    accepted = listener.accept() => accepted,
                    Some(_) = open.join_next() => continue,
                };
                let Ok((stream, _)) = accepted else {
                    // Out of descriptors, or a connection gone already.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let rules = rules.clone();
                open.spawn(async move {
                    serve(stream, &rules).await;
                });
            }
        });
        Ok(Proxy { addr, refused, task })
    }

    /// The environment a plugin is given to use it.
    pub fn env(&self) -> Vec<(String, String)> {
        env(self.addr)
    }

    /// The hosts it tried and was refused, each once; one refused for its
    /// port alone with that (`api.example.com:22`).
    pub fn refused(&self) -> Vec<String> {
        self.refused.hosts.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// How many times it was refused, a host tried again counted again:
    /// whether one was refused between two looks.
    pub fn refusals(&self) -> u64 {
        self.refused.times.load(Ordering::Acquire)
    }
}

/// The environment that sends a program's requests to the proxy at `addr`.
pub(crate) fn env(addr: SocketAddr) -> Vec<(String, String)> {
    let url = format!("http://{addr}");
    ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
        .into_iter()
        .map(|key| (key.to_owned(), url.clone()))
        .chain([("NO_PROXY".to_owned(), String::new()), ("NODE_USE_ENV_PROXY".to_owned(), "1".to_owned())])
        .collect()
}

/// A request, as its head says it.
#[derive(Debug, PartialEq)]
struct Asked {
    host: String,
    port: u16,
    /// The head a plain request goes on with; none for `CONNECT`.
    plain: Option<Vec<u8>>,
}

/// Why nothing was sent on: the status, and words for the plugin.
struct Refused(&'static str, String);

const BAD: &str = "400 Bad Request";
const FORBIDDEN: &str = "403 Forbidden";
const UNREACHED: &str = "502 Bad Gateway";

/// One connection through the proxy. A host it is refused is kept before the
/// 403 is written: a plugin that answers the moment it reads the 403 never
/// answers ahead of it. `None` is a connection cut short.
async fn serve(mut client: TcpStream, rules: &Rules) -> Option<()> {
    let (head, rest) = tokio::time::timeout(WAIT, read_head(&mut client)).await.ok()??;
    let opened = async {
        let asked = asked(&head, &rules.allowed)?;
        let addresses = rules.addresses(&asked).await?;
        let upstream = rules.dial(&addresses).await?;
        Ok::<_, Refused>((asked, upstream))
    };
    let (asked, mut upstream) = match opened.await {
        Ok(opened) => opened,
        Err(Refused(status, said)) => {
            let _ = client.write_all(format!("HTTP/1.1 {status}\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len()).as_bytes()).await;
            return Some(());
        }
    };
    // What came after the head goes on after it.
    let first = match asked.plain {
        Some(head) => [head, rest].concat(),
        None => {
            client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await.ok()?;
            if rules.allowed.own_machine(&asked.host) {
                rest
            } else {
                match tokio::time::timeout(WAIT, hello_for(&mut client, rest, &asked.host)).await.ok()? {
                    Ok(hello) => hello,
                    Err(named) => {
                        // Told by its end: TLS was already to begin.
                        if let Some(named) = named {
                            rules.refused.keep(&named);
                        }
                        return Some(());
                    }
                }
            }
        }
    };
    upstream.write_all(&first).await.ok()?;
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    Some(())
}

/// A request's head, its blank line with it, and what came after.
async fn read_head(client: &mut TcpStream) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = client.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        let from = head.len().saturating_sub(3);
        head.extend_from_slice(&buf[..n]);
        if let Some(at) = head[from..].windows(4).position(|window| window == b"\r\n\r\n") {
            let rest = head.split_off(from + at + 4);
            return Some((head, rest));
        }
        if head.len() > HEAD_MOST {
            return None;
        }
    }
}

/// What a tunnel's client sent up to the end of its ClientHello (`sent`
/// already here), when that is for `host`; else the other host it names, if
/// it names one.
async fn hello_for(client: &mut TcpStream, mut sent: Vec<u8>, host: &str) -> Result<Vec<u8>, Option<String>> {
    let mut buf = [0u8; 4096];
    loop {
        if let Some(hello) = client_hello::read(&sent).map_err(|_| None)? {
            return match hello.is_for(host) {
                Ok(()) => Ok(sent),
                Err(_) => Err(hello.server_name.filter(|named| !hello.encrypted && !named.eq_ignore_ascii_case(host))),
            };
        }
        match client.read(&mut buf).await {
            Ok(n) if n > 0 => sent.extend_from_slice(&buf[..n]),
            _ => return Err(None),
        }
    }
}

/// A request read from its `head` (its blank line with it): every line ended
/// `\r\n`, its target a host and port, its one `Host` the same. A plain one
/// is written again in origin form, without the hop's own headers.
fn asked(head: &[u8], allowed: &Permissions) -> Result<Asked, Refused> {
    let bad = |why: &str| Refused(BAD, format!("this request is not one the proxy takes: {why}"));
    let text = std::str::from_utf8(head).map_err(|_| bad("its head is not text"))?;
    let mut lines = text.strip_suffix("\r\n\r\n").ok_or_else(|| bad("its head has no end"))?.split("\r\n");
    let first = lines.next().unwrap_or_default();
    if text.replace("\r\n", "").contains(['\r', '\n', '\0']) {
        return Err(bad("a line of its head ends in something else than CRLF"));
    }
    let mut words = first.split(' ');
    let (Some(method), Some(target), Some(version), None) = (words.next(), words.next(), words.next(), words.next()) else {
        return Err(bad("its first line is not a method, an address and a version"));
    };
    if !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(bad("it is not HTTP/1.1"));
    }
    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_host_port(target, 443).ok_or_else(|| bad("CONNECT takes host:port"))?;
        return Ok(Asked { host, port, plain: None });
    }
    let rest = target.strip_prefix("http://").ok_or_else(|| bad("only a whole http:// address is sent on, https:// by CONNECT"))?;
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (host, port) = split_host_port(authority, 80).ok_or_else(|| bad("its address names no host"))?;
    let path = path.split('#').next().unwrap_or_default();
    let slash = if path.starts_with('/') { "" } else { "/" };
    let mut again = format!("{method} {slash}{path} HTTP/1.1\r\n");
    let own = allowed.own_machine(&host);
    let mut named = false;
    for line in lines {
        let (name, value) = line.split_once(':').filter(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic())).ok_or_else(|| bad("a header of it is malformed"))?;
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "host" => {
                let same = split_host_port(value.trim(), 80).is_some_and(|(other, at)| other.eq_ignore_ascii_case(&host) && at == port);
                if named || !same {
                    return Err(bad("its Host is not the host it is sent to"));
                }
                named = true;
            }
            "proxy-connection" | "proxy-authorization" => continue,
            // One request a connection, so what follows on it is never
            // another's: not kept open, nor turned into something else.
            "connection" | "keep-alive" | "upgrade" if !own => continue,
            _ => {}
        }
        again.push_str(line);
        again.push_str("\r\n");
    }
    if !named {
        again.push_str(&format!("Host: {}\r\n", authority.rsplit_once('@').map_or(authority, |(_, after)| after)));
    }
    if !own {
        again.push_str("Connection: close\r\n");
    }
    again.push_str("\r\n");
    Ok(Asked { host, port, plain: Some(again.into_bytes()) })
}

impl Rules {
    /// Where an approved request goes: the addresses its host's name gives,
    /// each one it may be sent to. A host refused is kept.
    async fn addresses(&self, asked: &Asked) -> Result<Vec<SocketAddr>, Refused> {
        let Asked { host, port, plain } = asked;
        let refuse = |kept: &str, said: String| {
            self.refused.keep(kept);
            Err(Refused(FORBIDDEN, said))
        };
        if !self.allowed.allows(host) {
            return refuse(host, format!("{host} is not among the hosts this plugin may reach"));
        }
        // An opaque tunnel to 80 would carry what a plain request is held to.
        let own = self.allowed.own_machine(host);
        if !self.allowed.allows_port(host, *port) || (plain.is_none() && *port == 80 && !own) {
            return refuse(&format!("{host}:{port}"), format!("port {port} of {host} is not one this plugin may reach: its permissions.network would name {host}:{port}"));
        }
        let found = match tokio::time::timeout(WAIT, self.lookup(host, *port)).await {
            Ok(Ok(found)) if !found.is_empty() => found,
            _ => return Err(Refused(UNREACHED, format!("{host} has no address"))),
        };
        // This machine's own by its own name, and any other host by a public
        // address: a name is not trusted with where it leads.
        let fine = |ip: IpAddr| if own { ip.is_loopback() } else { ip_is_public(ip) };
        if let Some(other) = found.iter().find(|address| !fine(address.ip())) {
            return refuse(host, format!("{host} is at {}, on this machine or a private network, where no plugin is let", other.ip()));
        }
        Ok(found)
    }

    async fn lookup(&self, host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        #[cfg(test)]
        if let Some(ips) = self.test.as_ref().and_then(|test| test.names.get(host)) {
            return Ok(ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect());
        }
        Ok(tokio::net::lookup_host((host, port)).await?.collect())
    }

    /// A connection to the first of `addresses` that answers: never the name
    /// asked again.
    async fn dial(&self, addresses: &[SocketAddr]) -> Result<TcpStream, Refused> {
        let attempt = async {
            for address in addresses {
                #[cfg(test)]
                let address = &self.test.as_ref().map_or(*address, |test| test.dial);
                if let Ok(stream) = TcpStream::connect(address).await {
                    return Some(stream);
                }
            }
            None
        };
        tokio::time::timeout(WAIT, attempt).await.ok().flatten().ok_or_else(|| Refused(UNREACHED, "the host could not be reached".into()))
    }
}

fn split_host_port(authority: &str, default: u16) -> Option<(String, u16)> {
    let authority = authority.rsplit_once('@').map_or(authority, |(_, after)| after);
    if authority.is_empty() || authority.starts_with(':') {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = after.strip_prefix(':').map_or(Some(default), |port| port.parse().ok())?;
        return Some((host.to_owned(), port));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => Some((host.to_owned(), port.parse().ok()?)),
        None => Some((authority.to_owned(), default)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_ports_are_read_from_either_form() {
        assert_eq!(split_host_port("api.example.com:443", 80), Some(("api.example.com".into(), 443)));
        assert_eq!(split_host_port("api.example.com", 80), Some(("api.example.com".into(), 80)));
        assert_eq!(split_host_port("[::1]:8080", 80), Some(("::1".into(), 8080)));
        assert_eq!(split_host_port("someone@api.example.com", 80), Some(("api.example.com".into(), 80)));
    }

    #[tokio::test]
    async fn a_refused_host_is_kept_before_its_403_is_read() {
        let proxy = Proxy::start(Permissions::default()).await.unwrap();
        for n in 1..=50_u64 {
            let mut plugin = TcpStream::connect(proxy.addr).await.unwrap();
            plugin.write_all(b"GET http://blocked.example:81/me HTTP/1.1\r\n\r\n").await.unwrap();
            let mut first = [0u8; 12];
            plugin.read_exact(&mut first).await.unwrap();
            assert_eq!(&first, b"HTTP/1.1 403");
            // Each host once, each refusal counted.
            assert_eq!((proxy.refused(), proxy.refusals()), (vec!["blocked.example".to_owned()], n));
        }
    }

    /// What a plugin left running has no tunnel once its proxy is gone.
    #[tokio::test]
    async fn its_tunnels_end_with_it() {
        let (addr, _seen) = far_end().await;
        let proxy = Proxy::start(Permissions { network: vec!["127.0.0.1".into()], ..Permissions::default() }).await.unwrap();
        let (mut tunnel, said) = ask(&proxy, format!("CONNECT {addr} HTTP/1.1\r\n\r\n").as_bytes()).await;
        assert!(said.starts_with("HTTP/1.1 200"), "{said}");
        tunnel.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 16];
        assert_eq!(tunnel.read(&mut buf).await.unwrap(), 2, "it is open");
        drop(proxy);
        let ended = tokio::time::timeout(Duration::from_secs(10), tunnel.read(&mut buf)).await.expect("it ends");
        assert!(matches!(ended, Ok(0) | Err(_)), "{ended:?}");
    }

    const PUBLIC: &str = "93.184.216.34";

    /// A proxy whose names are `names`, every connection of it going to
    /// `dial`.
    fn proxy(network: &[&str], names: &[(&str, &[&str])], dial: SocketAddr) -> Proxy {
        let allowed = Permissions { network: network.iter().map(|host| (*host).to_owned()).collect(), ..Permissions::default() };
        let names = names.iter().map(|(name, ips)| ((*name).to_owned(), ips.iter().map(|ip| ip.parse().unwrap()).collect())).collect();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        Proxy::with(listener, |refused| Rules { allowed, refused, test: Some(TestNet { names, dial }) }).unwrap()
    }

    /// A far end that keeps all it is sent, by connection, and answers `ok`.
    async fn far_end() -> (SocketAddr, Arc<Mutex<Vec<Vec<u8>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let kept = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let kept = kept.clone();
                let at = {
                    let mut kept = kept.lock().unwrap();
                    kept.push(Vec::new());
                    kept.len() - 1
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = stream.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        kept.lock().unwrap()[at].extend_from_slice(&buf[..n]);
                        let _ = stream.write_all(b"ok").await;
                    }
                });
            }
        });
        (addr, seen)
    }

    /// Sends `request` and gives back what comes within a moment.
    async fn ask(proxy: &Proxy, request: &[u8]) -> (TcpStream, String) {
        let mut stream = TcpStream::connect(proxy.addr).await.unwrap();
        stream.write_all(request).await.unwrap();
        let mut buf = vec![0u8; 4096];
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buf)).await.expect("an answer or an end").unwrap_or(0);
        (stream, String::from_utf8_lossy(&buf[..n]).into_owned())
    }

    fn allowed(network: &[&str]) -> Permissions {
        Permissions { network: network.iter().map(|host| (*host).to_owned()).collect(), ..Permissions::default() }
    }

    /// H-6: an approved name that leads to this machine, its network or a
    /// cloud's metadata is refused, one such address among public ones too.
    #[tokio::test]
    async fn a_name_is_not_trusted_with_where_it_leads() {
        let (far, seen) = far_end().await;
        let bad: [&[&str]; 7] = [&["127.0.0.1"], &["10.0.0.7"], &["169.254.169.254"], &["::1"], &["::ffff:127.0.0.1"], &[PUBLIC, "192.168.1.1"], &["100.64.0.1"]];
        for ips in bad {
            let proxy = proxy(&["rebound.example.com"], &[("rebound.example.com", ips)], far);
            for request in ["CONNECT rebound.example.com:443 HTTP/1.1\r\n\r\n", "GET http://rebound.example.com/ HTTP/1.1\r\n\r\n"] {
                let (_, said) = ask(&proxy, request.as_bytes()).await;
                assert!(said.starts_with("HTTP/1.1 403"), "{ips:?} {request}: {said}");
            }
            assert_eq!(proxy.refused(), ["rebound.example.com"]);
        }
        // A private address itself, approved or not.
        let by_address = proxy(&["10.0.0.7", "127.0.0.1"], &[], far);
        assert!(ask(&by_address, b"GET http://10.0.0.7/ HTTP/1.1\r\n\r\n").await.1.starts_with("HTTP/1.1 403"));
        assert!(ask(&by_address, b"GET http://localhost/ HTTP/1.1\r\n\r\n").await.1.starts_with("HTTP/1.1 403"), "approved by another name");
        assert!(seen.lock().unwrap().is_empty(), "nothing was dialled");
    }

    #[tokio::test]
    async fn only_the_ports_approved_are_reached() {
        let (far, seen) = far_end().await;
        let proxy = proxy(&["api.example.com", "matrix.example.com:8448"], &[("api.example.com", &[PUBLIC]), ("matrix.example.com", &[PUBLIC])], far);
        for (target, plain) in [("api.example.com:22", false), ("api.example.com:80", false), ("api.example.com:8443", false), ("api.example.com:6379", true), ("matrix.example.com:443", false), ("matrix.example.com:80", true)] {
            let request = if plain { format!("GET http://{target}/ HTTP/1.1\r\n\r\n") } else { format!("CONNECT {target} HTTP/1.1\r\n\r\n") };
            let (_, said) = ask(&proxy, request.as_bytes()).await;
            assert!(said.starts_with("HTTP/1.1 403") && said.contains("port"), "{request}: {said}");
            assert!(proxy.refused().contains(&target.to_owned()), "{:?}", proxy.refused());
        }
        assert!(seen.lock().unwrap().is_empty());
        for fine in ["CONNECT api.example.com:443 HTTP/1.1\r\n\r\n", "CONNECT matrix.example.com:8448 HTTP/1.1\r\n\r\n", "GET http://matrix.example.com:8448/ HTTP/1.1\r\n\r\n"] {
            let (_, said) = ask(&proxy, fine.as_bytes()).await;
            assert!(said.starts_with("HTTP/1.1 200") || said == "ok", "{fine}: {said}");
        }
    }

    /// H-6: a tunnel carries TLS to the host it was opened for alone.
    #[tokio::test]
    async fn a_tunnel_goes_to_the_host_its_tls_names_alone() {
        let (far, seen) = far_end().await;
        let proxy = proxy(&["api.example.com", "127.0.0.1"], &[("api.example.com", &[PUBLIC])], far);
        let whole = 1 << 14;
        let connect = b"CONNECT api.example.com:443 HTTP/1.1\r\n\r\n";
        for (what, sent) in [
            ("another host", client_hello::for_tests(Some("evil.example.net"), &[], whole)),
            ("no host", client_hello::for_tests(None, &[], whole)),
            ("a hidden host", client_hello::for_tests(Some("api.example.com"), &[(0xfe0d, vec![0; 32])], whole)),
            ("no TLS", b"GET / HTTP/1.1\r\nHost: evil.example.net\r\n\r\n".to_vec()),
        ] {
            // Sent after the 200, and with the CONNECT itself.
            for together in [false, true] {
                let request = if together { [&connect[..], &sent].concat() } else { connect.to_vec() };
                let (mut stream, said) = ask(&proxy, &request).await;
                assert!(said.starts_with("HTTP/1.1 200"), "{what}: {said}");
                if !together {
                    stream.write_all(&sent).await.unwrap();
                }
                let mut byte = [0u8; 1];
                let ended = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte)).await.expect("it ends at once");
                assert!(matches!(ended, Ok(0) | Err(_)), "{what}: {ended:?}");
            }
        }
        assert!(seen.lock().unwrap().iter().all(Vec::is_empty), "not one byte went on");
        assert_eq!(proxy.refused(), ["evil.example.net"], "the host it named is told");
        let hello = client_hello::for_tests(Some("api.example.com"), &[], whole);
        let (mut stream, _) = ask(&proxy, connect).await;
        stream.write_all(&hello).await.unwrap();
        let mut two = [0u8; 2];
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut two)).await.unwrap().unwrap();
        assert_eq!(&two, b"ok");
        assert!(seen.lock().unwrap().contains(&hello));
        // This machine's own service, approved by its address, speaks what
        // it likes on the port it has.
        let (mut stream, said) = ask(&proxy, format!("CONNECT 127.0.0.1:{} HTTP/1.1\r\n\r\n", far.port()).as_bytes()).await;
        assert!(said.starts_with("HTTP/1.1 200"), "{said}");
        stream.write_all(b"hello").await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut two)).await.unwrap().unwrap();
        assert_eq!(&two, b"ok");
    }

    #[tokio::test]
    async fn a_plain_request_goes_on_for_its_own_host_and_alone() {
        let (far, seen) = far_end().await;
        let proxy = proxy(&["api.example.com"], &[("api.example.com", &[PUBLIC])], far);
        let (_, said) = ask(&proxy, b"POST http://api.example.com/v1?q=1 HTTP/1.1\r\nHost: API.example.com\r\nConnection: keep-alive\r\nProxy-Authorization: x\r\nX-Kept: yes\r\nContent-Length: 2\r\n\r\nhi").await;
        assert_eq!(said, "ok");
        assert_eq!(String::from_utf8_lossy(&seen.lock().unwrap()[0]), "POST /v1?q=1 HTTP/1.1\r\nHost: API.example.com\r\nX-Kept: yes\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi");
    }

    /// H-6: a head with lines ended by a bare LF (which once ended the task
    /// in a panic) and every other one not to be read one way alone.
    #[test]
    fn a_head_is_read_strictly() {
        let allowed = allowed(&["api.example.com", "127.0.0.1"]);
        for bad in [
            "GET http://api.example.com/\n\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\nHost: evil.example.net\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\r\nX: a\nHost: evil.example.net\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\r\nX: a\rb\r\n\r\n",
            "\n\r\n\r\n",
            "\r\n\r\n",
            "GET\r\n\r\n",
            "GET  http://api.example.com/ HTTP/1.1\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1 x\r\n\r\n",
            "GET http://api.example.com/ HTTP/2\r\n\r\n",
            "GET http:// HTTP/1.1\r\n\r\n",
            "GET http://:80/ HTTP/1.1\r\n\r\n",
            "GET https://api.example.com/ HTTP/1.1\r\n\r\n",
            "GET /local HTTP/1.1\r\nHost: api.example.com\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\r\nHost: evil.example.net\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\r\nHost: api.example.com:81\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\r\nHost: api.example.com\r\nHost: evil.example.net\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\r\nHost : evil.example.net\r\n\r\n",
            "GET http://api.example.com/ HTTP/1.1\r\n folded\r\n\r\n",
            "CONNECT api.example.com:99999 HTTP/1.1\r\n\r\n",
            "CONNECT :443 HTTP/1.1\r\n\r\n",
        ] {
            assert!(asked(bad.as_bytes(), &allowed).is_err(), "{bad:?}");
        }
        assert!(asked(b"GET http://api.example.com/ HTTP/1.1\r\nX: \xff\r\n\r\n", &allowed).is_err());
        let plain = |head: &str| String::from_utf8(asked(head.as_bytes(), &allowed).ok().unwrap().plain.unwrap()).unwrap();
        assert_eq!(plain("GET http://api.example.com HTTP/1.1\r\n\r\n"), "GET / HTTP/1.1\r\nHost: api.example.com\r\nConnection: close\r\n\r\n");
        assert_eq!(plain("GET http://api.example.com?q=/x#y HTTP/1.0\r\n\r\n"), "GET /?q=/x HTTP/1.1\r\nHost: api.example.com\r\nConnection: close\r\n\r\n");
        // This machine's own keeps its connection.
        assert_eq!(plain("GET http://127.0.0.1:8080/a HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: keep-alive\r\n\r\n"), "GET /a HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: keep-alive\r\n\r\n");
    }
}
