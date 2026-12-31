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
#   pill/scripts/check-dictation-worker.sh [--as <user>] --arch <aarch64|x86_64|universal> <pill-dictation-worker>... [--arch ...]...
#
# --arch is what the files after it, up to the next one, must hold: that arch
# alone, or both for universal. Each file is held to its own, whatever the
# others hold, and all of them before any is started. On Apple silicon x86_64
# runs under Rosetta.
#
# The archives are the hub's catalog's (resident_runner_catalog in
# pill/crates/proto/src/dictation.rs, to which pill-hub's tests hold the
# worker's pins), downloaded from GitHub, once an arch, and held to its SHA-256s.
#
# The library is not Pill's code. So a worker is started with an empty
# environment, as the hub starts it: nothing of the caller's, where a build's
# secrets may be. It still runs as the caller, unless --as names a user to run
# it as (nobody), through sudo with no password: one who may not become root,
# and to whom the caller's processes, and files not open to all, are closed.
#
# release.yml's check-dictation-workers runs it on every worker of a release, a
# dry run's too, as nobody; and build-release.sh on what it signs with a
# Developer ID, as whoever builds. tests/check-dictation-worker.sh runs it on
# stand-ins, off macOS too.
# Needs macOS (arch, lipo) and curl. Runs under /bin/bash 3.2.
set -euo pipefail

usage() { echo "usage: check-dictation-worker.sh [--as <user>] --arch <aarch64|x86_64|universal> <pill-dictation-worker>... [--arch ...]..." >&2; exit 2; }
as="" want="" due=0 workers=() wants=()
while [ "$#" -gt 0 ]; do
  case "$1" in
    # lipo and arch call aarch64 arm64.
    # One with no file after it would go untried without a word.
    --arch) [ "$due" = 0 ] || usage; due=1; case "${2:-}" in aarch64) want=arm64 ;; x86_64) want=x86_64 ;; universal) want="arm64 x86_64" ;; *) usage ;; esac; shift 2 ;;
    --as) [[ "${2:-}" =~ ^[a-z_][a-z0-9_-]*$ ]] && [ "$2" != root ] || usage; as="$2"; shift 2 ;;
    -*) usage ;;
    *) [ -n "$want" ] || usage; workers+=("$1"); wants+=("$want"); due=0; shift ;;
  esac
done
[ "${#workers[@]}" -ge 1 ] && [ "$due" = 0 ] || usage
fail() { echo "check-dictation-worker.sh: $*" >&2; exit 1; }
for tool in arch lipo curl; do
  command -v "$tool" >/dev/null 2>&1 || { echo "check-dictation-worker.sh: $tool is needed" >&2; exit 2; }
done

catalog="$(cd "$(dirname "$0")/.." && pwd)/crates/proto/src/dictation.rs"
# That function alone: the runners' own catalog is written the same way.
resident() { sed -n '/^pub fn resident_runner_catalog()/,/^}/p' "$catalog"; }
version="$(resident | sed -n 's#^ *const SHERPA: &str = "https:.*/v\([0-9.]*\)";$#\1#p')"
[ -n "$version" ] || fail "no sherpa-onnx version in $catalog"
# How a worker is started: with no variable at all, and arch by its whole path.
launch=(/usr/bin/env -i "$(command -v arch)") tmp="${TMPDIR:-/tmp}"
if [ -n "$as" ]; then
  them=(sudo -n -H -u "$as")
  "${them[@]}" /usr/bin/true || { echo "check-dictation-worker.sh: nothing can be run as $as (sudo with no password)" >&2; exit 2; }
  if "${them[@]}" sudo -n /usr/bin/true >/dev/null 2>&1; then fail "$as may become root: nothing is run as it"; fi
  # The caller's own temporary folder is closed to it.
  launch=("${them[@]}" "${launch[@]}") tmp=/tmp
fi
work="$(mktemp -d "$tmp/check-dictation-worker.XXXXXX")"
trap 'rm -rf "$work"' EXIT
work="$(cd "$work" && pwd)"
[ -z "$as" ] || chmod 755 "$work"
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
  # Whoever runs the worker may read it and change none of it, whatever the
  # archive or umask says.
  chmod -R a+rX,go-w "$dir"
}

# One start of $worker, from $staged: its exit code in $code, its answer in $said.
answers() { # arch folder
  code=0
  said="$(cd "$work" && "${launch[@]}" "-$1" "$staged" dictation-worker --check-lib "$work/$1/$2/$c_api" 2>"$work/err" </dev/null)" || code=$?
}
refuses() { # arch folder why
  answers "$1" "$2"
  case "$code $said" in
    '1 {'*'"ok":false'*) ;;
    *) fail "$worker ($1) did not refuse $2's library: exit $code, ${said:-no answer} $(tail -n 3 "$work/err")" ;;
  esac
  # For its own reason, not one of the loader's.
  case "$said" in *"$3"*) ;; *) fail "$worker ($1) refused $2's library, but not for its own check: $said" ;; esac
}

# Every file's archs before any file is started.
for n in "${!workers[@]}"; do
  worker="${workers[$n]}"
  [ ! -L "$worker" ] || fail "$worker is a link, not the program itself"
  [ -f "$worker" ] && [ -x "$worker" ] || fail "no program at $worker"
  archs="$(lipo -archs "$worker")" && [ -n "${archs// /}" ] || fail "$worker's archs cannot be read"
  archs="$(tr ' ' '\n' <<<"$archs" | sed '/^$/d' | LC_ALL=C sort | tr '\n' ' ')"
  [ "${archs% }" = "${wants[$n]}" ] || fail "$worker holds ${archs% }, and must hold ${wants[$n]}, no less and no more"
done
for n in "${!workers[@]}"; do
  worker="${workers[$n]}"
  # Its bytes, where whoever runs it can reach them: in a new file each, never
  # over one that has run. macOS keeps a program's signature with the file it
  # started, and may kill what is written over it for having another.
  staged="$work/w$n/pill-dictation-worker"
  mkdir "$work/w$n"
  cp "$worker" "$staged"
  chmod 755 "$work/w$n" "$staged"
  for slice in ${wants[$n]}; do
    libraries "$slice"
    arch "-$slice" /usr/bin/true 2>/dev/null || fail "this Mac runs no $slice program (Apple silicon needs Rosetta for x86_64: softwareupdate --install-rosetta)"
    answers "$slice" pinned
    [ "$code" = 0 ] && [ "$said" = "{\"ok\":true,\"version\":\"$version\"}" ] || fail "$worker ($slice) does not load the pinned library: exit $code, ${said:-no answer} $(tail -n 3 "$work/err")"
    refuses "$slice" other-c-api "/$c_api is not the file this program is pinned to"
    refuses "$slice" other-ort "/$ort is not the file this program is pinned to"
    refuses "$slice" linked "/$c_api is a link, not the file itself"
    echo "check-dictation-worker.sh: $worker ($slice) loads the pinned library, and no altered or linked one"
  done
done
