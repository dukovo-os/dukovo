// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard's layout for the programs, and the keys windowd keeps
//! for itself.
//!
//! The programs are given the layout the consoles use
//! (_/system/settings/keyboard_, keymap(1)), as the layout of that name
//! in the XKB data: `us-intl` is XKB's layout `us` in its variant
//! `intl`. A layout of a person's own (_/system/settings/keymaps_) has
//! no XKB twin, and the programs get `us`.
//!
//! Which chords are the desktop's, and so reach no program, is the table of
//! the crate `desktop-keys` (ADR 1213), with the person's changes over it.
//! [`Table`] has it by the keys of the keyboard, and [`does`] says what
//! windowd does for each row that is its own: a [`Chord`] is `main`'s to
//! see to, an [`Ask`] the window manager's, an [`Aid`] one of the aids
//! for seeing and typing, which work whatever else shows, and a [`Shot`] a
//! picture of the screen ([`crate::screen_picture`]). The keys named here
//! are those the table is built with.
//!
//! The other rows are desktopd's ([`crate::shell_protocol::keys`]) while it
//! takes them, and keys like any while it does not. Alt+Tab, and Alt with
//! the key above Tab for the windows of one app, are desktopd's too once they
//! are held ([`crate::drives::switching`]). Super+Space held looks through
//! the windows ([`crate::drives::looking`]), which windowd does itself, and
//! only beside a desktopd that draws the desktop that is seen. Where there is
//! none, Super alone and Alt+Tab show the list of windows. While it hangs, so
//! does Super+W, and what else opens a view does nothing. A window that
//! fills its screen and has the pointer to itself has all to itself:
//! Super+W, Super+Tab and Super+Space do nothing.
//!
//! Three things are no rows' to say. Ctrl+Alt+Delete is the secure key (ADR
//! 0708): the kernel keeps it from every program and puts consoled in
//! front, so windowd seldom reads it at all. Where it does, as while no
//! consoled runs, it asks nothing and still reaches no program: one that
//! never reads the key cannot tell when to draw what the key brings up
//! ([`secure`]). Alt+F4 closes a window, and is desktopd's while none has
//! the keyboard. And with `pointer.locate` on, Ctrl pressed and let go alone
//! shows where the pointer is ([`crate::locator`]), which no program is kept
//! from: the key reaches the program as ever.

use input::abi::{
    KEY_CAPSLOCK, KEY_DELETE, KEY_KPDOT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_NUMLOCK, KEY_RIGHTALT, KEY_RIGHTCTRL, KEY_RIGHTMETA, KEY_RIGHTSHIFT, KEY_SCROLLLOCK,
};
use keymap::{Keymap, Sym};
use smithay::input::keyboard::LedState;
use window_protocols::shell::{Key, Shot};

use crate::screen_link::{Step, VolumeKey};
use crate::windows::zones::Arrow;

mod table;

pub use table::Table;

/// The XKB layout and variant of the consoles' layout `name`.
pub fn xkb_names(name: &str) -> (&str, &str) {
    if !keymap::LAYOUTS.iter().any(|(built_in, _)| *built_in == name) {
        return (keymap::DEFAULT, "");
    }
    name.split_once('-').unwrap_or((name, ""))
}

/// The typing layout of the consoles' layout `name`, as
/// [`xkb_names`] has the keyboard laid out: a layout the person made
/// themselves types as the default does in the desktop.
pub fn typing(name: &str) -> Keymap {
    Keymap::builtin(name).unwrap_or_else(|| Keymap::builtin(keymap::DEFAULT).unwrap_or_default())
}

/// The key of `layout` that types `c`, and whether with Shift and with
/// AltGr: for a character that comes from no keyboard, as from a
/// braille display, typed into a program that hears keys. With Caps
/// Lock on (`caps`), a letter takes Shift the other way round. `None`
/// for a character no key of the layout types.
pub fn key_typing(layout: &Keymap, c: char, caps: bool) -> Option<(u16, bool, bool)> {
    let levels = [(false, false), (true, false), (false, true), (true, true)];
    let levels = levels.into_iter().filter(|(_, altgr)| layout.altgr || !altgr);
    let (code, shift, altgr) = levels
        .flat_map(|(shift, altgr)| keymap::KEYS.iter().map(move |(_, code)| (*code, shift, altgr)))
        .find(|&(code, shift, altgr)| layout.sym(code, shift, altgr, false) == Sym::Char(c))?;
    // Caps Lock turns the levels of a letter round, and of nothing
    // else.
    let turned = caps && layout.sym(code, shift, altgr, true) != Sym::Char(c);
    Some((code, shift != turned, altgr))
}

/// What a chord asks of windowd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    /// The console of this number is to show.
    Console(u32),
    /// The desktop is to end.
    End,
    /// The screen is to lock (Super+L).
    Lock,
    /// A terminal is to start in the desktop (Ctrl+Alt+T).
    Terminal,
    /// A brightness key: sessiond is asked for the step (ADR 1135).
    Brightness(Step),
    /// A volume key: sessiond is asked for the change (ADR 1209).
    Volume(VolumeKey),
    /// The sleep key: sessiond is asked to put the machine to sleep (ADR
    /// 1183).
    Sleep,
    /// The screen reader is to go on, or off if it is on (Super+Ctrl+S):
    /// sessiond is asked, as for the same keys at its own screens.
    Reader,
}

/// What a key asks of the desktop's aids for seeing and for typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aid {
    /// The chosen color filter is to go on, or off if it is on.
    Colors,
    /// The magnifier is to go on, or to enlarge more; or less for
    /// `out`.
    Magnify {
        /// Whether less.
        out: bool,
    },
    /// The magnifier is to go off.
    MagnifyOff,
    /// Puts the screens back as they were before the last change
    /// (windowd.json(5), SCREENS).
    ScreensBack,
    /// The magnifier is to be a lens, or the whole screen if it is a
    /// lens.
    Lens,
    /// Everything on the screen the pointer is on is to be a step
    /// larger; or smaller for `down`.
    Scale {
        /// Whether smaller.
        down: bool,
    },
    /// Mouse keys are to go on, or off if they are on.
    MouseKeys,
    /// The notifications that windowd shows are to go.
    CloseNotices,
    /// The touchpads are to be heard no more, or again.
    Touchpads,
    /// The keyboard is to go to the card that asks the person, or back to
    /// the window it came from (ADR 1048).
    Card,
    /// All that AI clients do is to end (ADR 1271), whatever else shows and
    /// also while the screen is locked.
    StopClients,
}

/// Whether pressing the key of Linux code `code` is the secure key
/// while the keys `down` says are down: Delete, of the keys or the
/// keypad, with a Ctrl and an Alt, whatever else is held. The rule is
/// the kernel's (radix-input(2)), which goes by the keys and not by
/// what a layout makes of them.
pub fn secure(code: u16, down: impl Fn(u16) -> bool) -> bool {
    matches!(code, KEY_DELETE | KEY_KPDOT)
        && (down(KEY_LEFTCTRL) || down(KEY_RIGHTCTRL))
        && (down(KEY_LEFTALT) || down(KEY_RIGHTALT))
}

/// What a key asks of the window manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The list of windows, at the window used before this one, and
    /// from there the next.
    Next,
    /// The list of windows, at the one used longest ago, and from there
    /// the one before.
    Previous,
    /// The list of windows, to stay until a window is chosen.
    List,
    /// The window the person works in is to close.
    Close,
    /// That window's menu.
    Menu,
    /// The keyboard goes from that window to what lies in a place of it, or
    /// from there back. A key that asks this is the program's where there is
    /// no such place.
    Pane {
        /// Whether what lies there goes off the screen on the way back.
        closes: bool,
    },
    /// That window is to do what Super with this arrow has it do
    /// ([`crate::windows::zones::after`]): fill a side of its screen
    /// or a part of one, be maximized, restored or minimized.
    Arrow(Arrow),
    /// That window is to go to the next screen from left to right, or
    /// to the one before for `back`.
    ToScreen {
        /// Whether to the screen before.
        back: bool,
    },
    /// The screen the pointer is on is to have a new desktop, after
    /// the one that shows.
    DeskNew,
    /// The desktop that shows there is to close.
    DeskClose,
    /// The desktop after it is to show, or the one before for `back`;
    /// that window goes along for `along`.
    DeskStep {
        /// Whether the desktop before.
        back: bool,
        /// Whether the window the person works in goes along.
        along: bool,
    },
    /// Every window is to go off the screens, or those that this took off
    /// them are to come back.
    Clear,
    /// The layouts that window can snap to are to show, to choose one by
    /// the keys.
    Layouts,
}

/// What a row of the table is to windowd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// `main` sees to it. A console's number is the key's in its row.
    Chord(Chord),
    /// The window manager does.
    Ask(Ask),
    /// The desktop's aids do.
    Aid(Aid),
    /// desktopd is sent this key.
    Desktop(Key),
    /// A switch between the windows of the app worked in, which is desktopd's
    /// ([`Key::SwitchApp`]).
    SwitchApp {
        /// Whether to the one used longest ago.
        back: bool,
    },
    /// The windows are looked through while it is held.
    Look,
    /// A picture is taken of this.
    Picture(Shot),
    /// Super alone: the Super menu, or the list of windows.
    Super,
    /// The secure key ([`secure`]).
    Secure,
}

/// What windowd does for the row `id` of the desktop's table, if the row is
/// one that windowd acts on itself.
fn does(id: &str) -> Option<Does> {
    Some(match id {
        "switch" => Does::Ask(Ask::Next),
        "switch_back" => Does::Ask(Ask::Previous),
        "switch_app" => Does::SwitchApp { back: false },
        "switch_app_back" => Does::SwitchApp { back: true },
        "look_through" => Does::Look,
        "close" => Does::Ask(Ask::Close),
        "window_menu" => Does::Ask(Ask::Menu),
        "pane" => Does::Ask(Ask::Pane { closes: true }),
        "pane_switch" => Does::Ask(Ask::Pane { closes: false }),
        "layouts" => Does::Ask(Ask::Layouts),
        "snap_left" => Does::Ask(Ask::Arrow(Arrow::Left)),
        "snap_right" => Does::Ask(Ask::Arrow(Arrow::Right)),
        "snap_up" => Does::Ask(Ask::Arrow(Arrow::Up)),
        "snap_down" => Does::Ask(Ask::Arrow(Arrow::Down)),
        "screen_before" => Does::Ask(Ask::ToScreen { back: true }),
        "screen_after" => Does::Ask(Ask::ToScreen { back: false }),
        "clear" => Does::Ask(Ask::Clear),
        "desktop_new" => Does::Ask(Ask::DeskNew),
        "desktop_close" => Does::Ask(Ask::DeskClose),
        "desktop_before" => Does::Ask(Ask::DeskStep { back: true, along: false }),
        "desktop_after" => Does::Ask(Ask::DeskStep { back: false, along: false }),
        "carry_before" => Does::Ask(Ask::DeskStep { back: true, along: true }),
        "carry_after" => Does::Ask(Ask::DeskStep { back: false, along: true }),
        "super_menu" => Does::Super,
        "notices_close" => Does::Aid(Aid::CloseNotices),
        "card" => Does::Aid(Aid::Card),
        "stop_clients" => Does::Aid(Aid::StopClients),
        "terminal" => Does::Chord(Chord::Terminal),
        "lock" => Does::Chord(Chord::Lock),
        "sleep" => Does::Chord(Chord::Sleep),
        "end" => Does::Chord(Chord::End),
        "secure" => Does::Secure,
        "console" => Does::Chord(Chord::Console(1)),
        "picture_part" => Does::Picture(Shot::Part),
        "picture_window" => Does::Picture(Shot::Window),
        "picture_screen" => Does::Picture(Shot::Screen),
        "magnify" => Does::Aid(Aid::Magnify { out: false }),
        "magnify_less" => Does::Aid(Aid::Magnify { out: true }),
        "magnify_off" => Does::Aid(Aid::MagnifyOff),
        "screens_back" => Does::Aid(Aid::ScreensBack),
        "lens" => Does::Aid(Aid::Lens),
        "colors" => Does::Aid(Aid::Colors),
        "larger" => Does::Aid(Aid::Scale { down: false }),
        "smaller" => Does::Aid(Aid::Scale { down: true }),
        "mouse_keys" => Does::Aid(Aid::MouseKeys),
        "touchpad" => Does::Aid(Aid::Touchpads),
        "reader" => Does::Chord(Chord::Reader),
        "brighter" => Does::Chord(Chord::Brightness(Step::Up)),
        "darker" => Does::Chord(Chord::Brightness(Step::Down)),
        "brightness_next" => Does::Chord(Chord::Brightness(Step::Cycle)),
        "darkest" => Does::Chord(Chord::Brightness(Step::Least)),
        "louder" => Does::Chord(Chord::Volume(VolumeKey::Up)),
        "quieter" => Does::Chord(Chord::Volume(VolumeKey::Down)),
        "mute" => Does::Chord(Chord::Volume(VolumeKey::Mute)),
        _ => return None,
    })
}

/// Whether the key of Linux code `code` is one that changes what other
/// keys mean. Such a key always reaches the program that has the
/// keyboard, so that the program never holds one down that the person
/// has let go.
pub fn modifier(code: u16) -> bool {
    matches!(
        code,
        KEY_LEFTSHIFT
            | KEY_RIGHTSHIFT
            | KEY_LEFTCTRL
            | KEY_RIGHTCTRL
            | KEY_LEFTALT
            | KEY_RIGHTALT
            | KEY_CAPSLOCK
            | KEY_NUMLOCK
            | KEY_SCROLLLOCK
    ) || is_super(code)
}

/// Whether the key of Linux code `code` is a Super key.
pub fn is_super(code: u16) -> bool {
    matches!(code, KEY_LEFTMETA | KEY_RIGHTMETA)
}

/// Whether the key of Linux code `code` is an Alt key.
pub fn is_alt(code: u16) -> bool {
    matches!(code, KEY_LEFTALT | KEY_RIGHTALT)
}

/// The lock lights `lights` asks for, as INPUT_LIGHTS takes them
/// (radix-input(2)).
pub fn light_bits(lights: LedState) -> u32 {
    use input::abi::{LED_CAPS_LOCK, LED_NUM_LOCK, LED_SCROLL_LOCK};
    let lit = |on: Option<bool>, bit: u32| if on == Some(true) { bit } else { 0 };
    lit(lights.num, LED_NUM_LOCK)
        | lit(lights.caps, LED_CAPS_LOCK)
        | lit(lights.scroll, LED_SCROLL_LOCK)
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use input::abi::{
        KEY_1, KEY_9, KEY_A, KEY_B, KEY_BACKSPACE, KEY_C, KEY_D, KEY_DOWN, KEY_E, KEY_EQUAL,
        KEY_ESC, KEY_F1, KEY_F4, KEY_F10, KEY_F11, KEY_F12, KEY_F24, KEY_GRAVE, KEY_KPMINUS,
        KEY_KPPLUS, KEY_L, KEY_LEFT, KEY_M, KEY_MINUS, KEY_N, KEY_R, KEY_RIGHT, KEY_S, KEY_SLEEP,
        KEY_SPACE, KEY_SYSRQ, KEY_T, KEY_TAB, KEY_TOUCHPAD_TOGGLE, KEY_UP, KEY_W, KEY_X, KEY_Z,
    };
    use smithay::input::keyboard::ModifiersState;

    use super::table::KEY_F21;
    use super::*;

    /// The keys as built, in the layout *us*.
    static BUILT: LazyLock<Table> = LazyLock::new(|| Table::built(&typing("us")));

    fn chord(held: &ModifiersState, code: u16) -> Option<Chord> {
        BUILT.chord(held, code)
    }

    fn aid(held: &ModifiersState, code: u16) -> Option<Aid> {
        BUILT.aid(held, code)
    }

    fn turns_mouse_keys(held: &ModifiersState, code: u16, left_shift: bool) -> bool {
        BUILT.turns_mouse_keys(held, code, left_shift)
    }

    fn ask(held: &ModifiersState, code: u16) -> Option<Ask> {
        BUILT.ask(held, code)
    }

    fn looks(held: &ModifiersState, code: u16) -> bool {
        BUILT.looks(held, code)
    }

    fn desktop(held: &ModifiersState, code: u16, rests: bool) -> Option<(Key, i32)> {
        BUILT.desktop(held, code, rests)
    }

    #[test]
    fn the_secure_key_is_delete_with_a_ctrl_and_an_alt_whatever_else_is_held() {
        let with = |held: &'static [u16]| move |code: u16| held.contains(&code);
        assert!(secure(KEY_DELETE, with(&[KEY_LEFTCTRL, KEY_LEFTALT])));
        assert!(secure(KEY_KPDOT, with(&[KEY_RIGHTCTRL, KEY_RIGHTALT])));
        assert!(secure(
            KEY_DELETE,
            with(&[KEY_RIGHTCTRL, KEY_LEFTALT, KEY_LEFTSHIFT, KEY_LEFTMETA])
        ));
        assert!(!secure(KEY_DELETE, with(&[KEY_LEFTCTRL])));
        assert!(!secure(KEY_DELETE, with(&[KEY_LEFTALT, KEY_RIGHTALT])));
        assert!(!secure(KEY_DELETE, with(&[])));
        assert!(!secure(KEY_BACKSPACE, with(&[KEY_LEFTCTRL, KEY_LEFTALT])));
    }

    #[test]
    fn a_built_in_layout_is_its_xkb_layout_and_variant() {
        assert_eq!(xkb_names("us"), ("us", ""));
        assert_eq!(xkb_names("us-intl"), ("us", "intl"));
        assert_eq!(xkb_names("us-altgr-intl"), ("us", "altgr-intl"));
        assert_eq!(xkb_names("ch-fr"), ("ch", "fr"));
        assert_eq!(xkb_names("latam"), ("latam", ""));
        // A person's own layout.
        assert_eq!(xkb_names("mine"), ("us", ""));
    }

    #[test]
    fn a_character_is_typed_by_the_key_and_the_level_that_has_it() {
        use input::abi::{KEY_1, KEY_E, KEY_Q};
        let us = typing("us");
        assert_eq!(key_typing(&us, 'a', false), Some((KEY_A, false, false)));
        assert_eq!(key_typing(&us, 'A', false), Some((KEY_A, true, false)));
        assert_eq!(key_typing(&us, '!', false), Some((KEY_1, true, false)));
        assert_eq!(key_typing(&us, ' ', false), Some((KEY_SPACE, false, false)));
        // With Caps Lock on a letter takes Shift the other way round.
        assert_eq!(key_typing(&us, 'a', true), Some((KEY_A, true, false)));
        assert_eq!(key_typing(&us, 'A', true), Some((KEY_A, false, false)));
        assert_eq!(key_typing(&us, '1', true), Some((KEY_1, false, false)));
        // A character the layout has on no key is typed by none.
        assert_eq!(key_typing(&us, 'é', false), None);
        // Another layout has it elsewhere, and a third level by AltGr.
        let french = typing("fr");
        assert_eq!(key_typing(&french, 'a', false), Some((KEY_Q, false, false)));
        assert_eq!(key_typing(&french, '€', false), Some((KEY_E, false, true)));
        // A layout of the person's own types as the default.
        assert_eq!(typing("mine"), us);
    }

    #[test]
    fn only_ctrl_and_alt_alone_make_a_chord() {
        let held =
            |ctrl, alt, shift| ModifiersState { ctrl, alt, shift, ..ModifiersState::default() };
        assert_eq!(chord(&held(true, true, false), KEY_F1), Some(Chord::Console(1)));
        assert_eq!(chord(&held(true, true, false), KEY_F10), Some(Chord::Console(10)));
        assert_eq!(chord(&held(true, true, false), KEY_F11), Some(Chord::Console(11)));
        assert_eq!(chord(&held(true, true, false), KEY_F12), Some(Chord::Console(12)));
        assert_eq!(chord(&held(true, true, false), KEY_BACKSPACE), Some(Chord::End));
        assert_eq!(chord(&held(true, true, false), KEY_T), Some(Chord::Terminal));
        assert_eq!(chord(&held(true, false, false), KEY_T), None);
        assert_eq!(chord(&held(true, true, true), KEY_T), None);
        assert_eq!(chord(&held(true, true, false), KEY_A), None);
        assert_eq!(chord(&held(true, false, false), KEY_F1), None);
        assert_eq!(chord(&held(false, true, false), KEY_F1), None);
        assert_eq!(chord(&held(true, true, true), KEY_F1), None);
        // A brightness key asks for its step whatever is held.
        let up = Some(Chord::Brightness(Step::Up));
        assert_eq!(chord(&held(false, false, false), input::abi::KEY_BRIGHTNESSUP), up);
        assert_eq!(chord(&held(true, true, true), input::abi::KEY_BRIGHTNESSUP), up);
        let least = Some(Chord::Brightness(Step::Least));
        assert_eq!(chord(&held(false, false, false), input::abi::KEY_BRIGHTNESS_ZERO), least);
        // So do the volume keys and the sleep key.
        let louder = Some(Chord::Volume(VolumeKey::Up));
        assert_eq!(chord(&held(false, false, false), input::abi::KEY_VOLUMEUP), louder);
        assert_eq!(chord(&held(true, true, true), input::abi::KEY_VOLUMEUP), louder);
        let mute = Some(Chord::Volume(VolumeKey::Mute));
        assert_eq!(chord(&held(false, false, false), input::abi::KEY_MUTE), mute);
        assert_eq!(chord(&held(false, false, false), KEY_SLEEP), Some(Chord::Sleep));
        assert_eq!(chord(&held(true, true, true), KEY_SLEEP), Some(Chord::Sleep));
    }

    #[test]
    fn super_and_l_alone_ask_for_the_screen_to_lock() {
        let held = |ctrl, alt, shift| ModifiersState {
            logo: true,
            ctrl,
            alt,
            shift,
            ..ModifiersState::default()
        };
        assert_eq!(chord(&held(false, false, false), KEY_L), Some(Chord::Lock));
        assert_eq!(chord(&held(true, false, false), KEY_L), None);
        assert_eq!(chord(&held(false, true, false), KEY_L), None);
        assert_eq!(chord(&held(false, false, true), KEY_L), None);
        let without_super = ModifiersState::default();
        assert_eq!(chord(&without_super, KEY_L), None);
    }

    #[test]
    fn the_screen_reader_has_the_keys_it_has_at_the_sign_in() {
        let held = |ctrl| ModifiersState { logo: true, ctrl, ..ModifiersState::default() };
        assert_eq!(chord(&held(true), KEY_S), Some(Chord::Reader));
        assert_ne!(chord(&held(false), KEY_S), Some(Chord::Reader));
    }

    #[test]
    fn the_aids_keys_are_super_with_ctrl() {
        let held = |logo, ctrl, more| ModifiersState {
            logo,
            ctrl,
            alt: more,
            shift: more,
            ..ModifiersState::default()
        };
        assert_eq!(aid(&held(true, true, false), KEY_C), Some(Aid::Colors));
        assert_eq!(aid(&held(true, false, false), KEY_C), None);
        assert_eq!(aid(&held(false, true, false), KEY_C), None);
        assert_eq!(aid(&held(true, true, true), KEY_C), None);
        assert_eq!(aid(&held(true, true, false), KEY_D), None);
        // It is none of the window manager's.
        assert_eq!(ask(&held(true, true, false), KEY_C), None);
        assert_eq!(aid(&held(true, true, false), KEY_M), Some(Aid::Lens));
    }

    #[test]
    fn the_magnifier_s_keys_are_super_with_plus_minus_and_esc() {
        let held = |logo, shift, ctrl| ModifiersState { logo, shift, ctrl, ..Default::default() };
        let more = Some(Aid::Magnify { out: false });
        let less = Some(Aid::Magnify { out: true });
        assert_eq!(aid(&held(true, false, false), KEY_EQUAL), more);
        assert_eq!(aid(&held(true, true, false), KEY_EQUAL), more);
        assert_eq!(aid(&held(true, false, false), KEY_KPPLUS), more);
        assert_eq!(aid(&held(true, false, false), KEY_MINUS), less);
        assert_eq!(aid(&held(true, false, false), KEY_KPMINUS), less);
        assert_eq!(aid(&held(true, false, false), KEY_ESC), Some(Aid::MagnifyOff));
        for code in [KEY_EQUAL, KEY_MINUS, KEY_ESC] {
            assert_eq!(aid(&held(false, false, false), code), None);
            assert_eq!(aid(&held(true, false, true), code), None);
        }
    }

    #[test]
    fn the_scale_s_keys_are_the_consoles_ctrl_and_alt_with_plus_and_minus() {
        let held = |ctrl, alt, shift| ModifiersState { ctrl, alt, shift, ..Default::default() };
        let (up, down) = (Some(Aid::Scale { down: false }), Some(Aid::Scale { down: true }));
        assert_eq!(aid(&held(true, true, false), KEY_EQUAL), up);
        assert_eq!(aid(&held(true, true, true), KEY_EQUAL), up);
        assert_eq!(aid(&held(true, true, false), KEY_KPPLUS), up);
        assert_eq!(aid(&held(true, true, false), KEY_MINUS), down);
        assert_eq!(aid(&held(true, true, false), KEY_KPMINUS), down);
        for code in [KEY_EQUAL, KEY_MINUS] {
            assert_eq!(aid(&held(true, false, false), code), None);
            assert_eq!(aid(&held(false, true, false), code), None);
            let with_super = ModifiersState { logo: true, ..held(true, true, false) };
            assert_eq!(aid(&with_super, code), None);
        }
    }

    #[test]
    fn super_shift_and_n_closes_the_notifications_and_without_shift_is_the_desktop_s() {
        let held = |logo, shift| ModifiersState { logo, shift, ..Default::default() };
        assert_eq!(aid(&held(true, false), KEY_A), Some(Aid::Card));
        assert_eq!(aid(&held(true, true), KEY_A), None);
        assert_eq!(aid(&held(false, false), KEY_A), None);
        assert_eq!(aid(&held(true, false), KEY_N), None);
        assert_eq!(aid(&held(true, true), KEY_N), Some(Aid::CloseNotices));
        assert_eq!(aid(&held(false, false), KEY_N), None);
        assert_eq!(aid(&held(false, true), KEY_N), None);
        let more = ModifiersState { ctrl: true, ..held(true, true) };
        assert_eq!(aid(&more, KEY_N), None);
    }

    #[test]
    fn the_touchpad_key_is_its_own_f21_or_super_ctrl_and_f24() {
        let none = ModifiersState::default();
        let super_ctrl = ModifiersState { logo: true, ctrl: true, ..none };
        assert_eq!(aid(&none, KEY_TOUCHPAD_TOGGLE), Some(Aid::Touchpads));
        assert_eq!(aid(&none, KEY_F21), Some(Aid::Touchpads));
        assert_eq!(aid(&super_ctrl, KEY_F24), Some(Aid::Touchpads));
        assert_eq!(aid(&none, KEY_F24), None);
        assert_eq!(aid(&ModifiersState { shift: true, ..super_ctrl }, KEY_F24), None);
    }

    #[test]
    fn mouse_keys_are_turned_by_num_lock_with_alt_and_the_left_shift() {
        let held = |alt, shift| ModifiersState { alt, shift, ..Default::default() };
        assert!(turns_mouse_keys(&held(true, true), KEY_NUMLOCK, true));
        // The right Shift is another chord's on other systems.
        assert!(!turns_mouse_keys(&held(true, true), KEY_NUMLOCK, false));
        assert!(!turns_mouse_keys(&held(false, true), KEY_NUMLOCK, true));
        assert!(!turns_mouse_keys(&held(true, true), KEY_CAPSLOCK, true));
        let more = ModifiersState { ctrl: true, ..held(true, true) };
        assert!(!turns_mouse_keys(&more, KEY_NUMLOCK, true));
        // Num Lock alone is the keyboard's.
        assert!(!turns_mouse_keys(&ModifiersState::default(), KEY_NUMLOCK, false));
    }

    #[test]
    fn the_window_managers_keys_are_alt_and_super_alone() {
        let held = |alt, logo, shift| ModifiersState { alt, logo, shift, ..Default::default() };
        assert_eq!(ask(&held(true, false, false), KEY_TAB), Some(Ask::Next));
        assert_eq!(ask(&held(true, false, true), KEY_TAB), Some(Ask::Previous));
        assert_eq!(ask(&held(true, false, false), KEY_F4), Some(Ask::Close));
        assert_eq!(ask(&held(true, false, false), KEY_SPACE), Some(Ask::Menu));
        let arrow = |arrow| Some(Ask::Arrow(arrow));
        assert_eq!(ask(&held(false, true, false), KEY_UP), arrow(Arrow::Up));
        assert_eq!(ask(&held(false, true, false), KEY_DOWN), arrow(Arrow::Down));
        assert_eq!(ask(&held(false, true, false), KEY_LEFT), arrow(Arrow::Left));
        assert_eq!(ask(&held(false, true, false), KEY_RIGHT), arrow(Arrow::Right));
        let to_screen = |back| Some(Ask::ToScreen { back });
        assert_eq!(ask(&held(false, true, true), KEY_LEFT), to_screen(true));
        assert_eq!(ask(&held(false, true, true), KEY_RIGHT), to_screen(false));
        assert_eq!(ask(&held(true, true, false), KEY_LEFT), None);
        // Not with another modifier, and not the key alone.
        assert_eq!(ask(&held(false, false, false), KEY_TAB), None);
        assert_eq!(ask(&held(true, true, false), KEY_TAB), None);
        assert_eq!(ask(&held(true, false, true), KEY_F4), None);
        assert_eq!(ask(&held(false, true, true), KEY_UP), None);
        assert_eq!(ask(&held(true, false, false), KEY_UP), None);
        let ctrl = ModifiersState { ctrl: true, alt: true, ..Default::default() };
        assert_eq!(ask(&ctrl, KEY_TAB), None);
    }

    #[test]
    fn super_and_z_alone_shows_the_layouts() {
        let held = |ctrl, shift| ModifiersState { logo: true, ctrl, shift, ..Default::default() };
        assert_eq!(ask(&held(false, false), KEY_Z), Some(Ask::Layouts));
        assert_eq!(ask(&held(true, false), KEY_Z), None);
        assert_eq!(ask(&held(false, true), KEY_Z), None);
        assert_eq!(ask(&ModifiersState::default(), KEY_Z), None);
    }

    #[test]
    fn super_and_d_clears_the_desk_and_with_ctrl_makes_a_desktop() {
        let held = |ctrl, shift| ModifiersState { logo: true, ctrl, shift, ..Default::default() };
        assert_eq!(ask(&held(false, false), KEY_D), Some(Ask::Clear));
        assert_eq!(ask(&held(true, false), KEY_D), Some(Ask::DeskNew));
        assert_eq!(ask(&held(false, true), KEY_D), None);
        assert_eq!(ask(&ModifiersState::default(), KEY_D), None);
    }

    #[test]
    fn the_desktop_s_keys_are_super_with_a_letter_or_a_digit_by_its_place() {
        use input::abi::{KEY_0, KEY_KP1};
        let held = |shift| ModifiersState { logo: true, shift, ..Default::default() };
        let plain = |code| desktop(&held(false), code, false);
        assert_eq!(plain(KEY_S), Some((Key::Menu, 0)));
        assert_eq!(plain(KEY_X), Some((Key::OrbMenu, 0)));
        assert_eq!(plain(KEY_T), Some((Key::Taskbar, 0)));
        assert_eq!(plain(KEY_B), Some((Key::Area, 0)));
        assert_eq!(plain(KEY_N), Some((Key::Center, 0)));
        assert_eq!(plain(KEY_R), Some((Key::Run, 0)));
        assert_eq!(plain(KEY_E), Some((Key::Files, 0)));
        assert_eq!(plain(KEY_1), Some((Key::App, 1)));
        assert_eq!(plain(KEY_9), Some((Key::App, 9)));
        assert_eq!(desktop(&held(true), KEY_1 + 2, false), Some((Key::NewWindow, 3)));
        assert_eq!(plain(KEY_W), Some((Key::Spread, 0)));
        assert_eq!(desktop(&held(true), KEY_W, false), Some((Key::SpreadApp, 0)));
        assert_eq!(plain(KEY_TAB), Some((Key::Overview, 0)));
        for code in [KEY_0, KEY_KP1, KEY_A, KEY_D, KEY_F4, KEY_GRAVE, KEY_SPACE] {
            assert_eq!(plain(code), None, "{code}");
        }
        for code in [KEY_S, KEY_X, KEY_T, KEY_B, KEY_N, KEY_R, KEY_E, KEY_TAB, KEY_GRAVE] {
            assert_eq!(desktop(&held(true), code, false), None, "{code}");
        }
        for more in [
            ModifiersState::default(),
            ModifiersState { ctrl: true, ..held(false) },
            ModifiersState { alt: true, ..held(false) },
        ] {
            let keys = [KEY_S, KEY_1, KEY_W];
            assert!(keys.iter().all(|code| desktop(&more, *code, true).is_none()));
        }
    }

    #[test]
    fn alt_and_f4_is_the_desktop_s_while_no_window_has_the_keyboard() {
        let alt = ModifiersState { alt: true, ..Default::default() };
        assert_eq!(desktop(&alt, KEY_F4, true), Some((Key::Leave, 0)));
        assert_eq!(desktop(&alt, KEY_F4, false), None);
        assert_eq!(desktop(&ModifiersState { shift: true, ..alt }, KEY_F4, true), None);
        assert_eq!(desktop(&ModifiersState::default(), KEY_F4, true), None);
    }

    #[test]
    fn alt_with_tab_or_the_key_above_it_switches_and_with_shift_the_other_way() {
        let held = |shift, ctrl| ModifiersState { alt: true, shift, ctrl, ..Default::default() };
        for (code, key) in [(KEY_TAB, Key::Switch), (KEY_GRAVE, Key::SwitchApp)] {
            assert_eq!(desktop(&held(false, false), code, false), Some((key, 1)));
            assert_eq!(desktop(&held(true, false), code, false), Some((key, -1)));
            assert_eq!(desktop(&held(false, true), code, false), None);
            assert_eq!(desktop(&ModifiersState::default(), code, false), None);
        }
    }

    #[test]
    fn super_and_space_alone_looks_through_the_windows() {
        let held = |shift| ModifiersState { logo: true, shift, ..Default::default() };
        assert!(looks(&held(false), KEY_SPACE) && !looks(&held(true), KEY_SPACE));
        assert!(!looks(&held(false), KEY_S) && !looks(&ModifiersState::default(), KEY_SPACE));
    }

    #[test]
    fn print_takes_a_picture_of_a_part_of_the_window_or_of_the_screen() {
        let held = |alt, logo| ModifiersState { alt, logo, ..Default::default() };
        let picture = |held: ModifiersState| BUILT.picture(&held, KEY_SYSRQ);
        assert_eq!(picture(held(false, false)), Some(Shot::Part));
        assert_eq!(picture(held(true, false)), Some(Shot::Window));
        assert_eq!(picture(held(false, true)), Some(Shot::Screen));
        assert_eq!(picture(held(true, true)), None);
        assert_eq!(picture(ModifiersState { ctrl: true, ..Default::default() }), None);
        assert_eq!(picture(ModifiersState { shift: true, ..Default::default() }), None);
        assert_eq!(BUILT.picture(&held(false, false), KEY_S), None);
        let shift = |logo| ModifiersState { shift: true, ..held(false, logo) };
        assert_eq!(BUILT.picture(&shift(true), KEY_S), Some(Shot::Part));
        assert_eq!(BUILT.picture(&shift(false), KEY_S), None);
        assert_eq!(BUILT.picture(&held(false, true), KEY_S), None, "it searches");
    }

    #[test]
    fn the_keys_that_change_others_are_modifiers() {
        for code in [KEY_LEFTSHIFT, KEY_RIGHTCTRL, KEY_LEFTALT, KEY_RIGHTMETA, KEY_CAPSLOCK] {
            assert!(modifier(code), "{code}");
        }
        assert!(!modifier(KEY_TAB) && !modifier(KEY_A));
        assert!(is_super(KEY_LEFTMETA) && !is_super(KEY_LEFTALT));
    }

    #[test]
    fn the_lights_are_the_bits_the_devices_take() {
        let lights = LedState { num: Some(true), caps: Some(false), scroll: None };
        assert_eq!(light_bits(lights), input::abi::LED_NUM_LOCK);
        let all = LedState { num: Some(true), caps: Some(true), scroll: Some(true) };
        assert_eq!(light_bits(all), 7);
    }
}
