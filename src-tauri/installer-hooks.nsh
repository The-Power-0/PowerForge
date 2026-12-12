Function un.StopAeroForgeRuntimeForUninstall
  DetailPrint "Stopping AeroForge runtime processes..."
  InitPluginsDir
  FileOpen $9 "$PLUGINSDIR\StopAeroForgeRuntime.ps1" w
  FileWrite $9 "$$ErrorActionPreference = 'SilentlyContinue'$\r$\n"
  FileWrite $9 "foreach ($$taskName in @('AeroForgeHotkeyHelper', 'AeroForgePrewarm')) {$\r$\n"
  FileWrite $9 "  $$task = Get-ScheduledTask -TaskName $$taskName -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "  if ($$task) { Stop-ScheduledTask -TaskName $$taskName -ErrorAction SilentlyContinue }$\r$\n"
  FileWrite $9 "  if ($$task) { Unregister-ScheduledTask -TaskName $$taskName -Confirm:$$false -ErrorAction SilentlyContinue }$\r$\n"
  FileWrite $9 "}$\r$\n"
  FileWrite $9 "$$svc = Get-Service -Name 'AeroForgeService' -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "if ($$svc) { Stop-Service -Name 'AeroForgeService' -Force -ErrorAction SilentlyContinue }$\r$\n"
  FileWrite $9 "for ($$i = 0; $$i -lt 30; $$i++) {$\r$\n"
  FileWrite $9 "  $$svc = Get-Service -Name 'AeroForgeService' -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "  $$procs = @(Get-Process aeroforge-control,aeroforge-hotkey-helper,aeroforge-update-bridge,aeroforge-service -ErrorAction SilentlyContinue)$\r$\n"
  FileWrite $9 "  if ((-not $$svc -or $$svc.Status -eq 'Stopped') -and $$procs.Count -eq 0) { break }$\r$\n"
  FileWrite $9 "  $$procs | Stop-Process -Force -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "  Start-Sleep -Milliseconds 500$\r$\n"
  FileWrite $9 "}$\r$\n"
  FileClose $9
  ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "$PLUGINSDIR\StopAeroForgeRuntime.ps1"' $9
FunctionEnd

 ; Never uninstall third-party controllers or recursively wipe a user-selected directory.
!macro NSIS_HOOK_PREINSTALL
  ; Block installation while the service identity still overlaps with upstream.
  Abort "PowerForge development build: migration and controller isolation are not ready."
!macroend

Function InstallAeroForgeService
  IfFileExists "$INSTDIR\Install-AeroForgeBundledService.ps1" 0 aeroforge_service_missing
    ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Install-AeroForgeBundledService.ps1" -ServiceSource "$INSTDIR\aeroforge-service.exe"' $8
    ${If} $8 = 0
      Return
    ${EndIf}

    MessageBox MB_ICONSTOP|MB_OK "AeroForge Control could not install AeroForgeService. The service installer exited with code $8.$\r$\n$\r$\nOpen this log for the exact Windows service error:$\r$\n$COMMONAPPDATA\AeroForge\Service\logs\installer-service.log"
    Abort

  aeroforge_service_missing:
    MessageBox MB_ICONSTOP|MB_OK "AeroForge Control could not install AeroForgeService because bundled service resources are missing."
    Abort
FunctionEnd

Function InstallAeroForgeUserRuntime
  IfFileExists "$INSTDIR\aeroforge-hotkey-helper.exe" 0 aeroforge_runtime_missing
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "AeroForgeHotkeyHelper" '"$INSTDIR\aeroforge-hotkey-helper.exe" --daemon'
    Exec '"$INSTDIR\aeroforge-hotkey-helper.exe" --daemon'
    Return

  aeroforge_runtime_missing:
    DetailPrint "AeroForge hotkey helper missing; background update checks will start after AeroForge opens."
FunctionEnd

Function un.UninstallAeroForgeService
  IfFileExists "$INSTDIR\Install-AeroForgeBundledService.ps1" 0 aeroforge_service_uninstall_fallback
    ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Install-AeroForgeBundledService.ps1" -Uninstall -ServiceSource "$INSTDIR\aeroforge-service.exe"' $8
    ${If} $8 = 0
      Return
    ${EndIf}

    MessageBox MB_ICONSTOP|MB_OK "AeroForge Control could not remove AeroForgeService. The service uninstaller exited with code $8.$\r$\n$\r$\nOpen this log for the exact Windows service error:$\r$\n$COMMONAPPDATA\AeroForge\Service\logs\installer-service.log"
    Abort

  aeroforge_service_uninstall_fallback:
    ExecWait '"$SYSDIR\sc.exe" stop AeroForgeService' $8
    ExecWait '"$SYSDIR\sc.exe" delete AeroForgeService' $8
    ${If} $8 = 0
    ${OrIf} $8 = 1060
    ${OrIf} $8 = 1072
      Return
    ${EndIf}

    MessageBox MB_ICONSTOP|MB_OK "AeroForge Control could not remove AeroForgeService because bundled service resources are missing and fallback service deletion failed with code $8."
    Abort
FunctionEnd

!macro NSIS_HOOK_POSTINSTALL
  Call InstallAeroForgeService
  Call InstallAeroForgeUserRuntime
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Call un.StopAeroForgeRuntimeForUninstall
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "AeroForgeHotkeyHelper"
  Call un.UninstallAeroForgeService
!macroend
