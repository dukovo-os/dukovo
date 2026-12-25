// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Startup apps: what starts at a sign-in, each with a switch and the time
//! it took last, and whether the apps that were open start again. The
//! desktop starts them (desktopd(8)); an app cannot add itself. One that
//! was removed since is passed over at a sign-in, which its row says.

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::text::contains;
use serde_json::Value;

use super::added::{STARTUP_MOST, in_list};
use super::{Group, Page};
use crate::key::Key::{self, Desktop};
use crate::look::Ground;
use crate::rows::{Row, note, own, switch};
use crate::store::{App, Store};

const STARTUP: Key = Desktop("session.startup");
const OFF: Key = Desktop("session.startup_off");

/// How wide the list is at the most, and a row's switch.
const LIST: f64 = 560.0;
const SWITCH: f64 = 36.0;

pub(super) const PAGE: Page = Page {
    id: "startup-apps",
    group: Group::Apps,
    title: || t!("startup-apps"),
    words: || t!("startup-apps-words"),
    rows,
    stays,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        note(t!("startup-apps-note")),
        own("startup-apps", [STARTUP, OFF], List::new)
            .words(t!("startup-apps"))
            .words(t!("startup-apps-words")),
        switch(Desktop("session.open_again"), t!("open-again")).label(t!("sign-in")),
    ]
}

/// The person chose these apps, which putting the page back leaves.
fn stays(key: Key, _built: &Value, value: &Value, _plugged: Option<&[String]>) -> Option<Value> {
    (key == STARTUP || key == OFF).then(|| value.clone())
}

/// What is done with the list.
#[derive(Clone, Debug, PartialEq)]
enum ListCommand {
    /// The app starts, or waits.
    Starts(String, bool),
    Remove(String),
    /// The list of the apps to add shows, or does not.
    Pick(bool),
    /// What is searched for there.
    Asked(String),
    Add(String),
    /// The settings changed.
    Look,
}

impl Commands for ListCommand {
    fn id(&self) -> &'static str {
        match self {
            ListCommand::Starts(..) => "startup.starts",
            ListCommand::Remove(_) => "startup.remove",
            ListCommand::Pick(_) => "startup.pick",
            ListCommand::Asked(_) => "startup.asked",
            ListCommand::Add(_) => "startup.add",
            ListCommand::Look => "startup.look",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            // The app's name stands after its icon, not at the switch.
            ListCommand::Starts(..) => Text::verbatim(""),
            ListCommand::Remove(_) => t!("startup-remove"),
            ListCommand::Pick(_) => t!("startup-add"),
            ListCommand::Asked(_) => t!("startup-search"),
            _ => return None,
        })
    }
}

impl SetsValue<bool> for ListCommand {
    fn with_value(self, value: bool) -> ListCommand {
        match self {
            ListCommand::Starts(id, _) => ListCommand::Starts(id, value),
            ListCommand::Pick(_) => ListCommand::Pick(value),
            other => other,
        }
    }
}

impl SetsValue<String> for ListCommand {
    fn with_value(self, value: String) -> ListCommand {
        match self {
            ListCommand::Asked(_) => ListCommand::Asked(value.chars().take(100).collect()),
            other => other,
        }
    }
}

struct List {
    store: Shared<Store>,
    picks: bool,
    asked: String,
}

/// The IDs in the list of `key`.
fn ids(store: &Store, key: Key) -> Vec<String> {
    serde_json::from_value(store.value(key)).unwrap_or_default()
}

/// The icon of the set that stands for the launcher `id`, one of the
/// person's own if `own`.
pub(super) fn icon(id: &str, own: bool) -> &'static str {
    match id {
        "settings" => "preferences-system",
        "help" => "help-browser",
        _ if own || id == "terminal" => "utilities-terminal",
        _ => "application-x-executable",
    }
}

/// The time `ms` as the page says it.
fn took(ms: u64) -> Text {
    let seconds = format!("{}.{}", ms / 1000, ms % 1000 / 100);
    t!("startup-took", seconds = Text::data(&seconds))
}

impl List {
    fn new(store: Shared<Store>) -> List {
        List { store, picks: false, asked: String::new() }
    }

    fn row(store: &Store, apps: &[App], id: &str, off: bool) -> Element<ListCommand> {
        let app = apps.iter().find(|app| app.id == id);
        let name = app.map_or(id, |app| &app.name);
        // One of the person's own is a file of theirs; of another it is only
        // sure that it is gone once the installed apps are known.
        let sure = id.starts_with("own/") || store.knows_installed() == Some(true);
        if app.is_none() && sure && !store.has_app(id) {
            return Self::gone(id);
        }
        let picture = icon(id, app.is_some_and(|app| app.own));
        let its = id.to_owned();
        let tick = toggle(!off, move |on| ListCommand::Starts(its.clone(), on))
            .switch()
            .accessible_name(Text::data(name));
        let time = store.took(id).filter(|_| !off).map(|ms| text(took(ms)).caption());
        let row = row![
            tick,
            decorative(picture).width(Length::Fixed(22.0)).height(Length::Fixed(22.0)),
            text(Text::data(name)).single_line().width(Length::Fill),
            time,
            button(ListCommand::Remove(id.to_owned()))
                .accessible_name(t!("startup-remove-app", name = Text::data(name))),
        ]
        .spacing(12.0)
        .align(Align::Center)
        .padding(6.0);
        Ground::Line.under(row)
    }

    /// The row of an app that is not on the computer: nothing of it can
    /// start, so it has no switch.
    fn gone(id: &str) -> Element<ListCommand> {
        let row = row![
            Element::empty().width(Length::Fixed(SWITCH)),
            decorative(icon(id, false)).width(Length::Fixed(22.0)).height(Length::Fixed(22.0)),
            text(Text::data(id)).single_line().width(Length::Fill),
            text(t!("startup-gone")).caption(),
            button(ListCommand::Remove(id.to_owned()))
                .accessible_name(t!("startup-remove-app", name = Text::data(id))),
        ]
        .spacing(12.0)
        .align(Align::Center)
        .padding(6.0);
        Ground::Line.under(row)
    }

    /// What the picker says where it has no app to offer.
    fn none_found(&self, apps: &[App], marked: &[String]) -> Option<Text> {
        let mut found = self.matching(apps, marked);
        if found.next().is_some() {
            return None;
        }
        let asked = !self.asked.trim().is_empty();
        Some(if asked { t!("startup-none-called") } else { t!("startup-all-added") })
    }

    /// The apps that can be added and are called by what was typed, also
    /// without the accents of their names.
    fn matching<'a>(
        &'a self,
        apps: &'a [App],
        marked: &'a [String],
    ) -> impl Iterator<Item = &'a App> {
        let asked = self.asked.trim();
        apps.iter()
            // One in the making is started from its folder's terminal.
            .filter(|app| !marked.contains(&app.id) && !app.is_developed())
            .filter(move |app| contains(&app.name, asked))
    }

    /// The apps that can be added and are called by what was typed.
    fn offers(&self, apps: &[App], marked: &[String]) -> Element<ListCommand> {
        let found = self.matching(apps, marked).map(|app| {
            let add = button(ListCommand::Add(app.id.clone()))
                .content(text(Text::data(&app.name)).single_line())
                .accessible_name(Text::data(&app.name))
                .width(Length::Fill);
            add.into_element().key(app.id.clone())
        });
        let none = self.none_found(apps, marked).map(|why| text(why).caption().key("none"));
        let unknown = (self.store.get().knows_installed() == Some(false))
            .then(|| text(t!("startup-unknown")).caption().key("unknown"));
        let said = none.into_iter().chain(unknown).map(IntoElement::into_element);
        col![
            search_field(&self.asked, ListCommand::Asked).placeholder(t!("startup-search")),
            scroll(dukui::col(found.chain(said)).spacing(2.0)).height(Length::Fixed(180.0)),
        ]
        .spacing(6.0)
        .max_width(LIST)
    }
}

impl Component for List {
    type Command = ListCommand;

    fn view(&self) -> Element<ListCommand> {
        let store = self.store.get();
        let apps = store.apps();
        let (marked, off) = (ids(&store, STARTUP), ids(&store, OFF));
        let rows =
            marked.iter().map(|id| Self::row(&store, &apps, id, off.contains(id)).key(id.clone()));
        let list = if marked.is_empty() {
            text(t!("startup-none")).into_element()
        } else {
            Ground::Edge.under(dukui::col(rows).spacing(0.0)).max_width(LIST)
        };
        let add = button(ListCommand::Pick(!self.picks));
        let offers = self.picks.then(|| self.offers(&apps, &marked));
        col![list, row![add], offers].spacing(12.0)
    }

    fn command_state(&self, command: &ListCommand) -> CommandState {
        let store = self.store.get();
        let switches = matches!(command, ListCommand::Starts(..));
        if store.is_fixed(STARTUP) || switches && store.is_fixed(OFF) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        match command {
            ListCommand::Pick(true) if ids(&store, STARTUP).len() >= STARTUP_MOST => {
                CommandState::unavailable(t!("startup-full", most = STARTUP_MOST))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<ListCommand> {
        subscriptions![changes(&self.store, ListCommand::Look)]
    }

    fn run(&mut self, command: ListCommand, cx: &mut Cx<List>) {
        match command {
            ListCommand::Starts(id, on) => {
                cx.send(&self.store, in_list(OFF, id, !on, STARTUP_MOST));
            }
            ListCommand::Remove(id) => {
                cx.send(&self.store, in_list(STARTUP, id.clone(), false, STARTUP_MOST));
                cx.send(&self.store, in_list(OFF, id, false, STARTUP_MOST));
            }
            ListCommand::Pick(picks) => {
                self.picks = picks;
                self.asked.clear();
            }
            ListCommand::Asked(asked) => {
                let store = self.store.get();
                let (apps, marked) = (store.apps(), ids(&store, STARTUP));
                drop(store);
                let had = self.none_found(&apps, &marked);
                self.asked = asked;
                let none = self.none_found(&apps, &marked);
                if let Some(why) = none.filter(|why| had.as_ref() != Some(why)) {
                    cx.announce(why);
                }
            }
            ListCommand::Add(id) => {
                self.picks = false;
                cx.send(&self.store, in_list(STARTUP, id.clone(), true, STARTUP_MOST));
                if ids(&self.store.get(), OFF).contains(&id) {
                    cx.send(&self.store, in_list(OFF, id, false, STARTUP_MOST));
                }
            }
            ListCommand::Look => {}
        }
    }
}
