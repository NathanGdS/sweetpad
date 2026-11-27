//! What was open when SweetPad closed, kept in `session.json`.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::index::{Index, NoteId};

/// Smallest window size worth restoring; anything smaller is treated as broken.
const MIN_WINDOW_SIDE: f32 = 200.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<TabState>,
    pub active: Option<usize>,
    pub window: Option<WindowState>,
}

/// One open tab: its note, selection (byte offsets) and vertical scroll.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabState {
    pub note: NoteId,
    pub anchor: usize,
    pub head: usize,
    pub scroll_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Session {
    /// Drops tabs whose note no longer exists (or that repeat a note), keeps `active` on
    /// the same note when it survives, and forgets a window too small to be real.
    pub fn sanitize(&mut self, index: &Index) {
        let active_note = self
            .active
            .and_then(|i| self.tabs.get(i))
            .map(|t| t.note.clone());
        let mut seen = HashSet::new();
        self.tabs
            .retain(|t| index.get(&t.note).is_some() && seen.insert(t.note.clone()));
        self.active = if self.tabs.is_empty() {
            None
        } else {
            let kept = active_note.and_then(|n| self.tabs.iter().position(|t| t.note == n));
            Some(kept.unwrap_or_else(|| self.active.unwrap_or(0).min(self.tabs.len() - 1)))
        };
        if self
            .window
            .is_some_and(|w| w.width < MIN_WINDOW_SIDE || w.height < MIN_WINDOW_SIDE)
        {
            self.window = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Index, NoteMeta};

    const A: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAA";
    const B: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAB";
    const C: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAC";

    fn tab(id: &str) -> TabState {
        TabState {
            note: NoteId::parse(id).unwrap(),
            anchor: 1,
            head: 2,
            scroll_y: 3.0,
        }
    }

    fn index_with(ids: &[&str]) -> Index {
        let mut index = Index::default();
        for id in ids {
            index.upsert(NoteMeta::new(NoteId::parse(id).unwrap(), 0, None));
        }
        index
    }

    #[test]
    fn session_sanitize_drops_missing_and_duplicates() {
        let mut s = Session {
            tabs: vec![tab(A), tab(B), tab(A), tab(C)],
            active: Some(3),
            window: None,
        };
        s.sanitize(&index_with(&[A, C]));
        let ids: Vec<_> = s.tabs.iter().map(|t| t.note.as_str()).collect();
        assert_eq!(ids, vec![A, C]);
        assert_eq!(s.active, Some(1), "active tab C keeps pointing at C");
    }

    #[test]
    fn session_sanitize_clamps_active() {
        let mut s = Session {
            tabs: vec![tab(A)],
            active: Some(9),
            window: None,
        };
        s.sanitize(&index_with(&[A]));
        assert_eq!(s.active, Some(0));
        let mut empty = Session {
            tabs: vec![tab(B)],
            active: Some(0),
            window: None,
        };
        empty.sanitize(&index_with(&[A]));
        assert_eq!(empty.active, None);
    }

    #[test]
    fn session_sanitize_drops_tiny_window() {
        let mut s = Session {
            tabs: vec![],
            active: None,
            window: Some(WindowState {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 600.0,
                maximized: false,
            }),
        };
        s.sanitize(&Index::default());
        assert_eq!(s.window, None);
    }

    #[test]
    fn session_round_trip() {
        let s = Session {
            tabs: vec![tab(A)],
            active: Some(0),
            window: Some(WindowState {
                x: 10.0,
                y: 20.0,
                width: 900.0,
                height: 600.0,
                maximized: true,
            }),
        };
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let empty: Session = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Session::default());
    }
}
