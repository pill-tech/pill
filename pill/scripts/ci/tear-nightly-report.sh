#!/usr/bin/env bash
# What a run of .github/workflows/tear-nightly.yml came to, in its summary and in one tracking issue (label
# `tear-nightly`), once every stage's job has ended:
#
#   bash pill/scripts/ci/tear-nightly-report.sh <folder>
#
# <folder> holds what tear-nightly-stage.sh wrote in each stage's job: tear-nightly-<stage>/{status,result.md};
# none for a stage whose job ended before it ran. The rust stage is RUST_PARTS jobs, one for each part of the tear
# hosts: tear-nightly-rust-<K>/. From the environment:
#   RESULTS    each job's result: "sync=success app=failure browser=… rust=… real-stack=…"
#              (rust's is that of its parts together)
#   RUST_PARTS how many parts the rust stage has
#   STAGE      the one stage asked for by hand; `all` or empty: every stage
#   TEAR_SEED  the run's seed
#   SHA, RUN_URL, and for gh: GH_TOKEN, GH_REPO
#
# A stage of the run that did not succeed (failed, timed out, cancelled, never started) opens the issue, or is added
# to the open one, and this exits 1. Only a run of every stage, all passed, closes it. A seed that is no number says
# nothing of Pill: no stage ran, so the issue is left as it is, and this exits 1. A failing gh fails this too.
set -euo pipefail
die() { echo "tear-nightly-report.sh: $1" >&2; exit 2; }

[ "$#" -eq 1 ] || die "usage: tear-nightly-report.sh <folder>"
folder="$1"
: "${RESULTS:?}" "${RUST_PARTS:?}" "${SHA:?}" "${RUN_URL:?}"
[[ "$RUST_PARTS" =~ ^[1-9][0-9]{0,2}$ ]] || die "RUST_PARTS is '$RUST_PARTS', not a whole number from 1"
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
  echo "Commit $SHA, seed ${TEAR_SEED:-unset}, [run]($RUN_URL)"
  echo
  echo "| Stage | Result |"
  echo "| --- | --- |"
} >"$report"

# An issue's body has a limit, so each stage gets about 4000 bytes of it: whole lines, and no code block left open.
start_of() { # <result.md>
  LC_ALL=C awk '
    { size += length($0) + 1 }
    size > 4000 { if (fenced) print "```"; print "\n(cut: the rest is in the job\047s summary)"; exit }
    /^```/ { fenced = !fenced }
    { print }' "$1"
}

row() { # <name> <folder> <job's result>: a job that did not succeed, and what it left
  local said=""
  [ ! -f "$2/status" ] || said="$(tr -cd 'a-z-' <"$2/status")"
  # A stage that passed in a job that did not failed in a step around it (its artifact, say).
  case "$said" in
    failed | timed-out) echo "| $1 | $said |" >>"$report" ;;
    passed) echo "| $1 | passed, but its job: $3 |" >>"$report" ;;
    *) echo "| $1 | job $3 before the stage ended: see the run |" >>"$report" ;;
  esac
  if [ -f "$2/result.md" ] && [ "$said" != passed ]; then { echo; start_of "$2/result.md"; } >>"$details"; fi
}
# The rust stage's parts share one result, so a part that passed is told from its own status: only the others get a row,
# unless every part passed and a step around one failed.
rust_rows() { # <the parts' result together>
  local k from some=0
  for ((k = 1; k <= RUST_PARTS; k++)); do
    from="$folder/tear-nightly-rust-$k"
    if [ "$(cat "$from/status" 2>/dev/null)" = passed ]; then continue; fi
    some=1
    row "rust $k/$RUST_PARTS" "$from" "$1"
  done
  [ "$some" = 1 ] || echo "| rust | passed, but a part's job: $1 |" >>"$report"
}

for s in "${stages[@]}"; do
  if [ "$stage" != all ] && [ "$stage" != "$s" ]; then continue; fi
  result="$(result_of "$s")"
  if [ "$result" = success ]; then
    echo "| $s | passed |" >>"$report"
    continue
  fi
  failed+=("$s")
  if [ "$s" = rust ]; then rust_rows "$result"; else row "$s" "$folder/tear-nightly-$s" "$result"; fi
done
if [ "${#failed[@]}" -gt 0 ]; then
  cat "$details" >>"$report"
  {
    echo
    echo "Replay a token on that commit with \`bash pill/scripts/tear-run.sh test <file> --fixed --replay <token> --twice\`;" \
      "a tear host's \`<file>\` is \`pill/tear-hosts/Cargo.toml --test <id>\`. A \`tpbt2_\` token goes in \`PBT_REPLAY\` for \`npm run test:pbt\`." \
      "A failure with no token (coverage not met) comes back with the run's seed and number of runs: \`bash pill/tear-hosts/campaign.sh --only <id> hunt <runs> <seed>\`."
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
