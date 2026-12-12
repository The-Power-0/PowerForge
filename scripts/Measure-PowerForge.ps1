# Read-only, low-rate process sampler. Run identical trials with one controller at a time.
[CmdletBinding()]
param(
  [Parameter(Mandatory)][ValidateSet('AeroForge','PowerForge')][string]$Label,
  [ValidateRange(30,3600)][int]$DurationSeconds = 300,
  [ValidateRange(2,60)][int]$SampleSeconds = 10,
  [string]$OutputDirectory = (Join-Path $env:USERPROFILE 'Desktop\PowerForge-Benchmarks'),
  [string]$PresentMonCsv,
  [string]$DefenderEtl,
  [string]$StateDirectory = (Join-Path $env:ProgramData "$Label\Service\state"),
  [string[]]$ProcessNames = @("$($Label.ToLower())-service","$($Label.ToLower())-control","$($Label.ToLower())-hotkey-helper")
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $OutputDirectory ("{0}-{1}" -f $Label,(Get-Date -Format 'yyyyMMdd-HHmmss'))
$null = New-Item -ItemType Directory -Path $root -Force
# I/O transfer byte counters include pipes/devices and are NOT physical disk bytes.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PowerForgeBenchIO {
 [StructLayout(LayoutKind.Sequential)] public struct Counters {
  public UInt64 ReadOps,WriteOps,OtherOps,ReadBytes,WriteBytes,OtherBytes;
 }
 [DllImport("kernel32.dll", SetLastError=true)]
 public static extern bool GetProcessIoCounters(IntPtr h, out Counters c);
}
'@
function Read-Files {
  $files = @{}
  if (Test-Path -LiteralPath $StateDirectory) {
    Get-ChildItem -LiteralPath $StateDirectory -File -ErrorAction SilentlyContinue | ForEach-Object {
      $files[$_.Name] = "$($_.LastWriteTimeUtc.Ticks):$($_.Length)"
    }
  }
  return $files
}
function Get-ControllerProcesses {
  foreach ($p in @(Get-Process -Name $ProcessNames -ErrorAction SilentlyContinue)) {
    try {
      $io = [PowerForgeBenchIO+Counters]::new()
      $ok = [PowerForgeBenchIO]::GetProcessIoCounters($p.Handle,[ref]$io)
      [pscustomobject]@{
        key = "$($p.Id):$($p.StartTime.ToUniversalTime().Ticks)"
        name = $p.ProcessName
        cpu = $p.TotalProcessorTime.TotalSeconds
        private = $p.PrivateMemorySize64
        working = $p.WorkingSet64
        writeBytes = if($ok) { $io.WriteBytes } else { $null }
        writeOps = if($ok) { $io.WriteOps } else { $null }
      }
    } catch { Write-Warning "Process $($p.Id) disappeared or could not be sampled." }
    finally { $p.Dispose() }
  }
}
$logical = [Environment]::ProcessorCount
$watch = [Diagnostics.Stopwatch]::StartNew()
$previous = @{}
$oldFiles = Read-Files
$changes = 0
$rows = [Collections.Generic.List[object]]::new()
$missingIntervals = 0
$totalCpu = 0.0
$totalServiceCpu = 0.0
$totalIoBytes = 0.0
$totalIoOps = 0.0
$lastSampleTime = 0.0
Write-Host "Sampling $Label for $DurationSeconds seconds. Use the same CS2 demo/settings and controller state in both trials."
while ($true) {
  $now = $watch.Elapsed.TotalSeconds
  $dt = $now - $lastSampleTime
  $new = @{}
  $cpuDelta = 0.0
  $serviceCpuDelta = 0.0
  $bytesDelta = 0.0
  $opsDelta = 0.0
  $privateBytes = 0
  $workingBytes = 0
  $valid = ($previous.Count -gt 0)
  foreach ($p in @(Get-ControllerProcesses)) {
    $new[$p.key] = $p
    $privateBytes += $p.private
    $workingBytes += $p.working
    if ($previous.ContainsKey($p.key)) {
      $before = $previous[$p.key]
      $delta = [Math]::Max(0,$p.cpu-$before.cpu)
      $cpuDelta += $delta
      if ($p.name -like "*-service") { $serviceCpuDelta += $delta }
      if ($null -ne $p.writeBytes -and $null -ne $before.writeBytes) {
        $bytesDelta += [Math]::Max(0,([double]$p.writeBytes-[double]$before.writeBytes))
        $opsDelta += [Math]::Max(0,([double]$p.writeOps-[double]$before.writeOps))
      } else { $valid = $false }
    } else { $valid = $false }
  }
  foreach ($key in $previous.Keys) { if (-not $new.ContainsKey($key)) { $valid = $false } }
  $files = Read-Files
  $changed = 0
  foreach ($name in $files.Keys) {
    if(-not $oldFiles.ContainsKey($name) -or $oldFiles[$name] -ne $files[$name]) { $changed++ }
  }
  foreach ($name in $oldFiles.Keys) { if(-not $files.ContainsKey($name)) { $changed++ } }
  $changes += $changed
  if($rows.Count -gt 0) {
    if(-not $valid) { $missingIntervals++ }
    $totalCpu += $cpuDelta
    $totalServiceCpu += $serviceCpuDelta
    $totalIoBytes += $bytesDelta
    $totalIoOps += $opsDelta
  }
  $rows.Add([pscustomobject]@{
    elapsedSeconds=[Math]::Round($now,3); processes=$new.Count; intervalValid=$valid
    totalCpuPercent=if($valid -and $dt -gt 0){[Math]::Round(100*$cpuDelta/($dt*$logical),4)}else{$null}
    serviceCpuPercent=if($valid -and $dt -gt 0){[Math]::Round(100*$serviceCpuDelta/($dt*$logical),4)}else{$null}
    privateMiB=[Math]::Round($privateBytes/1MB,2); workingMiB=[Math]::Round($workingBytes/1MB,2)
    ioWriteBytes=$bytesDelta; ioWriteOperations=$opsDelta; changedStateFiles=$changed
  })
  $previous=$new; $oldFiles=$files; $lastSampleTime=$now
  if($now -ge $DurationSeconds) { break }
  Start-Sleep -Milliseconds ([int](1000*[Math]::Min($SampleSeconds,$DurationSeconds-$now)))
}
$elapsed = $watch.Elapsed.TotalSeconds
$rows | Export-Csv (Join-Path $root 'samples.csv') -NoTypeInformation
$summary = [ordered]@{
  label=$Label; elapsedSeconds=$elapsed; logicalProcessors=$logical; sampleSeconds=$SampleSeconds
  processNames=$ProcessNames; missingOrPartialIntervals=$missingIntervals
  averageTotalCpuPercent=if($missingIntervals -eq 0 -and $previous.Count -gt 0){100*$totalCpu/($elapsed*$logical)}else{$null}
  averageServiceCpuPercent=if($missingIntervals -eq 0 -and $previous.Values.name -like "*-service"){100*$totalServiceCpu/($elapsed*$logical)}else{$null}
  processIoWriteBytesObserved=$totalIoBytes; processIoWriteOperationsObserved=$totalIoOps
  stateFileChangesObservedLowerBound=$changes
  maximumPrivateMiB=($rows | Measure-Object privateMiB -Maximum).Maximum
  note='I/O counters include pipes/devices; state-file changes are sampled lower bounds, not exact write counts. Use a separate ETW/WPR File I/O capture for exact paths and events.'
}
if($PresentMonCsv) {
  $frames = @(Import-Csv -LiteralPath $PresentMonCsv)
  if($frames.Count -eq 0) { throw 'PresentMon CSV is empty.' }
  if($frames[0].PSObject.Properties.Name -contains 'Application') {
    $frames = @($frames | Where-Object { [IO.Path]::GetFileName($_.Application) -ieq 'cs2.exe' })
  } else { throw 'PresentMon CSV needs an Application field to isolate CS2.' }
  $times = @($frames | ForEach-Object {
    $number = 0.0
    if([double]::TryParse($_.MsBetweenPresents,[Globalization.NumberStyles]::Float,[Globalization.CultureInfo]::InvariantCulture,[ref]$number) -and $number -gt 0 -and -not [double]::IsNaN($number) -and -not [double]::IsInfinity($number)) { $number }
  } | Sort-Object)
  if($times.Count -eq 0) { throw 'No valid CS2 MsBetweenPresents values.' }
  function Percentile([double]$q) { $times[[Math]::Max(0,[int][Math]::Ceiling($q*$times.Count)-1)] }
  $sum = ($times | Measure-Object -Sum).Sum
  $summary.presentMon=[ordered]@{
    frames=$times.Count; avgFps=1000*$times.Count/$sum; medianMs=(Percentile .5)
    p99Ms=(Percentile .99); p999Ms=(Percentile .999); worstMs=$times[-1]
    above25ms=@($times|Where-Object {$_ -gt 25}).Count
    above50ms=@($times|Where-Object {$_ -gt 50}).Count
  }
}
if($DefenderEtl) {
  if(-not (Get-Command Get-MpPerformanceReport -ErrorAction SilentlyContinue)) { throw 'Defender Performance Analyzer cmdlets are unavailable.' }
  Get-MpPerformanceReport -Path $DefenderEtl -TopFiles 30 -TopProcesses 20 -TopScans 30 |
    Out-String -Width 240 | Set-Content (Join-Path $root 'defender-report.txt')
}
$summary | ConvertTo-Json -Depth 8 | Set-Content (Join-Path $root 'summary.json')
Write-Host "Saved benchmark: $root"
