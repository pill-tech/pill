#!/usr/bin/env bash
# What a run of .github/workflows/tear-nightly.yml came to, in its summary and in one tracking issue (label
# `tear-nightly`), once every stage's job has ended:
#
#   bash pill/scripts/ci/tear-nightly-report.sh <folder>
#
# <folder> holds each stage's artifact as tear-nightly-stage.sh wrote it: tear-nightly-<stage>/{status,result.md};
# none for a stage whose job ended before it ran. From the environment:
#   RESULTS    each job's result: "sync=success app=failure browser=… rust=… real-stack=…"
#   STAGE      the one stage asked for by hand; `all` or empty: every stage
#   TEAR_SEED  the seed asked for by hand, if any
#   SHA, RUN_URL, and for gh: GH_TOKEN, GH_REPO
#
# A stage of the run that did not succeed (failed, timed out, cancelled, never started) opens the issue, or is added
# to the open one, and this exits 1. Only a run of every stage, all passed, closes it. A seed that is no number says
# nothing of Pill: no stage ran, so the issue is left as it is, and this exits 1. A failing gh fails this too.
set -euo pipefail
die() { echo "tear-nightly-report.sh: $1" >&2; exit 2; }

[ "$#" -eq 1 ] || die "usage: tear-nightly-report.sh <folder>"
folder="$1"
: "${RESULTS:?}" "${SHA:?}" "${RUN_URL:?}"
stages=(sync app browser rust real-stack)
stage="${STAGE:-all}"
case "$stage" in all | sync | app | browser | rust | real-stack) ;; *) die "no stage '$stage'" ;; esac
if [ -n "${TEAR_SEED:-}" ] && ! [[ "$TEAR_SEED" =~ ^[0-9]{1,15}$ ]]; then
  echo "::error::the seed is not a whole number of at most 15 digits: no stage ran"
  exit 1
fi

result_of() { # <stage>: its job's result
  local pair
  for pair in $RESULTS; do
    if [ "${pair%%=*}" = "$1" ]; then echo "${pair#*=}"; return 0; fi
  done
  die "RESULTS names no $1"
}

report="$(mktemp "${TMPDIR:-/tmp}/tear-nightly-report.XXXXXX")"
details="$(mktemp "${TMPDIR:-/tmp}/tear-nightly-report.XXXXXX")"
trap 'rm -f "$report" "$details"' EXIT
failed=()
{
  echo "Commit $SHA, [run]($RUN_URL)"
  echo
  echo "| Stage | Result |"
  echo "| --- | --- |"
} >"$report"
for s in "${stages[@]}"; do
  if [ "$stage" != all ] && [ "$stage" != "$s" ]; then continue; fi
  result="$(result_of "$s")"
  if [ "$result" = success ]; then
    echo "| $s | passed |" >>"$report"
    continue
  fi
  failed+=("$s")
  from="$folder/tear-nightly-$s"
  said=""
  [ ! -f "$from/status" ] || said="$(tr -cd 'a-z-' <"$from/status")"
  # A stage that passed in a job that did not failed in a step around it (its artifact, say).
  case "$said" in
    failed | timed-out) echo "| $s | $said |" >>"$report" ;;
    passed) echo "| $s | passed, but its job: $result |" >>"$report" ;;
    *) echo "| $s | job $result before the stage ended: see the run |" >>"$report" ;;
  esac
  if [ -f "$from/result.md" ] && [ "$said" != passed ]; then { echo; head -c 10000 "$from/result.md"; } >>"$details"; fi
done
if [ "${#failed[@]}" -gt 0 ]; then
  cat "$details" >>"$report"
  {
    echo
    echo "Replay a token on that commit with \`bash pill/scripts/tear-run.sh test <file> --fixed --replay <token> --twice\`;" \
      "a tear host's \`<file>\` is \`pill/tear-hosts/Cargo.toml --test <id>\`. A \`tpbt2_\` token goes in \`PBT_REPLAY\` for \`npm run test:pbt\`."
  } >>"$report"
fi
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || cat "$report" >>"$GITHUB_STEP_SUMMARY"
cat "$report"

label=tear-nightly
open_issue() { gh issue list --label "$label" --state open --json number --jq '.[0].number // empty'; }
if [ "${#failed[@]}" -gt 0 ]; then
  names="$(printf '%s, ' "${failed[@]}")"
  echo "::error::tear-nightly failed: ${names%, }"
  gh label create "$label" --color B60205 --description "The nightly tear campaign failed on main" --force >/dev/null
  open="$(open_issue)"
  if [ -n "$open" ]; then
    gh issue comment "$open" --body-file "$report"
  else
    gh issue create --title "Nightly tear campaign failed on main" --label "$label" --body-file "$report"
  fi
  exit 1
fi
if [ "$stage" = all ]; then
  open="$(open_issue)"
  [ -z "$open" ] || gh issue close "$open" --comment "Every stage passes at $SHA: $RUN_URL"
fi
