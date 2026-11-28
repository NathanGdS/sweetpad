# Rename, trash and the trash view

## Why

Closing a tab must only close it. Removing a note is a separate, deliberate action,
and a removed note must be recoverable from inside SweetPad (not the Windows recycle bin)
until it is purged after 30 days.

## Goals

- The tab close button (and middle click) only closes the tab. The note stays in
  "Recent notes". (Already true; pinned by a test.)
- Right click on a tab or a sidebar row opens a context menu: **Rename…**, **Move to trash**.
- The `⋯` menu keeps "Move to trash" for the active note and gains "Show trash".
- Moving to trash does not ask: it can be undone from the trash view.
- The sidebar has a **Trash** entry. The trash view lists trashed notes, newest first,
  with when each was deleted. Each row: **Restore**, **Delete forever** (asks first).
  The view has **Empty trash** (asks first).
- Rename sets a name shown instead of the first line (tabs, sidebar, quick switcher,
  window title, trash). An empty name goes back to the first line.

## Non-goals

- Renaming the linked file on disk. Rename changes the note's name in SweetPad only.
- Opening a trashed note without restoring it.

## Constraints

- Every write goes through the `DiskWriter`. Permanent deletion wipes the file.
- A protected note's title or name never reaches the disk in plain text: Rename is
  disabled for protected notes, and protecting a note clears its name.
- Old installs have files in `trash/` with no index entry: they show up in the trash view.

## Approaches

1. **Trash entries in `index.json`** (`Index.trash: Vec<TrashedNote { meta, deleted_at }>`).
   One file, one writer queue, the name survives trash and restore. Load reconciles
   entries with `trash/`. **Picked.**
2. Scan `trash/` and read each file's first line. No schema change, but the custom name
   and dates are lost, and the scan does disk work on the UI thread.
3. A separate `trash.json`. Two files that must agree; more failure cases than (1).

## Design

- Core `Index`: `trash_note(id, now)`, `restore(id)`, `forget_trashed(id)`, `trashed()`.
  `NoteMeta.name: Option<String>`, `NoteMeta::label()` = name, else title.
- Core `Store`: `trashed_path(&TrashedNote)`. On load: drop entries whose file is gone,
  put back notes whose move to `trash/` never happened, add orphan `trash/` files.
- App `Notes`: `delete` moves the entry to the trash list and the file to `trash/`;
  `restore`, `delete_forever`, `empty_trash`, `rename`. Expired entries are hidden.
- UI: the `⋯` menu can open at the mouse as a context menu; a small rename prompt
  (one-line field, Enter saves, Esc cancels); the sidebar switches between
  "Recent notes" and "Trash".
