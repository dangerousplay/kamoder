# Tasks — clap everywhere, PTZ on the head sensor, Rust review

**Spec**: `.specs/features/clap-and-ptz-head/spec.md`
**Status**: Done 2026-12-20 (T13: user chose highs + mediums, fixed on separate branches as feature `review-fixes`)
**Design**: inline (no new architecture; decisions below)

## Decisions taken at Tasks time

- D1 Head sensor rule = `ptz.sensor` else first `video.sensors`, one helper in `board` (PTZ-H-01). `follow` switches to it (no behaviour change).
- D2 ONVIF: advertise PTZ on head profile only, accept any listed token (lenient, Q1 default). Partially reverts `da83fca`; its "sensor missing" case now yields no PTZ profile rather than a misleading one.
- D3 kboot migrates to clap with trimmed features; size/time measured, user decides if over budget (CLI-03).
- D4 xtask: clap top-level `Subcommand` enum, each variant `#[arg(trailing_var_arg, allow_hyphen_values)] rest: Vec<String>` forwarded to the existing task fns — no rewrite of task internals.
- D5 Pre-existing uncommitted 2026-11-01 work (24 files: follow guided mode, homing, orientation, UI hints, FOLLOW-TRACKING.md) gets committed first (T0) so task commits stay atomic.

## Execution Plan

```
T0 (commit pending WIP — needs user OK)
 ├─[P]→ T1 review (read-only) ──────────────→ T13 triage → T14+ (appended)
 ├─[P]→ T2 ptz-probe   T3 wiphy-netns   T4 fetch example      (clap, small)
 ├─[P]→ T5 kboot clap + size/time report
 ├─[P]→ T6 xtask clap dispatch
 └─[P]→ T7 board ptz_sensor helper → T8 onvif head-only PTZ
                                   → T9 web API sensor → T10 webui snapshot
T2..T10 → T11 docs (CONVENTIONS, FOLLOW-TRACKING, STATE) + ./x ci
T11 → T12 deploy + live check (AV100)
```

## Gate Check Commands

| Gate | Command |
|---|---|
| host-ptz | `./x test -p anyka-ptz -p follow -p onvif -p board` |
| itest-support | `./x test -p anyka-itest-support` |
| fetch | `cargo +nightly build -p fetch --examples` |
| kboot | `./x test -p kboot` |
| board-follow | `./x test -p board -p follow` |
| onvif | `./x test -p onvif` |
| web | `./x test -p web` |
| webui | `./x webui` |
| ci | `./x ci` |
| none | `true` |

## Task Breakdown

### T0: Commit pending follow guided mode and homing work

**What**: Commit the 2026-11-01 working-tree changes as-is (D5).
**Where**: `crates/follow`, `crates/onvif`, `crates/anyka-ptz`, `crates/board`, `crates/anyka-av100`, `crates/camerad`, `boards/`, `tools/`, `webui/`, `docs/notes/`
**Depends on**: none
**Done when**:

- [ ] tests of touched crates pass
- [ ] clean `git status` apart from this feature's specs

**Gate**: host-ptz
**Status**: Pending

---

### T1: Review the Rust workspace

**What**: Read-only review (REV-01): correctness, unsafe/SAFETY, error handling, CONVENTIONS drift, dead code. One line per finding `path:line sev: problem. fix.`
**Where**: `.specs/features/clap-and-ptz-head/review.md`
**Depends on**: T0
**Done when**:

- [ ] review.md lists findings with file:line + severity

**Gate**: none
**Status**: Pending

---

### T2: Migrate ptz-probe to clap

**What**: clap derive: global `--ptz`, `--presets`; subcommands `status`, `goto <pan> <tilt>`, `move <pan> <tilt> <seconds>`, `home` (CLI-01, CLI-07).
**Where**: `crates/anyka-ptz/src/bin/ptz-probe.rs`, `crates/anyka-ptz/Cargo.toml`
**Depends on**: T0
**Done when**:

- [ ] parse tests: `goto 87.5 35`, `--ptz sim status`, defaults
- [ ] module doc updated

**Gate**: host-ptz
**Status**: Pending

---

### T3: Migrate wiphy-netns to clap

**What**: Positional `<interface> <pid>`, exit 2 on usage error (CLI-04).
**Where**: `itest/support/src/wiphy_netns.rs`, `itest/support/Cargo.toml`
**Depends on**: T0
**Done when**:

- [ ] parse test passes

**Gate**: itest-support
**Status**: Pending

---

### T4: Migrate fetch example to clap

**What**: clap as dev-dependency (CLI-06). SPEC_DEVIATION: kept hand-parsed, documented as the exception — the example measures fetch's binary size and clap would distort it.
**Where**: `crates/fetch/examples/get.rs`, `crates/fetch/Cargo.toml`
**Depends on**: T0
**Done when**:

- [ ] example builds

**Gate**: fetch
**Status**: Pending

---

### T5: Migrate kboot to clap

**What**: clap derive replacing the hand parser, same `Command` shape, `--flag=value` accepted, defaults poll 10 / tries 3; trimmed clap features; report stripped ARM size before/after (CLI-02, CLI-03, CLI-07).
**Where**: `crates/kboot/src/cli.rs`, `crates/kboot/src/main.rs`, `crates/kboot/Cargo.toml`
**Depends on**: T0
**Done when**:

- [ ] ported cli tests pass + new `--flag=value`, defaults, unknown-flag tests
- [ ] size delta recorded in this task's notes

**Notes**: stripped ARM kboot 404 456 B (hand parser) → 691 208 B (clap, workspace features), +280 KiB. Trimmed clap features (no color/suggestions) only 670 728 B and are unified back in a workspace build. SPEC_DEVIATION (CLI-03 budget 150 KiB): kept clap; SD space is not a constraint and only touched pages are loaded. Start time not measured on device yet (T12).

**Gate**: kboot
**Status**: Pending

---

### T6: Migrate xtask dispatch to clap

**What**: clap `Subcommand` per task with pass-through `rest` (D4); `./x help` lists tasks (CLI-05).
**Where**: `xtask/src/main.rs`, `xtask/Cargo.toml`
**Depends on**: T0
**Done when**:

- [ ] `./x help`, `./x check-boards`, `./x deploy` (usage error) behave as before

**Gate**: `H=$(rustc -vV | sed -n 's/^host: //p') && cargo clippy --release --manifest-path xtask/Cargo.toml --target $H --config "build.target=\"$H\"" --config 'unstable.build-std=[]' --all-targets -- -D warnings && ./x check-boards`
**Status**: Pending

---

### T7: Add board ptz_sensor helper

**What**: `Profile::ptz_sensor()` = `ptz.sensor` else first sensor, None without `[ptz]` (D1, PTZ-H-01); follow uses it.
**Where**: `crates/board/src/profile.rs`, `crates/follow/src/main.rs`
**Depends on**: T0
**Done when**:

- [ ] unit tests: explicit, fallback, no ptz

**Gate**: board-follow
**Status**: Pending

---

### T8: Advertise ONVIF PTZ only on the head sensor profile

**What**: `Media.ptz` -> head sensor index; PTZConfiguration only on that profile (Media + Media2); warn once if missing; lenient token check (PTZ-H-02, H-03, H-06).
**Where**: `crates/onvif/src/media.rs`, `crates/onvif/src/ptz_soap.rs`, `crates/onvif/src/main.rs`
**Depends on**: T7
**Done when**:

- [ ] test: 2 sensors, ptz.sensor=1 -> only profile_1 has PTZ
- [ ] PTZ call with profile_0 still accepted

**Gate**: onvif
**Status**: Pending

---

### T9: Expose PTZ head sensor in web API

**What**: `PtzStatus.sensor` from the board helper (PTZ-H-04).
**Where**: `crates/web/src/ptz.rs`, `crates/web/src/api_tests.rs`, `webui/src/lib/api.ts`
**Depends on**: T7
**Done when**:

- [ ] api test: status JSON has `sensor`

**Gate**: web
**Status**: Pending

---

### T10: Show the head sensor on the web PTZ page

**What**: SnapshotView `camera={status.sensor}`; cameras badge "moves with PTZ" (PTZ-H-04, H-05).
**Where**: `webui/src/pages/ptz.tsx`, `webui/src/components/ptz/follow-card.tsx`, `webui/src/pages/cameras.tsx`
**Depends on**: T9
**Done when**:

- [ ] webui builds without type errors

**Gate**: webui
**Status**: Pending

---

### T11: Update docs and run the full gate

**What**: CONVENTIONS CLI (no exceptions), FOLLOW-TRACKING ptz-probe syntax, STATE (CLI-08, DEP-01).
**Where**: `.specs/codebase/CONVENTIONS.md`, `docs/notes/FOLLOW-TRACKING.md`, `.specs/project/STATE.md`
**Depends on**: T1, T2, T3, T4, T5, T6, T8, T10
**Done when**:

- [ ] `./x ci` green

**Gate**: ci
**Status**: Pending

---

### T12: Deploy to the AV100 and verify live

**What**: dist + webui; SSH hot-swap onvif, web, follow, ptz-probe, www; kboot status on device then boot copy; PTZ-H-07 checks; user reboots (DEP-02, DEP-03).
**Where**: `docs/notes/HARDWARE-FINDINGS.md`
**Depends on**: T11
**Done when**:

- [ ] GetProfiles PTZ only on head profile
- [ ] web PTZ view moves
- [ ] after user reboot all services up

**Gate**: none
**Status**: Pending

---

### T13: Triage review findings

**What**: Go through review.md with the user; append accepted fixes as T14+ (REV-02).
**Where**: `.specs/features/clap-and-ptz-head/tasks.md`
**Depends on**: T1
**Done when**:

- [ ] decision recorded per finding

**Gate**: none
**Status**: Pending

---

## Traceability

| Req | Tasks |
|---|---|
| CLI-01 | T2 |
| CLI-02, CLI-03 | T5 |
| CLI-04 | T3 |
| CLI-05 | T6 |
| CLI-06 | T4 |
| CLI-07 | T2–T6 |
| CLI-08 | T11 |
| PTZ-H-01 | T7 |
| PTZ-H-02, H-03, H-06 | T8 |
| PTZ-H-04, H-05 | T9, T10 |
| PTZ-H-07 | T12 |
| REV-01, REV-02 | T1, T13 |
| DEP-01..03 | T11, T12 |
