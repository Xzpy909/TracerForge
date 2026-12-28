; The installer for Windows, made with NSIS 3. packaging/build.sh says how to run this.
;
; It is for one user and needs no administrator: the program goes to %LOCALAPPDATA%\Programs, and
; its entries go to HKCU. An update runs it as `setup.exe /UPDATE /RELAUNCH`: it shows only the
; progress, and TracerForge opens again at the end, even if the update failed.
;
; Each version has its own folder in `versions`, and gets its name only when it is complete. So the
; version before it works until the last moment, and a window that is still open keeps its files.
; The program deletes the old ones, see `clean_replaced` in app/src-tauri/src/release.rs.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 64
AllowSkipFiles off

!define APP "TracerForge"
!define EXE "TracerForge.exe"
!define KEY "Software\TracerForge"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\TracerForge"
!define CLASSES "Software\Classes"
; What videos are for Windows, when TracerForge opens them
!define VIDEO "TracerForge.Video"
!define PAGE "https://github.com/Xzpy909/TracerForge"
; Tauri's name for the program. Settings and the memory of the web view are in folders with it.
!define ID "tracer.forge"
!define WEBVIEW_CLIENT "Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

Name "${APP}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "${KEY}" "InstallDir"
BrandingText "${APP} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APP} setup"
VIAddVersionKey "LegalCopyright" "Copyright 2026 xzpy"

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "Sections.nsh"

Var IsUpdate
Var OpensAgain
Var Title
Var Subtitle

!define MUI_ICON "..\..\app\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\..\app\src-tauri\icons\icon.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${APP}"

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_HEADER_TEXT "$Title"
!define MUI_PAGE_HEADER_SUBTEXT "$Subtitle"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; The files that TracerForge opens. app/src/lib/app.svelte.ts has the same list.
!macro ForVideos ACTION
  !insertmacro ${ACTION} "mkv"
  !insertmacro ${ACTION} "mp4"
  !insertmacro ${ACTION} "m4v"
  !insertmacro ${ACTION} "mov"
  !insertmacro ${ACTION} "webm"
  !insertmacro ${ACTION} "3gp"
  !insertmacro ${ACTION} "m2ts"
  !insertmacro ${ACTION} "mts"
  !insertmacro ${ACTION} "ts"
  !insertmacro ${ACTION} "m2t"
  !insertmacro ${ACTION} "vob"
  !insertmacro ${ACTION} "mpg"
  !insertmacro ${ACTION} "mpeg"
  !insertmacro ${ACTION} "avi"
  !insertmacro ${ACTION} "divx"
  !insertmacro ${ACTION} "wmv"
  !insertmacro ${ACTION} "asf"
  !insertmacro ${ACTION} "flv"
  !insertmacro ${ACTION} "f4v"
  !insertmacro ${ACTION} "ogv"
  !insertmacro ${ACTION} "ogm"
  !insertmacro ${ACTION} "mxf"
  !insertmacro ${ACTION} "dv"
!macroend

!macro AddVideo EXTENSION
  WriteRegStr HKCU "${CLASSES}\.${EXTENSION}\OpenWithProgids" "${VIDEO}" ""
!macroend

; Other programs can have entries there too.
!macro RemoveVideo EXTENSION
  DeleteRegValue HKCU "${CLASSES}\.${EXTENSION}\OpenWithProgids" "${VIDEO}"
  DeleteRegKey /ifempty HKCU "${CLASSES}\.${EXTENSION}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "${CLASSES}\.${EXTENSION}"
!macroend

; Renames something. A virus scanner can have a new file open for a moment, so it tries for five
; seconds. The error flag says whether it failed.
!macro RenameSoon FROM TO
  !define /redef TRY "try${__COUNTER__}"
  StrCpy $R9 0
  ${TRY}:
  ClearErrors
  Rename "${FROM}" "${TO}"
  ${If} ${Errors}
  ${AndIf} $R9 < 10
    IntOp $R9 $R9 + 1
    Sleep 500
    Goto ${TRY}
  ${EndIf}
!macroend

Section "${APP}"
  SectionIn RO
  StrCpy $0 "$INSTDIR\versions"
  StrCpy $1 "$0\new-${VERSION}"
  ; Left over, if an installer was stopped in the middle
  RMDir /r "$1"
  ClearErrors
  SetOutPath "$1"
  DetailPrint "Copying TracerForge ${VERSION}"
  SetDetailsPrint none
  File /r /x "${EXE}" "${FOLDER}/*"
  SetDetailsPrint both
  SetOutPath "$INSTDIR"
  File "/oname=new.exe" "${FOLDER}/${EXE}"
  ${If} ${Errors}
    Push "${APP} could not be written to this folder."
    Call Fail
  ${EndIf}

  System::Call 'kernel32::GetTickCount()i .r2'
  StrCpy $3 ""
  ${If} ${FileExists} "$0\${VERSION}\*.*"
    ; The same version again, perhaps to repair it
    StrCpy $3 "$0\replaced-$2"
    !insertmacro RenameSoon "$0\${VERSION}" "$3"
    ${If} ${Errors}
      Push "${APP} is still open. Close it, and try again."
      Call Fail
    ${EndIf}
  ${EndIf}
  !insertmacro RenameSoon "$1" "$0\${VERSION}"
  ${If} ${Errors}
    ${If} $3 != ""
      Rename "$3" "$0\${VERSION}"
    ${EndIf}
    Push "Another program has the new files open. Try again."
    Call Fail
  ${EndIf}

  ; Windows does not let anyone overwrite a program that runs, but it can get another name.
  StrCpy $4 ""
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    StrCpy $4 "$INSTDIR\replaced-$2.exe"
    !insertmacro RenameSoon "$INSTDIR\${EXE}" "$4"
    ${If} ${Errors}
      Push "Another program has ${EXE} open. Try again."
      Call Fail
    ${EndIf}
  ${EndIf}
  !insertmacro RenameSoon "$INSTDIR\new.exe" "$INSTDIR\${EXE}"
  ${If} ${Errors}
    ${If} $4 != ""
      Rename "$4" "$INSTDIR\${EXE}"
    ${EndIf}
    Push "Another program has the new files open. Try again."
    Call Fail
  ${EndIf}
  ; Both stay if a window still uses them. The program deletes them later.
  ${If} $4 != ""
    Delete "$4"
  ${EndIf}
  ${If} $3 != ""
    RMDir /r "$3"
  ${EndIf}
  ClearErrors

  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${KEY}" "InstallDir" "$INSTDIR"

  ; For the list of installed apps
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "${APP}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" '"$INSTDIR\${EXE}",0'
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${UNINSTALL}" "URLInfoAbout" "${PAGE}"
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  SectionGetSize 0 $5
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $5

  Call AddWebView
SectionEnd

Section "Start menu shortcut" StartMenu
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"
SectionEnd

; Only an entry in that menu. Videos still open in the same player as before.
Section "$\"Open with$\" in the menu of videos" OpenWith
  WriteRegStr HKCU "${CLASSES}\${VIDEO}" "" "Video"
  WriteRegStr HKCU "${CLASSES}\${VIDEO}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${CLASSES}\${VIDEO}\shell\open" "FriendlyAppName" "${APP}"
  WriteRegStr HKCU "${CLASSES}\${VIDEO}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  !insertmacro ForVideos AddVideo
  ${RefreshShellIcons}
SectionEnd

Section /o "Desktop shortcut" Desktop
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}"
SectionEnd

Section "-End"
  Call OpenAgain
SectionEnd

Function .onInit
  ; This installer is a 32-bit program, and TracerForge is not.
  SetRegView 64
  StrCpy $IsUpdate 0
  StrCpy $OpensAgain 0
  StrCpy $Title "Installing"
  StrCpy $Subtitle "Please wait while ${APP} is being installed."
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R1
  ${IfNot} ${Errors}
    StrCpy $OpensAgain 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $IsUpdate 1
    StrCpy $Title "Updating to ${APP} ${VERSION}"
    StrCpy $Subtitle "Your settings, templates and jobs stay."
    SetAutoClose true
    ; It does not bring back a shortcut or an entry that the user did not want.
    !insertmacro UnselectSection ${StartMenu}
    ReadRegStr $0 HKCU "${CLASSES}\${VIDEO}\shell\open\command" ""
    ${If} $0 == ""
      !insertmacro UnselectSection ${OpenWith}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function SkipInUpdate
  ${If} $IsUpdate = 1
    Abort
  ${EndIf}
FunctionEnd

; Ends the installation with the reason on the stack. What was there before still works.
Function Fail
  Pop $R8
  RMDir /r "$INSTDIR\versions\new-${VERSION}"
  Delete "$INSTDIR\new.exe"
  SetErrorLevel 2
  MessageBox MB_OK|MB_ICONEXCLAMATION "$R8" /SD IDOK
  Abort "$R8"
FunctionEnd

Function .onInstFailed
  Call OpenAgain
FunctionEnd

Function OpenAgain
  ${If} $OpensAgain = 1
  ${AndIf} ${FileExists} "$INSTDIR\${EXE}"
    SetOutPath "$INSTDIR"
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
FunctionEnd

; The window needs WebView2 from Microsoft. Windows 11 has it, and so do most with Windows 10.
Function AddWebView
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\${WEBVIEW_CLIENT}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "Software\${WEBVIEW_CLIENT}" "pv"
  ${EndIf}
  ${If} $0 != ""
  ${AndIf} $0 != "0.0.0.0"
    Return
  ${EndIf}
  DetailPrint "Downloading WebView2 from Microsoft"
  InitPluginsDir
  File "/oname=$PLUGINSDIR\webview.exe" "${WEBVIEW}"
  ClearErrors
  ExecWait '"$PLUGINSDIR\webview.exe" /silent /install' $0
  ${If} ${Errors}
  ${OrIf} $0 <> 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "WebView2 from Microsoft could not be installed, and ${APP} does not open without it. Connect to the internet and run this setup again." /SD IDOK
  ${EndIf}
  ClearErrors
FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section "un.${APP}"
  SectionIn RO
  ; If the program runs, nothing is deleted.
  ClearErrors
  Delete "$INSTDIR\${EXE}"
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONEXCLAMATION "${APP} is still open. Close it, and try again." /SD IDOK
    SetErrorLevel 2
    Abort "${APP} is still open."
  ${EndIf}
  !insertmacro ForVideos RemoveVideo
  DeleteRegKey HKCU "${CLASSES}\${VIDEO}"
  ${RefreshShellIcons}
  Delete "$INSTDIR\replaced-*.exe"
  Delete "$INSTDIR\new.exe"
  RMDir /r "$INSTDIR\versions"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  Delete "$DESKTOP\${APP}.lnk"
  ; Downloads, the tracers that were built here, and what the web view keeps
  RMDir /r "$LOCALAPPDATA\${APP}"
  RMDir /r "$LOCALAPPDATA\${ID}"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "${UNINSTALL}"
SectionEnd

Section /o "un.Settings and templates"
  RMDir /r "$APPDATA\${ID}"
SectionEnd
