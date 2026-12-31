//! A browser driven by calls from elsewhere (`runtime.remote_browser`,
//! [`IntegrationRunSpec::remote_browser`]): Agent Browser's service and its
//! Chrome, held on this machine for a cloud sandbox or another machine.
//!
//! Every other call from elsewhere opens no Unix socket, listens nowhere, runs
//! no program but its own and reaches the hosts its manifest names
//! ([`crate::integration_egress`]). A browser needs each of those, and outlives
//! the call that opened it. So it is held by walls of its own, and nothing else
//! ever is ([`check`]):
//!
//! - **One room for each profile** ([`Room`]), kept between calls: its proxy,
//!   its two folders, and on Linux the user, network and process namespaces its
//!   service, its Chrome and every call that drives them are in. It ends, with
//!   every process in it, once its last browser is closed, [`IDLE`] after its
//!   last call, with its profile ([`end_profile`]) or with the node
//!   ([`end_all`]); on Linux by the kernel and all at once, however the node
//!   went. Which processes are in it is the kernel's to say, never a file, a
//!   name or a variable one of them could change ([`end_left`]).
//! - **No room has what another had.** One that ends is its profile's still
//!   until every call in it has left and every process has ended, and starts
//!   nothing more ([`Entered::start`]); no other is made before. And each has
//!   folders no other ever had ([`fresh`]), so were a process to outlive its
//!   room all the same, nothing of the next one's is in its reach.
//! - **The public web alone** ([`Egress::browser`]): 80 and 443, by name,
//!   every address the name gives public. The OS lets it connect to that proxy
//!   and, to drive its own browser, on Linux to the loopback of a network that
//!   holds nothing else, on macOS to a port of the node's own (`macos`).
//! - **Its own files alone.** It writes in its room's temporary and socket
//!   folders, beside the profile's for calls from elsewhere
//!   ([`short_dirs::For::Elsewhere`]), and reads its own program, the
//!   browser's folder and its settings; a `skills` call also the node's own
//!   copy of Agent Browser's guides ([`agent_browser_skills`]), which it never
//!   writes. Not the profile's folder,
//!   which a browser of this machine's own runs is installed in and keeps its
//!   sign-ins in: a call that could write there could change the program this
//!   machine then runs unconfined.
//! - **Its own sockets alone.** On Linux nothing holds a connection to a Unix
//!   socket by its path (Landlock not before ABI 9), so it sees a file system
//!   with none of the machine's in it ([`pill_platform::confinement::linux`]'s
//!   `View`). On macOS Seatbelt names the two folders.
//! - **No other process**, to signal, limit or look into: on Linux by Landlock
//!   from ABI 6 and its filter, on macOS by its profile (`seatbelt`), which
//!   starts from nothing at all.
//! - **Two programs**: Agent Browser's and the browser this machine has
//!   ([`find_browser`]), named by the node and never by the caller.
//!
//! **Chrome's own sandbox is off here** (`--no-sandbox`): it cannot be made
//! inside this one, which allows no namespace (Linux) nor a second Seatbelt
//! profile (macOS). A page that breaks out of its renderer is still in all of
//! the above: it has what the browser has, which is nothing of the person's.
//!
//! What a caller says cannot move any of this. The flags that would try are
//! refused ([`refused`]) to say so plainly, not to hold it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant};

use pill_proto::agent_browser::{AGENT_BROWSER, AgentBrowserCall, batch_commands, blocked_batch_command, blocked_in_batch};

use super::*;
use crate::integration_egress::{Egress, Net};

#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod leftovers;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod relay;
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod seatbelt;

/// How long a browser nobody drives is kept.
const IDLE: Duration = Duration::from_secs(30 * 60);

/// The most browsers' rooms a machine keeps at once, one for each profile.
const ROOMS_MOST: usize = 8;

/// The most sessions (`--session`), each a browser of its own, a room holds
/// where each has a port of its own (macOS).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SESSIONS_MOST: usize = 4;

/// How long a room that ends waits for the calls in it to, each once its
/// program has been ended.
const ENDING: Duration = Duration::from_secs(2);

/// The folder in its temporary one it is told is its `HOME` (Linux) and its
/// `XDG` folders are in: what it keeps between its rooms ([`retire`]).
const HOME: &str = "home";
/// The folder in its temporary one every call starts in, and it saves to.
const WORK: &str = "work";
/// The settings Agent Browser is told of, so it looks for none of the
/// person's: empty ones, beside its two folders and in neither, so nothing in
/// there changes them and they are there for as long as its service is.
const SETTINGS: &str = "agent-browser.json";
/// What they hold.
const NO_SETTINGS: &str = "{}\n";
/// The variable it is told of them by. One that names a file is all it reads
/// (`cli/src/flags.rs` `load_config`, v0.45.0): neither the person's
/// `~/.agent-browser/config.json` nor an `agent-browser.json` where it starts.
const SETTINGS_ENV: &str = "AGENT_BROWSER_CONFIG";
/// The folder any other run's are in ([`own_settings`]), of its profile's or
/// of the run's own.
const SETTINGS_DIR: &str = "settings";

/// What Chrome is started with, one a line, over Agent Browser's own: later
/// ones win. Its own sandbox off (above); its shared memory in its own
/// temporary folder; no traffic that goes round a proxy; and an empty page to
/// start with, not Google's own, which asks the web for a dozen things.
const CHROME_ARGS: &[&str] = &["--no-sandbox", "--disable-dev-shm-usage", "--disable-quic", "--force-webrtc-ip-handling-policy=disable_non_proxied_udp", "--disable-breakpad", "about:blank"];

/// Whether this machine, which holds a call's network as `net`, holds a
/// browser too. On Linux only in namespaces of its own, tried whole once
/// ([`pill_platform::confinement::linux::browser_works`]): Landlock's TCP rules
/// hold ports, not addresses, and no connection to a Unix socket at all.
pub(crate) fn held(net: Net) -> bool {
    match net {
        Net::Seatbelt => cfg!(target_os = "macos"),
        Net::UserNetns => {
            #[cfg(target_os = "linux")]
            {
                pill_platform::confinement::linux::browser_works()
            }
            #[cfg(not(target_os = "linux"))]
            {
                false
            }
        }
        Net::LandlockTcp | Net::AppContainer => false,
    }
}

/// Whether `run`, a call from elsewhere, is one of a browser to be held here,
/// or why it may not be: the hub's word for it is checked again, whatever it
/// said. Only Agent Browser's own, on a machine that holds one, with nothing in
/// its words that names another browser, program, proxy or machine.
pub(super) fn check(run: &IntegrationRunSpec, argv: &[String]) -> Result<(), String> {
    if run.integration_id != AGENT_BROWSER || run.program != AGENT_BROWSER {
        return Err(format!("{} is not a browser this machine knows how to hold for another machine or a sandbox: it is never run unconfined", run.program));
    }
    if !crate::integration_egress::net().is_some_and(held) {
        return Err("this machine cannot hold a browser for another machine or a sandbox (macOS, or Linux 6.12 or later with unprivileged user namespaces and Landlock): it is never run unconfined".into());
    }
    match refused(argv).or_else(|| refused_batch(run, argv, None)) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// [`check`], of what is piped to it: `batch` reads its commands there. Any
/// other run of Agent Browser, this machine's own included, may do more than
/// one from elsewhere, but its batch no more than it could itself
/// ([`blocked_in_batch`]), as the hub held it before it was sent.
pub(super) fn check_input(run: &IntegrationRunSpec, stdin: Option<&[u8]>) -> Result<(), String> {
    let why = if run.proxied && run.remote_browser { stdin.and_then(|stdin| refused_batch(run, &run.argv, Some(stdin))) } else { blocked_in_batch(run, stdin) };
    why.map_or(Ok(()), Err)
}

/// The flags a call from elsewhere may not give, and what each would do.
const REFUSED_FLAGS: &[(&str, &str)] = &[
    ("--executable-path", "the machine's own browser is used"),
    ("--engine", "the machine's own browser is used"),
    ("--device", "the machine's own browser is used"),
    ("-p", "a cloud browser is not driven through a held one"),
    ("--provider", "a cloud browser is not driven through a held one"),
    ("--cdp", "it attaches to no other browser"),
    ("--cdp-headers", "it attaches to no other browser"),
    ("--auto-connect", "it attaches to no other browser"),
    ("--proxy", "its network is the machine's to set"),
    ("--proxy-bypass", "its network is the machine's to set"),
    ("--args", "the browser's own flags are the machine's to set"),
    ("--extension", "it loads no extension"),
    ("--headed", "it opens no window on that machine's screen"),
    ("--profile", "it reads none of that machine's files"),
    ("--state", "it reads none of that machine's files"),
    ("--config", "it reads none of that machine's files"),
    ("--init-script", "it reads none of that machine's files"),
    ("--action-policy", "it reads none of that machine's files"),
    ("--ca-cert", "it reads none of that machine's files"),
    ("--allow-file-access", "it reads none of that machine's files"),
    ("--namespace", "its sessions are kept where the machine says"),
    ("--download-path", "what it saves is kept in the browser's own folder"),
    ("--screenshot-dir", "what it saves is kept in the browser's own folder"),
];

/// Its commands a call from elsewhere may not give.
const REFUSED_COMMANDS: &[(&str, &str)] = &[
    ("install", "a browser is installed on that machine itself, in Settings -> Integrations"),
    ("connect", "it attaches to no other browser"),
    ("mcp", "each call is one command"),
    ("chat", "each call is one command"),
    ("inspect", "it opens no window on that machine's screen"),
];

/// Why the words of a call from elsewhere are refused, if they are: a flag of
/// [`REFUSED_FLAGS`] anywhere before a lone `--`, by itself or with `=`, or a
/// command of [`REFUSED_COMMANDS`]. Said before anything starts; the walls
/// hold whatever is said.
fn refused(argv: &[String]) -> Option<String> {
    let call = AgentBrowserCall::read(argv);
    if let Some((command, why)) = REFUSED_COMMANDS.iter().find(|(command, _)| call.command == Some(command)) {
        return Some(format!("`{command}` is not for a call from another machine or a sandbox: {why}"));
    }
    let mut words = argv.iter().map(String::as_str).take_while(|word| *word != "--");
    while let Some(word) = words.next() {
        // `wait --state visible` is the command's own, and says how an element
        // is to be: anything else after it is a file, as before any command.
        if word == "--state" && call.command == Some("wait") && words.clone().next().is_some_and(|state| ["visible", "hidden", "attached", "detached"].contains(&state)) {
            continue;
        }
        let name = word.split_once('=').map_or(word, |(name, _)| name);
        // `--headed false` says what it is anyway.
        if name == "--headed" && (word == "--headed=false" || words.clone().next() == Some("false")) {
            continue;
        }
        if let Some((flag, why)) = REFUSED_FLAGS.iter().find(|(flag, _)| name.eq_ignore_ascii_case(flag)) {
            return Some(format!("`{flag}` is not for a call from another machine or a sandbox: {why}"));
        }
    }
    None
}

/// Why one of the commands `batch` runs is refused, if one is, each held to
/// what a call of its own is: those in its words, each a command line, and the
/// ones in `stdin`, a list of lists of words. Both, whichever of the two it
/// then runs. Said before anything starts, as [`refused`] is, and no more what
/// holds it.
fn refused_batch(run: &IntegrationRunSpec, argv: &[String], stdin: Option<&[u8]>) -> Option<String> {
    let commands = match batch_commands(argv, stdin) {
        Ok(commands) => commands?,
        Err(why) => return Some(why),
    };
    let opts = EscapeOptions::of_run_on(run, cfg!(windows));
    commands.iter().find_map(|words| {
        let blocked = blocked_batch_command(run, words).or_else(|| refused(words));
        blocked.or_else(|| proxied_escaping_word_with(words, opts, &run.non_path_flags, &run.non_path_positionals).map(|word| escape_reason(word)))
    })
}

/// What a call from elsewhere that drives no held browser has instead of its
/// profile's folder and its two short ones: folders of `scratch`, the run's
/// own, gone with it. Its program starts no browser there and keeps nothing.
/// The profile's folder is where this machine's own runs install the browser
/// they, and a held one, then run ([`find_browser`]): a call that could write
/// there (`-p`, one sure to open no browser, as `skills` is, or one of a hub
/// that offers no held browser) could leave another program in its place.
pub(super) fn keep_apart(run: &IntegrationRunSpec, env: &mut BTreeMap<String, String>, scratch: &Path) -> Result<bool, String> {
    if run.integration_id != AGENT_BROWSER {
        return Ok(false);
    }
    let sockets = short_dirs::socket_dir_env(AGENT_BROWSER).map(|name| (name, "s"));
    for (name, sub) in ISOLATED_ENV.iter().copied().chain(sockets).chain(isolates_home().then_some((ISOLATED_HOME.0, HOME))) {
        let dir = scratch.join(sub);
        private_dir(&dir)?;
        env.insert(name.to_owned(), dir.to_string_lossy().into_owned());
    }
    env.insert(GIT_CONFIG_GLOBAL.0.to_owned(), scratch.join("gitconfig").to_string_lossy().into_owned());
    Ok(true)
}

/// Points any run of Agent Browser that drives no held browser, this
/// machine's own included, at empty settings of Pill's own in `folder` (its
/// profile's, or its own where it is kept from that: [`keep_apart`]). On macOS
/// `HOME` is the person's, whose `~/.agent-browser/config.json` could name
/// their Chrome's profile, a browser to attach to or a program to run: all that
/// a caller's own words are refused. Said last, over whatever else says it.
/// Looked at before each run, as a run of this machine's own may write where it
/// likes: a link is refused, and anything else in them is written over.
pub(super) fn own_settings(run: &IntegrationRunSpec, env: &mut BTreeMap<String, String>, folder: &Path) -> Result<(), String> {
    if run.integration_id != AGENT_BROWSER {
        return Ok(());
    }
    let file = private_dirs_under(folder, SETTINGS_DIR)?.join(SETTINGS);
    check_profile_leaf_file(&file, "the browser's settings file")?;
    if !std::fs::read(&file).is_ok_and(|kept| kept == NO_SETTINGS.as_bytes()) {
        seed_one(folder, &format!("{SETTINGS_DIR}/{SETTINGS}"), NO_SETTINGS.as_bytes(), true).map_err(|err| format!("the browser's settings could not be written: {err}"))?;
    }
    env.insert(SETTINGS_ENV.to_owned(), file.to_string_lossy().into_owned());
    Ok(())
}

// ------------------------------------------------------------- its browser

/// The browser this machine has for it: its program, and the folder it was
/// installed in, which it runs its own helpers and reads its own files from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Browser {
    pub(super) program: PathBuf,
    pub(super) dir: PathBuf,
}

/// Where a browser is on this machine, looked for in the order Agent Browser
/// looks: the one its own `install` put in `homes` (each a `HOME` of this
/// machine's own runs), the newest first, then the system's. By the file that
/// is one and never by a name on the `PATH`: `google-chrome` there is a shell
/// script.
pub(super) fn find_browser(homes: &[PathBuf]) -> Option<Browser> {
    let mut found: Vec<(Vec<u64>, PathBuf)> = Vec::new();
    for home in homes {
        let Ok(entries) = std::fs::read_dir(home.join(".agent-browser").join("browsers")) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(version) = name.to_str().and_then(|name| name.strip_prefix("chrome-")) else { continue };
            found.push((version.split('.').map(|part| part.parse().unwrap_or(0)).collect(), entry.path()));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let installed = found.into_iter().flat_map(|(_, dir)| INSTALLED.iter().map(move |(folder, program)| (dir.join(folder), *program)));
    installed.chain(SYSTEM.iter().map(|(dir, program)| (PathBuf::from(dir), *program))).find_map(|(dir, program)| browser_in(&dir, program))
}

/// Where in a folder Agent Browser's `install` made its browser is: the folder
/// to run it from, and its program in that.
#[cfg(target_os = "macos")]
const INSTALLED: &[(&str, &str)] = &[
    ("Google Chrome for Testing.app", "Contents/MacOS/Google Chrome for Testing"),
    ("chrome-mac-arm64/Google Chrome for Testing.app", "Contents/MacOS/Google Chrome for Testing"),
    ("chrome-mac-x64/Google Chrome for Testing.app", "Contents/MacOS/Google Chrome for Testing"),
];
#[cfg(not(target_os = "macos"))]
const INSTALLED: &[(&str, &str)] = &[("chrome-linux64", "chrome"), ("", "chrome")];

/// The system's own.
#[cfg(target_os = "macos")]
const SYSTEM: &[(&str, &str)] = &[("/Applications/Google Chrome.app", "Contents/MacOS/Google Chrome"), ("/Applications/Chromium.app", "Contents/MacOS/Chromium")];
#[cfg(not(target_os = "macos"))]
const SYSTEM: &[(&str, &str)] = &[
    ("/opt/google/chrome", "chrome"),
    ("/usr/lib/chromium", "chromium"),
    ("/usr/lib/chromium-browser", "chromium-browser"),
    ("/usr/lib64/chromium-browser", "chromium-browser"),
    ("/usr/lib64/chromium", "chromium"),
];

/// The browser in `dir`, links followed, where it is one: a plain file that
/// runs, in a folder only this user or the system writes in, and in none that
/// others share.
fn browser_in(dir: &Path, program: &str) -> Option<Browser> {
    let dir = std::fs::canonicalize(dir).ok()?;
    let program = std::fs::canonicalize(dir.join(program)).ok().filter(|program| program.starts_with(&dir))?;
    if !program.is_file() || !crate::setup::runnable(&program) || dir.ancestors().nth(2).is_none() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid takes no arguments and never fails.
        let me = unsafe { libc::geteuid() };
        let kept = |path: &Path| std::fs::metadata(path).is_ok_and(|meta| (meta.uid() == me || meta.uid() == 0) && meta.mode() & 0o002 == 0);
        if !kept(&dir) || !kept(&program) {
            return None;
        }
    }
    Some(Browser { program, dir })
}

// ---------------------------------------------------------------- its room

/// The node's data folder, the integration and the profile a room is of.
type Key = (PathBuf, String, String);

/// Every room on this machine, by whose it is: one that ends too, until it has
/// ([`Room::end`]).
fn rooms() -> MutexGuard<'static, HashMap<Key, Arc<Room>>> {
    static ROOMS: OnceLock<Mutex<HashMap<Key, Arc<Room>>>> = OnceLock::new();
    ROOMS.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// One at a time makes or ends the room `key` is of, however long that takes:
/// what is made in its folders is never cleared by one that ends. Held by
/// nobody who has [`rooms`], so no other profile's calls wait.
fn turn(key: &Key) -> Arc<Mutex<()>> {
    static TURNS: OnceLock<Mutex<HashMap<Key, Weak<Mutex<()>>>>> = OnceLock::new();
    let mut turns = TURNS.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
    turns.retain(|_, turn| turn.strong_count() > 0);
    if let Some(turn) = turns.get(key).and_then(Weak::upgrade) {
        return turn;
    }
    let turn = Arc::default();
    turns.insert(key.clone(), Arc::downgrade(&turn));
    turn
}

/// The node is stopping: no room is made any more.
static STOPPING: AtomicBool = AtomicBool::new(false);

/// What a profile's browser is held in between the calls that drive it.
struct Room {
    egress: Arc<Egress>,
    /// The profile's folders ([`short_dirs::For::Elsewhere`]), which its own
    /// are beside.
    of: short_dirs::Dirs,
    /// Its own, and no other room's ever ([`fresh`]).
    dirs: short_dirs::Dirs,
    /// The node's data folder.
    #[cfg(target_os = "macos")]
    data: PathBuf,
    #[cfg(target_os = "linux")]
    namespaces: Arc<pill_platform::confinement::linux::Namespaces>,
    /// Held by a call while it starts its program, and by what ends the room as
    /// it says so: a program is started before that, and then it is there to be
    /// ended, or never.
    door: RwLock<()>,
    state: Mutex<State>,
}

struct State {
    /// The session of each call in it now.
    calls: Vec<String>,
    last: Instant,
    /// It has ended, or is about to: no call enters it, nor starts anything.
    ended: bool,
    #[cfg(target_os = "macos")]
    sessions: Vec<Arc<macos::Session>>,
}

impl std::fmt::Debug for Room {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Room").field("egress", &self.egress).finish_non_exhaustive()
    }
}

impl Room {
    /// A new one for the profile whose folders are `of`, of the node whose data
    /// is `data`. Whatever an earlier one left (a node that was killed) is
    /// ended and cleared first; where it does not end, none is made.
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
    fn new(data: &Path, of: short_dirs::Dirs) -> Result<Room, String> {
        let root = root_of(&of)?;
        if !end_left(root) {
            return Err(NOT_ENDED.into());
        }
        retire_all(root);
        let dirs = fresh(root)?;
        let made = (|| {
            for dir in [dirs.tmp.join(HOME), dirs.tmp.join(WORK)] {
                private_dir(&dir)?;
            }
            std::fs::write(root.join(SETTINGS), NO_SETTINGS).map_err(|err| format!("the browser's settings could not be written: {err}"))?;
            #[cfg(target_os = "linux")]
            let (net, listener, namespaces) = {
                // Free in a network made for it alone.
                let port = 49152 + (uuid::Uuid::new_v4().as_u128() % (65000 - 49152 + 1)) as u16;
                let (namespaces, listener) = pill_platform::confinement::linux::Namespaces::new(port).map_err(|err| format!("a network of the browser's own could not be made: {err}"))?;
                (Net::UserNetns, listener, Arc::new(namespaces))
            };
            #[cfg(not(target_os = "linux"))]
            let (net, listener) = (Net::Seatbelt, std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(|err| format!("the browser's network proxy could not listen: {err}"))?);
            Ok(Room {
                egress: Arc::new(Egress::browser(listener, net)?),
                of: of.clone(),
                dirs: dirs.clone(),
                #[cfg(target_os = "macos")]
                data: data.to_path_buf(),
                #[cfg(target_os = "linux")]
                namespaces,
                door: RwLock::default(),
                state: Mutex::new(State {
                    calls: Vec::new(),
                    last: Instant::now(),
                    ended: false,
                    #[cfg(target_os = "macos")]
                    sessions: Vec::new(),
                }),
            })
        })();
        if made.is_err() {
            retire(root, &dirs);
        }
        made
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a call may enter it: it is not ending, and what holds it has not
    /// ended by itself.
    fn open(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.namespaces.ended() {
            return false;
        }
        !self.state().ended
    }

    /// Whether a service of its own is still there to be called.
    fn serves(&self) -> bool {
        std::fs::read_dir(&self.dirs.sockets).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().extension().is_some_and(|ext| ext == "sock")))
    }

    /// The session `name`'s own marks and ports, made anew where its browser is
    /// not there any more. Asked in the profile's [`turn`].
    #[cfg(target_os = "macos")]
    fn session(&self, name: &str) -> Result<Arc<macos::Session>, String> {
        if !self.end_closed_sessions() {
            return Err(NOT_ENDED.into());
        }
        let mut state = self.state();
        if let Some(known) = state.sessions.iter().find(|known| known.name == name) {
            return Ok(known.clone());
        }
        if state.sessions.len() >= SESSIONS_MOST {
            let names = state.sessions.iter().map(|session| session.name.as_str()).collect::<Vec<_>>().join(", ");
            return Err(format!("this machine holds at most {SESSIONS_MOST} sessions of a browser for other machines and sandboxes: use one of {names}, or close one first"));
        }
        let mark = format!("{}.{}", mark(&self.dirs.sockets), &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let session = Arc::new(macos::Session::new(name, mark, free_port()?).map_err(|err| format!("the browser could not be given a port: {err}"))?);
        state.sessions.push(session.clone());
        Ok(session)
    }

    /// Lets go each session whose service is gone and no call is in, and its
    /// ports with it, once every process of its own has ended: whether all did.
    #[cfg(target_os = "macos")]
    fn end_closed_sessions(&self) -> bool {
        let closed: Vec<Arc<macos::Session>> = {
            let state = self.state();
            state.sessions.iter().filter(|session| !state.calls.contains(&session.name) && !self.dirs.sockets.join(format!("{}.sock", session.name)).exists()).cloned().collect()
        };
        closed.into_iter().all(|session| {
            let ended = macos::end_marked(&session.mark);
            if ended {
                self.state().sessions.retain(|known| !Arc::ptr_eq(known, &session));
            }
            ended
        })
    }

    /// Ends every process in it now: whether none is left.
    #[cfg(target_os = "linux")]
    fn end_processes(&self) -> bool {
        self.namespaces.end_all() && root_of(&self.of).is_ok_and(end_left)
    }

    #[cfg(target_os = "macos")]
    fn end_processes(&self) -> bool {
        macos::end_marked(&mark(&self.dirs.sockets))
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn end_processes(&self) -> bool {
        true
    }

    /// Ends it: its network, every process in it, and what the browser left in
    /// its folders. No call in it starts anything from here on; those that had
    /// are waited for, [`ENDING`] at most. Whether every call has left it and
    /// nothing of it is left running. Where that is not so it is its profile's
    /// still, so no other is made, and this is asked again: as the last call
    /// leaves ([`Entered`]), and by whoever next wants one ([`enter`]).
    fn end(&self) -> bool {
        {
            let _door = self.door.write().unwrap_or_else(PoisonError::into_inner);
            self.state().ended = true;
        }
        self.egress.stop();
        #[cfg(target_os = "macos")]
        {
            // (Taken first: what each waits for is not waited for by whoever
            // asks of the room's state.)
            let sessions = std::mem::take(&mut self.state().sessions);
            sessions.iter().for_each(|session| session.end());
        }
        let since = Instant::now();
        let gone = loop {
            // Asked first: one that left before had nothing running after.
            let left = self.state().calls.is_empty();
            let none = self.end_processes();
            if left || !none || since.elapsed() >= ENDING {
                break left && none;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        if !gone {
            tracing::warn!("a browser held for other machines has not ended yet: its network is closed, it starts nothing more, and no other is made for its profile until it has");
        } else if let Ok(root) = root_of(&self.of) {
            retire(root, &self.dirs);
        }
        gone
    }
}

/// What is said where a held browser's processes would not end.
const NOT_ENDED: &str = "a browser this machine held before for another machine or a sandbox has not ended yet: try again in a moment, or restart pill.dev on that machine";

/// What a call is told that had entered a room as it ended, and had started
/// nothing yet.
const ENDED: &str = "the browser this call was to drive was closed as it began: try again";

/// The folder a profile's two are in: its rooms' own are beside them, and
/// nothing held writes in it.
fn root_of(dirs: &short_dirs::Dirs) -> Result<&Path, String> {
    dirs.tmp.parent().ok_or_else(|| "the browser's folder has none above it".into())
}

/// How long the name of a room's own folder is: as short as it may be, as a
/// Unix socket's path holds little and Chrome's own are long
/// ([`short_dirs`]). (Of 60 million, chosen anew for each room.)
const NAMED: usize = 5;

/// Two folders in `root` that no room had before: a process that outlived one
/// has neither by any name it knows.
fn fresh(root: &Path) -> Result<short_dirs::Dirs, String> {
    for _ in 0..16 {
        let mut number = uuid::Uuid::new_v4().as_u128();
        let name: String = std::iter::repeat_with(|| {
            let digit = char::from_digit((number % 36) as u32, 36).unwrap_or('0');
            number /= 36;
            digit
        })
        .take(NAMED)
        .collect();
        let dirs = short_dirs::Dirs { sockets: root.join(format!("{name}s")), tmp: root.join(name) };
        match std::fs::create_dir(&dirs.tmp) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("the browser's folder could not be made: {err}")),
        }
        private_dir(&dirs.tmp)?;
        private_dir(&dirs.sockets)?;
        // What an earlier room's kept: another's folder now, and in no other
        // place.
        if plain(&root.join(HOME))
            && let Err(err) = std::fs::rename(root.join(HOME), dirs.tmp.join(HOME))
        {
            tracing::warn!("what a held browser kept could not be given to the next: {err}");
        }
        return Ok(dirs);
    }
    Err("the browser's folder could not be made: every name tried is taken".into())
}

/// Whether `dir` is a folder, and no link to one.
fn plain(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir())
}

/// Clears what a room that has ended had in `root`: its sockets, and its
/// temporary files (Chrome's own profile, with its cookies, among them) but for
/// [`HOME`], kept there for the next. No link is followed, and folders made in
/// one another past what a stack holds, as what was in there may have left, do
/// not end the node.
fn retire(root: &Path, dirs: &short_dirs::Dirs) {
    let (home, kept) = (dirs.tmp.join(HOME), root.join(HOME));
    if plain(&home) && std::fs::symlink_metadata(&kept).is_err() {
        // (One it cannot be moved from goes with the rest.)
        let _ = std::fs::rename(&home, &kept);
    }
    for dir in [&dirs.sockets, &dirs.tmp] {
        if let Err(err) = pill_platform::sealed_root::at::remove_tree(dir)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("a held browser's files could not be removed: {err}");
        }
    }
}

/// The folders rooms left in `root`: each pair by the first one's name.
fn left_in(root: &Path) -> Vec<short_dirs::Dirs> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let named = |name: &str| name.len() == NAMED && name.bytes().all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase());
    let mut names: Vec<String> = entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).map(|name| name.strip_suffix('s').filter(|name| named(name)).map_or(name.clone(), str::to_owned)).filter(|name| named(name)).collect();
    names.sort();
    names.dedup();
    names.into_iter().map(|name| short_dirs::Dirs { sockets: root.join(format!("{name}s")), tmp: root.join(name) }).collect()
}

/// [`retire`], of every room that left its folders in `root`.
fn retire_all(root: &Path) {
    for dirs in left_in(root) {
        retire(root, &dirs);
    }
}

/// A port nothing listens on, for a browser to be debugged on: below those a
/// system gives out by itself, so it is no other program's later by chance.
/// Should one take it all the same, nothing is ever sent there
/// ([`macos::Session`]): the browser does not start.
#[cfg(target_os = "macos")]
fn free_port() -> Result<u16, String> {
    let mut tried = (0..200).map(|_| 20000 + (uuid::Uuid::new_v4().as_u128() % 28000) as u16);
    tried.find(|port| std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, *port)).is_ok()).ok_or_else(|| "no port is free for the browser to be driven on".into())
}

/// Ends what an earlier room of the profile whose folders are in `root` left
/// running: whether none is left. On Linux each process that sees the machine's
/// files as a held browser does, with a folder in `root` among them: a mount the
/// kernel tells of, and none of them can change. (There is one only where an
/// earlier node's own namespaces did not end with it.)
#[cfg(target_os = "linux")]
fn end_left(root: &Path) -> bool {
    #[cfg(test)]
    if tests::LEFT_RUNNING.get() {
        return false;
    }
    both_names(&[root.to_path_buf()]).iter().all(|root| pill_platform::confinement::linux::end_seeing(root))
}

/// The same on macOS, by the mark the sandbox of each of the profile's rooms
/// has ([`macos::MARKS`]).
#[cfg(target_os = "macos")]
fn end_left(root: &Path) -> bool {
    macos::end_marked(&mark(root))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn end_left(_root: &Path) -> bool {
    true
}

/// The mark of what is in `folder`: a node's, of its data folder; a profile's,
/// of the one its rooms' are in; and a room's own, of its sockets'. The same for
/// whoever asks, and no two folders'.
#[cfg(target_os = "macos")]
fn mark(folder: &Path) -> String {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;
    let of = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let sum = Sha256::digest(of.as_os_str().as_bytes());
    format!("{}{}", macos::MARKS, sum.iter().take(12).map(|byte| format!("{byte:02x}")).collect::<String>())
}

/// At the node's start, before any run: ends every browser a node with this
/// `data` that did not stop as it should have left held here, and clears its
/// folders. How many rooms' that was. (One whose profile is gone by now is ended
/// too, on macOS by the node's own mark; on Linux it ended with that node.)
pub(super) fn sweep(data: &Path) -> usize {
    #[cfg(target_os = "macos")]
    if !macos::end_marked(&mark(data)) {
        tracing::warn!("a browser held for other machines before this start has not ended: it is ended before its profile's is next opened");
        return 0;
    }
    let mut swept = 0;
    for root in roots(data) {
        let left = left_in(&root);
        if left.is_empty() {
            continue;
        }
        if !end_left(&root) {
            tracing::warn!("a browser held for other machines before this start has not ended: it is ended before its profile's is next opened");
            continue;
        }
        left.iter().for_each(|dirs| retire(&root, dirs));
        swept += left.len();
    }
    swept
}

/// Every folder of the node whose data is `data` that a profile's rooms may be
/// in: those in this user's short one that say they are this node's
/// ([`short_dirs`]), and those in its own data.
#[cfg(unix)]
fn roots(data: &Path) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let Ok(data) = std::fs::canonicalize(data) else { return Vec::new() };
    let within = |parent: PathBuf| std::fs::read_dir(parent).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|dir| plain(dir));
    let says = |dir: &PathBuf| {
        let said = std::fs::symlink_metadata(dir.join("node")).is_ok_and(|meta| meta.is_file() && meta.len() < 64 << 10).then(|| std::fs::read(dir.join("node")).ok()).flatten();
        said.is_some_and(|said| said.strip_suffix(b"\n") == Some(data.as_os_str().as_bytes()))
    };
    let mut roots: Vec<PathBuf> = short_dirs::parents().into_iter().filter(|parent| plain(parent)).flat_map(within).filter(says).collect();
    roots.extend(within(data.join(DIR).join(short_dirs::KEPT)));
    roots
}

#[cfg(not(unix))]
fn roots(_data: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// One call's place in its profile's room, until it is dropped.
#[derive(Debug)]
pub(super) struct Entered {
    key: Key,
    room: Arc<Room>,
    /// The session it is of.
    name: String,
    /// The call closes a browser, or may (`batch`): with it the last, the room
    /// goes.
    closes: bool,
    #[cfg(target_os = "macos")]
    session: Arc<macos::Session>,
    /// Told when the call is over.
    over: Arc<AtomicBool>,
}

impl Drop for Entered {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        let last_of_ended = {
            let mut state = self.room.state();
            if let Some(at) = state.calls.iter().position(|call| *call == self.name) {
                state.calls.swap_remove(at);
            }
            state.last = Instant::now();
            state.ended && state.calls.is_empty()
        };
        if last_of_ended {
            // What ends it may have stopped waiting for this one: it is ended
            // whole here, whichever way the call went.
            let (key, room) = (self.key.clone(), self.room.clone());
            let _ = std::thread::Builder::new().name("browser-room-end".into()).spawn(move || finish(&key, &room));
        } else if self.closes {
            let (key, room) = (self.key.clone(), Arc::downgrade(&self.room));
            // Its service says it closed a moment before it is gone.
            let _ = std::thread::Builder::new().name("browser-room-close".into()).spawn(move || {
                for _ in 0..40 {
                    std::thread::sleep(Duration::from_millis(50));
                    match room.upgrade() {
                        Some(room) if room.serves() => {}
                        Some(_) => break,
                        None => return,
                    }
                }
                if !end_if(&key, &room, |room| !room.serves()) {
                    // Others are open: what was this one's goes alone.
                    #[cfg(target_os = "macos")]
                    if let Some(room) = room.upgrade() {
                        let turn = turn(&key);
                        let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
                        room.end_closed_sessions();
                    }
                }
            });
        }
    }
}

/// Ends `room`, already said to, now that no call is in it; the profile `key`
/// is of has none from then on.
fn finish(key: &Key, room: &Arc<Room>) {
    let turn = turn(key);
    let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
    if rooms().get(key).is_some_and(|kept| Arc::ptr_eq(kept, room)) {
        let_go(key, room);
    }
}

/// Ends `room`, the one `key` is of, which is let go only once it has ended:
/// whether it has. Asked in the profile's [`turn`].
fn let_go(key: &Key, room: &Room) -> bool {
    let ended = room.end();
    if ended {
        rooms().remove(key);
    }
    ended
}

/// Ends the room `key` is of if it is still `room`, no call is in it and `so`
/// holds: whether it was to be. No call enters it meanwhile.
fn end_if(key: &Key, room: &Weak<Room>, so: impl Fn(&Room) -> bool) -> bool {
    let turn = turn(key);
    let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(this) = room.upgrade() else { return false };
    if !rooms().get(key).is_some_and(|kept| Arc::ptr_eq(kept, &this)) || !this.state().calls.is_empty() || !so(&this) {
        return false;
    }
    let_go(key, &this);
    true
}

/// Ends `room` once nobody has driven its browser for `idle`, or where it was
/// ended and something of it was left, looking every `every`; gone when the room
/// is.
fn watch(key: Key, room: Weak<Room>, idle: Duration, every: Duration) {
    let _ = std::thread::Builder::new().name("browser-room-idle".into()).spawn(move || {
        while room.strong_count() > 0 {
            std::thread::sleep(every);
            end_if(&key, &room, |room| !room.open() || room.state().last.elapsed() >= idle);
        }
    });
}

/// The rooms of a node's data folder are its own: two nodes of a user never
/// share one.
fn key(data: &Path, integration: &str, profile: &str) -> Key {
    (std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf()), integration.to_owned(), profile.to_owned())
}

/// Enters the room of `run`'s profile, made where there is none, its folders
/// `dirs`.
pub(super) fn enter(data: &Path, run: &IntegrationRunSpec, argv: &[String], dirs: &short_dirs::Dirs) -> Result<Entered, String> {
    let key = key(data, &run.integration_id, &run.profile);
    let call = AgentBrowserCall::read(argv);
    let closes = matches!(call.command, Some("close" | "quit" | "exit" | "batch"));
    let name = call.session.unwrap_or("default").to_owned();
    let full = || format!("this machine holds {ROOMS_MOST} browsers for other machines and sandboxes already: close one first");
    let turn = turn(&key);
    let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = rooms().get(&key).cloned();
    let room = match kept {
        Some(room) if room.of == *dirs && room.open() => room,
        kept => {
            if kept.is_some_and(|old| !let_go(&key, &old)) {
                return Err(NOT_ENDED.into());
            }
            if rooms().len() >= ROOMS_MOST {
                return Err(full());
            }
            let room = Arc::new(Room::new(&key.0, dirs.clone())?);
            let kept = {
                let mut rooms = rooms();
                // Others may have been made meanwhile, or the node told to stop.
                let kept = rooms.len() < ROOMS_MOST && !STOPPING.load(Ordering::SeqCst);
                if kept {
                    rooms.insert(key.clone(), room.clone());
                }
                kept
            };
            if !kept {
                room.end();
                return Err(full());
            }
            watch(key.clone(), Arc::downgrade(&room), IDLE, Duration::from_secs(30));
            room
        }
    };
    #[cfg(target_os = "macos")]
    let session = room.session(&name)?;
    {
        // Ended by a profile's removal or the node's stop since.
        let mut state = room.state();
        if state.ended {
            return Err(ENDED.into());
        }
        state.calls.push(name.clone());
    }
    let over = Arc::new(AtomicBool::new(false));
    #[cfg(target_os = "macos")]
    tell_ports(session.clone(), room.dirs.tmp.clone(), over.clone());
    Ok(Entered {
        key,
        room,
        name,
        closes,
        #[cfg(target_os = "macos")]
        session,
        over,
    })
}

/// While a call runs, tells the browser its service starts where to be reached
/// ([`macos::Session::say_port`]), each time it starts one.
#[cfg(target_os = "macos")]
fn tell_ports(session: Arc<macos::Session>, tmp: PathBuf, over: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name("browser-ports".into()).spawn(move || {
        let mut told = None;
        while !over.load(Ordering::SeqCst) {
            if told.is_none_or(|pid| !session.has(pid)) {
                told = session.say_port(&tmp);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

/// Ends a profile's browser as the profile goes, whatever call is in it, and
/// what an earlier node left of one. An error where it did not end.
pub(super) fn end_profile(data: &Path, integration: &str, profile: &str, dir: &Path) -> Result<(), String> {
    if integration != AGENT_BROWSER {
        return Ok(());
    }
    let key = key(data, integration, profile);
    let turn = turn(&key);
    let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = rooms().get(&key).cloned();
    let ended = kept.is_none_or(|room| let_go(&key, &room))
        && match cfg!(unix).then(|| short_dirs::make(data, integration, profile, dir, short_dirs::For::Elsewhere)) {
            Some(Ok(dirs)) => root_of(&dirs).is_ok_and(end_left),
            // (Where its folders cannot be made, there are none anything is in.)
            _ => true,
        };
    if ended { Ok(()) } else { Err(format!("the profile's browser was not ended: {NOT_ENDED}")) }
}

/// Ends every browser held for other machines, as the node stops. Blocks.
pub fn end_all() {
    STOPPING.store(true, Ordering::SeqCst);
    let all: Vec<Arc<Room>> = rooms().values().cloned().collect();
    std::thread::scope(|scope| {
        for room in &all {
            scope.spawn(|| room.end());
        }
    });
}

impl Entered {
    /// Starts the call's program by `start`, unless the room is ending: once
    /// that is said nothing is started in it, and what was started before it was
    /// is there to be ended.
    pub(super) fn start<T>(&self, start: impl FnOnce() -> T) -> Result<T, String> {
        let _door = self.room.door.read().unwrap_or_else(PoisonError::into_inner);
        if self.room.state().ended {
            return Err(ENDED.into());
        }
        Ok(start())
    }

    /// The folders it writes in: the room's.
    pub(super) fn folders(&self) -> Vec<PathBuf> {
        vec![self.room.dirs.tmp.clone(), self.room.dirs.sockets.clone()]
    }

    /// The call's network: the room's.
    pub(super) fn egress(&self) -> Result<Egress, String> {
        Egress::through(&self.room.egress)
    }

    /// The folder it starts in: the room's, not one of its own, as the service
    /// an earlier call started saves its files there and could see no other.
    pub(super) fn cwd(&self) -> PathBuf {
        self.room.dirs.tmp.join(WORK)
    }

    /// `env` as a call that drives a browser is given it. Nothing said of
    /// Agent Browser but what is said here: no variable of a manifest's, a
    /// profile's or a caller's names a browser, a proxy or a file. None of the
    /// profile's `secrets` either: they are a cloud browser's, and this one
    /// shows pages that are nobody's.
    pub(super) fn set_env(&self, env: &mut BTreeMap<String, String>, secrets: &[String], browser: &Browser) -> Result<(), String> {
        forget(env, secrets);
        if let Some(sockets) = short_dirs::socket_dir_env(AGENT_BROWSER) {
            env.insert(sockets.to_owned(), self.room.dirs.sockets.to_string_lossy().into_owned());
        }
        env.insert("TMPDIR".to_owned(), self.room.dirs.tmp.to_string_lossy().into_owned());
        let port = self.room.egress.port().ok_or("the browser has no network held for it: it is never run unconfined")?;
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        let mut args: Vec<String> = CHROME_ARGS.iter().map(|arg| (*arg).to_owned()).collect();
        #[cfg(target_os = "macos")]
        {
            args.insert(0, format!("--remote-debugging-port={}", self.session.chrome));
            // Chrome asks macOS for the person's temporary folder, whatever
            // `TMPDIR` is, unless this says.
            // By the shorter of its names (`/var`, a link to `/private/var`):
            // what Chrome for Testing adds leaves a socket's path little room.
            let tmp = &self.room.dirs.tmp;
            let shorter = tmp.strip_prefix("/private").map(|rest| Path::new("/").join(rest)).ok().filter(|shorter| std::fs::canonicalize(shorter).ok() == std::fs::canonicalize(tmp).ok());
            env.insert("MAC_CHROMIUM_TMPDIR".to_owned(), shorter.as_ref().unwrap_or(tmp).to_string_lossy().into_owned());
        }
        let work = self.cwd().to_string_lossy().into_owned();
        let own = [
            ("NO_VERSION_CHECK", "1".to_owned()),
            ("EXECUTABLE_PATH", browser.program.to_string_lossy().into_owned()),
            ("PROXY", format!("http://127.0.0.1:{port}")),
            // Chrome goes round its proxy for this machine's own addresses
            // unless told so: a page would reach the browser's own debugging
            // port, and on macOS be stopped by Seatbelt alone.
            ("PROXY_BYPASS", "<-loopback>".to_owned()),
            ("ARGS", args.join("\n")),
            ("CONFIG", self.settings()?.to_string_lossy().into_owned()),
            ("SCREENSHOT_DIR", work.clone()),
            ("DOWNLOAD_PATH", work),
            ("NO_XVFB", "1".to_owned()),
            // Should the node be gone and its room with it.
            ("IDLE_TIMEOUT_MS", IDLE.as_millis().to_string()),
        ];
        env.extend(own.map(|(name, value)| (format!("AGENT_BROWSER_{name}"), value)));
        let home = self.room.dirs.tmp.join(HOME);
        for (name, sub) in ISOLATED_ENV.iter().filter(|(name, _)| *name != "TMPDIR") {
            env.insert((*name).to_owned(), home.join(sub).to_string_lossy().into_owned());
        }
        // On macOS `HOME` is the person's (`rules` §3), and shut to it.
        if isolates_home() {
            env.insert(ISOLATED_HOME.0.to_owned(), home.to_string_lossy().into_owned());
        }
        Ok(())
    }

    /// Its settings, which it reads and nothing in its sandbox changes.
    pub(super) fn settings(&self) -> Result<PathBuf, String> {
        root_of(&self.room.of).map(|root| root.join(SETTINGS))
    }

    /// What its sandbox lets it have besides ([`Confine::browser`]). `stage`:
    /// an empty folder of the call's own.
    #[allow(unused_variables)]
    pub(super) fn hold(&self, stage: PathBuf, browser: &Browser) -> Hold {
        Hold {
            #[cfg(target_os = "macos")]
            marks: [&self.room.data, self.room.of.tmp.parent().unwrap_or(&self.room.of.tmp), &self.room.dirs.sockets].map(mark).into_iter().chain([self.session.mark.clone()]).collect(),
            #[cfg(target_os = "macos")]
            ports: (self.session.chrome, self.session.node()),
            #[cfg(target_os = "macos")]
            rendezvous: seatbelt::rendezvous(&browser.program),
            #[cfg(target_os = "linux")]
            cwd: self.cwd(),
            #[cfg(target_os = "linux")]
            stage,
            #[cfg(target_os = "linux")]
            namespaces: self.room.namespaces.clone(),
        }
    }
}

/// Takes from `env` whatever is said of Agent Browser, and every one of
/// `secrets`, in whatever case each is written.
fn forget(env: &mut BTreeMap<String, String>, secrets: &[String]) {
    env.retain(|name, _| !(name.to_ascii_uppercase().starts_with("AGENT_BROWSER_") || secrets.iter().any(|secret| secret.eq_ignore_ascii_case(name))));
}

// ------------------------------------------------------------- its sandbox

/// What a browser's run has that no other call from elsewhere does.
#[derive(Clone, Debug)]
pub(crate) struct Hold {
    /// The names that say whose its processes are.
    #[cfg(target_os = "macos")]
    marks: Vec<String>,
    /// The port its Chrome listens on, and the node's own it reaches it by.
    #[cfg(target_os = "macos")]
    ports: (u16, u16),
    /// What its browser's processes find one another by.
    #[cfg(target_os = "macos")]
    rendezvous: Option<&'static str>,
    #[cfg(target_os = "linux")]
    cwd: PathBuf,
    #[cfg(target_os = "linux")]
    stage: PathBuf,
    #[cfg(target_os = "linux")]
    namespaces: Arc<pill_platform::confinement::linux::Namespaces>,
}

impl Hold {
    /// Its whole Seatbelt profile, in place of the one every other call from
    /// elsewhere has ([`seatbelt_profile`]).
    #[cfg(target_os = "macos")]
    pub(super) fn seatbelt(&self, confine: &Confine) -> String {
        seatbelt::profile(&seatbelt::Walls {
            own: both_names(&confine.write),
            read: both_names(&confine.read),
            exec_files: both_names(&confine.exec_files),
            exec_dirs: both_names(&confine.exec_dirs),
            reach: confine.proxy_port.into_iter().chain([self.ports.1]).collect(),
            serve: Some(self.ports.0),
            rendezvous: self.rendezvous,
            marks: self.marks.clone(),
        })
    }

    /// What the call's child applies to itself on Linux.
    #[cfg(target_os = "linux")]
    pub(crate) fn plan(&self, confine: &Confine) -> Result<pill_platform::confinement::linux::BrowserPlan, String> {
        let policy = pill_platform::confinement::ConfinementPolicy {
            write: confine.write.clone(),
            read: confine.read.clone(),
            exec_files: confine.exec_files.clone(),
            exec_dirs: confine.exec_dirs.clone(),
            ..Default::default()
        };
        pill_platform::confinement::linux::BrowserPlan::new(&policy, &self.namespaces, &self.stage, &self.cwd)
    }
}

#[cfg(test)]
mod tests;
