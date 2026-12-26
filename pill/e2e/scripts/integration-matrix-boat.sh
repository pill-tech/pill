#!/usr/bin/env bash
# The integration connect matrix on a Linux cloud sandbox (job_start on
# boat.dev, never a laptop): builds pill-hub, pill-node and Pill's own helpers
# the node runs from beside it (release) into a target folder outside the
# uploaded tree, so a kept sandbox reuses it on the next run, puts uv on PATH
# where the sandbox lacks it (31 built-ins install with uv; npm and cargo come
# with the sandbox), then runs e2e/integration-connect-matrix.mjs with the
# arguments given.
#
#   bash pill/e2e/scripts/integration-matrix-boat.sh --tier 1 --os linux \
#     --concurrency 6 --json pill/e2e/out/matrix.json --markdown pill/e2e/out/matrix.md
#
# Paths given are relative to the folder it is called from.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/../.." && pwd)"
caller="$(pwd)"
export CARGO_TARGET_DIR="${PILL_MATRIX_TARGET:-$HOME/icm-target}"
cd "$pill"
if [ "${PILL_MATRIX_SKIP_BUILD:-0}" != 1 ]; then
  bash scripts/boat-rust-tools.sh >&2
  # shellcheck disable=SC1091
  . scripts/boat-rust-env.sh
  t0=$(date +%s)
  # pill-node is a workspace of its own (crates/node/Cargo.toml): one target folder holds both.
  # The node's BUILT_IN_HELPERS go beside it (without them their installs are refused), in the hub's call: one of
  # their own builds what they share with it again.
  cargo build --release --locked -p pill-hub --bin pill-hub -p pill-plugin --bin pill-dropbox-sign --bin pill-quickbooks --bin pill-zoho-cliq >&2
  cargo build --release --locked --manifest-path crates/node/Cargo.toml --bin pill-node --bin pill-printenv >&2
  echo "[matrix-boat] build took $(( $(date +%s) - t0 )) s" >&2
fi
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
if ! command -v uv >/dev/null 2>&1; then
  curl -LsSf https://astral.sh/uv/install.sh | env UV_NO_MODIFY_PATH=1 sh >&2 || echo "[matrix-boat] uv could not be installed: uv manifests will report toolchain_missing" >&2
fi
echo "[matrix-boat] node $(node --version) · npm $(npm --version 2>/dev/null || echo absent) · uv $(uv --version 2>/dev/null || echo absent) · cargo $(cargo --version 2>/dev/null || echo absent) · $(uname -sm)" >&2
cd "$caller"
exec node "$pill/e2e/integration-connect-matrix.mjs" --bin-dir "$CARGO_TARGET_DIR/release" "$@"
