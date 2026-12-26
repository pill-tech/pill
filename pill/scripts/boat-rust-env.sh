# shellcheck shell=sh
# Sourced before cargo on a Linux build sandbox (pill/scripts/home-rust's
# Home Sandbox VM, which sources it before every run; a boat.dev sandbox of
# Pill's own job_start; or any Linux build box). The name is historical:
# nothing here calls the boat CLI.
#
#   . pill/scripts/boat-rust-env.sh
#
# Puts the tools from boat-rust-tools.sh on PATH and holds cargo's jobs to the
# memory. mold needs nothing here: pill/scripts/fast-link finds it.
#
# sccache (RUSTC_WRAPPER) is shared across sandboxes through one S3 bucket,
# Cloudflare R2 or any S3-compatible store, and only then is it on by
# itself: PILL_SCCACHE unset (or `auto`) turns it on when sccache is on PATH
# and either of these is there:
#
# 1. The read keys of Pill's own R2 bucket, SCCACHE_R2_READ_KEY and
#    SCCACHE_R2_READ_SECRET (a token that can only read). sccache runs
#    READ_ONLY (SCCACHE_S3_RW_MODE): a miss is compiled here and never
#    uploaded. The bucket, endpoint, region and prefix have defaults below
#    (SCCACHE_BUCKET, SCCACHE_ENDPOINT, SCCACHE_REGION and
#    SCCACHE_S3_KEY_PREFIX name others). The shell's own AWS_* are neither
#    set nor read. Nothing here ever writes to that bucket:
#    .github/workflows/sccache-warm.yml fills it, from main, with a write key
#    that no compiler runs beside (pill/scripts/ci/upload-sccache-r2.mjs).
# 2. SCCACHE_BUCKET with credentials of the caller's own (AWS_ACCESS_KEY_ID
#    and AWS_SECRET_ACCESS_KEY, or SCCACHE_S3_NO_CREDENTIALS true, 1 or on,
#    in any case, as sccache reads it, for a public read-only bucket). For R2
#    set SCCACHE_ENDPOINT too (https://<account>.r2.cloudflarestorage.com);
#    its region is then `auto` unless SCCACHE_REGION says otherwise. Keys go
#    under SCCACHE_S3_KEY_PREFIX, by default `pill-rust`.
#
# Who can see the read key: it is in the environment of sccache's server and
# out of this shell's, so nothing inherits it, but it is no secret from what a
# build runs. A build script, proc macro or test is the same user, and Linux
# lets that user read /proc/<pid>/environ and talk to the server's socket.
# What it finds can only read a cache of our own compiled source. That is why
# a write key is never given to anything that sources this:
# SCCACHE_R2_WRITE_KEY and SCCACHE_R2_WRITE_SECRET are dropped unread. All
# four are unset whichever way this script ends, sccache on or off.
#
# What a hit needs: the same rustc, the same arguments, and the same value of
# every CARGO_* variable but CARGO_TARGET_DIR and CARGO_BUILD_* (sccache 0.21
# hashes them all: CARGO_TERM_COLOR set on one side alone is a miss for every
# crate). It hashes paths too, the checkout's in every crate (cargo passes
# scripts/fast-link by its full path). With the R2 keys, or PILL_SCCACHE_REMAP=1
# beside sccache's other two storages (sccache-warm.yml's build, on its disk),
# the checkout and CARGO_HOME are taken out of the key (SCCACHE_BASEDIRS), so
# a hit does not depend on where either is; a crate that reads its own
# CARGO_MANIFEST_DIR with env!() is still keyed by it
# (SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS). That alone leaves out every crate that
# uses a proc macro, and all that depend on one: a proc macro is linked where
# it is used, never cached, and holds the path it was built at, which is part
# of its users' keys. So rustc is told to call the two folders /pill-src and
# /cargo-home (--remap-path-prefix), which is what backtraces then say. It
# goes in CARGO_BUILD_RUSTFLAGS, which cargo passes over when RUSTFLAGS is
# set, as build-release.sh does, or CARGO_BUILD_RUSTFLAGS itself was: the
# caller's flags hold and there are fewer hits. (So too with `cargo --target`,
# which keeps these flags from proc macros.) They are set whether or not the
# bucket answers: flags that came and went with it would have cargo rebuild a
# warm target/. Without either, a hit needs the same checkout path and
# CARGO_HOME, unless SCCACHE_BASEDIRS is set.
#
# What the key does not see, and so could carry over from the path it was
# compiled at: a CARGO_MANIFEST_DIR, or a file rustc is not told of, that a
# proc macro reads as it expands, and an env!("OUT_DIR") kept as a value (not
# in an include!). No crate in pill/Cargo.lock does any of these (scanned Dec
# 2026); one that does (rust-embed, include_dir, sqlx's offline mode) would
# need looking at before it is added.
#
# sccache's server listens on a Unix socket in a folder of this user's own
# (/tmp/pill-sccache-<uid>, 0700), never on sccache's TCP port 4226, which any
# other program or user may hold. The socket's name is made from what the
# server is started with (storage, bucket, endpoint, prefix, key ID, mode), so
# "Address in use" can only be one started the same way; and what it says it
# caches in is checked before it is used. SCCACHE_SERVER_UDS says where, for
# sccache's own commands in this shell; one set beforehand, or an
# SCCACHE_SERVER_PORT, is not used.
#
# PILL_SCCACHE=0 keeps it off whatever is set: no server is started, and a
# RUSTC_WRAPPER (or CARGO_BUILD_RUSTC_WRAPPER) that is sccache, by name or by
# path, is unset. PILL_RELEASE_CLEAN (anything but empty or 0) is for a release
# compiled from source alone, and wins over PILL_SCCACHE=1: no wrapper of any
# kind runs. RUSTC_WRAPPER and RUSTC_WORKSPACE_WRAPPER are exported empty, which
# is what overrides a rustc-wrapper in a Cargo config file ($CARGO_HOME's, say;
# unset, the file's would run), and what an earlier sourcing set is undone.
# PILL_SCCACHE=1 turns it on without a bucket too, cached on the sandbox's
# disk (SCCACHE_DIR).
# A RUSTC_WRAPPER the caller set beforehand to anything but `sccache` (a
# wrapper of its own, or sccache by a path) is the caller's: it is kept and
# sccache is neither started nor set up here, said once on stderr only when
# PILL_SCCACHE=1 asked for it.
#
# It fails open: with no sccache, no bucket or no credentials, rustc runs as
# before. When on, its server is started here; one that will not start (a
# bucket it cannot reach, credentials it is refused) leaves sccache off with
# one line on stderr, and a cache that stops answering later is passed over
# (SCCACHE_IGNORE_SERVER_IO_ERROR): rustc runs itself. The server never
# stops for being idle (SCCACHE_IDLE_TIMEOUT=0): one that stopped during a
# long link of a pill-hub test binary, its client still to come back, may be
# what twice failed a hub test compile (exit status 2, nothing said) when it
# ran with the default 10 minutes. sccache does not cache what links (test
# binaries, bins, proc-macros): it saves the dependencies' compiles, which
# are most of pill/'s crates. Incremental compilation is off under sccache,
# even if asked for: sccache cannot cache it, and its hit rate is best
# without it.
#
# It looks at where it is, too (well under a second; PILL_PREFLIGHT=0 skips
# both looks). Under 5 GiB free on the disk of cargo's target folder
# (CARGO_TARGET_DIR, or the working folder) it says so and ends with status 1,
# so `. boat-rust-env.sh && cargo ...`, or anything under `set -e`, runs no
# cargo. It never exits the shell it is sourced in, which may be somebody's
# own; one that carries on regardless has cargo's jobs held to the memory
# (below), but sccache is not set up for it, and a RUSTC_WRAPPER already set
# is left as it was. Under 20 GiB it warns and carries on. And it warns when
# sourced from outside pill/: cargo run from there, --manifest-path or not,
# never reads pill/.cargo/config.toml (the bundled SQLite's flags, the mold
# link).
#
# Cargo's jobs are held to the memory. PILL_CARGO_BUILD_MODE says for what:
# `release` (the default, and what any other word is taken for, said once),
# `test` (the same count: see below) or `check` (cargo check and cargo clippy
# alone, which generate no code). For `release` the first job is given 13 GiB, each
# further one 2.25 GiB, at least one and at most one per CPU. So a box of up
# to 15 GiB builds with CARGO_BUILD_JOBS=1, 16 GiB (large, 8 CPUs, 15.6 GiB
# usable) with 2 and 32 GiB (xlarge, 16 CPUs, 31.3 GiB usable) with 9. The
# first is that big for pill-hub's lib alone, whose release rustc held 9.4
# GiB at 2 jobs and 13.4 at 9 (cargo's jobs are also how many codegen threads
# it runs). Measured on a release build of the hub (Dec 2026): at 4 jobs a
# large box had pill-hub, pill-record and pill-proto compiling at once and
# reached 14.8 GiB, and some such builds were killed out of memory (SIGKILL);
# at 2 it peaked at 12.2. Fewer codegen units are no cure: with 4 of them
# pill-hub alone passed 14.7 GiB. The memory is MemTotal, or the cgroup v2
# limit (memory.max) when that is lower. With no MemTotal to read (not Linux,
# or nothing readable), nothing is set. CARGO_BUILD_JOBS set beforehand is
# kept, unless this script set it: what it chose is also in
# PILL_CARGO_BUILD_JOBS_AUTO, so a shell that sourced it for `check` and
# sources it again for `release` gets the release count, never check's.
#
# For `check` the first job is given 11 GiB and each further one 0.625 GiB: 8
# on a large box, 16 on an xlarge one. Measured on boat.dev (16 CPUs, 16 jobs,
# Dec 2026), `cargo clippy --workspace --all-targets` had 10.7 GiB of the
# machine in use at its most: 8.6 in the one rustc that checks pill-hub's unit
# tests, the integration tests beside it under 1 GiB each. `test` is no
# lighter than `release`: unoptimised, the rustc that builds pill-hub's unit
# tests held 15.8 GiB at 12 jobs with line tables.
# Incremental compilation is off (CARGO_INCREMENTAL=0) unless set beforehand,
# as in CI: a sandbox builds once and is thrown away, and pill's incremental
# folders run to gigabytes, enough to fill a sandbox's disk (os error 28).
#
# Safe to source under `set -eu` (and pipefail), from sh, dash or bash; it
# leaves no variable of its own (_pbe_*) behind and ends with status 0, so
# `. boat-rust-env.sh && cargo ...` runs cargo (status 1 only for the full
# disk above). PILL_BOAT_MEMINFO and
# PILL_BOAT_CGROUP_MEM_MAX name other files to read, for tests.
unset SCCACHE_R2_WRITE_KEY SCCACHE_R2_WRITE_SECRET
export PATH="$HOME/.local/bin:$PATH"
# What an earlier sourcing chose is chosen again: the mode may have changed.
if [ -n "${PILL_CARGO_BUILD_JOBS_AUTO:-}" ] && [ "${CARGO_BUILD_JOBS:-}" = "$PILL_CARGO_BUILD_JOBS_AUTO" ]; then
  unset CARGO_BUILD_JOBS
fi
unset PILL_CARGO_BUILD_JOBS_AUTO
if [ -z "${CARGO_BUILD_JOBS:-}" ]; then
  _pbe_mem_kib=0
  _pbe_f=${PILL_BOAT_MEMINFO:-/proc/meminfo}
  if [ -r "$_pbe_f" ]; then
    _pbe_mem_kib=$(awk '/^MemTotal:/ { print $2; exit }' "$_pbe_f" 2>/dev/null || true)
  fi
  # Numbers are taken only as plain digits, with no leading zero (a shell may
  # read one as octal) and at most 18 of them (past any real size, and the
  # shell's arithmetic); anything else is passed over.
  case "$_pbe_mem_kib" in '' | *[!0-9]* | 0?*) _pbe_mem_kib=0 ;; esac
  if [ "${#_pbe_mem_kib}" -gt 18 ]; then _pbe_mem_kib=0; fi
  _pbe_f=${PILL_BOAT_CGROUP_MEM_MAX:-/sys/fs/cgroup/memory.max}
  if [ "$_pbe_mem_kib" -gt 0 ] && [ -r "$_pbe_f" ]; then
    # `max` is no limit.
    _pbe_cg=$(cat "$_pbe_f" 2>/dev/null || true)
    case "$_pbe_cg" in '' | *[!0-9]* | 0*) _pbe_cg= ;; esac
    if [ -n "$_pbe_cg" ] && [ "${#_pbe_cg}" -le 18 ] && [ $((_pbe_cg / 1024)) -gt 0 ] && [ $((_pbe_cg / 1024)) -lt "$_pbe_mem_kib" ]; then
      _pbe_mem_kib=$((_pbe_cg / 1024))
    fi
  fi
  if [ "$_pbe_mem_kib" -gt 0 ]; then
    _pbe_cpus=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 1)
    case "$_pbe_cpus" in '' | *[!0-9]* | 0*) _pbe_cpus=1 ;; esac
    if [ "${#_pbe_cpus}" -gt 18 ]; then _pbe_cpus=1; fi
    # The first job's share, then each further one's (in KiB).
    _pbe_first=13631488 _pbe_each=2359296 # 13 GiB, 2.25 GiB
    case "${PILL_CARGO_BUILD_MODE:-release}" in
      release | test) ;;
      check) _pbe_first=11534336 _pbe_each=655360 ;; # 11 GiB, 0.625 GiB
      *) echo "boat-rust-env: PILL_CARGO_BUILD_MODE=$PILL_CARGO_BUILD_MODE is not release, test or check: taken as release" >&2 ;;
    esac
    # Below the first share the shell's division rounds to zero or less: the
    # floor of one, below, holds.
    _pbe_jobs=$((1 + (_pbe_mem_kib - _pbe_first) / _pbe_each))
    if [ "$_pbe_jobs" -gt "$_pbe_cpus" ]; then _pbe_jobs=$_pbe_cpus; fi
    if [ "$_pbe_jobs" -lt 1 ]; then _pbe_jobs=1; fi
    export CARGO_BUILD_JOBS=$_pbe_jobs PILL_CARGO_BUILD_JOBS_AUTO=$_pbe_jobs
  fi
  unset _pbe_mem_kib _pbe_f _pbe_cg _pbe_cpus _pbe_jobs _pbe_first _pbe_each
fi
if [ -z "${CARGO_INCREMENTAL:-}" ]; then export CARGO_INCREMENTAL=0; fi
# Test builds carry no debug info on Linux (CARGO_PROFILE_TEST_DEBUG=0)
# unless set beforehand. [profile.test] keeps line tables for our own crates
# (pill/Cargo.toml), and every one of pill-hub's integration test files links
# into a binary of its own: built at once, they outgrew a default boat.dev
# sandbox's 79 GB disk (os error 28 as they linked). Panics still name the
# file and line; only a backtrace's lines go. A Mac's builds are left as
# they are.
if [ -z "${CARGO_PROFILE_TEST_DEBUG:-}" ] && [ "$(uname -s 2>/dev/null)" = Linux ]; then
  export CARGO_PROFILE_TEST_DEBUG=0
fi
if [ "${PILL_PREFLIGHT:-1}" != 0 ]; then
  # Up from here to the folder whose .cargo/config.toml names scripts/fast-link.
  case "${PWD:-}" in /*) _pbe_dir=$PWD ;; *) _pbe_dir= ;; esac
  while [ -n "$_pbe_dir" ]; do
    if [ -f "$_pbe_dir/.cargo/config.toml" ] && [ -f "$_pbe_dir/scripts/fast-link" ]; then break; fi
    _pbe_dir=${_pbe_dir%/*}
  done
  if [ -z "$_pbe_dir" ]; then
    echo "boat-rust-env: not in pill/ (${PWD:-?}): cd there before cargo, or pill/.cargo/config.toml (SQLite flags, mold) does not apply" >&2
  fi
  _pbe_dir=${CARGO_TARGET_DIR:-.}
  if [ ! -d "$_pbe_dir" ]; then _pbe_dir=.; fi
  _pbe_free=$(df -Pk "$_pbe_dir" 2>/dev/null | awk 'NR == 2 { print $4 }' 2>/dev/null || true)
  # As above: plain digits only; anything else says nothing about the disk.
  case "$_pbe_free" in '' | *[!0-9]* | 0?*) _pbe_free= ;; esac
  if [ -n "$_pbe_free" ] && [ "${#_pbe_free}" -le 18 ]; then
    if [ "$_pbe_free" -lt 5242880 ]; then
      echo "boat-rust-env: $((_pbe_free / 1048576)) GiB free on the build's disk, under the 5 GiB a build needs: stopping (PILL_PREFLIGHT=0 builds anyway)" >&2
      unset _pbe_dir _pbe_free SCCACHE_R2_READ_KEY SCCACHE_R2_READ_SECRET
      return 1
    elif [ "$_pbe_free" -lt 20971520 ]; then
      echo "boat-rust-env: only $((_pbe_free / 1048576)) GiB free on the build's disk: a full build or test run may fill it" >&2
    fi
  fi
  unset _pbe_dir _pbe_free
fi
# The hub's integration tests keep their folders (each test's hub, with its
# record and keys stores, and the stand-in programs it runs) in memory on
# Linux: PILL_TEST_SCRATCH_DIR, read by pill/crates/hub/tests/common, is set
# to a folder of this user's own in /dev/shm when that is a tmpfs, writable,
# not noexec (the stand-ins run from there) and has at least 1 GiB free. On a
# boat.dev xlarge sandbox an fsync() on its disk took 1.4 ms alone and up to
# 13 ms with 16 at once, against about 1 us on its /dev/shm, and sixteen
# test hubs syncing their stores at once on the disk took 55-65 s to start
# and failed tests on their deadlines. Only these tests' folders go there:
# TMPDIR is left alone, so rustc's and the linker's files never fill memory.
# PILL_TEST_SCRATCH_DIR set beforehand (empty included) is kept, as is a
# Mac's (or any not Linux) temporary folder. PILL_BOAT_SHM and
# PILL_BOAT_MOUNTS name another folder and mount table, for tests.
if [ -z "${PILL_TEST_SCRATCH_DIR+x}" ] && [ "$(uname -s 2>/dev/null)" = Linux ]; then
  _pbe_shm=${PILL_BOAT_SHM:-/dev/shm}
  _pbe_f=${PILL_BOAT_MOUNTS:-/proc/mounts}
  # The last mount on it is the one seen; its type and options.
  _pbe_fs=
  if [ -r "$_pbe_f" ]; then
    _pbe_fs=$(awk -v at="$_pbe_shm" '$2 == at { fs = $3 "," $4 } END { print fs }' "$_pbe_f" 2>/dev/null || true)
  fi
  case ",$_pbe_fs," in
    ,tmpfs,*,noexec,*) ;;
    ,tmpfs,*)
      if [ -d "$_pbe_shm" ] && [ -w "$_pbe_shm" ]; then
        _pbe_free=$(df -Pk "$_pbe_shm" 2>/dev/null | awk 'NR == 2 { print $4 }' 2>/dev/null || true)
        case "$_pbe_free" in '' | *[!0-9]* | 0?*) _pbe_free=0 ;; esac
        if [ "${#_pbe_free}" -gt 18 ]; then _pbe_free=0; fi
        if [ "$_pbe_free" -ge 1048576 ]; then
          _pbe_dir="$_pbe_shm/pill-tests-$(id -u 2>/dev/null || echo 0)"
          # Its own, never one another user made first in a shared /dev/shm.
          mkdir -m 700 "$_pbe_dir" 2>/dev/null || true
          if [ -d "$_pbe_dir" ] && [ ! -L "$_pbe_dir" ] && [ -O "$_pbe_dir" ] && [ -w "$_pbe_dir" ]; then
            export PILL_TEST_SCRATCH_DIR="$_pbe_dir"
          fi
        fi
      fi
      ;;
  esac
  unset _pbe_shm _pbe_f _pbe_fs _pbe_free _pbe_dir
fi
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
_pbe_sc=${PILL_SCCACHE:-auto}
case "${PILL_RELEASE_CLEAN:-0}" in
  0) ;;
  *)
    _pbe_sc=0
    export RUSTC_WRAPPER="" RUSTC_WORKSPACE_WRAPPER=""
    unset CARGO_BUILD_RUSTC_WRAPPER CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER
    unset SCCACHE_BASEDIRS SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS SCCACHE_IDLE_TIMEOUT SCCACHE_IGNORE_SERVER_IO_ERROR
    ;;
esac
if [ "$_pbe_sc" = 0 ]; then
  case "${RUSTC_WRAPPER:-}" in sccache | */sccache) unset RUSTC_WRAPPER ;; esac
  case "${CARGO_BUILD_RUSTC_WRAPPER:-}" in sccache | */sccache) unset CARGO_BUILD_RUSTC_WRAPPER ;; esac
  # What an earlier sourcing set for sccache's sake goes with it.
  if [ -n "${PILL_CARGO_BUILD_RUSTFLAGS_AUTO:-}" ]; then
    if [ "${CARGO_BUILD_RUSTFLAGS:-}" = "$PILL_CARGO_BUILD_RUSTFLAGS_AUTO" ]; then unset CARGO_BUILD_RUSTFLAGS; fi
    unset SCCACHE_BASEDIRS SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS
  fi
  if [ -n "${PILL_SCCACHE_UDS_AUTO:-}" ]; then unset SCCACHE_SERVER_UDS; fi
  unset PILL_CARGO_BUILD_RUSTFLAGS_AUTO PILL_SCCACHE_UDS_AUTO
fi
# Are Pill's R2 read keys here. ${VAR:+x} here and below: a caller's `set -x`
# prints what a test is given, which must never be a secret.
_pbe_r2=
if [ "$_pbe_sc" = auto ] || [ "$_pbe_sc" = 1 ]; then
  if [ -n "${SCCACHE_R2_READ_KEY:+x}" ] && [ -n "${SCCACHE_R2_READ_SECRET:+x}" ]; then
    _pbe_r2=1
  elif [ "${RUSTC_WRAPPER:-}" = sccache ] && [ "${SCCACHE_SERVER_UDS:-}" = "${PILL_SCCACHE_UDS_AUTO:-none}" ]; then
    # Sourced again: the server an earlier sourcing gave the keys to is up and
    # they are gone from here. It is kept, not traded for another storage.
    case "$SCCACHE_SERVER_UDS" in */r2-*) _pbe_sc=kept ;; esac
  fi
fi
if [ "$_pbe_sc" = auto ]; then
  _pbe_sc=0
  if [ -n "$_pbe_r2" ]; then
    _pbe_sc=1
  elif [ -n "${SCCACHE_BUCKET:-}" ]; then
    if [ -n "${AWS_ACCESS_KEY_ID:+x}" ] && [ -n "${AWS_SECRET_ACCESS_KEY:+x}" ]; then _pbe_sc=1; fi
    case "${SCCACHE_S3_NO_CREDENTIALS:-}" in [Tt][Rr][Uu][Ee] | 1 | [Oo][Nn]) _pbe_sc=1 ;; esac
  fi
fi
case "${RUSTC_WRAPPER:-}" in
  '' | sccache) ;;
  *)
    if [ "$_pbe_sc" = 1 ] && [ "${PILL_SCCACHE:-}" = 1 ]; then
      echo "boat-rust-env: RUSTC_WRAPPER is already set ($RUSTC_WRAPPER); leaving sccache to it" >&2
    fi
    _pbe_sc=0
    ;;
esac
if [ "$_pbe_sc" = 1 ] && { [ -n "$_pbe_r2" ] || [ "${PILL_SCCACHE_REMAP:-}" = 1 ]; }; then
  if [ -z "${SCCACHE_BASEDIRS+x}" ]; then
    # The checkout (up from here to the folder that holds
    # pill/scripts/fast-link; physical, as cargo sees it) and CARGO_HOME.
    # Absolute and with no `:` (the list's separator), or left out: sccache's
    # server refuses to start on a relative one. Nor with a space or `=`,
    # which the flags below cannot hold.
    _pbe_dir=$(pwd -P)
    while [ -n "$_pbe_dir" ] && [ ! -f "$_pbe_dir/pill/scripts/fast-link" ]; do _pbe_dir=${_pbe_dir%/*}; done
    case "$_pbe_dir" in *[:=[:space:]]*) _pbe_dir= ;; esac
    _pbe_f=${CARGO_HOME:-$HOME/.cargo}
    case "$_pbe_f" in *[:=[:space:]]*) _pbe_f= ;; /*) ;; *) _pbe_f= ;; esac
    # The last that matches wins: CARGO_HOME may be inside the checkout.
    _pbe_maps="${_pbe_dir:+--remap-path-prefix=$_pbe_dir=/pill-src}${_pbe_f:+ --remap-path-prefix=$_pbe_f=/cargo-home}"
    _pbe_dir=$_pbe_dir${_pbe_f:+${_pbe_dir:+:}$_pbe_f}
    if [ -n "$_pbe_dir" ]; then export SCCACHE_BASEDIRS="$_pbe_dir"; fi
    if [ -n "$_pbe_maps" ] && [ -z "${CARGO_BUILD_RUSTFLAGS:-}" ]; then
      export CARGO_BUILD_RUSTFLAGS="$_pbe_maps" PILL_CARGO_BUILD_RUSTFLAGS_AUTO="$_pbe_maps"
    fi
    unset _pbe_dir _pbe_f _pbe_maps
  fi
  export SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS="${SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS-CARGO_MANIFEST_DIR,CARGO_MANIFEST_PATH}"
fi
if [ "$_pbe_sc" = 1 ] && command -v sccache >/dev/null 2>&1; then
  # _pbe_at: what `sccache --show-stats` calls the storage asked for.
  if [ -n "$_pbe_r2" ]; then
    _pbe_kind=r2 _pbe_bucket=${SCCACHE_BUCKET:-pill-sccache} _pbe_at=${SCCACHE_S3_KEY_PREFIX:-pill-rust}
  elif [ -n "${SCCACHE_BUCKET:-}" ]; then
    export SCCACHE_S3_KEY_PREFIX="${SCCACHE_S3_KEY_PREFIX:-pill-rust}"
    if [ -n "${SCCACHE_ENDPOINT:-}" ] && [ -z "${SCCACHE_REGION:-}" ]; then export SCCACHE_REGION=auto; fi
    _pbe_kind=s3 _pbe_bucket=$SCCACHE_BUCKET _pbe_at=$SCCACHE_S3_KEY_PREFIX
  else
    export SCCACHE_DIR="${SCCACHE_DIR:-$HOME/.cache/sccache}"
    export SCCACHE_CACHE_SIZE="${SCCACHE_CACHE_SIZE:-40G}"
    _pbe_kind=disk _pbe_bucket=none _pbe_at="Local disk: \"$SCCACHE_DIR\""
  fi
  if [ "$_pbe_kind" != disk ]; then
    _pbe_at=${_pbe_at#/}
    _pbe_at="s3, name: $_pbe_bucket, prefix: /${_pbe_at%/}/"
  fi
  # Exported, for sccache as cargo runs it (the client) reads the first: it
  # is the client that passes over a server that is gone.
  export SCCACHE_IGNORE_SERVER_IO_ERROR=1
  export SCCACHE_IDLE_TIMEOUT=0
  # The server's socket, in a folder no other user can put one in. Its name
  # says what the server is started with, by a hash: the key's ID is in it,
  # never the secret, and `set -x` is off for it as below.
  _pbe_dir="/tmp/pill-sccache-$(id -u 2>/dev/null || echo 0)"
  mkdir -m 700 "$_pbe_dir" 2>/dev/null || true
  _pbe_uds=
  if [ -d "$_pbe_dir" ] && [ ! -L "$_pbe_dir" ] && [ -O "$_pbe_dir" ] && chmod 700 "$_pbe_dir" 2>/dev/null; then
    _pbe_uds=$(
      { set +x; } 2>/dev/null
      if [ -n "$_pbe_r2" ]; then _pbe_out=$SCCACHE_R2_READ_KEY; else _pbe_out=${AWS_ACCESS_KEY_ID:-}/${SCCACHE_S3_RW_MODE:-}/${SCCACHE_S3_NO_CREDENTIALS:-}; fi
      printf '%s\n' "$_pbe_kind" "$_pbe_at" "${SCCACHE_ENDPOINT:-}" "${SCCACHE_REGION:-}" "${SCCACHE_BASEDIRS:-}" "${PILL_SCCACHE_REMAP:-}" "$_pbe_out" \
        | { sha256sum 2>/dev/null || cksum; } | awk '{ print substr($1, 1, 32) }'
    ) || _pbe_uds=
  fi
  # The server checks its storage as it starts: sccache 0.21's
  # `--start-server` exits 2 when it cannot read the bucket ("cache storage
  # failed to read"), and 2 with "Address in use" when a server already
  # listens there (sourced a second time). `--show-stats` cannot tell whether
  # one is up: it exits 0 with no server at all. Held to 30 seconds where
  # `timeout` is there, so a bucket that never answers costs no more than that.
  #
  # Pill's R2 keys are set inside $(...), a shell of its own: they go to the
  # server alone, by its environment (never an argument, which `ps` shows),
  # with `set -x` off so none is traced, and without whatever else of the
  # caller's AWS_* would sign its requests as somebody else (a session token, a
  # profile, a role) or send them elsewhere, or refuse the keys
  # (SCCACHE_S3_NO_CREDENTIALS).
  _pbe_up=0 _pbe_out="no folder of this user's own at $_pbe_dir for its socket"
  if [ -n "$_pbe_uds" ]; then
    _pbe_uds="$_pbe_dir/$_pbe_kind-$_pbe_uds.sock"
    if _pbe_out=$(
      { set +x; } 2>/dev/null
      export SCCACHE_SERVER_UDS="$_pbe_uds"
      if [ -n "$_pbe_r2" ]; then
        AWS_ACCESS_KEY_ID=$SCCACHE_R2_READ_KEY AWS_SECRET_ACCESS_KEY=$SCCACHE_R2_READ_SECRET SCCACHE_S3_RW_MODE=READ_ONLY
        SCCACHE_BUCKET=$_pbe_bucket
        SCCACHE_ENDPOINT=${SCCACHE_ENDPOINT:-https://cdb61729213cc0188d1c39fd210fce1b.r2.cloudflarestorage.com}
        SCCACHE_REGION=${SCCACHE_REGION:-auto}
        SCCACHE_S3_KEY_PREFIX=${SCCACHE_S3_KEY_PREFIX:-pill-rust}
        export AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY SCCACHE_S3_RW_MODE SCCACHE_BUCKET SCCACHE_ENDPOINT SCCACHE_REGION SCCACHE_S3_KEY_PREFIX
        unset AWS_SESSION_TOKEN AWS_SECURITY_TOKEN AWS_PROFILE AWS_DEFAULT_PROFILE AWS_ROLE_ARN AWS_WEB_IDENTITY_TOKEN_FILE
        unset AWS_CONFIG_FILE AWS_SHARED_CREDENTIALS_FILE AWS_ENDPOINT_URL AWS_ENDPOINT_URL_S3 SCCACHE_S3_NO_CREDENTIALS
        unset SCCACHE_R2_READ_KEY SCCACHE_R2_READ_SECRET
      elif [ "$_pbe_kind" = disk ] && [ "${PILL_SCCACHE_REMAP:-}" = 1 ]; then
        # On a disk sccache keys C files another way than in a bucket, unless
        # told not to: these are made to be read from one.
        export SCCACHE_DIRECT=false
      fi
      if command -v timeout >/dev/null 2>&1; then timeout 30 sccache --start-server 2>&1; else sccache --start-server 2>&1; fi
    ); then
      _pbe_up=1
    else
      # One that is up and caches where this one would have. Not so when a
      # client found the server gone and started one of its own there, which
      # knows no bucket.
      case "$_pbe_out" in
        *"Address in use"*)
          case "$(SCCACHE_SERVER_UDS="$_pbe_uds" sccache --show-stats 2>/dev/null || true)" in *"$_pbe_at"*) _pbe_up=1 ;; esac
          ;;
      esac
    fi
  fi
  if [ "$_pbe_up" = 1 ]; then
    export RUSTC_WRAPPER=sccache
    export CARGO_INCREMENTAL=0
    export SCCACHE_SERVER_UDS="$_pbe_uds" PILL_SCCACHE_UDS_AUTO="$_pbe_uds"
  else
    echo "boat-rust-env: sccache's server would not start (bucket $_pbe_bucket); building without it" >&2
    if [ "${RUSTC_WRAPPER:-}" = sccache ]; then unset RUSTC_WRAPPER; fi
    if [ -n "${PILL_SCCACHE_UDS_AUTO:-}" ]; then unset SCCACHE_SERVER_UDS PILL_SCCACHE_UDS_AUTO; fi
  fi
  unset _pbe_dir
fi
unset _pbe_sc _pbe_r2 _pbe_kind _pbe_bucket _pbe_at _pbe_uds _pbe_up _pbe_out SCCACHE_R2_READ_KEY SCCACHE_R2_READ_SECRET
