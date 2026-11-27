# SweetPad v1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A native Windows notepad (Rust + GPUI) that opens in under 300 ms, never loses text, has tabs, recents, per-note passwords, themes with plugins, and updates itself from GitHub Releases.

**Architecture:** A GPUI-free, network-free core crate (`sweetpad-core`) holds every piece of logic that can be tested with plain `#[test]` (buffer, undo, storage, crypto, themes, plugins, update verification). The GPUI app crate (`sweetpad-app`) holds views, the editor element and the glue (autosave, session, updater HTTP). A small `xtask` crate signs releases in CI.

**Tech Stack:** Rust 2024, GPUI + `gpui_platform` from Zed main rev `96362135eb98a011ac17b56a5c90cf77f9f597f1`, serde/serde_json/toml, ulid, unicode-segmentation, argon2 + chacha20poly1305 + zeroize, sha2 + ed25519-dalek + base64, semver, ureq (rustls), windows-sys, winresource, NSIS, GitHub Actions.

**Spec:** `docs/specs/sweetpad-v1/design.md` (read it before any task).

## Global Constraints

- GPUI from git, pinned: `rev = "96362135eb98a011ac17b56a5c90cf77f9f597f1"` in all three places (`gpui`, `gpui_platform`, dev `gpui` with `test-support`), plus `[patch.crates-io] async-task = { git = "https://github.com/smol-rs/async-task", rev = "41fd3359c75e221bd8b187a8ee361aa309c1714c" }`. Never an unpinned branch.
- Use the git-main flavor only: `gpui_platform::application()`, `FocusHandle::focus(window, cx)`.
- Windows 10/11 x64 only for v1; Windows-only code behind `#[cfg(windows)]`.
- `sweetpad-core` must not depend on `gpui` or any network crate.
- Data root `%APPDATA%\SweetPad\` (`dirs::data_dir().join("SweetPad")`), overridable with `--data-dir <path>`.
- Autosave debounce **500 ms**; trash retention **30 days**; title max **60 chars**; open limit **10 MB**; binary sniff **first 8192 bytes** contain `\0`; Tab inserts **4 spaces**; undo group idle **1000 ms**; default font **Consolas 14 px**, zoom range **8–48 px**.
- Argon2id production params **m = 65536 KiB, t = 3, p = 1**; salt 16 bytes; XChaCha20-Poly1305 nonce 24 bytes.
- Update URL `https://github.com/NathanGdS/sweetpad/releases/latest/download/latest.json`; downloads only from `https://github.com/NathanGdS/sweetpad/releases/download/`; platform key `windows-x86_64`.
- Release assets: `sweetpad-<ver>-windows-amd64-setup.exe`, `sweetpad-<ver>-windows-amd64.exe`, `latest.json`.
- Never log note text or passwords.
- UI copy in English, sentence case.
- Git: Conventional Commits, one logical change per commit, branch per PR (`feature/*`, `fix/*`, `docs/*`), PRs merged with a merge commit after CI is green. **Never add `Co-Authored-By`.**
- "Done" for any task: `make lint` and `make test` green; for app tasks also `make build`.

## Review Focus

1. **Disk write fails or the file is locked** (antivirus/indexer holds `index.json` during rename, disk full, read-only folder): the text must stay in memory, the status bar must say "Not saved", and the write must be retried until it succeeds. Pinned by Task 3 (`atomic_write_retries_while_target_is_locked`, `writer_reports_and_clears_failures`) and Task 27 (`failed_save_is_shown_and_retried`).
2. **Crash in the middle of protecting a note** (`.spad` written but `.txt` not yet wiped, or the reverse order): the note must never be lost or left in plaintext. Order is write `.spad` → update index → wipe `.txt`; on load a stray `.txt` next to a `.spad` is wiped. Pinned by Task 5 (`load_prefers_sealed_and_wipes_stray_plain`) and Task 34.
3. **Huge or odd text** (a 5 MB paste, a 200k-char line with no newline, emoji/ZWJ sequences, CRLF files): editing stays responsive, the caret never lands inside a grapheme, and a CRLF file saves back as CRLF. Pinned by Task 8 (`grapheme_boundaries`, `crlf_normalized_on_load`), Task 7 (`crlf_round_trip`) and Task 18 (`long_single_line_lays_out_once`).
4. **Two SweetPad processes at once** (double-click twice, updater relaunch while the old one is closing): never two writers on the same data dir. Pinned by Task 29 (`second_instance_signals_first`) and the installer's wait-for-PID in Task 38.
5. **Malicious or broken release/plugin files** (manifest pointing to another host, wrong signature, crafted `.spad` header with huge Argon2 params, plugin theme path `../../x`): refuse safely, no crash, no huge allocation. Pinned by Task 15 (`rejects_foreign_download_url`), Task 14 (`rejects_oversized_kdf_params`) and Task 13 (`rejects_theme_path_escaping_plugin_dir`).

---

## Delivery map (PRs)

| PR | Branch | Tasks |
|---|---|---|
| — | `main` (initial commits) | 0 |
| 1 | `feature/bootstrap` | 1–2 |
| 2 | `feature/core-store` | 3–7 |
| 3 | `feature/core-buffer` | 8–11 |
| 4 | `feature/core-themes-plugins` | 12–13 |
| 5 | `feature/core-crypto` | 14 |
| 6 | `feature/core-update` | 15–16 |
| 7 | `feature/editor` | 17–21 |
| 8 | `feature/workspace` | 22–26 |
| 9 | `feature/persistence` | 27–29 |
| 10 | `feature/find-zoom` | 30–31 |
| 11 | `feature/save-to-path` | 32 |
| 12 | `feature/themes-ui` | 33 |
| 13 | `feature/protected-notes` | 34–35 |
| 14 | `feature/auto-update` | 36–38 |
| 15 | `feature/release` | 39 |
| 16 | `docs/readme` | 40 |
| — | first release | 41 (needs Nathan's ok) |

Each PR: branch from up-to-date `main`, one commit per task (more if a task has independent parts), push, `gh pr create`, wait for CI green, `gh pr merge --merge --delete-branch`, pull `main`.

---

### Task 0: Repository basics (direct to `main`)

**Files:**
- Create: `.gitignore` (`/target`, `*.exe` outside `installer/`, `/dist-release`, `.superpowers/`, `*.tmp`), `.gitattributes` (`* text=auto eol=lf`, `*.ico binary`, `*.png binary`), `README.md` (one-paragraph stub), `AGENTS.md` (project rules: stack, commands, constraints above, specs live in `docs/specs/<title>/`), `CLAUDE.md` (`@AGENTS.md` only).
- Already written: `docs/specs/sweetpad-v1/design.md`, `docs/specs/sweetpad-v1/plan.md`.
- Local only: add `.status/` to `.git/info/exclude`.

- [ ] **Step 1:** Write the files above.
- [ ] **Step 2:** Commit `chore: repository basics`, then commit `docs(specs): sweetpad v1 design and plan`.
- [ ] **Step 3:** `git push -u origin main`. Expected: both commits on `origin/main`.

---

### Task 1: Cargo workspace, hello window, version stamp

**Files:**
- Create: `Cargo.toml` (workspace: `members = ["crates/*", "xtask"]`, `resolver = "3"`, `[workspace.package] edition = "2024"`, `[workspace.dependencies]` for every shared crate, the async-task patch, `[profile.release] lto = "thin", codegen-units = 1, strip = true`, `[profile.dev.package.argon2] opt-level = 3`).
- Create: `rust-toolchain.toml` (`channel = "stable"`, components `rustfmt`, `clippy`).
- Create: `crates/sweetpad-core/{Cargo.toml,src/lib.rs}` (empty modules declared as tasks add them).
- Create: `crates/sweetpad-app/{Cargo.toml,build.rs,src/main.rs,src/lib.rs}`; binary name `sweetpad`; `#![windows_subsystem = "windows"]` in release builds only (`cfg_attr(not(debug_assertions), ...)`).
- Create: `xtask/{Cargo.toml,src/main.rs}` (prints usage for now).

**Interfaces:**
- Produces: `sweetpad_app::VERSION: &str` (from `env!("SWEETPAD_VERSION")`), `sweetpad_app::run(opts: Options)`, `pub struct Options { pub data_dir: Option<PathBuf>, pub measure_startup: bool, pub exit_after_first_frame: bool }`, `Options::parse(args: impl Iterator<Item = String>) -> Options`.
- `build.rs`: `SWEETPAD_VERSION` env or `"0.0.0"`; emits `cargo:rustc-env=SWEETPAD_VERSION=…` and `cargo:rerun-if-env-changed=SWEETPAD_VERSION`.

- [ ] **Step 1: Write failing tests** in `crates/sweetpad-app/src/lib.rs`:

```rust
#[test] fn version_defaults_to_dev() { assert_eq!(VERSION, "0.0.0"); }
#[test] fn parses_flags() {
    let o = Options::parse(["sweetpad", "--data-dir", "C:\\x", "--measure-startup", "--exit-after-first-frame"].map(String::from).into_iter());
    assert_eq!(o.data_dir, Some(PathBuf::from("C:\\x")));
    assert!(o.measure_startup && o.exit_after_first_frame);
}
#[test] fn unknown_flags_are_ignored() { assert_eq!(Options::parse(["sweetpad", "--nope"].map(String::from).into_iter()), Options::default()); }

#[gpui::test] fn opens_root_window(cx: &mut gpui::TestAppContext) {
    let window = cx.add_window(|_, _| HelloView);
    window.update(cx, |_, _, _| {}).unwrap();
}
```

- [ ] **Step 2:** `cargo test --workspace` → FAIL (items missing). Note: first build compiles GPUI (several minutes). If the antivirus blocks the test binary ("Access denied"), stop and add a `scripts/cargotest.sh` wrapper modeled on npa's `scripts/gotest.sh`.
- [ ] **Step 3:** Implement `Options::parse`, `VERSION`, `run()` opening one 900×600 window titled "SweetPad" rendering `HelloView` (placeholder text), `main()` calling `run(Options::parse(std::env::args()))`.
- [ ] **Step 4:** `cargo test --workspace` → PASS; `cargo run -p sweetpad-app` shows the window.
- [ ] **Step 5:** Commit `build: cargo workspace with gpui app skeleton`.

### Task 2: Makefile and CI

**Files:**
- Create: `Makefile` with targets `dev` (`cargo run -p sweetpad-app`), `build` (`cargo build --release -p sweetpad-app` → `target/release/sweetpad.exe`), `run` (build then run), `test` (`test-core test-app test-scripts`), `test-core` (`cargo test -p sweetpad-core`), `test-app` (`cargo test -p sweetpad-app`), `test-scripts` (`$(BASH) scripts/release_test.sh`, a no-op guard until Task 39 creates it), `lint` (`cargo fmt --all --check` + `cargo clippy --workspace --all-targets -- -D warnings`), `fmt`, `installer`, `measure`, `release`, `clean`. Same Git Bash detection lines as nahshot's Makefile.
- Create: `.github/workflows/ci.yml`: on `pull_request` and `push` to `main` (ignore `**/*.md`, `docs/**`), `concurrency` cancel-in-progress, **one** job on `windows-latest`: checkout, `dtolnay/rust-toolchain@stable` (clippy, rustfmt), `Swatinem/rust-cache@v2` (`save-if: github.ref == 'refs/heads/main'`), fmt check, clippy, `cargo test --workspace`, release script tests. Env `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`. (One job, not two: shared build, half the Windows minutes on a private repo.)

- [ ] **Step 1:** Write both files.
- [ ] **Step 2:** `make lint && make test` → green locally.
- [ ] **Step 3:** Commit `build: makefile with common commands`, commit `ci: lint and test on windows`.
- [ ] **Step 4:** Push branch, open PR 1, wait for CI green (first run is slow: cold GPUI build), merge.

---

### Task 3: Atomic writes and the disk writer

**Files:**
- Create: `crates/sweetpad-core/src/fsio.rs`, `crates/sweetpad-core/src/writer.rs`

**Interfaces:**
- Produces:
  - `fsio::atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()>` — creates parent dirs, writes `<name>.tmp` in the same dir, `sync_all`, renames over target; on `PermissionDenied` retries the rename up to 10 times with 25 ms × attempt backoff.
  - `fsio::read_json_or_default<T: DeserializeOwned + Default>(path: &Path) -> T` — missing → default; unparseable → renames file to `<name>.corrupt` (replacing an older one), `log::warn!`, default.
  - `fsio::write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()>` (pretty JSON via `atomic_write`).
  - `writer::DiskWriter` (`Clone`, `Send`, `Sync`): `spawn() -> DiskWriter`; `write(&self, path: PathBuf, bytes: Vec<u8>)`; `remove(&self, path: PathBuf)`; `wipe_and_remove(&self, path: PathBuf)` (overwrite with zeros, `sync_all`, delete); `rename(&self, from: PathBuf, to: PathBuf)`; `flush(&self, timeout: Duration) -> bool`; `failures(&self) -> Vec<(PathBuf, String)>`.
  - Writer semantics: one thread, FIFO; a `write` for a path whose previous `write` has not started yet replaces those bytes in place (coalescing, order kept); a failed op is retried 3× (100 ms apart) then recorded in `failures`; a later successful op on that path clears its failure; ops on missing files for `remove`/`wipe_and_remove` succeed silently.

- [ ] **Step 1: Write failing tests** (temp dirs via `tempfile`):

```rust
#[test] fn atomic_write_creates_dirs_and_leaves_no_tmp() // write a/b/c.json → content equal, no *.tmp in a/b
#[test] fn atomic_write_replaces_existing()
#[cfg(windows)] #[test] fn atomic_write_retries_while_target_is_locked()
    // open target with OpenOptionsExt::share_mode(0), thread drops it after 60 ms; atomic_write returns Ok and content is new
#[test] fn corrupt_json_is_quarantined() // write "{" → read_json_or_default::<Settings-like>() == default, "<name>.corrupt" exists
#[test] fn missing_json_gives_default()
#[test] fn writer_applies_ops_in_order() // write A, rename A→B, write A again → B has v1, A has v2 after flush
#[test] fn writer_coalesces_pending_writes() // 100 writes to same path then flush → final content is the last one
#[test] fn writer_reports_and_clears_failures() // write into a path whose parent is a *file* → failures() has it; remove the blocker, write again → failures() empty
#[test] fn wipe_and_remove_deletes_file()
#[test] fn flush_times_out_returns_false() // blocked op (locked file held 500 ms, timeout 50 ms) → false
```

- [ ] **Step 2:** `cargo test -p sweetpad-core fsio writer` → FAIL.
- [ ] **Step 3:** Implement. Writer: `std::thread` + `Mutex<VecDeque<Op>>` + `Condvar`; `flush` waits on "queue empty and idle".
- [ ] **Step 4:** Tests PASS.
- [ ] **Step 5:** Commit `feat(core): atomic file writes and serialized disk writer`.

### Task 4: Note ids, titles and the index

**Files:**
- Create: `crates/sweetpad-core/src/{ids.rs,note.rs,index.rs}`

**Interfaces:**
- Produces:
  - `ids::NoteId` (`Clone, Debug, PartialEq, Eq, Hash, Ord, Serialize, Deserialize` transparent string): `NoteId::generate() -> NoteId` (ULID string, 26 chars), `NoteId::parse(s: &str) -> Option<NoteId>` (valid ULID only), `as_str()`.
  - `note::title_from_content(content: &str) -> String` — first line with non-whitespace, trimmed, first 60 **chars**; `"Untitled"` otherwise.
  - `note::LineEnding { Lf, Crlf }` (serde lowercase, default `Crlf`).
  - `index::FileStamp { mtime_ms: i64, len: u64 }`.
  - `index::NoteMeta { id: NoteId, created: i64, updated: i64, protected: bool, title: Option<String>, linked_path: Option<PathBuf>, line_ending: LineEnding, file_stamp: Option<FileStamp>, file_dirty: bool }` (times are unix ms; `#[serde(default)]` on optional fields).
  - `index::Index { notes: Vec<NoteMeta> }` serialized as `{"version":1,"notes":[…]}`: `get(&self, &NoteId) -> Option<&NoteMeta>`, `get_mut`, `upsert(&mut self, NoteMeta)`, `remove(&mut self, &NoteId) -> Option<NoteMeta>`, `recents(&self) -> Vec<&NoteMeta>` (by `updated` desc, ties by id desc), `find_by_linked_path(&self, &Path) -> Option<&NoteMeta>` (case-insensitive on Windows).

- [ ] **Step 1: Write failing tests** (table-driven for titles):

```rust
// title_from_content cases:
// "" → "Untitled"; "\n\n  \n" → "Untitled"; "  hello \nworld" → "hello"; "\n\nsecond" → "second";
// "é".repeat(80) → "é".repeat(60); "🙂 hi" → "🙂 hi"
#[test] fn note_ids_are_unique_and_sortable() // 1000 ids unique; later id > earlier id after 2 ms sleep
#[test] fn parse_rejects_garbage() // NoteId::parse("../x") == None
#[test] fn recents_sorted_by_updated_desc()
#[test] fn upsert_replaces_by_id()
#[test] fn linked_path_lookup_ignores_case() // cfg(windows): "C:\\A\\x.txt" finds "c:\\a\\X.TXT"
#[test] fn index_json_round_trip_and_version_field()
#[test] fn protected_meta_serializes_without_title() // title None → no "title" key emitted (skip_serializing_if)
```

- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(core): note ids, titles and index`.

### Task 5: Note store and trash

**Files:**
- Create: `crates/sweetpad-core/src/store.rs`

**Interfaces:**
- Consumes: Task 3 `fsio`, `DiskWriter`; Task 4 `Index`, `NoteId`, `title_from_content`.
- Produces:
  - `pub const TRASH_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;`
  - `Store { root: PathBuf }` (`Clone`): `new(root) -> Store`, `default_root() -> PathBuf`, path helpers `notes_dir()`, `trash_dir()`, `plugins_dir()`, `logs_dir()`, `settings_path()`, `session_path()`, `index_path()`, `plain_path(&NoteId)` (`notes/<id>.txt`), `sealed_path(&NoteId)` (`notes/<id>.spad`).
  - `load_index(&self) -> Index` — reads `index.json`; if missing/corrupt and `notes/` has files → `rebuild_index()`; then reconciles: for every id with both `.txt` and `.spad`, wipes the `.txt` synchronously and marks `protected = true, title = None`.
  - `rebuild_index(&self) -> Index` — scans `notes/`: `.txt` → title from content, `.spad` → protected; created/updated from file times; skips names that are not valid ids.
  - `read_plain(&self, &NoteId) -> io::Result<String>`, `read_sealed(&self, &NoteId) -> io::Result<Vec<u8>>` (sync reads; app calls them off the main thread).
  - `trash_path(&self, id: &NoteId, ext: &str, now_ms: i64) -> PathBuf` → `trash/<id>.<now_ms>.<ext>`.
  - `purge_trash(&self, now_ms: i64) -> io::Result<usize>` — deletes trash files whose `<deleted_at>` is older than `TRASH_RETENTION_MS`; ignores unparseable names and future timestamps; returns count deleted.
  - Writes go through `DiskWriter` (the app enqueues `writer.write(store.plain_path(id), bytes)` etc.); `Store` has no write methods of its own except the reconcile wipe above.

- [ ] **Step 1: Write failing tests:**

```rust
#[test] fn rebuild_index_from_notes_dir() // 2 .txt + 1 .spad + "junk.txt" → 3 metas, spad one protected with title None
#[test] fn load_index_rebuilds_when_missing()
#[test] fn load_prefers_sealed_and_wipes_stray_plain() // both <id>.txt and <id>.spad → .txt gone, meta.protected
#[test] fn trash_path_encodes_deletion_time() // ends with "<id>.1700000000000.txt"
#[test] fn purge_trash_deletes_only_expired()
    // files deleted at now-31d, now-29d, now+1d, "garbage.txt" → purge(now) == 1; others remain
```

- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): note store with trash retention`.

### Task 6: Settings and session

**Files:**
- Create: `crates/sweetpad-core/src/{settings.rs,session.rs}`

**Interfaces:**
- Produces:
  - `Settings { theme: Option<String>, font_family: String, font_size: f32, word_wrap: bool, sidebar_open: bool, check_updates: bool }`, `#[serde(default)]`; defaults `None, "Consolas", 14.0, true, true, true`; `pub const MIN_FONT_SIZE: f32 = 8.0; pub const MAX_FONT_SIZE: f32 = 48.0;` `Settings::clamped(self) -> Settings` (font size into range, empty font family → "Consolas").
  - `Session { tabs: Vec<TabState>, active: Option<usize>, window: Option<WindowState> }`, `TabState { note: NoteId, anchor: usize, head: usize, scroll_y: f32 }`, `WindowState { x: f32, y: f32, width: f32, height: f32, maximized: bool }`; `Session::sanitize(&mut self, index: &Index)` drops tabs whose note is not in the index or duplicated, clamps `active` (None when no tabs), drops `window` with width/height < 200.

- [ ] **Step 1: Failing tests:** `settings_defaults`, `settings_partial_json_fills_defaults` (`{"font_size":20}` → others default), `settings_clamped` (2.0 → 8.0, 99.0 → 48.0), `session_sanitize_drops_missing_and_duplicates`, `session_sanitize_clamps_active`, `session_round_trip`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): settings and session state`.

### Task 7: Reading and writing external text files

**Files:**
- Create: `crates/sweetpad-core/src/textfile.rs`

**Interfaces:**
- Consumes: `fsio::atomic_write`, `FileStamp`, `LineEnding`.
- Produces:
  - `pub const MAX_OPEN_BYTES: u64 = 10 * 1024 * 1024;`
  - `TextFile { content: String /* LF only */, line_ending: LineEnding, stamp: FileStamp }`
  - `OpenError { TooLarge { len: u64 }, Binary, Io(io::Error) }` (+ `Display` with user-facing copy: "This file is larger than 10 MB.", "This looks like a binary file, not text.").
  - `read_text_file(path: &Path) -> Result<TextFile, OpenError>` — size check first; NUL in first 8192 bytes → `Binary`; strip UTF-8 BOM; lossy UTF-8; detect CRLF if the first line break is `\r\n`; normalize `\r\n` and lone `\r` to `\n`.
  - `write_text_file(path: &Path, content: &str, line_ending: LineEnding) -> io::Result<FileStamp>` — converts `\n` → `\r\n` when `Crlf`; atomic write; returns stamp read back.
  - `file_stamp(path: &Path) -> io::Result<FileStamp>`; `changed_on_disk(path: &Path, known: &FileStamp) -> bool` (missing file → false; it is handled as "deleted").

- [ ] **Step 1: Failing tests:** `reads_utf8_with_bom`, `invalid_utf8_is_replaced`, `rejects_large_file` (sparse 10 MB + 1 file → `TooLarge`), `rejects_binary`, `crlf_round_trip` (read "a\r\nb\r\n" → content "a\nb\n", Crlf; write back → identical bytes), `lf_file_stays_lf`, `detects_external_change` (stamp, rewrite with different length → true).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): external text file read and write`. Push, PR 2, CI green, merge.

---

### Task 8: Text buffer

**Files:**
- Create: `crates/sweetpad-core/src/buffer.rs`

**Interfaces:**
- Produces:
  - `Point { line: usize, column: usize }` (column in bytes).
  - `Edit { range: Range<usize> /* replaced range in the old text */, old_text: String, new_text: String }` with `inverse(&self) -> Edit`.
  - `Buffer` (`Clone`): `new(text: &str) -> Buffer` (normalizes `\r\n`/`\r` → `\n`), `text(&self) -> &str`, `len`, `is_empty`, `line_count(&self) -> usize` (≥ 1), `line_range(&self, line: usize) -> Range<usize>` (without `\n`), `offset_to_point`, `point_to_offset(&self, Point) -> usize` (clamped to line end), `clip(&self, offset: usize) -> usize` (≤ len, floored to a char boundary), `slice(&self, Range<usize>) -> &str`, `replace(&mut self, range: Range<usize>, text: &str) -> Edit` (normalizes newlines in `text`; maintains `line_starts`), `apply(&mut self, edit: &Edit)`, `prev_grapheme(&self, offset) -> usize`, `next_grapheme(&self, offset) -> usize` (unicode-segmentation, extended), `prev_word_start(&self, offset) -> usize`, `next_word_end(&self, offset) -> usize` (word chars: `char::is_alphanumeric() || '_'`; skip non-word run first, then the word), `word_range_at(&self, offset) -> Range<usize>`, `offset_to_utf16(&self, offset) -> usize`, `offset_from_utf16(&self, utf16: usize) -> usize`.

- [ ] **Step 1: Failing tests** (table-driven where possible):

```rust
#[test] fn crlf_normalized_on_load() // Buffer::new("a\r\nb\rc").text() == "a\nb\nc"
#[test] fn line_ranges_and_points() // "ab\n\ncd" → 3 lines; line_range(1)==3..3; offset_to_point(4)==Point{line:2,column:0}
#[test] fn replace_updates_lines_and_returns_edit() // replace(1..4,"X\nY") on "ab\ncd" → "aX\nYd", edit.old_text=="b\nc"
#[test] fn inverse_edit_restores_text()
#[test] fn grapheme_boundaries() // "a👨‍👩‍👧b": next_grapheme(1) == 1 + len of family emoji; prev from end of emoji == 1
#[test] fn word_motions() // "foo bar_baz, qux": next_word_end(0)==3, next_word_end(3)==11, prev_word_start(16)==13, prev_word_start(13)==4
#[test] fn utf16_conversions() // "e🙂漢": offset_to_utf16(5)==3, offset_from_utf16(3)==5, offset_from_utf16(99)==len
#[test] fn clip_floors_to_char_boundary() // "é" clip(1)==0, clip(9)==2
```

  Plus a property test (`proptest` dev-dep): random sequences of `replace` on valid ranges match a `String` model, and `line_count == text.matches('\n').count() + 1` after each step (`random_edits_match_string_model`, 256 cases).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): text buffer with line index`.

### Task 9: Selections and logical motions

**Files:**
- Create: `crates/sweetpad-core/src/selection.rs`

**Interfaces:**
- Produces:
  - `Selection { anchor: usize, head: usize }` (`Copy, Default, PartialEq, Debug`): `caret(offset)`, `range(&self) -> Range<usize>`, `is_empty`, `reversed(&self) -> bool`.
  - `Motion { Left, Right, WordLeft, WordRight, LineStart, LineEnd, DocStart, DocEnd }`.
  - `move_selection(buffer: &Buffer, sel: Selection, motion: Motion, extend: bool) -> Selection` — without `extend`, Left/Right on a non-empty selection collapse to its start/end; `LineStart` toggles between first non-whitespace column and column 0 (smart home).
  - Vertical motions are visual and live in the app (Task 18).

- [ ] **Step 1: Failing tests** (table of `(text, sel, motion, extend, expected)`): collapse left/right, extend right twice, word left across punctuation, smart home toggle on `"    x"`, doc start/end with extend.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): selections and logical motions`.

### Task 10: Undo history

**Files:**
- Create: `crates/sweetpad-core/src/history.rs`

**Interfaces:**
- Consumes: `Buffer`, `Edit`, `Selection`.
- Produces:
  - `EditKind { Insert, Delete, Other }`; `pub const GROUP_IDLE_MS: u64 = 1000; pub const MAX_UNDO: usize = 1000;`
  - `History::default()`; `record(&mut self, edit: Edit, before: Selection, after: Selection, kind: EditKind, now_ms: u64)` — clears redo; merges into the open group when: same kind (Insert/Delete), `now_ms - last ≤ GROUP_IDLE_MS`, contiguous with the previous edit, and (for Insert) not "whitespace typed right after a non-whitespace char"; `Other` always opens a new closed group.
  - `break_group(&mut self)` (called on cursor jumps, focus change, save).
  - `undo(&mut self, buffer: &mut Buffer) -> Option<Selection>`, `redo(&mut self, buffer: &mut Buffer) -> Option<Selection>` — returns the selection to restore.

- [ ] **Step 1: Failing tests:** `typing_a_word_is_one_undo` ("hello" char by char → one undo empties it), `space_after_word_starts_group` ("hi there" → undo leaves "hi"), `idle_gap_splits_group` (gap 1001 ms), `backspaces_group_together`, `paste_is_its_own_group`, `redo_after_undo_and_cleared_by_new_edit`, `undo_restores_selection`, `history_is_capped` (1001 `Other` edits → 1000 undos possible).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): undo and redo with typing groups`.

### Task 11: Find

**Files:**
- Create: `crates/sweetpad-core/src/find.rs`

**Interfaces:**
- Produces: `find_all(haystack: &str, needle: &str, case_sensitive: bool) -> Vec<Range<usize>>` (non-overlapping, left to right, byte ranges into `haystack`; empty needle → empty vec; case-insensitive compares char by char with `char::to_lowercase` sequences so ranges always map to the original text); `next_match(matches: &[Range<usize>], from: usize) -> Option<usize>` and `prev_match(matches, from) -> Option<usize>` (index into `matches`, wrapping around).

- [ ] **Step 1: Failing tests:** `finds_case_insensitive_by_default` ("Foo foo FOO", "foo" → 3), `case_sensitive`, `non_overlapping` ("aaaa","aa" → 2), `unicode_ranges_are_valid` ("ÉCOLE école", "école" insensitive → 2 ranges whose slices equal the originals), `next_and_prev_wrap`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): find matches`. Push, PR 3, CI green, merge.

---

### Task 12: Themes

**Files:**
- Create: `crates/sweetpad-core/src/theme.rs`, `crates/sweetpad-core/themes/{white.toml,dark.toml,dracula.toml}`

**Interfaces:**
- Produces:
  - `Appearance { Light, Dark }`; `Rgba(pub u32)` (`0xRRGGBBAA`), `Rgba::parse(&str) -> Option<Rgba>` for `#rrggbb` / `#rrggbbaa`.
  - `ThemeColors { background, foreground, muted, border, accent, sidebar_background, tab_active_background, tab_inactive_background, editor_selection, editor_cursor, editor_find_match, status_bar_background, danger }` (all `Rgba`). TOML keys under `[colors]`: `background`, `foreground`, `muted`, `border`, `accent`, `sidebar.background`, `tab.active_background`, `tab.inactive_background`, `editor.selection`, `editor.cursor`, `editor.find_match`, `status_bar.background`, `danger`.
  - `Theme { id: String, name: String, appearance: Appearance, colors: ThemeColors }`.
  - `ThemeError { Toml(String), MissingField(&'static str), InvalidColor { key: String, value: String }, InvalidId(String) }` with `Display`.
  - `parse_theme(src: &str) -> Result<Theme, ThemeError>` — `id` must match `^[a-z0-9][a-z0-9-]{0,63}$`; `name`, `appearance` required; missing color keys come from `builtin_for(appearance)`; unknown keys ignored.
  - `builtin_themes() -> Vec<Theme>` (order white, dark, dracula; sources `include_str!`), `builtin_for(Appearance) -> Theme` (white / dark), `BUILTIN_IDS: [&str; 3]`.
  - Dracula colors (official palette): background `#282a36`, foreground `#f8f8f2`, selection `#44475a`, muted (comment) `#6272a4`, accent `#bd93f9`, cursor `#f8f8f2`, find match `#ffb86c66`, danger `#ff5555`, sidebar `#21222c`, tab inactive `#21222c`, tab active `#282a36`, status bar `#191a21`, border `#191a21`.

- [ ] **Step 1: Failing tests:** `builtins_parse_and_have_expected_ids`, `dracula_uses_official_palette` (background == `Rgba(0x282a36ff)`, accent == `Rgba(0xbd93f9ff)`), `missing_colors_fall_back_to_same_appearance`, `invalid_color_names_key` (`"#12"` → `InvalidColor{key:"accent",..}`), `invalid_id_rejected` (`"My Theme"`), `rgba_parse_table`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): theme format and built-in themes`.

### Task 13: Plugin loader

**Files:**
- Create: `crates/sweetpad-core/src/plugins.rs`

**Interfaces:**
- Consumes: `parse_theme`, `Theme`, `BUILTIN_IDS`.
- Produces:
  - `PluginManifest { id: String, name: String, version: String, description: Option<String>, contributes: Contributes }`, `Contributes { themes: Vec<ThemeContribution> }` (`#[serde(default)]`), `ThemeContribution { path: String }`.
  - `LoadedTheme { plugin_id: String, theme: Theme }`; `PluginError { plugin_dir: PathBuf, message: String }`; `PluginScan { plugins: Vec<PluginManifest>, themes: Vec<LoadedTheme>, errors: Vec<PluginError> }`.
  - `scan_plugins(plugins_dir: &Path) -> PluginScan` — missing dir → empty scan; sub-folders in name order; each needs `plugin.toml` with a valid id (same regex as themes) and semver `version`; a theme `path` must be relative with no `..`/root/prefix components and resolve inside the plugin dir; one bad theme does not drop the plugin's other themes; a theme id equal to a built-in or an earlier theme → error + skipped.

- [ ] **Step 1: Failing tests** (temp dirs): `missing_dir_is_empty`, `loads_plugin_themes`, `missing_manifest_is_error`, `invalid_version_is_error`, `rejects_theme_path_escaping_plugin_dir` (`../evil.toml` and `C:\\x.toml`), `bad_theme_keeps_good_siblings`, `theme_id_clash_with_builtin_skipped`, `theme_id_clash_between_plugins_first_wins` (folders `a`, `b`).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): declarative plugin loader for themes`. Push, PR 4, CI green, merge.

---

### Task 14: Protected note crypto

**Files:**
- Create: `crates/sweetpad-core/src/crypto.rs`

**Interfaces:**
- Produces:
  - `KdfParams { m_kib: u32, t: u32, p: u32 }` with `KdfParams::PRODUCTION = { 65536, 3, 1 }` and, under `#[cfg(any(test, feature = "test-kdf"))]`, `KdfParams::FAST = { 64, 1, 1 }` (feature used by app tests).
  - `NoteKey` (opaque; holds `Zeroizing<[u8; 32]>`, salt, params; no `Debug` of the key).
  - `CryptoError { BadFormat, UnsupportedVersion(u8), WrongPasswordOrCorrupt, Kdf(String) }` with user-facing `Display` ("Wrong password." for `WrongPasswordOrCorrupt`).
  - `new_key(password: &str, params: KdfParams) -> Result<NoteKey, CryptoError>` (random salt via `OsRng`).
  - `seal(key: &NoteKey, plaintext: &str) -> Vec<u8>` — layout: `b"SPAD"` | `1u8` | `m_kib` u32 LE | `t` u32 LE | `p` u32 LE | salt 16 | nonce 24 | ciphertext+tag; AAD = all header bytes (through nonce); fresh random nonce each call.
  - `open(password: &str, sealed: &[u8]) -> Result<(String, NoteKey), CryptoError>`; `open_with_key(key: &NoteKey, sealed: &[u8]) -> Result<String, CryptoError>`.
  - Header bounds checked **before** running Argon2: `m_kib ∈ [8, 1_048_576]`, `t ∈ [1, 10]`, `p ∈ [1, 16]`, else `BadFormat`.

- [ ] **Step 1: Failing tests** (use `KdfParams::FAST` except one `#[ignore]`d production-params timing test):

```rust
#[test] fn round_trip()
#[test] fn wrong_password_fails() // → Err(WrongPasswordOrCorrupt)
#[test] fn tampered_ciphertext_fails() // flip last byte
#[test] fn tampered_header_fails()   // flip a salt byte → WrongPasswordOrCorrupt
#[test] fn truncated_or_bad_magic_is_bad_format()
#[test] fn unsupported_version() // byte 4 = 2 → UnsupportedVersion(2)
#[test] fn rejects_oversized_kdf_params() // m_kib = u32::MAX → BadFormat, returns fast (< 100 ms)
#[test] fn each_seal_uses_fresh_nonce() // two seals of same text differ
#[test] fn open_with_key_after_open() // key from open() decrypts a re-seal
#[test] #[ignore] fn production_params_unlock_under_one_second()
```

- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): encrypted format for protected notes`. Push, PR 5, CI green, merge.

---

### Task 15: Update manifest and verification

**Files:**
- Create: `crates/sweetpad-core/src/update.rs`

**Interfaces:**
- Produces:
  - `pub const PLATFORM_KEY: &str = "windows-x86_64"; pub const MANIFEST_URL: &str = "https://github.com/NathanGdS/sweetpad/releases/latest/download/latest.json"; pub const DOWNLOAD_PREFIX: &str = "https://github.com/NathanGdS/sweetpad/releases/download/";`
  - `UpdateManifest { version: String, notes: String, pub_date: String, platforms: BTreeMap<String, PlatformAsset> }`, `PlatformAsset { url: String, sha256: String, signature: String }`.
  - `UpdateError { Manifest(String), NoAssetForPlatform, ForeignUrl(String), ChecksumMismatch, BadSignature }` with `Display`.
  - `parse_manifest(json: &str) -> Result<UpdateManifest, UpdateError>`.
  - `is_newer(current: &str, candidate: &str) -> bool` — false if `current == "0.0.0"` (dev build), if either does not parse, or if `candidate` has a pre-release part.
  - `asset_for_platform(m: &UpdateManifest) -> Result<&PlatformAsset, UpdateError>` — also checks `url` starts with `DOWNLOAD_PREFIX`.
  - `verify_installer(bytes: &[u8], asset: &PlatformAsset, public_key: &[u8; 32]) -> Result<(), UpdateError>` — sha256 hex (case-insensitive) then ed25519 `verify_strict` of base64 `signature` over `bytes`.
  - `sign_bytes(bytes: &[u8], secret: &[u8; 32]) -> String` (base64) — for xtask and tests.
  - `pub const PUBLIC_KEY: [u8; 32]` lives in the app crate (Task 36), not here.

- [ ] **Step 1: Failing tests:** `is_newer_table` (`("0.1.0","0.1.1")→true`, `("0.1.1","0.1.1")→false`, `("0.2.0","0.1.9")→false`, `("0.0.0","9.9.9")→false`, `("0.1.0","0.2.0-beta.1")→false`, `("x","1.0.0")→false`), `parses_manifest`, `missing_platform`, `rejects_foreign_download_url` (`https://evil.example/x.exe`), `verify_ok`, `checksum_mismatch`, `bad_signature_wrong_key`, `bad_signature_garbage_base64`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(core): update manifest parsing and installer verification`.

### Task 16: xtask keygen, sign, manifest

**Files:**
- Modify: `xtask/src/main.rs`, `xtask/Cargo.toml`

**Interfaces:**
- Consumes: `sweetpad_core::update::{sign_bytes, UpdateManifest, PlatformAsset, PLATFORM_KEY}`.
- Produces CLI:
  - `cargo run -p xtask -- keygen --out <dir>` → writes `<dir>/update.key` (base64 32-byte secret) and prints the public key as a Rust array literal and base64. Never prints the secret.
  - `cargo run -p xtask -- sign <file>` → reads secret from env `SWEETPAD_SIGNING_KEY` (base64), prints base64 signature.
  - `cargo run -p xtask -- manifest --version <v> --repo <owner/name> --tag <tag> --setup <path> --signature <b64> --out <path>` → writes `latest.json` with sha256 of the setup file and `url = https://github.com/<repo>/releases/download/<tag>/<setup file name>`.

- [ ] **Step 1: Failing tests** in `xtask` (`#[test]` on pure helpers): `manifest_for_release_has_expected_url_and_sha` (temp setup file "abc" → sha `ba7816bf…`), `sign_then_verify_round_trip` (uses `verify_installer`).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `build(xtask): release signing and manifest commands`. Push, PR 6, CI green, merge.

---

### Task 17: Editor entity, actions and input handler

**Files:**
- Create: `crates/sweetpad-app/src/actions.rs`, `crates/sweetpad-app/src/keymap.rs`, `crates/sweetpad-app/src/editor/mod.rs`

**Interfaces:**
- Consumes: `Buffer`, `Selection`, `move_selection`, `Motion`, `History`, `EditKind`.
- Produces:
  - `actions!(editor, [MoveLeft, MoveRight, MoveUp, MoveDown, MoveWordLeft, MoveWordRight, MoveLineStart, MoveLineEnd, MoveDocStart, MoveDocEnd, PageUp, PageDown, SelectLeft, SelectRight, SelectUp, SelectDown, SelectWordLeft, SelectWordRight, SelectLineStart, SelectLineEnd, SelectDocStart, SelectDocEnd, SelectPageUp, SelectPageDown, SelectAll, Backspace, Delete, DeleteWordLeft, DeleteWordRight, Newline, Tab, Copy, Cut, Paste, Undo, Redo, Confirm, Cancel])`.
  - `keymap::bindings() -> Vec<KeyBinding>` — editor keys in context `"Editor"` (arrows, `ctrl-left/right`, `home/end`, `ctrl-home/end`, `pageup/pagedown`, all with `shift-`, `ctrl-a`, `backspace`, `delete`, `ctrl-backspace`, `ctrl-delete`, `enter`, `tab`, `ctrl-c/x/v`, `ctrl-z`, `ctrl-y`, `ctrl-shift-z`, `escape`→`Cancel`); workspace keys added by later tasks in context `"Workspace"`.
  - `EditorMode { MultiLine, SingleLine, Password }` (`Password` renders `•` and blocks Copy/Cut).
  - `Editor` (implements `Render`, `Focusable`, `EntityInputHandler`, `EventEmitter<EditorEvent>`): `new(mode: EditorMode, text: &str, cx: &mut Context<Self>) -> Editor`, `text(&self) -> &str`, `set_text(&mut self, text: &str, cx)` (resets history), `selection(&self) -> Selection`, `set_selection(&mut self, sel: Selection, cx)`, `replace_selection(&mut self, text: &str, kind: EditKind, cx)`, `set_read_only(&mut self, bool)`.
  - `EditorEvent { Edited, SelectionChanged, Confirm, Cancel }` (`Confirm`/`Cancel` from `Enter`/`Esc` in single-line modes; `Newline` inserts `\n` only in `MultiLine`).
  - All edits go through one private `edit(range, text, kind, window, cx)` that records history, emits `Edited`, calls `cx.notify()`, and — for edits that come from actions rather than from the input handler — `window.notify_text_input_changed(&self.focus_handle)` so the IME sees them.
  - `Tab` inserts 4 spaces (MultiLine only).

- [ ] **Step 1: Failing tests** (`#[gpui::test]`, `cx.add_window_view(|_, cx| Editor::new(EditorMode::MultiLine, "", cx))`, focus the editor, then `cx.simulate_input` / `cx.simulate_keystrokes`):

```rust
#[gpui::test] fn typing_inserts_text(cx)           // simulate_input("hello") → text "hello", caret 5
#[gpui::test] fn enter_inserts_newline_multiline(cx) // "a" enter "b" → "a\nb"
#[gpui::test] fn enter_confirms_single_line(cx)   // emits Confirm, text unchanged
#[gpui::test] fn backspace_and_word_delete(cx)    // "foo bar" ctrl-backspace → "foo "
#[gpui::test] fn shift_arrows_select(cx)          // "abc" home shift-right shift-right → selection 0..2
#[gpui::test] fn tab_inserts_four_spaces(cx)
#[gpui::test] fn undo_redo_keys(cx)               // "hi there" ctrl-z → "hi", ctrl-y → "hi there"
#[gpui::test] fn ime_marked_text_replaced(cx)     // replace_and_mark_text_in_range then replace_text_in_range(None,"漢") → "漢"
#[gpui::test] fn utf16_selection_round_trip(cx)   // same assertions as upstream input example on "e🙂漢"
#[gpui::test] fn password_mode_blocks_copy(cx)    // ctrl-a ctrl-c → clipboard unchanged
```

- [ ] **Step 2:** `cargo test -p sweetpad-app editor` → FAIL.
- [ ] **Step 3:** Implement, using upstream `crates/gpui/examples/input.rs` (rev above) as the reference for the `EntityInputHandler` methods and marked-text handling. Render for now is a plain `div` with the text (the real element is Task 18).
- [ ] **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(editor): editor state, actions and text input`.

### Task 18: Editor element — layout, paint, scrolling, vertical motion

**Files:**
- Create: `crates/sweetpad-app/src/editor/element.rs`, `crates/sweetpad-app/src/editor/layout.rs`
- Modify: `crates/sweetpad-app/src/editor/mod.rs`

**Interfaces:**
- Produces:
  - `EditorStyle { font_family: SharedString, font_size: Pixels, wrap: bool, text: Hsla, selection: Hsla, cursor: Hsla, find_match: Hsla }`; `Editor::set_style(&mut self, EditorStyle, cx)`.
  - `layout::LineLayouts` — cache of `WrappedLine` per logical line keyed by `(line text hash, wrap width, font size, font)`; offscreen line heights estimated as `max(1, ceil(chars × em_advance / wrap_width))` rows; exact for shaped lines. Methods: `invalidate_all()`, `y_for_line(line) -> Pixels`, `line_at_y(y) -> usize`, `total_height() -> Pixels`.
  - `EditorElement` paints only lines intersecting the visible bounds (+1 line margin), selection quads per wrapped row, find-match quads, the caret (2 px wide; blinking not required), and registers `window.handle_input(...)` like the upstream example.
  - `Editor` keeps `scroll: Point<Pixels>` (horizontal only used when wrap is off), handles `on_scroll_wheel`, clamps to content, and `autoscroll_to_cursor()` after edits/motions (caret kept fully visible with one line of margin).
  - `MoveUp/MoveDown/PageUp/PageDown` (+ select variants) move by **visual** rows using the last layout and a sticky `goal_x: Option<Pixels>` (reset by horizontal motions/edits). Page = visible height − one line.
  - `character_index_for_point` and `bounds_for_range` implemented on the wrapped layout.

- [ ] **Step 1: Failing tests:**

```rust
#[gpui::test] fn paints_and_reports_bounds(cx)            // after run_until_parked, last_bounds is Some
#[gpui::test] fn down_moves_by_visual_row_with_wrap(cx)   // narrow window, long line → MoveDown stays in same logical line
#[gpui::test] fn goal_column_is_sticky(cx)                // "long line\nx\nlong line": col 8, down, down → col 8 on line 3
#[gpui::test] fn typing_at_bottom_autoscrolls(cx)         // 200 lines, ctrl-end, type → scroll.y > 0 and caret visible
#[gpui::test] fn wheel_scroll_is_clamped(cx)
#[gpui::test] fn long_single_line_lays_out_once(cx)       // 200_000-char line: two consecutive frames shape it once (cache hit count)
#[gpui::test] fn wrap_off_scrolls_horizontally(cx)
```

- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(editor): wrapped layout, painting and scrolling`.

### Task 19: Editor mouse handling

**Files:**
- Modify: `crates/sweetpad-app/src/editor/{mod.rs,element.rs}`

**Interfaces:**
- Produces: click places caret; drag extends selection (with autoscroll while dragging past the edges); shift+click extends; double-click selects `word_range_at`; triple-click selects the whole logical line including its `\n`; `I-beam` cursor style over text.

- [ ] **Step 1: Failing tests** (`VisualTestContext::simulate_mouse_down/up/move` with `click_count`): `click_places_caret`, `drag_selects`, `shift_click_extends`, `double_click_selects_word`, `triple_click_selects_line`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(editor): mouse selection`.

### Task 20: Clipboard

**Files:**
- Modify: `crates/sweetpad-app/src/editor/mod.rs`

**Interfaces:**
- Produces: `Copy` (selection, or nothing when empty), `Cut` (as `EditKind::Other`), `Paste` (normalizes newlines; in single-line modes newlines become spaces), all through `cx.write_to_clipboard` / `cx.read_from_clipboard`.

- [ ] **Step 1: Failing tests:** `copy_puts_selection_on_clipboard`, `cut_removes_and_undo_restores`, `paste_crlf_normalized` (clipboard `"a\r\nb"` → `"a\nb"`), `paste_newlines_in_single_line_become_spaces`, `large_paste_is_one_undo` (5 MB string → one `Ctrl+Z` empties).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(editor): clipboard`.

### Task 21: Editor example binary for manual checks

**Files:**
- Create: `crates/sweetpad-app/examples/editor.rs` (one window with a `MultiLine` editor filled with sample text: CRLF, emoji, a 20k-char line, 2k lines).

- [ ] **Step 1:** `cargo run -p sweetpad-app --example editor` — check by hand: typing, IME (Windows emoji panel `Win+.`), selection, scrolling, wrap. Fix what is broken with a failing test first.
- [ ] **Step 2:** Commit `chore(editor): manual check example`. Push, PR 7, CI green, merge.

---

### Task 22: Theme globals and workspace shell

**Files:**
- Create: `crates/sweetpad-app/src/theme.rs`, `crates/sweetpad-app/src/app_state.rs`, `crates/sweetpad-app/src/views/{mod.rs,workspace.rs,tab_bar.rs,sidebar.rs,status_bar.rs}`
- Modify: `crates/sweetpad-app/src/lib.rs` (`run()` builds `AppState`, opens the workspace window)

**Interfaces:**
- Consumes: `Store`, `DiskWriter`, `Index`, `Settings`, `Session`, `Theme`, `builtin_themes`.
- Produces:
  - `theme::ThemeRegistry` (Global): `builtins + plugin themes`, `get(id) -> Option<&Theme>`, `all() -> Vec<&Theme>`; `theme::ActiveTheme` trait on `App`: `fn theme(&self) -> &Theme`; `theme::set_theme(id: &str, cx: &mut App)` (falls back to `builtin_for(appearance of current)` when unknown); `fn hsla(c: Rgba) -> Hsla`.
  - `app_state::AppState` (Global): `store: Store`, `writer: DiskWriter`, `settings: Settings`, `version: &'static str`, `now_ms: fn() -> i64` (tests can replace), `kdf_params: KdfParams` (`PRODUCTION`; tests use `FAST`).
  - Window title follows the active note: `"<title> — SweetPad"` (`"SweetPad"` with no tabs, `"Protected note — SweetPad"` while locked) via `window.set_window_title`.
  - `Workspace` root view (context `"Workspace"`): renders tab bar (sidebar toggle `☰`, tabs, `+`, `⋯`), optional sidebar (240 px), editor area, status bar (`Ln x, Col y · n chars`, linked path, theme name). All colors from `cx.theme()`.
  - `Workspace::new(window, cx) -> Workspace` reads everything from `AppState`.

- [ ] **Step 1: Failing tests:** `workspace_renders_with_builtin_theme` (`add_window_view`, run_until_parked, no panic), `set_theme_unknown_id_falls_back`, `status_bar_shows_line_and_column` (type "ab\nc" → status text contains "Ln 2, Col 2").
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): themed workspace shell`.

### Task 23: Notes model and tabs

**Files:**
- Create: `crates/sweetpad-app/src/notes.rs`, `crates/sweetpad-app/src/document.rs`
- Modify: `views/workspace.rs`, `views/tab_bar.rs`, `keymap.rs`, `actions.rs`

**Interfaces:**
- Produces:
  - `actions!(workspace, [NewNote, CloseTab, NextTab, PrevTab, ToggleSidebar, QuickSwitch, ToggleMenu, DeleteNote])` with bindings `ctrl-n`, `ctrl-t` (NewNote), `ctrl-w`, `ctrl-tab`, `ctrl-shift-tab`, `ctrl-b`, `ctrl-p`.
  - `notes::Notes` entity (`EventEmitter<NotesEvent>`, `NotesEvent::IndexChanged`): owns `Index`; `create(&mut self, cx) -> NoteId`; `touch(&mut self, id, title: Option<String>, cx)` (updates `updated` + title, emits); `delete(&mut self, id, cx)` (index remove + `writer.rename` to trash path); `recents(&self) -> Vec<NoteMeta>`.
  - `document::Document` entity: `note: NoteId`, `editor: Entity<Editor>`, `ever_edited: bool`; `title(&self, cx) -> SharedString`.
  - `Workspace`: `tabs: Vec<Entity<Document>>`, `active: usize`; `open_note(&mut self, id, window, cx)` (focuses an existing tab or opens a new one after the active tab); closing a never-edited empty note removes it from the index; closing the last tab leaves an empty state with a "New note" button; `Ctrl+Tab` wraps; middle-click closes; `DeleteNote` asks for confirmation (Task 26 dialog), closes the tab, trashes the note.

- [ ] **Step 1: Failing tests:** `new_note_opens_focused_tab`, `close_untouched_note_discards_it` (index has no entry), `close_edited_note_keeps_it`, `ctrl_tab_cycles_and_wraps`, `open_note_focuses_existing_tab`, `tab_title_follows_first_line`, `delete_note_moves_file_to_trash` (after writer flush, `trash/<id>.<ms>.txt` exists).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): notes model and tabs`.

### Task 24: Recents sidebar

**Files:**
- Modify: `views/sidebar.rs`, `views/workspace.rs`

**Interfaces:**
- Produces: sidebar lists `Notes::recents()` (title or "Protected note" + lock icon for protected notes, relative time "just now / 5 min / 3 h / yesterday / 12 Nov"), uses `uniform_list`; click opens the note; active note highlighted; `ToggleSidebar` flips `settings.sidebar_open` (persisted by Task 27). Pure helper `relative_time(now_ms: i64, then_ms: i64) -> String` with table tests.

- [ ] **Step 1: Failing tests:** `relative_time_table`, `sidebar_lists_recents_newest_first`, `clicking_recent_opens_tab`, `toggle_sidebar_hides_it`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): recents sidebar`.

### Task 25: Quick switcher

**Files:**
- Create: `views/quick_switcher.rs`

**Interfaces:**
- Produces: `QuickSwitcher` modal (context `"QuickSwitcher"`): single-line `Editor` + list; pure `filter_notes(notes: &[NoteMeta], query: &str) -> Vec<NoteId>` (case-insensitive substring on title; protected notes match only "protected"; empty query = all; order = recents); arrows move, Enter opens, Esc closes, click opens.

- [ ] **Step 1: Failing tests:** `filter_table`, `ctrl_p_opens_and_enter_opens_note`, `escape_closes_switcher`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): quick switcher`.

### Task 26: Menu and confirm dialog

**Files:**
- Create: `views/menu.rs`, `views/dialog.rs`

**Interfaces:**
- Produces: `⋯` popover menu listing the design's items (5.5) as rows dispatching actions (items whose action is not implemented yet are omitted until their task lands); disabled rows greyed with a hint; `ConfirmDialog { title, message, confirm_label, danger: bool }` modal → `cx.emit(DialogEvent::Confirmed | Cancelled)`; Enter confirms, Esc cancels.

- [ ] **Step 1: Failing tests:** `menu_opens_and_dispatches_new_note`, `delete_asks_then_trashes`, `delete_cancel_keeps_note`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): menu and confirm dialog`. Push, PR 8, CI green, merge.

---

### Task 27: Autosave and flush on exit

**Files:**
- Create: `crates/sweetpad-app/src/persistence.rs`
- Modify: `document.rs`, `notes.rs`, `lib.rs`

**Interfaces:**
- Produces:
  - `pub const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(500);`
  - `Document` subscribes to `EditorEvent::Edited`: marks dirty, replaces `autosave_task` with a timer of `AUTOSAVE_DEBOUNCE` → enqueue `writer.write(plain_path, text)` (sealed path for protected notes, Task 34) + `Notes::touch`. `flush(&mut self, cx)` enqueues immediately if dirty.
  - `Notes` debounces `index.json` writes (same 500 ms) and `flush`.
  - `persistence::flush_all(cx: &mut App)` — flushes every document, notes index, settings, session, then `writer.flush(5 s)`. Called on tab switch (that document), tab close, `on_window_should_close`, and `cx.on_app_quit`.
  - Status bar shows "Not saved — retrying" while `writer.failures()` contains the active note's path (polled every 1 s); a failing document re-enqueues every 2 s.

- [ ] **Step 1: Failing tests** (`cx.executor().allow_parking()` before real I/O; fake clock via `advance_clock`):

```rust
#[gpui::test] fn edit_is_written_after_debounce(cx)   // type, advance 499 ms → file absent/old; advance 2 ms + flush → file has text
#[gpui::test] fn rapid_typing_writes_once(cx)          // writer op count == 1 for 20 keystrokes within 500 ms
#[gpui::test] fn closing_window_flushes(cx)            // type, simulate_close → file has text without advancing clock
#[gpui::test] fn failed_save_is_shown_and_retried(cx)  // make notes/ a file → status says "Not saved"; fix → saved within 2 s
```

- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): debounced autosave and flush on exit`.

### Task 28: Session restore, startup order, trash purge, startup timing

**Files:**
- Modify: `persistence.rs`, `lib.rs`, `views/workspace.rs`
- Create: `crates/sweetpad-app/src/startup.rs`, `crates/sweetpad-app/src/logging.rs`

**Interfaces:**
- Produces:
  - `persistence::capture_session(workspace: &Workspace, window: &Window, cx: &App) -> Session` and `Workspace::restore(session: Session, window, cx)`; session saved with the same debounce on tab/selection/scroll change and on exit.
  - Startup order in `run()`: read settings, index, session synchronously; load **only the active tab's** text synchronously; open the window with saved bounds; then `cx.spawn` background: load other tabs' texts (they show a blank read-only editor until loaded), `store.purge_trash(now)`, plugin scan (Task 33).
  - `startup::StartupTimer` — `Instant` captured first thing in `main`; with `--measure-startup` the first `on_next_frame` logs `startup_ms=<n>` to stdout and the log; with `--exit-after-first-frame` quits right after.
  - `logging::init(logs_dir: &Path, level: log::LevelFilter)` — a `log::Log` writing `logs/sweetpad.log` (timestamp, level, target, message); when the file passes 1 MB it is renamed to `sweetpad.log.1` (one backup kept). Release builds log `Info`, debug builds `Debug`; `RUST_LOG` overrides. Log calls never include note text or passwords (review rule).

- [ ] **Step 1: Failing tests:** `log_rotates_at_one_megabyte` (pure rotation helper on a temp dir), `restart_restores_tabs_active_and_cursor` (workspace A on temp dir: 3 notes, active #2, caret at 4 → flush → new app context on the same dir → same tabs, active #2, caret 4), `restore_skips_deleted_notes`, `startup_purges_expired_trash`, `window_bounds_restored`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): session restore and fast startup order`.

### Task 29: Single instance

**Files:**
- Create: `crates/sweetpad-app/src/single_instance.rs` (`#[cfg(windows)]`, `windows-sys`)

**Interfaces:**
- Produces: `SingleInstance::acquire(data_dir: &Path) -> Acquired` where `Acquired::First(SingleInstance)` or `Acquired::Second`; names derived from a hash of the canonical data dir: mutex `Local\SweetPad-<hash>`, pipe `\\.\pipe\SweetPad-<hash>`. `SingleInstance::listen(self, on_activate: impl Fn() + Send + 'static)` runs the pipe server on a thread. `signal_first(data_dir: &Path) -> io::Result<()>` calls `AllowSetForegroundWindow(ASFW_ANY)` then writes `activate\n`. In `main`: second instance signals and exits 0; first instance forwards `on_activate` to the GPUI thread (channel + `cx.spawn` loop) which calls `window.activate_window()`.

- [ ] **Step 1: Failing tests:** `first_acquire_wins_second_sees_second` (two acquires on same temp dir), `different_data_dirs_are_independent`, `second_instance_signals_first` (listener callback flips an `AtomicBool` within 1 s).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): single instance with activation`. Push, PR 9, CI green, merge.

---

### Task 30: Find bar

**Files:**
- Create: `views/find_bar.rs`
- Modify: `editor/mod.rs` (`set_find_matches(Vec<Range<usize>>, active: Option<usize>)`), `actions.rs`, `keymap.rs`

**Interfaces:**
- Consumes: `find_all`, `next_match`, `prev_match`.
- Produces: `actions!(find, [OpenFind, FindNext, FindPrev, CloseFind])`, bindings `ctrl-f`, `f3`, `shift-f3`, `enter` (FindNext in `"FindBar"`), `escape`; bar shows `n of m` / "No results"; prefills with the current selection when it is single-line; re-runs on every edit of the note; active match selected and scrolled into view; closing returns focus to the editor.

- [ ] **Step 1: Failing tests:** `ctrl_f_opens_with_selection_prefilled`, `enter_and_f3_cycle_matches`, `shift_f3_goes_back`, `counter_text`, `escape_closes_and_refocuses_editor`, `matches_update_after_edit`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): find bar`.

### Task 31: Zoom and word wrap toggle

**Files:**
- Modify: `actions.rs`, `keymap.rs`, `views/workspace.rs`, `views/menu.rs`

**Interfaces:**
- Produces: `actions!(view, [ZoomIn, ZoomOut, ZoomReset, ToggleWordWrap])`, bindings `ctrl-=`, `ctrl-+`, `ctrl--`, `ctrl-0`; step 1 px within `[MIN_FONT_SIZE, MAX_FONT_SIZE]`; reset to 14; all open editors restyled; saved in settings.

- [ ] **Step 1: Failing tests:** `zoom_in_out_reset_clamped`, `toggle_wrap_applies_to_all_tabs_and_persists`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): zoom and word wrap toggle`. Push, PR 10, CI green, merge.

---

### Task 32: Open, Save and Save As

**Files:**
- Create: `crates/sweetpad-app/src/files.rs`
- Modify: `actions.rs`, `keymap.rs`, `document.rs`, `notes.rs`, `views/{tab_bar.rs,status_bar.rs,menu.rs}`

**Interfaces:**
- Consumes: `read_text_file`, `write_text_file`, `changed_on_disk`, `NoteMeta.{linked_path, line_ending, file_stamp, file_dirty}`.
- Produces:
  - `actions!(file, [OpenFile, Save, SaveAs])`, bindings `ctrl-o`, `ctrl-s`, `ctrl-shift-s`.
  - `files::PathPrompt` trait (`pick_open(cx) -> oneshot<Option<PathBuf>>`, `pick_save(dir, name, cx) -> oneshot<Option<PathBuf>>`) with the real impl on `cx.prompt_for_paths` / `cx.prompt_for_new_path` and a fake for tests (Global).
  - Open: refuses with an error toast per `OpenError`; focuses the existing tab when the path is already linked; else creates a note with the content, `linked_path`, `line_ending`, `file_stamp`, `file_dirty = false`.
  - Save: unlinked → Save As; linked → if `changed_on_disk` → `ConfirmDialog` "The file changed on disk. Overwrite it?"; missing file → Save As; writes (off main thread), updates stamp, `file_dirty = false`.
  - Save As: suggested name = `<title>.txt` (invalid filename chars replaced by `_`); new files use `Crlf`; links the note.
  - Any edit on a linked note sets `file_dirty = true`; tab shows `●`; status bar shows the path.
  - Protected notes: `SaveAs`/`Save` show the hint "Remove protection to save as a text file" and do nothing.

- [ ] **Step 1: Failing tests** (fake `PathPrompt`, temp dirs): `open_creates_linked_note`, `open_same_path_focuses_tab`, `open_binary_shows_error`, `save_unlinked_prompts_save_as`, `save_as_writes_crlf_and_links`, `edit_marks_file_dirty_and_save_clears`, `save_asks_when_changed_on_disk`, `save_when_file_deleted_prompts_save_as`, `protected_note_cannot_save_as`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): open, save and save as text files`. Push, PR 11, CI green, merge.

---

### Task 33: Theme switching and plugins

**Files:**
- Modify: `theme.rs`, `views/menu.rs`, `lib.rs`, `actions.rs`

**Interfaces:**
- Consumes: `scan_plugins`, `ThemeRegistry`, `Settings.theme`.
- Produces:
  - `#[derive(Action)] SelectTheme { id: String }`, `actions!(plugins, [ReloadPlugins, OpenPluginsFolder])`.
  - First run (`settings.theme == None`): `window.appearance()` → `white` or `dark`, saved.
  - Saved theme missing (plugin removed) → built-in of the same appearance, after the background plugin scan finishes (the first frame uses the built-in fallback).
  - Theme submenu lists all themes, current one checked; selecting applies live to every view and persists.
  - Plugin scan runs in the background after the first frame; errors logged and listed in a "Plugins" submenu as disabled rows ("solarized: theme path escapes plugin folder"); `ReloadPlugins` re-scans; `OpenPluginsFolder` creates the folder if missing and opens it with `cx.open_with_system`/`reveal_path`.

- [ ] **Step 1: Failing tests:** `first_run_follows_os_appearance` (test window appearance dark → `dark`), `select_theme_applies_and_persists`, `plugin_theme_appears_after_scan`, `missing_saved_theme_falls_back`, `reload_picks_up_new_plugin`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): theme switching and theme plugins`. Push, PR 12, CI green, merge.

---

### Task 34: Protect a note

**Files:**
- Create: `views/password_prompt.rs`
- Modify: `document.rs`, `notes.rs`, `actions.rs`, `views/menu.rs`; app `Cargo.toml` dev-dependency on `sweetpad-core` with feature `test-kdf`

**Interfaces:**
- Consumes: `new_key`, `seal`, `KdfParams` (app uses `PRODUCTION`; tests inject `FAST` via `AppState.kdf_params`).
- Produces:
  - `actions!(protect, [ProtectNote, UnprotectNote, LockNote, ChangePassword])`.
  - `Protection { None, Locked, Unlocked(NoteKey) }` on `Document`.
  - `PasswordPrompt` modal (context `"PasswordPrompt"`, two `Password`-mode editors for set/change, one for unlock), shows the warning "If you forget this password, the note can't be recovered." when setting; mismatch → inline error "Passwords don't match."; empty → disabled confirm.
  - Protect flow (Argon2 on a background thread): `writer.write(sealed_path, seal(key, text))` → index meta `protected = true, title = None, linked_path` kept → `writer.wipe_and_remove(plain_path)` (same FIFO, so order is guaranteed); autosave for protected documents seals with the cached key.

- [ ] **Step 1: Failing tests:** `protect_writes_sealed_and_removes_plain` (after flush: `.spad` exists and opens with password; `.txt` absent; index title None), `mismatched_passwords_show_error`, `autosave_of_protected_note_stays_encrypted` (type more → `.spad` changes, no `.txt`, no plaintext bytes of the new text inside the file).
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): password-protect a note`.

### Task 35: Lock, unlock, remove protection, change password

**Files:**
- Modify: `document.rs`, `views/{workspace.rs,password_prompt.rs,sidebar.rs,quick_switcher.rs,tab_bar.rs}`

**Interfaces:**
- Produces:
  - Locked document: editor hidden, centered unlock form (password field + "Unlock"); wrong password → "Wrong password." and the field is cleared; success → text loaded, key cached, title shown in tab/sidebar from memory only.
  - `LockNote`: flush, drop the text and zeroize the key, back to Locked. All protected notes start Locked after restart.
  - `UnprotectNote` (asks current password): writes `.txt`, updates index title, `wipe_and_remove(sealed_path)`.
  - `ChangePassword` (current + new twice): re-seal with a new key.
  - Tab, sidebar and switcher show "Protected note" + lock while locked.

- [ ] **Step 1: Failing tests:** `protected_note_restores_locked`, `unlock_with_right_password`, `unlock_with_wrong_password_shows_error`, `lock_clears_text_from_memory` (editor text empty, document holds no key), `unprotect_restores_plain_file`, `change_password_old_fails_new_works`, `locked_title_is_generic_everywhere`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): lock, unlock and manage protected notes`. Push, PR 13, CI green, merge.

---

### Task 36: Updater client and state

**Files:**
- Create: `crates/sweetpad-app/src/updater.rs`, `crates/sweetpad-app/src/update_key.rs` (`pub const PUBLIC_KEY: [u8; 32]` generated by `xtask keygen`, see Task 41; until then a test-only placeholder key and the updater is disabled when the key is all zeros)

**Interfaces:**
- Consumes: `MANIFEST_URL`, `parse_manifest`, `is_newer`, `asset_for_platform`, `verify_installer`.
- Produces:
  - `trait UpdateClient: Send + Sync { fn fetch_manifest(&self) -> Result<String, String>; fn download(&self, url: &str) -> Result<Vec<u8>, String>; }` — `HttpUpdateClient` with `ureq` (rustls, 10 s connect / 120 s total timeout, follows redirects, User-Agent `SweetPad/<version>`); fakes in tests.
  - `UpdateStatus { Idle, Checking, UpToDate, Available { version: String, notes: String }, Downloading, ReadyToInstall { installer: PathBuf }, Failed(String) }`.
  - `Updater` entity (Global handle): `check(&mut self, manual: bool, cx)` — background; automatic failures go to the log and back to `Idle`; manual ones show `Failed`. `install(&mut self, cx)` — download → verify → write `%TEMP%\sweetpad-update\sweetpad-<v>-setup.exe` → `ReadyToInstall` → `persistence::flush_all` → spawn `"<installer>" /S /WAITPID=<pid> /RELAUNCH` → `cx.quit()`.
  - `is_installed() -> bool` — `current_exe()` parent equals `%LOCALAPPDATA%\Programs\SweetPad` (case-insensitive); portable runs get `Available` with an "Open release page" action instead of install.
  - Startup check: only when `VERSION != "0.0.0"` and `settings.check_updates`, 3 s after the first frame.

- [ ] **Step 1: Failing tests** (fake client, fake clock): `no_check_on_dev_version`, `available_when_newer`, `up_to_date_when_same`, `auto_check_network_error_stays_idle`, `manual_check_network_error_shows_failed`, `install_refuses_bad_signature` (status `Failed("…signature…")`, no file written), `install_writes_verified_installer` (fake spawner records the command line `/S /WAITPID=<pid> /RELAUNCH`).
- [ ] **Step 2–4:** FAIL → implement (spawner behind a trait so tests never launch processes) → PASS.
- [ ] **Step 5:** Commit `feat(app): update check, download and verification`.

### Task 37: Update bar and menu entry

**Files:**
- Create: `views/update_bar.rs`
- Modify: `views/workspace.rs`, `views/menu.rs`, `actions.rs`

**Interfaces:**
- Produces: `actions!(update, [CheckForUpdates, InstallUpdate, DismissUpdate])`; a thin bar above the status bar: `Available` → "SweetPad X.Y.Z is available · Update now · Later"; `Downloading` → "Downloading update…"; manual `UpToDate` → "You're up to date." (auto-hides after 4 s); `Failed` → message + "Retry"; About dialog shows `VERSION`.

- [ ] **Step 1: Failing tests:** `bar_hidden_when_idle`, `bar_shows_available_and_later_dismisses`, `manual_check_shows_up_to_date_then_hides`.
- [ ] **Step 2–4:** FAIL → implement → PASS.
- [ ] **Step 5:** Commit `feat(app): update bar`.

### Task 38: App icon and NSIS installer

**Files:**
- Create: `assets/sweetpad.ico` (generated by `cargo run -p xtask -- icon`, drawn with `tiny-skia`: rounded square in Dracula purple `#bd93f9` with three white "text lines"; sizes 16, 24, 32, 48, 64, 128, 256), `installer/sweetpad.nsi`
- Modify: `crates/sweetpad-app/build.rs` (`winresource`: icon + FileVersion/ProductVersion from `SWEETPAD_VERSION`, numeric part only), `xtask/src/main.rs`, `Makefile` (`installer` target)

**Interfaces:**
- Produces: `installer/sweetpad.nsi` with defines `VERSION`, `SRC_EXE`, `OUT_FILE`; per-user (`RequestExecutionLevel user`), `InstallDir "$LOCALAPPDATA\Programs\SweetPad"`, Start Menu shortcut, uninstaller + `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\SweetPad` entry; never touches `%APPDATA%\SweetPad`; `/WAITPID=<pid>` → `System::Call` `OpenProcess(SYNCHRONIZE)` + `WaitForSingleObject(…, 30000)` before copying; `/RELAUNCH` → `Exec '"$INSTDIR\sweetpad.exe"'` at the end.
- `make installer` → `makensis /DVERSION=$(VERSION) /DSRC_EXE=target\release\sweetpad.exe /DOUT_FILE=dist-release\sweetpad-$(VERSION)-windows-amd64-setup.exe installer\sweetpad.nsi` (fails with a clear message when `makensis` is missing).

- [ ] **Step 1: Failing test:** xtask `icon_has_all_sizes` (parse generated ICO → 7 entries with the sizes above).
- [ ] **Step 2–4:** FAIL → implement → PASS. Verify `make build` exe shows the icon in Explorer.
- [ ] **Step 5:** Commit `feat(build): app icon and version resource`, commit `build: per-user nsis installer`. Push, PR 14, CI green, merge.

---

### Task 39: Release script and workflow

**Files:**
- Create: `scripts/release.sh`, `scripts/release_test.sh` (copied from nahshot, messages kept in Portuguese like nahshot, WSL guard env var renamed `SWEETPAD_PROC_VERSION`), `.github/workflows/release.yml`
- Modify: `Makefile` (`release`, `test-scripts`), `.github/workflows/ci.yml` (release script tests step)

**Interfaces:**
- Produces `release.yml` (on tags `v[0-9]+.[0-9]+.[0-9]+` and `v[0-9]+.[0-9]+.[0-9]+-*`, `permissions: contents: write`, `windows-latest`):
  1. checkout, Rust stable, rust-cache (`save-if: false`);
  2. `VERSION=${GITHUB_REF_NAME#v}` → `SWEETPAD_VERSION=$VERSION cargo build --release -p sweetpad-app`;
  3. ensure NSIS (`makensis` on PATH or `choco install nsis -y`), build the installer into `dist-release/`; copy the exe as `sweetpad-$VERSION-windows-amd64.exe`;
  4. `SWEETPAD_SIGNING_KEY` secret required (fail with `::error::` if empty) → `cargo run -p xtask -- sign` → `cargo run -p xtask -- manifest … --out dist-release/latest.json`;
  5. `softprops/action-gh-release@v2` with the three files, `generate_release_notes: true`, `prerelease: ${{ contains(github.ref_name, '-') }}`, `fail_on_unmatched_files: true`.

- [ ] **Step 1:** Copy the release scripts; `bash scripts/release_test.sh` → all `ok` (the tests are the nahshot ones and must pass unchanged).
- [ ] **Step 2:** Write `release.yml`; validate with `actionlint` if available, else review against nahshot's.
- [ ] **Step 3:** Commit `build: release script with tests`, commit `ci: release workflow with signed installer`. Push, PR 15, CI green, merge.

### Task 40: Startup measurement and README

**Files:**
- Create: `scripts/measure-startup.ps1` (runs `target\release\sweetpad.exe --measure-startup --exit-after-first-frame --data-dir <temp>` 10× after one warm-up, prints `startup_ms` median/min/max and wall-clock median; exit 1 if median ≥ 300)
- Modify: `Makefile` (`measure`), `README.md` (what it is, features, shortcuts table, data location, themes/plugins how-to with a sample plugin, auto-update, building, tests, releases, measured startup table), `AGENTS.md` (final commands and rules)

- [ ] **Step 1:** `make build && make measure` → record numbers. If the median is ≥ 300 ms, profile and fix before continuing (fix gets its own `fix/*` PR with a test where possible).
- [ ] **Step 2:** Write README with the measured numbers and date.
- [ ] **Step 3:** Commit `perf: startup measurement script`, commit `docs: readme and agent guide`. Push, PR 16, CI green, merge.

### Task 41: First release (needs Nathan's explicit ok at each marked step)

- [ ] **Step 1:** `cargo run -p xtask -- keygen --out <outside the repo>`; commit the public key into `update_key.rs` via a `feature/update-key` PR.
- [ ] **Step 2 (ok needed):** `gh secret set SWEETPAD_SIGNING_KEY < <key file>` (secret never printed).
- [ ] **Step 3 (ok needed):** `gh repo edit NathanGdS/sweetpad --visibility public --accept-visibility-change-consequences`.
- [ ] **Step 4 (ok needed):** `make release` → `v0.1.0`; watch the workflow; download the installer; install; check that the app starts, notes persist, and `latest.json` is served at `MANIFEST_URL`.
- [ ] **Step 5:** End-to-end update check: release `v0.1.1` (ok needed), open the installed 0.1.0 → bar offers 0.1.1 → Update now → app reopens on 0.1.1 with the same tabs.
