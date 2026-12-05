//! Finds CS2 and writes the Game State Integration cfg that tells it where
//! to post (CS2 reads it at start).

use crate::db::games::Game;
use anyhow::Context;
use serde::Serialize;
use std::path::{Path, PathBuf};

const CFG_NAME: &str = "gamestate_integration_clipvault.cfg";
const CS2_DIR: &str = "Counter-Strike Global Offensive";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cs2GsiStatus {
    Installed,
    /// Our cfg exists but has another port or token.
    Stale,
    NotInstalled,
    NotFound,
}

#[derive(Debug, Clone, Serialize)]
pub struct Cs2GsiInfo {
    pub status: Cs2GsiStatus,
    pub cfg_path: Option<String>,
    pub receiving: bool,
    /// The listener cannot open its port (e.g. another program uses it).
    pub listener_error: Option<String>,
    pub note: Option<String>,
}

fn is_install(dir: &Path) -> bool {
    dir.join("game").join("csgo").join("cfg").is_dir()
}

/// The CS2 folder (holding `game\csgo\cfg`): from a library game's exe path,
/// else from the Steam libraries of the usual Steam folders.
pub fn find_cs2_install(games: &[Game]) -> Option<PathBuf> {
    find_cs2_install_in(
        games,
        &[PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"C:\Program Files\Steam")],
    )
}

fn find_cs2_install_in(games: &[Game], steam_roots: &[PathBuf]) -> Option<PathBuf> {
    let from_games = games
        .iter()
        .filter_map(|g| g.path.as_deref())
        .find_map(|p| p.ancestors().find(|a| is_install(a)).map(Path::to_path_buf));
    from_games.or_else(|| {
        steam_roots.iter().find_map(|root| {
            let vdf = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
            std::iter::once(root.clone())
                .chain(steam_library_dirs(&vdf))
                .map(|lib| lib.join("steamapps").join("common").join(CS2_DIR))
                .find(|d| is_install(d))
        })
    })
}

/// Quoted strings of a Valve KeyValues text, with `\\` and `\"` unescaped.
pub(crate) fn vdf_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => s.extend(chars.next()),
                '"' => break,
                c => s.push(c),
            }
        }
        out.push(s);
    }
    out
}

/// Every `"path"` value of a Steam `libraryfolders.vdf`.
pub fn steam_library_dirs(vdf_text: &str) -> Vec<PathBuf> {
    let t = vdf_tokens(vdf_text);
    t.windows(2).filter(|w| w[0].eq_ignore_ascii_case("path")).map(|w| PathBuf::from(&w[1])).collect()
}

pub fn cfg_path(install: &Path) -> PathBuf {
    install.join("game").join("csgo").join("cfg").join(CFG_NAME)
}

pub fn cfg_text(port: u16, token: &str) -> String {
    format!(
        "\"ClipVault\"\r\n{{\r\n \"uri\" \"http://127.0.0.1:{port}\"\r\n \"timeout\" \"5.0\"\r\n \"buffer\" \"0.1\"\r\n \"throttle\" \"0.1\"\r\n \"heartbeat\" \"10.0\"\r\n \"auth\" {{ \"token\" \"{token}\" }}\r\n \"data\"\r\n {{\r\n  \"provider\" \"1\"\r\n  \"map\" \"1\"\r\n  \"round\" \"1\"\r\n  \"player_id\" \"1\"\r\n  \"player_state\" \"1\"\r\n }}\r\n}}\r\n"
    )
}

pub fn status(install: Option<&Path>, port: u16, token: &str) -> Cs2GsiStatus {
    let Some(install) = install else { return Cs2GsiStatus::NotFound };
    match std::fs::read_to_string(cfg_path(install)) {
        Err(_) => Cs2GsiStatus::NotInstalled,
        Ok(t) if t == cfg_text(port, token) => Cs2GsiStatus::Installed,
        Ok(_) => Cs2GsiStatus::Stale,
    }
}

/// Writes (or rewrites) our cfg via a temp file; returns its path.
pub fn install_cfg(install: &Path, port: u16, token: &str) -> anyhow::Result<PathBuf> {
    let path = cfg_path(install);
    let tmp = path.with_extension("cfg.tmp");
    std::fs::write(&tmp, cfg_text(port, token)).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_install(root: &Path) -> PathBuf {
        let install = root.join("steamapps").join("common").join("Counter-Strike Global Offensive");
        std::fs::create_dir_all(install.join("game").join("csgo").join("cfg")).unwrap();
        install
    }

    #[test]
    fn steam_library_dirs_parses_vdf() {
        let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"apps" { "730" "123" }
	}
}"#;
        assert_eq!(
            steam_library_dirs(vdf),
            vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]
        );
        assert!(steam_library_dirs("garbage").is_empty());
    }

    #[test]
    fn finds_install_from_steam_library() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        let lib = dir.path().join("Lib2");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let install = make_install(&lib);
        let vdf = format!("\"libraryfolders\"\n{{\n \"0\" {{ \"path\" \"{}\" }}\n \"1\" {{ \"path\" \"{}\" }}\n}}",
            steam.display().to_string().replace('\\', "\\\\"),
            lib.display().to_string().replace('\\', "\\\\"));
        std::fs::write(steam.join("steamapps").join("libraryfolders.vdf"), vdf).unwrap();
        assert_eq!(find_cs2_install_in(&[], std::slice::from_ref(&steam)), Some(install));
        assert_eq!(find_cs2_install_in(&[], &[dir.path().join("nope")]), None);
    }

    #[test]
    fn finds_install_from_library_game_path() {
        let dir = tempfile::tempdir().unwrap();
        let install = make_install(dir.path());
        let exe = install.join("game").join("bin").join("win64").join("cs2.exe");
        let g = Game { id: 1, name: "Counter-Strike 2".into(), exe_names: vec!["cs2.exe".into()], path: Some(exe), enabled: true };
        assert_eq!(find_cs2_install_in(&[g], &[]), Some(install));
    }

    #[test]
    fn status_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let install = make_install(dir.path());
        assert_eq!(status(None, 49124, "a"), Cs2GsiStatus::NotFound);
        assert_eq!(status(Some(&install), 49124, "a"), Cs2GsiStatus::NotInstalled);
        let p = install_cfg(&install, 49124, "a").unwrap();
        assert_eq!(p, cfg_path(&install));
        assert_eq!(status(Some(&install), 49124, "a"), Cs2GsiStatus::Installed);
        assert_eq!(status(Some(&install), 49124, "b"), Cs2GsiStatus::Stale);
        assert_eq!(status(Some(&install), 50000, "a"), Cs2GsiStatus::Stale);
    }

    #[test]
    fn cfg_text_contains_uri_and_token() {
        let t = cfg_text(49124, "secret");
        assert!(t.starts_with("\"ClipVault\""));
        assert!(t.contains("\"uri\" \"http://127.0.0.1:49124\""));
        assert!(t.contains("\"token\" \"secret\""));
        for key in ["provider", "map", "round", "player_id", "player_state"] {
            assert!(t.contains(&format!("\"{key}\" \"1\"")), "{key}");
        }
    }

    #[test]
    fn cfg_path_is_in_csgo_cfg() {
        assert_eq!(
            cfg_path(Path::new(r"C:\cs")),
            PathBuf::from(r"C:\cs\game\csgo\cfg\gamestate_integration_clipvault.cfg")
        );
    }
}
