#!/usr/bin/env bash
# pill-node's vault_fill tests against a real Chrome (`#[ignore = "needs
# CHROME"]` in pill/crates/node/src/vault_fill/tests.rs): a card typed into a
# payment frame's own process, its field drawn as dots, in shadow roots too.
# CI's rust-node job and pill/scripts/green-main-watch.mjs run it.
#
#   [CHROME=<chrome>] bash pill/scripts/ci/vault-fill-chrome.sh
#
# Without CHROME, the pinned headless shell of pill/client/sync/bench/chrome.sh.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../../crates/node"
CHROME="${CHROME:-$(sh ../../client/sync/bench/chrome.sh)}"
export CHROME

out="$(mktemp)"
trap 'rm -f "$out"' EXIT
# One at a time: each starts a Chrome of its own, and some count its frames.
cargo test --locked --lib vault_fill::tests::chrome_ -- --ignored --test-threads=1 | tee "$out"
# A filter that matches no test passes too.
grep -Eq '^test result: ok\. [1-9][0-9]* passed' "$out" || { echo "vault-fill-chrome.sh: no vault_fill Chrome test ran" >&2; exit 1; }
