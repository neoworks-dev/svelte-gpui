//! The GPUI element that paints the editor. Like Zed's `EditorElement`, it is one element
//! for the whole viewport rather than one per line: each frame it works out which rows the
//! scroll offset makes visible, shapes only those, and paints them. GPUI's text system keeps
//! shaped lines from the previous frame, so rows that did not change are not shaped again.
//!
//! Rows here are display rows: the buffer's lines with the rows of blocks (see
//! `editor_core::display::BlockMap`) between them. Inlays are part of the shaped text of a line.
//! Other decorations are painted around it: ranges behind and under the text, marks in the gutter,
//! and text after the end of a line.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use svelte_gpui::gpui::{
    App, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, Pixels, ShapedLine, SharedString, Style, TextAlign, TextRun,
    UnderlineStyle, Window, WrappedLine, fill, font, point, px, relative, size,
};

use super::Editor;
use super::hscroll::pointer_x_in_text;
use super::indent_paint::{self, GuideLine};
use super::jump_paint::{self, JumpPaint};
use super::minimap::{self, MinimapPaint};
use super::options::EditorOptions;
use super::popup;
use super::rows::{self, ROW_HEIGHT, RowLayout};
use super::theme::{EditorTheme, HighlightStyle};
use super::vim_paint::{self, VimPaint};
use super::wrap::{self, LineHeights, LineShaping};
use editor_core::decorations::{DecorationKind, GutterMark, Placed, PlacedBlock, Placement, Tone, UnderlineKind};
use editor_core::display::{BlockMap, BlockSlot, DisplayLine, DisplayRow, InlayText};
use editor_core::jump::JumpSession;
use editor_core::syntax::HighlightSpan;
use editor_core::{EditorState, InputStatus, Position, SourceFilter};

pub const FONT_FAMILY: &str = "DejaVu Sans Mono";
pub const FONT_SIZE: Pixels = px(14.0);
/// Space on each side of the line numbers.
const GUTTER_PADDING: Pixels = px(16.0);
pub(super) const CURSOR_WIDTH: Pixels = px(2.0);
/// How wide a selected line ending is drawn.
pub(super) const LINE_ENDING_WIDTH: Pixels = px(7.0);

const UNDERLINE_HEIGHT: Pixels = px(1.5);
/// How thick the line under a highlighted range is; a squiggle is three times as tall.
const DECORATION_UNDERLINE_THICKNESS: Pixels = px(1.2);
/// The width of a changed-lines bar in the gutter, and how far from the window's edge it is.
const GUTTER_BAR_WIDTH: Pixels = px(3.0);
const GUTTER_BAR_INSET: Pixels = px(3.0);
/// The size of a dot in the gutter.
const GUTTER_DOT_SIZE: Pixels = px(8.0);
/// The size of the notch that marks deleted lines.
const GUTTER_NOTCH_WIDTH: Pixels = px(9.0);
const GUTTER_NOTCH_HEIGHT: Pixels = px(2.0);
/// Space between the end of a line and the text added after it.
const LINE_END_GAP: Pixels = px(28.0);
/// How opaque a tone is when it is a background behind text.
const BACKGROUND_OPACITY: f32 = 0.18;
/// How opaque a tone is behind a block's rows.
const BLOCK_OPACITY: f32 = 0.12;
/// How opaque the words a diff changed are behind their text, over the tint of their line.
const WORD_OPACITY: f32 = 0.38;
/// How opaque the filler rows of a side-by-side diff are.
const FILLER_OPACITY: f32 = 0.07;
/// How wide the line between the two sides of a side-by-side diff is.
const DIVIDER_WIDTH: Pixels = px(1.0);
/// How tall the band over each side of a side-by-side diff is, which has the side's name.
const LABEL_BAND_HEIGHT: Pixels = px(24.0);
/// The size of a side's name.
const LABEL_FONT_SIZE: Pixels = px(12.0);

/// What the last frame drew, kept on the editor so the pointer can be mapped to a position
/// and the cursor kept in view.
pub struct Layout {
    pub bounds: Bounds<Pixels>,
    /// Where the text starts: right of the gutter, less how far it is scrolled sideways, so it is
    /// left of the gutter's edge once it is. Everything painted in text coordinates counts from here.
    pub text_left: Pixels,
    /// The left edge of the area the text is drawn in, right of the gutter, whatever the scroll.
    pub text_area_left: Pixels,
    /// The right edge of that area: the view's, less the minimap.
    pub text_right: Pixels,
    /// How far the text is scrolled sideways in this frame.
    pub scroll_left: Pixels,
    /// How far right of the text's start the furthest thing on a drawn row ends, which bounds
    /// the sideways scroll.
    pub widest_line: Pixels,
    /// The first display row drawn, and the y of its top, which is above `bounds` while it is
    /// scrolled partly out.
    pub first_display_row: usize,
    pub first_row_top: Pixels,
    /// Where the blocks are, which turns buffer rows into display rows.
    pub blocks: BlockMap,
    /// Where the display rows sit vertically.
    pub row_layout: RowLayout,
    /// The width lines were wrapped to, while the view wraps them.
    pub wrap_width: Option<Pixels>,
    /// The display rows drawn, from `first_display_row` on.
    pub rows: Vec<VisibleRow>,
    /// Where the minimap is, while there is one, so a press on it is not taken for one on the text.
    pub minimap: Option<Bounds<Pixels>>,
    /// The blocks that have a key, and the display rows they are on.
    pub keyed_blocks: Vec<KeyedBlock>,
}

/// A block the app named, and where it is: the app puts its own widget over its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyedBlock {
    pub key: String,
    /// The display rows the block covers.
    pub rows: Range<usize>,
}

/// A display row that was drawn.
pub enum VisibleRow {
    Text(VisibleLine),
    /// A row of a block pinned to a buffer row.
    Block {
        row: usize,
        placement: Placement,
    },
}

/// A line of the buffer that was drawn.
pub struct VisibleLine {
    /// The buffer row.
    pub row: usize,
    pub display: DisplayLine,
    /// The drawn text, in one piece unless the view wraps lines (see `wrap.rs`). Each piece is
    /// `piece_height` tall, the first at the top of the line's row.
    pub shaped: WrappedLine,
    pub piece_height: Pixels,
}

impl VisibleLine {
    /// How many pieces the line is wrapped into.
    pub fn piece_count(&self) -> usize {
        self.shaped.wrap_boundaries().len() + 1
    }

    /// How far below the top of the line's row a piece starts.
    pub fn piece_top(&self, piece: usize) -> Pixels {
        self.piece_height * piece as f32
    }

    /// The piece a y below the top of the line's row falls in.
    pub fn piece_at(&self, y: Pixels) -> usize {
        ((y / self.piece_height).floor().max(0.0) as usize).min(self.piece_count() - 1)
    }

    /// The offset in the drawn text where a piece starts.
    fn piece_start(&self, piece: usize) -> usize {
        if piece == 0 {
            return 0;
        }
        let Some(boundary) = self.shaped.wrap_boundaries().get(piece - 1) else {
            return self.shaped.len();
        };
        self.shaped.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index
    }

    /// The offset in the drawn text where a piece ends, which is where the next one starts.
    fn piece_end(&self, piece: usize) -> usize {
        self.piece_start(piece + 1)
    }

    /// The piece an offset is drawn in. An offset where the line wraps starts the next piece.
    pub fn piece_of(&self, offset: usize) -> usize {
        let mut piece = 0;
        while piece + 1 < self.piece_count() && self.piece_start(piece + 1) <= offset {
            piece += 1;
        }
        piece
    }

    /// Like `piece_of`, but an offset where the line wraps ends the piece before, as the end of
    /// a range there does.
    fn piece_ending_at(&self, offset: usize) -> usize {
        let piece = self.piece_of(offset);
        if piece > 0 && self.piece_start(piece) == offset {
            return piece - 1;
        }
        piece
    }

    /// How far right of the text's left edge an offset is drawn in a piece.
    pub fn x_in_piece(&self, offset: usize, piece: usize) -> Pixels {
        let layout = &self.shaped.unwrapped_layout;
        layout.x_for_index(offset) - layout.x_for_index(self.piece_start(piece))
    }

    /// Where an offset is drawn, from the text's left edge and the top of the line's row.
    pub fn point_of(&self, offset: usize) -> svelte_gpui::gpui::Point<Pixels> {
        let piece = self.piece_of(offset);
        point(self.x_in_piece(offset, piece), self.piece_top(piece))
    }

    /// How wide a piece is drawn.
    pub fn piece_width(&self, piece: usize) -> Pixels {
        self.x_in_piece(self.piece_end(piece), piece)
    }

    /// The offset nearest a point given from the text's left edge and the top of the line's row.
    /// Past the end of a piece the line wraps after, it is the last offset on that piece rather
    /// than the first of the next.
    pub fn offset_at(&self, at: svelte_gpui::gpui::Point<Pixels>) -> usize {
        let piece = self.piece_at(at.y);
        let start = self.piece_start(piece);
        let end = self.piece_end(piece);
        let layout = &self.shaped.unwrapped_layout;
        let offset = layout.closest_index_for_x(at.x + layout.x_for_index(start)).clamp(start, end);
        if offset < end || piece + 1 == self.piece_count() {
            return offset;
        }
        let text = &self.display.text;
        text[..end].char_indices().next_back().map_or(start, |(index, _)| index.max(start))
    }
}

impl Layout {
    /// How many whole rows fit in the viewport.
    pub fn rows_in_view(&self) -> usize {
        self.row_layout.rows_fitting(self.first_display_row, self.bounds.size.height)
    }

    /// Which drawn row (counted from the first drawn) a y in the window falls in; a y above the
    /// first is in the first.
    fn index_at(&self, y: Pixels) -> usize {
        let y_in_rows = self.row_layout.top_of(self.first_display_row) + (y - self.first_row_top);
        self.row_layout.row_at(y_in_rows).saturating_sub(self.first_display_row)
    }

    /// The buffer position nearest a point in the window. A row of a block stands for the line it
    /// is pinned to.
    pub fn position_for_point(&self, point: svelte_gpui::gpui::Point<Pixels>) -> Position {
        let rows_down = self.index_at(point.y);
        match self.rows.get(rows_down) {
            Some(VisibleRow::Text(line)) => {
                let x_in_text =
                    pointer_x_in_text(f32::from(point.x), f32::from(self.text_area_left), f32::from(self.scroll_left));
                let in_line = svelte_gpui::gpui::point(px(x_in_text), point.y - self.top_of_index(rows_down));
                let offset = line.offset_at(in_line);
                Position { row: line.row, column: line.display.column_at(offset) }
            }
            Some(VisibleRow::Block { row, placement: Placement::Above }) => Position { row: *row, column: 0 },
            Some(VisibleRow::Block { row, placement: Placement::Below }) => Position { row: *row, column: usize::MAX },
            None => match self.blocks.row_at(self.first_display_row + rows_down) {
                DisplayRow::Text(row) => Position { row, column: usize::MAX },
                DisplayRow::Block { .. } => Position { row: usize::MAX, column: usize::MAX },
            },
        }
    }

    /// Whether a point in the window is on the minimap.
    pub fn over_minimap(&self, point: svelte_gpui::gpui::Point<Pixels>) -> bool {
        match self.minimap {
            Some(strip) => strip.contains(&point),
            None => false,
        }
    }

    /// Whether a point is on the text of a line, rather than the gutter or past the line's end.
    pub fn over_text(&self, point: svelte_gpui::gpui::Point<Pixels>) -> bool {
        let index = self.index_at(point.y);
        let Some(VisibleRow::Text(line)) = self.rows.get(index) else {
            return false;
        };
        let piece = line.piece_at(point.y - self.top_of_index(index));
        point.x >= self.text_area_left && point.x <= self.text_left + line.piece_width(piece)
    }

    /// The y of the top of the drawn display row at `index` (counted from the first drawn).
    pub(super) fn top_of_index(&self, index: usize) -> Pixels {
        let first = self.first_display_row;
        self.first_row_top + (self.row_layout.top_of(first + index) - self.row_layout.top_of(first))
    }

    /// The height of the drawn display row at `index` (counted from the first drawn).
    pub(super) fn height_of_index(&self, index: usize) -> Pixels {
        self.row_layout.height_of(self.first_display_row + index)
    }

    /// The drawn line of a buffer row, the y of its top and its height, or none while it is out
    /// of view.
    pub(super) fn line_of(&self, row: usize) -> Option<(&VisibleLine, Pixels, Pixels)> {
        let index = self.blocks.display_row_of(row).checked_sub(self.first_display_row)?;
        match self.rows.get(index)? {
            VisibleRow::Text(line) if line.row == row => {
                Some((line, self.top_of_index(index), self.height_of_index(index)))
            }
            _ => None,
        }
    }
}

pub struct EditorElement {
    pub editor: Entity<Editor>,
}

/// What a frame needs to give lines heights of their own: the heights kept between frames,
/// whether lines wrap, and how much of the right of its box is not the text's.
struct Measuring<'a> {
    heights: &'a RefCell<LineHeights>,
    wraps: bool,
    reserved_right: Pixels,
}

/// One row as this frame paints it.
struct PaintedRow {
    top: Pixels,
    height: Pixels,
    /// How tall each piece of its text is: the whole row unless the line wraps.
    piece_height: Pixels,
    /// The line number and where it starts; a row of a block has none.
    number: Option<(ShapedLine, Pixels)>,
    text: WrappedLine,
    is_cursor_row: bool,
    /// Behind the whole row, for the rows of a block and the lines a diff marks.
    tint: Option<Hsla>,
    /// Behind stretches of the row's text, such as the words a diff changed in a removed line.
    emphasis: Vec<(Bounds<Pixels>, Hsla)>,
}

/// A line under a decorated range.
struct DecorationUnderline {
    origin: svelte_gpui::gpui::Point<Pixels>,
    width: Pixels,
    wavy: bool,
    color: Hsla,
}

/// A mark in the gutter.
enum GutterPaint {
    Shape { bounds: Bounds<Pixels>, color: Hsla, radius: Pixels },
    Glyph { shaped: ShapedLine, origin: svelte_gpui::gpui::Point<Pixels>, height: Pixels },
}

/// The name of one side of a side-by-side diff, and the band over that side it is drawn in.
struct SideLabel {
    band: Bounds<Pixels>,
    shaped: ShapedLine,
}

/// Text added after the end of a line.
struct LineEndPaint {
    shaped: ShapedLine,
    origin: svelte_gpui::gpui::Point<Pixels>,
    /// The height of the row it is after.
    height: Pixels,
}

pub struct Frame {
    /// The box the frame is painted in: the whole element, or one side of a side-by-side diff.
    bounds: Bounds<Pixels>,
    /// The old side of a side-by-side diff, painted left of this one, when the view has one.
    companion: Option<Box<Frame>>,
    /// What this side of a side-by-side diff is called, drawn in a band above `bounds`.
    label: Option<SideLabel>,
    rows: Vec<PaintedRow>,
    gutter_width: Pixels,
    /// Where the rows' text starts, which is left of the gutter's edge while it is scrolled sideways.
    text_left: Pixels,
    /// Where the text is drawn and nothing else: right of the gutter, left of the minimap.
    text_area: Bounds<Pixels>,
    /// Behind the text: the parts of selections in view.
    selections: Vec<Bounds<Pixels>>,
    /// Behind the text: the ranges decorations colour.
    range_backgrounds: Vec<(Bounds<Pixels>, Hsla)>,
    /// Behind the text: a line per indentation level.
    guides: Vec<GuideLine>,
    /// Under the text: lines and squiggles decorations draw.
    decoration_underlines: Vec<DecorationUnderline>,
    gutter_marks: Vec<GutterPaint>,
    line_ends: Vec<LineEndPaint>,
    cursors: Vec<Bounds<Pixels>>,
    /// Under the text an input method is composing.
    underlines: Vec<Bounds<Pixels>>,
    /// What vim mode adds: block cursors and the command line.
    vim: VimPaint,
    /// What a jump in progress adds: labels, and the matches they stand for.
    jump: JumpPaint,
    /// The overview of the whole buffer at the right edge, when the view has one.
    minimap: Option<MinimapPaint>,
    /// The colours this frame is painted with.
    theme: EditorTheme,
    /// How long the frame took to prepare, for `GROVE_LATENCY`.
    prepaint_took: std::time::Duration,
}

impl Frame {
    /// What is drawn for a view that shows no document: the background and nothing else.
    fn empty(theme: EditorTheme) -> Frame {
        Frame {
            theme,
            bounds: Bounds::default(),
            companion: None,
            label: None,
            rows: Vec::new(),
            gutter_width: px(0.0),
            text_left: px(0.0),
            text_area: Bounds::default(),
            selections: Vec::new(),
            range_backgrounds: Vec::new(),
            guides: Vec::new(),
            decoration_underlines: Vec::new(),
            gutter_marks: Vec::new(),
            line_ends: Vec::new(),
            cursors: Vec::new(),
            underlines: Vec::new(),
            prepaint_took: std::time::Duration::ZERO,
            vim: VimPaint::default(),
            jump: JumpPaint::default(),
            minimap: None,
        }
    }
}

impl IntoElement for EditorElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    /// Fills whatever box the editor is given.
    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    /// Shapes the visible rows, works out where the selections, cursors and decorations in view
    /// are drawn, and records the layout on the editor.
    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let prepaint_started = std::time::Instant::now();
        self.editor.update(cx, |editor, cx| editor.advance_glide(window, cx));
        let editor = self.editor.read(cx);
        let scroll_top = editor.scroll_top;
        let theme = editor.theme.clone();
        let status = editor.input.status();
        let options = editor.documents.options();
        let jump = editor.jump.as_ref();
        let sources = editor.sources.clone();
        let line_numbers = editor.line_numbers;
        let minimap_width = editor.minimap_width;
        let furthest_scroll = editor.furthest_scroll();
        let mut own_bounds = bounds;
        let mut companion_side = None;
        let mut own_label = None;
        if let Some(companion_id) = editor.companion {
            let (mut left, right) = split_bounds(bounds);
            own_bounds = right;
            let mut companion_label = None;
            if let [old_label, new_label] = editor.side_labels.as_slice() {
                let (left_band, left_body) = take_label_band(left);
                let (right_band, right_body) = take_label_band(right);
                left = left_body;
                own_bounds = right_body;
                companion_label =
                    Some(SideLabel { band: left_band, shaped: shape_label(window, old_label, theme.hint) });
                own_label = Some(SideLabel { band: right_band, shaped: shape_label(window, new_label, theme.hint) });
            }
            companion_side = Some((companion_id, left, companion_label));
        }
        // Side by side, each half is too narrow to give a strip of it to the minimap. The two
        // sides scroll row for row, which rows of their own heights would break, so neither
        // wraps or measures its lines.
        let wants_minimap = companion_side.is_none();
        let mut reserved_right = px(0.0);
        if wants_minimap && let Some(strip) = minimap::strip_bounds(own_bounds, minimap_width) {
            reserved_right = strip.size.width;
        }
        let build_own = |window: &mut Window, scroll_left: Pixels| {
            let mut measuring = None;
            if wants_minimap {
                measuring = Some(Measuring { heights: &editor.line_heights, wraps: editor.wrap, reserved_right });
            }
            editor.read(|state| {
                let (mut layout, mut frame) = build_frame(
                    state,
                    scroll_top,
                    scroll_left,
                    own_bounds,
                    window,
                    &theme,
                    &status,
                    options,
                    jump,
                    &sources,
                    true,
                    measuring,
                    line_numbers,
                );
                if wants_minimap {
                    attach_minimap(&mut layout, &mut frame, state, minimap_width, scroll_top, furthest_scroll);
                }
                (layout, frame)
            })
        };
        // How far the text is scrolled sideways is only known once its lines have been shaped, so a
        // frame that wants another offset is built again with it.
        let mut scroll_left = editor.scroll_left;
        if editor.wrap {
            scroll_left = px(0.0);
        }
        let head = editor.read(|state| state.selections().newest().head);
        let mut built = build_own(window, scroll_left);
        let mut cursor_revealed = false;
        if let Some((layout, _)) = &built {
            let (wanted, revealed) = editor.scroll_left_wanted(layout, head);
            cursor_revealed = revealed;
            if wanted != scroll_left {
                scroll_left = wanted;
                built = build_own(window, scroll_left);
            }
        }
        let Some((layout, mut frame)) = built else {
            return Frame::empty(theme);
        };
        if let Some((companion_id, left, companion_label)) = companion_side {
            frame.companion = editor.read_document(companion_id, |state| {
                let (_, mut companion) = build_frame(
                    state,
                    scroll_top,
                    scroll_left,
                    left,
                    window,
                    &theme,
                    &status,
                    options,
                    None,
                    &sources,
                    false,
                    None,
                    line_numbers,
                );
                companion.label = companion_label;
                Box::new(companion)
            });
        }
        frame.label = own_label;
        let entity = self.editor.clone();
        let popovers = self.editor.update(cx, |editor, cx| {
            if editor.scroll_left != scroll_left {
                editor.set_scroll_left(scroll_left);
            }
            if cursor_revealed {
                editor.reveal_cursor_sideways = false;
            }
            let popovers = popup::build(&entity, editor, &layout, &theme, bounds, window, cx);
            editor.layout = Some(layout);
            editor.report_places();
            editor.center_pending_row(cx);
            editor.hints_may_be_stale(cx);
            popovers
        });
        for popover in popovers {
            window.defer_draw(popover.element, popover.origin, 1);
        }
        frame.prepaint_took = prepaint_started.elapsed();
        frame
    }

    /// Paints the background, the cursors' lines, decorated ranges, selections, the gutter, the
    /// text, what is drawn under and after it, and the cursors.
    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let paint_started = std::time::Instant::now();
        let focus = self.editor.read(cx).focus.clone();
        let focused = focus.is_focused(window);
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(fill(bounds, frame.theme.background));
        });
        if let Some(companion) = &frame.companion {
            paint_frame(companion, focused, window, cx);
            let divider = Bounds::new(
                point(frame.bounds.left() - DIVIDER_WIDTH, bounds.top()),
                size(DIVIDER_WIDTH, bounds.size.height),
            );
            window.paint_quad(fill(divider, frame.theme.indent_guide));
        }
        paint_frame(frame, focused, window, cx);
        self.report_latency(frame, paint_started, cx);
    }
}

/// Paints one frame inside its box: the cursors' lines, decorated ranges, selections, the gutter,
/// the text, what is drawn under and after it, and the cursors.
fn paint_frame(frame: &Frame, focused: bool, window: &mut Window, cx: &mut App) {
    if let Some(label) = &frame.label {
        paint_side_label(label, frame.gutter_width, &frame.theme, window, cx);
    }
    let bounds = frame.bounds;
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let theme = &frame.theme;
        for row in &frame.rows {
            let line = Bounds::new(point(bounds.left(), row.top), size(bounds.size.width, row.height));
            if let Some(tint) = row.tint {
                window.paint_quad(fill(line, tint));
            }
            if row.is_cursor_row {
                window.paint_quad(fill(line, theme.current_line));
            }
        }
        // The gutter stays where it is while the text moves sideways under its edge.
        for mark in &frame.gutter_marks {
            paint_gutter_mark(mark, window, cx);
        }
        for row in &frame.rows {
            // A wrapped line's number stands beside its first piece.
            if let Some((number, number_left)) = &row.number {
                let _ = number.paint(point(*number_left, row.top), row.piece_height, window, cx);
            }
        }
        window.with_content_mask(Some(ContentMask { bounds: frame.text_area }), |window| {
            paint_text_area(frame, focused, window, cx)
        });
        if let Some(minimap) = &frame.minimap {
            minimap::paint(minimap, theme, window);
        }
        vim_paint::paint_command_line(&frame.vim, theme, window, cx);
    });
}

/// Paints everything that is in text coordinates, so it moves when the text is scrolled sideways:
/// what goes behind the text, the text, what is drawn under and after it, and the cursors. The
/// caller clips it to the text area, so none of it reaches over the gutter.
fn paint_text_area(frame: &Frame, focused: bool, window: &mut Window, cx: &mut App) {
    let theme = &frame.theme;
    for row in &frame.rows {
        for (span, color) in &row.emphasis {
            window.paint_quad(fill(*span, *color));
        }
    }
    indent_paint::paint_guides(&frame.guides, theme, window);
    for (range, color) in &frame.range_backgrounds {
        window.paint_quad(fill(*range, *color));
    }
    for selection in &frame.selections {
        window.paint_quad(fill(*selection, theme.selection));
    }
    jump_paint::paint_behind_text(&frame.jump, theme, window);
    vim_paint::paint_behind_text(&frame.vim, theme, focused, window);
    for row in &frame.rows {
        let origin = point(frame.text_left, row.top);
        let _ = row.text.paint(origin, row.piece_height, TextAlign::Left, None, window, cx);
    }
    for line_end in &frame.line_ends {
        let _ = line_end.shaped.paint(line_end.origin, line_end.height, window, cx);
    }
    for underline in &frame.decoration_underlines {
        let style = UnderlineStyle {
            thickness: DECORATION_UNDERLINE_THICKNESS,
            color: Some(underline.color),
            wavy: underline.wavy,
        };
        window.paint_underline(underline.origin, underline.width, &style);
    }
    for underline in &frame.underlines {
        window.paint_quad(fill(*underline, theme.foreground));
    }
    let mut cursor_color = theme.cursor;
    if !focused {
        cursor_color.a = 0.4;
    }
    for cursor in &frame.cursors {
        window.paint_quad(fill(*cursor, cursor_color));
    }
    jump_paint::paint_over_text(&frame.jump, theme, window, cx);
}

/// Takes the band a side's name is drawn in off the top of the side's box: answers the band, and
/// the box below it that the side's text is drawn in.
fn take_label_band(bounds: Bounds<Pixels>) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let height = LABEL_BAND_HEIGHT.min(bounds.size.height);
    let band = Bounds::new(bounds.origin, size(bounds.size.width, height));
    let body =
        Bounds::new(point(bounds.left(), bounds.top() + height), size(bounds.size.width, bounds.size.height - height));
    (band, body)
}

/// Paints a side's name in its band, where the side's text starts, with a line under the band.
fn paint_side_label(label: &SideLabel, gutter_width: Pixels, theme: &EditorTheme, window: &mut Window, cx: &mut App) {
    let band = label.band;
    window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
        let _ = label.shaped.paint(point(band.left() + gutter_width, band.top()), band.size.height, window, cx);
    });
    let rule = Bounds::new(point(band.left(), band.bottom() - DIVIDER_WIDTH), size(band.size.width, DIVIDER_WIDTH));
    window.paint_quad(fill(rule, theme.indent_guide));
}

/// Shapes the name of a side of a side-by-side diff in the editor's font, smaller than the text.
fn shape_label(window: &mut Window, text: &str, color: Hsla) -> ShapedLine {
    let run = text_run(text.len(), &HighlightStyle::plain(color), None);
    window.text_system().shape_line(SharedString::from(text.to_string()), LABEL_FONT_SIZE, &[run], None)
}

/// Splits the element's box for a side-by-side diff: the old side on the left, the document on
/// the right, with the divider between them.
fn split_bounds(bounds: Bounds<Pixels>) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let half = (bounds.size.width / 2.0).floor();
    let left = Bounds::new(bounds.origin, size(half - DIVIDER_WIDTH, bounds.size.height));
    let right =
        Bounds::new(point(bounds.left() + half, bounds.top()), size(bounds.size.width - half, bounds.size.height));
    (left, right)
}

impl EditorElement {
    /// Prints how long the keystroke that caused this frame took, when `GROVE_LATENCY` is set:
    /// from reaching the view to the end of painting, and the parts of that.
    fn report_latency(&self, frame: &Frame, paint_started: std::time::Instant, cx: &mut App) {
        if !self.editor.read(cx).measure_latency {
            return;
        }
        let Some(probe) = self.editor.update(cx, |editor, _| editor.latency_probe.take()) else {
            return;
        };
        let waited = paint_started.duration_since(probe.arrived_at).saturating_sub(frame.prepaint_took);
        eprintln!(
            "[latency] handled {:.2} ms, waited for the frame {:.2} ms, prepared {:.2} ms, painted {:.2} ms, key to end of paint {:.2} ms",
            probe.handled.as_secs_f64() * 1000.0,
            waited.as_secs_f64() * 1000.0,
            frame.prepaint_took.as_secs_f64() * 1000.0,
            paint_started.elapsed().as_secs_f64() * 1000.0,
            probe.arrived_at.elapsed().as_secs_f64() * 1000.0,
        );
    }
}

/// Paints one mark in the gutter.
fn paint_gutter_mark(mark: &GutterPaint, window: &mut Window, cx: &mut App) {
    match mark {
        GutterPaint::Shape { bounds, color, radius } => {
            window.paint_quad(fill(*bounds, *color).corner_radii(*radius));
        }
        GutterPaint::Glyph { shaped, origin, height } => {
            let _ = shaped.paint(*origin, *height, window, cx);
        }
    }
}

/// The decorations a frame needs, sorted out by what they do to the row they are on.
struct RowDecorations<'a> {
    /// Inlays by buffer row, ordered by column.
    inlays: HashMap<usize, Vec<(usize, &'a str, Tone)>>,
    /// The text after the end of a line, by buffer row.
    line_ends: HashMap<usize, (&'a str, Tone)>,
}

impl<'a> RowDecorations<'a> {
    /// Picks the inlays and line-end text out of the decorations in view. Where several put text
    /// after one line, the first wins.
    fn new(decorations: &[Placed<'a>]) -> Self {
        let mut inlays: HashMap<usize, Vec<(usize, &str, Tone)>> = HashMap::new();
        let mut line_ends = HashMap::new();
        for placed in decorations {
            match placed.kind {
                DecorationKind::Inlay { text, tone } => {
                    let tone = tone.unwrap_or(Tone::Inlay);
                    inlays.entry(placed.start.row).or_default().push((placed.start.column, text.as_str(), tone));
                }
                DecorationKind::LineEnd { text, tone } => {
                    line_ends.entry(placed.start.row).or_insert((text.as_str(), tone.unwrap_or(Tone::LineEnd)));
                }
                _ => {}
            }
        }
        for row_inlays in inlays.values_mut() {
            row_inlays.sort_by_key(|(column, _, _)| *column);
        }
        RowDecorations { inlays, line_ends }
    }
}

/// The buffer rows that display rows show, as the first and one past the last, or an empty range
/// when none shows a line.
fn text_row_range(display_rows: &[DisplayRow]) -> Range<usize> {
    let mut rows = display_rows.iter().filter_map(|row| match row {
        DisplayRow::Text(row) => Some(*row),
        DisplayRow::Block { .. } => None,
    });
    let Some(first) = rows.next() else {
        return 0..0;
    };
    first..rows.last().unwrap_or(first) + 1
}

/// Where the blocks go, for the display map.
fn block_map(blocks: &[PlacedBlock]) -> BlockMap {
    let slots: Vec<BlockSlot> =
        blocks.iter().map(|block| BlockSlot { slot: block.slot, height: block.lines.len() }).collect();
    BlockMap::new(&slots)
}

/// Shapes the rows in view, coloured by their syntax, and works out where the selections,
/// cursors and decorations are drawn, for a state scrolled to `scroll_top` and `scroll_left` in a box
/// of `bounds`. Also gives the layout the pointer is mapped through. A frame that is not `active`, such as the
/// old side of a side-by-side diff, has no cursors or selections, only the text and its decorations.
#[allow(clippy::too_many_arguments)]
fn build_frame(
    state: &EditorState,
    scroll_top: Pixels,
    scroll_left: Pixels,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    theme: &EditorTheme,
    status: &InputStatus,
    options: EditorOptions,
    jump: Option<&JumpSession>,
    sources: &SourceFilter,
    active: bool,
    measuring: Option<Measuring>,
    line_numbers: bool,
) -> (Layout, Frame) {
    let line_count = state.buffer().line_count();
    let digits = line_count.max(1).to_string().len();
    let digit_width = shape_plain(window, &"0".repeat(digits), theme.line_number).width;
    // Without line numbers there is no gutter, and the text starts at the left edge.
    let mut gutter_width = px(0.0);
    if line_numbers {
        gutter_width = digit_width + GUTTER_PADDING * 2.0;
    }
    let text_area_left = bounds.left() + gutter_width;
    let text_left = text_area_left - scroll_left;
    let mut text_right = bounds.right();
    if let Some(measuring) = &measuring {
        text_right -= measuring.reserved_right;
    }

    let blocks = state.decoration_blocks_for(sources);
    let blocks_map = block_map(&blocks);
    let mut wrap_width = None;
    let mut row_layout = RowLayout::new(blocks_map.total_rows(line_count));
    if let Some(measuring) = measuring {
        if measuring.wraps {
            wrap_width = Some(wrap::wrap_width(text_right - text_area_left));
        }
        if wrap_width.is_some() || theme.has_own_fonts() {
            let shaping = LineShaping { theme, wrap_width };
            row_layout = measuring.heights.borrow_mut().row_layout(state, &blocks_map, &shaping, window);
        }
    }
    let first_display_row = row_layout.row_at(scroll_top);
    let first_row_top = bounds.top() - (scroll_top - row_layout.top_of(first_display_row));
    let rows_drawn = row_layout.rows_covering(first_display_row, bounds.size.height);
    let end_display_row = (first_display_row + rows_drawn).min(row_layout.rows());
    let display_rows: Vec<DisplayRow> =
        (first_display_row..end_display_row).map(|row| blocks_map.row_at(row)).collect();
    let text_rows = text_row_range(&display_rows);

    let mut visible_selections = state.selections().in_rows(text_rows.start, text_rows.end);
    if !active {
        visible_selections = &[];
    }
    let cursor_rows: HashSet<usize> = visible_selections
        .iter()
        .filter(|selection| selection.is_empty())
        .map(|selection| selection.head.row)
        .collect();
    let syntax = state.highlights(text_rows.clone());
    let decorations = state.decorations_in_rows_for(text_rows.clone(), sources);
    let row_decorations = RowDecorations::new(&decorations);
    let line_tints = line_tints(&decorations, theme);

    let mut visible_rows = Vec::with_capacity(display_rows.len());
    let mut painted_rows = Vec::with_capacity(display_rows.len());
    let mut line_ends = Vec::new();
    for (index, display_row) in display_rows.iter().enumerate() {
        let display_index = first_display_row + index;
        let top = first_row_top + (row_layout.top_of(display_index) - row_layout.top_of(first_display_row));
        let height = row_layout.height_of(display_index);
        match *display_row {
            DisplayRow::Text(row) => {
                let is_cursor_row = cursor_rows.contains(&row);
                let mut number = None;
                if line_numbers {
                    let number_color = if is_cursor_row { theme.current_line_number } else { theme.line_number };
                    let shaped = shape_plain(window, &(row + 1).to_string(), number_color);
                    let number_left = bounds.left() + GUTTER_PADDING + digit_width - shaped.width;
                    number = Some((shaped, number_left));
                }
                let inlays = row_decorations.inlays.get(&row).map(Vec::as_slice).unwrap_or_default();
                let display = line_with_inlays(&state.buffer().line(row), inlays);
                let inlay_tones: Vec<Tone> = inlays.iter().map(|(_, _, tone)| *tone).collect();
                let spans = &syntax[row - text_rows.start];
                let line = shape_line(window, row, display, spans, &inlay_tones, theme, wrap_width);
                if let Some((line_end_text, tone)) = row_decorations.line_ends.get(&row) {
                    let shaped = shape_italic(window, line_end_text, theme.tone(*tone));
                    let last_piece = line.piece_count() - 1;
                    let left = text_left + line.piece_width(last_piece) + LINE_END_GAP;
                    let origin = point(left, top + line.piece_top(last_piece));
                    line_ends.push(LineEndPaint { shaped, origin, height: line.piece_height });
                }
                painted_rows.push(PaintedRow {
                    top,
                    height,
                    piece_height: line.piece_height,
                    number,
                    text: line.shaped.clone(),
                    is_cursor_row,
                    tint: line_tints.get(&row).copied(),
                    emphasis: Vec::new(),
                });
                visible_rows.push(VisibleRow::Text(line));
            }
            DisplayRow::Block { block, line } => {
                let placed = &blocks[block];
                let tone = placed.tone.unwrap_or(Tone::Inlay);
                let color = theme.tone(tone);
                let display = DisplayLine::new(&placed.lines[line]);
                let run = text_run(display.text.len(), &HighlightStyle::plain(color), None);
                let text = shape_wrapped(window, &display.text, &[run], FONT_SIZE, None);
                let row_box = (top, height);
                let emphasis = block_emphasis(placed, line, &display, &text, text_left, row_box, theme);
                painted_rows.push(PaintedRow {
                    top,
                    height,
                    piece_height: ROW_HEIGHT,
                    number: None,
                    text,
                    is_cursor_row: false,
                    tint: Some(color.opacity(block_opacity(tone))),
                    emphasis,
                });
                visible_rows.push(VisibleRow::Block { row: placed.row, placement: placed.placement });
            }
        }
    }

    let keyed = keyed_blocks(&blocks, &blocks_map);
    let widest_line = widest_drawn(&painted_rows, &line_ends, text_left);
    let layout = Layout {
        bounds,
        text_left,
        text_area_left,
        text_right,
        scroll_left,
        widest_line,
        first_display_row,
        first_row_top,
        blocks: blocks_map,
        row_layout,
        wrap_width,
        rows: visible_rows,
        minimap: None,
        keyed_blocks: keyed,
    };
    let selections = visible_selections
        .iter()
        .flat_map(|selection| vim_paint::selection_spans(&layout, selection, status.selection))
        .collect();
    let character_width = vim_paint::character_width(window, theme.foreground);
    let mut underlines = Vec::new();
    let mut cursors = Vec::new();
    let mut vim = VimPaint::default();
    if active {
        underlines = state.marked_range().map(|(start, end)| underline_bounds(&layout, start, end)).unwrap_or_default();
        let (cursor_bounds, block_cursors) =
            vim_paint::cursor_bounds_for(&layout, visible_selections, status, character_width);
        cursors = cursor_bounds;
        vim = VimPaint { block_cursors, command_line: vim_paint::command_line(&layout, status, theme, window) };
    }
    let (range_backgrounds, decoration_underlines) = range_decorations(&layout, &decorations, theme);
    let mut guides = Vec::new();
    if options.indent_guides {
        guides = indent_paint::guide_lines(state, &layout, character_width);
    }
    let gutter_marks = gutter_marks(&layout, &decorations, theme, window);
    let mut jump_paint = JumpPaint::default();
    if let Some(session) = jump {
        jump_paint = jump_paint::build(session, &layout, theme, character_width, window);
    }
    let frame = Frame {
        bounds,
        companion: None,
        label: None,
        rows: painted_rows,
        gutter_width,
        text_left,
        text_area: Bounds::from_corners(point(text_area_left, bounds.top()), point(text_right, bounds.bottom())),
        selections,
        range_backgrounds,
        guides,
        decoration_underlines,
        gutter_marks,
        line_ends,
        cursors,
        underlines,
        vim,
        jump: jump_paint,
        minimap: None,
        theme: theme.clone(),
        prepaint_took: std::time::Duration::ZERO,
    };
    (layout, frame)
}

/// How far right of the text's start the furthest of the drawn rows ends: the text itself, or
/// what is added after it.
fn widest_drawn(rows: &[PaintedRow], line_ends: &[LineEndPaint], text_left: Pixels) -> Pixels {
    let mut widest = px(0.0);
    for row in rows {
        widest = widest.max(row.text.unwrapped_layout.width);
    }
    for line_end in line_ends {
        widest = widest.max(line_end.origin.x - text_left + line_end.shaped.width);
    }
    widest
}

/// The blocks that have a key, with the display rows each covers.
fn keyed_blocks(blocks: &[PlacedBlock], map: &BlockMap) -> Vec<KeyedBlock> {
    let mut keyed = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let Some(key) = block.key else {
            continue;
        };
        let Some(rows) = map.rows_of(index) else {
            continue;
        };
        keyed.push(KeyedBlock { key: key.to_string(), rows });
    }
    keyed
}

/// Gives a frame the minimap, when the view has one and is wide enough to share, and records where
/// it is on the layout so the pointer can tell it from the text.
fn attach_minimap(
    layout: &mut Layout,
    frame: &mut Frame,
    state: &EditorState,
    width: Pixels,
    scroll_top: Pixels,
    furthest_scroll: Pixels,
) {
    let Some(strip) = minimap::strip_bounds(layout.bounds, width) else {
        return;
    };
    layout.minimap = Some(strip);
    let view_height = layout.bounds.size.height;
    frame.minimap = Some(minimap::build(state, strip, scroll_top, furthest_scroll, view_height, &frame.theme));
}

/// How opaque a tone is as a background behind text: the words a diff changed stand out from the rest.
fn background_opacity(tone: Tone) -> f32 {
    match tone {
        Tone::AddedWord | Tone::DeletedWord => WORD_OPACITY,
        _ => BACKGROUND_OPACITY,
    }
}

/// How opaque a tone is behind a whole row of a block: fillers are barely there.
fn block_opacity(tone: Tone) -> f32 {
    match tone {
        Tone::Filler => FILLER_OPACITY,
        _ => BLOCK_OPACITY,
    }
}

/// The tint of each buffer row a line decoration covers, such as the lines of a diff hunk.
fn line_tints(decorations: &[Placed], theme: &EditorTheme) -> HashMap<usize, Hsla> {
    let mut tints = HashMap::new();
    for placed in decorations {
        let DecorationKind::Line { tone } = placed.kind else {
            continue;
        };
        let color = theme.tone(*tone).opacity(BLOCK_OPACITY);
        for row in placed.start.row..=placed.end.row {
            tints.insert(row, color);
        }
    }
    tints
}

/// The strongly tinted stretches of one row of a block, where its emphasis marks them.
fn block_emphasis(
    block: &PlacedBlock,
    line: usize,
    display: &DisplayLine,
    shaped: &WrappedLine,
    text_left: Pixels,
    (top, height): (Pixels, Pixels),
    theme: &EditorTheme,
) -> Vec<(Bounds<Pixels>, Hsla)> {
    let shaped = &shaped.unwrapped_layout;
    let tone = match block.tone {
        Some(Tone::Deleted) => Tone::DeletedWord,
        Some(Tone::Added) => Tone::AddedWord,
        _ => return Vec::new(),
    };
    let color = theme.tone(tone).opacity(WORD_OPACITY);
    let marked = block.emphasis.iter().filter(|emphasis| emphasis.line == line);
    marked
        .map(|emphasis| {
            let left = text_left + shaped.x_for_index(display.range_start_offset(emphasis.start));
            let right = text_left + shaped.x_for_index(display.range_end_offset(emphasis.end));
            (Bounds::new(point(left, top), size(right - left, height)), color)
        })
        .collect()
}

/// A buffer line laid out with the inlays on it, which must be ordered by column.
fn line_with_inlays(line: &str, inlays: &[(usize, &str, Tone)]) -> DisplayLine {
    let texts: Vec<InlayText> = inlays.iter().map(|(column, text, _)| InlayText { column: *column, text }).collect();
    DisplayLine::with_inlays(line, &texts)
}

/// The backgrounds and the lines under text that highlight decorations ask for.
fn range_decorations(
    layout: &Layout,
    decorations: &[Placed],
    theme: &EditorTheme,
) -> (Vec<(Bounds<Pixels>, Hsla)>, Vec<DecorationUnderline>) {
    let mut backgrounds = Vec::new();
    let mut underlines = Vec::new();
    for placed in decorations {
        let DecorationKind::Highlight { background, underline } = placed.kind else {
            continue;
        };
        if placed.start == placed.end {
            continue;
        }
        let spans = span_bounds(layout, placed.start, placed.end, px(0.0));
        if let Some(tone) = background {
            let color = background_color(theme, *tone);
            backgrounds.extend(spans.iter().map(|span| (*span, color)));
        }
        let Some(underline) = underline else {
            continue;
        };
        let wavy = underline.style == UnderlineKind::Squiggle;
        let height = if wavy { DECORATION_UNDERLINE_THICKNESS * 3.0 } else { DECORATION_UNDERLINE_THICKNESS };
        for span in &spans {
            let origin = point(span.left(), span.bottom() - height - px(1.0));
            underlines.push(DecorationUnderline {
                origin,
                width: span.size.width,
                wavy,
                color: theme.tone(underline.tone),
            });
        }
    }
    (backgrounds, underlines)
}

/// The colour a decoration's background is drawn in: the tone's, faded so the text stays readable.
/// An occurrence's is the theme's own, which is already a quiet background.
fn background_color(theme: &EditorTheme, tone: Tone) -> Hsla {
    if tone == Tone::Occurrence {
        return theme.tone(tone);
    }
    theme.tone(tone).opacity(background_opacity(tone))
}

/// The marks gutter decorations put beside the line numbers on the rows in view.
fn gutter_marks(layout: &Layout, decorations: &[Placed], theme: &EditorTheme, window: &mut Window) -> Vec<GutterPaint> {
    let mut marks = Vec::new();
    let left = layout.bounds.left();
    for placed in decorations {
        let DecorationKind::Gutter { mark, tone } = placed.kind else {
            continue;
        };
        let color = theme.tone(tone.unwrap_or(Tone::Info));
        let rows = match mark {
            GutterMark::Bar => placed.start.row..placed.end.row + 1,
            _ => placed.start.row..placed.start.row + 1,
        };
        for row in rows {
            let Some((line, top, height)) = layout.line_of(row) else {
                continue;
            };
            let first_piece = line.piece_height;
            match mark {
                GutterMark::Bar => {
                    let bar = Bounds::new(point(left + GUTTER_BAR_INSET, top), size(GUTTER_BAR_WIDTH, height));
                    marks.push(GutterPaint::Shape { bounds: bar, color, radius: px(0.0) });
                }
                // A dot and a glyph stand beside a wrapped line's first piece, as its number does.
                GutterMark::Dot => {
                    let origin = point(left + GUTTER_BAR_INSET, top + (first_piece - GUTTER_DOT_SIZE) / 2.0);
                    let dot = Bounds::new(origin, size(GUTTER_DOT_SIZE, GUTTER_DOT_SIZE));
                    marks.push(GutterPaint::Shape { bounds: dot, color, radius: GUTTER_DOT_SIZE / 2.0 });
                }
                GutterMark::Notch => {
                    let notch = Bounds::new(
                        point(left + GUTTER_BAR_INSET, top - GUTTER_NOTCH_HEIGHT / 2.0),
                        size(GUTTER_NOTCH_WIDTH, GUTTER_NOTCH_HEIGHT),
                    );
                    marks.push(GutterPaint::Shape { bounds: notch, color, radius: px(0.0) });
                }
                GutterMark::Glyph(character) => {
                    let shaped = shape_plain(window, &character.to_string(), color);
                    let origin = point(left + (GUTTER_PADDING - shaped.width) / 2.0, top);
                    marks.push(GutterPaint::Glyph { shaped, origin, height: first_piece });
                }
            }
        }
    }
    marks
}

/// Where a cursor is drawn, or none while its row is scrolled out of view.
pub(super) fn cursor_bounds(layout: &Layout, head: Position) -> Option<Bounds<Pixels>> {
    let (line, top, _) = layout.line_of(head.row)?;
    let at = line.point_of(line.display.offset_of(head.column));
    Some(Bounds::new(point(layout.text_left + at.x, top + at.y), size(CURSOR_WIDTH, line.piece_height)))
}

/// A thin line along the bottom of each visible row a range covers.
fn underline_bounds(layout: &Layout, start: Position, end: Position) -> Vec<Bounds<Pixels>> {
    let spans = span_bounds(layout, start, end, px(0.0));
    spans
        .iter()
        .map(|span| {
            let origin = point(span.left(), span.bottom() - UNDERLINE_HEIGHT);
            Bounds::new(origin, size(span.size.width, UNDERLINE_HEIGHT))
        })
        .collect()
}

/// One rectangle per visible piece of a line a range covers, as tall as a piece. The last piece
/// of a line the range runs past the end of is widened by `line_ending_width`. A range starts
/// after the inlays at its first column and takes in the ones inside it.
pub(super) fn span_bounds(
    layout: &Layout,
    start: Position,
    end: Position,
    line_ending_width: Pixels,
) -> Vec<Bounds<Pixels>> {
    let mut spans = Vec::new();
    for (index, visible) in layout.rows.iter().enumerate() {
        let VisibleRow::Text(line) = visible else {
            continue;
        };
        if line.row < start.row || line.row > end.row {
            continue;
        }
        let runs_past_end = line.row != end.row;
        let left_offset = if line.row == start.row { line.display.range_start_offset(start.column) } else { 0 };
        let right_offset =
            if runs_past_end { line.display.text.len() } else { line.display.range_end_offset(end.column) };
        let first_piece = line.piece_of(left_offset);
        let last_piece = line.piece_ending_at(right_offset).max(first_piece);
        for piece in first_piece..=last_piece {
            let mut left = px(0.0);
            if piece == first_piece {
                left = line.x_in_piece(left_offset, piece);
            }
            let mut right = line.piece_width(piece);
            if piece == last_piece {
                right = line.x_in_piece(right_offset, piece);
            }
            if runs_past_end && piece == last_piece {
                right += line_ending_width;
            }
            let top = layout.top_of_index(index) + line.piece_top(piece);
            spans.push(Bounds::new(point(layout.text_left + left, top), size(right - left, line.piece_height)));
        }
    }
    spans
}

/// How wide a line of text is in the editor's font at the size popovers use.
pub(super) fn measure_text_width(window: &mut Window, text: &str) -> Pixels {
    let run = text_run(text.len(), &HighlightStyle::plain(Hsla::default()), None);
    let size = px(13.0);
    window.text_system().shape_line(SharedString::from(text.to_string()), size, &[run], None).width
}

/// Shapes one line of text in the editor's font, in a single colour.
pub(super) fn shape_plain(window: &mut Window, text: &str, color: Hsla) -> ShapedLine {
    shape_runs(window, text, &[text_run(text.len(), &HighlightStyle::plain(color), None)])
}

/// Like `shape_plain`, in italics.
fn shape_italic(window: &mut Window, text: &str, color: Hsla) -> ShapedLine {
    let italic = HighlightStyle { italic: true, ..HighlightStyle::plain(color) };
    shape_runs(window, text, &[text_run(text.len(), &italic, None)])
}

/// Shapes one line of text in the editor's font, in the colours of its runs, which must add up
/// to the length of the text.
fn shape_runs(window: &mut Window, text: &str, runs: &[TextRun]) -> ShapedLine {
    window.text_system().shape_line(SharedString::from(text.to_string()), FONT_SIZE, runs, None)
}

/// Shapes one line of text at a size, broken into pieces no wider than `width` when there is one.
fn shape_wrapped(
    window: &mut Window,
    text: &str,
    runs: &[TextRun],
    font_size: Pixels,
    width: Option<Pixels>,
) -> WrappedLine {
    let shaped = window.text_system().shape_text(SharedString::from(text.to_string()), font_size, runs, width, None);
    shaped.ok().and_then(|lines| lines.into_iter().next()).unwrap_or_default()
}

/// A buffer line shaped as the view draws it: each highlight in the theme's font for it, the
/// whole line at the largest size any of them asks for, and broken into pieces no wider than
/// `wrap_width` when there is one. `display` may have inlays, whose tones are in `inlay_tones`.
pub(super) fn shape_line(
    window: &mut Window,
    row: usize,
    display: DisplayLine,
    spans: &[HighlightSpan],
    inlay_tones: &[Tone],
    theme: &EditorTheme,
    wrap_width: Option<Pixels>,
) -> VisibleLine {
    let runs = text_runs(&display, spans, inlay_tones, theme);
    let font_size = line_font_size(spans, theme);
    let shaped = shape_wrapped(window, &display.text, &runs, font_size, wrap_width);
    VisibleLine { row, display, shaped, piece_height: rows::piece_height(font_size) }
}

/// The size a line is drawn at: the text's, or the largest any highlight on it asks for.
fn line_font_size(spans: &[HighlightSpan], theme: &EditorTheme) -> Pixels {
    let mut size = theme.font_size;
    for span in spans {
        if let Some(asked) = theme.style_of(span.id).and_then(|style| style.size) {
            size = size.max(asked);
        }
    }
    size
}

/// A run of `length` bytes painted in a style, on a background if it has one.
fn text_run(length: usize, style: &HighlightStyle, background: Option<Hsla>) -> TextRun {
    let mut run_font = font(style.family.clone());
    if style.bold {
        run_font = run_font.bold();
    }
    if style.italic {
        run_font = run_font.italic();
    }
    TextRun {
        len: length,
        font: run_font,
        color: style.color,
        background_color: background,
        underline: None,
        strikethrough: None,
    }
}

/// The byte ranges of a row's drawn text that its syntax highlights colour. Highlights are in
/// columns of the buffer line, so a tab before one is already accounted for by the display line.
fn syntax_segments(
    display: &DisplayLine,
    spans: &[HighlightSpan],
    theme: &EditorTheme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut segments = Vec::with_capacity(spans.len());
    let mut painted = 0;
    for span in spans {
        let start = display.range_start_offset(span.start_column).max(painted);
        let end = display.range_end_offset(span.end_column);
        if end <= start {
            continue;
        }
        if let Some(style) = theme.style_of(span.id) {
            segments.push((start..end, style.clone()));
        }
        painted = end;
    }
    segments
}

/// The runs a row is painted in: each highlighted stretch in its colour, each inlay in its
/// tone on a faint background, and the text between in the foreground.
fn text_runs(
    display: &DisplayLine,
    spans: &[HighlightSpan],
    inlay_tones: &[Tone],
    theme: &EditorTheme,
) -> Vec<TextRun> {
    let plain = theme.text_style();
    let segments = syntax_segments(display, spans, theme);
    let inlays = display.inlay_ranges();
    let mut boundaries = vec![0, display.text.len()];
    boundaries.extend(segments.iter().flat_map(|(range, _)| [range.start, range.end]));
    boundaries.extend(inlays.iter().flat_map(|range| [range.start, range.end]));
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut runs = Vec::with_capacity(boundaries.len());
    for pair in boundaries.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let inlay = inlays.iter().position(|range| range.start <= start && start < range.end);
        if let Some(index) = inlay {
            let color = theme.tone(inlay_tones.get(index).copied().unwrap_or(Tone::Inlay));
            let style = HighlightStyle { color, ..plain.clone() };
            runs.push(text_run(end - start, &style, Some(color.opacity(BLOCK_OPACITY))));
            continue;
        }
        let segment = segments.iter().find(|(range, _)| range.start <= start && start < range.end);
        let style = segment.map_or(&plain, |(_, style)| style);
        runs.push(text_run(end - start, style, None));
    }
    if runs.is_empty() {
        runs.push(text_run(0, &plain, None));
    }
    runs
}
