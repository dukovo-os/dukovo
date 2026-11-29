// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard: what the layout makes of each key, dead keys, and
//! the key that repeats while it is held (ADR 0863).
//!
//! The window server sends keys by their place on the keyboard, and the
//! layout to read them by as xkbcommon's text, which is read here with
//! libxkbcommon as windowd reads it. A dead key puts its accent on the
//! next letter as the consoles do (`keymap::compose`); two that do not
//! go together are typed one after the other. A held key is pressed
//! again by the terminal itself, at the rate the window server names:
//! Wayland leaves that to the program.

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use keymap::Dead;
use xkbcommon::xkb;
use xkbcommon::xkb::keysyms as sym;

use crate::keys::Mods;

/// The most a layout's text is: xkeyboard-config's largest are a tenth
/// of this.
const LAYOUT_MOST: u32 = 1 << 20;

/// How much later than a key's place among the input layer's events its
/// number in xkbcommon's layouts is.
const XKB_FROM_EVDEV: u32 = 8;

/// A key press, as [`crate::keys::Press`] borrows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pressed {
    /// The key's keysym with the modifiers held.
    pub sym: u32,
    /// The key's place on the keyboard.
    pub code: u32,
    /// The Latin letter of the key.
    pub latin: Option<char>,
    /// The text the key types.
    pub text: String,
    /// The modifiers held.
    pub mods: Mods,
}

/// The key that repeats.
#[derive(Clone, Copy, Debug)]
struct Held {
    code: u32,
    due: Instant,
}

/// The keyboard.
pub struct Keyboard {
    context: xkb::Context,
    layout: Option<(xkb::Keymap, xkb::State)>,
    /// The dead key whose letter has not come yet.
    dead: Option<Dead>,
    /// How many times a second a held key repeats, and how long it is
    /// held before the first.
    rate: i32,
    delay: Duration,
    held: Option<Held>,
}

impl std::fmt::Debug for Keyboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyboard")
            .field("layout", &self.layout.is_some())
            .field("dead", &self.dead)
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

/// The dead key the keysym `keysym` is, if it is one the consoles
/// compose with.
fn dead_of(keysym: u32) -> Option<Dead> {
    Some(match keysym {
        sym::KEY_dead_grave => Dead::Grave,
        sym::KEY_dead_acute => Dead::Acute,
        sym::KEY_dead_circumflex => Dead::Circumflex,
        sym::KEY_dead_tilde => Dead::Tilde,
        sym::KEY_dead_macron => Dead::Macron,
        sym::KEY_dead_breve => Dead::Breve,
        sym::KEY_dead_abovedot => Dead::AboveDot,
        sym::KEY_dead_diaeresis => Dead::Diaeresis,
        sym::KEY_dead_hook => Dead::Hook,
        sym::KEY_dead_abovering => Dead::AboveRing,
        sym::KEY_dead_doubleacute => Dead::DoubleAcute,
        sym::KEY_dead_caron => Dead::Caron,
        sym::KEY_dead_horn => Dead::Horn,
        sym::KEY_dead_belowdot => Dead::BelowDot,
        sym::KEY_dead_belowcomma => Dead::BelowComma,
        sym::KEY_dead_cedilla => Dead::Cedilla,
        sym::KEY_dead_ogonek => Dead::Ogonek,
        sym::KEY_dead_belowmacron => Dead::BelowMacron,
        _ => return None,
    })
}

/// The letter at the place `code` of a keyboard with the American
/// layout.
fn american(code: u32) -> Option<char> {
    const ROWS: [(u32, &str); 3] = [(16, "qwertyuiop"), (30, "asdfghjkl"), (44, "zxcvbnm")];
    ROWS.iter().find_map(|(first, letters)| {
        let at = code.checked_sub(*first)?;
        letters.chars().nth(at as usize)
    })
}

/// The lowercase Latin letter the key `key` types in a layout of
/// `keymap`; on a keyboard none of whose layouts is Latin, the letter
/// at its place of the American layout, so that the terminal's own keys
/// are where a person's hands know them.
fn latin(keymap: &xkb::Keymap, key: xkb::Keycode, code: u32) -> Option<char> {
    let mut any_latin = false;
    let found = (0..keymap.num_layouts()).find_map(|layout| {
        let &[keysym] = keymap.key_get_syms_by_level(key, layout, 0) else { return None };
        let letter = char::from_u32(xkb::keysym_to_utf32(keysym))?;
        letter.is_ascii_alphabetic().then(|| letter.to_ascii_lowercase())
    });
    if found.is_some() {
        return found;
    }
    // Whether some key of the keyboard types a Latin letter: the keys
    // of the letters' three rows are looked at.
    for other in (16..=50).map(|code| xkb::Keycode::new(code + XKB_FROM_EVDEV)) {
        any_latin |= (0..keymap.num_layouts()).any(|layout| {
            keymap.key_get_syms_by_level(other, layout, 0).iter().any(|keysym| {
                char::from_u32(xkb::keysym_to_utf32(*keysym))
                    .is_some_and(|c| c.is_ascii_alphabetic())
            })
        });
    }
    if any_latin { None } else { american(code) }
}

impl Default for Keyboard {
    fn default() -> Keyboard {
        Keyboard::new()
    }
}

impl Keyboard {
    /// A keyboard with no layout yet: its keys do nothing until the
    /// window server sends one.
    pub fn new() -> Keyboard {
        Keyboard {
            context: xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            layout: None,
            dead: None,
            rate: 25,
            delay: Duration::from_millis(600),
            held: None,
        }
    }

    /// Takes the layout the window server sent: the first `size` bytes
    /// of `file`, xkbcommon's text.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, is larger than a layout is, or is
    /// no layout. The keyboard keeps the layout it had.
    pub fn layout(&mut self, file: OwnedFd, size: u32) -> io::Result<()> {
        if size > LAYOUT_MOST {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the layout is too large"));
        }
        let file = std::fs::File::from(file);
        let mut text = vec![0; size as usize];
        file.read_exact_at(&mut text, 0)?;
        // The text ends in a zero byte, as C has it.
        let end = text.iter().position(|byte| *byte == 0).unwrap_or(text.len());
        let text = String::from_utf8(text[..end].to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the layout is not text"))?;
        let keymap = xkb::Keymap::new_from_string(
            &self.context,
            text,
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the layout does not parse"))?;
        let state = xkb::State::new(&keymap);
        self.layout = Some((keymap, state));
        self.dead = None;
        self.held = None;
        Ok(())
    }

    /// Takes how fast a held key repeats: `rate` times a second, after
    /// `delay` milliseconds; a rate of 0 is no repeating.
    pub fn repeat(&mut self, rate: i32, delay: i32) {
        self.rate = rate.max(0);
        self.delay = Duration::from_millis(u64::try_from(delay).unwrap_or(0));
        if self.rate == 0 {
            self.held = None;
        }
    }

    /// Takes the modifiers and the layout the window server says are
    /// on.
    pub fn modifiers(&mut self, held: u32, latched: u32, locked: u32, layout: u32) {
        if let Some((_, state)) = &mut self.layout {
            state.update_mask(held, latched, locked, 0, 0, layout);
        }
    }

    /// What the key at `code` is with the modifiers that are on.
    fn read(&self, code: u32) -> Option<Pressed> {
        let (keymap, state) = self.layout.as_ref()?;
        let key = xkb::Keycode::new(code + XKB_FROM_EVDEV);
        Some(Pressed {
            sym: state.key_get_one_sym(key).raw(),
            code,
            latin: latin(keymap, key, code),
            text: state.key_get_utf8(key),
            mods: self.mods(),
        })
    }

    /// The modifiers that are on: what a button of the mouse is
    /// pressed with.
    pub fn mods(&self) -> Mods {
        let Some((_, state)) = &self.layout else { return Mods::default() };
        let on = |name: &str| state.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE);
        Mods {
            ctrl: on(xkb::MOD_NAME_CTRL),
            shift: on(xkb::MOD_NAME_SHIFT),
            alt: on(xkb::MOD_NAME_ALT),
            logo: on(xkb::MOD_NAME_LOGO),
        }
    }

    /// The key at `code` went down at `now`: what it is, with the
    /// accent of a dead key before it put on it. `None` for a dead key,
    /// whose letter is still to come, and while there is no layout.
    pub fn press(&mut self, code: u32, now: Instant) -> Option<Pressed> {
        let mut pressed = self.read(code)?;
        let (keymap, _) = self.layout.as_ref()?;
        let repeats = keymap.key_repeats(xkb::Keycode::new(code + XKB_FROM_EVDEV));
        self.held = (repeats && self.rate > 0).then(|| Held { code, due: now + self.delay });
        if let Some(dead) = dead_of(pressed.sym) {
            // The same dead key twice types its accent alone.
            if self.dead.take() == Some(dead) {
                pressed.text = dead.spacing().to_string();
                return Some(pressed);
            }
            self.dead = Some(dead);
            self.held = None;
            return None;
        }
        // A key that types nothing, as Shift on the way to a capital
        // letter, leaves the accent waiting.
        let mut typed = pressed.text.chars();
        if let (Some(letter), None) = (typed.next(), typed.next())
            && !letter.is_control()
            && let Some(dead) = self.dead.take()
        {
            pressed.text = match keymap::compose(dead, letter) {
                Some(composed) => composed.to_string(),
                None => [dead.spacing(), letter].iter().collect(),
            };
        } else if !pressed.text.is_empty() {
            self.dead = None;
        }
        Some(pressed)
    }

    /// The key at `code` went up.
    pub fn release(&mut self, code: u32) {
        if self.held.is_some_and(|held| held.code == code) {
            self.held = None;
        }
    }

    /// The keyboard is another window's: nothing repeats, and no accent
    /// waits.
    pub fn left(&mut self) {
        self.held = None;
        self.dead = None;
    }

    /// When the held key next repeats.
    pub fn due(&self) -> Option<Instant> {
        self.held.map(|held| held.due)
    }

    /// The held key again, if it is due at `now`.
    pub fn repeated(&mut self, now: Instant) -> Option<Pressed> {
        let held = self.held.as_mut().filter(|held| held.due <= now)?;
        let between = Duration::from_secs(1) / u32::try_from(self.rate).unwrap_or(1).max(1);
        // A terminal that was kept from its keys does not make up for
        // the presses it missed.
        held.due = (held.due + between).max(now);
        let code = held.code;
        self.read(code)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use input_codes::*;

    use super::*;

    /// The numbers of the keys the tests press, as the input layer has
    /// them.
    mod input_codes {
        pub const KEY_E: u32 = 18;
        pub const KEY_T: u32 = 20;
        pub const KEY_A: u32 = 30;
        pub const KEY_LEFTSHIFT: u32 = 42;
        pub const KEY_LEFT: u32 = 105;
        pub const KEY_GRAVE: u32 = 41;
    }

    /// A keyboard with the layout `layout` of xkeyboard-config, sent as
    /// the window server sends it.
    fn keyboard(layout: &str, variant: &str) -> Keyboard {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            layout,
            variant,
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("xkeyboard-config has the layout");
        let mut text = keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1).into_bytes();
        text.push(0);
        let mut file =
            sysapi::memory::MemoryFile::new().unwrap().into_fd().map(std::fs::File::from).unwrap();
        file.write_all(&text).unwrap();
        let mut keyboard = Keyboard::new();
        keyboard.layout(file.into(), text.len() as u32).unwrap();
        keyboard
    }

    /// The bit of the modifier `name` in `keyboard`'s layout.
    fn bit(keyboard: &Keyboard, name: &str) -> u32 {
        1 << keyboard.layout.as_ref().unwrap().0.mod_get_index(name)
    }

    #[test]
    fn a_key_is_read_by_the_layout_with_the_modifiers_that_are_on() {
        let mut keyboard = keyboard("us", "");
        let now = Instant::now();
        let plain = keyboard.press(KEY_A, now).unwrap();
        assert_eq!((plain.text.as_str(), plain.sym, plain.latin), ("a", sym::KEY_a, Some('a')));
        assert_eq!(plain.mods, Mods::default());
        let shift = bit(&keyboard, xkb::MOD_NAME_SHIFT);
        keyboard.modifiers(shift, 0, 0, 0);
        let capital = keyboard.press(KEY_A, now).unwrap();
        assert_eq!((capital.text.as_str(), capital.sym), ("A", sym::KEY_A));
        assert!(capital.mods.shift && !capital.mods.ctrl);
        // Ctrl makes a control character of a letter.
        let ctrl = bit(&keyboard, xkb::MOD_NAME_CTRL);
        keyboard.modifiers(ctrl, 0, 0, 0);
        let control = keyboard.press(KEY_A, now).unwrap();
        assert_eq!(control.text, "\u{1}");
        assert!(control.mods.ctrl);
        // A key that types nothing has its keysym.
        keyboard.modifiers(0, 0, 0, 0);
        let left = keyboard.press(KEY_LEFT, now).unwrap();
        assert_eq!((left.text.as_str(), left.sym), ("", sym::KEY_Left));
    }

    #[test]
    fn a_keys_latin_letter_is_found_on_a_layout_that_is_not_latin() {
        // Greek alone: the letters are where the American layout has
        // them.
        let mut greek = keyboard("gr", "");
        let pressed = greek.press(KEY_T, Instant::now()).unwrap();
        assert_eq!((pressed.text.as_str(), pressed.latin), ("τ", Some('t')));
        // French: A is where the American layout has Q, and the key's
        // own letter is what counts.
        let mut french = keyboard("fr", "");
        let pressed = french.press(16, Instant::now()).unwrap();
        assert_eq!((pressed.text.as_str(), pressed.latin), ("a", Some('a')));
    }

    #[test]
    fn a_dead_key_puts_its_accent_on_the_next_letter() {
        let mut keyboard = keyboard("us", "intl");
        let now = Instant::now();
        // The grave key of the international layout is dead.
        assert_eq!(keyboard.press(KEY_GRAVE, now), None);
        // Shift on the way does not use the accent up.
        assert_eq!(keyboard.press(KEY_LEFTSHIFT, now).unwrap().text, "");
        assert_eq!(keyboard.press(KEY_E, now).unwrap().text, "è");
        assert_eq!(keyboard.press(KEY_E, now).unwrap().text, "e");
        // Twice, it types the accent itself.
        assert_eq!(keyboard.press(KEY_GRAVE, now), None);
        assert_eq!(keyboard.press(KEY_GRAVE, now).unwrap().text, "`");
        // A letter it does not go on comes after it.
        assert_eq!(keyboard.press(KEY_GRAVE, now), None);
        assert_eq!(keyboard.press(KEY_T, now).unwrap().text, "`t");
    }

    #[test]
    fn a_held_key_repeats_at_the_rate_named_until_it_goes_up() {
        let mut keyboard = keyboard("us", "");
        keyboard.repeat(20, 300);
        let start = Instant::now();
        keyboard.press(KEY_A, start).unwrap();
        assert_eq!(keyboard.due(), Some(start + Duration::from_millis(300)));
        assert_eq!(keyboard.repeated(start + Duration::from_millis(299)), None);
        let again = keyboard.repeated(start + Duration::from_millis(300)).unwrap();
        assert_eq!(again.text, "a");
        assert_eq!(keyboard.due(), Some(start + Duration::from_millis(350)));
        // Another key's release changes nothing; its own ends it.
        keyboard.release(KEY_E);
        assert!(keyboard.due().is_some());
        keyboard.release(KEY_A);
        assert_eq!(keyboard.due(), None);
        // Shift does not repeat, and a rate of 0 is no repeating.
        keyboard.press(KEY_LEFTSHIFT, start);
        assert_eq!(keyboard.due(), None);
        keyboard.repeat(0, 300);
        keyboard.press(KEY_A, start);
        assert_eq!(keyboard.due(), None);
    }

    #[test]
    fn a_file_that_is_no_layout_is_refused_and_the_layout_stays() {
        let mut keyboard = keyboard("us", "");
        let mut file =
            sysapi::memory::MemoryFile::new().unwrap().into_fd().map(std::fs::File::from).unwrap();
        file.write_all(b"not a layout\0").unwrap();
        assert!(keyboard.layout(file.into(), 13).is_err());
        assert_eq!(keyboard.press(KEY_A, Instant::now()).unwrap().text, "a");
    }
}
