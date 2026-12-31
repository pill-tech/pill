#!/usr/bin/env bash
# The release's side of the Connect-Matrix gate
# (pill/e2e/scripts/release-connect-matrix-gate.sh): runs it on the very
# programs and web app a Linux x86_64 release tarball ships, so nothing of
# the release is compiled again for it, and says whether a gate.json is about
# those bytes. pill-redpill-release and .github/workflows/release.yml call it.
#
#   scope --from <commit> --to <commit> [--track redpill|stable] [--repo <dir>]
#       What the gate must try of a release of --to after one of --from:
#       prints `skip` (nothing it covers changed), `all`, or the built-ins'
#       ids (a,b); why, on stderr. Whatever cannot be told (no --from, a
#       commit this checkout lacks, no node) is `all`.
#
#   stage --tarball <file> --commit <sha> --into <new folder> [--repo <dir>]
#       A folder to send to a machine of its own for `run`: the commit's tree
#       (git archive) and, in connect-gate/, the tarball less all the gate
#       does not run: whole, the folder nears the 384 MiB a sandbox is sent.
#       `check` still holds the gate.json to the whole one's bytes, so one
#       packed with more (a Mac's `._` files) is refused here.
#
#   run --tarball <file> --commit <sha> --scope all|<ids> --track redpill|stable --out <dir> [--stand-in <file>]
#       The gate, both tiers, on the tarball's programs: writes a manifest of
#       them and of its web app (bins.json: commit, sha256s, dist.sha256),
#       puts that web app in client/app/dist, and runs the gate with
#       --bin-dir, --bin-manifest, --expected-commit and --require-bin-dir,
#       less known-waivers.txt. The one thing compiled is stand_in_node, a
#       test's node no release ships (a dev build; or --stand-in). Leaves
#       <dir>/gate.json, held to `check` before it exits 0. The package
#       managers the built-ins in scope install with (npm, uv) must run here:
#       the matrix counts one it lacks as the machine's fault and passes.
#
#   run-apart --user <name> <run's arguments>
#       `run` for a machine that goes on to do more (release.yml's runner): as
#       <name>, a user made here if there is none, who may not become root,
#       in a copy of this checkout and with an environment of its own. What
#       it runs reaches neither the caller's environment and processes (the
#       runner's tokens) nor this checkout. The caller builds the stand-in,
#       finds Chrome and holds gate.json to `check`. Needs sudo, no password.
#       Refused where <name> could write the node the caller runs after it, or
#       Docker's socket. However it ends, no process or folder of its is left.
#
#   check --receipt <gate.json> --tarball <file> --commit <sha> --scope all|<ids> --track redpill|stable
#       Whether that gate.json is a pass, of both tiers, on this tarball's own
#       programs and web app (dist_verified: true) at this commit and on this
#       track, that tried all --scope asks for and waived nothing this
#       checkout's known-waivers.txt does not. `all` is this checkout's
#       built-ins: check the release's commit out.
#
# <sha> is the full commit. The tarball's web app must name it
# (app/pill-build.json: its commit, or the +<12 digits> of its app_version).
#
# The gate installs and runs some 230 other people's programs. `run` belongs
# on a machine that is thrown away and holds nothing a release still takes:
# never the builder before its files are fetched or its warm base saved.
#
# Exits 0; 2 on a bad call; `run` as the gate does (1 new breaches, 3 a check
# that did not run), and 1 or 3 when the tarball or gate.json is refused.
#
# Tests (offline): pill/e2e/test/release-connect-matrix-gate.test.mjs
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
pill="$(cd "$here/.." && pwd)"
gate="$pill/e2e/scripts/release-connect-matrix-gate.sh"
matrix="$pill/e2e/lib/integration-matrix"
# What the gate runs of a release (the helpers are the node's
# BUILT_IN_HELPERS, and pill-printenv, which hands a config its secret).
programs=(pill-hub pill-node pill-dropbox-sign pill-quickbooks pill-zoho-cliq pill-printenv)

die() { echo "release-connect-gate: $*" >&2; exit 2; }
say() { echo "release-connect-gate: $*" >&2; }

cmd="${1:-}"
case "$cmd" in
  scope | stage | run | run-apart | check) shift ;;
  -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) die "scope, stage, run, run-apart or check (--help)" ;;
esac
from="" to="" repo="$(cd "$pill/.." && pwd)" tarball="" commit="" into="" scope="" track="" out="" stand_in="" receipt="" as=""
while [ $# -gt 0 ]; do
  [ $# -ge 2 ] || die "$1 needs a value"
  case "$1" in
    --from) from="$2" ;;
    --to) to="$2" ;;
    --repo) repo="$2" ;;
    --tarball) tarball="$2" ;;
    --commit) commit="$2" ;;
    --into) into="$2" ;;
    --scope) scope="$2" ;;
    --track) track="$2" ;;
    --out) out="$2" ;;
    --stand-in) stand_in="$2" ;;
    --receipt) receipt="$2" ;;
    --user) as="$2" ;;
    *) die "unknown argument $1 (--help)" ;;
  esac
  shift 2
done

if [ "$cmd" = scope ]; then
  [ -n "$to" ] || die "scope needs --to <commit>"
  all() { say "every built-in is tried: $1"; echo all; exit 0; }
  [ -n "$from" ] || all "no release before it to compare with"
  for c in "$from" "$to"; do
    [[ "$c" =~ ^[0-9a-f]{7,40}$ ]] || all "'$c' is no commit"
    git -C "$repo" rev-parse --verify --quiet "$c^{commit}" >/dev/null 2>&1 || all "this checkout has no commit $c"
  done
  command -v node >/dev/null 2>&1 || all "no node here to read what changed"
  decision="$(node "$matrix/gate-paths.mjs" --changed-paths "$from..$to" --repo "$repo" ${track:+--track "$track"})" || all "what changed since $from could not be read"
  # skip, all or ids, a tab, and why.
  read_it='const j = JSON.parse(process.argv[1]); const ids = j.scope === "manifests" ? j.slugs.join(",") : "";
    console.log(`${j.run === false ? "skip" : ids || "all"}\t${j.reason}${j.run ? `; ${j.scope_reason}` : ""}`);
    if (j.confinement.length) console.error(`release-connect-gate: MAC RUN OWED: node confinement code changed (${j.confinement.join(", ")}): run the gate with --os macos on a real Mac too`);'
  said="$(node -e "$read_it" "$decision")" || all "the decision could not be read"
  say "since ${from:0:12}: ${said#*$'\t'}"
  echo "${said%%$'\t'*}"
  exit 0
fi

[ -f "$tarball" ] || die "$cmd needs --tarball <file>${tarball:+ (no $tarball)}"
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || die "--commit is the full commit (40 lowercase hex digits), not '$commit'"
top="$(basename "$tarball" .tar.gz)"
[[ "$top" == pill-v*-linux-x86_64 ]] || die "--tarball is a release's pill-v<version>-linux-x86_64.tar.gz, not $(basename "$tarball")"

# The gate's programs and the web app out of the tarball, into <dir>/<top>:
# each a file, or a folder, of its own. A link would be followed by what
# hashes, packs and runs them, to something the release does not ship.
unpack() { # dir
  local p
  tar -xzf "$tarball" -C "$1" "${programs[@]/#/$top/}" "$top/app" || { say "$(basename "$tarball") does not hold ${programs[*]} and app/"; return 1; }
  for p in "${programs[@]}"; do
    [ -f "$1/$top/$p" ] && [ ! -L "$1/$top/$p" ] || { say "$(basename "$tarball")'s $p is not a file"; return 1; }
  done
  for p in "$top" "$top/app"; do
    [ -d "$1/$p" ] && [ ! -L "$1/$p" ] || { say "$(basename "$tarball")'s $p is not a folder"; return 1; }
  done
}

if [ "$cmd" = stage ]; then
  [ -n "$into" ] || die "stage needs --into <new folder>"
  [ ! -e "$into" ] || die "$into is there already: stage makes a new folder"
  git -C "$repo" rev-parse --verify --quiet "$commit^{commit}" >/dev/null 2>&1 || die "$repo has no commit $commit"
  staged=0
  slim="$(mktemp -d "${TMPDIR:-/tmp}/rcg.XXXXXX")"
  # Whole, or not there.
  trap 'rm -rf "$slim"; [ "$staged" = 1 ] || rm -rf "$into"' EXIT
  # The ) on a line of its own is for bash 5.2: see interrupts in
  # pill/scripts/install.sh.
  trap 'exit 130
)' INT
  trap 'exit 143
)' TERM HUP
  unpack "$slim" || exit 3
  mkdir -p "$into/connect-gate"
  git -C "$repo" archive --format=tar "$commit" | tar -xf - -C "$into"
  # No extended attributes: macOS's tar packs each as a `._` file beside its
  # own, which the gate's machine would unpack as more of the web app.
  meta=(--no-xattrs)
  case "$(tar --version 2>/dev/null)" in *bsdtar*) meta+=(--no-mac-metadata) ;; esac
  COPYFILE_DISABLE=1 tar "${meta[@]}" -czf "$into/connect-gate/$top.tar.gz" -C "$slim" "$top"
  # Read by Python: macOS's tar does not list the `._` files it packed.
  python3 -I -c 'import sys, tarfile; sys.exit(any(m.name.rsplit("/", 1)[-1].startswith("._") for m in tarfile.open(sys.argv[1], "r:gz")))' "$into/connect-gate/$top.tar.gz" \
    || { say "the tarball staged holds AppleDouble (._) files, or could not be read: its web app would be another than the release's"; exit 3; }
  staged=1
  echo "$into"
  exit 0
fi

[ -n "$scope" ] && [ "$scope" != skip ] || die "$cmd needs --scope all or the built-ins' ids"
command -v node >/dev/null 2>&1 || { say "node is needed"; exit 3; }
case "$track" in redpill | stable) ;; *) die "--track is redpill or stable" ;; esac
if [ "$cmd" = check ]; then
  [ -f "$receipt" ] || die "check needs --receipt <gate.json>${receipt:+ (no $receipt)}"
else
  [ -n "$out" ] || die "run needs --out <folder>"
  [ -z "$stand_in" ] || [ -x "$stand_in" ] || die "--stand-in $stand_in is not a program"
  [ "$(uname -s) $(uname -m)" = "Linux x86_64" ] || { say "the tarball's programs run on Linux x86_64, not here"; exit 3; }
  if [ "$cmd" = run-apart ]; then
    [[ "$as" =~ ^[a-z][a-z0-9-]{0,30}$ ]] && [ "$as" != root ] || die "run-apart needs --user <name>, never root"
  fi
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/rcg.XXXXXX")"
trap 'rm -rf "$work"' EXIT
# Their ) as in stage's.
trap 'exit 130
)' INT
trap 'exit 143
)' TERM HUP
unpack "$work" || exit 3
shipped=(--programs "$work/$top" --need "$(IFS=,; echo "${programs[*]}")" --app "$work/$top/app" --expected-commit "$commit")
if [ "$cmd" = check ]; then
  node "$matrix/gate-verdict.mjs" --check-receipt "$receipt" "${shipped[@]}" --expect "$scope" --track "$track"
  exit
fi

# What the built-ins in scope install with, each run once: exit 3 on one that
# does not, before anything is built.
needs="$(node "$matrix/gate-verdict.mjs" --installers "$scope" --track "$track")" || exit 3
for t in $needs; do
  "$t" --version >/dev/null 2>&1 || { say "$t does not run here, and built-ins to try install with it: they would pass untried"; exit 3; }
done

# Chrome as the gate looks for it: CHROME, one on PATH, else the pinned
# headless shell (which puts the libraries it lacks in place).
if [ -z "${CHROME:-}" ]; then
  for c in google-chrome-stable google-chrome chromium chromium-browser; do
    if CHROME="$(command -v "$c")"; then break; fi
  done
  [ -n "$CHROME" ] || CHROME="$(sh "$pill/client/sync/bench/chrome.sh")" || { say "no headless Chrome (client/sync/bench/chrome.sh)"; exit 3; }
fi
export CHROME

if [ -z "$stand_in" ]; then
  say "building stand_in_node (the UI tier's stand-in; no release ships it)"
  (cd "$pill" && env -u CARGO_TARGET_DIR cargo build --locked -p pill-sync --example stand_in_node --target-dir "$pill/target" >&2) \
    || { say "stand_in_node did not build"; exit 3; }
  stand_in="$pill/target/debug/examples/stand_in_node"
fi

if [ "$cmd" = run-apart ]; then
  them=(sudo -n -H -u "$as")
  id "$as" >/dev/null 2>&1 || sudo -n useradd --create-home --shell /bin/bash "$as" || { say "no user $as, and none could be made"; exit 3; }
  if "${them[@]}" sudo -n true >/dev/null 2>&1; then say "$as may become root: nothing is run as it"; exit 3; fi
  # What the caller runs once the gate is done, and what is as good as root.
  # A folder with the sticky bit lets no one replace another's file.
  node_at="$(command -v node)"
  for p in "$node_at" "$(readlink -f "$node_at")" /var/run/docker.sock; do
    while [ -n "$p" ]; do
      if [ -e "$p" ] && [ ! -k "$p" ] && "${them[@]}" test -w "$p"; then say "$as may write $p: nothing is run as it"; exit 3; fi
      case "$p" in /var/run/docker.sock | /) break ;; esac
      p="$(dirname "$p")"
    done
  done
  box=""
  # From here on the caller runs the system's programs and the node looked at
  # above: its own PATH may hold a folder the gate's user could write.
  # pkill answers 1 once it finds none.
  apart_over() {
    local i
    # (Cut here, not by dirname: that would still be looked for on the old one.)
    PATH="${node_at%/*}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
    for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25; do
      sudo -n pkill -KILL -u "$as" >/dev/null 2>&1 || break
      sleep 0.2
    done
  }
  trap 'apart_over; case "$box" in */gate.??????) sudo -n rm -rf -- "$box" ;; esac; rm -rf "$work"' EXIT
  box="$("${them[@]}" mktemp -d "$(getent passwd "$as" | cut -d: -f6)/gate.XXXXXX")" && [ -n "$box" ] || { say "$as has no folder of its own to run in"; exit 3; }
  root="$(cd "$pill/.." && pwd)"
  # Given through pipes: nothing of the caller's need be open to it.
  tar -C "$root" --exclude=./.git --exclude=./pill/target --exclude=./pill/client/app/dist --exclude=node_modules -cf - . | "${them[@]}" sh -c 'mkdir "$1/tree" && tar -xf - -C "$1/tree"' sh "$box"
  tar -C "$work" -czf - "$top" | "${them[@]}" sh -c 'cat >"$1"' sh "$box/$top.tar.gz"
  "${them[@]}" sh -c 'cat >"$1" && chmod 755 "$1"' sh "$box/stand_in_node" <"$stand_in"
  # A program of the caller's it cannot run is copied too, with its folder.
  node_bin="$(dirname "$node_at")"
  if ! "${them[@]}" "$node_bin/node" --version >/dev/null 2>&1; then
    node_root="$(cd "$(dirname "$(readlink -f "$node_bin/node")")/.." && pwd)"
    tar -C "$node_root" -cf - . | "${them[@]}" sh -c 'mkdir "$1/node" && tar -xf - -C "$1/node"' sh "$box"
    node_bin="$box/node/bin"
  fi
  if ! "${them[@]}" test -x "$CHROME"; then
    tar -C "$(dirname "$CHROME")" -cf - . | "${them[@]}" sh -c 'mkdir "$1/chrome" && tar -xf - -C "$1/chrome"' sh "$box"
    CHROME="$box/chrome/$(basename "$CHROME")"
  fi
  # uv may be anywhere on the caller's PATH: linked, or copied, into one of
  # its own. (npm comes with node.) That each runs there, `run` checks.
  "${them[@]}" mkdir "$box/bin"
  for t in uv uvx; do
    at="$(command -v "$t")" || continue
    if "${them[@]}" "$at" --version >/dev/null 2>&1; then "${them[@]}" ln -s "$at" "$box/bin/$t"
    else "${them[@]}" sh -c 'cat >"$1" && chmod 755 "$1"' sh "$box/bin/$t" <"$at"; fi
  done
  say "running the gate as $as, in $box"
  rc=0
  # From its own folder: the caller's may be closed to it. Waited for, so a
  # signal ends it at once.
  "${them[@]}" sh -c 'cd "$1" && shift && exec "$@"' sh "$box" env -i HOME="$box" USER="$as" LOGNAME="$as" SHELL=/bin/bash LANG=C.UTF-8 LC_ALL=C.UTF-8 \
    PATH="$box/bin:$node_bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" CHROME="$CHROME" \
    bash "$box/tree/pill/scripts/release-connect-gate.sh" run --tarball "$box/$top.tar.gz" --commit "$commit" --scope "$scope" --track "$track" \
    --out "$box/out" --stand-in "$box/stand_in_node" </dev/null &
  wait "$!" || rc=$?
  # Nothing it left running outlives it, or touches what is read next.
  apart_over
  mkdir -p "$out"
  "${them[@]}" cat "$box/out/gate.json" >"$out/gate.json" 2>/dev/null || rm -f "$out/gate.json"
  [ "$rc" = 0 ] || exit "$rc"
  # Its own word is not taken: held here to the tarball, by this checkout.
  node "$matrix/gate-verdict.mjs" --check-receipt "$out/gate.json" "${shipped[@]}" --expect "$scope" --track "$track" || exit 3
  exit 0
fi

cp "$stand_in" "$work/$top/stand_in_node"
node "$matrix/gate-verdict.mjs" --write-manifest "$work/bins.json" "${shipped[@]}" --beside stand_in_node || exit 3
rm -rf "$pill/client/app/dist"
mkdir -p "$pill/client/app"
cp -R "$work/$top/app" "$pill/client/app/dist"

tried=(--force-full)
[ "$scope" = all ] || tried=(--force --only "$scope")
rc=0
bash "$gate" "${tried[@]}" --track "$track" --out "$out" --known-waivers "$matrix/known-waivers.txt" \
  --bin-dir "$work/$top" --bin-manifest "$work/bins.json" --expected-commit "$commit" --require-bin-dir || rc=$?
[ "$rc" = 0 ] || { say "the gate did not pass (exit $rc)"; exit "$rc"; }
node "$matrix/gate-verdict.mjs" --check-receipt "$out/gate.json" "${shipped[@]}" --expect "$scope" --track "$track" || exit 3
