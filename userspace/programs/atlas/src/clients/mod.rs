// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can do with files, through Atlas (ADR 1268).
//!
//! A person lets a client use Atlas as they let it use an app (actionsd(8)):
//! each look at their files and each change is asked about on a card, until
//! they say that it need not be. This model has the queries and commands
//! that are offered, and needs no window. [`Reach`] keeps clients to what a
//! person sees of their own files, [`numbers`] has the numbers by which
//! they name them, [`looks`] answers, and [`work`] has docd(8) do what they
//! ask for.
//!
//! What is not here cannot be done: to empty the Trash or delete for good,
//! to change who may use a file, to share, and to eject or unlock a drive.
//! Of what is in a file a client gets the lines that a search finds, and no
//! more; the app that opens it may offer the rest.

mod looks;
mod numbers;
#[cfg(test)]
mod tests;
mod work;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dukui::prelude::*;
use dukui::{ActsOn, ClientApp, Origin};
use file_kit::drives::Drive;
use file_kit::kinds;
use file_kit::list::What;
use file_kit::names::Name;
use file_kit::places::{Place, Where};
use file_kit::reach::Reach;
use file_kit::work::{Failure, wait_for};
use file_work::apps::{AppKey, NotOpenedWhy, Open, Opens, With};
use file_work::ask::Client;
use file_work::names::Names as Rules;
use file_work::{is_in, split};

use self::looks::{
    ClientDetails, ClientDrive, ClientFile, ClientFolder, ClientMatches, ClientPlaces, ClientTrash,
    Desk, PATIENCE, Plugged, count,
};
pub use self::numbers::FileId;
use self::numbers::{Known, Numbers};
use self::work::{ClientDone, Errand, Worker, refused, why_left};
use crate::common::Common;
use crate::pane::Left;
use crate::programs;
use crate::window::Atlas;
use crate::work_window::WorkWindow;

/// How many calls that change something are under way at once at the most.
const AT_ONCE: usize = 10;
/// How many looks at files are under way at once at the most. One that hangs
/// on a drive holds a thread that the person's own windows would need.
const LOOKS: usize = 4;
/// How many windows are open at once at the most in which clients showed the
/// person something.
const SHOWN: usize = 10;
/// The most characters of a client's name that go with its work.
const NAME: usize = 60;
/// How many folders a card names at the most that files come from or go back
/// to, and how many that are shared. A card has room for 64 lines.
const FOLDERS: usize = 20;
/// How many files at the most it is known of that something else opens them
/// than their names say.
const TOLD_APART: usize = 1000;

/// The number of a file that is only looked at. The card for a look is one
/// sentence, in which it reads as its path and not as its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandArg)]
pub struct LookedAt(u32);

impl From<LookedAt> for FileId {
    fn from(looked_at: LookedAt) -> FileId {
        FileId(looked_at.0)
    }
}

/// An app that opens a file, and what it is called.
type Opener = (With, String);

/// So many of something at once: each holds a place until it is dropped.
struct Room {
    held: Arc<()>,
    most: usize,
}

impl Room {
    fn of(most: usize) -> Room {
        Room { held: Arc::new(()), most }
    }

    /// A place, if one is free.
    fn take(&self) -> Option<Arc<()>> {
        (Arc::strong_count(&self.held) <= self.most).then(|| Arc::clone(&self.held))
    }
}

/// The person's files, as AI clients can use them.
pub struct Files {
    common: Shared<Common>,
    numbers: Arc<Mutex<Numbers>>,
    /// The calls under way, and whether the window with the work was opened
    /// for each.
    under_way: BTreeMap<u32, bool>,
    last: u32,
    looks: Room,
    /// The windows that show something for a client.
    shown: Room,
    /// What opens these files by what is in them, where that is not what
    /// their names say.
    openers: BTreeMap<FileId, Opener>,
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
    /// The file is one that can be opened, at this path. With it is the app
    /// that opens it, if the card said another.
    #[command(internal)]
    Opens(FileId, Result<(String, Option<Opener>), Text>),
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
            looks: Room::of(LOOKS),
            shown: Room::of(SHOWN),
            openers: BTreeMap::new(),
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

    /// Looks at files on a thread that may wait, unless as many looks as may
    /// be are under way.
    fn look<T: Send + 'static>(
        &self,
        look: impl FnOnce(&Desk) -> Result<T, Text> + Send + 'static,
    ) -> Later<Result<T, Text>> {
        match self.looking(look) {
            Ok(look) => Later::spawn_blocking(look),
            Err(busy) => Later::ready(Err(busy)),
        }
    }

    /// `look` as work for such a thread, which holds its place until it is
    /// done.
    fn looking<T, L: FnOnce(&Desk) -> Result<T, Text>>(
        &self,
        look: L,
    ) -> Result<impl FnOnce() -> Result<T, Text> + use<T, L>, Text> {
        let place = self.looks.take().ok_or_else(|| t!("atlas-client-looks"))?;
        let desk = self.desk();
        Ok(move || {
            let _place = place;
            look(&desk)
        })
    }

    /// Something of the file `id`, as its number has it.
    fn of<T>(&self, id: FileId, what: impl FnOnce(&Known) -> T) -> Option<T> {
        self.numbers.lock().unwrap_or_else(PoisonError::into_inner).peek(id).map(what)
    }

    /// `path` on a card, from the home on: two folders may have one name,
    /// and the person says yes to one of them.
    fn shown(&self, path: &str) -> Text {
        let common = self.common.get();
        let home = common.places().home();
        let short =
            if is_in(path, home) { format!("~{}", &path[home.len()..]) } else { path.into() };
        Text::data(&format::file_name(&short))
    }

    /// The path of the folder that the file `id` is in, or was in before it
    /// was put in the Trash.
    fn folder_of(&self, id: FileId) -> Option<String> {
        self.of(id, |known| split(known.place()).map_or("/", |(folder, _)| folder).to_owned())
    }

    /// The names that the drive takes with the file `id`.
    fn rules(&self, id: FileId) -> Rules {
        self.of(id, |known| known.path.clone())
            .map_or(Rules::Any, |path| self.common.get().names_at(&path))
    }

    /// The app that opens the file `id`, as far as that is known without a look
    /// at what is in it.
    fn opener(&self, id: FileId) -> Option<Opener> {
        if let Some(opener) = self.openers.get(&id) {
            return Some(opener.clone());
        }
        let is_folder = |known: &Known| known.seen.is_some_and(|seen| seen.folder);
        let name = self.of(id, |known| (!is_folder(known)).then(|| known.name().to_owned()))??;
        let common = self.common.get();
        let apps = common.openers().of_kind(kinds::of(&name, What::File, None));
        let first = apps.first().filter(|app| app.step.is_some())?;
        Some((With::of(&first.launcher), first.name.clone()))
    }

    /// Keeps that `opener` opens the file `id`.
    fn is_opened_by(&mut self, id: FileId, opener: Opener) {
        self.openers.insert(id, opener);
        if self.openers.len() > TOLD_APART {
            self.openers.pop_first();
        }
    }

    /// The paths of the folders in which something new comes to be when
    /// `command` is done, where `folders` are those that its files are in or
    /// were in.
    fn comes_to(&self, command: &FilesCommand, folders: &[String]) -> Vec<String> {
        match command {
            FilesCommand::NewFolder { folder, .. }
            | FilesCommand::Copy { folder, .. }
            | FilesCommand::Move { folder, .. } => {
                self.of(*folder, |known| known.path.clone()).into_iter().collect()
            }
            FilesCommand::PutBack { .. } => folders.to_vec(),
            FilesCommand::Compress { .. } => folders.first().cloned().into_iter().collect(),
            _ => Vec::new(),
        }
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
            Origin::Client(client) => {
                let app = cx.client_app().map(key_of);
                Some(Client { name: line_of(client.name()), app })
            }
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
            NotOpenedWhy::Asks => t!("atlas-client-asks"),
            NotOpenedWhy::Failed(why) => why_left(why),
        });
    }
}

/// The app that a client is, as docd knows it.
fn key_of(app: &ClientApp) -> AppKey {
    AppKey { id: app.id.clone(), key: app.key.clone() }
}

/// The name of a client as it stands in a line of a menu, and no longer than
/// docd takes it.
fn line_of(name: &str) -> String {
    let mut plain = name.chars().filter(|c| !c.is_control()).take(NAME).collect::<String>();
    plain.truncate(plain.floor_char_boundary(Client::NAME_MAX));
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
        d.reports_touched().names::<FileId>().names::<LookedAt>().queries();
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

    /// The folders that files leave and come to, in full, the app that gets
    /// one, and what a person would want to know before.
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
        let label =
            || if goes_back { t!("atlas-client-card-to") } else { t!("atlas-client-card-from") };
        for folder in folders.iter().take(FOLDERS) {
            on.text(label(), self.shown(folder));
        }
        if let Some(more @ 1..) = folders.len().checked_sub(FOLDERS) {
            on.text(label(), t!("atlas-client-card-more-folders", more = more));
        }
        if let Some(into) = into.and_then(|&into| self.of(into, |known| known.path.clone())) {
            on.text(t!("atlas-client-card-to"), self.shown(&into));
        }
        // The client was not told of what is hidden in them, nor is the
        // person elsewhere.
        let is_folder = |known: &Known| known.seen.is_some_and(|seen| seen.folder);
        let takes_all = matches!(
            command,
            FilesCommand::Copy { .. } | FilesCommand::Move { .. } | FilesCommand::Compress { .. }
        );
        if takes_all && files.iter().any(|&file| self.of(file, is_folder) == Some(true)) {
            on.text(t!("atlas-client-card-hidden"), t!("atlas-client-card-goes-too"));
        }
        let common = self.common.get();
        match command {
            FilesCommand::Open { file } => {
                if let Some((_, app)) = self.opener(*file) {
                    on.text(
                        t!("atlas-client-card-opens-with"),
                        Text::data(&format::file_name(&app)),
                    );
                }
            }
            FilesCommand::Rename { file, .. } => {
                let place = self.of(*file, |known| common.places().place(&known.path)).flatten();
                if let Some(warning) = place.and_then(Place::before_renaming) {
                    on.text(t!("atlas-client-card-know"), warning);
                }
            }
            _ => {}
        }
        let comes_to = self.comes_to(command, &folders);
        let shares = common.household().served.keys();
        let shares = shares.filter(|share| comes_to.iter().any(|folder| is_in(folder, share)));
        for share in shares.take(FOLDERS) {
            let folder = self.shown(share);
            on.text(t!("atlas-client-card-know"), t!("atlas-client-card-served", folder = folder));
        }
    }

    fn run(&mut self, command: FilesCommand, cx: &mut ModelCx<Files>) {
        match command {
            FilesCommand::Show { file } => {
                let look = self.looking(move |desk| {
                    let (path, item) = desk.find(file)?;
                    if item.is_folder() {
                        return desk.folder(file).map(|folder| (folder, None));
                    }
                    let (folder, name) = split(&path).ok_or_else(|| t!("atlas-client-outside"))?;
                    Ok((folder.to_owned(), Some(Name::from(name))))
                });
                match look {
                    Ok(look) => drop(cx.spawn_blocking(look, FilesCommand::Found)),
                    Err(busy) => cx.fail(busy),
                }
            }
            FilesCommand::Found(Ok((folder, name))) => {
                let Some(place) = self.shown.take() else {
                    cx.fail(t!("atlas-client-windows", most = SHOWN));
                    return;
                };
                let left = name.map_or_else(Left::default, Left::on);
                cx.open_window(Atlas::at(Where::Folder(folder), left).holding(place).window());
            }
            FilesCommand::Open { file } => {
                // What the card said, if there was one.
                let said = self.opener(file);
                let common = self.common.get();
                let (docd, places) = (common.docd().clone(), common.places().clone());
                drop(common);
                let look = self.looking(move |desk| {
                    let (path, item) = desk.itself(file)?;
                    if item.is_folder() {
                        return Err(t!("atlas-client-folder"));
                    }
                    if item.runs() || item.installs() {
                        return Err(t!("atlas-client-acts"));
                    }
                    let openers = wait_for(docd.openers(path.clone()), PATIENCE);
                    let openers = openers.unwrap_or(Err(Failure::NoService));
                    let openers = openers.map_err(|why| refused(&why, &places))?;
                    // Where nothing opens it, docd says why.
                    let first = openers.apps.into_iter().find(|app| app.first);
                    let first = first.map(|app| (app.with, app.name));
                    let other = first
                        .filter(|(with, _)| said.as_ref().is_none_or(|(said, _)| said != with));
                    Ok((path, other))
                });
                match look {
                    Ok(look) => {
                        cx.spawn_blocking(look, move |opens| FilesCommand::Opens(file, opens));
                    }
                    Err(busy) => cx.fail(busy),
                }
            }
            FilesCommand::Opens(file, Ok((_, Some(other)))) => {
                self.is_opened_by(file, other);
                cx.fail(t!("atlas-client-other-app"));
            }
            FilesCommand::Opens(_, Ok((path, None))) => {
                let docd = self.common.get().docd().clone();
                let by = cx.client_app().map(key_of);
                let open = Open { files: vec![path], with: None, read_only: false, by };
                cx.spawn(async move { docd.open(open).await }, FilesCommand::Opened);
            }
            FilesCommand::Opened(Ok(opens)) => start(&opens, cx),
            FilesCommand::Opened(Err(why)) => {
                let why = refused(&why, self.common.get().places());
                cx.fail(why);
            }
            FilesCommand::Found(Err(why)) | FilesCommand::Opens(_, Err(why)) => cx.fail(why),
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
        Some(place.map_or_else(
            || Text::data(&format::file_name(&name)),
            |_| places.places().words(&path),
        ))
    }
}

impl Names<LookedAt> for Files {
    /// Where it is, since two folders may have one name.
    fn name(&self, looked_at: &LookedAt) -> Option<Text> {
        let path = self.of((*looked_at).into(), |known| known.place().to_owned())?;
        let common = self.common.get();
        let place = common.places().place(&path).is_some();
        Some(if place { common.places().words(&path) } else { self.shown(&path) })
    }
}

#[queries]
impl Files {
    /// The folders that every person has, such as Documents and Downloads,
    /// and how many drives there are.
    fn places(&self) -> Later<Result<ClientPlaces, Text>> {
        let common = self.common.get();
        let (places, drives) = (common.places().clone(), count(common.drives().all().len()));
        self.look(move |desk| Ok(desk.places(&places, drives)))
    }

    /// The drives of this computer.
    #[query(sensitive, local)]
    fn drives(&self) -> Later<Result<Vec<ClientDrive>, Text>> {
        let all = self.common.get().drives().all().iter().map(plugged).collect();
        self.look(move |desk| Ok(desk.drives(all)))
    }

    /// The file or folder at a path that the person said, such as
    /// ~/documents/plan.txt.
    #[query(sensitive, local)]
    fn at(&self, path: String) -> Later<Result<ClientFile, Text>> {
        self.look(move |desk| desk.at(&path))
    }

    /// What is in a folder, 200 rows at a time.
    #[query(sensitive, local)]
    fn list(&self, folder: LookedAt, from: Option<u32>) -> Later<Result<ClientFolder, Text>> {
        self.look(move |desk| desk.list(folder.into(), from.unwrap_or(0)))
    }

    /// All that is known of a file or folder, but not what is in it.
    #[query(sensitive, local)]
    fn details(&self, file: LookedAt) -> Later<Result<ClientDetails, Text>> {
        self.look(move |desk| desk.details(file.into()))
    }

    /// The files in a folder, however deep, or in the whole home, whose name
    /// or content has some words. Of a file that has them inside it gives the
    /// line.
    #[query(sensitive, local)]
    fn search(
        &self,
        words: String,
        folder: Option<LookedAt>,
    ) -> Later<Result<ClientMatches, Text>> {
        let common = self.common.get();
        let (finder, home) = (common.finder().clone(), common.places().home().to_owned());
        self.look(move |desk| desk.search(&finder, &words, folder.map(FileId::from), &home))
    }

    /// What is in the Trash, 200 at the most, the last first.
    #[query(sensitive, local)]
    fn trashed(&self) -> Later<Result<ClientTrash, Text>> {
        let common = self.common.get();
        let (docd, places) = (common.docd().clone(), common.places().clone());
        self.look(move |desk| {
            let all = wait_for(docd.trashed(), PATIENCE).unwrap_or(Err(Failure::NoService));
            Ok(desk.trash(all.map_err(|why| refused(&why, &places))?))
        })
    }
}
