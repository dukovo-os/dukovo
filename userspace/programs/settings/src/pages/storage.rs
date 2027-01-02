// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Storage: each drive with its room, what Atlas keeps on them, when the
//! Trash is emptied by itself, and how long earlier versions are kept.
//!
//! The drives are volumed(8)'s and an eject is authd(8)'s, both through
//! `file_kit::drives`; the Trash and the small pictures are docd(8)'s,
//! through `file_kit::list` and `file_kit::work`, and the index of the files
//! is findd(8)'s. The page asks and shows, and none of it is a setting but
//! the days of files.json(5). A drive that is missing here is missing in
//! Atlas too, and `log volumed` says why; a Trash that cannot be read says so
//! in its row.
//!
//! [`shown`] draws the cards and the rows, [`kept`] sums the Trash up, and
//! [`copies`] is the line on earlier versions, which snap(1) keeps.

mod copies;
mod kept;
mod shown;

use std::collections::HashSet;
use std::path::Path;

use dukui::Attributes;
use dukui::format;
use dukui::prelude::*;
use file_kit::Language;
use file_kit::drives::{self, Drive, Drives};
use file_kit::index::{self, Status};
use file_kit::list::{self, Folder, Only, Setup};
use file_kit::order::Order;
use file_kit::places::{self, Places};
use file_kit::work::{Docd, Failure, Jobs, JobsNews, Step, words};
use file_work::ask::{Doing, Row as Job, Saying};
use file_work::drives::{Ask, Refused};
use file_work::plan::Act;
use file_work::said::{Ended, How};

use super::search::again;
use super::{Group, Page};
use crate::ai::{Ai, Can};
use crate::key::Key::Files;
use crate::rows::{self, Row, choice, heading, link, own};
use crate::start::Shows;
use crate::store::Store;
use kept::Kept;

/// How many copies of files can be kept from each day and each week, as
/// snap(1) takes it.
const COPIES: Can = Can::Whole(0..=366, rows::Shows::Number);

pub(super) const PAGE: Page = Page {
    id: "storage",
    group: Group::System,
    title: || t!("storage"),
    words: || t!("storage-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    let days = |count: u32| t!("trash-days-some", days = count);
    let by_hand = |word: &str| match word.parse::<u32>() {
        Ok(days) => t!("trash-days-some", days = days),
        Err(_) => Text::data(word),
    };
    vec![
        own("storage", [], Storage::new)
            .words(t!("uses-space"))
            .words(t!("storage-keeps"))
            .words(t!("trash-empty-now"))
            .words(t!("keeps-words"))
            .ai(Ai::Read),
        heading(places::trash()),
        choice(
            Files("trash.days"),
            t!("trash-days"),
            [("7", days(7)), ("30", days(30)), ("90", days(90)), ("never", t!("never"))],
        )
        .by_hand(by_hand)
        .words(t!("trash-days-words"))
        .ai(Ai::Change),
        heading(t!("earlier")),
        own("copies", [], |store| copies::Copies::new(&store))
            .words(t!("earlier"))
            .words(t!("earlier-words"))
            .ai(Ai::Read)
            .for_everyone("copies.daily", t!("whole-copies-daily"), COPIES, None)
            .for_everyone("copies.weekly", t!("whole-copies-weekly"), COPIES, None),
        link(None, t!("storage-versions"), "documents"),
    ]
}

/// What is told and done here.
#[derive(Clone, Debug, PartialEq)]
enum StorageCommand {
    /// The drives or their room changed.
    Drives(drives::News),
    /// The system changed, or the person came back to Settings.
    System(SystemEvent),
    /// Something more is known of the Trash.
    Trash(list::News),
    /// The work of docd changed.
    Jobs(JobsNews),
    /// Atlas shows what uses the space of the drive at this path.
    UsesSpace(String),
    /// It started, or why not.
    Opened(Result<(), String>),
    /// The drive with this name is to be taken out.
    Eject(String),
    /// It is, though its Trash still takes room on it.
    EjectSo(String),
    /// Its Trash is emptied first.
    EmptyAndEject(String),
    /// It can be taken out, or why not.
    Ejected(String, Result<(), Refused>),
    /// docd is asked once more what is in the Trash.
    Again,
    /// The Trash is to be emptied: asks.
    Empty,
    /// The person said so.
    EmptySo,
    /// docd told something of an emptying, after which the drive with this
    /// name is ejected, if it was asked for with one.
    Emptied(Option<String>, Step),
    /// The emptying is this job, and is to end.
    Stop(u64),
    /// docd took that, or why not.
    Stopped(Result<(), Failure>),
    /// The small pictures that are kept take so many bytes, or why docd does
    /// not say it.
    Pictures(Result<u64, Failure>),
    /// They are all to go.
    ClearPictures,
    /// How the index of the files is, or none when nobody says it.
    Index(Option<Status>),
    /// It is to be built again.
    ClearIndex,
    /// It will be, or why not.
    IndexNoted(Result<(), String>),
    /// The person left a question without an answer.
    Leave,
    /// The person read what went wrong.
    Dismiss,
}

impl Commands for StorageCommand {
    fn id(&self) -> &'static str {
        match self {
            StorageCommand::Drives(_) => "storage.drives",
            StorageCommand::System(_) => "storage.system",
            StorageCommand::Trash(_) => "storage.trash",
            StorageCommand::Jobs(_) => "storage.jobs",
            StorageCommand::UsesSpace(_) => "storage.uses-space",
            StorageCommand::Opened(_) => "storage.opened",
            StorageCommand::Eject(_) => "storage.eject",
            StorageCommand::EjectSo(_) => "storage.eject-so",
            StorageCommand::EmptyAndEject(_) => "storage.empty-and-eject",
            StorageCommand::Ejected(..) => "storage.ejected",
            StorageCommand::Again => "storage.again",
            StorageCommand::Empty => "storage.empty",
            StorageCommand::EmptySo => "storage.empty-so",
            StorageCommand::Emptied(..) => "storage.emptied",
            StorageCommand::Stop(_) => "storage.stop",
            StorageCommand::Stopped(_) => "storage.stopped",
            StorageCommand::Pictures(_) => "storage.pictures",
            StorageCommand::ClearPictures => "storage.clear-pictures",
            StorageCommand::Index(_) => "storage.index",
            StorageCommand::ClearIndex => "storage.clear-index",
            StorageCommand::IndexNoted(_) => "storage.index-noted",
            StorageCommand::Leave => "storage.leave",
            StorageCommand::Dismiss => "storage.dismiss",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            StorageCommand::Drives(_)
            | StorageCommand::System(_)
            | StorageCommand::Trash(_)
            | StorageCommand::Jobs(_)
            | StorageCommand::Opened(_)
            | StorageCommand::Ejected(..)
            | StorageCommand::Emptied(..)
            | StorageCommand::Stopped(_)
            | StorageCommand::Pictures(_)
            | StorageCommand::Index(_)
            | StorageCommand::IndexNoted(_) => Attributes::new().internal(),
            StorageCommand::EmptySo | StorageCommand::EmptyAndEject(_) => {
                Attributes::new().destructive()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            StorageCommand::UsesSpace(_) => Some(t!("uses-space")),
            StorageCommand::Eject(name) => {
                Some(t!("eject-drive", drive = format::file_name(name).into_owned()))
            }
            StorageCommand::EjectSo(_) => Some(t!("eject-so")),
            StorageCommand::EmptyAndEject(_) => Some(t!("empty-and-eject")),
            StorageCommand::Again => Some(t!("trash-again")),
            StorageCommand::Empty => Some(t!("trash-empty")),
            StorageCommand::EmptySo => Some(t!("trash-empty-now")),
            StorageCommand::Stop(_) => Some(t!("trash-stop")),
            StorageCommand::ClearPictures | StorageCommand::ClearIndex => Some(t!("keeps-clear")),
            StorageCommand::Dismiss => Some(t!("dismiss")),
            _ => None,
        }
    }
}

/// What the person is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Question {
    /// Whether all of the Trash is deleted for good.
    Empty,
    /// Whether the Trash of the drive with this name is emptied before the
    /// drive is ejected.
    TrashOn(String),
}

/// The drives and the Trash.
struct Storage {
    store: Shared<Store>,
    drives: Drives,
    docd: Docd,
    trash: Folder,
    kept: Kept,
    jobs: Jobs,
    /// How many emptyings were asked for here and have not ended: each drive
    /// has one of its own.
    emptying: usize,
    /// The names of the drives that are being ejected.
    leaving: HashSet<String>,
    question: Option<Question>,
    /// How many bytes the small pictures take, once docd said it.
    pictures: Option<u64>,
    /// What findd said last of its index.
    index: Option<Status>,
    /// What went wrong last, until the person has read it.
    trouble: Option<Text>,
}

/// Whether `job` works with something on `drive`.
fn works_on(job: &Job, drive: &Drive) -> bool {
    let is_there = |path: &Option<String>| match (path, drive.path()) {
        (Some(path), Some(place)) => file_work::is_in(path, place),
        _ => false,
    };
    is_there(&job.doing.from) || is_there(&job.doing.to)
}

/// Whether an emptying that ended so left nothing.
fn is_whole(ended: &Ended) -> bool {
    ended.how == How::Done && ended.left == 0
}

impl Storage {
    fn new(store: Shared<Store>) -> Storage {
        let state = store.get();
        let computer = state.computer();
        let drives = Drives::from_source(computer.drives.clone());
        let docd = Docd::new(&computer.docd);
        drop(state);
        let setup = Setup {
            order: Order::default(),
            hidden: true,
            only: Only::All,
            sizes: true,
            language: Language::of_person(),
            now: dukui::system::now(),
        };
        Storage {
            store,
            drives,
            trash: Folder::trash(docd.clone(), setup),
            docd,
            kept: Kept::default(),
            jobs: Jobs::default(),
            emptying: 0,
            leaving: HashSet::new(),
            question: None,
            pictures: None,
            index: None,
            trouble: None,
        }
    }

    fn places(&self) -> Places {
        Places::new(self.store.get().home().to_string_lossy())
    }

    /// The job that empties the Trash, whoever asked for it; none for one
    /// that has only begun.
    fn empties(&self) -> Option<&Job> {
        self.jobs.under_way().find(|job| job.doing.act == Act::Empty)
    }

    /// The drive with the name `name`, if its Trash takes room on it, and
    /// how many bytes of it are known.
    fn trash_on(&self, name: &str) -> Option<(&Drive, u64)> {
        let drive = self.drives.get(name)?;
        Some((drive, self.kept.on(drive.path()?)?))
    }

    fn eject(&mut self, name: String, cx: &mut Cx<Storage>) {
        let authd = self.store.get().computer().authd.clone();
        let ask = Ask::Eject { name: name.clone() };
        self.leaving.insert(name.clone());
        cx.spawn(drives::ask_at(authd, ask), move |done| StorageCommand::Ejected(name, done));
    }

    /// Empties the Trash, all of it, or that of one drive, given with its
    /// name and its folder, and then ejects that.
    fn empty(&mut self, drive: Option<(String, String)>, cx: &mut Cx<Storage>) {
        self.emptying += 1;
        let (ejects, place) = drive.unzip();
        let told = move |step| StorageCommand::Emptied(ejects.clone(), step);
        cx.stream(self.docd.empty_trash(place), told);
    }

    /// Takes in what docd says of an emptying after which the drive `ejects`
    /// is ejected.
    fn emptied(&mut self, ejects: Option<String>, step: Step, cx: &mut Cx<Storage>) {
        match step {
            // It is under way.
            Step::Job(_) | Step::GoesOn | Step::Names { .. } | Step::Locked { .. } => return,
            Step::Ended(end) if is_whole(&end.ended) => {
                if let Some(drive) = ejects {
                    self.eject(drive, cx);
                }
            }
            Step::Ended(end) => {
                let count = end.ended.of;
                let first = String::new();
                let doing = Doing {
                    id: 0,
                    act: Act::Empty,
                    count,
                    first,
                    from: None,
                    to: None,
                    client: None,
                };
                self.trouble = Some(words::ended(&doing, &end, &self.places()));
            }
            Step::Refused(failure) if failure.is_canceled() => {}
            Step::Refused(failure) => {
                self.trouble = Some(words::refused(&failure, &self.places()));
            }
            Step::Lost => self.trouble = Some(t!("trash-lost")),
        }
        self.emptying = self.emptying.saturating_sub(1);
    }

    /// Forgets the question about a drive that is gone, or whose Trash is
    /// empty by now. It would show again when the drive comes back.
    fn check_question(&mut self) {
        if let Some(Question::TrashOn(name)) = &self.question
            && self.trash_on(name).is_none()
        {
            self.question = None;
        }
    }

    /// Asks how much the small pictures take, once they are taken away if
    /// `clear` says so.
    fn ask_pictures(&self, clear: bool, cx: &mut Cx<Storage>) {
        let docd = self.docd.clone();
        let ask = async move { docd.kept_pictures(clear).await };
        cx.spawn(ask, StorageCommand::Pictures);
    }

    /// Opens what uses the space of the drive at `path`.
    fn uses_space(&self, path: String, cx: &mut Cx<Storage>) {
        let launchers = self.store.get().launchers().to_owned();
        let starter = self.store.get().computer().starter.clone();
        let open = move || starter.atlas(&launchers, Shows::BySize, Path::new(&path));
        cx.spawn_blocking(open, StorageCommand::Opened);
    }
}

impl Component for Storage {
    type Command = StorageCommand;

    fn view(&self) -> Element<StorageCommand> {
        shown::page(self)
    }

    fn subscriptions(&self) -> Subscriptions<StorageCommand> {
        let jobs = self.docd.clone();
        let findd = self.store.get().computer().findd.clone();
        subscriptions![
            self.drives.news(StorageCommand::Drives),
            system::events(StorageCommand::System),
            self.trash.news(StorageCommand::Trash),
            subscription::stream("storage.jobs", move || jobs.jobs()).map(StorageCommand::Jobs),
            index::news(&findd, StorageCommand::Index),
        ]
    }

    fn command_state(&self, command: &StorageCommand) -> CommandState {
        match command {
            StorageCommand::Empty if self.emptying > 0 => {
                CommandState::unavailable(t!("trash-emptying"))
            }
            StorageCommand::Empty if self.kept.count == 0 => {
                CommandState::unavailable(t!("trash-nothing"))
            }
            StorageCommand::ClearPictures if self.pictures.is_none_or(|bytes| bytes == 0) => {
                CommandState::unavailable(t!("keeps-nothing"))
            }
            StorageCommand::ClearIndex if self.index.as_ref().is_none_or(|it| it.bytes == 0) => {
                CommandState::unavailable(t!("keeps-nothing"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: StorageCommand, cx: &mut Cx<Storage>) {
        match command {
            StorageCommand::Drives(news) => {
                self.drives.hear(news);
                self.check_question();
            }
            // Another program may have filled a drive or emptied it.
            StorageCommand::System(SystemEvent::Returned | SystemEvent::Wake) => {
                self.drives.ask_room();
                self.ask_pictures(false, cx);
            }
            StorageCommand::System(_) => {}
            StorageCommand::Trash(news) => {
                self.trash.hear(news, cx);
                self.drives.ask_room();
                self.kept = Kept::of(&self.trash);
                self.check_question();
            }
            StorageCommand::Jobs(news) => {
                // docd says all of them each time the page opens, and when
                // it begins anew.
                if matches!(news, JobsNews::All(_)) {
                    self.ask_pictures(false, cx);
                }
                self.jobs.hear(news);
                self.drives.ask_room();
            }
            StorageCommand::UsesSpace(path) => self.uses_space(path, cx),
            StorageCommand::Opened(Ok(())) => {}
            StorageCommand::Opened(Err(why)) => {
                self.trouble = Some(t!("atlas-not-opened", why = why));
            }
            StorageCommand::Eject(name) if self.trash_on(&name).is_some() => {
                self.question = Some(Question::TrashOn(name));
            }
            StorageCommand::Eject(name) | StorageCommand::EjectSo(name) => {
                self.question = None;
                self.eject(name, cx);
            }
            StorageCommand::EmptyAndEject(name) => {
                self.question = None;
                // Without its folder it would be the whole Trash.
                let place = self.drives.get(&name).and_then(Drive::path).map(str::to_owned);
                if let Some(place) = place {
                    self.empty(Some((name, place)), cx);
                }
            }
            StorageCommand::Ejected(name, done) => {
                self.leaving.remove(&name);
                if let Err(why) = done
                    && why != Refused::Canceled
                {
                    let words = self.drives.get(&name).map(Drive::words);
                    let words = words.unwrap_or_else(|| Text::data(&name));
                    self.trouble = Some(drives::refused(&why, words));
                }
            }
            StorageCommand::Again => self.trash.read_again(),
            StorageCommand::Empty => self.question = Some(Question::Empty),
            StorageCommand::EmptySo => {
                self.question = None;
                self.empty(None, cx);
            }
            StorageCommand::Emptied(ejects, step) => self.emptied(ejects, step, cx),
            StorageCommand::Stop(job) => {
                let docd = self.docd.clone();
                let stop = async move { docd.say(job, Saying::Stop).await };
                cx.spawn(stop, StorageCommand::Stopped);
            }
            StorageCommand::Stopped(Ok(())) => {}
            StorageCommand::Stopped(Err(why)) => {
                self.trouble = Some(words::refused(&why, &self.places()));
            }
            StorageCommand::Pictures(Ok(bytes)) => {
                self.pictures = Some(bytes);
                self.drives.ask_room();
            }
            // The row of the Trash says why docd says nothing.
            StorageCommand::Pictures(Err(_)) => self.pictures = None,
            StorageCommand::ClearPictures => self.ask_pictures(true, cx),
            StorageCommand::Index(status) => self.index = status,
            StorageCommand::ClearIndex => {
                let findd = self.store.get().computer().findd.clone();
                cx.spawn_blocking(move || again(&findd), StorageCommand::IndexNoted);
            }
            StorageCommand::IndexNoted(Ok(())) => {}
            StorageCommand::IndexNoted(Err(why)) => {
                self.trouble = Some(t!("index-not-done", why = why));
            }
            StorageCommand::Leave => self.question = None,
            StorageCommand::Dismiss => self.trouble = None,
        }
    }
}
