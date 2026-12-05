//! Installed Steam games: store name and install folder, read from the
//! `appmanifest_*.acf` files of every Steam library. Lets the game watcher
//! find a game known only by name whose exe is named differently ("RV There
//! Yet?" runs as `Ride-Win64-Shipping.exe` from `steamapps\common\Ride`).

use crate::cs2_gsi::install::{steam_library_dirs, vdf_tokens};
use std::path::{Path, PathBuf};

/// Steam folders searched for `steamapps\libraryfolders.vdf`.
const STEAM_ROOTS: [&str; 2] = [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"];

/// (name, install folder) of every game installed through Steam.
pub fn installed() -> Vec<(String, PathBuf)> {
    installed_in(&STEAM_ROOTS.map(PathBuf::from))
}

fn installed_in(roots: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut libs: Vec<PathBuf> = Vec::new();
    for root in roots {
        let vdf = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
        for lib in std::iter::once(root.clone()).chain(steam_library_dirs(&vdf)) {
            if !libs.iter().any(|l| same_dir(l, &lib)) {
                libs.push(lib);
            }
        }
    }
    let mut out = Vec::new();
    for lib in libs {
        let apps = lib.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&apps) else { continue };
        for e in entries.flatten() {
            let file = e.file_name();
            let file = file.to_string_lossy();
            if !(file.starts_with("appmanifest_") && file.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            if let Some((name, dir)) = manifest_entry(&text) {
                out.push((name, apps.join("common").join(dir)));
            }
        }
    }
    out
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', r"\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// `"name"` and `"installdir"` of an appmanifest.
fn manifest_entry(text: &str) -> Option<(String, String)> {
    let t = vdf_tokens(text);
    let value = |key: &str| {
        t.windows(2).find(|w| w[0].eq_ignore_ascii_case(key)).map(|w| w[1].trim().to_string()).filter(|v| !v.is_empty())
    };
    Some((value("name")?, value("installdir")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_name_and_installdir() {
        let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"1\"\n\t\"name\"\t\t\"RV There Yet?\"\n\t\"installdir\"\t\t\"Ride\"\n}";
        assert_eq!(manifest_entry(acf), Some(("RV There Yet?".into(), "Ride".into())));
        assert_eq!(manifest_entry("\"AppState\" { \"name\" \"X\" }"), None);
    }

    #[test]
    fn finds_games_in_every_library() {
        let tmp = std::env::temp_dir().join(format!("cv-steam-{}", std::process::id()));
        let steam = tmp.join("Steam");
        let lib = tmp.join("Lib");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        std::fs::create_dir_all(lib.join("steamapps")).unwrap();
        let vdf = format!("\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} }}", lib.display().to_string().replace('\\', r"\\"));
        std::fs::write(steam.join("steamapps").join("libraryfolders.vdf"), vdf).unwrap();
        std::fs::write(lib.join("steamapps").join("appmanifest_1.acf"), "\"AppState\" { \"name\" \"RV There Yet?\" \"installdir\" \"Ride\" }").unwrap();
        std::fs::write(lib.join("steamapps").join("other.txt"), "\"name\" \"No\" \"installdir\" \"No\"").unwrap();
        let got = installed_in(&[steam]);
        assert_eq!(got, vec![("RV There Yet?".to_string(), lib.join("steamapps").join("common").join("Ride"))]);
        let _ = std::fs::remove_dir_all(tmp);
    }
}
