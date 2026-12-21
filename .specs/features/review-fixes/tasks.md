# Tasks — review fixes

**Spec**: `.specs/features/review-fixes/spec.md`
**Status**: Approved 2026-12-20
**Branches**: T1–T2 (H1–H2) on `fix/review-high`; T3–T17 (M1–M15) on `fix/review-medium` (both from `release/0.1.0`).

## Gate Check Commands

| Gate | Command |
|---|---|
| ota | `./x test -p ota` |
| supervisor | `./x test -p supervisor` |
| camera | `./x test -p camera` |
| camerad | `./x test -p camerad` |
| av100 | `./x test -p anyka-av100` |
| os | `./x test -p os` |
| sshd | `./x test -p sshd` |
| auth | `./x test -p auth` |
| auth-web | `./x test -p auth -p web` |
| web | `./x test -p web` |
| onvif | `./x test -p onvif` |
| rtsp | `./x test -p rtsp` |
| wifi | `./x test -p wifi` |
| telemetry | `./x test -p telemetry` |

## Task Breakdown

### T1: Derive the booted OTA slot from the slot directory

**What**: H1: `booted_slot` uses `--slot-dir` first, `last_booted` as tie-break, warns on disagreement.
**Where**: `crates/ota/src/service/mod.rs`
**Depends on**: none
**Done when**:

- [ ] test: stale `last_booted` = A while slot_dir is slots/b → B
- [ ] commit/refuse_booted follow

**Gate**: ota
**Status**: Pending

---

### T2: Never block the supervisor runtime on log writes

**What**: H2: `try_send` in LogSink, drops counted in `kamoder_supervisor_log_dropped_total`.
**Where**: `crates/supervisor/src/logs.rs`, `crates/supervisor/src/main.rs`
**Depends on**: none
**Done when**:

- [ ] test: full queue + stalled writer → line() returns, drop counted

**Gate**: supervisor
**Status**: Pending

---

### T3: Bound the camera video socket clients

**What**: M1: bounded+timed subscribe read, connection semaphore, accept-error back-off.
**Where**: `crates/camera/src/service.rs`
**Depends on**: none
**Done when**:

- [ ] test: client without newline is dropped after timeout/cap

**Gate**: camera
**Status**: Pending

---

### T4: Always stop and join the capture thread in camerad

**What**: M2: stop+join before propagating serve errors; capture thread exit ends the service non-zero.
**Where**: `crates/camerad/src/main.rs`
**Depends on**: none
**Done when**:

- [ ] serve error path joins the worker
- [ ] dead worker ends serve

**Gate**: camerad
**Status**: Pending

---

### T5: Reject bad frame mappings and venc addresses on the AV100

**What**: M3: too-small mapping → error; out-of-pool kaddr/len → error after release.
**Where**: `crates/anyka-av100/src/device.rs`, `crates/anyka-av100/src/venc.rs`
**Depends on**: none
**Done when**:

- [ ] unit tests for the bounds checks

**Gate**: av100
**Status**: Pending

---

### T6: Keep the watchdog armed on panic and failed feeds

**What**: M4: no magic close while panicking; feeder leaves it armed on feed error.
**Where**: `crates/os/src/watchdog.rs`, `demos/wdt_feeder/src/main.rs`
**Depends on**: none
**Done when**:

- [ ] test: drop while panicking writes no `V`

**Gate**: os
**Status**: Pending

---

### T7: Cap sshd connections and allow one session channel

**What**: M5: connection semaphore (8), per-IP failed-login window, single session channel.
**Where**: `crates/sshd/src/main.rs`
**Depends on**: none
**Done when**:

- [ ] tests: 9th connection refused or queued; second channel rejected

**Gate**: sshd
**Status**: Pending

---

### T8: Never reuse a web user token generation

**What**: M6: re-created user gets a fresh generation.
**Where**: `crates/auth/src/web_users.rs`
**Depends on**: none
**Done when**:

- [ ] test: delete + re-add → old token gen rejected

**Gate**: auth
**Status**: Pending

---

### T9: Refuse to rewrite authorized_keys after a lossy load

**What**: M7: `load` → Result with skipped count; web refuses rewrite on error/skips.
**Where**: `crates/auth/src/authorized_keys.rs`, `crates/web/src/ssh.rs`
**Depends on**: none
**Done when**:

- [ ] tests: unreadable file / unknown line → add refused, file unchanged

**Gate**: auth-web
**Status**: Pending

---

### T10: Time out and cap plain HTTP connections in web

**What**: M8: header-read/idle timeout + connection cap on port 80.
**Where**: `crates/web/src/main.rs`
**Depends on**: none
**Done when**:

- [ ] test: idle connection closed after timeout

**Gate**: web
**Status**: Pending

---

### T11: Make ONVIF snapshot URIs usable with the ONVIF account

**What**: M9: URI an NVR can fetch with ONVIF creds, else ActionNotSupported. Design: Digest engine moved from rtsp into `auth::digest`; web serves `/onvif/snapshot.jpg` under Digest with the ONVIF account; onvif hands that URI out.
**Where**: `crates/onvif/src/media.rs`, `crates/auth/src/digest.rs`, `crates/rtsp/src/digest.rs`, `crates/web/src/video.rs`
**Depends on**: none
**Done when**:

- [ ] test for the chosen behaviour

**Gate**: `./x test -p onvif -p web -p rtsp -p auth`
**Status**: Pending

---

### T12: Authenticate before refreshing RTSP sessions and cap them

**What**: M10: touch after auth; 16 total / 4 per peer, 453 beyond.
**Where**: `crates/rtsp/src/server.rs`
**Depends on**: none
**Done when**:

- [ ] tests: unauthenticated request does not refresh; 17th SETUP → 453

**Gate**: rtsp
**Status**: Pending

---

### T13: Cap OTA downloads and check boot-shim files before install

**What**: M11: size cap on download; staged kboot `--version` + `sh -n config.sh` before rename.
**Where**: `crates/ota/src/service/mod.rs`, `crates/ota/src/shim.rs`, `crates/fetch/src/download.rs`
**Depends on**: none
**Done when**:

- [ ] tests: oversize body aborts; failing kboot.new aborts shim install

**Gate**: `./x test -p ota -p fetch`
**Status**: Pending

---

### T14: Harden supervisor start-up, signals and restart back-off

**What**: M12: log-dir fallback, signal-failure pending, healthy-run reset, bounded pump lines, actor rebuild back-off.
**Where**: `crates/supervisor/src/main.rs`, `crates/supervisor/src/service.rs`, `crates/supervisor/src/supervisor.rs`
**Depends on**: none
**Done when**:

- [ ] tests per behaviour

**Gate**: supervisor
**Status**: Pending

---

### T15: Round-trip raw PSKs and hex SSIDs in wpa config

**What**: M13: 64-hex PSK unquoted, hex SSID unquoted.
**Where**: `crates/wifi/src/wpa.rs`
**Depends on**: none
**Done when**:

- [ ] test: parse → render → parse is identity

**Gate**: wifi
**Status**: Pending

---

### T16: Fall back to no metrics instead of exiting

**What**: M14: exporter/install errors logged, Exporter::Off.
**Where**: `crates/telemetry/src/lib.rs`
**Depends on**: none
**Done when**:

- [ ] test: bad ANYKA_METRICS → install succeeds

**Gate**: telemetry
**Status**: Pending

---

### T17: Use a monotonic OTA sequence instead of commit time

**What**: M15: default seq from build time; refuse commit time > now + 1 day.
**Where**: `xtask/src/kup.rs`
**Depends on**: none
**Done when**:

- [ ] tests on the seq choice

**Gate**: `H=$(rustc -vV | sed -n 's/^host: //p') && cargo test --release --manifest-path xtask/Cargo.toml --target $H --config "build.target=\"$H\"" --config 'unstable.build-std=[]'`
**Status**: Pending

---

