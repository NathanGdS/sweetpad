# SweetPad

A fast, minimal desktop notepad for Windows, built with **Rust** and **GPUI**.

SweetPad opens in ~200 ms, saves every keystroke automatically, restores all open tabs and cursor positions on restart, lists recent notes, supports per-note password encryption, comes with themes and declarative theme plugins, and updates itself from GitHub Releases.

## Features

- **Instant startup**: Native GPU-accelerated window (no WebView). Only the active tab is read before the first painted frame; background tabs, trash purge, and plugin themes load asynchronously.
- **Never lose text**: Every edit is debounced (500 ms) through an atomic, serialized disk writer (`<file>.tmp` + `sync_all` + rename with lock retry) and flushed on tab switch, tab close, window close, and app quit.
- **Tabs & Recents**: Multi-tab strip with middle-click close, collapsible recents sidebar (`Ctrl+B`), and instant quick switcher (`Ctrl+P`). Untouched empty tabs are automatically discarded on close.
- **Rename & trash**: Right-click a tab or a recent note to **Rename** it or **Move to trash**. Closing a tab never deletes anything. The sidebar's **Trash** view restores notes or deletes them for good; trashed notes are purged after 30 days.
- **External `.txt` files**: Open (`Ctrl+O`), Save (`Ctrl+S`), and Save As (`Ctrl+Shift+S`) link a note to a `.txt` file anywhere on disk, preserving its line ending (`CRLF` or `LF`), showing `●` when modified, and asking before overwriting external changes.
- **Password-protected notes**: Encrypt individual notes at rest (`notes/<id>.spad`) using **Argon2id** (`m = 64 MiB, t = 3, p = 1`) + **XChaCha20-Poly1305** with authenticated headers. Titles of protected notes are never written to `index.json`, and plaintext `.txt` files are zero-wiped before removal.
- **Themes & Plugins**: Built-in **White**, **Dark**, and **Dracula** themes (follows Windows light/dark appearance on first run), extensible via declarative TOML plugins in `%APPDATA%\SweetPad\plugins\`.
- **Signed Auto-Update**: Background startup check and manual **Check for updates**; downloads the NSIS installer from GitHub Releases, verifies **SHA-256** and **Ed25519** signature, flushes all notes, updates silently, and relaunches with the session intact.

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+N` / `Ctrl+T` | New note |
| `Ctrl+O` | Open `.txt` file |
| `Ctrl+S` | Save linked `.txt` file (or Save As) |
| `Ctrl+Shift+S` | Save As `.txt` file |
| `Ctrl+W` | Close active tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+B` | Toggle recents sidebar |
| `Ctrl+P` | Quick switcher |
| `Ctrl+F` | Find in note (`Enter` / `F3` next, `Shift+Enter` / `Shift+F3` previous, `Esc` close) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom in / zoom out / reset font size (14 px) |
| `Alt+Z` | Toggle word wrap |
| `Ctrl+Z` / `Ctrl+Y` (`Ctrl+Shift+Z`) | Undo / redo (with typing groups) |

## Startup Performance

Measured on Windows 10 x64 (warm disk, 10 runs after 1 warm-up run via `make measure` / `scripts/measure-startup.ps1` on 2026-11-27):

| Metric | Median | Min | Max | Target |
|---|---|---|---|---|
| `startup_ms` (process start → first painted frame) | **200 ms** | 187 ms | 206 ms | `< 300 ms` |

## Data Location

By default, SweetPad stores its data in `%APPDATA%\SweetPad\` (overridable with `--data-dir <path>`):

```text
%APPDATA%\SweetPad\
  settings.json      theme id, font family/size, word wrap, sidebar open, update check
  session.json       open tabs, active tab, cursor & scroll positions, window bounds
  index.json         note metadata (titles omitted for protected notes)
  notes/<id>.txt     plain notes (UTF-8)
  notes/<id>.spad    password-protected notes (Argon2id + XChaCha20-Poly1305)
  trash/             deleted notes (automatically purged after 30 days)
  plugins/<id>/      declarative theme plugins
  logs/sweetpad.log  rotating log (1 MB max, 1 backup; never logs note text or passwords)
```

## Themes & Plugins

To add a custom theme plugin, open the menu (`⋯` → **Open plugins folder**) and create a folder `%APPDATA%\SweetPad\plugins\solarized\` containing `plugin.toml` and your theme TOML file(s):

```toml
# %APPDATA%\SweetPad\plugins\solarized\plugin.toml
id = "solarized"
name = "Solarized"
version = "1.0.0"
description = "Solarized Dark theme"

[[contributes.themes]]
path = "themes/solarized-dark.toml"
```

```toml
# %APPDATA%\SweetPad\plugins\solarized\themes\solarized-dark.toml
id = "solarized-dark"
name = "Solarized Dark"
appearance = "dark"

[colors]
background = "#002b36"
foreground = "#839496"
muted = "#586e75"
border = "#073642"
accent = "#268bd2"
"sidebar.background" = "#073642"
"tab.active_background" = "#002b36"
"tab.inactive_background" = "#073642"
"editor.selection" = "#073642"
"editor.cursor" = "#93a1a1"
"editor.find_match" = "#b5890066"
"status_bar.background" = "#073642"
danger = "#dc322f"
```

Any omitted color keys automatically fall back to the built-in theme of the same `appearance` (`white` or `dark`). Click **Reload plugins** in the `⋯` menu to apply changes without restarting.

## Building, Testing & Releasing

```bash
make dev            # Run in debug mode
make build          # Build release binary (target/release/sweetpad.exe)
make run            # Build and run release binary
make test           # Run core, app, xtask, and release script tests
make lint           # Run cargo fmt --check and cargo clippy -D warnings
make measure        # Measure release startup time (scripts/measure-startup.ps1)
make installer      # Build per-user NSIS installer (requires makensis on PATH)
make release        # Tag and push next patch release (or V=minor / V=major / V=X.Y.Z)
```

## Specs

- Design: [docs/specs/sweetpad-v1/design.md](docs/specs/sweetpad-v1/design.md)
- Implementation Plan: [docs/specs/sweetpad-v1/plan.md](docs/specs/sweetpad-v1/plan.md)
