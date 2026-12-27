// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `slips` mode: an app of one text at a time, `org.example.slips`, for
//! the boot test `atlas-apps`. The test puts this program in a bundle that
//! asks for no folder, so the app has the files that a person gives it and
//! no others.
//!
//! Its window shows the text of the file it has. It gets one in each way an
//! app does: opened with it, chosen after Ctrl+O, or dropped on the window
//! from another program. Ctrl+S adds [`ADDED`] to the text and saves it,
//! Ctrl+Shift+S saves it as another file, and a drag that begins on the text
//! carries the file away. It says on the standard output:
//!
//! - `opens a window`;
//! - `has PLACE, may change it: TEXT` or `has PLACE, may look at it: TEXT` for
//!   each file it gets, with where the file is for the person and its lines
//!   parted by `/`, and after it `sees N beside it` with what else is in the
//!   folder that the app finds the file in;
//! - `saved NAME` once a text is written;
//! - `got nothing` when a chooser is closed with no file;
//! - `cannot read NAME: WHY` and `cannot save NAME: WHY`.

use std::fs;

use dukui::clipboard::DataKind;
use dukui::drag::DragData;
use dukui::layout::Length;
use dukui::{
    App, Attributes, Commands, Component, Cx, Element, FileRef, FileRequest, IntoElement, Opened,
    Text, button, col, row, text,
};

use crate::input::{Say, printing};

/// The app ID, which is the bundle's.
pub const ID: &str = "org.example.slips";

/// What the mode is called on the command line, which the app takes for a
/// file that it is opened with.
pub const MODE: &str = "slips";

/// What Ctrl+S adds to a text.
pub const ADDED: &str = "and Slips was here\n";

/// The name that a chooser for saving begins with.
const NAME: &str = "slip.md";

/// Runs the app until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    App::new(ID)
        .window(|| Slips::saying(printing()))
        .on_open(SlipsCommand::Opened)
        .launch()
        .map_err(|error| error.to_string())
}

/// What the window does.
#[derive(Clone, Debug, PartialEq)]
pub enum SlipsCommand {
    /// Asks for a file to open.
    Open,
    /// Adds to the text and saves it.
    Save,
    /// Asks for a name to save the text under.
    SaveAs,
    /// The app was opened, with files or without.
    Opened(Opened),
    /// The person gave it these files.
    Given(Vec<FileRef>),
    /// The person gave the text this name, or none.
    Named(Option<FileRef>),
    /// This is in the file.
    Read(FileRef, Result<Found, String>),
    /// The file was written, or why it was not.
    Written(FileRef, Result<(), String>),
}

/// What the app found of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    text: String,
    /// How much else is in the folder that the app finds it in.
    beside: usize,
}

impl Commands for SlipsCommand {
    fn id(&self) -> &'static str {
        match self {
            SlipsCommand::Open => "slips.open",
            SlipsCommand::Save => "slips.save",
            SlipsCommand::SaveAs => "slips.save-as",
            SlipsCommand::Opened(_) => "slips.opened",
            SlipsCommand::Given(_) => "slips.given",
            SlipsCommand::Named(_) => "slips.named",
            SlipsCommand::Read(..) => "slips.read",
            SlipsCommand::Written(..) => "slips.written",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SlipsCommand::Open => Attributes::new().shortcuts(&["Ctrl+O"]),
            SlipsCommand::Save => Attributes::new().shortcuts(&["Ctrl+S"]),
            SlipsCommand::SaveAs => Attributes::new().shortcuts(&["Ctrl+Shift+S"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            SlipsCommand::Open => "Open",
            SlipsCommand::Save => "Save",
            SlipsCommand::SaveAs => "Save As",
            _ => return None,
        }))
    }
}

/// The app's window.
pub struct Slips {
    say: Say,
    /// The file whose text shows.
    file: Option<FileRef>,
    text: String,
}

impl Slips {
    fn saying(say: Say) -> Slips {
        say("opens a window");
        Slips { say, file: None, text: String::new() }
    }

    fn carry(&self) -> DragData {
        self.file.clone().map_or_else(DragData::nothing, |file| DragData::files([file]))
    }

    fn read(file: FileRef, cx: &mut Cx<Slips>) {
        let of = file.clone();
        cx.spawn_blocking(move || found(&of), |found| SlipsCommand::Read(file, found));
    }

    fn write(&self, file: FileRef, cx: &mut Cx<Slips>) {
        let (to, text) = (file.clone(), self.text.clone());
        let write = move || to.write_blocking(text.as_bytes()).map_err(|error| error.to_string());
        cx.spawn_blocking(write, |written| SlipsCommand::Written(file, written));
    }
}

/// What is in `file`, and what is beside it.
fn found(file: &FileRef) -> Result<Found, String> {
    let bytes = file.read_blocking().map_err(|error| error.to_string())?;
    let path = file.path();
    let folder = path.parent().ok_or("it is in no folder")?;
    let there = fs::read_dir(folder).map_err(|error| error.to_string())?.count();
    Ok(Found {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        beside: there.saturating_sub(1),
    })
}

impl Component for Slips {
    type Command = SlipsCommand;

    fn view(&self) -> Element<SlipsCommand> {
        let name = self.file.as_ref().map_or_else(|| "No file".to_owned(), FileRef::name);
        let text = col![text(Text::data(&name)), text(Text::data(&self.text))]
            .width(Length::Fill)
            .height(Length::Fill)
            .drag(Slips::carry)
            .drop(&[DataKind::Files], |data| SlipsCommand::Given(data.files().unwrap_or_default()));
        let buttons = row![
            button(SlipsCommand::Open),
            button(SlipsCommand::Save),
            button(SlipsCommand::SaveAs),
        ];
        col![buttons, text].into_element()
    }

    fn run(&mut self, command: SlipsCommand, cx: &mut Cx<Slips>) {
        match command {
            SlipsCommand::Open => {
                let request = FileRequest::open();
                cx.choose_file(request, |file| SlipsCommand::Given(Vec::from_iter(file)));
            }
            SlipsCommand::Save => {
                let Some(file) = self.file.clone() else { return };
                self.text.push_str(ADDED);
                self.write(file, cx);
            }
            SlipsCommand::SaveAs => cx.save_file(FileRequest::save(NAME), SlipsCommand::Named),
            SlipsCommand::Opened(opened) => {
                let mut files = opened.files().iter().filter(|file| file.name() != MODE);
                if let Some(file) = files.next_back() {
                    Slips::read(file.clone(), cx);
                }
            }
            SlipsCommand::Given(files) => match files.into_iter().next() {
                Some(file) => Slips::read(file, cx),
                None => (self.say)("got nothing"),
            },
            SlipsCommand::Named(Some(file)) => self.write(file, cx),
            SlipsCommand::Named(None) => (self.say)("got nothing"),
            SlipsCommand::Read(file, Ok(found)) => {
                let may = if file.may_change() { "change" } else { "look at" };
                let lines: Vec<&str> = found.text.lines().collect();
                let place = file.place();
                (self.say)(&format!("has {}, may {may} it: {}", place.display(), lines.join("/")));
                (self.say)(&format!("sees {} beside it", found.beside));
                self.text = found.text;
                self.file = Some(file);
            }
            SlipsCommand::Read(file, Err(why)) => {
                (self.say)(&format!("cannot read {}: {why}", file.name()));
            }
            SlipsCommand::Written(file, Ok(())) => {
                (self.say)(&format!("saved {}", file.name()));
                self.file = Some(file);
            }
            SlipsCommand::Written(file, Err(why)) => {
                (self.say)(&format!("cannot save {}: {why}", file.name()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;

    type Lines = Rc<RefCell<Vec<String>>>;

    /// The app over a folder of the test's own with two files.
    fn slips(name: &str) -> (TestApp, Lines, PathBuf) {
        let folder = std::env::temp_dir().join(format!("slips-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("one.md"), "first\nsecond\n").unwrap();
        fs::write(folder.join("two.md"), "other\n").unwrap();
        let lines = Lines::default();
        let said = Rc::clone(&lines);
        let say: Say = Rc::new(move |line| said.borrow_mut().push(line.to_owned()));
        let app = TestApp::showing(Slips::saying(say));
        assert_eq!(lines.take(), ["opens a window"]);
        (app, lines, folder)
    }

    #[test]
    fn a_file_that_is_dropped_is_shown_and_saved_with_a_line_more() {
        let (mut app, lines, folder) = slips("dropped");
        app.press("Ctrl+S");
        app.drop_files((Role::Label, "No file"), &[folder.join("one.md")]);
        app.settle();
        let has = format!("has {}, may change it: first/second", folder.join("one.md").display());
        assert_eq!(lines.take(), [has.as_str(), "sees 1 beside it"]);
        app.press("Ctrl+S");
        app.settle();
        assert_eq!(lines.take(), ["saved one.md"]);
        let saved = fs::read_to_string(folder.join("one.md")).unwrap();
        assert_eq!(saved, format!("first\nsecond\n{ADDED}"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_that_is_chosen_is_shown_and_saved_as_another() {
        let (mut app, lines, folder) = slips("chosen");
        app.press("Ctrl+O");
        app.answer_file_chooser([folder.join("two.md")]);
        app.settle();
        let has = format!("has {}, may change it: other", folder.join("two.md").display());
        assert_eq!(lines.take(), [has.as_str(), "sees 1 beside it"]);
        app.press("Ctrl+Shift+S");
        app.answer_file_chooser([folder.join("three.md")]);
        app.settle();
        assert_eq!(lines.take(), ["saved three.md"]);
        assert_eq!(fs::read_to_string(folder.join("three.md")).unwrap(), "other\n");
        app.press("Ctrl+O");
        app.cancel_file_chooser();
        assert_eq!(lines.take(), ["got nothing"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_no_file_is_told_of() {
        let (mut app, lines, folder) = slips("none");
        app.run(SlipsCommand::Given(vec![FileRef::at(folder.join("three.md"))]));
        app.settle();
        let said = lines.take();
        assert!(said[0].starts_with("cannot read three.md: "), "{said:?}");
        fs::remove_dir_all(folder).unwrap();
    }
}
