#!/usr/bin/env bash
# Builds what pill-e2e drives and runs it, on a Linux build box (offbox), never
# on a developer's Mac. One step per call, so `offbox run --step` gives each
# its own exit code:
#
#   offbox run --step 'bash pill/e2e/scripts/offbox-verify.sh build' \
#              --step 'bash pill/e2e/scripts/offbox-verify.sh unit' \
#              --step 'bash pill/e2e/scripts/offbox-verify.sh fast'
#
#   build   release pill-hub, pill-gateway, pill-release, stand_in(_node); client/sync and client/app
#           (PILL_E2E_BUILD_NODE=1 also builds pill-node, its own workspace, and puts it beside pill-hub)
#   unit    node --test pill/e2e/test (the real-build Lane 1 + Lane 5 smoke only with
#           PILL_E2E_SMOKE=1: `fast` runs both lanes anyway, so the sequence does not run them twice)
#   fast    pill-e2e --fast, artifacts in pill/e2e/.artifacts/fast. Builds pill-node first: Lane 5's
#           layout-lint walks the Terminal on a real one. It is built here, not in `build`, whose step is
#           the longer one; PILL_E2E_BUILD_NODE=0 uses the one already beside pill-hub, if any
#   ui      Lane 4's UI scale driver alone (--ui-only --ui-tier S, threads seeded over the hub socket)
#   self    pill-e2e --self-test
#   install install.sh / install.ps1 supply-chain cases (test/install.test.mjs, Lane 8); sets up a
#           pinned pwsh first unless PILL_E2E_PWSH=0
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/../.." && pwd)"
cd "$pill"

# The Rust an earlier step put in ~/.cargo, which is on no shell's PATH by
# itself. Alone in unit, which fetches none, and in install, which fetches it
# only when pill-release is not built yet: without cargo, install.test.mjs
# skips the cases that run the real pill.
cargo_env() {
  if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then . "$HOME/.cargo/env"; fi
}
rust() {
  cargo_env
  if ! command -v cargo >/dev/null 2>&1; then
    echo "offbox-verify: installing the pinned Rust toolchain" >&2
    RUSTUP_TOOLCHAIN="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$pill/../rust-toolchain.toml")" bash "$pill/scripts/ci/setup-rust.sh" --own-rustup >&2
    . "$HOME/.cargo/env"
  fi
}

# PowerShell for install.ps1's cases: the official tarball, pinned by version and SHA-256.
PWSH_VERSION=7.7.0
pwsh_setup() {
  command -v pwsh >/dev/null 2>&1 && return 0
  [ "${PILL_E2E_PWSH:-1}" = "1" ] || return 0
  [ "$(uname -s)" = Linux ] || return 0
  local arch sum dir
  case "$(uname -m)" in
    x86_64) arch=x64 sum=c89d9c682d2c403dfe726f3df948e359675235a5bd6fab535776de69729ca0cb ;;
    aarch64) arch=arm64 sum=e59c89776eaa59790d44b3edd14277435225ab08b6e7603763101b89de83d935 ;;
    *) return 0 ;;
  esac
  dir="$HOME/.local/share/pwsh-$PWSH_VERSION"
  if [ ! -x "$dir/pwsh" ]; then
    local tgz
    tgz="$(mktemp)"
    # --retry alone passes over a connection cut mid-download. What lands is checked against the pin.
    curl --proto '=https' --tlsv1.2 -fsSL --retry 3 --retry-all-errors -o "$tgz" "https://github.com/PowerShell/PowerShell/releases/download/v$PWSH_VERSION/powershell-$PWSH_VERSION-linux-$arch.tar.gz"
    echo "$sum  $tgz" | sha256sum -c - >&2
    mkdir -p "$dir"
    tar -xzf "$tgz" -C "$dir"
    chmod +x "$dir/pwsh"
    rm -f "$tgz"
  fi
  export PATH="$dir:$PATH"
}

chrome() {
  if [ -z "${PILL_CHROME_BIN:-}" ]; then
    PILL_CHROME_BIN="$(sh "$pill/client/sync/bench/chrome.sh")"
    export PILL_CHROME_BIN
  fi
  export CHROME="$PILL_CHROME_BIN"
}

# Cargo's jobs held to the box's memory for release builds, unless the caller chose them. A count
# boat-rust-env.sh chose earlier (PILL_CARGO_BUILD_JOBS_AUTO), maybe for `check`, is worked out again.
release_jobs() {
  if [ "$(uname -s)" = Linux ] && { [ -z "${CARGO_BUILD_JOBS:-}" ] || [ "$CARGO_BUILD_JOBS" = "${PILL_CARGO_BUILD_JOBS_AUTO:-}" ]; }; then
    # shellcheck disable=SC2034 # boat-rust-env.sh, sourced next, reads it
    PILL_CARGO_BUILD_MODE=release
    . "$pill/scripts/boat-rust-env.sh"
  fi
}

# pill-node, a workspace of its own, put beside pill-hub where the app's tests look for it.
build_node() {
  (cd crates/node && cargo build --release --bin pill-node)
  cp crates/node/target/release/pill-node target/release/pill-node
}

step="${1:-fast}"
echo "offbox-verify $step: node $(node --version), $(uname -sm)"
case "$step" in
  build)
    rust
    release_jobs
    echo "offbox-verify build: CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-unset}"
    cargo --version
    cargo build --release -p pill-hub -p pill-gateway -p pill-release
    # The Sendblue channel's program, which the hub starts from its own folder (client/app/test/forms.test.mjs).
    cargo build --release -p pill-plugin --bin pill-sendblue
    cargo build --release -p pill-sync --example stand_in --example stand_in_node
    if [ "${PILL_E2E_BUILD_NODE:-0}" = "1" ]; then
      build_node
    fi
    npm --prefix client/sync ci --no-audit --no-fund
    npm --prefix client/sync run build
    npm --prefix client/app ci --no-audit --no-fund
    npm --prefix client/app run build
    ls -la target/release/pill-hub target/release/pill-sendblue target/release/examples/stand_in_node client/app/dist/index.html client/sync/dist/bench/scale.js
    ;;
  unit)
    cargo_env
    chrome
    pwsh_setup
    PILL_E2E_SMOKE="${PILL_E2E_SMOKE:-0}" PILL_E2E_KEYCHAIN=0 node --test --test-concurrency=1 --test-timeout=1800000 --test-reporter=spec e2e/test/*.test.mjs
    ;;
  fast)
    # The downloads come first: one that fails says so now, not after pill-node's long build.
    chrome
    pwsh_setup
    if [ "${PILL_E2E_BUILD_NODE:-1}" = "1" ]; then
      rust
      release_jobs
      build_node
    fi
    out="$pill/e2e/.artifacts/fast"
    rm -rf "$out" && mkdir -p "$out"
    PILL_E2E_KEYCHAIN=0 node e2e/bin/pill-e2e.mjs --fast --isolation strict --out "$out"
    ;;
  ui)
    # Lane 4's UI scale driver alone, on a Tier S world (PILL_E2E_UI_THREADS, default 1000), no scale.ts tier.
    chrome
    out="$pill/e2e/.artifacts/ui"
    rm -rf "$out" && mkdir -p "$out"
    PILL_E2E_KEYCHAIN=0 node e2e/bin/pill-e2e.mjs --lane 4 --ui-only --ui-tier "${PILL_E2E_UI_TIER:-S}" --isolation strict --out "$out"
    ;;
  self)
    out="$pill/e2e/.artifacts/self-test"
    rm -rf "$out" && mkdir -p "$out"
    PILL_E2E_KEYCHAIN=0 node e2e/bin/pill-e2e.mjs --self-test --isolation strict --out "$out"
    ;;
  install)
    cargo_env
    pwsh_setup
    [ -x target/release/pill-release ] || { rust; cargo build --release -p pill-release; }
    command -v pwsh >/dev/null 2>&1 && echo "offbox-verify install: pwsh $(pwsh -NoProfile -Command '$PSVersionTable.PSVersion.ToString()')"
    PILL_RELEASE_BIN="$pill/target/release/pill-release" node --test --test-concurrency=1 --test-timeout=600000 --test-reporter=spec e2e/test/install.test.mjs
    bash scripts/check-install-keys.sh
    ;;
  *)
    echo "offbox-verify: build | unit | fast | ui | self | install" >&2
    exit 2
    ;;
esac
