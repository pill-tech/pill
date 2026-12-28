#!/usr/bin/env bash
# Whether deploy-app-pages.yml may publish $TAG: a published stable release,
# by its own manifest too, and the newest one, or an older one asked for by
# hand as a rollback. A prerelease, another channel's, or an older line's patch
# published after a newer release never replaces app.pill.link and
# secrets.pill.link.
#
# Asked twice: last thing in `verify`, so only such a release ever takes the
# publish job's concurrency group (and cancels who holds it), and first thing
# in `publish`, which may have waited since.
#
#   TAG=vX.Y.Z GITHUB_REPOSITORY=o/r GH_TOKEN=… [ROLLBACK=true] bash app-pages-newest.sh
set -euo pipefail
: "${TAG:?}" "${GITHUB_REPOSITORY:?}"
stop() { echo "::error::$1"; exit 1; }
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop "$TAG is not a stable release tag (vX.Y.Z)"
state="$(gh release view "$TAG" --repo "$GITHUB_REPOSITORY" --json isDraft,isPrerelease --jq '"\(.isDraft) \(.isPrerelease)"')" || stop "could not ask GitHub about the release $TAG"
read -r draft pre <<<"$state"
[ "$draft" = false ] || stop "$TAG is still a draft"
[ "$pre" = false ] || stop "$TAG is a prerelease: app.pill.link takes stable releases only"
got="$(mktemp -d)"
trap 'rm -rf "$got"' EXIT
gh release download "$TAG" --repo "$GITHUB_REPOSITORY" --pattern manifest.json --dir "$got" || stop "$TAG has no manifest.json"
channel="$(jq -r .channel "$got/manifest.json")"
version="$(jq -r .version "$got/manifest.json")"
[ "v$version" = "$TAG" ] || stop "the manifest is v$version, the release $TAG"
[ "$channel" = stable ] || stop "$TAG is on the $channel channel: app.pill.link takes stable releases only"
tags="$(gh release list --repo "$GITHUB_REPOSITORY" --exclude-drafts --exclude-pre-releases --limit 1000 --json tagName --jq '.[].tagName')" || stop "could not list the releases"
newest="$(grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' <<<"$tags" | sort -V | tail -n 1)" || stop "GitHub lists no stable release"
if [ "$newest" = "$TAG" ]; then
  echo "$TAG is the newest stable release"
elif [ "${GITHUB_EVENT_NAME:-}" = workflow_dispatch ] && [ "${ROLLBACK:-}" = true ]; then
  echo "::warning::$newest is newer; publishing $TAG as a rollback"
else
  stop "$newest is the newest stable release, not $TAG: nothing published (a rollback is -f rollback=true)"
fi
