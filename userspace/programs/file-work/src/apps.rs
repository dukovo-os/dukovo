// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd(8) is asked about files in the hands of apps, and what it
//! answers (ADRs 1221, 1225, 1226, 1227 and 1250).
//!
//! A program of the person's outside a sandbox comes by docd's own socket
//! and names files by their paths. A confined app comes by a socket of its
//! own ([`Socket::Apps`](crate::allow::Socket::Apps)), and [`Ask`] has all it
//! can ask. It names a file as it finds it, `/documents/N/NAME`, or by a path
//! beneath a folder it was handed: N is a number in that app's own list,
//! which no other app can use. What is not in its hands is
//! [`Refused::NotYours`], whether or not it is there.
//!
//! Descriptors go beside the lines, in the order of the rows that say that
//! one comes with them. docd hands out none that a file of the person's
//! could be changed by: an app that may change a file does so at its place
//! under `/documents`, where a new file renamed over the old one takes its
//! place whole.

use serde::{Deserialize, Serialize};

use crate::plan::{Moment, Seen};
use crate::said::{Group, Why};
use crate::sign_in::{SignIn, Signing};
use crate::versions::{Draft, Drafted, Kept, NoVersions, Version, Versions, VersionsUse};
use crate::write::{Check, Hash, Mistake, NoSave, Saving};

/// Where a confined app finds the files it was handed.
pub const DOCUMENTS: &str = "/documents";

/// The most files one request names or hands over.
pub const FILES_MAX: usize = 10_000;

/// The most files a confined app opens with others at once.
pub const OPEN_AT_ONCE: usize = 16;

/// The most kinds of file a chooser is asked for.
pub const KINDS_MAX: usize = 32;

/// How long a ticket is good for, in seconds.
pub const TICKET_SECONDS: u64 = 30;

/// What any program can ask, a confined app among them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// The values of the person's Git settings that an app they allowed it
    /// (`git.settings`) is told: answered with [`Answer::GitSettings`], and
    /// with [`Refused::NotAllowed`] without that permission.
    GitSettings,
    /// The person chooses files, in a window attached to the one that asks.
    /// Answered with [`Answer::Handed`], without a row if they chose none.
    /// Closing the request closes the window.
    Choose(Choose),
    /// The person signs in with another party's account, in a window attached
    /// to the one that asks. Answered with [`Answer::SignedIn`]. Closing the
    /// request closes the window.
    SignIn(SignIn),
    /// Gives a ticket for files, for the program that a drop or a paste
    /// went to: answered with [`Answer::Ticket`].
    Offer(Offer),
    /// The files of a ticket, once: answered with [`Answer::Handed`].
    Take {
        /// The ticket.
        ticket: String,
        /// Whether the person said that the files are to be changed, not
        /// only read. The files come to be read alone if the ticket is for
        /// no more.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        change: bool,
    },
    /// Files it was handed before, to be used again: answered with
    /// [`Answer::Handed`], in the same order.
    Again {
        /// The files.
        files: Vec<String>,
    },
    /// Opens files, at most [`OPEN_AT_ONCE`], with the apps the person has
    /// for them: answered with [`Answer::Left`] once the desktop was told.
    /// The desktop starts nothing for a confined app unless the person is in
    /// it. The app is told [`Refused::Busy`] right after another such
    /// request or a link.
    Open {
        /// The files.
        files: Vec<String>,
        /// The activation token of the press that led to it, which only the
        /// window server judges: without a good one the windows open behind
        /// the person's work.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        press: Option<String>,
    },
    /// Has the app that opens its scheme opened with a link, or told of it
    /// while it runs: answered with [`Answer::Ok`] once the desktop was
    /// told, and with [`Refused::NoApp`] when none opens it. The link is one
    /// of [`crate::links::sendable`], or the answer is
    /// [`Refused::NotAllowed`]. A confined app is told [`Refused::Busy`]
    /// for a second link within a second, and the desktop starts nothing
    /// unless the person is in that app. The app that opens it asks
    /// [`Ask::SentBy`] who sent it.
    Link {
        /// The link.
        link: String,
        /// As for [`Ask::Open`]. One that comes with a client counts for
        /// nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        press: Option<String>,
        /// The AI client or the web page in whose chain the app sends it, as
        /// the app names it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<String>,
    },
    /// Who sent the link that an app was started with: answered once with
    /// [`Answer::SentBy`], and only to the app that it went to. The number
    /// is in [`SENT_BY`](crate::links::SENT_BY) of its environment. Any
    /// other is told [`Refused::NoTicket`], and has to take the link for one
    /// that the person did not send.
    SentBy {
        /// The number.
        sent: String,
    },
    /// Has the person shown a page of Settings or of the manual: answered
    /// with [`Answer::Ok`] once the desktop was told, and with
    /// [`Refused::NotAllowed`] for what names no page. A confined app is
    /// told [`Refused::Busy`] for a second page or link within a second,
    /// and the desktop starts nothing unless the person is in that app.
    Page {
        /// The page.
        page: Page,
        /// As for [`Ask::Open`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        press: Option<String>,
    },
    /// Has Atlas show the person a file or a folder where it is, chosen in
    /// the folder around it: answered with [`Answer::Ok`] once the desktop
    /// was told. A confined app names one that is in its hands, itself or in
    /// a folder, and is told [`Refused::NotYours`] for any other and
    /// [`Refused::NotAllowed`] for a copy, which is in no folder of the
    /// person's. It is told [`Refused::Busy`] for another file right after
    /// one, and the desktop shows nothing unless the person is in the app.
    Show {
        /// The file or the folder.
        file: String,
        /// As for [`Ask::Open`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        press: Option<String>,
    },
    /// Moves files it may change to the Trash: answered with
    /// [`Answer::Left`].
    Trash {
        /// The files.
        files: Vec<String>,
    },
    /// Which files it can use again, the last used first: answered with
    /// [`Answer::Held`] groups. A confined app is told its own.
    Held,
    /// It no longer needs these: they are out of its hands.
    LetGo {
        /// The files.
        files: Vec<String>,
    },
    /// An app would like to open the kinds of file it names by itself.
    /// Answered with [`Answer::Ok`] at once, whatever the person says to
    /// that, who is asked once and never again.
    Wish,
    /// Keeps a version of a file as it is on the disk now. Answered with
    /// [`Answer::Ok`] once the copy is on the disk to stay, also when the
    /// last version is the same already, and with [`Refused::NotKept`] when
    /// there is none.
    Keep {
        /// The file.
        file: String,
        /// Why now.
        why: Kept,
        /// Whether a descriptor comes with the line, of a file that holds
        /// what is kept instead: what the person left out, where that never
        /// was in the file itself. It is [`Refused::NotYours`] if none comes.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        beside: bool,
        /// The ID of the app that asks, which only a program outside a
        /// sandbox says itself: docd knows a confined app's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// The earlier versions of a file, whoever kept them: answered with
    /// [`Answer::Versions`] groups.
    Versions {
        /// The file.
        file: String,
    },
    /// One of them, to be read: answered with [`Answer::Version`].
    Version {
        /// The file.
        file: String,
        /// The version's ID.
        id: String,
    },
    /// Gives a file that the asker may change another name, moves it to
    /// another folder, or does both. Its versions, notes and rights go with
    /// it. On another drive it is there written out before the old one goes.
    /// Answered with [`Answer::Handed`], the file at its new place: a number
    /// that was the file's alone goes with it, and what the app has open
    /// stays open. A file that is on another drive now has to be opened again
    /// to write to it.
    ///
    /// Nothing is ever replaced: a name that is taken is
    /// [`Why::Taken`]. A confined app is told [`Refused::NotAllowed`] for a
    /// name with another ending or with a full stop at its start, and
    /// [`Refused::NotYours`] for a folder that it does not have.
    Move {
        /// The file.
        file: String,
        /// Its new name, if it gets one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The folder it goes to, if it goes to one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    /// Takes a file that the asker may change out of the Trash, back to
    /// where it was: answered with [`Answer::Ok`], and the file is where the
    /// app had it. Of several that were there, the one that went to the Trash
    /// last. [`Why::Missing`] if there is none, and [`Why::Taken`] if
    /// another file has its place.
    PutBack {
        /// The file, as the asker had it.
        file: String,
    },
    /// Whether there is a file in the Trash that [`Ask::PutBack`] would take
    /// out: answered with [`Answer::Ok`], or refused as that would be.
    InTrash {
        /// The file, as the asker had it.
        file: String,
    },
    /// Follows a file or folder in a confined app's hands. The app's own
    /// watch of a path below [`DOCUMENTS`] hears nothing of what other
    /// programs do to the file itself. [`Answer::Ok`] says that it is
    /// followed now, and from then on, until the request is closed, that it
    /// may hold something else, have another name or be gone: the app looks.
    /// A refusal ends the request, also later, when the folder that the file
    /// is in went or the file was taken back: the app looks then, and may ask
    /// again.
    Watch {
        /// The file.
        file: String,
    },
    /// All that an app has that was never saved, each time that is
    /// something else, for the person to find it in Settings. Answered with
    /// [`Answer::Dropped`]: what the person deleted there, which the app
    /// deletes then and names no more.
    Drafts {
        /// The drafts. docd lists those changed last, up to
        /// [`DRAFTS_MAX`](crate::versions::DRAFTS_MAX), and the beginning of
        /// words that are long.
        drafts: Vec<Draft>,
        /// The ID of the app, as in [`Ask::Keep`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// What the person chose for the documents of every app, in
    /// documents.json(5), which a confined app cannot read: answered with
    /// [`Answer::Settings`].
    Settings,
    /// Puts a text into a file that it may change and the person may not, by
    /// an administrator's yes (ADR 1351). A program outside a sandbox names
    /// the file's real path. The text comes beside, in a sealed
    /// memory file of at most [`TEXT_MAX`](crate::write::TEXT_MAX) bytes.
    /// Answered with [`Answer::Written`] or [`Answer::NotWritten`]. Closing
    /// the connection takes the question from the screen.
    Write {
        /// The file.
        file: String,
        /// What it held when the app read it.
        hash: Hash,
    },
    /// Puts back what such a file held before, by an administrator's yes
    /// again, if it still holds what was written. Answered as
    /// [`Ask::Write`] is.
    Unwrite {
        /// The number of [`Answer::Written`].
        act: u64,
    },
    /// Has the program that reads such a file say what is wrong with the text
    /// beside, which is in a memory file as for [`Ask::Write`]: answered with
    /// [`Answer::Checked`]. No file is touched and nobody asked.
    Check(Check),
}

/// What only a program outside a sandbox can ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Manage {
    /// Hands files to the apps that open them: answered with
    /// [`Answer::Opens`]. Who asks starts the apps, since docd has no screen
    /// to start one on.
    Open(Open),
    /// Which apps open a file: answered with [`Answer::Openers`].
    Openers {
        /// The file.
        file: String,
    },
    /// What the apps have in their hands: answered with [`Answer::Held`]
    /// groups.
    Held {
        /// Of this app alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// Takes files back from an app.
    TakeBack {
        /// The app's ID.
        app: String,
        /// The files' real paths; all it has if there is none here.
        files: Vec<String>,
    },
    /// The files that were opened or saved lately, the last first: answered
    /// with [`Answer::Recent`] groups.
    Recent {
        /// Those since then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<Moment>,
    },
    /// Follows that list: [`Answer::Recents`] says at the start, and whenever
    /// it changed, that it is to be asked for, until the request is closed.
    Recents,
    /// Takes files off that list.
    Forget {
        /// The files; the whole list if there is none here.
        files: Vec<String>,
    },
    /// The desktop is there, and starts what is asked for: an
    /// [`Answer::Start`], [`Answer::Chooser`], [`Answer::SignIn`] or [`Answer::Show`] for each,
    /// until the request is closed, and [`Answer::Recents`] as after [`Manage::Recents`]. The
    /// last program that asked this is the desktop.
    Desktop,
    /// The window server found that a press of the person's in the app that
    /// sent the link led to it: the desktop says so before it starts the app
    /// that opens the link, and nothing is taken for a press otherwise.
    /// Answered with [`Answer::Ok`].
    Pressed {
        /// The link's number, [`Asker::sent`].
        sent: String,
        /// The app that the person chose for it, where [`Answer::Which`]
        /// asked them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<With>,
    },
    /// The chooser with this number, which the desktop started, is there:
    /// answered with [`Answer::Choosing`]. The person chose nothing if the
    /// request is closed before [`Manage::Chosen`].
    Choosing {
        /// Its number.
        chooser: u64,
    },
    /// The window of the sign-in with this number, which the desktop started,
    /// is there: answered with [`Answer::Signing`]. The person did not sign
    /// in if the request is closed before [`Manage::SignedIn`].
    Signing {
        /// Its number.
        sign_in: u64,
    },
    /// The other party sent the person back to the app, at this address:
    /// answered with [`Answer::Ok`] once the app was told.
    SignedIn {
        /// The sign-in.
        sign_in: u64,
        /// The address: the app's callback, with what was added to it.
        address: String,
    },
    /// Whether the folder at this path can be the one that is chosen in it,
    /// for a chooser of [`How::FolderInPlace`]: answered with [`Answer::Ok`],
    /// or with [`Refused::InPlace`]. What takes its time to find out comes
    /// after [`Manage::Chosen`].
    MayChoose {
        /// The chooser.
        chooser: u64,
        /// The folder's path.
        folder: String,
    },
    /// What goes along with files that are chosen in it, as the subtitles of
    /// a film do: answered with [`Answer::Along`].
    Along {
        /// The chooser.
        chooser: u64,
        /// The files' real paths.
        files: Vec<String>,
    },
    /// What the person chose in it: answered with [`Answer::Ok`] once it can
    /// be handed over, and with why not else. The chooser goes on then, for
    /// them to choose again.
    Chosen {
        /// The chooser.
        chooser: u64,
        /// The files' real paths. One to save to need not be there.
        files: Vec<String>,
        /// The file that they said is to be replaced, as it was then. One
        /// that is another by now is not replaced ([`Why::Changed`]), and
        /// with none here nothing may be in the place ([`Why::Taken`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        over: Option<Seen>,
    },
    /// Serves what a new app has in its hands on the connection of a FUSE
    /// filesystem, whose descriptor comes with the line: the runner asks it
    /// before the app starts.
    Documents {
        /// The first process of the app.
        process: u64,
        /// How many docds served it before this one.
        #[serde(default, skip_serializing_if = "is_none")]
        before: u32,
    },
    /// What the runner of an app says to [`Answer::InPlace`] and
    /// [`Answer::TakenBack`], on the connection that [`Manage::Documents`]
    /// came by. It is not answered.
    InPlace {
        /// The number of what it answers.
        number: u64,
        /// Why it was not done, if it was not.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<NotInPlace>,
    },
    /// What it says on the same connection of each folder that is in the app's
    /// view already, to a docd that serves the run after another: one that the
    /// app is not to have any more is answered with [`Answer::TakenBack`].
    WorksIn {
        /// The folder's path.
        folder: String,
    },
    /// The room that earlier versions take, by app: answered with
    /// [`Answer::VersionsUse`].
    VersionsUse,
    /// Deletes the versions that an app kept, on the drives that are here:
    /// answered with [`Answer::Ok`] once they are gone.
    ClearVersions {
        /// The app's ID, as in [`AppUse`](crate::versions::AppUse).
        app: String,
    },
    /// What the apps have that was never saved, the last changed first:
    /// answered with [`Answer::Drafts`] groups.
    Drafts,
    /// Takes a draft off that list. The app deletes it when it says the next
    /// time what it has, unless the draft was changed since: then it is in
    /// the list again. Answered with [`Answer::Ok`].
    DropDraft {
        /// The app's ID.
        app: String,
        /// The key of its publisher, as [`Drafted`] has it. Without one it is
        /// the draft of each app with that ID.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        /// The draft's.
        id: String,
    },
}

impl Ask {
    /// How many descriptors come with the line.
    #[must_use]
    pub fn beside(&self) -> usize {
        match self {
            Ask::Offer(offer) => {
                offer.files.iter().filter(|file| matches!(file, Offered::Made(_))).count()
            }
            Ask::Keep { beside, .. } => usize::from(*beside),
            Ask::Write { .. } | Ask::Check(_) => 1,
            _ => 0,
        }
    }
}

impl Manage {
    /// How many descriptors come with the line.
    #[must_use]
    pub fn beside(&self) -> usize {
        usize::from(matches!(self, Manage::Documents { .. }))
    }
}

impl Answer {
    /// How many descriptors come with the line.
    #[must_use]
    pub fn beside(&self) -> usize {
        match self {
            Answer::Handed(files) => files.descriptors(),
            Answer::Version(_) | Answer::InPlace(_) => 1,
            _ => 0,
        }
    }
}

impl Group<Handed> {
    /// How many of the files come with a descriptor.
    #[must_use]
    pub fn descriptors(&self) -> usize {
        self.rows.iter().filter(|row| row.descriptor).count()
    }
}

/// Words of this module where a line has them, among all that docd is asked
/// and answers. Every app is linked with what asks for files, so that part
/// reads and writes `Asked<Line<Ask>>` and `Answered<Line<Reply>>`, and an
/// app has no code for words about jobs, the Trash and the like. One with
/// documents reads `Answered<Line<DocumentReply>>` too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Line<T> {
    /// As [`ask::Ask::App`](crate::ask::Ask::App) and
    /// [`ask::Answer::App`](crate::ask::Answer::App).
    App(T),
}

/// [`ask::Ask::Close`](crate::ask::Ask::Close), which goes with the words in
/// a [`Line`] and belongs to none of the two modules' questions alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Closes {
    /// Nobody waits for the request any more.
    Close,
}

/// What [`Ask::Choose`], [`Ask::SignIn`], [`Ask::Offer`], [`Ask::Take`] and
/// [`Ask::Again`] are answered with: that part of [`Answer`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    /// As [`Answer::Refused`].
    Refused(Refused),
    /// As [`Answer::Handed`].
    Handed(Group<Handed>),
    /// As [`Answer::Ticket`].
    Ticket(String),
    /// As [`Answer::SignedIn`].
    SignedIn(Option<String>),
}

/// What the questions about an app's documents are answered with, from
/// [`Ask::Keep`] to [`Ask::Settings`]: that part of [`Answer`]. Only
/// [`Ask::Move`] is answered with a [`Reply`], since it hands a file over,
/// and [`Ask::InTrash`] and [`Ask::Watch`], which apps without documents ask
/// too, with a [`Yes`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DocumentReply {
    /// As [`Answer::Refused`].
    Refused(Refused),
    /// As [`Answer::Ok`].
    Ok,
    /// As [`Answer::Versions`].
    Versions(Versions),
    /// As [`Answer::Version`].
    Version(Version),
    /// As [`Answer::Dropped`].
    Dropped(Vec<String>),
    /// As [`Answer::Settings`].
    Settings(Settings),
    /// As [`Answer::SentBy`].
    SentBy(Sender),
    /// As [`Answer::GitSettings`].
    GitSettings(crate::git_settings::Settings),
}

/// What [`Ask::InTrash`] and [`Ask::Watch`] are answered with: that part of
/// [`Answer`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Yes {
    /// As [`Answer::Refused`].
    Refused(Refused),
    /// As [`Answer::Ok`].
    Ok,
}

/// What [`Ask::Write`], [`Ask::Unwrite`] and [`Ask::Check`] are answered
/// with: that part of [`Answer`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SaveReply {
    /// As [`Answer::Refused`].
    Refused(Refused),
    /// As [`Answer::Written`].
    Written(u64),
    /// As [`Answer::NotWritten`].
    NotWritten(NoSave),
    /// As [`Answer::Checked`].
    Checked(Vec<Mistake>),
}

/// A part of [`Answer`] that an app reads.
pub trait Beside {
    /// How many descriptors come with the line.
    fn beside(&self) -> usize;
}

impl Beside for Reply {
    fn beside(&self) -> usize {
        match self {
            Reply::Handed(files) => files.descriptors(),
            Reply::Refused(_) | Reply::Ticket(_) | Reply::SignedIn(_) => 0,
        }
    }
}

impl Beside for Yes {
    fn beside(&self) -> usize {
        0
    }
}

impl Beside for SaveReply {
    fn beside(&self) -> usize {
        0
    }
}

impl Beside for DocumentReply {
    fn beside(&self) -> usize {
        usize::from(matches!(self, DocumentReply::Version(_)))
    }
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
fn is_none(count: &u32) -> bool {
    *count == 0
}

/// What the person is to choose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choose {
    /// What for.
    pub how: How,
    /// The kinds of file to show, each by itself in the list of kinds; every
    /// file if there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<Kind>,
    /// What the program would have the window called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The window that asks, by the name that the window server gave it for
    /// other programs (`xdg_foreign`).
    pub window: String,
    /// The folder to begin in. A confined app names one that it was handed, a
    /// file that it was handed by itself, for the folder that this is in, or
    /// one of those that every home has, such as `downloads`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// What a chooser is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    /// A file to open.
    One,
    /// Files to open.
    Many,
    /// A folder, to work in.
    Folder,
    /// A folder that the program only reads: it gets no right to change what
    /// is inside.
    FolderToRead,
    /// A folder that the app works in at its own path, as every other program
    /// does (ADR 1471). An app that has no permission for it
    /// (`files.in-place`) is told [`Refused::NotAllowed`]; for a program
    /// outside a sandbox it is as [`How::Folder`].
    FolderInPlace,
    /// Where to save something under a new name, and this is the name it
    /// has in the field.
    Save(String),
}

impl How {
    /// Whether a folder is chosen.
    #[must_use]
    pub fn is_folder(&self) -> bool {
        matches!(self, How::Folder | How::FolderToRead | How::FolderInPlace)
    }
}

/// A kind of file in a chooser's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kind {
    /// What the program calls it.
    pub name: String,
    /// The endings, without their dots.
    pub endings: Vec<String>,
}

/// Files for another program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// The files.
    pub files: Vec<Offered>,
    /// Whether whoever takes them may change them, if the person says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change: bool,
}

/// A file for another program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Offered {
    /// One at this place.
    At(String),
    /// One of the program's own, by the descriptor that comes with the line:
    /// whoever takes the ticket gets a copy under this name.
    Made(String),
}

/// An app, whichever of its versions and however often it runs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AppKey {
    /// Its ID.
    pub id: String,
    /// The key that signed it: another publisher's app of the same ID is
    /// another app.
    pub key: String,
}

/// Files to be opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    /// The files.
    pub files: Vec<String>,
    /// With this app, not with the one the person has for their kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<With>,
    /// Only to be read, whatever the app could do with them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// The app that it is done for, if a program outside a sandbox does it
    /// for one: it is as if that app asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<AppKey>,
}

/// A page of the system's own to be shown, which is no link: no app sends
/// another an address of `settings:`, `manual:` or `tool:`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Page {
    /// A page of Settings, by the word it lists it by, or by two with a `/`
    /// between them for a page in a page. `apps/installed/ID` is that of an
    /// installed app, and one more word a page of the app's own settings.
    Settings(String),
    /// A page of the manual.
    Manual {
        /// Its name.
        name: String,
        /// Its section.
        section: String,
    },
    /// One of the [`TOOLS`], by its launcher's name.
    Tool(String),
}

/// The tools of the system that an app may open: each only shows something,
/// and starts with nothing said to it.
pub const TOOLS: &[&str] = &["monitor"];

/// The section of a [`Page::Manual`] that is a topic of Help, not a page of
/// the manual.
pub const TOPIC: &str = "help";

/// The most bytes of each word of a [`Page`], and of an app's ID there.
const PAGE_MAX: usize = 64;
const APP_MAX: usize = 128;

/// What the names of the installed apps' pages of Settings begin with, and
/// the page there that shows one.
const OF_APPS: &str = "apps/installed/";
const APPS_PAGE: &str = "installed-apps";

impl Page {
    /// The program of the system's that shows the page and what it is
    /// started with, if the words can name a page: none of them can be taken
    /// for an option or a path.
    #[must_use]
    pub fn shown_by(&self) -> Option<(&'static str, Vec<String>)> {
        let of = |text: &str, most: usize, more: &str| {
            text.len() <= most
                && text.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                && text.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
        };
        let word = |text: &str, more: &str| of(text, PAGE_MAX, more);
        match self {
            Page::Tool(name) => {
                TOOLS.iter().find(|tool| *tool == name).map(|tool| (*tool, Vec::new()))
            }
            Page::Settings(page) => {
                let is_small = !page.bytes().any(|b| b.is_ascii_uppercase());
                if let Some(its) = page.strip_prefix(OF_APPS) {
                    let (app, its) = its.split_once('/').map_or((its, None), |(a, b)| (a, Some(b)));
                    let is_one = of(app, APP_MAX, "-.@") && its.is_none_or(|its| word(its, "-"));
                    let words = [Some(APPS_PAGE), Some(app), its].into_iter().flatten();
                    return (is_small && is_one)
                        .then(|| ("settings", words.map(str::to_owned).collect()));
                }
                let mut words = page.splitn(2, '/');
                (is_small && words.all(|text| word(text, "-")))
                    .then(|| ("settings", vec![page.clone()]))
            }
            Page::Manual { name, section } => {
                (word(name, "-._+@:") && word(section, "-.")).then(|| {
                    // Help takes a topic, which has no section, by its name
                    // alone. It searches for a name that it has no page of.
                    let page = match section.as_str() {
                        TOPIC => name.clone(),
                        section => format!("{name}({section})"),
                    };
                    ("help", vec![format!("--page={page}")])
                })
            }
        }
    }
}

/// An app, and which of its launchers if it has several.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct With {
    /// Its ID.
    pub app: String,
    /// The ID of the launcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher: Option<String>,
    /// The way that the launcher starts, for a line that the app adds to the
    /// menu of files (ADR 1291): `@file-ID`. docd looks up whether the app
    /// has that line for the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<String>,
}

impl With {
    /// The app and the launcher in `BUNDLE/LAUNCHER`, as bundled(8) names
    /// one, or a program of the system's. A line of the menu of files has its
    /// way behind the launcher.
    #[must_use]
    pub fn of(launcher: &str) -> With {
        let Some((app, launcher)) = launcher.split_once('/') else {
            return With { app: launcher.to_owned(), launcher: None, way: None };
        };
        // The ID of a bundle can have an `@` of its own.
        let (launcher, way) = launcher.split_at(launcher.find('@').unwrap_or(launcher.len()));
        With {
            app: app.to_owned(),
            launcher: Some(launcher.to_owned()),
            way: Some(way.to_owned()).filter(|way| !way.is_empty()),
        }
    }

    /// The words after `bundle` that start it, for an app of a bundle.
    #[must_use]
    pub fn run_words(&self) -> Option<Vec<String>> {
        let launcher = self.launcher.as_deref()?;
        let way = self.way.iter().flat_map(|way| ["--task", way]);
        let words = ["run", "--launcher", launcher].into_iter().chain(way).chain([&*self.app]);
        Some(words.map(str::to_owned).collect())
    }
}

/// What docd answers to either.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// To [`Ask::GitSettings`].
    GitSettings(crate::git_settings::Settings),
    /// It was done.
    Ok,
    /// It was not. The request is over.
    Refused(Refused),
    /// Files that are in the program's hands now.
    Handed(Group<Handed>),
    /// A ticket, for one use within [`TICKET_SECONDS`].
    Ticket(String),
    /// What could not be done with which files; none if all was done.
    Left(Vec<(String, Refused)>),
    /// What apps have in their hands.
    Held(Group<Held>),
    /// The apps to start, and the files that none was found for.
    Opens(Opens),
    /// The apps that open a file.
    Openers(Openers),
    /// Files opened or saved lately.
    Recent(Group<Recent>),
    /// What goes along with files.
    Along(Vec<Along>),
    /// Start this app.
    Start(Start),
    /// Ask the person which app opens links of this kind, and start that.
    Which(Which),
    /// Start the chooser with this number.
    Chooser(u64),
    /// Start the window of the sign-in with this number.
    SignIn(u64),
    /// Have Atlas show a file or a folder in the folder around it.
    Show {
        /// Its real path.
        path: String,
        /// Who asks for it.
        by: Asker,
    },
    /// Who sent a link.
    SentBy(Sender),
    /// The list of recent files is another than before.
    Recents,
    /// The text is in the file, and [`Ask::Unwrite`] takes this number for
    /// as long as docd has what was there before.
    Written(u64),
    /// It is not, and the file is as it was.
    NotWritten(NoSave),
    /// What a check found; none when the text can be used.
    Checked(Vec<Mistake>),
    /// What the person is to choose there. [`Answer::Ok`] follows when the
    /// program that asked no longer waits, and the chooser closes.
    Choosing(Box<Choosing>),
    /// Where the person is to sign in there. [`Answer::Ok`] follows as for a
    /// chooser.
    Signing(Box<Signing>),
    /// The address that the person came back to the app at, or none if they
    /// did not sign in.
    SignedIn(Option<String>),
    /// The earlier versions of a file.
    Versions(Versions),
    /// One of them, whose descriptor comes with the line and can only be
    /// read by.
    Version(Version),
    /// The IDs of the drafts that the person deleted.
    Dropped(Vec<String>),
    /// The room that versions take.
    VersionsUse(VersionsUse),
    /// What was never saved.
    Drafts(Group<Drafted>),
    /// What the person chose for documents.
    Settings(Settings),
    /// To the runner of an app, after [`Manage::Documents`]: a folder that the
    /// app is to have in place, whose descriptor comes with the line. Answered
    /// with [`Manage::InPlace`].
    InPlace(InPlace),
    /// To the same: the folder at this path was taken back from the app, which
    /// is to end if it has it. Answered with [`Manage::InPlace`] once it has,
    /// or with [`NotInPlace::Failed`] if some of it still runs.
    TakenBack {
        /// The number of this.
        number: u64,
        /// The folder's path.
        path: String,
    },
}

/// The longest path of a folder in place, in bytes: what the kernel takes.
pub const IN_PLACE_PATH_MAX: usize = 4096;

/// The most folders that one app has in place: more than anybody works in at
/// once, and far fewer than a view can hold.
pub const IN_PLACE_MAX: usize = 64;

/// A folder for the runner of an app to look at, or to put into its view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InPlace {
    /// The number of this.
    pub number: u64,
    /// The folder's path, at most [`IN_PLACE_PATH_MAX`] bytes of it.
    pub path: String,
    /// What is to be done.
    pub step: Step,
}

/// What the runner of an app does with a folder. An app gets one by
/// [`Step::Search`] and then [`Step::Attach`]: between the two the person may
/// have thought better of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// Says what it sees at a glance.
    Look,
    /// Looks through all that is in it too, which takes its time.
    Search,
    /// Puts the folder that it searched last into the app's view.
    Attach,
}

/// Why an app cannot have a folder in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotInPlace {
    /// It is the person's home folder, or holds it.
    Home,
    /// It holds keys, or files that programs start from, or is in a folder of
    /// those.
    Keys,
    /// It belongs to the system, to another person or to another app.
    System,
    /// A link leads to it, or is on the way to it.
    Link,
    /// It is on a drive that can be unplugged, or on another computer.
    Drive,
    /// Its path has characters that nobody sees.
    Hidden,
    /// A file in it is one of the person's keys, or a file that programs start
    /// from, under another name.
    OtherName,
    /// It holds more than can be looked through for such a file.
    TooLarge,
    /// The app has it to read alone.
    ToRead,
    /// It holds a folder that the app has already.
    Around,
    /// It is not there any more, or another folder has its path.
    Moved,
    /// The app has as many as [`IN_PLACE_MAX`].
    TooMany,
    /// It was started at a terminal, which gives it none.
    AtTerminal,
    /// The system could not do it.
    Failed,
}

/// What the person chose for the documents of every app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Settings {
    /// When documents are saved.
    pub saves: Saves,
    /// Whether one that is saved when asked is also saved as the person goes
    /// to another window.
    #[serde(default)]
    pub when_leaving: bool,
    /// The paper they print on; none for that of their country.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<Paper>,
}

/// When documents are saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Saves {
    /// As the person works.
    #[default]
    ByItself,
    /// When they say so.
    WhenAsked,
}

/// A size of paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Paper {
    /// 8.5 by 11 inches.
    Letter,
    /// 210 by 297 millimeters.
    A4,
}

/// Why something was not done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refused {
    /// docd cannot tell which app asks, as it cannot of one that ran when
    /// bundled(8) was started again: the app has to be started again.
    Unknown,
    /// No program of this kind asks that: a confined app none of
    /// [`Manage`] and nothing outside [`Ask`].
    NotAllowed,
    /// The file is not in the app's hands, or not to be changed.
    NotYours,
    /// There is no such ticket, or no longer.
    NoTicket,
    /// Nothing here can show a window: there is no desktop.
    NoDesktop,
    /// The window has a chooser already, or another file of the app's was
    /// shown in its folder just before.
    Busy,
    /// More than [`FILES_MAX`] files, or [`KINDS_MAX`] kinds.
    TooMany,
    /// There is no such app, or it opens no files.
    NoApp,
    /// No version is kept of the file, and why.
    NotKept(NoVersions),
    /// Why an app cannot have the folder in place.
    InPlace(NotInPlace),
    /// What was taken back is still in the app's reach: it, or something that
    /// it started, could not be ended.
    StillRuns,
    /// What became of the file itself.
    Failed(Why),
}

/// A file or folder in a program's hands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    /// Where the program finds it.
    pub path: String,
    /// Where it really is, for a title or a list of files, if that is
    /// another place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// Whether it is a folder, with all that is in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// Whether the program may change it: false too for a file that the
    /// person protected, or that is on a drive which can only be read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change: bool,
    /// Whether it is a copy that was made for this program, to be moved to
    /// where it is to stay.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copy: bool,
    /// Whether a descriptor to read it by comes with the line. None comes
    /// with a folder, a file that is not there yet or that the person may
    /// not read, and what a program outside a sandbox is told.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub descriptor: bool,
    /// The name of the person it belongs to, if it is somebody else's who
    /// does not let this one change it: [`Handed::change`] is false then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// How its text can be saved. Only an app is told, of a file it was
    /// given a descriptor of and may change.
    #[serde(default, skip_serializing_if = "is_free")]
    pub saves: Saving,
}

fn is_free(saves: &Saving) -> bool {
    *saves == Saving::Freely
}

/// What an app can use, now or again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// The app's ID.
    pub app: String,
    /// Where the app finds it.
    pub path: String,
    /// Where it really is.
    pub place: String,
    /// Whether it is a folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// Whether the app may change it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change: bool,
    /// When it was used last.
    pub used: Moment,
    /// Whether the app runs and was given a descriptor of it, which it can
    /// read by until it ends though the file is taken back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    /// Whether it is a folder that the app works in at its own path
    /// ([`How::FolderInPlace`]). Taking it back ends the app.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
}

/// What an app is handed with a file, since it cannot do without.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Along {
    /// Its real path.
    pub path: String,
    /// Whether it is the folder of the file, with all that is in it, which
    /// the app may change then as it may the file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
}

/// What became of files to be opened.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opens {
    /// The apps, each once.
    pub starts: Vec<Start>,
    /// The files that no app is started for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<NotOpened>,
}

/// An app to be started with files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    /// The app.
    pub with: With,
    /// What it is called.
    pub name: String,
    /// Whether it runs in a terminal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// The files, as the app finds them, or a link.
    pub files: Vec<String>,
    /// Who asked for this, where the desktop is told to start it. None where
    /// the program that asked starts it itself, for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<Asker>,
}

/// The most apps of a [`Which`]: as many as a question can name. Default
/// apps in Settings has them all.
pub const WHICH_MAX: usize = 8;

/// A link that no app opens by itself, though some could.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Which {
    /// The scheme by which the choice is kept: `https` for `http` too.
    pub kind: String,
    /// The link.
    pub link: String,
    /// The apps, the first installed first, and what each is called.
    pub apps: Vec<(With, String)>,
    /// Who asked for it.
    pub asked: Asker,
}

/// Who has the desktop start an app or show a file, and by what.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asker {
    /// The ID of the confined app that asks, or none for a program outside a
    /// sandbox. Nothing is done for an app unless the person works in a
    /// window of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The activation token that came with it, which may be anything: the
    /// window server says whether it is of a press in that app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<String>,
    /// The number by which the app that a link goes to asks who sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
}

/// Who sent a link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sender {
    /// The ID of the confined app that sent it, or none for a program outside
    /// a sandbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The AI client or the web page that had it sent, as the app that sent
    /// it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// Whether the window server found a press of the person's in the app
    /// that sent it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pressed: bool,
}

/// A file that no app is started for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotOpened {
    /// The file.
    pub file: String,
    /// Why.
    pub why: NotOpenedWhy,
}

/// Why no app is started for a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotOpenedWhy {
    /// No app here opens its kind, which this is.
    NoApp(String),
    /// It is a program, a script, a package or a launcher, whose kind this
    /// is: the person says what is done with it (ADR 1228).
    Acts(String),
    /// It would go to the app that asks, which does not have it: the person
    /// gives an app its files.
    Asks,
    /// What became of the file.
    Failed(Why),
}

/// The apps that open a file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Openers {
    /// The file's kind, as a media type.
    pub kind: String,
    /// What a person calls such a file.
    pub words: String,
    /// The apps, the one that opens it by itself first.
    pub apps: Vec<Opener>,
}

/// An app that opens a kind of file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opener {
    /// The app.
    pub with: With,
    /// What it is called.
    pub name: String,
    /// Whether it changes such files, or only shows them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change: bool,
    /// Whether it runs in a terminal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// Whether it opens such a file by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
    /// Whether it is confined, and so has to be handed the file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confined: bool,
}

/// A file that was opened or saved lately.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    /// Its path.
    pub path: String,
    /// When, the last time.
    pub at: Moment,
    /// How often, in the time the list goes back.
    pub times: u32,
    /// The ID of the app that had it last, if one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// What a chooser shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choosing {
    /// What was asked for.
    pub choose: Choose,
    /// The ID of the app, if a confined one asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The real path of the folder to begin in: the one that was asked for,
    /// or else the one in which the person chose for that app last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{
        Answer, Ask, Beside, Choose, Closes, DocumentReply, Handed, How, InPlace, Kind, Line,
        Manage, NotInPlace, Offer, Offered, Paper, Refused, Reply, Saves, Settings, Step, With,
        Yes,
    };
    use crate::ask;
    use crate::plan::Moment;
    use crate::said::{Group, Why};
    use crate::versions::{
        Draft, Drafted, Keeper, Kept, NoVersions, Version, Versions, VersionsUse,
    };
    use crate::write::{Never, NoSave, Saving};

    fn line(ask: ask::Ask) -> String {
        serde_json::to_string(&ask::Asked { id: 7, ask }).unwrap()
    }

    #[test]
    fn a_line_of_the_menu_of_files_names_its_app_its_launcher_and_its_way() {
        let line = With::of("org.example.write@2/main@file-count");
        assert_eq!(line.app, "org.example.write@2");
        assert_eq!(line.launcher.as_deref(), Some("main"));
        let words = ["run", "--launcher", "main", "--task", "@file-count", "org.example.write@2"];
        assert_eq!(line.run_words().unwrap(), words);
        assert_eq!(With::of("org.example.write@2/main").way, None);
        assert_eq!(With::of("nano").run_words(), None);
    }

    #[test]
    fn the_words_are_these() {
        let kinds = vec![Kind { name: "Pictures".into(), endings: vec!["png".into()] }];
        let choose =
            Choose { how: How::Many, kinds, title: None, window: "w".into(), folder: None };
        let said = concat!(
            r#"{"id":7,"ask":{"app":{"choose":{"how":"many","#,
            r#""kinds":[{"name":"Pictures","endings":["png"]}],"window":"w"}}}}"#
        );
        assert_eq!(line(ask::Ask::App(Ask::Choose(choose.clone()))), said);
        let read: ask::Asked = serde_json::from_str(said).unwrap();
        assert_eq!(read.ask, ask::Ask::App(Ask::Choose(choose)));
        assert_eq!(serde_json::to_string(&How::FolderToRead).unwrap(), r#""folder-to-read""#);
        let files = vec![Offered::At("/documents/3/a.txt".into()), Offered::Made("b.png".into())];
        assert_eq!(
            line(ask::Ask::App(Ask::Offer(Offer { files, change: false }))),
            r#"{"id":7,"ask":{"app":{"offer":{"files":[{"at":"/documents/3/a.txt"},{"made":"b.png"}]}}}}"#
        );
        assert_eq!(
            line(ask::Ask::Manage(Manage::Documents { process: 71, before: 0 })),
            r#"{"id":7,"ask":{"manage":{"documents":{"process":71}}}}"#
        );
        assert_eq!(serde_json::to_string(&How::FolderInPlace).unwrap(), r#""folder-in-place""#);
        let given = Manage::InPlace { number: 3, refused: None };
        assert_eq!(
            line(ask::Ask::Manage(given)),
            r#"{"id":7,"ask":{"manage":{"in-place":{"number":3}}}}"#
        );
        assert_eq!(
            line(ask::Ask::Manage(Manage::WorksIn { folder: "/users/dana/plans".into() })),
            r#"{"id":7,"ask":{"manage":{"works-in":{"folder":"/users/dana/plans"}}}}"#
        );
        let refused = Manage::InPlace { number: 3, refused: Some(NotInPlace::OtherName) };
        assert_eq!(
            line(ask::Ask::Manage(refused)),
            r#"{"id":7,"ask":{"manage":{"in-place":{"number":3,"refused":"other-name"}}}}"#
        );
        let folder = Answer::InPlace(InPlace {
            number: 3,
            path: "/users/dana/plans".into(),
            step: Step::Search,
        });
        assert_eq!(folder.beside(), 1, "the folder itself");
        assert_eq!(
            serde_json::to_string(&folder).unwrap(),
            r#"{"in-place":{"number":3,"path":"/users/dana/plans","step":"search"}}"#
        );
    }

    #[test]
    fn a_file_in_an_apps_hands_says_only_what_is_so() {
        let handed = Handed {
            path: "/documents/3/a.txt".into(),
            place: Some("/users/dana/a.txt".into()),
            folder: false,
            change: true,
            copy: false,
            descriptor: true,
            owner: None,
            saves: Saving::Freely,
        };
        let answer = |answer| serde_json::to_string(&ask::Answer::App(answer)).unwrap();
        assert_eq!(
            answer(Answer::Handed(Group { rows: vec![handed], more: false })),
            concat!(
                r#"{"app":{"handed":{"rows":[{"path":"/documents/3/a.txt","#,
                r#""place":"/users/dana/a.txt","change":true,"descriptor":true}]}}}"#
            )
        );
        assert_eq!(
            answer(Answer::NotWritten(NoSave::Never(Never::Link("/a".into())))),
            r#"{"app":{"not-written":{"never":{"link":"/a"}}}}"#
        );
        assert_eq!(
            answer(Answer::Refused(Refused::NotYours)),
            r#"{"app":{"refused":"not-yours"}}"#
        );
    }

    #[test]
    fn an_app_reads_and_writes_the_lines_of_docd() {
        let ask = Ask::Again { files: vec!["/documents/3/a.txt".into()] };
        let asked = ask::Asked { id: 0, ask: Line::App(ask.clone()) };
        let whole = ask::Asked { id: 0, ask: ask::Ask::App(ask) };
        assert_eq!(serde_json::to_string(&asked).unwrap(), serde_json::to_string(&whole).unwrap());
        let closes = serde_json::to_string(&ask::Asked { id: 7, ask: Closes::Close }).unwrap();
        assert_eq!(closes, line(ask::Ask::Close));

        let read = |answer| {
            let line = ask::Answered { id: 0, answer: ask::Answer::App(answer) };
            let line = serde_json::to_string(&line).unwrap();
            let read = serde_json::from_str::<ask::Answered<Line<Reply>>>(&line);
            read.ok().map(|answered| match answered.answer {
                Line::App(reply) => reply,
            })
        };
        let files = Group {
            rows: vec![Handed {
                saves: Saving::Freely,
                path: "/documents/3/a.txt".into(),
                place: None,
                folder: false,
                change: false,
                copy: false,
                descriptor: true,
                owner: None,
            }],
            more: true,
        };
        assert_eq!(read(Answer::Handed(files.clone())), Some(Reply::Handed(files)));
        assert_eq!(read(Answer::Ticket("t".into())), Some(Reply::Ticket("t".into())));
        let refused = Refused::Failed(Why::Missing);
        assert_eq!(read(Answer::Refused(refused.clone())), Some(Reply::Refused(refused)));
        assert_eq!(read(Answer::Recents), None);
    }

    #[test]
    fn an_app_with_documents_reads_the_answers_about_them() {
        let read = |answer: &Answer| {
            let line = ask::Answered { id: 0, answer: ask::Answer::App(answer.clone()) };
            let line = serde_json::to_string(&line).unwrap();
            let read = serde_json::from_str::<ask::Answered<Line<DocumentReply>>>(&line);
            let Line::App(reply) = read.unwrap().answer;
            assert_eq!(reply.beside(), answer.beside());
            reply
        };
        let version = Version {
            id: "7".into(),
            moment: Moment(5, 0),
            size: 1,
            why: Some(Kept::Resumed),
            by: Keeper::Computer,
        };
        let versions =
            Versions { rows: Group { rows: vec![version.clone()], more: true }, none: None };
        let refused = Refused::NotKept(NoVersions::Off);
        let settings = Settings { saves: Saves::WhenAsked, ..Settings::default() };
        for (answer, reply) in [
            (Answer::Ok, DocumentReply::Ok),
            (Answer::Refused(refused.clone()), DocumentReply::Refused(refused)),
            (Answer::Versions(versions.clone()), DocumentReply::Versions(versions)),
            (Answer::Version(version.clone()), DocumentReply::Version(version)),
            (Answer::Dropped(vec!["u3".into()]), DocumentReply::Dropped(vec!["u3".into()])),
            (Answer::Settings(settings), DocumentReply::Settings(settings)),
        ] {
            assert_eq!(read(&answer), reply);
        }
    }

    #[test]
    fn an_app_that_follows_a_file_reads_yes_or_why_not() {
        for (answer, reply) in [
            (Answer::Ok, Some(Yes::Ok)),
            (Answer::Refused(Refused::NotYours), Some(Yes::Refused(Refused::NotYours))),
            (Answer::Recents, None),
        ] {
            let line = ask::Answered { id: 3, answer: ask::Answer::App(answer) };
            let line = serde_json::to_string(&line).unwrap();
            let read = serde_json::from_str::<ask::Answered<Line<Yes>>>(&line).ok();
            let yes = read.map(|answered| {
                let Line::App(yes) = answered.answer;
                yes
            });
            assert_eq!(yes, reply);
        }
    }

    #[test]
    fn versions_and_drafts_are_asked_for_in_these_words() {
        let file = || "/documents/3/a.txt".to_owned();
        let draft = Draft {
            id: "u3".into(),
            title: "Untitled 3".into(),
            detail: String::new(),
            changed: Moment(5, 0),
        };
        for (asks, said) in [
            (
                Ask::Keep { file: file(), why: Kept::Resumed, beside: false, app: None },
                r#"{"keep":{"file":"/documents/3/a.txt","why":"resumed"}}"#,
            ),
            (
                Ask::Keep { file: file(), why: Kept::LeftOut, beside: true, app: None },
                r#"{"keep":{"file":"/documents/3/a.txt","why":"left-out","beside":true}}"#,
            ),
            (Ask::Versions { file: file() }, r#"{"versions":{"file":"/documents/3/a.txt"}}"#),
            (
                Ask::Version { file: file(), id: "7".into() },
                r#"{"version":{"file":"/documents/3/a.txt","id":"7"}}"#,
            ),
            (
                Ask::Move { file: file(), name: Some("b.txt".into()), folder: None },
                r#"{"move":{"file":"/documents/3/a.txt","name":"b.txt"}}"#,
            ),
            (Ask::PutBack { file: file() }, r#"{"put-back":{"file":"/documents/3/a.txt"}}"#),
            (Ask::InTrash { file: file() }, r#"{"in-trash":{"file":"/documents/3/a.txt"}}"#),
            (Ask::Watch { file: file() }, r#"{"watch":{"file":"/documents/3/a.txt"}}"#),
            (
                Ask::Drafts { drafts: vec![draft.clone()], app: None },
                r#"{"drafts":{"drafts":[{"id":"u3","title":"Untitled 3","changed":[5,0]}]}}"#,
            ),
            (Ask::Settings, r#""settings""#),
            (
                Ask::Page { page: super::Page::Settings("sound".into()), press: None },
                r#"{"page":{"page":{"settings":"sound"}}}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&asks).unwrap(), said);
            assert_eq!(serde_json::from_str::<Ask>(said).unwrap(), asks);
        }
        for (asks, said) in [
            (Manage::VersionsUse, r#""versions-use""#),
            (
                Manage::ClearVersions { app: "org.one".into() },
                r#"{"clear-versions":{"app":"org.one"}}"#,
            ),
            (Manage::Drafts, r#""drafts""#),
            (
                Manage::DropDraft { app: "org.one".into(), key: None, id: "u3".into() },
                r#"{"drop-draft":{"app":"org.one","id":"u3"}}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&asks).unwrap(), said);
            assert_eq!(serde_json::from_str::<Manage>(said).unwrap(), asks);
        }
        let version = Version {
            id: "7".into(),
            moment: Moment(5, 0),
            size: 1,
            why: None,
            by: Keeper::Computer,
        };
        let drafted = Drafted { app: "org.one".into(), key: String::new(), draft };
        for (answers, beside, said) in [
            (
                Answer::Version(version),
                1,
                r#"{"version":{"id":"7","moment":[5,0],"size":1,"by":"computer"}}"#,
            ),
            (Answer::Dropped(vec!["u3".into()]), 0, r#"{"dropped":["u3"]}"#),
            (
                Answer::Drafts(Group { rows: vec![drafted], more: false }),
                0,
                concat!(
                    r#"{"drafts":{"rows":[{"app":"org.one","id":"u3","title":"Untitled 3","#,
                    r#""changed":[5,0]}]}}"#
                ),
            ),
            (
                Answer::Settings(Settings::default()),
                0,
                r#"{"settings":{"saves":"by-itself","when-leaving":false}}"#,
            ),
            (
                Answer::Settings(Settings {
                    saves: Saves::WhenAsked,
                    when_leaving: true,
                    paper: Some(Paper::A4),
                }),
                0,
                r#"{"settings":{"saves":"when-asked","when-leaving":true,"paper":"a4"}}"#,
            ),
            (
                Answer::VersionsUse(VersionsUse::default()),
                0,
                r#"{"versions-use":{"apps":[],"bytes":0,"most":0}}"#,
            ),
            (
                Answer::Refused(Refused::NotKept(NoVersions::Off)),
                0,
                r#"{"refused":{"not-kept":"off"}}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&answers).unwrap(), said);
            assert_eq!(answers.beside(), beside);
            assert_eq!(serde_json::from_str::<Answer>(said).unwrap(), answers);
        }
        // What a docd says that knows of no owners.
        let handed: Handed = serde_json::from_str(r#"{"path":"/a"}"#).unwrap();
        assert_eq!(handed.owner, None);
    }
}

#[cfg(test)]
mod page_tests {
    use super::Page;

    fn manual(name: &str, section: &str) -> Option<(&'static str, Vec<String>)> {
        Page::Manual { name: name.into(), section: section.into() }.shown_by()
    }

    #[test]
    fn a_page_s_words_are_no_option_no_path_and_no_more_than_a_name() {
        let long = "a".repeat(65);
        let wrong = ["", "--list", "-x", "../x", "a b", "a\n", "_a", "Sound", long.as_str()];
        let within = ["/", "/a", "a/", "a/-x", "a/..", "a//b", "a/b/c", "a/B", "--list/a"];
        for word in wrong.iter().chain(&within) {
            assert_eq!(Page::Settings((*word).into()).shown_by(), None, "{word:?}");
        }
        for name in ["", "-l", "--help", "../passwd", "/etc/passwd", "a b", "a;b", "$(x)", &long] {
            assert_eq!(manual(name, "8"), None, "{name:?}");
        }
        for section in ["", "-K", "8 x", "../8", long.as_str()] {
            assert_eq!(manual("ls", section), None, "{section:?}");
        }
        let help = |page: &str| Some(("help", vec![format!("--page={page}")]));
        assert_eq!(manual("backup", "8"), help("backup(8)"));
        assert_eq!(manual("backups", super::TOPIC), help("backups"));
        let shown = Page::Settings("date-and-time".into()).shown_by();
        assert_eq!(shown, Some(("settings", vec!["date-and-time".into()])));
        // A page in a page, as DukUI's `cx.open_settings` names one.
        let shown = Page::Settings("apps/documents".into()).shown_by();
        assert_eq!(shown, Some(("settings", vec!["apps/documents".into()])));
        // An installed app, and a page of its own settings.
        for (of, its) in [("org.example.water", ""), ("org.example.water@2", "/general")] {
            let shown = Page::Settings(format!("apps/installed/{of}{its}")).shown_by();
            let words = ["installed-apps", of, its.trim_start_matches('/')];
            let words = words.into_iter().filter(|word| !word.is_empty()).map(str::to_owned);
            assert_eq!(shown, Some(("settings", words.collect())));
        }
        let long = format!("a.{}", "b".repeat(128));
        for its in ["", "../x", "-x", "A.b", "a.b/", "a.b/../c", "a.b/c/d", "a.b/--c", &long] {
            let page = Page::Settings(format!("apps/installed/{its}"));
            assert_eq!(page.shown_by(), None, "{its:?}");
        }
        assert_eq!(Page::Tool("monitor".into()).shown_by(), Some(("monitor", vec![])));
        for name in ["", "terminal", "monitor/x", "Monitor", "--monitor"] {
            assert_eq!(Page::Tool(name.into()).shown_by(), None, "{name:?}");
        }
        let words = manual("File::Find", "3pm").map(|(_, words)| words.join(" "));
        assert_eq!(words.as_deref(), Some("--page=File::Find(3pm)"));
    }

    #[test]
    fn git_settings_are_asked_for_with_no_field_and_nothing_writes_them() {
        assert_eq!(serde_json::to_string(&super::Ask::GitSettings).unwrap(), "\"git-settings\"");
        for words in [r#"{"git-settings":{"name":"x"}}"#, r#""set-git-settings""#] {
            assert!(serde_json::from_str::<super::Ask>(words).is_err(), "{words}");
        }
    }

    #[test]
    fn git_settings_are_read_by_an_app_as_docd_writes_them() {
        let mut settings = crate::git_settings::Settings::default();
        settings.usual.name = Some("Ada".into());
        settings.rules.push(crate::git_settings::Rule::new("gitdir:~/Work/"));
        let answer = super::Answer::GitSettings(settings.clone());
        let line = serde_json::to_string(&crate::ask::Answer::App(answer)).unwrap();
        let read: super::Line<super::DocumentReply> = serde_json::from_str(&line).unwrap();
        assert_eq!(read, super::Line::App(super::DocumentReply::GitSettings(settings)));
    }
}
