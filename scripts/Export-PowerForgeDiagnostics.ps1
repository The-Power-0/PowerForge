# Read-only, single on-demand diagnostic call. No game interaction.
[CmdletBinding()]
param(
  [string]$PipeName = 'PowerForgeService',
  [string]$Output = (Join-Path $env:USERPROFILE ("Desktop\PowerForge-Diagnostics-{0}.json" -f (Get-Date -Format 'yyyyMMdd-HHmmss')))
)
$ErrorActionPreference='Stop'
$pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $PipeName, [IO.Pipes.PipeDirection]::InOut)
try {
  $timer=[Diagnostics.Stopwatch]::StartNew()
  $pipe.Connect(2000)
  $encoding=[Text.UTF8Encoding]::new($false)
  $writer=[IO.StreamWriter]::new($pipe,$encoding,1024,$true)
  $reader=[IO.StreamReader]::new($pipe,$encoding,$false,1024,$true)
  $writer.AutoFlush=$true
  $writer.WriteLine('{"kind":"getDiagnostics"}')
  $task=$reader.ReadLineAsync()
  if(-not $task.Wait(5000)) { throw 'Diagnostic request timed out.' }
  $response=$task.Result | ConvertFrom-Json
  if($response.kind -ne 'ok') { throw "Diagnostic request failed: $($response.message)" }
  $svc=Get-Process -Name 'aeroforge-service','powerforge-service' -ErrorAction SilentlyContinue |
    Select-Object ProcessName,Id,CPU,WorkingSet64,PrivateMemorySize64
  [ordered]@{
    timestamp=(Get-Date).ToUniversalTime().ToString('o')
    ipcRoundTripMs=$timer.Elapsed.TotalMilliseconds
    process=$svc
    snapshot=$response.payload
  } | ConvertTo-Json -Depth 30 | Set-Content -LiteralPath $Output -Encoding UTF8
  Write-Host "Saved $Output. Inspect before sharing; diagnostics contain hardware identity and local paths."
} finally { $pipe.Dispose() }
