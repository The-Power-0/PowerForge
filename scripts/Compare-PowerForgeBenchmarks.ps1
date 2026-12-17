[CmdletBinding()]
param(
 [Parameter(Mandatory)][string]$AeroForgeSummary,
 [Parameter(Mandatory)][string]$PowerForgeSummary
)
$ErrorActionPreference = 'Stop'
$a = Get-Content -Raw -LiteralPath $AeroForgeSummary | ConvertFrom-Json
$p = Get-Content -Raw -LiteralPath $PowerForgeSummary | ConvertFrom-Json
if ($a.label -ne 'AeroForge' -or $p.label -ne 'PowerForge') { throw 'Expected correctly labelled trials.' }
if ($a.logicalProcessors -ne $p.logicalProcessors -or $a.sampleSeconds -ne $p.sampleSeconds -or [Math]::Abs($a.elapsedSeconds-$p.elapsedSeconds) -gt 2) { throw 'Trials differ in host CPU count, sampling cadence, or duration.' }
function Compare-Metric($name,$before,$after) {
 [pscustomobject]@{
   Metric=$name; AeroForge=$before; PowerForge=$after
   Delta=if($null -ne $before -and $null -ne $after){[Math]::Round([double]$after-[double]$before,4)}else{$null}
 }
}
Compare-Metric 'Average service CPU percent' $a.averageServiceCpuPercent $p.averageServiceCpuPercent
Compare-Metric 'Average total CPU percent' $a.averageTotalCpuPercent $p.averageTotalCpuPercent
Compare-Metric 'Process I/O write bytes (not disk-only)' $a.processIoWriteBytesObserved $p.processIoWriteBytesObserved
Compare-Metric 'Observed state file change lower bound' $a.stateFileChangesObservedLowerBound $p.stateFileChangesObservedLowerBound
Compare-Metric 'Peak private MiB' $a.maximumPrivateMiB $p.maximumPrivateMiB
if($a.presentMon -and $p.presentMon) {
 foreach($metric in @('avgFps','medianMs','p99Ms','p999Ms','worstMs','above25ms','above50ms')) {
   Compare-Metric $metric $a.presentMon.$metric $p.presentMon.$metric
 }
}
if($a.missingOrPartialIntervals -or $p.missingOrPartialIntervals) { Write-Warning 'One or more sample intervals are incomplete; repeat before interpreting resource deltas.' }
