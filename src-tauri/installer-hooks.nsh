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

Var NitroSenseDisplayName
Var NitroSenseMachineKey
Var NitroSenseUninstallCommand
Var NitroSenseIsMsi
Var NitroSenseRegistryView
Var NitroSenseAttempts

; Only elevated, machine-wide uninstall registrations are executed.
; Per-user registrations must be removed manually in Windows Settings.
Function FindNitroSenseMachine
  StrCpy $0 0
  loop:
    EnumRegKey $1 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall" $0
    StrCmp $1 "" done
    IntOp $0 $0 + 1
    ReadRegStr $2 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "DisplayName"
    StrCmp $2 "NitroSense" found
    StrCmp $2 "Nitro Sense" found
    StrCmp $2 "NitroSense Config" found
    Goto loop
  found:
    StrCpy $NitroSenseDisplayName $2
    StrCpy $NitroSenseMachineKey $1
    ReadRegStr $NitroSenseUninstallCommand HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "UninstallString"
    ClearErrors
    ReadRegDWORD $NitroSenseIsMsi HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "WindowsInstaller"
    IfErrors 0 done
    StrCpy $NitroSenseIsMsi "0"
  done:
FunctionEnd

Function DetectNitroSenseMachine
  StrCpy $NitroSenseDisplayName ""
  StrCpy $NitroSenseMachineKey ""
  StrCpy $NitroSenseUninstallCommand ""
  StrCpy $NitroSenseIsMsi "0"
  SetRegView 64
  StrCpy $NitroSenseRegistryView "64"
  Call FindNitroSenseMachine
  StrCmp $NitroSenseDisplayName "" 0 done
  SetRegView 32
  StrCpy $NitroSenseRegistryView "32"
  Call FindNitroSenseMachine
  done:
    SetRegView 64
FunctionEnd

Function DetectNitroSensePerUser
  StrCpy $0 0
  loop:
    EnumRegKey $1 HKCU "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall" $0
    StrCmp $1 "" done
    IntOp $0 $0 + 1
    ReadRegStr $2 HKCU "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "DisplayName"
    StrCmp $2 "NitroSense" blocked
    StrCmp $2 "Nitro Sense" blocked
    StrCmp $2 "NitroSense Config" blocked
    Goto loop
  blocked:
    MessageBox MB_ICONSTOP|MB_OK "A per-user NitroSense installation was detected. Remove it via Settings > Apps and run PowerForge setup again." /SD IDOK
    Abort
  done:
FunctionEnd

Function RemoveNitroSenseWithConsent
  StrCpy $NitroSenseAttempts 0
  detect:
    Call DetectNitroSenseMachine
    StrCmp $NitroSenseDisplayName "" done
    IntOp $NitroSenseAttempts $NitroSenseAttempts + 1
    IntCmp $NitroSenseAttempts 8 remove remove failed
  remove:
    IfSilent failed 0
    MessageBox MB_ICONEXCLAMATION|MB_YESNO "$NitroSenseDisplayName is installed.$\r$\n$\r$\nPowerForge setup needs to uninstall it to avoid competing hardware controllers. This removes the detected Acer application. Continue?" /SD IDNO IDYES confirmed IDNO cancelled
  confirmed:
    StrCpy $7 $NitroSenseMachineKey
    StrCpy $6 $NitroSenseRegistryView
    StrCmp $NitroSenseIsMsi "1" msi
    StrCmp $NitroSenseUninstallCommand "" failed
    ; Machine-wide registered vendor uninstaller, no shell or HKCU command.
    ClearErrors
    ExecWait '$NitroSenseUninstallCommand' $8
    IfErrors failed result
  msi:
    ClearErrors
    ExecWait '"$SYSDIR\msiexec.exe" /x "$NitroSenseMachineKey" /passive /norestart' $8
    IfErrors failed result
  result:
    StrCmp $8 "0" verify
    StrCmp $8 "1605" verify
    StrCmp $8 "3010" reboot
    StrCmp $8 "1641" reboot failed
  verify:
    Call DetectNitroSenseMachine
    StrCmp $NitroSenseMachineKey $7 0 detect
    StrCmp $NitroSenseRegistryView $6 failed detect
  reboot:
    MessageBox MB_ICONEXCLAMATION|MB_OK "NitroSense removal requires a Windows restart. Restart before running PowerForge setup again." /SD IDOK
    Abort
  cancelled:
    Abort
  failed:
    MessageBox MB_ICONSTOP|MB_OK "NitroSense could not be removed or requires interactive setup. PowerForge has not been installed. Remove NitroSense via Windows Settings and try again." /SD IDOK
    Abort
  done:
FunctionEnd

Function CheckCompetingControllers
  SetRegView 64
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\AeroForgeService" "ImagePath"
  StrCmp $0 "" 0 blocked
  ; Refuse to start with a competing controller or its known helper still active.
  nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "if ((Get-Process aeroforge-service,aeroforge-control,aeroforge-hotkey-helper,NitroSense,NitroSenseService,NitroSenseLauncher -ErrorAction SilentlyContinue) -or (Get-Service -Name NitroSense* -ErrorAction SilentlyContinue | Where-Object Status -eq Running)) { exit 1 } else { exit 0 }"'
  Pop $0
  Pop $1
  StrCmp $0 "0" done
  blocked:
    MessageBox MB_ICONSTOP|MB_OK "AeroForge or another known NitroSense controller is still present or active. Uninstall AeroForge, complete any pending restarts, and retry PowerForge setup." /SD IDOK
    Abort
  done:
FunctionEnd

!macro NSIS_HOOK_PREINSTALL
  ; Never recursively wipe an installation directory.
  SetRegView 64
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\AeroForgeService" "ImagePath"
  StrCmp $0 "" 0 existing_aeroforge
  Call DetectNitroSensePerUser
  SetRegView 32
  Call DetectNitroSensePerUser
  SetRegView 64
  Call RemoveNitroSenseWithConsent
  Call CheckCompetingControllers
  Goto preinstall_done
  existing_aeroforge:
    MessageBox MB_ICONSTOP|MB_OK "Uninstall AeroForge before installing PowerForge. Back up its settings first. PowerForge cannot run alongside AeroForge." /SD IDOK
    Abort
  preinstall_done:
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
