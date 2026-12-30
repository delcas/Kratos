; Instalador de Kratos. Se compila con: makensis kratos.nsi
Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!ifndef BIN
  !define BIN "..\target\release"
!endif
!define VER "0.2.1"
!define CLAVE "Software\Microsoft\Windows\CurrentVersion\Uninstall\Kratos"

Name "Kratos"
OutFile "Instalar-Kratos.exe"
; Carpeta fija: el servicio corre con permisos altos, así que no debe quedar donde cualquiera pueda cambiarlo.
InstallDir "$PROGRAMFILES64\Kratos"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
VIProductVersion "${VER}.0"
VIAddVersionKey /LANG=0 "ProductName" "Kratos"
VIAddVersionKey /LANG=0 "FileDescription" "Instalador de Kratos"
VIAddVersionKey /LANG=0 "FileVersion" "${VER}"
VIAddVersionKey /LANG=0 "LegalCopyright" "Licencia MIT"

!define MUI_ICON "..\recursos\kratos.ico"
!define MUI_UNICON "..\recursos\kratos.ico"
!define MUI_WELCOMEPAGE_TITLE "Instalar Kratos"
!define MUI_WELCOMEPAGE_TEXT "Kratos muestra todo lo que corre en tu Windows, a dónde se conecta cada programa y qué se abre solo, y te deja frenarlo.$\r$\n$\r$\nNo se actualiza solo y no envía nada a internet.$\r$\n$\r$\nSi ya tienes Kratos abierto, ciérralo antes de seguir."
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\kratos.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir Kratos"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

Function un.onInit
  SetShellVarContext all
  SetRegView 64
FunctionEnd

Section "Kratos" sBase
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; En una actualización, el servicio viejo se quita antes de reemplazar el archivo.
  ${If} ${FileExists} "$INSTDIR\kratos-servicio.exe"
    nsExec::ExecToLog '"$INSTDIR\kratos-servicio.exe" desinstalar'
    Pop $0
  ${EndIf}
  File "${BIN}\kratos.exe"
  File "${BIN}\kratos-servicio.exe"
  File "/oname=LICENCIA.txt" "..\LICENSE"
  File "/oname=LICENCIAS-DE-TERCEROS.md" "..\LICENCIAS-DE-TERCEROS.md"
  WriteUninstaller "$INSTDIR\Desinstalar.exe"
  CreateShortcut "$SMPROGRAMS\Kratos.lnk" "$INSTDIR\kratos.exe"
  WriteRegStr HKLM "${CLAVE}" "DisplayName" "Kratos"
  WriteRegStr HKLM "${CLAVE}" "DisplayVersion" "${VER}"
  WriteRegStr HKLM "${CLAVE}" "DisplayIcon" "$INSTDIR\kratos.exe"
  WriteRegStr HKLM "${CLAVE}" "UninstallString" '"$INSTDIR\Desinstalar.exe"'
  WriteRegDWORD HKLM "${CLAVE}" "NoModify" 1
  WriteRegDWORD HKLM "${CLAVE}" "NoRepair" 1
SectionEnd

Section "Vigilar siempre (recomendado)" sServ
  nsExec::ExecToLog '"$INSTDIR\kratos-servicio.exe" instalar'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONEXCLAMATION "No se pudo iniciar el servicio. Kratos funciona igual, pero solo vigila mientras esté abierto."
  ${EndIf}
SectionEnd

Section "Acceso directo en el escritorio" sEsc
  CreateShortcut "$DESKTOP\Kratos.lnk" "$INSTDIR\kratos.exe"
SectionEnd

Section /o "Modo avanzado con driver (aún no disponible)" sDriver
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${sBase} "La ventana de Kratos."
  !insertmacro MUI_DESCRIPTION_TEXT ${sServ} "Un servicio que guarda el historial de red y mantiene tus bloqueos aunque cierres la ventana."
  !insertmacro MUI_DESCRIPTION_TEXT ${sEsc} "Un ícono en el escritorio."
  !insertmacro MUI_DESCRIPTION_TEXT ${sDriver} "Correrá dentro del kernel. Reservado para una versión futura."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

!include "Sections.nsh"
Function .onInit
  SectionSetFlags ${sDriver} ${SF_RO}
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Kratos necesita Windows de 64 bits."
    Abort
  ${EndIf}
  SetShellVarContext all
  SetRegView 64
FunctionEnd
Function .onSelChange
  SectionSetFlags ${sDriver} ${SF_RO}
FunctionEnd

Section "Uninstall"
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Deshacer también los bloqueos que pusiste con Kratos?$\r$\n$\r$\nSí: Windows vuelve a como estaba.$\r$\nNo: lo desactivado sigue desactivado, pero Kratos ya no lo vigila." /SD IDYES IDNO sinRestaurar
    nsExec::ExecToLog '"$INSTDIR\kratos-servicio.exe" desinstalar'
    Pop $0
    nsExec::ExecToLog '"$INSTDIR\kratos-servicio.exe" restaurar'
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONEXCLAMATION "Algunos bloqueos no se pudieron deshacer. Lo que falta quedó anotado en el registro de Kratos." /SD IDOK
    ${EndIf}
  sinRestaurar:
  nsExec::ExecToLog '"$INSTDIR\kratos-servicio.exe" desinstalar'
  Pop $0
  Delete "$INSTDIR\kratos.exe"
  Delete "$INSTDIR\kratos-servicio.exe"
  Delete "$INSTDIR\LICENCIA.txt"
  Delete "$INSTDIR\LICENCIAS-DE-TERCEROS.md"
  Delete "$INSTDIR\Desinstalar.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Kratos.lnk"
  Delete "$DESKTOP\Kratos.lnk"
  DeleteRegKey HKLM "${CLAVE}"
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Borrar también el historial de red guardado?" /SD IDNO IDNO fin
    Delete "$APPDATA\Kratos\kratos.db"
    Delete "$APPDATA\Kratos\kratos.db-wal"
    Delete "$APPDATA\Kratos\kratos.db-shm"
    RMDir "$APPDATA\Kratos"
  fin:
SectionEnd
