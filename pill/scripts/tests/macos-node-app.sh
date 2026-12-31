#!/usr/bin/env bash
# Tests of PillNode.app, offline: pill/scripts/make-macos-node-app.sh lays it
# out as the Slice 1 path contract says (Contents/MacOS/pill-node,
# Contents/Helpers/cua-driver, Contents/Resources/ with Cua
# Driver's licence and notices, the node's helpers beside it) with its
# Info.plist (dev.pill.node, "Pill Node", LSUIElement, Apple Events'
# purpose); check-macos-app.sh passes it and fails each thing out of place;
# and on macOS, macos-sign.sh --node-app signs it ad hoc inside out so it
# verifies deep and strict, as dev.pill.node; pill-deploy node --app stages,
# swaps and moves a LaunchAgent into it (on macOS, against a stand-in
# launchctl); package.sh packs it with every program in Contents/MacOS,
# Helpers and Frameworks 0755, found rather than listed (the top of each
# folder, and Mach-O code below it), and the rest 0644. The bin folder is
# laid out as a real release's (the VM's programs, libkrun and their
# licences and notices). Stand-in programs: copies of /usr/bin/true on macOS
# (real Mach-O, Apple-signed); elsewhere small files that begin as Mach-O
# does.
# Runs under macOS's /bin/bash 3.2 too.
#
#   bash pill/scripts/tests/macos-node-app.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
pill="$(cd "$here/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-node-app-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
unset PILL_I18N_CHINESE # the release's own: Pill.app's stand-in here is in English alone
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2"; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/err"))"; fi
}
has() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2")"; fi
}

mac=0
[ "$(uname -s)" = Darwin ] && command -v codesign >/dev/null 2>&1 && mac=1
program() { # <path>: a stand-in program there
  mkdir -p "$(dirname "$1")"
  if [ "$mac" = 1 ]; then cp /usr/bin/true "$1"; else printf '\317\372\355\376stand-in' >"$1"; fi
  chmod 755 "$1"
}

for s in make-macos-node-app.sh check-macos-app.sh macos-sign.sh; do
  exits "bash -n $s" 0 bash -n "$here/$s"
done

bin="$tmp/bin/aarch64"
program "$bin/pill-node"
program "$bin/pill-shim"
program "$bin/pill-zoho-cliq"
program "$bin/pill-dropbox-sign"
program "$bin/pill-quickbooks"
program "$bin/pill-printenv"
program "$bin/pill-vm-darwin"
program "$bin/pill-vm-krun"
program "$bin/pill-vm-net"
program "$bin/cua/cua-driver"
program "$bin/lib/libkrun.1.dylib"
printf 'licences of pill-vm-net' >"$bin/LICENSES-pill-vm-net.txt"
printf 'Apache License' >"$bin/lib/LICENSE-libkrun"
printf 'libkrun notice' >"$bin/lib/NOTICE-libkrun"
printf 'x' >"$bin/pill-hub"

# ------------------------------------------------------------- the layout
exits "made" 0 bash "$here/make-macos-node-app.sh" "$bin" "$tmp/out-dir" --version 0.1.1-redpill.3
app="$tmp/out-dir/PillNode.app"
c="$app/Contents"
for f in MacOS/pill-node MacOS/pill-shim MacOS/pill-zoho-cliq MacOS/pill-dropbox-sign MacOS/pill-quickbooks MacOS/pill-printenv MacOS/pill-vm-darwin MacOS/pill-vm-krun MacOS/pill-vm-net Helpers/cua-driver; do
  [ -f "$c/$f" ] && [ -x "$c/$f" ] && ok "  ... $f, executable" || bad "  ... no executable $f"
done
[ -f "$c/Frameworks/libkrun.1.dylib" ] && ok "  ... libkrun in Frameworks, as Pill.app has it" || bad "  ... no Frameworks/libkrun.1.dylib"
[ ! -e "$c/MacOS/cua-driver" ] && ok "  ... no cua-driver in MacOS" || bad "  ... cua-driver in MacOS"
[ ! -e "$c/MacOS/pill-hub" ] && ok "  ... only the node's own programs (no hub)" || bad "  ... pill-hub in the node's app"
for f in LICENSES-pill-vm-net.txt LICENSE-libkrun NOTICE-libkrun; do
  [ -s "$c/Resources/$f" ] && ok "  ... $f in Resources" || bad "  ... no $f in Resources"
  [ ! -e "$c/MacOS/$f" ] && ok "  ... and not in MacOS" || bad "  ... $f in MacOS: the bundle would not sign"
done
cmp -s "$bin/pill-node" "$c/MacOS/pill-node" && ok "  ... the node itself, byte for byte (no launcher)" || bad "  ... MacOS/pill-node is not the node"
has "  ... dev.pill.node" "$c/Info.plist" "<string>dev.pill.node</string>"
has "  ... Pill Node" "$c/Info.plist" "<string>Pill Node</string>"
cmp -s "$pill/packaging/macos-node/en.lproj/InfoPlist.strings" "$c/Resources/en.lproj/InfoPlist.strings" && ok "  ... the name macOS shows" || bad "  ... no en.lproj/InfoPlist.strings"
cmp -s "$pill/desktop/icons/icon.icns" "$c/Resources/icon.icns" && ok "  ... Pill's icon" || bad "  ... no icon.icns"
has "  ... the version set" "$c/Info.plist" "<string>0.1.1-redpill.3</string>"
# Every purpose a node's app gives (check-macos-app.sh's PURPOSES).
purposes="NSAppleEventsUsageDescription NSMicrophoneUsageDescription NSCalendarsUsageDescription NSCalendarsFullAccessUsageDescription NSRemindersUsageDescription NSRemindersFullAccessUsageDescription NSContactsUsageDescription NSDesktopFolderUsageDescription NSDocumentsFolderUsageDescription NSDownloadsFolderUsageDescription NSRemovableVolumesUsageDescription NSNetworkVolumesUsageDescription"
for key in $purposes; do
  has "  ... $key" "$c/Info.plist" "<key>$key</key>"
done
if grep -q '@VERSION@' "$c/Info.plist"; then bad "  ... a placeholder left"; else ok "  ... no placeholder left"; fi
if command -v plutil >/dev/null 2>&1; then
  exits "  ... a plist macOS reads" 0 plutil -lint "$c/Info.plist"
  exits "  ... and its strings" 0 plutil -lint "$c/Resources/en.lproj/InfoPlist.strings"
fi
if [ "$mac" = 1 ]; then
  shown="$(osascript -l JavaScript -e 'function run(a) { ObjC.import("Foundation"); return $.NSFileManager.defaultManager.displayNameAtPath(a[0]).js }' "$app" 2>&1)"
  [ "$shown" = "Pill Node" ] && ok "  ... macOS shows it as Pill Node" || bad "  ... macOS shows it as '$shown', not Pill Node"
fi
cmp -s "$pill/packaging/cua-driver.LICENSE" "$c/Resources/LICENSE-cua-driver" && ok "  ... Cua Driver's licence" || bad "  ... no Cua Driver licence"
[ -s "$c/Resources/THIRD_PARTY_NOTICES-cua-driver.md" ] && ok "  ... and its notices" || bad "  ... no notices"
exits "check-macos-app passes it" 0 bash "$here/check-macos-app.sh" "$app"
has "  ... as PillNode.app" "$tmp/out" "System Settings lists it as Pill Node"
[ "$(grep -c '^ok   Info.plist says why it asks (' "$tmp/out")" = 12 ] && ok "  ... with all twelve purposes" || bad "  ... not all twelve purposes: $(grep 'says why' "$tmp/out")"

# Made again: replaced whole, nothing left of the old one.
printf 'stale' >"$c/MacOS/leftover"
exits "made again" 0 bash "$here/make-macos-node-app.sh" "$bin" "$tmp/out-dir" --version 0.1.2
[ ! -e "$c/MacOS/leftover" ] && ok "  ... replaced whole" || bad "  ... the old app's files stayed"
has "  ... the new version" "$c/Info.plist" "<string>0.1.2</string>"
left=""
for f in "$tmp/out-dir"/.PillNode*; do [ -e "$f" ] && left="$f"; done
[ -z "$left" ] && ok "  ... no work folder left behind" || bad "  ... a work folder left behind: $left"

# ------------------------------------------------------------- refusals
exits "no version" 2 bash "$here/make-macos-node-app.sh" "$bin" "$tmp/x"
exits "not a version" 2 bash "$here/make-macos-node-app.sh" "$bin" "$tmp/x" --version banana
exits "a version that would break the plist" 2 bash "$here/make-macos-node-app.sh" "$bin" "$tmp/x" --version '0.1.1</string>'
rm "$bin/cua/cua-driver"
exits "no cua-driver" 1 bash "$here/make-macos-node-app.sh" "$bin" "$tmp/x" --version 0.1.1
has "  ... says why" "$tmp/err" "has no cua/cua-driver"
program "$bin/cua/cua-driver"
[ ! -e "$tmp/x/PillNode.app" ] && ok "  ... and makes nothing" || bad "  ... made an app anyway"

# ------------------------------------------------- check-macos-app's eye
broken="$tmp/broken/PillNode.app"
mkapp() { rm -rf "$tmp/broken"; mkdir -p "$tmp/broken"; cp -R "$app" "$broken"; }
mkapp; sed 's#<string>Pill Node</string>#<string>pill-node</string>#g' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: another name in System Settings fails" 1 bash "$here/check-macos-app.sh" "$broken"
# macOS falls back to the file's name, PillNode, in each of these.
mkapp; sed 's#<string>PillNode</string>#<string>Pill Node</string>#' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: a CFBundleDisplayName that is not the file's name fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... saying what macOS would show" "$tmp/err" 'macOS would show "PillNode", not "Pill Node"'
mkapp; rm -r "$broken/Contents/Resources/en.lproj"
exits "check: no localized name fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; rm "$broken/Contents/Resources/icon.icns"
exits "check: no icon fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... naming it" "$tmp/err" "has no icon"
mkapp; sed 's#<true/>#<false/>#' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: not a UI element fails" 1 bash "$here/check-macos-app.sh" "$broken"
# Each of the twelve purposes, gone (its key renamed) or empty, fails alone.
for key in $purposes; do
  mkapp; sed "s#<key>$key</key>#<key>Not$key</key>#" "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
  exits "check: no $key fails" 1 bash "$here/check-macos-app.sh" "$broken"
  has "  ... naming it" "$tmp/err" "$key"
done
mkapp; awk '/<key>NSRemindersUsageDescription<\/key>/ { print; getline; print "\t<string></string>"; next } { print }' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: an empty Reminders purpose fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; awk '/<key>NSRemindersUsageDescription<\/key>/ { print; getline; print "\t<string>  </string>"; next } { print }' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: a blank Reminders purpose fails" 1 bash "$here/check-macos-app.sh" "$broken"
# A reason that names pill.dev, in a purpose the check lists or any other.
mkapp; sed "s#<string>Pill's agents look up your contacts#<string>pill.dev's agents look up your contacts#" "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: a reason naming pill.dev fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... naming it" "$tmp/err" "name pill.dev, not Pill: NSContactsUsageDescription"
mkapp; sed 's#<key>LSUIElement</key>#<key>NSCameraUsageDescription</key><string>pill.dev looks</string><key>LSUIElement</key>#' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: any other reason naming pill.dev fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... naming it" "$tmp/err" "name pill.dev, not Pill: NSCameraUsageDescription"
# No Info.plist: every check still runs, to the closing line.
mkapp; rm "$broken/Contents/Info.plist"
exits "check: no Info.plist fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... naming it" "$tmp/err" "FAIL Contents/Info.plist is missing or cannot be read"
has "  ... checking on past it" "$tmp/err" "PillNode.app is not LSUIElement"
has "  ... to the end" "$tmp/err" "check-macos-app: failed"
# Windows line ends are only line ends.
mkapp; awk '{ printf "%s\r\n", $0 }' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: an Info.plist with CRLF line ends passes" 0 bash "$here/check-macos-app.sh" "$broken"
# A node runs in Pill.app too: the same twelve purposes, by its own Info.plist.
pillapp="$tmp/pill/Pill.app"
mkdir -p "$tmp/pill"; cp -R "$app" "$pillapp"
rm -r "$pillapp/Contents/Resources/en.lproj" # PillNode.app's own
cp "$pill/desktop/Info.plist" "$pillapp/Contents/Info.plist"
exits "check: Pill.app passes with its own Info.plist" 0 bash "$here/check-macos-app.sh" "$pillapp"
for key in $purposes; do
  sed "s#<key>$key</key>#<key>Other</key>#" "$pill/desktop/Info.plist" >"$pillapp/Contents/Info.plist"
  exits "check: Pill.app with no $key fails" 1 bash "$here/check-macos-app.sh" "$pillapp"
  has "  ... naming it" "$tmp/err" "$key"
done
mkapp; sed 's#<string>pill-node</string>#<string>launcher</string>#' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
exits "check: an executable other than pill-node fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; rm "$broken/Contents/MacOS/pill-node"
exits "check: no pill-node fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; rm "$broken/Contents/MacOS/pill-zoho-cliq"
exits "check: no pill-zoho-cliq (Pill's own integration helper) fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; rm "$broken/Contents/MacOS/pill-dropbox-sign"
exits "check: no pill-dropbox-sign fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; rm "$broken/Contents/MacOS/pill-quickbooks"
exits "check: no pill-quickbooks fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; rm "$broken/Contents/MacOS/pill-printenv"
exits "check: no pill-printenv fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; cp "$broken/Contents/Helpers/cua-driver" "$broken/Contents/MacOS/cua-driver"
exits "check: cua-driver in MacOS fails" 1 bash "$here/check-macos-app.sh" "$broken"
mkapp; printf 'licence' >"$broken/Contents/MacOS/LICENSES-pill-vm-net.txt"
exits "check: a licence in MacOS fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... naming it" "$tmp/err" "LICENSES-pill-vm-net.txt"
mkapp; mkdir "$broken/Contents/MacOS/lib"
exits "check: a folder in MacOS fails" 1 bash "$here/check-macos-app.sh" "$broken"
# Every program executable, found rather than listed: those the app has with
# no line of their own in the check, and one it may gain.
for f in MacOS/pill-shim MacOS/pill-vm-krun MacOS/pill-vm-darwin MacOS/pill-vm-net MacOS/pill-new-helper Helpers/pill-new-helper; do
  mkapp; program "$broken/Contents/$f"
  exits "check: $f 0755 passes" 0 bash "$here/check-macos-app.sh" "$broken"
  chmod 0644 "$broken/Contents/$f"
  exits "  ... 0644 fails" 1 bash "$here/check-macos-app.sh" "$broken"
  has "  ... naming it" "$tmp/err" "not executable files in Contents: $f ("
  [ "$(grep -c '^FAIL ' "$tmp/err")" = 1 ] && ok "  ... for that alone" || bad "  ... for that alone: $(cat "$tmp/err")"
done
for f in libkrun.1.dylib libextra.1.dylib; do
  mkapp; program "$broken/Contents/Frameworks/$f"; chmod 0644 "$broken/Contents/Frameworks/$f"
  exits "check: Frameworks/$f 0644 fails" 1 bash "$here/check-macos-app.sh" "$broken"
  has "  ... naming it" "$tmp/err" "not executable files in Contents/Frameworks: $f ("
done
# What is no program there may stay 0644, a nested app's Info.plist too.
mkapp; printf 'readme' >"$broken/Contents/Frameworks/README"
mkdir -p "$broken/Contents/Helpers/Nested.app/Contents"; printf '<plist/>' >"$broken/Contents/Helpers/Nested.app/Contents/Info.plist"
chmod 0644 "$broken/Contents/Frameworks/README" "$broken/Contents/Helpers/Nested.app/Contents/Info.plist"
exits "check: a README in Frameworks and a nested app's Info.plist, 0644, pass" 0 bash "$here/check-macos-app.sh" "$broken"
mkapp; ln -s cua-driver "$broken/Contents/Helpers/alias"
exits "check: a link in Helpers fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... naming it" "$tmp/err" "not executable files in Contents: Helpers/alias ("
mkapp; ln -s libkrun.1.dylib "$broken/Contents/Frameworks/libkrun.dylib"
exits "check: a linked dylib in Frameworks fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... naming it" "$tmp/err" "not executable files in Contents/Frameworks: libkrun.dylib ("
mkapp; mv "$broken/Contents/Frameworks" "$broken/Contents/Resources/fw"; ln -s Resources/fw "$broken/Contents/Frameworks"
exits "check: Frameworks as a link fails" 1 bash "$here/check-macos-app.sh" "$broken"
has "  ... saying so" "$tmp/err" "Contents/Frameworks is a symbolic link"
# Pill.app's programs are held to it; its libkrun is not (a CI artifact's
# 0644, which macOS loads).
cp "$pill/desktop/Info.plist" "$pillapp/Contents/Info.plist"
chmod 0644 "$pillapp/Contents/Frameworks/libkrun.1.dylib"
exits "check: Pill.app with libkrun 0644 passes" 0 bash "$here/check-macos-app.sh" "$pillapp"
chmod 0644 "$pillapp/Contents/MacOS/pill-shim"
exits "check: Pill.app with a program 0644 fails" 1 bash "$here/check-macos-app.sh" "$pillapp"
has "  ... naming it" "$tmp/err" "not executable files in Contents: MacOS/pill-shim ("

# ------------------------------------------------------------ signing it
if [ "$mac" = 1 ]; then
  exits "macos-sign.sh --node-app, ad hoc" 0 env -u PILL_MACOS_SIGN_IDENTITY bash "$here/macos-sign.sh" --node-app "$app"
  has "  ... as dev.pill.node" "$tmp/out" "as dev.pill.node (ad hoc)"
  exits "  ... verifies deep and strict" 0 codesign --verify --strict --deep "$app"
  codesign -dv "$app" >"$tmp/sig" 2>&1
  has "  ... the bundle's identifier" "$tmp/sig" "Identifier=dev.pill.node"
  has "  ... with its Info.plist bound in" "$tmp/sig" "Info.plist entries="
  codesign -dv "$c/MacOS/pill-shim" >"$tmp/sig" 2>&1
  has "  ... pill-shim signed as Pill's" "$tmp/sig" "Identifier=dev.pill.shim"
  # Ad hoc, Cua Driver keeps the signature it came with.
  codesign -dv "$c/Helpers/cua-driver" >"$tmp/sig" 2>&1
  if grep -q 'Signature=adhoc' "$tmp/sig"; then bad "  ... cua-driver was signed over ad hoc"; else ok "  ... cua-driver keeps its own signature"; fi
  exits "check-macos-app passes the signed app" 0 bash "$here/check-macos-app.sh" "$app"
  printf 'x' >>"$c/Resources/THIRD_PARTY_NOTICES-cua-driver.md"
  exits "  ... a file changed after signing fails to verify" 1 codesign --verify --strict --deep "$app"
  exits "--node-app on Pill.app's plist is refused" 1 bash "$here/macos-sign.sh" --node-app "$tmp/broken/none.app"
  mkapp; sed 's#dev.pill.node#dev.pill.app#' "$app/Contents/Info.plist" >"$broken/Contents/Info.plist"
  exits "--node-app on another bundle id is refused" 1 env -u PILL_MACOS_SIGN_IDENTITY bash "$here/macos-sign.sh" --node-app "$broken"
else
  ok "signing: skipped off macOS (codesign is macOS's)"
fi

# ------------------------------------------- pill-deploy node --app
# Dry runs anywhere; on macOS (with cc, plutil and codesign) a whole stage,
# swap and LaunchAgent move into the app, against a stand-in launchctl (each
# call written down; `print` says running, with the plist's program), real
# plutil on a plist in a home of the test's own, and real ad hoc signing.
deploy="$here/pill-deploy"
exits "bash -n pill-deploy" 0 bash -n "$deploy"
dh="$tmp/deploy-home"
mkdir -p "$dh/Library/LaunchAgents" "$dh/.pill/bin"
pdd() { HOME="$dh" PILL_MACOS_SIGN_IDENTITY=- PILL_HOME_RUST=/nonexistent/home-rust bash "$deploy" "$@"; }
exits "deploy --app: a dry run" 0 pdd node --app --artifact "$deploy" --dry-run
has "  ... into share/pill beside bin/" "$tmp/out" "app:      $dh/.pill/share/pill/PillNode.app"
has "  ... signed inside out" "$tmp/out" "macos-sign.sh --node-app"
has "  ... no LaunchAgent: a live swap refuses" "$tmp/out" "no LaunchAgent program read"
exits "deploy --app-dir without --app is refused" 2 pdd node --artifact "$deploy" --app-dir /x --dry-run
exits "deploy --app-dir must be absolute" 2 pdd node --app --artifact "$deploy" --app-dir rel --dry-run
exits "deploy --app: a live swap without --allow-interrupt is refused" 3 pdd node --app --artifact "$deploy"
has "  ... naming the app it would stage" "$tmp/err" "--stage-only to only stage $dh/.pill/share/pill/PillNode.app.new"
exits "deploy --app: --use-staged with --artifact is refused" 2 pdd node --app --swap --use-staged --artifact "$deploy" --dry-run
has "  ... naming the staged app" "$tmp/err" "--use-staged takes the staged $dh/.pill/share/pill/PillNode.app.new"
exits "deploy (bare): a live swap without --allow-interrupt still names bin's" 3 pdd node --artifact "$deploy"
has "  ... pill-node.new" "$tmp/err" "--stage-only to only stage $dh/.pill/bin/pill-node.new"
exits "deploy --app: --cua-dir must be a folder" 2 pdd node --app --artifact "$deploy" --cua-dir "$tmp/none" --dry-run
lacks() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then bad "$1: '$3' in $(basename "$2")"; else ok "$1"; fi
}
# The arguments a path is built from are checked before any is built.
exits "deploy --app: a relative --bin is refused" 2 pdd node --app --artifact "$deploy" --bin rel/bin/pill-node --dry-run
has "  ... as --bin" "$tmp/err" "--bin must be an absolute path"
lacks "  ... not as the --app-dir made from it" "$tmp/err" "--app-dir must be an absolute path"
exits "deploy --app: a relative --bin is refused before a live swap's interrupt" 2 pdd node --app --artifact "$deploy" --bin rel/bin/pill-node
has "  ... as --bin" "$tmp/err" "--bin must be an absolute path"
exits "deploy --app: a --launchd-label that is not a name is refused" 2 pdd node --app --artifact "$deploy" --launchd-label ../evil --dry-run
has "  ... naming it" "$tmp/err" "--launchd-label: not a name: ../evil"
lacks "  ... before its LaunchAgent is looked for" "$tmp/out" "LaunchAgent"

if [ "$mac" = 1 ] && command -v cc >/dev/null 2>&1 && command -v plutil >/dev/null 2>&1; then
  label=dev.pill.test-node
  plist="$dh/Library/LaunchAgents/$label.plist"
  share="$dh/.pill/share/pill"
  fake="$tmp/fakebin"
  mkdir -p "$fake" "$tmp/cua"
  # A Mach-O stand-in node that says its version.
  printf '#include <stdio.h>\nint main(void) { puts("pill-node 0.1.2-redpill.9 (engine test)"); return 0; }\n' >"$tmp/node.c"
  cc -o "$tmp/fake-node" "$tmp/node.c"
  cp "$tmp/fake-node" "$dh/.pill/bin/pill-node"
  cp /usr/bin/true "$dh/.pill/bin/pill-shim"
  # Pill's own helpers, as a build leaves them beside the artifact.
  for f in pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv; do cp /usr/bin/true "$tmp/$f"; done
  cp /usr/bin/true "$tmp/cua/cua-driver"
  cat >"$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>$label</string>
	<key>ProgramArguments</key>
	<array>
		<string>$dh/.pill/bin/pill-node</string>
		<string>run</string>
	</array>
	<key>EnvironmentVariables</key>
	<dict>
		<key>PILL_HUB</key>
		<string>wss://hub.example/node</string>
		<key>PILL_RELEASE_CHANNEL</key>
		<string>redpill</string>
	</dict>
	<key>KeepAlive</key>
	<true/>
	<key>ThrottleInterval</key>
	<integer>10</integer>
	<key>StandardOutPath</key>
	<string>$dh/.pill/node.log</string>
	<key>StandardErrorPath</key>
	<string>$dh/.pill/node.err.log</string>
</dict>
</plist>
PLIST
  cp "$plist" "$tmp/plist.orig"
  # launchctl, standing in: loaded while $tmp/loaded is there.
  cat >"$fake/launchctl" <<LAUNCHCTL
#!/bin/sh
echo "\$*" >>"$tmp/launchctl.log"
case "\$1" in
  print) [ -e "$tmp/loaded" ] || exit 113; printf 'state = running\n\tprogram = %s\n' "\$(plutil -extract ProgramArguments.0 raw -o - "$plist")" ;;
  bootout) rm -f "$tmp/loaded" ;;
  bootstrap) touch "$tmp/loaded" ;;
  kickstart) touch "$tmp/loaded" ;;
esac
exit 0
LAUNCHCTL
  chmod 755 "$fake/launchctl"
  touch "$tmp/loaded"
  pdl() { HOME="$dh" PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY=- PILL_DEPLOY_NODE_WAIT=3 PILL_HOME_RUST=/nonexistent/home-rust bash "$deploy" node --launchd-label "$label" "$@"; }

  exits "deploy --app --stage-only: ad hoc without --allow-adhoc is refused" 3 pdl --app --artifact "$tmp/fake-node" --cua-dir "$tmp/cua" --stage-only
  [ ! -e "$share/PillNode.app.new" ] && ok "  ... nothing staged" || bad "  ... staged anyway"
  exits "deploy --app --stage-only" 0 pdl --app --artifact "$tmp/fake-node" --cua-dir "$tmp/cua" --stage-only --allow-adhoc
  has "  ... says how to swap it in" "$tmp/out" "--app --app-dir $share"
  exits "  ... a whole app, signed deep and strict" 0 codesign --verify --strict --deep "$share/PillNode.app.new"
  exits "  ... laid out as PillNode.app" 0 bash "$here/check-macos-app.sh" "$share/PillNode.app.new"
  has "  ... the version the node says" "$share/PillNode.app.new/Contents/Info.plist" "<string>0.1.2-redpill.9</string>"
  [ -f "$share/PillNode.app.new/Contents/MacOS/pill-shim" ] && ok "  ... pill-shim from beside the bare node" || bad "  ... no pill-shim"
  cmp -s "$plist" "$tmp/plist.orig" && ok "  ... the LaunchAgent untouched" || bad "  ... the LaunchAgent changed by a stage"
  [ ! -e "$tmp/launchctl.log" ] && ok "  ... launchd not asked" || bad "  ... launchd asked: $(cat "$tmp/launchctl.log")"

  exits "deploy --app --swap --use-staged: moves the LaunchAgent into the app" 0 pdl --app --swap --use-staged --allow-interrupt --allow-adhoc
  has "  ... says the grants to give Pill Node" "$tmp/out" "NOTICE (once): launchd now runs this node as PillNode.app"
  has "  ... and how to roll back" "$tmp/out" "rollback: rm -rf"
  app_exe="$share/PillNode.app/Contents/MacOS/pill-node"
  [ -x "$app_exe" ] && [ ! -e "$share/PillNode.app.new" ] && ok "  ... the app in place, nothing left staged" || bad "  ... no app in place"
  exits "  ... still verifies" 0 codesign --verify --strict --deep "$share/PillNode.app"
  [ "$(plutil -extract ProgramArguments.0 raw -o - "$plist")" = "$app_exe" ] && ok "  ... ProgramArguments[0] is the app's pill-node" || bad "  ... ProgramArguments[0] is $(plutil -extract ProgramArguments.0 raw -o - "$plist")"
  [ "$(plutil -extract ProgramArguments.1 raw -o - "$plist")" = run ] && ! plutil -extract ProgramArguments.2 raw -o - "$plist" >/dev/null 2>&1 && ok "  ... its other arguments kept, none added" || bad "  ... its arguments changed: $(plutil -extract ProgramArguments json -o - "$plist")"
  [ "$(plutil -extract EnvironmentVariables.PILL_HUB raw -o - "$plist")" = wss://hub.example/node ] && [ "$(plutil -extract EnvironmentVariables.PILL_RELEASE_CHANNEL raw -o - "$plist")" = redpill ] && ok "  ... EnvironmentVariables kept" || bad "  ... EnvironmentVariables changed"
  [ "$(plutil -extract KeepAlive raw -o - "$plist")" = true ] && [ "$(plutil -extract ThrottleInterval raw -o - "$plist")" = 10 ] && ok "  ... KeepAlive and ThrottleInterval kept" || bad "  ... KeepAlive or ThrottleInterval changed"
  [ "$(plutil -extract StandardOutPath raw -o - "$plist")" = "$dh/.pill/node.log" ] && [ "$(plutil -extract StandardErrorPath raw -o - "$plist")" = "$dh/.pill/node.err.log" ] && ok "  ... log paths kept" || bad "  ... log paths changed"
  exits "  ... a plist launchd reads" 0 plutil -lint "$plist"
  baks=""; for f in "$plist".bak-*; do [ -e "$f" ] && baks="$f"; done
  [ -n "$baks" ] && cmp -s "$baks" "$tmp/plist.orig" && ok "  ... the old plist kept as .bak-<ts>" || bad "  ... no .bak of the plist"
  grep -q "^bootout gui/$(id -u)/$label$" "$tmp/launchctl.log" && grep -q "^bootstrap gui/$(id -u) $plist$" "$tmp/launchctl.log" && grep -q "^kickstart -k gui/$(id -u)/$label$" "$tmp/launchctl.log" && ok "  ... launchctl bootout, bootstrap, kickstart -k" || bad "  ... launchctl was asked: $(cat "$tmp/launchctl.log")"
  cmp -s "$tmp/fake-node" "$dh/.pill/bin/pill-node" && ok "  ... the bare pill-node left for the CLI" || bad "  ... the bare pill-node changed"

  # Once the LaunchAgent runs the app, a deploy is the app's by itself, and
  # only restarts it.
  rm -f "$tmp/launchctl.log"
  exits "deploy (no --app) of a node launchd runs as the app" 0 pdl --artifact "$tmp/fake-node" --cua-dir "$tmp/cua" --swap --allow-interrupt --allow-adhoc
  has "  ... found by itself" "$tmp/err" "runs PillNode.app: deploying the app (--app)"
  ! grep -q '^bootout' "$tmp/launchctl.log" && grep -q "^kickstart -k gui/$(id -u)/$label$" "$tmp/launchctl.log" && ok "  ... kickstart -k alone, its plist as it is" || bad "  ... launchctl was asked: $(cat "$tmp/launchctl.log")"
  apps=0; for f in "$share"/PillNode.app.bak-*; do [ -d "$f" ] && apps=$((apps + 1)); done
  [ "$apps" = 1 ] && ok "  ... the app it replaced kept as PillNode.app.bak-<ts>" || bad "  ... $apps app backups"
  left=""; for f in "$share"/.PillNode*; do [ -e "$f" ] && left="$f"; done
  [ -z "$left" ] && ok "  ... no work folder left beside it" || bad "  ... left: $left"
  # A staged app whose signature was broken since is never swapped in.
  exits "deploy --app --stage-only again" 0 pdl --artifact "$tmp/fake-node" --cua-dir "$tmp/cua" --stage-only --allow-adhoc
  printf 'x' >>"$share/PillNode.app.new/Contents/Resources/THIRD_PARTY_NOTICES-cua-driver.md"
  exits "deploy --app: a staged app that does not verify is refused" 1 pdl --swap --use-staged --allow-interrupt --allow-adhoc
  has "  ... saying so" "$tmp/err" "codesign --verify --strict --deep failed"

  # Old apps kept by earlier swaps: the two newest stay, this swap's among
  # them, the oldest go. Stamps fixed, so which is newest is known.
  for f in "$share"/PillNode.app.bak-*; do rm -rf "$f"; done
  for stamp in 20990101T000001Z-0001 20990101T000002Z-0002 20990101T000003Z-0003; do
    export PILL_DEPLOY_STAMP="$stamp"
    exits "deploy --app ($stamp)" 0 pdl --artifact "$tmp/fake-node" --cua-dir "$tmp/cua" --swap --allow-interrupt --allow-adhoc
  done
  unset PILL_DEPLOY_STAMP
  has "  ... saying what it removed" "$tmp/err" "removed an older app kept by an earlier swap: $share/PillNode.app.bak-20990101T000001Z-0001"
  baks=""; for f in "$share"/PillNode.app.bak-*; do [ -d "$f" ] && baks="$baks $(basename "$f")"; done
  [ "$baks" = " PillNode.app.bak-20990101T000002Z-0002 PillNode.app.bak-20990101T000003Z-0003" ] && ok "  ... the two newest backups kept, the oldest gone" || bad "  ... backups left:$baks"
  exits "  ... the app in place still verifies" 0 codesign --verify --strict --deep "$share/PillNode.app"

  # A plist whose Program key launchd runs instead of ProgramArguments[0]:
  # moving the job would change nothing, so it is refused, nothing changed.
  cp "$tmp/plist.orig" "$plist"
  plutil -insert Program -string "$dh/.pill/bin/pill-node" "$plist"
  cp "$plist" "$tmp/plist.program"
  exits "deploy --app: a LaunchAgent with its own Program key, dry run" 0 pdl --app --use-staged --swap --dry-run
  has "  ... says a live swap refuses" "$tmp/out" "sets Program ($dh/.pill/bin/pill-node), which launchd runs: a live swap refuses"
  exits "deploy --app --stage-only for it" 0 pdl --app --artifact "$tmp/fake-node" --cua-dir "$tmp/cua" --stage-only --allow-adhoc
  app_before="$(ls -l "$share/PillNode.app/Contents/Info.plist")"
  rm -f "$tmp/launchctl.log"
  exits "deploy --app: a LaunchAgent with its own Program key is refused" 1 pdl --app --swap --use-staged --allow-interrupt --allow-adhoc
  has "  ... saying launchd runs Program" "$tmp/err" "sets Program ($dh/.pill/bin/pill-node): launchd runs that, not ProgramArguments[0]"
  cmp -s "$plist" "$tmp/plist.program" && ok "  ... the plist untouched" || bad "  ... the plist changed"
  [ -d "$share/PillNode.app.new" ] && [ "$(ls -l "$share/PillNode.app/Contents/Info.plist")" = "$app_before" ] && ok "  ... nothing swapped, the staged app kept" || bad "  ... something was swapped"
  [ ! -e "$tmp/launchctl.log" ] && ok "  ... launchd not asked" || bad "  ... launchd asked: $(cat "$tmp/launchctl.log")"
else
  ok "deploy --app live: skipped (macOS with cc, plutil and codesign)"
fi

# ------------------------------------------------- package.sh's modes
# The release tarball keeps every program in PillNode.app executable:
# package.sh resets all files to 0644 and then restores its programs, so a
# helper left out of that (pill-zoho-cliq, 0.1.1-redpill.35) unpacked 0644
# and failed with Permission denied. Read from the tarball itself.
gtar=tar
tar --version 2>/dev/null | grep -q 'GNU tar' || gtar=gtar
if "$gtar" --version 2>/dev/null | grep -q 'GNU tar'; then
  pb="$tmp/pkg-bin"
  mkdir -p "$pb" "$tmp/pkg-dist" "$tmp/pkg-out"
  cp -R "$app" "$pb/PillNode.app"
  # More programs, as the app may gain: kept executable without a list
  # naming them, in MacOS, Helpers and Frameworks alike.
  program "$pb/PillNode.app/Contents/MacOS/pill-new-helper"
  program "$pb/PillNode.app/Contents/Helpers/pill-new-helper"
  program "$pb/PillNode.app/Contents/Frameworks/libextra.1.dylib"
  # What is no program stays 0644 wherever it is: a file in Frameworks that
  # is no dylib, a nested app's Info.plist and a framework's resources (below
  # the top of Helpers and Frameworks). Their Mach-O code, found by its first
  # bytes, is 0755: a nested app's executable, a framework's binary.
  printf 'readme' >"$pb/PillNode.app/Contents/Frameworks/README"
  mkdir -p "$pb/PillNode.app/Contents/Helpers/Nested.app/Contents" "$pb/PillNode.app/Contents/Frameworks/Extra.framework/Versions/A/Resources"
  printf '<plist/>' >"$pb/PillNode.app/Contents/Helpers/Nested.app/Contents/Info.plist"
  program "$pb/PillNode.app/Contents/Helpers/Nested.app/Contents/MacOS/nested"
  printf '<plist/>' >"$pb/PillNode.app/Contents/Frameworks/Extra.framework/Versions/A/Resources/Info.plist"
  printf 'not code' >"$pb/PillNode.app/Contents/Frameworks/Extra.framework/Versions/A/Resources/data.dylib"
  program "$pb/PillNode.app/Contents/Frameworks/Extra.framework/Versions/A/Extra"
  # Modes lost on the way in (a umask, a filesystem): package.sh fixes them.
  find "$pb/PillNode.app" -type f -exec chmod 0644 {} +
  printf '<!doctype html>' >"$tmp/pkg-dist/index.html"
  exits "package.sh: a macOS tarball with PillNode.app" 0 env SOURCE_DATE_EPOCH=1700000000 PILL_PACKAGE_ALLOW_MISSING=1 \
    bash "$here/package.sh" 0.1.1-redpill.36 macos aarch64 "$pb" "$tmp/pkg-dist" "$tmp/pkg-out"
  tgz="$tmp/pkg-out/pill-v0.1.1-redpill.36-macos-aarch64.tar.gz"
  "$gtar" -tvzf "$tgz" >"$tmp/pkg-list" 2>/dev/null || : >"$tmp/pkg-list"
  mode_of() { # <path in the app>: its mode string in the tarball
    awk -v p="pill-v0.1.1-redpill.36-macos-aarch64/PillNode.app/Contents/$1" '$NF == p { print $1 }' "$tmp/pkg-list"
  }
  for f in MacOS/pill-node MacOS/pill-shim MacOS/pill-zoho-cliq MacOS/pill-dropbox-sign MacOS/pill-quickbooks MacOS/pill-printenv MacOS/pill-vm-darwin MacOS/pill-vm-krun MacOS/pill-vm-net MacOS/pill-new-helper Helpers/cua-driver Helpers/pill-new-helper Frameworks/libkrun.1.dylib Frameworks/libextra.1.dylib Helpers/Nested.app/Contents/MacOS/nested Frameworks/Extra.framework/Versions/A/Extra; do
    m="$(mode_of "$f")"
    [ "$m" = -rwxr-xr-x ] && ok "  ... $f packed 0755" || bad "  ... $f packed ${m:-not at all}, not -rwxr-xr-x"
  done
  for f in Info.plist PkgInfo Resources/LICENSE-cua-driver Resources/LICENSES-pill-vm-net.txt Frameworks/README Helpers/Nested.app/Contents/Info.plist Frameworks/Extra.framework/Versions/A/Resources/Info.plist Frameworks/Extra.framework/Versions/A/Resources/data.dylib; do
    m="$(mode_of "$f")"
    [ "$m" = -rw-r--r-- ] && ok "  ... $f packed 0644" || bad "  ... $f packed ${m:-not at all}, not -rw-r--r--"
  done
  # Every file in Contents/MacOS, whatever its name.
  notx="$(awk '$NF ~ /\/PillNode\.app\/Contents\/MacOS\/[^\/]+$/ && $1 !~ /^d/ && $1 != "-rwxr-xr-x" { print $NF }' "$tmp/pkg-list")"
  [ -z "$notx" ] && ok "  ... nothing in Contents/MacOS packed without +x" || bad "  ... packed without +x: $notx"
else
  ok "package.sh's modes: skipped (GNU tar, gtar on macOS)"
fi

# macos-notarize.sh: opt-in (with no notary credentials it leaves the app as
# signed, exit 0), and it reads the signer from `codesign -dvv`, the only
# form that prints `Authority=` lines.
notarize="$here/macos-notarize.sh"
grep -q 'codesign -dvv "$app"' "$notarize" && ok "macos-notarize: reads the signer with codesign -dvv" || bad "macos-notarize: does not read the signer with codesign -dvv"
grep -q 'codesign -dv "$app"' "$notarize" && bad "macos-notarize: still reads the signer with codesign -dv (no Authority= there)" || ok "  ... never with codesign -dv"
mkdir -p "$tmp/notarize/PillNode.app/Contents"
out="$(env -u PILL_MACOS_NOTARY_PROFILE -u APPLE_API_KEY bash "$notarize" "$tmp/notarize/PillNode.app" 2>&1)"; rc=$?
[ "$rc" = 0 ] && ok "macos-notarize: no credentials, exit 0" || bad "macos-notarize: no credentials, exit $rc: $out"
case "$out" in *"left signed, not notarized"*) ok "  ... saying it is left signed" ;; *) bad "  ... said: $out" ;; esac
env -u PILL_MACOS_NOTARY_PROFILE -u APPLE_API_KEY bash "$notarize" >/dev/null 2>&1; rc=$?
[ "$rc" = 2 ] && ok "macos-notarize: no app named, usage (exit 2)" || bad "macos-notarize: no app named, exit $rc"

echo "macos-node-app: $passed passed, $failed failed"
[ "$failed" = 0 ]
