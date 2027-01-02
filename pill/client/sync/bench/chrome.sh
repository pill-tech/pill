#!/bin/sh
# Fetches Chrome for Testing's headless shell, a pinned version checked against
# its pinned sha256, into a cache, and prints its path. For the build server
# only: the measurements run there, never on a developer's machine.
#
#   sh chrome.sh           chrome-headless-shell
#   sh chrome.sh --full    the full Chrome of the same version, for what the
#                          shell leaves out: the browser's own overscroll Back
#                          (client/app/tools/full-chrome-tests.mjs)
#
# To move the pin: take the Stable version from
# https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions.json,
# hash its two zips (curl -fsS <url below> | sha256sum) and set all three here.
# Or, for one run, PILL_CHROME_VERSION and PILL_CHROME_SHA256 (with --full,
# PILL_CHROME_FULL_SHA256): both, or the pin is used.
# On a run of the pin, every other version in the cache not used in 30 minutes
# is pruned, so a warm base keeps one Chrome; a one-run version prunes none.
# The cache (PILL_CHROME_CACHE) is chrome.sh's alone: put nothing else in it.
# Pruning is best-effort: what cannot be removed is left, never a failure.
set -eu

pin_version=159.0.8154.112
pin_sha256=698e182d4e1144476a76e1453057a7cd8b4a5532270ff8813942df620b02a802
pin_full_sha256=6b10f4a9d82f26bff4c2ad4884f3ff955245de7cd8c9ec0745eee485fdd2f4eb

# name: the zip and its folder, less `-linux64`. exe: the program in it. tag: its place in the cache, after the version.
case "$#:${1:-}" in
  0:) name=chrome-headless-shell exe=chrome-headless-shell tag="" sha_var=PILL_CHROME_SHA256 sha256="${PILL_CHROME_SHA256:-}" ;;
  1:--full) name=chrome exe=chrome tag=-full sha_var=PILL_CHROME_FULL_SHA256 sha256="${PILL_CHROME_FULL_SHA256:-}" pin_sha256=$pin_full_sha256 ;;
  *) echo "usage: chrome.sh [--full]" >&2; exit 2 ;;
esac

# ~/.local/share, not ~/.cache: a kept boat.dev sandbox's stop/resume snapshot drops ~/.cache, so Chrome would be fetched again.
cache="${PILL_CHROME_CACHE:-$HOME/.local/share/pill-chrome}"
version="${PILL_CHROME_VERSION:-}"
if [ -z "$version" ] || [ -z "$sha256" ]; then
  [ -z "$version$sha256" ] || echo "chrome.sh: PILL_CHROME_VERSION and $sha_var go together; using the pin ($pin_version)" >&2
  version=$pin_version sha256=$pin_sha256
fi
# A run of the pin is the pin's version and hash, however they came (an override equal to the pin is one too).
pinned=0
if [ "$version" = "$pin_version" ] && [ "$sha256" = "$pin_sha256" ]; then pinned=1; fi
case "$version" in *[!0-9.]* | "" | .* | *.) echo "chrome.sh: not a Chrome for Testing version: $version" >&2; exit 2 ;; esac
mkdir -p "$cache"
dir="$cache/$version$tag"
bin="$dir/$name-linux64/$exe"
if [ ! -x "$bin" ]; then
  zip="$cache/headless-$version$tag.$$.zip"
  part="$cache/.$version$tag.$$.part"
  trap 'rm -rf "$zip" "$part"' EXIT
  # --retry alone passes over a connection cut mid-download. What lands is checked against the pin.
  curl -fsS --retry 3 --retry-all-errors -o "$zip" "https://storage.googleapis.com/chrome-for-testing-public/$version/linux64/$name-linux64.zip"
  got=$(python3 -I -c 'import hashlib,sys; h=hashlib.sha256(); f=open(sys.argv[1],"rb"); [h.update(b) for b in iter(lambda: f.read(1<<20), b"")]; print(h.hexdigest())' "$zip")
  if [ "$got" != "$sha256" ]; then
    echo "chrome.sh: $name $version is not the pinned build: sha256 $got, want $sha256" >&2
    exit 1
  fi
  # Unpacked beside the cache and moved in whole, so a run cut short (or one alongside) never leaves half a Chrome.
  python3 -I -c 'import sys,zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$zip" "$part"
  # zipfile keeps no modes. The full Chrome starts its crash handler too.
  for x in "$exe" chrome_crashpad_handler; do
    [ ! -f "$part/$name-linux64/$x" ] || chmod +x "$part/$name-linux64/$x"
  done
  if [ -x "$bin" ]; then
    # A run alongside put the same version in first: its Chrome (perhaps running) is kept, ours dropped.
    rm -rf "$part"
  else
    rm -rf "$dir"
    mv "$part" "$dir"
    # $dir put back by a run alongside between the two: ours went inside it, and is dropped (theirs is whole).
    if [ -e "$dir/${part##*/}" ]; then rm -rf "$dir/${part##*/}" || :; fi
  fi
  [ -x "$bin" ] || { echo "chrome.sh: $name $version did not land in $dir" >&2; exit 1; }
fi
# Its use marked, so a run of the pin alongside never takes it for an old version.
touch "$dir" 2>/dev/null || :
# Untouched in the last 30 minutes (a version in use, a download in flight, is younger).
stale() { [ -z "$(find "$1" -maxdepth 0 -mmin -30 2>/dev/null)" ]; }
# Zips and parts a cut-short run left go; on a run of the pin, so does every other version (the shell and the full
# Chrome of this one both stay). Each best-effort.
for old in "$cache"/* "$cache"/.[0-9]*.part; do
  [ -e "$old" ] || continue
  case "${old##*/}" in
    "$version" | "$version-full") ;;
    [0-9]*.[0-9]*.[0-9]*.[0-9]*) if [ "$pinned" = 1 ] && stale "$old"; then rm -rf "$old" || :; fi ;;
    headless-*.zip | .[0-9]*.part) if stale "$old"; then rm -rf "$old" || :; fi ;;
  esac
done
# The libraries it needs that a bare system may lack.
missing=$(ldd "$bin" | awk '/not found/ {print $1}')
if [ -n "$missing" ]; then
  echo "missing libraries: $missing" >&2
  sudo -n apt-get update -qq >&2 &&
    sudo -n DEBIAN_FRONTEND=noninteractive apt-get install -y -qq libnss3 libnspr4 libatk1.0-0t64 libatk-bridge2.0-0t64 \
      libcups2t64 libxkbcommon0 libxcomposite1 libxdamage1 libxrandr2 libgbm1 libpango-1.0-0 libcairo2 \
      libasound2t64 libxfixes3 libdrm2 libdbus-1-3 libexpat1 libx11-6 libxcb1 libxext6 >&2
fi
echo "$bin"
