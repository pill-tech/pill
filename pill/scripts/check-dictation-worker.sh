#!/usr/bin/env bash
# Runs a built pill-dictation-worker on a Mac against sherpa-onnx's own
# library, in every arch it holds, as the hub does before it keeps one
# (`dictation-worker --check-lib <library>`):
#
#   - the pinned library, as its archive has it, must load. A signed worker
#     proves its entitlement by it: without
#     com.apple.security.cs.disable-library-validation the hardened runtime
#     refuses a library no team signed;
#   - it, or the ONNX Runtime beside it, with one byte more must be refused,
#     as must a link to it. The worker is given up to loading anyone's library
#     but for its own check (pill/crates/dictation-worker/src/pins.rs), and
#     only a Mac runs that check.
#
#   pill/scripts/check-dictation-worker.sh <pill-dictation-worker>...
#
# The archives are the hub's catalog's (resident_runner_catalog in
# pill/crates/proto/src/dictation.rs, to which pill-hub's tests hold the
# worker's pins), downloaded from GitHub and held to its SHA-256s. Between them
# the programs given must hold both of macOS's archs, so nothing here passes
# for having tried one. On Apple silicon x86_64 runs under Rosetta.
#
# release.yml runs it on the built worker, a dry run's too, and on the signed
# ones. tests/check-dictation-worker.sh runs it on stand-ins, off macOS too.
# Needs macOS (arch, lipo) and curl. Runs under /bin/bash 3.2.
set -euo pipefail

[ "$#" -ge 1 ] || { echo "usage: check-dictation-worker.sh <pill-dictation-worker>..." >&2; exit 2; }
fail() { echo "check-dictation-worker.sh: $*" >&2; exit 1; }
for tool in arch lipo curl; do
  command -v "$tool" >/dev/null 2>&1 || { echo "check-dictation-worker.sh: $tool is needed" >&2; exit 2; }
done

catalog="$(cd "$(dirname "$0")/.." && pwd)/crates/proto/src/dictation.rs"
# That function alone: the runners' own catalog is written the same way.
resident() { sed -n '/^pub fn resident_runner_catalog()/,/^}/p' "$catalog"; }
version="$(resident | sed -n 's#^ *const SHERPA: &str = "https:.*/v\([0-9.]*\)";$#\1#p')"
[ -n "$version" ] || fail "no sherpa-onnx version in $catalog"
work="$(mktemp -d "${TMPDIR:-/tmp}/check-dictation-worker.XXXXXX")"
trap 'rm -rf "$work"' EXIT
c_api=libsherpa-onnx-c-api.dylib ort=libonnxruntime.dylib

sha256() { # file
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# The folders the worker is pointed at for an arch, in $work/<arch>: the
# archive's two files in `pinned`, and copies of them, each wrong in one way.
libraries() { # x86_64 | arm64
  local rust="$1" from line flavor want root dir="$work/$1"
  [ ! -d "$dir/pinned" ] || return 0
  [ "$rust" != arm64 ] || rust=aarch64
  from="$(resident | sed -n 's/^ *const SHERPA: &str = "\(https:[^"]*\)";$/\1/p')"
  line="$(resident | sed -n "s/^ *lib(\"macos\", \"$rust\", \"\([a-z0-9-]*\)\", \"dylib\", \"\([0-9a-f]*\)\".*/\1 \2/p")"
  flavor="${line%% *}" want="${line#* }"
  [ -n "$from" ] && [ -n "$flavor" ] && [ "${#want}" -eq 64 ] || fail "no macOS $rust library in $catalog"
  root="sherpa-onnx-${from##*/}-$flavor"
  mkdir -p "$dir/archive"
  curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 --connect-timeout 20 --max-time 300 -o "$dir/archive.tar.bz2" "$from/$root.tar.bz2" \
    || fail "$from/$root.tar.bz2 could not be downloaded"
  [ "$(sha256 "$dir/archive.tar.bz2")" = "$want" ] || fail "$root.tar.bz2 is not the catalog's: its SHA-256 is $(sha256 "$dir/archive.tar.bz2")"
  tar -xf "$dir/archive.tar.bz2" -C "$dir/archive" "$root/lib/$c_api" "$root/lib/$ort"
  mkdir "$dir/linked"
  ln -s "../pinned/$c_api" "$dir/linked/$c_api"
  cp "$dir/archive/$root/lib/$ort" "$dir/linked/"
  for copy in other-c-api other-ort pinned; do
    mkdir "$dir/$copy"
    cp "$dir/archive/$root/lib/$c_api" "$dir/archive/$root/lib/$ort" "$dir/$copy/"
  done
  printf 'x' >>"$dir/other-c-api/$c_api"
  printf 'x' >>"$dir/other-ort/$ort"
}

# One start of it: its exit code in $code, its answer in $said.
answers() { # worker arch folder
  code=0
  said="$(arch "-$2" "$1" dictation-worker --check-lib "$work/$2/$3/$c_api" 2>"$work/err")" || code=$?
}
refuses() { # worker arch folder why
  answers "$1" "$2" "$3"
  case "$code $said" in
    '1 {'*'"ok":false'*) ;;
    *) fail "$1 ($2) did not refuse $3's library: exit $code, ${said:-no answer} $(tail -n 3 "$work/err")" ;;
  esac
  # For its own reason, not one of the loader's.
  case "$said" in *"$4"*) ;; *) fail "$1 ($2) refused $3's library, but not for its own check: $said" ;; esac
}

tried=" "
for worker in "$@"; do
  [ -f "$worker" ] && [ -x "$worker" ] || fail "no program at $worker"
  archs="$(lipo -archs "$worker")" && [ -n "${archs// /}" ] || fail "$worker's archs cannot be read"
  for slice in $archs; do
    case "$slice" in x86_64 | arm64) ;; *) fail "$worker holds $slice, which nothing is pinned for" ;; esac
    libraries "$slice"
    arch "-$slice" /usr/bin/true 2>/dev/null || fail "this Mac runs no $slice program (Apple silicon needs Rosetta for x86_64: softwareupdate --install-rosetta)"
    answers "$worker" "$slice" pinned
    [ "$code" = 0 ] && [ "$said" = "{\"ok\":true,\"version\":\"$version\"}" ] || fail "$worker ($slice) does not load the pinned library: exit $code, ${said:-no answer} $(tail -n 3 "$work/err")"
    refuses "$worker" "$slice" other-c-api "/$c_api is not the file this program is pinned to"
    refuses "$worker" "$slice" other-ort "/$ort is not the file this program is pinned to"
    refuses "$worker" "$slice" linked "/$c_api is a link, not the file itself"
    tried="$tried$slice "
    echo "check-dictation-worker.sh: $worker ($slice) loads the pinned library, and no altered or linked one"
  done
done
for slice in x86_64 arm64; do
  case "$tried" in *" $slice "*) ;; *) fail "none of the programs given holds $slice: it was not tried" ;; esac
done
