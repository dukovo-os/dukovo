// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window asks before it goes on, and what it says when it cannot:
//! each a small window in front with one line in large letters, one below
//! it, and a button for each answer. Enter gives the first answer, which is
//! the one that loses nothing, and Escape takes none.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use dukui::clipboard::ClipboardData;
use dukui::format;
use dukui::prelude::*;
use file_kit::drives::Drive;
use file_kit::earlier::Copies;
use file_kit::kinds::Kind;
use file_kit::list::{Folder, Item};
use file_kit::names::{self, Name};
use file_kit::places::Where;
use file_kit::sharing;
use file_kit::work::words;
use file_work::apps::With;
use file_work::archive::Trouble;
use file_work::ask::{End, Row};
use file_work::drives::{Refused, User};
use file_work::plan::{Act, Item as Planned};
use file_work::said::{Left, Why};
use file_work::split;
use launchers::openers::Opener;

use crate::acts::TrashOn;
use crate::commands::About;
use crate::common::Common;
use crate::held::{Chosen, Held};
use crate::opening::First;
use crate::window::Atlas;
use file_kit::work::Asked;

/// What is asked or said.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /// Whether what is chosen is to go to the Trash, or for good.
    Chosen {
        /// Which.
        reply: Reply,
        /// What is.
        held: Held,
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
    OpenMany(Chosen),
    /// What a program is that was to be opened, and what can be done with
    /// it.
    Program(Box<First>),
    /// Whether that program is to run, though it came from elsewhere.
    RunMarked(Box<First>),
    /// It is a program of another system's, or a part of programs.
    RunsNowhere(Box<First>),
    /// Where a link in a file leads, and the app that follows it, if there
    /// is one.
    Link(Box<First>, Option<Opener>),
    /// A link leads to something that is not there.
    Broken {
        /// The link.
        held: Held,
        /// Its name.
        name: Name,
        /// Where it leads.
        to: String,
    },
    /// No app opens the file by itself.
    NothingOpens {
        /// Its path.
        path: String,
        /// Its name.
        name: Name,
        /// Its kind.
        kind: Kind,
        /// An app that can.
        app: Option<Opener>,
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
    /// Things in an archive would have gone outside the folder that it was
    /// unpacked into, and were left out.
    LeftOutside {
        /// The first one's name, as the archive has it.
        name: String,
        /// How many they are.
        count: usize,
        /// How many other things came out.
        done: u64,
        /// The paths of what was made.
        made: Vec<String>,
    },
    /// There is nothing from before of the folder, and whether there will be.
    NothingEarlier(Copies),
    /// A folder that programs look for is to get another name.
    RenamePlace {
        /// What that means.
        warning: Text,
        /// The folder, and what gets another name with it, each with the
        /// path that it is to have.
        items: Vec<Planned>,
    },
    /// Whether what was dropped on the Trash is to go there.
    Dropped(Vec<Planned>),
    /// Whether what could not go to the Trash is to be deleted for good.
    NoTrash(Vec<Planned>),
    /// Whether work is to be done with which the share of a folder ends.
    SharesEnd {
        /// The work.
        asked: Box<Asked>,
        /// What it is done with.
        items: Vec<Planned>,
        /// The shares.
        shares: SharesEnded,
    },
}

/// The shares on the network that end with some work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharesEnded {
    /// The name of the first of them.
    pub first: String,
    /// How many there are.
    pub count: usize,
    /// Whether one is served over NFS, where a computer that has it open can
    /// go on with it for a while.
    pub by_nfs: bool,
}

impl SharesEnded {
    /// Those of the file `shares` that end when `act` is done with `items`:
    /// of the folders that it renames, moves or throws away, and of the
    /// folders in them. None if none does.
    pub fn by(act: &Act, items: &[Planned], shares: &Path) -> Option<SharesEnded> {
        match act {
            Act::Rename | Act::Move | Act::Trash => {}
            Act::Pack(pack) if pack.throw => {}
            _ => return None,
        }
        let paths: Vec<&str> = items.iter().map(|item| item.path.as_str()).collect();
        let ended = sharing::ends_with(&paths, shares);
        let by_nfs = ended.iter().any(|share| !share.nfs.is_empty());
        Some(SharesEnded { first: ended.first()?.name.clone(), count: ended.len(), by_nfs })
    }
}

/// An answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Leaves everything as it is.
    No,
    /// To the Trash.
    Trash,
    /// What was unpacked, to the Trash.
    TrashMade,
    /// For good.
    Delete,
    /// Empties the Trash.
    Empty,
    /// Opens them all.
    OpenAll,
    /// Opens the text to be read.
    Read,
    /// Runs the program in a terminal, once it is asked about it again if
    /// it came from elsewhere.
    Run,
    /// Runs it, though it did.
    RunMarked,
    /// Copies the address of the link.
    CopyAddress,
    /// Opens the address of the link.
    Follow,
    /// Opens the file with the app of this name.
    With(String),
    /// Shows every app that may open it.
    OtherApp,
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
    /// Opens the settings that say what is copied, and how often.
    StorageSettings,
}

impl Reply {
    /// What its button says.
    fn words(&self, question: &Question) -> Text {
        match self {
            Reply::No => match question {
                Question::Chosen { reply: Reply::Delete, held, .. } => {
                    t!("atlas-reply-keep", count = held.rows.len())
                }
                Question::NoTrash(items) => t!("atlas-reply-keep", count = items.len()),
                Question::Empty { .. } => t!("atlas-reply-keep", count = 2),
                Question::Program(_)
                | Question::RunsNowhere(_)
                | Question::Link(_, None)
                | Question::NothingOpens { .. }
                | Question::LeftOutside { .. }
                | Question::NothingEarlier(_)
                | Question::Broken { .. } => t!("atlas-reply-close"),
                _ => t!("atlas-reply-cancel"),
            },
            Reply::Trash => t!("atlas-reply-trash"),
            Reply::TrashMade => t!("atlas-reply-trash-made"),
            Reply::Delete => t!("atlas-reply-delete"),
            Reply::Empty => t!("atlas-reply-empty"),
            Reply::OpenAll => t!("atlas-reply-open-all"),
            Reply::StorageSettings => t!("atlas-reply-storage-settings"),
            Reply::Read => t!("atlas-reply-read"),
            Reply::Run => match question {
                Question::Program(first) if first.asks_first() => t!("atlas-reply-run-asks"),
                _ => t!("atlas-reply-run"),
            },
            Reply::RunMarked => t!("atlas-reply-run-marked"),
            Reply::CopyAddress => t!("atlas-reply-copy-address"),
            Reply::Follow => t!("atlas-reply-follow"),
            Reply::With(app) => t!("atlas-reply-open-with", app = app.clone()),
            Reply::OtherApp => t!("atlas-reply-other-app"),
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
        matches!(self, Reply::Delete | Reply::Empty | Reply::EmptyAndEject)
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
    /// Whether Enter answers No: what the others do is no small thing, or
    /// nothing the person came for.
    leaves: bool,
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

    /// What to say of an archive with things in it that would have gone
    /// outside its folder, if `end` left out any.
    #[must_use]
    pub fn left_outside(end: &End) -> Option<Question> {
        let outside = |left: &&Left| left.why == Why::Archive(Trouble::Outside);
        let first = end.left.iter().find(outside)?;
        // The archive's own words for it come after the folder that was made
        // for it, or after the one around it if the archive has one folder.
        let beneath = |folder: &str| first.path.strip_prefix(folder)?.strip_prefix('/');
        let name = end
            .made
            .iter()
            .find_map(|made| beneath(made).or_else(|| beneath(file_work::split(made)?.0)));
        Some(Question::LeftOutside {
            name: name.unwrap_or(&first.path).to_owned(),
            count: end.left.iter().filter(outside).count(),
            done: end.ended.done,
            made: end.made.clone(),
        })
    }

    /// About `item`, a link in `place` that leads nowhere.
    #[must_use]
    pub fn broken(item: &Arc<Item>, place: Where) -> Question {
        let leads = item.facts.as_ref().and_then(|facts| facts.leads.as_ref());
        let to = leads.map_or_default(|leads| leads.to.clone());
        let held = Held { place, rows: vec![Arc::clone(item)] };
        Question::Broken { held, name: item.name.clone(), to }
    }

    fn said(&self, common: &Common) -> Said {
        let shown = |name: &str| names::shown(name).into_owned();
        let say = |icon, large, below, replies| Said { icon, large, below, replies, leaves: false };
        match self {
            Question::Chosen { reply: Reply::Trash, held, first, .. } => {
                let count = held.rows.len();
                let large = t!("atlas-ask-trash", count = count, name = shown(first));
                say("user-trash", large, None, vec![Reply::Trash])
            }
            Question::Dropped(items) => {
                let first =
                    items.first().and_then(|item| split(&item.path)).map_or("", |(_, name)| name);
                let large = t!("atlas-ask-trash", count = items.len(), name = shown(first));
                say("user-trash", large, None, vec![Reply::Trash])
            }
            Question::NoTrash(items) => {
                let first =
                    items.first().and_then(|item| split(&item.path)).map_or("", |(_, name)| name);
                let large = words::delete_question(items.len() as u64, &Name::from(first));
                let below = t!("atlas-ask-no-trash");
                say("dialog-warning", large, Some(below), vec![Reply::Delete])
            }
            Question::SharesEnd { shares: SharesEnded { first, count, by_nfs }, .. } => {
                let large = t!("atlas-ask-share-ends", count = *count, name = shown(first));
                let below = if *by_nfs {
                    t!("atlas-ask-share-ends-why-nfs", count = *count)
                } else {
                    t!("atlas-ask-share-ends-why", count = *count)
                };
                say("folder-publicshare", large, Some(below), vec![Reply::Continue])
            }
            Question::Chosen { held, first, has_trash, .. } => {
                let count = held.rows.len() as u64;
                let large = words::delete_question(count, first);
                let below = if *has_trash {
                    words::delete_question_more(count, first)
                } else {
                    t!("atlas-ask-no-trash")
                };
                say("dialog-warning", large, Some(below), vec![Reply::Delete])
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
            Question::OpenMany(chosen) => {
                let large = t!("atlas-ask-open-many", count = chosen.len());
                say("folder-open", large, None, vec![Reply::OpenAll])
            }
            Question::Program(first) => {
                let large = t!("atlas-ask-program", name = shown(&first.name));
                let below = t!("atlas-ask-program-may", says = first.says(common));
                let read = first.reads().then_some(Reply::Read);
                let replies = read.into_iter().chain([Reply::Run]).collect();
                Said { leaves: true, ..say(first.kind.icon(), large, Some(below), replies) }
            }
            Question::RunMarked(first) => {
                let large = t!("atlas-ask-run-marked", name = shown(&first.name));
                let below = t!("atlas-ask-run-marked-may");
                let replies = vec![Reply::RunMarked];
                Said { leaves: true, ..say("dialog-warning", large, Some(below), replies) }
            }
            Question::RunsNowhere(first) => {
                let name = shown(&first.name);
                let says = first.says(common);
                let (large, below) = if first.is_library() {
                    (t!("atlas-is-part", name = name), t!("atlas-is-part-of", says = says))
                } else {
                    (t!("atlas-runs-nowhere", name = name), t!("atlas-runs-elsewhere", says = says))
                };
                let read = first.reads().then_some(Reply::Read);
                let replies = read.into_iter().chain([Reply::Properties]).collect();
                Said { leaves: true, ..say(first.kind.icon(), large, Some(below), replies) }
            }
            Question::Link(first, app) => {
                let large = t!("atlas-ask-link", name = shown(&first.name));
                let to = first.link.as_deref().map_or_default(shown);
                let below = match app {
                    Some(app) => t!("atlas-ask-link-to", to = to, app = &*app.name),
                    None => t!("atlas-ask-link-nowhere", to = to),
                };
                let follow = app.is_some().then_some(Reply::Follow);
                let replies = [Reply::CopyAddress].into_iter().chain(follow).collect();
                Said { leaves: app.is_none(), ..say("insert-link", large, Some(below), replies) }
            }
            Question::Broken { name, to, .. } => {
                let large = t!("atlas-link-broken", name = shown(name));
                let below = t!("atlas-link-broken-to", to = shown(to));
                let replies = vec![Reply::PointElsewhere, Reply::Trash];
                say("insert-link", large, Some(below), replies)
            }
            Question::NothingOpens { name, kind, app, .. } => {
                let large = t!("atlas-nothing-opens", name = shown(name));
                let below = match app {
                    Some(app) => {
                        t!("atlas-nothing-opens-but", kind = kind.words(), app = &*app.name)
                    }
                    None => t!("atlas-nothing-opens-kind", kind = kind.words()),
                };
                let with = app.as_ref().map(|app| Reply::With(app.name.clone()));
                let leaves = with.is_none();
                let replies = with.into_iter().chain([Reply::OtherApp]).collect();
                Said { leaves, ..say(kind.icon(), large, Some(below), replies) }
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
            Question::LeftOutside { name, count, done, made } => {
                let large = t!("atlas-left-outside", count = *count);
                let below = t!("atlas-left-outside-why", name = shown(name), more = count - 1);
                let below = match &made[..] {
                    [made] => {
                        let folder = common.places().words(made);
                        t!("atlas-left-outside-rest", why = below, count = *done, folder = folder)
                    }
                    _ => below,
                };
                let replies = if made.is_empty() { vec![] } else { vec![Reply::TrashMade] };
                Said { leaves: true, ..say("dialog-warning", large, Some(below), replies) }
            }
            Question::NothingEarlier(copies) => {
                let replies = copies.may_be_set().then_some(Reply::StorageSettings);
                let replies = replies.into_iter().collect();
                Said { leaves: true, ..say("clock", copies.words(false), None, replies) }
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

    /// The window that asks it. Each button sends what `command` makes of its
    /// answer.
    #[must_use]
    pub fn dialog<C: Commands>(&self, common: &Common, command: impl Fn(Reply) -> C) -> Dialog<C> {
        let Said { icon, large, below, replies, leaves } = self.said(common);
        let dialog = task_dialog(large).icon(icon);
        let dialog = match below {
            Some(below) => dialog.content(below),
            None => dialog,
        };
        let dialog = replies.into_iter().fold(dialog, |all, reply| {
            let (words, is_for_good) = (reply.words(self), reply.is_for_good());
            let all = all.answer(words, command(reply));
            if is_for_good { all.destructive() } else { all }
        });
        let dialog = dialog.on_cancel(command(Reply::No)).cancel_words(Reply::No.words(self));
        if leaves { dialog.cancel_by_default() } else { dialog }
    }
}

/// The icon of the drive called `name`.
fn drive_icon(name: &str, common: &Common) -> &'static str {
    common.drives().get(name).map_or("drive-removable-media-usb", Drive::icon)
}

impl Atlas {
    /// Asks `question`, or has it wait for the one that is open: the person
    /// answers what they read, whatever comes meanwhile.
    pub(crate) fn asks(&mut self, question: Question) {
        if self.question.is_none() {
            self.question = Some(question);
        } else if !self.question.iter().chain(&self.questions).any(|open| *open == question) {
            self.questions.push_back(question);
        }
    }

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
            (Reply::Trash, Question::Chosen { held, .. } | Question::Broken { held, .. }) => {
                self.on_rows(&Act::Trash, &held, cx);
            }
            (Reply::Trash, Question::Dropped(items)) => self.ask(&Act::Trash, items, cx),
            (Reply::Delete, Question::NoTrash(items)) => self.ask(&Act::Delete, items, cx),
            (Reply::Continue, Question::SharesEnd { asked, items, .. }) => {
                self.start_work(*asked, items, cx);
            }
            (Reply::TrashMade, Question::LeftOutside { made, .. }) => {
                self.ask(&Act::Trash, made.into_iter().map(Planned::new).collect(), cx);
            }
            (Reply::Delete, Question::Chosen { held, .. }) => {
                self.on_rows(&Act::Delete, &held, cx);
            }
            (Reply::Empty, Question::Empty { drive, .. }) => self.empty_now(drive, cx),
            (Reply::OpenAll, Question::OpenMany(chosen)) => {
                if self.take_up(&chosen, cx) {
                    self.open_chosen(cx);
                }
            }
            (Reply::StorageSettings, _) => self.storage_settings(),
            (Reply::Read, Question::Program(first) | Question::RunsNowhere(first)) => {
                self.read_text(first.path, cx);
            }
            (Reply::Run, Question::Program(first)) if first.asks_first() => {
                self.question = Some(Question::RunMarked(first));
            }
            (Reply::Run, Question::Program(first))
            | (Reply::RunMarked, Question::RunMarked(first)) => self.run_in_terminal(&first.path),
            (Reply::CopyAddress, Question::Link(first, _)) => {
                if let Some(link) = first.link {
                    cx.copy(ClipboardData::text(link));
                    cx.show_note(t!("atlas-address-copied"));
                }
            }
            (Reply::Follow, Question::Link(first, Some(app))) => {
                if let Some(link) = first.link {
                    self.follow_link(link, app);
                }
            }
            (Reply::With(_), Question::NothingOpens { path, app: Some(app), .. }) => {
                self.hand_over(vec![path], Some(With::of(&app.launcher)), cx);
            }
            (Reply::OtherApp, Question::NothingOpens { path, name, kind, .. }) => {
                self.ask_open_with(vec![(path, name, kind)], cx);
            }
            (Reply::PointElsewhere, Question::Broken { held, .. }) => {
                self.ask_where_link_leads(&held, cx);
            }
            (Reply::RemoveFavorite, Question::FavoriteGone { path, .. }) => {
                self.remove_favorite(path, cx);
            }
            (Reply::Rename, Question::RenamePlace { items, .. }) => {
                self.ask(&Act::Rename, items, cx);
            }
            (Reply::Properties, Question::RunsNowhere(first)) => {
                self.properties(&About::Place(Where::Folder(first.path)), cx);
            }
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
        if self.question.is_none() {
            self.question = self.questions.pop_front();
        }
    }
}
