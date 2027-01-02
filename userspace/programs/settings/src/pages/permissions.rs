// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Permissions: what each app may do, by kind, with the boxes that take it
//! back and give it again (ADR 0221, ADR 1270).
//!
//! All of it is bundled(8)'s word, which tells of each change while the page
//! shows ([`launchers::permitted`]); so a box shows what holds, never what was
//! pressed. A change is asked of bundled only for a press that the window
//! server knows of: neither an AI client nor a script gives an app anything,
//! or takes anything from it. bundled checks a yes against that press once
//! more.
//!
//! The page has the kinds beside the apps of the one that is chosen, and in a
//! narrow window one after the other ([`shown`]). [`Permissions::of_app`] is
//! the same by app, "May use" on an app's own page. [`kinds`] is the list of
//! the kinds.

mod kinds;
mod shown;

use std::collections::HashMap;
use std::time::Duration;

use dukui::prelude::*;
use dukui::subscription::{at, changes};
use dukui::{Attributes, SetsValue};
use launchers::permitted::{self, App, Give, Permission, Permitted, Stands, Take, When};

use super::installed::{self, Asked, KeyOf, Pictures};
use super::{Group, Page, shortcuts};
use crate::ai::Ai;
use crate::followed::Followed;
use crate::place::{Go, Place};
use crate::rows::{Row, own_placed};
use crate::store::Store;
use kinds::{KINDS, Kind};

/// The page's ID.
const ID: &str = "permissions";

pub(super) const PAGE: Page = Page {
    id: ID,
    group: Group::Privacy,
    title: || t!("permissions"),
    words: || t!("permissions-words"),
    rows,
    spot: |its| kinds::named(its).map(|kind| kind.id.to_owned()),
    steps: |_, its| kinds::named(its).map(|kind| (kind.called)()).into_iter().collect(),
    whole: true,
    footed: false,
    ..Page::PLAIN
};

/// How long after bundled told no more it is asked again, while the page
/// shows.
const OFTEN: Duration = Duration::from_secs(3);

/// No AI client is offered what apps may do.
fn rows() -> Vec<Row> {
    vec![
        own_placed(ID, Permissions::by_kind)
            .words(t!("permissions"))
            .words(t!("permissions-words"))
            .ai(Ai::Never),
    ]
}

/// What is done on the page.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PermissionsCommand {
    /// The window went somewhere.
    Look,
    /// bundled told what the apps may do.
    Told(Box<Permitted>),
    /// bundled tells no more what was followed with this number.
    Untold(u64),
    /// What bundled answered to a plain question, or why it did not.
    Heard(Box<Result<Permitted, String>>),
    /// It is time to ask again, or the person says so.
    Again,
    /// The apps' own pictures.
    Pictures(Pictures),
    /// Shows the apps of the kind with this ID beside the list.
    Kind(String),
    /// Goes to the kind with this ID, in a window with room for one of both.
    Open(&'static str),
    /// The app of this ID may have the permission of this name, or not.
    Allow(String, String, bool),
    /// Keys of the app that the settings know by this ID work everywhere, or
    /// not.
    Key(String, KeyOf, bool),
    /// Takes the kind that shows back from every app that has it.
    TakeAll,
    /// An app that is not opened for long loses what it was allowed, or not.
    Idle(bool),
    /// Takes back what was asked about, now or as the app closes.
    Answer(When),
    /// Leaves what was asked about as it is.
    Keep,
    /// The window server's number of the press that sent the command, if the
    /// person made it.
    Pressed(Box<PermissionsCommand>, Option<u32>),
    /// bundled made a change, or not, and why.
    Changed(Result<(), String>),
}

impl Commands for PermissionsCommand {
    fn id(&self) -> &'static str {
        match self {
            PermissionsCommand::Look => "permissions.look",
            PermissionsCommand::Told(_) => "permissions.told",
            PermissionsCommand::Untold(_) => "permissions.untold",
            PermissionsCommand::Heard(_) => "permissions.heard",
            PermissionsCommand::Again => "permissions.again",
            PermissionsCommand::Pictures(_) => "permissions.pictures",
            PermissionsCommand::Kind(_) => "permissions.kind",
            PermissionsCommand::Open(_) => "permissions.open",
            PermissionsCommand::Allow(..) => "permissions.allow",
            PermissionsCommand::Key(..) => "permissions.key",
            PermissionsCommand::TakeAll => "permissions.take-all",
            PermissionsCommand::Idle(_) => "permissions.idle",
            PermissionsCommand::Answer(_) => "permissions.answer",
            PermissionsCommand::Keep => "permissions.keep",
            PermissionsCommand::Pressed(..) => "permissions.pressed",
            PermissionsCommand::Changed(_) => "permissions.changed",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PermissionsCommand::Kind(_)
            | PermissionsCommand::Open(_)
            | PermissionsCommand::Again
            | PermissionsCommand::Keep => Attributes::new(),
            // Nobody but the person's own press changes what an app may do.
            PermissionsCommand::Allow(..)
            | PermissionsCommand::Key(..)
            | PermissionsCommand::TakeAll
            | PermissionsCommand::Idle(_)
            | PermissionsCommand::Answer(_) => Attributes::new().not_scriptable(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            PermissionsCommand::Again => t!("permissions-again"),
            PermissionsCommand::Kind(_) => t!("permissions-kind"),
            PermissionsCommand::Open(id) => (kinds::named(id)?.called)(),
            PermissionsCommand::Allow(..) | PermissionsCommand::Key(..) => {
                t!("permissions-allowed")
            }
            PermissionsCommand::TakeAll => t!("permissions-take-all"),
            PermissionsCommand::Idle(_) => t!("permissions-idle"),
            PermissionsCommand::Answer(When::Now) => t!("permissions-close-now"),
            PermissionsCommand::Answer(When::AsItCloses) => t!("permissions-as-it-closes"),
            _ => return None,
        })
    }
}

impl SetsValue<String> for PermissionsCommand {
    fn with_value(self, kind: String) -> PermissionsCommand {
        PermissionsCommand::Kind(kind)
    }
}

impl SetsValue<bool> for PermissionsCommand {
    fn with_value(self, on: bool) -> PermissionsCommand {
        match self {
            PermissionsCommand::Allow(id, name, _) => PermissionsCommand::Allow(id, name, on),
            PermissionsCommand::Key(id, key, _) => PermissionsCommand::Key(id, key, on),
            PermissionsCommand::Idle(_) => PermissionsCommand::Idle(on),
            other => other,
        }
    }
}

/// Whose permissions show.
enum Of {
    /// Every app's, by kind, on the page that the window is at.
    Kinds(Shared<Place>),
    /// Those of the app with this ID.
    App(String),
}

/// What is taken back once the person says when, as an app has to close for
/// it.
#[derive(Clone, Debug, PartialEq)]
struct Asks {
    /// The permissions, by their names.
    names: Vec<String>,
    /// The app, or none for every app that has one of them.
    id: Option<String>,
}

/// What apps may do.
pub(super) struct Permissions {
    store: Shared<Store>,
    of: Of,
    asked: Asked,
    /// What bundled said last, or why it did not.
    heard: Option<Result<Permitted, String>>,
    /// How bundled tells of each change, while it does, with a number of its
    /// own, and the last number.
    told: Option<(u64, Followed)>,
    followed: u64,
    /// When it is asked again if it does not.
    again: Option<DateTime>,
    /// The kind whose apps stand beside the list.
    kind: &'static Kind,
    /// The apps' own pictures, by their IDs, once they were read.
    pictures: HashMap<String, Option<Image>>,
    asks: Option<Asks>,
}

/// The app `id` of `apps`, with its permission `name`.
fn asked_by<'a>(apps: &'a [App], id: &str, name: &str) -> Option<(&'a App, &'a Permission)> {
    let app = apps.iter().find(|app| app.id == id)?;
    Some((app, app.permissions.iter().find(|its| its.name == name)?))
}

/// The apps of `apps` with what each asks for of `kind`, by the apps' names.
fn asking<'a>(apps: &'a [App], kind: &'a Kind) -> Vec<(&'a App, &'a Permission)> {
    let its = |app: &'a App| {
        let of_kind = |name: &&'static str| app.permissions.iter().find(|its| its.name == **name);
        kind.names.iter().filter_map(of_kind).map(move |permission| (app, permission))
    };
    let mut all: Vec<_> = apps.iter().flat_map(its).collect();
    all.sort_by(|(a, _), (b, _)| collate::compare(&a.name, &b.name));
    all
}

/// How many of `apps` have something of `kind`.
fn holders(apps: &[App], kind: &Kind) -> usize {
    let has = |its: &Permission| its.stands.gives() && kind.names.contains(&&*its.name);
    apps.iter().filter(|app| app.permissions.iter().any(has)).count()
}

impl Permissions {
    /// The page itself, in a window that is at `place`.
    fn by_kind(store: Shared<Store>, place: Shared<Place>) -> Permissions {
        Permissions::of(store, Of::Kinds(place))
    }

    /// What the app `id` may use, for its own page. It is followed until this
    /// is dropped.
    pub(super) fn of_app(store: Shared<Store>, id: String) -> Permissions {
        Permissions::of(store, Of::App(id))
    }

    fn of(store: Shared<Store>, of: Of) -> Permissions {
        let asked = Asked::of(&store.get());
        Permissions {
            store,
            of,
            asked,
            heard: None,
            told: None,
            followed: 0,
            again: None,
            // "Your screen" is what people ask about.
            kind: kinds::named("screen").unwrap_or(&KINDS[0]),
            pictures: HashMap::new(),
            asks: None,
        }
    }

    /// The apps, if bundled said what they may do.
    fn apps(&self) -> &[App] {
        self.heard.as_ref().and_then(|heard| heard.as_ref().ok()).map_or(&[], |heard| &heard.apps)
    }

    /// Has bundled tell of each change, unless it does, while this shows.
    fn follow(&mut self, cx: &mut Cx<Permissions>) {
        let place = match &self.of {
            Of::App(_) => Some(None),
            Of::Kinds(place) => {
                let place = place.get();
                place.on(ID).map(|its| its.and_then(kinds::named))
            }
        };
        let Some(kind) = place else {
            (self.told, self.again, self.asks) = (None, None, None);
            return;
        };
        self.kind = kind.unwrap_or(self.kind);
        if self.told.is_none() {
            self.followed += 1;
            let (sender, number) = (cx.sender(), self.followed);
            let heard = move |permitted: Option<Permitted>| {
                let told = permitted.map(|its| PermissionsCommand::Told(Box::new(its)));
                sender.send(told.unwrap_or(PermissionsCommand::Untold(number)))
            };
            let told = self.asked.tells(permitted::request(true), permitted::next, heard);
            self.told = told.ok().map(|told| (number, told));
            if self.told.is_none() {
                self.again = Some(cx.now().plus(OFTEN));
            }
        }
        if self.pictures.is_empty() {
            let only = match &self.of {
                Of::App(id) => Some(&**id),
                Of::Kinds(_) => None,
            };
            let read = installed::pictures(&self.store.get(), only);
            cx.spawn_blocking(read, PermissionsCommand::Pictures);
        }
    }

    /// Asks once, for what bundled says where it does not tell.
    fn ask(&self, cx: &mut Cx<Permissions>) {
        let asked = self.asked.clone();
        let ask =
            move || Box::new(asked.says(&permitted::request(false), |its| permitted::next(its)));
        cx.spawn_blocking(ask, PermissionsCommand::Heard);
    }

    /// Has bundled do each of `requests`, one after the other, until one
    /// fails.
    fn change(&self, requests: Vec<String>, cx: &mut Cx<Permissions>) {
        let asked = self.asked.clone();
        let work = move || requests.iter().try_for_each(|request| asked.has_done(request));
        cx.spawn_blocking(work, PermissionsCommand::Changed);
    }

    /// Takes `asks` back, `when` an app that runs loses it.
    fn take(&self, asks: Asks, when: When, cx: &mut Cx<Permissions>) {
        let Asks { names, id } = asks;
        let request = |permission: String| Take { permission, when, id: id.clone() }.request();
        self.change(names.into_iter().map(request).collect(), cx);
    }

    /// Those of `asks` that an app has to close for, if bundled is to take it
    /// back at once.
    fn closing(&self, asks: &Asks) -> Vec<(&App, &Permission)> {
        let of = self.apps().iter().filter(|app| asks.id.as_ref().is_none_or(|id| *id == app.id));
        let its = of.flat_map(|app| app.permissions.iter().map(move |its| (app, its)));
        its.filter(|(_, its)| its.closes && asks.names.contains(&its.name)).collect()
    }

    /// Has the keys of `key`, one of the app `id`'s, work everywhere or not.
    /// Those that something has already are left to it.
    fn key(&self, id: &str, key: &KeyOf, on: bool, cx: &mut Cx<Permissions>) {
        let store = self.store.get();
        let change = if on {
            shortcuts::allow(&store, id, &key.command, &key.asks)
        } else {
            Ok(shortcuts::take(&store, id, &key.command))
        };
        drop(store);
        match change {
            Ok(change) => {
                cx.send(&self.store, change);
            }
            Err(why) => {
                cx.show_note(t!("installed-key-taken", why = why));
            }
        }
    }

    /// Does `command`, for which the person pressed: `serial` is the window
    /// server's number of that.
    fn does(&mut self, command: PermissionsCommand, serial: u32, cx: &mut Cx<Permissions>) {
        let asks = match command {
            PermissionsCommand::Allow(id, name, true) => {
                let Some((_, permission)) = asked_by(self.apps(), &id, &name) else { return };
                let words = permission.words.clone();
                let give = Give { id, permission: name, words, serial };
                return self.change(vec![give.request()], cx);
            }
            PermissionsCommand::Key(id, key, on) => return self.key(&id, &key, on, cx),
            PermissionsCommand::Allow(id, name, false) => Asks { names: vec![name], id: Some(id) },
            PermissionsCommand::TakeAll => {
                let has = |name: &&&str| {
                    let its = |its: &Permission| its.name == ***name && its.stands.gives();
                    self.apps().iter().any(|app| app.permissions.iter().any(its))
                };
                let names = self.kind.names.iter().filter(has).map(|name| (*name).to_owned());
                Asks { names: names.collect(), id: None }
            }
            PermissionsCommand::Idle(on) => {
                return self.change(vec![permitted::idle_request(on, serial)], cx);
            }
            PermissionsCommand::Answer(when) => {
                if let Some(asks) = self.asks.take() {
                    self.take(asks, when, cx);
                }
                return;
            }
            _ => return,
        };
        if self.closing(&asks).is_empty() {
            self.take(asks, When::Now, cx);
        } else {
            self.asks = Some(asks);
        }
    }
}

impl Component for Permissions {
    type Command = PermissionsCommand;

    fn start(&self, cx: &mut Cx<Permissions>) {
        cx.run_next(PermissionsCommand::Look);
    }

    fn view(&self) -> Element<PermissionsCommand> {
        self.drawn()
    }

    fn command_state(&self, command: &PermissionsCommand) -> CommandState {
        match command {
            // What was not asked for yet is asked by the app itself, in the
            // system's own window, when it needs it.
            PermissionsCommand::Allow(id, name, _)
                if asked_by(self.apps(), id, name)
                    .is_some_and(|(_, its)| its.stands == Stands::NotAsked) =>
            {
                CommandState::unavailable(t!("permissions-asks-itself"))
            }
            PermissionsCommand::Key(..) if shortcuts::is_fixed(&self.store.get()) => {
                CommandState::unavailable(t!("fixed")).managed()
            }
            PermissionsCommand::TakeAll if holders(self.apps(), self.kind) == 0 => {
                CommandState::unavailable(t!("permissions-nobody-has"))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<PermissionsCommand> {
        let of_kinds = match &self.of {
            Of::Kinds(place) => Some(place),
            Of::App(_) => None,
        };
        subscriptions![
            of_kinds.map(|place| changes(place, PermissionsCommand::Look)),
            // The keys that apps have are among the settings.
            of_kinds.map(|_| changes(&self.store, PermissionsCommand::Look)),
            self.again.map(|then| at(then, |_| PermissionsCommand::Again)),
        ]
    }

    fn run(&mut self, command: PermissionsCommand, cx: &mut Cx<Permissions>) {
        match command {
            PermissionsCommand::Look => self.follow(cx),
            PermissionsCommand::Told(permitted) => {
                self.again = None;
                self.heard = Some(Ok(*permitted));
            }
            PermissionsCommand::Untold(number) => {
                // One that the page was left with is told of too, and is over.
                if self.told.take_if(|(its, _)| *its == number).is_some() {
                    self.ask(cx);
                    self.again = Some(cx.now().plus(OFTEN));
                }
            }
            PermissionsCommand::Heard(heard) => self.heard = Some(*heard),
            PermissionsCommand::Again => {
                self.again = None;
                self.follow(cx);
            }
            PermissionsCommand::Pictures(Pictures(its)) => self.pictures.extend(its),
            PermissionsCommand::Kind(id) => {
                self.kind = kinds::named(&id).unwrap_or(self.kind);
                // A window that was narrow is at a kind, which this follows.
                if let Of::Kinds(place) = &self.of
                    && place.get().on(ID).flatten().is_some()
                {
                    cx.send(place, Go::Its(Some(id)));
                }
            }
            PermissionsCommand::Open(id) => {
                if let Of::Kinds(place) = &self.of {
                    cx.send(place, Go::Its(Some(id.to_owned())));
                }
            }
            PermissionsCommand::Allow(..)
            | PermissionsCommand::Key(..)
            | PermissionsCommand::TakeAll
            | PermissionsCommand::Idle(_)
            | PermissionsCommand::Answer(_) => {
                let command = Box::new(command);
                cx.last_press(|serial| PermissionsCommand::Pressed(command, serial));
            }
            PermissionsCommand::Pressed(command, serial) => {
                if let Some(serial) = serial {
                    self.does(*command, serial, cx);
                }
            }
            PermissionsCommand::Keep => self.asks = None,
            PermissionsCommand::Changed(done) => {
                if let Err(why) = done {
                    cx.show_note(t!("not-changed", why = Text::data(&why)));
                }
                // Whoever follows is told of the change itself.
                if self.told.is_none() {
                    self.ask(cx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{run, run_as};

    use super::*;

    const ID: &str = "org.example.meeting";

    /// The page of an app that may see the screen.
    fn page() -> Permissions {
        let files = crate::key::Files::below(&std::env::temp_dir().join("settings-permissions"));
        let mut page = Permissions::of_app(Shared::new(Store::new(files, false)), ID.to_owned());
        let screen = Permission {
            name: "screen.capture".into(),
            stands: Stands::Allowed,
            words: Vec::new(),
            why: None,
            since: None,
            used: None,
            closes: false,
            keeps: false,
            fixed: None,
        };
        let app = App {
            id: ID.into(),
            name: "Meeting".into(),
            runs: true,
            opened: None,
            permissions: vec![screen],
        };
        page.heard = Some(Ok(Permitted { apps: vec![app], takes_back_idle: true }));
        page
    }

    /// The window server gives no number for a press that a program made. No
    /// change is asked of bundled then, whichever way it goes.
    #[test]
    fn a_press_that_no_person_made_changes_nothing() {
        let allow = |on| PermissionsCommand::Allow(ID.into(), "screen.capture".into(), on);
        for command in [
            allow(false),
            allow(true),
            PermissionsCommand::TakeAll,
            PermissionsCommand::Idle(false),
        ] {
            let mut page = page();
            // It asks for the number, and does no more.
            let asks = run_as(dukui::Origin::client("Terminal"), &mut page, command.clone());
            assert_eq!(asks.tasks().len(), 1, "{command:?}");
            assert_eq!(page.asks, None);
            let pressed = |serial| PermissionsCommand::Pressed(Box::new(command.clone()), serial);
            assert!(run(&mut page, pressed(None)).tasks().is_empty(), "{command:?}");
            assert_eq!(run(&mut page, pressed(Some(7))).tasks().len(), 1, "{command:?}");
        }
    }
}
