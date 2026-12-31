use super::*;

use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use tokio::net::TcpStream;

fn state(phase: Phase, version: Option<&str>) -> UpdaterState {
    UpdaterState {
        current_version: "1.0.2".into(),
        channel: "stable".into(),
        channel_pinned: false,
        install_mode: InstallMode::SelfUpdate,
        phase,
        version: version.map(str::to_owned),
        published_at: None,
        notes: Some("Calmer mornings".into()),
        bytes_done: None,
        bytes_total: Some(300),
        checked_at: None,
        error_code: None,
        restart_at: None,
        restart_auto: false,
    }
}

fn ready() -> Snapshot {
    Snapshot::of(&state(Phase::Ready, Some("1.0.3")), false, false, 7)
}

/// The app: what a restart answers, and whether it was then told to go.
struct Stand {
    says: Mutex<Result<String, Refusal>>,
    asked: AtomicUsize,
    left: AtomicBool,
    /// What else it was asked, in order.
    heard: Mutex<Vec<String>>,
}

impl Stand {
    fn hears(&self, what: String) -> Result<String, Refusal> {
        self.heard.lock().unwrap().push(what);
        self.says.lock().unwrap().clone()
    }
}

impl Desk for Stand {
    fn restart(&self) -> Result<String, Refusal> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.says.lock().unwrap().clone()
    }
    fn leave(&self) {
        self.left.store(true, Ordering::SeqCst);
    }
    fn download(&self, auto_restart: bool) -> Result<String, Refusal> {
        self.hears(format!("download {auto_restart}"))
    }
    fn schedule_restart(&self, delay_ms: u64, auto: bool) -> Result<String, Refusal> {
        self.hears(format!("schedule {delay_ms} {auto}"))
    }
    fn cancel_restart(&self, auto: bool) -> Result<String, Refusal> {
        self.hears(format!("cancel {auto}"))
    }
}

fn run<F: Future<Output = ()>>(test: F) {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async { tokio::time::timeout(Duration::from_secs(60), test).await.expect("the test took too long") });
}

struct Up {
    access: Access,
    board: Board,
    desk: Arc<Stand>,
}

async fn up(says: Result<String, Refusal>) -> Up {
    let bound = bind().unwrap();
    let access = bound.access();
    let board = Board::new(ready());
    let desk = Arc::new(Stand { says: Mutex::new(says), asked: AtomicUsize::new(0), left: AtomicBool::new(false), heard: Mutex::default() });
    tokio::spawn(bound.serve(board.clone(), desk.clone()));
    Up { access, board, desk }
}

impl Up {
    fn token(&self) -> String {
        self.access.token.to_string()
    }

    /// The hub's own request.
    fn request(&self, method: &str, path: &str) -> String {
        format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\n\r\n", self.access.host(), self.token())
    }

    /// The same, asking `body`.
    fn post(&self, path: &str, body: &str) -> String {
        format!("POST {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}", self.access.host(), self.token(), body.len())
    }

    /// The status and the body `request` is answered with; 0 where the line just ends.
    async fn ask(&self, request: &str) -> (u16, String) {
        let mut socket = TcpStream::connect(("127.0.0.1", self.access.port)).await.unwrap();
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut said = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = socket.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            said.extend_from_slice(&chunk[..n]);
        }
        let said = String::from_utf8(said).unwrap();
        let status = said.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        (status, said.split_once("\r\n\r\n").map(|(_, body)| body.to_owned()).unwrap_or_default())
    }
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|err| panic!("{err}: {text}"))
}

#[test]
fn it_listens_on_loopback_with_a_token_of_its_own() {
    run(async {
        let (one, two) = (bind().unwrap(), bind().unwrap());
        assert!(one.listener.local_addr().unwrap().ip().is_loopback());
        let token = one.access().token.to_string();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(token, two.access().token.to_string());
        assert!(!format!("{:?}", one.access()).contains(&token), "never said in a log");
        let [(url, at), (name, given)] = one.access().env();
        assert_eq!((url.as_str(), at), (URL_ENV, format!("http://127.0.0.1:{}", one.access.port)));
        assert_eq!((name.as_str(), given), (TOKEN_ENV, token));
    });
}

#[test]
fn only_the_hub_is_answered() {
    run(async {
        let up = up(Ok("1.0.3".into())).await;
        let (host, token) = (up.access.host(), up.token());
        let port = up.access.port;
        let bearer = format!("Authorization: Bearer {token}\r\n");
        let wrong = format!("{}{}", &token[..63], if token.ends_with('0') { '1' } else { '0' });
        let refused = [
            // DNS rebinding: a name that resolves here, no name, two of them, another port.
            (403, format!("Host: evil.example:{port}\r\n{bearer}")),
            (403, format!("Host: localhost:{port}\r\n{bearer}")),
            (403, format!("Host: 127.0.0.1\r\n{bearer}")),
            (403, bearer.clone()),
            (403, format!("Host: {host}\r\nHost: evil.example\r\n{bearer}")),
            // A page's request, whatever page: this machine's own, a sandboxed one.
            (403, format!("Host: {host}\r\nOrigin: https://evil.example\r\n{bearer}")),
            (403, format!("Host: {host}\r\nOrigin: http://{host}\r\n{bearer}")),
            (403, format!("Host: {host}\r\norigin: null\r\n{bearer}")),
            // No token, another, a part of it, more than it, twice, of another scheme.
            (401, format!("Host: {host}\r\n")),
            (401, format!("Host: {host}\r\nAuthorization: Bearer {wrong}\r\n")),
            (401, format!("Host: {host}\r\nAuthorization: Bearer {}\r\n", &token[..63])),
            (401, format!("Host: {host}\r\nAuthorization: Bearer {token}0\r\n")),
            (401, format!("Host: {host}\r\nAuthorization: Bearer \r\n")),
            (401, format!("Host: {host}\r\n{bearer}{bearer}")),
            (401, format!("Host: {host}\r\nAuthorization: Basic {token}\r\n")),
            // Read two ways by two servers.
            (400, format!("Host: {host}\r\nOrigin : https://evil.example\r\n{bearer}")),
            (400, format!("Host: {host}\r\n{bearer}Transfer-Encoding: chunked\r\n")),
            // A line end that is only half of one, in a header or its value.
            (400, format!("Host: {host}\r\n{bearer}X-One: a\nOrigin: https://evil.example\r\n")),
            (400, format!("Host: {host}\r\n{bearer}X-One: a\rOrigin: https://evil.example\r\n")),
            (400, format!("Host: {host}\n{bearer}")),
            (400, format!("Host: {host}\r\n{bearer}Content-Length: -1\r\n")),
            (400, format!("Host: {host}\r\n{bearer}Content-Length: 1\r\nContent-Length: 1\r\n")),
            (413, format!("Host: {host}\r\n{bearer}Content-Length: 5000\r\n")),
        ];
        for (method, path) in [("GET", "/updater/state"), ("GET", "/updater/events"), ("POST", "/updater/restart"), ("POST", "/updater/download"), ("POST", "/updater/schedule_restart"), ("POST", "/updater/cancel_restart")] {
            for (status, headers) in &refused {
                let (said, body) = up.ask(&format!("{method} {path} HTTP/1.1\r\n{headers}\r\n")).await;
                assert_eq!(said, *status, "{method} {path} {headers}");
                assert!(!body.contains("1.0.3"), "nothing is said of the update");
            }
        }
        assert_eq!(up.desk.asked.load(Ordering::SeqCst), 0, "no restart was asked");
        assert!(!up.desk.left.load(Ordering::SeqCst) && up.desk.heard.lock().unwrap().is_empty(), "nor anything else");

        // A head past the bound is cut there.
        let long = format!("GET /updater/state HTTP/1.1\r\nHost: {host}\r\nX: {}\r\n{bearer}\r\n", "a".repeat(MAX_REQUEST));
        assert!(matches!(up.ask(&long).await.0, 431 | 0));
        assert_eq!(up.ask(&up.request("GET", "/updater/restart")).await.0, 405);
        assert_eq!(up.ask(&up.request("POST", "/updater/state")).await.0, 405);
        for path in ["/updater/download", "/updater/schedule_restart", "/updater/cancel_restart"] {
            assert_eq!(up.ask(&up.request("GET", path)).await.0, 405, "{path}");
        }
        assert_eq!(up.ask(&up.request("GET", "/")).await.0, 404);
        assert_eq!(up.ask("noise\r\n\r\n").await.0, 400);
        assert_eq!(up.ask(&up.request("GET", "/updater/state")).await.0, 200, "the hub is");
    });
}

#[test]
fn the_state_is_said_as_it_is_now() {
    run(async {
        let up = up(Ok("1.0.3".into())).await;
        let (status, body) = up.ask(&up.request("GET", "/updater/state")).await;
        assert_eq!(status, 200);
        assert_eq!(
            json(&body),
            serde_json::json!({
                "phase": "ready", "running_version": "1.0.2", "available_version": "1.0.3", "release_notes": "Calmer mornings",
                "downloaded_bytes": null, "total_bytes": 300, "install_mode": "self_update", "can_restart": true, "unproven": false,
                "held": false, "held_reason": null, "fault": null, "manual_url": null, "restart_at": null, "restart_auto": false, "updated_at_ms": 7,
            })
        );
        up.board.show(Snapshot::of(&state(Phase::Idle, None), false, false, 8));
        assert_eq!(json(&up.ask(&up.request("GET", "/updater/state")).await.1)["phase"], "idle");
    });
}

/// The first line is how it stands now, then one each time it moves: the
/// newest always, never one that says nothing new.
#[test]
fn the_events_say_each_move_and_never_lose_the_last() {
    run(async {
        let up = up(Ok("1.0.3".into())).await;
        let mut socket = TcpStream::connect(("127.0.0.1", up.access.port)).await.unwrap();
        socket.write_all(up.request("GET", "/updater/events").as_bytes()).await.unwrap();
        let mut lines = tokio::io::BufReader::new(socket);
        async fn line(lines: &mut tokio::io::BufReader<TcpStream>) -> String {
            let mut line = String::new();
            let read = tokio::io::AsyncBufReadExt::read_line(lines, &mut line);
            tokio::time::timeout(Duration::from_secs(20), read).await.expect("a line in time").unwrap();
            line.trim_end().to_owned()
        }
        assert_eq!(line(&mut lines).await, "HTTP/1.1 200 OK");
        let mut headers = Vec::new();
        loop {
            let header = line(&mut lines).await;
            if header.is_empty() {
                break;
            }
            headers.push(header);
        }
        assert!(headers.contains(&"Content-Type: application/x-ndjson".to_owned()), "{headers:?}");
        assert_eq!(json(&line(&mut lines).await)["phase"], "ready", "as it is now, at once");

        // The same again says nothing: the next line is the last of a burst's, whatever was passed over.
        up.board.show(Snapshot::of(&state(Phase::Ready, Some("1.0.3")), false, false, 99));
        for done in 0..500 {
            let downloading = UpdaterState { bytes_done: Some(done), ..state(Phase::Downloading, Some("1.0.4")) };
            up.board.show(Snapshot::of(&downloading, false, false, done));
        }
        let last = loop {
            let said = json(&line(&mut lines).await);
            assert_eq!(said["phase"], "downloading");
            if said["downloaded_bytes"] == 499 {
                break said;
            }
        };
        assert_eq!(last["available_version"], "1.0.4");
        assert_eq!(line(&mut lines).await, "", "nothing moves: still there");
    });
}

#[test]
fn a_restart_is_answered_before_the_app_goes() {
    run(async {
        let up = up(Ok("1.0.3".into())).await;
        let (status, body) = up.ask(&up.request("POST", "/updater/restart")).await;
        assert_eq!((status, json(&body)), (200, serde_json::json!({ "ok": true, "version": "1.0.3" })));
        for _ in 0..200 {
            if up.desk.left.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(up.desk.left.load(Ordering::SeqCst));
        assert_eq!(up.desk.asked.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn a_refused_restart_says_why_and_the_app_stays() {
    run(async {
        let up = up(Err(SETTLING)).await;
        for why in [NOT_READY, UNDER_WAY, SETTLING, HELD, UNSUPPORTED, VERIFY_FAILED] {
            *up.desk.says.lock().unwrap() = Err(why);
            let (status, body) = up.ask(&up.request("POST", "/updater/restart")).await;
            assert_eq!((status, json(&body)), (409, serde_json::json!({ "ok": false, "code": why.code, "error": why.error })));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!up.desk.left.load(Ordering::SeqCst));
    });
}

/// A download, a restart to come and its cancel: what is asked beside each is
/// handed on, what is left out is the least of it, and none of them quits Pill.
#[test]
fn a_download_and_a_restart_to_come_are_asked_as_they_are_said() {
    run(async {
        let up = up(Ok("1.0.3".into())).await;
        let asked = [
            ("/updater/download", r#"{"auto_restart":true}"#, "download true"),
            ("/updater/download", "{}", "download false"),
            ("/updater/download", "", "download false"),
            ("/updater/schedule_restart", r#"{"delay_ms":30000,"auto":true}"#, "schedule 30000 true"),
            ("/updater/schedule_restart", r#"{"one_more":1}"#, "schedule 30000 false"),
            ("/updater/cancel_restart", r#"{"auto":true}"#, "cancel true"),
            ("/updater/cancel_restart", "", "cancel false"),
        ];
        for (path, body, heard) in asked {
            let (status, said) = up.ask(&up.post(path, body)).await;
            assert_eq!((status, json(&said)), (200, serde_json::json!({ "ok": true, "version": "1.0.3" })), "{path} {body}");
            assert_eq!(up.desk.heard.lock().unwrap().last().unwrap(), heard);
        }
        for body in ["no", "[1]", r#"{"auto_restart":"yes"}"#, r#"{"delay_ms":-1}"#] {
            assert_eq!(up.ask(&up.post("/updater/schedule_restart", body)).await.0, 400, "{body}");
        }
        assert_eq!(up.desk.heard.lock().unwrap().len(), asked.len(), "what cannot be read asks nothing");
        *up.desk.says.lock().unwrap() = Err(CALLED_OFF);
        let (status, said) = up.ask(&up.post("/updater/schedule_restart", r#"{"auto":true}"#)).await;
        assert_eq!((status, json(&said)["code"].clone()), (409, "put_off".into()));
        assert_eq!(up.desk.asked.load(Ordering::SeqCst), 0);
        assert!(!up.desk.left.load(Ordering::SeqCst), "none of them quits Pill");
    });
}

/// Called off, or too late: another word than one with nothing to restart into.
#[test]
fn a_cancel_that_comes_too_late_is_refused_as_busy() {
    for phase in [Phase::Ready, Phase::Restarting] {
        assert_eq!(called_off((state(phase, Some("1.0.3")), false)), Err(UNDER_WAY), "{phase:?}");
    }
    assert_eq!(called_off((state(Phase::Ready, Some("1.0.3")), true)).as_deref(), Ok("1.0.3"));
    assert_eq!(called_off((state(Phase::Idle, None), true)).as_deref(), Ok(""), "nothing to call off");
}

/// Whose restart it is moves nothing but that, and is told all the same.
#[test]
fn whose_restart_it_is_is_told_as_it_changes() {
    let board = Board::new(ready());
    let mut told = board.0.subscribe();
    let counting = |auto| Snapshot::of(&UpdaterState { restart_at: Some(30_007), restart_auto: auto, ..state(Phase::Ready, Some("1.0.3")) }, false, false, 7);
    board.show(counting(true));
    assert!(told.borrow_and_update().restart_auto);
    board.show(counting(false));
    assert!(told.has_changed().unwrap(), "a person took it over");
    assert!(!told.borrow_and_update().restart_auto);
}

/// The restart to come is told as it is set and as it goes, never as it ticks.
#[test]
fn a_restart_to_come_is_told_once() {
    let board = Board::new(ready());
    let mut told = board.0.subscribe();
    let counting = |now| Snapshot::of(&UpdaterState { restart_at: Some(30_007), ..state(Phase::Ready, Some("1.0.3")) }, false, false, now);
    board.show(counting(7));
    assert_eq!(told.borrow_and_update().restart_at, Some(30_007));
    board.show(counting(1_007));
    assert!(!told.has_changed().unwrap());
    board.show(ready());
    assert_eq!(told.borrow_and_update().restart_at, None);
}

#[test]
fn a_restart_can_go_only_from_a_ready_update_this_app_may_put_in() {
    let can = |phase, mode, unproven, held| Snapshot::of(&UpdaterState { install_mode: mode, ..state(phase, Some("1.0.3")) }, unproven, held, 0).can_restart;
    assert!(can(Phase::Ready, InstallMode::SelfUpdate, false, false));
    assert!(!can(Phase::Ready, InstallMode::SelfUpdate, true, false), "on probation");
    assert!(!can(Phase::Ready, InstallMode::SelfUpdate, false, true), "being moved");
    for mode in [InstallMode::ReadOnly, InstallMode::PackageManager] {
        assert!(!can(Phase::Ready, mode, false, false), "{mode:?}");
    }
    for phase in [Phase::Idle, Phase::Checking, Phase::Available, Phase::Downloading, Phase::Verifying, Phase::Restarting, Phase::Error] {
        assert!(!can(phase, InstallMode::SelfUpdate, false, false), "{phase:?}");
    }
    assert_eq!(ready().restarts_to(), Some("1.0.3"));
    assert_eq!(Snapshot::of(&state(Phase::Ready, Some("1.0.3")), true, false, 0).restarts_to(), None);
    let held = Snapshot::of(&state(Phase::Ready, Some("1.0.3")), false, true, 0);
    assert_eq!((held.restarts_to(), held.held_reason), (None, Some(BUSY)));
    // Had by hand where the app cannot put it in, or could not.
    assert_eq!(ready().manual_url, None);
    assert_eq!(Snapshot::of(&state(Phase::Error, None), false, false, 0).manual_url, Some(DOWNLOAD_PAGE));
}

#[test]
fn each_answer_of_the_updater_is_a_code_of_its_own() {
    let left = |phase, fault: Option<Fault>| Ok((UpdaterState { error_code: fault.map(Fault::code), ..state(phase, Some("1.0.3")) }, false));
    assert_eq!(outcome(Ok((state(Phase::Restarting, Some("1.0.3")), true))), Ok("1.0.3".into()));
    for (answer, why) in [
        (left(Phase::Idle, None), NOT_READY),
        (left(Phase::Available, None), NOT_READY),
        (left(Phase::Error, Some(Fault::Offline)), NOT_READY),
        (left(Phase::Error, Some(Fault::VerifyFailed)), VERIFY_FAILED),
        (left(Phase::Downloading, None), UNDER_WAY),
        (left(Phase::Verifying, None), UNDER_WAY),
        (left(Phase::Restarting, None), UNDER_WAY),
        (Err(UNPROVEN.to_owned()), SETTLING),
        (Err(BUSY.to_owned()), HELD),
        (Err(Fault::ReadOnly.code().to_owned()), UNSUPPORTED),
        (Err(Fault::PackageManager.code().to_owned()), UNSUPPORTED),
        (Err(PUT_OFF.to_owned()), CALLED_OFF),
        (Err("not done".to_owned()), NOT_READY),
    ] {
        assert_eq!(outcome(answer), Err(why));
    }
    for phase in [Phase::Downloading, Phase::Verifying, Phase::Ready] {
        assert_eq!(begun(Ok(state(phase, Some("1.0.3")))), Ok("1.0.3".into()), "{phase:?}");
    }
    let bad = UpdaterState { error_code: Some(Fault::VerifyFailed.code()), ..state(Phase::Error, Some("1.0.3")) };
    for (answer, why) in [
        (Ok(state(Phase::Idle, None)), NO_UPDATE),
        (Ok(state(Phase::Restarting, Some("1.0.3"))), UNDER_WAY),
        (Ok(bad), VERIFY_FAILED),
        (Err(BUSY.to_owned()), HELD),
        (Err(PUT_OFF.to_owned()), CALLED_OFF),
        (Err(Fault::ReadOnly.code().to_owned()), UNSUPPORTED),
    ] {
        assert_eq!(begun(answer), Err(why));
    }
}

#[test]
fn long_notes_are_cut_at_a_character() {
    let long = "é".repeat(NOTES_MOST);
    let said = Snapshot::of(&UpdaterState { notes: Some(long), ..state(Phase::Ready, Some("1.0.3")) }, false, false, 0).release_notes.unwrap();
    assert_eq!(said.len(), NOTES_MOST);
    assert_eq!(start_of("aé", 2), "a");
}
