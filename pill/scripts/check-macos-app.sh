#!/usr/bin/env bash
# Checks where a built Pill.app or PillNode.app keeps Cua Driver
# (pill/packaging/cua-driver.json), and that macOS will ask for each thing a
# node in it may need, in plain words:
#
#   Contents/Helpers/cua-driver                        an executable file
#   Contents/Resources/LICENSE-cua-driver,             its MIT licence and the
#     THIRD_PARTY_NOTICES-cua-driver.md                notices it carries
#   Contents/MacOS                                     no cua-driver, and
#                                                      nothing but Mach-O code
#   Contents/MacOS/*, Contents/Helpers/*               each file executable,
#                                                      found, never listed
#   Contents/Info.plist                                all twelve purposes
#                                                      (PURPOSES below), none
#                                                      naming pill.dev
#
# Why not Contents/MacOS: AppKit and LaunchServices take a process's bundle
# from its executable's path, and cua-driver starts AppKit (its cursor
# overlay). From Contents/MacOS it would check in as Pill itself, and opening
# Pill (Dock, Finder, `open -a`) would activate that windowless process
# instead of the app. From Contents/Helpers it runs as an unnamed UI element.
# Without NSAppleEventsUsageDescription, macOS refuses the app's Apple Events
# outright, never asking (Automation, computer use's faster app actions).
# Without NSMicrophoneUsageDescription, WebKit gives the app's page no
# navigator.mediaDevices at all, so dictation cannot record.
#
# A node runs in either app, and the app is the one macOS holds responsible:
# asked on behalf of the node and every agent it starts. macOS refuses a
# request with no purpose string outright, so both give every one: Automation,
# the microphone, Calendars, Reminders, Contacts and the guarded folders.
#
# Pill.app's reasons are in Chinese too when PILL_I18N_CHINESE is 1, as the build
# has it (pill/desktop/chinese/tauri.macos.json): all twelve in each of
# Contents/Resources/{en,zh-Hans,zh-Hant}.lproj/InfoPlist.strings. English is one
# of them, or macOS would ask an English Mac in Chinese. Otherwise none is there.
#
# PillNode.app (its Info.plist names dev.pill.node; pill/packaging/macos-node)
# is also checked for what makes it the node's own app: its executable is
# Contents/MacOS/pill-node itself (no launcher in between), its name in macOS's
# questions and System Settings is "Pill Node", it has Pill's icon, and it is a
# UI element (LSUIElement: no Dock icon). Every dylib right in its
# Contents/Frameworks is an executable file too, as package.sh packs it. Not
# held of Pill.app: its libkrun comes from a CI artifact, which keeps no
# modes, and macOS loads a library that is only readable.
#
#   pill/scripts/check-macos-app.sh <Pill.app | PillNode.app>
#
# Pure file checks: runs anywhere (the release workflow runs it on the
# unsigned and the signed app; tests/installers.sh and
# tests/macos-node-app.sh on stand-ins). Runs under macOS's /bin/bash 3.2.
set -euo pipefail

[ "$#" -eq 1 ] || { echo "usage: check-macos-app.sh <Pill.app | PillNode.app>" >&2; exit 2; }
app="$1"
[ -d "$app/Contents" ] || { echo "check-macos-app: $app is not an app bundle" >&2; exit 2; }
failed=0
fail() { echo "FAIL $*" >&2; failed=1; }
pass() { echo "ok   $*"; }

p="$app/Contents/Helpers/cua-driver"
if [ -f "$p" ] && [ ! -L "$p" ] && [ -x "$p" ]; then pass "Contents/Helpers/cua-driver is an executable file"; else fail "Contents/Helpers/cua-driver is missing or not an executable file"; fi
if [ -e "$app/Contents/MacOS/cua-driver" ] || [ -L "$app/Contents/MacOS/cua-driver" ]; then fail "Contents/MacOS/cua-driver exists: it belongs in Contents/Helpers"; else pass "Contents/MacOS has no cua-driver"; fi
for f in LICENSE-cua-driver THIRD_PARTY_NOTICES-cua-driver.md; do
  if [ -s "$app/Contents/Resources/$f" ]; then pass "Contents/Resources/$f"; else fail "Contents/Resources/$f is missing or empty"; fi
done
grep -q 'MIT License' "$app/Contents/Resources/LICENSE-cua-driver" 2>/dev/null \
  && pass "LICENSE-cua-driver is the MIT licence" || fail "LICENSE-cua-driver is not the MIT licence"

# Contents/MacOS holds code alone: a file there that is not a Mach-O
# program or library (a licence, a script) makes the bundle's signature
# fail. Read by its first four bytes: thin 32- and 64-bit, either byte
# order, and universal (fat) files.
macho() { # file
  local magic
  magic="$(od -An -tx1 -N4 "$1" 2>/dev/null | tr -d ' \n')"
  case "$magic" in cffaedfe | cefaedfe | feedfacf | feedface | cafebabe | cafebabf | bebafeca | bfbafeca) return 0 ;; *) return 1 ;; esac
}
# Each program also executable, found rather than listed, so a helper the app
# gains later is held to it with no line here (pill-zoho-cliq once shipped
# 0644, and failed with Permission denied).
program_file() { [ -f "$1" ] && [ ! -L "$1" ] && [ -x "$1" ]; }
stray="" notx=""
if [ -d "$app/Contents/MacOS" ]; then
  for f in "$app/Contents/MacOS"/* "$app/Contents/MacOS"/.[!.]*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    if [ -d "$f" ] || [ -L "$f" ] || ! macho "$f"; then stray="$stray $(basename "$f")"; elif ! program_file "$f"; then notx="$notx MacOS/$(basename "$f")"; fi
  done
fi
# A folder in Helpers (a nested app) is no program itself.
for f in "$app/Contents/Helpers"/* "$app/Contents/Helpers"/.[!.]*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -d "$f" ] && [ ! -L "$f" ]; then continue; fi
  program_file "$f" || notx="$notx Helpers/$(basename "$f")"
done
if [ -z "$stray" ]; then pass "Contents/MacOS holds Mach-O programs alone"; else fail "Contents/MacOS holds what is not a Mach-O program:$stray (licences go in Contents/Resources)"; fi
if [ -z "$notx" ]; then pass "every program in Contents/MacOS and Contents/Helpers is an executable file"; else fail "not executable files in Contents:$notx (each would fail once run)"; fi
for d in MacOS Helpers Frameworks; do
  [ ! -L "$app/Contents/$d" ] || fail "Contents/$d is a symbolic link, not a folder"
done

plist="$app/Contents/Info.plist"
# Info.plist on one line (LF or CRLF); nothing for one missing or unreadable,
# which fails here and by each check below, never ending the script.
plist_text() { if [ -f "$plist" ] && [ -r "$plist" ]; then tr -d '\r\n\t' <"$plist"; fi; }
if [ -f "$plist" ] && [ -r "$plist" ]; then pass "Contents/Info.plist can be read"; else fail "Contents/Info.plist is missing or cannot be read"; fi
# A key's own <string> (the XML form), whitespace between them allowed.
value_of() { plist_text | sed -n "s:.*<key>$1</key> *<string>\([^<]*\)</string>.*:\1:p" | head -n 1; }
# Every purpose a node in the app may need: Automation, the microphone,
# Calendars and Reminders (one entitlement, personal-information.calendars:
# EventKit; each its own question, and a full-access form since macOS 14),
# Contacts, and the folders macOS guards (Desktop, Documents, Downloads,
# external and network drives), asked about by name.
PURPOSES="NSAppleEventsUsageDescription NSMicrophoneUsageDescription NSCalendarsUsageDescription NSCalendarsFullAccessUsageDescription NSRemindersUsageDescription NSRemindersFullAccessUsageDescription NSContactsUsageDescription NSDesktopFolderUsageDescription NSDocumentsFolderUsageDescription NSDownloadsFolderUsageDescription NSRemovableVolumesUsageDescription NSNetworkVolumesUsageDescription"
for key in $PURPOSES; do
  case "$(value_of "$key")" in
    *[![:space:]]*) pass "Info.plist says why it asks ($key)" ;;
    *) fail "Info.plist has no $key: macOS refuses that request without asking" ;;
  esac
done
# The reasons call the product Pill, as the app does: pill.dev is its address.
addressed="$(plist_text | { grep -o '<key>[^<]*UsageDescription</key> *<string>[^<]*</string>' || true; } | { grep -iF 'pill.dev' || true; } | sed 's:^<key>\([^<]*\)</key>.*:\1:' | tr '\n' ' ')"
if [ -z "$addressed" ]; then pass "Info.plist's reasons say Pill, never pill.dev"; else fail "Info.plist's reasons name pill.dev, not Pill: $addressed"; fi

if [ "$(value_of CFBundleIdentifier)" = dev.pill.node ] || [ "$(basename "$app")" = PillNode.app ]; then
  [ "$(value_of CFBundleIdentifier)" = dev.pill.node ] && pass "PillNode.app is dev.pill.node" || fail "PillNode.app's CFBundleIdentifier is not dev.pill.node"
  [ "$(value_of CFBundleName)" = "Pill Node" ] && pass "PillNode.app's CFBundleName is Pill Node" || fail "PillNode.app's CFBundleName is not \"Pill Node\""
  # macOS shows an app's file name (PillNode) unless CFBundleDisplayName is that
  # very name and an InfoPlist.strings gives another in its place.
  [ "$(value_of CFBundleDisplayName)" = PillNode ] && pass "its CFBundleDisplayName is its file name, so macOS reads its localized one" || fail "PillNode.app's CFBundleDisplayName is not its file name, PillNode: macOS would show \"PillNode\", not \"Pill Node\""
  if grep -qx 'CFBundleDisplayName = "Pill Node";' "$app/Contents/Resources/en.lproj/InfoPlist.strings" 2>/dev/null; then pass "System Settings lists it as Pill Node"; else fail "Contents/Resources/en.lproj/InfoPlist.strings does not name it \"Pill Node\""; fi
  icon="$(value_of CFBundleIconFile)"
  if [ -n "$icon" ] && [ "$(head -c 4 "$app/Contents/Resources/${icon%.icns}.icns" 2>/dev/null)" = icns ]; then pass "its icon is Contents/Resources/${icon%.icns}.icns"; else fail "PillNode.app has no icon (CFBundleIconFile in Contents/Resources): macOS shows a generic one in its questions"; fi
  [ "$(value_of CFBundleExecutable)" = pill-node ] && pass "its executable is pill-node itself" || fail "PillNode.app's CFBundleExecutable is not pill-node"
  if plist_text | tr -d ' ' | grep -q '<key>LSUIElement</key><true/>'; then pass "a UI element: no Dock icon"; else fail "PillNode.app is not LSUIElement"; fi
  p="$app/Contents/MacOS/pill-node"
  if [ -f "$p" ] && [ ! -L "$p" ] && [ -x "$p" ]; then pass "Contents/MacOS/pill-node is an executable file"; else fail "Contents/MacOS/pill-node is missing or not an executable file"; fi
  # Pill's own helpers an integration runs, found beside the node.
  for helper in pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv; do
    p="$app/Contents/MacOS/$helper"
    if [ -f "$p" ] && [ ! -L "$p" ] && [ -x "$p" ]; then pass "Contents/MacOS/$helper is an executable file"; else fail "Contents/MacOS/$helper is missing or not an executable file"; fi
  done
  notx=""
  for f in "$app/Contents/Frameworks"/*.dylib "$app/Contents/Frameworks"/.[!.]*.dylib; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    program_file "$f" || notx="$notx $(basename "$f")"
  done
  if [ -z "$notx" ]; then pass "every dylib in Contents/Frameworks is an executable file"; else fail "not executable files in Contents/Frameworks:$notx (package.sh packs each dylib 0755)"; fi
else
  for lang in en zh-Hans zh-Hant; do
    in="Contents/Resources/$lang.lproj"
    if [ "${PILL_I18N_CHINESE:-}" = 1 ]; then
      unsaid=""
      for key in $PURPOSES; do grep -q "^$key = \"[^\"]" "$app/$in/InfoPlist.strings" 2>/dev/null || unsaid="$unsaid $key"; done
      if [ -z "$unsaid" ]; then pass "$in/InfoPlist.strings says why it asks"; else fail "$in/InfoPlist.strings is missing, or does not say:$unsaid"; fi
    elif [ -e "$app/$in" ] || [ -L "$app/$in" ]; then
      fail "$in is there: only a build with PILL_I18N_CHINESE=1 has it"
    else
      pass "no $in"
    fi
  done
fi

if [ "$failed" = 0 ]; then echo "check-macos-app: ok"; else echo "check-macos-app: failed" >&2; fi
[ "$failed" = 0 ]
