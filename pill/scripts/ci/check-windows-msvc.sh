#!/usr/bin/env bash
# The Windows compile ratchet (wiki architecture/windows/phase1/platform-seams):
# `cargo xwin check --locked --target x86_64-pc-windows-msvc` over every crate
# already green for Windows, so none slips back while later phases bring the
# rest over. Cross-checks from Linux against Microsoft's CRT and SDK headers
# that cargo-xwin fetches; builds nothing that runs.
#
#   bash pill/scripts/ci/check-windows-msvc.sh               set up, then check; exit 1 on any error
#   bash pill/scripts/ci/check-windows-msvc.sh --no-setup    check with what is installed (exit 2 if it is not the pin)
#   bash pill/scripts/ci/check-windows-msvc.sh --with-node   the same: accepted for older callers, as
#                                                            pill-node is in the ratchet now
#   bash pill/scripts/ci/check-windows-msvc.sh --clippy      also lint the clippy-clean crates (below)
#   bash pill/scripts/ci/check-windows-msvc.sh --setup-only  set up, and check nothing: build-release.sh's
#                                                            Windows build uses the same tools and pins
#
# Green crates (libraries and binaries): pill-proto, pill-platform,
# pill-release, pill-files, pill-shim, pill-plugin, pill-gateway,
# pill-vault-sync, pill-stdio-log, pill-watchdog, pill-record, pill-sync, pill-git-handoff, pill-trigger-engine, pill-office, the pill-link crates and pill-hub (the pill workspace) and zeron-harness,
# zeron-engine (the root workspace), and pill-vm-wire, pill-vm-guest (the
# node's workspace; the guest a Unix-only library and a binary that exits 2
# elsewhere) and pill-node (its library, both its binaries, pill-node and
# pill-shim, and every test target; its Unix-only tests are #[cfg(unix)], as
# pill-hub's are), and their tests (--tests); and pill-desktop (the desktop
# workspace, --all-targets), after pill/desktop/scripts/placeholders.sh
# --target has put the git-ignored files tauri-build wants in place. A crate
# made green joins the lists below.
#
# --clippy, optional, runs `cargo xwin clippy --no-deps -- -D warnings` too,
# over the crates with no Windows warning left (PILL_CLIPPY_CRATES,
# ROOT_CLIPPY_CRATES, NODE_CLIPPY_CRATES, and pill-desktop), tests included: a
# ratchet of its own. zeron-harness is green to compile but still warns there;
# it joins once clean.
#
# Pinned, so unchanged code stays green: cargo-xwin CARGO_XWIN_VERSION
# (checked exactly; reinstalled when another is there), and the MSVC CRT and
# Windows SDK it unpacks (XWIN_CRT_VERSION, XWIN_SDK_VERSION from Visual
# Studio's XWIN_VERSION manifest), checked after the run against what
# cargo-xwin says it unpacked. They live in a cache folder of their own per
# pin (PILL_XWIN_CACHE, else ~/.cache/pill-xwin). Bumped together, on purpose,
# after a green run with the new ones.
#
# Setup (skipped with --no-setup): the Rust target (on a box with no rustup,
# a Home Sandbox Heavy VM with its own standalone Rust or a bare container,
# or with a rustup that lacks the pin, rustup and the pinned toolchain first,
# through setup-rust.sh), the packages through apt-install.sh (Clang 19,
# which mlua-sys's luau needs: MSVC's STL refuses older, "STL1000: expected
# Clang 19.0.0 or newer"; Ubuntu 24.04 has it, Debian 12 needs
# apt.llvm.org), and cargo-xwin. /usr/lib/llvm-19/bin, or PILL_LLVM_BIN, goes
# on PATH ahead of the box's own clang either way. Built for a job_start
# sandbox (Home Sandbox Heavy or boat.dev) of size xlarge, or any Ubuntu build
# box; never a Mac. Not size large: its 16 GB can run out in the check of the
# pill workspace's tests (pill-hub's), which every run does, --clippy or not.
# CI runs it with --clippy (.github/workflows/windows-msvc.yml).
#
# Setup or not, a rustup that is here (on PATH, or put in ~/.cargo or
# CARGO_HOME by an earlier run) runs every cargo and rustc, ahead of the
# box's own, and a RUSTUP_HOME or CARGO_HOME this user cannot write gives way
# to $HOME's. With no RUSTUP_HOME set, the home is the one rustup itself
# names: Heavy's is a wrapper with the image's own. --no-setup only reads: it
# takes $HOME's when they are there already, and stops (exit 2) when rustup
# lacks the pinned toolchain, which rustup would otherwise fetch by itself.
#
# XWIN_ACCEPT_LICENSE=1 accepts Microsoft's CRT and SDK license for the
# download, as cargo-xwin needs to run unattended: intended, and the headers
# and libraries are used only to check, never shipped.
#
# Changes no tracked file: it checks with --locked, and fails if `git status`
# of tracked files differs after the run from before it.
set -euo pipefail

CARGO_XWIN_VERSION=0.25.0
XWIN_VERSION=17
XWIN_CRT_VERSION=14.44.17.14
XWIN_SDK_VERSION=10.0.26100
TARGET=x86_64-pc-windows-msvc
PILL_CRATES=(pill-proto pill-platform pill-release pill-files pill-shim pill-plugin pill-gateway pill-vault-sync pill-stdio-log pill-watchdog pill-dictation-worker pill-record pill-sync pill-git-confine pill-git-handoff pill-trigger-engine pill-office pill-link-protocol pill-link-crypto pill-link-client pill-link-server pill-hub)
PILL_TEST_CRATES=(pill-proto pill-platform pill-release pill-files pill-shim pill-plugin pill-gateway pill-vault-sync pill-stdio-log pill-watchdog pill-dictation-worker pill-record pill-sync pill-git-confine pill-git-handoff pill-trigger-engine pill-office pill-link-protocol pill-link-crypto pill-link-client pill-link-server pill-hub)
ROOT_CRATES=(zeron-harness zeron-engine)
NODE_CRATES=(pill-vm-wire pill-vm-guest pill-node)
PILL_CLIPPY_CRATES=(pill-proto pill-platform pill-release pill-files pill-shim pill-plugin pill-gateway pill-vault-sync pill-stdio-log pill-watchdog pill-dictation-worker pill-record pill-sync pill-git-confine pill-git-handoff pill-trigger-engine pill-office pill-link-protocol pill-link-crypto pill-link-client pill-link-server pill-hub)
ROOT_CLIPPY_CRATES=(zeron-engine)
NODE_CLIPPY_CRATES=(pill-vm-wire pill-vm-guest pill-node)
APT_PACKAGES=(clang-19 lld-19 llvm-19 cmake nasm ninja-build)

setup=1
setup_only=0
clippy=0
for arg in "$@"; do
  case "$arg" in
    --no-setup) setup=0 ;;
    --clippy) clippy=1 ;;
    --setup-only) setup_only=1 ;;
    --with-node) ;;
    # The comment block above, without its #s.
    -h | --help) awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"; exit 0 ;;
    *) echo "check-windows-msvc.sh: unknown argument $arg (--no-setup, --setup-only, --clippy, --with-node)" >&2; exit 2 ;;
  esac
done
if [ "$setup_only" = 1 ] && [ "$setup" = 0 ]; then echo "check-windows-msvc.sh: --setup-only or --no-setup, not both" >&2; exit 2; fi

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pill="$(cd "$here/../.." && pwd)"
root="$(cd "$pill/.." && pwd)"
[ -f "$pill/Cargo.toml" ] && [ -f "$root/Cargo.toml" ] && [ -f "$pill/desktop/Cargo.toml" ] || { echo "check-windows-msvc.sh: no workspaces at $pill, $root and $pill/desktop" >&2; exit 2; }

llvm_bin="${PILL_LLVM_BIN:-/usr/lib/llvm-19/bin}"
export PATH="$llvm_bin:$PATH"
export XWIN_ACCEPT_LICENSE=1 XWIN_ARCH=x86_64 XWIN_VERSION XWIN_CRT_VERSION XWIN_SDK_VERSION
export XWIN_CACHE_DIR="${PILL_XWIN_CACHE:-$HOME/.cache/pill-xwin}/vs$XWIN_VERSION-crt$XWIN_CRT_VERSION-sdk$XWIN_SDK_VERSION"
# `git status` below must not rewrite .git/index.
export GIT_OPTIONAL_LOCKS=0

# From the root, as every cargo and rustc here: rustup reads the toolchain
# from rust-toolchain.toml there, and elsewhere runs whatever its default is.
xwin_version() { (cd "$root" && cargo xwin --version 2>/dev/null) | awk '{ print $NF }'; }

writable() { # DIR: it, or the nearest folder above it that exists, can be written
  local d="$1"
  while [ ! -e "$d" ]; do d="$(dirname "$d")"; done
  [ -w "$d" ]
}

# RUSTUP_TOOLCHAIN, else the channel rust-toolchain.toml pins.
toolchain_file="$root/rust-toolchain.toml"
toolchain="${RUSTUP_TOOLCHAIN:-}"
if [ -z "$toolchain" ] && [ -f "$toolchain_file" ]; then
  toolchain="$(sed -n "s/^[[:space:]]*channel[[:space:]]*=[[:space:]]*[\"']\([^\"']*\)[\"'].*/\1/p" "$toolchain_file" | head -n 1)"
fi

has_toolchain() { # DIR: this rustup home has it (any at all, when none is named)
  local t
  # A path toolchain (RUSTUP_TOOLCHAIN=/opt/rust/x) is in no home.
  case "$toolchain" in */*) [ -d "$toolchain" ]; return ;; esac
  for t in "$1/toolchains/$toolchain" "$1/toolchains/$toolchain"-*; do
    if [ -d "$t" ]; then return 0; fi
  done
  return 1
}

# The components to install, one per line and once each: the file's, only
# when its channel is the toolchain (RUSTUP_TOOLCHAIN overrides the whole
# file, as rust-toolchain-ensure.sh says), and clippy for --clippy.
wanted_components() {
  {
    if [ -z "${RUSTUP_TOOLCHAIN:-}" ] && [ -f "$toolchain_file" ]; then
      awk '
        { sub(/#.*/, "") }
        !on && /^[ \t]*components[ \t]*=[ \t]*\[/ { on = 1; sub(/^[^[]*\[/, "") }
        on { last = sub(/\].*/, ""); gsub(/["\047, \t\r]+/, "\n"); print; if (last) exit }
      ' "$toolchain_file"
    fi
    if [ "$clippy" = 1 ]; then echo clippy; fi
  } | awk 'NF && !seen[$0]++'
}

# rustup's folder first on PATH, so its cargo and rustc run and never the
# box's own, wherever PATH had it. One that shares its folder with a clang (a
# distribution's, in /usr/bin) goes after the Clang wanted here. Left as it is
# when they run already: moved ahead of ~/.cargo/bin, an older cargo-xwin
# beside rustup would hide the one `cargo install` puts there.
rustup_first() {
  local dir
  dir="$(dirname "$(command -v rustup)")"
  if [ "$(command -v cargo)" = "$dir/cargo" ] && [ "$(command -v rustc)" = "$dir/rustc" ]; then return; fi
  export PATH="$dir:$PATH"
  if [ -e "$dir/clang" ]; then PATH="$llvm_bin:$PATH"; fi
}

# No rustup, or none with the toolchain in the home used: both through
# setup-rust.sh, which picks the same homes.
install_rust() {
  local components=() c args=()
  [ -n "$toolchain" ] || { echo "check-windows-msvc.sh: no Rust toolchain here, and no RUSTUP_TOOLCHAIN or channel in $toolchain_file to install" >&2; exit 2; }
  # rust-toolchain.toml's components, --clippy or not: with one missing,
  # rustup would fetch it in the middle of the first cargo run that reads it.
  mapfile -t components < <(wanted_components)
  for c in ${components[@]+"${components[@]}"}; do
    case "$c" in *[!A-Za-z0-9._-]*) echo "check-windows-msvc.sh: refusing component name '$c' in $toolchain_file" >&2; exit 2 ;; esac
    args+=(--component "$c")
  done
  echo "check-windows-msvc.sh: installing Rust $toolchain through rustup (RUSTUP_HOME=$RUSTUP_HOME, CARGO_HOME=$CARGO_HOME)" >&2
  export PATH="$CARGO_HOME/bin:$PATH"
  RUSTUP_TOOLCHAIN="$toolchain" bash "$here/setup-rust.sh" ${args[@]+"${args[@]}"} --target "$TARGET" >&2
  rustup_first
}

if [ -r "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091 # rustup's own, on a box that installed it
  . "$HOME/.cargo/env"
fi
# The homes setup-rust.sh would pick, chosen whether rustup is here or not, so
# that every run, not just the one that installs it, uses the same ones. An
# unset RUSTUP_HOME is rustup's to name: it may be a wrapper with its own.
if [ -z "${RUSTUP_HOME:-}" ] && command -v rustup >/dev/null 2>&1; then
  RUSTUP_HOME="$(RUSTUP_AUTO_INSTALL=0 rustup show home 2>/dev/null || true)"
fi
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
if ! writable "$RUSTUP_HOME" && { [ "$setup" = 1 ] || has_toolchain "$HOME/.rustup"; }; then
  echo "check-windows-msvc.sh: $RUSTUP_HOME is not this user's to write; using $HOME/.rustup" >&2
  RUSTUP_HOME="$HOME/.rustup"
fi
if ! writable "$CARGO_HOME" && { [ "$setup" = 1 ] || [ -d "$HOME/.cargo" ]; }; then
  echo "check-windows-msvc.sh: $CARGO_HOME is not this user's to write; using $HOME/.cargo" >&2
  CARGO_HOME="$HOME/.cargo"
fi
# Installed by an earlier run into a CARGO_HOME of the caller's own.
if ! command -v rustup >/dev/null 2>&1 && [ -x "$CARGO_HOME/bin/rustup" ]; then PATH="$CARGO_HOME/bin:$PATH"; fi
if command -v rustup >/dev/null 2>&1; then rustup_first; fi

if [ "$setup" = 0 ]; then
  # Else rustup's cargo would fetch a missing toolchain when first run; one
  # older than 1.28.1 does with RUSTUP_AUTO_INSTALL=0 too.
  export RUSTUP_AUTO_INSTALL=0
  if command -v rustup >/dev/null 2>&1 && ! has_toolchain "$RUSTUP_HOME"; then
    echo "check-windows-msvc.sh: rustup has no Rust toolchain ${toolchain:-at all} in $RUSTUP_HOME (run without --no-setup)" >&2
    exit 2
  fi
else
  if command -v rustup >/dev/null 2>&1 && has_toolchain "$RUSTUP_HOME"; then
    # Under the toolchain rust-toolchain.toml pins: rustup reads it from here.
    (cd "$root" && rustup target add "$TARGET" >&2)
    if [ "$clippy" = 1 ]; then (cd "$root" && rustup component add clippy >&2); fi
  else
    install_rust
  fi
  bash "$here/apt-install.sh" "${APT_PACKAGES[@]}" >&2
  if [ "$(xwin_version)" != "$CARGO_XWIN_VERSION" ]; then
    echo "check-windows-msvc.sh: installing cargo-xwin $CARGO_XWIN_VERSION (found: $(xwin_version || true))" >&2
    (cd "$root" && cargo install cargo-xwin --version "=$CARGO_XWIN_VERSION" --locked --force >&2)
  fi
fi

# cargo-xwin makes its own clang-cl link to the first clang on PATH; Debian's
# clang-19 ships clang (and lld-link) here, but no clang-cl.
"$llvm_bin/clang" --version >/dev/null 2>&1 || { echo "check-windows-msvc.sh: no clang in $llvm_bin (Clang 19 or newer; PILL_LLVM_BIN names another folder)" >&2; exit 2; }
clang_major="$("$llvm_bin/clang" -dumpversion 2>/dev/null | cut -d. -f1)"
case "$clang_major" in
  '' | *[!0-9]*) echo "check-windows-msvc.sh: cannot read clang's version in $llvm_bin" >&2; exit 2 ;;
esac
[ "$clang_major" -ge 19 ] || { echo "check-windows-msvc.sh: clang $clang_major in $llvm_bin; MSVC's STL needs 19 or newer" >&2; exit 2; }
found="$(xwin_version || true)"
[ "$found" = "$CARGO_XWIN_VERSION" ] || { echo "check-windows-msvc.sh: cargo-xwin ${found:-missing}, not the pinned $CARGO_XWIN_VERSION (run without --no-setup)" >&2; exit 2; }

if [ "$setup_only" = 1 ]; then
  echo "check-windows-msvc.sh: set up for $TARGET (cargo-xwin $found, clang $clang_major)" >&2
  exit 0
fi

tracked_state() {
  if git -C "$root" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    git -C "$root" status --porcelain --untracked-files=no
  fi
}
before="$(tracked_state)"

echo "== $(cd "$root" && rustc --version) · cargo-xwin $found · clang $clang_major ($llvm_bin) · CRT $XWIN_CRT_VERSION · SDK $XWIN_SDK_VERSION"

failed=()
check() {
  local name=$1 dir=$2; shift 2
  echo "== $name: cargo xwin check --locked --target $TARGET $*"
  if (cd "$dir" && cargo xwin check --locked --target "$TARGET" "$@"); then
    echo "== $name: ok"
  else
    echo "== $name: FAILED"
    failed+=("$name")
  fi
}

lint() {
  local name=$1 dir=$2; shift 2
  echo "== $name: cargo xwin clippy --locked --target $TARGET --no-deps $* -- -D warnings"
  if (cd "$dir" && cargo xwin clippy --locked --target "$TARGET" --no-deps "$@" -- -D warnings); then
    echo "== $name: ok"
  else
    echo "== $name: FAILED"
    failed+=("$name")
  fi
}

pkgs() { local p; for p in "$@"; do printf -- '-p\n%s\n' "$p"; done; }
mapfile -t pill_args < <(pkgs "${PILL_CRATES[@]}")
mapfile -t pill_test_args < <(pkgs "${PILL_TEST_CRATES[@]}")
mapfile -t root_args < <(pkgs "${ROOT_CRATES[@]}")
mapfile -t node_args < <(pkgs "${NODE_CRATES[@]}")

check "pill workspace (${PILL_CRATES[*]})" "$pill" "${pill_args[@]}" --lib --bins
check "pill workspace tests (${PILL_TEST_CRATES[*]})" "$pill" "${pill_test_args[@]}" --tests
check "root workspace (${ROOT_CRATES[*]})" "$root" "${root_args[@]}" --lib --bins
check "root workspace tests (${ROOT_CRATES[*]})" "$root" "${root_args[@]}" --tests
check "node workspace (${NODE_CRATES[*]})" "$pill/crates/node" "${node_args[@]}" --lib --bins --tests
if ! bash "$pill/desktop/scripts/placeholders.sh" --target "$TARGET"; then
  echo "== desktop placeholders: FAILED"
  failed+=("desktop placeholders")
fi
check "desktop workspace (pill-desktop)" "$pill/desktop" --all-targets

if [ "$clippy" = 1 ]; then
  mapfile -t pill_clippy_args < <(pkgs "${PILL_CLIPPY_CRATES[@]}")
  mapfile -t root_clippy_args < <(pkgs "${ROOT_CLIPPY_CRATES[@]}")
  mapfile -t node_clippy_args < <(pkgs "${NODE_CLIPPY_CRATES[@]}")
  lint "pill workspace clippy (${PILL_CLIPPY_CRATES[*]})" "$pill" "${pill_clippy_args[@]}" --lib --bins --tests
  lint "root workspace clippy (${ROOT_CLIPPY_CRATES[*]})" "$root" "${root_clippy_args[@]}" --lib --bins --tests
  lint "node workspace clippy (${NODE_CLIPPY_CRATES[*]})" "$pill/crates/node" "${node_clippy_args[@]}" --lib --bins --tests
  lint "desktop workspace clippy (pill-desktop)" "$pill/desktop" --all-targets
fi

# What cargo-xwin unpacked, by its own list: the pinned CRT and SDK, no other.
done_file="$XWIN_CACHE_DIR/xwin/DONE"
if [ ! -f "$done_file" ]; then
  echo "check-windows-msvc.sh: cargo-xwin left no $done_file; cannot tell which CRT and SDK it used" >&2
  failed+=("pinned CRT/SDK")
elif ! grep -q "^Microsoft\.VC\.$XWIN_CRT_VERSION\.CRT\." "$done_file" \
  || ! grep -q "SDK_${XWIN_SDK_VERSION}_" "$done_file" \
  || [ -n "$(grep -E '^Microsoft\.VC\.[0-9.]+\.CRT\.|SDK_10\.0\.[0-9]+_' "$done_file" | grep -vE "^Microsoft\.VC\.$XWIN_CRT_VERSION\.CRT\.|SDK_${XWIN_SDK_VERSION}_")" ]; then
  echo "check-windows-msvc.sh: cargo-xwin unpacked another CRT or SDK than CRT $XWIN_CRT_VERSION / SDK $XWIN_SDK_VERSION:" >&2
  cat "$done_file" >&2
  failed+=("pinned CRT/SDK")
else
  echo "== CRT $XWIN_CRT_VERSION and SDK $XWIN_SDK_VERSION, as pinned"
fi

after="$(tracked_state)"
if [ "$before" != "$after" ]; then
  echo "check-windows-msvc.sh: the run changed tracked files:" >&2
  diff <(printf '%s\n' "$before") <(printf '%s\n' "$after") >&2 || true
  exit 1
fi

if [ "${#failed[@]}" -gt 0 ]; then
  echo "check-windows-msvc.sh: not green for $TARGET: ${failed[*]}" >&2
  exit 1
fi
echo "check-windows-msvc.sh: green for $TARGET"
