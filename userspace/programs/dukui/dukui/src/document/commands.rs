// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does with a document in its window ([`DocumentWindow`]):
//! the commands of the File menu, which are the standard ones, and those of
//! the messages, the sheets and the questions of DukUI's own.
//!
//! [`DocumentWindow`]: super::window::DocumentWindow

use std::any::Any;
use std::rc::Rc;

use super::contract::DocumentError;
use super::disk::Moved;
use super::recent::Recent;
use crate::command::{AnyCommand, Attributes, Keyed, KeyedMake, Route, uses};
use crate::controls::menu::{Beside, Check, MenuSource, Spec};
use crate::element::Act;
use crate::format;
use crate::print::PrintOutcome;
use crate::{Carried, Commands, FileChange, FileRef, FileToken, Shared, Text};

/// What a document's window runs. All of it is the person's own or DukUI's,
/// but for Save, which a client may run too.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cmd {
    /// The window's document was read: the `Came` of its type.
    Came(Carried<Box<dyn Any + Send>>),
    /// How the document stands to its file has changed.
    Stood,
    /// The person chose something else in Settings for all documents.
    Chose,
    /// The file was read again, since another program changed it.
    Reloaded,
    /// The document did not go on with the file that the person chose.
    NotSavedAs,
    /// Something happened to its file.
    File(FileChange),
    /// The person went to another window.
    Left,
    /// The person pressed the window's title, which starts here across the
    /// window.
    Title(f64),
    /// The sheet of the title is done with, with the name that it has.
    Titled,
    /// The same, with the name as it was.
    TitleLeft,

    New,
    Open,
    Chosen(Option<Vec<FileRef>>),
    /// A file came to this window, which has a new document with nothing in
    /// it.
    GoTo(FileRef),
    OpenRecent,
    Recent(FileToken),
    ClearRecent,
    Save,
    SaveAs,
    SaveTo(Option<FileRef>),
    Export,
    ExportTo(Option<FileRef>),
    Exported(FileRef, Carried<Result<(), DocumentError>>),
    MoveTo,
    MoveInto(Option<FileRef>),
    Moved(Result<Moved, Text>),
    Revert,
    Print,
    Printed(PrintOutcome),
    Close,

    /// Of two changes, the person's goes on in a file beside the other.
    KeepBoth,
    /// The free name beside the file; none where this app can make none.
    KeepAs(Option<FileRef>),
    UseTheirs,
    KeepMine,
    /// The file may lose what its kind, with this name, cannot hold.
    Flatten(Text),
    /// The app's own command, of this place among those that help where the
    /// document could not be written, with its label.
    Fix(usize, Text),
    /// The file read again is as it was before.
    Undo,
    SaveOwn,
    PutBack,
    WasPutBack(Result<(), Text>),
    SaveAgain,
    /// The person has read what the window says.
    Dismiss,
    /// What the program that reads the file cannot use is saved all the same.
    SaveAnyway,
    GoToMistake,
    /// Copies the command that has the program take the file up.
    CopyCommand,
    /// An administrator is asked to let the file be as it was.
    Unsave,
    /// The person has read that a file of the system's was saved.
    DismissSaved,
    /// The window is to show this line, to which another program led.
    ToLine(u32),

    /// The window stays, and what was asked goes.
    Back,
    SaveAndClose(Way),
    LeaveOut {
        /// Whether no file had anything of it.
        untitled: bool,
    },

    /// The document is to be as the version is that shows.
    Restore,
    /// A new document holds what the version that shows holds, or this one
    /// where none does.
    CopyAsNew,
    /// The view of earlier versions is done with.
    Versioned,
}

/// How a document is saved whose window closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Save,
    /// The person is asked where to.
    SaveAs,
    /// The person's own goes beside the file, which another program changed.
    KeepBoth,
}

impl Cmd {
    /// The command's name after `dukui-document`.
    fn name(&self) -> &'static str {
        Commands::id(self).trim_start_matches("dukui-document.")
    }
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Came(_) => "dukui-document.came",
            Cmd::Stood => "dukui-document.stood",
            Cmd::Chose => "dukui-document.chose",
            Cmd::Reloaded => "dukui-document.reloaded",
            Cmd::NotSavedAs => "dukui-document.not-saved-as",
            Cmd::File(_) => "dukui-document.file",
            Cmd::Left => "dukui-document.window-left",
            Cmd::Title(_) => "dukui-document.title",
            Cmd::Titled => "dukui-document.titled",
            Cmd::TitleLeft => "dukui-document.title-left",
            Cmd::New => "dukui-document.new",
            Cmd::Open => "dukui-document.open",
            Cmd::Chosen(_) => "dukui-document.chosen",
            Cmd::GoTo(_) => "dukui-document.go-to",
            Cmd::OpenRecent => "dukui-document.open-recent",
            Cmd::Recent(_) => "dukui-document.recent",
            Cmd::ClearRecent => "dukui-document.clear-recent",
            Cmd::Save => "dukui-document.save",
            Cmd::SaveAs => "dukui-document.save-as",
            Cmd::SaveTo(_) => "dukui-document.save-to",
            Cmd::Export => "dukui-document.export",
            Cmd::ExportTo(_) => "dukui-document.export-to",
            Cmd::Exported(..) => "dukui-document.exported",
            Cmd::MoveTo => "dukui-document.move-to",
            Cmd::MoveInto(_) => "dukui-document.move-into",
            Cmd::Moved(_) => "dukui-document.moved",
            Cmd::Revert => "dukui-document.revert",
            Cmd::Print => "dukui-document.print",
            Cmd::Printed(_) => "dukui-document.printed",
            Cmd::Close => "dukui-document.close",
            Cmd::KeepBoth => "dukui-document.keep-both",
            Cmd::KeepAs(_) => "dukui-document.keep-as",
            Cmd::UseTheirs => "dukui-document.use-theirs",
            Cmd::KeepMine => "dukui-document.keep-mine",
            Cmd::Flatten(_) => "dukui-document.flatten",
            Cmd::Fix(..) => "dukui-document.fix",
            Cmd::Undo => "dukui-document.undo-reload",
            Cmd::SaveOwn => "dukui-document.save-own",
            Cmd::PutBack => "dukui-document.put-back",
            Cmd::WasPutBack(_) => "dukui-document.was-put-back",
            Cmd::SaveAgain => "dukui-document.save-again",
            Cmd::Dismiss => "dukui-document.dismiss",
            Cmd::SaveAnyway => "dukui-document.save-anyway",
            Cmd::GoToMistake => "dukui-document.go-to-mistake",
            Cmd::CopyCommand => "dukui-document.copy-command",
            Cmd::Unsave => "dukui-document.unsave",
            Cmd::DismissSaved => "dukui-document.dismiss-saved",
            Cmd::ToLine(_) => "dukui-document.to-line",
            Cmd::Back => "dukui-document.back",
            Cmd::SaveAndClose(_) => "dukui-document.save-and-close",
            Cmd::LeaveOut { .. } => "dukui-document.leave-out",
            Cmd::Restore => "dukui-document.restore",
            Cmd::CopyAsNew => "dukui-document.copy-as-new",
            Cmd::Versioned => "dukui-document.versioned",
        }
    }

    fn attributes(&self) -> Attributes {
        // What a program must not do for the person, who alone hands files
        // over.
        let attributes = Attributes::new().not_scriptable();
        match self {
            Cmd::New => attributes.standard("file.new"),
            Cmd::Open => attributes.standard("file.open"),
            Cmd::OpenRecent => attributes.standard("file.open-recent"),
            Cmd::Save => Attributes::new().standard("file.save"),
            Cmd::SaveAs => attributes.standard("file.save-as"),
            Cmd::Export => attributes.standard("file.export"),
            Cmd::MoveTo => attributes.standard("file.move-to"),
            Cmd::Revert => attributes.standard("file.revert"),
            Cmd::Print => attributes.standard("file.print").uses(&[uses::PRINT]),
            Cmd::Close => attributes.standard("app.close"),
            Cmd::ClearRecent => attributes.icon("list-remove"),
            Cmd::LeaveOut { .. } => attributes.destructive(),
            Cmd::Recent(_)
            | Cmd::KeepBoth
            | Cmd::UseTheirs
            | Cmd::KeepMine
            | Cmd::Flatten(_)
            | Cmd::Fix(..)
            | Cmd::Undo
            | Cmd::SaveOwn
            | Cmd::PutBack
            | Cmd::SaveAgain
            | Cmd::Dismiss
            | Cmd::SaveAnyway
            | Cmd::GoToMistake
            | Cmd::CopyCommand
            | Cmd::Unsave
            | Cmd::DismissSaved
            | Cmd::Back
            | Cmd::SaveAndClose(_)
            | Cmd::Restore
            | Cmd::CopyAsNew => attributes,
            Cmd::Came(_)
            | Cmd::Stood
            | Cmd::Chose
            | Cmd::Reloaded
            | Cmd::NotSavedAs
            | Cmd::File(_)
            | Cmd::Left
            | Cmd::Title(_)
            | Cmd::Titled
            | Cmd::TitleLeft
            | Cmd::Chosen(_)
            | Cmd::GoTo(_)
            | Cmd::ToLine(_)
            | Cmd::SaveTo(_)
            | Cmd::ExportTo(_)
            | Cmd::Exported(..)
            | Cmd::MoveInto(_)
            | Cmd::Moved(_)
            | Cmd::Printed(_)
            | Cmd::KeepAs(_)
            | Cmd::WasPutBack(_)
            | Cmd::Versioned => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Cmd::Fix(_, label) => label.clone(),
            Cmd::Flatten(kind) => message("flatten").arg("kind", kind.clone()),
            Cmd::SaveAndClose(Way::Save) => message("save-now"),
            Cmd::SaveAndClose(Way::SaveAs) => message("save-now-as"),
            Cmd::SaveAndClose(Way::KeepBoth) => message("keep-both"),
            Cmd::LeaveOut { untitled: true } => message("delete"),
            _ if Commands::attributes(self).internal => return None,
            _ => message(self.name()),
        })
    }

    fn keyed() -> Vec<Keyed<Cmd>> {
        let standard = [
            Cmd::New,
            Cmd::Open,
            Cmd::OpenRecent,
            Cmd::Save,
            Cmd::SaveAs,
            Cmd::Export,
            Cmd::MoveTo,
            Cmd::Revert,
            Cmd::Print,
            Cmd::Close,
        ];
        let keyed = |command: Cmd| Keyed { keys: &[], make: KeyedMake::Whole(command) };
        standard.into_iter().map(keyed).collect()
    }
}

/// Whether `command` is one that a document's window runs.
pub(crate) fn is_of_window(command: &dyn AnyCommand) -> bool {
    command.as_any().is::<Cmd>()
}

/// A message of the documents' own.
pub(super) fn message(name: &str) -> Text {
    Text::message(format!("dukui-document-{name}"))
}

/// The submenu File > Open recent. What it holds goes to the window around
/// the app's component, whichever component's menu it stands in.
pub(crate) struct RecentMenu;

impl MenuSource for RecentMenu {
    fn owner_type(&self) -> &'static str {
        "Open recent"
    }

    fn build(&self, _owner: &dyn Any) -> Option<Vec<Spec>> {
        let item = |command: Cmd, label: Option<Text>, beside: Option<Beside>| {
            let command: Rc<dyn AnyCommand> = Rc::new(command);
            let route = Route::window::<Cmd>();
            Spec::Command {
                act: Act::new(command, route),
                label,
                check: Check::None,
                state: None,
                beside,
                own: Rc::default(),
            }
        };
        let recent = Shared::<Recent>::of_app();
        let recent = recent.get();
        if recent.files().is_empty() {
            return Some(vec![Spec::Heading(message("no-recent"))]);
        }
        let files = recent.files().iter().map(|recent| {
            let name = Text::data(&format::file_name(&recent.name()));
            item(Cmd::Recent(recent.file()), Some(name), Some(Beside::Words(recent.folder())))
        });
        Some(files.chain([Spec::Separator, item(Cmd::ClearRecent, None, None)]).collect())
    }
}
