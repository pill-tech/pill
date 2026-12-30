#!/usr/bin/env bash
# Builds Pill.apk (dogfood) or Pill.aab (Google Play): the bundled web client, synced into the Android app, built with
# Gradle and copied to pill/mobile/build/android/. Needs Node 22.4+, a JDK (21) and the Android SDK (ANDROID_HOME or
# local.properties).
#
#   scripts/build-android.sh                     a debug APK (debug-signed)
#   PILL_ANDROID_KEYSTORE=/path/release.jks \
#   PILL_ANDROID_KEYSTORE_PASSWORD=... \
#   PILL_ANDROID_KEYSTORE_ALIAS=pill \
#   scripts/build-android.sh                     a signed release APK (R8-minified)
#   scripts/build-android.sh --bundle            a release App Bundle, Pill.aab (R8-minified): signed
#   PILL_ANDROID_FORMAT=aab \                    with the keystore above when it is set, unsigned otherwise (a smoke
#   scripts/build-android.sh                     test only: Play refuses an unsigned upload)
#   scripts/build-android.sh --release           a release APK even with no keystore (then unsigned: not installable)
#
# --flavor foss (or PILL_ANDROID_FLAVOR=foss) builds Pill with no Firebase or Google Play services code, for F-Droid and
# stores without them, as Pill-foss.apk or Pill-foss.aab, checked by scripts/check-foss-apk.sh. The default, play, is
# the build with push that Google Play and dogfood installs take.
#
# --ota-channel redpill (or PILL_OTA_CHANNEL=redpill) builds a dogfood APK whose in-app UI updates come from the redpill
# channel, trusting that channel's root alone. For play APKs only: an App Bundle and foss refuse it. The default, stable,
# is what every store build takes; foss has no in-app updates at all. A play build ends with scripts/check-ota-channel.sh on
# its output, and scripts/check-play-notices.sh, for the notices inside Google's libraries. One that ships (redpill, an App Bundle, or signed) refuses a web build that does not say its version
# (PILL_APP_VERSION), which could never take an update; a local one only warns.
#
# --tag mobile-v1.2.0 (or PILL_ANDROID_VERSION_TAG) takes the version name and code from a release tag, and --tag HEAD
# from the tag on this commit: scripts/android-version.sh. PILL_ANDROID_VERSION_NAME and PILL_ANDROID_VERSION_CODE each
# win over it. No tag is read unless asked: the version is then 1.0 (1), unless those variables say otherwise. A play
# build that ships (redpill, an App Bundle, or signed) is ota-compat.json's current_native_version instead, with that
# version's code, and refuses any other; and it stops unless native-shells.json has that version with the bridge this
# checkout builds (pill/scripts/check-mobile-ota-compat.mjs --ships). On stable it also refuses a version name given with
# neither a code nor a tag, whose code would be 1, below every app that is out. A build with --ota-channel redpill has the minutes
# since 1970 for its code, whatever its version or tag: a rebuild is then always newer than the last, and newer than any
# code a tag before v3.0.0 gives. It refuses a PILL_ANDROID_VERSION_CODE of 1 or less. A local play build is any version,
# and warns below min_native_version: it would take no in-app update.
#
# Every build starts with the brand icon gate (pill/scripts/check-brand-icons.mjs), over the whole repository: an icon or a
# mark that is not as its master stops it, and nothing skips that.
#
# Every build ends with scripts/check-elf-alignment.sh on its output: each 64-bit native library must be aligned for
# 16 KB pages (Play's requirement from Android 15), or the build fails. PILL_ANDROID_SKIP_ELF_CHECK=1 skips it.
#
# The native shell speaks Chinese too, as the app does; PILL_I18N_CHINESE=0 builds it in English alone.
#
# The signing config reads these environment variables only (optional: PILL_ANDROID_KEYSTORE_KEY_PASSWORD when the key's
# password differs from the store's); no keystore or password is ever written to the repo. FCM stays off unless
# android/app/google-services.json is present, which is never committed either.
set -euo pipefail

MOBILE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ANDROID="$MOBILE/android"
DIST="$MOBILE/../client/app/dist"
OUT="$MOBILE/build/android"

fail() {
  echo "build-android: $*" >&2
  exit 1
}

format="${PILL_ANDROID_FORMAT:-apk}"
flavor="${PILL_ANDROID_FLAVOR:-play}"
tag="${PILL_ANDROID_VERSION_TAG:-}"
ota_channel="${PILL_OTA_CHANNEL:-stable}"
release=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --bundle | --aab) format=aab ;;
    --apk) format=apk ;;
    --release) release=1 ;;
    --flavor | --tag | --ota-channel)
      [[ -n "${2:-}" ]] || fail "$1 needs a value"
      case "$1" in
        --tag) tag="$2" ;;
        --flavor) flavor="$2" ;;
        --ota-channel) ota_channel="$2" ;;
      esac
      shift
      ;;
    *) fail "unknown argument: $1 (use --bundle for an App Bundle)" ;;
  esac
  shift
done
[[ "$format" == apk || "$format" == aab ]] || fail "PILL_ANDROID_FORMAT must be apk or aab, not $format"
case "$flavor" in
  play) task=Play name=Pill ;;
  foss) task=Foss name=Pill-foss ;;
  *) fail "the flavor must be play or foss, not $flavor" ;;
esac
[[ "$ota_channel" == stable || "$ota_channel" == redpill ]] || fail "the update channel must be stable or redpill, not $ota_channel"
if [[ "$ota_channel" == redpill ]]; then
  [[ "$format" == apk ]] || fail "--ota-channel redpill is for dogfood APKs: an App Bundle goes to Google Play, which takes stable alone"
  [[ "$flavor" == play ]] || fail "--ota-channel redpill does not go with foss, which has no in-app updates"
fi
export PILL_OTA_CHANNEL="$ota_channel"
export PILL_I18N_CHINESE="${PILL_I18N_CHINESE:-1}"

command -v npm >/dev/null || fail "npm not found: install Node 22.4 or newer"
command -v node >/dev/null || fail "node not found: install Node 22.4 or newer"
command -v java >/dev/null || fail "java not found: install a JDK (21)"
[[ -f "$DIST/index.html" ]] || fail "no web build at $DIST: run \`npm ci && npm run build\` in pill/client/app first"
[[ -d "$MOBILE/node_modules/@capacitor/android" ]] || fail "Capacitor is not installed: run \`npm ci\` in pill/mobile first"

# shellcheck source=pill/mobile/scripts/native-version.sh
source "$MOBILE/scripts/native-version.sh"
oldest="$(compat_version min_native_version)" && newest="$(compat_version current_native_version)" ||
  fail "$MOBILE/ota-compat.json does not say min_native_version and current_native_version"

signed=0
if [[ -n "${PILL_ANDROID_KEYSTORE:-}" || -n "${PILL_ANDROID_KEYSTORE_PASSWORD:-}" || -n "${PILL_ANDROID_KEYSTORE_ALIAS:-}" ]]; then
  [[ -n "${PILL_ANDROID_KEYSTORE:-}" && -n "${PILL_ANDROID_KEYSTORE_PASSWORD:-}" && -n "${PILL_ANDROID_KEYSTORE_ALIAS:-}" ]] ||
    fail "a release build needs PILL_ANDROID_KEYSTORE, PILL_ANDROID_KEYSTORE_PASSWORD and PILL_ANDROID_KEYSTORE_ALIAS together"
  [[ -f "$PILL_ANDROID_KEYSTORE" ]] || fail "no keystore at $PILL_ANDROID_KEYSTORE"
  release=1 signed=1
fi

# What goes to phones and takes in-app updates is of the one version whose bridge is written down.
ships=0
[[ "$flavor" != play || ("$ota_channel" == stable && "$format" == apk && "$signed" == 0) ]] || ships=1
asked="$tag"
[[ "$ships" == 0 || -n "$tag" || -n "${PILL_ANDROID_VERSION_NAME:-}" ]] || tag="v$newest"
if [[ "$ota_channel" == redpill ]]; then
  # Not the tag's: every build of one version would have it. Android installs no lower code over a higher.
  export PILL_ANDROID_VERSION_CODE="${PILL_ANDROID_VERSION_CODE:-$(($(date +%s) / 60))}"
  [[ "$PILL_ANDROID_VERSION_CODE" =~ ^[0-9]{1,10}$ ]] && ((10#$PILL_ANDROID_VERSION_CODE > 1)) ||
    fail "--ota-channel redpill needs a version code above the last one's, not $PILL_ANDROID_VERSION_CODE: leave PILL_ANDROID_VERSION_CODE unset for the time"
fi

if [[ -n "$tag" ]]; then
  version="$("$MOBILE/scripts/android-version.sh" "$tag")" || exit 1
  from=", from $tag"
  while IFS='=' read -r key value; do
    if [[ -n "${!key:-}" ]]; then from=""; else export "$key=$value"; fi
  done <<<"$version"
  [[ "$ota_channel" != redpill && -n "$asked" ]] || from=""
  echo "==> Version $PILL_ANDROID_VERSION_NAME ($PILL_ANDROID_VERSION_CODE)$from"
elif [[ "$ota_channel" == redpill ]]; then
  echo "==> Version $PILL_ANDROID_VERSION_NAME ($PILL_ANDROID_VERSION_CODE)"
fi

if [[ "$ships" == 1 ]]; then
  [[ "$PILL_ANDROID_VERSION_NAME" == "$newest" ]] || fail "$(not_current "$PILL_ANDROID_VERSION_NAME" "$newest" "PILL_ANDROID_VERSION_NAME and --tag")"
  # Only redpill has a code of its own by now: Gradle's would be 1, which no store or phone takes over the app it has.
  [[ -n "${PILL_ANDROID_VERSION_CODE:-}" ]] ||
    fail "PILL_ANDROID_VERSION_NAME says $PILL_ANDROID_VERSION_NAME and nothing says its version code, which would be 1: leave PILL_ANDROID_VERSION_NAME unset for $newest and its own code, or give --tag or PILL_ANDROID_VERSION_CODE"
elif [[ "$flavor" == play ]] && version_below "${PILL_ANDROID_VERSION_NAME:-1.0}" "$oldest"; then
  echo "build-android: warning: version ${PILL_ANDROID_VERSION_NAME:-1.0} is below $oldest, the oldest app an in-app UI update is offered to (ota-compat.json), so this app would take none: set PILL_ANDROID_VERSION_NAME, or --tag" >&2
fi

# An in-app update is a UI newer than the app's own, so the app's own has to say its version (pill/client/app/vite.config.ts).
if [[ "$flavor" == play ]] && ! grep -Eq '"app_version":"v?[0-9]+\.[0-9]+\.[0-9]+' "$DIST/pill-build.json" 2>/dev/null; then
  unversioned="the web build does not say its version, so this app would take no in-app UI update: build pill/client/app with PILL_APP_VERSION set"
  [[ "$ships" == 0 ]] || fail "$unversioned"
  echo "build-android: warning: $unversioned" >&2
fi

echo "==> Checking the brand icons"
node "$MOBILE/../scripts/check-brand-icons.mjs" || fail "the brand icon gate failed (above): repair it first; no build ships around it"

if [[ "$ships" == 1 ]]; then
  echo "==> Checking that the bridge of app $newest is written down"
  bridge_written_down "$newest" || fail "$(no_bridge "$newest")"
fi

echo "==> Syncing the web build into the Android app"
(cd "$MOBILE" && npm run sync:android)

mkdir -p "$OUT"
if [[ "$format" == aab ]]; then
  if [[ "$signed" == 1 ]]; then
    echo "==> Building a signed release App Bundle ($flavor)"
  else
    echo "==> Building an UNSIGNED release App Bundle ($flavor; no PILL_ANDROID_KEYSTORE: a smoke test, not uploadable to Play)"
  fi
  (cd "$ANDROID" && ./gradlew --no-daemon "bundle${task}Release")
  BUILT="$ANDROID/app/build/outputs/bundle/${flavor}Release/app-$flavor-release.aab"
  TARGET="$OUT/$name.aab"
elif [[ "$release" == 1 ]]; then
  if [[ "$signed" == 1 ]]; then
    echo "==> Building a signed release APK ($flavor)"
    unsigned=""
  else
    echo "==> Building an UNSIGNED release APK ($flavor; no PILL_ANDROID_KEYSTORE: not installable until it is signed)"
    unsigned="-unsigned"
  fi
  (cd "$ANDROID" && ./gradlew --no-daemon "assemble${task}Release")
  BUILT="$ANDROID/app/build/outputs/apk/$flavor/release/app-$flavor-release$unsigned.apk"
  TARGET="$OUT/$name.apk"
else
  echo "==> Building a debug APK ($flavor)"
  (cd "$ANDROID" && ./gradlew --no-daemon "assemble${task}Debug")
  BUILT="$ANDROID/app/build/outputs/apk/$flavor/debug/app-$flavor-debug.apk"
  TARGET="$OUT/$name.apk"
fi

[[ -f "$BUILT" ]] || fail "Gradle finished but $BUILT is missing"
cp "$BUILT" "$TARGET"

if [[ "$flavor" == foss ]]; then
  echo "==> Checking for Google code, an updater and build metadata"
  "$MOBILE/scripts/check-foss-apk.sh" "$TARGET" || fail "$TARGET is not fit for a foss store"
else
  echo "==> Checking the channel of its in-app updates"
  "$MOBILE/scripts/check-ota-channel.sh" "$TARGET" "$ota_channel" || fail "$TARGET does not take in-app updates from $ota_channel"
  echo "==> Checking for the notices of Google's libraries"
  "$MOBILE/scripts/check-play-notices.sh" "$TARGET" || fail "$TARGET lacks notices it must carry"
fi

if [[ "${PILL_ANDROID_SKIP_ELF_CHECK:-0}" != 1 ]]; then
  echo "==> Checking 16 KB page alignment of native libraries"
  "$MOBILE/scripts/check-elf-alignment.sh" "$TARGET" || fail "native libraries in $TARGET are not 16 KB aligned"
fi
echo "==> $TARGET"
