// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys that a panel takes before the field in it does: the Super
//! menu's search field always has the keyboard, and the arrows, Enter, Tab
//! and Escape go through the menu all the same.

use dukui::access::Node;
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, Key, KeyCode, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement};

/// A key with what is held down with it. A key pressed with anything else
/// held is another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    /// The key; a letter's is that of its place on the US layout.
    pub code: KeyCode,
    /// Ctrl is held.
    pub control: bool,
    /// Shift is held.
    pub shift: bool,
}

/// The places of the letters on the US layout, from A to Z.
const LETTERS: [KeyCode; 26] = {
    use KeyCode::*;
    [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ]
};

/// The letter that a shortcut calls `key` by, in lower case: the one it
/// types on the person's layout, or, where it types no Latin letter there,
/// the one of its place on the US layout.
pub fn letter(key: &KeyEvent) -> Option<char> {
    let typed = match key.key() {
        Key::Character(typed) if typed.is_ascii() => typed.chars().next(),
        _ => key.latin(),
    };
    typed.filter(char::is_ascii_alphabetic).map(|typed| typed.to_ascii_lowercase())
}

impl Stroke {
    /// The stroke that `key` is, if nothing but Ctrl and Shift is held.
    fn of(key: &KeyEvent) -> Option<Stroke> {
        let held = key.modifiers();
        let code = match (letter(key), key.code()) {
            // A letter is looked up in the table by its US place.
            (Some(letter), _) => LETTERS[usize::from(letter as u8 - b'a')],
            (None, KeyCode::NumpadEnter) => KeyCode::Enter,
            (None, code) => code,
        };
        let plain = !held.alt && !held.logo && !held.alt_graph;
        plain.then_some(Stroke { code, control: held.control, shift: held.shift })
    }

    /// The stroke with the arrow to the other side, where what lies ahead
    /// is at the left.
    fn mirrored(self) -> Stroke {
        let code = match self.code {
            KeyCode::ArrowLeft => KeyCode::ArrowRight,
            KeyCode::ArrowRight => KeyCode::ArrowLeft,
            code => code,
        };
        Stroke { code, ..self }
    }
}

/// `child`, in which the key strokes of `table` send their commands,
/// whatever in it has the keyboard's focus. The arrows are those of a
/// language that is read from left to right.
pub fn strokes<V: Commands>(table: Vec<(Stroke, V)>, child: impl IntoElement<V>) -> Element<V> {
    <Taking<V> as Widget<V>>::element_with(table, [child.into_element()])
}

/// The widget half.
struct Taking<C>(Vec<(Stroke, C)>);

impl<C: Commands> Taking<C> {
    fn command(&self, stroke: Stroke) -> Option<&C> {
        self.0.iter().find(|(of, _)| *of == stroke).map(|(_, command)| command)
    }
}

impl<C: Commands> Widget<C> for Taking<C> {
    type Element = Vec<(Stroke, C)>;

    fn build(element: &Self::Element, _cx: &mut BuildCx<'_>) -> Self {
        Taking(element.clone())
    }

    fn update(&mut self, element: &Self::Element, _cx: &mut UpdateCx<'_>) {
        if self.0 != *element {
            self.0.clone_from(element);
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
    }

    fn wants_first(&self, key: &KeyEvent) -> bool {
        // A table with one of the arrows to the sides has both.
        Stroke::of(key).is_some_and(|stroke| self.command(stroke).is_some())
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        let Some(stroke) = Stroke::of(key) else { return Handled::No };
        let stroke = match cx.direction() {
            Direction::LeftToRight => stroke,
            Direction::RightToLeft => stroke.mirrored(),
        };
        let Some(command) = self.command(stroke).cloned() else { return Handled::No };
        // Its release is the panel's too, or the field would hear of a key
        // that it never saw go down.
        if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) {
            cx.send(command);
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirrored_stroke_swaps_the_arrows_to_the_sides_and_keeps_the_rest() {
        let held = |code| Stroke { code, control: true, shift: false };
        for (code, other) in [
            (KeyCode::ArrowLeft, KeyCode::ArrowRight),
            (KeyCode::ArrowRight, KeyCode::ArrowLeft),
            (KeyCode::ArrowUp, KeyCode::ArrowUp),
            (KeyCode::Home, KeyCode::Home),
        ] {
            assert_eq!(held(code).mirrored(), held(other), "{code:?}");
        }
    }
}
