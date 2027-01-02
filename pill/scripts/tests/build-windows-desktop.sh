#!/usr/bin/env bash
# Tests of pill/scripts/build-windows-desktop.sh, offline, with stand-ins for
# the Tauri CLI (which writes the bundle's kind into the Pill.exe it packs
# unless told not to, as the real one does) and 7z: an installer passes only
# holding every file as it was built and nothing else, all that is wrong is
# said at once, and nothing is left to publish otherwise. And what the
# uninstaller removes folders with (pill/desktop/windows/installer-hooks.nsh)
# starts no other program; where makensis is, it compiles, and where Wine is
# too, it takes a folder away whole and (Wine 10 or so) leaves what a junction
# or a symbolic link in it leads to.
#
#   bash pill/scripts/tests/build-windows-desktop.sh [--hooks-only]
#
# --hooks-only tests installer-hooks.nsh alone, on Windows itself too, in Git's
# bash (.github/workflows/windows-smoke.yml). PILL_REQUIRE_NSIS_LINKS=1: what is
# skipped where makensis, Wine or Windows' own links are missing fails instead.
set -uo pipefail
case "$*" in '' | --hooks-only) ;; *) echo "usage: build-windows-desktop.sh [--hooks-only]" >&2; exit 2 ;; esac
here="$(cd "$(dirname "$0")/.." && pwd)"
pill="$(cd "$here/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-windows-desktop-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
roaming="" local_="" # an app's data, once hooks_tests has made some
sockets="" # and its sockets' folder, which has another beside it
secrets=() # and its secrets
server="" # another computer's folder, as Wine has it, once hooks_tests has made one
tidy() {
  local secret
  for secret in ${secrets[@]+"${secrets[@]}"}; do cred delete "$secret"; done
  rm -rf ${roaming:+"$roaming"} ${local_:+"$local_"} ${sockets:+"$sockets" "$sockets-2"} ${server:+"$server"} "$tmp"
  # Not there before this test, or not empty.
  [ -z "$sockets" ] || rmdir "${sockets%/*}" "${sockets%/*/*}" 2>/dev/null
}
trap tidy EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
holds() { local name="$1"; shift; if "$@"; then ok "$name"; else bad "$name"; fi; }
says() { if grep -qF -- "$2" "$tmp/out"; then ok "$1"; else bad "$1: '$2' not in: $(cat "$tmp/out")"; fi; }
pe() { python3 -I "$here/tests/fake-pe.py" "$@"; }

# What was asked for and is not here to be tested: left out, unless
# PILL_REQUIRE_NSIS_LINKS=1 says that all of it is.
skip() { if [ "${PILL_REQUIRE_NSIS_LINKS:-}" = 1 ]; then bad "$1 (PILL_REQUIRE_NSIS_LINKS=1)"; else echo "skip $1"; fi; }
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) windows=1 ;; *) windows=0 ;; esac
hooks_tests() {
  local hooks n old links f id kept deep share shared at data key token connected others held had
  # A hidden shell started by an installer is what Microsoft Defender looks for.
  hooks="$pill/desktop/windows/installer-hooks.nsh"
  holds "the installer's hooks start no other program" test -z "$(grep -niE 'cmd\.exe|powershell|ExecShell|ExecWait|nsExec|^[[:space:]]*Exec[[:space:]]|CreateProcess|WinExec|ShellExecute' "$hooks")"
  # makensis on Windows, where a signed installer is packed, finds no file by a path with a slash in it.
  holds "  ... and name the file they pack as Windows does" grep -qxF '!define PILL_FILES_LIST "${__FILEDIR__}\..\resources\pill-files.json"' "$hooks"
  # Its names for what is kept apart from the data are Pill's own, each written once more here.
  holds "  ... name the hub's master key as the hub does" grep -qF 'SERVICE: &str = "pill-hub-master-key";' "$pill/crates/hub/src/keys/os_store.rs"
  holds "  ... and this computer's sign-in as the app does" grep -qF '"pill-desktop-device-token"' "$pill/desktop/src/device_token.rs"
  holds "  ... and its sign-in to another device" grep -qF '"pill-desktop-connected-token"' "$pill/desktop/src/device_token.rs"
  holds "  ... all three of them" test "$(grep -cE '"pill-(hub-master-key|desktop-device-token|desktop-connected-token):\$R1' "$hooks")" = 3
  if command -v makensis >/dev/null 2>&1; then
    n="$tmp/nsis"
    mkdir -p "$n/windows" "$n/resources"
    cp "$hooks" "$n/windows/"; echo '{}' >"$n/resources/pill-files.json"
    # What a program said, in said.txt: the line above its list, then the list.
    cat >"$n/said.nsh" <<'NSI'
!macro SAID UN AT
Function ${UN}said
  FindWindow $R2 "#32770" "" $HWNDPARENT
  GetDlgItem $R3 $R2 1006
  GetDlgItem $R4 $R2 1016
  FileOpen $R5 "${AT}\said.txt" w
  System::Call 'user32::GetWindowTextW(p R3, w .R6, i ${NSIS_MAX_STRLEN})'
  FileWriteUTF16LE /BOM $R5 "$R6$\r$\n"
  SendMessage $R4 ${LVM_GETITEMCOUNT} 0 0 $R7
  System::Call '*(&w${NSIS_MAX_STRLEN})p .R8'
  StrCpy $R9 0
  ${While} $R9 < $R7
    ; LVM_GETITEMTEXTW and its LVITEMW: its text and how long it may be are what is read here.
    System::Call '*(i 0, i 0, i 0, i 0, i 0, p R8, i ${NSIS_MAX_STRLEN}, i 0, p 0, i 0, i 0, i 0, p 0, p 0, i 0)p .R6'
    System::Call 'user32::SendMessageW(p R4, i 0x1073, p R9, p R6)'
    System::Free $R6
    System::Call '*$R8(&w${NSIS_MAX_STRLEN} .R6)'
    FileWriteUTF16LE $R5 "$R6$\r$\n"
    IntOp $R9 $R9 + 1
  ${EndWhile}
  System::Free $R8
  FileClose $R5
FunctionEnd
!macroend
NSI
    # The folder to remove is $PILL_REMOVE. With no /S it shows its window, and writes down what it said.
    cat >"$n/remove.nsi" <<'NSI'
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!include "windows\installer-hooks.nsh"
!include said.nsh
Name remove
OutFile remove.exe
RequestExecutionLevel user
AutoCloseWindow true
Page instfiles
!insertmacro SAID "" "$EXEDIR"
!insertmacro PILL_REMOVE_FOLDER_FUNCTION ""
Section
  StrCpy $INSTDIR $EXEDIR
  SetOutPath $INSTDIR
  !insertmacro NSIS_HOOK_PREINSTALL
  !insertmacro NSIS_HOOK_POSTINSTALL
  ReadEnvStr $R0 PILL_REMOVE
  StrCpy $0 zero
  StrCpy $4 four
  StrCpy $5 five
  Push below
  Push $R0
  Call PillRemoveFolder
  Pop $R1
  ; What was in the registers and on the stack is there after.
  ${If} "$0 $4 $5 $R1" != "zero four five below"
    SetErrorLevel 3
  ${EndIf}
  ${IfNot} ${Silent}
    Call said
  ${EndIf}
SectionEnd
NSI
    # Gives a file or folder any name at all.
    cat >"$n/rename.nsi" <<'NSI'
Unicode true
Name rename
OutFile rename.exe
RequestExecutionLevel user
SilentInstall silent
Section
  ReadEnvStr $0 PILL_FROM
  ReadEnvStr $1 PILL_TO
  System::Call 'kernel32::MoveFileW(w r0, w r1)'
SectionEnd
NSI
    # Writes, reads or deletes the secret $PILL_SECRET, for this sign-in to
    # Windows alone. It ends with 4 where there is none of that name.
    cat >"$n/cred.nsi" <<'NSI'
Unicode true
!include LogicLib.nsh
Name cred
OutFile cred.exe
RequestExecutionLevel user
SilentInstall silent
Section
  ReadEnvStr $0 PILL_SECRET
  ReadEnvStr $1 PILL_DO
  ${If} $1 == "write"
    System::Call '*(&w1024 r0)p .r2'
    System::Call '*(i 0, i 1, p r2, p 0, i 0, i 0, i 4, p r2, i 1, i 0, p 0, p 0, p 0)p .r3'
    System::Call 'advapi32::CredWriteW(p r3, i 0) i .r4 ?e'
  ${ElseIf} $1 == "read"
    System::Call 'advapi32::CredReadW(w r0, i 1, i 0, *p .r3) i .r4 ?e'
  ${Else}
    System::Call 'advapi32::CredDeleteW(w r0, i 1, i 0) i .r4 ?e'
  ${EndIf}
  Pop $5
  ${If} $4 == "1"
    SetErrorLevel 0
  ${ElseIf} $5 = 1168 ; ERROR_NOT_FOUND
    SetErrorLevel 4
  ${Else}
    SetErrorLevel 5
  ${EndIf}
SectionEnd
NSI
    # Has the file $PILL_HOLD open, so that none can delete it, for as long as there is a file hold.on.
    # Not one named hold: to Git's bash on Windows that is hold.exe, which it would empty.
    cat >"$n/hold.nsi" <<'NSI'
Unicode true
!include LogicLib.nsh
Name hold
OutFile hold.exe
RequestExecutionLevel user
SilentInstall silent
Section
  ReadEnvStr $0 PILL_HOLD
  FileOpen $1 $0 a
  ${IfNot} ${Errors}
    FileOpen $2 "$EXEDIR\held" w
    FileClose $2
    ${For} $3 1 1000
      ${IfNot} ${FileExists} "$EXEDIR\hold.on"
        ${ExitFor}
      ${EndIf}
      Sleep 100
    ${Next}
    FileClose $1
  ${EndIf}
SectionEnd
NSI
    # Makes the socket $PILL_SOCKET, and leaves it as a node that was killed does.
    cat >"$n/socket.nsi" <<'NSI'
Unicode true
Name socket
OutFile socket.exe
RequestExecutionLevel user
SilentInstall silent
Section
  ReadEnvStr $0 PILL_SOCKET
  System::Alloc 512
  Pop $1
  System::Call 'ws2_32::WSAStartup(i 0x202, p r1)'
  System::Call 'ws2_32::socket(i 1, i 1, i 0) p .r2' ; AF_UNIX, SOCK_STREAM
  System::Call '*(&i2 1, &m108 r0)p .r3'
  System::Call 'ws2_32::bind(p r2, p r3, i 110) i .r4'
  StrCmp $4 0 +2
  SetErrorLevel 1
SectionEnd
NSI
    # An uninstaller that does what Tauri's does (its tauri-bundler's
    # installer.nsi, word for word) between the hooks. BOX is what it calls its
    # box's state. The installer says where the app's data goes.
    cat >"$n/uninstall.nsi" <<'NSI'
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!include "windows\installer-hooks.nsh"
!include said.nsh
!define BUNDLEID "${ID}"
!define MANUKEY "Software\${ID}"
!define MANUPRODUCTKEY "${MANUKEY}\Pill"
Name uninstall
OutFile uninstall-setup.exe
RequestExecutionLevel user
SilentInstall silent
UninstPage instfiles
!insertmacro SAID un. "$INSTDIR\.."
Var UpdateMode
Var ${BOX}
Section
  SetShellVarContext current
  StrCpy $INSTDIR "$EXEDIR\Pill"
  SetOutPath $INSTDIR
  !insertmacro NSIS_HOOK_PREINSTALL
  !insertmacro NSIS_HOOK_POSTINSTALL
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr SHCTX "${MANUPRODUCTKEY}" "" $INSTDIR
  FileOpen $0 "$EXEDIR\places.txt" w
  FileWrite $0 "$APPDATA$\n$LOCALAPPDATA$\n"
  FileClose $0
SectionEnd
Function un.onInit
  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
  ${GetOptions} $CMDLINE "/DELETEAPPDATA" $${BOX}
  ${IfNot} ${Errors}
    StrCpy $${BOX} 1
  ${EndIf}
FunctionEnd
Section Uninstall
  !insertmacro NSIS_HOOK_PREUNINSTALL
  ${If} $${BOX} = 1
  ${AndIf} $UpdateMode <> 1
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
    SetShellVarContext current
    RmDir /r "$APPDATA\${BUNDLEID}"
    RmDir /r "$LOCALAPPDATA\${BUNDLEID}"
  ${EndIf}
  !insertmacro NSIS_HOOK_POSTUNINSTALL
  ${IfNot} ${Silent}
    Call un.said
  ${EndIf}
  SetAutoClose true
SectionEnd
NSI
    if (cd "$n" && for f in remove rename cred hold socket; do makensis -V2 "$f.nsi" || exit 1; done) >"$tmp/out" 2>&1; then ok "makensis compiles them"; else bad "makensis: $(cat "$tmp/out")"; fi
    # Of this test alone: on Windows it is among the person's own apps' data.
    # A name with capitals, and more than ASCII: the sockets' folder is named by it in small letters.
    id="dev.pill.Hooks-Test.Ünï.$$"
    export LC_ALL=C.UTF-8
    if (cd "$n" && makensis -V2 -DID="$id" -DBOX=DeleteAppDataCheckboxState uninstall.nsi) >"$tmp/out" 2>&1; then ok "  ... and in an uninstaller as Tauri's"; else bad "makensis, an uninstaller as Tauri's: $(cat "$tmp/out")"; fi
    if (cd "$n" && makensis -V2 -DID="$id" -DBOX=Renamed uninstall.nsi) >"$tmp/out" 2>&1; then bad "an uninstaller whose box Tauri names otherwise is made"; else says "  ... but in none whose box Tauri names otherwise" DeleteAppDataCheckboxState; fi
    if [ ! -f "$n/socket.exe" ] || [ ! -f "$n/uninstall-setup.exe" ]; then
      skip "what the hooks remove: nothing was compiled"
    elif [ "$windows" = 1 ] || command -v wine >/dev/null 2>&1; then
      export WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml="
      # Windows' own programs, on Windows itself or in Wine. Git's bash would
      # take an argument like /d for a path, and write it as Windows has it.
      if [ "$windows" = 1 ]; then
        win() { cygpath -w "$1"; }
        run() { MSYS2_ARG_CONV_EXCL='*' timeout 120 "$@" >/dev/null 2>&1; }
      else
        win() { printf 'Z:%s' "$1" | tr / '\\'; }
        run() { timeout 120 wine "$@" >/dev/null 2>&1; }
      fi
      remove() { (cd "$n" && PILL_REMOVE="$(win "$1")" run ./remove.exe /S); }
      # The same with its window shown: what it said is in $tmp/said, as Windows names folders.
      remove_saying() { rm -f "$n/said.txt"; (cd "$n" && PILL_REMOVE="$(win "$1")" run ./remove.exe) && read_said; }
      read_said() {
        [ ! -f "$n/said.txt" ] || iconv -f UTF-16 -t UTF-8 "$n/said.txt" | tr -d '\r' >"$tmp/said"
      }
      listed() { # name how-many-times grep-option text
        local got; got="$(sed 1d "$tmp/said" | grep -c "$3" -- "$4")"
        if [ "$got" = "$2" ]; then ok "$1"; else bad "$1: $got of '$4' in: $(cat "$tmp/said")"; fi
      }
      # Windows' own links, which Wine makes from 10 or so on: a Unix one is no
      # link to it (a file's reads as the file it leads to).
      link() { run cmd /d /c mklink "$@"; }
      old="$n/app/.Pill Ünï.pill-old"
      mkdir -p "$old/a/b/c" "$old/empty" "$old/z" "$n/kept/deep"
      echo x | tee "$old/1" "$old/a/2" "$old/a/b/c/3.txt" "$old/a/b/c/.hidden" "$old/z/4 \$INSTDIR" "$n/kept/deep/file" "$n/app/beside" >/dev/null
      chmod a-w "$old/a/2" "$old/a/b/c/3.txt"
      if [ "$windows" = 1 ]; then
        for f in "$old/a/2" "$old/a/b/c/3.txt"; do holds "a file made read-only, as Windows has it" run attrib +R "$(win "$f")"; done
      fi
      links=1
      link /J "$(win "$old/a/junction")" "$(win "$n/kept")" && link /D "$(win "$old/zz-link")" "$(win "$n/kept")" \
        && link "$(win "$old/a/b/link")" "$(win "$n/kept/deep/file")" && link /J "$(win "$n/app/link")" "$(win "$n/kept")" || links=0
      # Said to be made is not made: each is there, by whatever name Wine gives it.
      [ -n "$(compgen -G "$old/a/junction*")" ] && [ -n "$(compgen -G "$old/zz-link*")" ] && [ -n "$(compgen -G "$old/a/b/link*")" ] && [ -n "$(compgen -G "$n/app/link*")" ] || links=0
      holds "a folder is removed, its registers put back" remove "$old"
      holds "  ... with all in it" test ! -e "$old"
      holds "  ... nothing beside it" test -f "$n/app/beside"
      if [ "$links" = 1 ]; then
        holds "  ... and nothing the links in it lead to" test -f "$n/kept/deep/file"
        holds "a link to a folder is left alone" remove "$n/app/link"
        holds "  ... it" test -n "$(compgen -G "$n/app/link*")"
        holds "  ... and what it leads to" test -f "$n/kept/deep/file"
      else
        skip "links in it: this Wine makes none"
      fi
      holds "a folder that is not there" remove "$n/app/none"

      # Names Windows' usual rules for a path refuse, or take for another's.
      old="$n/app/.names.pill-old" deep="$n/app/.names.pill-old/long"
      for f in 1 2 3 4 5 6; do deep="$deep/$(printf "$f%.0s" $(seq 60))"; done
      mkdir -p "$deep" "$old/pair"; echo x >"$deep/file"
      # By cmd.exe and the whole path as it is, which makes each by the name it is given.
      as_is() { printf '\\\\?\\%s' "$(win "$1")"; }
      if [ "$windows" = 1 ]; then run cmd /d /c "echo x>$(as_is "$old/nul")"; else echo x >"$old/nul"; fi
      holds "a folder with a path of over 260 characters, and a file named nul" test "${#deep}" -gt 360 -a -n "$(find "$old" -maxdepth 1 -name 'nul*')"
      if [ "$links" = 1 ]; then
        mkdir "$old/pair/X"; echo x >"$old/pair/X/file"
        link /J "$(win "$old/pair/Y")" "$(win "$n/kept")"
        (cd "$n" && PILL_FROM="$(as_is "$old/pair/Y")" PILL_TO="$(as_is "$old/pair/X") " run ./rename.exe)
        holds "  ... and a folder X beside a link whose name is X and a space" test "$(find "$old/pair" -mindepth 1 -maxdepth 1 | wc -l | tr -d ' ')" = 2
      fi
      holds "  ... is removed" remove "$old"
      holds "  ... with all in it" test ! -e "$old"
      [ "$links" = 0 ] || holds "  ... and nothing the link led to" test -f "$n/kept/deep/file"
      # Another computer's folder, which a company may keep %APPDATA% in.
      if [ "$windows" = 1 ]; then # this one's, by its share
        shared="$old" share="$(win "$old")"; share="\\\\localhost\\${share%%:*}\$${share#*:}"
      else # Wine has \\server\share beside its drives, at unc/server/share
        server="${WINEPREFIX:-$HOME/.wine}/dosdevices/unc/pill-hooks-test-$$"
        shared="$server/share/names" share="\\\\${server##*/}\\share\\names"
      fi
      by_share() { (cd "$n" && PILL_REMOVE="$share" run ./remove.exe "$@"); }
      deep="$shared${deep#"$old"}"
      mkdir -p "$deep"; echo x >"$deep/file"
      if by_share /S && [ -e "$shared" ] && ! run cmd /d /c dir "$share"; then
        skip "a folder on a share: this computer shares no disk"
      else
        holds "a folder on a share is removed, with all in it" test ! -e "$shared"
        mkdir -p "$shared/a/b"; rm -f "$n/said.txt"
        holds "  ... and with the window shown" by_share
        read_said
        if [ -f "$n/said.txt" ]; then
          listed "  ... its list has it" 1 -xF "Remove folder: $share"
          holds "  ... the line above, a folder in it by the share's name too" test "$(head -n 1 "$tmp/said")" = "Remove folder: $share\\a\\b"
        else
          skip "what it says of a share: it has no window here"
        fi
      fi
      rm -rf "$shared" ${server:+"$server"}

      # What it says as it goes.
      mkdir -p "$old/a/b"; echo x | tee "$old/1" "$old/a/b/2" >/dev/null
      holds "a folder is removed with the window shown" remove_saying "$old"
      if [ -f "$n/said.txt" ]; then
        at="$(win "$old")"
        listed "  ... its list has it, once" 1 -xF "Remove folder: $at"
        listed "  ... and none of the folders in it" 0 -F "$at\\a"
        holds "  ... which the line above named in turn" test "$(head -n 1 "$tmp/said")" = "Remove folder: $at\\a\\b"
        if [ "$links" = 1 ]; then
          holds "a link is left alone with the window shown" remove_saying "$n/app/link"
          listed "  ... and said to be one" 1 -xF "Skipped: $(win "$n/app/link") (link)"
        fi
      else
        skip "what it says: it has no window here"
      fi

      # The box for the app's data, in an uninstaller as Tauri's.
      if [ "$windows" = 1 ]; then unix() { cygpath -u "$1"; }; else unix() { winepath -u "$1" 2>/dev/null; }; fi
      cred() { (cd "$tmp/nsis" && PILL_DO="$1" PILL_SECRET="$2" run ./cred.exe); }
      install_it() { (cd "$n" && run ./uninstall-setup.exe); }
      # _?= has it run where it is, and not from a copy it does not wait for.
      uninstall_it() { (cd "$n" && run ./Pill/uninstall.exe /S "$@" "_?=$(win "$n/Pill")"); }
      uninstall_saying() { rm -f "$n/said.txt"; (cd "$n" && run ./Pill/uninstall.exe "$@" "_?=$(win "$n/Pill")") && read_said; }
      holds "an app is installed" install_it
      roaming="$(unix "$(sed -n 1p "$n/places.txt" | tr -d '\r')")/$id" local_="$(unix "$(sed -n 2p "$n/places.txt" | tr -d '\r')")/$id"
      case "$roaming$local_" in /*"/$id"/*"/$id") ;; *) bad "where the app's data goes: '$roaming' and '$local_'"; roaming="" local_=""; return ;; esac
      kept="$n/kept/deep/file"
      mkdir -p "$roaming/hub/node/homes" "$local_/EBWebView"
      echo x | tee "$roaming/hub/record" "$roaming/hub/node/homes/a" "$local_/EBWebView/b" >/dev/null
      if [ "$links" = 1 ]; then
        holds "  ... with links in its data" link /J "$(win "$roaming/hub/node/homes/skills")" "$(win "$n/kept")"
        holds "  ... in both folders" link /J "$(win "$local_/EBWebView/moved")" "$(win "$n/kept")"
      fi
      # And what Pill keeps of it elsewhere: its secrets, and the folder of its VMs' sockets.
      data="$(sed -n 1p "$n/places.txt" | tr -d '\r')\\$id"
      key="pill-hub-master-key:$data\\hub" token="pill-desktop-device-token:$data" connected="pill-desktop-connected-token:$data"
      # Other data folders', whose names begin or end as this one's do.
      others=("pill-hub-master-key:$data-2\\hub" "pill-desktop-device-token:$data-2" "pill-desktop-connected-token:$data-2" "pill-hub-master-key:$data")
      at="$data\\hub\\local-node\\data"
      at="$(printf %s "${at,,}" | sha256sum | cut -c1-12)"
      f="$(dirname "$local_")/Pill"
      had=0; [ ! -e "$f" ] || had=1
      sockets="$f/s/$at" secrets=("$key" "$token" "$connected" "${others[@]}")
      apart() {
        local secret
        mkdir -p "$sockets/e" "$sockets/g/vm-000000000001" "$sockets/n" "$sockets-2"
        echo x >"$sockets-2/x.s"
        for secret in "${secrets[@]}"; do cred write "$secret" || return 1; done
      }
      has() { cred read "$1"; }
      gone() { cred read "$1"; [ "$?" = 4 ]; }
      others_stay() {
        local secret
        for secret in "${others[@]}"; do has "$secret" || return 1; done
        [ -f "$sockets-2/x.s" ]
      }
      holds "  ... and its secrets and sockets' folder, with another's beside them" apart
      if (cd "$n" && PILL_SOCKET="$(win "$sockets/x.s")" run ./socket.exe); then ok "  ... and a socket in it"
      elif [ "$windows" = 1 ]; then bad "  ... and a socket in it"
      else echo x >"$sockets/x.s"; fi # Wine makes none before 11
      holds "it is uninstalled, its data not asked for" uninstall_it
      holds "  ... which stays" test -f "$roaming/hub/record" -a -f "$local_/EBWebView/b"
      holds "  ... with the hub's master key" has "$key"
      holds "  ... this computer's sign-in" has "$token"
      holds "  ... its sign-in to another device" has "$connected"
      holds "  ... and the sockets' folder" test -n "$(find "$sockets" -name x.s)" -a -d "$sockets/g/vm-000000000001"
      holds "  ... and the key that says where it was" run reg query "HKCU\\Software\\$id"
      holds "an update's uninstaller" uninstall_it /UPDATE /DELETEAPPDATA
      holds "  ... leaves it too" test -f "$roaming/hub/record" -a -f "$local_/EBWebView/b"
      holds "  ... with the hub's master key" has "$key"
      holds "  ... this computer's sign-in" has "$token"
      holds "  ... its sign-in to another device" has "$connected"
      holds "  ... and the sockets' folder" test -d "$sockets/g/vm-000000000001"
      holds "it is uninstalled with its data" uninstall_it /DELETEAPPDATA
      holds "  ... which is gone" test ! -e "$roaming" -a ! -e "$local_"
      holds "  ... and its key too" test -z "$(run reg query "HKCU\\Software\\$id" && echo there)"
      [ "$links" = 0 ] || holds "  ... and nothing the links in it led to" test -f "$kept"
      holds "  ... nor the hub's master key left" gone "$key"
      holds "  ... nor this computer's sign-in" gone "$token"
      holds "  ... nor its sign-in to another device" gone "$connected"
      holds "  ... nor the sockets' folder" test ! -e "$sockets"
      holds "  ... and nothing of another data folder's" others_stay

      # A file in use keeps part of the hub's data, which its key alone can read.
      mkdir -p "$roaming/hub/node"; echo x | tee "$roaming/hub/record" "$roaming/hub/node/a" >/dev/null
      : >"$n/hold.on"
      # By the name Windows has for it: Wine's own for it has a second colon, which NSIS takes out.
      (cd "$n" && PILL_HOLD="$data\\hub\\record" run ./hold.exe) &
      held=$!
      for f in $(seq 100); do [ ! -e "$n/held" ] || break; sleep 0.1; done
      holds "data with a file of the hub's in use" test -e "$n/held"
      holds "  ... and its secrets" apart
      holds "  ... is uninstalled" uninstall_it /DELETEAPPDATA
      holds "  ... but for that file" test -f "$roaming/hub/record" -a ! -e "$roaming/hub/node"
      holds "  ... and the hub's master key" has "$key"
      holds "  ... and this computer's sign-in to it" has "$token"
      holds "  ... and its sign-in to another device" has "$connected"
      holds "  ... with the sockets' folder gone" test ! -e "$sockets"
      rm -f "$n/hold.on"; wait "$held"
      holds "  ... and uninstalled again, the file in use no more" uninstall_it /DELETEAPPDATA
      holds "  ... nothing of it is left" test ! -e "$roaming"
      holds "  ... nor the hub's master key" gone "$key"
      holds "  ... nor this computer's sign-in" gone "$token"
      holds "  ... nor its sign-in to another device" gone "$connected"

      # Removed by hand before, folder and all.
      holds "secrets of data that is there no more" apart
      holds "  ... with its app uninstalled" uninstall_it /DELETEAPPDATA
      holds "  ... go: the hub's master key" gone "$key"
      holds "  ... this computer's sign-in" gone "$token"
      holds "  ... its sign-in to another device" gone "$connected"
      holds "  ... and the sockets' folder" test ! -e "$sockets"
      holds "  ... and nothing of another data folder's" others_stay
      if [ "$links" = 1 ]; then
        mkdir -p "$roaming"
        holds "a hub's folder that is a link" link /J "$(win "$roaming/hub")" "$(win "$n/kept")"
        holds "  ... with its secrets" apart
        holds "  ... and its app uninstalled" uninstall_it /DELETEAPPDATA
        holds "  ... is gone itself" test ! -e "$roaming"
        holds "  ... and not what it leads to" test -f "$kept"
        holds "  ... and keeps the hub's master key" has "$key"
        holds "  ... and this computer's sign-in to it" has "$token"
        holds "  ... and its sign-in to another device" has "$connected"

        mkdir -p "$n/kept-sockets"; echo x >"$n/kept-sockets/file"
        holds "a sockets' folder that is a link" link /J "$(win "$sockets")" "$(win "$n/kept-sockets")"
        holds "  ... with its app uninstalled" uninstall_it /DELETEAPPDATA
        holds "  ... is not gone into" test -f "$n/kept-sockets/file"
        holds "  ... and is there still, to be taken away" run cmd /d /c rmdir "$(win "$sockets")"
        holds "data that is itself a link, with its secrets" apart
        holds "  ... a link" link /J "$(win "$roaming")" "$(win "$n/kept")"
        holds "  ... with its app uninstalled" uninstall_it /DELETEAPPDATA
        holds "  ... is not gone into" test -f "$kept"
        holds "  ... and keeps the hub's master key" has "$key"
        holds "  ... this computer's sign-in" has "$token"
        holds "  ... its sign-in to another device" has "$connected"
        holds "  ... and the sockets' folder" test -d "$sockets"
        # The uninstaller has words of its own, and its other folder is gone already.
        mkdir -p "$local_/a"
        holds "  ... and again, with the window shown" uninstall_saying /DELETEAPPDATA
        if [ -f "$n/said.txt" ]; then
          listed "  ... which says it is a link" 1 -xF "Skipped: $(sed -n 1p "$n/places.txt" | tr -d '\r')\\$id (link)"
          listed "  ... and what it removed" 1 -xF "Remove folder: $(sed -n 2p "$n/places.txt" | tr -d '\r')\\$id"
        else
          skip "what the uninstaller says: it has no window here"
        fi
        # By Windows' own call: Wine keeps a link under another name than its own.
        holds "  ... and is there still, to be taken away" run cmd /d /c rmdir "$(win "$roaming")"
      fi
      # The last of the sockets' folders takes those it is in with it.
      rm -rf "$sockets-2"; mkdir -p "$sockets"
      holds "the last data folder's sockets" uninstall_it /DELETEAPPDATA
      if [ "$had" = 0 ]; then holds "  ... go with the folders they are in" test ! -e "${sockets%/*/*}"
      else holds "  ... go" test ! -e "$sockets"; fi # Pill is on this computer, and keeps its own
    else
      skip "what the hooks remove: no Wine here"
    fi
  else
    skip "compiling the installer's hooks: no makensis here"
  fi
}
if [ "$#" -gt 0 ]; then
  hooks_tests
  echo "$passed passed, $failed failed"
  [ "$failed" -eq 0 ]
  exit
fi

# --- What the script Tauri makes removes whole (check-nsis-removes.py). ---
script="$tmp/script"
two='    RmDir /r "$APPDATA\${BUNDLEID}"
    RmDir /r "$LOCALAPPDATA\${BUNDLEID}"'
hooks="$pill/desktop/windows/installer-hooks.nsh"
removes() { # name exit-code installer.nsi an-include [the-hooks]
  local got=0
  rm -rf "$script"; mkdir -p "$script/pages/more"
  printf '%s\n' "$3" >"$script/installer.nsi"; printf "${BOM:-}%s\n" "$4" >"$script/pages/more/x.nsh"
  python3 -I "$here/check-nsis-removes.py" "$script" "${5:-$hooks}" >"$tmp/out" 2>&1 || got=$?
  if [ "$got" = "$2" ]; then ok "$1"; else bad "$1: exit $got, not $2: $(cat "$tmp/out")"; fi
}
removes "a script that removes the two folders whole" 0 "$two" '; RMDir /r "$INSTDIR"
RMDir "$INSTDIR\r" ; not /rare
RMDir /REBOOTOK "$INSTDIR"'
removes "  ... with Windows' line ends" 0 "$(printf '%s\n' "$two" | sed 's/$/\r/')" ''
removes "  ... and another, in a file it includes" 1 "$two" 'RMDir /r "$INSTDIR"'
says "  ... said" 'RMDir /r "$INSTDIR"; RmDir /r "$APPDATA'
BOM='\357\273\277' removes "  ... on its first line, after a BOM" 1 "$two" 'RMDir /r "$INSTDIR"'
removes "  ... its /r last" 1 "$two" 'rmdir "$INSTDIR" /R'
removes "  ... or in quotes" 1 "$two" 'RMDir "/r" "$INSTDIR"'
removes "  ... or on the next line" 1 "$two" 'RMDir \
  /r "$INSTDIR"'
removes "  ... one of the two again" 1 "$two" 'RmDir /r "$APPDATA\${BUNDLEID}"'
# Wherever it is in its line, and by whatever name.
removes "  ... or after a comment in its line" 1 "$two" '/* all of it */ RMDir /r "$INSTDIR"'
says "  ... said" '/* all of it */ RMDir /r "$INSTDIR"; RmDir /r "$APPDATA'
removes "  ... or after one that began lines before" 1 "$two" '/* all
; of */ RMDir /r "$INSTDIR"'
removes "  ... or with one among its words" 1 "$two" 'RMDir /* all of it */ /r "$INSTDIR"'
removes "  ... or in an \${IfThen}" 1 "$two" '${IfThen} $0 == 1 ${|} RMDir /r "$INSTDIR" ${|}'
says "  ... said" '${IfThen} $0 == 1 ${|} RMDir /r "$INSTDIR" ${|}; RmDir'
removes "  ... or in a !define" 1 "$two" "!define WIPE 'RMDir /r \"\$INSTDIR\"'"
removes "  ... or in one with its quotes escaped" 1 "$two" '!define /redef WIPE "RMDir $\"/r$\" $INSTDIR"'
removes "  ... or by a name a !define gives it" 1 "$two" '!define WIPE RMDir
${WIPE} /r "$INSTDIR"'
says "  ... said" '${WIPE} /r "$INSTDIR"; RmDir'
removes "  ... or its /r by one, which another holds" 1 "$two" '!define /ifndef ALL /r
!define HOW "/REBOOTOK ${ALL}"
RMDir ${HOW} "$INSTDIR"'
removes "  ... or after a ; that begins no comment" 1 "$two" 'RMDir "/REBOOTOK" /r $INSTDIR;x
StrCpy $0 "; /*"'
removes "  ... or after a comment that says /*" 1 "$two" '; /* not a block
RMDir /r "$INSTDIR"'
removes "one in a comment alone, in a line or in many" 0 "$two" '/* RMDir /r "$INSTDIR" */ RMDir "$INSTDIR"
/* once
RMDir /r "$INSTDIR"
*/ StrCpy $0 1 # RMDir /r "$INSTDIR"
; RMDir \
RMDir /r "$INSTDIR"'
removes "names of a !define that hold none, one of them itself" 0 "$two" '!define A "${B} x"
!define B "${A} RMDir"
!define C /r
${B} "$INSTDIR"
Push ${C}'
# The hooks, which Tauri's script includes from where they are.
{ cat "$hooks"; printf '!macro MORE\n  ${IfThen} $0 == 1 ${|} RMDir /r "$INSTDIR" ${|}\n!macroend\n'; } >"$tmp/more.nsh"
removes "hooks that remove a folder whole" 1 "$two" '' "$tmp/more.nsh"
says "  ... said" 'keeps it from: ${IfThen} $0 == 1 ${|} RMDir /r "$INSTDIR" ${|}; RmDir'
printf '!define WIPE RMDir\n' >"$tmp/more.nsh"
removes "  ... or name what Tauri's script does it by" 1 "$two" '${WIPE} /r "$INSTDIR"' "$tmp/more.nsh"
removes "no hooks" 1 "$two" '' "$tmp/none.nsh"
says "  ... said" "there are no hooks at $tmp/none.nsh to look at"
removes "one alone" 1 'RmDir /r "$APPDATA\${BUNDLEID}"' ''
removes "none" 1 '' ''
says "  ... said" "keeps it from: none"
rm "$script/installer.nsi"
python3 -I "$here/check-nsis-removes.py" "$script" "$hooks" >"$tmp/out" 2>&1 && bad "no script at all" || ok "no script at all"
says "  ... said" "Tauri left no installer.nsi in $script to look at"

# A repository of its own: the script writes into desktop/.
repo="$tmp/repo"
target=x86_64-pc-windows-msvc
mkdir -p "$repo/pill/scripts" "$repo/pill/desktop/windows" "$repo/pill/desktop/binaries" "$repo/pill/desktop/lib" "$repo/pill/packaging" "$tmp/bin/cua" "$tmp/bin/lib" "$tmp/app/assets" "$tmp/tools"
cp "$here/build-windows-desktop.sh" "$here/check-windows-crt.py" "$here/check-nsis-removes.py" "$here/windows-files-list.py" "$repo/pill/scripts/"
cp "$pill/desktop/tauri.windows.conf.json" "$repo/pill/desktop/"
cp "$pill/desktop/windows/"*.nsh "$repo/pill/desktop/windows/"
cp -R "$pill/desktop/chinese" "$repo/pill/desktop/chinese"
cp "$pill/packaging/WRITTEN_OFFER.txt" "$repo/pill/packaging/"
# What an earlier build left: neither is packed, and neither stays.
echo old >"$repo/pill/desktop/binaries/pill-old-$target.exe"; echo old >"$repo/pill/desktop/lib/old.dll"
for f in LICENSE NOTICE THIRD_PARTY_NOTICES.md pill/packaging/cua-driver.LICENSE pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md; do
  echo "text of $f" >"$repo/$f"
done
for plugin in sendblue linq photon whatsapp telegram; do
  mkdir -p "$repo/pill/plugins/$plugin/tests"
  echo "{\"id\":\"$plugin\"}" >"$repo/pill/plugins/$plugin/pill-plugin.json"
  echo test >"$repo/pill/plugins/$plugin/tests/t"
done
echo '<html>' >"$tmp/app/index.html"; echo js >"$tmp/app/assets/a.js"
while IFS= read -r name; do
  name="${name#binaries/}"
  to="$tmp/bin/$name.exe"
  [ "$name" != cua-driver ] || to="$tmp/bin/cua/cua-driver.exe"
  # As the real ones: each says it is Pill's and of this release, but Cua's own.
  says=(--says "CompanyName=Pill Technologies OÜ" --says ProductName=Pill --says "FileDescription=Pill $name" --says FileVersion=1.2.3.0 --says ProductVersion=1.2.3 --says "OriginalFilename=$name.exe")
  [ "$name" != cua-driver ] || says=()
  pe "$to" ${says[@]+"${says[@]}"} KERNEL32.dll; echo "$name" >>"$to"
done < <(jq -r '.bundle.externalBin[]' "$repo/pill/desktop/tauri.windows.conf.json")
for f in krun.dll libkrunfw.dll; do pe "$tmp/bin/$f" KERNEL32.dll; echo "$f" >>"$tmp/bin/$f"; done
for f in lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt; do echo "text of $f" >"$tmp/bin/$f"; done

# cargo: `cargo tauri build ...` in desktop/. $CHANGE is run in the folder the
# installer is unpacked to, with what a bad bundler would do.
cat >"$tmp/tools/cargo" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
echo "$*" >"$FAKE/args"
echo "${PILL_DESKTOP_RELEASES_BASE:-none}" >"$FAKE/base"
# Every --config over the one before, as Tauri merges them.
confs=(tauri.windows.conf.json)
while IFS= read -r conf; do confs+=("$conf"); done < <(printf '%s\n' "$@" | sed -n '/^--config$/{n;p;}')
jq -s 'reduce .[1:][] as $more (.[0]; . * $more)' "${confs[@]}" >"$FAKE/conf.json"
# Tauri reads each language's file from the app's folder.
while IFS= read -r from; do [ -f "$from" ] || { echo "no language file $from" >&2; exit 1; }; done < <(jq -r '.bundle.windows.nsis.customLanguageFiles // {} | .[]' "$FAKE/conf.json")
# As tauri-build does: every resource is there before anything is built.
while IFS= read -r from; do [ -e "$from" ] || { echo "no resource $from" >&2; exit 1; }; done < <(jq -r '.bundle.resources | keys[]' "$FAKE/conf.json")
rel=target/x86_64-pc-windows-msvc/release
rm -rf "$FAKE/held"; mkdir -p "$rel/bundle/nsis" "$FAKE/held/\$PLUGINSDIR"
# What it says of itself is the configuration's, as tauri-build has it.
says=(--says "CompanyName=$(jq -r '.bundle.publisher // "pill"' "$FAKE/conf.json")" --says ProductName=Pill --says FileDescription=Pill)
version="${SHELL_VERSION:-$(jq -r .version "$FAKE/conf.json")}"
says+=(--says "FileVersion=$version" --says "ProductVersion=$version")
[ -z "${SHELL_SAYS_NOTHING:-}" ] || says=()
python3 -I "$FAKE_PE" "$rel/Pill.exe" ${says[@]+"${says[@]}"} KERNEL32.dll
printf '__TAURI_BUNDLE_TYPE_VAR_UNK' >>"$rel/Pill.exe"
case " $* " in
  *" --no-binary-patching "*) cp "$rel/Pill.exe" "$FAKE/held/Pill.exe" ;;
  *) sed 's/__TAURI_BUNDLE_TYPE_VAR_UNK/__TAURI_BUNDLE_TYPE_VAR_NSS/' "$rel/Pill.exe" >"$FAKE/held/Pill.exe" ;;
esac
[ -n "${NO_HOOK:-}" ] || sh -c "$(jq -r .build.beforeBundleCommand "$FAKE/conf.json")"
grep -q 'File "/oname=pill-files.part.json"' "$(jq -r .bundle.windows.nsis.installerHooks "$FAKE/conf.json")"
[ -n "${NO_SCRIPT:-}" ] || mkdir -p "$rel/nsis/x64"
[ -n "${NO_SCRIPT:-}" ] || printf '%s\n' '  RMDir "$INSTDIR"' '  RMDir /REBOOTOK "$INSTDIR\app"' '    RmDir /r "$APPDATA\${BUNDLEID}"' '    RmDir /r "$LOCALAPPDATA\${BUNDLEID}"' ${REMOVES:+"$REMOVES"} >"$rel/nsis/x64/installer.nsi"
cp resources/pill-files.json "$FAKE/held/pill-files.part.json"
for f in binaries/*; do n="${f##*/}"; cp "$f" "$FAKE/held/${n%-x86_64-pc-windows-msvc.exe}.exe"; done
while IFS=$'\t' read -r from to; do
  mkdir -p "$FAKE/held/$(dirname "$to/x")"
  case "$from" in
    */) cp -R "$from." "$FAKE/held/$to" ;;
    *) rmdir "$FAKE/held/$to"; cp "$from" "$FAKE/held/$to" ;;
  esac
done < <(jq -r '.bundle.resources | to_entries[] | "\(.key)\t\(.value)"' "$FAKE/conf.json")
python3 -I "$FAKE_PE" "$FAKE/held/uninstall.exe" KERNEL32.dll
python3 -I "$FAKE_PE" "$FAKE/held/\$PLUGINSDIR/System.dll" KERNEL32.dll
(cd "$FAKE/held" && eval "${CHANGE:-:}")
python3 -I "$FAKE_PE" "$rel/bundle/nsis/Pill_1.2.3_x64-setup.exe" KERNEL32.dll
SH
cat >"$tmp/tools/7z" <<'SH'
#!/usr/bin/env bash
for a in "$@"; do case "$a" in -o*) mkdir -p "${a#-o}" && cp -R "$FAKE/held/." "${a#-o}" ;; esac; done
SH
for t in makensis cargo-tauri cargo-xwin; do printf '#!/bin/sh\nexit 1\n' >"$tmp/tools/$t"; done
chmod +x "$tmp/tools/"*

build() { # name exit-code change
  local got=0
  rm -rf "$tmp/dist"
  FAKE="$tmp" FAKE_PE="$here/tests/fake-pe.py" CHANGE="${3:-}" PATH="$tmp/tools:$PATH" \
    env -u PILL_READOBJ REMOVES="${REMOVES:-}" NO_SCRIPT="${NO_SCRIPT:-}" PILL_I18N_CHINESE="${CHINESE:-}" PILL_DESKTOP_RELEASES_BASE="${BASE:-}" PILL_DESKTOP_TEST_BUILD="${TEST_BUILD:-}" NO_HOOK="${NO_HOOK:-}" PILL_SRC_LINK="${SRC_LINK:-}" \
    bash "$repo/pill/scripts/build-windows-desktop.sh" 1.2.3 "$tmp/bin" "$tmp/app" "$tmp/dist" >"$tmp/out" 2>&1 || got=$?
  if [ "$got" = "$2" ]; then ok "$1"; else bad "$1: exit $got, not $2: $(cat "$tmp/out")"; fi
  [ "$2" = 0 ] || holds "  ... nothing to publish" test ! -e "$tmp/dist/pill-desktop-v1.2.3-windows-x86_64.exe"
}

build "an installer holding what was built" 0
holds "  ... under a release's name" test -s "$tmp/dist/pill-desktop-v1.2.3-windows-x86_64.exe"
holds "  ... Tauri told to leave Pill.exe as built" grep -q -- '--no-binary-patching .*-- --locked ' "$tmp/args"
real="$(cd "$repo" && pwd)"
holds "  ... cargo given this checkout" grep -qF -- "-- --locked --manifest-path $real/pill/desktop/Cargo.toml" "$tmp/args"
says "  ... every program of Pill's in it of this version" "$(jq '.bundle.externalBin | length' "$pill/desktop/tauri.windows.conf.json") programs say Pill made them, what they are and their version, 1.2.3"
says "  ... its notices named" "notices/LICENSE notices/LICENSE-cua-driver notices/LICENSE-libkrun notices/LICENSES-pill-vm-net.txt notices/NOTICE notices/NOTICE-libkrun notices/THIRD_PARTY_NOTICES-cua-driver.md notices/THIRD_PARTY_NOTICES.md notices/WRITTEN_OFFER.txt"
holds "  ... the offer of source naming this release" grep -qxF '  Subject: OSS Source Request — Pill 1.2.3' "$tmp/held/notices/WRITTEN_OFFER.txt"
holds "  ... in the words it was given in" cmp -s "$tmp/held/notices/WRITTEN_OFFER.txt" <(sed 's/<RELEASE_VERSION>/1.2.3/' "$pill/packaging/WRITTEN_OFFER.txt")
holds "  ... nothing of an earlier build in it" test ! -e "$tmp/held/pill-old.exe" -a ! -e "$repo/pill/desktop/lib/old.dll"
# The list the app updates itself by: every file but the first list, and how large.
list="$tmp/held/pill-files.json"
holds "  ... its list naming this version" test "$(jq -r .version "$list")" = 1.2.3
(cd "$tmp/held" && find . -type f ! -path './$PLUGINSDIR/*' ! -name pill-files.part.json | sed 's|^\./||' | sort) >"$tmp/there"
holds "  ... and every file in it" cmp -s "$tmp/there" <(jq -r '.files | keys[]' "$list" | sort)
holds "  ... with their sizes" test "$(jq -r '.files["app/assets/a.js"], .files["Pill.exe"]' "$list" | paste -sd' ' -)" = "3 $(wc -c <"$tmp/held/Pill.exe" | tr -d ' ')"
holds "  ... but the two the installer or this makes" test "$(jq -r '.files | to_entries[] | select(.value == null) | .key' "$list" | paste -sd' ' -)" = "pill-files.json uninstall.exe"
NO_HOOK=1 build "a list made before Pill.exe was" 1
says "  ... said" "holds a list made before Pill.exe was"
# The installer's languages: English alone, but where Chinese is asked for.
one_config() { [ "$(grep -o -- '--config' "$tmp/args" | wc -l | tr -d ' ')" = 1 ] && [ "$(jq -c '.bundle.windows.nsis | keys' "$tmp/conf.json")" = '["installMode","installerHooks"]' ]; }
for off in "" 0 true; do
  CHINESE="$off" build "an installer with PILL_I18N_CHINESE='$off'" 0
  holds "  ... in English alone, as ever" one_config
done
CHINESE=1 build "an installer with PILL_I18N_CHINESE=1" 0
holds "  ... in English and both Chineses" test "$(jq -c .bundle.windows.nsis.languages "$tmp/conf.json")" = '["English","TradChinese","SimpChinese"]'
holds "  ... with all else as it was" test "$(jq -c '.bundle.windows.nsis | keys' "$tmp/conf.json")" = '["customLanguageFiles","installMode","installerHooks","languages"]'
# What Tauri's uninstaller removes whole: the two folders the hooks keep it from.
REMOVES='  RMDir /REBOOTOK /r "$INSTDIR"' build "an uninstaller that removes another folder whole" 1
says "  ... said" 'removes other folders whole than installer-hooks.nsh keeps it from: RMDir /REBOOTOK /r "$INSTDIR"'
says "  ... and why it matters" "the uninstaller could remove what is not Pill's (above)"
cp "$repo/pill/desktop/windows/installer-hooks.nsh" "$tmp/aside"; echo '/* all */ RMDir /r "$INSTDIR"' >>"$repo/pill/desktop/windows/installer-hooks.nsh"
build "hooks that remove a folder whole" 1
says "  ... said" 'than installer-hooks.nsh keeps it from: /* all */ RMDir /r "$INSTDIR"'
mv "$tmp/aside" "$repo/pill/desktop/windows/installer-hooks.nsh"
# An earlier build's is there, and is not taken for this one's.
holds "the script of the build before" test -f "$repo/pill/desktop/target/$target/release/nsis/x64/installer.nsi"
NO_SCRIPT=1 build "a Tauri that leaves no installer.nsi" 1
says "  ... said" "Tauri left no installer.nsi in $real/pill/desktop/target/$target/release/nsis/x64 to look at"
# Where an installed app looks for its updates.
holds "  ... the live site, when nothing says otherwise" grep -qx none "$tmp/base"
BASE=https://example.com/feed build "a build that looks elsewhere for updates, not said to be a test" 1
says "  ... said" "PILL_DESKTOP_TEST_BUILD=1 says this is"
for base in https://example.com/feed http://127.0.0.1:8899 http://localhost:8899/a; do
  BASE="$base" TEST_BUILD=1 build "a test build that looks at $base" 0
  holds "  ... does" grep -qxF "$base" "$tmp/base"
done
for base in http://127.0.0.1:80@example.com http://example.com http://127.0.0.1 http://127.0.0.1.example.com:80 https://u@example.com ftp://x 'https://x y'; do
  BASE="$base" TEST_BUILD=1 build "nor ever at $base" 1
done
# The link build-release.sh builds every checkout through.
ln -s "$repo" "$tmp/link"; ln -s "$tmp/bin" "$tmp/other"
SRC_LINK="$tmp/link" build "a build through a link to this checkout" 0
holds "  ... cargo given the link, not where it leads" grep -qF -- "-- --locked --manifest-path $tmp/link/pill/desktop/Cargo.toml" "$tmp/args"
for link in other none; do
  SRC_LINK="$tmp/$link" build "a link that leads elsewhere ($link)" 1
  says "  ... said" "does not lead to this checkout"
done
holds "  ... no plugin's tests in it" test ! -e "$tmp/held/plugins/linq/tests"
build "a Pill.exe Tauri wrote into" 1 'printf x >>Pill.exe'
says "  ... said" "holds another Pill.exe than the one built"
build "another program, a missing notice and a file of its own" 1 'printf x >>pill-node.exe; rm notices/NOTICE-libkrun; echo x >extra.txt; echo x >app/more.js'
says "  ... the program" "holds another pill-node.exe than the one built"
says "  ... the notice" "holds no notices/NOTICE-libkrun"
says "  ... the file" "holds extra.txt, which nothing here put in it"
says "  ... the one deeper in" "holds app/more.js, which nothing here put in it"
says "  ... all counted" "5 wrong in it"
says "  ... the list no longer true of it too" "holds a list that says pill-node.exe is"
build "a program that needs the C runtime's DLLs" 1 'python3 -I "$FAKE_PE" "\$PLUGINSDIR/bad.dll" VCRUNTIME140.dll'
says "  ... said" "needs the C runtime's DLLs (VCRUNTIME140.dll)"
# Who made Pill.exe, and its version: Tauri's to write, and held to all the same.
SHELL_SAYS_NOTHING=1 build "a Pill.exe that says nothing of itself" 1
says "  ... said" "Pill.exe: has no version resource"
SHELL_VERSION=0.0.1 build "a Pill.exe left from another build" 1
says "  ... said" "Pill.exe: says its ProductVersion is '0.0.1', not '1.2.3'"
SHELL_VERSION=1.2.3-redpill.1 build "a prerelease's Pill.exe in a release" 1
says "  ... said" "Pill.exe: says its FileVersion is '1.2.3-redpill.1', not '1.2.3.0'"
conf="$repo/pill/desktop/tauri.windows.conf.json"
cp "$conf" "$tmp/conf.kept"; jq 'del(.bundle.publisher)' "$tmp/conf.kept" >"$conf"
build "a configuration with no publisher" 1
says "  ... said" "Pill.exe: says its CompanyName is 'pill', not 'Pill Technologies OÜ'"
cp "$tmp/conf.kept" "$conf"
cp "$tmp/bin/pill-hub.exe" "$tmp/kept"
pe "$tmp/bin/pill-hub.exe" --says "CompanyName=Pill Technologies OÜ" --says ProductName=Pill --says "FileDescription=Pill Hub" --says FileVersion=0.0.1.0 --says ProductVersion=0.0.1 KERNEL32.dll
build "a program beside it left from another build" 1
says "  ... said" "pill-hub.exe: says its FileVersion is '0.0.1.0', not '1.2.3.0'"
mv "$tmp/kept" "$tmp/bin/pill-hub.exe"
mv "$tmp/bin/pill-vm-krun.exe" "$tmp/kept"
build "a program that was not built" 1
says "  ... named" "pill-vm-krun.exe is not built"
mv "$tmp/kept" "$tmp/bin/pill-vm-krun.exe"
sed -i.bak 's/ --no-binary-patching//' "$repo/pill/scripts/build-windows-desktop.sh"
build "without the flag, Tauri's own patch is caught" 1
says "  ... said" "holds another Pill.exe than the one built"

hooks_tests

echo "$passed passed, $failed failed"
[ "$failed" -eq 0 ]
