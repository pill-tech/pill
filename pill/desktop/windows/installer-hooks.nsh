; What Pill adds to the installer Tauri makes (its NSIS template includes this
; file before anything of its own). build-windows-desktop.sh names it in the
; bundle's configuration and makes the list it packs.

; A file that cannot be written ends the installation: a person is asked to try
; again or to stop, and a silent one (Pill's own update) fails and is undone.
; NSIS would by itself leave the file out and go on to say all went well.
AllowSkipFiles off

; The list of what is put in, first of all: an installation cut short is undone
; by it (pill/desktop/src/shipped.rs). The one that stays, pill-files.json, is
; among the app's own files; this one goes once they are all there. Its path has
; backslashes: makensis on Windows (sign-windows-release.py) finds no file by a
; slash, and on Linux it takes either.
!define PILL_FILES_LIST "${__FILEDIR__}\..\resources\pill-files.json"

!macro NSIS_HOOK_PREINSTALL
  File "/oname=pill-files.part.json" "${PILL_FILES_LIST}"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Delete "$INSTDIR\pill-files.part.json"
  ; The uninstaller speaks the language kept here, and asks for one where none is.
  ; NSIS keeps it as its last page closes, which a silent installation has none
  ; of. Only an installer with Chinese in it (chinese/tauri.windows.json) has a
  ; language to ask for.
  !ifdef LANG_SIMPCHINESE
    WriteRegStr ${MUI_LANGDLL_REGISTRY_ROOT} "${MUI_LANGDLL_REGISTRY_KEY}" "${MUI_LANGDLL_REGISTRY_VALUENAME}" $LANGUAGE
  !endif
!macroend

; "Delete the application data" (the box a person ticks, or /DELETEAPPDATA) is
; done here and not by Tauri, whose RMDir /r empties what a link in those folders
; leads to (https://github.com/tauri-apps/tauri/issues/16323). There are links in
; them: the hub's and the node's data are there, where the node makes junctions
; for the harnesses' homes, and a harness any it likes, to anywhere.
;
; So what was asked is kept before Tauri reads it, which is then told no, and
; done once Tauri is through (NSIS_HOOK_POSTUNINSTALL). Were Tauri to name its
; variable otherwise, this would be a warning alone, and its RMDir /r would run:
; it is an error. And no installer is packed, or signed, whose script has
; another RMDir /r than the two, or whose hooks, these, have one
; (check-nsis-removes.py, which says how far it looks).
!pragma warning error 6000 ; unknown variable/constant
Var PillDeleteAppData

!macro NSIS_HOOK_PREUNINSTALL
  ; Left by an installation a person stopped.
  Delete "$INSTDIR\pill-files.part.json"
  StrCpy $PillDeleteAppData $DeleteAppDataCheckboxState
  StrCpy $DeleteAppDataCheckboxState 0
!macroend

; The longest path NSIS holds whole, and a \* after it (its strings have
; NSIS_MAX_STRLEN characters, the last a NUL).
!define /math PILL_LONGEST_PATH ${NSIS_MAX_STRLEN} - 3
; And the longest that has room for \\?\UNC before it.
!define /math PILL_LONGEST_ROOT ${PILL_LONGEST_PATH} - 8

; Removes the folder PATH with all in it: a folder itself, never a link to one,
; which nothing of Pill's made (a person may have, and it is left as it is). A
; link within it (a junction, a symbolic link) is taken away as a link: RMDir /r
; goes through one, and empties the folder it leads to. By Windows' own calls
; and in this process, no other started. What cannot be removed stays, with the
; folders it is in.
;
; Each path is given to Windows as \\?\ and the whole of it, which it then takes
; as it is. By its usual rules one of 260 characters is refused, "nul" is a
; device in any folder, and a space at the end is dropped: of a folder "X" and a
; link "X " beside it, the link would be taken for the folder, and gone into.
;
; The list of what was done has the folder alone, or that it was passed over for
; a link; the line above it names each folder in it as its turn comes. A line in
; the list for each would be slow where there are many. So would this be in the
; section itself, and not a function: NSIS moves its bar after each step of one.
;
; $1 is the folder being emptied, $2 its search and $3 what that found; $4 is
; how many folders down it is, those above it on the stack with their searches.
; $5 is PATH. UN is un. for an uninstaller's function, and nothing for an
; installer's, which the test of this has.
!macro PILL_REMOVE_FOLDER PATH
  Push "${PATH}"
  Call un.PillRemoveFolder
!macroend

!macro PILL_REMOVE_FOLDER_FUNCTION UN
Function ${UN}PillRemoveFolder
  Exch $5
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  StrCpy $1 $5
  StrCpy $4 0
  System::Call 'kernel32::GetFullPathNameW(w r1, i ${NSIS_MAX_STRLEN}, w .r1, p 0) i .r0'
  ${If} $0 = 0
  ${OrIf} $0 > ${PILL_LONGEST_ROOT}
    StrCpy $1 "" ; no path of any file
  ${Else}
    StrCpy $0 $1 2
    StrCpy $2 $1 4
    ${If} $0 != "\\"
      StrCpy $1 "\\?\$1"
    ${ElseIf} $2 != "\\?\"
    ${AndIf} $2 != "\\.\"
      StrCpy $1 $1 "" 1 ; another computer's: \\server\share is \\?\UNC\server\share
      StrCpy $1 "\\?\UNC$1"
    ${EndIf}
  ${EndIf}
  System::Call 'kernel32::GetFileAttributesW(w r1) i .r0'
  ${If} $0 <> -1 ; INVALID_FILE_ATTRIBUTES
    IntOp $0 $0 & 0x410 ; FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_DIRECTORY
    ${If} $0 = 0x410
      DetailPrint "$(^Skipped)$5 (link)"
    ${ElseIf} $0 = 0x10
      DetailPrint "$(^RemoveFolder)$5"
      FindFirst $2 $3 "$1\*"
      ${Do}
        ${If} $3 == ""
          ; All of it seen: the folder itself, then on with the one it is in.
          FindClose $2
          System::Call 'kernel32::SetFileAttributesW(w r1, i 0x80)' ; FILE_ATTRIBUTE_NORMAL
          System::Call 'kernel32::RemoveDirectoryW(w r1)'
          ${If} $4 = 0
            ${ExitDo}
          ${EndIf}
          Pop $2
          Pop $1
          IntOp $4 $4 - 1
        ${ElseIf} $3 != "."
        ${AndIf} $3 != ".."
          ; A path NSIS has no room for would be cut short, and name another.
          StrLen $0 "$1\$3"
          ${If} $0 < ${PILL_LONGEST_PATH}
            Push $1
            StrCpy $1 "$1\$3"
            System::Call 'kernel32::GetFileAttributesW(w r1) i .r0'
            ${If} $0 <> -1
              IntOp $3 $0 & 0x1 ; FILE_ATTRIBUTE_READONLY
              ${If} $3 <> 0
                System::Call 'kernel32::SetFileAttributesW(w r1, i 0x80)'
              ${EndIf}
              IntOp $0 $0 & 0x410
              ${If} $0 = 0x10
                ; A folder: emptied before the rest of the one it is in.
                StrCpy $0 $1 "" 4
                StrCpy $3 $0 4
                ${If} $3 == "UNC\" ; \\server\share for \\?\UNC\server\share
                  StrCpy $0 $0 "" 3
                  StrCpy $0 "\$0"
                ${EndIf}
                SetDetailsPrint textonly ; for this alone: a System::Call can undo it
                DetailPrint "$(^RemoveFolder)$0"
                SetDetailsPrint both
                Push $2
                IntOp $4 $4 + 1
                FindFirst $2 $3 "$1\*"
                ${Continue}
              ${ElseIf} $0 = 0x410
                System::Call 'kernel32::RemoveDirectoryW(w r1)'
              ${Else}
                System::Call 'kernel32::DeleteFileW(w r1)'
              ${EndIf}
            ${EndIf}
            Pop $1
          ${EndIf}
        ${EndIf}
        FindNext $2 $3
      ${Loop}
    ${EndIf}
  ${EndIf}
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
  Pop $5
FunctionEnd
!macroend
!insertmacro PILL_REMOVE_FOLDER_FUNCTION un.

; What Pill keeps for a data folder outside of it, which goes when that does:
;
; - Three secrets in the Credential Manager, each with the folder it is for in its
;   name: the hub's master key (pill/crates/hub/src/keys/os_store.rs), this
;   computer's own sign-in to the hub, and its sign-in to another device whose
;   Pill it shows (both pill/desktop/src/device_token.rs).
; - The folder of its VMs' sockets, %LOCALAPPDATA%\Pill\s\<12 hex>, named by the
;   node's data folder (pill/crates/node/src/vm/sockets.rs).
;
; Each is looked for by the one name Pill gives it for this folder, made here as
; it is there. Another data folder's may be beside it, and is not touched. Where
; no such name can be made, they stay.

; Whether the folder PATH is a link, in the register OUT: 1, or 0 where it is
; none or is not there.
!macro PILL_IS_LINK PATH OUT
  StrCpy ${OUT} "${PATH}"
  Push ${OUT}
  System::Call 'kernel32::GetFileAttributesW(w s) i .s'
  Pop ${OUT}
  ${If} ${OUT} <> -1 ; INVALID_FILE_ATTRIBUTES
    IntOp ${OUT} ${OUT} & 0x400 ; FILE_ATTRIBUTE_REPARSE_POINT
    ${If} ${OUT} <> 0
      StrCpy ${OUT} 1
    ${EndIf}
  ${Else}
    StrCpy ${OUT} 0
  ${EndIf}
!macroend

; Room for the longest of those names after the path of %APPDATA%: cut short, it
; would be another's.
!define /math PILL_LONGEST_APPDATA ${NSIS_MAX_STRLEN} - 200

; Takes them away for the data folder %APPDATA%\ID, which was a folder itself
; and has been removed, or as much of it as would go. HUB_LINKED: whether the
; hub's in it was a link. Changes $R0 to $R6.
!macro PILL_REMOVE_KEPT_APART ID HUB_LINKED
  Push "${HUB_LINKED}"
  Push "${ID}"
  Call un.PillRemoveKeptApart
!macroend

Function un.PillRemoveKeptApart
  Pop $R1
  Pop $R6
  ; $R0 is the data folder as Windows itself names it, which is what Pill goes
  ; by: %APPDATA% may be by way of a link. It is \\?\ and the whole path.
  StrCpy $R0 ""
  StrCpy $R2 $APPDATA
  ; Opened for its name alone, and shared with all. FILE_SHARE_READ, _WRITE and
  ; _DELETE; OPEN_EXISTING; FILE_FLAG_BACKUP_SEMANTICS, which a folder needs.
  System::Call 'kernel32::CreateFileW(w R2, i 0, i 7, p 0, i 3, i 0x02000000, p 0) p .R3'
  ${If} $R3 <> -1 ; INVALID_HANDLE_VALUE
    System::Call 'kernel32::GetFinalPathNameByHandleW(p R3, w .R0, i ${PILL_LONGEST_APPDATA}, i 0) i .R2'
    System::Call 'kernel32::CloseHandle(p R3)'
    ${If} $R2 >= ${PILL_LONGEST_APPDATA} ; how long it would have been
      StrCpy $R0 ""
    ${EndIf}
  ${EndIf}
  StrCpy $R2 $R0 4
  ${If} $R2 != "\\?\"
    Return
  ${EndIf}
  StrCpy $R2 $R0 1 -1
  ${If} $R2 == "\" ; a whole drive
    StrCpy $R0 $R0 -1
  ${EndIf}
  StrCpy $R0 "$R0\$R1"

  ; As the secrets name it: C:\... for \\?\C:\..., \\server\share for \\?\UNC\server\share.
  StrCpy $R1 $R0 "" 4
  StrCpy $R2 $R1 4
  ${If} $R2 == "UNC\"
    StrCpy $R1 $R1 "" 3
    StrCpy $R1 "\$R1"
  ${EndIf}
  ; What is sealed with the master key cannot be read again without it, and a hub
  ; that still has its record takes this computer by its sign-in alone: it would
  ; not pair it anew. So they go only once Windows says there is no such folder as
  ; the hub's: not where a file in use has kept part of it, nor where it was a
  ; link, and is elsewhere. The sign-in to another device goes, or stays, with them.
  ${If} $R6 = 0
    StrCpy $R2 "$R0\hub"
    System::Call 'kernel32::GetFileAttributesW(w R2) i .R3 ?e'
    Pop $R4
    ${If} $R3 = -1
      ${If} $R4 = 2 ; ERROR_FILE_NOT_FOUND
      ${OrIf} $R4 = 3 ; ERROR_PATH_NOT_FOUND
        StrCpy $R2 "pill-hub-master-key:$R1\hub"
        System::Call 'advapi32::CredDeleteW(w R2, i 1, i 0)' ; CRED_TYPE_GENERIC
        StrCpy $R2 "pill-desktop-device-token:$R1"
        System::Call 'advapi32::CredDeleteW(w R2, i 1, i 0)'
        StrCpy $R2 "pill-desktop-connected-token:$R1"
        System::Call 'advapi32::CredDeleteW(w R2, i 1, i 0)'
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ; The sockets' folder: the first 6 bytes of the SHA-256 of the node's data
  ; folder, without its \\?\, in small letters and UTF-8. (Of a few letters, such
  ; as a capital I with a dot, Rust and Windows make other small ones. The folder
  ; is not found then, and stays.)
  StrCpy $R1 ""
  StrCpy $R2 $R0 "" 4
  StrCpy $R2 "$R2\hub\local-node\data"
  ; LOCALE_INVARIANT, LCMAP_LOWERCASE
  System::Call 'kernel32::LCMapStringW(i 0x7F, i 0x100, w R2, i -1, w .R0, i ${NSIS_MAX_STRLEN}) i .R3'
  ${If} $R3 > 0
    ; CP_UTF8, and how many bytes it takes, its NUL too.
    System::Call 'kernel32::WideCharToMultiByte(i 65001, i 0, w R0, i -1, p 0, i 0, p 0, p 0) i .R3'
    ${If} $R3 > 1
      System::Alloc 32
      Pop $R4
      System::Alloc $R3
      Pop $R5
      System::Call 'kernel32::WideCharToMultiByte(i 65001, i 0, w R0, i -1, p R5, i R3, p 0, p 0) i .R2'
      ${If} $R2 = $R3
        IntOp $R3 $R3 - 1
        ; BCRYPT_SHA256_ALG_HANDLE. A call that could not be made answers "error", which as a number is 0.
        System::Call 'bcrypt::BCryptHash(p 0x41, p 0, i 0, p R5, i R3, p R4, i 32) i .R2'
        ${If} $R2 == "0"
          ; CRYPT_STRING_HEXRAW, CRYPT_STRING_NOCRLF
          System::Call 'crypt32::CryptBinaryToStringW(p R4, i 6, i 0x4000000C, w .R1, *i ${NSIS_MAX_STRLEN}) i .R2'
        ${EndIf}
      ${EndIf}
      System::Free $R5
      System::Free $R4
    ${EndIf}
  ${EndIf}
  ; With no name it would be the folder all of them are in.
  StrLen $R2 $R1
  ${If} $R2 <> 12
    Return
  ${EndIf}
  ; Never by way of a link, as the node has it. Those it is in go only if they
  ; are left empty: another data folder's may be there, and the app itself.
  !insertmacro PILL_IS_LINK "$LOCALAPPDATA\Pill" $R2
  !insertmacro PILL_IS_LINK "$LOCALAPPDATA\Pill\s" $R3
  ${If} $R2 = 0
  ${AndIf} $R3 = 0
  ${AndIf} ${FileExists} "$LOCALAPPDATA\Pill\s\*.*"
    !insertmacro PILL_REMOVE_FOLDER "$LOCALAPPDATA\Pill\s\$R1"
    RMDir "$LOCALAPPDATA\Pill\s"
    RMDir "$LOCALAPPDATA\Pill"
  ${EndIf}
FunctionEnd

; What an update keeps beside the app (pill/desktop/src/swap_dir.rs): the
; version before, until the new one has come up, and what it could not remove
; yet. And its entry in RunOnce (win_swap.rs), first: at the next sign-in it
; would put the version before back. An update runs no uninstaller of its own,
; but one told it is part of one leaves them.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\RunOnce" "PillShellUpdate"
    ${GetParent} "$INSTDIR" $R0
    ${GetFileName} "$INSTDIR" $R1
    ${If} $R0 != ""
    ${AndIf} $R1 != ""
      !insertmacro PILL_REMOVE_FOLDER "$R0\.$R1.pill-old"
      !insertmacro PILL_REMOVE_FOLDER "$R0\.$R1.pill-gone"
    ${EndIf}
    ; All that Tauri's own does, but for how the folders go, and then some.
    ${If} $PillDeleteAppData = 1
      DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
      DeleteRegKey /ifempty SHCTX "${MANUKEY}"
      DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
      DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
      DeleteRegKey /ifempty HKCU "${MANUKEY}"
      SetShellVarContext current
      !insertmacro PILL_IS_LINK "$APPDATA\${BUNDLEID}" $R0
      !insertmacro PILL_IS_LINK "$APPDATA\${BUNDLEID}\hub" $R1
      !insertmacro PILL_REMOVE_FOLDER "$APPDATA\${BUNDLEID}"
      !insertmacro PILL_REMOVE_FOLDER "$LOCALAPPDATA\${BUNDLEID}"
      ; And what is kept apart from them, which Tauri knows nothing of. Data that
      ; is itself a link was left as it is, and so is what goes with it.
      ${If} $R0 = 0
        !insertmacro PILL_REMOVE_KEPT_APART "${BUNDLEID}" $R1
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend
