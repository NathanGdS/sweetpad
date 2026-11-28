//! The text of one note, with a line index. Positions are UTF-8 byte offsets, the unit
//! GPUI's text layout uses, always on char boundaries.

use std::ops::Range;

use unicode_segmentation::GraphemeCursor;

use crate::textfile::normalize_newlines;

/// A position as line and byte column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub line: usize,
    pub column: usize,
}

/// One replacement: `range` (in the text before the edit) went from `old_text` to
/// `new_text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub old_text: String,
    pub new_text: String,
}

impl Edit {
    /// The edit that undoes this one.
    pub fn inverse(&self) -> Edit {
        Edit {
            range: self.range.start..self.range.start + self.new_text.len(),
            old_text: self.new_text.clone(),
            new_text: self.old_text.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Buffer {
    text: String,
    /// Byte offset where each line starts; always begins with 0.
    line_starts: Vec<usize>,
}

impl Buffer {
    pub fn new(text: &str) -> Buffer {
        let text = normalize_newlines(text);
        let line_starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Buffer { text, line_starts }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// The byte range of `line`, without its `\n`. Lines past the end are empty at `len`.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let Some(&start) = self.line_starts.get(line) else {
            return self.len()..self.len();
        };
        let end = self
            .line_starts
            .get(line + 1)
            .map_or(self.len(), |next| next - 1);
        start..end
    }

    pub fn offset_to_point(&self, offset: usize) -> Point {
        let offset = self.clip(offset);
        let line = self.line_starts.partition_point(|&s| s <= offset) - 1;
        Point {
            line,
            column: offset - self.line_starts[line],
        }
    }

    /// Clamped to the end of the line (and to the last line).
    pub fn point_to_offset(&self, point: Point) -> usize {
        if point.line >= self.line_count() {
            return self.len();
        }
        let range = self.line_range(point.line);
        self.clip((range.start + point.column).min(range.end))
    }

    /// `offset` limited to the text and moved back to a char boundary.
    pub fn clip(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    pub fn slice(&self, range: Range<usize>) -> &str {
        &self.text[self.clip(range.start)..self.clip(range.end)]
    }

    /// Replaces `range` with `text` (newlines normalized) and returns what changed.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Edit {
        let start = self.clip(range.start);
        let end = self.clip(range.end).max(start);
        let new_text = normalize_newlines(text);
        let old_text = self.text[start..end].to_string();
        self.text.replace_range(start..end, &new_text);
        self.update_line_starts(start, end, &new_text);
        Edit {
            range: start..end,
            old_text,
            new_text,
        }
    }

    /// Applies an edit made by [`Buffer::replace`] (or its inverse).
    pub fn apply(&mut self, edit: &Edit) {
        self.replace(edit.range.clone(), &edit.new_text);
    }

    /// Like [`Buffer::clip`], but also moves back out of a grapheme (a letter plus its
    /// combining marks), so a caret from a click or a saved session never splits one.
    pub fn clip_grapheme(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        match cursor.is_boundary(&self.text, 0) {
            Ok(false) => self.prev_grapheme(offset),
            _ => offset,
        }
    }

    pub fn prev_grapheme(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        cursor
            .prev_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    pub fn next_grapheme(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        cursor
            .next_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(self.len())
    }

    /// Start of the word before `offset` (skipping spaces and punctuation first).
    pub fn prev_word_start(&self, offset: usize) -> usize {
        let before = &self.text[..self.clip(offset)];
        let mut chars = before.char_indices().rev().peekable();
        while chars.next_if(|&(_, c)| !is_word_char(c)).is_some() {}
        let mut start = chars.peek().map_or(0, |&(i, c)| i + c.len_utf8());
        while let Some((i, _)) = chars.next_if(|&(_, c)| is_word_char(c)) {
            start = i;
        }
        start
    }

    /// End of the word after `offset` (skipping spaces and punctuation first).
    pub fn next_word_end(&self, offset: usize) -> usize {
        let from = self.clip(offset);
        let mut chars = self.text[from..].char_indices().peekable();
        while chars.next_if(|&(_, c)| !is_word_char(c)).is_some() {}
        while chars.next_if(|&(_, c)| is_word_char(c)).is_some() {}
        chars.peek().map_or(self.len(), |&(i, _)| from + i)
    }

    /// The word at `offset` (or ending at it); otherwise the single char at `offset`.
    pub fn word_range_at(&self, offset: usize) -> Range<usize> {
        let offset = self.clip(offset);
        let at = self.text[offset..].chars().next();
        let before = self.text[..offset].chars().next_back();
        let in_word = at.is_some_and(is_word_char) || before.is_some_and(is_word_char);
        if !in_word {
            return offset..at.map_or(offset, |c| offset + c.len_utf8());
        }
        let start = self.text[..offset]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| is_word_char(c))
            .last()
            .map_or(offset, |(i, _)| i);
        let end = self.text[offset..]
            .char_indices()
            .find(|&(_, c)| !is_word_char(c))
            .map_or(self.len(), |(i, _)| offset + i);
        start..end
    }

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        self.text[..self.clip(offset)].encode_utf16().count()
    }

    /// Byte offset of a UTF-16 offset; one that falls inside a char floors to its start.
    pub fn offset_from_utf16(&self, utf16: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.text.char_indices() {
            units += c.len_utf16();
            if units > utf16 {
                return i;
            }
        }
        self.len()
    }

    // Keeps the line index in step with one replacement instead of rescanning the text.
    fn update_line_starts(&mut self, start: usize, old_end: usize, new_text: &str) {
        let delta = new_text.len() as isize - (old_end - start) as isize;
        let first_removed = self.line_starts.partition_point(|&s| s <= start);
        let first_kept = self.line_starts.partition_point(|&s| s <= old_end);
        let inserted = new_text.match_indices('\n').map(|(i, _)| start + i + 1);
        let shifted: Vec<usize> = self.line_starts[first_kept..]
            .iter()
            .map(|&s| (s as isize + delta) as usize)
            .collect();
        self.line_starts.truncate(first_removed);
        self.line_starts.extend(inserted);
        self.line_starts.extend(shifted);
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn crlf_normalized_on_load() {
        assert_eq!(Buffer::new("a\r\nb\rc").text(), "a\nb\nc");
    }

    #[test]
    fn empty_buffer_has_one_line() {
        let b = Buffer::new("");
        assert_eq!(b.line_count(), 1);
        assert_eq!(b.line_range(0), 0..0);
        assert!(b.is_empty());
    }

    #[test]
    fn line_ranges_and_points() {
        let b = Buffer::new("ab\n\ncd");
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.line_range(0), 0..2);
        assert_eq!(b.line_range(1), 3..3);
        assert_eq!(b.line_range(2), 4..6);
        assert_eq!(b.offset_to_point(4), Point { line: 2, column: 0 });
        assert_eq!(b.offset_to_point(2), Point { line: 0, column: 2 });
        assert_eq!(b.offset_to_point(99), Point { line: 2, column: 2 });
        assert_eq!(b.point_to_offset(Point { line: 0, column: 9 }), 2);
        assert_eq!(b.point_to_offset(Point { line: 9, column: 0 }), 6);
    }

    #[test]
    fn replace_updates_lines_and_returns_edit() {
        let mut b = Buffer::new("ab\ncd");
        let edit = b.replace(1..4, "X\nY");
        assert_eq!(b.text(), "aX\nYd");
        assert_eq!(edit.range, 1..4);
        assert_eq!(edit.old_text, "b\nc");
        assert_eq!(edit.new_text, "X\nY");
        assert_eq!(b.line_count(), 2);
        assert_eq!(b.line_range(1), 3..5);
    }

    #[test]
    fn replace_normalizes_inserted_newlines() {
        let mut b = Buffer::new("");
        b.replace(0..0, "a\r\nb");
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn replace_clips_bad_ranges() {
        let mut b = Buffer::new("é");
        b.replace(1..9, "x");
        assert_eq!(b.text(), "x", "range floored to char boundaries and len");
    }

    #[test]
    fn inverse_edit_restores_text() {
        let mut b = Buffer::new("hello world");
        let edit = b.replace(0..5, "goodbye");
        b.apply(&edit.inverse());
        assert_eq!(b.text(), "hello world");
        b.apply(&edit);
        assert_eq!(b.text(), "goodbye world");
    }

    #[test]
    fn clip_grapheme_never_splits_a_letter() {
        // "e" + combining acute accent, then "x".
        let b = Buffer::new("e\u{301}x");
        assert_eq!(b.clip_grapheme(1), 0, "between e and its accent");
        assert_eq!(b.clip_grapheme(2), 0, "inside the accent's bytes");
        assert_eq!(b.clip_grapheme(3), 3);
        assert_eq!(b.clip_grapheme(99), b.len());
        assert_eq!(b.clip_grapheme(0), 0);
    }

    #[test]
    fn grapheme_boundaries() {
        let family = "👨\u{200D}👩\u{200D}👧";
        let text = format!("a{family}b");
        let b = Buffer::new(&text);
        let end = 1 + family.len();
        assert_eq!(b.next_grapheme(1), end);
        assert_eq!(b.prev_grapheme(end), 1);
        assert_eq!(b.next_grapheme(b.len()), b.len());
        assert_eq!(b.prev_grapheme(0), 0);
    }

    #[test]
    fn word_motions() {
        let b = Buffer::new("foo bar_baz, qux");
        assert_eq!(b.next_word_end(0), 3);
        assert_eq!(b.next_word_end(3), 11);
        assert_eq!(b.next_word_end(11), 16);
        assert_eq!(b.prev_word_start(16), 13);
        assert_eq!(b.prev_word_start(13), 4);
        assert_eq!(b.prev_word_start(4), 0);
        assert_eq!(b.prev_word_start(0), 0);
    }

    #[test]
    fn word_range_at() {
        let b = Buffer::new("foo bar_baz, qux");
        assert_eq!(b.word_range_at(5), 4..11);
        assert_eq!(b.word_range_at(11), 4..11, "end of word still selects it");
        assert_eq!(b.word_range_at(12), 12..13, "a non-word char alone");
        assert_eq!(
            b.word_range_at(16),
            13..16,
            "end of text selects the last word"
        );
        assert_eq!(Buffer::new("").word_range_at(0), 0..0);
    }

    #[test]
    fn utf16_conversions() {
        let b = Buffer::new("e🙂漢");
        assert_eq!(b.offset_to_utf16(5), 3);
        assert_eq!(b.offset_to_utf16(b.len()), 4);
        assert_eq!(b.offset_from_utf16(3), 5);
        assert_eq!(b.offset_from_utf16(2), 1, "inside a surrogate pair floors");
        assert_eq!(b.offset_from_utf16(99), b.len());
    }

    #[test]
    fn clip_floors_to_char_boundary() {
        let b = Buffer::new("é");
        assert_eq!(b.clip(1), 0);
        assert_eq!(b.clip(9), 2);
    }

    #[derive(Debug, Clone)]
    struct Op {
        start: usize,
        len: usize,
        text: String,
    }

    fn op() -> impl Strategy<Value = Op> {
        (0usize..40, 0usize..10, "[a-c\n é🙂]{0,6}").prop_map(|(start, len, text)| Op {
            start,
            len,
            text,
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn random_edits_match_string_model(ops in proptest::collection::vec(op(), 1..30)) {
            let mut buffer = Buffer::new("");
            let mut model = String::new();
            for op in ops {
                let start = floor(&model, op.start);
                let end = floor(&model, start + op.len);
                buffer.replace(start..end, &op.text);
                model.replace_range(start..end, &op.text);
                prop_assert_eq!(buffer.text(), model.as_str());
                prop_assert_eq!(buffer.line_count(), model.matches('\n').count() + 1);
                for line in 0..buffer.line_count() {
                    let r = buffer.line_range(line);
                    prop_assert!(!buffer.slice(r).contains('\n'));
                }
            }
        }
    }

    fn floor(s: &str, mut i: usize) -> usize {
        i = i.min(s.len());
        while !s.is_char_boundary(i) {
            i -= 1;
        }
        i
    }
}
