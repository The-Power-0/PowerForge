Function un.StopPowerForgeRuntimeForUninstall
  DetailPrint "Stopping PowerForge runtime processes..."
  InitPluginsDir
  FileOpen $9 "$PLUGINSDIR\StopPowerForgeRuntime.ps1" w
  FileWrite $9 "$$ErrorActionPreference = 'SilentlyContinue'$\r$\n"
  FileWrite $9 "foreach ($$taskName in @('PowerForgeHotkeyHelper', 'PowerForgePrewarm')) {$\r$\n"
  FileWrite $9 "  $$task = Get-ScheduledTask -TaskName $$taskName -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "  if ($$task) { Stop-ScheduledTask -TaskName $$taskName -ErrorAction SilentlyContinue }$\r$\n"
  FileWrite $9 "  if ($$task) { Unregister-ScheduledTask -TaskName $$taskName -Confirm:$$false -ErrorAction SilentlyContinue }$\r$\n"
  FileWrite $9 "}$\r$\n"
  FileWrite $9 "$$svc = Get-Service -Name 'PowerForgeService' -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "if ($$svc) { Stop-Service -Name 'PowerForgeService' -Force -ErrorAction SilentlyContinue }$\r$\n"
  FileWrite $9 "for ($$i = 0; $$i -lt 30; $$i++) {$\r$\n"
  FileWrite $9 "  $$svc = Get-Service -Name 'PowerForgeService' -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "  $$procs = @(Get-Process powerforge-control,powerforge-hotkey-helper,powerforge-update-bridge,powerforge-service -ErrorAction SilentlyContinue)$\r$\n"
  FileWrite $9 "  if ((-not $$svc -or $$svc.Status -eq 'Stopped') -and $$procs.Count -eq 0) { break }$\r$\n"
  FileWrite $9 "  $$procs | Stop-Process -Force -ErrorAction SilentlyContinue$\r$\n"
  FileWrite $9 "  Start-Sleep -Milliseconds 500$\r$\n"
  FileWrite $9 "}$\r$\n"
  FileClose $9
  ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "$PLUGINSDIR\StopPowerForgeRuntime.ps1"' $9
FunctionEnd

 ; Never uninstall third-party controllers or recursively wipe a user-selected directory.
!macro NSIS_HOOK_PREINSTALL
  ; Block installation until migration and hardware tests pass.
  Abort "PowerForge development build: migration and controller isolation are not ready."
!macroend

Function InstallPowerForgeService
  IfFileExists "$INSTDIR\Install-PowerForgeBundledService.ps1" 0 powerforge_service_missing
    ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Install-PowerForgeBundledService.ps1" -ServiceSource "$INSTDIR\powerforge-service.exe"' $8
    ${If} $8 = 0
      Return
    ${EndIf}

    MessageBox MB_ICONSTOP|MB_OK "PowerForge Control could not install PowerForgeService. The service installer exited with code $8.$\r$\n$\r$\nOpen this log for the exact Windows service error:$\r$\n$COMMONAPPDATA\PowerForge\Service\logs\installer-service.log"
    Abort

  powerforge_service_missing:
    MessageBox MB_ICONSTOP|MB_OK "PowerForge Control could not install PowerForgeService because bundled service resources are missing."
    Abort
FunctionEnd

Function InstallPowerForgeUserRuntime
  IfFileExists "$INSTDIR\powerforge-hotkey-helper.exe" 0 powerforge_runtime_missing
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "PowerForgeHotkeyHelper" '"$INSTDIR\powerforge-hotkey-helper.exe" --daemon'
    Exec '"$INSTDIR\powerforge-hotkey-helper.exe" --daemon'
    Return

  powerforge_runtime_missing:
    DetailPrint "PowerForge hotkey helper missing; background update checks will start after PowerForge opens."
FunctionEnd

Function un.UninstallPowerForgeService
  IfFileExists "$INSTDIR\Install-PowerForgeBundledService.ps1" 0 powerforge_service_uninstall_fallback
    ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Install-PowerForgeBundledService.ps1" -Uninstall -ServiceSource "$INSTDIR\powerforge-service.exe"' $8
    ${If} $8 = 0
      Return
    ${EndIf}

    MessageBox MB_ICONSTOP|MB_OK "PowerForge Control could not remove PowerForgeService. The service uninstaller exited with code $8.$\r$\n$\r$\nOpen this log for the exact Windows service error:$\r$\n$COMMONAPPDATA\PowerForge\Service\logs\installer-service.log"
    Abort

  powerforge_service_uninstall_fallback:
    ExecWait '"$SYSDIR\sc.exe" stop PowerForgeService' $8
    ExecWait '"$SYSDIR\sc.exe" delete PowerForgeService' $8
    ${If} $8 = 0
    ${OrIf} $8 = 1060
    ${OrIf} $8 = 1072
      Return
    ${EndIf}

    MessageBox MB_ICONSTOP|MB_OK "PowerForge Control could not remove PowerForgeService because bundled service resources are missing and fallback service deletion failed with code $8."
    Abort
FunctionEnd

!macro NSIS_HOOK_POSTINSTALL
  Call InstallPowerForgeService
  Call InstallPowerForgeUserRuntime
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Call un.StopPowerForgeRuntimeForUninstall
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "PowerForgeHotkeyHelper"
  Call un.UninstallPowerForgeService
!macroend
