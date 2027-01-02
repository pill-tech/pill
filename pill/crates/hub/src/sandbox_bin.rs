//! Putting `pill-node` into a thread's cloud sandbox (or a warm base's
//! staging sandbox) that has none, or one of another release.
//!
//! - **Asked of the sandbox first.** One `exec` says its system and
//!   machine and whether it has `gzip` and `base64`: Linux alone, on
//!   `x86_64` or `aarch64`; never sent where it could not run.
//! - **Of the sandboxes' release.** The hub's own, unless the fleet's
//!   machines moved past it ([`sandbox_release`],
//!   [`crate::fleet::sandbox_node_target`]): a hub whose own update stalled
//!   never holds sandboxes on its older build once a persistent machine
//!   passed on a newer one of its channel. `PILL_HUB_SANDBOX_NODE_BIN`
//!   always means the hub's own.
//! - **Found on the hub, in order.** For the hub's own release:
//!   `PILL_HUB_SANDBOX_NODE_BIN` when set (a script is taken there alone,
//!   for tests); else the `pill-node` beside the hub's own program, when
//!   the hub is a Linux one of the sandbox's machine; else the release's
//!   Linux programs for that machine. For a newer release the machines
//!   took: that release's Linux programs alone. Either fetched and checked
//!   against its signed manifest ([`crate::release::Releases`]), its
//!   `pill-node` taken out once under `<data>/sandbox-bins/`. A program is
//!   checked to be a Linux one of the sandbox's machine before it is sent.
//! - **Falling back to the hub's own.** A newer release that cannot be
//!   had for the sandbox's machine, or does not run there (its `--version`
//!   fails: a newer glibc, say), gives way to the hub's own, with a
//!   warning; never for a failure on the way. The release is not fetched
//!   again for that machine for a while, and the provider whose sandbox
//!   it did not run in is sent the hub's own while that release is the
//!   target ([`FollowMarks`]): never fetched, sent and refused at every
//!   turn.
//! - **Sent whole where it can be.** A provider's plugin that unpacks an
//!   archive in a sandbox (v1.7 `upload_tar`) is given one of the program
//!   alone, compressed once per release and kept on the hub: one call sends
//!   it, and one more checks it, runs it once and puts it in place
//!   ([`send_tar`]). Whatever keeps that from being done, it is sent as to
//!   any other:
//! - **Else over `exec`'s stdin.** Compressed where the sandbox can
//!   unpack it (kept compressed on the hub, so sent again without work),
//!   in parts of [`CHUNK_BYTES`] as base64, [`UPLOAD_CONCURRENCY`] at
//!   once ([`PROVIDER_UPLOAD_PARTS`] into all of a provider's), so a
//!   sandbox with no way out to the network gets it too. Read from the disk
//!   as its parts are sent: no more than those on their way are ever in the
//!   hub's memory. Unpacked, checked by its SHA-256 where
//!   the sandbox has `sha256sum`, run once (`--version`), and only then put
//!   in place, in one step: `$PILL_SANDBOX_HOME/bin/pill-node` (else
//!   `~/.pill/bin/pill-node`), which the bootstrap and the warm base's
//!   staging look for first.
//! - **Fixed scripts.** Every command run in the sandbox is one of this
//!   file's, whatever it is given as its arguments; what the sandbox says
//!   back is redacted before it is shown.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use pill_proto::{SandboxProvider, SandboxProviderId};
use sha2::{Digest, Sha256};

use crate::sandboxes::{BulkUploadLimiter, BulkUploadPermit, PluginError, TarCompression, TarUpload, TarUploaded};

/// The largest `pill-node` taken out of a release or sent into a sandbox.
pub const MAX_BIN_BYTES: u64 = 256 * 1024 * 1024;

/// How much of the program goes in one `exec` (about 2 MiB as base64).
pub const CHUNK_BYTES: usize = 1_500_000;

/// How many parts of one program are on their way at once into a provider's
/// sandbox, at most: as many as a push alone at its provider sends.
pub const UPLOAD_CONCURRENCY: usize = 8;

/// How many parts are on their way at once into all of one provider's
/// sandboxes, shared by its pushes ([`PushLimiter`]): its threads'
/// ([`MAX_CONCURRENT_PUSHES_PER_PROVIDER`]) and its warm base's one beside
/// them. Without it those three would send 24 at once, each part with only
/// [`STEP_WITHIN`] to arrive over the hub's one way out. Not counted: what a
/// push asks before and after its parts, one `exec` at a time.
pub const PROVIDER_UPLOAD_PARTS: usize = 12;

/// How long the sandbox may take to say what it is.
const PROBE_WITHIN: Duration = Duration::from_secs(30);

/// How long each part, and putting it in place, may take.
const STEP_WITHIN: Duration = Duration::from_secs(60);

/// How long a program sent whole ([`send_tar`]) may take to be there,
/// unpacked: past it, it is sent in parts.
const TAR_WITHIN: Duration = Duration::from_secs(120);

/// How many pushes of `pill-node` run at once into one provider's
/// sandboxes ([`PushLimiter`]): probe, parts and putting in place alike.
/// Fewer than the hub's bulk uploads at once
/// ([`crate::sandboxes::HUB_MAX_BULK_UPLOADS`]), so one provider's alone,
/// its warm base's beside them, leave a place for another's.
pub const MAX_CONCURRENT_PUSHES_PER_PROVIDER: usize = 2;

/// How long letting go of the parts of a send that failed may take.
const CLEAN_WITHIN: Duration = Duration::from_secs(10);

/// How long a step that failed on the way (a transient
/// [`EnsureErrorKind::Transport`] failure) waits before each try again:
/// tried again twice at most, three tries in all.
pub const RETRY_BACKOFF: [Duration; 2] = [Duration::from_millis(250), Duration::from_millis(750)];

/// What the sandbox is asked: its system, its machine, whether it has
/// `gzip` and `base64`, and where Pill's own folder is in it.
pub const PROBE: &str = r#"printf 'os=%s\n' "$(uname -s 2>/dev/null)"
printf 'arch=%s\n' "$(uname -m 2>/dev/null)"
if command -v gzip >/dev/null 2>&1; then echo gzip=1; else echo gzip=0; fi
if command -v base64 >/dev/null 2>&1; then echo base64=1; else echo base64=0; fi
printf 'home=%s\n' "${PILL_SANDBOX_HOME:-$HOME/.pill}"
"#;

/// The first part of the program, base64 on stdin, begins the file it is
/// put together in. (As [`STAGE_MORE`] and [`FINISH`] with three
/// arguments: kept for a hub that sends so; this one sends
/// [`STAGE_PART`].)
pub const STAGE_FIRST: &str = r#"umask 077; d="${PILL_SANDBOX_HOME:-$HOME/.pill}"; mkdir -p "$d/bin"; base64 -d > "$d/bin/.pill-node.stage""#;

/// Each part after the first is added to it.
pub const STAGE_MORE: &str = r#"d="${PILL_SANDBOX_HOME:-$HOME/.pill}"; base64 -d >> "$d/bin/.pill-node.stage""#;

/// Defines `older`, which lets go of what sends before `$1` (its name,
/// [`send_name`]) left in `$d/bin`: told by the time each is named for, so
/// one begun since is never touched, whoever runs last. What an older hub
/// left, named for no send, goes too. Nothing for a send with no name. One
/// that cannot be removed (another user's, or written to still) is left there.
macro_rules! older {
    () => {
        r#"older() {
  [ -n "$1" ] || return 0
  for f in "$d"/bin/.pill-node.parts* "$d"/bin/.pill-node.tar.*; do
    at="${f##*/.pill-node.}"; at="${at#*.}"; at="${at%%-*}"
    case "$at" in ''|*[!0-9]*) ;; *) if [ "$at" -ge "${1%%-*}" ]; then continue; fi ;; esac
    rm -rf "$f" || true
  done
}
"#
    };
}

/// Each part of the program, base64 on stdin, `$1` its number from 0, `$2`
/// its send's name ([`send_name`]): put whole beside the others
/// (`.pill-node.parts.<send>/<n>`) in one step, through
/// a `.tmp.<pid>` of its own moved over it, so a part sent again (a try again after a
/// failure on the way) replaces itself and never adds to what is there.
/// Part 0 begins anew, so it is there before any other is sent; the rest
/// come in any order, several at once. Part 0 alone makes their folder:
/// another that finds none is refused (3), so one still running in the
/// sandbox after its send was given up never makes it again once
/// [`STAGE_CLEAN`] (or [`FINISH`]) let it go. The folder is that send's
/// alone, so a late part of one before, its part 0 too, is never put among
/// another's. It is let go moved aside
/// whole first (`<folder>.gone.<pid>`), in one step, so nothing is
/// put in it while it is removed. Shell built-ins and `base64`, `mkdir`,
/// `rm`, `mv` alone.
pub const STAGE_PART: &str = concat!(
    r#"umask 077; case "$1" in ''|*[!0-9]*) echo "not a part's number: $1" >&2; exit 2 ;; esac; d="${PILL_SANDBOX_HOME:-$HOME/.pill}"; p="$d/bin/.pill-node.parts${2:+.$2}"
"#,
    older!(),
    r#"if [ "$1" = 0 ]; then mv -f "$p" "$p.gone.$$" 2>/dev/null; rm -rf "$p" "$p".gone.*; older "${2:-}"; mkdir -p "$p" || exit 1; elif [ ! -d "$p" ]; then echo "part $1 came after the others were let go" >&2; exit 3; fi; base64 -d > "$p/$1.tmp.$$" && mv -f "$p/$1.tmp.$$" "$p/$1""#
);

/// Lets go of what the send `$1` left before [`FINISH`]: its parts, moved
/// aside first, so one of them still on its way fails, and leaves nothing
/// ([`STAGE_PART`]); or the program, sent whole ([`send_tar`]).
const STAGE_CLEAN: &str = r#"d="${PILL_SANDBOX_HOME:-$HOME/.pill}"; p="$d/bin/.pill-node.parts${1:+.$1}"; mv -f "$p" "$p.gone.$$" 2>/dev/null; rm -rf "$p" "$p".gone.*; if [ -n "${1:-}" ]; then rm -rf "$d/bin/.pill-node.tar.$1"; fi"#;

/// What was sent, checked (`$1`, its SHA-256, where the sandbox has
/// `sha256sum`, else `$3`, its size in bytes, by `wc -c`), unpacked (`$2`:
/// `gz` or `raw`; 4 when it cannot be), run once, and put in place in one
/// step. Linked into `/usr/local/bin` where that may be
/// written and holds none, unless `PILL_SANDBOX_NO_LINK` is set.
///
/// With `$4`, the number of parts [`STAGE_PART`] put in place: every part
/// is checked to be there first (3 when one is missing), and they are read
/// once, in order, never put together in a file of their own: straight into
/// the program's own file (compressed, through the unpacking), which is then
/// checked, before it is ever run: not compressed, by `$1` and `$3`;
/// compressed, by `$5` and `$6`, the SHA-256 and the size of the program
/// itself, refused where they are not given. Only a compressed one that
/// fails is read again, to tell parts spoilt on the way (3) from ones that
/// arrived as they were sent and do not unpack to that program (4: the
/// hub's own copy is spoilt). They are let go once it is in place or
/// refused (3, 4, 5). Run
/// again once it is in place (its answer lost on the way), it answers 0:
/// the SHA-256 it put in place last, and the size of what it put there
/// where the sandbox has `wc`, are kept beside it (`.pill-node.sent`), so a
/// program put there since is never taken for it. A size `wc` cannot say
/// is never noted (nor taken for one), and never ends it. So does one that
/// finds a part gone, or not whole, as another run of it (cut off, and run on
/// in the sandbox) put the program in place meanwhile: it is never refused (3)
/// for what that one let go.
///
/// `$7` is the name of the send ([`send_name`]) whose parts they are. Where
/// `$2` is `tar`, the program was sent whole instead, and unpacked in a folder
/// of that send's (`.pill-node.tar.<send>/pill-node`): checked by `$1` and
/// `$3`, its own SHA-256 and size, and put in place through a copy, never as
/// another name of the file unpacked, which a run again could not put in its
/// own place. What sends before this one left is let go once it is in place;
/// nothing left there that cannot be removed ever fails it.
///
/// Whatever else ends it with a failure (`set -e`: a full disk, a `chmod`
/// or `mv` refused) lets go of what it left half-made; a signal that ends
/// it (its transport cut) is never trapped, so its parts are kept for a
/// try again.
///
/// The program is written to a file of its own run (`.pill-node.tmp.<pid>`),
/// so one cut off that runs on in the sandbox and the try again beside it
/// never write to, check or put in place each other's. What a run no longer
/// there left is let go by the next.
pub const FINISH: &str = concat!(
    r#"set -e
umask 077
want="$1"
kind="$2"
size="$3"
count="${4:-}"
program="${5:-}"
bytes="${6:-}"
send="${7:-}"
d="${PILL_SANDBOX_HOME:-$HOME/.pill}"
s="$d/bin/.pill-node.stage"
o="$d/bin/.pill-node.tmp"
t="$o.$$"
p="$d/bin/.pill-node.parts${send:+.$send}"
if [ "$kind" = tar ]; then p="$d/bin/.pill-node.tar.$send"; fi
k="$d/bin/.pill-node.sent"
cleanup() {
  rc=$?
  if [ "$rc" -ne 0 ]; then
    mv -f "$p" "$p.gone.$$" 2>/dev/null || true
    rm -rf "$s" "$o" "$t" "$p" "$p".gone.* || true
  fi
}
trap cleanup EXIT
sweep_tmp() {
  for f in "$o".*; do
    case "${f##*.}" in
      *[!0-9]*) ;;
      *) if [ "$f" != "$t" ] && kill -0 "${f##*.}" 2>/dev/null; then continue; fi ;;
    esac
    rm -f "$f"
  done
  rm -f "$o"
}
sent_mark() {
  if command -v wc >/dev/null 2>&1; then
    sz=$(wc -c < "$d/bin/pill-node" 2>/dev/null) || return 1
    set -- $sz
    case "${1:-}" in ''|*[!0-9]*) return 1 ;; esac
    printf '%s %s\n' "$want" "$1"
  else
    printf '%s\n' "$want"
  fi
}
in_place() {
  [ -x "$d/bin/pill-node" ] && [ -s "$k" ] && [ "$(cat "$k")" = "$(sent_mark)" ]
}
unless_in_place() {
  if in_place; then
    rm -rf "$t" "$p" || true
    exit 0
  fi
}
not_whole() {
  unless_in_place
  echo "the pill-node sent did not arrive whole: $1" >&2
  exit 3
}
stream_parts() {
  if [ "$kind" = tar ]; then cat "$p/pill-node"; return; fi
  j=0
  while [ "$j" -lt "$count" ]; do
    cat "$p/$j" || return 1
    j=$((j + 1))
  done
}
"#,
    older!(),
    r#"if [ -n "$count" ]; then
  if [ ! -d "$p" ] && in_place; then
    exit 0
  fi
  rm -f "$s"
  if [ "$kind" = tar ] && [ ! -f "$p/pill-node" ]; then not_whole "it is not there"; fi
  i=0
  while [ "$kind" != tar ] && [ "$i" -lt "$count" ]; do
    if [ ! -f "$p/$i" ]; then not_whole "part $((i + 1)) of $count is missing"; fi
    i=$((i + 1))
  done
  sweep_tmp
  if [ "$kind" = gz ]; then
    bad=
    if ! stream_parts | gzip -dc > "$t"; then
      bad="could not be unpacked"
    elif command -v sha256sum >/dev/null 2>&1; then
      got=$(sha256sum < "$t") || got=
      set -- $got
      if [ -z "$program" ] || [ "${1:-}" != "$program" ]; then
        bad="does not unpack to the program it should: its SHA-256 differs"
      fi
    elif command -v wc >/dev/null 2>&1; then
      n=$(wc -c < "$t") || n=
      set -- $n
      n="${1:-0}"
      if [ "$n" != "$bytes" ]; then
        bad="does not unpack to the program it should: $n bytes of $bytes"
      fi
    fi
    if [ -n "$bad" ]; then
      if command -v sha256sum >/dev/null 2>&1; then
        got=$(stream_parts | sha256sum) || got=
        set -- $got
        if [ "${1:-}" != "$want" ]; then not_whole "its SHA-256 differs"; fi
      elif command -v wc >/dev/null 2>&1; then
        n=$(stream_parts | wc -c) || n=
        set -- $n
        n="${1:-0}"
        if [ "$n" != "$size" ]; then not_whole "$n bytes of $size"; fi
      fi
      echo "the pill-node sent $bad" >&2
      exit 4
    fi
  else
    if ! stream_parts > "$t"; then
      unless_in_place
      exit 1
    fi
    if command -v sha256sum >/dev/null 2>&1; then
      got=$(sha256sum < "$t") || got=
      set -- $got
      if [ "${1:-}" != "$want" ]; then not_whole "its SHA-256 differs"; fi
    elif command -v wc >/dev/null 2>&1; then
      n=$(wc -c < "$t") || n=
      set -- $n
      n="${1:-0}"
      if [ "$n" != "$size" ]; then not_whole "$n bytes of $size"; fi
    fi
  fi
else
  if command -v sha256sum >/dev/null 2>&1; then
    if ! printf '%s  %s\n' "$want" "$s" | sha256sum -c - >/dev/null 2>&1; then
      echo "the pill-node sent did not arrive whole: its SHA-256 differs" >&2
      exit 3
    fi
  elif command -v wc >/dev/null 2>&1; then
    n=$(wc -c < "$s") || n=
    set -- $n
    n="${1:-0}"
    if [ "$n" != "$size" ]; then
      echo "the pill-node sent did not arrive whole: $n bytes of $size" >&2
      exit 3
    fi
  fi
  sweep_tmp
  if [ "$kind" = gz ]; then
    if ! gzip -dc < "$s" > "$t"; then
      echo "the pill-node sent could not be unpacked" >&2
      exit 4
    fi
    rm -f "$s"
  else
    mv -f "$s" "$t"
  fi
fi
chmod 755 "$t"
if ! said="$("$t" --version 2>&1 >/dev/null)"; then
  echo "the pill-node sent does not run here: $said" >&2
  exit 5
fi
mv -f "$t" "$d/bin/pill-node"
sent_mark > "$k" || rm -f "$k" || true
mv -f "$p" "$p.gone.$$" 2>/dev/null || true
rm -rf "$p" "$p".gone.* || true
older "$send"
if [ -z "${PILL_SANDBOX_NO_LINK:-}" ] && [ -d /usr/local/bin ] && [ -w /usr/local/bin ] && [ ! -e /usr/local/bin/pill-node ] && [ ! -L /usr/local/bin/pill-node ]; then
  ln -sf "$d/bin/pill-node" /usr/local/bin/pill-node 2>/dev/null || true
fi
exit 0
"#
);

/// A sandbox's machine, as `pill-node` is built for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    /// As a release's artifacts name it.
    pub fn as_str(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Aarch64 => "aarch64",
        }
    }

    /// Its ELF header's `e_machine`.
    pub fn elf_machine(self) -> u16 {
        match self {
            Arch::X86_64 => 62,
            Arch::Aarch64 => 183,
        }
    }

    /// From `uname -m`.
    pub fn parse(machine: &str) -> Result<Arch, String> {
        match machine.trim().to_ascii_lowercase().as_str() {
            "x86_64" | "amd64" => Ok(Arch::X86_64),
            "aarch64" | "arm64" => Ok(Arch::Aarch64),
            "" => Err("the sandbox did not say what machine it is".into()),
            other => Err(format!("the sandbox's machine is {other}: pill-node is built for x86_64 and aarch64 alone")),
        }
    }

    /// The machine the hub itself was built for, when it is one of these.
    pub fn host() -> Option<Arch> {
        if cfg!(target_arch = "x86_64") {
            Some(Arch::X86_64)
        } else if cfg!(target_arch = "aarch64") {
            Some(Arch::Aarch64)
        } else {
            None
        }
    }
}

impl std::fmt::Display for Arch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the sandbox said of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guest {
    pub arch: Arch,
    /// It can unpack what is sent compressed.
    pub gzip: bool,
}

/// The system `uname -s` names: Linux alone.
pub fn check_os(os: &str) -> Result<(), String> {
    match os.trim() {
        "" => Err("the sandbox did not say what system it runs".into()),
        os if os.eq_ignore_ascii_case("linux") => Ok(()),
        os => Err(format!("the sandbox runs {os}, not Linux: pill-node is put only into Linux sandboxes")),
    }
}

/// What [`PROBE`] printed.
pub fn parse_probe(out: &str) -> Result<Guest, String> {
    let (mut os, mut arch, mut gzip, mut base64) = ("", "", false, false);
    for line in out.lines() {
        match line.trim().split_once('=') {
            Some(("os", value)) => os = value,
            Some(("arch", value)) => arch = value,
            Some(("gzip", value)) => gzip = value.trim() == "1",
            Some(("base64", value)) => base64 = value.trim() == "1",
            _ => {}
        }
    }
    check_os(os)?;
    let arch = Arch::parse(arch)?;
    if !base64 {
        return Err("the sandbox has no `base64`, so pill-node cannot be sent into it".into());
    }
    Ok(Guest { arch, gzip })
}

/// Where Pill's own folder is in a sandbox, as [`PROBE`] printed it: none
/// where it is no full path an archive may be unpacked under.
fn home_said(out: &str) -> Option<String> {
    let home = out.lines().find_map(|line| line.strip_prefix("home="))?.trim_end_matches('/');
    (!home.is_empty() && crate::sandboxes::tar_dest_ok(home)).then(|| home.to_owned())
}

fn machine_name(machine: u16) -> String {
    match machine {
        3 => "x86".into(),
        40 => "arm".into(),
        62 => "x86_64".into(),
        183 => "aarch64".into(),
        243 => "riscv".into(),
        other => format!("machine {other}"),
    }
}

/// Whether a program's first bytes are a Linux program for `arch`: an ELF
/// one of its machine, or, where `script_ok`, a script (`#!`).
pub fn check_program(head: &[u8], arch: Arch, script_ok: bool) -> Result<(), String> {
    if head.starts_with(b"\x7fELF") {
        let Some(bytes) = head.get(18..20) else { return Err("it is an ELF program cut short".into()) };
        // 64-bit (`EI_CLASS` 2) and little-endian (`EI_DATA` 1), as every
        // `pill-node` is: `e_machine` is read so.
        if head[4] != 2 {
            return Err(format!("it is a 32-bit program, not one for {arch}"));
        }
        if head[5] != 1 {
            return Err(format!("it is a big-endian program, not one for {arch}"));
        }
        let machine = u16::from_le_bytes([bytes[0], bytes[1]]);
        return if machine == arch.elf_machine() { Ok(()) } else { Err(format!("it is a program for {}, not {arch}", machine_name(machine))) };
    }
    if head.starts_with(b"#!") {
        return if script_ok { Ok(()) } else { Err("it is a script, not a Linux program".into()) };
    }
    let macho: [[u8; 4]; 4] = [[0xcf, 0xfa, 0xed, 0xfe], [0xce, 0xfa, 0xed, 0xfe], [0xca, 0xfe, 0xba, 0xbe], [0xfe, 0xed, 0xfa, 0xcf]];
    if macho.iter().any(|magic| head.starts_with(magic)) {
        return Err(format!("it is a macOS program, not a Linux one for {arch}"));
    }
    Err(format!("it is not a Linux program for {arch}"))
}

/// [`check_program`] of a file, which must be one no larger than
/// [`MAX_BIN_BYTES`].
pub fn check_file(path: &Path, arch: Arch, script_ok: bool) -> Result<(), String> {
    let shown = path.display();
    let meta = std::fs::metadata(path).map_err(|err| format!("{shown}: {err}"))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    if meta.len() > MAX_BIN_BYTES {
        return Err(format!("{shown} is larger than {MAX_BIN_BYTES} bytes"));
    }
    let mut head = Vec::with_capacity(64);
    std::fs::File::open(path).and_then(|file| file.take(64).read_to_end(&mut head)).map_err(|err| format!("{shown}: {err}"))?;
    check_program(&head, arch, script_ok).map_err(|why| format!("{shown}: {why}"))
}

/// The release a build is, as releases are published: its build metadata
/// (`+…`) dropped.
pub fn release_of(version: &str) -> String {
    let version = crate::release::release_version(version);
    version.split_once('+').map_or(version.as_str(), |(release, _)| release).to_owned()
}

/// The channel a release is published on, by its version alone: a
/// Redpill build's (`-redpill.`), else `stable`. Never the workspace's: a
/// release is on one channel only, whatever the fleet follows now.
pub fn channel_for(version: &str) -> String {
    if version.contains("-redpill.") { "redpill" } else { "stable" }.into()
}

/// Where the hub keeps the programs it sends.
fn bins_dir(data: &Path) -> PathBuf {
    data.join("sandbox-bins")
}

/// A name's letters a file may carry.
fn file_safe(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }).collect()
}

/// One lock per key, so what is taken out or compressed for one is done
/// once however many sandboxes ask at once.
fn key_lock(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key.to_owned()).or_default().clone()
}

/// A name no other write uses, beside `dest`.
fn temp_beside(dest: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dest.with_file_name(format!(".{name}.{}-{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// Writes `dest` in one step, with `mode`: what `fill` writes, whole or
/// not at all. What `fill` answered.
fn write_atomic<T, E: From<std::io::Error>>(dest: &Path, mode: u32, fill: impl FnOnce(&mut std::fs::File) -> Result<T, E>) -> Result<T, E> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = temp_beside(dest);
    let written = (|| -> Result<T, E> {
        let mut file = std::fs::File::create(&tmp)?;
        let filled = fill(&mut file)?;
        file.sync_all()?;
        set_mode(&tmp, mode)?;
        std::fs::rename(&tmp, dest)?;
        Ok(filled)
    })();
    written.inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

/// Takes `pill-node` out of a release's `.tar.gz` into `dest`, in one step
/// and runnable: only a regular file named `pill-node`, at the archive's
/// top or in a folder of it (never through `..` or from `/`), no larger
/// than `most`. Links and every other entry are passed over.
pub fn extract_node(archive: &Path, dest: &Path, most: u64) -> Result<(), String> {
    let shown = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = std::fs::File::open(archive).map_err(|err| format!("{shown}: {err}"))?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(file)));
    let entries = tar.entries().map_err(|err| format!("{shown}: {err}"))?;
    for entry in entries {
        let mut entry = entry.map_err(|err| format!("{shown}: {err}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Ok(path) = entry.path().map(|p| p.into_owned()) else { continue };
        if !path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) || path.file_name().is_none_or(|name| name != "pill-node") {
            continue;
        }
        if entry.size() > most {
            return Err(format!("the pill-node in {shown} is larger than {most} bytes"));
        }
        let dir = dest.parent().ok_or("no folder to take pill-node out into")?;
        std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        let tmp = temp_beside(dest);
        let taken = (|| -> Result<(), String> {
            let mut out = std::fs::File::create(&tmp).map_err(|err| err.to_string())?;
            let copied = std::io::copy(&mut (&mut entry).take(most + 1), &mut out).map_err(|err| err.to_string())?;
            if copied > most {
                return Err(format!("larger than {most} bytes"));
            }
            out.sync_all().map_err(|err| err.to_string())?;
            set_mode(&tmp, 0o755).map_err(|err| err.to_string())?;
            std::fs::rename(&tmp, dest).map_err(|err| err.to_string())
        })();
        return taken.map_err(|why| {
            let _ = std::fs::remove_file(&tmp);
            format!("the pill-node in {shown} could not be taken out: {why}")
        });
    }
    Err(format!("{shown} holds no pill-node"))
}

/// Release `version`'s `pill-node` for `arch` (the hub's own, or a newer
/// one the fleet's machines took): taken out of its Linux programs,
/// fetched once and checked against the release's signed manifest
/// ([`crate::release::Releases::own_release`]: signed by `channel`'s root,
/// never refused for a newer release taken since, nor for its manifest
/// having expired), and kept under `<data>/sandbox-bins/`, once however
/// many sandboxes ask at once. Those of other releases for `arch` are let
/// go, but for the hub's own: kept to fall back on.
pub async fn from_release(releases: &crate::release::Releases, data: &Path, version: &str, channel: &str, arch: Arch) -> Result<PathBuf, String> {
    let prefix = "pill-node-";
    let suffix = format!("-linux-{arch}");
    let dest = bins_dir(data).join(format!("{prefix}{}{suffix}", file_safe(version)));
    let lock = key_lock(&dest.display().to_string());
    let _held = lock.lock().await;
    if check_file(&dest, arch, false).is_ok() {
        return Ok(dest);
    }
    let release = releases.own_release(version, channel).await.map_err(|why| format!("release v{version} ({channel}) could not be had: {why}"))?;
    let artifact = release
        .manifest
        .artifacts
        .iter()
        .find(|a| a.os == "linux" && a.arch == arch.as_str() && a.kind == "cli")
        .cloned()
        .ok_or_else(|| format!("release v{version} has no Linux programs for {arch}"))?;
    let archive = releases.artifact(&release, &artifact.name).await?;
    let (from, to) = (archive.clone(), dest.clone());
    tokio::task::spawn_blocking(move || extract_node(&from, &to, MAX_BIN_BYTES)).await.map_err(|err| err.to_string())??;
    if let Err(why) = check_file(&dest, arch, false) {
        let _ = std::fs::remove_file(&dest);
        return Err(format!("the pill-node in {}: {why}", artifact.name));
    }
    // Only this release's is kept for `arch`, and the hub's own beside it.
    let own = format!("{prefix}{}{suffix}", file_safe(&hub_release()));
    for entry in std::fs::read_dir(bins_dir(data)).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(prefix) && name.ends_with(&suffix) && entry.path() != dest && name != own {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(dest)
}

/// The `pill-node` beside the hub's own program, when the hub is a Linux
/// one of the sandbox's machine and it is a Linux program of it.
fn sibling(arch: Arch) -> Option<PathBuf> {
    if !cfg!(target_os = "linux") || Arch::host() != Some(arch) {
        return None;
    }
    let path = std::env::current_exe().ok()?.parent()?.join("pill-node");
    check_file(&path, arch, false).ok().map(|()| path)
}

/// The hub's own `pill-node` to send a sandbox of `arch`, found in order:
/// the one named, the one beside the hub, the hub's release's.
async fn resolve_own(places: &crate::places::Places, arch: Arch) -> Result<PathBuf, String> {
    if let Some(path) = &places.config.sandbox_node_bin {
        check_file(path, arch, true).map_err(|why| format!("PILL_HUB_SANDBOX_NODE_BIN: {why}"))?;
        return Ok(path.clone());
    }
    if let Some(path) = sibling(arch) {
        return Ok(path);
    }
    let fleet = places.fleet.get().ok_or("this hub fetches no releases and has no pill-node beside it to send (PILL_HUB_SANDBOX_NODE_BIN names one)")?;
    let version = hub_release();
    let channel = channel_for(&version);
    from_release(&fleet.releases, &places.config.data, &version, &channel, arch).await
}

/// Release `release`'s `pill-node` for `arch`, a newer one than the hub's
/// the fleet's machines took: that release's own, never the one beside
/// the hub (the hub's build). Not fetched again for `arch` while an
/// earlier fetch's failure cools ([`FollowMarks::fetch_cooling`]).
async fn resolve_release(places: &crate::places::Places, release: &str, arch: Arch) -> Result<PathBuf, String> {
    let fleet = places.fleet.get().ok_or("this hub fetches no releases")?;
    if let Some(left) = fleet.sandbox_marks.fetch_cooling(release, arch) {
        return Err(format!("release v{release}'s pill-node for {arch} could not be had lately; not fetched again for {} s", left.as_secs()));
    }
    match from_release(&fleet.releases, &places.config.data, release, &channel_for(release), arch).await {
        Ok(path) => {
            fleet.sandbox_marks.fetched(release, arch);
            Ok(path)
        }
        Err(why) => {
            let wait = fleet.sandbox_marks.fetch_failed(release, arch);
            Err(format!("{why} (not fetched again for {} s)", wait.as_secs()))
        }
    }
}

/// The hub's own release, as releases are published.
pub fn hub_release() -> String {
    release_of(crate::config::VERSION)
}

/// A release just after `release` on its channel (its last number one
/// more: `0.1.1` → `0.1.2`, `0.1.1-redpill.23` → `0.1.1-redpill.24`):
/// tests alone.
#[doc(hidden)]
pub fn newer_release(release: &str) -> String {
    let release = release_of(release);
    match release.rsplit_once('.') {
        Some((head, last)) if last.parse::<u64>().is_ok() => format!("{head}.{}", last.parse::<u64>().unwrap_or(0) + 1),
        _ => format!("{release}.1"),
    }
}

/// The release cloud sandboxes are given now: the newer one the fleet's
/// machines passed on ([`crate::fleet::Fleet::sandbox_target`]), else the
/// hub's own; always the hub's own where `PILL_HUB_SANDBOX_NODE_BIN` names
/// what is sent.
pub fn sandbox_release(places: &crate::places::Places) -> String {
    if places.config.sandbox_node_bin.is_some() {
        return hub_release();
    }
    places.fleet.get().and_then(|fleet| fleet.sandbox_target()).map_or_else(hub_release, |target| release_of(&target))
}

/// The release `provider`'s sandboxes are given now: the sandboxes'
/// ([`sandbox_release`]), unless it did not run in a sandbox of
/// `provider`'s, or could not be had, and the hub's own was put in instead
/// ([`FollowMarks`]): then the hub's own, while that mark stands. So a
/// link on the hub's own is never taken for stale again and again.
pub fn effective_sandbox_release(places: &crate::places::Places, provider: &SandboxProviderId) -> String {
    let release = sandbox_release(places);
    if release != hub_release() && places.fleet.get().is_some_and(|fleet| fleet.sandbox_marks.refused(provider, &release)) {
        return hub_release();
    }
    release
}

/// How long a newer release that could not be had for a machine is not
/// fetched again: doubled each time it fails again, up to
/// [`FETCH_COOLDOWN_MOST`].
pub const FETCH_COOLDOWN_FIRST: Duration = Duration::from_secs(5 * 60);
pub const FETCH_COOLDOWN_MOST: Duration = Duration::from_secs(60 * 60);

/// Where following the fleet's newer release failed for sandboxes, so the
/// hub's own is sent instead without trying again at every turn:
/// - a release whose `pill-node` could not be had for a machine (its
///   fetch failed, or it has no build for it) is not fetched again for a
///   while ([`FETCH_COOLDOWN_FIRST`], doubled to [`FETCH_COOLDOWN_MOST`]);
/// - a provider whose sandbox would not take it (it did not run there, or
///   could not be had) is given the hub's own while that release is the
///   sandboxes': for good where it did not run, else for the cooldown.
///
/// Each mark is of one release: one newer that qualifies is tried afresh.
#[derive(Default)]
pub struct FollowMarks {
    inner: Mutex<Marks>,
}

#[derive(Default)]
struct Marks {
    /// A release's fetch for a machine that failed: until when, and how
    /// many times in a row.
    fetch: HashMap<(String, Arch), (Instant, u32)>,
    /// A provider given the hub's own in place of a release: until when
    /// (None: while that release is the sandboxes').
    refused: HashMap<(SandboxProviderId, String), Option<Instant>>,
}

impl FollowMarks {
    fn marks(&self) -> std::sync::MutexGuard<'_, Marks> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How long `release` is not fetched again for `arch`, if it is not.
    pub fn fetch_cooling(&self, release: &str, arch: Arch) -> Option<Duration> {
        let now = Instant::now();
        self.marks().fetch.get(&(release.to_owned(), arch)).and_then(|(until, _)| until.checked_duration_since(now)).filter(|left| !left.is_zero())
    }

    /// `release` could not be had for `arch`: how long it is not fetched
    /// again. Marks of other releases are let go.
    pub fn fetch_failed(&self, release: &str, arch: Arch) -> Duration {
        let mut marks = self.marks();
        marks.fetch.retain(|(r, _), _| r == release);
        let fails = marks.fetch.get(&(release.to_owned(), arch)).map_or(0, |(_, n)| *n) + 1;
        let wait = FETCH_COOLDOWN_FIRST.saturating_mul(1u32 << (fails - 1).min(8)).min(FETCH_COOLDOWN_MOST);
        marks.fetch.insert((release.to_owned(), arch), (Instant::now() + wait, fails));
        wait
    }

    /// `release` was had for `arch`.
    pub fn fetched(&self, release: &str, arch: Arch) {
        self.marks().fetch.remove(&(release.to_owned(), arch));
    }

    /// `provider` is given the hub's own in place of `release`: until
    /// `until`, or while `release` is the sandboxes' (None). Marks of other
    /// releases are let go.
    pub fn refuse(&self, provider: &SandboxProviderId, release: &str, until: Option<Instant>) {
        let mut marks = self.marks();
        marks.refused.retain(|(_, r), _| r == release);
        marks.refused.insert((provider.clone(), release.to_owned()), until);
    }

    /// Whether `provider` is given the hub's own in place of `release` now.
    pub fn refused(&self, provider: &SandboxProviderId, release: &str) -> bool {
        let now = Instant::now();
        self.marks().refused.get(&(provider.clone(), release.to_owned())).is_some_and(|until| until.is_none_or(|until| now < until))
    }
}

/// What is sent: the program, compressed where the sandbox can unpack it.
/// Never held in memory: read from its file a part at a time ([`upload_from`]).
#[derive(Clone, Debug)]
pub struct Payload {
    /// The file sent: the program kept compressed, or for `raw` the program
    /// itself.
    pub gz_path: PathBuf,
    /// Its size, as it was when `sha256` was taken.
    pub gz_len: u64,
    /// `gz` or `raw`, as [`FINISH`] takes it.
    pub kind: &'static str,
    /// Of the file sent, lowercase hex.
    pub sha256: String,
    /// Of the program itself, before it was compressed.
    pub bin_sha256: String,
    /// The program's own size.
    pub bin_len: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// How many compressed programs are kept, the newest.
const GZ_KEPT: usize = 4;

/// How much of a program is read at once to hash or compress it.
const READ_BYTES: usize = 64 * 1024;

/// How many programs' digests are kept ([`Digests`]).
const DIGESTS_KEPT: usize = 16;

/// A program as its digests were taken: another size, or changed since,
/// and it is another. The change time tells one put in its place with the
/// same size and modified time (a reproducible build's are fixed).
#[derive(Clone, Debug, PartialEq, Eq)]
struct BinKey {
    bin: PathBuf,
    /// Where its compressed copy is kept.
    dir: PathBuf,
    len: u64,
    modified: SystemTime,
    changed: (i64, i64),
}

impl BinKey {
    fn of(bin: &Path, dir: &Path, meta: &std::fs::Metadata) -> std::io::Result<BinKey> {
        #[cfg(unix)]
        let changed = {
            use std::os::unix::fs::MetadataExt;
            (meta.ctime(), meta.ctime_nsec())
        };
        #[cfg(not(unix))]
        let changed = (0, 0);
        Ok(BinKey { bin: bin.to_path_buf(), dir: dir.to_path_buf(), len: meta.len(), modified: meta.modified()?, changed })
    }
}

/// A file, its size and its SHA-256 when it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Digested {
    path: PathBuf,
    len: u64,
    sha256: String,
}

/// The digests of the programs sent last, the latest first, so a program
/// sent again (to every sandbox a hub starts) is not read whole again.
#[derive(Default)]
struct Digests {
    kept: VecDeque<(BinKey, String, Option<Digested>)>,
}

impl Digests {
    /// The program's SHA-256, and its compressed copy where it has one.
    fn get(&mut self, key: &BinKey) -> Option<(String, Option<Digested>)> {
        let at = self.kept.iter().position(|(k, ..)| k == key)?;
        let found = self.kept.remove(at)?;
        self.kept.push_front(found.clone());
        Some((found.1, found.2))
    }

    /// Keeps them in place of any said of that program before.
    fn keep(&mut self, key: BinKey, bin_sha256: String, gz: Option<Digested>) {
        self.kept.retain(|(k, ..)| (&k.bin, &k.dir) != (&key.bin, &key.dir));
        self.kept.push_front((key, bin_sha256, gz));
        self.kept.truncate(DIGESTS_KEPT);
    }

    /// Lets go what is said of a program, by its SHA-256.
    fn forget(&mut self, bin_sha256: &str) {
        self.kept.retain(|(_, sha256, _)| sha256 != bin_sha256);
    }
}

static DIGESTS: Mutex<Digests> = Mutex::new(Digests { kept: VecDeque::new() });

fn locked(digests: &Mutex<Digests>) -> std::sync::MutexGuard<'_, Digests> {
    digests.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Why a program could not be hashed or compressed.
#[derive(Debug)]
enum CompressError {
    /// It is not what it was when it was looked at, or hashed: another was
    /// put in its place meanwhile.
    SourceChanged,
    /// It could not be read, or is none that is sent.
    SourceRead(std::io::Error),
    /// Its compressed copy could not be written (a full disk, a folder
    /// refused): it can still be sent as it is.
    CacheWrite(std::io::Error),
}

/// What [`write_atomic`] itself could not do.
impl From<std::io::Error> for CompressError {
    fn from(err: std::io::Error) -> CompressError {
        CompressError::CacheWrite(err)
    }
}

impl std::fmt::Display for CompressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompressError::SourceChanged => f.write_str("it changed while it was read"),
            CompressError::SourceRead(err) | CompressError::CacheWrite(err) => err.fmt(f),
        }
    }
}

/// Reads `file`, `len` bytes, to its end, [`READ_BYTES`] at a time, each
/// given to `each`: its SHA-256. One of another size has changed.
fn digest(file: std::fs::File, len: u64, mut each: impl FnMut(&[u8]) -> std::io::Result<()>) -> Result<String, CompressError> {
    // One byte past `len` tells a file that grew; no more of it is read.
    let mut reader = BufReader::with_capacity(READ_BYTES, file.take(len.saturating_add(1)));
    let (mut sha, mut read) = (Sha256::new(), 0u64);
    loop {
        let got = match reader.fill_buf() {
            Ok([]) => break,
            Ok(bytes) => {
                sha.update(bytes);
                each(bytes)?;
                bytes.len()
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(CompressError::SourceRead(err)),
        };
        reader.consume(got);
        read += got as u64;
    }
    if read != len {
        return Err(CompressError::SourceChanged);
    }
    Ok(hex(&sha.finalize()))
}

/// Passes on what is written, its size and SHA-256 taken on the way.
struct HashingWriter<W> {
    inner: W,
    sha: Sha256,
    len: u64,
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let wrote = self.inner.write(bytes)?;
        self.sha.update(&bytes[..wrote]);
        self.len += wrote as u64;
        Ok(wrote)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// How hard `pill-node` is compressed, once per release: 14% smaller at each
/// push than the fastest, for about 2 s more (105 MB to 40.0 MB in 2.8 s,
/// against 46.6 MB in 0.9 s; the default level's 38.9 MB takes 6.5 s).
const GZIP_LEVEL: flate2::Compression = flate2::Compression::new(3);

/// Compresses the program at `bin` (`len` bytes, of `bin_sha256`) into
/// `kept`, in one step.
fn compress(bin: &Path, len: u64, bin_sha256: &str, kept: &Path) -> Result<Digested, CompressError> {
    let (gz_len, sha256) = write_atomic(kept, 0o600, |tmp| {
        let out = HashingWriter { inner: BufWriter::with_capacity(READ_BYTES, tmp), sha: Sha256::new(), len: 0 };
        let mut encoder = flate2::write::GzEncoder::new(out, GZIP_LEVEL);
        // Kept under the program's own SHA-256: never another's bytes, had
        // it changed since that was taken.
        let source = std::fs::File::open(bin).map_err(CompressError::SourceRead)?;
        if digest(source, len, |bytes| encoder.write_all(bytes))? != bin_sha256 {
            return Err(CompressError::SourceChanged);
        }
        let mut out = encoder.finish()?;
        out.flush()?;
        Ok::<_, CompressError>((out.len, hex(&out.sha.finalize())))
    })?;
    Ok(Digested { path: kept.to_path_buf(), len: gz_len, sha256 })
}

/// The size of the file at `path`, unless it is empty or not there.
fn kept_len(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().filter(|meta| meta.is_file()).map(|meta| meta.len()).filter(|len| *len > 0)
}

/// The program at `bin` as it is sent: compressed when `gzip` (kept so,
/// by its own SHA-256, under `<data>/sandbox-bins/gz/`, at [`GZIP_LEVEL`], as
/// the first sandbox of a release waits for it, and taken from there next
/// time), else as it is. Its digests are kept too ([`Digests`]), so one
/// sent before and not changed since is not read again.
pub fn payload(data: &Path, bin: &Path, gzip: bool) -> Result<Payload, String> {
    payload_of(&DIGESTS, data, bin, gzip)
}

/// [`payload`], its digests kept in `digests`.
fn payload_of(digests: &Mutex<Digests>, data: &Path, bin: &Path, gzip: bool) -> Result<Payload, String> {
    payload_or_again(digests, data, bin, gzip, || ())
}

/// [`payload_of`]: a program replaced while it is read is read again, once,
/// as it is then. `hashed` is called once it is hashed, before it is
/// compressed (a test replaces it there).
fn payload_or_again(digests: &Mutex<Digests>, data: &Path, bin: &Path, gzip: bool, mut hashed: impl FnMut()) -> Result<Payload, String> {
    let made = match payload_once(digests, data, bin, gzip, &mut hashed) {
        Err(CompressError::SourceChanged) => payload_once(digests, data, bin, gzip, &mut hashed),
        made => made,
    };
    made.map_err(|why| format!("{}: {why}", bin.display()))
}

fn payload_once(digests: &Mutex<Digests>, data: &Path, bin: &Path, gzip: bool, hashed: &mut impl FnMut()) -> Result<Payload, CompressError> {
    let file = std::fs::File::open(bin).map_err(CompressError::SourceRead)?;
    let meta = file.metadata().map_err(CompressError::SourceRead)?;
    let len = meta.len();
    if len == 0 || len > MAX_BIN_BYTES {
        return Err(CompressError::SourceRead(std::io::Error::other(format!("it is empty or larger than {MAX_BIN_BYTES} bytes"))));
    }
    let dir = bins_dir(data).join("gz");
    let key = BinKey::of(bin, &dir, &meta).map_err(CompressError::SourceRead)?;
    let known = locked(digests).get(&key);
    let (bin_sha256, had) = match known {
        Some(known) => known,
        None => (digest(file, len, |_| Ok(()))?, None),
    };
    // Let go, or another size than it was made: never sent, made again.
    let spoilt = had.as_ref().is_some_and(|gz| kept_len(&gz.path) != Some(gz.len));
    let gz = had.filter(|_| !spoilt);
    let raw = |bin_sha256: String| Payload { gz_path: bin.to_path_buf(), gz_len: len, kind: "raw", sha256: bin_sha256.clone(), bin_sha256, bin_len: len };
    if !gzip {
        locked(digests).keep(key, bin_sha256.clone(), gz);
        return Ok(raw(bin_sha256));
    }
    let gz = match gz {
        Some(gz) => gz,
        None => {
            let kept = dir.join(format!("{bin_sha256}.gz"));
            let before = kept_len(&kept).filter(|_| !spoilt).and_then(|len| {
                let sha256 = digest(std::fs::File::open(&kept).ok()?, len, |_| Ok(())).ok()?;
                Some(Digested { path: kept.clone(), len, sha256 })
            });
            match before {
                Some(before) => before,
                None => {
                    hashed();
                    match compress(bin, len, &bin_sha256, &kept) {
                        Ok(made) => {
                            prune_kept(&dir, "gz");
                            made
                        }
                        // Kept compressed if it can be; sent all the same, as
                        // it is, if not. What is known of it is kept, so the
                        // next send only tries to compress it again.
                        Err(CompressError::CacheWrite(why)) => {
                            let now = std::fs::metadata(bin).and_then(|meta| BinKey::of(bin, &dir, &meta)).map_err(CompressError::SourceRead)?;
                            if now != key {
                                locked(digests).forget(&bin_sha256);
                                return Err(CompressError::SourceChanged);
                            }
                            eprintln!("pill-hub: pill-node could not be kept compressed at {}, so it is sent as it is: {why}", kept.display());
                            locked(digests).keep(key, bin_sha256.clone(), None);
                            return Ok(raw(bin_sha256));
                        }
                        // Not what was hashed: never sent as that.
                        Err(why) => {
                            locked(digests).forget(&bin_sha256);
                            return Err(why);
                        }
                    }
                }
            }
        }
    };
    locked(digests).keep(key, bin_sha256.clone(), Some(gz.clone()));
    Ok(Payload { gz_path: gz.path, gz_len: gz.len, kind: "gz", sha256: gz.sha256, bin_sha256, bin_len: len })
}

/// The program at `bin` as it is sent whole ([`send_tar`]).
struct Archive {
    /// A gzipped tar archive (at [`GZIP_LEVEL`]) of it alone, as `pill-node`.
    path: PathBuf,
    len: u64,
    /// Of the program itself.
    bin_sha256: String,
    bin_len: u64,
}

/// [`Archive`] of the program at `bin`: made once, and kept by the program's
/// own SHA-256 beside its compressed copy ([`payload`]).
fn archive(data: &Path, bin: &Path) -> Result<Archive, String> {
    let program = payload(data, bin, false)?;
    let dir = bins_dir(data).join("gz");
    let path = dir.join(format!("{}.tgz", program.bin_sha256));
    let len = match kept_len(&path) {
        Some(len) => len,
        None => {
            pack(bin, program.bin_len, &program.bin_sha256, &path).map_err(|why| format!("{}: {why}", bin.display()))?;
            prune_kept(&dir, "tgz");
            kept_len(&path).ok_or_else(|| format!("{} is not there", path.display()))?
        }
    };
    Ok(Archive { path, len, bin_sha256: program.bin_sha256, bin_len: program.bin_len })
}

/// Packs the program at `bin` (`len` bytes, of `bin_sha256`) into `kept`, in
/// one step.
fn pack(bin: &Path, len: u64, bin_sha256: &str, kept: &Path) -> Result<(), CompressError> {
    /// Archives are made of blocks of this size, and end with two of zeros.
    const BLOCK: u64 = 512;
    let mut header = tar::Header::new_ustar();
    header.set_path("pill-node")?;
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o755);
    header.set_size(len);
    header.set_cksum();
    write_atomic(kept, 0o600, |tmp| {
        let mut encoder = flate2::write::GzEncoder::new(BufWriter::with_capacity(READ_BYTES, tmp), GZIP_LEVEL);
        encoder.write_all(header.as_bytes())?;
        let source = std::fs::File::open(bin).map_err(CompressError::SourceRead)?;
        if digest(source, len, |bytes| encoder.write_all(bytes))? != bin_sha256 {
            return Err(CompressError::SourceChanged);
        }
        encoder.write_all(&vec![0u8; (len.next_multiple_of(BLOCK) - len + 2 * BLOCK) as usize])?;
        encoder.finish()?.flush()?;
        Ok(())
    })
}

/// Only the newest [`GZ_KEPT`] programs kept as `ending` are. What a hub that
/// stopped as it sent one left beside them (`.staged`,
/// [`crate::sandbox_daemon`]) goes a day later.
fn prune_kept(dir: &Path, ending: &str) {
    let mut kept: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == ending))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort_by_key(|k| std::cmp::Reverse(k.0));
    for (_, path) in kept.into_iter().skip(GZ_KEPT) {
        let _ = std::fs::remove_file(path);
    }
    #[cfg(unix)]
    for left in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "staged")) {
        use std::os::unix::fs::MetadataExt;
        // When it was put there: its other times are those of what it names.
        let day_ago = crate::now_ms() / 1000 - 24 * 60 * 60;
        if left.metadata().is_ok_and(|meta| meta.ctime() < day_ago) {
            let _ = std::fs::remove_file(left.path());
        }
    }
}

/// Runs one of this file's scripts in the sandbox: `sh -c <script> pill
/// <args>`.
/// How a script is run where `pill-node` is put: in a provider's sandbox,
/// or on an Agent-Managed server over SSH (`crate::agent_managed_nodes`).
pub(crate) trait Exec {
    async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String>;

    /// Whether an archive may be unpacked there in one call
    /// ([`Exec::upload_tar`]).
    async fn takes_tar(&self) -> bool {
        false
    }

    async fn upload_tar(&self, _tar: &TarUpload<'_>, _within: Duration) -> Result<TarUploaded, PluginError> {
        Err(PluginError { code: Some("unsupported".into()), message: "no archive is taken whole there".into(), transport: false, leaked: false })
    }
}

struct InSandbox<'a> {
    sandboxes: &'a crate::sandboxes::Sandboxes,
    provider: &'a SandboxProvider,
    sandbox: &'a str,
}

impl Exec for InSandbox<'_> {
    async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
        let mut command = vec!["sh", "-c", script, "pill"];
        command.extend_from_slice(args);
        self.sandboxes.exec_in(self.provider, self.sandbox, &command, stdin, within).await
    }

    async fn takes_tar(&self) -> bool {
        self.sandboxes.takes_tar(self.provider).await
    }

    async fn upload_tar(&self, tar: &TarUpload<'_>, within: Duration) -> Result<TarUploaded, PluginError> {
        self.sandboxes.upload_tar(self.provider, self.sandbox, tar, within).await
    }
}

/// Why `pill-node` could not be put into a sandbox, by what failed: the
/// way to it, the hub having none to send, or the sandbox itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnsureErrorKind {
    /// The way to the sandbox: its provider's plugin could not run or
    /// reach it, or said it failed (its JSON error on stdout), or what was
    /// said is plainly a transport's (timed out, a connection refused or
    /// reset, a bad gateway, …). Never the sandbox's release.
    Transport,
    /// No `pill-node` the sandbox can run is had on the hub (none named,
    /// beside it or published for its release), or the sandbox is not one
    /// it can be put in (not Linux, not x86_64 or aarch64, no `base64`).
    BinaryUnavailable,
    /// The sandbox refused it: a script it ran failed (a program not
    /// found, not arrived whole, would not unpack or run there).
    Guest,
    /// Whoever sent it let it go before it was put in place
    /// ([`Push::may_replace`]): what is there stays, untouched.
    Withheld,
}

/// Why `pill-node` could not be put into a sandbox ([`ensure_in_sandbox_for`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnsureError {
    pub kind: EnsureErrorKind,
    /// The provider's plugin's own error code, where it said one.
    pub code: Option<String>,
    /// A failure on the way that may pass: tried again.
    pub transient: bool,
    /// What is shown, redacted.
    pub message: String,
}

impl EnsureError {
    pub fn transport(code: Option<String>, transient: bool, message: String) -> EnsureError {
        EnsureError { kind: EnsureErrorKind::Transport, code, transient, message }
    }

    pub fn unavailable(message: String) -> EnsureError {
        EnsureError { kind: EnsureErrorKind::BinaryUnavailable, code: None, transient: false, message }
    }

    pub fn guest(message: String) -> EnsureError {
        EnsureError { kind: EnsureErrorKind::Guest, code: None, transient: false, message }
    }

    pub(crate) fn withheld() -> EnsureError {
        EnsureError { kind: EnsureErrorKind::Withheld, code: None, transient: false, message: "what is there is in use, and was kept".into() }
    }

    /// The hub had none to send, or the sandbox refused the one sent:
    /// another program may do.
    pub(crate) fn is_refusal(&self) -> bool {
        matches!(self.kind, EnsureErrorKind::BinaryUnavailable | EnsureErrorKind::Guest)
    }

    /// The way to the sandbox failed, not the sandbox nor the hub's program.
    pub fn is_transport(&self) -> bool {
        self.kind == EnsureErrorKind::Transport
    }

    /// Tried again: a transport failure that may pass.
    fn retryable(&self) -> bool {
        self.is_transport() && self.transient
    }

    /// The same, its words put in `context`.
    fn context(self, context: impl FnOnce(&str) -> String) -> EnsureError {
        EnsureError { message: context(&self.message), ..self }
    }
}

impl std::fmt::Display for EnsureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EnsureError {}

/// How many pushes into one provider's sandboxes fail on the way in a row
/// (each a retryable [`EnsureErrorKind::Transport`] failure, after its own
/// tries again) before its pushes are paused ([`PushLimiter`]).
pub const PUSH_BREAKER_THRESHOLD: usize = 3;

/// How long a provider's pushes are paused once they keep failing on the
/// way: then one push alone tries the way again.
pub const PUSH_BREAKER_COOLDOWN: Duration = Duration::from_secs(30);

/// How long a push waits for its turn behind its provider's others before
/// it fails on the way (`timeout`). Long enough to queue behind a fleet's
/// worth of sandboxes all upgraded at once as a release rolls out (each
/// push a probe, a send and its tries again), and less than the wait a
/// turn gives its sandbox to be made ready by default
/// (`PILL_HUB_SANDBOX_WAKE_MS`, 420 s). Only the wait for the turn is
/// bounded: the probe, the send and its tries again come after it, so a
/// push that got its turn late may outlast its thread's wait. So may one
/// still queued where that wait is set shorter. Never capped to it: the
/// thread's message is then parked, not failed, and the push keeps its
/// place, where one given up would begin again at the back.
pub const PUSH_PERMIT_WAIT: Duration = Duration::from_secs(180);

/// What is said around the name of the provider whose sandbox `pill-node`
/// could not be put into, lowercase: read without it by `runner::recovery`.
pub(crate) const PUT_INTO: (&str, &str) = ("could not be put into ", "'s sandbox (release ");

/// What a push says when no turn at its provider came within
/// [`PUSH_PERMIT_WAIT`] ([`PushLimiter::acquire`]): read as passing by a
/// turn's sandbox start ([`crate::runner::sandbox_says_transient`]) and a
/// transfer's wake ([`crate::sandbox_links::transfer_wake_passes`]), so the
/// turn waits and is tried again, never failed.
pub const PUSH_NO_TURN: &str = "no turn to push pill-node into this provider's sandboxes";

/// How a push refused at once while its provider's breaker is open (or
/// half-open, its one push trying the way again) begins: passing as
/// [`PUSH_NO_TURN`] is.
pub const PUSH_BREAKER_SAID: &str = "pushes of pill-node into this provider's sandboxes";

/// What a push with no turn says besides where the hub's bulk uploads
/// ([`crate::sandboxes::BulkUploadLimiter`]) had no place for it at any
/// provider: another would keep it waiting as long.
pub const PUSH_HUB_BUSY: &str = "hub bulk upload limit";

/// Whether `why` is a push's wait for the hub's bulk uploads over all
/// providers ([`PUSH_HUB_BUSY`]), wherever in it: neither its provider's
/// doing nor its sandbox's.
pub(crate) fn is_hub_bulk_wait(why: &str) -> bool {
    is_push_limiter_wait(why) && why.contains(PUSH_HUB_BUSY)
}

/// Whether `why` is the hub's own wait to push ([`PUSH_NO_TURN`],
/// [`PUSH_BREAKER_SAID`]), wherever in it: nothing was asked of the
/// sandbox, so it says nothing against it, nor against the warm base it
/// was booted from.
pub(crate) fn is_push_limiter_wait(why: &str) -> bool {
    why.contains(PUSH_NO_TURN) || why.contains(PUSH_BREAKER_SAID)
}

/// How a push takes its turn at its provider ([`PushLimiter`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushTurn {
    /// Waits for one, [`PUSH_PERMIT_WAIT`] at most: what it puts in is
    /// needed before anything runs there.
    Wait,
    /// Only one free now, else fails at once ([`PUSH_NO_TURN`]): what is
    /// there already serves meanwhile.
    Now,
    /// A warm base's staging sandbox: its provider's one slot kept for
    /// those, never behind its threads' sandboxes, which boot cold until
    /// the base is made.
    WarmBase,
}

/// Asked once everything is sent, just before it is put in place: whether
/// it may be.
pub(crate) type MayReplace<'a> = &'a (dyn Fn() -> futures_util::future::BoxFuture<'a, bool> + Send + Sync);

/// How a push is made: how it takes its turn, and whether it may replace
/// what is there once it has been sent (none: it may).
#[derive(Clone, Copy)]
pub(crate) struct Push<'a> {
    pub turn: PushTurn,
    pub may_replace: Option<MayReplace<'a>>,
}

impl From<PushTurn> for Push<'_> {
    fn from(turn: PushTurn) -> Self {
        Push { turn, may_replace: None }
    }
}

/// A provider's pushes failing on the way: how many in a row, until when
/// they are paused, whether the one push trying the way again runs now,
/// and the last one's words (redacted). Its `epoch` is begun anew each time
/// it closes or trips: the push trying the way again is marked with the one
/// it began in, so a push from one before ([`PushPermit::settle`], or
/// dropped) never counts as it, nor lets go of the mark of the one trying
/// now. `probing` is set only while the one push marked with this `epoch`
/// runs.
#[derive(Default)]
struct Breaker {
    failures: usize,
    open_until: Option<tokio::time::Instant>,
    probing: bool,
    last: Option<String>,
    epoch: u64,
}

impl Breaker {
    /// Closed: its count begun again, a new epoch.
    fn reset(&mut self) {
        self.failures = 0;
        self.open_until = None;
        self.probing = false;
        self.last = None;
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Paused until `until`, a new epoch: no push of one before tries the
    /// way again for it.
    fn trip(&mut self, until: tokio::time::Instant) {
        self.open_until = Some(until);
        self.probing = false;
        self.epoch = self.epoch.wrapping_add(1);
    }
}

/// One provider's pushes: their bound, their breaker, and the waiters woken
/// the moment it trips.
struct Lane {
    sem: Arc<tokio::sync::Semaphore>,
    /// The one slot of its warm base's pushes ([`PushTurn::WarmBase`]),
    /// beside `sem`; the breaker is the same.
    warm_sem: Arc<tokio::sync::Semaphore>,
    /// The slots of the parts on their way, shared by the pushes of both
    /// ([`PROVIDER_UPLOAD_PARTS`]).
    parts: Arc<tokio::sync::Semaphore>,
    breaker: Mutex<Breaker>,
    tripped: tokio::sync::Notify,
}

impl Lane {
    fn breaker(&self) -> std::sync::MutexGuard<'_, Breaker> {
        self.breaker.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Bounds how many pushes of `pill-node` run at once into one provider's
/// sandboxes ([`MAX_CONCURRENT_PUSHES_PER_PROVIDER`]): one semaphore per
/// provider, held by a hub's own [`crate::sandboxes::Sandboxes`], so no
/// two hubs (nor tests) share one. A push holds its permit from its probe
/// to its program put in place; failed or cancelled (its future dropped),
/// the permit is let go with it.
///
/// Each provider's pushes also have a breaker: once
/// [`PUSH_BREAKER_THRESHOLD`] in a row fail on the way, its pushes fail at
/// once (`circuit_open`, a transient transport failure) for
/// [`PUSH_BREAKER_COOLDOWN`], those waiting their turn too, instead of
/// queueing behind tries again that will fail; then one push alone tries
/// the way again, and the breaker closes when it gets through (or the
/// sandbox itself answers), or opens again when it fails on the way. A
/// push waits [`PUSH_PERMIT_WAIT`] at most for its turn.
///
/// Beside that bound, one push at a time into a warm base's staging sandbox
/// ([`PushLimiter::acquire_warm`]), under the same breaker. The parts all
/// of them have on their way share [`PROVIDER_UPLOAD_PARTS`] slots.
///
/// A hub's own ([`PushLimiter::with_bulk_uploads`]) counts each push among
/// the hub's bulk uploads too, over all of its providers: that place is taken
/// after its turn at its provider, within the same wait, and held as long.
pub struct PushLimiter {
    bulk: Option<Arc<BulkUploadLimiter>>,
    limit: AtomicUsize,
    threshold: AtomicUsize,
    cooldown_ms: AtomicU64,
    permit_wait_ms: AtomicU64,
    per: Mutex<HashMap<SandboxProviderId, Arc<Lane>>>,
}

impl Default for PushLimiter {
    fn default() -> PushLimiter {
        PushLimiter::new(MAX_CONCURRENT_PUSHES_PER_PROVIDER)
    }
}

fn millis(wait: Duration) -> u64 {
    u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)
}

/// Whole seconds, at least one, as a pause is said.
fn secs(wait: Duration) -> u64 {
    wait.as_millis().div_ceil(1000).max(1) as u64
}

impl PushLimiter {
    /// At most `limit` pushes at once per provider (one at the least).
    pub fn new(limit: usize) -> PushLimiter {
        PushLimiter {
            bulk: None,
            limit: AtomicUsize::new(limit.max(1)),
            threshold: AtomicUsize::new(PUSH_BREAKER_THRESHOLD),
            cooldown_ms: AtomicU64::new(millis(PUSH_BREAKER_COOLDOWN)),
            permit_wait_ms: AtomicU64::new(millis(PUSH_PERMIT_WAIT)),
            per: Mutex::default(),
        }
    }

    /// [`PushLimiter::new`], its breaker tripped after `threshold` pushes
    /// in a row fail on the way (one at the least) and paused `cooldown`.
    pub fn with_breaker(self, threshold: usize, cooldown: Duration) -> PushLimiter {
        self.set_breaker(threshold, cooldown);
        self
    }

    /// [`PushLimiter::new`], a push waiting `wait` at most for its turn.
    pub fn with_permit_wait(self, wait: Duration) -> PushLimiter {
        self.set_permit_wait(wait);
        self
    }

    /// [`PushLimiter::new`], each push one of the uploads `bulk` bounds.
    pub fn with_bulk_uploads(mut self, bulk: Arc<BulkUploadLimiter>) -> PushLimiter {
        self.bulk = Some(bulk);
        self
    }

    pub fn limit(&self) -> usize {
        self.limit.load(Ordering::Relaxed)
    }

    /// The bound for providers not pushed to yet: a provider's is fixed by
    /// its first push.
    pub fn set_limit(&self, limit: usize) {
        self.limit.store(limit.max(1), Ordering::Relaxed);
    }

    /// How many pushes in a row fail on the way before a provider's are
    /// paused (one at the least), and for how long.
    pub fn set_breaker(&self, threshold: usize, cooldown: Duration) {
        self.threshold.store(threshold.max(1), Ordering::Relaxed);
        self.cooldown_ms.store(millis(cooldown), Ordering::Relaxed);
    }

    /// How long a push waits at most for its turn.
    pub fn set_permit_wait(&self, wait: Duration) {
        self.permit_wait_ms.store(millis(wait), Ordering::Relaxed);
    }

    fn cooldown(&self) -> Duration {
        Duration::from_millis(self.cooldown_ms.load(Ordering::Relaxed))
    }

    fn permit_wait(&self) -> Duration {
        Duration::from_millis(self.permit_wait_ms.load(Ordering::Relaxed))
    }

    fn lane(&self, provider: &SandboxProviderId) -> Arc<Lane> {
        let mut per = self.per.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        per.entry(provider.clone())
            .or_insert_with(|| Arc::new(Lane { sem: Arc::new(tokio::sync::Semaphore::new(self.limit())), warm_sem: Arc::new(tokio::sync::Semaphore::new(1)), parts: Arc::new(tokio::sync::Semaphore::new(PROVIDER_UPLOAD_PARTS)), breaker: Mutex::default(), tripped: tokio::sync::Notify::new() }))
            .clone()
    }

    /// Why a push fails at once while its provider's breaker is open, or
    /// half-open with its one push trying the way again; `None` when it may
    /// go on.
    fn refused(breaker: &Breaker, now: tokio::time::Instant) -> Option<EnsureError> {
        let until = breaker.open_until?;
        let last = breaker.last.as_deref().unwrap_or("it failed on the way");
        let message = if now < until {
            format!("{PUSH_BREAKER_SAID} are paused for {} s, as those before kept failing on the way: {last}", secs(until - now))
        } else if breaker.probing {
            format!("{PUSH_BREAKER_SAID} wait for the one trying the way again, as those before kept failing on the way: {last}")
        } else {
            return None;
        };
        Some(EnsureError::transport(Some("circuit_open".into()), true, message))
    }

    /// A push's permit for `provider`, waited for while as many as its
    /// bound run, [`PUSH_PERMIT_WAIT`] at most: held until dropped. Refused
    /// at once (and those waiting, the moment it trips) while the
    /// provider's breaker is open; once it is half-open, the one push that
    /// tries the way again.
    pub async fn acquire(&self, provider: &SandboxProviderId) -> Result<PushPermit, EnsureError> {
        let lane = self.lane(provider);
        self.acquire_in(provider, &lane, &lane.sem, self.limit()).await
    }

    /// [`PushLimiter::acquire`], for a push into a warm base's staging
    /// sandbox: its provider's one slot for those, never behind the
    /// pushes into its threads' sandboxes nor one of their permits. Under
    /// the same breaker, and waited for as long at most.
    pub async fn acquire_warm(&self, provider: &SandboxProviderId) -> Result<PushPermit, EnsureError> {
        let lane = self.lane(provider);
        self.acquire_in(provider, &lane, &lane.warm_sem, 1).await
    }

    /// [`PushLimiter::acquire`], never waiting: a permit free now, else
    /// refused at once ([`PUSH_NO_TURN`]), as while the breaker is open. Never
    /// the last place among the hub's bulk uploads
    /// ([`BulkUploadLimiter::try_acquire_opportunistic`]): what is there
    /// already serves meanwhile.
    pub fn try_acquire(&self, provider: &SandboxProviderId) -> Result<PushPermit, EnsureError> {
        let lane = self.lane(provider);
        if let Some(refused) = Self::refused(&lane.breaker(), tokio::time::Instant::now()) {
            return Err(refused);
        }
        let permit = lane.sem.clone().try_acquire_owned().map_err(|why| match why {
            tokio::sync::TryAcquireError::NoPermits => Self::no_turn(format!("right now ({} at once already)", self.limit())),
            tokio::sync::TryAcquireError::Closed => Self::closed(),
        })?;
        let bulk = match &self.bulk {
            Some(bulk) => Some(bulk.try_acquire_opportunistic(provider.as_str()).ok_or_else(|| Self::no_turn(format!("right now ({PUSH_HUB_BUSY} of {} busy)", bulk.limit())))?),
            None => None,
        };
        self.begin(&lane, permit, bulk)
    }

    /// Whether [`PushLimiter::try_acquire`] would have a turn now.
    pub fn can_try_now(&self, provider: &SandboxProviderId) -> bool {
        let lane = self.per.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(provider).cloned();
        let turn = lane.is_none_or(|lane| lane.sem.available_permits() > 0 && Self::refused(&lane.breaker(), tokio::time::Instant::now()).is_none());
        turn && self.bulk.as_ref().is_none_or(|bulk| bulk.has_opportunistic_slot(provider.as_str()))
    }

    /// A push's permit by its `turn`.
    async fn take(&self, provider: &SandboxProviderId, turn: PushTurn) -> Result<PushPermit, EnsureError> {
        match turn {
            PushTurn::Wait => self.acquire(provider).await,
            PushTurn::Now => self.try_acquire(provider),
            PushTurn::WarmBase => self.acquire_warm(provider).await,
        }
    }

    fn closed() -> EnsureError {
        EnsureError::transport(None, false, "the hub sends no more pill-node into sandboxes".into())
    }

    /// No turn came ([`PUSH_NO_TURN`]): `when`, and what has them all.
    fn no_turn(when: String) -> EnsureError {
        EnsureError::transport(Some("timeout".into()), true, format!("{PUSH_NO_TURN} {when}"))
    }

    /// [`PushLimiter::acquire`], of `sem`'s permits, `at_once` in all: then
    /// its place among the hub's bulk uploads, within the one wait. Let go
    /// before it has both, it was never begun: nothing is counted against
    /// the provider. Late for that place, it says whether the hub had none
    /// for any provider ([`PUSH_HUB_BUSY`]), or this one its whole share of
    /// them while another had room.
    async fn acquire_in(&self, provider: &SandboxProviderId, lane: &Arc<Lane>, sem: &Arc<tokio::sync::Semaphore>, at_once: usize) -> Result<PushPermit, EnsureError> {
        let wait = self.permit_wait();
        let deadline = tokio::time::Instant::now() + wait;
        let late = |of: String| Self::no_turn(format!("came within {} s ({of})", secs(wait)));
        let permit = Self::unless_tripped(lane, deadline, sem.clone().acquire_owned(), || late(format!("{at_once} at once already"))).await?.map_err(|_| Self::closed())?;
        let bulk = match &self.bulk {
            Some(bulk) => {
                let busy = || match bulk.available() {
                    0 => format!("{PUSH_HUB_BUSY} of {} busy", bulk.limit()),
                    _ => format!("{} of the hub's bulk uploads its own already", bulk.provider_limit()),
                };
                Some(Self::unless_tripped(lane, deadline, bulk.acquire(provider.as_str()), || late(busy())).await?)
            }
            None => None,
        };
        self.begin(lane, permit, bulk)
    }

    /// Waits for `turn` until `deadline`, past which it is `late`: refused at
    /// once while the provider's breaker is open, and the moment it trips.
    /// `turn` is waited for all along, so it keeps its place in the queue.
    async fn unless_tripped<T>(lane: &Lane, deadline: tokio::time::Instant, turn: impl Future<Output = T>, late: impl FnOnce() -> EnsureError) -> Result<T, EnsureError> {
        tokio::pin!(turn);
        loop {
            // Waited on before the breaker is read, so no trip is missed.
            let tripped = lane.tripped.notified();
            tokio::pin!(tripped);
            tripped.as_mut().enable();
            if let Some(refused) = Self::refused(&lane.breaker(), tokio::time::Instant::now()) {
                return Err(refused);
            }
            tokio::select! {
                biased;
                had = &mut turn => return Ok(had),
                // Refused above; or closed again (or its pause over) before
                // this one woke: back to waiting its turn, within the same
                // wait.
                () = &mut tripped => {}
                () = tokio::time::sleep_until(deadline) => return Err(late()),
            }
        }
    }

    /// A push with its permit in hand: refused if the breaker opened (or a
    /// push began trying the way again) before it had it; the one trying
    /// the way again, where the breaker is half-open.
    fn begin(&self, lane: &Arc<Lane>, permit: tokio::sync::OwnedSemaphorePermit, bulk: Option<BulkUploadPermit>) -> Result<PushPermit, EnsureError> {
        let probe = {
            let mut breaker = lane.breaker();
            if let Some(refused) = Self::refused(&breaker, tokio::time::Instant::now()) {
                return Err(refused);
            }
            breaker.open_until.is_some().then(|| {
                breaker.probing = true;
                breaker.epoch
            })
        };
        Ok(PushPermit { _bulk: bulk, _permit: permit, lane: Arc::clone(lane), probe, threshold: self.threshold.load(Ordering::Relaxed).max(1), cooldown: self.cooldown() })
    }

    /// The permits free now for `provider`'s threads' sandboxes.
    pub fn available(&self, provider: &SandboxProviderId) -> usize {
        self.per.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(provider).map_or_else(|| self.limit(), |lane| lane.sem.available_permits())
    }
}

/// A push's turn at its provider ([`PushLimiter::acquire`]): its permit,
/// and, the one push trying the way again, that mark (the breaker's epoch
/// it began in). Dropped unsettled (its push cancelled), the mark is let go
/// (while its epoch is the breaker's still) and nothing is counted against
/// the provider.
pub struct PushPermit {
    /// Its place among the hub's bulk uploads, where they are bounded: taken
    /// after its permit, so given back before it.
    _bulk: Option<BulkUploadPermit>,
    _permit: tokio::sync::OwnedSemaphorePermit,
    lane: Arc<Lane>,
    probe: Option<u64>,
    threshold: usize,
    cooldown: Duration,
}

impl PushPermit {
    /// Whether this began as the one push trying the way again.
    pub fn is_probe(&self) -> bool {
        self.probe.is_some()
    }

    /// How its push ended (`None`: put in place), as the breaker counts
    /// it: through (or the sandbox's own answer) closes it; a failure on
    /// the way that may pass counts, and trips it at its threshold (or at
    /// once, when it was the push trying the way again); any other leaves
    /// it as it is. Only the push trying the way again in the breaker's
    /// epoch still counts as that one: one begun before it last closed or
    /// tripped counts as any other.
    pub fn settle(mut self, failed: Option<&EnsureError>) {
        let probe = self.probe.take();
        let mut breaker = self.lane.breaker();
        match failed {
            None => breaker.reset(),
            Some(error) if error.kind == EnsureErrorKind::Guest => breaker.reset(),
            Some(error) if error.retryable() => {
                let is_probe = probe == Some(breaker.epoch);
                breaker.failures += 1;
                breaker.last = Some(said(&error.message));
                if is_probe {
                    breaker.probing = false;
                }
                if is_probe || breaker.failures >= self.threshold {
                    breaker.trip(tokio::time::Instant::now() + self.cooldown);
                    drop(breaker);
                    self.lane.tripped.notify_waiters();
                }
            }
            Some(_) => {
                if probe == Some(breaker.epoch) {
                    breaker.probing = false;
                }
            }
        }
    }
}

impl Drop for PushPermit {
    fn drop(&mut self) {
        if let Some(epoch) = self.probe {
            let mut breaker = self.lane.breaker();
            if breaker.epoch == epoch {
                breaker.probing = false;
            }
        }
    }
}

/// What the sandbox said, fit to show.
fn said(err: &str) -> String {
    crate::sandboxes::redact_token(err.trim()).chars().take(300).collect()
}

/// A Pill Sandbox Plugin's own error, as every plugin says one: JSON on
/// its stdout's last line that is not blank (`{"error":{"code":…,
/// "message":…}}`), as `crate::sandboxes::answer_err` reads a call's. Its
/// code (where it said one) and its words. Its error said as words alone
/// (`{"error":"…"}`, not blank) is taken as words with no code, as the
/// plugin's process failing.
pub fn plugin_error(stdout: &str) -> Option<(Option<String>, String)> {
    let line = stdout.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let error = value.get("error")?;
    if let Some(words) = error.as_str() {
        let words = words.trim();
        return (!words.is_empty()).then(|| (None, words.to_owned()));
    }
    let error = error.as_object()?;
    let text = |field: &str| error.get(field).and_then(serde_json::Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    let (code, message) = (text("code"), text("message"));
    if code.is_none() && message.is_none() {
        return None;
    }
    Some((code, message.unwrap_or_default()))
}

/// [`plugin_error`], as one line to show (redacted): its code and its
/// words, the code alone where it said no words.
pub fn plugin_error_said(stdout: &str) -> Option<String> {
    let (code, message) = plugin_error(stdout)?;
    let line = match code {
        Some(code) if message.is_empty() => code,
        Some(code) if !message.contains(&code) => format!("{code}: {message}"),
        _ => message,
    };
    Some(said(&line))
}

/// Why a script failed, as it is shown: the plugin's own JSON error (and
/// any stderr beside it); else its stderr; else its stdout; else its exit.
pub(crate) fn exec_failed(code: Option<i32>, out: &str, err: &str) -> String {
    let err = said(err);
    if let Some(plugin) = plugin_error_said(out) {
        return if err.is_empty() { plugin } else { format!("{plugin} (stderr: {err})") };
    }
    if !err.is_empty() {
        return err;
    }
    match said(out) {
        out if !out.is_empty() => out,
        _ => exit_said(code),
    }
}

/// A script's exit as it is said: its code, or that a signal ended it. Read
/// again by a turn's sandbox start and a transfer's wake
/// ([`crate::runner::sandbox_says_transient`]).
fn exit_said(code: Option<i32>) -> String {
    match code {
        Some(code) => format!("it exited {code}"),
        None => "it was ended by a signal".into(),
    }
}

/// Whether an exit says the script was cut off from outside: ended by a
/// signal itself (`None`), or by `SIGHUP`, `SIGINT`, `SIGKILL`, `SIGPIPE` or
/// `SIGTERM` as a shell says it (128 and the signal). Never a fault of the
/// program's own (`SIGILL`, `SIGABRT`, `SIGBUS`, `SIGFPE`, `SIGSEGV`), nor
/// any other exit.
fn is_signal_interrupted(code: Option<i32>) -> bool {
    matches!(code, None | Some(129 | 130 | 137 | 141 | 143))
}

/// The exit of a plugin's `exec` it stopped past its time, as `timeout(1)`
/// says it.
const TIMED_OUT_EXIT: i32 = 124;

/// A plugin's error codes that say a failure on the way that may pass.
/// Any other (`unauthorized`, `payment_required`, `not_found`,
/// `invalid_input`, `bad_args`, `unsupported`, `no_credential`,
/// `not_private`, `inbound_closed`, or one pill does not know) never does.
const TRANSIENT_CODES: &[&str] = &["network", "timeout", "rate_limited", "capacity_exhausted", "sandbox_stopping", "bad_answer", "internal", "unavailable", "http_5xx"];

/// Whether a plugin's error code says a failure that may pass: one of
/// [`TRANSIENT_CODES`], or an HTTP 5xx however written (`503`,
/// `http_502`).
pub fn transient_code(code: &str) -> bool {
    let code = code.trim().to_ascii_lowercase();
    if TRANSIENT_CODES.contains(&code.as_str()) {
        return true;
    }
    let status = code.strip_prefix("http_").or_else(|| code.strip_prefix("http")).unwrap_or(&code);
    status.len() == 3 && status.starts_with('5') && status[1..].chars().all(|c| c.is_ascii_digit() || c == 'x')
}

/// Words that are plainly a transport's, whoever said them (`the command
/// ran past <n> s and was stopped`: a plugin's, of an `exec` out of time).
const TRANSPORT_WORDS: &[&str] = &["timed out", "timeout", "the command ran past", "did not accept a connection", "connection refused", "connection reset", "broken pipe", "unexpected eof", "dial tcp", "network is unreachable", "no route to host", "bad gateway", "service unavailable", "gateway timeout"];

fn says_transport(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    TRANSPORT_WORDS.iter().any(|w| text.contains(w))
}

/// Which script a failure is of, as it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Probe,
    Stage,
    Finish,
}

/// What a script's failure (exit `code`, its stdout and stderr) is: the
/// plugin's own JSON error, a transport's; else the sandbox's own word (a
/// program not found, 127, or [`FINISH`]'s refusals, 3 to 5), its own;
/// else cut off by a signal ([`is_signal_interrupted`]) or stopped past its
/// time ([`TIMED_OUT_EXIT`]), a transport's, its exit always said
/// ([`exit_said`]); else plainly a transport's words, a transport's; else
/// its own.
fn classify(step: Step, code: Option<i32>, out: &str, err: &str) -> EnsureError {
    let message = exec_failed(code, out, err);
    if let Some((plugin, _)) = plugin_error(out) {
        // No code: the plugin's process failed, as `answer_err` takes it.
        let transient = plugin.as_deref().is_none_or(transient_code);
        return EnsureError::transport(plugin, transient, message);
    }
    let guests_word = code == Some(127) || (step == Step::Finish && matches!(code, Some(3..=5)));
    if !guests_word && (is_signal_interrupted(code) || code == Some(TIMED_OUT_EXIT)) {
        let exit = exit_said(code);
        let message = if message.contains(&exit) { message } else { format!("{message} ({exit})") };
        return EnsureError::transport(None, true, message);
    }
    if !guests_word && (says_transport(err) || says_transport(out)) {
        return EnsureError::transport(None, true, message);
    }
    EnsureError::guest(message)
}

/// Runs one of this file's scripts (`step`), tried again after each of
/// `backoff` while it fails on the way ([`EnsureError::retryable`]), never
/// once the sandbox itself refused. What it printed; else why it failed,
/// with its exit.
async fn run_step(exec: &impl Exec, step: Step, script: &str, args: &[&str], stdin: Option<&[u8]>, within: Duration, backoff: &[Duration]) -> Result<String, (EnsureError, Option<i32>)> {
    let mut waits = backoff.iter();
    loop {
        let (error, exit) = match exec.run(script, args, stdin.map(<[u8]>::to_vec), within).await {
            Ok((Some(0), out, _)) => return Ok(out),
            Ok((code, out, err)) => (classify(step, code, &out, &err), code),
            Err(why) => {
                let why = said(&why);
                (EnsureError::transport(None, true, if why.is_empty() { "the sandbox could not be reached".into() } else { why }), None)
            }
        };
        match waits.next() {
            Some(wait) if error.retryable() => {
                eprintln!("pill-hub: putting pill-node into a sandbox failed on the way ({step:?}), tried again in {} ms: {}", wait.as_millis(), error.message);
                tokio::time::sleep(*wait).await;
            }
            _ => return Err((error, exit)),
        }
    }
}

/// Asks the sandbox what it is, and where Pill's own folder is in it
/// ([`home_said`]), tried again after each of `backoff` while it fails on
/// the way.
async fn probe_with(exec: &impl Exec, backoff: &[Duration]) -> Result<(Guest, Option<String>), EnsureError> {
    let out = run_step(exec, Step::Probe, PROBE, &[], None, PROBE_WITHIN, backoff).await.map_err(|(error, _)| error.context(|why| format!("the sandbox could not say what it is: {why}")))?;
    Ok((parse_probe(&out).map_err(EnsureError::unavailable)?, home_said(&out)))
}

/// Asks the sandbox what it is: also a dial that changes nothing on it
/// (`agent_managed_nodes`). Asked once.
pub(crate) async fn probe(exec: &impl Exec) -> Result<Guest, String> {
    probe_with(exec, &[]).await.map(|(guest, _)| guest).map_err(|error| error.message)
}

/// Base64 in lines of 76, as `base64 -d` takes it everywhere.
fn base64_lines(bytes: &[u8]) -> Vec<u8> {
    let text = crate::pictures::base64_encode(bytes);
    let mut out = Vec::with_capacity(text.len() + text.len() / 76 + 1);
    for line in text.as_bytes().chunks(76) {
        out.extend_from_slice(line);
        out.push(b'\n');
    }
    out
}

/// The hub's own copy could not be read as it was hashed: what is said of
/// it is let go, so it is read whole again next time.
fn unread(payload: &Payload, why: &str) -> EnsureError {
    locked(&DIGESTS).forget(&payload.bin_sha256);
    EnsureError::unavailable(format!("{}: {why}", payload.gz_path.display()))
}

/// How many of a send's parts are on their way at once: its own bound, and
/// the slots it shares with its provider's other pushes, where it has one.
#[derive(Clone, Copy)]
struct PartSlots<'a> {
    at_once: usize,
    shared: Option<&'a tokio::sync::Semaphore>,
}

impl<'a> PartSlots<'a> {
    /// A slot for one part, waited for: held until dropped. None where none
    /// are shared (nor are they ever closed).
    async fn take(self) -> Option<tokio::sync::SemaphorePermit<'a>> {
        self.shared?.acquire().await.ok()
    }
}

/// A name for one send, no other's in its sandbox: when it began, so what is
/// left of one before is told from what is of one since ([`STAGE_PART`]).
fn send_name() -> String {
    let random = crate::keys::random_hex(4).unwrap_or_else(|_| std::process::id().to_string());
    format!("{:013}-{random}", crate::now_ms().max(0))
}

/// Sends `payload`, read from `file` (its own, opened), in parts of `chunk`
/// bytes, as many at once as `slots` lets ([`send_parts`]), and puts it in place
/// ([`FINISH`]): each step tried again after each of `backoff` while it
/// fails on the way. A file that is not the size it was hashed at (cut
/// short, or grown) is never put in place. Parts that could not all be sent
/// are let go, unless the way there is what failed (the next send's first
/// part begins anew). What was kept compressed is let go only when the
/// sandbox could not unpack it, never for a failure on the way.
async fn upload_from(exec: &impl Exec, payload: &Payload, file: tokio::fs::File, chunk: usize, slots: PartSlots<'_>, backoff: &[Duration], may_replace: Option<MayReplace<'_>>) -> Result<(), EnsureError> {
    let size = payload.gz_len;
    if size == 0 {
        return Err(EnsureError::unavailable("nothing to send".into()));
    }
    let chunk = chunk.max(1) as u64;
    let parts = size.div_ceil(chunk);
    let name = send_name();
    if let Err(error) = send_parts(exec, payload, file, chunk, parts, &name, slots, backoff).await {
        if !error.is_transport() {
            let _ = exec.run(STAGE_CLEAN, &[&name], None, CLEAN_WITHIN).await;
        }
        return Err(error);
    }
    if let Some(may_replace) = may_replace {
        if !may_replace().await {
            return Err(EnsureError::withheld());
        }
    }
    let (size, count, bin_len) = (size.to_string(), parts.to_string(), payload.bin_len.to_string());
    match run_step(exec, Step::Finish, FINISH, &[&payload.sha256, payload.kind, &size, &count, &payload.bin_sha256, &bin_len, &name], None, STEP_WITHIN, backoff).await {
        Ok(_) => Ok(()),
        Err((error, exit)) => {
            if error.kind == EnsureErrorKind::Guest && matches!(exit, Some(3 | 4)) {
                // Not what was hashed (3), or would not unpack (4): read
                // whole again next time.
                locked(&DIGESTS).forget(&payload.bin_sha256);
                // What was kept compressed would not unpack: made again
                // next time. Never the program itself.
                if exit == Some(4) && payload.kind == "gz" {
                    let _ = std::fs::remove_file(&payload.gz_path);
                }
            }
            Err(error)
        }
    }
}

/// Sends `file`'s `parts` parts of `chunk` bytes ([`STAGE_PART`]), of the send
/// `name`: the first
/// alone, as it begins the folder they go in anew, then the rest, as many at
/// once as `slots` lets, each read once it has its slot, which it keeps
/// through its tries again. Waiting for a slot, it goes on with those on their
/// way, so no push holds the slots another waits for without using them. The
/// first that fails (its tries again over) ends the send: those on their way
/// are dropped, their plugins stopped, and no more are read.
#[allow(clippy::too_many_arguments)]
async fn send_parts(exec: &impl Exec, payload: &Payload, mut file: tokio::fs::File, chunk: u64, parts: u64, name: &str, slots: PartSlots<'_>, backoff: &[Duration]) -> Result<(), EnsureError> {
    use futures_util::stream::{FuturesUnordered, StreamExt};
    use tokio::io::AsyncReadExt;
    let size = payload.gz_len;
    let stage = |at: u64, lines: Vec<u8>, slot| async move {
        let _slot = slot;
        run_step(exec, Step::Stage, STAGE_PART, &[&at.to_string(), name], Some(&lines), STEP_WITHIN, backoff).await.map_err(|(error, _)| error.context(|why| format!("part {} of {parts} could not be sent: {why}", at + 1)))
    };
    let mut on_their_way = FuturesUnordered::new();
    let (mut next, mut sent) = (0u64, 0u64);
    loop {
        let most = if next <= 1 { 1 } else { slots.at_once.max(1) };
        if next < parts && on_their_way.len() < most {
            let slot = tokio::select! {
                biased;
                Some(staged) = on_their_way.next() => {
                    staged?;
                    continue;
                }
                slot = slots.take() => slot,
            };
            let mut part = vec![0u8; chunk.min(size - sent) as usize];
            let mut filled = 0;
            while filled < part.len() {
                match file.read(&mut part[filled..]).await.map_err(|err| unread(payload, &err.to_string()))? {
                    0 => return Err(unread(payload, &format!("it was cut short while it was sent ({} bytes of {size})", sent + filled as u64))),
                    read => filled += read,
                }
            }
            sent += filled as u64;
            on_their_way.push(stage(next, base64_lines(&part), slot));
            next += 1;
            continue;
        }
        match on_their_way.next().await {
            Some(staged) => staged?,
            None => break,
        };
    }
    if file.read(&mut [0u8; 1]).await.map_err(|err| unread(payload, &err.to_string()))? != 0 {
        return Err(unread(payload, &format!("it grew while it was sent (past {size} bytes)")));
    }
    Ok(())
}

/// Sends the program at `bin` whole, in one call, to a sandbox whose plugin
/// unpacks archives (v1.7 `upload_tar`), and puts it in place ([`FINISH`]):
/// unpacked under Pill's own folder there (`home`), in a folder of this
/// send's. The bytes sent; none where it is to be sent in parts instead
/// ([`upload_from`]), whatever kept it from being done so, but where parts
/// would fail as it did ([`PluginError::ends_it`]). Never tried again that way, but for
/// putting it in place, nor sent in parts once it was put there and did not
/// run (5), or the way there failed as it was put in place.
async fn send_tar(exec: &impl Exec, data: &Path, bin: &Path, home: &str, slots: PartSlots<'_>, backoff: &[Duration], may_replace: Option<MayReplace<'_>>) -> Result<Option<usize>, EnsureError> {
    let in_parts = |why: &str| {
        eprintln!("pill-hub: pill-node could not be sent whole into a sandbox, so it is sent in parts: {}", said(why));
        Ok(None)
    };
    let made = {
        let lock = key_lock(&format!("gz:{}", bin.display()));
        let _held = lock.lock().await;
        let (data, bin) = (data.to_path_buf(), bin.to_path_buf());
        tokio::task::spawn_blocking(move || archive(&data, &bin)).await.unwrap_or_else(|err| Err(err.to_string()))
    };
    let made = match made {
        Ok(made) => made,
        Err(why) => return in_parts(&why),
    };
    let name = send_name();
    let dest = format!("{home}/bin/.pill-node.tar.{name}");
    let let_go = || async {
        let _ = exec.run(STAGE_CLEAN, &[&name], None, CLEAN_WITHIN).await;
    };
    let sent = {
        let _slot = slots.take().await;
        exec.upload_tar(&TarUpload { archive: &made.path, dest: &dest, compression: TarCompression::Gzip, sha256: None }, TAR_WITHIN).await
    };
    match sent {
        Ok(done) if done.bytes == made.len => {}
        Ok(done) => {
            let_go().await;
            return in_parts(&format!("{} of its {} bytes arrived", done.bytes, made.len));
        }
        Err(error) if error.ends_it() => {
            let why = format!("it could not be sent whole: {}", said(&error.said()));
            return Err(EnsureError::transport(error.code, false, why));
        }
        Err(error) => {
            if !error.nothing_unpacked() {
                let_go().await;
            }
            return in_parts(&error.message);
        }
    }
    if let Some(may_replace) = may_replace {
        if !may_replace().await {
            let_go().await;
            return Err(EnsureError::withheld());
        }
    }
    let bin_len = made.bin_len.to_string();
    match run_step(exec, Step::Finish, FINISH, &[&made.bin_sha256, "tar", &bin_len, "1", &made.bin_sha256, &bin_len, &name], None, STEP_WITHIN, backoff).await {
        Ok(_) => Ok(Some(made.len as usize)),
        Err((error, exit)) if error.is_transport() || exit == Some(5) => Err(error),
        Err((error, _)) => {
            // Whatever is wrong with it, it is packed anew next time.
            let _ = std::fs::remove_file(&made.path);
            in_parts(&error.message)
        }
    }
}

/// Sends the program at `bin` to a sandbox that said it is `guest`, Pill's own
/// folder in it `home`: whole where its plugin takes it so ([`send_tar`]), else
/// as many of its parts at once as `slots` lets.
#[allow(clippy::too_many_arguments)]
async fn send(exec: &impl Exec, data: &Path, bin: &Path, guest: Guest, home: Option<&str>, slots: PartSlots<'_>, backoff: &[Duration], may_replace: Option<MayReplace<'_>>) -> Result<usize, EnsureError> {
    // Its plugin unpacks it: whether the sandbox has `gzip` is no matter.
    if let Some(home) = home {
        if exec.takes_tar().await {
            if let Some(sent) = send_tar(exec, data, bin, home, slots, backoff, may_replace).await? {
                return Ok(sent);
            }
        }
    }
    let lock = key_lock(&format!("gz:{}", bin.display()));
    let make = || async {
        let _held = lock.lock().await;
        let (data, bin, gzip) = (data.to_path_buf(), bin.to_path_buf(), guest.gzip);
        tokio::task::spawn_blocking(move || payload(&data, &bin, gzip)).await.map_err(|err| EnsureError::unavailable(err.to_string()))?.map_err(EnsureError::unavailable)
    };
    let mut made = make().await?;
    let file = match tokio::fs::File::open(&made.gz_path).await {
        Ok(file) => file,
        // Let go between the two (`prune_gz`, or another push whose sandbox
        // could not unpack it): made again, once. Once open, it is read to
        // its end whatever becomes of its name.
        Err(_) => {
            made = make().await?;
            tokio::fs::File::open(&made.gz_path).await.map_err(|err| unread(&made, &err.to_string()))?
        }
    };
    upload_from(exec, &made, file, CHUNK_BYTES, slots, backoff, may_replace).await?;
    Ok(made.gz_len as usize)
}

/// No program to fall back on ([`push_or_fall_back`]).
type NoFallBack = fn(Arch) -> std::future::Ready<Result<PathBuf, String>>;

/// Puts the program `resolve` finds for its machine into what `exec`
/// reaches: asked what it is, found, sent and put in place, each step
/// tried again after each of `backoff` while it fails on the way. With
/// `bound`, one of that provider's pushes at once as its [`PushLimiter`]
/// allows: the permit taken before the probe (its wait counts against no
/// step's time) and held to the end, or until the push is dropped, and how
/// it ended told to the provider's breaker ([`PushPermit::settle`]). Its
/// machine and the bytes sent.
async fn push<F>(exec: &impl Exec, bound: Option<(&PushLimiter, &SandboxProviderId)>, data: &Path, backoff: &[Duration], resolve: impl FnOnce(Arch) -> F) -> Result<(Guest, usize), EnsureError>
where
    F: Future<Output = Result<PathBuf, String>>,
{
    let none: Option<NoFallBack> = None;
    push_or_fall_back(exec, bound, PushTurn::Wait.into(), data, backoff, resolve, none).await.map(|(guest, sent, _)| (guest, sent))
}

/// [`push`], falling back to what `fall_back` finds where the program
/// `resolve` finds could not be had (no build for the sandbox's machine,
/// a fetch that failed) or was refused by the sandbox (it did not arrive
/// whole, unpack or run there: [`FINISH`]'s 3 to 5), all under the one
/// permit, taken as `push` says; never for a failure on the way, nor one
/// withheld, which are said as they are. Its machine, the bytes sent, and why `resolve`'s gave way, where it did.
async fn push_or_fall_back<F, G>(
    exec: &impl Exec,
    bound: Option<(&PushLimiter, &SandboxProviderId)>,
    push: Push<'_>,
    data: &Path,
    backoff: &[Duration],
    resolve: impl FnOnce(Arch) -> F,
    fall_back: Option<impl FnOnce(Arch) -> G>,
) -> Result<(Guest, usize, Option<EnsureError>), EnsureError>
where
    F: Future<Output = Result<PathBuf, String>>,
    G: Future<Output = Result<PathBuf, String>>,
{
    let permit = match bound {
        Some((limiter, provider)) => Some(limiter.take(provider, push.turn).await?),
        None => None,
    };
    let shared = permit.as_ref().map(|permit| Arc::clone(&permit.lane.parts));
    // A server over SSH, which bounds the sessions it opens: one at a time.
    let slots = PartSlots { at_once: if shared.is_some() { UPLOAD_CONCURRENCY } else { 1 }, shared: shared.as_deref() };
    let pushed = async {
        let (guest, home) = probe_with(exec, backoff).await?;
        let home = home.as_deref();
        let first = async {
            let bin = resolve(guest.arch).await.map_err(EnsureError::unavailable)?;
            send(exec, data, &bin, guest, home, slots, backoff, push.may_replace).await
        }
        .await;
        let (why, fall_back) = match (first, fall_back) {
            (Ok(sent), _) => return Ok((guest, sent, None)),
            (Err(why), Some(fall_back)) if why.is_refusal() => (why, fall_back),
            (Err(why), _) => return Err(why),
        };
        let nor = |error: EnsureError| error.context(|theirs| format!("{}; nor could the hub's own: {theirs}", why.message));
        let bin = fall_back(guest.arch).await.map_err(|theirs| nor(EnsureError::unavailable(theirs)))?;
        let sent = send(exec, data, &bin, guest, home, slots, backoff, push.may_replace).await.map_err(nor)?;
        Ok::<_, EnsureError>((guest, sent, Some(why)))
    }
    .await;
    if let Some(permit) = permit {
        permit.settle(pushed.as_ref().err());
    }
    pushed
}

/// Puts a `pill-node` of `release` into `sandbox` at `provider`, in place
/// of any it has: asked what it is, found on the hub, sent, run once and
/// put where the bootstrap looks first. `release` is the sandboxes'
/// ([`effective_sandbox_release`]), worked out once by the caller and
/// never again on the way, so what it checks for afterwards is what was
/// put in. At most [`MAX_CONCURRENT_PUSHES_PER_PROVIDER`] at once per
/// provider; a step that fails on the way is tried again
/// ([`RETRY_BACKOFF`]). Why not, by what failed ([`EnsureErrorKind`]).
///
/// A `release` newer than the hub's that could not be had for the
/// sandbox's machine, or that the sandbox refused (it would not run
/// there), gives way to the hub's own where `allow_hub_fallback`, with a
/// warning, and the provider is marked so the hub's own is what its
/// sandboxes are given meanwhile ([`FollowMarks`]); never for a failure
/// on the way. The release put in: `release`, or the hub's own.
pub async fn ensure_in_sandbox_for(places: &crate::places::Places, provider: &SandboxProvider, sandbox: &str, release: &str, allow_hub_fallback: bool) -> Result<String, EnsureError> {
    ensure_in_sandbox_by(places, provider, sandbox, release, allow_hub_fallback, PushTurn::Wait.into()).await
}

/// [`ensure_in_sandbox_for`], its push made as `push` says.
pub(crate) async fn ensure_in_sandbox_by(places: &crate::places::Places, provider: &SandboxProvider, sandbox: &str, release: &str, allow_hub_fallback: bool, push: Push<'_>) -> Result<String, EnsureError> {
    let exec = InSandbox { sandboxes: &places.sandboxes, provider, sandbox };
    let bound = (places.sandboxes.push_limiter(), &provider.id);
    let hub = hub_release();
    // What is named is always the hub's own.
    let want = if places.config.sandbox_node_bin.is_some() { hub.clone() } else { release_of(release) };
    let pushed = if want == hub {
        let none: Option<NoFallBack> = None;
        push_or_fall_back(&exec, Some(bound), push, &places.config.data, &RETRY_BACKOFF, |arch| resolve_own(places, arch), none).await
    } else {
        let fall_back = allow_hub_fallback.then_some(|arch| resolve_own(places, arch));
        push_or_fall_back(&exec, Some(bound), push, &places.config.data, &RETRY_BACKOFF, |arch| resolve_release(places, &want, arch), fall_back).await
    };
    match pushed {
        Ok((guest, sent, None)) => {
            eprintln!("pill-hub: pill-node {want} was put into {}'s sandbox {sandbox} ({}, {sent} bytes sent)", provider.name, guest.arch);
            Ok(want)
        }
        Ok((guest, sent, Some(why))) => {
            let sticky = note_refused_on(places, &provider.id, &want, &why, Some(guest.arch));
            eprintln!(
                "pill-hub: WARNING: the fleet's pill-node {want} could not be put into {}'s sandbox {sandbox} ({}): {}; the hub's own {hub} was put in instead ({sent} bytes sent), and its sandboxes are given the hub's own {}",
                provider.name,
                guest.arch,
                why.message,
                if sticky { format!("while {want} is the fleet's") } else { "for a while".to_owned() }
            );
            Ok(hub)
        }
        Err(error) => Err(error.context(|why| format!("pill-node {}{}{}{want}): {why}", PUT_INTO.0, provider.name, PUT_INTO.1))),
    }
}

/// What a sandbox's put-in `pill-node` says it is (`--version`), if there
/// is one.
const IN_PLACE: &str = r#""${PILL_SANDBOX_HOME:-$HOME/.pill}/bin/pill-node" --version"#;

/// What the `pill-node` put in `sandbox` at `provider` says it is, whatever
/// its server still runs: none there, or not asked, is None.
pub(crate) async fn version_in_place(sandboxes: &crate::sandboxes::Sandboxes, provider: &SandboxProvider, sandbox: &str) -> Option<String> {
    match (InSandbox { sandboxes, provider, sandbox }).run(IN_PLACE, &[], None, PROBE_WITHIN).await {
        Ok((Some(0), out, _)) => Some(out),
        _ => None,
    }
}

/// `provider`'s sandboxes are given the hub's own in place of `release`,
/// which would not go into one of them (`why`, never a failure on the
/// way): while `release` is the sandboxes' where it was refused there
/// (it did not run), else while its fetch cools ([`FollowMarks`]).
pub fn note_refused(places: &crate::places::Places, provider: &SandboxProviderId, release: &str, why: &EnsureError) {
    note_refused_on(places, provider, &release_of(release), why, None);
}

/// [`note_refused`], `arch` the sandbox's machine where known. Whether the
/// mark stands while `release` is the sandboxes'.
fn note_refused_on(places: &crate::places::Places, provider: &SandboxProviderId, release: &str, why: &EnsureError, arch: Option<Arch>) -> bool {
    let Some(fleet) = places.fleet.get() else { return false };
    let until = match why.kind {
        EnsureErrorKind::Guest => None,
        _ => Some(Instant::now() + arch.and_then(|arch| fleet.sandbox_marks.fetch_cooling(release, arch)).unwrap_or(FETCH_COOLDOWN_FIRST)),
    };
    fleet.sandbox_marks.refuse(provider, release, until);
    until.is_none()
}

/// Puts a `pill-node` of the hub's release on a server `exec` reaches (an
/// Agent-Managed node over SSH), as [`ensure_in_sandbox_for`] does in a
/// sandbox: asked what it is, found on the hub, sent, run once and put
/// where the bootstrap looks first. Always the hub's own release, never the
/// sandboxes'. Each step run once. Answers its machine and the bytes sent.
pub(crate) async fn ensure_over(exec: &impl Exec, places: &crate::places::Places) -> Result<(Arch, usize), String> {
    let (guest, sent) = push(exec, None, &places.config.data, &[], |arch| resolve_own(places, arch)).await.map_err(|error| error.message)?;
    Ok((guest.arch, sent))
}

#[cfg(test)]
mod tests {
    // Some helpers serve Unix-only tests alone (a `/bin/sh` stand-in, modes,
    // signals): unused on other systems.
    #![cfg_attr(not(unix), allow(dead_code, unused_imports))]
    use super::*;

    /// No wait between tries again, so tests run at once.
    const NO_WAIT: &[Duration] = &[Duration::ZERO, Duration::ZERO];

    fn scratch(name: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("pill-sandbox-bin-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A send alone, sharing its slots with none.
    fn alone(at_once: usize) -> PartSlots<'static> {
        PartSlots { at_once, shared: None }
    }

    /// [`upload_from`], from the payload's own file.
    async fn upload(exec: &impl Exec, payload: &Payload, chunk: usize, backoff: &[Duration]) -> Result<(), EnsureError> {
        let file = tokio::fs::File::open(&payload.gz_path).await.unwrap();
        upload_from(exec, payload, file, chunk, alone(UPLOAD_CONCURRENCY), backoff, None).await
    }

    /// The bytes a payload sends.
    fn sent(payload: &Payload) -> Vec<u8> {
        std::fs::read(&payload.gz_path).unwrap()
    }

    /// `bytes` at `path`, sent as the compressed program they are not.
    fn not_gzip(path: &Path, bytes: &[u8]) -> Payload {
        std::fs::write(path, bytes).unwrap();
        let sha256 = hex(&Sha256::digest(bytes));
        Payload { gz_path: path.to_path_buf(), gz_len: bytes.len() as u64, kind: "gz", bin_sha256: sha256.clone(), sha256, bin_len: bytes.len() as u64 }
    }

    fn elf(machine: u16) -> Vec<u8> {
        let mut head = vec![0u8; 64];
        head[..4].copy_from_slice(b"\x7fELF");
        head[4] = 2;
        head[5] = 1;
        head[18..20].copy_from_slice(&machine.to_le_bytes());
        head
    }

    #[test]
    fn a_sandboxs_system_and_machine_are_read_and_only_linux_on_x86_64_or_aarch64_is_taken() {
        assert_eq!(Arch::parse("x86_64").unwrap(), Arch::X86_64);
        assert_eq!(Arch::parse(" AMD64\n").unwrap(), Arch::X86_64);
        assert_eq!(Arch::parse("aarch64").unwrap(), Arch::Aarch64);
        assert_eq!(Arch::parse("arm64").unwrap(), Arch::Aarch64);
        assert!(Arch::parse("riscv64").unwrap_err().contains("riscv64"));
        assert!(Arch::parse("").is_err());
        assert!(check_os("Linux").is_ok() && check_os("linux\n").is_ok());
        assert!(check_os("Darwin").unwrap_err().contains("not Linux"));
        assert!(check_os("").is_err());

        let guest = parse_probe("os=Linux\narch=x86_64\ngzip=1\nbase64=1\n").unwrap();
        assert_eq!(guest, Guest { arch: Arch::X86_64, gzip: true });
        assert_eq!(parse_probe("os=Linux\narch=aarch64\ngzip=0\nbase64=1\n").unwrap(), Guest { arch: Arch::Aarch64, gzip: false });
        assert!(parse_probe("os=Darwin\narch=arm64\ngzip=1\nbase64=1\n").unwrap_err().contains("Darwin"));
        assert!(parse_probe("os=Linux\narch=s390x\ngzip=1\nbase64=1\n").unwrap_err().contains("s390x"));
        assert!(parse_probe("os=Linux\narch=x86_64\ngzip=1\nbase64=0\n").unwrap_err().contains("base64"));
        assert!(parse_probe("").is_err(), "a sandbox that says nothing is never sent anything");
    }

    #[test]
    fn only_a_linux_program_of_the_sandboxs_machine_is_sent_and_a_script_only_when_named() {
        assert!(check_program(&elf(62), Arch::X86_64, false).is_ok());
        assert!(check_program(&elf(183), Arch::Aarch64, false).is_ok());
        assert!(check_program(&elf(183), Arch::X86_64, false).unwrap_err().contains("aarch64, not x86_64"));
        assert!(check_program(&elf(62), Arch::Aarch64, true).unwrap_err().contains("x86_64, not aarch64"));
        assert!(check_program(b"\x7fELF\x02\x01", Arch::X86_64, false).unwrap_err().contains("cut short"));
        let mut x32 = elf(62);
        x32[4] = 1;
        assert!(check_program(&x32, Arch::X86_64, false).unwrap_err().contains("32-bit"), "an x32 or i386 file is never taken for x86_64");
        let mut big = elf(183);
        big[5] = 2;
        assert!(check_program(&big, Arch::Aarch64, false).unwrap_err().contains("big-endian"));
        assert!(check_program(&[0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1], Arch::X86_64, true).unwrap_err().contains("macOS"));
        assert!(check_program(&[0xca, 0xfe, 0xba, 0xbe], Arch::Aarch64, true).unwrap_err().contains("macOS"));
        assert!(check_program(b"#!/bin/sh\necho hi\n", Arch::X86_64, true).is_ok(), "a script, where one is named");
        assert!(check_program(b"#!/bin/sh\necho hi\n", Arch::X86_64, false).unwrap_err().contains("script"));
        assert!(check_program(b"MZ\x90\x00", Arch::X86_64, true).unwrap_err().contains("not a Linux program"));

        let dir = scratch("check-file");
        let path = dir.join("pill-node");
        std::fs::write(&path, elf(62)).unwrap();
        assert!(check_file(&path, Arch::X86_64, false).is_ok());
        assert!(check_file(&path, Arch::Aarch64, false).unwrap_err().starts_with(&path.display().to_string()));
        assert!(check_file(&dir, Arch::X86_64, true).unwrap_err().contains("not a file"));
        assert!(check_file(&dir.join("missing"), Arch::X86_64, true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_release_and_channel_are_the_hubs_own() {
        assert_eq!(release_of("0.1.1-redpill.8"), "0.1.1-redpill.8");
        assert_eq!(release_of("0.1.1-redpill.8+1a2b3c4d5e6f"), "0.1.1-redpill.8");
        assert_eq!(release_of("v0.2.0-1a2b3c4d5e6f"), "0.2.0");
        assert_eq!(channel_for("0.1.1-redpill.8"), "redpill", "a Redpill build is on its own channel");
        assert_eq!(channel_for("0.2.0"), "stable", "whatever channel the workspace follows now");
        assert_eq!(channel_for("0.3.0-rc.1"), "stable");
        assert_eq!(exec_failed(Some(7), "", " \n"), "it exited 7", "a script that says nothing is said by its exit");
        assert_eq!(exec_failed(None, "", ""), "it was ended by a signal");
        assert_eq!(exec_failed(Some(1), "", "nope _token=abc"), "nope _token=[redacted]");
        assert_eq!(exec_failed(Some(1), "said on stdout\n", ""), "said on stdout", "stdout, where stderr says nothing");
        assert_eq!(exec_failed(Some(1), "out", "err"), "err", "stderr first");
    }

    /// A `.tar.gz` of `entries`: (name as written, kind, bytes).
    fn archive(path: &Path, entries: &[(&str, tar::EntryType, &[u8])]) {
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(path).unwrap(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(gz);
        for (name, kind, bytes) in entries {
            let mut header = tar::Header::new_gnu();
            // Written raw, so `..` and `/` go in as an archive could hold them.
            let field = &mut header.as_old_mut().name;
            field.fill(0);
            field[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(*kind);
            header.set_mode(0o755);
            header.set_size(if kind.is_file() { bytes.len() as u64 } else { 0 });
            if !kind.is_file() {
                header.set_link_name("/bin/sh").unwrap();
            }
            header.set_cksum();
            builder.append(&header, if kind.is_file() { *bytes } else { &[][..] }).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn pill_node_is_taken_out_of_a_release_safely_or_not_at_all() {
        let dir = scratch("extract");
        let body = elf(62);
        let dest = dir.join("out").join("pill-node-x");
        // At the top, `./`, or in a folder: taken, runnable.
        for name in ["pill-node", "./pill-node", "pill-v0.2.0-linux-x86_64/bin/pill-node"] {
            let tgz = dir.join("good.tar.gz");
            archive(&tgz, &[("README", tar::EntryType::Regular, b"hi"), (name, tar::EntryType::Regular, &body), ("pill-hub", tar::EntryType::Regular, b"hub")]);
            let _ = std::fs::remove_file(&dest);
            extract_node(&tgz, &dest, MAX_BIN_BYTES).unwrap_or_else(|why| panic!("{name}: {why}"));
            assert_eq!(std::fs::read(&dest).unwrap(), body, "{name}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777, 0o755);
            }
        }
        // Through `..`, from `/`, or a link: never taken.
        let _ = std::fs::remove_file(&dest);
        for (name, kind) in [("../pill-node", tar::EntryType::Regular), ("bin/../../pill-node", tar::EntryType::Regular), ("/pill-node", tar::EntryType::Regular), ("pill-node", tar::EntryType::Symlink), ("pill-node", tar::EntryType::Link)] {
            let tgz = dir.join("bad.tar.gz");
            archive(&tgz, &[(name, kind, &body)]);
            let why = extract_node(&tgz, &dest, MAX_BIN_BYTES).unwrap_err();
            assert!(why.contains("holds no pill-node"), "{name} {kind:?}: {why}");
            assert!(!dest.exists(), "{name} {kind:?}");
        }
        // Larger than allowed: refused, nothing left.
        let tgz = dir.join("big.tar.gz");
        archive(&tgz, &[("pill-node", tar::EntryType::Regular, &[7u8; 4096])]);
        assert!(extract_node(&tgz, &dest, 1024).unwrap_err().contains("larger than 1024"));
        assert!(!dest.exists());
        assert!(std::fs::read_dir(dir.join("out")).map(|d| d.count()).unwrap_or(0) == 0, "no part left behind");
        // Not an archive.
        std::fs::write(dir.join("junk.tar.gz"), b"not gzip").unwrap();
        assert!(extract_node(&dir.join("junk.tar.gz"), &dest, MAX_BIN_BYTES).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sandbox stand-in: the scripts run by this machine's `sh`, with
    /// `PILL_SANDBOX_HOME` its folder, and `path` its whole `PATH` when set.
    struct Local {
        home: PathBuf,
        path: Option<PathBuf>,
    }

    impl Exec for Local {
        async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
            use tokio::io::AsyncWriteExt;
            let mut command = tokio::process::Command::new("/bin/sh");
            if let Some(path) = &self.path {
                command.env("PATH", path);
            }
            let mut child = command
                .arg("-c")
                .arg(script)
                .arg("pill")
                .args(args)
                .env("PILL_SANDBOX_HOME", &self.home)
                .env("PILL_SANDBOX_NO_LINK", "1")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            let mut input = child.stdin.take().unwrap();
            // Fed while its output is read, as the sandbox's own exec does: a
            // script that stops reading (one that failed at once) ends the
            // write, and its exit says why. Any other write error is the
            // stand-in's own and said.
            let feed = async move {
                if let Some(bytes) = stdin {
                    match input.write_all(&bytes).await {
                        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                        wrote => wrote.map_err(|e| e.to_string())?,
                    }
                }
                drop(input);
                Ok::<_, String>(())
            };
            let (fed, out) = tokio::time::timeout(within, async { tokio::join!(feed, child.wait_with_output()) }).await.map_err(|_| "timed out".to_owned())?;
            fed?;
            let out = out.map_err(|e| e.to_string())?;
            Ok((out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned()))
        }
    }

    /// A stand-in `pill-node`: a script that says its version, padded with
    /// `pad` bytes of letters that compress about as well as a program.
    fn fake_node(path: &Path, version_ok: bool, pad: usize) -> Vec<u8> {
        let mut text = String::from("#!/bin/sh\n");
        text.push_str(if version_ok { "echo \"pill-node 9.9.9\"; exit 0\n" } else { "echo \"cannot run: wrong machine\" >&2; exit 1\n" });
        let mut seed = Sha256::digest(b"pill");
        while text.len() < pad {
            text.push_str("# ");
            text.push_str(&hex(&seed));
            text.push('\n');
            seed = Sha256::digest(seed);
        }
        std::fs::write(path, &text).unwrap();
        set_mode(path, 0o755).unwrap();
        text.into_bytes()
    }

    fn tools_present(names: &[&str]) -> bool {
        names.iter().all(|n| std::process::Command::new("sh").arg("-c").arg(format!("command -v {n}")).output().is_ok_and(|o| o.status.success()))
    }

    #[tokio::test]
    async fn pill_node_is_sent_in_parts_compressed_or_not_checked_and_put_in_place() {
        if !tools_present(&["base64", "gzip"]) {
            eprintln!("skipped: this machine has no base64 or gzip");
            return;
        }
        let dir = scratch("upload");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        let body = fake_node(&bin, true, 200_000);
        for (gzip, chunk) in [(true, 7_000), (false, 50_000), (true, CHUNK_BYTES)] {
            let home = dir.join(format!("sandbox-{gzip}-{chunk}"));
            let local = Local { home: home.clone(), path: None };
            let made = payload(&data, &bin, gzip).unwrap();
            assert_eq!(made.kind, if gzip { "gz" } else { "raw" });
            if gzip {
                assert!(made.gz_len < body.len() as u64, "compressed");
                assert!(data.join("sandbox-bins/gz").join(format!("{}.gz", hex(&Sha256::digest(&body)))).is_file(), "kept compressed");
                assert_eq!(payload(&data, &bin, true).unwrap().sha256, made.sha256, "taken from what was kept");
            }
            upload(&local, &made, chunk, NO_WAIT).await.unwrap_or_else(|why| panic!("gzip {gzip}, parts of {chunk}: {why}"));
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "whole, gzip {gzip}");
            assert_eq!(left_in_bin(&home, ".pill-node."), [".pill-node.sent"], "nothing left beside it");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(home.join("bin/pill-node")).unwrap().permissions().mode() & 0o777, 0o755);
            }
            // Sent again over it (an upgrade in place): replaced whole.
            upload(&local, &made, chunk, NO_WAIT).await.unwrap();
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
        }

        // Spoilt on the way: refused where the sandbox can check, never
        // put in place.
        if tools_present(&["sha256sum"]) {
            let home = dir.join("sandbox-spoilt");
            let mut made = payload(&data, &bin, true).unwrap();
            (made.sha256, made.bin_sha256) = ("0".repeat(64), "0".repeat(64));
            let why = upload(&Local { home: home.clone(), path: None }, &made, 50_000, NO_WAIT).await.unwrap_err();
            assert!(why.message.contains("did not arrive whole"), "{why}");
            assert_eq!(why.kind, EnsureErrorKind::Guest, "{why}");
            assert!(!home.join("bin/pill-node").exists() && !home.join("bin/.pill-node.stage").exists() && !home.join("bin/.pill-node.parts").exists());
        }

        // One that does not run there: never put in place, the one before kept.
        let home = dir.join("sandbox-true-7000");
        let kept = std::fs::read(home.join("bin/pill-node")).unwrap();
        let broken = dir.join("broken-node");
        fake_node(&broken, false, 1_000);
        let why = upload(&Local { home: home.clone(), path: None }, &payload(&data, &broken, true).unwrap(), CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert!(why.message.contains("does not run here") && why.message.contains("wrong machine"), "{why}");
        assert_eq!((why.kind, why.transient), (EnsureErrorKind::Guest, false), "{why}");
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), kept, "the one it had is kept");
        assert!(!home.join("bin/.pill-node.tmp").exists() && !home.join("bin/.pill-node.parts").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A program's digests are kept while it and its compressed copy are as
    /// they were: neither is read again. Changed, let go or another size
    /// on disk, or forgotten, they are taken anew.
    #[test]
    fn a_programs_digests_are_kept_until_it_or_its_compressed_copy_changes() {
        let dir = scratch("digests");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        let body = fake_node(&bin, true, 200_000);
        let digests = Mutex::new(Digests::default());
        let made = payload_of(&digests, &data, &bin, true).unwrap();
        let whole = sent(&made);
        assert_eq!((made.gz_len, &made.sha256), (whole.len() as u64, &hex(&Sha256::digest(&whole))), "of the file sent");
        assert_eq!(made.bin_sha256, hex(&Sha256::digest(&body)));
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(&whole[..]).read_to_end(&mut unpacked).unwrap();
        assert_eq!(unpacked, body, "compressed whole");
        assert_eq!(std::fs::read_dir(made.gz_path.parent().unwrap()).unwrap().count(), 1, "no part left beside it");

        // Kept: the compressed copy is not read again (other bytes of its
        // size are not told apart), nor the program for one sent as it is.
        std::fs::write(&made.gz_path, vec![7u8; whole.len()]).unwrap();
        assert_eq!(payload_of(&digests, &data, &bin, true).unwrap().sha256, made.sha256);
        let raw = payload_of(&digests, &data, &bin, false).unwrap();
        assert_eq!((raw.kind, &raw.gz_path, raw.gz_len, &raw.sha256), ("raw", &bin, body.len() as u64, &made.bin_sha256));
        assert_eq!(payload_of(&digests, &data, &bin, true).unwrap().sha256, made.sha256, "still kept after one sent as it is");

        // Forgotten: read again, as it is on disk.
        locked(&digests).forget(&made.bin_sha256);
        assert_eq!(payload_of(&digests, &data, &bin, true).unwrap().sha256, hex(&Sha256::digest(vec![7u8; whole.len()])));

        // Another size on disk, or gone: made again, whole.
        std::fs::write(&made.gz_path, &whole[..100]).unwrap();
        assert_eq!(sent(&payload_of(&digests, &data, &bin, true).unwrap()), whole);
        std::fs::remove_file(&made.gz_path).unwrap();
        assert_eq!(sent(&payload_of(&digests, &data, &bin, true).unwrap()), whole);

        // The program changed in place, its size the same.
        let mut other = body.clone();
        *other.last_mut().unwrap() = b' ';
        std::fs::write(&bin, &other).unwrap();
        std::fs::File::options().write(true).open(&bin).unwrap().set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
        let changed = payload_of(&digests, &data, &bin, true).unwrap();
        assert_eq!(changed.bin_sha256, hex(&Sha256::digest(&other)));
        assert_ne!(changed.gz_path, made.gz_path);
        assert_eq!(locked(&digests).kept.len(), 1, "in place of the one before");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The digests kept are bounded: those used last.
    #[test]
    fn only_the_programs_sent_last_keep_their_digests() {
        let key = |n: usize| BinKey { bin: PathBuf::from(format!("/bin/{n}")), dir: PathBuf::from("/gz"), len: 1, modified: SystemTime::UNIX_EPOCH, changed: (0, 0) };
        let mut digests = Digests::default();
        for n in 0..DIGESTS_KEPT {
            digests.keep(key(n), n.to_string(), None);
        }
        assert!(digests.get(&key(0)).is_some(), "used again: the latest");
        digests.keep(key(DIGESTS_KEPT), "new".into(), None);
        assert_eq!(digests.kept.len(), DIGESTS_KEPT);
        assert!(digests.get(&key(0)).is_some() && digests.get(&key(1)).is_none(), "the one unused longest let go");
        // The same program, changed: one entry, its own.
        digests.keep(BinKey { len: 2, ..key(0) }, "changed".into(), None);
        assert_eq!(digests.kept.len(), DIGESTS_KEPT);
        assert!(digests.get(&key(0)).is_none());
        digests.forget("changed");
        assert_eq!(digests.kept.len(), DIGESTS_KEPT - 1);
    }

    /// A folder that cannot be written keeps no compressed copy: the
    /// program is sent as it is, what is known of it kept, and compressed
    /// once the folder can be written.
    #[test]
    fn a_program_that_cannot_be_kept_compressed_is_sent_as_it_is() {
        let dir = scratch("unkept");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        fake_node(&bin, true, 20_000);
        std::fs::write(&data, b"in the way").unwrap();
        let digests = Mutex::new(Digests::default());
        for _ in 0..2 {
            let made = payload_of(&digests, &data, &bin, true).unwrap();
            assert_eq!((made.kind, &made.gz_path, &made.sha256), ("raw", &bin, &made.bin_sha256));
            let kept: Vec<_> = locked(&digests).kept.iter().map(|(_, sha256, gz)| (sha256.clone(), gz.is_none())).collect();
            assert_eq!(kept, [(made.bin_sha256, true)], "its hash kept, with no compressed copy");
        }
        // Replaced meanwhile: sent as it is now, never by its old hash.
        let (mut hashed, mut new) = (0, Vec::new());
        let made = payload_or_again(&digests, &data, &bin, true, || {
            hashed += 1;
            if hashed == 1 {
                std::fs::remove_file(&bin).unwrap();
                new = fake_node(&bin, true, 30_000);
            }
        })
        .unwrap();
        assert_eq!((hashed, made.kind, made.gz_len, made.sha256), (2, "raw", new.len() as u64, hex(&Sha256::digest(&new))));
        std::fs::remove_file(&data).unwrap();
        assert_eq!(payload_of(&digests, &data, &bin, true).unwrap().kind, "gz", "tried again each time");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A program replaced between being hashed and compressed is never sent
    /// as what it was: hashed and compressed again, once, as it is now;
    /// replaced again, or gone, it is refused, and nothing is kept of it.
    #[test]
    fn a_program_replaced_between_its_hash_and_its_compression_is_never_sent_as_the_old_one() {
        let dir = scratch("replaced");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        let old = fake_node(&bin, true, 40_000);
        // In its place, as an update puts one: of the same size, and not.
        let put = |body: &[u8]| {
            let beside = dir.join("beside");
            std::fs::write(&beside, body).unwrap();
            std::fs::rename(&beside, &bin).unwrap();
        };
        let mut same_size = old.clone();
        *same_size.last_mut().unwrap() = b' ';
        let mut longer = old.clone();
        longer.extend_from_slice(b"# more\n");
        for new in [&same_size, &longer] {
            put(&old);
            let digests = Mutex::new(Digests::default());
            let mut hashed = 0;
            let made = payload_or_again(&digests, &data, &bin, true, || {
                hashed += 1;
                if hashed == 1 {
                    put(new);
                }
            })
            .unwrap();
            assert_eq!((hashed, made.kind), (2, "gz"), "read again once");
            assert_eq!(made.bin_sha256, hex(&Sha256::digest(new)));
            let whole = sent(&made);
            assert_eq!((made.gz_len, &made.sha256), (whole.len() as u64, &hex(&Sha256::digest(&whole))));
            let mut unpacked = Vec::new();
            flate2::read::GzDecoder::new(&whole[..]).read_to_end(&mut unpacked).unwrap();
            assert!(&unpacked == new, "the new one, whole");
            assert_eq!(locked(&digests).kept.len(), 1, "nothing kept of the old one");
            std::fs::remove_dir_all(&data).unwrap();
        }

        // Replaced each time it is hashed: refused after the second.
        let digests = Mutex::new(Digests::default());
        let mut hashed = 0;
        let why = payload_or_again(&digests, &data, &bin, true, || {
            hashed += 1;
            put(format!("#!/bin/sh\n# {hashed}\n").as_bytes());
        })
        .unwrap_err();
        assert!(why.contains("it changed while it was read"), "{why}");
        assert_eq!(hashed, 2);
        assert!(locked(&digests).kept.is_empty());

        // Gone: refused as that, not tried again nor sent as it is.
        let mut hashed = 0;
        let why = payload_or_again(&digests, &data, &bin, true, || {
            hashed += 1;
            std::fs::remove_file(&bin).unwrap();
        })
        .unwrap_err();
        assert!(why.contains("pill-node-src: ") && !why.contains("changed"), "{why}");
        assert_eq!(hashed, 1);
        assert!(locked(&digests).kept.is_empty());
        assert_eq!(std::fs::read_dir(data.join("sandbox-bins/gz")).unwrap().count(), 0, "nothing half-made left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sandbox that takes everything, its parts put together; after its
    /// first part, `then` is done to the file sent.
    struct Taking<F: Fn()> {
        parts: Mutex<Vec<Vec<u8>>>,
        finished: AtomicUsize,
        cleaned: AtomicUsize,
        then: F,
    }

    impl<F: Fn()> Taking<F> {
        fn new(then: F) -> Taking<F> {
            Taking { parts: Mutex::default(), finished: AtomicUsize::new(0), cleaned: AtomicUsize::new(0), then }
        }
    }

    impl<F: Fn()> Exec for Taking<F> {
        async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
            use base64::Engine;
            if script == FINISH {
                self.finished.fetch_add(1, Ordering::SeqCst);
            } else if script == STAGE_CLEAN {
                self.cleaned.fetch_add(1, Ordering::SeqCst);
            } else {
                assert_eq!(script, STAGE_PART);
                let text: Vec<u8> = stdin.unwrap().into_iter().filter(|b| *b != b'\n').collect();
                let mut parts = self.parts.lock().unwrap();
                assert_eq!(args[0], parts.len().to_string(), "in order");
                parts.push(base64::engine::general_purpose::STANDARD.decode(text).unwrap());
                if parts.len() == 1 {
                    (self.then)();
                }
            }
            Ok((Some(0), String::new(), String::new()))
        }
    }

    /// The parts are the file's own bytes, each of the size asked but the
    /// last; a file cut short or grown, before or while it is sent, fails
    /// the push as the hub's own, is never put in place, and the parts sent
    /// are let go.
    #[tokio::test]
    async fn a_file_is_sent_whole_in_parts_and_never_put_in_place_cut_short_or_grown() {
        let dir = scratch("streamed");
        let bin = dir.join("pill-node-src");
        let data = dir.join("hub");
        for size in [30_000usize, 30_001] {
            let mut body = fake_node(&bin, true, 40_000);
            body.truncate(size);
            std::fs::write(&bin, &body).unwrap();
            let made = payload(&data, &bin, false).unwrap();
            let taking = Taking::new(|| ());
            upload(&taking, &made, 10_000, NO_WAIT).await.unwrap();
            let parts = taking.parts.into_inner().unwrap();
            assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), if size == 30_000 { vec![10_000; 3] } else { vec![10_000, 10_000, 10_000, 1] });
            assert_eq!(parts.concat(), body);
            assert_eq!((taking.finished.into_inner(), taking.cleaned.into_inner()), (1, 0));
        }

        let resize = |to: u64| std::fs::File::options().write(true).open(&bin).unwrap().set_len(to).unwrap();
        for (case, before, during, says, parts) in [
            ("short before", Some(15_000), None, "cut short", 1),
            ("short on the way", None, Some(15_000), "cut short", 1),
            ("grown on the way", None, Some(40_000), "grew", 4),
            ("grown before", Some(40_000), None, "grew", 4),
        ] {
            resize(30_001);
            let made = payload(&data, &bin, false).unwrap();
            if let Some(to) = before {
                resize(to);
            }
            let taking = Taking::new(|| during.into_iter().for_each(resize));
            let why = upload(&taking, &made, 10_000, NO_WAIT).await.unwrap_err();
            assert!(why.message.contains(says), "{case}: {why}");
            assert_eq!((why.kind, why.transient), (EnsureErrorKind::BinaryUnavailable, false), "{case}");
            assert_eq!(taking.parts.into_inner().unwrap().len(), parts, "{case}");
            assert_eq!(taking.finished.into_inner(), 0, "{case}: never put in place");
            assert_eq!(taking.cleaned.into_inner(), 1, "{case}: what was sent is let go");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A compressed copy spoilt on the hub, its size the same: refused as
    /// not whole, then as one that will not unpack, then made again.
    #[tokio::test]
    async fn a_compressed_copy_spoilt_on_the_hub_is_made_again() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("spoilt-kept");
        let (data, bin, home) = (dir.join("hub"), dir.join("pill-node-src"), dir.join("sandbox"));
        let body = fake_node(&bin, true, 20_000);
        let made = payload(&data, &bin, true).unwrap();
        std::fs::write(&made.gz_path, vec![7u8; made.gz_len as usize]).unwrap();
        let local = Local { home: home.clone(), path: None };
        let guest = parse_probe("os=Linux\narch=x86_64\ngzip=1\nbase64=1\n").unwrap();
        let why = upload(&local, &made, CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert!(why.message.contains("did not arrive whole"), "{why}");
        let why = send(&local, &data, &bin, guest, None, alone(UPLOAD_CONCURRENCY), NO_WAIT, None).await.unwrap_err();
        assert!(why.message.contains("could not be unpacked"), "hashed again: {why}");
        send(&local, &data, &bin, guest, None, alone(UPLOAD_CONCURRENCY), NO_WAIT, None).await.unwrap();
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder of this machine's own programs, those named alone.
    fn tools_only(dir: &Path, names: &[&str]) -> PathBuf {
        let tools = dir.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let path = std::env::var_os("PATH").unwrap_or_default();
        for name in names {
            if let Some(found) = std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()) {
                #[cfg(unix)]
                let _ = std::os::unix::fs::symlink(found, tools.join(name));
                #[cfg(not(unix))]
                let _ = found;
            }
        }
        tools
    }

    /// With no `sha256sum`, what arrives is checked by its size; a cached
    /// compressed program that will not unpack is let go, so the next send
    /// makes it again; a script that fails saying nothing is said by its
    /// exit code.
    #[tokio::test]
    async fn without_sha256sum_the_size_is_checked_and_a_broken_cache_is_let_go() {
        if !tools_present(&["base64", "gzip", "wc"]) {
            eprintln!("skipped: this machine has no base64, gzip or wc");
            return;
        }
        let dir = scratch("no-sha256sum");
        let tools = tools_only(&dir, &["sh", "base64", "gzip", "wc", "mkdir", "rm", "mv", "chmod", "cat", "printf"]);
        assert!(!tools.join("sha256sum").exists());
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        let body = fake_node(&bin, true, 20_000);
        let home = dir.join("sandbox");
        let local = Local { home: home.clone(), path: Some(tools.clone()) };

        // Whole: put in place.
        let made = payload(&data, &bin, false).unwrap();
        upload(&local, &made, 5_000, NO_WAIT).await.unwrap();
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);

        // Cut short on the way (its size said is not what arrived): refused.
        let (code, _, _) = local.run(STAGE_FIRST, &[], Some(base64_lines(&sent(&made)[..1_000])), STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(0));
        let (code, _, err) = local.run(FINISH, &[&made.sha256, "raw", &made.gz_len.to_string()], None, STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(3), "{err}");
        assert!(err.contains("1000 bytes of"), "{err}");
        assert!(!home.join("bin/.pill-node.stage").exists());
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "the one before kept");

        // A cached compressed program that will not unpack: let go.
        let cached = dir.join("broken.gz");
        let broken = not_gzip(&cached, b"not gzip at all");
        let why = upload(&local, &broken, CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert!(why.message.contains("could not be unpacked"), "{why}");
        assert_eq!(why.kind, EnsureErrorKind::Guest, "{why}");
        assert!(!cached.exists(), "made again next time");

        // A script that fails and says nothing: its exit code.
        let silent = Local { home: home.clone(), path: Some(dir.join("nowhere")) };
        let why = upload(&silent, &made, CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert!(why.message.contains("exited 127") || why.message.contains("not found"), "{why}");
        assert_eq!(why.kind, EnsureErrorKind::Guest, "a program not found is the sandbox's own word: {why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A script that ends without reading what it is sent is said by its
    /// exit, never by the broken pipe: more than a pipe holds, so the write
    /// always outlives it.
    #[tokio::test]
    async fn a_script_that_ends_unread_is_said_by_its_exit_not_a_broken_pipe() {
        let dir = scratch("unread");
        let local = Local { home: dir.clone(), path: None };
        let (code, _, err) = local.run("exit 7", &[], Some(vec![b'a'; 1 << 20]), STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(7), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Exactly what a Linux sandbox says of itself is what the hub reads.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_linux_machine_is_read_as_itself() {
        let dir = scratch("probe");
        let local = Local { home: dir.clone(), path: None };
        if !tools_present(&["base64"]) {
            return;
        }
        let guest = probe(&local).await.unwrap();
        assert_eq!(Some(guest.arch), Arch::host());
        assert_eq!(guest.gzip, tools_present(&["gzip"]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Publishes `version` on the Redpill channel at `mirror` (its manifest
    /// numbered `seq`), with one Linux `cli` archive per (arch, file).
    fn publish(mirror: &Path, version: &str, seq: u64, archives: &[(Arch, PathBuf)]) {
        publish_until(mirror, version, seq, 30 * 86_400, archives);
    }

    /// [`publish`], its manifest expiring `lasts` seconds from now (in the
    /// past when negative).
    fn publish_until(mirror: &Path, version: &str, seq: u64, lasts: i64, archives: &[(Arch, PathBuf)]) {
        let now = crate::now_ms() as u64 / 1000;
        let artifacts = archives
            .iter()
            .map(|(arch, path)| {
                let bytes = std::fs::read(path).unwrap();
                pill_release::Artifact {
                    name: path.file_name().unwrap().to_string_lossy().into_owned(),
                    os: "linux".into(),
                    arch: arch.as_str().into(),
                    kind: "cli".into(),
                    sha256: hex(&Sha256::digest(&bytes)),
                    size: bytes.len() as u64,
                    url: format!("file://{}", path.display()),
                    mirrors: vec![],
                }
            })
            .collect();
        let manifest = pill_release::Manifest {
            schema: 1,
            channel: "redpill".into(),
            version: version.into(),
            manifest_seq: seq,
            published_at: now,
            expires_at: now.saturating_add_signed(lasts),
            root_version: 1,
            commit: "0".repeat(40),
            protocol_range: pill_release::manifest::ProtocolRange { min: 1, max: pill_proto::wire::WIRE_VERSION },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: None,
            node_version: String::new(),
            schema_version: 0,
            notes: String::new(),
            installers: Default::default(),
            artifacts,
        };
        let text = manifest.render();
        let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::redpill_primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
        let at = mirror.join(format!("v{version}"));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("manifest.json"), &text).unwrap();
        std::fs::write(at.join("manifest.json.sig"), &sig).unwrap();
    }

    #[tokio::test]
    async fn with_none_named_or_beside_the_hub_the_releases_own_is_fetched_checked_and_kept() {
        let dir = scratch("release");
        let data = dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        let files = mirror.join("files");
        std::fs::create_dir_all(&files).unwrap();
        let (x86, arm) = (elf(62), elf(183));
        let version = "0.2.0-redpill.4";
        let x86_tgz = files.join(format!("pill-v{version}-linux-x86_64.tar.gz"));
        let arm_tgz = files.join(format!("pill-v{version}-linux-aarch64.tar.gz"));
        archive(&x86_tgz, &[("pill-hub", tar::EntryType::Regular, b"hub"), ("pill-node", tar::EntryType::Regular, &x86)]);
        archive(&arm_tgz, &[("bin/pill-node", tar::EntryType::Regular, &arm)]);
        publish(&mirror, version, 4, &[(Arch::X86_64, x86_tgz.clone()), (Arch::Aarch64, arm_tgz)]);
        let mut releases = crate::release::Releases::new(&data, version);
        releases.on_mirror(format!("file://{}", mirror.display()));
        // A program of an older release for the same machine, let go.
        let old = bins_dir(&data).join("pill-node-0.2.0-redpill.3-linux-x86_64");
        write_atomic(&old, 0o755, |file| file.write_all(&x86)).unwrap();

        // Many sandboxes at once: taken out once, each the right machine's.
        let (a, b, c) = tokio::join!(
            from_release(&releases, &data, version, "redpill", Arch::X86_64),
            from_release(&releases, &data, version, "redpill", Arch::X86_64),
            from_release(&releases, &data, version, "redpill", Arch::Aarch64),
        );
        let (a, b, c) = (a.unwrap(), b.unwrap(), c.unwrap());
        assert_eq!(a, b);
        assert_eq!(a, bins_dir(&data).join(format!("pill-node-{version}-linux-x86_64")));
        assert_eq!(std::fs::read(&a).unwrap(), x86);
        assert_eq!(std::fs::read(&c).unwrap(), arm);
        assert_eq!(releases.fetches().get(x86_tgz.file_name().unwrap().to_str().unwrap()), Some(&1), "fetched once");
        assert!(!old.exists(), "another release's let go");
        // Kept: asked again, nothing fetched.
        std::fs::remove_file(&x86_tgz).unwrap();
        assert_eq!(from_release(&releases, &data, version, "redpill", Arch::X86_64).await.unwrap(), a);

        // A release not published, or one whose archive is not its manifest's.
        assert!(from_release(&releases, &data, "0.2.0-redpill.9", "redpill", Arch::X86_64).await.unwrap_err().contains("could not be had"));
        let tampered = "0.2.0-redpill.5";
        let tgz = files.join(format!("pill-v{tampered}-linux-x86_64.tar.gz"));
        archive(&tgz, &[("pill-node", tar::EntryType::Regular, &x86)]);
        publish(&mirror, tampered, 5, &[(Arch::X86_64, tgz.clone())]);
        archive(&tgz, &[("pill-node", tar::EntryType::Regular, &arm)]);
        let why = from_release(&releases, &data, tampered, "redpill", Arch::X86_64).await.unwrap_err();
        assert!(why.contains("could not be fetched"), "{why}");
        assert!(!bins_dir(&data).join(format!("pill-node-{tampered}-linux-x86_64")).exists());
        // One whose program is another machine's: refused, never kept.
        let wrong = "0.2.0-redpill.6";
        let tgz = files.join(format!("pill-v{wrong}-linux-x86_64.tar.gz"));
        archive(&tgz, &[("pill-node", tar::EntryType::Regular, &arm)]);
        publish(&mirror, wrong, 6, &[(Arch::X86_64, tgz)]);
        let why = from_release(&releases, &data, wrong, "redpill", Arch::X86_64).await.unwrap_err();
        assert!(why.contains("aarch64, not x86_64"), "{why}");
        assert!(!bins_dir(&data).join(format!("pill-node-{wrong}-linux-x86_64")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's own release is had however the channel moved on since (a
    /// newer manifest taken, its own expired), checked by its root and
    /// version alone, and the trust state is left as it was.
    #[tokio::test]
    async fn the_hubs_own_release_is_had_after_a_newer_one_is_taken_and_once_it_expired() {
        let dir = scratch("own-release");
        let data = dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        let files = mirror.join("files");
        std::fs::create_dir_all(&files).unwrap();
        let x86 = elf(62);
        let (own, newer) = ("0.2.0-redpill.4", "0.2.0-redpill.7");
        let tgz = files.join(format!("pill-v{own}-linux-x86_64.tar.gz"));
        archive(&tgz, &[("pill-node", tar::EntryType::Regular, &x86)]);
        // Its own manifest has expired; a newer one, numbered on, is taken.
        publish_until(&mirror, own, 4, -60, &[(Arch::X86_64, tgz.clone())]);
        publish(&mirror, newer, 10, &[]);
        let mut releases = crate::release::Releases::new(&data, own);
        releases.on_mirror(format!("file://{}", mirror.display()));
        releases.release(newer, "redpill").await.unwrap();
        assert!(releases.release(own, "redpill").await.is_err(), "as an update, never taken now");

        let got = from_release(&releases, &data, own, "redpill", Arch::X86_64).await.unwrap();
        assert_eq!(std::fs::read(&got).unwrap(), x86);
        // A hub started again: from its disk, the trust state as it was.
        let trust = || -> serde_json::Value { serde_json::from_slice(&std::fs::read(data.join(pill_release::trust::TRUST_FILE)).unwrap()).unwrap() };
        assert_eq!(trust()["seen"]["redpill"]["seq"], 10);
        let mut again = crate::release::Releases::new(&data, own);
        again.on_mirror(format!("file://{}", dir.join("no-mirror").display()));
        assert_eq!(again.own_release(own, "redpill").await.unwrap().manifest.version, own);
        assert_eq!(trust()["seen"]["redpill"]["seq"], 10, "nothing of the trust state changed");
        // Never another channel's, nor another version's.
        assert!(again.own_release(own, "stable").await.is_err());
        let _ = std::fs::remove_dir_all(data.join("releases").join(format!("v{own}")));
        let mut bare = crate::release::Releases::new(&data, own);
        bare.on_mirror(format!("file://{}", dir.join("no-mirror").display()));
        assert!(bare.own_release(own, "redpill").await.is_err(), "nothing to read it from");
        std::fs::create_dir_all(mirror.join("v0.2.0-redpill.5")).unwrap();
        for name in ["manifest.json", "manifest.json.sig"] {
            std::fs::copy(mirror.join(format!("v{own}/{name}")), mirror.join(format!("v0.2.0-redpill.5/{name}"))).unwrap();
        }
        releases.on_mirror(format!("file://{}", mirror.display()));
        assert!(releases.own_release("0.2.0-redpill.5", "redpill").await.unwrap_err().contains("is of 0.2.0-redpill.4"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `FINISH` notes what it put in place before it lets its parts go, so
    /// one cut between the two is never left with neither (a try again
    /// would find no part to put together and no note it was done); each
    /// part is written through a `.tmp.<pid>` of its own. The note is the
    /// SHA-256 sent and the size put in place where the sandbox has `wc`,
    /// the SHA-256 alone where it has none, read the same way it is
    /// written. `sha256sum -c` is run in one place alone (the three
    /// arguments' way), as the hub's tests count it to count programs put
    /// in.
    #[test]
    fn finish_notes_what_it_put_in_place_before_it_lets_its_parts_go() {
        let placed = FINISH.find("mv -f \"$t\" \"$d/bin/pill-node\"").unwrap();
        let noted = FINISH.find("sent_mark > \"$k\"").unwrap();
        let let_go = FINISH[placed..].find("rm -rf \"$p\"").map(|at| placed + at).unwrap();
        assert!(placed < noted && noted < let_go, "put in place, noted, then its parts let go");
        assert!(FINISH.contains(r#"[ -s "$k" ] && [ "$(cat "$k")" = "$(sent_mark)" ]"#), "read as it is written, never an empty one");
        assert!(FINISH.contains("sent_mark > \"$k\" || rm -f \"$k\""), "a size it cannot say is never noted");
        assert!(FINISH.contains(r#"sz=$(wc -c < "$d/bin/pill-node" 2>/dev/null) || return 1"#) && FINISH.contains(r#"printf '%s %s\n' "$want" "$1""#), "its size only where the sandbox has `wc` and says one");
        assert!(FINISH.contains("case \"${1:-}\" in ''|*[!0-9]*) return 1 ;; esac"), "only digits taken for a size");
        assert!(!FINISH.contains("$(($("), "no arithmetic over what a program said: `dash` ends on one it cannot read");
        assert_eq!(FINISH.matches("sha256sum -c").count(), 1);
        assert!(!FINISH.contains("cut ") && !FINISH.contains("awk"), "no more programs asked of the sandbox");
        assert!(FINISH.contains("trap cleanup EXIT") && !FINISH.contains("TERM") && !FINISH.contains("INT"), "an end by a signal keeps its parts");
        assert!(STAGE_PART.contains(r#"base64 -d > "$p/$1.tmp.$$" && mv -f "$p/$1.tmp.$$" "$p/$1""#));
    }

    /// Every script is plain POSIX `sh`, as read by `sh -n` (and `dash -n`
    /// and `bash --posix -n`, where this machine has them).
    #[test]
    fn every_script_is_read_by_a_posix_sh() {
        let shells: [&[&str]; 3] = [&["sh", "-n"], &["dash", "-n"], &["bash", "--posix", "-n"]];
        for shell in shells {
            if !tools_present(&[shell[0]]) {
                continue;
            }
            for (name, script) in [("PROBE", PROBE), ("STAGE_FIRST", STAGE_FIRST), ("STAGE_MORE", STAGE_MORE), ("STAGE_PART", STAGE_PART), ("STAGE_CLEAN", STAGE_CLEAN), ("FINISH", FINISH)] {
                let out = std::process::Command::new(shell[0]).args(&shell[1..]).arg("-c").arg(script).output().unwrap();
                assert!(out.status.success(), "{shell:?} {name}: {}", String::from_utf8_lossy(&out.stderr));
            }
        }
    }

    /// What a [`Flaky`] sandbox does to a script it is asked to run.
    #[cfg(target_os = "linux")]
    #[derive(Clone)]
    enum Fault {
        /// The plugin could not run or reach it (`exec` itself failed).
        Unreached(&'static str),
        /// The plugin said it failed: its JSON error on stdout, its exit
        /// and its stderr.
        Plugin { code: &'static str, message: &'static str, exit: i32, stderr: &'static str },
        /// The script ended with this exit (`None`: by a signal), this on
        /// its stderr.
        Ended(Option<i32>, &'static str),
        /// Half of what it is sent is run for real (a part cut short on
        /// the way, a `.tmp.<pid>` left behind), then [`Fault::Plugin`].
        HalfThen(Box<Fault>),
        /// Run whole for real, then its answer lost on the way.
        RanThen(Box<Fault>),
    }

    /// What a plugin says on stderr of an `exec` it stopped past its time.
    const RAN_PAST: &str = "pill-sandbox-home: the command ran past 57 s and was stopped";

    #[cfg(target_os = "linux")]
    fn network(message: &'static str) -> Fault {
        Fault::Plugin { code: "network", message, exit: 1, stderr: "" }
    }

    /// [`Local`], with faults set for scripts (`probe`, `stage <n>`,
    /// `finish`), each taken once, in order; every run noted.
    #[cfg(target_os = "linux")]
    struct Flaky {
        local: Local,
        faults: Mutex<Vec<(String, Fault)>>,
        runs: Mutex<Vec<String>>,
    }

    #[cfg(target_os = "linux")]
    impl Flaky {
        fn new(home: &Path, faults: &[(&str, Fault)]) -> Flaky {
            Flaky { local: Local { home: home.to_path_buf(), path: None }, faults: Mutex::new(faults.iter().map(|(at, f)| ((*at).to_owned(), f.clone())).collect()), runs: Mutex::default() }
        }

        fn runs(&self, of: &str) -> usize {
            self.runs.lock().unwrap().iter().filter(|r| r.as_str() == of).count()
        }

        async fn fault(&self, fault: Fault, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
            match fault {
                Fault::Unreached(why) => Err(why.to_owned()),
                Fault::Ended(code, stderr) => Ok((code, String::new(), stderr.to_owned())),
                Fault::Plugin { code, message, exit, stderr } => Ok((Some(exit), format!("{{\"error\":{{\"code\":\"{code}\",\"message\":\"{message}\"}}}}\n"), stderr.to_owned())),
                Fault::HalfThen(then) => {
                    let half = stdin.map(|mut bytes| {
                        bytes.truncate(bytes.len() / 2 / 77 * 77);
                        bytes
                    });
                    let _ = self.local.run(script, args, half, within).await;
                    std::fs::create_dir_all(self.local.home.join("bin/.pill-node.parts")).unwrap();
                    std::fs::write(self.local.home.join(format!("bin/.pill-node.parts/{}.tmp.4242", args.first().copied().unwrap_or("x"))), b"left over").unwrap();
                    Box::pin(self.fault(*then, script, args, None, within)).await
                }
                Fault::RanThen(then) => {
                    let _ = self.local.run(script, args, stdin, within).await;
                    Box::pin(self.fault(*then, script, args, None, within)).await
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    impl Exec for Flaky {
        async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
            let at = match script {
                PROBE => "probe".to_owned(),
                STAGE_PART => format!("stage {}", args.first().copied().unwrap_or_default()),
                FINISH => "finish".to_owned(),
                _ => "other".to_owned(),
            };
            self.runs.lock().unwrap().push(at.clone());
            let fault = {
                let mut faults = self.faults.lock().unwrap();
                faults.iter().position(|(on, _)| *on == at).map(|i| faults.remove(i).1)
            };
            match fault {
                Some(fault) => self.fault(fault, script, args, stdin, within).await,
                None => self.local.run(script, args, stdin, within).await,
            }
        }
    }

    /// A push of the stand-in program at `bin` into `exec`'s home, as it
    /// is (so its parts are known: 60 000 bytes and a little more are three
    /// of 25 000), in parts of `chunk` bytes, tried again at once.
    #[cfg(target_os = "linux")]
    async fn push_parts(exec: &impl Exec, data: &Path, bin: &Path, chunk: usize) -> Result<(), EnsureError> {
        probe_with(exec, NO_WAIT).await?;
        let made = payload(data, bin, false).map_err(EnsureError::unavailable)?;
        upload(exec, &made, chunk, NO_WAIT).await
    }

    /// Every step that fails on the way (the plugin unreached, or its
    /// transient JSON error) is tried again, at most twice, and the push
    /// goes on whole: a part cut short is replaced in one step (sent again
    /// through a `.tmp.<pid>` of its own), a stray `.tmp.<pid>` left by a
    /// cut send is never read by `FINISH` and goes with its parts, and a
    /// `FINISH` whose answer was lost after it put the program in place
    /// answers so when run again.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_push_that_fails_on_the_way_is_tried_again_and_arrives_whole() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("retried");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        let body = fake_node(&bin, true, 60_000);
        // (case, faults met in order, how many times each step runs)
        type Case = (&'static str, Vec<(&'static str, Fault)>, Vec<(&'static str, usize)>);
        let cases: Vec<Case> = vec![
            ("probe twice", vec![("probe", network("connect timeout 350ms")), ("probe", Fault::Unreached("pill-sandbox-x exec did not answer within 30 s"))], vec![("probe", 3)]),
            ("a part twice", vec![("stage 1", Fault::HalfThen(Box::new(network("connection reset by peer")))), ("stage 1", Fault::Plugin { code: "http_503", message: "upstream 503", exit: 1, stderr: "" })], vec![("stage 0", 1), ("stage 1", 3), ("stage 2", 1)]),
            ("the first part, once", vec![("stage 0", Fault::HalfThen(Box::new(Fault::Plugin { code: "timeout", message: "exec timed out", exit: 1, stderr: "" })))], vec![("stage 0", 2), ("stage 1", 1)]),
            ("finish, its answer lost", vec![("finish", Fault::RanThen(Box::new(Fault::Unreached("connection reset"))))], vec![("finish", 2)]),
            ("a part cut by a signal", vec![("stage 1", Fault::HalfThen(Box::new(Fault::Ended(Some(143), "")))), ("stage 1", Fault::Ended(None, "Terminated"))], vec![("stage 0", 1), ("stage 1", 3), ("stage 2", 1)]),
            ("finish, cut by a signal", vec![("finish", Fault::Ended(None, "")), ("finish", Fault::Ended(Some(137), "Killed"))], vec![("stage 0", 1), ("finish", 3)]),
            ("a part out of time", vec![("stage 1", Fault::HalfThen(Box::new(Fault::Ended(Some(124), RAN_PAST)))), ("stage 1", Fault::Ended(Some(124), ""))], vec![("stage 0", 1), ("stage 1", 3), ("stage 2", 1)]),
            ("finish, out of time once run", vec![("finish", Fault::RanThen(Box::new(Fault::Ended(Some(124), RAN_PAST))))], vec![("stage 0", 1), ("finish", 2)]),
            ("finish, unreached", vec![("finish", Fault::Unreached("dial tcp: i/o timeout"))], vec![("finish", 2)]),
        ];
        for (case, faults, runs) in cases {
            let home = dir.join(case.replace([' ', ','], "-"));
            let flaky = Flaky::new(&home, &faults);
            push_parts(&flaky, &data, &bin, 25_000).await.unwrap_or_else(|why| panic!("{case}: {why}"));
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "{case}: whole");
            assert!(!home.join("bin/.pill-node.parts").exists() && !home.join("bin/.pill-node.stage").exists() && !home.join("bin/.pill-node.tmp").exists(), "{case}: nothing left beside it");
            for (step, n) in runs {
                assert_eq!(flaky.runs(step), n, "{case}: {step} run {n} times: {:?}", flaky.runs.lock().unwrap());
            }
            assert!(flaky.faults.lock().unwrap().is_empty(), "{case}: every fault met");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A step that fails on the way three times fails the push with the
    /// plugin's own words (its code, its message, its stderr, redacted),
    /// never "it exited 1"; one whose plugin says a code that will not
    /// pass is never tried again, a transport's failure all the same.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_push_that_keeps_failing_on_the_way_says_the_plugins_own_error() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("unsent");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        fake_node(&bin, true, 60_000);
        let leaky = Fault::Plugin { code: "network", message: "dial https://edge.example/x?_token=abc123 failed", exit: 1, stderr: "proxy said _token=def456 refused" };
        let home = dir.join("exhausted");
        let flaky = Flaky::new(&home, &[("stage 1", leaky.clone()), ("stage 1", leaky.clone()), ("stage 1", leaky)]);
        let why = push_parts(&flaky, &data, &bin, 25_000).await.unwrap_err();
        assert_eq!((why.kind, why.code.as_deref(), why.transient), (EnsureErrorKind::Transport, Some("network"), true), "{why}");
        assert_eq!(flaky.runs("stage 1"), 3, "tried three times in all");
        assert_eq!(flaky.runs("finish"), 0);
        assert!(why.message.contains("part 2 of 3") && why.message.contains("network: dial https://edge.example/x?_token=[redacted] failed"), "{why}");
        assert!(why.message.contains("stderr: proxy said _token=[redacted] refused"), "{why}");
        assert!(!why.message.contains("abc123") && !why.message.contains("def456") && !why.message.contains("exited 1"), "{why}");
        assert!(!home.join("bin/pill-node").exists());

        for (code, plugin_said) in [("unauthorized", "the key was refused"), ("not_found", "no such sandbox"), ("payment_required", "the plan is out of credit")] {
            let home = dir.join(code);
            let flaky = Flaky::new(&home, &[("probe", Fault::Plugin { code, message: plugin_said, exit: 1, stderr: "" })]);
            let why = push_parts(&flaky, &data, &bin, 25_000).await.unwrap_err();
            assert_eq!((why.kind, why.code.as_deref(), why.transient), (EnsureErrorKind::Transport, Some(code), false), "{why}");
            assert_eq!(flaky.runs("probe"), 1, "{code}: never tried again");
            assert!(why.message.contains(plugin_said) && !why.message.contains("exited"), "{why}");
        }

        // The plugin unreached every time: a transport's failure too.
        let home = dir.join("unreached");
        let unreached = Fault::Unreached("pill-sandbox-x exec did not answer within 60 s");
        let flaky = Flaky::new(&home, &[("finish", unreached.clone()), ("finish", unreached.clone()), ("finish", unreached)]);
        let why = push_parts(&flaky, &data, &bin, CHUNK_BYTES).await.unwrap_err();
        assert_eq!((why.kind, why.transient), (EnsureErrorKind::Transport, true), "{why}");
        assert_eq!(flaky.runs("finish"), 3);
        assert!(why.message.contains("did not answer within 60 s"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How a failure is read: the plugin's JSON first, whatever the exit;
    /// a sandbox's own refusal (127, or `FINISH`'s 3 to 5) is its own
    /// whatever it says; plain transport words otherwise are a
    /// transport's.
    #[test]
    fn a_failure_is_read_as_the_transports_or_the_sandboxs_own() {
        let json = |code: &str| format!("noise\n{{\"error\":{{\"code\":\"{code}\",\"message\":\"m\"}}}}\n\n");
        for code in ["network", "timeout", "rate_limited", "capacity_exhausted", "sandbox_stopping", "bad_answer", "internal", "unavailable", "http_5xx", "502", "503", "504", "http_500", "HTTP_503"] {
            let e = classify(Step::Stage, Some(1), &json(code), "");
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Transport, true), "{code}");
            assert_eq!(e.code.as_deref(), Some(code));
        }
        for code in ["unauthorized", "payment_required", "not_found", "invalid_input", "bad_args", "unsupported", "no_credential", "not_private", "inbound_closed", "some_new_code", "404"] {
            let e = classify(Step::Probe, Some(1), &json(code), "");
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Transport, false), "{code}");
        }
        // The plugin's JSON even on an exit `FINISH` could give.
        let e = classify(Step::Finish, Some(4), &json("network"), "");
        assert_eq!((e.kind, e.transient), (EnsureErrorKind::Transport, true));
        // No code: the plugin's process failed.
        let e = classify(Step::Stage, Some(1), r#"{"error":{"message":"HTTP 503 Service Unavailable"}}"#, "");
        assert_eq!((e.kind, e.code, e.transient), (EnsureErrorKind::Transport, None, true));
        assert_eq!(e.message, "HTTP 503 Service Unavailable");
        // Plain words.
        for said in ["ssh: connect to host x port 22: Connection refused", "read: connection reset by peer", "502 Bad Gateway", "dial tcp 10.0.0.1:443: i/o timeout", "operation timed out"] {
            let e = classify(Step::Stage, Some(255), "", said);
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Transport, true), "{said}");
        }
        // The sandbox's own word, whatever it says.
        assert_eq!(classify(Step::Stage, Some(127), "", "sh: base64: not found").kind, EnsureErrorKind::Guest);
        assert_eq!(classify(Step::Stage, Some(127), "", "timeout: not found").kind, EnsureErrorKind::Guest);
        for exit in 3..=5 {
            assert_eq!(classify(Step::Finish, Some(exit), "", "the pill-node sent does not run here: timed out").kind, EnsureErrorKind::Guest, "{exit}");
        }
        assert_eq!(classify(Step::Stage, Some(1), "", "No space left on device").kind, EnsureErrorKind::Guest);
        assert_eq!(classify(Step::Stage, Some(1), "", "").message, "it exited 1");
        // Never a plugin's error from what is not one.
        assert_eq!(plugin_error(r#"{"ok":true}"#), None);
        assert_eq!(plugin_error(r#"{"error":{}}"#), None);
        assert_eq!(plugin_error("{\"error\":{\"code\":\"network\"}}\n"), Some((Some("network".into()), String::new())));
        assert_eq!(plugin_error_said("{\"error\":{\"code\":\"network\"}}"), Some("network".into()));
        assert_eq!(plugin_error_said(r#"{"error":{"code":"timeout","message":"exec timeout after 60s"}}"#), Some("exec timeout after 60s".into()), "its code once");
    }

    /// A script cut off by a signal, as its exit says (none, or a shell's
    /// 128 and the signal), failed on the way at every step, its exit said
    /// whatever else was; a normal exit, a program not found, one that
    /// crashed and `FINISH`'s refusals are the sandbox's own.
    #[test]
    fn a_script_cut_by_a_signal_failed_on_the_way() {
        for step in [Step::Probe, Step::Stage, Step::Finish] {
            for code in [None, Some(129), Some(130), Some(137), Some(141), Some(143)] {
                let exit = code.map_or("it was ended by a signal".to_owned(), |code| format!("it exited {code}"));
                for (out, err, said) in [
                    ("", "", exit.clone()),
                    ("", "Terminated\n", format!("Terminated ({exit})")),
                    ("", "Killed", format!("Killed ({exit})")),
                    ("Terminated\n", "", format!("Terminated ({exit})")),
                    ("", exit.as_str(), exit.clone()),
                ] {
                    let e = classify(step, code, out, err);
                    assert_eq!((e.kind, e.code.as_deref(), e.transient), (EnsureErrorKind::Transport, None, true), "{step:?} {code:?} {out:?} {err:?}");
                    assert_eq!(e.message, said, "{step:?} {code:?} {out:?} {err:?}");
                    assert!(crate::runner::sandbox_says_transient(&e.message.to_lowercase()), "a turn waits it out: {e}");
                }
                // Said past what is shown: its exit all the same.
                let e = classify(step, code, "", &"x".repeat(1_000));
                assert!(e.message.ends_with(&format!("({exit})")), "{e}");
                // The plugin's own error first, whatever the exit.
                let e = classify(step, code, r#"{"error":{"code":"unauthorized","message":"m"}}"#, "");
                assert_eq!((e.kind, e.code.as_deref(), e.transient), (EnsureErrorKind::Transport, Some("unauthorized"), false), "{step:?} {code:?}");
            }
        }
        for code in [1, 2, 126, 127, 132, 134, 135, 136, 139] {
            for err in ["", "Terminated"] {
                let e = classify(Step::Stage, Some(code), "", err);
                assert_eq!((e.kind, e.transient), (EnsureErrorKind::Guest, false), "{code} {err:?}");
            }
        }
        for code in 3..=5 {
            let e = classify(Step::Finish, Some(code), "", "");
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Guest, false), "{code}");
        }
    }

    /// An `exec` its plugin stopped past its time (124, or its words on
    /// another exit) failed on the way at every step, its exit said whatever
    /// else was; the plugin's own error comes first, and a program not found
    /// and `FINISH`'s refusals stay the sandbox's own whatever they say.
    #[test]
    fn a_script_stopped_past_its_time_failed_on_the_way() {
        let exit = "it exited 124";
        for step in [Step::Probe, Step::Stage, Step::Finish] {
            for (out, err, said) in [("", "", exit.to_owned()), ("", RAN_PAST, format!("{RAN_PAST} ({exit})")), ("", "stopped", format!("stopped ({exit})")), ("half an answer\n", "", format!("half an answer ({exit})")), ("", exit, exit.to_owned())] {
                let e = classify(step, Some(TIMED_OUT_EXIT), out, err);
                assert_eq!((e.kind, e.code.as_deref(), e.transient), (EnsureErrorKind::Transport, None, true), "{step:?} {out:?} {err:?}");
                assert!(e.is_transport() && e.retryable() && !e.is_refusal(), "{e}");
                assert_eq!(e.message, said, "{step:?} {out:?} {err:?}");
                assert!(crate::runner::sandbox_says_transient(&e.message.to_lowercase()), "a turn waits it out: {e}");
            }
            // Said past what is shown: its exit all the same.
            let e = classify(step, Some(TIMED_OUT_EXIT), "", &"x".repeat(1_000));
            assert!(e.message.ends_with("(it exited 124)"), "{e}");
            // The plugin's own error first, whatever the exit.
            let e = classify(step, Some(TIMED_OUT_EXIT), r#"{"error":{"code":"unauthorized","message":"m"}}"#, "");
            assert_eq!((e.kind, e.code.as_deref(), e.transient), (EnsureErrorKind::Transport, Some("unauthorized"), false), "{step:?}");
            // Its words alone, on another exit.
            let e = classify(step, Some(1), "", RAN_PAST);
            assert_eq!((e.kind, e.transient, e.message.as_str()), (EnsureErrorKind::Transport, true, RAN_PAST), "{step:?}");
            // A program not found is the sandbox's own.
            let e = classify(step, Some(127), "", RAN_PAST);
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Guest, false), "{step:?}");
        }
        for code in 3..=5 {
            let e = classify(Step::Finish, Some(code), "", RAN_PAST);
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Guest, false), "{code}");
        }
    }

    /// A provider's own server not reached over TCP, said on stderr or
    /// stdout with no JSON error, failed on the way and may pass. The
    /// plugin's own JSON error is read first, and the sandbox's own word
    /// stays its own.
    #[test]
    fn a_server_that_took_no_connection_is_a_failure_on_the_way() {
        const UNREACHED: &str = "home-sandboxd at 100.125.142.63:7420 did not accept a connection within 5000 ms";
        assert!(says_transport(UNREACHED));
        for step in [Step::Probe, Step::Stage, Step::Finish] {
            for (out, err) in [("", UNREACHED), (UNREACHED, "")] {
                let e = classify(step, Some(1), out, err);
                assert_eq!((e.kind, e.transient, e.message.as_str()), (EnsureErrorKind::Transport, true, UNREACHED), "{step:?}");
                assert!(e.retryable(), "{step:?}");
            }
            let e = classify(step, Some(1), r#"{"error":{"code":"unauthorized","message":"m"}}"#, UNREACHED);
            assert_eq!((e.kind, e.code.as_deref(), e.transient), (EnsureErrorKind::Transport, Some("unauthorized"), false), "{step:?}");
            let e = classify(step, Some(127), "", UNREACHED);
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Guest, false), "{step:?}");
        }
        for code in 3..=5 {
            let e = classify(Step::Finish, Some(code), "", UNREACHED);
            assert_eq!((e.kind, e.transient), (EnsureErrorKind::Guest, false), "{code}");
        }
    }

    /// A part cut by a signal, or stopped past its time, at every try fails
    /// the push on the way, tried three times in all and said with its exit;
    /// one that crashed is the sandbox's own, never tried again.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_part_cut_by_a_signal_every_time_fails_on_the_way() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("cut-parts");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        fake_node(&bin, true, 60_000);
        for (at, code, stderr, said) in [
            ("143", Some(143), "", "part 2 of 3 could not be sent: it exited 143"),
            ("signal", None, "Terminated", "part 2 of 3 could not be sent: Terminated (it was ended by a signal)"),
            ("124", Some(124), RAN_PAST, "part 2 of 3 could not be sent: pill-sandbox-home: the command ran past 57 s and was stopped (it exited 124)"),
        ] {
            let cut = Fault::Ended(code, stderr);
            let flaky = Flaky::new(&dir.join(at), &[("stage 1", cut.clone()), ("stage 1", cut.clone()), ("stage 1", cut)]);
            let why = push_parts(&flaky, &data, &bin, 25_000).await.unwrap_err();
            assert_eq!((why.kind, why.transient), (EnsureErrorKind::Transport, true), "{why}");
            assert_eq!(why.message, said);
            assert_eq!((flaky.runs("stage 1"), flaky.runs("finish")), (3, 0));
        }
        let flaky = Flaky::new(&dir.join("crashed"), &[("stage 1", Fault::Ended(Some(139), "Segmentation fault"))]);
        let why = push_parts(&flaky, &data, &bin, 25_000).await.unwrap_err();
        assert_eq!((why.kind, why.transient), (EnsureErrorKind::Guest, false), "{why}");
        assert_eq!(flaky.runs("stage 1"), 1, "never tried again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sandbox's own refusals are never tried again, and what was kept
    /// compressed is let go only when the sandbox could not unpack it,
    /// never for a failure on the way.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_sandboxs_own_refusal_is_never_tried_again_and_the_cache_kept_on_the_way() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("refused");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        fake_node(&bin, true, 20_000);
        let made = payload(&data, &bin, true).unwrap();
        let cached = made.gz_path.clone();
        assert!(cached.is_file());

        // The plugin's transient error on an exit of 4: the cache kept.
        let home = dir.join("on-the-way");
        let lost = Fault::Plugin { code: "network", message: "lost", exit: 4, stderr: "" };
        let flaky = Flaky::new(&home, &[("finish", lost.clone()), ("finish", lost.clone()), ("finish", lost)]);
        let why = upload(&flaky, &made, CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert_eq!(why.kind, EnsureErrorKind::Transport, "{why}");
        assert!(cached.is_file(), "never let go for a failure on the way");

        // Not whole (3): its own, once.
        let home = dir.join("not-whole");
        let flaky = Flaky::new(&home, &[]);
        let spoilt = Payload { sha256: "0".repeat(64), bin_sha256: "0".repeat(64), ..made.clone() };
        let why = upload(&flaky, &spoilt, 7_000, NO_WAIT).await.unwrap_err();
        assert_eq!((why.kind, why.transient), (EnsureErrorKind::Guest, false), "{why}");
        assert_eq!(flaky.runs("finish"), 1);
        assert!(cached.is_file());
        assert!(!home.join("bin/.pill-node.parts").exists(), "its parts let go");

        // A part missing (3): its own.
        let home = dir.join("part-missing");
        let flaky = Flaky::new(&home, &[]);
        let (code, _, err) = flaky.run(STAGE_PART, &["0"], Some(base64_lines(&sent(&made))), STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(0), "{err}");
        let size = made.gz_len.to_string();
        let (code, out, err) = flaky.run(FINISH, &[&made.sha256, "gz", &size, "2"], None, STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(3), "{err}");
        assert!(err.contains("part 2 of 2 is missing"), "{err}");
        assert_eq!(classify(Step::Finish, code, &out, &err).kind, EnsureErrorKind::Guest);
        assert!(!home.join("bin/.pill-node.parts").exists());

        // Would not unpack (4): its own, once, and the cache let go.
        let home = dir.join("no-unpack");
        let flaky = Flaky::new(&home, &[]);
        let broken = not_gzip(&cached, b"not gzip at all");
        let why = upload(&flaky, &broken, CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert_eq!((why.kind, why.transient), (EnsureErrorKind::Guest, false), "{why}");
        assert_eq!(flaky.runs("finish"), 1);
        assert!(!cached.exists(), "made again next time");

        // Does not run there (5): its own, once.
        let home = dir.join("no-run");
        let flaky = Flaky::new(&home, &[]);
        let broken_bin = dir.join("broken-node");
        fake_node(&broken_bin, false, 1_000);
        let why = upload(&flaky, &payload(&data, &broken_bin, true).unwrap(), CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert_eq!((why.kind, why.transient), (EnsureErrorKind::Guest, false), "{why}");
        assert!(why.message.contains("does not run here"), "{why}");
        assert_eq!(flaky.runs("finish"), 1);

        // Not found (127): its own, once.
        let made = payload(&data, &bin, true).unwrap();
        assert!(cached.is_file(), "made again");
        let home = dir.join("bare");
        let bare = Local { home: home.clone(), path: Some(dir.join("nowhere")) };
        let why = upload(&bare, &made, CHUNK_BYTES, NO_WAIT).await.unwrap_err();
        assert_eq!((why.kind, why.transient), (EnsureErrorKind::Guest, false), "{why}");

        // Not a sandbox pill-node can go in, or none to send: none on the hub.
        let mac = Flaky::new(&dir.join("mac"), &[]);
        struct Says(&'static str);
        impl Exec for Says {
            async fn run(&self, _: &str, _: &[&str], _: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
                Ok((Some(0), self.0.to_owned(), String::new()))
            }
        }
        let why = push(&Says("os=Darwin\narch=arm64\ngzip=1\nbase64=1\n"), None, &data, NO_WAIT, |_| async { Ok(bin.clone()) }).await.unwrap_err();
        assert_eq!(why.kind, EnsureErrorKind::BinaryUnavailable, "{why}");
        let why = push(&mac, None, &data, NO_WAIT, |_| async { Err("this hub has no pill-node to send".to_owned()) }).await.unwrap_err();
        assert_eq!((why.kind, why.message.as_str()), (EnsureErrorKind::BinaryUnavailable, "this hub has no pill-node to send"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in sandbox for many pushes at once: every script answers
    /// after `delay`, as a Linux one with no `gzip`; how many of its
    /// provider's, and of all, run at once is counted.
    struct Counted<'a> {
        provider: usize,
        delay: Duration,
        counts: &'a Counts,
    }

    #[derive(Default)]
    struct Counts {
        now: [AtomicUsize; 2],
        most: [AtomicUsize; 2],
        all_now: AtomicUsize,
        all_most: AtomicUsize,
        runs: AtomicUsize,
    }

    impl Exec for Counted<'_> {
        async fn run(&self, script: &str, _: &[&str], _: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
            let c = self.counts;
            let now = c.now[self.provider].fetch_add(1, Ordering::SeqCst) + 1;
            c.most[self.provider].fetch_max(now, Ordering::SeqCst);
            let all = c.all_now.fetch_add(1, Ordering::SeqCst) + 1;
            c.all_most.fetch_max(all, Ordering::SeqCst);
            c.runs.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(self.delay).await;
            c.now[self.provider].fetch_sub(1, Ordering::SeqCst);
            c.all_now.fetch_sub(1, Ordering::SeqCst);
            Ok((Some(0), if script == PROBE { "os=Linux\narch=x86_64\ngzip=0\nbase64=1\n".into() } else { String::new() }, String::new()))
        }
    }

    fn provider_id(n: u8) -> SandboxProviderId {
        SandboxProviderId::parse(&format!("sbx_01JD00000000000000000000{n:02}")).unwrap()
    }

    /// However many pushes are asked at once, no more than the bound run
    /// into one provider's sandboxes at once (probe and parts alike),
    /// another provider's on beside them; a permit goes back when its push
    /// fails, and when it is dropped mid-way.
    #[tokio::test]
    async fn pushes_into_one_providers_sandboxes_are_bounded_and_their_permits_always_go_back() {
        let dir = scratch("bounded");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        fake_node(&bin, true, 4_000);
        let limiter = PushLimiter::new(2);
        let (a, b) = (provider_id(1), provider_id(2));
        assert_eq!(PushLimiter::default().limit(), MAX_CONCURRENT_PUSHES_PER_PROVIDER);
        assert_eq!(limiter.available(&a), 2, "none taken yet");

        let counts = Counts::default();
        let execs: Vec<(Counted, &SandboxProviderId)> = (0..12).map(|i| (Counted { provider: i % 2, delay: Duration::from_millis(30), counts: &counts }, if i % 2 == 0 { &a } else { &b })).collect();
        let pushed = futures_util::future::join_all(execs.iter().map(|(exec, provider)| push(exec, Some((&limiter, *provider)), &data, NO_WAIT, |_| async { Ok(bin.clone()) }))).await;
        assert!(pushed.iter().all(Result::is_ok), "{pushed:?}");
        assert_eq!(counts.runs.load(Ordering::SeqCst), 12 * 3, "a probe, a part and its putting in place each");
        assert_eq!(counts.most[0].load(Ordering::SeqCst), 2, "never more than the bound into one provider's");
        assert_eq!(counts.most[1].load(Ordering::SeqCst), 2);
        assert_eq!(counts.all_most.load(Ordering::SeqCst), 4, "each provider's bound its own");
        assert_eq!((limiter.available(&a), limiter.available(&b)), (2, 2), "every permit back");

        // Failed: its permit back.
        struct Fails;
        impl Exec for Fails {
            async fn run(&self, _: &str, _: &[&str], _: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
                Ok((Some(127), String::new(), "sh: uname: not found".into()))
            }
        }
        assert_eq!(push(&Fails, Some((&limiter, &a)), &data, NO_WAIT, |_| async { Ok(bin.clone()) }).await.unwrap_err().kind, EnsureErrorKind::Guest);
        assert_eq!(limiter.available(&a), 2);

        // Dropped mid-way (its turn cut, its caller gone): its permit back.
        let stuck = Counts::default();
        let hangs = Counted { provider: 0, delay: Duration::from_secs(3600), counts: &stuck };
        let running = async {
            while stuck.runs.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            limiter.available(&a)
        };
        tokio::select! {
            _ = push(&hangs, Some((&limiter, &a)), &data, NO_WAIT, |_| async { Ok(bin.clone()) }) => panic!("it never ends"),
            free = running => assert_eq!(free, 1, "held while it runs"),
        }
        assert_eq!(limiter.available(&a), 2, "let go with it");

        // A bound set later holds for providers not pushed to yet.
        limiter.set_limit(1);
        assert_eq!((limiter.available(&a), limiter.available(&provider_id(3))), (2, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A limiter of a hub that has `limit` bulk uploads at once.
    fn hub_wide(limiter: PushLimiter, limit: usize) -> (PushLimiter, Arc<BulkUploadLimiter>) {
        let bulk = Arc::new(BulkUploadLimiter::new(limit));
        (limiter.with_bulk_uploads(Arc::clone(&bulk)), bulk)
    }

    /// However many providers are pushed to at once, no more pushes run than
    /// the hub has bulk uploads, each provider with turns of its own to spare;
    /// all get through, their places given back.
    #[tokio::test]
    async fn pushes_into_every_providers_sandboxes_share_the_hubs_bulk_uploads() {
        let dir = scratch("hub-wide");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        fake_node(&bin, true, 4_000);
        let (limiter, bulk) = hub_wide(PushLimiter::default(), 2);
        let providers = [provider_id(1), provider_id(2), provider_id(3)];
        let counts = Counts::default();
        let exec = Counted { provider: 0, delay: Duration::from_millis(30), counts: &counts };
        let pushed = futures_util::future::join_all((0..9).map(|i| push(&exec, Some((&limiter, &providers[i % 3])), &data, NO_WAIT, |_| async { Ok(bin.clone()) }))).await;
        assert!(pushed.iter().all(Result::is_ok), "{pushed:?}");
        assert_eq!(counts.runs.load(Ordering::SeqCst), 9 * 3, "a probe, a part and its putting in place each");
        assert_eq!(counts.all_most.load(Ordering::SeqCst), 2, "never more than the hub's bound over them all");
        assert_eq!(bulk.available(), 2, "every place back");
        assert!(providers.iter().all(|p| limiter.available(p) == limiter.limit()), "and every turn");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A push that never waits leaves the hub's last bulk upload to those
    /// something waits on: refused at once in words that pass, its turn at
    /// its provider given back and its breaker none the wiser. A push that
    /// waits, and a warm base's, may have that last one.
    #[tokio::test(start_paused = true)]
    async fn a_push_that_never_waits_leaves_the_hubs_last_bulk_upload() {
        let (limiter, bulk) = hub_wide(PushLimiter::default().with_breaker(1, Duration::from_secs(30)), 3);
        let (a, b) = (provider_id(1), provider_id(2));
        let one = limiter.try_acquire(&a).unwrap();
        let two = limiter.try_acquire(&b).unwrap();
        assert_eq!((bulk.available(), limiter.available(&a)), (1, limiter.limit() - 1));
        let begun = tokio::time::Instant::now();
        for _ in 0..3 {
            let none = limiter.try_acquire(&a).err().expect("the last is left");
            assert_eq!((none.kind, none.code.as_deref(), none.transient), (EnsureErrorKind::Transport, Some("timeout"), true), "{none}");
            assert!(none.message.starts_with(PUSH_NO_TURN) && none.message.contains("hub bulk upload limit of 3 busy") && is_push_limiter_wait(&none.message) && is_hub_bulk_wait(&none.message), "{none}");
            assert!(crate::runner::sandbox_says_transient(&none.message.to_lowercase()), "{none}");
        }
        assert_eq!(begun.elapsed(), Duration::ZERO, "never waited");
        assert_eq!((bulk.available(), limiter.available(&a)), (1, limiter.limit() - 1), "nothing kept by what was refused");

        let last = limiter.acquire(&a).await.expect("the breaker closed, the last place one that waits may have");
        assert!(!last.is_probe() && bulk.available() == 0);
        drop(last);
        let warm = limiter.acquire_warm(&a).await.expect("as a warm base's may");
        assert_eq!(bulk.available(), 0);
        drop((warm, one));
        assert!(limiter.try_acquire(&a).is_ok(), "two free: one of them");
        drop(two);
        assert_eq!(bulk.available(), 3);
    }

    /// A push that has its turn at its provider and waits for its place among
    /// the hub's bulk uploads does so within the one wait, and fails at once
    /// as the breaker trips. Either way its turn goes back, and it is counted
    /// for nothing: the breaker is not tripped by it, nor left half-open with
    /// a push that never began.
    #[tokio::test(start_paused = true)]
    async fn a_push_waits_for_the_hubs_bulk_uploads_within_its_wait_and_minds_the_breaker() {
        for warm in [false, true] {
            let (limiter, bulk) = hub_wide(PushLimiter::new(2).with_breaker(1, Duration::from_secs(30)).with_permit_wait(Duration::from_secs(5)), 1);
            let a = provider_id(1);
            let turn = || async { if warm { limiter.acquire_warm(&a).await } else { limiter.acquire(&a).await } };
            let turns_back = || limiter.available(&a) == 2 && limiter.lane(&a).warm_sem.available_permits() == 1;

            // Its wait is one: part of it spent on its turn at its provider,
            // the rest on the hub's.
            let lane = limiter.lane(&a);
            let theirs = if warm { lane.warm_sem.clone().acquire_owned().await } else { lane.sem.clone().acquire_many_owned(2).await }.unwrap();
            let elsewhere = bulk.try_acquire("elsewhere").unwrap();
            let begun = tokio::time::Instant::now();
            let (late, ()) = tokio::join!(turn(), async {
                tokio::time::sleep(Duration::from_secs(3)).await;
                drop(theirs);
            });
            let late = late.err().expect("no place came");
            assert!((Duration::from_secs(5)..Duration::from_secs(6)).contains(&begun.elapsed()), "warm {warm}: {:?}", begun.elapsed());
            assert_eq!((late.kind, late.code.as_deref(), late.transient), (EnsureErrorKind::Transport, Some("timeout"), true), "{late}");
            assert!(late.message.starts_with(PUSH_NO_TURN) && late.message.contains("within 5 s (hub bulk upload limit of 1 busy)") && is_push_limiter_wait(&late.message) && is_hub_bulk_wait(&late.message), "{late}");
            assert!(crate::runner::sandbox_says_transient(&late.message.to_lowercase()), "{late}");
            let counted = {
                let breaker = lane.breaker();
                (breaker.open_until, breaker.failures)
            };
            assert!(turns_back() && counted == (None, 0), "warm {warm}: counted for nothing: {counted:?}");

            // The breaker trips as it waits: at once.
            let begun = tokio::time::Instant::now();
            let (refused, ()) = tokio::join!(turn(), async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                lane.breaker().trip(tokio::time::Instant::now() + Duration::from_secs(30));
                lane.tripped.notify_waiters();
            });
            let refused = refused.err().expect("woken by the trip");
            assert_eq!(refused.code.as_deref(), Some("circuit_open"), "{refused}");
            assert!((Duration::from_secs(1)..Duration::from_secs(2)).contains(&begun.elapsed()), "warm {warm}: {:?}", begun.elapsed());
            assert!(turns_back(), "warm {warm}");

            // Half-open, the one that would try the way again waits: until it
            // has its place it is not that one, and leaves no mark.
            tokio::time::advance(Duration::from_secs(30)).await;
            assert_eq!(turn().await.err().expect("no place came").code.as_deref(), Some("timeout"));
            assert!(turns_back() && !lane.breaker().probing, "warm {warm}");
            drop(elsewhere);
            let probe = turn().await.expect("its place, and its turn");
            assert!(probe.is_probe() && bulk.available() == 0);
            probe.settle(None);
            assert!(turns_back() && bulk.available() == 1);
        }
    }

    /// A push that waited out its provider's own share of the hub's bulk
    /// uploads, while another provider had room, says so: its provider is what
    /// kept it, not the hub, and another's push goes at once.
    #[tokio::test(start_paused = true)]
    async fn a_push_late_for_its_providers_share_is_not_said_to_wait_for_the_hub() {
        let (limiter, bulk) = hub_wide(PushLimiter::default().with_permit_wait(Duration::from_secs(5)), 3);
        let (a, b) = (provider_id(1), provider_id(2));
        let own: Vec<_> = (0..bulk.provider_limit()).map(|_| bulk.try_acquire(a.as_str()).unwrap()).collect();
        for warm in [false, true] {
            let late = if warm { limiter.acquire_warm(&a).await } else { limiter.acquire(&a).await }.err().expect("its share is taken");
            assert!(late.message.starts_with(PUSH_NO_TURN) && late.message.contains("within 5 s (2 of the hub's bulk uploads its own already)"), "{late}");
            assert!(is_push_limiter_wait(&late.message) && !is_hub_bulk_wait(&late.message), "{late}");
            assert!(crate::runner::sandbox_says_transient(&late.message.to_lowercase()), "{late}");
        }
        let begun = tokio::time::Instant::now();
        let other = limiter.acquire(&b).await.expect("another's");
        assert_eq!(begun.elapsed(), Duration::ZERO);

        // The hub's last taken too: no provider would have done better.
        let late = limiter.acquire(&a).await.err().expect("still taken");
        assert!(is_hub_bulk_wait(&late.message), "{late}");
        drop((own, other));
        assert_eq!((bulk.available(), limiter.available(&a), limiter.available(&b)), (3, limiter.limit(), limiter.limit()));
        assert!(!is_hub_bulk_wait("hub bulk upload limit of 4 busy"), "only as a push says it");
    }

    /// Whether a push would have a turn now is what taking one says: not
    /// while its provider's are all taken, its breaker is open or tried
    /// again, or the hub has but one bulk upload left.
    #[tokio::test(start_paused = true)]
    async fn whether_a_push_would_have_a_turn_now_is_told_without_taking_one() {
        let (limiter, bulk) = hub_wide(PushLimiter::new(1).with_breaker(1, Duration::from_secs(30)), 4);
        let (a, b) = (provider_id(1), provider_id(2));
        let agrees = |provider: &SandboxProviderId| {
            let can = limiter.can_try_now(provider);
            assert_eq!(limiter.try_acquire(provider).is_ok(), can);
            can
        };
        assert!(limiter.can_try_now(&a) && limiter.per.lock().unwrap().is_empty(), "never pushed to, and none taken");
        assert!(agrees(&a) && agrees(&b));

        let held = limiter.acquire(&a).await.unwrap();
        assert!(!agrees(&a) && agrees(&b), "its provider's one is taken");
        held.settle(Some(&transient("connect timeout 350ms")));
        assert!(!agrees(&a) && agrees(&b), "paused");
        tokio::time::advance(Duration::from_secs(30)).await;
        assert!(limiter.can_try_now(&a), "one may try the way again");
        let probe = limiter.try_acquire(&a).unwrap();
        assert!(!agrees(&a));
        probe.settle(None);
        assert!(agrees(&a));

        let mut elsewhere: Vec<_> = (0..3).map(|_| bulk.try_acquire("elsewhere").unwrap()).collect();
        assert!(!agrees(&a) && !agrees(&b), "one left, for those that wait");
        elsewhere.pop();
        assert!(agrees(&a) && agrees(&b));

        // Bounded by no hub: its provider's alone.
        let alone = PushLimiter::new(1);
        let _held = alone.try_acquire(&a).unwrap();
        assert!(!alone.can_try_now(&a) && alone.can_try_now(&b));
    }

    /// A provider's plugin that takes archives whole, its one sandbox a
    /// folder beside it, each archive noted in `tars`.
    #[cfg(target_os = "linux")]
    const TAKES_TARS: &str = r#"#!/bin/sh
here=$(dirname "$0"); box="$here/box"; mkdir -p "$box"
case "$1" in
describe) echo '{"api":1,"name":"Mock","fields":{},"capabilities":{"upload_tar":true}}' ;;
exec) shift 3; cd "$box" && HOME="$box" PILL_SANDBOX_HOME= exec "$@" ;;
upload-tar) echo "$5" >> "$here/tars"; mkdir -p "$5" && tar -xzof "$9" -C "$5" || exit 1
  echo "{\"bytes_uploaded\":$(($(wc -c < "$9")))}" ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

    /// Where the hub has one bulk upload in all, a push that holds it sends
    /// its program whole through the hub's own [`crate::sandboxes::Sandboxes`]:
    /// the call takes no place of its own, which would never come.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_sent_whole_takes_one_bulk_upload_never_two() {
        let dir = scratch("one-bulk");
        let (data, bin, plugin) = (dir.join("hub"), dir.join("pill-node-src"), dir.join("pill-sandbox-mock"));
        fake_node(&bin, true, 4_000);
        crate::sandbox_git::tests::exec_ready_script(&plugin, TAKES_TARS);
        let keys = Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let sandboxes = crate::sandboxes::Sandboxes::with_bulk_uploads(keys, BulkUploadLimiter::new(1));
        let provider = crate::sandbox_git::tests::mock_provider(&plugin);
        let exec = InSandbox { sandboxes: &sandboxes, provider: &provider, sandbox: "sb-1" };
        for turn in [PushTurn::Wait, PushTurn::WarmBase, PushTurn::Now] {
            let _ = std::fs::remove_dir_all(dir.join("box"));
            let _ = std::fs::remove_file(dir.join("tars"));
            let none: Option<NoFallBack> = None;
            let sent = push_or_fall_back(&exec, Some((sandboxes.push_limiter(), &provider.id)), turn.into(), &data, NO_WAIT, |_| async { Ok(bin.clone()) }, none);
            tokio::time::timeout(Duration::from_secs(60), sent).await.expect("never waits for itself").unwrap();
            assert_eq!(std::fs::read_to_string(dir.join("tars")).unwrap().lines().count(), 1, "{turn:?}: whole");
            assert_eq!(std::fs::read(dir.join("box/.pill/bin/pill-node")).unwrap(), std::fs::read(&bin).unwrap());
            assert_eq!(sandboxes.bulk_uploads().available(), 1, "{turn:?}: given back");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in sandbox that takes every part after a second, or refuses
    /// the one numbered `fails`; how many are on their way at once is noted.
    #[derive(Default)]
    struct TakesParts {
        fails: Option<&'static str>,
        now: AtomicUsize,
        most: AtomicUsize,
    }

    impl Exec for &TakesParts {
        async fn run(&self, script: &str, args: &[&str], _: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
            if script != STAGE_PART {
                return Ok((Some(0), if script == PROBE { "os=Linux\narch=x86_64\ngzip=0\nbase64=1\n".into() } else { String::new() }, String::new()));
            }
            self.most.fetch_max(self.now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(1)).await;
            self.now.fetch_sub(1, Ordering::SeqCst);
            Ok(if self.fails == Some(args[0]) { (Some(1), String::new(), "No space left on device".into()) } else { (Some(0), String::new(), String::new()) })
        }
    }

    /// A push alone at its provider has as many parts on their way as one may;
    /// all of a provider's, its warm base's among them, share its slots and
    /// all get through, another provider's beside them with its own. One that
    /// fails gives its slots back.
    #[tokio::test(start_paused = true)]
    async fn the_parts_on_their_way_into_one_providers_sandboxes_share_its_slots() {
        let dir = scratch("part-slots");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        // Its first part, and as many after it as one push sends at once.
        std::fs::write(&bin, vec![b'#'; CHUNK_BYTES * UPLOAD_CONCURRENCY + 1]).unwrap();
        let limiter = PushLimiter::default();
        let (a, b) = (provider_id(1), provider_id(2));
        let free = |provider: &SandboxProviderId| limiter.lane(provider).parts.available_permits();
        let most = |parts: &TakesParts| parts.most.load(Ordering::SeqCst);
        let pushed = |parts, provider, turn: PushTurn| {
            let (limiter, data, bin) = (&limiter, &data, bin.clone());
            async move {
                let none: Option<NoFallBack> = None;
                push_or_fall_back(&parts, Some((limiter, provider)), turn.into(), data, NO_WAIT, |_| async { Ok(bin) }, none).await
            }
        };

        let one = TakesParts::default();
        pushed(&one, &a, PushTurn::Wait).await.unwrap();
        assert_eq!(most(&one), UPLOAD_CONCURRENCY, "alone: its full speed");

        let (theirs, others) = (TakesParts::default(), TakesParts::default());
        let mut all: Vec<_> = (0..MAX_CONCURRENT_PUSHES_PER_PROVIDER).map(|_| pushed(&theirs, &a, PushTurn::Wait)).collect();
        all.push(pushed(&theirs, &a, PushTurn::WarmBase));
        all.push(pushed(&others, &b, PushTurn::Wait));
        for done in futures_util::future::join_all(all).await {
            done.unwrap();
        }
        assert_eq!((most(&theirs), most(&others)), (PROVIDER_UPLOAD_PARTS, UPLOAD_CONCURRENCY));
        assert_eq!((free(&a), free(&b)), (PROVIDER_UPLOAD_PARTS, PROVIDER_UPLOAD_PARTS), "every slot back");

        let refused = TakesParts { fails: Some("3"), ..TakesParts::default() };
        assert_eq!(pushed(&refused, &a, PushTurn::Wait).await.unwrap_err().kind, EnsureErrorKind::Guest);
        assert_eq!(free(&a), PROVIDER_UPLOAD_PARTS, "those of the parts it dropped too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With its parts, `FINISH` reads them in order straight into its check
    /// and its unpacking: the file the three arguments' way puts them
    /// together in is only ever let go there.
    #[test]
    fn finish_with_its_parts_never_puts_them_together_in_a_file() {
        let begun = FINISH.find("if [ -n \"$count\" ]; then").unwrap();
        let ended = begun + FINISH[begun..].find("\nelse\n").unwrap();
        let parts_way = &FINISH[begun..ended];
        assert_eq!(parts_way.matches("\"$s\"").count(), 1, "{parts_way}");
        assert!(parts_way.contains("rm -f \"$s\""), "{parts_way}");
        // Compressed: unpacked first, once; read again only where that failed.
        let (unpacked, failed, again) = (parts_way.find("stream_parts | gzip -dc > \"$t\"").unwrap(), parts_way.find("if [ -n \"$bad\" ]").unwrap(), parts_way.find("stream_parts | sha256sum").unwrap());
        assert!(unpacked < failed && failed < again, "{parts_way}");
        assert!(parts_way.contains("stream_parts | sha256sum") && parts_way.contains("stream_parts | gzip -dc > \"$t\"") && parts_way.contains("stream_parts > \"$t\""), "{parts_way}");
        // Not compressed: read once, into the program's own file, which is
        // what is checked.
        let raw = &parts_way[parts_way.find("\n  else\n").unwrap()..];
        let written = raw.find("stream_parts > \"$t\"").unwrap();
        assert!(written < raw.find("sha256sum < \"$t\"").unwrap() && written < raw.find("wc -c < \"$t\"").unwrap(), "{raw}");
        assert_eq!(raw.matches("stream_parts").count(), 1, "{raw}");
        assert_eq!(FINISH.matches("sha256sum -c").count(), 1, "the three arguments' way alone");
    }

    /// Run again with no parts left, `FINISH` answers 0 only for the very
    /// program it put in place: one changed since (its size not what was
    /// noted) is never taken for it. Where the sandbox has no `wc`, the
    /// SHA-256 alone is noted and read.
    #[tokio::test]
    async fn finish_run_again_trusts_only_the_program_it_put_in_place() {
        if !tools_present(&["base64", "gzip", "sha256sum", "wc"]) {
            eprintln!("skipped: this machine has no base64, gzip, sha256sum or wc");
            return;
        }
        let dir = scratch("sent-mark");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        let body = fake_node(&bin, true, 20_000);
        let made = payload(&data, &bin, true).unwrap();
        let (size, count) = (made.gz_len.to_string(), made.gz_len.div_ceil(7_000).to_string());
        let bin_len = made.bin_len.to_string();
        let args: [&str; 6] = [&made.sha256, made.kind, &size, &count, &made.bin_sha256, &bin_len];

        let home = dir.join("with-wc");
        let local = Local { home: home.clone(), path: None };
        upload(&local, &made, 7_000, NO_WAIT).await.unwrap();
        assert_eq!(std::fs::read_to_string(home.join("bin/.pill-node.sent")).unwrap(), format!("{} {}\n", made.sha256, body.len()), "its SHA-256 and the size put in place");
        let (code, _, err) = local.run(FINISH, &args, None, STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(0), "its answer lost, run again: {err}");
        // Put there since, another program of the same name.
        let mut other = body.clone();
        other.extend_from_slice(b"# changed\n");
        std::fs::write(home.join("bin/pill-node"), &other).unwrap();
        let (code, _, err) = local.run(FINISH, &args, None, STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(3), "never taken for the one it put: {err}");
        assert!(err.contains("part 1 of"), "{err}");
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), other, "left as it is");

        // No `wc`: its SHA-256 alone.
        let tools = tools_only(&dir, &["sh", "base64", "gzip", "sha256sum", "mkdir", "rm", "mv", "chmod", "cat", "printf"]);
        assert!(!tools.join("wc").exists());
        let home = dir.join("without-wc");
        let bare = Local { home: home.clone(), path: Some(tools) };
        upload(&bare, &made, 7_000, NO_WAIT).await.unwrap();
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
        assert_eq!(std::fs::read_to_string(home.join("bin/.pill-node.sent")).unwrap(), format!("{}\n", made.sha256));
        let (code, _, err) = bare.run(FINISH, &args, None, STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(0), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `FINISH` that fails where it never meant to (`set -e`: here its
    /// unpacked file cannot be replaced) lets go of its parts and what it
    /// half-made; one ended by a signal (its transport cut) keeps its parts
    /// for a try again.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn finish_that_fails_unforeseen_lets_its_parts_go_but_one_cut_keeps_them() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("finish-exit");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        fake_node(&bin, true, 20_000);
        let made = payload(&data, &bin, true).unwrap();
        let size = made.gz_len.to_string();
        async fn stage(local: &Local, bytes: &[u8]) -> (Option<i32>, String, String) {
            local.run(STAGE_PART, &["0"], Some(base64_lines(bytes)), STEP_WITHIN).await.unwrap()
        }

        let home = dir.join("unforeseen");
        let local = Local { home: home.clone(), path: None };
        assert_eq!(stage(&local, &sent(&made)).await.0, Some(0));
        std::fs::create_dir_all(home.join("bin/.pill-node.tmp/in-the-way")).unwrap();
        let (code, _, err) = local.run(FINISH, &[&made.sha256, "gz", &size, "1"], None, STEP_WITHIN).await.unwrap();
        assert!(code.is_some_and(|c| c != 0 && !(3..=5).contains(&c)), "{code:?}: {err}");
        assert!(!home.join("bin/.pill-node.parts").exists() && !home.join("bin/.pill-node.tmp").exists() && !home.join("bin/.pill-node.stage").exists(), "nothing half-made left");
        assert!(!home.join("bin/pill-node").exists());

        // Cut by a signal mid-way (its `gzip` ends the script): its parts
        // kept, where `sh` runs no exit trap for a signal not trapped.
        let dash = std::fs::canonicalize("/bin/sh").is_ok_and(|sh| sh.file_name().is_some_and(|n| n == "dash"));
        if dash {
            let tools = tools_only(&dir, &["sh", "base64", "sha256sum", "mkdir", "rm", "mv", "chmod", "cat", "printf", "sleep", "kill"]);
            let gzip = tools.join("gzip");
            std::fs::write(&gzip, "#!/bin/sh\nkill -TERM \"$PPID\"\nsleep 1\n").unwrap();
            set_mode(&gzip, 0o755).unwrap();
            let home = dir.join("cut");
            let cut = Local { home: home.clone(), path: Some(tools) };
            assert_eq!(stage(&cut, &sent(&made)).await.0, Some(0));
            let (code, _, err) = cut.run(FINISH, &[&made.sha256, "gz", &size, "1"], None, STEP_WITHIN).await.unwrap();
            assert_eq!(code, None, "ended by its signal: {err}");
            assert!(home.join("bin/.pill-node.parts/0").is_file(), "its parts kept for a try again");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What is in `home`'s `bin` that begins with `name`.
    fn left_in_bin(home: &Path, name: &str) -> Vec<String> {
        let Ok(all) = std::fs::read_dir(home.join("bin")) else { return Vec::new() };
        all.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(name)).collect()
    }

    /// A script begun in `home`, what it is sent held back: write to its
    /// stdin, and drop it, to let it go on.
    #[cfg(unix)]
    fn begun(home: &Path, script: &str, args: &[&str], path: Option<&Path>) -> std::process::Child {
        let mut command = std::process::Command::new("/bin/sh");
        if let Some(path) = path {
            command.env("PATH", path);
        }
        let piped = std::process::Stdio::piped;
        command.args(["-c", script, "pill"]).args(args).env("PILL_SANDBOX_HOME", home).env("PILL_SANDBOX_NO_LINK", "1").stdin(piped()).stdout(piped()).stderr(piped()).spawn().unwrap()
    }

    /// Waits for `so`, 20 s at most.
    #[cfg(unix)]
    async fn until(what: &str, so: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !so() {
            assert!(Instant::now() < end, "never: {what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// A part that runs on in the sandbox after its send was let go (its
    /// `exec` dropped, not what it ran there) leaves nothing: neither one
    /// that was being written as the parts were let go, nor one begun after.
    /// The next send's first part begins anew all the same.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_part_that_comes_after_its_send_was_let_go_leaves_nothing() {
        use std::io::Write;
        if !tools_present(&["base64"]) {
            eprintln!("skipped: this machine has no base64");
            return;
        }
        let home = scratch("late-part");
        let local = Local { home: home.clone(), path: None };
        let part = async |n: &str| local.run(STAGE_PART, &[n], Some(base64_lines(b"a part")), STEP_WITHIN).await.unwrap();
        assert_eq!(part("0").await.0, Some(0));
        let mut late = begun(&home, STAGE_PART, &["1"], None);
        until("the late part begun", || std::fs::read_dir(home.join("bin/.pill-node.parts")).unwrap().count() == 2).await;

        assert_eq!(local.run(STAGE_CLEAN, &[], None, CLEAN_WITHIN).await.unwrap().0, Some(0));
        assert_eq!(left_in_bin(&home, ".pill-node"), [""; 0], "let go whole, the late one's file too");
        late.stdin.take().unwrap().write_all(&base64_lines(b"late")).unwrap();
        assert!(!late.wait_with_output().unwrap().status.success(), "never taken for sent");
        let (code, _, err) = part("2").await;
        assert_eq!(code, Some(3), "{err}");
        assert!(err.contains("part 2 came after the others were let go"), "{err}");
        assert_eq!(left_in_bin(&home, ".pill-node"), [""; 0], "never made again");

        // Let go with none there, and begun anew after.
        assert_eq!(local.run(STAGE_CLEAN, &[], None, CLEAN_WITHIN).await.unwrap().0, Some(0));
        assert_eq!((part("0").await.0, part("1").await.0), (Some(0), Some(0)));
        assert_eq!(std::fs::read_dir(home.join("bin/.pill-node.parts")).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A sandbox whose parts run on once their `exec` is dropped, each from
    /// the third on begun only once `gate` opens; the second is refused as
    /// soon as another is on its way.
    #[cfg(unix)]
    struct RunsOn {
        home: PathBuf,
        gate: Arc<tokio::sync::Semaphore>,
        late: Mutex<Vec<tokio::task::JoinHandle<Option<i32>>>>,
    }

    #[cfg(unix)]
    impl Exec for RunsOn {
        async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
            let local = Local { home: self.home.clone(), path: None };
            match args.first() {
                Some(&"1") if script == STAGE_PART => {
                    until("another part on its way", || !self.late.lock().unwrap().is_empty()).await;
                    Ok((Some(1), String::new(), "No space left on device".into()))
                }
                Some(&at) if script == STAGE_PART && at != "0" => {
                    let (gate, at) = (self.gate.clone(), at.to_owned());
                    let runs = tokio::spawn(async move {
                        let _open = gate.acquire().await.unwrap();
                        local.run(STAGE_PART, &[&at], stdin, within).await.unwrap().0
                    });
                    self.late.lock().unwrap().push(runs);
                    std::future::pending().await
                }
                _ => local.run(script, args, stdin, within).await,
            }
        }
    }

    /// A send one part of which the sandbox refused lets its parts go, and
    /// those on their way beside it, that reach the sandbox after, do not
    /// bring them back.
    #[cfg(unix)]
    #[tokio::test]
    async fn parts_given_up_with_their_send_never_bring_its_folder_back() {
        if !tools_present(&["base64"]) {
            eprintln!("skipped: this machine has no base64");
            return;
        }
        let dir = scratch("given-up");
        let bin = dir.join("pill-node-src");
        fake_node(&bin, true, 40_000);
        let made = payload(&dir.join("hub"), &bin, false).unwrap();
        let sandbox = RunsOn { home: dir.join("sandbox"), gate: Arc::new(tokio::sync::Semaphore::new(0)), late: Mutex::default() };
        let why = upload(&sandbox, &made, 5_000, NO_WAIT).await.unwrap_err();
        assert!(why.kind == EnsureErrorKind::Guest && why.message.contains("part 2 of"), "{why}");
        assert_eq!(left_in_bin(&sandbox.home, ".pill-node"), [""; 0], "its parts let go");
        sandbox.gate.add_permits(UPLOAD_CONCURRENCY);
        let late = std::mem::take(&mut *sandbox.late.lock().unwrap());
        assert!(!late.is_empty());
        for part in late {
            assert_eq!(part.await.unwrap(), Some(3), "refused");
        }
        assert_eq!(left_in_bin(&sandbox.home, ".pill-node"), [""; 0], "nor come back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each `FINISH` writes the program to a file of its own: one cut off
    /// that runs on in the sandbox keeps its own while the try again puts the
    /// program in place, and never spoils it. What one no longer there left
    /// (or a hub that named it for all) is let go.
    #[cfg(unix)]
    #[tokio::test]
    async fn each_finish_writes_a_file_of_its_own_and_lets_go_what_a_dead_one_left() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("finish-own-file");
        let bin = dir.join("pill-node-src");
        let body = fake_node(&bin, true, 20_000);
        let made = payload(&dir.join("hub"), &bin, true).unwrap();
        let (size, bin_len) = (made.gz_len.to_string(), made.bin_len.to_string());
        let args: [&str; 6] = [&made.sha256, "gz", &size, "1", &made.bin_sha256, &bin_len];
        let home = dir.join("sandbox");
        let local = Local { home: home.clone(), path: None };
        let (code, _, err) = local.run(STAGE_PART, &["0"], Some(base64_lines(&sent(&made))), STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(0), "{err}");

        let mut ended = std::process::Command::new("sh").args(["-c", "exit 0"]).spawn().unwrap();
        let dead = format!(".pill-node.tmp.{}", ended.id());
        ended.wait().unwrap();
        for left in [dead.as_str(), ".pill-node.tmp"] {
            std::fs::write(home.join("bin").join(left), "half").unwrap();
        }

        // One held as it unpacks, its program half written.
        let tools = tools_only(&dir, &["sh", "base64", "sha256sum", "mkdir", "rm", "mv", "chmod", "cat", "printf", "sleep", "wc"]);
        let (gate, gzip) = (dir.join("gate"), tools.join("gzip"));
        std::fs::write(&gate, "").unwrap();
        std::fs::write(&gzip, format!("#!/bin/sh\nprintf half\nwhile [ -e '{}' ]; do sleep 0.02; done\nexit 1\n", gate.display())).unwrap();
        set_mode(&gzip, 0o755).unwrap();
        let held = begun(&home, FINISH, &args, Some(&tools));
        let own = format!(".pill-node.tmp.{}", held.id());
        until("half written", || std::fs::read(home.join("bin").join(&own)).is_ok_and(|b| b == b"half")).await;
        assert_eq!(left_in_bin(&home, ".pill-node.tmp"), [own.as_str()], "what the dead one left is let go");

        let (code, _, err) = local.run(FINISH, &args, None, STEP_WITHIN).await.unwrap();
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(left_in_bin(&home, ".pill-node.tmp"), [own.as_str()], "its own gone, the other's not touched");
        assert_eq!(std::fs::read(home.join("bin").join(&own)).unwrap(), b"half");
        std::fs::remove_file(&gate).unwrap();
        assert!(held.wait_with_output().unwrap().status.success(), "the program it was to put in place is there");
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "whole, whatever the other did");
        assert_eq!(left_in_bin(&home, ".pill-node."), [".pill-node.sent"], "nothing else left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plugin's error said as words alone (`{"error":"…"}`) is its own,
    /// with no code (its process failing: a transport's, that may pass);
    /// blank, `null`, a number or a list is none.
    #[test]
    fn a_plugins_error_said_as_words_alone_is_its_own() {
        assert_eq!(plugin_error("{\"error\":\" exec failed: connection reset \"}\n"), Some((None, "exec failed: connection reset".into())));
        assert_eq!(plugin_error_said(r#"{"error":"lost _token=abc"}"#), Some("lost _token=[redacted]".into()));
        for none in [r#"{"error":""}"#, r#"{"error":"   "}"#, r#"{"error":null}"#, r#"{"error":7}"#, r#"{"error":["a"]}"#, r#"{"error":true}"#] {
            assert_eq!(plugin_error(none), None, "{none}");
        }
        let e = classify(Step::Stage, Some(1), "{\"error\":\"exec failed\"}\n", "");
        assert_eq!((e.kind, e.code, e.transient), (EnsureErrorKind::Transport, None, true));
        assert_eq!(e.message, "exec failed");
    }

    fn transient(message: &str) -> EnsureError {
        EnsureError::transport(Some("network".into()), true, message.into())
    }

    /// A provider's pushes that keep failing on the way trip its breaker:
    /// then each fails at once, saying the last failure's words (redacted),
    /// as a transient transport failure (`circuit_open`) until its pause
    /// ends; then one push alone tries the way again: its failure opens it
    /// again at once, its success (or one dropped) never leaves it stuck.
    /// Another provider's pushes go on beside it.
    #[tokio::test(start_paused = true)]
    async fn a_providers_pushes_that_keep_failing_on_the_way_trip_its_breaker() {
        let limiter = PushLimiter::new(2).with_breaker(3, Duration::from_secs(30));
        let (a, b) = (provider_id(1), provider_id(2));
        for n in 0..2 {
            let permit = limiter.acquire(&a).await.unwrap();
            assert!(!permit.is_probe());
            permit.settle(Some(&transient(&format!("connect timeout {n} _token=abc"))));
        }
        limiter.acquire(&a).await.expect("two in a row: not yet").settle(Some(&transient("connect timeout 2 _token=abc")));
        let open = limiter.acquire(&a).await.err().expect("three in a row: paused");
        assert_eq!((open.kind, open.code.as_deref(), open.transient), (EnsureErrorKind::Transport, Some("circuit_open"), true), "{open}");
        assert!(open.message.contains("paused for 30 s") && open.message.contains("connect timeout 2 _token=[redacted]") && !open.message.contains("abc"), "{open}");
        assert_eq!(limiter.available(&a), 2, "no permit kept by what failed at once");
        limiter.acquire(&b).await.expect("another provider's go on").settle(None);

        tokio::time::advance(Duration::from_secs(20)).await;
        assert!(limiter.acquire(&a).await.err().unwrap().message.contains("paused for 10 s"));
        tokio::time::advance(Duration::from_secs(10)).await;
        // Half-open: one push alone tries the way again.
        let probe = limiter.acquire(&a).await.unwrap();
        assert!(probe.is_probe());
        let waits = limiter.acquire(&a).await.err().expect("one alone");
        assert_eq!(waits.code.as_deref(), Some("circuit_open"));
        assert!(waits.message.contains("trying the way again"), "{waits}");
        // Dropped (its push cancelled): never stuck, nothing counted.
        drop(probe);
        let probe = limiter.acquire(&a).await.unwrap();
        assert!(probe.is_probe(), "the next tries the way again");
        // It fails on the way: paused again at once.
        probe.settle(Some(&transient("still down")));
        let open = limiter.acquire(&a).await.err().unwrap();
        assert!(open.message.contains("paused for 30 s") && open.message.contains("still down"), "{open}");
        tokio::time::advance(Duration::from_secs(30)).await;
        // It gets through: closed, every push goes on.
        let probe = limiter.acquire(&a).await.unwrap();
        assert!(probe.is_probe());
        probe.settle(None);
        let (one, two) = (limiter.acquire(&a).await.unwrap(), limiter.acquire(&a).await.unwrap());
        assert!(!one.is_probe() && !two.is_probe());
        drop((one, two));
        // Its count began again: two in a row trip nothing.
        for _ in 0..2 {
            limiter.acquire(&a).await.unwrap().settle(Some(&transient("down")));
        }
        limiter.acquire(&a).await.expect("closed").settle(None);
    }

    /// Only failures on the way that may pass count: the sandbox's own
    /// refusal (its transport got through) closes it again; none on the
    /// hub to send, or a plugin's code that will not pass, leave it as it
    /// is, and never stick the push trying the way again.
    #[tokio::test(start_paused = true)]
    async fn only_failures_on_the_way_that_may_pass_trip_a_providers_breaker() {
        let limiter = PushLimiter::new(1).with_breaker(2, Duration::from_secs(30));
        let a = provider_id(1);
        let unauthorized = EnsureError::transport(Some("unauthorized".into()), false, "the key was refused".into());
        let nothing = EnsureError::unavailable("this hub has no pill-node to send".into());
        let refused = EnsureError::guest("the pill-node sent does not run here".into());
        // An `exec` stopped past its time counts.
        let ran_past = classify(Step::Stage, Some(TIMED_OUT_EXIT), "", RAN_PAST);
        let c = provider_id(3);
        for _ in 0..2 {
            limiter.acquire(&c).await.expect("not yet two in a row").settle(Some(&ran_past));
        }
        let open = limiter.acquire(&c).await.err().expect("two in a row");
        assert!(open.code.as_deref() == Some("circuit_open") && open.message.contains("(it exited 124)"), "{open}");
        for error in [&unauthorized, &nothing, &unauthorized, &nothing] {
            limiter.acquire(&a).await.unwrap().settle(Some(error));
        }
        limiter.acquire(&a).await.unwrap().settle(Some(&transient("down")));
        limiter.acquire(&a).await.unwrap().settle(Some(&refused));
        limiter.acquire(&a).await.unwrap().settle(Some(&transient("down")));
        limiter.acquire(&a).await.expect("the sandbox's own answer began the count again").settle(Some(&transient("down")));
        assert!(limiter.acquire(&a).await.is_err(), "two in a row");
        tokio::time::advance(Duration::from_secs(30)).await;
        for error in [&unauthorized, &nothing] {
            let probe = limiter.acquire(&a).await.unwrap();
            assert!(probe.is_probe());
            probe.settle(Some(error));
        }
        let probe = limiter.acquire(&a).await.unwrap();
        assert!(probe.is_probe(), "still half-open, never stuck");
        probe.settle(Some(&refused));
        assert!(!limiter.acquire(&a).await.unwrap().is_probe(), "closed: the way got through");
    }

    /// A warm base's push has its provider's own slot: at once with every
    /// thread's permit held, none of theirs taken, one at a time (a second
    /// waits for it, as long as any push), under the same breaker: refused
    /// while it is open, and counted by it as any other.
    #[tokio::test(start_paused = true)]
    async fn a_warm_bases_push_never_waits_behind_its_threads_yet_minds_the_breaker() {
        let limiter = PushLimiter::default().with_breaker(1, Duration::from_secs(30)).with_permit_wait(Duration::from_secs(5));
        let a = provider_id(1);
        let mut held = Vec::new();
        for _ in 0..MAX_CONCURRENT_PUSHES_PER_PROVIDER {
            held.push(limiter.acquire(&a).await.unwrap());
        }
        let begun = tokio::time::Instant::now();
        let warm = limiter.acquire_warm(&a).await.expect("never behind the threads' pushes");
        assert_eq!(begun.elapsed(), Duration::ZERO);
        assert_eq!(limiter.available(&a), 0);
        held.pop();
        assert_eq!(limiter.available(&a), 1, "no thread's permit taken");

        // One at a time: the second waits for its slot, within the wait.
        let late = limiter.acquire_warm(&a).await.err().expect("one at a time");
        assert_eq!(begun.elapsed(), Duration::from_secs(5));
        assert!(is_push_limiter_wait(&late.message) && late.message.contains("(1 at once already)"), "{late}");
        let (second, ()) = tokio::join!(limiter.acquire_warm(&a), async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            warm.settle(None);
        });

        // Its failure on the way trips the breaker for the threads' too, and
        // theirs refuses it.
        second.expect("its slot freed").settle(Some(&transient("connect timeout 350ms")));
        assert_eq!(limiter.acquire(&a).await.err().unwrap().code.as_deref(), Some("circuit_open"));
        let begun = tokio::time::Instant::now();
        let refused = limiter.acquire_warm(&a).await.err().expect("the breaker is open");
        assert!(refused.message.starts_with(PUSH_BREAKER_SAID) && begun.elapsed().is_zero(), "{refused}");
        tokio::time::advance(Duration::from_secs(30)).await;
        let probe = limiter.acquire_warm(&a).await.unwrap();
        assert!(probe.is_probe(), "the one push trying the way again");
        assert!(limiter.acquire(&a).await.is_err(), "one alone, of either kind");
        probe.settle(None);
        assert!(!limiter.acquire(&a).await.unwrap().is_probe(), "closed again by it");
    }

    /// [`PushLimiter::try_acquire`] never waits: a permit free now is had,
    /// none is refused at once in words that pass, and the breaker is
    /// minded as by any push.
    #[tokio::test(start_paused = true)]
    async fn a_push_that_never_waits_has_a_free_turn_or_is_refused_at_once() {
        let limiter = PushLimiter::new(2).with_breaker(1, Duration::from_secs(30));
        let a = provider_id(1);
        let (one, two) = (limiter.try_acquire(&a).unwrap(), limiter.try_acquire(&a).unwrap());
        assert!(!one.is_probe() && limiter.available(&a) == 0);
        let begun = tokio::time::Instant::now();
        let none = limiter.try_acquire(&a).err().expect("both held");
        assert_eq!((none.kind, none.code.as_deref(), none.transient), (EnsureErrorKind::Transport, Some("timeout"), true), "{none}");
        assert!(none.message.starts_with(PUSH_NO_TURN) && none.message.contains("(2 at once already)") && is_push_limiter_wait(&format!("not sent: {none}")), "{none}");
        assert!(crate::runner::sandbox_says_transient(&none.message.to_lowercase()), "{none}");
        assert_eq!(begun.elapsed(), Duration::ZERO, "never waited");
        drop(two);

        one.settle(Some(&transient("connect timeout 350ms")));
        let open = limiter.try_acquire(&a).err().expect("tripped");
        assert!(open.message.starts_with(PUSH_BREAKER_SAID) && is_push_limiter_wait(&open.message), "{open}");
        assert_eq!(limiter.available(&a), 2, "no permit kept by what was refused");
        tokio::time::advance(Duration::from_secs(30)).await;
        let probe = limiter.try_acquire(&a).unwrap();
        assert!(probe.is_probe());
        assert!(limiter.try_acquire(&a).err().expect("one alone tries the way again").message.starts_with(PUSH_BREAKER_SAID));
        probe.settle(None);
        assert!(!limiter.try_acquire(&a).unwrap().is_probe(), "closed");
        assert!(!is_push_limiter_wait("network: connect timeout 350ms"));
    }

    /// A push waits its turn [`PUSH_PERMIT_WAIT`] at most, then fails on
    /// the way (`timeout`); those waiting fail at once the moment the
    /// breaker trips, never after their wait.
    #[tokio::test(start_paused = true)]
    async fn a_push_waits_its_turn_within_bounds_and_is_woken_when_the_breaker_trips() {
        assert_eq!((PUSH_BREAKER_THRESHOLD, PUSH_BREAKER_COOLDOWN, PUSH_PERMIT_WAIT), (3, Duration::from_secs(30), Duration::from_secs(180)));
        // By default, less than the wait a turn gives its sandbox to be made
        // ready: only the wait for its turn, not the send after it.
        assert!(PUSH_PERMIT_WAIT < Duration::from_millis(crate::config::Config::at("/nonexistent").sandbox_wake_ms), "by default a push's wait for its turn ends before its thread's wait for the sandbox");
        let limiter = PushLimiter::new(1).with_breaker(1, Duration::from_secs(30)).with_permit_wait(Duration::from_secs(5));
        let a = provider_id(1);
        let held = limiter.acquire(&a).await.unwrap();
        let begun = tokio::time::Instant::now();
        let late = limiter.acquire(&a).await.err().expect("no turn within its wait");
        assert_eq!((late.kind, late.code.as_deref(), late.transient), (EnsureErrorKind::Transport, Some("timeout"), true), "{late}");
        assert!((Duration::from_secs(5)..Duration::from_secs(6)).contains(&begun.elapsed()), "{:?}", begun.elapsed());
        assert!(late.message.contains("within 5 s") && late.message.starts_with(PUSH_NO_TURN), "{late}");

        limiter.set_permit_wait(Duration::from_secs(3600));
        let begun = tokio::time::Instant::now();
        let (waited, ()) = tokio::join!(limiter.acquire(&a), async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            held.settle(Some(&transient("connect timeout 350ms")));
        });
        let waited = waited.err().expect("woken by the trip");
        assert_eq!(waited.code.as_deref(), Some("circuit_open"), "{waited}");
        assert!(waited.message.contains("connect timeout 350ms") && waited.message.starts_with(PUSH_BREAKER_SAID), "{waited}");
        assert!(begun.elapsed() < Duration::from_secs(1), "at once, never after its wait");
        assert_eq!(limiter.available(&a), 1);
    }

    /// #itm_01MAER5D4ZNHG3211Q43J1M577: as a release rolls out, one more
    /// sandbox's push into a provider whose pushes at once each take longer
    /// than a minute (put in, one after another) waits its turn by default
    /// and gets it, never failing at 60 s; past [`PUSH_PERMIT_WAIT`] it
    /// says so in words a turn reads as passing.
    #[tokio::test(start_paused = true)]
    async fn a_push_queued_behind_a_rollout_waits_past_a_minute_for_its_turn() {
        let limiter = PushLimiter::default();
        let a = provider_id(1);
        let mut held = Vec::new();
        for _ in 0..MAX_CONCURRENT_PUSHES_PER_PROVIDER {
            held.push(limiter.acquire(&a).await.unwrap());
        }
        let begun = tokio::time::Instant::now();
        let (next, ()) = tokio::join!(limiter.acquire(&a), async {
            tokio::time::sleep(Duration::from_secs(90)).await;
            held.pop().expect("one of them").settle(None);
        });
        let next = next.expect("its turn came within its wait");
        assert!((Duration::from_secs(90)..Duration::from_secs(91)).contains(&begun.elapsed()), "{:?}", begun.elapsed());
        held.push(next);
        let begun = tokio::time::Instant::now();
        let late = limiter.acquire(&a).await.err().expect("none freed within its wait");
        assert!((PUSH_PERMIT_WAIT..PUSH_PERMIT_WAIT + Duration::from_secs(1)).contains(&begun.elapsed()), "{:?}", begun.elapsed());
        assert_eq!((late.kind, late.code.as_deref(), late.transient), (EnsureErrorKind::Transport, Some("timeout"), true), "{late}");
        assert!(late.message.contains(&format!("within 180 s ({MAX_CONCURRENT_PUSHES_PER_PROVIDER} at once already)")), "{late}");
        assert!(crate::runner::sandbox_says_transient(&late.message.to_lowercase()), "a turn waits it out: {late}");
        drop(held);
        assert_eq!(limiter.available(&a), MAX_CONCURRENT_PUSHES_PER_PROVIDER);
    }

    /// Whether a push may replace what is there is asked once every part is
    /// sent, before anything is put in place: withheld, the program there
    /// stays as it was, the hub's own is not tried in its place, and the
    /// provider's breaker counts nothing against it.
    #[tokio::test]
    async fn a_push_withheld_leaves_what_is_there_as_it_was() {
        let dir = scratch("withheld");
        let (data, bin, home) = (dir.join("hub"), dir.join("pill-node-src"), dir.join("home"));
        fake_node(&bin, true, 4_000);
        let there = home.join("bin/pill-node");
        std::fs::create_dir_all(there.parent().unwrap()).unwrap();
        std::fs::write(&there, "the older one").unwrap();
        let exec = Local { home: home.clone(), path: None };
        let limiter = PushLimiter::new(1).with_breaker(1, Duration::from_secs(30));
        let a = provider_id(1);
        for may in [false, true] {
            let parts_then = AtomicUsize::new(0);
            let asked = || -> futures_util::future::BoxFuture<'_, bool> {
                // What the one withheld before it sent is let go by the next.
                let sends = left_in_bin(&home, ".pill-node.parts.");
                assert_eq!(sends.len(), 1, "{sends:?}");
                parts_then.fetch_add(std::fs::read_dir(home.join("bin").join(&sends[0])).unwrap().count(), Ordering::SeqCst);
                Box::pin(async move { may })
            };
            let how = Push { turn: PushTurn::Now, may_replace: Some(&asked) };
            let hubs_own = Some(|_: Arch| async { Err::<PathBuf, _>("never asked".to_owned()) });
            let pushed = push_or_fall_back(&exec, Some((&limiter, &a)), how, &data, NO_WAIT, |_| async { Ok(bin.clone()) }, hubs_own).await;
            assert_eq!(parts_then.load(Ordering::SeqCst), 1, "asked once, its one part sent");
            if may {
                assert!(pushed.is_ok(), "{pushed:?}");
                assert_eq!(std::fs::read(&there).unwrap(), std::fs::read(&bin).unwrap());
            } else {
                assert_eq!(pushed.unwrap_err().kind, EnsureErrorKind::Withheld);
                assert_eq!(std::fs::read_to_string(&there).unwrap(), "the older one");
            }
            assert!(!limiter.try_acquire(&a).expect("its permit back, its breaker closed").is_probe());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Through [`push`]: pushes into a provider that keep failing on the
    /// way trip its breaker, and the next fails at once without asking the
    /// sandbox anything.
    #[tokio::test]
    async fn pushes_that_keep_failing_on_the_way_stop_asking_the_sandbox() {
        struct Down(AtomicUsize);
        impl Exec for Down {
            async fn run(&self, _: &str, _: &[&str], _: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok((Some(1), "{\"error\":{\"code\":\"network\",\"message\":\"connect timeout 350ms\"}}\n".into(), String::new()))
            }
        }
        let dir = scratch("breaker-push");
        let data = dir.join("hub");
        let limiter = PushLimiter::new(4);
        let a = provider_id(1);
        let down = Down(AtomicUsize::new(0));
        for _ in 0..PUSH_BREAKER_THRESHOLD {
            let why = push(&down, Some((&limiter, &a)), &data, NO_WAIT, |_| async { Err("never asked".to_owned()) }).await.unwrap_err();
            assert_eq!(why.code.as_deref(), Some("network"), "{why}");
        }
        assert_eq!(down.0.load(Ordering::SeqCst), PUSH_BREAKER_THRESHOLD * 3, "each tried three times");
        let why = push(&down, Some((&limiter, &a)), &data, NO_WAIT, |_| async { Err("never asked".to_owned()) }).await.unwrap_err();
        assert_eq!((why.kind, why.code.as_deref(), why.transient), (EnsureErrorKind::Transport, Some("circuit_open"), true), "{why}");
        assert!(why.message.contains("connect timeout 350ms"), "{why}");
        assert_eq!(down.0.load(Ordering::SeqCst), PUSH_BREAKER_THRESHOLD * 3, "the sandbox never asked");
        assert_eq!(limiter.available(&a), 4);
        // Unbounded (an Agent-Managed node over SSH): no breaker.
        assert_eq!(push(&down, None, &data, NO_WAIT, |_| async { Err("never asked".to_owned()) }).await.unwrap_err().code.as_deref(), Some("network"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ends `permit` the given way: dropped unsettled, or settled so.
    fn end(permit: PushPermit, how: Option<&EnsureError>) {
        match how {
            Some(error) => permit.settle(Some(error)),
            None => drop(permit),
        }
    }

    /// A push that began trying the way again before the breaker last
    /// closed (another push got through meanwhile) is one like any other
    /// once it ends: its failure on the way is counted, never trips a
    /// breaker closed since at once.
    #[tokio::test(start_paused = true)]
    async fn a_push_trying_the_way_again_from_before_the_breaker_closed_counts_as_any_other() {
        let limiter = PushLimiter::new(4).with_breaker(2, Duration::from_secs(30));
        let a = provider_id(1);
        let begun_before = limiter.acquire(&a).await.unwrap();
        for _ in 0..2 {
            limiter.acquire(&a).await.unwrap().settle(Some(&transient("down")));
        }
        assert!(limiter.acquire(&a).await.is_err(), "tripped");
        tokio::time::advance(Duration::from_secs(30)).await;
        let probe = limiter.acquire(&a).await.unwrap();
        assert!(probe.is_probe());
        // The one begun before the trip gets through: closed.
        begun_before.settle(None);
        // The one that tried the way again fails on it, after.
        probe.settle(Some(&transient("down late")));
        let next = limiter.acquire(&a).await.expect("one failure in a row of two: never tripped at once");
        assert!(!next.is_probe());
        // Counted like any other: a second in a row trips it.
        next.settle(Some(&transient("down again")));
        assert!(limiter.acquire(&a).await.err().unwrap().message.contains("paused for 30 s"));
    }

    /// A push that began trying the way again before the breaker closed and
    /// tripped again never lets go of the mark of the one trying the way
    /// again since, however it ends; one failing on the way is counted as
    /// any other (here a trip again), and never leaves it stuck.
    #[tokio::test(start_paused = true)]
    async fn a_push_trying_the_way_again_from_before_never_lets_go_of_the_ones_since() {
        let unauthorized = EnsureError::transport(Some("unauthorized".into()), false, "the key was refused".into());
        let nothing = EnsureError::unavailable("this hub has no pill-node to send".into());
        let down = transient("down late");
        for how in [None, Some(&unauthorized), Some(&nothing), Some(&down)] {
            let limiter = PushLimiter::new(4).with_breaker(2, Duration::from_secs(30));
            let a = provider_id(1);
            let begun_before = limiter.acquire(&a).await.unwrap();
            for _ in 0..2 {
                limiter.acquire(&a).await.unwrap().settle(Some(&transient("down")));
            }
            tokio::time::advance(Duration::from_secs(30)).await;
            let stale = limiter.acquire(&a).await.unwrap();
            assert!(stale.is_probe());
            begun_before.settle(None);
            for _ in 0..2 {
                limiter.acquire(&a).await.unwrap().settle(Some(&transient("down")));
            }
            assert!(limiter.acquire(&a).await.is_err(), "tripped again");
            tokio::time::advance(Duration::from_secs(30)).await;
            let probe = limiter.acquire(&a).await.unwrap();
            assert!(probe.is_probe(), "{how:?}");
            end(stale, how);
            let after = limiter.acquire(&a).await.err().unwrap_or_else(|| panic!("{how:?}: still refused"));
            if how.is_some_and(EnsureError::retryable) {
                assert!(after.message.contains("paused for 30 s"), "{how:?}: counted, at its threshold: {after}");
                // The one trying then is of an epoch before: dropped, it
                // never leaves the breaker stuck once its pause ends.
                drop(probe);
                tokio::time::advance(Duration::from_secs(30)).await;
                let again = limiter.acquire(&a).await.unwrap();
                assert!(again.is_probe(), "{how:?}");
                again.settle(None);
            } else {
                assert!(after.message.contains("trying the way again"), "{how:?}: the mark of the one since kept: {after}");
                probe.settle(None);
            }
            assert!(!limiter.acquire(&a).await.unwrap().is_probe(), "{how:?}: closed");
        }
    }

    /// A push begun before a trip that trips it again while one push tries
    /// the way again begins a new pause: once it ends, a new push tries the
    /// way again (the one before never leaves the breaker stuck), and the
    /// one before, however it ends, never lets go of its mark.
    #[tokio::test(start_paused = true)]
    async fn tripped_again_while_a_push_tries_the_way_again_is_never_stuck() {
        let unauthorized = EnsureError::transport(Some("unauthorized".into()), false, "the key was refused".into());
        for how in [None, Some(&unauthorized)] {
            let limiter = PushLimiter::new(4).with_breaker(2, Duration::from_secs(30));
            let a = provider_id(1);
            let begun_before = limiter.acquire(&a).await.unwrap();
            for _ in 0..2 {
                limiter.acquire(&a).await.unwrap().settle(Some(&transient("down")));
            }
            tokio::time::advance(Duration::from_secs(30)).await;
            let in_flight = limiter.acquire(&a).await.unwrap();
            assert!(in_flight.is_probe());
            begun_before.settle(Some(&transient("down from before")));
            let open = limiter.acquire(&a).await.err().unwrap();
            assert!(open.message.contains("paused for 30 s") && open.message.contains("down from before"), "{open}");
            tokio::time::advance(Duration::from_secs(30)).await;
            let probe = limiter.acquire(&a).await.expect("a new pause ended: a new push tries the way again");
            assert!(probe.is_probe());
            end(in_flight, how);
            assert!(limiter.acquire(&a).await.err().unwrap().message.contains("trying the way again"), "{how:?}");
            probe.settle(None);
            assert!(!limiter.acquire(&a).await.unwrap().is_probe(), "closed");
        }
    }

    /// A push waiting its turn woken by a trip that the breaker is closed
    /// again from before it wakes waits on for its turn, within the wait it
    /// began with, never refused as if it were still tripped.
    #[tokio::test(start_paused = true)]
    async fn a_push_woken_by_a_trip_already_closed_again_waits_on_within_its_wait() {
        let limiter = PushLimiter::new(1).with_breaker(1, Duration::from_secs(30)).with_permit_wait(Duration::from_secs(5));
        let a = provider_id(1);
        let trip_then_close = || {
            let lane = limiter.lane(&a);
            lane.breaker().trip(tokio::time::Instant::now() + Duration::from_secs(30));
            lane.tripped.notify_waiters();
            lane.breaker().reset();
        };

        // Its turn comes after: it has it.
        let held = limiter.acquire(&a).await.unwrap();
        let begun = tokio::time::Instant::now();
        let (waited, ()) = tokio::join!(limiter.acquire(&a), async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            trip_then_close();
            tokio::time::sleep(Duration::from_secs(1)).await;
            drop(held);
        });
        let waited = waited.expect("woken, closed again: waited on for its turn");
        assert!(!waited.is_probe());
        assert!((Duration::from_secs(2)..Duration::from_secs(3)).contains(&begun.elapsed()), "{:?}", begun.elapsed());

        // Its turn never comes: refused at the end of the wait it began
        // with, not one begun again when it woke.
        let begun = tokio::time::Instant::now();
        let (late, ()) = tokio::join!(limiter.acquire(&a), async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            trip_then_close();
        });
        let late = late.err().expect("no turn within its wait");
        assert_eq!(late.code.as_deref(), Some("timeout"), "{late}");
        assert!((Duration::from_secs(5)..Duration::from_secs(6)).contains(&begun.elapsed()), "{:?}", begun.elapsed());
        drop(waited);
        assert_eq!(limiter.available(&a), 1);
    }

    /// `tools_only`, with `cat` one that notes each file it is asked for
    /// (in `cat.log`) before it reads it.
    fn tools_noting_cat(dir: &Path, names: &[&str]) -> (PathBuf, PathBuf) {
        assert!(!names.contains(&"cat"));
        let tools = tools_only(dir, names);
        let path = std::env::var_os("PATH").unwrap_or_default();
        let cat = std::env::split_paths(&path).map(|d| d.join("cat")).find(|p| p.is_file()).unwrap();
        let log = dir.join("cat.log");
        std::fs::write(tools.join("cat"), format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n", log.display(), cat.display())).unwrap();
        set_mode(&tools.join("cat"), 0o755).unwrap();
        (tools, log)
    }

    /// Compressed or not, each part is read once, into the program's own
    /// file, which is what is checked (by its SHA-256, else its size): one
    /// not compressed that differs is refused (3), and let go with its parts.
    #[tokio::test]
    async fn finish_reads_each_part_once_and_checks_what_it_wrote() {
        if !tools_present(&["base64", "gzip", "sha256sum", "wc"]) {
            eprintln!("skipped: this machine has no base64, gzip, sha256sum or wc");
            return;
        }
        let dir = scratch("raw-once");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        let body = fake_node(&bin, true, 20_000);
        let common = ["sh", "base64", "gzip", "mkdir", "rm", "mv", "chmod", "printf"];
        for (sha, gzip) in [(true, false), (false, false), (true, true), (false, true)] {
            let mut names = common.to_vec();
            names.push(if sha { "sha256sum" } else { "wc" });
            let case = dir.join(format!("sha-{sha}-gz-{gzip}"));
            let (tools, log) = tools_noting_cat(&case, &names);
            let home = case.join("sandbox");
            let local = Local { home: home.clone(), path: Some(tools) };
            let made = payload(&data, &bin, gzip).unwrap();
            let count = made.gz_len.div_ceil(7_000);
            upload(&local, &made, 7_000, NO_WAIT).await.unwrap_or_else(|why| panic!("sha {sha}, gzip {gzip}: {why}"));
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
            let read = std::fs::read_to_string(&log).unwrap();
            for part in 0..count {
                let times = read.lines().filter(|l| l.contains(".pill-node.parts.") && l.ends_with(&format!("/{part}"))).count();
                assert_eq!(times, 1, "sha {sha}, gzip {gzip}, part {part}: {read}");
            }

            // What it wrote differs from what was said (its SHA-256, else
            // its size, as the sandbox checks): refused, let go.
            if gzip {
                continue;
            }
            // Not noted as the one in place: that is never refused.
            std::fs::remove_file(home.join("bin/.pill-node.sent")).unwrap();
            for (n, chunk) in sent(&made).chunks(7_000).enumerate() {
                let (code, _, err) = local.run(STAGE_PART, &[&n.to_string()], Some(base64_lines(chunk)), STEP_WITHIN).await.unwrap();
                assert_eq!(code, Some(0), "{err}");
            }
            let (want, size) = if sha { ("0".repeat(64), made.gz_len.to_string()) } else { (made.sha256.clone(), "7".to_owned()) };
            let (code, _, err) = local.run(FINISH, &[&want, "raw", &size, &count.to_string()], None, STEP_WITHIN).await.unwrap();
            assert_eq!(code, Some(3), "sha {sha}: {err}");
            assert!(err.contains("did not arrive whole") && err.contains(if sha { "SHA-256 differs" } else { "bytes of 7" }), "{err}");
            assert!(!home.join("bin/.pill-node.tmp").exists() && !home.join("bin/.pill-node.parts").exists() && !home.join("bin/.pill-node.stage").exists(), "let go");
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "the one before kept");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Compressed, what is unpacked is checked against the program itself,
    /// before it is ever run: parts spoilt on the way are refused as not
    /// whole (3), and the hub's copy kept; a copy that arrived as it was
    /// sent and unpacks to another program is refused as the hub's own (4),
    /// and let go. By its size alone where there is no `sha256sum`; never
    /// taken where the program's own SHA-256 is not said.
    #[tokio::test]
    async fn finish_checks_the_program_a_compressed_one_unpacks_to() {
        if !tools_present(&["base64", "gzip", "sha256sum", "wc"]) {
            eprintln!("skipped: this machine has no base64, gzip, sha256sum or wc");
            return;
        }
        let dir = scratch("unpacks-to");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        fake_node(&bin, true, 20_000);
        // Another program, that would say it ran.
        let (other, ran) = (dir.join("other"), dir.join("ran"));
        std::fs::write(&other, format!("#!/bin/sh\n: > '{}'\necho 'pill-node 9.9.9'\n", ran.display())).unwrap();
        for sha in [true, false] {
            let case = dir.join(format!("sha-{sha}"));
            let mut names = vec!["sh", "base64", "gzip", "mkdir", "rm", "mv", "chmod", "cat", "printf", "wc"];
            if sha {
                names.push("sha256sum");
            }
            let home = case.join("sandbox");
            let local = Local { home: home.clone(), path: Some(tools_only(&case, &names)) };
            let left = || std::fs::read_dir(home.join("bin")).unwrap().count();
            let made = payload(&data, &bin, true).unwrap();
            let theirs = payload(&data, &other, true).unwrap();

            // The copy kept for the program is another's: whole as sent.
            let copy = case.join("copy.gz");
            std::fs::copy(&theirs.gz_path, &copy).unwrap();
            let swapped = Payload { gz_path: copy.clone(), bin_sha256: made.bin_sha256.clone(), bin_len: made.bin_len, ..theirs.clone() };
            let why = upload(&local, &swapped, 7_000, NO_WAIT).await.unwrap_err();
            assert!(why.message.contains("does not unpack to the program it should"), "sha {sha}: {why}");
            assert_eq!((why.kind, left()), (EnsureErrorKind::Guest, 0), "sha {sha}: nothing put in place, nor left");
            assert!(!copy.exists(), "sha {sha}: made again next time");

            // The program's own said, but not what was sent: spoilt on the way.
            std::fs::copy(&theirs.gz_path, &copy).unwrap();
            let (code, _, err) = local.run(STAGE_PART, &["0"], Some(base64_lines(&sent(&theirs))), STEP_WITHIN).await.unwrap();
            assert_eq!(code, Some(0), "{err}");
            let (size, bin_len) = (made.gz_len.to_string(), made.bin_len.to_string());
            let (code, _, err) = local.run(FINISH, &[&made.sha256, "gz", &size, "1", &made.bin_sha256, &bin_len], None, STEP_WITHIN).await.unwrap();
            assert_eq!(code, Some(3), "sha {sha}: {err}");
            assert!(err.contains("did not arrive whole"), "sha {sha}: {err}");

            // Neither said: refused, whole as it is.
            let (code, _, err) = local.run(STAGE_PART, &["0"], Some(base64_lines(&sent(&made))), STEP_WITHIN).await.unwrap();
            assert_eq!(code, Some(0), "{err}");
            let (code, _, err) = local.run(FINISH, &[&made.sha256, "gz", &size, "1"], None, STEP_WITHIN).await.unwrap();
            assert_eq!(code, Some(4), "sha {sha}: {err}");
            assert_eq!(left(), 0, "sha {sha}");
            assert!(!ran.exists(), "sha {sha}: never run");
            upload(&local, &made, 7_000, NO_WAIT).await.unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sandbox whose parts end out of order: each takes the longer the
    /// sooner it was sent, and part `fails` is refused (as the sandbox's own
    /// or on the way). Notes how many ran at once, and what ended.
    struct Shuffled {
        fails: Option<(u64, bool)>,
        at_once: AtomicUsize,
        most: AtomicUsize,
        begun: Mutex<Vec<u64>>,
        ended: Mutex<Vec<u64>>,
        others: Mutex<Vec<&'static str>>,
        parts: Mutex<std::collections::BTreeMap<u64, Vec<u8>>>,
    }

    impl Shuffled {
        fn new(fails: Option<(u64, bool)>) -> Shuffled {
            Shuffled { fails, at_once: AtomicUsize::new(0), most: AtomicUsize::new(0), begun: Mutex::default(), ended: Mutex::default(), others: Mutex::default(), parts: Mutex::default() }
        }
    }

    impl Exec for Shuffled {
        async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
            use base64::Engine;
            if script != STAGE_PART {
                self.others.lock().unwrap().push(if script == FINISH { "finish" } else { "clean" });
                return Ok((Some(0), String::new(), String::new()));
            }
            let at: u64 = args[0].parse().unwrap();
            self.begun.lock().unwrap().push(at);
            self.most.fetch_max(self.at_once.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            let fails = self.fails.filter(|(n, _)| *n == at);
            tokio::time::sleep(Duration::from_millis(if fails.is_some() { 1 } else { 1_000 - at * 10 })).await;
            self.at_once.fetch_sub(1, Ordering::SeqCst);
            if let Some((_, on_the_way)) = fails {
                let out = if on_the_way { "{\"error\":{\"code\":\"network\",\"message\":\"reset\"}}" } else { "" };
                return Ok((Some(1), out.into(), "No space left on device".into()));
            }
            let text: Vec<u8> = stdin.unwrap().into_iter().filter(|b| *b != b'\n').collect();
            self.parts.lock().unwrap().insert(at, base64::engine::general_purpose::STANDARD.decode(text).unwrap());
            self.ended.lock().unwrap().push(at);
            Ok((Some(0), String::new(), String::new()))
        }
    }

    /// The first part is there before any other is sent; the rest go
    /// several at once, no more than they may, and in whatever order they
    /// arrive are the program's. The first that fails ends the others on
    /// their way and sends no more: never put in place, and its parts let go
    /// (one last script), unless the way there is what failed.
    #[tokio::test(start_paused = true)]
    async fn parts_go_several_at_once_after_the_first_and_one_that_fails_ends_them() {
        let dir = scratch("at-once");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        let body = fake_node(&bin, true, 40_000);
        let made = payload(&data, &bin, false).unwrap();
        let parts = body.len().div_ceil(1_000);

        let whole = Shuffled::new(None);
        upload(&whole, &made, 1_000, NO_WAIT).await.unwrap();
        assert_eq!(whole.most.load(Ordering::SeqCst), UPLOAD_CONCURRENCY);
        assert_eq!(whole.ended.lock().unwrap()[0], 0, "the first alone");
        assert!(!whole.ended.lock().unwrap().is_sorted(), "the rest as they come");
        assert_eq!(whole.parts.lock().unwrap().len(), parts);
        assert_eq!(whole.parts.lock().unwrap().values().flatten().copied().collect::<Vec<_>>(), body);
        assert_eq!(*whole.others.lock().unwrap(), ["finish"]);

        for on_the_way in [false, true] {
            let fails = Shuffled::new(Some((3, on_the_way)));
            let why = upload(&fails, &made, 1_000, NO_WAIT).await.unwrap_err();
            assert!(why.message.contains(&format!("part 4 of {parts} could not be sent")), "{why}");
            assert_eq!(why.kind, if on_the_way { EnsureErrorKind::Transport } else { EnsureErrorKind::Guest });
            assert_eq!(*fails.ended.lock().unwrap(), [0], "those on their way ended with it");
            assert!(fails.begun.lock().unwrap().iter().all(|at| *at <= UPLOAD_CONCURRENCY as u64), "no more sent");
            assert_eq!(*fails.others.lock().unwrap(), if on_the_way { vec![] } else { vec!["clean"] });
        }

        // One at a time, as over SSH.
        let one = Shuffled::new(None);
        let file = tokio::fs::File::open(&made.gz_path).await.unwrap();
        upload_from(&one, &made, file, 10_000, alone(1), NO_WAIT, None).await.unwrap();
        assert_eq!(one.most.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where `wc` says no size (it fails, says nothing, or says other than
    /// a number), `FINISH` still puts the program in place and answers 0 in
    /// every POSIX `sh` here (`dash` never ends on it), notes nothing, and
    /// run again never takes the program for the one it put (nor an empty
    /// note for its own).
    #[tokio::test]
    async fn finish_where_wc_says_no_size_still_puts_it_in_place_and_notes_nothing() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("wc-says-nothing");
        let data = dir.join("hub");
        let bin = dir.join("pill-node-src");
        let body = fake_node(&bin, true, 20_000);
        // Found on this machine's `PATH`: each is run with the stand-in's.
        let path = std::env::var_os("PATH").unwrap_or_default();
        let named: [(&str, &[&str]); 3] = [("sh", &[]), ("dash", &[]), ("bash", &["--posix"])];
        let shells: Vec<(PathBuf, &[&str])> = named
            .into_iter()
            .filter_map(|(name, args)| std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()).map(|found| (found, args)))
            .collect();
        for (n, wc) in ["#!/bin/sh\nexit 1\n", "#!/bin/sh\nexit 0\n", "#!/bin/sh\necho 'x 12'\n", "#!/bin/sh\necho nope\n"].iter().enumerate() {
            for shell in &shells {
                for gzip in [true, false] {
                    let (program, args) = shell;
                    let name = program.file_name().unwrap().to_string_lossy();
                    let case = dir.join(format!("wc{n}-{name}-{gzip}"));
                    let tools = tools_only(&case, &["base64", "gzip", "sha256sum", "mkdir", "rm", "mv", "chmod", "cat", "printf"]);
                    std::fs::write(tools.join("wc"), wc).unwrap();
                    set_mode(&tools.join("wc"), 0o755).unwrap();
                    let home = case.join("sandbox");
                    let local = Local { home: home.clone(), path: Some(tools.clone()) };
                    let made = payload(&data, &bin, gzip).unwrap();
                    let bytes = sent(&made);
                    let chunks: Vec<&[u8]> = bytes.chunks(7_000).collect();
                    for (i, chunk) in chunks.iter().enumerate() {
                        let (code, _, err) = local.run(STAGE_PART, &[&i.to_string()], Some(base64_lines(chunk)), STEP_WITHIN).await.unwrap();
                        assert_eq!(code, Some(0), "{err}");
                    }
                    let finish = || {
                        let out = std::process::Command::new(program)
                            .args(*args)
                            .arg("-c")
                            .arg(FINISH)
                            .arg("pill")
                            .args([made.sha256.as_str(), made.kind, &made.gz_len.to_string(), &chunks.len().to_string(), &made.bin_sha256, &made.bin_len.to_string()])
                            .env("PATH", &tools)
                            .env("PILL_SANDBOX_HOME", &home)
                            .env("PILL_SANDBOX_NO_LINK", "1")
                            .output()
                            .unwrap();
                        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
                    };
                    let label = format!("wc {n}, {name} {args:?}, gzip {gzip}");
                    let (code, err) = finish();
                    assert_eq!(code, Some(0), "{label}: {err}");
                    assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "{label}");
                    assert!(!home.join("bin/.pill-node.sent").exists(), "{label}: nothing noted");
                    assert!(!home.join("bin/.pill-node.parts").exists(), "{label}");
                    // Run again: never taken for the one it put.
                    let (code, err) = finish();
                    assert_eq!(code, Some(3), "{label}: {err}");
                    assert!(err.contains("part 1 of"), "{label}: {err}");
                    // An empty note is never taken for its own.
                    std::fs::write(home.join("bin/.pill-node.sent"), b"").unwrap();
                    let (code, err) = finish();
                    assert_eq!(code, Some(3), "{label}: an empty note: {err}");
                    assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "{label}: left as it is");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A newer release's `pill-node` that cannot be had for the sandbox's
    /// machine, or that does not run there (`FINISH`'s 5), gives way to
    /// the hub's own under the one push; one that runs is put in as it
    /// is. Never where falling back is not allowed, never for a failure on
    /// the way, and where the hub's own fails too, both are said.
    #[tokio::test]
    async fn a_newer_release_that_cannot_be_had_or_does_not_run_gives_way_to_the_hubs_own() {
        if !tools_present(&["base64", "gzip", "sha256sum", "uname"]) {
            eprintln!("skipped: this machine has no base64, gzip, sha256sum or uname");
            return;
        }
        let dir = scratch("fall-back");
        let data = dir.join("hub");
        let (newer, broken, own) = (dir.join("newer"), dir.join("broken"), dir.join("own"));
        let newer_bytes = fake_node(&newer, true, 2_000);
        fake_node(&broken, false, 2_500);
        let own_bytes = fake_node(&own, true, 3_000);
        let hubs_own = || {
            let own = own.clone();
            Some(move |_: Arch| async move { Ok::<_, String>(own) })
        };
        let none: Option<NoFallBack> = None;
        let put = |home: &Path| std::fs::read(home.join("bin/pill-node")).unwrap();

        // Not had for its machine: the hub's own, and why.
        let home = dir.join("not-had");
        let exec = Local { home: home.clone(), path: None };
        let (_, _, why) = push_or_fall_back(&exec, None, PushTurn::Wait.into(), &data, NO_WAIT, |arch| async move { Err::<PathBuf, _>(format!("release v9.9.9 has no Linux programs for {arch}")) }, hubs_own()).await.unwrap();
        let why = why.expect("fell back");
        assert_eq!(why.kind, EnsureErrorKind::BinaryUnavailable, "{why}");
        assert_eq!(put(&home), own_bytes);

        // Had, but it does not run there (5): the hub's own.
        let home = dir.join("does-not-run");
        let exec = Local { home: home.clone(), path: None };
        let b = broken.clone();
        let (_, _, why) = push_or_fall_back(&exec, None, PushTurn::Wait.into(), &data, NO_WAIT, move |_| async move { Ok::<_, String>(b) }, hubs_own()).await.unwrap();
        let why = why.expect("fell back");
        assert_eq!(why.kind, EnsureErrorKind::Guest, "{why}");
        assert!(why.message.contains("does not run here"), "{why}");
        assert_eq!(put(&home), own_bytes, "the hub's own put in its place");

        // One that runs: put in, nothing fallen back on.
        let home = dir.join("runs");
        let exec = Local { home: home.clone(), path: None };
        let n = newer.clone();
        let (_, _, why) = push_or_fall_back(&exec, None, PushTurn::Wait.into(), &data, NO_WAIT, move |_| async move { Ok::<_, String>(n) }, hubs_own()).await.unwrap();
        assert!(why.is_none());
        assert_eq!(put(&home), newer_bytes);

        // Not allowed to fall back (a warm base is of one release): said.
        let home = dir.join("not-allowed");
        let exec = Local { home: home.clone(), path: None };
        let b = broken.clone();
        let why = push_or_fall_back(&exec, None, PushTurn::Wait.into(), &data, NO_WAIT, move |_| async move { Ok::<_, String>(b) }, none).await.unwrap_err();
        assert_eq!(why.kind, EnsureErrorKind::Guest, "{why}");
        assert!(!home.join("bin/pill-node").exists(), "nothing put in");

        // The hub's own fails too: both said.
        let home = dir.join("neither");
        let exec = Local { home: home.clone(), path: None };
        let (b, b2) = (broken.clone(), broken.clone());
        let why = push_or_fall_back(&exec, None, PushTurn::Wait.into(), &data, NO_WAIT, move |_| async move { Ok::<_, String>(b) }, Some(move |_: Arch| async move { Ok::<_, String>(b2) })).await.unwrap_err();
        assert!(why.message.contains("nor could the hub's own"), "{why}");

        // A failure on the way (unreached, cut by a signal, or stopped past
        // its time): never fallen back on, said as it is.
        struct Cut(Result<(Option<i32>, String, String), String>);
        impl Exec for Cut {
            async fn run(&self, script: &str, _: &[&str], _: Option<Vec<u8>>, _: Duration) -> Result<(Option<i32>, String, String), String> {
                if script == PROBE {
                    return Ok((Some(0), "os=Linux\narch=x86_64\ngzip=0\nbase64=1\n".into(), String::new()));
                }
                self.0.clone()
            }
        }
        let ended = |code: Option<i32>| Ok((code, String::new(), String::new()));
        let ran_past = Ok((Some(124), String::new(), RAN_PAST.to_owned()));
        for (cut, said) in [
            (Err("connection reset by peer".to_owned()), "connection reset by peer"),
            (ended(Some(143)), "it exited 143"),
            (ended(None), "it was ended by a signal"),
            (ended(Some(124)), "it exited 124"),
            (ran_past, "the command ran past 57 s and was stopped (it exited 124)"),
        ] {
            let n = newer.clone();
            let asked = std::sync::atomic::AtomicBool::new(false);
            let fall_back = |_: Arch| {
                asked.store(true, Ordering::SeqCst);
                async { Err::<PathBuf, String>("the hub's own".into()) }
            };
            let why = push_or_fall_back(&Cut(cut), None, PushTurn::Wait.into(), &data, NO_WAIT, move |_| async move { Ok::<_, String>(n) }, Some(fall_back)).await.unwrap_err();
            assert!(why.is_transport() && why.transient && why.message.ends_with(said), "{why}");
            assert!(!asked.load(Ordering::SeqCst), "never fallen back on for a failure on the way: {said}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A release that could not be had for a machine is not fetched again
    /// for a while, longer each time, for that machine and release alone;
    /// a provider held to the hub's own is, for that release alone, until
    /// its mark ends. A newer release starts afresh.
    #[test]
    fn follow_marks_cool_a_fetch_longer_each_time_and_hold_a_provider_to_the_hubs_own() {
        let marks = FollowMarks::default();
        let (a, b) = (provider_id(1), provider_id(2));
        assert_eq!(marks.fetch_cooling("0.2.0", Arch::X86_64), None);
        assert_eq!(marks.fetch_failed("0.2.0", Arch::X86_64), FETCH_COOLDOWN_FIRST);
        assert!(marks.fetch_cooling("0.2.0", Arch::X86_64).is_some_and(|left| left <= FETCH_COOLDOWN_FIRST));
        assert_eq!(marks.fetch_cooling("0.2.0", Arch::Aarch64), None, "another machine's own");
        assert_eq!(marks.fetch_failed("0.2.0", Arch::X86_64), FETCH_COOLDOWN_FIRST * 2);
        for _ in 0..10 {
            marks.fetch_failed("0.2.0", Arch::X86_64);
        }
        assert_eq!(marks.fetch_failed("0.2.0", Arch::X86_64), FETCH_COOLDOWN_MOST, "bounded");
        marks.fetched("0.2.0", Arch::X86_64);
        assert_eq!(marks.fetch_cooling("0.2.0", Arch::X86_64), None, "had at last");
        marks.fetch_failed("0.2.0", Arch::X86_64);
        assert_eq!(marks.fetch_failed("0.3.0", Arch::X86_64), FETCH_COOLDOWN_FIRST, "a newer release afresh");
        assert_eq!(marks.fetch_cooling("0.2.0", Arch::X86_64), None, "the older one's let go");

        marks.refuse(&a, "0.2.0", None);
        assert!(marks.refused(&a, "0.2.0"));
        assert!(!marks.refused(&b, "0.2.0"), "another provider's own");
        assert!(!marks.refused(&a, "0.3.0"), "a newer release tried afresh");
        marks.refuse(&b, "0.2.0", Some(Instant::now() + Duration::from_secs(60)));
        assert!(marks.refused(&b, "0.2.0"));
        marks.refuse(&b, "0.2.0", Some(Instant::now()));
        assert!(!marks.refused(&b, "0.2.0"), "its time ended");
        marks.refuse(&b, "0.3.0", None);
        assert!(!marks.refused(&a, "0.2.0"), "the older release's marks let go");
        assert_eq!(newer_release("0.1.1"), "0.1.2");
        assert_eq!(newer_release("0.1.1-redpill.23+abc"), "0.1.1-redpill.24");
    }

    /// A sandbox whose plugin unpacks an archive in one call: as `says` has
    /// it, else for real. Each script run is noted, and each archive.
    #[cfg(target_os = "linux")]
    struct Whole {
        local: Local,
        says: Mutex<Vec<Says>>,
        runs: Mutex<Vec<&'static str>>,
        tars: Mutex<Vec<(PathBuf, String)>>,
        /// The answer of the first `FINISH` is lost.
        lost: std::sync::atomic::AtomicBool,
    }

    /// What such a plugin does with an archive.
    #[cfg(target_os = "linux")]
    #[derive(Clone, Copy, Debug)]
    enum Says {
        /// This error, nothing unpacked.
        Error(&'static str),
        /// No answer, its archive unpacked all the same.
        Lost,
        /// That fewer bytes arrived than did.
        Short,
        /// That it is there, though it is not.
        Nothing,
        /// Unpacked, and spoilt.
        Spoilt,
        /// An answer dropped, as it held the provider's secret.
        Leaked,
    }

    #[cfg(target_os = "linux")]
    impl Whole {
        fn new(home: &Path, says: &[Says]) -> Whole {
            Whole { local: Local { home: home.to_path_buf(), path: None }, says: Mutex::new(says.to_vec()), runs: Mutex::default(), tars: Mutex::default(), lost: false.into() }
        }

        fn runs(&self) -> Vec<&'static str> {
            std::mem::take(&mut *self.runs.lock().unwrap())
        }
    }

    #[cfg(target_os = "linux")]
    impl Exec for Whole {
        async fn run(&self, script: &str, args: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
            let kind = match script {
                PROBE => "probe",
                STAGE_PART => "part",
                STAGE_CLEAN => "clean",
                FINISH => "finish",
                _ => "other",
            };
            self.runs.lock().unwrap().push(kind);
            let ran = self.local.run(script, args, stdin, within).await;
            if script == FINISH && self.lost.swap(false, Ordering::SeqCst) {
                return Err("connection reset".into());
            }
            ran
        }

        async fn takes_tar(&self) -> bool {
            true
        }

        async fn upload_tar(&self, tar: &TarUpload<'_>, _: Duration) -> Result<TarUploaded, PluginError> {
            self.tars.lock().unwrap().push((tar.archive.to_path_buf(), tar.dest.to_owned()));
            assert_eq!(tar.compression, TarCompression::Gzip);
            let says = self.says.lock().unwrap().pop();
            if let Some(Says::Error(code)) = says {
                return Err(PluginError { code: Some(code.into()), message: "not this one".into(), transport: false, leaked: false });
            }
            if let Some(Says::Leaked) = says {
                return Err(PluginError { code: None, message: "its answer was dropped".into(), transport: false, leaked: true });
            }
            let bytes = std::fs::metadata(tar.archive).unwrap().len();
            if !matches!(says, Some(Says::Nothing)) {
                std::fs::create_dir_all(tar.dest).unwrap();
                assert!(std::process::Command::new("tar").args(["-xzof"]).arg(tar.archive).arg("-C").arg(tar.dest).status().unwrap().success());
            }
            match says {
                Some(Says::Lost) => return Err(PluginError::transport("upload-tar did not answer within 120 s".into())),
                Some(Says::Short) => return Ok(TarUploaded { bytes: bytes - 1, extract: None }),
                Some(Says::Spoilt) => std::fs::write(Path::new(tar.dest).join("pill-node"), "spoilt").unwrap(),
                _ => {}
            }
            Ok(TarUploaded { bytes, extract: None })
        }
    }

    /// A push of the program at `bin` as one is made in a sandbox.
    #[cfg(target_os = "linux")]
    async fn push_whole(exec: &impl Exec, data: &Path, bin: &Path, may_replace: Option<MayReplace<'_>>) -> Result<usize, EnsureError> {
        let none: Option<NoFallBack> = None;
        let bin = bin.to_path_buf();
        push_or_fall_back(exec, None, Push { turn: PushTurn::Wait, may_replace }, data, NO_WAIT, |_| async { Ok(bin) }, none).await.map(|(_, sent, _)| sent)
    }

    /// Where a plugin unpacks archives, the program goes there in one call,
    /// packed alone and once, and in one more is checked and put in place:
    /// none of it over `exec`. One whose answer is lost is asked again.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_program_is_sent_whole_where_archives_are_taken() {
        let dir = scratch("whole");
        let (data, bin, home) = (dir.join("hub"), dir.join("pill-node-src"), dir.join("sandbox"));
        let body = fake_node(&bin, true, 200_000);
        let whole = Whole::new(&home, &[]);
        let sent = push_whole(&whole, &data, &bin, None).await.unwrap();
        assert_eq!(whole.runs(), ["probe", "finish"]);
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
        assert_eq!(left_in_bin(&home, ".pill-node"), [".pill-node.sent"]);
        assert_eq!(std::fs::read_to_string(home.join("bin/.pill-node.sent")).unwrap(), format!("{} {}\n", hex(&Sha256::digest(&body)), body.len()));

        let (archive, dest) = whole.tars.lock().unwrap()[0].clone();
        assert_eq!(archive, data.join("sandbox-bins/gz").join(format!("{}.tgz", hex(&Sha256::digest(&body)))));
        assert_eq!(std::fs::metadata(&archive).unwrap().len(), sent as u64);
        assert!(dest.starts_with(&format!("{}/bin/.pill-node.tar.", home.display())), "{dest}");
        let mut entries = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap()));
        let entries: Vec<_> = entries.entries().unwrap().map(|e| e.unwrap()).map(|e| (e.path().unwrap().into_owned(), e.header().entry_type(), e.header().mode().unwrap(), e.size())).collect();
        assert_eq!(entries, [(PathBuf::from("pill-node"), tar::EntryType::Regular, 0o755, body.len() as u64)]);

        // Packed once, and put in place of the one before, in a folder of
        // another name.
        let packed = std::fs::metadata(&archive).unwrap().modified().unwrap();
        whole.lost.store(true, Ordering::SeqCst);
        push_whole(&whole, &data, &bin, None).await.unwrap();
        assert_eq!(whole.runs(), ["probe", "finish", "finish"]);
        assert_eq!(std::fs::metadata(&archive).unwrap().modified().unwrap(), packed);
        assert_ne!(whole.tars.lock().unwrap()[1].1, dest);
        assert_eq!(left_in_bin(&home, ".pill-node"), [".pill-node.sent"]);
        assert_eq!(std::fs::read_dir(data.join("sandbox-bins/gz")).unwrap().count(), 1, "never compressed for parts too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whatever keeps a program from going whole, it goes in parts, and
    /// nothing of the try before is left there. One that is there and does not
    /// run is never sent so again, nor is one withheld.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_program_that_cannot_be_sent_whole_goes_in_parts() {
        if !tools_present(&["base64", "gzip", "sha256sum"]) {
            eprintln!("skipped: this machine has no base64, gzip or sha256sum");
            return;
        }
        let dir = scratch("whole-not");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        let body = fake_node(&bin, true, 60_000);
        let archive = data.join("sandbox-bins/gz").join(format!("{}.tgz", hex(&Sha256::digest(&body))));
        for (says, runs, kept) in [
            (Says::Error("unsupported"), &["probe", "part", "finish"][..], true),
            (Says::Error("unsafe_archive"), &["probe", "part", "finish"], true),
            (Says::Error("network"), &["probe", "clean", "part", "finish"], true),
            (Says::Error("a_code_of_its_own"), &["probe", "clean", "part", "finish"], true),
            (Says::Lost, &["probe", "clean", "part", "finish"], true),
            (Says::Short, &["probe", "clean", "part", "finish"], true),
            (Says::Nothing, &["probe", "finish", "part", "finish"], false),
            (Says::Spoilt, &["probe", "finish", "part", "finish"], false),
        ] {
            let home = dir.join(format!("{says:?}").replace(['"', '(', ')'], "-"));
            let whole = Whole::new(&home, &[says]);
            push_whole(&whole, &data, &bin, None).await.unwrap_or_else(|why| panic!("{says:?}: {why}"));
            assert_eq!(whole.runs(), runs, "{says:?}");
            assert_eq!(whole.tars.lock().unwrap().len(), 1, "{says:?}: tried once");
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body, "{says:?}");
            assert_eq!(left_in_bin(&home, ".pill-node"), [".pill-node.sent"], "{says:?}");
            assert_eq!(archive.exists(), kept, "{says:?}: packed anew where it may be what is wrong");
        }

        let home = dir.join("withheld");
        let whole = Whole::new(&home, &[]);
        let never: MayReplace = &|| Box::pin(async { false });
        assert_eq!(push_whole(&whole, &data, &bin, Some(never)).await.unwrap_err().kind, EnsureErrorKind::Withheld);
        assert_eq!((whole.runs(), left_in_bin(&home, "")), (vec!["probe", "clean"], Vec::new()));

        let broken = dir.join("broken-node");
        fake_node(&broken, false, 1_000);
        let why = push_whole(&whole, &data, &broken, None).await.unwrap_err();
        assert!(why.kind == EnsureErrorKind::Guest && why.message.contains("does not run here"), "{why}");
        assert_eq!((whole.runs(), left_in_bin(&home, "")), (vec!["probe", "finish"], Vec::new()));

        // Nor where it cannot be packed, or the sandbox names no folder.
        std::fs::remove_dir_all(data.join("sandbox-bins")).unwrap();
        std::fs::write(data.join("sandbox-bins"), "in the way").unwrap();
        push_whole(&whole, &data, &bin, None).await.unwrap();
        assert_eq!(whole.runs(), ["probe", "part", "finish"]);
        assert_eq!(whole.tars.lock().unwrap().len(), 2);
        for (said, home) in [("home=/root/.pill/\n", Some("/root/.pill")), ("os=Linux\nhome=/a b\n", Some("/a b")), ("home=.pill\n", None), ("home=/\n", None), ("home=/a/../b\n", None), ("os=Linux\n", None)] {
            assert_eq!(home_said(said).as_deref(), home, "{said:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each send's parts are in a folder of its own: neither its part 0 nor
    /// any other, come late, is ever put among those of a send begun since,
    /// which lets go of what the ones before it left, however they were sent.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_late_part_never_lands_among_another_sends() {
        if !tools_present(&["base64"]) {
            eprintln!("skipped: this machine has no base64");
            return;
        }
        let home = scratch("late-send");
        let local = Local { home: home.clone(), path: None };
        let part = async |n: &str, send: &str, text: &str| local.run(STAGE_PART, &[n, send], Some(base64_lines(text.as_bytes())), STEP_WITHIN).await.unwrap().0;
        let (old, new) = ("1798690000000-aa", "1798690000001-bb");
        let parts = |send: &str| home.join("bin").join(format!(".pill-node.parts.{send}"));
        assert_eq!((part("0", old, "old 0").await, part("1", old, "old 1").await), (Some(0), Some(0)));
        for left in [".pill-node.parts", ".pill-node.tar.1798690000000-cc", ".pill-node.parts.1798690000000-aa.gone.77"] {
            std::fs::create_dir_all(home.join("bin").join(left)).unwrap();
        }
        let since = ".pill-node.tar.1798690000002-dd";
        std::fs::create_dir_all(home.join("bin").join(since)).unwrap();
        assert_eq!(part("0", new, "new 0").await, Some(0));
        let mut left = left_in_bin(&home, ".pill-node");
        left.sort();
        assert_eq!(left, [format!(".pill-node.parts.{new}"), since.to_owned()], "what came before it is let go, never what began since");

        assert_eq!(part("1", old, "late 1").await, Some(3), "refused");
        assert_eq!(part("0", old, "late 0").await, Some(0));
        assert_eq!(part("1", new, "new 1").await, Some(0));
        let read = |n: &str| std::fs::read_to_string(parts(new).join(n)).unwrap();
        assert_eq!((read("0"), read("1")), ("new 0".into(), "new 1".into()));
        assert_eq!(local.run(STAGE_CLEAN, &[old], None, CLEAN_WITHIN).await.unwrap().0, Some(0));
        assert!(!parts(old).exists() && parts(new).exists());
        assert!(send_name().as_str() > new && send_name().split_once('-').is_some_and(|(at, random)| at.len() == 13 && !random.is_empty()));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A `FINISH` run again beside the one it stands in for, which put the
    /// program in place and let its parts go meanwhile, answers 0: never that
    /// they did not arrive, whole or not. With another program there, it does.
    #[tokio::test]
    async fn finish_never_refuses_what_another_run_of_it_put_in_place() {
        if !tools_present(&["base64", "gzip", "sha256sum", "wc"]) {
            eprintln!("skipped: this machine has no base64, gzip, sha256sum or wc");
            return;
        }
        let dir = scratch("finish-beside");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        fake_node(&bin, true, 20_000);
        for gzip in [true, false] {
            let made = payload(&data, &bin, gzip).unwrap();
            let (size, bin_len, send) = (made.gz_len.to_string(), made.bin_len.to_string(), "1798690000000-aa");
            let args: [&str; 7] = [&made.sha256, made.kind, &size, "1", &made.bin_sha256, &bin_len, send];
            let home = dir.join(made.kind);
            let local = Local { home: home.clone(), path: None };
            upload(&local, &made, CHUNK_BYTES, NO_WAIT).await.unwrap();
            let parts = home.join(format!("bin/.pill-node.parts.{send}"));
            for part in [None, Some("cut sh")] {
                std::fs::create_dir_all(&parts).unwrap();
                if let Some(part) = part {
                    std::fs::write(parts.join("0"), part).unwrap();
                }
                let (code, _, err) = local.run(FINISH, &args, None, STEP_WITHIN).await.unwrap();
                assert_eq!(code, Some(0), "{part:?}: {err}");
                assert_eq!(left_in_bin(&home, ".pill-node"), [".pill-node.sent"], "{part:?}");
            }
            std::fs::write(home.join("bin/pill-node"), "another").unwrap();
            std::fs::create_dir_all(&parts).unwrap();
            assert_eq!(local.run(FINISH, &args, None, STEP_WITHIN).await.unwrap().0, Some(3));
            assert_eq!(std::fs::read_to_string(home.join("bin/pill-node")).unwrap(), "another");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What parts would meet as well ends a send there: neither what was sent
    /// is cleaned up, nor is any part, nor is it tried again.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_program_refused_for_good_is_never_sent_in_parts() {
        let dir = scratch("whole-ends");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        fake_node(&bin, true, 10_000);
        for (says, code) in [
            (Says::Error("not_found"), Some("not_found")),
            (Says::Error("unauthorized"), Some("unauthorized")),
            (Says::Error("forbidden"), Some("forbidden")),
            (Says::Error("no_credential"), Some("no_credential")),
            (Says::Leaked, None),
        ] {
            let whole = Whole::new(&dir.join("sandbox"), &[says]);
            let why = push_whole(&whole, &data, &bin, None).await.unwrap_err();
            assert_eq!((why.kind, why.code.as_deref(), why.transient), (EnsureErrorKind::Transport, code, false), "{says:?}: {why}");
            assert!(code.is_none_or(|code| why.message.ends_with(&format!("it could not be sent whole: {code}: not this one"))), "{says:?}: {why}");
            assert_eq!((whole.runs(), whole.tars.lock().unwrap().len()), (vec!["probe"], 1), "{says:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Its plugin unpacks an archive: a sandbox with no `gzip` is sent the
    /// program whole too.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_program_goes_whole_into_a_sandbox_with_no_gzip() {
        let dir = scratch("whole-no-gzip");
        let (data, bin, home) = (dir.join("hub"), dir.join("pill-node-src"), dir.join("sandbox"));
        let body = fake_node(&bin, true, 10_000);
        let mut whole = Whole::new(&home, &[]);
        whole.local.path = Some(tools_only(&dir, &["sh", "uname", "base64", "sha256sum", "wc", "mkdir", "rm", "mv", "chmod", "cat", "printf"]));
        push_whole(&whole, &data, &bin, None).await.unwrap();
        assert_eq!(whole.runs(), ["probe", "finish"]);
        assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// In `tools`, `name` as `script` has it, `$real` this machine's own.
    #[cfg(target_os = "linux")]
    fn stand_in(tools: &Path, name: &str, script: &str) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let real = std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()).unwrap();
        let at = tools.join(name);
        // Never through a link to the machine's own.
        assert!(std::fs::symlink_metadata(&at).is_err(), "{name} is there");
        std::fs::write(&at, format!("#!/bin/sh\nreal='{}'\n{script}", real.display())).unwrap();
        set_mode(&at, 0o755).unwrap();
    }

    /// Nothing an earlier send left there, nor this one's own parts, fails a
    /// program put in place for not being removable.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_program_put_in_place_is_never_failed_by_what_cannot_be_removed() {
        let dir = scratch("unremovable");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        let body = fake_node(&bin, true, 20_000);
        for (n, (stays, whole)) in [(".pill-node.tar.1-a", true), (".pill-node.tar.1-a", false), (".gone.", true), (".gone.", false)].into_iter().enumerate() {
            let case = dir.join(n.to_string());
            let home = case.join("sandbox");
            let left = home.join("bin/.pill-node.tar.1-a");
            std::fs::create_dir_all(&left).unwrap();
            let tools = tools_only(&case, &["sh", "uname", "base64", "gzip", "sha256sum", "wc", "mkdir", "mv", "chmod", "cat", "printf"]);
            stand_in(&tools, "rm", &format!("case \"$*\" in *'{stays}'*) echo 'rm: cannot remove it' >&2; exit 1 ;; esac\nexec \"$real\" \"$@\"\n"));
            let mut sandbox = Whole::new(&home, if whole { &[] } else { &[Says::Error("unsupported")] });
            sandbox.local.path = Some(tools);
            push_whole(&sandbox, &data, &bin, None).await.unwrap_or_else(|why| panic!("{stays}, {whole}: {why}"));
            let runs = sandbox.runs();
            assert_eq!(runs, if whole { vec!["probe", "finish"] } else { vec!["probe", "part", "finish"] }, "{stays}: sent once");
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
            assert_eq!(left.exists(), stays != ".gone.", "{stays}, {whole}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `FINISH` cut off once it put a program sent whole in place, before it
    /// noted so or before it let go of what was sent, is run again and ends
    /// well, from that same archive.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_finish_cut_off_once_a_program_sent_whole_is_in_place_is_run_again() {
        let dir = scratch("whole-cut");
        let (data, bin) = (dir.join("hub"), dir.join("pill-node-src"));
        let body = fake_node(&bin, true, 20_000);
        for (noted, cut) in [(false, "*/bin/pill-node) \"$real\" \"$@\"; kill -KILL \"$PPID\"; exit 1 ;;"), (true, "*.gone.*) kill -KILL \"$PPID\"; exit 1 ;;")] {
            let case = dir.join(format!("noted-{noted}"));
            let home = case.join("sandbox");
            let tools = tools_only(&case, &["sh", "uname", "base64", "gzip", "sha256sum", "wc", "mkdir", "rm", "chmod", "cat", "printf", "kill"]);
            // Once: the file it names is gone after.
            let once = case.join("once");
            std::fs::write(&once, "").unwrap();
            stand_in(&tools, "mv", &format!("for last; do :; done\nif [ -e '{0}' ]; then case \"$last\" in {1} esac; fi\nexec \"$real\" \"$@\"\n", once.display(), cut.replacen("kill", &format!("rm -f '{}'; kill", once.display()), 1)));
            let mut sandbox = Whole::new(&home, &[]);
            sandbox.local.path = Some(tools);
            push_whole(&sandbox, &data, &bin, None).await.unwrap_or_else(|why| panic!("noted {noted}: {why}"));
            assert!(!once.exists(), "noted {noted}: the premise: it was cut off");
            assert_eq!(sandbox.runs(), ["probe", "finish", "finish"], "noted {noted}");
            assert_eq!(std::fs::read(home.join("bin/pill-node")).unwrap(), body);
            assert_eq!(left_in_bin(&home, ".pill-node"), [".pill-node.sent"], "noted {noted}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
