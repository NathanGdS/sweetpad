# AGENTS.md

Instructions for AI agents working in this repository.

## Project

SweetPad: a fast, minimal notepad desktop app for Windows. Stack: Rust + GPUI (Zed `main`, pinned rev).

- Design: `docs/specs/sweetpad-v1/design.md`
- Plan: `docs/specs/sweetpad-v1/plan.md`

## Specs

Every spec lives in `docs/specs/<spec-title>/` (kebab-case): `design.md`, `plan.md` and any other document of that spec. Don't use `docs/superpowers/` or any other place.

## Layout

```
crates/sweetpad-core   GPUI-free, network-free logic (buffer, storage, crypto, themes, plugins, update verification)
crates/sweetpad-app    GPUI app (binary "sweetpad"): views, editor element, autosave, single instance, updater
xtask                  release helpers (keygen, sign, manifest, icon)
installer/             NSIS per-user installer (sweetpad.nsi)
scripts/               release.sh, release_test.sh, measure-startup.ps1
```

## Commands

- `make dev`: run debug build
- `make build`: build `target/release/sweetpad.exe`
- `make test`: run `test-core`, `test-app` (`sweetpad-app` + `xtask`), and `test-scripts` (`scripts/release_test.sh`)
- `make lint`: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`
- `make measure`: run `scripts/measure-startup.ps1` (verifies median `startup_ms < 300 ms`)
- `make installer`: build NSIS installer in `dist-release/`
- `make release`: run `scripts/release.sh` (tags and pushes `v*` to trigger `.github/workflows/release.yml`)

## Rules

- GPUI is pinned to rev `96362135eb98a011ac17b56a5c90cf77f9f597f1` (gpui, gpui_platform, dev gpui with `test-support`). Never an unpinned branch. Use the git-main API flavor (`gpui_platform::application()`).
- `sweetpad-core` must not depend on `gpui` or any network crate.
- Never lose text: every write goes through the `DiskWriter` (atomic, serialized).
- Never log note text or passwords.
- UI copy in English, sentence case. Code comments in English, short, explaining why.
- Line endings LF in the repo (`.gitattributes`).

## Tests

- TDD: write the test, watch it fail, implement, watch it pass.
- Before saying a task is done: `make lint` and `make test` green, and `make build` producing the exe.

## Git

- Atomic Conventional Commits (`feat(core): ...`, `fix(app): ...`).
- Branch per change: `feature/*`, `fix/*`, `docs/*`. One PR per change, merged after CI is green.
- **Never** add `Co-Authored-By` or any co-authorship line.
- Never commit artifacts (`target/`, `*.exe`, `dist-release/`, `.superpowers/`).
