// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags a test makes between elements found by role and name (section
//! 23.2 of the design), and what the source of the last drag was told.

use dukui_platform::{Button, PointerKind};

use super::{Modifiers, TestApp};
use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::drag::DropOperation;

/// A press of the primary button, or its release.
/// The release of the primary button.
const LET_GO: PointerKind = PointerKind::Button { button: Button::Primary, pressed: false };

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
        let end = self.middle_of(to.0, to.1);
        self.start_drag(from, end, modifiers);
        self.drop_at(end, modifiers);
    }

    /// [`TestApp::drag`] with the secondary button, for a target that then
    /// asks what the drop is to do.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for either element.
    pub fn drag_with_secondary(&mut self, from: (Role, &str), to: (Role, &str)) {
        let end = self.middle_of(to.0, to.1);
        self.press_and_move(from, end, Button::Secondary, Modifiers::NONE);
        self.pointer(PointerKind::Move, end, Modifiers::NONE);
        let let_go = PointerKind::Button { button: Button::Secondary, pressed: false };
        self.pointer(let_go, end, Modifiers::NONE);
        self.settle();
    }

    /// Drags the element of role `from.0` named `from.1` in the driven
    /// window to the element of role `to.0` named `to.1` in the app's open
    /// window `window`, as a person does: a press in its middle, a move
    /// past the distance that starts a drag, which the window server then
    /// carries, a move to the target's middle and a release there. The
    /// test drives the target's window from then on.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for either element, and when no drag that
    /// another window can take starts.
    pub fn drag_to_window(&mut self, from: (Role, &str), window: usize, to: (Role, &str)) {
        self.start_drag_away(from);
        let _ = self.window(window);
        let end = self.middle_of(to.0, to.1);
        self.drop_at(end, Modifiers::NONE);
    }

    /// Drags the element of role `from.0` named `from.1` out of the driven
    /// window and lets go of it where no window of the app is: nothing is
    /// dropped.
    ///
    /// # Panics
    ///
    /// As [`TestApp::drag_to_window`].
    pub fn drag_out_and_drop_nowhere(&mut self, from: (Role, &str)) {
        self.start_drag_away(from);
        self.drop_at((-1.0, -1.0), Modifiers::NONE);
    }

    /// Drags the element of role `from.0` named `from.1` onto another app,
    /// which does `does` with it as far as the source allows it. Returns
    /// what the other app could read, or none if the drag had nothing for
    /// other apps.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for the element.
    pub fn drag_to_another_app(
        &mut self,
        from: (Role, &str),
        does: DropOperation,
    ) -> Option<ClipboardData> {
        self.start_drag(from, (0.0, 0.0), Modifiers::NONE);
        let platform = self.engine_mut().host.platform_mut();
        let effect = does.effect();
        if !platform.dragged().is_some_and(|out| out.effects.contains(&effect)) {
            platform.cancel_drag();
        }
        let offer = platform.let_go_elsewhere(effect);
        self.button_down = false;
        self.settle();
        offer.map(|offer| ClipboardData::from_offer(&offer))
    }

    /// Drags `data` from another app onto the element of role `to.0` named
    /// `to.1` with `modifiers` held, and lets go of it there. The other app
    /// allows every operation. Returns the one that it is told of, or none
    /// if nothing was dropped.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for the element.
    pub fn drag_from_another_app(
        &mut self,
        data: &ClipboardData,
        to: (Role, &str),
        modifiers: Modifiers,
    ) -> Option<DropOperation> {
        let at = self.middle_of(to.0, to.1);
        let effects = DropOperation::ALL.map(DropOperation::effect);
        let platform = self.engine_mut().host.platform_mut();
        let brought = platform.drag_in(data.offer(), &effects, false);
        self.carry_drag(PointerKind::Move, at, modifiers);
        self.settle();
        self.carry_drag(LET_GO, at, modifiers);
        self.settle_work();
        brought.finished().flatten().map(DropOperation::of)
    }

    /// Drags `data` from another app onto the element of role `to.0` named
    /// `to.1`, and holds it there, for a test that goes on with
    /// [`TestApp::advance`].
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`], for the element.
    pub fn hold_from_another_app(&mut self, data: &ClipboardData, to: (Role, &str)) {
        let at = self.middle_of(to.0, to.1);
        let effects = DropOperation::ALL.map(DropOperation::effect);
        let platform = self.engine_mut().host.platform_mut();
        platform.drag_in(data.offer(), &effects, false);
        self.carry_drag(PointerKind::Move, at, Modifiers::NONE);
    }

    /// Presses the element of role `from.0` named `from.1` and drags it a
    /// little toward `end`, in the window's points, with `modifiers` held.
    pub(super) fn start_drag(&mut self, from: (Role, &str), end: (f64, f64), modifiers: Modifiers) {
        self.press_and_move(from, end, Button::Primary, modifiers);
    }

    /// The same with the button `button`.
    fn press_and_move(
        &mut self,
        from: (Role, &str),
        end: (f64, f64),
        button: Button,
        modifiers: Modifiers,
    ) {
        let start = self.middle_of(from.0, from.1);
        // Twice the distance that starts a drag.
        let (dx, dy) = (end.0 - start.0, end.1 - start.1);
        let length = dx.hypot(dy).max(f64::EPSILON);
        let step = (crate::host::DRAG_START * 2.0 * self.text_size()).min(length);
        let past = (start.0 + dx / length * step, start.1 + dy / length * step);
        self.pointer(PointerKind::Move, start, modifiers);
        self.pointer(PointerKind::Button { button, pressed: true }, start, modifiers);
        self.pointer(PointerKind::Move, past, modifiers);
    }

    /// Starts a drag of the element of role `from.0` named `from.1` that
    /// the window server carries over the app's windows.
    pub(super) fn start_drag_away(&mut self, from: (Role, &str)) {
        self.start_drag(from, (0.0, 0.0), Modifiers::NONE);
        let carried = self.engine().host.platform().dragging().is_some();
        assert!(
            carried,
            "no drag that another window can take started from the {:?} named {:?}: the app has \
             one window open, or the element has no `.drag`",
            from.0, from.1
        );
    }

    /// Carries the drag to `end` in the driven window's points and lets
    /// go of it there.
    pub(super) fn drop_at(&mut self, end: (f64, f64), modifiers: Modifiers) {
        self.pointer(PointerKind::Move, end, modifiers);
        self.pointer(LET_GO, end, modifiers);
        self.settle();
    }

    /// The pointer does `kind` at `(x, y)`, in the driven window's points,
    /// with `modifiers` held, while the window server carries a drag of the
    /// app's, which it moves over the window there or lets go of. The app
    /// then says what a drop there does, which the next report follows.
    pub(super) fn carry_drag(
        &mut self,
        kind: PointerKind,
        (x, y): (f64, f64),
        modifiers: Modifiers,
    ) {
        let host = &mut self.engine_mut().host;
        let shown = host.shown();
        let over = shown
            .surface_at((x, y))
            .or_else(|| shown.holds((x, y)).then(|| (shown.window(), (0.0, 0.0))));
        let platform = host.platform_mut();
        platform.drag_held(modifiers.platform());
        match (kind, over) {
            (PointerKind::Move, Some((window, (left, top)))) => {
                platform.drag_to(window, (x - left, y - top));
            }
            (PointerKind::Move, None) | (PointerKind::Leave, _) => platform.drag_off(),
            (PointerKind::Button { pressed: false, .. }, _) => {
                platform.let_go_drag();
                self.button_down = false;
            }
            _ => {}
        }
        self.turn();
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
        self.engine_mut().host.hold_files(at, &paths);
        // A web page says only now whether it takes them.
        self.settle();
        self.engine_mut().host.drop_held();
        self.settle();
    }

    /// What another app can read of the drag that the window server carries.
    #[cfg(test)]
    pub(crate) fn dragged(&mut self) -> Option<ClipboardData> {
        let out = self.engine_mut().host.platform_mut().dragged()?;
        Some(ClipboardData::from_offer(&out.offer))
    }

    /// What is said under what is dragged, if anything is: the words of the
    /// target's `.drop_words`, and after them the key that would have the
    /// drop do another thing, as "Move to Receipts" and "Ctrl to copy".
    #[must_use]
    pub fn drag_caption(&mut self) -> Option<(String, Option<String>)> {
        let caption = self.engine().host.shown().tree().drag_caption()?;
        let read = |words: &String| super::found::as_read(words);
        Some((read(&caption.does), caption.hint.as_ref().map(read)))
    }

    /// How full the ring at the pointer is, from 0 to 1, while the drag
    /// rests on something that is about to open.
    #[cfg(test)]
    pub(crate) fn drag_ring(&mut self) -> Option<f64> {
        self.engine().host.shown().tree().drag_ring()
    }

    /// The middle of what has the keyboard's focus, a part of a row that
    /// the reader hears as one thing too.
    #[cfg(test)]
    pub(crate) fn middle_of_focus(&self) -> Option<(f64, f64)> {
        let place = self.engine().host.shown().tree().focused_place()?;
        Some((place.center().x, place.center().y))
    }

    /// Where the drag's preview is and its size, if one shows, in the
    /// window's points, as the reader's places are.
    #[cfg(test)]
    pub(crate) fn drag_preview(&mut self) -> Option<crate::layout::Rect> {
        let text_size = self.text_size();
        Some(in_points(self.engine().host.shown().tree().drag_preview()?, text_size))
    }

    /// The drop highlight, if one shows, in the window's points.
    #[cfg(test)]
    pub(crate) fn drop_highlight(&mut self) -> Option<crate::layout::Rect> {
        let text_size = self.text_size();
        Some(in_points(self.engine().host.shown().tree().drop_highlight()?, text_size))
    }

    /// The pointer's shape: the one of what a drop does while the window
    /// server carries a drag, and else what the window last asked for.
    #[cfg(test)]
    pub(crate) fn pointer_shape(&mut self) -> Option<dukui_platform::CursorShape> {
        use dukui_platform::{CursorShape, DropEffect};
        let engine = self.engine();
        let platform = engine.host.platform();
        if platform.dragging().is_some() {
            return Some(match platform.drop_effect() {
                Some(DropEffect::Copy) => CursorShape::Copy,
                Some(DropEffect::Move) => CursorShape::Move,
                Some(DropEffect::Link) => CursorShape::Link,
                None => CursorShape::NotAllowed,
            });
        }
        engine.host.platform().cursor(engine.window())
    }

    /// The person holds `modifiers` and no other, with the pointer still:
    /// the driven window hears a key of theirs go down.
    #[cfg(test)]
    pub(crate) fn hold_modifiers(&mut self, modifiers: Modifiers) {
        use dukui_platform::{Event, Key, KeyEvent, Named};
        let shift = modifiers.contains(Modifiers::SHIFT);
        let (key, code) = if shift { (Named::Shift, 42) } else { (Named::Control, 29) };
        let time = self.input_time();
        let engine = self.engine_mut();
        let key = KeyEvent {
            window: engine.window(),
            key: Key::Named(key),
            code,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers: modifiers.platform(),
            time,
        };
        engine.host.platform_mut().push(Event::Key(key));
        self.settle();
    }

    /// What names each element that drags with no keyboard twin.
    #[cfg(test)]
    pub(crate) fn drags_without_twin(&mut self) -> Vec<String> {
        self.start();
        let found = self.engine_mut().host.drags_without_twin();
        found.into_iter().map(|(_, name)| name).collect()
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
