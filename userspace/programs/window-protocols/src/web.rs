// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_web_v1`: web pages in a program's window
//! (`protocols/dukovo-web-v1.xml`). The server is the web engine, which
//! runs beside the program, not the window server.

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

pub mod messages;

/// Where a program that may show web pages finds the engine.
pub const SOCKET: &str = "/system/live/web/engine";

const ARRAY: ArgumentType = ArgumentType::Array;
const FD: ArgumentType = ArgumentType::Fd;
const FIXED: ArgumentType = ArgumentType::Fixed;
const INT: ArgumentType = ArgumentType::Int;
const NEW: ArgumentType = ArgumentType::NewId;
const STR: ArgumentType = ArgumentType::Str(AllowNull::No);
const UINT: ArgumentType = ArgumentType::Uint;

/// A message of version 1.
const fn message(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// A message after which its object is gone.
const fn last(name: &'static str) -> MessageDesc {
    MessageDesc { is_destructor: true, ..message(name, &[]) }
}

/// A message that makes an object of the interface `made`.
const fn makes(name: &'static str, made: &'static Interface) -> MessageDesc {
    MessageDesc { child_interface: Some(made), ..message(name, &[NEW]) }
}

/// The most bytes of a message's only string.
pub const STRING_MOST: usize = 2048;
/// The most bytes of each string of a message that has several.
pub const STRINGS_MOST: usize = 1024;
/// The most pages a program has at once.
pub const PAGES_MOST: usize = 64;
/// The most origins of one kind a source has.
pub const ORIGINS_MOST: usize = 64;
/// The most bytes of a page of HTML that the program made.
pub const HTML_MOST: u32 = 16 << 20;
/// The most bytes of one form of what is pasted or dropped.
pub const OFFER_MOST: u32 = 64 << 20;
/// The most bytes of a call of the bridge, its reply and a posted text.
pub const JSON_MOST: u32 = 1 << 20;
/// The most units a view is wide or high.
pub const SIDE_MOST: u32 = 16384;

/// `dukovo_web_engine_v1`: the web engine, as one program has it.
pub static ENGINE: Interface = Interface {
    name: "dukovo_web_engine_v1",
    version: 1,
    requests: &[
        last("destroy"),
        message("set_look", &[UINT, UINT]),
        message("set_place", &[STR, STR]),
        makes("create_source", &SOURCE),
        message("clear", &[UINT, STR]),
    ],
    events: &[message("version", &[STR]), message("cleared", &[UINT])],
    c_ptr: None,
};

/// `dukovo_web_source_v1`: what a page is.
pub static SOURCE: Interface = Interface {
    name: "dukovo_web_source_v1",
    version: 1,
    requests: &[
        last("destroy"),
        message("set_address", &[STR]),
        message("set_asset", &[STR]),
        message("set_html", &[FD, UINT, STR]),
        message("add_site", &[STR]),
        message("add_bridge", &[STR]),
        message("add_script_origin", &[STR]),
        message("set_rules", &[UINT, UINT]),
        MessageDesc { is_destructor: true, ..makes("open", &PAGE) },
    ],
    events: &[],
    c_ptr: None,
};

/// `dukovo_web_page_v1`: a page.
pub static PAGE: Interface = Interface {
    name: "dukovo_web_page_v1",
    version: 1,
    requests: &[
        last("destroy"),
        message("set_size", &[UINT, UINT, UINT]),
        message("set_screen", &[UINT, UINT]),
        message("set_shown", &[UINT]),
        message("frame", &[UINT, UINT, UINT]),
        message("release", &[UINT]),
        message("load", &[STR]),
        message("load_html", &[FD, UINT, STR]),
        message("go", &[UINT]),
        message("load_remote", &[]),
        message("focus", &[UINT]),
        message("pointer", &[UINT, FIXED, FIXED, UINT]),
        message("pointer_left", &[UINT]),
        message("button", &[UINT, UINT, UINT, UINT]),
        message("scroll", &[UINT, FIXED, FIXED, UINT, UINT]),
        message("touch", &[UINT, UINT, UINT, FIXED, FIXED]),
        message("key", &[UINT, UINT, UINT, UINT, STR, UINT, UINT]),
        message("compose", &[STR, UINT, UINT]),
        message("type", &[UINT, UINT, STR]),
        message("edit", &[UINT]),
        message("offer", &[STR, FD, UINT]),
        message("offer_file", &[STR, FD]),
        message("paste", &[UINT]),
        message("drag_over", &[FIXED, FIXED, UINT, UINT]),
        message("drag_left", &[]),
        message("drop", &[]),
        message("drag_ended", &[UINT]),
        message("pick", &[UINT, UINT]),
        message("find", &[STR, UINT]),
        message("find_next", &[UINT]),
        message("set_zoom", &[UINT]),
        message("print", &[UINT, UINT, UINT, UINT, UINT, STR]),
        message("answer", &[UINT, UINT]),
        message("answer_text", &[UINT, STR]),
        message("answer_name", &[UINT, STR, STR]),
        message("answer_files", &[UINT]),
        message("answer_download", &[UINT, FD]),
        message("answer_call", &[UINT, FD, UINT]),
        message("refuse_call", &[UINT, STR]),
        message("post", &[FD, UINT]),
        message("set_muted", &[UINT]),
        message("set_described", &[UINT]),
        message("act", &[UINT, UINT, STR]),
    ],
    events: &[
        message("buffer", &[UINT, FD, UINT, UINT, UINT]),
        message("buffer_gone", &[UINT]),
        message("surface", &[UINT, INT, INT, UINT, UINT]),
        message("picture", &[UINT, UINT, ARRAY]),
        message("wants_frame", &[]),
        message("address", &[STR, UINT]),
        message("title", &[STR]),
        message("state", &[UINT, UINT]),
        message("failed", &[UINT, STR]),
        message("security", &[UINT]),
        message("can", &[UINT]),
        message("zoom", &[UINT]),
        message("natural_size", &[UINT, UINT]),
        message("held_back", &[]),
        message("audible", &[UINT]),
        message("cursor", &[UINT]),
        message("cursor_picture", &[FD, UINT, UINT, INT, INT]),
        message("hint", &[STR, STR]),
        message("key_unused", &[UINT]),
        message("focus_left", &[UINT]),
        message("field", &[UINT, INT, INT, INT, INT]),
        message("field_text", &[STR, UINT, UINT]),
        message("copied", &[STR, FD, UINT]),
        message("copy", &[UINT]),
        message("selected", &[STR]),
        message("drag_takes", &[UINT]),
        message("drag_began", &[UINT, FD, UINT, UINT, INT, INT]),
        message("menu", &[UINT, UINT, INT, INT, STR]),
        message("found", &[UINT, UINT]),
        message("printed", &[UINT, FD, UINT]),
        message("dialog", &[UINT, UINT, STR, STR, STR]),
        message("wants_name", &[UINT, STR, STR]),
        message("wants_files", &[UINT, UINT, STR]),
        message("wants_download", &[UINT, STR, STR, STR, UINT, UINT]),
        message("download", &[UINT, UINT, UINT, UINT]),
        message("wants_permission", &[UINT, UINT, STR]),
        message("navigates", &[UINT, STR, UINT, UINT]),
        message("call", &[UINT, STR, STR, FD, UINT]),
        message("closed", &[UINT]),
        message("tree", &[FD, UINT]),
    ],
    c_ptr: None,
};

/// The numbers of the engine's requests and events.
pub mod engine {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `set_look`: look, accent.
    pub const SET_LOOK: u16 = 1;
    /// The request `set_place`: languages, time zone.
    pub const SET_PLACE: u16 = 2;
    /// The request `create_source`: id.
    pub const CREATE_SOURCE: u16 = 3;
    /// The request `clear`: number, origin.
    pub const CLEAR: u16 = 4;
    /// The event `version`: words.
    pub const VERSION: u16 = 0;
    /// The event `cleared`: number.
    pub const CLEARED: u16 = 1;
}

/// The numbers of a source's requests.
pub mod source {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `set_address`: address.
    pub const SET_ADDRESS: u16 = 1;
    /// The request `set_asset`: name.
    pub const SET_ASSET: u16 = 2;
    /// The request `set_html`: file, size, base.
    pub const SET_HTML: u16 = 3;
    /// The request `add_site`: origin.
    pub const ADD_SITE: u16 = 4;
    /// The request `add_bridge`: origin.
    pub const ADD_BRIDGE: u16 = 5;
    /// The request `add_script_origin`: origin.
    pub const ADD_SCRIPT_ORIGIN: u16 = 6;
    /// The request `set_rules`: flags, remote pictures.
    pub const SET_RULES: u16 = 7;
    /// The request `open`: id.
    pub const OPEN: u16 = 8;
}

/// The numbers of a page's requests and events.
pub mod page {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The request `set_size`: width, height, scale.
    pub const SET_SIZE: u16 = 1;
    /// The request `set_screen`: width, height.
    pub const SET_SCREEN: u16 = 2;
    /// The request `set_shown`: shown.
    pub const SET_SHOWN: u16 = 3;
    /// The request `frame`: time high, time low, interval.
    pub const FRAME: u16 = 4;
    /// The request `release`: buffer.
    pub const RELEASE: u16 = 5;
    /// The request `load`: address.
    pub const LOAD: u16 = 6;
    /// The request `load_html`: file, size, base.
    pub const LOAD_HTML: u16 = 7;
    /// The request `go`: step.
    pub const GO: u16 = 8;
    /// The request `load_remote`.
    pub const LOAD_REMOTE: u16 = 9;
    /// The request `focus`: focus.
    pub const FOCUS: u16 = 10;
    /// The request `pointer`: time, x, y, modifiers.
    pub const POINTER: u16 = 11;
    /// The request `pointer_left`: time.
    pub const POINTER_LEFT: u16 = 12;
    /// The request `button`: time, button, pressed, clicks.
    pub const BUTTON: u16 = 13;
    /// The request `scroll`: time, x, y, source, phase.
    pub const SCROLL: u16 = 14;
    /// The request `touch`: time, finger, phase, x, y.
    pub const TOUCH: u16 = 15;
    /// The request `key`: number, time, key, symbol, text, pressed, modifiers.
    pub const KEY: u16 = 16;
    /// The request `compose`: text, begin, end.
    pub const COMPOSE: u16 = 17;
    /// The request `type`: before, after, text.
    pub const TYPE: u16 = 18;
    /// The request `edit`: edit.
    pub const EDIT: u16 = 19;
    /// The request `offer`: type, file, size.
    pub const OFFER: u16 = 20;
    /// The request `offer_file`: name, file.
    pub const OFFER_FILE: u16 = 21;
    /// The request `paste`: plain.
    pub const PASTE: u16 = 22;
    /// The request `drag_over`: x, y, allowed, modifiers.
    pub const DRAG_OVER: u16 = 23;
    /// The request `drag_left`.
    pub const DRAG_LEFT: u16 = 24;
    /// The request `drop`.
    pub const DROP: u16 = 25;
    /// The request `drag_ended`: done.
    pub const DRAG_ENDED: u16 = 26;
    /// The request `pick`: menu, pick.
    pub const PICK: u16 = 27;
    /// The request `find`: text, match case.
    pub const FIND: u16 = 28;
    /// The request `find_next`: backward.
    pub const FIND_NEXT: u16 = 29;
    /// The request `set_zoom`: zoom.
    pub const SET_ZOOM: u16 = 30;
    /// The request `print`: number, width, height, margin, grounds, pages.
    pub const PRINT: u16 = 31;
    /// The request `answer`: question, answer.
    pub const ANSWER: u16 = 32;
    /// The request `answer_text`: question, text.
    pub const ANSWER_TEXT: u16 = 33;
    /// The request `answer_name`: question, name, password.
    pub const ANSWER_NAME: u16 = 34;
    /// The request `answer_files`: question.
    pub const ANSWER_FILES: u16 = 35;
    /// The request `answer_download`: question, file.
    pub const ANSWER_DOWNLOAD: u16 = 36;
    /// The request `answer_call`: question, file, size.
    pub const ANSWER_CALL: u16 = 37;
    /// The request `refuse_call`: question, words.
    pub const REFUSE_CALL: u16 = 38;
    /// The request `post`: file, size.
    pub const POST: u16 = 39;
    /// The request `set_muted`: muted.
    pub const SET_MUTED: u16 = 40;
    /// The request `set_described`: described.
    pub const SET_DESCRIBED: u16 = 41;
    /// The request `act`: node, action, argument.
    pub const ACT: u16 = 42;
    /// The event `buffer`: buffer, file, width, height, stride.
    pub const BUFFER: u16 = 0;
    /// The event `buffer_gone`: buffer.
    pub const BUFFER_GONE: u16 = 1;
    /// The event `surface`: surface, x, y, width, height.
    pub const SURFACE: u16 = 2;
    /// The event `picture`: surface, buffer, damage.
    pub const PICTURE: u16 = 3;
    /// The event `wants_frame`.
    pub const WANTS_FRAME: u16 = 4;
    /// The event `address`: address, whole.
    pub const ADDRESS: u16 = 5;
    /// The event `title`: title.
    pub const TITLE: u16 = 6;
    /// The event `state`: state, progress.
    pub const STATE: u16 = 7;
    /// The event `failed`: reason, words.
    pub const FAILED: u16 = 8;
    /// The event `security`: security.
    pub const SECURITY: u16 = 9;
    /// The event `can`: can.
    pub const CAN: u16 = 10;
    /// The event `zoom`: zoom.
    pub const ZOOM: u16 = 11;
    /// The event `natural_size`: width, height.
    pub const NATURAL_SIZE: u16 = 12;
    /// The event `held_back`.
    pub const HELD_BACK: u16 = 13;
    /// The event `audible`: audible.
    pub const AUDIBLE: u16 = 14;
    /// The event `cursor`: shape.
    pub const CURSOR: u16 = 15;
    /// The event `cursor_picture`: file, width, height, x, y.
    pub const CURSOR_PICTURE: u16 = 16;
    /// The event `hint`: words, link.
    pub const HINT: u16 = 17;
    /// The event `key_unused`: number.
    pub const KEY_UNUSED: u16 = 18;
    /// The event `focus_left`: backward.
    pub const FOCUS_LEFT: u16 = 19;
    /// The event `field`: field, x, y, width, height.
    pub const FIELD: u16 = 20;
    /// The event `field_text`: text, cursor, anchor.
    pub const FIELD_TEXT: u16 = 21;
    /// The event `copied`: type, file, size.
    pub const COPIED: u16 = 22;
    /// The event `copy`: person.
    pub const COPY: u16 = 23;
    /// The event `selected`: text.
    pub const SELECTED: u16 = 24;
    /// The event `drag_takes`: does.
    pub const DRAG_TAKES: u16 = 25;
    /// The event `drag_began`: allowed, file, width, height, x, y.
    pub const DRAG_BEGAN: u16 = 26;
    /// The event `menu`: menu, on, x, y, link.
    pub const MENU: u16 = 27;
    /// The event `found`: count, current.
    pub const FOUND: u16 = 28;
    /// The event `printed`: number, file, size.
    pub const PRINTED: u16 = 29;
    /// The event `dialog`: question, dialog, origin, words, given.
    pub const DIALOG: u16 = 30;
    /// The event `wants_name`: question, origin, words.
    pub const WANTS_NAME: u16 = 31;
    /// The event `wants_files`: question, files, types.
    pub const WANTS_FILES: u16 = 32;
    /// The event `wants_download`: question, origin, name, type, size high, size low.
    pub const WANTS_DOWNLOAD: u16 = 33;
    /// The event `download`: question, transfer, size high, size low.
    pub const DOWNLOAD: u16 = 34;
    /// The event `wants_permission`: question, permission, origin.
    pub const WANTS_PERMISSION: u16 = 35;
    /// The event `navigates`: question, address, way, person.
    pub const NAVIGATES: u16 = 36;
    /// The event `call`: question, origin, command, file, size.
    pub const CALL: u16 = 37;
    /// The event `closed`: question.
    pub const CLOSED: u16 = 38;
    /// The event `tree`: file, size.
    pub const TREE: u16 = 39;
}

/// An enum of the protocol whose values count up from 0.
macro_rules! values {
    ($(#[$about:meta])* $name:ident { $($(#[$says:meta])* $entry:ident,)* }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$says])* $entry,)*
        }

        impl $name {
            /// Every one, in the order of their values.
            pub const ALL: &'static [$name] = &[$($name::$entry),*];

            /// The one `value` names, if this version names one by it.
            pub fn of(value: u32) -> Option<$name> {
                $name::ALL.get(usize::try_from(value).ok()?).copied()
            }
        }
    };
}

/// The errors of the engine.
pub mod engine_error {
    /// More than 64 pages at once.
    pub const TOO_MANY_PAGES: u32 = 0;
    /// A value the protocol does not allow.
    pub const INVALID: u32 = 1;
}

/// The bits of `look`.
pub mod look {
    /// Light words on dark.
    pub const DARK: u32 = 1;
    /// Plain grounds and strong lines.
    pub const HIGH_CONTRAST: u32 = 2;
    /// Nothing slides or flies.
    pub const REDUCED_MOTION: u32 = 4;
    /// Nothing shows through.
    pub const REDUCED_TRANSPARENCY: u32 = 8;
}

/// The errors of a source.
pub mod source_error {
    /// Opened without an address, an asset or html.
    pub const NOTHING: u32 = 0;
    /// A value the protocol does not allow.
    pub const INVALID: u32 = 1;
    /// More than 64 origins.
    pub const TOO_MANY: u32 = 2;
}

/// The bits of `flags`.
pub mod rules {
    /// A store of its own, in memory, gone with the page.
    pub const PRIVATE: u32 = 1;
    /// HTML may run scripts; other pages always may.
    pub const SCRIPTS: u32 = 2;
    /// Every `https` origin is a site, for a window in which a person signs
    /// in, where one provider sends them on to another.
    pub const ANYWHERE: u32 = 4;
}

values! {
    /// `remote_pictures`: what HTML may load from elsewhere.
    RemotePictures {
        /// Nothing until load_remote; held_back tells of it.
        Ask,
        /// Everything.
        Always,
        /// Nothing, and nothing is told.
        Never,
    }
}

/// The errors of a page.
pub mod page_error {
    /// A value the protocol does not allow.
    pub const INVALID: u32 = 0;
    /// A file larger than the message allows.
    pub const TOO_LARGE: u32 = 1;
}

values! {
    /// `step`.
    Step {
        /// Stop loading.
        Stop,
        /// Load again.
        Reload,
        /// Load again and take nothing from the cache.
        ReloadAll,
        /// One page back.
        Back,
        /// One page forward.
        Forward,
    }
}

values! {
    /// `state`.
    State {
        /// Loading.
        Loading,
        /// Loaded.
        Loaded,
        /// See the failed event.
        Failed,
    }
}

/// The bits of `can`: what would do something now.
pub mod can {
    /// Back.
    pub const BACK: u32 = 1;
    /// Forward.
    pub const FORWARD: u32 = 2;
    /// Undo.
    pub const UNDO: u32 = 4;
    /// Redo.
    pub const REDO: u32 = 8;
    /// Cut.
    pub const CUT: u32 = 16;
    /// Copy.
    pub const COPY: u32 = 32;
    /// Paste.
    pub const PASTE: u32 = 64;
}

values! {
    /// `reason`: why a page is not there.
    Reason {
        /// There is no network.
        NoNetwork,
        /// The address names no computer.
        NoSuchName,
        /// The site does not answer.
        NoAnswer,
        /// The site cannot prove who it is.
        NotSecure,
        /// The program may not go there.
        NotAllowed,
        /// No such asset.
        NotFound,
        /// Other.
        Other,
        /// The page's process ended.
        Crashed,
        /// The page's process used all it may.
        OutOfMemory,
    }
}

values! {
    /// `security`.
    Security {
        /// Nothing to say, as for HTML.
        None,
        /// The program's own page.
        Bundle,
        /// Https, with a certificate the system trusts.
        Secure,
        /// Https, with parts that came without it.
        Mixed,
    }
}

values! {
    /// `focus`.
    Focus {
        /// Lost.
        Lost,
        /// Where it was last.
        Given,
        /// At the page's first control.
        First,
        /// At the page's last control.
        Last,
    }
}

/// The bits of `modifiers`.
pub mod modifiers {
    /// Shift.
    pub const SHIFT: u32 = 1;
    /// Control.
    pub const CONTROL: u32 = 2;
    /// Alt.
    pub const ALT: u32 = 4;
    /// Super.
    pub const SUPER: u32 = 8;
    /// Alt graph.
    pub const ALT_GRAPH: u32 = 16;
    /// Caps lock.
    pub const CAPS_LOCK: u32 = 32;
    /// Num lock.
    pub const NUM_LOCK: u32 = 64;
    /// A key that is held.
    pub const REPEAT: u32 = 128;
}

values! {
    /// `scroll_source`.
    ScrollSource {
        /// A wheel, in its clicks.
        Wheel,
        /// Two fingers on a touchpad.
        Finger,
    }
}

values! {
    /// `phase`.
    Phase {
        /// Began.
        Began,
        /// Moved.
        Moved,
        /// Ended.
        Ended,
        /// Canceled.
        Canceled,
    }
}

values! {
    /// `edit`.
    Edit {
        /// Undo.
        Undo,
        /// Redo.
        Redo,
        /// Cut.
        Cut,
        /// Copy.
        Copy,
        /// Delete.
        Delete,
        /// Select all.
        SelectAll,
    }
}

values! {
    /// `pick`: what a context menu can do.
    Pick {
        /// Open link.
        OpenLink,
        /// Copy link.
        CopyLink,
        /// Copy picture.
        CopyPicture,
        /// Save picture.
        SavePicture,
    }
}

/// The bits of `menu`: what a context menu is on.
pub mod menu {
    /// Link.
    pub const LINK: u32 = 1;
    /// Picture.
    pub const PICTURE: u32 = 2;
    /// Selection.
    pub const SELECTION: u32 = 4;
    /// A place to type.
    pub const FIELD: u32 = 8;
}

values! {
    /// `field`: what the person is typing into.
    Field {
        /// Nothing that takes text.
        None,
        /// Text.
        Text,
        /// Text of many lines.
        Lines,
        /// Password.
        Password,
        /// Number.
        Number,
        /// Telephone.
        Telephone,
        /// A web address.
        Address,
        /// Email.
        Email,
        /// Search.
        Search,
    }
}

/// The bits of `drag`: what a drag may do.
pub mod drag {
    /// Copy.
    pub const COPY: u32 = 1;
    /// Move.
    pub const MOVE: u32 = 2;
    /// Link.
    pub const LINK: u32 = 4;
}

values! {
    /// `dialog`.
    Dialog {
        /// Words and OK.
        Alert,
        /// Words, OK and Cancel.
        Confirm,
        /// Words and a field.
        Prompt,
        /// The page holds something that is not saved.
        Leave,
    }
}

values! {
    /// `files`.
    HowMany {
        /// One.
        One,
        /// Many.
        Many,
    }
}

values! {
    /// `permission`.
    Permission {
        /// Camera.
        Camera,
        /// Microphone.
        Microphone,
        /// Camera and microphone.
        CameraAndMicrophone,
        /// Location.
        Location,
        /// Notifications.
        Notifications,
    }
}

values! {
    /// `way`: how a page wants to go somewhere.
    Way {
        /// In its own place.
        Link,
        /// In a new window.
        Window,
    }
}

values! {
    /// `transfer`: how a download stands.
    Transfer {
        /// Running.
        Running,
        /// Done.
        Done,
        /// Failed.
        Failed,
    }
}

values! {
    /// `answer`.
    Reply {
        /// No.
        No,
        /// Yes.
        Yes,
        /// No, and the page is not to ask again.
        NoMore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-web-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let engine = [
            ("error.too_many_pages", engine_error::TOO_MANY_PAGES),
            ("error.invalid", engine_error::INVALID),
            ("look.dark", look::DARK),
            ("look.high_contrast", look::HIGH_CONTRAST),
            ("look.reduced_motion", look::REDUCED_MOTION),
            ("look.reduced_transparency", look::REDUCED_TRANSPARENCY),
        ];
        let source = [
            ("error.nothing", source_error::NOTHING),
            ("error.invalid", source_error::INVALID),
            ("error.too_many", source_error::TOO_MANY),
            ("flags.private", rules::PRIVATE),
            ("flags.scripts", rules::SCRIPTS),
            ("flags.anywhere", rules::ANYWHERE),
            ("remote_pictures.ask", RemotePictures::Ask as u32),
            ("remote_pictures.always", RemotePictures::Always as u32),
            ("remote_pictures.never", RemotePictures::Never as u32),
        ];
        let page = [
            ("error.invalid", page_error::INVALID),
            ("error.too_large", page_error::TOO_LARGE),
            ("step.stop", Step::Stop as u32),
            ("step.reload", Step::Reload as u32),
            ("step.reload_all", Step::ReloadAll as u32),
            ("step.back", Step::Back as u32),
            ("step.forward", Step::Forward as u32),
            ("state.loading", State::Loading as u32),
            ("state.loaded", State::Loaded as u32),
            ("state.failed", State::Failed as u32),
            ("can.back", can::BACK),
            ("can.forward", can::FORWARD),
            ("can.undo", can::UNDO),
            ("can.redo", can::REDO),
            ("can.cut", can::CUT),
            ("can.copy", can::COPY),
            ("can.paste", can::PASTE),
            ("reason.no_network", Reason::NoNetwork as u32),
            ("reason.no_such_name", Reason::NoSuchName as u32),
            ("reason.no_answer", Reason::NoAnswer as u32),
            ("reason.not_secure", Reason::NotSecure as u32),
            ("reason.not_allowed", Reason::NotAllowed as u32),
            ("reason.not_found", Reason::NotFound as u32),
            ("reason.other", Reason::Other as u32),
            ("reason.crashed", Reason::Crashed as u32),
            ("reason.out_of_memory", Reason::OutOfMemory as u32),
            ("security.none", Security::None as u32),
            ("security.bundle", Security::Bundle as u32),
            ("security.secure", Security::Secure as u32),
            ("security.mixed", Security::Mixed as u32),
            ("focus.lost", Focus::Lost as u32),
            ("focus.given", Focus::Given as u32),
            ("focus.first", Focus::First as u32),
            ("focus.last", Focus::Last as u32),
            ("modifiers.shift", modifiers::SHIFT),
            ("modifiers.control", modifiers::CONTROL),
            ("modifiers.alt", modifiers::ALT),
            ("modifiers.super", modifiers::SUPER),
            ("modifiers.alt_graph", modifiers::ALT_GRAPH),
            ("modifiers.caps_lock", modifiers::CAPS_LOCK),
            ("modifiers.num_lock", modifiers::NUM_LOCK),
            ("modifiers.repeat", modifiers::REPEAT),
            ("scroll_source.wheel", ScrollSource::Wheel as u32),
            ("scroll_source.finger", ScrollSource::Finger as u32),
            ("phase.began", Phase::Began as u32),
            ("phase.moved", Phase::Moved as u32),
            ("phase.ended", Phase::Ended as u32),
            ("phase.canceled", Phase::Canceled as u32),
            ("edit.undo", Edit::Undo as u32),
            ("edit.redo", Edit::Redo as u32),
            ("edit.cut", Edit::Cut as u32),
            ("edit.copy", Edit::Copy as u32),
            ("edit.delete", Edit::Delete as u32),
            ("edit.select_all", Edit::SelectAll as u32),
            ("pick.open_link", Pick::OpenLink as u32),
            ("pick.copy_link", Pick::CopyLink as u32),
            ("pick.copy_picture", Pick::CopyPicture as u32),
            ("pick.save_picture", Pick::SavePicture as u32),
            ("menu.link", menu::LINK),
            ("menu.picture", menu::PICTURE),
            ("menu.selection", menu::SELECTION),
            ("menu.field", menu::FIELD),
            ("field.none", Field::None as u32),
            ("field.text", Field::Text as u32),
            ("field.lines", Field::Lines as u32),
            ("field.password", Field::Password as u32),
            ("field.number", Field::Number as u32),
            ("field.telephone", Field::Telephone as u32),
            ("field.address", Field::Address as u32),
            ("field.email", Field::Email as u32),
            ("field.search", Field::Search as u32),
            ("drag.copy", drag::COPY),
            ("drag.move", drag::MOVE),
            ("drag.link", drag::LINK),
            ("dialog.alert", Dialog::Alert as u32),
            ("dialog.confirm", Dialog::Confirm as u32),
            ("dialog.prompt", Dialog::Prompt as u32),
            ("dialog.leave", Dialog::Leave as u32),
            ("files.one", HowMany::One as u32),
            ("files.many", HowMany::Many as u32),
            ("permission.camera", Permission::Camera as u32),
            ("permission.microphone", Permission::Microphone as u32),
            ("permission.camera_and_microphone", Permission::CameraAndMicrophone as u32),
            ("permission.location", Permission::Location as u32),
            ("permission.notifications", Permission::Notifications as u32),
            ("way.link", Way::Link as u32),
            ("way.window", Way::Window as u32),
            ("transfer.running", Transfer::Running as u32),
            ("transfer.done", Transfer::Done as u32),
            ("transfer.failed", Transfer::Failed as u32),
            ("answer.no", Reply::No as u32),
            ("answer.yes", Reply::Yes as u32),
            ("answer.no_more", Reply::NoMore as u32),
        ];
        let written = vec![
            xml::written(&ENGINE, &engine),
            xml::written(&SOURCE, &source),
            xml::written(&PAGE, &page),
        ];
        assert_eq!(written, xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        let numbers = [
            engine::DESTROY,
            engine::SET_LOOK,
            engine::SET_PLACE,
            engine::CREATE_SOURCE,
            engine::CLEAR,
        ];
        let names = ["destroy", "set_look", "set_place", "create_source", "clear"];
        numbered(ENGINE.requests, &numbers, &names);
        let numbers = [engine::VERSION, engine::CLEARED];
        let names = ["version", "cleared"];
        numbered(ENGINE.events, &numbers, &names);
        let numbers = [
            source::DESTROY,
            source::SET_ADDRESS,
            source::SET_ASSET,
            source::SET_HTML,
            source::ADD_SITE,
            source::ADD_BRIDGE,
            source::ADD_SCRIPT_ORIGIN,
            source::SET_RULES,
            source::OPEN,
        ];
        let names = [
            "destroy",
            "set_address",
            "set_asset",
            "set_html",
            "add_site",
            "add_bridge",
            "add_script_origin",
            "set_rules",
            "open",
        ];
        numbered(SOURCE.requests, &numbers, &names);
        let numbers = [
            page::DESTROY,
            page::SET_SIZE,
            page::SET_SCREEN,
            page::SET_SHOWN,
            page::FRAME,
            page::RELEASE,
            page::LOAD,
            page::LOAD_HTML,
            page::GO,
            page::LOAD_REMOTE,
            page::FOCUS,
            page::POINTER,
            page::POINTER_LEFT,
            page::BUTTON,
            page::SCROLL,
            page::TOUCH,
            page::KEY,
            page::COMPOSE,
            page::TYPE,
            page::EDIT,
            page::OFFER,
            page::OFFER_FILE,
            page::PASTE,
            page::DRAG_OVER,
            page::DRAG_LEFT,
            page::DROP,
            page::DRAG_ENDED,
            page::PICK,
            page::FIND,
            page::FIND_NEXT,
            page::SET_ZOOM,
            page::PRINT,
            page::ANSWER,
            page::ANSWER_TEXT,
            page::ANSWER_NAME,
            page::ANSWER_FILES,
            page::ANSWER_DOWNLOAD,
            page::ANSWER_CALL,
            page::REFUSE_CALL,
            page::POST,
            page::SET_MUTED,
            page::SET_DESCRIBED,
            page::ACT,
        ];
        let names = [
            "destroy",
            "set_size",
            "set_screen",
            "set_shown",
            "frame",
            "release",
            "load",
            "load_html",
            "go",
            "load_remote",
            "focus",
            "pointer",
            "pointer_left",
            "button",
            "scroll",
            "touch",
            "key",
            "compose",
            "type",
            "edit",
            "offer",
            "offer_file",
            "paste",
            "drag_over",
            "drag_left",
            "drop",
            "drag_ended",
            "pick",
            "find",
            "find_next",
            "set_zoom",
            "print",
            "answer",
            "answer_text",
            "answer_name",
            "answer_files",
            "answer_download",
            "answer_call",
            "refuse_call",
            "post",
            "set_muted",
            "set_described",
            "act",
        ];
        numbered(PAGE.requests, &numbers, &names);
        let numbers = [
            page::BUFFER,
            page::BUFFER_GONE,
            page::SURFACE,
            page::PICTURE,
            page::WANTS_FRAME,
            page::ADDRESS,
            page::TITLE,
            page::STATE,
            page::FAILED,
            page::SECURITY,
            page::CAN,
            page::ZOOM,
            page::NATURAL_SIZE,
            page::HELD_BACK,
            page::AUDIBLE,
            page::CURSOR,
            page::CURSOR_PICTURE,
            page::HINT,
            page::KEY_UNUSED,
            page::FOCUS_LEFT,
            page::FIELD,
            page::FIELD_TEXT,
            page::COPIED,
            page::COPY,
            page::SELECTED,
            page::DRAG_TAKES,
            page::DRAG_BEGAN,
            page::MENU,
            page::FOUND,
            page::PRINTED,
            page::DIALOG,
            page::WANTS_NAME,
            page::WANTS_FILES,
            page::WANTS_DOWNLOAD,
            page::DOWNLOAD,
            page::WANTS_PERMISSION,
            page::NAVIGATES,
            page::CALL,
            page::CLOSED,
            page::TREE,
        ];
        let names = [
            "buffer",
            "buffer_gone",
            "surface",
            "picture",
            "wants_frame",
            "address",
            "title",
            "state",
            "failed",
            "security",
            "can",
            "zoom",
            "natural_size",
            "held_back",
            "audible",
            "cursor",
            "cursor_picture",
            "hint",
            "key_unused",
            "focus_left",
            "field",
            "field_text",
            "copied",
            "copy",
            "selected",
            "drag_takes",
            "drag_began",
            "menu",
            "found",
            "printed",
            "dialog",
            "wants_name",
            "wants_files",
            "wants_download",
            "download",
            "wants_permission",
            "navigates",
            "call",
            "closed",
            "tree",
        ];
        numbered(PAGE.events, &numbers, &names);
    }

    /// Holds each of `numbers` to the message of the name beside it.
    fn numbered(messages: &[MessageDesc], numbers: &[u16], names: &[&str]) {
        assert_eq!((messages.len(), numbers.len()), (names.len(), names.len()));
        for (number, name) in numbers.iter().zip(names) {
            assert_eq!(messages[usize::from(*number)].name, *name);
        }
    }

    /// A message of the wire is 4,096 bytes at the most, its strings among
    /// them.
    #[test]
    fn every_message_fits_the_wire() {
        for interface in [&ENGINE, &SOURCE, &PAGE] {
            for message in interface.requests.iter().chain(interface.events) {
                let strings = message.signature.iter().filter(|kind| **kind == STR).count();
                let most = if strings == 1 { STRING_MOST } else { strings * STRINGS_MOST };
                assert!(8 + most + 8 * message.signature.len() <= 4096, "{}", message.name);
            }
        }
    }

    #[test]
    fn the_xml_says_the_same_limits() {
        for limit in [
            format!("at most {STRING_MOST} bytes"),
            format!("most {STRINGS_MOST} in a message"),
            format!("more than {PAGES_MOST} pages"),
            format!("more than {ORIGINS_MOST} origins"),
            format!("of at most {HTML_MOST} bytes"),
            format!("of at most {OFFER_MOST} bytes"),
            format!("at most {JSON_MOST} bytes"),
            format!("1 to {SIDE_MOST} each"),
        ] {
            assert!(XML.contains(&limit), "{limit}");
        }
    }

    #[test]
    fn values_are_read_from_their_numbers() {
        for (value, reason) in (0..).zip(Reason::ALL) {
            assert_eq!((*reason as u32, Reason::of(value)), (value, Some(*reason)));
        }
        assert_eq!((Reason::of(9), Reply::of(3)), (None, None));
    }
}
