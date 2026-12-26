#!/usr/bin/env bash
# inline-edit-jump.mjs in Chromium and WebKit at every view, the Chrome suites of the same editors, and layout-lint, side
# by side on one sandbox, each part with a demo and a browser of its own. Run by sheet-cell-edit-perf-boat.sh, which
# builds the app and the hub first:
#
#   PERF_ARGS="--mode dom --reveal 0 --engines chromium --views desktop" \
#   PERF_AFTER_CMD="JUMP_OUT=<folder> bash test/webkit-qa/inline-edit-jump-suites.sh" bash …/sheet-cell-edit-perf-boat.sh
#
# $JUMP_LABEL (default after) names the build; $JUMP_ARGS goes to the harness; $JUMP_SKIP=1 leaves the suites and the lint
# out; $JUMP_SUITES takes the place of the list of suites; $JUMP_REPEAT names suites to run three more times each (one that fails now and then). Exits 1 if any part failed, each named.
set -uo pipefail
OUT=${JUMP_OUT:?a folder for the reports}
LABEL=${JUMP_LABEL:-after}
mkdir -p "$OUT/shots" "$OUT/logs"
CHROME=${CHROME:-$(ls -d "$HOME"/.cache/ms-playwright/chromium-*/chrome-linux*/chrome 2>/dev/null | head -1)}
export CHROME OUT LABEL
SUITES="${JUMP_SUITES:-sheet-marker-edges-browser docs-edit-box-font-browser inline-rename input-counter-sizing-live uux-row-end-controls-live sidebar-pages-browser deliverables-inline-edit-browser pdf-iter3a-browser docs-iter3b-parity sheets-iter3b-parity office-deck-canvas composer-notes-ux deliverables-office-find-routing ask-request-changes deliverables-overlay-modal canvas-ui docs-rtl-align office-open-box-autosave film2-ui-polish mobile-settings-live contact-touch-sizing-live assistant pdf-acrobat-parity deliverables-short-wide-browser high-contrast-forced-colors asks-interactive-anti-boxy}"
part() {
  local kind=${1%%:*} what=${1#*:} log code
  log=$OUT/logs/$kind-${what//:/-}.$$.log
  case $kind in
    jump) node test/webkit-qa/inline-edit-jump.mjs --dist "$PERF_AFTER_DIST" --engines "${what%%:*}" --views "${what#*:}" --out "$OUT/$LABEL-${what//:/-}.json" --shots "$OUT/shots" --label "$LABEL" ${JUMP_ARGS:-} >"$log" 2>&1 ;;
    suite) timeout "${JUMP_SUITE_TIMEOUT:-1800}" node --test --test-timeout=600000 --test-reporter=tap "test/$what.test.mjs" >"$log" 2>&1 ;;
    lint) timeout 2400 node test/layout-lint.mjs >"$log" 2>&1 ;;
  esac
  code=$?
  echo "PART $kind $what exit $code ${SECONDS}s"
  [ "$code" = 0 ] || { grep -E "^ *not ok|^FAULT|^   - " "$log" | head -24; if [ "$kind" = suite ]; then grep -A10 "^  error:" "$log" | head -36; [ "$code" = 124 ] && { echo "stopped at its time limit, after:"; grep -E "^(step:|# Subtest|ok |not ok )" "$log" | tail -4; }; else tail -12 "$log"; fi; }
  return "$code"
}
export -f part
{
  for e in chromium webkit; do for v in desktop ipad-land ipad-port phone; do echo "jump:$e:$v"; done; done
  for s in ${JUMP_REPEAT:-}; do for n in 1 2 3; do echo "suite:$s"; done; done
  [ "${JUMP_SKIP:-0}" = 1 ] || { echo "lint:all"; for s in $SUITES; do echo "suite:$s"; done; }
} | xargs -P "${JUMP_JOBS:-6}" -I{} bash -c 'part "$1"' _ {}
