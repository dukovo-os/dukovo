// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is done for a request about files in the hands of apps, each on a
//! thread of its own: it looks at files, or asks bundled(8), and either may
//! take its time.
//!
//! The [`service`](crate::service) has settled before that the program may
//! ask it, and that an app names only what is in its hands.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::Arc;

use file_job::bins;
use file_job::files::{Files, Held, Kind, NoWay, reach, way_of_app};
use file_job::system::System;
use file_job::why::why;
use file_work::apps::{self, Answer, Asker, How, NotInPlace, Opens, Refused, Step, With};
use file_work::ask::{self, Answered};
use file_work::git_settings::Settings;
use file_work::lines::grouped;
use file_work::plan::{Moment, Person, Seen};
use file_work::said::{Group, Why};
use file_work::sign_in::SignIn;
use file_work::versions::{Kept, Version, Versions};
use file_work::write::{Check, Hash, NoSave};
use file_work::{join, names, split};
use folder_server::Begins;
use launchers::openers::Opener;
use settings_file::documents::{self, Documents};

use crate::desk::Conn;
use crate::documents::{Common, RUNS, Tree, remove_copy, serve};
use crate::git_settings;
use crate::guarded::Guarded;
use crate::handing::{Given, Handing, MADE_MAX, Wants};
use crate::hands::{Entry, Found};
use crate::opening::{LinkGoes, Named};
use crate::outbox::Outbox;
use crate::outside::real;
use crate::report::report;
use crate::saving::{Saver, sent};
use crate::tickets;
use crate::versions::Moved;
use crate::versions::index::Row;
use crate::who::{App, AppKey, Who};

/// What is done for a request.
#[derive(Debug, PartialEq, Eq)]
pub enum Task {
    /// Hands over the files of a ticket.
    Give(Vec<tickets::File>),
    /// Looks whether what the person chose in a chooser can be handed over
    /// ([`Came::Checked`]).
    Check {
        /// The chooser.
        chooser: u64,
        /// What for.
        how: How,
        /// The files' paths.
        files: Vec<String>,
        /// The file that is to be replaced, as the person saw it.
        over: Option<Seen>,
    },
    /// Hands over what the person chose, by its paths.
    Chosen {
        /// What for.
        how: How,
        /// The files.
        files: Vec<String>,
    },
    /// Has the runner of this app do this with the folder at this path, for a
    /// chooser that is to answer with it ([`Came::InPlace`]).
    InPlace {
        /// The chooser.
        chooser: u64,
        /// The app.
        app: Arc<App>,
        /// The folder's path.
        folder: String,
        /// What is done.
        step: Step,
    },
    /// Takes these folders, which are off its list, out of the reach of the
    /// runs of the app with this ID ([`Came::OutOfReach`]).
    TakeBack {
        /// The app.
        app: String,
        /// The folders' paths.
        folders: Vec<String>,
    },
    /// Gives an app a descriptor of what it has again.
    Again(Vec<Given>),
    /// Makes ready the files of a ticket ([`Came::Made`]).
    Make(Vec<Source>),
    /// Finds the app that opens a link.
    Link {
        /// The link.
        link: String,
        /// Its scheme, in lowercase.
        scheme: String,
        /// Who sends it.
        asked: Asker,
    },
    /// Hands files to the apps that open them.
    Open {
        /// The files.
        files: Vec<Named>,
        /// With this app.
        with: Option<With>,
        /// Whether none may be changed.
        read_only: bool,
        /// Who has the desktop start the apps ([`Came::Opens`]). None where
        /// the program that asked starts them.
        desktop: Option<Asker>,
        /// The app that a program outside a sandbox asks for.
        by: Option<AppKey>,
    },
    /// Looks which files of an app can go to the Trash ([`Came::Trash`]).
    Trash {
        /// Each with what the app calls it.
        found: Vec<(Found, String)>,
        /// Those that it may not remove, and why.
        left: Vec<(String, Refused)>,
    },
    /// Which apps open the file at this path.
    Openers(String),
    /// What goes along with files that the person may choose for this app.
    Along(AppKey, Vec<String>),
    /// The files used lately, or since then.
    Recent(Option<Moment>),
    /// Takes files off that list, or all.
    Forget(Vec<String>),
    /// Passes on that the app whose first process this is would like to open
    /// its kinds by itself.
    Wish(u64),
    /// Reads the person's Git settings for the app whose first process this
    /// is, if bundled says that it may.
    GitSettings(u64),
    /// Finds out whether links by this scheme, at which a sign-in is to come
    /// back to the app that asks, are the app's.
    SignIn {
        /// What it asked for.
        sign_in: SignIn,
        /// The scheme.
        scheme: String,
    },
    /// Puts the text that came with the line into an app's file, by an
    /// administrator's yes.
    Write {
        /// The file's real path.
        place: String,
        /// What it held when the app read it.
        was: Hash,
    },
    /// Takes back such a save of the app's, by its number.
    Unwrite(u64),
    /// Says what is wrong with the text that came with the line.
    Mistakes(Check),
    /// Keeps a file as it is now, or what came with the request in place of
    /// that.
    Keep {
        /// The file.
        file: String,
        /// The ID of the app that asks for it.
        app: String,
        /// At what moment of the person's work.
        why: Kept,
        /// Whether what to keep comes with the request.
        beside: bool,
    },
    /// The earlier versions of the file at this path.
    Versions(String),
    /// A descriptor of one of them.
    Version {
        /// The file.
        file: String,
        /// The version.
        id: String,
    },
    /// The room that versions take.
    VersionsUse,
    /// Removes the versions that the app with this ID kept.
    ClearVersions(String),
    /// What the person chose for documents.
    Settings,
    /// Whether a file can be moved so ([`Came::Moves`]). Nobody changes it
    /// from then on.
    Move(Moves),
    /// Where in the Trash the file is that was at this path, likewise.
    PutBack(String),
    /// Whether there is one there.
    InTrash(String),
    /// Has the versions follow what was moved, and hands over the file at its
    /// new place, if there is something to hand over.
    Moved(Vec<Moved>, Option<Given>),
}

/// A file that is to have another place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moves {
    /// Where it is.
    pub from: String,
    /// Where it is to be.
    pub to: String,
    /// Whether it is taken out of the Trash.
    pub back: bool,
}

/// Where a file of a ticket is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// At its place.
    At(tickets::File),
    /// The copy at this place, which has to be one more for whoever brings
    /// the ticket.
    Copy(String),
    /// The next descriptor that came with the line has it, under this name.
    Made(String),
}

/// What came of a task that the service goes on with.
#[derive(Debug)]
pub enum Came {
    /// The files of a ticket.
    Made(Result<Vec<tickets::File>, Refused>),
    /// The apps to start.
    Opens(Result<Opens, Refused>),
    /// The app to start with a link.
    Link(Result<LinkGoes, Refused>),
    /// The file that can be moved.
    Moves(Result<Moves, Refused>),
    /// What was chosen in this chooser, or why it cannot be handed over.
    Checked {
        /// The chooser.
        chooser: u64,
        /// The files' paths.
        files: Result<Vec<String>, Refused>,
    },
    /// What the runner of an app said to [`Task::InPlace`].
    InPlace {
        /// The chooser.
        chooser: u64,
        /// The folder.
        folder: String,
        /// What was done.
        step: Step,
        /// Why it was not.
        done: Result<(), Refused>,
    },
    /// What was taken back from an app.
    OutOfReach {
        /// Its ID.
        app: String,
        /// The folders' paths.
        folders: Vec<String>,
        /// Whether no run of it has them.
        done: bool,
    },
    /// Whether what was taken back from an app is written down.
    TakenBack(Result<(), Refused>),
    /// The sign-in that can begin.
    SignIn(Result<SignIn, Refused>),
    /// What goes to the Trash.
    Trash {
        /// Each real path, and what the app calls it.
        named: Vec<(String, String)>,
        /// What stays, and why.
        left: Vec<(String, Refused)>,
    },
}

/// The request a task is for.
pub struct Request {
    /// Who asked.
    pub who: Who,
    /// Its number.
    pub id: u32,
    /// The descriptors that came with it.
    pub beside: Vec<OwnedFd>,
    /// Where the answers go.
    pub outbox: Arc<Outbox>,
}

impl Request {
    fn put(&self, answer: Answer, beside: Vec<OwnedFd>) -> bool {
        let answer = ask::Answer::App(answer);
        self.outbox.put_in_turn_with(&Answered { id: self.id, answer }, beside)
    }

    fn answer(&self, answer: Answer) {
        self.put(answer, Vec::new());
    }
}

impl Handing {
    /// Looks whether links by `scheme` are those of `app`: by its ID, or as
    /// its manifest says that it opens them. A program of the person's own
    /// can have any.
    fn has_scheme(&self, app: Option<&App>, scheme: &str) -> Result<(), Refused> {
        let Some(App { key, .. }) = app else { return Ok(()) };
        if key.id.eq_ignore_ascii_case(scheme) {
            return Ok(());
        }
        let openers = self.bundled.openers(scheme, None);
        let openers = openers.map_err(|error| Refused::Failed(why(&error)))?;
        let is_its = |opener: &Opener| {
            opener.launcher.split_once('/').is_some_and(|(id, _)| id == key.id)
                && opener.key.as_ref() == Some(&key.key)
        };
        // Another app that has the scheme too would be sent the same.
        let is_theirs = !openers.apps.is_empty() && openers.apps.iter().all(is_its);
        if is_theirs { Ok(()) } else { Err(Refused::NotYours) }
    }

    /// The person's Git settings, for the app whose first process is `run`.
    /// bundled is asked each time, so that taking the permission back holds at
    /// once.
    fn git_settings(&self, run: u64) -> Result<Settings, Refused> {
        let app = self.bundled.app_of(&[run]).map_err(|error| Refused::Failed(why(&error)))?;
        if !app.is_some_and(|app| app.git_settings) {
            return Err(Refused::NotAllowed);
        }
        let home = Path::new(&self.common.home);
        git_settings::read(home).map_err(|_| Refused::Failed(Why::Unreadable))
    }

    /// Does `task` for `request` and answers it, unless the service does.
    pub fn does(&self, task: Task, mut request: Request) -> Option<Came> {
        let app = request.who.app().cloned();
        let app = app.as_deref();
        let given = match task {
            Task::Give(files) => self.taken(files, &request.who),
            Task::Check { chooser, how, files, over } => {
                let checked = self.check(&how, &files, over.as_ref());
                return Some(Came::Checked { chooser, files: checked.map(|()| files) });
            }
            Task::Chosen { how, files } => self.chosen(&how, &files, &request.who),
            Task::InPlace { chooser, app, folder, step } => {
                let done = self.in_place(&app, &folder, step).and_then(|()| match step {
                    Step::Attach => self.now_works_in(&app, &folder),
                    Step::Look | Step::Search => Ok(()),
                });
                return Some(Came::InPlace { chooser, folder, step, done });
            }
            Task::TakeBack { app, folders } => {
                let done = self.common.runners.take_back(&app, &folders);
                return Some(Came::OutOfReach { app, folders, done });
            }
            Task::Again(given) => self.again(given, app),
            Task::Make(sources) => {
                let beside = std::mem::take(&mut request.beside);
                return Some(Came::Made(self.make(sources, beside, &request.who)));
            }
            Task::Link { link, scheme, asked } => {
                return Some(Came::Link(self.link(link, &scheme, asked)));
            }
            Task::Open { files, with, read_only, desktop, by } => {
                // An app has said where a file is by what is in its hands,
                // and a program for an app by what it looked at: no link
                // leads further.
                let by = app.map(|app| &app.key).or(by.as_ref());
                let files = if by.is_none() { really(files) } else { self.anew(files) };
                let mut opens =
                    files.and_then(|files| self.opened(files, with.as_ref(), read_only, by));
                if let Some(asked) = desktop {
                    if let Ok(opens) = &mut opens {
                        for start in &mut opens.starts {
                            start.asked = Some(asked.clone());
                        }
                    }
                    return Some(Came::Opens(opens));
                }
                request.answer(opens.map_or_else(Answer::Refused, Answer::Opens));
                return None;
            }
            Task::Trash { found, left } => return Some(self.to_trash(found, left)),
            Task::Openers(file) => {
                let openers = self.openers(&real(&file));
                request.answer(openers.map_or_else(Answer::Refused, Answer::Openers));
                return None;
            }
            Task::Along(key, files) => {
                let files = files.iter().map(|file| real(file)).collect();
                request.answer(Answer::Along(self.along(&key, files)));
                return None;
            }
            Task::Recent(since) => {
                self.tell_recent(since, &request);
                return None;
            }
            Task::Forget(files) => {
                self.common.recents.forget(&files);
                request.answer(Answer::Ok);
                return None;
            }
            Task::GitSettings(run) => {
                let told = self.git_settings(run);
                request.answer(told.map_or_else(Answer::Refused, Answer::GitSettings));
                return None;
            }
            Task::Wish(run) => {
                let wished = self.bundled.wishes(run);
                let refused = |error| Answer::Refused(Refused::Failed(why(&error)));
                request.answer(wished.map_or_else(refused, |()| Answer::Ok));
                return None;
            }
            Task::SignIn { sign_in, scheme } => {
                let may = self.has_scheme(app, &scheme);
                return Some(Came::SignIn(may.map(|()| sign_in)));
            }
            Task::Keep { file, app: of, why, beside } => {
                let left_out =
                    beside.then(|| request.beside.pop().ok_or(Refused::NotYours).and_then(content));
                let kept = left_out.transpose().and_then(|left_out| {
                    let file = self.theirs(file, app)?;
                    self.versions.keep(&file, &of, why, left_out.as_ref(), app.is_some())
                });
                request.answer(kept.map_or_else(Answer::Refused, |()| Answer::Ok));
                return None;
            }
            Task::Versions(file) => {
                match self.theirs(file, app) {
                    Ok(file) => self.tell_versions(&file, &request),
                    Err(why) => request.answer(Answer::Refused(why)),
                }
                return None;
            }
            Task::Version { file, id } => {
                let version = self.theirs(file, app);
                match version.and_then(|file| self.versions.open(&file, &id, app.is_some())) {
                    Ok((row, file)) => {
                        request.put(Answer::Version(row.version()), vec![file.into()]);
                    }
                    Err(why) => request.answer(Answer::Refused(why)),
                }
                return None;
            }
            Task::VersionsUse => {
                let refused = |error| Answer::Refused(Refused::Failed(why(&error)));
                request.answer(self.versions.used().map_or_else(refused, Answer::VersionsUse));
                return None;
            }
            Task::ClearVersions(app) => {
                let refused = |error| Answer::Refused(Refused::Failed(why(&error)));
                request.answer(self.versions.clear(&app).map_or_else(refused, |()| Answer::Ok));
                return None;
            }
            Task::Settings => {
                request.answer(Answer::Settings(chosen(&self.versions.settings())));
                return None;
            }
            Task::Move(Moves { from, to, back }) => {
                let moves = self
                    .theirs(from, app)
                    .and_then(|from| Ok(Moves { from, to: self.theirs(to, app)?, back }))
                    .and_then(|moves| self.may_move(moves, app));
                return Some(Came::Moves(moves));
            }
            Task::InTrash(file) => {
                let there = self.theirs(file, app).and_then(|file| self.in_trash(&file));
                request.answer(there.map_or_else(Answer::Refused, |_| Answer::Ok));
                return None;
            }
            Task::PutBack(file) => {
                let moves = self.theirs(file, app).and_then(|file| self.thrown_away(file, app));
                return Some(Came::Moves(moves));
            }
            Task::Moved(moved, given) => {
                // Once the program knows of it, all of it is there.
                self.versions.follows(moved);
                let Some(given) = given else {
                    request.answer(Answer::Ok);
                    return None;
                };
                Ok(vec![given])
            }
            Task::Write { place, was } => {
                let text = request.beside.pop().map(File::from);
                self.write(&place, &was, text.as_ref(), &request);
                return None;
            }
            Task::Unwrite(act) => {
                self.unwrite(act, &request);
                return None;
            }
            Task::Mistakes(check) => {
                let text = request.beside.pop().map(File::from);
                request.answer(self.mistakes(&request.who, &check, text.as_ref()));
                return None;
            }
        };
        match given {
            Ok(given) => self.tell(app, &given, |answer, beside| request.put(answer, beside)),
            Err(why) => request.answer(Answer::Refused(why)),
        }
        None
    }

    // Texts.

    /// Writes `text` into the file at `place`, and answers `request`.
    fn write(&self, place: &str, was: &Hash, text: Option<&File>, request: &Request) {
        let Some((app, text)) = Saver::of(&request.who).zip(text) else {
            return request.answer(Answer::Refused(Refused::NotAllowed));
        };
        let saved = self.saves.save(&app, place, was, text, &|| !request.outbox.is_closed());
        self.is_written(&app, saved, request);
    }

    /// Takes back the save `act` of who asks, and answers `request`. An app
    /// that no longer has the file changes nothing in it.
    fn unwrite(&self, act: u64, request: &Request) {
        let Some(app) = Saver::of(&request.who) else {
            return request.answer(Answer::Refused(Refused::NotAllowed));
        };
        let has = |place: String| {
            app.key.as_ref().is_none_or(|key| self.common.hands.has(key, &place, true))
        };
        if !self.saves.place(&app, act).is_some_and(has) {
            return request.answer(Answer::Refused(Refused::NotYours));
        }
        let saved = self.saves.back(&app, act, &|| !request.outbox.is_closed());
        self.is_written(&app, saved, request);
    }

    /// Tells `app` what came of its save.
    fn is_written(&self, app: &Saver, saved: Result<u64, NoSave>, request: &Request) {
        if let Ok(act) = saved
            && let Some(place) = self.saves.place(app, act)
        {
            let id = app.key.as_ref().map(|key| key.id.as_str());
            self.common.recents.used(&[place], id, (self.common.now)());
        }
        request.answer(saved.map_or_else(Answer::NotWritten, Answer::Written));
    }

    /// What `check` finds in `text`.
    fn mistakes(&self, who: &Who, check: &Check, text: Option<&File>) -> Answer {
        let Some((run, text)) = who.run().zip(text) else {
            return Answer::Refused(Refused::NotAllowed);
        };
        let text = || {
            sent(text).map_err(|why| match why {
                NoSave::Failed(why) => Refused::Failed(why),
                _ => Refused::Failed(Why::TooLarge),
            })
        };
        self.checks.check(run, check, text).map_or_else(Answer::Refused, Answer::Checked)
    }

    // Files.

    /// Hands over the files of a ticket.
    fn taken(&self, files: Vec<tickets::File>, to: &Who) -> Result<Vec<Given>, Refused> {
        let copies: Vec<String> =
            files.iter().filter(|file| file.copy).map(|file| file.place.clone()).collect();
        let given = self.give(to, files, Wants::Any);
        match &given {
            Ok(given) => {
                if let Some(app) = to.app() {
                    self.are_used(given, Some(&app.key.id));
                }
            }
            // The ticket is used up, so nobody comes for them any more.
            Err(_) => copies.iter().for_each(|place| remove_copy(place)),
        }
        given
    }

    /// Whether what the person chose can be handed over: `over` is the file
    /// that is to be replaced, as they saw it.
    fn check(&self, how: &How, files: &[String], over: Option<&Seen>) -> Result<(), Refused> {
        let wants = wants(how);
        for file in files.iter().map(|file| chosen_file(how, file)) {
            let Entry { place, .. } = self.entry(file, wants)?;
            if wants != Wants::Place {
                continue;
            }
            let failed = |error| Refused::Failed(why(&error));
            let Some((folder, name)) = split(&place) else { continue };
            let is = reach(&System, folder).and_then(|folder| System.facts(&folder, name));
            match (is.map_err(failed)?, over) {
                (Some(_), None) => return Err(Refused::Failed(Why::Taken)),
                (Some(is), Some(over)) if !is.seen.same_content(over) => {
                    return Err(Refused::Failed(Why::Changed));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Has the runner of `app` do `step` with the folder at `place`, if it is
    /// one that an app can be handed.
    fn in_place(&self, app: &App, place: &str, step: Step) -> Result<(), Refused> {
        if step != Step::Look {
            // What docd keeps itself is no app's.
            let folder = tickets::File { place: place.to_owned(), change: true, copy: false };
            self.entry(folder, Wants::Folder)?;
        }
        if !self.common.hands.has_room_in_place(&app.key, place) {
            return Err(Refused::InPlace(NotInPlace::TooMany));
        }
        self.common.runners.does(app, place, step)
    }

    /// `given`, which `app` uses again. What it works in at its own path is put
    /// into its view first, as after a chooser.
    fn again(&self, given: Vec<Given>, app: Option<&App>) -> Result<Vec<Given>, Refused> {
        let in_place = given.iter().filter(|given| given.entry.in_place);
        for (given, app) in in_place.filter_map(|given| Some((given, app?))) {
            let place = &given.entry.place;
            for step in [Step::Search, Step::Attach] {
                self.in_place(app, place, step)?;
            }
            if !given.number.is_some_and(|number| self.common.hands.works_in(app, number)) {
                self.common.runners.ends_for(app.run, place);
                return Err(Refused::NotYours);
            }
        }
        Ok(given)
    }

    /// Puts the folder at `place`, which is in the view of `app`, on its list.
    /// What is not on it the person could not take back, so the app ends then.
    fn now_works_in(&self, app: &App, place: &str) -> Result<(), Refused> {
        let folder = tickets::File { place: place.to_owned(), change: true, copy: false };
        let listed = self.entry(folder, Wants::Folder).and_then(|entry| {
            let entry = Entry { in_place: true, ..entry };
            let numbers = self.common.hands.hand(&app.key, Some(app.run), vec![entry]);
            numbers.ok_or(Refused::TooMany)
        });
        let listed = listed.map(|numbers| {
            numbers.into_iter().all(|number| self.common.hands.works_in(app, number))
        });
        if listed != Ok(true) {
            self.common.runners.ends_for(app.run, place);
        }
        listed.and_then(|is_its| if is_its { Ok(()) } else { Err(Refused::NotYours) })
    }

    /// Hands over what the person chose.
    fn chosen(&self, how: &How, files: &[String], to: &Who) -> Result<Vec<Given>, Refused> {
        let wants = wants(how);
        if let (How::FolderInPlace, Some(app), [folder]) = (how, to.app(), files) {
            // It is in the app's view and on its list by now, unless it was
            // taken back since.
            let found = self.common.hands.find_listed(&app.key, folder);
            let Found { number, entry, beneath } = found.ok_or(Refused::NotYours)?;
            self.common.hands.set_chose_in(&app.key, folder);
            return Ok(vec![Given::of(Some(number), entry, beneath, false)]);
        }
        let files: Vec<tickets::File> = files.iter().map(|file| chosen_file(how, file)).collect();
        let folder = files.first().and_then(|file| match wants {
            Wants::Folder => Some(file.place.clone()),
            _ => split(&file.place).map(|(folder, _)| folder.to_owned()),
        });
        let given = match to.app() {
            Some(app) if wants == Wants::Files => {
                let entries: Result<Vec<_>, _> =
                    files.into_iter().map(|file| self.entry(file, wants)).collect();
                let entries = entries?.into_iter().map(|entry| self.with_along(&app.key, entry));
                self.hand(&app.key, Some(app.run), entries.collect(), true)?
            }
            _ => self.give(to, files, wants)?,
        };
        if let (Some(app), Some(folder)) = (to.app(), folder) {
            self.common.hands.set_chose_in(&app.key, &folder);
        }
        if wants == Wants::Files {
            self.are_used(&given, to.app().map(|app| app.key.id.as_str()));
        }
        Ok(given)
    }

    /// Makes ready what a ticket is for.
    fn make(
        &self,
        sources: Vec<Source>,
        beside: Vec<OwnedFd>,
        of: &Who,
    ) -> Result<Vec<tickets::File>, Refused> {
        let app = of.app().map(|app| &**app);
        let mut beside = beside.into_iter();
        let mut left = MADE_MAX;
        let mut made = Vec::new();
        for source in sources {
            let file = match source {
                // Only a program outside a sandbox names a file by a path
                // that may have a link on the way.
                Source::At(file) if app.is_none() => {
                    Ok(tickets::File { place: real(&file.place), ..file })
                }
                Source::At(file) => {
                    let change = file.change
                        && app
                            .is_none_or(|app| file.copy || self.may_change(&app.key, &file.place));
                    Ok(tickets::File { change, ..file })
                }
                Source::Copy(place) => self.copy_again(&place, &mut left),
                Source::Made(name) => {
                    let from = beside.next().ok_or(Refused::NotYours);
                    from.and_then(|from| self.copy(&name, &File::from(from), app, &mut left))
                }
            };
            match file {
                Ok(file) => made.push(file),
                Err(why) => {
                    made.iter().filter(|file| file.copy).for_each(|file| remove_copy(&file.place));
                    return Err(why);
                }
            }
        }
        Ok(made)
    }

    /// `files` with a copy of its own for each that is an app's copy: that
    /// goes when the app does.
    fn anew(&self, files: Vec<Named>) -> Result<Vec<Named>, Refused> {
        let mut left = MADE_MAX;
        let mut anew: Vec<Named> = Vec::with_capacity(files.len());
        for Named { named, file } in files {
            let file = if file.copy { self.copy_again(&file.place, &mut left) } else { Ok(file) };
            match file {
                Ok(file) => anew.push(Named { named, file }),
                Err(why) => {
                    let made = anew.iter().filter(|named| named.file.copy);
                    made.for_each(|named| remove_copy(&named.file.place));
                    return Err(why);
                }
            }
        }
        Ok(anew)
    }

    /// Whether the app with this key may change what is at `place`, and so
    /// have others change it: it was handed it for that, and it is nothing
    /// that the desktop goes by ([`Guarded`]), unless the person chose that
    /// itself.
    pub fn may_change(&self, app: &AppKey, place: &str) -> bool {
        let guarded = Guarded::of(&self.common.home, &self.common.state);
        let may = |entry: &Entry| entry.has(place, true) && !guarded.keeps(&entry.place, place);
        self.common.hands.has_one(app, may)
    }

    /// Whether what is at `place` is something that the desktop goes by.
    pub fn is_guarded(&self, place: &str) -> bool {
        Guarded::of(&self.common.home, &self.common.state).keeps("/", place)
    }

    /// The file at `path` by a path without a link on the way. What `app`
    /// names has none: it was looked up in its hands.
    fn theirs(&self, path: String, app: Option<&App>) -> Result<String, Refused> {
        match (split(&path), app) {
            (Some((folder, name)), None) => Ok(join(&real(folder), name)),
            (_, Some(_)) => match way_of_app(&System, &path, &self.common.home) {
                Err(NoWay::Versions) => Err(Refused::NotYours),
                // The folder of what is put back need not be there.
                _ => Ok(path),
            },
            _ => Ok(path),
        }
    }

    /// Which of the files `found` go to the Trash. The work follows a link
    /// on the way to a file, as a person means it to; an app gets no further
    /// by one than what it was handed.
    fn to_trash(&self, found: Vec<(Found, String)>, mut left: Vec<(String, Refused)>) -> Came {
        let guarded = Guarded::of(&self.common.home, &self.common.state);
        let mut named = Vec::with_capacity(found.len());
        for (found, called) in found {
            let place = found.place();
            let refused = if guarded.holds(&found.entry.place, &place) {
                Some(Refused::NotYours)
            } else {
                way_of_app(&System, &place, &self.common.home).err().map(no_way)
            };
            match refused {
                Some(why) => left.push((called, why)),
                None => named.push((place, called)),
            }
        }
        Came::Trash { named, left }
    }

    fn copy_again(&self, place: &str, left: &mut u64) -> Result<tickets::File, Refused> {
        let from = File::open(place).map_err(|e| Refused::Failed(why(&e)))?;
        self.copy(split(place).map_or("", |(_, name)| name), &from, None, left)
    }

    /// Opens `files`, and removes the copies that no app got.
    fn opened(
        &self,
        files: Vec<Named>,
        with: Option<&With>,
        read_only: bool,
        by: Option<&AppKey>,
    ) -> Result<Opens, Refused> {
        let copies: Vec<Named> = files.iter().filter(|named| named.file.copy).cloned().collect();
        let opens = self.open(files, with, read_only, by);
        let is_left = |named: &str| {
            opens.as_ref().map_or(true, |opens| opens.left.iter().any(|left| left.file == named))
        };
        for Named { named, file } in &copies {
            if is_left(named) {
                remove_copy(&file.place);
            }
        }
        opens
    }

    /// Has the connection that came with `request` served for the app whose
    /// first process is `process`, as `before` docds did before, and gives
    /// what does so until the app is gone.
    pub fn serves(
        &self,
        conn: Conn,
        process: u64,
        before: u32,
        mut request: Request,
    ) -> Option<impl FnOnce() + use<>> {
        let connection = request.beside.pop();
        let failed = |error| Refused::Failed(why(&error));
        let begun = self.bundled.app_of(&[process]).map_err(failed).and_then(|app| {
            let (app, connection) = app.zip(connection).ok_or(Refused::Unknown)?;
            // What a docd before left of the same run is in another folder, and
            // may still be tidied up.
            let store = format!("{}-{:08x}", app.run, System.random());
            let store = Path::new(&self.common.state).join(RUNS).join(store);
            // Numbers that no docd before gave a file.
            let after = u64::from(before) << 40;
            let tree = Tree::new(self.common.clone(), app.clone(), store, after).map_err(failed)?;
            Ok((app, tree, connection))
        });
        let (app, tree, connection) = match begun {
            Ok(begun) => begun,
            Err(why) => {
                request.answer(Answer::Refused(why));
                return None;
            }
        };
        let Common { hands, runners, .. } = self.common.clone();
        runners.begins(&app, (conn, request.id), Arc::clone(&request.outbox));
        let begins = if before == 0 { Begins::New } else { Begins::Going };
        Some(move || {
            if let Err(why) = serve(tree, connection, begins) {
                report(&format!("the files of {}: {why}", app.key.id));
            }
            runners.ended(app.run);
            hands.ended(app.run).iter().for_each(|place| remove_copy(place));
        })
    }

    // Versions.

    fn tell_versions(&self, file: &str, request: &Request) {
        let (rows, none) = match self.versions.list(file, request.who.app().is_some()) {
            Ok(listed) => listed,
            Err(why) => return request.answer(Answer::Refused(why)),
        };
        let rows: Vec<Version> = rows.iter().map(Row::version).collect();
        let mut groups = grouped(rows, |_| 200).into_iter().peekable();
        loop {
            let rows = groups.next().unwrap_or_default();
            let more = groups.peek().is_some();
            let versions = Versions { rows: Group { rows, more }, none: none.clone() };
            if !request.put(Answer::Versions(versions), Vec::new()) || !more {
                break;
            }
        }
    }

    // Moves.

    /// Sees whether a file can have the place that it is to have, and has
    /// nobody change it from then on. What `app` may no more have moved since
    /// it asked is not moved. That a name is taken in the next moment is the
    /// job's to find out.
    fn may_move(&self, moves: Moves, app: Option<&App>) -> Result<Moves, Refused> {
        self.is_free(&moves, app)?;
        if !self.common.hands.begin_move(&moves.from) {
            return Err(Refused::Busy);
        }
        // What was changed until then may have made it another file.
        let is_free = self.is_free(&moves, app);
        if is_free.is_err() {
            self.common.hands.is_moved(&moves.from, None);
        }
        is_free.map(|()| moves)
    }

    /// Whether `app`, if it is one, may have a file moved from or to `place`:
    /// it has it to be changed, and what the desktop goes by keeps its name
    /// and its place ([`Guarded`]).
    fn may_have_moved(&self, app: Option<&App>, place: &str) -> Result<(), Refused> {
        let Some(app) = app else { return Ok(()) };
        let guarded = Guarded::of(&self.common.home, &self.common.state);
        let folder = split(place).map(|(folder, _)| folder);
        let is_its = |entry: &Entry| {
            // A file that it was handed by itself can get another name there.
            let its = split(&entry.place).filter(|_| !entry.folder).map(|(folder, _)| folder);
            let has = entry.has(place, true) || entry.change && its.is_some() && its == folder;
            has && !guarded.holds(&entry.place, place)
        };
        if self.common.hands.has_one(&app.key, is_its) { Ok(()) } else { Err(Refused::NotYours) }
    }

    /// Whether nothing is in the way of `moves`, which `app` asks for.
    fn is_free(&self, moves: &Moves, app: Option<&App>) -> Result<(), Refused> {
        self.may_have_moved(app, &moves.from)?;
        self.may_have_moved(app, &moves.to)?;
        let failed = |error: std::io::Error| Refused::Failed(why(&error));
        let facts = |path: &str| {
            let (folder, name) = split(path).ok_or(Refused::Failed(Why::Name))?;
            let folder = reach(&System, folder).map_err(failed)?;
            System.facts(&folder, name).map_err(failed)
        };
        let file = facts(&moves.from)?.ok_or(Refused::Failed(Why::Missing))?;
        if file.kind != Kind::File {
            return Err(Refused::NotAllowed);
        }
        if let Some(there) = facts(&moves.to)? {
            // On some drives a name with other capitals is the same name.
            let is_it = there.id() == file.id() && names::is_same(&moves.from, &moves.to);
            if !is_it {
                return Err(Refused::Failed(Why::Taken));
            }
        }
        Ok(())
    }

    /// Has the file put back that was at `place`.
    fn thrown_away(&self, place: String, app: Option<&App>) -> Result<Moves, Refused> {
        self.may_have_moved(app, &place)?;
        let moves = Moves { from: self.in_trash(&place)?, to: place, back: true };
        if self.common.hands.begin_move(&moves.from) { Ok(moves) } else { Err(Refused::Busy) }
    }

    /// Where the file is in the Trash that was at `place`: the one that went
    /// there last, if there are several.
    fn in_trash(&self, place: &str) -> Result<String, Refused> {
        let is_there = split(place).is_some_and(|(folder, name)| {
            let folder = reach(&System, folder);
            folder.and_then(|folder| System.facts(&folder, name)).is_ok_and(|there| there.is_some())
        });
        if is_there {
            return Err(Refused::Failed(Why::Taken));
        }
        let person = Person { uid: sysapi::process::uid(), home: self.common.home.clone() };
        let mut last: Option<((Option<String>, Moment), String)> = None;
        bins::trashed(&System, &bins::all(&System, &person), |trashed, seen| {
            let when = (trashed.when, seen.changed);
            let is_it = trashed.from.as_deref() == Some(place) && !trashed.folder;
            if is_it && last.as_ref().is_none_or(|(last, _)| when > *last) {
                last = Some((when, trashed.at));
            }
        });
        last.map(|(_, at)| at).ok_or(Refused::Failed(Why::Missing))
    }

    fn tell_recent(&self, since: Option<Moment>, request: &Request) {
        let rows = self.common.recents.since(since, (self.common.now)());
        let mut groups = grouped(rows, |recent| recent.path.len()).into_iter().peekable();
        loop {
            let rows = groups.next().unwrap_or_default();
            let more = groups.peek().is_some();
            let is_heard = request.put(Answer::Recent(Group { rows, more }), Vec::new());
            if !is_heard || !more {
                break;
            }
        }
    }
}

/// What a chooser for `how` hands over.
fn wants(how: &How) -> Wants {
    match how {
        How::One | How::Many => Wants::Files,
        How::Folder | How::FolderToRead | How::FolderInPlace => Wants::Folder,
        How::Save(_) => Wants::Place,
    }
}

/// The file at `path`, which the person chose for `how`.
fn chosen_file(how: &How, path: &str) -> tickets::File {
    tickets::File { place: real(path), change: *how != How::FolderToRead, copy: false }
}

/// What an app is told of a file to which it has no way.
fn no_way(why: NoWay) -> Refused {
    match why {
        NoWay::Versions => Refused::NotYours,
        NoWay::Failed(error) => Refused::Failed(self::why(&error)),
    }
}

/// What `settings` say to an app.
fn chosen(settings: &Documents) -> apps::Settings {
    apps::Settings {
        saves: match settings.saving.how {
            documents::How::ByItself => apps::Saves::ByItself,
            documents::How::WhenAsked => apps::Saves::WhenAsked,
        },
        when_leaving: settings.saving.when_leaving,
        paper: settings.paper.map(|paper| match paper {
            documents::Paper::Letter => apps::Paper::Letter,
            documents::Paper::A4 => apps::Paper::A4,
        }),
    }
}

/// A descriptor that came with a request, as a file whose content is kept.
fn content(beside: OwnedFd) -> Result<File, Refused> {
    let file = File::from(beside);
    let facts = System.facts_of(Held::File(&file));
    let facts = facts.map_err(|error| Refused::Failed(why(&error)))?;
    if facts.kind == Kind::File { Ok(file) } else { Err(Refused::Failed(Why::Special)) }
}

/// `files` by paths without a link on the way.
fn really(files: Vec<Named>) -> Result<Vec<Named>, Refused> {
    let really = |Named { named, file }: Named| {
        let place = real(&file.place);
        Ok(Named { named, file: tickets::File { place, ..file } })
    };
    files.into_iter().map(really).collect()
}

#[cfg(test)]
mod tests;
