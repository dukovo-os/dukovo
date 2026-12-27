// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `file_field(file, make)` and `folder_field(folder, make)` (section 12 of
//! the design): the icon and the name of the file or folder that the app
//! holds, and a button that opens the system's chooser for another.
//!
//! Like every value control it keeps nothing of its own. A press asks the
//! window for the chooser (`Effect::Choose`, `host/chooser.rs`), a file that
//! is dropped comes as a command of the field's own ([`FileCmd`]), and either
//! way the widget (`field`) sends the app the command with the file in it. A
//! cancel sends nothing.
//!
//! Whether the file is still there is read off the UI thread
//! (`Effect::LookAt`) each time the field is given another. When a field says
//! that a file is missing which is not, start at [`Found::of`]; when a drop
//! is refused, at `FieldWidget::refusal_of`.

mod field;

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::marker::PhantomData;
use std::rc::Rc;

use crate::command::{Attributes, Commands, SetsValue, Uses};
use crate::controls::own::OwnCommand;
use crate::drag::{DataKind, DropOperation, DropSpec, dragging};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::file::{FileErrorKind, FileKind, FileRef};
use crate::icon;
use crate::text::Text;
use crate::widget::{Event, Probe, value_command};
use field::{ClearKind, FieldKind, Holds, Send};

/// What a look at a file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    is_there: bool,
    is_folder: bool,
}

impl Found {
    /// Looks at `file`, on a thread that may wait for its disk. One that the
    /// system does not let the app read is there.
    pub(crate) fn of(file: &FileRef) -> Found {
        match file.metadata_blocking() {
            Ok(seen) => Found { is_there: true, is_folder: seen.is_folder() },
            Err(error) => {
                Found { is_there: error.kind() != FileErrorKind::NotFound, is_folder: false }
            }
        }
    }
}

/// What a field hears from the window: commands of its own, which no app
/// sees.
#[derive(Clone, Debug, PartialEq)]
enum FileCmd {
    /// The person chose this in the chooser.
    Chosen(FileRef),
    /// The person dropped these on the field.
    Dropped(Vec<FileRef>),
    /// What was found of a file that the field asked about.
    Looked(FileRef, Found),
}

impl Commands for FileCmd {
    fn id(&self) -> &'static str {
        "file-field"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

/// Tells a field that the person chose `file` for it.
pub(crate) fn chosen(file: FileRef) -> Event {
    Event::Own(OwnCommand::new(Rc::new(FileCmd::Chosen(file))))
}

/// Tells a field what was `found` of `file`, which it asked about.
pub(crate) fn looked(file: FileRef, found: Found) -> Event {
    Event::Own(OwnCommand::new(Rc::new(FileCmd::Looked(file, found))))
}

impl Probe for Option<FileRef> {
    fn other(&self) -> Option<Option<FileRef>> {
        Some(self.is_none().then(|| FileRef::at("/")))
    }
}

/// What the two fields have in common.
struct Parts<G> {
    file: Option<FileRef>,
    command: G,
    clearable: bool,
    unavailable: Option<Text>,
    made: MadeAt,
}

impl<G: Commands + SetsValue<Option<FileRef>>> Parts<G> {
    fn element<C: Uses<G>>(self, holds: Holds) -> Element<C> {
        let route = C::route();
        let command = self.command.clone();
        let send: Send =
            Rc::new(move |file| Act::new(Rc::new(command.clone().with_value(file)), route));
        let shown = Act::new(Rc::new(self.command), route);
        let mut children = Vec::new();
        if let Some(file) = &self.file {
            children.push(match &holds {
                Holds::File(_) => icon::of_file(file.kind()),
                Holds::Folder => icon::decorative("folder"),
            });
        }
        let clears = self.clearable && self.file.is_some() && self.unavailable.is_none();
        if clears {
            let clear = ClearKind { shown: shown.clone(), send: Rc::clone(&send) };
            children.push(Element::new(Kind::Widget(Rc::new(clear)), Vec::new(), false));
        }
        let unavailable = self.unavailable;
        let kind = FieldKind { file: self.file, holds, shown, send, clears, unavailable };
        let field = Element::new(Kind::Widget(Rc::new(kind)), children, false).made(self.made);
        // The field shows the file where it is: a drop copies and moves
        // nothing, and a program that offers no link offers a copy.
        dragging(field, |dragging| {
            dragging.drop = Some(DropSpec::own(&[DataKind::Files], |data| {
                FileCmd::Dropped(data.files().unwrap_or_default())
            }));
            dragging.operations = Some(vec![DropOperation::Link, DropOperation::Copy]);
        })
    }
}

/// A field that holds a file, as `file_field(file, make)` makes it.
pub struct FileField<C, G> {
    parts: Parts<G>,
    kinds: Vec<FileKind>,
    _commands: PhantomData<fn() -> C>,
}

/// Shows the icon and the name of `file` with a button that opens the
/// system's chooser. The file that the person chooses there, or drops on the
/// field, is sent in the command `make` gives for it. The app holds no right
/// to any other file.
///
/// The command is an `internal` one: a file is no argument that another
/// program or an AI client can give. It has no label, so the
/// field's comes from `.accessible_name(..)`, in a form too.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn file_field<C, G>(
    file: Option<FileRef>,
    make: impl Fn(Option<FileRef>) -> G,
) -> FileField<C, G>
where
    G: Commands + SetsValue<Option<FileRef>>,
{
    FileField { parts: parts(file, make), kinds: Vec::new(), _commands: PhantomData }
}

#[track_caller]
fn parts<G>(file: Option<FileRef>, make: impl Fn(Option<FileRef>) -> G) -> Parts<G>
where
    G: Commands + SetsValue<Option<FileRef>>,
{
    let command = value_command(file.clone(), make);
    Parts { file, command, clearable: false, unavailable: None, made: MadeAt::here() }
}

impl<C, G> FileField<C, G> {
    /// Offers files of `kinds` in the chooser, where the person can ask for
    /// every other one too, and refuses a drop of another kind.
    #[must_use]
    pub fn kinds(mut self, kinds: impl IntoIterator<Item = FileKind>) -> FileField<C, G> {
        self.kinds = kinds.into_iter().collect();
        self
    }

    /// Lets the person take the file away, with a button after its name or
    /// with Delete: the command then holds `None`.
    #[must_use]
    pub fn clearable(mut self) -> FileField<C, G> {
        self.parts.clearable = true;
        self
    }

    /// Dims the field while there is a reason `why` it cannot be used, which
    /// a drop on it and the screen reader say. `command_state` can say so too,
    /// as of any control's command.
    #[must_use]
    pub fn unavailable(mut self, why: Option<Text>) -> FileField<C, G> {
        self.parts.unavailable = why;
        self
    }
}

impl<C, G> IntoElement<C> for FileField<C, G>
where
    C: Uses<G>,
    G: Commands + SetsValue<Option<FileRef>>,
{
    fn into_element(self) -> Element<C> {
        self.parts.element(Holds::File(self.kinds.into()))
    }
}

/// A field that holds a folder, as `folder_field(folder, make)` makes it.
pub struct FolderField<C, G> {
    parts: Parts<G>,
    _commands: PhantomData<fn() -> C>,
}

/// Shows the name of `folder` with a button that opens the system's chooser
/// of folders, as [`file_field`] does for a file. What the person chooses is
/// the right to the folder and everything in it.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn folder_field<C, G>(
    folder: Option<FileRef>,
    make: impl Fn(Option<FileRef>) -> G,
) -> FolderField<C, G>
where
    G: Commands + SetsValue<Option<FileRef>>,
{
    FolderField { parts: parts(folder, make), _commands: PhantomData }
}

impl<C, G> FolderField<C, G> {
    /// Lets the person take the folder away, with a button after its name or
    /// with Delete: the command then holds `None`.
    #[must_use]
    pub fn clearable(mut self) -> FolderField<C, G> {
        self.parts.clearable = true;
        self
    }

    /// Dims the field while there is a reason `why` it cannot be used, which
    /// a drop on it and the screen reader say. `command_state` can say so too,
    /// as of any control's command.
    #[must_use]
    pub fn unavailable(mut self, why: Option<Text>) -> FolderField<C, G> {
        self.parts.unavailable = why;
        self
    }
}

impl<C, G> IntoElement<C> for FolderField<C, G>
where
    C: Uses<G>,
    G: Commands + SetsValue<Option<FileRef>>,
{
    fn into_element(self) -> Element<C> {
        self.parts.element(Holds::Folder)
    }
}

/// The message `dukui-file-field-{name}`.
fn message(name: &str) -> Text {
    Text::message(format!("dukui-file-field-{name}"))
}
