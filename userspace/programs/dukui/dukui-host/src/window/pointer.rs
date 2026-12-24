// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer of the developer's own system, told as Dukovo's window
//! server tells of one: its buttons, its wheel and its fingers.
//!
//! On Dukovo a press holds the pointer: the window hears of it until the
//! last button is up, wherever it goes. Here the system may say at once
//! that the pointer left, and that is told when the buttons are up. That it
//! left with a button down is told where the button's release will not come.

use dukui_platform::{Button, CursorShape, PointerKind, ScrollPhase};
use winit::event::{MouseButton, MouseScrollDelta, TouchPhase};
use winit::window::CursorIcon;

use super::System;
use crate::desk::{Cursor, Side};

/// The kernel's number of a mouse's first button, and of the first beside
/// the usual three (`BTN_LEFT`, `BTN_SIDE`).
const FIRST: u32 = 0x110;
const SIDE: u32 = 0x113;

/// What X11 calls the first button beside the usual three and the wheel.
const X11_SIDE: u32 = 8;

/// How many buttons are down at once at most: more than any mouse has.
const HELD_MOST: usize = 32;

/// How far one event scrolls at most, in lines or in points: far more than
/// a hand does, and a number everything after it can reckon with.
const SCROLL_MOST: f64 = 100_000.0;

/// The pointer over the window.
#[derive(Debug, Default)]
pub(super) struct Pointer {
    /// Where it is, in pixels from the window's corner.
    pub at: (f64, f64),
    /// The app was told that it is over the window.
    inside: bool,
    /// It left while a button was down.
    leaving: bool,
    /// The buttons that are down, and what each was told as.
    held: Vec<(MouseButton, Button)>,
    /// Fingers scroll on a touchpad.
    fingers: bool,
}

impl Pointer {
    /// It moved to `at`. The first place it is at is where it entered. X11
    /// says where it is again with each press, though it did not move.
    pub fn moved(&mut self, at: (f64, f64)) -> Option<PointerKind> {
        let moved = std::mem::replace(&mut self.at, at) != at;
        if std::mem::replace(&mut self.inside, true) {
            moved.then_some(PointerKind::Move)
        } else {
            Some(PointerKind::Enter)
        }
    }

    /// It came back over the window.
    pub fn entered(&mut self) {
        self.leaving = false;
    }

    /// It left the window.
    pub fn left(&mut self) -> Vec<PointerKind> {
        if !self.held.is_empty() {
            self.leaving = true;
            return Vec::new();
        }
        self.leaving = false;
        let mut told = self.lifted();
        if std::mem::take(&mut self.inside) {
            told.push(PointerKind::Leave);
        }
        told
    }

    /// The window lost the keyboard. A window of Windows' lost the pointer
    /// with it, and hears of no release outside; elsewhere a press goes on.
    pub fn taken_away(&mut self, system: System) -> Vec<PointerKind> {
        if system != System::Windows || self.held.is_empty() {
            return Vec::new();
        }
        self.held.clear();
        self.left()
    }

    /// A button went down or up. `second` makes a press of the first one
    /// that of the second.
    pub fn button(&mut self, button: MouseButton, pressed: bool, second: bool) -> Vec<PointerKind> {
        let was = self.held.iter().position(|(held, _)| *held == button);
        // A press of a button that is down follows a release that was lost.
        let mut told: Vec<PointerKind> = was
            .map(|at| self.held.swap_remove(at))
            .map(|(_, button)| let_go(button))
            .into_iter()
            .collect();
        if pressed && self.held.len() < HELD_MOST {
            if !std::mem::replace(&mut self.inside, true) {
                told.push(PointerKind::Enter);
            }
            let button_told = match told_as(button, System::HERE) {
                Button::Primary if second => Button::Secondary,
                other => other,
            };
            self.held.push((button, button_told));
            told.push(PointerKind::Button { button: button_told, pressed: true });
        } else if self.held.is_empty() && self.leaving {
            told.append(&mut self.left());
        }
        told
    }

    /// Something scrolled, over a picture of `zoom` pixels to a point.
    ///
    /// winit says which way what is in the window goes, and Dukovo which way
    /// the person goes in it. A wheel turns by lines. Fingers begin, move and
    /// lift; what moves by pixels and says nothing of that is lifted each
    /// time, so that nothing coasts on.
    pub fn wheel(
        &mut self,
        delta: MouseScrollDelta,
        phase: TouchPhase,
        zoom: f64,
    ) -> Vec<PointerKind> {
        let (x, y, precise) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x), f64::from(y), false),
            MouseScrollDelta::PixelDelta(pixels) => (pixels.x / zoom, pixels.y / zoom, true),
        };
        let side = |length: f64| {
            if length.is_finite() { -length.clamp(-SCROLL_MOST, SCROLL_MOST) + 0.0 } else { 0.0 }
        };
        let scroll = |phase| PointerKind::Scroll { x: side(x), y: side(y), precise, phase };
        if !precise {
            return vec![scroll(ScrollPhase::Update)];
        }
        match phase {
            TouchPhase::Started if !self.fingers => {
                self.fingers = true;
                vec![scroll(ScrollPhase::Begin)]
            }
            TouchPhase::Started | TouchPhase::Moved if self.fingers => {
                vec![scroll(ScrollPhase::Update)]
            }
            TouchPhase::Started | TouchPhase::Moved => vec![scroll(ScrollPhase::Update), LIFTED],
            TouchPhase::Ended | TouchPhase::Cancelled if self.fingers => {
                self.fingers = false;
                vec![scroll(ScrollPhase::End)]
            }
            TouchPhase::Ended | TouchPhase::Cancelled => Vec::new(),
        }
    }

    /// The fingers' scroll ends where they are no longer heard of.
    fn lifted(&mut self) -> Vec<PointerKind> {
        std::mem::take(&mut self.fingers).then_some(LIFTED).into_iter().collect()
    }
}

/// The fingers lifted, and moved nothing.
const LIFTED: PointerKind =
    PointerKind::Scroll { x: 0.0, y: 0.0, precise: true, phase: ScrollPhase::End };

fn let_go(button: Button) -> PointerKind {
    PointerKind::Button { button, pressed: false }
}

/// Dukovo's name of a button of `system`.
fn told_as(button: MouseButton, system: System) -> Button {
    match button {
        MouseButton::Left => Button::Primary,
        MouseButton::Right => Button::Secondary,
        MouseButton::Middle => Button::Middle,
        MouseButton::Back => Button::Back,
        MouseButton::Forward => Button::Forward,
        // Wayland has the kernel's number, X11 its own, and macOS and
        // Windows count from the first button.
        MouseButton::Other(number) => Button::Other(match u32::from(number) {
            kernel @ FIRST.. => kernel,
            x11 @ X11_SIDE.. if system == System::Linux => SIDE + (x11 - X11_SIDE),
            counted => FIRST + counted,
        }),
    }
}

/// What the system shows for `cursor`; none for a hidden one.
pub(super) fn icon_of(cursor: Cursor) -> Option<CursorIcon> {
    Some(match cursor {
        Cursor::Side(Side::Across) => CursorIcon::EwResize,
        Cursor::Side(Side::Down) => CursorIcon::NsResize,
        Cursor::Side(Side::Falling) => CursorIcon::NwseResize,
        Cursor::Side(Side::Rising) => CursorIcon::NeswResize,
        Cursor::Shape(shape) => match shape {
            CursorShape::Default => CursorIcon::Default,
            CursorShape::Pointer => CursorIcon::Pointer,
            CursorShape::Text => CursorIcon::Text,
            CursorShape::Progress => CursorIcon::Progress,
            CursorShape::Wait => CursorIcon::Wait,
            CursorShape::NotAllowed => CursorIcon::NotAllowed,
            CursorShape::Grab => CursorIcon::Grab,
            CursorShape::Grabbing => CursorIcon::Grabbing,
            CursorShape::Copy => CursorIcon::Copy,
            CursorShape::Move => CursorIcon::Move,
            CursorShape::Link => CursorIcon::Alias,
            CursorShape::ColumnResize => CursorIcon::ColResize,
            CursorShape::RowResize => CursorIcon::RowResize,
            CursorShape::Crosshair => CursorIcon::Crosshair,
            CursorShape::Hidden => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use winit::dpi::PhysicalPosition;

    use super::*;

    const LEFT: MouseButton = MouseButton::Left;

    fn press(button: Button) -> PointerKind {
        PointerKind::Button { button, pressed: true }
    }

    fn over() -> Pointer {
        let mut pointer = Pointer::default();
        assert_eq!(pointer.moved((5.0, 6.0)), Some(PointerKind::Enter));
        pointer
    }

    #[test]
    fn the_first_place_is_an_entry_and_the_next_a_move() {
        let mut pointer = over();
        assert_eq!(pointer.moved((5.0, 6.0)), None, "it is where it was");
        assert_eq!(pointer.moved((7.0, 6.0)), Some(PointerKind::Move));
        assert_eq!(pointer.at, (7.0, 6.0));
        assert_eq!(pointer.left(), [PointerKind::Leave]);
        assert_eq!(pointer.left(), []);
        assert_eq!(pointer.moved((1.0, 1.0)), Some(PointerKind::Enter));
    }

    #[test]
    fn a_pointer_that_a_press_holds_leaves_once_the_last_button_is_up() {
        let mut pointer = over();
        assert_eq!(pointer.button(LEFT, true, false), [press(Button::Primary)]);
        assert_eq!(pointer.left(), []);
        assert_eq!(pointer.moved((-50.0, 6.0)), Some(PointerKind::Move));
        let told = pointer.button(LEFT, false, false);
        assert_eq!(told, [let_go(Button::Primary), PointerKind::Leave]);

        // It came back before the button was up.
        let mut pointer = over();
        pointer.button(LEFT, true, false);
        pointer.left();
        pointer.entered();
        assert_eq!(pointer.button(LEFT, false, false), [let_go(Button::Primary)]);
    }

    #[test]
    fn a_press_ends_with_the_keyboard_where_its_release_would_be_lost() {
        let mut pointer = over();
        assert_eq!(pointer.taken_away(System::Windows), [], "nothing is held");
        pointer.button(LEFT, true, false);
        assert_eq!(pointer.taken_away(System::Linux), [], "its release comes");
        assert_eq!(pointer.taken_away(System::Windows), [PointerKind::Leave]);
        assert_eq!(pointer.button(LEFT, false, false), []);
        assert_eq!(pointer.moved((9.0, 9.0)), Some(PointerKind::Enter));
        assert_eq!(pointer.button(LEFT, true, false), [press(Button::Primary)]);
    }

    #[test]
    fn a_button_whose_release_was_lost_is_let_go() {
        let mut pointer = over();
        pointer.button(LEFT, true, false);
        let told = pointer.button(LEFT, true, false);
        assert_eq!(told, [let_go(Button::Primary), press(Button::Primary)]);
        assert_eq!(pointer.button(LEFT, false, false), [let_go(Button::Primary)]);
        assert_eq!(pointer.button(LEFT, false, false), [], "it is up already");
    }

    #[test]
    fn no_more_buttons_are_down_than_a_mouse_has() {
        let mut pointer = over();
        let most = u16::try_from(HELD_MOST).unwrap();
        let mut press = |number| pointer.button(MouseButton::Other(0x110 + number), true, false);
        assert!((0..most).all(|number| press(number).len() == 1));
        assert_eq!(press(most), []);
    }

    #[test]
    fn a_mac_s_control_click_is_the_second_button_s_until_it_is_up() {
        let mut pointer = over();
        assert_eq!(pointer.button(LEFT, true, true), [press(Button::Secondary)]);
        assert_eq!(pointer.button(LEFT, false, false), [let_go(Button::Secondary)]);
        let right = pointer.button(MouseButton::Right, true, true);
        assert_eq!(right, [press(Button::Secondary)]);
    }

    #[test]
    fn a_button_with_no_name_has_the_kernel_s_number_on_each_system() {
        let told = |number, system| told_as(MouseButton::Other(number), system);
        assert_eq!(told(0x115, System::Linux), Button::Other(0x115), "Wayland");
        assert_eq!(told(10, System::Linux), Button::Other(0x115), "X11");
        assert_eq!(told(5, System::Mac), Button::Other(0x115));
        assert_eq!(told(10, System::Mac), Button::Other(0x11a), "a mouse with many");
    }

    fn fingers(x: f64, y: f64, phase: ScrollPhase) -> PointerKind {
        PointerKind::Scroll { x, y, precise: true, phase }
    }

    #[test]
    fn a_wheel_turns_by_lines_the_way_the_person_goes() {
        let mut pointer = over();
        let told = pointer.wheel(MouseScrollDelta::LineDelta(1.0, -1.5), TouchPhase::Moved, 2.0);
        let expected =
            PointerKind::Scroll { x: -1.0, y: 1.5, precise: false, phase: ScrollPhase::Update };
        assert_eq!(told, [expected]);
    }

    #[test]
    fn fingers_begin_move_and_lift_in_points() {
        let mut pointer = over();
        let mut scroll = |x, y, phase| {
            pointer.wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(x, y)), phase, 2.0)
        };
        let begin = scroll(0.0, -4.0, TouchPhase::Started);
        assert_eq!(begin, [fingers(0.0, 2.0, ScrollPhase::Begin)]);
        let update = scroll(6.0, 0.0, TouchPhase::Moved);
        assert_eq!(update, [fingers(-3.0, 0.0, ScrollPhase::Update)]);
        assert_eq!(scroll(0.0, 0.0, TouchPhase::Ended), [LIFTED]);
        assert_eq!(scroll(0.0, 0.0, TouchPhase::Ended), []);
        // No fingers are there to lift.
        let alone = scroll(0.0, -4.0, TouchPhase::Moved);
        assert_eq!(alone, [fingers(0.0, 2.0, ScrollPhase::Update), LIFTED]);
        let absurd = scroll(f64::NAN, f64::MIN, TouchPhase::Started);
        assert_eq!(absurd, [fingers(0.0, SCROLL_MOST, ScrollPhase::Begin)]);
    }

    #[test]
    fn a_pointer_that_leaves_lifts_the_fingers() {
        let mut pointer = over();
        let delta = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 1.0));
        pointer.wheel(delta, TouchPhase::Started, 1.0);
        assert_eq!(pointer.left(), [LIFTED, PointerKind::Leave]);
    }

    #[test]
    fn an_edge_has_a_cursor_that_points_both_ways_and_a_hidden_one_has_none() {
        assert_eq!(icon_of(Cursor::Side(Side::Falling)), Some(CursorIcon::NwseResize));
        assert_eq!(icon_of(Cursor::Shape(CursorShape::Text)), Some(CursorIcon::Text));
        assert_eq!(icon_of(Cursor::Shape(CursorShape::Hidden)), None);
    }
}
