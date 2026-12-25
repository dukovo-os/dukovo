// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use winit::keyboard::KeyCode;

use super::*;

/// A key of a layout: its place and what it means.
#[derive(Clone)]
struct Cap(KeyCode, Meaning);

fn letter(code: KeyCode, text: &str) -> Cap {
    Cap(code, Meaning::Character(text.into()))
}

fn named(code: KeyCode, key: NamedKey) -> Cap {
    Cap(code, Meaning::Named(key))
}

impl Cap {
    fn stroke(&self, pressed: bool, repeat: bool) -> Stroke<'_> {
        let typed = match &self.1 {
            Meaning::Character(text) => Some(text.as_str()),
            Meaning::Named(NamedKey::Space) => Some(" "),
            Meaning::Named(NamedKey::Enter) => Some("\r"),
            _ => None,
        };
        let place = PhysicalKey::Code(self.0);
        Stroke { place, meaning: &self.1, typed: typed.filter(|_| pressed), pressed, repeat }
    }
}

impl Keys {
    fn down(&mut self, cap: &Cap) -> Option<KeyEvent> {
        self.stroke(&cap.stroke(true, false))
    }

    fn again(&mut self, cap: &Cap) -> Option<KeyEvent> {
        self.stroke(&cap.stroke(true, true))
    }

    fn up(&mut self, cap: &Cap) -> Option<KeyEvent> {
        self.stroke(&cap.stroke(false, false))
    }
}

fn keys(system: System, state: ModifiersState) -> Keys {
    let mut keys = Keys::new(system);
    keys.set_modifiers(state);
    keys
}

const NONE: ModifiersState = ModifiersState::empty();

#[test]
fn a_letter_is_told_as_dukovo_tells_it() {
    let mut keys = keys(System::Linux, NONE);
    let key = letter(KeyCode::KeyA, "q");
    let told = keys.down(&key).unwrap();
    let expected = KeyEvent {
        window: WindowId(0),
        key: Key::Character("q".into()),
        code: 30,
        text: Some("q".into()),
        latin: Some('a'),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        time: Duration::ZERO,
    };
    assert_eq!(told, expected, "the key in a's place on a French layout");
    assert_eq!(keys.again(&key), Some(KeyEvent { repeat: true, ..expected.clone() }));
    assert_eq!(keys.up(&key), Some(KeyEvent { pressed: false, text: None, ..expected }));
}

#[test]
fn a_shortcut_types_nothing_and_neither_does_enter() {
    let a = letter(KeyCode::KeyA, "a");
    let text = |state, cap: &Cap| keys(System::Linux, state).down(cap).unwrap().text;
    assert_eq!(text(ModifiersState::CONTROL, &a), None);
    assert_eq!(text(ModifiersState::ALT, &a), None);
    assert_eq!(text(ModifiersState::SHIFT, &a), Some("a".into()));
    assert_eq!(text(NONE, &named(KeyCode::Enter, NamedKey::Enter)), None);
    assert_eq!(text(NONE, &named(KeyCode::Space, NamedKey::Space)), Some(" ".into()));
}

#[test]
fn a_key_is_let_go_only_if_it_was_told_and_repeats_only_while_it_is_down() {
    let mut keys = keys(System::Linux, NONE);
    let (a, shift) = (letter(KeyCode::KeyA, "a"), named(KeyCode::ShiftLeft, NamedKey::Shift));
    assert_eq!(keys.up(&a), None, "it was down before the window had the keyboard");
    assert_eq!(keys.again(&a), None);
    assert!(keys.down(&shift).is_some());
    assert_eq!(keys.again(&shift), None, "a modifier does not repeat");
    assert!(keys.up(&shift).is_some());
}

#[test]
fn a_key_that_is_down_as_the_window_loses_the_keyboard_is_forgotten() {
    let mut keys = keys(System::Linux, ModifiersState::CONTROL);
    let a = letter(KeyCode::KeyA, "a");
    keys.down(&a);
    keys.forget();
    assert_eq!(keys.modifiers(), Modifiers::default());
    assert_eq!(keys.up(&a), None, "the app lets go of its keys as it hears of the loss");
    assert!(keys.down(&a).is_some());
}

#[test]
fn a_key_that_was_down_before_the_window_had_the_keyboard_says_nothing_until_it_is_let_go() {
    let mut keys = keys(System::Linux, NONE);
    let key = letter(KeyCode::KeyA, "a");
    keys.was_down(PhysicalKey::Code(KeyCode::KeyA));
    assert_eq!(keys.down(&key), None, "X11 repeats it, and calls the first a press");
    assert_eq!((keys.again(&key), keys.up(&key)), (None, None));
    assert!(keys.down(&key).is_some());
    keys.was_down(PhysicalKey::Code(KeyCode::KeyB));
    keys.forget();
    let other = letter(KeyCode::KeyB, "b");
    assert!(keys.down(&other).is_some(), "it was let go of over another window");
}

#[test]
fn the_keys_that_closed_the_window_say_nothing_more() {
    let mut keys = keys(System::Linux, ModifiersState::ALT);
    assert!(!keys.silence(), "none is down");
    let alt = named(KeyCode::AltLeft, NamedKey::Alt);
    keys.down(&alt);
    assert!(keys.silence());
    assert_eq!((keys.again(&alt), keys.up(&alt)), (None, None));
    assert!(keys.down(&alt).is_some());
}

#[test]
fn no_more_keys_are_down_than_fingers_press() {
    let mut keys = keys(System::Linux, NONE);
    let place = |number| PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Xkb(number));
    let meaning = Meaning::Character("a".into());
    let press = |keys: &mut Keys, number| {
        let place = place(number);
        let (typed, repeat) = (None, false);
        keys.stroke(&Stroke { place, meaning: &meaning, typed, pressed: true, repeat })
    };
    let most = u32::try_from(HELD_MOST).unwrap();
    assert!((0..most).all(|number| press(&mut keys, number).is_some()));
    assert_eq!(press(&mut keys, most), None);
    (0..2 * most).for_each(|number| keys.was_down(place(100 + number)));
    keys.silence();
    assert_eq!(keys.silent.len(), HELD_MOST);
}

#[test]
fn a_key_the_input_method_took_is_not_told() {
    let mut keys = keys(System::Windows, NONE);
    let taken = named(KeyCode::KeyK, NamedKey::Process);
    assert_eq!(keys.down(&taken), None);
    assert_eq!(keys.up(&letter(KeyCode::KeyK, "k")), None);
}

#[test]
fn an_accent_is_a_key_with_no_name_and_the_letter_after_it_is_the_system_s() {
    let mut keys = keys(System::Linux, NONE);
    let accent = keys.down(&Cap(KeyCode::Equal, Meaning::Dead(Some('´')))).unwrap();
    assert_eq!((accent.key, accent.text), (Key::Other(0), None));
    let composed = keys.down(&letter(KeyCode::KeyE, "é")).unwrap();
    assert_eq!((composed.latin, composed.text), (Some('e'), Some("é".into())));
}

#[test]
fn a_mac_s_command_is_control_and_its_option_types_in_a_field_alone() {
    let mut keys = keys(System::Mac, ModifiersState::SUPER);
    let command = keys.down(&named(KeyCode::SuperLeft, NamedKey::Super)).unwrap();
    assert_eq!(command.key, Key::Named(Named::Control));
    let copy = keys.down(&letter(KeyCode::KeyC, "c")).unwrap();
    assert_eq!(copy.modifiers, Modifiers { control: true, ..Modifiers::default() });
    assert_eq!(copy.text, None);

    keys.set_modifiers(ModifiersState::ALT);
    let e_acute = letter(KeyCode::KeyE, "é");
    let told = keys.down(&e_acute).unwrap();
    assert_eq!((told.modifiers.alt, told.text), (true, None));
    keys.up(&e_acute);
    keys.set_option_types(true);
    let told = keys.down(&e_acute).unwrap();
    assert_eq!((told.modifiers.alt, told.modifiers.alt_graph), (false, true));
    assert_eq!(told.text, Some("é".into()));
    let left = keys.down(&named(KeyCode::ArrowLeft, NamedKey::ArrowLeft)).unwrap();
    assert_eq!((left.modifiers.alt, left.modifiers.alt_graph), (true, false), "it types nothing");
    assert!(keys.modifiers().alt, "a press with it is one with Alt");
}

#[test]
fn a_mac_s_option_is_no_alt_by_itself_where_it_types() {
    let option = named(KeyCode::AltLeft, NamedKey::Alt);
    let mut keys = keys(System::Mac, NONE);
    keys.set_option_types(true);
    assert_eq!(keys.down(&option).unwrap().key, Key::Named(Named::AltGraph));
    keys.set_modifiers(ModifiersState::ALT | ModifiersState::SUPER);
    let up = keys.up(&option).unwrap();
    assert_eq!(up.key, Key::Named(Named::AltGraph), "it goes up as it went down");
    assert_eq!(keys.down(&option).unwrap().key, Key::Named(Named::Alt), "with Command");
    let k = keys.down(&letter(KeyCode::KeyK, "˚")).unwrap();
    assert_eq!((k.modifiers.control, k.modifiers.alt, k.text), (true, true, None));
}

#[test]
fn a_mac_s_accent_is_one_of_dukovo_s_for_the_letter_after_it() {
    let mut keys = keys(System::Mac, ModifiersState::ALT);
    keys.set_option_types(true);
    let mut dead = |shown| {
        let told = keys.down(&Cap(KeyCode::KeyE, Meaning::Dead(Some(shown)))).unwrap();
        assert!(!told.modifiers.alt, "it is typed");
        told.dead()
    };
    assert_eq!(dead('´'), Some(Dead::Acute));
    assert_eq!(dead('ˆ'), Some(Dead::Circumflex));
    assert_eq!(dead('˜'), Some(Dead::Tilde));
    assert_eq!(dead('x'), None);
}

#[test]
fn control_and_alt_together_are_altgr_on_windows_where_they_type() {
    let both = ModifiersState::CONTROL | ModifiersState::ALT;
    let euro = letter(KeyCode::KeyE, "€");
    let told = keys(System::Windows, both).down(&euro).unwrap();
    assert_eq!(told.modifiers, Modifiers { alt_graph: true, ..Modifiers::default() });
    assert_eq!(told.text, Some("€".into()));
    let Cap(place, meaning) = letter(KeyCode::KeyK, "k");
    let place = PhysicalKey::Code(place);
    let silent =
        Stroke { place, meaning: &meaning, typed: Some("\u{b}"), pressed: true, repeat: false };
    let told = keys(System::Windows, both).stroke(&silent).unwrap();
    assert!(told.modifiers.control && told.modifiers.alt, "a shortcut");
    assert_eq!(keys(System::Linux, both).down(&euro).unwrap().text, None);
}

#[test]
fn command_q_quits_on_a_mac_and_alt_f4_is_windows_s_own() {
    let q = letter(KeyCode::KeyQ, "q");
    assert!(keys(System::Mac, ModifiersState::SUPER).quits(&q.stroke(true, false)));
    assert!(!keys(System::Mac, NONE).quits(&q.stroke(true, false)));
    assert!(!keys(System::Linux, ModifiersState::SUPER).quits(&q.stroke(true, false)));
    let command =
        |cap: Cap| keys(System::Mac, ModifiersState::SUPER).quits(&cap.stroke(true, false));
    assert!(command(letter(KeyCode::KeyQ, "й")), "on a Russian layout");
    assert!(command(letter(KeyCode::KeyA, "q")), "on a French one");
    assert!(!command(letter(KeyCode::KeyQ, "a")));

    let f4 = named(KeyCode::F4, NamedKey::F4);
    assert_eq!(keys(System::Windows, ModifiersState::ALT).down(&f4), None);
    let told = keys(System::Windows, NONE).down(&f4).unwrap();
    assert_eq!(told.key, Key::Named(Named::F(4)));
}

#[test]
fn caps_lock_is_read_off_the_letters_and_its_own_press_tells_what_was_before() {
    let mut keys = keys(System::Linux, NONE);
    let caps = named(KeyCode::CapsLock, NamedKey::CapsLock);
    assert!(keys.down(&letter(KeyCode::KeyA, "A")).unwrap().modifiers.caps_lock);
    assert!(keys.down(&caps).unwrap().modifiers.caps_lock, "this press turns it off");
    assert!(!keys.modifiers().caps_lock);
    keys.set_modifiers(ModifiersState::SHIFT);
    assert!(!keys.down(&letter(KeyCode::KeyB, "B")).unwrap().modifiers.caps_lock);
}

#[test]
fn the_third_level_s_key_is_told_while_it_is_down() {
    let mut keys = keys(System::Linux, NONE);
    let third = named(KeyCode::AltRight, NamedKey::AltGraph);
    keys.down(&third);
    let told = keys.down(&letter(KeyCode::KeyE, "€")).unwrap();
    assert!(told.modifiers.alt_graph && !told.modifiers.alt);
    assert_eq!(told.text, Some("€".into()));
    assert!(keys.up(&third).unwrap().modifiers.alt_graph, "as it was before it went up");
    assert!(!keys.modifiers().alt_graph);
}

#[test]
fn what_is_copied_is_read_before_each_way_to_paste() {
    let paste = |system, state, cap: &Cap| pastes(&keys(system, state).down(cap).unwrap());
    let v = letter(KeyCode::KeyV, "v");
    assert!(paste(System::Linux, ModifiersState::CONTROL, &v));
    assert!(paste(System::Linux, ModifiersState::CONTROL | ModifiersState::SHIFT, &v));
    assert!(paste(System::Mac, ModifiersState::SUPER, &v));
    let insert = named(KeyCode::Insert, NamedKey::Insert);
    assert!(paste(System::Windows, ModifiersState::SHIFT, &insert));
    assert!(paste(System::Linux, ModifiersState::CONTROL, &letter(KeyCode::KeyV, "м")));
    assert!(!paste(System::Linux, NONE, &v) && !paste(System::Linux, NONE, &insert));
}
