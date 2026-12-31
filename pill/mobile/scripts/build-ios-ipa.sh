#!/usr/bin/env bash
# Builds the iOS app: the bundled web client, synced into it, archived and exported to pill/mobile/build/ios/. Ad hoc
# for dogfood devices by default (Pill.ipa), or for App Store Connect (Pill-AppStore.ipa). macOS with Xcode, XcodeGen
# and Node only.
#
#   PILL_IOS_TEAM_ID=ABCDE12345 scripts/build-ios-ipa.sh                       ad hoc
#   PILL_IOS_TEAM_ID=ABCDE12345 scripts/build-ios-ipa.sh --app-store           App Store Connect, written to disk
#   PILL_IOS_TEAM_ID=ABCDE12345 PILL_IOS_BUILD_NUMBER=42 scripts/build-ios-ipa.sh --app-store --upload
#                                                                              sent to App Store Connect, no .ipa kept
#   PILL_IOS_TEAM_ID=ABCDE12345 scripts/build-ios-ipa.sh --ota-channel redpill ad hoc, its in-app UI updates from redpill
#   scripts/build-ios-ipa.sh --verify-ipa <path>                               only checks an .ipa already built
#
# Every build starts with the brand icon gate (pill/scripts/check-brand-icons.mjs), over the whole repository: an icon or a
# mark that is not as its master stops it, and nothing skips that (--verify-ipa builds nothing, so it runs no gate).
#
# Every build stops unless the app and its three extensions are signed with the App Group (PILL_IOS_APP_GROUP): without
# it the widgets read nothing and the share and notification extensions lose their shared container. A wildcard
# provisioning profile cannot carry one. The archive is checked before it is exported or uploaded, and the exported
# .ipa, which the export signs again, before it reaches its place. --verify-ipa makes the same check of any .ipa, and
# needs no team, Xcode project or web build.
#
# In-app UI updates come from one release channel, whose root alone is in the app: stable, unless --ota-channel redpill
# makes a dogfood build, which App Store Connect builds refuse. Every build refuses a web build that does not say its
# version (PILL_APP_VERSION), which could never take an update. The archive and the .ipa are checked for it too, as --verify-ipa
# does: updates on, from releases.pill.dev, on the channel Info.plist names, with that channel's root and no other's.
#
# The .ipa's own version and build number are read from it and printed, as an install page's manifest.plist needs them.
#
# Signing is Xcode's automatic signing (`-allowProvisioningUpdates`) under the team in PILL_IOS_TEAM_ID, with the
# account already signed in to Xcode; this script holds no credentials. Optional overrides, as in ios/project.yml:
#   PILL_IOS_BUNDLE_ID   (default dev.pill.app)    PILL_IOS_APP_GROUP   (default group.dev.pill.app)
#
# Also optional:
#   PILL_IOS_EXPORT_METHOD=app-store-connect       the same as --app-store (default release-testing, ad hoc)
#   PILL_IOS_UPLOAD=1                              the same as --upload
#   PILL_IOS_OUT                                   where the .ipa goes (default build/ios/Pill.ipa, or
#                                                  build/ios/Pill-AppStore.ipa for App Store Connect)
#   PILL_IOS_MARKETING_VERSION, PILL_IOS_BUILD_NUMBER
#                                                  the version and build number. Every build here is signed and goes to
#                                                  phones, an ad hoc one too, so its version is current_native_version
#                                                  (ota-compat.json) and any other is refused; and it stops unless
#                                                  native-shells.json has that version with the bridge this checkout builds
#                                                  (check-mobile-ota-compat.mjs --ships).
#                                                  The build number is ios/project.yml's unless given;
#                                                  --upload needs one, a new one each time. --ota-channel
#                                                  redpill's defaults to the time in UTC (YYYYMMDDHHMM), so
#                                                  each build is newer than the last; it refuses 1, which
#                                                  every build that gives none has, or a lower one
#   PILL_ASC_API_KEY_PATH, PILL_ASC_API_KEY_ID, PILL_ASC_API_ISSUER_ID
#                                                  an App Store Connect API key (.p8) in place of Xcode's account; all
#                                                  three or none
#   PILL_I18N_CHINESE=0                            the native shell in English alone (default 1: in Chinese too)
#   PILL_IOS_SIGN_IDENTITY, PILL_IOS_PROFILE_APP, PILL_IOS_PROFILE_NOTIF, PILL_IOS_PROFILE_SHARE,
#   PILL_IOS_PROFILE_WIDGETS                       manual signing: the certificate, and each bundle's provisioning
#                                                  profile (name or UUID), already installed; all five or none
set -euo pipefail
# With CDPATH set, `cd` to a relative path may go elsewhere, and prints where it went into every `$(cd … && pwd)`.
unset CDPATH

MOBILE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IOS="$MOBILE/ios"
DIST="$MOBILE/../client/app/dist"
OUT="$MOBILE/build/ios"
ARCHIVE="$OUT/Pill.xcarchive"
KEYS="$MOBILE/../crates/release/keys"

fail() {
  echo "build-ios-ipa: $*" >&2
  exit 1
}

# shellcheck source=pill/mobile/scripts/native-version.sh
source "$MOBILE/scripts/native-version.sh"

export PILL_IOS_APP_GROUP="${PILL_IOS_APP_GROUP:-group.dev.pill.app}"
export PILL_I18N_CHINESE="${PILL_I18N_CHINESE:-1}"

require_verify_tools() {
  command -v codesign >/dev/null || fail "codesign not found: it comes with macOS, where this runs"
  command -v unzip >/dev/null || fail "unzip not found"
  command -v python3 >/dev/null || fail "python3 not found: \`xcode-select --install\`"
}

# verify_app_group_entitlements APP: stops unless App.app and each of its extensions is signed with the App Group.
verify_app_group_entitlements() {
  local app="$1" bundle name entitlements found
  for bundle in "$app" "$app/PlugIns/PillNotificationService.appex" "$app/PlugIns/PillShareExtension.appex" "$app/PlugIns/PillWidgets.appex"; do
    name="$(basename "$bundle")"
    [[ -d "$bundle" ]] || fail "$name is missing from the build (looked in $(dirname "$bundle"))"
    entitlements="$(codesign -d --entitlements - --xml "$bundle" 2>/dev/null)" ||
      fail "codesign cannot read the signature of $name: $(codesign -d "$bundle" 2>&1)"
    # Read as a plist, so a longer group (group.dev.pill.app.other) is never taken for this one. No entitlements at
    # all is empty output.
    found="$(printf '%s' "$entitlements" | python3 -I -c '
import plistlib, sys
data = sys.stdin.buffer.read()
try:
    groups = plistlib.loads(data).get("com.apple.security.application-groups") if data else None
except Exception as error:
    print(f"unreadable entitlements: {error}")
    sys.exit(1)
if not isinstance(groups, list) or sys.argv[1] not in groups:
    print(f"it has {groups}" if groups else "it has none")
    sys.exit(1)
' "$PILL_IOS_APP_GROUP")" ||
      fail "$name is not signed with the App Group $PILL_IOS_APP_GROUP ($found). Sign it with an explicit provisioning profile that has the group: a wildcard profile cannot carry App Groups"
  done
  echo "==> App.app and its extensions are signed with the App Group $PILL_IOS_APP_GROUP"
}

# verify_ota_channel APP [CHANNEL]: stops unless App.app takes in-app UI updates from releases.pill.dev, on CHANNEL (left
# out: whichever of the two it names), and holds that channel's root alone.
verify_ota_channel() {
  local app="$1" channel="${2:-}" root=root said
  said="$(python3 -I -c '
import plistlib, sys
try:
    with open(sys.argv[1], "rb") as file:
        info = plistlib.load(file)
except Exception as error:
    sys.exit(f"build-ios-ipa: {error}")
if info.get("PillOtaEnabled") is not True:
    sys.exit("build-ios-ipa: PillOtaEnabled is not true")
if info.get("PillOtaReleasesBase") != "https://releases.pill.dev":
    sys.exit("build-ios-ipa: PillOtaReleasesBase is %r, not https://releases.pill.dev" % (info.get("PillOtaReleasesBase"),))
print(info.get("PillOtaChannel"))
' "$app/Info.plist")" || fail "the Info.plist of $(basename "$app") is not one of an app that takes in-app updates"
  [[ "$said" == stable || "$said" == redpill ]] || fail "the app names no channel for in-app updates (PillOtaChannel is $said)"
  [[ -z "$channel" || "$said" == "$channel" ]] || fail "the app takes in-app updates from $said, not $channel"
  channel="$said"
  [[ "$channel" != redpill ]] || root=redpill-root
  cmp -s "$app/pill-ota-root.json" "$KEYS/$root.json" || fail "the app does not hold the $channel channel's root (crates/release/keys/$root.json)"
  echo "==> App.app takes in-app UI updates from $channel, signed under its root alone"
}

# say_version APP: prints what App.app says its version and build number are. An install page (itms-services) names the
# build in its manifest.plist: one that is not the .ipa's own, or is an older build's again, may install nothing.
say_version() {
  python3 -I -c '
import plistlib, sys
with open(sys.argv[1], "rb") as file:
    info = plistlib.load(file)
version, build = (info.get(key) or "none" for key in ("CFBundleShortVersionString", "CFBundleVersion"))
print(f"==> Version {version} ({build})")
print(f"    CFBundleShortVersionString: {version}")
print(f"    CFBundleVersion:            {build}")
print(f"    manifest.plist bundle-version: {build}")
' "$1/Info.plist" || fail "the Info.plist of $(basename "$1") cannot be read"
}

# verify_ipa_entitlements IPA [CHANNEL]: the same checks of the app inside an .ipa. A subshell, so its trap removes the unpacked
# copy however it ends and leaves the script's own exit alone. unzip is given a link with a plain name, not the .ipa's
# own: it takes [ ] * ? in an archive's name as a pattern, so `Pill [1].ipa` could unpack `Pill 1.ipa` beside it, and it
# tries NAME.zip when NAME is not a zip, so a corrupt `Pill.ipa` could unpack `Pill.ipa.zip`. Escaping stops only the
# first.
verify_ipa_entitlements() (
  ipa="$1" channel="${2:-}"
  [[ "$ipa" == /* ]] || ipa="$PWD/$ipa"
  tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-ipa.XXXXXX")" || fail "could not make a temporary folder"
  trap 'rm -rf "$tmp"' EXIT
  ln -s "$ipa" "$tmp/checked.ipa" || fail "could not link to $1"
  unzip -q "$tmp/checked.ipa" -d "$tmp/unpacked" || fail "could not unpack $1"
  [[ -d "$tmp/unpacked/Payload/App.app" ]] || fail "no Payload/App.app in $1"
  verify_app_group_entitlements "$tmp/unpacked/Payload/App.app"
  verify_ota_channel "$tmp/unpacked/Payload/App.app" "$channel"
  say_version "$tmp/unpacked/Payload/App.app"
)

method="${PILL_IOS_EXPORT_METHOD:-release-testing}"
upload="${PILL_IOS_UPLOAD:-0}"
ota_channel=stable
verify_ipa=""
build_flag=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --app-store) method=app-store-connect build_flag="$1" ;;
    --upload) upload=1 build_flag="$1" ;;
    --ota-channel)
      [[ "${2:-}" == stable || "${2:-}" == redpill ]] || fail "--ota-channel is stable or redpill"
      ota_channel="$2" build_flag="$1"
      shift
      ;;
    --verify-ipa)
      [[ -z "$verify_ipa" ]] || fail "--verify-ipa takes one .ipa"
      [[ $# -ge 2 && -n "$2" && "$2" != -* ]] || fail "--verify-ipa needs the path of an .ipa"
      verify_ipa="$2"
      shift
      ;;
    *) fail "unknown argument: $1 (use --app-store, and --upload with it, --ota-channel redpill, or --verify-ipa <path>)" ;;
  esac
  shift
done

if [[ -n "$verify_ipa" ]]; then
  [[ -z "$build_flag" ]] || fail "--verify-ipa builds nothing, so it does not go with $build_flag"
  [[ "$verify_ipa" == *.ipa && -f "$verify_ipa" ]] || fail "not an .ipa file: $verify_ipa"
  require_verify_tools
  verify_ipa_entitlements "$verify_ipa" || exit 1
  exit 0
fi

[[ "$method" == release-testing || "$method" == app-store-connect ]] ||
  fail "PILL_IOS_EXPORT_METHOD must be release-testing or app-store-connect, not $method"
[[ "$upload" == 0 || "$upload" == 1 ]] || fail "PILL_IOS_UPLOAD must be 0 or 1, not $upload"
[[ "$upload" == 0 || "$method" == app-store-connect ]] || fail "--upload needs --app-store: an ad hoc build is not uploaded"
[[ "$upload" == 0 || -z "${PILL_IOS_OUT:-}" ]] || fail "PILL_IOS_OUT has no use with --upload, which keeps no .ipa"
[[ "$ota_channel" == stable || ("$method" == release-testing && "$upload" == 0) ]] ||
  fail "--ota-channel redpill is for ad hoc dogfood builds: an App Store build takes in-app updates from stable alone"
# Names apart, so an App Store build is never taken for the ad hoc one that goes to devices.
ipa_name=Pill.ipa
[[ "$method" != app-store-connect ]] || ipa_name=Pill-AppStore.ipa
IPA_OUT="${PILL_IOS_OUT:-$OUT/$ipa_name}"
[[ "$IPA_OUT" == *.ipa ]] || fail "PILL_IOS_OUT must be a path ending in .ipa"

# all_or_none WHAT NAME...: 0 when every variable is set, 1 when none is; anything between stops the build, naming
# only the missing variables, never a value.
all_or_none() {
  local what="$1" name missing=""
  local total=0 unset_count=0
  shift
  for name in "$@"; do
    total=$((total + 1))
    if [[ -z "${!name:-}" ]]; then
      unset_count=$((unset_count + 1))
      missing="$missing $name"
    fi
  done
  [[ "$unset_count" -lt "$total" ]] || return 1
  [[ "$unset_count" == 0 ]] || fail "$what needs all of its variables; missing:$missing"
}

# Extra arguments, empty by default. macOS's bash 3.2 calls an empty array unset under `set -u`, hence the
# `${name[@]+...}` where these are used.
auth=()
settings=()

newest="$(compat_version current_native_version)" || fail "$MOBILE/ota-compat.json does not say current_native_version"
# Every build is signed and goes to phones, an ad hoc one too, so it is of the one version whose bridge is written down.
PILL_IOS_MARKETING_VERSION="${PILL_IOS_MARKETING_VERSION:-$newest}"
if [[ "$ota_channel" == redpill ]]; then
  # ios/project.yml's 1 is every build's alike: the phone may keep the app it has.
  PILL_IOS_BUILD_NUMBER="${PILL_IOS_BUILD_NUMBER:-$(date -u +%Y%m%d%H%M)}"
fi
[[ "$PILL_IOS_MARKETING_VERSION" == "$newest" ]] || fail "$(not_current "$PILL_IOS_MARKETING_VERSION" "$newest" PILL_IOS_MARKETING_VERSION)"
settings+=("MARKETING_VERSION=$PILL_IOS_MARKETING_VERSION")
if [[ -n "${PILL_IOS_BUILD_NUMBER:-}" ]]; then
  [[ "$PILL_IOS_BUILD_NUMBER" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]] || fail "PILL_IOS_BUILD_NUMBER must be one to three numbers, as 42"
  # As iOS reads it: 01, 1.0 and 1.0.0 are 1 too, and 0 is below it.
  [[ "$ota_channel" == stable ]] || version_below 1 "$PILL_IOS_BUILD_NUMBER" ||
    fail "--ota-channel redpill needs a build number above the last one's, not $PILL_IOS_BUILD_NUMBER: leave PILL_IOS_BUILD_NUMBER unset for the time"
  settings+=("CURRENT_PROJECT_VERSION=$PILL_IOS_BUILD_NUMBER")
elif [[ "$upload" == 1 ]]; then
  # Checked before the archive: App Store Connect refuses a build number it already has, and the default never changes.
  fail "--upload needs PILL_IOS_BUILD_NUMBER, one App Store Connect does not have yet"
fi

if all_or_none "an App Store Connect API key" PILL_ASC_API_KEY_PATH PILL_ASC_API_KEY_ID PILL_ASC_API_ISSUER_ID; then
  [[ -f "$PILL_ASC_API_KEY_PATH" ]] || fail "PILL_ASC_API_KEY_PATH is not a file"
  # xcodebuild takes an absolute path only.
  asc_key="$(cd "$(dirname "$PILL_ASC_API_KEY_PATH")" && pwd)/$(basename "$PILL_ASC_API_KEY_PATH")"
  auth=(
    -authenticationKeyPath "$asc_key"
    -authenticationKeyID "$PILL_ASC_API_KEY_ID"
    -authenticationKeyIssuerID "$PILL_ASC_API_ISSUER_ID"
  )
fi

signing=automatic
provisioning=(-allowProvisioningUpdates)
if all_or_none "manual signing" PILL_IOS_SIGN_IDENTITY PILL_IOS_PROFILE_APP PILL_IOS_PROFILE_NOTIF PILL_IOS_PROFILE_SHARE PILL_IOS_PROFILE_WIDGETS; then
  signing=manual
  provisioning=()
  # A setting given here reaches every target, the Swift packages too, and those refuse a profile. So the profile is
  # looked up by target name (ios/project.yml's), which is empty for a package.
  settings+=(
    "CODE_SIGN_STYLE=Manual"
    "CODE_SIGN_IDENTITY=$PILL_IOS_SIGN_IDENTITY"
    'PROVISIONING_PROFILE_SPECIFIER=$(PILL_PROFILE_$(TARGET_NAME))'
    "PILL_PROFILE_App=$PILL_IOS_PROFILE_APP"
    "PILL_PROFILE_PillNotificationService=$PILL_IOS_PROFILE_NOTIF"
    "PILL_PROFILE_PillShareExtension=$PILL_IOS_PROFILE_SHARE"
    "PILL_PROFILE_PillWidgets=$PILL_IOS_PROFILE_WIDGETS"
  )
fi

[[ "$(uname -s)" == "Darwin" ]] || fail "this builds with Xcode, so it runs on macOS only"
command -v xcodebuild >/dev/null || fail "xcodebuild not found: install Xcode and run \`xcode-select -s\`"
command -v xcodegen >/dev/null || fail "xcodegen not found: \`brew install xcodegen\`"
command -v npm >/dev/null || fail "npm not found: install Node 22.4 or newer"
command -v node >/dev/null || fail "node not found: install Node 22.4 or newer"
require_verify_tools
[[ -n "${PILL_IOS_TEAM_ID:-}" ]] || fail "set PILL_IOS_TEAM_ID to the Apple developer team that signs the build"
[[ -f "$DIST/index.html" ]] || fail "no web build at $DIST: run \`npm ci && npm run build\` in pill/client/app first"
[[ -d "$MOBILE/node_modules/@capacitor/ios" ]] || fail "Capacitor is not installed: run \`npm ci\` in pill/mobile first"

# An in-app update is a UI newer than the app's own, so the app's own has to say its version (pill/client/app/vite.config.ts).
if ! grep -Eq '"app_version":"v?[0-9]+\.[0-9]+\.[0-9]+' "$DIST/pill-build.json" 2>/dev/null; then
  fail "the web build does not say its version, so this app would take no in-app UI update: build pill/client/app with PILL_APP_VERSION set"
fi

export PILL_IOS_TEAM_ID
export PILL_IOS_BUNDLE_ID="${PILL_IOS_BUNDLE_ID:-dev.pill.app}"

echo "==> Checking the brand icons"
node "$MOBILE/../scripts/check-brand-icons.mjs" || fail "the brand icon gate failed (above): repair it first; no build ships around it"

echo "==> Checking that the bridge of app $newest is written down"
bridge_written_down "$newest" || fail "$(no_bridge "$newest")"

echo "==> Syncing the web build into the iOS app"
(cd "$MOBILE" && PILL_OTA_CHANNEL="$ota_channel" npm run sync:ios)

echo "==> Generating App/App.xcodeproj"
(cd "$IOS" && xcodegen generate --spec project.yml --project-root App --project App)

rm -rf "$ARCHIVE" "$OUT/export"
mkdir -p "$OUT"

echo "==> Archiving ($PILL_IOS_BUNDLE_ID, team $PILL_IOS_TEAM_ID)"
xcodebuild archive \
  -project "$IOS/App/App.xcodeproj" \
  -scheme App \
  -configuration Release \
  -destination "generic/platform=iOS" \
  -archivePath "$ARCHIVE" \
  ${provisioning[@]+"${provisioning[@]}"} \
  ${auth[@]+"${auth[@]}"} \
  DEVELOPMENT_TEAM="$PILL_IOS_TEAM_ID" \
  PILL_IOS_BUNDLE_ID="$PILL_IOS_BUNDLE_ID" \
  PILL_IOS_APP_GROUP="$PILL_IOS_APP_GROUP" \
  PILL_OTA_CHANNEL="$ota_channel" \
  ${settings[@]+"${settings[@]}"} \
  || fail "the archive failed (see the xcodebuild output above)"
verify_app_group_entitlements "$ARCHIVE/Products/Applications/App.app"
verify_ota_channel "$ARCHIVE/Products/Applications/App.app" "$ota_channel"

xml_text() {
  printf '%s' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'
}

# The signing keys of ExportOptions.plist; manual signing names the certificate and each bundle's profile.
signing_options() {
  printf '\t<key>signingStyle</key>\n\t<string>%s</string>\n' "$signing"
  [[ "$signing" == manual ]] || return 0
  cat <<EOF
	<key>signingCertificate</key>
	<string>$(xml_text "$PILL_IOS_SIGN_IDENTITY")</string>
	<key>provisioningProfiles</key>
	<dict>
		<key>$PILL_IOS_BUNDLE_ID</key>
		<string>$(xml_text "$PILL_IOS_PROFILE_APP")</string>
		<key>$PILL_IOS_BUNDLE_ID.notification-service</key>
		<string>$(xml_text "$PILL_IOS_PROFILE_NOTIF")</string>
		<key>$PILL_IOS_BUNDLE_ID.share</key>
		<string>$(xml_text "$PILL_IOS_PROFILE_SHARE")</string>
		<key>$PILL_IOS_BUNDLE_ID.widgets</key>
		<string>$(xml_text "$PILL_IOS_PROFILE_WIDGETS")</string>
	</dict>
EOF
}

# The rest: where an App Store build goes (Xcode leaves its build number alone), or how an ad hoc one is packaged.
method_options() {
  if [[ "$1" == app-store-connect ]]; then
    local destination=export
    [[ "$upload" == 0 ]] || destination=upload
    cat <<EOF
	<key>destination</key>
	<string>$destination</string>
	<key>manageAppVersionAndBuildNumber</key>
	<false/>
EOF
  else
    cat <<'EOF'
	<key>compileBitcode</key>
	<false/>
	<key>thinning</key>
	<string>&lt;none&gt;</string>
EOF
  fi
}

export_with() {
  local method="$1"
  local plist="$OUT/ExportOptions-$method.plist"
  cat >"$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key>
	<string>$method</string>
	<key>teamID</key>
	<string>$PILL_IOS_TEAM_ID</string>
$(signing_options)
$(method_options "$method")
</dict>
</plist>
EOF
  xcodebuild -exportArchive \
    -archivePath "$ARCHIVE" \
    -exportPath "$OUT/export" \
    -exportOptionsPlist "$plist" \
    ${provisioning[@]+"${provisioning[@]}"} \
    ${auth[@]+"${auth[@]}"}
}

if [[ "$method" == app-store-connect ]]; then
  # No second try under the older `app-store` name: App Store Connect takes no build from an Xcode that old, and a
  # failed upload is not to be sent twice.
  if [[ "$upload" == 1 ]]; then
    echo "==> Uploading to App Store Connect"
  else
    echo "==> Exporting an App Store Connect build"
  fi
  export_with app-store-connect || fail "the export failed (see the xcodebuild output above)"
  if [[ "$upload" == 1 ]]; then
    echo "==> Uploaded to App Store Connect"
    exit 0
  fi
else
  # Xcode 15.3 renamed the ad hoc export method to `release-testing`; older Xcode only knows `ad-hoc`.
  echo "==> Exporting an ad hoc build"
  if ! export_with release-testing; then
    echo "build-ios-ipa: release-testing export failed; trying ad-hoc (older Xcode)" >&2
    rm -rf "$OUT/export"
    export_with ad-hoc || fail "the export failed (see the xcodebuild output above)"
  fi
fi

IPA="$(find "$OUT/export" -maxdepth 1 -name '*.ipa' -print -quit)"
[[ -n "$IPA" ]] || fail "the export wrote no .ipa into $OUT/export"
verify_ipa_entitlements "$IPA" "$ota_channel" || exit 1
mkdir -p "$(dirname "$IPA_OUT")"
mv -f "$IPA" "$IPA_OUT"
echo "==> $IPA_OUT"
