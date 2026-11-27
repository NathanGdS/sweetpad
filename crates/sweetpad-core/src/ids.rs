//! Note identifiers.

use serde::{Deserialize, Serialize};

/// A note's id: a ULID string (26 chars, time-ordered), also used as its file name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoteId(String);

impl NoteId {
    /// A new id; later ids sort after earlier ones (millisecond precision).
    pub fn generate() -> NoteId {
        NoteId(ulid::Ulid::new().to_string())
    }

    /// Accepts only canonical ULIDs, so an id is always safe to use as a file name.
    pub fn parse(s: &str) -> Option<NoteId> {
        let ulid = ulid::Ulid::from_string(s).ok()?;
        let canonical = ulid.to_string();
        (canonical == s).then_some(NoteId(canonical))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for NoteId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn note_ids_are_unique_and_sortable() {
        let ids: Vec<NoteId> = (0..1000).map(|_| NoteId::generate()).collect();
        let unique: HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), 1000);
        assert!(ids.iter().all(|id| id.as_str().len() == 26));
        std::thread::sleep(std::time::Duration::from_millis(2));
        let later = NoteId::generate();
        assert!(ids.iter().all(|id| *id < later));
    }

    #[test]
    fn parse_accepts_generated_ids() {
        let id = NoteId::generate();
        assert_eq!(NoteId::parse(id.as_str()), Some(id));
    }

    #[test]
    fn parse_rejects_garbage() {
        assert_eq!(NoteId::parse("../x"), None);
        assert_eq!(NoteId::parse(""), None);
        assert_eq!(NoteId::parse("01ARZ3NDEKTSV4RRFFQ69G5FA"), None); // 25 chars
        assert_eq!(NoteId::parse("01arz3ndektsv4rrffq69g5fav"), None); // lowercase
    }

    #[test]
    fn serializes_as_plain_string() {
        let id = NoteId::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            "\"01ARZ3NDEKTSV4RRFFQ69G5FAV\""
        );
    }
}
