//! Undo and redo, with typing grouped into words.

pub use crate::buffer::{Buffer, Edit};
pub use crate::selection::Selection;

/// Typing pauses longer than this start a new undo step.
pub const GROUP_IDLE_MS: u64 = 1000;
/// Oldest steps are dropped past this many.
pub const MAX_UNDO: usize = 1000;

/// How an edit was made; decides whether it joins the previous undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// Typed text.
    Insert,
    /// Backspace / Delete.
    Delete,
    /// Paste, cut, word delete, newline...: always its own step.
    Other,
}

#[derive(Debug)]
struct Transaction {
    edits: Vec<Edit>,
    before: Selection,
    after: Selection,
    kind: EditKind,
    last_ms: u64,
    open: bool,
}

#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
}

impl History {
    /// Records an edit already applied to the buffer. `before`/`after` are the
    /// selections around it, restored by undo/redo.
    pub fn record(
        &mut self,
        edit: Edit,
        before: Selection,
        after: Selection,
        kind: EditKind,
        now_ms: u64,
    ) {
        self.redo.clear();
        if let Some(last) = self.undo.last_mut()
            && joins(last, &edit, kind, now_ms)
        {
            last.edits.push(edit);
            last.after = after;
            last.last_ms = now_ms;
            return;
        }
        self.undo.push(Transaction {
            edits: vec![edit],
            before,
            after,
            kind,
            last_ms: now_ms,
            open: kind != EditKind::Other,
        });
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    /// The next edit starts a new step (cursor jumps, focus changes, saves).
    pub fn break_group(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.open = false;
        }
    }

    /// Reverts the last step; returns the selection to restore.
    pub fn undo(&mut self, buffer: &mut Buffer) -> Option<Selection> {
        let mut txn = self.undo.pop()?;
        for edit in txn.edits.iter().rev() {
            buffer.apply(&edit.inverse());
        }
        txn.open = false;
        let selection = txn.before;
        self.redo.push(txn);
        Some(selection)
    }

    /// Re-applies the last undone step; returns the selection to restore.
    pub fn redo(&mut self, buffer: &mut Buffer) -> Option<Selection> {
        let txn = self.redo.pop()?;
        for edit in &txn.edits {
            buffer.apply(edit);
        }
        let selection = txn.after;
        self.undo.push(txn);
        Some(selection)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

fn joins(txn: &Transaction, edit: &Edit, kind: EditKind, now_ms: u64) -> bool {
    if !txn.open || txn.kind != kind || now_ms.saturating_sub(txn.last_ms) > GROUP_IDLE_MS {
        return false;
    }
    let Some(prev) = txn.edits.last() else {
        return false;
    };
    match kind {
        EditKind::Insert => {
            let prev_end = prev.range.start + prev.new_text.len();
            let starts_word_gap = edit.new_text.chars().all(char::is_whitespace)
                && prev
                    .new_text
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_whitespace());
            edit.old_text.is_empty() && edit.range.start == prev_end && !starts_word_gap
        }
        EditKind::Delete => {
            edit.new_text.is_empty()
                && (edit.range.end == prev.range.start || edit.range.start == prev.range.start)
        }
        EditKind::Other => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test harness: a buffer plus history, typing one char at a time like the editor.
    struct Doc {
        buffer: Buffer,
        history: History,
        sel: Selection,
        now: u64,
    }

    impl Doc {
        fn new(text: &str) -> Doc {
            Doc {
                buffer: Buffer::new(text),
                history: History::default(),
                sel: Selection::caret(text.len()),
                now: 0,
            }
        }

        fn edit(&mut self, range: std::ops::Range<usize>, text: &str, kind: EditKind) {
            let before = self.sel;
            let edit = self.buffer.replace(range.clone(), text);
            self.sel = Selection::caret(range.start + text.len());
            self.history.record(edit, before, self.sel, kind, self.now);
        }

        fn type_str(&mut self, s: &str) {
            for c in s.chars() {
                let at = self.sel.head;
                self.edit(at..at, &c.to_string(), EditKind::Insert);
                self.now += 50;
            }
        }

        fn backspace(&mut self) {
            let at = self.sel.head;
            let prev = self.buffer.prev_grapheme(at);
            self.edit(prev..at, "", EditKind::Delete);
            self.now += 50;
        }

        fn undo(&mut self) -> bool {
            match self.history.undo(&mut self.buffer) {
                Some(sel) => {
                    self.sel = sel;
                    true
                }
                None => false,
            }
        }

        fn redo(&mut self) -> bool {
            match self.history.redo(&mut self.buffer) {
                Some(sel) => {
                    self.sel = sel;
                    true
                }
                None => false,
            }
        }
    }

    #[test]
    fn typing_a_word_is_one_undo() {
        let mut d = Doc::new("");
        d.type_str("hello");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "");
        assert!(!d.undo());
    }

    #[test]
    fn space_after_word_starts_group() {
        let mut d = Doc::new("");
        d.type_str("hi there");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "hi");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "");
    }

    #[test]
    fn idle_gap_splits_group() {
        let mut d = Doc::new("");
        d.type_str("ab");
        d.now += GROUP_IDLE_MS + 1;
        d.type_str("cd");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "ab");
    }

    #[test]
    fn break_group_splits_typing() {
        let mut d = Doc::new("");
        d.type_str("ab");
        d.history.break_group();
        d.type_str("cd");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "ab");
    }

    #[test]
    fn non_contiguous_typing_splits_group() {
        let mut d = Doc::new("");
        d.type_str("abc");
        d.sel = Selection::caret(0);
        d.type_str("x");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "abc");
    }

    #[test]
    fn backspaces_group_together() {
        let mut d = Doc::new("hello");
        d.backspace();
        d.backspace();
        d.backspace();
        assert_eq!(d.buffer.text(), "he");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "hello");
        assert_eq!(d.sel, Selection::caret(5));
    }

    #[test]
    fn paste_is_its_own_group() {
        let mut d = Doc::new("");
        d.type_str("ab");
        let at = d.sel.head;
        d.edit(at..at, "PASTED", EditKind::Other);
        d.type_str("c");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "abPASTED");
        assert!(d.undo());
        assert_eq!(d.buffer.text(), "ab");
    }

    #[test]
    fn redo_after_undo_and_cleared_by_new_edit() {
        let mut d = Doc::new("");
        d.type_str("one");
        assert!(d.undo());
        assert!(d.redo());
        assert_eq!(d.buffer.text(), "one");
        assert_eq!(d.sel, Selection::caret(3));
        assert!(d.undo());
        d.type_str("x");
        assert!(!d.redo());
    }

    #[test]
    fn undo_restores_selection() {
        let mut d = Doc::new("hello world");
        d.sel = Selection { anchor: 0, head: 5 };
        d.edit(0..5, "bye", EditKind::Other);
        assert!(d.undo());
        assert_eq!(d.sel, Selection { anchor: 0, head: 5 });
        assert_eq!(d.buffer.text(), "hello world");
    }

    #[test]
    fn history_is_capped() {
        let mut d = Doc::new("");
        for _ in 0..(MAX_UNDO + 1) {
            let at = d.sel.head;
            d.edit(at..at, "x", EditKind::Other);
        }
        let mut undos = 0;
        while d.undo() {
            undos += 1;
        }
        assert_eq!(undos, MAX_UNDO);
        assert_eq!(d.buffer.text(), "x");
    }
}
