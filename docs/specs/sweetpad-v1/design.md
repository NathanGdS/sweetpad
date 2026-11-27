# SweetPad v1 — Design

Status: approved by Nathan on 2026-11-27
Date: 2026-11-27

## 1. Intent

SweetPad is a notepad for the desktop that opens instantly and never loses what you typed.
It is for jotting things down and getting back to recent topics fast: click, type, close,
come back later and everything is where you left it. It stays a plain-text notepad, not a
code editor or a word processor.

Why a new app: the existing options are either slow to open (web-view based apps) or lose
unsaved text (classic Notepad), and none combines instant start, session restore, recents
and per-note password protection in a small native binary.

## 2. Goals, non-goals, anti-goals

### Goals (v1)

1. **Fast startup.** Native GPUI window (no WebView). Target: median time from process
   start to first painted frame **< 300 ms** for the release build on the dev machine
   (Windows 10, warm disk), measured by a script and reported in the README.
2. **Never lose text.** Every keystroke reaches disk within ~500 ms (debounced autosave),
   plus a flush on tab close, window close and app quit. Reopening restores every open tab,
   the active tab, cursor and scroll position.
3. **Recents.** A collapsible sidebar lists notes by last edit, newest first. `Ctrl+P`
   opens a quick switcher that filters notes by title.
4. **Tabs.** Several notes open at once in a tab strip (like Windows 11 Notepad).
5. **Save to a custom path.** Notes live inside the app, but any note can be saved to a
   `.txt` file anywhere (Save As), and any `.txt` can be opened as a note linked to its file.
6. **Password protection per note.** A note can be protected with its own password; its
   content is encrypted at rest and needs the password to open.
7. **Themes.** Built-in White, Dark and Dracula. More themes can be added by plugins.
8. **Auto-update.** Checks for a new version on startup (in the background) and on demand;
   downloads, verifies and installs it, then reopens SweetPad with the session intact.
9. **Tooling.** `Makefile` with the usual commands plus `make release`, same flow as
   nahshot: `scripts/release.sh` tags, CI builds and publishes.
10. **Fully tested.** Unit tests for all pure logic, GPUI tests for views and flows,
    shell tests for the release script, all in CI.

### Non-goals (v1)

- Syntax highlighting, Markdown rendering, rich text, multiple cursors, split panes.
- Find & Replace (Find only in v1), spell check.
- Code-running plugins (scripts, WASM). Plugins are declarative in v1.
- Cloud sync, accounts, telemetry.
- macOS / Linux builds and installers. The code keeps platform specifics behind `cfg`
  so they can come later.
- File association / "Open with SweetPad" from Explorer.

### Anti-goals (a failure even if it "works")

- A slow start: blocking the first frame on disk scans, network, plugin loading or font
  enumeration.
- Losing text in any path: crash, power loss, update, closing with unsaved changes.
- A complex editor: menus full of options, settings screens, modes.
- Plaintext leaks of protected notes (titles in the index, temp files, logs).
- Any network call other than the update check.

## 3. Constraints

- **Stack (decided):** Rust + GPUI from Zed `main`, pinned to rev
  `96362135eb98a011ac17b56a5c90cf77f9f597f1` with `gpui_platform`. Patterns follow the
  `using-gpui` skill guideline.
- **Platform:** Windows 10/11 64-bit for v1 (same as nahshot and npa).
- **Repository:** `NathanGdS/sweetpad`. Private during development; it becomes **public
  before the first release** so the updater can read releases anonymously (decided).
- **Git:** atomic Conventional Commits, branch per change (`feature/*`, `fix/*`, `docs/*`),
  PR per change, merged into `main`. Never add `Co-Authored-By` lines.
- **Local machine:** no `makensis` installed, so the installer is built in CI. Antivirus
  has blocked test binaries on this machine for Go (npa); if it happens with Rust, a
  wrapper script like `scripts/gotest.sh` is the fallback.

## 4. Approaches considered

| | Approach | Trade-offs |
|---|---|---|
| **A (picked)** | Zed-main GPUI + our own minimal plain-text editor element, grown from upstream `crates/gpui/examples/input.rs`. | Smallest dependency graph and binary, fastest cold start, full control, matches the verified skill patterns. We write and test the editor ourselves (~2k LOC). |
| B | `gpui-component` 0.11 (multiline `Input`, tabs, theme system). | Faster to feature-complete, but it runs on `gpui-pre` 0.3.14, a separate GPUI fork that cannot mix with Zed main; 60+ components in the graph, bigger binary, lockstep upgrades. |
| — (dropped) | Zed's `editor` crate. | Pulls most of the Zed workspace. |

Nathan picked **A**.

Other decisions made with Nathan: notes live inside the app with the option to save to a
custom path; tabs + recents sidebar; repository becomes public for the updater.

## 5. Design

### 5.1 Workspace layout

```
Cargo.toml                 workspace, gpui pinned rev, [patch.crates-io] async-task
crates/
  sweetpad-core/           GPUI-free, network-free domain logic, plain #[test]s
    buffer/                rope buffer, selections, edits, undo/redo, word boundaries
    store/                 notes, index, session, settings, atomic file writes
    crypto.rs              protected note format (Argon2id + XChaCha20-Poly1305)
    theme.rs               theme schema, validation, built-in themes (embedded TOML)
    plugins.rs             plugin manifest + loader
    update.rs              semver compare, manifest parse, sha256 + ed25519 verify
  sweetpad-app/            GPUI app, binary "sweetpad"
    main.rs                bootstrap only
    views/                 workspace, tab bar, sidebar, editor, status bar, dialogs
    editor/                editor element (layout, paint, input handler, mouse)
    updater.rs             HTTP (ureq + rustls) + install flow
xtask/                     keygen / sign / manifest, used by CI
installer/sweetpad.nsi     NSIS per-user installer
scripts/                   release.sh, release_test.sh, measure-startup.ps1
.github/workflows/         ci.yml, release.yml
```

### 5.2 Data on disk

Root: `%APPDATA%\SweetPad\` (`dirs::data_dir()`).

```
settings.json      theme id, font family/size, word wrap, sidebar open, update check on/off
session.json       open tabs (note ids in order), active tab, per-tab cursor + scroll,
                   window bounds
index.json         per note: id, created, updated, protected, linked_path, title
                   (title is omitted for protected notes)
notes/<id>.txt     plain note content (UTF-8)
notes/<id>.spad    protected note content (encrypted, see 5.7)
trash/             deleted notes, kept 30 days, then deleted permanently (see 5.3)
plugins/<id>/      plugin folders (see 5.8)
logs/sweetpad.log  rotating log, never contains note text
```

- **Atomic writes:** write `<file>.tmp`, flush + `sync_all`, then rename over the target
  (retrying briefly if antivirus or the indexer holds the file). A crash leaves either the
  old or the new file, never a torn one.
- **One writer:** every disk write goes through a single background writer thread, in
  order, so two saves never race on the same file. A failed write keeps the text in memory,
  shows "Not saved" in the status bar and is retried.
- **Note ids:** time-ordered random ids (ULID-like), so files sort by creation.
- **Corrupt files:** `index.json` can be rebuilt by scanning `notes/`; a bad
  `session.json` or `settings.json` falls back to defaults and the bad file is kept as
  `.corrupt` for inspection. Startup never fails because of a bad file.
- **Single instance:** a second launch focuses the running window and exits, so two
  processes never write the same files. The first instance owns a named mutex and listens
  on a named pipe; a second instance sends `activate` on the pipe and exits.

### 5.3 Notes, tabs and persistence

- **Title** = first non-empty line, trimmed and cut to 60 chars; "Untitled" when empty.
- **New tab** (`Ctrl+N` / `Ctrl+T` / `+`) creates a note. A note that was never typed in
  and is closed is discarded (no empty clutter in recents).
- **Closing a tab never deletes the note**: it stays in recents. Delete is a separate
  action (confirm dialog, file moved to `trash/`). Deleting a note that is open closes its
  tab.
- **Trash retention:** a trashed file is named `<id>.<deleted_at_unix_ms>.<ext>`, so its
  deletion time survives copies and renames. On startup (in the background, after the first
  frame) SweetPad permanently deletes trashed files older than **30 days**. Within those 30
  days a note can be recovered by hand from the `trash/` folder (no in-app restore in v1).
- **Autosave:** after each edit a 500 ms debounce timer (replaced on every edit) writes
  the note on a background thread. Also flushed on tab switch, tab close, window close
  (`on_window_should_close`), and app quit (`on_app_quit`).
- **Session save:** tab order, active tab, cursors and scroll offsets are written with the
  same debounce, and on close.
- **Startup order** (keeps the first frame fast): read `settings.json`, `session.json`,
  `index.json` and only the **active** tab's content → open the window → load the other
  tabs' contents and plugin themes in the background.

### 5.4 Save to a custom path

- **Save As…** (`Ctrl+Shift+S`): native save dialog (`prompt_for_new_path`), writes the
  note as UTF-8 `.txt` and **links** the note to that path (`linked_path` in the index).
- **Save** (`Ctrl+S`): for a linked note writes the file; for an unlinked note it opens
  Save As. (The internal copy is always autosaved either way.)
- **Open…** (`Ctrl+O`): native open dialog (`prompt_for_paths`), reads a text file
  (UTF-8; invalid bytes replaced, BOM stripped) into a new note linked to that path. If
  that path is already linked to a note, that note's tab is focused instead. Files over
  10 MB, or that look binary (NUL bytes in the first 8 KB), are refused with a message.
- If a linked file was deleted or moved, the note keeps its content; the next Save asks
  for a new path.
- The tab of a linked note shows a dot when the note has edits not yet written to its file;
  the status bar shows the path.
- If the file changed on disk since SweetPad last read or wrote it (mtime + size), Save
  asks before overwriting.
- Protected notes cannot be saved as plain text: Save As is disabled with the hint "Remove
  protection to save as a text file".

### 5.5 Window and UI

```
┌──────────────────────────────────────────────────────────────┐
│ ☰ │ Shopping list ● │ Meeting notes 🔒 │ Untitled │  +     ⋯ │  tab bar
├────────────┬─────────────────────────────────────────────────┤
│ RECENT     │ eggs                                            │
│ Shopping…  │ milk                                            │
│ Meeting… 🔒│ bread▌                                          │
│ Ideas      │                                                 │
│ …          │                                                 │
├────────────┴─────────────────────────────────────────────────┤
│ Ln 3, Col 6 · 15 chars        C:\Users\…\list.txt   Dracula  │  status bar
└──────────────────────────────────────────────────────────────┘
```

- Native Windows title bar (fastest, least code).
- `☰` toggles the recents sidebar (`Ctrl+B`). Sidebar rows: title, relative time, lock
  icon for protected notes. Click opens (or focuses) the note's tab.
- `⋯` opens a small menu: New, Open…, Save, Save As…, Protect / Unprotect / Lock note,
  Change password, Delete note, Theme ▸, Word wrap, Check for updates, Open plugins folder,
  Reload plugins, About.
- `Ctrl+P` quick switcher: text field + filtered list of notes (case-insensitive substring
  match on title, most recent first), Enter opens.
- Tabs: click to switch, middle-click or `Ctrl+W` to close, `Ctrl+Tab` /
  `Ctrl+Shift+Tab` to cycle.
- Zoom: `Ctrl+=`, `Ctrl+-`, `Ctrl+0` (font size saved in settings).
- UI text in English.

### 5.6 Editor

Plain-text editor element built on GPUI's `EntityInputHandler` (IME support) and
`TextSystem::shape_text` (soft wrap).

- **Buffer:** a `String` plus a line-start index; positions are UTF-8 byte offsets (always
  on char boundaries), the same unit GPUI's text layout uses, converted to UTF-16 only for
  the input handler. Notes up to 1 MB make O(n) edits cheap, so no rope is needed.
- **Line endings:** stored as `\n` internally. A linked `.txt` keeps the line ending it had
  when opened (CRLF or LF); new files are written with CRLF.
- **Editing:** insert, Backspace/Delete, Enter, Tab inserts 4 spaces, `Ctrl+Backspace` /
  `Ctrl+Delete` delete by word.
- **Navigation:** arrows, Home/End, `Ctrl+Home`/`Ctrl+End`, `Ctrl+←/→` by word,
  PageUp/PageDown, all with Shift to select.
- **Mouse:** click places the caret, drag selects, double-click selects a word, triple-click
  selects a line, Shift+click extends.
- **Clipboard:** `Ctrl+C/X/V`, `Ctrl+A`.
- **Undo/redo:** `Ctrl+Z`, `Ctrl+Y` / `Ctrl+Shift+Z`; consecutive typing is grouped
  (a group ends on cursor jump, on whitespace after a word, or after 1 s idle). History
  lives in memory only: it does not survive a restart.
- **Find:** `Ctrl+F` opens a find bar; Enter / `F3` next, `Shift+F3` previous, matches
  highlighted, case-insensitive by default, Esc closes.
- **Wrap:** soft wrap on by default (toggle in the menu). Long notes stay smooth: only
  visible lines are shaped and painted; wrapped layouts are cached per line and
  invalidated on edit.
- **Font:** Consolas by default (setting `font_family`), size 14 px default.
- **Design target:** smooth editing of notes up to 1 MB.

### 5.7 Password protection

- **Protect note…** asks for a password twice and warns: *if you forget it, the note
  cannot be recovered*. The note file becomes `notes/<id>.spad`; the plain `.txt` is
  removed (overwritten with zeros, then deleted) and the index loses the title.
- **Format:** magic `SPAD`, version byte, Argon2id params (m = 64 MiB, t = 3, p = 1),
  16-byte salt, 24-byte nonce, XChaCha20-Poly1305 ciphertext (the header is the AAD).
- **While unlocked**, the derived key lives in memory (zeroized on lock) so autosave
  re-encrypts with a fresh nonce on every save without asking again.
- **Locked state:** the tab shows a lock and the editor area shows a password field.
  A protected note is locked on app start (tabs restore locked), on **Lock note**, and
  on app close. Wrong password shows an error; there is no lockout.
- **Remove protection** and **Change password** need the current password.
- **Recents / switcher** show a protected note as "Protected note" (+ date) while locked,
  and its real title only while unlocked (kept in memory, never in the index).

### 5.8 Themes and plugins

- **Theme file** (TOML): `id`, `name`, `appearance = "light" | "dark"`, and a `[colors]`
  table (background, foreground, muted, border, accent, sidebar.background,
  tab.active_background, tab.inactive_background, editor.selection, editor.cursor,
  editor.find_match, status_bar.background, danger…). Missing keys fall back to the
  built-in theme of the same appearance, so plugin themes stay short.
- **Built-in:** `white`, `dark`, `dracula` (official Dracula palette), embedded with
  `include_str!` so they cost nothing to load. Default: follow the Windows light/dark
  setting on first run (White or Dark), then remember the choice.
- **Plugin** = folder `%APPDATA%\SweetPad\plugins\<id>\` with a `plugin.toml`:

  ```toml
  id = "solarized"
  name = "Solarized"
  version = "1.0.0"
  description = "Solarized light and dark"

  [[contributes.themes]]
  path = "themes/solarized-light.toml"
  ```

  `contributes` is the extension point: v1 reads only `themes`; future kinds (keymaps,
  snippets) add new arrays without breaking old plugins.
- Plugins are loaded in the background after the first frame. An invalid plugin or theme is
  skipped and logged; the menu's **Reload plugins** re-scans. Plugins cannot run code.
- A plugin theme cannot replace a built-in: a theme whose id clashes with a built-in or an
  already loaded theme is skipped and logged (plugins load in folder-name order).
- A theme change applies live and is saved in settings. If the saved theme comes from a
  plugin that is gone, SweetPad falls back to the built-in of the same appearance.

### 5.9 Auto-update

- **Release assets** (built by CI on a `v*` tag): `sweetpad-X.Y.Z-windows-amd64-setup.exe`,
  portable `sweetpad-X.Y.Z-windows-amd64.exe`, and `latest.json`:

  ```json
  { "version": "1.2.0", "notes": "<release url>", "pub_date": "...",
    "platforms": { "windows-x86_64": {
      "url": "<setup url>", "sha256": "<hex>", "signature": "<base64 ed25519>" } } }
  ```

- **Signing:** ed25519 over the installer bytes. `xtask keygen` creates the key pair; the
  public key is committed in the app, the private key is the repo secret
  `SWEETPAD_SIGNING_KEY` (set once, with Nathan's ok). `xtask sign` runs in CI.
- **Check:** on startup (release builds only, 3 s after the first frame, background
  thread) and from the menu (**Check for updates**). It GETs
  `https://github.com/NathanGdS/sweetpad/releases/latest/download/latest.json`
  (GitHub's "latest" never points to a prerelease, so betas are never offered).
- **Prompt:** a non-blocking bar: "SweetPad X.Y.Z is available — Update now · Later". The
  manual check also reports "You're up to date" or the error.
- **Install:** download to a temp folder, verify sha256 **and** signature (refuse
  otherwise), flush all notes and the session, start the installer silently with a
  "relaunch" flag, quit. The NSIS script waits for SweetPad to exit, installs, reopens it;
  the session restores the tabs.
- Network errors on the automatic check only go to the log.
- A **portable** run (exe not in the install folder) does not self-install: the bar links to
  the release page instead.
- Dev builds (version `0.0.0`) never update.

### 5.10 Installer

NSIS, per-user install in `%LOCALAPPDATA%\Programs\SweetPad` (no admin), Start Menu
shortcut, optional desktop shortcut, uninstaller in Apps & Features. Uninstall never
touches `%APPDATA%\SweetPad` (notes stay). Silent mode `/S` for the updater.

### 5.11 Release flow (same as nahshot)

- `make release` (`V=minor|major|X.Y.Z`) runs `scripts/release.sh`: must be on an
  up-to-date, clean `main`; shows the next tag; asks for confirmation; pushes the tag.
- `release.yml` (on `v*` tags): stamps the version from the tag into the binary
  (`SWEETPAD_VERSION` env read by `build.rs`), builds release, builds the NSIS installer,
  signs it, writes `latest.json`, publishes the GitHub release (`-` in the tag →
  prerelease).
- `ci.yml` (PRs and `main`): `cargo fmt --check`, `cargo clippy -D warnings`,
  `cargo test --workspace`, `scripts/release_test.sh`.

### 5.12 Makefile

`dev` (debug run), `build` (release exe), `run`, `test`, `test-core`, `test-app`,
`test-scripts`, `lint` (fmt check + clippy), `fmt`, `installer` (needs makensis),
`measure` (startup timing), `release`, `clean`. Git Bash is used for scripts (same trick
as nahshot: from PowerShell, plain `bash` is WSL).

### 5.13 Testing

- **Core (`#[test]`, table-driven):** buffer edits, selections, word boundaries,
  undo grouping, UTF-16 conversions; title derivation; atomic writes and corrupt-file
  recovery; index rebuild; session round trip; crypto round trip, wrong password, tampered
  file; theme parsing, fallbacks, invalid colors; plugin manifest validation and loader
  (temp dirs); trash naming and 30-day purge (injected clock); semver compare, manifest parse, sha256/signature verify (good, bad, wrong
  key).
- **App (`#[gpui::test]`):** typing and key bindings in the editor, selection by mouse,
  clipboard, undo; tabs open/close/cycle; empty tab discarded; recents order; quick
  switcher filter; session restore after "restart" (new app on the same temp data dir);
  autosave via fake clock; protect / lock / unlock / wrong password; theme switching;
  update bar states with a fake update client.
- **Property tests:** randomized edit sequences on the buffer vs a `String` model
  (`#[gpui::test(iterations = ..)]` or proptest).
- **Scripts:** `release_test.sh` with throwaway repos (no network), like nahshot.
- **Startup:** `scripts/measure-startup.ps1` launches the release exe N times and reads the
  time-to-first-frame the app logs with `--measure-startup`.
- All of it runs in CI on `windows-latest`. "Done" means `make lint` and `make test`
  green and `make build` producing the exe.

## 6. Left to the builder

- Exact theme color values beyond the Dracula palette, spacing, icons.
- Internal module boundaries inside `sweetpad-app`.
- HTTP crate details (ureq + rustls proposed).
- How undo grouping timing feels in practice (1 s proposed).
- Log rotation size.
