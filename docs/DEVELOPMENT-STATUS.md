# PowerForge initial release status

Base: upstream AeroForge commit e9431a6e967f1e4f07ac7a78cdb0d5fa24fed4d2.

## Changes in this preview
- In-memory worker telemetry and combined named-pipe snapshot reads.
- Durable configuration written only when changed; bounded, rate-limited logs.
- Fan control no longer waits on optional NVIDIA power readback; requested and accepted fan states are distinguished.
- Serialized fan/power restoration; optional immediate service startup for testing. Delayed startup remains the default.
- Opt-in gaming-mode policy and read-only benchmark/diagnostic scripts.

## Outstanding before public installer release
- Windows build and hardware validation (especially boot, resume, automatic/max/custom fan behavior and missing telemetry).
- Installer migration safeguards and full product identity separation; two hardware controllers must never run concurrently.
- Project-wide upstream license/redistribution permission. Preserve all upstream and third-party attribution.
- Per-operation named-pipe authorization, timeouts, and further fault recovery.
- Comparative gaming/Defender benchmarks; no measured performance gain is claimed.

This source preview is not an installation recommendation. Build/validation artifacts are for development use; do not distribute as a production installer.
