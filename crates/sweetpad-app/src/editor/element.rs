//! Drawing the editor: visible lines only, selection and match quads, the caret, and the
//! geometry (offset <-> pixel) that IME, mouse and vertical motion share.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, ContentMask, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseMoveEvent, PaintQuad, Pixels, Point,
    SharedString, Style, TextAlign, TextRun, UnderlineStyle, Window, WrappedLine, fill, font,
    point, px, relative, size,
};

use super::layout::{LayoutKey, row_range, row_starts, x_in_row};
use super::{Editor, EditorMode};

/// Caret width in pixels.
pub const CARET_WIDTH: f32 = 2.;

pub struct EditorElement {
    editor: Entity<Editor>,
}

impl EditorElement {
    pub fn new(editor: Entity<Editor>) -> EditorElement {
        EditorElement { editor }
    }
}

pub struct Frame {
    lines: Vec<(Point<Pixels>, Rc<WrappedLine>)>,
    quads: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
    line_height: Pixels,
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let editor = self.editor.read(cx);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = if editor.mode == EditorMode::MultiLine {
            relative(1.).into()
        } else {
            editor.line_height().into()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        self.editor
            .update(cx, |editor, _| editor.layout_frame(bounds, window))
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        // Window-wide so a drag keeps selecting after the pointer leaves the editor.
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                editor.update(cx, |editor, cx| editor.on_mouse_move(event, window, cx));
            }
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for quad in frame.quads.drain(..) {
                window.paint_quad(quad);
            }
            for (origin, line) in &frame.lines {
                line.paint(
                    *origin,
                    frame.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .ok();
            }
            if focus_handle.is_focused(window)
                && let Some(caret) = frame.caret.take()
            {
                window.paint_quad(caret);
            }
        });
    }
}

impl Editor {
    pub fn line_height(&self) -> Pixels {
        (self.style.font_size * 1.4).round()
    }

    fn layout_key(&self, wrap_width: Option<Pixels>) -> LayoutKey {
        LayoutKey {
            wrap_width,
            font_size: self.style.font_size,
            font_family: self.style.font_family.clone(),
            color: u32::from(self.style.text.to_rgb()),
        }
    }

    /// Brings the layout cache in line with the current text, style and width.
    pub(super) fn sync_layouts(&mut self, window: &Window) {
        let wrap_width = match (self.style.wrap, self.mode, self.last_bounds) {
            (true, EditorMode::MultiLine, Some(bounds)) => {
                Some((bounds.size.width - px(CARET_WIDTH)).max(px(1.)))
            }
            _ => None,
        };
        let key = self.layout_key(wrap_width);
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&font(self.style.font_family.clone()));
        let em = text_system
            .em_advance(font_id, self.style.font_size)
            .unwrap_or(self.style.font_size * 0.6);
        self.layouts.sync(&self.buffer, &key, em);
    }

    /// The text drawn for a line (bullets in password mode).
    fn display_line(&self, line: usize) -> String {
        let text = self.buffer.slice(self.buffer.line_range(line));
        match self.mode {
            EditorMode::Password => "•".repeat(text.chars().count()),
            _ => text.to_string(),
        }
    }

    /// Buffer column -> column in the drawn text.
    fn to_display_col(&self, line: usize, col: usize) -> usize {
        match self.mode {
            EditorMode::Password => {
                let text = self.buffer.slice(self.buffer.line_range(line));
                text[..col.min(text.len())].chars().count() * '•'.len_utf8()
            }
            _ => col,
        }
    }

    /// Column in the drawn text -> buffer column.
    fn buffer_col_from_display(&self, line: usize, col: usize) -> usize {
        match self.mode {
            EditorMode::Password => {
                let text = self.buffer.slice(self.buffer.line_range(line));
                let chars = col / '•'.len_utf8();
                text.char_indices()
                    .nth(chars)
                    .map_or(text.len(), |(i, _)| i)
            }
            _ => col,
        }
    }

    /// The shaped layout of `line` (cached unless it holds IME marked text).
    pub(super) fn shaped_line(&mut self, line: usize, window: &Window) -> Rc<WrappedLine> {
        let display = self.display_line(line);
        let line_range = self.buffer.line_range(line);
        let marked = self
            .marked_range
            .clone()
            .filter(|m| m.start >= line_range.start && m.end <= line_range.end)
            .map(|m| m.start - line_range.start..m.end - line_range.start);
        let style = self.style.clone();
        let wrap_width = self.layouts.key().and_then(|k| k.wrap_width);
        let shape = |text: &str| shape(text, &style, marked.clone(), wrap_width, window);
        if marked.is_some() {
            self.layouts.shape_uncached(line, &display, shape)
        } else {
            self.layouts.get_or_shape(line, &display, shape)
        }
    }

    /// Content-space position (top-left of the row) of a buffer offset.
    pub(super) fn position_for_offset(&mut self, offset: usize, window: &Window) -> Point<Pixels> {
        let lh = self.line_height();
        let p = self.buffer.offset_to_point(offset);
        let layout = self.shaped_line(p.line, window);
        let col = self.to_display_col(p.line, p.column);
        let within = layout.position_for_index(col, lh).unwrap_or_default();
        let y = self.layouts.y_for_line(p.line, lh);
        point(within.x, y + within.y)
    }

    /// Buffer offset nearest to a content-space position.
    pub(super) fn offset_for_position(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
    ) -> usize {
        let lh = self.line_height();
        if position.y < px(0.) {
            return 0;
        }
        let line = self.layouts.line_at_y(position.y, lh);
        let line_y = self.layouts.y_for_line(line, lh);
        let layout = self.shaped_line(line, window);
        let rows = layout.wrap_boundaries().len() + 1;
        let local_y = (position.y - line_y).min(lh * rows as f32 - px(1.));
        let col =
            match layout.closest_index_for_position(point(position.x.max(px(0.)), local_y), lh) {
                Ok(i) | Err(i) => i,
            };
        let col = self.buffer_col_from_display(line, col);
        self.buffer
            .clip_grapheme(self.buffer.line_range(line).start + col)
    }

    /// Row index (within its line) and x of a buffer offset.
    fn row_and_x(&mut self, offset: usize, window: &Window) -> (usize, usize, Pixels) {
        let lh = self.line_height();
        let p = self.buffer.offset_to_point(offset);
        let layout = self.shaped_line(p.line, window);
        let col = self.to_display_col(p.line, p.column);
        let within = layout.position_for_index(col, lh).unwrap_or_default();
        (p.line, (within.y / lh).round() as usize, within.x)
    }

    /// One visual row up or down from `offset`, aiming for `goal_x`.
    pub(super) fn visual_step(
        &mut self,
        offset: usize,
        down: bool,
        goal_x: Pixels,
        window: &Window,
    ) -> usize {
        let lh = self.line_height();
        let (line, row, _) = self.row_and_x(offset, window);
        let rows = self.shaped_line(line, window).wrap_boundaries().len() + 1;
        let (target_line, target_row) = if down {
            if row + 1 < rows {
                (line, row + 1)
            } else if line + 1 < self.buffer.line_count() {
                (line + 1, 0)
            } else {
                return self.buffer.len();
            }
        } else if row > 0 {
            (line, row - 1)
        } else if line > 0 {
            let prev_rows = self.shaped_line(line - 1, window).wrap_boundaries().len() + 1;
            (line - 1, prev_rows - 1)
        } else {
            return 0;
        };
        let layout = self.shaped_line(target_line, window);
        let y = lh * target_row as f32 + lh / 2.;
        let col = match layout.closest_index_for_position(point(goal_x.max(px(0.)), y), lh) {
            Ok(i) | Err(i) => i,
        };
        let col = self.buffer_col_from_display(target_line, col);
        self.buffer
            .clip_grapheme(self.buffer.line_range(target_line).start + col)
    }

    /// x of the caret within its row (the starting goal for Up/Down).
    pub(super) fn caret_x(&mut self, offset: usize, window: &Window) -> Pixels {
        self.row_and_x(offset, window).2
    }

    /// How many rows PageUp/PageDown move: the visible height minus one line.
    pub(super) fn page_rows(&self) -> usize {
        let lh = self.line_height();
        match self.last_bounds {
            Some(b) => (((b.size.height - lh) / lh).floor() as usize).max(1),
            None => super::FALLBACK_PAGE_LINES,
        }
    }

    pub fn max_scroll(&mut self) -> Point<Pixels> {
        let Some(bounds) = self.last_bounds else {
            return Point::default();
        };
        let lh = self.line_height();
        let y = (self.layouts.total_height(lh) - bounds.size.height).max(px(0.));
        let x = if self.layouts.key().is_some_and(|k| k.wrap_width.is_none()) {
            let margin = self.layouts.em_advance() * 2.;
            (self.layouts.max_width() + margin - bounds.size.width).max(px(0.))
        } else {
            px(0.)
        };
        point(x, y)
    }

    pub(super) fn clamp_scroll(&mut self) {
        let max = self.max_scroll();
        self.scroll.x = self.scroll.x.clamp(px(0.), max.x);
        self.scroll.y = self.scroll.y.clamp(px(0.), max.y);
    }

    /// Scrolls so the caret is fully visible with one line of margin.
    fn autoscroll(&mut self, window: &Window) {
        let Some(bounds) = self.last_bounds else {
            return;
        };
        let lh = self.line_height();
        let caret = self.position_for_offset(self.selection.head, window);
        let h = bounds.size.height;
        if caret.y - lh < self.scroll.y {
            self.scroll.y = caret.y - lh;
        } else if caret.y + lh * 2. > self.scroll.y + h {
            self.scroll.y = caret.y + lh * 2. - h;
        }
        if self.layouts.key().is_some_and(|k| k.wrap_width.is_none()) {
            let margin = self.layouts.em_advance() * 2.;
            let w = bounds.size.width;
            if caret.x - margin < self.scroll.x {
                self.scroll.x = caret.x - margin;
            } else if caret.x + margin > self.scroll.x + w {
                self.scroll.x = caret.x + margin - w;
            }
        }
    }

    /// Lays out the visible lines and builds everything `paint` draws.
    pub(super) fn layout_frame(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Frame {
        self.last_bounds = Some(bounds);
        self.sync_layouts(window);
        if std::mem::take(&mut self.autoscroll_pending) {
            self.autoscroll(window);
        }
        self.clamp_scroll();

        let lh = self.line_height();
        let origin = bounds.origin - self.scroll;
        let bottom = self.scroll.y + bounds.size.height + lh;
        let selection = self.selection.range();
        let highlights = self.highlights.clone();
        let mut frame = Frame {
            lines: Vec::new(),
            quads: Vec::new(),
            caret: None,
            line_height: lh,
        };

        let mut line = self.layouts.line_at_y(self.scroll.y - lh, lh);
        let mut y = self.layouts.y_for_line(line, lh);
        while line < self.buffer.line_count() && y < bottom {
            let layout = self.shaped_line(line, window);
            let line_range = self.buffer.line_range(line);
            let line_origin = point(origin.x, origin.y + y);
            for range in highlights_on_line(&highlights, &line_range) {
                self.push_range_quads(
                    &mut frame.quads,
                    &layout,
                    line,
                    &line_range,
                    range,
                    line_origin,
                    self.style.find_match,
                );
            }
            if !selection.is_empty() {
                self.push_range_quads(
                    &mut frame.quads,
                    &layout,
                    line,
                    &line_range,
                    &selection,
                    line_origin,
                    self.style.selection,
                );
            }
            let rows = layout.wrap_boundaries().len() + 1;
            frame.lines.push((line_origin, layout));
            y += lh * rows as f32;
            line += 1;
        }

        let caret = self.position_for_offset(self.selection.head, window);
        frame.caret = Some(fill(
            Bounds::new(origin + caret, size(px(CARET_WIDTH), lh)),
            self.style.cursor,
        ));
        frame
    }

    /// Quads covering `range` on one line, one per visual row it touches. A range that
    /// continues past the line's end also covers a little of the newline.
    #[allow(clippy::too_many_arguments)]
    fn push_range_quads(
        &self,
        quads: &mut Vec<PaintQuad>,
        layout: &WrappedLine,
        line: usize,
        line_range: &Range<usize>,
        range: &Range<usize>,
        line_origin: Point<Pixels>,
        color: Hsla,
    ) {
        if range.end < line_range.start || range.start > line_range.end {
            return;
        }
        let lh = self.line_height();
        let start = self.to_display_col(line, range.start.max(line_range.start) - line_range.start);
        let end = self.to_display_col(line, range.end.min(line_range.end) - line_range.start);
        let past_end = range.end > line_range.end;
        let starts = row_starts(layout);
        for row in 0..starts.len() {
            let rr = row_range(layout, row);
            let last_row = row + 1 == starts.len();
            let a = start.max(rr.start);
            let b = end.min(rr.end);
            let newline = last_row && past_end;
            if a > b || (a == b && !newline) {
                continue;
            }
            let x0 = x_in_row(layout, rr.start, a);
            let mut x1 = x_in_row(layout, rr.start, b);
            if newline {
                x1 += self.layouts.em_advance() / 2.;
            }
            let top = line_origin.y + lh * row as f32;
            quads.push(fill(
                Bounds::from_corners(
                    point(line_origin.x + x0, top),
                    point(line_origin.x + x1, top + lh),
                ),
                color,
            ));
        }
    }
}

fn shape(
    text: &str,
    style: &super::EditorStyle,
    marked: Option<Range<usize>>,
    wrap_width: Option<Pixels>,
    window: &Window,
) -> WrappedLine {
    let run = TextRun {
        len: text.len(),
        font: font(style.font_family.clone()),
        color: style.text,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs: Vec<TextRun> = match marked {
        Some(m) if m.end <= text.len() => [
            TextRun {
                len: m.start,
                ..run.clone()
            },
            TextRun {
                len: m.end - m.start,
                underline: Some(UnderlineStyle {
                    color: Some(style.text),
                    thickness: px(1.),
                    wavy: false,
                }),
                ..run.clone()
            },
            TextRun {
                len: text.len() - m.end,
                ..run
            },
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect(),
        _ if text.is_empty() => Vec::new(),
        _ => vec![run],
    };
    window
        .text_system()
        .shape_text(
            SharedString::from(text.to_string()),
            style.font_size,
            &runs,
            wrap_width,
            None,
        )
        .ok()
        .and_then(|lines| lines.into_iter().next())
        .unwrap_or_default()
}

/// The highlights that touch `line` (`highlights` sorted and non-overlapping), found by
/// binary search so a note with many matches stays fast to paint.
pub(super) fn highlights_on_line<'a>(
    highlights: &'a [Range<usize>],
    line: &Range<usize>,
) -> &'a [Range<usize>] {
    let first = highlights.partition_point(|r| r.end <= line.start);
    let len = highlights[first..]
        .iter()
        .take_while(|r| r.start <= line.end)
        .count();
    &highlights[first..first + len]
}
