//! Horizontal scrolling. A view that does not wrap lines has an offset sideways as well as down:
//! how far the text is moved left, in pixels from the left edge of the text area. The gutter and
//! the minimap stay where they are; only the text area moves.
//!
//! The offset is kept between zero and the widest line in view. Which line is widest is only known
//! once the frame has shaped the rows in view, so the frame asks (`Editor::scroll_left_wanted`)
//! and is built again when the answer differs from the offset it was built with.

use svelte_gpui::gpui::{Pixels, ScrollDelta, point, px};

use super::Editor;
use super::element::Layout;

/// How close to the edge of the text area the cursor may come before the view scrolls sideways.
pub const SCROLL_MARGIN: Pixels = px(24.0);

/// How far one notch of a horizontal mouse wheel moves the text.
pub const WHEEL_NOTCH: Pixels = px(40.0);

/// The offset that shows the stretch `left..right` of a line (measured from the left edge of the
/// text, unscrolled) in a text area `view_width` wide, with `margin` to spare, moving from `current` no further than
/// it has to.
pub fn scroll_to_reveal(current: f32, left: f32, right: f32, view_width: f32, margin: f32) -> f32 {
    if left - margin < current {
        return (left - margin).max(0.0);
    }
    if right + margin > current + view_width {
        return right + margin - view_width;
    }
    current
}

/// The furthest the text can be moved left: the widest line's end, with `room` to spare, at the
/// right edge of the text area. Zero when every line fits.
pub fn furthest_scroll_left(widest_line: f32, view_width: f32, room: f32) -> f32 {
    (widest_line + room - view_width.max(0.0)).max(0.0)
}

/// How far from the left edge of the text a pointer at `pointer_x` is. A pointer in the gutter,
/// left of `text_area_left`, is measured from the area's edge as it would be unscrolled, so a
/// click there still lands at the start of the line.
pub fn pointer_x_in_text(pointer_x: f32, text_area_left: f32, scroll_left: f32) -> f32 {
    if pointer_x < text_area_left {
        return pointer_x - text_area_left;
    }
    pointer_x - text_area_left + scroll_left
}

/// What the wheel does while Shift is held: its vertical movement goes sideways, unless the
/// wheel sends horizontal movement of its own.
pub fn shifted_delta(delta: ScrollDelta, shift: bool) -> ScrollDelta {
    if !shift {
        return delta;
    }
    match delta {
        ScrollDelta::Pixels(pixels) if pixels.x == px(0.0) => ScrollDelta::Pixels(point(pixels.y, px(0.0))),
        ScrollDelta::Lines(lines) if lines.x == 0.0 => ScrollDelta::Lines(point(lines.y, 0.0)),
        other => other,
    }
}

impl Layout {
    /// How wide the text area is: from the gutter to the minimap, or to the right edge without one.
    pub fn text_view_width(&self) -> Pixels {
        self.text_right - self.text_area_left
    }
}

impl Editor {
    /// Scrolls sideways to `scroll_left` and records it, as `set_scroll_top` does for the other axis.
    pub(super) fn set_scroll_left(&mut self, scroll_left: Pixels) {
        self.scroll_left = scroll_left;
        let Some(id) = self.document else {
            return;
        };
        if let Some(document) = self.documents.lock().get_mut(id) {
            document.scroll_left = f32::from(scroll_left);
        }
    }

    /// Where the document was last scrolled sideways to, or the left edge for one that is not open.
    pub(super) fn remembered_scroll_left(&self, id: Option<super::DocumentId>) -> Pixels {
        let Some(id) = id else {
            return px(0.0);
        };
        match self.documents.lock().get(id) {
            Some(document) => px(document.scroll_left),
            None => px(0.0),
        }
    }

    /// The most the text can be moved left, going by the widest line the last frame drew.
    pub(super) fn furthest_scroll_left(&self) -> Pixels {
        let Some(layout) = &self.layout else {
            return px(0.0);
        };
        if self.wrap {
            return px(0.0);
        }
        let room = f32::from(SCROLL_MARGIN * 2.0);
        px(furthest_scroll_left(f32::from(layout.widest_line), f32::from(layout.text_view_width()), room))
    }

    /// Moves the text sideways by a wheel's movement, the way `scroll_top - delta` does downward.
    pub(super) fn scroll_sideways_by(&mut self, delta: Pixels) {
        if self.wrap || delta == px(0.0) {
            return;
        }
        let target = (self.scroll_left - delta).clamp(px(0.0), self.furthest_scroll_left());
        self.set_scroll_left(target);
    }

    /// Where the text should be scrolled to sideways, given a frame built at `self.scroll_left`:
    /// far enough to show the newest cursor if a command asked for that and its line is drawn, and
    /// never past the widest line. A view that wraps is not scrolled. Answers whether the cursor
    /// was shown, so the request can be dropped.
    pub(super) fn scroll_left_wanted(&self, layout: &Layout, head: Option<super::Position>) -> (Pixels, bool) {
        if self.wrap {
            return (px(0.0), true);
        }
        let mut target = f32::from(layout.scroll_left);
        let mut revealed = false;
        if self.reveal_cursor_sideways
            && let Some(head) = head
            && let Some((left, right)) = head_extent(layout, head)
        {
            let view_width = f32::from(layout.text_view_width());
            target = scroll_to_reveal(target, f32::from(left), f32::from(right), view_width, f32::from(SCROLL_MARGIN));
            revealed = true;
        }
        if !layout.rows.is_empty() {
            let room = f32::from(SCROLL_MARGIN * 2.0);
            let furthest =
                furthest_scroll_left(f32::from(layout.widest_line), f32::from(layout.text_view_width()), room);
            target = target.clamp(0.0, furthest);
        }
        (px(target), revealed)
    }
}

/// The stretch of a drawn line the cursor at `head` takes up, measured from the left edge of the
/// text without any scroll, or none while its row is not drawn.
fn head_extent(layout: &Layout, head: super::Position) -> Option<(Pixels, Pixels)> {
    let (line, _, _) = layout.line_of(head.row)?;
    let offset = line.display.offset_of(head.column);
    let left = line.point_of(offset).x;
    let mut right = left + super::element::CURSOR_WIDTH;
    if offset < line.display.text.len() {
        let end = line.display.range_end_offset(head.column + 1);
        right = right.max(line.x_in_piece(end, line.piece_of(offset)));
    }
    Some((left, right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_in_view_leaves_the_offset_alone() {
        assert_eq!(scroll_to_reveal(100.0, 200.0, 210.0, 300.0, 24.0), 100.0);
    }

    #[test]
    fn a_cursor_past_the_right_edge_scrolls_just_enough_to_show_it_with_its_margin() {
        let offset = scroll_to_reveal(0.0, 500.0, 508.0, 300.0, 24.0);
        assert_eq!(offset, 508.0 + 24.0 - 300.0);
        assert_eq!(scroll_to_reveal(offset, 500.0, 508.0, 300.0, 24.0), offset);
    }

    #[test]
    fn a_cursor_before_the_left_edge_scrolls_back_and_column_zero_scrolls_all_the_way() {
        assert_eq!(scroll_to_reveal(400.0, 300.0, 308.0, 300.0, 24.0), 276.0);
        assert_eq!(scroll_to_reveal(400.0, 0.0, 8.0, 300.0, 24.0), 0.0);
        assert_eq!(scroll_to_reveal(400.0, 10.0, 18.0, 300.0, 24.0), 0.0);
    }

    #[test]
    fn the_furthest_offset_puts_the_widest_line_end_at_the_right_edge_with_room() {
        assert_eq!(furthest_scroll_left(1000.0, 300.0, 48.0), 748.0);
        assert_eq!(furthest_scroll_left(100.0, 300.0, 48.0), 0.0);
        assert_eq!(furthest_scroll_left(100.0, -5.0, 48.0), 148.0);
    }

    #[test]
    fn a_cursor_at_the_end_of_the_widest_line_can_be_shown_within_the_furthest_offset() {
        let (widest, view, margin) = (1000.0, 300.0, 24.0);
        let shown = scroll_to_reveal(0.0, widest - 8.0, widest + 2.0, view, margin);
        assert!(shown <= furthest_scroll_left(widest, view, margin * 2.0));
    }

    #[test]
    fn a_pointer_is_measured_from_the_text_with_the_scroll_added() {
        assert_eq!(pointer_x_in_text(150.0, 50.0, 0.0), 100.0);
        assert_eq!(pointer_x_in_text(150.0, 50.0, 400.0), 500.0);
        assert_eq!(pointer_x_in_text(50.0, 50.0, 400.0), 400.0);
    }

    #[test]
    fn a_pointer_in_the_gutter_ignores_the_scroll() {
        assert_eq!(pointer_x_in_text(30.0, 50.0, 400.0), -20.0);
    }

    /// A wheel movement as whether it is in lines, and its two axes, since `ScrollDelta` cannot be compared.
    fn parts(delta: ScrollDelta) -> (bool, f32, f32) {
        match delta {
            ScrollDelta::Lines(lines) => (true, lines.x, lines.y),
            ScrollDelta::Pixels(pixels) => (false, f32::from(pixels.x), f32::from(pixels.y)),
        }
    }

    #[test]
    fn shift_turns_a_vertical_wheel_sideways() {
        let down = ScrollDelta::Lines(point(0.0, -3.0));
        assert_eq!(parts(shifted_delta(down, true)), (true, -3.0, 0.0));
        assert_eq!(parts(shifted_delta(down, false)), (true, 0.0, -3.0));
        let touchpad = ScrollDelta::Pixels(point(px(0.0), px(-12.0)));
        assert_eq!(parts(shifted_delta(touchpad, true)), (false, -12.0, 0.0));
    }

    #[test]
    fn shift_leaves_a_wheel_that_already_goes_sideways_alone() {
        let sideways = ScrollDelta::Pixels(point(px(5.0), px(-12.0)));
        assert_eq!(parts(shifted_delta(sideways, true)), (false, 5.0, -12.0));
    }
}
