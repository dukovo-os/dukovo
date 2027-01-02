// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs ask about files in the hands of apps, and the choosers and
//! tickets by which files get there (ADRs 1221, 1225, 1226 and 1227).
//!
//! Whether a program may ask a thing at all was settled before
//! ([`Who::may`]). Here an app's paths are looked up in its own list
//! ([`Hands`]), so that from here on there are real paths only, and none that
//! the app does not have. What it names that it does not have is
//! [`Refused::NotYours`], whether or not it is there.
//!
//! **A chooser** is a request of the program that asks and one of the window
//! that shows it. The desktop starts the window, and has
//! [`STARTS_WITHIN`] to; either side ends it by closing its request or by
//! going away, and nothing was chosen then. What the person chose is looked
//! at before the window hears that it was taken, so that they can choose
//! again if it cannot be handed over. A sign-in goes the same way
//! (`sign_ins`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use file_work::apps::{
    self, Ask, Asker as By, Choose, Choosing, FILES_MAX, How, KINDS_MAX, Kind, Manage,
    NotOpenedWhy, OPEN_AT_ONCE, Offer, Offered, Opens, Refused, Sender, Step,
};
use file_work::ask::{Answer, End, Refusal};
use file_work::links;
use file_work::places::{Keeper, keeper};
use file_work::plan::{Act, Item, Seen};
use file_work::said::{Group, Why};
use file_work::versions::{Draft, Drafted};
use file_work::{is_in, is_plain, split};
use manifest::unseen::seen;

use super::moves::Moving;
use super::sign_ins::SignIns;
use super::{Does, Service};
use crate::desk::{Conn, Open};
use crate::documents::Common;
use crate::handing::Given;
use crate::hands::{Entry, Found};
use crate::jobs::For;
use crate::opening::{LinkGoes, Named};
use crate::sent::Links;
use crate::tasks::{Came, Source, Task};
use crate::tickets::{File, Tickets};
use crate::who::{App, AppKey, Who};

/// How long the desktop has to show a chooser that it was told to start.
pub(super) const STARTS_WITHIN: Duration = Duration::from_secs(10);

/// How long after a file was shown in its folder an app has no other shown:
/// each opens a window over the person's work.
pub(super) const SHOWS_EVERY: Duration = Duration::from_secs(2);

/// How long after an app sent a link or had files opened it does neither
/// again: each starts an app.
pub(super) const LINKS_EVERY: Duration = Duration::from_secs(1);

/// How many choosers one app has at the most, or one program outside a
/// sandbox.
const CHOOSERS_MAX: usize = 8;

/// The most characters of what a program calls a window or a kind of file.
const WORDS_MAX: usize = 200;

/// The longest name of a file, an ending or an app, in bytes.
const NAME_MAX: usize = 255;

/// The most characters of the name of a client that an app sends a link for.
const CLIENT_MAX: usize = 100;

/// The longest name the window server gives a window.
pub(super) const WINDOW_MAX: usize = 128;

/// A request: the connection and its number there.
pub(super) type Asker = (Conn, u32);

/// A chooser that was asked for.
#[derive(Debug)]
pub(super) struct Chooser {
    asker: Asker,
    /// What was asked for, with the real path of its folder.
    pub(super) choose: Choose,
    /// The request of the window that shows it, once that is there.
    window: Option<Asker>,
    /// What became of a folder in place since the person chose it.
    in_place: Attaching,
    /// Until when it has to be there.
    until: Duration,
}

/// How far a folder in place is on its way into an app's view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Attaching {
    /// None is, or it can be given up: the person who closes the chooser has
    /// chosen nothing.
    #[default]
    No,
    /// The runner attaches it, and the app has it once that is done, also if
    /// the window goes meanwhile.
    Now,
    /// The same, and the window went.
    Alone,
}

/// Files that a program moves to the Trash.
#[derive(Debug)]
pub(super) struct Trashing {
    /// Each real path, and what the program calls it.
    named: Vec<(String, String)>,
    /// What it may not.
    left: Vec<(String, Refused)>,
    /// Whether the program sees where the files are.
    is_outside: bool,
}

/// What there is of all this.
#[derive(Debug)]
pub(super) struct Apps {
    pub(super) common: Common,
    tickets: Tickets,
    pub(super) choosers: BTreeMap<u64, Chooser>,
    pub(super) sign_ins: SignIns,
    /// The number of the last one.
    pub(super) last: u64,
    /// What each app had shown in its folder within [`SHOWS_EVERY`], and
    /// when.
    shown: BTreeMap<AppKey, (String, Duration)>,
    /// When each app last sent a link or had files opened.
    linked: BTreeMap<AppKey, Duration>,
    /// Who sent the links that are on their way.
    sent: Links,
    /// The programs that said they are the desktop. The last of them is.
    pub(super) desktops: Vec<Asker>,
    /// The other windows that show the files used lately.
    followers: Vec<Asker>,
    pub(super) trashes: BTreeMap<Asker, Trashing>,
    /// The files that are to be moved, once a thread saw that they can be.
    pub(super) to_move: BTreeMap<Asker, Moving>,
    /// Those that jobs move, by the jobs.
    pub(super) moves: BTreeMap<u64, Moving>,
}

/// Why a request is not done.
pub(super) enum Not {
    /// It makes no sense.
    Sense(Refusal),
    /// What the program is told.
    Refused(Refused),
}

impl From<Refusal> for Not {
    fn from(why: Refusal) -> Not {
        Not::Sense(why)
    }
}

impl From<Refused> for Not {
    fn from(why: Refused) -> Not {
        Not::Refused(why)
    }
}

impl Apps {
    pub(super) fn new(common: Common) -> Apps {
        Apps {
            common,
            tickets: Tickets::default(),
            choosers: BTreeMap::new(),
            sign_ins: SignIns::default(),
            last: 0,
            shown: BTreeMap::new(),
            linked: BTreeMap::new(),
            sent: Links::default(),
            desktops: Vec::new(),
            followers: Vec::new(),
            trashes: BTreeMap::new(),
            to_move: BTreeMap::new(),
            moves: BTreeMap::new(),
        }
    }

    /// When time matters next.
    pub(super) fn next_tick(&self) -> Option<Duration> {
        let waits = self.choosers.values().filter(|chooser| chooser.window.is_none());
        let waits = waits.map(|chooser| chooser.until);
        waits.chain(self.sign_ins.next_tick()).chain(self.tickets.next()).min()
    }

    /// The file an app names, if it has it and is shown it.
    pub(super) fn found(&self, who: &Who, path: &str) -> Result<Found, Refused> {
        let found = who.app().and_then(|app| self.common.hands.find(&app.key, path));
        found.filter(|found| self.is_shown(found)).ok_or(Refused::NotYours)
    }

    /// Whether the app that has `found` is shown it.
    fn is_shown(&self, found: &Found) -> bool {
        found.beneath.is_empty() || !self.common.is_hidden(&found.entry, &found.place())
    }

    /// The real path of the file into which a program has a text put by an
    /// administrator. An app's is one that is in its hands to be changed,
    /// itself or in a folder, and none that is kept from it there. A program
    /// outside a sandbox names any path, as it does for work.
    fn writable(&self, who: &Who, path: &str) -> Result<String, Not> {
        if who.app().is_none() {
            return Ok(self.file(who, path)?.place);
        }
        let found = self.found(who, path)?;
        if !found.entry.change || found.entry.copy {
            return Err(Refused::NotYours.into());
        }
        Ok(found.place())
    }

    /// The file a program names.
    fn file(&self, who: &Who, path: &str) -> Result<File, Not> {
        if who.app().is_some() {
            let found = self.found(who, path)?;
            let place = found.place();
            return Ok(File { place, change: found.entry.change, copy: found.entry.copy });
        }
        // A program of the person's gets at it with its own rights as well.
        let place = is_plain(path).then(|| path.to_owned()).ok_or(Refusal::Words)?;
        Ok(File { place, change: true, copy: false })
    }

    /// The folder that a chooser begins in for the one that a program names,
    /// or for the file. None for a copy, which is in no folder of the
    /// person's.
    fn begins_in(&self, who: &Who, path: &str) -> Result<Option<String>, Not> {
        // An app knows by their paths the folders that every home has.
        if keeper(path, &self.common.home) == Some(Keeper::HomeFolder) {
            return Ok(Some(path.to_owned()));
        }
        if who.app().is_none() {
            return Ok(Some(self.file(who, path)?.place));
        }
        let found = self.found(who, path)?;
        let place = found.place();
        Ok(match found.entry {
            Entry { copy: true, .. } => None,
            Entry { folder: true, .. } => Some(place),
            _ => split(&place).map(|(folder, _)| folder.to_owned()),
        })
    }

    /// The place of a document that a program names, to know of its earlier
    /// versions. An app that may only read it does not learn what was in it
    /// before.
    fn document(&self, who: &Who, path: &str) -> Result<String, Not> {
        let File { place, change, copy } = self.file(who, path)?;
        match change {
            true if !copy => Ok(place),
            true => Err(Refused::NotAllowed.into()),
            false => Err(Refused::NotYours.into()),
        }
    }

    /// Whether `app`, if it is one, has the file at `place` shown in its
    /// folder at `tick`, or that was just done.
    fn may_show(
        &mut self,
        app: Option<&AppKey>,
        place: &str,
        tick: Duration,
    ) -> Result<bool, Refused> {
        let Some(app) = app else { return Ok(true) };
        self.shown.retain(|_, (_, at)| tick.saturating_sub(*at) < SHOWS_EVERY);
        match self.shown.get(app) {
            Some((last, _)) if last == place => Ok(false),
            Some(_) => Err(Refused::Busy),
            None => {
                self.shown.insert(app.clone(), (place.to_owned(), tick));
                Ok(true)
            }
        }
    }

    /// Notes that `app`, if it is one, has another app started at `tick`.
    fn starts_another(&mut self, app: Option<&AppKey>, tick: Duration) -> Result<(), Refused> {
        let Some(app) = app else { return Ok(()) };
        self.linked.retain(|_, at| tick.saturating_sub(*at) < LINKS_EVERY);
        if self.linked.contains_key(app) {
            return Err(Refused::Busy);
        }
        self.linked.insert(app.clone(), tick);
        Ok(())
    }

    fn named(&self, who: &Who, files: Vec<String>) -> Result<Vec<Named>, Not> {
        let named = |named: String| Ok(Named { file: self.file(who, &named)?, named });
        files.into_iter().map(named).collect()
    }
}

impl Service {
    /// Does what a program asks that a confined app can ask too.
    pub(super) fn ask_app(&mut self, conn: Conn, id: u32, ask: Ask) -> Result<(), Refusal> {
        let Some(desk) = self.desks.get(&conn) else { return Ok(()) };
        let who = desk.who.clone();
        let asked = self.asked((conn, id), &who, ask);
        self.or_refused((conn, id), asked)
    }

    /// Does what only a program outside a sandbox can ask.
    pub(super) fn manage(&mut self, conn: Conn, id: u32, ask: Manage) -> Result<(), Refusal> {
        let managed = self.managed((conn, id), ask);
        self.or_refused((conn, id), managed)
    }

    fn or_refused(&mut self, asker: Asker, done: Result<(), Not>) -> Result<(), Refusal> {
        match done {
            Ok(()) => Ok(()),
            Err(Not::Sense(why)) => Err(why),
            Err(Not::Refused(why)) => {
                self.tell_app(asker, apps::Answer::Refused(why));
                Ok(())
            }
        }
    }

    pub(super) fn tell_app(&mut self, (conn, id): Asker, answer: apps::Answer) {
        self.answer(conn, id, Answer::App(answer));
    }

    /// Has a thread do `task` for the request `asker`, which is over by it.
    pub(super) fn task(&mut self, asker: Asker, task: Task) -> Result<(), Not> {
        self.open(asker.0, asker.1, Open::Looks)?;
        self.does.push(Does::Task { conn: asker.0, id: asker.1, task });
        Ok(())
    }

    fn asked(&mut self, asker: Asker, who: &Who, ask: Ask) -> Result<(), Not> {
        let count = match &ask {
            Ask::Offer(offer) => offer.files.len(),
            Ask::Again { files } | Ask::Trash { files } | Ask::LetGo { files } => files.len(),
            Ask::Open { files, .. } if who.app().is_some() && files.len() > OPEN_AT_ONCE => {
                return Err(Refused::TooMany.into());
            }
            Ask::Open { files, .. } => files.len(),
            Ask::Choose(_)
            | Ask::SignIn(_)
            | Ask::Take { .. }
            | Ask::Link { .. }
            | Ask::SentBy { .. }
            | Ask::Page { .. }
            | Ask::Show { .. }
            | Ask::Held
            | Ask::Wish
            | Ask::Keep { .. }
            | Ask::Versions { .. }
            | Ask::Version { .. }
            | Ask::Move { .. }
            | Ask::PutBack { .. }
            | Ask::InTrash { .. }
            | Ask::Watch { .. }
            | Ask::Settings
            | Ask::GitSettings
            | Ask::Write { .. }
            | Ask::Unwrite { .. }
            | Ask::Check(_)
            // No draft is something to say as well.
            | Ask::Drafts { .. } => 1,
        };
        if count > FILES_MAX {
            return Err(Refused::TooMany.into());
        }
        if count == 0 {
            return Err(Refusal::Words.into());
        }
        match ask {
            Ask::Choose(choose) => self.choose(asker, who, choose),
            Ask::Offer(offer) => self.offer(asker, who, offer),
            Ask::Take { ticket, change } => {
                let files = self.apps.tickets.take(&ticket, self.now.tick);
                let files = files.ok_or(Refused::NoTicket)?.into_iter();
                // A copy is whoever's who brings the ticket.
                let files =
                    files.map(|file| File { change: file.copy || file.change && change, ..file });
                self.task(asker, Task::Give(files.collect()))
            }
            Ask::Again { files } => self.hand_again(asker, who, &files),
            Ask::Open { files, press } => {
                if self.apps.desktops.is_empty() {
                    return Err(Refused::NoDesktop.into());
                }
                let files = self.apps.named(who, files)?;
                self.apps.starts_another(who.app().map(|app| &app.key), self.now.tick)?;
                let desktop = Some(by(who, press));
                self.task(
                    asker,
                    Task::Open { files, with: None, read_only: false, desktop, by: None },
                )
            }
            Ask::Link { link, press, client } => self.link(asker, who, link, press, client),
            Ask::Page { page, press } => self.page(asker, who, &page, press),
            Ask::SentBy { sent } => {
                let app = who.app().map(|app| app.key.id.as_str());
                let sender = self.apps.sent.sender(&sent, app, self.now.tick);
                self.tell_app(asker, apps::Answer::SentBy(sender.ok_or(Refused::NoTicket)?));
                Ok(())
            }
            Ask::Show { file, press } => self.shows(asker, who, &file, press),
            Ask::Trash { files } => self.trash(asker, who, files),
            Ask::Held => {
                // A program outside a sandbox has nothing in its hands: it
                // gets at all there is.
                let hands = &self.apps.common.hands;
                let held = who.app().map(|app| hands.held_by(&app.key));
                self.tell_held(asker, held.unwrap_or_default());
                Ok(())
            }
            Ask::LetGo { files } => {
                let mut copies = Vec::new();
                if let Some(app) = who.app() {
                    for file in files {
                        let found = self.apps.common.hands.find_listed(&app.key, &file);
                        if let Some(found) = found.filter(|found| found.beneath.is_empty()) {
                            let entry = self.apps.common.hands.let_go(&app.key, found.number);
                            copies.extend(entry.filter(|e| e.copy).map(|entry| entry.place));
                        }
                    }
                }
                self.drop_copies(copies);
                self.tell_app(asker, apps::Answer::Ok);
                Ok(())
            }
            Ask::SignIn(sign_in) => self.sign_in(asker, who, sign_in),
            // Whether it may is asked anew on the thread that reads.
            Ask::GitSettings => match who.app() {
                Some(app) => self.task(asker, Task::GitSettings(app.run)),
                None => Err(Refused::NotAllowed.into()),
            },
            Ask::Wish => match who.app() {
                Some(app) => self.task(asker, Task::Wish(app.run)),
                None => Err(Refused::NotAllowed.into()),
            },
            Ask::Keep { file, why, beside, app } => {
                let app = whose(who, app)?.id;
                let file = self.apps.document(who, &file)?;
                self.task(asker, Task::Keep { file, app, why, beside })
            }
            Ask::Versions { file } => {
                let file = self.apps.document(who, &file)?;
                self.task(asker, Task::Versions(file))
            }
            Ask::Version { file, id } => {
                let file = self.apps.document(who, &file)?;
                self.task(asker, Task::Version { file, id })
            }
            Ask::Move { file, name, folder } => self.moves(asker, who, &file, name, folder),
            Ask::PutBack { file } => self.puts_back(asker, who, &file),
            Ask::InTrash { file } => {
                let file = self.apps.document(who, &file)?;
                self.task(asker, Task::InTrash(file))
            }
            Ask::Watch { file } => {
                // A program outside a sandbox hears of its files itself.
                who.app().ok_or(Refused::NotAllowed)?;
                let place = self.apps.found(who, &file)?.place();
                let (conn, id) = asker;
                self.open(conn, id, Open::Watches)?;
                self.does.push(Does::Watch { conn, id, file, place });
                Ok(())
            }
            Ask::Drafts { drafts, app } => {
                let key = whose(who, app)?;
                let drafts = drafts.into_iter().map(shown).collect::<Option<Vec<Draft>>>();
                let dropped = self.apps.common.drafts.set(&key, drafts.ok_or(Refusal::Words)?);
                self.tell_app(asker, apps::Answer::Dropped(dropped));
                Ok(())
            }
            Ask::Settings => self.task(asker, Task::Settings),
            Ask::Write { file, hash } => {
                let place = self.apps.writable(who, &file)?;
                self.task(asker, Task::Write { place, was: hash })
            }
            Ask::Unwrite { act } => self.task(asker, Task::Unwrite(act)),
            Ask::Check(check) => self.task(asker, Task::Mistakes(check)),
        }
    }

    fn managed(&mut self, asker: Asker, ask: Manage) -> Result<(), Not> {
        let are_plain = |files: &[String]| {
            let sound = files.iter().all(|file| is_plain(file));
            if files.len() > FILES_MAX {
                Err(Not::from(Refused::TooMany))
            } else if sound {
                Ok(())
            } else {
                Err(Not::from(Refusal::Words))
            }
        };
        match ask {
            Manage::Open(apps::Open { files, with, read_only, by }) => {
                are_plain(&files)?;
                let files = self.apps.named(&Who::Person(0), files)?;
                self.task(asker, Task::Open { files, with, read_only, desktop: None, by })
            }
            Manage::Openers { file } => {
                are_plain(std::slice::from_ref(&file))?;
                self.task(asker, Task::Openers(file))
            }
            Manage::Held { app } => {
                let is_of = |id: &str| app.as_deref().is_none_or(|app| app == id);
                self.tell_held(asker, self.apps.common.hands.held(|of| is_of(&of.id)));
                Ok(())
            }
            Manage::TakeBack { app, files } => {
                are_plain(&files)?;
                self.open(asker.0, asker.1, Open::Looks)?;
                // Files are out of its hands at once. The answer says that
                // they stay so.
                let hands = &self.apps.common.hands;
                let folders = hands.take_back(&app, &files);
                if folders.is_empty() {
                    hands.tell_written(&app, asker);
                } else {
                    // Nobody is told that they are before the runs of the app
                    // that have them ended.
                    let task = Task::TakeBack { app, folders };
                    self.does.push(Does::Task { conn: asker.0, id: asker.1, task });
                }
                Ok(())
            }
            Manage::Recent { since } => self.task(asker, Task::Recent(since)),
            Manage::Recents => {
                self.open(asker.0, asker.1, Open::Recents)?;
                self.apps.followers.push(asker);
                self.tell_app(asker, apps::Answer::Recents);
                Ok(())
            }
            Manage::Forget { files } => {
                are_plain(&files)?;
                self.task(asker, Task::Forget(files))
            }
            Manage::Desktop => {
                self.open(asker.0, asker.1, Open::Desktop)?;
                self.apps.desktops.push(asker);
                self.tell_app(asker, apps::Answer::Recents);
                Ok(())
            }
            Manage::Pressed { sent, to } => {
                if let Some(to) = to {
                    self.apps.sent.goes_to(&sent, &to);
                }
                self.apps.sent.pressed(&sent);
                self.tell_app(asker, apps::Answer::Ok);
                Ok(())
            }
            Manage::Choosing { chooser } => self.choosing(asker, chooser),
            Manage::Signing { sign_in } => self.signing(asker, sign_in),
            Manage::SignedIn { sign_in, address } => self.signed_in(asker, sign_in, address),
            Manage::MayChoose { chooser, folder } => {
                are_plain(std::slice::from_ref(&folder))?;
                match self.works_in_place(asker, chooser)? {
                    Some(app) => {
                        let step = Step::Look;
                        self.task(asker, Task::InPlace { chooser, app, folder, step })?;
                    }
                    None => self.tell_app(asker, apps::Answer::Ok),
                }
                Ok(())
            }
            Manage::InPlace { number, refused } => {
                let said = refused.map_or(Ok(()), Err);
                self.apps.common.runners.said(asker.0, number, said);
                Ok(())
            }
            Manage::WorksIn { folder } => {
                let Common { hands, runners, .. } = &self.apps.common;
                if let Some((key, run)) = runners.at(asker.0)
                    && !hands.still_works_in(&key, run, &folder)
                {
                    runners.ends_for(run, &folder);
                }
                Ok(())
            }
            Manage::Along { chooser, files } => {
                are_plain(&files)?;
                let of = self.apps.choosers.get(&chooser).ok_or(Refused::NotYours)?;
                let of = self.desks.get(&of.asker.0).and_then(|desk| desk.who.app());
                match of.map(|app| app.key.clone()) {
                    Some(key) => self.task(asker, Task::Along(key, files))?,
                    None => self.tell_app(asker, apps::Answer::Along(Vec::new())),
                }
                Ok(())
            }
            Manage::Chosen { chooser, files, over } => {
                are_plain(&files)?;
                self.chosen(asker, chooser, files, over)
            }
            Manage::Documents { process, before } => {
                self.open(asker.0, asker.1, Open::Looks)?;
                let (conn, id) = asker;
                self.does.push(Does::Documents { conn, id, process, before });
                Ok(())
            }
            Manage::VersionsUse => self.task(asker, Task::VersionsUse),
            Manage::ClearVersions { app } => self.task(asker, Task::ClearVersions(app)),
            Manage::Drafts => {
                let size = |one: &Drafted| {
                    let Draft { id, title, detail, .. } = &one.draft;
                    100 + one.app.len() + id.len() + title.len() + detail.len()
                };
                let answer = |group| Answer::App(apps::Answer::Drafts(group));
                self.answer_rows(asker.0, asker.1, self.apps.common.drafts.all(), size, answer);
                Ok(())
            }
            Manage::DropDraft { app, key, id } => {
                self.apps.common.drafts.drop_one(&app, key.as_deref(), &id);
                self.tell_app(asker, apps::Answer::Ok);
                Ok(())
            }
        }
    }

    fn tell_held(&mut self, (conn, id): Asker, held: Vec<apps::Held>) {
        let size = |held: &apps::Held| held.path.len() + held.place.len() + held.app.len();
        let answer = |group| Answer::App(apps::Answer::Held(group));
        self.answer_rows(conn, id, held, size, answer);
    }

    fn drop_copies(&mut self, copies: Vec<String>) {
        if !copies.is_empty() {
            self.does.push(Does::DropCopies(copies));
        }
    }

    /// Goes on with what a thread did for a request.
    pub(super) fn came(&mut self, conn: Conn, id: u32, came: Came) {
        let asker = (conn, id);
        let answer = match came {
            Came::Made(Ok(files)) => self.give_ticket(asker, files),
            Came::Opens(Ok(opens)) => self.start_apps(opens),
            Came::Link(Ok(goes)) => match self.apps.desktops.last() {
                Some(&desktop) => {
                    let goes = match goes {
                        LinkGoes::To(start) => {
                            let sent = start.asked.as_ref().and_then(|by| by.sent.as_deref());
                            if let Some(sent) = sent {
                                self.apps.sent.goes_to(sent, &start.with);
                            }
                            apps::Answer::Start(start)
                        }
                        LinkGoes::ToOneOf(which) => apps::Answer::Which(which),
                    };
                    self.tell_app(desktop, goes);
                    apps::Answer::Ok
                }
                None => apps::Answer::Refused(Refused::NoDesktop),
            },
            Came::Moves(moves) => return self.may_move(asker, moves),
            Came::TakenBack(Ok(())) => apps::Answer::Ok,
            Came::SignIn(Ok(sign_in)) => return self.begin_sign_in(asker, sign_in),
            Came::Checked { chooser, files: Ok(files) } => self.hand_chosen(asker, chooser, files),
            Came::InPlace { chooser, folder, step: Step::Search, done: Ok(()) } => {
                self.close(conn, id);
                return self.attach(asker, chooser, folder);
            }
            Came::InPlace { chooser, folder, step: Step::Attach, done } => {
                self.is_attached(chooser, folder, done)
            }
            Came::InPlace { done, .. } => {
                done.map_or_else(apps::Answer::Refused, |()| apps::Answer::Ok)
            }
            Came::OutOfReach { app, folders, done: true } => {
                self.apps.common.hands.is_out_of_reach(&app, &folders);
                return self.apps.common.hands.tell_written(&app, asker);
            }
            // It is on the list until the app has ended after all.
            Came::OutOfReach { done: false, .. } => apps::Answer::Refused(Refused::StillRuns),
            Came::Trash { named, left } => {
                // The work waits under the same number.
                self.close(conn, id);
                let begun = self.has_room().map_err(Not::from);
                let begun = begun.and_then(|()| self.begin_trash(asker, named, left));
                if let Err(why) = self.or_refused(asker, begun) {
                    self.tell_app(asker, apps::Answer::Refused(refused_for(&why)));
                }
                return;
            }
            Came::Made(Err(why))
            | Came::Opens(Err(why))
            | Came::TakenBack(Err(why))
            | Came::SignIn(Err(why))
            | Came::Link(Err(why))
            | Came::Checked { files: Err(why), .. } => apps::Answer::Refused(why),
        };
        self.tell_app(asker, answer);
        self.close(conn, id);
    }

    // Files.

    fn offer(&mut self, asker: Asker, who: &Who, offer: Offer) -> Result<(), Not> {
        if !self.apps.tickets.has_room(who.app().map(|app| &app.key)) {
            return Err(Refused::TooMany.into());
        }
        let source = |offered| match offered {
            Offered::Made(name) => Ok(Source::Made(name)),
            Offered::At(path) => {
                let file = self.apps.file(who, &path)?;
                Ok(if file.copy {
                    Source::Copy(file.place)
                } else {
                    Source::At(File { change: file.change && offer.change, ..file })
                })
            }
        };
        let sources: Result<Vec<Source>, Not> = offer.files.into_iter().map(source).collect();
        self.task(asker, Task::Make(sources?))
    }

    fn give_ticket(&mut self, (conn, _): Asker, files: Vec<File>) -> apps::Answer {
        let copies: Vec<String> =
            files.iter().filter(|file| file.copy).map(|file| file.place.clone()).collect();
        let refused = match self.desks.get(&conn) {
            None => Refused::NoTicket,
            Some(desk) => {
                let whose = desk.who.app().map(|app| &app.key);
                match self.apps.tickets.give(whose, files, self.now.tick) {
                    Ok(Some(ticket)) => return apps::Answer::Ticket(ticket),
                    Ok(None) => Refused::TooMany,
                    Err(why) => Refused::Failed(Why::Other(why.to_string())),
                }
            }
        };
        self.drop_copies(copies);
        apps::Answer::Refused(refused)
    }

    fn hand_again(&mut self, asker: Asker, who: &Who, files: &[String]) -> Result<(), Not> {
        let Some(app) = who.app() else {
            let files = files.iter().map(|file| self.apps.file(who, file));
            let files = files.collect::<Result<Vec<File>, Not>>()?;
            return self.task(asker, Task::Give(files));
        };
        let hands = &self.apps.common.hands;
        let found = files.iter().map(|file| {
            let found = hands.find_listed(&app.key, file);
            found.filter(|found| self.apps.is_shown(found)).ok_or(Refused::NotYours)
        });
        let found = found.collect::<Result<Vec<Found>, Refused>>()?;
        let given = found.into_iter().filter_map(|Found { number, entry, beneath }| {
            let used = hands.use_again(app, number, self.now.wall)?;
            let entry = Entry { used: used.used, ..entry };
            Some(Given::of(Some(number), entry, beneath, true))
        });
        let given = given.collect();
        self.task(asker, Task::Again(given))
    }

    /// The files used lately are others: the desktop has them in its menus.
    pub(super) fn tell_recents(&mut self) {
        let shown = self.apps.desktops.last().into_iter().chain(&self.apps.followers);
        for asker in shown.copied().collect::<Vec<_>>() {
            self.tell_app(asker, apps::Answer::Recents);
        }
    }

    /// Has the desktop start the apps, and says what was not opened.
    fn start_apps(&mut self, opens: Opens) -> apps::Answer {
        let Some(&desktop) = self.apps.desktops.last() else {
            return apps::Answer::Refused(Refused::NoDesktop);
        };
        for start in opens.starts {
            self.tell_app(desktop, apps::Answer::Start(start));
        }
        let left = opens.left.into_iter().map(|left| {
            let why = match left.why {
                NotOpenedWhy::NoApp(_) => Refused::NoApp,
                NotOpenedWhy::Acts(_) => Refused::NotAllowed,
                NotOpenedWhy::Asks => Refused::NotYours,
                NotOpenedWhy::Failed(why) => Refused::Failed(why),
            };
            (left.file, why)
        });
        apps::Answer::Left(left.collect())
    }

    /// Has the app that opens its scheme started with `link`, which goes by
    /// the token `press` or for `client`.
    fn link(
        &mut self,
        asker: Asker,
        who: &Who,
        link: String,
        press: Option<String>,
        client: Option<String>,
    ) -> Result<(), Not> {
        let scheme = links::sendable(&link).ok_or(Refused::NotAllowed)?;
        if self.apps.desktops.is_empty() {
            return Err(Refused::NoDesktop.into());
        }
        self.apps.starts_another(who.app().map(|app| &app.key), self.now.tick)?;
        // What is left of the name when nothing of it shows is no name, and
        // the link is a client's all the same.
        let client = client.map(|name| seen(&name).chars().take(CLIENT_MAX).collect::<String>());
        let press = press.filter(|_| client.is_none());
        let by = by(who, press);
        let sender = Sender { app: by.app.clone(), client, pressed: false };
        let sent = self.apps.sent.sends(sender, self.now.tick);
        let sent = sent.map_err(|why| Refused::Failed(Why::Other(why.to_string())))?;
        self.task(asker, Task::Link { link, scheme, asked: By { sent: Some(sent), ..by } })
    }

    /// Has the desktop start what shows `page`. What a confined app may
    /// send is what links may: one a second, and only from in front.
    fn page(
        &mut self,
        asker: Asker,
        who: &Who,
        page: &apps::Page,
        press: Option<String>,
    ) -> Result<(), Not> {
        let (app, words) = page.shown_by().ok_or(Refused::NotAllowed)?;
        let &desktop = self.apps.desktops.last().ok_or(Refused::NoDesktop)?;
        self.apps.starts_another(who.app().map(|app| &app.key), self.now.tick)?;
        let start = apps::Start {
            with: apps::With { app: app.to_owned(), launcher: None, way: None },
            name: app.to_owned(),
            terminal: false,
            files: words,
            asked: Some(by(who, press)),
        };
        self.tell_app(desktop, apps::Answer::Start(start));
        self.tell_app(asker, apps::Answer::Ok);
        Ok(())
    }

    /// Has the desktop show what the program names as `file` in its folder.
    /// The app learns nothing by it: not where the file is, nor what is
    /// around it.
    fn shows(
        &mut self,
        asker: Asker,
        who: &Who,
        file: &str,
        press: Option<String>,
    ) -> Result<(), Not> {
        let &desktop = self.apps.desktops.last().ok_or(Refused::NoDesktop)?;
        let File { place, copy, .. } = self.apps.file(who, file)?;
        if copy {
            return Err(Refused::NotAllowed.into());
        }
        let app = who.app().map(|app| app.key.clone());
        // A second press while the window is on its way asks for nothing
        // more.
        if self.apps.may_show(app.as_ref(), &place, self.now.tick)? {
            self.tell_app(desktop, apps::Answer::Show { path: place, by: by(who, press) });
        }
        self.tell_app(asker, apps::Answer::Ok);
        Ok(())
    }

    // The Trash.

    fn trash(&mut self, asker: Asker, who: &Who, files: Vec<String>) -> Result<(), Not> {
        self.has_room()?;
        if who.app().is_some() {
            let (mut found, mut left) = (Vec::new(), Vec::new());
            for path in files {
                match self.apps.found(who, &path) {
                    // What was handed over whole stays where it is: an app
                    // removes what is in it.
                    Ok(it)
                        if it.entry.change
                            && !it.entry.copy
                            && (!it.entry.folder || !it.beneath.is_empty()) =>
                    {
                        found.push((it, path));
                    }
                    _ => left.push((path, Refused::NotYours)),
                }
            }
            if found.is_empty() {
                return self.begin_trash(asker, Vec::new(), left);
            }
            return self.task(asker, Task::Trash { found, left });
        }
        let named = files.into_iter().map(|path| Ok((self.apps.file(who, &path)?.place, path)));
        let named = named.collect::<Result<Vec<_>, Not>>()?;
        self.begin_trash(asker, named, Vec::new())
    }

    /// Moves to the Trash what is at the real paths in `named`, each with
    /// what the program calls it, and tells it of those `left` as well.
    fn begin_trash(
        &mut self,
        asker: Asker,
        named: Vec<(String, String)>,
        left: Vec<(String, Refused)>,
    ) -> Result<(), Not> {
        if named.is_empty() {
            self.tell_app(asker, apps::Answer::Left(left));
            return Ok(());
        }
        let items = named.iter().map(|(place, _)| Item::new(place)).collect();
        let mut order = self.items(Act::Trash, items);
        let is_outside = self.desks.get(&asker.0).is_some_and(|desk| desk.who.app().is_none());
        order.plan.through_none = !is_outside;
        self.apps.trashes.insert(asker, Trashing { named, left, is_outside });
        let work = self.work(asker, order, For::New);
        if work.is_err() {
            self.apps.trashes.remove(&asker);
        }
        work?;
        Ok(())
    }

    /// `answer`, which is about work, in the words of the request that it is
    /// for; none if it says what this program is not told.
    pub(super) fn in_its_words(&mut self, asker: Asker, answer: Answer) -> Option<Answer> {
        if self.apps.trashes.contains_key(&asker) {
            let answer = match answer {
                Answer::Ended(end) => {
                    let trashing = self.apps.trashes.remove(&asker)?;
                    apps::Answer::Left(trashing.left(&end))
                }
                Answer::Refused(why) => {
                    self.apps.trashes.remove(&asker);
                    apps::Answer::Refused(refused_for(&why))
                }
                Answer::App(answer) => answer,
                _ => return None,
            };
            return Some(Answer::App(answer));
        }
        if self.waits_for_move(asker) && !matches!(answer, Answer::App(_)) {
            return None;
        }
        let is_app = self.desks.get(&asker.0).is_some_and(|desk| desk.who.program().is_none());
        // Nothing but these words, whatever goes wrong elsewhere.
        let is_told = matches!(
            answer,
            Answer::App(_) | Answer::Refused(Refusal::Words | Refusal::TooMany | Refusal::TooLong)
        );
        (!is_app || is_told).then_some(answer)
    }

    // Choosers.

    fn choose(&mut self, asker: Asker, who: &Who, choose: Choose) -> Result<(), Not> {
        if choose.kinds.len() > KINDS_MAX {
            return Err(Refused::TooMany.into());
        }
        let mut choose = sound(choose).ok_or(Refusal::Words)?;
        if choose.how == How::FolderInPlace && who.app().is_some_and(|app| !app.in_place) {
            return Err(Refused::NotAllowed.into());
        }
        choose.folder = match choose.folder.take() {
            Some(folder) => self.apps.begins_in(who, &folder)?,
            None => None,
        };
        if let Some(app) = who.app().filter(|_| choose.folder.is_none()) {
            choose.folder = self.apps.common.hands.chose_in(&app.key);
        }
        // An app can ask by more connections than one.
        let app = |conn: Conn| {
            let app = self.desks.get(&conn).and_then(|desk| desk.who.app());
            app.map(|app| &app.key)
        };
        let is_theirs = |chooser: &&Chooser| {
            let conn = chooser.asker.0;
            conn == asker.0 || who.app().is_some_and(|its| app(conn) == Some(&its.key))
        };
        let mut choosers = self.apps.choosers.values();
        if choosers.clone().filter(is_theirs).count() >= CHOOSERS_MAX
            || choosers.any(|chooser| chooser.choose.window == choose.window)
        {
            return Err(Refused::Busy.into());
        }
        let Some(&desktop) = self.apps.desktops.last() else {
            return Err(Refused::NoDesktop.into());
        };
        self.apps.last += 1;
        let number = self.apps.last;
        self.open(asker.0, asker.1, Open::Chooser(number))?;
        let until = self.now.tick + STARTS_WITHIN;
        let in_place = Attaching::No;
        self.apps.choosers.insert(number, Chooser { asker, choose, window: None, in_place, until });
        self.tell_app(desktop, apps::Answer::Chooser(number));
        Ok(())
    }

    /// Takes that the window of a chooser is there.
    fn choosing(&mut self, asker: Asker, number: u64) -> Result<(), Not> {
        let chooser = self.apps.choosers.get(&number);
        let Some(chooser) = chooser.filter(|chooser| chooser.window.is_none()) else {
            // Whoever asked waits no more, so there is nothing to show.
            self.tell_app(asker, apps::Answer::Ok);
            return Ok(());
        };
        let app = self.desks.get(&chooser.asker.0).and_then(|desk| desk.who.app());
        let mut choose = chooser.choose.clone();
        let folder = choose.folder.take();
        let choosing = Choosing { choose, app: app.map(|app| app.key.id.clone()), folder };
        self.open(asker.0, asker.1, Open::Choosing(number))?;
        if let Some(chooser) = self.apps.choosers.get_mut(&number) {
            chooser.window = Some(asker);
        }
        self.tell_app(asker, apps::Answer::Choosing(Box::new(choosing)));
        Ok(())
    }

    /// The chooser `number`, if the program of `asker` shows it.
    fn shown_by(&self, asker: Asker, number: u64) -> Result<&Chooser, Refused> {
        let is_its = |chooser: &&Chooser| chooser.window.is_some_and(|window| window.0 == asker.0);
        self.apps.choosers.get(&number).filter(is_its).ok_or(Refused::NotYours)
    }

    /// Takes what the person chose, with the file that they said is to be
    /// replaced.
    fn chosen(
        &mut self,
        asker: Asker,
        chooser: u64,
        files: Vec<String>,
        over: Option<Seen>,
    ) -> Result<(), Not> {
        let how = self.shown_by(asker, chooser)?.choose.how.clone();
        if files.is_empty() || files.len() > 1 && how != How::Many {
            return Err(Refusal::Words.into());
        }
        if let (Some(app), [folder]) = (self.works_in_place(asker, chooser)?, &files[..]) {
            let (folder, step) = (folder.clone(), Step::Search);
            return self.task(asker, Task::InPlace { chooser, app, folder, step });
        }
        self.task(asker, Task::Check { chooser, how, files, over })
    }

    /// The app that waits for a folder in place from the chooser `number`,
    /// which the program of `asker` shows. None for another chooser, and for
    /// a program outside a sandbox, which has every folder at its path.
    fn works_in_place(&self, asker: Asker, number: u64) -> Result<Option<Arc<App>>, Refused> {
        let chooser = self.shown_by(asker, number)?;
        if chooser.choose.how != How::FolderInPlace {
            return Ok(None);
        }
        Ok(self.desks.get(&chooser.asker.0).and_then(|desk| desk.who.app().cloned()))
    }

    /// Has the folder attached that was chosen in the chooser `number` and
    /// looked through, unless the person closed the chooser meanwhile.
    fn attach(&mut self, asker: Asker, number: u64, folder: String) {
        let app = self.works_in_place(asker, number);
        let asked = app.and_then(|app| app.ok_or(Refused::NotYours)).map_err(Not::from);
        let begun = asked.and_then(|app| {
            let step = Step::Attach;
            self.task(asker, Task::InPlace { chooser: number, app, folder, step })
        });
        if begun.is_ok()
            && let Some(chooser) = self.apps.choosers.get_mut(&number)
        {
            chooser.in_place = Attaching::Now;
        }
        if let Err(Not::Refused(why)) = begun {
            self.tell_app(asker, apps::Answer::Refused(why));
        }
    }

    /// Hands the folder over that the runner attached, or not, for the chooser
    /// `number`, and gives what its window is told.
    fn is_attached(
        &mut self,
        number: u64,
        folder: String,
        done: Result<(), Refused>,
    ) -> apps::Answer {
        let Some(chooser) = self.apps.choosers.get_mut(&number) else {
            return apps::Answer::Ok;
        };
        let was = std::mem::take(&mut chooser.in_place);
        if let Err(why) = done {
            if was == Attaching::Alone {
                let asker = self.end_chooser(number);
                let none = Group { rows: Vec::new(), more: false };
                self.answer_last(asker, Answer::App(apps::Answer::Handed(none)));
            }
            return apps::Answer::Refused(why);
        }
        self.hand_over(number, How::FolderInPlace, vec![folder]);
        apps::Answer::Ok
    }

    /// Hands over what was chosen in the chooser `number`, whose window is
    /// told that it can close.
    fn hand_chosen(&mut self, asker: Asker, number: u64, files: Vec<String>) -> apps::Answer {
        let how = match self.shown_by(asker, number) {
            Ok(chooser) => chooser.choose.how.clone(),
            // Whoever asked went meanwhile.
            Err(why) => return apps::Answer::Refused(why),
        };
        self.hand_over(number, how, files);
        apps::Answer::Ok
    }

    /// Ends the chooser `number`, and hands `files` to who asked for it.
    fn hand_over(&mut self, number: u64, how: How, files: Vec<String>) {
        if let Some(asker) = self.end_chooser(number) {
            // The request that waited for the person now waits for a thread.
            self.close(asker.0, asker.1);
            if self.task(asker, Task::Chosen { how, files }).is_err() {
                self.tell_app(asker, apps::Answer::Refused(Refused::TooMany));
            }
        }
    }

    /// Ends a chooser, closes its window and gives who asked for it.
    fn end_chooser(&mut self, number: u64) -> Option<Asker> {
        let chooser = self.apps.choosers.remove(&number)?;
        if let Some((conn, id)) = chooser.window {
            self.answer_last(Some((conn, id)), Answer::App(apps::Answer::Ok));
        }
        Some(chooser.asker)
    }

    // Time, and those who go.

    /// Does what the time has come for.
    pub(super) fn settle_apps(&mut self) {
        let tick = self.now.tick;
        let late = self.apps.choosers.iter();
        let late = late.filter(|(_, chooser)| chooser.window.is_none() && chooser.until <= tick);
        let late: Vec<u64> = late.map(|(number, _)| *number).collect();
        for number in late {
            let asker = self.end_chooser(number);
            let refused = apps::Answer::Refused(Refused::NoDesktop);
            self.answer_last(asker, Answer::App(refused));
        }
        self.settle_sign_ins(tick);
        let copies = self.apps.tickets.tidy(tick);
        self.drop_copies(copies);
    }

    /// Takes that nobody waits for the requests that `is` says any more, and
    /// that they are closed.
    pub(super) fn apps_closed(&mut self, is: impl Fn(Asker) -> bool) {
        self.apps.desktops.retain(|asker| !is(*asker));
        self.apps.followers.retain(|asker| !is(*asker));
        self.apps.trashes.retain(|asker, _| !is(*asker));
        // What a thread found out for them is given back as it comes.
        self.apps.to_move.retain(|asker, _| !is(*asker));
        self.sign_ins_closed(&is);
        let gone = |chooser: &Chooser| chooser.window.is_some_and(&is);
        for chooser in self.apps.choosers.values_mut() {
            if chooser.in_place == Attaching::Now && gone(chooser) {
                chooser.in_place = Attaching::Alone;
            }
        }
        let choosers = self.apps.choosers.iter();
        let over: Vec<u64> = choosers
            .filter(|(_, chooser)| {
                is(chooser.asker) || gone(chooser) && chooser.in_place == Attaching::No
            })
            .map(|(number, _)| *number)
            .collect();
        for number in over {
            let Some(Chooser { asker, window, .. }) = self.apps.choosers.remove(&number) else {
                continue;
            };
            // Whichever of the two is still there hears of it.
            if let Some(window) = window.filter(|window| !is(*window)) {
                self.answer_last(Some(window), Answer::App(apps::Answer::Ok));
            }
            if !is(asker) {
                let none = Group { rows: Vec::new(), more: false };
                self.answer_last(Some(asker), Answer::App(apps::Answer::Handed(none)));
            }
        }
    }
}

/// What an app is told when work was refused for `why`.
fn refused_for(why: &Refusal) -> Refused {
    match why {
        Refusal::TooMany | Refusal::TooLong => Refused::TooMany,
        _ => Refused::Failed(Why::Denied),
    }
}

impl Trashing {
    /// What the program is told once the work ended as `end` says.
    fn left(self, end: &End) -> Vec<(String, Refused)> {
        let mut left = self.left;
        for row in &end.left {
            let of = self.named.iter().find(|(place, _)| is_in(&row.path, place));
            let path = match of {
                Some((place, named)) => format!("{named}{}", &row.path[place.len()..]),
                // A program outside a sandbox may have named it by a link.
                None if self.is_outside => row.path.clone(),
                None => continue,
            };
            left.push((path, Refused::Failed(row.why.clone())));
        }
        left
    }
}

/// Who has the desktop start something, by the activation token `press` if it
/// may be one.
fn by(who: &Who, press: Option<String>) -> By {
    let app = who.app().map(|app| app.key.id.clone());
    By { app, press: press.filter(|press| links::is_token(press)), sent: None }
}

/// Which app asks: a program outside a sandbox says it itself.
fn whose(who: &Who, app: Option<String>) -> Result<AppKey, Not> {
    match who.app() {
        Some(app) => Ok(app.key.clone()),
        None => {
            let id = app.filter(|id| is_name(id)).ok_or(Refused::Unknown)?;
            Ok(AppKey { id, key: String::new() })
        }
    }
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= NAME_MAX && !name.contains(['/', '\0'])
}

/// `words` of a program as they can be shown to a person. What no one sees
/// could have a name read as another, or end otherwise.
fn words(words: &str) -> String {
    seen(words).chars().take(WORDS_MAX).collect()
}

/// `draft` as it can be shown to a person; none if nobody could name it.
fn shown(draft: Draft) -> Option<Draft> {
    let is_id = !draft.id.is_empty() && draft.id.len() <= NAME_MAX;
    let Draft { id, title, detail, changed } = draft;
    is_id.then(|| Draft { id, title: words(&title), detail: words(&detail), changed })
}

/// `choose` as it can be shown to a person; none if it makes no sense.
fn sound(choose: Choose) -> Option<Choose> {
    let how = match choose.how {
        How::Save(name) if !name.is_empty() && !is_name(&name) => return None,
        How::Save(name) => How::Save(seen(&name)),
        how => how,
    };
    let is_kind = |kind: &Kind| {
        kind.endings.len() <= KINDS_MAX && kind.endings.iter().all(|ending| is_name(ending))
    };
    if choose.window.len() > WINDOW_MAX || !choose.kinds.iter().all(is_kind) {
        return None;
    }
    let kinds = choose.kinds.into_iter().map(|kind| Kind { name: words(&kind.name), ..kind });
    let title = choose.title.map(|title| words(&title)).filter(|title| !title.is_empty());
    Some(Choose { how, kinds: kinds.collect(), title, ..choose })
}
