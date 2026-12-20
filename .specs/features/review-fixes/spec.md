# Spec — review fixes (high + medium)

**Status**: Approved 2026-12-20 (user: "on separate branches do the fixes for high, mediums")
**Source**: `.specs/features/clap-and-ptz-head/review.md` (REV-02 triage: highs + mediums; lows stay as backlog)
**Branches**: `fix/review-high` (H*), `fix/review-medium` (M*), both from `release/0.1.0`; one PR each.

Each requirement ID is the review finding it fixes; the finding's text in review.md is the acceptance detail. Every fix ships with a host test that fails before it, where the behaviour is host-testable (hardware-only paths: unit-test the pure decision, note it).

## High

- **H1** `ota/src/service/mod.rs` `booted_slot`: derive the running slot from `--slot-dir` vs `layout.install_dir(A|B)` first; `record.last_booted` only as tie-break; warn on disagreement. `commit()` and `refuse_booted` follow.
- **H2** `supervisor/src/logs.rs` `LogSink::{line,note,alert}`: never block the async runtime — `try_send`, count drops in a `kamoder_supervisor_log_dropped_total` counter (described in `describe_metrics`).

## Medium

- **M1** camera video socket: bounded+timed subscribe line, connection semaphore, accept errors logged/counted with 100 ms back-off (service.rs:552, :535).
- **M2** camerad: always set `stop` and join the capture thread before propagating a serve error; a finished/panicked capture thread ends the service non-zero (main.rs:556, :579).
- **M3** anyka-av100: `with_frame` errors on a too-small mapping instead of spinning (device.rs:416); venc rejects an out-of-pool `kaddr`/`len` with an error after releasing the stream (venc.rs:289).
- **M4** `os` watchdog: no magic close while panicking; `wdt_feeder` leaves the watchdog armed when a feed fails.
- **M5** sshd: cap concurrent connections (8) and throttle per-IP failed logins; one session channel per connection (second open rejected, data/close for other ids ignored).
- **M6** auth web_users: a re-created user never reuses a token generation.
- **M7** auth authorized_keys: `load` returns `Result` and reports skipped lines; web refuses to rewrite on error or skipped lines.
- **M8** web plain HTTP: header-read/idle timeout and connection cap like the TLS path.
- **M9** onvif GetSnapshotUri: return a URI an NVR with the ONVIF account can fetch, or `ActionNotSupported` (design in task).
- **M10** rtsp: refresh a session only after authentication; cap sessions (16 total / 4 per peer) with 453.
- **M11** ota: cap the download size; run the staged `kboot --version` and `sh -n config.sh` before renaming shim files.
- **M12** supervisor: log-dir failure falls back to console; signal-registration failure does not tear down; failure counter resets after a healthy run; `pump` lines bounded; actor rebuilds back off and give up.
- **M13** wifi wpa: render 64-hex PSKs unquoted and hex SSIDs as `ssid=<hex>` (round-trip with `parse_config`).
- **M14** telemetry: exporter/metrics install errors are logged and fall back to off instead of exiting.
- **M15** xtask kup: default `seq` is a strictly increasing build-time source, not commit time; refuse commit time > now + 1 day.

## Gate

Per task: `./x test -p <crate>`; per branch before the PR: `./x ci`.
