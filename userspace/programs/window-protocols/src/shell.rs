// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_shell_v1`: the desktop, desktopd(8), and the window server
//! (ADR 1202, `protocols/dukovo-shell-v1.xml`): the desktop's panels, the
//! windows, the keys that are the desktop's, the notification area, the bar of
//! the pictures of the screen, the pictures behind the windows, and starting
//! programs. The window server offers the global on the desktop's own
//! connection alone.

use wayland_backend::protocol::ArgumentType::{Array, Fd, Int, NewId, Object, Str, Uint};
use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::{WL_DATA_SOURCE, WL_OUTPUT, WL_SURFACE, XDG_POPUP};

pub mod held;

/// How many bytes the ID of a launcher or of a task, and what a window's
/// `identity` names, have at the most.
pub const ID_MOST: usize = 256;

/// The most bytes of an activation token that a program gave the desktop.
pub const PRESS_MOST: usize = 256;

/// How many bytes the folder a program starts in has at the most.
pub const FOLDER_MOST: usize = 1024;

/// How many bytes the name of a surface or of a desktop has at the most.
pub const NAME_MOST: usize = 64;

/// The most bytes that `say` takes, which is what the screen reader is told
/// of a text at once.
pub const SAID_MOST: usize = 512;

/// How many bytes a window's title has at the most.
pub const TITLE_MOST: usize = 1024;

/// How many bytes `acting` names the AI clients in at the most.
pub const ACTING_MOST: usize = 1024;

/// How many apps are told of as capturing at the most: as many captures as
/// there may be in all.
pub const CAPTURING_MOST: usize = 16;

/// How many windows desktopd keeps in its list at the most: more than
/// anyone finds one in, so that a program that opens them without end
/// costs the desktop little.
pub const WINDOWS_MOST: usize = 4096;

/// The longest side of a surface, in logical pixels.
pub const LENGTH_MOST: u32 = 16384;

/// All of a glass's blur, in the thousandths that `set_blur` counts.
pub const BLUR_WHOLE: u32 = WHOLE;

/// How long a picture takes at the most to come in the place of
/// another, in milliseconds.
pub const FADE_MOST_MS: u32 = 1000;

/// How many pictures of windows and desktops a surface has at the most:
/// more than anyone tells apart at once.
pub const PICTURES_MOST: usize = 64;

/// How many boxes of a surface are left out of pictures at the most: a few
/// for each notification of a full list. One with more is left out whole.
pub const LEFT_OUT_MOST: usize = 64;

/// How long a scene moves the windows at the most, in milliseconds.
pub const MOVE_MOST_MS: u32 = 1000;

/// All of something, where a strength or a progress says how much of it.
pub const WHOLE: u32 = 1000;

/// The most pixels an app's icon in a title bar is wide and high.
pub const ICON_SIDE_MOST: u32 = 512;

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
        about("get_area", &[NewId], Some(&AREA), &[]),
        about(
            "set_wallpaper",
            &[Object(AllowNull::No), Uint, Fd, Uint, Uint, Uint, Uint],
            None,
            &[&WL_OUTPUT],
        ),
        message(
            "launch",
            &[Uint, Str(AllowNull::No), Str(AllowNull::No), Str(AllowNull::No), Uint, Uint],
        ),
        message("pong", &[Uint]),
        message("say", &[Str(AllowNull::No), Uint]),
        message("take_picture", &[Uint, Uint]),
        about("get_scene", &[NewId, Object(AllowNull::No), Uint], Some(&SCENE), &[&WL_OUTPUT]),
        message("run", &[Uint, Fd, Str(AllowNull::No), Uint, Uint, Uint]),
        message("read_copy", &[Uint, Uint, Fd]),
        about("offer_copy", &[Object(AllowNull::No), Uint, Uint], None, &[&WL_DATA_SOURCE]),
        about("paste", &[Object(AllowNull::No), Uint], None, &[&WL_DATA_SOURCE]),
        message("open_for", &[Uint, Str(AllowNull::No), Str(AllowNull::No), Str(AllowNull::No)]),
        about("get_shots", &[NewId], Some(&SHOTS), &[]),
        message("act", &[Uint]),
        message("open_here", &[Uint, Str(AllowNull::No), Uint]),
    ],
    events: &[
        message("ping", &[Uint]),
        message("session", &[Uint]),
        message("launched", &[Uint]),
        message("not_launched", &[Uint, Str(AllowNull::No)]),
        message("copy", &[Uint, Uint, Str(AllowNull::No), Uint]),
        message("pasted", &[Uint]),
        message("caret", &[Int, Int, Uint, Uint]),
        message("opens_for", &[Uint, Uint, Str(AllowNull::No)]),
        message("acted", &[Uint, Uint]),
        message("calls", &[Fd]),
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
        message("clear_pictures", &[]),
        about(
            "add_picture",
            &[Object(AllowNull::No), Int, Int, Uint, Uint, Uint],
            None,
            &[&WINDOW],
        ),
        message("add_desktop_picture", &[Uint, Int, Int, Uint, Uint, Uint]),
        message("set_blur", &[Uint]),
        message("set_auto_hide", &[Uint]),
        message("clear_left_out", &[]),
        message("leave_out", &[Int, Int, Uint, Uint, Uint]),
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
        about("add_desktop", &[Object(AllowNull::No)], None, &[&WL_OUTPUT]),
        about("close_desktop", &[Object(AllowNull::No), Uint], None, &[&WL_OUTPUT]),
        about("move_desktop", &[Object(AllowNull::No), Uint, Uint], None, &[&WL_OUTPUT]),
        about(
            "name_desktop",
            &[Object(AllowNull::No), Uint, Str(AllowNull::No)],
            None,
            &[&WL_OUTPUT],
        ),
        about("arrange", &[Object(AllowNull::No), Uint], None, &[&WL_OUTPUT]),
        message("show_group", &[Uint, Uint]),
        about("look_through", &[Object(AllowNull::No), Uint], None, &[&WL_OUTPUT]),
        message("set_icon", &[Str(AllowNull::No), Uint, Fd]),
        message("no_icon", &[Str(AllowNull::No)]),
    ],
    events: &[
        about("window", &[NewId], Some(&WINDOW), &[]),
        about("desktops", &[Object(AllowNull::No), Array, Uint], None, &[&WL_OUTPUT]),
        about("arranged", &[Object(AllowNull::No), Uint, Uint], None, &[&WL_OUTPUT]),
        message("done", &[]),
        message("icon_wanted", &[Str(AllowNull::No), Uint]),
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
        message("peek", &[Uint]),
        about("open_menu", &[Object(AllowNull::No), Int, Int, Uint], None, &[&WL_OUTPUT]),
    ],
    events: &[
        message("identity", &[Uint, Str(AllowNull::No), Uint]),
        message("title", &[Str(AllowNull::No)]),
        message("state", &[Uint]),
        about("place", &[Object(AllowNull::No), Uint, Int, Int, Uint, Uint], None, &[&WL_OUTPUT]),
        message("used", &[Uint]),
        message("group", &[Uint]),
        message("progress", &[Uint, Uint]),
        message("badge", &[Uint]),
        message("closed", &[]),
        message("number", &[Uint, Uint]),
    ],
    c_ptr: None,
};

/// `dukovo_shell_area_v1`: what the notification area shows for the system.
pub static AREA: Interface = Interface {
    name: "dukovo_shell_area_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        message("get_notifications", &[]),
        message("set_mark", &[Str(AllowNull::No)]),
        message("show_clients", &[Uint]),
        message("stop_capture", &[Str(AllowNull::No), Uint]),
    ],
    events: &[
        message("notifications", &[Fd]),
        message("no_notifications", &[]),
        message("acting", &[Str(AllowNull::No), Uint]),
        message(
            "capture",
            &[Str(AllowNull::No), Str(AllowNull::No), Uint, Uint, Str(AllowNull::No)],
        ),
        message("captures", &[]),
    ],
    c_ptr: None,
};

/// `dukovo_shell_shots_v1`: the person's pictures of the screen.
pub static SHOTS: Interface = Interface {
    name: "dukovo_shell_shots_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        message("choose", &[Uint, Uint, Uint]),
        message("take", &[Uint]),
        message("leave", &[Uint]),
        message("save", &[Uint, Uint]),
    ],
    events: &[
        about("bar", &[Object(AllowNull::No), Uint, Uint, Uint, Uint, Uint], None, &[&WL_OUTPUT]),
        message("no_bar", &[]),
        about(
            "taken",
            &[Uint, Object(AllowNull::No), Uint, Uint, Fd, Fd, Str(AllowNull::No)],
            None,
            &[&WL_OUTPUT],
        ),
        message("saved", &[Uint, Str(AllowNull::No)]),
        message("put_away", &[Uint]),
    ],
    c_ptr: None,
};

/// `dukovo_shell_scene_v1`: where the windows of a screen go for a view.
pub static SCENE: Interface = Interface {
    name: "dukovo_shell_scene_v1",
    version: 1,
    requests: &[
        DESTROY_MESSAGE,
        about("set_target", &[Object(AllowNull::No), Int, Int, Uint, Uint, Uint], None, &[&WINDOW]),
        about("unset_target", &[Object(AllowNull::No)], None, &[&WINDOW]),
        about("set_front", &[Object(AllowNull::No)], None, &[&WINDOW]),
        message("set_ground", &[Uint]),
        message("commit", &[Uint]),
        message("leave", &[Uint]),
    ],
    events: &[message("arrived", &[]), message("left", &[]), message("closed", &[])],
    c_ptr: None,
};

/// `dukovo_shell_keys_v1`: the keys that are the desktop's own.
pub static KEYS: Interface = Interface {
    name: "dukovo_shell_keys_v1",
    version: 1,
    requests: &[DESTROY_MESSAGE],
    events: &[about("key", &[Uint, Uint, Int, Uint, Object(AllowNull::No)], None, &[&WL_OUTPUT])],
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
    /// The request `get_area`: id.
    pub const GET_AREA: u16 = 4;
    /// The request `set_wallpaper`: output, desktop, picture, width, height, stride, fade_ms.
    pub const SET_WALLPAPER: u16 = 5;
    /// The request `launch`: token, launcher, task, folder, how, serial.
    pub const LAUNCH: u16 = 6;
    /// The request `pong`: serial.
    pub const PONG: u16 = 7;
    /// The request `say`: words, and whether at once.
    pub const SAY: u16 = 8;
    /// The request `take_picture`: of, serial.
    pub const TAKE_PICTURE: u16 = 9;
    /// The request `get_scene`: id, output, kind.
    pub const GET_SCENE: u16 = 10;
    /// The request `run`: token, command, launcher, terminal, how, serial.
    pub const RUN: u16 = 11;
    /// The request `read_copy`: copy, kind, pipe.
    pub const READ_COPY: u16 = 12;
    /// The request `offer_copy`: source, copy, serial.
    pub const OFFER_COPY: u16 = 13;
    /// The request `paste`: source, serial.
    pub const PASTE: u16 = 14;
    /// The request `open_for`: token, launcher, app, press.
    pub const OPEN_FOR: u16 = 15;
    /// The request `get_shots`: id.
    pub const GET_SHOTS: u16 = 16;
    /// The request `act`: the serial.
    pub const ACT: u16 = 17;
    /// The request `open_here`: token, launcher, serial.
    pub const OPEN_HERE: u16 = 18;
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
    /// The event `opens_for`: token, pressed, activation.
    pub const OPENS_FOR: u16 = 7;
    /// The event `acted`: the serial, the outcome.
    pub const ACTED: u16 = 8;
    /// The event `calls`: the connection.
    pub const CALLS: u16 = 9;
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
    /// The error `bad_scene`.
    pub const BAD_SCENE: u32 = 5;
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
    /// The request `clear_pictures`.
    pub const CLEAR_PICTURES: u16 = 12;
    /// The request `add_picture`: window, x, y, width, height, strength.
    pub const ADD_PICTURE: u16 = 13;
    /// The request `add_desktop_picture`: desktop, x, y, width, height, strength.
    pub const ADD_DESKTOP_PICTURE: u16 = 14;
    /// The request `set_blur`: permille.
    pub const SET_BLUR: u16 = 15;
    /// The request `set_auto_hide`: hide.
    pub const SET_AUTO_HIDE: u16 = 16;
    /// The request `clear_left_out`.
    pub const CLEAR_LEFT_OUT: u16 = 17;
    /// The request `leave_out`: x, y, width, height, when.
    pub const LEAVE_OUT: u16 = 18;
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
    /// The request `add_desktop`: output.
    pub const ADD_DESKTOP: u16 = 3;
    /// The request `close_desktop`: output, desktop.
    pub const CLOSE_DESKTOP: u16 = 4;
    /// The request `move_desktop`: output, desktop, to.
    pub const MOVE_DESKTOP: u16 = 5;
    /// The request `name_desktop`: output, desktop, name.
    pub const NAME_DESKTOP: u16 = 6;
    /// The request `arrange`: output, layout.
    pub const ARRANGE: u16 = 7;
    /// The request `show_group`: group, serial.
    pub const SHOW_GROUP: u16 = 8;
    /// The request `look_through`: output, through.
    pub const LOOK_THROUGH: u16 = 9;
    /// The request `set_icon`: app, side, picture.
    pub const SET_ICON: u16 = 10;
    /// The request `no_icon`: app.
    pub const NO_ICON: u16 = 11;
    /// The event `window`: id.
    pub const WINDOW: u16 = 0;
    /// The event `desktops`: output, desktops, shown.
    pub const DESKTOPS: u16 = 1;
    /// The event `arranged`: output, arranged, layouts.
    pub const ARRANGED: u16 = 2;
    /// The event `done`.
    pub const DONE: u16 = 3;
    /// The event `icon_wanted`: app, side.
    pub const ICON_WANTED: u16 = 4;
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
    /// The request `peek`: peek.
    pub const PEEK: u16 = 7;
    /// The request `open_menu`: output, x, y, serial.
    pub const OPEN_MENU: u16 = 8;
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
    /// The event `group`: group.
    pub const GROUP: u16 = 5;
    /// The event `progress`: kind, done.
    pub const PROGRESS: u16 = 6;
    /// The event `badge`: count.
    pub const BADGE: u16 = 7;
    /// The event `closed`.
    pub const CLOSED: u16 = 8;
    /// The event `number`: the window's number (high, low).
    pub const NUMBER: u16 = 9;
}

/// The numbers of the requests, the events and the choices of the pictures of the screen.
pub mod shots {
    /// The request `choose`: choice, value, serial.
    pub const CHOOSE: u16 = 1;
    /// The request `take`: serial.
    pub const TAKE: u16 = 2;
    /// The request `leave`: serial.
    pub const LEAVE: u16 = 3;
    /// The request `save`: number, serial.
    pub const SAVE: u16 = 4;
    /// The event `bar`: output, of, delay, pointer, shadow, stays.
    pub const BAR: u16 = 0;
    /// The event `no_bar`.
    pub const NO_BAR: u16 = 1;
    /// The event `taken`: number, output, width, height, small, picture, path.
    pub const TAKEN: u16 = 2;
    /// The event `saved`: number, path.
    pub const SAVED: u16 = 3;
    /// The event `put_away`: number.
    pub const PUT_AWAY: u16 = 4;

    /// What the picture is of.
    pub const CHOICE_OF: u32 = 0;
    /// The seconds until it is taken.
    pub const CHOICE_DELAY: u32 = 1;
    /// Whether the pointer is in it.
    pub const CHOICE_POINTER: u32 = 2;
    /// Whether a window has its shadow in it.
    pub const CHOICE_SHADOW: u32 = 3;
}

/// The numbers of the requests, the events and the errors of a scene.
pub mod scene {
    /// The request `set_target`: window, x, y, width, height, strength.
    pub const SET_TARGET: u16 = 1;
    /// The request `unset_target`: window.
    pub const UNSET_TARGET: u16 = 2;
    /// The request `set_front`: window.
    pub const SET_FRONT: u16 = 3;
    /// The request `set_ground`: strength.
    pub const SET_GROUND: u16 = 4;
    /// The request `commit`: duration_ms.
    pub const COMMIT: u16 = 5;
    /// The request `leave`: duration_ms.
    pub const LEAVE: u16 = 6;
    /// The event `arrived`.
    pub const ARRIVED: u16 = 0;
    /// The event `left`.
    pub const LEFT: u16 = 1;
    /// The event `closed`.
    pub const CLOSED: u16 = 2;
}

/// The numbers of the requests and the events of the area.
pub mod area {
    /// The request `get_notifications`.
    pub const GET_NOTIFICATIONS: u16 = 1;
    /// The request `set_mark`: name.
    pub const SET_MARK: u16 = 2;
    /// The request `show_clients`: serial.
    pub const SHOW_CLIENTS: u16 = 3;
    /// The request `stop_capture`: app, serial.
    pub const STOP_CAPTURE: u16 = 4;
    /// The event `notifications`: connection.
    pub const NOTIFICATIONS: u16 = 0;
    /// The event `no_notifications`.
    pub const NO_NOTIFICATIONS: u16 = 1;
    /// The event `acting`: names, more.
    pub const ACTING: u16 = 2;
    /// The event `capture`: app, name, sees, number, title.
    pub const CAPTURE: u16 = 3;
    /// The event `captures`.
    pub const CAPTURES: u16 = 4;

    /// The app sees a window.
    pub const SEES_WINDOW: u32 = 1;
    /// The app sees a screen.
    pub const SEES_SCREEN: u32 = 2;
    /// The app sees more than one of them.
    pub const SEES_THINGS: u32 = 3;
}

/// The numbers of the requests, the events and the errors of the keys.
pub mod keys {
    /// The event `key`: kind, phase, number, serial, output.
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
    /// Another tab of its frame shows in its place.
    pub const BEHIND: u32 = 2048;
    /// It does not answer because the person paused its program: `STUCK` is
    /// set too.
    pub const PAUSED: u32 = 4096;
    /// The person keeps it out of recordings and of what is shared: it may
    /// show to them, and to nobody else.
    pub const KEPT_OUT: u32 = 8192;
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

/// What a scene shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SceneKind {
    /// The windows of a desktop side by side.
    Spread = 0,
    /// The windows of a desktop over the row of desktops.
    Overview = 1,
}

impl SceneKind {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<SceneKind> {
        match number {
            0 => Some(SceneKind::Spread),
            1 => Some(SceneKind::Overview),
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

/// What a picture of the screen is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Shot {
    /// A part of the screens that the person marks.
    Part = 0,
    /// The window worked in.
    Window = 1,
    /// The screen the pointer is on.
    Screen = 2,
}

impl Shot {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Shot> {
        match number {
            0 => Some(Shot::Part),
            1 => Some(Shot::Window),
            2 => Some(Shot::Screen),
            _ => None,
        }
    }
}

/// The name of the desktop's surface that is the bar of a picture of the screen.
pub const SHOT_BAR: &str = "shot-bar";

/// The name of the desktop's surface that shows small the picture of the
/// screen that was taken last.
pub const SHOT_TAKEN: &str = "shot-taken";

/// The seconds that a person may have pass before a picture is taken.
pub const SHOT_DELAYS: [u32; 3] = [0, 3, 10];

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

/// When a box of a surface is left out of pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum When {
    /// In every picture.
    Always = 0,
    /// While what is typed is secret, or may be.
    Secret = 1,
    /// In what a program captures, and not in the person's own pictures.
    Shared = 2,
}

impl When {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<When> {
        match number {
            0 => Some(When::Always),
            1 => Some(When::Secret),
            2 => Some(When::Shared),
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

/// What came of the acts that the desktop named by their serial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Acted {
    /// All of them were done.
    Done = 0,
    /// The system does not allow them, or no longer: none was done.
    Refused = 1,
    /// The window server did its part, and the rest is the desktop's own: it
    /// keeps the name of a desktop, and asks sessiond(8), as its power menu
    /// does, to lock the screen, sign the person out or turn the machine off.
    Yours = 2,
    /// An app did not open. What came before it was done.
    NotOpened = 3,
    /// The person said yes to the card, and gave no picture after all.
    Declined = 4,
    /// The person has a hand on the pointer, and nobody asked them: none was
    /// done, and in a moment they may be.
    Busy = 5,
}

impl Acted {
    /// What `number` stands for. A number of a later version is a refusal.
    #[must_use]
    pub const fn of(number: u32) -> Acted {
        match number {
            0 => Acted::Done,
            2 => Acted::Yours,
            3 => Acted::NotOpened,
            4 => Acted::Declined,
            5 => Acted::Busy,
            _ => Acted::Refused,
        }
    }
}

/// The places that the windows of a screen are laid into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Layout {
    /// Two halves.
    Halves = 1,
    /// Two thirds and one third.
    TwoThirds = 2,
    /// Three columns.
    Columns = 3,
    /// Four quarters.
    Quarters = 4,
    /// One large, and two over each other beside it.
    Stacked = 5,
    /// A quarter, a half and a quarter.
    Middle = 6,
}

impl Layout {
    /// All of them, in the order they are shown.
    pub const ALL: [Layout; 6] = [
        Layout::Halves,
        Layout::TwoThirds,
        Layout::Columns,
        Layout::Quarters,
        Layout::Stacked,
        Layout::Middle,
    ];

    /// What `number` stands for, if anything.
    pub fn of(number: u32) -> Option<Layout> {
        Layout::ALL.into_iter().find(|layout| *layout as u32 == number)
    }

    /// The layouts that `bits` holds, as the event `arranged` says them.
    pub fn held(bits: u32) -> impl Iterator<Item = Layout> {
        Layout::ALL.into_iter().filter(move |layout| bits & layout.bit() != 0)
    }

    /// Its bit in the event `arranged`.
    #[must_use]
    pub const fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// What the progress of something in a window says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Progress {
    /// There is nothing to show.
    #[default]
    None = 0,
    /// It goes on.
    Normal = 1,
    /// It waits.
    Paused = 2,
    /// It went wrong.
    Failed = 3,
    /// It goes on, and nobody knows how far it is.
    Busy = 4,
}

impl Progress {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Progress> {
        match number {
            0 => Some(Progress::None),
            1 => Some(Progress::Normal),
            2 => Some(Progress::Paused),
            3 => Some(Progress::Failed),
            4 => Some(Progress::Busy),
            _ => None,
        }
    }
}

/// What became of a key of the desktop's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Phase {
    /// It was pressed.
    Pressed = 0,
    /// It is held to choose.
    Held = 1,
    /// It was let go: what is chosen is to be done.
    LetGo = 2,
    /// Nothing is to come of it.
    Canceled = 3,
}

impl Phase {
    /// What `number` stands for, if anything.
    pub const fn of(number: u32) -> Option<Phase> {
        match number {
            0 => Some(Phase::Pressed),
            1 => Some(Phase::Held),
            2 => Some(Phase::LetGo),
            3 => Some(Phase::Canceled),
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
    /// The windows in the order they were used: Alt+Tab.
    Switch = 7,
    /// Those of the app of the window the person works in: Alt and the key above Tab.
    SwitchApp = 8,
    /// Every window side by side: Super+W, or three fingers up.
    Spread = 9,
    /// Those of one app: Super+Shift+W.
    SpreadApp = 10,
    /// The desktops of the screen: Super+Tab, or four fingers up.
    Overview = 11,
    /// The keyboard to what lies on the desktop, as Super+D cleared it.
    Desk = 12,
    /// The center, with quick settings and notifications: Super+N, and a tap of four
    /// fingers.
    Center = 13,
    /// The Run box: Super+R.
    Run = 14,
    /// One of the person's own, by its place in their list from 1 (`keys.own`
    /// in windowd.json(5)).
    Own = 15,
    /// Settings: Super+I.
    Settings = 16,
    /// The copies: Super+V.
    Clipboard = 17,
    /// A window of the file manager: Super+E.
    Files = 18,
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
            7 => Some(Key::Switch),
            8 => Some(Key::SwitchApp),
            9 => Some(Key::Spread),
            10 => Some(Key::SpreadApp),
            11 => Some(Key::Overview),
            12 => Some(Key::Desk),
            13 => Some(Key::Center),
            14 => Some(Key::Run),
            15 => Some(Key::Own),
            16 => Some(Key::Settings),
            17 => Some(Key::Clipboard),
            18 => Some(Key::Files),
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
            ("error.bad_scene", manager::BAD_SCENE),
            ("layer.background", Layer::Background as u32),
            ("layer.panel", Layer::Panel as u32),
            ("layer.top", Layer::Top as u32),
            ("session.locked", session::LOCKED),
            ("session.front", session::FRONT),
            ("session.new", session::NEW),
            ("session.signing_out", session::SIGNING_OUT),
            ("scene.spread", SceneKind::Spread as u32),
            ("scene.overview", SceneKind::Overview as u32),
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
            ("shot.part", Shot::Part as u32),
            ("shot.window", Shot::Window as u32),
            ("shot.screen", Shot::Screen as u32),
            ("outcome.done", Acted::Done as u32),
            ("outcome.refused", Acted::Refused as u32),
            ("outcome.yours", Acted::Yours as u32),
            ("outcome.not_opened", Acted::NotOpened as u32),
            ("outcome.declined", Acted::Declined as u32),
            ("outcome.busy", Acted::Busy as u32),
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
            ("when.always", When::Always as u32),
            ("when.secret", When::Secret as u32),
            ("when.shared", When::Shared as u32),
        ];
        let layouts = ["halves", "two_thirds", "columns", "quarters", "stacked", "middle"];
        let layouts = layouts.map(|name| format!("layout.{name}"));
        let mut windows_entries = vec![("layout.none", 0)];
        let numbered = layouts.iter().zip(Layout::ALL);
        windows_entries.extend(numbered.map(|(name, layout)| (name.as_str(), layout as u32)));
        let window_entries = [
            ("kind.program", Belongs::Program as u32),
            ("kind.launcher", Belongs::Launcher as u32),
            ("progress.none", Progress::None as u32),
            ("progress.normal", Progress::Normal as u32),
            ("progress.paused", Progress::Paused as u32),
            ("progress.failed", Progress::Failed as u32),
            ("progress.busy", Progress::Busy as u32),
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
            ("state.behind", state::BEHIND),
            ("state.paused", state::PAUSED),
            ("state.kept_out", state::KEPT_OUT),
        ];
        let area_entries = [
            ("sees.window", area::SEES_WINDOW),
            ("sees.screen", area::SEES_SCREEN),
            ("sees.things", area::SEES_THINGS),
        ];
        let shots_entries = [
            ("choice.of", shots::CHOICE_OF),
            ("choice.delay", shots::CHOICE_DELAY),
            ("choice.pointer", shots::CHOICE_POINTER),
            ("choice.shadow", shots::CHOICE_SHADOW),
        ];
        let keys_entries = [
            ("kind.menu", Key::Menu as u32),
            ("kind.orb_menu", Key::OrbMenu as u32),
            ("kind.app", Key::App as u32),
            ("kind.new_window", Key::NewWindow as u32),
            ("kind.taskbar", Key::Taskbar as u32),
            ("kind.area", Key::Area as u32),
            ("kind.leave", Key::Leave as u32),
            ("kind.switch", Key::Switch as u32),
            ("kind.switch_app", Key::SwitchApp as u32),
            ("kind.spread", Key::Spread as u32),
            ("kind.spread_app", Key::SpreadApp as u32),
            ("kind.overview", Key::Overview as u32),
            ("kind.desk", Key::Desk as u32),
            ("kind.center", Key::Center as u32),
            ("kind.run", Key::Run as u32),
            ("kind.own", Key::Own as u32),
            ("kind.settings", Key::Settings as u32),
            ("kind.clipboard", Key::Clipboard as u32),
            ("kind.files", Key::Files as u32),
            ("phase.pressed", Phase::Pressed as u32),
            ("phase.held", Phase::Held as u32),
            ("phase.let_go", Phase::LetGo as u32),
            ("phase.canceled", Phase::Canceled as u32),
        ];
        let tables = [
            xml::written(&MANAGER, &manager_entries),
            xml::written(&SURFACE, &surface_entries),
            xml::written(&WINDOWS, &windows_entries),
            xml::written(&WINDOW, &window_entries),
            xml::written(&AREA, &area_entries),
            xml::written(&SHOTS, &shots_entries),
            xml::written(&SCENE, &[]),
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
        assert_eq!(MANAGER.requests[usize::from(manager::GET_AREA)].name, "get_area");
        assert_eq!(MANAGER.requests[usize::from(manager::SET_WALLPAPER)].name, "set_wallpaper");
        assert_eq!(MANAGER.requests[usize::from(manager::LAUNCH)].name, "launch");
        assert_eq!(MANAGER.requests[usize::from(manager::PONG)].name, "pong");
        assert_eq!(MANAGER.requests[usize::from(manager::SAY)].name, "say");
        assert_eq!(MANAGER.requests[usize::from(manager::TAKE_PICTURE)].name, "take_picture");
        assert_eq!(MANAGER.requests[usize::from(manager::GET_SCENE)].name, "get_scene");
        assert_eq!(MANAGER.requests[usize::from(manager::RUN)].name, "run");
        assert_eq!(MANAGER.requests[usize::from(manager::READ_COPY)].name, "read_copy");
        assert_eq!(MANAGER.requests[usize::from(manager::OFFER_COPY)].name, "offer_copy");
        assert_eq!(MANAGER.requests[usize::from(manager::PASTE)].name, "paste");
        assert_eq!(MANAGER.requests[usize::from(manager::OPEN_FOR)].name, "open_for");
        assert_eq!(MANAGER.requests[usize::from(manager::OPEN_HERE)].name, "open_here");
        assert_eq!(MANAGER.requests[usize::from(manager::GET_SHOTS)].name, "get_shots");
        assert_eq!(MANAGER.events[usize::from(manager::PING)].name, "ping");
        assert_eq!(MANAGER.events[usize::from(manager::SESSION)].name, "session");
        assert_eq!(MANAGER.events[usize::from(manager::LAUNCHED)].name, "launched");
        assert_eq!(MANAGER.events[usize::from(manager::NOT_LAUNCHED)].name, "not_launched");
        assert_eq!(MANAGER.events[usize::from(manager::COPY)].name, "copy");
        assert_eq!(MANAGER.events[usize::from(manager::PASTED)].name, "pasted");
        assert_eq!(MANAGER.events[usize::from(manager::CARET)].name, "caret");
        assert_eq!(MANAGER.events[usize::from(manager::OPENS_FOR)].name, "opens_for");
        assert_eq!(MANAGER.requests[usize::from(manager::ACT)].name, "act");
        assert_eq!(MANAGER.events[usize::from(manager::ACTED)].name, "acted");
        assert_eq!(MANAGER.events[usize::from(manager::CALLS)].name, "calls");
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
        assert_eq!(SURFACE.requests[usize::from(surface::CLEAR_PICTURES)].name, "clear_pictures");
        assert_eq!(SURFACE.requests[usize::from(surface::ADD_PICTURE)].name, "add_picture");
        assert_eq!(
            SURFACE.requests[usize::from(surface::ADD_DESKTOP_PICTURE)].name,
            "add_desktop_picture"
        );
        assert_eq!(SURFACE.requests[usize::from(surface::SET_BLUR)].name, "set_blur");
        assert_eq!(SURFACE.requests[usize::from(surface::SET_AUTO_HIDE)].name, "set_auto_hide");
        assert_eq!(SURFACE.requests[usize::from(surface::CLEAR_LEFT_OUT)].name, "clear_left_out");
        assert_eq!(SURFACE.requests[usize::from(surface::LEAVE_OUT)].name, "leave_out");
        assert_eq!(SURFACE.events[usize::from(surface::CONFIGURE)].name, "configure");
        assert_eq!(SURFACE.events[usize::from(surface::SUSPENDED)].name, "suspended");
        assert_eq!(SURFACE.events[usize::from(surface::DISMISSED)].name, "dismissed");
        assert_eq!(SURFACE.events[usize::from(surface::CLOSED)].name, "closed");
        assert_eq!(WINDOWS.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(WINDOWS.requests[usize::from(windows::CLEAR)].name, "clear");
        assert_eq!(WINDOWS.requests[usize::from(windows::SHOW_DESKTOP)].name, "show_desktop");
        assert_eq!(WINDOWS.requests[usize::from(windows::ADD_DESKTOP)].name, "add_desktop");
        assert_eq!(WINDOWS.requests[usize::from(windows::CLOSE_DESKTOP)].name, "close_desktop");
        assert_eq!(WINDOWS.requests[usize::from(windows::MOVE_DESKTOP)].name, "move_desktop");
        assert_eq!(WINDOWS.requests[usize::from(windows::ARRANGE)].name, "arrange");
        assert_eq!(WINDOWS.requests[usize::from(windows::SHOW_GROUP)].name, "show_group");
        assert_eq!(WINDOWS.requests[usize::from(windows::LOOK_THROUGH)].name, "look_through");
        assert_eq!(WINDOWS.requests[usize::from(windows::SET_ICON)].name, "set_icon");
        assert_eq!(WINDOWS.requests[usize::from(windows::NO_ICON)].name, "no_icon");
        assert_eq!(WINDOWS.events[usize::from(windows::WINDOW)].name, "window");
        assert_eq!(WINDOWS.events[usize::from(windows::DESKTOPS)].name, "desktops");
        assert_eq!(WINDOWS.events[usize::from(windows::ARRANGED)].name, "arranged");
        assert_eq!(WINDOWS.events[usize::from(windows::DONE)].name, "done");
        assert_eq!(WINDOWS.events[usize::from(windows::ICON_WANTED)].name, "icon_wanted");
        assert_eq!(WINDOW.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(WINDOW.requests[usize::from(window::ACTIVATE)].name, "activate");
        assert_eq!(WINDOW.requests[usize::from(window::MINIMIZE)].name, "minimize");
        assert_eq!(WINDOW.requests[usize::from(window::MAXIMIZE)].name, "maximize");
        assert_eq!(WINDOW.requests[usize::from(window::CLOSE)].name, "close");
        assert_eq!(WINDOW.requests[usize::from(window::MOVE_TO)].name, "move_to");
        assert_eq!(WINDOW.requests[usize::from(window::SHOW_EVERYWHERE)].name, "show_everywhere");
        assert_eq!(WINDOW.requests[usize::from(window::PEEK)].name, "peek");
        assert_eq!(WINDOW.requests[usize::from(window::OPEN_MENU)].name, "open_menu");
        assert_eq!(WINDOW.events[usize::from(window::IDENTITY)].name, "identity");
        assert_eq!(WINDOW.events[usize::from(window::TITLE)].name, "title");
        assert_eq!(WINDOW.events[usize::from(window::STATE)].name, "state");
        assert_eq!(WINDOW.events[usize::from(window::PLACE)].name, "place");
        assert_eq!(WINDOW.events[usize::from(window::USED)].name, "used");
        assert_eq!(WINDOW.events[usize::from(window::GROUP)].name, "group");
        assert_eq!(WINDOW.events[usize::from(window::PROGRESS)].name, "progress");
        assert_eq!(WINDOW.events[usize::from(window::BADGE)].name, "badge");
        assert_eq!(WINDOW.events[usize::from(window::CLOSED)].name, "closed");
        assert_eq!(WINDOW.events[usize::from(window::NUMBER)].name, "number");
        assert_eq!(AREA.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(AREA.requests[usize::from(area::GET_NOTIFICATIONS)].name, "get_notifications");
        assert_eq!(AREA.requests[usize::from(area::SET_MARK)].name, "set_mark");
        assert_eq!(AREA.requests[usize::from(area::SHOW_CLIENTS)].name, "show_clients");
        assert_eq!(AREA.events[usize::from(area::NOTIFICATIONS)].name, "notifications");
        assert_eq!(AREA.events[usize::from(area::NO_NOTIFICATIONS)].name, "no_notifications");
        assert_eq!(AREA.events[usize::from(area::ACTING)].name, "acting");
        assert_eq!(AREA.requests[usize::from(area::STOP_CAPTURE)].name, "stop_capture");
        assert_eq!(AREA.events[usize::from(area::CAPTURE)].name, "capture");
        assert_eq!(AREA.events[usize::from(area::CAPTURES)].name, "captures");
        assert_eq!(SHOTS.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(SHOTS.requests[usize::from(shots::CHOOSE)].name, "choose");
        assert_eq!(SHOTS.requests[usize::from(shots::TAKE)].name, "take");
        assert_eq!(SHOTS.requests[usize::from(shots::LEAVE)].name, "leave");
        assert_eq!(SHOTS.events[usize::from(shots::BAR)].name, "bar");
        assert_eq!(SHOTS.events[usize::from(shots::NO_BAR)].name, "no_bar");
        assert_eq!(SCENE.requests[usize::from(DESTROY)].name, "destroy");
        assert_eq!(SCENE.requests[usize::from(scene::SET_TARGET)].name, "set_target");
        assert_eq!(SCENE.requests[usize::from(scene::UNSET_TARGET)].name, "unset_target");
        assert_eq!(SCENE.requests[usize::from(scene::SET_FRONT)].name, "set_front");
        assert_eq!(SCENE.requests[usize::from(scene::SET_GROUND)].name, "set_ground");
        assert_eq!(SCENE.requests[usize::from(scene::COMMIT)].name, "commit");
        assert_eq!(SCENE.requests[usize::from(scene::LEAVE)].name, "leave");
        assert_eq!(SCENE.events[usize::from(scene::ARRIVED)].name, "arrived");
        assert_eq!(SCENE.events[usize::from(scene::LEFT)].name, "left");
        assert_eq!(SCENE.events[usize::from(scene::CLOSED)].name, "closed");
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
        assert_eq!(SceneKind::of(SceneKind::Overview as u32), Some(SceneKind::Overview));
        assert_eq!(Progress::of(Progress::Busy as u32), Some(Progress::Busy));
        assert_eq!(Phase::of(Phase::Canceled as u32), Some(Phase::Canceled));
        assert_eq!(Key::of(Key::Files as u32), Some(Key::Files));
        assert_eq!((Shot::of(Shot::Screen as u32), Shot::of(3)), (Some(Shot::Screen), None));
        assert_eq!((SceneKind::of(2), Progress::of(5), Phase::of(4)), (None, None, None));
        assert_eq!(Key::of(19), None);
        for (number, layout) in (1..).zip(Layout::ALL) {
            assert_eq!((Layout::of(number), layout.bit()), (Some(layout), 1 << number));
        }
        assert_eq!((Layout::of(0), Layout::of(7)), (None, None));
        for number in 0..4 {
            assert_eq!(CopyState::of(number).map(|state| state as u32), Some(number));
            assert_eq!(Pasted::of(number).map(|pasted| pasted as u32), Some(number));
        }
        assert_eq!((CopyState::of(4), Pasted::of(4)), (None, None));
        for number in 0..6 {
            assert_eq!(Acted::of(number) as u32, number);
        }
        assert_eq!(Acted::of(6), Acted::Refused);
        for number in 0..3 {
            assert_eq!(When::of(number).map(|when| when as u32), Some(number));
        }
        assert_eq!(When::of(3), None);
    }

    #[test]
    fn the_xml_says_how_long_each_text_and_side_may_be() {
        for said in [
            format!("An ID has at\n        most {ID_MOST} bytes"),
            format!("it has at most {NAME_MOST} bytes"),
            format!("for its number. It has at most {NAME_MOST} bytes"),
            format!("They have at most {SAID_MOST} bytes"),
            format!("the window's title, of at most {TITLE_MOST} bytes"),
            format!("It has at most {ACTING_MOST} bytes"),
            format!("There are at most {CAPTURING_MOST}."),
            format!("one longer than {LENGTH_MOST}"),
            format!("milliseconds, at most {FADE_MOST_MS}"),
            format!("all of them for {EVERY_DESKTOP:#x}"),
            format!("A surface has at most {PICTURES_MOST} pictures"),
            format!("A surface has at most {LEFT_OUT_MOST} boxes"),
            format!("Over so many milliseconds, at most {MOVE_MOST_MS}"),
            format!("covers what is under it,\n        of {WHOLE}"),
        ] {
            assert!(XML.contains(&said), "{said}");
        }
    }
}
