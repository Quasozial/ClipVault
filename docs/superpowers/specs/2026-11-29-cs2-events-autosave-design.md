# CS2 game events and auto-save on events — design

Date: 2026-11-29 · Status: draft for approval

## Intent

Clips should save themselves when something worth keeping happens, so a
highlight is not lost because the save hotkey was not pressed in time. CS2 is
the new event source (kills, multi-kills, round wins); the existing sources
(Rocket League goals, laugh detection, manual marker) can trigger auto-save too.
Which events trigger a save is configured in Settings.

## Goals

- CS2 events become markers on clips, like RL goals today.
- Auto-save: a master switch plus a checkbox per event type, configured in a new
  Settings section. Off by default.
- A burst of events produces one clip, not several; CS2 kills in one round
  always end up in one clip (held until round end).
- One-click setup of CS2's Game State Integration from Settings, like the RL
  Stats API button.

## Non-goals

- Rule builder ("N events within T s"), per-game profiles, hand-edited config.
- Other games' event APIs (Dota 2, LoL) — the design leaves room, not built now.
- S3 share links — separate design, done after this.
- Bomb plant/defuse triggers (GSI does not say who planted), deaths, MVPs.

## Anti-goals (failure even if it "works")

- Duplicate clips of the same moment (auto-save + hotkey, or one clip per kill).
- Events from spectated players counted as the user's own kills.
- A CS2 listener reachable from outside the machine, or accepting posts without
  the auth token.
- Auto-save silently filling the disk with no way to tell auto clips apart.

## Constraints

- CS2 GSI pushes JSON via HTTP POST to a URI listed in
  `<CS2 install>\game\csgo\cfg\gamestate_integration_clipvault.cfg`; CS2 reads
  it at start, so a running CS2 must be restarted after install.
- GSI sends state, not events: kills come from diffing `player.state.round_kills`.
- `player` describes the spectated player when dead: only count state where
  `player.steamid == provider.steamid`.
- A save ends at its request time (`SaveService::save(t_press, …)` saves
  `[t_press - save_length, t_press]`), so an auto-save must wait after the event
  and needs a way to request an earlier start.
- No new HTTP-server crate unless hand-rolling turns out unreasonable: the
  project keeps dependencies lean (tokio `net` is already in).
- Settings must deserialize old `settings.json` files (serde defaults).

## Approaches considered

- **A. Checklist per event type (chosen).** Master switch, checkbox per event,
  optional number (multi-kill threshold), one "wait after last event" value.
  Covers the real cases with little UI; new games add rows.
- B. Rule builder — flexible, but a list editor and validation for combinations
  nobody asked for.
- C. Hand-edited JSON — no UI, out of step with the rest of the app.

The user picked A.

## Design

### Settings UI

New section "Auto-save" (nav entry after Rocket League), and a new "Counter-Strike 2"
section modelled on `RocketLeagueSection`.

```
Auto-save
[x] Save clips automatically on events
    Counter-Strike 2  [ ] every kill   [x] multi-kill of [3] or more in a round   [x] round win
    Rocket League     [x] goal
    Other             [ ] laugh        [ ] manual marker (hotkey)
    Wait after the last event [8] s
    Auto-saved clips get the tag "auto".
```

```
Counter-Strike 2
Game State Integration   Installed / Not installed / CS2 not found
Listener                 Receiving data from CS2 / Waiting for CS2
[Install integration]  (confirm dialog shows the file path; note: restart CS2)
```

### Settings model

`Settings.auto_save: AutoSave` with `#[serde(default)]`:

```
AutoSave { enabled: bool, wait_s: u32 (default 8, 2..=30),
           cs2_kill: bool, cs2_multikill: bool, cs2_multikill_min: u8 (default 3, 2..=5),
           cs2_round_win: bool, rl_goal: bool, laugh: bool, manual: bool }
```

Defaults: `enabled = false`; when enabled first, `cs2_multikill`, `cs2_round_win`,
`rl_goal` pre-checked. `Settings.cs2_gsi_token: String` — random, generated on
first install, written into the cfg.

### Events

- New `MarkerKind`s: `Kill`, `RoundWin` (`as_str`/`parse` "kill", "round_win";
  frontend `MarkerKind`, `MARKER_NAMES`, `MarkerIcon`, `.mk-*` colours).
- `BusEvent` gains `trigger: Option<Trigger>` describing what auto-save matches
  on, so matching never parses labels:
  `Trigger::{Cs2Kill { round_kills: u8 }, Cs2RoundWin, RlGoal, Laugh, Manual}`.
  Existing sources set theirs (RL goal, laugh, manual marker).
- CS2 labels: "Kill", "Kill (3K)" … "Kill (Ace)", "Round win".

### CS2 listener (`cs2_gsi.rs`)

- Started/stopped by `capture_ctl` when the active game is CS2 (name
  "Counter-Strike 2" or exe `cs2.exe`, same pattern as RL in `plan.rs`).
- Binds `127.0.0.1:<fixed port>` (builder picks an unused-looking constant,
  e.g. 49124); minimal HTTP/1.1 on tokio: read headers, `Content-Length` body
  (cap e.g. 1 MiB), reply `200 OK`, keep-alive. Reject body whose `auth.token`
  ≠ settings token.
- State tracker (pure, unit-tested on recorded JSON fixtures): keeps last
  `(map.round, round_kills, round.phase)` for the local player; emits
  `Cs2Kill { round_kills }` per increment within the same round, `Cs2RoundWin`
  when `round.phase` becomes `over` and `round.win_team == player.team`.
  Ignores state where steamids differ (for kills), warmup, and round resets.
  *(my call)* Round win is team-level: the tracker caches the user's team from
  their last own-player state, so a win counts while dead/spectating.
- Exposes `connected`/"last post within 30 s" for the Settings status.

### Install (`commands.rs`)

- Locate CS2: games list path, else Steam `libraryfolders.vdf` →
  `steamapps\common\Counter-Strike Global Offensive`.
- Write the cfg (uri `http://127.0.0.1:<port>`, timeout/buffer/throttle/heartbeat
  values, `auth.token`, data: provider, map, round, player_id, player_state,
  player_match_stats). Status: installed / installed-but-stale-token-or-port /
  not installed / not found.

### Auto-save scheduler (`autosave.rs`)

- `EventBus` gets a subscription (tokio `broadcast` fed by `push`).
- Pure state machine: `on_event(ev, now)`, `poll(now) -> Option<SaveRequest>`.
  A matching event starts a pending save `{first_event, deadline = at + wait}`;
  later matching events move `deadline`. Pending fires at `deadline`, or early
  when `deadline - first_event` would push the clip past `max_save_length`.
- Clip window: `to = deadline`, `from = min(to - save_length, first_event - 10 s)`,
  clamped to `max_save_length`.
- Multi-kill: `Cs2Kill { round_kills }` matches if `cs2_kill`, or if
  `cs2_multikill && round_kills >= cs2_multikill_min`. Kills below the threshold
  in a pending burst still extend it.
- **Hold till round end (user's decision).** Once a pending save contains a CS2
  kill, it does not fire on the `wait_s` timer; it stays open until the round
  ends, then fires at `round_end + wait_s` (so a round win right at the end
  merges in). Still fires early at the `max_save_length` cap or when the game
  ends. A 4K/ace spread over a round is one clip.
- The CS2 listener sends the scheduler a round-end signal (phase becomes `over`,
  win or loss). It is not a marker; how it reaches the scheduler (a bus event
  with no marker, or a separate channel) is the builder's call.
- `SaveService` gets `save_range(from, to, game)` (or `save` with an optional
  start) — the hotkey path stays unchanged.
- Hotkey save while pending: if its window covers `first_event`, drop pending;
  otherwise keep it. *(my call)* The scheduler remembers the last saved range
  (auto or hotkey); events inside it never start a pending save. A hotkey press
  always saves normally, even right after an auto-save.
- *(my call)* Auto-save runs only while a game is being captured, not during
  desktop capture, so laugh/manual triggers cannot fill the disk from desktop use.
- Game ends while pending: fire now (save already handles idle capture with
  footage in the buffer).
- Result: clip tagged "auto", toast "Auto-saved: <first trigger label>".

## Left to the builder

- Exact port constant, GSI cfg throttle values, HTTP parsing details.
- Icon shapes for kill / round win markers.
- Whether `broadcast` or a callback feeds the scheduler.
- Toast wording.
