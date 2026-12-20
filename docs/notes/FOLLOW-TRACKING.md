# Follow / motion tracking on the AV100: findings and the reversing plan

Status as of 2026-11-01. This note covers what was measured on the live
AV100 (dual SC2331, `anyka-av100-ptz`), what the Rust stack does now, and
what remains to be recovered from the vendor `ipc` so the Rust tracker can
match it. Evidence tags as in the other notes: **[C]** confirmed in code or
disassembly, **[H]** confirmed on hardware, **[I]** inferred.

## 1. Hardware facts

### 1.1 Which sensor is where

- **Sensor 1 rides on the pan/tilt head. Sensor 0 is fixed in the base.**
  [H] With the head driven through a pan/tilt grid, only sensor 1's picture
  changes. The vendor `device.config` agrees: `motor_control_sensor=1` [C].
- The web UI numbers cameras from 1, so "Camera 1" is sensor 0 (fixed) and
  "Camera 2" is sensor 1 (head).
- The vendor's own tracker does **not** use sensor 0 at all. It runs person
  detection on the head's sensor (§3). The vendor's "digital gun-ball" is an
  unrelated digital-PTZ (crop window) feature, off on this unit (§3.6).

### 1.2 Picture orientation

- `AK_ISP_SET_FLIP_MIRROR` = `0x4004_4979` on `/dev/isp-param-N`, payload
  `{u32 flip, u32 mirror}`, absolute values [C]. `ak_isp.ko` forwards it to
  the sensor (SC2331 register `0x3221`: `0x60` = vertical flip, `0x06` =
  mirror) and re-applies it on every STREAMON [C].
- The tuning files already set an orientation through MISC module 21 (`u16`
  flip at module byte 22, `u16` mirror at byte 24) [C]:

  | Tuning file | Day subfile | Night subfile |
  | --- | --- | --- |
  | `isp_sc2331_mipi_2lane_mipi0.conf` | flip 1, mirror 1 | flip 1, mirror 1 |
  | `isp_sc2331_mipi_2lane_mipi1.conf` | flip 0, mirror 0 | flip 1, mirror 1 |

  The night subfile of mipi1 would turn the head's picture over at a
  day/night reload. The Rust stack loads only the day subfile today.
- `camerad` takes `CAMERA_FLIP` / `CAMERA_MIRROR` (sensor lists, from
  `camera.conf`), XORed with the tuning's MISC values. On this unit:
  - **Sensor 0** reads correctly with **flip only** (`CAMERA_FLIP` ∋ 0,
    `CAMERA_MIRROR` ∌ 0) [H]. Flip + mirror leaves it upright but mirrored
    (a door hinged on the wrong side compared with sensor 1's view). The
    tuning alone leaves it upside down, which was the original user report.
  - **Sensor 1** needs flip + mirror (a 180° turn) [H]: at the tuning's
    orientation, ceiling lights appear at the bottom.
  - Live setting: `CAMERA_FLIP=0,1`, `CAMERA_MIRROR=1`.
- The ISP 3D-NR motion grid comes from sensor readout, so it is flipped
  together with the picture [I, from the mechanism]. Follow therefore XORs
  its axis signs with the same lists.

### 1.3 Head geometry (preset_motor)

Measured on sensor 1 with 640×360 snapshots and phase correlation [H]:

| Quantity | Value |
| --- | --- |
| Pan travel | 0..175 user steps (1 user step = 10 phase steps) |
| Tilt travel | 0..70 user steps |
| Pan, picture shift per step | ≈ 16–17 px at 640 wide → a frame ≈ 40 pan steps |
| Tilt, picture shift per step | ≈ 7.7 px at 360 tall → a frame ≈ 47 tilt steps |
| Sign at the tuning orientation | pan+ moves the view right; tilt+ moves it down |
| Backlash on reversal | ≈ 4 steps (the first 5-step move after a reversal shifted 12 px instead of ~84) |
| Lowest tilt (0) | close to the level of sensor 0's frame centre |

Cross-check with the vendor `device.config`: `motion_tracking_angle_of_lens
= 72` (horizontal field of view, degrees) and
`motion_tracking_step_per_angle_x = 55`. The vendor formula (§3.3) turns
`step_per_angle` into **user steps per 100°**: 0.55 steps per degree, so a
72° frame is ≈ 40 pan steps, as measured [C + H]. With the same formula,
`_y = 38` and the vendor's vertical focal length give ≈ 17 tilt steps per
frame height, against the measured ≈ 47. Either the vendor value is off for
this head, or the tilt measurement is (its correlation peak was weak). Re-measure tilt.

### 1.4 Homing (cmd 7)

- **Homing never clears `running_*`** [H]: cmd 9 still read 1 at 15 s while
  cmd 6 already read (0, 0). A zero-step cmd 5 `{flag 0}` does not clear it
  either. A completed absolute move does, which is why `ipc` always follows
  homing with a goto (`motor run to (%d,%d)`).
- The backend now waits the blind time, budgeted as both axes in sequence
  (`((H+4)+(V+4)) × 10 × (load_ms+1)` ≈ 12.7 s), then sends cmd 5
  `{flag 1, 0, 0}` and polls that goto to idle. A command held during homing
  follows straight after.
- `[ptz] home_on_start = true` homes at every start of `onvif`, whatever the
  driver or the last-position file says. Then `onvif` goes to the preset
  named `home` (any case), else the first preset, if one exists.

## 2. What the Rust follow does now

### 2.1 Relative mode (head sensor), the fallback

The detector reads the ISP 3D-NR motion grid (32×24 `u16` energies) of the
sensor on the head. Per grid it compares each cell with a running baseline,
applies hysteresis (`t_on`/`t_off`), and finds the largest connected blob.
A blob becomes a target after `decision_frames` grids. Each decision is a
proportional, clamped step, followed by `settle` and a re-seed.

**Limitation [H]:** the head's own motion lights up the whole grid. The
scene that comes into view looks like a target at the leading edge, so the
loop has to stop, settle and re-learn before it can detect again (≈ 2 s per
step). Before the warm-up (`warmup_frames`: the baseline is raised to each
cell's peak for N grids after a re-seed) this fed back on itself and ran
the head into the pan border.

### 2.2 Guided mode (fixed sensor), the default on this board

`[ptz.follow.guide]` makes follow detect on **sensor 0**, which the head
never disturbs, and map each detection to an **absolute** head position:

```
goal = center + (centroid_permille - 500) / 1000 * span        (per axis)
```

- Smoothing: the goal moves `smoothing` (0.6) of the way per detection.
- Rate: at most one goto per `interval_ms` (200 ms), sent while the head
  is still travelling (the driver retargets an absolute move in flight).
- Deadband: an axis keeps its last goal until the change exceeds
  `deadband = [2, 4]` steps (the blob's vertical centroid wanders between
  head and body).
- A target lost for less than `hold_ms` (1 s) keeps its smoothed goal.
- After `return_after_s` without a target, follow sends `home`: the `home`
  preset if one exists, else the centre of travel.
- `CAMERA_FLIP`/`CAMERA_MIRROR` of the guide sensor negate `span`.

The map was fitted by eye [H, rough]. A sweep of sensor 1 over pan 85–130 /
tilt 0–5 was matched against a sensor 0 frame. Phase correlation across the
two lenses peaked at only 0.03–0.06, too weak to trust, so the
correspondence was read off door edges:

| Parameter | Value | Meaning |
| --- | --- | --- |
| `center` | `[96, 5]` | head pan/tilt that centres sensor 0's frame centre |
| `span` | `[-32, 39]` | head steps across sensor 0's width/height, at its tuning orientation |
| scale | sensor 0 ≈ 1.2× narrower than sensor 1 | |

Live result [H]: the first move goes out ≈ 0.3 s after a subject appears.
In 90 s, 13 moves held pan at 81–88 and tilt at 0–6 on a seated person.
Coverage is only what sensor 0 sees (pan ≈ 80–112).

The vendor `motion_tracking_dual_sensor_rate_x/y = 350` keys are **not in
`ipc`'s config table** [C], so this firmware ignores them. Guided mode is
our own design: the vendor never aims from sensor 0 (§3).

## 3. The vendor tracker, recovered (Ghidra)

Binary: `/ipc/ipc` from the mtd6 squashfs (ARM EABI5, uClibc, stripped, links
only `libc.so.0`, so every SDK library is static; 6 244 408 bytes, md5
`473cd02ba6004d151a6ad33aa25ef193`). The first LOAD maps file offset 0 at
`0x10000`, so **VA = file offset + 0x10000** for text and rodata. All
addresses below are VAs. Recovered with Ghidra 12.1 headless and
a headless export script that follows string, code and data references; every
claim here is **[C]** unless tagged.

### 3.1 Map

```
svp_proc (0x27a10)                         person detector, one thread
  ├─ SVP NN on the head sensor's frames → person boxes (class, l,t,r,b, score)
  ├─ ak_md_get_result (0x2a2f4)            motion boxes on the 32×24 MD grid
  └─ writes target offset dx/dy (0x615408 / 0x61540c)
vMotionTrackingStart (0xf0754)             start/stop, spawns:
  vMotionTrackingProc (0xef394)            preset_motor boards (this one)
  (0xefe1c)                                UART-MCU motor boards
    ├─ reads dx/dy via 0x23220
    ├─ steps = f(dx, dy, config)           §3.3
    ├─ PlatformPreSetMOTOR_Ctl (0x260c0)   cmd 6 read pos, cmd 5 goto
    └─ polls cmd 6 until the head arrives
```

Other names: `FUN_00105c2c(index)` is the config getter (a 266-entry
`{char *key, int default}` table at `0x5de258`; tracking keys
`0xb7` angle_of_lens, `0xb8`/`0xb9` step_per_angle x/y, `0xba`/`0xbb`
motor_reverse x/y, `0x34` support_motion_tracking, `0xf6`
motion_tracking_dev, `0xf7` motor_control_sensor, `0x2e`
support_preset_motor_drive, `0x8e`/`0x92` motor_top/bottom_dir, `0x90`/`0x94`
motor_top/bottom_steps, `0xe8` reset_sensor_direction). The plain
`device.config` key names are tail-merged into the `mcu_…` strings (pointer
= `mcu_` string + 4), which is why they show no string xrefs.

### 3.2 Detection: `svp_proc` (0x27a10)

- Loads a person-detection network, `persondet.bin`, from `/tmp` (flag file
  `/tmp/persondet_ok`) or the SD card (`/mnt/disc1/persondet_ok`), into the
  SoC's SVP accelerator (`ak_svp_create_chn`). Retries every 2 s while
  neither exists. **The model is not in the firmware dump**; it arrives at
  run time (cloud or card).
- Frame source: VI channel `0x11` (sensor 1) when `motion_tracking_dev` /
  `motor_control_sensor` select the motor sensor, else `0x10`. Network input
  is **320×180**. Runs only while tracking/alarm/draw flags are set, sleeping
  50 ms between frames.
- For each person box `(l, t, r, b)` (320×180 space), it takes the motion
  boxes from `ak_md_get_result` (result struct 0x5c bytes: up to 5 boxes
  `{left, top, right, bottom}` in 32×24 grid cells at ints 3.., count at int
  2 [I from use]). It scales them to 320×180 (`x·320/32`, `y·180/24`, a
  zero-width box gets +1 cell) and keeps the person if, for some motion box,
  - the overlap area is > **7 %** of the person box, and
  - the overlap is > **40 %** of the motion box.
- The largest qualifying person box wins. Output, at 640×360 scale:
  `dx = l + r − 320`, `dy = t + b − 180` (twice the centre offset). (0,0)
  becomes (1,0) so it still counts. `|dx| > 320` is discarded (dx = 0).
  No person: dx = dy = 0.

### 3.3 Aiming: `vMotionTrackingProc` (0xef394)

Setup (W×H = 640×360, or 480×480 when config `99` is set):

```
t  = tan(angle_of_lens · π/180 · 0.5)     angle_of_lens = 72
fx = W / (2t)        fy = H / (2t)        (one angle for both axes)
```

Loop, while not stopped:

1. Hold-offs: a start delay (`vSetMotionTrackingDelayTime`, 5000 ms at
   start), and `vSetMotionTrackingTmpClose(close, ms)`. A manual move sets
   it: 2000 ms after a manual motor command, indefinitely while one runs
   (`vMotorProc`). Also skipped while a PTZ self-check runs.
2. Read `(dx, dy)`; (0,0) = no target.
3. Direction per axis: pan dir = sign(dx), tilt dir = sign(dy). Each is
   inverted by `motor_bottom_dir` / `motor_top_dir`. **Both** are inverted when
   `reset_sensor_direction == 0`, by `motion_tracking_motor_reverse_x/y`,
   and by the current image-flip state (`0x5d3444 = reset_sensor_direction
   XOR user flip`, set by `video_flip_set`).
4. Steps, truncated toward zero, with a **gain of 0.7**:

   ```
   steps_x = trunc( deg(atan2(0.7·|dx|, fx)) · step_per_angle_x / 100 )
   steps_y = trunc( deg(atan2(0.7·|dy|, fy)) · step_per_angle_y / 100 )
   ```

5. Dead zone (preset_motor branch). `steps_x = 0` if below
   `angle_of_lens · 0.1 · motor_bottom_steps / 360 · 0.5`
   (= 1.75 steps here). `steps_y = 0` if below
   `angle_of_lens · 0.1 · motor_top_steps / 360` (= 1.4). Tilt is
   disabled entirely when `step_per_angle_y < 10`.
6. Read the position (cmd 6). Target = position ± steps, clamped to
   `[0, border]` (pan `motor_bottom_steps`, tilt `motor_top_steps`). Issue
   **one absolute goto** (cmd 5), then **block**: poll cmd 6 after 100 ms,
   then every 50 ms, until the head is exactly at the target. Sleep 15 ms.
7. Lost target: the time of loss is recorded (seconds). After **> 10 s**
   without a person, or **> 1800 s** of continuous tracking, it runs
   `fgMotorRunToLastPosition` (the saved resting position), then sleeps 3 s.

So the vendor loop is closed on the **moving** sensor and stop-and-go: it
detects, moves 70 % of the angular error, waits for arrival, and detects
again. It works there because a person detector, unlike motion differencing,
is not blinded by the head's own motion. The 7 %/40 % motion overlap only
filters static person-shaped false positives.

### 3.4 Motor command paths (context)

- `perset_motor_reset` (0xeb8ec): boot sequence cmd 3 speed, cmd 7 home,
  cmd 5 goto `motor_last_position` (the low byte × bottom multiple, the high
  byte × top multiple). This matches §1.4.
- `vMotorProc` (0xea1c0): manual PTZ (app, ONVIF, factory test) as **timed
  velocity bursts**. A command `{duration ms, dir 0–3}` (posted by
  `MotorRun` 0xeaac8) starts a cmd 4 run of 3000 steps; cmd 4 with 0 steps
  stops it when the duration expires. Duration = `scale · (1 + cfg[0x8f |
  0x93]·10 / k)`, where `0x8f`/`0x93` are `motor_top_scale` /
  `motor_bottom_scale`. That explains those keys [C; `k` is a runtime field,
  not decoded].
- `auto_ptz_thread` (0xeac68): patrol cruise, timed sweeps over both axes.

### 3.5 What it means for the Rust port

| Vendor | Rust today | Port decision |
| --- | --- | --- |
| Person NN on SVP, gated by MD boxes | ISP 3D-NR grid blob detector | NN needs the SVP accelerator interface (closed `ak_svp_*`, statically linked; no dedicated kernel module found) **and** the model, which is not in the dump. Keep motion detection; the 7 %/40 % gate does not apply without person boxes. |
| Detects on the head sensor, stop-and-go | Guided mode on fixed sensor 0, continuous | Keep guided mode (works without a NN). Port the vendor **relative mode** as the fallback (below). |
| `atan2` angular error, gain 0.7, `step_per_angle` | linear `offset · fov · gain` | Port the formula: it is exact for a pinhole lens and uses the same config keys. |
| Dead zone from `angle_of_lens · 0.1 · border / 360` | `dead_zone_permille` | Port as the default when the board gives no explicit value. |
| Block until arrival, then detect | settle + warm-up | Equivalent; keep ours (needed for motion differencing). |
| Hold 2 s after manual moves | 60 s | Make 2 s the default for parity; 60 s was a guess. |
| Return after 10 s lost / 30 min tracking | 15 s lost | Adopt 10 s, add the 30 min cap. |
| Axis signs XOR dir/reverse/`reset_sensor_direction`/flip | invert XOR CAMERA_FLIP/MIRROR | Same idea; keep. |

### 3.6 Not the tracker: "digital gun-ball"

`DigitalGunBallProc` (0xf4030, gated by `support_digital_gun_ball` and a
capability bit `0x1000`) is a **digital PTZ**. It slews a crop window toward
a target in 0..600 × 36..600 units (x step 4, or 30 in fast mode; y step 1,
or 20; 10 during a 3 s manual window) every 20 ms, and feeds a 5-slot
ring. `DigitalMotorRun` moves the window by 70/80 units per command and
saves `digital_motor_last_steps_x/y`. It does not drive the motor.

## 4. Remaining reversing work

1. `persondet.bin` and the SVP interface (`FUN_0002bed0` create,
   `FUN_0002cd70` run, `FUN_0002da1c` release): only worth doing if a model
   can be obtained. Look for where `persondet_ok` is produced (cloud
   download code in `ipc`).
2. `ak_mrd` (0x3b098 … 0x3bff0): the region detector behind the SDK MD
   (`flt_small`/`flt_big`, region size, "floating wadding", rectification
   level). It decides the motion boxes the gate uses, and could improve our
   grid detector.
3. The `k` field in `MotorRun`'s duration (needed only to reproduce manual
   PTZ speeds).
4. The MCU motor variant (`0xefe1c`, `patch/mcu/MAPP_V0.6_.bin`, Cortex-M):
   not used on this board.

Method: Ghidra headless with a reference-following export script (seeds by string,
`@code-address` or `&data-address`, exports C + asm), cross-checked in the
asm for soft-float argument order. rev.ng was tried and dropped for `ipc`.
It asserted in the lifter on this binary (patched locally), then ran out of
memory: more than 20 GB for a whole-binary lift, even with the model
restricted to four functions.

## 5. Working on the live camera: procedures and pitfalls

- **Calibration snapshots** without the web API: `(printf "GET
  /snapshot.jpg?camera=N HTTP/1.0\r\n\r\n"; sleep 3) | nc 127.0.0.1 3000`
  on the camera. BusyBox `nc` closes on stdin EOF, hence the `sleep`.
- **Moving the head by hand:** SIGSTOP `onvif` (the PTZ owner), run
  `ptz-probe goto P T` with `LD_LIBRARY_PATH=<root>/lib/sys`, then
  SIGCONT and SIGTERM `onvif` so it restarts and re-initialises the
  driver.
- **Restarting one service:** `kill -STOP`, rename `bin/x.new` over
  `bin/x`, then `kill -9`. The supervisor restarts it because it was
  signalled. A SIGTERM ends `on-failure` services (follow) with exit 0,
  and they are **not** restarted.
- **Restarting the whole stack repeatedly** (`swap.sh`) eventually leaves a
  `camera` process stuck in D state in `venc_chn_dev_ioctl`, holding
  `/dev/venc`. Only a reboot clears it.
- **Board profile keys are `deny_unknown_fields`.** Adding a key to
  `boards/*.toml` means redeploying every binary that loads the profile
  (`audio`, `camera`, `follow`, `lights`, `onvif`, `ota`, `rtsp`,
  `supervisor`, `web`, `wifi`). New keys with serde defaults that are left
  out of the file avoid that.
- **Running a test copy of follow next to the service:**
  `ANYKA_LOG=info,follow=debug ./bin/follow --state "" --enabled true
  --socket /tmp/follow-test.sock`. It logs every goto. Keep the real
  service switched off meanwhile.

## 6. Other findings from the same session

- **RTSP logins:** RTSP accepts only the ONVIF account (`etc/onvif.secret`),
  never web users. Their PBKDF2 hashes cannot answer Digest. This is
  intentional, and the web UI says so next to the RTSP URL.
- **Follow's "Paused" state** is the 60 s manual hold after any web or
  ONVIF PTZ move. The UI now explains it.

## 7. Open questions

- The vertical calibration: the vendor's `step_per_angle_y = 38` predicts ≈ 17
  tilt steps per frame height; we measured ≈ 47. Re-measure.
- A two-stage loop (guided coarse aim from sensor 0, then the vendor's
  relative correction on sensor 1 once the head stops) would remove the
  hand-fitted map error and the backlash. The vendor does only the second
  stage.
- Whether the vendor reloads the night tuning subfile, which flips sensor
  1, and compensates for it.
- Tilt coverage: the head cannot look below about sensor 0's centre line.
  Check whether the vendor clamps targets or ignores the lower half.
