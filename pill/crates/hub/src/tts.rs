//! Read aloud on the hub: a reply or an ask spoken, by a voice model the
//! hub runs itself or by a cloud provider (`pill_proto::tts`).
//!
//! It is made as dictation is ([`crate::dictation`]), whose download,
//! unpacking and runner installs it shares:
//!
//! - **Local models** are downloaded into `<hub_data>/tts/models/<id>/` when
//!   the member asks, each file checked against its pin before any is put in
//!   place, and run by a runner the hub installs into
//!   `<hub_data>/tts/runners/` ([`crate::tts_runners`]), or by
//!   `PILL_LOCAL_TTS_CMD`. [`LOCAL_TTS_MOST`] synthesis runs at once: a text
//!   is spoken a piece at a time ([`crate::tts_audio::pieces`]), each
//!   taking its turn, so the first sound comes soon and a long text never
//!   holds up another device's.
//! - **Cloud providers** are asked in one of two formats with the key the
//!   hub keeps under the row's `key_ref` (never in the record), and only a
//!   key kept for read aloud (`tts:`). A redirect is an error, so neither the
//!   words nor the key go anywhere but to the address the member set.
//! - **Audio goes to the connection that asked and no other**: 16-bit PCM in
//!   [`FeedFrame::TtsChunk`]s of at most [`TTS_CHUNK_MOST`], pushed as the
//!   line has room. A line has one session at a time: a new one ends the one
//!   before as it arrives ([`Tts::arrived`]). One ends at once too when it is
//!   called off ([`Tts::cancel`]) or its line closes ([`Tts::line_closed`]):
//!   its runner and all it started are killed, its request dropped, and its
//!   line is sent nothing more of it. What it is sent of a session comes
//!   after its [`FeedFrame::TtsStarted`] ([`Tts::answered`]).
//! - **The words are never logged nor written to disk**, and no error says
//!   them (a runner prints the text it speaks, a provider may quote it:
//!   neither's words are passed on with the text or the key in them). A
//!   pinned runner takes them only as an argument, though: while it makes a
//!   piece, that piece is in the process list of the hub's machine, for
//!   whoever may read it there.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::header::HeaderValue;
use pill_proto::client::{FeedFrame, TtsChunk, TtsEnd, TtsError, TtsStarted};
use pill_proto::dictation::{LocalModelState, RunnerState};
use pill_proto::tts::*;
use pill_proto::{Actor, Command, EventKind, Millis, RowKind, RowRef};
use pill_record::RecordStore as _;
use pill_sync::LinePush;
use serde_json::json;
use tokio::sync::{watch, Semaphore};
use zeroize::Zeroizing;

use crate::decisions::Https;
use crate::dictation::{fetch_files, file_name_ok, local_stt_threads_of, ms, runner_waited, said_in, write_manifest, FileWanted, InstalledFile};
use crate::keys::Keys;
use crate::record::Record;
use crate::terminals::ToLines;
use crate::tts_audio::{language_of, pieces, Cut, WavStream};
use crate::tts_runners::{self as runners, Host};

/// Where tests point the catalog's files elsewhere: a JSON list of models,
/// each replacing the catalog's of the same id.
pub const CATALOG_ENV: &str = "PILL_HUB_TTS_CATALOG";
/// A command that speaks for every local model in place of its runner, run
/// by `sh -c`: the text on its stdin, a WAV of 16-bit PCM wanted on its
/// stdout. Told what to speak with in `PILL_TTS_MODEL_ID`,
/// `PILL_TTS_MODEL_DIR`, `PILL_TTS_RUNTIME`, `PILL_TTS_VOICE`,
/// `PILL_TTS_SID`, `PILL_TTS_RATE` and `PILL_TTS_THREADS`.
pub const LOCAL_CMD_ENV: &str = "PILL_LOCAL_TTS_CMD";
/// How many threads a local runner is given, 1 to 16, in place of the hub's
/// own count (half the logical cores, 2 to 8).
pub const LOCAL_THREADS_ENV: &str = "PILL_LOCAL_TTS_THREADS";

/// How many requests to cloud providers run at once.
pub const CLOUD_SPEAKING_MOST: usize = 4;
/// How long a local runner may take over one piece at its own pace, or a
/// faster one ([`local_within`]).
const LOCAL_WITHIN: Duration = Duration::from_secs(180);
/// How long a provider may take to answer, and then between its bytes.
const CLOUD_WITHIN: Duration = Duration::from_secs(60);
/// How long a line may take no audio before its session is given up.
const PUSH_WITHIN: Duration = Duration::from_secs(60);
/// The most audio one piece makes: minutes of it, at any rate.
const PIECE_AUDIO_MOST: usize = 64 << 20;
/// The most read of a provider's refusal.
const REFUSAL_MOST: usize = 64 << 10;
/// The least audio sent at once while more is coming, in bytes: little at
/// first, so it starts soon.
const FIRST_CHUNK: usize = 16 << 10;
const NEXT_CHUNK: usize = 96 << 10;
/// A provider's raw PCM, where it does not say its rate: 24 kHz, mono.
const RAW_PCM: (u32, u16) = (24_000, 1);

/// The folder local models are kept in.
pub fn models_dir(data: &Path) -> PathBuf {
    data.join("tts").join("models")
}

/// What `model.json` says of an installed model.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Installed {
    pub id: String,
    pub runtime: TtsRuntime,
    pub files: Vec<InstalledFile>,
    pub installed_at: Millis,
}

/// How a download goes, as dictation's do.
#[derive(Clone, Debug)]
struct Download {
    /// Which download this is: what it does once it ends touches only its
    /// own entry, never one started after it was stopped.
    generation: u64,
    received: u64,
    state: LocalModelState,
    error: Option<String>,
    stop: Arc<AtomicBool>,
    runtime: TtsRuntime,
    /// The size of the runner installed with it, folded into its progress.
    runner_total: u64,
    /// Use the model once it and its runner are in place.
    activate: Option<Activation>,
}

/// A model to use once it and its runner are installed: as the member who
/// asked, unless where replies are spoken changed since they asked.
#[derive(Clone, Debug)]
pub struct Activation {
    pub actor: Actor,
    pub was: TtsConfig,
    /// The command's id: one a request.
    pub cause: String,
}

type RunnerDone = watch::Receiver<Option<Result<(), String>>>;

/// A runner's install, one a runtime at a time.
struct RunnerJob {
    generation: u64,
    received: u64,
    total: u64,
    /// `Downloading` or `Failed`.
    state: LocalModelState,
    error: Option<String>,
    stop: Arc<AtomicBool>,
    /// The models waiting on it: stopped once none is.
    wanted_by: HashSet<String>,
    done: watch::Sender<Option<Result<(), String>>>,
}

/// A download asked for, or a removal, as the record has it.
struct ModelEvent {
    seq: u64,
    requested: bool,
    id: String,
    activate: bool,
    runner_only: bool,
    actor: Actor,
}

/// What a client asked to be spoken, on its line.
pub struct Speak {
    pub line: u64,
    pub req: u64,
    pub session_id: String,
    pub text: String,
    pub voice: Option<String>,
    pub rate: Option<f32>,
}

/// A line's session, from when it was asked for until it ends.
struct Session {
    id: String,
    /// The ask it came by.
    req: u64,
    /// False once it is called off: nothing more of it is queued.
    live: Arc<AtomicBool>,
    at: At,
}

/// How far a session has come.
enum At {
    /// Asked for, its ask not answered yet.
    Asked,
    /// To be spoken once its line has its [`FeedFrame::TtsStarted`].
    Ready(Plan, String),
    Speaking(tokio::task::AbortHandle),
}

impl Session {
    fn end(self) {
        self.live.store(false, Ordering::Release);
        if let At::Speaking(task) = self.at {
            task.abort();
        }
    }
}

/// Why a session stopped.
enum Stop {
    /// Called off, or its line went: nobody is told.
    Gone,
    Failed(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Stop {
        Stop::Failed(why)
    }
}

/// How a session is spoken, settled as it begins: a change of settings is
/// the next one's.
struct Plan {
    /// As its latency line names it: the runtime, or the provider's format.
    engine: &'static str,
    model: String,
    rate: f32,
    by: By,
}

enum By {
    Local { model: Box<TtsLocalModel>, voice: TtsVoice, files: Vec<String> },
    Cloud { base_url: String, format: TtsWireFormat, voice: String, key: Option<Zeroizing<String>> },
}

impl Plan {
    /// How a text is cut for it: a runner writes its audio once all of it is
    /// made, so the first piece is a sentence; sherpa-onnx loads its model
    /// for each, so the rest are longer.
    fn cut(&self) -> Cut {
        match &self.by {
            By::Local { model, .. } if model.runtime == TtsRuntime::PhononPtts => Cut { first: 160, rest: 400 },
            By::Local { .. } => Cut { first: 200, rest: 700 },
            By::Cloud { .. } => Cut { first: 600, rest: 1_500 },
        }
    }
}

/// The read-aloud service.
pub struct Tts {
    data: PathBuf,
    keys: Arc<Keys>,
    record: Record,
    trusted: Vec<PathBuf>,
    client: tokio::sync::OnceCell<Result<Https, String>>,
    catalog: Vec<TtsLocalModel>,
    runner_pins: Vec<TtsRunnerArchive>,
    /// What this machine has of what a runner needs.
    host: Host,
    /// [`LOCAL_CMD_ENV`].
    command: Option<String>,
    downloads: Mutex<HashMap<String, Download>>,
    runner_jobs: Mutex<HashMap<TtsRuntime, RunnerJob>>,
    generations: AtomicU64,
    /// Local syntheses' turns ([`LOCAL_TTS_MOST`]).
    local_turns: Semaphore,
    cloud_turns: Semaphore,
    /// Each line's session: one a line. Held while a session's last frame is
    /// queued, so never taken with a line's own lock held.
    sessions: Mutex<HashMap<u64, Session>>,
    /// Where frames to lines go, from the feed's start on.
    lines: OnceLock<Box<dyn ToLines>>,
    /// Tests only: held once more by each [`Tts::follow`] going on.
    #[cfg(test)]
    pub(crate) following: Arc<()>,
}

fn locked<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether where replies are spoken is still what it was.
fn same_choice(now: &TtsConfig, was: &TtsConfig) -> bool {
    (now.mode, &now.local_model, &now.provider, &now.base_url, &now.api_model) == (was.mode, &was.local_model, &was.provider, &was.base_url, &was.api_model)
}

fn hex64(sum: &str) -> bool {
    sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether a catalog's model may be downloaded and run: its files plain
/// names, each once and pinned, its voices its own, each with what its
/// runner takes (a file it has, or a speaker's number).
pub fn model_ok(model: &TtsLocalModel) -> Result<(), String> {
    let name_ok = |name: &str| file_name_ok(name) && runner_path_ok(name) && !name.ends_with(".partial") && !name.contains(',');
    let mut names = HashSet::new();
    for file in &model.files {
        if !name_ok(&file.name) || !names.insert(file.name.as_str()) {
            return Err(format!("`{}` is not a file a model may have", file.name));
        }
        let member_ok = file.unpack.as_ref().is_none_or(|unpack| runner_path_ok(&unpack.path) && hex64(&unpack.sha256));
        if !base_url_ok(&file.url) || !hex64(&file.sha256) || !member_ok {
            return Err(format!("`{}` is not pinned", file.name));
        }
    }
    for voice in &model.voices {
        let runs = match model.runtime {
            TtsRuntime::PhononPtts => voice.file.as_deref().is_none_or(|file| names.contains(file)),
            TtsRuntime::SherpaOnnxTts => voice.sid.is_some(),
        };
        if !runs {
            return Err(format!("the voice `{}` is not one its runner has", voice.id));
        }
    }
    if model.files.is_empty() || model.voice(&model.default_voice).is_none() {
        return Err("it has no file, or no default voice".into());
    }
    Ok(())
}

/// The catalog, with any models [`CATALOG_ENV`] names in place of those of
/// the same id, each held to what the compiled ones are ([`model_ok`]).
pub fn catalog_of_env() -> Vec<TtsLocalModel> {
    let mut catalog = tts_local_catalog();
    let Some(path) = std::env::var_os(CATALOG_ENV) else { return catalog };
    let given: Vec<TtsLocalModel> = match std::fs::read(&path).map_err(|err| err.to_string()).and_then(|text| serde_json::from_slice(&text).map_err(|err| err.to_string())) {
        Ok(given) => given,
        Err(why) => {
            eprintln!("pill-hub: {CATALOG_ENV}: {why}");
            return catalog;
        }
    };
    for model in given {
        if let Err(why) = model_ok(&model) {
            eprintln!("pill-hub: {CATALOG_ENV}: {}: {why}", model.id);
        } else if let Some(kept) = catalog.iter_mut().find(|kept| kept.id == model.id) {
            *kept = model;
        }
    }
    catalog
}

/// Whether an ask may be spoken, for what it says itself: its words and its
/// pace.
fn asked_ok(text: &str, rate: Option<f32>) -> Result<(), String> {
    if !text_ok(text) {
        return Err(format!("a text to speak has words in it and is at most {TTS_TEXT_MOST} bytes"));
    }
    if rate.is_some_and(|rate| !rate_ok(rate)) {
        return Err(format!("a pace is from {TTS_RATE_LEAST} to {TTS_RATE_MOST}"));
    }
    Ok(())
}

/// How long a local runner may take over one piece at a pace: a slower one
/// makes as much more audio of the same words, and takes as much longer.
fn local_within(rate: f32) -> Duration {
    LOCAL_WITHIN.div_f32(rate.clamp(TTS_RATE_LEAST, 1.0))
}

fn threads() -> usize {
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    local_stt_threads_of(std::env::var(LOCAL_THREADS_ENV).ok().as_deref(), logical)
}

fn label_of(provider: &str) -> String {
    tts_preset(provider).filter(|preset| preset.id != "custom").map_or_else(|| "the provider".into(), |preset| preset.label.to_owned())
}

impl Tts {
    pub fn new(data: PathBuf, keys: Arc<Keys>, record: Record, trusted: Vec<PathBuf>) -> Arc<Tts> {
        let command = std::env::var(LOCAL_CMD_ENV).ok().filter(|command| !command.trim().is_empty());
        Self::with(data, keys, record, trusted, catalog_of_env(), runners::runners_of_env(), Host::here(), command)
    }

    /// With this catalog, these runners, this machine and this command in
    /// place of the hub's own.
    #[allow(clippy::too_many_arguments)]
    pub fn with(data: PathBuf, keys: Arc<Keys>, record: Record, trusted: Vec<PathBuf>, catalog: Vec<TtsLocalModel>, runner_pins: Vec<TtsRunnerArchive>, host: Host, command: Option<String>) -> Arc<Tts> {
        runners::sweep(&data);
        Arc::new(Tts {
            data,
            keys,
            record,
            trusted,
            client: tokio::sync::OnceCell::new(),
            catalog,
            runner_pins,
            host,
            command,
            downloads: Mutex::default(),
            runner_jobs: Mutex::default(),
            generations: AtomicU64::new(1),
            local_turns: Semaphore::new(LOCAL_TTS_MOST),
            cloud_turns: Semaphore::new(CLOUD_SPEAKING_MOST),
            sessions: Mutex::default(),
            lines: OnceLock::new(),
            #[cfg(test)]
            following: Arc::default(),
        })
    }

    /// Where frames to client lines go, from the feed's start on.
    pub fn set_lines(&self, lines: impl ToLines) {
        let _ = self.lines.set(Box::new(lines));
    }

    async fn client(&self) -> Result<&Https, String> {
        let trusted = self.trusted.clone();
        self.client
            .get_or_init(|| async move { tokio::task::spawn_blocking(move || crate::decisions::https(&trusted)).await.unwrap_or_else(|err| Err(err.to_string())) })
            .await
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The row as the record has it now.
    pub async fn row(&self) -> Result<pill_proto::Tts, String> {
        self.record.read(|store| store.find::<pill_proto::Tts>(TTS_KEY)).await.map(Option::unwrap_or_default).map_err(|err| err.to_string())
    }

    fn catalog_model(&self, id: &str) -> Option<&TtsLocalModel> {
        self.catalog.iter().find(|model| model.id == id)
    }

    fn model_dir(&self, id: &str) -> PathBuf {
        models_dir(&self.data).join(id)
    }

    /// The model as installed, if it is: its `model.json`, and every file it
    /// names there at its size.
    pub fn installed(&self, id: &str) -> Option<Installed> {
        let dir = self.catalog_model(id).map(|model| self.model_dir(&model.id))?;
        let installed: Installed = serde_json::from_slice(&std::fs::read(dir.join("model.json")).ok()?).ok()?;
        installed.files.iter().all(|file| file_name_ok(&file.name) && std::fs::metadata(dir.join(&file.name)).is_ok_and(|meta| meta.len() == file.bytes)).then_some(installed)
    }

    // ------------------------------------------------------------- runners

    fn has_runner(&self, runtime: TtsRuntime) -> bool {
        self.command.is_some() || runners::installed_runner(&self.data, runtime).is_some()
    }

    /// The runner pinned for a runtime on this platform, and why this
    /// machine cannot run it where it cannot.
    fn pinned(&self, runtime: TtsRuntime) -> Option<(TtsRunnerArchive, Option<String>)> {
        let (os, arch) = crate::dictation_runners::platform();
        let pin = pinned_tts_runner(&self.runner_pins, runtime, os, arch)?;
        let unsupported = runners::unsupported(&pin, &self.host);
        Some((pin, unsupported))
    }

    /// The runner to install for a runtime that has none, where there is one
    /// this machine can run.
    fn runner_wanted(&self, runtime: TtsRuntime) -> Option<TtsRunnerArchive> {
        if self.has_runner(runtime) {
            return None;
        }
        self.pinned(runtime).and_then(|(pin, unsupported)| unsupported.is_none().then_some(pin))
    }

    /// How a runtime's runner stands, and why there is none.
    fn runner_state(&self, runtime: TtsRuntime) -> (RunnerState, Option<String>) {
        if self.has_runner(runtime) {
            return (RunnerState::Available, None);
        }
        if let Some(job) = locked(&self.runner_jobs).get(&runtime) {
            return match job.state {
                LocalModelState::Downloading => (RunnerState::Downloading, None),
                _ => (RunnerState::Failed, job.error.clone()),
            };
        }
        match self.pinned(runtime) {
            Some((_, None)) => (RunnerState::AutoInstallable, None),
            Some((_, why)) => (RunnerState::Missing, why),
            None => (RunnerState::Missing, None),
        }
    }

    /// Installs the runner a runtime lacks, unless it is on its way
    /// (`wanted_by` then waits on that one too); one that failed is tried
    /// again. What says once it is in place; none where there is nothing to
    /// install.
    fn ensure_runner(self: &Arc<Self>, runtime: TtsRuntime, wanted_by: &str) -> Option<RunnerDone> {
        let pin = self.runner_wanted(runtime)?;
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let waiting = {
            let mut jobs = locked(&self.runner_jobs);
            if let Some(job) = jobs.get_mut(&runtime).filter(|job| job.state == LocalModelState::Downloading) {
                job.wanted_by.insert(wanted_by.to_owned());
                return Some(job.done.subscribe());
            }
            let (done, waiting) = watch::channel(None);
            jobs.insert(runtime, RunnerJob { generation, received: 0, total: pin.bytes, state: LocalModelState::Downloading, error: None, stop: stop.clone(), wanted_by: HashSet::from([wanted_by.to_owned()]), done });
            waiting
        };
        eprintln!("pill-hub: tts: installing the {} runner {} for {wanted_by}", runtime.key(), pin.version);
        let me = self.clone();
        tokio::spawn(async move {
            let progress = |received| {
                if let Some(job) = locked(&me.runner_jobs).get_mut(&runtime).filter(|job| job.generation == generation) {
                    job.received = received;
                }
            };
            let done = match me.client().await {
                Ok(client) => runners::install(client, &me.data, &pin, generation, &stop, progress).await.map(|_| ()),
                Err(why) => Err(why),
            };
            let mut jobs = locked(&me.runner_jobs);
            // Stopped, and maybe begun again: the entry is another's.
            let Some(job) = jobs.get_mut(&runtime).filter(|job| job.generation == generation) else { return };
            match done {
                Ok(()) => {
                    job.done.send_replace(Some(Ok(())));
                    jobs.remove(&runtime);
                }
                Err(why) => {
                    eprintln!("pill-hub: tts: the {} runner did not install: {why}", runtime.key());
                    job.state = LocalModelState::Failed;
                    job.error = Some(why.clone());
                    job.done.send_replace(Some(Err(why)));
                }
            }
        });
        Some(waiting)
    }

    /// A model no longer waits on its runtime's runner: stopped once no
    /// model does.
    fn unwant_runner(&self, id: &str) {
        locked(&self.runner_jobs).retain(|_, job| {
            let idle = job.wanted_by.remove(id) && job.wanted_by.is_empty() && job.state == LocalModelState::Downloading;
            if idle {
                job.stop.store(true, Ordering::Relaxed);
                job.done.send_replace(Some(Err("stopped".into())));
            }
            !idle
        });
    }

    // ----------------------------------------------------------- downloads

    /// Starts a model's download with the runner it lacks, unless it is
    /// installed (then the runner alone) or on its way; used once both are in
    /// place when `activate` says so. One whose runner this machine cannot
    /// run is not fetched: why is how the download stands.
    pub fn start_download(self: &Arc<Self>, id: &str, activate: Option<Activation>) -> Result<(), String> {
        let model = self.catalog_model(id).ok_or_else(|| format!("`{id}` is not a verified local speech model"))?.clone();
        if self.installed(id).is_some() {
            let waiting = self.ensure_runner(model.runtime, id);
            if waiting.is_some() || activate.is_some() {
                let (me, id) = (self.clone(), id.to_owned());
                tokio::spawn(async move {
                    if let Some(waiting) = waiting {
                        if runner_waited(waiting).await.is_err() {
                            return;
                        }
                    }
                    if let Some(activate) = activate {
                        me.activate(&id, activate).await;
                    }
                });
            }
            return Ok(());
        }
        let no_runner = match self.runner_state(model.runtime) {
            (RunnerState::Missing, why) => Some(why.unwrap_or_else(|| "no runner is released for the hub's machine".into())),
            _ => None,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        {
            let mut all = locked(&self.downloads);
            if let Some(download) = all.get_mut(id).filter(|download| download.state == LocalModelState::Downloading) {
                if activate.is_some() {
                    download.activate = activate;
                }
                return Ok(());
            }
            let state = if no_runner.is_some() { LocalModelState::Failed } else { LocalModelState::Downloading };
            let runner_total = self.runner_wanted(model.runtime).map_or(0, |pin| pin.bytes);
            all.insert(id.to_owned(), Download { generation, received: 0, state, error: no_runner.clone(), stop: stop.clone(), runtime: model.runtime, runner_total, activate });
        }
        if let Some(why) = no_runner {
            return Err(why);
        }
        // The runner alongside the model: one install a runtime, however
        // many models wait on it.
        let waiting = self.ensure_runner(model.runtime, id);
        let me = self.clone();
        tokio::spawn(async move {
            let mut done = me.download(&model, generation, &stop).await;
            if let (Ok(()), Some(waiting)) = (&done, waiting) {
                done = runner_waited(waiting).await.map_err(|why| format!("its runner did not install: {why}"));
            }
            let activate = {
                let mut all = locked(&me.downloads);
                // Stopped, and maybe begun again: the entry is another's.
                let Some(download) = all.get_mut(&model.id).filter(|download| download.generation == generation) else { return };
                match done {
                    Ok(()) => all.remove(&model.id).and_then(|download| download.activate),
                    Err(why) => {
                        eprintln!("pill-hub: tts: {} did not download: {why}", model.id);
                        // In place without its runner: the runner says why.
                        if me.installed(&model.id).is_some() {
                            all.remove(&model.id);
                        } else {
                            download.state = LocalModelState::Failed;
                            download.error = Some(why);
                        }
                        None
                    }
                }
            };
            if let Some(activate) = activate {
                me.activate(&model.id, activate).await;
            }
        });
        Ok(())
    }

    async fn download(&self, model: &TtsLocalModel, generation: u64, stop: &AtomicBool) -> Result<(), String> {
        model_ok(model)?;
        let dir = self.model_dir(&model.id);
        std::fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        let wanted: Vec<FileWanted<'_>> = model.files.iter().map(|file| FileWanted { name: &file.name, url: &file.url, sha256: &file.sha256, bytes: file.bytes, unpack: file.unpack.as_ref() }).collect();
        let progress = |received| {
            if let Some(download) = locked(&self.downloads).get_mut(&model.id).filter(|download| download.generation == generation) {
                download.received = received;
            }
        };
        let files = fetch_files(self.client().await?, &dir, &wanted, generation, stop, progress).await?;
        write_manifest(&dir, &Installed { id: model.id.clone(), runtime: model.runtime, files, installed_at: crate::now_ms() })
    }

    /// Removes a model, stopping its download first.
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        if self.catalog_model(id).is_none() {
            return Err(format!("`{id}` is not a verified local speech model"));
        }
        if let Some(download) = locked(&self.downloads).remove(id) {
            download.stop.store(true, Ordering::Relaxed);
        }
        self.unwant_runner(id);
        let dir = self.model_dir(id);
        if !dir.exists() {
            return Ok(false);
        }
        std::fs::remove_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        Ok(true)
    }

    /// The model used, as the member who asked, unless where replies are
    /// spoken changed since they asked, or it has no runner.
    async fn activate(&self, id: &str, activate: Activation) {
        let Ok(row) = self.row().await else { return };
        let now = &row.config;
        if now.mode == TtsMode::Local && now.local_model == id {
            return;
        }
        let why = match self.installed(id) {
            _ if !same_choice(now, &activate.was) => "another choice was made meanwhile",
            Some(installed) if self.has_runner(installed.runtime) => "",
            Some(_) => "the hub has no runner for it",
            None => return,
        };
        if !why.is_empty() {
            eprintln!("pill-hub: tts: {id} is installed; not used, as {why}");
            return;
        }
        let set = SetTtsConfig { mode: Some(TtsMode::Local), local_model: Some(id.to_owned()), ..Default::default() };
        if let Err(why) = self.record.apply(pill_proto::Envelope::new(activate.cause, activate.actor, Command::TtsSetConfig(set))).await {
            eprintln!("pill-hub: tts: {id} could not be used: {why:?}");
        }
    }

    /// The model in use, installed, with no runner: its runner installed,
    /// when one is pinned that this machine can run.
    fn heal(self: &Arc<Self>, config: &TtsConfig) {
        if config.mode != TtsMode::Local {
            return;
        }
        if let Some(installed) = self.installed(&config.local_model) {
            let _ = self.ensure_runner(installed.runtime, &installed.id);
        }
    }

    /// Acts on what the record says of local models, in order, from now on,
    /// as [`crate::dictation::Dictation::follow`] does: a download asked for
    /// starts, a removal removes, and the model in use gets the runner it
    /// lacks, now (a hub moved to another machine, whose runners stayed) and
    /// whenever another is chosen. What the record held before is read before
    /// this returns.
    pub async fn follow(self: Arc<Self>) -> tokio::task::JoinHandle<()> {
        let mut changes = self.record.follow();
        let (events, mut set_seen) = self.model_events().await;
        let mut seen = events.last().map_or(0, |event| event.seq);
        if let Ok(row) = self.row().await {
            self.heal(&row.config);
        }
        #[cfg(test)]
        let following = self.following.clone();
        tokio::spawn(async move {
            #[cfg(test)]
            let _following = following;
            while changes.changed().await.is_ok() {
                let (events, set) = self.model_events().await;
                for event in events.into_iter().filter(|event| event.seq > seen).collect::<Vec<_>>() {
                    seen = event.seq;
                    let done = if event.requested {
                        let activate = if event.activate { self.activation(&event).await } else { None };
                        self.start_download(&event.id, activate)
                    } else if event.runner_only {
                        self.unwant_runner(&event.id);
                        Ok(())
                    } else {
                        self.remove(&event.id).map(|_| ())
                    };
                    if let Err(why) = done {
                        eprintln!("pill-hub: tts: {}: {why}", event.id);
                    }
                }
                if set > set_seen {
                    set_seen = set;
                    if let Ok(row) = self.row().await {
                        self.heal(&row.config);
                    }
                }
            }
        })
    }

    /// What using a model asked for by `event` is: as the member who asked
    /// (never a thread: a thread's choice goes through the member), against
    /// where replies were spoken when they asked.
    async fn activation(&self, event: &ModelEvent) -> Option<Activation> {
        if !matches!(event.actor, Actor::Member { .. }) {
            return None;
        }
        let row = RowRef::new(RowKind::Tts, TTS_KEY);
        let set = self.record.read(move |store| store.events_of(&row, EventKind::TtsConfigSet)).await.ok()?;
        let was = match set.into_iter().filter(|e| e.seq < event.seq).max_by_key(|e| e.seq) {
            Some(e) => serde_json::from_value(e.detail).unwrap_or_default(),
            None => TtsConfig::default(),
        };
        Some(Activation { actor: event.actor.clone(), was, cause: format!("tts-activate:{}", event.seq) })
    }

    /// Every download asked for and removal of a local model, in order, and
    /// the seq of the newest change of the settings, in one read.
    async fn model_events(&self) -> (Vec<ModelEvent>, u64) {
        let row = RowRef::new(RowKind::Tts, TTS_KEY);
        let read = self.record.read(move |store| {
            let (asked, removed) = (store.events_of(&row, EventKind::TtsModelRequested)?, store.events_of(&row, EventKind::TtsModelRemoved)?);
            Ok((asked, removed, store.last_event_seq(&row, EventKind::TtsConfigSet)?.unwrap_or(0)))
        });
        let Ok((asked, removed, set)) = read.await else { return Default::default() };
        let event = |e: pill_proto::Event, requested: bool| ModelEvent {
            seq: e.seq,
            requested,
            id: e.detail["model_id"].as_str().unwrap_or_default().to_owned(),
            activate: requested && e.detail["activate"].as_bool().unwrap_or(false),
            runner_only: !requested && e.detail["runner_only"].as_bool().unwrap_or(false),
            actor: e.actor,
        };
        let mut events: Vec<ModelEvent> = asked.into_iter().map(|e| event(e, true)).chain(removed.into_iter().map(|e| event(e, false))).collect();
        events.sort_by_key(|event| event.seq);
        (events, set)
    }

    // -------------------------------------------------------------- status

    /// What `tts.status` and [`pill_proto::client::Wanted::TtsStatus`]
    /// answer. Never a secret's value.
    pub async fn status(&self) -> Result<TtsStatus, String> {
        let config = self.row().await?.config;
        let states: HashMap<TtsRuntime, (RunnerState, Option<String>)> = [TtsRuntime::PhononPtts, TtsRuntime::SherpaOnnxTts].into_iter().map(|runtime| (runtime, self.runner_state(runtime))).collect();
        let catalog = self.catalog.iter().map(|model| self.item(model, &config, states.get(&model.runtime).cloned().unwrap_or_default())).collect();
        let mut found = BTreeMap::new();
        if self.command.is_some() {
            found.insert("command".to_owned(), LOCAL_CMD_ENV.to_owned());
        } else {
            for runtime in [TtsRuntime::PhononPtts, TtsRuntime::SherpaOnnxTts] {
                found.extend(runners::installed_runner(&self.data, runtime).map(|at| (runtime.key().to_owned(), at.display().to_string())));
            }
        }
        Ok(TtsStatus {
            configured: config.hub_configured() && (config.mode != TtsMode::Local || self.installed(&config.local_model).is_some()),
            key_present: !config.key_ref.is_empty() && self.keys.secret(&config.key_ref).is_some(),
            catalog,
            presets: tts_presets().iter().map(|preset| json!(preset)).collect(),
            runners: found,
            text_most: TTS_TEXT_MOST,
            config,
        })
    }

    fn item(&self, model: &TtsLocalModel, config: &TtsConfig, (runner, runner_error): (RunnerState, Option<String>)) -> TtsCatalogItem {
        let mut item = TtsCatalogItem { active: config.mode == TtsMode::Local && config.local_model == model.id, runner, runner_error, ..TtsCatalogItem::of(model) };
        let job = locked(&self.runner_jobs).get(&model.runtime).filter(|job| job.state == LocalModelState::Downloading).map(|job| (job.received, job.total));
        let download = locked(&self.downloads).get(&model.id).cloned();
        if let Some(download) = download.as_ref().filter(|download| download.state == LocalModelState::Downloading) {
            // The runner's bytes count toward the model's: all of them once
            // it is in place.
            let runner = job.map_or(download.runner_total, |(received, _)| received.min(download.runner_total));
            debug_assert_eq!(download.runtime, model.runtime);
            item.state = LocalModelState::Downloading;
            item.received = (download.received + runner).min(item.bytes + download.runner_total);
            item.total_bytes = (download.runner_total > 0).then_some(item.bytes + download.runner_total);
        } else if let Some(installed) = self.installed(&model.id) {
            item.state = LocalModelState::Installed;
            item.installed_at = Some(installed.installed_at);
            // Installed, its runner on its way: the runner's progress.
            (item.received, item.total_bytes) = job.map_or((item.bytes, None), |(received, total)| (received, Some(total)));
        } else if let Some(download) = download {
            (item.state, item.received, item.error) = (download.state, download.received, download.error);
        }
        item
    }

    /// Waits until no download and no runner's install goes on, for tests.
    pub async fn settled(&self, within: Duration) -> bool {
        let until = Instant::now() + within;
        let busy = || locked(&self.downloads).values().any(|d| d.state == LocalModelState::Downloading) || locked(&self.runner_jobs).values().any(|j| j.state == LocalModelState::Downloading);
        while busy() {
            if Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        true
    }

    // ------------------------------------------------------------ sessions

    /// A text was asked for on a line, told as it comes, in the line's order:
    /// it ends the line's session before it, whatever its id, and one called
    /// off before its own turn is never spoken. One refused for what it says
    /// ([`asked_ok`]) ends nothing.
    pub fn arrived(&self, line: u64, req: u64, session_id: &str, text: &str, rate: Option<f32>) {
        if !session_id_ok(session_id) || asked_ok(text, rate).is_err() {
            return;
        }
        let session = Session { id: session_id.to_owned(), req, live: Arc::new(AtomicBool::new(true)), at: At::Asked };
        let before = locked(&self.sessions).insert(line, session);
        if let Some(before) = before {
            before.end();
        }
    }

    /// Takes a line's session out, if it is the one meant.
    fn taken(&self, line: u64, meant: impl Fn(&Session) -> bool) -> Option<Session> {
        let mut sessions = locked(&self.sessions);
        if sessions.get(&line).is_some_and(meant) { sessions.remove(&line) } else { None }
    }

    /// Calls a line's session off: nothing more of it is queued, and what
    /// speaks it is stopped. False where the line has none by that id.
    pub fn cancel(&self, line: u64, session_id: &str) -> bool {
        self.taken(line, |session| session.id == session_id).map(Session::end).is_some()
    }

    /// A line closed: its session is called off.
    pub fn line_closed(&self, line: u64) {
        if let Some(session) = self.taken(line, |_| true) {
            session.end();
        }
    }

    /// The sessions speaking or waiting to, across every line.
    pub fn speaking(&self) -> usize {
        locked(&self.sessions).len()
    }

    /// Answers a text asked for on a line ([`Tts::arrived`] told of it
    /// first): [`FeedFrame::TtsStarted`] or why not. It is spoken once that
    /// answer is on its way ([`Tts::answered`]), never before.
    pub async fn speak(&self, asked: Speak) -> Result<FeedFrame, String> {
        let Speak { line, req, session_id, text, voice, rate } = asked;
        if !session_id_ok(&session_id) {
            return Err(format!("a session's id is 1 to {TTS_SESSION_ID_MOST} letters, digits, `-` and `_`"));
        }
        let refused = |error: String| Ok(FeedFrame::TtsError(TtsError { req: Some(req), session_id: session_id.clone(), error }));
        if let Err(why) = asked_ok(&text, rate) {
            return refused(why);
        }
        const CALLED_OFF: &str = "it was called off";
        // Still this ask's: not called off, nor another's since.
        let mine = |held: Option<&Session>| held.is_some_and(|session| session.req == req && session.id == session_id && matches!(session.at, At::Asked));
        if !mine(locked(&self.sessions).get(&line)) {
            return refused(CALLED_OFF.into());
        }
        let planned = self.plan(voice, rate.unwrap_or(1.0)).await;
        let mut sessions = locked(&self.sessions);
        let Some(session) = sessions.get_mut(&line).filter(|held| mine(Some(&**held))) else { return refused(CALLED_OFF.into()) };
        match planned {
            Ok(plan) => session.at = At::Ready(plan, text),
            Err(why) => {
                sessions.remove(&line);
                return refused(why);
            }
        }
        Ok(FeedFrame::TtsStarted(TtsStarted { req, session_id: session_id.clone() }))
    }

    /// The answer to a text asked for is queued on its line, before anything
    /// else of its session: it is spoken from now on. Or the line ended
    /// first (`sent` false), and it never is.
    pub fn answered(self: &Arc<Self>, line: u64, req: u64, sent: bool) {
        let mut sessions = locked(&self.sessions);
        let Some(mut session) = sessions.remove(&line) else { return };
        session.at = match session.at {
            At::Ready(..) if session.req == req && !sent => return,
            // Begun with the sessions held, so it finds its own as it ends.
            At::Ready(plan, text) if session.req == req => At::Speaking(tokio::spawn(self.clone().run(line, session.id.clone(), plan, text, session.live.clone())).abort_handle()),
            // Refused, or called off and another's since.
            at => at,
        };
        sessions.insert(line, session);
    }

    /// A session spoken to its end, and its line told how it ended, unless
    /// it was called off first.
    async fn run(self: Arc<Self>, line: u64, session_id: String, plan: Plan, text: String, live: Arc<AtomicBool>) {
        let mut out = Out { tts: &self, line, session_id: session_id.clone(), live, seq: 0, pending: Vec::new(), latency: Latency::of(&session_id, &plan) };
        let done = self.speak_all(&plan, &text, &mut out).await;
        let frame = match done {
            Ok(()) => {
                out.latency.outcome = "ok";
                Some(FeedFrame::TtsEnd(TtsEnd { session_id }))
            }
            Err(Stop::Gone) => None,
            Err(Stop::Failed(error)) => {
                out.latency.outcome = "failed";
                Some(FeedFrame::TtsError(TtsError { req: None, session_id, error }))
            }
        };
        // One called off meanwhile is told nothing, and leaves the line's new
        // session its place. Told with the sessions held: a new one of the
        // same id starts after this one's end, never before it.
        let mut sessions = locked(&self.sessions);
        if sessions.get(&line).is_some_and(|session| Arc::ptr_eq(&session.live, &out.live)) {
            sessions.remove(&line);
            if let (Some(frame), Some(lines)) = (frame, self.lines.get()) {
                lines.to_lines(&[line], &frame, false);
            }
        }
    }

    async fn speak_all(&self, plan: &Plan, text: &str, out: &mut Out<'_>) -> Result<(), Stop> {
        for piece in pieces(text, plan.cut()) {
            out.latency.pieces += 1;
            match &plan.by {
                By::Local { model, voice, files } => {
                    // Its turn is for the synthesis alone: a line slow to
                    // take the audio holds up nobody else's.
                    let turn = self.local_turns.acquire().await.map_err(|_| Stop::Gone)?;
                    let (format, samples) = self.run_local(model, voice, files, plan.rate, &piece).await?;
                    drop(turn);
                    out.take(&samples, format, true).await?;
                }
                By::Cloud { .. } => {
                    let _turn = self.cloud_turns.acquire().await.map_err(|_| Stop::Gone)?;
                    self.run_cloud(plan, &piece, out).await?;
                }
            }
        }
        Ok(())
    }

    /// How a text is spoken as the settings are now.
    async fn plan(&self, voice: Option<String>, rate: f32) -> Result<Plan, String> {
        let config = self.row().await?.config;
        let asked = voice.as_deref().map(str::trim).filter(|voice| !voice.is_empty());
        match config.mode {
            TtsMode::Device => Err("replies are read aloud by the device, not the hub: choose a voice model or a provider in Settings, Read aloud".into()),
            TtsMode::Local => {
                let id = &config.local_model;
                let model = self.catalog_model(id).ok_or_else(|| format!("`{id}` is not a verified local speech model"))?;
                let installed = self.installed(id).ok_or_else(|| format!("{} is not downloaded on the hub yet: download it in Settings, Read aloud", model.label))?;
                match self.runner_state(model.runtime) {
                    (RunnerState::Available, _) => {}
                    (RunnerState::Downloading | RunnerState::AutoInstallable, _) => return Err(format!("what runs {} is still being installed on the hub: try again in a moment", model.label)),
                    (_, why) => return Err(format!("the hub has nothing to run {} with{}", model.label, why.map(|why| format!(": {why}")).unwrap_or_default())),
                }
                // Only ever a voice the catalog says the model has: a runner
                // takes a speaker's number past its last for the first. One
                // kept in the settings that the catalog dropped since is the
                // model's default.
                let voice = match asked {
                    Some(voice) => model.voice(voice).ok_or_else(|| format!("`{voice}` is not a voice of {}", model.label))?,
                    None => model.voice(&config.local_voice).or_else(|| model.voice(&model.default_voice)).ok_or_else(|| format!("{} has no voice", model.label))?,
                };
                let files: Vec<String> = installed.files.into_iter().map(|file| file.name).collect();
                if voice.file.as_ref().is_some_and(|file| !files.contains(file)) {
                    return Err(format!("the voice {} is not on the hub: remove {} and download it again", voice.label, model.label));
                }
                Ok(Plan { engine: model.runtime.key(), model: id.clone(), rate, by: By::Local { model: Box::new(model.clone()), voice: voice.clone(), files } })
            }
            TtsMode::Api => {
                let who = label_of(&config.provider);
                if !config.hub_configured() || !base_url_ok(&config.base_url) {
                    return Err(format!("{who} is not set up: see Settings, Read aloud"));
                }
                let voice = asked.unwrap_or(&config.api_voice);
                if !api_voice_ok(voice) || voice.len() > 200 || voice.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err("that is not a voice a provider names".into());
                }
                let key = self.provider_key(&config)?;
                let engine = match config.wire_format {
                    TtsWireFormat::OpenaiSpeech => "openai_speech",
                    TtsWireFormat::Elevenlabs => "elevenlabs",
                };
                Ok(Plan { engine, model: config.api_model, rate, by: By::Cloud { base_url: config.base_url, format: config.wire_format, voice: voice.to_owned(), key } })
            }
        }
    }

    /// The key a provider is asked with: required unless it is on this
    /// machine, and only ever one kept for read aloud, whatever the record
    /// names.
    fn provider_key(&self, config: &TtsConfig) -> Result<Option<Zeroizing<String>>, String> {
        let who = label_of(&config.provider);
        if config.key_ref.is_empty() {
            let here = config.base_url.starts_with("http://");
            return if here { Ok(None) } else { Err(format!("{who} needs an API key: add it in Settings, Read aloud")) };
        }
        let not_ours = || Err(format!("the key for {who} is not one kept for read aloud: add it again in Settings, Read aloud"));
        if !key_ref_ok(&config.key_ref) || crate::oauth::reserved(&config.key_ref) {
            return not_ours();
        }
        match self.keys.secret(&config.key_ref) {
            Some((value, _)) if crate::signed_in::Held::is_held(&value) => not_ours(),
            Some((value, _)) => Ok(Some(Zeroizing::new(value))),
            None => Err(format!("the key for {who} is not kept on this hub: add it again in Settings, Read aloud")),
        }
    }

    // --------------------------------------------------------------- local

    /// One piece spoken by the local runner: its audio's rate and channels,
    /// and its samples. Dropped, the runner and all it started are killed.
    async fn run_local(&self, model: &TtsLocalModel, voice: &TtsVoice, files: &[String], rate: f32, piece: &str) -> Result<((u32, u16), Vec<u8>), String> {
        let dir = self.model_dir(&model.id);
        let given = self.command.as_deref();
        let mut command = match given {
            Some(given) => own_command(given, &dir, model, voice, rate),
            None => {
                let runner = runners::installed_runner(&self.data, model.runtime).ok_or("the hub's voice runner is gone: it is installed again as the hub starts")?;
                let mut command = tokio::process::Command::new(runner);
                command.args(runner_args(model.runtime, &dir, files, voice, rate, threads(), piece)?);
                // It needs nothing of the hub's own environment.
                command.env_clear().envs(["PATH", "HOME", "TMPDIR", "LANG"].into_iter().filter_map(|name| Some((name, std::env::var_os(name)?)))).env("HF_HUB_OFFLINE", "1");
                command
            }
        };
        // What it prints of itself is not read: it says the text it speaks.
        command.kill_on_drop(true).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        command.stdin(if given.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() });
        #[cfg(unix)]
        command.process_group(0);
        let within = local_within(rate);
        let deadline = tokio::time::Instant::now() + within;
        let mut child = crate::dictation_runners::spawn_retrying_busy(&mut command, Some(deadline)).await.map_err(|err| format!("the hub's voice runner did not start: {err}"))?;
        let mut group = crate::sandboxes::Group::of(child.id());
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let run = async {
            let write = async {
                if let Some(mut stdin) = stdin {
                    // One that does not read it all is its own to say.
                    let _ = tokio::io::AsyncWriteExt::write_all(&mut stdin, piece.as_bytes()).await;
                }
            };
            let (read, ()) = tokio::join!(crate::sandboxes::read_capped(stdout, PIECE_AUDIO_MOST), write);
            (read, child.wait().await)
        };
        let ((audio, over), status) = tokio::time::timeout_at(deadline, run).await.map_err(|_| format!("the hub's voice runner took over {} s", within.as_secs()))?;
        // It ended, and with it whatever it left running.
        group.kill();
        let status = status.map_err(|err| format!("the hub's voice runner failed: {err}"))?;
        if !status.success() {
            return Err(format!("the hub's voice runner failed ({status})"));
        }
        if over {
            return Err("the hub's voice runner made too much audio".into());
        }
        let (mut wav, mut samples) = (WavStream::whole(), Vec::new());
        wav.push(&audio, &mut samples)?;
        Ok((wav.format().ok_or("the hub's voice runner made no audio")?, samples))
    }

    // --------------------------------------------------------------- cloud

    /// One piece spoken by the provider, its audio sent on as it comes.
    async fn run_cloud(&self, plan: &Plan, piece: &str, out: &mut Out<'_>) -> Result<(), Stop> {
        let By::Cloud { base_url, format, voice, key } = &plan.by else { return Ok(()) };
        let request = cloud_request(base_url, *format, &plan.model, voice, key.as_ref().map(|key| key.as_str()), plan.rate, piece)?;
        let host = request.uri().host().unwrap_or_default().to_owned();
        let client = self.client().await?;
        let silent = || format!("{host} did not answer within {} s", CLOUD_WITHIN.as_secs());
        let response = tokio::time::timeout(CLOUD_WITHIN, client.request(request)).await.map_err(|_| silent())?.map_err(|_| format!("{host} could not be reached"))?;
        let status = response.status();
        if !status.is_success() {
            let body = tokio::time::timeout(CLOUD_WITHIN, Limited::new(response.into_body(), REFUSAL_MOST).collect()).await.ok().and_then(Result::ok).map(|body| body.to_bytes()).unwrap_or_default();
            return Err(Stop::Failed(refusal(&host, status.as_u16(), &said_in(&body), piece, key.as_ref().map(|key| key.as_str()))));
        }
        let kind = response.headers().get(hyper::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
        let mut audio = Answer::of(*format, &kind);
        let mut body = response.into_body();
        let mut most = PIECE_AUDIO_MOST;
        loop {
            let frame = match tokio::time::timeout(CLOUD_WITHIN, body.frame()).await {
                Err(_) => return Err(Stop::Failed(silent())),
                Ok(None) => break,
                Ok(Some(frame)) => frame.map_err(|_| format!("{host} stopped part-way"))?,
            };
            let Ok(data) = frame.into_data() else { continue };
            most = most.checked_sub(data.len()).ok_or_else(|| format!("{host} sent too much audio"))?;
            let mut samples = Vec::new();
            audio.push(&data, &mut samples)?;
            if let Some(format) = audio.format() {
                out.take(&samples, format, false).await?;
            }
        }
        let format = audio.format().ok_or_else(|| format!("{host} answered with no audio the hub reads: it takes WAV or PCM"))?;
        out.take(&[], format, true).await
    }
}

/// How a provider's audio comes: a WAV, which says its rate, or bare
/// samples, where its type says so or it was asked for them.
enum Answer {
    Wav(WavStream),
    Raw((u32, u16)),
}

impl Answer {
    fn of(format: TtsWireFormat, kind: &str) -> Answer {
        let bare = kind.starts_with("audio/pcm") || kind.starts_with("audio/l16");
        let asked = format == TtsWireFormat::Elevenlabs && !["audio/mpeg", "audio/wav", "audio/x-wav", "application/json", "text/"].iter().any(|other| kind.starts_with(other));
        if !bare && !asked {
            return Answer::Wav(WavStream::streamed());
        }
        let said = |name: &str| kind.split(';').find_map(|part| part.trim().strip_prefix(name)?.strip_prefix('=')?.trim().parse::<u32>().ok());
        let rate = said("rate").filter(|rate| (8_000..=192_000).contains(rate)).unwrap_or(RAW_PCM.0);
        let channels = said("channels").filter(|n| (1..=2).contains(n)).map_or(RAW_PCM.1, |n| n as u16);
        Answer::Raw((rate, channels))
    }

    fn format(&self) -> Option<(u32, u16)> {
        match self {
            Answer::Wav(wav) => wav.format(),
            Answer::Raw(format) => Some(*format),
        }
    }

    fn push(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<(), String> {
        match self {
            Answer::Wav(wav) => wav.push(data, out),
            Answer::Raw(_) => {
                out.extend_from_slice(data);
                Ok(())
            }
        }
    }
}

/// What a provider refused with, in its own words where they say nothing of
/// the text or the key: some quote what they were sent.
fn refusal(host: &str, status: u16, said: &str, piece: &str, key: Option<&str>) -> String {
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let quoted = piece.split_whitespace().collect::<Vec<_>>();
    // Any four words of the text running, or all of a shorter one.
    let quotes_text = quoted.windows(quoted.len().clamp(1, 4)).any(|words| said.contains(&words.join(" ")));
    let quotes_key = key.is_some_and(|key| said.contains(key));
    if said.is_empty() || said.chars().count() > 300 || quotes_text || quotes_key {
        format!("{host} refused it ({status})")
    } else {
        format!("{host} refused it ({status}): {said}")
    }
}

/// `POST {base_url}/audio/speech` for a WAV, or `POST
/// {base_url}/text-to-speech/{voice}/stream` for bare samples: the voice one
/// segment of the address, whatever it is.
fn cloud_request(base_url: &str, format: TtsWireFormat, model: &str, voice: &str, key: Option<&str>, rate: f32, piece: &str) -> Result<hyper::Request<Full<Bytes>>, String> {
    let base = base_url.trim_end_matches('/');
    let (url, mut body) = match format {
        TtsWireFormat::OpenaiSpeech => (format!("{base}/audio/speech"), json!({ "model": model, "input": piece, "response_format": "wav" })),
        TtsWireFormat::Elevenlabs => (format!("{base}/text-to-speech/{}/stream?output_format=pcm_{}", crate::file_downloads::percent_encode(voice), RAW_PCM.0), json!({ "model_id": model, "text": piece })),
    };
    // A pace of 1 is left to the provider: some models take none.
    let paced = (rate - 1.0).abs() > 0.01;
    let plain = |rate: f32| (f64::from(rate) * 100.0).round() / 100.0;
    match format {
        TtsWireFormat::OpenaiSpeech => {
            if !voice.is_empty() {
                body["voice"] = json!(voice);
            }
            if paced {
                body["speed"] = json!(plain(rate));
            }
        }
        // ElevenLabs takes a pace from 0.7 to 1.2.
        TtsWireFormat::Elevenlabs if paced => body["voice_settings"] = json!({ "speed": plain(rate.clamp(0.7, 1.2)) }),
        TtsWireFormat::Elevenlabs => {}
    }
    let mut request = hyper::Request::post(&url).header("content-type", "application/json").header("user-agent", "pill-hub");
    if let Some(key) = key.filter(|key| !key.is_empty()) {
        let (name, value) = match format {
            TtsWireFormat::OpenaiSpeech => ("authorization", Zeroizing::new(format!("Bearer {key}"))),
            TtsWireFormat::Elevenlabs => ("xi-api-key", Zeroizing::new(key.to_owned())),
        };
        let mut value = HeaderValue::from_str(&value).map_err(|_| "the provider's key is not one a request can carry: add it again in Settings, Read aloud")?;
        value.set_sensitive(true);
        request = request.header(name, value);
    }
    request.body(Full::new(Bytes::from(body.to_string()))).map_err(|_| "the provider's address is not one a request can be sent to".into())
}

/// `PILL_LOCAL_TTS_CMD`, told what to speak with.
fn own_command(given: &str, dir: &Path, model: &TtsLocalModel, voice: &TtsVoice, rate: f32) -> tokio::process::Command {
    let mut command = tokio::process::Command::new("sh");
    command.arg("-c").arg(given);
    command.env("PILL_TTS_MODEL_ID", &model.id).env("PILL_TTS_MODEL_DIR", dir).env("PILL_TTS_RUNTIME", model.runtime.key()).env("PILL_TTS_VOICE", &voice.id);
    command.env("PILL_TTS_SID", voice.sid.map(|sid| sid.to_string()).unwrap_or_default()).env("PILL_TTS_RATE", rate.to_string()).env("PILL_TTS_THREADS", threads().to_string());
    command
}

/// What a pinned runner is run with, for the files a model has. It writes
/// its WAV to `/dev/stdout` (`-` would be a file of that name).
fn runner_args(runtime: TtsRuntime, dir: &Path, files: &[String], voice: &TtsVoice, rate: f32, threads: usize, piece: &str) -> Result<Vec<std::ffi::OsString>, String> {
    let at = |name: &str| dir.join(name).into_os_string();
    let has = |name: &str| files.iter().any(|file| file == name);
    // `--name=value`, the value a file's path, or several with commas.
    let given = |name: &str, names: &[&str]| {
        let mut arg = std::ffi::OsString::from(format!("--{name}="));
        for (n, name) in names.iter().enumerate() {
            if n > 0 {
                arg.push(",");
            }
            arg.push(at(name));
        }
        arg
    };
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    match runtime {
        TtsRuntime::PhononPtts => {
            args.extend(["--model".into(), dir.as_os_str().to_owned()]);
            args.extend(["--lang", "en", "--quant", "q8", "--device", "cpu"].map(Into::into));
            args.extend(["--threads".into(), threads.to_string().into()]);
            if let Some(file) = &voice.file {
                args.extend(["--voice".into(), at(file)]);
            }
            let delta = duration_delta(rate);
            if delta != 0.0 {
                args.extend(["--condition".into(), format!("duration_delta={delta}").into()]);
            }
            args.extend(["-o".into(), "/dev/stdout".into()]);
        }
        TtsRuntime::SherpaOnnxTts => {
            // Never without the speaker the catalog names: past a model's
            // last, sherpa-onnx speaks as its first and says nothing.
            let sid = voice.sid.ok_or_else(|| format!("the voice {} has no speaker in its model", voice.label))?;
            if has("voices.bin") {
                args.extend([given("kokoro-model", &["model.int8.onnx"]), given("kokoro-voices", &["voices.bin"]), given("kokoro-tokens", &["tokens.txt"])]);
                // A word is looked for in each in turn: the British one
                // lacks contractions, which the American one has.
                let (lexicons, rules): (&[&str], &[&str]) = match voice.language.as_str() {
                    "en-GB" => (&["lexicon-gb-en.txt", "lexicon-en-us.txt", "lexicon-zh.txt"], &["english_tn.fst", "date-zh.fst", "number-zh.fst", "phone-zh.fst"]),
                    // Numbers read in Chinese before English would take them.
                    "zh" => (&["lexicon-en-us.txt", "lexicon-zh.txt"], &["date-zh.fst", "number-zh.fst", "phone-zh.fst", "english_tn.fst"]),
                    _ => (&["lexicon-en-us.txt", "lexicon-zh.txt"], &["english_tn.fst", "date-zh.fst", "number-zh.fst", "phone-zh.fst"]),
                };
                let there = |names: &[&'static str]| names.iter().copied().filter(|name| has(name)).collect::<Vec<_>>();
                args.extend([given("kokoro-lexicon", &there(lexicons)), given("tts-rule-fsts", &there(rules))]);
            } else {
                for (name, file) in [
                    ("supertonic-duration-predictor", "duration_predictor.int8.onnx"),
                    ("supertonic-text-encoder", "text_encoder.int8.onnx"),
                    ("supertonic-vector-estimator", "vector_estimator.int8.onnx"),
                    ("supertonic-vocoder", "vocoder.int8.onnx"),
                    ("supertonic-tts-json", "tts.json"),
                    ("supertonic-unicode-indexer", "unicode_indexer.bin"),
                    ("supertonic-voice-style", "voice.bin"),
                ] {
                    args.push(given(name, &[file]));
                }
                args.push(format!("--lang={}", language_of(piece)).into());
            }
            args.extend([format!("--num-threads={threads}"), format!("--sid={sid}"), format!("--speed={rate}"), "--output-filename=/dev/stdout".to_owned()].map(Into::into));
        }
    }
    // Words that begin with a dash are words, never an option: both runners
    // read one with a space before it so.
    args.push(if piece.starts_with('-') { format!(" {piece}") } else { piece.to_owned() }.into());
    Ok(args)
}

/// The change of each sound's length `ptts` is asked for a pace: what it
/// made of a few sentences at each, measured. It goes from about 0.8 to
/// 1.36 of its own pace: past half a step either way it goes no further,
/// and then falls apart, so a pace beyond is the nearest it has.
fn duration_delta(rate: f32) -> f32 {
    let delta = if rate >= 1.0 { (1.0 - rate) / 0.72 } else { (1.0 - rate) * 2.5 };
    (delta.clamp(-0.5, 0.5) * 100.0).round() / 100.0
}

/// A session's audio on its way to its line.
struct Out<'a> {
    tts: &'a Tts,
    line: u64,
    session_id: String,
    live: Arc<AtomicBool>,
    seq: u32,
    /// Samples not sent yet.
    pending: Vec<u8>,
    latency: Latency,
}

impl Out<'_> {
    /// More samples: sent in pieces of at most [`TTS_CHUNK_MOST`] bytes, each
    /// of whole samples, once there are enough to send, or (`all`) every one.
    async fn take(&mut self, samples: &[u8], format: (u32, u16), all: bool) -> Result<(), Stop> {
        self.pending.extend_from_slice(samples);
        let (rate, channels) = format;
        let frame = usize::from(channels) * 2;
        loop {
            let least = if all { frame } else if self.seq == 0 { FIRST_CHUNK } else { NEXT_CHUNK };
            if self.pending.len() < least {
                // Half a sample at a stream's end is none.
                if all {
                    self.pending.clear();
                }
                return Ok(());
            }
            let n = self.pending.len().min(TTS_CHUNK_MOST) / frame * frame;
            let chunk: Vec<u8> = self.pending.drain(..n).collect();
            self.push(&chunk, rate, channels).await?;
        }
    }

    async fn push(&mut self, chunk: &[u8], sample_rate: u32, channels: u16) -> Result<(), Stop> {
        let Some(lines) = self.tts.lines.get() else { return Err(Stop::Gone) };
        let frame = FeedFrame::TtsChunk(TtsChunk { session_id: self.session_id.clone(), seq: self.seq, audio_base64: crate::pictures::base64_encode(chunk), mime_type: "audio/pcm".into(), sample_rate, channels });
        let live = self.live.clone();
        match lines.to_line_wait(self.line, &frame, PUSH_WITHIN, &move || live.load(Ordering::Acquire)).await {
            LinePush::Sent => {}
            LinePush::Full => return Err(Stop::Failed(format!("the connection took no audio for {} s", PUSH_WITHIN.as_secs()))),
            LinePush::Gone | LinePush::Withdrawn => return Err(Stop::Gone),
        }
        self.seq += 1;
        self.latency.bytes += chunk.len();
        self.latency.first.get_or_insert_with(|| self.latency.began.elapsed());
        Ok(())
    }
}

/// How long a session took, said on one line however it ends: what spoke
/// it, how much and how it ended, never a word of it nor why it failed.
struct Latency {
    session_id: String,
    engine: &'static str,
    model: String,
    began: Instant,
    first: Option<Duration>,
    pieces: usize,
    bytes: usize,
    outcome: &'static str,
}

impl Latency {
    fn of(session_id: &str, plan: &Plan) -> Latency {
        Latency { session_id: session_id.to_owned(), engine: plan.engine, model: plan.model.clone(), began: Instant::now(), first: None, pieces: 0, bytes: 0, outcome: "cancelled" }
    }

    fn line(&self) -> String {
        let first = self.first.map_or_else(|| "none".to_owned(), |first| ms(first).to_string());
        format!("latency session={} engine={} model={} pieces={} bytes={} first_ms={first} total_ms={} outcome={}", self.session_id, self.engine, self.model, self.pieces, self.bytes, ms(self.began.elapsed()), self.outcome)
    }
}

impl Drop for Latency {
    fn drop(&mut self) {
        eprintln!("pill-hub: tts: {}", self.line());
    }
}

#[cfg(test)]
mod tests;
