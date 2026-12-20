# State

## Decisions

- 2026-10-13 — Target range: any Linux V4L2 camera. Anyka AV100 + EV200/EV300 first; backend traits must also fit UVC/V4L2-M2M/software encoders.
- 2026-10-13 — Board selection: profile file (`boards/<name>.toml`) + runtime autodetect, override in `camera.conf`. One binary set for all boards.
- 2026-10-13 — No Anyka SDK at runtime. EV boards get pure-Rust reimplementation of the needed libraries; SDK = RE reference only.
- 2026-10-13 — WIP committed as baseline `1ff076e` on `release/0.1.0`.
- Naming (existing): generic crates unprefixed, `anyka-*` only for SDK/hardware crates; metrics `kamoder_*`.

- 2026-10-17 — Audio feature (`.specs/features/audio`): own `audio` service owns ak_pcm; G.711 PCMA 8 kHz on RTSP `/vsN` trackID=1; ONVIF Media1 audio ops + backchannel; web HTTPS self-signed (`--tls-listen`) for browser mic; amp via `lights` (driver polarity wrong).

- 2026-10-17 — OTA (`.specs/features/ota`): A/B on SD (slots/a|b + redundant selector records, kboot shim in boot/, trial guard 600 s, health commit after 180 s); minisign-signed manifest with monotonic seq; GitHub Releases + web upload; admin-click install by default; stable/beta. MTD-by-name + U-Boot env backends host-tested for future firmware.

- 2026-11-01 — RTSP accepts only the ONVIF account (`etc/onvif.secret`); web users never authenticate RTSP (Digest cannot check PBKDF2). UI says so.
- 2026-11-01 — Follow on the AV100 uses guided mode: detect on fixed sensor 0, aim the head (sensor 1) absolutely. Vendor-recovered formulas to be ported for the relative mode (`.specs/features/follow-movement` FOL-24..27).
- 2026-11-01 — Reverse engineering: Ghidra headless is the primary tool; rev.ng dropped for `ipc` (lifter assert, then > 20 GB). Workflow and findings: `docs/notes/FOLLOW-TRACKING.md` §3–4.

- 2026-12-19 — PTZ advertised only on the head sensor's ONVIF profile (`ptz.sensor`); supersedes the `da83fca` premise "motor turns the whole head" (`.specs/features/clap-and-ptz-head`).
- 2026-12-20 — kboot now uses clap like every shipped binary (+280 KiB stripped, accepted; supersedes the OTA-time hand parser). `fetch` example stays hand-parsed (size probe).

## Blockers

- ~~Follow movement: MD grid ioctl and PTZ motion unverified on hardware.~~ Resolved 2026-11-01: both verified live (`docs/notes/FOLLOW-TRACKING.md`).

- None.

## Lessons

- 2026-10-14 — Follow movement research: AV100 has an ISP 32×24 motion grid (3D-NR stats) reachable without SDK; no encoder MVs, no NPU runtime, soft-float CPU → integer grid detection, no pixel work.

- 2026-11-01 — AV100: sensor 1 rides on the head, sensor 0 is fixed; orientation is `CAMERA_FLIP=0,1` + `CAMERA_MIRROR=1`. Homing (cmd 7) leaves `run_status` set until an absolute goto completes.
- 2026-11-01 — Board profile keys are `deny_unknown_fields`: a new key in `boards/*.toml` means redeploying every binary that loads the profile. Prefer serde-defaulted keys left out of the file.
- 2026-11-01 — Repeated whole-stack restarts in one boot wedge `/dev/venc` (camera stuck in D state); only a reboot clears it. Hot-swap single services instead (`FOLLOW-TRACKING.md` §5).
- 2026-11-01 — The vendor `ipc` tracks people with an NN on the SVP accelerator, gated by MD boxes; "digital gun-ball" is a digital PTZ, not the motor.

- AV100 encoder: open once at boot (kernel oops on re-create under fragmentation).
- Unload Strata before heavy builds (RAM contention).

## Todos

- ~~Docs drift: HARDWARE-FINDINGS §1/§5/§9, IMPLEMENTATION.md missing new crates, architecture.mdx says rtsp off.~~ Done 2026-10-13 (board-agnostic T19).
- ~~`crates/camera/src/venc.rs` references missing `tools/re/venc-protocol`.~~ Done 2026-10-13: reference removed from `crates/anyka-av100/src/venc.rs` (traces not in repo; constants are the record).
- `sdk/v8` provenance (NDA mirror) vs public GPL repo — licensing risk.
- CI test gate: partly done — `checks.yml` runs `check-boards` + `check-literals` on push/PR, and `./x ci` includes `./x test`; no workflow runs `./x test`/clippy/deny yet (needs crosstool + nightly build-std).
- ~~Video socket subscribe index is a slot position, not the board sensor index.~~ Done 2026-10-14: `N` is the sensor index everywhere; the producer looks cameras up by `Camera::index` (`docs/notes/VIDEO-PROTOCOL.md` "Which index is which").

- Commit the 2026-11-01 work (follow fixes, guided mode, homing, orientation, RTSP/follow UI hints, FOLLOW-TRACKING.md); not committed yet.
- Deploy the web UI text changes (`./x webui` + `www/`); not on the camera yet.
- Save a PTZ preset named `home` on the AV100 (used at boot and by follow's return).
- Vendor-parity port: tasks T14–T18 in `.specs/features/follow-movement/tasks.md`.
- Local rev.ng source carries a lifter patch (`lib/Lift/CodeGenerator.cpp`, skip TCG ops after a terminator); keep or revert.

## Deferred Ideas

- Upstream msf-rtp: reorder buffer infinite loop on RTP sequence jumps ≥ 64 (worked around in rtsp `SequenceGuard`).

## Preferences
