//! Overlays inside overlays, drawn into a window without a display and then pressed and typed at.

use gpui::{
    AnyView, Entity, FocusHandle, Modifiers, MouseButton, Render, StyleRefinement, TestAppContext, VisualTestContext,
    point,
};

use super::*;

/// The names of what heard a press or a key, in the order they heard it.
type Heard = Rc<RefCell<Vec<&'static str>>>;

/// How a test lays out an overlay: at a point in the window, or below its parent's box.
fn overlay(content: impl IntoElement, at: Option<(f32, f32)>, layer: usize) -> Overlay {
    let placement = Placement {
        side: Side::Bottom,
        alignment: Alignment::Start,
        offset: 0.0,
        cross_offset: 0.0,
        flip: true,
        shift: true,
        margin: 0.0,
        at_point: at.is_some(),
    };
    Overlay::new(0, content.into_any_element(), placement, Rc::new(Cell::new(None)), at, layer)
}

/// A box that takes the pointer and notes its name when pressed.
fn pane(name: &'static str, width: f32, height: f32, heard: &Heard) -> gpui::Div {
    let heard = heard.clone();
    div()
        .w(px(width))
        .h(px(height))
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, _, _| heard.borrow_mut().push(name))
}

/// The inside of a dialog, kept as a view of its own: a button near the foot with a menu below
/// it, which has a submenu at its top right.
struct Inside {
    heard: Heard,
    focus: FocusHandle,
    renders: Rc<Cell<usize>>,
}

impl Render for Inside {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let heard = self.heard.clone();
        let submenu = pane("submenu", 80.0, 40.0, &self.heard)
            .track_focus(&self.focus)
            .on_key_down(move |_, _, _| heard.borrow_mut().push("submenu"));
        // The submenu hangs below a strip as wide as the menu's left half.
        let strip = div().absolute().left(px(100.0)).top_0().w(px(80.0)).child(overlay(submenu, None, 0));
        let menu = pane("menu", 100.0, 150.0, &self.heard).child(strip);
        let button = div().relative().w(px(100.0)).h(px(20.0)).child(overlay(menu, None, 0));
        div().size_full().pt(px(60.0)).child(button)
    }
}

/// A window with a dialog at (100, 100), 200 by 100, which clips what it holds.
struct Page {
    heard: Heard,
    inside: Entity<Inside>,
}

impl Render for Page {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let heard = self.heard.clone();
        let view = AnyView::from(self.inside.clone()).cached(StyleRefinement::default().size_full());
        let dialog = pane("dialog", 200.0, 100.0, &self.heard)
            .overflow_hidden()
            .on_key_down(move |_, _, _| heard.borrow_mut().push("dialog"))
            .child(view);
        div().size_full().child(pane("window", 800.0, 600.0, &self.heard)).child(overlay(
            dialog,
            Some((100.0, 100.0)),
            0,
        ))
    }
}

/// Opens the dialog page, with the focus handle of its submenu and the number of times its inside
/// was rendered.
fn dialog_page(cx: &mut TestAppContext) -> (Entity<Page>, Heard, FocusHandle, Rc<Cell<usize>>, &mut VisualTestContext) {
    let heard = Heard::default();
    let renders = Rc::new(Cell::new(0));
    let focus = cx.update(|cx| cx.focus_handle());
    let inside_heard = heard.clone();
    let inside_focus = focus.clone();
    let inside_renders = renders.clone();
    let page_heard = heard.clone();
    let (page, cx) = cx.add_window_view(move |_, cx| {
        let inside = cx.new(|_| Inside { heard: inside_heard, focus: inside_focus, renders: inside_renders });
        Page { heard: page_heard, inside }
    });
    cx.run_until_parked();
    (page, heard, focus, renders, cx)
}

/// Presses at a point and returns what heard it.
fn press(cx: &mut VisualTestContext, heard: &Heard, x: f32, y: f32) -> Vec<&'static str> {
    heard.borrow_mut().clear();
    cx.simulate_click(point(px(x), px(y)), Modifiers::default());
    heard.borrow().clone()
}

/// Checks that every level of the dialog page is where it belongs and on top there. The button
/// spans y 160 to 180, the menu hangs from it down to 330, and the submenu from the menu's top
/// right, at x 200 to 280 and y 180 to 220.
fn assert_stacked(cx: &mut VisualTestContext, heard: &Heard) {
    // Below the dialog's lower edge at 200, where the dialog's clip would have cut the menu off.
    assert_eq!(press(cx, heard, 150.0, 300.0), ["menu"]);
    assert_eq!(press(cx, heard, 150.0, 190.0), ["menu"]);
    assert_eq!(press(cx, heard, 240.0, 190.0), ["submenu"]);
    assert_eq!(press(cx, heard, 120.0, 120.0), ["dialog"]);
    assert_eq!(press(cx, heard, 50.0, 50.0), ["window"]);
}

#[gpui::test]
fn overlays_inside_a_view_inside_an_overlay_are_drawn_above_it(cx: &mut TestAppContext) {
    let (_, heard, _, _, cx) = dialog_page(cx);
    assert_stacked(cx, &heard);
}

#[gpui::test]
fn they_stay_when_the_view_around_them_is_drawn_from_what_it_kept(cx: &mut TestAppContext) {
    let (page, heard, _, renders, cx) = dialog_page(cx);
    for _ in 0..3 {
        // Pressing moves focus, which draws everything again; only the drawing after `notify` counts.
        let before = renders.get();
        page.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(renders.get(), before, "the inside was rendered again, so nothing was reused");
        assert_stacked(cx, &heard);
    }
}

#[gpui::test]
fn keys_reach_the_innermost_level_first(cx: &mut TestAppContext) {
    let (page, heard, focus, _, cx) = dialog_page(cx);
    cx.update(|window, _| window.focus(&focus));
    page.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    heard.borrow_mut().clear();
    cx.simulate_keystrokes("x");
    assert_eq!(*heard.borrow(), ["submenu", "dialog"]);
}

/// Two overlays at the window's top left, one after the other: `first`, 300 wide, holding
/// `nested`, 200 wide, and then `second`, 100 wide.
struct Siblings {
    heard: Heard,
    layers: [usize; 3],
}

impl Render for Siblings {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let [first, nested, second] = self.layers;
        let inner = overlay(pane("nested", 200.0, 200.0, &self.heard), Some((0.0, 0.0)), nested);
        let outer = pane("first", 300.0, 300.0, &self.heard).child(inner);
        div().size_full().child(overlay(outer, Some((0.0, 0.0)), first)).child(overlay(
            pane("second", 100.0, 100.0, &self.heard),
            Some((0.0, 0.0)),
            second,
        ))
    }
}

/// What is on top where all three overlap, where the first two do, and where only the first is.
fn on_top(cx: &mut TestAppContext, layers: [usize; 3]) -> Vec<&'static str> {
    let heard = Heard::default();
    let view_heard = heard.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Siblings { heard: view_heard, layers });
    cx.run_until_parked();
    [50.0, 150.0, 250.0].into_iter().flat_map(|at| press(cx, &heard, at, at)).collect()
}

#[gpui::test]
fn a_later_overlay_covers_what_is_nested_in_an_earlier_one(cx: &mut TestAppContext) {
    assert_eq!(on_top(cx, [0, 0, 0]), ["second", "nested", "first"]);
    assert_eq!(on_top(cx, [0, 0, 1]), ["second", "nested", "first"]);
}

#[gpui::test]
fn a_nested_overlay_of_a_higher_layer_covers_a_later_one(cx: &mut TestAppContext) {
    assert_eq!(on_top(cx, [0, 2, 1]), ["nested", "nested", "first"]);
}

#[gpui::test]
fn a_nested_overlay_is_at_least_as_high_as_the_one_it_is_in(cx: &mut TestAppContext) {
    assert_eq!(on_top(cx, [1, 0, 0]), ["nested", "nested", "first"]);
}
