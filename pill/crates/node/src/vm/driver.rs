//! What a hypervisor does for the node's Isolated VM, whichever it is.

use std::path::{Path, PathBuf};

use pill_proto::vm::VmDriverKind;
use tokio::io::{AsyncRead, AsyncWrite};

/// Whether this machine can run a VM, and why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub available: bool,
    pub reason: Option<String>,
    pub driver: VmDriverKind,
}

impl Probe {
    pub fn yes(driver: VmDriverKind) -> Self {
        Self { available: true, reason: None, driver }
    }

    pub fn no(driver: VmDriverKind, reason: impl Into<String>) -> Self {
        Self { available: false, reason: Some(reason.into()), driver }
    }
}

/// A folder of the machine's, shared into the VM at the same path.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Share {
    pub tag: String,
    pub path: PathBuf,
    /// Held to reading by whoever serves it. Only of files pill lays out itself, open to
    /// everyone to read and to nobody to write: on Linux they are served with no right
    /// to pass over their modes (`linux`), and the guest sees them as root's.
    pub read_only: bool,
}

/// The mark, in a VM's state folder, of a save that finished.
pub const SAVED: &str = "saved";

/// Everything one boot needs.
#[derive(Clone, Debug)]
pub struct BootSpec {
    pub id: String,
    /// The VM's own folder: `<node data>/vm/instances/<id>/`.
    pub instance: PathBuf,
    /// Where it is kept which processes the VM's are ([`super::image::pids_path`]): out of
    /// the VMM's reach.
    pub pids: PathBuf,
    /// Where a helper (`pill-vm-krun`, `pill-vm-darwin`) listens for the guest
    /// agent. On Windows the confined VMM may write all of its folder.
    pub guest_socket: PathBuf,
    pub kernel: PathBuf,
    /// How the kernel is packed, as the image says: `raw` (an arm64
    /// `Image`) or `elf` (an x86_64 `vmlinux`). Only libkrun asks.
    pub kernel_format: Option<String>,
    pub initrd: Option<PathBuf>,
    pub rootfs: PathBuf,
    pub overlay: PathBuf,
    pub cmdline: String,
    pub cpus: u32,
    pub memory_mb: u32,
    pub shares: Vec<Share>,
    /// Where a sleeping VM's state is kept; restored from when it holds one.
    pub state: PathBuf,
    pub console_log: PathBuf,
    /// Its network device, when it has one: the helper starts `program`
    /// (pill-vm-net) for it. None: loopback only.
    pub network: Option<NetSpec>,
}

/// A VM's network device and what its network process lets it reach.
#[derive(Clone, Debug, PartialEq)]
pub struct NetSpec {
    /// pill-vm-net.
    pub program: PathBuf,
    /// The device's address, the same for the VM's whole life (a saved VZ
    /// state holds it).
    pub mac: String,
    pub lan: bool,
    pub tailnet: bool,
    /// The network process's log, in the VM's folder.
    pub log: PathBuf,
    /// Where it listens for the VMM on Windows. None: `net.sock` beside `log`.
    pub socket: Option<PathBuf>,
    /// The egress proxy's socket, which it relays to. None:
    /// `egress/proxy.sock` beside `log`.
    pub egress_socket: Option<PathBuf>,
}

/// A locally administered, unicast address made from a VM's id: the same
/// for every boot of it, on every node version (FNV-1a, not std's hasher).
pub fn mac_for(id: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let b = hash.to_be_bytes();
    format!("02:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", b[0], b[1], b[2], b[3], b[4])
}

impl BootSpec {
    /// Whether a saved state is there to restore: the manager marks one
    /// once its save succeeded.
    pub fn has_state(&self) -> bool {
        self.state.join(SAVED).exists()
    }
}

/// Blocking `work`, which may be long over it, with the runtime's other tasks taken
/// off this thread first: they, its timers and its sockets go on meanwhile. For
/// work on a VM's folder (gigabytes of saved memory, a slow disk), and for what
/// taking in the hub's frames, a turn's start, a thread's follower and the giving of
/// its messages ask of the node's store, whose one connection another may hold (a
/// slow commit, a checkpoint of its log).
///
/// It is done on this very thread, and when this returns, whatever becomes of the
/// task that called: nothing else of the task runs meanwhile, so what it does next
/// keeps its order, and what is the task's own is still in reach. Work given to
/// another thread (`spawn_blocking`) would go on after a caller that is given up:
/// it would take from a VM's folder what the next wake puts there, or write of a
/// message what a later give has settled. On a runtime of one thread, or outside
/// any, it is only done.
///
/// Only this thread's tasks are taken off. A lock held through `work` holds up
/// whoever wants it all the same, on whatever worker that is: hold none that
/// others take for a look ([`crate::holds`]).
pub fn aside<T>(work: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|runtime| runtime.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

/// The most a state cleared under a VMM that may run can hold: a save writes a
/// handful of files.
const STATE_MOST: usize = 64;

/// Empties a VM's state folder (kept, empty): its [`SAVED`] mark first, so
/// whatever happens after, no half-written state is ever taken for a saved
/// one. Before a save, after a failed one, and when a state cannot be used.
///
/// The VMM may be running, and the folder is in one it writes: it is held open
/// and emptied through that, never named again, so nothing put in its place
/// meanwhile has anything removed from where it leads. And it is listed once, and
/// each name removed once, so a VMM that goes on making files holds nobody here:
/// past [`STATE_MOST`], or with a folder in it that is not empty, it is an error.
pub fn empty_state(state: &Path) -> std::io::Result<()> {
    empty(state, true)
}

/// [`empty_state`], where one that could not be emptied is said in the log alone.
pub fn discard_state(state: &Path) {
    discarded(state, empty_state(state));
}

/// [`discard_state`] once no VMM of the VM runs: all in it goes, however much.
pub fn clear_state(state: &Path) {
    discarded(state, empty(state, false));
}

fn discarded(state: &Path, emptied: std::io::Result<()>) {
    if let Err(err) = emptied {
        tracing::warn!(state = %state.display(), error = %err, "a VM's old state could not be removed");
    }
}

/// Takes the [`SAVED`] mark off a VM's state, which is then no state: never through
/// a link, whatever a VMM has put in the folder's place. One with none is fine. On disk
/// before its guest goes on, as far as the system lets it: a loss of power would bring the
/// mark back, over a disk that has moved on.
pub fn unmark(state: &Path) -> std::io::Result<()> {
    use pill_platform::sealed_root::at;
    let (Some(instance), Some(name)) = (state.parent(), state.file_name()) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "it is no folder of a VM's"));
    };
    match at::open_path(instance).and_then(|instance| open_state(&instance, name)) {
        Ok(held) => {
            let marked = at::stat(&held, SAVED.as_ref()).is_ok();
            remove_once(&held, SAVED.as_ref())?;
            if marked {
                aside(|| sync_dir(state));
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// The state folder `name` of the VM whose folder is `instance`, held open and the
/// node's to change. A VMM may set the modes of what is its user's (Landlock holds none
/// of that), and one shut would keep its mark: it is opened again first.
fn open_state(instance: &pill_platform::sealed_root::at::Dir, name: &std::ffi::OsStr) -> std::io::Result<pill_platform::sealed_root::at::Dir> {
    use pill_platform::sealed_root::at;
    #[cfg(unix)]
    if at::stat(instance, name)?.kind == at::Kind::Dir {
        // Never through a link. Where it cannot be, what is done next says so.
        let _ = at::chmod_in(instance, name, 0o700);
    }
    at::open_dir(instance, name)
}

fn empty(state: &Path, running: bool) -> std::io::Result<()> {
    aside(|| empty_here(state, running))
}

fn empty_here(state: &Path, running: bool) -> std::io::Result<()> {
    use pill_platform::sealed_root::at;
    let not_there = |err: &std::io::Error| err.kind() == std::io::ErrorKind::NotFound;
    let (Some(instance), Some(name)) = (state.parent(), state.file_name()) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "it is no folder of a VM's"));
    };
    let instance = match at::open_path(instance) {
        // Nor the VM's own folder: nothing is there to lead anywhere.
        Err(err) if not_there(&err) => return std::fs::create_dir_all(state),
        opened => opened?,
    };
    let remove = if running { remove_once } else { at::remove_tree_in };
    match open_state(&instance, name) {
        Ok(held) => {
            let unmarked = remove(&held, SAVED.as_ref());
            let emptied = if running { empty_once(&held) } else { at::empty_in(&held) };
            return emptied.and(unmarked);
        }
        Err(err) if not_there(&err) => {}
        // A link or a file where the folder should be, or one that will not open:
        // it goes itself.
        Err(_) => remove(&instance, name)?,
    }
    at::make_dir(&instance, name, 0o700)
}

/// What is in `held` now removed, each once; nothing of more than [`STATE_MOST`].
fn empty_once(held: &pill_platform::sealed_root::at::Dir) -> std::io::Result<()> {
    let names = pill_platform::sealed_root::at::names(held)?;
    if names.len() > STATE_MOST {
        return Err(std::io::Error::other(format!("{} files are in the VM's state folder, and a save writes no more than {STATE_MOST}", names.len())));
    }
    names.iter().map(|name| remove_once(held, name)).fold(Ok(()), Result::and)
}

/// `name` in `dir` removed in one step: a file, a link, or an empty folder.
fn remove_once(dir: &pill_platform::sealed_root::at::Dir, name: &std::ffi::OsStr) -> std::io::Result<()> {
    use pill_platform::sealed_root::at::{self, Kind};
    let removed = at::stat(dir, name).and_then(|there| if there.kind == Kind::Dir { at::remove_empty_in(dir, name) } else { at::remove_file(dir, name) });
    match removed {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// A boot that failed before any VM ran (its VMM could not even be
/// started): a saved state it was to restore is untouched, and kept for the
/// next try rather than thrown away.
#[derive(Debug)]
pub struct NothingRan(pub String);

impl std::fmt::Display for NothingRan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NothingRan {}

/// What a save, or a crash during one, left without its [`SAVED`] mark is
/// no state: it is removed, so the VM boots cold on a clean folder. Whether
/// anything was. Before the VM boots, and as the node starts.
///
/// No VMM of it is to run by then, but one that would not end may: so no more goes than a save leaves ([`discard_state`]), and
/// neither is held up by one that goes on making files. What stays is no state either;
/// the next save, which fails on it, has it removed once its own VMM has ended.
pub fn discard_partial_state(state: &Path) -> bool {
    if state.join(SAVED).exists() {
        return false;
    }
    let left = match std::fs::read_dir(state) {
        Ok(mut entries) => entries.next().is_some(),
        // One that lets nobody look says nothing of a mark either: it goes too.
        Err(err) => err.kind() == std::io::ErrorKind::PermissionDenied,
    };
    if left {
        tracing::warn!(state = %state.display(), "a VM's state was left half-saved: it is removed and the VM boots cold");
        discard_state(state);
    }
    left
}

/// Marks the state in `state` saved, once its save has finished: written
/// aside and renamed into place, so the mark is there whole or not at all.
///
/// What the save wrote is flushed to disk first (each file, then the
/// folder), so a machine that loses power just after finds either no mark
/// or a whole state under one. The mark is made new, owner only and never
/// through a link.
pub fn mark_saved(state: &Path) -> std::io::Result<()> {
    if !std::fs::symlink_metadata(state)?.is_dir() {
        return Err(std::io::Error::other(format!("{} is not a folder", state.display())));
    }
    for entry in std::fs::read_dir(state)?.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            // Best effort: a file it cannot open is not the save's.
            if let Ok(file) = open_no_follow(&entry.path()) {
                let _ = file.sync_all();
            }
        }
    }
    sync_dir(state);
    let part = state.join(format!("{SAVED}.part"));
    // One a crash left: a file or a link, removed, never followed.
    if std::fs::symlink_metadata(&part).is_ok() {
        std::fs::remove_file(&part)?;
    }
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let file = options.open(&part)?;
        file.sync_all()?;
    }
    std::fs::rename(&part, state.join(SAVED))?;
    sync_dir(state);
    Ok(())
}

/// What the node (one from before `pids` too, its pidfiles), or a helper outside the
/// VMM's confinement, writes in a VM's folder: a plain file, or nothing.
const WRITTEN: [&str; 7] = ["helper.log", "vmm.log", "net.log", "console.log", super::MODE_FILE, super::linux::VMM_PID, super::linux::FSD_PID];

/// Looks at VM `id`'s folder `instance` while no VMM of it runs: before the VM
/// boots, and again before it boots cold after a restore that failed. The last
/// one may have written anything there, and what is opened next is opened with
/// the node's rights, or a file server's, or named in the next VMM's confinement:
/// a link would have any of them reach where it leads. So the disk is a plain
/// file, and the state, `tmp` (shared into the guest) and `egress` (its proxy's
/// socket) are folders, or the VM does not boot; and a log, a pidfile or the mode
/// file that is no plain file goes, itself, never what it leads to.
pub fn nothing_swapped(id: &str, instance: &Path) -> std::io::Result<()> {
    use pill_platform::sealed_root::at::{self, Kind};
    let dir = at::open_path(instance)?;
    let kind = |name: &std::ffi::OsStr| match at::stat(&dir, name) {
        Ok(there) => Ok(Some(there.kind)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    };
    for (name, wanted) in [("overlay.img", Kind::File), ("state", Kind::Dir), ("tmp", Kind::Dir), ("egress", Kind::Dir)] {
        if kind(name.as_ref())?.is_some_and(|there| there != wanted) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{} was put in place of what this VM keeps there: it is not booted", instance.join(name).display())));
        }
    }
    for name in WRITTEN.map(std::ffi::OsStr::new) {
        if kind(name)?.is_some_and(|there| there != Kind::File) {
            tracing::warn!(vm = %id, name = %name.display(), "what was in place of a file the node keeps for a VM is no plain file: it is removed");
            at::remove_tree_in(&dir, name)?;
        }
    }
    Ok(())
}

/// The log at `path`, in a folder a VMM may write, to add to. Never through a
/// link, never waiting on a pipe, and nothing but a plain file: what is given it
/// writes there with no confinement of its own in the way. (Windows follows a
/// reparse point here: there it is [`nothing_swapped`] alone that sees to one,
/// before the VM boots.)
pub fn open_log(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{} is no plain file", path.display())));
    }
    Ok(file)
}

fn open_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

/// Flushes a folder's entries to disk, as far as the system lets it.
fn sync_dir(dir: &Path) {
    if let Ok(folder) = std::fs::File::open(dir) {
        let _ = folder.sync_all();
    }
}

/// Waits between tries of something that is nearly there (a socket about to
/// appear, a guest agent about to answer): 2 ms, doubling, to at most 50 ms,
/// so a fast wake is not held to a fixed polling floor and a slow one does
/// not spin.
#[derive(Clone, Debug)]
pub struct Backoff {
    next: std::time::Duration,
}

impl Backoff {
    pub const FIRST: std::time::Duration = std::time::Duration::from_millis(2);
    pub const MOST: std::time::Duration = std::time::Duration::from_millis(50);

    pub fn new() -> Self {
        Self { next: Self::FIRST }
    }

    /// The next wait.
    pub fn delay(&mut self) -> std::time::Duration {
        let now = self.next;
        self.next = (self.next * 2).min(Self::MOST);
        now
    }

    pub async fn wait(&mut self) {
        tokio::time::sleep(self.delay()).await;
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

/// What the guest agent said to a readiness probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pinged {
    /// `PONG`: it is up.
    Pong,
    /// `ERROR`: an agent from before the probe, which is up but runs only
    /// commands.
    Refused,
    /// It closed with nothing said (not up yet, or a helper's early accept).
    Closed,
}

/// Sends the guest agent a readiness probe (`PING`) on `stream`, and reads
/// what it says: no process is forked in the guest for it.
pub async fn ping_guest<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) -> anyhow::Result<Pinged> {
    use pill_proto::vm::exec;
    pill_vm_wire::write_frame(stream, exec::PING, &[]).await?;
    match pill_vm_wire::read_frame(stream).await {
        Ok(Some((exec::PONG, _))) => Ok(Pinged::Pong),
        Ok(Some((exec::ERROR, _))) => Ok(Pinged::Refused),
        Ok(Some((kind, _))) => anyhow::bail!("the guest agent answered a readiness probe with a frame of kind {kind}"),
        Ok(None) => Ok(Pinged::Closed),
        // Reset or cut short while it starts: closed, as far as a probe goes.
        Err(err) if matches!(err.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe) => Ok(Pinged::Closed),
        Err(err) => Err(err.into()),
    }
}

/// The longest one try of [`await_guest`] may take.
pub const GUEST_TRY: std::time::Duration = std::time::Duration::from_secs(5);

/// Waits until the guest agent answers, through streams `connect` opens:
/// a readiness probe (`PING`, answered `PONG` with nothing run) first; an
/// agent that does not know it (it says `ERROR`, or closes without a word)
/// runs `/bin/true` to its exit on a new stream instead, and one that said
/// `ERROR` is not probed again. Between tries, [`Backoff`].
pub async fn await_guest<F, Fut>(mut connect: F, within: std::time::Duration) -> anyhow::Result<()>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<Box<dyn GuestStream>>>,
{
    let until = tokio::time::Instant::now() + within;
    let mut backoff = Backoff::new();
    let mut legacy = false;
    let out_of_time = |last: &str| anyhow::anyhow!("the VM's guest agent did not answer in {} seconds ({last}; its console log says why)", within.as_secs_f32());
    loop {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        let last = match tokio::time::timeout(left.min(GUEST_TRY), answers_once(&mut connect, &mut legacy)).await {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(err)) => format!("{err:#}"),
            Err(_) => "it did not answer in time".to_owned(),
        };
        // Never waits past the time given, and never makes a try with no
        // time left (which would only hide why the last one failed).
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return Err(out_of_time(&last));
        }
        tokio::time::sleep(backoff.delay().min(left)).await;
        if tokio::time::Instant::now() >= until {
            return Err(out_of_time(&last));
        }
    }
}

async fn answers_once<F, Fut>(connect: &mut F, legacy: &mut bool) -> anyhow::Result<()>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<Box<dyn GuestStream>>>,
{
    if !*legacy {
        let mut stream = connect().await?;
        match ping_guest(&mut stream).await? {
            Pinged::Pong => return Ok(()),
            Pinged::Refused => {
                tracing::debug!("the guest agent predates the readiness probe: it runs /bin/true instead");
                *legacy = true;
            }
            Pinged::Closed => {}
        }
    }
    match run_in_guest(connect().await?, &["/bin/true"]).await? {
        0 => Ok(()),
        code => anyhow::bail!("/bin/true exited {code}"),
    }
}

/// A byte stream to the guest agent.
pub trait GuestStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> GuestStream for T {}

/// How long the guest has to write its disks out before the VM sleeps.
pub const SYNC_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// How long the guest has to copy its harness's sessions to its scratch folder
/// as its VM stops, a copy under way among it.
pub const KEEP_GRACE: std::time::Duration = std::time::Duration::from_secs(10);
/// How long as its VM sleeps: with [`SYNC_GRACE`] it is within what a node that
/// stops gives its VMs (`VMS_BOUND`, 7 seconds). Its disk stays: this is for a VM
/// that is stopped without waking again, and most was copied as its harness ended.
pub const KEEP_ASLEEP_GRACE: std::time::Duration = std::time::Duration::from_secs(1);
/// How long once a harness ended: nothing waits for it. A little more than the
/// guest gives itself (`disk_sessions.py`: 65 seconds for another copy to end, a
/// harness's that starts, then 60), which then says why.
pub const KEEP_ENDED_GRACE: std::time::Duration = std::time::Duration::from_secs(130);

/// Has the guest behind `stream` copy the harness sessions on its disk to its
/// scratch folder `tmp`, `first`'s before the others', as the user of the folder
/// `cwd`, its harness's. Let go before its end, what was copied before stays
/// ([`super::sessions::keep_argv`]). What it said of them, if anything: what it
/// set aside.
pub async fn keep_sessions(stream: Box<dyn GuestStream>, tmp: &str, cwd: &str, first: Option<&super::sessions::OnDisk>) -> anyhow::Result<String> {
    let argv = super::sessions::keep_argv(tmp, first);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    match run_in_guest_at(stream, &argv, cwd).await? {
        (0, said) => Ok(said),
        (code, said) => anyhow::bail!("the guest could not copy them all (exit {code}): {said}"),
    }
}

/// Runs `argv` in the guest through `stream`, input empty, to its end: its
/// exit code, or why it did not run.
pub async fn run_in_guest(stream: Box<dyn GuestStream>, argv: &[&str]) -> anyhow::Result<i32> {
    run_in_guest_at(stream, argv, "/").await.map(|(code, _)| code)
}

/// The most that is kept of what a command in the guest says of its errors.
const SAID_MOST: usize = 512;

/// As [`run_in_guest`], in the guest's folder `cwd`, whose owner runs it; and the
/// end of what it said of its errors, on one line: the guest's words, for a log.
async fn run_in_guest_at(mut stream: Box<dyn GuestStream>, argv: &[&str], cwd: &str) -> anyhow::Result<(i32, String)> {
    use pill_proto::vm::exec::{self, Request};
    let request = Request { vm: String::new(), argv: argv.iter().map(|a| (*a).to_owned()).collect(), cwd: cwd.into(), env: Default::default() };
    pill_vm_wire::write_frame(&mut stream, exec::REQUEST, &serde_json::to_vec(&request)?).await?;
    pill_vm_wire::write_frame(&mut stream, exec::STDIN_END, &[]).await?;
    let mut said = Vec::new();
    while let Some((kind, body)) = pill_vm_wire::read_frame(&mut stream).await? {
        match kind {
            exec::EXIT => {
                let exit: exec::Exit = serde_json::from_slice(&body)?;
                let said = String::from_utf8_lossy(&said).trim().replace(char::is_control, " ");
                return Ok((exit.shell_code(), said));
            }
            exec::ERROR => anyhow::bail!("{}", String::from_utf8_lossy(&body)),
            exec::STDERR => {
                said.extend_from_slice(&body);
                said.drain(..said.len().saturating_sub(SAID_MOST));
            }
            _ => {}
        }
    }
    anyhow::bail!("the guest ended the command without its exit")
}

/// A VM that runs.
#[async_trait::async_trait]
pub trait Running: Send + Sync {
    /// Whether it came back from a saved state rather than a cold boot.
    fn restored(&self) -> bool;
    /// Whether this VM's state can be saved (the driver that booted it can):
    /// otherwise sleeping ends it and waking boots it cold.
    fn can_save(&self) -> bool;
    /// Has the guest write its disks out, for at most [`SYNC_GRACE`]: before
    /// it sleeps, whether its state is then saved or not.
    async fn sync(&self) {
        let synced = async { run_in_guest(self.connect().await?, &["/bin/sync"]).await };
        match tokio::time::timeout(SYNC_GRACE, synced).await {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => tracing::info!(error = %err, "the guest's disks could not be written out"),
            Err(_) => tracing::info!("the guest did not write its disks out in time"),
        }
    }
    /// A new stream to the guest agent.
    async fn connect(&self) -> anyhow::Result<Box<dyn GuestStream>>;
    /// The memory the guest may hold, in MB, up to its cap.
    async fn balloon(&self, target_mb: u32) -> anyhow::Result<()>;
    /// Saves its state to `spec.state` and ends its process.
    async fn save(self: Box<Self>) -> anyhow::Result<()>;
    /// Ends it, with nothing saved.
    async fn stop(self: Box<Self>) -> anyhow::Result<()>;
    /// Why it stopped by itself, once it has.
    fn gone(&self) -> Option<String>;
}

#[async_trait::async_trait]
pub trait MicroVmDriver: Send + Sync {
    fn kind(&self) -> VmDriverKind;
    /// What this machine has: the hypervisor, the VMM. The image is the
    /// manager's to look for.
    async fn probe(&self) -> Probe;
    /// Whether a VM's state can be saved and restored; otherwise sleeping
    /// ends it and waking boots it cold.
    fn can_save(&self) -> bool;
    async fn boot(&self, spec: &BootSpec) -> anyhow::Result<Box<dyn Running>>;
    /// What the manager knows that the choice of a driver hangs on: VMs are
    /// awake on the one chosen (it is kept, never switched under them), and
    /// which driver saved the VMs that sleep with a state (preferred, so
    /// they are restored rather than booted cold). Only a [chain] chooses.
    ///
    /// [chain]: super::Chain
    fn steer(&self, _awake: bool, _saved_by: Option<VmDriverKind>) {}
    /// The network process its VMs' network devices run through, when this
    /// driver gives VMs one at all. None: its VMs have loopback only.
    fn net_program(&self) -> Option<PathBuf> {
        None
    }
    /// Whether that process is all its VMs lack for a network: this driver gives
    /// them one through it, and it is not installed here.
    fn net_program_missing(&self) -> bool {
        false
    }
    /// Takes back what VMs that ended left on the machine, if anything is
    /// owed: asked every second, VMs on or off, and never waited for.
    fn tidy(&self) {}
}

/// pill-vm-net, the per-VM network process (`crates/node/vm/net`).
pub fn find_net_program() -> Option<PathBuf> {
    find_program("pill-vm-net", Some("PILL_VM_NET"))
}

/// Where a driver's helper program is.
///
/// A driver made for the node (`::new()`) looks again each time it asks
/// ([`Locate::Search`]): a helper installed while the node runs is found by
/// the next probe (the manager probes every minute), and one removed is
/// missed, without the node starting again. A driver made for a test
/// (`::with(...)`) is given its helper, or none, and never looks on this
/// machine's `PATH` ([`Locate::Fixed`]).
#[derive(Clone)]
pub enum Locate {
    Search(std::sync::Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>),
    Fixed(Option<PathBuf>),
}

impl Locate {
    /// Looks each time with `find`.
    pub fn search(find: impl Fn() -> Option<PathBuf> + Send + Sync + 'static) -> Self {
        Locate::Search(std::sync::Arc::new(find))
    }

    /// Where the program is now, if anywhere.
    pub fn path(&self) -> Option<PathBuf> {
        match self {
            Locate::Search(find) => find(),
            Locate::Fixed(path) => path.clone(),
        }
    }
}

impl std::fmt::Debug for Locate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Locate::Search(_) => f.write_str("Locate::Search"),
            Locate::Fixed(path) => f.debug_tuple("Locate::Fixed").field(path).finish(),
        }
    }
}

/// Where a helper program is: the variable naming it, next to this
/// program, or on `PATH`. `name` is without Windows' `.exe`, which is added
/// there; never with the verbatim prefix a helper would not take.
pub fn find_program(name: &str, var: Option<&str>) -> Option<PathBuf> {
    let named = var.and_then(std::env::var_os).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_owned));
    find_program_in(name, named, beside.as_deref(), std::env::var_os("PATH").as_deref())
}

fn find_program_in(name: &str, named: Option<PathBuf>, beside: Option<&Path>, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if let Some(path) = named {
        return path.is_file().then(|| super::paths::plain(&path));
    }
    let suffix = std::env::consts::EXE_SUFFIX;
    let file = if name.ends_with(suffix) { name.to_owned() } else { format!("{name}{suffix}") };
    if let Some(beside) = beside.map(|dir| super::paths::plain(&dir.join(&file))).filter(|p| p.is_file()) {
        return Some(beside);
    }
    // A `PATH` part that is not a full path is wherever the node happens to
    // run: never looked in for a program it will start.
    std::env::split_paths(path?).filter(|dir| dir.is_absolute()).map(|dir| dir.join(&file)).find(|p| p.is_file())
}

/// Windows' `CREATE_NO_WINDOW` (winbase.h): a console program started by a
/// node that has no console of its own (its service, the desktop app) opens
/// none.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The most bytes a unix socket's path may have here.
pub const SOCKET_PATH_MOST: usize = 103;

pub fn socket_fits(path: &std::path::Path) -> anyhow::Result<()> {
    let len = path.as_os_str().len();
    if len > SOCKET_PATH_MOST {
        anyhow::bail!("the VM's socket path is {len} bytes, over the {SOCKET_PATH_MOST} a unix socket allows: move the node's folder somewhere shorter ({})", path.display());
    }
    Ok(())
}

// The guest agent (`pill_vm_guest`) and its Unix sockets are Unix's.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use pill_proto::vm::exec;

    #[test]
    fn a_backoff_starts_at_2_ms_and_doubles_to_50() {
        let mut backoff = Backoff::new();
        let waits: Vec<u64> = (0..8).map(|_| backoff.delay().as_millis() as u64).collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 50, 50, 50]);
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-vm-state-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_state_is_saved_only_with_its_mark_and_a_half_saved_one_goes() {
        let dir = scratch();
        let state = dir.join("state");
        std::fs::create_dir_all(state.join("nested")).unwrap();
        std::fs::write(state.join("memory-ranges"), b"half").unwrap();
        std::fs::write(state.join("state.json"), b"half").unwrap();
        // No mark: what is there is a save cut short, and goes.
        assert!(discard_partial_state(&state));
        assert!(state.is_dir() && std::fs::read_dir(&state).unwrap().next().is_none());
        assert!(!discard_partial_state(&state), "nothing left to remove");
        // A save that finished: marked whole, and kept.
        std::fs::write(state.join("memory-ranges"), b"whole").unwrap();
        mark_saved(&state).unwrap();
        assert!(state.join(SAVED).exists() && !state.join(format!("{SAVED}.part")).exists());
        assert!(!discard_partial_state(&state));
        assert!(state.join("memory-ranges").exists());
        // Discarded: the mark goes with everything else; the folder stays.
        discard_state(&state);
        assert!(state.is_dir() && std::fs::read_dir(&state).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the last VMM put in its VM's folder: a link for the disk, the state
    /// or `tmp` boots nothing, and one for a log goes without what it leads to.
    #[cfg(unix)]
    #[test]
    fn what_a_vmm_swapped_in_its_folder_is_never_followed_by_the_next_boot() {
        use std::os::unix::fs::symlink;
        let dir = scratch();
        let (instance, outside) = (dir.join("i"), dir.join("outside"));
        for folder in [&instance.join("state"), &instance.join("tmp"), &instance.join("egress"), &outside] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(outside.join("file"), "kept").unwrap();
        std::fs::write(instance.join("overlay.img"), "disk").unwrap();
        std::fs::write(instance.join("console.log"), "said").unwrap();
        let console = instance.join("console.log");
        let look = || nothing_swapped("vm-1", &instance);
        look().unwrap();
        assert_eq!(std::fs::read_to_string(&console).unwrap(), "said", "a log as it should be is kept");
        for (name, target) in [("overlay.img", "file"), ("state", ""), ("tmp", ""), ("egress", "")] {
            let (at, aside) = (instance.join(name), dir.join("aside"));
            std::fs::rename(&at, &aside).unwrap();
            symlink(outside.join(target), &at).unwrap();
            assert_eq!(look().unwrap_err().kind(), std::io::ErrorKind::InvalidData, "{name}");
            std::fs::remove_file(&at).unwrap();
            std::fs::rename(&aside, &at).unwrap();
        }
        for name in WRITTEN {
            let at = instance.join(name);
            let _ = std::fs::remove_file(&at);
            symlink(outside.join("file"), &at).unwrap();
            // Asked of alone, too: a driver opens its log so.
            assert!(open_log(&at).is_err(), "{name}: a link");
            look().unwrap();
            assert!(std::fs::symlink_metadata(&at).is_err(), "{name}: the link is gone");
            let pipe = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
            // SAFETY: mkfifo(3) of a NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
            assert!(open_log(&at).is_err(), "{name}: a pipe nobody reads");
            look().unwrap();
            assert!(std::fs::symlink_metadata(&at).is_err(), "{name}: the pipe is gone");
        }
        assert_eq!(std::fs::read_to_string(outside.join("file")).unwrap(), "kept");
        drop(open_log(&console).unwrap());
        assert!(console.is_file(), "made where there is none");
        // A VM with no network, or whose sockets are elsewhere, has no `egress`.
        std::fs::remove_dir(instance.join("egress")).unwrap();
        look().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_where_the_state_folder_was_is_never_followed() {
        let dir = scratch();
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("keep"), b"not the VM's").unwrap();
        let state = dir.join("state");
        std::os::unix::fs::symlink(&elsewhere, &state).unwrap();
        discard_state(&state);
        assert!(elsewhere.join("keep").exists(), "what the link pointed at is untouched");
        assert!(std::fs::symlink_metadata(&state).unwrap().is_dir(), "a real folder in its place");
        // Nor its mark: a mark left as a link to a file elsewhere is
        // replaced, never written through, and only a folder is marked.
        let outside = dir.join("outside");
        std::fs::write(&outside, b"not the VM's").unwrap();
        std::os::unix::fs::symlink(&outside, state.join(format!("{SAVED}.part"))).unwrap();
        mark_saved(&state).unwrap();
        assert_eq!(std::fs::read(&outside).unwrap(), b"not the VM's");
        assert!(std::fs::symlink_metadata(state.join(SAVED)).unwrap().file_type().is_file());
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(state.join(SAVED)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let linked = dir.join("linked");
        std::os::unix::fs::symlink(&elsewhere, &linked).unwrap();
        assert!(mark_saved(&linked).is_err());
        assert!(!elsewhere.join(SAVED).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Its mark goes where the state is a folder, and nothing goes where a link
    /// put in its place, or in the mark's, leads.
    #[cfg(unix)]
    #[test]
    fn a_mark_is_taken_off_a_state_and_never_off_what_a_link_leads_to() {
        let dir = scratch();
        let (state, outside) = (dir.join("state"), dir.join("outside"));
        unmark(&state).expect("no state, no mark");
        for folder in [&state, &outside] {
            std::fs::create_dir_all(folder).unwrap();
        }
        unmark(&state).expect("no mark");
        std::fs::write(outside.join(SAVED), "").unwrap();
        std::fs::write(state.join("memory-ranges"), "").unwrap();
        std::os::unix::fs::symlink(outside.join(SAVED), state.join(SAVED)).unwrap();
        unmark(&state).unwrap();
        assert!(std::fs::symlink_metadata(state.join(SAVED)).is_err() && state.join("memory-ranges").exists());
        std::fs::remove_dir_all(&state).unwrap();
        std::os::unix::fs::symlink(&outside, &state).unwrap();
        assert!(unmark(&state).is_err());
        assert!(outside.join(SAVED).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What is long over a VM's folder holds up nothing else of the runtime's, not
    /// even where it has one worker: the work here ends only once another task ran.
    /// Where there is no other worker to be had, it is done all the same.
    #[test]
    fn long_work_on_a_folder_holds_no_other_task_up() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let heard = runtime.block_on(async {
            tokio::spawn(async move {
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    let _ = tell.send(());
                });
                aside(|| told.recv_timeout(std::time::Duration::from_secs(20)).is_ok())
            })
            .await
            .unwrap()
        });
        assert!(heard, "another task waited for it");
        assert_eq!(tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async { aside(|| 7) }), 7);
        assert_eq!(aside(|| 7), 7);
    }

    /// The state is emptied while the VMM that writes it may run: one that swaps
    /// it for a link part way has nothing removed from where the link leads.
    #[cfg(unix)]
    #[test]
    fn a_state_swapped_for_a_link_while_it_is_emptied_empties_nothing_else() {
        for (empties, many) in [(discard_state as fn(&Path), STATE_MOST), (clear_state, 1000)] {
            let dir = scratch();
            let (instance, outside) = (dir.join("i"), dir.join("outside"));
            let state = instance.join("state");
            for of in [&state, &outside] {
                for n in 0..many {
                    std::fs::create_dir_all(of.join(format!("d{n}"))).unwrap();
                }
            }
            std::fs::write(state.join(SAVED), "").unwrap();
            let swapping = std::thread::spawn({
                let (state, aside, outside) = (state.clone(), instance.join("aside"), outside.clone());
                move || {
                    // The mark goes first: from then on it is being emptied.
                    while state.join(SAVED).exists() {
                        std::hint::spin_loop();
                    }
                    std::fs::rename(&state, &aside).unwrap();
                    std::os::unix::fs::symlink(&outside, &state).unwrap();
                }
            });
            empties(&state);
            swapping.join().unwrap();
            assert_eq!(std::fs::read_dir(&outside).unwrap().count(), many, "what the link leads to is as it was");
            // And what was held is what was emptied, wherever it was moved to.
            assert_eq!(std::fs::read_dir(instance.join("aside")).unwrap().count(), 0);
            empties(&state);
            assert!(std::fs::symlink_metadata(&state).unwrap().is_dir(), "a folder of its own again");
            assert_eq!(std::fs::read_dir(&outside).unwrap().count(), many);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A VMM that goes on making files in its state, that put a folder there, or
    /// that let nobody open it, is an error soon, never waited out; and once it has
    /// ended, all of it goes.
    #[cfg(unix)]
    #[test]
    fn a_state_that_is_filled_as_it_is_emptied_holds_nobody() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = scratch();
        let state = dir.join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join(SAVED), "").unwrap();
        let (made, done) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let makers: Vec<_> = (0..2)
            .map(|maker| {
                let (state, made, done) = (state.clone(), made.clone(), done.clone());
                std::thread::spawn(move || {
                    for n in 0..1_000_000 {
                        if done.load(Ordering::SeqCst) {
                            break;
                        }
                        let _ = std::fs::write(state.join(format!("{maker}-{n}")), "");
                        made.fetch_add(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        while made.load(Ordering::SeqCst) < 3000 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn({
            let state = state.clone();
            move || tell.send(empty_state(&state))
        });
        let emptied = told.recv_timeout(std::time::Duration::from_secs(10));
        done.store(true, Ordering::SeqCst);
        for maker in makers {
            maker.join().unwrap();
        }
        assert!(emptied.expect("it was waited on").is_err(), "more than any save writes");
        assert!(!state.join(SAVED).exists(), "its mark went all the same");
        // Shut to everyone, it is no way round that: it is not emptied for being so.
        let mode = |mode: u32| std::fs::set_permissions(&state, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o000);
        assert!(empty_state(&state).is_err());
        mode(0o700);
        assert!(std::fs::read_dir(&state).unwrap().count() > STATE_MOST);
        mode(0o000);
        clear_state(&state);
        assert_eq!(std::fs::read_dir(&state).unwrap().count(), 0);
        // Nor is a folder gone into.
        std::fs::create_dir_all(state.join("in").join("deep")).unwrap();
        assert!(empty_state(&state).is_err());
        assert!(state.join("in").join("deep").exists());
        clear_state(&state);
        assert_eq!(std::fs::read_dir(&state).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn agent() -> Box<dyn GuestStream> {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        tokio::spawn(pill_vm_guest::serve(theirs, pill_vm_guest::Runner::default()));
        Box::new(ours)
    }

    /// An agent from before `PING`: any frame but a request is an error;
    /// a request runs to an exit of 0. Counts what it was sent.
    fn legacy_agent(pings: Arc<AtomicUsize>, requests: Arc<AtomicUsize>) -> Box<dyn GuestStream> {
        let (ours, mut theirs) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            match pill_vm_wire::read_frame(&mut theirs).await {
                Ok(Some((exec::REQUEST, _))) => {
                    requests.fetch_add(1, Ordering::SeqCst);
                    while let Ok(Some((kind, _))) = pill_vm_wire::read_frame(&mut theirs).await {
                        if kind == exec::STDIN_END {
                            break;
                        }
                    }
                    let _ = pill_vm_wire::write_frame(&mut theirs, exec::EXIT, br#"{"code":0}"#).await;
                }
                Ok(Some((kind, _))) => {
                    pings.fetch_add(1, Ordering::SeqCst);
                    let _ = pill_vm_wire::write_frame(&mut theirs, exec::ERROR, format!("a frame of kind {kind} came before the request").as_bytes()).await;
                }
                _ => {}
            }
        });
        Box::new(ours)
    }

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn a_current_agent_answers_a_ping_and_nothing_runs() {
        let mut stream = agent();
        assert_eq!(ping_guest(&mut stream).await.unwrap(), Pinged::Pong);
        let opened = Arc::new(AtomicUsize::new(0));
        let counted = opened.clone();
        await_guest(
            move || {
                counted.fetch_add(1, Ordering::SeqCst);
                async { anyhow::Ok(agent()) }
            },
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1, "one stream, one round trip");
    }

    /// An agent the test scripts: to a frame before a request it says
    /// `ERROR` (one from before `PING`) or closes without a word; each
    /// request exits with the next of `codes` (0 once they run out). Counts
    /// both.
    fn scripted_agent(close_on_ping: bool, codes: Arc<std::sync::Mutex<Vec<i32>>>, pings: Arc<AtomicUsize>, requests: Arc<AtomicUsize>) -> Box<dyn GuestStream> {
        let (ours, mut theirs) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            match pill_vm_wire::read_frame(&mut theirs).await {
                Ok(Some((exec::REQUEST, _))) => {
                    requests.fetch_add(1, Ordering::SeqCst);
                    while let Ok(Some((kind, _))) = pill_vm_wire::read_frame(&mut theirs).await {
                        if kind == exec::STDIN_END {
                            break;
                        }
                    }
                    let code = { let mut codes = codes.lock().unwrap(); if codes.is_empty() { 0 } else { codes.remove(0) } };
                    let _ = pill_vm_wire::write_frame(&mut theirs, exec::EXIT, format!(r#"{{"code":{code}}}"#).as_bytes()).await;
                }
                Ok(Some((kind, _))) => {
                    pings.fetch_add(1, Ordering::SeqCst);
                    if !close_on_ping {
                        let _ = pill_vm_wire::write_frame(&mut theirs, exec::ERROR, format!("a frame of kind {kind} came before the request").as_bytes()).await;
                    }
                    // Closing: a clean end of the stream.
                    let _ = tokio::io::AsyncWriteExt::shutdown(&mut theirs).await;
                }
                _ => {}
            }
        });
        Box::new(ours)
    }

    #[tokio::test]
    async fn an_agent_from_before_ping_is_waited_for_with_bin_true_and_not_pinged_again() {
        let (pings, requests) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut stream = legacy_agent(pings.clone(), requests.clone());
        assert_eq!(ping_guest(&mut stream).await.unwrap(), Pinged::Refused);
        let (p, r) = (pings.clone(), requests.clone());
        await_guest(move || { let s = legacy_agent(p.clone(), r.clone()); async move { anyhow::Ok(s) } }, std::time::Duration::from_secs(5)).await.unwrap();
        assert_eq!((pings.load(Ordering::SeqCst), requests.load(Ordering::SeqCst)), (2, 1), "probed, then /bin/true");

        // Not up on the first try (its /bin/true fails): the second try runs
        // /bin/true again, with no PING before it.
        let (pings, requests) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let codes = Arc::new(std::sync::Mutex::new(vec![1]));
        let (p, r, c) = (pings.clone(), requests.clone(), codes.clone());
        await_guest(move || { let s = scripted_agent(false, c.clone(), p.clone(), r.clone()); async move { anyhow::Ok(s) } }, std::time::Duration::from_secs(5)).await.unwrap();
        assert_eq!((pings.load(Ordering::SeqCst), requests.load(Ordering::SeqCst)), (1, 2), "one PING, then /bin/true twice");

        // One that closes on PING without a word: a clean end, said as
        // closed; it is waited for with /bin/true, and probed again on the
        // next try (it may only have been starting).
        let (pings, requests) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let codes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut stream = scripted_agent(true, codes.clone(), pings.clone(), requests.clone());
        assert_eq!(ping_guest(&mut stream).await.unwrap(), Pinged::Closed);
        let codes = Arc::new(std::sync::Mutex::new(vec![1]));
        let (p, r, c) = (pings.clone(), requests.clone(), codes.clone());
        await_guest(move || { let s = scripted_agent(true, c.clone(), p.clone(), r.clone()); async move { anyhow::Ok(s) } }, std::time::Duration::from_secs(5)).await.unwrap();
        assert_eq!((pings.load(Ordering::SeqCst), requests.load(Ordering::SeqCst)), (3, 2), "closed is not refused: probed on each try");

        // One that closes without a word is not up, however long it is
        // given, and the wait ends within the time given.
        let started = std::time::Instant::now();
        let err = await_guest(
            || async {
                let (ours, theirs) = tokio::io::duplex(64);
                drop(theirs);
                anyhow::Ok(Box::new(ours) as Box<dyn GuestStream>)
            },
            std::time::Duration::from_millis(200),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("did not answer"), "{err}");
        assert!(started.elapsed() < std::time::Duration::from_millis(400), "waited {:?}", started.elapsed());
    }

    #[test]
    fn a_searched_helper_is_found_once_it_appears_and_a_fixed_one_never_looks() {
        let dir = std::env::temp_dir().join(format!("pill-locate-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("pill-vm-test");
        let at = dir.clone();
        let search = Locate::search(move || Some(at.join("pill-vm-test")).filter(|p| p.is_file()));
        assert_eq!(search.path(), None);
        std::fs::write(&helper, b"").unwrap();
        assert_eq!(search.path(), Some(helper.clone()));
        std::fs::remove_file(&helper).unwrap();
        assert_eq!(search.path(), None, "a helper taken away is missed");
        // Given none, it stays none whatever is installed.
        std::fs::write(&helper, b"").unwrap();
        assert_eq!(Locate::Fixed(None).path(), None);
        assert_eq!(Locate::Fixed(Some(dir.join("x"))).path(), Some(dir.join("x")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod find_tests {
    use super::*;
    use pill_proto::vm::exec;

    /// A program is found by its plain name whatever the system calls its
    /// file: by its variable, else beside this one, else on `PATH`.
    #[test]
    fn a_program_is_found_by_its_variable_then_beside_then_on_path() {
        let dir = std::env::temp_dir().join(format!("pill-find-{}", uuid::Uuid::new_v4().simple()));
        let file = format!("pill-vm-test{}", std::env::consts::EXE_SUFFIX);
        let (beside, on_path, named) = (dir.join("beside"), dir.join("path"), dir.join("named"));
        for at in [&beside, &on_path, &named] {
            std::fs::create_dir_all(at).unwrap();
            std::fs::write(at.join(&file), b"x").unwrap();
        }
        let path = std::env::join_paths([dir.join("none"), on_path.clone()]).unwrap();
        let find = |named: Option<PathBuf>| find_program_in("pill-vm-test", named, Some(&beside), Some(&path));
        assert_eq!(find(Some(named.join(&file))), Some(named.join(&file)));
        assert_eq!(find(Some(named.join("gone"))), None, "a variable that names nothing is not looked past");
        assert_eq!(find(None), Some(beside.join(&file)));
        std::fs::remove_file(beside.join(&file)).unwrap();
        assert_eq!(find(None), Some(on_path.join(&file)));
        assert_eq!(find_program_in(&file, None, None, Some(&path)), Some(on_path.join(&file)), "named with its suffix already");
        assert_eq!(find_program_in("pill-vm-test", None, None, None), None);
        #[cfg(windows)]
        {
            std::fs::write(beside.join(&file), b"x").unwrap();
            let verbatim = std::fs::canonicalize(&beside).unwrap();
            let found = find_program_in("pill-vm-test", None, Some(&verbatim), None).unwrap();
            assert!(!found.to_string_lossy().starts_with(r"\\?\"), "{}", found.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_is_never_taken_from_a_relative_path_entry() {
        let planted = crate::test_files::Planted::new();
        let good = planted.good();
        let find = |last: Option<&Path>| find_program_in(&planted.command, None, None, Some(&planted.path(last)));
        assert_eq!(find(None), None);
        assert_eq!(find(Some(good)), Some(good.join(&planted.file)));
    }

    /// What the guest says as it copies its sessions is the node's to log: what it set
    /// aside where all went well, and why it ended where it did not.
    #[tokio::test]
    async fn what_a_copy_of_sessions_says_is_told() {
        async fn kept(code: i32, says: &'static str) -> anyhow::Result<String> {
            let (ours, mut theirs) = tokio::io::duplex(1 << 16);
            let guest = async move {
                while let Some((kind, _)) = pill_vm_wire::read_frame(&mut theirs).await.unwrap() {
                    if kind == exec::STDIN_END {
                        break;
                    }
                }
                pill_vm_wire::write_frame(&mut theirs, exec::STDERR, says.as_bytes()).await.unwrap();
                let exit = serde_json::to_vec(&exec::Exit { code, signal: None }).unwrap();
                pill_vm_wire::write_frame(&mut theirs, exec::EXIT, &exit).await.unwrap();
            };
            tokio::join!(keep_sessions(Box::new(ours), "/tmp/vm", "/work", None), guest).0
        }
        assert_eq!(kept(0, "").await.unwrap(), "");
        assert_eq!(kept(0, "pill: muse: set aside 1\n").await.unwrap(), "pill: muse: set aside 1");
        let why = kept(124, "pill: out of time: 60 seconds\n").await.unwrap_err().to_string();
        assert!(why.contains("exit 124") && why.contains("out of time: 60 seconds"), "{why}");
    }
}
