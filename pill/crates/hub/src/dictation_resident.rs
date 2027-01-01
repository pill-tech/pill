//! Local models kept loaded between recordings, with no network exposure.
//!
//! A local runner run once a recording loads its model each time (seconds,
//! for the larger ones). Here the model in use is kept loaded in one
//! resident child of the hub's, readied as the member starts to speak
//! ([`ResidentPool::warm`], from [`crate::dictation::Dictation::warm`]):
//!
//! - **Parakeet**: `pill-dictation-worker --lib <libsherpa-onnx-c-api>`
//!   ([`crate::dictation_worker`]; the hub's own program where that one is
//!   not beside it), spoken to over its anonymous standard input and output
//!   pipes alone: no port, no socket, no scratch file. The recording's
//!   samples go down the pipe.
//! - **Whisper**: `whisper-server --host <path>.sock`, which binds a Unix
//!   domain socket (never TCP: no `0.0.0.0`, no `127.0.0.1`, so no browser
//!   page nor any other machine can reach it) in a `0700` folder of the
//!   hub's own ([`sock_path`]). The recording goes as a WAV in one
//!   `POST /inference` over that socket.
//!
//! One slot across the hub, keyed by everything the loaded model depends on
//! ([`ResidentKey`]): a warm for another model, a removal, a switch of
//! model or mode, or a runner swapped reaps it first. A warm while it loads
//! is the same load; a recording while it loads waits for that load,
//! never starts a second. One idle for [`RESIDENT_IDLE_TTL`] is reaped,
//! and after a long recording, whose memory Parakeet's worker never gives
//! back, one idle for [`RESIDENT_LONG_TTL`]; a warm swaps that one for a
//! fresh one, once no recording has it. One that fails to start, crashes or
//! takes too long is reaped and the recording is written down by the runner
//! run once ([`crate::dictation::RunnerBackend`]), and the resident runner is
//! not tried again for that model for [`RESIDENT_RETRY_AFTER`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use http_body_util::Full;
#[cfg(unix)]
use http_body_util::{BodyExt, Limited};
use hyper::body::Bytes;
use pill_proto::dictation::LocalRuntime;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};

use crate::dictation_runners as runners;

/// `0` keeps no model loaded: every recording runs its runner once.
pub const RESIDENT_ENV: &str = "PILL_LOCAL_STT_RESIDENT";

/// How long a resident runner may sit unused before it is reaped.
pub const RESIDENT_IDLE_TTL: Duration = Duration::from_secs(300);

/// How long a recording may be, in seconds, and Parakeet's worker still be
/// kept its whole [`RESIDENT_IDLE_TTL`] after it. ONNX Runtime keeps the most
/// it ever took, until the process ends, and that grows with the longest
/// recording: with the int8 model on Linux x86_64, 0.8 GiB loaded, 1.4 after
/// two of 30 s, 2.0 after two of 60 s, 3.2 after two of 120 s and 7.0 after
/// two of 315 s, short ones after it giving none of it back.
pub const RESIDENT_LONG_SECS: f64 = 60.0;

/// How long a worker may sit unused after a recording over
/// [`RESIDENT_LONG_SECS`]: past the gaps between one recording's segments,
/// and not much more. The next one loads as the member starts to speak.
pub const RESIDENT_LONG_TTL: Duration = Duration::from_secs(10);

/// How long a worker a mic press is to swap for a fresh one sits unused
/// first: past the moment between one recording's segments, so the next is
/// not kept waiting for a load, nor the fresh one swollen by it.
pub const RESIDENT_SWAP_AFTER: Duration = Duration::from_millis(500);

/// How long a resident runner may take to load its model and say so.
pub const RESIDENT_START_WITHIN: Duration = Duration::from_secs(20);

/// The least a resident runner is given over one recording before it is
/// taken to hang: a short recording's hang is caught this soon, leaving
/// the rest of the local model's own time for its runner run once.
pub const RESIDENT_RUN_LEAST: Duration = Duration::from_secs(30);

/// How many seconds a resident runner is given for each second of a
/// recording, past [`RESIDENT_RUN_LEAST`] (never past the time left).
pub const RESIDENT_RUN_PER_SECOND: u32 = 4;

/// How many seconds a slow machine may yet take to read each second of a
/// recording: [`RESIDENT_SPARE`] is kept back from a first reading only where
/// it still has this long. A busy machine took 0.8, and one twice as slow is
/// still no hang.
pub const RESIDENT_SLOW_PER_SECOND: u32 = 2;

/// What is kept back of the time left for a recording when its resident runner
/// hangs: [`FALLBACK_LEAST`](crate::dictation::FALLBACK_LEAST), for its runner
/// run once, and a moment to end the resident one in. Less than the worker
/// itself keeps ([`crate::dictation_worker::GAP_SPARE`]), so what it reads
/// again and ends when it means to is never cut short by it.
pub const RESIDENT_SPARE: Duration = Duration::from_secs(crate::dictation::FALLBACK_LEAST.as_secs() + 1);

/// How long a resident runner is given over a recording of `seconds`, with
/// `left` of the local model's own time left: [`RESIDENT_RUN_LEAST`] or
/// [`RESIDENT_RUN_PER_SECOND`] times its length, whichever is longer, but
/// never more than is left, less [`RESIDENT_SPARE`]: so one that hangs leaves
/// its runner run once the time to write the recording down.
///
/// Nothing is kept back where what remains would be less than
/// [`RESIDENT_RUN_LEAST`], or than [`RESIDENT_SLOW_PER_SECOND`] times its
/// length: with 119 s left, that is a recording over 51 s. A slow machine may
/// need all there is for one so long, and running out of it is no hang.
///
/// What Parakeet's worker says it reads again is given as long once more, from
/// then ([`run_again_within`]): with one time for all of it, 15 s read three
/// times (33 s in all) took up to 27 of its 60 s on a busy machine, and one a
/// little over twice as slow would be taken to hang.
pub fn run_within(seconds: f64, left: Duration) -> Duration {
    run_within_of(RESIDENT_RUN_LEAST, seconds, left)
}

/// [`run_within`], with `least` for [`RESIDENT_RUN_LEAST`].
fn run_within_of(least: Duration, seconds: f64, left: Duration) -> Duration {
    let within = by_length(least, RESIDENT_RUN_PER_SECOND, seconds).min(left);
    let spared = left.saturating_sub(RESIDENT_SPARE);
    if spared >= by_length(least, RESIDENT_SLOW_PER_SECOND, seconds) {
        within.min(spared)
    } else {
        within
    }
}

/// `per_second` for each of a recording's `seconds`, and at least `least`.
fn by_length(least: Duration, per_second: u32, seconds: f64) -> Duration {
    Duration::from_secs_f64((seconds.max(0.0) * f64::from(per_second)).min(86_400.0)).max(least)
}

/// How long a resident runner is given to read `seconds` of a recording again,
/// its first reading having taken `first`, with `left` of the local model's own
/// time left: [`RESIDENT_RUN_LEAST`] or [`RESIDENT_RUN_PER_SECOND`] times that
/// length, as [`run_within`], and [`RESIDENT_SPARE`] is kept back here too.
///
/// Nothing is kept back where that could not help: where the first reading
/// took longer than the runner run once would have, or where less than
/// [`RESIDENT_RUN_LEAST`] would be left to read it again in. A slow machine has
/// all the time there is, and running out of it is no hang.
pub fn run_again_within(seconds: f64, first: Duration, left: Duration) -> Duration {
    run_again_within_of(RESIDENT_RUN_LEAST, seconds, first, left)
}

/// [`run_again_within`], with `least` for [`RESIDENT_RUN_LEAST`].
fn run_again_within_of(least: Duration, seconds: f64, first: Duration, left: Duration) -> Duration {
    let within = by_length(least, RESIDENT_RUN_PER_SECOND, seconds).min(left);
    let spared = left.saturating_sub(RESIDENT_SPARE);
    if first <= crate::dictation::FALLBACK_LEAST && spared >= least {
        within.min(spared)
    } else {
        within
    }
}

/// How long a model whose resident runner failed is run once a recording
/// before its resident runner is tried again.
pub const RESIDENT_RETRY_AFTER: Duration = Duration::from_secs(600);

/// The longest socket path, in bytes: within macOS's 104-byte `sun_path`
/// (Linux's is 108) with room to spare.
pub const SOCK_PATH_MOST: usize = 96;

/// How often a starting `whisper-server` is asked whether it is ready.
const READY_EVERY: Duration = Duration::from_millis(50);

/// The most of a resident runner's standard error kept, to say why it ended.
const STDERR_KEPT: usize = 4096;

/// The most of an answer read from a resident runner.
const ANSWER_MOST: usize = 4 << 20;

/// Whether models are kept loaded: unless [`RESIDENT_ENV`] is `0`.
pub fn resident_on() -> bool {
    resident_on_of(std::env::var(RESIDENT_ENV).ok().as_deref())
}

/// [`resident_on`] for this setting.
pub fn resident_on_of(given: Option<&str>) -> bool {
    given.map(str::trim) != Some("0")
}

/// Everything a loaded model depends on: another of any of these is
/// another model, loaded afresh.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResidentKey {
    pub runtime: LocalRuntime,
    pub model_id: String,
    pub model_dir: PathBuf,
    /// The model's files as installed: their names, sums and sizes.
    pub files_fingerprint: String,
    /// The resident runner: the C library, or `whisper-server`.
    pub runner_path: PathBuf,
    pub threads: usize,
}

/// How a resident runner is started.
#[derive(Clone, Debug)]
pub enum Launch {
    Parakeet {
        /// `pill-dictation-worker`, or the hub's own program
        /// ([`crate::dictation::own_worker`]).
        worker: PathBuf,
        lib: PathBuf,
        encoder: PathBuf,
        decoder: PathBuf,
        joiner: PathBuf,
        tokens: PathBuf,
    },
    Whisper {
        server: PathBuf,
        model: PathBuf,
    },
}

/// A resident runner for one model: its key, and how it starts.
#[derive(Clone, Debug)]
pub struct ResidentSpec {
    pub key: ResidentKey,
    pub launch: Launch,
}

/// One recording, as its resident runner takes it.
#[derive(Clone, Copy)]
pub enum Input<'a> {
    /// Parakeet: mono samples in -1..=1.
    Samples { rate: u32, samples: &'a [f32] },
    /// Whisper: a 16 kHz mono WAV, its language (empty: the model's own
    /// choice) and a prompt of spellings (empty: none).
    Wav { wav: &'a [u8], language: &'a str, prompt: &'a str },
}

impl Input<'_> {
    /// How long the recording is, in seconds.
    pub fn seconds(&self) -> f64 {
        match self {
            Input::Samples { rate, samples } => samples.len() as f64 / f64::from((*rate).max(1)),
            // A 16 kHz mono 16-bit WAV: its bytes past the header.
            Input::Wav { wav, .. } => wav.len().saturating_sub(44) as f64 / 32_000.0,
        }
    }

    /// Whether its runner holds far more memory after it than a model
    /// loaded takes ([`RESIDENT_LONG_SECS`]): Parakeet's alone, which takes a
    /// recording whole. Whisper takes any in windows of 30 s.
    fn swells(&self) -> bool {
        matches!(self, Input::Samples { .. }) && self.seconds() > RESIDENT_LONG_SECS
    }
}

/// What a resident runner's standard error said last, kept apart.
type Said = Arc<Mutex<String>>;

fn drain(stderr: Option<tokio::process::ChildStderr>) -> Said {
    let said: Said = Arc::default();
    let Some(mut stderr) = stderr else { return said };
    let kept = said.clone();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 4096];
        loop {
            match stderr.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    let mut kept = kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    kept.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if kept.len() > STDERR_KEPT {
                        let cut = kept.len() - STDERR_KEPT;
                        let cut = (cut..kept.len()).find(|at| kept.is_char_boundary(*at)).unwrap_or(kept.len());
                        kept.drain(..cut);
                    }
                }
            }
        }
    });
    said
}

/// The last line a runner said that is not empty.
fn last_said(said: &Said) -> String {
    let said = said.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    said.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or("it said nothing").chars().take(300).collect()
}

/// A running resident runner.
enum Worker {
    Parakeet(ParakeetWorker),
    Whisper(WhisperServer),
}

impl Worker {
    async fn start(spec: &ResidentSpec, data: &Path, generation: u64) -> Result<Worker, String> {
        match &spec.launch {
            Launch::Parakeet { .. } => ParakeetWorker::start(spec).await.map(Worker::Parakeet),
            Launch::Whisper { server, model } => WhisperServer::start(server, model, spec.key.threads, data, generation).await.map(Worker::Whisper),
        }
    }

    /// One recording, with `left` of the local model's own time left.
    async fn transcribe(&mut self, input: &Input<'_>, left: Duration) -> Result<Progress, String> {
        match (self, input) {
            (Worker::Parakeet(worker), Input::Samples { rate, samples }) => worker.transcribe(*rate, samples, left).await,
            (Worker::Whisper(server), Input::Wav { wav, language, prompt }) => server.transcribe(wav, language, prompt).await.map(Progress::Said),
            _ => Err("a recording of the other kind".into()),
        }
    }

    /// What comes after [`Progress::Again`].
    async fn go_on(&mut self, input: &Input<'_>) -> Result<Progress, String> {
        match (self, input) {
            (Worker::Parakeet(worker), Input::Samples { rate, .. }) => worker.progress(*rate).await,
            _ => Err("a recording read once".into()),
        }
    }

    fn pid(&self) -> Option<u32> {
        match self {
            Worker::Parakeet(worker) => worker.child.id(),
            Worker::Whisper(server) => server.child.id(),
        }
    }

    fn sock(&self) -> Option<&Path> {
        match self {
            Worker::Parakeet(_) => None,
            Worker::Whisper(server) => Some(&server.place.sock),
        }
    }
}

/// What a resident runner says of a recording it was given.
enum Progress {
    /// Its words.
    Said(String),
    /// It is about to read this many seconds of it again, for its words to
    /// come after.
    Again(f64),
}

/// Parakeet's worker, its pipes.
struct ParakeetWorker {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    stdout: tokio::io::BufReader<tokio::process::ChildStdout>,
    said: Said,
    /// The next recording's id: each answer must carry its own, so one
    /// answer can never be read as another recording's.
    next_id: u64,
}

/// How many bytes of samples go down the worker's pipe at a time.
const SAMPLES_CHUNK: usize = 64 * 1024;

impl ParakeetWorker {
    async fn start(spec: &ResidentSpec) -> Result<ParakeetWorker, String> {
        let Launch::Parakeet { worker, lib, encoder, decoder, joiner, tokens } = &spec.launch else { return Err("not Parakeet".into()) };
        let mut command = runners::worker_command(worker, "--lib", lib);
        command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        let mut child = runners::spawn_retrying_busy(&mut command, None).await.map_err(|err| format!("the dictation worker did not start: {err}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return Err("the dictation worker has no pipes".into()) };
        let said = drain(child.stderr.take());
        let mut me = ParakeetWorker { child, stdin, stdout: tokio::io::BufReader::new(stdout), said, next_id: 1 };
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let init = serde_json::json!({
            "op": "init",
            "encoder": text(encoder),
            "decoder": text(decoder),
            "joiner": text(joiner),
            "tokens": text(tokens),
            "threads": spec.key.threads,
            "model_type": "nemo_transducer",
            "provider": "cpu",
        });
        let mut line = serde_json::to_vec(&init).map_err(|err| err.to_string())?;
        line.push(b'\n');
        me.send(&line).await?;
        me.answer().await.map(|_| me)
    }

    async fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let sent = async {
            self.stdin.write_all(bytes).await?;
            self.stdin.flush().await
        };
        sent.await.map_err(|err| format!("the dictation worker stopped listening ({err}): {}", last_said(&self.said)))
    }

    /// Its next answer: `ok` true, else what it said went wrong.
    async fn answer(&mut self) -> Result<Value, String> {
        let mut line = Vec::new();
        let n = (&mut self.stdout).take(ANSWER_MOST as u64).read_until(b'\n', &mut line).await.map_err(|err| err.to_string())?;
        if n == 0 {
            return Err(format!("the dictation worker ended: {}", last_said(&self.said)));
        }
        let said: Value = serde_json::from_slice(&line).map_err(|_| format!("the dictation worker answered something other than a JSON line: {}", last_said(&self.said)))?;
        if said["ok"] != true {
            return Err(format!("the dictation worker could not: {}", said["error"].as_str().unwrap_or("no reason given")));
        }
        Ok(said)
    }

    /// One recording: its header, its samples streamed down the pipe a
    /// chunk at a time (never a second copy of them all), then what it says
    /// of it ([`ParakeetWorker::progress`]). It is told how much time is
    /// `left`, so it reads no more of a long one again than there is time for.
    async fn transcribe(&mut self, rate: u32, samples: &[f32], left: Duration) -> Result<Progress, String> {
        let id = self.next_id;
        self.next_id += 1;
        let head = format!("{{\"op\":\"transcribe\",\"id\":{id},\"sample_rate\":{rate},\"samples\":{},\"again\":true,\"left_ms\":{}}}\n", samples.len(), left.as_millis());
        self.send(head.as_bytes()).await?;
        let mut chunk = Vec::with_capacity(SAMPLES_CHUNK);
        for part in samples.chunks(SAMPLES_CHUNK / 4) {
            chunk.clear();
            for s in part {
                chunk.extend_from_slice(&s.to_le_bytes());
            }
            let sent = self.stdin.write_all(&chunk).await;
            sent.map_err(|err| format!("the dictation worker stopped listening ({err}): {}", last_said(&self.said)))?;
        }
        self.send(&[]).await?;
        self.progress(rate).await
    }

    /// What it says next of the recording it was given last, which came at
    /// `rate`: its words, or that it reads some of it again. A line carrying
    /// any other id is a broken stream.
    async fn progress(&mut self, rate: u32) -> Result<Progress, String> {
        let (id, said) = (self.next_id - 1, self.answer().await?);
        if said["id"].as_u64() != Some(id) {
            return Err(format!("the dictation worker answered recording {} when {id} was asked: its stream is out of step", said["id"]));
        }
        if let Some(samples) = said["again"].as_u64() {
            return Ok(Progress::Again(samples as f64 / f64::from(rate.max(1))));
        }
        for line in noted(&said) {
            eprintln!("pill-hub: dictation: {line}");
        }
        Ok(Progress::Said(said["text"].as_str().unwrap_or_default().trim().to_owned()))
    }
}

/// How many of an answer's notes the hub's log takes, and how many characters
/// of each: the worker says two at most, each a sentence.
const NOTES_MOST: usize = 4;
const NOTE_CHARS: usize = 300;

/// What the hub's log says of a recording the worker answered so, a line each:
/// how many halves were left out of its words, and why words were kept that
/// were to be read again ([`crate::dictation_worker::Words::notes`]), never the
/// words. Nothing where it says neither, as a worker from before them. They are
/// of a recording that has its words, so they are never with what a runner said
/// before it failed ([`last_said`]).
fn noted(said: &Value) -> Vec<String> {
    let dropped = said["dropped"].as_u64().filter(|n| *n > 0).map(halves_dropped);
    let notes = said["notes"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let notes = notes.map(|note| note.split(|c: char| c.is_control() || c.is_whitespace()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ").chars().take(NOTE_CHARS).collect::<String>());
    dropped.into_iter().chain(notes.filter(|note| !note.is_empty()).take(NOTES_MOST)).collect()
}

/// What the hub's log says where `dropped` halves of a recording that has the
/// words of its halves had some the model was not sure of
/// ([`crate::dictation_worker::joined`]): how many, never the words.
pub(crate) fn halves_dropped(dropped: u64) -> String {
    format!("a recording was read again in two halves, {dropped} of them left out: the model was not sure of its words")
}

/// Held while a socket's folder is made and claimed, and while one is let
/// go of: the folder outside the hub's is shared by all of this process's
/// (and no other's), so an old server's reaping never removes it between a
/// new one's making it and claiming it.
static SOCK_FOLDER: Mutex<()> = Mutex::new(());

/// Where one `whisper-server` has its socket, claimed before it is started
/// by its pid file (empty until there is a pid): a folder with a claim in it
/// is not empty, so no other server's end removes it, however long this one
/// takes to start. Dropped, the socket, the pid file and, once empty, any
/// folder made for it are removed.
struct SockPlace {
    sock: PathBuf,
    /// `w-<n>.pid` beside the socket: how a hub killed before it could reap
    /// it finds it again as it starts ([`crate::dictation_runners::sweep`]).
    pid_file: PathBuf,
    /// The folder made for the socket outside the hub's, when its own path
    /// was too long.
    own_dir: Option<PathBuf>,
}

impl SockPlace {
    fn claim(data: &Path, generation: u64) -> Result<SockPlace, String> {
        let _folder = SOCK_FOLDER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (sock, own_dir) = sock_path(data, generation)?;
        let pid_file = sock.with_extension("pid");
        let _ = std::fs::remove_file(&sock);
        let claimed = std::fs::write(&pid_file, b"").map_err(|err| format!("{}: {err}", pid_file.display()));
        if let (Err(_), Some(dir)) = (&claimed, &own_dir) {
            let _ = std::fs::remove_dir(dir);
        }
        claimed.map(|()| SockPlace { sock, pid_file, own_dir })
    }
}

impl Drop for SockPlace {
    fn drop(&mut self) {
        let _folder = SOCK_FOLDER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = std::fs::remove_file(&self.sock);
        let _ = std::fs::remove_file(&self.pid_file);
        if let Some(dir) = &self.own_dir {
            // Only once empty: another resident runner of this hub's may
            // have its socket there, or be starting.
            let _ = std::fs::remove_dir(dir);
        }
    }
}

/// `whisper-server` on its Unix socket: killed, then its place let go of,
/// once dropped.
struct WhisperServer {
    child: tokio::process::Child,
    place: SockPlace,
    said: Said,
}

impl WhisperServer {
    async fn start(server: &Path, model: &Path, threads: usize, data: &Path, generation: u64) -> Result<WhisperServer, String> {
        let place = SockPlace::claim(data, generation)?;
        let mut command = tokio::process::Command::new(server);
        command.arg("-m").arg(model).arg("-t").arg(threads.to_string()).arg("--host").arg(&place.sock).arg("-nt");
        crate::keys::kek::scrub(command.as_std_mut());
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        let mut child = spawn_dying_with_the_hub(command).await.map_err(|err| format!("whisper-server did not start: {err}"))?;
        let said = drain(child.stderr.take());
        if let Some(pid) = child.id() {
            let _ = std::fs::write(&place.pid_file, format!("{pid}\n"));
        }
        let mut me = WhisperServer { child, place, said };
        loop {
            if let Ok(Some(status)) = me.child.try_wait() {
                return Err(format!("whisper-server ended as it started ({status}): {}", last_said(&me.said)));
            }
            if me.place.sock.exists() {
                let health = hyper::Request::get("/health").header("host", "localhost").body(Full::new(Bytes::new())).map_err(|err| err.to_string())?;
                if let Ok((status, _)) = over_socket(&me.place.sock, health).await {
                    if status == hyper::StatusCode::OK {
                        return Ok(me);
                    }
                }
            }
            tokio::time::sleep(READY_EVERY).await;
        }
    }

    async fn transcribe(&mut self, wav: &[u8], language: &str, prompt: &str) -> Result<String, String> {
        let boundary = format!("pill-{}", crate::keys::random_hex(12)?);
        let mut body = Vec::with_capacity(wav.len() + 1024);
        let mut field = |name: &str, value: &str| body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
        field("response_format", "json");
        field("temperature", "0.0");
        if !language.is_empty() {
            field("language", language);
        }
        if !prompt.is_empty() {
            field("prompt", prompt);
        }
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
        body.extend_from_slice(wav);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let request = hyper::Request::post("/inference")
            .header("host", "localhost")
            .header("content-type", format!("multipart/form-data; boundary={boundary}"))
            .body(Full::new(Bytes::from(body)))
            .map_err(|err| err.to_string())?;
        let (status, answer) = over_socket(&self.place.sock, request).await.map_err(|why| format!("whisper-server: {why}: {}", last_said(&self.said)))?;
        if !status.is_success() {
            return Err(format!("whisper-server answered {status}: {}", String::from_utf8_lossy(&answer).chars().take(300).collect::<String>()));
        }
        let said: Value = serde_json::from_slice(&answer).map_err(|_| "whisper-server answered something other than JSON".to_owned())?;
        if let Some(error) = said["error"].as_str() {
            return Err(format!("whisper-server could not: {error}"));
        }
        let text = said["text"].as_str().ok_or("whisper-server's answer holds no text")?;
        Ok(crate::dictation::runner_text(text))
    }
}

impl Drop for WhisperServer {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// Starts `command` so that, on Linux, the kernel ends it (`SIGTERM`) once
/// the hub is gone, however it went (`SIGKILL`, out of memory): never left
/// holding a model. Elsewhere, its pid file is how the next hub finds it.
#[cfg(target_os = "linux")]
async fn spawn_dying_with_the_hub(mut command: tokio::process::Command) -> std::io::Result<tokio::process::Child> {
    let Some(spawner) = death_signal::spawner() else {
        // No thread to tie it to: started without the signal, left to its
        // pid file as elsewhere.
        return runners::spawn_retrying_busy(&mut command, None).await;
    };
    death_signal::arm(&mut command);
    runners::retrying_busy(|| death_signal::spawn_on(spawner, &mut command), None).await
}

#[cfg(not(target_os = "linux"))]
async fn spawn_dying_with_the_hub(mut command: tokio::process::Command) -> std::io::Result<tokio::process::Child> {
    runners::spawn_retrying_busy(&mut command, None).await
}

/// `PR_SET_PDEATHSIG` follows the thread that forks, not its process, and no
/// thread of the runtime is sure to last: a worker whose tasks
/// `block_in_place` handed to another thread ends once idle. So what is to
/// end with the hub is forked on one thread that never ends.
#[cfg(target_os = "linux")]
mod death_signal {
    use std::sync::{mpsc, OnceLock};
    use tokio::process::{Child, Command};

    pub(super) struct Job {
        runtime: tokio::runtime::Handle,
        command: Command,
        reply: mpsc::SyncSender<(Command, std::io::Result<Child>)>,
    }

    /// The thread to fork on, started once and never ended (its sender lives
    /// in a static). None when it could not start.
    pub(super) fn spawner() -> Option<&'static mpsc::Sender<Job>> {
        static SPAWNER: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();
        let start = || {
            let (sender, jobs) = mpsc::channel::<Job>();
            let run = move || {
                for Job { runtime, mut command, reply } in jobs {
                    let _entered = runtime.enter();
                    // A panic here would end the thread, and with it every
                    // child it started.
                    let spawned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| command.spawn()));
                    let _ = reply.send((command, spawned.unwrap_or_else(|_| Err(std::io::Error::other("starting it panicked")))));
                }
            };
            let started = std::thread::Builder::new().name("pill-stt-spawner".into()).spawn(run);
            started.map_err(|err| eprintln!("pill-hub: dictation: no thread to start whisper-server on ({err}): it starts without a death signal")).ok().map(|_| sender)
        };
        SPAWNER.get_or_init(start).as_ref()
    }

    /// Has the kernel end `command`'s child once the thread that forks it
    /// ends: only ever started by [`spawn_on`]. The hub may be gone already
    /// as the child starts; then it never runs.
    pub(super) fn arm(command: &mut Command) {
        let parent = std::process::id();
        // SAFETY: only async-signal-safe calls (prctl, getppid) between fork
        // and exec.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM as libc::c_ulong) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    // The hub ended as it started. No allocation after fork.
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
    }

    /// Spawns `command` on `spawner`, as a child of the caller's runtime.
    pub(super) fn spawn_on(spawner: &mpsc::Sender<Job>, command: &mut Command) -> std::io::Result<Child> {
        let gone = || std::io::Error::other("the thread it starts on is gone");
        let (reply, answer) = mpsc::sync_channel(1);
        let job = Job { runtime: tokio::runtime::Handle::current(), command: std::mem::replace(command, Command::new("")), reply };
        spawner.send(job).map_err(|_| gone())?;
        let (returned, spawned) = answer.recv().map_err(|_| gone())?;
        *command = returned;
        spawned
    }
}

/// Windows has no `whisper-server` socket yet: the resident runner fails
/// closed there.
#[cfg(windows)]
async fn over_socket(sock: &Path, _request: hyper::Request<Full<Bytes>>) -> Result<(hyper::StatusCode, Bytes), String> {
    Err(format!("{}: {NOT_ON_WINDOWS}", sock.display()))
}

/// Why the resident runner does not run on Windows.
#[cfg(windows)]
const NOT_ON_WINDOWS: &str = "the local dictation resident server is not supported on Windows yet";

/// One HTTP/1.1 exchange over the Unix socket at `sock`.
#[cfg(unix)]
async fn over_socket(sock: &Path, request: hyper::Request<Full<Bytes>>) -> Result<(hyper::StatusCode, Bytes), String> {
    let stream = tokio::net::UnixStream::connect(sock).await.map_err(|err| format!("{}: {err}", sock.display()))?;
    let (mut sender, conn) = hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream)).await.map_err(|err| err.to_string())?;
    let driving = tokio::spawn(conn);
    let exchanged = async {
        let response = sender.send_request(request).await.map_err(|err| err.to_string())?;
        let status = response.status();
        let body = Limited::new(response.into_body(), ANSWER_MOST).collect().await.map_err(|err| err.to_string())?.to_bytes();
        Ok::<_, String>((status, body))
    }
    .await;
    driving.abort();
    exchanged
}

/// Where a `whisper-server`'s socket is made, and the folder made for it
/// when that is not the hub's own: `<data>/dictation/run/w-<n>.sock` when
/// that path is at most [`SOCK_PATH_MOST`] bytes, else
/// `<temp>/pill-stt-<uid>-<pid>/w-<n>.sock`. Either folder is made `0700`
/// and checked to be a folder of this user's (never a link), so no other
/// user of the machine can reach the socket in it. Windows has none yet.
#[cfg(windows)]
pub fn sock_path(_data: &Path, _generation: u64) -> Result<(PathBuf, Option<PathBuf>), String> {
    Err(NOT_ON_WINDOWS.into())
}

/// Where a `whisper-server`'s socket is made (Unix).
#[cfg(unix)]
pub fn sock_path(data: &Path, generation: u64) -> Result<(PathBuf, Option<PathBuf>), String> {
    let name = format!("w-{generation}.sock");
    let run = runners::run_dir(data);
    let fits = |path: &Path| path.to_str().is_some_and(|text| text.len() <= SOCK_PATH_MOST);
    if fits(&run.join(&name)) {
        private_dir(&run)?;
        return Ok((run.join(name), None));
    }
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    let leaf = format!("pill-stt-{uid}-{}", std::process::id());
    for base in [std::env::temp_dir(), PathBuf::from("/tmp")] {
        let dir = base.join(&leaf);
        if fits(&dir.join(&name)) {
            private_dir(&dir)?;
            return Ok((dir.join(name), Some(dir)));
        }
    }
    Err(format!("no folder for whisper-server's socket has a path of at most {SOCK_PATH_MOST} bytes"))
}

/// A folder only this user may enter: made `0700`, or one already there
/// that is this user's folder (never a link), made `0700`.
#[cfg(unix)]
fn private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(format!("{}: {err}", dir.display())),
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != uid {
        return Err(format!("{} is not a folder of this user's", dir.display()));
    }
    if meta.permissions().mode() & 0o777 != 0o700 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    Ok(())
}

// --------------------------------------------------------------- pool

type Loaded = Arc<tokio::sync::Mutex<Option<Worker>>>;

/// How a load ended.
enum LoadOutcome {
    Loaded,
    /// Reaped, or another model asked for, while it loaded.
    Superseded,
    /// It did not start: counted against the model ([`RESIDENT_RETRY_AFTER`]).
    Failed(String),
}

/// What a recording waiting on a load that was reaped meanwhile is told.
const SUPERSEDED: &str = "reaped while it loaded";
type Done = tokio::sync::watch::Receiver<Option<Result<(), String>>>;

enum Phase {
    Empty,
    Loading(Done),
    /// `swollen`: it wrote down a recording that [`Input::swells`] it.
    /// `pressed`: a warm came while a recording had it, not answered yet.
    Ready { worker: Loaded, last_used: Instant, swollen: bool, pressed: bool },
}

/// Whether a recording has this runner, or is about to: each takes its own
/// hold of it with the slot locked ([`ResidentPool::ready`]), so with the slot
/// locked and none held, none is.
fn in_use(worker: &Loaded) -> bool {
    Arc::strong_count(worker) > 1
}

struct Slot {
    generation: u64,
    key: Option<ResidentKey>,
    phase: Phase,
}

struct Inner {
    data: PathBuf,
    worker: Option<PathBuf>,
    idle_ttl: Duration,
    long_ttl: Duration,
    start_within: Duration,
    /// [`RESIDENT_RUN_LEAST`], or a test's own.
    run_least: Duration,
    slot: Mutex<Slot>,
    generations: AtomicU64,
    /// Models whose resident runner failed, and when.
    failed: Mutex<HashMap<ResidentKey, Instant>>,
}

impl Inner {
    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// How a resident runner stands, for tests and the hub's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResidentView {
    pub key: ResidentKey,
    /// `loading` or `ready`.
    pub phase: &'static str,
    pub pid: Option<u32>,
    pub sock: Option<PathBuf>,
}

/// The hub's one resident slot.
pub struct ResidentPool {
    inner: Arc<Inner>,
}

impl ResidentPool {
    /// A pool keeping its sockets under `data`, starting Parakeet's worker
    /// as `worker` (none: Parakeet is never kept loaded).
    pub fn new(data: PathBuf, worker: Option<PathBuf>) -> ResidentPool {
        ResidentPool::with_times(data, worker, RESIDENT_IDLE_TTL, RESIDENT_LONG_TTL, RESIDENT_START_WITHIN)
    }

    /// [`ResidentPool::new`], reaping after `idle_ttl`, or `long_ttl` after a
    /// long recording, and giving a start `start_within`.
    pub fn with_times(data: PathBuf, worker: Option<PathBuf>, idle_ttl: Duration, long_ttl: Duration, start_within: Duration) -> ResidentPool {
        ResidentPool {
            inner: Arc::new(Inner {
                data,
                worker,
                idle_ttl,
                long_ttl,
                start_within,
                run_least: RESIDENT_RUN_LEAST,
                slot: Mutex::new(Slot { generation: 0, key: None, phase: Phase::Empty }),
                generations: AtomicU64::new(1),
                failed: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Giving each run `least` in place of [`RESIDENT_RUN_LEAST`]: for a pool
    /// just made.
    pub fn with_run_least(mut self, least: Duration) -> ResidentPool {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.run_least = least;
        }
        self
    }

    /// The program Parakeet's worker is run as, if Parakeet is kept loaded.
    pub fn worker(&self) -> Option<&Path> {
        self.inner.worker.as_deref()
    }

    /// The hub's folder, where sockets are made.
    pub fn data(&self) -> &Path {
        &self.inner.data
    }

    /// Whether this model's resident runner failed a moment ago.
    pub fn failed_recently(&self, key: &ResidentKey) -> bool {
        let mut failed = self.inner.failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        failed.retain(|_, at| at.elapsed() < RESIDENT_RETRY_AFTER);
        failed.contains_key(key)
    }

    fn mark_failed(&self, key: &ResidentKey) {
        self.inner.failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.clone(), Instant::now());
    }

    /// Readies `spec`'s model: one loaded already is kept (its idle time
    /// begun again), one loading is that same load, anything else is
    /// reaped and the model loaded in the background. One a long recording
    /// left swollen is loaded afresh too, else it would be reaped as the
    /// member speaks: at once, or, where a recording has it, once that one is
    /// written down ([`RESIDENT_SWAP_AFTER`]). Never waits for the load.
    /// Whether it is loaded or loading now.
    pub fn warm(&self, spec: ResidentSpec) -> bool {
        if self.failed_recently(&spec.key) {
            return false;
        }
        let mut slot = self.inner.slot();
        if slot.key.as_ref() == Some(&spec.key) {
            match &mut slot.phase {
                Phase::Ready { worker, swollen: true, .. } if !in_use(worker) => {}
                Phase::Ready { worker, last_used, pressed, .. } => {
                    *last_used = Instant::now();
                    *pressed = in_use(worker);
                    return true;
                }
                Phase::Loading(_) => return true,
                Phase::Empty => {}
            }
        }
        self.start_locked(&mut slot, spec);
        true
    }

    /// Reaps whatever is in the slot and starts loading `spec`'s model in
    /// the background: what says once it is loaded.
    fn start_locked(&self, slot: &mut Slot, spec: ResidentSpec) -> Done {
        let was = std::mem::replace(&mut slot.phase, Phase::Empty);
        reap_phase(was);
        let generation = self.inner.generations.fetch_add(1, Ordering::Relaxed);
        let (said, done) = tokio::sync::watch::channel(None);
        slot.generation = generation;
        slot.key = Some(spec.key.clone());
        slot.phase = Phase::Loading(done.clone());
        let weak = Arc::downgrade(&self.inner);
        let (data, start_within) = (self.inner.data.clone(), self.inner.start_within);
        tokio::spawn(async move {
            let started = match tokio::time::timeout(start_within, Worker::start(&spec, &data, generation)).await {
                Ok(started) => started,
                Err(_) => Err(format!("the resident runner did not load within {} s", start_within.as_secs())),
            };
            let Some(inner) = weak.upgrade() else { return };
            let outcome = {
                let mut slot = inner.slot();
                if slot.generation != generation {
                    // Reaped, or another model asked for, while it loaded:
                    // dropped quietly, never counted against the model.
                    drop(started);
                    LoadOutcome::Superseded
                } else {
                    match started {
                        Ok(worker) => {
                            slot.phase = Phase::Ready { worker: Arc::new(tokio::sync::Mutex::new(Some(worker))), last_used: Instant::now(), swollen: false, pressed: false };
                            LoadOutcome::Loaded
                        }
                        Err(why) => {
                            slot.phase = Phase::Empty;
                            slot.key = None;
                            LoadOutcome::Failed(why)
                        }
                    }
                }
            };
            let said_back = match outcome {
                LoadOutcome::Loaded => {
                    reap_when_idle(Arc::downgrade(&inner), generation);
                    Ok(())
                }
                LoadOutcome::Superseded => Err(SUPERSEDED.to_owned()),
                LoadOutcome::Failed(why) => {
                    eprintln!("pill-hub: dictation: the {} resident runner did not load: {why}", spec.key.runtime.key());
                    inner.failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(spec.key.clone(), Instant::now());
                    Err(why)
                }
            };
            said.send_replace(Some(said_back));
        });
        done
    }

    /// The loaded runner for `spec`, loading it (or waiting for the load
    /// under way) first: and whether it was loaded already (`warm`).
    async fn ready(&self, spec: &ResidentSpec) -> Result<(Loaded, u64, bool), String> {
        let mut done = {
            let mut slot = self.inner.slot();
            match (&slot.phase, slot.key.as_ref() == Some(&spec.key)) {
                (Phase::Ready { worker, .. }, true) => return Ok((worker.clone(), slot.generation, true)),
                (Phase::Loading(done), true) => done.clone(),
                _ => self.start_locked(&mut slot, spec.clone()),
            }
        };
        let loaded = match done.wait_for(Option::is_some).await {
            Ok(said) => said.clone().unwrap_or_else(|| Err("reaped while it loaded".into())),
            Err(_) => Err("reaped while it loaded".into()),
        };
        loaded?;
        let slot = self.inner.slot();
        match (&slot.phase, slot.key.as_ref() == Some(&spec.key)) {
            (Phase::Ready { worker, .. }, true) => Ok((worker.clone(), slot.generation, false)),
            _ => Err("reaped as it loaded".into()),
        }
    }

    /// One recording written down by `spec`'s resident runner, loaded
    /// first if it is not (or waited for, if it is loading), all by
    /// `deadline`: the words, and whether it was loaded already. The run
    /// itself is given [`run_within`] its length, and what of it is read again
    /// as long for its own, from then ([`run_again_within`]). A failure reaps
    /// it, and it is not tried again for this model for a while, unless all it
    /// lacked was the time left. A recording given up on by its caller part way
    /// (its future dropped: the client gone, the local model's own time up)
    /// reaps it too, never counted against the model: a stream left with
    /// an answer unread is never used again.
    pub async fn transcribe(&self, spec: &ResidentSpec, input: Input<'_>, deadline: Instant) -> Result<(String, bool), String> {
        if self.failed_recently(&spec.key) {
            return Err("its resident runner failed a moment ago".into());
        }
        let left = deadline.saturating_duration_since(Instant::now());
        let (worker, generation, warm) = match tokio::time::timeout(left, self.ready(spec)).await {
            Ok(ready) => ready?,
            Err(_) => return Err(format!("the resident runner did not load within the {} s left", left.as_secs())),
        };
        let held = worker.lock().await;
        // Armed until the exchange ends: dropped part way, it reaps.
        let mut guard = Exchange { held: Some(held), pool: self, generation };
        let said = {
            let Some(running) = guard.held.as_mut().and_then(|held| held.as_mut()) else { return Err("reaped before it was used".into()) };
            let (begun, least) = (Instant::now(), self.inner.run_least);
            let mut left = deadline.saturating_duration_since(begun);
            let mut within = run_within_of(least, input.seconds(), left);
            let mut progress = tokio::time::timeout(within, running.transcribe(&input, left)).await;
            loop {
                match progress {
                    Ok(Ok(Progress::Said(text))) => break Ok(text),
                    Ok(Ok(Progress::Again(seconds))) => {
                        left = deadline.saturating_duration_since(Instant::now());
                        within = run_again_within_of(least, seconds, begun.elapsed(), left);
                        progress = tokio::time::timeout(within, running.go_on(&input)).await;
                    }
                    Ok(Err(why)) => break Err((why, true)),
                    // Given all the time left, it was slow rather than hung:
                    // not counted against the model.
                    Err(_) => break Err((format!("the resident runner took over {} s", within.as_secs()), within < left)),
                }
            }
        };
        let mut held = guard.held.take().expect("held until here");
        drop(guard);
        match said {
            Ok(text) => {
                drop(held);
                let mut slot = self.inner.slot();
                // This recording's own hold of it, let go of with the slot
                // locked: a warm sees it in use, or sees what it left.
                drop(worker);
                if slot.generation == generation {
                    if let Phase::Ready { worker, last_used, swollen, pressed } = &mut slot.phase {
                        *last_used = Instant::now();
                        if input.swells() && !std::mem::replace(swollen, true) {
                            // The one waiting out the longer time sleeps past this one.
                            reap_when_idle(Arc::downgrade(&self.inner), generation);
                        }
                        if !in_use(worker) {
                            *pressed &= *swollen;
                            if *pressed {
                                swap_when_idle(Arc::downgrade(&self.inner), generation, spec.clone());
                            }
                        }
                    }
                }
                Ok((text, warm))
            }
            Err((why, its_fault)) => {
                held.take();
                drop(held);
                self.reap_generation(generation);
                if its_fault {
                    self.mark_failed(&spec.key);
                }
                Err(why)
            }
        }
    }

    fn reap_generation(&self, generation: u64) {
        let mut slot = self.inner.slot();
        if slot.generation == generation {
            reap_slot(&mut slot);
        }
    }

    /// Reaps the resident runner, whatever model it holds.
    pub fn evict(&self) {
        reap_slot(&mut self.inner.slot());
    }

    /// Reaps the resident runner unless it holds `keep`'s model.
    pub fn evict_unless(&self, keep: Option<&str>) {
        let mut slot = self.inner.slot();
        if slot.key.as_ref().is_some_and(|key| Some(key.model_id.as_str()) != keep) {
            reap_slot(&mut slot);
        }
    }

    /// Reaps the resident runner if it holds `id`'s model.
    pub fn evict_model(&self, id: &str) {
        let mut slot = self.inner.slot();
        if slot.key.as_ref().is_some_and(|key| key.model_id == id) {
            reap_slot(&mut slot);
        }
    }

    /// How the slot stands: none when empty.
    pub fn view(&self) -> Option<ResidentView> {
        let slot = self.inner.slot();
        let key = slot.key.clone()?;
        match &slot.phase {
            Phase::Empty => None,
            Phase::Loading(_) => Some(ResidentView { key, phase: "loading", pid: None, sock: None }),
            Phase::Ready { worker, .. } => {
                let (pid, sock) = match worker.try_lock() {
                    Ok(held) => (held.as_ref().and_then(Worker::pid), held.as_ref().and_then(|w| w.sock().map(Path::to_path_buf))),
                    Err(_) => (None, None),
                };
                Some(ResidentView { key, phase: "ready", pid, sock })
            }
        }
    }
}

/// A recording's exchange with a loaded runner: dropped while still holding
/// it (its future dropped part way), the runner is killed and its slot
/// emptied at once.
struct Exchange<'a> {
    held: Option<tokio::sync::MutexGuard<'a, Option<Worker>>>,
    pool: &'a ResidentPool,
    generation: u64,
}

impl Drop for Exchange<'_> {
    fn drop(&mut self) {
        if let Some(mut held) = self.held.take() {
            held.take();
            drop(held);
            self.pool.reap_generation(self.generation);
        }
    }
}

/// Empties a slot, reaping what it held.
fn reap_slot(slot: &mut Slot) {
    slot.key = None;
    // Any load under way ends as another generation's (they count from 1).
    slot.generation = 0;
    reap_phase(std::mem::replace(&mut slot.phase, Phase::Empty));
}

/// Reaps a loaded runner now where no recording holds it, else as soon as
/// that recording lets it go (the last hold of it drops it).
fn reap_phase(phase: Phase) {
    if let Phase::Ready { worker, .. } = phase {
        if let Ok(mut held) = worker.try_lock() {
            held.take();
        }
    }
}

/// Swaps generation `generation`, swollen and [`Phase::Ready`]'s `pressed`,
/// for a fresh one if it goes unused for [`RESIDENT_SWAP_AFTER`] from now: the
/// member is speaking already, and it is loaded by the time they stop. Taken
/// by another recording first, it is swapped after that one.
fn swap_when_idle(inner: Weak<Inner>, generation: u64, spec: ResidentSpec) {
    tokio::spawn(async move {
        tokio::time::sleep(RESIDENT_SWAP_AFTER).await;
        let Some(inner) = inner.upgrade() else { return };
        let pool = ResidentPool { inner };
        let mut slot = pool.inner.slot();
        let idle = match &slot.phase {
            Phase::Ready { worker, last_used, .. } => !in_use(worker) && last_used.elapsed() >= RESIDENT_SWAP_AFTER,
            _ => false,
        };
        if slot.generation == generation && idle {
            pool.start_locked(&mut slot, spec);
        }
    });
}

/// Reaps generation `generation` once it has gone unused for as long as it
/// may: [`RESIDENT_IDLE_TTL`], or [`RESIDENT_LONG_TTL`] where it is swollen.
fn reap_when_idle(inner: Weak<Inner>, generation: u64) {
    tokio::spawn(async move {
        loop {
            let wait = {
                let Some(inner) = inner.upgrade() else { return };
                let mut slot = inner.slot();
                if slot.generation != generation {
                    return;
                }
                let Phase::Ready { worker, last_used, swollen, .. } = &slot.phase else { return };
                let ttl = if *swollen { inner.long_ttl.min(inner.idle_ttl) } else { inner.idle_ttl };
                let idle = last_used.elapsed();
                if idle >= ttl && !in_use(worker) {
                    let after = if *swollen { " after a long recording" } else { "" };
                    eprintln!("pill-hub: dictation: the {} resident runner was idle {} s{after}: reaped", slot.key.as_ref().map(|k| k.runtime.key()).unwrap_or("-"), idle.as_secs());
                    reap_slot(&mut slot);
                    return;
                }
                ttl.saturating_sub(idle).max(Duration::from_millis(50))
            };
            tokio::time::sleep(wait).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One at a time in the folder this process's sockets share when their
    /// own path is too long (`cargo test` runs tests side by side).
    #[cfg(unix)]
    static SHARED_FOLDER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn models_are_kept_loaded_unless_told_not_to() {
        assert!(resident_on_of(None) && resident_on_of(Some("1")) && resident_on_of(Some("")));
        assert!(!resident_on_of(Some("0")) && !resident_on_of(Some(" 0 ")));
    }

    /// The worker's notes are each a line of the hub's log, after how many
    /// halves were left out, and no more of them than it ever says. An answer
    /// without any, as an older worker's, or with something else there, has none.
    #[test]
    fn an_answers_notes_are_lines_of_the_log() {
        let kept = "a short recording could not be read again, so its words are kept: it broke";
        for (said, lines) in [
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret." }), vec![]),
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret.", "dropped": 0, "notes": [] }), vec![]),
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret.", "notes": "not a list" }), vec![]),
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret.", "notes": [1, null, " \n"] }), vec![]),
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret.", "dropped": 1 }), vec![halves_dropped(1)]),
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret.", "notes": [kept] }), vec![kept.to_owned()]),
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret.", "dropped": 1, "notes": ["one\n\u{1b}line", kept] }), vec![halves_dropped(1), "one line".into(), kept.into()]),
            (serde_json::json!({ "ok": true, "id": 1, "text": "Secret.", "notes": vec!["x".repeat(NOTE_CHARS + 1); NOTES_MOST + 1] }), vec!["x".repeat(NOTE_CHARS); NOTES_MOST]),
        ] {
            assert_eq!(noted(&said), lines, "{said}");
        }
    }

    /// Only Parakeet's worker holds more after a longer recording, and only
    /// past a minute of it.
    #[test]
    fn only_a_long_recording_swells_parakeets_worker() {
        let samples = vec![0.0f32; 61 * 16_000];
        let wav = vec![0u8; 44 + 600 * 32_000];
        assert!(Input::Samples { rate: 16_000, samples: &samples }.swells());
        assert!(!Input::Samples { rate: 16_000, samples: &samples[..60 * 16_000] }.swells());
        assert!(!Input::Wav { wav: &wav, language: "", prompt: "" }.swells());
    }

    #[cfg(unix)]
    /// A socket's path is the hub's own folder's when short enough, else a
    /// folder of its own in the temporary folder; either is `0700` and the
    /// path fits macOS's `sun_path`.
    #[test]
    fn a_socket_is_made_in_a_private_folder_its_path_short_enough() {
        use std::os::unix::fs::PermissionsExt as _;
        let short = std::env::temp_dir().join(format!("pill-res-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&short);
        let (sock, own) = sock_path(&short, 7).unwrap();
        assert_eq!(sock, runners::run_dir(&short).join("w-7.sock"));
        assert!(own.is_none());
        assert_eq!(std::fs::metadata(runners::run_dir(&short)).unwrap().permissions().mode() & 0o777, 0o700);
        // A folder already there, too open: made private.
        std::fs::set_permissions(runners::run_dir(&short), std::fs::Permissions::from_mode(0o755)).unwrap();
        sock_path(&short, 8).unwrap();
        assert_eq!(std::fs::metadata(runners::run_dir(&short)).unwrap().permissions().mode() & 0o777, 0o700);
        let _shared = SHARED_FOLDER.blocking_lock();
        let long = short.join("a".repeat(100));
        let (sock, own) = sock_path(&long, 9).unwrap();
        assert!(sock.to_str().unwrap().len() <= SOCK_PATH_MOST, "{}", sock.display());
        let own = own.unwrap();
        assert!(sock.starts_with(&own) && sock.ends_with("w-9.sock"));
        assert_eq!(std::fs::metadata(&own).unwrap().permissions().mode() & 0o777, 0o700);
        let _ = std::fs::remove_dir(&own);
        // A link where the folder should be is refused.
        let linked = short.join("linked");
        std::fs::create_dir_all(linked.join("dictation")).unwrap();
        std::os::unix::fs::symlink("/tmp", linked.join("dictation/run")).unwrap();
        assert!(sock_path(&linked, 1).unwrap_err().contains("not a folder of this user's"));
        let _ = std::fs::remove_dir_all(&short);
    }

    /// A `whisper-server` busy as it is first run (`ETXTBSY`) finds the
    /// folder for its socket still there once it runs, though an older one
    /// sharing that folder was reaped meanwhile. Whether it then ends or is
    /// given up on while still busy, nothing of it is left.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_reaped_server_leaves_the_shared_folder_to_one_still_starting() {
        use std::os::unix::fs::PermissionsExt as _;
        let _shared = SHARED_FOLDER.lock().await;
        let scratch = std::env::temp_dir().join(format!("pill-res-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        // Says whether its socket's folder is there, in the file it is given
        // as its model: `-m <model> -t <threads> --host <sock>`.
        let server = scratch.join("whisper-server");
        std::fs::write(&server, "#!/bin/sh\nif [ -d \"${6%/*}\" ]; then echo kept; else echo gone; fi > \"$2\"\nexit 3\n").unwrap();
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
        let busy = std::fs::OpenOptions::new().append(true).open(&server).unwrap();
        let said = scratch.join("said");
        let long = scratch.join("a".repeat(100));

        let older = SockPlace::claim(&long, 1).unwrap();
        let shared = older.own_dir.clone().unwrap();
        // Given up on while busy: its claim goes with it, the older's stays.
        let given_up = tokio::time::timeout(Duration::from_millis(50), WhisperServer::start(&server, &said, 1, &long, 2)).await;
        assert!(given_up.is_err() && !shared.join("w-2.pid").exists() && older.pid_file.exists());

        let reaped_then_let_go = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(older);
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(busy);
        };
        let (started, ()) = tokio::join!(WhisperServer::start(&server, &said, 1, &long, 3), reaped_then_let_go);
        let why = started.err().unwrap();
        assert!(why.starts_with("whisper-server ended as it started"), "{why}");
        assert_eq!(std::fs::read_to_string(&said).unwrap(), "kept\n");
        assert!(!shared.exists(), "the last one out removes the folder");
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// A `whisper-server` outlives the runtime worker that started it: one
    /// whose tasks `block_in_place` handed to another thread ends once idle,
    /// and a death signal following it would end the server with it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_server_outlives_the_worker_that_started_it() {
        use std::future::Future as _;
        use std::os::unix::fs::PermissionsExt as _;
        let scratch = std::env::temp_dir().join(format!("pill-res-worker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        // Never ready: its start is still waited for all through the test.
        let server = scratch.join("whisper-server");
        std::fs::write(&server, "#!/bin/sh\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
        // One worker, so the one that starts the server is the one retired.
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_keep_alive(Duration::from_millis(20)).enable_all().build().unwrap();
        let data = scratch.clone();
        let test = runtime.spawn(async move {
            // SAFETY: gettid cannot fail.
            let on_thread = || PathBuf::from(format!("/proc/self/task/{}", unsafe { libc::gettid() }));
            let worker = on_thread();
            let mut starting = std::pin::pin!(WhisperServer::start(&server, &data, 1, &data, 1));
            // Its first poll starts the server, on this worker.
            assert!(std::future::poll_fn(|cx| std::task::Poll::Ready(starting.as_mut().poll(cx).is_pending())).await);
            assert!(worker.exists());
            let gone_by = Instant::now() + Duration::from_secs(10);
            while worker.exists() {
                assert!(Instant::now() < gone_by, "the worker that started the server never ended");
                // Still on this worker: blocked until another thread has
                // taken its tasks, which one of them running shows, and again
                // should none have in time (a loaded machine). Never blocked
                // on another thread: that could hand the tasks back to it.
                if on_thread() == worker {
                    let (taken, by_another) = std::sync::mpsc::channel();
                    tokio::spawn(async move { taken.send(()) });
                    let _ = tokio::task::block_in_place(|| by_another.recv_timeout(Duration::from_secs(2)));
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // A server that ended says so here.
            if let Ok(ended) = tokio::time::timeout(Duration::from_millis(500), starting).await {
                panic!("the server ended with the worker that started it: {:?}", ended.err());
            }
        });
        let tested = runtime.block_on(test);
        let _ = std::fs::remove_dir_all(&scratch);
        tested.unwrap();
    }

    /// A start that panics on the spawner thread is the caller's error, its
    /// command given back: the thread lives on, and with it every server it
    /// started, and starts the next one.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_spawner_survives_a_panicking_spawn() {
        let spawner = death_signal::spawner().unwrap();
        // Tokio panics as it starts a child on a runtime with no IO.
        let no_io = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let mut command = tokio::process::Command::new("true");
        let panicked = no_io.block_on(async { death_signal::spawn_on(spawner, &mut command) }).unwrap_err();
        assert_eq!(panicked.to_string(), "starting it panicked");
        assert_eq!(command.as_std().get_program(), "true");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let ended = runtime.block_on(async { death_signal::spawn_on(spawner, &mut command).unwrap().wait().await }).unwrap();
        assert!(ended.success(), "{ended}");
    }

    /// A program busy as it is first run (`ETXTBSY`) is tried again on the
    /// spawner thread with the same command, its death signal set each time.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_busy_server_is_tried_again_with_its_death_signal() {
        use std::io::{Read as _, Write as _};
        use std::os::unix::fs::PermissionsExt as _;
        let scratch = std::env::temp_dir().join(format!("pill-res-retried-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        let server = scratch.join("whisper-server");
        std::fs::write(&server, "#!/bin/sh\necho \"$1\"\n").unwrap();
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut busy = Some(std::fs::OpenOptions::new().append(true).open(&server).unwrap());

        let mut command = tokio::process::Command::new(&server);
        command.arg("kept").stdout(std::process::Stdio::piped()).kill_on_drop(true);
        death_signal::arm(&mut command);
        // Each try's child says the death signal it has, just before exec.
        let (mut signals, mut say) = std::io::pipe().unwrap();
        // SAFETY: only async-signal-safe calls (prctl, write) between fork
        // and exec.
        unsafe {
            command.pre_exec(move || {
                let mut signal: libc::c_int = 0;
                if libc::prctl(libc::PR_GET_PDEATHSIG, &mut signal as *mut libc::c_int) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                say.write_all(&[signal as u8])
            });
        }

        let spawner = death_signal::spawner().unwrap();
        let mut tries = 0;
        let try_it = || {
            let spawned = death_signal::spawn_on(spawner, &mut command);
            tries += 1;
            // Let go of after the second try: a retry is busy too.
            if tries == 2 {
                drop(busy.take());
            }
            spawned
        };
        let child = runners::retrying_busy(try_it, None).await.unwrap();
        let ran = child.wait_with_output().await.unwrap();
        assert!(ran.status.success(), "{}", ran.status);
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "kept\n");
        // Its end of the pipe goes with it.
        drop(command);
        let mut said = Vec::new();
        signals.read_to_end(&mut said).unwrap();
        assert!(tries >= 3, "{tries} tries");
        assert_eq!(said, vec![libc::SIGTERM as u8; tries]);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// A `whisper-server` still ends with a hub that is killed: this test run
    /// again stands for the hub.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_server_ends_with_a_hub_that_is_killed() {
        use std::os::unix::fs::PermissionsExt as _;
        const HUB: &str = "PILL_TEST_WHISPER_HUB";
        if let Some(dir) = std::env::var_os(HUB).map(PathBuf::from) {
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
            let ended = runtime.block_on(WhisperServer::start(&dir.join("whisper-server"), &dir.join("pid"), 1, &dir, 1));
            panic!("the server ended first: {:?}", ended.err());
        }
        let scratch = std::env::temp_dir().join(format!("pill-res-killed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        // Says its pid in the file it is given as its model: `-m <model>`.
        let server = scratch.join("whisper-server");
        std::fs::write(&server, "#!/bin/sh\necho $$ > \"$2\"\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
        let this = "dictation_resident::tests::a_server_ends_with_a_hub_that_is_killed";
        let mut hub = std::process::Command::new(std::env::current_exe().unwrap()).args([this, "--exact"]).env(HUB, &scratch).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let by = Instant::now() + Duration::from_secs(20);
        let pid = loop {
            let said = std::fs::read_to_string(scratch.join("pid")).unwrap_or_default();
            if let Some(pid) = said.strip_suffix('\n') {
                break pid.to_owned();
            }
            assert!(Instant::now() < by, "the server never started");
            std::thread::sleep(Duration::from_millis(20));
        };
        // Running: there, and not a zombie nobody reaped.
        let running = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "));
        assert!(running());
        hub.kill().unwrap();
        hub.wait().unwrap();
        let by = Instant::now() + Duration::from_secs(10);
        while running() {
            assert!(Instant::now() < by, "the server outlived its hub");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
