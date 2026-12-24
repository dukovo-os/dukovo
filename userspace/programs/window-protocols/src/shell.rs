// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_shell_v1`: the desktop, desktopd(8), and the window server
//! (ADR 1202, `protocols/dukovo-shell-v1.xml`): the desktop's panels, the
//! windows, the keys that are the desktop's, the pictures behind the
//! windows, and starting programs. The window server offers the global
//! on the desktop's own connection alone.

use wayland_backend::protocol::ArgumentType::{Fd, Int, NewId, Object, Str, Uint};
use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::{WL_DATA_SOURCE, WL_OUTPUT, WL_SURFACE, XDG_POPUP};

/// How many bytes the ID of a launcher or of a task, and what a window's
/// `identity` names, have at the most.
pub const ID_MOST: usize = 256;

/// How many bytes the name of a surface has at the most.
pub const NAME_MOST: usize = 64;

/// The most bytes that `say` takes, which is what the screen reader is told
/// of a text at once.
pub const SAID_MOST: usize = 512;

/// How many bytes a window's title has at the most.
pub const TITLE_MOST: usize = 1024;

/// How many windows desktopd keeps in its list at the most: more than
/// anyone finds one in, so that a program that opens them without end
/// costs the desktop little.
pub const WINDOWS_MOST: usize = 4096;

/// The longest side of a surface, in logical pixels.
pub const LENGTH_MOST: u32 = 16384;

/// All of a glass's blur, in the thousandths that `set_blur` counts.
pub const BLUR_WHOLE: u32 = 1000;

/// How long a picture takes at the most to come in the place of
/// another, in milliseconds.
pub const FADE_MOST_MS: u32 = 1000;

/// The desktop that stands for all of a screen's, in `set_wallpaper`.
pub const EVERY_DESKTOP: u32 = u32::MAX;

/// A screen, by the number of the desktop's own `wl_output` for it, which
/// names it while it stays plugged in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScreenId(pub u32);

/// A request or an event that makes `makes` and names objects of
/// `names`.
const fn about(
    name: &'static str,
    signature: &'static [ArgumentType],
    makes: Option<&'static Interface>,
    names: &'static [&'static Interface],
) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor: false,
        child_interface: makes,
        arg_interfaces: names,
    }
}

const fn message(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    about(name, signature, None, &[])
}

/// The request `destroy`, the first of each of the interfaces.
const DESTROY_MESSAGE: MessageDesc = MessageDesc { is_destructor: true, ..message("destroy", &[]) };

/// The number of `destroy` among the requests of each interface.
pub const DESTROY: u16 = 0;

/// `dukovo_shell_manager_v1`: the global the desktop binds.
pub static MANAGER: Interface = Interface {
    name: "dukovo_shell_manager_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        about(
            "get_shell_surface",
            &[NewId, Object(AllowNull::No), Object(AllowNull::No), Uint, Str(AllowNull::No)],
            Some(&SURFACE),
            &[&WL_SURFACE, &WL_OUTPUT],
        ),
        about("get_windows", &[NewId], Some(&WINDOWS), &[]),
        about("get_keys", &[NewId], Some(&KEYS), &[]),
        about(
            "set_wallpaper",
            &[Object(AllowNull::No), Uint, Fd, Uint, Uint, Uint, Uint],
            None,
            &[&WL_OUTPUT],
        ),
        message("launch", &[Uint, Str(AllowNull::No), Str(AllowNull::No), Uint, Uint]),
        message("pong", &[Uint]),
        message("say", &[Str(AllowNull::No)]),
        message("run", &[Uint, Fd, Str(AllowNull::No), Uint, Uint, Uint]),
        message("read_copy", &[Uint, Uint, Fd]),
        about("offer_copy", &[Object(AllowNull::No), Uint, Uint], None, &[&WL_DATA_SOURCE]),
        about("paste", &[Object(AllowNull::No), Uint], None, &[&WL_DATA_SOURCE]),
    ],
    events: &[
        message("ping", &[Uint]),
        message("session", &[Uint]),
        message("launched", &[Uint]),
        message("not_launched", &[Uint, Str(AllowNull::No)]),
        message("copy", &[Uint, Uint, Str(AllowNull::No), Uint]),
        message("pasted", &[Uint]),
        message("caret", &[Int, Int, Uint, Uint]),
    ],
    c_ptr: None,
};

/// `dukovo_shell_surface_v1`: a panel of the desktop's on a screen.
pub static SURFACE: Interface = Interface {
    name: "dukovo_shell_surface_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        message("set_size", &[Uint, Uint]),
        message("set_anchor", &[Uint]),
        message("set_margin", &[Int, Int, Int, Int]),
        message("set_reserve", &[Uint]),
        message("set_keyboard", &[Uint]),
        message("set_backdrop", &[Uint]),
        message("set_dismiss", &[Uint]),
        message("take_keyboard", &[Uint]),
        message("leave_keyboard", &[]),
        about("get_popup", &[Object(AllowNull::No)], None, &[&XDG_POPUP]),
        message("ack_configure", &[Uint]),
        message("set_blur", &[Uint]),
        message("set_auto_hide", &[Uint]),
    ],
    events: &[
        message("configure", &[Uint, Uint, Uint]),
        message("suspended", &[Uint]),
        message("dismissed", &[]),
        message("closed", &[]),
    ],
    c_ptr: None,
};

/// `dukovo_shell_windows_v1`: the windows of the session.
pub static WINDOWS: Interface = Interface {
    name: "dukovo_shell_windows_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        message("clear", &[Uint]),
        about("show_desktop", &[Object(AllowNull::No), Uint, Uint], None, &[&WL_OUTPUT]),
    ],
    events: &[
        about("window", &[NewId], Some(&WINDOW), &[]),
        about("desktops", &[Object(AllowNull::No), Uint, Uint], None, &[&WL_OUTPUT]),
        message("done", &[]),
    ],
    c_ptr: None,
};

/// `dukovo_shell_window_v1`: one of them.
pub static WINDOW: Interface = Interface {
    name: "dukovo_shell_window_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        message("activate", &[Uint]),
        message("minimize", &[]),
        message("maximize", &[Uint]),
        message("close", &[Uint]),
        about("move_to", &[Object(AllowNull::No), Uint], None, &[&WL_OUTPUT]),
        message("show_everywhere", &[Uint]),
    ],
    events: &[
        message("identity", &[Uint, Str(AllowNull::No), Uint]),
        message("title", &[Str(AllowNull::No)]),
        message("state", &[Uint]),
        about("place", &[Object(AllowNull::No), Uint, Int, Int, Uint, Uint], None, &[&WL_OUTPUT]),
        message("used", &[Uint]),
        message("closed", &[]),
    ],
    c_ptr: None,
};

/// `dukovo_shell_keys_v1`: the keys that are the desktop's own.
pub static KEYS: Interface = Interface {
    name: "dukovo_shell_keys_v1",
    version: 1,
    requests: &[DESTROY_MESSAGE],
    events: &[about("key", &[Uint, Uint, Uint, Object(AllowNull::No)], None, &[&WL_OUTPUT])],
    c_ptr: None,
};

/// The numbers of the requests, the events and the errors of the manager.
pub mod manager {
    /// The request `get_shell_surface`: id, surface, output, layer, name.
    pub const GET_SHELL_SURFACE: u16 = 1;
    /// The request `get_windows`: id.
    pub const GET_WINDOWS: u16 = 2;
    /// The request `get_keys`: id.
    pub const GET_KEYS: u16 = 3;
    /// The request `set_wallpaper`: output, desktop, picture, width, height, stride, fade_ms.
    pub const SET_WALLPAPER: u16 = 4;
    /// The request `launch`: token, launcher, task, how, serial.
    pub const LAUNCH: u16 = 5;
    /// The request `pong`: serial.
    pub const PONG: u16 = 6;
    /// The request `say`: words.
    pub const SAY: u16 = 7;
    /// The request `run`: token, command, launcher, terminal, how, serial.
    pub const RUN: u16 = 8;
    /// The request `read_copy`: copy, kind, pipe.
    pub const READ_COPY: u16 = 9;
    /// The request `offer_copy`: source, copy, serial.
    pub const OFFER_COPY: u16 = 10;
    /// The request `paste`: source, serial.
    pub const PASTE: u16 = 11;
    /// The event `ping`: serial.
    pub const PING: u16 = 0;
    /// The event `session`: state.
    pub const SESSION: u16 = 1;
    /// The event `launched`: token.
    pub const LAUNCHED: u16 = 2;
    /// The event `not_launched`: token, words.
    pub const NOT_LAUNCHED: u16 = 3;
    /// The event `copy`: state, copy, app, kinds.
    pub const COPY: u16 = 4;
    /// The event `pasted`: outcome.
    pub const PASTED: u16 = 5;
    /// The event `caret`: x, y, width, height.
    pub const CARET: u16 = 6;
    /// The error `role`.
    pub const ROLE: u32 = 0;
    /// The error `already`.
    pub const ALREADY: u32 = 1;
    /// The error `bad_layer`.
    pub const BAD_LAYER: u32 = 2;
    /// The error `bad_text`.
    pub const BAD_TEXT: u32 = 3;
    /// The error `bad_picture`.
    pub const BAD_PICTURE: u32 = 4;
}

/// The numbers of the requests, the events and the errors of a surface.
pub mod surface {
    /// The request `set_size`: width, height.
    pub const SET_SIZE: u16 = 1;
    /// The request `set_anchor`: edges.
    pub const SET_ANCHOR: u16 = 2;
    /// The request `set_margin`: top, right, bottom, left.
    pub const SET_MARGIN: u16 = 3;
    /// The request `set_reserve`: length.
    pub const SET_RESERVE: u16 = 4;
    /// The request `set_keyboard`: keyboard.
    pub const SET_KEYBOARD: u16 = 5;
    /// The request `set_backdrop`: backdrop.
    pub const SET_BACKDROP: u16 = 6;
    /// The request `set_dismiss`: dismiss.
    pub const SET_DISMISS: u16 = 7;
    /// The request `take_keyboard`: serial.
    pub const TAKE_KEYBOARD: u16 = 8;
    /// The request `leave_keyboard`.
    pub const LEAVE_KEYBOARD: u16 = 9;
    /// The request `get_popup`: popup.
    pub const GET_POPUP: u16 = 10;
    /// The request `ack_configure`: serial.
    pub const ACK_CONFIGURE: u16 = 11;
    /// The request `set_blur`: permille.
    pub const SET_BLUR: u16 = 12;
    /// The request `set_auto_hide`: hide.
    pub const SET_AUTO_HIDE: u16 = 13;
    /// The event `configure`: serial, width, height.
    pub const CONFIGURE: u16 = 0;
    /// The event `suspended`: suspended.
    pub const SUSPENDED: u16 = 1;
    /// The event `dismissed`.
    pub const DISMISSED: u16 = 2;
    /// The event `closed`.
    pub const CLOSED: u16 = 3;
    /// The error `bad_size`.
    pub const BAD_SIZE: u32 = 0;
    /// The error `bad_value`.
    pub const BAD_VALUE: u32 = 1;
    /// The error `bad_serial`.
    pub const BAD_SERIAL: u32 = 2;
    /// The error `unconfigured`.
    pub const UNCONFIGURED: u32 = 3;
    /// The error `bad_popup`.
    pub const BAD_POPUP: u32 = 4;
}

/// The numbers of the requests, the events and the errors of the list of the windows.
pub mod windows {
    /// The request `clear`: serial.
    pub const CLEAR: u16 = 1;
    /// The request `show_desktop`: output, desktop, serial.
    pub const SHOW_DESKTOP: u16 = 2;
    /// The event `window`: id.
    pub const WINDOW: u16 = 0;
    /// The event `desktops`: output, count, shown.
    pub const DESKTOPS: u16 = 1;
    /// The event `done`.
    pub const DONE: u16 = 2;
}

/// The numbers of the requests, the events and the errors of a window.
pub mod window {
    /// The request `activate`: serial.
    pub const ACTIVATE: u16 = 1;
    /// The request `minimize`.
    pub const MINIMIZE: u16 = 2;
    /// The request `maximize`: maximized.
    pub const MAXIMIZE: u16 = 3;
    /// The request `close`: serial.
    pub const CLOSE: u16 = 4;
    /// The request `move_to`: output, desktop.
    pub const MOVE_TO: u16 = 5;
    /// The request `show_everywhere`: everywhere.
    pub const SHOW_EVERYWHERE: u16 = 6;
    /// The event `identity`: kind, app, elevated.
    pub const IDENTITY: u16 = 0;
    /// The event `title`: title.
    pub const TITLE: u16 = 1;
    /// The event `state`: state.
    pub const STATE: u16 = 2;
    /// The event `place`: output, desktop, x, y, width, height.
    pub const PLACE: u16 = 3;
    /// The event `used`: order.
    pub const USED: u16 = 4;
    /// The event `closed`.
    pub const CLOSED: u16 = 5;
}

/// The numbers of the requests, the events and the errors of the keys.
pub mod keys {
    /// The event `key`: kind, number, serial, output.
    pub const KEY: u16 = 0;
}

/// The bits of the event `session`.
pub mod session {
    /// The screen is locked.
    pub const LOCKED: u32 = 1;
    /// The session has the machine's screens.
    pub const FRONT: u32 = 2;
    /// The person signed in, and the window server did not start again in a session that went on.
    pub const NEW: u32 = 4;
    /// The session signs out: told before any window is asked to close, whoever asked for it, and
    /// taken back when the sign-out is canceled.
    pub const SIGNING_OUT: u32 = 8;
}

/// What a copy can be read as, the bits of the event `copy`, of which
/// `read_copy` names one.
pub mod copied {
    /// Plain text in UTF-8.
    pub const TEXT: u32 = 1;
    /// Text with its looks, in HTML.
    pub const RICH: u32 = 2;
    /// A picture, in PNG.
    pub const PICTURE: u32 = 4;
    /// A list of files, as URIs.
    pub const FILES: u32 = 8;
}

/// The edges of a screen, the bits of `set_anchor`.
pub mod edge {
    /// The top edge.
    pub const TOP: u32 = 1;
    /// The bottom edge.
    pub const BOTTOM: u32 = 2;
    /// The left edge.
    pub const LEFT: u32 = 4;
    /// The right edge.
    pub const RIGHT: u32 = 8;
}

/// The bits of a window's `state`.
pub mod state {
    /// It has the keyboard.
    pub const ACTIVE: u32 = 1;
    /// It is minimized.
    pub const MINIMIZED: u32 = 2;
    /// It is maximized.
    pub const MAXIMIZED: u32 = 4;
    /// It fills its screen.
    pub const FULLSCREEN: u32 = 8;
    /// It lies in a zone.
    pub const SNAPPED: u32 = 16;
    /// Its contents are not to be shown.
    pub const PRIVATE: u32 = 32;
    /// It asks to be looked at.
    pub const ATTENTION: u32 = 64;
    /// It has unsaved work.
    pub const EDITED: u32 = 128;
    /// It does not answer.
    pub const STUCK: u32 = 256;
    /// It is on all desktops of its screen.
    pub const EVERYWHERE: u32 = 512;
    /// Its size is not to be changed.
    pub const FIXED: u32 = 1024;
}

/// What a surface lies over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Layer {
    /// Over the picture and under the windows.
    Background = 0,
    /// Over the windows.
    Panel = 1,
    /// Over the panels and a window that fills the screen.
    Top = 2,
}

impl Layer {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Layer> {
        match number {
            0 => Some(Layer::Background),
            1 => Some(Layer::Panel),
            2 => Some(Layer::Top),
            _ => None,
        }
    }
}

/// Whose a program that is started is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum How {
    /// As the person.
    Person = 0,
    /// As the administrator, which asks for a password.
    Administrator = 1,
    /// As the person, behind the windows and without their serial: what
    /// starts at a sign-in.
    Quiet = 2,
}

impl How {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<How> {
        match number {
            0 => Some(How::Person),
            1 => Some(How::Administrator),
            2 => Some(How::Quiet),
            _ => None,
        }
    }
}

/// Whether a surface can have the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Keyboard {
    /// It never has the keyboard.
    None = 0,
    /// It has the keyboard when it is pressed or asks.
    OnDemand = 1,
}

impl Keyboard {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Keyboard> {
        match number {
            0 => Some(Keyboard::None),
            1 => Some(Keyboard::OnDemand),
            _ => None,
        }
    }
}

/// How what lies behind a surface shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Backdrop {
    /// What lies behind shows as it is.
    None = 0,
    /// What lies behind shows blurred.
    Glass = 1,
}

impl Backdrop {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Backdrop> {
        match number {
            0 => Some(Backdrop::None),
            1 => Some(Backdrop::Glass),
            _ => None,
        }
    }
}

/// Who a window belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Belongs {
    /// A program, by the application ID it gave itself, which proves nothing.
    Program = 0,
    /// An app, by its launcher's ID.
    Launcher = 1,
}

impl Belongs {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Belongs> {
        match number {
            0 => Some(Belongs::Program),
            1 => Some(Belongs::Launcher),
            _ => None,
        }
    }
}

/// How what a program copied last is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum CopyState {
    /// There is none: its program took it back.
    #[default]
    Cleared = 0,
    /// Its program holds it.
    Held = 1,
    /// Its program holds it, and it is not to be kept.
    Hidden = 2,
    /// Its program ended, and nobody holds it.
    ProgramEnded = 3,
}

impl CopyState {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<CopyState> {
        match number {
            0 => Some(CopyState::Cleared),
            1 => Some(CopyState::Held),
            2 => Some(CopyState::Hidden),
            3 => Some(CopyState::ProgramEnded),
            _ => None,
        }
    }
}

/// What became of a paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Pasted {
    /// The window was given the press of Paste.
    Pressed = 0,
    /// The window is of a program that runs as the administrator: the copy
    /// was made, and the person pastes it.
    Elevated = 1,
    /// No window had the keyboard: the copy was made.
    NoWindow = 2,
    /// The serial was not a person's: nothing was done.
    Refused = 3,
}

impl Pasted {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Pasted> {
        match number {
            0 => Some(Pasted::Pressed),
            1 => Some(Pasted::Elevated),
            2 => Some(Pasted::NoWindow),
            3 => Some(Pasted::Refused),
            _ => None,
        }
    }
}

/// A key that is the desktop's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Key {
    /// The Super menu: Super alone, and Super+S.
    Menu = 0,
    /// The menu of the Super button: Super+X.
    OrbMenu = 1,
    /// A button of the taskbar by its number, from 1 to 9: Super and the digit.
    App = 2,
    /// A new window of a button's app by its number, from 1 to 9: Super, Shift and the digit.
    NewWindow = 3,
    /// The keyboard to the taskbar's buttons: Super+T.
    Taskbar = 4,
    /// The keyboard to the notification area: Super+B.
    Area = 5,
    /// Alt+F4 while no window has the keyboard.
    Leave = 6,
    /// The Run box: Super+R.
    Run = 7,
    /// One of the person's own, by its place in their list from 1 (`keys.own`
    /// in windowd.json(5)).
    Own = 8,
    /// Settings: Super+I.
    Settings = 9,
    /// The copies: Super+V.
    Clipboard = 10,
}

impl Key {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Key> {
        match number {
            0 => Some(Key::Menu),
            1 => Some(Key::OrbMenu),
            2 => Some(Key::App),
            3 => Some(Key::NewWindow),
            4 => Some(Key::Taskbar),
            5 => Some(Key::Area),
            6 => Some(Key::Leave),
            7 => Some(Key::Run),
            8 => Some(Key::Own),
            9 => Some(Key::Settings),
            10 => Some(Key::Clipboard),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-shell-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let manager_entries = [
            ("error.role", manager::ROLE),
            ("error.already", manager::ALREADY),
            ("error.bad_layer", manager::BAD_LAYER),
            ("error.bad_text", manager::BAD_TEXT),
            ("error.bad_picture", manager::BAD_PICTURE),
            ("layer.background", Layer::Background as u32),
            ("layer.panel", Layer::Panel as u32),
            ("layer.top", Layer::Top as u32),
            ("session.locked", session::LOCKED),
            ("session.front", session::FRONT),
            ("session.new", session::NEW),
            ("session.signing_out", session::SIGNING_OUT),
            ("how.person", How::Person as u32),
            ("how.administrator", How::Administrator as u32),
            ("how.quiet", How::Quiet as u32),
            ("copy.cleared", CopyState::Cleared as u32),
            ("copy.held", CopyState::Held as u32),
            ("copy.hidden", CopyState::Hidden as u32),
            ("copy.program_ended", CopyState::ProgramEnded as u32),
            ("copied.text", copied::TEXT),
            ("copied.rich", copied::RICH),
            ("copied.picture", copied::PICTURE),
            ("copied.files", copied::FILES),
            ("pasted.pressed", Pasted::Pressed as u32),
            ("pasted.elevated", Pasted::Elevated as u32),
            ("pasted.no_window", Pasted::NoWindow as u32),
            ("pasted.refused", Pasted::Refused as u32),
        ];
        let surface_entries = [
            ("error.bad_size", surface::BAD_SIZE),
            ("error.bad_value", surface::BAD_VALUE),
            ("error.bad_serial", surface::BAD_SERIAL),
            ("error.unconfigured", surface::UNCONFIGURED),
            ("error.bad_popup", surface::BAD_POPUP),
            ("edge.top", edge::TOP),
            ("edge.bottom", edge::BOTTOM),
            ("edge.left", edge::LEFT),
            ("edge.right", edge::RIGHT),
            ("keyboard.none", Keyboard::None as u32),
            ("keyboard.on_demand", Keyboard::OnDemand as u32),
            ("backdrop.none", Backdrop::None as u32),
            ("backdrop.glass", Backdrop::Glass as u32),
        ];
        let windows_entries = [];
        let window_entries = [
            ("kind.program", Belongs::Program as u32),
            ("kind.launcher", Belongs::Launcher as u32),
            ("state.active", state::ACTIVE),
            ("state.minimized", state::MINIMIZED),
            ("state.maximized", state::MAXIMIZED),
            ("state.fullscreen", state::FULLSCREEN),
            ("state.snapped", state::SNAPPED),
            ("state.private", state::PRIVATE),
            ("state.attention", state::ATTENTION),
            ("state.edited", state::EDITED),
            ("state.stuck", state::STUCK),
            ("state.everywhere", state::EVERYWHERE),
            ("state.fixed", state::FIXED),
        ];
        let keys_entries = [
            ("kind.menu", Key::Menu as u32),
            ("kind.orb_menu", Key::OrbMenu as u32),
            ("kind.app", Key::App as u32),
            ("kind.new_window", Key::NewWindow as u32),
            ("kind.taskbar", Key::Taskbar as u32),
            ("kind.area", Key::Area as u32),
            ("kind.leave", Key::Leave as u32),
            ("kind.run", Key::Run as u32),
            ("kind.own", Key::Own as u32),
            ("kind.settings", Key::Settings as u32),
            ("kind.clipboard", Key::Clipboard as u32),
        ];
        let tables = [
            xml::written(&MANAGER, &manager_entries),
            xml::written(&SURFACE, &surface_entries),
            xml::written(&WINDOWS, &windows_entries),
            xml::written(&WINDOW, &window_entries),
            xml::written(&KEYS, &keys_entries),
        ];
        assert_eq!(xml::read(XML), tables);
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        assert_eq!(MANAGER.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(
            MANAGER.requests[usize::from(manager::GET_SHELL_SURFACE)].name,
            "get_shell_surface"
        );
        assert_eq!(MANAGER.requests[usize::from(manager::GET_WINDOWS)].name, "get_windows");
        assert_eq!(MANAGER.requests[usize::from(manager::GET_KEYS)].name, "get_keys");
        assert_eq!(MANAGER.requests[usize::from(manager::SET_WALLPAPER)].name, "set_wallpaper");
        assert_eq!(MANAGER.requests[usize::from(manager::LAUNCH)].name, "launch");
        assert_eq!(MANAGER.requests[usize::from(manager::PONG)].name, "pong");
        assert_eq!(MANAGER.requests[usize::from(manager::SAY)].name, "say");
        assert_eq!(MANAGER.requests[usize::from(manager::RUN)].name, "run");
        assert_eq!(MANAGER.requests[usize::from(manager::READ_COPY)].name, "read_copy");
        assert_eq!(MANAGER.requests[usize::from(manager::OFFER_COPY)].name, "offer_copy");
        assert_eq!(MANAGER.requests[usize::from(manager::PASTE)].name, "paste");
        assert_eq!(MANAGER.events[usize::from(manager::PING)].name, "ping");
        assert_eq!(MANAGER.events[usize::from(manager::SESSION)].name, "session");
        assert_eq!(MANAGER.events[usize::from(manager::LAUNCHED)].name, "launched");
        assert_eq!(MANAGER.events[usize::from(manager::NOT_LAUNCHED)].name, "not_launched");
        assert_eq!(MANAGER.events[usize::from(manager::COPY)].name, "copy");
        assert_eq!(MANAGER.events[usize::from(manager::PASTED)].name, "pasted");
        assert_eq!(MANAGER.events[usize::from(manager::CARET)].name, "caret");
        assert_eq!(SURFACE.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_SIZE)].name, "set_size");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_ANCHOR)].name, "set_anchor");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_MARGIN)].name, "set_margin");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_RESERVE)].name, "set_reserve");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_KEYBOARD)].name, "set_keyboard");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_BACKDROP)].name, "set_backdrop");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_DISMISS)].name, "set_dismiss");
        assert_eq!(SURFACE.requests[usize::from(surface::TAKE_KEYBOARD)].name, "take_keyboard");
        assert_eq!(SURFACE.requests[usize::from(surface::LEAVE_KEYBOARD)].name, "leave_keyboard");
        assert_eq!(SURFACE.requests[usize::from(surface::GET_POPUP)].name, "get_popup");
        assert_eq!(SURFACE.requests[usize::from(surface::ACK_CONFIGURE)].name, "ack_configure");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_BLUR)].name, "set_blur");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_AUTO_HIDE)].name, "set_auto_hide");
        assert_eq!(SURFACE.events[usize::from(surface::CONFIGURE)].name, "configure");
        assert_eq!(SURFACE.events[usize::from(surface::SUSPENDED)].name, "suspended");
        assert_eq!(SURFACE.events[usize::from(surface::DISMISSED)].name, "dismissed");
        assert_eq!(SURFACE.events[usize::from(surface::CLOSED)].name, "closed");
        assert_eq!(WINDOWS.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(WINDOWS.requests[usize::from(windows::CLEAR)].name, "clear");
        assert_eq!(WINDOWS.requests[usize::from(windows::SHOW_DESKTOP)].name, "show_desktop");
        assert_eq!(WINDOWS.events[usize::from(windows::WINDOW)].name, "window");
        assert_eq!(WINDOWS.events[usize::from(windows::DESKTOPS)].name, "desktops");
        assert_eq!(WINDOWS.events[usize::from(windows::DONE)].name, "done");
        assert_eq!(WINDOW.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(WINDOW.requests[usize::from(window::ACTIVATE)].name, "activate");
        assert_eq!(WINDOW.requests[usize::from(window::MINIMIZE)].name, "minimize");
        assert_eq!(WINDOW.requests[usize::from(window::MAXIMIZE)].name, "maximize");
        assert_eq!(WINDOW.requests[usize::from(window::CLOSE)].name, "close");
        assert_eq!(WINDOW.requests[usize::from(window::MOVE_TO)].name, "move_to");
        assert_eq!(WINDOW.requests[usize::from(window::SHOW_EVERYWHERE)].name, "show_everywhere");
        assert_eq!(WINDOW.events[usize::from(window::IDENTITY)].name, "identity");
        assert_eq!(WINDOW.events[usize::from(window::TITLE)].name, "title");
        assert_eq!(WINDOW.events[usize::from(window::STATE)].name, "state");
        assert_eq!(WINDOW.events[usize::from(window::PLACE)].name, "place");
        assert_eq!(WINDOW.events[usize::from(window::USED)].name, "used");
        assert_eq!(WINDOW.events[usize::from(window::CLOSED)].name, "closed");
        assert_eq!(KEYS.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(KEYS.events[usize::from(keys::KEY)].name, "key");
    }

    #[test]
    fn a_value_is_read_from_its_number_and_a_later_one_is_none() {
        for (number, layer) in [Layer::Background, Layer::Panel, Layer::Top].into_iter().enumerate()
        {
            assert_eq!(Layer::of(number as u32), Some(layer));
        }
        assert_eq!(Layer::of(3), None);
        assert_eq!(How::of(How::Administrator as u32), Some(How::Administrator));
        assert_eq!(Keyboard::of(Keyboard::OnDemand as u32), Some(Keyboard::OnDemand));
        assert_eq!(Backdrop::of(Backdrop::Glass as u32), Some(Backdrop::Glass));
        assert_eq!(Belongs::of(Belongs::Launcher as u32), Some(Belongs::Launcher));
        assert_eq!(Key::of(Key::Leave as u32), Some(Key::Leave));
        assert_eq!(Key::of(Key::Run as u32), Some(Key::Run));
        assert_eq!(Key::of(Key::Own as u32), Some(Key::Own));
        assert_eq!(Key::of(Key::Settings as u32), Some(Key::Settings));
        assert_eq!(Key::of(Key::Clipboard as u32), Some(Key::Clipboard));
        assert_eq!(Key::of(11), None);
        for number in 0..4 {
            assert_eq!(CopyState::of(number).map(|state| state as u32), Some(number));
            assert_eq!(Pasted::of(number).map(|pasted| pasted as u32), Some(number));
        }
        assert_eq!((CopyState::of(4), Pasted::of(4)), (None, None));
    }

    #[test]
    fn the_xml_says_how_long_each_text_and_side_may_be() {
        for said in [
            format!("An ID has at\n        most {ID_MOST} bytes"),
            format!("it has at most {NAME_MOST} bytes"),
            format!("They have at most {SAID_MOST} bytes"),
            format!("the window's title, of at most {TITLE_MOST} bytes"),
            format!("one longer than {LENGTH_MOST}"),
            format!("milliseconds, at most {FADE_MOST_MS}"),
            format!("all of them for {EVERY_DESKTOP:#x}"),
        ] {
            assert!(XML.contains(&said), "{said}");
        }
    }
}
