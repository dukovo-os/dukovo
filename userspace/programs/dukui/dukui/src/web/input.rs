// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does in a page's view, in the engine's words.
//!
//! The page has each key before the window does, but for those that close it.
//! A key that it has no use for comes back by its number, and the window does
//! with it what it does elsewhere ([`Hands::unused`]).

use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

use dukui_platform::KeyEvent as PlatformKey;
use window_protocols::web::messages::Ask;
use window_protocols::web::{Field, Phase, STRING_MOST, ScrollSource, modifiers};

use super::link::Link;
use crate::controls::CursorShape;
use crate::layout::{Point, Rect, Size};

use crate::widget::clicks::Clicks;
use crate::widget::{
    Composition, Content, Key, KeyCode, KeyEvent, KeyPhase, Modifiers, Named, PointerButton,
    PointerEvent, PointerId, PointerKind, PointerPhase, ScrollDelta, ScrollPhase, SubmitLabel,
    TextInputState,
};

/// The most keys that the page has not answered for.
const MOST_KEYS: usize = 32;

/// The fingers that a page can tell apart.
const FINGERS: usize = 16;

/// The key that pastes by itself (`XF86XK_Paste` of XF86keysym.h).
const PASTE: u32 = 0x1008_ff6d;

/// What the person's hands are doing in a view.
#[derive(Default)]
pub(super) struct Hands {
    clicks: Clicks,
    count: u32,
    /// The buttons that the page was told went down.
    pressed: Vec<u32>,
    fingers: [Option<PointerId>; FINGERS],
    /// How many keys the page was sent.
    keys: u32,
    /// The last keys that went down, with their numbers.
    sent: VecDeque<(u32, PlatformKey)>,
}

impl Hands {
    pub(super) fn pointer(&mut self, pointer: &PointerEvent, link: &Link) {
        if pointer.kind() == PointerKind::Touch {
            return self.touch(pointer, link);
        }
        let time = short(pointer.time() / 1000);
        let at = pointer.position();
        let is_here = Ask::Pointer { time, x: at.x, y: at.y, modifiers: held(pointer.modifiers()) };
        match (pointer.phase(), pointer.button()) {
            (PointerPhase::Enter | PointerPhase::Move, _) => link.ask(is_here),
            (PointerPhase::Down, Some(button)) => {
                let button = code_of(button);
                self.count = u32::from(self.clicks.press(at, pointer.time()));
                self.pressed.push(button);
                link.ask(is_here);
                link.ask(Ask::Button { time, button, pressed: true, clicks: self.count });
            }
            (PointerPhase::Up, Some(button)) => {
                link.ask(is_here);
                self.release(code_of(button), time, link);
            }
            (PointerPhase::Leave, _) => link.ask(Ask::PointerLeft { time }),
            (PointerPhase::Cancel, _) => {
                link.ask(Ask::PointerLeft { time });
                for button in self.pressed.clone() {
                    self.release(button, time, link);
                }
            }
            _ => {}
        }
    }

    fn release(&mut self, button: u32, time: u32, link: &Link) {
        if let Some(at) = self.pressed.iter().position(|pressed| *pressed == button) {
            self.pressed.swap_remove(at);
            link.ask(Ask::Button { time, button, pressed: false, clicks: self.count.max(1) });
        }
    }

    /// The page is not told that the buttons that are down come up.
    pub(super) fn forget_buttons(&mut self) {
        self.pressed.clear();
    }

    fn touch(&mut self, pointer: &PointerEvent, link: &Link) {
        let known = self.fingers.iter().position(|finger| *finger == Some(pointer.pointer()));
        let (finger, phase) = match (pointer.phase(), known) {
            (PointerPhase::Down, None) => {
                let Some(free) = self.fingers.iter().position(Option::is_none) else { return };
                self.fingers[free] = Some(pointer.pointer());
                (free, Phase::Began)
            }
            (PointerPhase::Move, Some(finger)) => (finger, Phase::Moved),
            (PointerPhase::Up, Some(finger)) => (finger, Phase::Ended),
            (PointerPhase::Cancel | PointerPhase::Leave, Some(finger)) => (finger, Phase::Canceled),
            _ => return,
        };
        if matches!(phase, Phase::Ended | Phase::Canceled) {
            self.fingers[finger] = None;
        }
        let at = pointer.position();
        let (time, finger) = (short(pointer.time() / 1000), short(finger as u64));
        link.ask(Ask::Touch { time, finger, phase, x: at.x, y: at.y });
    }

    pub(super) fn key(&mut self, key: &KeyEvent, link: &Link) {
        self.keys = self.keys.wrapping_add(1);
        let mut state = held(key.modifiers());
        if key.phase() == KeyPhase::Repeat {
            state |= modifiers::REPEAT;
        }
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        let sent = key.to_platform();
        link.ask(Ask::Key {
            number: self.keys,
            time: millis(key.time()),
            key: sent.code,
            symbol: symbol_of(&sent),
            text: sent.text.clone().unwrap_or_default(),
            pressed,
            modifiers: state,
        });
        if pressed {
            if self.sent.len() == MOST_KEYS {
                self.sent.pop_front();
            }
            self.sent.push_back((self.keys, sent));
        }
    }

    /// The key with this number, which the page had no use for. Those before
    /// it had one.
    pub(super) fn unused(&mut self, number: u32) -> Option<PlatformKey> {
        let at = self.sent.iter().position(|(sent, _)| *sent == number)?;
        self.sent.drain(..=at).next_back().map(|(_, key)| key)
    }
}

/// Scrolls the page. The engine lets it run on by itself, so the window's own
/// run is left out.
pub(super) fn scroll(scroll: &ScrollDelta, link: &Link) {
    let phase = match scroll.phase() {
        ScrollPhase::Begin => Phase::Began,
        ScrollPhase::Update => Phase::Moved,
        ScrollPhase::End => Phase::Ended,
        ScrollPhase::Momentum => return,
    };
    let time = millis(scroll.time());
    let (at, by) = (scroll.position(), scroll.delta());
    link.ask(Ask::Pointer { time, x: at.x, y: at.y, modifiers: held(scroll.modifiers()) });
    let source = if scroll.precise() { ScrollSource::Finger } else { ScrollSource::Wheel };
    link.ask(Ask::Scroll { time, x: by.x, y: by.y, source, phase });
}

/// Whether `key` is the window's also while the page has the keyboard: the
/// person closes a window whose page hangs.
pub(super) fn is_the_window_s(key: &PlatformKey) -> bool {
    let held = key.modifiers;
    let plain = held.control && !held.alt && !held.logo;
    plain && letter(key).is_some_and(|letter| matches!(letter, 'w' | 'q'))
}

/// Whether the person pastes with `key`.
pub(super) fn pastes(key: &KeyEvent) -> bool {
    let (key, held) = (key.to_platform(), key.modifiers());
    if !key.pressed || held.alt || held.logo {
        return false;
    }
    match key.key {
        Key::Other(PASTE) => true,
        Key::Named(Named::Insert) => held.shift && !held.control,
        _ => held.control && letter(&key) == Some('v'),
    }
}

/// The Latin letter of `key`, wherever the person's layout has it.
fn letter(key: &PlatformKey) -> Option<char> {
    let own = match &key.key {
        Key::Character(typed) => typed.chars().next().filter(char::is_ascii_alphabetic),
        _ => None,
    };
    own.or(key.latin).map(|letter| letter.to_ascii_lowercase())
}

/// The modifiers `state` in the protocol's bits.
pub(super) fn held(state: Modifiers) -> u32 {
    let bits = [
        (state.shift, modifiers::SHIFT),
        (state.control, modifiers::CONTROL),
        (state.alt, modifiers::ALT),
        (state.logo, modifiers::SUPER),
        (state.alt_graph, modifiers::ALT_GRAPH),
        (state.caps_lock, modifiers::CAPS_LOCK),
        (state.num_lock, modifiers::NUM_LOCK),
    ];
    bits.into_iter().filter(|(is_held, _)| *is_held).fold(0, |all, (_, bit)| all | bit)
}

/// A button by the kernel's code (`linux/input-event-codes.h`).
fn code_of(button: PointerButton) -> u32 {
    match button {
        PointerButton::Primary => 0x110,
        PointerButton::Secondary | PointerButton::Barrel(1) => 0x111,
        PointerButton::Middle | PointerButton::Barrel(_) => 0x112,
        PointerButton::Back => 0x113,
        PointerButton::Forward => 0x114,
        PointerButton::Other(code) => code,
    }
}

/// The keysym of what `key` means, as keysymdef.h numbers them. Of two keys
/// that mean the same the code tells which it was.
fn symbol_of(key: &PlatformKey) -> u32 {
    let is_right = |code: KeyCode| u32::from(KeyCode::from_evdev(key.code) == code);
    match &key.key {
        Key::Other(symbol) => *symbol,
        // Latin 1 is numbered as it is, and the rest of Unicode after a mark.
        Key::Character(typed) => typed.chars().next().map_or(0, |letter| match u32::from(letter) {
            latin @ (0x20..=0x7e | 0xa0..=0xff) => latin,
            other => 0x0100_0000 | other,
        }),
        Key::Named(named) => match named {
            Named::Enter => 0xff0d,
            Named::Tab => 0xff09,
            Named::Space => 0x20,
            Named::Backspace => 0xff08,
            Named::Delete => 0xffff,
            Named::Escape => 0xff1b,
            Named::Home => 0xff50,
            Named::Left => 0xff51,
            Named::Up => 0xff52,
            Named::Right => 0xff53,
            Named::Down => 0xff54,
            Named::PageUp => 0xff55,
            Named::PageDown => 0xff56,
            Named::End => 0xff57,
            Named::PrintScreen => 0xff61,
            Named::Insert => 0xff63,
            Named::ContextMenu => 0xff67,
            Named::Pause => 0xff13,
            Named::NumLock => 0xff7f,
            Named::F(number) => 0xffbd + u32::from(*number),
            Named::Shift => 0xffe1 + is_right(KeyCode::ShiftRight),
            Named::Control => 0xffe3 + is_right(KeyCode::ControlRight),
            Named::CapsLock => 0xffe5,
            Named::Alt => 0xffe9 + is_right(KeyCode::AltRight),
            Named::Super => 0xffeb + is_right(KeyCode::MetaRight),
            Named::AltGraph => 0xfe03,
        },
    }
}

/// The pointer's shape that the page names by its number in
/// `wp_cursor_shape_device_v1`, or the nearest that DukUI has.
pub(super) fn cursor_of(shape: u32) -> CursorShape {
    match shape {
        0 => CursorShape::Hidden,
        4 => CursorShape::Pointer,
        5 => CursorShape::Progress,
        6 => CursorShape::Wait,
        7 | 8 => CursorShape::Crosshair,
        9 | 10 => CursorShape::Text,
        11 => CursorShape::Link,
        12 => CursorShape::Copy,
        13 | 32 | 36 => CursorShape::Move,
        14 | 15 => CursorShape::NotAllowed,
        16 => CursorShape::Grab,
        17 => CursorShape::Grabbing,
        18 | 25 | 26 | 30 => CursorShape::ColumnResize,
        19 | 22 | 27 | 31 => CursorShape::RowResize,
        _ => CursorShape::Default,
    }
}

/// What the person types into in the page.
#[derive(Clone, Default)]
pub(super) struct Typing {
    field: Option<Field>,
    caret: Rect,
    /// The text around the cursor, and in it the selection.
    text: String,
    cursor: Range<usize>,
    composing: bool,
}

impl Typing {
    pub(super) fn field(&mut self, field: Field, at: (i32, i32), size: (i32, i32)) {
        let next = (field != Field::None).then_some(field);
        if self.field != next {
            *self = Typing::default();
        }
        self.field = next;
        let corner = Point::new(at.0.into(), at.1.into());
        self.caret = Rect::new(corner, Size::new(size.0.max(0).into(), size.1.max(0).into()));
    }

    pub(super) fn text(&mut self, text: String, cursor: u32, anchor: u32) {
        let place = |bytes: u32| {
            let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
            text.floor_char_boundary(bytes.min(text.len()))
        };
        self.cursor = place(anchor)..place(cursor);
        self.text = text;
    }

    pub(super) fn state(&self) -> Option<TextInputState> {
        let content = match self.field? {
            Field::None | Field::Text | Field::Lines => Content::Text,
            Field::Password => Content::Password,
            // The keys of a telephone's are those that a number needs.
            Field::Number | Field::Telephone => Content::Phone,
            Field::Address => Content::Url,
            Field::Email => Content::Email,
            Field::Search => Content::Search,
        };
        Some(TextInputState {
            surrounding: self.text.clone(),
            cursor: self.cursor.clone(),
            content,
            capitalize: content.capitalize(),
            autocorrect: content.autocorrect(),
            submit: SubmitLabel::Return,
            multiline: self.field == Some(Field::Lines),
            composing: self.composing,
            caret: self.caret,
        })
    }

    pub(super) fn compose(&mut self, composition: &Composition, link: &Link) {
        self.composing = !composition.text.is_empty();
        let end = composition.text.len();
        let at = composition.cursor.clone().unwrap_or(end..end);
        // What is composed is a word or a sentence.
        if end <= STRING_MOST {
            let (begin, end) = (short(at.start as u64), short(at.end as u64));
            link.ask(Ask::Compose { text: composition.text.clone(), begin, end });
        }
    }

    pub(super) fn commit(&mut self, text: &str, link: &Link) {
        self.composing = false;
        let mut rest = text;
        while !rest.is_empty() {
            let (part, after) = rest.split_at(rest.floor_char_boundary(STRING_MOST));
            link.ask(Ask::Type { before: 0, after: 0, text: part.to_owned() });
            rest = after;
        }
    }

    /// Deletes so many letters before and after the selection.
    pub(super) fn delete(&self, before: usize, after: usize, link: &Link) {
        let start = self.cursor.start.min(self.cursor.end);
        let end = self.cursor.start.max(self.cursor.end);
        let bytes = |letter: char| letter.len_utf8() as u64;
        let before = self.text[..start].chars().rev().take(before).map(bytes).sum();
        let after = self.text[end..].chars().take(after).map(bytes).sum();
        link.ask(Ask::Type { before: short(before), after: short(after), text: String::new() });
    }
}

fn millis(time: Duration) -> u32 {
    short(u64::try_from(time.as_millis()).unwrap_or(u64::MAX))
}

/// The low half of `number`: a time wraps around, as the window server's do,
/// and everything else is small.
#[expect(clippy::cast_possible_truncation, reason = "cut on purpose")]
fn short(number: u64) -> u32 {
    number as u32
}

#[cfg(test)]
mod tests {
    use dukui_platform::WindowId;

    use super::*;
    use crate::web::link::written;
    use crate::widget::KeySet;

    const HELD: Modifiers = Modifiers {
        shift: false,
        control: true,
        alt: false,
        logo: false,
        alt_graph: false,
        caps_lock: false,
        num_lock: false,
    };

    fn key(means: Key, modifiers: Modifiers) -> PlatformKey {
        PlatformKey {
            window: WindowId(1),
            key: means,
            code: 0,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers,
            time: Duration::ZERO,
        }
    }

    fn letter_key(letter: &str, latin: Option<char>, modifiers: Modifiers) -> PlatformKey {
        PlatformKey { latin, ..key(Key::Character(letter.into()), modifiers) }
    }

    fn event(key: &PlatformKey) -> KeyEvent {
        KeyEvent::new(key, KeySet::default())
    }

    fn mouse(phase: PointerPhase, at: u64) -> PointerEvent {
        PointerEvent::builder(
            PointerKind::Mouse,
            phase,
            Point::new(4.0, 5.0),
            Duration::from_millis(at),
        )
    }

    /// What the page is told of presses and releases.
    fn buttons(asked: Vec<Ask>) -> Vec<(u32, bool, u32)> {
        let button = |ask| match ask {
            Ask::Button { button, pressed, clicks, .. } => Some((button, pressed, clicks)),
            _ => None,
        };
        asked.into_iter().filter_map(button).collect()
    }

    #[test]
    fn clicks_are_counted_and_a_button_comes_up_as_often_as_it_went_down() {
        let (link, asked) = written();
        let mut hands = Hands::default();
        let left = PointerButton::Primary;
        for at in [0, 100] {
            hands.pointer(&mouse(PointerPhase::Down, at).of_button(left, &[left]), &link);
            hands.pointer(&mouse(PointerPhase::Up, at + 50).of_button(left, &[]), &link);
        }
        // This one went down before the page had the pointer.
        let right = PointerButton::Secondary;
        hands.pointer(&mouse(PointerPhase::Up, 200).of_button(right, &[]), &link);
        let wanted = [(0x110, true, 1), (0x110, false, 1), (0x110, true, 2), (0x110, false, 2)];
        assert_eq!(buttons(asked()), wanted);
    }

    #[test]
    fn a_press_that_the_window_takes_away_comes_up_in_the_page() {
        let (link, asked) = written();
        let mut hands = Hands::default();
        let left = PointerButton::Primary;
        hands.pointer(&mouse(PointerPhase::Down, 0).of_button(left, &[left]), &link);
        hands.pointer(&mouse(PointerPhase::Cancel, 10), &link);
        assert_eq!(buttons(asked()), [(0x110, true, 1), (0x110, false, 1)]);
    }

    #[test]
    fn fingers_keep_their_numbers_until_they_go() {
        let (link, asked) = written();
        let mut hands = Hands::default();
        let mut touch = |phase, finger| {
            let at = Point::new(1.0, 1.0);
            let touch = PointerEvent::builder(PointerKind::Touch, phase, at, Duration::ZERO);
            hands.pointer(&touch.of_pointer(PointerId::contact(finger)), &link);
        };
        touch(PointerPhase::Down, 70);
        touch(PointerPhase::Down, 71);
        touch(PointerPhase::Up, 70);
        touch(PointerPhase::Move, 71);
        touch(PointerPhase::Down, 72);
        touch(PointerPhase::Move, 99);
        let fingers = asked().into_iter().filter_map(|ask| match ask {
            Ask::Touch { finger, phase, .. } => Some((finger, phase)),
            _ => None,
        });
        let wanted = [
            (0, Phase::Began),
            (1, Phase::Began),
            (0, Phase::Ended),
            (1, Phase::Moved),
            (0, Phase::Began),
        ];
        assert_eq!(fingers.collect::<Vec<_>>(), wanted);
    }

    #[test]
    fn a_key_comes_back_by_its_number_once_and_not_after_a_later_one() {
        let (link, _asked) = written();
        let mut hands = Hands::default();
        let keys = ["a", "b", "c"].map(|typed| letter_key(typed, None, HELD));
        keys.iter().for_each(|key| hands.key(&event(key), &link));
        assert_eq!(hands.unused(2).map(|key| key.key), Some(keys[1].key.clone()));
        assert_eq!(hands.unused(1), None);
        assert_eq!(hands.unused(2), None);
        assert!(hands.unused(3).is_some());
    }

    #[test]
    fn the_keys_that_paste_and_close_are_known_on_any_layout() {
        let russian = letter_key("м", Some('v'), HELD);
        assert!(pastes(&event(&russian)));
        assert!(pastes(&event(&key(Key::Other(PASTE), Modifiers::default()))));
        let shift = Modifiers { shift: true, ..Modifiers::default() };
        assert!(pastes(&event(&key(Key::Named(Named::Insert), shift))));
        assert!(!pastes(&event(&key(Key::Named(Named::Insert), Modifiers::default()))));
        let alt = Modifiers { alt: true, ..HELD };
        assert!(!pastes(&event(&letter_key("v", Some('v'), alt))));
        assert!(is_the_window_s(&letter_key("ц", Some('w'), HELD)));
        assert!(is_the_window_s(&letter_key("W", Some('w'), Modifiers { shift: true, ..HELD })));
        assert!(!is_the_window_s(&letter_key("w", Some('w'), alt)));
        assert!(!is_the_window_s(&letter_key("w", Some('w'), Modifiers::default())));
    }

    #[test]
    fn a_symbol_is_what_the_key_means_and_which_of_two_it_was() {
        let plain = Modifiers::default();
        let symbol = |key: PlatformKey| symbol_of(&key);
        assert_eq!(symbol(letter_key("ä", None, plain)), 0xe4);
        assert_eq!(symbol(letter_key("€", None, plain)), 0x0100_20ac);
        assert_eq!(symbol(key(Key::Named(Named::F(5)), plain)), 0xffc2);
        // KEY_LEFTCTRL and KEY_RIGHTCTRL of linux/input-event-codes.h.
        let control = |code| PlatformKey { code, ..key(Key::Named(Named::Control), plain) };
        assert_eq!((symbol(control(29)), symbol(control(97))), (0xffe3, 0xffe4));
    }

    #[test]
    fn letters_around_the_cursor_are_deleted_by_their_bytes() {
        let (link, asked) = written();
        let mut typing = Typing::default();
        assert!(typing.state().is_none());
        typing.field(Field::Text, (1, 2), (3, 4));
        typing.text("aä€z".to_owned(), 3, 3);
        typing.delete(2, 1, &link);
        let [Ask::Type { before: 3, after: 3, .. }] = asked()[..] else { panic!("other bytes") };
        // More than there is deletes what there is.
        typing.delete(9, 9, &link);
        let [Ask::Type { before: 3, after: 4, .. }] = asked()[..] else { panic!("other bytes") };
    }

    #[test]
    fn a_cursor_that_the_page_puts_inside_a_letter_or_past_the_end_is_moved() {
        let mut typing = Typing::default();
        typing.field(Field::Lines, (0, 0), (-1, 9));
        typing.text("a€".to_owned(), 2, 99);
        let state = typing.state().expect("a field has a state");
        assert_eq!((state.cursor.start, state.cursor.end), (4, 1));
        assert!(state.multiline && state.caret.size.width == 0.0);
        // Another field begins with nothing of the one before.
        typing.field(Field::Password, (0, 0), (1, 1));
        let state = typing.state().expect("a field has a state");
        assert_eq!((&state.surrounding[..], state.content), ("", Content::Password));
        typing.field(Field::None, (0, 0), (0, 0));
        assert!(typing.state().is_none());
    }

    #[test]
    fn a_long_text_that_is_typed_goes_in_parts_between_letters() {
        let (link, asked) = written();
        let long = "€".repeat(STRING_MOST / 3 + 2);
        Typing::default().commit(&long, &link);
        let parts = asked().into_iter().map(|ask| match ask {
            Ask::Type { text, .. } => text,
            other => panic!("{other:?}"),
        });
        let parts: Vec<String> = parts.collect();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|part| part.len() <= STRING_MOST));
        assert_eq!(parts.concat(), long);
    }
}
