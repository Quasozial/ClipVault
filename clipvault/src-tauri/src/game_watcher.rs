//! Game watcher: decides what the replay buffer should capture (a game, the
//! desktop, or nothing) from the list of running processes.
//!
//! Named `game_watcher` (not `games`) to avoid confusion with `db::games`.
//!
//! Rules (see `GameWatcher::tick`):
//! - Match only on `exe_names` (case-insensitive file names; entries holding a
//!   path are reduced to their file name). If `exe_names` is empty, the file
//!   name of `path` is used. With neither (games taken from clip folder names),
//!   the game's Steam install folder (found by name, `set_steam_games`) is
//!   matched against exe paths, else the game name against exe names (see
//!   `name_matches`); the exe
//!   found that way is reported once by `GameWatcher::take_learned`.
//! - First enabled running game in slice order wins; an already-active game
//!   that is still running is kept (no flip-flopping).
//! - When the active game disappears the target is held for `GRACE` (10 s).
//!   If it reappears (any pid) within the grace, it stays active.
//! - After the grace: `Desktop` if `desktop`, else `None`. Toggling `desktop`
//!   applies on the next tick with no grace. A game starting while Desktop is
//!   active switches immediately.
//! - The first tick always returns `Some(target)`.
//! - A pid-only change of the same game is NOT reported by `tick` (the
//!   supervisor does not need a restart); the new pid is available from
//!   `GameWatcher::target` so the capture follows the game's window.
//! - With several matching processes (Easy Anti-Cheat bootstrap and game),
//!   the real game exe wins over the `_eac.exe` bootstrap, and an Unreal
//!   Engine `*-Shipping.exe` wins over its launcher stub (`Game.exe` starts
//!   `GameSteam-Win64-Shipping.exe`, which owns the window).
//! - With no game active, a process started from the install folder of a
//!   Steam game that is not in the list at all (not even disabled, by name or
//!   by exe) is reported once by `GameWatcher::take_discovered`; the caller
//!   adds it, so new Steam games need no manual setup. Disabling it in
//!   Settings keeps it ignored.

use crate::db::games::Game;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const GRACE: Duration = Duration::from_secs(10);

pub trait ProcessSource {
    /// (pid, lowercase exe file name)
    fn running_exes(&self) -> Vec<(u32, String)>;
    /// Full exe path of a process listed by the last `running_exes`.
    fn exe_path(&self, _pid: u32) -> Option<PathBuf> {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureTarget {
    None,
    Game { name: String, pid: u32 },
    Desktop,
}

/// Real process source backed by `sysinfo` (process list only).
pub struct SysinfoProcesses {
    /// `None` if sysinfo failed to initialise (then no processes are reported).
    sys: std::cell::RefCell<Option<sysinfo::System>>,
}

impl SysinfoProcesses {
    pub fn new() -> Self {
        Self { sys: std::cell::RefCell::new(sysinfo::System::new().ok()) }
    }
}

impl Default for SysinfoProcesses {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessSource for SysinfoProcesses {
    fn running_exes(&self) -> Vec<(u32, String)> {
        let mut guard = self.sys.borrow_mut();
        let Some(sys) = guard.as_mut() else { return Vec::new() };
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        sys.processes()
            .iter()
            .filter_map(|(pid, p)| {
                let pid = pid.as_u32();
                if pid == 0 || pid == 4 {
                    return None;
                }
                Some((pid, p.name().to_string_lossy().to_lowercase()))
            })
            .collect()
    }

    fn exe_path(&self, pid: u32) -> Option<PathBuf> {
        let guard = self.sys.borrow();
        guard.as_ref()?.process(sysinfo::Pid::from_u32(pid))?.exe().map(Path::to_path_buf)
    }
}

fn file_name_lower(s: &str) -> String {
    // Handle both separators regardless of host platform.
    s.rsplit(|c: char| c == char::from(92u8) || c == '/').next().unwrap_or(s).trim().to_lowercase()
}

pub fn game_exes(g: &Game) -> Vec<String> {
    let mut v: Vec<String> = g
        .exe_names
        .iter()
        .map(|e| file_name_lower(e))
        .filter(|e| !e.is_empty())
        .collect();
    if v.is_empty()
        && let Some(n) = g.path.as_deref().and_then(Path::to_str).map(file_name_lower).filter(|n| !n.is_empty())
    {
        v.push(n);
    }
    // Easy Anti-Cheat: `Game_EAC.exe` is only a bootstrap that starts
    // `Game.exe` (e.g. Rocket League); Moments stores the bootstrap's path.
    let real: Vec<String> = v
        .iter()
        .filter_map(|e| e.strip_suffix("_eac.exe").filter(|b| !b.is_empty()).map(|b| format!("{b}.exe")))
        .collect();
    v.extend(real);
    v
}

/// Lowercase ASCII letters and digits only: "Ready or Not" -> "readyornot".
fn name_key(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// Shortest game-name key matched against exe names (avoids "a" matching all).
const MIN_NAME_KEY: usize = 4;

/// A game known by name only matches an exe whose name starts with the name:
/// "Ready or Not" -> `ReadyOrNot.exe`, `ReadyOrNotSteam-Win64-Shipping.exe`.
fn name_matches(game_key: &str, exe: &str) -> bool {
    game_key.len() >= MIN_NAME_KEY && name_key(exe.strip_suffix(".exe").unwrap_or(exe)).starts_with(game_key)
}

/// Lowercase path with `\` separators and a trailing `\`, for prefix tests.
fn dir_key(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

/// Helper exes that run beside a game from its folder (crash handlers,
/// installers) and never are the game itself.
fn is_helper(exe: &str) -> bool {
    ["crash", "unins", "redist", "setup", "dxsetup"].iter().any(|h| exe.contains(h))
}

/// Exes that start a game but are not the game (their window is not it).
fn is_launcher(exe: &str) -> bool {
    exe.contains("launcher")
}

/// Steam apps that are not games and run all the time (name keys).
const NOT_GAMES: [&str; 6] = [
    "wallpaperengine",
    "steamvr",
    "steamworkscommonredistributables",
    "losslessscaling",
    "soundpad",
    "fpsmonitor",
];

fn is_unreal_shipping(exe: &str) -> bool {
    exe.ends_with("-shipping.exe")
}

/// `exe` (lowercase file name) is one of `exes`, or the Unreal Engine game
/// started by one of them: `game.exe` -> `game*-shipping.exe`.
fn exe_matches(exes: &[String], exe: &str) -> bool {
    exes.iter().any(|e| {
        e == exe
            || (is_unreal_shipping(exe)
                && e.strip_suffix(".exe").is_some_and(|stem| !stem.is_empty() && exe.starts_with(stem)))
    })
}

/// What a tick knows about the running processes.
struct Running<'a> {
    exes: Vec<(u32, String)>,
    procs: &'a dyn ProcessSource,
    /// Game-name key -> Steam install folder (`dir_key`).
    steam: &'a HashMap<String, String>,
    /// (name, name key, install folder) of every installed Steam game.
    steam_names: &'a [(String, String, String)],
}

impl Running<'_> {
    /// pid and exe of the first running process passing `filter`. The real
    /// game wins over an Easy Anti-Cheat bootstrap (`*_eac.exe`) or an Unreal
    /// launcher stub: only the game owns the window that capture follows.
    fn pick(&self, filter: &dyn Fn(u32, &str) -> bool) -> Option<(u32, String)> {
        self.exes
            .iter()
            .filter(|(p, n)| filter(*p, n))
            .min_by_key(|(_, n)| (!is_unreal_shipping(n), n.ends_with("_eac.exe")))
            .map(|(p, n)| (*p, n.clone()))
    }

    /// A process started from the Steam install folder `dir` (`dir_key`).
    fn in_dir(&self, pid: u32, dir: &str) -> bool {
        self.procs.exe_path(pid).is_some_and(|path| dir_key(&path).starts_with(dir))
    }

    /// pid and exe of the first running process matching `g`, if any, and
    /// whether it was found by name only.
    fn find(&self, g: &Game) -> Option<(u32, String, bool)> {
        if !g.enabled {
            return None;
        }
        let exes = game_exes(g);
        let by_name = exes.is_empty();
        let tag = |(p, n)| (p, n, by_name);
        if !by_name {
            return self.pick(&|_, n| exe_matches(&exes, n)).map(tag);
        }
        // Known by name only: a process started from its Steam folder, else
        // an exe named like the game.
        let key = name_key(&g.name);
        let in_steam_dir = self.steam.get(&key).and_then(|dir| self.pick(&|p, n| !is_helper(n) && self.in_dir(p, dir)));
        in_steam_dir.or_else(|| self.pick(&|_, n| name_matches(&key, n))).map(tag)
    }

    /// A running Steam game that is not in `games` at all (enabled or not,
    /// by name or by exe): its Steam name and exe. Skips `seen` names.
    fn discover(&self, games: &[Game], seen: &HashSet<String>) -> Option<(String, String)> {
        let listed_names: HashSet<String> = games.iter().map(|g| name_key(&g.name)).collect();
        let listed_exes: Vec<String> = games.iter().flat_map(game_exes).collect();
        self.steam_names.iter().find_map(|(name, key, dir)| {
            if listed_names.contains(key) || seen.contains(key) || NOT_GAMES.contains(&key.as_str()) {
                return None;
            }
            self.pick(&|p, n| {
                !is_helper(n) && !is_launcher(n) && !exe_matches(&listed_exes, n) && self.in_dir(p, dir)
            })
            .map(|(_, exe)| (name.clone(), exe))
        })
    }
}

fn same_target(a: &CaptureTarget, b: &CaptureTarget) -> bool {
    match (a, b) {
        (CaptureTarget::Game { name: x, .. }, CaptureTarget::Game { name: y, .. }) => x == y,
        _ => a == b,
    }
}

#[derive(Debug)]
pub struct GameWatcher {
    /// (game id, name, pid) of the active game, if any.
    active: Option<(i64, String, u32)>,
    gone_since: Option<Instant>,
    current: Option<CaptureTarget>,
    /// (game id, exe) found by name for a game without exe names, not yet taken.
    learned: Option<(i64, String)>,
    /// Game-name key -> Steam install folder (`dir_key`).
    steam: HashMap<String, String>,
    /// (name, name key, install folder) of every installed Steam game.
    steam_names: Vec<(String, String, String)>,
    /// (Steam name, exe) of a running Steam game not in the list, not yet taken.
    discovered: Option<(String, String)>,
    /// Name keys already reported as discovered (once per run).
    discovered_keys: HashSet<String>,
}

impl Default for GameWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl GameWatcher {
    pub fn new() -> Self {
        Self {
            active: None,
            gone_since: None,
            current: None,
            learned: None,
            steam: HashMap::new(),
            steam_names: Vec::new(),
            discovered: None,
            discovered_keys: HashSet::new(),
        }
    }

    /// The current target as of the last tick, with the active game's latest
    /// pid (a pid-only change is not reported by [`GameWatcher::tick`]).
    pub fn target(&self) -> Option<&CaptureTarget> {
        self.current.as_ref()
    }

    /// Installed Steam games (name, install folder), to find games known only
    /// by name whose exe is named differently.
    pub fn set_steam_games(&mut self, games: &[(String, PathBuf)]) {
        self.steam_names = games
            .iter()
            .map(|(n, d)| (n.clone(), name_key(n), dir_key(d)))
            .filter(|(_, k, _)| k.len() >= MIN_NAME_KEY)
            .collect();
        self.steam = self.steam_names.iter().map(|(_, k, d)| (k.clone(), d.clone())).collect();
    }

    /// A running Steam game that is not in the game list (Steam name, exe):
    /// the caller adds it, so it is captured from the next tick on.
    pub fn take_discovered(&mut self) -> Option<(String, String)> {
        self.discovered.take()
    }

    /// The exe of a game that has no exe names, found by its name: the caller
    /// stores it so the game's window can be found and Settings shows it.
    pub fn take_learned(&mut self) -> Option<(i64, String)> {
        self.learned.take()
    }

    /// Returns `Some` only when the target changed (always on the first tick).
    pub fn tick(
        &mut self,
        now: Instant,
        games: &[Game],
        desktop: bool,
        procs: &dyn ProcessSource,
    ) -> Option<CaptureTarget> {
        let running = Running { exes: procs.running_exes(), procs, steam: &self.steam, steam_names: &self.steam_names };

        // Keep the active game while it runs, or during the grace period.
        if let Some((id, _, _)) = self.active.clone() {
            let found = games.iter().find(|g| g.id == id).and_then(|g| running.find(g));
            match found {
                Some((pid, exe, by_name)) => {
                    if by_name {
                        self.learned = Some((id, exe));
                    }
                    self.gone_since = None;
                    if let Some(a) = self.active.as_mut() {
                        a.2 = pid;
                    }
                }
                None => {
                    let since = *self.gone_since.get_or_insert(now);
                    if now.saturating_duration_since(since) >= GRACE {
                        self.active = None;
                        self.gone_since = None;
                    }
                }
            }
        }

        // No active game: first enabled running game in slice order.
        if self.active.is_none() {
            let found = games.iter().find_map(|g| running.find(g).map(|f| (g, f)));
            self.active = found.as_ref().map(|(g, (pid, _, _))| (g.id, g.name.clone(), *pid));
            if let Some((g, (_, exe, true))) = found {
                self.learned = Some((g.id, exe));
            }
            self.gone_since = None;
            if self.active.is_none()
                && let Some(found) = running.discover(games, &self.discovered_keys)
            {
                self.discovered_keys.insert(name_key(&found.0));
                self.discovered = Some(found);
            }
        }

        let target = match &self.active {
            Some((_, name, pid)) => CaptureTarget::Game { name: name.clone(), pid: *pid },
            None if desktop => CaptureTarget::Desktop,
            None => CaptureTarget::None,
        };

        let changed = match &self.current {
            None => true,
            Some(cur) => !same_target(cur, &target),
        };
        self.current = Some(target.clone());
        changed.then_some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::games::Game;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    struct Fake(Vec<(u32, String)>);
    impl ProcessSource for Fake {
        fn running_exes(&self) -> Vec<(u32, String)> {
            self.0.clone()
        }
    }
    /// Processes with full exe paths.
    struct FakePaths(Vec<(u32, &'static str)>);
    impl ProcessSource for FakePaths {
        fn running_exes(&self) -> Vec<(u32, String)> {
            self.0.iter().map(|(p, path)| (*p, file_name_lower(path))).collect()
        }
        fn exe_path(&self, pid: u32) -> Option<PathBuf> {
            self.0.iter().find(|(p, _)| *p == pid).map(|(_, path)| PathBuf::from(path))
        }
    }
    fn procs(v: &[(u32, &str)]) -> Fake {
        Fake(v.iter().map(|(p, n)| (*p, n.to_string())).collect())
    }
    fn game(id: i64, name: &str, exes: &[&str], enabled: bool) -> Game {
        Game {
            id,
            name: name.into(),
            exe_names: exes.iter().map(|s| s.to_string()).collect(),
            path: None,
            enabled,
        }
    }
    fn g(name: &str, pid: u32) -> CaptureTarget {
        CaptureTarget::Game { name: name.into(), pid }
    }
    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Moments stores the Easy Anti-Cheat bootstrap (`RocketLeague_EAC.exe`);
    /// the process that actually runs is `RocketLeague.exe`.
    #[test]
    fn eac_bootstrap_exe_matches_the_real_game_exe() {
        let mut w = GameWatcher::new();
        let games = [game(1, "Rocket League", &["rocketleague_eac.exe"], true)];
        let r = w.tick(Instant::now(), &games, false, &procs(&[(42, "rocketleague.exe")]));
        assert_eq!(r, Some(g("Rocket League", 42)));
        let mut w = GameWatcher::new();
        let r = w.tick(Instant::now(), &games, false, &procs(&[(7, "rocketleague_eac.exe")]));
        assert_eq!(r, Some(g("Rocket League", 7)));
    }

    /// The bootstrap may be matched first; once the game runs, its pid wins
    /// (silently: same game, no restart) and is kept over the bootstrap.
    #[test]
    fn real_game_exe_preferred_over_eac_bootstrap() {
        let t0 = Instant::now();
        let games = [game(1, "Rocket League", &["rocketleague_eac.exe"], true)];
        let mut w = GameWatcher::new();
        let both = procs(&[(7, "rocketleague_eac.exe"), (42, "rocketleague.exe")]);
        assert_eq!(w.tick(t0, &games, false, &both), Some(g("Rocket League", 42)));

        let mut w = GameWatcher::new();
        assert_eq!(w.tick(t0, &games, false, &procs(&[(7, "rocketleague_eac.exe")])), Some(g("Rocket League", 7)));
        assert_eq!(w.tick(t0 + s(2), &games, false, &both), None, "same game: no restart");
        assert_eq!(w.target(), Some(&g("Rocket League", 42)));
        assert_eq!(w.tick(t0 + s(4), &games, false, &procs(&[(42, "rocketleague.exe")])), None);
        assert_eq!(w.target(), Some(&g("Rocket League", 42)));
    }

    /// Games imported from clip folder names have no exe names: match by name.
    /// Unreal: the launcher stub `ReadyOrNot.exe` stays running beside the
    /// real `ReadyOrNotSteam-Win64-Shipping.exe`, which owns the window.
    #[test]
    fn game_without_exes_matches_by_name_and_prefers_unreal_shipping() {
        let games = [game(39, "Ready or Not", &[], true)];
        let running = procs(&[(10, "explorer.exe"), (31, "readyornot.exe"), (33, "readyornotsteam-win64-shipping.exe")]);
        let mut w = GameWatcher::new();
        assert_eq!(w.tick(Instant::now(), &games, false, &running), Some(g("Ready or Not", 33)));
        assert_eq!(w.take_learned(), Some((39, "readyornotsteam-win64-shipping.exe".into())));
        assert_eq!(w.take_learned(), None, "taken once");
    }

    /// "RV There Yet?" runs as `Ride-Win64-Shipping.exe` from Steam's `Ride`
    /// folder: found through the Steam install folder of the same name.
    #[test]
    fn game_without_exes_matches_a_process_from_its_steam_folder() {
        let games = [game(610, "RV There Yet", &[], true)];
        let mut w = GameWatcher::new();
        w.set_steam_games(&[("RV There Yet?".into(), PathBuf::from(r"D:\SteamLibrary\steamapps\common\Ride"))]);
        let running = FakePaths(vec![
            (5, r"C:\Windows\explorer.exe"),
            (6, r"D:\SteamLibrary\steamapps\common\Ride\Engine\Binaries\Win64\CrashReportClient.exe"),
            (7, r"D:\SteamLibrary\steamapps\common\Ride\Ride\Binaries\Win64\Ride-Win64-Shipping.exe"),
            (8, r"D:\SteamLibrary\steamapps\common\RideOther\Ride.exe"),
        ]);
        assert_eq!(w.tick(Instant::now(), &games, false, &running), Some(g("RV There Yet", 7)));
        assert_eq!(w.take_learned(), Some((610, "ride-win64-shipping.exe".into())));
    }

    /// A Steam game that is not in the list at all ("Ore Factory Squad") is
    /// discovered from its install folder, reported once, and not captured
    /// until the caller has added it.
    #[test]
    fn unlisted_steam_game_is_discovered_once() {
        let mut w = GameWatcher::new();
        w.set_steam_games(&[
            ("Ore Factory Squad".into(), PathBuf::from(r"D:\SteamLibrary\steamapps\common\Ore Factory Squad")),
            ("Wallpaper Engine".into(), PathBuf::from(r"D:\SteamLibrary\steamapps\common\wallpaper_engine")),
        ]);
        let running = FakePaths(vec![
            (5, r"C:\Windows\explorer.exe"),
            (6, r"D:\SteamLibrary\steamapps\common\wallpaper_engine\wallpaper32.exe"),
            (7, r"D:\SteamLibrary\steamapps\common\Ore Factory Squad\UnityCrashHandler64.exe"),
            (8, r"D:\SteamLibrary\steamapps\common\Ore Factory Squad\Ore Factory Squad.exe"),
        ]);
        let t0 = Instant::now();
        assert_eq!(w.tick(t0, &[], false, &running), Some(CaptureTarget::None));
        assert_eq!(w.take_discovered(), Some(("Ore Factory Squad".into(), "ore factory squad.exe".into())));
        w.tick(t0 + s(2), &[], false, &running);
        assert_eq!(w.take_discovered(), None, "reported once");

        // Once added, it is captured like any listed game.
        let games = [game(20, "Ore Factory Squad", &["ore factory squad.exe"], true)];
        assert_eq!(w.tick(t0 + s(4), &games, false, &running), Some(g("Ore Factory Squad", 8)));
    }

    /// A game the user disabled, or whose exe a listed game already has, is
    /// never discovered again under its Steam name.
    #[test]
    fn listed_or_disabled_steam_games_are_not_discovered() {
        let mut w = GameWatcher::new();
        w.set_steam_games(&[
            ("Ore Factory Squad".into(), PathBuf::from(r"D:\S\common\OFS")),
            ("Counter-Strike 2".into(), PathBuf::from(r"D:\S\common\Counter-Strike Global Offensive")),
        ]);
        let running = FakePaths(vec![
            (8, r"D:\S\common\OFS\Ore Factory Squad.exe"),
            (9, r"D:\S\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"),
        ]);
        let games = [game(1, "Ore Factory Squad", &["other.exe"], false), game(2, "CS2", &["cs2.exe"], false)];
        assert_eq!(w.tick(Instant::now(), &games, false, &running), Some(CaptureTarget::None));
        assert_eq!(w.take_discovered(), None);
    }

    #[test]
    fn steam_folder_helpers_alone_do_not_match() {
        let games = [game(1, "Some Game", &[], true)];
        let mut w = GameWatcher::new();
        w.set_steam_games(&[("Some Game".into(), PathBuf::from(r"D:\S\common\SG"))]);
        let running = FakePaths(vec![(6, r"D:\S\common\SG\UnityCrashHandler64.exe")]);
        assert_eq!(w.tick(Instant::now(), &games, false, &running), Some(CaptureTarget::None));
    }

    #[test]
    fn name_match_needs_a_long_enough_name_and_a_prefix() {
        let games = [game(1, "A", &[], true), game(2, "Palworld", &[], true)];
        let mut w = GameWatcher::new();
        let running = procs(&[(1, "a.exe"), (2, "notpalworld.exe")]);
        assert_eq!(w.tick(Instant::now(), &games, false, &running), Some(CaptureTarget::None));
        assert_eq!(w.take_learned(), None);
    }

    #[test]
    fn listed_unreal_stub_matches_its_shipping_exe() {
        let games = [game(1, "RoN", &["ReadyOrNot.exe"], true)];
        let mut w = GameWatcher::new();
        let running = procs(&[(31, "readyornot.exe"), (33, "readyornotsteam-win64-shipping.exe")]);
        assert_eq!(w.tick(Instant::now(), &games, false, &running), Some(g("RoN", 33)));
        assert_eq!(w.take_learned(), None, "exe names known: nothing learned");
        assert!(!exe_matches(&["game.exe".into()], "other-win64-shipping.exe"));
    }

    #[test]
    fn detects_enabled_game() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "RL", &["rocketleague.exe"], true)];
        let r = w.tick(t0, &games, false, &procs(&[(10, "explorer.exe"), (42, "rocketleague.exe")]));
        assert_eq!(r, Some(g("RL", 42)));
        // unchanged -> None
        assert_eq!(w.tick(t0 + s(2), &games, false, &procs(&[(42, "rocketleague.exe")])), None);
    }

    #[test]
    fn ignores_disabled_game() {
        let mut w = GameWatcher::new();
        let games = [game(1, "RL", &["rocketleague.exe"], false)];
        let r = w.tick(Instant::now(), &games, false, &procs(&[(42, "rocketleague.exe")]));
        assert_eq!(r, Some(CaptureTarget::None));
    }

    #[test]
    fn first_tick_always_reports() {
        let mut w = GameWatcher::new();
        assert_eq!(w.tick(Instant::now(), &[], false, &procs(&[])), Some(CaptureTarget::None));
    }

    #[test]
    fn grace_10s_before_stop() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "RL", &["rocketleague.exe"], true)];
        w.tick(t0, &games, false, &procs(&[(42, "rocketleague.exe")]));
        let none = procs(&[]);
        assert_eq!(w.tick(t0 + s(2), &games, false, &none), None);
        assert_eq!(w.tick(t0 + s(11), &games, false, &none), None);
        assert_eq!(w.tick(t0 + s(12), &games, false, &none), Some(CaptureTarget::None));
        assert_eq!(w.tick(t0 + s(14), &games, false, &none), None);
    }

    #[test]
    fn reappear_within_grace_resets_and_pid_change_is_silent() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "RL", &["rocketleague.exe"], true)];
        w.tick(t0, &games, false, &procs(&[(42, "rocketleague.exe")]));
        assert_eq!(w.tick(t0 + s(2), &games, false, &procs(&[])), None);
        assert_eq!(w.tick(t0 + s(6), &games, false, &procs(&[(77, "rocketleague.exe")])), None);
        assert_eq!(w.target(), Some(&g("RL", 77)), "the new pid is available to follow the window");
        // grace was reset: gone again at +8, still held at +17, released at +18
        assert_eq!(w.tick(t0 + s(8), &games, false, &procs(&[])), None);
        assert_eq!(w.tick(t0 + s(17), &games, false, &procs(&[])), None);
        assert_eq!(w.tick(t0 + s(18), &games, false, &procs(&[])), Some(CaptureTarget::None));
    }

    #[test]
    fn desktop_when_no_game_and_enabled() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "RL", &["rocketleague.exe"], true)];
        assert_eq!(w.tick(t0, &games, true, &procs(&[])), Some(CaptureTarget::Desktop));
        // toggling off takes effect next tick, no grace
        assert_eq!(w.tick(t0 + s(2), &games, false, &procs(&[])), Some(CaptureTarget::None));
        assert_eq!(w.tick(t0 + s(4), &games, true, &procs(&[])), Some(CaptureTarget::Desktop));
    }

    #[test]
    fn desktop_after_grace_when_game_exits() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "RL", &["rocketleague.exe"], true)];
        w.tick(t0, &games, true, &procs(&[(42, "rocketleague.exe")]));
        assert_eq!(w.tick(t0 + s(2), &games, true, &procs(&[])), None);
        assert_eq!(w.tick(t0 + s(12), &games, true, &procs(&[])), Some(CaptureTarget::Desktop));
    }

    #[test]
    fn game_overrides_desktop() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "RL", &["rocketleague.exe"], true)];
        assert_eq!(w.tick(t0, &games, true, &procs(&[])), Some(CaptureTarget::Desktop));
        assert_eq!(
            w.tick(t0 + s(2), &games, true, &procs(&[(5, "rocketleague.exe")])),
            Some(g("RL", 5))
        );
    }

    #[test]
    fn exe_match_case_insensitive() {
        let mut w = GameWatcher::new();
        let games = [game(1, "RL", &["RocketLeague.EXE"], true)];
        let r = w.tick(Instant::now(), &games, false, &procs(&[(9, "rocketleague.exe")]));
        assert_eq!(r, Some(g("RL", 9)));
    }

    #[test]
    fn path_entries_normalised_and_path_fallback() {
        let mut w = GameWatcher::new();
        let games = [game(1, "A", &[r"C:\Games\A\a.exe"], true)];
        assert_eq!(w.tick(Instant::now(), &games, false, &procs(&[(3, "a.exe")])), Some(g("A", 3)));

        let mut w = GameWatcher::new();
        let mut b = game(2, "B", &[], true);
        b.path = Some(PathBuf::from(r"D:\x\B.exe"));
        assert_eq!(w.tick(Instant::now(), &[b], false, &procs(&[(4, "b.exe")])), Some(g("B", 4)));
    }

    #[test]
    fn first_in_slice_wins_and_active_is_sticky() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "A", &["a.exe"], true), game(2, "B", &["b.exe"], true)];
        assert_eq!(
            w.tick(t0, &games, false, &procs(&[(1, "a.exe"), (2, "b.exe")])),
            Some(g("A", 1))
        );
        // only B running first, then A appears: B stays
        let mut w = GameWatcher::new();
        assert_eq!(w.tick(t0, &games, false, &procs(&[(2, "b.exe")])), Some(g("B", 2)));
        assert_eq!(w.tick(t0 + s(2), &games, false, &procs(&[(1, "a.exe"), (2, "b.exe")])), None);
    }

    #[test]
    fn switches_to_other_game_after_grace() {
        let mut w = GameWatcher::new();
        let t0 = Instant::now();
        let games = [game(1, "A", &["a.exe"], true), game(2, "B", &["b.exe"], true)];
        w.tick(t0, &games, false, &procs(&[(1, "a.exe"), (2, "b.exe")]));
        let only_b = procs(&[(2, "b.exe")]);
        assert_eq!(w.tick(t0 + s(2), &games, false, &only_b), None);
        assert_eq!(w.tick(t0 + s(12), &games, false, &only_b), Some(g("B", 2)));
    }
}
