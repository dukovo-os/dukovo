// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags a test makes between elements found by role and name (section
//! 23.2 of the design), and what the source of the last drag was told.

use dukui_platform::{Button, PointerKind};

use super::{Modifiers, TestApp};
use crate::access::Role;
use crate::drag::DropOperation;

impl TestApp {
    /// Drags the element of role `from.0` named `from.1` onto the one of
    /// role `to.0` named `to.1` with the primary button, as a person
    /// does: a press in its middle, a move past the distance that starts
    /// a drag, a move to the target's middle and a release there.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for either element.
    pub fn drag(&mut self, from: (Role, &str), to: (Role, &str)) {
        self.drag_with(from, to, Modifiers::NONE);
    }

    /// [`TestApp::drag`] while `modifiers` are held: `Modifiers::CTRL`
    /// asks for a copy, `Modifiers::SHIFT` a move and both a link.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for either element.
    pub fn drag_with(&mut self, from: (Role, &str), to: (Role, &str), modifiers: Modifiers) {
        let start = self.middle_of(from.0, from.1);
        let end = self.middle_of(to.0, to.1);
        let text_size = self.text_size();
        // Twice the distance that starts a drag, toward the target.
        let (dx, dy) = (end.0 - start.0, end.1 - start.1);
        let length = dx.hypot(dy).max(f64::EPSILON);
        let step = (crate::host::DRAG_START * 2.0 * text_size).min(length);
        let past = (start.0 + dx / length * step, start.1 + dy / length * step);
        let primary = |pressed| PointerKind::Button { button: Button::Primary, pressed };
        self.pointer(PointerKind::Move, start, modifiers);
        self.pointer(primary(true), start, modifiers);
        self.pointer(PointerKind::Move, past, modifiers);
        self.pointer(PointerKind::Move, end, modifiers);
        self.pointer(primary(false), end, modifiers);
        self.settle();
    }

    /// Drops the files at `paths` on the element of role `to.0` named
    /// `to.1`, as a drag from a file manager does: the files arrive as
    /// copies, with the pointer in the element's middle.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for the element.
    pub fn drop_files<P: AsRef<std::path::Path>>(&mut self, to: (Role, &str), paths: &[P]) {
        let (x, y) = self.middle_of(to.0, to.1);
        let text_size = self.text_size();
        let paths: Vec<std::path::PathBuf> =
            paths.iter().map(|path| path.as_ref().to_path_buf()).collect();
        let at = crate::layout::Point::new(x / text_size, y / text_size);
        self.engine_mut().host.drop_files(at, &paths);
        self.settle();
    }

    /// Compares the window with `tests/golden/<name>.png`, as
    /// [`TestApp::snapshot`] does, with the rows of its lists drawn in the
    /// picture where the render thread would composite them from layers
    /// of their own.
    ///
    /// # Panics
    ///
    /// As [`TestApp::snapshot`].
    pub fn snapshot_flat(&mut self, name: &str) {
        self.settle();
        self.engine_mut().host.draw_flat(true);
        self.snapshot(name);
        self.engine_mut().host.draw_flat(false);
    }

    /// Where the drag's preview is and its size, if one shows, in the
    /// window's points, as the reader's places are.
    #[cfg(test)]
    pub(crate) fn drag_preview(&mut self) -> Option<crate::layout::Rect> {
        let text_size = self.text_size();
        Some(in_points(self.engine().host.tree().drag_preview()?, text_size))
    }

    /// The drop highlight, if one shows, in the window's points.
    #[cfg(test)]
    pub(crate) fn drop_highlight(&mut self) -> Option<crate::layout::Rect> {
        let text_size = self.text_size();
        Some(in_points(self.engine().host.tree().drop_highlight()?, text_size))
    }

    /// The pointer's shape the window last asked for.
    #[cfg(test)]
    pub(crate) fn pointer_shape(&mut self) -> Option<dukui_platform::CursorShape> {
        let engine = self.engine();
        engine.host.platform().cursor(engine.window)
    }

    /// Presses Ctrl alone, with the pointer still.
    #[cfg(test)]
    pub(crate) fn press_ctrl_alone(&mut self) {
        use dukui_platform::{Event, Key, KeyEvent, Named};
        let time = self.input_time();
        let engine = self.engine_mut();
        let key = KeyEvent {
            window: engine.window,
            key: Key::Named(Named::Control),
            code: 29,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers: dukui_platform::Modifiers {
                control: true,
                ..dukui_platform::Modifiers::default()
            },
            time,
        };
        engine.host.platform_mut().push(Event::Key(key));
        self.settle();
    }

    /// What names each element that drags with no keyboard twin.
    #[cfg(test)]
    pub(crate) fn drags_without_twin(&mut self) -> Vec<String> {
        self.start();
        self.engine_mut().host.drags_without_twin()
    }

    /// What the source of the last drag that ended was told: the
    /// operation the target performed, `Some(None)` when the drag was
    /// canceled or refused, and `None` when no drag has ended.
    pub fn drag_outcome(&mut self) -> Option<Option<DropOperation>> {
        self.settle();
        self.engine().host.drag_told()
    }
}

/// `rect`, in logical pixels, in the points of a window at `text_size`.
#[cfg(test)]
fn in_points(rect: crate::layout::Rect, text_size: f64) -> crate::layout::Rect {
    let corner = crate::layout::Point::new(rect.left() * text_size, rect.top() * text_size);
    crate::layout::Rect::new(
        corner,
        crate::layout::Size::new(rect.width(), rect.height()) * text_size,
    )
}
