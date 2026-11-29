# CS2 Events and Auto-Save Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** CS2 kills and round wins become clip markers, and clips save themselves on events chosen in Settings.

**Architecture:** A localhost HTTP listener (`cs2_gsi`) receives CS2 Game State Integration posts, diffs them into kill / round-win / round-end events and pushes them on the existing `EventBus`. The bus broadcasts every trigger-carrying event to a pure auto-save scheduler (`autosave.rs`) driven by a loop in `app/control.rs`; when it fires, `SaveService::save_range` saves the burst's window and the clip is tagged "auto".

**Tech Stack:** Rust (Tauri 2, tokio, serde_json, rusqlite), React + TypeScript (vitest).

**Spec:** `docs/superpowers/specs/2026-11-29-cs2-events-autosave-design.md`

All paths below are relative to `clipvault/`. Rust tests: `cd src-tauri && cargo test <filter>`. Frontend: `npx tsc --noEmit && npx vitest run`. CI also runs `cargo clippy --all-targets -- -D warnings` — keep it clean every task.

## Global Constraints

- No new crates (HTTP is hand-rolled on tokio `net`, already enabled).
- Listener binds `127.0.0.1` only; port constant `CS2_GSI_PORT: u16 = 49124`.
- Posts whose `auth.token` ≠ `Settings.cs2_gsi_token` are ignored (still answered 200).
- Old `settings.json` files must load: every new field has a serde default.
- Auto-save is off by default; `wait_s` default 8, range 2..=30; `cs2_multikill_min` default 3, range 2..=5.
- When the master switch is first turned on in the UI, `cs2_multikill`, `cs2_round_win`, `rl_goal` are pre-checked.
- Auto-saved clips get tag `auto`; toast/banner text starts "Auto-saved".
- Pre-roll before the first event: 10 s. Clip length never exceeds `max_save_length_s`.
- Auto-save runs only while the capture target is a game, never `Desktop`.
- New marker kinds serialize as `"kill"` and `"round_win"`.

## Review Focus

- CS2 reconnect / ClipVault start mid-round: the first post must set baselines, not emit kills for `round_kills` already > 0. → Task 4 test `first_post_sets_baseline`.
- Spectating after death: kills of the spectated player are ignored, but the round win still counts. → Task 4 tests `spectated_kills_ignored`, `round_win_while_dead`.
- Multi-kill where the threshold kill comes late: earlier kills of that round must be inside the clip. → Task 7 test `multikill_clip_starts_at_rounds_first_kill`.
- Hotkey save right after an auto-save of the same moment: no third clip from later signals inside the saved range. → Task 7 test `signals_inside_last_saved_range_ignored`.
- Malformed / oversized / split HTTP requests must not crash or stall the listener. → Task 5 tests `parse_split_request`, `parse_rejects_oversized`, `parse_bad_header`.

---

### Task 1: Marker kinds `Kill` and `RoundWin`

**Files:**
- Modify: `src-tauri/src/db/clips.rs:9-38` (enum, `as_str`, `parse`)
- Modify: `src/api.ts:16` (`MarkerKind`)
- Modify: `src/components/MarkerIcon.tsx` (`MARKER_NAMES`, glyphs)
- Modify: `src/styles.css` (`.mk-kill`, `.mk-round_win` colours next to existing `.mk-*`)

**Interfaces:**
- Produces: `MarkerKind::Kill` ("kill"), `MarkerKind::RoundWin` ("round_win"); TS `MarkerKind` gains `"kill" | "round_win"`; `MARKER_NAMES.kill = "Kill"`, `MARKER_NAMES.round_win = "Round win"`.

- [ ] **Step 1: Write failing test** in `clips.rs` tests: `marker_kind_roundtrip_new_kinds` — `for k in [MarkerKind::Kill, MarkerKind::RoundWin] { assert_eq!(MarkerKind::parse(k.as_str()).unwrap(), k) }` and `assert_eq!(MarkerKind::RoundWin.as_str(), "round_win")`.
- [ ] **Step 2: Run** `cargo test marker_kind_roundtrip_new_kinds` — expect compile FAIL (no variant).
- [ ] **Step 3: Implement** the variants in Rust; TS type, names, icons (crosshair for kill, flag/trophy for round win), CSS colours.
- [ ] **Step 4: Run** `cargo test marker_kind` and `npx tsc --noEmit` — PASS.
- [ ] **Step 5: Commit** `feat(markers): kill and round-win marker kinds`.

### Task 2: Triggers on the event bus

**Files:**
- Modify: `src-tauri/src/events.rs`
- Modify: `src-tauri/src/rl_stats.rs:163`, `src-tauri/src/app/control.rs:199`, `src-tauri/src/app/mod.rs:420`, `src-tauri/src/save.rs:627` (test helper) — add `trigger`

**Interfaces:**
- Produces (in `events.rs`):
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum Trigger { Cs2Kill { round_kills: u8 }, Cs2RoundWin, Cs2RoundEnd, RlGoal, Laugh, Manual }
  #[derive(Debug, Clone, PartialEq)]
  pub struct Signal { pub at: SystemTime, pub trigger: Trigger, pub label: String }
  // BusEvent gains: pub trigger: Option<Trigger>
  impl EventBus {
      pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Signal>; // capacity 64
      /// Broadcast only, nothing stored (no marker): used for Cs2RoundEnd.
      pub fn signal(&self, s: Signal);
  }
  ```
  `push` broadcasts a `Signal` when `ev.trigger.is_some()` (send errors from no receivers are ignored).
- Existing sources set: RL goal → `Some(Trigger::RlGoal)`, laugh → `Some(Trigger::Laugh)`, manual mark → `Some(Trigger::Manual)`.

- [ ] **Step 1: Write failing tests** in `events.rs`: `push_with_trigger_broadcasts` (subscribe, push one event with `Some(Trigger::RlGoal)` and one with `None`; `try_recv` yields exactly one Signal with label of the first); `signal_is_not_stored` (`bus.signal(..)`, then `between(..)` is empty and the receiver got it).
- [ ] **Step 2: Run** `cargo test bus_` / the two names — FAIL.
- [ ] **Step 3: Implement**; update the four `BusEvent { .. }` construction sites.
- [ ] **Step 4: Run** `cargo test` (whole crate, the sites touch several modules) — PASS.
- [ ] **Step 5: Commit** `feat(events): triggers and a broadcast subscription on the event bus`.

### Task 3: Settings model

**Files:**
- Modify: `src-tauri/src/settings.rs` (struct at `:108`, Default at `:143`, tests)
- Modify: `src/api.ts` (`Settings` interface at `:134`)
- Modify: `src/lib/settingsMerge.ts` only if it enumerates fields (check; nested object must merge like other fields)

**Interfaces:**
- Produces:
  ```rust
  #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
  #[serde(default)]
  pub struct AutoSave { pub enabled: bool, pub wait_s: u32, pub cs2_kill: bool, pub cs2_multikill: bool,
                        pub cs2_multikill_min: u8, pub cs2_round_win: bool, pub rl_goal: bool,
                        pub laugh: bool, pub manual: bool }
  // Default: enabled false, wait_s 8, cs2_multikill_min 3, all bools false.
  impl AutoSave { pub fn clamped(&self) -> AutoSave } // wait_s 2..=30, min 2..=5
  // Settings gains: #[serde(default)] pub auto_save: AutoSave, #[serde(default)] pub cs2_gsi_token: String
  ```
  TS: `export interface AutoSave {...same snake_case fields}`; `Settings.auto_save: AutoSave; cs2_gsi_token: string`.

- [ ] **Step 1: Write failing tests** in `settings.rs`: `old_settings_without_auto_save_load` (deserialize current default JSON with `auto_save`/`cs2_gsi_token` keys removed → `auto_save == AutoSave::default()`, token empty); `auto_save_clamped` (`wait_s: 99, cs2_multikill_min: 9` → 30, 5; `wait_s: 0, min 0` → 2, 2).
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement**; apply `clamped()` wherever settings are validated/saved (follow how other ranges are enforced in `settings.rs`).
- [ ] **Step 4: Run** `cargo test settings` and `npx tsc --noEmit && npx vitest run` — PASS.
- [ ] **Step 5: Commit** `feat(settings): auto-save and CS2 GSI token settings`.

### Task 4: CS2 state tracker (pure)

**Files:**
- Create: `src-tauri/src/cs2_gsi/mod.rs` (module root, `pub mod state; pub mod server; pub mod install;` added as tasks land)
- Create: `src-tauri/src/cs2_gsi/state.rs`
- Create: `src-tauri/src/cs2_gsi/fixtures/*.json` (hand-written GSI payloads, minimal fields)
- Modify: `src-tauri/src/lib.rs` (`mod cs2_gsi;`)

**Interfaces:**
- Produces:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum Cs2Event { Kill { round_kills: u8 }, RoundWin, RoundEnd }
  #[derive(Default)] pub struct Tracker { /* team, round, round_kills, round_phase, primed */ }
  impl Tracker { pub fn update(&mut self, v: &serde_json::Value) -> Vec<Cs2Event>; }
  pub fn kill_label(round_kills: u8) -> String; // 1 "Kill", 2 "Kill (2K)", 3 "Kill (3K)", 4 "Kill (4K)", ≥5 "Kill (Ace)"
  ```
- Rules: own player ⇔ `player.steamid == provider.steamid`; when own, cache `player.team`. Kills: own state, same `map.round`, `map.phase != "warmup"`, `player.state.round_kills` rose → one `Kill` per increment with the new count. A changed `map.round` resets the kill baseline to the post's value. `round.phase` changing to `"over"` → `RoundWin` first if `round.win_team == cached team`, then `RoundEnd`. The first post after `Tracker::default()` only primes baselines (no events).

- [ ] **Step 1: Write failing tests** (fixtures built with a small `post(round, phase, own: bool, team, round_kills, win_team)` helper rather than many files is fine):
  - `first_post_sets_baseline`: first post with `round_kills: 2` → `[]`.
  - `kill_increments`: 0 → 1 → 3 in one round → `[Kill{1}]`, then `[Kill{2}, Kill{3}]`.
  - `spectated_kills_ignored`: own team cached, then posts with a different `player.steamid` and rising `round_kills` → `[]`.
  - `round_win_while_dead`: own post (team "CT"), then spectated post with `round.phase "over"`, `win_team "CT"` → `[RoundWin, RoundEnd]`.
  - `round_loss_only_ends`: `win_team "T"` → `[RoundEnd]`.
  - `new_round_resets_baseline`: round 3 with 2 kills, then round 4 `round_kills: 0`, then 1 → last update `[Kill{1}]`.
  - `warmup_ignored`: `map.phase "warmup"` rising kills → `[]`.
  - `kill_label_values`: the five labels above.
- [ ] **Step 2: Run** `cargo test cs2_gsi::state` — FAIL.
- [ ] **Step 3: Implement** `Tracker::update`, `kill_label`.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(cs2): game state tracker for kills and round results`.

### Task 5: CS2 HTTP listener and capture wiring

**Files:**
- Create: `src-tauri/src/cs2_gsi/server.rs`
- Modify: `src-tauri/src/app/plan.rs` (add `is_cs2` beside `is_rocket_league`)
- Modify: `src-tauri/src/app/capture_ctl.rs` (fields, `set_target:171-185`, `stop:364`, start/stop like `start_rl`/`stop_rl:385-400`)
- Modify: `src-tauri/src/app/mod.rs` (own `cs2_last_post: Arc<AtomicU64>`, pass to `CaptureController::new`, accessor `cs2_receiving(&self) -> bool` = last post within 30 s)

**Interfaces:**
- Consumes: `Tracker`, `kill_label` (Task 4); `EventBus::push`/`signal`, `Trigger` (Task 2); `MarkerKind::{Kill, RoundWin}` (Task 1).
- Produces:
  ```rust
  pub const CS2_GSI_PORT: u16 = 49124;
  pub const MAX_BODY: usize = 1024 * 1024;
  pub enum Parsed { Incomplete, Request { body: std::ops::Range<usize>, consumed: usize }, Bad }
  pub fn parse_request(buf: &[u8]) -> Parsed; // headers end at \r\n\r\n, case-insensitive Content-Length, Bad if > MAX_BODY or missing/invalid
  pub async fn run_server(port: u16, token: String, bus: Arc<EventBus>, cancel: CancellationToken, last_post: Arc<AtomicU64>);
  // plan.rs
  pub fn is_cs2(t: &CaptureTarget, games: &[Game]) -> bool; // name "counter-strike 2"/"cs2" (any case) or a library game of that name with exe cs2.exe
  ```
- Server: one `Tracker` per server; per connection read loop, answer every complete request `HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n`, keep-alive; close on `Bad`. Token mismatch → ignore body. Events: `Kill` → `push(BusEvent{ kind: Kill, label: kill_label(n), trigger: Some(Cs2Kill{round_kills:n}) })`; `RoundWin` → kind `RoundWin`, label "Round win", trigger `Cs2RoundWin`; `RoundEnd` → `bus.signal(Signal{ trigger: Cs2RoundEnd, label: "Round end" })`. Store unix ms of each accepted post in `last_post`. Bind failure → `tracing::warn!` and return.
- Capture: in `set_target`, start the server (token from current settings) when `is_cs2`, stop it on stop/target change — same shape as RL.

- [ ] **Step 1: Write failing tests** in `server.rs`: `parse_full_request`, `parse_split_request` (feeding headers then body: `Incomplete` then `Request`), `parse_two_pipelined` (`consumed` stops at the first), `parse_rejects_oversized` (Content-Length `MAX_BODY + 1` → `Bad`), `parse_bad_header` (no Content-Length → `Bad`); `server_pushes_kill_marker` (tokio test: run on port 0-equivalent — bind helper returning the local addr, POST a priming body then a kill body with the right token via `TcpStream`, assert `bus.between(..)` has one `Kill` event, and a wrong-token post adds nothing). In `plan.rs`: `detects_cs2_by_name_or_exe`.
- [ ] **Step 2: Run** `cargo test cs2_gsi::server` and `cargo test detects_cs2` — FAIL.
- [ ] **Step 3: Implement** (expose `async fn bind(port) -> io::Result<TcpListener>` + `serve(listener, ...)` so the test can use port 0; `run_server` = bind + serve).
- [ ] **Step 4: Run** `cargo test` — PASS.
- [ ] **Step 5: Commit** `feat(cs2): localhost game state listener started while CS2 runs`.

### Task 6: CS2 integration install + Settings section

**Files:**
- Create: `src-tauri/src/cs2_gsi/install.rs`
- Modify: `src-tauri/src/commands.rs` (after the RL block `:462-498`), `src-tauri/src/lib.rs:403` (register)
- Modify: `src/api.ts` (types + `cs2GsiStatus()`, `cs2GsiInstall()`), `src/pages/Settings.tsx` (`SECTIONS` add `["cs2", "Counter-Strike 2"]` after `rocket-league`; `Cs2Section` modelled on `RocketLeagueSection:421`)

**Interfaces:**
- Consumes: `CS2_GSI_PORT` (Task 5), `AppCore::cs2_receiving` (Task 5), `Settings.cs2_gsi_token` (Task 3).
- Produces:
  ```rust
  #[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)] #[serde(rename_all = "snake_case")]
  pub enum Cs2GsiStatus { Installed, Stale, NotInstalled, NotFound }
  #[derive(Serialize)] pub struct Cs2GsiInfo { pub status: Cs2GsiStatus, pub cfg_path: Option<String>, pub receiving: bool, pub note: Option<String> }
  pub fn find_cs2_install(games: &[Game]) -> Option<PathBuf>;           // dir containing game\csgo\cfg
  fn find_cs2_install_in(games: &[Game], steam_roots: &[PathBuf]) -> Option<PathBuf>;
  pub fn steam_library_dirs(vdf_text: &str) -> Vec<PathBuf>;           // every "path" value
  pub fn cfg_path(install: &Path) -> PathBuf;                            // install\game\csgo\cfg\gamestate_integration_clipvault.cfg
  pub fn cfg_text(port: u16, token: &str) -> String;
  pub fn status(install: Option<&Path>, port: u16, token: &str) -> Cs2GsiStatus; // Stale = file exists but != cfg_text
  pub fn install(install: &Path, port: u16, token: &str) -> anyhow::Result<PathBuf>;
  // commands
  #[tauri::command] pub async fn cs2_gsi_status(core) -> Result<Cs2GsiInfo, String>;
  #[tauri::command] pub async fn cs2_gsi_install(core) -> Result<Cs2GsiInfo, String>; // generates token (uuid v4 simple) if empty and saves settings; note "Restart CS2 for the change to take effect."
  ```
- Search order: library game paths' ancestors with `game\csgo\cfg`; then each Steam library from `<Steam>\steamapps\libraryfolders.vdf` (Steam root default `C:\Program Files (x86)\Steam`) joined with `steamapps\common\Counter-Strike Global Offensive`.
- `cfg_text` exact content:
  ```
  "ClipVault"
  {
   "uri" "http://127.0.0.1:{port}"
   "timeout" "5.0"
   "buffer" "0.1"
   "throttle" "0.1"
   "heartbeat" "10.0"
   "auth" { "token" "{token}" }
   "data"
   {
    "provider" "1"
    "map" "1"
    "round" "1"
    "player_id" "1"
    "player_state" "1"
   }
  }
  ```
- UI: rows "Game State Integration" (Installed / Needs update / Not installed / CS2 not found) and "Listener" (Receiving data from CS2 / Waiting for CS2); button "Install integration" (label "Update integration" when stale) opens a confirm dialog showing `cfg_path`; afterwards show `note`.

- [ ] **Step 1: Write failing tests** in `install.rs`: `steam_library_dirs_parses_vdf` (two libraries, escaped backslashes `"D:\\\\SteamLibrary"` → `D:\SteamLibrary`); `finds_install_from_steam_library` (tempdir with the folder layout); `status_cycle` (NotFound for `None` → NotInstalled → after `install` Installed → token changed Stale); `cfg_text_contains_uri_and_token`.
- [ ] **Step 2: Run** `cargo test cs2_gsi::install` — FAIL.
- [ ] **Step 3: Implement** Rust, commands, registration, TS API, `Cs2Section`.
- [ ] **Step 4: Run** `cargo test` and `npx tsc --noEmit && npx vitest run` — PASS.
- [ ] **Step 5: Commit** `feat(cs2): install the Game State Integration from Settings`.

### Task 7: Auto-save scheduler (pure)

**Files:**
- Create: `src-tauri/src/autosave.rs`; Modify: `src-tauri/src/lib.rs` (`mod autosave;`)

**Interfaces:**
- Consumes: `Signal`, `Trigger` (Task 2); `AutoSave` (Task 3).
- Produces:
  ```rust
  pub const PRE_ROLL: Duration = Duration::from_secs(10);
  #[derive(Debug, Clone, PartialEq)] pub struct SaveRequest { pub from: SystemTime, pub to: SystemTime, pub label: String }
  #[derive(Default)] pub struct Scheduler { /* pending, last_saved, round_first_kill */ }
  pub fn matches(t: Trigger, rules: &AutoSave) -> bool;
  impl Scheduler {
      pub fn on_signal(&mut self, s: &Signal, rules: &AutoSave);
      pub fn poll(&mut self, now: SystemTime, rules: &AutoSave, save_length: Duration, max: Duration) -> Option<SaveRequest>;
      pub fn on_manual_save(&mut self, from: SystemTime, to: SystemTime);
      pub fn on_game_end(&mut self, now: SystemTime, save_length: Duration, max: Duration) -> Option<SaveRequest>;
      pub fn is_pending(&self) -> bool;
  }
  ```
- Behaviour (spec "Auto-save scheduler" + "Hold till round end"):
  - `matches`: `Cs2Kill{n}` ⇔ `cs2_kill || (cs2_multikill && n >= cs2_multikill_min)`; `Cs2RoundWin` ⇔ `cs2_round_win`; `RlGoal`/`Laugh`/`Manual` ⇔ their flag; `Cs2RoundEnd` never. `rules.enabled == false` ⇒ `on_signal` does nothing.
  - Every `Cs2Kill` records `round_first_kill` if unset; `Cs2RoundEnd` clears it.
  - Signal with `at` inside `last_saved` ⇒ ignored.
  - No pending + matching ⇒ pending `{ first: round_first_kill.unwrap_or(at) for Cs2Kill else at, deadline: at + wait_s, held: trigger is Cs2Kill, label }`.
  - Pending + (matching or any `Cs2Kill`) ⇒ `deadline = at + wait_s`; a `Cs2Kill` sets `held = true`.
  - Pending + `Cs2RoundEnd` ⇒ `held = false`, `deadline = at + wait_s`.
  - `poll` fires when (`!held && now >= deadline`) or `now - (first - PRE_ROLL) >= max`. Window: `to = min(now, deadline)` (for the cap case `to = now`); `from = min(to - save_length, first - PRE_ROLL)`, then `from = max(from, to - max)`. Firing sets `last_saved = (from, to)`, clears pending.
  - `on_manual_save` sets `last_saved` and drops pending if `from <= first <= to`.
  - `on_game_end` fires pending with `to = now` (same window rule), else `None`.

- [ ] **Step 1: Write failing tests** (times as `T0 + secs`; rules helper; `save_length 60 s`, `max 120 s`, `wait_s 8`):
  - `disabled_does_nothing`.
  - `single_goal_fires_after_wait`: RlGoal at 100 → `poll(107)` None, `poll(108)` = `{from: 48, to: 108}`.
  - `burst_extends_deadline`: goals at 100, 105 → fires at 113.
  - `kill_below_threshold_does_not_start` (multikill min 3, kill n=1, n=2 → not pending).
  - `multikill_held_until_round_end`: kills n=1@0, n=2@10, n=3@20, n=4@30 (`cs2_multikill`), `poll(60)` None; RoundEnd@70 → `poll(78)` fires.
  - `multikill_clip_starts_at_rounds_first_kill`: same as above → `from = min(78-60, 0-10) = -10`, i.e. `T0 - 10 s`.
  - `held_burst_capped_at_max`: kills from 0, no round end, `poll(110)` fires with `to=110`, `to - from == 120 s`.
  - `round_win_merges_into_held_kills` (RoundWin@69 then RoundEnd@70 → one request).
  - `signals_inside_last_saved_range_ignored`: after a fire `{48..108}`, goal at 104 → not pending; goal at 109 → pending.
  - `manual_save_drops_covered_pending` and `manual_save_keeps_uncovered_pending`.
  - `game_end_fires_pending_now`.
- [ ] **Step 2: Run** `cargo test autosave` — FAIL.
- [ ] **Step 3: Implement**.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(autosave): scheduler merging event bursts into one save window`.

### Task 8: Save a range and run auto-save in the app

**Files:**
- Modify: `src-tauri/src/save.rs` (`save:161`, `run:202`)
- Modify: `src-tauri/src/app/mod.rs` (scheduler field, `save_and_notify:383`, new `auto_save`, spawn loop at `:255-259`)
- Modify: `src-tauri/src/app/control.rs` (new `autosave_loop`)
- Modify: `src-tauri/src/notify.rs` (new `auto_saved`)

**Interfaces:**
- Consumes: `Scheduler`, `SaveRequest`, `PRE_ROLL` (Task 7); `EventBus::subscribe` (Task 2); `Settings.auto_save` (Task 3).
- Produces:
  ```rust
  // save.rs — `save(t_press, game)` becomes `save_range(t_press - save_length, t_press, game)`; `run` takes `from`.
  pub async fn save_range(&self, from: SystemTime, to: SystemTime, game: &str) -> SaveOutcome;
  // notify.rs
  pub fn auto_saved(ui: &dyn Ui, clip: &Clip, label: &str, gap: bool, short: bool); // toast "Auto-saved: {label} ({n} s, {game})", banner title "Auto-saved"
  // app/mod.rs
  autosave: Mutex<Scheduler>
  pub async fn auto_save(&self, req: SaveRequest) -> SaveOutcome; // save_range, then add tag "auto" (db::clips::get + update_meta keeping title/description), compress enqueue like save_as, auto_saved toast; NotRecording ⇒ log only, no toast
  ```
- `save_and_notify` calls `autosave.on_manual_save(t_press - save_length, t_press)` before saving.
- `autosave_loop(core, rx)`: `select!` on `rx.recv()` (lagged ⇒ warn, continue) and a 500 ms tick. On a signal: only if `core.target()` is `CaptureTarget::Game { .. }`, call `on_signal(s, &settings.auto_save)`. On a tick: if target is not a game and a pending exists ⇒ `on_game_end`; else `poll(now, ..)`. Lengths: `effective_save_length_s`, `max_save_length_s`. A request ⇒ `core.auto_save(req).await` (not holding the scheduler lock across the await).

- [ ] **Step 1: Write failing tests**: in `save.rs`, `save_range_uses_given_start` (reuse the existing segment test fixtures around `:700-770`: segments covering 0–100 s, `save_range(T0+20, T0+50)` ⇒ saved clip ~30 s, markers between 20 and 50 only); existing `save` tests must still pass unchanged. In `app/mod.rs` tests (AppCore runs headless there): `auto_save_tags_clip_auto` (record footage as existing tests do, call `core.auto_save(req)`, clip in DB has tag `"auto"`, UI mock got a toast starting "Auto-saved").
- [ ] **Step 2: Run** `cargo test save_range_uses_given_start auto_save_tags_clip_auto` — FAIL.
- [ ] **Step 3: Implement**.
- [ ] **Step 4: Run** full `cargo test` and `cargo clippy --all-targets -- -D warnings` — PASS.
- [ ] **Step 5: Commit** `feat(autosave): save clips automatically on configured events`.

### Task 9: Auto-save Settings section

**Files:**
- Modify: `src/pages/Settings.tsx` (`SECTIONS` add `["auto-save", "Auto-save"]` after `cs2`; `AutoSaveSection`)
- Create: `src/lib/autoSave.ts` + `src/lib/autoSave.test.ts`

**Interfaces:**
- Consumes: TS `AutoSave` (Task 3).
- Produces: `export function enableAutoSave(a: AutoSave): AutoSave` — sets `enabled: true`; if every trigger flag is false, also sets `cs2_multikill`, `cs2_round_win`, `rl_goal` true. `export function clampAutoSave(a: AutoSave): AutoSave` — same ranges as Rust.
- Layout (spec mock): master checkbox "Save clips automatically on events"; rows Counter-Strike 2 (every kill · multi-kill of [n] or more in a round · round win), Rocket League (goal), Other (laugh · manual marker (hotkey)); number "Wait after the last event [n] s"; hints "Auto-saved clips get the tag \"auto\"." and "Only while a game is being recorded." Rows disabled while the master switch is off. Edits go through the page's existing draft/save flow.

- [ ] **Step 1: Write failing tests** in `autoSave.test.ts`: `enableAutoSave` pre-checks the three on a default object; keeps user choices when any flag already set; `clampAutoSave` bounds.
- [ ] **Step 2: Run** `npx vitest run src/lib/autoSave.test.ts` — FAIL.
- [ ] **Step 3: Implement** helpers and `AutoSaveSection`.
- [ ] **Step 4: Run** `npx tsc --noEmit && npx vitest run` — PASS.
- [ ] **Step 5: Manual check** (`npm run tauri dev`): section renders, toggling persists across reopen. Add a CS2 + auto-save block to `docs/VERIFY.md` (install integration, restart CS2, get a 3K, one clip tagged auto with kill markers).
- [ ] **Step 6: Commit** `feat(settings): auto-save section`.
