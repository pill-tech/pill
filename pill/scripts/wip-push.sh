#!/usr/bin/env bash
# Pushes the current commit to origin's wip/<slug>, the only branches a
# workhorse or reviewer thread pushes to. A Boat job, a Home Sandbox thread or
# a reviewer then fetches that one commit with wip-fetch.sh in about a second,
# instead of a tar pack of the worktree sent over the Mac's pill-node link.
# main is the merge train's alone.
#
#   pill/scripts/wip-push.sh [options] [<slug> | wip/<slug>]
#
# With no name, the current branch must be wip/<slug>. With one, HEAD (a
# branch of another name, or a detached HEAD) goes to wip/<slug>.
#
#   --force-with-lease   Replace a wip/<slug> this checkout pushed before (an
#                        amend, a rebase). Only from the branch wip/<slug>
#                        itself, and only over the commit last seen there
#                        (refs/remotes/<remote>/wip/<slug>, never fetched
#                        here first) when the local branch once held it (its
#                        reflog): worktrees share remote-tracking refs, so a
#                        sibling worktree's fetch of someone else's newer
#                        push is refused, not overwritten. A branch the
#                        remote has but this checkout never saw is refused.
#   --allow-untracked    Push with untracked files in the worktree (a new
#                        file you forgot to add is the usual reason for one,
#                        so it is refused by default).
#   --remote <name>      Default origin.
#   --base <ref>         What the branch is checked against for AI trailers,
#                        authors and committers: its commits not on <ref>.
#                        Default <remote>/main, fetched first.
#   --no-fetch           Do not fetch <base> first (offline tests).
#   --dry-run            Every check, then `git push --dry-run`.
#
# Refused, with nothing pushed (exit 2): a target that reads as a protected
# branch, a release or a tag (main, master, head, trunk, develop, gh-pages,
# bare release, a versioned release[-._][0-9]* or release[-._]v[0-9]*,
# v[0-9]*: see wip-common.sh's wip_slug; release-notes and the like are
# ordinary slugs); a current branch of main, master, trunk or release*
# (release, release/*, release-*, release.*, release_*); --force, -f or a
# +refspec; uncommitted changes to tracked files; untracked files (unless
# --allow-untracked); any commit on the branch, not on <base>, carrying an
# AI commit trailer (Co-authored-by: Claude ..., "Generated with ...") or
# an AI author or committer ("Claude (workhorse) <noreply@anthropic.com>").
# Tags are never pushed. A push the remote refuses (not a fast-forward
# without --force-with-lease, a stale lease) exits with git's code.
#
# On success the last line on stdout is `wip/<slug> <sha>`, for a handoff:
#   pill/scripts/wip-fetch.sh <slug> <sha>
# Runs under macOS's /bin/bash 3.2 too.
set -euo pipefail
# shellcheck disable=SC2034 # read by wip-common.sh
wip_prog=wip-push
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=wip-common.sh
. "$here/wip-common.sh"

remote=origin base="" fetch=1 dry=0 lease=0 untracked=0 name=""
while [ $# -gt 0 ]; do
  case "$1" in
    --force-with-lease) lease=1 ;;
    --force-with-lease=* | --force-if-includes*) wip_die "$1: say --force-with-lease alone; the lease is the commit this checkout last saw" ;;
    --force | -f | --mirror | --all | --tags | --delete | -d | --prune)
      wip_die "$1 is refused: only a fast-forward, or --force-with-lease on your own wip/<slug>" ;;
    --allow-untracked) untracked=1 ;;
    --remote) [ $# -ge 2 ] || wip_die "--remote needs a name"; remote="$2"; shift ;;
    --base) [ $# -ge 2 ] || wip_die "--base needs a ref"; base="$2"; shift ;;
    --no-fetch) fetch=0 ;;
    --dry-run | -n) dry=1 ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    +*) wip_die "$1: a +refspec is a force push, refused" ;;
    -*) wip_die "unknown option $1" ;;
    *) [ -z "$name" ] || wip_die "one branch name at most ($name, $1)"; name="$1" ;;
  esac
  shift
done

top="$(git rev-parse --show-toplevel 2>/dev/null)" || wip_die "not in a git checkout"
git remote get-url "$remote" >/dev/null 2>&1 || wip_die "no remote '$remote'"
head="$(git rev-parse --verify --quiet "HEAD^{commit}")" || wip_die "HEAD names no commit"
current="$(git symbolic-ref --quiet --short HEAD || true)"

case "$current" in
  main | master | trunk | release | release/* | release-* | release.* | release_*)
    wip_die "on $current: wip-push never pushes from main, master or a release branch; make a branch (git switch -c wip/<slug>)" ;;
esac
if [ -z "$name" ]; then
  case "$current" in
    wip/*) ;;
    "") wip_die "detached HEAD: name the target (wip-push.sh <slug>)" ;;
    *) wip_die "on $current, not a wip/<slug> branch: name the target (wip-push.sh <slug>)" ;;
  esac
  name="$current"
fi
slug="$(wip_slug "$name")" || exit 2
target="refs/heads/wip/$slug"
if [ "$lease" = 1 ] && [ "$current" != "wip/$slug" ]; then
  wip_die "--force-with-lease only from the branch wip/$slug itself (on ${current:-a detached HEAD}): a wip branch is replaced only by the checkout that owns it"
fi

# A clean worktree: what is pushed is what was tested.
if ! git diff --quiet || ! git diff --cached --quiet; then
  wip_die "uncommitted changes to tracked files; commit or stash them first: $(git status --porcelain --untracked-files=no | wip_first5)"
fi
if [ "$untracked" = 0 ]; then
  # From the top: from a subfolder, ls-files lists only that folder's.
  u="$(git -C "$top" ls-files --others --exclude-standard --directory --no-empty-directory | wip_first5)"
  [ -z "$u" ] || wip_die "untracked files (add them, ignore them, or --allow-untracked): $u"
fi

# No AI commit trailers, authors or committers on the commits that are the
# branch's own.
if [ -z "$base" ]; then
  base="refs/remotes/$remote/main"
  if [ "$fetch" = 1 ]; then
    git fetch --quiet --no-tags "$remote" "+refs/heads/main:$base" || wip_die "fetching $remote main failed (--no-fetch to check against what is here)"
  fi
fi
git rev-parse --verify --quiet "$base^{commit}" >/dev/null || wip_die "base $base names no commit (fetch it, or --base <ref>)"
# Both checks first, so one run names every problem.
trailers="$(wip_ai_trailers "$base..$head")"
identities="$(wip_ai_identities "$base..$head")"
if [ -n "$trailers" ]; then
  wip_say "AI commit trailers on the branch:"
  printf '%s\n' "$trailers" | sed 's/^/  /' >&2
fi
if [ -n "$identities" ]; then
  wip_say "AI authors or committers on the branch:"
  printf '%s\n' "$identities" | sed 's/^/  /' >&2
fi
if [ -n "$trailers$identities" ]; then
  case "$base" in
    refs/remotes/*) onto="${base#refs/remotes/}" ;;
    *) onto="$base" ;;
  esac
  advice="$(wip_rewrite_advice "$base" "$onto" "$head" "$trailers" "$identities")" || wip_die "nothing was pushed, and git failed on where the branch left $onto"
  wip_say "to fix, rewrite the named commits alone, in one pass:"
  printf '%s\n' "$advice" | sed 's/^/  /' >&2
  again="push again"
  # A lease only from wip/<slug> itself (the check above refuses it elsewhere).
  if git rev-parse --verify --quiet "refs/remotes/$remote/wip/$slug" >/dev/null; then
    if [ "$current" = "wip/$slug" ]; then
      again="push again with --force-with-lease"
    else
      again="push again from the branch wip/$slug itself, with --force-with-lease (it is refused from ${current:-a detached HEAD})"
    fi
  fi
  wip_say "nothing was pushed; fix them, then $again"
  exit 2
fi
count="$(git rev-list --count "$base..$head")"

# The push: one explicit refspec, no tags, no force but the pinned lease.
args=(push --porcelain --no-follow-tags)
[ "$dry" = 1 ] && args+=(--dry-run)
if [ "$lease" = 1 ]; then
  seen="$(git rev-parse --verify --quiet "refs/remotes/$remote/wip/$slug" || true)"
  # Worktrees share refs/remotes, so a sibling's fetch may have moved it to
  # a commit someone else pushed: lease only over one this branch held.
  if [ -n "$seen" ]; then
    held=0
    for h in $(git reflog show --format=%H "refs/heads/wip/$slug" -- 2>/dev/null); do
      if git merge-base --is-ancestor "$seen" "$h" 2>/dev/null; then held=1; break; fi
    done
    [ "$held" = 1 ] || wip_die "--force-with-lease refused: $remote's wip/$slug was last seen at $(git rev-parse --short "$seen"), which this branch never held (another thread's push, fetched by a worktree beside this one?); fetch and integrate it first"
  fi
  # An empty lease: the branch must not exist there yet.
  args+=("--force-with-lease=$target:$seen")
  wip_say "lease: $target at ${seen:-nothing (must not exist)}"
fi
args+=("$remote" "$head:$target")

wip_say "pushing $(git rev-parse --short "$head") ($count commit(s) past $base) to $remote $target"
set +e
git "${args[@]}" >&2
code=$?
set -e
[ "$code" = 0 ] || { wip_say "the push was refused (exit $code); nothing changed on $remote"; exit "$code"; }

if [ "$dry" = 0 ]; then
  got="$(git ls-remote "$remote" "$target" | awk '{print $1}')"
  [ "$got" = "$head" ] || wip_die "after the push $remote $target is '${got:-gone}', not $head"
  if [ "$current" = "wip/$slug" ] && git rev-parse --verify --quiet "refs/remotes/$remote/wip/$slug" >/dev/null; then
    git branch --quiet --set-upstream-to="$remote/wip/$slug" 2>/dev/null || true
  fi
fi
wip_say "fetch it with: pill/scripts/wip-fetch.sh $slug $head"
echo "wip/$slug $head"
