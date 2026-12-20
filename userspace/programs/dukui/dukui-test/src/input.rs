// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `input` mode: two DukUI apps whose windows the `dukui-input` boot
//! test drives with keys, and what they say of what the keys did.
//!
//! Unlike the other modes, which open a window of their own on the
//! platform, these are whole apps run through `App::launch`, so the keys
//! reach them as they reach any app: through the window host's focus,
//! shortcuts, palette and clipboard.
//!
//! - The pad (`org.dukovo.DukuiInputPad`, window title the same) shows
//!   four buttons, Mark, Stamp, Paste and Paste Later, which are its four
//!   stops of Tab. Mark has the shortcut Ctrl+M; Stamp has none, so the
//!   palette is where a key reaches it. Paste is the standard Paste. Paste
//!   Later asks for a paste two seconds after the key, from a task, as a
//!   timer does. It says `ran pad mark` and `ran pad stamp` for those
//!   two commands, and for each paste how it ended: `pasted pad data
//!   TEXT` with the text it got, or `pasted pad none WHY`.
//! - The copier (`org.dukovo.DukuiInputCopier`) shows one button, Copy,
//!   the standard Copy, which puts a fixed text on the clipboard: it says
//!   `copied copier`.
//!
//! Neither reads a socket: the driver's keys and its `focus` command are
//! all a test needs of them.

use std::rc::Rc;
use std::time::Duration;

use dukui::clipboard::{ClipboardData, DataKind, PasteError};
use dukui::{
    App, Attributes, Carried, Commands, Component, Cx, Element, IntoElement, Text, button, col,
};

/// The app ID of the pad, which is also its window's title.
pub const PAD_ID: &str = "org.dukovo.DukuiInputPad";

/// The app ID of the copier.
pub const COPIER_ID: &str = "org.dukovo.DukuiInputCopier";

/// What the copier puts on the clipboard.
pub const COPIED: &str = "text from the copier";

/// How long Paste Later waits before it asks for the paste: longer than
/// the second after the person's input in which the window server gives
/// the clipboard's data.
const LATER: Duration = Duration::from_secs(2);

/// Where an app's lines go: the standard output, or a test's list.
pub(crate) type Say = Rc<dyn Fn(&str)>;

/// A `Say` that prints its line on the standard output.
pub(crate) fn printing() -> Say {
    Rc::new(|line| println!("{line}"))
}

/// Which of the two apps to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The app that pastes.
    Pad,
    /// The app that copies.
    Copier,
}

/// Runs the app until its window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run(which: Which) -> Result<(), String> {
    let launched = match which {
        Which::Pad => App::new(PAD_ID).window(|| Pad { say: printing() }).launch(),
        Which::Copier => App::new(COPIER_ID).window(|| Copier { say: printing() }).launch(),
    };
    launched.map_err(|error| error.to_string())
}

/// What the pad does.
#[derive(Clone, Debug, PartialEq)]
pub enum PadCommand {
    /// Says it ran; Ctrl+M.
    Mark,
    /// Says it ran; no key of its own.
    Stamp,
    /// The standard Paste.
    Paste,
    /// Asks for a paste after a wait.
    PasteLater,
    /// The paste the wait ends with.
    PasteNow,
    /// How a paste ended.
    Pasted(Carried<Result<ClipboardData, PasteError>>),
}

impl Commands for PadCommand {
    fn id(&self) -> &'static str {
        match self {
            PadCommand::Mark => "pad.mark",
            PadCommand::Stamp => "pad.stamp",
            PadCommand::Paste => "edit.paste",
            PadCommand::PasteLater => "pad.paste-later",
            PadCommand::PasteNow => "pad.paste-now",
            PadCommand::Pasted(_) => "pad.pasted",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PadCommand::Mark => Attributes::new().shortcuts(&["Ctrl+M"]),
            PadCommand::Paste => Attributes::new().standard("edit.paste"),
            PadCommand::PasteNow | PadCommand::Pasted(_) => Attributes::new().internal(),
            PadCommand::Stamp | PadCommand::PasteLater => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            PadCommand::Mark => "Mark",
            PadCommand::Stamp => "Stamp",
            PadCommand::Paste => "Paste",
            PadCommand::PasteLater => "Paste Later",
            PadCommand::PasteNow | PadCommand::Pasted(_) => return None,
        }))
    }
}

/// The pad's window.
struct Pad {
    say: Say,
}

impl Component for Pad {
    type Command = PadCommand;

    fn view(&self) -> Element<PadCommand> {
        col![
            button(PadCommand::Mark),
            button(PadCommand::Stamp),
            button(PadCommand::Paste),
            button(PadCommand::PasteLater),
        ]
        .into_element()
    }

    fn run(&mut self, command: PadCommand, cx: &mut Cx<Pad>) {
        match command {
            PadCommand::Mark => (self.say)("ran pad mark"),
            PadCommand::Stamp => (self.say)("ran pad stamp"),
            PadCommand::Paste | PadCommand::PasteNow => {
                cx.paste(&[DataKind::Text], PadCommand::Pasted);
            }
            PadCommand::PasteLater => {
                cx.spawn_blocking(|| std::thread::sleep(LATER), |()| PadCommand::PasteNow);
            }
            PadCommand::Pasted(carried) => (self.say)(&pasted(&carried.into_inner())),
        }
    }
}

/// The line that says how a paste ended.
fn pasted(result: &Result<ClipboardData, PasteError>) -> String {
    match result {
        Ok(data) => format!("pasted pad data {}", data.as_text().unwrap_or("")),
        Err(why) => format!("pasted pad none {why:?}"),
    }
}

/// What the copier does.
#[derive(Clone, Debug, PartialEq)]
pub enum CopierCommand {
    /// The standard Copy.
    Copy,
}

impl Commands for CopierCommand {
    fn id(&self) -> &'static str {
        "edit.copy"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().standard("edit.copy")
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Copy"))
    }
}

/// The copier's window.
struct Copier {
    say: Say,
}

impl Component for Copier {
    type Command = CopierCommand;

    fn view(&self) -> Element<CopierCommand> {
        col![button(CopierCommand::Copy)].into_element()
    }

    fn run(&mut self, CopierCommand::Copy: CopierCommand, cx: &mut Cx<Copier>) {
        cx.copy(ClipboardData::text(COPIED));
        (self.say)("copied copier");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;

    /// What the app said, in order.
    type Lines = Rc<RefCell<Vec<String>>>;

    fn recording() -> (Say, Lines) {
        let lines = Lines::default();
        let said = Rc::clone(&lines);
        (Rc::new(move |line| said.borrow_mut().push(line.to_owned())), lines)
    }

    fn pad() -> (TestApp, Lines) {
        let (say, lines) = recording();
        (TestApp::showing(Pad { say }), lines)
    }

    #[test]
    fn tab_walks_the_pad_s_four_buttons_and_around() {
        let (mut app, _) = pad();
        let mut stops = Vec::new();
        for _ in 0..5 {
            stops.push(app.focused().map_or_default(|found| found.text()));
            app.press("Tab");
        }
        assert_eq!(stops, ["Mark", "Stamp", "Paste", "Paste Later", "Mark"]);
    }

    #[test]
    fn ctrl_m_marks_and_stamp_waits_for_the_palette() {
        let (mut app, lines) = pad();
        app.press("Ctrl+M");
        assert_eq!(*lines.borrow(), ["ran pad mark"]);
        app.press("Ctrl+Shift+P");
        app.expect(Role::Dialog, "Command Palette");
        app.type_text("stamp");
        app.expect(Role::ListItem, "Stamp");
        app.expect_none(Role::ListItem, "Mark");
        app.press("Enter");
        app.expect_none(Role::Dialog, "Command Palette");
        assert_eq!(*lines.borrow(), ["ran pad mark", "ran pad stamp"]);
    }

    #[test]
    fn a_paste_after_a_key_gets_what_another_app_copied() {
        let (mut app, lines) = pad();
        app.set_clipboard(&ClipboardData::text(COPIED));
        app.paste();
        assert_eq!(*lines.borrow(), ["pasted pad data text from the copier"]);
    }

    #[test]
    fn a_paste_with_nothing_to_paste_says_so() {
        let (mut app, lines) = pad();
        app.press("Ctrl+V");
        app.settle();
        assert_eq!(lines.borrow().len(), 1);
        assert!(lines.borrow()[0].starts_with("pasted pad none "), "{:?}", lines.borrow());
    }

    #[test]
    fn the_paste_line_says_the_text_or_why_there_was_none() {
        assert_eq!(
            pasted(&Ok(ClipboardData::text(COPIED))),
            "pasted pad data text from the copier"
        );
        assert_eq!(pasted(&Err(PasteError::NotAsked)), "pasted pad none NotAsked");
    }

    #[test]
    fn the_copier_puts_its_text_on_the_clipboard() {
        let (say, lines) = recording();
        let mut app = TestApp::showing(Copier { say });
        assert!(app.clipboard().is_none());
        app.press("Ctrl+C");
        let copied = app.clipboard().expect("the copy arrived");
        assert_eq!(copied.as_text(), Some(COPIED));
        assert_eq!(*lines.borrow(), ["copied copier"]);
    }
}
