#!/usr/bin/env bash
# Fetches the libkrun named in libkrun.lock, checks its sum, applies pill's
# patches, builds it with block and network devices and nothing pill does not
# use (no GPU, no sound, no init blob), and installs it into <out>:
#
#   <out>/lib/libkrun.so.1       Linux (soname libkrun.so.1)
#   <out>/lib/libkrun.1.dylib    macOS (install name @rpath/libkrun.1.dylib)
#   <out>/lib/libkrun.so | libkrun.dylib   the link-time name
#   <out>/include/libkrun.h
#   <out>/LICENSE-libkrun, <out>/NOTICE-libkrun
#
#   ./libkrun.sh --out <dir> [--cache-dir <dir>]
#   ./libkrun.sh --test      builds nothing: runs the tests pill's patches add
#
# Needs curl, tar, cargo (libkrun builds with stable Rust). libkrun.lock
# pins the source; libkrunfw is not needed: pill boots its own kernel
# (krun_set_kernel), and libkrun loads libkrunfw only when none is given.
#
# --cache-dir (or PILL_LIBKRUN_CACHE_DIR) keeps what a build installed, for
# an internal Redpill build alone: it is taken only when PILL_RELEASE_MODE is
# fast (build-release.sh sets that for an X.Y.Z-redpill.N version alone, and
# passes the cache only then), and never when PILL_BUILD_VERSION names a
# version that is not X.Y.Z-redpill.N. Any other build (reproducible, the
# default, and every stable release) builds libkrun clean and says the cache
# was bypassed. An entry is keyed by the SHA-256 of libkrun.lock, every
# patches/*.patch (name and bytes), this script, the OS and arch, `rustc -vV`
# (its version, LLVM and host triple) and RUSTFLAGS less its
# --remap-path-prefix flags (so PILL_EXTRA_RUSTFLAGS counts, and the
# checkout's own path does not): any of them changing is a miss. An entry is checked before it is used (the files above, the link-time
# name a symlink to the soname, every file's SHA-256 as stored); one that
# fails is rebuilt and replaced. A new entry is written to a mktemp folder in
# the cache and moved into place whole, so a reader never sees half of one.
#
# Sourced, this file defines its helpers and runs nothing (the tests:
# pill/scripts/tests/build-release.sh). PILL_LIBKRUN_LOCK and
# PILL_LIBKRUN_PATCHES stand in for libkrun.lock and patches/ there.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
lock="${PILL_LIBKRUN_LOCK:-$here/libkrun.lock}"
patches="${PILL_LIBKRUN_PATCHES:-$here/patches}"
redpill_re='^[0-9]+\.[0-9]+\.[0-9]+-redpill\.[1-9][0-9]*$'
cache_schema="pill-libkrun-cache 1"

sum() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
sum_stdin() { if command -v sha256sum >/dev/null; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi; }

# The files an install holds, relative to <out>, on this OS: the soname, the
# link-time name (a symlink to it), the header, the licence and the notice.
libkrun_soname() {
  case "$(uname -s)" in
    Linux) echo libkrun.so.1 ;;
    Darwin) echo libkrun.1.dylib ;;
    *) return 1 ;;
  esac
}
libkrun_linkname() {
  case "$(uname -s)" in
    Linux) echo libkrun.so ;;
    Darwin) echo libkrun.dylib ;;
    *) return 1 ;;
  esac
}
libkrun_regular_files() {
  echo "lib/$(libkrun_soname)"
  echo include/libkrun.h
  echo LICENSE-libkrun
  echo NOTICE-libkrun
}

# Whether the cache may be used: PILL_RELEASE_MODE=fast, and no
# PILL_BUILD_VERSION, or a Redpill one. Prints why not, and fails, otherwise.
libkrun_cache_allowed() {
  local mode="${PILL_RELEASE_MODE:-reproducible}" v="${PILL_BUILD_VERSION:-}"
  v="${v#v}"
  if [ "$mode" != fast ]; then echo "PILL_RELEASE_MODE=$mode builds libkrun clean"; return 1; fi
  if [ -n "$v" ] && ! [[ "$v" =~ $redpill_re ]]; then echo "$v is not a Redpill build"; return 1; fi
  return 0
}

# RUSTFLAGS as they shape the code: every flag but --remap-path-prefix
# (=value or a value of its own), one per line.
libkrun_effective_rustflags() {
  printf '%s\n' "${RUSTFLAGS:-}" | tr -s ' \t' '\n\n' \
    | awk 'skip { skip = 0; next } $0 == "--remap-path-prefix" { skip = 1; next } /^--remap-path-prefix=/ { next } NF { print }'
}

# The cache key: one SHA-256 over everything that shapes the build.
libkrun_cache_key() {
  local p rustc_vv
  rustc_vv="$(rustc -vV)" || return 1
  {
    echo "$cache_schema"
    echo "lock $(sum "$lock")"
    for p in "$patches"/*.patch; do
      [ -e "$p" ] || continue
      echo "patch $(basename "$p") $(sum "$p")"
    done
    echo "script $(sum "$here/libkrun.sh")"
    echo "os $(uname -s)"
    echo "arch $(uname -m)"
    echo "rustc"
    printf '%s\n' "$rustc_vv"
    echo "rustflags"
    libkrun_effective_rustflags
  } | sum_stdin
}

# Whether <entry> is a whole, unchanged cache entry of <key>.
libkrun_cache_valid() { # entry key
  local e="$1" f want got link
  [ -d "$e" ] && [ -f "$e/.pill-libkrun-key" ] && [ -f "$e/.pill-libkrun-sums" ] || return 1
  [ "$(cat "$e/.pill-libkrun-key")" = "$2" ] || return 1
  # The names hold no spaces: split on purpose (no process substitution,
  # which needs /dev/fd).
  for f in $(libkrun_regular_files); do
    [ -f "$e/$f" ] && [ ! -L "$e/$f" ] || return 1
    want="$(awk -v f="$f" '$2 == f { print $1 }' "$e/.pill-libkrun-sums")"
    got="$(sum "$e/$f")"
    [ -n "$want" ] && [ "$want" = "$got" ] || return 1
  done
  link="$e/lib/$(libkrun_linkname)"
  [ -L "$link" ] && [ "$(readlink "$link")" = "$(libkrun_soname)" ] || return 1
}

# Copies a checked entry's install into <out>: the named files alone (the
# ones libkrun_cache_valid checked), each copy checked (callers run this in
# an if, where set -e is off).
libkrun_cache_restore() { # entry out
  local e="$1" o="$2"
  mkdir -p "$o/lib" "$o/include" || return 1
  cp -p "$e/lib/$(libkrun_soname)" "$o/lib/" || return 1
  rm -f "$o/lib/$(libkrun_linkname)" || return 1
  cp -pP "$e/lib/$(libkrun_linkname)" "$o/lib/" || return 1
  cp -p "$e/include/libkrun.h" "$o/include/" || return 1
  cp -p "$e/LICENSE-libkrun" "$e/NOTICE-libkrun" "$o/" || return 1
}

# Stores <out>'s install as the entry of <key> in <cache>: built whole in a
# mktemp folder there, then moved into place. An entry already there that
# checks out is kept (another build stored the same); one that does not is
# replaced.
# Every step is checked: callers run this in an if, where set -e is off,
# and an unchecked failure (no temporary folder, a full disk) must never
# write outside the cache or say "stored".
libkrun_cache_store() { # out cache key
  local out="$1" cache="$2" key="$3" tmp="" f entry s
  [ -n "$cache" ] && [ -n "$key" ] || return 1
  entry="$cache/$key"
  mkdir -p "$cache" || return 1
  tmp="$(mktemp -d "$cache/.tmp-$key.XXXXXX")" || return 1
  [ -n "$tmp" ] && [ -d "$tmp" ] || return 1
  mkdir -p "$tmp/lib" "$tmp/include" || { rm -rf "$tmp"; return 1; }
  cp -pP "$out/lib/$(libkrun_soname)" "$out/lib/$(libkrun_linkname)" "$tmp/lib/" || { rm -rf "$tmp"; return 1; }
  cp -p "$out/include/libkrun.h" "$tmp/include/" || { rm -rf "$tmp"; return 1; }
  cp -p "$out/LICENSE-libkrun" "$out/NOTICE-libkrun" "$tmp/" || { rm -rf "$tmp"; return 1; }
  : >"$tmp/.pill-libkrun-sums" || { rm -rf "$tmp"; return 1; }
  for f in $(libkrun_regular_files); do
    s="$(sum "$tmp/$f")" && [ -n "$s" ] || { rm -rf "$tmp"; return 1; }
    echo "$s $f" >>"$tmp/.pill-libkrun-sums" || { rm -rf "$tmp"; return 1; }
  done
  printf '%s\n' "$key" >"$tmp/.pill-libkrun-key" || { rm -rf "$tmp"; return 1; }
  libkrun_cache_valid "$tmp" "$key" || { rm -rf "$tmp"; return 1; }
  if [ -e "$entry" ]; then
    if libkrun_cache_valid "$entry" "$key"; then rm -rf "$tmp"; return 0; fi
    rm -rf "$entry" || { rm -rf "$tmp"; return 1; }
  fi
  mv "$tmp" "$entry" || { rm -rf "$tmp"; return 1; }
  # Another build that moved its own entry in first makes mv put this one
  # inside it: dropped, theirs is the same build.
  rm -rf "${entry:?}/$(basename "$tmp")"
  libkrun_cache_valid "$entry" "$key"
}

# A sourced file stops here: the helpers alone.
if [ "${BASH_SOURCE[0]}" != "$0" ]; then
  return 0
fi

out=""
run_tests=""
cache_dir="${PILL_LIBKRUN_CACHE_DIR:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --out=*) out="${1#--out=}"; shift ;;
    --cache-dir) cache_dir="$2"; shift 2 ;;
    --cache-dir=*) cache_dir="${1#--cache-dir=}"; shift ;;
    --test) run_tests=1; shift ;;
    *) echo "libkrun.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -n "$out$run_tests" ] || { echo "libkrun.sh: --out <dir> is needed" >&2; exit 2; }
[ -z "$out" ] || [ -z "$run_tests" ] || { echo "libkrun.sh: --test builds nothing into --out" >&2; exit 2; }
# shellcheck source=libkrun.lock
. "$lock"

if [ -n "$out" ]; then
  mkdir -p "$out"
  out="$(cd "$out" && pwd)"
fi

key=""
if [ -n "$cache_dir" ] && [ -z "$run_tests" ]; then
  if why="$(libkrun_cache_allowed)"; then
    mkdir -p "$cache_dir"
    cache_dir="$(cd "$cache_dir" && pwd)"
    key="$(libkrun_cache_key)" || { echo "libkrun.sh: rustc -vV failed; no cache key" >&2; exit 1; }
    if libkrun_cache_valid "$cache_dir/$key" "$key"; then
      if libkrun_cache_restore "$cache_dir/$key" "$out"; then
        echo "libkrun.sh: libkrun $LIBKRUN_VERSION from the cache ($key) in $out/lib"
        exit 0
      fi
      echo "libkrun.sh: could not copy the cache entry $key out; building" >&2
    fi
    if [ -e "$cache_dir/$key" ]; then
      echo "libkrun.sh: cache entry $key does not check out; building it again" >&2
    else
      echo "libkrun.sh: cache miss ($key); building" >&2
    fi
  else
    echo "libkrun.sh: cache $cache_dir bypassed: $why" >&2
  fi
fi

# Resolve symlinks (on macOS mktemp -d returns /var/folders/... while Cargo
# canonicalizes to /private/var/folders/...), so --remap-path-prefix matches.
work="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf "$work"' EXIT

curl -fsSL "$LIBKRUN_URL" -o "$work/libkrun.tar.gz"
got="$(sum "$work/libkrun.tar.gz")"
if [ "$got" != "$LIBKRUN_SHA256" ]; then
  echo "libkrun.sh: $LIBKRUN_URL has sum $got, not the pinned $LIBKRUN_SHA256" >&2
  exit 1
fi
mkdir "$work/src"
tar -xzf "$work/libkrun.tar.gz" -C "$work/src" --strip-components=1
grep -q "^FULL_VERSION=$LIBKRUN_VERSION\$" "$work/src/Makefile" || { echo "libkrun.sh: the tarball is not libkrun $LIBKRUN_VERSION" >&2; exit 1; }
# pill's changes, in order (each says why at its top).
for p in "$patches"/*.patch; do
  [ -e "$p" ] || continue
  patch -p1 -s -d "$work/src" < "$p" || { echo "libkrun.sh: $(basename "$p") does not apply to libkrun $LIBKRUN_VERSION" >&2; exit 1; }
done

if [ -n "$run_tests" ]; then
  (cd "$work/src" && CARGO_TARGET_DIR="$work/target" cargo test --locked -p krun-devices --lib --no-default-features --features blk,net -- virtio::vsock::unix)
  exit 0
fi

# Built straight with cargo, not its Makefile: the Makefile fetches a Linux
# sysroot on macOS for the init blob, which pill does not use.
# The same bytes on every rebuild: the build's random folder is remapped out
# (added to whatever RUSTFLAGS build-release.sh set), one codegen unit.
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-0}"
libkrun_ld_flags=""
if [ "$(uname -s)" = Darwin ]; then
  export ZERO_AR_DATE=1
  case " ${RUSTFLAGS:-} " in
    *"-Wl,-S"*) ;;
    *) libkrun_ld_flags="-C link-arg=-Wl,-S -C link-arg=-Wl,-reproducible" ;;
  esac
fi
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$work/src=/libkrun-$LIBKRUN_VERSION --remap-path-prefix=$work=/libkrun-build${libkrun_ld_flags:+ $libkrun_ld_flags}"
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$work/src=/libkrun-$LIBKRUN_VERSION -ffile-prefix-map=$work=/libkrun-build"
export CXXFLAGS="${CXXFLAGS:-} -ffile-prefix-map=$work/src=/libkrun-$LIBKRUN_VERSION -ffile-prefix-map=$work=/libkrun-build"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_INCREMENTAL=0
(cd "$work/src" && CARGO_TARGET_DIR="$work/target" cargo build --release --locked -p libkrun --no-default-features --features blk,net)

mkdir -p "$out/lib" "$out/include"
case "$(uname -s)" in
  Linux)
    install -m 0755 "$work/target/release/libkrun.so" "$out/lib/libkrun.so.1"
    ln -sf libkrun.so.1 "$out/lib/libkrun.so"
    ;;
  Darwin)
    install -m 0755 "$work/target/release/libkrun.dylib" "$out/lib/libkrun.1.dylib"
    install_name_tool -id @rpath/libkrun.1.dylib "$out/lib/libkrun.1.dylib"
    ln -sf libkrun.1.dylib "$out/lib/libkrun.dylib"
    # Signed again by build.sh with the helper's identity (library validation).
    ;;
  *) echo "libkrun.sh: libkrun builds on Linux and macOS" >&2; exit 1 ;;
esac
install -m 0644 "$work/src/include/libkrun.h" "$out/include/libkrun.h"
install -m 0644 "$work/src/LICENSE" "$out/LICENSE-libkrun"
cat > "$out/NOTICE-libkrun" <<NOTICE
libkrun $LIBKRUN_VERSION (https://github.com/libkrun/libkrun, commit $LIBKRUN_COMMIT)
Copyright the libkrun authors (see AUTHORS in its source).
Licensed under the Apache License, Version 2.0 (LICENSE-libkrun).
Modified by pill: the patches in pill/crates/node/vm/krun/patches (virtio-fs looks a name up again on each use; a guest's names stay inside the folders it was given; on macOS an append goes to the file's end; a host that closes its end of a vsock connection is told at once).
Built by pill with: cargo build --release -p libkrun --no-default-features --features blk,net
Source: $LIBKRUN_URL (sha256 $LIBKRUN_SHA256)
NOTICE
if [ -n "$key" ]; then
  if libkrun_cache_store "$out" "$cache_dir" "$key"; then
    echo "libkrun.sh: stored in the cache ($key)"
  else
    echo "libkrun.sh: warning: could not store the build in the cache $cache_dir" >&2
  fi
fi
echo "libkrun.sh: libkrun $LIBKRUN_VERSION in $out/lib"
