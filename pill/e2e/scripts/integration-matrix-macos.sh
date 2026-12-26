#!/usr/bin/env bash
# The integration connect matrix on a cloud macOS sandbox (an Apple Silicon
# Mac a heavy job runs on with `job_start(sandbox: { os: "macos" })`, never a
# developer's own Mac). A fresh cloud Mac has the Xcode command line tools and
# little else, so this puts what the matrix needs in place under $HOME first:
# rustup (the toolchain rust-toolchain.toml pins), node 22, uv, and Homebrew
# when sudo works without a password (8 built-ins fall back to brew on macOS).
# Then it builds pill-hub, pill-node and Pill's own helpers the node runs from
# beside it (release) natively and runs e2e/integration-connect-matrix.mjs with
# the arguments given.
#
#   bash pill/e2e/scripts/integration-matrix-macos.sh --tier all --os macos \
#     --concurrency 4 --json out/wave1c-macos.json --markdown out/wave1c-macos.md --gate
#
# Before the matrix it runs the live Seatbelt smoke: the node's own test that a
# proxied ImageMagick run, held by the real /usr/bin/sandbox-exec, reads its
# strict policy.xml and nothing beside it. It passes only when the test says it
# ran confined (`confinable() = true`, `ran confined, exit Some(0)`, one test
# passed): a skipped or renamed test fails it. Its log is
# out/seatbelt-smoke.log and its result (pass, fail or skipped)
# out/seatbelt-smoke-status. PILL_MATRIX_SKIP_SEATBELT_SMOKE=1 leaves it out of
# a run by hand; with --gate it always runs.
#
# With --gate the gate's result is the code in out/matrix-exit-code: the
# matrix's own (0 pass, 1 breach, 2 crash), or 4 when the matrix passed and the
# Seatbelt smoke did not. This script's own exit code is not it.
#
# It always exits 0 once the matrix ran, so a job's `pull` brings the reports
# back even when the gate fails: the result is in out/matrix-exit-code, the machine's facts in out/macos-env.json and every
# step's log in out/macos-run.log. Paths given are relative to the folder it
# is called from.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/../.." && pwd)"
caller="$(pwd)"
out="${PILL_MATRIX_OUT:-$caller/out}"
mkdir -p "$out"
log="$out/macos-run.log"
: >"$log"
say() { echo "[matrix-macos] $*" | tee -a "$log" >&2; }
fail() { say "FAILED: $*"; echo "setup_failed" >"$out/matrix-exit-code"; exit 0; }
# A report left from an earlier run never stands for this one.
rm -f "$out/matrix-exit-code" "$out/seatbelt-smoke.log" "$out/seatbelt-smoke-status"
gate=0
# `--gate=<anything>` is the gate to the matrix too.
for arg in "$@"; do case "$arg" in --gate | --gate=*) gate=1 ;; esac; done

[ "$(uname -s)" = Darwin ] || fail "this is for a macOS sandbox; uname says $(uname -s)"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/node/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

# ---------------------------------------------------------------- toolchains
t0=$(date +%s)
if ! xcode-select -p >/dev/null 2>&1; then
  fail "no Xcode command line tools (xcode-select -p)"
fi
if ! command -v rustup >/dev/null 2>&1; then
  say "installing rustup"
  RUSTUP_TOOLCHAIN="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$pill/../rust-toolchain.toml")" bash "$pill/scripts/ci/setup-rust.sh" --own-rustup >>"$log" 2>&1 || fail "rustup install"
fi
need_node=1
if command -v node >/dev/null 2>&1 && node -e 'const [a,b]=process.versions.node.split(".").map(Number);process.exit(a>22||(a===22&&b>=4)?0:1)'; then need_node=0; fi
if [ "$need_node" = 1 ]; then
  say "installing node 22 (darwin-arm64)"
  v=$(curl -fsSL https://nodejs.org/dist/index.json | python3 -c 'import json,sys;print(next(r["version"] for r in json.load(sys.stdin) if r["version"].startswith("v22.")))') || fail "node version lookup"
  mkdir -p "$HOME/.local"
  curl -fsSL "https://nodejs.org/dist/$v/node-$v-darwin-arm64.tar.gz" -o "$HOME/.local/node.tgz" || fail "node download"
  curl -fsSL "https://nodejs.org/dist/$v/SHASUMS256.txt" | grep " node-$v-darwin-arm64.tar.gz\$" | awk '{print $1"  '"$HOME"'/.local/node.tgz"}' | shasum -a 256 -c - >>"$log" 2>&1 || fail "node SHA-256 mismatch"
  rm -rf "$HOME/.local/node" && mkdir -p "$HOME/.local/node" && tar -xzf "$HOME/.local/node.tgz" -C "$HOME/.local/node" --strip-components 1 || fail "node unpack"
fi
if ! command -v uv >/dev/null 2>&1; then
  say "installing uv"
  curl -LsSf https://astral.sh/uv/install.sh | env UV_NO_MODIFY_PATH=1 sh >>"$log" 2>&1 || say "uv could not be installed: uv manifests will report toolchain_missing"
fi
brew_state=present
if ! command -v brew >/dev/null 2>&1; then
  if sudo -n true 2>/dev/null; then
    say "installing Homebrew (sudo without a password works)"
    NONINTERACTIVE=1 /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)" >>"$log" 2>&1 && brew_state=installed || brew_state=install_failed
  else
    brew_state=absent_no_sudo
  fi
  [ -x /opt/homebrew/bin/brew ] && eval "$(/opt/homebrew/bin/brew shellenv)"
fi
say "toolchains ready in $(( $(date +%s) - t0 )) s (brew: $brew_state)"

# ---------------------------------------------------------------- facts
python3 - "$out/macos-env.json" "$brew_state" <<'PY' 2>>"$log" || true
import json, platform, shutil, subprocess, sys
def run(*a):
    try:
        return subprocess.run(a, capture_output=True, text=True, timeout=20).stdout.strip().splitlines()[0][:120]
    except Exception:
        return None
facts = {
    "sw_vers": {k: run("sw_vers", f"-{k}") for k in ("productName", "productVersion", "buildVersion")},
    "machine": platform.machine(),
    "cpu": run("sysctl", "-n", "machdep.cpu.brand_string"),
    "ncpu": run("sysctl", "-n", "hw.ncpu"),
    "mem_bytes": run("sysctl", "-n", "hw.memsize"),
    "xcode_select": run("xcode-select", "-p"),
    "clang": run("clang", "--version"),
    "rustup": run("rustup", "--version"),
    "node": run("node", "--version"),
    "npm": run("npm", "--version"),
    "uv": run("uv", "--version"),
    "python3": run("python3", "--version"),
    "brew": run("brew", "--version"),
    "brew_state": sys.argv[2],
    "sudo_nopasswd": subprocess.run(["sudo", "-n", "true"], capture_output=True).returncode == 0,
    "gatekeeper": run("spctl", "--status"),
    "sip": run("csrutil", "status"),
    "user": run("id", "-un"),
}
json.dump(facts, open(sys.argv[1], "w"), indent=2)
PY

# ---------------------------------------------------------------- build
export CARGO_TARGET_DIR="${PILL_MATRIX_TARGET:-$HOME/icm-target}"
if [ "${PILL_MATRIX_SKIP_BUILD:-0}" != 1 ]; then
  cd "$pill" || fail "cd $pill"
  t1=$(date +%s)
  # The node's BUILT_IN_HELPERS go beside it (without them their installs are refused), in the hub's call: one of
  # their own builds what they share with it again.
  say "building pill-hub and Pill's own helpers (release)"
  cargo build --release --locked -p pill-hub --bin pill-hub -p pill-plugin --bin pill-dropbox-sign --bin pill-quickbooks --bin pill-zoho-cliq >>"$log" 2>&1 || { tail -40 "$log" >&2; fail "cargo build pill-hub and helpers"; }
  say "building pill-node (release)"
  cargo build --release --locked --manifest-path crates/node/Cargo.toml --bin pill-node --bin pill-printenv >>"$log" 2>&1 || { tail -40 "$log" >&2; fail "cargo build pill-node"; }
  say "build took $(( $(date +%s) - t1 )) s"
fi

# ---------------------------------------------------------------- seatbelt smoke
# The same smoke release-connect-matrix-gate.sh runs on a Mac.
. "$here/seatbelt-smoke.sh"
smoke=fail
if [ "${PILL_MATRIX_SKIP_SEATBELT_SMOKE:-0}" = 1 ] && [ "$gate" = 0 ]; then
  smoke=skipped
  say "seatbelt smoke skipped (PILL_MATRIX_SKIP_SEATBELT_SMOKE=1)"
else
  [ "${PILL_MATRIX_SKIP_SEATBELT_SMOKE:-0}" = 1 ] && say "PILL_MATRIX_SKIP_SEATBELT_SMOKE is ignored with --gate"
  t3=$(date +%s)
  say "seatbelt smoke: a confined ImageMagick run (release)"
  if seatbelt_smoke "$pill" "$CARGO_TARGET_DIR" "$out/seatbelt-smoke.log"; then
    smoke=pass
  else
    tail -40 "$out/seatbelt-smoke.log" >&2
  fi
  say "seatbelt smoke: $smoke after $(( $(date +%s) - t3 )) s"
fi
echo "$smoke" >"$out/seatbelt-smoke-status"

# ---------------------------------------------------------------- matrix
cd "$caller" || fail "cd $caller"
say "node $(node --version) · npm $(npm --version 2>/dev/null || echo absent) · uv $(uv --version 2>/dev/null || echo absent) · brew $(brew --version 2>/dev/null | head -1 || echo absent) · $(uname -sm) · macOS $(sw_vers -productVersion)"
t2=$(date +%s)
node "$pill/e2e/integration-connect-matrix.mjs" --bin-dir "$CARGO_TARGET_DIR/release" "$@" 2>>"$log"
rc=$?
say "matrix exited $rc after $(( $(date +%s) - t2 )) s"
if [ "$smoke" = fail ]; then
  if [ "$rc" = 0 ]; then
    say "FAILED: the matrix passed and the seatbelt smoke did not (out/seatbelt-smoke.log)"
    rc=4
  else
    say "FAILED: the seatbelt smoke did not pass either (out/seatbelt-smoke.log)"
  fi
fi
echo "$rc" >"$out/matrix-exit-code"
exit 0
