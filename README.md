# PowerForge Control

Windows laptop fan and hardware management by The Power, derived from [AeroForge](https://github.com/Faxcon/aeroforge-nitrosense-alternative-testing) by Noah and contributors. See [original documentation and credits](docs/UPSTREAM-README.md). Vendor notices and the upstream history are retained.

**Draft alpha — not publicly distributed.** Setup is designed to detect machine-wide NitroSense packages and ask for consent to uninstall them. It stops on errors, cancellation, remaining known controllers, or a required reboot. Existing AeroForge must be uninstalled separately. Never run two hardware controllers together. Windows CI compiles a candidate without distributing it; the upstream project's applicable redistribution permission and hardware validation remain outstanding. The source repository has no declared project-wide license.

## What changed
- Live service snapshots travel through a local named pipe, not periodic telemetry JSON files. Configuration remains persistent.
- The ordinary fan command path skips redundant GPU queries and the fixed half-second wait. Service acceptance is not physical RPM confirmation.
- Optional Gaming Mode reduces nonessential monitoring for Auto and Max. Custom cooling keeps its existing sampling cadence.

## Profile switching and idle behavior

- Clicking a preset immediately submits the first command. While a write is in flight the latest pending fan and power choices are retained. Only continuous CPU slider edits use a 120 ms delay. Response times include queuing, the service call and desktop settings persistence. Check RPM separately.
- The desktop pauses dashboard polls on blur. In Auto and Max, monitoring workers park after the six-second demand window expires. Returning to the window requests fresh data. Custom curves keep temperature control running even when minimized.
- Standard fan, sensor and power policy paths use native Windows APIs. Separate setup, charging, update and diagnostic operations may still use external tools.

## Development diagnostics
The service identity is PowerForgeService. Its machine state is under %ProgramData%\PowerForge\Service\state. Gaming Mode reads gaming-mode.json at startup; example: `{"mode":"auto","games":["cs2.exe"]}`. Use "on" or "off" for a manual override. The default is automatic detection of cs2.exe.

If controls are unavailable, check service status and collect an on-demand report with scripts/Export-PowerForgeDiagnostics.ps1. Do not bypass the installer, modify Defender, or load a second EC controller. Keep the existing AeroForge installation and settings until rollback testing passes.

See the [engineering audit and benchmark protocol](docs/POWERFORGE-DEVELOPMENT.md). No frame-time improvement is claimed before matched tests.
