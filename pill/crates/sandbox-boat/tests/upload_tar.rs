//! v1.7: `pill-sandbox-boat upload-tar`, against a stand-in boat.dev whose
//! sandbox is a folder here: the commands it is sent are run there, and the
//! files put to it are written there.
#![cfg(target_os = "linux")]

use base64::Engine;
use pill_sandbox_sdk::testing::{Fault, MockApi, Out, Plugin, Reply, Seen};
use pill_sandbox_sdk::util::{idempotency_key, sha256_hex};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KEY: &str = "boat_upload_test_5e4d3c2b";
/// What a signed address is known by: never to be printed.
const SIGNED: &str = "sig_0918273645";
/// Larger than what goes with its command.
const LARGE: usize = 3 * 1024 * 1024;

/// What the stand-in answers otherwise than it should, one each.
#[derive(Default)]
struct World {
    addresses: Vec<Reply>,
    puts: Vec<Reply>,
    /// How much of a file put to it, or of a command's stdin, arrives, if not
    /// all.
    keeps: Option<usize>,
}

struct Lab {
    /// The sandbox's `/home/user`.
    home: PathBuf,
    /// This machine's own files.
    here: PathBuf,
    mock: MockApi,
    plugin: Plugin,
    world: Arc<Mutex<World>>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
        let _ = std::fs::remove_dir_all(&self.here);
    }
}

fn answer(home: &str, world: &Mutex<World>, req: &Seen) -> Reply {
    match (req.method.as_str(), req.path()) {
        ("POST", "/sandboxes/sbx_1/files/upload-url") => {
            let mut world = world.lock().unwrap();
            if !world.addresses.is_empty() {
                return world.addresses.remove(0);
            }
            let path = req.body["path"].as_str().unwrap();
            assert!(path.starts_with("/home/user/"), "boat.dev takes files there or in /tmp: {path}");
            Reply::json(200, json!({ "ok": true, "type": "file.upload_url", "url": format!("http://{}/put{path}?sig={SIGNED}", req.header("host").unwrap()), "method": "PUT", "path": path }))
        }
        ("PUT", path) => {
            let mut world = world.lock().unwrap();
            if !world.puts.is_empty() {
                return world.puts.remove(0);
            }
            std::fs::write(path.strip_prefix("/put").unwrap().replace("/home/user", home), &req.raw_body[..world.keeps.unwrap_or(req.raw_body.len())]).unwrap();
            Reply::json(200, json!({ "ok": true }))
        }
        ("POST", "/sandboxes/sbx_1/commands") => {
            let line = req.body["command"].as_str().unwrap().replace("/home/user", home);
            // Options a sandbox may have set for its own use, which fail both.
            let mut child = Command::new("sh").args(["-c", &line]).env("TAR_OPTIONS", "--bogus").env("GZIP", "--bogus").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            let stdin = req.body["stdin"].as_str().unwrap_or("").as_bytes();
            let arrives = world.lock().unwrap().keeps.unwrap_or(stdin.len()).min(stdin.len());
            let _ = child.stdin.take().unwrap().write_all(&stdin[..arrives]);
            let out = child.wait_with_output().unwrap();
            Reply::json(200, json!({ "exitCode": out.status.code(), "stdout": String::from_utf8_lossy(&out.stdout), "stderr": String::from_utf8_lossy(&out.stderr) }))
        }
        ("GET", "/sandboxes") => Reply::json(200, json!({ "sandboxes": [], "pageInfo": { "hasMore": false } })),
        _ => Reply::error(404, "sandbox_not_found", "no such sandbox"),
    }
}

impl Lab {
    fn new() -> Lab {
        let made = |what: &str| {
            let dir = std::env::temp_dir().join(idempotency_key(what));
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };
        let (home, here, world) = (made("pill-boat-home-"), made("pill-boat-here-"), Arc::new(Mutex::new(World::default())));
        let (at, shared) = (home.to_str().unwrap().to_owned(), world.clone());
        let mock = MockApi::start(move |req| answer(&at, &shared, req));
        let plugin = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-boat"))
            .env("BOAT_API_URL", &mock.url)
            .env("PILL_SANDBOX_BOAT_POLL_MS", "10")
            .env("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "1000")
            .secret("BOAT_API_KEY", KEY)
            .never_print(SIGNED);
        Lab { home, here, mock, plugin, world }
    }

    fn work(&self) -> PathBuf {
        self.home.join("work")
    }

    fn file(&self, name: &str, data: &[u8]) -> String {
        let at = self.here.join(name);
        std::fs::write(&at, data).unwrap();
        at.to_str().unwrap().to_owned()
    }

    fn upload(&self, tar: &[u8], more: &[&str]) -> Out {
        let file = self.file("archive", tar);
        let mut args = vec!["upload-tar", "--", "sbx_1", "--dest", "/home/user/work", "--file", &file];
        args.extend(more);
        self.plugin.run(&args)
    }

    fn asked(&self) -> Vec<String> {
        let seen = self.mock.seen();
        seen.iter().map(|r| format!("{} {}", r.method, r.path().rsplit('/').next().unwrap_or("").split(".pill-upload").next().unwrap_or(""))).collect()
    }

    /// No archive is left in the sandbox.
    fn clean(&self) -> bool {
        std::fs::read_dir(&self.home).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".pill-upload"))
    }

    /// Nothing is in the work folder, if it is there at all.
    fn untouched(&self) -> bool {
        std::fs::read_dir(self.work()).map_or(true, |mut entries| entries.next().is_none())
    }
}

/// One entry of a tar archive.
fn entry(tar: &mut Vec<u8>, name: &str, kind: u8, target: &str, mode: u32, data: &[u8]) {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
    h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
    h[136..147].copy_from_slice(b"14000000000");
    h[156] = kind;
    h[157..157 + target.len()].copy_from_slice(target.as_bytes());
    h[257..265].copy_from_slice(b"ustar\x0000");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    tar.extend_from_slice(&h);
    tar.extend_from_slice(data);
    tar.resize(tar.len().next_multiple_of(512), 0);
}

/// Bytes gzip makes no smaller.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as u8
    })
    .take(len)
    .collect()
}

/// An archive with `len` bytes of noise, what `more` adds, and its end.
fn archive(len: usize, more: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut tar = Vec::new();
    entry(&mut tar, "src/", b'5', "", 0o755, b"");
    entry(&mut tar, "src/noise", b'0', "", 0o644, &noise(len));
    more(&mut tar);
    tar.resize(tar.len() + 1024, 0);
    tar
}

fn gz(tar: &[u8]) -> Vec<u8> {
    let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    to.write_all(tar).unwrap();
    to.finish().unwrap()
}

/// A gzipped archive that takes long to look through, for its size: `len`
/// bytes of noise, and then GiBs of padding, which gzip makes little of.
fn slow(len: usize) -> Vec<u8> {
    let mut tar = Vec::new();
    entry(&mut tar, "src/noise", b'0', "", 0o644, &noise(len));
    let mut sent = gz(&tar);
    let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    to.write_all(&vec![0; 1024 * 1024]).unwrap();
    let padding = to.finish().unwrap();
    let most = if len < LARGE { 1024 * 1024 } else { sent.len() + 4000 * padding.len() };
    while sent.len() + padding.len() <= most {
        sent.extend_from_slice(&padding);
    }
    sent
}

fn mode(at: &Path) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(at).unwrap().permissions()) & 0o777
}

#[test]
fn a_large_archive_is_put_as_it_is_and_unpacked_once() {
    for gzip in [true, false] {
        let lab = Lab::new();
        let tar = archive(LARGE, |tar| {
            entry(tar, "run.sh", b'0', "", 0o755, b"#!/bin/sh\n");
            entry(tar, "link", b'2', "src/noise", 0o777, b"");
        });
        let (sent, how) = if gzip { (gz(&tar), "gzip") } else { (tar, "none") };
        std::fs::create_dir_all(lab.work()).unwrap();
        std::fs::write(lab.work().join("run.sh"), "old").unwrap();
        std::fs::write(lab.work().join("kept"), "kept").unwrap();
        let out = lab.upload(&sent, &["--compression", how, "--sha256", &sha256_hex(&sent)]);
        assert_eq!((out.code, &out.json["bytes_uploaded"]), (0, &json!(sent.len())), "{} {}", out.stdout, out.stderr);
        assert_eq!(lab.asked(), ["POST upload-url", "PUT ", "POST commands"]);
        let put = &lab.mock.seen()[1];
        assert!(put.raw_body == sent && put.header("authorization").is_none());
        assert!(std::fs::read(lab.work().join("link")).unwrap() == noise(LARGE));
        assert_eq!((mode(&lab.work().join("run.sh")), mode(&lab.work().join("src/noise"))), (0o755, 0o644));
        assert_eq!(std::fs::read(lab.work().join("run.sh")).unwrap(), b"#!/bin/sh\n");
        assert_eq!(std::fs::read(lab.work().join("kept")).unwrap(), b"kept");
        assert!(lab.clean());
    }
}

#[test]
fn a_small_archive_goes_with_its_command() {
    let lab = Lab::new();
    let sent = gz(&archive(1000, |_| {}));
    let out = lab.upload(&sent, &["--compression", "gzip"]);
    assert_eq!((out.code, &out.json["bytes_uploaded"]), (0, &json!(sent.len())), "{} {}", out.stdout, out.stderr);
    assert_eq!(lab.asked(), ["POST commands"]);
    assert_eq!(std::fs::read(lab.work().join("src/noise")).unwrap(), noise(1000));
    assert!(lab.clean());
}

#[test]
fn an_archive_comes_on_stdin_too_and_a_daemon_takes_its_file() {
    let lab = Lab::new();
    let env = [("TMPDIR", lab.here.to_str().unwrap())];
    for len in [1000, LARGE] {
        let sent = archive(len, |_| {});
        let out = lab.plugin.run_with(&["upload-tar", "--dest", "/home/user/work/new/folder", "--", "sbx_1"], Some(&sent), &env);
        assert_eq!((out.code, &out.json["bytes_uploaded"]), (0, &json!(sent.len())), "{}", out.stdout);
        assert!(std::fs::read(lab.work().join("new/folder/src/noise")).unwrap() == noise(len));
        assert_eq!(std::fs::read_dir(&lab.here).unwrap().count(), 0, "its own copy is gone");
    }
    let sent = gz(&archive(LARGE, |_| {}));
    let file = lab.file("archive", &sent);
    let mut daemon = lab.plugin.daemon();
    let said = daemon.ask("upload_tar", json!({ "sandbox_id": "sbx_1", "dest": "/home/user/work", "compression": "gzip", "source_path": file }));
    assert_eq!((&said["ok"], &said["result"]["bytes_uploaded"]), (&json!(true), &json!(sent.len())), "{said}");
    assert!(std::fs::read(&file).unwrap() == sent && lab.clean(), "pill's own is left as it is");
}

#[test]
fn nothing_of_an_unsafe_archive_is_unpacked() {
    type More = fn(&mut Vec<u8>);
    let wrong: [(&str, More); 5] = [
        ("climbs", |tar| entry(tar, "../out", b'0', "", 0o644, b"x")),
        ("a full path", |tar| entry(tar, "/tmp/out", b'0', "", 0o644, b"x")),
        ("a link out", |tar| entry(tar, "link", b'2', "/etc", 0o777, b"")),
        ("through a link", |tar| {
            entry(tar, "link", b'2', "src", 0o777, b"");
            entry(tar, "link/x", b'0', "", 0o644, b"x");
        }),
        ("a FIFO", |tar| entry(tar, "pipe", b'6', "", 0o644, b"")),
    ];
    for (what, more) in wrong {
        for len in [10, LARGE] {
            let lab = Lab::new();
            let out = lab.upload(&gz(&archive(len, more)), &["--compression", "gzip"]);
            assert_eq!((out.code, out.error_code()), (1, Some("unsafe_archive")), "{what} {len}: {}", out.stdout);
            assert!(lab.untouched() && lab.clean(), "{what} {len}");
        }
    }
    // What is no archive is for the sandbox's own `tar` to say so.
    let lab = Lab::new();
    assert_eq!(lab.upload(b"no archive", &[]).error_code(), Some("unsafe_archive"));
    assert!(lab.mock.seen().is_empty());
}

#[test]
fn a_link_there_already_is_never_written_through() {
    for len in [10, LARGE] {
        let lab = Lab::new();
        std::fs::create_dir_all(lab.home.join("elsewhere")).unwrap();
        std::fs::create_dir_all(lab.work()).unwrap();
        std::os::unix::fs::symlink("../elsewhere", lab.work().join("src")).unwrap();
        let out = lab.upload(&archive(len, |_| {}), &[]);
        assert_eq!(out.error_code(), Some("unsafe_archive"), "{}", out.stdout);
        assert_eq!(std::fs::read_dir(lab.home.join("elsewhere")).unwrap().count(), 0);
        assert!(lab.clean());
        // One that nothing goes through is left, or replaced, as a file is.
        std::fs::remove_file(lab.work().join("src")).unwrap();
        for link in ["other", "run.sh"] {
            std::os::unix::fs::symlink("../elsewhere/out", lab.work().join(link)).unwrap();
        }
        let out = lab.upload(&archive(len, |tar| entry(tar, "run.sh", b'0', "", 0o755, b"new")), &[]);
        assert_eq!(out.code, 0, "{} {}", out.stdout, out.stderr);
        assert_eq!(std::fs::read(lab.work().join("run.sh")).unwrap(), b"new");
        assert!(std::fs::read(lab.work().join("src/noise")).unwrap() == noise(len));
        assert_eq!(std::fs::read_dir(lab.home.join("elsewhere")).unwrap().count(), 0);
        assert!(lab.clean());
    }
}

/// An address that does not work is no failure of the upload: `unsupported`
/// has pill send the same in pieces.
#[test]
fn an_address_that_does_not_work_leaves_it_to_the_pieces() {
    let given = |url: &str, method: &str| Reply::json(200, json!({ "url": url, "method": method }));
    let busy = || Reply::error(503, "service_unavailable", "later");
    let broken = || Reply::error(500, "internal_error", "no");
    let closed = || Reply::fault(Fault::Close);
    let none: [(&str, Vec<Reply>, Vec<Reply>); 15] = [
        ("no file.write", vec![Reply::error(403, "api_key_action_forbidden", "needs file.write")], vec![]),
        ("boat-only", vec![Reply::error(409, "inbound_closed", "boat-only")], vec![]),
        ("none here", vec![Reply::error(404, "not_found", "no such route")], vec![]),
        ("a path it refuses", vec![Reply::error(400, "invalid_path", "no")], vec![]),
        ("in the clear", vec![given(&format!("http://boat.example/x?sig={SIGNED}"), "PUT")], vec![]),
        ("to read", vec![given(&format!("https://boat.example/x?sig={SIGNED}"), "GET")], vec![]),
        ("none said", vec![Reply::json(200, json!({}))], vec![]),
        ("a server error", vec![broken()], vec![]),
        ("busy each time", vec![busy(), busy(), busy()], vec![]),
        ("no answer each time", vec![closed(), closed(), closed()], vec![]),
        ("refused there", vec![], vec![Reply::error(403, "forbidden", SIGNED)]),
        ("gone there", vec![], vec![Reply::error(404, "not_found", "no")]),
        ("a server error there", vec![], vec![broken()]),
        ("never taken", vec![], vec![busy(), closed()]),
        ("taken, and not there", vec![], vec![Reply::json(200, json!({ "ok": true }))]),
    ];
    let sent = gz(&archive(LARGE, |_| {}));
    for (what, addresses, puts) in none {
        let lab = Lab::new();
        *lab.world.lock().unwrap() = World { addresses, puts, keeps: None };
        let out = lab.upload(&sent, &["--compression", "gzip"]);
        assert_eq!((out.code, out.error_code()), (3, Some("unsupported")), "{what}: {}", out.stdout);
        assert!(out.stderr.starts_with("warning: sandbox sbx_1 takes no archive whole"), "{what}: {}", out.stderr);
        assert!(lab.untouched() && lab.clean(), "{what}");
        let world = lab.world.lock().unwrap();
        assert!(world.addresses.is_empty() && world.puts.is_empty(), "{what}: asked as often as it may pass");
    }
}

/// An archive put but not to be read there, as one of another user: no
/// failure of the network, which would have it sent whole again.
#[test]
fn an_archive_put_that_cannot_be_read_is_sent_in_pieces() {
    let lab = Lab::new();
    let sent = gz(&archive(LARGE, |_| {}));
    // Cut short there, though the address took all of it.
    lab.world.lock().unwrap().keeps = Some(sent.len() - 1);
    let out = lab.upload(&sent, &["--compression", "gzip"]);
    assert_eq!((out.code, out.error_code()), (3, Some("unsupported")), "{}", out.stdout);
    assert_eq!(lab.asked()[..3], ["POST upload-url", "PUT ", "POST commands"]);
    assert_eq!(lab.asked().iter().filter(|asked| *asked == "PUT ").count(), 1);
    assert!(lab.untouched() && lab.clean());
    // Cut short on its way with its command, it is sent again as it was.
    lab.world.lock().unwrap().keeps = Some(100);
    let out = lab.upload(&archive(10, |_| {}), &[]);
    assert_eq!((out.code, out.error_code()), (1, Some("network")), "{}", out.stdout);
    assert!(lab.untouched() && lab.clean());
}

#[test]
fn what_passes_is_asked_again_and_what_exec_would_meet_is_said() {
    let busy = || Reply::error(503, "service_unavailable", "later");
    let sent = gz(&archive(LARGE, |_| {}));
    let lab = Lab::new();
    let not_ready = Reply::error(409, "sandbox_not_ready", "Sandbox sbx_1 is not ready (state: starting)");
    *lab.world.lock().unwrap() = World { addresses: vec![not_ready, busy()], puts: vec![busy()], keeps: None };
    let out = lab.upload(&sent, &["--compression", "gzip"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(lab.asked(), ["POST upload-url", "POST upload-url", "POST upload-url", "PUT ", "POST upload-url", "PUT ", "POST commands"]);
    for (status, code, says) in [(401, "unauthorized", "unauthorized"), (404, "sandbox_not_found", "not_found"), (429, "rate_limited", "rate_limited")] {
        lab.world.lock().unwrap().addresses = vec![Reply::error(status, code, "no")];
        assert_eq!(lab.upload(&sent, &["--compression", "gzip"]).error_code(), Some(says));
    }
}

#[test]
fn an_archive_that_is_another_or_does_not_fit_is_said() {
    let lab = Lab::new();
    for len in [10, LARGE] {
        let out = lab.upload(&archive(len, |_| {}), &["--sha256", &"0".repeat(64)]);
        assert_eq!(out.error_code(), Some("invalid_input"), "{}", out.stdout);
        assert!(lab.untouched() && lab.clean());
        // One that never left is not removed there either.
        assert_eq!(lab.mock.seen().is_empty(), len < LARGE, "{:?}", lab.asked());
    }
    // A folder that is not empty is where a file is to go.
    std::fs::create_dir_all(lab.work().join("src/noise/in")).unwrap();
    let out = lab.upload(&archive(LARGE, |_| {}), &[]);
    assert_eq!(out.error_code(), Some("unpack_failed"), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("src/noise"), "{}", out.stdout);
    assert!(lab.clean());
}

#[test]
fn it_answers_in_its_time_and_as_it_is_cancelled() {
    let lab = Lab::new();
    let hangs = || Reply::fault(Fault::Stall(Duration::from_secs(40)));
    lab.world.lock().unwrap().puts = vec![hangs(), hangs()];
    let file = lab.file("archive", &archive(LARGE, |_| {}));
    let asked = json!({ "sandbox_id": "sbx_1", "dest": "/home/user/work", "source_path": file });
    let mut daemon = lab.plugin.daemon();
    let since = Instant::now();
    let id = daemon.send("upload_tar", asked.clone(), 6_000);
    let said: Value = daemon.answer(id);
    assert_eq!(said["error"]["code"], "timeout", "{said}");
    assert!(since.elapsed() < Duration::from_secs(6), "{:?}", since.elapsed());
    // So is an address not given in that time, though asked for the last time.
    let busy = || Reply::error(503, "service_unavailable", "later");
    lab.world.lock().unwrap().addresses = vec![busy(), busy(), hangs()];
    let id = daemon.send("upload_tar", asked.clone(), 4_000);
    assert_eq!(daemon.answer(id)["error"]["code"], "timeout");
    let id = daemon.send("upload_tar", asked, 60_000);
    while lab.mock.seen().iter().filter(|r| r.method == "PUT").count() < 2 {
        assert!(since.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    daemon.cancel(id);
    assert_eq!(daemon.answer(id)["error"]["code"], "cancelled");
    assert!(since.elapsed() < Duration::from_secs(40));
    assert!(lab.untouched() && lab.clean());
    // Each is dropped there, should it have arrived after all.
    let dropped = lab.mock.seen().iter().filter(|r| r.body["command"].as_str().is_some_and(|line| line.contains("rm -f /home/user/.pill-upload-"))).count();
    assert_eq!(dropped, 2);
}

/// Looking an archive through takes none of the time that is not there, be it
/// on its way or not yet.
#[test]
fn a_look_through_ends_in_its_time_and_as_it_is_cancelled() {
    for len in [10, LARGE] {
        let lab = Lab::new();
        let sent = slow(len);
        assert_eq!(sent.len() <= 1024 * 1024, len < LARGE);
        let file = lab.file("archive", &sent);
        let asked = json!({ "sandbox_id": "sbx_1", "dest": "/home/user/work", "compression": "gzip", "source_path": file });
        let mut daemon = lab.plugin.daemon();
        let since = Instant::now();
        let id = daemon.send("upload_tar", asked.clone(), 4_000);
        let said = daemon.answer(id);
        assert_eq!(said["error"]["code"], "timeout", "{len}: {said}");
        assert!(since.elapsed() < Duration::from_secs(4), "{len}: {:?}", since.elapsed());
        let puts = || lab.mock.seen().iter().filter(|r| r.method == "PUT").count();
        let before = puts();
        let id = daemon.send("upload_tar", asked, 60_000);
        let since = Instant::now();
        std::thread::sleep(Duration::from_millis(300));
        while len == LARGE && puts() == before {
            assert!(since.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        daemon.cancel(id);
        let since = Instant::now();
        let said = daemon.answer(id);
        assert_eq!(said["error"]["code"], "cancelled", "{len}: {said}");
        assert!(since.elapsed() < Duration::from_secs(4), "{len}: {:?}", since.elapsed());
        assert!(lab.untouched() && lab.clean(), "{len}");
        // Nothing was sent of a small one, so nothing is removed.
        assert!(len == LARGE || !lab.asked().contains(&"POST commands".to_owned()), "{:?}", lab.asked());
    }
}

#[test]
fn no_address_is_waited_for_once_the_archive_is_found_unsafe() {
    let lab = Lab::new();
    lab.mock.always(Reply::error(409, "sandbox_not_ready", "Sandbox sbx_1 is not ready (state: starting)"));
    let file = lab.file("archive", &gz(&archive(LARGE, |tar| entry(tar, "../out", b'0', "", 0o644, b"x"))));
    let since = Instant::now();
    let args = ["upload-tar", "--", "sbx_1", "--dest", "/home/user/work", "--compression", "gzip", "--file", &file];
    let out = lab.plugin.run_with(&args, None, &[("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "40000")]);
    assert_eq!(out.error_code(), Some("unsafe_archive"), "{}", out.stdout);
    assert!(since.elapsed() < Duration::from_secs(20), "{:?}", since.elapsed());
    assert!(lab.asked().iter().all(|asked| asked == "POST upload-url"), "{:?}", lab.asked());
}

#[test]
fn a_small_one_s_base64_is_its_stdin() {
    let lab = Lab::new();
    let sent = archive(10, |_| {});
    assert_eq!(lab.upload(&sent, &[]).code, 0);
    assert_eq!(lab.mock.seen()[0].body["stdin"], base64::engine::general_purpose::STANDARD.encode(&sent));
}
