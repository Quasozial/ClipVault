# Rocket League assists, saves, epic saves and demos — design (short)

Date: 2026-11-30 · Status: draft for approval

## Intent

Auto-save and markers for Rocket League cover only goals today, and the goal
trigger fires on every goal, including the opponents'. The user wants clips
of **their own** goals, assists, saves, epic saves and demos. Spectating does
not matter.

## Source (official Stats API docs)

- `StatfeedEvent`: `Data.EventName` (asset name, documented examples
  `"Demolish"`, `"Save"`), `Data.MainTarget` = the player who earned the stat
  (`Name`, `Shortcut`, `TeamNum`), `Data.SecondaryTarget` = the other player
  (for a demo, the victim).
- `UpdateState`: `Data.Game.Target` (`Name`, `Shortcut`, `TeamNum`) = the
  player the client is viewing, with `Data.Game.bHasTarget`. While playing,
  that is the user.
- `GoalScored`: `Data.Scorer`, optional `Data.Assister`.

## Design

- **Who "you" are** *(my call)*: the last `Game.Target` seen while
  `bHasTarget` is true. An event is yours when its player matches it on
  `Name`, `Shortcut` and `TeamNum`. Until a target has been seen, nothing
  counts as yours.
- **Statfeed events handled**, compared case-insensitively:
  - `Assist` → marker kind `assist`, label "Assist".
  - `Save` → marker kind `save`, label "Save".
  - `EpicSave` → marker kind `save`, label "Epic save".
  - `Demolish` → marker kind `demo`, label "Demo – <victim>".

  They are handled only when `MainTarget` is you. `Goal` statfeed events are
  ignored, since `GoalScored` already covers goals. Every other `EventName` is
  logged once per name, so the real spellings can be checked in a match
  (`Assist` and `EpicSave` are inferred, not documented).
- **Goals** *(my call)*: every goal keeps its marker as today (context in the
  clip), but only your own goals carry the auto-save trigger.
- **Triggers**: `RlGoal` (now own goals only), plus new `RlAssist`, `RlSave`,
  `RlEpicSave` and `RlDemo`.
- **Settings `AutoSave`**: new `rl_assist`, `rl_save`, `rl_epic_save` and
  `rl_demo` booleans (serde default false). `rl_save` covers normal saves only;
  `rl_epic_save` covers epic saves only.
- **Settings UI**, Rocket League row: Goal · Assist · Save · Epic save · Demo.
  The hint changes to "Only your own plays."
- **Frontend markers**: kinds `assist`, `save` and `demo` get names, icons and
  colours, and become optional library filters (like `kill`).
- **Tests**: the pure parser/tracker runs on JSON samples taken from the
  official examples: target tracking, an own vs. someone else's save, a demo
  victim label, an opponent's goal giving a marker without a trigger, and
  unknown names ignored.

## Non-goals

Team-mates' or opponents' plays, spectator mode, other statfeed stats (shots,
aerial goals, hat tricks, …).

## Left to the builder

Icon shapes and colours, the log wording.
