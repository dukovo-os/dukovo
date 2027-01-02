// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Documents: when the apps save them, how many earlier versions are kept
//! and what these take, what was written and never saved, and the paper.
//!
//! The settings are documents.json(5)'s, which docd(8) tells the apps. The
//! versions are docd's too; what was never saved is each app's own, which
//! tells docd what there is and deletes what the person deletes here
//! (ADR 1250).
//!
//! [`shown`] draws what docd says.

mod shown;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use dukui::Attributes;
use dukui::prelude::*;
use dukui::print::Paper;
use dukui::subscription::every;
use file_kit::opening;
use file_kit::work::{Docd, Failure};
use file_work::apps::{Start, With};
use file_work::versions::{Drafted, VersionsUse};
use settings_file::documents::PERCENT as ROOMS;

use super::{Group, Page};
use crate::ai::Ai;
use crate::key::Key::{self, Documents};
use crate::rows::{Row, choice, heading, own, slider, ticks};
use crate::store::{Store, icon};

const HOW: Key = Documents("saving.how");
const WHEN_LEAVING: Key = Documents("saving.when_leaving");
const KEEP: Key = Documents("versions.keep");
const PERCENT: Key = Documents("versions.percent");
const PAPER: Key = Documents("paper");

pub(super) const PAGE: Page = Page {
    id: "documents",
    group: Group::Apps,
    title: || t!("documents"),
    words: || t!("documents-words"),
    rows,
    ..Page::PLAIN
};

/// How often the page asks what was written in an app meanwhile. The room is
/// asked for as often, which docd adds up from its lists.
const OFTEN: Duration = Duration::from_secs(5);

fn rows() -> Vec<Row> {
    let by_itself = ("by-itself", t!("documents-by-themselves"));
    let when_asked = ("when-asked", t!("documents-when-asked"));
    let percent = |of: &u32| t!("percent", value = f64::from(*of) / 100.0);
    vec![
        heading(t!("documents-saving")),
        choice(HOW, t!("documents-save"), [by_itself, when_asked]).across().ai(Ai::Change),
        ticks([(WHEN_LEAVING, t!("documents-when-leaving"))])
            .dimmed_as_above(saves_by_itself)
            .ai(Ai::Change),
        heading(t!("documents-versions")),
        choice(
            KEEP,
            t!("documents-keep"),
            [("true", t!("documents-keep-fewer")), ("false", t!("documents-keep-none"))],
        )
        .spoken(t!("documents-keep-spoken"))
        .ai(Ai::Change),
        slider(PERCENT, t!("documents-room"))
            .whole(ROOMS, 1)
            .percent()
            .ends(percent(ROOMS.start()), percent(ROOMS.end()))
            .dimmed_as_above(keeps_none)
            .ai(Ai::Change),
        own("documents-kept", [], Kept::new)
            .words(t!("documents-versions"))
            .words(t!("documents-room-now"))
            .words(t!("documents-never-saved"))
            .ai(Ai::Read),
        heading(t!("documents-paper")),
        choice(
            PAPER,
            t!("documents-paper-size"),
            [("letter", t!("documents-letter")), ("a4", t!("documents-a4"))],
        )
        .across()
        .spoken(t!("documents-paper-spoken"))
        .words(t!("documents-paper-spoken"))
        .unset(paper_of_the_country)
        .ai(Ai::Change),
    ]
}

/// Why nothing is saved as the person goes to another window.
fn saves_by_itself(store: &Store) -> Option<Text> {
    (store.value(HOW) != "when-asked").then(|| t!("documents-saved-already"))
}

/// Why there is no room to choose.
fn keeps_none(store: &Store) -> Option<Text> {
    (store.value(KEEP) == false).then(|| t!("documents-keeps-none"))
}

/// The paper that counts until the person chooses: what an app prints on.
fn paper_of_the_country() -> &'static str {
    if Paper::default() == Paper::LETTER { "letter" } else { "a4" }
}

/// What is asked before it is done, as it cannot be undone.
#[derive(Clone, Debug, PartialEq)]
enum Question {
    /// Whether the versions of the app with this ID go.
    Clear(String),
    /// Whether this goes that was never saved.
    Delete(Drafted),
}

/// The icons that were fetched, by what docd calls their apps.
#[derive(Clone, Debug)]
struct Icons(Arc<[(String, Image)]>);

impl PartialEq for Icons {
    fn eq(&self, other: &Icons) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What is done with the parts that docd keeps.
#[derive(Clone, Debug, PartialEq)]
enum KeptCommand {
    /// The time to ask again.
    Tick,
    /// The apps may be others now.
    Look,
    /// The room that versions take, or why docd does not say.
    Room(Result<VersionsUse, Failure>),
    /// What was never saved.
    Drafts(Result<Vec<Drafted>, Failure>),
    Icons(Icons),
    /// This is to be done: asks.
    Ask(Question),
    /// The person said so.
    Do(Question),
    /// docd did it, or why not.
    Done(Result<(), Failure>),
    /// The app is to show what it has that was never saved.
    Open(Drafted),
    /// It started, or why not.
    Opened(Result<(), String>),
    /// The person left the question without an answer.
    Leave,
    /// The person read what went wrong.
    Dismiss,
}

impl Commands for KeptCommand {
    fn id(&self) -> &'static str {
        match self {
            KeptCommand::Tick => "documents.tick",
            KeptCommand::Look => "documents.look",
            KeptCommand::Room(_) => "documents.room",
            KeptCommand::Drafts(_) => "documents.drafts",
            KeptCommand::Icons(_) => "documents.icons",
            KeptCommand::Ask(Question::Clear(_)) => "documents.clear",
            KeptCommand::Ask(Question::Delete(_)) => "documents.delete",
            KeptCommand::Do(Question::Clear(_)) => "documents.clear-so",
            KeptCommand::Do(Question::Delete(_)) => "documents.delete-so",
            KeptCommand::Done(_) => "documents.done",
            KeptCommand::Open(_) => "documents.open",
            KeptCommand::Opened(_) => "documents.opened",
            KeptCommand::Leave => "documents.leave",
            KeptCommand::Dismiss => "documents.dismiss",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            KeptCommand::Tick
            | KeptCommand::Look
            | KeptCommand::Room(_)
            | KeptCommand::Drafts(_)
            | KeptCommand::Icons(_)
            | KeptCommand::Done(_)
            | KeptCommand::Opened(_) => Attributes::new().internal(),
            // What goes is gone for good, so Enter does not run it.
            KeptCommand::Do(_) => Attributes::new().destructive(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            KeptCommand::Ask(Question::Clear(_)) | KeptCommand::Do(Question::Clear(_)) => {
                Some(t!("documents-clear"))
            }
            KeptCommand::Ask(Question::Delete(_)) | KeptCommand::Do(Question::Delete(_)) => {
                Some(t!("documents-delete"))
            }
            KeptCommand::Open(_) => Some(t!("documents-open")),
            KeptCommand::Dismiss => Some(t!("dismiss")),
            _ => None,
        }
    }
}

/// What docd keeps of documents.
struct Kept {
    store: Shared<Store>,
    docd: Docd,
    /// None of either before docd said it once.
    room: Option<VersionsUse>,
    drafts: Option<Vec<Drafted>>,
    /// The icon of each app that either names, once it was asked for: none
    /// while it is on its way, and for an app that has none.
    icons: HashMap<String, Option<Image>>,
    question: Option<Question>,
    /// What went wrong last, until the person has read it.
    trouble: Option<Text>,
    /// Whether docd gives no answer, which is said once.
    silent: bool,
}

impl Kept {
    fn new(store: Shared<Store>) -> Kept {
        let docd = Docd::new(&store.get().computer().docd);
        Kept {
            store,
            docd,
            room: None,
            drafts: None,
            icons: HashMap::new(),
            question: None,
            trouble: None,
            silent: false,
        }
    }

    fn ask(&self, cx: &mut Cx<Kept>) {
        let docd = self.docd.clone();
        let room = async move { docd.versions_use().await };
        cx.spawn(room, KeptCommand::Room).replacing("documents.room");
        let docd = self.docd.clone();
        let drafts = async move { docd.drafts().await };
        cx.spawn(drafts, KeptCommand::Drafts).replacing("documents.drafts");
    }

    /// Fetches the icons of the apps that the lists name since.
    fn fetch_icons(&mut self, cx: &mut Cx<Kept>) {
        let of_versions = self.room.iter().flat_map(|room| &room.apps).map(|its| &its.app);
        let of_drafts = self.drafts.iter().flatten().map(|drafted| &drafted.app);
        let named: BTreeSet<&String> = of_versions.chain(of_drafts).collect();
        let store = self.store.get();
        // An app that is not known yet is looked for as the store's list of
        // them changes.
        let new = named.into_iter().filter(|app| !self.icons.contains_key(*app));
        let new: Vec<_> = new.filter_map(|app| Some((app.clone(), store.app_of(app)?))).collect();
        if new.is_empty() {
            return;
        }
        self.icons.extend(new.iter().map(|(app, _)| (app.clone(), None)));
        let bundled = store.bundled().to_owned();
        let fetch = move || {
            let fetched = new
                .into_iter()
                .filter_map(|(app, its)| Some((app, icon(&bundled, &its.id, &its.icon)?)));
            Icons(fetched.collect())
        };
        cx.spawn_blocking(fetch, KeptCommand::Icons);
    }

    fn refused(&self, why: &Failure) -> Text {
        let home = self.store.get().home().to_string_lossy().into_owned();
        file_kit::work::words::refused(why, &file_kit::places::Places::new(home))
    }

    /// What docd said, or nothing once it is said why there is none.
    fn heard<T>(&mut self, said: Result<T, Failure>) -> Option<T> {
        match said {
            Ok(said) => {
                self.silent = false;
                Some(said)
            }
            Err(why) => {
                if !std::mem::replace(&mut self.silent, true) {
                    self.trouble = Some(self.refused(&why));
                }
                None
            }
        }
    }
}

impl Component for Kept {
    type Command = KeptCommand;

    fn start(&self, cx: &mut Cx<Kept>) {
        self.ask(cx);
    }

    fn view(&self) -> Element<KeptCommand> {
        shown::parts(self)
    }

    fn subscriptions(&self) -> Subscriptions<KeptCommand> {
        subscriptions![every(OFTEN, |_| KeptCommand::Tick), changes(&self.store, KeptCommand::Look),]
    }

    fn command_state(&self, command: &KeptCommand) -> CommandState {
        match command {
            KeptCommand::Open(drafted) if self.store.get().app_of(&drafted.app).is_none() => {
                CommandState::unavailable(t!("documents-no-app"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: KeptCommand, cx: &mut Cx<Kept>) {
        match command {
            KeptCommand::Tick => self.ask(cx),
            KeptCommand::Look => self.fetch_icons(cx),
            KeptCommand::Icons(fetched) => {
                let fetched = fetched.0.iter().cloned();
                self.icons.extend(fetched.map(|(app, icon)| (app, Some(icon))));
            }
            KeptCommand::Room(said) => {
                if let Some(room) = self.heard(said) {
                    self.room = Some(room);
                    self.fetch_icons(cx);
                }
            }
            KeptCommand::Drafts(said) => {
                if let Some(drafts) = self.heard(said) {
                    // One that was saved meanwhile is not asked about.
                    let is_there = |drafted: &Drafted| {
                        let is_it = |its: &Drafted| {
                            (&its.app, &its.key, &its.draft.id)
                                == (&drafted.app, &drafted.key, &drafted.draft.id)
                        };
                        drafts.iter().any(is_it)
                    };
                    self.question.take_if(
                        |question| matches!(question, Question::Delete(its) if !is_there(its)),
                    );
                    self.drafts = Some(drafts);
                    self.fetch_icons(cx);
                }
            }
            KeptCommand::Ask(question) => self.question = Some(question),
            KeptCommand::Do(question) => {
                self.question = None;
                let docd = self.docd.clone();
                let work = async move {
                    match question {
                        Question::Clear(app) => docd.clear_versions(app).await,
                        Question::Delete(drafted) => docd.drop_draft(drafted).await,
                    }
                };
                cx.spawn(work, KeptCommand::Done);
            }
            KeptCommand::Done(done) => {
                if let Err(why) = done {
                    self.trouble = Some(self.refused(&why));
                }
                self.ask(cx);
            }
            KeptCommand::Open(drafted) => {
                let Some(app) = self.store.get().app_of(&drafted.app) else { return };
                // It brings back what was never saved as it starts, and has it
                // open if it runs.
                let start = Start {
                    with: With::of(&app.id),
                    name: app.name,
                    terminal: false,
                    files: Vec::new(),
                    asked: None,
                };
                cx.spawn_blocking(move || opening::start(&start), KeptCommand::Opened);
            }
            KeptCommand::Opened(done) => {
                if let Err(why) = done {
                    self.trouble = Some(t!("documents-not-opened", why = why));
                }
            }
            KeptCommand::Leave => self.question = None,
            KeptCommand::Dismiss => self.trouble = None,
        }
    }
}
