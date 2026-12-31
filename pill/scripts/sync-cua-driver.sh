#!/usr/bin/env bash
# Keeps Pill's bundled Cua Driver (cua-driver, from trycua/cua, MIT) pinned,
# verified and staged. The pin is pill/packaging/cua-driver.json: one
# upstream release, and per Rust target triple the exact release asset, its
# size and SHA-256, its Sigstore bundle, and the files inside it Pill ships
# (cua-driver, and cua-cursor-theme beside it in the releases that had it:
# those before 0.87.0).
#
#   pill/scripts/sync-cua-driver.sh --check [--json] [--include-prerelease]
#   pill/scripts/sync-cua-driver.sh --update [--tag <tag>] [--include-prerelease]
#                                   [--require-sigstore | --no-sigstore] [--force]
#                                   [--accept-license-change]
#   pill/scripts/sync-cua-driver.sh --fetch --target <triple>
#                                   [--out <file>] [--out-dir <dir>] [--tauri-sidecar-dir <dir>]
#                                   [--verify-sigstore | --no-sigstore] [--no-companions]
#
#   --check     the newest stable upstream release against the pin: prints
#               both, exits 0 when the pin is current, 2 when upstream has a
#               newer release, 1 when it could not tell (network, rate
#               limit, a bad pin). --json prints one JSON object instead.
#   --update    pins the newest stable release (or --tag's): every target's
#               asset must be in the release, its SHA-256 the same in
#               checksums.txt, in SHA256SUMS (when published) and in the
#               GitHub API's asset digest (when given). With cosign on PATH
#               each asset's Sigstore bundle is verified too (downloading
#               the assets, each then safe to unpack and holding the files
#               the pin names, once each); without cosign a loud warning
#               says the new pin's provenance is not verified;
#               --require-sigstore fails without
#               cosign or a bundle, --no-sigstore skips it. Upstream's
#               LICENSE.md and Cua Driver's THIRD_PARTY_NOTICES.md at the new
#               tag must be byte for byte the copies beside the pin
#               (cua-driver.LICENSE, cua-driver.THIRD_PARTY_NOTICES.md): when
#               they changed, it shows the diff and fails, and
#               --accept-license-change (after reading it) updates them with
#               the pin. The pin is written atomically, and left alone when
#               already current (--force rewrites it).
#   --fetch     downloads the pinned asset for --target (once: a
#               content-addressed cache), checks its size and SHA-256
#               against the pin (a mismatch deletes the download and fails),
#               refuses an archive with an absolute, `..` or duplicated
#               entry, extracts the pinned files alone, checks each is a
#               program for the target's OS (and, on macOS, holds the
#               target's arch: arm64, x86_64, or both for universal), and
#               puts each in place atomically (0755):
#                 --out <file>               cua-driver alone, at <file>
#                 --out-dir <dir>            cua-driver[.exe] and its companions
#                                            under their own names (a CLI bin dir,
#                                            Pill.app's Contents/Helpers staging)
#                 --tauri-sidecar-dir <dir>  <name>-<triple>[.exe] each, as Tauri's
#                                            bundle.externalBin wants
#               --verify-sigstore requires the Sigstore bundle to verify
#               (cosign); without it, cosign on PATH verifies and only warns
#               on failure, and a missing cosign is a loud warning (the
#               SHA-256 pin is the gate); --no-sigstore skips.
#               --no-companions stages cua-driver alone.
#
#   --include-prerelease  also consider X.Y.Z-pre tags. Upstream marks every
#               cua-driver-rs release a GitHub "pre-release" (to keep its
#               monorepo's Latest pointer still); a plain X.Y.Z tag with a
#               published release is a stable one, so that flag is ignored.
#
# Targets, and the release asset each pins (the first the release has; the
# later ones are what older tags published):
#   aarch64-apple-darwin       darwin-arm64-binary.tar.gz (a thin arm64
#                              program), else darwin-universal-binary.tar.gz
#   x86_64-apple-darwin        darwin-x86_64-binary.tar.gz (a thin x86_64
#                              program), else darwin-universal-binary.tar.gz
#   universal-apple-darwin     darwin-universal-binary.tar.gz
#   aarch64-unknown-linux-gnu  linux-arm64-cli.tar.gz, else linux-arm64-binary.tar.gz
#   x86_64-unknown-linux-gnu   linux-x86_64-cli.tar.gz, else linux-x86_64-binary.tar.gz
#   aarch64-pc-windows-msvc    windows-arm64-cli.zip (its files in a
#                              cua-driver-rs-<version>-windows-arm64-cli/
#                              folder), else windows-arm64-binary.zip
#   x86_64-pc-windows-msvc     windows-x86_64-cli.zip (likewise), else
#                              windows-x86_64-binary.zip
# Never darwin-*-cli.tar.gz: its cua-driver is a CuaDriver.app's executable,
# signed with entitlements (an application identifier, keychain groups) that
# hold only inside that app, so it neither re-signs nor runs on its own.
#
# Environment:
#   GITHUB_TOKEN / GH_TOKEN   sent to the GitHub API alone (rate limits),
#                             from a 0600 header file, never on a command line
#   PILL_CUA_MANIFEST         the pin (default pill/packaging/cua-driver.json)
#   PILL_CUA_CACHE_DIR        the download cache (default
#                             ${XDG_CACHE_HOME:-~/.cache}/pill/cua-driver);
#                             a warm cache makes --fetch work offline
#   PILL_CUA_GITHUB_API       the GitHub API (default https://api.github.com)
#   PILL_CUA_RAW_BASE         upstream files at a tag, for the licence check
#                             (default https://raw.githubusercontent.com)
#   PILL_CUA_ALLOW_FILE_URLS  1: accept file:// URLs (the tests' fixtures)
#   COSIGN                    the cosign to run (default cosign on PATH)
#
# Exit codes: 0 done (or up to date), 1 failed, 2 (--check) an update is
# available, 64 a usage error.
#
# Tests (offline, local fixtures): bash pill/scripts/tests/sync-cua-driver.sh
set -euo pipefail
export LC_ALL=C
umask 022

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pill="$(cd "$here/.." && pwd)"
manifest="${PILL_CUA_MANIFEST:-$pill/packaging/cua-driver.json}"
api="${PILL_CUA_GITHUB_API:-https://api.github.com}"
api="${api%/}"
cache="${PILL_CUA_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/pill/cua-driver}"
cosign_bin="${COSIGN:-cosign}"
allow_file="${PILL_CUA_ALLOW_FILE_URLS:-0}"
raw_base="${PILL_CUA_RAW_BASE:-https://raw.githubusercontent.com}"
raw_base="${raw_base%/}"
# Upstream's licence and Cua Driver's notices, at a tag, and the copies Pill
# ships beside the pin.
upstream_license_path="LICENSE.md"
upstream_notices_path="libs/cua-driver/rust/THIRD_PARTY_NOTICES.md"

upstream_repo="trycua/cua"
tag_prefix="cua-driver-rs-v"
sigstore_workflow=".github/workflows/cd-rust-cua-driver.yml"
sigstore_issuer="https://token.actions.githubusercontent.com"
copyright="Copyright (c) 2025 Cua AI, Inc."
all_targets="aarch64-apple-darwin x86_64-apple-darwin universal-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu aarch64-pc-windows-msvc x86_64-pc-windows-msvc"
semver_re='^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'
hex64_re='^[0-9a-f]{64}$'

say() { echo "sync-cua-driver: $*" >&2; }
fail() { echo "sync-cua-driver: $*" >&2; exit 1; }
usage_error() { echo "sync-cua-driver: $* (--help)" >&2; exit 64; }
usage() { sed -n '2,/^set -euo pipefail$/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; }

# --- Helpers (the tests source this file and call some of them). ---

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else fail "no sha256sum or shasum here"; fi
}

size_of() { wc -c <"$1" | tr -d ' '; }

# Is version a older than b? MAJOR.MINOR.PATCH[-pre], as semver orders them
# (install.sh's comparison).
ver_lt() {
  local a="${1%%+*}" b="${2%%+*}" i
  local ac="${a%%-*}" bc="${b%%-*}" ap="" bp=""
  local -a x y
  [ "$a" != "$ac" ] && ap="${a#*-}"
  [ "$b" != "$bc" ] && bp="${b#*-}"
  IFS=. read -r -a x <<<"$ac"; IFS=. read -r -a y <<<"$bc"
  for i in 0 1 2; do
    [ "$((10#${x[i]}))" -lt "$((10#${y[i]}))" ] && return 0
    [ "$((10#${x[i]}))" -gt "$((10#${y[i]}))" ] && return 1
  done
  [ -z "$ap" ] && return 1
  [ -z "$bp" ] && return 0
  IFS=. read -r -a x <<<"$ap"; IFS=. read -r -a y <<<"$bp"
  for ((i = 0; i < ${#x[@]} && i < ${#y[@]}; i++)); do
    [ "${x[i]}" = "${y[i]}" ] && continue
    if [[ "${x[i]}" =~ ^[0-9]+$ && "${y[i]}" =~ ^[0-9]+$ ]]; then [ "$((10#${x[i]}))" -lt "$((10#${y[i]}))" ]; return; fi
    [[ "${x[i]}" =~ ^[0-9]+$ ]] && return 0
    [[ "${y[i]}" =~ ^[0-9]+$ ]] && return 1
    [[ "${x[i]}" < "${y[i]}" ]]; return
  done
  [ "${#x[@]}" -lt "${#y[@]}" ]
}

# The upstream asset suffixes of a target, the one to pin first: the
# smallest that holds the target's programs alone, then what older tags
# published (the universal macOS binary, the -binary archives).
target_suffixes() {
  case "$1" in
    aarch64-apple-darwin) echo darwin-arm64-binary.tar.gz darwin-universal-binary.tar.gz ;;
    x86_64-apple-darwin) echo darwin-x86_64-binary.tar.gz darwin-universal-binary.tar.gz ;;
    universal-apple-darwin) echo darwin-universal-binary.tar.gz ;;
    aarch64-unknown-linux-gnu) echo linux-arm64-cli.tar.gz linux-arm64-binary.tar.gz ;;
    x86_64-unknown-linux-gnu) echo linux-x86_64-cli.tar.gz linux-x86_64-binary.tar.gz ;;
    aarch64-pc-windows-msvc) echo windows-arm64-cli.zip windows-arm64-binary.zip ;;
    x86_64-pc-windows-msvc) echo windows-x86_64-cli.zip windows-x86_64-binary.zip ;;
    *) return 1 ;;
  esac
}
# The folder an asset keeps its programs in (with its trailing /), or
# nothing when they are at its top: Windows' -cli zips nest them in a folder
# named for the asset.
suffix_folder() { # version suffix
  case "$2" in
    windows-*-cli.zip) echo "cua-driver-rs-$1-${2%.zip}/" ;;
  esac
}
target_os() {
  case "$1" in
    *-apple-darwin) echo macos ;;
    *-linux-gnu) echo linux ;;
    *-windows-msvc) echo windows ;;
    *) return 1 ;;
  esac
}
target_exe() { [ "$(target_os "$1")" = windows ] && echo .exe || true; }

# A URL this script may fetch: https, or file:// for the tests alone.
url_ok() {
  case "$1" in
    https://*) return 0 ;;
    file://*) [ "$allow_file" = 1 ] ;;
    *) return 1 ;;
  esac
}

work=""
placing=""
# This run's downloads in progress live in a folder of its own ($$ is the
# script's, in its subshells too), removed with the rest however it ends.
run_tmp="$cache/tmp/run.$$"
cleanup() {
  [ -z "$work" ] || rm -rf "$work"
  [ -z "$placing" ] || rm -f "$placing"
  rm -rf "$run_tmp"
  rm -f "$manifest.tmp.$$" "$(dirname "$manifest")/.cua-driver.LICENSE.tmp.$$" "$(dirname "$manifest")/.cua-driver.THIRD_PARTY_NOTICES.md.tmp.$$"
}
need_work() {
  [ -n "$work" ] && return 0
  work="$(mktemp -d "${TMPDIR:-/tmp}/sync-cua-driver.XXXXXX")"
}

# GET <url> into <out>: 0 fetched, 4 not found, 1 any other failure. The API
# gets the token (from a 0600 header file); nothing else does.
http_get() { # url out [api]
  local url="$1" out="$2" code
  local -a args=()
  url_ok "$url" || { say "refusing to fetch $url (https only)"; return 1; }
  case "$url" in
    file://*)
      if curl -fsS --proto '=file' -o "$out" "$url" 2>/dev/null; then return 0; fi
      [ -e "${url#file://}" ] && return 1
      return 4
      ;;
  esac
  if [ "${3:-}" = api ]; then
    need_work
    printf 'Accept: application/vnd.github+json\nX-GitHub-Api-Version: 2022-11-28\n' >"$work/api-headers"
    local tok="${GITHUB_TOKEN:-${GH_TOKEN:-}}"
    if [ -n "$tok" ]; then
      (umask 077; printf 'Authorization: Bearer %s\n' "$tok" >>"$work/api-headers")
    fi
    chmod 600 "$work/api-headers"
    args+=(-H "@$work/api-headers")
  fi
  code="$(curl -sS -L --proto '=https' --proto-redir '=https' --tlsv1.2 --retry 3 --connect-timeout 20 --max-time 900 \
    ${args[@]+"${args[@]}"} -o "$out" -w '%{http_code}' "$url")" || { say "could not fetch $url"; return 1; }
  case "$code" in
    200) return 0 ;;
    404) return 4 ;;
    403 | 429) say "$url answered HTTP $code (a GitHub API rate limit? set GITHUB_TOKEN or GH_TOKEN)"; return 1 ;;
    *) say "$url answered HTTP $code"; return 1 ;;
  esac
}

# The lines of a checksum file that are `<sha256>  <name>` (or ` *<name>`),
# as `<sha256> <name>`: checksums.txt wraps them in a Markdown fence.
sums_of() { sed -n -E 's/^([0-9a-fA-F]{64}) [ *]([^ ]+)[[:space:]]*$/\1 \2/p' "$1" | awk '{print tolower($1), $2}'; }
sum_for() { # sums-file name
  local n
  n="$(sums_of "$1" | awk -v n="$2" '$2 == n' | awk '{print $1}' | sort -u)"
  [ "$(printf '%s\n' "$n" | grep -c .)" = 1 ] || return 1
  printf '%s' "$n"
}

# --- The newest upstream release. ---

# Prints `<tag>` of the newest release at or below nothing, and leaves its
# release JSON in $work/release.json: the highest tag with a published
# release (a tag with none, such as one still being built, is passed over).
find_latest() { # include-prerelease
  local refs="$work/refs.json" rc=0 tag v best remaining tries=0
  http_get "$api/repos/$upstream_repo/git/matching-refs/tags/$tag_prefix" "$refs" api || rc=$?
  [ "$rc" = 0 ] || { say "could not list $upstream_repo's $tag_prefix* tags"; return 1; }
  jq -e 'type == "array"' "$refs" >/dev/null 2>&1 || { say "the tag list from $api is not a JSON array"; return 1; }
  remaining="$(jq -r '.[].ref // empty' "$refs" | sed -n "s#^refs/tags/$tag_prefix##p" | while IFS= read -r v; do
    [[ "$v" =~ $semver_re ]] || continue
    [ "$1" = 1 ] || [ "${v%%-*}" = "$v" ] || continue
    echo "$v"
  done)"
  [ -n "$remaining" ] || { say "$upstream_repo has no $tag_prefix<semver> tag"; return 1; }
  while [ -n "$remaining" ] && [ "$tries" -lt 25 ]; do
    best=""
    while IFS= read -r v; do
      [ -n "$v" ] || continue
      if [ -z "$best" ] || ver_lt "$best" "$v"; then best="$v"; fi
    done <<<"$remaining"
    tag="$tag_prefix$best"
    rc=0
    http_get "$api/repos/$upstream_repo/releases/tags/$tag" "$work/release.json" api || rc=$?
    case "$rc" in
      0)
        if [ "$(jq -r '.draft // false' "$work/release.json")" != true ] \
          && jq -e '.assets | map(.name) | index("checksums.txt")' "$work/release.json" >/dev/null 2>&1; then
          echo "$tag"
          return 0
        fi
        say "$tag's release is a draft or has no checksums.txt yet; passed over"
        ;;
      4) say "$tag has no published release; passed over" ;;
      *) return 1 ;;
    esac
    remaining="$(grep -vxF "$best" <<<"$remaining" || true)"
    tries=$((tries + 1))
  done
  say "no published $tag_prefix* release among the newest tags"
  return 1
}

# --- The pin. ---

pin_field() { jq -r "$1 // empty" "$manifest"; }

# What is wrong with the pin, printed (status 1), or nothing.
manifest_problem() {
  [ -f "$manifest" ] || { echo "no pin at $manifest (run --update)"; return 1; }
  jq -e 'type == "object" and (.targets | type == "object")' "$manifest" >/dev/null 2>&1 || { echo "$manifest is not a cua-driver pin"; return 1; }
  [ "$(pin_field .repo)" = "$upstream_repo" ] || { echo "$manifest pins $(pin_field .repo), not $upstream_repo"; return 1; }
  [[ "$(pin_field .version)" =~ $semver_re ]] || { echo "$manifest has no semver version"; return 1; }
  [ "$(pin_field .tag)" = "$tag_prefix$(pin_field .version)" ] || { echo "$manifest's tag and version disagree"; return 1; }
}
check_manifest() { local problem; problem="$(manifest_problem)" || fail "$problem"; }

# The loud line when Sigstore provenance goes unchecked for want of cosign.
no_cosign_warning() { # what
  say "WARNING: cosign is not installed: $1's Sigstore provenance is NOT verified, only its pinned SHA-256 (install cosign, or --require-sigstore / --verify-sigstore to insist)"
}

# --- Sigstore. ---

# Verifies <file> against its Sigstore bundle with cosign. Mode: require
# (no cosign, no bundle or a failure fails), auto (each of those is a note
# or a warning: the SHA-256 pin is the gate), off.
sigstore_check() { # mode file bundle-file identity
  local mode="$1" file="$2" bundle="$3" identity="$4" log
  [ "$mode" != off ] || return 0
  if [ -z "$bundle" ]; then
    [ "$mode" = require ] && fail "no Sigstore bundle for $(basename "$file") (--verify-sigstore/--require-sigstore)"
    say "no Sigstore bundle for $(basename "$file"); checked by SHA-256 alone"
    return 0
  fi
  if ! command -v "$cosign_bin" >/dev/null 2>&1; then
    [ "$mode" = require ] && fail "cosign is needed to verify $(basename "$file")'s Sigstore bundle (https://github.com/sigstore/cosign)"
    no_cosign_warning "$(basename "$file")"
    return 0
  fi
  need_work
  log="$work/cosign.log"
  if "$cosign_bin" verify-blob --bundle "$bundle" --certificate-identity "$identity" \
      --certificate-oidc-issuer "$sigstore_issuer" "$file" >"$log" 2>&1 \
    || { jq -e 'has("rekorBundle")' "$bundle" >/dev/null 2>&1 \
      && "$cosign_bin" verify-blob --new-bundle-format=false --bundle "$bundle" --certificate-identity "$identity" \
        --certificate-oidc-issuer "$sigstore_issuer" "$file" >"$log" 2>&1; }; then
    say "Sigstore: $(basename "$file") is signed by $identity"
    return 0
  fi
  if [ "$mode" = require ]; then
    sed 's/^/  cosign: /' "$log" >&2
    fail "$(basename "$file")'s Sigstore bundle does not verify against $identity"
  fi
  say "warning: $(basename "$file")'s Sigstore bundle did not verify with $("$cosign_bin" version 2>/dev/null | sed -n 's/^GitVersion:[[:space:]]*//p' | head -n 1) (its SHA-256 matches the pin): $(tail -n 1 "$log")"
}

# --- The cache. ---

# A file of <sha256> in the cache, downloaded from <url> when not there yet
# (or when what is there no longer matches). A download that does not match
# is deleted, and the run fails. Prints its path.
cached() { # url sha256 name [size]
  local url="$1" want="$2" name="$3" size="${4:-}" dir got tmp rc=0
  [[ "$want" =~ $hex64_re ]] || fail "the pinned SHA-256 of $name is not 64 hex digits"
  [[ "$name" =~ ^[A-Za-z0-9._+-]+$ ]] || fail "unsafe asset name $name"
  dir="$cache/sha256/$want"
  if [ -f "$dir/$name" ]; then
    got="$(sha256_of "$dir/$name")"
    [ "$got" = "$want" ] && { echo "$dir/$name"; return 0; }
    say "cached $name no longer matches its SHA-256; downloading it again"
    rm -f "$dir/$name"
  fi
  mkdir -p "$run_tmp" "$dir"
  tmp="$(mktemp "$run_tmp/$name.XXXXXX")"
  http_get "$url" "$tmp" || rc=$?
  if [ "$rc" != 0 ]; then rm -f "$tmp"; fail "could not download $url"; fi
  if [ -n "$size" ] && [ "$(size_of "$tmp")" != "$size" ]; then
    got="$(size_of "$tmp")"
    rm -f "$tmp"
    fail "$name is $got bytes, the pin says $size: deleted, nothing staged"
  fi
  got="$(sha256_of "$tmp")"
  if [ "$got" != "$want" ]; then
    rm -f "$tmp"
    fail "$name's SHA-256 is $got, the pin says $want: deleted, nothing staged"
  fi
  mv -f "$tmp" "$dir/$name"
  echo "$dir/$name"
}

# --- Archives. ---

# The entries of an archive, one per line (a folder's with its trailing /).
archive_list() { # format file
  case "$1" in
    tar.gz) tar -tzf "$2" ;;
    zip)
      if command -v unzip >/dev/null 2>&1; then unzip -Z1 "$2"
      else tar -tf "$2"; fi
      ;;
    *) return 1 ;;
  esac
}

# Fails unless every entry is relative, has no `..`, drive letter or
# backslash, and no entry is a link (tar).
archive_safe() { # format file
  local e
  archive_list "$1" "$2" >"$work/entries" 2>/dev/null || fail "$(basename "$2") is not a readable $1 archive"
  [ -s "$work/entries" ] || fail "$(basename "$2") is empty"
  while IFS= read -r e; do
    case "$e" in
      /* | *\\* | [A-Za-z]:*) fail "$(basename "$2") holds an unsafe path '$e': refused" ;;
    esac
    case "/$e/" in */../*) fail "$(basename "$2") holds an unsafe path '$e': refused" ;; esac
  done <"$work/entries"
  if [ "$1" = tar.gz ]; then
    # Listed whole, then read: no early-closed pipe under pipefail.
    tar -tvzf "$2" >"$work/entries.long" 2>/dev/null || fail "$(basename "$2") is not a readable $1 archive"
    if grep -q '^[lh]' "$work/entries.long"; then
      fail "$(basename "$2") holds a link: refused"
    fi
  fi
}

# The one entry of an archive (listed by archive_safe) that is <member>,
# printed; fails when the name is unsafe (an option, absolute, a drive
# letter, a backslash or a `..`) or the archive holds none or several.
member_entry() { # file member
  local n re
  case "$2" in -* | "" | /* | *\\* | [A-Za-z]:*) fail "unsafe archive member name '$2'" ;; esac
  case "/$2/" in */../*) fail "unsafe archive member name '$2'" ;; esac
  re="(\./)?$(printf '%s' "$2" | sed 's/[].[^$*+?(){}|\\]/\\&/g')"
  n="$(grep -cxE "$re" "$work/entries" || true)"
  [ "$n" = 1 ] || fail "$(basename "$1") holds $n entries named $2, not one"
  grep -xE "$re" "$work/entries"
}

# Extracts one member to <out>, streamed (nothing is written by the
# archive's own paths), and checks it is the one entry of that name.
archive_member() { # format file member out
  local m
  m="$(member_entry "$2" "$3")" || exit 1
  case "$1" in
    tar.gz) tar -xzOf "$2" "$m" >"$4" ;;
    zip)
      if command -v unzip >/dev/null 2>&1; then unzip -p "$2" "$m" >"$4"
      else tar -xOf "$2" "$m" >"$4"; fi
      ;;
  esac
  [ -s "$4" ] || fail "$(basename "$2")'s $3 is empty"
}

# Whether a file is a program for an OS: ELF (linux), Mach-O (macos), PE (windows).
program_for() { # os file
  local magic
  magic="$(od -An -tx1 -N4 "$2" | tr -d ' \n')"
  case "$1" in
    linux) [ "$magic" = 7f454c46 ] ;;
    macos) case "$magic" in cafebabe | cffaedfe | cefaedfe) return 0 ;; *) return 1 ;; esac ;;
    windows) [ "${magic:0:4}" = 4d5a ] ;;
    *) return 1 ;;
  esac
}

# The CPU types a Mach-O program holds, one per line (x86_64, arm64): every
# slice of a universal (fat) file, or a thin file's own.
macho_arches() { # file
  local magic n i ct
  magic="$(od -An -tx1 -N4 "$1" | tr -d ' \n')"
  case "$magic" in
    cafebabe)
      n=$((16#$(od -An -tx1 -j4 -N4 "$1" | tr -d ' \n')))
      [ "$n" -ge 1 ] && [ "$n" -le 16 ] || return 1
      for ((i = 0; i < n; i++)); do
        ct="$(od -An -tx1 -j $((8 + i * 20)) -N4 "$1" | tr -d ' \n')"
        case "$ct" in 01000007) echo x86_64 ;; 0100000c) echo arm64 ;; esac
      done
      ;;
    cffaedfe)
      ct="$(od -An -tx1 -j4 -N4 "$1" | tr -d ' \n')"
      case "$ct" in 07000001) echo x86_64 ;; 0c000001) echo arm64 ;; esac
      ;;
  esac
}

# The Mach-O arches a macOS target needs.
target_macho_arches() {
  case "$1" in
    aarch64-apple-darwin) echo arm64 ;;
    x86_64-apple-darwin) echo x86_64 ;;
    universal-apple-darwin) echo "arm64 x86_64" ;;
  esac
}

# --- Modes. ---

do_check() { # json include-prerelease
  local json="$1" pre="$2" pinned pinned_tag latest latest_tag update=false url problem
  if ! problem="$(manifest_problem)"; then
    [ "$json" != 1 ] || jq -n --arg e "$problem" '{pinned: null, pinned_tag: null, latest: null, latest_tag: null, update_available: null, error: $e}'
    fail "$problem"
  fi
  pinned="$(pin_field .version)"
  pinned_tag="$(pin_field .tag)"
  need_work
  latest_tag="$(find_latest "$pre")" || {
    if [ "$json" = 1 ]; then
      jq -n --arg p "$pinned" --arg pt "$pinned_tag" '{pinned: $p, pinned_tag: $pt, latest: null, latest_tag: null, update_available: null, error: "could not read the upstream releases"}'
    fi
    fail "could not tell whether $pinned_tag is current"
  }
  latest="${latest_tag#"$tag_prefix"}"
  url="$(jq -r '.html_url // empty' "$work/release.json")"
  if ver_lt "$pinned" "$latest"; then update=true; fi
  if [ "$json" = 1 ]; then
    jq -n --arg p "$pinned" --arg pt "$pinned_tag" --arg l "$latest" --arg lt "$latest_tag" --arg u "$url" \
      --arg pub "$(jq -r '.published_at // empty' "$work/release.json")" --argjson up "$update" \
      '{pinned: $p, pinned_tag: $pt, latest: $l, latest_tag: $lt, latest_published_at: $pub, latest_url: $u, update_available: $up}'
  else
    echo "cua-driver pinned: $pinned ($pinned_tag)"
    echo "cua-driver latest: $latest ($latest_tag, $url)"
    if [ "$update" = true ]; then
      echo "cua-driver: an update is available: pill/scripts/sync-cua-driver.sh --update, then commit pill/packaging/cua-driver.json"
    else
      echo "cua-driver: up to date"
    fi
  fi
  [ "$update" = true ] && return 2
  return 0
}

# Whether a release has cua-cursor-theme, the helper that drew the agent
# cursor's themes: upstream stopped building it at 0.87.0, for every target.
theme_dropped_in=0.87.0
theme_in() { ver_lt "$1" "$theme_dropped_in"; } # version

do_update() { # tag include-prerelease sigstore-mode force accept-license-change
  local want_tag="$1" pre="$2" smode="$3" force="$4" accept_license="${5:-0}" tag version rel sums sha_sums t suffix asset entry size digest url sha s2 bundle_name bundle_url bundle_sha identity path rc member companion fmt folder s first
  need_work
  if [ -n "$want_tag" ]; then
    tag="$want_tag"
    [[ "$tag" == "$tag_prefix"* ]] || tag="$tag_prefix${tag#v}"
    rc=0
    http_get "$api/repos/$upstream_repo/releases/tags/$tag" "$work/release.json" api || rc=$?
    [ "$rc" = 0 ] || fail "no published release $tag in $upstream_repo"
  else
    tag="$(find_latest "$pre")" || fail "could not find the newest $tag_prefix* release"
  fi
  version="${tag#"$tag_prefix"}"
  [[ "$version" =~ $semver_re ]] || fail "$tag is not $tag_prefix<semver>"
  rel="$work/release.json"
  [ "$(jq -r '.draft // false' "$rel")" != true ] || fail "$tag is a draft"
  if [ "$force" != 1 ] && [ -f "$manifest" ] && [ "$(jq -r '.tag // empty' "$manifest" 2>/dev/null)" = "$tag" ]; then
    echo "cua-driver: already pinned to $tag (--force rewrites the pin)"
    return 0
  fi
  if [ -f "$manifest" ] && [ "$force" != 1 ] && [ -z "$want_tag" ]; then
    local cur
    cur="$(jq -r '.version // empty' "$manifest" 2>/dev/null)"
    if [[ "$cur" =~ $semver_re ]] && ver_lt "$version" "$cur"; then
      fail "the newest upstream release, $version, is older than the pinned $cur: give --tag to pin it anyway"
    fi
  fi

  asset_field() { jq -r --arg n "$1" --arg f "$2" '.assets[] | select(.name == $n) | .[$f] // empty' "$rel" | head -n 1; }
  # checksums.txt is required; SHA256SUMS, published beside it, must agree.
  url="$(asset_field checksums.txt browser_download_url)"
  [ -n "$url" ] || fail "$tag has no checksums.txt"
  http_get "$url" "$work/checksums.txt" || fail "could not download $tag's checksums.txt"
  sums="$work/checksums.txt"
  sha_sums=""
  url="$(asset_field SHA256SUMS browser_download_url)"
  if [ -n "$url" ]; then
    http_get "$url" "$work/SHA256SUMS" || fail "could not download $tag's SHA256SUMS"
    sha_sums="$work/SHA256SUMS"
  fi
  identity="https://github.com/$upstream_repo/$sigstore_workflow@refs/tags/$tag"
  if [ "$smode" = auto ] && ! command -v "$cosign_bin" >/dev/null 2>&1; then
    no_cosign_warning "the $tag pin"
  fi

  : >"$work/targets.jsonl"
  for t in $all_targets; do
    # The first of the target's assets the release has.
    suffix="" entry="" first=""
    for s in $(target_suffixes "$t"); do
      [ -n "$first" ] || first="cua-driver-rs-$version-$s"
      entry="$(jq -c --arg n "cua-driver-rs-$version-$s" '.assets[] | select(.name == $n)' "$rel" | head -n 1)"
      if [ -n "$entry" ]; then suffix="$s"; break; fi
    done
    [ -n "$entry" ] || fail "$tag has no $first (for $t)"
    asset="cua-driver-rs-$version-$suffix"
    [ "$asset" = "$first" ] || say "$t: $tag has no $first; pinning $asset"
    url="$(jq -r '.browser_download_url // empty' <<<"$entry")"
    size="$(jq -r '.size // empty' <<<"$entry")"
    digest="$(jq -r '.digest // empty' <<<"$entry")"
    url_ok "$url" || fail "$asset's download URL is not https: $url"
    [[ "$size" =~ ^[1-9][0-9]*$ ]] || fail "$asset has no size"
    sha="$(sum_for "$sums" "$asset")" || fail "checksums.txt has no single SHA-256 for $asset"
    [[ "$sha" =~ $hex64_re ]] || fail "checksums.txt's SHA-256 for $asset is not 64 hex digits"
    if [ -n "$sha_sums" ]; then
      s2="$(sum_for "$sha_sums" "$asset")" || fail "SHA256SUMS has no single SHA-256 for $asset"
      [ "$s2" = "$sha" ] || fail "$asset: checksums.txt says $sha, SHA256SUMS says $s2"
    fi
    case "$digest" in
      "") ;;
      sha256:*) [ "${digest#sha256:}" = "$sha" ] || fail "$asset: checksums.txt says $sha, the GitHub API's digest says ${digest#sha256:}" ;;
    esac
    bundle_name="$asset.sigstore.json"
    bundle_url="$(asset_field "$bundle_name" browser_download_url)"
    bundle_sha=""
    if [ -n "$bundle_url" ]; then
      url_ok "$bundle_url" || fail "$bundle_name's download URL is not https"
      http_get "$bundle_url" "$work/$bundle_name" || fail "could not download $bundle_name"
      jq -e 'type == "object"' "$work/$bundle_name" >/dev/null 2>&1 || fail "$bundle_name is not JSON"
      bundle_sha="$(sha256_of "$work/$bundle_name")"
    elif [ "$smode" = require ]; then
      fail "$tag has no Sigstore bundle for $asset (--require-sigstore)"
    fi
    # companion: the program upstream published beside cua-driver.
    case "$(target_os "$t")" in
      windows) member=cua-driver.exe companion=cua-cursor-theme.exe ;;
      *) member=cua-driver companion=cua-cursor-theme ;;
    esac
    # A plain case, never one inside $(...): macOS's bash 3.2 ends the
    # substitution at the pattern's `)` and writes a corrupt format.
    case "$suffix" in
      *.zip) fmt=zip ;;
      *) fmt=tar.gz ;;
    esac
    folder="$(suffix_folder "$version" "$suffix")"
    if [ "$smode" = require ] || { [ "$smode" = auto ] && command -v "$cosign_bin" >/dev/null 2>&1; }; then
      path="$(cached "$url" "$sha" "$asset" "$size")"
      sigstore_check "$smode" "$path" "${bundle_url:+$work/$bundle_name}" "$identity"
      # Downloaded: the files the pin names are in it, once each, and it is
      # safe to unpack (what --fetch checks again before a byte ships).
      archive_safe "$fmt" "$path"
      member_entry "$path" "$folder$member" >/dev/null
      if theme_in "$version"; then member_entry "$path" "$folder$companion" >/dev/null
      elif grep -qE "(^|/)cua-cursor-theme(\.exe)?\$" "$work/entries"; then
        fail "$asset holds cua-cursor-theme, which no release since $theme_dropped_in has: read what upstream changed before pinning it"
      fi
    fi
    theme_in "$version" || companion=""
    jq -nc --arg t "$t" --arg asset "$asset" --arg url "$url" --argjson size "$size" --arg sha "$sha" \
      --arg fmt "$fmt" \
      --arg member "$folder$member" --arg companion "$companion" --arg cmember "$folder$companion" \
      --arg sa "${bundle_url:+$bundle_name}" --arg su "$bundle_url" --arg ss "$bundle_sha" \
      '{key: $t, value: ({asset: $asset, url: $url, size: $size, sha256: $sha, format: $fmt,
         archive_member: $member,
         companions: (if $companion == "" then [] else [{name: $companion, archive_member: $cmember}] end)}
         + (if $su == "" then {} else {sigstore_asset: $sa, sigstore_url: $su, sigstore_sha256: $ss} end))}' >>"$work/targets.jsonl"
    say "$t: $asset ($size bytes, $sha)"
  done

  # The licence and notices that ship with the binaries, as upstream has them
  # at this tag: a change (a new copyright holder, a new embedded project, a
  # licence that is not MIT) is read by a person before it ships.
  local pin_dir changed="" f up local_copy
  pin_dir="$(dirname "$manifest")"
  mkdir -p "$pin_dir"
  for f in license notices; do
    case "$f" in
      license) up="$upstream_license_path" local_copy="$pin_dir/cua-driver.LICENSE" ;;
      notices) up="$upstream_notices_path" local_copy="$pin_dir/cua-driver.THIRD_PARTY_NOTICES.md" ;;
    esac
    http_get "$raw_base/$upstream_repo/$tag/$up" "$work/upstream-$f" \
      || fail "could not download $up at $tag to check it against $(basename "$local_copy"); the pin is unchanged"
    [ -s "$work/upstream-$f" ] || fail "$up at $tag is empty; the pin is unchanged"
    if [ -f "$local_copy" ] && cmp -s "$work/upstream-$f" "$local_copy"; then continue; fi
    changed="$changed $f"
    if [ "$accept_license" != 1 ]; then
      say "$up changed at $tag (- Pill's copy, + upstream's):"
      if [ -f "$local_copy" ]; then diff -u "$local_copy" "$work/upstream-$f" | head -n 120 >&2 || true
      else say "  (no $(basename "$local_copy") yet)"; fi
    fi
  done
  if [ -n "$changed" ] && [ "$accept_license" != 1 ]; then
    fail "Cua Driver's$changed changed upstream at $tag: read the diff above (is it still MIT, and does every embedded project allow redistribution?), then run again with --accept-license-change to update $(basename "$pin_dir")/cua-driver.LICENSE and cua-driver.THIRD_PARTY_NOTICES.md with the pin, and update NOTICE and THIRD_PARTY_NOTICES.md to match. The pin is unchanged"
  fi

  local tmp="$manifest.tmp.$$"
  jq -n --slurpfile targets "$work/targets.jsonl" \
    --arg repo "$upstream_repo" --arg prefix "$tag_prefix" --arg tag "$tag" --arg version "$version" \
    --arg published "$(jq -r '.published_at // empty' "$rel")" \
    --arg rurl "$(jq -r '.html_url // empty' "$rel")" \
    --arg curl "$(asset_field checksums.txt browser_download_url)" \
    --arg surl "$(asset_field SHA256SUMS browser_download_url)" \
    --arg identity "$identity" --arg issuer "$sigstore_issuer" --arg copyright "$copyright" \
    '{
      "//": "Pinned by pill/scripts/sync-cua-driver.sh --update. Do not edit by hand: every SHA-256 here is checked before a byte ships.",
      name: "cua-driver",
      repo: $repo,
      homepage: ("https://github.com/" + $repo),
      license: "MIT",
      copyright: $copyright,
      license_file: "pill/packaging/cua-driver.LICENSE",
      tag_prefix: $prefix,
      tag: $tag,
      version: $version,
      published_at: $published,
      release_url: $rurl,
      checksums_url: $curl,
      sha256sums_url: (if $surl == "" then null else $surl end),
      sigstore: {certificate_identity: $identity, certificate_oidc_issuer: $issuer},
      targets: ($targets | from_entries)
    }' >"$tmp" || { rm -f "$tmp"; fail "could not write the pin"; }
  for f in $changed; do
    case "$f" in
      license) local_copy="$pin_dir/cua-driver.LICENSE" ;;
      notices) local_copy="$pin_dir/cua-driver.THIRD_PARTY_NOTICES.md" ;;
    esac
    cp "$work/upstream-$f" "$pin_dir/.$(basename "$local_copy").tmp.$$"
    mv -f "$pin_dir/.$(basename "$local_copy").tmp.$$" "$local_copy"
    say "updated $local_copy from upstream at $tag (--accept-license-change): update NOTICE and THIRD_PARTY_NOTICES.md to match"
  done
  mv -f "$tmp" "$manifest"
  echo "cua-driver: pinned $tag in $manifest"
}

do_fetch() { # target out out-dir sidecar-dir sigstore-mode companions
  local t="$1" out="$2" out_dir="$3" sidecar_dir="$4" smode="$5" with_companions="$6"
  local entry asset url size sha fmt member os exe path bundle="" bundle_url bundle_sha identity name m staged dest
  check_manifest
  target_os "$t" >/dev/null || fail "unknown target $t (one of: $all_targets)"
  entry="$(jq -c --arg t "$t" '.targets[$t] // empty' "$manifest")"
  [ -n "$entry" ] || fail "$manifest pins nothing for $t"
  asset="$(jq -r '.asset // empty' <<<"$entry")"
  url="$(jq -r '.url // empty' <<<"$entry")"
  size="$(jq -r '.size // empty' <<<"$entry")"
  sha="$(jq -r '.sha256 // empty' <<<"$entry")"
  fmt="$(jq -r '.format // empty' <<<"$entry")"
  member="$(jq -r '.archive_member // empty' <<<"$entry")"
  case "$fmt" in tar.gz | zip) ;; *) fail "$t's pinned format is $fmt, not tar.gz or zip" ;; esac
  url_ok "$url" || fail "$t's pinned URL is not https: $url"
  [ -n "$member" ] || fail "$t's pin names no archive_member"
  os="$(target_os "$t")"
  exe="$(target_exe "$t")"
  need_work

  path="$(cached "$url" "$sha" "$asset" "$size")"
  identity="$(pin_field .sigstore.certificate_identity)"
  bundle_url="$(jq -r '.sigstore_url // empty' <<<"$entry")"
  bundle_sha="$(jq -r '.sigstore_sha256 // empty' <<<"$entry")"
  if [ "$smode" = auto ] && ! command -v "$cosign_bin" >/dev/null 2>&1; then
    no_cosign_warning "$asset"
  elif [ "$smode" = require ]; then
    if [ -n "$bundle_url" ]; then
      url_ok "$bundle_url" || fail "$t's pinned Sigstore URL is not https"
      bundle="$(cached "$bundle_url" "$bundle_sha" "$(jq -r '.sigstore_asset // "bundle.sigstore.json"' <<<"$entry")")"
    fi
    sigstore_check require "$path" "$bundle" "$identity"
  elif [ "$smode" = auto ]; then
    # Auto only ever warns: a bundle that cannot be had is a warning too.
    if [ -z "$bundle_url" ]; then
      sigstore_check auto "$path" "" "$identity"
    elif ! url_ok "$bundle_url" || ! bundle="$(cached "$bundle_url" "$bundle_sha" "$(jq -r '.sigstore_asset // "bundle.sigstore.json"' <<<"$entry")")"; then
      say "warning: $asset's pinned Sigstore bundle could not be had; its provenance is NOT verified (its SHA-256 matches the pin)"
    else
      sigstore_check auto "$path" "$bundle" "$identity"
    fi
  fi

  # Extracted into a folder of this run's, then each file is moved into place.
  archive_safe "$fmt" "$path"
  staged="$work/staged"
  rm -rf "$staged"; mkdir -p "$staged"
  : >"$work/names"
  archive_member "$fmt" "$path" "$member" "$staged/cua-driver$exe"
  echo "cua-driver$exe" >>"$work/names"
  if [ "$with_companions" = 1 ]; then
    while IFS=$'\t' read -r name m; do
      [ -n "$name" ] || continue
      [[ "$name" =~ ^[A-Za-z0-9._-]+$ ]] || fail "unsafe companion name $name"
      archive_member "$fmt" "$path" "$m" "$staged/$name"
      echo "$name" >>"$work/names"
    done < <(jq -r '.companions[]? | [.name, .archive_member] | @tsv' <<<"$entry")
  fi
  local arch has
  while IFS= read -r name; do
    program_for "$os" "$staged/$name" || fail "$asset's $name is not a $os program"
    # Read whole, then matched: no early-closed pipe under pipefail.
    has=" $(macho_arches "$staged/$name" | tr '\n' ' ') "
    for arch in $(target_macho_arches "$t"); do
      case "$has" in *" $arch "*) ;; *) fail "$asset's $name has no $arch slice, which $t needs" ;; esac
    done
    chmod 0755 "$staged/$name"
  done <"$work/names"

  place() { # src dest
    local d tmp
    d="$(dirname "$2")"
    mkdir -p "$d"
    tmp="$(mktemp "$d/.$(basename "$2").XXXXXX")"
    placing="$tmp"
    cp "$1" "$tmp"
    chmod 0755 "$tmp"
    mv -f "$tmp" "$2"
    placing=""
    echo "cua-driver $(pin_field .version) ($t): $2"
  }
  [ -z "$out" ] || place "$staged/cua-driver$exe" "$out"
  if [ -n "$out_dir" ]; then
    while IFS= read -r name; do place "$staged/$name" "$out_dir/$name"; done <"$work/names"
  fi
  if [ -n "$sidecar_dir" ]; then
    while IFS= read -r name; do
      dest="${name%.exe}-$t$exe"
      place "$staged/$name" "$sidecar_dir/$dest"
    done <"$work/names"
  fi
}

# A sourced file stops here: the helpers alone.
if [ "${BASH_SOURCE[0]}" != "$0" ]; then
  return 0
fi

# --- Arguments. ---

mode="" json=0 pre=0 tag="" force=0 accept_license=0 smode=auto target="" out="" out_dir="" sidecar_dir="" companions=1
set_mode() { [ -z "$mode" ] || [ "$mode" = "$1" ] || usage_error "one of --check, --update or --fetch"; mode="$1"; }
need_value() { [ "$2" -ge 2 ] || usage_error "$1 needs a value"; }
[ $# -gt 0 ] || { usage >&2; exit 64; }
while [ $# -gt 0 ]; do
  case "$1" in
    -h | --help) usage; exit 0 ;;
    --check) set_mode check; shift ;;
    --update) set_mode update; shift ;;
    --fetch) set_mode fetch; shift ;;
    --json) json=1; shift ;;
    --include-prerelease) pre=1; shift ;;
    --tag) need_value "$1" $#; tag="$2"; shift 2 ;;
    --force) force=1; shift ;;
    --accept-license-change) accept_license=1; shift ;;
    --require-sigstore | --verify-sigstore) smode=require; shift ;;
    --no-sigstore) smode=off; shift ;;
    --target) need_value "$1" $#; target="$2"; shift 2 ;;
    --out) need_value "$1" $#; out="$2"; shift 2 ;;
    --out-dir) need_value "$1" $#; out_dir="$2"; shift 2 ;;
    --tauri-sidecar-dir) need_value "$1" $#; sidecar_dir="$2"; shift 2 ;;
    --no-companions) companions=0; shift ;;
    *) usage_error "unknown argument $1" ;;
  esac
done
[ -n "$mode" ] || usage_error "one of --check, --update or --fetch"
command -v jq >/dev/null 2>&1 || fail "jq is needed"
command -v curl >/dev/null 2>&1 || fail "curl is needed"
trap cleanup EXIT
# The ) on a line of its own is for bash 5.2: see interrupts in pill/scripts/install.sh.
trap 'exit 130
)' INT
trap 'exit 143
)' TERM

case "$mode" in
  check)
    rc=0
    do_check "$json" "$pre" || rc=$?
    exit "$rc"
    ;;
  update)
    do_update "$tag" "$pre" "$smode" "$force" "$accept_license"
    ;;
  fetch)
    [ -n "$target" ] || usage_error "--fetch needs --target <triple>"
    [ -n "$out$out_dir$sidecar_dir" ] || usage_error "--fetch needs --out, --out-dir or --tauri-sidecar-dir"
    do_fetch "$target" "$out" "$out_dir" "$sidecar_dir" "$smode" "$companions"
    ;;
esac
