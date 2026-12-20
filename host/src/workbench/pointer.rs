//! Hover and pointer capture: a button pressed on an element holds the pointer until
//! it is released, wherever it goes.

use gpui::{Context, Window};

use super::Workbench;
use crate::render::{self};
use crate::tree::NodeId;

impl Workbench {
    /// The pointer entered or left an element that tracks it, which restyles it.
    pub(crate) fn hover_changed(&mut self, id: NodeId, hovered: bool, cx: &mut Context<Self>) {
        let mut set = self.interaction.hovered.borrow_mut();
        let changed = if hovered { set.insert(id) } else { set.remove(&id) };
        drop(set);
        if !changed {
            return;
        }
        let tree = self.svelte.tree.clone();
        let listens = tree.borrow().nodes.get(&id).is_some_and(|node| node.listeners.contains("hover"));
        if let Some(root) = self.enclosing_view(&tree.borrow(), id) {
            self.dirty_view(root, cx);
        }
        cx.notify();
        if listens {
            self.emit(id, "hover", format!("{{\"hovered\":{hovered}}}"), cx);
        }
    }

    /// The primary button went down on an element whose `active` style eases, or came up: it is
    /// drawn again with or without that style, which the host lays over its style like hover.
    pub(crate) fn press_changed(&mut self, id: NodeId, pressed: bool, cx: &mut Context<Self>) {
        let mut set = self.interaction.pressed.borrow_mut();
        let changed = if pressed { set.insert(id) } else { set.remove(&id) };
        drop(set);
        if changed {
            self.touch(id, cx);
        }
    }

    /// The element that hears the pointer until the button is released, if any.
    pub fn captured(&self) -> Option<NodeId> {
        self.captured
    }

    /// A button went down on `id`: it hears the pointer, wherever it goes, until release.
    pub fn capture_pointer(&mut self, id: NodeId) {
        self.captured = Some(id);
    }

    /// The pointer moved anywhere in the window while an element holds it.
    pub(crate) fn captured_motion(&mut self, event: &gpui::MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.text_mouse_move(event, window, cx);
        let Some(id) = self.captured else {
            return;
        };
        let detail = render::pointer_detail(id, event.position, event.modifiers, -1, 0, self);
        self.queue_move(id, detail, window, cx);
    }

    /// Holds a pointer move for the app until the display's next frame, replacing one held for the
    /// same element. A mouse that reports far more often than the display draws would otherwise
    /// run the app's move handler, and lay the app out, many times for one frame. A move held for
    /// another element is sent first, so the order between elements stays.
    pub(crate) fn queue_move(&mut self, id: NodeId, detail: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_move.as_ref().is_some_and(|(held, _)| *held != id) {
            self.flush_move(cx);
        }
        self.pending_move = Some((id, detail));
        if self.move_flush_pending {
            return;
        }
        self.move_flush_pending = true;
        let this = cx.weak_entity();
        window.on_next_frame(move |_window, cx| {
            this.update(cx, |workbench, cx| {
                workbench.move_flush_pending = false;
                workbench.flush_move(cx);
            })
            .ok();
        });
        cx.notify();
    }

    /// Sends the held pointer move, if any. Called before anything else the pointer does, a press,
    /// a release or the wheel, so the app hears them in the order they happened.
    pub(crate) fn flush_move(&mut self, cx: &mut Context<Self>) {
        let Some((id, detail)) = self.pending_move.take() else {
            return;
        };
        self.emit(id, "move", detail, cx);
    }

    /// A button was released anywhere in the window: the element holding the pointer hears it.
    pub(crate) fn release_pointer(&mut self, event: &gpui::MouseUpEvent, cx: &mut Context<Self>) {
        self.flush_move(cx);
        self.text_mouse_up(cx);
        let Some(id) = self.captured.take() else {
            return;
        };
        let button = match event.button {
            gpui::MouseButton::Left => 0,
            gpui::MouseButton::Middle => 1,
            _ => 2,
        };
        let detail = render::pointer_detail(id, event.position, event.modifiers, button, event.click_count, self);
        self.emit(id, "up", detail, cx);
    }
}
