#!/usr/bin/env bash
# Builds one platform's release binaries and packs their tarballs, the same
# way in the release job and in the job that rebuilds them to prove the bytes
# match (.github/workflows/release.yml).
#
#   pill/scripts/build-release.sh [--app-dist <dir>] [--libkrun-cache <dir>] <version> <linux|macos|windows> [<app-dist>] <out-dir>
#
#   <app-dist>  the web app's build (client/app/dist), packed into every
#               tarball. --app-dist <dir> (or PILL_PREBUILT_APP_DIST) gives
#               a prebuilt one instead, built once for several builds
#               (pill-redpill-release builds Linux and macOS at once from
#               one): it must hold index.html and assets/, and the
#               positional <app-dist> is then left out (or names the same
#               folder)
#
#   linux    this runner's arch (x86_64 or aarch64). The hub's side
#            (pill/Cargo.toml: pill-hub, pill-dictation-worker, pill-gateway,
#            pill, pill-watchdog, the channel and sandbox plugins) is glibc,
#            <arch>-unknown-linux-gnu: pill-dictation-worker, and pill-hub in
#            its place, dlopen()s glibc libraries. The node's (pill/crates/node: pill-node, pill-shim, pill-printenv) is
#            static musl, <arch>-unknown-linux-musl (node_targets), so it runs
#            on any Linux, a cloud sandbox's or a VPS's: both are checked to
#            be static ELFs (no program interpreter, no NEEDED library),
#            their C and C++ compiled by the Zig pinned in
#            pill/scripts/ci/setup-musl.sh (installed here when it is not
#            already). Nothing built may link libssl or libcrypto (checked
#            after the build); the Isolated VM's helpers (libkrun,
#            pill-vm-krun) stay this runner's glibc
#   macos    aarch64 and x86_64, and universal (lipo) of the two; or one
#            Mac's arch alone (PILL_MACOS_ARCHES, Redpill builds alone)
#   windows  x86_64 (MSVC), cross-built on Linux with cargo-xwin and Clang 19
#            (pins: pill/scripts/ci/check-windows-msvc.sh, whose setup is run
#            here): Redpill releases alone, when asked for
#            (pill-redpill-release --include-windows), never the public
#            stable. Every program, the
#            Isolated VM's (pill/crates/node/vm/krun/build-windows.sh) among
#            them, links the C runtime in (+crt-static): one that imports its
#            DLLs, or whose imports cannot be read, fails the build
#            (check-windows-crt.py, held to llvm-readobj). Beside the tarball
#            it makes the desktop app's installer
#            (pill/scripts/build-windows-desktop.sh):
#            <out-dir>/dist/pill-desktop-v<version>-windows-x86_64.exe, and
#            the SHA-256 of both in pill-v<version>-windows-x86_64.sums. The
#            tarball is a .tar.gz as every other: install.ps1 takes no other
#            name and unpacks it with Windows' own tar.exe
#
# Writes <out-dir>/bin/<arch>/ (the binaries, for the desktop app's sidecars)
# and <out-dir>/dist/pill-v<version>-<os>-<arch>.tar.gz.
#
# Cua Driver (cua-driver, from trycua/cua, MIT) is not
# built: the release pinned in pill/packaging/cua-driver.json is fetched for
# each target, checked against its pinned SHA-256 and put in
# <out-dir>/bin/<arch>/cua/ (pill/scripts/sync-cua-driver.sh --fetch; a warm
# PILL_CUA_CACHE_DIR needs no network), a folder of Pill's own: the tarball's
# cua/, installed to share/pill/cua/, never on PATH beside a person's own
# cua-driver. PILL_CUA_SIGSTORE=require (or 1), as release.yml sets, also has
# cosign (COSIGN, else on PATH) verify each one's Sigstore bundle, and one
# that does not verify is not staged; unset, or off (or 0), the pinned
# SHA-256 alone is checked, which needs no network with a warm cache. The
# bytes are the same either way. On macOS each arch gets upstream's thin program for that arch
# (aarch64-apple-darwin, x86_64-apple-darwin) and universal gets upstream's
# universal program (universal-apple-darwin, never a lipo of the two), each
# signed as the other programs are (macos-sign.sh keeps Cua's own Developer
# ID signature when the build is ad hoc).
#
# On macOS each arch's tarball also carries PillNode.app, the node's own
# app (pill/packaging/macos-node): made from that arch's binaries once
# everything is built (pill/scripts/make-macos-node-app.sh), signed inside
# out (macos-sign.sh --node-app: ad hoc, or the Developer ID in
# PILL_MACOS_SIGN_IDENTITY) and checked (check-macos-app.sh), then checked
# again as packed: unpacked from its tarball (packed_node_app), since
# package.sh sets every file's mode afresh. The Isolated VM's helpers
# outside it are signed with that Developer ID too
# (macos-sign.sh --vm-helpers), and each tarball packed is read back: with a
# Developer ID, every program and library in it, inside PillNode.app and out,
# must carry PillNode.app's (check-macos-signatures.sh), and each
# pill-dictation-worker is run, to load the pinned library and no other
# (check-dictation-worker.sh; it downloads that library). So one identity signs
# it all: a PILL_VM_SIGN_IDENTITY that is not PILL_MACOS_SIGN_IDENTITY, word
# for word, is refused before anything is built, and so are
# PILL_VM_SIGN_TIMESTAMP=none beside PILL_MACOS_SIGN_TIMESTAMP=1 and an arch
# this Mac cannot run.
#
# Determinism: the toolchain is RUSTUP_TOOLCHAIN (pinned by the workflow),
# Cargo.lock is --locked, SOURCE_DATE_EPOCH is the commit's time, the
# checkout, CARGO_HOME and RUSTUP_HOME paths are remapped out of the
# binaries (rustc's, for the host's proc macros too, and the C and C++
# compilers'), std's files are named as rustc names them whether or not the
# rust-src component is installed, cargo builds through a link at one fixed path
# (/tmp/pill-release-src), one codegen unit, no incremental state. The same for
# every os, Windows' desktop app too; its installer is packed by Tauri, whose
# bytes differ from one run to the next around the same files.
#
# Two knobs make an internal Redpill build fast (pill-redpill-release
# --include-macos sets both; neither is taken for a version that is not
# X.Y.Z-redpill.N, so a stable release is always built as above):
#
#   PILL_RELEASE_MODE  reproducible (the default): one codegen unit; or
#                      fast: 16 codegen units, built in parallel, the same
#                      program but not the same bytes from one build to the
#                      next
#   PILL_MACOS_ARCHES  all (the default): aarch64, x86_64 and universal; or
#                      aarch64, or x86_64: that arch alone, and no universal
#                      (macos alone; refused for any other os)
#
# PILL_MACOS_PART builds the macos release in parts, so its two archs compile
# at once on two machines (release.yml). Every version may use it: it is
# always reproducible, and the three tarballs are the ones a build in one go
# makes. It is refused for another os and with either knob above.
#
#   PILL_MACOS_PART=aarch64, or x86_64
#       build-release.sh <version> macos <out-dir>
#       That arch's programs alone, built and signed as ever, no web app
#       needed: bin/<arch>/ and, holding it with its modes,
#       <out-dir>/part/pill-v<version>-macos-<arch>-part.tar. No tarball.
#   PILL_MACOS_PART=join
#       build-release.sh --parts <dir> <version> macos <app-dist> <out-dir>
#       Compiles nothing (no Rust, no secret): takes both archs' parts from
#       <dir>, makes universal (lipo) and each PillNode.app, and packs all
#       three. A part that is missing, or holds anything but files and
#       folders in its own bin/<arch>/ (no link, no device), stops it before
#       it is unpacked; a program missing from one stops package.sh.
#
# --libkrun-cache <dir> (or PILL_LIBKRUN_CACHE_DIR) lets a fast Redpill build
# reuse the libkrun it built before (pill/crates/node/vm/krun/libkrun.sh
# --cache-dir, keyed by its pin, patches, OS, arch and rustc). Any other build
# (reproducible, and so every stable release) never reads it: libkrun is
# built clean.
#
# CARGO_BUILD_JOBS is 3 for a macos build unless it is set (see below); it
# changes how much memory the build takes, never its bytes.
#
# PILL_RELEASE_PLAN_ONLY=1 prints what would be built (the mode, codegen
# units, targets and the node's targets, arches packed, each arch's
# Isolated VM helpers, the path maps rustc and the C and C++ compilers are
# given, on Linux the node's musl compilers and rustflags and the programs
# checked static, the node app, the web app and the libkrun cache) and
# stops before building anything; it installs nothing. The maps name rustc's
# sysroot and commit, so a plan needs the pinned Rust installed, for windows
# too (PILL_MACOS_PART=join's alone needs none).
set -euo pipefail
export LC_ALL=C

usage() { echo "usage: build-release.sh [--app-dist <dir>] [--libkrun-cache <dir>] [--parts <dir>] <version> <os> [<app-dist>] <out-dir>" >&2; exit 2; }
mac_part="${PILL_MACOS_PART:-}"
case "$mac_part" in
  '' | aarch64 | x86_64 | join) ;;
  *) echo "build-release.sh: PILL_MACOS_PART is aarch64, x86_64 or join, not $mac_part" >&2; exit 2 ;;
esac
case "${PILL_CUA_SIGSTORE:-off}" in
  require | 1) cua_sigstore=--require-sigstore ;;
  off | 0) cua_sigstore=--no-sigstore ;;
  *) echo "build-release.sh: PILL_CUA_SIGSTORE is require (or 1) or off (or 0), not $PILL_CUA_SIGSTORE" >&2; exit 2 ;;
esac
parts=""
prebuilt="${PILL_PREBUILT_APP_DIST:-}"
libkrun_cache="${PILL_LIBKRUN_CACHE_DIR:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --app-dist) [ $# -ge 2 ] || usage; prebuilt="$2"; shift 2 ;;
    --libkrun-cache) [ $# -ge 2 ] || usage; libkrun_cache="$2"; shift 2 ;;
    --parts) [ $# -ge 2 ] || usage; parts="$2"; shift 2 ;;
    --) shift; break ;;
    -*) echo "build-release.sh: unknown option $1" >&2; usage ;;
    *) break ;;
  esac
done
if [ "$mac_part" = join ]; then
  [ -n "$parts" ] && [ -d "$parts" ] || { echo "build-release.sh: PILL_MACOS_PART=join needs --parts <dir>, the folder with both archs' parts" >&2; exit 2; }
  parts="$(cd "$parts" && pwd)"
elif [ -n "$parts" ]; then
  echo "build-release.sh: --parts is for PILL_MACOS_PART=join alone" >&2; exit 2
fi
if [ "$mac_part" = aarch64 ] || [ "$mac_part" = x86_64 ]; then
  # One arch's programs: no tarball, so no web app.
  [ -z "$prebuilt" ] && [ "$#" -eq 3 ] || usage
  version="${1#v}" os="$2" app_dist="" out="$3"
elif [ -n "$prebuilt" ]; then
  # A prebuilt web app: a folder that holds a built app, never an empty or
  # half-written one.
  [ -d "$prebuilt" ] || { echo "build-release.sh: --app-dist $prebuilt: no such folder" >&2; exit 2; }
  [ -f "$prebuilt/index.html" ] && [ -d "$prebuilt/assets" ] \
    || { echo "build-release.sh: --app-dist $prebuilt is not a built web app (no index.html and assets/)" >&2; exit 2; }
  prebuilt="$(cd "$prebuilt" && pwd)"
  case "$#" in
    3) version="${1#v}" os="$2" app_dist="$prebuilt" out="$3" ;;
    4)
      version="${1#v}" os="$2" out="$4"
      [ -d "$3" ] && [ "$(cd "$3" && pwd)" = "$prebuilt" ] \
        || { echo "build-release.sh: --app-dist $prebuilt and <app-dist> $3 are two web apps: give one" >&2; exit 2; }
      app_dist="$prebuilt" ;;
    *) usage ;;
  esac
else
  [ "$#" -eq 4 ] || usage
  version="${1#v}" os="$2" app_dist="$3" out="$4"
fi
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/.." && pwd)"
repo="$(cd "$pill/.." && pwd)"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
[ -z "$app_dist" ] || app_dist="$(cd "$app_dist" && pwd)"

# PILL_BUILD_VERSION stamps the binaries with a version of their own (a
# Redpill build's 0.1.1-redpill.1; pill/crates/build_version.rs), and cargo
# takes it from the environment. Given, it is the version being packed, so
# a tarball never holds binaries that say another. Unset, they say
# Cargo.toml's, as always.
if [ -n "${PILL_BUILD_VERSION:-}" ]; then
  [ "${PILL_BUILD_VERSION#v}" = "$version" ] || { echo "build-release.sh: PILL_BUILD_VERSION ${PILL_BUILD_VERSION} is not the version packed, $version" >&2; exit 2; }
  export PILL_BUILD_VERSION="$version"
fi

native() { # a path as rustc writes it
  if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s' "$1"; fi
}

# The fast knobs are a Redpill build's alone, and say exactly what they
# mean: an unknown value stops the build rather than fall back to one.
redpill_re='^[0-9]+\.[0-9]+\.[0-9]+-redpill\.[1-9][0-9]*$'
mode="${PILL_RELEASE_MODE:-reproducible}"
mac_arches="${PILL_MACOS_ARCHES:-all}"
case "$mode" in
  reproducible) codegen_units=1 ;;
  fast) codegen_units=16 ;;
  *) echo "build-release.sh: PILL_RELEASE_MODE is reproducible or fast, not $mode" >&2; exit 2 ;;
esac
case "$mac_arches" in
  all | aarch64 | x86_64) ;;
  *) echo "build-release.sh: PILL_MACOS_ARCHES is all, aarch64 or x86_64, not $mac_arches" >&2; exit 2 ;;
esac
[ "$mac_arches" = all ] || [ "$os" = macos ] || { echo "build-release.sh: PILL_MACOS_ARCHES=$mac_arches is for macos builds alone, not $os" >&2; exit 2; }
if [ "$mode" != reproducible ] || [ "$mac_arches" != all ]; then
  [[ "$version" =~ $redpill_re ]] || { echo "build-release.sh: PILL_RELEASE_MODE=$mode PILL_MACOS_ARCHES=$mac_arches is for a Redpill build alone (X.Y.Z-redpill.N), not $version: every other release is built reproducibly, every arch" >&2; exit 2; }
fi
if [ -n "$mac_part" ]; then
  [ "$os" = macos ] || { echo "build-release.sh: PILL_MACOS_PART=$mac_part is for macos builds alone, not $os" >&2; exit 2; }
  [ "$mode" = reproducible ] && [ "$mac_arches" = all ] || { echo "build-release.sh: PILL_MACOS_PART=$mac_part is one part of a reproducible release of every arch: not with PILL_RELEASE_MODE=$mode PILL_MACOS_ARCHES=$mac_arches" >&2; exit 2; }
fi
# One identity signs a macOS release: check-macos-signatures.sh refuses a
# tarball whose helpers are another's, or lack the app's timestamp. Said here,
# before anything is compiled or notarized, not after.
if [ "$os" = macos ]; then
  mac_identity="${PILL_MACOS_SIGN_IDENTITY:--}"
  [ "${PILL_VM_SIGN_IDENTITY:-$mac_identity}" = "$mac_identity" ] || { echo "build-release.sh: PILL_VM_SIGN_IDENTITY ($PILL_VM_SIGN_IDENTITY) is not PILL_MACOS_SIGN_IDENTITY ($mac_identity; - is ad hoc): one identity signs the whole release. Unset PILL_VM_SIGN_IDENTITY: the Isolated VM's helpers are signed with PILL_MACOS_SIGN_IDENTITY" >&2; exit 2; }
  if [ "$mac_identity" != - ] && [ "${PILL_MACOS_SIGN_TIMESTAMP:-0}" = 1 ] && [ "${PILL_VM_SIGN_TIMESTAMP:-}" = none ]; then
    echo "build-release.sh: PILL_VM_SIGN_TIMESTAMP=none leaves the Isolated VM's helpers without the secure timestamp PILL_MACOS_SIGN_TIMESTAMP=1 gives the rest: unset one of them" >&2; exit 2
  fi
  # The helpers' own builds sign ad hoc; macos-sign.sh --vm-helpers then signs
  # the loose ones as the rest, with a timestamp when PILL_MACOS_SIGN_TIMESTAMP=1
  # asks for one on everything, or PILL_VM_SIGN_TIMESTAMP=1 on these alone (the
  # check lets them have one PillNode.app lacks, never the reverse).
  unset PILL_VM_SIGN_IDENTITY
fi
# The libkrun cache: a fast (so Redpill) build's alone. Asked for by any
# other, it is not read, and the plan says so.
libkrun_cache_use=""
libkrun_cache_said="off"
if [ -n "$libkrun_cache" ]; then
  if [ "$mode" = fast ] && [[ "$version" =~ $redpill_re ]]; then
    case "$libkrun_cache" in /*) libkrun_cache_use="$libkrun_cache" ;; *) libkrun_cache_use="$(pwd)/$libkrun_cache" ;; esac
    libkrun_cache_said="$libkrun_cache_use"
  else
    libkrun_cache_said="bypassed ($mode $version: libkrun is built clean)"
  fi
fi

SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$repo" -c safe.directory='*' log -1 --pretty=%ct)}"
export SOURCE_DATE_EPOCH
# Resolve the short commit SHA once from $repo with safe.directory=* so
# build.rs in pill-hub (PILL_GIT_SHA) and zeron-engine/pill-node (PILL_GIT_SHA)
# embeds the exact same commit even inside containers where cargo runs through
# /tmp/pill-release-src pointing at a workspace owned by a different UID than
# root (which otherwise fails git's dubious-ownership check in build vs rebuild).
if [ -z "${PILL_GIT_SHA+set}" ]; then
  git_sha="$(git -C "$repo" -c safe.directory='*' rev-parse --short=12 HEAD 2>/dev/null || true)"
  if [ -n "$git_sha" ]; then
    export PILL_GIT_SHA="$git_sha"
  fi
fi
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="$codegen_units"
export CARGO_PROFILE_RELEASE_DEBUG=0
# A path's trailing / would keep a map from matching (/root/.cargo/ is no
# prefix of /root/.cargo/registry/...): taken off, / alone kept.
trim_slash() { local p="$1"; while [ "${#p}" -gt 1 ] && [ "${p%/}" != "$p" ]; do p="${p%/}"; done; printf '%s' "$p"; }
# A folder's path with every link in it resolved, though the end of it may not
# be there yet.
physical() {
  local p rest=""
  p="$(trim_slash "$1")"
  while [ ! -d "$p" ]; do rest="/$(basename "$p")$rest"; p="$(dirname "$p")"; done
  p="$(cd "$p" && pwd -P)" || return 1
  printf '%s' "$(trim_slash "${p%/}$rest/")"
}
repo="$(trim_slash "$repo")"
cargo_home="$(trim_slash "${CARGO_HOME:-$HOME/.cargo}")"
rustup_home="$(trim_slash "${RUSTUP_HOME:-$HOME/.rustup}")"
# std's files are /rustc/<commit>/... to rustc, but where they are on disk
# when the optional rust-src component is installed (rust-analyzer's), which
# rustup's map would then name /rustup/toolchains/...: named the first way
# again, so a machine with it makes the bytes of one without. rustc takes the
# last map that matches, so this one goes after rustup's, here and in the
# wrapper below. Asked in $pill, as cargo is run, for the same toolchain; and
# not at all to join parts, which needs no Rust. A plan has rustup install
# none. A windows build asks once Windows' tools are set up, below: that can
# install Rust, or put the pinned one in place of the box's own.
rust_src="" rust_src_as=""
ask_rust_src() {
  local sysroot rustc_commit
  sysroot="$(cd "$pill" && rustc --print sysroot || true)"
  sysroot="$(trim_slash "$sysroot")"
  rustc_commit="$(cd "$pill" && rustc -vV | sed -n 's/^commit-hash: //p' || true)"
  if [ -z "$sysroot" ] || [ -z "$rustc_commit" ]; then
    echo "build-release.sh: rustc does not say its sysroot ('$sysroot') and commit-hash ('$rustc_commit')" >&2
    exit 1
  fi
  rust_src="$sysroot/lib/rustlib/src/rust" rust_src_as="/rustc/$rustc_commit"
}
if [ "${PILL_RELEASE_PLAN_ONLY:-0}" = 1 ]; then
  export RUSTUP_AUTO_INSTALL=0
  [ "$mac_part" = join ] || ask_rust_src
elif [ "$mac_part" != join ] && [ "$os" != windows ]; then
  ask_rust_src
fi
# Cargo hashes a path dependency (its -C metadata, so every symbol name it
# has) by its path relative to the workspace root when the crate is under
# that root, and by its absolute path when it is not. pill-node's workspace
# (pill/crates/node) takes pill/crates/* and the Zeron crates in crates/ by
# path, from outside its root: from another checkout path each of them, and
# pill-node, came out with other names and another layout. So cargo is run
# through a link at one fixed path, the same on every machine (src_link,
# made below), and that path is remapped like the checkout. The desktop app
# (pill/desktop, built here for windows) is such a workspace too.
src_link=/tmp/pill-release-src
# On macOS, Cargo's `strip = "symbols"` runs `strip` after `ld`, so Apple's
# linker hashes pre-strip N_OSO debug map entries (object paths, rustc random
# temp dirs, and mtimes) into LC_UUID before strip drops them, leaving every
# stripped binary identical except its 16-byte LC_UUID (and code signature).
# Suppressing debug stabs at link time (-Wl,-S) with -Wl,-reproducible and
# ZERO_AR_DATE=1 keeps LC_UUID valid (required by macOS 26 dyld and macOS 15+
# Local Network Privacy) and byte-for-byte deterministic across rebuilds.
macos_ld_flags=""
if [ "$os" = macos ]; then
  export ZERO_AR_DATE=1
  macos_ld_flags="-C link-arg=-Wl,-S -C link-arg=-Wl,-reproducible"
fi
set_rustflags() { # with rust-src's map once ask_rust_src has it
  RUSTFLAGS="--remap-path-prefix=$(native "$repo")=/build --remap-path-prefix=$src_link=/build --remap-path-prefix=$(native "$cargo_home")=/cargo --remap-path-prefix=$(native "$rustup_home")=/rustup${rust_src:+ --remap-path-prefix=$(native "$rust_src")=$rust_src_as} ${macos_ld_flags:+$macos_ld_flags }${PILL_EXTRA_RUSTFLAGS:-}"
  export RUSTFLAGS
}
set_rustflags

case "$os" in
  windows) [ "$(uname -s)" = Linux ] || [ "${PILL_RELEASE_PLAN_ONLY:-0}" = 1 ] || { echo "build-release.sh: windows is cross-built on Linux (cargo-xwin), not on $(uname -s)" >&2; exit 2; } ;;
esac
case "$os" in
  linux)
    case "$(uname -m)" in x86_64) linux_arch=x86_64 ;; aarch64 | arm64) linux_arch=aarch64 ;; *) echo "build-release.sh: no linux target for $(uname -m)" >&2; exit 2 ;; esac
    targets=("$linux_arch-unknown-linux-gnu")
    ;;
  macos)
    case "$mac_part:$mac_arches" in
      aarch64:* | x86_64:*) targets=("$mac_part-apple-darwin") ;;
      *:all) targets=(aarch64-apple-darwin x86_64-apple-darwin) ;;
      *) targets=("$mac_arches-apple-darwin") ;;
    esac
    ;;
  windows) targets=(x86_64-pc-windows-msvc) ;;
  *) echo "build-release.sh: os is linux, macos or windows" >&2; exit 2 ;;
esac
# The node's workspace (pill/crates/node: pill-node, pill-shim,
# pill-printenv) is built for a target of its own: on Linux the static musl twin of the hub's (pill-node
# goes into every cloud sandbox and VPS, whatever its libc), elsewhere the
# same. node_targets[i] goes with targets[i].
node_target_of() { # target
  case "$1" in *-unknown-linux-gnu) echo "${1%-gnu}-musl" ;; *) echo "$1" ;; esac
}
node_targets=()
for t in "${targets[@]}"; do node_targets+=("$(node_target_of "$t")"); done

# The C and C++ the build scripts compile through cc-rs (ring, libsqlite3-sys
# and zstd-sys in pill-hub; luau0-src, libgit2-sys, libz-sys, blake3 and
# zstd-sys in pill-node) take the same three maps: cc-rs does not carry
# --remap-path-prefix over from RUSTFLAGS, so __FILE__ and the source paths
# gcc and clang write would name the checkout and the Cargo home.
# -ffile-prefix-map is -fmacro-prefix-map and -fdebug-prefix-map together
# (gcc 8, clang 10). Each map goes in CFLAGS_<target> and CXXFLAGS_<target>,
# which cc-rs adds after its own defaults (-O3, -fPIC, ...) and after any
# CFLAGS, TARGET_CFLAGS or CFLAGS_<target> already set, which are kept
# ahead of it; no Makefile or other compiler sees them. (A CFLAGS_<target> set
# turns off cc-rs's default -Wall -Wextra: warnings alone, the code is the same.)
c_prefix_maps="-ffile-prefix-map=$repo=/build -ffile-prefix-map=$src_link=/build -ffile-prefix-map=$cargo_home=/cargo -ffile-prefix-map=$rustup_home=/rustup"
# On Linux the node's target is musl's, beside the hub's glibc one (which
# the Isolated VM's helpers, libkrun's C among them, are built for too):
# both triples are given the maps, the musl one the Zig toolchain's folder
# too (its headers, as __FILE__ names them).
c_flag_targets=()
musl_dir=""
if [ "$os" = linux ]; then
  musl_dir="$(bash "$here/ci/setup-musl.sh" --dir)"
  c_flag_targets=("${node_targets[@]}")
fi
if [ "$os" != windows ]; then
  for t in "${targets[@]}" ${c_flag_targets[@]+"${c_flag_targets[@]}"}; do
    maps="$c_prefix_maps"
    case "$t" in *-linux-musl) maps="$maps -ffile-prefix-map=$musl_dir=/musl" ;; esac
    for v in CFLAGS CXXFLAGS; do
      var="${v}_${t//-/_}"
      export "$var=${!var:+${!var} }$maps"
    done
  done
else
  # cargo-xwin writes CFLAGS_<target> and CXXFLAGS_<target> itself, over any
  # that are set: its own flags, then CL_FLAGS, which it alone reads. Its
  # compiler is clang-cl, which hands on to Clang what /clang: is before. And
  # the folder Microsoft's headers are unpacked in, as __FILE__ names them:
  # with its links resolved, as cargo-xwin does before it names them.
  xwin_cache="$(physical "${PILL_XWIN_CACHE:-$HOME/.cache/pill-xwin}")"
  export CL_FLAGS="${CL_FLAGS:+$CL_FLAGS }/clang:${c_prefix_maps// -ffile/ /clang:-ffile} /clang:-ffile-prefix-map=$xwin_cache=/xwin"
fi

# Static musl, for the node's Linux programs alone: +crt-static goes in the
# musl target's own rustflags, never in RUSTFLAGS, which the hub's programs
# and the Isolated VM's helpers (vm_helpers: libkrun.so.1, a cdylib, and
# pill-vm-krun, which links it) build with on this runner's glibc. Cargo
# takes one source of flags (RUSTFLAGS before CARGO_TARGET_<T>_RUSTFLAGS),
# so the node's cargo runs without RUSTFLAGS (node_cargo_env) and its
# target's flags carry the same maps; with --target, RUSTFLAGS never reached
# the host's proc macros and build scripts anyway (the RUSTC_WRAPPER below
# remaps those). The C library and start files are the linker's (Zig's
# musl, setup-musl.sh), not rustc's own copies (-C link-self-contained=no):
# both define _start.
node_cargo_env=()
static_bins=()
if [ "$os" = linux ]; then
  target_rustflags="$RUSTFLAGS"
  while [ "${target_rustflags% }" != "$target_rustflags" ]; do target_rustflags="${target_rustflags% }"; done
  for nt in "${node_targets[@]}"; do
    T="$(printf '%s' "${nt//-/_}" | tr '[:lower:]' '[:upper:]')"
    export "CARGO_TARGET_${T}_RUSTFLAGS=$target_rustflags -C target-feature=+crt-static -C link-self-contained=no"
  done
  node_cargo_env=(env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS)
  # What the node's workspace builds, checked static (static_elf).
  # Pill's own helpers the node runs for an integration too (pill-zoho-cliq,
  # pill-dropbox-sign, pill-quickbooks), built for the node's target from the
  # hub's workspace.
  static_bins=(pill-node pill-shim pill-printenv pill-zoho-cliq pill-dropbox-sign pill-quickbooks)
fi
# Windows: the C runtime linked in, and no PDB named in what is shipped. In
# the target's own flags, which cargo-xwin adds its linker's to: RUSTFLAGS
# would take their place, so it is not set.
windows_rustflags() { # takes RUSTFLAGS, as set_rustflags leaves it
  export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static -C link-arg=/DEBUG:NONE ${RUSTFLAGS% }"
  unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
}
[ "$os" != windows ] || windows_rustflags

# GNU tar, as package.sh finds it (gtar on macOS): a part's.
gnu_tar() {
  local t
  for t in tar gtar; do
    # Read whole, then matched: no early-closed pipe under pipefail.
    if [[ "$("$t" --version 2>/dev/null)" == *'GNU tar'* ]]; then echo "$t"; return 0; fi
  done
  echo "build-release.sh: GNU tar is needed (gtar on macOS)" >&2
  return 1
}

# A part's entries, read before it is unpacked: files and folders in
# bin/<arch>/, each once, and nothing else. No build stages a link there.
check_part() { # part arch
  python3 -I - "$1" "bin/$2" <<'PY'
import posixpath, sys, tarfile
path, top = sys.argv[1:]
def bad(why):
    sys.exit(f"build-release.sh: {path} {why}")
try:
    with tarfile.open(path, "r:") as tar:
        members = tar.getmembers()
except (OSError, EOFError, tarfile.TarError) as err:
    bad(f"cannot be read: {err}")
seen = set()
for m in members:
    name = m.name
    if any(ord(c) < 32 or ord(c) == 127 for c in name):
        bad(f"holds a name with a control character: {name!r}")
    if not (name == top or name.startswith(top + "/")) or ".." in name.split("/") or posixpath.normpath(name) != name:
        bad(f"holds something else than {top}/: {name}")
    if not (m.isreg() or m.isdir()):
        bad(f"holds neither a file nor a folder: {name}")
    if name in seen:
        bad(f"holds an entry twice: {name}")
    seen.add(name)
if not any(m.isreg() for m in members):
    bad("holds no file")
PY
}

arch_of() { case "$1" in x86_64-*) echo x86_64 ;; aarch64-*) echo aarch64 ;; esac; }
# The arches packed, one tarball each: every target's, and on macOS with
# both halves built, universal (lipo) of the two.
arches=()
for t in "${targets[@]}"; do arches+=("$(arch_of "$t")"); done
universal=0
if [ "$os" = macos ] && [ "$mac_arches" = all ] && [ "${#targets[@]}" -eq 2 ]; then universal=1; arches+=(universal); fi

# The Isolated VM's helpers built for a target's
# arch, joined by +: libkrun runs on Linux and on Apple silicon (its macOS
# backend is arm64 only), so a Mac's is aarch64's alone; pill-vm-darwin is
# built for each Mac, and pill-vm-net (each VM's network process, Go,
# static) for every one. Windows' libkrun is its own build (WHP).
vm_parts() { # arch
  case "$os" in
    linux) echo "libkrun+net" ;;
    macos) if [ "$1" = aarch64 ]; then echo "libkrun+darwin+net"; else echo "darwin+net"; fi ;;
    windows) echo "libkrun+net" ;;
    *) echo "" ;;
  esac
}

exe=""
[ "$os" = windows ] && exe=".exe"
bins=(pill pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph)
cua_bins=("cua/cua-driver$exe")
# The hub workspace's packages that build those of bins that are Windows'.
windows_pkgs=(pill-plugin pill-hub pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph)

# The node's Linux programs (static_bins) each a static ELF: no program
# interpreter (PT_INTERP) and no shared library it needs (NEEDED), so they
# run on any Linux of their arch, glibc's of any age or musl's (Alpine),
# whatever is installed there. readelf says; without it the build fails
# rather than pass unchecked.
static_elf() { # file...: each a static ELF, or say which is not and fail
  local f bad=0 hdr dyn
  command -v readelf >/dev/null 2>&1 || { echo "build-release.sh: readelf is not here to check that the Linux programs are static" >&2; return 1; }
  for f in "$@"; do
    if [ "$(head -c 4 "$f" | od -An -c | tr -d ' ')" != '177ELF' ]; then
      echo "build-release.sh: ${f##*/} is not an ELF file" >&2; bad=1; continue
    fi
    if ! hdr="$(readelf -lW "$f" 2>&1)" || ! dyn="$(readelf -dW "$f" 2>&1)"; then
      echo "build-release.sh: readelf cannot read ${f##*/}" >&2; bad=1; continue
    fi
    if grep -q '^ *INTERP ' <<<"$hdr"; then
      echo "build-release.sh: ${f##*/} is not static: it asks for a program interpreter ($(sed -n 's/.*Requesting program interpreter: \(.*\)\]/\1/p' <<<"$hdr"))" >&2
      bad=1
    fi
    if grep -q '(NEEDED)' <<<"$dyn"; then
      echo "build-release.sh: ${f##*/} is not static: it needs $(sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' <<<"$dyn" | tr '\n' ' ')" >&2
      bad=1
    fi
  done
  return "$bad"
}

# What cargo built for one target, copied out to be packed in
# $out/bin/<arch>, each of bins found in the first folder that holds it.
# Both workspaces build pill-shim. On Linux the node's programs
# (static_bins) come from the musl target's folders alone: the node's
# first (pill-printenv is its alone, and its static pill-shim wins), then the hub's (pill-zoho-cliq,
# pill-dropbox-sign, pill-quickbooks).
# Never the glibc folder, where the hub's --workspace --bins leaves
# dynamic twins of pill-shim and those helpers (pill-node is the node's
# own workspace's alone, pill/crates/node, so it has none there) that
# static_elf refuses: a dry run whose musl build failed leaves them out,
# as it says, rather than pack a glibc copy and fail. The rest come from
# those folders too, then the glibc one.
# Elsewhere the two are the same target, and the hub's comes first, as
# always.
stage_bins() { # target node-target arch
  local t="$1" nt="$2" a="$3" b dir
  local -a dirs
  mkdir -p "$out/bin/$a"
  for b in "${bins[@]}"; do
    if [ "$os" != linux ]; then
      dirs=("$pill/target/$t/release" "$pill/crates/node/target/$nt/release")
    else
      case " ${static_bins[*]} " in
        *" $b "*) dirs=("$pill/crates/node/target/$nt/release" "$pill/target/$nt/release") ;;
        *) dirs=("$pill/crates/node/target/$nt/release" "$pill/target/$nt/release" "$pill/target/$t/release") ;;
      esac
    fi
    for dir in "${dirs[@]}"; do
      if [ -f "$dir/$b$exe" ]; then cp "$dir/$b$exe" "$out/bin/$a/$b$exe"; break; fi
    done
  done
}

cua_pin="${PILL_CUA_MANIFEST:-$pill/packaging/cua-driver.json}"
if [ "${PILL_RELEASE_PLAN_ONLY:-0}" = 1 ]; then
  echo "mode: $mode"
  echo "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$CARGO_PROFILE_RELEASE_CODEGEN_UNITS"
  [ -z "$mac_part" ] || echo "part: $mac_part"
  echo "targets: ${targets[*]}"
  echo "node-targets: ${node_targets[*]}"
  echo "arches: ${arches[*]}"
  vm=""
  for t in "${targets[@]}"; do
    a="$(arch_of "$t")"
    p="$(vm_parts "$a")"
    [ -z "$p" ] || vm="$vm${vm:+ }$a=$p"
  done
  echo "vm: ${vm:-none}"
  echo "cua-driver: $(jq -r '.tag // "none"' "$cua_pin" 2>/dev/null || echo none)"
  echo "cua-driver provenance: $cua_sigstore"
  if [ "$os" = windows ]; then
    echo "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=$CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS"
    echo "CL_FLAGS=$CL_FLAGS"
    echo "desktop installer: pill-desktop-v$version-windows-x86_64.exe"
  else
    echo "RUSTFLAGS=$RUSTFLAGS"
    for t in "${targets[@]}" ${c_flag_targets[@]+"${c_flag_targets[@]}"}; do
      for v in CFLAGS CXXFLAGS; do var="${v}_${t//-/_}"; echo "$var=${!var}"; done
    done
  fi
  echo "host rustc: the same maps, through RUSTC_WRAPPER (then ${RUSTC_WRAPPER:-${CARGO_BUILD_RUSTC_WRAPPER:-rustc itself}})"
  echo "cargo runs through: $src_link (a link to the checkout)"
  if [ "$os" = linux ]; then
    for nt in "${node_targets[@]}"; do
      T="$(printf '%s' "${nt//-/_}" | tr '[:lower:]' '[:upper:]')"
      var="CARGO_TARGET_${T}_RUSTFLAGS"
      echo "$var=${!var}"
      bash "$here/ci/setup-musl.sh" --env-only "$nt"
    done
    echo "static: ${static_bins[*]} (readelf: no INTERP, no NEEDED)"
  fi
  if [ "$os" = macos ] && { [ -z "$mac_part" ] || [ "$mac_part" = join ]; }; then echo "node app: PillNode.app in ${arches[*]}"; else echo "node app: none"; fi
  if [ -z "$app_dist" ]; then echo "app-dist: none (a part packs no tarball)"
  elif [ -n "$prebuilt" ]; then echo "app-dist: prebuilt $app_dist"; else echo "app-dist: $app_dist"; fi
  echo "libkrun-cache: $libkrun_cache_said"
  exit 0
fi

# Every program for Windows is held to this version once it is built
# (check-windows-crt.py, below): one that would say another is said now.
if [ "$os" = windows ]; then
  stamped="${PILL_BUILD_VERSION:-$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\(.*\)"$/\1/p' "$pill/Cargo.toml")}"
  [ "$stamped" = "$version" ] || { echo "build-release.sh: the Windows programs would say they are $stamped, not $version: set PILL_BUILD_VERSION=$version; nothing was built" >&2; exit 2; }
fi

# Each pill-dictation-worker signed with a Developer ID is run once it is
# packed (check-dictation-worker.sh, below): an arch this Mac cannot run is said
# now, not after the build.
if [ "$os" = macos ] && [ "$mac_identity" != - ] && { [ -z "$mac_part" ] || [ "$mac_part" = join ]; }; then
  for a in "${arches[@]}"; do
    case "$a" in aarch64) slice=arm64 ;; x86_64) slice=x86_64 ;; *) continue ;; esac
    arch "-$slice" /usr/bin/true 2>/dev/null || { echo "build-release.sh: this Mac runs no $slice program, and the signed pill-dictation-worker is run before it is released (Apple silicon needs Rosetta for x86_64: softwareupdate --install-rosetta); nothing was built" >&2; exit 2; }
  done
fi

# Proc macros and build scripts are built for the host, and with --target
# cargo gives the host's rustc no RUSTFLAGS: they were built with the raw
# paths in them. A proc macro (serde_derive, thiserror-impl, clap_derive, ...)
# then hashes differently at each path, its hash goes into the metadata of
# every crate that uses it, and pill-node (thin LTO) came out laid out
# differently from one checkout to another. So every rustc that cargo runs,
# the host's and the targets' alike, is given the same maps by a wrapper,
# which hands on to a RUSTC_WRAPPER (or CARGO_BUILD_RUSTC_WRAPPER) already
# set (sccache). Joining parts runs no rustc.
if [ "$mac_part" != join ]; then
  # No folder, no build: never a trap that removes an empty or unknown path.
  remap_dir="$(mktemp -d "${TMPDIR:-/tmp}/pill-rustc-remap.XXXXXX")" || exit 1
  [ -n "$remap_dir" ] || exit 1
  src_lock="$src_link.lock"
  # --- src_link lock: begin (pill/scripts/tests/build-release.sh runs this
  # block on its own, against a scratch path)
  #
  # One release build at a time on a machine goes through src_link. The lock
  # beside it is a symlink whose target is the holder's pid, made in one
  # step (ln -s fails when it is there). A holder that is gone, or that is
  # this very pid (reused), is stale: that lock is removed if it still names
  # that holder, and taken again in one step. A lock that names no pid is
  # never taken: the build stops and says where to look. Two builds taking
  # over one stale lock at once can both go on (the check and the removal
  # are two steps), so the build checks again, once cargo is done and
  # before anything it built is packed, that the lock is still its own and
  # the link still its checkout's (check_src_link). At the end, a build
  # takes down the lock and the link it made only while the lock still
  # names it: a build that lost its lock leaves both to the build that has
  # them.
  src_lock_held=0 src_link_made=0
  take_src_link() {
    local holder
    if [ -d "$src_lock" ] && [ ! -L "$src_lock" ]; then
      echo "build-release.sh: $src_lock is a folder, not a release build's lock; look at it and remove it if no release build is running" >&2
      return 1
    fi
    if ! ln -sn "$$" "$src_lock" 2>/dev/null; then
      holder="$(readlink "$src_lock" 2>/dev/null || true)"
      case "$holder" in
        '' | *[!0-9]*)
          echo "build-release.sh: $src_lock names no build's pid ('$holder'); look at it and remove it if no release build is running" >&2
          return 1
          ;;
      esac
      if [ "$holder" != "$$" ] && kill -0 "$holder" 2>/dev/null; then
        echo "build-release.sh: another release build (pid $holder, in $src_lock) is building through $src_link; one at a time on a machine (if pid $holder is no release build, remove $src_lock)" >&2
        return 1
      fi
      # Stale: remove that lock if it still names that holder. Another build
      # taking it over at the same moment can remove the lock this one is
      # about to make; check_src_link, after cargo, stops the one that lost.
      if [ "$(readlink "$src_lock" 2>/dev/null || true)" = "$holder" ]; then rm -f "$src_lock"; fi
      if ! ln -sn "$$" "$src_lock" 2>/dev/null; then
        echo "build-release.sh: another release build took $src_lock first; one at a time on a machine" >&2
        return 1
      fi
    fi
    [ "$(readlink "$src_lock" 2>/dev/null || true)" = "$$" ] || { echo "build-release.sh: $src_lock is not this build's" >&2; return 1; }
    src_lock_held=1
    if [ -e "$src_link" ] && [ ! -L "$src_link" ]; then
      echo "build-release.sh: $src_link is there and is not a link; move it away" >&2
      return 1
    fi
    ln -sfn "$repo" "$src_link" || return 1
    src_link_made=1
    [ "$(readlink "$src_link" 2>/dev/null || true)" = "$repo" ] || { echo "build-release.sh: $src_link does not point to $repo" >&2; return 1; }
  }
  # Still this build's: the lock names its pid and the link its checkout.
  # A lock taken over while cargo ran means the link may have pointed to
  # another checkout, so what was built is not packed.
  check_src_link() {
    local holder target
    holder="$(readlink "$src_lock" 2>/dev/null || true)"
    if [ "$src_lock_held" != 1 ] || [ "$holder" != "$$" ]; then
      echo "build-release.sh: $src_lock names '$holder', not this build (pid $$): another release build took it over while this one built through $src_link, so what was built may be another checkout's; not packed, build again" >&2
      return 1
    fi
    target="$(readlink "$src_link" 2>/dev/null || true)"
    if [ "$src_link_made" != 1 ] || [ "$target" != "$repo" ]; then
      echo "build-release.sh: $src_link points to '$target', not $repo: cargo may have built another checkout; not packed, build again" >&2
      return 1
    fi
  }
  # The link only while the lock names this build: one that lost its lock
  # would take down the link another build is building through.
  release_src_link() {
    if [ "$src_lock_held" = 1 ] && [ "$(readlink "$src_lock" 2>/dev/null || true)" = "$$" ]; then
      if [ "$src_link_made" = 1 ] && [ -L "$src_link" ]; then rm -f "$src_link" || true; fi
      rm -f "$src_lock" || true
    fi
    return 0
  }
  # Every removal here is guarded: an EXIT trap under set -e must neither
  # turn a build's exit 0 into a failure nor stop before the lock is gone.
  cleanup() {
    rm -rf "$remap_dir" || true
    release_src_link || true
  }
  # --- src_link lock: end
  trap cleanup EXIT
  cat >"$remap_dir/rustc-remap" <<'RUSTC_REMAP'
#!/bin/sh
# build-release.sh's RUSTC_WRAPPER: "$1" is rustc. Every run that names a
# crate (--crate-name: each compile, and cargo's --print query) gets the
# checkout (and the link cargo runs through), Cargo home, rustup home and
# rust-src remapped, rust-src last as it is inside rustup's; rustc
# -vV goes through as it is. While Windows' tools are set up rust-src is not
# known yet, and has no map: nothing built then is shipped.
case " $* " in
  *" --crate-name "*)
    set -- "$@" "--remap-path-prefix=$PILL_REMAP_REPO=/build" \
      "--remap-path-prefix=$PILL_REMAP_SRC=/build" \
      "--remap-path-prefix=$PILL_REMAP_CARGO_HOME=/cargo" \
      "--remap-path-prefix=$PILL_REMAP_RUSTUP_HOME=/rustup"
    if [ -n "$PILL_REMAP_RUST_SRC" ]; then
      set -- "$@" "--remap-path-prefix=$PILL_REMAP_RUST_SRC=$PILL_REMAP_RUST_SRC_AS"
    fi
    ;;
esac
if [ -n "${PILL_REMAP_INNER_WRAPPER:-}" ]; then exec "$PILL_REMAP_INNER_WRAPPER" "$@"; fi
exec "$@"
RUSTC_REMAP
  chmod +x "$remap_dir/rustc-remap"
  export PILL_REMAP_REPO="$repo" PILL_REMAP_SRC="$src_link" PILL_REMAP_CARGO_HOME="$cargo_home" PILL_REMAP_RUSTUP_HOME="$rustup_home"
  export PILL_REMAP_RUST_SRC="$rust_src" PILL_REMAP_RUST_SRC_AS="$rust_src_as"
  export PILL_REMAP_INNER_WRAPPER="${RUSTC_WRAPPER:-${CARGO_BUILD_RUSTC_WRAPPER:-}}"
  export RUSTC_WRAPPER="$remap_dir/rustc-remap" CARGO_BUILD_RUSTC_WRAPPER="$remap_dir/rustc-remap"
  take_src_link || exit 1
fi
# Where cargo reads the sources from: the link, given as an absolute
# --manifest-path (cargo takes it as it is; a cd into the link would be
# the checkout's own path again).
src="$src_link"

# No crate of OpenSSL's is built at all: TLS is rustls. The lockfiles say so
# before anything is compiled; the Linux programs' links are checked once all
# are built, below.
for lock in "$pill/Cargo.lock" "$pill/crates/node/Cargo.lock" "$pill/desktop/Cargo.lock"; do
  [ -f "$lock" ] || continue
  if grep -Eq '^name = "(openssl-sys|native-tls)"$' "$lock"; then
    echo "build-release.sh: ${lock#"$repo"/} pulls in OpenSSL; every TLS connection goes through rustls:" >&2
    grep -E '^name = "(openssl-sys|native-tls)"$' "$lock" >&2
    exit 1
  fi
done

# Windows' tools: Rust's target, Clang 19, lld and cargo-xwin as the compile
# ratchet sets them up and pins them, then the installer's (makensis, 7z, the
# Tauri CLI release.yml has) and the Go pill-vm-net is built with.
TAURI_CLI_VERSION=2.13.0
if [ "$os" = windows ]; then
  bash "$here/ci/check-windows-msvc.sh" --setup-only
  if [ -r "$HOME/.cargo/env" ]; then
    # shellcheck disable=SC1091 # rustup's own, on a box that installed it
    . "$HOME/.cargo/env"
  fi
  for v in XWIN_VERSION XWIN_CRT_VERSION XWIN_SDK_VERSION; do
    pin="$(sed -n "s/^$v=//p" "$here/ci/check-windows-msvc.sh")"
    [ -n "$pin" ] || { echo "build-release.sh: check-windows-msvc.sh sets no $v" >&2; exit 1; }
    export "$v=$pin"
  done
  export XWIN_ACCEPT_LICENSE=1 XWIN_ARCH=x86_64
  export XWIN_CACHE_DIR="$xwin_cache/vs$XWIN_VERSION-crt$XWIN_CRT_VERSION-sdk$XWIN_SDK_VERSION"
  llvm_bin="${PILL_LLVM_BIN:-/usr/lib/llvm-19/bin}"
  export PATH="$llvm_bin:$PATH" PILL_READOBJ="$llvm_bin/llvm-readobj"
  [ -x "$PILL_READOBJ" ] || { echo "build-release.sh: no llvm-readobj in $llvm_bin to read what the Windows programs import" >&2; exit 1; }
  # The tray's library is Linux's and nothing of it goes to Windows, but the
  # Tauri CLI on Linux asks pkg-config for it whatever it packs, and dies
  # without it once the app is built.
  bash "$here/ci/apt-install.sh" nsis p7zip-full jq python3 pkg-config libayatana-appindicator3-dev >&2
  if [ "$(cargo tauri --version 2>/dev/null | awk '{ print $NF }')" != "$TAURI_CLI_VERSION" ]; then
    cargo install tauri-cli --version "=$TAURI_CLI_VERSION" --locked --force >&2
  fi
  bash "$here/ci/setup-go.sh" >&2
  if ! command -v go >/dev/null 2>&1; then export PATH="$HOME/.local/go/bin:$PATH"; fi
  GOTOOLCHAIN="$(sed -n 's/^toolchain \(go[0-9.]*\)$/\1/p' "$pill/crates/node/vm/net/go.mod")"
  export GOTOOLCHAIN
  # cargo finds what `cargo install` put there; Tauri, which runs cargo-xwin
  # itself, only looks on PATH. Last on it: no toolchain is chosen by this.
  export PATH="$PATH:$cargo_home/bin"
  # Said here, not once every program is built.
  for tool in jq makensis 7z cargo-tauri cargo-xwin go; do
    command -v "$tool" >/dev/null 2>&1 || { echo "build-release.sh: $tool is not on PATH once Windows' tools are set up" >&2; exit 1; }
  done
  pkg-config --exists ayatana-appindicator3-0.1 || { echo "build-release.sh: pkg-config finds no ayatana-appindicator3-0.1, which the Tauri CLI does not pack without on Linux" >&2; exit 1; }
  # The Rust that builds is the one on PATH from here on: its maps, now.
  ask_rust_src
  set_rustflags
  windows_rustflags
  export PILL_REMAP_RUST_SRC="$rust_src" PILL_REMAP_RUST_SRC_AS="$rust_src_as"
fi
if [ "$mac_part" != join ]; then
  rustc --version
  cargo --version
fi
# Antigravity's public installed-app OAuth client secret is built into
# pill-hub from the environment (pill/crates/hub/src/providers.rs), never
# kept in the repository's files: a pill-hub built without it cannot sign a
# new Antigravity account in. A release build without it fails, before
# anything is built; a dry run (PILL_PACKAGE_ALLOW_MISSING=1) or a build
# that says so (PILL_ALLOW_MISSING_PROVIDER_SECRETS=1, e.g. a third party's
# rebuild) goes on, saying what it lacks. The value is never printed.
# provider-secrets-begin
check_provider_secrets() {
  [ -z "${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET:-}" ] || return 0
  if [ "${PILL_ALLOW_MISSING_PROVIDER_SECRETS:-0}" = 1 ] || [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ]; then
    echo "build-release.sh: warning: PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET is not set; this pill-hub cannot sign new Antigravity accounts in" >&2
    return 0
  fi
  echo "build-release.sh: PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET is not set: a release's pill-hub is built with Antigravity's client secret (PILL_ALLOW_MISSING_PROVIDER_SECRETS=1 builds without it); nothing was built" >&2
  return 1
}
# provider-secrets-end
[ "$mac_part" = join ] || check_provider_secrets || exit 1
# Pill's own Telegram app (`api_id`, `api_hash`) is built into pill-node from
# the environment, both or neither (pill/docs/reproducible-builds.md): a
# pill-node without it refuses Telegram's sign-in by QR code or phone (a
# pasted session string still connects). Held to what Antigravity's secret is:
# a release build without it, or with one that does not read as Telegram's,
# fails before anything is built; a dry run or a build that says so goes on,
# saying what it lacks. The values are never printed.
# telegram-app-begin
check_telegram_app() {
  local missing=""
  [ -n "${PILL_TELEGRAM_API_ID:-}" ] || missing="PILL_TELEGRAM_API_ID"
  [ -n "${PILL_TELEGRAM_API_HASH:-}" ] || missing="${missing:+$missing and }PILL_TELEGRAM_API_HASH"
  if [ -n "$missing" ]; then
    missing="$missing not set"
  elif [[ ! "$PILL_TELEGRAM_API_ID" =~ ^[0-9]{3,12}$ || ! "$PILL_TELEGRAM_API_HASH" =~ ^[0-9a-f]{32}$ ]]; then
    missing="PILL_TELEGRAM_API_ID and PILL_TELEGRAM_API_HASH do not read as an api_id and api_hash"
  fi
  [ -n "$missing" ] || return 0
  if [ "${PILL_ALLOW_MISSING_PROVIDER_SECRETS:-0}" = 1 ] || [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ]; then
    echo "build-release.sh: warning: $missing; this pill-node is built without Pill's own Telegram app and cannot sign in to Telegram by QR code or phone" >&2
    return 0
  fi
  echo "build-release.sh: $missing: a release's pill-node is built with Pill's own Telegram app (PILL_ALLOW_MISSING_PROVIDER_SECRETS=1 builds without it); nothing was built" >&2
  return 1
}
# telegram-app-end
[ "$mac_part" = join ] || check_telegram_app || exit 1
# The node's musl targets' C and C++ compilers and linker (Zig; see
# pill/scripts/ci/setup-musl.sh, which installs it once, checked against its
# pin): CC_<t>, CXX_<t>, AR_<t>, RANLIB_<t>, CXXSTDLIB_<t> and
# CARGO_TARGET_<T>_LINKER, scoped to the musl target alone (the hub's glibc
# target keeps the system's cc).
if [ "$os" = linux ]; then
  for nt in "${node_targets[@]}"; do
    musl_env="$(bash "$here/ci/setup-musl.sh" --env "$nt")" || { echo "build-release.sh: no musl C and C++ compiler for $nt (pill/scripts/ci/setup-musl.sh)" >&2; exit 1; }
    while IFS= read -r kv; do
      case "$kv" in [A-Z]*=*) export "${kv?}" ;; esac
    done <<<"$musl_env"
  done
fi
# Joining parts builds no target: each part's bin/<arch>/ is put where its
# build would have left it.
build_targets=("${targets[@]}")
if [ "$mac_part" = join ]; then
  build_targets=()
  for t in "${targets[@]}"; do
    a="$(arch_of "$t")"
    part="$parts/pill-v$version-macos-$a-part.tar"
    [ -f "$part" ] || { echo "build-release.sh: no $a part to join: $part is not there" >&2; exit 1; }
    check_part "$part" "$a" || exit 1
    # And as the GNU tar that unpacks it reads it: Python's stops, saying
    # nothing, at a header that is none.
    "$(gnu_tar)" -tf "$part" >/dev/null || { echo "build-release.sh: $part: GNU tar cannot read it whole" >&2; exit 1; }
    rm -rf "${out:?}/bin/$a"
    "$(gnu_tar)" --no-same-owner -xpf "$part" -C "$out"
  done
fi
# With a job a CPU, the one rustc that compiles pill-hub reached 14.2 GiB on a
# Mac and its resource guard stopped the build; at 3 jobs it peaked at some
# 9.7 GiB. A CARGO_BUILD_JOBS the caller set is kept.
if [ "$os" = macos ]; then export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"; fi
i=0
for t in ${build_targets[@]+"${build_targets[@]}"}; do
  nt="${node_targets[$i]}"
  i=$((i + 1))
  # rustup adds the targets; a toolchain installed without rustup (the Home
  # Sandbox's pill-rust) must hold them already.
  for want in "$t" "$nt"; do
    if command -v rustup >/dev/null 2>&1; then
      rustup target add "$want" >/dev/null
    elif [ ! -d "$(rustc --print sysroot)/lib/rustlib/$want" ]; then
      echo "build-release.sh: no rustup, and this toolchain has no $want" >&2
      exit 1
    fi
  done
  # pill/Cargo.toml uses lto=false: CGU=16 was bit-for-bit reproducible on
  # rustc 1.100.1 (identical SHA-256 across independent checkouts; not
  # checked again on 1.101.0) and keeps pill-hub peak RSS at ~9.4-10.5 GiB
  # instead of >16 GiB OOM on public 16 GB Linux runners at CGU=1. Cap Linux
  # builds at 3 jobs below 24 GiB so pill-hub never shares 16 GB RAM with
  # more peers (macOS: above).
  # pill-node (lto="thin", below) keeps
  # CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$codegen_units (1).
  (
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
    if [ "$os" = linux ]; then
      mem_kb=$(awk '/^MemTotal:/{print $2}' /proc/meminfo 2>/dev/null || echo 0)
      if [ "${mem_kb:-0}" -lt 25165824 ]; then export CARGO_BUILD_JOBS=3; fi
    fi
    # Apple ld-prime on Xcode 15-16 (ld-10xx/ld-11xx, FB20884404, fixed in
    # Xcode 26.4) orders arm64 branch islands (>128 MiB __TEXT,__text, hit by
    # pill-hub at CGU=16) nondeterministically even with -Wl,-reproducible.
    # Fall back to ld64 (-Wl,-ld_classic) for the hub workspace on
    # aarch64-apple-darwin when present on Xcode 15-16; Xcode 26.4+ / 27 fixed
    # ld-prime and removed -ld_classic.
    if [ "$t" = aarch64-apple-darwin ]; then
      ld_v="$(ld -v 2>&1 || true)"
      # Here-strings: a pipe grep -q closes early reads as no match under
      # pipefail, and two builds could then link differently.
      if grep -qE 'PROJECT:(ld|dyld)-(10|11)[0-9]{2}\.' <<<"$ld_v"; then
        ld_classic_v="$(ld -ld_classic -v 2>&1 || true)"
        if grep -q 'PROJECT:ld64-' <<<"$ld_classic_v"; then
          export RUSTFLAGS="$RUSTFLAGS -C link-arg=-Wl,-ld_classic"
        fi
      fi
    fi
    # Windows: the packages whose programs are shipped, alone (the others,
    # the maintainers' own tools among them, are not built for it).
    if [ "$os" = windows ]; then
      pkgs=()
      for p in "${windows_pkgs[@]}"; do pkgs+=(-p "$p"); done
      cd "$pill" && exec cargo xwin build --release --locked --target "$t" "${pkgs[@]}" --bins --manifest-path "$src/pill/Cargo.toml"
    fi
    # Without pill-workspace-hack (.config/hakari.toml): picked, it would give
    # these programs the features only tests ask for.
    (cd "$pill" && cargo build --release --locked --target "$t" --workspace --exclude pill-workspace-hack --bins --manifest-path "$src/pill/Cargo.toml")
  )
  node_built=1
  if [ "$os" = windows ]; then
    (cd "$pill" && cargo xwin build --release --locked --target "$nt" --bins --manifest-path "$src/pill/crates/node/Cargo.toml") || node_built=0
  elif ! (cd "$pill" && ${node_cargo_env[@]+"${node_cargo_env[@]}"} cargo build --release --locked --target "$nt" --bins --manifest-path "$src/pill/crates/node/Cargo.toml"); then
    node_built=0
  fi
  if [ "$node_built" = 0 ]; then
    # A dry run packs what builds; a release needs every program.
    [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] || exit 1
    echo "build-release.sh: warning: pill-node's workspace does not build for $nt; left out (dry run)" >&2
  fi
  # The node's helpers from the hub's workspace (pill-zoho-cliq,
  # pill-dropbox-sign, pill-quickbooks), built for the node's own target:
  # static on Linux, as pill-node is.
  if [ "$nt" != "$t" ]; then
    if ! (cd "$pill" && ${node_cargo_env[@]+"${node_cargo_env[@]}"} cargo build --release --locked --target "$nt" -p pill-plugin --bin pill-zoho-cliq --bin pill-dropbox-sign --bin pill-quickbooks --manifest-path "$src/pill/Cargo.toml"); then
      [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] || exit 1
      echo "build-release.sh: warning: pill-zoho-cliq, pill-dropbox-sign and pill-quickbooks do not build for $nt; left out (dry run)" >&2
    fi
  fi
  # Before what cargo built is copied out to be packed.
  check_src_link || exit 1
  a="$(arch_of "$t")"
  stage_bins "$t" "$nt" "$a"
  # The node's Linux programs static, each one built (a dry run packs what
  # built).
  if [ "$os" = linux ]; then
    built=()
    for b in "${static_bins[@]}"; do [ ! -f "$out/bin/$a/$b" ] || built+=("$out/bin/$a/$b"); done
    if [ "${#built[@]}" -gt 0 ]; then
      static_elf "${built[@]}" || exit 1
      echo "build-release.sh: ${built[*]##*/} for $nt: static (no INTERP, no NEEDED)"
    fi
  fi
  # Cua Driver, pinned and checked, in Pill's own cua/ folder.
  if ! PILL_CUA_MANIFEST="$cua_pin" bash "$here/sync-cua-driver.sh" --fetch --target "$t" --out-dir "$out/bin/$a/cua" "$cua_sigstore"; then
    [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] || { echo "build-release.sh: could not stage cua-driver for $t (pill/packaging/cua-driver.json)" >&2; exit 1; }
    echo "build-release.sh: warning: cua-driver is not staged for $t; left out (dry run)" >&2
  fi
  # Signed as dev.pill.<name> (scripts/macos-sign.sh), so a privacy grant
  # (Full Disk Access for pill-node) outlives the build. Ad hoc unless
  # PILL_MACOS_SIGN_IDENTITY names a Developer ID: the same bytes on every
  # build, as the job that rebuilds a release needs.
  if [ "$os" = macos ]; then
    signed=()
    for b in "${bins[@]}" "${cua_bins[@]}"; do [ -f "$out/bin/$a/$b" ] && signed+=("$out/bin/$a/$b"); done
    bash "$here/macos-sign.sh" "${signed[@]}"
  fi
done

# The Isolated VM's helpers, as vm_parts says for each target (the plan
# prints the same). On Linux, libkrun is built on this runner's own arch,
# the one target.
goarch() { case "$1" in x86_64) echo amd64 ;; aarch64) echo arm64 ;; esac; }
vm_helpers() {
  local krun="$pill/crates/node/vm/krun" net="$pill/crates/node/vm/net" a t parts goos
  for t in "${targets[@]}"; do
    a="$(arch_of "$t")"
    parts="+$(vm_parts "$a")+"
    case "$os$parts" in windows*+libkrun+*)
      # libkrun's own build for Windows: its DLLs beside the helper, where
      # Windows looks for them, and its notices in lib/ as elsewhere.
      mkdir -p "$out/libkrun/$a" "$out/bin/$a/lib"
      bash "$krun/build-windows.sh" --out "$out/libkrun/$a" || return 1
      cp "$out/libkrun/$a/pill-vm-krun.exe" "$out/libkrun/$a/krun.dll" "$out/libkrun/$a/libkrunfw.dll" "$out/bin/$a/" || return 1
      cp "$out/libkrun/$a/LICENSE-libkrun" "$out/libkrun/$a/NOTICE-libkrun" "$out/bin/$a/lib/" || return 1
      parts="+net+" ;;
    esac
    case "$parts" in *+libkrun+*)
      # Never an inherited cache (--cache-dir alone, and for a fast
      # Redpill build alone), and never libkrun.sh's test stand-ins for
      # its pin and patches: a release builds the libkrun.lock and
      # patches/ of this checkout.
      if [ -n "$libkrun_cache_use" ]; then
        env -u PILL_LIBKRUN_CACHE_DIR -u PILL_LIBKRUN_LOCK -u PILL_LIBKRUN_PATCHES PILL_RELEASE_MODE="$mode" \
          bash "$krun/libkrun.sh" --out "$out/libkrun/$a" --cache-dir "$libkrun_cache_use"
      else
        env -u PILL_LIBKRUN_CACHE_DIR -u PILL_LIBKRUN_LOCK -u PILL_LIBKRUN_PATCHES PILL_RELEASE_MODE="$mode" \
          bash "$krun/libkrun.sh" --out "$out/libkrun/$a"
      fi
      if [ "$os" = macos ]; then
        bash "$krun/build.sh" --out "$out/bin/$a" --libkrun "$out/libkrun/$a" --target "$t"
      else
        bash "$krun/build.sh" --out "$out/bin/$a" --libkrun "$out/libkrun/$a"
      fi ;;
    esac
    case "$parts" in *+darwin+*) PILL_VM_DARWIN_ARCH="$a" bash "$pill/crates/node/vm/darwin/build.sh" --out "$out/bin/$a" ;; esac
    case "$parts" in *+net+*)
      case "$os" in macos) goos=darwin ;; windows) goos=windows ;; *) goos=linux ;; esac
      bash "$net/build.sh" --out "$out/bin/$a" --goos "$goos" --goarch "$(goarch "$a")" ;;
    esac
  done
}
if [ "$mac_part" != join ] && ! vm_helpers; then
  [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] || exit 1
  echo "build-release.sh: warning: the Isolated VM's helpers did not build; left out (dry run)" >&2
fi
# With a Developer ID, the helpers are signed with it as the other programs
# are; ad hoc, each keeps the signature its build gave it. Never left out for
# want of one: a dry run fails here too.
if [ "$os" = macos ] && [ "$mac_part" != join ]; then
  for t in "${targets[@]}"; do
    [ ! -d "$out/bin/$(arch_of "$t")" ] || bash "$here/macos-sign.sh" --vm-helpers "$out/bin/$(arch_of "$t")"
  done
fi
# pill-vm-net's notices also go in lib/, beside libkrun's licence: the
# desktop app's bundle takes its licence files from lib/
# (pill/desktop/tauri.<os>.conf.json), which the release workflow stages whole.
for t in "${targets[@]}"; do
  a="$(arch_of "$t")"
  if [ -d "$out/bin/$a/lib" ] && [ -f "$out/bin/$a/LICENSES-pill-vm-net.txt" ]; then
    cp "$out/bin/$a/LICENSES-pill-vm-net.txt" "$out/bin/$a/lib/LICENSES-pill-vm-net.txt"
  fi
done

# One arch's part ends here: its programs, with their modes (a workflow's
# artifact keeps none), for PILL_MACOS_PART=join.
if [ "$mac_part" = aarch64 ] || [ "$mac_part" = x86_64 ]; then
  mkdir -p "$out/part"
  COPYFILE_DISABLE=1 "$(gnu_tar)" --exclude='._*' --sort=name --format=pax --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
    --pax-option=exthdr.name=%d/PaxHeaders/%f,delete=atime,delete=ctime \
    -C "$out" -cf "$out/part/pill-v$version-macos-$mac_part-part.tar" "bin/$mac_part"
  echo "build-release.sh: $out/part/pill-v$version-macos-$mac_part-part.tar"
  exit 0
fi

# No Linux program or library links the system's OpenSSL, so a release runs
# where no libssl is installed: every ELF file built (the programs, static
# already, and the VM's helpers, libkrun and Cua Driver, which are not),
# checked by ldd, or by readelf's NEEDED where there is no ldd. With
# neither, the build fails rather than pass unchecked.
if [ "$os" = linux ]; then
  if command -v ldd >/dev/null 2>&1; then links() { ldd "$1" 2>&1 || true; }
  elif command -v readelf >/dev/null 2>&1; then links() { readelf -d "$1" 2>&1 || true; }
  else echo "build-release.sh: neither ldd nor readelf is here to check that nothing links OpenSSL" >&2; exit 1
  fi
  checked=0
  for f in "$out/bin/$(arch_of "${targets[0]}")"/* "$out/bin/$(arch_of "${targets[0]}")"/lib/* "$out/bin/$(arch_of "${targets[0]}")"/cua/*; do
    [ -f "$f" ] && [ ! -L "$f" ] || continue
    [ "$(head -c 4 "$f" | od -An -c | tr -d ' ')" = '177ELF' ] || continue
    linked="$(links "$f")"
    if grep -Eq 'lib(ssl|crypto)\.so' <<<"$linked"; then
      echo "build-release.sh: ${f#"$out"/} links OpenSSL; every TLS connection goes through rustls:" >&2
      grep -E 'lib(ssl|crypto)\.so' <<<"$linked" >&2
      exit 1
    fi
    checked=$((checked + 1))
  done
  echo "build-release.sh: none of $checked programs and libraries links libssl or libcrypto"
fi

if [ "$universal" = 1 ]; then
  mkdir -p "$out/bin/universal"
  for b in "${bins[@]}"; do
    if [ -f "$out/bin/aarch64/$b" ] && [ -f "$out/bin/x86_64/$b" ]; then
      lipo -create -output "$out/bin/universal/$b" "$out/bin/aarch64/$b" "$out/bin/x86_64/$b"
      bash "$here/macos-sign.sh" "$out/bin/universal/$b"
    fi
  done
  # pill-vm-darwin and pill-vm-net for both; libkrun's helper is Apple
  # silicon's alone (an Intel Mac's pill-node never asks for it). lipo
  # drops each half's signature: the universal file is signed again, ad hoc
  # here, then with the Developer ID when there is one (--vm-helpers, below).
  if [ -f "$out/bin/aarch64/pill-vm-darwin" ] && [ -f "$out/bin/x86_64/pill-vm-darwin" ]; then
    lipo -create -output "$out/bin/universal/pill-vm-darwin" "$out/bin/aarch64/pill-vm-darwin" "$out/bin/x86_64/pill-vm-darwin"
    codesign --force --options runtime --sign - --entitlements "$pill/crates/node/vm/darwin/pill-vm-darwin.entitlements" "$out/bin/universal/pill-vm-darwin"
  fi
  if [ -f "$out/bin/aarch64/pill-vm-net" ] && [ -f "$out/bin/x86_64/pill-vm-net" ]; then
    lipo -create -output "$out/bin/universal/pill-vm-net" "$out/bin/aarch64/pill-vm-net" "$out/bin/x86_64/pill-vm-net"
    codesign --force --options runtime --sign - "$out/bin/universal/pill-vm-net"
    cp "$out/bin/aarch64/LICENSES-pill-vm-net.txt" "$out/bin/universal/LICENSES-pill-vm-net.txt"
  fi
  # Cua Driver: each arch's is upstream's thin program for that arch, so the
  # universal one is upstream's universal program, as pinned (never lipo:
  # that would drop Cua's own signature, which ad hoc signing keeps).
  if [ -f "$out/bin/aarch64/cua/cua-driver" ] || [ -f "$out/bin/x86_64/cua/cua-driver" ]; then
    if PILL_CUA_MANIFEST="$cua_pin" bash "$here/sync-cua-driver.sh" --fetch --target universal-apple-darwin --out-dir "$out/bin/universal/cua" "$cua_sigstore"; then
      bash "$here/macos-sign.sh" "${cua_bins[@]/#/$out/bin/universal/}"
    else
      [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] || { echo "build-release.sh: could not stage cua-driver for universal-apple-darwin (pill/packaging/cua-driver.json)" >&2; exit 1; }
      echo "build-release.sh: warning: cua-driver is not staged for universal; left out (dry run)" >&2
    fi
  fi
  if [ -f "$out/bin/aarch64/pill-vm-krun" ]; then
    cp "$out/bin/aarch64/pill-vm-krun" "$out/bin/universal/pill-vm-krun"
    cp -R "$out/bin/aarch64/lib" "$out/bin/universal/lib"
  fi
  bash "$here/macos-sign.sh" --vm-helpers "$out/bin/universal"
fi

# PillNode.app, for each arch packed, from that arch's finished binaries.
if [ "$os" = macos ]; then
  for a in "${arches[@]}"; do
    if [ -f "$out/bin/$a/pill-node" ] && [ -f "$out/bin/$a/cua/cua-driver" ]; then
      bash "$here/make-macos-node-app.sh" "$out/bin/$a" "$out/bin/$a" --version "$version"
      bash "$here/macos-sign.sh" --node-app "$out/bin/$a/PillNode.app"
      # Notarized and stapled before it is packed, when it is signed with a
      # Developer ID and notary credentials are set (PILL_MACOS_NOTARY_PROFILE,
      # APPLE_API_KEY); else left as signed (an ad hoc build is never sent).
      if [ -n "${PILL_MACOS_NOTARY_PROFILE:-}${APPLE_API_KEY:-}" ] && [ "${PILL_MACOS_SIGN_IDENTITY:--}" != "-" ]; then
        bash "$here/macos-notarize.sh" "$out/bin/$a/PillNode.app"
      fi
      bash "$here/check-macos-app.sh" "$out/bin/$a/PillNode.app" >/dev/null || { echo "build-release.sh: $a's PillNode.app is not laid out as it should be" >&2; exit 1; }
    else
      [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] || { echo "build-release.sh: no PillNode.app for $a: pill-node or Cua Driver was not built" >&2; exit 1; }
      echo "build-release.sh: warning: no PillNode.app for $a; left out (dry run)" >&2
    fi
  done
fi

# Nothing for Windows needs a C runtime DLL: what was built, and Cua Driver,
# which was not. And each program built says that Pill made it, what it is and
# that it is of this version (pill/crates/win_versioninfo.rs).
if [ "$os" = windows ]; then
  python3 -I "$here/check-windows-crt.py" --readobj "$PILL_READOBJ" --check-versioninfo --expected-version "$version" "$out/bin/x86_64" || exit 1
fi

# PillNode.app checked again as packed: package.sh copies the app and sets
# every file's mode afresh, so the check above, of the app before packing,
# says nothing of what a Mac unpacks (0.1.1-redpill.35's pill-zoho-cliq
# passed it and shipped 0644). The packed tarball's app is unpacked into a
# folder of its own, removed whether it passes or not, and checked whole by
# check-macos-app.sh: every program and dylib in it executable, Contents/MacOS
# Mach-O alone, its Info.plist. A failure says what tar or the check said
# (never kept in a file: the disk may be what is full), and the tarball is
# removed (refuse_tarballs, below).
packed_node_app() { # tarball: its PillNode.app checked as unpacked, or say why and fail
  local tarball="$1" top dir said rc=0
  top="$(basename "$tarball" .tar.gz)"
  # No folder, no check: never a removal of an empty or unknown path.
  dir="$(mktemp -d "${TMPDIR:-/tmp}/pill-packed-node-app.XXXXXX")" || return 1
  [ -n "$dir" ] && [ -d "$dir" ] || return 1
  mkdir -p "$dir/x"
  if ! said="$(tar -xzf "$tarball" -C "$dir/x" "$top/PillNode.app" 2>&1)" || [ ! -d "$dir/x/$top/PillNode.app" ]; then
    printf '%s\n' "${said:-tar said nothing}" | tail -n 20 | sed "s#^#build-release.sh: ${tarball##*/}: #" >&2
    echo "build-release.sh: no PillNode.app could be unpacked from ${tarball##*/} to check (above)" >&2
    rc=1
  elif ! said="$(bash "$here/check-macos-app.sh" "$dir/x/$top/PillNode.app" 2>&1)"; then
    # All but what passed: its FAIL lines, wherever they came, and any other.
    printf '%s\n' "$said" | { grep -v '^ok   ' || true; } | sed "s#^#build-release.sh: ${tarball##*/}: #" >&2
    echo "build-release.sh: ${tarball##*/} packs PillNode.app wrong: as unpacked it fails check-macos-app.sh" >&2
    rc=1
  fi
  rm -rf "$dir" || true
  return "$rc"
}

# A tarball that package.sh fails on (it writes straight to the final name, so
# half of one may be there) or that fails a check is removed, so no later
# `pill-redpill-release --dist` takes it; and with it those packed before it
# whose dictation workers are still to be run (below), as they never will be.
workers=() unrun=()
refuse_tarballs() { # <tarball>...: removed, with those in unrun, and the build stops
  rm -f "$@" ${unrun[@]+"${unrun[@]}"}
  exit 1
}
for a in "${arches[@]}"; do
  tarball="$out/dist/pill-v$version-$os-$a.tar.gz"
  bash "$here/package.sh" "$version" "$os" "$a" "$out/bin/$a" "$app_dist" "$out/dist" || refuse_tarballs "$tarball"
  if [ "$os" = macos ] && [ -d "$out/bin/$a/PillNode.app" ]; then
    packed_node_app "$tarball" || refuse_tarballs "$tarball"
  fi
  # What is shipped, not what was signed: with a Developer ID, no program or
  # library left ad hoc or another's, beside PillNode.app or inside it.
  if [ "$os" = macos ] && [ "${PILL_MACOS_SIGN_IDENTITY:--}" != "-" ] && [ -d "$out/bin/$a/PillNode.app" ]; then
    bash "$here/check-macos-signatures.sh" "$tarball" || refuse_tarballs "$tarball"
    # The very file packed. One a dry run could not build is not there to run.
    if [ -f "$out/bin/$a/pill-dictation-worker" ] || [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" != 1 ]; then
      workers+=(--arch "$a" "$out/bin/$a/pill-dictation-worker") unrun+=("$tarball")
    fi
  fi
done
# And that its signature lets each dictation worker do its work, and no more:
# each in the very archs its tarball is named for. One run for them all, so
# one that fails takes every tarball it was for with it.
[ "${#workers[@]}" -eq 0 ] || bash "$here/check-dictation-worker.sh" "${workers[@]}" || refuse_tarballs

# The desktop app's installer, around the same programs.
if [ "$os" = windows ]; then
  tarball="pill-v$version-windows-x86_64.tar.gz" installer="pill-desktop-v$version-windows-x86_64.exe"
  rm -f "$out/dist/$installer"
  if ! PILL_SRC_LINK="$src_link" bash "$here/build-windows-desktop.sh" "$version" "$out/bin/x86_64" "$app_dist" "$out/dist"; then
    [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] || exit 1
    echo "build-release.sh: warning: no Windows installer; left out (dry run)" >&2
  fi
  # Pill.exe was built through the link as well.
  check_src_link || { rm -f "$out/dist/$installer"; exit 1; }
  (
    cd "$out/dist"
    echo "# updates from ${PILL_DESKTOP_RELEASES_BASE:-https://releases.pill.dev}"
    sha256sum "$tarball"
    [ ! -f "$installer" ] || sha256sum "$installer"
  ) >"$out/dist/pill-v$version-windows-x86_64.sums"
  cat "$out/dist/pill-v$version-windows-x86_64.sums"
fi
