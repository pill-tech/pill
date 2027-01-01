#!/usr/bin/env bash
# Tests of pill/scripts/wip-push.sh, wip-fetch.sh and wip-prune.sh, offline:
# a bare repository in a temporary folder stands in for origin. A push from
# main, to main, master, a release or a tag, a force push, a dirty or
# untracked worktree, an AI commit trailer and an AI author or committer
# are refused with nothing pushed; a wip/<slug> round trip (push, fetch at
# the exact commit into a clone and into a warm source with no .git) gets
# the same commit, keeps unchanged files' times and moves no folder; a
# --force-with-lease replaces only the checkout's own branch over what it
# last saw; and prune deletes the wip branches main holds (merged or
# rebased) and keeps the rest, also when git cherry fails (exit 3) or the
# remote refuses one (exit 1); a dead run's prune refs are dropped. Runs
# under macOS's /bin/bash 3.2 too.
#
#   bash pill/scripts/tests/wip-branch.test.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
push="$here/wip-push.sh" fetch="$here/wip-fetch.sh" prune="$here/wip-prune.sh"
# Each step fails closed before the trap is set: bash 3.2's `cd ""` succeeds
# where it is, so a failed mktemp would make tmp this folder, and the trap
# remove it.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/wip-branch-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0

ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>: passes when the command exits with code
  local name="$1" want="$2"; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/err" "$tmp/out"))"; fi
}
same() { # <name> <got> <want>
  if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi
}
says() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 8 "$2")"; fi
}
says_not() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then bad "$1: '$3' is in $(basename "$2")"; else ok "$1"; fi
}
mtime() { if stat -c %Y "$1" >/dev/null 2>&1; then stat -c %Y "$1"; else stat -f %m "$1"; fi; }
inode() { ls -id "$1" | awk '{print $1}'; }

# A git of its own: no user or system config, a made-up author.
export HOME="$tmp/home" GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0
mkdir -p "$HOME"
export GIT_AUTHOR_NAME=Tester GIT_AUTHOR_EMAIL=tester@example.com
export GIT_COMMITTER_NAME=Tester GIT_COMMITTER_EMAIL=tester@example.com
unset GITHUB_TOKEN GH_TOKEN GIT_CONFIG_COUNT 2>/dev/null || true
git config --global init.defaultBranch main
git config --global advice.detachedHead false

origin="$tmp/origin.git"
git init -q --bare "$origin"
git -C "$origin" symbolic-ref HEAD refs/heads/main
a="$tmp/a"
git clone -q "$origin" "$a" 2>/dev/null
mkdir -p "$a/src"
echo one >"$a/src/keep.rs"; echo two >"$a/src/change.rs"; echo three >"$a/src/gone.rs"
printf 'target/\n' >"$a/.gitignore"
git -C "$a" add -A && git -C "$a" commit -qm "feat: start" && git -C "$a" push -q origin main
remote_sha() { git -C "$origin" rev-parse --verify --quiet "$1" || echo none; }
wip_refs() { git -C "$origin" for-each-ref --format='%(refname)' refs/heads/wip/ refs/tags/ | tr '\n' ' '; }
p() { (cd "$a" && bash "$push" "$@"); }

for f in wip-common.sh wip-push.sh wip-fetch.sh wip-prune.sh; do
  exits "bash -n $f" 0 bash -n "$here/$f"
done
same "wip-common.sh sets GIT_TERMINAL_PROMPT=0 (no credential prompt hangs a sandbox)" \
  "$(env -u GIT_TERMINAL_PROMPT bash -c ". '$here/wip-common.sh'; echo \${GIT_TERMINAL_PROMPT-unset}")" "0"

# ------------------------------------------------- push: what is refused
main0="$(remote_sha refs/heads/main)"
exits "push from main is refused" 2 p
says "  ... says why" "$tmp/err" "never pushes from main"
exits "push from main to a wip slug is refused too" 2 p feat-x
git -C "$a" switch -q -c master
exits "push from master is refused" 2 p feat-x
git -C "$a" switch -q -c release/1.2 main
exits "push from release/1.2 is refused" 2 p feat-x
git -C "$a" switch -q -c release.2 main
exits "push from release.2 is refused" 2 p feat-x
git -C "$a" switch -q -c fix/thing main
git -C "$a" branch -q -D master release/1.2 release.2
for t in main master wip/main HEAD release release/1.2 release-1.2 release-v1.2 release.2 release_1 release_v1 v1.2.3 refs/tags/v1 tags/v1 \
  refs/heads/main origin/wip/x wip/a/b "Feat" "a b" ".dot" "a..b" "x.lock" "-x"; do
  exits "push to '$t' is refused" 2 p "$t"
done
for o in --force -f --mirror --all --tags --delete "+HEAD:refs/heads/main" --force-with-lease=wip/x:abc; do
  exits "push $o is refused" 2 p "$o" feat-x
done
same "  ... main untouched on origin" "$(remote_sha refs/heads/main)" "$main0"
same "  ... no wip branch or tag made" "$(wip_refs)" ""

echo dirty >>"$a/src/keep.rs"
exits "push with an unstaged change is refused" 2 p feat-x
says "  ... says why" "$tmp/err" "uncommitted changes"
git -C "$a" add src/keep.rs
exits "push with a staged change is refused" 2 p feat-x
git -C "$a" reset -q --hard
echo new >"$a/src/new.rs"
exits "push with an untracked file is refused" 2 p feat-x
says "  ... names it" "$tmp/err" "src/new.rs"
rm "$a/src/new.rs"
echo root >"$a/ROOT-UNTRACKED"
exits "push from a subfolder with an untracked file at the top is refused" 2 bash -c "cd '$a/src' && bash '$push' feat-x"
says "  ... names it" "$tmp/err" "ROOT-UNTRACKED"
rm "$a/ROOT-UNTRACKED"
i=0
while [ "$i" -lt 6000 ]; do : >"$a/src/untracked-file-$i.txt"; i=$((i + 1)); done
exits "push with 6000 untracked files is refused with exit 2 (no SIGPIPE 141)" 2 p feat-x
says "  ... says so, with how many more" "$tmp/err" "(and 5995 more)"
rm -f "$a"/src/untracked-file-*.txt
mkdir -p "$a/target" && echo built >"$a/target/out"
exits "an ignored file is no bar (dry run)" 0 p --dry-run feat-x
same "  ... a dry run pushes nothing" "$(wip_refs)" ""
exits "a slug that only starts with a release is taken (dry run)" 0 p --dry-run release-timing-guards
says "  ... to wip/<slug>" "$tmp/out" "wip/release-timing-guards "
exits "  ... named as wip/<slug> too (dry run)" 0 p --dry-run wip/release-verify
says "  ... to the same wip/<slug>" "$tmp/out" "wip/release-verify "
same "  ... and pushes nothing" "$(wip_refs)" ""

git -C "$a" switch -q -c wip/feat-x main
echo four >>"$a/src/change.rs"
git -C "$a" commit -qam "feat: change

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
exits "push with a Co-Authored-By: Claude trailer is refused" 2 p
says "  ... names the commit" "$tmp/err" "$(git -C "$a" rev-parse HEAD | cut -c1-12)"
git -C "$a" commit -q --amend -m "feat: change

Generated with [Claude Code](https://claude.com/claude-code)"
exits "push with a 'Generated with Claude Code' footer is refused" 2 p
git -C "$a" commit -q --amend -m "feat: change

Co-authored-by: Codex <codex@openai.com>"
exits "push with a Codex co-author is refused" 2 p
for t in "Co-authored-by: claude[bot] <209825114+claude[bot]@users.noreply.github.com>" \
  "Co-authored-by: Claude <claude@users.noreply.github.com>" \
  "Co-authored-by: opencode <noreply@opencode.ai>" \
  "Co-authored-by: Amp <amp@ampcode.com>" \
  "🤖 Generated with [Claude Code](https://claude.com/claude-code)" \
  "  * Generated by Codex" \
  "Generated with Amp"; do
  git -C "$a" commit -q --amend -m "feat: change

$t"
  exits "push with '$t' is refused" 2 p
done
same "  ... still nothing on origin" "$(wip_refs)" ""
git -C "$a" commit -q --amend -m "feat: change"
for t in "Claude (workhorse) <tester@example.com>" "Codex <codex@openai.com>" "claude[bot] <209825114+claude[bot]@users.noreply.github.com>"; do
  git -C "$a" commit -q --amend --no-edit --author="$t"
  exits "push with author '$t' is refused" 2 p
  says "  ... names the commit and its author" "$tmp/err" "$(git -C "$a" rev-parse HEAD | cut -c1-12) author: $t"
done
git -C "$a" commit -q --amend --no-edit --reset-author
for name in "Claude (workhorse)" "Claude"; do
  GIT_COMMITTER_NAME="$name" GIT_COMMITTER_EMAIL=noreply@anthropic.com git -C "$a" commit -q --amend --no-edit
  exits "push with committer '$name <noreply@anthropic.com>' is refused" 2 p
  says "  ... names the committer" "$tmp/err" "committer: $name <noreply@anthropic.com>"
  says "  ... an amend alone makes it the caller's" "$tmp/err" "at each stop run \`git commit --amend --no-edit\`, then"
  says_not "  ... and leaves the author, who is a person" "$tmp/err" "--reset-author"
done
git -C "$a" commit -q --amend --author="Claude Code <x@example.com>" -m "feat: change

Co-authored-by: Codex <codex@openai.com>"
exits "push with an AI trailer and an AI author is refused" 2 p
says "  ... names the trailer" "$tmp/err" "Co-authored-by: Codex <codex@openai.com>"
says "  ... and the author, in the same run" "$tmp/err" "author: Claude Code <x@example.com>"
says "  ... one pass, from where the branch left main, for both" "$tmp/err" "\`git rebase -i --rebase-merges $(git -C "$a" merge-base origin/main HEAD | cut -c1-12)\` and mark each named commit \`edit\` (for a merge, add a \`break\` line after its \`merge\` line), them alone"
says "  ... amended once, the author reset with the trailer dropped" "$tmp/err" "run \`git commit --amend --reset-author\`, deleting its AI trailer lines, then"
says_not "  ... never every commit of the branch" "$tmp/err" "--exec"
says "  ... the files checked after, with no merge in it yet too" "$tmp/err" "5. before you push, check that \`git diff refs/worktree/pre-rebase HEAD\` is empty"
says "  ... a first push needs no lease" "$tmp/err" "fix them, then push again"
says_not "  ... nor is told of one" "$tmp/err" "--force-with-lease"
git -C "$a" commit -q --amend --reset-author -m "feat: change"
same "  ... the author and committer are back to Tester" "$(git -C "$a" log -1 --format='%an <%ae> %cn <%ce>')" "Tester <tester@example.com> Tester <tester@example.com>"
same "  ... still nothing on origin" "$(wip_refs)" ""
git -C "$a" commit -q --amend -m "feat: change

Regenerated by hand after the cursor blink fix.
roster.gen.ts is generated by gen-roster.mjs from the claude, codex and gemini manifests.
Generated by amplify.sh, not by hand.
Drop duplicate items generated by Codex app-server.
Thread titles generated by Gemini are now cached.

Co-authored-by: Claude Dupont <claude.dupont@example.com>
Co-authored-by: Haider Ali <haider@example.com>"

# ------------------------------------------------- push: a wip round trip
git -C "$a" tag -a v9.9.9 -m tag
git -C "$a" config push.followTags true
exits "push of wip/feat-x" 0 p
sha1="$(git -C "$a" rev-parse HEAD)"
same "  ... origin has the exact commit" "$(remote_sha refs/heads/wip/feat-x)" "$sha1"
same "  ... the last line is the handoff" "$(tail -n 1 "$tmp/out")" "wip/feat-x $sha1"
same "  ... no tag pushed (push.followTags on)" "$(git -C "$origin" tag)" ""
same "  ... main untouched" "$(remote_sha refs/heads/main)" "$main0"
same "  ... upstream set" "$(git -C "$a" rev-parse --abbrev-ref '@{u}')" "origin/wip/feat-x"
git -C "$a" tag -d v9.9.9 >/dev/null
says "  ... people's co-author trailers (Claude Dupont, Haider) and prose naming tools are fine" "$tmp/err" "pushing"
# The trailer pattern line by line: a footer starts its line, prose does not.
trailer_re="$(bash -c ". '$here/wip-common.sh' && printf %s \"\$WIP_AI_TRAILER_RE\"")"
trailer() { printf '%s\n' "$1" | WIP_RE="$trailer_re" LC_ALL=C awk 'BEGIN { re = ENVIRON["WIP_RE"] } { print (tolower($0) ~ re) ? "trailer" : "prose" }'; }
for t in "drop duplicate items generated by Codex app-server" "Thread titles generated by Gemini are now cached." \
  "fix: lint the files generated with claude-gen" "Regenerated with Claude Code by hand"; do
  same "  '$t' is prose" "$(trailer "$t")" "prose"
done
for t in "🤖 Generated with [Claude Code](https://claude.com/claude-code)" "Generated with Amp" "Generated-by: Gemini" "> generated with Cursor" \
  "Generated with opencode" "Co-authored-by: Jane Doe (aider) <jane@example.com>" "Assisted-by: Claude:claude-opus-5-5" "Co-developed-by: Claude Opus 5.5 <noreply@anthropic.com>" \
  "Co-authored-by: factory-droid[bot] <138933559+factory-droid[bot]@users.noreply.github.com>"; do
  same "  '$t' is a trailer" "$(trailer "$t")" "trailer"
done
# People at a vendor, and people whose names start with a tool's.
for t in "Co-authored-by: Jane Doe <jane@anthropic.com>" "Signed-off-by: Sam Altman <sam@openai.com>" "Co-authored-by: Mara Gemini <mara@example.com>" \
  "Co-authored-by: Claude Coderre <cc@example.com>" "Co-authored-by: Mara <mara@codexsoftware.com>" "Co-authored-by: Devin Botha <d@example.com>" "Co-authored-by: Claude (Jay) Dupont <c@example.com>"; do
  same "  '$t' is not" "$(trailer "$t")" "prose"
done

# The identity pattern on `name <email>`: a tool with a qualifier, a vendor's
# own address or a tool's bot account; a person called Claude is not one.
identity_re="$(bash -c ". '$here/wip-common.sh' && printf %s \"\$WIP_AI_IDENTITY_RE\"")"
identity() { printf '%s\n' "$1" | WIP_RE="$identity_re" LC_ALL=C awk 'BEGIN { re = ENVIRON["WIP_RE"] } { print (tolower($0) ~ re) ? "ai" : "person" }'; }
for t in "Claude Dupont <claude.dupont@example.com>" "Claude <claude@example.com>" "Amparo Ruiz <amparo@example.com>" "Jane <jane@anthropic.com>" "Cursor Smith <cs@example.com>" "Tester <tester@example.com>" \
  "Devin Botha <d@example.com>" "Claude Clifford <c@example.com>" "Jules Clinton <j@example.com>" "Devin Cline <d@example.com>" "Claude Coderre <c@example.com>" "Claude Botelho <c@example.com>" \
  "Claude-Aimé Dupont <c@example.com>" "Jules-Aimé Martin <j@example.com>" "Claude (Jay) Dupont <c@example.com>"; do
  same "  '$t' is a person" "$(identity "$t")" "person"
done
for t in "Claude (workhorse) <abdullah@example.com>" "Claude Opus 5.5 <x@example.com>" "claude-code <x@example.com>" "Codex CLI <x@example.com>" "Gemini Code Assist <x@example.com>" \
  "devin-ai-integration[bot] <158243242+devin-ai-integration[bot]@users.noreply.github.com>" "Jane <noreply@anthropic.com>" "Copilot <198982749+Copilot@users.noreply.github.com>" \
  "x <161369871+google-labs-jules[bot]@users.noreply.github.com>" "x <claude@users.noreply.github.com>" "cursoragent <cursoragent@cursor.com>" \
  "Claude(reviewer) <x@example.com>" "Jane Doe (aider) <jane@example.com>" "factory-droid[bot] <138933559+factory-droid[bot]@users.noreply.github.com>"; do
  same "  '$t' is AI" "$(identity "$t")" "ai"
done

git -C "$a" switch -q -c fix/other main
echo five >"$a/src/other.rs" && git -C "$a" add -A && git -C "$a" commit -qm "fix: other"
exits "push of a branch of another name to wip/other" 0 p other
same "  ... origin has it" "$(remote_sha refs/heads/wip/other)" "$(git -C "$a" rev-parse HEAD)"
git -C "$a" switch -q --detach HEAD
exits "push of a detached HEAD to wip/other-2" 0 p other-2
exits "--force-with-lease from a detached HEAD is refused" 2 p --force-with-lease other
exits "push of a detached HEAD with no slug is refused" 2 p
git -C "$a" switch -q fix/other
exits "--force-with-lease from fix/other onto wip/other is refused" 2 p --force-with-lease other
says "  ... says why" "$tmp/err" "only from the branch wip/other itself"

# Non-fast-forward: refused without a lease, through with it.
git -C "$a" switch -q wip/feat-x
git -C "$a" commit -q --amend -m "feat: change, amended"
sha2="$(git -C "$a" rev-parse HEAD)"
exits "an amended wip/feat-x without --force-with-lease is refused by the remote" 1 p
same "  ... origin still has the first commit" "$(remote_sha refs/heads/wip/feat-x)" "$sha1"
exits "with --force-with-lease it goes through" 0 p --force-with-lease
same "  ... origin has the amended commit" "$(remote_sha refs/heads/wip/feat-x)" "$sha2"

# Someone else's push since this checkout last looked is not overwritten.
b="$tmp/b"
git clone -q "$origin" "$b" 2>/dev/null
git -C "$b" switch -q wip/feat-x
echo theirs >"$b/src/theirs.rs" && git -C "$b" add -A && git -C "$b" commit -qm "feat: theirs"
git -C "$b" push -q origin wip/feat-x
theirs="$(git -C "$b" rev-parse HEAD)"
git -C "$a" commit -q --amend -m "feat: change, amended again"
exits "a --force-with-lease over a newer push is refused" 1 p --force-with-lease
same "  ... their commit stays" "$(remote_sha refs/heads/wip/feat-x)" "$theirs"
# Worktrees share refs/remotes: a sibling worktree's wip-fetch moves
# origin/wip/feat-x to their commit, which this branch never held.
git -C "$a" worktree add -q --detach "$tmp/a-sib" main
exits "a sibling worktree fetches wip/feat-x" 0 bash "$fetch" -C "$tmp/a-sib" feat-x
same "  ... the shared tracking ref is now theirs" "$(git -C "$a" rev-parse refs/remotes/origin/wip/feat-x)" "$theirs"
exits "--force-with-lease over a commit only a sibling worktree fetched is refused" 2 p --force-with-lease
says "  ... says why" "$tmp/err" "which this branch never held"
same "  ... their commit stays" "$(remote_sha refs/heads/wip/feat-x)" "$theirs"
git -C "$a" worktree remove --force "$tmp/a-sib"
git -C "$a" fetch -q origin
git -C "$a" reset -q --hard origin/wip/feat-x
# A first push with --force-with-lease: the branch is not there yet.
git -C "$a" switch -q -c wip/fresh main
echo fresh >"$a/src/fresh.rs" && git -C "$a" add -A && git -C "$a" commit -qm "feat: fresh"
exits "--force-with-lease of a branch origin does not have yet" 0 p --force-with-lease
same "  ... origin has it" "$(remote_sha refs/heads/wip/fresh)" "$(git -C "$a" rev-parse HEAD)"
# A branch origin has but this checkout never saw: refused (stale info).
git -C "$b" switch -q -c wip/unseen main
echo unseen >"$b/src/unseen.rs" && git -C "$b" add -A && git -C "$b" commit -qm "feat: unseen"
git -C "$b" push -q origin wip/unseen
git -C "$a" switch -q -c wip/unseen main
echo mine >"$a/src/mine.rs" && git -C "$a" add -A && git -C "$a" commit -qm "feat: mine"
exits "--force-with-lease over a branch never seen here is refused" 1 p --force-with-lease
says "  ... stale info" "$tmp/err" "stale info"
same "  ... their commit stays" "$(remote_sha refs/heads/wip/unseen)" "$(git -C "$b" rev-parse HEAD)"
git -C "$a" switch -q wip/feat-x

# ------------------------------------------------- fetch
c="$tmp/c"
git clone -q "$origin" "$c" 2>/dev/null
f() { (cd "$c" && bash "$fetch" "$@"); }
exits "fetch wip/feat-x at its tip into a clone" 0 f feat-x "$theirs"
same "  ... HEAD is the exact commit, detached" "$(git -C "$c" rev-parse HEAD) $(git -C "$c" symbolic-ref -q HEAD || echo detached)" "$theirs detached"
same "  ... the last line is the commit" "$(tail -n 1 "$tmp/out")" "wip/feat-x $theirs"
same "  ... main's local branch untouched" "$(git -C "$c" rev-parse refs/heads/main)" "$main0"
exits "fetch an older commit of the branch, exactly" 0 f wip/feat-x "$sha2"
same "  ... HEAD is that commit" "$(git -C "$c" rev-parse HEAD)" "$sha2"
exits "fetch with a short sha of the tip" 0 f feat-x "$(echo "$theirs" | cut -c1-10)"
same "  ... HEAD is the tip" "$(git -C "$c" rev-parse HEAD)" "$theirs"
exits "fetch a commit not on the branch is refused" 2 f feat-x "$sha1"
says "  ... says why" "$tmp/err" "is not on wip/feat-x"
exits "fetch a commit of another branch is refused" 2 f feat-x "$(remote_sha refs/heads/wip/other)"
same "  ... HEAD stays" "$(git -C "$c" rev-parse HEAD)" "$theirs"
exits "fetch main is refused" 2 f main
exits "fetch a missing wip branch fails" 2 f no-such-branch
exits "fetch a non-sha is refused" 2 f feat-x HEAD~1
echo local >>"$c/src/keep.rs"
exits "fetch over a tracked change is refused" 2 f other
exits "  ... with --force it goes through" 0 f --force other
same "  ... HEAD is wip/other" "$(git -C "$c" rev-parse HEAD)" "$(remote_sha refs/heads/wip/other)"
exits "fetch --no-checkout leaves HEAD" 0 f --no-checkout feat-x
same "  ... HEAD still wip/other" "$(git -C "$c" rev-parse HEAD)" "$(remote_sha refs/heads/wip/other)"
same "  ... the tracking ref has the tip" "$(git -C "$c" rev-parse refs/remotes/origin/wip/feat-x)" "$theirs"

# A warm source with no .git (as `git archive` of main leaves it), with a
# build beside it: made a repository where it is, depth 1, nothing moved.
w="$tmp/warm"
mkdir -p "$w"
git -C "$a" archive "$main0" | tar -x -C "$w"
mkdir -p "$w/target" && echo build >"$w/target/cache"
touch -t 202001010000 "$w/src/keep.rs" "$w/src/change.rs"
before_keep="$(mtime "$w/src/keep.rs")" before_dir="$(inode "$w")" before_target="$(inode "$w/target")"
exits "fetch --init into a warm source with no .git" 0 bash "$fetch" -C "$w" --init --url "$origin" feat-x "$theirs"
same "  ... HEAD is the exact commit" "$(git -C "$w" rev-parse HEAD)" "$theirs"
same "  ... a shallow, depth-1 repository" "$(git -C "$w" rev-parse --is-shallow-repository) $(git -C "$w" rev-list --count HEAD)" "true 1"
same "  ... an unchanged file keeps its time" "$(mtime "$w/src/keep.rs")" "$before_keep"
same "  ... a changed file is the commit's" "$(cat "$w/src/change.rs")" "$(git -C "$w" show "$theirs:src/change.rs")"
same "  ... a new file is there" "$(cat "$w/src/theirs.rs")" "theirs"
same "  ... the build stays" "$(cat "$w/target/cache")" "build"
same "  ... no folder moved (same inodes)" "$(inode "$w") $(inode "$w/target")" "$before_dir $before_target"
same "  ... clean against the commit" "$(git -C "$w" status --porcelain --untracked-files=no)" ""
# A file the commit no longer has: kept, or deleted with --clean.
git -C "$a" switch -q -c wip/drop "$theirs"
git -C "$a" rm -q src/gone.rs && git -C "$a" commit -qm "refactor: drop gone.rs"
exits "push wip/drop" 0 p
drop="$(git -C "$a" rev-parse HEAD)"
exits "fetch the next commit into the warm source" 0 bash "$fetch" -C "$w" drop "$drop"
same "  ... HEAD moved" "$(git -C "$w" rev-parse HEAD)" "$drop"
rm -rf "$tmp/w2" && mkdir -p "$tmp/w2" && git -C "$a" archive "$main0" | tar -x -C "$tmp/w2" && mkdir -p "$tmp/w2/target" && echo b >"$tmp/w2/target/x"
exits "fetch --init --clean into another warm source" 0 bash "$fetch" -C "$tmp/w2" --init --clean --url "$origin" drop
same "  ... the file the commit dropped is gone" "$([ -e "$tmp/w2/src/gone.rs" ] && echo there || echo gone)" "gone"
same "  ... the ignored build stays" "$(cat "$tmp/w2/target/x")" "b"
exits "fetch without --init into a folder with no .git is refused" 2 bash "$fetch" -C "$tmp/home" feat-x
exits "--init inside another checkout is refused" 2 bash "$fetch" -C "$c/src" --init feat-x
same "  ... no repository made in it" "$([ -e "$c/src/.git" ] && echo made || echo none)" "none"
exits "--init of \$HOME is refused" 2 bash "$fetch" -C "$HOME" --init --clean --url "$origin" feat-x
same "  ... no .git made there" "$([ -e "$HOME/.git" ] && echo made || echo none)" "none"
exits "--init of / is refused" 2 bash "$fetch" -C / --init --no-checkout --url "$origin" feat-x
says "  ... by the / guard, before git init" "$tmp/err" "--init refused for /"
# A folder that is no copy of the source (a home-like one): nothing touched.
h="$tmp/homelike"
mkdir -p "$h/.ssh" "$h/.cargo/registry" "$h/notes"
echo key >"$h/.ssh/id_ed25519"; echo idx >"$h/.cargo/registry/idx"
echo todo >"$h/notes/todo.txt"; echo readme >"$h/README.md"
snap() { (cd "$1" && find . -path ./.git -prune -o -type f -print | sort | while read -r x; do cksum "$x"; done); }
before_h="$(snap "$h")"
exits "--init --clean of a folder that is no copy of the source is refused" 2 bash "$fetch" -C "$h" --init --clean --url "$origin" feat-x
says "  ... says why" "$tmp/err" "it is not a copy of this source"
same "  ... no file deleted or changed" "$(snap "$h")" "$before_h"
same "  ... no .git left behind" "$([ -e "$h/.git" ] && echo left || echo none)" "none"
# A .git a killed --init left in the wrong folder (its trap never ran): the
# retry, with --init or without, is refused the same way, nothing touched.
h2="$tmp/homelike2"
mkdir -p "$h2/.ssh" "$h2/notes"
echo key >"$h2/.ssh/id_ed25519"; echo todo >"$h2/notes/todo.txt"; echo readme >"$h2/README.md"
git init -q "$h2" && git -C "$h2" remote add origin "$origin"
before_h2="$(snap "$h2")"
exits "--init --clean over a killed --init's .git in a folder that is no copy is refused" 2 bash "$fetch" -C "$h2" --init --clean --url "$origin" feat-x
says "  ... says why" "$tmp/err" "it is not a copy of this source"
exits "  ... and so is a plain fetch into it" 2 bash "$fetch" -C "$h2" --clean feat-x
same "  ... no file deleted or changed" "$(snap "$h2")" "$before_h2"
same "  ... HEAD still unborn" "$(git -C "$h2" rev-parse --verify --quiet HEAD || echo unborn)" "unborn"
exits "  ... --no-checkout into it fetches, writing nothing" 0 bash "$fetch" -C "$h2" --no-checkout feat-x
same "  ... still no file changed" "$(snap "$h2")" "$before_h2"
# The same left-behind .git in a real warm source: the retry goes through.
mkdir -p "$tmp/w4" && git -C "$a" archive "$main0" | tar -x -C "$tmp/w4"
git init -q "$tmp/w4"
exits "--init over a killed --init's .git in a warm source" 0 bash "$fetch" -C "$tmp/w4" --init --url "$origin" feat-x "$theirs"
same "  ... HEAD is the exact commit" "$(git -C "$tmp/w4" rev-parse HEAD)" "$theirs"
mkdir -p "$tmp/w3" && git -C "$a" archive "$main0" | tar -x -C "$tmp/w3"
exits "--init of a missing branch fails" 2 bash "$fetch" -C "$tmp/w3" --init --url "$origin" no-such-branch
same "  ... no .git left behind" "$([ -e "$tmp/w3/.git" ] && echo left || echo none)" "none"
# A token reaches git through the environment, not its config.
exits "fetch with GITHUB_TOKEN set (local remote: unused)" 0 env GITHUB_TOKEN=t0ken bash "$fetch" -C "$c" feat-x
says_not "  ... the token is not in .git/config" "$c/.git/config" "t0ken"
if grep -n -E '\bmv\b' "$fetch" | grep -v '^[0-9]*:#' >/dev/null; then bad "wip-fetch.sh never runs mv"; else ok "wip-fetch.sh never runs mv"; fi

# ------------------------------------------------- prune
# Merge wip/feat-x into main (a merge commit); rebase wip/drop's change onto
# main as a new commit; leave wip/other and wip/other-2 unmerged.
git -C "$a" switch -q main
git -C "$a" pull -q --ff-only origin main
git -C "$a" merge -q --no-ff -m "Merge wip/feat-x" "origin/wip/feat-x"
git -C "$a" cherry-pick "$drop" >/dev/null
git -C "$a" push -q origin main
before="$(git -C "$origin" for-each-ref --format='%(refname)' refs/heads/ | tr '\n' ' ')"
exits "prune --dry-run" 0 bash -c "cd '$a' && bash '$prune' --dry-run"
says "  ... would delete the merged branch" "$tmp/out" "would delete wip/feat-x $theirs (on main)"
says "  ... and the one rebased onto main" "$tmp/out" "would delete wip/drop $drop (rebased onto main)"
says "  ... keeps the unmerged one" "$tmp/out" "kept wip/other "
same "  ... a dry run deletes nothing" "$(git -C "$origin" for-each-ref --format='%(refname)' refs/heads/ | tr '\n' ' ')" "$before"
says_not "  ... a dry run names no ledger follow-up" "$tmp/err" "git_remote_refs"
exits "prune of one slug" 0 bash -c "cd '$a' && bash '$prune' drop"
says "  ... deleted it" "$tmp/out" "deleted wip/drop $drop"
same "  ... gone from origin" "$(remote_sha refs/heads/wip/drop)" "none"
same "  ... wip/feat-x not looked at" "$(remote_sha refs/heads/wip/feat-x)" "$theirs"
# The repository named too (a project with several needs it): the last two
# segments of the remote's address, here a path ($tmp's name/origin).
says "  ... names the call that has Pill's push ledger see it gone" "$tmp/err" "1 wip branch(es) deleted outside Pill: from a Pill thread, run git_remote_refs {\"kind\":\"heads\",\"prefix\":\"wip/\",\"repo\":\"${tmp##*/}/origin\"}"
# A failing git cherry keeps the branch (it never reads as nothing left).
realgit="$(command -v git)"
mkdir -p "$tmp/shim"
cat >"$tmp/shim/git" <<EOF
#!/bin/sh
if [ "\$1" = cherry ]; then echo "fatal: cherry broken (test shim)" >&2; exit 128; fi
exec "$realgit" "\$@"
EOF
chmod +x "$tmp/shim/git"
exits "prune with git cherry failing exits 3" 3 env PATH="$tmp/shim:$PATH" bash -c "cd '$a' && bash '$prune' other"
says "  ... keeps the unmerged branch" "$tmp/out" "kept wip/other $(git -C "$a" rev-parse fix/other) (git cherry failed)"
says_not "  ... deletes nothing" "$tmp/out" "deleted"
says "  ... names it on stderr" "$tmp/err" "1 wip branch(es) on origin could not be judged and were kept: wip/other"
same "  ... still on origin" "$(remote_sha refs/heads/wip/other)" "$(git -C "$a" rev-parse fix/other)"
exits "  ... with a merged branch beside it: 3, the merged one still listed" 3 env PATH="$tmp/shim:$PATH" bash -c "cd '$a' && bash '$prune' --dry-run feat-x other"
says "  ... would delete wip/feat-x" "$tmp/out" "would delete wip/feat-x $theirs (on main)"
says "  ... kept wip/other" "$tmp/out" "kept wip/other "
cat >"$tmp/shim/git" <<EOF
#!/bin/sh
if [ "\$1" = merge-base ]; then echo "fatal: merge-base broken (test shim)" >&2; exit 128; fi
exec "$realgit" "\$@"
EOF
exits "prune with git merge-base failing exits 3" 3 env PATH="$tmp/shim:$PATH" bash -c "cd '$a' && bash '$prune' feat-x other"
says "  ... keeps wip/feat-x" "$tmp/out" "kept wip/feat-x $theirs (git merge-base failed)"
says "  ... names both on stderr" "$tmp/err" "2 wip branch(es) on origin could not be judged and were kept: wip/feat-x wip/other"
says_not "  ... never says no merged branches is all" "$tmp/out" "deleted"
same "  ... wip/feat-x still on origin" "$(remote_sha refs/heads/wip/feat-x)" "$theirs"
cat >"$tmp/shim/git" <<EOF
#!/bin/sh
if [ "\$1" = cherry ]; then exit 0; fi
exec "$realgit" "\$@"
EOF
exits "prune with git cherry listing nothing exits 3" 3 env PATH="$tmp/shim:$PATH" bash -c "cd '$a' && bash '$prune' other"
says "  ... keeps it" "$tmp/out" "kept wip/other $(git -C "$a" rev-parse fix/other) (git cherry listed no commits)"
# A dotted slug and slugs one another starts with: each matched only by
# itself in git push's answer, with the remote refusing two of them.
git -C "$a" push -q origin main:refs/heads/wip/a.b main:refs/heads/wip/axb main:refs/heads/wip/foo main:refs/heads/wip/foobar
cat >"$origin/hooks/update" <<'EOF'
#!/bin/sh
case "$1" in refs/heads/wip/a.b | refs/heads/wip/foo) echo "test hook: keeping $1" >&2; exit 1 ;; esac
exit 0
EOF
chmod +x "$origin/hooks/update"
exits "prune with origin refusing wip/a.b and wip/foo" 1 bash -c "cd '$a' && bash '$prune' a.b axb foo foobar"
says "  ... deleted wip/axb" "$tmp/out" "deleted wip/axb "
says "  ... deleted wip/foobar" "$tmp/out" "deleted wip/foobar "
says "  ... kept wip/a.b, refused" "$tmp/out" "kept wip/a.b $(git -C "$a" rev-parse main) refused"
says "  ... kept wip/foo, refused" "$tmp/out" "kept wip/foo $(git -C "$a" rev-parse main) refused"
says_not "  ... never says wip/a.b deleted" "$tmp/out" "deleted wip/a.b "
says_not "  ... never says wip/foo deleted" "$tmp/out" "deleted wip/foo "
same "  ... origin as said" "$(remote_sha refs/heads/wip/a.b) $(remote_sha refs/heads/wip/axb) $(remote_sha refs/heads/wip/foo) $(remote_sha refs/heads/wip/foobar)" \
  "$(git -C "$a" rev-parse main) none $(git -C "$a" rev-parse main) none"
rm "$origin/hooks/update"
# Another run's refs beside this one's are not touched; a dead run's are
# dropped. The test shell itself stands in for a live run.
git -C "$a" update-ref refs/wip-prune/other/keep "$main0"
sh -c 'exit 0' &
deadpid=$!
wait "$deadpid"
git -C "$a" update-ref "refs/wip-prune/$deadpid/main" "$main0"
git -C "$a" update-ref "refs/wip-prune/$deadpid/wip/x" "$main0"
git -C "$a" update-ref "refs/wip-prune/$$/main" "$main0"
exits "prune of everything merged" 0 bash -c "cd '$a' && bash '$prune'"
same "  ... wip/feat-x deleted" "$(remote_sha refs/heads/wip/feat-x)" "none"
same "  ... wip/other kept" "$(remote_sha refs/heads/wip/other)" "$(git -C "$a" rev-parse fix/other)"
same "  ... wip/other-2 kept" "$(remote_sha refs/heads/wip/other-2)" "$(git -C "$a" rev-parse fix/other)"
same "  ... main untouched" "$(remote_sha refs/heads/main)" "$(git -C "$a" rev-parse main)"
same "  ... no refs of its own or a dead run's left behind; a live run's untouched" "$(git -C "$a" for-each-ref --format='%(refname)' refs/wip-prune/ | sort | tr '\n' ' ')" "$(printf '%s\n' "refs/wip-prune/$$/main" refs/wip-prune/other/keep | sort | tr '\n' ' ')"
git -C "$a" update-ref -d "refs/wip-prune/$$/main"
# A merged, non-wip branch is never deleted.
git -C "$a" push -q origin "$main0:refs/heads/feature/old"
exits "prune with a merged non-wip branch" 0 bash -c "cd '$a' && bash '$prune'"
same "  ... feature/old untouched" "$(remote_sha refs/heads/feature/old)" "$main0"
exits "prune of a bad slug is refused" 2 bash -c "cd '$a' && bash '$prune' main"
# A slug holding a newline: grep alone would take each line as a slug.
exits "a slug holding a newline is refused" 1 bash -c '. "$1"; wip_slug "$2"' _ "$here/wip-common.sh" "$(printf 'feat\nx')"
# wip_repo_of: owner/name from any form of a remote's address, never its
# credentials or host, under bash and a POSIX sh (dash where there is one).
for sh in bash sh; do
  command -v "$sh" >/dev/null 2>&1 || continue
  while IFS='|' read -r url want; do
    same "wip_repo_of ($sh) $url" "$("$sh" -c '. "$1"; wip_repo_of "$2"' _ "$here/wip-common.sh" "$url")" "$want"
  done <<'URLS'
https://github.com/pill-tech/pill.git|pill-tech/pill
https://github.com/pill-tech/pill/|pill-tech/pill
https://x-access-token:t0ken@github.com/pill-tech/pill.git/|pill-tech/pill
https://t0ken@github.com/|
https://t0ken@github.com|
https://t0ken@github.com/pill|pill
ssh://git@github.com:22/pill-tech/pill.git|pill-tech/pill
git@github.com:pill-tech/pill.git|pill-tech/pill
/srv/git/pill-tech/pill.git|pill-tech/pill
file:///srv/git/o/r.git|o/r
https://github.com/o/r"x|
/pill|
|
URLS
done

# ------------------------------------------------- push: re-authoring as told
# advised <repo>: follows the advice kept in $tmp/said, its commands as they are
# said: an `edit` on each named commit (a `break` after a named merge), and
# at each stop the amend, --reset-author only where an AI author is named.
advised() {
  local r="$1" keep cmd stop at msg
  keep="$(sed -n 's/^  2\. keep .*: `\(git update-ref [^`]*\)`$/\1/p' "$tmp/said")"
  cmd="$(sed -n 's/^  3\. `\(git rebase [^`]*\)`.*/\1/p' "$tmp/said")"
  stop="$(sed -n 's/^  4\. at each stop run `\([^`]*\)`.*/\1/p' "$tmp/said")"
  [ -n "$keep" ] && [ -n "$cmd" ] && [ -n "$stop" ] || return 1
  sed -n 's/^  \([0-9a-f]\{12\}\) .*/\1/p' "$tmp/said" | sort -u >"$tmp/named"
  # What each stop is for, by subject: a commit has a new id once replayed.
  : >"$tmp/authored"
  for at in $(sed -n 's/^  \([0-9a-f]\{12\}\) author: .*/\1/p' "$tmp/said"); do
    git -C "$r" log -1 --format=%s "$at" >>"$tmp/authored"
  done
  cat >"$tmp/todo.sh" <<'TODO'
awk -v named="$NAMED" 'BEGIN { n = split(named, at, " ") }
  { sha = $1 == "merge" ? $3 : $2; hit = 0
    for (i = 1; i <= n; i++) if (length(sha) >= 4 && (index(at[i], sha) == 1 || index(sha, at[i]) == 1)) hit = 1
    if (hit && $1 == "pick") sub(/^pick/, "edit")
    print
    if (hit && $1 == "merge") print "break" }' "$1" >"$1.new" && mv "$1.new" "$1"
TODO
  git -C "$r" ${keep#git } || return 1
  stops=0
  NAMED="$(tr '\n' ' ' <"$tmp/named")" GIT_SEQUENCE_EDITOR="sh '$tmp/todo.sh'" git -C "$r" ${cmd#git } || return 1
  while [ -d "$r/.git/rebase-merge" ]; do
    stops=$((stops + 1))
    [ "$stops" -le 20 ] || return 1
    msg="$(git -C "$r" log -1 --format=%B | grep -v '^Co-authored-by: Codex ')"
    set -- ${stop#git }
    if grep -qF 'adding `--reset-author` where' "$tmp/said" && grep -qxF "$(git -C "$r" log -1 --format=%s)" "$tmp/authored"; then set -- "$@" --reset-author; fi
    git -C "$r" "$@" -q -m "$msg" 2>/dev/null || git -C "$r" "$@" -q || return 1
    GIT_EDITOR=true git -C "$r" rebase --continue || return 1
  done
}
# An AI-authored commit, someone else's work, then main merged in (their
# work too, the merge edited by hand), then one more of theirs with an AI
# trailer: the advice, followed, stops at the two named commits alone. No one
# else's commit is re-authored, main's stays as it is (never <oldest>^, which
# flattens the merge and replays it), and the check it ends with finds the
# edit the merge made again lost, and nothing of what the branch has gained
# since it was refused.
r="$tmp/reauthor"
git clone -q "$origin" "$r" 2>/dev/null
git -C "$r" switch -q -c wip/reauthor origin/main
by_other() { GIT_AUTHOR_NAME="Other Person" GIT_AUTHOR_EMAIL=other@example.com "$@"; }
echo one >"$r/one.txt" && git -C "$r" add one.txt
GIT_AUTHOR_NAME="Claude Opus 5.5" GIT_AUTHOR_EMAIL=noreply@anthropic.com git -C "$r" commit -qm "feat: one"
echo mid >"$r/mid.txt" && git -C "$r" add mid.txt && by_other git -C "$r" commit -qm "feat: mid"
other="$tmp/other"
git clone -q "$origin" "$other" 2>/dev/null
echo theirs >"$other/theirs.txt" && git -C "$other" add theirs.txt
by_other git -C "$other" commit -qm "main: someone else's work"
git -C "$other" push -q origin HEAD:main
git -C "$r" fetch -q origin
main1="$(git -C "$r" rev-parse origin/main)"
git -C "$r" merge -q --no-ff --no-commit origin/main >/dev/null 2>&1
echo "by hand" >"$r/hand.txt" && git -C "$r" add hand.txt && git -C "$r" commit -qm "merge main"
echo two >"$r/two.txt" && git -C "$r" add two.txt && by_other git -C "$r" commit -qm "feat: two

Co-authored-by: Codex <codex@openai.com>"
exits "a branch with an AI author under a merged main is refused" 2 bash -c "cd '$r' && bash '$push'"
says "  ... the merge is kept, from the main it merged" "$tmp/err" "\`git rebase -i --rebase-merges $(git -C "$r" rev-parse origin/main | cut -c1-12)\` and mark"
says "  ... the author reset only where an AI's is named" "$tmp/err" "run \`git commit --amend\` (adding \`--reset-author\` where an AI author is named), deleting its AI trailer lines"
pre=refs/worktree/pre-rebase
says "  ... the head from before the rebase kept" "$tmp/err" "2. keep the branch's head from before the rebase: \`git update-ref $pre HEAD\`"
says "  ... then the files checked against it" "$tmp/err" "5. before you push, check that \`git diff $pre HEAD\` is empty"
says "  ... and how to put them back" "$tmp/err" "\`git restore --source=$pre --staged --worktree :/\` and commit that"
cp "$tmp/err" "$tmp/said"
echo later >"$r/later.txt" && echo "fixed since" >"$r/two.txt" && git -C "$r" add later.txt two.txt && git -C "$r" commit -qm "feat: later"
old="$(git -C "$r" rev-parse HEAD)"
exits "  ... the advice, followed, runs" 0 advised "$r"
same "  ... one stop for each named commit" "$stops" 2
same "  ... only the AI's commit is re-authored" \
  "$(git -C "$r" log --no-merges --topo-order --format='%s|%an' "$main1..HEAD" | sort | tr '\n' ' ')" "feat: later|Tester feat: mid|Other Person feat: one|Tester feat: two|Other Person "
exits "  ... main's own commit is still in it" 0 git -C "$r" merge-base --is-ancestor "$main1" HEAD
same "  ... the check finds what the merge made again lost" "$(git -C "$r" diff --name-status "$pre" HEAD)" "$(printf 'D\thand.txt')"
exits "  ... it is put back as told" 0 git -C "$r" restore "--source=$pre" --staged --worktree :/
git -C "$r" commit -qm "keep the merge's edit"
same "  ... and the check is empty" "$(git -C "$r" diff "$old" HEAD)" ""
exits "  ... and the push goes through" 0 bash -c "cd '$r' && bash '$push'"
# Refused with no merge in it, then main merged in (edited by hand) before
# the advice is followed: main's commit stays itself, and the edit is found.
git -C "$r" switch -q -c wip/since origin/main
echo since >"$r/since.txt" && git -C "$r" add since.txt
GIT_AUTHOR_NAME="Claude Opus 5.5" GIT_AUTHOR_EMAIL=noreply@anthropic.com git -C "$r" commit -qm "feat: since"
echo top >"$r/top.txt" && git -C "$r" add top.txt && by_other git -C "$r" commit -qm "feat: top"
exits "an AI author on a branch with no merge in it is refused" 2 bash -c "cd '$r' && bash '$push'"
cp "$tmp/err" "$tmp/said"
# With no merge since either, it comes to what a plain rebase makes of it.
straight="$(git -C "$r" rev-parse HEAD)"
export GIT_COMMITTER_DATE="2026-01-02T03:04:05Z" GIT_AUTHOR_DATE="2026-01-02T03:04:05Z"
exits "  ... the advice, followed on it as it is, runs" 0 advised "$r"
kept="$(git -C "$r" rev-parse HEAD)"
git -C "$r" reset -q --hard "$straight"
sed 's/ --rebase-merges / /' "$tmp/said" >"$tmp/plain" && cp "$tmp/said" "$tmp/whole" && cp "$tmp/plain" "$tmp/said"
exits "  ... and without --rebase-merges" 0 advised "$r"
same "  ... to the same commits" "$(git -C "$r" rev-parse HEAD)" "$kept"
unset GIT_COMMITTER_DATE GIT_AUTHOR_DATE
cp "$tmp/whole" "$tmp/said"
git -C "$r" reset -q --hard "$straight"
echo more >"$other/more.txt" && git -C "$other" add more.txt
by_other git -C "$other" commit -qm "main: more of theirs"
git -C "$other" push -q origin HEAD:main
git -C "$r" fetch -q origin
main2="$(git -C "$r" rev-parse origin/main)"
git -C "$r" merge -q --no-ff --no-commit origin/main >/dev/null 2>&1
echo "by hand" >"$r/hand2.txt" && git -C "$r" add hand2.txt && git -C "$r" commit -qm "merge main"
exits "  ... and with main merged in since" 0 advised "$r"
same "  ... one stop, at the named commit" "$stops" 1
exits "  ... main's own commit is still in it" 0 git -C "$r" merge-base --is-ancestor "$main2" HEAD
same "  ... with no copy of it" "$(git -C "$r" log --no-merges --topo-order --format='%s|%an' "$main2..HEAD" | tr '\n' ' ')" "feat: top|Other Person feat: since|Tester "
same "  ... and the check finds the merge's edit lost" "$(git -C "$r" diff --name-status "$pre" HEAD)" "$(printf 'D\thand2.txt')"
# On a history main never had, nothing is to be rewritten where it is.
git -C "$r" switch -q --orphan wip/afresh
echo afresh >"$r/afresh.txt" && git -C "$r" add afresh.txt
GIT_AUTHOR_NAME="Claude Opus 5.5" GIT_AUTHOR_EMAIL=noreply@anthropic.com git -C "$r" commit -qm "feat: afresh"
exits "an AI author on a branch that shares no commit with main is refused" 2 bash -c "cd '$r' && bash '$push'"
says "  ... to be replayed onto it" "$tmp/err" "the branch shares no commit with origin/main, so do not rewrite it where it is: replay your own changes alone onto it (\`git rebase --onto origin/main <old-base>\`"
says_not "  ... never rewritten from its root" "$tmp/err" "git rebase -i"
says_not "  ... nor told first to rewrite its commits" "$tmp/err" "rewrite the named commits"
git -C "$r" switch -q wip/reauthor
# Once wip/<slug> is up, a rewrite needs the lease: said as one the script
# takes (from wip/<slug> itself), never one it refuses (elsewhere).
GIT_AUTHOR_NAME="Claude Opus 5.5" GIT_AUTHOR_EMAIL=noreply@anthropic.com git -C "$r" commit -q --amend --no-edit --reset-author
exits "an AI author after wip/<slug> is up is refused" 2 bash -c "cd '$r' && bash '$push'"
says "  ... from wip/<slug>: push again with the lease" "$tmp/err" "fix them, then push again with --force-with-lease"
git -C "$r" switch -q -c fix/reauthor
exits "  ... and from another branch" 2 bash -c "cd '$r' && bash '$push' reauthor"
says "  ... says to push from wip/<slug> itself" "$tmp/err" "push again from the branch wip/reauthor itself, with --force-with-lease (it is refused from fix/reauthor)"
git -C "$r" switch -q wip/reauthor

echo
echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
