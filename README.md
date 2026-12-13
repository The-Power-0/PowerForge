# PowerForge Control

Windows laptop fan and hardware management by The Power, derived from [AeroForge](https://github.com/Faxcon/aeroforge-nitrosense-alternative-testing) by Noah and contributors. See [original documentation and credits](docs/UPSTREAM-README.md). Vendor notices and the upstream history are retained.

**Development only — no supported installer yet.** NSIS builds deliberately refuse installation. Do not use upstream setup scripts or run two hardware controllers together. The Windows workflow compiles a candidate without publishing it. [Release blockers](https://github.com/The-Power-0/PowerForge/issues) include redistribution rights, hardware validation, IPC and safe migration.

## What changed
- Live service snapshots travel through a local named pipe, not periodic telemetry JSON files. Configuration remains persistent.
- The ordinary fan command path skips redundant GPU queries and the fixed half-second wait. Service acceptance is not physical RPM confirmation.
- Optional Gaming Mode reduces nonessential monitoring for Auto and Max. Custom cooling keeps its existing sampling cadence.

## Development diagnostics
The service identity is PowerForgeService. Its machine state is under %ProgramData%\PowerForge\Service\state. Gaming Mode reads gaming-mode.json at startup; example: `{"mode":"auto","games":["cs2.exe"]}`. Use "on" or "off" for a manual override. The default is off.

If controls are unavailable, check service status and collect an on-demand report with scripts/Export-PowerForgeDiagnostics.ps1. Do not bypass the installer, modify Defender, or load a second EC controller. Keep the existing AeroForge installation and settings until rollback testing passes.

See the [engineering audit and benchmark protocol](docs/POWERFORGE-DEVELOPMENT.md). No frame-time improvement is claimed before matched tests.
