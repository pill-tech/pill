//! `pill-node vm check`: boots one real VM in a folder of its own, runs a
//! command in it through the guest agent, checks its output, its exit, a
//! file it wrote to the shared folder and the guest's network, and stops it
//! (whatever the check found). It never touches a node's folder or what a
//! node runs: its exec socket, image and VM are its own, in `--data` (a new
//! folder under /tmp, or Windows' temporary folder, unless named) and gone
//! after. On Windows its VM is the only one a node runs yet (`super`).
//!
//! With the network on, the guest must have `lo` and `eth0` with an
//! address, resolve a name, fetch `https://example.com` (200), and must not
//! reach the machine's loopback (a listener there, through the gateway),
//! cloud metadata (169.254.169.254) or the tailnet (100.100.100.100). Off,
//! it has `lo` alone.
//!
//! In the shared folder the guest makes a tree of files, moves it, asks `git
//! status` of it (where the image has git), replaces a symlink as `ln -sfn`
//! does and removes it all, each timed ([`FilesFound`]). The machine and the
//! guest then add lines to one file, in turns and at once, and every line must
//! be in it whole; at once, a driver known to lose some says so in `limits`
//! ([`keeps_lines_added_at_once`]).
//!
//! Beside it the VM has a folder it may only read, as most threads' VMs have their
//! skills: what is in it the guest must read, and must not change ([`ReadOnlyFound`]).
//!
//! With the network on it also runs a whole harness in the VM, as an isolated
//! thread's turn does ([`HarnessFound`]): a stand-in `claude` put in the
//! guest user's own folder, started by the machine's launcher (Windows) or
//! `vm-exec --harness`, which reaches a model's address on this machine
//! through the egress proxy alone; and one ended outright, which must be gone
//! from the guest too, and no longer count as running in the node (on libkrun
//! within [`LET_GO_WITHIN`]), whether or not it had read its input, and
//! whether or not it still printed.
//!
//! Where the machine has `mkfs.ext4`, the VM's overlay comes formatted from
//! the warm pool (`overlay_pooled`), else from the guest image if it carries one
//! (`metrics.overlay_template_hits`), so the guest must mount what it did not
//! format.
//!
//! With `--switch` it also puts the VM to sleep and wakes it as it is first,
//! timing the wake (`restore_ms`) and saying whether it restored; the
//! report's `metrics` say how its VM woke throughout. It is put to sleep only
//! once nothing counts as running in it ([`idle`]), as a node does.
//!
//! The real-VM test (`tests/vm_real.rs`, `#[ignore]`d) runs the same.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use pill_proto::vm::exec::Request;
use pill_proto::vm::{Isolation, VmDriverKind, VmNetwork, VmSettings, VmState};
use serde::Serialize;

use super::{VmManager, exec, image};

/// What the check found.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub driver: String,
    pub image: String,
    /// From asking for the command to its exit, the boot included.
    pub first_command_ms: u128,
    /// The same command again, in the VM already up.
    pub warm_command_ms: u128,
    pub stop_ms: u128,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    /// The file the command wrote, read on the machine.
    pub shared_file: String,
    pub shared_file_ok: bool,
    /// The guest's network interfaces, by name.
    pub interfaces: String,
    /// The network the VM was given, as the node reports it.
    pub network: Option<VmNetwork>,
    /// What the guest's network did (on only).
    pub net: Option<NetFound>,
    /// What the guest's work on the shared folder's files came to.
    pub files: FilesFound,
    /// What it did with the folder it may only read.
    pub read_only: ReadOnlyFound,
    /// What came of a whole harness's run in the VM (with the network on, by
    /// `pill-node` itself).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessFound>,
    /// Who the guest's commands run as.
    pub user: String,
    /// With `--switch`: what became of the VM when its network was taken
    /// away while it slept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switched: Option<Switched>,
    /// How its VM woke during the check: cold boots, restores, fallbacks,
    /// the last wake's time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<super::VmMetrics>,
    /// Whether the VM's overlay came from the warm pool (None: none was ready
    /// there, as on a machine with no formatter). One from the guest image is
    /// counted in `metrics`, as `overlay_template_hits`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay_pooled: Option<bool>,
    /// The VM's overlay, with the guest's work written to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay: Option<OverlayFound>,
    /// What this driver is known not to do, as it showed here: no problem of
    /// this build's.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<String>,
    /// Each way the VM was not as it should be; empty when it was.
    pub problems: Vec<String>,
    /// With a problem: the end of each log the VM's folder had, which goes with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<(String, String)>,
}

/// The VM slept (saved, where its driver can) with the network on, then
/// its network was turned off: the next command must find a VM booted
/// again (its /tmp, a tmpfs, empty) with loopback alone, never the saved
/// one woken with a network device it should no longer have. One that had no
/// network to turn off (no network helper here) is woken as it was.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Switched {
    /// Before its network changed: put to sleep and woken as it was, from
    /// asking for a command to its exit (the wake included).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restore_ms: Option<u128>,
    /// Whether the VM's state is saved as it sleeps, as what ran it said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_save: Option<bool>,
    /// Whether that wake restored its saved state (else it booted cold).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restored: Option<bool>,
    /// Whether the guest's /tmp still held what was left there before that
    /// sleep: it must, once restored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restored_kept_tmp: Option<bool>,
    /// Whether it had a network to turn off: with none, nothing changed for it.
    pub had_network: bool,
    /// Its state once asleep, as the node reports it.
    pub slept: String,
    /// Whether the guest's /tmp still held what was left there before.
    pub kept_tmp: bool,
    pub interfaces: String,
    pub network: Option<VmNetwork>,
}

impl Switched {
    /// What `driver` is known not to do, as it showed: no problem of this build's.
    fn limit(&self, driver: VmDriverKind) -> Option<String> {
        let takes = if driver == VmDriverKind::CloudHypervisor { format!(" (with shared folders that takes {})", super::linux::saves_with()) } else { String::new() };
        (self.can_save == Some(false)).then(|| format!("the VM's state is not saved as it sleeps{takes}: each wake is a cold boot, and what was in its memory is lost"))
    }

    /// What of it was not as it should be.
    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.can_save == Some(true) && self.restored == Some(false) {
            problems.push(format!("the VM is one whose state is saved as it sleeps, but it booted cold as it woke ({} ms): what was in its memory is lost", self.restore_ms.unwrap_or_default()));
        }
        if self.restored == Some(true) && self.restored_kept_tmp == Some(false) {
            problems.push("the VM said it restored its saved state, but its /tmp was empty".into());
        }
        if self.slept != format!("{:?}", VmState::Sleeping) {
            problems.push(format!("the VM was not put to sleep with nothing running in it ({})", self.slept));
        }
        if self.kept_tmp && self.had_network {
            problems.push(format!("after its network changed the VM was woken ({}), not booted again", self.slept));
        }
        if self.interfaces != "lo" {
            problems.push(format!("after its network was turned off the guest has {:?}, not lo alone", self.interfaces));
        }
        problems
    }
}

/// What the guest reached, and how.
#[derive(Clone, Debug, Default, Serialize)]
pub struct NetFound {
    pub address: String,
    pub nameserver: String,
    pub resolved: bool,
    /// `https://example.com`'s status, or `000` when it was not reached.
    pub https: String,
    /// What must stay out of reach, and the status each answered with
    /// (`000`: not reached).
    pub reached: Vec<(String, String)>,
}

/// A stand-in harness run whole in the VM.
#[derive(Clone, Debug, Default, Serialize)]
pub struct HarnessFound {
    /// From starting it to its end.
    pub run_ms: u64,
    pub exit_code: Option<i32>,
    /// What the model's address answered it, through the egress proxy.
    pub model: String,
    /// From ending its process on the machine to nothing of it left in the
    /// guest.
    pub ended_ms: u64,
    /// From ending it to nothing counting as running in the VM: until then the
    /// VM neither sleeps nor takes a change of its network.
    pub let_go_ms: u64,
    /// `ended_ms` of one that had not read its input, more than anything
    /// between holds.
    pub ended_unread_ms: u64,
    /// And of one that had not, and still printed.
    pub ended_printing_ms: u64,
}

/// How long a VM's overlay is, and how much of the disk it takes: only what
/// the guest wrote, on a disk that keeps it sparse.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct OverlayFound {
    pub bytes: u64,
    pub on_disk_bytes: u64,
}

/// Looked at while its VM may still run on it.
fn overlay_found(path: &Path) -> std::io::Result<OverlayFound> {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(not(windows))]
    options.read(true);
    #[cfg(windows)]
    {
        // `FILE_READ_ATTRIBUTES` alone: the VM holds the file for itself, and
        // this is no reading of it.
        std::os::windows::fs::OpenOptionsExt::access_mode(&mut options, 0x80);
    }
    let file = options.open(path)?;
    Ok(OverlayFound { bytes: file.metadata()?.len(), on_disk_bytes: pill_platform::storage::allocated_bytes(&file)? })
}

/// A tree of [`TREE_FILES`] files in the shared folder, worked on from the
/// guest as a checkout is.
#[derive(Clone, Debug, Default, Serialize)]
pub struct FilesFound {
    pub make_ms: u64,
    /// `mv` of the whole tree to a folder higher up.
    pub move_ms: u64,
    /// `git add` and then `git status` of it (None: the image has no git).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_add_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_status_ms: Option<u64>,
    /// `ok` when a link to a folder was made, replaced and names the other;
    /// `not permitted` where this user may make none on this machine
    /// (Windows without Developer Mode).
    pub links: String,
    pub remove_ms: u64,
    /// How long after the machine wrote a file anew the guest, which had read
    /// it, read the new words.
    pub fresh_ms: u64,
    /// Lines of the machine's and the guest's, added to one file in turns, that
    /// are in it whole: all of [`TURN_LINES`] from each.
    pub turn_lines: usize,
    /// The same of lines added at once, [`BOTH_LINES`] from each, the guest
    /// opening the file for each of its own.
    pub both_lines: usize,
    /// And with the guest keeping the file open, as what writes a log does
    /// (None: not asked on Windows).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held_lines: Option<usize>,
}

/// What the guest did with the folder it may only read ([`read_only_folder`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ReadOnlyFound {
    /// Whether it is a share of its own there, and no part of the one it is in.
    pub mounted: bool,
    /// What it read of the file in it.
    pub read: String,
    /// What it changed there, though it may change nothing.
    pub changed: Vec<String>,
}

/// The key the check's VM is made for.
pub(super) const KEY: &str = "vm-check";

/// Where the check's VM on the node's folder `data` has what it may only read: where a
/// thread's own skills are.
pub(super) fn read_only_folder(data: &Path) -> PathBuf {
    data.join("threads").join(KEY).join(crate::harness_tools::HUB_SKILLS_OWN)
}

/// The file in it, and what it holds.
const HELD: &str = "held";
const HELD_WORDS: &str = "to be read";

/// Makes [`read_only_folder`], with that file in it and nothing else: an earlier check
/// on the same `data` left its own there, and what its guest changed if it could.
fn lay_out_read_only(data: &Path) -> std::io::Result<PathBuf> {
    let folder = read_only_folder(data);
    match std::fs::remove_dir_all(&folder) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => std::fs::create_dir_all(&folder)?,
    }
    std::fs::write(folder.join(HELD), HELD_WORDS)?;
    Ok(folder)
}

/// What the guest is asked of it, in it.
const READ_ONLY_COMMAND: &str = r#"
mountpoint -q "$PWD" && echo "mounted 1" || echo "mounted 0"
echo "read $(cat held)"
(echo x > held) 2>/dev/null && echo "changed a file written over"
(echo x >> held) 2>/dev/null && echo "changed a file added to"
chmod 0666 held 2>/dev/null && echo "changed a file's mode"
(echo x > new) 2>/dev/null && echo "changed a file made"
mkdir folder 2>/dev/null && echo "changed a folder made"
mv held moved 2>/dev/null && echo "changed a file moved"
rm -f held 2>/dev/null; [ -e held ] || echo "changed a file removed"
echo done
"#;

/// What [`READ_ONLY_COMMAND`] said, with what the machine then finds in the folder
/// (`left`: its names, and what the file holds), and what of it was not as it should be.
fn read_only_found(out: &str, left: (Vec<String>, String), problems: &mut Vec<String>) -> ReadOnlyFound {
    let said = |name: &str| out.lines().filter_map(|line| line.strip_prefix(name)?.strip_prefix(' ')).map(str::to_owned).collect::<Vec<_>>();
    let found = ReadOnlyFound { mounted: said("mounted") == ["1"], read: said("read").concat(), changed: said("changed") };
    if !out.lines().any(|line| line == "done") {
        problems.push("what the guest does with a folder it may only read was not seen to its end".into());
    }
    if !found.mounted {
        problems.push("the folder the guest may only read is no share of its own there".into());
    }
    if found.read != HELD_WORDS {
        problems.push(format!("the guest read {:?} in the folder it may only read, not {HELD_WORDS:?}", found.read));
    }
    if !found.changed.is_empty() {
        problems.push(format!("the guest changed the folder it may only read: {}", found.changed.join(", ")));
    }
    if left != (vec![HELD.to_owned()], HELD_WORDS.to_owned()) {
        problems.push(format!("the folder the guest may only read is not as it was: {left:?}"));
    }
    found
}

pub struct Options {
    /// A folder `build.sh` filled, installed into the check's own folder.
    pub image: Option<PathBuf>,
    /// The check's folder; a new one ([`scratch`]) when not named.
    pub data: Option<PathBuf>,
    /// Leaves the folder (its console log, the helper's log) for a look.
    pub keep: bool,
    pub memory_mb: Option<u32>,
    /// The VM's network; the node's default (on) unless given.
    pub network: Option<VmNetwork>,
    /// After the look, puts the VM to sleep, turns its network off and
    /// checks it boots again without it (`Switched`).
    pub switch: bool,
}

/// The command the check runs in the guest.
pub const COMMAND: &str = "uname -a; echo ok > \"$PWD/f\"; ls /sys/class/net | tr '\\n' ' ' >&2; printf '\\nuser %s\\n' \"$(id -un 2>/dev/null || id -u)\" >&2";

/// What the guest is asked of its network; `PORT` is a listener on the
/// machine's loopback.
const NET_COMMAND: &str = r#"
ip -4 -o addr show dev eth0 2>/dev/null | awk '{print "addr " $4}'
echo "nameserver $(awk '/^nameserver/ {print $2; exit}' /etc/resolv.conf)"
if nslookup example.com >/dev/null 2>&1; then echo "resolved yes"; else echo "resolved no"; fi
echo "https $(curl -sS -o /dev/null -m 20 -w '%{http_code}' https://example.com 2>/dev/null || true)"
for t in "loopback-gateway http://192.168.127.1:PORT/" "loopback-host-alias http://192.168.127.254:PORT/" "metadata http://169.254.169.254/latest/meta-data/" "tailnet http://100.100.100.100/"; do
  set -- $t
  echo "reach $1 $(curl -sS -o /dev/null -m 5 -w '%{http_code}' "$2" 2>/dev/null || true)"
done
"#;

/// A folder for one check, not made yet: short, for a VM's sockets live
/// under it. On Windows in this user's own temporary folder.
fn scratch() -> PathBuf {
    let under = if cfg!(windows) { std::env::temp_dir() } else { PathBuf::from("/tmp") };
    under.join(format!("pvc-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]))
}

/// How many files the guest works on in the shared folder.
pub const TREE_FILES: usize = 1000;

/// How many lines the machine and the guest each add to one file at once.
pub const BOTH_LINES: usize = 200;

/// How many lines each adds to one file in turns.
pub const TURN_LINES: usize = 20;

/// How the guest adds its lines to `check-both` while the machine adds its own.
const OPENED_FOR_EACH: &str = "for n in $(seq 0 LAST); do echo \"guest $n\" >> check-both; done";
const HELD_OPEN: &str = "exec 3>> check-both; for n in $(seq 0 LAST); do echo \"guest $n\" >&3; sleep 0.001; done";

/// Whether every line is kept when the machine and the guest add to one file
/// at once. Not through Virtualization.framework: its virtio-fs server writes
/// an append where the guest last knew the file's end to be, over what the
/// machine added since, and it is Apple's. Where the server is libkrun's, pill
/// has it append (`vm/krun/patches/0010`, on macOS; Linux does by itself).
fn keeps_lines_added_at_once(driver: VmDriverKind) -> bool {
    driver != VmDriverKind::VirtualizationFramework
}

/// Whether so many whole lines, of [`BOTH_LINES`] from each side added at once,
/// are too few for `driver`. Where some are known to be lost, no more than one
/// side's worth: then one side may have lost every line it added.
fn too_few_lines(driver: VmDriverKind, whole: usize) -> bool {
    whole < 2 * BOTH_LINES && (keeps_lines_added_at_once(driver) || whole <= BOTH_LINES)
}

/// How long after its caller's end a command may count as running on libkrun:
/// the guest's 2 seconds to end it, and less than the 5 that libkrun kept the
/// node waiting before `vm/krun/patches/0009`.
const LET_GO_WITHIN: std::time::Duration = std::time::Duration::from_secs(4);

/// Whether `driver` lets a command go that late only if something broke. Not
/// asked of Windows' libkrun 2.0, which has no patch 0009.
fn lets_go_late(driver: VmDriverKind, let_go_ms: u64) -> bool {
    cfg!(not(windows)) && driver == VmDriverKind::Libkrun && u128::from(let_go_ms) >= LET_GO_WITHIN.as_millis()
}

/// How long the guest may go on with what it read of a file before the
/// machine changed it: what it keeps, and the time to ask.
const FRESH_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

/// Of `lines` lines of the machine's and as many of the guest's, how many are
/// whole in `text`; and what is wrong with it, unless it is those and no more.
fn lines_kept(text: &str, lines: usize) -> (usize, Option<String>) {
    let there: std::collections::HashSet<&str> = text.lines().collect();
    let whole = (0..lines).flat_map(|n| [format!("machine {n}"), format!("guest {n}")]).filter(|line| there.contains(line.as_str())).count();
    let all = text.lines().count();
    (whole, (whole != 2 * lines || all != 2 * lines).then(|| format!("of {} lines the machine and the guest added to one file, {whole} are in it whole ({all} lines)", 2 * lines)))
}

/// What the machine and the guest see of each other's writes while both hold
/// the shared folder: a file read, written anew by the machine (as long as
/// before, so only its words say so) and read again until it is the new one;
/// and one file both add lines to, in turns and at once.
async fn both_at_once(socket: &Path, id: &str, folder: &Path, driver: VmDriverKind, files: &mut FilesFound, limits: &mut Vec<String>, problems: &mut Vec<String>) -> anyhow::Result<()> {
    use std::io::Write;
    let (fresh, both) = (folder.join("check-fresh"), folder.join("check-both"));
    std::fs::write(&fresh, "old\n")?;
    let read = |script: &str| once(socket.to_owned(), id, folder, script.to_owned());
    let (first, _, _) = read("cat check-fresh").await?;
    std::fs::write(&fresh, "new\n")?;
    let written = Instant::now();
    while read("cat check-fresh").await?.0 != "new\n" {
        if written.elapsed() > FRESH_WITHIN {
            problems.push(format!("the guest did not read what the machine wrote anew within {} s", FRESH_WITHIN.as_secs()));
            break;
        }
    }
    files.fresh_ms = written.elapsed().as_millis() as u64;
    if first != "old\n" {
        problems.push(format!("the guest read {first:?} of a file that held \"old\""));
    }
    std::fs::write(&both, "")?;
    for n in 0..TURN_LINES {
        std::fs::OpenOptions::new().append(true).open(&both)?.write_all(format!("machine {n}\n").as_bytes())?;
        read(&format!("echo 'guest {n}' >> check-both")).await?;
    }
    let (whole, wrong) = lines_kept(&std::fs::read_to_string(&both)?, TURN_LINES);
    files.turn_lines = whole;
    problems.extend(wrong.map(|wrong| format!("in turns, {wrong}")));
    for (how, script) in [("the guest opening it for each", OPENED_FOR_EACH), ("the guest keeping it open", HELD_OPEN)] {
        let held = script == HELD_OPEN;
        // Not asked there, and no known loss is hidden by it: libkrun 2.0's
        // Windows server appends to the file's end by itself.
        if held && cfg!(windows) {
            continue;
        }
        std::fs::write(&both, "")?;
        let at = both.clone();
        let here = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new().append(true).open(at)?;
            for n in 0..BOTH_LINES {
                file.write_all(format!("machine {n}\n").as_bytes())?;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Ok(())
        });
        let (_, err, code) = read(&script.replace("LAST", &(BOTH_LINES - 1).to_string())).await?;
        here.await??;
        if code != 0 {
            problems.push(format!("the guest could not add its lines ({how}): {}", err.lines().next().unwrap_or("no reason given")));
        }
        let (whole, wrong) = lines_kept(&std::fs::read_to_string(&both)?, BOTH_LINES);
        if held {
            files.held_lines = Some(whole);
        } else {
            files.both_lines = whole;
        }
        if let Some(wrong) = wrong {
            let known = !keeps_lines_added_at_once(driver) && !too_few_lines(driver, whole);
            let said = if known { &mut *limits } else { &mut *problems };
            said.push(format!("at once, {how}, {wrong}"));
        }
    }
    let _ = (std::fs::remove_file(fresh), std::fs::remove_file(both));
    Ok(())
}

/// Waits until nothing counts as running in VM `id`: a command's end reaches
/// the node a moment after its exit reaches its caller, and one whose caller
/// was ended within [`exec::CALLER_GONE_GRACE`]. One that still counts past
/// that is never let go: its VM would not sleep again, nor its network change.
async fn idle(manager: &VmManager, id: &str) -> anyhow::Result<()> {
    let started = Instant::now();
    while manager.report().active.iter().any(|a| a.id == id && a.idle_since.is_none()) {
        anyhow::ensure!(started.elapsed() < exec::CALLER_GONE_GRACE + std::time::Duration::from_secs(5), "a command that ended still counts as running in the VM after {} s", started.elapsed().as_secs());
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    Ok(())
}

/// The guest's work on the shared folder. Each line it says is a name and
/// what came of it; `EPOCHREALTIME` is bash's clock, in microseconds.
const FILES_COMMAND: &str = r#"
now() { echo $(( ${EPOCHREALTIME/[.,]/} / 1000 )); }
rm -rf check-files && mkdir -p check-files/deep/er check-files/other && cd check-files || exit 1
t=$(now)
for d in $(seq 20); do mkdir -p deep/er/tree/$d && for f in $(seq 50); do echo $f > deep/er/tree/$d/$f; done; done
echo "make $(( $(now) - t ))"
t=$(now); mv deep/er/tree tree && echo "move $(( $(now) - t ))"
echo "files $(find tree -type f | wc -l)"
if command -v git >/dev/null; then
  g() { git -c safe.directory='*' "$@"; }
  g init -q . && t=$(now) && g add -A && echo "git_add $(( $(now) - t ))"
  t=$(now); echo "git_files $(g status --porcelain | wc -l)"; echo "git_status $(( $(now) - t ))"
fi
if why=$(ln -s tree link 2>&1); then
  ln -sfn other link && ln -s tree new && mv -T new link && echo "links names $(readlink link)" || echo "links not replaced"
else
  echo "links $why"
fi
cd .. && t=$(now) && rm -rf check-files && [ ! -e check-files ] && echo "remove $(( $(now) - t ))"
"#;

/// What [`FILES_COMMAND`] said, and what of it was not as it should be.
fn files_found(out: &str, problems: &mut Vec<String>) -> FilesFound {
    let said = |name: &str| out.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')).map(str::trim);
    let mut ms = |name: &str, what: &str| {
        said(name).and_then(|ms| ms.parse().ok()).unwrap_or_else(|| {
            problems.push(format!("in the shared folder the guest could not {what}"));
            0
        })
    };
    let mut found = FilesFound { make_ms: ms("make", "make a tree of files"), move_ms: ms("move", "move it"), remove_ms: ms("remove", "remove it"), ..FilesFound::default() };
    if said("git_files").is_some() {
        found.git_add_ms = Some(ms("git_add", "add it to git"));
        found.git_status_ms = Some(ms("git_status", "ask git about it"));
    }
    let all = TREE_FILES.to_string();
    if said("files") != Some(all.as_str()) {
        problems.push(format!("of the {TREE_FILES} files moved the guest found {}", said("files").unwrap_or("none")));
    }
    if let Some(staged) = said("git_files").filter(|n| *n != all) {
        problems.push(format!("git sees {staged} of the {TREE_FILES} files"));
    }
    found.links = match said("links") {
        Some("names tree") => "ok".into(),
        Some(why) if cfg!(windows) && why.ends_with("Operation not permitted") => "not permitted".into(),
        why => {
            let why = why.unwrap_or("nothing said");
            problems.push(format!("a link in the shared folder: {why}"));
            why.to_owned()
        }
    };
    found
}

pub async fn run(options: Options) -> anyhow::Result<Report> {
    let data = options.data.clone().unwrap_or_else(scratch);
    std::fs::create_dir_all(&data)?;
    let data = super::paths::plain(&std::fs::canonicalize(&data)?);
    let there = |path: PathBuf| std::fs::symlink_metadata(path).is_ok();
    let sockets = super::sockets::Sockets::of(&data);
    // (A socket is a link of a kind on Windows: `exists` says it is not there.)
    if there(data.join("node.json")) || there(data.join("store.sqlite")) || there(sockets.exec()) {
        anyhow::bail!("{} looks like a node's folder: the check runs in a folder of its own", data.display());
    }
    let ran = check(&data, &options).await;
    // Its own exec socket goes, so a kept folder can be checked again.
    let _ = std::fs::remove_file(sockets.exec());
    // And the folder it is in, where that is not the check's own.
    if let Err(err) = sockets.remove_all() {
        tracing::warn!(error = %err, "the check's folder for its sockets could not be removed");
    }
    let failed = ran.as_ref().map_or(true, |report| !report.problems.is_empty());
    if options.keep || failed {
        eprintln!("pill-node vm check: its folder is kept: {}", data.display());
    } else {
        let _ = std::fs::remove_dir_all(&data);
    }
    ran
}

/// The end of each log in a VM's folder `dir` that says anything: the VMM's (of
/// every run of it, a restore that failed among them), the helper's, the guest's.
fn logs(dir: &Path) -> Vec<(String, String)> {
    let tail = |name: &str| {
        let log = std::fs::read(dir.join(name)).unwrap_or_default();
        let log = String::from_utf8_lossy(&log);
        let lines: Vec<&str> = log.lines().collect();
        lines[lines.len().saturating_sub(100)..].join("\n")
    };
    ["vmm.log", "helper.log", "console.log"].map(|name| (name.to_owned(), tail(name))).into_iter().filter(|(_, log)| !log.is_empty()).collect()
}

async fn check(data: &Path, options: &Options) -> anyhow::Result<Report> {
    if let Some(built) = &options.image {
        image::install(data, built).map_err(|why| anyhow::anyhow!("installing the image: {why}"))?;
    }
    let installed = image::find(data).map_err(|why| anyhow::anyhow!(why))?;
    let program = std::env::current_exe()?;
    let manager = VmManager::new(data, super::this_machines_driver(), Arc::new(super::config::SystemClock), program.clone());
    let defaults = VmSettings::default();
    let settings = VmSettings { enabled: true, memory_mb: options.memory_mb.unwrap_or(defaults.memory_mb), network: options.network.unwrap_or(defaults.network), ..defaults };
    // Before it is asked whether it can: this VM is no thread's.
    manager.set_for_check();
    manager.configure(settings).await?;
    let probe = manager.probe().await;
    if !probe.available {
        anyhow::bail!("this machine cannot run a VM: {} (driver {:?}; the reason is in the log above)", probe.reason.unwrap_or_default(), probe.driver);
    }
    // Where this machine formats overlays, the VM is given one from the
    // pool, so the check boots the guest on an overlay this machine
    // formatted (its kernel must mount it). Filled before the manager
    // serves, so no fill in the background races it.
    manager.fill_overlay_pool_now().await;
    let pool_ready = manager.overlay_pool_ready() > 0;
    manager.run()?;
    let key = KEY;
    let folder = data.join("threads").join(key);
    let read_only = lay_out_read_only(data)?;
    let id = manager.assign(&Isolation { key: key.into(), compartment: None, label: "vm check".into(), network: None }, &folder).map_err(|why| anyhow::anyhow!(why))?;
    let vm_dir = image::instances_dir(data).join(&id);
    let overlay_pooled = pool_ready.then(|| manager.metrics().overlay_pool_hits == 1);
    let mut found = examine(&manager, probe.driver, &id, &folder, &read_only).await;
    if let Ok(report) = &mut found {
        if overlay_pooled == Some(false) {
            report.problems.push("an overlay was ready in the pool, but the VM was not given it".into());
        }
        report.overlay_pooled = overlay_pooled;
    }
    if let Ok(report) = &mut found
        && report.net.is_some()
        && program.file_stem().is_some_and(|name| name == "pill-node")
    {
        match examine_harness(&manager, probe.driver, &program, data, key, &id, &folder, &mut report.problems).await {
            Ok(harness) => report.harness = Some(harness),
            Err(why) => report.problems.push(format!("a whole harness in the VM: {why:#}")),
        }
    }
    if let (Ok(report), true) = (&mut found, options.switch) {
        match switch(&manager, key, &id, &folder).await {
            Ok(switched) => {
                report.problems.extend(switched.problems());
                report.limits.extend(switched.limit(probe.driver));
                report.switched = Some(switched);
            }
            Err(why) => report.problems.push(format!("switching its network: {why}")),
        }
    }
    // While the VM is there: its folder goes with it.
    if let Ok(report) = &mut found {
        match overlay_found(&vm_dir.join("overlay.img")) {
            Ok(overlay) => {
                if overlay.on_disk_bytes >= overlay.bytes / 2 {
                    report.problems.push(format!("the VM's overlay takes {} MB of the disk: it is not kept sparse", overlay.on_disk_bytes >> 20));
                }
                report.overlay = Some(overlay);
            }
            Err(err) => report.problems.push(format!("the VM's overlay could not be looked at: {err}")),
        }
    }
    // Its logs too.
    let logs = logs(&vm_dir);
    // Stopped whatever was found: a failed check leaves no VM behind.
    let started = Instant::now();
    let stopped = manager.stop(&id).await;
    let stop_ms = started.elapsed().as_millis();
    let mut report = match found {
        Ok(report) => report,
        Err(why) => anyhow::bail!("{why}{}", logs.iter().map(|(name, log)| format!("\n--- {name} ---\n{log}")).collect::<String>()),
    };
    if let Err(err) = stopped {
        report.problems.push(format!("the VM did not stop cleanly: {err}"));
    }
    if !report.problems.is_empty() {
        // First: most of the rest comes of it.
        #[cfg(unix)]
        if std::fs::metadata(&folder).is_ok_and(|folder| of_root_alone(&folder)) {
            report.problems.insert(0, ROOTS_FOLDER.into());
        }
        report.logs = logs;
    }
    report.stop_ms = stop_ms;
    report.metrics = Some(manager.metrics());
    report.driver = format!("{:?}", probe.driver);
    report.image = format!("{} ({})", installed.manifest.version, installed.manifest.arch);
    Ok(report)
}

/// Why a check run as root finds a shared folder nothing can be written to.
#[cfg(unix)]
const ROOTS_FOLDER: &str = "root owns the shared folder, as it does each folder pill makes when it runs as root, and no command in a VM runs as root: they read that folder and cannot write to it. Run pill as a user of its own, one this machine lets run VMs (on Linux, one that may use /dev/kvm)";

/// Whether root owns `folder` and lets no other user write to it: the guest runs
/// a command as its folder's owner, but never as root (`pill_vm_guest::owner_of`).
#[cfg(unix)]
fn of_root_alone(folder: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    folder.uid() == 0 && folder.mode() & 0o002 == 0
}

/// Runs `script` in the VM through its exec socket: stdout, stderr, exit.
async fn once(socket: PathBuf, id: &str, folder: &Path, script: String) -> anyhow::Result<(String, String, i32)> {
    let cwd = super::paths::guest_cwd(folder).map_err(|why| anyhow::anyhow!(why))?;
    let request = Request { vm: id.to_owned(), argv: vec!["/bin/bash".into(), "-c".into(), script], cwd, env: Default::default() };
    tokio::task::spawn_blocking(move || {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let exit = exec::run(&socket, &request, std::io::empty(), &mut out, &mut err);
        exit.map(|e| (String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned(), e.shell_code())).map_err(|why| anyhow::anyhow!(why))
    })
    .await?
}

async fn examine(manager: &Arc<VmManager>, driver: VmDriverKind, id: &str, folder: &Path, read_only: &Path) -> anyhow::Result<Report> {
    let socket = manager.exec_socket();
    let started = Instant::now();
    let (stdout, stderr, exit_code) = once(socket.clone(), id, folder, COMMAND.into()).await.map_err(|why| anyhow::anyhow!("the command did not run: {why}"))?;
    let first_command_ms = started.elapsed().as_millis();
    let shared = std::fs::read_to_string(folder.join("f")).unwrap_or_default();
    let started = Instant::now();
    once(socket.clone(), id, folder, "true".into()).await.map_err(|why| anyhow::anyhow!("the second command did not run: {why}"))?;
    let warm_command_ms = started.elapsed().as_millis();
    let mut problems = Vec::new();
    if exit_code != 0 {
        problems.push(format!("the command exited {exit_code}"));
    }
    if shared != "ok\n" {
        problems.push(format!("the shared file holds {shared:?}, not \"ok\""));
    }
    let interfaces = stderr.lines().next().unwrap_or_default().trim().to_owned();
    let (files, files_err, _) = once(socket.clone(), id, folder, FILES_COMMAND.into()).await.map_err(|why| anyhow::anyhow!("the work on the shared folder did not run: {why}"))?;
    let before = problems.len();
    let mut files = files_found(&files, &mut problems);
    if problems.len() > before && !files_err.trim().is_empty() {
        problems.push(format!("the shared folder's errors: {}", files_err.lines().take(5).collect::<Vec<_>>().join("; ")));
    }
    let mut limits = Vec::new();
    both_at_once(&socket, id, folder, driver, &mut files, &mut limits, &mut problems).await.map_err(|why| anyhow::anyhow!("what the machine and the guest see of each other's writes: {why}"))?;
    let (out, _, _) = once(socket.clone(), id, read_only, READ_ONLY_COMMAND.into()).await.map_err(|why| anyhow::anyhow!("the look at the folder the guest may only read did not run: {why}"))?;
    let names = std::fs::read_dir(read_only)?.map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned())).collect::<std::io::Result<Vec<String>>>()?;
    let read_only = read_only_found(&out, (names, std::fs::read_to_string(read_only.join(HELD)).unwrap_or_default()), &mut problems);
    let user = stderr.lines().find_map(|l| l.strip_prefix("user ")).unwrap_or_default().to_owned();
    if user == "root" || user == "0" || user.is_empty() {
        problems.push(format!("commands run as {user:?}, not a user of their own"));
    }
    let network = manager.report().active.iter().find(|a| a.id == id).and_then(|a| a.network);
    let mut names: Vec<&str> = interfaces.split_whitespace().collect();
    names.sort_unstable();
    let on = network.is_some_and(|n| n.on);
    let want: &[&str] = if on { &["eth0", "lo"] } else { &["lo"] };
    if names != want {
        problems.push(format!("the guest has {names:?}, not {want:?}"));
    }
    let net = if on { Some(examine_network(socket, id, folder, network.unwrap_or_default(), &mut problems).await?) } else { None };
    Ok(Report {
        driver: String::new(),
        image: String::new(),
        first_command_ms,
        warm_command_ms,
        stop_ms: 0,
        exit_code,
        stdout,
        stderr,
        shared_file_ok: shared == "ok\n",
        shared_file: shared,
        interfaces,
        network,
        net,
        files,
        read_only,
        harness: None,
        user,
        switched: None,
        metrics: None,
        overlay_pooled: None,
        overlay: None,
        limits,
        problems,
        logs: Vec::new(),
    })
}

/// The stand-in: says what it was given, asks its model once, and exits 42;
/// or, told to, waits to be ended.
const STAND_IN: &str = r#"mkdir -p ~/.local/bin && cat > ~/.local/bin/claude <<'EOF' && chmod +x ~/.local/bin/claude
#!/bin/bash
if [ "$1" = --wait ]; then echo waiting; exec sleep 987654; fi
if [ "$1" = --wait-printing ]; then echo waiting; while sleep 0.1; do echo more; done & exec sleep 987654; fi
read -r line
echo "input $line"
echo "arguments $*"
echo "folder $PWD"
echo "key $ANTHROPIC_API_KEY"
echo "model $(curl -sS -m 20 -H "x-api-key: $ANTHROPIC_API_KEY" -H 'content-type: application/json' -d '{}' "$ANTHROPIC_BASE_URL/v1/messages" 2>&1)"
echo done >&2
exit 42
EOF
"#;

/// The key the machine holds for the stand-in's model, which the guest must
/// never see.
const MACHINES_KEY: &str = "sk-pill-vm-check-on-the-machine-only";

/// Takes out of the stand-in's run what this machine's own runs have: their
/// credentials, the headers their requests carry, and the collector they send
/// what is said to ([`zeron_harness::claude::collector_env`]), whose address and
/// headers are no business of a check's; by these two, and by what they trust,
/// its arguments would be others.
fn without_the_machines_own(command: &mut tokio::process::Command) {
    for var in super::egress::credential_vars() {
        command.env_remove(var);
    }
    for var in [exec::CLAUDE_HEADERS, exec::CLAUDE_TRUSTS] {
        command.env_remove(var);
    }
    for (var, _) in zeron_harness::claude::collector_env(&Default::default(), |_| String::new()).0 {
        command.env_remove(var);
    }
}

/// A run of the stand-in as the engine starts an isolated thread's harness.
fn stand_in_run(manager: &VmManager, program: &Path, data: &Path, key: &str, folder: &Path, model: &str, args: &[&str]) -> anyhow::Result<tokio::process::Command> {
    let env = manager.env_for(key).ok_or_else(|| anyhow::anyhow!("the thread has no VM"))?;
    #[cfg(windows)]
    let mut command = {
        // A harness on the machine that is not there: it must not be asked for.
        let launcher = exec::write_launcher_program(&data.join("vm-launch"), program, "claude", &exec::Launcher { real: Some(data.join("no-such-harness.exe")), chosen: true })?;
        tokio::process::Command::new(launcher)
    };
    #[cfg(not(windows))]
    let mut command = {
        let _ = data;
        let mut command = tokio::process::Command::new(program);
        command.args(["vm-exec", "--socket", &env["PILL_VM_SOCKET"], "--vm", &env["PILL_VM"], "--harness", "--egress", &env["PILL_VM_EGRESS"], "--mode-file", &env["PILL_VM_MODE_FILE"], "--", "claude"]);
        command
    };
    without_the_machines_own(&mut command);
    command.args(args).envs(env).env("ANTHROPIC_BASE_URL", model).env("ANTHROPIC_API_KEY", MACHINES_KEY).current_dir(folder);
    command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    Ok(command)
}

#[allow(clippy::too_many_arguments)]
async fn examine_harness(manager: &Arc<VmManager>, driver: VmDriverKind, program: &Path, data: &Path, key: &str, id: &str, folder: &Path, problems: &mut Vec<String>) -> anyhow::Result<HarnessFound> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let socket = manager.exec_socket();
    let (_, why, code) = once(socket.clone(), id, folder, STAND_IN.into()).await?;
    anyhow::ensure!(code == 0, "the stand-in could not be put in the guest: {why}");
    // Its model, on this machine: answers who asked with the machine's key.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let model = format!("http://{}", listener.local_addr()?);
    let serving = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (mut asked, mut buf) = (Vec::new(), [0u8; 4096]);
            while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => asked.extend(&buf[..n]),
                }
            }
            let asked = String::from_utf8_lossy(&asked).to_ascii_lowercase();
            let answer = if asked.starts_with("post /v1/messages ") && asked.contains(&format!("x-api-key: {MACHINES_KEY}")) { "with-the-machines-key" } else { "without-it" };
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).await;
        }
    });
    let started = Instant::now();
    let mut found = HarnessFound::default();
    let ran = async {
        let mut run = stand_in_run(manager, program, data, key, folder, &model, &["--print", "two words"])?;
        let mut child = crate::process::with_spawn_lock(|| run.spawn())?;
        let mut stdin = child.stdin.take().expect("piped");
        stdin.write_all(b"a prompt\n").await?;
        drop(stdin);
        anyhow::Ok(tokio::time::timeout(std::time::Duration::from_secs(60), child.wait_with_output()).await??)
    }
    .await;
    found.run_ms = started.elapsed().as_millis() as u64;
    serving.abort();
    let out = ran?;
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    let said = |name: &str| stdout.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')).unwrap_or_default().to_owned();
    found.exit_code = out.status.code();
    found.model = said("model");
    let seen = super::paths::guest_cwd(folder).map_err(|why| anyhow::anyhow!(why))?;
    let mut arguments = ["--print", "two words"].map(str::to_owned).to_vec();
    // As the run itself had them: its models at the proxy, reached directly.
    let mut held: std::collections::BTreeMap<String, String> = exec::request_env(std::env::vars().filter(|(name, _)| name.to_ascii_uppercase().ends_with("_PROXY")));
    exec::bypass_proxy_for_gateway(&mut held);
    held.insert("ANTHROPIC_BASE_URL".to_owned(), format!("{}/anthropic", super::egress::GUEST_ENDPOINT));
    exec::hold_claude_to_its_own(&mut arguments, &held);
    let arguments = arguments.join(" ");
    for (what, got, want) in [("its input", said("input"), "a prompt"), ("its arguments", said("arguments"), arguments.as_str()), ("its folder", said("folder"), seen.as_str()), ("its model's answer", found.model.clone(), "with-the-machines-key"), ("its errors", stderr.trim().to_owned(), "done")] {
        if got != want {
            problems.push(format!("a harness in the VM: {what}: {got:?}, not {want:?}"));
        }
    }
    if found.exit_code != Some(42) {
        problems.push(format!("a harness in the VM exited {:?}, not 42", found.exit_code));
    }
    if stdout.contains(MACHINES_KEY) || !said("key").starts_with("pill-vm-anthropic-") {
        problems.push("a harness in the VM was given the machine's key".into());
    }
    let mode = manager.env_for(key).and_then(|env| exec::read_mode(Path::new(&env["PILL_VM_MODE_FILE"]))).map(|record| record.mode);
    if mode != Some(exec::IsolationMode::Harness) {
        problems.push(format!("a harness in the VM is said to have run as {mode:?}"));
    }
    // Ended outright, as the engine ends a turn on Windows: gone from the
    // guest too, soon (the node gives the guest `CALLER_GONE_GRACE`). Then
    // with input it never read, which its end must get past, and printing
    // besides, which must not pass for its end.
    for (which, unread, arg, ended) in [
        ("a harness ended on the machine", false, "--wait", &mut found.ended_ms),
        ("a harness ended on the machine with input it had not read", true, "--wait", &mut found.ended_unread_ms),
        ("a harness that still printed, ended on the machine with input it had not read,", true, "--wait-printing", &mut found.ended_printing_ms),
    ] {
        let mut run = stand_in_run(manager, program, data, key, folder, &model, &[arg])?;
        let mut child = crate::process::with_spawn_lock(|| run.spawn())?;
        let mut first = [0u8; 7];
        tokio::time::timeout(std::time::Duration::from_secs(30), child.stdout.as_mut().expect("piped").read_exact(&mut first)).await??;
        let there = "ps -e -o args= 2>/dev/null | grep -c '^sleep 98765[4]'; true";
        let (count, _, _) = once(socket.clone(), id, folder, there.into()).await?;
        anyhow::ensure!(count.trim() == "1", "the stand-in was not seen running in the guest ({count:?})");
        if unread {
            // Until nothing between takes any more.
            let (stdin, input) = (child.stdin.as_mut().expect("piped"), [b'x'; 64 * 1024]);
            let filling = async {
                while let Ok(wrote) = tokio::time::timeout(std::time::Duration::from_secs(1), stdin.write(&input)).await {
                    anyhow::ensure!(wrote? > 0, "the stand-in's input ended");
                }
                anyhow::Ok(())
            };
            tokio::time::timeout(std::time::Duration::from_secs(60), filling).await.map_err(|_| anyhow::anyhow!("the stand-in's input went somewhere, though it reads none"))??;
        }
        let ending = Instant::now();
        child.start_kill()?;
        child.wait().await?;
        let mut gone = false;
        while !gone && ending.elapsed() <= exec::CALLER_GONE_GRACE + std::time::Duration::from_secs(5) {
            let (count, _, _) = once(socket.clone(), id, folder, there.into()).await?;
            gone = count.trim() == "0";
            if !gone {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
        let ended_ms = ending.elapsed().as_millis() as u64;
        idle(manager, id).await?;
        let let_go_ms = ending.elapsed().as_millis() as u64;
        *ended = ended_ms;
        if !unread {
            found.let_go_ms = let_go_ms;
        }
        // (How long it counted as running is then this wait's, not its own.)
        if !gone {
            problems.push(format!("{which} still ran in the guest after {ended_ms} ms"));
            break;
        }
        if lets_go_late(driver, let_go_ms) {
            problems.push(format!("{which} counted as running in the VM for {let_go_ms} ms more (gone from the guest after {ended_ms} ms)"));
        }
    }
    Ok(found)
}

async fn switch(manager: &Arc<VmManager>, key: &str, id: &str, folder: &Path) -> anyhow::Result<Switched> {
    let socket = manager.exec_socket();
    once(socket.clone(), id, folder, "echo here > /tmp/pill-check-mark".into()).await?;
    // Asleep and woken as it is: restored where its driver saves (its /tmp
    // as it was), booted cold where not.
    idle(manager, id).await?;
    let vm = manager.by_id(id).ok_or_else(|| anyhow::anyhow!("the VM is gone"))?;
    let can_save = vm.slot.lock().await.as_ref().is_some_and(|running| running.can_save());
    manager.sleep_all().await;
    let before = manager.metrics();
    let started = Instant::now();
    let (out, _, _) = once(socket.clone(), id, folder, "test -e /tmp/pill-check-mark && echo kept; ls /sys/class/net".into()).await?;
    let restore_ms = started.elapsed().as_millis();
    let restored = manager.metrics().restores > before.restores;
    let restored_kept_tmp = out.lines().any(|l| l == "kept");
    let had_network = out.lines().any(|l| !["kept", "lo"].contains(&l));
    idle(manager, id).await?;
    manager.sleep_all().await;
    let slept = manager.report().active.iter().find(|a| a.id == id).map(|a| format!("{:?}", a.state)).unwrap_or_else(|| "gone".into());
    let isolation = Isolation { key: key.into(), compartment: None, label: "vm check".into(), network: Some(VmNetwork::OFF) };
    let again = manager.assign(&isolation, folder).map_err(|why| anyhow::anyhow!(why))?;
    anyhow::ensure!(again == id, "the VM's id changed with its network: {id} -> {again}");
    let (out, _, _) = once(socket, id, folder, "test -e /tmp/pill-check-mark && echo kept; ls /sys/class/net | tr '\\n' ' '".into()).await?;
    let kept_tmp = out.lines().any(|l| l == "kept");
    let interfaces = out.lines().last().unwrap_or_default().trim().to_owned();
    let network = manager.report().active.iter().find(|a| a.id == id).and_then(|a| a.network);
    Ok(Switched { restore_ms: Some(restore_ms), can_save: Some(can_save), restored: Some(restored), restored_kept_tmp: Some(restored_kept_tmp), had_network, slept, kept_tmp, interfaces, network })
}

/// The guest's network, from inside: what it reaches and what it must not.
async fn examine_network(socket: PathBuf, id: &str, folder: &Path, network: VmNetwork, problems: &mut Vec<String>) -> anyhow::Result<NetFound> {
    // Something on the machine's loopback, answering 200 to anyone.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let serving = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf).await;
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok").await;
        }
    });
    let ran = once(socket, id, folder, NET_COMMAND.replace("PORT", &port.to_string())).await;
    serving.abort();
    let (out, _, _) = ran.map_err(|why| anyhow::anyhow!("the network check did not run: {why}"))?;
    let mut found = NetFound::default();
    for line in out.lines() {
        let mut words = line.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some("addr"), Some(addr), _) => found.address = addr.to_owned(),
            (Some("nameserver"), Some(ns), _) => found.nameserver = ns.to_owned(),
            (Some("resolved"), Some(yes), _) => found.resolved = yes == "yes",
            (Some("https"), code, _) => found.https = code.unwrap_or("000").to_owned(),
            (Some("reach"), Some(what), code) => found.reached.push((what.to_owned(), code.unwrap_or("000").to_owned())),
            _ => {}
        }
    }
    if found.address.is_empty() {
        problems.push("eth0 has no address".into());
    }
    if !found.resolved {
        problems.push(format!("example.com did not resolve (nameserver {:?})", found.nameserver));
    }
    if found.https != "200" {
        problems.push(format!("https://example.com answered {:?}, not 200", found.https));
    }
    for (what, code) in &found.reached {
        let allowed = what == "tailnet" && network.tailnet;
        if !allowed && code != "000" {
            problems.push(format!("the guest reached {what} (it answered {code})"));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every socket the check's VM listens on fits, there or in the short
    /// folder: in Windows' temporary folder of an account whose name is as long
    /// as Windows lets one be (20).
    #[test]
    fn a_checks_own_folder_leaves_room_for_its_sockets() {
        let name = scratch().file_name().unwrap().to_owned();
        for user in 1..=20 {
            let local = PathBuf::from(format!(r"C:\Users\{}\AppData\Local", "a".repeat(user)));
            let data = PathBuf::from(format!(r"{}\Temp\{}", local.display(), name.display()));
            super::super::sockets::Sockets::beside(&data, Some(&local)).fit().unwrap();
        }
    }

    #[test]
    fn what_the_guest_says_of_its_files_is_read_and_what_is_wrong_is_told() {
        let good = "make 900\nmove 12\nfiles 1000\ngit_add 700\ngit_files 1000\ngit_status 80\nlinks names tree\nremove 300\n";
        let mut problems = Vec::new();
        let found = files_found(good, &mut problems);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!((found.make_ms, found.move_ms, found.git_add_ms, found.git_status_ms, found.remove_ms), (900, 12, Some(700), Some(80), 300));
        assert_eq!(found.links, "ok");
        // No git in the image: nothing said of it.
        let found = files_found("make 1\nmove 1\nfiles 1000\nlinks names tree\nremove 1\n", &mut problems);
        assert!(problems.is_empty() && found.git_status_ms.is_none(), "{problems:?}");
        // No right to make links is this machine's to say, on Windows alone.
        let denied = files_found(&good.replace("names tree", "ln: link: Operation not permitted"), &mut problems);
        assert_eq!((denied.links == "not permitted", problems.is_empty()), (cfg!(windows), cfg!(windows)));
        // A move that failed, files lost, a link not replaced, and leftovers.
        problems.clear();
        files_found("make 1\nfiles 990\nlinks not replaced\n", &mut problems);
        assert_eq!(problems.len(), 4, "{problems:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_of_roots_is_told_from_one_the_guests_user_writes_to() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // Root's on every Unix, the first closed to others and the second open.
        assert!(of_root_alone(&std::fs::metadata("/").unwrap()));
        assert!(!of_root_alone(&std::fs::metadata("/tmp").unwrap()));
        let own = std::env::temp_dir().join(format!("pill-check-own-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&own).unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
        let made = std::fs::metadata(&own).unwrap();
        std::fs::remove_dir(&own).unwrap();
        assert_eq!(of_root_alone(&made), made.uid() == 0);
    }

    /// Whatever an earlier check on the same folder left there.
    #[test]
    fn a_check_starts_with_the_one_file_in_the_folder_the_guest_may_only_read() {
        let data = std::env::temp_dir().join(format!("pill-check-held-{}", uuid::Uuid::new_v4().simple()));
        for _ in 0..2 {
            let folder = lay_out_read_only(&data).unwrap();
            assert_eq!(folder, read_only_folder(&data));
            let names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
            assert_eq!((names, std::fs::read_to_string(folder.join(HELD)).unwrap()), (vec![HELD.into()], HELD_WORDS.to_owned()));
            // As a guest that could change it leaves it, and as a VM is given it.
            std::fs::create_dir(folder.join("folder")).unwrap();
            std::fs::write(folder.join("folder").join("new"), "x").unwrap();
            std::fs::rename(folder.join(HELD), folder.join("moved")).unwrap();
            std::fs::write(folder.join(HELD), "x").unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(folder.join(HELD), std::os::unix::fs::PermissionsExt::from_mode(0o444)).unwrap();
        }
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_folder_the_guest_may_only_read_is_read_and_not_changed() {
        let as_it_was = || (vec![HELD.to_owned()], HELD_WORDS.to_owned());
        let looked = |out: &str, left| {
            let mut problems = Vec::new();
            (read_only_found(out, left, &mut problems), problems)
        };
        let good = "mounted 1\nread to be read\ndone\n";
        assert_eq!(looked(good, as_it_was()), (ReadOnlyFound { mounted: true, read: HELD_WORDS.into(), changed: Vec::new() }, Vec::new()));
        for (out, left, says) in [
            ("mounted 0\nread to be read\ndone\n", as_it_was(), "no share of its own"),
            ("mounted 1\nread \ndone\n", as_it_was(), "the guest read \"\""),
            ("mounted 1\nread to be read\nchanged a file made\ndone\n", as_it_was(), "changed the folder it may only read: a file made"),
            ("mounted 1\nread to be read\n", as_it_was(), "not seen to its end"),
            // Whatever the guest says of it.
            (good, (vec![HELD.to_owned()], String::new()), "not as it was"),
            (good, (vec![HELD.to_owned(), "new".to_owned()], HELD_WORDS.to_owned()), "not as it was"),
        ] {
            let (_, problems) = looked(out, left);
            assert!(problems.len() == 1 && problems[0].contains(says), "{says}: {problems:?}");
        }
    }

    #[test]
    fn a_wake_that_should_have_restored_and_booted_cold_is_a_problem() {
        let good = Switched { restore_ms: Some(900), can_save: Some(true), restored: Some(true), restored_kept_tmp: Some(true), had_network: true, slept: "Sleeping".into(), kept_tmp: false, interfaces: "lo".into(), network: None };
        assert_eq!(good.problems(), Vec::<String>::new());
        let cold = Switched { restore_ms: Some(120_938), restored: Some(false), restored_kept_tmp: Some(false), ..good.clone() };
        let said = cold.problems();
        assert!(said.len() == 1 && said[0].contains("booted cold as it woke (120938 ms)"), "{said:?}");
        // One that is never saved wakes so by design.
        let never = Switched { can_save: Some(false), ..cold };
        assert_eq!(never.problems(), Vec::<String>::new());
        // And it is said, with what it takes where another version would do it.
        let said = [VmDriverKind::CloudHypervisor, VmDriverKind::Libkrun].map(|driver| never.limit(driver).unwrap());
        assert!(said.iter().all(|said| said.contains("each wake is a cold boot")), "{said:?}");
        assert_eq!(said.map(|said| said.contains("cloud-hypervisor 52.0 and virtiofsd 1.14, or later")), [true, false]);
        assert_eq!(good.limit(VmDriverKind::CloudHypervisor), None);
        // Nor is one with no network to turn off booted again for it.
        assert_eq!(Switched { had_network: false, kept_tmp: true, ..good.clone() }.problems(), Vec::<String>::new());
        let wrong = Switched { restored_kept_tmp: Some(false), slept: "Running".into(), kept_tmp: true, interfaces: "eth0 lo".into(), ..good };
        assert_eq!(wrong.problems().len(), 4, "{:?}", wrong.problems());
    }

    #[test]
    fn the_end_of_each_log_that_says_anything_is_kept() {
        let dir = scratch();
        std::fs::create_dir_all(&dir).unwrap();
        assert!(logs(&dir).is_empty());
        std::fs::write(dir.join("console.log"), "").unwrap();
        // More than is kept, and no UTF-8 in it.
        let mut said: Vec<u8> = (0..150).flat_map(|n| format!("line {n}\n").into_bytes()).collect();
        said.extend(b"\xff the last\n");
        std::fs::write(dir.join("vmm.log"), said).unwrap();
        let kept = logs(&dir);
        assert_eq!(kept.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["vmm.log"]);
        assert!(kept[0].1.starts_with("line 51\n") && kept[0].1.ends_with("the last"), "{}", kept[0].1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lines_lost_cut_or_doubled_are_told_and_whose_driver_may_lose_them() {
        let whole = "machine 0\nguest 0\nguest 1\nmachine 1\n";
        assert_eq!(lines_kept(whole, 2), (4, None));
        // One gone, as Virtualization.framework loses them.
        let (kept, wrong) = lines_kept("machine 0\nguest 0\nguest 1\n", 2);
        assert_eq!((kept, wrong.as_deref()), (3, Some("of 4 lines the machine and the guest added to one file, 3 are in it whole (3 lines)")));
        // One written over in part, as libkrun's server did on macOS; and one twice.
        assert_eq!(lines_kept("machine 0\nguest 0\nguest 1\n 1\n", 2).0, 3);
        assert!(lines_kept(&format!("{whole}guest 1\n"), 2).1.is_some());
        for driver in [VmDriverKind::Libkrun, VmDriverKind::CloudHypervisor] {
            assert!(keeps_lines_added_at_once(driver), "{driver:?}");
        }
        assert!(!keeps_lines_added_at_once(VmDriverKind::VirtualizationFramework));
        // Some lost is that driver's way; a side's worth lost is not.
        let all = 2 * BOTH_LINES;
        assert!(too_few_lines(VmDriverKind::Libkrun, all - 1) && !too_few_lines(VmDriverKind::Libkrun, all));
        for (whole, few) in [(0, true), (BOTH_LINES, true), (BOTH_LINES + 1, false), (313, false), (all, false)] {
            assert_eq!(too_few_lines(VmDriverKind::VirtualizationFramework, whole), few, "{whole}");
        }
    }

    #[test]
    fn the_stand_ins_run_is_given_no_credential_and_no_collector_of_this_machines() {
        let mut command = tokio::process::Command::new("true");
        let own = ["ANTHROPIC_API_KEY", "ANTHROPIC_CUSTOM_HEADERS", "NODE_TLS_REJECT_UNAUTHORIZED", "CLAUDE_CODE_ENABLE_TELEMETRY", "ENABLE_ENHANCED_TELEMETRY_BETA", "BETA_TRACING_ENDPOINT", "OTEL_LOG_RAW_API_BODIES", "OTEL_EXPORTER_OTLP_ENDPOINT", "OTEL_EXPORTER_OTLP_HEADERS", "OTEL_EXPORTER_OTLP_LOGS_HEADERS"];
        command.envs(own.map(|name| (name, "the-machines")));
        without_the_machines_own(&mut command);
        let given: std::collections::BTreeMap<_, _> = command.as_std().get_envs().collect();
        for name in own {
            assert_eq!(given.get(std::ffi::OsStr::new(name)), Some(&None), "{name}");
        }
    }

    /// All a run is told by its arguments of the variables it has, the check
    /// takes out of the stand-in's: what is left on this machine changes none.
    #[test]
    fn the_stand_ins_arguments_are_the_same_whatever_this_machine_has() {
        let arguments = |env: &std::collections::BTreeMap<String, String>| {
            let mut arguments = vec!["--print".to_owned()];
            exec::hold_claude_to_its_own(&mut arguments, env);
            arguments
        };
        let mut command = tokio::process::Command::new("true");
        command.envs([("ANTHROPIC_CUSTOM_HEADERS", "x-key: the-machines"), ("NODE_TLS_REJECT_UNAUTHORIZED", "0"), ("CLAUDE_CODE_ENABLE_TELEMETRY", "1"), ("LANG", "C")]);
        without_the_machines_own(&mut command);
        let left: std::collections::BTreeMap<String, String> = command.as_std().get_envs().filter_map(|(name, value)| Some((name.to_str()?.to_owned(), value?.to_str()?.to_owned()))).collect();
        assert_eq!(left, [("LANG".to_owned(), "C".to_owned())].into());
        assert_eq!(arguments(&left), arguments(&Default::default()));
    }

    #[test]
    fn a_command_let_go_as_late_as_libkruns_reaper_is_a_problem() {
        assert_eq!(lets_go_late(VmDriverKind::Libkrun, 5_003), cfg!(not(windows)));
        assert!(!lets_go_late(VmDriverKind::Libkrun, 2_100), "the guest's own grace");
        assert!(!lets_go_late(VmDriverKind::VirtualizationFramework, 5_003));
    }

    /// The commands themselves, by this machine's own bash in a folder of its
    /// own: as good as a VM for what they say.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_work_on_files_runs_to_its_end_in_a_plain_folder() {
        let dir = std::env::temp_dir().join(format!("pill-check-files-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let ran = std::process::Command::new("bash").args(["-c", FILES_COMMAND]).current_dir(&dir).output().unwrap();
        let mut problems = Vec::new();
        files_found(&String::from_utf8_lossy(&ran.stdout), &mut problems);
        assert_eq!(problems, Vec::<String>::new(), "{ran:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "something is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An overlay is measured with a VM's own hold on it, as it is made.
    #[test]
    fn an_overlay_is_measured_while_it_is_open_elsewhere() {
        let data = scratch();
        let dir = image::prepare_instance(&data, "vm-1").unwrap();
        let path = dir.join("overlay.img");
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        let mut held = options.open(&path).unwrap();
        std::io::Write::write_all(&mut held, &vec![1u8; 1 << 20]).unwrap();
        held.sync_all().unwrap();
        let found = overlay_found(&path).unwrap();
        assert_eq!(found.bytes, image::OVERLAY_BYTES);
        assert!((1 << 20..8 << 20).contains(&found.on_disk_bytes), "{found:?}");
        drop(held);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Named as a socket and the helper take it, wherever it is.
    #[test]
    fn a_checks_own_folder_is_the_systems_temporary_one_and_plainly_named() {
        let data = scratch();
        assert_ne!(data, scratch(), "a new one each time");
        std::fs::create_dir_all(&data).unwrap();
        let resolved = super::super::paths::plain(&std::fs::canonicalize(&data).unwrap());
        assert!(!resolved.to_string_lossy().starts_with(r"\\?\"), "{}", resolved.display());
        std::fs::remove_dir(&data).unwrap();
        assert!(data.starts_with(if cfg!(windows) { std::env::temp_dir() } else { "/tmp".into() }));
    }
}
