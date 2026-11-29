//! Puts files on the Windows clipboard the way Explorer's Ctrl+C does
//! (`CF_HDROP`), so they paste into Discord, Explorer and anything else that
//! takes dropped files.

use anyhow::{bail, Context};
use std::path::{Path, PathBuf};

/// `sizeof(DROPFILES)`: pFiles u32, pt (2 × i32), fNC i32, fWide i32.
const DROPFILES_SIZE: u32 = 20;
const OPEN_TRIES: u32 = 10;
const OPEN_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

/// A `CF_HDROP` block: `DROPFILES` header, then each path as UTF-16LE with a
/// NUL, then a final NUL.
pub fn drop_files_bytes(paths: &[PathBuf]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&DROPFILES_SIZE.to_le_bytes()); // pFiles
    b.extend_from_slice(&[0; 12]); // pt.x, pt.y, fNC
    b.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for p in paths {
        for u in p.as_os_str().to_string_lossy().encode_utf16().chain([0]) {
            b.extend_from_slice(&u.to_le_bytes());
        }
    }
    b.extend_from_slice(&[0, 0]);
    b
}

/// Only exports may be copied: an existing file directly in
/// `<capture_dir>\Exports` (both resolved, so `..` and links cannot escape).
pub fn export_path_allowed(path: &Path, capture_dir: &Path) -> bool {
    let (Ok(file), Ok(exports)) = (dunce::canonicalize(path), dunce::canonicalize(capture_dir.join("Exports"))) else {
        return false;
    };
    file.is_file() && file.parent() == Some(exports.as_path())
}

#[cfg(windows)]
pub fn copy_files(paths: &[PathBuf]) -> anyhow::Result<()> {
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY};

    /// Copies `bytes` into a movable global block (owned by the clipboard once set).
    fn global(bytes: &[u8]) -> anyhow::Result<HGLOBAL> {
        // SAFETY: the block is `bytes.len()` long and locked while written.
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).context("GlobalAlloc")?;
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                let _ = GlobalFree(Some(h));
                bail!("GlobalLock failed");
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(h); // Err with NO_ERROR when the lock count reaches 0
            Ok(h)
        }
    }

    /// Sets one format (clipboard must be open); on failure the block is still ours and freed.
    fn set(format: u32, bytes: &[u8]) -> anyhow::Result<()> {
        let h = global(bytes)?;
        // SAFETY: `h` is a valid movable block; on success the clipboard owns it.
        unsafe {
            if let Err(e) = SetClipboardData(format, Some(HANDLE(h.0))) {
                let _ = GlobalFree(Some(h));
                return Err(e).context("SetClipboardData");
            }
        }
        Ok(())
    }

    unsafe {
        let mut opened = OpenClipboard(None);
        for _ in 1..OPEN_TRIES {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(OPEN_RETRY);
            opened = OpenClipboard(None);
        }
        opened.context("the clipboard is in use by another program")?;
        let result = (|| {
            EmptyClipboard().context("EmptyClipboard")?;
            set(CF_HDROP.0 as u32, &drop_files_bytes(paths))?;
            // Paste copies the file instead of moving it out of Exports.
            let effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
            if effect != 0 {
                set(effect, &DROPEFFECT_COPY.0.to_le_bytes())?;
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
pub fn copy_files(_paths: &[PathBuf]) -> anyhow::Result<()> {
    bail!("copying files to the clipboard needs Windows")
}

/// The files on the clipboard (test helper for the round trip).
#[cfg(all(windows, test))]
fn read_dropped_files() -> anyhow::Result<Vec<PathBuf>> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    unsafe {
        OpenClipboard(None)?;
        let h = GetClipboardData(CF_HDROP.0 as u32);
        let out = h.map(|h| {
            let drop = HDROP(h.0);
            (0..DragQueryFileW(drop, u32::MAX, None))
                .map(|i| {
                    let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                    let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
                })
                .collect()
        });
        let _ = CloseClipboard();
        Ok(out?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_after_header(bytes: &[u8]) -> Vec<u16> {
        bytes[20..].as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect()
    }

    #[test]
    fn drop_files_bytes_layout() {
        let b = drop_files_bytes(&[PathBuf::from(r"C:\a.mp4")]);
        assert_eq!(&b[..20], &[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
        let mut want: Vec<u16> = r"C:\a.mp4".encode_utf16().collect();
        want.extend([0, 0]);
        assert_eq!(utf16_after_header(&b), want);
        assert_eq!(b.len(), 20 + 2 * (8 + 1) + 2);
    }

    #[test]
    fn drop_files_bytes_utf16_non_ascii() {
        let p = "C:\\Spiele\\\u{dc}berholt \u{1f3ae}.mp4";
        let b = drop_files_bytes(&[PathBuf::from(p)]);
        let units = utf16_after_header(&b);
        let end = units.iter().position(|&u| u == 0).unwrap();
        assert_eq!(String::from_utf16(&units[..end]).unwrap(), p);
        assert_eq!(&units[end..], &[0, 0], "path NUL, then the list's final NUL");
    }

    #[test]
    fn drop_files_bytes_two_paths() {
        let b = drop_files_bytes(&[PathBuf::from(r"C:\a"), PathBuf::from(r"D:\b")]);
        let s = String::from_utf16(&utf16_after_header(&b)).unwrap();
        assert_eq!(s, "C:\\a\0D:\\b\0\0");
    }

    #[test]
    fn export_path_check() {
        let dir = tempfile::tempdir().unwrap();
        let cap = dir.path().join("cap");
        let exports = cap.join("Exports");
        std::fs::create_dir_all(&exports).unwrap();
        std::fs::create_dir_all(cap.join("Exports2")).unwrap();
        std::fs::write(exports.join("a.mp4"), b"x").unwrap();
        std::fs::write(cap.join("a.mp4"), b"x").unwrap();
        std::fs::write(cap.join("Exports2").join("a.mp4"), b"x").unwrap();
        std::fs::create_dir_all(exports.join("sub")).unwrap();

        assert!(export_path_allowed(&exports.join("a.mp4"), &cap));
        assert!(!export_path_allowed(&cap.join("a.mp4"), &cap), "clip folder itself");
        assert!(!export_path_allowed(&cap.join("Exports2").join("a.mp4"), &cap), "look-alike folder");
        assert!(!export_path_allowed(&exports.join("..").join("a.mp4"), &cap), "dot-dot");
        assert!(!export_path_allowed(&exports.join("missing.mp4"), &cap), "missing file");
        assert!(!export_path_allowed(&exports.join("sub"), &cap), "a directory");
        assert!(!export_path_allowed(&exports.join("a.mp4"), &dir.path().join("nope")), "no capture dir");
    }

    /// Touches the real clipboard: run by hand (`cargo test clipboard -- --ignored`).
    #[test]
    #[ignore]
    fn copy_files_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("Clip \u{dc}.mp4");
        std::fs::write(&f, b"x").unwrap();
        copy_files(std::slice::from_ref(&f)).unwrap();
        assert_eq!(read_dropped_files().unwrap(), vec![f]);
    }
}
