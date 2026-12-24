// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window asks before it goes on, and what it says when it cannot:
//! each a small window in front with one line in large letters, one below
//! it, and a button for each answer. Enter gives the first answer, which is
//! the one that loses nothing, and Escape takes none.

use std::collections::BTreeSet;
use std::path::Path;

use dukui::format;
use dukui::prelude::*;
use file_kit::drives::Drive;
use file_kit::kinds::Kind;
use file_kit::list::{Folder, Item};
use file_kit::names::{self, Name};
use file_kit::work::words;
use file_work::ask::{End, Row};
use file_work::drives::{Refused, User};
use file_work::said::Why;
use file_work::split;

use crate::acts::TrashOn;
use crate::commands::About;
use crate::common::Common;
use crate::window::Atlas;
use crate::working::Asked;

/// What is asked or said.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /// Whether what is chosen is to go to the Trash, or for good.
    Chosen {
        /// Which.
        reply: Reply,
        /// How many are chosen.
        count: u64,
        /// The first one's name.
        first: Name,
        /// Whether there is a Trash for them, so that who chose to delete
        /// them knows that they go for good.
        has_trash: bool,
    },
    /// Whether all in the Trash goes for good, or all there from the drive
    /// attached here.
    Empty {
        /// The drive's path.
        drive: Option<String>,
        /// What there is, if that is known.
        there: Option<InTrash>,
    },
    /// Whether so many files and folders are to open.
    OpenMany {
        /// How many.
        count: usize,
    },
    /// What a program is that was to be opened, and what can be done with
    /// it.
    Program {
        /// Its path.
        path: String,
        /// Its name.
        name: Name,
        /// Its kind.
        kind: Kind,
        /// Whether it is a script, which can be read.
        reads: bool,
    },
    /// A link leads to something that is not there.
    Broken {
        /// The link's path.
        path: String,
        /// Its name.
        name: Name,
        /// Where it leads.
        to: String,
    },
    /// Nothing here opens the file.
    NothingOpens {
        /// Its name.
        name: Name,
        /// Its kind.
        kind: Kind,
    },
    /// The folder of a favorite is not there any more.
    FavoriteGone {
        /// Its path.
        path: String,
        /// Its words.
        words: Text,
    },
    /// These programs have something open on a drive that is to be ejected.
    DriveInUse {
        /// The drive's name.
        drive: String,
        /// The programs.
        users: Vec<User>,
        /// The number of one that has a window to show, once it is known.
        seen: Option<u32>,
    },
    /// Work goes on, on a drive that is to be ejected.
    DriveWorks {
        /// The drive's name.
        drive: String,
        /// The work.
        row: Box<Row>,
    },
    /// The Trash of a drive that is to be ejected holds something.
    DriveTrash(TrashOn),
    /// The person may not do something that an administrator may.
    Administrator {
        /// The folder that is closed to them, if it is that.
        folder: Option<String>,
        /// How far the work came without one, if some of it is done.
        done: Option<Box<End>>,
        /// The work.
        asked: Box<Asked>,
    },
    /// A folder that programs look for is to get another name.
    RenamePlace {
        /// What that means.
        warning: Text,
        /// The row.
        key: Name,
    },
}

/// An answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Leaves everything as it is.
    No,
    /// To the Trash.
    Trash,
    /// For good.
    Delete,
    /// Empties the Trash.
    Empty,
    /// Opens them all.
    OpenAll,
    /// Opens the script in the editor.
    Read,
    /// Runs the program in a terminal.
    Run,
    /// Has the link lead elsewhere.
    PointElsewhere,
    /// Takes the favorite out.
    RemoveFavorite,
    /// Gives the folder another name all the same.
    Rename,
    /// Has an administrator asked.
    Continue,
    /// Shows what is known of the file.
    Properties,
    /// Brings the program with this number and name to the front.
    ShowProgram(u32, String),
    /// Ejects the drive, now that nothing else has it.
    Eject,
    /// Ejects it once the work on it is done.
    EjectWhenDone,
    /// Stops that work, and ejects it then.
    StopAndEject,
    /// Empties its Trash, and ejects it then.
    EmptyAndEject,
}

impl Reply {
    /// What its button says.
    fn words(&self, question: &Question) -> Text {
        match self {
            Reply::No => match question {
                Question::Chosen { reply: Reply::Delete, count, .. } => {
                    t!("atlas-reply-keep", count = *count)
                }
                Question::Empty { .. } => t!("atlas-reply-keep", count = 2),
                Question::Program { .. }
                | Question::NothingOpens { .. }
                | Question::Broken { .. } => t!("atlas-reply-close"),
                _ => t!("atlas-reply-cancel"),
            },
            Reply::Trash => t!("atlas-reply-trash"),
            Reply::Delete => t!("atlas-reply-delete"),
            Reply::Empty => t!("atlas-reply-empty"),
            Reply::OpenAll => t!("atlas-reply-open-all"),
            Reply::Read => t!("atlas-reply-read"),
            Reply::Run => t!("atlas-reply-run"),
            Reply::PointElsewhere => t!("atlas-reply-point-elsewhere"),
            Reply::RemoveFavorite => t!("atlas-reply-remove-favorite"),
            Reply::Rename => t!("atlas-reply-rename"),
            Reply::Continue => t!("atlas-reply-continue"),
            Reply::Properties => t!("atlas-reply-properties"),
            Reply::ShowProgram(_, name) => t!("atlas-reply-show", program = name.clone()),
            Reply::Eject => match question {
                Question::DriveInUse { .. } => t!("atlas-reply-try-again"),
                _ => t!("atlas-reply-eject"),
            },
            Reply::EjectWhenDone => t!("atlas-reply-eject-when-done"),
            Reply::StopAndEject => t!("atlas-reply-stop-and-eject"),
            Reply::EmptyAndEject => t!("atlas-reply-empty-and-eject"),
        }
    }

    /// Whether something is lost with it.
    #[must_use]
    pub fn is_for_good(&self) -> bool {
        matches!(self, Reply::Delete | Reply::Empty)
    }
}

/// What a question says.
struct Said {
    /// Its picture.
    icon: &'static str,
    /// The line in large letters.
    large: Text,
    /// The one below it.
    below: Option<Text>,
    /// The answers but No, in the order of their buttons.
    replies: Vec<Reply>,
}

/// What is in the Trash when it is asked whether to empty it.
#[derive(Clone, Debug, PartialEq)]
pub struct InTrash {
    /// How many things.
    count: usize,
    /// How large they are together, if each was counted.
    size: Option<u64>,
    /// Where the drives are attached, but for the main disk, that hold some
    /// of them.
    drives: Vec<String>,
}

impl InTrash {
    /// What `rows`, those of the Trash, are.
    #[must_use]
    pub fn of(rows: &Folder) -> InTrash {
        let all = rows.count();
        let drive = |key: &Name| rows.get(key)?.trashed.as_ref()?.drive.clone();
        let drives: BTreeSet<String> = rows.keys().iter().filter_map(drive).collect();
        InTrash {
            count: all.folders + all.files,
            size: all.whole.then_some(all.bytes),
            drives: drives.into_iter().filter(|drive| drive != "/").collect(),
        }
    }

    fn words(&self, common: &Common) -> Text {
        let mut what = t!("atlas-line", count = self.count);
        if let Some(bytes) = self.size {
            let size = names::size(bytes, common.units());
            what = t!("atlas-ask-empty-size", items = what, size = size);
        }
        if self.drives.is_empty() {
            return t!("atlas-ask-empty-all", what = what);
        }
        let drives = self.drives.iter().filter_map(|drive| split(drive));
        let drives = drives.map(|(_, name)| names::shown(name));
        t!("atlas-ask-empty-drives", what = what, drives = format::list(drives))
    }
}

impl Question {
    /// The program with the number `process`, which is in the way, has a
    /// window: the person can be shown it.
    pub fn can_show(&mut self, process: u32) {
        if let Question::DriveInUse { seen, .. } = self {
            seen.get_or_insert(process);
        }
    }

    /// About the program `item`, which is at `path`.
    #[must_use]
    pub fn program(item: &Item, path: String) -> Question {
        let reads = item.kind.class() == file_kit::kinds::Class::Text;
        Question::Program { path, name: item.name.clone(), kind: item.kind, reads }
    }

    /// Whether an administrator is to be asked for what `asked` left out, as
    /// `end` says. It looks at the disk.
    #[must_use]
    pub fn administrator(asked: Asked, end: &End) -> Question {
        let denied = end.left.iter().find(|left| left.why == Why::Denied);
        let paths = denied.into_iter().flat_map(|left| left.to.iter().chain([&left.path]));
        let mut folders = paths.filter_map(|path| split(path).map(|(above, _)| above));
        let folder = folders.find(|folder| !sysapi::fs::may_access(Path::new(folder), libc::W_OK));
        Question::Administrator {
            folder: folder.map(str::to_owned),
            done: (end.ended.done > 0).then(|| Box::new(end.clone())),
            asked: Box::new(asked),
        }
    }

    /// About the link `item`, which is at `path` and leads nowhere.
    #[must_use]
    pub fn broken(item: &Item, path: String) -> Question {
        let leads = item.facts.as_ref().and_then(|facts| facts.leads.as_ref());
        let to = leads.map_or_default(|leads| leads.to.clone());
        Question::Broken { path, name: item.name.clone(), to }
    }

    fn said(&self, common: &Common) -> Said {
        let shown = |name: &str| names::shown(name).into_owned();
        let say = |icon, large, below, replies| Said { icon, large, below, replies };
        match self {
            Question::Chosen { reply: Reply::Trash, count, first, .. } => {
                let large = t!("atlas-ask-trash", count = *count, name = shown(first));
                say("user-trash", large, None, vec![Reply::Trash])
            }
            Question::Chosen { count, first, has_trash, .. } => {
                let large = words::delete_question(*count, first);
                let below =
                    if *has_trash { t!("atlas-ask-no-undo") } else { t!("atlas-ask-no-trash") };
                say("edit-delete", large, Some(below), vec![Reply::Delete])
            }
            Question::Empty { drive, there } => {
                let large = match drive {
                    Some(drive) => {
                        t!("atlas-ask-empty-drive", drive = common.places().words(drive))
                    }
                    None => t!("atlas-ask-empty"),
                };
                let below = there.as_ref().map(|there| there.words(common));
                let below = below.unwrap_or_else(|| t!("atlas-ask-no-undo"));
                say("user-trash", large, Some(below), vec![Reply::Empty])
            }
            Question::OpenMany { count } => {
                let large = t!("atlas-ask-open-many", count = *count);
                say("folder-open", large, None, vec![Reply::OpenAll])
            }
            Question::Program { name, kind, reads, .. } => {
                let large = t!("atlas-ask-program", name = shown(name), kind = kind.words());
                let read = reads.then_some(Reply::Read);
                say(kind.icon(), large, None, read.into_iter().chain([Reply::Run]).collect())
            }
            Question::Broken { name, to, .. } => {
                let large = t!("atlas-link-broken", name = shown(name));
                let below = t!("atlas-link-broken-to", to = shown(to));
                let replies = vec![Reply::PointElsewhere, Reply::Trash];
                say("emblem-symbolic-link", large, Some(below), replies)
            }
            Question::NothingOpens { name, kind } => {
                let large = t!("atlas-nothing-opens", name = shown(name));
                let below = t!("atlas-nothing-opens-kind", kind = kind.words());
                say(kind.icon(), large, Some(below), vec![Reply::Properties])
            }
            Question::FavoriteGone { words, .. } => {
                let large = t!("atlas-favorite-gone", name = words.clone());
                let below = Some(t!("atlas-favorite-gone-ask"));
                say("folder", large, below, vec![Reply::RemoveFavorite])
            }
            Question::Administrator { folder, done, asked } => {
                let places = common.places();
                let large = match folder {
                    Some(folder) => {
                        t!("atlas-needs-administrator-in", folder = places.words(folder))
                    }
                    None => t!("atlas-needs-administrator"),
                };
                let below = match done {
                    Some(end) => words::ended(&asked.doing, end, places),
                    None => t!("atlas-needs-administrator-ask"),
                };
                say("shield", large, Some(below), vec![Reply::Continue])
            }
            Question::RenamePlace { warning, .. } => {
                let large = t!("atlas-ask-rename-place");
                say("folder", large, Some(warning.clone()), vec![Reply::Rename])
            }
            Question::DriveInUse { drive, users, seen } => {
                let refused = Refused::InUse(users.clone());
                let large = file_kit::drives::refused(&refused, Text::data(drive));
                let shows = users.iter().find(|user| Some(user.process) == *seen);
                let shows = shows.map(|user| Reply::ShowProgram(user.process, shown(&user.name)));
                let replies = shows.into_iter().chain([Reply::Eject]).collect();
                say(drive_icon(drive, common), large, Some(t!("atlas-drive-in-use-ask")), replies)
            }
            Question::DriveWorks { drive, row } => {
                let large = t!("atlas-drive-works", what = words::doing(row, common.places()));
                let below = t!("atlas-drive-works-ask", left = words::state(row, common.places()));
                let replies = vec![Reply::EjectWhenDone, Reply::StopAndEject];
                say(drive_icon(drive, common), large, Some(below), replies)
            }
            Question::DriveTrash(TrashOn { drive, bytes }) => {
                let size = bytes.map(|bytes| names::size(bytes, common.units()));
                let large = match size {
                    Some(size) => t!("atlas-drive-trash", drive = drive.clone(), size = size),
                    None => t!("atlas-drive-trash-files", drive = drive.clone()),
                };
                let below = Some(t!("atlas-drive-trash-ask"));
                say("user-trash", large, below, vec![Reply::Eject, Reply::EmptyAndEject])
            }
        }
    }

    /// The window that asks it. Each button sends what `command` makes of
    /// its answer and the words on it.
    #[must_use]
    pub fn dialog<C: Commands>(
        &self,
        common: &Common,
        command: impl Fn(Reply, Text) -> C,
    ) -> Dialog<C> {
        let Said { icon, large, below, replies } = self.said(common);
        let command = |reply: Reply| {
            let words = reply.words(self);
            command(reply, words)
        };
        let dialog = task_dialog(large).icon(icon);
        let dialog = match below {
            Some(below) => dialog.content(below),
            None => dialog,
        };
        let dialog = replies.into_iter().fold(dialog, |all, reply| all.button(command(reply)));
        dialog.on_cancel(command(Reply::No)).cancel_words(Reply::No.words(self))
    }
}

/// The icon of the drive called `name`.
fn drive_icon(name: &str, common: &Common) -> &'static str {
    common.drives().get(name).map_or("drive-removable-media-usb", Drive::icon)
}

impl Atlas {
    /// The question was answered.
    pub(crate) fn replied(&mut self, reply: &Reply, cx: &mut Cx<Atlas>) {
        let Some(question) = self.question.take() else { return };
        match (reply, question) {
            (Reply::No, Question::Administrator { asked, .. }) => {
                if let Some(job) = asked.job {
                    self.seen_work(job, cx);
                }
            }
            (Reply::No, _) => {}
            (Reply::Continue, Question::Administrator { asked, .. }) => {
                self.ask_as_administrator(*asked, cx);
            }
            (Reply::Trash, _) => self.trash_now(cx),
            (Reply::Delete, _) => self.delete_now(cx),
            (Reply::Empty, Question::Empty { drive, .. }) => self.empty_now(drive, cx),
            (Reply::OpenAll, _) => self.open_chosen(cx),
            (Reply::Read, Question::Program { path, .. }) => self.read_in_terminal(&path),
            (Reply::Run, Question::Program { path, .. }) => self.run_in_terminal(&path),
            (Reply::PointElsewhere, _) => self.ask_where_link_leads(cx),
            (Reply::RemoveFavorite, Question::FavoriteGone { path, .. }) => {
                self.remove_favorite(path, cx);
            }
            (Reply::Rename, Question::RenamePlace { key, .. }) => {
                cx.edit_row(self.used().list(), key);
            }
            (Reply::Properties, _) => self.properties(&About::Chosen, cx),
            (Reply::ShowProgram(process, _), _) => cx.show_window_of(u64::from(*process)),
            (
                Reply::Eject,
                Question::DriveInUse { drive, .. } | Question::DriveTrash(TrashOn { drive, .. }),
            ) => self.eject_now(drive, cx),
            (Reply::EjectWhenDone, Question::DriveWorks { drive, .. }) => {
                self.eject_after_work(drive, false, cx);
            }
            (Reply::StopAndEject, Question::DriveWorks { drive, .. }) => {
                self.eject_after_work(drive, true, cx);
            }
            (Reply::EmptyAndEject, Question::DriveTrash(TrashOn { drive, .. })) => {
                self.empty_and_eject(drive, cx);
            }
            // An answer to another question than the one that is open.
            (_, question) => self.question = Some(question),
        }
    }
}
