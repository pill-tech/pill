#!/usr/bin/env bash
# The hub's cards in real browsers. Runs the checks named, or all three:
#   relay  through real pill.link relays in Chromium, WebKit and Firefox:
#          builds the cards_browser_hub example (crates/hub/examples) and runs
#          scripts/cards-browser-check.mjs (Playwright) against it, a relay of
#          it behind a TLS proxy with a throwaway self-signed certificate
#          (openssl)
#   frame  Pill's card kit in the app's own frame, in all three:
#          scripts/card-kit-frame-check.mjs
#   theme  the kit in the member's theme in the running app, in Chromium and
#          WebKit on a device in the other mode: builds pill-hub, the stand-in
#          node (both release) and the client, and runs
#          client/app/test/card-kit-theme-engines.mjs, which reads ENGINES and
#          ONLY. PILL_CARDS_THEME_OUT=<dir> keeps its pictures and notes.json
#   scripts/cards-browser-check.sh [relay] [frame] [theme]
# Every check named is run, whatever the one before it found; exits 1 when any
# failed. Needs Node 22.4+. Installs Playwright (pinned: PLAYWRIGHT_VERSION, default
# 1.66.1, i.e. Chromium 161, WebKit 27.2 and its Firefox) and its browsers
# (PLAYWRIGHT_BROWSERS_PATH, default `<dir>/browsers`) into a Playwright
# directory, never into the repository or ~/.cache: PILL_CARDS_PLAYWRIGHT_DIR
# names one to keep and reuse across runs; left out, a scratch one removed
# on exit. INSTALL_DEPS=1 also installs the browsers' system libraries (as
# root, or with passwordless sudo). Heavy: run it on a cloud sandbox, never
# on a laptop.
set -euo pipefail
[ "$#" -gt 0 ] || set -- relay frame theme
for check in "$@"; do
  case "$check" in
    relay | frame | theme) ;;
    *) echo "usage: cards-browser-check.sh [relay] [frame] [theme]" >&2; exit 2 ;;
  esac
done
asked() { [[ " $checks " == *" $1 "* ]]; }
checks="$*"
theme_out="${PILL_CARDS_THEME_OUT:+$(mkdir -p "$PILL_CARDS_THEME_OUT" && cd "$PILL_CARDS_THEME_OUT" && pwd)}"
cd "$(dirname "$0")/.."

work="$(mktemp -d)"
pw="${PILL_CARDS_PLAYWRIGHT_DIR:-$work/pw}"
trap 'rm -rf "$work"' EXIT
mkdir -p "$pw"
pw="$(cd "$pw" && pwd)"
export PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$pw/browsers}"

if asked relay; then
  cargo build --locked --quiet -p pill-hub --example cards_browser_hub
  binary="$(cargo metadata --format-version 1 --no-deps | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).target_directory))')/debug/examples/cards_browser_hub"
  [ -x "$binary" ] || { echo "no cards_browser_hub at $binary" >&2; exit 1; }
fi
if asked theme; then
  # Where the demo looks for them (client/app/demo/run.mjs), whatever CARGO_TARGET_DIR says.
  CARGO_TARGET_DIR="$PWD/target" cargo build --locked --quiet --release -p pill-hub --bin pill-hub
  CARGO_TARGET_DIR="$PWD/target" cargo build --locked --quiet --release -p pill-sync --example stand_in_node
  for part in sync app; do
    [ -d "client/$part/node_modules" ] || npm --prefix "client/$part" ci --ignore-scripts --no-audit --no-fund --silent
  done
  (cd client/app && node tools/built-dist.mjs)
fi

(
  cd "$pw"
  [ -f package.json ] || npm init -y >/dev/null
  npm install --no-audit --no-fund --silent "playwright@${PLAYWRIGHT_VERSION:-1.66.1}"
  npx playwright --version
  npx playwright install chromium webkit firefox >/dev/null
  if [ "${INSTALL_DEPS:-0}" = 1 ]; then
    if [ "$(id -u)" = 0 ]; then
      npx playwright install-deps chromium webkit firefox >/dev/null
    else
      sudo -n env "PATH=$PATH" npx playwright install-deps chromium webkit firefox >/dev/null
    fi
  fi
)
cp scripts/cards-browser-check.mjs scripts/card-kit-frame-check.mjs "$pw/"
pill="$PWD"
cd "$pw"
checked=0
if asked relay; then
  # A throwaway self-signed pair for the TLS proxy in front of the third relay
  # (the cards' unlock cookie is Secure; WebKit keeps it only over https).
  openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost \
    -addext subjectAltName=DNS:localhost -keyout "$work/key.pem" -out "$work/cert.pem" 2>/dev/null
  CARDS_TLS_CERT="$work/cert.pem" CARDS_TLS_KEY="$work/key.pem" node cards-browser-check.mjs "$binary" || checked=1
fi
if asked frame; then node card-kit-frame-check.mjs "$pill" || checked=1; fi
if asked theme; then
  # The browsers installed above, not the app's own playwright-core's: one set for every check.
  PLAYWRIGHT_CORE="$pw/node_modules/playwright-core/index.mjs" node "$pill/client/app/test/card-kit-theme-engines.mjs" "${theme_out:-$work/theme}" || checked=1
fi
exit "$checked"
