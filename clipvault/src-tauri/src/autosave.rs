//! Auto-save: decides when configured events save a clip, and which window.
//! Pure (times come in as arguments); `app::control::autosave_loop` drives it.
//!
//! A matching event starts a pending save that fires `wait_s` after the last
//! event; later events push that back. Once a CS2 kill is in it, the pending
//! save is held until the round ends. The window starts at the earliest of
//! "save length before the end" and "10 s before the first event", and never
//! exceeds the maximum save length.

use crate::events::{Signal, Trigger};
use crate::settings::AutoSave;
use std::time::{Duration, SystemTime};

/// Footage kept before the first event of a burst.
pub const PRE_ROLL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub struct SaveRequest {
    pub from: SystemTime,
    pub to: SystemTime,
    /// Label of the event that started it.
    pub label: String,
}

#[derive(Debug, Clone)]
struct Pending {
    first: SystemTime,
    deadline: SystemTime,
    /// Holds until the CS2 round ends.
    held: bool,
    label: String,
}

#[derive(Debug, Default)]
pub struct Scheduler {
    pending: Option<Pending>,
    /// The last clip saved (auto or hotkey): events inside it start nothing.
    last_saved: Option<(SystemTime, SystemTime)>,
    /// First CS2 kill of the current round.
    round_first_kill: Option<SystemTime>,
}

/// Whether `t` starts an auto-save under `rules` (ignores `enabled`).
pub fn matches(t: Trigger, rules: &AutoSave) -> bool {
    match t {
        Trigger::Cs2Kill { round_kills } => {
            rules.cs2_kill || (rules.cs2_multikill && round_kills >= rules.cs2_multikill_min)
        }
        Trigger::Cs2RoundWin => rules.cs2_round_win,
        Trigger::Cs2RoundEnd => false,
        Trigger::RlGoal => rules.rl_goal,
        Trigger::RlAssist => rules.rl_assist,
        Trigger::RlSave => rules.rl_save,
        Trigger::RlEpicSave => rules.rl_epic_save,
        Trigger::RlDemo => rules.rl_demo,
        Trigger::Laugh => rules.laugh,
        Trigger::Manual => rules.manual,
    }
}

fn window(first: SystemTime, to: SystemTime, save_length: Duration, max: Duration) -> (SystemTime, SystemTime) {
    let by_length = to.checked_sub(save_length).unwrap_or(SystemTime::UNIX_EPOCH);
    let by_first = first.checked_sub(PRE_ROLL).unwrap_or(SystemTime::UNIX_EPOCH);
    let floor = to.checked_sub(max).unwrap_or(SystemTime::UNIX_EPOCH);
    (by_length.min(by_first).max(floor), to)
}

impl Scheduler {
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Drops a pending save (auto-save was switched off).
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    fn in_last_saved(&self, t: SystemTime) -> bool {
        self.last_saved.is_some_and(|(from, to)| from <= t && t <= to)
    }

    pub fn on_signal(&mut self, s: &Signal, rules: &AutoSave) {
        let rules = rules.clamped();
        if !rules.enabled {
            return;
        }
        let wait = Duration::from_secs(rules.wait_s as u64);
        let is_kill = matches!(s.trigger, Trigger::Cs2Kill { .. });
        if s.trigger == Trigger::Cs2RoundEnd {
            self.round_first_kill = None;
            if let Some(p) = &mut self.pending {
                p.held = false;
                p.deadline = p.deadline.max(s.at + wait);
            }
            return;
        }
        if is_kill && self.round_first_kill.is_none() {
            self.round_first_kill = Some(s.at);
        }
        if self.in_last_saved(s.at) {
            return;
        }
        match &mut self.pending {
            Some(p) => {
                if is_kill || matches(s.trigger, &rules) {
                    p.deadline = p.deadline.max(s.at + wait);
                    p.held |= is_kill;
                }
            }
            None if matches(s.trigger, &rules) => {
                let first = match self.round_first_kill {
                    Some(k) if is_kill && !self.in_last_saved(k) => k.min(s.at),
                    _ => s.at,
                };
                self.pending = Some(Pending { first, deadline: s.at + wait, held: is_kill, label: s.label.clone() });
            }
            None => {}
        }
    }

    fn fire(&mut self, to: SystemTime, save_length: Duration, max: Duration) -> Option<SaveRequest> {
        let p = self.pending.take()?;
        let (from, to) = window(p.first, to, save_length, max);
        self.last_saved = Some((from, to));
        Some(SaveRequest { from, to, label: p.label })
    }

    /// The save to start now, if one is due.
    pub fn poll(&mut self, now: SystemTime, save_length: Duration, max: Duration) -> Option<SaveRequest> {
        let p = self.pending.as_ref()?;
        let start = p.first.checked_sub(PRE_ROLL).unwrap_or(SystemTime::UNIX_EPOCH);
        let capped = now.duration_since(start).is_ok_and(|d| d >= max);
        let due = !p.held && now >= p.deadline;
        if due {
            let to = p.deadline.min(now);
            self.fire(to, save_length, max)
        } else if capped {
            self.fire(now, save_length, max)
        } else {
            None
        }
    }

    /// A hotkey save of `[from, to]`: events inside it start nothing, and a
    /// pending save whose first event it covers is dropped.
    pub fn on_manual_save(&mut self, from: SystemTime, to: SystemTime) {
        self.last_saved = Some((from, to));
        if self.pending.as_ref().is_some_and(|p| from <= p.first && p.first <= to) {
            self.pending = None;
        }
    }

    /// Capture of the game stopped: a pending save fires now (its footage is
    /// still in the buffer).
    pub fn on_game_end(&mut self, now: SystemTime, save_length: Duration, max: Duration) -> Option<SaveRequest> {
        self.round_first_kill = None;
        self.fire(now, save_length, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_000_000;
    fn at(s: i64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs((T0 as i64 + s) as u64)
    }
    const SL: Duration = Duration::from_secs(60);
    const MAX: Duration = Duration::from_secs(120);

    fn rules() -> AutoSave {
        AutoSave { enabled: true, wait_s: 8, cs2_multikill: true, cs2_multikill_min: 3, cs2_round_win: true, rl_goal: true, ..Default::default() }
    }
    fn sig(s: i64, trigger: Trigger) -> Signal {
        Signal { at: at(s), trigger, label: format!("{trigger:?}") }
    }
    fn goal(s: i64) -> Signal {
        sig(s, Trigger::RlGoal)
    }
    fn kill(s: i64, n: u8) -> Signal {
        sig(s, Trigger::Cs2Kill { round_kills: n })
    }
    fn req(from: i64, to: i64, label: &str) -> Option<SaveRequest> {
        Some(SaveRequest { from: at(from), to: at(to), label: label.into() })
    }

    #[test]
    fn matches_rl_triggers() {
        let none = AutoSave { enabled: true, ..Default::default() };
        let cases = [
            (Trigger::RlAssist, AutoSave { rl_assist: true, ..none.clone() }),
            (Trigger::RlSave, AutoSave { rl_save: true, ..none.clone() }),
            (Trigger::RlEpicSave, AutoSave { rl_epic_save: true, ..none.clone() }),
            (Trigger::RlDemo, AutoSave { rl_demo: true, ..none.clone() }),
        ];
        for (t, on) in &cases {
            assert!(matches(*t, on), "{t:?} with its flag");
            assert!(!matches(*t, &none), "{t:?} without its flag");
        }
        assert!(!matches(Trigger::RlSave, &AutoSave { rl_epic_save: true, ..none.clone() }));
        assert!(!matches(Trigger::RlEpicSave, &AutoSave { rl_save: true, ..none }));
    }

    #[test]
    fn matches_follows_rules() {
        let r = rules();
        assert!(!matches(Trigger::Cs2Kill { round_kills: 2 }, &r));
        assert!(matches(Trigger::Cs2Kill { round_kills: 3 }, &r));
        assert!(matches(Trigger::Cs2Kill { round_kills: 1 }, &AutoSave { cs2_kill: true, ..r.clone() }));
        assert!(matches(Trigger::Cs2RoundWin, &r));
        assert!(matches(Trigger::RlGoal, &r));
        assert!(!matches(Trigger::Laugh, &r));
        assert!(!matches(Trigger::Manual, &r));
        assert!(!matches(Trigger::Cs2RoundEnd, &AutoSave { cs2_kill: true, laugh: true, manual: true, ..r }));
    }

    #[test]
    fn disabled_does_nothing() {
        let mut s = Scheduler::default();
        let r = AutoSave { enabled: false, ..rules() };
        s.on_signal(&goal(100), &r);
        assert!(!s.is_pending());
        assert_eq!(s.poll(at(200), SL, MAX), None);
    }

    #[test]
    fn single_goal_fires_after_wait() {
        let mut s = Scheduler::default();
        s.on_signal(&goal(100), &rules());
        assert!(s.is_pending());
        assert_eq!(s.poll(at(107), SL, MAX), None);
        assert_eq!(s.poll(at(108), SL, MAX), req(48, 108, "RlGoal"));
        assert!(!s.is_pending());
        assert_eq!(s.poll(at(200), SL, MAX), None, "fires once");
    }

    #[test]
    fn late_poll_still_ends_at_deadline() {
        let mut s = Scheduler::default();
        s.on_signal(&goal(100), &rules());
        assert_eq!(s.poll(at(111), SL, MAX), req(48, 108, "RlGoal"));
    }

    #[test]
    fn burst_extends_deadline() {
        let mut s = Scheduler::default();
        s.on_signal(&goal(100), &rules());
        s.on_signal(&goal(105), &rules());
        assert_eq!(s.poll(at(112), SL, MAX), None);
        assert_eq!(s.poll(at(113), SL, MAX), req(53, 113, "RlGoal"));
    }

    #[test]
    fn kill_below_threshold_does_not_start() {
        let mut s = Scheduler::default();
        s.on_signal(&kill(0, 1), &rules());
        s.on_signal(&kill(5, 2), &rules());
        assert!(!s.is_pending());
    }

    fn four_kills(s: &mut Scheduler) {
        for (t, n) in [(0, 1), (10, 2), (20, 3), (30, 4)] {
            s.on_signal(&kill(t, n), &rules());
        }
    }

    #[test]
    fn multikill_held_until_round_end() {
        let mut s = Scheduler::default();
        four_kills(&mut s);
        assert!(s.is_pending());
        assert_eq!(s.poll(at(60), SL, MAX), None, "held: the timer does not fire");
        s.on_signal(&sig(70, Trigger::Cs2RoundEnd), &rules());
        assert_eq!(s.poll(at(77), SL, MAX), None);
        assert!(s.poll(at(78), SL, MAX).is_some());
    }

    #[test]
    fn multikill_clip_starts_at_rounds_first_kill() {
        let mut s = Scheduler::default();
        four_kills(&mut s);
        s.on_signal(&sig(70, Trigger::Cs2RoundEnd), &rules());
        let r = s.poll(at(78), SL, MAX).unwrap();
        assert_eq!((r.from, r.to), (at(-10), at(78)), "first kill at 0 minus 10 s pre-roll");
        assert_eq!(r.label, "Cs2Kill { round_kills: 3 }", "named after the trigger that started it");
    }

    #[test]
    fn held_burst_capped_at_max() {
        let mut s = Scheduler::default();
        four_kills(&mut s);
        assert_eq!(s.poll(at(109), SL, MAX), None);
        let r = s.poll(at(110), SL, MAX).unwrap();
        assert_eq!(r.to, at(110));
        assert_eq!(r.to.duration_since(r.from).unwrap(), MAX);
    }

    #[test]
    fn round_win_merges_into_held_kills() {
        let mut s = Scheduler::default();
        four_kills(&mut s);
        s.on_signal(&sig(69, Trigger::Cs2RoundWin), &rules());
        s.on_signal(&sig(70, Trigger::Cs2RoundEnd), &rules());
        assert!(s.poll(at(78), SL, MAX).is_some());
        assert!(!s.is_pending());
        assert_eq!(s.poll(at(100), SL, MAX), None);
    }

    #[test]
    fn round_end_resets_first_kill() {
        let mut s = Scheduler::default();
        s.on_signal(&kill(0, 1), &rules());
        s.on_signal(&sig(50, Trigger::Cs2RoundEnd), &rules());
        for (t, n) in [(100, 1), (105, 2), (110, 3)] {
            s.on_signal(&kill(t, n), &rules());
        }
        s.on_signal(&sig(150, Trigger::Cs2RoundEnd), &rules());
        let r = s.poll(at(158), SL, MAX).unwrap();
        assert_eq!(r.from, at(90), "new round's first kill (100) minus pre-roll");
    }

    #[test]
    fn signals_inside_last_saved_range_ignored() {
        let mut s = Scheduler::default();
        s.on_signal(&goal(100), &rules());
        assert!(s.poll(at(108), SL, MAX).is_some());
        s.on_signal(&goal(104), &rules());
        assert!(!s.is_pending(), "already in the saved clip");
        s.on_signal(&goal(109), &rules());
        assert!(s.is_pending());
    }

    #[test]
    fn manual_save_drops_covered_pending() {
        let mut s = Scheduler::default();
        s.on_signal(&goal(100), &rules());
        s.on_manual_save(at(45), at(105));
        assert!(!s.is_pending());
        s.on_signal(&goal(103), &rules());
        assert!(!s.is_pending(), "inside the hotkey clip");
    }

    #[test]
    fn manual_save_keeps_uncovered_pending() {
        let mut s = Scheduler::default();
        s.on_signal(&goal(100), &rules());
        s.on_manual_save(at(10), at(70));
        assert!(s.is_pending());
        assert_eq!(s.poll(at(108), SL, MAX), req(48, 108, "RlGoal"));
    }

    #[test]
    fn game_end_fires_pending_now() {
        let mut s = Scheduler::default();
        assert_eq!(s.on_game_end(at(50), SL, MAX), None);
        four_kills(&mut s);
        let r = s.on_game_end(at(40), SL, MAX).unwrap();
        assert_eq!((r.from, r.to), (at(-20), at(40)));
        assert!(!s.is_pending());
    }

    #[test]
    fn rules_are_clamped() {
        let mut s = Scheduler::default();
        let r = AutoSave { wait_s: 0, ..rules() };
        s.on_signal(&goal(100), &r);
        assert_eq!(s.poll(at(101), SL, MAX), None, "wait at least 2 s");
        assert!(s.poll(at(102), SL, MAX).is_some());
    }
}
