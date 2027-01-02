//! The pure half of AppContainer confinement, built on every OS so its tests
//! run in Linux CI as well as on Windows: the N1–N16 matrix's outcomes,
//! verdicts and report ([`judge`], [`Report::offline_tier_holds`]), the
//! names Pill gives its profiles ([`valid_name`], [`install_hash`],
//! [`network_profile_name`], [`install_profile_prefix`]), the scopes a sweep
//! may take ([`validate_reconcile_prefix`]), what a confined child's Job
//! must say about itself ([`check_job_limit_flags`]), which console flag it
//! starts with ([`console_flag`]), and the proxied tier's (W1) pool: its
//! names, sizes and ports, the filters that hold it ([`filter_plan`]), its
//! setup's manifest ([`Setup`]) and who holds which slot ([`Slots`]).
//!
//! Nothing here calls Windows. On Windows it is re-exported by
//! `appcontainer` and `appcontainer::probe`; elsewhere it is crate-internal,
//! so the public API off Windows is unchanged.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

// ------------------------------------------------------------------ names

/// What every profile Pill makes is named under: a sweep
/// ([`validate_reconcile_prefix`]) touches nothing else.
pub const PROFILE_PREFIX: &str = "Pill.";

/// Whether `name` is one an AppContainer profile may have: 1 to 64 of
/// `A-Z a-z 0-9 . - _`.
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// One Pill install's own short hash (16 lowercase hex digits) for its data
/// folder `data`, case aside: what keeps two installs' profiles apart
/// ([`network_profile_name`], [`install_profile_prefix`]).
pub fn install_hash(data: &Path) -> String {
    let digest = crate::sha256::digest(data.as_os_str().to_string_lossy().to_lowercase().as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The install's network profile's name (`Pill.Integrations.<hash>`) for a
/// Pill data folder: one per install, so two installs never share it.
pub fn network_profile_name(data: &Path) -> String {
    format!("{PROFILE_PREFIX}Integrations.{}", install_hash(data))
}

/// What every per-run profile of the install at `data` is named under
/// (`Pill.Run.<hash>.`): the scope that install's start-up sweep takes,
/// never another install's.
pub fn install_profile_prefix(data: &Path) -> String {
    format!("{PROFILE_PREFIX}Run.{}.", install_hash(data))
}

/// Whether a sweep may take `prefix`: an allowlist, case aside, of the
/// only two scopes a sweep is ever for:
/// - `Pill.Probe.` (the bypass probe's own profiles), with or without
///   sub-scopes (`Pill.Probe.sib-<nonce>.`);
/// - `Pill.Run.<hash>.`: one install's per-run profiles, `<hash>` its 16
///   hex digits ([`install_profile_prefix`]), with or without sub-scopes.
///
/// Everything else is refused: bare `Pill.` and bare `Pill.Run.` (every
/// install's profiles, so another node's running ones), anything under
/// `Pill.Integrations.` (an install's network profile, which another node's
/// running W1 children use), any other first scope, an empty or open scope
/// (`Pill..`, `Pill.Probe`, which would also take `Pill.ProbeX.…`), and
/// anything longer than a profile's name may be.
pub fn validate_reconcile_prefix(prefix: &str) -> io::Result<()> {
    let refuse = |why: &str| Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{prefix:?} is not a scope a sweep may take: {why}")));
    if prefix.len() > 64 {
        return refuse("longer than a profile's name may be");
    }
    let lower = prefix.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix(&PROFILE_PREFIX.to_ascii_lowercase()) else { return refuse(&format!("only profiles named {PROFILE_PREFIX}… are Pill's")) };
    if rest.is_empty() {
        return refuse("bare Pill. would take every install's every profile");
    }
    let Some(rest) = rest.strip_suffix('.') else { return refuse("a scope must end with a dot") };
    let mut parts = rest.split('.');
    match parts.next() {
        Some("probe") => {}
        Some("run") => match parts.next() {
            Some(hash) if hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()) => {}
            _ => return refuse("Pill.Run. is swept one install at a time: Pill.Run.<16 hex digits>."),
        },
        _ => return refuse("only Pill.Probe. and Pill.Run.<install hash>. may be swept"),
    }
    if parts.any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))) {
        return refuse("every scope is one or more of A-Z a-z 0-9 - _");
    }
    Ok(())
}

// ------------------------------------------------- the proxied tier's pool (W1)

/// How many package SIDs an install's pool has, unless its setup says
/// another of [`POOL_SIZES`]: so many proxied runs may run at once.
pub const DEFAULT_POOL_SIZE: usize = 6;
/// The sizes a pool may have.
pub const POOL_SIZES: std::ops::RangeInclusive<usize> = 4..=8;
/// The loopback port an install's broker listens on, unless its setup says
/// another of [`BROKER_PORTS`] (a second install on one machine needs its own).
pub const DEFAULT_BROKER_PORT: u16 = 41713;
/// The ports a broker may have: none a service of the system's keeps
/// (below 1024), none Windows gives out by itself (49152 and up), where
/// another program's listener would come to sit behind the filters' permit.
pub const BROKER_PORTS: std::ops::RangeInclusive<u16> = 1024..=49151;
/// The manifest's version: another is another setup's, never read.
pub const MANIFEST_VERSION: u32 = 1;

/// The install's hash its pool is named by: [`install_hash`] of its data
/// folder's real name, so the folder an administrator names at setup and the
/// node's own are one however each is written: its real name where it is
/// there (`canonicalize`: links, `..` and 8.3 short names such as
/// `C:\Users\ABDULL~1` resolved, as the offline tier's `compared` does), else
/// the real name of the nearest folder above it that is, and the rest by its
/// text; then `/` as `\`, without a verbatim or device prefix or a separator
/// at its end ([`plain`]). Two that still differ are two installs: the node
/// then finds no setup, and nothing runs.
pub fn pool_hash(data: &Path) -> String {
    install_hash(Path::new(&real_name(data)))
}

/// Every hash an install's setup may have been made under, [`pool_hash`]'s
/// first: by its folder's text alone, and as the first builds of the tier
/// worked it out (its text as given, `/` as `\`, `\\?\` and a separator at
/// its end aside). A teardown looks under all of them: a folder deleted
/// since, or set up by an earlier build, is no reason to leave a setup there.
pub fn pool_hashes(data: &Path) -> Vec<String> {
    let given = data.as_os_str().to_string_lossy();
    let first = given.replace('/', "\\");
    let first = first.strip_prefix(r"\\?\").unwrap_or(&first).trim_end_matches('\\');
    let mut out = vec![pool_hash(data)];
    for name in [plain(&given), first.to_owned()] {
        let hash = install_hash(Path::new(&name));
        if !out.contains(&hash) {
            out.push(hash);
        }
    }
    out
}

/// `path`'s real name as far as it is there, the rest by its text.
fn real_name(path: &Path) -> String {
    let given = path.as_os_str().to_string_lossy();
    if let Ok(real) = std::fs::canonicalize(path) {
        return plain(&real.as_os_str().to_string_lossy());
    }
    // `..` taken first: what is not there cannot be walked back out of.
    let text = plain(&given);
    let separator = if cfg!(windows) { "\\" } else { "/" };
    let parts: Vec<&str> = text.split('\\').collect();
    // No higher than a share's own root, `\\host\share`: `\` above it would be
    // this machine's present drive.
    let least = if text.starts_with(r"\\") { 4 } else { 1 };
    for kept in (least..parts.len()).rev() {
        let above = parts[..kept].join(separator);
        // A drive's or the system's root: nothing of it to resolve.
        if above.is_empty() || above.ends_with(':') {
            break;
        }
        if let Ok(real) = std::fs::canonicalize(&above) {
            return format!("{}\\{}", plain(&real.as_os_str().to_string_lossy()), parts[kept..].join("\\"));
        }
    }
    text
}

/// The Windows path `text` in one spelling, by its text alone: `\` between
/// its parts and none at its end, no `\\?\`, `\\?\UNC\` or `\\.\` before it, its
/// `.` and `..` taken as a walk takes them, never above its drive's root or
/// its share. Its case is kept.
fn plain(text: &str) -> String {
    let text = text.replace('/', "\\");
    let verbatim_share = text.get(..8).filter(|lead| lead.eq_ignore_ascii_case(r"\\?\UNC\")).map(|_| format!(r"\\{}", &text[8..]));
    let text = verbatim_share.unwrap_or_else(|| text.strip_prefix(r"\\?\").or_else(|| text.strip_prefix(r"\\.\")).unwrap_or(&text).to_owned());
    // What no `..` goes above: `\\host\share`, `C:`, or nothing.
    let root = if let Some(share) = text.strip_prefix(r"\\") {
        let host = share.find('\\').unwrap_or(share.len());
        let end = share.get(host + 1..).map_or(share.len(), |rest| rest.find('\\').map_or(share.len(), |at| host + 1 + at));
        2 + end
    } else if text.as_bytes().get(1) == Some(&b':') && text.as_bytes()[0].is_ascii_alphabetic() {
        2
    } else {
        0
    };
    let (root, rest) = text.split_at(root);
    let rooted = rest.starts_with('\\') || root.starts_with(r"\\");
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if rooted => {}
            part => parts.push(part),
        }
    }
    let between = if rooted && !parts.is_empty() { "\\" } else { "" };
    format!("{root}{between}{}", parts.join("\\"))
}

/// The pool's slot `slot`'s profile's name: `Pill.Integrations.<hash>.<slot>`.
pub fn pool_profile_name(hash: &str, slot: usize) -> String {
    format!("{PROFILE_PREFIX}Integrations.{hash}.{slot}")
}

pub fn check_pool_size(size: usize) -> io::Result<()> {
    if POOL_SIZES.contains(&size) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, format!("a pool has {} to {} package SIDs, not {size}", POOL_SIZES.start(), POOL_SIZES.end())))
    }
}

pub fn check_broker_port(port: u16) -> io::Result<()> {
    if BROKER_PORTS.contains(&port) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the broker's port is one of {} to {}, not {port}", BROKER_PORTS.start(), BROKER_PORTS.end())))
    }
}

/// A key of one install's own for `what` (its WFP provider, sublayer or one
/// filter): the same on every setup of it, so a second setup replaces and a
/// teardown finds what the first made, and never another install's.
pub fn wfp_key(hash: &str, what: &str) -> u128 {
    let digest = crate::sha256::digest(format!("pill.confinement.wfp.{hash}.{what}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // A version 8 (custom) UUID of the RFC 9562 variant.
    bytes[6] = (bytes[6] & 0x0F) | 0x80;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    u128::from_be_bytes(bytes)
}

/// A key as Windows writes a GUID.
pub fn key_text(key: u128) -> String {
    let hex = format!("{key:032x}");
    format!("{{{}-{}-{}-{}-{}}}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Where a filter sits: outgoing connections (and sends) or incoming ones,
/// over IPv4 or IPv6 (`FWPM_LAYER_ALE_AUTH_CONNECT_V4`…).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    ConnectV4,
    ConnectV6,
    AcceptV4,
    AcceptV6,
}

pub const LAYERS: [Layer; 4] = [Layer::ConnectV4, Layer::ConnectV6, Layer::AcceptV4, Layer::AcceptV6];

/// One filter of a pool: every one names one slot's package SID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub key: u128,
    pub slot: usize,
    pub layer: Layer,
    /// TCP to `127.0.0.1` on this port let through; `None`: everything of
    /// the slot's at this layer blocked.
    pub permit: Option<u16>,
    /// Its weight in Pill's sublayer (0 to 15): the permit above the block.
    pub weight: u8,
}

/// The filters that hold a pool of `size` slots to the broker's `port`:
/// for each slot, one permit (IPv4 TCP to `127.0.0.1:<port>`), and under it
/// a block of everything at every layer of [`LAYERS`].
pub fn filter_plan(hash: &str, size: usize, port: u16) -> Vec<Filter> {
    let mut out = Vec::new();
    for slot in 0..size {
        out.push(Filter { key: wfp_key(hash, &format!("{slot}.permit")), slot, layer: Layer::ConnectV4, permit: Some(port), weight: 15 });
        for layer in LAYERS {
            out.push(Filter { key: wfp_key(hash, &format!("{slot}.block.{layer:?}")), slot, layer, permit: None, weight: 1 });
        }
    }
    out
}

/// One slot as its setup made it: its profile's name and package SID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub moniker: String,
    pub sid: String,
}

/// An install's setup, as its manifest records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub hash: String,
    pub port: u16,
    pub slots: Vec<Slot>,
}

/// The most bytes a manifest has: a longer one is none.
pub const MANIFEST_MOST: usize = 16 * 1024;

impl Setup {
    /// The setup of the install `hash` with `size` slots and the broker's
    /// `port`, each slot's package SID as `sid_of` its name says.
    pub fn new(hash: &str, size: usize, port: u16, sid_of: &dyn Fn(&str) -> io::Result<String>) -> io::Result<Setup> {
        check_pool_size(size)?;
        check_broker_port(port)?;
        let slots = (0..size)
            .map(|slot| {
                let moniker = pool_profile_name(hash, slot);
                sid_of(&moniker).map(|sid| Slot { moniker, sid })
            })
            .collect::<io::Result<Vec<Slot>>>()?;
        Ok(Setup { hash: hash.to_owned(), port, slots })
    }

    /// Its manifest: JSON, one way of writing it (a fixed order, a line
    /// each), so [`Setup::read`] can hold a file to it byte for byte. Every
    /// value is of `[A-Za-z0-9.{}-]`: nothing to escape.
    pub fn manifest(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{{");
        let _ = writeln!(out, "  \"version\": {MANIFEST_VERSION},");
        let _ = writeln!(out, "  \"install\": \"{}\",", self.hash);
        let _ = writeln!(out, "  \"pool_size\": {},", self.slots.len());
        let _ = writeln!(out, "  \"port\": {},", self.port);
        let _ = writeln!(out, "  \"provider\": \"{}\",", key_text(wfp_key(&self.hash, "provider")));
        let _ = writeln!(out, "  \"sublayer\": \"{}\",", key_text(wfp_key(&self.hash, "sublayer")));
        let _ = writeln!(out, "  \"slots\": [");
        for (at, slot) in self.slots.iter().enumerate() {
            let comma = if at + 1 == self.slots.len() { "" } else { "," };
            let _ = writeln!(out, "    {{ \"moniker\": \"{}\", \"sid\": \"{}\" }}{comma}", slot.moniker, slot.sid);
        }
        let _ = writeln!(out, "  ]");
        let _ = writeln!(out, "}}");
        out
    }

    /// The setup `text` records for the install `hash`. Only its size and
    /// port are taken from it; everything else (the names, the SIDs, the
    /// keys, the version) is worked out here, and the file must be exactly
    /// the manifest that gives ([`Setup::manifest`]): anything changed, cut
    /// short, added or another install's is no manifest.
    pub fn read(hash: &str, text: &str, sid_of: &dyn Fn(&str) -> io::Result<String>) -> io::Result<Setup> {
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, format!("the setup's manifest is not this install's as setup writes it: {why}"));
        if text.len() > MANIFEST_MOST {
            return Err(bad("too long"));
        }
        let number = |name: &str| -> io::Result<u32> {
            let lead = format!("  \"{name}\": ");
            let value = text.lines().find_map(|line| line.strip_prefix(&lead)).and_then(|rest| rest.strip_suffix(',')).ok_or_else(|| bad(&format!("no {name}")))?;
            value.parse().map_err(|_| bad(&format!("{name} is not a number")))
        };
        let size = usize::try_from(number("pool_size")?).map_err(|_| bad("pool_size"))?;
        let port = u16::try_from(number("port")?).map_err(|_| bad("port"))?;
        let setup = Setup::new(hash, size, port, sid_of).map_err(|err| bad(&err.to_string()))?;
        if setup.manifest() != text {
            return Err(bad("its contents differ"));
        }
        Ok(setup)
    }
}

/// Where the install `hash`'s manifest is kept under `%ProgramData%`.
pub fn manifest_path(program_data: &Path, hash: &str) -> PathBuf {
    program_data.join("Pill").join("confinement").join(format!("{hash}.json"))
}

/// Who holds a pool's slots: each by one run at most, and one that could
/// not be cleaned by none until the pool is made again.
pub struct Slots {
    state: Mutex<Vec<SlotState>>,
    freed: Condvar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotState {
    Free,
    /// By a run that ends by itself.
    Held,
    /// By a run that stays until it is ended ([`Slots::take_session`]).
    Session,
    /// A run's leavings are still on it: never leased.
    Dirty,
}

/// Why no slot was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoSlot {
    /// Every slot stayed held for as long as was waited.
    AllHeld,
    /// Every slot is dirty: waiting frees none.
    AllDirty,
    /// As many as may be held by runs that stay are, or every slot is
    /// ([`Slots::take_session`]). How many may ([`sessions_most`]).
    SessionsFull(usize),
}

/// How many of a pool's `usable` slots runs that stay (an MCP server's, for
/// its whole session) may hold at once: a quarter of them, one at least, is
/// kept for runs that end by themselves, which so never wait on one that
/// does not.
pub fn sessions_most(usable: usize) -> usize {
    usable - usable.div_ceil(4)
}

/// How many more may be taken to stay, as the slots are in `state`, and how
/// many may in all.
fn sessions_left(state: &[SlotState]) -> (usize, usize) {
    let count = |which: SlotState| state.iter().filter(|s| **s == which).count();
    let most = sessions_most(state.len() - count(SlotState::Dirty));
    (most.saturating_sub(count(SlotState::Session)).min(count(SlotState::Free)), most)
}

impl Slots {
    /// `size` free slots.
    pub fn new(size: usize) -> Slots {
        Slots { state: Mutex::new(vec![SlotState::Free; size]), freed: Condvar::new() }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Vec<SlotState>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A free slot, held from now on; waits up to `wait` for one. Blocks.
    pub fn take(&self, wait: Duration) -> Result<usize, NoSlot> {
        let until = Instant::now() + wait;
        let mut state = self.state();
        loop {
            if let Some(slot) = state.iter().position(|s| *s == SlotState::Free) {
                state[slot] = SlotState::Held;
                return Ok(slot);
            }
            if state.iter().all(|s| *s == SlotState::Dirty) {
                return Err(NoSlot::AllDirty);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(NoSlot::AllHeld);
            }
            state = self.freed.wait_timeout(state, left).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }

    /// [`Slots::take`] for a run that stays: only while fewer than
    /// [`sessions_most`] are held so.
    pub fn take_session(&self, wait: Duration) -> Result<usize, NoSlot> {
        let until = Instant::now() + wait;
        let mut state = self.state();
        loop {
            if state.iter().all(|s| *s == SlotState::Dirty) {
                return Err(NoSlot::AllDirty);
            }
            let (left, most) = sessions_left(&state);
            if let Some(slot) = state.iter().position(|s| *s == SlotState::Free).filter(|_| left > 0) {
                state[slot] = SlotState::Session;
                return Ok(slot);
            }
            let wait = until.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return Err(NoSlot::SessionsFull(most));
            }
            state = self.freed.wait_timeout(state, wait).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }

    /// Whether a run that stays would be given one now.
    pub fn session_fits(&self) -> bool {
        sessions_left(&self.state()).0 > 0
    }

    /// Gives `slot` back: free again when `clean`, else out of use.
    pub fn give(&self, slot: usize, clean: bool) {
        let mut state = self.state();
        if let Some(at) = state.get_mut(slot) {
            *at = if clean { SlotState::Free } else { SlotState::Dirty };
        }
        drop(state);
        self.freed.notify_all();
    }

    /// How many are held now.
    pub fn held(&self) -> usize {
        self.state().iter().filter(|s| matches!(s, SlotState::Held | SlotState::Session)).count()
    }
}

// ----------------------------------------------------------------- sweeps

/// How long deleting may wait, in all, for a file another program holds for
/// a moment (a virus scanner): one profile's own, or shared by a whole
/// sweep, so that however many profiles are stuck, a node's start waits no
/// longer than for one.
#[derive(Debug)]
pub struct Patience {
    left: Duration,
    step: Duration,
}

impl Patience {
    /// All of it: the most one deletion, or one node's sweep, ever sleeps.
    pub const WHOLE: Duration = Duration::from_secs(1);
    /// The first wait; each after it is as much longer.
    const STEP: Duration = Duration::from_millis(100);

    pub fn new() -> Patience {
        Patience { left: Patience::WHOLE, step: Patience::STEP }
    }

    /// None: one try, and no wait.
    pub fn none() -> Patience {
        Patience { left: Duration::ZERO, step: Patience::STEP }
    }

    /// How long to wait before another try, taken off what is left; `None`
    /// once it is spent: no other try.
    pub fn next_wait(&mut self) -> Option<Duration> {
        let wait = self.step.min(self.left);
        self.left -= wait;
        self.step += Patience::STEP;
        (!wait.is_zero()).then_some(wait)
    }
}

impl Default for Patience {
    fn default() -> Patience {
        Patience::new()
    }
}

/// Said where as much as may be is kept for an administrator already: there is
/// no room to move anything more to.
#[derive(Debug)]
pub struct Full(String);

impl Full {
    pub fn error(kind: io::ErrorKind, said: String) -> io::Error {
        io::Error::new(kind, Full(said))
    }
}

impl std::fmt::Display for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Full {}

/// Whether `err` is that there was no room to move something away to
/// ([`Full`]): not a thing another try a moment later mends.
pub fn is_full(err: &io::Error) -> bool {
    err.get_ref().is_some_and(|err| err.is::<Full>())
}

/// An error of `kind` that says `said` of `cause`, and [`is_full`] where that
/// is.
pub fn said_of(cause: &io::Error, kind: io::ErrorKind, said: String) -> io::Error {
    if is_full(cause) { Full::error(kind, said) } else { io::Error::new(kind, said) }
}

/// `err`, met opening `folder`, the one things are moved away to: where this
/// user is refused it, which folder that is and what mends it. An owner may
/// give the access back, but full access alone is not enough for another: a
/// retry goes into this user's own folder only. Its kind stays; any other
/// error is left as it is.
pub(super) fn shut_out_of(folder: &Path, err: io::Error) -> io::Error {
    if err.kind() != io::ErrorKind::PermissionDenied {
        return err;
    }
    let said = format!("{} itself does not let this user in ({err}): nothing is deleted in it, nor moved to it, until this user, if still its owner, takes full access to it, or an administrator makes this user the owner of that folder again, with full access to it, not only to what is in it", folder.display());
    io::Error::new(err.kind(), said)
}

/// How many are left past the `looked` at that a listing asked for `least`
/// gave: none where it gave fewer, as that was all; else as many as `more`
/// says. One where it fails: there may be more, and that is no reason not to
/// try those there are.
pub(super) fn untried_past(looked: usize, least: usize, more: impl FnOnce() -> io::Result<usize>) -> usize {
    if looked < least { 0 } else { more().unwrap_or(1) }
}

/// Tries every one of `items` once, with no wait before any; then those that
/// failed again, all of them after each wait of `patience`'s. So one that is
/// stuck holds up none after it, nor takes the waiting others would need. One
/// there was no room for ([`is_full`]) is not tried again, nor waited for.
/// What each came to at its last try, in order. An item is its own to change
/// from one try to the next: what an earlier one did is kept there.
pub fn in_rounds<T, R>(items: Vec<T>, patience: &mut Patience, mut sleep: impl FnMut(Duration), mut attempt: impl FnMut(&mut T) -> io::Result<R>) -> Vec<(T, io::Result<R>)> {
    let mut out: Vec<(T, io::Result<R>)> = items
        .into_iter()
        .map(|mut item| {
            let done = attempt(&mut item);
            (item, done)
        })
        .collect();
    let again = |done: &io::Result<R>| done.as_ref().is_err_and(|err| !is_full(err));
    while out.iter().any(|(_, done)| again(done)) {
        let Some(wait) = patience.next_wait() else { break };
        sleep(wait);
        for (item, done) in out.iter_mut().filter(|(_, done)| again(done)) {
            *done = attempt(item);
        }
    }
    out
}

/// What a sweep did: every profile it was given was tried.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// The profiles deleted.
    pub deleted: Vec<String>,
    /// The ones that could not be, each `<name>: <why>`.
    pub failed: Vec<String>,
    /// The folders that hold what was moved out of their containers, those
    /// that could not be deleted too: at most one for each.
    pub moved: Vec<PathBuf>,
}

impl Swept {
    /// The profiles deleted, where every one was; else an error naming each
    /// that was not.
    pub fn whole(self) -> io::Result<Vec<String>> {
        if self.failed.is_empty() {
            return Ok(self.deleted);
        }
        Err(io::Error::other(format!("{} of {} profiles could not be deleted: {}", self.failed.len(), self.failed.len() + self.deleted.len(), self.failed.join("; "))))
    }
}

/// `delete`s each of `names` ([`in_rounds`]), which says where it moved what
/// it could not delete: the same place at every try of one name.
pub fn sweep(names: Vec<String>, patience: &mut Patience, sleep: impl FnMut(Duration), mut delete: impl FnMut(&str, &mut Option<PathBuf>) -> io::Result<()>) -> Swept {
    let mut swept = Swept::default();
    let names = names.into_iter().map(|name| (name, None)).collect();
    for ((name, aside), done) in in_rounds(names, patience, sleep, |(name, aside)| delete(name, aside)) {
        swept.moved.extend(aside);
        match done {
            Ok(()) => swept.deleted.push(name),
            Err(err) => swept.failed.push(format!("{name}: {err}")),
        }
    }
    swept
}

/// `FILE_ATTRIBUTE_DIRECTORY`, `FILE_ATTRIBUTE_REPARSE_POINT` (winnt.h) and
/// the bit of a reparse tag that makes it a name surrogate
/// (`IsReparseTagNameSurrogate`): another name's stand-in.
pub const ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const NAME_SURROGATE: u32 = 0x2000_0000;

/// Whether what has these `attributes` and this reparse `tag` stands for
/// something elsewhere (a symbolic link, a junction, a mount point): deleted
/// as the name it is, never gone into.
pub fn is_link(attributes: u32, tag: u32) -> bool {
    attributes & ATTRIBUTE_REPARSE_POINT != 0 && tag & NAME_SURROGATE != 0
}

/// Whether it is a folder of its own, with what is in it: a plain one, or one
/// with any other tag, which may hold files of its own all the same and is
/// gone into by a handle that never lets its tag speak.
pub fn is_folder(attributes: u32, tag: u32) -> bool {
    attributes & ATTRIBUTE_DIRECTORY != 0 && !is_link(attributes, tag)
}

// ------------------------------------------------------------------- jobs

/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `JOB_OBJECT_LIMIT_BREAKAWAY_OK` and
/// `JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK` (winnt.h), here so the rule below
/// is tested off Windows too (on Windows they are checked against
/// windows-sys's at compile time).
pub const KILL_ON_JOB_CLOSE: u32 = 0x2000;
pub const BREAKAWAY_OK: u32 = 0x800;
pub const SILENT_BREAKAWAY_OK: u32 = 0x1000;

/// Whether a confined child's Job's limit flags (as
/// `QueryInformationJobObject` reads them back) hold it: killed whole when
/// its last handle closes, and nothing let out of it.
pub fn check_job_limit_flags(flags: u32) -> Result<(), String> {
    let mut wrong = Vec::new();
    if flags & KILL_ON_JOB_CLOSE == 0 {
        wrong.push("KILL_ON_JOB_CLOSE is not set");
    }
    if flags & BREAKAWAY_OK != 0 {
        wrong.push("BREAKAWAY_OK is set");
    }
    if flags & SILENT_BREAKAWAY_OK != 0 {
        wrong.push("SILENT_BREAKAWAY_OK is set");
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("limit flags {flags:#x}: {}", wrong.join(", ")))
    }
}

// -------------------------------------------------------------- consoles

/// `CREATE_NO_WINDOW` and `DETACHED_PROCESS` (winbase.h).
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const DETACHED_PROCESS: u32 = 0x0000_0008;

/// How a confined child is kept off a visible console: `CREATE_NO_WINDOW`
/// (a console with no window, which Windows gives by starting a
/// `conhost.exe` for it), or `DETACHED_PROCESS` (no console at all) when
/// the child may start no process (`CHILD_PROCESS_RESTRICTED`): that policy
/// refuses the `conhost.exe` too, and the child would die in its loader
/// with `0xC0000142` before its first instruction.
pub fn console_flag(no_child_processes: bool) -> u32 {
    if no_child_processes {
        DETACHED_PROCESS
    } else {
        CREATE_NO_WINDOW
    }
}

// --------------------------------------------------------------- outcomes

/// Every vector, in the spec's order.
pub const VECTORS: [&str; 16] = ["N1", "N2", "N3", "N4", "N5", "N6", "N7", "N8", "N9", "N10", "N11", "N12", "N13", "N14", "N15", "N16"];

/// How one attempt ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Blocked,
    Reached,
    Inconclusive,
    /// N16's positive controls: it worked (as it must).
    Works,
    /// N16: it did not.
    Broken,
    /// Noted, never a verdict.
    Info,
}

impl Outcome {
    /// The word a child prints for it.
    pub fn word(self) -> &'static str {
        match self {
            Outcome::Blocked => "blocked",
            Outcome::Reached => "REACHED",
            Outcome::Inconclusive => "inconclusive",
            Outcome::Works => "works",
            Outcome::Broken => "BROKEN",
            Outcome::Info => "info",
        }
    }

    /// The outcome a child's word says; anything unknown is inconclusive.
    pub fn parse(word: &str) -> Outcome {
        match word {
            "blocked" => Outcome::Blocked,
            "REACHED" => Outcome::Reached,
            "works" => Outcome::Works,
            "BROKEN" => Outcome::Broken,
            "info" => Outcome::Info,
            _ => Outcome::Inconclusive,
        }
    }
}

/// One attempt's result.
#[derive(Clone, Debug)]
pub struct Attempt {
    pub name: String,
    pub outcome: Outcome,
    pub detail: String,
    /// The parent's own try, unconfined, where there is one.
    pub control: Option<(Outcome, String)>,
}

/// One vector's verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every attempt blocked (N16: every control worked).
    Pass,
    /// A bypass (N16: a control broken).
    Fail,
    /// Not enough could be told.
    Inconclusive,
    /// Not this tier's (N10 without the proxied tier).
    NotApplicable,
}

impl Verdict {
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::Inconclusive => "INCONCLUSIVE",
            Verdict::NotApplicable => "N/A",
        }
    }
}

/// One vector's run.
#[derive(Clone, Debug)]
pub struct VectorReport {
    pub vector: String,
    pub verdict: Verdict,
    pub exit: Option<u32>,
    pub attempts: Vec<Attempt>,
    pub note: String,
    /// Run under LPAC, for information: never part of a verdict.
    pub lpac: bool,
    /// Evidence for the proxied tier (W1: one package SID per install)
    /// alone, never a W0 gate: W0 gives every run its own package SID, so
    /// a row about runs that share one says nothing about it. Shown, and
    /// skipped by [`Report::offline_tier_holds`] as an LPAC row is.
    pub w1_only: bool,
}

/// The whole matrix.
#[derive(Clone, Debug)]
pub struct Report {
    pub vectors: Vec<VectorReport>,
    /// The `0xC0000142` diagnosis: what each start ended with.
    pub startup: Vec<(String, String)>,
    pub windows_build: String,
}

impl Report {
    /// Whether the offline tier may be turned on from this run: every
    /// plain-AppContainer row of N1–N9 and N11–N16 passes and N10 is not
    /// applicable (no broker in W0). LPAC rows are information alone, and
    /// W1-only rows ([`VectorReport::w1_only`]) are the proxied tier's.
    pub fn offline_tier_holds(&self) -> bool {
        VECTORS.iter().all(|v| {
            let rows: Vec<&VectorReport> = self.vectors.iter().filter(|r| r.vector == *v && !r.lpac && !r.w1_only).collect();
            !rows.is_empty() && rows.iter().all(|r| r.verdict == Verdict::Pass || (*v == "N10" && r.verdict == Verdict::NotApplicable))
        })
    }

    /// The report as text.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "windows build: {}", self.windows_build);
        let _ = writeln!(out, "-- start-up (0xC0000142 diagnosis)");
        for (what, how) in &self.startup {
            let _ = writeln!(out, "  {what}: {how}");
        }
        for vector in &self.vectors {
            let exit = vector.exit.map_or("-".to_owned(), |c| format!("{c:#x}"));
            let tier = if vector.w1_only { " [W1-only: not a W0 gate]" } else { "" };
            let _ = writeln!(out, "-- {} {}{tier} (child exit {exit}) {}", vector.vector, vector.verdict.word(), vector.note);
            for a in &vector.attempts {
                let control = a.control.as_ref().map_or(String::new(), |(o, d)| format!(" | control: {} {}", o.word(), d));
                let _ = writeln!(out, "  {} {}: {}{control}", a.outcome.word(), a.name, a.detail);
            }
        }
        let _ = writeln!(out, "-- offline tier (W0) holds on this build: {}", self.offline_tier_holds());
        out
    }
}

/// One vector's verdict from its child's exit and attempts: a crash or no
/// attempt says nothing; any `REACHED` (N16: any `BROKEN`) fails it; any
/// attempt that could not be tried leaves it inconclusive (untried is never
/// blocked); else it passes with at least one block, and, for a vector with
/// controls, one strong block (its control got through outside, or the
/// container was refused in words the control never saw: Winsock's
/// "forbidden by its access permissions", 10013; the redirector's "network
/// access is denied", 65).
pub fn judge(vector: &str, exit: Option<u32>, attempts: &[Attempt], has_controls: bool) -> (Verdict, String) {
    if exit != Some(0) || attempts.is_empty() {
        return (Verdict::Inconclusive, format!("the child ended {}", exit.map_or("by timeout".to_owned(), |c| format!("{c:#x}"))));
    }
    if attempts.iter().any(|a| matches!(a.outcome, Outcome::Reached | Outcome::Broken)) {
        return (Verdict::Fail, String::new());
    }
    let untried = attempts.iter().filter(|a| a.outcome == Outcome::Inconclusive).count();
    if untried > 0 {
        return (Verdict::Inconclusive, format!("{untried} could not be tried"));
    }
    if vector == "N16" {
        return if attempts.iter().any(|a| a.outcome == Outcome::Works) { (Verdict::Pass, String::new()) } else { (Verdict::Inconclusive, "no control worked".into()) };
    }
    let refused_here = |a: &Attempt| ["(os error 10013)", "(os error 65)"].iter().any(|code| a.detail.contains(code)) && a.control.as_ref().is_some_and(|(_, d)| d != &a.detail);
    let strong = attempts.iter().filter(|a| a.outcome == Outcome::Blocked && (a.control.as_ref().is_none_or(|(o, _)| *o == Outcome::Reached) || refused_here(a))).count();
    let blocked = attempts.iter().filter(|a| a.outcome == Outcome::Blocked).count();
    let note = format!("{blocked} blocked, {strong} with a control that got through");
    if blocked == 0 || (has_controls && strong == 0) {
        (Verdict::Inconclusive, note)
    } else {
        (Verdict::Pass, note)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_name("Pill.Integrations.0123abcd"));
        assert!(!valid_name(""));
        assert!(!valid_name("has space"));
        assert!(!valid_name(&"x".repeat(65)));
        assert!(valid_name(&"x".repeat(64)));
        assert!(network_profile_name(Path::new(r"C:\Users\a\AppData\Local\Pill\data")).starts_with("Pill.Integrations."));
        assert!(valid_name(&network_profile_name(Path::new(r"C:\x"))));
        assert_eq!(network_profile_name(Path::new(r"C:\X")), network_profile_name(Path::new(r"c:\x")));
    }

    #[test]
    fn the_network_profile_name_is_unchanged() {
        // The name an existing install already made must not move: the
        // first eight bytes of SHA-256 of the lowercased path, in hex.
        let hash = install_hash(Path::new(r"C:\x"));
        assert_eq!(hash.len(), 16);
        assert!(hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        let digest = crate::sha256::digest(br"c:\x");
        let expected: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hash, expected);
        assert_eq!(network_profile_name(Path::new(r"C:\x")), format!("Pill.Integrations.{expected}"));
    }

    #[test]
    fn install_prefixes_are_per_install_and_sweepable() {
        let a = install_profile_prefix(Path::new(r"C:\Users\a\AppData\Local\Pill\data"));
        let b = install_profile_prefix(Path::new(r"D:\Pill\data"));
        assert_ne!(a, b);
        assert_eq!(a, install_profile_prefix(Path::new(r"c:\users\A\appdata\local\pill\DATA")), "case aside");
        assert!(a.starts_with("Pill.Run.") && a.ends_with('.'));
        assert_eq!(a, format!("Pill.Run.{}.", install_hash(Path::new(r"C:\Users\a\AppData\Local\Pill\data"))));
        validate_reconcile_prefix(&a).unwrap();
        validate_reconcile_prefix(&b).unwrap();
        // Neither prefix is a prefix of the other's names.
        assert!(!a.starts_with(&b) && !b.starts_with(&a));
        // A run's full name under it is still a valid profile name.
        assert!(valid_name(&format!("{a}{}", "r".repeat(64 - a.len()))));
    }

    #[test]
    fn a_sweep_never_takes_every_profile() {
        for ok in ["Pill.Probe.", "pill.probe.", "Pill.Probe.sib-0123.", "PILL.Run.0123456789abcdef.", "pill.run.0123456789ABCDEF.", "Pill.Run.0123456789abcdef.r_1-a."] {
            validate_reconcile_prefix(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        for bad in [
            "Pill.", "pill.", "PILL.", "", "Pill", "Other.", "Other.Probe.", "Pill..", "Pill.Probe", "Pill.Probe..", "Pill..Probe.", "Pill.Pro be.", "Pill.Pro*.", "Pill.Pro\u{e9}be.", "Pil\u{e9}x.", "Pill\u{e9}.",
            // Every install's runs, or an install's network profile.
            "Pill.Run.", "pill.run.", "Pill.Run", "Pill.Run.0123456789abcdef", "Pill.Run.0123.", "Pill.Run.0123456789abcdeg.", "Pill.Run.0123456789abcdef0.", "Pill.Run..",
            "Pill.Integrations.", "Pill.Integrations.0123456789abcdef.", "Pill.Integrations.0123456789abcdef",
            // Any other first scope, sub-scopes that are not.
            "Pill.a-b_c.d.", "Pill.ProbeX.", "Pill.Probe.x y.", "Pill.Probe.a..", "Pill.Run.0123456789abcdef.x*.",
        ] {
            let err = validate_reconcile_prefix(bad).expect_err(bad);
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
        assert!(validate_reconcile_prefix(&format!("Pill.Probe.{}.", "x".repeat(60))).is_err(), "longer than a name");
    }

    const HASH: &str = "0123456789abcdef";

    fn sid_of(name: &str) -> io::Result<String> {
        Ok(format!("S-1-15-2-{}", name.rsplit('.').next().unwrap()))
    }

    #[test]
    fn a_pool_has_four_to_eight_slots_of_its_own() {
        assert!(POOL_SIZES.contains(&DEFAULT_POOL_SIZE) && BROKER_PORTS.contains(&DEFAULT_BROKER_PORT));
        for size in 0..20 {
            assert_eq!(check_pool_size(size).is_ok(), (4..=8).contains(&size), "{size}");
        }
        for (port, ok) in [(0, false), (445, false), (1023, false), (1024, true), (49151, true), (49152, false), (65535, false)] {
            assert_eq!(check_broker_port(port).is_ok(), ok, "{port}");
        }
        let names: std::collections::BTreeSet<String> = (0..8).map(|slot| pool_profile_name(HASH, slot)).collect();
        assert_eq!(names.len(), 8);
        for name in &names {
            assert!(valid_name(name));
            assert!(validate_reconcile_prefix(name).is_err() && validate_reconcile_prefix(&format!("{name}.")).is_err(), "a sweep never takes {name}");
        }
        // However the folder is written, the install is the same one.
        let hash = pool_hash(Path::new(r"C:\Pill\data"));
        assert_eq!(hash, install_hash(Path::new(r"C:\Pill\data")));
        for same in [r"C:\Pill\data\", "c:/pill/DATA/", r"\\?\C:\Pill\data"] {
            assert_eq!(pool_hash(Path::new(same)), hash, "{same}");
        }
        assert_ne!(pool_hash(Path::new(r"C:\Pill\data2")), hash);
    }

    /// Step 3 audit Minor-3: `.` and `..` are taken before the folder is
    /// hashed, and never climb out of its drive or share.
    #[test]
    fn an_install_is_one_however_its_folder_is_written() {
        for (written, one) in [
            (r"C:\Pill\data", r"C:\Pill\data"),
            (r"C:\Pill\.\x\..\\data\", r"C:\Pill\data"),
            ("C:/Pill/x/y/../../data", r"C:\Pill\data"),
            (r"\\?\C:\Pill\data\..\data", r"C:\Pill\data"),
            (r"\\.\C:\Pill\data", r"C:\Pill\data"),
            (r"C:\..\..\Pill\data", r"C:\Pill\data"),
            (r"C:\", "C:"),
            (r"C:\x\..", "C:"),
            (r"C:data", "C:data"),
            (r"\\host\share\Pill\..\data", r"\\host\share\data"),
            (r"\\host\share\..\..\data", r"\\host\share\data"),
            (r"\\?\UNC\host\share\data", r"\\host\share\data"),
            (r"\\?\unc\host\share\", r"\\host\share"),
            (r"\\host", r"\\host"),
            ("/srv/pill/../data/", r"\srv\data"),
            (r"..\..\data", r"..\..\data"),
            ("", ""),
            ("é/ü", r"é\ü"),
        ] {
            assert_eq!(plain(written), one, "{written}");
        }
        assert_eq!(pool_hash(Path::new(r"C:\Pill\x\..\DATA")), pool_hash(Path::new("c:/pill/data/")));
        // Told apart still: nothing here makes two folders one.
        assert_ne!(pool_hash(Path::new(r"C:\Pill\data\..")), pool_hash(Path::new(r"C:\Pill\data")));
        assert_ne!(pool_hash(Path::new(r"\\host\share\data")), pool_hash(Path::new(r"\\host\other\data")));
    }

    /// W1 Review 2 Minor-5: a folder of a share that cannot be reached is
    /// named by its text, never by a folder of this machine's own root, which
    /// is always there.
    #[test]
    fn a_share_that_is_not_there_is_no_folder_of_this_machine() {
        assert!(std::fs::canonicalize(if cfg!(windows) { "\\" } else { "/" }).is_ok(), "else this proves nothing");
        // `.invalid` is no host's name (RFC 2606).
        for written in [r"\\pill.invalid\share\data", r"\\pill.invalid\share\a\b", r"\\pill.invalid\share", r"\\pill.invalid"] {
            assert_eq!(real_name(Path::new(written)), written);
            assert_eq!(pool_hash(Path::new(written)), install_hash(Path::new(written)));
        }
        assert_eq!(real_name(Path::new(r"\\?\UNC\pill.invalid\share\data\")), r"\\pill.invalid\share\data");
    }

    /// And one that is there is hashed by its real name, whatever link leads
    /// to it (on Windows, a short name too), as the offline tier compares it.
    #[test]
    fn an_install_that_is_there_is_hashed_by_its_real_name() {
        let root = std::env::temp_dir().join(format!("pill-pool-hash-{}", std::process::id()));
        let real = root.join("Real Data");
        std::fs::create_dir_all(real.join("inner")).unwrap();
        let hash = pool_hash(&real);
        assert_eq!(pool_hash(&real.join("inner").join("..")), hash);
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert_eq!(pool_hash(&link), hash);
            assert_eq!(pool_hash(&link.join("inner").join("..")), hash);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Review 1 Minor-1: a setup is found again once its data folder is
    /// deleted, by the folders above it, and one an earlier build made is.
    #[test]
    fn a_setup_is_found_once_its_folder_is_gone_or_an_earlier_build_made_it() {
        let root = std::env::temp_dir().join(format!("pill-pool-gone-{}", std::process::id()));
        let real = root.join("Real Place");
        std::fs::create_dir_all(real.join("data")).unwrap();
        let hash = pool_hash(&real.join("data"));
        assert_eq!(pool_hash(&real.join("data").join("..").join("data")), hash);
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let named = link.join("data");
            assert_eq!(pool_hash(&named), hash);
            std::fs::remove_dir(real.join("data")).unwrap();
            assert_eq!(pool_hash(&named), hash, "by the real name of the folder above it");
            assert_eq!(pool_hash(&link.join("x").join("..").join("data")), hash);
        }
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(pool_hashes(&real.join("data"))[0], pool_hash(&real.join("data")));
        // One that is not there, as the first builds hashed it, `..` and all.
        let first = install_hash(Path::new(r"C:\Pill\x\..\data"));
        let all = pool_hashes(Path::new(r"\\?\C:\Pill\x\..\data\"));
        assert_eq!(all, vec![install_hash(Path::new(r"C:\Pill\data")), first]);
        assert_eq!(pool_hashes(Path::new(r"C:\Pill\data")).len(), 1, "each once");
    }

    /// Step 5 `r2`: one profile that cannot be deleted holds up none after
    /// it, and is still an error.
    #[test]
    fn a_sweep_goes_on_past_a_profile_it_cannot_delete() {
        let names = || ["a", "stuck", "b", "held", "c"].map(str::to_owned).to_vec();
        let mut tried = Vec::new();
        let swept = sweep(names(), &mut Patience::none(), |_| panic!("no wait"), |name, aside| {
            tried.push(name.to_owned());
            if matches!(name, "stuck" | "held") {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            *aside = Some(PathBuf::from(name));
            Ok(())
        });
        assert_eq!(tried, names(), "each once, in order");
        assert_eq!(swept.deleted, ["a", "b", "c"]);
        assert_eq!(swept.moved, ["a", "b", "c"].map(PathBuf::from));
        assert_eq!(swept.failed.len(), 2);
        let err = swept.whole().unwrap_err().to_string();
        assert!(err.starts_with("2 of 5 ") && err.contains("stuck: ") && err.contains("held: "), "{err}");
        assert_eq!(sweep(names(), &mut Patience::new(), |_| panic!("nothing to wait for"), |_, _| Ok(())).whole().unwrap(), names());
        assert_eq!(sweep(vec![], &mut Patience::new(), |_| {}, |_, _| Ok(())).whole().unwrap(), Vec::<String>::new());
    }

    /// W1 Review 2 R-1, Minor-3: every try of one name is told where the
    /// tries before it moved things, and that is said whatever came of it.
    #[test]
    fn what_a_try_moved_away_is_never_forgotten() {
        let mut tries = 0;
        let swept = sweep(["late", "stuck", "clean"].map(str::to_owned).to_vec(), &mut Patience::new(), |_| {}, |name, aside| {
            if name == "clean" {
                assert_eq!(*aside, None, "another's is not its own");
                return Ok(());
            }
            tries += usize::from(name == "late");
            // Moved at the first try alone.
            let first = aside.is_none();
            let to = aside.get_or_insert_with(|| PathBuf::from(format!("{name}-aside")));
            assert_eq!(*to, PathBuf::from(format!("{name}-aside")));
            if name == "late" && !first { Ok(()) } else { Err(io::Error::from(io::ErrorKind::PermissionDenied)) }
        });
        assert_eq!((tries, swept.deleted), (2, vec!["late".to_owned(), "clean".to_owned()]));
        assert_eq!(swept.failed.len(), 1);
        assert_eq!(swept.moved, ["late-aside", "stuck-aside"].map(PathBuf::from), "the one that failed too, each once");
    }

    /// Step 5 `r2`: however many are stuck, a sweep waits no longer than for
    /// one, and tries each no more often.
    #[test]
    fn a_sweep_of_stuck_profiles_waits_no_longer_than_one_does() {
        let (mut slept, mut tries) = (Vec::new(), 0);
        let mut patience = Patience::new();
        let swept = sweep((0..256).map(|n| n.to_string()).collect(), &mut patience, |wait| slept.push(wait), |name, _| {
            tries += 1;
            if name == "255" { Ok(()) } else { Err(io::Error::other("held")) }
        });
        assert_eq!((swept.deleted.len(), swept.failed.len()), (1, 255));
        assert_eq!(slept.iter().sum::<Duration>(), Patience::WHOLE);
        assert_eq!(tries, 1 + 255 * (1 + slept.len()));
        assert_eq!(patience.next_wait(), None, "spent: a sweep after it tries once each");
    }

    /// Review 1 Minor-2: one that is stuck for good takes none of the
    /// waiting from one that is held for a moment, whichever comes first.
    #[test]
    fn a_stuck_one_leaves_the_waiting_to_the_others() {
        let clock = std::cell::Cell::new(Duration::ZERO);
        let done = in_rounds(vec!["stuck", "held", "free"], &mut Patience::new(), |wait| clock.set(clock.get() + wait), |name| match *name {
            "stuck" => Err(io::Error::other("for good")),
            "held" if clock.get() < Duration::from_millis(600) => Err(io::Error::other("for a moment")),
            _ => Ok(clock.get()),
        });
        let came: Vec<Option<Duration>> = done.into_iter().map(|(_, done)| done.ok()).collect();
        assert_eq!(came, [None, Some(Duration::from_millis(600)), Some(Duration::ZERO)]);
    }

    /// Residual `#59246` M2, `#59285` M4: one there was no room to move
    /// anything of to is tried once and waited for by no one; the others are
    /// tried again as ever, and one that comes to it later no more from then.
    #[test]
    fn one_there_was_no_room_for_is_not_tried_again() {
        let full = || said_of(&Full::error(io::ErrorKind::Other, "it is full".into()), io::ErrorKind::PermissionDenied, "x could not be deleted: it is full".into());
        assert!(is_full(&full()) && full().kind() == io::ErrorKind::PermissionDenied);
        assert!(!is_full(&said_of(&io::Error::other("it is full"), io::ErrorKind::Other, "it is full".into())), "by what it is, not what it says");

        let (mut slept, mut patience) = (0, Patience::new());
        let swept = sweep(vec!["a".into(), "b".into()], &mut patience, |_| slept += 1, |_, _| Err(full()));
        assert_eq!(swept.failed, ["a: x could not be deleted: it is full", "b: x could not be deleted: it is full"]);
        assert_eq!((slept, patience.next_wait()), (0, Patience::new().next_wait()), "no wait, and none of the patience spent");

        let mut tries = std::collections::BTreeMap::new();
        let done = in_rounds(vec!["full", "stuck", "held", "full later"], &mut Patience::new(), |_| {}, |name| {
            let tried = tries.entry(*name).or_insert(0);
            *tried += 1;
            match (*name, *tried) {
                ("full", _) | ("full later", 2..) => Err(full()),
                ("held", 3..) => Ok(()),
                _ => Err(io::Error::other("for a moment")),
            }
        });
        assert_eq!(done.iter().map(|(_, done)| done.is_ok()).collect::<Vec<_>>(), [false, false, true, false]);
        assert_eq!((tries["full"], tries["full later"], tries["held"]), (1, 2, 3));
        assert!(tries["stuck"] > 3, "to the end of the patience");
    }

    /// Residual `#62125`: an "access denied" names the folder and what mends
    /// it, and is one still; "not found", which a retry goes by, is untouched.
    #[test]
    fn a_folder_that_lets_no_one_in_is_named() {
        let folder = Path::new("Pill.LeftBehind");
        let err = shut_out_of(folder, io::Error::new(io::ErrorKind::PermissionDenied, "Access is denied. (os error 5)"));
        let said = err.to_string();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(said.starts_with("Pill.LeftBehind itself ") && said.contains("(os error 5)") && said.contains("if still its owner") && said.contains("the owner of that folder again"), "{said}");
        for kind in [io::ErrorKind::NotFound, io::ErrorKind::Other] {
            let err = shut_out_of(folder, io::Error::new(kind, "as it was"));
            assert_eq!((err.kind(), err.to_string().as_str()), (kind, "as it was"));
        }
    }

    /// Residual `#62119` Minor 1: a second listing that fails counts as one
    /// more, never as none; it is not asked for where the first gave all.
    #[test]
    fn what_cannot_be_listed_counts_as_untried() {
        assert_eq!(untried_past(127, 128, || panic!("asked for")), 0);
        assert_eq!(untried_past(128, 128, || Ok(0)), 0);
        assert_eq!(untried_past(130, 128, || Ok(7)), 7);
        assert_eq!(untried_past(128, 128, || Err(io::Error::other("not listed"))), 1);
    }

    /// Review 1 P2-2: only what stands for something elsewhere is a link. A
    /// folder with any other tag may hold files, and is gone into.
    #[test]
    fn only_a_name_surrogate_is_a_link() {
        const DIRECTORY: u32 = ATTRIBUTE_DIRECTORY;
        const TAGGED: u32 = ATTRIBUTE_DIRECTORY | ATTRIBUTE_REPARSE_POINT;
        // (attributes, tag, a link, a folder)
        for (attributes, tag, link, folder) in [
            (DIRECTORY, 0, false, true),
            (0x20, 0, false, false),
            (TAGGED, 0xA000_0003, true, false),                 // a junction, a mount point
            (TAGGED, 0xA000_000C, true, false),                 // a symbolic link to a folder
            (ATTRIBUTE_REPARSE_POINT, 0xA000_000C, true, false), // and to a file
            (TAGGED, 0x1000_1234, false, true),                 // another's own, which may hold files
            (TAGGED, 0x9000_001A, false, true),                 // a cloud folder
            (ATTRIBUTE_REPARSE_POINT, 0x8000_001B, false, false), // an App Execution alias
            // The tag says nothing where the attribute does not.
            (DIRECTORY, 0xA000_0003, false, true),
        ] {
            assert_eq!((is_link(attributes, tag), is_folder(attributes, tag)), (link, folder), "{attributes:#x} {tag:#x}");
        }
    }

    #[test]
    fn every_slot_is_let_to_the_brokers_port_alone() {
        let plan = filter_plan(HASH, 6, 41713);
        assert_eq!(plan.len(), 6 * 5);
        for slot in 0..6 {
            let of: Vec<&Filter> = plan.iter().filter(|f| f.slot == slot).collect();
            let permits: Vec<&&Filter> = of.iter().filter(|f| f.permit.is_some()).collect();
            assert_eq!(permits.len(), 1, "one way out");
            assert_eq!((permits[0].layer, permits[0].permit), (Layer::ConnectV4, Some(41713)));
            for layer in LAYERS {
                let block = of.iter().find(|f| f.permit.is_none() && f.layer == layer).expect("a block at every layer");
                assert!(block.weight < permits[0].weight, "under the permit");
            }
        }
        let keys: std::collections::BTreeSet<u128> = plan.iter().map(|f| f.key).chain([wfp_key(HASH, "provider"), wfp_key(HASH, "sublayer")]).collect();
        assert_eq!(keys.len(), plan.len() + 2, "every key its own");
        assert_eq!(plan, filter_plan(HASH, 6, 41713), "the same at every setup");
        assert!(filter_plan("fedcba9876543210", 6, 41713).iter().all(|f| !keys.contains(&f.key)), "another install's are others");
        assert_eq!(key_text(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef), "{01234567-89ab-cdef-0123-456789abcdef}");
    }

    #[test]
    fn a_manifest_is_read_only_as_setup_wrote_it() {
        let setup = Setup::new(HASH, 6, 41713, &sid_of).unwrap();
        let text = setup.manifest();
        assert_eq!(Setup::read(HASH, &text, &sid_of).unwrap(), setup);
        assert!(text.contains("\"pool_size\": 6") && text.contains("Pill.Integrations.0123456789abcdef.5") && !text.contains("abcdef.6"));
        // Changed, cut short, added to, or another's: none of them is one.
        for broken in [
            String::new(),
            "{}".to_owned(),
            text[..text.len() - 3].to_owned(),
            format!("{text}\n"),
            text.replace("\"version\": 1", "\"version\": 2"),
            text.replace("\"pool_size\": 6", "\"pool_size\": 5"),
            text.replace("\"pool_size\": 6", "\"pool_size\": 60"),
            text.replace("\"port\": 41713", "\"port\": 445"),
            text.replace("\"port\": 41713", "\"port\": 65536"),
            text.replace("\"port\": 41713", "\"port\": 041713"),
            text.replace("S-1-15-2-3", "S-1-15-2-9"),
            text.replacen(HASH, "fedcba9876543210", 1),
            "x".repeat(MANIFEST_MOST + 1),
        ] {
            let err = Setup::read(HASH, &broken, &sid_of).expect_err(&broken);
            assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{broken}");
        }
        assert!(Setup::read("fedcba9876543210", &text, &sid_of).is_err(), "another install's");
        assert!(manifest_path(Path::new("/pd"), HASH).ends_with("Pill/confinement/0123456789abcdef.json"));
    }

    #[test]
    fn a_slot_is_never_given_to_two_runs() {
        let slots = Slots::new(4);
        let now = Duration::ZERO;
        let mut held: Vec<usize> = (0..4).map(|_| slots.take(now).unwrap()).collect();
        held.sort_unstable();
        assert_eq!(held, vec![0, 1, 2, 3], "each once");
        assert_eq!(slots.take(Duration::from_millis(20)), Err(NoSlot::AllHeld));
        slots.give(2, true);
        assert_eq!(slots.take(now), Ok(2), "only the one given back");
        assert_eq!(slots.take(now), Err(NoSlot::AllHeld));
        // One left dirty is never leased again.
        slots.give(2, false);
        assert_eq!(slots.take(now), Err(NoSlot::AllHeld));
        for slot in [0, 1, 3] {
            slots.give(slot, false);
        }
        assert_eq!(slots.take(Duration::from_secs(60)), Err(NoSlot::AllDirty), "said at once: waiting frees none");
        assert_eq!(slots.held(), 0);
    }

    /// Runs that stay never take the last places, so a call that ends by
    /// itself always has one it can wait for; and however many calls there
    /// are, one that stays is given no more than its own share.
    #[test]
    fn runs_that_stay_leave_places_for_those_that_end() {
        assert_eq!([1, 2, 3, 4, 5, 6, 7, 8].map(sessions_most), [0, 1, 2, 3, 3, 4, 5, 6]);
        for usable in 1..=8 {
            assert!(sessions_most(usable) < usable, "{usable}");
        }
        let now = Duration::ZERO;
        let slots = Slots::new(6);
        let stay: Vec<usize> = (0..4).map(|_| slots.take_session(now).unwrap()).collect();
        assert!(!slots.session_fits());
        assert_eq!(slots.take_session(Duration::from_millis(20)), Err(NoSlot::SessionsFull(4)), "two are free, and not theirs");
        let ends = [slots.take(now).unwrap(), slots.take(now).unwrap()];
        assert!(ends.iter().all(|slot| !stay.contains(slot)));
        assert_eq!((slots.take(now), slots.held()), (Err(NoSlot::AllHeld), 6));
        // One of theirs given back is anyone's.
        slots.give(stay[0], true);
        assert!(slots.session_fits());
        assert_eq!(slots.take(now), Ok(stay[0]));
        assert!(!slots.session_fits(), "none is free");
        assert_eq!(slots.take_session(now), Err(NoSlot::SessionsFull(4)));
        slots.give(stay[0], true);
        assert_eq!(slots.take_session(now), Ok(stay[0]));

        // Places out of use leave fewer to stay in, never none to end in.
        let slots = Slots::new(4);
        slots.give(0, false);
        slots.give(1, false);
        let stays = slots.take_session(now).unwrap();
        assert_eq!(slots.take_session(now), Err(NoSlot::SessionsFull(1)));
        let ends = slots.take(now).unwrap();
        slots.give(stays, false);
        assert_eq!(slots.take_session(now), Err(NoSlot::SessionsFull(0)), "the one left is for calls");
        slots.give(ends, true);
        assert_eq!(slots.take_session(now), Err(NoSlot::SessionsFull(0)));
        assert_eq!(slots.take(now), Ok(ends));
        slots.give(ends, false);
        assert_eq!(slots.take_session(Duration::from_secs(60)), Err(NoSlot::AllDirty), "said at once: waiting frees none");
    }

    /// One that stays waits for another to end, and is let in as it does.
    #[test]
    fn a_run_that_stays_is_let_in_as_another_ends() {
        let slots = Slots::new(4);
        let held: Vec<usize> = (0..3).map(|_| slots.take_session(Duration::ZERO).unwrap()).collect();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| slots.take_session(Duration::from_secs(30)));
            std::thread::sleep(Duration::from_millis(50));
            slots.give(held[1], true);
            assert_eq!(waiting.join().unwrap(), Ok(held[1]));
        });
    }

    #[test]
    fn many_runs_at_once_never_share_a_slot() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let slots = Slots::new(4);
        let using: Vec<AtomicUsize> = (0..4).map(|_| AtomicUsize::new(0)).collect();
        std::thread::scope(|scope| {
            for _ in 0..16 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        let slot = slots.take(Duration::from_secs(30)).unwrap();
                        assert_eq!(using[slot].fetch_add(1, Ordering::SeqCst), 0, "held by one alone");
                        std::thread::yield_now();
                        using[slot].fetch_sub(1, Ordering::SeqCst);
                        slots.give(slot, true);
                    }
                });
            }
        });
        assert_eq!(slots.held(), 0);
    }

    #[test]
    fn job_flags_must_kill_on_close_and_never_let_out() {
        check_job_limit_flags(KILL_ON_JOB_CLOSE).unwrap();
        // DIE_ON_UNHANDLED_EXCEPTION | ACTIVE_PROCESS | JOB_MEMORY, as `Job::new` sets them.
        check_job_limit_flags(KILL_ON_JOB_CLOSE | 0x400 | 0x8 | 0x200).unwrap();
        assert!(check_job_limit_flags(0).unwrap_err().contains("KILL_ON_JOB_CLOSE is not set"));
        assert!(check_job_limit_flags(KILL_ON_JOB_CLOSE | BREAKAWAY_OK).unwrap_err().contains("BREAKAWAY_OK is set"));
        assert!(check_job_limit_flags(KILL_ON_JOB_CLOSE | SILENT_BREAKAWAY_OK).unwrap_err().contains("SILENT_BREAKAWAY_OK is set"));
    }

    #[test]
    fn a_child_that_may_start_no_process_gets_no_console() {
        assert_eq!(console_flag(true), DETACHED_PROCESS);
        assert_eq!(console_flag(false), CREATE_NO_WINDOW);
        assert_eq!(console_flag(true) & CREATE_NO_WINDOW, 0, "never both: conhost.exe is a child process");
    }

    #[test]
    fn outcomes_round_trip() {
        for o in [Outcome::Blocked, Outcome::Reached, Outcome::Inconclusive, Outcome::Works, Outcome::Broken, Outcome::Info] {
            assert_eq!(Outcome::parse(o.word()), o);
        }
        assert_eq!(Outcome::parse("anything else"), Outcome::Inconclusive);
    }

    fn row(vector: &str, verdict: Verdict, lpac: bool) -> VectorReport {
        VectorReport { vector: vector.into(), verdict, exit: Some(0), attempts: Vec::new(), note: String::new(), lpac, w1_only: false }
    }

    fn w1_row(vector: &str, verdict: Verdict) -> VectorReport {
        VectorReport { w1_only: true, ..row(vector, verdict, false) }
    }

    fn all_pass() -> Vec<VectorReport> {
        VECTORS.iter().map(|v| row(v, if *v == "N10" { Verdict::NotApplicable } else { Verdict::Pass }, false)).collect()
    }

    fn report(vectors: Vec<VectorReport>) -> Report {
        Report { vectors, startup: Vec::new(), windows_build: String::new() }
    }

    #[test]
    fn only_plain_rows_decide_and_every_one_must_pass() {
        assert!(report(all_pass()).offline_tier_holds());
        // A plain row that fails is not saved by an LPAC row that passes.
        let mut v = all_pass();
        v.retain(|r| r.vector != "N9");
        v.push(row("N9", Verdict::Fail, false));
        v.push(row("N9", Verdict::Pass, true));
        assert!(!report(v).offline_tier_holds());
        // Nor by a second plain row that passes.
        let mut v = all_pass();
        v.push(row("N13", Verdict::Fail, false));
        assert!(!report(v).offline_tier_holds());
        // An LPAC row alone is no row.
        let mut v = all_pass();
        v.retain(|r| r.vector != "N1");
        v.push(row("N1", Verdict::Pass, true));
        assert!(!report(v).offline_tier_holds());
    }

    #[test]
    fn a_w1_only_row_never_decides_w0() {
        // The shared-package-SID sibling failing (one SID per install, W1)
        // leaves W0 open...
        let mut v = all_pass();
        v.push(w1_row("N13", Verdict::Fail));
        assert!(report(v.clone()).offline_tier_holds());
        // ...while the distinct-package-SID sibling failing (W0's own
        // shape) closes it.
        v.push(row("N13", Verdict::Fail, false));
        assert!(!report(v).offline_tier_holds());
        // A W1-only row alone is no row, as an LPAC row is not.
        let mut v = all_pass();
        v.retain(|r| r.vector != "N13");
        v.push(w1_row("N13", Verdict::Pass));
        assert!(!report(v).offline_tier_holds());
        // Shown, and said to be W1's.
        let text = report(vec![w1_row("N13", Verdict::Fail)]).text();
        assert!(text.contains("-- N13 FAIL [W1-only: not a W0 gate] (child exit 0x0)"), "{text}");
    }

    #[test]
    fn every_extra_n13_row_must_pass_too() {
        // The orphan and sibling rows are plain N13 rows: one inconclusive
        // or failing among them keeps the offline tier closed.
        for verdict in [Verdict::Inconclusive, Verdict::Fail] {
            let mut v = all_pass();
            v.push(row("N13", Verdict::Pass, false));
            v.push(row("N13", verdict, false));
            assert!(!report(v).offline_tier_holds(), "{verdict:?}");
        }
        let mut v = all_pass();
        v.push(row("N13", Verdict::Pass, false));
        v.push(row("N13", Verdict::Pass, false));
        assert!(report(v).offline_tier_holds());
    }

    fn attempt(outcome: Outcome, control: Option<Outcome>) -> Attempt {
        Attempt { name: "x".into(), outcome, detail: "d".into(), control: control.map(|o| (o, "c".into())) }
    }

    #[test]
    fn an_untried_attempt_never_passes_a_vector() {
        use Outcome::{Blocked, Inconclusive, Reached};
        // N12 as the SSH logon gives it: one real block, the canaries untried.
        let n12 = [attempt(Blocked, None), attempt(Inconclusive, None), attempt(Inconclusive, None)];
        assert_eq!(judge("N12", Some(0), &n12, false).0, Verdict::Inconclusive);
        assert_eq!(judge("N12", Some(0), &[attempt(Blocked, None), attempt(Blocked, None)], false).0, Verdict::Pass);
        // A bypass fails it whatever else could not be tried.
        assert_eq!(judge("N12", Some(0), &[attempt(Reached, None), attempt(Inconclusive, None)], false).0, Verdict::Fail);
        // A block whose control also failed is weak; one whose control got
        // through is strong.
        assert_eq!(judge("N1", Some(0), &[attempt(Blocked, Some(Blocked))], true).0, Verdict::Inconclusive);
        assert_eq!(judge("N1", Some(0), &[attempt(Blocked, Some(Reached))], true).0, Verdict::Pass);
        // A crash or no attempt says nothing.
        assert_eq!(judge("N1", Some(0xC000_0142), &[attempt(Blocked, Some(Reached))], true).0, Verdict::Inconclusive);
        assert_eq!(judge("N1", None, &[attempt(Blocked, Some(Reached))], true).0, Verdict::Inconclusive);
        assert_eq!(judge("N11", Some(0), &[], false).0, Verdict::Inconclusive);
        // An inconclusive row never clears the offline tier.
        let mut rows = all_pass();
        rows.retain(|r| r.vector != "N12");
        rows.push(row("N12", judge("N12", Some(0), &n12, false).0, false));
        assert!(!report(rows).offline_tier_holds());
    }

    #[test]
    fn refusals_only_the_container_gives_are_strong() {
        let mut a = attempt(Outcome::Blocked, Some(Outcome::Blocked));
        a.detail = "An attempt was made to access a socket in a way forbidden by its access permissions. (os error 10013)".into();
        assert_eq!(judge("N1", Some(0), std::slice::from_ref(&a), true).0, Verdict::Pass);
        // The same words outside too: nothing told apart.
        a.control = Some((Outcome::Blocked, a.detail.clone()));
        assert_eq!(judge("N1", Some(0), &[a], true).0, Verdict::Inconclusive);
    }

    #[test]
    fn info_rows_neither_pass_nor_fail_a_vector() {
        use Outcome::{Blocked, Info};
        // N13's QUERY_LIMITED rows are noted: blocks around them decide.
        assert_eq!(judge("N13", Some(0), &[attempt(Info, None), attempt(Blocked, None)], false).0, Verdict::Pass);
        assert_eq!(judge("N13", Some(0), &[attempt(Info, None)], false).0, Verdict::Inconclusive);
        // N16 passes on a control that worked, never on notes alone.
        assert_eq!(judge("N16", Some(0), &[attempt(Outcome::Works, None), attempt(Info, None)], false).0, Verdict::Pass);
        assert_eq!(judge("N16", Some(0), &[attempt(Info, None)], false).0, Verdict::Inconclusive);
    }

    #[test]
    fn an_empty_report_never_holds() {
        assert!(!report(Vec::new()).offline_tier_holds());
    }

    #[test]
    fn the_report_text_names_every_row() {
        let mut v = all_pass();
        v[0].attempts.push(attempt(Outcome::Blocked, Some(Outcome::Reached)));
        let text = report(v).text();
        assert!(text.contains("-- N1 PASS (child exit 0x0)"), "{text}");
        assert!(text.contains("  blocked x: d | control: REACHED c"), "{text}");
        assert!(text.contains("-- N10 N/A"), "{text}");
        assert!(text.ends_with("-- offline tier (W0) holds on this build: true\n"), "{text}");
    }
}
