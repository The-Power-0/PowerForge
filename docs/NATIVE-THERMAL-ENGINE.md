# PowerForge 0.2.0 Alpha 1 — Native Thermal Engine

## Architecture

The Windows service owns AcerGamingFunction through one dedicated native COM worker.
Command transactions are queued with control priority and are processed serially.
Fan mode plus per-fan speed writes form one transaction. The COM connection, method
signatures, and short-lived sensor snapshot stay on that worker. A failed call
invalidates the connection for the next request; writes are never automatically
replayed by the transport. An executing WMI call cannot be preempted.

The existing named-pipe API, configuration and UI remain compatible. Optional GPU
and low-level CPU providers stay on independent workers so those driver calls
cannot hold up Acer WMI. Firmware temperatures are preferred for custom cooling.
A recent hotter CPU core sample can increase cooling. Each unavailable temperature
requests maximum speed for that fan; NVML and opt-in WinRing are fallback sources
where permitted. Optional GPU and RAPL monitoring are suspended during detected
games, including custom mode, except for essential missing-temperature fallback.

When the dashboard demand lease expires, firmware Auto and Max do not require
continuous hardware samples. Custom samples essential temperatures every second.
Fan targets increase immediately; small downward changes are ignored and larger
reductions are limited to eight percentage points per periodic evaluation.
At CPU 95°C/GPU 85°C or with missing/invalid temperature, the target is 100%.
Existing firmware safety floors and model-specific behavior latches are retained.
The existing five-second custom reinforcement window remains until validated on
real Acer firmware. Failed custom commands attempt firmware Max and report errors.

Fan mode is restored after startup and explicit platform power changes, with
one additional settled reassertion and observed RPM readback. Windows service
resume notifications invalidate in-memory thermal snapshots and the COM connection
and trigger the same recovery sequence. A clean service stop returns Custom to
firmware Auto while keeping the saved custom configuration. RPM observations do
not prove a firmware mode was retained. The correct RPM ranges and retention
behavior must be established for each supported model.

The desktop initializes saved auxiliary settings on a background worker. A small
settings gate prevents explicit preference changes from racing startup restore.
Bootstrap and ongoing aggregate polling do not block the webview. The UI layout
and existing installer migration safeguards are unchanged.

## Diagnostics (read-only)

`GetDiagnostics` now returns `nativeThermalEngine` with request count, WMI method
count, error count, total queue wait and total operation time in microseconds, and
`fanVerification` with the last settled firmware RPM and temperature observation.
Diagnostics no longer extend the dashboard monitoring lease. The existing
`runtime.timings` counters identify worker and IPC duration breakdowns.

Counters are in memory and reset on each service start. No new diagnostic files
are written periodically. The normal log policy still records errors/warnings
and can enable verbose logs for investigation.

## Validation

The Windows CI workflow compiles the service and desktop, runs regression tests,
and produces an isolated installer with checksums. This is an alpha build and
does not imply physical validation.

Use the existing Measure-PowerForge and Compare-PowerForgeBenchmarks scripts
and optionally Windows Performance Recorder on Acer ANV15-51:
- Compare stock NitroSense, alpha.2 and the native thermal engine with equivalent
  AC power, power profiles, fan modes, temperatures and CS2 scenes.
- Test cold boot, Max immediately after service start, a power profile change,
  sleep/resume, idle dashboard, minimizing the app, AC transitions and stop/start.
- Confirm both fan RPMs rise appropriately, firmware Max survives settled changes,
  custom targets rise without hysteresis delay, and sensor loss requests Max.
- Compare background CPU time, wakeups, disk writes, GPU activity, frame-time
  percentiles and DPC/ISR measurements. Verify no routine sensor commands during
  steady Auto/Max with the dashboard closed.
- Keep only one controller installed/running; never bypass firmware safeguards.

The retained reinforcement interval and emergency fallback cannot be treated as
hardware proof. Do not remove them until the exact model's behavior is measured.
