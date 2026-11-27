//! Per-line layout cache. Only lines that were drawn (or that the caret visited) are
//! shaped; every other line has an estimated row count so scrolling a 10 MB note never
//! shapes the whole text.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui::{Pixels, SharedString, WrappedLine, px};
use sweetpad_core::buffer::Buffer;

/// What a shaped line depends on besides its text.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutKey {
    pub wrap_width: Option<Pixels>,
    pub font_size: Pixels,
    pub font_family: SharedString,
    /// Text color is baked into shaped runs, so a theme change reshapes.
    pub color: u32,
}

#[derive(Clone, Default)]
struct Slot {
    rows: u32,
    width: Pixels,
    shaped: Option<(u64, Rc<WrappedLine>)>,
}

#[derive(Default)]
pub struct LineLayouts {
    slots: Vec<Slot>,
    /// `prefix[i]` = visual rows before line `i`; one longer than `slots`.
    prefix: Vec<u32>,
    prefix_dirty: bool,
    key: Option<LayoutKey>,
    em_advance: Pixels,
    shape_count: usize,
}

impl LineLayouts {
    /// Makes the cache match `buffer` and `key`. Rebuilds every estimate when the key
    /// changed or the line count drifted (a change that wasn't spliced in).
    pub fn sync(&mut self, buffer: &Buffer, key: &LayoutKey, em_advance: Pixels) {
        if self.key.as_ref() != Some(key)
            || self.em_advance != em_advance
            || self.slots.len() != buffer.line_count()
        {
            self.key = Some(key.clone());
            self.em_advance = em_advance;
            self.slots = (0..buffer.line_count())
                .map(|line| self.estimate(buffer, line))
                .collect();
            self.prefix_dirty = true;
        }
    }

    /// Drops every shaped line (font, theme or size changed).
    pub fn invalidate_all(&mut self) {
        self.key = None;
        self.slots.clear();
        self.prefix_dirty = true;
    }

    /// After an edit: lines `old` of the previous text became `new_count` lines.
    pub fn splice(&mut self, buffer: &Buffer, old: Range<usize>, new_count: usize) {
        if self.key.is_none() || old.end > self.slots.len() {
            self.invalidate_all();
            return;
        }
        let fresh: Vec<Slot> = (old.start..old.start + new_count)
            .map(|line| self.estimate(buffer, line))
            .collect();
        self.slots.splice(old, fresh);
        self.prefix_dirty = true;
    }

    pub fn key(&self) -> Option<&LayoutKey> {
        self.key.as_ref()
    }

    pub fn em_advance(&self) -> Pixels {
        self.em_advance
    }

    /// How many lines were shaped since creation (tests check cache hits with it).
    pub fn shape_count(&self) -> usize {
        self.shape_count
    }

    /// The shaped line, from the cache when its text is unchanged.
    pub fn get_or_shape(
        &mut self,
        line: usize,
        text: &str,
        shape: impl FnOnce(&str) -> WrappedLine,
    ) -> Rc<WrappedLine> {
        let hash = hash_str(text);
        if let Some((h, layout)) = &self.slots[line].shaped
            && *h == hash
        {
            return layout.clone();
        }
        let layout = Rc::new(shape(text));
        self.shape_count += 1;
        self.store(line, hash, layout.clone());
        layout
    }

    /// Shapes without caching (a line with IME marked text has extra runs).
    pub fn shape_uncached(
        &mut self,
        line: usize,
        text: &str,
        shape: impl FnOnce(&str) -> WrappedLine,
    ) -> Rc<WrappedLine> {
        let layout = Rc::new(shape(text));
        self.shape_count += 1;
        let rows = layout.wrap_boundaries().len() as u32 + 1;
        if self.slots[line].rows != rows {
            self.slots[line].rows = rows;
            self.prefix_dirty = true;
        }
        layout
    }

    fn store(&mut self, line: usize, hash: u64, layout: Rc<WrappedLine>) {
        let rows = layout.wrap_boundaries().len() as u32 + 1;
        let slot = &mut self.slots[line];
        if slot.rows != rows {
            self.prefix_dirty = true;
        }
        slot.rows = rows;
        slot.width = layout.unwrapped_layout.width;
        slot.shaped = Some((hash, layout));
    }

    pub fn y_for_line(&mut self, line: usize, line_height: Pixels) -> Pixels {
        self.ensure_prefix();
        let line = line.min(self.slots.len());
        line_height * self.prefix[line] as f32
    }

    /// The line drawn at content height `y` (clamped to the last line).
    pub fn line_at_y(&mut self, y: Pixels, line_height: Pixels) -> usize {
        self.ensure_prefix();
        if self.slots.is_empty() || y <= px(0.) {
            return 0;
        }
        let row = (y / line_height).floor() as u32;
        let line = self.prefix.partition_point(|&p| p <= row).saturating_sub(1);
        line.min(self.slots.len() - 1)
    }

    pub fn total_height(&mut self, line_height: Pixels) -> Pixels {
        self.ensure_prefix();
        line_height * *self.prefix.last().unwrap_or(&0) as f32
    }

    /// Widest line, exact when shaped, estimated otherwise (horizontal scrolling).
    pub fn max_width(&self) -> Pixels {
        self.slots
            .iter()
            .map(|s| s.width)
            .fold(px(0.), |a, b| a.max(b))
    }

    fn ensure_prefix(&mut self) {
        if !self.prefix_dirty && self.prefix.len() == self.slots.len() + 1 {
            return;
        }
        self.prefix.clear();
        self.prefix.reserve(self.slots.len() + 1);
        let mut total = 0u32;
        self.prefix.push(0);
        for slot in &self.slots {
            total += slot.rows;
            self.prefix.push(total);
        }
        self.prefix_dirty = false;
    }

    /// `max(1, ceil(chars × em / wrap_width))` rows.
    fn estimate(&self, buffer: &Buffer, line: usize) -> Slot {
        let text = buffer.slice(buffer.line_range(line));
        let chars = text.chars().count();
        let width = self.em_advance * chars as f32;
        let rows = match self.key.as_ref().and_then(|k| k.wrap_width) {
            Some(wrap) if wrap > px(0.) => ((width / wrap).ceil() as u32).max(1),
            _ => 1,
        };
        Slot {
            rows,
            width,
            shaped: None,
        }
    }
}

fn hash_str(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Byte offsets (within the line) where each visual row starts.
pub fn row_starts(layout: &WrappedLine) -> Vec<usize> {
    let mut starts = vec![0];
    for boundary in layout.wrap_boundaries() {
        let run = &layout.unwrapped_layout.runs[boundary.run_ix];
        starts.push(run.glyphs[boundary.glyph_ix].index);
    }
    starts
}

/// The byte range of row `row` within the line.
pub fn row_range(layout: &WrappedLine, row: usize) -> Range<usize> {
    let starts = row_starts(layout);
    let start = starts.get(row).copied().unwrap_or(layout.len());
    let end = starts.get(row + 1).copied().unwrap_or(layout.len());
    start..end
}

/// x of `index` measured from the start of its row.
pub fn x_in_row(layout: &WrappedLine, row_start: usize, index: usize) -> Pixels {
    layout.unwrapped_layout.x_for_index(index) - layout.unwrapped_layout.x_for_index(row_start)
}
