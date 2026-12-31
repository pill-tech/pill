//! Telegram sign-in, run by the node itself (`auth.telegram_auth`, the
//! built-in `dev.pill.telegram` alone).
//!
//! The owner signs in on their own screen, by a QR or by a phone number and
//! code, and a cloud password where the account has one. This machine:
//!
//! - **talks to Telegram itself**, with the Telethon its own telegram-mcp
//!   install holds: the driver `telegram-auth-driver.py` ([`DRIVER_SOURCE`])
//!   run with that install's Python ([`Runner::telegram_python`]), straight
//!   to Telegram's servers, through no server of Pill's;
//! - **hands the driver what it needs on stdin alone**: the Telegram app's
//!   API ID and hash, then the owner's answers. Never in its arguments or
//!   environment, never in a file, never logged;
//! - **never shows what the driver prints**: each line is read as one of the
//!   few events it may say ([`Said`]), checked, and only what a screen draws
//!   (a QR's address, a prompt's words) goes on. Its stderr is dropped;
//! - **seals the session** it gives in the profile's own secrets on this
//!   machine (`<data>/integrations/secrets/<integration>/<profile>.json`,
//!   `0600`). It is the whole account: never sent to the hub, never in what
//!   a screen, a log or an error says;
//! - **signs in and runs with Pill's own Telegram app** ([`App`]) alone,
//!   lent to the profile's server in its environment and kept with no
//!   profile. An API ID and hash name the app to Telegram and open no
//!   account. A node that holds none signs nobody in.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use pill_proto::integrations_exec::{
    owner_step_error_text, telegram_api_hash_ok, telegram_api_id_ok, telegram_login_url, IntegrationResult, IntegrationRunOutput, IntegrationRunSpec, OwnerStepParsed, OwnerStepPrompt, OwnerStepPromptKind, OwnerStepSessionState, TelegramAuthMode, ISOLATED_HOME, OWNER_STEP_SESSION_MAX_MS, WINDOWS_HOME_ENV,
    TELEGRAM_API_HASH_ENV, TELEGRAM_API_ID_ENV, TELEGRAM_NO_DEFAULT_APP, TELEGRAM_SESSION_STRING_ENV,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::local_import::wipes_of;
use super::owner_step::{end_group, Answer, NativeSession, IDLE_CHECK, PROFILE_REMOVED};
use super::{check_uv_python_floor, isolates_home, leader_ended, passthrough_env, private_dir, private_dirs_under, read_secrets, refused, windows_home_env, Runner, Scratch, DIR, RUNS, UV_TOOLS};
use crate::connections::Ends;

/// The driver, as the node ships it.
pub(super) const DRIVER_SOURCE: &str = include_str!("telegram-auth-driver.py");
/// The server a Telegram profile runs, and uv's name for its tool.
const PROGRAM: &str = "telegram-mcp";
/// Telegram's ids: the catalog's and the manifest's.
const IDS: [&str; 2] = ["telegram", "dev.pill.telegram"];
/// What a run or a check says of a profile with no session.
pub(super) const SIGNED_OUT: &str = "Telegram is not signed in for this profile: sign in again (Settings, Integrations, Telegram)";
/// The longest line the driver may print.
const LINE_MOST: usize = 16 * 1024;
/// How long the driver has to end by itself once it has said how it went.
const END_WAIT: Duration = Duration::from_secs(5);

// ------------------------------------------------------------ Pill's own app

/// The variables Pill's own Telegram app is given in where the node is built
/// (`option_env!`: every official build), or where one built without it runs
/// (a build from source, a test): never in the repository.
pub(crate) const APP_VARS: [&str; 2] = ["PILL_TELEGRAM_API_ID", "PILL_TELEGRAM_API_HASH"];
const BUILT: [Option<&str>; 2] = [option_env!("PILL_TELEGRAM_API_ID"), option_env!("PILL_TELEGRAM_API_HASH")];

/// A Telegram app: what names a client to Telegram (as Telegram Desktop's
/// own does), opening no account by itself.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct App {
    id: String,
    hash: String,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("App([redacted])")
    }
}

impl App {
    /// The app `id` and `hash` name, where both read as Telegram's do.
    fn of(id: Option<&str>, hash: Option<&str>) -> Option<App> {
        let (id, hash) = (id?.trim(), hash?.trim());
        (telegram_api_id_ok(id) && telegram_api_hash_ok(hash)).then(|| App { id: id.to_owned(), hash: hash.to_owned() })
    }

    /// The built app, else the environment's whole one: never half of each,
    /// and never another in place of the one an official build holds.
    fn resolve(built: [Option<&str>; 2], given: [Option<&str>; 2]) -> Option<App> {
        App::of(built[0], built[1]).or_else(|| App::of(given[0], given[1]))
    }

    /// Set in a run's environment; its hash, to scrub from what the run says.
    pub(super) fn lend(self, env: &mut BTreeMap<String, String>) -> String {
        env.insert(TELEGRAM_API_ID_ENV.to_owned(), self.id);
        env.insert(TELEGRAM_API_HASH_ENV.to_owned(), self.hash.clone());
        self.hash
    }
}

/// Reads Pill's own app once, before `main` takes its variables out of the
/// environment ([`crate::node::forget_key`]), so nothing the node starts
/// inherits them.
pub(crate) fn keep_app() {
    let _ = own_app();
}

fn own_app() -> Option<App> {
    static APP: OnceLock<Option<App>> = OnceLock::new();
    APP.get_or_init(|| {
        let given = APP_VARS.map(|name| std::env::var(name).ok());
        App::resolve(BUILT, [given[0].as_deref(), given[1].as_deref()])
    })
    .clone()
}

/// The app `run` finds on this node: a test's own, by the profile it runs
/// (`with-app…`), so no test depends on what the build was given.
fn app_for(run: &IntegrationRunSpec) -> Option<App> {
    if cfg!(test) {
        return run.profile.starts_with("with-app").then(|| App { id: "7654321".into(), hash: "fedcba9876543210".repeat(2) });
    }
    own_app()
}

/// Whether this node holds Pill's own Telegram app
/// ([`pill_proto::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE`]).
pub(crate) fn holds_app() -> bool {
    own_app().is_some()
}

// ------------------------------------------------------------- a run's app

fn given<'a>(values: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    values.get(name).map(String::as_str).filter(|value| !value.trim().is_empty())
}

/// Whether `run` may sign in to Telegram: the built-in's own server alone,
/// never a plugin's.
fn check_run(run: &IntegrationRunSpec) -> Result<(), String> {
    if IDS.contains(&run.integration_id.as_str()) && run.program == PROGRAM && run.package_dir.is_none() {
        Ok(())
    } else {
        Err("only Pill's own Telegram integration signs in to Telegram".into())
    }
}

/// The app a profile signs in and runs with: this node's, whatever the
/// profile keeps.
fn app_of(run: &IntegrationRunSpec) -> Result<App, String> {
    app_for(run).ok_or_else(|| TELEGRAM_NO_DEFAULT_APP.to_owned())
}

/// Whether a Telegram profile may run: this node's app held and its session
/// kept, said in words that name the way back. Nothing for any other run, a
/// profile that pasted its session string included.
pub(super) fn ready(run: &IntegrationRunSpec, kept: &BTreeMap<String, String>) -> Result<(), String> {
    if run.telegram_auth.is_none() {
        return Ok(());
    }
    check_run(run)?;
    app_of(run)?;
    given(kept, TELEGRAM_SESSION_STRING_ENV).map(|_| ()).ok_or_else(|| SIGNED_OUT.to_owned())
}

/// This node's app, for a run of a profile that signed in with it.
pub(super) fn lent_app(run: &IntegrationRunSpec) -> Result<Option<App>, String> {
    if run.telegram_auth.is_none() {
        return Ok(None);
    }
    check_run(run)?;
    app_of(run).map(Some)
}

// ------------------------------------------------------------- the sign-in

/// What the driver may say, a line each. Its `Debug` is not made: one holds
/// the session.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Said {
    Qr {
        url: String,
        expires_in: u64,
    },
    Prompt {
        kind: OwnerStepPromptKind,
        #[serde(default)]
        hint: Option<String>,
        #[serde(default)]
        delivery: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    Session {
        session_string: String,
    },
    Expired,
    Error {
        message: String,
    },
}

/// Whether `session` reads as Telethon's `StringSession`: `1` and url-safe
/// base64, as the manifest's `session_string` pattern says.
fn session_ok(session: &str) -> bool {
    (101..=4096).contains(&session.len()) && session.starts_with('1') && session.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'=' | b'+' | b'/' | b'-'))
}

/// The driver's file name, by what it holds.
fn driver_name() -> String {
    let hex: String = Sha256::digest(DRIVER_SOURCE.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("telegram-auth-driver-{hex}.py")
}

/// How a sign-in ended otherwise than signed in.
type Ended = (OwnerStepSessionState, Option<String>);

fn failed(why: impl Into<String>) -> Ended {
    (OwnerStepSessionState::Failed, Some(why.into()))
}

/// A live sign-in's session, ended as failed when its task stops without
/// saying how (a panic): ending one that has ended does nothing.
struct Ending(NativeSession);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.end(OwnerStepSessionState::Failed, Some(1), Some("the sign-in stopped unexpectedly".into()));
    }
}

/// One sign-in, ready to start.
struct SignIn {
    python: PathBuf,
    driver: PathBuf,
    app: App,
    mode: TelegramAuthMode,
    secrets: PathBuf,
    wait: Duration,
}

impl Runner {
    /// The Python telegram-mcp is installed on, in this node's own install
    /// of it: `<install>/tools/telegram-mcp/bin/python`, never another copy
    /// on the `PATH`. The environment's folder is held inside the install by
    /// its real path; its `python` is a link to the base interpreter (uv's
    /// way) and is run by its own name, which is what makes it the
    /// environment's.
    fn telegram_python(&self) -> Result<PathBuf, String> {
        let again = "Telegram is not installed on this machine: add it again";
        let program = self.find(PROGRAM)?.ok_or(again)?;
        let install = self.uv_install_of(&program).ok_or(again)?;
        check_uv_python_floor(&install)?;
        let (folder, name) = if cfg!(windows) { ("Scripts", "python.exe") } else { ("bin", "python") };
        let folder = std::fs::canonicalize(install.join(UV_TOOLS).join(PROGRAM).join(folder)).map_err(|_| again)?;
        let python = folder.join(name);
        if !folder.starts_with(&install) || !std::fs::metadata(&python).is_ok_and(|meta| meta.is_file()) {
            return Err(again.into());
        }
        Ok(python)
    }

    /// A live Telegram sign-in for the owner
    /// ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepStart`] of
    /// a run with `telegram_auth`), in a task of its own under the hub's
    /// session id: refused at once, with nothing started, on a node with no
    /// app or an install that is not whole.
    pub(super) async fn telegram_sign_in_start(&self, session_id: &str, run: &IntegrationRunSpec, timeout_ms: u64) -> IntegrationResult {
        let Some(auth) = run.telegram_auth else { return refused("this run does not sign in to Telegram") };
        // Started beside its profile's removal as a program's sign-in is
        // ([`Runner::owner_step_start`]).
        let wipes = wipes_of(self, &run.integration_id, &run.profile);
        let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
        if wipes_of(self, &run.integration_id, &run.profile) != wipes {
            return refused(PROFILE_REMOVED);
        }
        let ready: Result<(SignIn, Vec<String>), String> = async {
            check_run(run)?;
            let secrets = self.secrets_file(&run.integration_id, &run.profile)?;
            let kept = read_secrets(&secrets)?;
            let app = app_of(run)?;
            let mut hidden: Vec<String> = kept.into_values().collect();
            hidden.push(app.hash.clone());
            let python = self.telegram_python()?;
            let driver = super::uber_guard::materialize_source_off_tokio(&self.data, &driver_name(), DRIVER_SOURCE, "Telegram's sign-in").await?;
            let wait = Duration::from_millis(timeout_ms.clamp(1_000, OWNER_STEP_SESSION_MAX_MS));
            Ok((SignIn { python, driver, app, mode: auth.mode, secrets, wait }, hidden))
        }
        .await;
        let (sign_in, hidden) = match ready {
            Ok(ready) => ready,
            Err(why) => return refused(&why),
        };
        let native = match self.owner_step_native(session_id, run, &hidden) {
            Ok(native) => native,
            Err(refusal) => return *refusal,
        };
        let runner = self.clone();
        let run = run.clone();
        tokio::spawn(async move {
            let native = Ending(native);
            match runner.telegram_sign_in(&native.0, &run, sign_in, wipes).await {
                Ok(()) => native.0.end(OwnerStepSessionState::Done, Some(0), None),
                Err((state, why)) => native.0.end(state, (state == OwnerStepSessionState::Failed).then_some(1), why),
            }
        });
        IntegrationResult::OwnerStepStarted { session_id: session_id.to_owned() }
    }

    /// The sign-in, to its end: the driver run, then the session it gave
    /// sealed in the profile's secrets, or how it ended otherwise. Nothing
    /// of the driver's group is left running either way. `wipes`: how often
    /// its profile was wiped as it started ([`wipes_of`]); wiped since,
    /// nothing is kept and it ends as called off, whatever the driver said.
    async fn telegram_sign_in(&self, native: &NativeSession, run: &IntegrationRunSpec, sign_in: SignIn, wipes: u64) -> Result<(), Ended> {
        let removed = || (wipes_of(self, &run.integration_id, &run.profile) != wipes).then(|| (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED.to_owned())));
        let scratch = self.telegram_scratch().map_err(failed)?;
        let mut answers = native.answers();
        let mut child = start(&sign_in, &self.path, &scratch.0).map_err(failed)?;
        let mut group = Ends::new(child.id());
        let ended = drive(native, &mut child, &mut answers, &sign_in).await;
        // One that said how it went is let end by itself, its line to
        // Telegram closed; any other is ended now.
        finish_group(&mut child, &mut group, if ended.is_ok() { END_WAIT } else { Duration::ZERO }).await;
        drop(group);
        drop(scratch);
        let session = ended.map_err(|ended| removed().unwrap_or(ended))?;

        let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
        // Called off, or no screen waiting, by the time it is kept (the
        // sheet's undo wipes the profile): nothing is written, so a wiped
        // profile's file is never made again.
        if let Some(removed) = removed() {
            return Err(removed);
        }
        if native.called_off() || native.forgotten() {
            return Err((OwnerStepSessionState::Cancelled, None));
        }
        let sealed = read_secrets(&sign_in.secrets).and_then(|mut kept| {
            kept.insert(TELEGRAM_SESSION_STRING_ENV.to_owned(), session);
            self.write_secrets(&sign_in.secrets, &kept)
        });
        sealed.map_err(|why| failed(format!("Signed in, but the session could not be kept on this machine: {why}. End it in Telegram, Settings, Devices")))
    }

    /// A folder of this sign-in's own, empty, gone with it.
    fn telegram_scratch(&self) -> Result<Scratch, String> {
        let runs = self.data.join(DIR).join(RUNS);
        private_dir(&runs)?;
        let folder = runs.join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir(&folder).map_err(|err| format!("a folder for the sign-in could not be made: {err}"))?;
        let scratch = Scratch(folder);
        private_dir(&scratch.0)?;
        Ok(scratch)
    }

    /// The owner's sign-out of a Telegram profile
    /// ([`pill_proto::integrations_exec::OwnerStep::Logout`]): its session
    /// forgotten here, and nothing else the profile keeps; Telegram lists the
    /// session until it is ended under Settings, Devices.
    pub(super) async fn telegram_sign_out(&self, run: &IntegrationRunSpec) -> IntegrationResult {
        if let Err(why) = check_run(run) {
            return refused(&why);
        }
        let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
        let forgotten = self.secrets_file(&run.integration_id, &run.profile).and_then(|file| {
            let mut kept = read_secrets(&file)?;
            match kept.remove(TELEGRAM_SESSION_STRING_ENV) {
                Some(_) => self.write_secrets(&file, &kept),
                None => Ok(()),
            }
        });
        match forgotten {
            Ok(()) => IntegrationResult::Ran(IntegrationRunOutput {
                exit_code: Some(0),
                stdout: "Signed out of Telegram on this machine. To end the session, open Settings, Devices in Telegram.\n".into(),
                stdout_base64: None,
                stdout_spool: None,
                stdout_spool_error: None,
                stderr: String::new(),
                truncated: false,
                duration_ms: 0,
                live_view_url: None,
            }),
            Err(why) => refused(&why),
        }
    }
}

/// Ends the driver's whole group once its leader has ended by itself, or
/// after `wait`. The group is signalled only while its leader is not reaped
/// yet, so its id can be no one else's; from then on the guard is let go,
/// and never signals an id the system may have given to another group.
async fn finish_group(child: &mut tokio::process::Child, group: &mut Ends, wait: Duration) {
    if let Some(leader) = group.pid().and_then(|pid| i32::try_from(pid).ok()).filter(|_| cfg!(unix)) {
        let deadline = tokio::time::Instant::now() + wait;
        let mut over = leader_ended(leader);
        while !over && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(25)).await;
            over = leader_ended(leader);
        }
        if over {
            group.fire();
            let _ = child.wait().await;
            return;
        }
    } else {
        let _ = tokio::time::timeout(wait, child.wait()).await;
    }
    end_group(child, group).await;
    // `end_group` signals nothing where the leader ended as it was called:
    // it is reaped by then.
    group.let_go();
}

/// The driver started in a process group of its own: the install's Python,
/// isolated (`-I`: no `PYTHON*` variable, user site or working folder on its
/// path), an environment of the node's own with nothing of the profile's.
fn start(sign_in: &SignIn, path: &std::ffi::OsString, folder: &Path) -> Result<tokio::process::Child, String> {
    let mut env = passthrough_env(path, |name| std::env::var(name).ok());
    // The profile's `HOME` is never needed; the person's is macOS's alone.
    if isolates_home() {
        env.insert(ISOLATED_HOME.0.to_owned(), folder.to_string_lossy().into_owned());
        if cfg!(windows) {
            for (_, sub) in WINDOWS_HOME_ENV.iter().filter(|(_, sub)| !sub.is_empty()) {
                private_dirs_under(folder, &sub.join("/"))?;
            }
            env.extend(windows_home_env(folder, folder).into_iter().map(|(name, at)| (name.to_owned(), at.to_string_lossy().into_owned())));
        }
    } else if let Ok(home) = std::env::var(ISOLATED_HOME.0) {
        env.insert(ISOLATED_HOME.0.to_owned(), home);
    }
    for name in ["PYTHON_DOTENV_DISABLED", "PYTHONDONTWRITEBYTECODE", "PYTHONUNBUFFERED"] {
        env.insert(name.to_owned(), "1".to_owned());
    }
    let mut command = tokio::process::Command::new(&sign_in.python);
    // `-I` leaves the last two variables unread: `-B` and `-u` say them.
    command.args(["-I", "-B", "-u"]).arg(&sign_in.driver).env_clear().envs(&env).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("the Telegram sign-in could not start: {err}"))
}

/// One line for the driver, its bytes cleared once written.
async fn tell(stdin: &mut tokio::process::ChildStdin, line: serde_json::Value) -> Result<(), Ended> {
    let mut bytes = line.to_string().into_bytes();
    bytes.push(b'\n');
    let wrote = async {
        stdin.write_all(&bytes).await?;
        stdin.flush().await
    }
    .await;
    bytes.iter_mut().for_each(|byte| *byte = 0);
    wrote.map_err(|_| failed("the Telegram sign-in stopped before it finished"))
}

/// Runs the driver's side of a sign-in: its events checked and shown, the
/// owner's answers handed to it, until it gives the session or it ends
/// otherwise.
async fn drive(native: &NativeSession, child: &mut tokio::process::Child, answers: &mut tokio::sync::mpsc::Receiver<Answer>, sign_in: &SignIn) -> Result<String, Ended> {
    const STOPPED: &str = "the Telegram sign-in stopped before it finished";
    const ODD: &str = "the Telegram sign-in said something it may not";
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else { return Err(failed(STOPPED)) };
    let id: u64 = sign_in.app.id.parse().map_err(|_| failed(TELEGRAM_NO_DEFAULT_APP))?;
    tell(&mut stdin, json!({ "api_id": id, "api_hash": sign_in.app.hash, "mode": sign_in.mode.as_str() })).await?;
    let deadline = tokio::time::Instant::now() + sign_in.wait;
    let mut cancel = native.cancelled();
    let mut idle = tokio::time::interval(IDLE_CHECK);
    let (mut held, mut buffer) = (Vec::new(), [0u8; 4096]);
    let (mut qr_seq, mut prompt_seq) = (0u64, 0u64);
    loop {
        if *cancel.borrow_and_update() {
            return Err((OwnerStepSessionState::Cancelled, None));
        }
        let read = tokio::select! {
            biased;
            _ = cancel.changed() => return Err((OwnerStepSessionState::Cancelled, None)),
            () = tokio::time::sleep_until(deadline) => return Err((OwnerStepSessionState::Expired, None)),
            _ = idle.tick() => {
                if native.forgotten() {
                    return Err((OwnerStepSessionState::Cancelled, Some("no screen was waiting for it any more".into())));
                }
                continue;
            }
            Some(answer) = answers.recv() => {
                tell(&mut stdin, json!({ "kind": answer.kind.as_str(), "value": answer.value.expose() })).await?;
                continue;
            }
            read = stdout.read(&mut buffer) => read.unwrap_or(0),
        };
        if read == 0 {
            return Err(failed(STOPPED));
        }
        held.extend_from_slice(&buffer[..read]);
        while let Some(end) = held.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = held.drain(..=end).collect();
            if line.len() > LINE_MOST {
                return Err(failed(ODD));
            }
            // What it said is never quoted: it may hold the session.
            let Ok(said) = serde_json::from_slice::<Said>(&line) else { return Err(failed(ODD)) };
            match said {
                Said::Qr { url, expires_in } => {
                    if !telegram_login_url(&url) {
                        return Err(failed("the Telegram sign-in gave a QR code that is not Telegram's"));
                    }
                    qr_seq += 1;
                    native.say("", OwnerStepParsed { qr_data: Some(url), qr_seq, expires_in_secs: Some(expires_in), ..OwnerStepParsed::default() });
                }
                Said::Prompt { kind, hint, delivery, error } => {
                    prompt_seq += 1;
                    native.say("", OwnerStepParsed { qr_seq, prompt: Some(OwnerStepPrompt { kind, seq: prompt_seq, hint, delivery, error }), ..OwnerStepParsed::default() });
                }
                Said::Session { session_string } => {
                    native.hide(&session_string);
                    if !session_ok(&session_string) {
                        return Err(failed("the Telegram sign-in gave no session this machine can keep"));
                    }
                    return Ok(session_string);
                }
                Said::Expired => return Err((OwnerStepSessionState::Expired, None)),
                Said::Error { message } => return Err(failed(owner_step_error_text(&message).unwrap_or_else(|| STOPPED.to_owned()))),
            }
        }
        if held.len() > LINE_MOST {
            return Err(failed(ODD));
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
