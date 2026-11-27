//! Selections and the cursor motions that don't depend on layout.
//! (Up/Down/PageUp/PageDown move by visual rows and live in the editor view.)

use std::ops::Range;

pub use crate::buffer::Buffer;

/// `anchor` is where the selection started, `head` where the caret is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(offset: usize) -> Selection {
        Selection {
            anchor: offset,
            head: offset,
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The caret is before the anchor.
    pub fn reversed(&self) -> bool {
        self.head < self.anchor
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
}

/// Moves the caret by `motion`; with `extend` the anchor stays (Shift held).
pub fn move_selection(buffer: &Buffer, sel: Selection, motion: Motion, extend: bool) -> Selection {
    if !extend && !sel.is_empty() {
        match motion {
            Motion::Left => return Selection::caret(sel.range().start),
            Motion::Right => return Selection::caret(sel.range().end),
            _ => {}
        }
    }
    let head = target(buffer, sel.head, motion);
    if extend {
        Selection {
            anchor: sel.anchor,
            head,
        }
    } else {
        Selection::caret(head)
    }
}

fn target(buffer: &Buffer, head: usize, motion: Motion) -> usize {
    match motion {
        Motion::Left => buffer.prev_grapheme(head),
        Motion::Right => buffer.next_grapheme(head),
        Motion::WordLeft => buffer.prev_word_start(head),
        Motion::WordRight => buffer.next_word_end(head),
        Motion::LineStart => {
            let line = buffer.line_range(buffer.offset_to_point(head).line);
            let text = buffer.slice(line.clone());
            let first_non_blank = line.start + (text.len() - text.trim_start().len());
            // Smart home: go to the first non-blank char; if already there, column 0.
            if head == first_non_blank {
                line.start
            } else {
                first_non_blank
            }
        }
        Motion::LineEnd => buffer.line_range(buffer.offset_to_point(head).line).end,
        Motion::DocStart => 0,
        Motion::DocEnd => buffer.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(anchor: usize, head: usize) -> Selection {
        Selection { anchor, head }
    }

    #[test]
    fn selection_basics() {
        let s = sel(5, 2);
        assert_eq!(s.range(), 2..5);
        assert!(s.reversed());
        assert!(!s.is_empty());
        assert_eq!(Selection::caret(3), sel(3, 3));
    }

    #[test]
    fn motion_table() {
        use Motion::*;
        let cases: &[(&str, Selection, Motion, bool, Selection)] = &[
            ("abc", sel(1, 1), Right, false, sel(2, 2)),
            ("abc", sel(1, 1), Left, false, sel(0, 0)),
            ("abc", sel(0, 0), Left, false, sel(0, 0)),
            ("abc", sel(3, 3), Right, false, sel(3, 3)),
            // Without shift, a selection collapses to the side moved toward.
            ("abcdef", sel(1, 4), Left, false, sel(1, 1)),
            ("abcdef", sel(4, 1), Right, false, sel(4, 4)),
            ("abc", sel(0, 0), Right, true, sel(0, 1)),
            ("abc", sel(0, 1), Right, true, sel(0, 2)),
            ("abc", sel(2, 2), Left, true, sel(2, 1)),
            ("foo, bar", sel(8, 8), WordLeft, false, sel(5, 5)),
            ("foo, bar", sel(5, 5), WordLeft, false, sel(0, 0)),
            ("foo, bar", sel(0, 0), WordRight, true, sel(0, 3)),
            // Smart home: first non-blank, then column 0, then back.
            ("    x", sel(5, 5), LineStart, false, sel(4, 4)),
            ("    x", sel(4, 4), LineStart, false, sel(0, 0)),
            ("    x", sel(0, 0), LineStart, false, sel(4, 4)),
            ("ab\ncd", sel(3, 3), LineEnd, false, sel(5, 5)),
            ("ab\ncd", sel(1, 1), LineEnd, false, sel(2, 2)),
            ("ab\ncd", sel(4, 4), LineStart, true, sel(4, 3)),
            ("ab\ncd", sel(4, 4), DocStart, true, sel(4, 0)),
            ("ab\ncd", sel(1, 1), DocEnd, false, sel(5, 5)),
        ];
        for (text, start, motion, extend, want) in cases {
            let buffer = Buffer::new(text);
            let got = move_selection(&buffer, *start, *motion, *extend);
            assert_eq!(got, *want, "{text:?} {start:?} {motion:?} extend={extend}");
        }
    }

    #[test]
    fn right_moves_over_whole_emoji() {
        let buffer = Buffer::new("a🙂b");
        let got = move_selection(&buffer, Selection::caret(1), Motion::Right, false);
        assert_eq!(got, Selection::caret(5));
    }
}
