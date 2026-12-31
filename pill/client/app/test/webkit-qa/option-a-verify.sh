#!/usr/bin/env bash
# Option A's checks on a cloud sandbox (waves/active #30331), one job per revision: the app built at HEAD and at BASE,
# the two builds compared element by element (pane-cq-equivalence.mjs, Chrome's and Safari's engines), the drag
# measured before and after in both engines on Home, Inbox and a thread, and the app's own suites the change touches.
# Every part runs whatever the one before it said; the summary at the end names each part's exit code.
#
#   HEAD_SHA=<commit> BASE_SRC=<folder> bash pill/client/app/test/webkit-qa/option-a-verify.sh     (from the repository's root)
#
# VERIFY_ONLY=equivalence,perf,tests,fulltests,hfit,shots,probe,census,stream (default equivalence,perf,tests); VERIFY_TESTS="<names>" the suites run (test/<name>.test.mjs). Reports in $ROOT/.webkit-qa-out.
# `census`: pane-cq-census.mjs at the base and at HEAD (CENSUS_ARGS, e.g. "--views phone,phone-land,phone-kb --engine webkit").
# `stream`: phone-stream-clamp.mjs, a phone's thread held at its end while a turn streams, in WebKit and Chromium.
set -uo pipefail
ROOT=${ROOT:-$PWD}
APP=$ROOT/pill/client/app
OUT=$ROOT/.webkit-qa-out
LOGS=$OUT/logs
PW_DIR=${PW_DIR:-/tmp/pw-webkit}
ONLY=${VERIFY_ONLY:-equivalence,perf,tests}
mkdir -p "$LOGS"
declare -A RES
step() { echo "== $* ($(date -u +%T))"; }
want() { case ",$ONLY," in *",$1,"*) return 0 ;; esac; return 1; }

# The prerequisites (npm ci, the hub, Playwright's engines) as perf-boat.sh sets them up, the app built at HEAD.
PERF_SKIP_BUILD=${PERF_SKIP_BUILD:-1} PERF_SCRIPT=/dev/null bash "$APP/test/webkit-qa/perf-boat.sh" >"$LOGS/prep.log" 2>&1 || { echo "prep failed"; tail -30 "$LOGS/prep.log"; exit 3; }
HEAD_SHA=${HEAD_SHA:-$(git -C "$ROOT" rev-parse HEAD 2>/dev/null)}
step "HEAD $HEAD_SHA, base from ${BASE_SRC:-?}"

step "typecheck"
(cd "$APP" && npm run -s typecheck >"$LOGS/typecheck.log" 2>&1); RES[typecheck]=$?
tail -5 "$LOGS/typecheck.log"

if want equivalence || want perf || want hfit || want shots || want fulltests || want pairs || want probe || want census; then
  step "the base build (from $BASE_SRC) beside HEAD"
  # The base: this checkout with the files the change touched put back as they were at BASE (`BASE_SRC`, a folder of
  # them at their repository paths: a job's sandbox gets no .git). Built under $OUT (ignored), in a tree of links to the
  # checkout's own folders, so the app's relative paths (vite.config's `../sync`, `../../changelog`, `../../docs`) hold
  # and an interrupted run leaves nothing in the checkout.
  BASE_TREE=$OUT/base-tree
  BASE_APP=$BASE_TREE/pill/client/app
  rm -rf "$BASE_TREE"
  mkdir -p "$BASE_APP"
  for d in "$ROOT"/* "$ROOT"/pill/* "$ROOT"/pill/client/*; do
    rel=${d#"$ROOT"/}
    case "$rel" in pill|pill/client|pill/client/app) continue ;; esac
    ln -sfn "$d" "$BASE_TREE/$rel"
  done
  (cd "$APP" && tar --exclude=./node_modules --exclude=./dist -cf - .) | (cd "$BASE_APP" && tar -xf -)
  (cd "${BASE_SRC:?set BASE_SRC to the folder of the base versions}/pill/client/app" && find . -type f) | while read -r f; do cp "$BASE_SRC/pill/client/app/$f" "$BASE_APP/$f"; done
  ln -sfn "$APP/node_modules" "$BASE_APP/node_modules"
  (cd "$BASE_APP" && npm run build >"$LOGS/base.log" 2>&1); RES[base_build]=$?
  tail -3 "$LOGS/base.log"
  [ "${RES[base_build]}" = 0 ] || echo "BASE BUILD FAILED"
  rm -rf "$OUT/serve" "$OUT/dist-base"
  cp -r "$BASE_APP/dist" "$OUT/dist-base"
  cp -r "$APP/dist" "$OUT/serve"
  rm -rf "$OUT/dist-new"; cp -r "$APP/dist" "$OUT/dist-new"
  cp -n "$OUT/dist-base/assets/"* "$OUT/serve/assets/" 2>/dev/null
  cp "$OUT/dist-base/index.html" "$OUT/serve/index.base.html"
  cp "$APP/dist/index.html" "$OUT/serve/index.new.html"
fi

if want equivalence; then
  for engine in ${EQ_ENGINES:-chromium webkit}; do
    step "equivalence: $engine"
    (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" timeout 3000 node test/webkit-qa/pane-cq-equivalence.mjs --serve "$OUT/serve" --out "$OUT/equivalence-$engine.json" --engine "$engine" ${EQ_ARGS:-} 2>&1 | tail -70 | tee "$LOGS/equivalence-$engine.log")
    RES[equivalence_$engine]=${PIPESTATUS[0]}
  done
fi

if want census; then
  # What resolved a container query or unit to a pane (or a phone's frame) at the base, and what still does at HEAD.
  for which in base new; do
    step "census ($which)"
    DIST_ARG="--dist $OUT/dist-$which"
    (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" timeout 2400 node test/webkit-qa/pane-cq-census.mjs --out "$OUT/census-$which.json" $DIST_ARG ${CENSUS_ARGS:-} 2>&1 | tail -80 | tee "$LOGS/census-$which.log")
    RES[census_$which]=${PIPESTATUS[0]}
  done
fi

if want stream; then
  # The app's own pinned playwright-core and its WebKit (the bisect's), then PLAYWRIGHT_DIR's (a later WebKit release).
  (cd "$APP" && npx playwright-core install webkit chromium >"$LOGS/pw-core-install.log" 2>&1) || tail -5 "$LOGS/pw-core-install.log"
  for run in "webkit app" "webkit dir" "chromium app"; do
    set -- $run
    step "stream: a phone's thread held at its end ($1, playwright $2)"
    (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" timeout 900 node test/webkit-qa/phone-stream-clamp.mjs --engine "$1" --pw "$2" --out "$OUT/stream-$1-$2.json" 2>&1 | tail -24 | tee "$LOGS/stream-$1-$2.log")
    RES[stream_$1_$2]=${PIPESTATUS[0]}
  done
fi

if want perf; then
  for which in base new; do
    step "perf ($which): WebKit and Chromium, Home, Inbox, thread"
    DIST_ARG=""; [ "$which" = base ] && DIST_ARG="--dist $OUT/dist-base"
    (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" node test/webkit-qa/sidebar-resize-ablation.mjs --out "$OUT/perf-$which.json" --only base --repeat ${PERF_REPEAT:-1} --no-real --panel none --screens ${PERF_SCREENS:-home,needs,thread} $DIST_ARG 2>&1 | grep -v "^RO_TOP" | tail -25 | tee "$LOGS/perf-$which.log")
    RES[perf_$which]=${PIPESTATUS[0]}
  done
fi

if want hfit; then
  # sb-header-fit's fine 834 case on both builds, twice each: is it the change, or the case?
  CHROME=$(sh "$ROOT/pill/client/sync/bench/chrome.sh" 2>/dev/null | tail -1); export CHROME
  for which in base new base new; do
    rm -rf "$APP/dist"; cp -r "$OUT/dist-$which" "$APP/dist"
    (cd "$APP" && node --test --test-concurrency=1 --test-timeout=300000 --test-name-pattern="fine pointer at 834" test/sb-header-fit.test.mjs >"$LOGS/hfit-$which.log" 2>&1)
    echo "  hfit $which: $? $(grep -E '^. (pass|fail) ' "$LOGS/hfit-$which.log" | tr '\n' ' ') $(grep -m1 -E 'AssertionError' "$LOGS/hfit-$which.log")"
  done
  rm -rf "$APP/dist"; cp -r "$OUT/dist-new" "$APP/dist"
fi

if want shots; then
  step "shots: the 4-layer pictures, HEAD's build and the base's"
  (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" node test/webkit-qa/option-a-shots.mjs --out "$OUT/shots" 2>&1 | tail -5); RES[shots]=$?
  (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" node test/webkit-qa/option-a-shots.mjs --out "$OUT/shots-base" --dist "$OUT/dist-base" 2>&1 | tail -5); RES[shots_base]=$?
fi

if want probe; then
  step "boot probe: HEAD's build, then the base's"
  (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" timeout 600 node test/webkit-qa/boot-probe.mjs 2>&1 | tail -70)
  (cd "$APP" && PLAYWRIGHT_DIR="$PW_DIR" timeout 600 node test/webkit-qa/boot-probe.mjs --dist "$OUT/dist-base" 2>&1 | tail -40)
fi

if want tests; then
  step "the app's suites"
  CHROME=$(sh "$ROOT/pill/client/sync/bench/chrome.sh" 2>"$LOGS/chrome.log" | tail -1)
  export CHROME
  echo "CHROME=$CHROME"
  for t in ${VERIFY_TESTS:-${TESTS:-sidebar-resize-smooth unified-back-nav unified-back-nav-browser native-sheets-keyboard mobile-safe-area sb-split-hit sb-foot-hit sb-header-fit sb-split-overlap sb-fold-hit n12-split-mini-pill deliverables-layout uux-wave1-nav css-diet}}; do
    (cd "$APP" && node --test --test-concurrency=1 --test-timeout=300000 "test/$t.test.mjs" >"$LOGS/t-$t.log" 2>&1)
    RES[t_$t]=$?
    echo "  $t: ${RES[t_$t]} $(grep -E '^# (pass|fail)' "$LOGS/t-$t.log" | tr '\n' ' ')"
    [ "${RES[t_$t]}" != 0 ] && grep -E "not ok|Error|AssertionError|expected|actual" "$LOGS/t-$t.log" | head -25
  done
  (cd "$APP" && npm run -s layout-lint >"$LOGS/layout-lint.log" 2>&1); RES[layout_lint]=$?
  echo "  layout-lint: ${RES[layout_lint]}"; [ "${RES[layout_lint]}" != 0 ] && tail -30 "$LOGS/layout-lint.log"
fi

if want fulltests; then
  # Every suite `npm test` runs (as tools/list-unit-tests.mjs has them: those in test/, and those in src/ none of them
  # imports), one file at a time, never a hand-picked list. A file that fails is run again at HEAD (a flake?) and at the
  # base (`BASE_SRC` put back, its own tests too): only one failing twice at HEAD and passing at the base is the change's.
  step "every suite npm test runs"
  CHROME=$(sh "$ROOT/pill/client/sync/bench/chrome.sh" 2>"$LOGS/chrome.log" | tail -1); export CHROME
  mkdir -p "$LOGS/full"
  # FULL_SHARD=i/n runs every n-th file from the i-th (0-based), so the suite splits over n jobs; each file's result is
  # printed as it ends, so a job cut short still says what it ran.
  shard=${FULL_SHARD:-0/1}; si=${shard%/*}; sn=${shard#*/}
  # FULL_JOBS files at once (default 6); a file that fails so is run again alone below, so contention for the CPU or a
  # port between files is told apart from a real failure.
  jobs=${FULL_JOBS:-6}
  list=(); k=0
  (cd "$APP" && node --input-type=module -e '
    import { classify } from "./tools/list-unit-tests.mjs";
    const { unit, excluded } = classify();
    for (const file of [...unit, ...excluded.map((e) => e.file)].sort()) console.log(file);
  ') >"$LOGS/full/files.txt"; RES[fulltests_list]=$?
  while read -r f; do
    k=$((k + 1)); [ $(((k - 1) % sn)) = "$si" ] && list+=("$f")
  done <"$LOGS/full/files.txt"
  # A file's log is named by its path, `/` as `__`.
  one() { if (cd "$APP" && timeout 1200 node --test --test-concurrency=1 --test-timeout=180000 "$1" >"$LOGS/full/${1//\//__}.log" 2>&1); then echo "  ok $1"; else echo "  FAILED $1"; fi; }
  export -f one; export APP LOGS
  printf '%s\n' "${list[@]}" | xargs -P "$jobs" -I{} bash -c 'one "$1"' _ {} | tee "$LOGS/full/results.txt"
  fails=()
  while read -r t; do
    (cd "$APP" && timeout 1200 node --test --test-concurrency=1 --test-timeout=180000 "$t" >"$LOGS/full/${t//\//__}.alone.log" 2>&1) && echo "  ok alone $t (failed beside others)" || fails+=("$t")
  done < <(sed -n 's/^  FAILED //p' "$LOGS/full/results.txt")
  n=${#list[@]}
  echo "  shard $shard: $n of $k files, ${#fails[@]} failed alone too"
  mine=0
  for t in "${fails[@]}"; do
    again=1 # it failed alone too, above
    base=skipped
    if [ -n "${BASE_APP:-}" ] && [ -f "$BASE_APP/$t" ]; then
      (cd "$BASE_APP" && timeout 1200 node --test --test-concurrency=1 --test-timeout=180000 "$t" >"$LOGS/full/${t//\//__}.base.log" 2>&1); base=$?
    fi
    verdict="pre-existing or environment"
    [ "$again" != 0 ] && [ "$base" = 0 ] && { verdict="THE CHANGE'S"; mine=$((mine + 1)); }
    echo "  FAIL $t: again=$again base=$base: $verdict"
    grep -m6 -E "not ok|AssertionError|Error:" "$LOGS/full/${t//\//__}.alone.log" | cut -c1-240 | sed 's/^/      /'
  done
  RES[fulltests_mine]=$mine
  (cd "$APP" && npm run -s layout-lint >"$LOGS/layout-lint.log" 2>&1); RES[layout_lint]=$?
  echo "  layout-lint: ${RES[layout_lint]}"; [ "${RES[layout_lint]}" != 0 ] && tail -30 "$LOGS/layout-lint.log"
fi

if want pairs; then
  # PAIR_FILES (space separated test files): each run alone at HEAD and at the base, PAIR_JOBS files at once. A file
  # failing at both is not the change's; failing only at HEAD it is run again at HEAD alone, nothing beside it.
  step "pairs: HEAD and the base, file by file"
  CHROME=$(sh "$ROOT/pill/client/sync/bench/chrome.sh" 2>"$LOGS/chrome.log" | tail -1); export CHROME
  mkdir -p "$LOGS/pairs"
  pair() {
    (cd "$APP" && timeout 600 node --test --test-concurrency=1 --test-timeout=180000 "test/$1" >"$LOGS/pairs/$1.head.log" 2>&1); h=$?
    (cd "$BASE_APP" && timeout 600 node --test --test-concurrency=1 --test-timeout=180000 "test/$1" >"$LOGS/pairs/$1.base.log" 2>&1); b=$?
    echo "PAIR $1 head=$h base=$b"
  }
  export -f pair; export APP BASE_APP LOGS
  printf '%s\n' ${PAIR_FILES:?} | xargs -P "${PAIR_JOBS:-4}" -I{} bash -c 'pair "$1"' _ {} | tee "$LOGS/pairs/results.txt"
  mine=0
  while read -r t; do
    (cd "$APP" && timeout 600 node --test --test-concurrency=1 --test-timeout=180000 "test/$t" >"$LOGS/pairs/$t.again.log" 2>&1) && { echo "  $t: passed at HEAD alone (contention)"; continue; }
    mine=$((mine + 1)); echo "  $t: FAILS AT HEAD ONLY"; grep -m8 -E "not ok|AssertionError|Error:|expected|actual" "$LOGS/pairs/$t.again.log" | cut -c1-260 | sed 's/^/      /'
  done < <(awk '$3 != "head=0" && $4 == "base=0" {print $2}' "$LOGS/pairs/results.txt")
  echo "  both fail: $(awk '$3 != "head=0" && $4 != "base=0" {print $2}' "$LOGS/pairs/results.txt" | tr '\n' ' ')"
  if [ -n "${PAIR_LINT:-}" ]; then
    # layout-lint at HEAD and at the base, each its build's findings.
    (cd "$APP" && npm run -s layout-lint >"$LOGS/pairs/lint.head.log" 2>&1); lh=$?
    (cd "$BASE_APP" && npm run -s layout-lint >"$LOGS/pairs/lint.base.log" 2>&1); lb=$?
    echo "PAIR layout-lint head=$lh base=$lb"
    for w in head base; do echo "  $w: $(grep -E 'found [0-9]+ issue' "$LOGS/pairs/lint.$w.log")"; grep -E '^  \[' "$LOGS/pairs/lint.$w.log" | head -8; done
    [ "$lh" != 0 ] && [ "$lb" = 0 ] && mine=$((mine + 1))
  fi
  RES[pairs_mine]=$mine
fi

rm -rf "${BASE_TREE:-/nonexistent}"
step "summary (HEAD $HEAD_SHA)"
CODE=0
for k in "${!RES[@]}"; do echo "  $k=${RES[$k]}"; [ "${RES[$k]}" != 0 ] && CODE=1; done
echo "VERIFY_EXIT $CODE"
exit $CODE
