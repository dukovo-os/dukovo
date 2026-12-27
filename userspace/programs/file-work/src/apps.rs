// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd(8) is asked about files in the hands of apps, and what it
//! answers (ADRs 1221, 1225, 1226 and 1227).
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
    /// The person chooses files, in a window attached to the one that asks.
    /// Answered with [`Answer::Handed`], without a row if they chose none.
    /// Closing the request closes the window.
    Choose(Choose),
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
    Open {
        /// The files.
        files: Vec<String>,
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
    /// [`Answer::Start`] or [`Answer::Chooser`] for each, until the request
    /// is closed, and [`Answer::Recents`] as after [`Manage::Recents`]. The
    /// last program that asked this is the desktop.
    Desktop,
    /// The chooser with this number, which the desktop started, is there:
    /// answered with [`Answer::Choosing`]. The person chose nothing if the
    /// request is closed before [`Manage::Chosen`].
    Choosing {
        /// Its number.
        chooser: u64,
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
}

impl Ask {
    /// How many descriptors come with the line.
    #[must_use]
    pub fn beside(&self) -> usize {
        match self {
            Ask::Offer(offer) => {
                offer.files.iter().filter(|file| matches!(file, Offered::Made(_))).count()
            }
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
/// app has no code for words about jobs, the Trash and the like.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Line<T> {
    /// As [`ask::Ask::App`](crate::ask::Ask::App) and
    /// [`ask::Answer::App`](crate::ask::Answer::App).
    App(T),
}

/// What [`Ask::Choose`], [`Ask::Offer`], [`Ask::Take`] and [`Ask::Again`]
/// are answered with: that part of [`Answer`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    /// As [`Answer::Refused`].
    Refused(Refused),
    /// As [`Answer::Handed`].
    Handed(Group<Handed>),
    /// As [`Answer::Ticket`].
    Ticket(String),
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
    /// The folder to begin in. A confined app names one that it was handed.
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
    /// A folder.
    Folder,
    /// Where to save something under a new name, and this is the name it
    /// has in the field.
    Save(String),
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
}

/// An app, and which of its launchers if it has several.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct With {
    /// Its ID.
    pub app: String,
    /// The ID of the launcher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher: Option<String>,
}

impl With {
    /// The app and the launcher in `BUNDLE/LAUNCHER`, as bundled(8) names
    /// one, or a program of the system's.
    #[must_use]
    pub fn of(launcher: &str) -> With {
        let (app, launcher) = launcher
            .split_once('/')
            .map_or((launcher, None), |(app, launcher)| (app, Some(launcher.to_owned())));
        With { app: app.to_owned(), launcher }
    }
}

/// What docd answers to either.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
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
    /// Start the chooser with this number.
    Chooser(u64),
    /// The list of recent files is another than before.
    Recents,
    /// What the person is to choose there. [`Answer::Ok`] follows when the
    /// program that asked no longer waits, and the chooser closes.
    Choosing(Box<Choosing>),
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
    /// The window has a chooser already.
    Busy,
    /// More than [`FILES_MAX`] files, or [`KINDS_MAX`] kinds.
    TooMany,
    /// There is no such app, or it opens no files.
    NoApp,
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
    /// Whether the program may change it.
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
    /// The files, as the app finds them.
    pub files: Vec<String>,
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
    use super::{Answer, Ask, Choose, Handed, How, Kind, Line, Manage, Offer, Offered};
    use super::{Refused, Reply};
    use crate::ask;
    use crate::said::{Group, Why};

    fn line(ask: ask::Ask) -> String {
        serde_json::to_string(&ask::Asked { id: 7, ask }).unwrap()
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
        let files = vec![Offered::At("/documents/3/a.txt".into()), Offered::Made("b.png".into())];
        assert_eq!(
            line(ask::Ask::App(Ask::Offer(Offer { files, change: false }))),
            r#"{"id":7,"ask":{"app":{"offer":{"files":[{"at":"/documents/3/a.txt"},{"made":"b.png"}]}}}}"#
        );
        assert_eq!(
            line(ask::Ask::Manage(Manage::Documents { process: 71, before: 0 })),
            r#"{"id":7,"ask":{"manage":{"documents":{"process":71}}}}"#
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
                path: "/documents/3/a.txt".into(),
                place: None,
                folder: false,
                change: false,
                copy: false,
                descriptor: true,
            }],
            more: true,
        };
        assert_eq!(read(Answer::Handed(files.clone())), Some(Reply::Handed(files)));
        assert_eq!(read(Answer::Ticket("t".into())), Some(Reply::Ticket("t".into())));
        let refused = Refused::Failed(Why::Missing);
        assert_eq!(read(Answer::Refused(refused.clone())), Some(Reply::Refused(refused)));
        assert_eq!(read(Answer::Recents), None);
    }
}
