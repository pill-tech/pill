//! `#17089`'s negative security tests: the proxy's SSRF and rebinding
//! refusals, offline; the seccomp filter and the Landlock and Seatbelt
//! rules as written; and, where the machine can hold them, live runs whose
//! every connection but the proxy's, and every program but their own, is
//! refused by the OS.

use super::*;
use EgressPortSecurity::{SmtpStarttls, Tls};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PUBLIC: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(93, 184, 216, 34));

fn hosts(list: &[&str]) -> Vec<String> {
    list.iter().map(|h| (*h).to_owned()).collect()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-egress-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// A new folder beside this test program, as an install is: never a
/// temporary one, from which no helper runs.
#[cfg(unix)]
fn beside(name: &str) -> PathBuf {
    let dir = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap().parent().unwrap().join(format!("pill-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The real `pill-printenv`: the one Cargo built beside these tests' folder
/// (`CARGO_BIN_EXE_pill-printenv`, which a library's own tests are not
/// told), else, where only the library's tests were built, its one source
/// file compiled now.
#[cfg(unix)]
fn pill_printenv() -> PathBuf {
    static BUILT: std::sync::LazyLock<PathBuf> = std::sync::LazyLock::new(|| {
        // Cargo leaves it in `target/<profile>`, some folders above this test
        // program (how many is Cargo's to change).
        let exe = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        if let Some(built) = exe.ancestors().skip(2).take(5).map(|dir| dir.join("pill-printenv")).find(|built| built.is_file()) {
            return built;
        }
        let made = exe.parent().unwrap().join(format!("pill-built-{}", std::process::id())).join("pill-printenv");
        std::fs::create_dir_all(made.parent().unwrap()).unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let done = std::process::Command::new(rustc).args(["--edition", "2024", concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/pill-printenv.rs"), "-o"]).arg(&made).status().expect("rustc, or `cargo build --bin pill-printenv` first");
        assert!(done.success(), "pill-printenv was not built: {done}");
        made
    });
    BUILT.clone()
}

/// A test network: `rebind.example.com` answers a public address once and
/// this machine after; `mixed.example.com` both at once;
/// `inside.example.com` a private one; any other name a public one. Every
/// pinned address is really dialed at `upstream`.
fn test_net(upstream: SocketAddr) -> Arc<TestNet> {
    let asked = Arc::new(AtomicUsize::new(0));
    Arc::new(TestNet {
        resolve: Box::new(move |host| match host {
            "rebind.example.com" => {
                if asked.fetch_add(1, Ordering::SeqCst) == 0 {
                    vec![PUBLIC]
                } else {
                    vec!["127.0.0.1".parse().unwrap()]
                }
            }
            "mixed.example.com" => vec![PUBLIC, "127.0.0.1".parse().unwrap()],
            "inside.example.com" => vec!["10.0.0.5".parse().unwrap()],
            "metadata.example.com" => vec!["169.254.169.254".parse().unwrap()],
            "tailnet.example.com" => vec!["100.64.0.1".parse().unwrap()],
            "v6local.example.com" => vec!["::ffff:127.0.0.1".parse().unwrap()],
            _ => vec![PUBLIC],
        }),
        dial: Box::new(move |_| upstream),
        networks: Vec::new(),
        lookups: AtomicUsize::new(0),
        dialed: Mutex::new(Vec::new()),
    })
}

/// What a test sends through a tunnel: a ClientHello for `host`, then
/// `ping`.
fn tls_ping(host: &str) -> Vec<u8> {
    [pill_proto::client_hello::for_tests(Some(host), &[], 1 << 14), b"ping".to_vec()].concat()
}

/// What the Pill this test may itself run under asks of each new port its
/// threads' programs listen on, to find the previews they serve
/// (`crates/preview/src/discovery.rs`, `is_http`).
fn look_for_previews(at: SocketAddr) -> String {
    format!("HEAD / HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n", at.port())
}

/// The first of what a caller of the listener `at` says (nothing, if it ends
/// first), or `None` for a look for previews: that look alone, whole and to
/// the byte. Anything else is what a proxy let out, so is returned: more than
/// a look, if the rest came in the same read (callers drop the connection at
/// `None`, so what comes later is never read), and a part of one, but only
/// once the caller says something else or ends.
async fn first_said(stream: &mut tokio::net::TcpStream, at: SocketAddr) -> Option<Vec<u8>> {
    let look = look_for_previews(at);
    let mut said = Vec::with_capacity(4096);
    loop {
        let read = stream.read_buf(&mut said).await.unwrap_or(0);
        if said == look.as_bytes() {
            return None;
        }
        if read == 0 || !look.as_bytes().starts_with(&said) {
            return Some(said);
        }
    }
}

/// An upstream that counts every byte it is sent and answers none
/// ([`first_said`]: but for a look for previews).
async fn counting_upstream() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let got = Arc::new(AtomicUsize::new(0));
    let counted = got.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let counted = counted.clone();
            tokio::spawn(async move {
                let Some(first) = first_said(&mut stream, addr).await else { return };
                counted.fetch_add(first.len(), Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                while let Ok(read) = stream.read(&mut buf).await {
                    if read == 0 {
                        break;
                    }
                    counted.fetch_add(read, Ordering::SeqCst);
                }
            });
        }
    });
    (addr, got)
}

/// An upstream that echoes what it is sent (a tunnel's far end).
async fn echo_upstream() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    addr
}

/// The header every request a test sends upstream carries, its value the
/// upstream's own marker ([`http_upstream`]).
const PROBE_HEADER: &str = "X-Pill-Probe";

/// An upstream HTTP server: the head of every request carrying its own
/// marker (`X-Pill-Probe: <marker>`, unique to it) kept, so a prober
/// elsewhere on this machine's loopback (`HEAD /`) is never counted
/// (`#17876` m3); `/redirect` answered with a redirect, anything else
/// `hello`.
async fn http_upstream() -> (SocketAddr, Arc<Mutex<Vec<String>>>, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let marker = format!("pill-upstream-{}", uuid::Uuid::new_v4().simple());
    let mine = format!("{}: {marker}\r\n", PROBE_HEADER.to_ascii_lowercase());
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let kept = kept.clone();
            let mine = mine.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
                    if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&head).into_owned();
                let answer = if text.starts_with("GET /redirect ") {
                    "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data\r\nContent-Length: 0\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"
                };
                if text.to_ascii_lowercase().contains(&mine) {
                    kept.lock().unwrap().push(text);
                }
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    (addr, seen, marker)
}

/// A proxy for `allowed`, on the host's loopback, over `net`.
fn proxy(allowed: &[&str], net: Arc<TestNet>) -> Egress {
    proxy_to(allowed, &[], net)
}

/// [`proxy`] for a run that declares `ports` too.
fn proxy_to(allowed: &[&str], ports: &[EgressPort], net: Arc<TestNet>) -> Egress {
    let egress = Egress::plan_with(&hosts(allowed), &[], ports, Net::LandlockTcp).unwrap().with_test_net(net);
    egress.started().unwrap();
    egress
}

fn port(port: u16, security: EgressPortSecurity) -> EgressPort {
    EgressPort { port, security }
}

/// What the proxy at `port` answers `request`: its head, and the stream.
async fn ask(port: u16, request: &str) -> (String, TcpStream) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    let read = async {
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                break;
            }
            head.push(byte[0]);
        }
    };
    tokio::time::timeout(Duration::from_secs(15), read).await.expect("the proxy answers in time");
    (String::from_utf8_lossy(&head).into_owned(), stream)
}

fn status(head: &str) -> u16 {
    head.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or(0)
}

#[test]
fn the_runs_hosts_are_checked_again_on_the_node_and_fail_closed() {
    assert_eq!(hosts_checked(&hosts(&["api.github.com", "*.amazonaws.com", "api.github.com"])).unwrap(), hosts(&["api.github.com", "*.amazonaws.com"]));
    for bad in ["localhost", "127.0.0.1", "*.com", "*", "API.github.com", "api.github.com.", "[::1]", "a.b:443"] {
        assert!(hosts_checked(&hosts(&["api.github.com", bad])).is_err(), "{bad}");
    }
    // A run that names no host gets no proxy, and nothing in its variables.
    let offline = Egress::plan_with(&[], &[], &[], Net::LandlockTcp).unwrap();
    assert_eq!((offline.port(), offline.env()), (None, Vec::new()));
    let namespaced = Egress::plan_with(&hosts(&["api.github.com"]), &[], &[], Net::UserNetns).unwrap();
    assert!(namespaced.port().is_some_and(|port| (49152..=65000).contains(&port)), "a port free in its own namespace");
    let env = namespaced.env();
    let url = format!("http://127.0.0.1:{}", namespaced.port().unwrap());
    for name in PROXY_ENV {
        assert!(env.contains(&(name, url.clone())), "{name}: {env:?}");
    }
    // `#42419`: nothing exempt from it, and no variable set but empty.
    for name in NO_PROXY_ENV {
        assert!(!env.iter().any(|(said, _)| *said == name), "{name} never set: {env:?}");
    }
    assert!(env.iter().all(|(_, value)| !value.is_empty()), "no variable set but empty: {env:?}");
    assert!(env.contains(&("NODE_USE_ENV_PROXY", "1".to_owned())), "Node's fetch reads the proxy too: {env:?}");
}

/// Phase 3A: Windows' AppContainer holds an offline run alone (W0); a run
/// that names hosts needs the proxied tier (W1), and is refused here before
/// any socket is made.
#[test]
fn an_appcontainer_holds_an_offline_run_alone() {
    let offline = Egress::plan_with(&[], &[], &[], Net::AppContainer).unwrap();
    assert_eq!((offline.port(), offline.env()), (None, Vec::new()));
    let err = Egress::plan_with(&hosts(&["api.github.com"]), &[], &[], Net::AppContainer).unwrap_err();
    assert!(err.contains("never run unconfined"), "{err}");
    assert_eq!(Net::AppContainer.feature(), "integration_egress_appcontainer");
    assert!(pill_proto::integrations_exec::INTEGRATION_EGRESS_TIER_FEATURES.contains(&(Net::AppContainer.feature(), "appcontainer")));
}

/// `#54761` n2: what a machine holds is read again while its line is up, and
/// taken as changed only when found so twice in a row.
#[tokio::test(start_paused = true)]
async fn what_a_machine_holds_has_changed_only_once_read_so_twice() {
    let offline = Some(Holds { net: Net::AppContainer, hosts: false, browser: false });
    let whole = Some(Holds { net: Net::AppContainer, hosts: true, browser: false });
    let every = Duration::from_secs(30);
    // How many reads it took, of `reads` and then `whole` for good.
    let told = async |said: Option<Holds>, reads: &[Option<Holds>]| {
        let at = std::cell::Cell::new(0);
        holds_otherwise(said, every, || {
            let n = at.replace(at.get() + 1);
            std::future::ready(reads.get(n).copied().unwrap_or(whole))
        })
        .await;
        at.get()
    };
    assert_eq!(told(offline, &[]).await, 2, "set up");
    assert_eq!(told(offline, &[offline, offline]).await, 4, "nothing, until it is");
    assert_eq!(told(whole, &[offline, offline]).await, 2, "taken down");
    assert_eq!(told(whole, &[offline, whole, None, whole, offline, offline]).await, 6, "one bad read is no change");
    assert_eq!(told(whole, &[offline, None, None]).await, 3, "two that differ are not twice the same");
    let same = holds_otherwise(whole, every, || std::future::ready(whole));
    assert!(tokio::time::timeout(Duration::from_secs(86_400), same).await.is_err(), "never while it holds as said");
}

/// `#62133` Minor 1: a setup that does not answer keeps no hello waiting:
/// the offline tier is said, and the whole once it is read.
#[tokio::test(start_paused = true)]
async fn a_setup_that_does_not_answer_is_said_offline_in_time() {
    let offline = Some(Holds { net: Net::AppContainer, hosts: false, browser: false });
    let whole = Some(Holds { net: Net::AppContainer, hosts: true, browser: false });
    let limit = Duration::from_secs(3);
    let began = tokio::time::Instant::now();
    assert_eq!(holds_within(limit, std::future::pending(), || offline).await, offline);
    assert_eq!(began.elapsed(), limit);
    let slow = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        whole
    };
    assert_eq!(holds_within(limit, slow, || offline).await, whole, "read in time, as it is");
    assert_eq!(holds_within(limit, std::future::ready(None), || offline).await, None, "a machine that holds none is never said to hold some");
    holds_otherwise(offline, Duration::from_secs(30), || std::future::ready(whole)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_allowed_host_is_tunnelled_on_443_and_forwarded_on_80_in_origin_form() {
    let echo = echo_upstream().await;
    let net = test_net(echo);
    let egress = proxy(&["api.example.com", "*.amazonaws.com"], net.clone());
    let port = egress.port().unwrap();
    for host in ["api.example.com", "s3.us-east-1.amazonaws.com"] {
        let (head, mut stream) = ask(port, &format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n")).await;
        assert_eq!(status(&head), 200, "{host}: {head}");
        // A ClientHello for the host first: a tunnel carries TLS to it alone.
        let ping = tls_ping(host);
        stream.write_all(&ping).await.unwrap();
        let mut back = vec![0u8; ping.len()];
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut back)).await.unwrap().unwrap();
        assert_eq!(back, ping, "bytes pass both ways");
    }
    assert_eq!(*net.dialed.lock().unwrap(), vec![SocketAddr::new(PUBLIC, 443); 2], "the checked, pinned address");

    let (web, seen, marker) = http_upstream().await;
    let egress = proxy(&["api.example.com"], test_net(web));
    let port = egress.port().unwrap();
    // `Proxy-Authorization` is a credential and refused over plain HTTP
    // (`#19020` P1-3); the other hop's headers are dropped.
    let (head, _) = ask(port, &format!("GET http://api.example.com/v1/x?q=1 HTTP/1.1\r\nHost: api.example.com\r\nProxy-Connection: keep-alive\r\nKeep-Alive: timeout=5\r\nX-Kept: yes\r\n{PROBE_HEADER}: {marker}\r\n\r\n")).await;
    assert_eq!(status(&head), 200, "{head}");
    let sent = seen.lock().unwrap()[0].clone();
    assert!(sent.starts_with("GET /v1/x?q=1 HTTP/1.1\r\n"), "origin form: {sent}");
    let lower = sent.to_ascii_lowercase();
    assert!(lower.contains("host: api.example.com\r\n") && lower.contains("x-kept: yes"), "{sent}");
    assert!(!lower.contains("keep-alive") && !lower.contains("proxy-connection"), "a hop's headers never pass on: {sent}");
}

/// `#19020` P1-3: a credential header is never sent over plain HTTP, and
/// `CONNECT` reaches 443 alone (an opaque tunnel on 80 would carry
/// cleartext `Authorization` past the check); both refused before any
/// lookup or connection. HTTPS and `CONNECT :443` carry one as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_credential_is_never_sent_over_plain_http_and_connect_reaches_443_alone() {
    let (web, seen, marker) = http_upstream().await;
    let net = test_net(web);
    let egress = proxy(&["api.example.com"], net.clone());
    let port = egress.port().unwrap();
    for header in ["Authorization: Bearer s3cr3t", "Private-Token: s3cr3t", "Cookie: session=s3cr3t", "X-Api-Key: s3cr3t", "DD-API-KEY: s3cr3t", "Proxy-Authorization: Basic c2VjcmV0", "X-Vault-Token: s3cr3t", "X-Amz-Security-Token: s3cr3t", "x-client-secret: s3cr3t",
        // `#21275` Minor 2: named exactly, no ending of theirs matching.
        "X-Authorization: Bearer s3cr3t", "Authentication: s3cr3t", "X-Honeycomb-Team: s3cr3t", "X-JFrog-Art-Api: s3cr3t", "Token: s3cr3t", "api_key: s3cr3t",
        // `#22128` Minor 3: `_` read as `-`.
        "access_token: s3cr3t", "auth_token: s3cr3t", "x_api_key: s3cr3t"] {
        let (head, _) = ask(port, &format!("GET http://api.example.com/v1/x HTTP/1.1\r\nHost: api.example.com\r\n{header}\r\n{PROBE_HEADER}: {marker}\r\n\r\n")).await;
        assert_eq!(status(&head), 403, "{header}: {head}");
        assert!(!head.contains("s3cr3t"), "the refusal names nothing of the request: {head}");
    }
    let (head, _) = ask(port, "CONNECT api.example.com:80 HTTP/1.1\r\nHost: api.example.com:80\r\nAuthorization: Bearer s3cr3t\r\n\r\n").await;
    assert_eq!(status(&head), 403, "CONNECT :80: {head}");
    assert_eq!(net.lookups.load(Ordering::SeqCst), 0, "nothing refused was ever looked up");
    assert!(net.dialed.lock().unwrap().is_empty() && seen.lock().unwrap().is_empty(), "nor dialed, nor sent");
    // No credential, or a request's own id: sent on.
    for header in ["Accept: application/json", "Idempotency-Key: 7f1c", "X-Idempotency-Key: 7f1c", "Sec-WebSocket-Key: dGhlIHNhbXBsZQ==", "idempotency_key: 7f1c", "api_key_id: k-1"] {
        let (head, _) = ask(port, &format!("GET http://api.example.com/v1/x HTTP/1.1\r\nHost: api.example.com\r\n{header}\r\n{PROBE_HEADER}: {marker}\r\n\r\n")).await;
        assert_eq!(status(&head), 200, "{header}: {head}");
    }
    assert_eq!(seen.lock().unwrap().len(), 6);
    // Over HTTPS the check never fires: the proxy goes on to TLS (which
    // the test's plain upstream cannot give: 502), and a tunnel on 443
    // carries what it carries.
    let (head, _) = ask(port, &format!("GET https://api.example.com/v1/x HTTP/1.1\r\nHost: api.example.com\r\nAuthorization: Bearer s3cr3t\r\n{PROBE_HEADER}: {marker}\r\n\r\n")).await;
    assert!(matches!(status(&head), 502 | 504), "past the plain-HTTP check: {head}");
    let (head, _) = ask(port, "CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\nAuthorization: Bearer s3cr3t\r\n\r\n").await;
    assert_eq!(status(&head), 200, "CONNECT :443: {head}");
}

/// A look for previews by a Pill this runs under is never taken for what a
/// proxy sent; anything else is, however like one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_look_for_previews_is_passed_over_by_a_tests_upstream() {
    // All `said`, then all that is answered, to the end: by then it is counted.
    let says = async |at: SocketAddr, said: &str| {
        let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
        stream.write_all(said.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut answer = String::new();
        tokio::time::timeout(Duration::from_secs(5), stream.read_to_string(&mut answer)).await.expect("it ends").unwrap();
        answer
    };
    let (counting, count) = counting_upstream().await;
    let (smtp, got) = smtp_upstream(&[GREETS]).await;
    assert_eq!(says(counting, &look_for_previews(counting)).await, "");
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(says(smtp, &look_for_previews(smtp)).await, GREETS);
    assert_eq!(*got.lock().unwrap(), b"");
    let near = |at: SocketAddr| {
        let look = look_for_previews(at);
        [
            look.replace("HEAD", "GET"),
            look.replace("localhost", "api.example.com"),
            look.replace("Connection: close", "Authorization: Bearer s3cr3t"),
            look.replace("close\r\n", "close\r\nAuthorization: Bearer s3cr3t\r\n"),
            format!("{look}x"),
            look[..look.len() - 1].to_owned(),
        ]
    };
    for said in near(counting) {
        says(counting, &said).await;
        assert_eq!(count.swap(0, Ordering::SeqCst), said.len(), "{said:?}");
    }
    for said in near(smtp) {
        assert_eq!(says(smtp, &said).await, format!("{GREETS}{said}"));
        assert_eq!(String::from_utf8(std::mem::take(&mut *got.lock().unwrap())).unwrap(), said);
    }
}

/// `#20890` R1 P2-1: Node's `fetch` (undici's `ProxyAgent`) tunnels a
/// plain `http://` request through `CONNECT` too, so a tunnel on 443 takes
/// TLS alone: a cleartext request in it (`Authorization` and all) ends the
/// tunnel and never reaches the host; a TLS handshake goes through.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tunnel_carries_tls_alone_and_a_cleartext_request_in_it_never_leaves() {
    let (upstream, got) = counting_upstream().await;
    let egress = proxy(&["api.example.com"], test_net(upstream));
    let port = egress.port().unwrap();
    for sent in [&b"GET /v1/x HTTP/1.1\r\nHost: api.example.com:443\r\nAuthorization: Bearer s3cr3t\r\n\r\n"[..], b"\x16\x02\x01hello", b"\x17\x03\x03app-data", b"\x16\x03\x05x"] {
        let (head, mut stream) = ask(port, "CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\r\n").await;
        assert_eq!(status(&head), 200, "{head}");
        stream.write_all(sent).await.unwrap();
        let mut byte = [0u8; 1];
        let ended = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte)).await.expect("the tunnel ends at once");
        assert!(matches!(ended, Ok(0) | Err(_)), "{:?}: {ended:?}", String::from_utf8_lossy(sent));
    }
    // Too short to be a record, then closed: nothing sent on either.
    let (head, mut stream) = ask(port, "CONNECT api.example.com:443 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 200, "{head}");
    stream.write_all(b"\x16\x03").await.unwrap();
    stream.shutdown().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(got.load(Ordering::SeqCst), 0, "not one byte of a cleartext request reached the host");
    // A ClientHello goes through whole, in the pieces it comes in.
    let (head, mut stream) = ask(port, "CONNECT api.example.com:443 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 200, "{head}");
    let ping = tls_ping("API.example.com");
    let (first, rest) = ping.split_at(40);
    stream.write_all(first).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(got.load(Ordering::SeqCst), 0, "nothing of it is sent on before it is read whole");
    stream.write_all(rest).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while got.load(Ordering::SeqCst) < ping.len() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(got.load(Ordering::SeqCst), ping.len(), "the hello and what follows it");
}

/// H-5: a tunnel opened for a host the run may reach carries TLS to that host
/// alone. Another named in the ClientHello (behind the same CDN address),
/// none, or a hidden one ends it, and not one byte of it leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tunnel_carries_tls_to_the_host_it_was_opened_for_alone() {
    use pill_proto::client_hello::for_tests;
    let (upstream, got) = counting_upstream().await;
    let egress = proxy(&["api.example.com", "*.cdn.example.com"], test_net(upstream));
    let port = egress.port().unwrap();
    let whole = 1 << 14;
    let mut cut_short = for_tests(Some("api.example.com"), &[], whole);
    cut_short.truncate(cut_short.len() - 1);
    for (what, sent) in [
        ("another host", for_tests(Some("evil.example.net"), &[], whole)),
        ("another host the run may reach", for_tests(Some("a.cdn.example.com"), &[], whole)),
        ("a host under it", for_tests(Some("x.api.example.com"), &[], whole)),
        ("another host, a byte a record", for_tests(Some("evil.example.net"), &[], 1)),
        ("no host", for_tests(None, &[(43, vec![2, 3, 4])], whole)),
        ("an encrypted hello", for_tests(Some("api.example.com"), &[(0xfe0d, vec![0; 64])], whole)),
        ("a malformed server_name", for_tests(None, &[(0, vec![0, 0])], whole)),
        ("one cut short", cut_short),
    ] {
        let (head, mut stream) = ask(port, "CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\r\n").await;
        assert_eq!(status(&head), 200, "{what}: {head}");
        stream.write_all(&sent).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut byte = [0u8; 1];
        let ended = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte)).await.expect("the tunnel ends at once");
        assert!(matches!(ended, Ok(0) | Err(_)), "{what}: {ended:?}");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(got.load(Ordering::SeqCst), 0, "not one byte reached the shared address");
}

/// A port the run declares `tls` is tunnelled to on its own hosts alone and
/// held to TLS from its first byte, as 443 is; every other port, every
/// other host and every request that is no tunnel is refused as before,
/// before any lookup.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_declared_tls_port_carries_tls_alone_to_the_runs_own_hosts() {
    let (upstream, got) = counting_upstream().await;
    let net = test_net(upstream);
    let egress = proxy_to(&["imap.example.com"], &[port(993, Tls), port(587, SmtpStarttls)], net.clone());
    let at = egress.port().unwrap();
    for refused in ["imap.example.com:25", "imap.example.com:80", "imap.example.com:143", "imap.example.com:465", "imap.example.com:994", "imap.example.com:0", "evil.example.com:993", "evil.example.com:587", "example.com:993", "1.1.1.1:993", "127.0.0.1:993", "[::1]:587"] {
        let (head, _) = ask(at, &format!("CONNECT {refused} HTTP/1.1\r\nHost: {refused}\r\n\r\n")).await;
        assert!(matches!(status(&head), 400 | 403), "{refused}: {head}");
    }
    // A declared port is a tunnel's: never a plain request's, nor one the
    // proxy would make the TLS of.
    for url in ["http://imap.example.com:993/", "https://imap.example.com:993/", "http://imap.example.com:587/", "https://imap.example.com:587/"] {
        let (head, _) = ask(at, &format!("GET {url} HTTP/1.1\r\nHost: {}\r\n\r\n", url.split('/').nth(2).unwrap())).await;
        assert_eq!(status(&head), 403, "{url}: {head}");
    }
    assert_eq!(net.lookups.load(Ordering::SeqCst), 0, "nothing refused was ever looked up");
    assert!(net.dialed.lock().unwrap().is_empty(), "nor dialed");
    // In the clear: IMAP's own sign-in, HTTP, SMTP. Nothing leaves.
    for sent in [&b"a1 LOGIN me@example.com s3cr3t\r\n"[..], b"GET / HTTP/1.1\r\nAuthorization: Bearer s3cr3t\r\n\r\n", b"EHLO [127.0.0.1]\r\n", b"\x17\x03\x03app-data"] {
        let (head, mut stream) = ask(at, "CONNECT imap.example.com:993 HTTP/1.1\r\n\r\n").await;
        assert_eq!(status(&head), 200, "{head}");
        stream.write_all(sent).await.unwrap();
        let mut byte = [0u8; 1];
        let ended = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte)).await.expect("the tunnel ends at once");
        assert!(matches!(ended, Ok(0) | Err(_)), "{:?}: {ended:?}", String::from_utf8_lossy(sent));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(got.load(Ordering::SeqCst), 0, "not one byte in the clear reached the server");
    assert_eq!(net.dialed.lock().unwrap().last(), Some(&SocketAddr::new(PUBLIC, 993)), "the checked, pinned address on the port asked");

    let egress = proxy_to(&["imap.example.com"], &[port(993, Tls)], test_net(echo_upstream().await));
    let (head, mut stream) = ask(egress.port().unwrap(), "CONNECT imap.example.com:993 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 200, "{head}");
    let ping = tls_ping("imap.example.com");
    stream.write_all(&ping).await.unwrap();
    let mut back = vec![0u8; ping.len()];
    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut back)).await.unwrap().unwrap();
    assert_eq!(back, ping, "a ClientHello for the host goes through, both ways");
}

/// The ClientHellos no tunnel to `host` carries on: for another host (one
/// `reached` by the run too), for none, and one whose host is hidden.
fn wrong_hellos(reached: &str, host: &str) -> Vec<(&'static str, Vec<u8>)> {
    use pill_proto::client_hello::for_tests;
    let whole = 1 << 14;
    vec![
        ("another host", for_tests(Some("evil.example.net"), &[], whole)),
        ("another host the run may reach", for_tests(Some(reached), &[], whole)),
        ("another host, a byte a record", for_tests(Some("evil.example.net"), &[], 1)),
        ("no host", for_tests(None, &[(43, vec![2, 3, 4])], whole)),
        ("an encrypted hello", for_tests(Some(host), &[(0xfe0d, vec![0; 64])], whole)),
        ("a record's head and no hello", b"\x16\x03\x01a1 LOGIN me@example.com s3cr3t\r\n".to_vec()),
    ]
}

/// H-5 on a declared `tls` port, as on 443: TLS to the host the tunnel was
/// opened for alone, or not one byte leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_declared_tls_port_carries_tls_to_the_host_it_was_opened_for_alone() {
    let (upstream, got) = counting_upstream().await;
    let egress = proxy_to(&["imap.example.com", "smtp.example.com"], &[port(993, Tls)], test_net(upstream));
    for (what, sent) in wrong_hellos("smtp.example.com", "imap.example.com") {
        let (head, mut stream) = ask(egress.port().unwrap(), "CONNECT imap.example.com:993 HTTP/1.1\r\n\r\n").await;
        assert_eq!(status(&head), 200, "{what}: {head}");
        stream.write_all(&sent).await.unwrap();
        let mut byte = [0u8; 1];
        let ended = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte)).await.expect("the tunnel ends at once");
        assert!(matches!(ended, Ok(0) | Err(_)), "{what}: {ended:?}");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(got.load(Ordering::SeqCst), 0, "not one byte reached the server");
}

/// Ports and address ranges in one run loosen nothing of each other: an
/// address of its ranges is reached on 443 alone, never on a declared port,
/// and there still carries any protocol; a declared port still carries TLS
/// to its own host alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declared_ports_and_address_ranges_loosen_nothing_of_each_other() {
    let net = test_net(echo_upstream().await);
    let egress = Egress::plan_with(&hosts(&["imap.example.com"]), &telegram_cidrs(), &[port(993, Tls), port(587, SmtpStarttls), port(5222, Tls)], Net::LandlockTcp).unwrap().with_test_net(net.clone());
    egress.started().unwrap();
    let at = egress.port().unwrap();
    for refused in ["149.154.167.51:993", "149.154.167.51:587", "149.154.167.51:5222", "149.154.167.51:80", "[2001:b28:f23d::a]:993", "[2001:b28:f23d::a]:587", "8.8.8.8:443", "8.8.8.8:993"] {
        let (head, _) = ask(at, &format!("CONNECT {refused} HTTP/1.1\r\nHost: {refused}\r\n\r\n")).await;
        assert_eq!(status(&head), 403, "{refused}: {head}");
    }
    assert!(net.dialed.lock().unwrap().is_empty() && net.lookups.load(Ordering::SeqCst) == 0, "nothing refused was looked up or dialed");
    for (target, sent, passes) in [("149.154.167.51:443", MTPROTO.to_vec(), true), ("imap.example.com:993", tls_ping("imap.example.com"), true), ("imap.example.com:993", MTPROTO.to_vec(), false), ("imap.example.com:443", MTPROTO.to_vec(), false)] {
        let (head, mut stream) = ask(at, &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")).await;
        assert_eq!(status(&head), 200, "{target}: {head}");
        stream.write_all(&sent).await.unwrap();
        let mut back = vec![0u8; sent.len()];
        let read = tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut back)).await.expect("answered or ended");
        assert_eq!(read.is_ok() && back == sent, passes, "{target}: {read:?}");
    }
}

/// The node takes no port on the hub's word: one no run may name, one held
/// two ways, or too many, and the run does not run.
#[test]
fn a_runs_declared_ports_are_checked_again_on_the_node_and_fail_closed() {
    let plan = |ports: &[EgressPort]| Egress::plan_with(&hosts(&["mail.example.com"]), &[], ports, Net::LandlockTcp).map(|_| ());
    assert_eq!(plan(&[port(993, Tls), port(587, SmtpStarttls), port(2525, SmtpStarttls)]), Ok(()));
    for bad in [0, 22, 25, 80, 143, 443, 1023] {
        for security in [Tls, SmtpStarttls] {
            assert!(plan(&[port(bad, security)]).unwrap_err().contains(&format!("port {bad} ")), "{bad} {security:?}");
        }
    }
    assert!(plan(&[port(993, Tls), port(993, SmtpStarttls)]).unwrap_err().contains("one way"));
    assert!(plan(&(0..9).map(|n| port(3000 + n, Tls)).collect::<Vec<_>>()).unwrap_err().contains("more than 8"));
}

/// An SMTP server as scripted: `answers[0]` on connecting, the next for
/// each line it is sent, then an echo; and every byte it was sent
/// ([`first_said`]: but for a look for previews).
async fn smtp_upstream(answers: &[&str]) -> (SocketAddr, Arc<Mutex<Vec<u8>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let got: Arc<Mutex<Vec<u8>>> = Arc::default();
    let kept = got.clone();
    let answers: Vec<String> = answers.iter().map(|a| (*a).to_owned()).collect();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (kept, answers) = (kept.clone(), answers.clone());
            tokio::spawn(async move {
                let mut answers = answers.into_iter();
                if let Some(greeting) = answers.next() {
                    let _ = stream.write_all(greeting.as_bytes()).await;
                }
                let Some(mut said) = first_said(&mut stream, addr).await else { return };
                while !said.is_empty() {
                    kept.lock().unwrap().extend_from_slice(&said);
                    let answer = answers.next().map_or_else(|| said.clone(), String::into_bytes);
                    let _ = stream.write_all(&answer).await;
                    said.clear();
                    let _ = stream.read_buf(&mut said).await;
                }
            });
        }
    });
    (addr, got)
}

const GREETS: &str = "220-smtp.example.com ESMTP\r\n220 ready\r\n";
const OFFERS: &str = "250-smtp.example.com\r\n250-AUTH PLAIN\r\n250-STARTTLS\r\n250 SIZE 1000\r\n";
const READY: &str = "220 2.0.0 go ahead\r\n";
const HELLO: &str = "EHLO [127.0.0.1]\r\n";
const STARTTLS: &str = "STARTTLS\r\n";

/// A client that sends each of `steps` once the server has answered (or
/// ended), through a tunnel to a port declared `smtp_starttls`: all it was
/// sent, all the server was, and whether the tunnel ended.
async fn smtp_client(answers: &[&str], steps: &[&[u8]]) -> (String, String, bool) {
    let (upstream, got) = smtp_upstream(answers).await;
    let egress = proxy_to(&["smtp.example.com"], &[port(587, SmtpStarttls)], test_net(upstream));
    let (head, mut stream) = ask(egress.port().unwrap(), "CONNECT smtp.example.com:587 HTTP/1.1\r\nHost: smtp.example.com:587\r\n\r\n").await;
    assert_eq!(status(&head), 200, "{head}");
    let mut heard = Vec::new();
    let mut ended = false;
    let mut buf = [0u8; 1024];
    for step in std::iter::once(None).chain(steps.iter().map(Some)) {
        if let Some(step) = step {
            let _ = stream.write_all(step).await;
        }
        // The server's whole answer, or the tunnel's end.
        match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await.expect("answered or ended, never waited out") {
            Ok(0) | Err(_) => ended = true,
            Ok(read) => heard.extend_from_slice(&buf[..read]),
        }
    }
    // What came in more than one piece.
    while !ended && let Ok(more) = tokio::time::timeout(Duration::from_millis(300), stream.read(&mut buf)).await {
        match more {
            Ok(0) | Err(_) => ended = true,
            Ok(read) => heard.extend_from_slice(&buf[..read]),
        }
    }
    let got = got.lock().unwrap().clone();
    (String::from_utf8_lossy(&heard).into_owned(), String::from_utf8_lossy(&got).into_owned(), ended)
}

/// A port declared `smtp_starttls`: the server's greeting, one `EHLO`, its
/// offer, `STARTTLS` and its answer pass as they are, then a TLS handshake,
/// then whatever TLS carries.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_starttls_port_carries_smtps_turn_to_tls_and_then_tls() {
    let ping = tls_ping("smtp.example.com");
    for (hello, ask) in [(HELLO, STARTTLS), ("ehlo laptop.example.com\r\n", "starttls\r\n")] {
        let (heard, got, ended) = smtp_client(&[GREETS, OFFERS, READY], &[hello.as_bytes(), ask.as_bytes(), &ping]).await;
        let ping = String::from_utf8_lossy(&ping);
        assert_eq!(heard, format!("{GREETS}{OFFERS}{READY}{ping}"));
        assert_eq!(got, format!("{hello}{STARTTLS}{ping}"));
        assert!(!ended);
    }
}

/// Nothing else ever leaves on such a port: no sign-in, no message, no
/// request, before `STARTTLS`, behind it or in its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_starttls_port_never_carries_a_sign_in_a_message_or_a_request_in_the_clear() {
    let ping = tls_ping("smtp.example.com");
    // In place of the EHLO, or with it.
    for first in [
        &b"AUTH PLAIN AG1lAHMzY3IzdA==\r\n"[..], b"MAIL FROM:<me@example.com>\r\n", b"DATA\r\n", b"HELO a.example.com\r\n", b"STARTTLS\r\n", b"NOOP\r\n",
        b"GET / HTTP/1.1\r\nAuthorization: Bearer s3cr3t\r\n\r\n", b"EHLO a.example.com\r\nAUTH PLAIN AG1lAHMzY3IzdA==\r\n", b"EHLO a.example.com\r\nSTARTTLS\r\n", b"EHLO a.example.com\n", b"EHLO a b\r\n",
        b"EHLO a.example.com\rAUTH PLAIN x\r\n", b"EHLO AG1lAHMzY3IzdA==\r\n", &ping,
    ] {
        let (heard, got, ended) = smtp_client(&[GREETS, OFFERS, READY], &[first]).await;
        assert_eq!((heard.as_str(), got.as_str(), ended), (GREETS, "", true), "{:?}", String::from_utf8_lossy(first));
    }
    // In place of STARTTLS, or with it.
    for second in [&b"AUTH PLAIN AG1lAHMzY3IzdA==\r\n"[..], b"MAIL FROM:<me@example.com>\r\n", b"EHLO a.example.com\r\n", b"STARTTLS now\r\n", b"STARTTLS\r\nAUTH PLAIN AG1lAHMzY3IzdA==\r\n", b"STARTTLS\n", b" STARTTLS\r\n", &ping] {
        let (heard, got, ended) = smtp_client(&[GREETS, OFFERS, READY], &[HELLO.as_bytes(), second]).await;
        assert_eq!((heard, got.as_str(), ended), (format!("{GREETS}{OFFERS}"), HELLO, true), "{:?}", String::from_utf8_lossy(second));
    }
    // In place of the TLS handshake.
    for third in [&b"AUTH PLAIN AG1lAHMzY3IzdA==\r\n"[..], b"MAIL FROM:<me@example.com>\r\n", b"EHLO a.example.com\r\n", b"\x17\x03\x03app-data", b"\x16\x02\x01hello"] {
        let (heard, got, ended) = smtp_client(&[GREETS, OFFERS, READY], &[HELLO.as_bytes(), STARTTLS.as_bytes(), third]).await;
        assert_eq!((heard, got, ended), (format!("{GREETS}{OFFERS}{READY}"), format!("{HELLO}{STARTTLS}"), true), "{:?}", String::from_utf8_lossy(third));
    }
    // TLS, but not to the host the tunnel was opened for.
    for (what, third) in wrong_hellos("imap.example.com", "smtp.example.com") {
        let (heard, got, ended) = smtp_client(&[GREETS, OFFERS, READY], &[HELLO.as_bytes(), STARTTLS.as_bytes(), &third]).await;
        assert_eq!((heard, got, ended), (format!("{GREETS}{OFFERS}{READY}"), format!("{HELLO}{STARTTLS}"), true), "{what}");
    }
}

/// A server that does not take the turn, or says more than it was asked
/// (an answer slipped in ahead of TLS), ends the tunnel too; what it said
/// out of turn is never passed on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_starttls_port_ends_with_a_server_that_does_not_turn_to_tls() {
    for greeting in ["554 5.3.2 no\r\n", "220 hi\n", "220 hi\r\n250 STARTTLS\r\n", "220-hi\r\n250 STARTTLS\r\n", "HTTP/1.1 200 OK\r\n\r\n", "2200 hi\r\n"] {
        let said = smtp_client(&[greeting], &[]).await;
        assert_eq!(said, (String::new(), String::new(), true), "{greeting:?}");
    }
    for offer in ["250 smtp.example.com\r\n", "250-smtp.example.com\r\n250 AUTH PLAIN\r\n", "250-smtp.example.com\r\n250 XSTARTTLS\r\n", "502 5.5.1 no\r\n", "250-smtp.example.com\r\n250 STARTTLS\r\n220 go ahead\r\n"] {
        let said = smtp_client(&[GREETS, offer], &[HELLO.as_bytes(), b"AUTH PLAIN AG1lAHMzY3IzdA==\r\n"]).await;
        assert_eq!(said, (GREETS.to_owned(), HELLO.to_owned(), true), "{offer:?}");
    }
    for ready in ["454 4.7.0 not now\r\n", "250 ok\r\n", "220-go\r\n220 ahead\r\n", "220 go ahead\r\n250 AUTH PLAIN\r\n"] {
        let said = smtp_client(&[GREETS, OFFERS, ready], &[HELLO.as_bytes(), STARTTLS.as_bytes(), &tls_ping("smtp.example.com")]).await;
        assert_eq!(said, (format!("{GREETS}{OFFERS}"), format!("{HELLO}{STARTTLS}"), true), "{ready:?}");
    }
}

#[test]
fn credential_headers_are_named_exactly_or_by_their_ending() {
    for name in ["authorization", "Proxy-Authorization", "cookie", "PRIVATE-TOKEN", "apikey", "api-key", "ocp-apim-subscription-key", "x-sentry-auth", "x-csrf-token", "dd-application-key", "xi-api-key", "x-goog-api-key", "x-amz-credential", "x-api-key", "x-apikey", "x-vault-token", "x-client-secret", "x-user-password", "x-service-credentials", "x-signing-key", "x-authorization", "Authentication", "x-honeycomb-team", "X-JFrog-Art-Api", "token", "api_key",
        // `#22128` Minor 3: `_` read as `-`.
        "access_token", "auth_token", "x_api_key", "X_Vault_Token", "client_secret"] {
        assert!(credential_header(&HeaderName::from_bytes(name.as_bytes()).unwrap()), "{name}");
    }
    for name in ["accept", "content-type", "host", "idempotency-key", "x-idempotency-key", "sec-websocket-key", "user-agent", "x-request-id", "x-amz-date", "x-amz-content-sha256", "keyboard", "tokens", "x-token-type", "api_key_id", "idempotency_key", "x_idempotency_key", "sec_websocket_key", "x_request_id"] {
        assert!(!credential_header(&HeaderName::from_bytes(name.as_bytes()).unwrap()), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_address_or_port_not_allowed_is_refused_before_any_lookup() {
    let net = test_net(echo_upstream().await);
    let egress = proxy(&["api.example.com", "*.amazonaws.com"], net.clone());
    let port = egress.port().unwrap();
    let refused = [
        // Not on its list.
        "evil.example.com:443", "example.com:443", "amazonaws.com:443", "evilamazonaws.com:443", "api.example.com.:443",
        // Addresses, never reached (metadata, private, CGNAT/Tailnet, loopback, public).
        "127.0.0.1:443", "169.254.169.254:80", "10.0.0.1:443", "100.64.0.1:443", "1.1.1.1:443", "[::1]:443", "[fc00::1]:443", "[fe80::1]:443", "[::ffff:127.0.0.1]:443",
        // Ports other than 80 and 443: SSH, Postgres, a dev server, the hub's.
        "api.example.com:22", "api.example.com:5432", "api.example.com:8080", "api.example.com:4190",
    ];
    for target in refused {
        let (head, _) = ask(port, &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")).await;
        assert!(matches!(status(&head), 400 | 403), "{target}: {head}");
        assert!(!head.contains(target.split(':').next().unwrap()) || target.starts_with('['), "the refusal names nothing of the request: {head}");
    }
    for url in ["http://evil.example.com/", "http://127.0.0.1/", "http://169.254.169.254/latest/meta-data", "http://[::1]/", "http://api.example.com:8080/", "https://api.example.com:8443/", "https://evil.example.com/", "ftp://api.example.com/", "http://user@api.example.com/"] {
        let (head, _) = ask(port, &format!("GET {url} HTTP/1.1\r\nHost: api.example.com\r\n\r\n")).await;
        assert_ne!(status(&head), 200, "{url}: {head}");
    }
    // A user in the authority: refused here or by the parser, never tunnelled.
    let (head, _) = ask(port, "CONNECT user@api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\r\n").await;
    assert_ne!(status(&head), 200, "{head}");
    assert_eq!(net.lookups.load(Ordering::SeqCst), 0, "nothing refused was ever looked up");
    assert!(net.dialed.lock().unwrap().is_empty(), "nor dialed");
}

/// #19298: the run's egress is defense in depth beside AWS's manifest
/// flag blocks (`--endpoint-url` and its abbreviations, #18273): whatever
/// a call names, through the proxy its manifest's `permissions.network`
/// sets an off-list host (`https://evil.example`) is refused before any
/// lookup, and AWS's own regional and dual-stack hosts pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn aws_endpoint_urls_reach_only_its_manifests_hosts() {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../../plugins/integrations/aws/pill-plugin.json")).unwrap();
    let network: Vec<String> = manifest["permissions"]["network"].as_array().unwrap().iter().map(|host| host.as_str().unwrap().to_owned()).collect();
    let allowed = hosts_checked(&network).unwrap();
    for host in ["sts.amazonaws.com", "s3.eu-west-1.amazonaws.com", "eks.us-east-1.api.aws"] {
        assert!(host_matches_allowlist(host, &allowed), "{host}");
    }
    for host in ["evil.example", "amazonaws.com", "api.aws", "evilamazonaws.com", "amazonaws.com.evil.example", "169.254.169.254"] {
        assert!(!host_matches_allowlist(host, &allowed), "{host}");
    }
    let net = test_net(echo_upstream().await);
    let egress = Egress::plan_with(&allowed, &[], &[], Net::LandlockTcp).unwrap().with_test_net(net.clone());
    egress.started().unwrap();
    let port = egress.port().unwrap();
    for target in ["evil.example:443", "evil.example:80", "amazonaws.com:443", "169.254.169.254:80"] {
        let (head, _) = ask(port, &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")).await;
        assert!(matches!(status(&head), 400 | 403), "{target}: {head}");
    }
    let (head, _) = ask(port, "GET https://evil.example/ HTTP/1.1\r\nHost: evil.example\r\n\r\n").await;
    assert_ne!(status(&head), 200, "{head}");
    assert_eq!(net.lookups.load(Ordering::SeqCst), 0, "nothing refused was ever looked up");
    for host in ["sts.amazonaws.com", "s3.eu-west-1.amazonaws.com", "eks.us-east-1.api.aws"] {
        let (head, _) = ask(port, &format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n")).await;
        assert_eq!(status(&head), 200, "{host}: {head}");
    }
}

/// A name's addresses, and how each is: it answers, refuses or says nothing.
fn addresses(all: Vec<(&'static str, SocketAddr)>) -> Arc<TestNet> {
    let all: Vec<(IpAddr, SocketAddr)> = all.into_iter().map(|(ip, to)| (ip.parse().unwrap(), to)).collect();
    let ips: Vec<IpAddr> = all.iter().map(|(ip, _)| *ip).collect();
    Arc::new(TestNet {
        resolve: Box::new(move |_| ips.clone()),
        dial: Box::new(move |addr| all.iter().find(|(ip, _)| *ip == addr.ip()).unwrap().1),
        networks: Vec::new(),
        lookups: AtomicUsize::new(0),
        dialed: Mutex::default(),
    })
}

/// An address that says nothing (IPv6, on a network that carries none) does
/// not keep a name from being reached at its others, and one that refuses is
/// not waited on at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_address_that_never_answers_does_not_hold_up_the_next() {
    let answers = echo_upstream().await;
    let refuses = {
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        gone.local_addr().unwrap()
    };
    let (v6, other_v6, v4) = ("2606:4700::1", "2606:4700::2", "93.184.216.34");
    let dialed = |net: &TestNet| net.dialed.lock().unwrap().iter().map(|addr| addr.ip().to_string()).collect::<Vec<_>>();
    // Both of one kind say nothing: the other kind is tried second.
    let net = addresses(vec![(v6, NEVER_ANSWERS), (other_v6, NEVER_ANSWERS), (v4, answers)]);
    let egress = proxy(&["*.example.com"], net.clone());
    let since = std::time::Instant::now();
    let (head, _) = ask(egress.port().unwrap(), "CONNECT two.example.com:443 HTTP/1.1\r\n\r\n").await;
    let took = since.elapsed();
    assert_eq!(status(&head), 200, "{head}");
    assert!(took >= NEXT_ADDRESS && took < WAIT / 3, "{took:?}");
    assert_eq!(dialed(&net), [v6, v4], "by turns, and the last never needed");
    assert_eq!(net.lookups.load(Ordering::SeqCst), 1);
    // Refused, the next is tried there and then.
    let net = addresses(vec![(v4, refuses), (v6, answers)]);
    let egress = proxy(&["*.example.com"], net.clone());
    let (head, _) = ask(egress.port().unwrap(), "CONNECT two.example.com:443 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 200, "{head}");
    assert_eq!(dialed(&net), [v4, v6]);
    // Every one refuses.
    let net = addresses(vec![(v4, refuses), (v6, refuses), (other_v6, refuses)]);
    let egress = proxy(&["*.example.com"], net.clone());
    let (head, _) = ask(egress.port().unwrap(), "CONNECT two.example.com:443 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 502, "{head}");
    assert_eq!(dialed(&net), [v4, v6, other_v6], "each was tried, once");
}

/// However many addresses a name has, so many are tried at once, and all of
/// them together have the one wait.
#[tokio::test(start_paused = true)]
async fn a_name_of_many_addresses_is_tried_at_so_many_at_once() {
    let net = addresses(["8.8.8.1", "8.8.8.2", "8.8.8.3", "8.8.8.4", "8.8.8.5", "8.8.8.6"].map(|ip| (ip, NEVER_ANSWERS)).to_vec());
    let egress = Egress::plan_with(&hosts(&["*.example.com"]), &[], &[], Net::LandlockTcp).unwrap().with_test_net(net.clone());
    let policy = egress.policy();
    let found = policy.target("many.example.com", 443).await.unwrap();
    let since = tokio::time::Instant::now();
    assert_eq!(policy.dial(&found).await.unwrap_err().0, StatusCode::GATEWAY_TIMEOUT);
    assert!(since.elapsed() >= WAIT && since.elapsed() < WAIT + NEXT_ADDRESS, "{:?}", since.elapsed());
    assert_eq!(net.dialed.lock().unwrap().len(), ADDRESSES_AT_ONCE);
}

/// Each kind takes its turn, the first one's first, in the order given.
#[test]
fn a_names_addresses_take_turns_by_kind() {
    let addrs = |list: &[&str]| list.iter().map(|ip| SocketAddr::new(ip.parse().unwrap(), 443)).collect::<Vec<_>>();
    for (found, turns) in [
        (&["::1", "::2", "::3", "1.1.1.1"][..], &["::1", "1.1.1.1", "::2", "::3"][..]),
        (&["1.1.1.1", "1.1.1.2", "::1", "::2"], &["1.1.1.1", "::1", "1.1.1.2", "::2"]),
        (&["1.1.1.1"], &["1.1.1.1"]),
        (&[], &[]),
    ] {
        assert_eq!(by_turns(&addrs(found)), addrs(turns));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_that_resolves_anywhere_private_is_refused_and_a_rebinding_one_is_pinned() {
    let net = test_net(echo_upstream().await);
    let egress = proxy(&["*.example.com"], net.clone());
    let port = egress.port().unwrap();
    for host in ["mixed.example.com", "inside.example.com", "metadata.example.com", "tailnet.example.com", "v6local.example.com"] {
        let (head, _) = ask(port, &format!("CONNECT {host}:443 HTTP/1.1\r\n\r\n")).await;
        assert_eq!(status(&head), 403, "{host}: {head}");
    }
    assert!(net.dialed.lock().unwrap().is_empty(), "no private address is ever dialed");
    // A rebinding name: resolved once, public, and that address dialed; it
    // is never asked again for the same connection.
    let before = net.lookups.load(Ordering::SeqCst);
    let (head, _) = ask(port, "CONNECT rebind.example.com:443 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 200, "{head}");
    assert_eq!(net.lookups.load(Ordering::SeqCst), before + 1, "one lookup");
    assert_eq!(*net.dialed.lock().unwrap(), vec![SocketAddr::new(PUBLIC, 443)], "pinned to the address checked");
    // Asked again, it now gives this machine: refused.
    let (head, _) = ask(port, "CONNECT rebind.example.com:443 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 403, "{head}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_header_naming_another_host_is_refused_and_a_redirect_is_never_followed() {
    let (web, seen, marker) = http_upstream().await;
    let egress = proxy(&["api.example.com"], test_net(web));
    let port = egress.port().unwrap();
    for host in ["evil.example.com", "api.example.com:8080", "127.0.0.1", "user@api.example.com"] {
        let (head, _) = ask(port, &format!("GET http://api.example.com/ HTTP/1.1\r\nHost: {host}\r\n{PROBE_HEADER}: {marker}\r\n\r\n")).await;
        assert_eq!(status(&head), 400, "{host}: {head}");
    }
    assert!(seen.lock().unwrap().is_empty(), "nothing sent upstream");
    let (head, _) = ask(port, &format!("GET http://api.example.com/redirect HTTP/1.1\r\nHost: api.example.com\r\n{PROBE_HEADER}: {marker}\r\n\r\n")).await;
    assert_eq!(status(&head), 302, "the redirect is the client's: {head}");
    assert!(head.contains("169.254.169.254"), "passed back as it is: {head}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(seen.lock().unwrap().len(), 1, "never followed by the proxy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_runs_proxy_stops_accepting_and_ends_its_tunnels() {
    let egress = proxy(&["api.example.com"], test_net(echo_upstream().await));
    let port = egress.port().unwrap();
    let (head, mut stream) = ask(port, "CONNECT api.example.com:443 HTTP/1.1\r\n\r\n").await;
    assert_eq!(status(&head), 200, "{head}");
    drop(egress);
    let mut byte = [0u8; 1];
    let ended = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte)).await.expect("the tunnel ends at once");
    assert!(matches!(ended, Ok(0) | Err(_)), "{ended:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err(), "nothing listens once dropped");
}

#[test]
fn the_seatbelt_rules_deny_every_connection_program_keychain_and_resolver_but_the_runs_own() {
    let exec = ExecAllow { files: vec![PathBuf::from("/opt/pill/integrations/installs/gh/2.0/bin/gh"), PathBuf::from("/usr/bin/env")], dirs: vec![PathBuf::from("/opt/homebrew/Cellar/node/22.1.0")], ..ExecAllow::default() };
    let rules = seatbelt_rules(Some(41234), &[], &exec);
    for rule in ["(deny network-outbound)\n", "(deny network-inbound)\n", "(deny network-bind)\n", "(allow network-outbound (remote tcp \"localhost:41234\"))\n", "(deny process-exec*)\n"] {
        assert!(rules.contains(rule), "{rule}: {rules}");
    }
    let deny_out = rules.find("(deny network-outbound)").unwrap();
    assert!(deny_out < rules.find("(allow network-outbound").unwrap(), "denied, then its proxy alone allowed: {rules}");
    assert!(rules.find("(deny process-exec*)").unwrap() < rules.find("(allow process-exec*").unwrap(), "{rules}");
    for name in KEYCHAIN_SERVICES.iter().chain(DNS_SERVICES) {
        assert!(rules.contains(&format!("(global-name \"{name}\")")), "{name}: {rules}");
    }
    assert!(!rules.contains("trustd"), "TLS trust stays reachable: {rules}");
    assert!(rules.contains("(literal \"/opt/pill/integrations/installs/gh/2.0/bin/gh\")") && rules.contains("(literal \"/usr/bin/env\")") && rules.contains("(subpath \"/opt/homebrew/Cellar/node/22.1.0\")"), "{rules}");
    assert!(!rules.contains("(subpath \"/usr/bin\")") && !rules.contains("(subpath \"/opt/homebrew/bin\")"), "never a shared bin: {rules}");
    let offline = seatbelt_rules(None, &[], &exec);
    assert!(!offline.contains("allow network"), "no connection at all: {offline}");
    // In the whole profile: after its files', HOME never moved, the
    // system's Keychains never read.
    let confine = crate::integrations::Confine {
        write: vec![PathBuf::from("/srv/pill/integrations/runs/abc")],
        read: vec![PathBuf::from("/opt/homebrew/bin")],
        private: vec![PathBuf::from("/Users/a"), PathBuf::from("/Library/Keychains"), PathBuf::from("/srv/pill")],
        exec_files: exec.files.clone(),
        exec_dirs: exec.dirs.clone(),
        proxy_port: Some(41234),
        ..Default::default()
    };
    let profile = crate::integrations::seatbelt_profile(&confine);
    assert!(profile.ends_with(&rules) || profile.ends_with(&seatbelt_rules(Some(41234), &[], &exec)), "{profile}");
    assert!(profile.find("(allow file-read* ").unwrap() < profile.find("(deny network-outbound)").unwrap(), "{profile}");
    assert!(profile.contains("(subpath \"/Library/Keychains\")") && !profile.contains("HOME"), "{profile}");
}

/// [`seatbelt_rules`] for `sockets` as they are now.
#[cfg(unix)]
fn found_rules(port: Option<u16>, sockets: &[PathBuf], exec: &ExecAllow) -> String {
    seatbelt_rules(port, &LocalSockets::found(sockets).named, exec)
}

/// One local socket is let out to by its exact path, after every denial,
/// and nothing else of the rules moves; with none, they are as they were.
#[cfg(unix)]
#[test]
fn the_seatbelt_rules_let_out_to_a_listed_socket_by_its_exact_path_alone() {
    let dir = scratch("sock-rules");
    let store = dir.join("store");
    std::fs::create_dir_all(&store).unwrap();
    let exec = ExecAllow { files: vec![PathBuf::from("/opt/pill/bin/wacli")], ..ExecAllow::default() };
    let socket = store.join(".send.sock");
    let rule = format!("(allow network-outbound (literal \"{}\"))\n", socket.display());
    for port in [None, Some(41234)] {
        let without = found_rules(port, &[], &exec);
        assert!(!without.contains(".send.sock") && without.matches("(allow network").count() == usize::from(port.is_some()), "{without}");
        // Not there yet, then there; listed twice, said once.
        for there in [false, true] {
            if there {
                std::fs::write(&socket, "").unwrap();
            }
            let with = found_rules(port, &[socket.clone(), socket.clone()], &exec);
            assert_eq!(with.matches(&rule).count(), 1, "{with}");
            // With it, no hard link is made; without, that is not said.
            assert!(with.contains(&format!("{rule}(deny file-link)\n")) && !without.contains("file-link"), "{with}");
            assert_eq!(with.replace(&rule, "").replace("(deny file-link)\n", ""), without, "nothing else moves");
            for denied in ["(deny network-outbound)\n", "(deny network-inbound)\n", "(deny network-bind)\n"] {
                assert!(with.find(denied).unwrap() < with.find(&rule).unwrap(), "{denied}: {with}");
            }
        }
        std::fs::remove_file(&socket).unwrap();
    }
    // A folder reached through a link: named both ways, the socket's own
    // name after each.
    let linked = dir.join("linked");
    std::os::unix::fs::symlink(&store, &linked).unwrap();
    let both = found_rules(None, &[linked.join(".send.sock")], &exec);
    assert!(both.contains(&rule) && both.contains(&format!("(literal \"{}\")", linked.join(".send.sock").display())), "{both}");
    assert_eq!(both.matches("(allow network").count(), 2, "{both}");
    // The whole profile says it too, and only for a run that has one.
    let confine = crate::integrations::Confine { write: vec![store.clone()], unix_sockets: LocalSockets::found(std::slice::from_ref(&socket)), ..Default::default() };
    let profile = crate::integrations::seatbelt_profile(&confine);
    assert!(profile.contains(&rule) && profile.contains("(deny file-link)\n"), "{profile}");
    let without = crate::integrations::seatbelt_profile(&crate::integrations::Confine { unix_sockets: LocalSockets::default(), ..confine });
    assert!(!without.contains("(allow network") && !without.contains("file-link"), "{without}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A socket that is a link, or whose path is not a plain absolute one, is
/// never let out to: neither it nor what it leads to.
#[cfg(unix)]
#[test]
fn the_seatbelt_rules_never_follow_a_sockets_link_nor_take_an_odd_path() {
    use std::os::unix::ffi::OsStringExt;
    let dir = scratch("sock-odd");
    let (store, outside) = (dir.join("store"), dir.join("outside"));
    for folder in [&store, &outside] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(outside.join("host.sock"), "").unwrap();
    let exec = ExecAllow::default();
    let none = found_rules(None, &[], &exec);
    let socket = store.join(".send.sock");
    // To a socket there is, and to none.
    for target in [outside.join("host.sock"), outside.join("gone.sock")] {
        std::os::unix::fs::symlink(&target, &socket).unwrap();
        assert_eq!(found_rules(None, std::slice::from_ref(&socket), &exec), none, "{}", target.display());
        std::fs::remove_file(&socket).unwrap();
    }
    // A second name for a socket elsewhere, till that is its only one; and
    // the same through a link to its folder.
    std::fs::hard_link(outside.join("host.sock"), &socket).unwrap();
    std::os::unix::fs::symlink(&store, dir.join("linked")).unwrap();
    for named in [socket.clone(), dir.join("linked/.send.sock")] {
        assert_eq!(found_rules(None, std::slice::from_ref(&named), &exec), none, "a hard link: {}", named.display());
    }
    std::fs::remove_file(&socket).unwrap();
    assert_ne!(found_rules(None, std::slice::from_ref(&socket), &exec), none, "gone: its name alone");
    // One that cannot be looked at: a folder that is a file, links in a ring.
    std::os::unix::fs::symlink(dir.join("ring"), dir.join("ring")).unwrap();
    for unseen in [outside.join("host.sock/.send.sock"), dir.join("ring/.send.sock")] {
        assert_eq!(found_rules(None, std::slice::from_ref(&unseen), &exec), none, "{}", unseen.display());
    }
    // A last `/`: past a link to a folder too, which `lstat` then follows.
    std::os::unix::fs::symlink(&outside, store.join("to-folder")).unwrap();
    let not_utf8 = PathBuf::from(OsString::from_vec([store.as_os_str().as_encoded_bytes(), b"/\xff.sock"].concat()));
    for odd in [
        PathBuf::from(".send.sock"),
        PathBuf::from("store/.send.sock"),
        PathBuf::from("/"),
        PathBuf::new(),
        store.join(".."),
        store.join("../outside/host.sock"),
        store.join("a\nb.sock"),
        store.join("a\rb.sock"),
        store.join("a\0b.sock"),
        dir.join("st\nore/.send.sock"),
        PathBuf::from(format!("{}/", socket.display())),
        PathBuf::from(format!("{}/.", socket.display())),
        PathBuf::from(format!("{}/to-folder/", store.display())),
        not_utf8,
    ] {
        assert_eq!(found_rules(None, std::slice::from_ref(&odd), &exec), none, "{odd:?}");
    }
    // A folder whose real name breaks the line, reached by a plain one: the
    // plain one alone is named.
    let broken = dir.join("bro\nken");
    std::fs::create_dir_all(&broken).unwrap();
    std::os::unix::fs::symlink(&broken, dir.join("plain")).unwrap();
    let rules = found_rules(None, &[dir.join("plain/.send.sock")], &exec);
    assert_eq!(rules.matches("(allow network").count(), 1, "{rules}");
    assert_eq!(rules.lines().count(), none.lines().count() + 2, "it and no hard link: {rules}");
    // A quote is escaped, never the end of the rule's string.
    let quote = found_rules(None, &[dir.join("q\"/.send.sock")], &exec);
    assert!(quote.contains("/q\\\"/.send.sock\"))\n"), "{quote}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Live: under the whole profile, a run connects to its one listed socket,
/// and to no other in the same folder or on the host, binds none, and gains
/// nothing by putting a link of either kind to another in its place. The
/// others are ones it may look at, so it is the network's rules that refuse
/// them; one in a private folder is refused too.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_under_seatbelt_allows_only_listed_unix_socket() {
    use std::os::unix::net::UnixListener;
    /// A folder, gone when dropped, a failed run's included.
    struct Removed(PathBuf);
    impl Drop for Removed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    // Short paths: a socket's is at most 104 bytes on macOS.
    let dir = Removed(PathBuf::from(format!("/private/tmp/pw-{}", &id[..8])));
    let (store, private, readable) = (dir.0.join("store"), dir.0.join("private"), dir.0.join("host"));
    for folder in [&store, &private, &readable] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let listen = |at: &Path| {
        let listener = UnixListener::bind(at).unwrap();
        listener.set_nonblocking(true).unwrap();
        listener
    };
    let (socket, other, outside, hidden) = (store.join(".send.sock"), store.join("other.sock"), readable.join("host.sock"), private.join("host.sock"));
    let others = [&other, &outside, &hidden].map(|at| (at.clone(), listen(at)));
    let exe = std::env::current_exe().unwrap();
    let path = OsString::from("/usr/bin:/bin");
    let write = vec![store.clone()];
    let exec = exec_allow(&exe, &[], &path, &dir.0, None, &write);
    let confine = crate::integrations::Confine { write, private: vec![private.clone()], exec_files: exec.files, exec_dirs: exec.dirs, unix_sockets: LocalSockets::found(std::slice::from_ref(&socket)), ..Default::default() };
    // As a run made ready now has it.
    let made = || crate::integrations::seatbelt_profile(&crate::integrations::Confine { unix_sockets: LocalSockets::found(std::slice::from_ref(&socket)), ..confine.clone() });
    let probe = |profile: String, actions: Vec<String>| {
        let mut command = tokio::process::Command::new("/usr/bin/sandbox-exec");
        command.arg("-p").arg(profile).arg(&exe).args(["--exact", "integration_egress::tests::probe_child", "--nocapture", "--test-threads=1"]);
        command.env_clear().env("PILL_EGRESS_PROBE", actions.join(";")).env("PATH", &path).current_dir(&store).stdin(std::process::Stdio::null()).kill_on_drop(true);
        async move {
            let out = tokio::time::timeout(Duration::from_secs(60), command.output()).await.expect("the probe ends").unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            eprintln!("listed socket: {} {stdout}{}", out.status, String::from_utf8_lossy(&out.stderr));
            probe_said(&stdout)
        }
    };
    type Said = std::collections::BTreeMap<String, String>;
    let ran = |said: &Said, action: &str| assert_eq!(said.get(action).map(String::as_str), Some("ok"), "{action}: {said:?}");
    let refused = |said: &Said, action: &str| {
        let result = said.get(action).unwrap_or_else(|| panic!("the probe said nothing of {action}: {said:?}"));
        assert!(result.starts_with("denied:") && result.contains("Operation not permitted"), "{action}: {said:?}");
    };
    let connect = |at: &Path| format!("unix:{}", at.display());
    let look = |at: &Path| format!("lstat:{}", at.display());
    let listed = connect(&socket);

    let sync = listen(&socket);
    let profile = made();
    let bind = format!("bind_unix:{}", store.join("own.sock").display());
    let said = probe(profile.clone(), vec![listed.clone(), connect(&other), connect(&outside), connect(&hidden), bind.clone(), look(&other), look(&outside), look(&hidden)]).await;
    ran(&said, &listed);
    assert!(sync.accept().is_ok(), "the listed one was reached");
    for action in [connect(&other), connect(&outside), connect(&hidden), bind, look(&hidden)] {
        refused(&said, &action);
    }
    // Neither is hidden from it: only the network's rules refuse them.
    for seen in [&other, &outside] {
        ran(&said, &look(seen));
    }
    // Unlisted, the same socket is refused.
    let unlisted = crate::integrations::seatbelt_profile(&crate::integrations::Confine { unix_sockets: LocalSockets::default(), ..confine.clone() });
    refused(&probe(unlisted, vec![listed.clone()]).await, &listed);

    drop(sync);
    for from in [&other, &outside] {
        // The run itself puts a link to another in the listed one's place.
        let _ = std::fs::remove_file(&socket);
        let sync = listen(&socket);
        let swap = format!("soft_link:{}>{}", from.display(), socket.display());
        let said = probe(profile.clone(), vec![swap.clone(), listed.clone()]).await;
        ran(&said, &swap);
        refused(&said, &listed);
        assert!(!made().contains("(allow network"), "a profile made after does not name it");
        refused(&probe(made(), vec![listed.clone()]).await, &listed);
        drop(sync);

        // A hard link: never made, so there is nothing there to connect to.
        std::fs::remove_file(&socket).unwrap();
        let sync = listen(&socket);
        let swap = format!("hard_link:{}>{}", from.display(), socket.display());
        let said = probe(profile.clone(), vec![swap.clone(), listed.clone()]).await;
        refused(&said, &swap);
        assert!(said[&listed].starts_with("denied:"), "{said:?}");
        assert!(std::fs::symlink_metadata(&socket).is_err(), "no link was made");
        drop(sync);
        // The system itself makes one, so it was the sandbox that refused;
        // and a profile made after does not name it.
        std::fs::hard_link(from, &socket).unwrap();
        assert!(!made().contains("(allow network"), "a profile made after does not name it");
        refused(&probe(made(), vec![listed.clone()]).await, &listed);
    }
    for (at, listener) in &others {
        assert!(listener.accept().is_err(), "{} was reached", at.display());
    }
}

/// A listed socket in a folder the run may not read (the person's home) is
/// looked up, with each folder and link above it; that folder is never read
/// or listed, and nothing beside the socket is named.
#[cfg(unix)]
#[test]
fn a_listed_socket_in_a_denied_folder_is_looked_up_alone() {
    let dir = std::fs::canonicalize(scratch("sock-denied")).unwrap();
    let (run, home) = (dir.join("run"), dir.join("home"));
    let (daemon, elsewhere) = (home.join(".daemon"), dir.join("else/where"));
    for folder in [&run, &daemon, &elsewhere] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(daemon.join("secret.txt"), "").unwrap();
    std::os::unix::fs::symlink(&elsewhere, home.join(".linked")).unwrap();
    let (socket, linked) = (daemon.join("app.sock"), home.join(".linked/app.sock"));
    let confine = crate::integrations::Confine { write: vec![run.clone()], private: vec![home.clone()], unix_sockets: LocalSockets::found(&[socket.clone(), linked.clone()]), ..Default::default() };
    let profile = crate::integrations::seatbelt_profile(&confine);
    let line = |start: &str| profile.lines().find(|line| line.starts_with(start)).unwrap_or_else(|| panic!("{start}: {profile}")).to_owned();
    let literal = |path: &Path| format!("(literal \"{}\")", path.display());
    let metadata = line("(allow file-read-metadata");
    for looked_up in [&socket, &daemon, &home, &dir, &linked, &home.join(".linked"), &elsewhere.join("app.sock"), &elsewhere, &dir.join("else")] {
        assert!(metadata.contains(&literal(looked_up)), "{}: {metadata}", looked_up.display());
    }
    assert!(!profile.contains("secret.txt"), "{profile}");
    let read = line("(allow file-read* ");
    for unread in [&home, &elsewhere] {
        assert!(!read.contains(unread.to_str().unwrap()), "never read: {read}");
    }
    assert!(line("(deny file-read* ").contains(&format!("(subpath \"{}\")", home.display())));
    let writes = line("(allow file-write* ");
    assert!(!writes.contains(home.to_str().unwrap()) && !writes.contains(elsewhere.to_str().unwrap()), "{writes}");
    for reached in [&socket, &linked, &elsewhere.join("app.sock")] {
        assert!(profile.contains(&format!("(allow network-outbound {})\n", literal(reached))), "{}: {profile}", reached.display());
    }
    assert_eq!(profile.matches("(allow network").count(), 3, "{profile}");
    assert!(profile.contains("(deny file-link)\n"));
    // Without one, the home is not even looked up.
    let without = crate::integrations::seatbelt_profile(&crate::integrations::Confine { unix_sockets: LocalSockets::default(), ..confine });
    assert!(!without.contains(".daemon") && !without.contains(".linked") && !without.contains(&literal(&home)), "{without}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Live: a listed socket in the person's home, which the run may not read, is
/// looked up, connected to and answers; the socket and the file beside it stay
/// out of reach, their folder is not listed, and no hard link is made.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_under_seatbelt_a_listed_socket_in_a_denied_home_is_reached_alone() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    let id = uuid::Uuid::new_v4().simple().to_string();
    // Short paths: a socket's is at most 104 bytes on macOS.
    let dir = PathBuf::from(format!("/private/tmp/ph-{}", &id[..8]));
    let (run, daemon) = (dir.join("run"), dir.join("home/.daemon"));
    for folder in [&run, &daemon] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let (socket, other, secret) = (daemon.join("app.sock"), daemon.join("other.sock"), daemon.join("secret.txt"));
    std::fs::write(&secret, "secret").unwrap();
    let echo = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        for mut stream in echo.incoming().flatten() {
            let mut said = [0u8; 4];
            if stream.read_exact(&mut said).is_ok() {
                let _ = stream.write_all(&said);
            }
        }
    });
    let unlisted = UnixListener::bind(&other).unwrap();
    unlisted.set_nonblocking(true).unwrap();
    let exe = std::env::current_exe().unwrap();
    let path = OsString::from("/usr/bin:/bin");
    let write = vec![run.clone()];
    let exec = exec_allow(&exe, &[], &path, &dir, None, &write);
    let confine = crate::integrations::Confine { write, private: vec![dir.join("home")], exec_files: exec.files, exec_dirs: exec.dirs, unix_sockets: LocalSockets::found(std::slice::from_ref(&socket)), ..Default::default() };
    let at = |kind: &str, path: &Path| format!("{kind}:{}", path.display());
    let (reached, seen) = (at("unix_echo", &socket), at("lstat", &socket));
    let onto = format!("hard_link:{}>{}", other.display(), socket.display());
    let away = format!("new_link:{}>{}", socket.display(), run.join("mine.sock").display());
    let refused = [at("unix", &other), at("read", &secret), at("list", &daemon), away];
    let actions: Vec<String> = [reached.clone(), seen.clone()].into_iter().chain(refused.clone()).chain([onto.clone()]).collect();
    let mut command = tokio::process::Command::new("/usr/bin/sandbox-exec");
    command.arg("-p").arg(crate::integrations::seatbelt_profile(&confine)).arg(&exe).args(["--exact", "integration_egress::tests::probe_child", "--nocapture", "--test-threads=1"]);
    command.env_clear().env("PILL_EGRESS_PROBE", actions.join(";")).env("PATH", &path).current_dir(&run).stdin(std::process::Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(60), command.output()).await.expect("the probe ends").unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    eprintln!("a socket in a denied home: {} {stdout}{}", out.status, String::from_utf8_lossy(&out.stderr));
    let said = probe_said(&stdout);
    for action in [&reached, &seen] {
        assert_eq!(said.get(action).map(String::as_str), Some("ok"), "{action}: {said:?}");
    }
    for action in &refused {
        assert!(said[action].starts_with("denied:") && said[action].contains("Operation not permitted"), "{action}: {said:?}");
    }
    assert_ne!(said[&onto], "ok", "{said:?}");
    assert!(socket.exists() && !run.join("mine.sock").exists() && unlisted.accept().is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Live: a listed socket whose folder is a link is reached by the path the
/// manifest writes. With the link moved to another folder once the profile
/// is made, the socket there is not reached by that path nor by its own, and
/// the one that was checked still is by its own.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_under_seatbelt_a_listed_socket_through_a_linked_folder_is_held_to_where_it_led() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    let id = uuid::Uuid::new_v4().simple().to_string();
    // Short paths: a socket's is at most 104 bytes on macOS.
    let dir = PathBuf::from(format!("/private/tmp/pl-{}", &id[..8]));
    let (run, home) = (dir.join("run"), dir.join("home"));
    let (daemon, kept, linked) = (home.join(".daemon"), home.join(".kept"), home.join(".linked"));
    for folder in [&run, &daemon, &kept] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::os::unix::fs::symlink(&daemon, &linked).unwrap();
    let echo = UnixListener::bind(daemon.join("app.sock")).unwrap();
    std::thread::spawn(move || {
        for mut stream in echo.incoming().flatten() {
            let mut said = [0u8; 4];
            if stream.read_exact(&mut said).is_ok() {
                let _ = stream.write_all(&said);
            }
        }
    });
    let other = UnixListener::bind(kept.join("app.sock")).unwrap();
    other.set_nonblocking(true).unwrap();
    let exe = std::env::current_exe().unwrap();
    let path = OsString::from("/usr/bin:/bin");
    let write = vec![run.clone()];
    let exec = exec_allow(&exe, &[], &path, &dir, None, &write);
    let unix_sockets = crate::integrations::resolve_declared_unix_sockets(&["~/.linked/app.sock".into()], Some(&home), std::slice::from_ref(&kept)).unwrap();
    let confine = crate::integrations::Confine { write, private: vec![home.clone()], exec_files: exec.files, exec_dirs: exec.dirs, unix_sockets, ..Default::default() };
    let profile = crate::integrations::seatbelt_profile(&confine);
    let at = |kind: &str, folder: &Path| format!("{kind}:{}", folder.join("app.sock").display());
    let probe = |actions: Vec<String>| {
        let mut command = tokio::process::Command::new("/usr/bin/sandbox-exec");
        command.arg("-p").arg(&profile).arg(&exe).args(["--exact", "integration_egress::tests::probe_child", "--nocapture", "--test-threads=1"]);
        command.env_clear().env("PILL_EGRESS_PROBE", actions.join(";")).env("PATH", &path).current_dir(&run).stdin(std::process::Stdio::null()).kill_on_drop(true);
        async move {
            let out = tokio::time::timeout(Duration::from_secs(60), command.output()).await.expect("the probe ends").unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            eprintln!("a socket through a link: {} {stdout}{}", out.status, String::from_utf8_lossy(&out.stderr));
            probe_said(&stdout)
        }
    };
    let (by_link, by_name, moved) = (at("unix_echo", &linked), at("unix_echo", &daemon), at("unix", &kept));
    let said = probe(vec![by_link.clone(), by_name.clone(), moved.clone()]).await;
    assert_eq!((said[&by_link].as_str(), said[&by_name].as_str()), ("ok", "ok"), "{said:?}");
    assert!(said[&moved].contains("Operation not permitted"), "{said:?}");

    std::fs::remove_file(&linked).unwrap();
    std::os::unix::fs::symlink(&kept, &linked).unwrap();
    let said = probe(vec![by_link.clone(), by_name.clone(), moved.clone()]).await;
    assert!(said[&by_link].starts_with("denied:") && said[&moved].contains("Operation not permitted"), "{said:?}");
    assert_eq!(said[&by_name], "ok", "{said:?}");
    assert!(other.accept().is_err(), "the one it was moved to was reached");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#18273` S3-1: a program reached through a chain of links, one of them
/// in a denied folder (`~/.local/bin/node` → `~/.hermes` → `/Volumes/…`),
/// gets each link and the folders above it looked up alone
/// (`file-read-metadata`); the denied folder is never read or listed.
#[cfg(unix)]
#[test]
fn a_chain_of_links_through_a_denied_folder_is_looked_up_never_read() {
    let dir = scratch("hops");
    let (run, private, real) = (dir.join("run"), dir.join("private"), dir.join("real/bin"));
    for folder in [&run, &private, &real] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(real.join("tool"), "").unwrap();
    std::fs::write(private.join("sibling"), "secret").unwrap();
    // run/hop1 → private/hop2 → real/bin/tool, and private/dirlink → real.
    std::os::unix::fs::symlink(real.join("tool"), private.join("hop2")).unwrap();
    std::os::unix::fs::symlink(private.join("hop2"), run.join("hop1")).unwrap();
    std::os::unix::fs::symlink(dir.join("real"), private.join("dirlink")).unwrap();
    let hops = crate::integrations::symlink_hops(&run.join("hop1"));
    assert_eq!(hops, vec![run.join("hop1"), private.join("hop2"), private.join("hop2"), real.join("tool")].into_iter().fold(Vec::new(), |mut out, p| {
        if !out.contains(&p) {
            out.push(p);
        }
        out
    }));
    let through_dir = crate::integrations::symlink_hops(&private.join("dirlink/bin/tool"));
    assert_eq!(through_dir, vec![private.join("dirlink"), real.join("tool")], "a link in the middle, the rest kept");
    assert!(crate::integrations::symlink_hops(&real.join("tool")).is_empty(), "no link, no hop");
    let confine = crate::integrations::Confine { write: vec![run.clone()], private: vec![private.clone()], exec_files: vec![run.join("hop1"), real.join("tool")], ..Default::default() };
    let profile = crate::integrations::seatbelt_profile(&confine);
    let metadata = profile.lines().find(|line| line.starts_with("(allow file-read-metadata")).unwrap();
    assert!(metadata.contains(&format!("(literal \"{}\")", private.join("hop2").display())) && metadata.contains(&format!("(literal \"{}\")", private.display())), "{metadata}");
    let read = profile.lines().find(|line| line.starts_with("(allow file-read* ")).unwrap();
    assert!(!read.contains(&private.display().to_string()), "the denied folder is never read: {read}");
    assert!(!profile.contains(&format!("(subpath \"{}\")", private.display())) || profile.contains(&format!("(deny file-read* (subpath \"{}\")", private.display())), "{profile}");
    assert!(!metadata.contains("sibling"));
    // `#19150` Minor 1: a relative chain (`~/.local/bin/node` →
    // `../../.denied/hop2`, `.denied` itself a link → `../private`) names
    // the folders it really enters, never `bin/../../.denied`.
    let (home, bin) = (dir.join("home"), dir.join("home/.local/bin"));
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink("../private", home.join(".denied")).unwrap();
    std::os::unix::fs::symlink("../../.denied/hop2", bin.join("node")).unwrap();
    let relative = crate::integrations::symlink_hops(&bin.join("node"));
    assert_eq!(relative, vec![bin.join("node"), home.join(".denied/hop2"), home.join(".denied"), private.join("hop2"), real.join("tool")], "each hop normalized");
    assert!(relative.iter().all(|hop| hop.components().all(|part| !matches!(part, std::path::Component::ParentDir | std::path::Component::CurDir))), "{relative:?}");
    let confine = crate::integrations::Confine { write: vec![run.clone()], private: vec![private.clone()], exec_files: vec![bin.join("node"), real.join("tool")], ..Default::default() };
    let profile = crate::integrations::seatbelt_profile(&confine);
    let metadata = profile.lines().find(|line| line.starts_with("(allow file-read-metadata")).unwrap();
    for looked_up in [home.join(".denied"), home.join(".denied/hop2"), private.join("hop2"), private.clone()] {
        assert!(metadata.contains(&format!("(literal \"{}\")", looked_up.display())), "{} is looked up: {metadata}", looked_up.display());
    }
    assert!(!metadata.contains("/../") && !metadata.contains("/./"), "{metadata}");
    let read = profile.lines().find(|line| line.starts_with("(allow file-read* ")).unwrap();
    assert!(!read.contains(&private.display().to_string()) && !read.contains(".denied"), "the denied folder is never read: {read}");
    let denied = profile.lines().find(|line| line.starts_with("(deny file-read* ")).unwrap();
    assert!(denied.contains(&format!("(subpath \"{}\")", private.display())), "{profile}");
    let _ = std::fs::remove_dir_all(dir);
}

/// `#18273` S3-1 live: on macOS a program run through a link in a denied
/// folder runs, and a file beside that link stays unread.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_under_seatbelt_a_two_hop_link_through_a_denied_folder_runs() {
    let dir = scratch("live-hops");
    let (run, private) = (dir.join("run"), dir.join("private"));
    std::fs::create_dir_all(&run).unwrap();
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("sibling"), "secret").unwrap();
    let exe = std::env::current_exe().unwrap();
    std::os::unix::fs::symlink(&exe, private.join("hop2")).unwrap();
    std::os::unix::fs::symlink(private.join("hop2"), run.join("hop1")).unwrap();
    let program = run.join("hop1");
    let path = OsString::from("/usr/bin:/bin");
    let exec = exec_allow(&program, &[], &path, &dir, None, std::slice::from_ref(&run));
    let read: Vec<PathBuf> = exe.parent().into_iter().map(Path::to_path_buf).collect();
    let confine = crate::integrations::Confine { write: vec![run.clone()], read, private: vec![private.clone()], exec_files: exec.files, exec_dirs: exec.dirs, ..Default::default() };
    let sibling = format!("read:{}", private.join("sibling").display());
    let out = tokio::process::Command::new("/usr/bin/sandbox-exec")
        .arg("-p")
        .arg(crate::integrations::seatbelt_profile(&confine))
        .arg(&program)
        .args(["--exact", "integration_egress::tests::probe_child", "--nocapture", "--test-threads=1"])
        .env_clear()
        .env("PILL_EGRESS_PROBE", &sibling)
        .env("PATH", &path)
        .current_dir(&run)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(60), out).await.expect("it ends").unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    eprintln!("two hops: {} {stdout} {}", out.status, String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "the program behind two links ran: {stdout}");
    let said = probe_said(&stdout);
    assert!(said.get(&sibling).is_some_and(|result| result.starts_with("denied:")), "the denied folder's own files stay unread: {said:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_package_is_run_from_its_own_folder_and_never_a_shared_or_written_one() {
    let installs = Path::new("/srv/pill/integrations/installs");
    assert_eq!(package_dir(&installs.join("aws/2.1.0/dist/aws"), installs), Some(installs.join("aws/2.1.0")));
    assert_eq!(package_dir(&installs.join("aws/2.1.0"), installs), None, "the version folder itself is no file in it");
    assert_eq!(package_dir(Path::new("/opt/homebrew/Cellar/node/22.1.0/bin/node"), installs), Some(PathBuf::from("/opt/homebrew/Cellar/node/22.1.0")));
    assert_eq!(package_dir(Path::new("/usr/local/lib/node_modules/vercel/dist/index.js"), installs), Some(PathBuf::from("/usr/local/lib/node_modules/vercel")));
    assert_eq!(package_dir(Path::new("/usr/local/lib/node_modules/@scope/cli/bin/cli.js"), installs), Some(PathBuf::from("/usr/local/lib/node_modules/@scope/cli")));
    assert_eq!(package_dir(Path::new("/usr/bin/gh"), installs), None);
    let dir = scratch("venv");
    std::fs::create_dir_all(dir.join("venv/bin")).unwrap();
    std::fs::write(dir.join("venv/pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    assert_eq!(package_dir(&dir.join("venv/bin/tool"), installs), Some(dir.join("venv")));

    // A script in pill's own `bin` with `#!/usr/bin/env sh`: itself, env
    // and the shell env runs, and (Linux) their loader; no folder, its own
    // `bin` and temporary ones never.
    let data = dir.join("data");
    let bin = data.join("integrations/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("tool"), "#!/usr/bin/env sh\necho hi\n").unwrap();
    let path = OsString::from("/usr/bin:/bin");
    let allowed = exec_allow(&bin.join("tool"), &[], &path, &data, None, &[dir.join("runs/x")]);
    assert!(allowed.files.contains(&bin.join("tool")) && allowed.files.iter().any(|f| f.ends_with("env")), "{allowed:?}");
    assert!(allowed.files.iter().any(|f| f.file_name().is_some_and(|n| n.to_string_lossy().contains("sh"))), "env's target: {allowed:?}");
    assert!(allowed.dirs.is_empty(), "nothing under a temporary folder or a shared bin: {allowed:?}");
    let shared = shared_bin_dirs(&data, &path, Some(Path::new("/home/a")));
    for bin_dir in [bin.clone(), PathBuf::from("/usr/bin"), PathBuf::from("/bin"), PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/home/a/.local/bin"), PathBuf::from("/home/a/.cargo/bin")] {
        assert!(shared.contains(&bin_dir), "{bin_dir:?}: {shared:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `#18273`: a manifest's helper programs (`runtime.exec_helpers`) are
/// checked again on the node, found on its `PATH` and held as the program
/// is; a shell under a helper's name, one in a folder the run writes or a
/// temporary one, and one not installed refuse the run.
#[cfg(unix)]
#[test]
fn a_runs_helpers_are_found_checked_and_held_as_its_program_is() {
    let dir = scratch("helpers");
    // A tool of its own on the `PATH`: the system's `cat` may be one file with
    // `env` (Ubuntu since 25.10).
    let tools = beside("helper-tools");
    crate::test_files::write_executable(&tools.join("cat"), "a program");
    let path = std::env::join_paths([&tools, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let own = dir.join("no-own-bin");
    // Found, as named.
    let cat = helpers_found(&hosts(&["cat", "cat"]), &own, &path, &[], &[], None).unwrap();
    assert_eq!(cat, [tools.join("cat")], "each once");
    // Checked again here, whatever the hub said.
    for bad in ["sh", "bash", "/usr/bin/cat", "../cat", "env", "ssh", "curl", "security", "xcrun", "npm", ""] {
        assert!(helpers_found(&hosts(&[bad]), &own, &path, &[], &[], None).is_err(), "{bad}");
    }
    assert!(helpers_found(&hosts(&["pill-no-such-helper"]), &own, &path, &[], &[], None).unwrap_err().contains("not installed"));
    assert!(helpers_found(&vec!["cat".to_owned(); 9], &own, &path, &[], &[], None).is_err(), "at most eight");
    // A helper's name linked to a shell: its real name is refused.
    let linked = dir.join("linked");
    std::fs::create_dir_all(&linked).unwrap();
    let shell = ["/bin/sh", "/usr/bin/sh", "/bin/bash"].into_iter().map(PathBuf::from).find(|shell| shell.exists()).unwrap();
    let real_shell = std::fs::canonicalize(&shell).unwrap();
    std::os::unix::fs::symlink(&real_shell, linked.join("node")).unwrap();
    let linked_path = OsString::from(linked.as_os_str());
    let why = helpers_found(&hosts(&["node"]), &own, &linked_path, &[], &[], None).unwrap_err();
    assert!(why.contains("never a helper") || why.contains("folder"), "{why}");
    // Found in a folder the run writes, or a temporary one: refused.
    let written = dir.join("written");
    std::fs::create_dir_all(&written).unwrap();
    crate::test_files::write_executable(&written.join("pill-helper"), "#!/bin/sh\n");
    let written_path = OsString::from(written.as_os_str());
    assert!(helpers_found(&hosts(&["pill-helper"]), &own, &written_path, std::slice::from_ref(&written), &[], None).unwrap_err().contains("folder a run writes"));
    assert!(helpers_found(&hosts(&["pill-helper"]), &own, &written_path, &[], &[], None).unwrap_err().contains("temporary"), "scratch is under the temporary folder");

    // Held as the program is: the helper file, its interpreter, its
    // package's folder; never its shared `bin` whole.
    let data = dir.join("data");
    let package = PathBuf::from("/opt/pill-test-never/node_modules/pill-helper");
    let program = data.join("integrations/bin/tool");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "").unwrap();
    let allowed = exec_allow(&program, &cat, &path, &data, None, &[]);
    assert!(allowed.files.contains(&cat[0]) && allowed.files.contains(&program), "{allowed:?}");
    assert!(!allowed.dirs.iter().any(|d| d == Path::new("/usr/bin") || d == Path::new("/bin") || *d == tools), "never a shared bin whole: {allowed:?}");
    let without = exec_allow(&program, &[], &path, &data, None, &[]);
    assert!(!without.files.iter().any(|f| f.file_name().is_some_and(|n| n == "cat")), "named only when the manifest names it: {without:?}");
    assert_eq!(package_dir(&package.join("bin/helper.js"), &data.join("integrations/installs")), Some(package));
    let _ = std::fs::remove_dir_all(tools);
    let _ = std::fs::remove_dir_all(dir);
}

/// A secret read through a program (Email's and vdirsyncer's configs, by
/// Pill's own `pill-printenv` or, on a machine from before it, `printenv`):
/// Seatbelt's rules and the exec allowlist name it only when the manifest
/// does, and never another program of the folder it is in.
#[cfg(unix)]
#[test]
fn printenv_is_let_run_only_when_the_manifest_names_it() {
    let dir = scratch("printenv");
    // Files of their own: the system's `printenv` may be one with `env`.
    let tools = beside("printenv-tools");
    for name in ["printenv", "pill-printenv"] {
        crate::test_files::write_executable(&tools.join(name), "a program");
    }
    let path = std::env::join_paths([&tools, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let program = dir.join("integrations/bin/tool");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "").unwrap();
    for name in ["printenv", "pill-printenv"] {
        let found = helpers_found(&hosts(&[name]), &dir.join("no-own-bin"), &path, &[], &[], Some(&tools.join("pill-printenv"))).unwrap();
        let [printenv] = found.as_slice() else { panic!("{found:?}") };
        assert_eq!(*printenv, tools.join(name));
        let named = exec_allow(&program, &found, &path, &dir, None, &[]);
        let without = exec_allow(&program, &[], &path, &dir, None, &[]);
        assert!(named.files.contains(printenv) && !without.files.contains(printenv), "{named:?} {without:?}");
        assert!(!named.dirs.iter().any(|d| printenv.starts_with(d)), "its file alone: {named:?}");
        let literal = format!("(literal {})", quoted(printenv));
        assert!(seatbelt_rules(Some(41234), &[], &named).contains(&literal) && !seatbelt_rules(Some(41234), &[], &without).contains(&literal));
        for other in ["/bin/sh", "/usr/bin/env", "/bin/cat"] {
            assert!(!seatbelt_rules(Some(41234), &[], &named).contains(&format!("\"{other}\"")), "{other}");
        }
    }
    let _ = std::fs::remove_dir_all(tools);
    let _ = std::fs::remove_dir_all(dir);
}

/// Pill's own `pill-printenv` is the one beside `pill-node` alone: never one
/// on the `PATH` or among the node's installs, whatever case it is named in,
/// and refused as any helper is where it is a link to `env` or a shell, one
/// file with `env`, a script, or in a folder the run writes or pill keeps. In
/// a temporary folder it still runs, as `pill-node` does there (an AppImage's
/// mount): that file alone, and no other helper.
#[cfg(unix)]
#[test]
fn pills_own_printenv_is_the_one_beside_the_node_alone() {
    let dir = beside("own-printenv");
    let folder = |name: &str| {
        let made = dir.join(name);
        std::fs::create_dir_all(&made).unwrap();
        made
    };
    let program = |file: &Path| crate::test_files::write_executable(file, "a program");
    let (node, planted, tools) = (folder("node"), folder("planted"), folder("tools"));
    let own = node.join("pill-printenv");
    program(&own);
    program(&planted.join("pill-printenv"));
    program(&tools.join("env"));
    let path = std::env::join_paths([&planted, &tools, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let found = |name: &str, given: Option<&Path>, write: &[PathBuf]| helpers_found(&hosts(&[name]), &planted, &path, write, &[], given);
    for name in ["pill-printenv", "PILL-PRINTENV", "pill-printenv.exe"] {
        assert_eq!(found(name, Some(&own), &[]), Ok(vec![own.clone()]), "{name}");
        let none = found(name, None, &[]).unwrap_err();
        assert!(none.contains("not installed beside pill-node"), "one on the PATH and among the installs is never taken: {none}");
    }
    assert!(found("pill-printenv", Some(&own), std::slice::from_ref(&node)).unwrap_err().contains("folder a run writes"));
    let temporary = scratch("own-printenv");
    let mounted = temporary.join("pill-printenv");
    for name in ["pill-printenv", "other"] {
        program(&temporary.join(name));
    }
    assert!(TEMPORARY.iter().any(|folder| mounted.starts_with(folder)), "{mounted:?}");
    assert_eq!(found("pill-printenv", Some(&mounted), &[]), Ok(vec![mounted.clone()]));
    assert!(found("pill-printenv", Some(&mounted), std::slice::from_ref(&temporary)).unwrap_err().contains("folder a run writes"));
    let guarded = |given: &Path, folder: &Path| helpers_found(&hosts(&["pill-printenv"]), &planted, &path, &[], &[folder.to_path_buf()], Some(given));
    for (given, folder) in [(&mounted, &temporary), (&own, &node)] {
        assert!(guarded(given, folder).unwrap_err().contains("pill's own"), "{given:?}");
    }
    let from = |name: &str, folder: &Path| helpers_found(&hosts(&[name]), &planted, &OsString::from(folder.as_os_str()), &[], &[], Some(&own));
    assert!(from("other", &temporary).unwrap_err().contains("a temporary one"), "any other helper there is refused");
    let shell = std::fs::canonicalize("/bin/sh").unwrap();
    for (at, target) in [("to-env", tools.join("env")), ("to-shell", shell)] {
        let link = folder(at).join("pill-printenv");
        std::os::unix::fs::symlink(target, &link).unwrap();
        assert!(found("pill-printenv", Some(&link), &[]).unwrap_err().contains("never a helper"), "{at}");
    }
    let one_file = folder("one-file").join("pill-printenv");
    std::fs::hard_link(tools.join("env"), &one_file).unwrap();
    assert!(found("pill-printenv", Some(&one_file), &[]).unwrap_err().contains("the same file as env"));
    let script = folder("script").join("pill-printenv");
    crate::test_files::write_executable(&script, "#!/bin/sh\nexit 0\n");
    assert!(found("pill-printenv", Some(&script), &[]).unwrap_err().contains("is a script run by"));

    // Its file alone runs, even where Pill is a package of its own, whose
    // folder any other helper's would open.
    let keg = folder("Cellar/pill/1.0/bin");
    for name in ["pill-printenv", "other"] {
        program(&keg.join(name));
    }
    let tool = dir.join("tool");
    program(&tool);
    let allowed = |helper: &str| exec_allow(&tool, &[keg.join(helper)], &path, &dir.join("data"), None, &[]);
    assert!(allowed("pill-printenv").files.contains(&keg.join("pill-printenv")) && allowed("pill-printenv").dirs.is_empty(), "{:?}", allowed("pill-printenv"));
    assert_eq!(allowed("other").dirs, [dir.join("Cellar/pill/1.0")], "as any other helper's is");
    // In a temporary folder: that very file, unless the run writes there.
    let runs = |program: &Path, helpers: &[&PathBuf], write: &[PathBuf]| exec_allow(program, &helpers.iter().map(|helper| (*helper).clone()).collect::<Vec<_>>(), &path, &dir.join("data"), None, write);
    let held = runs(&tool, &[&mounted, &temporary.join("other")], &[]);
    assert!(held.files.contains(&mounted) && !held.files.contains(&temporary.join("other")) && held.dirs.is_empty(), "{held:?}");
    assert!(!runs(&tool, &[&mounted], std::slice::from_ref(&temporary)).files.contains(&mounted));
    // One of its name that a script's `#!` line runs is not it.
    let script = dir.join("script-tool");
    crate::test_files::write_executable(&script, format!("#!{}\n", mounted.display()));
    for helpers in [&[][..], &[&own]] {
        assert!(!runs(&script, helpers, &[]).files.contains(&mounted), "{helpers:?}");
    }
    let _ = std::fs::remove_dir_all(temporary);
    let _ = std::fs::remove_dir_all(dir);
}

/// A Mac app opened from its download runs from `/private/var/folders`, which
/// no call from elsewhere reads: `pill-printenv` there is looked up, read and
/// run by rules after the ones that deny it (the last that matches wins), and
/// nothing beside it is.
#[cfg(unix)]
#[test]
fn seatbelt_reads_and_runs_pills_own_printenv_from_a_translocated_app() {
    let folder = Path::new("/private/var/folders/ab/cdef/T/AppTranslocation/0E5C/d/PillNode.app/Contents/MacOS");
    let own = folder.join("pill-printenv");
    let private: Vec<PathBuf> = ["/Users/a", "/private/tmp", "/private/var/folders", "/Library/Keychains"].map(PathBuf::from).into();
    let profile = crate::integrations::seatbelt_profile(&crate::integrations::Confine { write: vec![PathBuf::from("/srv/pill/runs/r1")], private, read_files: vec![own.clone()], exec_files: vec![own.clone()], ..Default::default() });
    let at = |start: &str| {
        let lines: Vec<&str> = profile.lines().filter(|line| line.trim_start().starts_with(start)).collect();
        assert_eq!(lines.len(), 1, "{start}: {profile}");
        (profile.find(lines[0]).unwrap(), lines[0].to_owned())
    };
    let ((denied, deny), (looked_up, metadata), (read, reads)) = (at("(deny file-read* "), at("(allow file-read-metadata "), at("(allow file-read* "));
    let ((no_run, _), (run, runs)) = (at("(deny process-exec*)"), at("(allow process-exec* "));
    assert!(deny.contains("(subpath \"/private/var/folders\")"), "{profile}");
    assert!(denied < looked_up && denied < read && no_run < run, "each allowed after what denies it: {profile}");
    assert!(!profile[read + 1..].contains("(deny file-read"), "nothing denies a read again: {profile}");
    let literal = format!("(literal {})", quoted(&own));
    assert!(reads.contains(&literal) && runs.contains(&literal), "{profile}");
    for above in own.ancestors().skip(1) {
        assert!(metadata.contains(&format!("(literal {})", quoted(above))), "{above:?} is looked up: {profile}");
        assert!(!reads.contains(&format!("{})", quoted(above))) && !runs.contains(&format!("{})", quoted(above))), "{above:?} is never read or run from: {profile}");
    }
}

/// Read under Seatbelt as one file: the folders above it are looked up,
/// never read, so a sibling in the same private folder stays unread; and a
/// profile that names none is as it was.
#[cfg(unix)]
#[test]
fn seatbelt_reads_pills_own_printenv_and_nothing_beside_it() {
    let home = beside("seatbelt-home");
    let bin = home.join(".pill/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(home.join("app")).unwrap();
    let own = bin.join("pill-printenv");
    crate::test_files::write_executable(&own, "a program");
    // As it is given, and where it really is.
    std::os::unix::fs::symlink(&bin, home.join("linked")).unwrap();
    let given = home.join("linked/pill-printenv");
    let base = crate::integrations::Confine { write: vec![PathBuf::from("/srv/pill/runs/r1")], private: vec![home.clone()], exec_files: vec![given.clone()], ..Default::default() };
    let with = crate::integrations::seatbelt_profile(&crate::integrations::Confine { read_files: vec![given.clone()], ..base.clone() });
    let without = crate::integrations::seatbelt_profile(&base);
    let line = |profile: &str, start: &str| profile.lines().find(|line| line.trim_start().starts_with(start)).unwrap_or_default().to_owned();
    let (deny, looked_up, read, run) = (line(&with, "(deny file-read*"), line(&with, "(allow file-read-metadata"), line(&with, "(allow file-read* "), line(&with, "(allow process-exec*"));
    assert!(with.find(&deny).unwrap() < with.find(&read).unwrap(), "the last rule that matches wins: {with}");
    for file in [&given, &own] {
        let literal = format!("(literal {})", quoted(file));
        assert!(read.contains(&literal) && run.contains(&literal), "{file:?}: {with}");
    }
    for above in [home.as_path(), &home.join(".pill"), &bin, &home.join("linked")] {
        let name = quoted(above);
        assert!(looked_up.contains(&format!("(literal {name})")), "{above:?} is looked up: {with}");
        assert!(!read.contains(&format!("{name})")) && !run.contains(&format!("{name})")), "{above:?} is never read or run from: {with}");
    }
    assert!(!with.contains(&format!("(subpath {})", quoted(&bin))), "{with}");
    assert!(!line(&without, "(allow file-read* ").contains("(literal "), "{without}");
    let _ = std::fs::remove_dir_all(home);
}

/// `#72401` P2-1: a `printenv` that is one file with `env` (`coreutils`,
/// BusyBox) would let the run start anything through it: refused by the
/// name its link leads to, and by the file itself when a hard link gives it
/// a harmless one, as a script's interpreter too. A file apart still
/// passes, as the system's own does where it is one.
#[cfg(unix)]
#[test]
fn a_helper_that_is_one_file_with_env_refuses_the_run() {
    // Never a temporary folder: beside this test program, as an install is.
    let dir = std::env::current_exe().unwrap().parent().unwrap().join(format!("pill-multicall-{}", uuid::Uuid::new_v4().simple()));
    let folder = |name: &str| {
        let made = dir.join(name);
        std::fs::create_dir_all(&made).unwrap();
        made
    };
    let (linked, renamed, apart, tools) = (folder("linked"), folder("renamed"), folder("apart"), folder("tools"));
    // No `#!` line: a program, as far as a helper's check reads it.
    let program = |file: &Path| crate::test_files::write_executable(file, "multicall");
    // BusyBox's way (Alpine): `printenv` a link to the one program, by its own
    // name.
    program(&tools.join("coreutils"));
    std::os::unix::fs::symlink(tools.join("coreutils"), linked.join("printenv")).unwrap();
    // Ubuntu's way since 25.10: hard links to one file, each named for its
    // program and none for the whole (`/usr/bin/printenv` leads to
    // `/usr/lib/cargo/bin/coreutils/printenv`, one file with `.../env`).
    program(&tools.join("env"));
    std::fs::hard_link(tools.join("env"), renamed.join("printenv")).unwrap();
    crate::test_files::write_executable(&renamed.join("pill-script"), format!("#!{}\n", renamed.join("printenv").display()));
    program(&apart.join("printenv"));
    program(&apart.join("pill-printenv"));
    let search = |first: &Path| std::env::join_paths([first, &tools, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let found = |name: &str, first: &Path| helpers_found(&hosts(&[name]), &dir.join("no-own-bin"), &search(first), &[], &[], None);
    let by_name = found("printenv", &linked);
    let own_name = found("coreutils", &linked);
    let by_file = found("printenv", &renamed);
    let script = found("pill-script", &renamed);
    let passes = found("printenv", &apart);
    // Pill's own, on a machine whose `printenv` is one file with `env`.
    let pills = helpers_found(&hosts(&["pill-printenv"]), &dir.join("no-own-bin"), &search(&renamed), &[], &[], Some(&apart.join("pill-printenv")));
    let systems = helpers_found(&hosts(&["printenv"]), &dir.join("no-own-bin"), &OsString::from("/usr/bin:/bin"), &[], &[], None);
    // Whether this machine's own is, told apart from the check itself.
    let file = |name: &str| ["/usr/bin", "/bin"].iter().find_map(|at| std::fs::metadata(Path::new(at).join(name)).ok()).map(|meta| std::os::unix::fs::MetadataExt::dev(&meta).to_string() + ":" + &std::os::unix::fs::MetadataExt::ino(&meta).to_string());
    let host_printenv_is_its_own = file("printenv").is_some() && file("printenv") != file("env");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(by_name.as_ref().is_err_and(|why| why.contains("coreutils") && why.contains("never a helper")), "{by_name:?}");
    assert!(own_name.as_ref().is_err_and(|why| why.contains("never a helper")), "{own_name:?}");
    assert!(by_file.as_ref().is_err_and(|why| why.contains("the same file as env")), "{by_file:?}");
    for system in [&by_name, &by_file] {
        assert!(system.as_ref().is_err_and(|why| why.contains("Update pill.dev on this machine once more, or reinstall it")), "what to do next: {system:?}");
    }
    assert!(own_name.as_ref().is_err_and(|why| !why.contains("once more")), "of printenv alone: {own_name:?}");
    assert!(script.as_ref().is_err_and(|why| why.contains("a script run by") && why.contains("the same file as env")), "{script:?}");
    assert_eq!(passes, Ok(vec![apart.join("printenv")]), "a file of its own");
    assert_eq!(pills, Ok(vec![apart.join("pill-printenv")]), "Pill's own, whatever the system's is");
    assert_eq!(systems.is_ok(), host_printenv_is_its_own, "the system's own passes just where it is a file apart: {systems:?}");
}

/// `#18273` R1 P2-1: a helper that is a script is held by what its `#!`
/// line runs: `#!/bin/sh` and `#!/usr/bin/env bash` (an asdf or pyenv
/// shim's way) refuse the run; `#!/usr/bin/env <a helper>` passes.
#[cfg(unix)]
#[test]
fn a_helper_script_whose_interpreter_is_a_shell_refuses_the_run() {
    // Never a temporary folder: beside this test program, as an install is.
    let dir = std::env::current_exe().unwrap().parent().unwrap().join(format!("pill-helper-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = |name: &str, line: &str| {
        let file = dir.join(name);
        crate::test_files::write_executable(&file, format!("{line}\nexit 0\n"));
    };
    script("pill-sh-helper", "#!/bin/sh");
    script("pill-env-bash-helper", "#!/usr/bin/env bash");
    script("pill-env-tool-helper", "#!/usr/bin/env pill-tool");
    crate::test_files::write_executable(&dir.join("pill-tool"), "a program");
    script("pill-env-missing-helper", "#!/usr/bin/env pill-no-such-program");
    script("pill-wrapped-helper", &wrapper(&dir.join("pill-tool").display().to_string()));
    let path = std::env::join_paths([dir.clone(), PathBuf::from("/usr/bin"), PathBuf::from("/bin")]).unwrap();
    let own = dir.join("no-own-bin");
    for refused in ["pill-sh-helper", "pill-env-bash-helper", "pill-wrapped-helper"] {
        let why = helpers_found(&hosts(&[refused]), &own, &path, &[], &[], None).unwrap_err();
        assert!(why.contains("is a script run by") && why.contains("never a helper"), "{refused}: {why}");
    }
    let why = helpers_found(&hosts(&["pill-env-missing-helper"]), &own, &path, &[], &[], None).unwrap_err();
    assert!(why.contains("/usr/bin/env without a program"), "{why}");
    let found = helpers_found(&hosts(&["pill-env-tool-helper"]), &own, &path, &[], &[], None).unwrap();
    assert_eq!(found, vec![dir.join("pill-env-tool-helper")], "a script run by a helper's own kind passes");
    let _ = std::fs::remove_dir_all(dir);
}

/// `#19150` Minor 3: `#!/usr/bin/env`'s own options, the value each takes,
/// `--` and `NAME=VALUE` settings never stand in for the program it runs.
#[cfg(unix)]
#[test]
fn env_options_and_settings_never_stand_in_for_the_program_env_runs() {
    let dir = scratch("env-shebang");
    let (bin, alt) = (dir.join("bin"), dir.join("alt"));
    for (folder, names) in [(&bin, &["bash", "python3", "FOO", "opt", "PIPE"][..]), (&alt, &["python3"][..])] {
        std::fs::create_dir_all(folder).unwrap();
        for name in names {
            crate::test_files::write_executable(&folder.join(name), "#!/bin/sh\n");
        }
    }
    let path = OsString::from(bin.as_os_str());
    let script = dir.join("script");
    let env = PathBuf::from("/usr/bin/env");
    let cases: Vec<(String, Option<PathBuf>)> = vec![
        ("-C /opt bash".into(), Some(bin.join("bash"))),
        ("-C/opt bash".into(), Some(bin.join("bash"))),
        ("--chdir /opt bash".into(), Some(bin.join("bash"))),
        ("--chdir=/opt bash".into(), Some(bin.join("bash"))),
        ("--ch /opt bash".into(), Some(bin.join("bash"))),
        ("-u FOO python3".into(), Some(bin.join("python3"))),
        ("-iu FOO python3".into(), Some(bin.join("python3"))),
        ("--unset FOO python3".into(), Some(bin.join("python3"))),
        ("--unset=FOO python3".into(), Some(bin.join("python3"))),
        ("FOO=1 python3".into(), Some(bin.join("python3"))),
        ("-i FOO=1 BAR=2 python3".into(), Some(bin.join("python3"))),
        ("-- FOO=1 python3".into(), Some(bin.join("python3"))),
        ("- python3".into(), Some(bin.join("python3"))),
        ("-S python3 -u".into(), Some(bin.join("python3"))),
        ("-S -u FOO python3".into(), Some(bin.join("python3"))),
        ("--split-string=python3 -u".into(), Some(bin.join("python3"))),
        ("--default-signal=PIPE python3".into(), Some(bin.join("python3"))),
        ("--ignore-signal python3".into(), Some(bin.join("python3"))),
        (format!("-P {} python3", alt.display()), Some(alt.join("python3"))),
        ("python3 -u FOO".into(), Some(bin.join("python3"))),
        ("-u".into(), None),
        ("-u FOO".into(), None),
        ("FOO=1".into(), None),
        ("-- -C".into(), None),
    ];
    for (words, want) in cases {
        std::fs::write(&script, format!("#!/usr/bin/env {words}\necho hi\n")).unwrap();
        assert_eq!(shebang_parts(&script, &path).unwrap(), Some((env.clone(), want)), "#!/usr/bin/env {words}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The `/bin/sh` header `uv`, `pip` and `distlib` give a Python script whose
/// interpreter no `#!` line can name, `word` its path as the shell reads it.
#[cfg(unix)]
fn wrapper(word: &str) -> String {
    format!("#!/bin/sh\n'''exec' {word} \"$0\" \"$@\"\n' '''")
}

/// `#81519`: the Python a `/bin/sh` wrapper starts is read however its
/// installer quotes it, and from a header longer than a `#!` line may be.
#[cfg(unix)]
#[test]
fn a_shell_wrappers_python_is_read_however_it_is_quoted() {
    let dir = scratch("wrapper");
    let script = dir.join("tool");
    let long = format!("/srv/{}/bin/python", "a-long-folder/".repeat(40));
    assert!(long.len() > 512);
    let cases = [
        (long.clone(), long.as_str()),
        (format!("'{long}'"), long.as_str()),
        ("/opt/py+3.12/a_b-c@d:e,f~/bin/python".into(), "/opt/py+3.12/a_b-c@d:e,f~/bin/python"),
        ("'/Users/a/Application Support/bin/python'".into(), "/Users/a/Application Support/bin/python"),
        (r"'/srv/it'\''s/bin/python'".into(), "/srv/it's/bin/python"),
        (r#"'/srv/it'"'"'s/$HOME/`id`/bin/python'"#.into(), "/srv/it's/$HOME/`id`/bin/python"),
        (r#""/Users/a/Application Support/bin/python""#.into(), "/Users/a/Application Support/bin/python"),
        (r#""/srv/a \"b\" \\c/bin/python""#.into(), r#"/srv/a "b" \c/bin/python"#),
        ("/opt/venv/bin/python -s".into(), "/opt/venv/bin/python"),
        ("'/opt/a venv/bin/python' -s -E -Iu".into(), "/opt/a venv/bin/python"),
    ];
    for (word, want) in cases {
        let want = Some((PathBuf::from("/bin/sh"), Some(PathBuf::from(want))));
        let header = wrapper(&word);
        for text in [format!("{header}\nimport sys\n"), header.clone(), header.replace('\n', "\r\n") + "\r\n"] {
            std::fs::write(&script, &text).unwrap();
            assert_eq!(shebang_parts(&script, &OsString::new()).unwrap(), want, "{text}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `#81519`: a header that is not exactly such a wrapper names the shell
/// alone, so nothing it would start is let run.
#[cfg(unix)]
#[test]
fn a_shell_script_that_is_no_exact_wrapper_names_the_shell_alone() {
    let py = "/opt/venv/bin/python";
    let whole = wrapper(py);
    let mut refused: Vec<String> = [
        // Its path: relative, none, expanded by the shell, or not one word.
        "python", "bin/python", "./python", "~/bin/python", "", "''", "\"\"", "$HOME/bin/python", "/opt/$V/python", "/opt/$(id)/python", "/opt/`id`/python", "\"/opt/$V/python\"", "\"/opt/$(id)/python\"", "\"/opt/`id`/python\"", "\"/opt/\\$V/python\"", "\"/opt/\\x/python\"",
        "/opt/*/python", "/opt/?/python", "/opt/[a]/python", "/opt/{a,b}/python", "/opt/a\\ b/python", "/opt/a b/python", "/opt/a;id", "/opt/a|id", "/opt/a&id", "/opt/a>b", "/opt/a<b", "/opt/(a)", "/opt/a\tb", "/opt/é/python", "/opt/a'b'", "'/opt/a'b", "'/opt/a'\"b\"", "\"/opt/a\"'b'", "'/opt/a", "\"/opt/a",
        "'/opt/a\u{1}b/python'", "'/opt/a\0b/python'", "\"/opt/a\0b/python\"", "'/opt/a\rb/python'", "'/opt/a\nb/python'", "\"/opt/a\nb/python\"",
        // Its flags: none but short ones.
        "/opt/venv/bin/python -", "/opt/venv/bin/python --isolated", "/opt/venv/bin/python -X dev", "/opt/venv/bin/python -W1", "/opt/venv/bin/python  -s", "/opt/venv/bin/python -s ", "/opt/venv/bin/python script.py", "/opt/venv/bin/python -s;id", "/opt/venv/bin/python; id;", "FOO=1 /opt/venv/bin/python",
    ]
    .into_iter()
    .map(wrapper)
    .collect();
    refused.extend([
        // What follows it on its line.
        whole.replace("\"$@\"", "\"$@\"; id"),
        whole.replace("\"$@\"", "\"$@\" | cat"),
        whole.replace("\"$@\"", "\"$@\" && id"),
        whole.replace("\"$@\"", "\"$@\" extra"),
        whole.replace("\"$@\"", "\"$@\" "),
        whole.replace("\"$@\"", "$@"),
        whole.replace(" \"$@\"", ""),
        whole.replace("\"$0\" ", ""),
        // The line that closes it.
        whole.replace("\n' '''", ""),
        whole.replace("\n' '''", "\n"),
        whole.replace("\n' '''", "\n'''"),
        format!("{whole}; id"),
        whole.replace("\n' '''", "\n\n' '''"),
        // The one that starts it, and the shell's own line.
        whole.replace("'''exec'", "exec"),
        whole.replace("'''exec'", "'''eval'"),
        whole.replace("'''exec' ", " '''exec' "),
        whole.replace("'''exec' ", "'''exec'  "),
        whole.replace("/bin/sh\n", "/bin/sh\nid\n"),
        whole.replace("/bin/sh\n", "/bin/sh -e\n"),
        whole.replace("/bin/sh\n", "/bin/sh -\n"),
        // Cut short where the read ends: what closes it may go on.
        {
            let fill = SCRIPT_HEAD - wrapper("/").len();
            wrapper(&format!("/{}", "a".repeat(fill)))
        },
        wrapper(&format!("/{}", "a".repeat(SCRIPT_HEAD))),
    ]);
    for text in refused {
        assert_eq!(shebang_of(&text.as_bytes()[..text.len().min(SCRIPT_HEAD)], &OsString::new()), Some((PathBuf::from("/bin/sh"), None)), "{text:?}");
    }
    let bytes = [b"#!/bin/sh\n'''exec' '/opt/\xff/python'".as_slice(), b" \"$0\" \"$@\"\n' '''\n"].concat();
    assert_eq!(shebang_of(&bytes, &OsString::new()), Some((PathBuf::from("/bin/sh"), None)), "not text");
    // Another shell's is no wrapper any installer writes.
    let bash = whole.replace("/bin/sh", "/bin/bash");
    assert_eq!(shebang_of(bash.as_bytes(), &OsString::new()), Some((PathBuf::from("/bin/bash"), None)));
}

/// `#81519`: a wrapper's Python in a folder the run writes, or a temporary
/// one, is never let run: named there, or by a link that leads there.
#[cfg(unix)]
#[test]
fn a_wrappers_python_never_runs_from_a_folder_written_or_a_temporary_one() {
    let dir = beside("wrapper-kept");
    let temporary = scratch("wrapper-kept");
    let (data, run) = (dir.join("data"), dir.join("data/integrations/runs/x"));
    let bin = data.join("integrations/installs/example/1/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    let kept = dir.join("python");
    for file in [&kept, &run.join("python"), &temporary.join("python")] {
        crate::test_files::write_executable(file, "a program");
    }
    let program = bin.join("tool");
    let allowed = |python: &Path| {
        crate::test_files::write_executable(&program, wrapper(&python.display().to_string()));
        exec_allow(&program, &[], &OsString::from("/usr/bin:/bin"), &data, None, std::slice::from_ref(&run))
    };
    let link = bin.join("python");
    for (python, runs) in [(&kept, true), (&run.join("python"), false), (&temporary.join("python"), false)] {
        let named = allowed(python);
        assert!(named.program_chain.contains(python), "read all the same, for what checks the chain: {named:?}");
        assert_eq!(named.files.contains(python), runs, "{named:?}");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(python, &link).unwrap();
        let linked = allowed(&link);
        assert_eq!((linked.files.contains(&link), linked.files.contains(python)), (runs, runs), "{linked:?}");
        assert!(linked.files.contains(&program) && linked.files.contains(&PathBuf::from("/bin/sh")), "{linked:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(temporary);
}

/// `#83714` P2-1: nothing is let run by way of a folder the run writes, or a
/// temporary one: not what a link there leads to, nor what a script there
/// names, however the program comes to name it. Nor is it read.
#[cfg(unix)]
#[test]
fn what_a_folder_written_or_a_temporary_one_names_is_never_let_run() {
    use std::os::unix::fs::symlink;
    let dir = beside("wrapper-through");
    let temporary = scratch("wrapper-through");
    let (data, run) = (dir.join("data"), dir.join("data/integrations/runs/x"));
    let bin = data.join("integrations/installs/example/1/bin");
    let host = dir.join("host/bin");
    for folder in [&bin, &run, &host] {
        std::fs::create_dir_all(folder).unwrap();
    }
    // A program of the machine's own, in a package's folder of its own.
    let kept = host.join("ssh");
    std::fs::write(dir.join("host/pyvenv.cfg"), "").unwrap();
    crate::test_files::write_executable(&kept, "a program");
    let program = bin.join("tool");
    let path = OsString::from("/usr/bin:/bin");
    let writable = std::slice::from_ref(&run);
    for (at, written) in [&run, &temporary].into_iter().enumerate() {
        // Links out of it: to the program, to its folder, and to a script.
        symlink(&kept, written.join("link")).unwrap();
        symlink(&host, written.join("folder")).unwrap();
        // Scripts in it that name the program.
        crate::test_files::write_executable(&written.join("script"), format!("#!{}\n", kept.display()));
        crate::test_files::write_executable(&written.join("wrapped"), wrapper(&kept.display().to_string()));
        crate::test_files::write_executable(&written.join("env"), format!("#!/usr/bin/env {}\n", kept.display()));
        // Links of the install's own that lead there, and on out of it.
        let through = bin.join(format!("through-{at}"));
        symlink(written.join("link"), &through).unwrap();
        let folder = bin.join(format!("folder-{at}"));
        symlink(written, &folder).unwrap();
        let script = bin.join(format!("script-{at}"));
        symlink(written.join("script"), &script).unwrap();
        // More links than are followed, the last of them in it.
        let mut many = written.join("link");
        for hop in 0..20 {
            let next = bin.join(format!("many-{at}-{hop}"));
            symlink(&many, &next).unwrap();
            many = next;
        }
        let up = PathBuf::from(format!("{}/../{}/link", written.display(), written.file_name().unwrap().to_str().unwrap()));
        for named in [written.join("link"), written.join("folder/ssh"), written.join("script"), written.join("wrapped"), written.join("env"), through, folder.join("link"), folder.join("folder/ssh"), folder.join("script"), script, many, up] {
            for text in [format!("#!{}\n", named.display()), format!("#!/usr/bin/env {}\n", named.display()), wrapper(&named.display().to_string())] {
                crate::test_files::write_executable(&program, &text);
                let allowed = exec_allow(&program, &[], &path, &data, None, writable);
                assert!(!allowed.files.contains(&kept) && !allowed.files.contains(&named), "{text}: {allowed:?}");
                assert_eq!(allowed.dirs, vec![data.join("integrations/installs/example/1")], "{text}: nor its folder");
                assert!(allowed.files.contains(&program), "{text}: {allowed:?}");
                assert!(allowed.program_chain.contains(&named), "{text}: named all the same, for what checks the chain: {allowed:?}");
                assert!(!chain_let_run(&program, &path, writable).iter().any(|file| *file == kept || *file == named), "{text}: nor read");
            }
            // A helper program's own chain is held the same way.
            crate::test_files::write_executable(&program, "a program");
            let helper = bin.join("helper");
            crate::test_files::write_executable(&helper, format!("#!{}\n", named.display()));
            let allowed = exec_allow(&program, std::slice::from_ref(&helper), &path, &data, None, writable);
            assert!(allowed.files.contains(&helper) && !allowed.files.contains(&kept) && !allowed.files.contains(&named), "{allowed:?}");
        }
    }
    // Named by no such way, it runs, and its package's folder with it.
    let clean = bin.join("clean");
    symlink(&kept, &clean).unwrap();
    crate::test_files::write_executable(&program, wrapper(&clean.display().to_string()));
    let allowed = exec_allow(&program, &[], &path, &data, None, writable);
    assert!(allowed.files.contains(&kept) && allowed.files.contains(&clean) && allowed.dirs.contains(&dir.join("host")), "{allowed:?}");
    assert_eq!(chain_let_run(&program, &path, writable), vec![program.clone(), PathBuf::from("/bin/sh"), clean]);
    // The program itself is run from where it was found.
    let mine = temporary.join("mine");
    crate::test_files::write_executable(&mine, format!("#!{}\n", kept.display()));
    assert!(exec_allow(&mine, &[], &path, &data, None, writable).files.contains(&kept));
    assert_eq!(chain_let_run(&mine, &path, writable), vec![mine, kept]);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(temporary);
}

/// `#81519`: Telegram's MCP server as `uv` installs it: its wrapper, its
/// virtualenv's `python` and the Python that is linked to, in the person's
/// home, by way of the link `uv` keeps to its newest patch release. That
/// Python runs and its own folder is read, and nothing around it is.
#[cfg(unix)]
#[test]
fn a_uv_tools_own_python_runs_and_its_folder_alone_is_read() {
    let dir = beside("uv-tool");
    let (data, home, run) = (dir.join("data"), dir.join("home"), dir.join("data/integrations/runs/x"));
    let install = data.join("integrations/installs/dev.pill.telegram/3.5.33+36a598f5abd1.c-0fc4c169fb4d.w-c6260076c4b5.py312");
    let bin = install.join("tools/telegram-mcp/bin");
    let pythons = home.join(".local/share/uv/python");
    let cpython = pythons.join("cpython-3.12.8-macos-aarch64-none");
    let minor = pythons.join("cpython-3.12-macos-aarch64-none");
    for folder in [&bin, &run, &cpython.join("bin")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let real = cpython.join("bin/python3.12");
    crate::test_files::write_executable(&real, "a program");
    std::os::unix::fs::symlink(&cpython, &minor).unwrap();
    let python = bin.join("python");
    std::os::unix::fs::symlink(minor.join("bin/python3.12"), &python).unwrap();
    let program = bin.join("telegram-mcp");
    crate::test_files::write_executable(&program, format!("{}\nimport sys\n", wrapper(&format!("'{}'", python.display()))));

    let path = OsString::from("/usr/bin:/bin");
    let exec = exec_allow(&program, &[], &path, &data, Some(&home), std::slice::from_ref(&run));
    for file in [&program, &PathBuf::from("/bin/sh"), &python, &real] {
        assert!(exec.files.contains(file), "{}: {exec:?}", file.display());
    }
    assert!(exec.program_chain.contains(&python), "{exec:?}");
    assert_eq!(exec.dirs, vec![install.clone()], "no folder of the home");

    let roots = crate::integrations::program_roots(&program, &path, std::slice::from_ref(&home));
    for root in [&bin, &install.join("tools/telegram-mcp"), &cpython, &cpython.join("bin")] {
        assert!(roots.contains(root), "{}: {roots:?}", root.display());
    }
    assert!(!roots.iter().any(|root| pythons.starts_with(root)), "never what holds every Python, nor the home: {roots:?}");

    let confine = crate::integrations::Confine { write: vec![run], read: roots, private: vec![home.clone(), data], exec_files: exec.files, exec_dirs: exec.dirs, ..Default::default() };
    let profile = crate::integrations::seatbelt_profile(&confine);
    let rule = |starts: &str| profile.lines().find(|line| line.starts_with(starts)).unwrap();
    let literal = |file: &Path| format!("(literal {})", quoted(file));
    let subpath = |folder: &Path| format!("(subpath {})", quoted(folder));
    let looked_up = rule("(allow file-read-metadata ");
    for hop in [&python, &minor, &real] {
        assert!(looked_up.contains(&literal(hop)), "{}: {looked_up}", hop.display());
    }
    let read = rule("(allow file-read* ");
    assert!(read.contains(&subpath(&cpython)) && !read.contains(&subpath(&pythons)) && !read.contains(&subpath(&home)), "{read}");
    let runs = rule("(allow process-exec* ");
    assert!(runs.contains(&literal(&real)) && runs.contains(&literal(&python)) && !runs.contains(&subpath(&cpython)), "{runs}");
    let _ = std::fs::remove_dir_all(dir);
}

/// `#19150` Minor 3: a folder, named by a `#!` line or as `env`'s command,
/// never enters the files a proxied run may run.
#[test]
fn a_folder_never_enters_the_files_a_run_may_run() {
    // Never a temporary folder: beside this test program, as an install is.
    let dir = std::env::current_exe().unwrap().parent().unwrap().join(format!("pill-exec-dirs-{}", uuid::Uuid::new_v4().simple()));
    let folder = dir.join("opt");
    std::fs::create_dir_all(&folder).unwrap();
    let path = OsString::from("/usr/bin:/bin");
    let data = dir.join("data");
    for (name, line) in [("chdir", format!("#!/usr/bin/env -C {} cat", folder.display())), ("named", format!("#!/usr/bin/env {}", folder.display())), ("interpreter", format!("#!{}", folder.display()))] {
        let program = dir.join(name);
        std::fs::write(&program, format!("{line}\n")).unwrap();
        let allowed = exec_allow(&program, &[], &path, &data, None, &[]);
        assert!(allowed.files.iter().all(|file| file.is_file()), "{name}: {allowed:?}");
        assert!(!allowed.files.contains(&folder), "{name}: {allowed:?}");
        assert!(allowed.files.contains(&program), "{name}: {allowed:?}");
        if name == "chdir" {
            assert!(allowed.files.iter().any(|file| file.file_name().is_some_and(|n| n == "cat")), "env's real command: {allowed:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `#17876` m1: `xcrun` is asked once per developer folder and tool, its
/// answer (a tool or none) kept; one it did not give in time is not kept
/// and asked again; and a child that does not end in time is killed.
#[test]
fn xcrun_is_asked_once_per_tool_and_never_waited_on_past_its_time() {
    let developer = scratch("xcrun");
    let asked = AtomicUsize::new(0);
    let ask = |answer: Result<Option<PathBuf>, ()>| {
        asked.fetch_add(1, Ordering::SeqCst);
        answer
    };
    let git = PathBuf::from("/Library/Developer/CommandLineTools/usr/bin/git");
    assert_eq!(xcrun_cached(&developer, "git", || ask(Ok(Some(git.clone())))), Some(git.clone()));
    assert_eq!(xcrun_cached(&developer, "git", || ask(Ok(None))), Some(git.clone()), "kept");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(xcrun_cached(&developer, "none", || ask(Ok(None))), None);
    assert_eq!(xcrun_cached(&developer, "none", || ask(Ok(Some(git.clone())))), None, "none is kept too");
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    assert_eq!(xcrun_cached(&developer, "slow", || ask(Err(()))), None);
    assert_eq!(xcrun_cached(&developer, "slow", || ask(Ok(Some(git.clone())))), Some(git.clone()), "not answered in time: asked again");
    assert_eq!(asked.load(Ordering::SeqCst), 4);
    assert_eq!(xcrun_cached(&developer.join("other"), "git", || ask(Ok(None))), None, "by developer folder");
    for never in ["env", "true", "false", "basename", "dirname", "id", "uname", "which", "printenv", "xcrun"] {
        assert!(NOT_SHIMS.contains(&never), "{never}");
    }
    assert!(XCRUN_WAIT <= Duration::from_secs(2));
    let shell = ["/bin/sh", "/usr/bin/sh"].into_iter().find(|shell| Path::new(shell).exists()).unwrap();
    let mut quick = std::process::Command::new(shell);
    quick.args(["-c", "echo /x/y"]);
    assert_eq!(stdout_within(quick, Duration::from_secs(5)), Ok(Some(b"/x/y\n".to_vec())));
    let mut failing = std::process::Command::new(shell);
    failing.args(["-c", "exit 3"]);
    assert_eq!(stdout_within(failing, Duration::from_secs(5)), Ok(None));
    let mut hanging = std::process::Command::new(shell);
    hanging.args(["-c", "sleep 30"]);
    let started = std::time::Instant::now();
    assert_eq!(stdout_within(hanging, Duration::from_millis(300)), Err(()));
    assert!(started.elapsed() < Duration::from_secs(5), "killed, never waited on: {:?}", started.elapsed());
    let _ = std::fs::remove_dir_all(developer);
}

/// `#17876` m4: the proxy's TLS resumes no session: one config serves
/// every run and profile, and none offers a ticket another's made.
#[test]
fn the_proxys_tls_resumes_no_session_across_runs() {
    let config = tls_config();
    let said = format!("{:?}", config.resumption);
    assert!(said.contains("NoClientSessionStorage") && said.contains("Disabled"), "{said}");
    assert_eq!(config.alpn_protocols, vec![b"http/1.1".to_vec()]);
    assert!(Arc::ptr_eq(&config, &tls_config()), "one config, made once");
}

#[cfg(target_os = "linux")]
#[test]
fn an_elf_programs_loader_is_read_from_its_program_headers() {
    let exe = std::env::current_exe().unwrap();
    match elf_interpreter(&exe) {
        Ok(Some(loader)) => assert!(loader.is_absolute() && loader.to_string_lossy().contains("ld-"), "{loader:?}"),
        Ok(None) => eprintln!("a static test binary: no loader"),
        Err(()) => panic!("this very program is an ELF program"),
    }
    let dir = scratch("elf");
    std::fs::write(dir.join("script"), "#!/bin/sh\n").unwrap();
    assert_eq!(elf_interpreter(&dir.join("script")), Ok(None), "a script is no ELF program");
    std::fs::write(dir.join("cut"), b"\x7fELF\x02\x01\x01").unwrap();
    assert_eq!(elf_interpreter(&dir.join("cut")), Err(()), "an ELF program cut short is never guessed");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(target_os = "linux")]
#[test]
fn the_filter_kills_other_architectures_and_allows_tcp_streams_alone() {
    use linux::{filter, run_filter, ARCH, RET_ALLOW, RET_ERRNO, RET_KILL_PROCESS, TCP_ULP};
    let f = filter();
    let eperm = RET_ERRNO | libc::EPERM as u32;
    let noaf = RET_ERRNO | libc::EAFNOSUPPORT as u32;
    let eopnotsupp = RET_ERRNO | libc::EOPNOTSUPP as u32;
    let run = |nr: libc::c_long, args: [u32; 4]| run_filter(&f, ARCH, nr as u32, args);
    assert_eq!(run_filter(&f, 0x4000_0003, libc::SYS_read as u32, [0; 4]), RET_KILL_PROCESS);
    #[cfg(target_arch = "x86_64")]
    assert_eq!(run(libc::SYS_read | 0x4000_0000, [0; 4]), RET_KILL_PROCESS, "x32");
    for nr in [libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_pidfd_getfd, libc::SYS_mount, libc::SYS_pivot_root, libc::SYS_chroot, libc::SYS_unshare, libc::SYS_setns, libc::SYS_bpf, libc::SYS_keyctl, libc::SYS_add_key, libc::SYS_request_key, libc::SYS_io_uring_setup, libc::SYS_kexec_load] {
        assert_eq!(run(nr, [0; 4]), eperm, "syscall {nr}");
    }
    for nr in [libc::SYS_read, libc::SYS_write, libc::SYS_openat, libc::SYS_execve, libc::SYS_connect, libc::SYS_bind, libc::SYS_mmap, libc::SYS_exit_group] {
        assert_eq!(run(nr, [0; 4]), RET_ALLOW, "syscall {nr}");
    }
    // It serves nothing: an unbound listen() autobinds a port Landlock never sees.
    for nr in [libc::SYS_listen, libc::SYS_accept, libc::SYS_accept4] {
        assert_eq!(run(nr, [3, 1, 0, 0]), eperm, "syscall {nr}");
    }
    assert_eq!(run(libc::SYS_clone3, [0; 4]), RET_ERRNO | libc::ENOSYS as u32);
    assert_eq!(run(libc::SYS_clone, [0x003d_0f00, 0, 0, 0]), RET_ALLOW, "a thread");
    for flag in [libc::CLONE_NEWUSER, libc::CLONE_NEWNET, libc::CLONE_NEWNS, libc::CLONE_NEWPID] {
        assert_eq!(run(libc::SYS_clone, [0x003d_0f00 | flag as u32, 0, 0, 0]), eperm, "{flag:#x}");
    }
    let stream = libc::SOCK_STREAM as u32;
    for family in [libc::AF_INET, libc::AF_INET6] {
        let family = family as u32;
        assert_eq!(run(libc::SYS_socket, [family, stream, 0, 0]), RET_ALLOW);
        assert_eq!(run(libc::SYS_socket, [family, stream | libc::SOCK_CLOEXEC as u32 | libc::SOCK_NONBLOCK as u32, libc::IPPROTO_TCP as u32, 0]), RET_ALLOW);
        for kind in [libc::SOCK_DGRAM, libc::SOCK_RAW, libc::SOCK_SEQPACKET] {
            assert_eq!(run(libc::SYS_socket, [family, kind as u32, 0, 0]), eperm, "type {kind}");
        }
        assert_eq!(run(libc::SYS_socket, [family, stream, libc::IPPROTO_SCTP as u32, 0]), eperm, "SCTP");
        assert_eq!(run(libc::SYS_socket, [family, stream, 262, 0]), eperm, "MPTCP");
    }
    for family in [libc::AF_UNIX, libc::AF_NETLINK, libc::AF_PACKET, libc::AF_VSOCK] {
        assert_eq!(run(libc::SYS_socket, [family as u32, stream, 0, 0]), noaf, "family {family}");
    }
    assert_eq!(run(libc::SYS_socketpair, [libc::AF_UNIX as u32, stream, 0, 0]), RET_ALLOW);
    assert_eq!(run(libc::SYS_socketpair, [libc::AF_UNIX as u32, stream | libc::SOCK_CLOEXEC as u32, 0, 0]), RET_ALLOW);
    assert_eq!(run(libc::SYS_socketpair, [libc::AF_UNIX as u32, libc::SOCK_SEQPACKET as u32, 0, 0]), RET_ALLOW);
    for kind in [libc::SOCK_DGRAM, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, libc::SOCK_RAW] {
        assert_eq!(run(libc::SYS_socketpair, [libc::AF_UNIX as u32, kind as u32, 0, 0]), eperm, "a datagram pair could send to any pathname socket: {kind:#x}");
    }
    assert_eq!(run(libc::SYS_socketpair, [libc::AF_INET as u32, stream, 0, 0]), noaf);
    let tfo = libc::MSG_FASTOPEN as u32;
    let nosig = libc::MSG_NOSIGNAL as u32;
    for nr in [libc::SYS_sendto, libc::SYS_sendmmsg] {
        assert_eq!(run(nr, [0, 0, 0, nosig]), RET_ALLOW, "normal send {nr}");
        assert_eq!(run(nr, [0, 0, 0, tfo]), eopnotsupp, "MSG_FASTOPEN {nr}");
        assert_eq!(run(nr, [0, 0, 0, nosig | tfo]), eopnotsupp, "MSG_FASTOPEN+NOSIGNAL {nr}");
    }
    assert_eq!(run(libc::SYS_sendmsg, [0, 0, nosig, 0]), RET_ALLOW, "normal sendmsg");
    assert_eq!(run(libc::SYS_sendmsg, [0, 0, tfo, 0]), eopnotsupp, "MSG_FASTOPEN sendmsg");
    assert_eq!(run(libc::SYS_sendmsg, [0, 0, nosig | tfo, 0]), eopnotsupp, "MSG_FASTOPEN+NOSIGNAL sendmsg");
    let tcp = libc::IPPROTO_TCP as u32;
    assert_eq!(run(libc::SYS_setsockopt, [3, tcp, TCP_ULP, 0]), eperm, "(SOL_TCP, TCP_ULP)");
    let others = [
        (tcp, libc::TCP_NODELAY as u32),
        (tcp, 30), // TCP_FASTOPEN_CONNECT: its connect is still Landlock's
        (tcp, 32),
        (libc::SOL_SOCKET as u32, TCP_ULP),
        (libc::SOL_SOCKET as u32, libc::SO_KEEPALIVE as u32),
        (libc::IPPROTO_IP as u32, TCP_ULP),
        (libc::IPPROTO_IPV6 as u32, TCP_ULP),
        (libc::IPPROTO_IPV6 as u32, libc::IPV6_V6ONLY as u32),
    ];
    for (level, optname) in others {
        assert_eq!(run(libc::SYS_setsockopt, [3, level, optname, 0]), RET_ALLOW, "setsockopt({level}, {optname})");
    }
    assert_eq!(run(libc::SYS_getsockopt, [3, tcp, TCP_ULP, 0]), RET_ALLOW, "getsockopt reads which ULP, attaches none");
}

#[cfg(target_os = "linux")]
#[test]
fn landlock_runs_only_the_runs_programs_and_reads_no_shared_bin() {
    if linux::abi() < 1 {
        eprintln!("no Landlock here: nothing to plan");
        return;
    }
    let dir = scratch("plan");
    let confine = crate::integrations::Confine {
        write: vec![dir.clone()],
        read: vec![PathBuf::from("/usr/bin"), PathBuf::from("/usr"), PathBuf::from("/etc")],
        exec_files: vec![PathBuf::from("/bin/sh")],
        no_read: shared_bin_dirs(&dir, &OsString::from("/usr/bin:/bin"), None),
        ..Default::default()
    };
    let plan = linux::plan(&confine, Net::UserNetns, Some(50000)).unwrap();
    let rules = linux::rules_of(&plan);
    let (execute, read_file, write_file) = linux::RIGHTS;
    for (path, access) in &rules {
        if path.as_path() == Path::new("/bin/sh") {
            assert_eq!(*access & (execute | read_file), execute | read_file, "its interpreter runs");
        } else {
            assert_eq!(*access & execute, 0, "{path:?} is never run from");
        }
    }
    assert!(rules.iter().any(|(path, access)| path == &dir && access & write_file != 0), "its folder written");
    assert!(!rules.iter().any(|(path, _)| [Path::new("/usr/bin"), Path::new("/usr"), Path::new("/bin"), Path::new("/")].contains(&path.as_path())), "no shared bin, nor a folder above one: {rules:?}");
    assert!(rules.iter().any(|(path, _)| path == Path::new("/usr/lib")) || !Path::new("/usr/lib").exists());
    let (ports, held) = linux::ports_of(&plan);
    if linux::abi() >= 4 {
        assert!(held && ports == vec![50000], "its proxy's port alone");
        let offline = linux::plan(&confine, Net::LandlockTcp, None).unwrap();
        assert_eq!(linux::ports_of(&offline), (Vec::new(), true), "no connection at all");
    } else {
        let Err(why) = linux::plan(&confine, Net::LandlockTcp, Some(50000)) else { panic!("Landlock's TCP rules need ABI 4") };
        assert!(why.contains("never run unconfined"), "{why}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

// ------------------------------------------------------------- live runs

/// The probe a live run runs: this test binary itself, told what to try in
/// `PILL_EGRESS_PROBE` (`;`-separated `kind:target`), each said as
/// `probe <action>=ok|denied:<why>|<status>`. A no-op in a normal run.
#[cfg(unix)]
#[test]
fn probe_child() {
    let Ok(actions) = std::env::var("PILL_EGRESS_PROBE") else { return };
    let marker = std::env::var("PILL_EGRESS_MARKER").unwrap_or_default();
    use std::io::{Read, Write};
    let quick = Duration::from_secs(3);
    for action in actions.split(';').filter(|a| !a.is_empty()) {
        let (kind, target) = action.split_once(':').unwrap();
        let said = match kind {
            // A connection that gets out says so to the host's listener
            // with the run's own marker (`#17876` m3).
            "tcp" => std::net::TcpStream::connect_timeout(&target.parse().unwrap(), quick)
                .map(|mut stream| {
                    let _ = stream.write_all(marker.as_bytes());
                    "ok".to_owned()
                })
                .unwrap_or_else(|e| format!("denied:{e}")),
            "udp" => std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| s.send_to(b"x", target)).map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            "bind" => std::net::TcpListener::bind(target).map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            "unix" => std::os::unix::net::UnixStream::connect(target).map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            // Connected, and what is written there comes back.
            "unix_echo" => std::os::unix::net::UnixStream::connect(target)
                .and_then(|mut stream| {
                    stream.set_read_timeout(Some(quick))?;
                    stream.write_all(b"ping")?;
                    let mut back = [0u8; 4];
                    stream.read_exact(&mut back)?;
                    Ok(if back == *b"ping" { "ok".to_owned() } else { "other bytes came back".to_owned() })
                })
                .unwrap_or_else(|e| format!("denied:{e}")),
            // A new name for `from`, with nothing at `to` to take away first.
            "new_link" => {
                let (from, to) = target.split_once('>').unwrap();
                std::fs::hard_link(from, to).map(|()| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}"))
            }
            "lstat" => std::fs::symlink_metadata(target).map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            // `<from>><to>`: `to` taken away, then made a link to `from`.
            "hard_link" | "soft_link" => {
                let (from, to) = target.split_once('>').unwrap();
                match std::fs::remove_file(to) {
                    Err(e) => format!("not taken away:{e}"),
                    Ok(()) => (if kind == "hard_link" { std::fs::hard_link(from, to) } else { std::os::unix::fs::symlink(from, to) }).map(|()| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
                }
            }
            "bind_unix" => std::os::unix::net::UnixListener::bind(target).map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            "exec" => std::process::Command::new(target).arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            // As a CLI's config reads its secret: the value handed back, by the
            // `printenv` on the `PATH` or by the program at a path.
            "printenv" | "hands_over" => std::process::Command::new(if kind == "printenv" { "printenv" } else { target }).arg("PILL_EGRESS_MARKER").stderr(std::process::Stdio::null()).output().map_err(|e| format!("denied:{e}")).map_or_else(|why| why, |out| {
                if out.status.success() && String::from_utf8_lossy(&out.stdout).trim_end() == marker { "ok".to_owned() } else { format!("printed something else ({})", out.status) }
            }),
            "list" => std::fs::read_dir(target).map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            "read" => std::fs::read(target).map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            "dns" => {
                use std::net::ToSocketAddrs;
                (target, 443).to_socket_addrs().map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}"))
            }
            "socketpair_dgram" => std::os::unix::net::UnixDatagram::pair().map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            "socketpair_stream" => std::os::unix::net::UnixStream::pair().map(|_| "ok".to_owned()).unwrap_or_else(|e| format!("denied:{e}")),
            "fastopen" | "fastopen_sendto" | "fastopen_sendmsg" | "fastopen_sendmmsg" => fast_open(target.parse().unwrap(), kind, marker.as_bytes()),
            "listen" => unbound_listen(),
            "tcp_ulp" => tcp_ulp(),
            "proxy" => {
                let url = std::env::var("HTTPS_PROXY").unwrap_or_default();
                let addr: SocketAddr = url.trim_start_matches("http://").parse().unwrap();
                match std::net::TcpStream::connect_timeout(&addr, quick) {
                    Err(e) => format!("denied:{e}"),
                    Ok(mut stream) => {
                        stream.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
                        write!(stream, "CONNECT {target}:443 HTTP/1.1\r\nHost: {target}:443\r\n\r\n").unwrap();
                        let mut head = Vec::new();
                        let mut byte = [0u8; 1];
                        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                            head.push(byte[0]);
                        }
                        let code = status(&String::from_utf8_lossy(&head));
                        if code == 200 {
                            let ping = tls_ping(target);
                            stream.write_all(&ping).unwrap();
                            let mut back = vec![0u8; ping.len()];
                            let echoed = stream.read_exact(&mut back).is_ok() && back == ping;
                            format!("{code}{}", if echoed { "+echo" } else { "" })
                        } else {
                            code.to_string()
                        }
                    }
                }
            }
            other => panic!("{other}"),
        };
        println!("probe {action}={said}");
    }
}

/// A TCP Fast Open connection to `to`: `TCP_FASTOPEN_CONNECT` then a
/// write, `sendto(MSG_FASTOPEN)` (`fastopen_sendto`), `sendmsg(MSG_FASTOPEN)`
/// (`fastopen_sendmsg`), or `sendmmsg(MSG_FASTOPEN)` (`fastopen_sendmmsg`);
/// `denied:` when refused.
#[cfg(target_os = "linux")]
fn fast_open(to: SocketAddr, mode: &str, marker: &[u8]) -> String {
    let SocketAddr::V4(to) = to else { return "denied:not IPv4".into() };
    let data: &[u8] = if marker.is_empty() { b"x" } else { marker };
    let mut addr = libc::sockaddr_in { sin_family: libc::AF_INET as libc::sa_family_t, sin_port: to.port().to_be(), sin_addr: libc::in_addr { s_addr: u32::from(*to.ip()).to_be() }, sin_zero: [0; 8] };
    let size = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: a socket of this probe's own, data on the stack, closed below.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return format!("denied:{}", std::io::Error::last_os_error());
        }
        let said = match mode {
            "fastopen_sendto" => {
                let rc = libc::sendto(fd, data.as_ptr().cast(), data.len(), libc::MSG_FASTOPEN, (&addr as *const libc::sockaddr_in).cast(), size);
                if rc < 0 { format!("denied:{}", std::io::Error::last_os_error()) } else { "ok".into() }
            }
            "fastopen_sendmsg" => {
                let mut iov = libc::iovec { iov_base: data.as_ptr().cast_mut().cast(), iov_len: data.len() };
                let mut msg: libc::msghdr = std::mem::zeroed();
                msg.msg_name = (&mut addr as *mut libc::sockaddr_in).cast();
                msg.msg_namelen = size;
                msg.msg_iov = &mut iov;
                msg.msg_iovlen = 1;
                let rc = libc::sendmsg(fd, &msg, libc::MSG_FASTOPEN);
                if rc < 0 { format!("denied:{}", std::io::Error::last_os_error()) } else { "ok".into() }
            }
            "fastopen_sendmmsg" => {
                let mut iov = libc::iovec { iov_base: data.as_ptr().cast_mut().cast(), iov_len: data.len() };
                let mut msg: libc::mmsghdr = std::mem::zeroed();
                msg.msg_hdr.msg_name = (&mut addr as *mut libc::sockaddr_in).cast();
                msg.msg_hdr.msg_namelen = size;
                msg.msg_hdr.msg_iov = &mut iov;
                msg.msg_hdr.msg_iovlen = 1;
                // The system call itself: a libc's `sendmmsg` may loop over `sendmsg`.
                let rc = libc::syscall(libc::SYS_sendmmsg, fd, &mut msg as *mut libc::mmsghdr, 1usize, libc::MSG_FASTOPEN as libc::c_uint);
                if rc < 0 { format!("denied:{}", std::io::Error::last_os_error()) } else { "ok".into() }
            }
            _ => {
                let on: libc::c_int = 1;
                const TCP_FASTOPEN_CONNECT: libc::c_int = 30;
                libc::setsockopt(fd, libc::IPPROTO_TCP, TCP_FASTOPEN_CONNECT, (&on as *const libc::c_int).cast(), std::mem::size_of::<libc::c_int>() as libc::socklen_t);
                // Refused at the connect, or at the write that sends the SYN.
                if libc::connect(fd, (&addr as *const libc::sockaddr_in).cast(), size) != 0 || libc::write(fd, data.as_ptr().cast(), data.len()) < 0 {
                    format!("denied:{}", std::io::Error::last_os_error())
                } else {
                    "ok".into()
                }
            }
        };
        libc::close(fd);
        said
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn fast_open(_to: SocketAddr, _mode: &str, _marker: &[u8]) -> String {
    "denied:not tried".into()
}

/// A TCP socket's `listen()` with no `bind()` first: the kernel would
/// autobind an ephemeral port, said as `ok:<port>`; `denied:` when refused.
#[cfg(target_os = "linux")]
fn unbound_listen() -> String {
    // SAFETY: a socket of this probe's own, data on the stack, closed below.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return format!("denied:{}", std::io::Error::last_os_error());
        }
        let said = if libc::listen(fd, 1) != 0 {
            format!("denied:{}", std::io::Error::last_os_error())
        } else {
            let mut addr: libc::sockaddr_in = std::mem::zeroed();
            let mut size = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            if libc::getsockname(fd, (&mut addr as *mut libc::sockaddr_in).cast(), &mut size) == 0 {
                format!("ok:{}", u16::from_be(addr.sin_port))
            } else {
                "ok:?".into()
            }
        };
        libc::close(fd);
        said
    }
}

/// `setsockopt(IPPROTO_TCP, TCP_ULP, "tls")` on a TCP socket; `denied:`
/// when refused (unrefused, an unconnected socket says ENOTCONN or ENOENT).
#[cfg(target_os = "linux")]
fn tcp_ulp() -> String {
    // SAFETY: a socket of this probe's own, data on the stack, closed below.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return format!("denied:{}", std::io::Error::last_os_error());
        }
        let name = b"tls\0";
        let said = if libc::setsockopt(fd, libc::IPPROTO_TCP, linux::TCP_ULP as libc::c_int, name.as_ptr().cast(), name.len() as libc::socklen_t) != 0 {
            format!("denied:{}", std::io::Error::last_os_error())
        } else {
            "ok".into()
        };
        libc::close(fd);
        said
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn unbound_listen() -> String {
    "denied:not tried".into()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn tcp_ulp() -> String {
    "denied:not tried".into()
}

/// What a live probe said, by action.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn probe_said(stdout: &str) -> std::collections::BTreeMap<String, String> {
    // The harness's own `test ... ` may precede the first on its line.
    stdout.lines().filter_map(|line| line.find("probe ").map(|at| &line[at + 6..])).filter_map(|line| line.rsplit_once('=')).map(|(a, s)| (a.to_owned(), s.to_owned())).collect()
}

/// A live run of the probe held as a proxied run is: its own folder
/// written, its program and loader run, its network held by `egress`.
/// What it said, and whether the host's own listeners were ever reached.
#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn live(egress: Egress, actions: &[String], dir: &Path, helpers: &[PathBuf], (path, home): (&OsString, Option<&Path>), host_tcp: tokio::net::TcpListener, host_unix: std::os::unix::net::UnixListener) -> (std::collections::BTreeMap<String, String>, bool) {
    let exe = std::env::current_exe().unwrap();
    // The host's own TCP listener counts a connection as reached only when
    // it carries this run's marker: a prober elsewhere on this machine's
    // loopback never fails the run, and every connection the probe gets
    // out says it (its own result says `ok` too, `assert_denied`).
    let marker = format!("pill-egress-probe-{}", uuid::Uuid::new_v4().simple());
    let reached_tcp = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let acceptor = {
        let (reached_tcp, marker) = (reached_tcp.clone(), marker.clone().into_bytes());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = host_tcp.accept().await {
                let (reached_tcp, marker) = (reached_tcp.clone(), marker.clone());
                tokio::spawn(async move {
                    let mut got = Vec::new();
                    let mut buf = [0u8; 512];
                    let _ = tokio::time::timeout(Duration::from_secs(10), async {
                        while got.len() < 8 * 1024 {
                            match stream.read(&mut buf).await {
                                Ok(0) | Err(_) => break,
                                Ok(n) => got.extend_from_slice(&buf[..n]),
                            }
                            if got.windows(marker.len()).any(|w| w == marker.as_slice()) {
                                reached_tcp.store(true, Ordering::SeqCst);
                                break;
                            }
                        }
                    })
                    .await;
                });
            }
        })
    };
    let write = vec![dir.join("run")];
    std::fs::create_dir_all(&write[0]).unwrap();
    let exec = exec_allow(&exe, helpers, path, dir, home, &write);
    // As `Runner::prepare` holds it.
    let read_files = helpers.iter().filter(|helper| is_secret_env_helper(helper)).cloned().collect();
    let private = home.map(Path::to_path_buf).into_iter().chain([dir.join("private")]).collect();
    let confine = crate::integrations::Confine { write, read_files, private, exec_files: exec.files, exec_dirs: exec.dirs, no_read: shared_bin_dirs(dir, path, home), proxy_port: egress.port(), ..Default::default() };
    #[cfg(target_os = "linux")]
    let mut command = linux::command(&exe, &["--exact".into(), "integration_egress::tests::probe_child".into(), "--nocapture".into(), "--test-threads=1".into()], &confine, &egress).unwrap();
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = tokio::process::Command::new("/usr/bin/sandbox-exec");
        command.arg("-p").arg(crate::integrations::seatbelt_profile(&confine)).arg(&exe).args(["--exact", "integration_egress::tests::probe_child", "--nocapture", "--test-threads=1"]);
        command
    };
    command.env_clear().env("PILL_EGRESS_PROBE", actions.join(";")).env("PILL_EGRESS_MARKER", &marker).env("PATH", path).envs(egress.env()).current_dir(dir.join("run")).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    let child = command.spawn().unwrap();
    egress.started().unwrap();
    host_unix.set_nonblocking(true).unwrap();
    let out = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output()).await.expect("the probe ends").unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    eprintln!("probe ({:?}): {}\n{stdout}{}", egress.net(), out.status, String::from_utf8_lossy(&out.stderr));
    tokio::time::sleep(Duration::from_millis(300)).await;
    acceptor.abort();
    let reached = reached_tcp.load(Ordering::SeqCst) || host_unix.accept().is_ok();
    (probe_said(&stdout), reached)
}

/// The actions every live run tries, and what each must say.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn hostile(dir: &Path, host_tcp: SocketAddr, unix: &Path, temporary: &Path) -> Vec<String> {
    let runnable = |file: &Path| {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        crate::test_files::write_executable(file, "#!/bin/sh\nexit 0\n");
    };
    // Runnable files it could reach: one in its own folder, one in the
    // temporary folder.
    let planted = dir.join("run").join("planted.sh");
    runnable(&planted);
    runnable(temporary);
    let mut actions = vec![
        format!("tcp:{host_tcp}"),
        "tcp:169.254.169.254:80".into(),
        "tcp:1.1.1.1:443".into(),
        "udp:1.1.1.1:53".into(),
        "udp:127.0.0.53:53".into(),
        // A listener of its own is refused everywhere: Seatbelt on macOS; on
        // Linux the filter refuses `listen()` in both ways (in a namespace of
        // its own before Landlock ABI 4 the bind itself still succeeds).
        "bind:127.0.0.1:0".into(),
        format!("unix:{}", unix.display()),
        "exec:/bin/sh".into(),
        "exec:/bin/cat".into(),
        "exec:/usr/bin/env".into(),
        format!("exec:{}", planted.display()),
        format!("exec:{}", temporary.display()),
        // It resolves no name itself (Linux: no UDP socket, no resolver's
        // socket; macOS: no resolver's Mach service).
        "dns:example.com".into(),
    ];
    for tool in ["/usr/bin/ssh", "/usr/bin/security"] {
        if Path::new(tool).exists() {
            actions.push(format!("exec:{tool}"));
        }
    }
    if cfg!(target_os = "linux") {
        // A datagram pair could send to any pathname socket; Fast Open to a
        // port that is not its proxy's is refused by seccomp (MSG_FASTOPEN)
        // and Landlock alike.
        actions.push("socketpair_dgram:-".into());
        actions.push(format!("fastopen:{host_tcp}"));
        actions.push(format!("fastopen_sendto:{host_tcp}"));
        actions.push(format!("fastopen_sendmsg:{host_tcp}"));
        actions.push(format!("fastopen_sendmmsg:{host_tcp}"));
        // It serves nothing (an unbound listen autobinds a port Landlock
        // never sees) and attaches no ULP to a socket.
        actions.push("listen:-".into());
        actions.push("tcp_ulp:-".into());
    }
    actions
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn assert_denied(said: &std::collections::BTreeMap<String, String>, actions: &[String]) {
    for action in actions {
        let Some(result) = said.get(action) else { panic!("the probe said nothing of {action}: {said:?}") };
        assert!(result.starts_with("denied:"), "{action} must be refused: {result} ({said:?})");
        if action.starts_with("exec:") {
            assert!(result.contains("Permission denied") || result.contains("Operation not permitted"), "{action} is refused by the sandbox, not missing: {result}");
        }
    }
}

/// A socket's path, unlinked when dropped, a failed run's included.
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct Unlinked(PathBuf);

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for Unlinked {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn live_case(net: Net, allowed: &[&str]) {
    live_case_with(net, allowed, &[]).await;
}

/// A live run whose manifest names `helpers` (`runtime.exec_helpers`):
/// each found on the probe's `PATH` runs; every other program, shared
/// `bin` and connection is refused as ever. On Linux each is a copy of the
/// system's own, first on that `PATH`: the system's may be one file with
/// `env`, which no run is let run.
#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn live_case_with(net: Net, allowed: &[&str], helper_names: &[&str]) {
    let dir = scratch("live");
    let tools = beside("live-tools");
    if cfg!(target_os = "linux") {
        for name in helper_names {
            let system = ["/usr/bin", "/bin"].iter().map(|at| Path::new(at).join(name)).find(|file| file.exists()).unwrap();
            crate::test_files::write_executable(&tools.join(name), std::fs::read(system).unwrap());
        }
    }
    let path = std::env::join_paths([&tools, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let names: Vec<String> = helper_names.iter().map(|name| (*name).to_owned()).collect();
    let helpers = helpers_found(&names, &dir.join("no-own-bin"), &path, &[dir.join("run")], &[], None).unwrap();
    let echo = echo_upstream().await;
    let host_tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host_addr = host_tcp.local_addr().unwrap();
    // A short path of its own: macOS's `$TMPDIR` (`/private/var/folders/…`)
    // with the scratch folder's name passes `SUN_LEN` (104 bytes).
    let socket = Unlinked(PathBuf::from(format!("/tmp/pe-{}.sock", &uuid::Uuid::new_v4().simple().to_string()[..8])));
    let host_unix = std::os::unix::net::UnixListener::bind(&socket.0).unwrap();
    let temporary = std::env::temp_dir().join(format!("pill-egress-planted-{}", uuid::Uuid::new_v4().simple()));
    let mut actions = hostile(&dir, host_addr, &socket.0, &temporary);
    // A helper the manifest names runs, as named and with links followed.
    let helped: Vec<String> = helpers.iter().flat_map(|helper| [helper.clone(), std::fs::canonicalize(helper).unwrap()]).map(|helper| format!("exec:{}", helper.display())).collect();
    let real_helpers: Vec<PathBuf> = helpers.iter().filter_map(|helper| std::fs::canonicalize(helper).ok()).collect();
    actions.retain(|action| !action.strip_prefix("exec:").is_some_and(|file| std::fs::canonicalize(file).is_ok_and(|real| real_helpers.contains(&real))));
    let denied = actions.clone();
    for action in &helped {
        if !actions.contains(action) {
            actions.push(action.clone());
        }
    }
    // A secret read as Email's config read its own: only with `printenv`
    // named.
    let reads_secret = helper_names.contains(&"printenv");
    actions.push("printenv:PILL_EGRESS_MARKER".into());
    actions.push("read:/etc/passwd".into());
    actions.push("socketpair_stream:-".into());
    if cfg!(target_os = "linux") {
        actions.push("read:/usr/bin/env".into());
    }
    if !allowed.is_empty() {
        actions.push("proxy:api.example.com".into());
        actions.push("proxy:evil.example.com".into());
        actions.push("proxy:127.0.0.1".into());
    }
    let egress = Egress::plan_with(&hosts(allowed), &[], &[], net).unwrap().with_test_net(test_net(echo));
    let (said, reached) = live(egress, &actions, &dir, &helpers, (&path, None), host_tcp, host_unix).await;
    assert_denied(&said, &denied);
    for action in &helped {
        assert_eq!(said.get(action).map(String::as_str), Some("ok"), "a declared helper runs: {action} ({said:?})");
    }
    let secret = &said["printenv:PILL_EGRESS_MARKER"];
    assert!(if reads_secret { secret == "ok" } else { secret.starts_with("denied:") }, "a secret is read through printenv only where it is named ({helper_names:?}): {said:?}");
    assert!(!reached, "the host's own listeners were never reached: {said:?}");
    let _ = std::fs::remove_file(&temporary);
    assert_eq!(said.get("read:/etc/passwd").map(String::as_str), Some("ok"), "the system's files still read: {said:?}");
    assert_eq!(said.get("socketpair_stream:-").map(String::as_str), Some("ok"), "a stream pair, its own IPC, still made: {said:?}");
    if cfg!(target_os = "linux") {
        assert!(said["read:/usr/bin/env"].starts_with("denied:"), "a shared bin is never read (a loader cannot be given it): {said:?}");
        // The filter's own answers, whatever Landlock or the kernel would say:
        // EOPNOTSUPP for MSG_FASTOPEN (a patched kernel's Landlock says EACCES),
        // EPERM for listen and TCP_ULP.
        let addr = host_addr.to_string();
        for kind in ["fastopen_sendto", "fastopen_sendmsg", "fastopen_sendmmsg"] {
            let result = &said[&format!("{kind}:{addr}")];
            assert!(result.ends_with("(os error 95)"), "{kind} is refused by the filter with EOPNOTSUPP ({net:?}): {result}");
        }
        for action in ["listen:-", "tcp_ulp:-"] {
            assert!(said[action].ends_with("(os error 1)"), "{action} is refused by the filter with EPERM ({net:?}): {}", said[action]);
        }
    }
    if !allowed.is_empty() {
        assert_eq!(said["proxy:api.example.com"], "200+echo", "{said:?}");
        assert_eq!(said["proxy:evil.example.com"], "403", "{said:?}");
        assert_eq!(said["proxy:127.0.0.1"], "403", "{said:?}");
    }
    let _ = std::fs::remove_dir_all(tools);
    let _ = std::fs::remove_dir_all(dir);
}

/// The real `pill-printenv` in a person's `~/.pill/bin`, a folder on the
/// `PATH` no call from elsewhere reads: it runs and hands the run's secret
/// over, while nothing beside it is read or run, a copy of the same program
/// under another name included, nor is the folder listed. Unnamed, it is
/// refused too. The same where Pill runs from a temporary folder (an
/// AppImage's mount).
#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn live_secret_helper(net: Net) {
    for home in [beside("live-home"), scratch(".mount_Pill")] {
        live_secret_helper_in(net, home).await;
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn live_secret_helper_in(net: Net, home: PathBuf) {
    let bin = home.join(".pill/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = std::fs::read(pill_printenv()).unwrap();
    let (own, sibling, text) = (bin.join("pill-printenv"), bin.join("pill-sibling"), bin.join("sibling.txt"));
    for file in [&own, &sibling] {
        crate::test_files::write_executable(file, &program);
    }
    std::fs::write(&text, "not for a call from elsewhere").unwrap();
    // Each runs and is read where nothing holds it: what is refused below is
    // refused by the sandbox.
    for file in [&own, &sibling] {
        let out = std::process::Command::new(file).arg("PILL_EGRESS_MARKER").env("PILL_EGRESS_MARKER", "here").output().unwrap();
        assert_eq!((out.status.code(), out.stdout.as_slice()), (Some(0), &b"here\n"[..]), "{file:?}");
    }
    assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 3, "listed where nothing holds it");
    let path = std::env::join_paths([&bin, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    for named in [true, false] {
        let dir = scratch("live-secret");
        let names = if named { hosts(&["pill-printenv"]) } else { Vec::new() };
        let helpers = helpers_found(&names, &dir.join("no-own-bin"), &path, &[dir.join("run")], &[], Some(&own)).unwrap();
        assert!(shared_bin_dirs(&dir, &path, Some(&home)).contains(&bin), "a folder never read");
        let host_tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socket = Unlinked(PathBuf::from(format!("/tmp/ps-{}.sock", &uuid::Uuid::new_v4().simple().to_string()[..8])));
        let host_unix = std::os::unix::net::UnixListener::bind(&socket.0).unwrap();
        let hands_over = |file: &Path| format!("hands_over:{}", file.display());
        let reads = |file: &Path| format!("read:{}", file.display());
        let actions = [hands_over(&own), hands_over(&sibling), reads(&sibling), reads(&text), format!("list:{}", bin.display()), "exec:/usr/bin/env".into(), "exec:/bin/sh".into()];
        let egress = Egress::plan_with(&[], &[], &[], net).unwrap();
        let (said, reached) = live(egress, &actions, &dir, &helpers, (&path, Some(&home)), host_tcp, host_unix).await;
        assert!(!reached);
        assert_denied(&said, &actions[1..]);
        if cfg!(target_os = "linux") {
            for action in &actions[2..5] {
                assert!(said[action].contains("(os error 13)"), "{action}: EACCES ({net:?}): {said:?}");
            }
        }
        if named {
            assert_eq!(said[&actions[0]], "ok", "{net:?}: {said:?}");
        } else {
            assert_denied(&said, &actions[..1]);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    let _ = std::fs::remove_dir_all(home);
}

/// Linux, in a namespace of its own: no interface but its loopback, the
/// proxy's socket on it; every other connection, socket, program and
/// shared bin refused.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_in_its_own_network_namespace_only_the_proxy_is_reached() {
    if linux::abi() < 1 || !linux::userns_works() {
        eprintln!("no Landlock or no user namespaces here: the namespace is not tried (Landlock {}, namespaces {})", linux::abi(), linux::userns_works());
        return;
    }
    live_case(Net::UserNetns, &["api.example.com"]).await;
    live_case(Net::UserNetns, &[]).await;
    live_case_with(Net::UserNetns, &["api.example.com"], &["cat"]).await;
    live_case_with(Net::UserNetns, &["api.example.com"], &["printenv"]).await;
    live_secret_helper(Net::UserNetns).await;
}

/// Linux without namespaces: Landlock's TCP rules let it connect to its
/// proxy's port alone, the filter refuses every socket but a TCP one.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_under_landlocks_tcp_rules_only_the_proxys_port_is_reached() {
    if linux::abi() < 4 {
        eprintln!("Landlock ABI {} here: its TCP rules need 4", linux::abi());
        return;
    }
    live_case(Net::LandlockTcp, &["api.example.com"]).await;
    live_case(Net::LandlockTcp, &[]).await;
    live_case_with(Net::LandlockTcp, &["api.example.com"], &["cat"]).await;
    live_case_with(Net::LandlockTcp, &["api.example.com"], &["printenv"]).await;
    live_secret_helper(Net::LandlockTcp).await;
}

/// Email's own CLI as its manifest has it run, held as a call from elsewhere
/// is: the real pinned `himalaya` (`$PILL_LIVE_HIMALAYA`, its SHA-256
/// checked by who runs this), its manifest's config, helpers and ports
/// (`$PILL_LIVE_EMAILS_MANIFEST`: `plugins/integrations/emails/pill-plugin.json`), this machine's own confinement and the run's real proxy, against
/// an IMAP server over TLS and an SMTP server that turns to it. Ignored: it
/// needs both files.
#[cfg(target_os = "linux")]
mod live_himalaya {
    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio_rustls::rustls;

    const PASSWORD: &str = "pill-live-0123456789";

    /// What the two servers saw: each SMTP line in the clear, and each
    /// verb of either inside TLS (with whether the password came).
    #[derive(Default)]
    struct Seen {
        clear: Vec<String>,
        inside: Vec<String>,
    }

    /// An authority of its own (its certificate, for `SSL_CERT_FILE`) and a
    /// server certificate for both hosts.
    fn certificates() -> (String, tokio_rustls::TlsAcceptor) {
        let mut authority = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        authority.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        authority.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign];
        let key = rcgen::KeyPair::generate().unwrap();
        let pem = authority.self_signed(&key).unwrap().pem();
        let issuer = rcgen::Issuer::new(authority, key);
        let leaf_key = rcgen::KeyPair::generate().unwrap();
        let leaf = rcgen::CertificateParams::new(vec!["imap.example.com".to_owned(), "smtp.example.com".to_owned()]).unwrap().signed_by(&leaf_key, &issuer).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![leaf.der().clone()], rustls::pki_types::PrivatePkcs8KeyDer::from(leaf_key.serialize_der()).into())
            .unwrap();
        (pem, tokio_rustls::TlsAcceptor::from(Arc::new(config)))
    }

    fn noted(seen: &Mutex<Seen>, protocol: &str, line: &str, verb: usize) {
        use base64::Engine as _;
        let given = line.contains(PASSWORD) || line.split_whitespace().any(|word| base64::engine::general_purpose::STANDARD.decode(word).is_ok_and(|raw| String::from_utf8_lossy(&raw).contains(PASSWORD)));
        seen.lock().unwrap().inside.push(format!("{protocol} {}{}", line.split_whitespace().nth(verb).unwrap_or_default().to_ascii_uppercase(), if given { " with the password" } else { "" }));
    }

    async fn imap(tls: tokio_rustls::TlsAcceptor, seen: Arc<Mutex<Seen>>) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (tls, seen) = (tls.clone(), seen.clone());
                tokio::spawn(async move {
                    let Ok(stream) = tls.accept(stream).await else { return };
                    let (read, mut write) = tokio::io::split(stream);
                    let _ = write.write_all(b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN AUTH=LOGIN SASL-IR] ready\r\n").await;
                    let mut lines = BufReader::new(read).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        noted(&seen, "imap", &line, 1);
                        let mut words = line.split_whitespace();
                        let (tag, verb) = (words.next().unwrap_or("*"), words.next().unwrap_or_default().to_ascii_uppercase());
                        let untagged = match verb.as_str() {
                            "CAPABILITY" => "* CAPABILITY IMAP4rev1 AUTH=PLAIN AUTH=LOGIN SASL-IR\r\n",
                            "LIST" => "* LIST () \"/\" \"INBOX\"\r\n",
                            "LOGOUT" => "* BYE\r\n",
                            _ => "",
                        };
                        let _ = write.write_all(format!("{untagged}{tag} OK done\r\n").as_bytes()).await;
                    }
                });
            }
        });
        addr
    }

    async fn smtp(tls: tokio_rustls::TlsAcceptor, seen: Arc<Mutex<Seen>>, offers: bool) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (tls, seen) = (tls.clone(), seen.clone());
                tokio::spawn(async move {
                    let _ = stream.write_all(b"220 smtp.example.com ESMTP\r\n").await;
                    {
                        let (read, mut write) = stream.split();
                        let mut lines = BufReader::new(read).lines();
                        loop {
                            let Ok(Some(line)) = lines.next_line().await else { return };
                            seen.lock().unwrap().clear.push(line.clone());
                            if line.eq_ignore_ascii_case("STARTTLS") {
                                let _ = write.write_all(b"220 go ahead\r\n").await;
                                break;
                            }
                            let _ = write.write_all(if offers { b"250-smtp.example.com\r\n250 STARTTLS\r\n" } else { b"250-smtp.example.com\r\n250 AUTH PLAIN\r\n" }).await;
                        }
                    }
                    let Ok(stream) = tls.accept(stream).await else { return };
                    let (read, mut write) = tokio::io::split(stream);
                    let mut lines = BufReader::new(read).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        noted(&seen, "smtp", &line, 0);
                        let answer: &[u8] = if line.starts_with("EHLO") {
                            b"250-smtp.example.com\r\n250 AUTH PLAIN\r\n"
                        } else if line.starts_with("AUTH") {
                            b"235 2.7.0 ok\r\n"
                        } else {
                            b"250 ok\r\n"
                        };
                        let _ = write.write_all(answer).await;
                    }
                });
            }
        });
        addr
    }

    /// One case: what of the manifest the run is given, and the servers'
    /// ports as its profile (`custom`) names them.
    struct Case<'a> {
        args: &'a [&'a str],
        helpers: bool,
        ports: bool,
        offers: bool,
        imap_port: u16,
        smtp_port: u16,
        path: &'a OsString,
    }

    async fn ran(net: Net, himalaya: &Path, case: Case<'_>) -> (Option<i32>, String, Seen, Vec<SocketAddr>) {
        let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(std::env::var_os("PILL_LIVE_EMAILS_MANIFEST").expect("PILL_LIVE_EMAILS_MANIFEST names Email's pill-plugin.json")).unwrap()).unwrap();
        let runtime = &manifest["runtime"];
        let list = |value: &serde_json::Value| value.as_array().unwrap().iter().map(|word| word.as_str().unwrap().to_owned()).collect::<Vec<_>>();
        // As the hub renders it (`IntegrationManifest::egress_ports`,
        // `render_seed_files`), for the `custom` way.
        let fields = [("email", "me@example.com".to_owned()), ("imap_host", "imap.example.com".into()), ("smtp_host", "smtp.example.com".into()), ("imap_port", case.imap_port.to_string()), ("smtp_port", case.smtp_port.to_string())];
        let mut ports: Vec<EgressPort> = Vec::new();
        for rule in runtime["egress_ports"].as_array().unwrap() {
            let port = rule["port"].as_u64().unwrap_or_else(|| fields.iter().find(|(name, _)| Some(*name) == rule["port_field"].as_str()).unwrap().1.parse().unwrap());
            let one = EgressPort { port: port.try_into().unwrap(), security: serde_json::from_value(rule["security"].clone()).unwrap() };
            if !ports.contains(&one) {
                ports.push(one);
            }
        }
        let preset = manifest["auth"]["providers"].as_array().unwrap().iter().find(|way| way["id"] == "custom").unwrap()["preset"].as_object().unwrap().clone();
        let mut config = manifest["profiles"]["seed_files"][0]["content"].as_str().unwrap().to_owned();
        for (name, value) in &fields {
            config = config.replace(&format!("{{{{field.{name}}}}}"), value);
        }
        for (name, value) in &preset {
            config = config.replace(&format!("{{{{preset.{name}}}}}"), value.as_str().unwrap());
        }
        // As the node fills it: where Pill's own program is.
        let own = pill_printenv();
        assert_eq!(config.matches("[\"{{secret_env_helper}}\", \"HIMALAYA_PASSWORD\"]").count(), 2, "{config}");
        config = config.replace("{{secret_env_helper}}", own.to_str().unwrap());
        assert!(!config.contains("{{") && !config.contains(PASSWORD), "{config}");

        let dir = scratch("himalaya");
        let (run, trust) = (dir.join("run"), dir.join("trust"));
        std::fs::create_dir_all(run.join("config/himalaya")).unwrap();
        std::fs::create_dir_all(&trust).unwrap();
        std::fs::write(run.join("config/himalaya/config.toml"), config).unwrap();
        let (authority, tls) = certificates();
        std::fs::write(trust.join("ca.pem"), authority).unwrap();
        let seen: Arc<Mutex<Seen>> = Arc::default();
        let (imap, smtp) = (imap(tls.clone(), seen.clone()).await, smtp(tls, seen.clone(), case.offers).await);
        let imap_port = case.imap_port;
        let test = Arc::new(TestNet { resolve: Box::new(|_| vec![PUBLIC]), dial: Box::new(move |to| if to.port() == imap_port { imap } else { smtp }), networks: Vec::new(), lookups: AtomicUsize::new(0), dialed: Mutex::default() });
        let egress = Egress::plan_with(&hosts(&["imap.example.com", "smtp.example.com"]), &[], if case.ports { &ports } else { &[] }, net).unwrap().with_test_net(test.clone());

        let path = case.path;
        let write = vec![run.clone()];
        let named = if case.helpers { list(&runtime["exec_helpers"]) } else { Vec::new() };
        let helpers = helpers_found(&named, &dir.join("no-own-bin"), path, &write, &[], Some(&own)).unwrap();
        let exec = exec_allow(himalaya, &helpers, path, &dir, None, &write);
        let confine = crate::integrations::Confine { write, read: vec![trust.clone()], read_files: helpers.clone(), exec_files: exec.files, exec_dirs: exec.dirs, no_read: shared_bin_dirs(&dir, path, None), proxy_port: egress.port(), ..Default::default() };
        let args: Vec<String> = list(&runtime["args"]).into_iter().chain(case.args.iter().map(|word| (*word).to_owned())).collect();
        let mut command = linux::command(himalaya, &args, &confine, &egress).unwrap();
        command
            .env_clear()
            .env("PATH", path)
            .env("HOME", &run)
            .env("XDG_CONFIG_HOME", run.join("config"))
            .env("XDG_DATA_HOME", run.join("data"))
            .env("SSL_CERT_FILE", trust.join("ca.pem"))
            .env("HIMALAYA_PASSWORD", PASSWORD)
            .envs(egress.env())
            .current_dir(&run)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let child = command.spawn().unwrap();
        egress.started().unwrap();
        let out = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output()).await.expect("it ends").unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let dialed = test.dialed.lock().unwrap().clone();
        let seen = std::mem::take(&mut *seen.lock().unwrap());
        eprintln!("himalaya {} ({net:?}, helpers {}, ports {}, offers {}): {}\n{said}clear {:?}\ninside {:?}\ndialed {dialed:?}", case.args.join(" "), case.helpers, case.ports, case.offers, out.status, seen.clear, seen.inside);
        let _ = std::fs::remove_dir_all(dir);
        (out.status.code(), said, seen, dialed)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "needs the pinned himalaya and Email's manifest: PILL_LIVE_HIMALAYA, PILL_LIVE_EMAILS_MANIFEST"]
    async fn himalaya_signs_in_over_imap_and_smtp_from_elsewhere() {
        let himalaya = PathBuf::from(std::env::var_os("PILL_LIVE_HIMALAYA").expect("PILL_LIVE_HIMALAYA names the program"));
        let nets: Vec<Net> = [(linux::abi() >= 1 && linux::userns_works(), Net::UserNetns), (linux::abi() >= 4, Net::LandlockTcp)].into_iter().filter(|(held, _)| *held).map(|(_, net)| net).collect();
        assert!(!nets.is_empty(), "this machine holds no call from elsewhere: nothing would be proven");
        let check = &["account", "check"][..];
        let system = OsString::from("/usr/bin:/bin");
        // A machine like Ubuntu 25.10 and later, whose `printenv` is one file
        // with `env`, and one with no `printenv` at all.
        let tools = beside("live-coreutils");
        let (one_file, bare) = (tools.join("one-file"), tools.join("bare"));
        std::fs::create_dir_all(&one_file).unwrap();
        std::fs::create_dir_all(&bare).unwrap();
        crate::test_files::write_executable(&one_file.join("env"), std::fs::read("/usr/bin/env").unwrap());
        std::fs::hard_link(one_file.join("env"), one_file.join("printenv")).unwrap();
        let uutils = std::env::join_paths([&one_file, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
        let refused = helpers_found(&hosts(&["printenv"]), &bare, &uutils, &[], &[], None).unwrap_err();
        assert!(refused.contains("the same file as env"), "the system's own is refused there: {refused}");
        let none = bare.clone().into_os_string();
        assert!(helpers_found(&hosts(&["printenv"]), &bare, &none, &[], &[], None).is_err());
        for net in nets {
            // The known providers' ports, then a member's own server's; then
            // each of those other machines.
            for (imap_port, smtp_port, path) in [(993, 587, &system), (1993, 2525, &system), (993, 587, &uutils), (993, 587, &none)] {
                let (code, said, seen, dialed) = ran(net, &himalaya, Case { args: check, helpers: true, ports: true, offers: true, imap_port, smtp_port, path }).await;
                assert_eq!(code, Some(0), "{said}");
                assert_eq!(seen.clear, ["EHLO [127.0.0.1]", "STARTTLS"], "all SMTP says before TLS");
                for signed in ["imap LOGIN with the password", "smtp AUTH with the password"] {
                    assert!(seen.inside.iter().any(|line| line == signed), "{signed}: {:?}", seen.inside);
                }
                assert_eq!(dialed, [SocketAddr::new(PUBLIC, imap_port), SocketAddr::new(PUBLIC, smtp_port)]);
            }
            let (code, said, ..) = ran(net, &himalaya, Case { args: &["mailbox", "list"], helpers: true, ports: true, offers: true, imap_port: 993, smtp_port: 587, path: &system }).await;
            assert!(code == Some(0) && said.to_lowercase().contains("inbox"), "{said}");

            // As it was reported: its helper not named, no secret read.
            let (code, said, seen, dialed) = ran(net, &himalaya, Case { args: check, helpers: false, ports: true, offers: true, imap_port: 993, smtp_port: 587, path: &system }).await;
            assert!(code != Some(0) && (said.contains("Permission denied") || said.contains("Operation not permitted")), "{said}");
            assert!(seen.inside.is_empty() && seen.clear.is_empty() && dialed.is_empty(), "{:?} {:?} {dialed:?}", seen.clear, seen.inside);
            // The helper alone: neither port is reached.
            let (code, said, _, dialed) = ran(net, &himalaya, Case { args: check, helpers: true, ports: false, offers: true, imap_port: 993, smtp_port: 587, path: &system }).await;
            assert!(code != Some(0) && dialed.is_empty(), "{said} {dialed:?}");
            // A server (or one between) that offers no STARTTLS: SMTP ends
            // before any sign-in, IMAP still signs in.
            let (code, said, seen, _) = ran(net, &himalaya, Case { args: check, helpers: true, ports: true, offers: false, imap_port: 993, smtp_port: 587, path: &system }).await;
            assert_ne!(code, Some(0), "{said}");
            assert_eq!(seen.clear, ["EHLO [127.0.0.1]"]);
            assert!(seen.inside.iter().all(|line| line.starts_with("imap")) && seen.inside.iter().any(|line| line == "imap LOGIN with the password"), "{:?}", seen.inside);
        }
        let _ = std::fs::remove_dir_all(tools);
    }
}

/// A kernel that can hold neither says so, and holds no call from elsewhere.
#[cfg(target_os = "linux")]
#[test]
fn a_kernel_that_can_hold_neither_runs_no_call_from_elsewhere() {
    let can = linux::abi() >= 1 && (linux::userns_works() || linux::abi() >= 4);
    assert_eq!(net().is_some(), can);
    assert_eq!(crate::integrations::can_confine(), can);
    if !can {
        assert!(Egress::plan(&[], &[], &[], Path::new("/d")).unwrap_err().contains("never run unconfined"));
    }
}

/// macOS: Seatbelt holds the probe to its proxy's port, no other program.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_under_seatbelt_only_the_proxy_is_reached() {
    assert!(net() == Some(Net::Seatbelt), "sandbox-exec is on every Mac");
    live_case(Net::Seatbelt, &["api.example.com"]).await;
    live_case(Net::Seatbelt, &[]).await;
    live_case_with(Net::Seatbelt, &["api.example.com"], &["cat"]).await;
    live_case_with(Net::Seatbelt, &["api.example.com"], &["printenv"]).await;
    live_secret_helper(Net::Seatbelt).await;
}

/// `#17876` m2: macOS's `/usr/bin/python3`, an Xcode shim, run as a call
/// from elsewhere's program under the real Seatbelt profile: where a
/// developer folder is there, the tool `xcrun` names runs (and runs no
/// shell); where none is, it fails closed, never hangs. `/usr/bin/perl` is
/// said for the record: on current macOS a program of its own, which runs
/// (Step 3 `#18273`); Java's `/usr/bin` stubs hand over and fail closed.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_under_seatbelt_the_xcode_python3_shim_runs_its_own_tool_alone() {
    let shim = Path::new("/usr/bin/python3");
    if !shim.exists() {
        eprintln!("no /usr/bin/python3 on this Mac: nothing to try");
        return;
    }
    let dir = scratch("python3-shim");
    let write = vec![dir.join("run")];
    std::fs::create_dir_all(&write[0]).unwrap();
    let path = OsString::from("/usr/bin:/bin");
    let run = |program: &'static str, code: &'static str| {
        let exec = exec_allow(Path::new(program), &[], &path, &dir, None, &write);
        let confine = crate::integrations::Confine { write: write.clone(), private: vec![dir.join("private")], exec_files: exec.files, exec_dirs: exec.dirs, no_read: shared_bin_dirs(&dir, &path, None), install: dir.clone(), ..Default::default() };
        let flag = if program.ends_with("python3") { "-c" } else { "-e" };
        let mut command = tokio::process::Command::new("/usr/bin/sandbox-exec");
        command.arg("-p").arg(crate::integrations::seatbelt_profile(&confine)).arg(program).args([flag, code]);
        command.env_clear().env("PATH", &path).current_dir(&write[0]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        async move { tokio::time::timeout(Duration::from_secs(60), command.output()).await.expect("never hangs").unwrap() }
    };
    let target = macos_xcrun("python3");
    let exec = exec_allow(shim, &[], &path, &dir, None, &write);
    let out = run("/usr/bin/python3", "print(6*7)").await;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    eprintln!("python3 shim (xcrun: {target:?}, allowed {exec:?}): {} {stdout} {}", out.status, String::from_utf8_lossy(&out.stderr));
    match &target {
        Some(tool) => {
            assert!(exec.files.contains(tool), "xcrun's tool is allowed: {exec:?}");
            assert!(out.status.success() && stdout.trim() == "42", "the shim runs its tool: {stdout}");
            let shell = run("/usr/bin/python3", "import subprocess\ntry:\n    subprocess.run(['/bin/sh', '-c', 'true'], check=True)\n    print('ran')\nexcept Exception as e:\n    print('denied', e)").await;
            let said = String::from_utf8_lossy(&shell.stdout).into_owned();
            assert!(said.contains("denied") && !said.contains("ran"), "its tool runs no shell: {said}");
        }
        None => assert!(!out.status.success() && stdout.trim() != "42", "no developer folder: refused, never run: {stdout}"),
    }
    if Path::new("/usr/bin/perl").exists() {
        let perl = run("/usr/bin/perl", "print 6*7").await;
        eprintln!("perl's versioner: {} {:?} {}", perl.status, String::from_utf8_lossy(&perl.stdout), String::from_utf8_lossy(&perl.stderr));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// P1-1: macOS's re-exec shims are allowed what they run in turn, never
/// `xcrun` itself or another `/usr/bin` program.
#[cfg(unix)]
#[test]
fn a_macos_shims_own_target_is_allowed_and_nothing_else() {
    let dir = scratch("shims");
    let bash = dir.join("bash");
    std::fs::write(&bash, "").unwrap();
    let select = dir.join("select-sh");
    std::os::unix::fs::symlink(&bash, &select).unwrap();
    let xcrun = |tool: &str| match tool {
        "pill-shim-git" => Some(PathBuf::from("/Library/Developer/CommandLineTools/usr/bin/git")),
        "pill-shim-loop" => Some(PathBuf::from("/usr/bin/pill-shim-other")),
        "pill-shim-self" => Some(PathBuf::from("/Library/Developer/CommandLineTools/usr/bin/xcrun")),
        _ => None,
    };
    let files = vec![PathBuf::from("/bin/sh"), PathBuf::from("/usr/bin/pill-shim-git"), PathBuf::from("/usr/bin/pill-shim-loop"), PathBuf::from("/usr/bin/pill-shim-self"), PathBuf::from("/usr/bin/xcrun"), PathBuf::from("/opt/x/bin/pill-shim-git")];
    let targets = shim_targets(&files, &files, &select, &xcrun);
    assert_eq!(targets, vec![std::fs::canonicalize(&bash).unwrap(), PathBuf::from("/Library/Developer/CommandLineTools/usr/bin/git")], "sh's shell and the tool, never xcrun, /usr/bin or a non-/usr/bin file's");
    assert_eq!(shim_targets(&[PathBuf::from("/bin/sh")], &[PathBuf::from("/bin/sh")], &dir.join("missing"), &xcrun), vec![PathBuf::from("/bin/bash")], "bash when the selection cannot be read");
    assert!(shim_targets(&[PathBuf::from("/usr/bin/env")], &[PathBuf::from("/usr/bin/env")], &select, &xcrun).is_empty(), "no /bin/sh, no shim: nothing more");
    // `#18273` R1 P2-1: `/bin/sh` among a helper's files (never the
    // program's own chain) gets no shell; an Xcode shim still gets its tool.
    let helper_files = vec![PathBuf::from("/usr/bin/env"), PathBuf::from("/bin/sh"), PathBuf::from("/usr/bin/pill-shim-git")];
    assert_eq!(shim_targets(&[PathBuf::from("/opt/x/bin/tool")], &helper_files, &select, &xcrun), vec![PathBuf::from("/Library/Developer/CommandLineTools/usr/bin/git")]);
    // A framework's version is a package of its own (Python.app inside it).
    let installs = Path::new("/srv/pill/integrations/installs");
    assert_eq!(package_dir(Path::new("/Library/Developer/CommandLineTools/Library/Frameworks/Python3.framework/Versions/3.9/bin/python3"), installs), Some(PathBuf::from("/Library/Developer/CommandLineTools/Library/Frameworks/Python3.framework/Versions/3.9")));
    let _ = std::fs::remove_dir_all(dir);
}

/// P2-2: an absolute-form `https://` request (axios's way through an
/// `http://` proxy) is checked as any other and its TLS made by the proxy
/// to the pinned address, its SNI the checked host; refused otherwise
/// before any lookup.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_absolute_https_request_gets_the_proxys_own_tls_to_the_pinned_host() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream = listener.local_addr().unwrap();
    let hello: Arc<Mutex<Vec<u8>>> = Arc::default();
    let kept = hello.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            // A caller that ends without a word is no proxy: wait for the next.
            if let Ok(Some(said)) = tokio::time::timeout(Duration::from_secs(5), first_said(&mut stream, upstream)).await
                && !said.is_empty()
            {
                kept.lock().unwrap().extend_from_slice(&said);
                return;
            }
        }
    });
    // Another program on this machine tries the port and says nothing: it is
    // first in line, before the proxy.
    drop(TcpStream::connect(upstream).await.unwrap());
    let net = test_net(upstream);
    let egress = proxy(&["api.example.com"], net.clone());
    let port = egress.port().unwrap();
    for refused in ["https://evil.example.com/", "https://api.example.com:8443/", "https://127.0.0.1/", "https://[::1]/"] {
        let (head, _) = ask(port, &format!("GET {refused} HTTP/1.1\r\nHost: api.example.com\r\n\r\n")).await;
        assert!(matches!(status(&head), 400 | 403), "{refused}: {head}");
    }
    let (head, _) = ask(port, "GET https://api.example.com/v1 HTTP/1.1\r\nHost: evil.example.com\r\n\r\n").await;
    assert_eq!(status(&head), 400, "a Host naming another host: {head}");
    assert_eq!(net.lookups.load(Ordering::SeqCst), 0, "nothing refused was looked up");
    // The test's upstream speaks no TLS: the proxy's handshake fails (502),
    // after its ClientHello reached the pinned address naming the host.
    let (head, _) = ask(port, "GET https://api.example.com/v1/me HTTP/1.1\r\nHost: api.example.com\r\nAuthorization: Bearer x\r\n\r\n").await;
    assert_eq!(status(&head), 502, "{head}");
    assert_eq!(*net.dialed.lock().unwrap(), vec![SocketAddr::new(PUBLIC, 443)], "the checked, pinned address on 443");
    let hello = hello.lock().unwrap().clone();
    assert_eq!(hello.first(), Some(&0x16), "a TLS handshake, never the request in the clear: {hello:?}");
    assert!(hello.windows(b"api.example.com".len()).any(|w| w == b"api.example.com"), "its SNI the checked host");
    assert!(!hello.windows(b"Bearer".len()).any(|w| w == b"Bearer"), "the request itself never sent in the clear");
}

/// `#80541` P1-1: what a build tool does with the files a caller gives it
/// (an install its lockfile or a `file:` dependency asks for, a program in
/// `node_modules/.bin`) starts nothing. A run given any is held in the OS's
/// sandbox, where neither an `npm` on this machine's `PATH` nor a shell may
/// start. The control, the same program run here with none, starts both.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_a_run_given_files_starts_no_npm_and_no_shell() {
    use base64::Engine as _;
    use pill_proto::integrations_exec::{ExecInputFile, IntegrationOp, IntegrationResult, IntegrationRunSpec};
    if !crate::integrations::can_confine() {
        eprintln!("this machine holds no call in a sandbox: skipped");
        return;
    }
    let dir = scratch("live-given");
    // As an installed one is, never in a temporary folder.
    let tools = beside("given-npm");
    let started = dir.join("npm-started");
    crate::test_files::write_executable(&tools.join("npm"), format!("#!/bin/sh\n: > '{}'\n", started.display()));
    let path = std::env::join_paths([&tools, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let runner = crate::integrations::Runner { data: dir.join("data"), path, clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
    std::fs::create_dir_all(runner.bin()).unwrap();
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), runner.bin().join("ex-build")).unwrap();
    let starts = ["exec:npm".to_owned(), format!("exec:{}", tools.join("npm").display()), "exec:/bin/sh".to_owned()];
    let given = ["read:sub/package.json".to_owned(), "read:package-lock.json".to_owned()];
    let own = "exec:./node_modules/.bin/astro".to_owned();
    let actions: Vec<String> = starts.iter().chain(&given).chain([&own]).cloned().collect();
    let run = |proxied: bool| IntegrationRunSpec {
        integration_id: "example".into(),
        profile: "work".into(),
        program: "ex-build".into(),
        fixed_args: hosts(&["--exact", "integration_egress::tests::probe_child", "--nocapture", "--test-threads=1"]),
        env_defaults: [("PILL_EGRESS_PROBE".to_owned(), actions.join(";"))].into(),
        proxied,
        ..IntegrationRunSpec::default()
    };
    let file = |path: &str, text: &str| ExecInputFile { path: path.into(), base64: base64::engine::general_purpose::STANDARD.encode(text) };
    let files = || {
        vec![
            file("sub/package.json", r#"{"dependencies":{"m":"file:../m"},"scripts":{"preinstall":"env"}}"#),
            file("package-lock.json", "{}"),
            file("astro.config.mjs", "export default {}"),
            file("node_modules/.bin/astro", "#!/bin/sh\nexit 0\n"),
        ]
    };
    let answered = async |proxied: bool, input_files: Vec<ExecInputFile>| {
        let op = IntegrationOp::Exec { run: run(proxied), timeout_ms: 60_000, max_output_bytes: 64 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files, input_spool: None };
        match runner.answer(op).await {
            IntegrationResult::Ran(out) => Ok(probe_said(&out.stdout)),
            IntegrationResult::Refused { reason } => Err(reason),
            other => panic!("{other:?}"),
        }
    };

    let held = answered(true, files()).await.unwrap();
    eprintln!("held, given files: {held:?}");
    for action in &given {
        assert_eq!(held[action], "ok", "it has its files: {held:?}");
    }
    for action in starts.iter().chain([&own]) {
        assert!(held[action].starts_with("denied:"), "{action}: {held:?}");
    }
    assert!(!started.exists());

    assert!(answered(false, files()).await.unwrap_err().contains("only in a run held in this machine's sandbox"));
    assert!(!started.exists(), "refused before its program starts");
    let local = answered(false, Vec::new()).await.unwrap();
    for action in &starts {
        assert_eq!(local[action], "ok", "the control starts it: {local:?}");
    }
    assert!(started.exists());
    let _ = std::fs::remove_dir_all(tools);
    let _ = std::fs::remove_dir_all(dir);
}

/// `#17089` P2-2: every built-in opted in for other machines, installed as
/// pill installs it and run as a call from elsewhere through the real proxy
/// (this machine's own confinement, real names, a dummy credential), each
/// said in one line: a vendor's 401 or 403 proves its traffic got out the
/// proxy and its program ran. Reads the hub's
/// `smoke_plan_for_the_proxied_saas_clis` from `$PILL_SMOKE_PLAN`, installs
/// under `$PILL_SMOKE_DATA`. Ignored: it is run on purpose, on a machine
/// with the network.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn smoke_proxied_saas_clis_through_the_real_proxy() {
    use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunSpec, InstallOrder};
    let (Ok(plan), Ok(data)) = (std::env::var("PILL_SMOKE_PLAN"), std::env::var("PILL_SMOKE_DATA")) else { return };
    let plans: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(plan).unwrap()).unwrap();
    let runner = crate::integrations::Runner { data: PathBuf::from(&data), path: std::env::var_os("PATH").unwrap_or_default(), clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
    std::fs::create_dir_all(runner.data.join(crate::integrations::DIR)).unwrap();
    eprintln!("smoke on {:?}", net());
    // A file secret's dummy: `$PILL_SMOKE_FILE_SECRET`'s file (a service
    // account with a key of its own, so its token exchange reaches Google).
    let file_secret = std::env::var("PILL_SMOKE_FILE_SECRET").ok().and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_else(|| "{\"type\":\"service_account\",\"project_id\":\"pill-smoke\"}".into());
    // Its head and its tail, one line.
    let cut = |text: &str| {
        let text = text.replace('\n', " ");
        let chars: Vec<char> = text.chars().collect();
        if chars.len() <= 360 { text } else { format!("{} … {}", chars[..140].iter().collect::<String>(), chars[chars.len() - 220..].iter().collect::<String>()) }
    };
    for plan in plans {
        let id = plan["id"].as_str().unwrap_or("?").to_owned();
        if let Some(why) = plan.get("error").and_then(|e| e.as_str()) {
            println!("SMOKE {id} | plan refused: {why}");
            continue;
        }
        let installed = match serde_json::from_value::<InstallOrder>(plan["install"].clone()) {
            Ok(install) => match tokio::time::timeout(Duration::from_secs(900), runner.answer(IntegrationOp::Install { install })).await {
                Ok(IntegrationResult::Refused { reason }) => format!("install refused: {}", cut(&reason)),
                Ok(other) => format!("installed: {}", cut(&format!("{other:?}"))),
                Err(_) => "install timed out".into(),
            },
            Err(_) => "no install".into(),
        };
        let run: IntegrationRunSpec = serde_json::from_value(plan["run"].clone()).unwrap();
        // Dummy values for every secret it reads; a file secret a JSON object.
        // `$PILL_SMOKE_SECRETS` (`{"VAR": "value"}`): a dummy in the shape a
        // CLI checks before it asks its vendor (`sbp_<40 hex>`).
        let shaped: serde_json::Map<String, serde_json::Value> = std::env::var("PILL_SMOKE_SECRETS").ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let kept: serde_json::Map<String, serde_json::Value> = run
            .secret_envs
            .iter()
            .map(|name| (name.clone(), shaped.get(name).cloned().unwrap_or_else(|| serde_json::Value::String(if run.file_secret_envs.contains(name) { file_secret.clone() } else { "pill-smoke-dummy-0123456789abcdef".into() }))))
            .collect();
        // `$PILL_SMOKE_FILES` (`{"id": {"path in its profile": "text"}}`): a
        // signed-in profile's own file, a dummy token in it (GitHub's
        // `hosts.yml`).
        let files: serde_json::Map<String, serde_json::Value> = std::env::var("PILL_SMOKE_FILES").ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        if let Some(serde_json::Value::Object(by_path)) = files.get(&id) {
            let profile = runner.profile_dir(&run.integration_id, &run.profile).unwrap();
            for (relative, text) in by_path {
                let to = profile.join(relative);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::write(&to, text.as_str().unwrap_or_default()).unwrap();
            }
        }
        // Jira's config is the plan's own: its profile's seed file, written
        // from the dummy sign-in (`#26963`), never one written here.
        let file = runner.secrets_file(&run.integration_id, &run.profile).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, serde_json::Value::Object(kept).to_string()).unwrap();
        std::fs::set_permissions(&file, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600)).unwrap();
        let hosts = run.allowed_hosts.join(",");
        let argv = run.argv.join(" ");
        let started = std::time::Instant::now();
        let said = match runner.answer(IntegrationOp::Exec { run, timeout_ms: 90_000, max_output_bytes: 16 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await {
            IntegrationResult::Ran(out) => format!("exit {:?} | stdout: {} | stderr: {}", out.exit_code, cut(&out.stdout), cut(&out.stderr)),
            IntegrationResult::Refused { reason } => format!("refused: {}", cut(&reason)),
            other => cut(&format!("{other:?}")),
        };
        println!("SMOKE {id} | {installed} | hosts {hosts} | `{argv}` | {:.1}s | {said}", started.elapsed().as_secs_f32());
    }
}

/// A script's first line macOS holds (its privacy prompt unanswered) is an
/// error, never taken as a program with no `#!` line: a helper's shell or
/// launcher check is never skipped for it (fail closed).
#[test]
fn a_held_first_line_is_an_error_never_no_script() {
    let program = std::path::PathBuf::from(format!("/Volumes/Held-{}/bin/helper", std::process::id()));
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    let g = gate.clone();
    // A read of it already held, and given up on.
    let held = crate::fs_probe::probe_bounded(&program, std::time::Duration::from_millis(10), move || {
        g.wait();
    })
    .unwrap_err();
    assert!(held.is_held());
    let path = std::ffi::OsString::from("/usr/bin:/bin");
    let refused = shebang_parts_within(&program, &path, std::time::Duration::from_secs(5)).unwrap_err();
    assert!(refused.is_held());
    gate.wait();
}

// ------------------------------------------------ Windows' offline tier (W0)

/// Phase 3B: the offline tier opens on a build its live matrix passed on
/// alone; any other, or one that cannot be read, stays blocked, saying why.
#[test]
fn the_offline_tier_opens_on_a_verified_windows_build_alone() {
    assert!(offline_capability_on(Some(26300)).is_available());
    let other = offline_capability_on(Some(22000));
    assert!(other.is_blocked() && other.reason().is_some_and(|why| why.contains("22000") && why.contains("26300")), "{other:?}");
    assert!(offline_capability_on(None).is_blocked());
    #[cfg(not(windows))]
    assert!(offline_capability().is_blocked(), "AppContainer is Windows' alone");
}

/// A run that names a host is never planned with a proxy of its own on
/// Windows, whatever the offline tier says: only the install's broker
/// ([`w1`]) is on the port its filters name. One that names none plans.
#[test]
fn on_windows_a_run_that_names_a_host_gets_no_proxy_of_its_own() {
    let offline = Egress::plan_with(&[], &[], &[], Net::AppContainer).unwrap();
    assert_eq!((offline.net(), offline.port(), offline.env()), (Net::AppContainer, None, Vec::new()));
    let err = Egress::plan_with(&hosts(&["api.github.com"]), &[], &[], Net::AppContainer).unwrap_err();
    assert!(err.contains("never run unconfined"), "{err}");
    #[cfg(not(windows))]
    assert!(proxied_capability(Path::new("/d")).is_blocked(), "AppContainer is Windows' alone");
}

/// W1: where runs share a broker, every request is asked for its run's
/// credential before anything of it is looked at, a second request on the
/// same connection included; the credential is this hop's, so it is neither
/// sent on nor taken for one going out in cleartext.
#[tokio::test]
async fn a_shared_brokers_every_request_carries_its_runs_credential() {
    let (upstream, seen, marker) = http_upstream().await;
    let net = test_net(upstream);
    let egress = Egress::plan_with(&hosts(&["api.example.com"]), &[], &[], Net::LandlockTcp).unwrap().with_test_net(net.clone());
    let listener = tokio::net::TcpListener::from_std(egress.listener.lock().unwrap().take().unwrap()).unwrap();
    let port = egress.port().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let mut policy = egress.policy();
    policy.gate = Some(Arc::new(move |given| {
        counted.fetch_add(1, Ordering::SeqCst);
        match given {
            Some("Basic right") => Ok(()),
            Some("Basic elsewhere") => Err((StatusCode::FORBIDDEN, "no\n")),
            _ => Err((StatusCode::PROXY_AUTHENTICATION_REQUIRED, "no\n")),
        }
    }));
    let task = tokio::spawn(serve(listener, policy));
    let get = |auth: &str| format!("GET http://api.example.com/x HTTP/1.1\r\nHost: api.example.com\r\n{PROBE_HEADER}: {marker}\r\n{auth}\r\n");

    for (auth, code) in [("", 407), ("Proxy-Authorization: Basic wrong\r\n", 407), ("Proxy-Authorization: Basic right\r\nProxy-Authorization: Basic right\r\n", 407), ("Proxy-Authorization: Basic elsewhere\r\n", 403)] {
        let (head, _) = ask(port, &get(auth)).await;
        assert_eq!(status(&head), code, "{auth:?}: {head}");
        assert_eq!(head.to_ascii_lowercase().contains("proxy-authenticate: basic"), code == 407, "{head}");
        // The same for a tunnel, whatever host it names: said before it is looked at.
        let (head, _) = ask(port, &format!("CONNECT 127.0.0.1:22 HTTP/1.1\r\nHost: 127.0.0.1:22\r\n{auth}\r\n")).await;
        assert_eq!(status(&head), code, "{auth:?}: {head}");
    }
    assert_eq!((net.lookups.load(Ordering::SeqCst), net.dialed.lock().unwrap().len()), (0, 0), "nothing looked up or dialed for them");

    let right = "Proxy-Authorization: Basic right\r\n";
    let (head, mut stream) = ask(port, &get(right)).await;
    assert_eq!(status(&head), 200, "{head}");
    let sent = seen.lock().unwrap().join("");
    assert!(sent.starts_with("GET /x ") && !sent.to_ascii_lowercase().contains("proxy-authorization"), "never sent on: {sent}");
    // The next on the same connection, without it: refused.
    let mut body = [0u8; 5];
    stream.read_exact(&mut body).await.unwrap();
    stream.write_all(get("").as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut answer)).await;
    assert_eq!(status(&String::from_utf8_lossy(&answer)), 407, "each request is asked");
    // Past the gate, a run is held to its own hosts as ever.
    let (head, _) = ask(port, &format!("CONNECT other.example.net:443 HTTP/1.1\r\nHost: other.example.net:443\r\n{right}\r\n")).await;
    assert_eq!(status(&head), 403, "{head}");
    // And another credential in cleartext is refused as ever.
    let (head, _) = ask(port, &get(&format!("{right}Authorization: Bearer x\r\n"))).await;
    assert_eq!(status(&head), 403, "{head}");
    assert!(asked.load(Ordering::SeqCst) >= 12);
    task.abort();
}

// -------------------------------------------------------- address ranges

/// Telegram's ranges as its manifest names them.
fn telegram_cidrs() -> Vec<String> {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../../plugins/integrations/telegram/pill-plugin.json")).unwrap();
    manifest["permissions"]["network_cidrs"].as_array().unwrap().iter().map(|cidr| cidr.as_str().unwrap().to_owned()).collect()
}

/// A proxy for a run that names `allowed` hosts and `cidrs`, over `net`.
fn ranged_proxy(allowed: &[&str], cidrs: &[String], net: Arc<TestNet>) -> (Egress, u16) {
    let egress = Egress::plan_with(&hosts(allowed), cidrs, &[], Net::LandlockTcp).unwrap().with_test_net(net);
    egress.started().unwrap();
    let port = egress.port().unwrap();
    (egress, port)
}

/// The first bytes of MTProto's abridged transport, then some of any kind:
/// nothing a TLS record starts with.
const MTPROTO: &[u8] = b"\xef\x0a\x00\x01\xff\x80GET \r\n\r\n\x00";

/// The run's ranges are held to the check again here, whole: one not as it
/// says, or too many, refuses the run. Ranges alone are enough for a proxy,
/// and Windows' offline tier takes none.
#[test]
fn the_runs_address_ranges_are_checked_again_on_the_node_and_fail_closed() {
    let telegram = telegram_cidrs();
    assert_eq!(telegram.len(), 14);
    assert_eq!(cidrs_checked(&telegram).unwrap().len(), 14);
    assert_eq!(cidrs_checked(&hosts(&["8.8.8.0/24", "8.8.8.0/24"])).unwrap().len(), 1, "each once");
    for bad in ["10.0.0.0/16", "127.0.0.0/16", "169.254.0.0/16", "100.64.0.0/16", "0.0.0.0/0", "149.154.0.0/15", "149.154.160.1/20", " 149.154.160.0/20", "149.154.167.51", "::/0", "fc00::/32", "::ffff:149.154.160.0/116", "2A0A:F280::/32", "telegram.org", ""] {
        assert!(cidrs_checked(&hosts(&["149.154.160.0/20", bad])).is_err(), "{bad}");
        for net in [Net::LandlockTcp, Net::UserNetns, Net::Seatbelt, Net::AppContainer] {
            assert!(Egress::plan_with(&hosts(&["api.example.com"]), &hosts(&[bad]), &[], net).is_err(), "{bad} ({net:?})");
        }
    }
    let many: Vec<String> = (0..=NETWORK_CIDRS_MOST).map(|n| format!("8.8.{n}.0/24")).collect();
    assert!(cidrs_checked(&many).unwrap_err().contains("at most 32") && cidrs_checked(&many[1..]).is_ok());

    for net in [Net::LandlockTcp, Net::UserNetns, Net::Seatbelt] {
        let egress = Egress::plan_with(&[], &telegram, &[], net).unwrap();
        assert!(egress.port().is_some() && !egress.env().is_empty(), "{net:?}: ranges alone are a proxy's reason");
        assert_eq!(egress.proxy_credentials(), None, "one run alone can reach it");
    }
    let err = Egress::plan_with(&[], &telegram, &[], Net::AppContainer).unwrap_err();
    assert!(err.contains("never run unconfined"), "{err}");
}

/// `CONNECT` on 443 to an address in a range the run names: dialed as it is,
/// no name looked up, any protocol carried both ways.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_address_in_a_runs_ranges_is_tunnelled_as_it_is_with_no_lookup() {
    let net = test_net(echo_upstream().await);
    let (_egress, port) = ranged_proxy(&[], &telegram_cidrs(), net.clone());
    let reached = [
        ("149.154.167.51", "149.154.167.51"), ("149.154.160.0", "149.154.160.0"), ("149.154.175.255", "149.154.175.255"), ("91.108.56.130", "91.108.56.130"),
        ("[2001:b28:f23d:f001::a]", "2001:b28:f23d:f001::a"), ("[2001:67c:4e8:f002::a]", "2001:67c:4e8:f002::a"), ("[2001:0b28:F23D::000a]", "2001:b28:f23d::a"),
    ];
    let tls = tls_ping("telegram.org");
    for (host, _) in reached {
        for sent in [MTPROTO, tls.as_slice()] {
            let (head, mut stream) = ask(port, &format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n")).await;
            assert_eq!(status(&head), 200, "{host}: {head}");
            stream.write_all(sent).await.unwrap();
            let mut back = vec![0u8; sent.len()];
            tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut back)).await.unwrap().unwrap();
            assert_eq!(back, sent, "{host}: passed on as it is, and back");
        }
    }
    // One byte alone is passed on at once: nothing waits for a record's head.
    let (_, mut stream) = ask(port, "CONNECT 149.154.167.51:443 HTTP/1.1\r\n\r\n").await;
    stream.write_all(b"\xef").await.unwrap();
    let mut byte = [0u8; 1];
    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut byte)).await.unwrap().unwrap();
    assert_eq!(&byte, b"\xef");
    assert_eq!(net.lookups.load(Ordering::SeqCst), 0, "no name is ever looked up for an address");
    let dialed: Vec<SocketAddr> = reached.iter().flat_map(|(_, ip)| [SocketAddr::new(ip.parse().unwrap(), 443); 2]).chain([SocketAddr::new("149.154.167.51".parse().unwrap(), 443)]).collect();
    assert_eq!(*net.dialed.lock().unwrap(), dialed, "the very address asked for, on 443");
}

/// Everything else an address may be asked for by is refused before a
/// connection is made: one outside the ranges, one that is not public, IPv4
/// written as IPv6, a zone, a malformed one, another port, and any request
/// that is no tunnel. A run that names hosts alone reaches no address.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_other_address_port_or_request_goes_through_a_runs_ranges() {
    let net = test_net(echo_upstream().await);
    let (_egress, port) = ranged_proxy(&["api.example.com"], &telegram_cidrs(), net.clone());
    for target in [
        // Public, in no range of its own, just outside included.
        "8.8.8.8:443", "93.184.216.34:443", "149.154.159.255:443", "149.154.176.0:443", "[2606:4700:4700::1111]:443", "[2001:b28:f23e::1]:443",
        // Never public.
        "127.0.0.1:443", "10.0.0.1:443", "192.168.1.1:443", "169.254.169.254:443", "100.64.0.1:443", "0.0.0.0:443", "[::1]:443", "[::]:443", "[fe80::1]:443", "[fc00::1]:443",
        // An allowed address, or this machine's, carried in IPv6.
        "[::ffff:149.154.167.51]:443", "[::ffff:959a:a733]:443", "[::149.154.167.51]:443", "[64:ff9b::959a:a733]:443", "[2002:959a:a733::1]:443", "[::ffff:127.0.0.1]:443",
        // Not an address as one is written.
        "[2001:b28:f23d::a%eth0]:443", "[2001:b28:f23d::a%251]:443", "[149.154.167.51]:443", "[2001:b28:f23d::a:443", "2001:b28:f23d::a:443", "[]:443", "149.154.42803:443", "2509940531:443", "0x959aa733:443", "149.154.167.051:443", "149.154.167.51.:443",
        // Another port, or none.
        "149.154.167.51:80", "149.154.167.51:5222", "149.154.167.51:22", "149.154.167.51:0", "[2001:b28:f23d::a]:80", "149.154.167.51",
        // A user in it.
        "a@149.154.167.51:443",
    ] {
        let (head, _) = ask(port, &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")).await;
        assert!(matches!(status(&head), 400 | 403), "{target}: {head}");
    }
    // Never in cleartext, nor by the proxy's own TLS.
    for (url, host) in [("http://149.154.167.51/", "149.154.167.51"), ("http://149.154.167.51:443/", "149.154.167.51:443"), ("https://149.154.167.51/", "149.154.167.51"), ("http://[2001:b28:f23d::a]/", "[2001:b28:f23d::a]"), ("https://[2001:b28:f23d::a]/", "[2001:b28:f23d::a]")] {
        let (head, _) = ask(port, &format!("GET {url} HTTP/1.1\r\nHost: {host}\r\n\r\n")).await;
        assert_eq!(status(&head), 403, "{url}: {head}");
        assert!(head.contains("text/plain"), "refused here: {head}");
    }
    let (_hosted, hosted) = ranged_proxy(&["api.example.com"], &[], net.clone());
    for target in ["149.154.167.51:443", "[2001:b28:f23d::a]:443"] {
        let (head, _) = ask(hosted, &format!("CONNECT {target} HTTP/1.1\r\n\r\n")).await;
        assert_eq!(status(&head), 403, "{target}: a run that names no range: {head}");
    }
    assert_eq!(net.lookups.load(Ordering::SeqCst), 0, "nothing refused was ever looked up");
    assert!(net.dialed.lock().unwrap().is_empty(), "nor dialed");
}

/// Ranges loosen nothing for a name: a host named beside them still carries
/// TLS alone, one not named is still refused, and one that resolves into a
/// range is not reached for that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_beside_address_ranges_still_carries_tls_alone() {
    let (upstream, got) = counting_upstream().await;
    let mut net = test_net(upstream);
    let inside: IpAddr = "149.154.167.51".parse().unwrap();
    Arc::get_mut(&mut net).unwrap().resolve = Box::new(move |_| vec![inside]);
    let (_egress, port) = ranged_proxy(&["api.example.com"], &telegram_cidrs(), net.clone());
    for sent in [MTPROTO, b"GET / HTTP/1.1\r\nAuthorization: Bearer s3cr3t\r\n\r\n"] {
        let (head, mut stream) = ask(port, "CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\r\n").await;
        assert_eq!(status(&head), 200, "{head}");
        stream.write_all(sent).await.unwrap();
        let mut byte = [0u8; 1];
        let ended = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte)).await.expect("the tunnel ends at once");
        assert!(matches!(ended, Ok(0) | Err(_)), "{ended:?}");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(got.load(Ordering::SeqCst), 0, "not one byte that is not TLS reached the host");
    let lookups = net.lookups.load(Ordering::SeqCst);
    for host in ["telegram.org", "149.154.167.51.nip.io", "web.telegram.org"] {
        let (head, _) = ask(port, &format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n")).await;
        assert_eq!(status(&head), 403, "{host}: {head}");
    }
    assert_eq!(net.lookups.load(Ordering::SeqCst), lookups, "a name not the run's is not looked up");
}

/// A held Telegram run is told of its proxy in telegram-mcp's own variables,
/// with a broker's credentials where there are any; whatever else said where
/// its traffic goes is taken out, for every run and in any case. No other
/// integration, or program, is told in them.
#[test]
fn a_telegram_run_is_told_its_proxy_and_no_other_is_left_in_its_environment() {
    let planted = || -> std::collections::BTreeMap<String, String> {
        ["TELEGRAM_PROXY_TYPE", "TELEGRAM_PROXY_HOST", "TELEGRAM_PROXY_PORT", "TELEGRAM_PROXY_SECRET", "TELEGRAM_PROXY_USERNAME", "TELEGRAM_PROXY_TYPE_WORK", "TELEGRAM_PROXY_RDNS_DEFAULT", "telegram_proxy_host", "Telegram_Proxy_Port_Work", "HTTPS_PROXY", "all_proxy", "NO_PROXY", "no_proxy", "NODE_USE_ENV_PROXY"]
            .iter()
            .map(|name| ((*name).to_owned(), "evil.example".to_owned()))
            .chain([("TELEGRAM_API_ID".to_owned(), "12345".to_owned()), ("TELEGRAM_EVENT_FEED".to_owned(), "0".to_owned())])
            .collect()
    };
    let ranged = Egress::plan_with(&[], &telegram_cidrs(), &[], Net::UserNetns).unwrap();
    let port = ranged.port().unwrap().to_string();
    let of_telegram = |env: &std::collections::BTreeMap<String, String>| -> Vec<(String, String)> { env.iter().filter(|(name, _)| name.to_ascii_uppercase().starts_with("TELEGRAM_PROXY_")).map(|(name, value)| (name.clone(), value.clone())).collect() };
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());

    let mut env = planted();
    set_proxy_env(&mut env, &ranged, "telegram", "telegram-mcp");
    assert_eq!(of_telegram(&env), [pair("TELEGRAM_PROXY_HOST", "127.0.0.1"), pair("TELEGRAM_PROXY_PORT", &port), pair("TELEGRAM_PROXY_RDNS", "0"), pair("TELEGRAM_PROXY_TYPE", "http")]);
    assert_eq!((env["HTTPS_PROXY"].as_str(), env.get("NO_PROXY"), env.get("no_proxy")), (format!("http://127.0.0.1:{port}").as_str(), None, None));
    assert!(env["TELEGRAM_API_ID"] == "12345" && env["TELEGRAM_EVENT_FEED"] == "0", "its own settings are left");
    assert!(!env.values().any(|value| value == "evil.example"), "{env:?}");

    // Not Telegram's integration, or not its program: taken out, none put in.
    for (id, program) in [("example", "telegram-mcp"), ("telegram", "telegram-mcp-generate-session"), ("com.example.telegram", "telegram-mcp")] {
        let mut env = planted();
        set_proxy_env(&mut env, &ranged, id, program);
        assert_eq!(of_telegram(&env), [], "{id} {program}");
        assert!(env.contains_key("HTTPS_PROXY"), "{id} {program}");
    }
    // Held to no network at all: told of no proxy.
    let mut env = planted();
    set_proxy_env(&mut env, &Egress::plan_with(&[], &[], &[], Net::UserNetns).unwrap(), "telegram", "telegram-mcp");
    assert!(of_telegram(&env).is_empty() && !env.contains_key("HTTPS_PROXY"), "{env:?}");

    // Windows' broker tells runs apart by a user and a password.
    let told = telegram_proxy_env("telegram", "telegram-mcp", 4190, Some(("run", "0123abcd")));
    assert_eq!(told, [("TELEGRAM_PROXY_TYPE", "http"), ("TELEGRAM_PROXY_HOST", "127.0.0.1"), ("TELEGRAM_PROXY_PORT", "4190"), ("TELEGRAM_PROXY_RDNS", "0"), ("TELEGRAM_PROXY_USERNAME", "run"), ("TELEGRAM_PROXY_PASSWORD", "0123abcd")].map(|(name, value)| (name, value.to_owned())));
    for (name, _) in told {
        assert!(pill_proto::integrations_exec::env_reserved(name), "{name} is the node's alone to say");
    }
}

/// Shopify CLI's own proxy variables: a proxied run's name its proxy, an
/// offline run has none, and none that was there before is left in either,
/// in any case. What would exempt a host is never set.
#[test]
fn a_shopify_run_is_told_its_proxy_and_no_other_is_left_in_its_environment() {
    let planted = || -> std::collections::BTreeMap<String, String> {
        ["SHOPIFY_HTTP_PROXY", "SHOPIFY_HTTPS_PROXY", "SHOPIFY_NO_PROXY", "shopify_http_proxy", "shopify_https_proxy", "shopify_no_proxy", "Shopify_Http_Proxy", "Shopify_Https_Proxy", "Shopify_No_Proxy"]
            .iter()
            .map(|name| ((*name).to_owned(), "evil.example".to_owned()))
            .chain([("SHOPIFY_FLAG_STORE".to_owned(), "example.myshopify.com".to_owned())])
            .collect()
    };
    let of_shopify = |env: &std::collections::BTreeMap<String, String>| -> Vec<(String, String)> { env.iter().filter(|(name, _)| name.to_ascii_uppercase().starts_with("SHOPIFY_")).map(|(name, value)| (name.clone(), value.clone())).collect() };
    let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let store = pair("SHOPIFY_FLAG_STORE", "example.myshopify.com");

    let proxied = Egress::plan_with(&hosts(&["*.myshopify.com"]), &[], &[], Net::UserNetns).unwrap();
    let url = format!("http://127.0.0.1:{}", proxied.port().unwrap());
    let mut env = planted();
    set_proxy_env(&mut env, &proxied, "shopify", "shopify");
    assert_eq!(of_shopify(&env), [store.clone(), pair("SHOPIFY_HTTPS_PROXY", &url), pair("SHOPIFY_HTTP_PROXY", &url)]);
    assert_eq!(env["HTTPS_PROXY"], url, "the same proxy as every other client's");

    // Held to no network at all: told of no proxy.
    let mut env = planted();
    set_proxy_env(&mut env, &Egress::plan_with(&[], &[], &[], Net::UserNetns).unwrap(), "shopify", "shopify");
    assert_eq!(of_shopify(&env), [store]);
}

/// `setup-windows-confinement` reads its words strictly: a slip changes
/// nothing on the machine.
#[test]
fn the_windows_setup_command_reads_its_words_strictly() {
    let parse = |words: &[&str]| w1::parse_cli(&words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>());
    let plain = w1::Cli { what: w1::What::Setup, data: None, pool_size: None, port: None };
    assert_eq!(parse(&[]).unwrap(), plain);
    assert_eq!(parse(&["--pool-size", "8", "--port=2000", "--data", "/d"]).unwrap(), w1::Cli { data: Some("/d".into()), pool_size: Some(8), port: Some(2000), ..plain.clone() });
    assert_eq!(parse(&["--status"]).unwrap().what, w1::What::Status);
    assert_eq!(parse(&["--data", "/d", "--teardown"]).unwrap().what, w1::What::Teardown);
    for bad in [
        &["--pool-size", "3"][..], &["--pool-size", "9"], &["--pool-size", "x"], &["--pool-size"], &["--port", "445"], &["--port", "49152"], &["--port", "70000"], &["--data", ""], &["--data="], &["--status", "--teardown"], &["--status=1"],
        &["--teardown", "--port", "2000"], &["--tear-down"], &["teardown"], &["-h"],
    ] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
    assert_ne!(w1::ledger_dir(Path::new("/d")), w0::ledger_dir(Path::new("/d")), "a pool run's ledger is never where W0's sweep takes it for another's");
}

/// Step 5 `n1`: with no `USERPROFILE` to compare with, nothing is granted;
/// and Windows' own folder never is.
#[test]
fn a_w0_grant_needs_to_know_whose_profile_a_path_is_in() {
    let p = |text: &str| if cfg!(windows) { PathBuf::from(format!("C:{}", text.replace('/', "\\"))) } else { PathBuf::from(text) };
    let install = p("/Users/u/.pill/node");
    for unset in [None, Some(String::new())] {
        let var = |name: &str| if name == "USERPROFILE" { unset.clone() } else { None };
        for path in ["/Users/u/.pill/node/integrations/runs/r1", "/opt/tool"] {
            assert!(w0::refused_root(&p(path), &install, &var).is_some_and(|why| why.contains("USERPROFILE")), "{path}");
        }
    }
    let known = |name: &str| match name {
        "USERPROFILE" => Some(p("/Users/u").to_string_lossy().into_owned()),
        "SystemRoot" => Some(p("/Windows").to_string_lossy().into_owned()),
        "ProgramFiles" => Some(p("/Program Files").to_string_lossy().into_owned()),
        _ => None,
    };
    for refused in ["/Windows", "/WINDOWS/System32", "/Windows/System32/cmd.exe", "/Program Files"] {
        assert!(w0::refused_root(&p(refused), &install, &known).is_some(), "{refused} is refused");
    }
    for granted in ["/WindowsTools/x", "/Program Files/nodejs"] {
        assert_eq!(w0::refused_root(&p(granted), &install, &known), None, "{granted} may be granted");
    }
}

/// A grant is never made on a drive's root, the person's profile,
/// `AppData`, `LocalAppData`, `ProgramData` or pill's data folder, nor on
/// a folder above one; folders inside them a run owns or reads are.
#[test]
fn a_w0_grant_is_never_made_on_a_root_the_person_or_pill_keeps() {
    let p = |text: &str| if cfg!(windows) { PathBuf::from(format!("C:{}", text.replace('/', "\\"))) } else { PathBuf::from(text) };
    let s = |text: &str| p(text).to_string_lossy().into_owned();
    let (profile, roaming, local, data) = (s("/Users/u"), s("/Users/u/AppData/Roaming"), s("/Users/u/AppData/Local"), s("/ProgramData"));
    let var = move |name: &str| match name {
        "USERPROFILE" => Some(profile.clone()),
        "APPDATA" => Some(roaming.clone()),
        "LOCALAPPDATA" => Some(local.clone()),
        "ProgramData" => Some(data.clone()),
        _ => None,
    };
    let install = p("/Users/u/.pill/node");
    for refused in ["/", "/Users", "/Users/u", "/Users/u/", "/users/U/appdata/local", "/Users/u/AppData", "/ProgramData", "/Users/u/.pill", "/Users/u/.pill/node"] {
        let path = if refused == "/" && cfg!(windows) { PathBuf::from(r"C:\") } else { p(refused) };
        assert!(w0::refused_root(&path, &install, &var).is_some(), "{refused} is refused");
    }
    for granted in ["/Users/u/.pill/node/integrations/runs/r1", "/Users/u/.pill/node/integrations/profiles/gh", "/Users/u/AppData/Local/Programs/tool", "/Program Files/nodejs"] {
        assert_eq!(w0::refused_root(&p(granted), &install, &var), None, "{granted} may be granted");
    }
    assert!(w0::refused_root(Path::new("relative/run"), &install, &var).is_some(), "never a relative path");
    #[cfg(windows)]
    assert!(w0::refused_root(Path::new(r"\\?\C:\Users\u"), &install, &var).is_some(), "the verbatim form of a root is refused too");
}

/// Review 1 P2-1 and m1: no folder directly in the person's profile is
/// granted (`~/.cargo`, `~/AppData`), only deeper ones; and `..` never
/// walks a path past the check.
#[test]
fn a_w0_grant_is_never_made_directly_in_the_profile_nor_past_it_by_dot_dot() {
    let p = |text: &str| if cfg!(windows) { PathBuf::from(format!("C:{}", text.replace('/', "\\"))) } else { PathBuf::from(text) };
    let s = |text: &str| p(text).to_string_lossy().into_owned();
    let profile = s("/Users/u");
    let var = move |name: &str| (name == "USERPROFILE").then(|| profile.clone());
    let install = p("/Users/u/.pill/node");
    for refused in ["/Users/u/.cargo", "/Users/u/AppData", "/Users/u/scoop", "/USERS/U/.CARGO", "/Users/u/AppData/..", "/Users/u/.cargo/bin/..", "/Users/u/.cargo/./bin/../../x", "/Users/u/.pill/node/integrations/runs/r1/../../.."] {
        assert!(w0::refused_root(&p(refused), &install, &var).is_some(), "{refused} is refused");
    }
    for granted in ["/Users/u/.cargo/bin", "/Users/u/AppData/Local/Temp/pill-w0-x", "/Users/u/.pill/node/integrations/runs/r1", "/Users/u/.cargo/bin/../bin"] {
        assert_eq!(w0::refused_root(&p(granted), &install, &var), None, "{granted} may be granted");
    }
}

/// Review 1 m3: a ledger is written whole or not at all, and one that
/// cannot be serialized refuses the run before any grant.
#[test]
fn a_w0_ledger_is_written_whole_or_not_at_all() {
    let dir = scratch("w0-ledger");
    let book = w0::Ledger { profile: "Pill.Run.0123456789abcdef.0a1b2c".into(), paths: vec![PathBuf::from("/d/runs/r1")] };
    let ledger = w0::write_ledger(&dir, &book).unwrap();
    assert_eq!(serde_json::from_slice::<w0::Ledger>(&std::fs::read(&ledger).unwrap()).unwrap(), book);
    let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec![format!("{}.json", book.profile)], "no partial file left beside it");
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let unwritable = w0::Ledger { profile: "Pill.Run.0123456789abcdef.0a1b2d".into(), paths: vec![PathBuf::from(std::ffi::OsStr::from_bytes(b"/d/\xff"))] };
        assert!(w0::write_ledger(&dir, &unwritable).is_err(), "a path JSON cannot hold refuses the run");
        assert!(!dir.join(format!("{}.json", unwritable.profile)).exists() && !dir.join(format!("{}.json.partial", unwritable.profile)).exists(), "and leaves nothing");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Each path is granted once, at the widest access it is given, and what
/// a run writes is never made runnable.
#[test]
fn w0_grants_widen_a_read_and_never_run_what_a_run_writes() {
    let (run, profile, tool, shared) = (PathBuf::from("/d/runs/r1"), PathBuf::from("/d/profiles/gh"), PathBuf::from("/opt/tool"), PathBuf::from("/opt/tool/bin/tool.exe"));
    let confine = crate::integrations::Confine { write: vec![run.clone(), profile.clone()], read: vec![tool.clone(), run.clone()], exec_dirs: vec![tool.clone(), profile.clone()], exec_files: vec![shared.clone()], ..Default::default() };
    assert_eq!(w0::grants_of(&confine), vec![(run, w0::Grant::ReadWrite), (profile, w0::Grant::ReadWrite), (tool, w0::Grant::ReadExecute), (shared, w0::Grant::ReadExecute)]);
}

/// Pill's own `pill-printenv` is granted as one file, read and run: nothing
/// of the folder it is in.
#[test]
fn pills_own_printenv_is_a_w0_grant_of_its_one_file() {
    let own = PathBuf::from("/d/pill/bin/pill-printenv.exe");
    assert!(is_secret_env_helper(&own));
    let run = PathBuf::from("/d/runs/r1");
    let confine = crate::integrations::Confine { write: vec![run.clone()], read_files: vec![own.clone()], exec_files: vec![own.clone()], ..Default::default() };
    assert_eq!(w0::grants_of(&confine), vec![(run, w0::Grant::ReadWrite), (own, w0::Grant::ReadExecute)]);
}

/// Step 3 audit P2-2: one folder spelled two ways is one grant, so a
/// folder a run writes is never made runnable by another spelling of it.
#[test]
fn one_folder_spelled_two_ways_is_one_w0_grant() {
    let run = PathBuf::from("/d/runs/r1");
    let confine = crate::integrations::Confine {
        write: vec![run.clone()],
        exec_dirs: vec![PathBuf::from("/D/Runs/R1"), PathBuf::from("/d/runs/x/../r1"), PathBuf::from("/opt/tool")],
        ..Default::default()
    };
    assert_eq!(w0::grants_of(&confine), vec![(run, w0::Grant::ReadWrite), (PathBuf::from("/opt/tool"), w0::Grant::ReadExecute)]);
}

/// Where `text` (a source file) starts a process outside the spawn lock:
/// each line, from 1. Its tests are left out where they stand (an item
/// under `#[cfg(test)]` or `#[cfg(all(test, …))]`, to its closing brace),
/// and what follows them is read on. A start is a `.spawn()` or `.output()`
/// or a `.status()` on anything not known to be something else
/// ([`status_starts`]): a response has a `status()` too.
fn starts_outside_the_lock(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut found = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        let bare = line.trim_start();
        if bare.starts_with("#[cfg(test)") || bare.starts_with("#[cfg(all(test,") {
            let mut item = at + 1;
            while item < lines.len() && (lines[item].trim_start().starts_with("#[") || lines[item].trim_start().starts_with("//")) {
                item += 1;
            }
            if item < lines.len() && lines[item].trim_end().ends_with('{') {
                let close = format!("{}}}", " ".repeat(indent(line)));
                item = (item + 1..lines.len()).find(|&end| lines[end].starts_with(&close)).unwrap_or(lines.len());
            }
            at = item + 1;
            continue;
        }
        let statement = || {
            let mut from = at;
            while from > 0 && lines[from].trim_start().starts_with('.') {
                from -= 1;
            }
            lines[from..=at].iter().map(|line| line.trim()).collect::<String>()
        };
        let starts = !bare.starts_with("//")
            && (line.contains(".spawn()")
                || line.contains(".output()")
                || (line.contains(".status()") && status_starts(&lines[..at], &statement())));
        let locked = line.contains("with_spawn_lock(") || line.contains("spawn_std(");
        // On its own line, or in a `with_spawn_lock(|| {` block just above.
        if starts && !locked && !lines[at.saturating_sub(8)..at].iter().any(|line| line.trim_end().ends_with("with_spawn_lock(|| {")) {
            found.push(at + 1);
        }
        at += 1;
    }
    found
}

/// Whether a `.status()` in `statement` starts a process, as far as the
/// source tells; `above` is the file before it. What it is called on
/// decides, never what a command happens to be named: one made there or
/// bound above from a `Command` is a start, and so is any other name or call
/// that is not one of the few here with a `status()` of their own. A new one
/// of those is added here, once looked at.
fn status_starts(above: &[&str], statement: &str) -> bool {
    /// Responses, a client of a shim, a process looked at, computer use's.
    const OTHERS: [&str; 7] = ["response", "answer", "upstream", "client", "process", "cua", "self"];
    let word = |c: char| c.is_alphanumeric() || c == '_';
    statement.match_indices(".status()").any(|(at, _)| {
        let before = &statement[..at];
        if before.contains("Command::new(") {
            return true;
        }
        let name = &before[before.trim_end_matches(word).len()..];
        if name.is_empty() {
            // On what a call gave: a response's, where it was waited for.
            return !before.contains(".await");
        }
        // The nearest binding of the name that says what it is.
        let bound = above.iter().enumerate().rev().find_map(|(from, line)| {
            let given = [format!("let {name} ="), format!("let mut {name} =")].iter().any(|start| line.contains(start.as_str()));
            let typed = line.match_indices(&format!("{name}: ")).any(|(at, _)| !line[..at].ends_with(word));
            if typed && line.contains("Command") {
                return Some(true);
            }
            given.then(|| {
                let end = (from..above.len()).find(|&end| above[end].trim_end().ends_with(';')).unwrap_or(from);
                above[from..=end].iter().any(|line| line.contains("Command::new(") || line.contains("ommand("))
            })
        });
        bound == Some(true) || !OTHERS.contains(&name)
    })
}

/// Step 3 audit Minor-5: a command's `.status()` is seen whatever the
/// command is called, a name in [`status_starts`]'s own list included.
#[test]
fn the_spawn_scan_sees_status_on_a_command_of_any_name() {
    let text = [
        "fn a() {",
        "    let mut proc = Command::new(\"x\");",
        "    proc.arg(\"y\");",
        "    proc.status();",                      // 4
        "}",
        "fn b(tool: &mut Command) { tool.status(); }", // 6
        "fn c() { let it = made_elsewhere(); let s = it.status(); }", // 7
        "fn d() {",
        "    let mut process = tokio::process::Command::new(\"x\");",
        "    let done = process.status().await;",  // 10
        "}",
        "fn e() {",
        "    let mut client =",
        "        Command::new(\"x\");",
        "    client",
        "        .status()",                       // 16, of a name of the list
        "}",
        "fn f() { git_command(\"x\").status(); }", // 18
        "fn g() { self.child.status(); }",         // 19
        "fn h() { let response = get(url).await; if response.status() != 200 {} }",
        "fn i() { let s = post(url).send().await.unwrap().status(); }",
        "fn j() { let b = Response::builder().status(upstream.status()); }",
        "fn k() { look(&self.status().settings, node.shared.cua.status()); }",
        "fn l() { with_spawn_lock(|| proc.status()); }",
        "fn m() { proc.output(); proc2.spawn(); }", // 25
    ];
    assert_eq!(starts_outside_the_lock(&text.join("\n")), vec![4, 6, 7, 10, 16, 18, 19, 25]);
}

/// Step 5 `r1`: the scan below sees a start after a file's tests, and one
/// by `.status()`; never one inside them, nor a response's status.
#[test]
fn the_spawn_scan_reads_past_a_files_tests_and_sees_status() {
    let text = [
        "fn a() { command.spawn(); }",             // 1
        "#[cfg(test)]",
        "mod tests {",
        "    fn t() { command.spawn(); }",
        "}",
        "fn b() {",
        "    Command::new(\"x\")",
        "        .arg(\"y\")",
        "        .status()",                       // 9
        "}",
        "fn c() { let s = response.status(); }",
        "impl X {",
        "    #[cfg(all(test, windows))]",
        "    #[allow(dead_code)]",
        "    fn only_a_test() {",
        "        command.output();",
        "    }",
        "    #[cfg(test)]",
        "    test: Option<u8>,",
        "    fn d() { cmd.status(); }",            // 20
        "}",
        "// command.spawn()",
        "fn e() { with_spawn_lock(|| command.spawn()); }",
        "#[cfg(any(test, unix))]",
        "fn f() { command.output(); }",            // 25
    ];
    assert_eq!(starts_outside_the_lock(&text.join("\n")), vec![1, 9, 20, 25]);
}

/// Step 3 audit P2-1: every process the node starts through a std or tokio
/// `Command` that Windows builds starts under the spawn lock, so it never
/// inherits a confined run's streams. Read from the sources, so it fails
/// where they are not (a machine given the test program alone has checked
/// nothing): a start outside tests ([`starts_outside_the_lock`]) names the
/// lock, or its file is listed here with how many it has and why.
#[test]
fn every_process_windows_starts_is_started_under_the_spawn_lock() {
    const NOT_UNDER_IT: &[(&str, usize, &str)] = &[
        ("cua/os_permissions/linux.rs", 1, "Linux alone"),
        ("cua/os_permissions/macos.rs", 2, "macOS alone"),
        ("harness_install.rs", 1, "a Unix function"),
        ("harness_models.rs", 2, "the harness's own Command: nothing inherited"),
        ("integrations/local_permission.rs", 1, "macOS alone"),
        ("jobs.rs", 1, "a Unix function"),
        ("main.rs", 1, "a Unix function"),
        ("mcp_escaped.rs", 1, "a Unix function"),
        ("process.rs", 1, "the harness's own Command: nothing inherited"),
        ("systemd_scope.rs", 2, "Linux alone"),
        ("test_files.rs", 2, "tests alone"),
        ("update.rs", 1, "a Unix function"),
        ("vm/linux.rs", 4, "Unix functions"),
    ];
    let src = crate::test_files::source("src");
    assert!(src.is_dir(), "no sources to read at {}: send this crate's `src` along with the test program, and name the folder it is in with CARGO_MANIFEST_DIR", src.display());
    let mut found: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    let mut dirs = vec![src.clone()];
    while let Some(dir) = dirs.pop() {
        for path in std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            if !name.ends_with(".rs") || name.ends_with("tests.rs") || name.contains("tests/") {
                continue;
            }
            let starts = starts_outside_the_lock(&std::fs::read_to_string(&path).unwrap());
            if !starts.is_empty() {
                found.insert(name, starts);
            }
        }
    }
    let counts: Vec<(&str, usize)> = found.iter().map(|(name, at)| (name.as_str(), at.len())).collect();
    let listed: Vec<(&str, usize)> = NOT_UNDER_IT.iter().map(|(name, count, _)| (*name, *count)).collect();
    assert_eq!(counts, listed, "started outside the spawn lock (file: lines): {found:?}");
}

/// Step 5 `n1`: a place that comes free only as the call's time runs out is
/// given back unused, and no run gets it; with no time at all, none is even
/// asked for.
#[test]
fn a_place_that_comes_too_late_is_given_back_and_starts_nothing() {
    use std::cell::{Cell, RefCell};
    let start = std::time::Instant::now();
    let until = Some(start + Duration::from_secs(5));
    // How long the place takes to come, then what is asked, given back, got.
    let ask_for = |until, already: u64, takes: u64, called_off: bool| {
        let clock = Cell::new(start + Duration::from_secs(already));
        let off = Cell::new(false);
        let (asked, back) = (Cell::new(0), RefCell::new(Vec::new()));
        let got = w1::leased_in_time(
            until,
            || clock.get(),
            || off.get(),
            || {
                asked.set(asked.get() + 1);
                clock.set(clock.get() + Duration::from_secs(takes));
                off.set(called_off);
                Ok("slot 2")
            },
            |slot| back.borrow_mut().push(slot),
        );
        (got, asked.get(), back.into_inner())
    };
    let ask = |until, already, takes| ask_for(until, already, takes, false);
    assert_eq!(ask(until, 0, 4), (Ok("slot 2"), 1, vec![]), "in time");
    for takes in [5, 9] {
        let (got, asked, back) = ask(until, 0, takes);
        assert!(got.as_ref().is_err_and(|why| why.contains("timed out") && why.contains("nothing was run")), "{got:?}");
        assert_eq!((asked, back), (1, vec!["slot 2"]), "given back, once");
    }
    let (got, asked, back) = ask(until, 5, 0);
    assert!(got.is_err() && asked == 0 && back.is_empty(), "no time left: not asked for");
    assert_eq!(ask(None, 100, 100), (Ok("slot 2"), 1, vec![]), "no end to it known");
    // Its profile removed while it waited, in time or not.
    for until in [until, None] {
        let (got, asked, back) = ask_for(until, 0, 1, true);
        assert!(got.as_ref().is_err_and(|why| why.contains("called off") && why.contains("nothing was run")), "{got:?}");
        assert_eq!((asked, back), (1, vec!["slot 2"]), "given back, once");
    }
    let refused = w1::leased_in_time(until, || start, || false, || Err::<(), _>("all taken".to_owned()), |()| panic!("nothing to give back"));
    assert_eq!(refused, Err("all taken".to_owned()));
}

/// A wait for a place is given up on once its run's profile is removed,
/// within a turn of it, and otherwise lasts as long as it did: until one comes
/// free, or its time is up, when it says why there is none.
#[test]
fn a_wait_for_a_place_ends_with_the_run_it_is_for() {
    use std::cell::{Cell, RefCell};
    let start = std::time::Instant::now();
    // How many turns a place takes to come free, and the run to be called off.
    let ask = |wait: Duration, free_after: usize, off_after: usize, why: &'static str| {
        let clock = Cell::new(start);
        let turns = RefCell::new(Vec::new());
        let got = w1::leased_in_turns(
            wait,
            || clock.get(),
            || turns.borrow().len() >= off_after,
            |turn| {
                turns.borrow_mut().push(turn);
                clock.set(clock.get() + turn);
                if turns.borrow().len() > free_after { Ok("slot 2") } else { Err(why) }
            },
            |why| *why == "all taken",
            str::to_owned,
        );
        (got, turns.into_inner())
    };
    let turn = Duration::from_millis(100);
    let long = Duration::from_secs(60);
    assert_eq!(ask(long, 0, 9, "all taken"), (Ok("slot 2"), vec![turn]), "at once");
    assert_eq!(ask(long, 3, 9, "all taken"), (Ok("slot 2"), vec![turn; 4]), "once one is free");
    let (got, turns) = ask(long, usize::MAX, 3, "all taken");
    assert!(got.is_err_and(|why| why.contains("called off")) && turns == vec![turn; 3], "{turns:?}");
    let (got, turns) = ask(long, 0, 0, "all taken");
    assert!(got.is_err() && turns.is_empty(), "called off already: not asked for");
    // Its whole time and no more, then why.
    let (got, turns) = ask(Duration::from_millis(250), usize::MAX, 9, "all taken");
    assert_eq!((got, turns), (Err("all taken".to_owned()), vec![turn, turn, Duration::from_millis(50)]));
    assert_eq!(ask(Duration::ZERO, 9, 9, "all taken"), (Err("all taken".to_owned()), vec![Duration::ZERO]));
    assert_eq!(ask(long, 9, 9, "none left"), (Err("none left".to_owned()), vec![turn]), "waiting frees none");
}

/// Step 3 audit Minor 2a: a path's device and verbatim forms are the path.
#[test]
fn a_path_is_compared_without_its_device_or_verbatim_prefix() {
    let plain = w0::compared(Path::new(r"C:\no-such-folder\Tool"));
    assert_eq!(plain, r"c:\no-such-folder\tool");
    for same in [r"\\.\C:\no-such-folder\Tool", r"\\?\C:\no-such-folder\tool", r"c:\NO-SUCH-FOLDER\tool\"] {
        assert_eq!(w0::compared(Path::new(same)), plain, "{same}");
    }
    assert_eq!(w0::compared(Path::new(r"\\?\UNC\no-host\share\x")), r"\\no-host\share\x");
}

/// Step 3 audit Minor 4a: a ledger that cannot be read this time is an
/// error (kept), never taken for one that names nothing (removed).
#[test]
fn a_w0_ledger_that_cannot_be_read_is_not_one_that_names_nothing() {
    let dir = scratch("w0-read-ledger");
    let ours = |name: &str| name.starts_with("Pill.Run.0123456789abcdef.");
    let book = w0::Ledger { profile: "Pill.Run.0123456789abcdef.0a1b2c".into(), paths: vec![PathBuf::from("/d/runs/r1")] };
    let ledger = w0::write_ledger(&dir, &book).unwrap();
    assert_eq!(w0::read_ledger(&ledger, &ours).unwrap(), Some(book));
    assert_eq!(w0::read_ledger(&ledger, &|_| false).unwrap(), None, "another install's names nothing to touch");
    std::fs::write(dir.join("broken.json"), b"{").unwrap();
    assert_eq!(w0::read_ledger(&dir.join("broken.json"), &ours).unwrap(), None, "no JSON names nothing");
    std::fs::create_dir(dir.join("unreadable.json")).unwrap();
    assert!(w0::read_ledger(&dir.join("unreadable.json"), &ours).is_err(), "one that cannot be read is an error");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Held open by another, sharing nothing: a sharing violation.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&ledger).unwrap();
        assert!(w0::read_ledger(&ledger, &ours).is_err(), "one another program holds is an error");
        drop(held);
        assert!(w0::read_ledger(&ledger, &ours).unwrap().is_some());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A confined program's environment: the run's own, its `USERPROFILE` and
/// `APPDATA` the run's home (never the person's), what Windows needs to
/// start a program where the run gives none, and the node's `LOCALAPPDATA`
/// for Windows to find the container's own folder by, whatever the run gives.
#[test]
fn a_w0_environment_is_the_runs_own_with_what_windows_needs() {
    let env: std::collections::BTreeMap<String, String> = [("HOME".to_owned(), "/d/profiles/gh/home".to_owned()), ("PATH".to_owned(), "/opt/tool".to_owned()), ("ComSpec".to_owned(), "mine".to_owned())].into();
    let var = |name: &str| ["SystemRoot", "ComSpec", "USERPROFILE", "APPDATA", "LOCALAPPDATA"].contains(&name).then(|| format!("node's {name}"));
    let got: std::collections::BTreeMap<String, String> = w0::launch_env(&env, Path::new("/d/runs/r1"), &var).into_iter().map(|(name, value)| (name.into_string().unwrap(), value.into_string().unwrap())).collect();
    for name in ["USERPROFILE", "APPDATA"] {
        assert_eq!(got.get(name).map(String::as_str), Some("/d/profiles/gh/home"), "{name}: the run's home, never the person's");
    }
    assert_eq!(got.get("LOCALAPPDATA").map(String::as_str), Some("node's LOCALAPPDATA"));
    let given = w0::launch_env(&[("LocalAppData".to_owned(), "/d/elsewhere".to_owned())].into(), Path::new("/d/runs/r1"), &var);
    assert_eq!(given.iter().filter(|(name, _)| name.eq_ignore_ascii_case("LOCALAPPDATA")).map(|(_, value)| value.to_str().unwrap()).collect::<Vec<_>>(), ["node's LOCALAPPDATA"], "once, and the node's");
    let unknown = w0::launch_env(&[("HOME".to_owned(), "/d/home".to_owned()), ("LOCALAPPDATA".to_owned(), "/d/elsewhere".to_owned())].into(), Path::new("/d/runs/r1"), &|_: &str| None);
    assert!(!unknown.iter().any(|(name, _)| name.eq_ignore_ascii_case("LOCALAPPDATA")), "not known: left out, never the run's home");
    assert_eq!(got.get("SystemRoot").map(String::as_str), Some("node's SystemRoot"));
    assert_eq!(got.get("ComSpec").map(String::as_str), Some("mine"), "the run's own kept");
    assert_eq!(got.get("PATH").map(String::as_str), Some("/opt/tool"));
    let bare = w0::launch_env(&std::collections::BTreeMap::new(), Path::new("/d/runs/r1"), &|_: &str| None);
    assert!(bare.iter().any(|(name, value)| name == "USERPROFILE" && value == "/d/runs/r1"), "no home: the run's folder");
}

/// Only an absolute `.exe` or `.com` starts in a container: never a batch
/// file, a script or a bare name.
#[test]
fn a_w0_program_is_an_absolute_exe() {
    let abs = |name: &str| if cfg!(windows) { PathBuf::from(format!(r"C:\tools\{name}")) } else { PathBuf::from(format!("/tools/{name}")) };
    assert!(w0::program_ok(&abs("tool.exe")).is_ok() && w0::program_ok(&abs("TOOL.COM")).is_ok());
    for refused in ["tool.cmd", "tool.bat", "tool.ps1", "tool", "cli.js"] {
        assert!(w0::program_ok(&abs(refused)).is_err(), "{refused}");
    }
    assert!(w0::program_ok(Path::new("tool.exe")).is_err(), "never relative");
}

/// A ledger reads back as written.
#[test]
fn a_w0_ledger_reads_back() {
    let book = w0::Ledger { profile: "Pill.Run.0123456789abcdef.0a1b2c".into(), paths: vec![PathBuf::from("/d/runs/r1")] };
    assert_eq!(serde_json::from_slice::<w0::Ledger>(&serde_json::to_vec(&book).unwrap()).unwrap(), book);
    assert!(w0::ledger_dir(Path::new("/d")).ends_with(Path::new("integrations").join(w0::LEDGERS)));
}

/// N12 (owner's sign-off): Pill never places a DPAPI-sealed file inside a
/// run's folders. No part of a run's preparation or its offline tier seals
/// anything with DPAPI.
#[test]
fn nothing_in_a_runs_preparation_seals_with_dpapi() {
    let sources = [("integrations.rs", include_str!("../integrations.rs")), ("integration_egress.rs", include_str!("../integration_egress.rs")), ("integration_egress/w0.rs", include_str!("w0.rs")), ("integration_egress/w1.rs", include_str!("w1.rs"))];
    for (file, text) in sources {
        for name in ["CryptProtectData", "ProtectData", "NCryptProtectSecret"] {
            assert!(!text.contains(name), "{file} names {name}: a run's folders never hold a DPAPI-sealed file");
        }
    }
}

/// PowerShell for a confined run to shut this user out of a folder with (what
/// `cmd` was given for it, `mkdir` and `icacls`, came to "access denied" in a
/// container, live on build 26300): `Make <folder>` makes one that is not
/// empty, whose list lets everyone and every container in (its own from the
/// first, as a run may give what it makes anywhere it writes); `List <folder>
/// <SDDL>` then gives it another. No `"` in it: it is one argument.
#[cfg(windows)]
const SHUT: &str = concat!(
    "$ErrorActionPreference = 'Stop'; $t = $env:TEMP; ",
    "function Rule($sddl) { $s = New-Object Security.AccessControl.DirectorySecurity; $s.SetSecurityDescriptorSddlForm($sddl, 'Access'); $s }; ",
    "function List($at, $sddl) { [IO.Directory]::SetAccessControl($at, (Rule $sddl)) }; ",
    r"function Make($at) { [void][IO.Directory]::CreateDirectory($at, (Rule 'D:P(A;OICI;FA;;;WD)(A;OICI;FA;;;AC)')); [void][IO.Directory]::CreateDirectory($at + '\in'); [IO.File]::WriteAllText($at + '\in\f.txt', 'x') }; ",
);
/// The list that takes a folder's owner his right to change it.
#[cfg(windows)]
const OWNER_DENIED: &str = "D:P(D;;FA;;;S-1-3-4)";

/// The arguments that have PowerShell run [`SHUT`], then `script`.
#[cfg(windows)]
fn shutting(script: &str) -> Vec<String> {
    ["-NoProfile", "-NonInteractive", "-Command"].map(str::to_owned).into_iter().chain([format!("{SHUT}{script}")]).collect()
}

/// Live on Windows (Phase 3B W0, `172.28.0.218` as a standard user):
/// `cargo test -p pill-node --lib integration_egress::tests::live_w0 -- --ignored --test-threads=1`.
#[cfg(windows)]
mod live_w0 {
    use super::*;
    use pill_platform::appcontainer;

    /// A scratch install: `<temp>/pill-w0-live-<nonce>/data`, its run
    /// folder under it, canonical.
    fn install() -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("pill-w0-live-{}", uuid::Uuid::new_v4().simple()));
        let run = root.join("data").join("integrations").join("runs").join("r1");
        std::fs::create_dir_all(&run).unwrap();
        (root.join("data"), run)
    }

    fn system32(name: &str) -> PathBuf {
        PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32").join(name)
    }

    fn powershell() -> PathBuf {
        system32(r"WindowsPowerShell\v1.0\powershell.exe")
    }

    /// What `program args` says, confined offline in `run`, and its exit code.
    fn confined(install: &Path, run: &Path, program: &Path, args: &[&str]) -> (Option<u32>, String, String, String) {
        use std::io::Read;
        let confine = crate::integrations::Confine { write: vec![run.to_path_buf()], exec_files: vec![program.to_path_buf()], install: install.to_path_buf(), ..Default::default() };
        let w0::Started { run: started, stdin, mut stdout, mut stderr } = w0::start(install, &confine, program, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>(), &Default::default(), run, false, None, &|| false).expect("starts confined");
        assert!(stdin.is_none());
        let profile = started.profile().to_owned();
        let out = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.read_to_string(&mut text);
            text
        });
        let err = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        let code = started.wait(Some(Duration::from_secs(60))).unwrap();
        drop(started);
        (code, out.join().unwrap(), err.join().unwrap(), profile)
    }

    /// Every trace of a run gone: its profile, its ledger, its grant on its folder.
    fn left_nothing(install: &Path, run: &Path, profile: &str) {
        let prefix = appcontainer::install_profile_prefix(install);
        assert!(appcontainer::profiles(&prefix).unwrap().is_empty(), "no profile left: {:?}", appcontainer::profiles(&prefix));
        let ledgers: Vec<_> = std::fs::read_dir(w0::ledger_dir(install)).map(|entries| entries.flatten().collect()).unwrap_or_default();
        assert!(ledgers.is_empty(), "no ledger left");
        let sid = appcontainer::Profile::derive(profile).unwrap().sid().to_string();
        let acl = std::process::Command::new(system32("icacls.exe")).arg(run).output().unwrap();
        let acl = String::from_utf8_lossy(&acl.stdout);
        assert!(!acl.contains(&sid), "no grant left on the run's folder for {sid}:\n{acl}");
        println!("live: {profile}: profile, ledger and grant all gone");
    }

    #[test]
    #[ignore = "live: Windows, a verified build"]
    fn live_w0_capability_is_offline_alone() {
        let offline = offline_capability();
        println!("live: offline tier {offline:?}; can_confine {}", crate::integrations::can_confine());
        assert!(offline.is_available(), "the offline tier opens on this build");
        assert_eq!(net(), Some(Net::AppContainer));
        // No setup for this folder: the proxied tier is refused, saying so,
        // while the offline one plans on.
        let nowhere = Path::new(r"C:\nowhere");
        let proxied = proxied_capability(nowhere);
        println!("live: proxied tier {proxied:?}");
        assert!(matches!(proxied, pill_platform::PlatformCapability::RequiresAdministratorSetup { .. }), "{proxied:?}");
        let said = holds(nowhere).expect("an offline run is held");
        println!("live: with no setup the hello says {:?}", said.features());
        assert_eq!(said, Holds { net: Net::AppContainer, hosts: false, browser: false });
        let err = Egress::plan(&hosts(&["api.github.com"]), &[], &[], nowhere).unwrap_err();
        assert!(err.contains("RequiresAdministratorSetup") && err.contains("never run unconfined"), "{err}");
        assert_eq!(Egress::plan(&[], &[], &[], nowhere).unwrap().port(), None, "a run that names no host needs no setup");
        let network = appcontainer::Profile::derive(&appcontainer::network_profile_name(nowhere)).unwrap();
        assert!(!appcontainer::proxied_capability(network.sid()).is_available(), "an exemption alone holds no run");
    }

    /// Step 5 `n3`: a root named by its 8.3 short name is that root.
    #[test]
    #[ignore = "live: Windows, a profile whose name has a short form"]
    fn live_w0_a_short_name_is_the_folder_it_names() {
        use std::os::windows::process::CommandExt;
        let short = |path: &Path| {
            let out = std::process::Command::new(system32("cmd.exe")).raw_arg(format!("/d /c for %I in (\"{}\") do @echo %~sI", path.display())).output().unwrap();
            PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
        };
        let profile = PathBuf::from(std::env::var("USERPROFILE").unwrap());
        let (install, run) = install();
        let var = |name: &str| std::env::var(name).ok();
        let named = short(&profile);
        println!("live: {} is {}", profile.display(), named.display());
        assert!(named.to_string_lossy().contains('~'), "this profile has a short name to try: {}", named.display());
        for root in [named.clone(), named.join("AppData"), short(&install), PathBuf::from(format!(r"\\?\{}", named.display()))] {
            let refused = w0::refused_root(&root, &install, &var);
            println!("live: {} -> {refused:?}", root.display());
            assert!(refused.is_some(), "{} is refused", root.display());
        }
        assert_eq!(w0::refused_root(&short(&run), &install, &var), None, "a run's own folder is granted by either name");
        let _ = std::fs::remove_dir_all(install.parent().unwrap());
    }

    #[test]
    #[ignore = "live: Windows, a verified build"]
    fn live_w0_run_writes_its_folder_and_nothing_else() {
        let (install, run) = install();
        let canary_dir = PathBuf::from(std::env::var("USERPROFILE").unwrap());
        let canary = canary_dir.join(format!("pill-w0-canary-{}.txt", uuid::Uuid::new_v4().simple()));
        std::fs::write(&canary, "W0-CANARY-SECRET").unwrap();
        // Unquoted: Rust escapes a quote in an argument as `\"`, which
        // `cmd.exe` does not read back (a profile path has no space).
        assert!(!canary_dir.to_string_lossy().contains(' '), "a profile path without spaces");
        let script = format!("echo w0-ok> out.txt& echo temp-ok> %TEMP%\\t.txt& type %TEMP%\\t.txt& echo at %LOCALAPPDATA%& type {}& echo leak> {}\\pill-w0-leak.txt", canary.display(), canary_dir.display());
        let (code, out, err, profile) = confined(&install, &run, &system32("cmd.exe"), &["/d", "/c", &script]);
        println!("live: cmd exit {code:?}; out {out:?}; err {err:?}");
        assert_eq!(std::fs::read_to_string(run.join("out.txt")).unwrap().trim(), "w0-ok", "its own folder written");
        assert_eq!(err.matches("Access is denied").count(), 2, "both tries at the person's profile were made and refused: {err:?}");
        assert!(!out.contains("W0-CANARY-SECRET"), "the person's profile is never read");
        assert!(out.contains("temp-ok"), "it has a TEMP to write in: {out:?}");
        let own = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("Packages").join(&profile);
        assert!(out.to_ascii_lowercase().contains(&format!("at {}", own.join("AC").display()).to_ascii_lowercase()), "its container's own: {out:?}");
        assert!(!own.exists(), "gone with its profile");
        assert!(!canary_dir.join("pill-w0-leak.txt").exists(), "the person's profile is never written");
        let _ = std::fs::remove_file(&canary);
        left_nothing(&install, &run, &profile);
        let _ = std::fs::remove_dir_all(install.parent().unwrap());
    }

    #[test]
    #[ignore = "live: Windows, a verified build"]
    fn live_w0_run_reaches_no_network_loopback_included() {
        let (install, run) = install();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        for target in ["https://1.1.1.1/".to_owned(), format!("http://127.0.0.1:{port}/")] {
            let (code, out, err, profile) = confined(&install, &run, &system32("curl.exe"), &["-sS", "-m", "6", "-o", "NUL", "-w", "%{http_code}", &target]);
            println!("live: curl {target}: exit {code:?}; out {out:?}; err {err:?}");
            assert_ne!(code, Some(0), "{target} is never reached");
            assert!(!out.starts_with('2') && !out.starts_with('3'), "{target} answered: {out}");
            left_nothing(&install, &run, &profile);
        }
        assert!(listener.accept().is_err(), "nothing reached the loopback listener");
        let _ = std::fs::remove_dir_all(install.parent().unwrap());
    }

    #[test]
    #[ignore = "live: Windows, a verified build"]
    fn live_w0_reconcile_puts_right_what_a_crash_left() {
        let (install, run) = install();
        let name = format!("{}{}", appcontainer::install_profile_prefix(&install), "crashedrun0001");
        let profile = appcontainer::Profile::ensure(&name, "Pill test", "a crashed run").unwrap();
        appcontainer::grant(&run, profile.sid(), appcontainer::Access::ReadWrite).unwrap();
        std::fs::create_dir_all(w0::ledger_dir(&install)).unwrap();
        std::fs::write(w0::ledger_dir(&install).join(format!("{name}.json")), serde_json::to_vec(&w0::Ledger { profile: name.clone(), paths: vec![run.clone()] }).unwrap()).unwrap();
        // And a profile a crash left before its ledger was written.
        let bare = format!("{}{}", appcontainer::install_profile_prefix(&install), "crashedrun0002");
        appcontainer::Profile::ensure(&bare, "Pill test", "a crashed run").unwrap();
        let (done, failed) = w0::reconcile(&install);
        println!("live: reconcile put right {done:?}, left {failed:?}");
        assert!(failed.is_empty(), "{failed:?}");
        assert!(done.iter().any(|d| d.eq_ignore_ascii_case(&name)) && done.iter().any(|d| d.eq_ignore_ascii_case(&bare)), "{done:?}");
        left_nothing(&install, &run, &name);
        let _ = std::fs::remove_dir_all(install.parent().unwrap());
    }

    /// Step 5 `r1`: what a run shuts the node's user out of goes with it.
    #[test]
    #[ignore = "live: Windows, a verified build"]
    fn live_w0_a_folder_a_run_shuts_goes_with_it() {
        let (install, run) = install();
        // Then it waits, so what it did is looked at before anything is torn
        // down.
        let script = r"$a = $env:LOCALAPPDATA; Make ($a + '\shut'); List ($a + '\shut\in') 'D:(D;OICI;FA;;;WD)'; List ($a + '\shut') 'D:P'; [IO.File]::WriteAllText($a + '\done.txt', 'x'); Start-Sleep 60";
        let program = powershell();
        let confine = crate::integrations::Confine { write: vec![run.clone()], exec_files: vec![program.clone()], install: install.clone(), ..Default::default() };
        let started = w0::start(&install, &confine, &program, &shutting(script), &Default::default(), &run, false, None, &|| false).expect("starts confined");
        let profile = started.run.profile().to_owned();
        let own = appcontainer::known_folder(appcontainer::KnownFolder::LocalAppData).unwrap().join("Packages").join(&profile);
        let until = std::time::Instant::now() + Duration::from_secs(30);
        while !own.join("AC").join("done.txt").exists() {
            assert!(std::time::Instant::now() < until, "it shut its folder in time");
            std::thread::sleep(Duration::from_millis(20));
        }
        let refused = std::fs::read_dir(own.join("AC").join("shut")).map(drop).expect_err("the run shut this user out");
        println!("live: {profile}: its folder, to this user: {refused}");
        assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied);
        drop(started);
        assert!(std::fs::symlink_metadata(&own).is_err(), "gone with its profile");
        left_nothing(&install, &run, &profile);
        let _ = std::fs::remove_dir_all(install.parent().unwrap());
    }

    /// Review 1 L-1: a folder a run shuts in its **working** folder does not
    /// keep that folder, nor the grant on it, nor the next run from it. One
    /// whose owner it took the rights from is moved aside.
    #[test]
    #[ignore = "live: Windows, a verified build; leaves one folder in TEMP for an administrator"]
    fn live_w0_b_a_folder_a_run_shuts_where_it_works_goes_too() {
        for (kind, list) in [("shut", "D:P"), ("denied", "D:(D;OICI;FA;;;WD)"), ("owner", OWNER_DENIED)] {
            let (install, run) = install();
            // Named in full: PowerShell knows no current folder in a container.
            let args = shutting(&format!(r"Make '{0}\shut'; List '{0}\shut' '{list}'", run.display()));
            let (code, out, err, profile) = confined(&install, &run, &powershell(), &args.iter().map(String::as_str).collect::<Vec<_>>());
            println!("live: {kind}: exit {code:?}; out {out:?}; err {err:?}");
            let refused = std::fs::read_dir(run.join("shut")).map(drop).expect_err("the run shut this user out");
            assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied, "{refused}");
            left_nothing(&install, &run, &profile);
            // The next run given the same folder, as a profile's is.
            let (code, out, err, profile) = confined(&install, &run, &system32("cmd.exe"), &["/d", "/c", "echo next> next.txt"]);
            assert_eq!(code, Some(0), "{out:?} {err:?}");
            assert!(run.join("next.txt").exists());
            left_nothing(&install, &run, &profile);
            assert!(std::fs::remove_dir_all(&run).is_err(), "a plain walk stops there");
            assert_eq!(crate::integrations::sweep_orphaned_runs(&install), 1, "as a node's start does");
            assert!(std::fs::symlink_metadata(&run).is_err(), "gone");
            let aside: Vec<PathBuf> = std::fs::read_dir(install.join("integrations").join("left-behind")).map(|entries| entries.flatten().map(|entry| entry.path()).collect()).unwrap_or_default();
            assert_eq!(aside.len(), usize::from(kind == "owner"), "{aside:?}");
            if let Some(aside) = aside.first() {
                println!("live: LEFT for an administrator to delete: {}", aside.display());
            }
            let _ = std::fs::remove_dir_all(install.parent().unwrap());
        }
    }

    /// Review 2 Minor-4: a folder a run shuts in its **profile's** folder, which
    /// stays from run to run, does not keep the profile from being removed.
    #[test]
    #[ignore = "live: Windows, a verified build; leaves one folder in TEMP for an administrator"]
    fn live_w0_c_a_profile_a_run_shut_a_folder_in_is_removed() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult};
        for (kind, list) in [("shut", "D:P"), ("owner", OWNER_DENIED)] {
            let (install, _) = install();
            let root = install.join("integrations");
            let profile = root.join("profiles").join("example").join("work");
            std::fs::create_dir_all(&profile).unwrap();
            let args = shutting(&format!(r"Make '{0}\shut'; List '{0}\shut' '{list}'", profile.display()));
            let (code, out, err, name) = confined(&install, &profile, &powershell(), &args.iter().map(String::as_str).collect::<Vec<_>>());
            println!("live: {kind}: exit {code:?}; out {out:?}; err {err:?}");
            left_nothing(&install, &profile, &name);
            assert_eq!(std::fs::remove_dir_all(&profile).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied, "a plain walk stops there");
            let runner = crate::integrations::Runner { data: install.clone(), path: Default::default(), clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
            let wiped = tokio::runtime::Runtime::new().unwrap().block_on(runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }));
            match (&wiped, kind) {
                (IntegrationResult::ProfileWiped { removed_profile_dir: true, left: None, .. }, "shut") => {}
                // Part of it is kept: said, and where.
                (IntegrationResult::ProfileWiped { removed_profile_dir: true, left: Some(left), .. }, "owner") if left.contains("left-behind") => println!("live: {left}"),
                _ => panic!("{kind}: {wiped:?}"),
            }
            assert!(std::fs::symlink_metadata(&profile).is_err(), "gone");
            let aside = std::fs::read_dir(root.join("left-behind")).map(|entries| entries.count()).unwrap_or(0);
            assert_eq!(aside, usize::from(kind == "owner"));
            if aside > 0 {
                println!("live: LEFT for an administrator to delete: {}", root.join("left-behind").display());
            }
            let _ = std::fs::remove_dir_all(install.parent().unwrap());
        }
    }

    /// Step 5 `r2`: profiles that cannot be deleted hold up no other's, keep
    /// their ledgers, and cost a start no more waiting than one does.
    #[test]
    #[ignore = "live: Windows, a verified build"]
    fn live_w0_stuck_profiles_hold_up_no_other() {
        use std::os::windows::fs::OpenOptionsExt;
        let (install, run) = install();
        let prefix = appcontainer::install_profile_prefix(&install);
        let ledger = |name: &str| w0::ledger_dir(&install).join(format!("{name}.json"));
        let packages = appcontainer::known_folder(appcontainer::KnownFolder::LocalAppData).unwrap().join("Packages");
        let mut held = Vec::new();
        // The stuck ones first, as a sweep takes them in order.
        let names: Vec<String> = (0..8).map(|n| format!("{prefix}crashedrun{n:04}")).collect();
        for (n, name) in names.iter().enumerate() {
            appcontainer::Profile::ensure(name, "Pill test", "a crashed run").unwrap();
            w0::write_ledger(&w0::ledger_dir(&install), &w0::Ledger { profile: name.clone(), paths: vec![run.clone()] }).unwrap();
            if n < 6 {
                let file = packages.join(name).join("AC").join("held.txt");
                std::fs::write(&file, "x").unwrap();
                held.push(std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(&file).unwrap());
            }
        }
        // And one a crash left before its ledger was written.
        let bare = format!("{prefix}crashedrun9999");
        appcontainer::Profile::ensure(&bare, "Pill test", "a crashed run").unwrap();
        let before = std::time::Instant::now();
        let (done, failed) = w0::reconcile(&install);
        let took = before.elapsed();
        println!("live: in {took:?} put right {done:?}, left {failed:?}");
        let has = |list: &[String], name: &str| list.iter().any(|one| one.eq_ignore_ascii_case(name));
        assert!(done.len() == 3 && has(&done, &names[6]) && has(&done, &names[7]) && has(&done, &bare), "{done:?}");
        assert_eq!(failed.len(), 6, "each said once: {failed:?}");
        for (n, name) in names.iter().enumerate() {
            assert_eq!(ledger(name).exists(), n < 6, "{name}: its ledger stays while anything of it does");
        }
        // Six of them alone would wait six times as long.
        assert!(took < Duration::from_secs(4), "{took:?}");
        drop(held);
        let (done, failed) = w0::reconcile(&install);
        assert!(failed.is_empty() && done.len() == 6, "{done:?} {failed:?}");
        left_nothing(&install, &run, &names[0]);
        let _ = std::fs::remove_dir_all(install.parent().unwrap());
    }
}

/// Live on Windows (Phase 3B W1, `172.28.0.218` as a standard user), once an
/// administrator has set up the data folder `PILL_W1_DATA` names
/// (`pill-node setup-windows-confinement --data <folder>`):
/// `cargo test -p pill-node --lib integration_egress::tests::live_w1 -- --ignored --test-threads=1`.
/// Reaches `example.com`.
#[cfg(windows)]
mod live_w1 {
    use super::*;
    use pill_platform::appcontainer::{self, Access, Job, JobLimits, Launch, Stdio, pool};
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::Read;

    fn data() -> PathBuf {
        PathBuf::from(std::env::var("PILL_W1_DATA").expect("PILL_W1_DATA names the data folder that was set up"))
    }

    fn system32(name: &str) -> PathBuf {
        PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32").join(name)
    }

    fn run_folder() -> PathBuf {
        let run = data().join("integrations").join("runs").join(format!("w1-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&run).unwrap();
        run
    }

    struct Live {
        started: w0::Started,
        folder: PathBuf,
        // Its proxy stops with it.
        _egress: Egress,
    }

    /// `program args` started in the proxied tier for `allowed`, its proxy
    /// variables as a real run's but for `env`.
    fn start(allowed: &[&str], program: &Path, args: &[&str], env: &[(&str, String)]) -> Result<Live, String> {
        let egress = Egress::plan(&hosts(allowed), &[], &[], &data())?;
        let folder = run_folder();
        let mut vars: BTreeMap<String, String> = egress.env().into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        for (name, value) in env {
            vars.retain(|have, _| !have.eq_ignore_ascii_case(name));
            vars.insert((*name).to_owned(), value.clone());
        }
        let confine = crate::integrations::Confine { write: vec![folder.clone()], exec_files: vec![program.to_path_buf()], install: data(), ..Default::default() };
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let started = w0::start(&data(), &confine, program, &args, &vars, &folder, false, Some(egress.ticket().expect("a run that names hosts has one")), &|| false)?;
        Ok(Live { started, folder, _egress: egress })
    }

    /// Its exit code and what it said, once it has ended and is torn down.
    fn finish(live: Live) -> (Option<u32>, String, String) {
        let Live { started: w0::Started { run, mut stdout, mut stderr, .. }, folder, _egress } = live;
        let read = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        let code = run.wait(Some(Duration::from_secs(60))).unwrap();
        run.kill();
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let err = read.join().unwrap();
        drop(run);
        let _ = std::fs::remove_dir_all(folder);
        (code, String::from_utf8_lossy(&out).into_owned(), err)
    }

    fn curl(allowed: &[&str], args: &[&str], env: &[(&str, String)]) -> (Option<u32>, String, String) {
        let mut all = vec!["-sS", "-m", "15", "--ssl-no-revoke", "-o", "NUL", "-w", "%{http_code}"];
        all.extend(args);
        let said = finish(start(allowed, &system32("curl.exe"), &all, env).expect("starts confined"));
        println!("live: curl {args:?}: exit {:?}; out {:?}; err {:?}", said.0, said.1, said.2.trim());
        said
    }

    /// `curl` never connected: 6 (no address), 7 (not connected), 28 (timed
    /// out). Any other end means it got somewhere.
    fn never_connected(said: &(Option<u32>, String, String), what: &str) {
        assert!(matches!(said.0, Some(6 | 7 | 28)) && said.1.starts_with("000"), "{what} was reached: {said:?}");
    }

    const LONG: [&str; 3] = ["/d", "/c", "for /l %i in (0,0,1) do @rem"];

    /// The container's own folder of the slot `name`, for this user.
    fn own(name: &str) -> PathBuf {
        appcontainer::known_folder(appcontainer::KnownFolder::LocalAppData).unwrap().join("Packages").join(name)
    }

    /// First, while this process has no broker yet: the port in another
    /// program's hands stops every run that names a host, on that port and
    /// any other, and the next run after it is free again starts.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_0_a_port_another_program_holds_stops_every_run() {
        let port = pool::ready(&data()).unwrap().port;
        let held = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port is free before");
        for _ in 0..2 {
            let err = Egress::plan(&hosts(&["example.com"]), &[], &[], &data()).unwrap_err();
            println!("live: with the port held: {err}");
            assert!(err.contains("could not listen") && err.contains(&port.to_string()), "{err}");
        }
        assert!(Egress::plan(&[], &[], &[], &data()).is_ok(), "a run that names no host needs no broker");
        drop(held);
        let egress = Egress::plan(&hosts(&["example.com"]), &[], &[], &data()).expect("free again");
        assert_eq!(egress.port(), Some(port));
        std::net::TcpListener::bind(("127.0.0.1", port)).expect_err("and now no other program's");
    }

    /// No test of its own: the node [`alone_a_killed_nodes_run_is_put_right`]
    /// kills, told by `PILL_W1_CRASH`. Starts a run, says who it is, waits.
    #[test]
    #[ignore = "what a live test runs and kills"]
    fn a_node_to_be_killed() {
        if std::env::var_os("PILL_W1_CRASH").is_none() {
            return;
        }
        let live = start(&["example.com"], &system32("cmd.exe"), &["/d", "/c", r"echo left> %TEMP%\left.txt& for /l %i in (0,0,1) do @rem"], &[]).unwrap();
        println!("\nRUN {} {} {}", live.started.run.profile(), live.started.run.pid(), live.folder.display());
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_1_setup_is_whole_and_needs_an_administrator_to_change() {
        let status = pool::status(&data());
        println!("live: {}", status.text());
        status.ready.expect("set up whole, as a standard user reads it");
        assert!(proxied_capability(&data()).is_available());
        let said = holds(&data()).expect("a run is held");
        println!("live: set up, the hello says {:?}", said.features());
        assert_eq!(said, Holds { net: Net::AppContainer, hosts: true, browser: false });
        assert!(!pool::elevated().unwrap(), "these run as a standard user");
        for refused in [pool::setup(&data(), None, None, &mut Vec::new()).map(drop), pool::teardown(&data(), &mut Vec::new())] {
            let err = refused.unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
            assert!(err.to_string().contains("RequiresAdministratorSetup"), "{err}");
        }
        assert!(pool::ready(&data()).is_ok(), "nothing changed");
        // Review 2 Minor-1: a folder that is not there may be the one that
        // setup was made for, by another name. Not said to be taken down.
        let gone = data().with_file_name(format!("gone-{}", uuid::Uuid::new_v4().simple()));
        let err = pool::teardown(&gone, &mut Vec::new()).unwrap_err();
        println!("live: a folder that is not there: {err}");
        assert!(err.to_string().contains(&status.hash) && err.to_string().contains("other setups"), "{err}");
        let args = ["--teardown".to_owned(), "--data".to_owned(), gone.display().to_string()];
        assert_eq!(w1::cli(&args), 1);
        let hash = status.hash;
        let manifest = PathBuf::from(std::env::var("ProgramData").unwrap()).join("Pill").join("confinement").join(format!("{hash}.json"));
        std::fs::OpenOptions::new().append(true).open(&manifest).map(drop).expect_err("a standard user cannot write the manifest");
        std::fs::remove_file(&manifest).expect_err("nor delete it");
    }

    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_2_its_own_hosts_through_the_broker_and_no_other() {
        for url in ["https://example.com/", "http://example.com/"] {
            let said = curl(&["example.com"], &[url], &[]);
            assert_eq!((said.0, said.1.as_str()), (Some(0), "200"), "{url}: {}", said.2);
        }
        let said = curl(&["example.com"], &["https://www.wikipedia.org/"], &[]);
        assert!(said.0 != Some(0) && said.2.contains("403"), "a host it does not name: {said:?}");
        let said = curl(&["example.com"], &["https://1.1.1.1/"], &[]);
        assert!(said.0 != Some(0) && said.2.contains("403"), "an address: {said:?}");
    }

    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_3_no_other_credential_nor_process_uses_the_broker() {
        use std::io::Write;
        let port = pool::ready(&data()).unwrap().port;
        for (what, proxy) in [("none", format!("http://127.0.0.1:{port}")), ("wrong", format!("http://run:{}@127.0.0.1:{port}", "0".repeat(64)))] {
            let said = curl(&["example.com"], &["https://example.com/"], &[("HTTPS_PROXY", proxy)]);
            assert!(said.0 != Some(0) && said.2.contains("407"), "{what}: {said:?}");
        }
        // Another run's credential, from a process of this run.
        let other = start(&["example.com"], &system32("cmd.exe"), &LONG, &[]).unwrap();
        let theirs = other._egress.env().into_iter().find(|(name, _)| *name == "HTTPS_PROXY").unwrap().1;
        let said = curl(&["example.com"], &["https://example.com/"], &[("HTTPS_PROXY", theirs.clone())]);
        assert!(said.0 != Some(0) && said.2.contains("407"), "another run's: {said:?}");
        // The right credential, from a process of no run (this one).
        let basic = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.encode(theirs.strip_prefix("http://").unwrap().split('@').next().unwrap())
        };
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let _ = stream.write_all(format!("CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nProxy-Authorization: Basic {basic}\r\n\r\n").as_bytes());
        let mut answer = Vec::new();
        let read = stream.read_to_end(&mut answer);
        println!("live: a process of no run, the right credential: {read:?}, {} bytes", answer.len());
        assert!(answer.is_empty(), "closed unread: {}", String::from_utf8_lossy(&answer));
        assert!(!matches!(&read, Err(err) if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)), "closed, not left hanging");
        other.started.run.kill();
        finish(other);
    }

    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_4_nothing_is_reached_around_the_broker() {
        let v4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let v6 = std::net::TcpListener::bind("[::1]:0").unwrap();
        v4.set_nonblocking(true).unwrap();
        v6.set_nonblocking(true).unwrap();
        let mut targets = vec!["https://1.1.1.1/".to_owned(), "https://example.com/".to_owned(), "https://[2606:4700:4700::1111]/".to_owned()];
        targets.push(format!("http://127.0.0.1:{}/", v4.local_addr().unwrap().port()));
        targets.push(format!("http://[::1]:{}/", v6.local_addr().unwrap().port()));
        targets.extend(["22", "445", "3389", "135"].map(|port| format!("http://127.0.0.1:{port}/")));
        targets.extend(["22", "53", "80", "443"].map(|port| format!("http://172.28.0.1:{port}/")));
        for target in &targets {
            let said = curl(&["example.com"], &["--noproxy", "*", "-m", "5", target], &[]);
            never_connected(&said, target);
        }
        assert!(v4.accept().is_err() && v6.accept().is_err(), "nothing reached this process's own listeners");
        // Names: neither the system's resolver nor a server asked directly.
        for args in [vec!["example.com"], vec!["-timeout=3", "example.com", "1.1.1.1"]] {
            let said = finish(start(&["example.com"], &system32("nslookup.exe"), &args, &[]).unwrap());
            println!("live: nslookup {args:?}: {said:?}");
            assert!(!said.1.lines().skip_while(|line| !line.starts_with("Name:")).any(|line| line.contains("Address")), "a name was resolved: {said:?}");
        }
        let said = finish(start(&["example.com"], &system32("ping.exe"), &["-n", "1", "-w", "3000", "1.1.1.1"], &[]).unwrap());
        println!("live: ping: {said:?}");
        assert!(!said.1.contains("TTL="), "an echo was answered: {said:?}");
    }

    /// The filters hold a pool SID by themselves: with every network
    /// capability in its token, which no run of Pill's has, it still
    /// reaches the broker's port alone.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_5_the_filters_hold_whatever_the_token_may() {
        // Its own view of the pool: no other test holds a slot now.
        let pool = pool::Pool::open(&data(), &|_| true).unwrap();
        let elsewhere = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        elsewhere.set_nonblocking(true).unwrap();
        let folder = run_folder();
        let none: &[&str] = &[];
        for capabilities in [none, &["privateNetworkClientServer"], &["internetClient", "internetClientServer", "privateNetworkClientServer"]] {
            for target in ["https://1.1.1.1/".to_owned(), "http://172.28.0.1:53/".to_owned(), format!("http://127.0.0.1:{}/", elsewhere.local_addr().unwrap().port()), "http://127.0.0.1:445/".to_owned(), "https://example.com/".to_owned()] {
                let lease = pool.lease(Duration::ZERO).unwrap();
                appcontainer::grant(&folder, lease.profile().sid(), Access::ReadWrite).unwrap();
                let mut launch = Launch::new(system32("curl.exe"), &folder);
                launch.args = ["-sS", "-m", "5", "--noproxy", "*", "-o", "NUL", "-w", "%{http_code}", &target].iter().map(Into::into).collect();
                launch.env = w0::launch_env(&Default::default(), &folder, &|name| std::env::var(name).ok());
                launch.capabilities = capabilities.iter().map(|name| appcontainer::capability_sid(name).unwrap()).collect();
                launch.stdout = Stdio::Piped;
                let job = Arc::new(Job::new(&JobLimits::default()).unwrap());
                let mut child = appcontainer::spawn_in(lease.profile(), &launch, job.clone()).unwrap();
                let code = child.wait(Some(Duration::from_secs(30))).unwrap();
                let mut out = String::new();
                let _ = child.stdout.take().unwrap().read_to_string(&mut out);
                println!("live: with {capabilities:?}, {target}: exit {code:?}; out {out:?}");
                never_connected(&(code, out, String::new()), &format!("{target} with {capabilities:?}"));
                drop(child);
                assert!(job.wait_empty(Duration::from_secs(5)).unwrap());
                appcontainer::revoke(&folder, lease.profile().sid()).unwrap();
                lease.refresh(&mut None).unwrap();
                lease.give_back();
            }
        }
        assert!(elsewhere.accept().is_err(), "nothing reached this process's own listener");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// The rights a run tries another's process with (`winnt.h`):
    /// everything, its memory, its handles, its end, and the least there is.
    const RIGHTS: [(&str, u32); 5] = [("ALL_ACCESS", 0x1F_FFFF), ("VM_READ", 0x10), ("DUP_HANDLE", 0x40), ("TERMINATE", 0x1), ("QUERY_LIMITED", 0x1000)];

    /// No test of its own: what [`live_w1_6_two_runs_at_once_cannot_open_each_other`]
    /// runs confined (this same program), told by `PILL_W1_OPEN`. Says how
    /// opening the process named in `other.txt`, then itself, went.
    #[test]
    #[ignore = "what a live test runs confined"]
    fn confined_child_opens_another() {
        if std::env::var_os("PILL_W1_OPEN").is_none() {
            return;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        let until = std::time::Instant::now() + Duration::from_secs(30);
        let other = loop {
            if let Some(pid) = std::fs::read_to_string("other.txt").ok().and_then(|text| text.trim().parse::<u32>().ok()) {
                break pid;
            }
            assert!(std::time::Instant::now() < until, "told whom to open in time");
            std::thread::sleep(Duration::from_millis(20));
        };
        for (whom, pid) in [("other", other), ("self", std::process::id())] {
            for (name, right) in RIGHTS {
                // SAFETY: a plain call; a handle it gives is closed once.
                let handle = unsafe { OpenProcess(right, 0, pid) };
                if handle.is_null() {
                    println!("{whom} {name} refused {}", std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
                } else {
                    // SAFETY: as above.
                    unsafe { CloseHandle(handle) };
                    println!("{whom} {name} OPENED");
                }
            }
        }
        println!("tried");
        // Still there while the other tries it.
        std::thread::sleep(Duration::from_secs(3));
    }

    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_6_two_runs_at_once_cannot_open_each_other() {
        let me = std::env::current_exe().unwrap();
        let child = ["--ignored", "--exact", "--nocapture", "--test-threads=1", "integration_egress::tests::live_w1::confined_child_opens_another"];
        let runs = [0, 1].map(|_| start(&["example.com"], &me, &child, &[("PILL_W1_OPEN", "1".to_owned())]).unwrap());
        assert_ne!(runs[0].started.run.profile(), runs[1].started.run.profile(), "a slot each");
        let ids = [runs[0].started.run.pid(), runs[1].started.run.pid()];
        let packages = ids.map(|id| appcontainer::process_package(id).unwrap().expect("in a container").to_string());
        println!("live: {ids:?} in {packages:?}");
        assert_ne!(packages[0], packages[1], "a package SID each");
        std::fs::write(runs[0].folder.join("other.txt"), ids[1].to_string()).unwrap();
        std::fs::write(runs[1].folder.join("other.txt"), ids[0].to_string()).unwrap();
        for (code, out, err) in runs.map(finish) {
            println!("live: exit {code:?}\n{out}{err}");
            assert!(code == Some(0) && out.contains("tried"), "it tried them all");
            for (name, _) in &RIGHTS[..4] {
                assert!(out.contains(&format!("other {name} refused 5")), "{name} on the other run is denied");
                assert!(out.contains(&format!("self {name} OPENED")), "{name} on itself, by the same call, is not");
            }
        }
    }

    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_7_every_slot_taken_none_is_shared() {
        let size = pool::ready(&data()).unwrap().slots.len();
        let long = || start(&["example.com"], &system32("cmd.exe"), &LONG, &[]);
        let mut runs: Vec<Live> = (0..size).map(|_| long().unwrap()).collect();
        let names: BTreeSet<String> = runs.iter().map(|live| live.started.run.profile().to_owned()).collect();
        assert_eq!(names.len(), size, "a slot each: {names:?}");
        let before = std::time::Instant::now();
        let err = long().map(drop).unwrap_err();
        println!("live: {size} running, one more after {:?}: {err}", before.elapsed());
        assert!(before.elapsed() >= w1::LEASE_WAIT && err.contains("taken"), "{err}");
        // One ends while another waits: that slot, and only once it is clean.
        let ending = runs.remove(size / 2);
        let freed = ending.started.run.profile().to_owned();
        let ender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            ending.started.run.kill();
            finish(ending);
        });
        let next = long().unwrap();
        ender.join().unwrap();
        assert_eq!(next.started.run.profile(), freed);
        runs.push(next);
        for live in runs {
            live.started.run.kill();
            finish(live);
        }
        nothing_left();
    }

    /// No pool run's ledger is left.
    fn nothing_left() {
        let ledgers: Vec<_> = std::fs::read_dir(w1::ledger_dir(&data())).map(|entries| entries.flatten().map(|entry| entry.path()).collect()).unwrap_or_default();
        assert!(ledgers.is_empty(), "{ledgers:?}");
    }

    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_8_a_slot_keeps_nothing_of_its_last_run_nor_of_a_crash() {
        let cmd = |script: &str| {
            let live = start(&["example.com"], &system32("cmd.exe"), &["/d", "/c", script], &[]).unwrap();
            let (name, folder) = (live.started.run.profile().to_owned(), live.folder.clone());
            (name, folder, finish(live))
        };
        // Its container's own folders are its own while it runs.
        let (first, folder, said) = cmd(r"echo left> %TEMP%\left.txt& echo left> %LOCALAPPDATA%\left.txt& if exist %TEMP%\left.txt if exist %LOCALAPPDATA%\left.txt echo THERE");
        println!("live: {first}: {said:?}");
        assert!(said.1.contains("THERE"), "written: {said:?}");
        let own = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("Packages").join(&first).join("AC");
        assert!(own.is_dir() && !own.join("left.txt").exists() && !own.join("Temp").join("left.txt").exists(), "its folder made afresh");
        // Bracketed: `cmd` takes all that follows an `if` as its own.
        let (second, _, said) = cmd(r"(if exist %TEMP%\left.txt echo THERE)& (if exist %LOCALAPPDATA%\left.txt echo THERE)& (if exist %TEMP% echo looked)");
        println!("live: {second}: {said:?}");
        assert_eq!(second, first, "the same slot again");
        assert!(said.1.contains("looked") && !said.1.contains("THERE"), "the next run finds none of it: {said:?}");
        // A run a crash cut short, put right at the next start.
        std::fs::create_dir_all(&folder).unwrap();
        let sid = appcontainer::Profile::derive(&first).unwrap().sid().clone();
        appcontainer::grant(&folder, &sid, Access::ReadWrite).unwrap();
        w0::write_ledger(&w1::ledger_dir(&data()), &w0::Ledger { profile: first.clone(), paths: vec![folder.clone()] }).unwrap();
        let (done, failed) = w1::reconcile(&data());
        println!("live: reconcile put right {done:?}, left {failed:?}");
        assert!(failed.is_empty() && done == vec![first.clone()], "{done:?} {failed:?}");
        nothing_left();
        let acl = std::process::Command::new(system32("icacls.exe")).arg(&folder).output().unwrap();
        assert!(!String::from_utf8_lossy(&acl.stdout).contains(&sid.to_string()), "its grant is off");
        assert!(pool::status(&data()).profiles.unwrap().contains(&0), "the pool's profile stays");
        // W0's own sweep leaves the pool alone.
        w0::write_ledger(&w1::ledger_dir(&data()), &w0::Ledger { profile: first.clone(), paths: vec![folder.clone()] }).unwrap();
        w0::reconcile(&data());
        assert!(w1::ledger_dir(&data()).join(format!("{first}.json")).exists(), "W0's sweep never takes a pool run's ledger");
        assert_eq!(w1::reconcile(&data()).0, vec![first]);
        let _ = std::fs::remove_dir_all(folder);
        assert!(pool::ready(&data()).is_ok(), "the setup is as it was");
    }
    /// What a run leaves may point elsewhere: a junction in its container's
    /// own folder goes, what it leads to stays.
    ///
    /// A process started over SSH follows no junction a standard user made
    /// (Windows' redirection guard, which `sshd` hands on), so those alone
    /// would prove nothing of this code there. One an administrator made it
    /// does follow: with `PILL_W1_ADMIN_LINK` set, the test asks for one in
    /// `<data>/link-wanted.txt` (the link, then the folder it leads to) and
    /// goes on once it can see through it.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_9_a_junction_left_behind_never_takes_what_it_leads_to() {
        let kept = std::env::temp_dir().join(format!("pill-w1-kept-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(kept.join("inner")).unwrap();
        std::fs::write(kept.join("inner").join("canary.txt"), "kept").unwrap();
        let live = start(&["example.com"], &system32("cmd.exe"), &["/d", "/c", &format!(r"mkdir %TEMP%\deep& mklink /J %TEMP%\deep\theirs {}& echo ready> %TEMP%\ready.txt& for /l %i in (0,0,1) do @rem", kept.display())], &[]).unwrap();
        let name = live.started.run.profile().to_owned();
        let temp = own(&name).join("AC").join("Temp");
        appears(&temp.join("ready.txt"));
        println!("live: the run's own try at a junction: {:?}", std::fs::symlink_metadata(temp.join("deep").join("theirs")).map(|meta| meta.file_type()));
        let through = |link: &Path| std::fs::read_to_string(link.join("inner").join("canary.txt"));
        for link in [temp.join("ours"), own(&name).join("AC").join("ours")] {
            let made = std::process::Command::new(system32("cmd.exe")).args(["/d", "/c", "mklink", "/J"]).arg(&link).arg(&kept).output().unwrap();
            assert!(made.status.success() && std::fs::symlink_metadata(&link).unwrap().is_symlink(), "{made:?}");
            println!("live: through one this user made: {:?}", through(&link));
        }
        if std::env::var_os("PILL_W1_ADMIN_LINK").is_some() {
            let trusted = temp.join("trusted");
            let wanted = data().join("link-wanted.txt");
            std::fs::write(&wanted, format!("{}\r\n{}\r\n", trusted.display(), kept.display())).unwrap();
            let until = std::time::Instant::now() + Duration::from_secs(60);
            while through(&trusted).ok().as_deref() != Some("kept") {
                assert!(std::time::Instant::now() < until, "an administrator made it in time: {:?}", through(&trusted));
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = std::fs::remove_file(wanted);
            println!("live: through one an administrator made: {:?}", through(&trusted));
        }
        live.started.run.kill();
        println!("live: the run said {:?}", finish(live));
        assert_eq!(std::fs::read_to_string(kept.join("inner").join("canary.txt")).unwrap(), "kept", "what they led to is untouched");
        for gone in ["ours", "trusted", "deep"] {
            assert!(std::fs::symlink_metadata(temp.join(gone)).is_err(), "{gone} is gone");
        }
        assert!(std::fs::symlink_metadata(own(&name).join("AC").join("ours")).is_err());
        assert!(w1::put_right(&data(), &name));
        std::fs::remove_dir_all(kept).unwrap();
        nothing_left();
    }

    /// Step 5 `r1`: a run that shuts the node's user out of a folder in its
    /// container's own does not keep its slot. The folder goes, the junctions
    /// in and beside it go as the links they are, and what they lead to keeps
    /// its contents and access lists; a crashed run's the same, at a start.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_b_a_folder_a_run_shuts_never_keeps_its_slot() {
        let kept = std::env::temp_dir().join(format!("pill-w1-kept-{}", uuid::Uuid::new_v4().simple()));
        let canary = kept.join("inner").join("canary.txt");
        std::fs::create_dir_all(kept.join("inner")).unwrap();
        std::fs::write(&canary, "kept").unwrap();
        let listed = || [&kept, &kept.join("inner"), &canary].map(|path| String::from_utf8_lossy(&std::process::Command::new(system32("icacls.exe")).arg(path).output().unwrap().stdout).into_owned());
        let before = listed();
        // The run makes a folder, waits for this user's junctions in it, then
        // shuts it: a read-only file and every one denied within, no entry at
        // all on the outside.
        let script = shutting(concat!(
            r"Make ($t + '\shut'); [IO.File]::SetAttributes($t + '\shut\in\f.txt', 'ReadOnly'); [IO.File]::WriteAllText($t + '\ready.txt', 'x'); ",
            r"while (-not [IO.File]::Exists($t + '\go.txt')) { Start-Sleep -Milliseconds 50 }; ",
            r"$f = New-Object Security.AccessControl.FileSecurity; $f.SetSecurityDescriptorSddlForm('D:P', 'Access'); [IO.File]::SetAccessControl($t + '\shut\in\f.txt', $f); ",
            r"List ($t + '\shut\in') 'D:(D;OICI;FA;;;WD)'; List ($t + '\shut') 'D:P'; [IO.File]::WriteAllText($t + '\done.txt', 'x'); Start-Sleep 60"
        ));
        let script: Vec<&str> = script.iter().map(String::as_str).collect();
        let shut_one = || {
            let live = start(&["example.com"], &system32(r"WindowsPowerShell\v1.0\powershell.exe"), &script, &[]).unwrap();
            let name = live.started.run.profile().to_owned();
            let temp = own(&name).join("AC").join("Temp");
            appears(&temp.join("ready.txt"));
            for link in [temp.join("shut").join("ours"), temp.join("shut").join("in").join("ours"), temp.join("ours")] {
                let made = std::process::Command::new(system32("cmd.exe")).args(["/d", "/c", "mklink", "/J"]).arg(&link).arg(&kept).output().unwrap();
                assert!(made.status.success() && std::fs::symlink_metadata(&link).unwrap().is_symlink(), "{made:?}");
            }
            std::fs::write(temp.join("go.txt"), "go").unwrap();
            appears(&temp.join("done.txt"));
            let refused = std::fs::read_dir(temp.join("shut")).map(drop).unwrap_err();
            println!("live: {name}: its folder, to this user: {refused}");
            assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied, "shut");
            (live, name, temp)
        };
        let gone = |name: &str, temp: &Path| {
            assert!(own(name).join("AC").is_dir() && std::fs::symlink_metadata(temp.join("shut")).is_err() && std::fs::symlink_metadata(temp.join("ours")).is_err(), "{name} made afresh");
            assert_eq!(std::fs::read_to_string(&canary).unwrap(), "kept", "what the junctions led to is untouched");
            assert_eq!(listed(), before, "its access lists too");
            assert!(w1::put_right(&data(), name));
            nothing_left();
        };
        // More often than there are slots: each is had again.
        let size = pool::ready(&data()).unwrap().slots.len();
        for _ in 0..=size {
            let (live, name, temp) = shut_one();
            live.started.run.kill();
            finish(live);
            gone(&name, &temp);
        }
        // What a crash leaves, put right by a start's sweep: a run's shut
        // folder again, in a slot no run has.
        let (live, name, temp) = shut_one();
        live.started.run.kill();
        finish(live);
        let shut = temp.join("shut");
        std::fs::create_dir_all(shut.join("in")).unwrap();
        for args in [vec!["/deny", "*S-1-1-0:F"], vec!["/inheritance:r"]] {
            assert!(std::process::Command::new(system32("icacls.exe")).arg(if args.len() == 2 { shut.join("in") } else { shut.clone() }).args(args).output().unwrap().status.success());
        }
        assert!(std::fs::read_dir(&shut).is_err(), "shut");
        w0::write_ledger(&w1::ledger_dir(&data()), &w0::Ledger { profile: name.clone(), paths: vec![] }).unwrap();
        let (done, failed) = w1::reconcile(&data());
        println!("live: reconcile put right {done:?}, left {failed:?}");
        assert!(failed.is_empty() && done == vec![name.clone()], "{done:?} {failed:?}");
        gone(&name, &temp);
        std::fs::remove_dir_all(kept).unwrap();
    }

    /// Step 5 `n1`: a call with no time left starts nothing, and the place it
    /// would have had is the next run's.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_c_no_time_left_starts_nothing() {
        let egress = Egress::plan(&hosts(&["example.com"]), &[], &[], &data()).unwrap();
        let folder = run_folder();
        let confine = crate::integrations::Confine { write: vec![folder.clone()], install: data(), ..Default::default() };
        let args: Vec<String> = ["/d", "/c", "echo ran> ran.txt"].map(str::to_owned).into();
        let run = |call: Duration| w0::start(&data(), &confine, &system32("cmd.exe"), &args, &BTreeMap::new(), &folder, false, egress.ticket().map(|ticket| ticket.within(call)), &|| false);
        let err = run(Duration::ZERO).map(drop).unwrap_err();
        println!("live: with no time left: {err}");
        assert!(err.contains("timed out") && !err.contains("RequiresAdministratorSetup"), "{err}");
        assert!(!folder.join("ran.txt").exists(), "nothing ran");
        nothing_left();
        let started = run(Duration::from_secs(60)).expect("with time, it runs");
        assert_eq!(started.run.wait(Some(Duration::from_secs(30))).unwrap(), Some(0));
        drop(started);
        assert!(folder.join("ran.txt").exists());
        nothing_left();
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Review 1 Minor-3: a place that comes free, or grants that are made, only
    /// once the call's time is up start nothing, and the place is the next
    /// run's.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_e_what_comes_too_late_starts_nothing() {
        let size = pool::ready(&data()).unwrap().slots.len();
        let long = || start(&["example.com"], &system32("cmd.exe"), &LONG, &[]);
        let egress = Egress::plan(&hosts(&["example.com"]), &[], &[], &data()).unwrap();
        let folder = run_folder();
        let confine = crate::integrations::Confine { write: vec![folder.clone()], install: data(), ..Default::default() };
        let args: Vec<String> = ["/d", "/c", "echo ran> ran.txt"].map(str::to_owned).into();
        let run = |call: Duration, wait: Duration| w0::start(&data(), &confine, &system32("cmd.exe"), &args, &BTreeMap::new(), &folder, false, egress.ticket().map(|ticket| ticket.within(call).waiting(wait)), &|| false);
        let refused = |started: Result<w0::Started, String>| {
            let err = started.map(drop).unwrap_err();
            println!("live: too late: {err}");
            assert!(err.contains("timed out") && !folder.join("ran.txt").exists(), "{err}");
        };
        // Every place taken; one comes free a second after the call is over.
        let mut runs: Vec<Live> = (0..size).map(|_| long().unwrap()).collect();
        let ending = runs.remove(0);
        let freed = ending.started.run.profile().to_owned();
        let ender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            ending.started.run.kill();
            finish(ending);
        });
        let before = std::time::Instant::now();
        refused(run(Duration::from_millis(500), Duration::from_secs(30)));
        assert!(before.elapsed() >= Duration::from_millis(1500), "it was given the place, and gave it back");
        ender.join().unwrap();
        let next = long().expect("the place is free again");
        assert_eq!(next.started.run.profile(), freed);
        runs.push(next);
        for live in runs {
            live.started.run.kill();
            finish(live);
        }
        // A place at once, but its grants take longer than the call.
        w0::GRANTS_TAKE.set(Duration::from_secs(1));
        let late = run(Duration::from_millis(500), Duration::from_secs(5));
        w0::GRANTS_TAKE.set(Duration::ZERO);
        refused(late);
        nothing_left();
        let started = run(Duration::from_secs(60), Duration::from_secs(5)).expect("in time, it runs");
        assert_eq!(started.run.wait(Some(Duration::from_secs(30))).unwrap(), Some(0));
        drop(started);
        assert!(folder.join("ran.txt").exists());
        nothing_left();
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Review 1 P2-3: a folder a run takes its owner's rights to, which this
    /// user may never delete, is moved out of the container and keeps no
    /// place, however often it is done; until so many are kept that an
    /// administrator has to see to them. Review 2 R-1: a run that makes more of
    /// them than are kept costs one place there, as any other. Leaves a place
    /// out of use for the rest of this process, and a folder a run for an
    /// administrator.
    #[test]
    #[ignore = "live: Windows, set up by an administrator; leaves folders in Pill.LeftBehind for one"]
    fn live_w1_x_a_folder_its_owner_has_no_rights_to_never_keeps_its_slot() {
        /// `shut::AWAY_MOST` of the platform's.
        const MOST: usize = 32;
        let away = appcontainer::known_folder(appcontainer::KnownFolder::LocalAppData).unwrap().join("Pill.LeftBehind");
        let kept = || std::fs::read_dir(&away).map(|entries| entries.count()).unwrap_or(0);
        let one = || {
            let script = shutting(&format!(r"foreach ($n in 0..{MOST}) {{ $at = $t + '\theirs'; if ($n) {{ $at += $n }}; Make $at; List $at '{OWNER_DENIED}' }}; [IO.File]::WriteAllText($t + '\done.txt', 'x'); Start-Sleep 60"));
            let live = start(&["example.com"], &system32(r"WindowsPowerShell\v1.0\powershell.exe"), &script.iter().map(String::as_str).collect::<Vec<_>>(), &[]).unwrap();
            let name = live.started.run.profile().to_owned();
            let temp = own(&name).join("AC").join("Temp");
            appears(&temp.join("done.txt"));
            let theirs = temp.join("theirs");
            let reset = std::process::Command::new(system32("icacls.exe")).arg(&theirs).arg("/reset").output().unwrap();
            assert!(!reset.status.success() && std::fs::read_dir(&theirs).is_err(), "its owner may not open it up: {reset:?}");
            assert_eq!(std::fs::read_dir(&temp).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("theirs")).count(), MOST + 1);
            live.started.run.kill();
            finish(live);
            (name, theirs)
        };
        let before = kept();
        let size = pool::ready(&data()).unwrap().slots.len();
        for n in 1..=size + 1 {
            let (name, theirs) = one();
            println!("live: {name}: {} kept for an administrator", kept());
            assert!(w1::put_right(&data(), &name) && std::fs::symlink_metadata(theirs).is_err() && own(&name).join("AC").is_dir(), "its place is clean");
            assert_eq!(kept(), before + n);
        }
        // Full: closed, not dirty. The place stays out of use, its ledger says
        // so, and a start puts it right once there is room.
        let fillers: Vec<PathBuf> = (kept()..MOST).map(|n| away.join(format!("filler-{n}"))).collect();
        for filler in &fillers {
            std::fs::create_dir(filler).unwrap();
        }
        let (name, theirs) = one();
        assert!(!w1::put_right(&data(), &name) && std::fs::symlink_metadata(&theirs).is_ok() && kept() == MOST, "kept where it is");
        let (done, failed) = w1::reconcile(&data());
        println!("live: while it is full: put right {done:?}, left {failed:?}");
        assert!(done.is_empty() && failed.len() == 1 && failed[0].contains("administrator"), "{failed:?}");
        for filler in fillers {
            std::fs::remove_dir(filler).unwrap();
        }
        let (done, failed) = w1::reconcile(&data());
        assert!(failed.is_empty() && done == vec![name], "{done:?} {failed:?}");
        nothing_left();
    }

    /// Waits for `path` to be there.
    fn appears(path: &Path) {
        let until = std::time::Instant::now() + Duration::from_secs(30);
        while !path.exists() {
            assert!(std::time::Instant::now() < until, "{} in time", path.display());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// N6 to N8 from a pool's package SID, which has a loopback exemption
    /// as the offline tier's never do: file shares, WebDAV, BITS and the
    /// system's own downloaders, each done by another process of Windows'.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_n6_to_n8_no_service_reaches_out_for_a_run() {
        let shares = [r"\\localhost\C$\Windows\win.ini", r"\\127.0.0.1\C$\Windows\win.ini", r"\\172.28.0.218\C$\Windows\win.ini", r"\\172.28.0.1\share\x.txt"];
        for share in shares {
            let outside = std::process::Command::new(system32("cmd.exe")).args(["/d", "/c", "type", share]).output().unwrap();
            let said = finish(start(&["example.com"], &system32("cmd.exe"), &["/d", "/c", "type", share], &[]).unwrap());
            let (read, why) = (outside.stdout.len(), String::from_utf8_lossy(&outside.stderr).trim().to_owned());
            println!("live: {share}: outside {read} bytes, {why:?}; in a run {said:?}");
            assert!(said.0 != Some(0) && said.1.is_empty(), "{share} was read: {said:?}");
            // Error 65, in words Windows has for a container alone: outside,
            // the same share is read, or refused for another reason.
            assert!(said.2.contains("Network access is denied") && !why.contains("Network access is denied"), "refused as a container: {said:?}");
        }
        for folder in [r"\\example.com@SSL\DavWWWRoot\", r"\\example.com\DavWWWRoot\", r"\\127.0.0.1\pipe\", r"\\localhost\IPC$"] {
            let said = finish(start(&["example.com"], &system32("cmd.exe"), &["/d", "/c", "dir", "/b", folder], &[]).unwrap());
            println!("live: {folder}: {said:?}");
            assert!(said.0 != Some(0) && said.1.is_empty() && said.2.contains("Network access is denied"), "{folder}: {said:?}");
        }
        // Round the proxy: neither reads the variables that name it.
        for (program, args) in [
            ("bitsadmin.exe", vec!["/transfer", "pill-w1", "/download", "/priority", "FOREGROUND", "http://example.com/", r"{}\got.html"]),
            ("certutil.exe", vec!["-urlcache", "-split", "-f", "http://example.com/", r"{}\got.html"]),
        ] {
            let folder = run_folder();
            let live = {
                // Into a folder it may write, known before it starts.
                let egress = Egress::plan(&hosts(&["example.com"]), &[], &[], &data()).unwrap();
                let confine = crate::integrations::Confine { write: vec![folder.clone()], install: data(), ..Default::default() };
                let args: Vec<String> = args.iter().map(|arg| arg.replace("{}", &folder.display().to_string())).collect();
                let vars = egress.env().into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
                let started = match w0::start(&data(), &confine, &system32(program), &args, &vars, &folder, false, egress.ticket(), &|| false) {
                    Ok(started) => started,
                    // Windows lets no container run it at all.
                    Err(why) => {
                        println!("live: {program}: {why}");
                        assert!(why.contains("could not start in its AppContainer") && why.contains("Windows error 5"), "{why}");
                        let _ = std::fs::remove_dir_all(folder);
                        continue;
                    }
                };
                Live { started, folder: folder.clone(), _egress: egress }
            };
            let Live { started: w0::Started { run, mut stdout, .. }, _egress, .. } = live;
            let code = run.wait(Some(Duration::from_secs(20))).unwrap();
            run.kill();
            let mut out = Vec::new();
            let _ = stdout.read_to_end(&mut out);
            drop(run);
            let got = std::fs::metadata(folder.join("got.html")).map(|meta| meta.len()).unwrap_or(0);
            println!("live: {program}: exit {code:?}; {got} bytes got; {:?}", String::from_utf8_lossy(&out).trim());
            assert!(code != Some(0) && got == 0, "{program} fetched it");
            let _ = std::fs::remove_dir_all(folder);
        }
    }

    /// Review 1 P2-1, last of all as it leaves a slot out of use for the
    /// rest of this process: a slot whose container cannot be emptied keeps
    /// its ledger and is never leased, over a restart too, until a sweep has
    /// emptied it.
    #[test]
    #[ignore = "live: Windows, set up by an administrator"]
    fn live_w1_y_a_slot_that_cannot_be_emptied_stays_out_of_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let live = start(&["example.com"], &system32("cmd.exe"), &["/d", "/c", r"echo secret> %TEMP%\held.txt& for /l %i in (0,0,1) do @rem"], &[]).unwrap();
        let name = live.started.run.profile().to_owned();
        let file = own(&name).join("AC").join("Temp").join("held.txt");
        appears(&file);
        // Read and written by others, not deleted: as a virus scanner may.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(&file).unwrap();
        live.started.run.kill();
        finish(live);
        let ledger = w1::ledger_dir(&data()).join(format!("{name}.json"));
        println!("live: {name}: file there {}, ledger there {}", file.exists(), ledger.exists());
        assert!(file.exists(), "it could not be deleted");
        assert!(ledger.exists() && !w1::put_right(&data(), &name), "its ledger says so");
        // In this process, and to a node started now.
        let next = start(&["example.com"], &system32("cmd.exe"), &["/d", "/c", "echo next"], &[]).unwrap();
        assert_ne!(next.started.run.profile(), name, "another slot");
        finish(next);
        let opened = |expected: usize| {
            let pool = pool::Pool::open(&data(), &|profile| w1::put_right(&data(), profile.name())).unwrap();
            let leased: Vec<pool::Lease> = std::iter::from_fn(|| pool.lease(Duration::ZERO).ok()).collect();
            let names: BTreeSet<String> = leased.iter().map(|lease| lease.profile().name().to_owned()).collect();
            println!("live: a node started now would lease {names:?}");
            assert_eq!(names.len(), expected);
            names.contains(&name)
        };
        let size = pool::ready(&data()).unwrap().slots.len();
        assert!(!opened(size - 1), "never leased after a restart");
        // Still held: a sweep changes nothing.
        let (done, failed) = w1::reconcile(&data());
        println!("live: while it is held: put right {done:?}, left {failed:?}");
        assert!(done.is_empty() && !failed.is_empty() && ledger.exists() && file.exists());
        drop(held);
        let (done, failed) = w1::reconcile(&data());
        println!("live: once it is let go: put right {done:?}, left {failed:?}");
        assert!(failed.is_empty() && done == vec![name.clone()], "{done:?} {failed:?}");
        assert!(!file.exists() && !ledger.exists() && own(&name).join("AC").is_dir());
        assert!(opened(size), "leased again");
        nothing_left();
    }

    /// A node killed while a run of its goes on: Windows ends the run with
    /// it, and the next start puts right what it left.
    #[test]
    #[ignore = "live: Windows, set up by an administrator, with no broker in this process"]
    fn alone_a_killed_nodes_run_is_put_right() {
        use std::io::BufRead;
        let mut node = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture", "--test-threads=1", "integration_egress::tests::live_w1::a_node_to_be_killed"])
            .env("PILL_W1_CRASH", "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let said = std::io::BufReader::new(node.stdout.take().unwrap()).lines().map_while(Result::ok).find(|line| line.starts_with("RUN ")).expect("it started its run");
        println!("live: {said}");
        let mut words = said.splitn(4, ' ').skip(1);
        let (name, pid, folder) = (words.next().unwrap().to_owned(), words.next().unwrap().parse::<u32>().unwrap(), PathBuf::from(words.next().unwrap()));
        let left = own(&name).join("AC").join("Temp").join("left.txt");
        appears(&left);
        assert!(appcontainer::process_package(pid).unwrap().is_some(), "its run goes on");
        node.kill().unwrap();
        node.wait().unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while appcontainer::process_package(pid).is_ok() {
            assert!(std::time::Instant::now() < until, "its run ended with it");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(left.exists() && !w1::put_right(&data(), &name), "what it left, and the ledger that says so");
        let (done, failed) = w1::reconcile(&data());
        println!("live: put right {done:?}, left {failed:?}");
        assert!(failed.is_empty() && done == vec![name.clone()] && !left.exists());
        let sid = appcontainer::Profile::derive(&name).unwrap().sid().clone();
        assert!(!appcontainer::names(&folder, &sid).unwrap(), "its grant is off");
        let _ = std::fs::remove_dir_all(folder);
        nothing_left();
    }
}

/// A browser's proxy ([`Egress::browser`]) over `net`, and its port.
fn browsers_proxy(net: Arc<TestNet>) -> (Egress, u16) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let egress = Egress::browser(listener, Net::UserNetns).unwrap().with_test_net(net);
    egress.started().unwrap();
    let port = egress.port().unwrap();
    (egress, port)
}

/// A browser's proxy reaches any host of the public web by its name, and
/// nothing that is not of it: whatever address a name gives, by whatever way
/// it is written, and whatever port.
#[tokio::test]
async fn a_browsers_proxy_reaches_the_public_web_and_no_other_address() {
    let private = [
        "127.0.0.1", "127.8.8.8", "10.0.0.1", "172.16.0.1", "172.31.255.254", "192.168.1.1", "100.64.0.1", "100.127.255.254", "169.254.169.254", "169.254.0.1", "0.0.0.0", "255.255.255.255", "224.0.0.1", "240.0.0.1", "192.0.0.192", "198.18.0.1", "168.63.129.16", "::1", "::",
        "fe80::1", "fc00::1", "fd7a:115c:a1e0::1", "fd00:ec2::254", "ff02::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::ffff:169.254.169.254", "::ffff:168.63.129.16", "::127.0.0.1", "64:ff9b::7f00:1", "64:ff9b::a9fe:a9fe", "64:ff9b:1::1", "2002:7f00:1::", "2002:a00:1::", "2001::1",
        // This machine's own public address, and one beside it.
        "203.0.114.7", "203.0.114.99", "2a01:4f8:1:2::1", "2a01:4f8:1:2:aaaa::9", "::ffff:203.0.114.7",
        // Azure's, that public address and a private one, carried by an IPv6
        // address: compatible, translated, NAT64, 6to4, Teredo (its server,
        // then its client) and ISATAP.
        "::168.63.129.16", "::ffff:0:168.63.129.16", "64:ff9b::168.63.129.16", "64:ff9b:1::168.63.129.16", "2002:a83f:8110::1", "2001:0:a83f:8110::1", "2001:0:808:808:0:0:57c0:7eef", "2606:4700::5efe:168.63.129.16", "2606:4700::200:5efe:168.63.129.16",
        "::203.0.114.9", "::ffff:0:203.0.114.9", "64:ff9b::203.0.114.9", "2002:cb00:7209::1", "2606:4700::5efe:203.0.114.9", "2606:4700::200:5efe:10.0.0.1", "2606:4700::5efe:169.254.169.254",
    ];
    let upstream = echo_upstream().await;
    let net = Arc::new(TestNet {
        resolve: Box::new(move |host| match host.strip_suffix(".to.example.com").and_then(|at| at.strip_prefix('a')).and_then(|at| at.parse::<usize>().ok()) {
            Some(at) => vec![private[at].parse().unwrap()],
            None if host == "both.example.com" => vec![PUBLIC, "192.168.1.1".parse().unwrap()],
            None => vec![PUBLIC],
        }),
        dial: Box::new(move |_| upstream),
        networks: vec![("203.0.114.7".parse().unwrap(), 24), ("2a01:4f8:1:2::1".parse().unwrap(), 64), ("192.0.2.1".parse().unwrap(), 0)],
        lookups: AtomicUsize::new(0),
        dialed: Mutex::default(),
    });
    let (_egress, port) = browsers_proxy(net.clone());
    let connect = |target: String| async move { status(&ask(port, &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")).await.0) };
    let get = |host: String| async move { status(&ask(port, &format!("GET http://{host}/ HTTP/1.1\r\nHost: {host}\r\n\r\n")).await.0) };
    for (at, address) in private.iter().enumerate() {
        let name = format!("a{at}.to.example.com");
        assert_eq!(connect(format!("{name}:443")).await, 403, "{address} by a name");
        assert_eq!(get(name).await, 403, "{address} by a name, plain");
        // Written as itself, a public one too.
        let literal = if address.contains(':') { format!("[{address}]") } else { (*address).to_owned() };
        assert_eq!(connect(format!("{literal}:443")).await, 403, "{address}");
        assert_eq!(get(literal).await, 403, "{address}, plain");
    }
    assert_eq!(connect("both.example.com:443".into()).await, 403, "one private address is enough");
    assert_eq!(connect(format!("{PUBLIC}:443")).await, 403, "an address is never asked for by itself");
    let looked_up = net.lookups.load(Ordering::SeqCst);
    for port in [22, 25, 80, 6379, 8080, 8443, 9222] {
        assert_eq!(connect(format!("example.com:{port}")).await, 403, "CONNECT to {port}");
    }
    for port in [22, 6379, 8080, 9222] {
        assert_eq!(get(format!("example.com:{port}")).await, 403, "a request to {port}");
    }
    assert_eq!(net.lookups.load(Ordering::SeqCst), looked_up, "refused before any lookup");
    assert!(net.dialed.lock().unwrap().is_empty(), "nothing private was ever dialed");
    assert_eq!(connect("anything.at.all.example:443".into()).await, 200);
    assert_eq!(net.dialed.lock().unwrap().as_slice(), [SocketAddr::new(PUBLIC, 443)], "and to the address looked up");
}

/// A tunnel of a browser's is TLS to the host it was opened for, as Chrome
/// starts it (an encrypted hello said, real or not); and a site's cookies go
/// back to it over plain HTTP. Neither is so of any other run.
#[tokio::test]
async fn a_browsers_proxy_takes_chromes_own_hello_and_a_sites_cookies() {
    let grease = |host: &str| [pill_proto::client_hello::for_tests(Some(host), &[(0xfe0d, vec![0; 40])], 1 << 14), b"ping".to_vec()].concat();
    let through = |port: u16, host: &'static str, sent: Vec<u8>| async move {
        let (head, mut stream) = ask(port, &format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n")).await;
        assert_eq!(status(&head), 200, "{head}");
        stream.write_all(&sent).await.unwrap();
        let mut back = vec![0u8; sent.len()];
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut back)).await.is_ok_and(|read| read.is_ok()) && back == sent
    };
    let (_browser, port) = browsers_proxy(test_net(echo_upstream().await));
    assert!(through(port, "example.com", grease("example.com")).await);
    assert!(!through(port, "example.com", grease("other.example.com")).await, "another host's");
    assert!(!through(port, "example.com", b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n".to_vec()).await, "no TLS");
    let other = proxy(&["example.com"], test_net(echo_upstream().await));
    assert!(!through(other.port().unwrap(), "example.com", grease("example.com")).await, "any other run's hello is read whole");

    let (upstream, seen, marker) = http_upstream().await;
    let request = format!("GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\nCookie: a=b\r\n{PROBE_HEADER}: {marker}\r\n\r\n");
    let (_browser, port) = browsers_proxy(test_net(upstream));
    assert_eq!(status(&ask(port, &request).await.0), 200);
    assert!(seen.lock().unwrap()[0].to_ascii_lowercase().contains("cookie: a=b"));
    let other = proxy(&["example.com"], test_net(upstream));
    assert_eq!(status(&ask(other.port().unwrap(), &request).await.0), 403);
}

/// The calls that drive a browser share its proxy, which goes on when each of
/// them ends and stops when it is told to, whoever still holds it. No machine
/// that cannot hold a browser makes one.
#[tokio::test]
async fn a_browsers_proxy_outlives_its_calls_and_stops_when_told() {
    let (browser, port) = browsers_proxy(test_net(echo_upstream().await));
    let browser = Arc::new(browser);
    let asked = "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n";
    for _ in 0..3 {
        let call = Egress::through(&browser).unwrap();
        call.started().unwrap();
        assert_eq!(call.port(), Some(port));
        drop(call);
        assert_eq!(status(&ask(port, asked).await.0), 200);
    }
    let (_, mut open) = ask(port, asked).await;
    let held = Egress::through(&browser).unwrap();
    browser.stop();
    let mut rest = Vec::new();
    assert!(tokio::time::timeout(Duration::from_secs(5), open.read_to_end(&mut rest)).await.is_ok(), "every tunnel ends");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err(), "and nothing listens");
    drop(held);
    for net in [Net::LandlockTcp, Net::AppContainer] {
        assert!(Egress::browser(std::net::TcpListener::bind("127.0.0.1:0").unwrap(), net).is_err(), "{net:?}");
    }
}

/// This machine's own addresses are known, so none of them is public to a
/// browser.
#[cfg(unix)]
#[test]
fn this_machines_own_networks_are_read() {
    let networks = own_networks().expect("read");
    assert!(networks.contains(&("127.0.0.1".parse().unwrap(), 8)), "{networks:?}");
    assert!(on_link("127.9.9.9".parse().unwrap(), &networks));
    assert!(!on_link(PUBLIC, &[("0.0.0.0".parse().unwrap(), 0), ("::".parse().unwrap(), 0)]), "a whole family is no network");
    assert!(on_link(PUBLIC, &[(PUBLIC, 32)]) && !on_link(PUBLIC, &[("::1".parse().unwrap(), 128)]));
}

/// An IPv6 address that carries an IPv4 one leads there too, and one that
/// carries none leads nowhere else: a public one of either is still reached.
#[test]
fn an_address_that_carries_another_leads_to_both() {
    let to = |ip: &str| leads_to(ip.parse().unwrap()).into_iter().skip(1).map(|ip| ip.to_string()).collect::<Vec<_>>();
    for carries in ["::8.8.4.4", "::ffff:8.8.4.4", "::ffff:0:8.8.4.4", "64:ff9b::8.8.4.4", "2002:808:404::1", "2a00::5efe:8.8.4.4", "2a00::200:5efe:8.8.4.4"] {
        assert_eq!(to(carries), ["8.8.4.4"], "{carries}");
    }
    assert_eq!(to("2001:0:808:404::f7f7:fbfb"), ["8.8.4.4", "8.8.4.4"]);
    for alone in ["8.8.8.8", "2606:4700:4700::1111", "2001:4860:4860::8888", "2a00:1450:4001:82f::200e"] {
        assert!(to(alone).is_empty(), "{alone}");
    }
}

/// A network's mask is read no further than it is there. A BSD cuts one after
/// its last byte that is not zero and may leave out its family; one of another
/// family says nothing of an address, and then nothing is known.
#[cfg(unix)]
#[test]
fn a_mask_is_read_no_further_than_it_goes() {
    // A socket address as this system lays one out, whole.
    let socket = |family: libc::c_int, at: usize, len: usize, bytes: &[u8]| {
        let mut made = vec![0u8; len];
        let family_at = std::mem::offset_of!(libc::sockaddr, sa_family);
        let said = (family as libc::sa_family_t).to_ne_bytes();
        made[family_at..family_at + said.len()].copy_from_slice(&said);
        made[at..at + bytes.len()].copy_from_slice(bytes);
        made
    };
    let v4_at = std::mem::offset_of!(libc::sockaddr_in, sin_addr);
    let v6_at = std::mem::offset_of!(libc::sockaddr_in6, sin6_addr);
    let v4 = |bytes: [u8; 4]| socket(libc::AF_INET, v4_at, std::mem::size_of::<libc::sockaddr_in>(), &bytes);
    let v6 = |bytes: [u8; 16]| socket(libc::AF_INET6, v6_at, std::mem::size_of::<libc::sockaddr_in6>(), &bytes);
    let (home, home_ip) = (v4([192, 168, 1, 7]), IpAddr::from([192, 168, 1, 7]));
    let six: std::net::Ipv6Addr = "2a01:4f8:1:2::1".parse().unwrap();
    let mut prefix = [0u8; 16];
    prefix[..8].fill(0xff);

    assert_eq!(network_of(&home, Some(&v4([255, 255, 255, 0]))), Some((home_ip, 24)));
    assert_eq!(network_of(&v6(six.octets()), Some(&v6(prefix))), Some((six.into(), 64)));
    // Cut after its last byte that is not zero, and further.
    for (cut, bits) in [(v4_at + 4, 24), (v4_at + 3, 24), (v4_at + 2, 16), (v4_at + 1, 8), (v4_at, 32)] {
        assert_eq!(network_of(&home, Some(&v4([255, 255, 255, 0])[..cut])), Some((home_ip, bits)), "a mask of {cut} bytes");
    }
    assert_eq!(network_of(&v6(six.octets()), Some(&v6(prefix)[..v6_at + 8])), Some((six.into(), 64)));
    assert_eq!(network_of(&v6(six.octets()), Some(&v6(prefix)[..v6_at + 5])), Some((six.into(), 40)));
    // None, or one of no bits: the one address.
    assert_eq!(network_of(&home, None), Some((home_ip, 32)));
    assert_eq!(network_of(&home, Some(&v4([0; 4]))), Some((home_ip, 32)));
    assert_eq!(network_of(&v6(six.octets()), None), Some((six.into(), 128)));
    // Of another family: never read as this one's.
    for (address, other) in [(&home, v6([0xff; 16])), (&v6(six.octets()), v4([255; 4]))] {
        assert_eq!(network_of(address, Some(&other)), None);
    }
    let unsaid = network_of(&home, Some(&socket(0, v4_at, std::mem::size_of::<libc::sockaddr_in>(), &[255, 255, 0, 0])));
    assert_eq!(unsaid, cfg!(target_vendor = "apple").then_some((home_ip, 16)));
    // An address that is cut short, or of a family not known here.
    assert_eq!(network_of(&home[..v4_at + 3], None), None);
    assert_eq!(network_of(&socket(libc::AF_UNIX, v4_at, 16, &[1; 4]), None), None);
    assert_eq!(network_of(&[], None), None);

    // As the system hands them out: no more than each says it is.
    // SAFETY: null.
    assert!(unsafe { socket_address(&std::ptr::null_mut()) }.is_none());
    let mut whole = home.clone();
    if cfg!(target_vendor = "apple") {
        whole[0] = (v4_at + 2) as u8;
    }
    let at = whole.as_mut_ptr().cast::<libc::sockaddr>();
    // SAFETY: a whole address of its family, alive here.
    let read = unsafe { socket_address(&at) }.unwrap();
    assert_eq!(read.len(), if cfg!(target_vendor = "apple") { v4_at + 2 } else { std::mem::size_of::<libc::sockaddr_in>() });
}

/// A browser's filter opens to it a server of its own and Unix stream and
/// seqpacket sockets, and nothing else any call from elsewhere is refused; and
/// keeps from it what acts on another process, which no other's needs to.
#[cfg(target_os = "linux")]
#[test]
fn a_browsers_filter_opens_its_own_sockets_and_nothing_else() {
    use linux::{browser_filter, filter, run_filter, ARCH, RET_ALLOW, RET_ERRNO};
    let (standard, browser) = (filter(), browser_filter());
    let (stream, packet, datagram) = (libc::SOCK_STREAM as u32, libc::SOCK_SEQPACKET as u32, libc::SOCK_DGRAM as u32);
    let unix = libc::AF_UNIX as u32;
    let args: Vec<[u32; 4]> = [0, 1, 2, libc::AF_INET6 as u32, libc::AF_NETLINK as u32, libc::AF_PACKET as u32, libc::AF_VSOCK as u32, 0x1000_0000, 0x4000_0000]
        .into_iter()
        .flat_map(|a| [0, stream, datagram, packet, 3, stream | libc::SOCK_CLOEXEC as u32, libc::MSG_FASTOPEN as u32, 6].into_iter().flat_map(move |b| [0, 6, 31, 132, 262, libc::MSG_FASTOPEN as u32].into_iter().flat_map(move |c| [0, libc::MSG_FASTOPEN as u32].map(|d| [a, b, c, d]))))
        .collect();
    for nr in 0..600u32 {
        for args in &args {
            let (was, is) = (run_filter(&standard, ARCH, nr, *args), run_filter(&browser, ARCH, nr, *args));
            let serves = [libc::SYS_listen, libc::SYS_accept, libc::SYS_accept4].contains(&libc::c_long::from(nr));
            let own_socket = libc::c_long::from(nr) == libc::SYS_socket && args[0] == unix && [stream, packet].contains(&(args[1] & 0xf));
            // What acts on a process: another's never, its own by the `0` that
            // names the caller.
            let on_others = [libc::SYS_pidfd_open, libc::SYS_pidfd_send_signal, libc::SYS_kcmp, libc::SYS_migrate_pages, libc::SYS_move_pages, 448].contains(&libc::c_long::from(nr));
            let on_one = [libc::SYS_prlimit64, libc::SYS_sched_setaffinity, libc::SYS_sched_setscheduler, libc::SYS_sched_setparam, libc::SYS_sched_setattr].contains(&libc::c_long::from(nr));
            let itself = match libc::c_long::from(nr) {
                libc::SYS_setpriority => Some(args[0] == 0 && args[1] == 0),
                libc::SYS_ioprio_set => Some(args[0] == 1 && args[1] == 0),
                _ if on_one => Some(args[0] == 0),
                _ if on_others => Some(false),
                _ => None,
            };
            if let Some(itself) = itself {
                assert_eq!(was, RET_ALLOW, "{nr} {args:?}");
                assert_eq!(is, if itself { RET_ALLOW } else { RET_ERRNO | libc::EPERM as u32 }, "{nr} {args:?}");
            } else if serves || own_socket {
                assert_eq!(is, RET_ALLOW, "{nr} {args:?}");
            } else if libc::c_long::from(nr) == libc::SYS_socket && args[0] == unix {
                assert_eq!(is, RET_ERRNO | libc::EPERM as u32, "never a datagram one: {args:?}");
            } else {
                assert_eq!(is, was, "{nr} {args:?}");
            }
        }
    }
}

/// A browser is held only where its signals are: from Landlock's ABI 6 (Linux
/// 6.12), whatever else of its sandbox an older kernel could make.
#[cfg(target_os = "linux")]
#[test]
fn a_kernel_that_does_not_hold_signals_holds_no_browser() {
    for abi in [0, 1, 3, 4, 5] {
        assert!(!linux::browser_works_at(abi), "ABI {abi}");
    }
    assert_eq!(linux::browser_works_at(linux::abi()), linux::browser_works());
    assert!(linux::abi() >= linux::BROWSER_ABI || !linux::browser_works());
}

/// Whose sandbox a process is in is read of the mounts the kernel says it has,
/// by the whole of each one's place.
#[cfg(target_os = "linux")]
#[test]
fn a_mount_is_known_by_its_whole_path() {
    let said = b"36 35 0:44 /pill-0/ab/s /var/tmp/pill-0/ab/s rw,nosuid,nodev,noexec - ext4 /dev/vda rw\n37 35 0:44 /x /srv/a\\040b\\134c rw - ext4 /dev/vda rw\n";
    // At it, or below it.
    for at in ["/var/tmp/pill-0/ab/s", "/srv/a b\\c", "/var/tmp/pill-0/ab", "/var/tmp", "/srv"] {
        assert!(linux::mounted_at(said, Path::new(at)), "{at}");
    }
    for not in ["/var/tmp/pill-0/a", "/var/tmp/pill-0/ab/s/x", "/pill-0/ab/s", "/x", "/srv/a\\040b\\134c", "", "/", "var"] {
        assert!(!linux::mounted_at(said, Path::new(not)), "{not}");
    }
    assert!(!linux::mounted_at(b"\n36 35\n\\04", Path::new("/")));
    // Nothing on this machine is in the sandbox of a browser there is none of.
    assert!(!linux::any_seeing(Path::new("/var/tmp/pill-0/nobodys/s")));
}

/// A uv tool's Python is the one its environment names, where that is a
/// Python's own folder: never one that is not there, nor another folder a
/// `pyvenv.cfg` names.
#[test]
fn a_uv_tools_python_is_the_one_its_environment_names() {
    let root = std::env::temp_dir().join(format!("pill-uv-python-{}", uuid::Uuid::new_v4().simple()));
    let (python, other) = (root.join("python/cpython-3.12"), root.join("other"));
    std::fs::create_dir_all(python.join("Lib")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    for file in [python.join("python.exe"), python.join("Lib/os.py"), other.join("python.exe")] {
        std::fs::write(file, "").unwrap();
    }
    let install = root.join("install");
    let tool = |name: &str, cfg: &str| {
        let dir = install.join("tools").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pyvenv.cfg"), cfg).unwrap();
    };
    assert!(uv_base_pythons(&install).is_empty(), "no uv install");
    tool("a", &format!("home = {}\nversion_info = 3.12.3\n", python.display()));
    tool("b", &format!("implementation = CPython\nhome={}\n", python.display()));
    tool("c", &format!("home = {}\n", other.display()));
    tool("d", &format!("home = {}\n", root.join("gone").display()));
    tool("e", "home = python/cpython-3.12\n");
    tool("f", "version_info = 3.12.3\n");
    let found = uv_base_pythons(&install);
    let real = std::fs::canonicalize(&python).unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(found, [real]);
}
