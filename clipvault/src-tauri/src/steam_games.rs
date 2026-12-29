//! Installed Steam games: store name and install folder, read from the
//! `appmanifest_*.acf` files of every Steam library. Lets the game watcher
//! find a game known only by name whose exe is named differently ("RV There
//! Yet?" runs as `Ride-Win64-Shipping.exe` from `steamapps\common\Ride`).

use crate::cs2_gsi::install::{steam_library_dirs, vdf_tokens};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::HSTRING;

/// Usual Steam folders, searched besides the one named in the registry.
const STEAM_ROOTS: [&str; 2] = [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"];

/// (name, install folder) of every game installed through Steam.
pub fn installed() -> Vec<(String, PathBuf)> {
    installed_in(&steam_roots())
}

/// Folders searched for `steamapps\libraryfolders.vdf`: where Steam says it
/// is installed (any drive), then the usual folders.
pub(crate) fn steam_roots() -> Vec<PathBuf> {
    let registry = [
        (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ];
    merge_roots(registry.into_iter().filter_map(|(hive, key, value)| registry_string(hive, key, value)).collect())
}

/// `registry` folders (Steam writes `h:/steam`) followed by [`STEAM_ROOTS`],
/// each folder once.
fn merge_roots(registry: Vec<String>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in registry.into_iter().chain(STEAM_ROOTS.map(String::from)) {
        let root = PathBuf::from(root.trim().replace('/', r"\"));
        if !root.as_os_str().is_empty() && !roots.iter().any(|r| same_dir(r, &root)) {
            roots.push(root);
        }
    }
    roots
}

/// A `REG_SZ` value, or `None` if it is missing or unreadable.
fn registry_string(hive: HKEY, key: &str, value: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    // SAFETY: `buf` is writable for `bytes` bytes and outlives the call.
    let r = unsafe {
        RegGetValueW(
            hive,
            &HSTRING::from(key),
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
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

    /// Steam itself can be installed on any drive; the registry knows where.
    #[test]
    fn registry_steam_folder_is_searched_first_without_duplicates() {
        let got = merge_roots(vec![r"h:/steam".into(), r"H:\Steam\".into(), "".into(), r"c:/program files/steam".into()]);
        assert_eq!(
            got,
            vec![
                PathBuf::from(r"h:\steam"),
                PathBuf::from(r"c:\program files\steam"),
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
            ]
        );
        assert_eq!(merge_roots(vec![]), STEAM_ROOTS.map(PathBuf::from).to_vec());
    }

    #[test]
    fn reads_registry_strings() {
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let root = registry_string(HKEY_LOCAL_MACHINE, key, "SystemRoot").unwrap();
        assert!(Path::new(&root).is_dir(), "{root:?}");
        assert_eq!(registry_string(HKEY_LOCAL_MACHINE, key, "ClipVaultNoSuchValue"), None);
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
