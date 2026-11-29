# Share via Clipboard Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** After an export the file is on the Windows clipboard (like Ctrl+C in Explorer), ready to paste into Discord.

**Architecture:** A small `clipboard.rs` builds a `CF_HDROP` block (pure, tested) and puts it on the clipboard via the `windows` crate; a Tauri command restricted to `<capture_dir>\Exports` exposes it; ClipView's Share panel copies right after a successful export.

**Tech Stack:** Rust (`windows` 0.62), React + TypeScript (vitest).

**Spec:** `docs/superpowers/specs/2026-11-29-share-copy-to-clipboard-design.md`

Paths relative to `clipvault/`. Rust: `cd src-tauri && cargo test <filter>`; frontend: `npx tsc --noEmit && npx vitest run`; keep `cargo clippy --all-targets -- -D warnings` clean.

## Global Constraints

- No new crates; only new `windows` features (`Win32_System_DataExchange`, `Win32_System_Memory`, `Win32_System_Ole`, `Win32_UI_Shell` if `DROPFILES` lives there).
- The command copies only existing files inside `<capture_dir>\Exports`.
- Copy failure never fails the export.
- UI copy: "Copied – paste it in Discord with Ctrl+V"; failure: "Exported, but could not copy: <reason>"; buttons "Copy again", "Show in folder".

## Review Focus

- Paths with non-ASCII characters (game names, user folders) must round-trip in the `CF_HDROP` block. → Task 1 test `drop_files_bytes_utf16_non_ascii`.
- `..` segments or a sibling folder named like `Exports2` must not pass the path check. → Task 1 test `export_path_check`.
- Another app holding the clipboard: copy retries, then reports an error instead of hanging. → Task 1 (bounded retry; error text), checked manually.
- A paste must copy, not move, the exported file (Explorer honours Preferred DropEffect). → Task 1 sets `DROPEFFECT_COPY`; VERIFY step.
- Export succeeds but copy fails: the result still shows the file and "Show in folder". → Task 3 test `share_status_texts`.

---

### Task 1: `clipboard.rs`

**Files:** Create `src-tauri/src/clipboard.rs`; modify `src-tauri/src/lib.rs` (`pub mod clipboard;`), `src-tauri/Cargo.toml` (features).

**Interfaces — Produces:**
```rust
pub fn drop_files_bytes(paths: &[PathBuf]) -> Vec<u8>;            // DROPFILES{pFiles:20, pt:0,0, fNC:0, fWide:1} + UTF-16LE paths, each NUL-terminated, + final NUL
pub fn export_path_allowed(path: &Path, capture_dir: &Path) -> bool; // canonical path is an existing file whose parent is canonical <capture_dir>\Exports
pub fn copy_files(paths: &[PathBuf]) -> anyhow::Result<()>;        // OpenClipboard (10 × 50 ms retry), EmptyClipboard, SetClipboardData(CF_HDROP), "Preferred DropEffect"=DROPEFFECT_COPY (u32 LE), CloseClipboard always
```

- [ ] **Step 1: Failing tests:** `drop_files_bytes_layout` (one ASCII path `C:\a.mp4`: first 20 bytes = `20,0,0,0, 0..0 (8 bytes), 0,0,0,0, 1,0,0,0`; then `C:\a.mp4` as UTF-16LE, `0,0`, final `0,0`; total `20 + 2*(8+1) + 2`); `drop_files_bytes_utf16_non_ascii` (`C:\Spiele\Überholt 🎮.mp4` decodes back from bytes 20.. as UTF-16 to the same string); `export_path_check` (tempdir: `cap\Exports\a.mp4` true; `cap\a.mp4` false; `cap\Exports2\a.mp4` false; `cap\Exports\..\a.mp4` false; missing file false; a directory false). `#[ignore]` test `copy_files_roundtrip` that copies a temp file and reads it back with `DragQueryFileW`.
- [ ] **Step 2: Run** `cargo test clipboard` — FAIL (missing items).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test clipboard` and `cargo test clipboard -- --ignored` (touches the real clipboard; run once locally) — PASS; clippy clean.
- [ ] **Step 5: Commit** `feat(share): put files on the Windows clipboard`.

### Task 2: Command, API, mock

**Files:** `src-tauri/src/commands.rs` (new command near `export_clip`), `src-tauri/src/lib.rs` (register), `src/api.ts` (`copyFileToClipboard(path: string): Promise<void>`), `src/mock/backend.ts` (`copy_file_to_clipboard` resolves). Check `tests/security_config_it.rs` still passes (it pins plugin permissions, not app commands).

**Interfaces — Consumes:** Task 1. **Produces:** `#[tauri::command] async fn copy_file_to_clipboard(core, path: String) -> Result<(), String>` — error "Only exported clips can be copied" when `export_path_allowed` is false; otherwise `copy_files` on a blocking thread.

- [ ] **Step 1:** Implement (thin glue over tested Task 1 functions; no separate unit test).
- [ ] **Step 2: Run** `cargo test --no-fail-fast` and `npx tsc --noEmit` — PASS.
- [ ] **Step 3: Commit** `feat(share): copy_file_to_clipboard command`.

### Task 3: Share panel

**Files:** create `src/lib/share.ts` + `src/lib/share.test.ts`; modify `src/pages/ClipView.tsx` (`doShare` ~`:400`, result block ~`:1013`); `docs/VERIFY.md` (new section 12).

**Interfaces — Produces:** `export type CopyState = "copying" | "copied" | { error: string }`; `export function shareStatusText(s: CopyState): string` → "Copying…", "Copied – paste it in Discord with Ctrl+V", "Exported, but could not copy: <error>".

- [ ] **Step 1: Failing test** `share_status_texts` in `share.test.ts` for the three states.
- [ ] **Step 2: Run** `npx vitest run src/lib/share.test.ts` — FAIL.
- [ ] **Step 3: Implement** helper; in `doShare`, after `setShared(path)` call `copy(path)` which sets `CopyState` and awaits `api.copyFileToClipboard`; result block shows file name, status text, "Copy again" (re-runs `copy`), "Show in folder".
- [ ] **Step 4: Run** `npx tsc --noEmit && npx vitest run` — PASS; check in the browser preview (`?mock`): export shows "Copied – …" and both buttons.
- [ ] **Step 5:** VERIFY.md section 12: export with Discord preset → Ctrl+V in a Discord DM attaches and plays inline; Ctrl+V in an Explorer folder creates a copy, original stays in Exports.
- [ ] **Step 6: Commit** `feat(share): copy exported clip to the clipboard`.
