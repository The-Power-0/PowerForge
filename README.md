<div align="center">

<img src="assets/brand/powerforge-banner.svg" alt="PowerForge Thermal Guardian — metallic shield, blue and red cooling fan, and angular Nitro N" width="640" />

# PowerForge

**Precision cooling and responsive hardware control for Windows gaming laptops — engineered to stay out of your game's way.**

[![Release status](https://img.shields.io/badge/Status-Alpha-DC1734?style=for-the-badge)](#release-status)
[![Windows x64](https://img.shields.io/badge/Platform-Windows%20x64-30303B?style=for-the-badge&logo=windows&logoColor=white)](#compatibility)
[![Gaming Mode](https://img.shields.io/badge/Feature-Gaming%20Mode-009DDA?style=for-the-badge)](#gaming-mode)
[![Builds](https://img.shields.io/badge/Build-GitHub%20Actions-506B84?style=for-the-badge&logo=github&logoColor=white)](https://github.com/The-Power-0/PowerForge/actions)

*An independent development fork of [AeroForge](https://github.com/Faxcon/aeroforge-nitrosense-alternative-testing) by Noah and contributors, maintained by The Power. Not affiliated with Acer or NVIDIA.*

[Status](#release-status) · [Features](#features) · [Cooling](#fan-control) · [Gaming Mode](#gaming-mode) · [Compatibility](#compatibility) · [Setup](#installation--migration) · [Development](#development)

</div>

---

## Native Thermal Engine (0.2.0 alpha.1)

Development candidate built on the alpha.2 release. One dedicated Acer firmware
worker, demand-based monitoring, serialized profile restoration, conservative
custom cooling and asynchronous desktop initialization. See the
[architecture and on-device validation plan](docs/NATIVE-THERMAL-ENGINE.md).
The alpha.2 public release remains the published baseline.

## Start here

PowerForge is a **Windows laptop cooling and hardware-management utility** being developed for Acer Nitro systems. It builds on AeroForge's desktop interface and hardware-facing service, with a focus on lower background activity, faster control feedback and fewer unnecessary disk writes.

| What you want to do | Where to start |
| --- | --- |
| Check whether a PowerForge installer is available | [Release status](#release-status) and [GitHub Releases](https://github.com/The-Power-0/PowerForge/releases). |
| Understand what changes from AeroForge | [Features](#features) and [architecture](#architecture--performance). |
| Control cooling with automatic, maximum or custom fan curves | [Fan control](#fan-control). |
| Reduce nonessential monitoring while gaming | [Gaming Mode](#gaming-mode). |
| Check your laptop or plan a migration | [Compatibility](#compatibility) and [installation & migration](#installation--migration). |
| Build or diagnose the alpha | [Development](#development) and [diagnostics](#diagnostics--support). |

## Release status

**[PowerForge v0.1.0-alpha.1](https://github.com/The-Power-0/PowerForge/releases/tag/v0.1.0-alpha.1) is the initial Windows alpha.**

The initial release has an unsigned x64 installer and SHA-256 checksums. The profile switching, idle monitoring and Thermal Guardian updates described below are under development for the next build. Physical fan response, thermal behavior and CS2 frame times still need validation on the target laptop.

| Item | Status |
| --- | --- |
| Application source | PowerForge alpha development branch |
| Windows CI and regression checks | [Passed for the alpha candidate](https://github.com/The-Power-0/PowerForge/actions/runs/50174962219) |
| NSIS x64 setup | [Initial alpha build](https://github.com/The-Power-0/PowerForge/actions/runs/50174962299) |
| Physical laptop validation | Pending |
| Installer migration / rollback validation | Pending |
| Measured FPS, frame-time and Defender overhead | Pending |
| Upstream redistribution permission / project license | Not established |

See [GitHub Releases](https://github.com/The-Power-0/PowerForge/releases) for any public artifacts. This README does not advertise the alpha as a stable or production-ready installer.

<details>
<summary><strong>Repository layout and candidate version</strong></summary>

| Branch | Purpose |
| --- | --- |
| [`main`](https://github.com/The-Power-0/PowerForge/tree/main) | Repository landing page and inherited AeroForge baseline (with PowerForge documentation and branding). |
| [`powerforge/development`](https://github.com/The-Power-0/PowerForge/tree/powerforge/development) | Rebranded PowerForge alpha code and development documentation. |
| [`powerforge/installer-build`](https://github.com/The-Power-0/PowerForge/tree/powerforge/installer-build) | Packaging workflow for the pinned initial candidate; not a general development branch. |
| [`powerforge/initial-release`](https://github.com/The-Power-0/PowerForge/tree/powerforge/initial-release) | Earlier preparation checkpoint. |

The initial candidate is pinned to [`5ec0f4c`](https://github.com/The-Power-0/PowerForge/commit/5ec0f4c07f943baf2259505274e64e29a031e411). The manifest version is `0.1.0-alpha.1`. Its release packaging workflow expects:

- `PowerForge-v0.1.0-alpha.1-windows-x64-setup.exe`
- `SHA256SUMS.txt`

The initial packaging workflow is pinned to the original alpha. Build future installers from a validated development revision that includes the new release artwork.

</details>

## Next Windows build

The [performance branch](https://github.com/The-Power-0/PowerForge/tree/powerforge/performance) includes the Thermal Guardian desktop mark, Windows icons and setup artwork. The previously built alpha is unchanged. The performance release candidate version is `0.1.0-alpha.2`. Run `npm run brand` with Inkscape and ImageMagick on PATH after changing the artwork. The standard build verifies the checked-in assets without those tools.

## Profile switching and idle behavior

- Clicking a preset immediately submits the first command. While a write is in flight the latest pending fan and power choices are retained. Only continuous CPU slider edits use a 120 ms delay. Response times include queuing, the service call and desktop settings persistence. Check RPM separately.
- The desktop pauses dashboard polls on blur. In Auto and Max, monitoring workers park after the six-second demand window expires. Returning to the window requests fresh data. Custom curves keep temperature control running even when minimized.
- Standard fan, sensor and power policy paths use native Windows APIs. Setup, smart charging, updates and diagnostics can still use external tools. Reopening the app within ten minutes reuses a matching successful charging result from the running service. Manual changes always go through to hardware.

## Features

| | |
| --- | --- |
| **Fan profiles** | Auto, Max and Custom cooling through supported Acer firmware interfaces. |
| **Dual custom curves** | CPU and GPU temperature/speed curves, retained from the AeroForge control model. |
| **Power profiles** | Inherited firmware and Windows power-policy controls where hardware supports them. |
| **Responsive commands** | The ordinary auto/max path removes redundant optional GPU queries and the fixed half-second waiting period. |
| **Lightweight telemetry** | Live service snapshots travel through a local named pipe rather than continuously rewriting telemetry JSON files. |
| **Gaming Mode** | Optional reduced nonessential monitoring for Auto and Max cooling presets, while preserving Custom curve cadence. |
| **GPU-aware sampling** | Optional NVIDIA telemetry is limited to Custom cooling or a focused AC-powered dashboard outside Gaming Mode. |
| **Persistent configuration** | Durable settings are saved only when configuration changes; transient state stays in memory. |
| **Diagnostics** | On-demand service snapshots, IPC timing, benchmark tooling and bounded diagnostic logging. |
| **Independent Windows identity** | PowerForge service, executable, application ID and data paths on the alpha branch. |

The inherited charging cap and boot-image screens are not evidence that all displayed hardware settings are implemented on every laptop. EFI boot-logo writes are blocked on the interactive service pipe in the PowerForge checkpoint. Treat unsupported or unavailable controls as such.

## Fan control

PowerForge retains the purpose of AeroForge's hardware controller while reworking how fan requests, status and background work are handled.

| Mode | Behavior |
| --- | --- |
| **Auto** | Uses the supported firmware's automatic fan behavior. |
| **Max** | Requests maximum cooling through the supported firmware path. |
| **Custom** | Calculates CPU and GPU fan targets from independent temperature curves and periodically reapplies them. |

Service acceptance, the requested mode, and measured physical fan RPM are separate concepts. A successful command response alone does **not** prove the fans changed speed. Check live temperatures and RPM when validating controls.

<details>
<summary><strong>Fan response, sensor handling and startup</strong></summary>

- The service's direct Acer control path uses the inherited `AcerGamingFunction` interface on supported hardware; it does not require NitroSense's proprietary local socket for fan writes.
- PowerForge removes unnecessary NVIDIA power readbacks and a fixed delay from ordinary auto/max fan changes.
- Newer UI control actions invalidate older results so a delayed poll cannot overwrite a more recent requested state.
- Startup attempts fan restoration before restoring power settings, using bounded retries and separately timed GPU work.
- Delayed automatic startup remains the documented default until cold-boot tests establish the behavior of immediate startup.
- The development checkpoint uses a conservative maximum-cooling fallback when a custom curve loses its temperature input. That path needs physical validation.
- Custom fan curves retain their existing temperature and control sampling cadence in Gaming Mode.

Never disable firmware thermal safeguards. Validate Auto, Max, Custom, cold boots, sleep/resume, and sensor-failure recovery on the exact laptop before relying on the service.

</details>

## Gaming Mode

**Reduce nonessential background monitoring without modifying the game or relaxing cooling control.**

The performance branch defaults to automatic CS2 detection. The initial alpha defaulted to off. In supported Auto and Max fan modes, it increases the interval between nonessential telemetry refreshes while keeping Custom fan control unchanged.

| Monitoring | Gaming Mode active in Auto / Max |
| --- | --- |
| General telemetry | 2 seconds while focused |
| Low-level telemetry | 3 seconds |
| Active NVIDIA refresh | Paused |
| Auto mode game detection | Read-only executable-name check every 5 seconds while the dashboard requests data |
| Custom fan-control cadence | Unchanged |

<details>
<summary><strong>Configuration in the development candidate</strong></summary>

The service reads an administrator-owned configuration file at startup:

```text
%ProgramData%\PowerForge\Service\state\gaming-mode.json
```

Example for automatic activation with Counter-Strike 2:

```json
{
  "mode": "auto",
  "games": ["cs2.exe"]
}
```

Valid modes are `auto`, `on` and `off`. The default for the next build is `auto` with `cs2.exe`. This is an early configuration mechanism, not a completed Gaming Mode settings UI. Keep the service state directory administrator-controlled.

PowerForge does not inject code into games, change game files, disable Defender, or add antivirus exclusions as part of Gaming Mode. No FPS uplift, latency reduction, or frame-time improvement is claimed until repeatable matched benchmarks are available.

</details>

## Architecture & performance

<div align="center">

**POWERFORGE DESKTOP UI** ↔ **LOCAL NAMED PIPE** ↔ **POWERFORGE SERVICE** ↔ **SUPPORTED HARDWARE INTERFACES**

</div>

PowerForge separates interactive UI work from hardware control. The development branch replaces the inherited repeated telemetry snapshot file writes with in-memory worker snapshots and an aggregate named-pipe request.

<details>
<summary><strong>Service design, polling, persistence and hardware interfaces</strong></summary>

| Component | Implementation |
| --- | --- |
| Desktop UI | React 19, TypeScript, Vite and Tauri 2 / WebView2 |
| Hardware service | Rust Windows service, with capability, telemetry, persistence and IPC workers |
| Local service identity | `PowerForgeService` |
| Local IPC | `\\.\pipe\PowerForgeService` |
| Durable service settings | `%ProgramData%\PowerForge\Service\state` |
| Fan / platform writes | Supported Acer firmware/WMI methods; Windows power policy readback where applicable |
| GPU telemetry | Optional NVML queries on a separate worker. Only temperature is needed for background Custom cooling. |
| Debugging | On-demand diagnostic RPC and bounded warning/error logs; no continuous diagnostic export |

PowerForge's aggregate poll runs without relying on stale disk snapshots, pauses UI sampling on loss of focus and separates requested from last service-accepted fan modes. Durable changes use serialized, atomic settings writes, while transient readbacks stay in memory.

The local transport has received initial hardening, but a complete privilege-boundary audit, bounded request handling and comprehensive recovery tests remain outstanding. Keep firmware write operations restricted and do not treat local IPC as a finished security audit.

The project aims to lower unnecessary CPU and I/O activity, not promise a specific CPU percentage or FPS increase. See the [engineering audit and benchmarking protocol](https://github.com/The-Power-0/PowerForge/blob/powerforge/development/docs/POWERFORGE-DEVELOPMENT.md).

</details>

## Compatibility

PowerForge's first target is the **Acer Nitro V 15 ANV15-51**.

| Component | Initial development target |
| --- | --- |
| Laptop | Acer Nitro V 15 ANV15-51 |
| Operating system | Windows 11, x64 |
| Processor | Intel Core i5-13420H |
| Graphics | NVIDIA GeForce RTX 3050 Laptop GPU (6 GB target) |
| Runtime | Microsoft Edge WebView2 |
| Hardware support | Model- and firmware-dependent Acer interfaces |

This is the intended validation configuration, **not** a certified compatibility list. Other Nitro models, Predator systems and non-Acer laptops are not guaranteed to work. Firmware revisions, GPU configurations and Windows drivers can change available features.

## Installation & migration

PowerForge is currently an experimental alpha. Do not replace a working laptop controller with an unvalidated build unless you can supervise the hardware and restore the original setup.

<details>
<summary><strong>Planned installation flow for the alpha setup</strong></summary>

1. Review [release status](#release-status), release notes and applicable hardware limitations.
2. Back up the current controller's settings and retain a way to reinstall your existing software.
3. Remove AeroForge separately before installing PowerForge. Do not run both services.
4. If the candidate setup detects a machine-wide NitroSense installation, it asks for confirmation before invoking the registered vendor uninstaller. Cancelling or failed removal aborts setup.
5. Per-user NitroSense installations must be removed through Windows Settings. A detected reboot requirement must be completed before retrying.
6. The installer checks for known competing controllers before installing its own service. It does not promise to detect every other fan utility.
7. After installation, supervise requested mode, physical RPM and temperature across Auto, Max, Custom, startup and resume. Stop testing and restore your known-working controller if the results are unexpected.

PowerForge must not operate alongside NitroSense, AeroForge or another utility that writes the same firmware/embedded-controller settings. Rollback and staged settings migration require further validation; automatic migration is not promised.

</details>

## Diagnostics & support

For PowerForge-specific bugs or feedback, use the [PowerForge issue tracker](https://github.com/The-Power-0/PowerForge/issues). Include your model, Windows revision, GPU, firmware version, selected fan mode, what you expected, and what actually happened.

<details>
<summary><strong>Read-only service diagnostics and benchmark tooling</strong></summary>

On the PowerForge development branch, check the service status and run its on-demand diagnostic export from a suitable Windows PowerShell session:

```powershell
Get-Service PowerForgeService
.\scripts\Export-PowerForgeDiagnostics.ps1
```

The export writes a JSON report to the Desktop. It includes local hardware identity, paths, process information and live service snapshots. Inspect the file and remove personal or sensitive details before sharing it.

The development branch also contains `Measure-PowerForge.ps1` and `Compare-PowerForgeBenchmarks.ps1`. Follow the [matched benchmark protocol](https://github.com/The-Power-0/PowerForge/blob/powerforge/development/docs/POWERFORGE-DEVELOPMENT.md#benchmark-protocol-read-only-sampler) for comparable CPU, process I/O, FPS and frame-time results. Process I/O counters are not physical disk write measurements.

For the original AeroForge controls and diagnostics, see [upstream documentation](docs/UPSTREAM-README.md) and the [upstream project](https://github.com/Faxcon/aeroforge-nitrosense-alternative-testing).

</details>

## Development

Use the **PowerForge development branch**, rather than the inherited application source on `main`, for alpha work.

<details>
<summary><strong>Windows build prerequisites, local commands and validation</strong></summary>

Prerequisites:

- Node.js/npm suitable for the repository's locked dependencies (the alpha CI uses Node.js 24).
- Stable Rust MSVC toolchain.
- Visual Studio Build Tools with MSVC and Windows SDK components.
- Microsoft Edge WebView2 runtime.

Clone and select the PowerForge branch:

```powershell
git clone https://github.com/The-Power-0/PowerForge.git
cd PowerForge
git switch powerforge/development
npm.cmd ci
npm.cmd run dev
```

Compile and validate the development candidate:

```powershell
npm.cmd run build
npm.cmd run lint
node --test tests/profile-queue.mjs
cargo test --locked --manifest-path aeroforge-service/Cargo.toml
cargo check --locked --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --locked --manifest-path tests/snapshot-store/Cargo.toml
```

For authorized Windows packaging work, the candidate build workflow prepares its bundled service resources and invokes the Tauri NSIS target:

```powershell
.\scripts\Prepare-BundleResources.ps1
npm.cmd run tauri:build -- --config src-tauri/tauri.packaging.conf.json --bundles nsis
```

The installer output is under `src-tauri/target/release/bundle/nsis/`. Building an installer does not certify hardware behavior or grant permission to redistribute it. Do not run the historical AeroForge installer or portable scripts from the PowerForge development branch.

Further reading:

- [PowerForge development audit, test gates and benchmark plan](https://github.com/The-Power-0/PowerForge/blob/powerforge/development/docs/POWERFORGE-DEVELOPMENT.md)
- [GitHub Actions](https://github.com/The-Power-0/PowerForge/actions)

</details>

## Credits, license & project identity

PowerForge is derived from [AeroForge / AeroForge NitroSense Alternative](https://github.com/Faxcon/aeroforge-nitrosense-alternative-testing) by Noah and contributors. The upstream project history, [original README](docs/UPSTREAM-README.md), and applicable third-party notices are preserved.

The upstream repository does **not** currently declare a project-wide software license in the audited source. The presence of a public GitHub fork and third-party component licenses does not establish a project-wide open-source license or authorization to distribute changed binaries. Redistribution permission and the applicable notices remain to be clarified; no new license is asserted here on behalf of upstream authors.

The **Thermal Guardian** artwork uses a red/blue fan and metallic shield with a vector reconstruction of the Nitro N from a reference image. Acer and Nitro are associated with Acer Incorporated; their marks remain their respective owner's. PowerForge is an independent project, not an official Acer product or endorsement. The artwork does not establish trademark permission.

## The Power project family

| Project | Role |
| --- | --- |
| **PowerForge** | Windows laptop cooling and hardware control |
| [PowerPlay](https://github.com/The-Power-0/PowerPlay) | Fire TV Plex playback, PowerShuffle and audio calibration |
| [PowerLink](https://github.com/The-Power-0/PowerLink) | Home Assistant companion for PowerPlay and room-to-room playback |
| [HomeVision](https://github.com/The-Power-0/HomeVision) | Android TV / Fire TV fullscreen dashboard kiosk |

These are independently maintained projects with separate compatibility, release and licensing status. No other Power project is required to use PowerForge.

<div align="center">

<img src="assets/brand/powerforge-icon.svg" alt="PowerForge Thermal Guardian icon" width="96" />

**PowerForge**

*Cooling. Control. Performance.*

[Releases](https://github.com/The-Power-0/PowerForge/releases) · [Development](https://github.com/The-Power-0/PowerForge/tree/powerforge/development) · [Report an issue](https://github.com/The-Power-0/PowerForge/issues)

</div>
