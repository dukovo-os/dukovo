// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Default apps: which app opens what by itself, by what a person does with
//! it, by the kind of file and by the app, and which files the apps have in
//! their hands.
//!
//! bundled(8) says what opens what and keeps what the person chooses here
//! (ADR 0760); docd(8) says what each app was handed, and takes it back
//! (ADR 1225). Nothing shows as chosen before bundled kept it. What an
//! administrator chose for everyone counts until the person chooses, and is
//! open(1)'s to set.
//!
//! [`table`] has what opens what, and [`shown`] draws the page.

mod shown;
mod table;

use std::io;
use std::path::Path;
use std::time::Duration;

use dukui::Attributes;
use dukui::prelude::*;
use dukui::subscription::every;
use file_kit::places::Places;
use file_kit::work::{Docd, Failure, words};
use file_work::apps::Held;
use launchers::openers::ask;

use self::table::{Table, Task, chosen};
use super::{Elsewhere, Group, Page, PutBack, Undoes};
use crate::ai::Ai;
use crate::key::Files;
use crate::rows::{Row, own};
use crate::store::Store;

pub(super) const PAGE: Page = Page {
    id: "default-apps",
    group: Group::Apps,
    title: || t!("default-apps"),
    words: || t!("default-apps-words"),
    rows,
    elsewhere: Some(Elsewhere { asks: false, put_back }),
    ..Page::PLAIN
};

/// How often the page looks for what was chosen in a file's menu, by an app
/// or in a terminal, while it shows.
const OFTEN: Duration = Duration::from_secs(3);

/// The field that finds a kind, for the focus.
const FIELD: &str = "default-apps.find";

/// The values of a box that are no app: nothing opens it, more than one app
/// does, and what the person chose is taken back. No launcher has such an
/// ID.
const NOTHING: &str = "";
const SEVERAL: &str = "*";
const SYSTEMS: &str = "=";

fn rows() -> Vec<Row> {
    let row = own("default-apps", [], Defaults::new).ai(Ai::Read);
    let row = row.words(t!("defaults-kinds")).words(t!("defaults-by-app"));
    vec![Task::ALL.into_iter().fold(row, |row, task| row.words(task.words()))]
}

/// Why bundled did not do it.
fn silent(why: &io::Error) -> Text {
    t!("defaults-silent", why = why.to_string())
}

/// Takes back all that the person chose, and gives what chooses it again.
fn put_back(files: &Files, _too: bool) -> PutBack {
    match take_back(files) {
        Ok(undoes) => (Some(undoes), None),
        Err(why) => (None, Some(why)),
    }
}

fn take_back(files: &Files) -> Result<Undoes, Text> {
    let socket = files.bundled.clone();
    let chosen = chosen(ask::all(&socket).map_err(|why| silent(&why))?);
    let kinds: Vec<&String> = chosen.values().flatten().collect();
    ask::choose(&socket, &kinds, None).map_err(|why| silent(&why))?;
    Ok(Undoes::by(move || {
        let mut chosen = chosen.iter();
        chosen
            .try_for_each(|(app, kinds)| ask::choose(&socket, kinds, Some(app)))
            .map_err(|why| silent(&why))
    }))
}

/// What is done with the page.
#[derive(Clone, Debug, PartialEq)]
enum DefaultsCommand {
    /// The time to ask again.
    Tick,
    /// What opens what, or why bundled does not say.
    Opened(Result<Table, Text>),
    /// What the apps have in their hands, or why docd does not say.
    Held(Result<Vec<Held>, Failure>),
    /// The app with this launcher is to open what a task is about, or one of
    /// the words that are no app.
    Task(Task, String),
    /// The same for the kind with this name.
    Kind(String, String),
    /// It is kept, or why not.
    Chosen(Result<(), Text>),
    /// This is typed to find a kind.
    Find(String),
    /// The kinds are to show that the app with this name opens.
    Of(String),
    /// All that the app with this ID has is to be taken back: asks.
    TakeBack(String),
    /// The person said so.
    TakeBackSo(String),
    /// docd did, or why not.
    TakenBack(Result<(), Failure>),
    /// The person left the question without an answer.
    Leave,
    /// The person read what went wrong.
    Dismiss,
}

impl Commands for DefaultsCommand {
    fn id(&self) -> &'static str {
        match self {
            DefaultsCommand::Tick => "default-apps.tick",
            DefaultsCommand::Opened(_) => "default-apps.opened",
            DefaultsCommand::Held(_) => "default-apps.held",
            DefaultsCommand::Task(..) => "default-apps.task",
            DefaultsCommand::Kind(..) => "default-apps.kind",
            DefaultsCommand::Chosen(_) => "default-apps.chosen",
            DefaultsCommand::Find(_) => "default-apps.find",
            DefaultsCommand::Of(_) => "default-apps.of",
            DefaultsCommand::TakeBack(_) => "default-apps.take-back",
            DefaultsCommand::TakeBackSo(_) => "default-apps.take-back-so",
            DefaultsCommand::TakenBack(_) => "default-apps.taken-back",
            DefaultsCommand::Leave => "default-apps.leave",
            DefaultsCommand::Dismiss => "default-apps.dismiss",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            DefaultsCommand::Tick
            | DefaultsCommand::Opened(_)
            | DefaultsCommand::Held(_)
            | DefaultsCommand::Chosen(_)
            | DefaultsCommand::TakenBack(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            // The words of the box stand beside it.
            DefaultsCommand::Task(..) | DefaultsCommand::Kind(..) => Some(Text::verbatim("")),
            DefaultsCommand::Find(_) => Some(t!("defaults-find")),
            DefaultsCommand::Of(_) => Some(t!("defaults-change")),
            DefaultsCommand::TakeBack(_) => Some(t!("defaults-take-back")),
            DefaultsCommand::TakeBackSo(_) => Some(t!("defaults-take-back-so")),
            DefaultsCommand::Dismiss => Some(t!("dismiss")),
            _ => None,
        }
    }
}

impl SetsValue<String> for DefaultsCommand {
    fn with_value(self, value: String) -> DefaultsCommand {
        match self {
            DefaultsCommand::Task(task, _) => DefaultsCommand::Task(task, value),
            DefaultsCommand::Kind(kind, _) => DefaultsCommand::Kind(kind, value),
            DefaultsCommand::Find(_) => DefaultsCommand::Find(value.chars().take(100).collect()),
            other => other,
        }
    }
}

/// The page.
struct Defaults {
    store: Shared<Store>,
    docd: Docd,
    /// What opens what; none before bundled said it once.
    table: Option<Table>,
    held: Vec<Held>,
    asked: String,
    /// The ID of the app that is asked about.
    question: Option<String>,
    /// What went wrong last, until the person has read it.
    trouble: Option<Text>,
    bundled_says: Says,
    docd_says: Says,
}

/// How it stands with the answers of one of the two that the page asks.
struct Says {
    /// Whether one is still to come. The page then does not ask again, or a
    /// slow one would never be heard.
    comes: bool,
    /// Whether the last question had none, which the page says once.
    silent: bool,
}

impl Says {
    /// Whether the page is to ask now, as it does then.
    fn asks(&mut self) -> bool {
        !std::mem::replace(&mut self.comes, true)
    }

    /// Something came: an answer, or none for this reason, which is returned
    /// when the person is to read it.
    fn came(&mut self, trouble: Option<Text>) -> Option<Text> {
        self.comes = false;
        let was_silent = std::mem::replace(&mut self.silent, trouble.is_some());
        trouble.filter(|_| !was_silent)
    }
}

impl Defaults {
    fn new(store: Shared<Store>) -> Defaults {
        let docd = Docd::new(&store.get().computer().docd);
        Defaults {
            store,
            docd,
            table: None,
            held: Vec::new(),
            asked: String::new(),
            question: None,
            trouble: None,
            // The page asks both as it opens.
            bundled_says: Says { comes: true, silent: false },
            docd_says: Says { comes: true, silent: false },
        }
    }

    fn places(&self) -> Places {
        Places::new(self.store.get().home().to_string_lossy())
    }

    /// Asks both anew, as something was changed: an answer that is still to
    /// come may be of the time before.
    fn ask_anew(&mut self, cx: &mut Cx<Defaults>) {
        self.bundled_says.comes = true;
        self.docd_says.comes = true;
        self.ask_bundled(cx);
        self.ask_docd(cx);
    }

    /// Asks bundled what opens what.
    fn ask_bundled(&self, cx: &mut Cx<Defaults>) {
        let socket = self.store.get().at().bundled.clone();
        let read = move || read(&socket);
        cx.spawn_blocking(read, DefaultsCommand::Opened).replacing("default-apps.opened");
    }

    /// Asks docd what the apps have.
    fn ask_docd(&self, cx: &mut Cx<Defaults>) {
        let docd = self.docd.clone();
        let held = async move { docd.held(None).await };
        cx.spawn(held, DefaultsCommand::Held).replacing("default-apps.held");
    }

    /// Has bundled keep `word`, a value of a box, for `kinds`.
    fn choose(&self, kinds: Vec<String>, word: String, cx: &mut Cx<Defaults>) {
        if kinds.is_empty() || word == NOTHING || word == SEVERAL {
            return;
        }
        let socket = self.store.get().at().bundled.clone();
        let launcher = (word != SYSTEMS).then_some(word);
        let keep =
            move || ask::choose(&socket, &kinds, launcher.as_deref()).map_err(|why| silent(&why));
        cx.spawn_blocking(keep, DefaultsCommand::Chosen);
    }
}

fn read(socket: &Path) -> Result<Table, Text> {
    ask::all(socket).map(Table::of).map_err(|why| silent(&why))
}

impl Component for Defaults {
    type Command = DefaultsCommand;

    fn start(&self, cx: &mut Cx<Defaults>) {
        self.ask_bundled(cx);
        self.ask_docd(cx);
    }

    fn view(&self) -> Element<DefaultsCommand> {
        shown::page(self)
    }

    fn subscriptions(&self) -> Subscriptions<DefaultsCommand> {
        subscriptions![every(OFTEN, |_| DefaultsCommand::Tick)]
    }

    fn command_state(&self, command: &DefaultsCommand) -> CommandState {
        let Some(table) = &self.table else { return CommandState::available() };
        let has_apps = match command {
            DefaultsCommand::Task(task, _) => !table.apps_for(*task).is_empty(),
            DefaultsCommand::Kind(kind, _) => {
                table.named(kind).is_some_and(|kind| !kind.apps.is_empty())
            }
            _ => true,
        };
        if has_apps {
            CommandState::available()
        } else {
            CommandState::unavailable(t!("defaults-no-app"))
        }
    }

    fn run(&mut self, command: DefaultsCommand, cx: &mut Cx<Defaults>) {
        match command {
            DefaultsCommand::Tick => {
                if self.bundled_says.asks() {
                    self.ask_bundled(cx);
                }
                if self.docd_says.asks() {
                    self.ask_docd(cx);
                }
            }
            DefaultsCommand::Opened(answer) => {
                let trouble = self.bundled_says.came(answer.as_ref().err().cloned());
                self.trouble = trouble.or(self.trouble.take());
                self.table = answer.ok().or(self.table.take());
            }
            DefaultsCommand::Held(answer) => {
                let trouble = answer.as_ref().err().map(|why| {
                    t!("defaults-held-silent", why = words::refused(why, &self.places()))
                });
                let trouble = self.docd_says.came(trouble);
                self.trouble = trouble.or(self.trouble.take());
                // What was known stays, so that it can still be taken back.
                let Ok(held) = answer else { return };
                self.held = held;
                let is_there = |app: &String| self.held.iter().any(|held| held.app == *app);
                self.question.take_if(|app| !is_there(app));
            }
            DefaultsCommand::Task(task, word) => {
                let Some(table) = &self.table else { return };
                let kinds = match word.as_str() {
                    SYSTEMS => table.chosen_of(task),
                    launcher => table.opened_by(task, launcher),
                };
                self.choose(kinds, word, cx);
            }
            DefaultsCommand::Kind(kind, word) => self.choose(vec![kind], word, cx),
            DefaultsCommand::Chosen(done) => {
                if let Err(why) = done {
                    self.trouble = Some(why);
                }
                self.ask_anew(cx);
            }
            DefaultsCommand::Find(asked) => self.asked = asked,
            DefaultsCommand::Of(app) => {
                self.asked = app;
                cx.focus(FIELD);
            }
            DefaultsCommand::TakeBack(app) => self.question = Some(app),
            DefaultsCommand::TakeBackSo(app) => {
                self.question = None;
                let docd = self.docd.clone();
                let take = async move { docd.take_back(app, Vec::new()).await };
                cx.spawn(take, DefaultsCommand::TakenBack);
            }
            DefaultsCommand::TakenBack(done) => {
                if let Err(why) = done {
                    self.trouble = Some(words::refused(&why, &self.places()));
                }
                self.ask_anew(cx);
            }
            DefaultsCommand::Leave => self.question = None,
            DefaultsCommand::Dismiss => self.trouble = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::Text;

    use super::Says;

    #[test]
    fn one_that_takes_its_time_is_not_asked_again_and_its_silence_is_said_once() {
        let mut says = Says { comes: true, silent: false };
        assert!(!says.asks());
        let why = || Some(Text::verbatim("it is busy"));
        assert_eq!(says.came(why()), why());
        assert!(says.asks() && !says.asks());
        assert_eq!(says.came(why()), None);
        assert!(says.asks());
        assert_eq!(says.came(None), None);
        assert_eq!(says.came(why()), why());
    }
}
