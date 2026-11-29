# Share by copying the exported clip to the clipboard — design (short)

Date: 2026-11-29 · Status: draft for approval

## Intent

Friends should be able to watch a clip right in Discord. Discord plays any
uploaded mp4 inline, and the export presets already fit Discord's size limits,
so the missing step is getting the exported file into Discord quickly: copy it
to the clipboard, paste with Ctrl+V. No hosting (S3 dropped: ongoing cost).

## Goals / non-goals

- Goal: after "Export", the file is on the clipboard like Ctrl+C in Explorer;
  pasting into Discord (DM, channel, group) or any app that accepts pasted
  files attaches it.
- Non-goals: S3 or other hosting, Discord webhook posting (maybe later),
  Steam (its chat takes images only), bulk export copy.
- Anti-goal: the webview being able to put arbitrary files on the clipboard.

## Approaches

- **A. Copy to clipboard (chosen by the user).** Small, works everywhere files paste.
- B. Discord webhook post — one fixed channel, 10 MB on unboosted servers, setup.
- C. Both — B deferred.

## Design

- **Rust `clipboard.rs`**:
  - `drop_files_bytes(paths: &[PathBuf]) -> Vec<u8>`: pure; a `DROPFILES`
    header (pFiles = 20, fWide = 1) followed by UTF-16 paths, each
    NUL-terminated, plus a final NUL. Unit-tested byte layout.
  - `copy_files(paths: &[PathBuf]) -> anyhow::Result<()>` (Windows): opens the
    clipboard (retry ~10 × 50 ms when another app holds it), empties it, sets
    `CF_HDROP` from a movable `GlobalAlloc` block, and sets
    "Preferred DropEffect" = `DROPEFFECT_COPY` so a paste copies, not moves.
    Needs `windows` features `Win32_System_DataExchange`, `Win32_System_Memory`,
    `Win32_System_Ole` (for `CF_HDROP`/`DROPEFFECT_COPY`) — no new crate.
- **Command `copy_file_to_clipboard(path: String)`** *(my call)*: only accepts an
  existing file inside `<capture_dir>\Exports` (where exports go); anything
  else is an error. Runs on a blocking thread.
- **UI (ClipView → Share)** *(my call)*: after a successful export the file is
  copied automatically and the result line reads
  "Copied – paste it in Discord with Ctrl+V", with buttons "Copy again" and
  "Show in folder". If copying fails, the export still counts: show
  "Exported, but could not copy: <reason>" with "Copy again".
- Mock backend: `copy_file_to_clipboard` resolves.
- `docs/VERIFY.md`: paste into a Discord DM → plays inline; paste into Explorer → a copy appears.

## Left to the builder

- Exact retry timing, error wording beyond the above, button styling.
