//! Turns CS2 game-state posts into events. GSI sends state, not events: kills
//! come from `player.state.round_kills` rising, round results from
//! `round.phase` turning `over`.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cs2Event {
    /// The user's own kill; `round_kills` is their count this round after it.
    Kill { round_kills: u8 },
    /// The round ended in a win for the user's team (also while dead/spectating).
    RoundWin,
    /// The round ended (win or loss).
    RoundEnd,
}

/// State carried between posts. Kills are only counted against a baseline
/// seen in-game, and round results only for a round seen live, so joining
/// mid-round (or starting while spectating) reports nothing already past.
#[derive(Debug, Default)]
pub struct Tracker {
    /// The user's team, from their last own-player state.
    team: Option<String>,
    /// The user's `round_kills` as last seen in-game; `None`: no baseline.
    kills: Option<u8>,
    /// Last `round.phase` seen in-game; `None`: not watching a round.
    round_phase: Option<String>,
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(v, |v, k| v.get(k))?.as_str()
}

impl Tracker {
    pub fn update(&mut self, v: &Value) -> Vec<Cs2Event> {
        let Some(player) = v.get("player").filter(|p| p.is_object()) else { return Vec::new() };
        let own = match (str_at(v, &["provider", "steamid"]), player.get("steamid").and_then(Value::as_str)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        let warmup = str_at(v, &["map", "phase"]) == Some("warmup");
        let round_kills = player
            .get("state")
            .and_then(|s| s.get("round_kills"))
            .and_then(Value::as_u64)
            .map(|k| k.min(u8::MAX as u64) as u8);
        let phase = str_at(v, &["round", "phase"]).map(str::to_owned);

        // Menu / loading screen: no map. Forget everything round-related.
        if v.get("map").is_none() {
            self.kills = None;
            self.round_phase = None;
            return Vec::new();
        }

        let mut out = Vec::new();
        if own {
            if let Some(team) = player.get("team").and_then(Value::as_str) {
                self.team = Some(team.to_owned());
            }
            match round_kills {
                Some(k) => {
                    // A new round resets round_kills to 0: a drop is a new baseline.
                    if let Some(prev) = self.kills.filter(|&p| !warmup && k > p) {
                        out.extend((prev + 1..=k).map(|n| Cs2Event::Kill { round_kills: n }));
                    }
                    self.kills = Some(k);
                }
                None => self.kills = None,
            }
        }
        let was_live = self.round_phase.as_deref().is_some_and(|p| p != "over");
        if was_live && !warmup && phase.as_deref() == Some("over") {
            let win_team = str_at(v, &["round", "win_team"]);
            if win_team.is_some() && win_team == self.team.as_deref() {
                out.push(Cs2Event::RoundWin);
            }
            out.push(Cs2Event::RoundEnd);
        }
        self.round_phase = phase;
        out
    }
}

/// Marker label for a kill: "Kill", "Kill (2K)" … "Kill (Ace)".
pub fn kill_label(round_kills: u8) -> String {
    match round_kills {
        0 | 1 => "Kill".to_string(),
        2..=4 => format!("Kill ({round_kills}K)"),
        _ => "Kill (Ace)".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const ME: &str = "76561190000000001";
    const OTHER: &str = "76561190000000002";

    struct Post {
        round: u32,
        map_phase: &'static str,
        round_phase: &'static str,
        own: bool,
        team: &'static str,
        round_kills: u8,
        win_team: Option<&'static str>,
    }

    impl Default for Post {
        fn default() -> Self {
            Post { round: 3, map_phase: "live", round_phase: "live", own: true, team: "CT", round_kills: 0, win_team: None }
        }
    }

    fn post(p: Post) -> Value {
        let mut round = json!({ "phase": p.round_phase });
        if let Some(w) = p.win_team {
            round["win_team"] = json!(w);
        }
        json!({
            "provider": { "name": "Counter-Strike: Global Offensive", "appid": 730, "steamid": ME },
            "map": { "phase": p.map_phase, "round": p.round },
            "round": round,
            "player": {
                "steamid": if p.own { ME } else { OTHER },
                "team": p.team,
                "state": { "round_kills": p.round_kills, "health": 100 }
            },
            "auth": { "token": "t" }
        })
    }

    fn primed() -> Tracker {
        let mut t = Tracker::default();
        assert_eq!(t.update(&post(Post::default())), vec![]);
        t
    }

    #[test]
    fn first_post_sets_baseline() {
        let mut t = Tracker::default();
        assert_eq!(t.update(&post(Post { round_kills: 2, ..Default::default() })), vec![]);
        assert_eq!(t.update(&post(Post { round_kills: 2, ..Default::default() })), vec![]);
    }

    #[test]
    fn kill_increments() {
        let mut t = primed();
        assert_eq!(t.update(&post(Post { round_kills: 1, ..Default::default() })), vec![Cs2Event::Kill { round_kills: 1 }]);
        assert_eq!(
            t.update(&post(Post { round_kills: 3, ..Default::default() })),
            vec![Cs2Event::Kill { round_kills: 2 }, Cs2Event::Kill { round_kills: 3 }]
        );
    }

    #[test]
    fn spectated_kills_ignored() {
        let mut t = primed();
        assert_eq!(t.update(&post(Post { own: false, round_kills: 1, ..Default::default() })), vec![]);
        assert_eq!(t.update(&post(Post { own: false, round_kills: 2, ..Default::default() })), vec![]);
    }

    #[test]
    fn own_kills_count_after_spectating_teammate() {
        let mut t = primed();
        t.update(&post(Post { own: false, round_kills: 4, ..Default::default() }));
        // Back on own player in the next round.
        assert_eq!(t.update(&post(Post { round: 4, round_kills: 0, ..Default::default() })), vec![]);
        assert_eq!(t.update(&post(Post { round: 4, round_kills: 1, ..Default::default() })), vec![Cs2Event::Kill { round_kills: 1 }]);
    }

    #[test]
    fn round_win_while_dead() {
        let mut t = primed();
        let got = t.update(&post(Post { own: false, team: "T", round_phase: "over", win_team: Some("CT"), ..Default::default() }));
        assert_eq!(got, vec![Cs2Event::RoundWin, Cs2Event::RoundEnd]);
    }

    #[test]
    fn round_loss_only_ends() {
        let mut t = primed();
        let got = t.update(&post(Post { round_phase: "over", win_team: Some("T"), ..Default::default() }));
        assert_eq!(got, vec![Cs2Event::RoundEnd]);
    }

    #[test]
    fn round_over_reported_once() {
        let mut t = primed();
        let over = || post(Post { round_phase: "over", win_team: Some("CT"), ..Default::default() });
        assert_eq!(t.update(&over()), vec![Cs2Event::RoundWin, Cs2Event::RoundEnd]);
        assert_eq!(t.update(&over()), vec![]);
    }

    #[test]
    fn new_round_resets_baseline() {
        let mut t = primed();
        t.update(&post(Post { round_kills: 2, ..Default::default() }));
        assert_eq!(t.update(&post(Post { round: 4, round_kills: 0, ..Default::default() })), vec![]);
        assert_eq!(t.update(&post(Post { round: 4, round_kills: 1, ..Default::default() })), vec![Cs2Event::Kill { round_kills: 1 }]);
    }

    #[test]
    fn warmup_ignored() {
        let mut t = Tracker::default();
        t.update(&post(Post { map_phase: "warmup", ..Default::default() }));
        assert_eq!(t.update(&post(Post { map_phase: "warmup", round_kills: 1, ..Default::default() })), vec![]);
        assert_eq!(t.update(&post(Post { map_phase: "warmup", round_kills: 2, ..Default::default() })), vec![]);
    }

    /// Main-menu posts: provider and a player without state, no map/round.
    fn menu_post() -> Value {
        json!({ "provider": { "steamid": ME }, "player": { "steamid": ME, "activity": "menu" }, "auth": { "token": "t" } })
    }

    #[test]
    fn menu_then_mid_round_join_sets_baseline() {
        let mut t = Tracker::default();
        assert_eq!(t.update(&menu_post()), vec![]);
        assert_eq!(t.update(&post(Post { round_kills: 2, ..Default::default() })), vec![], "kills made before we saw them");
        assert_eq!(t.update(&post(Post { round_kills: 3, ..Default::default() })), vec![Cs2Event::Kill { round_kills: 3 }]);
    }

    #[test]
    fn back_to_menu_forgets_the_baseline() {
        let mut t = primed();
        t.update(&menu_post());
        assert_eq!(t.update(&post(Post { round_kills: 2, ..Default::default() })), vec![]);
    }

    #[test]
    fn menu_then_round_over_is_not_a_result() {
        let mut t = Tracker::default();
        t.update(&menu_post());
        let over = post(Post { round_phase: "over", win_team: Some("CT"), ..Default::default() });
        assert_eq!(t.update(&over), vec![], "never saw that round live");
    }

    #[test]
    fn start_while_spectating_then_own_kills() {
        let mut t = Tracker::default();
        assert_eq!(t.update(&post(Post { own: false, round_kills: 3, ..Default::default() })), vec![]);
        assert_eq!(t.update(&post(Post { round: 4, round_kills: 2, ..Default::default() })), vec![], "first own state is a baseline");
        assert_eq!(t.update(&post(Post { round: 4, round_kills: 3, ..Default::default() })), vec![Cs2Event::Kill { round_kills: 3 }]);
    }

    #[test]
    fn post_without_player_is_ignored() {
        let mut t = primed();
        assert_eq!(t.update(&json!({ "provider": { "steamid": ME } })), vec![]);
        assert_eq!(t.update(&post(Post { round_kills: 1, ..Default::default() })), vec![Cs2Event::Kill { round_kills: 1 }]);
    }

    #[test]
    fn kill_label_values() {
        assert_eq!(kill_label(1), "Kill");
        assert_eq!(kill_label(2), "Kill (2K)");
        assert_eq!(kill_label(3), "Kill (3K)");
        assert_eq!(kill_label(4), "Kill (4K)");
        assert_eq!(kill_label(5), "Kill (Ace)");
        assert_eq!(kill_label(7), "Kill (Ace)");
    }
}
