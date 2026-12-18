# PowerForge — development checkpoint

**Status:** development prototype, not a release, not hardware-validated, not a ready-to-install Windows binary. Do not install on production hardware until a Windows build and safety test pass. The native GitHub fork is The-Power-0/PowerForge.

## Performance branch verification

Run `node --test tests/profile-queue.mjs` with Node 24 and the existing Windows service and desktop checks. On the target laptop, record cold and warm click-to-reply times separately for each preset. Check actual mode, RPM and power policy after rapid alternating clicks and after suspend/resume. Test unavailable service and missing sensor behavior. A service reply alone does not verify a firmware change.

Compare matched idle and CS2 sessions with only one controller installed at a time. Include the service, UI, WebView and child processes in CPU and process-start counts. Compare focused, unfocused and closed windows after 10 seconds of settling. Verify that Auto and Max stop sensor reads and that Custom continues thermal protection. Record frame-time percentiles and temperatures with the same workload and settings for each run.

The following audit describes earlier development. See the README for current defaults.

## Baseline and attribution

Source: https://github.com/Faxcon/aeroforge-nitrosense-alternative-testing

Pinned baseline: `e9431a6e967f1e4f07ac7a78cdb0d5fa24fed4d2` (nvidia idle power consumption fix). The last tagged upstream release is v0.13.6, although the project's manifests declare v0.13.5. The original authors' source history, embedded vendor notices, WinRing0 license and PawnIO COPYING file must be preserved.

The public description says open source, but the root project has no license file, the manifest license is empty, and GitHub's API reports no repository license. Do not interpret third-party licenses as covering the project. Obtain explicit written redistribution/modification permission or an appropriate project-wide license before distributing changed binaries. Native GitHub forks are allowed by GitHub's terms; that permission is not a general off-platform distribution license. Do not add a license on the upstream authors' behalf.

## Audit findings

- The first public commit (`36ab5f8`, April 24, 2026) already sets delayed automatic service startup; its README attributes that to avoiding early-boot NVIDIA initialization. No specific driver version, crash reproduction, error code, or documented fix was located in the repository history.
- `407c8f8` preserves delayed startup; `dc5e451` and `f33d82e` extend installer diagnostic and service paths. Later commits `668cf4f`, `80f4fb4`, `c938747`, `9a10632`, `1fab603` and `e9431a6` concern dGPU idle/wakeup behavior, not proof that the original startup concern is eliminated.
- Rust service supervisor publishes a disk JSON file on each worker event and each timeout. Telemetry writes roughly every 333 ms plus sampling time; low-level worker every second; capability and persistence periodically. The UI's fast path reads those JSON files, despite an existing named pipe.
- Fan auto/max commands perform optional NVIDIA power readback twice and wait 500 ms; duplicate firmware RPM verification also adds latency. A power-profile restore can use a previously captured fan mode after a newer GUI action. Custom curve refresh already has a fan lock; retain it and avoid stale state.
- Service IPC is one request at a time. A long hardware call can delay a read or other command. Existing authenticated-user ACL also permits broader access than appropriate for privileged operations. Stage 1 hardens local-only transport but is not a complete privilege-boundary audit.
- The inherited installer can uninstall NitroSense and recursively clean an existing installation directory; it is not a safe side-by-side migration installer. The inherited updater pointed at an upstream repository; this checkpoint redirects it to the intended fork.

## Implemented on the development branch

1. Shared, process-local snapshot store for supervisor, telemetry, capabilities, low-level and persistence; typed JSON objects travel over the existing named pipe without periodic snapshot file writes.
2. Single aggregate `getPollSnapshot` read. GUI stops background polling when hidden, dispatches poll I/O through a blocking worker, and rejects results captured before a newer control action. It distinguishes requested fan mode from last service-accepted mode (not verified RPM). No stale disk snapshots can imply a live pipe.
3. Durable control state is initialized once from existing settings. Read-modify-write changes serialize under a lock; only durable configuration changes trigger an atomic disk replacement. Runtime readbacks/errors remain in memory. Transient log output defaults to rate-limited WARN/ERROR, bounded rotation, and opt-in verbose INFO; visible Debug UI may still generate diagnostic logs.
4. Auto/max WMI request path no longer calls optional NVIDIA power queries or the fixed half-second delay; duplicate firmware RPM verification removed. Explicit rejected firmware return values are reported. Firmware APIs and existing speed clamping remain; missing temperature samples use conservative 100% cooling instead of assuming 65 C. This thermal fallback requires hardware validation.
5. Startup attempts fan restoration first with bounded retries, then a separate thread restores power and reloads the latest fan state under the fan lock. GPU sampling runs independently. Power mutations have their own lock; NVIDIA library-load failures no longer remain permanently cached. Optional immediate service startup switch added to existing installation scripts; delayed startup remains default until cold-boot GPU/hardware tests can confirm safety.
6. Initial Gaming Mode: administrator-owned `ProgramData\PowerForge\Service\state\gaming-mode.json`, read at service start, supports `{"mode":"auto","games":["cs2.exe"]}`, `"on"`, or `"off"`. Default off. Auto mode matches process executable names using a read-only process list at 5-second intervals. When auto/max fan mode is selected and Gaming Mode active, telemetry interval becomes 1 s, low-level interval 3 s, active NVIDIA refresh 3 s. Custom fan control and telemetry cadences are unchanged in gaming mode. No modifications to Windows or game processes.
7. Diagnostic RPC `getDiagnostics`, snapshot ages, worker and selected IPC timing aggregates, and three opt-in sample/compare/export scripts. No continuous diagnostic file writes.
8. Windows GitHub Actions validation workflow and pure host snapshot-store regression tests.

## Build verification and outstanding work

The initial Windows validation workflow passed before rebranding. Recheck the latest commit in Actions for native executable and NSIS results. CI does not install or publish the candidate. NSIS preinstall now checks for existing AeroForge and known controller processes, and prompts to remove machine-wide NitroSense installations, failing closed if removal does not succeed. No real hardware, CS2 or Defender result has been established.

The service, registry, runtime paths, named pipe, GUI and Windows icons use the PowerForge identity. Historical source paths and legacy scripts may still refer to AeroForge. Do not run old installer, portable or uninstall scripts. The startup check rejects an installed AeroForgeService unless stopped and disabled; it does not prevent another controller from being started later. EFI boot-logo writes are blocked on the interactive pipe.

### Staged fan migration (development only)

On first initialization only, the service can read an explicitly staged import-aeroforge-control.json in the PowerForge service state directory. It verifies a byte-for-byte pre-migration-control.json.bak backup before writing control.json. Auto and Max are supported; Custom requires both ascending temperature curves with nondecreasing speeds ending at 100%. Power, tuning and boot settings are not imported. Invalid input blocks the import. Never accept untrusted files or allow non-administrators to write the staging directory. The installer does not yet stage files or automate rollback. Keep the original installation untouched.

## Benchmark protocol (read-only sampler)

Use the same laptop, Windows build, GPU driver, monitor refresh, power mode, fan preset, CS2 version/settings, demo and hardware temperature range. Warm shaders and the game first. Alternate baseline and candidate trials, ideally A/B/B/A with at least three runs per variant; run a separate idle test and minimized/closed GUI test. Never run both controllers simultaneously.

From an elevated Windows PowerShell session (after the candidate is built and hardware tests are approved):

```powershell
.\scripts\Measure-PowerForge.ps1 -Label AeroForge -DurationSeconds 300
# After switching to the candidate exclusively:
.\scripts\Measure-PowerForge.ps1 -Label PowerForge -DurationSeconds 300
```

The sample script records CPU usage relative to all logical processors, peak private memory, process I/O counters, and observed changes in state files. I/O counters include pipe/device transfers: they do NOT measure physical disk bytes. State file metadata observations are a lower bound, not exact write counts. For exact path-level writes use a separate Windows Performance Recorder/ETW File I/O trace under matching conditions.

For CS2 pass a legacy PresentMon CSV with Application and MsBetweenPresents fields using `-PresentMonCsv`. Record a separate Defender ETL using Microsoft's New-MpPerformanceRecording cmdlet, then supply the trace with `-DefenderEtl`. The sampler does not disable Defender, change exclusions or launch a game. Frame-time metrics are app present intervals; specify the capture method and use identical settings. Analyze multiple trials, not one favourable run.

Use `Compare-PowerForgeBenchmarks.ps1 -AeroForgeSummary <summary.json> -PowerForgeSummary <summary.json>` to compare trials. `Export-PowerForgeDiagnostics.ps1` requests an on-demand live report. Review the export before sharing; it includes local paths and hardware details.

The benchmark must compare repeated trials and report average FPS, p99/p99.9 frame time, worst frame, spikes above 25/50 ms, Defender scan counts and cumulative scan duration. No measured candidate values yet.

## Issue queue and acceptance criteria

- P0: project license, dependency redistribution review and upstream attribution.
- P0: Windows service/GUI build and regression CI; release gating and clean installer.
- P0: bounded asynchronous named-pipe server and client deadlines; per-operation authorization, peer identity and local ACL review; reject malformed and stalled clients. Keep boot/EFI and privileged operations separate.
- P0: fan command queue with monotonic request IDs and dedicated worker; acknowledged vs accepted vs measured states, no stale UI updates; explicit cold boot/suspend recovery and hardware interface retry.
- P0: isolate NVIDIA-dependent startup work from fan readiness; investigate power profile reset interactions and old driver race; cold boot and resume tests.
- P0: migration preflight (backup approved settings only, disable/stop prior service, verify no running controller, restore on failure); explicitly consented NitroSense removal (machine-wide only), preserve rollback.
- P1: event subscription or long-poll notification independent of command path; service no longer serializes every GUI poll, adaptive cadence.
- P1: Gaming Mode GUI and safe validated setting RPC, automatic vs manual activation, status, no nonessential game-process/module interrogation.
- P1: complete original visual rebrand, executable/service identifiers, registry and data roots, release naming and updater integration. No upstream auto-update.
- P1: benchmark exact ETW and Defender events plus PresentMon across repeated cold/idle/game tests; quantify service CPU targets and memory stability.
- P1: full hardware validation matrix: ANV15-51, other supported Nitro models, Auto/Max/Custom, thermal sensor failure, firmware rejections, sleep/hibernate, service and GUI restart, mixed GPU modes, hotkey, battery charge, power controls and installer rollback.

## Release safety gates

A binary is not release-ready until both a real Windows build and a supervised hardware test pass. On the actual ANV15-51 verify first that fan control is available after boot and Max persists through GUI and sleep transitions. Verify Auto responds to firmware, Custom never lowers cooling unsafely on missing telemetry, and service termination falls back safely. Only after measuring controls and benchmark results should an alpha be published, with outstanding model support stated. Do not bypass Windows security, use Defender exclusions, or change firmware thermal protections.
