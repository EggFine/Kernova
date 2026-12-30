Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
Name "Kernova ${VERSION}"
OutFile "${OUTPUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Kernova"
InstallDirRegKey HKCU "Software\Kernova" "InstallDir"
!define MUI_ICON "..\..\assets\kernova.ico"
!define MUI_UNICON "..\..\assets\kernova.ico"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Kernova"

Function .onInit
  ${If} ${RunningX64}
    SetRegView 64
  ${Else}
    Abort
  ${EndIf}
FunctionEnd

!macro associate ext
  WriteRegStr HKCU "Software\Classes\.${ext}\OpenWithProgids" "Kernova.${ext}" ""
  WriteRegStr HKCU "Software\Classes\Kernova.${ext}" "" "Kernova (.${ext})"
  WriteRegStr HKCU "Software\Classes\Kernova.${ext}\DefaultIcon" "" '"$INSTDIR\Kernova.exe",0'
  WriteRegStr HKCU "Software\Classes\Kernova.${ext}\shell\open\command" "" '"$INSTDIR\Kernova.exe" "%1"'
  WriteRegStr HKCU "Software\Kernova\Capabilities\FileAssociations" ".${ext}" "Kernova.${ext}"
!macroend
!macro detach ext
  DeleteRegValue HKCU "Software\Classes\.${ext}\OpenWithProgids" "Kernova.${ext}"
  DeleteRegKey /ifempty HKCU "Software\Classes\.${ext}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "Software\Classes\.${ext}"
  DeleteRegKey HKCU "Software\Classes\Kernova.${ext}"
!macroend
!macro associations action
  !insertmacro ${action} knd
  !insertmacro ${action} kns
  !insertmacro ${action} knp
  !insertmacro ${action} doc
  !insertmacro ${action} docx
  !insertmacro ${action} xlsx
  !insertmacro ${action} pptx
  !insertmacro ${action} md
  !insertmacro ${action} markdown
  !insertmacro ${action} txt
  !insertmacro ${action} log
  !insertmacro ${action} yaml
  !insertmacro ${action} yml
  !insertmacro ${action} json
  !insertmacro ${action} jsonc
  !insertmacro ${action} jsonl
  !insertmacro ${action} ndjson
  !insertmacro ${action} toml
  !insertmacro ${action} ini
  !insertmacro ${action} env
  !insertmacro ${action} editorconfig
  !insertmacro ${action} properties
  !insertmacro ${action} xml
  !insertmacro ${action} html
  !insertmacro ${action} svg
  !insertmacro ${action} css
  !insertmacro ${action} sql
  !insertmacro ${action} sh
  !insertmacro ${action} ps1
  !insertmacro ${action} rs
  !insertmacro ${action} py
  !insertmacro ${action} js
  !insertmacro ${action} ts
  !insertmacro ${action} csv
  !insertmacro ${action} tsv
!macroend

Section
  SetRegView 64
  SetOutPath "$INSTDIR"
  File "${SOURCE}\Kernova.exe"
  File "${SOURCE}\LICENSE.txt"
  File "${SOURCE}\NOTICE.txt"
  File "${SOURCE}\COMMERCIAL.md"
  SetOutPath "$INSTDIR\licenses"
  File "${SOURCE}\licenses\*.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Kernova" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Kernova\Capabilities" "ApplicationName" "Kernova"
  WriteRegStr HKCU "Software\Kernova\Capabilities" "ApplicationDescription" "Kernova 文档、工作簿和演示文稿"
  !insertmacro associations associate
  WriteRegStr HKCU "Software\RegisteredApplications" "Kernova" "Software\Kernova\Capabilities"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Kernova"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Kernova.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  CreateShortcut "$SMPROGRAMS\Kernova.lnk" "$INSTDIR\Kernova.exe"
  System::Call 'shell32::SHChangeNotify(i 0x08000000,i 0,p 0,p 0)'
SectionEnd

Section "Uninstall"
  SetRegView 64
  ReadRegStr $0 HKCU "Software\Kernova" "InstallDir"
  ${If} $0 != "$INSTDIR"
    Abort
  ${EndIf}
  ClearErrors
  Delete "$INSTDIR\Kernova.exe"
  ${If} ${Errors}
    SetErrorLevel 1
    Abort
  ${EndIf}
  Delete "$SMPROGRAMS\Kernova.lnk"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$INSTDIR\NOTICE.txt"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\COMMERCIAL.md"
  !include "${CLEANUP}"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"
  !insertmacro associations detach
  DeleteRegValue HKCU "Software\RegisteredApplications" "Kernova"
  DeleteRegKey HKCU "Software\Kernova\Capabilities"
  DeleteRegValue HKCU "Software\Kernova" "InstallDir"
  DeleteRegKey /ifempty HKCU "Software\Kernova"
  DeleteRegKey HKCU "${KEY}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000,i 0,p 0,p 0)'
SectionEnd
