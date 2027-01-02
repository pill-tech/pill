#!/usr/bin/env bash
# The suite's own verification, on a Linux build box (boat.dev), never on a
# laptop. One step per call:
#
#   bash pill/e2e/sandbox-provider-suite/verify.sh static   # syntax, shellcheck
#   bash pill/e2e/sandbox-provider-suite/verify.sh unit     # node --test units
#   bash pill/e2e/sandbox-provider-suite/verify.sh self     # the mock self-test suite (no hub)
#   bash pill/e2e/sandbox-provider-suite/verify.sh build    # pill-hub + pill-node (debug)
#   bash pill/e2e/sandbox-provider-suite/verify.sh hub      # the self-test with the isolated test hub
#   bash pill/e2e/sandbox-provider-suite/verify.sh all      # every step above, in order
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/../.." && pwd)"
cd "$pill"

# Tools are taken as the build box has them (boat.dev has node and cargo). The one fallback download,
# the shellcheck binary, is pinned by version and SHA-256; anything else missing fails loudly.
node_up() {
  if command -v node >/dev/null 2>&1 && node -e 'const [a, b] = process.versions.node.split(".").map(Number); process.exit(a > 22 || (a === 22 && b >= 4) ? 0 : 1)'; then return 0; fi
  echo "verify: node 22.4+ is needed and not on PATH ($(command -v node || echo none))" >&2
  exit 1
}

SHELLCHECK_VERSION=v0.10.0
shellcheck_up() {
  command -v shellcheck >/dev/null 2>&1 && return 0
  local arch sum dir tarball
  case "$(uname -m)" in
    x86_64) arch=x86_64 sum=6c881ab0698e4e6ea235245f22832860544f17ba386442fe7e9d629f8cbedf87 ;;
    aarch64) arch=aarch64 sum=324a7e89de8fa2aed0d0c28f3dab59cf84c6d74264022c00c22af665ed1a09bb ;;
    *) echo "verify: no shellcheck for $(uname -m); install it" >&2; exit 1 ;;
  esac
  echo "verify: installing shellcheck $SHELLCHECK_VERSION (pinned SHA-256)" >&2
  dir="$HOME/.local/shellcheck-$SHELLCHECK_VERSION"
  tarball="$(mktemp)"
  curl --proto '=https' --tlsv1.2 -fsSL -o "$tarball" "https://github.com/koalaman/shellcheck/releases/download/$SHELLCHECK_VERSION/shellcheck-$SHELLCHECK_VERSION.linux.$arch.tar.xz"
  echo "$sum  $tarball" | sha256sum -c - >&2
  mkdir -p "$dir"
  tar -xJf "$tarball" -C "$dir" --strip-components=1
  rm -f "$tarball"
  export PATH="$dir:$PATH"
}

rust() {
  if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
    # shellcheck source=/dev/null
    . "$HOME/.cargo/env"
  fi
  if ! command -v cargo >/dev/null 2>&1; then
    echo "verify: cargo is needed and not on PATH (boat.dev has it; or use the pill-rust image)" >&2
    exit 1
  fi
  if [ -f scripts/boat-rust-env.sh ]; then
    # shellcheck source=/dev/null
    . scripts/boat-rust-env.sh
  fi
}

step() {
  case "$1" in
    static)
      node_up
      echo "verify static: node $(node --version)"
      for f in e2e/sandbox-provider-suite/lib/*.mjs e2e/sandbox-provider-suite/categories/*.mjs e2e/sandbox-provider-suite/bin/*.mjs e2e/sandbox-provider-suite/mock/*.mjs e2e/sandbox-provider-suite/harness/*.mjs e2e/sandbox-provider-suite/test/*.mjs; do node --check "$f"; done
      python3 -c "import ast,sys; ast.parse(open(sys.argv[1]).read())" e2e/sandbox-provider-suite/mock/probe-server.py
      shellcheck_up
      shellcheck -x scripts/test-sandbox-plugin-live.sh e2e/sandbox-provider-suite/verify.sh
      bash scripts/test-sandbox-plugin-live.sh --help >/dev/null
      bash scripts/test-sandbox-plugin-live.sh --dry-run --self-test
      echo "verify static: ok"
      ;;
    unit)
      node_up
      node --test --test-concurrency=1 e2e/sandbox-provider-suite/test/units.test.mjs
      ;;
    self)
      node_up
      PILL_E2E_BIN_DIR="" node --test --test-concurrency=1 --test-timeout=1800000 e2e/sandbox-provider-suite/test/selftest.test.mjs
      ;;
    build)
      rust
      cargo --version
      # Debug builds: the suite drives them, it does not time them. The hub's also builds
      # in about half the time; the node's, below, does not.
      cargo build -p pill-hub
      # The hub puts at most 256 MiB of pill-node into a thread's sandbox (sandbox_bin.rs MAX_BIN_BYTES). An
      # unoptimised one is past that even stripped (~287 MiB), so the node alone is built at opt-level 1, without
      # debug info, then stripped (~152 MiB). That saves size, not time: it took 20 to 26 minutes from cold with 2
      # cargo jobs. The crate's `quick` profile fits too (~110 MiB) but was only about 7% faster there, and it turns
      # off the debug assertions this dev build keeps on.
      (cd crates/node && CARGO_PROFILE_DEV_OPT_LEVEL="${CARGO_PROFILE_DEV_OPT_LEVEL:-1}" CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-false}" cargo build --bin pill-node)
      strip -o target/debug/pill-node crates/node/target/debug/pill-node 2>/dev/null || cp crates/node/target/debug/pill-node target/debug/pill-node
      ls -la target/debug/pill-hub target/debug/pill-node
      # Said here, not as a skipped scenario that fails `hub` later.
      node_bytes=$(($(wc -c <target/debug/pill-node)))
      if [ "$node_bytes" -gt $((256 * 1024 * 1024)) ]; then
        echo "verify build: pill-node is $node_bytes bytes, past the 256 MiB the hub puts into a sandbox: 'hub' would fail. Is strip installed, and CARGO_PROFILE_DEV_OPT_LEVEL not 0?" >&2
        exit 1
      fi
      ;;
    hub)
      node_up
      PILL_E2E_BIN_DIR="${PILL_E2E_BIN_DIR:-$pill/target/debug}" node --test --test-concurrency=1 --test-timeout=1800000 --test-name-pattern 'hub build|baseline list fails' e2e/sandbox-provider-suite/test/selftest.test.mjs
      ;;
    all)
      step static
      step unit
      step self
      ;;
    *)
      echo "verify: static | unit | self | build | hub | all" >&2
      exit 2
      ;;
  esac
}

step "${1:-all}"
