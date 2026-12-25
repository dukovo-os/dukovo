// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can do with files, through Atlas (ADR 1268).
//!
//! A person lets a client use Atlas as they let it use an app (actionsd(8)):
//! each look at their files and each change is asked about on a card, until
//! they say that it need not be. This model has the queries and commands
//! that are offered, and needs no window. [`reach`] keeps clients to what a
//! person sees of their own files, [`numbers`] has the numbers by which
//! they name them, [`looks`] answers, and [`work`] has docd(8) do what they
//! ask for.
//!
//! What is not here cannot be done: to empty the Trash or delete for good,
//! to change who may use a file, to share, to eject or unlock a drive, and
//! to look into a file, which the app that opens it may offer.

mod looks;
mod numbers;
mod reach;
#[cfg(test)]
mod tests;
mod work;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dukui::prelude::*;
use dukui::{ActsOn, Origin};
use file_kit::drives::Drive;
use file_kit::names::{Name, shown};
use file_kit::places::Where;
use file_kit::work::{Failure, wait_for, words};
use file_work::apps::{NotOpenedWhy, Open, Opens};
use file_work::names::Names as Rules;
use file_work::{is_in, split};

use self::looks::{
    ClientDetails, ClientDrive, ClientFile, ClientFolder, ClientMatches, ClientPlaces, ClientTrash,
    Desk, PATIENCE, Plugged, count,
};
pub use self::numbers::FileId;
use self::numbers::Numbers;
use self::reach::Reach;
use self::work::{ClientDone, Errand, Worker};
use crate::common::Common;
use crate::pane::Left;
use crate::programs;
use crate::window::Atlas;
use crate::work_window::WorkWindow;

/// How many calls that change something are under way at once at the most.
const AT_ONCE: usize = 10;
/// The most characters of a client's name that go with its work.
const NAME: usize = 60;

/// The person's files, as AI clients can use them.
pub struct Files {
    common: Shared<Common>,
    numbers: Arc<Mutex<Numbers>>,
    /// The calls under way, and whether the window with the work was opened
    /// for each.
    under_way: BTreeMap<u32, bool>,
    last: u32,
}

/// What a client can do with files.
#[derive(Commands)]
#[commands(prefix = "files", model = Files)]
pub enum FilesCommand {
    /// Shows a file or a folder to the person, in a window of Atlas.
    #[command(view, local, long)]
    Show {
        /// Its number.
        file: FileId,
    },
    /// Opens a file with the app that opens its kind. A program or a script
    /// is not started.
    #[command(local, long)]
    Open {
        /// Its number.
        file: FileId,
    },
    /// Makes a new folder. Where the name is taken it gets a number behind
    /// it, as in all of these.
    #[command(local, returns = ClientDone)]
    NewFolder {
        /// The number of the folder that it goes in.
        folder: FileId,
        /// Its name.
        name: String,
    },
    /// Gives a file or a folder another name.
    #[command(local, returns = ClientDone)]
    Rename {
        /// Its number.
        file: FileId,
        /// The new name, with its ending.
        name: String,
    },
    /// Copies files and folders into a folder.
    #[command(local, long, returns = ClientDone)]
    Copy {
        /// Their numbers, 200 at the most.
        files: Vec<FileId>,
        /// The number of the folder.
        folder: FileId,
    },
    /// Moves files and folders into a folder.
    #[command(local, long, returns = ClientDone)]
    Move {
        /// Their numbers, 200 at the most.
        files: Vec<FileId>,
        /// The number of the folder.
        folder: FileId,
    },
    /// Puts files and folders in the Trash. They can be put back.
    #[command(local, long, returns = ClientDone)]
    Trash {
        /// Their numbers, 200 at the most.
        files: Vec<FileId>,
    },
    /// Puts files and folders in the Trash back to where they were.
    #[command(local, long, returns = ClientDone)]
    PutBack {
        /// Their numbers, as the list of the Trash gave them.
        files: Vec<FileId>,
    },
    /// Packs files and folders into a ZIP file beside the first of them.
    #[command(local, long, returns = ClientDone)]
    Compress {
        /// Their numbers, 200 at the most.
        files: Vec<FileId>,
        /// The name of the ZIP file.
        name: String,
    },
    /// The work of this call takes a while, as docd's job with the number
    /// that comes second.
    #[command(internal)]
    GoesOn(u32, u64),
    /// The work of this call is over.
    #[command(internal)]
    Done(u32, Result<ClientDone, Text>),
    /// What docd says of a file that is to be opened.
    #[command(internal)]
    Opened(Result<Opens, Failure>),
    /// The folder of a file that is to be shown, and its name unless it is a
    /// folder itself.
    #[command(internal)]
    Found(Result<(String, Option<Name>), Text>),
    /// The file is one that can be opened, at this path.
    #[command(internal)]
    Opens(Result<String, Text>),
}

impl Files {
    /// The files that `common` is about, with the numbers that clients of
    /// this session know.
    #[must_use]
    pub fn new(common: Shared<Common>) -> Files {
        let numbers =
            Numbers::of_the_session().map_or_else(Numbers::default, |path| Numbers::kept_at(&path));
        Files::with(common, numbers)
    }

    fn with(common: Shared<Common>, numbers: Numbers) -> Files {
        Files {
            common,
            numbers: Arc::new(Mutex::new(numbers)),
            under_way: BTreeMap::new(),
            last: 0,
        }
    }

    /// Whether somebody still waits to hear what comes of something, though
    /// no window is open.
    #[must_use]
    pub fn has_work(&self) -> bool {
        !self.under_way.is_empty() || self.common.get().asking().any_eject()
    }

    fn desk(&self) -> Desk {
        let reach = Reach::new(self.common.get().places().home());
        Desk { reach, numbers: Arc::clone(&self.numbers) }
    }

    /// Something of the file `id`, as its number has it.
    fn of<T>(&self, id: FileId, what: impl FnOnce(&numbers::Known) -> T) -> Option<T> {
        self.numbers.lock().unwrap_or_else(PoisonError::into_inner).peek(id).map(what)
    }

    /// `path` on a card, from the home on: two folders may have one name,
    /// and the person says yes to one of them.
    fn shown(&self, path: &str) -> Text {
        let common = self.common.get();
        let home = common.places().home();
        let short =
            if is_in(path, home) { format!("~{}", &path[home.len()..]) } else { path.into() };
        Text::data(&shown(&short))
    }

    /// The path of the folder that the file `id` is in, or was in before it
    /// was put in the Trash.
    fn folder_of(&self, id: FileId) -> Option<String> {
        self.of(id, |known| {
            let path = known.thrown.as_ref().map_or(&known.path, |thrown| &thrown.from);
            split(path).map_or("/", |(folder, _)| folder).to_owned()
        })
    }

    /// The names that the drive takes with the file `id`.
    fn rules(&self, id: FileId) -> Rules {
        self.of(id, |known| known.path.clone())
            .map_or(Rules::Any, |path| self.common.get().names_at(&path))
    }

    /// Has docd do `errand` for whoever `cx` is about, with names that `names`
    /// allows.
    fn begin(&mut self, errand: Errand, names: Rules, cx: &mut ModelCx<Files>) {
        if self.under_way.len() >= AT_ONCE {
            cx.fail(t!("atlas-client-busy"));
            return;
        }
        self.last += 1;
        let (number, common) = (self.last, self.common.get());
        self.under_way.insert(number, false);
        let client = match cx.origin() {
            Origin::Client(client) => Some(line_of(client.name())),
            _ => None,
        };
        let job = Arc::new(AtomicU64::new(0));
        let worker = Worker {
            desk: self.desk(),
            job: job.clone(),
            docd: common.docd().clone(),
            client,
            places: common.places().clone(),
            names,
        };
        drop(common);
        cx.spawn_blocking_with_progress(
            move |progress| worker.do_it(&errand, &progress),
            move |done| FilesCommand::Done(number, done),
        )
        .on_progress(move |_| FilesCommand::GoesOn(number, job.load(Ordering::Relaxed)))
        .on_end(move |_| FilesCommand::Done(number, Err(t!("atlas-client-fails"))));
    }
}

/// Starts what docd says that a file opens with, or says why nothing does.
fn start(opens: &Opens, cx: &mut ModelCx<Files>) {
    for start in &opens.starts {
        if let Err(why) = programs::open(start) {
            cx.fail(why);
        }
    }
    if let Some(left) = opens.left.first() {
        cx.fail(match &left.why {
            NotOpenedWhy::Acts(_) => t!("atlas-client-acts"),
            NotOpenedWhy::NoApp(_) => t!("atlas-client-no-app"),
            NotOpenedWhy::Failed(why) => words::why(why),
        });
    }
}

/// The name of a client as it stands in a line of a menu.
fn line_of(name: &str) -> String {
    let plain = name.chars().filter(|c| !c.is_control()).take(NAME).collect::<String>();
    if plain.trim().is_empty() { t!("atlas-client-nameless").in_english() } else { plain }
}

/// The drive as the client hears of it.
fn plugged(drive: &Drive) -> Plugged {
    let path = drive.path().filter(|_| drive.other.is_none()).map(str::to_owned);
    let drive = ClientDrive {
        folder: None,
        name: Quoted::new(drive.words().in_english()),
        kind: drive.kind().in_english(),
        size: drive.room.map(|room| room.total),
        free: drive.room.map(|room| room.free),
    };
    Plugged { path, drive }
}

impl Model for Files {
    type Command = FilesCommand;

    fn declare(d: &mut Declare<Files>) {
        d.reports_touched().names::<FileId>().queries();
    }

    fn command_state(&self, command: &FilesCommand) -> CommandState {
        let mut about = match command {
            FilesCommand::Show { file }
            | FilesCommand::Open { file }
            | FilesCommand::NewFolder { folder: file, .. }
            | FilesCommand::Rename { file, .. } => vec![*file],
            FilesCommand::Copy { files, folder } | FilesCommand::Move { files, folder } => {
                files.iter().chain([folder]).copied().collect()
            }
            FilesCommand::Trash { files }
            | FilesCommand::PutBack { files }
            | FilesCommand::Compress { files, .. } => files.clone(),
            _ => return CommandState::available(),
        };
        about.retain(|id| self.of(*id, |_| ()).is_none());
        // Before the person is asked: a card would have no name for it.
        if about.is_empty() {
            CommandState::available()
        } else {
            CommandState::gone(t!("atlas-client-no-number"))
        }
    }

    /// The folders that files leave and come to, in full.
    fn acts_on(&self, command: &FilesCommand, on: &mut ActsOn) {
        let (files, into): (&[FileId], _) = match command {
            FilesCommand::Open { file } | FilesCommand::Rename { file, .. } => {
                (std::slice::from_ref(file), None)
            }
            FilesCommand::NewFolder { folder, .. } => (&[], Some(folder)),
            FilesCommand::Copy { files, folder } | FilesCommand::Move { files, folder } => {
                (files, Some(folder))
            }
            FilesCommand::Trash { files }
            | FilesCommand::PutBack { files }
            | FilesCommand::Compress { files, .. } => (files, None),
            _ => return,
        };
        let mut folders: Vec<String> = Vec::new();
        for folder in files.iter().filter_map(|&file| self.folder_of(file)) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        let goes_back = matches!(command, FilesCommand::PutBack { .. });
        for folder in folders {
            let label =
                if goes_back { t!("atlas-client-card-to") } else { t!("atlas-client-card-from") };
            on.text(label, self.shown(&folder));
        }
        if let Some(into) = into.and_then(|&into| self.of(into, |known| known.path.clone())) {
            on.text(t!("atlas-client-card-to"), self.shown(&into));
        }
    }

    fn run(&mut self, command: FilesCommand, cx: &mut ModelCx<Files>) {
        match command {
            FilesCommand::Show { file } => {
                let desk = self.desk();
                cx.spawn_blocking(
                    move || {
                        let (path, item) = desk.find(file)?;
                        if item.is_folder() {
                            return desk.folder(file).map(|folder| (folder, None));
                        }
                        let (folder, name) =
                            split(&path).ok_or_else(|| t!("atlas-client-outside"))?;
                        Ok((folder.to_owned(), Some(Name::from(name))))
                    },
                    FilesCommand::Found,
                );
            }
            FilesCommand::Found(Ok((folder, name))) => {
                let left = name.map_or_else(Left::default, Left::on);
                cx.open_window(Atlas::at(Where::Folder(folder), left).window());
            }
            FilesCommand::Open { file } => {
                let desk = self.desk();
                cx.spawn_blocking(
                    move || {
                        let (path, item) = desk.find(file)?;
                        if item.is_folder() {
                            return Err(t!("atlas-client-folder"));
                        }
                        if item.runs() || item.installs() {
                            return Err(t!("atlas-client-acts"));
                        }
                        Ok(path)
                    },
                    FilesCommand::Opens,
                );
            }
            FilesCommand::Opens(Ok(path)) => {
                let docd = self.common.get().docd().clone();
                let open = Open { files: vec![path], with: None, read_only: false };
                cx.spawn(async move { docd.open(open).await }, FilesCommand::Opened);
            }
            FilesCommand::Opened(Ok(opens)) => start(&opens, cx),
            FilesCommand::Opened(Err(why)) => {
                let why = words::refused(&why, self.common.get().places());
                cx.fail(why);
            }
            FilesCommand::Found(Err(why)) | FilesCommand::Opens(Err(why)) => cx.fail(why),
            FilesCommand::NewFolder { folder, name } => {
                let rules = self.rules(folder);
                self.begin(Errand::NewFolder { folder, name }, rules, cx);
            }
            FilesCommand::Rename { file, name } => {
                let rules = self.rules(file);
                self.begin(Errand::Rename { file, name }, rules, cx);
            }
            FilesCommand::Copy { files, folder } => {
                self.begin(Errand::Copy { files, folder }, Rules::Any, cx);
            }
            FilesCommand::Move { files, folder } => {
                self.begin(Errand::Move { files, folder }, Rules::Any, cx);
            }
            FilesCommand::Trash { files } => self.begin(Errand::Trash { files }, Rules::Any, cx),
            FilesCommand::PutBack { files } => {
                self.begin(Errand::PutBack { files }, Rules::Any, cx);
            }
            FilesCommand::Compress { files, name } => {
                let rules = files.first().map_or(Rules::Any, |&first| self.rules(first));
                self.begin(Errand::Compress { files, name }, rules, cx);
            }
            FilesCommand::GoesOn(number, job) => {
                // The person sees the work as their own, and can stop it.
                if let Some(shown @ false) = self.under_way.get_mut(&number) {
                    *shown = true;
                    cx.open_window(WorkWindow::window(self.common.clone(), job));
                }
            }
            FilesCommand::Done(number, done) => {
                self.under_way.remove(&number);
                match done {
                    Ok(done) => {
                        for made in &done.files {
                            cx.touched(made.file);
                        }
                        cx.reply(done);
                    }
                    Err(why) => cx.fail(why),
                }
            }
        }
    }
}

impl Names<FileId> for Files {
    /// What a card calls a file, which is never its number.
    fn name(&self, id: &FileId) -> Option<Text> {
        let (path, name) = self.of(*id, |known| (known.path.clone(), known.name().to_owned()))?;
        let places = self.common.get();
        let place = places.places().place(&path);
        Some(place.map_or_else(|| Text::data(&shown(&name)), |_| places.places().words(&path)))
    }
}

#[queries]
impl Files {
    /// The folders that every person has, such as Documents and Downloads,
    /// and how many drives there are.
    fn places(&self) -> Later<ClientPlaces> {
        let common = self.common.get();
        let (desk, places) = (self.desk(), common.places().clone());
        let drives = count(common.drives().all().len());
        Later::spawn_blocking(move || desk.places(&places, drives))
    }

    /// The drives of this computer.
    #[query(sensitive, local)]
    fn drives(&self) -> Later<Vec<ClientDrive>> {
        let all = self.common.get().drives().all().iter().map(plugged).collect();
        let desk = self.desk();
        Later::spawn_blocking(move || desk.drives(all))
    }

    /// The file or folder at a path that the person said, such as
    /// ~/documents/plan.txt.
    #[query(sensitive, local)]
    fn at(&self, path: String) -> Later<Result<ClientFile, Text>> {
        let desk = self.desk();
        Later::spawn_blocking(move || desk.at(&path))
    }

    /// What is in a folder, 200 rows at a time.
    #[query(sensitive, local)]
    fn list(&self, folder: FileId, from: Option<u32>) -> Later<Result<ClientFolder, Text>> {
        let desk = self.desk();
        Later::spawn_blocking(move || desk.list(folder, from.unwrap_or(0)))
    }

    /// All that is known of a file or folder, but not what is in it.
    #[query(sensitive, local)]
    fn details(&self, file: FileId) -> Later<Result<ClientDetails, Text>> {
        let desk = self.desk();
        Later::spawn_blocking(move || desk.details(file))
    }

    /// The files in a folder, however deep, or in the whole home, whose name
    /// or content has some words.
    #[query(sensitive, local)]
    fn search(&self, words: String, folder: Option<FileId>) -> Later<Result<ClientMatches, Text>> {
        let common = self.common.get();
        let (finder, home) = (common.finder().clone(), common.places().home().to_owned());
        let desk = self.desk();
        Later::spawn_blocking(move || desk.search(&finder, &words, folder, &home))
    }

    /// What is in the Trash, 200 at the most, the last first.
    #[query(sensitive, local)]
    fn trashed(&self) -> Later<Result<ClientTrash, Text>> {
        let common = self.common.get();
        let (docd, places) = (common.docd().clone(), common.places().clone());
        let desk = self.desk();
        Later::spawn_blocking(move || {
            let all = wait_for(docd.trashed(), PATIENCE).unwrap_or(Err(Failure::NoService));
            Ok(desk.trash(all.map_err(|why| words::refused(&why, &places))?))
        })
    }
}
