//! v1.7: `pill-sandbox-boat upload-tar`, against a stand-in boat.dev whose
//! sandbox is a folder here: the commands it is sent are run there, and the
//! files put to it are written there.
#![cfg(target_os = "linux")]

use base64::Engine;
use pill_sandbox_sdk::testing::{Fault, MockApi, Out, Plugin, Reply, Seen};
use pill_sandbox_sdk::util::{idempotency_key, sha256_hex};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KEY: &str = "boat_upload_test_5e4d3c2b";
/// Larger than what goes with its command.
const LARGE: usize = 3 * 1024 * 1024;
/// Larger than two parts.
const PARTS: usize = 9 * 1024 * 1024;

/// What the stand-in answers otherwise than it should, one each.
#[derive(Default)]
struct World {
    puts: Vec<Reply>,
    /// How much of a file put to it, or of a command's stdin, arrives, if not
    /// all.
    keeps: Option<usize>,
    /// How long a file put to it takes to be written once all of it is here,
    /// its sender gone or not. Any of `puts` then waits for a second file.
    lands: Option<Duration>,
    /// How long the last of `puts` takes to be said.
    last: Duration,
    /// How many files it was put, and how many of them it wrote.
    came: usize,
    landed: usize,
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

/// The bytes of a part put to it.
fn part(req: &Seen) -> Vec<u8> {
    assert_eq!(req.body["encoding"], "base64");
    base64::engine::general_purpose::STANDARD.decode(req.body["content"].as_str().unwrap()).unwrap()
}

fn answer(home: &str, world: &Mutex<World>, req: &Seen) -> Reply {
    match (req.method.as_str(), req.path()) {
        // What a `boat-only` sandbox takes none of.
        ("POST", "/sandboxes/sbx_1/files/upload-url") => Reply::error(403, "inbound_closed", "inbound is boat-only"),
        ("PUT", "/sandboxes/sbx_1/files") => {
            let (said, keeps, lands, last) = {
                let mut world = world.lock().unwrap();
                world.came += 1;
                let said = (!world.puts.is_empty()).then(|| world.puts.remove(0));
                let last = if world.puts.is_empty() { world.last } else { Duration::ZERO };
                (said, world.keeps, world.lands, last)
            };
            if let Some(said) = said {
                let since = Instant::now();
                while lands.is_some() && world.lock().unwrap().came < 2 && since.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                std::thread::sleep(last);
                return said;
            }
            std::thread::sleep(lands.unwrap_or_default());
            let path = req.body["path"].as_str().unwrap();
            assert!(path.starts_with("/home/user/"), "boat.dev takes files there or in /tmp: {path}");
            let data = part(req);
            if data.len() > 5 * 1024 * 1024 {
                return Reply::error(413, "file_too_large", "5 MiB at most");
            }
            std::fs::write(path.replace("/home/user", home), &data[..keeps.unwrap_or(data.len()).min(data.len())]).unwrap();
            world.lock().unwrap().landed += 1;
            Reply::json(200, json!({ "success": true, "type": "file.written", "path": path, "encoding": "base64", "size": data.len() }))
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
            .secret("BOAT_API_KEY", KEY);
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
        seen.iter().map(|r| format!("{} {}", r.method, r.path().rsplit('/').next().unwrap_or(""))).collect()
    }

    /// What each part was put as: `<part>.<try>`.
    fn tries(&self) -> Vec<String> {
        let seen = self.mock.seen();
        seen.iter().filter(|r| r.method == "PUT").map(|r| r.body["path"].as_str().unwrap().rsplitn(3, '.').take(2).collect::<Vec<_>>()).map(|end| format!("{}.{}", end[1], end[0])).collect()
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

/// The values of a note, by their names.
fn values(line: &str) -> HashMap<&str, &str> {
    line.split(' ').filter_map(|word| word.split_once('=')).collect()
}

/// What an upload said of itself: the parts sent again, in the order they
/// were, and the one line that sums it up, which is the last of them.
fn notes(stderr: &str) -> (Vec<HashMap<&str, &str>>, HashMap<&str, &str>) {
    let mut all: Vec<_> = stderr.lines().filter(|line| line.starts_with("upload_tar ")).map(values).collect();
    let sum = all.pop().unwrap_or_else(|| panic!("nothing said: {stderr}"));
    assert!(sum.contains_key("outcome") && all.iter().all(|note| note.contains_key("part")), "{stderr}");
    (all, sum)
}

fn number(of: &HashMap<&str, &str>, name: &str) -> u64 {
    of[name].parse().unwrap_or_else(|_| panic!("{name}: {of:?}"))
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
        assert_eq!(lab.asked(), ["PUT files", "POST commands"]);
        assert!(part(&lab.mock.seen()[0]) == sent);
        assert!(std::fs::read(lab.work().join("link")).unwrap() == noise(LARGE));
        assert_eq!((mode(&lab.work().join("run.sh")), mode(&lab.work().join("src/noise"))), (0o755, 0o644));
        assert_eq!(std::fs::read(lab.work().join("run.sh")).unwrap(), b"#!/bin/sh\n");
        assert_eq!(std::fs::read(lab.work().join("kept")).unwrap(), b"kept");
        assert!(lab.clean());
    }
}

/// The parts come in any order, and some are sent again: what is unpacked is
/// the archive, and no name is put to twice.
#[test]
fn a_larger_one_goes_in_parts_and_is_whole_there() {
    let lab = Lab::new();
    lab.world.lock().unwrap().puts = vec![Reply::error(503, "service_unavailable", "later"), Reply::fault(Fault::Close)];
    let sent = archive(PARTS, |tar| entry(tar, "run.sh", b'0', "", 0o755, b"#!/bin/sh\n"));
    let out = lab.upload(&sent, &["--sha256", &sha256_hex(&sent)]);
    assert_eq!((out.code, &out.json["bytes_uploaded"]), (0, &json!(sent.len())), "{} {}", out.stdout, out.stderr);
    assert_eq!(lab.asked(), ["PUT files", "PUT files", "PUT files", "PUT files", "PUT files", "POST commands"]);
    let seen = lab.mock.seen();
    let names: std::collections::BTreeSet<&str> = seen.iter().filter_map(|r| r.body["path"].as_str()).collect();
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(std::fs::read(lab.work().join("src/noise")).unwrap() == noise(PARTS));
    assert_eq!((mode(&lab.work().join("run.sh")), mode(&lab.work().join("src/noise"))), (0o755, 0o644));
    assert!(lab.clean());
}

/// Parts on their way are not waited for once one is refused, or the archive
/// is found unsafe.
#[test]
fn a_part_that_is_refused_lets_go_of_the_others() {
    let hangs = || Reply::fault(Fault::Stall(Duration::from_secs(40)));
    let refused = Reply::error(403, "api_key_action_forbidden", "needs file.write");
    type More = fn(&mut Vec<u8>);
    let cases: [(Reply, More, &str); 2] = [(refused, |_| {}, "unsupported"), (hangs(), |tar| entry(tar, "../out", b'0', "", 0o644, b"x"), "unsafe_archive")];
    for (first, more, says) in cases {
        let lab = Lab::new();
        lab.world.lock().unwrap().puts = vec![first, hangs(), hangs()];
        let since = Instant::now();
        let out = lab.upload(&archive(PARTS, more), &[]);
        assert_eq!(out.error_code(), Some(says), "{}", out.stdout);
        assert!(since.elapsed() < Duration::from_secs(20), "{:?}", since.elapsed());
        assert_eq!(out.stderr.matches("takes no archive whole").count(), usize::from(says == "unsupported"), "{}", out.stderr);
        assert!(lab.untouched() && lab.clean());
    }
}

/// A part that waits to be sent again is not, once another is refused or the
/// archive is found unsafe, and that is said without waiting for its turn.
#[test]
fn a_part_that_waits_is_not_sent_again_once_it_is_over() {
    let not_ready = || Reply::error(409, "sandbox_not_ready", "Sandbox sbx_1 is not ready (state: starting)");
    let busy = || Reply::error(503, "service_unavailable", "later");
    let refused = || Reply::error(403, "api_key_action_forbidden", "needs file.write");
    type More = fn(&mut Vec<u8>);
    let climbs: More = |tar| entry(tar, "../out", b'0', "", 0o644, b"x");
    let cases: [(Vec<Reply>, More, &str); 3] =
        [(vec![not_ready(), refused()], |_| {}, "unsupported"), (vec![busy(), refused()], |_| {}, "unsupported"), (vec![not_ready(), not_ready(), not_ready()], climbs, "unsafe_archive")];
    for (puts, more, says) in cases {
        let lab = Lab::new();
        // The refusal comes as the other part waits already.
        let lands = (says == "unsupported").then(|| Duration::from_millis(1));
        *lab.world.lock().unwrap() = World { puts, lands, last: Duration::from_millis(300), ..World::default() };
        let file = lab.file("archive", &archive(PARTS, more));
        let since = Instant::now();
        let out = lab.plugin.run_with(&["upload-tar", "--dest", "/home/user/work", "--file", &file, "--", "sbx_1"], None, &[("PILL_SANDBOX_BOAT_POLL_MS", "15000"), ("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "60000")]);
        assert_eq!(out.error_code(), Some(says), "{}", out.stdout);
        assert!(since.elapsed() < Duration::from_secs(15), "{says}: {:?}", since.elapsed());
        assert!(lab.tries().iter().all(|name| name.ends_with(".0")), "{says}: {:?}", lab.tries());
        assert!(lab.untouched() && lab.clean());
    }
}

/// A part that took all its time is not sent again, be it in one try or in
/// more: what is left of the call's is for the pieces.
#[test]
fn a_part_that_takes_too_long_is_not_sent_again() {
    let hangs = |ms| Reply::fault(Fault::Stall(Duration::from_millis(ms)));
    for (puts, tries) in [(vec![hangs(40_000)], 1), (vec![hangs(1_000), hangs(40_000)], 2)] {
        let lab = Lab::new();
        lab.world.lock().unwrap().puts = puts;
        let file = lab.file("archive", &archive(LARGE, |_| {}));
        let since = Instant::now();
        let out = lab.plugin.run_with(&["upload-tar", "--dest", "/home/user/work", "--file", &file, "--", "sbx_1"], None, &[("PILL_SANDBOX_BOAT_PART_WAIT_MS", "2000")]);
        assert_eq!((out.code, out.error_code()), (3, Some("unsupported")), "{}", out.stdout);
        assert!(out.stderr.contains("no answer within"), "{}", out.stderr);
        assert_eq!(lab.tries().len(), tries, "{:?}", lab.tries());
        assert!(since.elapsed() < Duration::from_secs(20), "{:?}", since.elapsed());
        assert!(lab.untouched() && lab.clean());
    }
}

/// The wait before a part is sent again never goes past the call's time.
#[test]
fn a_part_is_not_waited_for_past_the_call_s_time() {
    // Of its 4 and 6 s, 3 are kept to answer in.
    for (time_s, tries) in [(4, 1), (6, 2)] {
        let lab = Lab::new();
        lab.mock.always(Reply::error(409, "sandbox_not_ready", "Sandbox sbx_1 is not ready (state: starting)"));
        let file = lab.file("archive", &archive(LARGE, |_| {}));
        let since = Instant::now();
        let time = time_s.to_string();
        let env = [("PILL_SANDBOX_TIMEOUT_S", time.as_str()), ("PILL_SANDBOX_BOAT_POLL_MS", "2000"), ("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "30000")];
        let out = lab.plugin.run_with(&["upload-tar", "--dest", "/home/user/work", "--file", &file, "--", "sbx_1"], None, &env);
        assert_eq!(out.error_code(), Some("timeout"), "{}", out.stdout);
        assert!(out.stdout.contains("no time was left to send a part"), "{}", out.stdout);
        assert_eq!(lab.tries().len(), tries, "{:?}", lab.tries());
        assert!(since.elapsed() < Duration::from_millis(time_s * 1000 - 2100), "{:?}", since.elapsed());
    }
}

/// An archive that is another once it was looked through is not unpacked.
#[test]
fn an_archive_that_changes_on_its_way_is_not_unpacked() {
    let lab = Lab::new();
    lab.world.lock().unwrap().lands = Some(Duration::from_secs(4));
    // A fifth part, read once one of the first four is there.
    let sent = archive(18 * 1024 * 1024, |_| {});
    let file = lab.file("archive", &sent);
    std::thread::scope(|scope| {
        let runs = scope.spawn(|| lab.plugin.run(&["upload-tar", "--dest", "/home/user/work", "--file", &file, "--", "sbx_1"]));
        let since = Instant::now();
        while lab.world.lock().unwrap().came < 4 {
            assert!(since.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        // Looked through to its end by now.
        std::thread::sleep(Duration::from_secs(2));
        let to = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
        std::os::unix::fs::FileExt::write_all_at(&to, b"another", 17 * 1024 * 1024).unwrap();
        let out = runs.join().unwrap();
        assert_eq!(out.error_code(), Some("internal"), "{} {}", out.stdout, out.stderr);
        assert!(out.stdout.contains("the archive changed"), "{}", out.stdout);
    });
    assert!(lab.untouched() && lab.clean());
}

/// boat.dev writes a part it has in full, though nobody waits for its answer
/// any more: it is removed too.
#[test]
fn a_part_that_lands_after_another_was_refused_is_not_left_there() {
    let lab = Lab::new();
    let refused = Reply::error(403, "api_key_action_forbidden", "needs file.write");
    *lab.world.lock().unwrap() = World { puts: vec![refused], lands: Some(Duration::from_secs(1)), ..World::default() };
    let out = lab.upload(&archive(PARTS, |_| {}), &[]);
    assert_eq!(out.error_code(), Some("unsupported"), "{}", out.stdout);
    let since = Instant::now();
    let written = || {
        let world = lab.world.lock().unwrap();
        world.came >= 2 && world.landed == world.came - 1
    };
    while !written() {
        assert!(since.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(lab.untouched() && lab.clean(), "{:?}", lab.asked());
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

/// Parts that are not taken are no failure of the upload: `unsupported` has
/// pill send the same in pieces.
#[test]
fn parts_that_are_not_taken_leave_it_to_the_pieces() {
    let busy = || Reply::error(503, "service_unavailable", "later");
    let closed = || Reply::fault(Fault::Close);
    let none: [(&str, Vec<Reply>); 9] = [
        ("no file.write", vec![Reply::error(403, "api_key_action_forbidden", "needs file.write")]),
        ("closed to files too", vec![Reply::error(409, "inbound_closed", "boat-only")]),
        ("none here", vec![Reply::error(404, "not_found", "no such route")]),
        ("a path it refuses", vec![Reply::error(400, "invalid_path", "no")]),
        ("too large for it", vec![Reply::error(413, "file_too_large", "no")]),
        ("a server error", vec![Reply::error(500, "internal_error", "no")]),
        ("busy each time", vec![busy(), busy(), busy()]),
        ("no answer each time", vec![closed(), closed(), closed()]),
        ("taken, and not there", vec![Reply::json(200, json!({ "success": true }))]),
    ];
    let sent = gz(&archive(LARGE, |_| {}));
    for (what, puts) in none {
        let lab = Lab::new();
        lab.world.lock().unwrap().puts = puts;
        let out = lab.upload(&sent, &["--compression", "gzip"]);
        assert_eq!((out.code, out.error_code()), (3, Some("unsupported")), "{what}: {}", out.stdout);
        assert!(out.stderr.lines().any(|line| line.starts_with("warning: sandbox sbx_1 takes no archive whole")), "{what}: {}", out.stderr);
        assert!(lab.untouched() && lab.clean(), "{what}");
        assert!(lab.world.lock().unwrap().puts.is_empty(), "{what}: asked as often as it may pass");
    }
}

/// An archive put but not to be read there, as one of another user: no
/// failure of the network, which would have it sent whole again.
#[test]
fn an_archive_put_that_cannot_be_read_is_sent_in_pieces() {
    let lab = Lab::new();
    let sent = gz(&archive(LARGE, |_| {}));
    // Cut short there, though boat.dev took all of it.
    lab.world.lock().unwrap().keeps = Some(sent.len() - 1);
    let out = lab.upload(&sent, &["--compression", "gzip"]);
    assert_eq!((out.code, out.error_code()), (3, Some("unsupported")), "{}", out.stdout);
    assert_eq!(lab.asked()[..2], ["PUT files", "POST commands"]);
    assert_eq!(lab.asked().iter().filter(|asked| *asked == "PUT files").count(), 1);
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
    *lab.world.lock().unwrap() = World { puts: vec![not_ready, busy(), Reply::error(429, "rate_limited", "later")], ..World::default() };
    let out = lab.upload(&sent, &["--compression", "gzip"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(lab.asked(), ["PUT files", "PUT files", "PUT files", "PUT files", "POST commands"]);
    for (status, code, says, times) in [(401, "unauthorized", "unauthorized", 1), (404, "sandbox_not_found", "not_found", 1), (429, "rate_limited", "rate_limited", 3)] {
        lab.world.lock().unwrap().puts = vec![Reply::error(status, code, "no"); times];
        assert_eq!(lab.upload(&sent, &["--compression", "gzip"]).error_code(), Some(says));
        assert!(lab.world.lock().unwrap().puts.is_empty(), "{code}");
    }
}

/// An upload in parts that all landed at once is one line, and a small one's
/// none.
#[test]
fn an_upload_in_parts_is_summed_up_in_one_line() {
    let lab = Lab::new();
    lab.world.lock().unwrap().lands = Some(Duration::from_millis(50));
    let sent = archive(PARTS, |_| {});
    let out = lab.upload(&sent, &[]);
    assert_eq!((out.code, out.stderr.lines().count()), (0, 1), "{} {}", out.stdout, out.stderr);
    let (again, sum) = notes(&out.stderr);
    assert!(again.is_empty());
    let bytes = sent.len().to_string();
    for (name, value) in [("sandbox", "sbx_1"), ("outcome", "ok"), ("bytes", &bytes), ("parts", "3"), ("lanes", "3"), ("retries", "0"), ("retry_ms", "0")] {
        assert_eq!(sum[name], value, "{name}: {}", out.stderr);
    }
    for name in ["retry_409", "retry_423", "retry_425", "retry_429", "retry_transient"] {
        assert_eq!(sum[name], "0", "{name}: {}", out.stderr);
    }
    let ms = |name| number(&sum, name);
    assert!(50 <= ms("part_p50_ms") && ms("part_p50_ms") <= ms("part_max_ms") && ms("part_max_ms") <= ms("put_ms"), "{}", out.stderr);
    assert!(ms("put_ms") + ms("unpack_ms") <= ms("total_ms"), "{}", out.stderr);
    let out = lab.upload(&archive(10, |_| {}), &[]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

/// Each part sent again is said as it is, with why and for how long, and
/// counted by why; neither what boat.dev says besides nor anything sent is.
#[test]
fn a_part_sent_again_is_said_and_counted() {
    let lab = Lab::new();
    let chatty = |status, code: &str| Reply::error(status, code, "told-in-confidence");
    let slow = Reply::fault(Fault::Stall(Duration::from_millis(300)));
    lab.world.lock().unwrap().puts = vec![chatty(409, "sandbox_not_ready"), chatty(423, "locked"), chatty(425, "too early\nupload_tar outcome=ok"), chatty(429, "rate_limited"), slow];
    // A single part, so that they come in this order.
    let file = lab.file("archive", &archive(LARGE, |_| {}));
    let out = lab.plugin.run(&["upload-tar", "--dest", "/home/user/work", "--file", &file, "--", "sbx_1"]);
    assert_eq!(out.code, 0, "{} {}", out.stdout, out.stderr);
    let (again, sum) = notes(&out.stderr);
    let why: Vec<_> = again.iter().map(|note| (note["part"], note["retry"], note["status"], note["code"], note["backoff_ms"])).collect();
    let wanted = [("0", "1", "409", "sandbox_not_ready", "10"), ("0", "2", "423", "locked", "10"), ("0", "3", "425", "tooearlyupload_taroutcomeok", "10"), ("0", "4", "429", "rate_limited", "10"), ("0", "5", "-", "network", "10")];
    assert_eq!(why, wanted, "{}", out.stderr);
    assert!(number(&again[4], "tried_ms") >= 250, "{}", out.stderr);
    for (name, value) in [("outcome", "ok"), ("parts", "1"), ("lanes", "1"), ("retries", "5"), ("retry_409", "1"), ("retry_423", "1"), ("retry_425", "1"), ("retry_429", "1"), ("retry_transient", "1")] {
        assert_eq!(sum[name], value, "{name}: {}", out.stderr);
    }
    // What the retries took is in the part's own time.
    assert!(number(&sum, "retry_ms") >= 300 && number(&sum, "part_max_ms") >= number(&sum, "retry_ms"), "{}", out.stderr);
    assert!(!out.stderr.contains("told-in-confidence") && !out.stderr.contains(".pill-upload") && !out.stderr.contains(&file), "{}", out.stderr);
}

/// A sandbox that is long not ready has every retry counted, and only the
/// first of them said; an upload that fails is summed up too.
#[test]
fn retries_without_end_are_counted_and_not_all_said() {
    let lab = Lab::new();
    lab.mock.always(Reply::error(409, "sandbox_not_ready", "Sandbox sbx_1 is not ready (state: starting)"));
    let out = lab.upload(&archive(PARTS, |_| {}), &[]);
    assert_ne!(out.code, 0, "{}", out.stdout);
    let (again, sum) = notes(&out.stderr);
    assert_eq!((again.len(), sum["outcome"]), (6, out.error_code().unwrap()), "{}", out.stderr);
    assert!(number(&sum, "retries") > 6 && sum["retries"] == sum["retry_409"], "{}", out.stderr);
    assert_eq!((sum["part_p50_ms"], sum["part_max_ms"], sum["unpack_ms"]), ("-", "-", "-"), "{}", out.stderr);
}

/// A daemon's requests share one stderr: each upload is a line of its own there.
#[test]
fn a_daemon_says_each_upload_by_itself() {
    let lab = Lab::new();
    lab.world.lock().unwrap().puts = vec![Reply::error(503, "service_unavailable", "later")];
    let file = lab.file("archive", &archive(LARGE, |_| {}));
    let mut daemon = lab.plugin.daemon();
    for _ in 0..2 {
        let said = daemon.ask("upload_tar", json!({ "sandbox_id": "sbx_1", "dest": "/home/user/work", "source_path": file }));
        assert_eq!(said["ok"], true, "{said}");
    }
    let (_, _, stderr) = daemon.close();
    let said: Vec<_> = stderr.lines().filter(|line| line.starts_with("upload_tar ")).map(values).collect();
    assert_eq!(said.len(), 3, "{stderr}");
    assert_eq!((said[0]["status"], said[0]["code"]), ("503", "service_unavailable"), "{stderr}");
    assert_eq!((said[1]["outcome"], said[1]["retry_transient"], said[2]["retries"]), ("ok", "1", "0"), "{stderr}");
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
    lab.world.lock().unwrap().puts = vec![hangs()];
    let file = lab.file("archive", &archive(LARGE, |_| {}));
    let asked = json!({ "sandbox_id": "sbx_1", "dest": "/home/user/work", "source_path": file });
    let mut daemon = lab.plugin.daemon();
    let since = Instant::now();
    let id = daemon.send("upload_tar", asked.clone(), 6_000);
    let said: Value = daemon.answer(id);
    assert_eq!(said["error"]["code"], "timeout", "{said}");
    assert!(since.elapsed() < Duration::from_secs(6), "{:?}", since.elapsed());
    // So is a part not taken in that time, though sent for the last time.
    let busy = || Reply::error(503, "service_unavailable", "later");
    lab.world.lock().unwrap().puts = vec![busy(), busy(), hangs()];
    let id = daemon.send("upload_tar", asked.clone(), 4_000);
    assert_eq!(daemon.answer(id)["error"]["code"], "timeout");
    lab.world.lock().unwrap().puts = vec![hangs()];
    let id = daemon.send("upload_tar", asked, 60_000);
    while lab.mock.seen().iter().filter(|r| r.method == "PUT").count() < 5 {
        assert!(since.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    daemon.cancel(id);
    assert_eq!(daemon.answer(id)["error"]["code"], "cancelled");
    assert!(since.elapsed() < Duration::from_secs(40));
    assert!(lab.untouched() && lab.clean());
    // Each is dropped there, should it have arrived after all.
    let dropped = lab.mock.seen().iter().filter(|r| r.body["command"].as_str().is_some_and(|line| line.contains(r#"rm -f "$1".*"#) && line.contains(" /home/user/.pill-upload-"))).count();
    assert_eq!(dropped, 3);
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
fn no_sandbox_is_waited_for_once_the_archive_is_found_unsafe() {
    let lab = Lab::new();
    lab.mock.always(Reply::error(409, "sandbox_not_ready", "Sandbox sbx_1 is not ready (state: starting)"));
    let file = lab.file("archive", &gz(&archive(LARGE, |tar| entry(tar, "../out", b'0', "", 0o644, b"x"))));
    let since = Instant::now();
    let args = ["upload-tar", "--", "sbx_1", "--dest", "/home/user/work", "--compression", "gzip", "--file", &file];
    let out = lab.plugin.run_with(&args, None, &[("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "40000")]);
    assert_eq!(out.error_code(), Some("unsafe_archive"), "{}", out.stdout);
    assert!(since.elapsed() < Duration::from_secs(20), "{:?}", since.elapsed());
    let ran = lab.mock.seen().iter().any(|r| r.body["command"].as_str().is_some_and(|line| line.contains("pill-unpacked")));
    assert!(!ran, "{:?}", lab.asked());
}

#[test]
fn a_small_one_s_base64_is_its_stdin() {
    let lab = Lab::new();
    let sent = archive(10, |_| {});
    assert_eq!(lab.upload(&sent, &[]).code, 0);
    assert_eq!(lab.mock.seen()[0].body["stdin"], base64::engine::general_purpose::STANDARD.encode(&sent));
}
