// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page is opened at, what it is asked and what it tells, each as one
//! value, whether or not an engine can be there to hear it.
//!
//! The protocol's file, `protocols/dukovo-web-v1.xml`, says what each means.
//! The fields are the arguments in their order.

use std::fs::File;

use super::{
    Dialog, Edit, Field, Focus, HowMany, Permission, Phase, Pick, Reason, RemotePictures, Reply,
    ScrollSource, Security, State, Step, Transfer, Way,
};
#[cfg(any(target_os = "linux", target_os = "radix"))]
use crate::client::web::part::{Give, Given, NotSent, Received, Take, checked, page};

/// What hears of a page, on the thread that reads the connection.
pub trait Ears: Send + Sync {
    /// The page tells this.
    fn hear(&self, told: Told);

    /// The connection is gone, and the page with it.
    fn lost(&self);
}

/// What a page is opened at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// The page of a site.
    Address(String),
    /// A file of the bundle's web folder.
    Asset(String),
    /// HTML, and the address its links are relative to, which may be empty.
    Html(String, String),
}

/// All that is to be known of a page before any of it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// What the page is.
    pub start: Start,
    /// The origins whose links open in the view: the page's own where there
    /// are none.
    pub sites: Vec<String>,
    /// Whether every `https` origin is one of them.
    pub goes_anywhere: bool,
    /// The origins whose pages may call the program.
    pub bridge: Vec<String>,
    /// The origins an asset may load scripts from.
    pub scripts_from: Vec<String>,
    /// Whether it has a store of its own, which goes with it.
    pub is_private: bool,
    /// Whether HTML may run scripts.
    pub runs_scripts: bool,
    /// What HTML loads from elsewhere.
    pub remote_pictures: RemotePictures,
}

macro_rules! asks {
    ($($(#[$says:meta])* $name:ident $({ $($field:ident: $kind:ty),* $(,)? })? = $opcode:ident,)*) => {
        /// What a program asks of a page.
        #[derive(Debug)]
        #[expect(missing_docs, reason = "the fields are the arguments that the protocol explains")]
        pub enum Ask {
            $($(#[$says])* $name $({ $($field: $kind),* })?,)*
        }

        #[cfg(any(target_os = "linux", target_os = "radix"))]
        impl Ask {
            /// Its number and its arguments.
            pub(crate) fn sent(&self) -> Result<(u16, Vec<Given>), NotSent> {
                let mut args = Vec::new();
                let opcode = match self {
                    $(Ask::$name $({ $($field),* })? => {
                        $($($field.give(&mut args)?;)*)?
                        page::$opcode
                    })*
                };
                Ok((opcode, checked(args)?))
            }
        }
    };
}

macro_rules! tells {
    ($($(#[$says:meta])* $name:ident $({ $($field:ident: $kind:ty),* $(,)? })? = $opcode:ident,)*) => {
        /// What a page tells its program.
        #[derive(Debug)]
        #[expect(missing_docs, reason = "the fields are the arguments that the protocol explains")]
        pub enum Told {
            $($(#[$says])* $name $({ $($field: $kind),* })?,)*
        }

        #[cfg(any(target_os = "linux", target_os = "radix"))]
        impl Told {
            /// The event `event`, unless a value in it is none that the
            /// protocol has.
            pub(crate) fn from_sent(event: Received) -> Option<Told> {
                #[allow(unused_mut, unused_variables, reason = "an event may have no arguments")]
                let mut args = event.args.into_iter().collect::<Vec<_>>().into_iter();
                match event.opcode {
                    $(page::$opcode => Some(Told::$name $({
                        $($field: <$kind>::take(&mut args)?),*
                    })?),)*
                    _ => None,
                }
            }
        }
    };
}

asks! {
    /// The view is this large, with `scale` 120ths of a pixel to a unit.
    SetSize { width: u32, height: u32, scale: u32 } = SET_SIZE,
    /// What the page opens goes no further from the view's corner.
    SetScreen { width: u32, height: u32 } = SET_SCREEN,
    /// Whether anybody can see it.
    SetShown { shown: bool } = SET_SHOWN,
    /// It may draw a picture that shows at `time`, in microseconds.
    Frame { time: u64, interval: u32 } = FRAME,
    /// The program is done with a buffer.
    Release { buffer: u32 } = RELEASE,
    /// Go to an address.
    Load { address: String } = LOAD,
    /// Show HTML in its place.
    LoadHtml { file: File, size: u32, base: String } = LOAD_HTML,
    /// Stop, load again, go back or forward.
    Go { step: Step } = GO,
    /// Load what was held back.
    LoadRemote = LOAD_REMOTE,
    /// It has the keyboard, or lost it.
    Focus { focus: Focus } = FOCUS,
    /// The pointer is here.
    Pointer { time: u32, x: f64, y: f64, modifiers: u32 } = POINTER,
    /// The pointer went away.
    PointerLeft { time: u32 } = POINTER_LEFT,
    /// A button went down or up.
    Button { time: u32, button: u32, pressed: bool, clicks: u32 } = BUTTON,
    /// It is to move by so much.
    Scroll { time: u32, x: f64, y: f64, source: ScrollSource, phase: Phase } = SCROLL,
    /// A finger on the screen.
    Touch { time: u32, finger: u32, phase: Phase, x: f64, y: f64 } = TOUCH,
    /// A key went down or up.
    Key {
        number: u32,
        time: u32,
        key: u32,
        symbol: u32,
        text: String,
        pressed: bool,
        modifiers: u32,
    } = KEY,
    /// An input method is working on this text.
    Compose { text: String, begin: u32, end: u32 } = COMPOSE,
    /// An input method is done with this text.
    Type { before: u32, after: u32, text: String } = TYPE,
    /// An edit command.
    Edit { edit: Edit } = EDIT,
    /// A form of what is about to be pasted or dropped.
    Offer { kind: String, file: File, size: u32 } = OFFER,
    /// A file that is about to be pasted, dropped or chosen.
    OfferFile { name: String, file: File } = OFFER_FILE,
    /// Put in what was offered.
    Paste { plain: bool } = PASTE,
    /// Something is dragged over it.
    DragOver { x: f64, y: f64, allowed: u32, modifiers: u32 } = DRAG_OVER,
    /// What was dragged over it went away.
    DragLeft = DRAG_LEFT,
    /// What is dragged over it was let go.
    Drop = DROP,
    /// What became of what was dragged out of it.
    DragEnded { done: u32 } = DRAG_ENDED,
    /// The person chose this in the context menu with this number.
    Pick { menu: u32, pick: Pick } = PICK,
    /// Look for words in it.
    Find { text: String, match_case: bool } = FIND,
    /// Go to the next match, or to the one before.
    FindNext { backward: bool } = FIND_NEXT,
    /// Show the site's pages this large, in hundredths.
    SetZoom { zoom: u32 } = SET_ZOOM,
    /// Lay it out on paper, measured in points.
    Print { number: u32, width: u32, height: u32, margin: u32, grounds: bool, pages: String } = PRINT,
    /// The answer to a question that takes yes or no.
    Answer { question: u32, answer: Reply } = ANSWER,
    /// Yes, with what the person typed.
    AnswerText { question: u32, text: String } = ANSWER_TEXT,
    /// Yes, with a name and a password.
    AnswerName { question: u32, name: String, password: String } = ANSWER_NAME,
    /// Yes, with the files offered.
    AnswerFiles { question: u32 } = ANSWER_FILES,
    /// Yes, into this file.
    AnswerDownload { question: u32, file: File } = ANSWER_DOWNLOAD,
    /// The reply to a call of the bridge, as JSON.
    AnswerCall { question: u32, file: File, size: u32 } = ANSWER_CALL,
    /// Why a call of the bridge failed.
    RefuseCall { question: u32, words: String } = REFUSE_CALL,
    /// Text that the page hears of.
    Post { file: File, size: u32 } = POST,
    /// Whether its sound is off.
    SetMuted { muted: bool } = SET_MUTED,
    /// Whether it sends its tree.
    SetDescribed { described: bool } = SET_DESCRIBED,
    /// Do something with a node of its tree.
    Act { node: u32, action: u32, argument: String } = ACT,
}

tells! {
    /// A buffer to draw in.
    Buffer { buffer: u32, file: File, width: u32, height: u32, stride: u32 } = BUFFER,
    /// A buffer that does not come again.
    BufferGone { buffer: u32 } = BUFFER_GONE,
    /// Where a surface that the page opened is.
    Surface { surface: u32, x: i32, y: i32, width: u32, height: u32 } = SURFACE,
    /// A buffer is drawn. The damage is four signed numbers a rectangle.
    Picture { surface: u32, buffer: u32, damage: Vec<u8> } = PICTURE,
    /// It has something to draw.
    WantsFrame = WANTS_FRAME,
    /// Where it is, and whether that is the whole address.
    Address { address: String, whole: bool } = ADDRESS,
    /// Its title.
    Title { title: String } = TITLE,
    /// How far it is with loading, in thousandths.
    State { state: State, progress: u32 } = STATE,
    /// Why it is not there.
    Failed { reason: Reason, words: String } = FAILED,
    /// Whether it came safely.
    Security { security: Security } = SECURITY,
    /// What would do something now.
    Can { can: u32 } = CAN,
    /// How large it shows, in hundredths.
    Zoom { zoom: u32 } = ZOOM,
    /// How large it is by itself.
    NaturalSize { width: u32, height: u32 } = NATURAL_SIZE,
    /// Something from elsewhere was not loaded.
    HeldBack = HELD_BACK,
    /// Whether it makes a sound.
    Audible { audible: bool } = AUDIBLE,
    /// The pointer's shape.
    Cursor { shape: u32 } = CURSOR,
    /// A pointer that it drew.
    CursorPicture { file: File, width: u32, height: u32, x: i32, y: i32 } = CURSOR_PICTURE,
    /// Words for what the pointer is on, and where the link there goes.
    Hint { words: String, link: String } = HINT,
    /// It had no use for the key with this number.
    KeyUnused { number: u32 } = KEY_UNUSED,
    /// The focus went out at one of its ends.
    FocusLeft { backward: bool } = FOCUS_LEFT,
    /// What the person types into, and where its cursor is.
    Field { field: Field, x: i32, y: i32, width: i32, height: i32 } = FIELD,
    /// The text around the cursor.
    FieldText { text: String, cursor: u32, anchor: u32 } = FIELD_TEXT,
    /// A form of what was copied.
    Copied { kind: String, file: File, size: u32 } = COPIED,
    /// What was copied is to go on the clipboard.
    Copy { person: bool } = COPY,
    /// The text that is selected.
    Selected { text: String } = SELECTED,
    /// What it would do with what is dragged over it.
    DragTakes { does: u32 } = DRAG_TAKES,
    /// The person drags something out of it.
    DragBegan { allowed: u32, file: File, width: u32, height: u32, x: i32, y: i32 } = DRAG_BEGAN,
    /// The person asked for a context menu.
    Menu { menu: u32, on: u32, x: i32, y: i32, link: String } = MENU,
    /// How many matches there are, and which is current.
    Found { count: u32, current: u32 } = FOUND,
    /// It on paper, as a PDF; empty when that failed.
    Printed { number: u32, file: File, size: u32 } = PRINTED,
    /// Its script asks something.
    Dialog { question: u32, dialog: Dialog, origin: String, words: String, given: String } = DIALOG,
    /// A server asks for a name and a password.
    WantsName { question: u32, origin: String, words: String } = WANTS_NAME,
    /// A form asks for files.
    WantsFiles { question: u32, files: HowMany, types: String } = WANTS_FILES,
    /// It has a file for the person.
    WantsDownload { question: u32, origin: String, name: String, kind: String, size: u64 } = WANTS_DOWNLOAD,
    /// How a download stands.
    Download { question: u32, transfer: Transfer, size: u64 } = DOWNLOAD,
    /// It asks for a sensor, the person's place or to notify them.
    WantsPermission { question: u32, permission: Permission, origin: String } = WANTS_PERMISSION,
    /// It wants to go where it may not by itself.
    Navigates { question: u32, address: String, way: Way, person: bool } = NAVIGATES,
    /// It calls the program.
    Call { question: u32, origin: String, command: String, file: File, size: u32 } = CALL,
    /// A question that needs no answer any more.
    Closed { question: u32 } = CLOSED,
    /// An update of its tree.
    Tree { file: File, size: u32 } = TREE,
}
