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
; another RMDir /r than the two (check-nsis-removes.py).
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
    ; All that Tauri's own does, but for how the folders go.
    ${If} $PillDeleteAppData = 1
      DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
      DeleteRegKey /ifempty SHCTX "${MANUKEY}"
      DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
      DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
      DeleteRegKey /ifempty HKCU "${MANUKEY}"
      SetShellVarContext current
      !insertmacro PILL_REMOVE_FOLDER "$APPDATA\${BUNDLEID}"
      !insertmacro PILL_REMOVE_FOLDER "$LOCALAPPDATA\${BUNDLEID}"
    ${EndIf}
  ${EndIf}
!macroend
