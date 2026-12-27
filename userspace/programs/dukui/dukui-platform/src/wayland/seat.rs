// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard: what the person's layout makes of each key, the
//! modifiers held, and the key that repeats while it is held.
//!
//! The window server sends a key by its place on the keyboard
//! (`wl_keyboard.key`) and the layout to read it by as xkbcommon's
//! text (`wl_keyboard.keymap`), which is read here with libxkbcommon.
//! Wayland leaves repeating a held key to the program: it is pressed
//! again here, at the rate `wl_keyboard.repeat_info` names, after its
//! delay, until it goes up or the window loses the keyboard.
//!
//! A key's time is the one `zwp_input_timestamps_v1` told in
//! nanoseconds when the window server offers it, and else the
//! milliseconds of the key's own event.

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_callback, wl_keyboard};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::input_timestamps::zv1::client::zwp_input_timestamps_v1;
use xkbcommon::xkb;
use xkbcommon::xkb::keysyms as sym;

use super::Told;
use super::primary::Input;
use crate::keys::{PRINTING, print_of};
use crate::{Event, Key, KeyEvent, KeyPrints, Modifiers, Named, WindowId};

/// The most a layout's text is: xkeyboard-config's largest are a tenth
/// of this.
const LAYOUT_MOST: u32 = 1 << 20;

/// How much later than a key's place among the input layer's events its
/// number in xkbcommon's layouts is.
const XKB_FROM_EVDEV: u32 = 8;

/// How many times a second a held key repeats, and how long it is held
/// before the first, until the window server says.
const REPEAT_RATE: u32 = 25;
const REPEAT_DELAY: Duration = Duration::from_millis(600);

/// The named key the keysym `keysym` is, if it is one.
fn named_of(keysym: u32) -> Option<Named> {
    Some(match keysym {
        sym::KEY_Return | sym::KEY_KP_Enter | sym::KEY_ISO_Enter => Named::Enter,
        sym::KEY_Tab | sym::KEY_ISO_Left_Tab | sym::KEY_KP_Tab => Named::Tab,
        sym::KEY_space => Named::Space,
        sym::KEY_BackSpace => Named::Backspace,
        sym::KEY_Delete | sym::KEY_KP_Delete => Named::Delete,
        sym::KEY_Escape => Named::Escape,
        sym::KEY_Left | sym::KEY_KP_Left => Named::Left,
        sym::KEY_Right | sym::KEY_KP_Right => Named::Right,
        sym::KEY_Up | sym::KEY_KP_Up => Named::Up,
        sym::KEY_Down | sym::KEY_KP_Down => Named::Down,
        sym::KEY_Home | sym::KEY_KP_Home => Named::Home,
        sym::KEY_End | sym::KEY_KP_End => Named::End,
        sym::KEY_Page_Up | sym::KEY_KP_Page_Up => Named::PageUp,
        sym::KEY_Page_Down | sym::KEY_KP_Page_Down => Named::PageDown,
        sym::KEY_Insert | sym::KEY_KP_Insert => Named::Insert,
        sym::KEY_Menu => Named::ContextMenu,
        sym::KEY_F1..=sym::KEY_F24 => Named::F(u8::try_from(keysym - sym::KEY_F1 + 1).ok()?),
        sym::KEY_Shift_L | sym::KEY_Shift_R => Named::Shift,
        sym::KEY_Control_L | sym::KEY_Control_R => Named::Control,
        sym::KEY_Alt_L | sym::KEY_Alt_R | sym::KEY_Meta_L | sym::KEY_Meta_R => Named::Alt,
        sym::KEY_ISO_Level3_Shift => Named::AltGraph,
        sym::KEY_Super_L | sym::KEY_Super_R => Named::Super,
        sym::KEY_Caps_Lock => Named::CapsLock,
        sym::KEY_Num_Lock => Named::NumLock,
        sym::KEY_Print => Named::PrintScreen,
        sym::KEY_Pause | sym::KEY_Break => Named::Pause,
        _ => return None,
    })
}

/// What a key with the keysym `keysym` means: a named key, or the
/// character the keysym is, or neither.
pub(super) fn key_of(keysym: u32) -> Key {
    if let Some(named) = named_of(keysym) {
        return Key::Named(named);
    }
    let character = char::from_u32(xkb::keysym_to_utf32(xkb::Keysym::new(keysym)));
    match character.filter(|character| *character != '\0' && !character.is_control()) {
        Some(character) => Key::Character(character.to_string()),
        None => Key::Other(keysym),
    }
}

/// The text a key types, from the text xkbcommon makes of it: none
/// with Control or Alt held, which make a key a shortcut's, and none
/// for what is no text, as Enter's carriage return.
fn text_of(typed: String, modifiers: Modifiers) -> Option<String> {
    let text = !modifiers.control && !modifiers.alt;
    (text && !typed.is_empty() && !typed.chars().any(char::is_control)).then_some(typed)
}

/// The key that repeats.
#[derive(Clone, Copy, Debug)]
struct Held {
    code: u32,
    /// When it went down, on the clock the loop's deadlines are on and
    /// on the window server's.
    went_down: (Instant, Duration),
    /// When it is next pressed again.
    due: Instant,
}

/// The keyboard.
pub(super) struct Keyboard {
    context: xkb::Context,
    layout: Option<(xkb::Keymap, xkb::State)>,
    /// The layout among the keymap's that types.
    group: u32,
    /// What was last told that the keys print, and of which of the keymap's
    /// layouts they were read; none for a keymap they were not read of.
    prints: KeyPrints,
    printed: Option<u32>,
    rate: u32,
    delay: Duration,
    held: Option<Held>,
    /// The keys the app was told went down and not that they came up, and
    /// when the last key did either. A key that closes a dialog may come up
    /// before another window has the keyboard, and is told then.
    down: Vec<u32>,
    last: Duration,
    /// The window that has the keyboard.
    pub(super) focus: Option<WindowId>,
    /// The window that a popup had the keyboard for as it closed, until the
    /// window server says who has it now, and the round trip that ends the
    /// wait: nothing is said of a keyboard that leaves a closed surface.
    pub(super) after_popup: Option<(WindowId, wl_callback::WlCallback)>,
    /// The time of the key event that comes next, from the window
    /// server's input timestamps.
    pub(super) time: Option<Duration>,
    /// The object the seat made, and what tells the times of its
    /// events, while the seat has a keyboard.
    pub(super) object: Option<wl_keyboard::WlKeyboard>,
    pub(super) times: Option<zwp_input_timestamps_v1::ZwpInputTimestampsV1>,
}

impl std::fmt::Debug for Keyboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyboard")
            .field("layout", &self.layout.is_some())
            .field("held", &self.held)
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

impl Default for Keyboard {
    /// A keyboard with no layout yet: its keys do nothing until the
    /// window server sends one.
    fn default() -> Keyboard {
        Keyboard {
            context: xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            layout: None,
            group: 0,
            prints: KeyPrints::new(),
            printed: None,
            rate: REPEAT_RATE,
            delay: REPEAT_DELAY,
            held: None,
            down: Vec::new(),
            last: Duration::ZERO,
            focus: None,
            after_popup: None,
            time: None,
            object: None,
            times: None,
        }
    }
}

impl Keyboard {
    /// Takes the layout the window server sent: the first `size` bytes
    /// of `file`, xkbcommon's text, which is read with the file's
    /// descriptor and not mapped.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, is larger than a layout is, or is
    /// no layout. The keyboard keeps the layout it had.
    pub(super) fn layout(&mut self, file: OwnedFd, size: u32) -> io::Result<()> {
        let invalid = |why| io::Error::new(io::ErrorKind::InvalidData, why);
        if size > LAYOUT_MOST {
            return Err(invalid("the layout is too large"));
        }
        let file = std::fs::File::from(file);
        let mut text = vec![0; size as usize];
        file.read_exact_at(&mut text, 0)?;
        // The text ends in a zero byte, as C has it.
        let end = text.iter().position(|byte| *byte == 0).unwrap_or(text.len());
        let text = String::from_utf8(text[..end].to_vec())
            .map_err(|_| invalid("the layout is not text"))?;
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        let keymap =
            xkb::Keymap::new_from_string(&self.context, text, xkb::KEYMAP_FORMAT_TEXT_V1, flags)
                .ok_or_else(|| invalid("the layout does not parse"))?;
        let mut state = xkb::State::new(&keymap);
        // The layout that types stays the one among the new keymap's, until
        // the window server says otherwise.
        state.update_mask(0, 0, 0, 0, 0, self.group);
        self.layout = Some((keymap, state));
        self.printed = None;
        self.held = None;
        Ok(())
    }

    /// Takes how fast a held key repeats: `rate` times a second, after
    /// `delay` milliseconds; a rate of 0 is no repeating.
    pub(super) fn repeat_info(&mut self, rate: i32, delay: i32) {
        self.rate = u32::try_from(rate).unwrap_or(0);
        self.delay = Duration::from_millis(u64::try_from(delay).unwrap_or(0));
        if self.rate == 0 {
            self.held = None;
        }
    }

    /// Takes the modifiers and the layout the window server says are
    /// on.
    pub(super) fn modifiers(&mut self, held: u32, latched: u32, locked: u32, layout: u32) {
        self.group = layout;
        if let Some((_, state)) = &mut self.layout {
            state.update_mask(held, latched, locked, 0, 0, layout);
        }
    }

    /// What the layout that types prints on each key, if it differs from
    /// what was last given. It is asked at every modifier, so the keymap is
    /// read only for a layout it was not read for last.
    pub(super) fn new_prints(&mut self) -> Option<KeyPrints> {
        let (keymap, state) = self.layout.as_ref()?;
        let group = state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE);
        if self.printed.replace(group) == Some(group) {
            return None;
        }
        let prints: KeyPrints = PRINTING
            .into_iter()
            .flatten()
            .filter_map(|code| {
                let key = xkb::Keycode::new(code + XKB_FROM_EVDEV);
                let keysym = *keymap.key_get_syms_by_level(key, group, 0).first()?;
                let character = char::from_u32(xkb::keysym_to_utf32(keysym));
                Some((code, print_of(keysym.raw(), character)?))
            })
            .collect();
        (prints != self.prints).then(|| {
            self.prints.clone_from(&prints);
            prints
        })
    }

    /// The modifiers held and the locks on.
    pub(super) fn held_modifiers(&self) -> Modifiers {
        let Some((_, state)) = &self.layout else { return Modifiers::default() };
        let on = |name: &str| state.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE);
        Modifiers {
            shift: on(xkb::MOD_NAME_SHIFT),
            control: on(xkb::MOD_NAME_CTRL),
            alt: on(xkb::MOD_NAME_ALT),
            logo: on(xkb::MOD_NAME_LOGO),
            alt_graph: on(xkb::MOD_NAME_ISO_LEVEL3_SHIFT),
            caps_lock: on(xkb::MOD_NAME_CAPS),
            num_lock: on(xkb::MOD_NAME_NUM),
        }
    }

    /// The event of the key at `code` for the window that has the
    /// keyboard, as the layout and the modifiers make it. None while
    /// there is no layout or no window with the keyboard.
    fn event(&self, code: u32, pressed: bool, repeat: bool, time: Duration) -> Option<KeyEvent> {
        let (_, state) = self.layout.as_ref()?;
        let key = xkb::Keycode::new(code + XKB_FROM_EVDEV);
        let modifiers = self.held_modifiers();
        let text = if pressed { text_of(state.key_get_utf8(key), modifiers) } else { None };
        Some(KeyEvent {
            window: self.focus?,
            key: key_of(state.key_get_one_sym(key).raw()),
            code,
            text,
            latin: crate::keys::us_latin(code),
            pressed,
            repeat,
            modifiers,
            time,
        })
    }

    /// The key at `code` went down or up at `time` on the window
    /// server's clock, which is `now` on the loop's. A key that goes
    /// down and repeats is the one that repeats from then on.
    pub(super) fn key(
        &mut self,
        code: u32,
        pressed: bool,
        time: Duration,
        now: Instant,
    ) -> Option<KeyEvent> {
        let event = self.event(code, pressed, false, time)?;
        self.last = time;
        self.down.retain(|down| *down != code);
        if !pressed {
            if self.held.is_some_and(|held| held.code == code) {
                self.held = None;
            }
            return Some(event);
        }
        self.down.push(code);
        let (keymap, _) = self.layout.as_ref()?;
        let repeats = keymap.key_repeats(xkb::Keycode::new(code + XKB_FROM_EVDEV));
        self.held = (repeats && self.rate > 0).then(|| Held {
            code,
            went_down: (now, time),
            due: now + self.delay,
        });
        Some(event)
    }

    /// The held key pressed again, if it is due at `now`.
    pub(super) fn repeated(&mut self, now: Instant) -> Option<KeyEvent> {
        let held = self.held.as_mut().filter(|held| held.due <= now)?;
        let between = Duration::from_secs(1) / self.rate.max(1);
        // A program that was kept from its keys does not make up for
        // the presses it missed.
        held.due = (held.due + between).max(now);
        let (code, (began, time)) = (held.code, held.went_down);
        self.event(code, true, true, time + now.saturating_duration_since(began))
    }

    /// The keyboard is another window's, or none's: nothing repeats.
    pub(super) fn left(&mut self) {
        self.held = None;
        self.focus = None;
        self.after_popup = None;
    }

    /// The keys that came up while no window had the keyboard, for the
    /// window that has it now, with the keys `still` held.
    fn came_up(&mut self, still: &[u32]) -> Vec<KeyEvent> {
        let (down, up) = self.down.drain(..).partition(|code| still.contains(code));
        self.down = down;
        let up: Vec<u32> = up;
        up.into_iter().filter_map(|code| self.event(code, false, false, self.last)).collect()
    }

    /// When the held key is next pressed again.
    pub(super) fn due(&self) -> Option<Instant> {
        self.held.map(|held| held.due)
    }
}

impl Told {
    /// Presses the held key again if it is due at `now`.
    pub(super) fn repeat_key(&mut self, now: Instant) {
        if let Some(event) = self.keyboard.repeated(now) {
            self.events.push_back(Event::Key(event));
        }
    }
}

/// What a keyboard or a pointer's input timestamps object tells the
/// time of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Device {
    Keyboard,
    Pointer,
}

impl Dispatch<zwp_input_timestamps_v1::ZwpInputTimestampsV1, Device> for Told {
    fn event(
        told: &mut Told,
        _times: &zwp_input_timestamps_v1::ZwpInputTimestampsV1,
        event: zwp_input_timestamps_v1::Event,
        device: &Device,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let zwp_input_timestamps_v1::Event::Timestamp { tv_sec_hi, tv_sec_lo, tv_nsec } = event
        else {
            return;
        };
        let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
        let time = Duration::new(seconds, tv_nsec.min(999_999_999));
        match device {
            Device::Keyboard => told.keyboard.time = Some(time),
            Device::Pointer => told.pointer.time = Some(time),
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Told {
    fn event(
        told: &mut Told,
        _keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                // A layout that does not read is left as it is: the
                // keyboard keeps the one it had, and with none its keys
                // do nothing, which no event can say better.
                let _ = told.keyboard.layout(fd, size);
                told.tell_prints();
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                told.keyboard.repeat_info(rate, delay);
            }
            wl_keyboard::Event::Enter { surface, keys, .. } => {
                let window = surface.data::<WindowId>().copied();
                // One that closed meanwhile has it no more.
                if let Some(window) = window.filter(|window| told.windows.contains_key(window)) {
                    let (keys, _) = keys.as_chunks();
                    let held: Vec<u32> = keys.iter().copied().map(u32::from_ne_bytes).collect();
                    told.keyboard_entered(window, &held);
                }
            }
            wl_keyboard::Event::Leave { .. } => told.lose_keyboard(),
            wl_keyboard::Event::Key { serial, key, state, time } => {
                let time = told.keyboard.time.take().unwrap_or(Duration::from_millis(time.into()));
                let pressed = state == WEnum::Value(wl_keyboard::KeyState::Pressed);
                told.note_input(serial, Input::Key(key), pressed);
                if let Some(event) = told.keyboard.key(key, pressed, time, Instant::now()) {
                    told.events.push_back(Event::Key(event));
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                told.keyboard.modifiers(mods_depressed, mods_latched, mods_locked, group);
                told.tell_prints();
            }
            _ => {}
        }
    }
}

impl Told {
    /// Tells what the keys print, after the keymap or the layout among its
    /// ones changed it.
    fn tell_prints(&mut self) {
        if let Some(prints) = self.keyboard.new_prints() {
            self.events.push_back(Event::KeyPrints(prints));
        }
    }

    /// The window `window` closes, and with it goes the keyboard if it has
    /// it: from a popup to its parent, which it returns, unless the window
    /// server gives it to another program's window. A round trip that begins
    /// after `window` is gone tells ([`Keyboard::after_popup`]).
    pub(super) fn close_with_keyboard(&mut self, window: WindowId) -> Option<WindowId> {
        let waits = self.keyboard.after_popup.as_ref().is_some_and(|(parent, _)| *parent == window);
        if self.keyboard.focus != Some(window) && !waits {
            return None;
        }
        self.keyboard.left();
        self.popup_parent(window)
    }

    /// The window server answered `asked`. If a popup closed with the
    /// keyboard before it and no window of the app's was given it since, it
    /// left the app.
    pub(super) fn keyboard_settled(&mut self, asked: &wl_callback::WlCallback) {
        let after = &mut self.keyboard.after_popup;
        if after.as_ref().is_some_and(|(_, last)| last == asked) {
            let window = after.take().map(|(window, _)| window);
            self.keyboard.down.clear();
            self.events.extend(window.map(|window| Event::Focus { window, focused: false }));
        }
    }

    /// The window server gave the window `window` the keyboard, with the
    /// keys `held` down. A popup's parent that still waits to hear where the
    /// keyboard went, and is another window, lost it.
    fn keyboard_entered(&mut self, window: WindowId, held: &[u32]) {
        let waiting = self.keyboard.after_popup.as_ref().map(|(parent, _)| *parent);
        if let Some(parent) = waiting.filter(|parent| *parent != window) {
            self.events.push_back(Event::Focus { window: parent, focused: false });
        }
        self.keyboard.left();
        self.keyboard.focus = Some(window);
        self.events.push_back(Event::Focus { window, focused: true });
        self.events.extend(self.keyboard.came_up(held).into_iter().map(Event::Key));
    }

    /// The window that had the keyboard has it no more. If that was a popup
    /// that closed meanwhile, its parent still waits to hear who has it.
    pub(super) fn lose_keyboard(&mut self) {
        self.primary.keyboard_left();
        if let Some(window) = self.keyboard.focus {
            self.events.push_back(Event::Focus { window, focused: false });
            self.keyboard.left();
            // The window lets go of every key as it loses the keyboard.
            self.keyboard.down.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    use sysapi::memory::MemoryFile;

    use super::super::Settles;
    use super::*;

    const KEY_ESC: u32 = 1;
    const KEY_A: u32 = 30;
    const KEY_E: u32 = 18;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_LEFT: u32 = 105;
    const KEY_ENTER: u32 = 28;
    const KEY_SPACE: u32 = 57;
    const WINDOW: WindowId = WindowId(1);
    const STARTED: Duration = Duration::from_secs(1000);

    /// A keyboard with the layout `layout` of xkeyboard-config, sent as
    /// the window server sends it, which has the keyboard for `WINDOW`.
    fn keyboard(layout: &str, variant: &str) -> Keyboard {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        let keymap = xkb::Keymap::new_from_names(&context, "", "", layout, variant, None, flags)
            .expect("xkeyboard-config has the layout");
        let mut text = keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1).into_bytes();
        text.push(0);
        let memory = MemoryFile::new().unwrap().into_fd().unwrap();
        let mut file = std::fs::File::from(memory);
        file.write_all(&text).unwrap();
        let mut keyboard = Keyboard::default();
        keyboard.layout(file.into(), u32::try_from(text.len()).unwrap()).unwrap();
        keyboard.focus = Some(WINDOW);
        keyboard
    }

    /// The bit of the modifier `name` in `keyboard`'s layout.
    fn bit(keyboard: &Keyboard, name: &str) -> u32 {
        1 << keyboard.layout.as_ref().unwrap().0.mod_get_index(name)
    }

    fn press(keyboard: &mut Keyboard, code: u32, now: Instant) -> KeyEvent {
        keyboard.key(code, true, STARTED, now).unwrap()
    }

    /// Round trips that no window server answers.
    fn round_trips<const N: usize>() -> [wl_callback::WlCallback; N] {
        let (ours, _) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(ours).unwrap();
        let handle = connection.new_event_queue::<Told>().handle();
        std::array::from_fn(|_| connection.display().sync(&handle, Settles))
    }

    #[test]
    fn what_the_keys_print_is_the_layouts_and_is_told_once_per_change() {
        let mut german = keyboard("de", "");
        let prints = german.new_prints().expect("a first layout is news");
        // The key a US keyboard prints Y on, an umlaut, and the dead accent
        // above the left hand.
        let at = |code| prints.get(&code).copied();
        assert_eq!((at(21), at(39), at(41)), (Some('z'), Some('ö'), Some('^')));
        assert_eq!(at(KEY_SPACE), None);
        assert_eq!(german.new_prints(), None, "nothing changed");
        let french = keyboard("fr", "").new_prints().expect("a first layout is news");
        assert_eq!((french.get(&17), french.get(&16)), (Some(&'z'), Some(&'a')));
    }

    #[test]
    fn the_layout_that_types_among_two_decides_what_the_keys_print() {
        let mut both = keyboard("us,de", "");
        assert_eq!(both.new_prints().and_then(|prints| prints.get(&21).copied()), Some('y'));
        both.modifiers(1, 0, 0, 0);
        assert_eq!(both.new_prints(), None, "Shift is no other layout");
        both.modifiers(0, 0, 0, 1);
        assert_eq!(both.new_prints().and_then(|prints| prints.get(&21).copied()), Some('z'));
    }

    #[test]
    fn a_popup_that_closes_with_the_keyboard_took_it_from_its_window_unless_that_is_given_it() {
        let [submenu, menu] = round_trips();
        let mut told = Told::default();
        told.keyboard.after_popup = Some((WINDOW, menu.clone()));
        told.keyboard_settled(&submenu);
        assert!(told.events.is_empty(), "the menu closed after it");
        told.keyboard_settled(&menu);
        assert_eq!(told.events, [Event::Focus { window: WINDOW, focused: false }]);

        told.events.clear();
        told.keyboard.after_popup = Some((WINDOW, menu.clone()));
        told.keyboard.left();
        told.keyboard_settled(&menu);
        assert!(told.events.is_empty(), "it has the keyboard again");
    }

    #[test]
    fn a_keyboard_that_leaves_a_popup_that_closed_is_not_yet_its_window_s_nor_another_s() {
        let [menu] = round_trips();
        let mut told = Told::default();
        told.keyboard.after_popup = Some((WINDOW, menu.clone()));
        told.lose_keyboard();
        assert!(told.events.is_empty(), "who has it is not said");
        told.keyboard_settled(&menu);
        assert_eq!(told.events, [Event::Focus { window: WINDOW, focused: false }]);
    }

    #[test]
    fn a_key_that_comes_up_as_its_dialog_closes_is_up_for_the_window_that_has_the_keyboard_next() {
        let (dialog, now) = (WindowId(2), Instant::now());
        let mut told = Told { keyboard: keyboard("us", ""), ..Told::default() };
        told.keyboard_entered(dialog, &[]);
        press(&mut told.keyboard, KEY_ESC, now);
        press(&mut told.keyboard, KEY_A, now);
        assert_eq!(told.close_with_keyboard(dialog), None, "a dialog is no popup");
        let up = told.keyboard.key(KEY_ESC, false, STARTED, now);
        assert_eq!(up, None, "nobody has the keyboard");

        told.events.clear();
        told.keyboard_entered(WINDOW, &[KEY_A]);
        let [Event::Focus { window: WINDOW, focused: true }, Event::Key(up)] =
            told.events.make_contiguous()
        else {
            panic!("only Escape came up: {:?}", told.events);
        };
        assert_eq!((up.window, up.code, up.pressed), (WINDOW, KEY_ESC, false));
    }

    #[test]
    fn a_window_that_loses_the_keyboard_lets_go_of_its_keys_and_the_next_hears_of_none() {
        let mut told = Told { keyboard: keyboard("us", ""), ..Told::default() };
        press(&mut told.keyboard, KEY_A, Instant::now());
        told.lose_keyboard();
        told.events.clear();
        told.keyboard_entered(WINDOW, &[]);
        assert_eq!(told.events, [Event::Focus { window: WINDOW, focused: true }]);
    }

    #[test]
    fn a_popup_s_parent_hears_it_lost_the_keyboard_that_another_of_the_app_s_windows_got() {
        let [menu, _] = round_trips();
        let other = WindowId(WINDOW.0 + 1);
        let gained = |window| Event::Focus { window, focused: true };
        let mut told = Told::default();
        told.keyboard.after_popup = Some((WINDOW, menu.clone()));
        told.keyboard_entered(other, &[]);
        told.keyboard_settled(&menu);
        assert_eq!(told.events, [Event::Focus { window: WINDOW, focused: false }, gained(other)]);

        told.events.clear();
        told.keyboard.after_popup = Some((WINDOW, menu));
        told.keyboard_entered(WINDOW, &[]);
        assert_eq!(told.events, [gained(WINDOW)]);
    }

    #[test]
    fn a_keysym_is_a_named_key_a_character_or_neither() {
        assert_eq!(key_of(sym::KEY_Return), Key::Named(Named::Enter));
        assert_eq!(key_of(sym::KEY_KP_Enter), Key::Named(Named::Enter));
        assert_eq!(key_of(sym::KEY_ISO_Left_Tab), Key::Named(Named::Tab));
        assert_eq!(key_of(sym::KEY_space), Key::Named(Named::Space));
        assert_eq!(key_of(sym::KEY_Page_Up), Key::Named(Named::PageUp));
        assert_eq!(key_of(sym::KEY_KP_Down), Key::Named(Named::Down));
        assert_eq!(key_of(sym::KEY_Menu), Key::Named(Named::ContextMenu));
        assert_eq!(key_of(sym::KEY_Break), Key::Named(Named::Pause));
        assert_eq!(key_of(sym::KEY_Super_R), Key::Named(Named::Super));
        assert_eq!(key_of(sym::KEY_ISO_Level3_Shift), Key::Named(Named::AltGraph));
        assert_eq!(key_of(sym::KEY_a), Key::Character("a".into()));
        assert_eq!(key_of(sym::KEY_A), Key::Character("A".into()));
        assert_eq!(key_of(sym::KEY_eacute), Key::Character("é".into()));
        assert_eq!(key_of(sym::KEY_EuroSign), Key::Character("€".into()));
        // A keypad digit types the digit, and a dead key none.
        assert_eq!(key_of(sym::KEY_KP_1), Key::Character("1".into()));
        assert_eq!(key_of(sym::KEY_dead_acute), Key::Other(sym::KEY_dead_acute));
        assert_eq!(key_of(sym::KEY_XF86AudioMute), Key::Other(sym::KEY_XF86AudioMute));
    }

    #[test]
    fn the_function_keys_are_numbered_from_one() {
        assert_eq!(key_of(sym::KEY_F1), Key::Named(Named::F(1)));
        assert_eq!(key_of(sym::KEY_F12), Key::Named(Named::F(12)));
        assert_eq!(key_of(sym::KEY_F24), Key::Named(Named::F(24)));
        assert_eq!(key_of(sym::KEY_F24 + 1), Key::Other(sym::KEY_F24 + 1));
    }

    #[test]
    fn text_is_none_with_control_or_alt_held_and_none_for_what_is_no_text() {
        let none = Modifiers::default();
        assert_eq!(text_of("a".into(), none).as_deref(), Some("a"));
        assert_eq!(text_of(" ".into(), none).as_deref(), Some(" "));
        assert_eq!(text_of("\r".into(), none), None);
        assert_eq!(text_of(String::new(), none), None);
        assert_eq!(text_of("a".into(), Modifiers { control: true, ..none }), None);
        assert_eq!(text_of("a".into(), Modifiers { alt: true, ..none }), None);
        assert_eq!(
            text_of("€".into(), Modifiers { alt_graph: true, ..none }).as_deref(),
            Some("€")
        );
        assert_eq!(text_of("A".into(), Modifiers { shift: true, ..none }).as_deref(), Some("A"));
    }

    #[test]
    fn a_key_is_read_by_the_layout_with_the_modifiers_that_are_on() {
        let mut keyboard = keyboard("us", "");
        let now = Instant::now();
        let plain = press(&mut keyboard, KEY_A, now);
        assert_eq!(plain.key, Key::Character("a".into()));
        assert_eq!((plain.text.as_deref(), plain.code, plain.window), (Some("a"), KEY_A, WINDOW));
        assert!(plain.pressed && !plain.repeat);
        assert_eq!(plain.time, STARTED);
        assert_eq!(plain.modifiers, Modifiers::default());
        let shift = bit(&keyboard, xkb::MOD_NAME_SHIFT);
        keyboard.modifiers(shift, 0, 0, 0);
        let capital = press(&mut keyboard, KEY_A, now);
        assert_eq!((capital.key, capital.text.as_deref()), (Key::Character("A".into()), Some("A")));
        assert!(capital.modifiers.shift && !capital.modifiers.control);
        // Control keeps the key's character and types no text.
        let control = bit(&keyboard, xkb::MOD_NAME_CTRL);
        keyboard.modifiers(control, 0, 0, 0);
        let shortcut = press(&mut keyboard, KEY_A, now);
        assert_eq!((shortcut.key, shortcut.text), (Key::Character("a".into()), None));
        assert!(shortcut.modifiers.control);
        // Alt too.
        let alt = bit(&keyboard, xkb::MOD_NAME_ALT);
        keyboard.modifiers(alt, 0, 0, 0);
        let shortcut = press(&mut keyboard, KEY_A, now);
        assert_eq!((shortcut.text, shortcut.modifiers.alt), (None, true));
        // A lock is on until it is not.
        let caps = bit(&keyboard, xkb::MOD_NAME_CAPS);
        keyboard.modifiers(0, 0, caps, 0);
        let locked = press(&mut keyboard, KEY_A, now);
        assert_eq!((locked.text.as_deref(), locked.modifiers.caps_lock), (Some("A"), true));
        keyboard.modifiers(0, 0, 0, 0);
        assert!(!keyboard.held_modifiers().caps_lock);
    }

    #[test]
    fn a_key_that_names_no_character_is_named_and_a_release_types_nothing() {
        let mut keyboard = keyboard("us", "");
        let now = Instant::now();
        let left = press(&mut keyboard, KEY_LEFT, now);
        assert_eq!((left.key, left.text), (Key::Named(Named::Left), None));
        let enter = press(&mut keyboard, KEY_ENTER, now);
        assert_eq!((enter.key, enter.text), (Key::Named(Named::Enter), None));
        let space = press(&mut keyboard, KEY_SPACE, now);
        assert_eq!((space.key, space.text.as_deref()), (Key::Named(Named::Space), Some(" ")));
        let up = keyboard.key(KEY_A, false, STARTED, now).unwrap();
        assert_eq!((up.pressed, up.text), (false, None));
        assert_eq!(press(&mut keyboard, KEY_LEFTSHIFT, now).key, Key::Named(Named::Shift));
    }

    #[test]
    fn a_layout_other_than_american_makes_its_own_characters() {
        let mut french = keyboard("fr", "");
        assert_eq!(press(&mut french, 16, Instant::now()).key, Key::Character("a".into()));
        let mut greek = keyboard("gr", "");
        let tau = press(&mut greek, 20, Instant::now());
        assert_eq!((tau.key, tau.text.as_deref()), (Key::Character("τ".into()), Some("τ")));
        // A dead key names no character.
        let mut international = keyboard("us", "intl");
        assert_eq!(
            press(&mut international, 41, Instant::now()).key,
            Key::Other(sym::KEY_dead_grave)
        );
    }

    #[test]
    fn a_dead_key_of_the_layout_is_told_as_its_accent_with_no_text() {
        let mut international = keyboard("us", "intl");
        let grave = press(&mut international, 41, Instant::now());
        assert_eq!((grave.dead(), grave.text), (Some(keymap::Dead::Grave), None));
        let letter = press(&mut international, KEY_A, Instant::now());
        assert_eq!((letter.dead(), letter.text.as_deref()), (None, Some("a")));
    }

    #[test]
    fn a_held_key_repeats_at_the_rate_named_until_it_goes_up() {
        let mut keyboard = keyboard("us", "");
        keyboard.repeat_info(20, 300);
        let start = Instant::now();
        press(&mut keyboard, KEY_A, start);
        assert_eq!(keyboard.due(), Some(start + Duration::from_millis(300)));
        assert_eq!(keyboard.repeated(start + Duration::from_millis(299)), None);
        let again = keyboard.repeated(start + Duration::from_millis(300)).unwrap();
        assert_eq!((again.text.as_deref(), again.pressed, again.repeat), (Some("a"), true, true));
        assert_eq!(again.time, STARTED + Duration::from_millis(300));
        assert_eq!(keyboard.due(), Some(start + Duration::from_millis(350)));
        let third = keyboard.repeated(start + Duration::from_millis(350)).unwrap();
        assert_eq!(third.time, STARTED + Duration::from_millis(350));
        // Another key's release changes nothing; its own ends it.
        keyboard.key(KEY_E, false, STARTED, start);
        assert!(keyboard.due().is_some());
        keyboard.key(KEY_A, false, STARTED, start);
        assert_eq!(keyboard.due(), None);
        assert_eq!(keyboard.repeated(start + Duration::from_secs(5)), None);
    }

    #[test]
    fn a_key_that_was_not_pressed_on_time_is_not_made_up_for() {
        let mut keyboard = keyboard("us", "");
        keyboard.repeat_info(10, 100);
        let start = Instant::now();
        press(&mut keyboard, KEY_A, start);
        let late = start + Duration::from_secs(2);
        assert!(keyboard.repeated(late).is_some());
        assert_eq!(keyboard.due(), Some(late));
        assert!(keyboard.repeated(late).is_some());
        assert_eq!(keyboard.due(), Some(late + Duration::from_millis(100)));
    }

    #[test]
    fn shift_does_not_repeat_and_a_rate_of_nothing_is_no_repeating() {
        let mut keyboard = keyboard("us", "");
        keyboard.repeat_info(20, 300);
        let start = Instant::now();
        press(&mut keyboard, KEY_LEFTSHIFT, start);
        assert_eq!(keyboard.due(), None);
        press(&mut keyboard, KEY_A, start);
        keyboard.repeat_info(0, 300);
        assert_eq!(keyboard.due(), None);
        press(&mut keyboard, KEY_A, start);
        assert_eq!(keyboard.due(), None);
    }

    #[test]
    fn a_window_that_loses_the_keyboard_repeats_nothing_and_a_key_with_no_window_is_none() {
        let mut keyboard = keyboard("us", "");
        let start = Instant::now();
        press(&mut keyboard, KEY_A, start);
        assert!(keyboard.due().is_some());
        keyboard.left();
        assert_eq!(keyboard.due(), None);
        assert_eq!(keyboard.key(KEY_A, true, STARTED, start), None);
    }

    #[test]
    fn a_file_that_is_no_layout_is_refused_and_the_layout_stays() {
        let mut keyboard = keyboard("us", "");
        let mut file = std::fs::File::from(MemoryFile::new().unwrap().into_fd().unwrap());
        file.write_all(b"not a layout\0").unwrap();
        assert!(keyboard.layout(file.into(), 13).is_err());
        assert_eq!(press(&mut keyboard, KEY_A, Instant::now()).text.as_deref(), Some("a"));
        let too_large = std::fs::File::from(MemoryFile::new().unwrap().into_fd().unwrap());
        assert!(keyboard.layout(too_large.into(), LAYOUT_MOST + 1).is_err());
    }

    #[test]
    fn a_keyboard_with_no_layout_does_nothing() {
        let mut keyboard = Keyboard { focus: Some(WINDOW), ..Keyboard::default() };
        assert_eq!(keyboard.key(KEY_A, true, STARTED, Instant::now()), None);
        assert_eq!(keyboard.held_modifiers(), Modifiers::default());
    }
}
