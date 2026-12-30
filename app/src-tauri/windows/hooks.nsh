; zWork installer hooks (bundle.windows.nsis.installerHooks).
;
; The backend runs as its own process, zwork-backend.exe. The in-app updater
; exits zWork.exe without stopping it, and the stock installer only closes
; zWork.exe, so the old backend kept its file locked and the update stopped
; on "Error opening file for writing ... zwork-backend.exe".
;
; The desktop-control driver (binaries\cua-driver.exe) runs as a daemon that
; outlives the backend and can still be running when the update starts, and
; so can the helper it starts itself (cua-driver-uia.exe): same treatment.
; A locked file part-way through an update leaves a half-installed zWork that
; won't start. scripts/test-windows-update.ps1 updates a running zWork.

!macro ZWORK_KILL EXE
  !if "${INSTALLMODE}" == "currentUser"
    nsis_tauri_utils::KillProcessCurrentUser "${EXE}"
  !else
    nsis_tauri_utils::KillProcess "${EXE}"
  !endif
  Pop $R0
!macroend

!macro ZWORK_STOP_BACKEND
  !insertmacro ZWORK_KILL "zwork-backend.exe"
  !insertmacro ZWORK_KILL "cua-driver.exe"
  !insertmacro ZWORK_KILL "cua-driver-uia.exe"
  Sleep 500
!macroend

; Windows lets a running exe be renamed but not overwritten.
!macro ZWORK_MOVE_ASIDE FILE
  Delete "$INSTDIR\${FILE}.old"
  IfFileExists "$INSTDIR\${FILE}" 0 +2
    Rename "$INSTDIR\${FILE}" "$INSTDIR\${FILE}.old"
!macroend

!macro ZWORK_DELETE_OLD
  Delete /REBOOTOK "$INSTDIR\zwork-backend.exe.old"
  Delete /REBOOTOK "$INSTDIR\binaries\cua-driver.exe.old"
  Delete /REBOOTOK "$INSTDIR\binaries\cua-driver-uia.exe.old"
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro ZWORK_STOP_BACKEND
  ; One that was started again while the installer waited on its "close zWork"
  ; prompt can still hold its file, so move the old ones aside either way.
  !insertmacro ZWORK_MOVE_ASIDE "zwork-backend.exe"
  !insertmacro ZWORK_MOVE_ASIDE "binaries\cua-driver.exe"
  !insertmacro ZWORK_MOVE_ASIDE "binaries\cua-driver-uia.exe"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro ZWORK_DELETE_OLD
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro ZWORK_STOP_BACKEND
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro ZWORK_DELETE_OLD
!macroend
