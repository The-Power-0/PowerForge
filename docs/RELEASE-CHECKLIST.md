# PowerForge Windows release checklist

Use this checklist for each Windows installer. A green compile is not a pass for installation, thermal behavior, migration, or CS2 performance.

## Next build

- Use the validated PowerForge development revision. The initial installer workflow pins the original alpha and must stay separate from new versions.
- Set a unique release version across the manifests and lockfiles before tagging. Preserve the published alpha and its checksum.
- Run `node scripts/brand.mjs` and `node --test tests/profile-queue.mjs`. Both the npm and direct Tauri builds check the reviewed Thermal Guardian source artwork and packaged icons.
- Check the Nitro N shield on the installer, setup sidebar, shortcut, taskbar, window header and GPU panel on a clean Windows profile. Record the SHA-256 of the installer under test.

## Before making any installer available
- Record upstream permission for distributing the modified work, and review the licenses of packaged dependencies. Preserve their notices and any applicable source obligations.
- Check the *same commit* passes all Windows CI jobs. Record its SHA, installer SHA-256, build environment, and whether the package has an Authenticode signature.
- Review installer service and state-directory ACLs, IPC authorization and request bounds, and installer rollback. Verify that AeroForge cannot start during the PowerForge trial; the startup guard alone cannot stop another controller from starting later.
- Review the candidate installer in a supervised test before distributing it. NitroSense removal must require explicit consent, stop after refusal or failure, require a restart when needed, and verify no known competing controller is still active. Never ask users to bypass SmartScreen, turn off Defender, or add exclusions.

## On the Acer Nitro V15 ANV15-51
Use AC power, the existing Windows 11 configuration and the original AeroForge settings. Record BIOS and NVIDIA driver versions. Keep a known working firmware Auto mode and a tested rollback procedure available. Confirm firmware-controlled cooling before launching a workload. Stop testing if requested and observed fan behavior disagree or temperature readings become unreliable.

| Test | Pass condition |
|---|---|
| Installation and migration | NitroSense consent/cancellation, completion and failure/restart paths work; AeroForge is uninstalled separately; only PowerForge starts; original configuration backup is intact. |
| Cold boot | Fan controls work as soon as the hardware interface is ready; dGPU-not-ready does not block them. Log boot-to-ready and failed retries. |
| Auto → Max → Auto | Verify actual RPM independently of the GUI labels. Request acknowledgement and hardware observation are timed separately. |
| Rapid Auto/Max/Custom requests | Last accepted request wins. An old poll cannot overwrite the new request, and the app does not claim hardware confirmation without readback. |
| GUI close/reopen and service restart | Closing the app does not change cooling. Opening it reconnects. A service failure yields the documented safe behavior. |
| Sleep and hibernate | Controls and telemetry recover; firmware safety and the active fan mode are verified. |
| Invalid/missing temperature | Conservative cooling behavior verified before load testing. No sustained unsafe cooling requests. |
| Uninstall and rollback | Stop PowerForge, verify it cannot restart, restore the previous AeroForge start configuration and verify Auto. Original settings remain intact. |

## After cooling and rollback pass
- Compare repeated five-minute CS2 captures using identical settings, priorities, Steam overlay state and the same repeatable workload. Do not change the user's graphics settings or priority as part of testing.
- Keep Defender on. Record Defender scanning separately to avoid measurement interference. Track p99 and p99.9 frame time, counts above 25/50 ms, worst frame, service CPU/memory, and path-level writes.
- Publish only the validated installer and matching checksums; document model coverage, outstanding tests, feature limitations and benchmark results. Do not claim an FPS gain from a build result.
