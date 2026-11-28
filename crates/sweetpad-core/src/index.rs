//! The note index: metadata for every note, kept in `index.json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use crate::ids::NoteId;
pub use crate::note::LineEnding;

/// Size and modification time of a linked file when SweetPad last read or wrote it,
/// used to notice changes made by other programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    pub mtime_ms: i64,
    pub len: u64,
}

/// What the index knows about one note. Times are unix milliseconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteMeta {
    pub id: NoteId,
    pub created: i64,
    pub updated: i64,
    #[serde(default)]
    pub protected: bool,
    /// None for protected notes: their title must never reach the disk in plain text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Set by renaming; shown instead of the first line. None for protected notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_path: Option<PathBuf>,
    #[serde(default)]
    pub line_ending: LineEnding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_stamp: Option<FileStamp>,
    /// The note has edits not yet written to its linked file.
    #[serde(default)]
    pub file_dirty: bool,
}

impl NoteMeta {
    /// What the note is called: its name if it has a non-blank one, else its first line.
    pub fn label(&self) -> Option<&str> {
        self.name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .or(self.title.as_deref())
    }

    pub fn new(id: NoteId, now_ms: i64, title: Option<String>) -> NoteMeta {
        NoteMeta {
            id,
            created: now_ms,
            updated: now_ms,
            protected: false,
            title,
            name: None,
            linked_path: None,
            line_ending: LineEnding::default(),
            file_stamp: None,
            file_dirty: false,
        }
    }
}

const INDEX_VERSION: u32 = 1;

fn index_version() -> u32 {
    INDEX_VERSION
}

/// A note in the trash: its metadata as it was, and when it was moved there (unix ms).
/// Its file is `trash/<id>.<deleted_at>.<txt|spad>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrashedNote {
    pub meta: NoteMeta,
    pub deleted_at: i64,
}

/// Every note's metadata. Serialized as `{"version":1,"notes":[...],"trash":[...]}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Index {
    #[serde(default = "index_version")]
    version: u32,
    #[serde(default)]
    pub notes: Vec<NoteMeta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trash: Vec<TrashedNote>,
}

impl Index {
    pub fn get(&self, id: &NoteId) -> Option<&NoteMeta> {
        self.notes.iter().find(|m| &m.id == id)
    }

    pub fn get_mut(&mut self, id: &NoteId) -> Option<&mut NoteMeta> {
        self.notes.iter_mut().find(|m| &m.id == id)
    }

    /// Inserts `meta`, replacing any entry with the same id.
    pub fn upsert(&mut self, meta: NoteMeta) {
        self.version = INDEX_VERSION;
        match self.get_mut(&meta.id) {
            Some(existing) => *existing = meta,
            None => self.notes.push(meta),
        }
    }

    pub fn remove(&mut self, id: &NoteId) -> Option<NoteMeta> {
        let pos = self.notes.iter().position(|m| &m.id == id)?;
        Some(self.notes.remove(pos))
    }

    /// Moves a note to the trash list. None if it isn't a note (or is already trashed).
    pub fn trash_note(&mut self, id: &NoteId, now_ms: i64) -> Option<&TrashedNote> {
        let meta = self.remove(id)?;
        self.trash.push(TrashedNote {
            meta,
            deleted_at: now_ms,
        });
        self.trash.last()
    }

    /// Moves a trashed note back to the notes; returns its trash entry.
    pub fn restore(&mut self, id: &NoteId) -> Option<TrashedNote> {
        let trashed = self.forget_trashed(id)?;
        self.upsert(trashed.meta.clone());
        Some(trashed)
    }

    /// Drops a note from the trash list for good.
    pub fn forget_trashed(&mut self, id: &NoteId) -> Option<TrashedNote> {
        let pos = self.trash.iter().position(|t| &t.meta.id == id)?;
        Some(self.trash.remove(pos))
    }

    /// The trash, most recently deleted first.
    pub fn trashed(&self) -> Vec<&TrashedNote> {
        let mut trash: Vec<&TrashedNote> = self.trash.iter().collect();
        trash.sort_by(|a, b| {
            b.deleted_at
                .cmp(&a.deleted_at)
                .then_with(|| b.meta.id.cmp(&a.meta.id))
        });
        trash
    }

    /// Notes by last edit, newest first (ties: newest id first).
    pub fn recents(&self) -> Vec<&NoteMeta> {
        let mut notes: Vec<&NoteMeta> = self.notes.iter().collect();
        notes.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.id.cmp(&a.id)));
        notes
    }

    /// The note linked to `path`, if any. Windows paths compare case-insensitively.
    pub fn find_by_linked_path(&self, path: &Path) -> Option<&NoteMeta> {
        self.notes.iter().find(|m| {
            m.linked_path
                .as_deref()
                .is_some_and(|linked| same_path(linked, path))
        })
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str, updated: i64) -> NoteMeta {
        NoteMeta::new(
            NoteId::parse(id).unwrap(),
            updated,
            Some(format!("t{updated}")),
        )
    }

    const A: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAA";
    const B: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAB";
    const C: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAC";

    #[test]
    fn recents_sorted_by_updated_desc() {
        let mut index = Index::default();
        index.upsert(meta(A, 10));
        index.upsert(meta(B, 30));
        index.upsert(meta(C, 20));
        let order: Vec<_> = index.recents().iter().map(|m| m.updated).collect();
        assert_eq!(order, vec![30, 20, 10]);
    }

    #[test]
    fn recents_ties_break_by_id_desc() {
        let mut index = Index::default();
        index.upsert(meta(A, 5));
        index.upsert(meta(B, 5));
        assert_eq!(index.recents()[0].id.as_str(), B);
    }

    #[test]
    fn upsert_replaces_by_id() {
        let mut index = Index::default();
        index.upsert(meta(A, 1));
        index.upsert(meta(A, 2));
        assert_eq!(index.notes.len(), 1);
        assert_eq!(index.get(&NoteId::parse(A).unwrap()).unwrap().updated, 2);
    }

    #[test]
    fn label_prefers_the_name_over_the_first_line() {
        let mut m = meta(A, 1);
        assert_eq!(m.label(), Some("t1"));
        m.name = Some("Groceries".into());
        assert_eq!(m.label(), Some("Groceries"));
        m.name = Some("  ".into());
        assert_eq!(m.label(), Some("t1"), "a blank name doesn't count");
    }

    #[test]
    fn trash_and_restore_move_the_entry() {
        let mut index = Index::default();
        index.upsert(meta(A, 1));
        index.upsert(meta(B, 2));
        let a = NoteId::parse(A).unwrap();

        let trashed = index.trash_note(&a, 50).unwrap().clone();
        assert_eq!(trashed.deleted_at, 50);
        assert_eq!(trashed.meta.updated, 1);
        assert!(index.get(&a).is_none(), "gone from the notes");
        assert_eq!(index.trashed().len(), 1);
        assert!(index.trash_note(&a, 60).is_none(), "already trashed");

        let restored = index.restore(&a).unwrap();
        assert_eq!(restored.deleted_at, 50);
        assert!(index.get(&a).is_some());
        assert!(index.trashed().is_empty());
        assert!(index.restore(&a).is_none());
    }

    #[test]
    fn trashed_is_newest_first_and_forget_drops_it() {
        let mut index = Index::default();
        index.upsert(meta(A, 1));
        index.upsert(meta(B, 2));
        index.upsert(meta(C, 3));
        let [a, b, c] = [A, B, C].map(|s| NoteId::parse(s).unwrap());
        index.trash_note(&a, 30);
        index.trash_note(&b, 10);
        index.trash_note(&c, 20);
        let order: Vec<_> = index.trashed().iter().map(|t| t.meta.id.clone()).collect();
        assert_eq!(order, vec![a.clone(), c.clone(), b.clone()]);

        assert_eq!(index.forget_trashed(&c).unwrap().deleted_at, 20);
        assert_eq!(index.trashed().len(), 2);
        assert!(index.get(&c).is_none(), "forgetting doesn't restore");
    }

    #[test]
    fn trash_and_name_round_trip_and_old_json_still_loads() {
        let mut index = Index::default();
        let mut m = meta(A, 1);
        m.name = Some("Named".into());
        index.upsert(m);
        index.upsert(meta(B, 2));
        index.trash_note(&NoteId::parse(B).unwrap(), 9);
        let json = serde_json::to_string(&index).unwrap();
        let back: Index = serde_json::from_str(&json).unwrap();
        assert_eq!(back, index);

        let old = format!(r#"{{"version":1,"notes":[{{"id":"{A}","created":1,"updated":1}}]}}"#);
        let old: Index = serde_json::from_str(&old).unwrap();
        assert!(old.trashed().is_empty());
        assert_eq!(old.notes[0].name, None);
        assert!(
            !serde_json::to_string(&old).unwrap().contains("trash"),
            "an empty trash isn't written"
        );
    }

    #[test]
    fn remove_returns_meta() {
        let mut index = Index::default();
        index.upsert(meta(A, 1));
        let id = NoteId::parse(A).unwrap();
        assert_eq!(index.remove(&id).unwrap().updated, 1);
        assert!(index.get(&id).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn linked_path_lookup_ignores_case() {
        let mut index = Index::default();
        let mut m = meta(A, 1);
        m.linked_path = Some(PathBuf::from(r"C:\A\x.txt"));
        index.upsert(m);
        let found = index.find_by_linked_path(Path::new(r"c:\a\X.TXT"));
        assert_eq!(found.unwrap().id.as_str(), A);
        assert!(
            index
                .find_by_linked_path(Path::new(r"c:\a\y.txt"))
                .is_none()
        );
    }

    #[test]
    fn index_json_round_trip_and_version_field() {
        let mut index = Index::default();
        let mut m = meta(A, 1);
        m.file_stamp = Some(FileStamp {
            mtime_ms: 5,
            len: 9,
        });
        m.file_dirty = true;
        index.upsert(m);
        let json = serde_json::to_string(&index).unwrap();
        assert!(json.contains("\"version\":1"));
        let back: Index = serde_json::from_str(&json).unwrap();
        assert_eq!(back, index);
    }

    #[test]
    fn old_entries_without_optional_fields_parse() {
        let json = format!(
            r#"{{"version":1,"notes":[{{"id":"{A}","created":1,"updated":2,"protected":false}}]}}"#
        );
        let index: Index = serde_json::from_str(&json).unwrap();
        let m = &index.notes[0];
        assert_eq!(m.title, None);
        assert_eq!(m.line_ending, LineEnding::Crlf);
        assert!(!m.file_dirty);
    }

    #[test]
    fn protected_meta_serializes_without_title() {
        let mut m = meta(A, 1);
        m.protected = true;
        m.title = None;
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("title"), "{json}");
    }
}
