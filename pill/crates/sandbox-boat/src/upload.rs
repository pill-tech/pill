//! v1.7's `upload-tar`: an archive sent to a sandbox in a few large parts, by
//! boat.dev's own API (`PUT /sandboxes/{id}/files`), and unpacked there by one
//! command.
//!
//! The archive is looked through here while it is on its way
//! ([`survey`]), and nothing of it is unpacked until that is done. A small
//! one goes with the command that unpacks it instead ([`INLINE_MOST`]).
//!
//! boat.dev writes the parts there itself, as it runs commands, so a sandbox
//! that is `boat-only` takes them too. An address signed for one file
//! (`files/upload-url`) is served by the sandbox itself, which such a one
//! refuses, so none is asked for. The key needs `file.write`, which `exec` does
//! not. Where the parts are refused, the answer is `unsupported`, on which pill
//! sends the same in pieces over `exec`: an upload never fails for want of it.
//!
//! How one sent in parts went is said on stderr, in one line ([`Tally`]), and so
//! are the first of the parts that are sent again.

use crate::api::{segment, Api, ApiError, Method};
use crate::{command, exec_line, refused_for_good, truncated, Env, Ran};
use base64::Engine;
use pill_sandbox_sdk::protocol::{upload_dest, UploadTarAnswer, UploadTarCompression};
use pill_sandbox_sdk::untar::{survey, Surveyed, UntarError};
use pill_sandbox_sdk::util::{hex, idempotency_key};
use pill_sandbox_sdk::{codes, Deadline, Fail, Ticket};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// All an `upload-tar` may take when pill gives it no time.
const UPLOAD_WAIT: Duration = Duration::from_secs(600);
/// The most boat.dev lets one command run.
const UNPACK_S: u64 = 600;
/// The largest archive sent as its command's stdin, in base64: one request to
/// boat.dev, where one put first takes two at least.
const INLINE_MOST: u64 = 1024 * 1024;
/// How much of an archive one request puts: boat.dev takes 5 MiB at most.
const PART: u64 = 4 * 1024 * 1024;
/// How many parts are on their way at once.
const LANES: u64 = 4;
/// How often a part is sent at most, when boat.dev does not answer or is busy.
const PART_TRIES: u32 = 3;
/// The most a part may take on its way, all the tries of it that fail together
/// ([`Env::part_wait`]): one that ran out of it is not sent again, as the
/// pieces it is then sent in have only what is left of the same time. More than
/// the minute boat.dev itself waits for a sandbox that is starting.
pub const PART_WAIT_MS: u64 = 75_000;
/// How often it is looked whether the parts are still wanted.
const LOOK_UP: Duration = Duration::from_millis(50);
/// How long the parts on their way may still take to land once they are not
/// wanted: boat.dev writes one it has in full though nobody waits for its
/// answer, and one that lands after the others were removed would stay there.
const LAND_WITHIN: Duration = Duration::from_secs(5);
/// How many of an upload's retries are said as they come: the hub logs 20 lines
/// a minute of a daemon's stderr, and the one that sums an upload up is to be
/// among them. That one counts every retry.
const RETRIES_SAID: u32 = 6;
/// The most of one such line: what the hub logs of it.
const NOTE_MOST: usize = 400;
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

/// Unpacks an archive in `$2` and removes it. What follows `$5` names its
/// parts, in their order: each is the file `$1.<name>`, and they are `$3` bytes
/// together. With none named, the archive comes on stdin, in base64, and is
/// kept as the part `0` ([`INLINE_PART`]). `$4` is `tar`'s letter for its
/// compression. Unless `$5` is 1, it stops at a folder that holds links already
/// ([`HAS_LINKS`]), the archive kept: what it goes through is then looked at
/// first ([`links_in`]).
///
/// Two at once in one folder wait for each other: one whose answer was lost
/// may still run as the archive is sent again.
const UNPACK: &str = r#"f=$1 d=$2 n=$3 z=$4 seen=$5
shift 5
unset TAR_OPTIONS GZIP
trap 'rm -f "$f".*' EXIT
command -v tar > /dev/null 2>&1 || exit 93
if [ "$#" = 0 ]; then
  (umask 077; base64 -d > "$f.0") || exit 92
  set -- 0
fi
for p; do set -- "$@" "$f.$p"; shift; done
[ "$(cat "$@" | wc -c)" -eq "$n" ] || exit 92
mkdir -p "$d" || exit 1
if [ -r "$d" ] && command -v flock > /dev/null 2>&1; then exec 9< "$d"; flock 9; fi
if [ "$seen" != 1 ]; then
  l=$(find "$d/" -type l -print -quit 2> /dev/null) || l=unknown
  if [ -n "$l" ]; then trap - EXIT; exit 91; fi
fi
s=$(date +%s%N)
cat "$@" 9<&- | tar "-x${z}pf" - --no-same-owner -C "$d" 9<&-
r=$?
e=$(date +%s%N)
case "$s$e" in *[!0-9]*) s=0 e=0 ;; esac
[ "$r" -ne 0 ] || echo "pill-unpacked $(((e - s) / 1000000))"
exit "$r""#;
/// What [`UNPACK`] names an archive that came on its stdin.
const INLINE_PART: &str = "0";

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

fn changed() -> Fail {
    Fail::new(1, codes::INTERNAL, "the archive changed as it was read")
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

/// What is read, and the SHA-256 of it.
struct Hashed<R>(R, Sha256);

impl<R: Read> Read for Hashed<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buf)?;
        self.1.update(&buf[..n]);
        Ok(n)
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

/// Looks the archive through, for as long as `go_on` says: what it holds, and
/// the SHA-256 of what was looked at. Whatever is wrong with it is
/// `unsafe_archive`: sent in pieces, the sandbox's own `tar` makes of it what
/// it can.
fn look_through(archive: impl Read, gzip: bool, go_on: &dyn Fn() -> bool) -> Result<(Surveyed, String), Fail> {
    let mut all = Hashed(Until(archive, go_on), Sha256::new());
    let from = io::BufReader::with_capacity(256 * 1024, &mut all);
    let seen = match gzip {
        // Every member, as `gzip` reads it. It is asked whether to go on for
        // what comes out too: little of an archive may make a lot.
        true => survey(io::BufReader::with_capacity(64 * 1024, Until(flate2::bufread::MultiGzDecoder::new(from), go_on)), MAX_BYTES, MAX_ENTRIES),
        false => survey(from, MAX_BYTES, MAX_ENTRIES),
    };
    let seen = seen.map_err(|err: UntarError| Fail::new(1, codes::UNSAFE_ARCHIVE, err.to_string()))?;
    // To its very end, should any of it be left.
    io::copy(&mut all, &mut io::sink()).map_err(unread)?;
    Ok((seen, hex(&all.1.finalize())))
}

/// What looking the archive through came to. One let go of, as its request
/// was cancelled or its time ran out, says that, and nothing of the archive.
fn looked<T>(api: &Api, deadline: &Deadline, seen: Result<T, Fail>) -> Result<T, Fail> {
    if seen.is_err() {
        api.go_on()?;
        deadline.request()?;
    }
    seen
}

/// How an archive sent in parts went, for the one line that says so
/// ([`Tally::line`]): numbers and codes alone, nothing of what was sent.
#[derive(Default)]
struct Tally {
    /// How long each part that landed took, in ms: from its encoding to the
    /// answer that it is there, with its failed tries and the waits after them.
    parts: Vec<u64>,
    /// How many parts were to be sent again, by why ([`Again`]).
    retries: [u32; Again::ALL.len()],
    /// What the failed tries and the waits after them took, in ms, of all the
    /// parts together: of several at once, it may be more than `put`.
    retry_ms: u64,
    /// How long sending the parts took, all of them.
    put: Option<Duration>,
    /// When the unpacking was first asked for: it is the last thing done.
    unpacks: Option<Instant>,
}

/// Why a part is sent again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Again {
    Conflict,
    Locked,
    TooEarly,
    RateLimited,
    /// No answer, or a gateway's (`502`-`504`).
    Transient,
}

impl Again {
    /// Each, in the order of its number, and as it is said.
    const ALL: [(Again, &str); 5] = [(Again::Conflict, "409"), (Again::Locked, "423"), (Again::TooEarly, "425"), (Again::RateLimited, "429"), (Again::Transient, "transient")];

    fn of(err: &ApiError) -> Again {
        match err.status() {
            Some(409) => Again::Conflict,
            Some(423) => Again::Locked,
            Some(425) => Again::TooEarly,
            Some(429) => Again::RateLimited,
            _ => Again::Transient,
        }
    }
}

impl Tally {
    /// Counts a part sent again, its try having taken `tried`: whether it is
    /// one of those said ([`RETRIES_SAID`]).
    fn again(&mut self, why: Again, tried: Duration, wait: Duration) -> bool {
        self.retries[why as usize] += 1;
        self.retry_ms += ms(tried + wait);
        self.retries.iter().sum::<u32>() <= RETRIES_SAID
    }

    /// The upload of `bytes` in one line, `total` after it began: `outcome` is
    /// `ok` or its error's code, and `-` is what it did not come to. What is
    /// neither `put_ms` nor `unpack_ms` is the rest of looking the archive
    /// through. `unpack_ms` is all of the unpacking as it is waited for here,
    /// where the answer's `extract_ms` is what `tar` took there.
    fn line(&self, id: &str, outcome: &str, bytes: u64, total: Duration) -> String {
        let or_none = |ms: Option<u64>| ms.map_or_else(|| "-".to_owned(), |ms| ms.to_string());
        let mut parts = self.parts.clone();
        parts.sort_unstable();
        let median = parts.get(parts.len().saturating_sub(1) / 2).copied();
        let each: String = Again::ALL.iter().map(|(why, name)| format!(" retry_{name}={}", self.retries[*why as usize])).collect();
        format!(
            "upload_tar sandbox={} outcome={} bytes={bytes} parts={} lanes={} retries={}{each} retry_ms={} part_p50_ms={} part_max_ms={} put_ms={} unpack_ms={} total_ms={}",
            word(id),
            word(outcome),
            bytes.div_ceil(PART),
            lanes(bytes),
            self.retries.iter().sum::<u32>(),
            self.retry_ms,
            or_none(median),
            or_none(parts.last().copied()),
            or_none(self.put.map(ms)),
            or_none(self.unpacks.map(|since| ms(since.elapsed()))),
            ms(total),
        )
    }
}

fn ms(of: Duration) -> u64 {
    u64::try_from(of.as_millis()).unwrap_or(u64::MAX)
}

/// How many parts of an archive of `bytes` are on their way at once.
fn lanes(bytes: u64) -> u64 {
    bytes.div_ceil(PART).min(LANES)
}

/// An id or a code as one value of a note: what neither holds is left out.
fn word(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')).take(64).collect()
}

/// Says `what` on stderr in one line of its own, as [`Api::warn`] does, though
/// it is no warning.
fn note(api: &Api, what: &str) {
    let _ = io::stderr().write_all(format!("{}\n", api.brief(what, NOTE_MOST)).as_bytes());
}

fn held(tally: &Mutex<Tally>) -> MutexGuard<'_, Tally> {
    tally.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Unpacks an archive (`file`, else stdin) in the sandbox.
pub fn upload_tar(api: &Api, env: &Env, id: &str, asked: &Asked, file: Option<&Path>) -> Result<Value, Fail> {
    let (began, tally) = (Instant::now(), Mutex::new(Tally::default()));
    let archive = Archive::of(file)?;
    let deadline = Deadline::within(env.exec_budget.unwrap_or(UPLOAD_WAIT), "upload-tar");
    let staged = format!("{STAGE_DIR}/.{}", idempotency_key("pill-upload-"));
    let mut put = false;
    let done = send(api, env, id, asked, &archive, &deadline, &staged, &mut put, &tally);
    if archive.bytes > INLINE_MOST {
        let outcome = done.as_ref().map_or_else(|why| why.code.as_str(), |_| "ok");
        note(api, &held(&tally).line(id, outcome, archive.bytes, began.elapsed()));
    }
    if done.is_err() && put {
        drop_staged(api, id, &staged, &deadline);
    }
    done.and_then(|answer| serde_json::to_value(answer).map_err(|err| Fail::new(1, codes::INTERNAL, err.to_string())))
}

/// [`upload_tar`], the archive's parts staged at `staged` on their way: `put`
/// says whether any may be there, and `tally` how it went.
#[allow(clippy::too_many_arguments)]
fn send(api: &Api, env: &Env, id: &str, asked: &Asked, archive: &Archive, deadline: &Deadline, staged: &str, put: &mut bool, tally: &Mutex<Tally>) -> Result<UploadTarAnswer, Fail> {
    let (ticket, stop) = (api.ticket(), AtomicBool::new(false));
    let goes_on = || !stop.load(Ordering::SeqCst) && !ticket.is_cancelled() && !deadline.left().is_zero();
    let (seen, hash, parts, inline) = if archive.bytes <= INLINE_MOST {
        let mut data = Vec::new();
        archive.open()?.take(INLINE_MOST + 1).read_to_end(&mut data).map_err(unread)?;
        if data.len() as u64 != archive.bytes {
            return Err(changed());
        }
        let (seen, hash) = looked(api, deadline, look_through(&data[..], asked.gzip, &goes_on))?;
        (seen, hash, Vec::new(), Some(base64::engine::general_purpose::STANDARD.encode(&data)))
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
            *put = true;
            let since = Instant::now();
            let sent = put_archive(api, env, id, archive, deadline, staged, &|| !refused.load(Ordering::SeqCst), tally);
            held(tally).put = Some(since.elapsed());
            // Not sent: nobody waits for what it holds.
            stop.store(sent.is_err(), Ordering::SeqCst);
            (looks.join().unwrap_or_else(|_| Err(Fail::new(1, codes::INTERNAL, "the archive could not be looked through"))), sent)
        });
        // What is wrong with the archive, before what became of sending it.
        if refused.load(Ordering::SeqCst) {
            looked(api, deadline, seen)?;
            return Err(Fail::new(1, codes::INTERNAL, "the archive was refused, and not said why"));
        }
        let (hash, parts) = sent?;
        let (seen, same) = looked(api, deadline, seen)?;
        // Read twice: only what was looked at is unpacked.
        if same != hash {
            return Err(changed());
        }
        (seen, hash, parts, None)
    };
    if asked.sha256.as_ref().is_some_and(|said| *said != hash) {
        return Err(Fail::invalid_input("the archive is not the one `--sha256` is of"));
    }
    *put = true;
    held(tally).unpacks = Some(Instant::now());
    let extract_ms = match unpack(api, env, id, asked, archive, deadline, staged, &parts, inline.as_deref(), false)? {
        Unpacked::In(ms) => ms,
        Unpacked::HasLinks => {
            if links_in(api, env, id, &asked.dest, deadline)?.iter().any(|link| seen.goes_through(link)) {
                return Err(Fail::new(1, codes::UNSAFE_ARCHIVE, "it would be written through a link that is in the folder already"));
            }
            let parts = if inline.is_some() { vec![INLINE_PART.to_owned()] } else { parts };
            match unpack(api, env, id, asked, archive, deadline, staged, &parts, None, true)? {
                Unpacked::In(ms) => ms,
                Unpacked::HasLinks => return Err(Fail::bad_answer("the archive was not unpacked")),
            }
        }
    };
    Ok(UploadTarAnswer { bytes_uploaded: archive.bytes, extract_ms })
}

/// What is still to be read of an archive on its way, and what was.
struct Reading {
    file: File,
    left: u64,
    hash: Sha256,
    /// Each part's name, in their order ([`UNPACK`]).
    names: Vec<String>,
}

/// Why an archive's parts stopped.
enum Stopped {
    Refused(ApiError),
    Failed(Fail),
}

impl From<Fail> for Stopped {
    fn from(why: Fail) -> Stopped {
        Stopped::Failed(why)
    }
}

/// Puts the archive beside `staged`, a few parts at once, for as long as
/// `go_on` says: the SHA-256 of what was sent, and the parts' names. Once one
/// fails or `go_on` says no, no other is begun or sent again, and those on their
/// way have [`LAND_WITHIN`] to land; a request that is cancelled, or out of its
/// time, waits for none.
#[allow(clippy::too_many_arguments)]
fn put_archive(api: &Api, env: &Env, id: &str, archive: &Archive, deadline: &Deadline, staged: &str, go_on: &dyn Fn() -> bool, tally: &Mutex<Tally>) -> Result<(String, Vec<String>), Fail> {
    let reading = Mutex::new(Reading { file: archive.open()?, left: archive.bytes, hash: Sha256::new(), names: Vec::new() });
    // The parts' own tickets: `halt` lets go of those on their way, `over` of
    // those not sent yet, or waiting to be sent again.
    let (halt, over) = (Ticket::default(), Ticket::default());
    let (tell, told) = channel();
    let (mut stopped, mut since) = (None, None);
    std::thread::scope(|scope| {
        for _ in 0..lanes(archive.bytes) {
            let (api, tell, reading, over) = (api.with_ticket(halt.clone()), tell.clone(), &reading, &over);
            scope.spawn(move || {
                if let Err(why) = put_parts(&api, env, id, reading, deadline, staged, over, tally) {
                    let _ = tell.send(why);
                }
            });
        }
        drop(tell);
        loop {
            match told.recv_timeout(LOOK_UP) {
                // The first says why: the others were let go of.
                Ok(why) => _ = stopped.get_or_insert(why),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let cancelled = api.ticket().is_cancelled();
            if cancelled || stopped.is_some() || !go_on() {
                over.cancel();
                since.get_or_insert_with(Instant::now);
            }
            if cancelled || deadline.left().is_zero() || since.is_some_and(|since| since.elapsed() >= LAND_WITHIN) {
                halt.cancel();
            }
        }
    });
    api.go_on()?;
    if !go_on() {
        // Its caller knows what is wrong with the archive.
        return Err(Fail::new(1, codes::UNSAFE_ARCHIVE, "the archive was let go of"));
    }
    match stopped {
        None => {
            let read = reading.into_inner().unwrap_or_else(PoisonError::into_inner);
            Ok((hex(&read.hash.finalize()), read.names))
        }
        Some(Stopped::Failed(why)) => Err(why),
        Some(Stopped::Refused(err)) => {
            if err.is_transient() || err.is_cancelled() {
                // Its time ran out: no word on whether parts are taken.
                deadline.request()?;
            }
            Err(refusal(api, id, err))
        }
    }
}

/// Puts one part after the other, until the archive is read to its end or it
/// is `over`.
#[allow(clippy::too_many_arguments)]
fn put_parts(api: &Api, env: &Env, id: &str, reading: &Mutex<Reading>, deadline: &Deadline, staged: &str, over: &Ticket, tally: &Mutex<Tally>) -> Result<(), Stopped> {
    let lock = || reading.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        // Read in turn, so that the hash is of the bytes that are sent.
        let (n, data) = {
            let mut now = lock();
            if now.left == 0 || over.is_cancelled() {
                return Ok(());
            }
            let mut data = vec![0; now.left.min(PART) as usize];
            now.file.read_exact(&mut data).map_err(unread)?;
            now.left -= data.len() as u64;
            now.hash.update(&data);
            now.names.push(String::new());
            (now.names.len() - 1, data)
        };
        match put_part(api, env, id, deadline, staged, n, data, over, tally)? {
            Some(name) => lock().names[n] = name,
            None => return Ok(()),
        }
    }
}

/// Puts the `n`th part: the name it is there by, or none as it is `over`, when
/// it is not sent, or not again. Each try has a name of its own, so that one
/// that lands late never changes what is being read.
#[allow(clippy::too_many_arguments)]
fn put_part(api: &Api, env: &Env, id: &str, deadline: &Deadline, staged: &str, n: usize, data: Vec<u8>, over: &Ticket, tally: &Mutex<Tally>) -> Result<Option<String>, Stopped> {
    let began = Instant::now();
    let path = format!("/sandboxes/{}/files", segment(id));
    let mut body = json!({ "path": "", "content": base64::engine::general_purpose::STANDARD.encode(&data), "encoding": "base64" });
    drop(data);
    // How often it was sent, and failed, and what is left of its time to fail in.
    let (mut asks, mut fails, mut left) = (0, 0, env.part_wait);
    loop {
        if over.is_cancelled() {
            return Ok(None);
        }
        let name = format!("{n}.{asks}");
        body["path"] = format!("{staged}.{name}").into();
        deadline.request()?;
        let asked = Instant::now();
        let err = match api.call(Method::PUT, &path, Some(&body), &[], deadline.left().min(left)) {
            Ok(_) => {
                held(tally).parts.push(ms(began.elapsed()));
                return Ok(Some(name));
            }
            Err(err) => err,
        };
        let tried = asked.elapsed();
        let again = match err.status() {
            // Still being made, woken or updated, as for a command.
            Some(409 | 423 | 425) => !refused_for_good(&err) && err.code() != codes::INBOUND_CLOSED && began.elapsed() < env.exec_wait,
            _ => {
                fails += 1;
                left = left.saturating_sub(tried);
                (err.is_transient() || err.status() == Some(429)) && fails < PART_TRIES && !left.is_zero()
            }
        };
        if !again {
            return Err(Stopped::Refused(err));
        }
        let wait = if err.is_transient() { env.poll.min(Duration::from_secs(1)) } else { env.poll };
        if deadline.left() < wait + Duration::from_millis(200) {
            return Err(Fail::timeout(format!("no time was left to send a part of the archive again: {}", api.brief(&err.to_string(), 500))).into());
        }
        asks += 1;
        if held(tally).again(Again::of(&err), tried, wait) {
            // Its code alone: what boat.dev says besides is not ours to vouch for.
            let status = err.status().map_or_else(|| "-".to_owned(), |status| status.to_string());
            note(api, &format!("upload_tar sandbox={} part={n} retry={asks} status={status} code={} tried_ms={} backoff_ms={}", word(id), word(err.code()), ms(tried), ms(wait)));
        }
        over.sleep(wait);
    }
}

/// boat.dev's refusal of a part. One `exec` would meet too is said by its own
/// code. Any other is of files alone: a key without `file.write`, a boat.dev
/// that takes none. So is a server error, or no answer, once it is not asked
/// again: `exec` may work still, and says so itself where it does not.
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
fn unpack(api: &Api, env: &Env, id: &str, asked: &Asked, archive: &Archive, deadline: &Deadline, staged: &str, parts: &[String], inline: Option<&str>, links_seen: bool) -> Result<Unpacked, Fail> {
    let (bytes, letter, seen) = (archive.bytes.to_string(), if asked.gzip { "z" } else { "" }, if links_seen { "1" } else { "0" });
    let args: Vec<&str> = [staged, &asked.dest, &bytes, letter, seen].into_iter().chain(parts.iter().map(String::as_str)).collect();
    let done = script(api, env, id, UNPACK, &args, inline, deadline)?;
    let text = |key: &str| done.get(key).and_then(Value::as_str).unwrap_or("");
    match done.get("exitCode").and_then(Value::as_i64) {
        Some(0) => match text("stdout").lines().rev().find_map(|line| line.strip_prefix(UNPACKED)) {
            Some(ms) => Ok(Unpacked::In(ms.trim().parse().ok().filter(|ms| *ms > 0))),
            None => Err(Fail::bad_answer("boat.dev did not say that the archive was unpacked")),
        },
        Some(HAS_LINKS) if !links_seen => Ok(Unpacked::HasLinks),
        // Put, and yet not there to be read: putting it again mends nothing.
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

/// Removes every part of an archive that is not to be unpacked, whatever
/// became of its request: best effort, as a sandbox that is gone has none.
fn drop_staged(api: &Api, id: &str, staged: &str, deadline: &Deadline) {
    let line = ["sh", "-c", "rm -f \"$1\".*", "sh", staged].map(str::to_owned);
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
        // What was looked at is all of it, its padding too.
        let mut padded = vec![0; 300_000];
        let fields: [(usize, &[u8]); 6] = [(0, b"a"), (100, b"0000644"), (124, b"00000000000"), (148, b"        "), (156, b"0"), (257, b"ustar\x0000")];
        for (at, field) in fields {
            padded[at..at + field.len()].copy_from_slice(field);
        }
        let sum: u32 = padded[..512].iter().map(|b| u32::from(*b)).sum();
        padded[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        assert_eq!(look_through(&padded[..], false, &|| true).unwrap().1, pill_sandbox_sdk::util::sha256_hex(&padded));
        let wrong = || look_through(&b"no archive"[..], false, &|| true);
        assert_eq!(looked(&client, &over, wrong()).unwrap_err().code, "timeout");
        assert_eq!(looked(&client, &soon, wrong()).unwrap_err().code, "unsafe_archive");
    }

    #[test]
    fn an_upload_is_summed_up_in_one_line_the_hub_logs_whole() {
        let none = Tally::default().line("sbx_1", "timeout", PART + 1, Duration::from_millis(7));
        assert_eq!(none, "upload_tar sandbox=sbx_1 outcome=timeout bytes=4194305 parts=2 lanes=2 retries=0 retry_409=0 retry_423=0 retry_425=0 retry_429=0 retry_transient=0 retry_ms=0 part_p50_ms=- part_max_ms=- put_ms=- unpack_ms=- total_ms=7");
        let mut tally = Tally { parts: vec![900, 20, 10, 30], put: Some(Duration::from_millis(950)), ..Tally::default() };
        for (at, (why, _)) in Again::ALL.iter().enumerate() {
            assert_eq!(*why as usize, at);
            for _ in 0..=at {
                tally.again(*why, Duration::from_millis(3), Duration::from_millis(2));
            }
        }
        let line = tally.line("sbx_1", "ok", 16 * PART, Duration::from_secs(1));
        assert!(line.contains(" parts=16 lanes=4 retries=15 retry_409=1 retry_423=2 retry_425=3 retry_429=4 retry_transient=5 retry_ms=75 part_p50_ms=20 part_max_ms=900 put_ms=950 "), "{line}");
        // The first few are said, and no more.
        let mut tally = Tally::default();
        let said = (0..20).filter(|_| tally.again(Again::Locked, Duration::ZERO, Duration::ZERO)).count();
        assert_eq!((said, tally.retries), (RETRIES_SAID as usize, [0, 20, 0, 0, 0]));
        // At its longest: an id and a code cut, a GiB, each time an hour.
        let hour = Duration::from_secs(3600);
        let most = Tally { parts: vec![3_600_000; 256], retries: [999; 5], retry_ms: 4 * 3_600_000, put: Some(hour), unpacks: Instant::now().checked_sub(hour) };
        let line = most.line(&"s".repeat(200), &"c ".repeat(200), 1 << 30, hour);
        assert!(line.len() <= NOTE_MOST && line.ends_with(" total_ms=3600000"), "{} {line}", line.len());
    }

    #[test]
    fn the_script_says_what_is_read_of_it() {
        for code in [HAS_LINKS, NOT_WHOLE, NO_TAR] {
            assert!(UNPACK.contains(&format!("exit {code}")), "{code}");
        }
        assert!(UNPACK.contains(&format!("echo \"{UNPACKED}")));
    }
}
