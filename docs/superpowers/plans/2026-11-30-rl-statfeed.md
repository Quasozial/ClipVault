# Rocket League Statfeed Auto-Save Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Your own Rocket League assists, saves, epic saves and demos become markers and auto-save triggers; the goal trigger fires only on your own goals.

**Architecture:** `rl_stats.rs` gets a stateful `RlTracker` that remembers the viewed player from `UpdateState` (`Game.Target`) and turns `GoalScored`/`StatfeedEvent` into `RlEvent`s carrying an optional trigger; the listener pushes them on the bus as today. Settings, scheduler `matches` and the Settings/marker UI gain the new kinds.

**Tech Stack:** Rust, React + TypeScript (vitest).

**Spec:** `docs/superpowers/specs/2026-11-30-rl-statfeed-autosave-design.md`

Paths relative to `clipvault/`. Rust: `cd src-tauri && cargo test <filter>`; frontend: `npx tsc --noEmit && npx vitest run`; keep clippy clean.

## Global Constraints

- "You" = last `Data.Game.Target` from an `UpdateState` with `Data.Game.bHasTarget == true`; a player matches on `Name`, `Shortcut`, `TeamNum`.
- Statfeed `EventName` compared case-insensitively: `Assist`, `Save`, `EpicSave`, `Demolish`; `Goal` ignored; other names logged once each (`tracing::info!`).
- Marker kinds (serde/as_str): `assist`, `save`, `demo`. Labels: "Assist", "Save", "Epic save", "Demo – <victim name>" ("Demo" without a victim).
- Goals: marker for every goal (unchanged label), trigger `RlGoal` only when `Scorer` is you.
- New `AutoSave` bools (serde default false): `rl_assist`, `rl_save`, `rl_epic_save`, `rl_demo`.
- New `Trigger`s: `RlAssist`, `RlSave`, `RlEpicSave`, `RlDemo`.

## Review Focus

- No `UpdateState` seen yet (or `bHasTarget` false): no trigger fires, markers for goals still appear. → Task 1 test `no_target_no_triggers`.
- `Data` as a JSON-encoded string (existing RL behaviour) also for StatfeedEvent/UpdateState. → Task 1 test `statfeed_string_data`.
- Two players with the same name on different teams: an opponent's save must not count. → Task 1 test `same_name_other_team_is_not_you`.
- Existing goal behaviour: markers for opponents' goals unchanged. → Task 1 test `opponent_goal_marker_without_trigger`.
- Old settings files load with the four new flags false. → Task 2 test `old_settings_without_rl_flags_load`.

---

### Task 1: Tracker in `rl_stats.rs` + marker kinds + triggers

**Files:** `src-tauri/src/rl_stats.rs`, `src-tauri/src/db/clips.rs` (kinds), `src-tauri/src/events.rs` (triggers), `src-tauri/src/autosave.rs` (`matches` arms, temporarily `false` until Task 2 adds flags — or do Task 2's settings first; implementer's choice, keep the tree compiling per commit).

**Interfaces — Produces:**
```rust
pub struct RlEvent { pub kind: MarkerKind, pub label: String, pub trigger: Option<Trigger> }
#[derive(Default)] pub struct RlTracker { /* you: Option<(String, i64, i64)>, logged: HashSet<String> */ }
impl RlTracker { pub fn handle(&mut self, v: &serde_json::Value) -> Vec<RlEvent>; }
```
`parse_message`/`parse_value` are replaced by `RlTracker::handle` (keep a test helper that parses a raw string). The listener keeps one `RlTracker` per connection and pushes `BusEvent { at: now, kind, label, trigger }`.

- [ ] **Step 1: Failing tests** (existing goal tests adapted to `handle`): `update_state_sets_you`; `own_save_is_trigger` (`Save` with MainTarget = you → `RlEvent{Save,"Save",Some(RlSave)}`); `epic_save_label_and_trigger` (`EpicSave` → kind Save, "Epic save", `RlEpicSave`); `own_assist`; `own_demo_names_victim` ("Demo – PlayerB", `RlDemo`); `others_statfeed_ignored`; `same_name_other_team_is_not_you`; `own_goal_has_trigger`; `opponent_goal_marker_without_trigger`; `no_target_no_triggers` (goal before any UpdateState: marker, no trigger; statfeed: nothing); `statfeed_goal_ignored`; `unknown_event_name_ignored`; `statfeed_string_data`; `event_name_case_insensitive`; `bhastarget_false_keeps_previous_you`. Plus `marker_kind_roundtrip_rl_kinds` in clips.rs.
- [ ] **Step 2: Run** `cargo test rl_stats` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --no-fail-fast` — PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(rl): your assists, saves, epic saves and demos as markers`.

### Task 2: Settings flags + scheduler

**Files:** `src-tauri/src/settings.rs`, `src-tauri/src/autosave.rs`, `src/api.ts`, `src/mock/backend.ts`, `src/lib/autoSave.ts` (TRIGGERS list).

- [ ] **Step 1: Failing tests:** `old_settings_without_rl_flags_load`; autosave `matches_rl_triggers` (each new trigger true only with its flag; `RlSave` not matched by `rl_epic_save` and vice versa); TS `autoSave.test.ts`: a user who ticked only `rl_demo` keeps their choice on enable (TRIGGERS includes new keys).
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** Rust + TS suites — PASS.
- [ ] **Step 5: Commit** `feat(autosave): Rocket League assist, save, epic save and demo triggers`.

### Task 3: UI (Settings row, marker icons, library facets)

**Files:** `src/pages/Settings.tsx` (Rocket League row: Goal · Assist · Save · Epic save · Demo; hint "Only your own plays."), `src/api.ts` (`MarkerKind` + `"assist" | "save" | "demo"`), `src/components/MarkerIcon.tsx`, `src/styles.css` (`--mk-assist/save/demo`, `.mk-*`, chip colours), `src/lib/libraryView.ts` (OPTIONAL_MARKERS += assist, save, demo), `src/components/ClipCard.tsx` (MARKER_ORDER), `docs/VERIFY.md` (extend section 7 or 11).

- [ ] **Step 1: Failing test** in `libraryView.test.ts`: `lists rl stat markers only when present` (assist/save/demo appear after kill/round_win when a clip has them).
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `npx tsc --noEmit && npx vitest run` — PASS; browser preview (`?mock`): Auto-save Rocket League row shows five checkboxes.
- [ ] **Step 5:** VERIFY.md: in a RL match with all five ticked, your save/epic save/assist/demo/goal each make one auto clip; an opponent's goal does not; marker labels match.
- [ ] **Step 6: Commit** `feat(settings): Rocket League stat triggers in Auto-save`.
