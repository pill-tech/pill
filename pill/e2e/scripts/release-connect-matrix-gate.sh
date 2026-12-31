#!/usr/bin/env bash
# The release gate for built-in integrations: when a release's changes touch a
# built-in's manifest, the hub's or node's integration code, the integrations
# wire model, a hosted server's sign-in, the plugin installer, Pill's own
# helper programs, the record's integration rows, the way in, Settings →
# Integrations or the gate's own harness
# (lib/integration-matrix/gate-paths.mjs), it runs the connect matrix and fails
# on any breach that is not a known waiver:
#
#   Tier 1  e2e/integration-connect-matrix.mjs --gate     install → connect →
#           profile → synthetic secret → test on a real pill-hub + pill-node
#   Tier 2  e2e/integration-connect-ui-matrix.mjs --gate  every Connect sheet in
#           the real web client, Desktop/iPad/Phone × Dark/Light
#
# On a Mac (Tier 1 for macos) it first runs the live Seatbelt smoke
# (scripts/seatbelt-smoke.sh): the node's own test that a call from elsewhere
# is held by the real /usr/bin/sandbox-exec. It is a check of its own in
# gate.json (`checks.seatbelt_smoke`), never a breach and never waived; its log
# is seatbelt-smoke.log beside it. Where the smoke is no part of the run (Linux)
# and the changes touch node confinement code (integration_egress*,
# integrations/imagemagick*), it says that a Mac run (--os macos) is still owed:
# a notice, never the verdict.
#
# Both start their own ephemeral hub (throwaway data folders, release check
# off) and pair their own node. Before anything else (the build included) this
# script drops every setting that could point a run at a live hub (PILL_HUB_*,
# PILL_DEMO_HUB_*) and refuses to run while anything in the environment still
# names pill.tail; the tiers then run under a throwaway HOME. Run it on a build
# sandbox (job_start on boat.dev), never a member's machine.
#
# A job_start upload carries no .git, so resolve the changed files where .git
# is (the thread) first, then put them in the job's command (an inline
# $(git diff ...) in the job is --files "", a bad call: exit 2):
#
#   # in the thread, before the job: the changed files as one list
#   files="$(git diff --name-only origin/main...HEAD | paste -sd, -)"
#   # the job's command (job_start, sandbox: { size: "xlarge" }, folder: the
#   # repository's root), with "$files" written out
#   bash pill/e2e/scripts/release-connect-matrix-gate.sh --build \
#     --files "$files" \
#     --known-waivers pill/e2e/lib/integration-matrix/known-waivers.txt \
#     --out pill/e2e/out/gate
#
# Which changes:  --changed-paths BASE..HEAD (git diff --name-only, in --repo,
#                 default the repository holding this script; needs .git) ·
#                 --files a,b · --stdin (one path a line; `git diff
#                 --name-status` lines too) · --force (run whatever changed)
# What runs:      every built-in offered, unless every change is inside the
#                 folders of some of them (or is a document): then those, and
#                 the ones that sign in with them or they with
#                 (gate-paths.mjs, `scope`). --force-full runs them all
#                 whatever changed · --only id,id (these, both tiers) ·
#                 --tier1-only · --tier2-only ·
#                 --os linux|macos (Tier 1; default this machine's)
#                 --track redpill|stable: the release track the hubs are on
#                 (default redpill, where a release goes first; a Stable
#                 release's gate says stable, which may offer less)
# Waivers:        --known-waivers FILE (`id:kind` / `id:code` a line, `#`
#                 comments; none by default): breaches known before the
#                 release, subtracted from the verdict; gate.json lists the
#                 waived and the new ones. An id is never `*` (no glob):
#                 a line with `*` in its id is a bad call.
#                 The release baseline: lib/integration-matrix/known-waivers.txt.
#                 A crashed tier, a cell that could not run, or a breach that
#                 says a check did not run (harness_crash,
#                 profile_row_unreadable, harness, rows-unreadable,
#                 what-runs-missing, browser-choice-missing,
#                 pairing-not-tried) is never waived: a file naming one is a
#                 bad call.
# How:            both tiers at once, each with a HOME of its own. Tier 2 runs
#                 --ui-workers N browsers at a time over --ui-shards M parts of
#                 each cell; by default what the machine's CPUs and memory
#                 hold beside Tier 1 (6 on 16 CPUs). Every built-in must be in
#                 the reports exactly once in Tier 1, and once in each cell and
#                 phase of Tier 2 (the macOS phase, with a stand-in Mac paired,
#                 is the macOS-only ones' alone): a gap is a crash, never
#                 waived.
# Where:          --out DIR (reports + gate.json; default a temp folder)
# Programs:       --bin-dir DIR: pill-hub, pill-node and, beside it, Pill's own
#                 helpers and (Tier 2) stand_in_node or examples/stand_in_node,
#                 built already. Default pill/target/release. Tier 2 looks only
#                 there, so when it runs another folder's programs are copied
#                 there first, over what it holds.
#                 --bin-manifest FILE --expected-commit SHA (always both; all
#                 40 characters): { "commit", "binaries": { NAME: { "sha256",
#                 "relpath"? } }, "dist"?: { "sha256" } }. Each program both
#                 tiers run is checked against it, and the commit. Any
#                 mismatch, gap or manifest that cannot be read is exit 3, or
#                 with --build a fresh build of them and the web app.
#                 --require-bin-dir: never that build; exit 3 instead.
#                 "dist" is the digest of client/app/dist (gate-verdict.mjs
#                 --dist-digest DIR prints it): another one there is exit 3.
#                 gate.json's dist_verified is true only when it was checked.
#                 A release's own: pill/scripts/release-connect-gate.sh
# Build:          --build compiles pill-hub, pill-node, Pill's own helpers
#                 the node runs from beside it (pill-dropbox-sign,
#                 pill-quickbooks, pill-zoho-cliq, pill-printenv) and stand_in_node
#                 (release, into pill/target) and the web app when its
#                 dist is missing, before the run. Programs --bin-manifest proves are not
#                 built again; --bin-dir with no manifest proves nothing, so
#                 --build builds unless --require-bin-dir. The Seatbelt smoke
#                 builds its test into pill/target too, whatever is given
# Other:          --dry-run prints the decision and the commands, runs nothing
#
# Exits 0 on a skip or a pass, 1 on new breaches, 2 on a bad call or an unsafe
# environment, 3 when a check did not run: a tier crashed, a cell or a built-in
# was not tried (new breaches beside it or not), what a tier needs is missing or
# not what its manifest says, or --build failed. 4 when the Seatbelt smoke did
# not pass and nothing else failed (with either of those too it is 1 or 3:
# gate.json says both).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
e2e="$(cd "$here/.." && pwd)"
pill="$(cd "$e2e/.." && pwd)"
repo="$(cd "$pill/.." && pwd)"
verdict_js="$e2e/lib/integration-matrix/gate-verdict.mjs"
# The node's BUILT_IN_HELPERS, run from beside it: without them their installs are refused, a P2 that gates nothing.
helpers=(pill-dropbox-sign pill-quickbooks pill-zoho-cliq)
# The node's workspace's own, beside it too: without it a config reads its secret through the system's printenv.
node_helpers=(pill-printenv)

die() { echo "[connect-gate] $*" >&2; exit 2; }
log() { echo "[connect-gate] $*" >&2; }

range="" files="" use_stdin=0 force=0 tier1=1 tier2=1 only="" track="" out="" bin_dir="" os="" build=0 dry=0 git_repo="$repo" waivers=""
force_full=0 bin_manifest="" expected_commit="" require_bins=0 ui_workers="" ui_shards=""
while [ $# -gt 0 ]; do
  case "$1" in
    --changed-paths) [ $# -ge 2 ] || die "--changed-paths needs BASE..HEAD"; range="$2"; shift 2 ;;
    --changed-paths=*) range="${1#*=}"; shift ;;
    --repo) [ $# -ge 2 ] || die "--repo needs a folder"; git_repo="$2"; shift 2 ;;
    --files) [ $# -ge 2 ] || die "--files needs a list"; files="${files:+$files,}$2"; shift 2 ;;
    --files=*) files="${files:+$files,}${1#*=}"; shift ;;
    --stdin) use_stdin=1; shift ;;
    --force) force=1; shift ;;
    --force-full) force_full=1; shift ;;
    --tier1-only) tier2=0; shift ;;
    --tier2-only) tier1=0; shift ;;
    --only) [ $# -ge 2 ] || die "--only needs ids"; only="$2"; shift 2 ;;
    --only=*) only="${1#*=}"; shift ;;
    --track) [ $# -ge 2 ] || die "--track needs redpill or stable"; track="$2"; shift 2 ;;
    --track=*) track="${1#*=}"; shift ;;
    --known-waivers) [ $# -ge 2 ] || die "--known-waivers needs a file"; waivers="$2"; shift 2 ;;
    --known-waivers=*) waivers="${1#*=}"; shift ;;
    --out) [ $# -ge 2 ] || die "--out needs a folder"; out="$2"; shift 2 ;;
    --out=*) out="${1#*=}"; shift ;;
    # Empty (an unset variable) is a bad call, never "not given": that would run programs nothing checked.
    --bin-dir) [ -n "${2:-}" ] || die "--bin-dir needs a folder"; bin_dir="$2"; shift 2 ;;
    --bin-dir=*) bin_dir="${1#*=}"; [ -n "$bin_dir" ] || die "--bin-dir needs a folder"; shift ;;
    --bin-manifest) [ -n "${2:-}" ] || die "--bin-manifest needs a file"; bin_manifest="$2"; shift 2 ;;
    --bin-manifest=*) bin_manifest="${1#*=}"; [ -n "$bin_manifest" ] || die "--bin-manifest needs a file"; shift ;;
    --expected-commit) [ -n "${2:-}" ] || die "--expected-commit needs a commit"; expected_commit="$2"; shift 2 ;;
    --expected-commit=*) expected_commit="${1#*=}"; [ -n "$expected_commit" ] || die "--expected-commit needs a commit"; shift ;;
    --require-bin-dir) require_bins=1; shift ;;
    --ui-workers) [ -n "${2:-}" ] || die "--ui-workers needs a number"; ui_workers="$2"; shift 2 ;;
    --ui-workers=*) ui_workers="${1#*=}"; [ -n "$ui_workers" ] || die "--ui-workers needs a number"; shift ;;
    --ui-shards) [ -n "${2:-}" ] || die "--ui-shards needs a number"; ui_shards="$2"; shift 2 ;;
    --ui-shards=*) ui_shards="${1#*=}"; [ -n "$ui_shards" ] || die "--ui-shards needs a number"; shift ;;
    --os) [ $# -ge 2 ] || die "--os needs linux or macos"; os="$2"; shift 2 ;;
    --os=*) os="${1#*=}"; shift ;;
    --build) build=1; shift ;;
    --dry-run) dry=1; shift ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown flag $1 (see --help)" ;;
  esac
done
[ "$tier1$tier2" != "00" ] || die "--tier1-only and --tier2-only leave nothing to run"
case "$os" in ""|linux|macos) ;; *) die "--os is linux or macos" ;; esac
case "$track" in ""|redpill|stable) ;; *) die "--track is redpill or stable" ;; esac
[ -n "$range" ] || [ -n "$files" ] || [ "$use_stdin" = 1 ] || [ "$force" = 1 ] || [ "$force_full" = 1 ] \
  || die "give --changed-paths BASE..HEAD, --files a,b, --stdin, --force or --force-full"
[ "$force_full" = 0 ] || [ -z "$only" ] || die "--force-full runs every built-in: not with --only"
if [ -z "$bin_dir" ] && { [ -n "$bin_manifest$expected_commit" ] || [ "$require_bins" = 1 ]; }; then
  die "--bin-manifest, --expected-commit and --require-bin-dir are about --bin-dir's programs: give it"
fi
[ -z "$expected_commit" ] || [ -n "$bin_manifest" ] || die "--expected-commit needs --bin-manifest, which says what the programs are"
[ -z "$bin_manifest" ] || [ -n "$expected_commit" ] || die "--bin-manifest needs --expected-commit: hashes alone never say what the programs were built from"
[[ -z "$expected_commit" || ( "$expected_commit" =~ ^[0-9a-fA-F]{40}$ && ! "$expected_commit" =~ ^0+$ ) ]] || die "--expected-commit is a full commit (40 characters), not $expected_commit"
for n in "$ui_workers" "$ui_shards"; do
  case "$n" in "") ;; 0*|*[!0-9]*|????*) die "--ui-workers and --ui-shards are whole numbers from 1 to 999, not $n" ;; esac
done
if [ -n "$only" ]; then only="$(node "$verdict_js" --check-only "$only" ${track:+--track "$track"})" || die "bad --only"; fi
if [ -n "$waivers" ]; then
  [ -f "$waivers" ] || die "no waiver file $waivers"
  waivers="$(cd "$(dirname "$waivers")" && pwd)/$(basename "$waivers")"
  node "$verdict_js" --check-waivers "$waivers" >/dev/null || die "bad waiver file $waivers"
fi

# ---------------------------------------------------------------- decide
args=()
[ -n "$range" ] && args+=(--changed-paths "$range" --repo "$git_repo")
[ -n "$files" ] && args+=(--files "$files")
[ "$use_stdin" = 1 ] && args+=(--stdin)
[ "$force" = 1 ] && args+=(--force)
[ "$force_full" = 1 ] && args+=(--force-full)
decision="$(node "$e2e/lib/integration-matrix/gate-paths.mjs" "${args[@]}" ${track:+--track "$track"})" || die "could not read the changed paths"
run="$(printf '%s' "$decision" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>process.stdout.write(String(JSON.parse(s).run)))')"
# A change inside some built-ins' own folders tries those; the member's own --only stands.
if [ "$run" = true ] && [ -z "$only" ]; then
  only="$(printf '%s' "$decision" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const j=JSON.parse(s);process.stdout.write(j.scope==="manifests"?j.slugs.join(","):"")})')"
fi

# gate.json, always through gate-verdict.mjs (JSON escaping, waivers): verdict [--tier1 N] [--tier2 N] [--expect all|ids] [--error why]
verdict() { node "$verdict_js" --out "$out" --decision "$decision" --track "${track:-redpill}" ${waivers:+--known-waivers "$waivers"} "$@"; }

if [ "$run" != true ]; then
  echo "skip: no integration/auth/setup-sheet/node-runner changes"
  if [ -n "$out" ] && [ "$dry" = 0 ]; then verdict >/dev/null; fi
  exit 0
fi
log "run: $(printf '%s' "$decision" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const j=JSON.parse(s);process.stdout.write(j.reason+(j.matched.length?": "+j.matched.slice(0,8).map(m=>m.path).join(", ")+(j.matched.length>8?", …":""):""))})')"
log "tries: ${only:-every built-in offered}"

# ---------------------------------------------------------------- plan
[ -n "$out" ] || out="$(mktemp -d "${TMPDIR:-/tmp}/connect-gate.XXXXXX")"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
# Where cargo puts what --build compiles, and the one place Tier 2 (the demo it drives) looks.
built_dir="$pill/target/release"
given_bins="$bin_dir"
bin_dir="${bin_dir:-$built_dir}"
if [ "$tier2" = 1 ]; then
  ui_plan="$(node "$verdict_js" --ui-plan "${only:-all}" ${track:+--track "$track"})" || die "could not plan Tier 2"
  ui_workers="${ui_workers:-${ui_plan% *}}" ui_shards="${ui_shards:-${ui_plan#* }}"
fi
plan_tiers() {
t1=(node "$e2e/integration-connect-matrix.mjs" --gate --tier 1 --bin-dir "$bin_dir" --json "$out/tier1.json" --markdown "$out/tier1.md")
[ -n "$os" ] && t1+=(--os "$os")
[ -n "$only" ] && t1+=(--only "$only")
[ -n "$track" ] && t1+=(--track "$track")
t2=(node "$e2e/integration-connect-ui-matrix.mjs" --gate --json "$out/tier2.json" --markdown "$out/tier2.md" --shots "$out/tier2-shots" --parts "$out/tier2-parts" --workers "$ui_workers" --shards "$ui_shards")
[ -n "$only" ] && t2+=(--only "$only")
[ -n "$track" ] && t2+=(--track "$track")
return 0
}
plan_tiers
# The Seatbelt smoke goes with Tier 1 for macos: said, or this machine's own.
seatbelt=0
if [ "$tier1" = 1 ]; then
  case "${os:-$(uname -s)}" in macos|Darwin) seatbelt=1 ;; esac
fi
# Without it, a change to node confinement code is not proved on a Mac: said
# beside the plan and the verdict, whatever that is.
owed=""
if [ "$seatbelt" = 0 ]; then
  owed="$(printf '%s' "$decision" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>process.stdout.write(JSON.parse(s).confinement.join(", ")))')"
fi
mac_owed() {
  [ -z "$owed" ] || echo "MAC RUN OWED: node confinement code changed ($owed) and the macOS Seatbelt smoke did not run here. Before release, run this gate with --os macos on a real Mac."
}

if [ "$dry" = 1 ]; then
  echo "decision: $decision"
  echo "programs: $bin_dir${bin_manifest:+ (checked against $bin_manifest, commit $expected_commit)}"
  echo "waivers: ${waivers:-none}"
  [ "$seatbelt" = 1 ] && echo "seatbelt-smoke: $out/seatbelt-smoke.log"
  [ "$tier1" = 1 ] && echo "tier1: ${t1[*]}"
  [ "$tier2" = 1 ] && echo "tier2: ${t2[*]}"
  mac_owed
  exit 0
fi
# An earlier run's reports in the same folder are never this run's verdict.
rm -rf "$out/gate.json" "$out/tier1.json" "$out/tier1.md" "$out/tier1.log" "$out/tier2.json" "$out/tier2.md" "$out/tier2.log" "$out/tier2-parts" "$out/bins.json" "$out/dist.json" "$out/seatbelt-smoke.log"

# ---------------------------------------------------------------- isolate (before any build)
# Nothing that could reach a live hub: the harnesses make their own.
for v in $(env | sed -n 's/^\(PILL_HUB_[A-Za-z0-9_]*\)=.*/\1/p; s/^\(PILL_DEMO_HUB_[A-Za-z0-9_]*\)=.*/\1/p'); do
  log "dropping $v from the run's environment"
  unset "$v"
done
export PILL_HUB_RELEASE_CHECK_MS=0
# Read whole, then matched: no early-closed pipe under pipefail, which would
# read as an environment that names none.
if grep -qi 'pill\.tail' <<<"$(env)"; then
  bad="$(env | grep -i 'pill\.tail' | cut -d= -f1 | tr '\n' ' ')"
  verdict --error "refused: the environment names pill.tail ($bad)" >/dev/null || true
  die "refusing: the environment still names pill.tail ($bad)"
fi

# ---------------------------------------------------------------- the run's own folder
# Short: a hub's command socket is under it, and a socket's path has room for about 100 characters.
scratch="$(mktemp -d "${TMPDIR:-/tmp}/cg.XXXXXX")"
pids=()
cleanup() {
  # Each tier is a process group of its own: its workers, hubs and browsers go with it.
  if [ ${#pids[@]} -gt 0 ]; then
    # But the hub and nodes Tier 1 starts, each in a group of its own (e2e/lib/proc.mjs): only Tier 1 can stop those, as
    # it is told to end. So a tier is killed only when it has not ended by itself in 5 s.
    for p in "${pids[@]}"; do kill -TERM -- "-$p" 2>/dev/null || true; done
    local left i
    for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25; do
      left=0
      for p in "${pids[@]}"; do if kill -0 -- "-$p" 2>/dev/null; then left=1; fi; done
      [ "$left" = 1 ] || break
      sleep 0.2
    done
    for p in "${pids[@]}"; do kill -KILL -- "-$p" 2>/dev/null || true; done
  fi
  rm -rf "$scratch" 2>/dev/null || true
}
trap cleanup EXIT
# The ) on a line of its own is for bash 5.2: see interrupts in pill/scripts/install.sh.
trap 'exit 130
)' INT
trap 'exit 143
)' TERM HUP

# ---------------------------------------------------------------- programs built already
# stage DIR INTO [flags]: DIR's programs, checked, where the tiers look; what was staged goes in gate.json.
need=(pill-hub pill-node)
[ "$tier1" = 1 ] && need+=("${helpers[@]}" "${node_helpers[@]}")
[ "$tier2" = 1 ] && need+=(stand_in_node)
stage() {
  local from="$1" into="$2" said; shift 2
  said="$(node "$verdict_js" --stage-bins "$from" --into "$into" --need "$(IFS=,; echo "${need[*]}")" "$@")" || return 1
  printf '%s\n' "$said" >"$out/bins.json"
}
compile="$build" fresh_dist=0
dist="$pill/client/app/dist"
proof=()
if [ -n "$bin_manifest" ]; then
  into="$scratch/bin"
  [ "$tier2" = 1 ] && into="$built_dir"
  if stage "$bin_dir" "$into" --bin-manifest "$bin_manifest" --expected-commit "$expected_commit"; then
    log "programs from $bin_dir match $bin_manifest: not built again"
    bin_dir="$into" compile=0
    proof=(--bin-manifest "$bin_manifest" --expected-commit "$expected_commit")
  elif [ "$build" = 1 ] && [ "$require_bins" = 0 ]; then
    log "programs from $bin_dir are not what $bin_manifest says: not used, building them and the web app"
    # Nor is a web app that came with them: nothing this manifest says is believed.
    bin_dir="$built_dir" fresh_dist=1
  else
    verdict --error "the programs in $bin_dir are not what $bin_manifest says" >/dev/null || true
    log "refused: the programs in $bin_dir are not what $bin_manifest says"
    exit 3
  fi
elif [ -n "$given_bins" ] && [ "$require_bins" = 1 ]; then
  compile=0
elif [ -n "$given_bins" ] && [ "$build" = 1 ]; then
  log "nothing says what the programs in $bin_dir are (no --bin-manifest): not used, building them"
  bin_dir="$built_dir"
fi

# ---------------------------------------------------------------- build / preflight
if [ "$compile" = 1 ] || { [ "$build" = 1 ] && [ "$tier2" = 1 ] && [ ! -f "$dist/index.html" ]; }; then
  # Everything into pill/target: Tier 2 (and the demo it drives) only looks there.
  set +e
  (
    set -euo pipefail
    cd "$pill"
    unset CARGO_TARGET_DIR
    if [ "$compile" = 1 ]; then
      # Linux's tools alone: on a Mac the script refuses to run.
      if [ "$(uname -s)" = Linux ] && [ -f scripts/boat-rust-tools.sh ]; then bash scripts/boat-rust-tools.sh >&2; . scripts/boat-rust-env.sh; fi
      # The hub and the helpers in one call: a second one builds what they share again, with the features it alone asks.
      cargo build --release --locked -p pill-hub --bin pill-hub -p pill-plugin "${helpers[@]/#/--bin=}" >&2
      # pill-node is a workspace of its own (crates/node/Cargo.toml).
      cargo build --release --locked --manifest-path crates/node/Cargo.toml --bin pill-node "${node_helpers[@]/#/--bin=}" --target-dir "$pill/target" >&2
      if [ "$tier2" = 1 ]; then cargo build --release --locked -p pill-sync --example stand_in_node >&2; fi
    fi
    if [ "$tier2" = 1 ]; then
      if [ "$fresh_dist" = 1 ] || [ ! -f client/app/dist/index.html ]; then
        # The app compiles client/sync's sources too (fflate): its packages first, as pill-redpill-release does.
        npm --prefix client/sync ci --ignore-scripts --no-audit --no-fund >&2
        npm --prefix client/app ci --ignore-scripts --no-audit --no-fund >&2
        npm --prefix client/app run build >&2
      fi
    fi
  )
  built=$?
  set -e
  if [ "$built" != 0 ]; then
    verdict --error "build failed (exit $built)" >/dev/null || true
    log "build failed (exit $built)"
    exit 3
  fi
fi

missing=()
if [ "$tier1" = 1 ]; then
  for b in pill-hub pill-node; do [ -x "$bin_dir/$b" ] || missing+=("tier1: $bin_dir/$b"); done
  # Beside the pill-node that runs, a link followed, as the node looks for them.
  beside="$(dirname "$(readlink -f "$bin_dir/pill-node" 2>/dev/null || echo "$bin_dir/pill-node")")"
  for b in "${helpers[@]}" "${node_helpers[@]}"; do { [ -f "$beside/$b" ] && [ -x "$beside/$b" ]; } || missing+=("tier1: $beside/$b"); done
fi
if [ "$tier2" = 1 ]; then
  for b in pill-hub pill-node; do [ -x "$bin_dir/$b" ] || missing+=("tier2: $bin_dir/$b"); done
  [ -x "$bin_dir/examples/stand_in_node" ] || { [ "$bin_dir" != "$built_dir" ] && [ -x "$bin_dir/stand_in_node" ]; } || missing+=("tier2: $bin_dir/examples/stand_in_node")
  [ -f "$dist/index.html" ] || missing+=("tier2: pill/client/app/dist (npm --prefix pill/client/app run build)")
  if [ -z "${CHROME:-}" ]; then
    for c in google-chrome-stable google-chrome chromium chromium-browser; do
      if command -v "$c" >/dev/null 2>&1; then CHROME="$(command -v "$c")"; export CHROME; break; fi
    done
  fi
  [ -n "${CHROME:-}" ] || missing+=("tier2: a Chrome (set CHROME)")
fi
if [ ${#missing[@]} -gt 0 ]; then
  printf '[connect-gate] missing (give --build, or build first):\n' >&2
  printf '  %s\n' "${missing[@]}" >&2
  verdict --error "missing build outputs: ${missing[*]}" >/dev/null || true
  exit 3
fi

# Which web app Tier 2 opens: checked where the manifest has its digest, and gate.json says which.
if [ "$tier2" = 1 ]; then
  if ! said="$(node "$verdict_js" --check-dist "$dist" ${proof[@]+"${proof[@]}"})"; then
    verdict --error "the web app in pill/client/app/dist is not the one $bin_manifest says, or could not be read" >/dev/null || true
    log "refused: the web app in $dist"
    exit 3
  fi
  printf '%s\n' "$said" >"$out/dist.json"
fi

# Programs given with no manifest: both tiers still run the same ones.
if [ "$tier2" = 1 ] && [ "$bin_dir" != "$built_dir" ]; then
  if ! stage "$bin_dir" "$built_dir"; then
    verdict --error "the programs in $bin_dir could not be put in pill/target/release, where Tier 2 looks" >/dev/null || true
    exit 3
  fi
  bin_dir="$built_dir"
fi
plan_tiers

codes=()
# ---------------------------------------------------------------- seatbelt smoke
# Before the tiers, which would share its CPUs, and the throwaway HOMEs, as
# integration-matrix-macos.sh runs it. The tiers run whatever it says, for their
# reports. A process group of its own, as a tier's, for cleanup: it is a cargo build.
if [ "$seatbelt" = 1 ]; then
  . "$e2e/scripts/seatbelt-smoke.sh"
  log "seatbelt smoke: a confined ImageMagick run (release)"
  set -m
  seatbelt_smoke "$pill" "$pill/target" "$out/seatbelt-smoke.log" </dev/null &
  pids+=($!)
  set +m
  if wait "$!"; then smoke=pass; else smoke=fail; tail -n 40 "$out/seatbelt-smoke.log" >&2 || true; fi
  pids=()
  codes+=(--seatbelt-smoke "$smoke")
  log "seatbelt smoke: $smoke (log $out/seatbelt-smoke.log)"
fi

# ---------------------------------------------------------------- throwaway HOMEs
real_home="${HOME:-/root}"
# Toolchains stay where they are; everything a run writes under HOME is thrown away.
export CARGO_HOME="${CARGO_HOME:-$real_home/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$real_home/.rustup}"
export PATH="$real_home/.local/bin:$CARGO_HOME/bin:$PATH"
# launch N COMMAND...: tier N in the background, its log in $out, its HOME its own. Its TMPDIR too where one is set or
# (Tier 1) both run, if the path stays short enough for a socket. Tier 2 is never the first to set one: with none, it
# keeps its hubs and browsers in /dev/shm (client/app/test/browser.mjs ephemeralTmpdir), each in a new folder.
launch() {
  local n="$1" own="$scratch/$1"; shift
  mkdir -p "$own/home/.config" "$own/home/.local/share" "$own/home/.local/state" "$own/cache" "$own/t"
  # A process group of its own, for cleanup.
  set -m
  (
    export HOME="$own/home" XDG_CONFIG_HOME="$own/home/.config" XDG_DATA_HOME="$own/home/.local/share" XDG_STATE_HOME="$own/home/.local/state" XDG_CACHE_HOME="$own/cache"
    export npm_config_cache="$own/cache/npm"
    if [ ${#own} -le 40 ] && { [ -n "${TMPDIR:-}" ] || [ "$n$tier2" = 11 ]; }; then export TMPDIR="$own/t"; fi
    exec "$@"
  ) </dev/null >"$out/tier$n.log" 2>&1 &
  pids+=($!)
  set +m
}

# ---------------------------------------------------------------- run
# Both at once; what is said about them comes after both, always in the same order.
if [ "$tier1" = 1 ]; then log "tier 1: ${t1[*]}"; launch 1 "${t1[@]}"; p1=$!; fi
if [ "$tier2" = 1 ]; then log "tier 2: ${t2[*]}"; launch 2 "${t2[@]}"; p2=$!; fi
c1=0 c2=0
if [ "$tier1" = 1 ]; then wait "$p1" || c1=$?; codes+=(--tier1 "$c1"); fi
if [ "$tier2" = 1 ]; then wait "$p2" || c2=$?; codes+=(--tier2 "$c2"); fi
pids=()
if [ "$tier1" = 1 ]; then log "tier 1 exit $c1 (log $out/tier1.log)"; tail -n 5 "$out/tier1.log" >&2 || true; fi
if [ "$tier2" = 1 ]; then log "tier 2 exit $c2 (log $out/tier2.log)"; tail -n 3 "$out/tier2.log" >&2 || true; fi

v=0; verdict "${codes[@]}" --expect "${only:-all}" || v=$?
mac_owed
case "$v" in 0|1|3|4) exit "$v" ;; esac
log "could not write the verdict (exit $v)"
# A waiver file gone bad under the run is a bad call still; anything else, a check that did not run.
[ -z "$waivers" ] || node "$verdict_js" --check-waivers "$waivers" >/dev/null || exit 2
exit 3
