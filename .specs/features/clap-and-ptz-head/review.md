# Rust workspace review (REV-01)

Date: 2026-12-20. Read-only review in three slices (hardware/unsafe, network services, system/update), no builds. Format: `path:line [severity] category: problem. fix.`
Totals: 2 high, 25 med, 67 low. The two highs were checked by hand against the code (`ota/src/service/mod.rs` `booted_slot`, `supervisor/src/logs.rs` `LogSink::line`).
Triage (REV-02) happens in T13; accepted findings become T14+ in tasks.md.

## Hardware-slice review (read-only, no build)

Format: `path:line [severity] category: problem. fix.`

### camera / camerad

crates/camera/src/service.rs:552 [med] resource-exhaustion: `BufReader::new(read).read_line(&mut line).await?;` in `video_client` has no length cap and no timeout (the motion socket has `take(SUBSCRIBE_MAX)` + `SUBSCRIBE_TIMEOUT`), and `serve_video` spawns a task per connection with no semaphore: a client that never sends `\n` grows a String until the 32 MB box OOMs. Reuse the motion socket's bounded read + timeout + `MOTION_CLIENTS`-style semaphore.
crates/camera/src/service.rs:535 [med] error-handling: `let Ok((conn, _)) = listener.accept().await else { continue; };` busy-spins at 100% CPU with no log on persistent accept errors (EMFILE/ENFILE), starving the capture thread. Log, count, and sleep 100 ms like `serve_motion` does.
crates/camerad/src/main.rs:556 [med] resource-leak: `runtime.block_on(...)?` (listener/socket bind failure, axum error) returns before `stop.store(true)` / `worker.join()` (line 579), so the capture thread that owns the `Sensor`s and encoder `Channel`s is killed by process exit with no Drop (no STREAMOFF, no `CHN_DESTROY`, no `SET_CHN_BUFS_RELEASE`); the venc driver oopses on re-creation after a dirty exit. Capture the result, always set `stop` and join, then propagate.
crates/camerad/src/main.rs:579 [med] error-handling: `let _ = worker.join();` and nothing watches the capture thread while serving: if `capture` panics (e.g. an index panic in `half`/`with_frame`), the HTTP/video sockets stay up with a stale `running` status forever and the supervisor never restarts the service. Poll `worker.is_finished()` in the runtime (or abort the process from a panic hook) so the service exits non-zero.
crates/camera/src/service.rs:530 [low] security: video socket is bound with `UnixListener::bind` after a blind `remove_file(&app.video_socket)` (camerad/src/main.rs:558), unlike the motion socket's `bind_private` (0600, refuses non-sockets). Use `bind_private` for it too.
crates/camera/src/service.rs:209 [low] correctness: `half()` produces an odd height after repeated halving (e.g. 240x135) with `hh/2` chroma rows; `jpeg.rs:27` `self.0.data[w * h + (y / 2) * w..][..w]` then indexes past the end for the last luma row and panics inside `spawn_blocking` (HTTP 500). Round `hw`/`hh` down to even in `half()` or clamp in `jpeg::fill_buffers`.
crates/camera/src/service.rs:640 [low] resource-exhaustion: `/snapshot.jpg` runs `spawn_blocking(jpeg::encode)` per request with no concurrency cap (65 ms CPU + a copy of the frame each, 32 MB RAM). Add a `Semaphore(1)` or share one in-flight encode.
crates/camerad/src/main.rs:317 [low] hardware: `encode_probe` uses `Encoder::open(dev)` directly, skipping `open_encoder`'s `min_free_kbytes` + `make_room_for_encoder` (anyka-av100/src/lib.rs:254); `camera probe --h264` on a long-running unit can hit the fragmentation oops in CONCERNS. Export `open_encoder` and use it, and call `make_room_for_encoder()` before each `encoder.channel`.
crates/camerad/src/main.rs:~438 [low] error-handling: `streams.iter().copied().collect::<Option<Vec<_>>>()` turns encoding off for every sensor when any one sensor's stream is off (mixed `--stream`/override) with no log. Warn, or open channels only for the `Some` sensors.

### anyka-av100

crates/anyka-av100/src/device.rs:416 [med] correctness: `(ts != 0 && map.len >= len).then(...)` treats a too-small mapping like a dropped frame: the buffer is requeued and the loop polls again, each poll succeeds, so `with_frame` never returns (no `Timeout`) and the capture thread hangs silently. Return an `Ioctl`-style error when `map.len < len`.
crates/anyka-av100/src/venc.rs:289 [med] correctness: `let offset = kaddr.wrapping_sub(self.kbase) as usize;` then `self.base.slice(offset, len)` clamps silently, so a bogus `kaddr`/`len` from the driver yields an empty or truncated access unit delivered as success. Check `offset + len <= pool size` and return an error (still releasing the stream).
crates/anyka-av100/src/device.rs:414 [low] panic: `let map = &ch.maps[q[buf::INDEX] as usize];` panics on a bad driver-reported index in a long-running service. Use `get()` and error (after re-queueing).
crates/anyka-av100/src/device.rs:417 [low] resource-leak: a panic in the `use_frame` closure skips the `VIDIOC_QBUF` that follows, losing a capture buffer (only 2-3 per channel). Re-queue from a guard or `catch_unwind`.
crates/anyka-av100/src/device.rs:394 [low] truncation: `timeout.as_millis() as i32` wraps for timeouts over ~24 days and a large value goes negative (block forever). Clamp with `.min(i32::MAX as u128)`.
crates/anyka-av100/src/venc.rs:118 [low] truncation: `self.width as u16`, `self.fps as u16`, `self.gop as u16`, `self.kbps as u16` (line 124) wrap silently; only width/height are range-checked in `channel()` and the profile `kbps` is unbounded (`kbps * 256` at line 136 can also overflow). Validate `fps/gop/kbps <= u16::MAX` in `channel()`.
crates/anyka-av100/src/venc.rs:187 [low] resource-leak: after `open(chn)`, failures in `CHN_POOL_CREATE`/mmap/`CHN_CREATE` return before a `Channel` exists, so `Drop` never destroys the channel or frees the work pool (the stream pool is never explicitly freed even on success). Build the `Channel` with `created: false` first and let Drop free the pools it created.
crates/anyka-av100/src/lib.rs:257 [low] error-handling: `let _ = std::fs::write("/proc/sys/vm/min_free_kbytes", "1024");` swallows failure (the sibling `proc_write` logs) and lowers the value if the system already has a larger reserve. Use `proc_write` and only raise it.
crates/anyka-av100/src/v4l2.rs:95 [low] unsoundness-latent: `buf.as_mut_ptr() as usize as u32` (also device.rs:186, :197) truncates pointers on any non-32-bit build (host tests run it on 64-bit). Add `#[cfg(target_pointer_width = "32")]` or return an error otherwise.

### anyka-ptz

crates/anyka-ptz/src/preset_motor/mod.rs:256 [low] error-handling: `let _ = worker.join();` drops a worker panic silently, and nothing detects a dead worker while the backend lives: later commands queue forever and a motor moving under the last command is never stopped. Log the join error and make `command()` return an error once the worker has exited.
crates/anyka-ptz/src/preset_motor/machine.rs:438 [low] logging: a failing `GetStatus` ioctl warns every `poll_interval` (100 ms) for the whole move deadline (about 9 s for travel, longer for homing), flooding the SD log. Warn once per move and count the rest.
crates/anyka-ptz/src/sdk.rs:284 [low] concurrency: the worker holds the state mutex across blocking SDK calls (`drv::busy`, `drv::turn`), so every `PtzBackend` call blocks behind a vendor ioctl. Copy what is needed out of the lock before calling into the SDK (legacy EV200 path only).

### anyka (EV200 SDK wrappers) / anyka-v8

crates/anyka/src/venc.rs:222 [low] resource-leak: `if stream.data.is_null() || stream.len == 0 { return Ok(0); }` skips `libc::free(stream.data)` when the SDK returned a malloc'd buffer with `len == 0`. Free `data` whenever it is non-null.
crates/anyka/src/venc.rs:182 [low] unsafe: `unsafe impl Sync for Encoder` (also vi.rs:174, ai.rs:95, aenc.rs:125) rests on "vendor demos share the handle"; `&self` methods (`set_bitrate`, `force_iframe`, `encode_frame`, `capture_on`/`capture_off`) can then run concurrently with no evidence the SDK locks them. Drop `Sync` or state the verified SDK locking in the SAFETY note.
crates/anyka-v8/src/vi.rs:~215 [low] resource-leak: in `VideoDevice::channel`, if `ak_vi_enable_chn` fails after `ak_vi_set_chn_attr` succeeded, no `VideoChannel` exists to disable it. Disable the channel on that error path.

### lights

crates/lights/src/control.rs:63 [low] correctness: `set_mode` returns early on a failed `switch` (e.g. IrCut moved to night, IR LEDs write failed) without updating `state.mode`, so `get` reports the old mode while the hardware is mixed and the persisted state is stale. Record the lines that were written, or retry to the known-safe Day order on error.

### audio

crates/audio/src/main.rs:17 [low] doc-drift: the header says `--amp` default is `driver`, but the CLI default and `defaults_match_the_design` test use `AmpKind::Lights`. Fix the header (the `--amp` help at line 42 agrees with the code).

### os / demos

crates/os/src/watchdog.rs:89 [med] hardware: `Drop` always writes the magic `V`, which disarms the timer on every exit path including panic-unwind and early `?` returns; `demos/wdt_feeder/src/main.rs:164` `watchdog.feed()?;` failing therefore ends in a disarmed watchdog and a hung board does not reset. Skip the magic close when `std::thread::panicking()`, and in wdt_feeder call `leave_armed()` on feed errors.
demos/wdt_feeder/src/main.rs:23 [low] hardware: `-i` interval is not checked against `-t` timeout, so `-i 10 -t 8` guarantees a reboot loop. Reject or warn when `interval >= timeout_seconds`.
crates/os/src/compat.rs:19 [low] portability: `#[unsafe(no_mangle)] pthread_setname_np` has no `cfg(target_env = "uclibc")` (unlike `pthread_atfork`), so it interposes glibc's symbol in every host test/xtask binary that links `os`. Gate it on `uclibc`; also add the missing SAFETY comment on the `__register_atfork` call at compat.rs:74.
demos/jpeg_snapshot/src/http.rs:75 [low] resource-exhaustion: the single-threaded accept loop handles one request at a time with 5 s per-read timeouts, so one slow-loris client blocks all snapshots; it listens on `0.0.0.0` with no auth. Demo only; bind 127.0.0.1 or use a total deadline.

## Network-facing crates review (web, onvif, rtsp, sshd, auth, *-proto, follow)

Read-only review; line numbers are from the tree at review time. Format: `path:line [severity] category: problem. fix.`

### crates/sshd

- crates/sshd/src/main.rs:217 [med] dos: `let mut server = SshServer { store };` + `run_on_socket` has no cap on concurrent (pre-auth) connections or per-IP throttle; each connection allows 4 password tries (line 56) and every try queues a PBKDF2 `spawn_blocking` on a 2-thread pool (line 107), so a few hundred open sockets starve legitimate logins and eat RAM on a 32 MB board. Add a connection semaphore (e.g. 8) in `new_client`/accept loop and a per-IP failure window like `web::rate_limit`.
- crates/sshd/src/main.rs:851 [med] auth/session: `reply.accept().await;` in `channel_open_session` accepts unlimited session channels, but `process`, `data()` (arg `_channel` ignored, line 922+) and `channel_close` (line 999 `process.hangup();`) are per-connection, not per-channel. A second channel's data is written to the first channel's child stdin, and opening+closing a second channel SIGHUPs the first channel's shell. Doc says "one session channel per connection": refuse a second open (`reply.reject`) and track the channel id in `SshSession`, ignoring data/close for other ids.
- crates/sshd/src/main.rs:222 [low] correctness: `tokio::signal::ctrl_c()` handles SIGINT only; supervisor sends SIGTERM (CONVENTIONS: SIGTERM -> exit 0), so sshd dies by signal with no graceful `handle.shutdown` and a non-zero/signal status. Also listen for `SignalKind::terminate()`.
- crates/sshd/src/main.rs:284 [low] correctness: host key is created with `create_new(true)` then written non-atomically; a crash/ENOSPC between create and `write_all` leaves a truncated key file, and every later start fails at `PrivateKey::from_openssh` (sshd never comes up, `path.exists()` branch at line ~265). Write to `<key>.tmp` then rename (reuse `auth::atomic::write(path, bytes, 0o600)`), or delete+regenerate on parse failure.
- crates/sshd/src/main.rs:999 [low] correctness: `channel_close` only sends SIGHUP to the process group; a child that ignores/traps SIGHUP (`nohup`, `trap '' HUP`) survives the connection indefinitely (Drop for `Process` also only hangs up). Follow SIGHUP with SIGKILL after a short grace on connection drop.

### crates/auth

- crates/auth/src/web_users.rs:278 [med] auth: `add()` always starts at `gen: 1`; JWTs carry `(sub, role, gen)` and are accepted when all three match (`web/src/auth.rs` `session`). Deleting a user and re-creating the same name+role yields gen 1 again, so tokens issued to the *old* account (up to token TTL) are valid for the new one. Keep a monotonic generation (e.g. persist a file-wide counter or seed new users' gen from a global epoch/random u32) so a recreated user never reuses a gen.
- crates/auth/src/authorized_keys.rs:154 [med] error-handling: `load()` is `read_to_string(..).map(parse).unwrap_or_default()` and `parse` silently drops invalid lines (line 113 `filter_map(|l| Key::parse(l).ok())`) and truncates at `MAX_KEYS`. `web/src/ssh.rs:166` and `:198` load-modify-write this, so a transient read error, or any hand-added line the parser rejects (options, dss, >32 keys), is permanently deleted from disk on the next add/remove in the UI. Make `load` return `Result` and refuse to rewrite when it fails or when lines were skipped.
- crates/auth/src/onvif_secret.rs:96 [low] correctness: a line whose first non-blank char is `#` is a comment, but web accepts a user name starting with `#` (see web/src/onvif.rs:112), so the saved account vanishes and `onvif`/`rtsp` refuse to start ("no credentials line"). Reject `#` as first char in `validate` (and keep `Secret::parse` strict).
- crates/auth/src/authorized_keys.rs:57 [low] robustness: `blob_algorithm` computes `4 + len` with `len = u32 as usize`; on 32-bit ARM `len >= 0xFFFF_FFFC` overflows (panic in debug/test builds, wraps in release). Input is admin-supplied via web. Use `4usize.checked_add(len)?`.
- crates/auth/src/authorized_keys.rs:1 [low] file-permission: unlike passwd/secret/jwt key, `authorized_keys` is never checked with `perms::too_open`/ownership, so a group/world-writable file silently grants root SSH. Check `mode & 0o022` on load in sshd's `Store::refresh`.

### crates/web

- crates/web/src/main.rs:356 [med] dos: `axum::serve(listener, ..)` (plain HTTP, port 80) sets no header-read/idle timeout and no connection cap (only the TLS path has `MAX_HANDSHAKES`/`HANDSHAKE_TIMEOUT`, tls.rs:277); slow-loris from the LAN holds sockets/RAM forever on a 32 MB device. Add a `tower_http::timeout::TimeoutLayer`/hyper `header_read_timeout` and a connection limit.
- crates/web/src/session.rs:125 [low] dos/log-flood: `tracing::warn!(%ip, ?user, blocked, "failed login")` logs the attacker-supplied `request.user`, which is only checked non-empty (line ~91, only the password is length-limited by `MAX_PASSWORD`); a 64 KiB user name per attempt floods the SD log. Reject/truncate user > 64 bytes before verify and logging.
- crates/web/src/users.rs:216 [low] auth: `change_own_password` verifies `request.current` (PBKDF2) with no per-IP/user throttling (only login uses `rate_limit`), so a stolen session token can brute-force the owner's password at ~1/s indefinitely and a failure is only a 403. Count failures into `state.limiter` or lock after N wrong attempts.
- crates/web/src/ssh.rs:115 [low] dos: `state.pbkdf2.acquire().await` has no timeout (login/users use `tokio::time::timeout`, users.rs:101); queued requests can pile up behind a slow hash and hold their connections. Wrap in the same `QUEUE_TIMEOUT` and return 503.
- crates/web/src/ssh.rs:166 [low] race: `add_key`/`remove_key` do unlocked read-modify-write of the authorized_keys file (config.rs serializes with a `WRITE` mutex, ssh.rs has none), so two concurrent admin requests can lose a key. Share a mutex around load+write.
- crates/web/src/onvif.rs:112 [low] validation: `validate` rejects `:`/whitespace/control in user but not a leading `#` (see auth/onvif_secret.rs:96). Add `|| user.starts_with('#')`.
- crates/web/src/video.rs:121 [low] dos: every authorized `/api/snapshot.jpg` (stream-token auth) allocates up to `MAX_HEAD + MAX_JPEG` (1 MiB) via `read_to_end` with no concurrency cap (only MJPEG has a semaphore); N parallel requests multiply that on a 32 MB device. Add a small semaphore for snapshot fetches.

### crates/onvif

- crates/onvif/src/media.rs:305 [med] correctness: GetSnapshotUri returns `http://host:<web_port>/api/snapshot.jpg?camera=N`, but that route requires a web JWT or a `?token=` stream token (web/src/video.rs `snapshot`, `_: StreamUser`) and web users never share the ONVIF account, so NVRs authenticating with the ONVIF credentials get 401 on every snapshot. Either serve snapshots on the ONVIF listener under its Digest auth or have `onvif` request a stream token; at minimum report ActionNotSupported until fixed.
- crates/onvif/src/ptz.rs:244 [low] race: `continuous_move` calls `backend.continuous_move()` before `set_deadline()`; a deadman deadline from the previous move can fire between the two calls and stop the new move at once (or leave the head moving with no deadline if `set_deadline` is delayed by a lock). Set the new deadline (under the same lock) before issuing the backend command.

### crates/rtsp

- crates/rtsp/src/server.rs:279 [med] dos/auth: `let known = session_id...is_some_and(|id| self.touch(id));` runs before authentication, so any unauthenticated request carrying a (sniffed or leaked) Session id refreshes `last_seen` and keeps that session alive indefinitely; session ids are plaintext on the wire. Touch only after `auth.verify` succeeds.
- crates/rtsp/src/server.rs:457 [med] dos: SETUP without a Session creates a new session each time with no cap on total sessions or per-peer sessions (interleaved sessions need no UDP ports, so only RAM limits them); each holds channel buffers until `session_timeout`. Cap sessions (e.g. 16 total / 4 per peer) and answer 453 Not Enough Bandwidth.
- crates/rtsp/src/server.rs:285 [low] dos/auth: failed Digest attempts are only counted (`kamoder_rtsp_auth_failures_total`), never throttled; MD5 digest checks are cheap so the ONVIF/RTSP account can be guessed online at LAN speed (web has per-IP lockout, onvif lib has `auth_lockout`). Add a per-IP failure window mirroring `web::rate_limit`.
- crates/rtsp/src/server.rs:283 [low] info-leak: unknown path answers `reply::not_found()` before the Authorization check, so unauthenticated clients can enumerate mounts; authenticate first and 404 afterwards.
- crates/rtsp/src/digest.rs:116 [low] timing: `(self.mac(issued) == mac).then_some(issued)` compares the nonce MAC with `==`; key is random per process so exploitation is impractical, but use `subtle::ConstantTimeEq` like `web/src/stream_token.rs` for consistency.

### crates/follow

- crates/follow/src/server.rs:115 [low] performance/blocking: `Shared::set` holds the std `status` mutex across `store::save` (create+write+`sync_all`+rename on the SD card) on the single-threaded runtime, stalling the follow control loop and every other socket client during the fsync, and `publish`/`count_move` block on the same mutex. Save outside the lock (or via `spawn_blocking`) and re-check state after.
- crates/follow/src/store.rs:50 [low] dead-code/dup: `save` re-implements tmp+fsync+rename instead of `auth::atomic::write` (which also fsyncs the directory); the parent-dir fsync is missing so the state can be lost on power cut. Reuse the shared helper.

### crates/*-proto

- crates/ptz-proto/src/lib.rs:485 [low] dead-code/duplication: `request()` (connect, write line, bounded `read_until` response) is copy-pasted verbatim in `lights-proto/src/lib.rs:455`, `follow-proto`, and `audio-proto` `read_response` (line 563); a future fix (e.g. missing timeout on the free function, documented "No timeout of its own") must be made 4 times. Move to a shared `proto-line` helper crate.
- crates/audio-proto/src/lib.rs:612 [low] robustness: `vec![0u8; header.len as usize]` allocates up to `MAX_FRAME_BYTES` per frame on every `read_frame` (a fresh Vec per 20 ms frame) rather than reusing a buffer like `PlaySink` does (`buf`), churning the allocator on a board whose encoder oopses on fragmentation. Keep a reusable payload buffer in `CaptureStream`.

### Not found (checked)

- Every web `/api` handler has an extractor: admin-only routes use `AdminUser`; `talk` double-checks `is_admin` for `StreamUser`. No path traversal in `logs::resolve` (name must be listed in the directory, `O_NOFOLLOW`).
- Secrets written 0600 via `auth::atomic::write`; JWT/stream-token/PBKDF2 compares are constant-time; WebSocket size limits set (`audio.rs:219`); unix-socket servers cap connections, line length and idle time.

## Review: system crates (read-only, no build)

Format: `path:line [severity] category: problem. fix.`

### ota
crates/ota/src/service/mod.rs:1275 [high] ab-slot: `booted_slot` trusts `record.last_booted` and only falls back to `--slot-dir` when it is None; if kboot's select failed and config.sh used `boot/last` (select.rs falls back to it), `last_booted` is stale, so `commit()` (l.781-788, `mark_successful(booted)`) and `SdDirStore::refuse_booted` act on the wrong slot (can overwrite the running tree or commit a slot that is not the one running). Derive the slot from `slot_dir` vs `layout.install_dir(A|B)`/data root first, use `last_booted` only as tie-break, and warn on disagreement.
crates/ota/src/service/mod.rs:552 [med] download: `download(&available.kup_url, &dest, progress)` goes to `download_with_retry(..., expected=None, ...)` (source.rs:134), so nothing caps the body; a server that streams past Content-Length/estimate fills the SD card (the only guard is the 2x free-space precheck at l.528-538, skipped when `available.size` is None). Pass a size cap (e.g. `Expected`-like max = estimate*1.5 or a hard MAX_KUP) into `download_to` and abort when `have` exceeds it.
crates/ota/src/shim.rs:122 [med] ota-brick: boot-shim files (config.sh, boot/bin/kboot, boot/lib/*) are shared by both slots and renamed into place with no check that the new `kboot` runs (only sha256 vs signed manifest); a signed-but-broken kboot/config.sh breaks A and B and rollback cannot help. Before the rename loop, execute the staged `kboot.new --version`/`status` (and `sh -n config.sh.new`) and abort on failure.
crates/ota/src/shim.rs:124 [low] ota-atomicity: a rename error mid-loop returns Err after some shim files are already replaced (libs new, kboot old); `abort()` cannot undo it. Keep `*.old` copies and restore on error, or at least log which files were replaced in the error.
crates/ota/src/service/mod.rs:1031 [low] async-blocking: `downloaded_file` does `persist()` (write+fsync on FAT) while holding the `inner` std Mutex on the single-thread runtime; `status()` (l.311) also reads both selector files synchronously per poll. Move disk I/O off the lock / into spawn_blocking.
crates/ota/src/service/mod.rs:1131 [low] dead-code: `select_store` always returns `SdDirStore` and refuses MTD components, so `MtdStore`/`write_image` (mtd.rs, ~650 lines + tests) and `bootctl::uboot` (880 lines) are compiled into `update` but unreachable. Gate behind a cargo feature or delete until OTA-22 lands.
crates/ota/src/mtd.rs:455 [low] flash-safety (dead today): `padded = n.div_ceil(write) * write` can exceed `buf.len()` (= erase_size) when write_size does not divide erase_size, and `buf[n..padded]` panics; also the partition is erased/written before the component digest is confirmed (`reader.finish()` runs after). Assert `erase % write == 0` in `FlashInfo` and verify the digest before erasing, or write via a staging partition.
crates/ota/src/service/server.rs:83 [low] security: socket is created with the umask mode and chmod'ed to 0600 afterwards (bind -> set_permissions race); `Request::Commit` (mod.rs:781) lets any connecting client force a trial commit without the health check. Set `umask(0o177)` around bind (or bind in a 0700 dir) and gate `Commit` behind a debug flag.

### ota-manifest
crates/ota-manifest/src/manifest.rs:358 [low] ota-brick: `validate_rel_path` accepts names that cannot exist on vfat (`:*?<>|"`, trailing dot/space) and does not detect case-insensitive duplicates (`A.txt` vs `a.TXT`), so such a signed release passes `./x kup` and every camera check but fails at extract time (`create_new` EEXIST/EINVAL) after the seq was published. Reject those in `Manifest::validate` so `xtask kup` fails at build time.
crates/ota-manifest/src/policy.rs:46 [low] policy: `Policy::check` ignores `m.channel`; a signed beta manifest served from the stable `latest/download` URL is accepted on a stable device. Compare against the configured channel (or document that channel is advisory).

### bootctl / kboot
crates/bootctl/src/uboot.rs:517 [low] error-swallow: `record_from_env(&loaded.env).ok().flatten()` hides a malformed `kamoder_*` env and restarts seq from `rec.seq`; a corrupt value is silently overwritten instead of reported. Propagate the error (or log it) before writing.
crates/bootctl/src/uboot.rs:515 [low] ota-brick (P2, unwired): with `EnvLayout::Single` a power cut during `store` loses the whole env including vendor `bootcmd`/`bootargs`; the module doc admits it. Refuse `Single` in `UbootEnvControl::store` unless the caller opts in, before this backend is ever pointed at real NOR.
crates/bootctl/src/machine.rs:115 [low] a-b: `activate(.., tries = 0)` stores a trial that `choose` immediately rolls back (and `kboot activate --tries 0` is accepted); reject 0 (clamp to >=1).
crates/kboot/src/select.rs:64 [low] a-b: `ctl.invalidate(choice.slot)?` / `ctl.select()?` after a missing-tree veto abort `select` on any selector write error, so config.sh takes the `boot/last` path with the try already consumed and no guard. Acceptable, but log the failing step so boot.log explains the fallback.

### fetch
crates/fetch/src/download.rs:182 [low] download: the 416 "complete" branch finalizes `.part` with no hash/size check when `expected` is None (the OTA case); the downstream Kup verify catches it, but a truncated-then-"complete" partial stays on disk until verify fails. Only accept when `total` was previously recorded, else restart.
crates/fetch/src/lib.rs:285 [low] security: redirect `Location` is followed to any https host, re-sending caller headers (incl. `Range`, `Accept`) to each hop; fine today (no credentials) but would leak a future `Authorization` header cross-host. Drop sensitive headers when the authority changes.

### supervisor
crates/supervisor/src/logs.rs:91 [high] wedge: `LogSink::line/note/alert` use blocking `SyncSender::send` (queue 256) and are called from async tasks/actor handlers on the current-thread runtime (service.rs `pump`, `note`, `alert`); if the writer thread stalls on a hung SD write the runtime blocks, so no SIGCHLD reaping, no restarts, no control socket. Use `try_send` (count drops in `kamoder_supervisor_log_errors_total`) for note/alert/line, or `spawn_blocking`.
crates/supervisor/src/main.rs:369 [med] boot-fatal: `logs::start(...)?` aborts the supervisor (and so never starts the watchdog feeder/wifi) when `log_dir` cannot be created (SD read-only/full/absent), contradicting "supervision must not depend on" the card. On error fall back to a console/null sink and keep going.
crates/supervisor/src/main.rs:443 [med] wedge: `wait_for_signal` returns immediately when `signal(SIGTERM|SIGINT)` registration fails, which proceeds to `Shutdown` and stops every service (feeder last, but still a full stack teardown on a recoverable error). On failure `std::future::pending().await` (log the error) instead of returning.
crates/supervisor/src/service.rs:623 [med] restart-loop: `consecutive_failures` only resets on exit code 0, never after a long healthy run, so a service that crashes once per day reaches `backoff_max` (30 s default) permanently; for `critical` feeder-like services this delays recovery. Reset the counter in `Exited` when `started_at.elapsed()` exceeds the restart window.
crates/supervisor/src/service.rs:672 [med] oom: `pump` comment says `next_line` is bounded, but tokio `Lines::next_line` is unbounded; a child printing binary data/no newline grows the supervisor's buffer without limit (32 MB RAM). Read with `read_until` on a `take(MAX_LINE)` reader and split.
crates/supervisor/src/supervisor.rs:183 [med] restart-loop: `on_link_died` rebuilds a dead service actor immediately with no backoff or cap; a service whose actor keeps dying (panic in `on_start`/handler escalated to link death) spins at full CPU. Add a per-service rebuild counter with backoff and give up after N in a window.
crates/supervisor/src/service.rs:306 [low] silent-stop: `child.id()` returning None `return`s after publish() with no restart scheduled, leaving the service Stopped/unsupervised forever. Treat it as a failed spawn (`schedule_restart`).
crates/supervisor/src/supervisor.rs:294 [low] board-safety: `Resolve{spawn:true}` (control `start`/`restart`) will start a service the board profile disabled via `when` (`apply_board`), e.g. `lights` on a board without `[lights]`. Remember the skip reason and refuse in `dispatch`.

### wifi
crates/wifi/src/wpa.rs:69 [med] wifi-loss: `Network::render` always quotes `psk="..."`, but `parse_config` (l.89) accepts the unquoted 64-hex raw PSK form (and unquoted hex SSIDs); a last-good/rollback network parsed from such a config is rewritten as `psk="<64 hex>"`, which wpa_supplicant rejects (passphrase max 63), so `RollBack`/`Apply` leaves the camera off Wi-Fi (the only way in on many units). Emit 64-hex PSKs unquoted and hex SSIDs as `ssid=<hex>`, or refuse to treat them as rollback targets.
crates/wifi/src/wpa.rs:42 [low] validation: `validate` requires 8..=63 chars so a legitimate 64-hex PSK from the web/camera.conf is rejected as `PskLength`. Accept exactly 64 hex digits.

### ntp
crates/ntp/src/clock.rs:49 [low] security: any single unauthenticated SNTP reply with |offset| > 0.5 s steps the clock, with no upper bound and no second-source agreement after the first sync; a spoofed reply can move time years (TLS cert validity in `fetch`, JWT `exp`, log times). After the first sync require the same offset from two servers, or cap steps (e.g. refuse > 1 day without a second source).
crates/ntp/src/client.rs:120 [low] validation: round-trip `delay` (computed in `compute`) is never checked (negative or multi-second delays still produce an offset). Reject `delay < 0 || delay > 5 s`.

### telemetry
crates/telemetry/src/lib.rs:192 [med] boot-fatal: `install_with_console` propagates `Exporter::from_env()?` and `install_metrics(..)?` errors, so a bad `ANYKA_METRICS` value, a failed `bind` of `http:` (children inherit the supervisor's env, second process hits EADDRINUSE) or an unwritable textfile dir makes every service (wifi, ntp, update, wdt) exit at start and restart-loop. Log the error and continue with `Exporter::Off`.
crates/telemetry/src/lib.rs:433 [low] sd-wear: every service rewrites `<service>.prom` with `sync_all()` every 15 s on the SD card (~12 files, 5760 fsyncs/day each). Drop the fsync (a torn rename is harmless for metrics) or write to /tmp.

### board
crates/board/src/handoff.rs:36 [low] security: handoff goes to the fixed `/tmp/kamoder-board.json` + `.tmp` via `fs::write` (follows symlinks, no O_EXCL); any local user can pre-create a symlink. Create the tmp with `create_new` and mode 0600, or use `/run`.
crates/board/src/resolve.rs:113 [low] resilience: `scan()` aborts the whole resolution (`load(&path)?`) when any one `*.toml` in the directory is malformed, so a stray bad profile makes the board unresolved and every service falls back (all `when` services start). Skip and log unparsable profiles, failing only if the chosen one is bad.
crates/board/src/resolve.rs:80 [low] silent-fallback: a camera whose detection fails resolves to `generic-v4l2` (test-pattern video backend) with only a `warn`; services then run with a fake video source and no lights/PTZ. Surface this in the supervisor ready report/banner as an error.

### xtask
xtask/src/kup.rs:192 [med] ota-seq: `seq = o.seq.or(git.commit_time)` ties the anti-replay counter to the git committer time; a rebase/cherry-pick/skewed clock yields a lower seq (cameras treat the release as "up to date", `Replay`), and a future-dated commit ratchets `highest_seq` forever, so all later releases are refused until the card is reflashed (state.json is kept by `./x flash`). Use a strictly increasing source (release-tag counter / CI run number) and refuse a seq not above the previous release's manifest; reject commit_time > now+1 day.
xtask/src/flash.rs:61 [low] flash-safety: `replace_dir(Factory)` deletes `Factory/` before copying, so an interrupted copy leaves the card with no `config.sh` and no autostart (and `sync_anyka_rust` then clears `boot/`). Copy to `Factory.new` and swap, and copy `anyka_rust/` before replacing `Factory/`.
xtask/src/flash.rs:226 [low] durability: `copy_file` never `sync_all()`s each file; correctness relies on the final `sync`/udisks unmount, and the `--keep-mounted` path prints "written and synced" after only a `sync`. Fine on success, but add `writer.sync_all()` for config.sh/kboot.

### Not found / checked clean
- Tar extraction (ota/src/store.rs, sd.rs, shim.rs): only regular files/dirs, `validate_rel_path` on every entry, size+sha256 per file, duplicate/unknown/missing refused, staging dir then rename; no traversal found.
- Signature chain (ota-manifest lib.rs/keys.rs, kup.rs): signature verified before any field is read, trusted comment bound, legacy (non-prehashed) signatures refused, component digests checked while streaming; no bypass found.
- bootctl record/CRC/seq (record.rs, sd.rs): in-place alternate-copy write with fsync of file and dir, RFC 1982 seq, field range checks; machine.rs `choose` terminates and always returns a slot.
- wifi recovery (recovery.rs): power GPIO restore is guarded by `PowerGuard` + startup `ensure_usb_power_on`; update-proto and xtask itest/gen_onvif/checks reviewed lightly, no findings.

