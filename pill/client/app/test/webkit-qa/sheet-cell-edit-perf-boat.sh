#!/usr/bin/env bash
# The spreadsheet cell edit perf run (sheet-cell-edit-perf.mjs) on a cloud sandbox: a Pill job, run from the repository's
# root, the folder sent a checkout of the commit. Builds the app (and, with PERF_BEFORE or PERF_BEFORE_CMD, a second
# "before" build of the app), the hub and the stand-in node (debug, unless PERF_PROFILE=release), installs Playwright's
# WebKit and Chromium (and Firefox, where the run's `--engines` names it), then runs the harness on each build, its
# reports in $PERF_OUT (default $ROOT/.webkit-qa-out/sheet-cell-edit, gitignored; keep it outside the checkout for a
# clean tree).
#
#   PERF_BEFORE=<patch|ref> PERF_ARGS="--mode bench" bash pill/client/app/test/webkit-qa/sheet-cell-edit-perf-boat.sh
#
# "Before" is made from a copy of the app's src: PERF_BEFORE a patch file (absolute, or in the checkout) applied in
# reverse (the fix, undone), or a git ref (only where the checkout has its .git: a Pill job's sandbox has none), and/or
# PERF_BEFORE_CMD run in the copy's app folder (a sed or a script that undoes the fix). PERF_AFTER_CMD, when set, runs
# from the app's folder once the perf runs are done (tests on the same build and box).
#
# The demo runs the hub and the stand-in node from pill/target/release. Cargo builds into $CARGO_TARGET_DIR (default
# pill/target); a build made elsewhere (a debug one, or any under another target folder) is linked there only where no
# release binary is, and the links are taken away on exit: a release build already there is never written over. A debug
# run uses it as it is (said so as the run starts); PERF_PROFILE=release builds afresh, and fails where a release binary
# in pill/target/release is not the one it built (another CARGO_TARGET_DIR): the demo would run that one instead.
set -uo pipefail

ROOT=${ROOT:-$PWD}
APP=$ROOT/pill/client/app
OUT=${PERF_OUT:-$ROOT/.webkit-qa-out/sheet-cell-edit}
PW_VERSION=${PW_VERSION:-1.66.0}
PW_DIR=${PW_DIR:-/tmp/pw-perf}
TARGET=${CARGO_TARGET_DIR:-$ROOT/pill/target}
# Cargo reads a relative CARGO_TARGET_DIR from where it runs (pill/, below): read here the same way.
case $TARGET in /*) ;; *) TARGET=$ROOT/pill/$TARGET ;; esac
PROFILE=${PERF_PROFILE:-debug}
# Where the demo runs them from (demo/run.mjs), and where this run's cargo puts them.
DEMO_BIN=$ROOT/pill/target/release
if [ "$PROFILE" = release ]; then BUILT=$TARGET/release; else BUILT=$TARGET/debug; fi
mkdir -p "$OUT/logs"
LOGS=$OUT/logs
# Links made into pill/target/release for this run, and the scratch folders it makes: gone however it ends.
STAGED=()
SCRATCH=()
cleanup() {
  for f in ${STAGED[@]+"${STAGED[@]}"}; do [ -L "$f" ] && rm -f "$f"; done
  for d in ${SCRATCH[@]+"${SCRATCH[@]}"}; do rm -rf "$d"; done
}
trap cleanup EXIT
# The ) on a line of its own is for bash 5.2: see interrupts in pill/scripts/install.sh.
trap 'exit 130
)' INT TERM HUP
fail() { echo "STEP_FAILED $1"; tail -40 "$2"; echo "PERF_EXIT 3"; exit 3; }
step() { echo "== $* ($(date -u +%T))"; }
# A binary of its own at $1: there, runnable, and not a link this script (or an earlier run) made.
own() { [ -x "$1" ] && [ ! -L "$1" ]; }
REUSE=0
if [ "$PROFILE" != release ] && own "$DEMO_BIN/pill-hub" && own "$DEMO_BIN/examples/stand_in_node"; then REUSE=1; fi

if [ ! -d "$APP/node_modules" ]; then
  step "npm ci (sync, app)"
  (cd "$ROOT/pill/client/sync" && npm ci --no-audit --no-fund >"$LOGS/npm-ci-sync.log" 2>&1) || fail npm-ci-sync "$LOGS/npm-ci-sync.log"
  (cd "$APP" && npm ci --no-audit --no-fund >"$LOGS/npm-ci.log" 2>&1) || fail npm-ci "$LOGS/npm-ci.log"
fi

if [ "$REUSE" = 1 ]; then
  step "hub + stand-in node: release builds already in $DEMO_BIN, used as they are (not built by this run; PERF_PROFILE=release rebuilds them)"
else
  step "hub + stand-in node ($PROFILE into $BUILT, background)"
fi
(
  cd "$ROOT/pill" && bash scripts/boat-rust-tools.sh >"$LOGS/rust-tools.log" 2>&1
  . scripts/boat-rust-env.sh >>"$LOGS/rust-tools.log" 2>&1
  if [ "$PROFILE" = release ]; then
    cargo build --release -j"$(nproc)" --quiet -p pill-hub --bin pill-hub -p pill-sync --example stand_in_node >"$LOGS/cargo.log" 2>&1
  elif [ "$REUSE" = 1 ]; then
    echo "release builds already in $DEMO_BIN: used as they are (PERF_PROFILE=release to rebuild them)" >"$LOGS/cargo.log"
  else
    cargo build -j"$(nproc)" --quiet -p pill-hub --bin pill-hub -p pill-sync --example stand_in_node >"$LOGS/cargo.log" 2>&1
  fi
) &
CARGO_PID=$!

step "app build (after)"
(cd "$APP" && npm run build >"$LOGS/build.log" 2>&1) || fail app-build "$LOGS/build.log"
rm -rf "$OUT/dist-after" && cp -r "$APP/dist" "$OUT/dist-after"

BEFORE_DIST=""
if [ -n "${PERF_BEFORE:-}" ] || [ -n "${PERF_BEFORE_CMD:-}" ]; then
  step "app build (before: ${PERF_BEFORE:-}${PERF_BEFORE_CMD:+ + cmd})"
  BR=$(mktemp -d /tmp/perf-before.XXXXXX)
  SCRATCH+=("$BR")
  B=$BR/pill/client
  mkdir -p "$B"
  for e in "$ROOT"/pill/* "$ROOT"/pill/.[!.]*; do [ -e "$e" ] && [ "$(basename "$e")" != client ] && ln -s "$e" "$BR/pill/$(basename "$e")"; done
  (cd "$ROOT/pill/client" && tar --exclude=node_modules --exclude=dist -cf - .) | (cd "$B" && tar -xf -)
  ln -s "$APP/node_modules" "$B/app/node_modules"
  [ -d "$ROOT/pill/client/sync/node_modules" ] && ln -s "$ROOT/pill/client/sync/node_modules" "$B/sync/node_modules"
  PATCH=""
  case "${PERF_BEFORE:-}" in
    "") ;;
    /*) [ -f "$PERF_BEFORE" ] && PATCH=$PERF_BEFORE ;;
    *) [ -f "$ROOT/$PERF_BEFORE" ] && PATCH=$ROOT/$PERF_BEFORE ;;
  esac
  if [ -n "$PATCH" ]; then
    (cd "$B/app" && patch -R -p4 --batch <"$PATCH" >"$LOGS/before-patch.log" 2>&1) || fail before-patch "$LOGS/before-patch.log"
  elif [ -n "${PERF_BEFORE:-}" ]; then
    # A git ref needs the checkout's .git, which a Pill job's sandbox never has (its folder is sent without it).
    if ! git -C "$ROOT" rev-parse --verify --quiet "$PERF_BEFORE^{commit}" >/dev/null 2>&1; then
      echo "PERF_BEFORE=$PERF_BEFORE is neither a patch file nor a ref of a git checkout at $ROOT (a job's sandbox has no .git: pass a patch or PERF_BEFORE_CMD)" >"$LOGS/before-ref.log"
      fail before-ref "$LOGS/before-ref.log"
    fi
    X=$(mktemp -d)
    SCRATCH+=("$X")
    (cd "$ROOT" && git archive "$PERF_BEFORE" pill/client/app/src | tar -x -C "$X" && rm -rf "$B/app/src" && cp -r "$X/pill/client/app/src" "$B/app/src") >"$LOGS/before-ref.log" 2>&1 || fail before-ref "$LOGS/before-ref.log"
  fi
  if [ -n "${PERF_BEFORE_CMD:-}" ]; then
    (cd "$B/app" && bash -c "$PERF_BEFORE_CMD" >"$LOGS/before-cmd.log" 2>&1) || fail before-cmd "$LOGS/before-cmd.log"
  fi
  (cd "$B/app" && npm run build >"$LOGS/build-before.log" 2>&1) || fail app-build-before "$LOGS/build-before.log"
  rm -rf "$OUT/dist-before" && cp -r "$B/app/dist" "$OUT/dist-before"
  BEFORE_DIST="$OUT/dist-before"
fi

# WebKit and Chromium, and Firefox where the run asks for it (`--engines ...firefox...`, in either build's arguments).
BROWSERS=(webkit chromium)
case " ${PERF_ARGS:-} ${PERF_BEFORE_ARGS:-} " in *firefox*) BROWSERS+=(firefox) ;; esac
PW_OK=$PW_DIR/.browsers-ok
for b in "${BROWSERS[@]:2}"; do PW_OK=$PW_OK-$b; done
if [ ! -d "$PW_DIR/node_modules/playwright" ] || [ ! -f "$PW_OK" ]; then
  step "playwright@$PW_VERSION ${BROWSERS[*]}"
  mkdir -p "$PW_DIR"
  (cd "$PW_DIR" && { [ -f package.json ] || npm init -y >/dev/null; } && npm i --no-audit --no-fund "playwright@$PW_VERSION" >"$LOGS/pw-npm.log" 2>&1) || fail pw-npm "$LOGS/pw-npm.log"
  # The system libraries need root: by sudo, or as it is where the sandbox runs as root and may have no sudo.
  as_root=(); [ "$(id -u)" = 0 ] || as_root=(sudo -n)
  (cd "$PW_DIR" && ${as_root[@]+"${as_root[@]}"} env "PATH=$PATH" npx playwright install-deps "${BROWSERS[@]}" >"$LOGS/pw-deps.log" 2>&1) || fail pw-deps "$LOGS/pw-deps.log"
  (cd "$PW_DIR" && npx playwright install "${BROWSERS[@]}" >"$LOGS/pw-install.log" 2>&1) || fail pw-install "$LOGS/pw-install.log"
  touch "$PW_DIR/.browsers-ok" "$PW_OK"
fi

step "waiting for cargo"
wait "$CARGO_PID" || fail cargo "$LOGS/cargo.log"
# A build made outside where the demo looks is linked there only where nothing of its own is: never over a release
# binary. One of those in the way of a fresh release build is not this run's: the run stops rather than time it.
if [ "$BUILT" != "$DEMO_BIN" ]; then
  mkdir -p "$DEMO_BIN/examples"
  for bin in pill-hub examples/stand_in_node; do
    src=$BUILT/$bin
    dst=$DEMO_BIN/$bin
    if own "$dst"; then
      if [ "$PROFILE" = release ]; then
        echo "$dst is a release build of its own, not this run's ($src, CARGO_TARGET_DIR=$TARGET): the demo would run it. Remove it, or build without CARGO_TARGET_DIR." >"$LOGS/stage.log"
        fail "stale-release $bin" "$LOGS/stage.log"
      fi
      [ "$REUSE" = 1 ] || step "$bin: the release build already in $DEMO_BIN used as it is (not this run's $PROFILE build)"
      continue
    fi
    [ -x "$src" ] || fail "built-binary $bin" "$LOGS/cargo.log"
    ln -sfn "$src" "$dst" && STAGED+=("$dst") || fail "link $bin" /dev/null
  done
fi

CODE=0
if [ -n "$BEFORE_DIST" ]; then
  step "perf (before)"
  # shellcheck disable=SC2086
  (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" node test/webkit-qa/sheet-cell-edit-perf.mjs --label before --dist "$BEFORE_DIST" --out "$OUT/before.json" ${PERF_BEFORE_ARGS:-${PERF_ARGS:-}} 2>&1 | tee "$LOGS/perf-before.log")
  [ "${PIPESTATUS[0]}" = 0 ] || CODE=1
fi
step "perf (after)"
# shellcheck disable=SC2086
(cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" node test/webkit-qa/sheet-cell-edit-perf.mjs --label "${PERF_LABEL:-after}" --dist "$OUT/dist-after" --out "$OUT/${PERF_LABEL:-after}.json" ${PERF_ARGS:-} 2>&1 | tee "$LOGS/perf-after.log")
[ "${PIPESTATUS[0]}" = 0 ] || CODE=1
if [ -n "${PERF_AFTER_CMD:-}" ]; then
  step "after: $PERF_AFTER_CMD"
  (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" PERF_BEFORE_DIST="$BEFORE_DIST" PERF_AFTER_DIST="$OUT/dist-after" bash -c "$PERF_AFTER_CMD" 2>&1 | tee "$LOGS/after-cmd.log")
  [ "${PIPESTATUS[0]}" = 0 ] || CODE=1
fi
[ "${PERF_KEEP_DIST:-0}" = 1 ] || rm -rf "$OUT/dist-before" "$OUT/dist-after"
echo "nproc=$(nproc) $(grep -m1 'model name' /proc/cpuinfo 2>/dev/null)"
echo "PERF_EXIT $CODE"
exit "$CODE"
