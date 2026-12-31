# shellcheck shell=bash
# Sourced by wip-push.sh, wip-fetch.sh and wip-prune.sh: what a wip/<slug>
# branch may be called, and what counts as an AI commit trailer or an AI
# author or committer. The hub's branch_push holds a wip branch to the same
# (pill/crates/git-handoff/src/wip.rs; tests/wip_parity.rs runs both). Runs
# under macOS's /bin/bash 3.2 too.

# No credential prompt: a sandbox has nobody to answer it, so a missing
# credential fails at once instead of hanging.
export GIT_TERMINAL_PROMPT=0

wip_say() { echo "${wip_prog:-wip}: $*" >&2; }
wip_die() { wip_say "$*"; exit 2; }

# wip_first5: the first five lines of stdin on one line, with how many more.
# Reads all of stdin, so the writer never dies of SIGPIPE under pipefail.
wip_first5() {
  awk 'NR <= 5 { printf "%s ", $0 } END { if (NR > 5) printf "(and %d more)", NR - 5 }'
}

# wip_slug <name>: prints the slug of <name> (`<slug>`, `wip/<slug>` or
# `refs/heads/wip/<slug>`), or fails saying why. A slug is one path segment
# of lowercase letters, digits, `.`, `_` and `-`, starting with a letter or
# digit, at most 100 characters; never a name that reads as main, master,
# HEAD or a release, and never a tag or another ref.
wip_slug() {
  local name="$1" slug
  case "$name" in
    refs/tags/* | tags/*) wip_say "$name is a tag; only wip/<slug> branches"; return 1 ;;
    refs/heads/wip/*) slug="${name#refs/heads/wip/}" ;;
    refs/*) wip_say "$name is not a wip/<slug> branch"; return 1 ;;
    origin/*) wip_say "$name: name the branch (wip/<slug>), not a remote-tracking ref"; return 1 ;;
    wip/*) slug="${name#wip/}" ;;
    *) slug="$name" ;;
  esac
  case "$slug" in
    "") wip_say "no slug in '$name'"; return 1 ;;
    main | master | head | trunk | develop | gh-pages | release | release[-._][0-9]* | release[-._]v[0-9]* | v[0-9]*)
      wip_say "'$slug' is refused as a wip slug: it reads as a protected branch, a release or a tag"; return 1 ;;
  esac
  # grep reads line by line: a slug holding a newline would pass it.
  case "$slug" in
    *"
"*) wip_say "slug '$slug' must be one line"; return 1 ;;
  esac
  if [ "${#slug}" -gt 100 ]; then wip_say "slug '$slug' is over 100 characters"; return 1; fi
  if ! printf '%s' "$slug" | LC_ALL=C grep -Eq '^[a-z0-9][a-z0-9._-]*$'; then
    wip_say "slug '$slug' must be lowercase letters, digits, '.', '_' or '-' in one segment (no '/')"; return 1
  fi
  case "$slug" in
    *..* | *.lock | *.) wip_say "slug '$slug' is not a valid branch name"; return 1 ;;
  esac
  printf '%s\n' "$slug"
}

# wip_repo_of <url>: the `<owner>/<name>` of a remote's address (https, ssh,
# scp-like `git@host:owner/name` or a path), its scheme, user, password or
# token and host dropped first, a trailing `/` and `.git` too; prints
# nothing for an address it cannot read so, or one holding anything but
# letters, digits, `.`, `_`, `-` and the `/` between. POSIX sh (and
# `local`, as dash has it) alone: wip-prune.sh names it in its ledger hint.
wip_repo_of() {
  local u="$1" name rest r
  while :; do case "$u" in */) u="${u%/}" ;; *.git) u="${u%.git}" ;; *) break ;; esac; done
  case "$u" in
    *://*)
      u="${u#*://}"
      # The authority (any user:token@host:port) is dropped whole.
      case "$u" in */*) u="${u#*/}" ;; *) u= ;; esac ;;
    *)
      # scp-like `user@host:path`: no `/` before its first `:`.
      case "${u%%:*}" in "$u" | */*) ;; *) u="${u#*:}" ;; esac ;;
  esac
  name="${u##*/}"
  case "$u" in */*) rest="${u%/*}"; r="${rest##*/}/$name" ;; *) r="$name" ;; esac
  case "$r" in "" | /* | */ | *[!A-Za-z0-9._/-]*) return 0 ;; esac
  printf '%s\n' "$r"
}

# The pieces both patterns below are built from. Every qualifier word, `-ai`
# and `agent` must end there (`([^a-z]|$)`), so "Devin Botha", "Claude
# Clifford", "Jules Clinton" and "Claude-Aimé" stay people; a parenthetical
# after a tool's name counts only when it ends the display name ("Claude
# (workhorse)", not "Claude (Jay) Dupont").
_wip_tools='(claude|codex|chatgpt|gemini|copilot|cursor|devin|aider|antigravity|opencode|amp|jules|windsurf|tabnine|codeium|factory-droid)'
_wip_ai_name="${_wip_tools}"'([[:space:]]*[(][^()<>]*[)][[:space:]]*(<|$)|[[:space:]-]+((code|opus|sonnet|haiku|fable|agent|cli|bot|assist|cowork)([^a-z]|$)|[0-9])|-ai([^a-z]|$)|agent([^a-z]|$)|[[]bot[]]|:[a-z0-9])'
# aider's own author: "<Name> (aider)", the tool after a person's name.
_wip_aider='[^<]*[(]aider[)][[:space:]]*'
_wip_vendor_address='<(noreply|no-reply|claude|codex|chatgpt|cursoragent|amp|opencode|devin|agent|bot)@(anthropic[.]com|openai[.]com|cursor[.]com|ampcode[.]com|opencode[.]ai|cognition[.]ai|aider[.]chat|windsurf[.]com|codeium[.]com|tabnine[.]com)>'
_wip_github_bot='<([0-9]+[+])?(claude|copilot|[a-z0-9-]*(claude|copilot|codex|chatgpt|devin|cursor|gemini|jules|aider|opencode|factory-droid)[a-z0-9-]*[[]bot[]])@users[.]noreply[.]github[.]com>'

# An AI commit trailer: a Co-authored-by (or Co-developed-by, Generated-by,
# Assisted-by, ...) whose value is an AI tool (its name with a qualifier as
# an author's is, "Claude Opus 5.5", "Claude:claude-opus-5-5", "Jane
# (aider)"; a tool's or vendor's own name, "Gemini", "GitHub Copilot",
# "GPT-5"), or carries a vendor's own or a tool's bot address
# (<noreply@anthropic.com>, <1+claude[bot]@users.noreply.github.com>); or a
# "Generated with <tool>" footer that starts its line ("🤖 Generated with
# [Claude Code]", "Generated with Amp"). Narrow on purpose: a person called
# Claude, Devin or Haider co-authoring is not one, nor is a person at a
# vendor under an address of their own (Jane Doe <jane@anthropic.com>), nor
# prose such as "regenerated by hand", "generated by gen-roster.mjs from the
# claude manifest" or "drop duplicate items generated by Codex app-server".
# Matched on the lowercased line.
WIP_AI_TRAILER_RE='^[[:space:]]*(co-authored-by|co-developed-by|generated-by|assisted-by|ai-assisted-by|signed-off-by|helped-by)[[:space:]]*:([[:space:]]*('"${_wip_ai_name}"'|((google|github)[[:space:]]+)?(anthropic|openai|chatgpt|codex|gemini|copilot|antigravity|windsurf|codeium|tabnine|amazon q|opencode|ampcode|sourcegraph|factory-droid)([^a-z]|$))|(.*[^a-z0-9])?gpt-?[0-9]|'"${_wip_aider}"'(<|$)|.*'"${_wip_vendor_address}"'|.*'"${_wip_github_bot}"')|^[^a-z0-9]*generated (with|by) [^a-z0-9]*(claude|codex|chatgpt|gemini|copilot|cursor|aider|antigravity|opencode|amp([^a-z]|$))'

# wip_ai_trailers <rev-range...>: prints `<sha12> <line>`
# for each AI trailer in the commits of the range; prints nothing when clean.
wip_ai_trailers() {
  git log --topo-order --format='@@wip-commit@@ %H%n%B' "$@" | WIP_RE="$WIP_AI_TRAILER_RE" LC_ALL=C awk '
    BEGIN { re = ENVIRON["WIP_RE"] }
    /^@@wip-commit@@ / { sha = substr($2, 1, 12); next }
    { line = tolower($0); if (line ~ re) print sha " " $0 }'
}

# wip_rewrite_advice <base> <base-name> <head> <trailers> <identities>:
# prints how to rewrite the commits of <base>..<head> at fault, as
# wip_ai_trailers and wip_ai_identities name them, one numbered step a line.
# As the hub's branch_push says it (held_to_no_ai_attribution in
# pill/crates/git-handoff/src/wip.rs): one `edit` pass, one stop for each
# named commit, whatever is at fault on it, and no other commit re-authored.
# From where the branch left <base>, a commit in its own history: the ones
# below the first at fault stay as they are. With a merge in it, by
# --rebase-merges (flattened, a merged main's commits are replayed as the
# branch's own), and the files are checked after: a merge above a rewritten
# commit is made again, without what was edited by hand in it. Checked against
# the head the rebase starts from, kept in a ref of the worktree's own, not
# <head>: the branch may have gone on since <head> was refused, and putting
# <head>'s files back would undo that.
wip_rewrite_advice() {
  local base="$1" name="$2" head="$3" trailers="$4" identities="$5" from pre=refs/worktree/pre-rebase merges named authored amend stop n=2
  # 1 is no commit shared; anything over is a git that failed.
  from="$(git merge-base "$base" "$head")" || [ "$?" = 1 ] || return 3
  if [ -z "$from" ]; then
    echo "1. the branch shares no commit with $name, so do not rewrite it where it is: replay your own changes alone onto it (\`git rebase --onto $name <old-base>\`, or \`git cherry-pick\` each), under your own (a person's) identity and with no AI trailer"
    return 0
  fi
  from="$(git rev-parse "$from" | cut -c1-12)"
  merges="$(git rev-list --merges --max-count=1 "$from..$head")" || return 3
  named="$(printf '%s\n%s\n' "$trailers" "$identities" | awk 'NF { print $1 }' | sort -u)"
  authored="$(printf '%s\n' "$identities" | awk '$2 == "author:" { print $1 }' | sort -u)"
  echo "1. set your own (a person's) identity (git config user.name / user.email), not an AI tool's"
  if [ -z "$merges" ]; then
    echo "2. \`git rebase -i $from\` and mark each named commit \`edit\`, them alone: every other commit keeps its author"
  else
    n=3
    echo "2. keep the branch's head from before the rebase: \`git update-ref $pre HEAD\`"
    echo "3. \`git rebase -i --rebase-merges $from\` and mark each named commit \`edit\` (for a merge, add a \`break\` line after its \`merge\` line), them alone: every other commit keeps its author"
  fi
  # An amend alone makes the committer the caller; --reset-author is for an
  # AI's authorship and no one else's.
  amend="git commit --amend"
  [ -n "$trailers" ] || amend="$amend --no-edit"
  [ "$authored" != "$named" ] || amend="$amend --reset-author"
  stop="$((n + 1)). at each stop run \`$amend\`"
  if [ -n "$authored" ] && [ "$authored" != "$named" ]; then
    stop="$stop (adding \`--reset-author\` where an AI author is named)"
  fi
  [ -z "$trailers" ] || stop="$stop, deleting its AI trailer lines"
  echo "$stop, then \`git rebase --continue\`"
  if [ -n "$merges" ]; then
    echo "5. before you push, check that \`git diff $pre HEAD\` is empty: the rebase makes the merges above a rewritten commit again, dropping without a stop any edit made by hand in one. If it is not, put the files back with \`git restore --source=$pre --staged --worktree :/\` and commit that"
  fi
}

# An AI author or committer, matched on the lowercased `name <email>`: a
# tool's name with a qualifier after it ("Claude (workhorse)", "Claude Opus
# 5.5", "claude-code", "Codex CLI", "devin-ai-integration", "cursoragent",
# "copilot[bot]"), aider's "<Name> (aider)", a vendor's own address
# (noreply@anthropic.com, codex@openai.com, cursoragent@cursor.com) or a
# tool's GitHub bot account (<id>+claude[bot]@users.noreply.github.com,
# copilot-swe-agent[bot], google-labs-jules[bot], factory-droid[bot],
# claude@ or copilot@users.noreply.github.com). Narrow on purpose, as the
# trailers are: a person called Claude ("Claude Dupont", "Claude Coderre",
# or "Claude" alone) at an address of their own is not one.
WIP_AI_IDENTITY_RE='^'"${_wip_ai_name}"'|^'"${_wip_aider}"'<|'"${_wip_vendor_address}"'$|'"${_wip_github_bot}"'$'

# wip_ai_identities <rev-range...>: prints `<sha12> author: <name> <email>`
# (or `committer:`) for each AI author or committer in the commits of the
# range; prints nothing when clean.
wip_ai_identities() {
  git log --topo-order --format='%H author %an <%ae>%n%H committer %cn <%ce>' "$@" | WIP_RE="$WIP_AI_IDENTITY_RE" LC_ALL=C awk '
    BEGIN { re = ENVIRON["WIP_RE"] }
    { who = substr($0, length($1) + length($2) + 3); if (tolower(who) ~ re) print substr($1, 1, 12) " " $2 ": " who }'
}
