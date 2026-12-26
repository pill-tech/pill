#!/usr/bin/env bash
# The real desktop app on Linux, whole: its own window, hub and watchdog, a real
# key store (gnome-keyring), and a second real hub over a real relay. It is
# connected to the other one, disconnected, chosen again and brought back, and
# what is running, kept and on the screen is checked at each step
# (desk-live.mjs says which). Exits 1 when a check fails or a step never comes.
#
#   bash pill/desktop/scripts/desk-live.sh [<folder for the pictures and logs>]
#
# For a throwaway Ubuntu build box: it installs WebKitGTK, Xvfb and the rest
# with apt, and builds the shell (debug), the web app, and the programs it
# needs in pill/target/release where they are not there yet: pill-hub,
# pill-watchdog, pill-link and the demo's stand_in_node.
set -euo pipefail
desktop="$(cd "$(dirname "$0")/.." && pwd)"
pill="$(cd "$desktop/.." && pwd)"
work="$(mktemp -d)"
out="${1:-$work/out}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
sudo=(); if [ "$(id -u)" != 0 ]; then sudo=(sudo -n); fi

"${sudo[@]}" apt-get update -qq >"$work/apt.log" 2>&1 || true
"${sudo[@]}" env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev libayatana-appindicator3-dev libxdo-dev build-essential pkg-config xvfb xdotool imagemagick openbox dbus-x11 at-spi2-core libgl1-mesa-dri gnome-keyring libsecret-tools fonts-noto-core procps >>"$work/apt.log" 2>&1 || { tail -20 "$work/apt.log"; exit 1; }
if ! command -v cargo >/dev/null 2>&1; then . "$HOME/.cargo/env"; fi

cd "$pill"
bins="$pill/target/release"
build() { CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 cargo build --locked --release "$@"; }
[ -x "$bins/pill-hub" ] || build -p pill-hub --bin pill-hub
[ -x "$bins/pill-watchdog" ] || build -p pill-watchdog
[ -x "$bins/pill-link" ] || build -p pill-link-server --bin pill-link
[ -x "$bins/examples/stand_in_node" ] || build -p pill-sync --example stand_in_node

for package in sync app; do [ -d "client/$package/node_modules" ] || npm --prefix "client/$package" ci --ignore-scripts --no-audit --no-fund >"$work/npm-$package.log" 2>&1 || { tail -20 "$work/npm-$package.log"; exit 1; }; done
npm --prefix client/sync run -s build
npm --prefix client/app run -s build 2>&1 | tail -2
[ -n "${CHROME:-}" ] || CHROME="$(sh client/sync/bench/chrome.sh)"
export CHROME

(cd "$desktop" && bash scripts/placeholders.sh >/dev/null && cargo build --locked 2>&1 | tail -2)
app="$desktop/target/debug"
# The real programs over the placeholders beside the shell; one that is left out is not there, as the app finds it.
rm -f "$app"/pill-{node,gateway,shim,vm-krun,vm-net}*
cp "$bins/pill-hub" "$bins/pill-watchdog" "$app/"
rm -rf "$app/app"; cp -r client/app/dist "$app/app"; mkdir -p "$app/plugins"

mkdir -p "$work/share" "$work/run"; chmod 700 "$work/run"
features="redpill,onboarding_flow,onboarding_join"
# A data folder under the temp folder has no key store unless told.
export PILL_KEYCHAIN=on XDG_DATA_HOME="$work/share" XDG_RUNTIME_DIR="$work/run"
export PILL_HUB_FEATURES="$features" PILL_HUB_RELEASE_CHECK_MS=0 PILL_HUB_TAILSCALE_URL=off
export PILL_DEMO_HUB_ENV="{\"PILL_HUB_FEATURES\":\"$features\",\"PILL_HUB_TAILSCALE_URL\":\"off\"}"
export LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1

started=()
finish() {
  for pid in "${started[@]}"; do kill "$pid" 2>/dev/null || true; done
  cp "$work/share/dev.pill.app/logs/hub.log" "$out/" 2>/dev/null || true
  # The desktop's own file services may have mounted theirs there; what is left of them is no fault of a check.
  for mount in gvfs doc; do fusermount -uz "$work/run/$mount" 2>/dev/null || true; done
  rm -rf "$work" 2>/dev/null || true
}
trap finish EXIT
for display in $(seq 90 120); do [ -e "/tmp/.X$display-lock" ] || break; done
Xvfb ":$display" -screen 0 1440x1000x24 >/dev/null 2>&1 & started+=($!)
export DISPLAY=":$display"
sleep 1
openbox >/dev/null 2>&1 & started+=($!)
eval "$(dbus-launch --sh-syntax)"; started+=("$DBUS_SESSION_BUS_PID")
printf 'test\n' | gnome-keyring-daemon --unlock --components=secrets >/dev/null 2>&1
sleep 1
printf x | secret-tool store --label=probe probe 1
[ "$(secret-tool lookup probe 1)" = x ] || { echo "no key store here"; exit 1; }

code=0
timeout 1200 node "$desktop/scripts/desk-live.mjs" "$app/pill-desktop" "$XDG_DATA_HOME/dev.pill.app" "$out" || code=$?
[ "$code" = 0 ] || tail -c 2500 "$out/app.log" 2>/dev/null || true
exit "$code"
