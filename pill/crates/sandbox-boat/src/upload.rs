//! v1.7's `upload-tar`: an archive sent to a sandbox as one file, by the
//! address boat.dev signs for it (`POST /sandboxes/{id}/files/upload-url`,
//! then a `PUT` the sandbox itself takes), and unpacked there by one command.
//!
//! The archive is looked through here while it is on its way
//! ([`survey`]), and nothing of it is unpacked until that is done. A small
//! one goes with the command that unpacks it instead ([`INLINE_MOST`]).
//!
//! That address needs more than `exec` does: a sandbox the hub can reach
//! (never one that is `boat-only`), and a key with `file.write`. Where it
//! does not work, the answer is `unsupported`, on which pill sends the same in
//! pieces over `exec`: an upload never fails for want of it.

use crate::api::{segment, Api, ApiError, Method};
use crate::{command, exec_line, refused_for_good, truncated, Env, Ran};
use base64::Engine;
use pill_sandbox_sdk::http::{check_base, FileSent};
use pill_sandbox_sdk::protocol::{upload_dest, UploadTarAnswer, UploadTarCompression};
use pill_sandbox_sdk::untar::{survey, Surveyed, UntarError};
use pill_sandbox_sdk::util::{idempotency_key, sha256_hex};
use pill_sandbox_sdk::{codes, Deadline, Fail};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// All an `upload-tar` may take when pill gives it no time.
const UPLOAD_WAIT: Duration = Duration::from_secs(600);
/// The most boat.dev lets one command run.
const UNPACK_S: u64 = 600;
/// The longest nothing of an archive may move on its way.
const STALL: Duration = Duration::from_secs(45);
/// The largest archive sent as its command's stdin, in base64: one request to
/// boat.dev, where an address of its own takes two and a connection more.
const INLINE_MOST: u64 = 1024 * 1024;
/// How often an archive is sent at most, each time by a new address.
const SENDS: u32 = 2;
/// How often a new address is asked for at most, when boat.dev does not
/// answer or is busy.
const ADDRESS_ASKS: u32 = 3;
/// The most entries an archive sent whole may hold: what it is looked
/// through with is kept in memory.
const MAX_ENTRIES: u64 = 2_000_000;
/// The most it may unpack to, its headers and padding included: well over what
/// a job's folder of some 300 MiB, as it is sent, does.
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// The folder an archive waits in before it is unpacked: on the sandbox's
/// disk, where boat.dev lets a file be put, and its user's own.
const STAGE_DIR: &str = "/home/user";
/// The most dropping an archive that is not unpacked may take.
const DROP_WITHIN: Duration = Duration::from_secs(5);

/// What the unpacking script exits with of its own: `tar` uses 0 to 2.
const HAS_LINKS: i64 = 91;
const NOT_WHOLE: i64 = 92;
const NO_TAR: i64 = 93;
/// What it says its time after.
const UNPACKED: &str = "pill-unpacked ";

/// Unpacks `$1` (`$3` bytes) in `$2` and removes it. `$4` is `tar`'s letter
/// for its compression. Unless `$5` is 1, it stops at a folder that holds
/// links already ([`HAS_LINKS`]), the archive kept: what it goes through is
/// then looked at first ([`links_in`]). With `$6` 1, the archive comes on
/// stdin, in base64.
///
/// Two at once in one folder wait for each other: one whose answer was lost
/// may still run as the archive is sent again.
const UNPACK: &str = r#"f=$1 d=$2
unset TAR_OPTIONS GZIP
trap 'rm -f "$f"' EXIT
command -v tar > /dev/null 2>&1 || exit 93
if [ "$6" = 1 ]; then (umask 077; base64 -d > "$f") || exit 92; fi
[ "$(wc -c < "$f")" -eq "$3" ] || exit 92
mkdir -p "$d" || exit 1
if [ -r "$d" ] && command -v flock > /dev/null 2>&1; then exec 9< "$d"; flock 9; fi
if [ "$5" != 1 ]; then
  l=$(find "$d/" -type l -print -quit 2> /dev/null) || l=unknown
  if [ -n "$l" ]; then trap - EXIT; exit 91; fi
fi
s=$(date +%s%N)
tar "-x${4}pf" "$f" --no-same-owner -C "$d" 9<&-
r=$?
e=$(date +%s%N)
case "$s$e" in *[!0-9]*) s=0 e=0 ;; esac
[ "$r" -ne 0 ] || echo "pill-unpacked $(((e - s) / 1000000))"
exit "$r""#;

/// Prints every link in `$1`, from there, each ended by NUL, and a `/` after
/// the last: with none, it was cut short.
const LINKS: &str = r#"{ find "$1/" -type l -printf '%P\0' && printf '/\0'; } | base64 -w0"#;

/// What an `upload-tar` is asked, checked.
#[derive(Debug)]
pub struct Asked {
    dest: String,
    gzip: bool,
    sha256: Option<String>,
}

impl Asked {
    pub fn read(dest: Option<&str>, compression: Option<&str>, sha256: Option<&str>) -> Result<Asked, Fail> {
        let dest = upload_dest(dest.ok_or_else(|| Fail::usage("`upload-tar` needs `--dest <dir>`"))?)?.to_owned();
        let gzip = match compression.map(UploadTarCompression::parse).transpose()?.unwrap_or_default() {
            UploadTarCompression::None => false,
            UploadTarCompression::Gzip => true,
            UploadTarCompression::Zstd => return Err(Fail::unsupported("an archive for boat.dev is not compressed, or by gzip: zstd is not looked through here")),
        };
        if sha256.is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(Fail::invalid_input("`--sha256` is 64 hex digits"));
        }
        Ok(Asked { dest, gzip, sha256: sha256.map(str::to_ascii_lowercase) })
    }
}

/// An archive on this machine: pill's own, or what came on stdin, kept in a
/// file of ours that goes with it.
struct Archive {
    path: PathBuf,
    bytes: u64,
    ours: bool,
}

fn unread(err: io::Error) -> Fail {
    Fail::new(1, codes::INTERNAL, format!("the archive could not be read: {err}"))
}

impl Archive {
    fn of(file: Option<&Path>) -> Result<Archive, Fail> {
        if let Some(path) = file {
            let meta = std::fs::metadata(path).map_err(unread)?;
            if !meta.is_file() {
                return Err(Fail::invalid_input("`--file` is no file"));
            }
            return Ok(Archive { path: path.to_owned(), bytes: meta.len(), ours: false });
        }
        let path = std::env::temp_dir().join(idempotency_key("pill-upload-"));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut to = options.open(&path).map_err(unread)?;
        let mut archive = Archive { path, bytes: 0, ours: true };
        archive.bytes = io::copy(&mut io::stdin().lock(), &mut to).map_err(unread)?;
        Ok(archive)
    }

    fn open(&self) -> Result<File, Fail> {
        File::open(&self.path).map_err(unread)
    }
}

impl Drop for Archive {
    fn drop(&mut self) {
        if self.ours {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// What is read for as long as `.1` says to go on.
struct Until<'a, R>(R, &'a dyn Fn() -> bool);

impl<R: Read> Read for Until<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !(self.1)() {
            return Err(io::Error::other("let go of"));
        }
        self.0.read(buf)
    }
}

/// Looks the archive through, for as long as `go_on` says. Whatever is wrong
/// with it is `unsafe_archive`: sent in pieces, the sandbox's own `tar` makes
/// of it what it can.
fn look_through(archive: impl Read, gzip: bool, go_on: &dyn Fn() -> bool) -> Result<Surveyed, Fail> {
    let from = io::BufReader::with_capacity(256 * 1024, Until(archive, go_on));
    let seen = match gzip {
        // Every member, as `gzip` reads it. It is asked whether to go on for
        // what comes out too: little of an archive may make a lot.
        true => survey(io::BufReader::with_capacity(64 * 1024, Until(flate2::bufread::MultiGzDecoder::new(from), go_on)), MAX_BYTES, MAX_ENTRIES),
        false => survey(from, MAX_BYTES, MAX_ENTRIES),
    };
    seen.map_err(|err: UntarError| Fail::new(1, codes::UNSAFE_ARCHIVE, err.to_string()))
}

/// What looking the archive through came to. One let go of, as its request
/// was cancelled or its time ran out, says that, and nothing of the archive.
fn looked(api: &Api, deadline: &Deadline, seen: Result<Surveyed, Fail>) -> Result<Surveyed, Fail> {
    if seen.is_err() {
        api.go_on()?;
        deadline.request()?;
    }
    seen
}

/// Unpacks an archive (`file`, else stdin) in the sandbox.
pub fn upload_tar(api: &Api, env: &Env, id: &str, asked: &Asked, file: Option<&Path>) -> Result<Value, Fail> {
    let archive = Archive::of(file)?;
    let deadline = Deadline::within(env.exec_budget.unwrap_or(UPLOAD_WAIT), "upload-tar").with_request(crate::REQUEST);
    let staged = format!("{STAGE_DIR}/.{}", idempotency_key("pill-upload-"));
    let mut put = false;
    let done = send(api, env, id, asked, &archive, &deadline, &staged, &mut put);
    if done.is_err() && put {
        drop_staged(api, id, &staged, &deadline);
    }
    done.and_then(|answer| serde_json::to_value(answer).map_err(|err| Fail::new(1, codes::INTERNAL, err.to_string())))
}

/// [`upload_tar`], the archive staged at `staged` on its way: `put` says
/// whether it may be there.
#[allow(clippy::too_many_arguments)]
fn send(api: &Api, env: &Env, id: &str, asked: &Asked, archive: &Archive, deadline: &Deadline, staged: &str, put: &mut bool) -> Result<UploadTarAnswer, Fail> {
    let (ticket, stop) = (api.ticket(), AtomicBool::new(false));
    let goes_on = || !stop.load(Ordering::SeqCst) && !ticket.is_cancelled() && !deadline.left().is_zero();
    let (seen, hash, inline) = if archive.bytes <= INLINE_MOST {
        let mut data = Vec::new();
        archive.open()?.take(INLINE_MOST + 1).read_to_end(&mut data).map_err(unread)?;
        if data.len() as u64 != archive.bytes {
            return Err(Fail::new(1, codes::INTERNAL, "the archive changed as it was read"));
        }
        let seen = looked(api, deadline, look_through(&data[..], asked.gzip, &goes_on))?;
        (seen, sha256_hex(&data), Some(base64::engine::general_purpose::STANDARD.encode(&data)))
    } else {
        let refused = AtomicBool::new(false);
        let look = archive.open()?;
        let (seen, sent) = std::thread::scope(|scope| {
            let looks = scope.spawn(|| {
                let seen = look_through(look, asked.gzip, &goes_on);
                // By what it holds, not as it was let go of.
                refused.store(seen.is_err() && goes_on(), Ordering::SeqCst);
                seen
            });
            let sent = put_archive(api, env, id, archive, deadline, staged, put, &|| !refused.load(Ordering::SeqCst));
            // Not sent: nobody waits for what it holds.
            stop.store(sent.is_err(), Ordering::SeqCst);
            (looks.join().unwrap_or_else(|_| Err(Fail::new(1, codes::INTERNAL, "the archive could not be looked through"))), sent)
        });
        // What is wrong with the archive, before what became of sending it.
        match refused.load(Ordering::SeqCst) {
            true => (looked(api, deadline, seen)?, String::new(), None),
            false => {
                let hash = sent?;
                (looked(api, deadline, seen)?, hash, None)
            }
        }
    };
    if asked.sha256.as_ref().is_some_and(|said| *said != hash) {
        return Err(Fail::invalid_input("the archive is not the one `--sha256` is of"));
    }
    *put = true;
    let extract_ms = match unpack(api, env, id, asked, archive, deadline, staged, inline.as_deref(), false)? {
        Unpacked::In(ms) => ms,
        Unpacked::HasLinks => {
            if links_in(api, env, id, &asked.dest, deadline)?.iter().any(|link| seen.goes_through(link)) {
                return Err(Fail::new(1, codes::UNSAFE_ARCHIVE, "it would be written through a link that is in the folder already"));
            }
            match unpack(api, env, id, asked, archive, deadline, staged, None, true)? {
                Unpacked::In(ms) => ms,
                Unpacked::HasLinks => return Err(Fail::bad_answer("the archive was not unpacked")),
            }
        }
    };
    Ok(UploadTarAnswer { bytes_uploaded: archive.bytes, extract_ms })
}

/// Sends the archive to `staged`, by a new address each time: its SHA-256.
#[allow(clippy::too_many_arguments)]
fn put_archive(api: &Api, env: &Env, id: &str, archive: &Archive, deadline: &Deadline, staged: &str, put: &mut bool, go_on: &dyn Fn() -> bool) -> Result<String, Fail> {
    let mut sends = 1;
    loop {
        let url = address(api, env, id, deadline, staged, go_on)?;
        *put = true;
        let file = archive.open()?;
        let why = match api.put_file(&url, FileSent { file, bytes: archive.bytes, stall: STALL, go_on }, deadline.left()) {
            Ok(hash) => return Ok(hash),
            Err(why) => why,
        };
        api.go_on()?;
        if !go_on() {
            return Err(why.into());
        }
        deadline.request()?;
        if sends >= SENDS || !why.is_transient() {
            return Err(no_way(api, id, &why.to_string()));
        }
        sends += 1;
        api.pause(env.poll.min(Duration::from_secs(1)));
    }
}

/// The signed address `staged` is put to, asked for as long as `go_on` says.
fn address(api: &Api, env: &Env, id: &str, deadline: &Deadline, staged: &str, go_on: &dyn Fn() -> bool) -> Result<String, Fail> {
    let began = Instant::now();
    let ttl_s = (deadline.left().as_secs() + 60).clamp(60, 3600);
    let body = json!({ "path": staged, "ttlSeconds": ttl_s });
    let mut asks = 1;
    let said = loop {
        if !go_on() {
            // Its caller knows what is wrong with the archive.
            return Err(Fail::new(1, codes::UNSAFE_ARCHIVE, "the archive was let go of"));
        }
        let err = match api.call(Method::POST, &format!("/sandboxes/{}/files/upload-url", segment(id)), Some(&body), &[], deadline.request()?) {
            Ok(said) => break said,
            Err(err) => err,
        };
        let again = match err.status() {
            // Still being made, woken or updated, as for a command.
            Some(409 | 423 | 425) => !refused_for_good(&err) && err.code() != codes::INBOUND_CLOSED && began.elapsed() < env.exec_wait,
            _ => {
                asks += 1;
                err.is_transient() && asks <= ADDRESS_ASKS
            }
        };
        if !again {
            if err.is_transient() {
                // Its time ran out, or it was let go of: no word on the address.
                api.go_on()?;
                deadline.request()?;
            }
            return Err(refusal(api, id, err));
        }
        api.pause(env.poll);
    };
    let url = said.get("url").and_then(Value::as_str).unwrap_or("");
    let method = said.get("method").and_then(Value::as_str).unwrap_or("PUT");
    if check_base(url).is_err() || method != "PUT" {
        return Err(no_way(api, id, "its upload address is none a file can be put to"));
    }
    Ok(url.to_owned())
}

/// boat.dev's refusal of an address. One `exec` would meet too is said by its
/// own code. Any other is of the address alone: a key without `file.write`, a
/// sandbox that is `boat-only`, a boat.dev that gives none. So is a server
/// error, or no answer, once it is not asked again: `exec` may work still, and
/// says so itself where it does not.
fn refusal(api: &Api, id: &str, err: ApiError) -> Fail {
    let alone = match err.status() {
        Some(401 | 402 | 429) => false,
        Some(404 | 410) => !err.code().contains("sandbox"),
        Some(409 | 423 | 425) => err.code() == codes::INBOUND_CLOSED,
        Some(_) => true,
        None => err.is_network(),
    };
    match alone {
        true => no_way(api, id, &err.to_string()),
        false => err.into(),
    }
}

/// An archive that cannot be sent whole, though in pieces it may: why is
/// noted, as pill then goes on without a word of it.
fn no_way(api: &Api, id: &str, why: &str) -> Fail {
    api.warn(&format!("sandbox {id} takes no archive whole, so it is to be sent in pieces: {why}"));
    Fail::unsupported(format!("the archive could not be sent to the sandbox whole: {}", api.brief(why, 500)))
}

enum Unpacked {
    /// In the folder, and how many ms that took there.
    In(Option<u64>),
    /// Not unpacked: the folder holds links already ([`HAS_LINKS`]).
    HasLinks,
}

/// Runs a script of ours in the sandbox, within what is left of `deadline`.
#[allow(clippy::too_many_arguments)]
fn script(api: &Api, env: &Env, id: &str, text: &str, args: &[&str], stdin: Option<&str>, deadline: &Deadline) -> Result<Value, Fail> {
    let line: Vec<String> = ["sh", "-c", text, "sh"].iter().chain(args).map(|word| (*word).to_owned()).collect();
    match command(api, id, &exec_line(&line), stdin, UNPACK_S, env.exec_wait, env.poll, Some(deadline.left()))? {
        Ran::Done(done) => Ok(done),
        Ran::TimedOut { given, .. } => Err(Fail::timeout(format!("the archive was not unpacked within {given} s"))),
        Ran::OutOfTime(why) => Err(why),
    }
}

#[allow(clippy::too_many_arguments)]
fn unpack(api: &Api, env: &Env, id: &str, asked: &Asked, archive: &Archive, deadline: &Deadline, staged: &str, inline: Option<&str>, links_seen: bool) -> Result<Unpacked, Fail> {
    let flag = |set: bool| if set { "1" } else { "0" };
    let (bytes, letter) = (archive.bytes.to_string(), if asked.gzip { "z" } else { "" });
    let done = script(api, env, id, UNPACK, &[staged, &asked.dest, &bytes, letter, flag(links_seen), flag(inline.is_some())], inline, deadline)?;
    let text = |key: &str| done.get(key).and_then(Value::as_str).unwrap_or("");
    match done.get("exitCode").and_then(Value::as_i64) {
        Some(0) => match text("stdout").lines().rev().find_map(|line| line.strip_prefix(UNPACKED)) {
            Some(ms) => Ok(Unpacked::In(ms.trim().parse().ok().filter(|ms| *ms > 0))),
            None => Err(Fail::bad_answer("boat.dev did not say that the archive was unpacked")),
        },
        Some(HAS_LINKS) if !links_seen => Ok(Unpacked::HasLinks),
        // Put, and yet not there to be read: no other address mends that.
        Some(NOT_WHOLE) if inline.is_none() => Err(no_way(api, id, "the archive that was put is not there whole, or cannot be read")),
        Some(NOT_WHOLE) => Err(Fail::new(1, codes::NETWORK, "the archive did not arrive whole in the sandbox")),
        Some(NO_TAR) => Err(Fail::unsupported("the sandbox has no `tar`")),
        code => {
            let code = code.map_or_else(|| "a signal".to_owned(), |code| code.to_string());
            Err(Fail::new(1, "unpack_failed", format!("the archive could not be unpacked in the sandbox (exit {code}): {}", api.brief(text("stderr"), 500))))
        }
    }
}

/// Every link in the sandbox's folder `dest`, relative to it. More of them
/// than an answer holds is `unsafe_archive`, as what is there is not known.
fn links_in(api: &Api, env: &Env, id: &str, dest: &str, deadline: &Deadline) -> Result<Vec<PathBuf>, Fail> {
    let done = script(api, env, id, LINKS, &[dest], None, deadline)?;
    let said = done.get("stdout").and_then(Value::as_str).unwrap_or("").trim();
    let listed = (!truncated(&done)).then(|| base64::engine::general_purpose::STANDARD.decode(said).ok()).flatten();
    match listed.as_deref().and_then(|list| list.strip_suffix(b"/\0")) {
        Some(list) => Ok(list.split(|b| *b == 0).filter(|name| !name.is_empty()).map(|name| PathBuf::from(String::from_utf8_lossy(name).into_owned())).collect()),
        None => Err(Fail::new(1, codes::UNSAFE_ARCHIVE, "the links in the folder already could not be looked at")),
    }
}

/// Removes an archive that is not to be unpacked, whatever became of its
/// request: best effort, as a sandbox that is gone has none.
fn drop_staged(api: &Api, id: &str, staged: &str, deadline: &Deadline) {
    let line = ["rm", "-f", staged].map(str::to_owned);
    let within = deadline.cleanup().min(DROP_WITHIN);
    let body = json!({ "command": exec_line(&line), "timeoutSeconds": within.as_secs().max(1) });
    let _ = api.detached().call(Method::POST, &format!("/sandboxes/{}/commands", segment(id)), Some(&body), &[], within);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_is_checked_first() {
        let read = |dest, compression, sha256| Asked::read(dest, compression, sha256).map(|a| (a.dest, a.gzip, a.sha256)).map_err(|f| f.code);
        let hash = "AB".repeat(32);
        assert_eq!(read(Some("/w"), None, None), Ok(("/w".into(), false, None)));
        assert_eq!(read(Some("/w"), Some("gzip"), Some(&hash)), Ok(("/w".into(), true, Some("ab".repeat(32)))));
        assert_eq!(read(None, None, None).unwrap_err(), "bad_args");
        assert_eq!(read(Some("/w"), Some("zstd"), None).unwrap_err(), "unsupported");
        for (dest, compression, sha256) in [("w", None, None), ("~/w", None, None), ("/w/../x", None, None), ("/w", Some("xz"), None), ("/w", None, Some("abc"))] {
            assert_eq!(read(Some(dest), compression, sha256).unwrap_err(), "invalid_input", "{dest} {compression:?} {sha256:?}");
        }
    }

    #[test]
    fn a_look_through_let_go_of_says_why_and_not_that_the_archive_is_unsafe() {
        let client = crate::api::client("http://127.0.0.1:9", "key").unwrap();
        let (soon, over) = (Deadline::within(Duration::from_secs(60), "upload-tar"), Deadline::within(Duration::ZERO, "upload-tar"));
        // All padding, and so to be read to its end; gzipped, in one read.
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        io::copy(&mut io::repeat(0).take(8 << 20), &mut gz).unwrap();
        let gz = gz.finish().unwrap();
        for gzip in [false, true] {
            let ticket = pill_sandbox_sdk::Ticket::default();
            let api = client.with_ticket(ticket.clone());
            let asked = std::cell::Cell::new(0);
            let go_on = || {
                asked.set(asked.get() + 1);
                if asked.get() == 5 {
                    ticket.cancel();
                }
                !ticket.is_cancelled()
            };
            let seen = match gzip {
                true => look_through(&gz[..], true, &go_on),
                false => look_through(io::repeat(0), false, &go_on),
            };
            assert_eq!((seen.is_err(), asked.get()), (true, 5), "it stops there, gzip: {gzip}");
            assert_eq!(looked(&api, &soon, seen).unwrap_err().code, "cancelled");
        }
        let wrong = || look_through(&b"no archive"[..], false, &|| true);
        assert_eq!(looked(&client, &over, wrong()).unwrap_err().code, "timeout");
        assert_eq!(looked(&client, &soon, wrong()).unwrap_err().code, "unsafe_archive");
    }

    #[test]
    fn the_script_says_what_is_read_of_it() {
        for code in [HAS_LINKS, NOT_WHOLE, NO_TAR] {
            assert!(UNPACK.contains(&format!("exit {code}")), "{code}");
        }
        assert!(UNPACK.contains(&format!("echo \"{UNPACKED}")));
    }
}
