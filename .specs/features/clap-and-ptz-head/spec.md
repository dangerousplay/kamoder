# Spec — clap everywhere, PTZ on the head sensor, Rust review

**Status**: Draft (2026-12-19)
**Scope**: Large (3 work streams, ~12 tasks)
**Board under test**: `anyka-av100-ptz` (live unit)

## Problem

1. **CLI inconsistency.** CONVENTIONS "CLI" says every binary uses `clap` derive, but four entry points parse `std::env::args` by hand:
   - `crates/kboot` (`src/cli.rs`, 258 lines, deliberate: "small and quick to start" on every boot)
   - `crates/anyka-ptz/src/bin/ptz-probe.rs`
   - `itest/support/src/wiphy_netns.rs` (`wiphy-netns`)
   - `xtask/src/main.rs` (host build tool, ~20 tasks, each hand-parsing `rest`)
   - (`crates/fetch/examples/get.rs` example)
   The daemons (`onvif`, `web`, `camera`, `rtsp`, `follow`, …) already use clap.
2. **Wrong camera moves.** Commit `da83fca` attached the ONVIF PTZ configuration to **every** sensor profile on the premise "the motor turns the whole head". The 2026-11-01 live check proved otherwise: only sensor 1 (board `ptz.sensor = 1`) rides the head; sensor 0 is fixed. Consequences:
   - NVRs/ONVIF clients pick profile 0 (fixed sensor, listed first) as the PTZ camera; moving it changes nothing in that view.
   - Web PTZ page (`webui/src/pages/ptz.tsx`) shows `<SnapshotView>` without `camera`, i.e. sensor 0, so the operator never sees the head move.
   - `follow` already resolves `ptz.sensor` correctly (`crates/follow/src/main.rs:106`); not affected.
3. **Code review** of the Rust workspace was requested; findings not yet known.

## Requirements

### CLI (CLI-*)

- **CLI-01** `ptz-probe` parses with clap derive; subcommands `status | goto <pan> <tilt> | move <pan> <tilt> <seconds> | home`; global `--ptz`, `--presets`. Same spellings as today (documented in FOLLOW-TRACKING §5).
- **CLI-02** `kboot` parses with clap derive; subcommands and flags identical to `USAGE` (`select`, `guard`, `status`, `mark-good`, `rollback`, `activate`, `--version`), `--flag value` and `--flag=value` both accepted; `tools/init.sh` / `card/` callers unchanged. Default `--poll 10`, `--tries 3`.
- **CLI-03** `kboot` stays usable at boot: report stripped ARM size and `select` wall time before/after; regression > 150 KiB or > 50 ms on the camera → flag to user (clap `default-features = false, features = ["std","derive","help","usage","error-context"]` as mitigation).
- **CLI-04** `wiphy-netns <interface> <pid>` via clap (positional), same exit codes (2 usage, 1 runtime).
- **CLI-05** `xtask` dispatch via clap subcommands; each task keeps its pass-through args (`trailing_var_arg`/`allow_hyphen_values`) so `./x test -p foo`, `./x itest -- -k x`, `./x deploy user@host:/mnt` work unchanged. `./x help` lists tasks.
- **CLI-06** `fetch` example uses clap (dev-dependency).
- **CLI-07** Parse tests per migrated binary (defaults + one legacy spelling), per CONVENTIONS "CLI parse tests assert defaults".
- **CLI-08** CONVENTIONS.md "CLI": drop the implicit kboot exception; note any remaining one.

### PTZ head sensor (PTZ-H-*)

- **PTZ-H-01** A single helper resolves the head sensor: board `ptz.sensor`, else first of `video.sensors` (same rule `follow` uses). Lives in `crates/board` (e.g. `Profile::ptz_sensor()`), and `follow` uses it too.
- **PTZ-H-02** ONVIF Media/Media2: `PTZConfiguration` is attached only to the head sensor's profile. If the head sensor's profile is not listed (sensor down), no profile carries PTZ (log once at warn).
- **PTZ-H-03** ONVIF PTZ calls accept the head profile token; other existing profile tokens still accepted (back-compat for NVRs already configured) but log at debug. Unknown tokens → `ter:NoProfile` as today.
- **PTZ-H-04** Web `GET /api/ptz` (status) exposes `sensor: u32` (head sensor index); webui PTZ page and follow card render `SnapshotView camera={status.sensor}`.
- **PTZ-H-05** Cameras page marks the head sensor ("moves with PTZ") — optional, P2.
- **PTZ-H-06** Host tests: onvif profile list with 2 sensors → PTZ only on token of sensor 1; web API returns sensor; board helper defaults.
- **PTZ-H-07** Live check on the AV100: ONVIF `GetProfiles` shows PTZ only on the head profile; web PTZ page shows the moving view; a move from an ONVIF client (e.g. `onvif_live.py`) moves the view the client shows.

### Review (REV-*)

- **REV-01** Review the Rust workspace (crates/, demos/, xtask/) for correctness bugs, unsafe/SAFETY gaps, error handling, convention drift (CONVENTIONS.md), dead code. Output `review.md` in this folder: one line per finding, severity, file:line.
- **REV-02** Findings triaged with the user; accepted ones become tasks appended to `tasks.md` (not fixed silently inside other tasks).

### Deploy (DEP-*)

- **DEP-01** `./x ci` green (fmt, gen-onvif --check, check-boards, check-literals, clippy, deny, test, build).
- **DEP-02** Deploy to the live AV100 over SSH (memory: one exec per connection, chunked uploads; creds in OpenBao). Changed binaries only (`onvif`, `web`, `follow`, `kboot`, `ptz-probe`, `www/`), hot-swapped per FOLLOW-TRACKING §5, never whole-stack restarts (venc wedge). `kboot` replaced in `boot/` only after `kboot status --root` runs on device.
- **DEP-03** Reboot is done by the user (memory: let user reboot) to verify kboot at boot.

## Out of scope

- Changing daemon flag names/semantics (already clap).
- Physical PTZ calibration, vendor-parity follow (follow-movement T14–T18).

## Open questions

- Q1 (PTZ-H-03): strict (only head token) vs lenient (any token)? Default: lenient.
- Q2 (CLI-03): acceptable kboot size budget if clap exceeds it.
