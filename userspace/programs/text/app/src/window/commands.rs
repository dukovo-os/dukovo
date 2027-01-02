// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person can do in a window of the editor. Each command is in a
//! menu and in the palette. None is offered to scripts and AI clients, who
//! have [`DeskCommand`]s of their own: those name the document they are
//! about.

use std::ops::Range;

use dukui::prelude::*;
use dukui::rich::BlockId;
use dukui::{DocChange, Edit};

use super::Editor;
pub use super::choices::{Code, Ends, Level};
use super::clients::Reach;
use crate::checks::Checked;
use crate::clients::DeskCommand;
use crate::content::Content;
use crate::file::Form;
use crate::follow;
use crate::kept::KeptCommand;
use crate::kinds::Kind;
use crate::page::{Read, Sides};
use crate::papers::{PaperCommand, PaperId};
use crate::schemas::Held;
use crate::words::Counted;

/// What a person can do in a window.
#[derive(Commands)]
#[commands(prefix = "text-window", component = Editor, uses(PaperCommand, KeptCommand, DeskCommand))]
pub enum EditorCommand {
    /// Shows the file in its folder in Atlas.
    #[command(not_scriptable, icon = "folder")]
    ShowInAtlas,
    /// Asks which app is to open the file.
    #[command(not_scriptable)]
    OpenWith,
    /// Shows a file that is no text as if it were, for reading.
    #[command(not_scriptable)]
    OpenAnyway,
    /// Reads the last part of a file that is too large to be read whole, and
    /// follows what is added.
    #[command(not_scriptable)]
    ReadEnd,
    /// Reads the first part of a file that is too large to be read whole.
    #[command(not_scriptable)]
    ReadBeginning,
    /// Reads all of a file, however large it is.
    #[command(not_scriptable)]
    ReadAll,
    /// Says why a file of secrets is treated as it is.
    #[command(view, not_scriptable)]
    WhySecret,
    /// Lets AI clients ask to use this file, though it is private, until it
    /// is closed.
    #[command(not_scriptable)]
    LetClients(bool),
    /// Has the file spelled in another encoding when it is saved.
    #[command(not_scriptable)]
    SaveIn(Code),
    /// Writes the file as UTF-8, which has every letter.
    #[command(not_scriptable)]
    SaveInUnicode,
    /// Reads the file again, as if it were in another encoding.
    #[command(not_scriptable)]
    ReadAgain(Code),

    /// Opens the find bar.
    #[command(view, standard = Find, not_scriptable)]
    Find,
    /// Goes to the next place in the page that has the words.
    #[command(view, standard = FindNext, not_scriptable)]
    NextInPage,
    /// Goes to the place before in the page that has the words.
    #[command(view, standard = FindPrevious, not_scriptable)]
    BackInPage,
    /// Closes the field that looks for words in the page.
    #[command(view, not_scriptable)]
    EndLooking,

    /// Shows a Markdown text, the page it makes, or both.
    #[command(view, not_scriptable)]
    ShowSides(Sides),
    /// Shows the page of a Markdown text beside it, or hides it.
    #[command(view, not_scriptable, shortcut = "Alt+Shift+P")]
    ShowPage(bool),

    /// Shows or hides the numbers of the lines, for every file of this kind.
    #[command(view, not_scriptable)]
    Numbers(bool),
    /// Wraps long lines at the window's edge or lets them go on, for every
    /// file of this kind.
    #[command(view, not_scriptable, shortcut = "Alt+Z")]
    Wrap(bool),
    /// Shows or hides a mark for each space and tab.
    #[command(view, not_scriptable)]
    Spaces(bool),
    /// Shows the text in larger letters.
    #[command(view, standard = ZoomIn, not_scriptable)]
    Larger,
    /// Shows the text in smaller letters.
    #[command(view, standard = ZoomOut, not_scriptable)]
    Smaller,
    /// Shows the text in letters of the size in Preferences.
    #[command(view, standard = ZoomReset, not_scriptable)]
    UsualSize,
    /// Keeps the text as it is until this is taken back.
    #[command(not_scriptable)]
    OnlyReading(bool),

    /// Adds what is added to the file at the end of the text, or stops.
    #[command(view, not_scriptable)]
    Follow(bool),
    /// Shows the newest lines of a log.
    #[command(internal)]
    ToEnd,
    /// Colors a text though it is large.
    #[command(view, not_scriptable)]
    ColorIt,

    /// Has the file be of another kind, now and when it is opened again.
    #[command(not_scriptable)]
    BeKind(Kind),
    /// Has the file be of the kind that its name and first line say.
    #[command(not_scriptable)]
    FindKind,

    /// Asks for the schema that the file is held to.
    #[command(not_scriptable)]
    ChooseSchema,
    /// Has the file be held to the schema that is found for it.
    #[command(not_scriptable)]
    FindSchema,
    /// Checks the file by itself, or never.
    #[command(not_scriptable)]
    Unchecked(bool),
    /// Copies the address of the schema on the web.
    #[command(not_scriptable)]
    CopyAddress,

    /// Puts JSON and TOML in order by moving spaces and line breaks alone.
    #[command(not_scriptable, shortcut = "Alt+Shift+F")]
    Tidy,
    /// Opens the text, put in order, in a tab of its own.
    #[command(not_scriptable)]
    TidyInNewTab,
    /// Puts JSON on one line.
    #[command(not_scriptable)]
    OneLine,
    /// Has every line of the file end like this.
    #[command(not_scriptable)]
    EndLines(Ends),
    /// Opens the box that goes to a line by its number.
    #[command(view, standard = GoToLine, not_scriptable)]
    GoToLine,
    /// Writes the indentation of every line anew, in tabs.
    #[command(not_scriptable)]
    IndentAllWithTabs,
    /// Writes the indentation of every line anew, two spaces a level.
    #[command(not_scriptable)]
    IndentAllByTwo,
    /// Writes the indentation of every line anew, four spaces a level.
    #[command(not_scriptable)]
    IndentAllByFour,
    /// Has Tab and Enter indent like this.
    #[command(not_scriptable)]
    Indent(Level),

    /// Looks for what is wrong with the text.
    #[command(not_scriptable)]
    CheckNow,
    /// Shows or hides the list of what is wrong.
    #[command(view, not_scriptable)]
    Listing(bool),
    /// Hides the list of what is wrong.
    #[command(view, not_scriptable)]
    HideList,
    /// Selects this place in the text.
    #[command(internal)]
    GoTo(Range<usize>),
    /// Selects the letter that the encoding does not have.
    #[command(view, not_scriptable)]
    GoToLetter,
    /// Selects the first character that does not show.
    #[command(view, not_scriptable)]
    ShowHidden,
    /// Takes out every character that does not show.
    #[command(not_scriptable)]
    TakeOutHidden,
    /// Mends what the finding with this number is about.
    #[command(internal)]
    Mend(usize),

    /// Leaves everything as it is.
    #[command(internal)]
    Dismiss,

    /// The text is edited.
    #[command(internal)]
    Edit(Edit),
    /// The file is spelled like this when it is saved.
    #[command(internal)]
    Spell(Form),
    /// This is selected.
    #[command(internal)]
    Selected(Range<usize>),
    /// This line is the first that shows.
    #[command(internal)]
    Scrolled(usize),

    /// The person rests after an edit of a long text.
    #[command(internal)]
    CountWords,
    /// The words of a long text were counted.
    #[command(internal)]
    WordsCounted(Carried<Counted>),
    /// The person rests after an edit of a very long text that shows its page.
    #[command(internal)]
    ReadPage,
    /// The page of a long text was read.
    #[command(internal)]
    PageRead(Carried<Read>),
    /// This part of the page is the first that shows.
    #[command(internal)]
    PageScrolled(BlockId),
    /// The box of a task is ticked in the page, or not.
    #[command(internal)]
    Tick(BlockId, bool),
    /// A link to this file was followed.
    #[command(internal)]
    OpenBeside(FileRef),
    /// The file that a link leads to is there, or not.
    #[command(internal)]
    Beside(FileRef, bool),
    /// These words are looked for in the page.
    #[command(internal)]
    LookFor(String),

    /// The window is open.
    #[command(internal)]
    Opened,
    /// Something else than the window changed the document.
    #[command(internal)]
    Replaced(DocChange),
    /// The document is saved, is being saved, or is not.
    #[command(internal)]
    Stands,
    /// These files were open when the editor was closed.
    #[command(internal)]
    BringBack(Vec<FileRef>),
    /// The file was read in the way that the person said.
    #[command(internal)]
    Came(Carried<Result<Content, FileError>>),
    /// Something changed among the open documents.
    #[command(internal)]
    Papers(Changed<PaperId>),
    /// What the person prefers changed.
    #[command(internal)]
    PrefsChanged,
    /// The text has rested, so it is checked.
    #[command(internal)]
    Check,
    /// What a check found.
    #[command(internal)]
    Checked(Carried<Checked>),
    /// The person rests, so what waited shows.
    #[command(internal)]
    ShowHeld,
    /// The colors of the text are others.
    #[command(internal)]
    Colored,
    /// The schema that the person chose.
    #[command(internal)]
    SchemaChosen(Option<FileRef>),
    /// What the file is held to.
    #[command(internal)]
    SchemaCame(Carried<Held>),
    /// It is time to see whether the log has more.
    #[command(internal)]
    LookForMore,
    /// What was added to the log.
    #[command(internal)]
    Added(Carried<Result<follow::Found, FileError>>),
    /// How AI clients get to the file.
    #[command(internal)]
    Reached(Reach),
    /// The person looks at the end of the log, or no more.
    #[command(internal)]
    AtEnd(bool),
}
