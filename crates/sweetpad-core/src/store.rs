//! Where SweetPad keeps its files, and the reads that happen outside the disk writer.
//!
//! Layout under the data root (`%APPDATA%\SweetPad`):
//! `settings.json`, `session.json`, `index.json`, `notes/<id>.txt|.spad`,
//! `trash/<id>.<deleted_at_ms>.<ext>`, `plugins/`, `logs/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub use crate::index::{Index, NoteId, NoteMeta, TrashedNote};
use crate::note::title_from_content;

/// Trashed notes are deleted for good after 30 days.
pub const TRASH_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

const PLAIN_EXT: &str = "txt";
const SEALED_EXT: &str = "spad";

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store { root }
    }

    /// `%APPDATA%\SweetPad` (the roaming data dir on other platforms).
    pub fn default_root() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("SweetPad")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn notes_dir(&self) -> PathBuf {
        self.root.join("notes")
    }

    pub fn trash_dir(&self) -> PathBuf {
        self.root.join("trash")
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.root.join("plugins")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn session_path(&self) -> PathBuf {
        self.root.join("session.json")
    }

    pub fn index_path(&self) -> PathBuf {
        self.root.join("index.json")
    }

    pub fn plain_path(&self, id: &NoteId) -> PathBuf {
        self.notes_dir().join(format!("{id}.{PLAIN_EXT}"))
    }

    pub fn sealed_path(&self, id: &NoteId) -> PathBuf {
        self.notes_dir().join(format!("{id}.{SEALED_EXT}"))
    }

    /// Loads `index.json`, rebuilding it from `notes/` when it is missing or unreadable,
    /// then repairs notes left half-protected by a crash (see `reconcile`).
    pub fn load_index(&self) -> Index {
        self.load_index_repaired().0
    }

    /// Like [`Store::load_index`], and also says whether the result differs from
    /// `index.json` (rebuilt or repaired), so the caller writes it back: a plain title
    /// left there after protecting must not stay on disk.
    pub fn load_index_repaired(&self) -> (Index, bool) {
        let path = self.index_path();
        let (mut index, rebuilt) = if !path.exists() {
            (self.rebuild_index(), true)
        } else if !readable(&path) {
            // Held by another process (antivirus, backup): an empty index here would be
            // saved over the real one, so rebuild from the note files instead.
            log::warn!("index.json can't be read; rebuilding from notes/");
            (self.rebuild_index(), true)
        } else {
            let index: Index = crate::fsio::read_json_or_default(&path);
            if path.exists() {
                (index, false)
            } else {
                // The file was corrupt and has been moved aside.
                (self.rebuild_index(), true)
            }
        };
        let before = index.clone();
        self.sync_trash(&mut index);
        self.add_missing(&mut index);
        self.reconcile(&mut index);
        // A first run (nothing on disk yet) has nothing worth writing.
        let repaired = (rebuilt && !index.notes.is_empty()) || index != before;
        (index, repaired)
    }

    /// Makes the trash list match `trash/`: entries whose file is gone (purged) are
    /// dropped, a note whose move to `trash/` never happened is put back, and files
    /// trashed by older versions (no entry) are listed.
    fn sync_trash(&self, index: &mut Index) {
        for entry in std::mem::take(&mut index.trash) {
            let id = entry.meta.id.clone();
            if self.trashed_path(&entry).exists() {
                index.trash.push(entry);
            } else if (self.plain_path(&id).exists() || self.sealed_path(&id).exists())
                && index.get(&id).is_none()
            {
                index.upsert(entry.meta);
            }
        }
        let Ok(files) = fs::read_dir(self.trash_dir()) else {
            return;
        };
        for file in files.flatten() {
            let name = file.file_name();
            let Some((id, deleted_at, ext)) = name.to_str().and_then(parse_trash_name) else {
                continue;
            };
            let listed = index.trash.iter().any(|t| t.meta.id == id) || index.get(&id).is_some();
            if !listed
                && let Some(meta) = meta_from_parts(id, ext, &file.path(), file.metadata().ok())
            {
                index.trash.push(TrashedNote { meta, deleted_at });
            }
        }
    }

    /// Adds notes whose file is in `notes/` but not in the index (an index write that
    /// failed before quitting), so they are never lost from view.
    fn add_missing(&self, index: &mut Index) {
        let Ok(entries) = fs::read_dir(self.notes_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let known = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(NoteId::parse)
                .is_some_and(|id| index.get(&id).is_some());
            if !known && let Some(meta) = meta_from_file(&path, entry.metadata().ok()) {
                index.upsert(meta);
            }
        }
    }

    /// Builds an index by scanning `notes/`. Files whose name is not a note id are skipped.
    pub fn rebuild_index(&self) -> Index {
        let mut index = Index::default();
        let Ok(entries) = fs::read_dir(self.notes_dir()) else {
            return index;
        };
        for entry in entries.flatten() {
            let Some(meta) = meta_from_file(&entry.path(), entry.metadata().ok()) else {
                continue;
            };
            match index.get(&meta.id) {
                // A .spad wins over a stray .txt of the same note.
                Some(existing) if existing.protected => {}
                _ => index.upsert(meta),
            }
        }
        index
    }

    /// Repairs notes whose files and index entry disagree after a crash or a failed write.
    ///
    /// With both a `.spad` and a `.txt`, the newer file is the note: protecting writes the
    /// `.spad` after the `.txt` existed (ties go to the `.spad`), while a `.txt` edited
    /// after removing protection is newer than the leftover `.spad`. The other file is
    /// wiped. With one file, the protected flag follows that file.
    fn reconcile(&self, index: &mut Index) {
        for meta in &mut index.notes {
            let plain = self.plain_path(&meta.id);
            let sealed = self.sealed_path(&meta.id);
            let keep_plain = match (plain.exists(), sealed.exists()) {
                (true, true) => {
                    let keep_plain = modified_ms(&plain) > modified_ms(&sealed);
                    let stray = if keep_plain { &sealed } else { &plain };
                    if let Err(e) = crate::fsio::wipe_file(stray) {
                        log::warn!("can't remove stray copy {}: {e}", stray.display());
                    }
                    keep_plain
                }
                (false, true) => false,
                (true, false) if meta.protected => true,
                _ => continue,
            };
            if keep_plain {
                let content = fs::read_to_string(&plain).unwrap_or_default();
                meta.protected = false;
                meta.title = Some(title_from_content(&content));
            } else {
                meta.protected = true;
                meta.title = None;
            }
        }
        // A protected note's name, like its title, must not stay on disk in plain text.
        for meta in index.notes.iter_mut().filter(|m| m.protected) {
            meta.name = None;
        }
    }

    pub fn read_plain(&self, id: &NoteId) -> io::Result<String> {
        let bytes = fs::read(self.plain_path(id))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn read_sealed(&self, id: &NoteId) -> io::Result<Vec<u8>> {
        fs::read(self.sealed_path(id))
    }

    /// Where a note file goes when deleted: `trash/<id>.<now_ms>.<ext>`, so the deletion
    /// time survives copies and renames.
    pub fn trash_path(&self, id: &NoteId, ext: &str, now_ms: i64) -> PathBuf {
        self.trash_dir().join(format!("{id}.{now_ms}.{ext}"))
    }

    /// The file of a trashed note.
    pub fn trashed_path(&self, entry: &TrashedNote) -> PathBuf {
        let ext = if entry.meta.protected {
            SEALED_EXT
        } else {
            PLAIN_EXT
        };
        self.trash_path(&entry.meta.id, ext, entry.deleted_at)
    }

    /// Permanently deletes trashed files older than [`TRASH_RETENTION_MS`]. Names that
    /// don't parse and deletion times in the future are left alone.
    pub fn purge_trash(&self, now_ms: i64) -> io::Result<usize> {
        let entries = match fs::read_dir(self.trash_dir()) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut purged = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(deleted_at) = name.to_str().and_then(trash_deleted_at) else {
                continue;
            };
            if deleted_at <= now_ms && now_ms - deleted_at > TRASH_RETENTION_MS {
                match fs::remove_file(entry.path()) {
                    Ok(()) => purged += 1,
                    Err(e) => log::warn!("can't purge {}: {e}", entry.path().display()),
                }
            }
        }
        Ok(purged)
    }
}

/// `<id>.<deleted_at_ms>.<ext>` → `deleted_at_ms`.
fn trash_deleted_at(name: &str) -> Option<i64> {
    parse_trash_name(name).map(|(_, deleted_at, _)| deleted_at)
}

/// `<id>.<deleted_at_ms>.<ext>` → its parts.
fn parse_trash_name(name: &str) -> Option<(NoteId, i64, &str)> {
    let mut parts = name.split('.');
    let id = NoteId::parse(parts.next()?)?;
    let deleted_at = parts.next()?.parse().ok()?;
    let ext = parts.next()?;
    parts.next().is_none().then_some((id, deleted_at, ext))
}

/// Index entry for a file in `notes/` (None if its name isn't `<id>.txt` / `<id>.spad`).
fn meta_from_file(path: &Path, metadata: Option<fs::Metadata>) -> Option<NoteMeta> {
    let stem = path.file_stem().and_then(|s| s.to_str())?;
    let ext = path.extension().and_then(|s| s.to_str())?;
    meta_from_parts(NoteId::parse(stem)?, ext, path, metadata)
}

/// Index entry for note `id` stored in `path` (None unless `ext` is `txt` or `spad`).
fn meta_from_parts(
    id: NoteId,
    ext: &str,
    path: &Path,
    metadata: Option<fs::Metadata>,
) -> Option<NoteMeta> {
    let updated = metadata
        .as_ref()
        .and_then(|m| m.modified().ok())
        .map(system_time_ms)
        .unwrap_or(0);
    let created = metadata
        .as_ref()
        .and_then(|m| m.created().ok())
        .map(system_time_ms)
        .unwrap_or(updated);
    let mut meta = match ext {
        PLAIN_EXT => {
            let content = fs::read_to_string(path).unwrap_or_default();
            NoteMeta::new(id, updated, Some(title_from_content(&content)))
        }
        SEALED_EXT => {
            let mut meta = NoteMeta::new(id, updated, None);
            meta.protected = true;
            meta
        }
        _ => return None,
    };
    meta.created = created.min(updated);
    Some(meta)
}

/// Tries to open `path` for reading a few times (another process may hold it briefly).
fn readable(path: &Path) -> bool {
    for attempt in 0..5 {
        if fs::File::open(path).is_ok() {
            return true;
        }
        if attempt < 4 {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
    false
}

fn modified_ms(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .map(system_time_ms)
        .unwrap_or(0)
}

fn system_time_ms(time: std::time::SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAA";
    const B: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAB";
    const C: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAC";

    fn id(s: &str) -> NoteId {
        NoteId::parse(s).unwrap()
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        std::fs::create_dir_all(store.notes_dir()).unwrap();
        (dir, store)
    }

    #[test]
    fn paths_are_under_root() {
        let store = Store::new(PathBuf::from("root"));
        assert_eq!(
            store.plain_path(&id(A)),
            Path::new("root/notes").join(format!("{A}.txt"))
        );
        assert_eq!(
            store.sealed_path(&id(A)),
            Path::new("root/notes").join(format!("{A}.spad"))
        );
        assert_eq!(store.index_path(), Path::new("root/index.json"));
        assert_eq!(store.settings_path(), Path::new("root/settings.json"));
        assert_eq!(store.session_path(), Path::new("root/session.json"));
        assert_eq!(store.plugins_dir(), Path::new("root/plugins"));
        assert_eq!(store.logs_dir(), Path::new("root/logs"));
        assert_eq!(store.trash_dir(), Path::new("root/trash"));
    }

    #[test]
    fn default_root_ends_with_sweetpad() {
        assert!(Store::default_root().ends_with("SweetPad"));
    }

    #[test]
    fn rebuild_index_from_notes_dir() {
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "Shopping\neggs").unwrap();
        std::fs::write(store.plain_path(&id(B)), "").unwrap();
        std::fs::write(store.sealed_path(&id(C)), b"SPAD....").unwrap();
        std::fs::write(store.notes_dir().join("junk.txt"), "x").unwrap();
        let index = store.rebuild_index();
        assert_eq!(index.notes.len(), 3);
        let a = index.get(&id(A)).unwrap();
        assert_eq!(a.title.as_deref(), Some("Shopping"));
        assert!(!a.protected);
        assert!(a.updated > 0);
        let c = index.get(&id(C)).unwrap();
        assert!(c.protected);
        assert_eq!(c.title, None);
    }

    #[test]
    fn load_index_rebuilds_when_missing() {
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "hello").unwrap();
        let index = store.load_index();
        assert_eq!(index.get(&id(A)).unwrap().title.as_deref(), Some("hello"));
    }

    #[test]
    fn load_index_rebuilds_when_corrupt() {
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "hello").unwrap();
        std::fs::write(store.index_path(), "{not json").unwrap();
        assert_eq!(store.load_index().notes.len(), 1);
    }

    #[test]
    fn load_index_reads_existing_file() {
        let (_dir, store) = store();
        let mut index = Index::default();
        index.upsert(NoteMeta::new(id(A), 42, Some("kept".into())));
        crate::fsio::write_json(&store.index_path(), &index).unwrap();
        assert_eq!(store.load_index(), index);
    }

    #[test]
    fn load_prefers_sealed_and_wipes_stray_plain() {
        let (_dir, store) = store();
        // A crash between writing the .spad and wiping the .txt while protecting a note.
        std::fs::write(store.plain_path(&id(A)), "secret").unwrap();
        std::fs::write(store.sealed_path(&id(A)), b"SPAD....").unwrap();
        let mut index = Index::default();
        index.upsert(NoteMeta::new(id(A), 1, Some("secret".into())));
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let loaded = store.load_index();
        assert!(!store.plain_path(&id(A)).exists());
        let meta = loaded.get(&id(A)).unwrap();
        assert!(meta.protected);
        assert_eq!(meta.title, None);
    }

    fn set_mtime(path: &Path, ms: u64) {
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + std::time::Duration::from_millis(ms))
            .unwrap();
    }

    #[test]
    fn newer_plain_copy_wins_over_a_leftover_sealed_one() {
        // Protection was removed, the .spad wipe failed, and the user kept editing.
        let (_dir, store) = store();
        std::fs::write(store.sealed_path(&id(A)), b"SPAD old").unwrap();
        std::fs::write(store.plain_path(&id(A)), "Edited for days").unwrap();
        set_mtime(&store.sealed_path(&id(A)), 1_000_000);
        set_mtime(&store.plain_path(&id(A)), 9_000_000);
        let mut index = Index::default();
        let mut meta = NoteMeta::new(id(A), 1, None);
        meta.protected = true; // the index write failed too
        index.upsert(meta);
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let loaded = store.load_index();
        assert_eq!(store.read_plain(&id(A)).unwrap(), "Edited for days");
        assert!(!store.sealed_path(&id(A)).exists());
        let meta = loaded.get(&id(A)).unwrap();
        assert!(!meta.protected);
        assert_eq!(meta.title.as_deref(), Some("Edited for days"));
    }

    #[test]
    fn lone_plain_file_clears_a_stale_protected_flag() {
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "Plain again").unwrap();
        let mut index = Index::default();
        let mut meta = NoteMeta::new(id(A), 1, None);
        meta.protected = true;
        index.upsert(meta);
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let meta = store.load_index().get(&id(A)).unwrap().clone();
        assert!(
            !meta.protected,
            "opens as a plain note, not a damaged locked one"
        );
        assert_eq!(meta.title.as_deref(), Some("Plain again"));
    }

    #[test]
    fn load_says_when_the_index_needs_saving() {
        let (_dir, store) = store();
        std::fs::write(store.sealed_path(&id(A)), b"SPAD").unwrap();
        let mut index = Index::default();
        // The index write after protecting failed: the plain title is still there.
        index.upsert(NoteMeta::new(id(A), 1, Some("Secret title".into())));
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let (loaded, repaired) = store.load_index_repaired();
        assert!(repaired);
        assert_eq!(loaded.get(&id(A)).unwrap().title, None);

        crate::fsio::write_json(&store.index_path(), &loaded).unwrap();
        let (_, repaired) = store.load_index_repaired();
        assert!(!repaired, "a consistent index needs no write");
    }

    fn trashed(index: &Index, s: &str) -> Option<crate::index::TrashedNote> {
        index.trash.iter().find(|t| t.meta.id == id(s)).cloned()
    }

    #[test]
    fn trashed_path_follows_protection_and_deletion_time() {
        let store = Store::new(PathBuf::from("root"));
        let mut index = Index::default();
        index.upsert(NoteMeta::new(id(A), 1, None));
        let mut sealed = NoteMeta::new(id(B), 1, None);
        sealed.protected = true;
        index.upsert(sealed);
        let a = index.trash_note(&id(A), 7).unwrap().clone();
        let b = index.trash_note(&id(B), 8).unwrap().clone();
        assert_eq!(store.trashed_path(&a), store.trash_path(&id(A), "txt", 7));
        assert_eq!(store.trashed_path(&b), store.trash_path(&id(B), "spad", 8));
    }

    #[test]
    fn load_keeps_trash_entries_whose_file_is_there() {
        let (_dir, store) = store();
        std::fs::create_dir_all(store.trash_dir()).unwrap();
        let mut index = Index::default();
        let mut m = NoteMeta::new(id(A), 1, Some("First line".into()));
        m.name = Some("Named".into());
        index.upsert(m);
        let entry = index.trash_note(&id(A), 5).unwrap().clone();
        std::fs::write(store.trashed_path(&entry), "First line").unwrap();
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let (loaded, repaired) = store.load_index_repaired();
        assert!(!repaired);
        assert_eq!(
            trashed(&loaded, A).unwrap().meta.name.as_deref(),
            Some("Named")
        );
        assert!(loaded.get(&id(A)).is_none(), "not added back as a note");
    }

    #[test]
    fn load_drops_trash_entries_whose_file_is_gone() {
        let (_dir, store) = store();
        let mut index = Index::default();
        index.upsert(NoteMeta::new(id(A), 1, None));
        index.trash_note(&id(A), 5);
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let (loaded, repaired) = store.load_index_repaired();
        assert!(repaired);
        assert!(loaded.trash.is_empty(), "purged or deleted elsewhere");
    }

    #[test]
    fn load_puts_back_a_note_whose_move_to_trash_never_happened() {
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "Still here").unwrap();
        let mut index = Index::default();
        index.upsert(NoteMeta::new(id(A), 1, Some("Still here".into())));
        index.trash_note(&id(A), 5);
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let (loaded, repaired) = store.load_index_repaired();
        assert!(repaired);
        assert!(loaded.trash.is_empty());
        assert_eq!(loaded.notes.len(), 1, "back once, not twice");
        assert_eq!(
            loaded.get(&id(A)).unwrap().title.as_deref(),
            Some("Still here")
        );
    }

    #[test]
    fn load_lists_trash_files_from_older_versions() {
        let (_dir, store) = store();
        std::fs::create_dir_all(store.trash_dir()).unwrap();
        std::fs::write(store.trash_path(&id(A), "txt", 40), "Old note\nbody").unwrap();
        std::fs::write(store.trash_path(&id(B), "spad", 50), b"SPAD").unwrap();
        std::fs::write(store.trash_dir().join("junk.txt"), "x").unwrap();
        crate::fsio::write_json(&store.index_path(), &Index::default()).unwrap();

        let (loaded, repaired) = store.load_index_repaired();
        assert!(repaired);
        let a = trashed(&loaded, A).unwrap();
        assert_eq!(a.deleted_at, 40);
        assert_eq!(a.meta.title.as_deref(), Some("Old note"));
        let b = trashed(&loaded, B).unwrap();
        assert!(b.meta.protected && b.meta.title.is_none());
        assert_eq!(loaded.trash.len(), 2, "junk is ignored");
        assert!(loaded.notes.is_empty());
    }

    #[test]
    fn a_protected_note_never_keeps_a_name() {
        let (_dir, store) = store();
        std::fs::write(store.sealed_path(&id(A)), b"SPAD").unwrap();
        let mut index = Index::default();
        let mut m = NoteMeta::new(id(A), 1, None);
        m.protected = true;
        m.name = Some("Leaky".into());
        index.upsert(m);
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let (loaded, repaired) = store.load_index_repaired();
        assert!(repaired);
        assert_eq!(loaded.get(&id(A)).unwrap().name, None);
    }

    #[test]
    fn notes_missing_from_the_index_are_added_back() {
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "Known").unwrap();
        std::fs::write(store.plain_path(&id(B)), "Orphan").unwrap();
        let mut index = Index::default();
        index.upsert(NoteMeta::new(id(A), 1, Some("Known".into())));
        crate::fsio::write_json(&store.index_path(), &index).unwrap();

        let loaded = store.load_index();
        assert_eq!(loaded.get(&id(B)).unwrap().title.as_deref(), Some("Orphan"));
        assert_eq!(loaded.get(&id(A)).unwrap().title.as_deref(), Some("Known"));
    }

    #[cfg(windows)]
    #[test]
    fn unreadable_index_is_rebuilt_not_emptied() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "Still here").unwrap();
        let mut index = Index::default();
        index.upsert(NoteMeta::new(id(A), 1, Some("Still here".into())));
        crate::fsio::write_json(&store.index_path(), &index).unwrap();
        // Another process holds index.json without sharing it.
        let _lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(store.index_path())
            .unwrap();

        let loaded = store.load_index();
        assert!(
            loaded.get(&id(A)).is_some(),
            "notes are rebuilt from notes/"
        );
    }

    #[test]
    fn read_plain_and_sealed() {
        let (_dir, store) = store();
        std::fs::write(store.plain_path(&id(A)), "text").unwrap();
        std::fs::write(store.sealed_path(&id(B)), b"bytes").unwrap();
        assert_eq!(store.read_plain(&id(A)).unwrap(), "text");
        assert_eq!(store.read_sealed(&id(B)).unwrap(), b"bytes");
    }

    #[test]
    fn trash_path_encodes_deletion_time() {
        let store = Store::new(PathBuf::from("root"));
        let p = store.trash_path(&id(A), "txt", 1_700_000_000_000);
        assert_eq!(
            p,
            Path::new("root/trash").join(format!("{A}.1700000000000.txt"))
        );
    }

    #[test]
    fn purge_trash_deletes_only_expired() {
        let (_dir, store) = store();
        let day = 24 * 60 * 60 * 1000;
        let now = 100 * day;
        std::fs::create_dir_all(store.trash_dir()).unwrap();
        let expired = store.trash_path(&id(A), "txt", now - 31 * day);
        let recent = store.trash_path(&id(B), "spad", now - 29 * day);
        let future = store.trash_path(&id(C), "txt", now + day);
        let garbage = store.trash_dir().join("garbage.txt");
        for p in [&expired, &recent, &future, &garbage] {
            std::fs::write(p, "x").unwrap();
        }
        assert_eq!(store.purge_trash(now).unwrap(), 1);
        assert!(!expired.exists());
        assert!(recent.exists() && future.exists() && garbage.exists());
    }

    #[test]
    fn purge_trash_without_folder_is_zero() {
        let (_dir, store) = store();
        assert_eq!(store.purge_trash(0).unwrap(), 0);
    }
}
