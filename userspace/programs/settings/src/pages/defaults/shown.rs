// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page as it shows for what is known: the boxes of the tasks, the list
//! of kinds, and the line of each app.

use std::borrow::Cow;

use dukui::icon::decorative;
use dukui::prelude::*;
use file_kit::names;
use file_work::apps::Held;
use file_work::split;
use launchers::openers::Opener;

use super::table::{Kind, Opened, Table, Task, endings};
use super::{Defaults, DefaultsCommand, FIELD, NOTHING, SEVERAL, SYSTEMS};
use crate::look::{Face, Ground, press};
use crate::pages::power::heading;
use crate::rows::{COMBO, TARGET, labeled};

/// How wide the field is that finds a kind, the list, and in a row of it the
/// endings and the box.
const FIND: f64 = 300.0;
const LIST: f64 = 770.0;
const ENDINGS: f64 = 90.0;
const BOX: f64 = 220.0;

/// The icon of a kind, across.
const ICON: f64 = 20.0;

/// The room between two rows.
const BETWEEN: f64 = 10.0;

/// The most files that the question names.
const NAMED_MOST: usize = 5;

/// All of the page.
pub(super) fn page(defaults: &Defaults) -> Element<DefaultsCommand> {
    let trouble = defaults.trouble.clone().map(|why| {
        let bar = info_bar(InfoKind::Error, why).command(DefaultsCommand::Dismiss);
        bar.into_element().key("trouble")
    });
    let known = defaults.table.as_ref().map(|table| {
        col![
            heading(t!("defaults-for"), false),
            tasks(table),
            heading(t!("defaults-kinds"), false),
            kinds(table, &defaults.asked),
            by_app(defaults, table),
        ]
        .spacing(BETWEEN)
        .into_element()
        .key("known")
    });
    col![trouble, known].spacing(BETWEEN).dialog(question(defaults))
}

/// What `app` is called. The system's own say so where `systems`.
fn name(app: &Opener, systems: bool) -> Text {
    let name = Text::data(&app.name);
    match app {
        Opener { terminal: true, .. } => t!("defaults-in-terminal", app = name),
        Opener { key: None, .. } if systems => t!("defaults-part-of-dukovo", app = name),
        _ => name,
    }
}

/// The box that shows `now` and offers `apps`, and before them `now` if it
/// is no app, after them that the system's choice counts again if `chosen`.
/// Where there is room for it, as `is_wide` says, the system's own say so.
fn choices(
    now: &str,
    apps: &[&Opener],
    (chosen, is_wide): (bool, bool),
    label: &Text,
    make: impl Fn(String) -> DefaultsCommand,
) -> Element<DefaultsCommand> {
    let no_app = [NOTHING, SEVERAL].into_iter().filter(|word| *word == now);
    let offered = no_app.chain(apps.iter().map(|app| app.launcher.as_str()));
    let of = offered.chain(chosen.then_some(SYSTEMS)).map(str::to_owned);
    dukui::choice(now.to_owned(), make)
        .of(of)
        .label(|word: &String| match word.as_str() {
            NOTHING => t!("defaults-nothing"),
            SEVERAL => t!("defaults-several"),
            SYSTEMS => t!("defaults-systems"),
            launcher => {
                let app = apps.iter().find(|app| app.launcher == launcher);
                app.map_or_else(|| Text::data(launcher), |app| name(app, is_wide))
            }
        })
        .combo()
        .accessible_name(label.clone())
}

/// A box for each task, and what opens folders.
fn tasks(table: &Table) -> Element<DefaultsCommand> {
    let shown = Task::ALL.into_iter().filter_map(|task| {
        let apps = table.apps_for(task);
        if apps.is_empty() && !task.always_shows() {
            return None;
        }
        let now = match table.opens(task) {
            Opened::Nothing => NOTHING,
            Opened::By(app) => &app.launcher,
            Opened::BySeveral => SEVERAL,
        };
        let chosen = !table.chosen_of(task).is_empty();
        let make = move |word| DefaultsCommand::Task(task, word);
        let choice = choices(now, &apps, (chosen, true), &task.words(), make);
        Some(labeled(Some(&task.words()), choice.width(Length::Fixed(COMBO))).key(task))
    });
    let folders = labeled(Some(&t!("defaults-folders")), text(t!("atlas")).into_element());
    col(shown.chain([folders.key("folders")])).spacing(BETWEEN)
}

/// The field that finds a kind, and what it found.
fn kinds(table: &Table, asked: &str) -> Element<DefaultsCommand> {
    let (found, more) = table.find(asked);
    let field = search_field(asked, DefaultsCommand::Find)
        .placeholder(t!("defaults-find"))
        .id(FIELD)
        .width(Length::Fixed(FIND));
    let list = if found.is_empty() {
        text(t!("defaults-none-found")).caption().into_element()
    } else {
        let rows = found.into_iter().map(|kind| kind_row(kind).key(kind.name.clone()));
        Ground::Edge.under(col(rows).spacing(0.0)).max_width(LIST)
    };
    let more = (more > 0).then(|| text(t!("defaults-more-kinds", more = more)).caption());
    col![field, list, more].spacing(BETWEEN)
}

fn kind_row(kind: &Kind) -> Element<DefaultsCommand> {
    let opens = if kind.installs {
        text(t!("defaults-install")).into_element()
    } else {
        let now = kind.first().map_or(NOTHING, |app| &app.launcher);
        let apps: Vec<&Opener> = kind.apps.iter().collect();
        let its = kind.name.clone();
        let make = move |word| DefaultsCommand::Kind(its.clone(), word);
        choices(now, &apps, (kind.is_chosen(), false), &kind.words, make)
    };
    let row = row![
        decorative(kind.icon).width(Length::Fixed(ICON)).height(Length::Fixed(ICON)),
        text(kind.words.clone()).single_line().width(Length::Fill),
        text(Text::data(&endings(kind))).caption().width(Length::Fixed(ENDINGS)),
        opens.width(Length::Fixed(BOX)),
    ]
    .spacing(12.0)
    .align(Align::Center)
    .padding(5.0);
    Ground::Line.under(row)
}

/// The ID of the bundle that the launcher `launcher` is of, by which docd
/// knows the app; its own for a program of the system's.
fn app_id(launcher: &str) -> &str {
    launcher.split_once('/').map_or(launcher, |(id, _)| id)
}

/// What the app with the ID `id` is called.
fn called(defaults: &Defaults, id: &str) -> Text {
    let apps = defaults.store.get().apps();
    let name = apps.iter().find(|app| app_id(&app.id) == id).map(|app| Text::data(&app.name));
    name.unwrap_or_else(|| Text::data(id))
}

/// The name of the file that an app has as `held`.
fn file(held: &Held) -> Cow<'_, str> {
    names::shown(split(&held.place).map_or(&held.place, |(_, name)| name))
}

/// A line for each app that opens something by itself, and after those one
/// for each other that has files.
fn by_app(defaults: &Defaults, table: &Table) -> Option<Element<DefaultsCommand>> {
    let mut rows = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (app, kinds) in table.by_app() {
        let opens = opens(app, &kinds);
        // Two launchers of one app have the same files.
        let id = app_id(&app.launcher);
        let has = if seen.contains(&id) { None } else { has(defaults, id) };
        seen.push(id);
        let both = col![opens, has].spacing(0.0).into_element();
        rows.push(app_row(&name(app, false), both).key(app.launcher.clone()));
    }
    for held in &defaults.held {
        if !seen.contains(&held.app.as_str()) {
            seen.push(&held.app);
            let has = has(defaults, &held.app)?;
            rows.push(app_row(&called(defaults, &held.app), has).key(held.app.clone()));
        }
    }
    if rows.is_empty() {
        return None;
    }
    let heading = heading(t!("defaults-by-app"), false);
    Some(col![heading, col(rows).spacing(BETWEEN)].spacing(BETWEEN).into_element().key("by-app"))
}

/// What is said of the app `called`, in a group of its own: the links of two
/// apps have the same words.
fn app_row(called: &Text, said: Element<DefaultsCommand>) -> Element<DefaultsCommand> {
    labeled(Some(called), said).accessible_name(called.clone())
}

/// `said` and what is done about it, as high as a finger needs it.
fn line(said: Text, link: Element<DefaultsCommand>) -> Element<DefaultsCommand> {
    row![wrap![text(said), link].spacing(Space::Tight)].align(Align::Center).min_height(TARGET)
}

/// What `app` opens by itself, which are `kinds`, and what changes that.
fn opens(app: &Opener, kinds: &[&Kind]) -> Option<Element<DefaultsCommand>> {
    let first = kinds.first()?.short();
    let said = match kinds.len() - 1 {
        0 => t!("defaults-opens", kind = first),
        more => t!("defaults-opens-more", kind = first, more = more),
    };
    let change = press(Face::Word, t!("defaults-change"), DefaultsCommand::Of(app.name.clone()));
    Some(line(said, change.into_element()))
}

/// Which files the app with the ID `id` can use, and what takes them back.
fn has(defaults: &Defaults, id: &str) -> Option<Element<DefaultsCommand>> {
    let mut held = defaults.held.iter().filter(|held| held.app == id);
    let first = Text::data(&file(held.next()?));
    let said = match held.count() {
        0 => t!("defaults-has", file = first),
        more => t!("defaults-has-more", file = first, more = more),
    };
    let take = DefaultsCommand::TakeBack(id.to_owned());
    Some(line(said, press(Face::Word, t!("defaults-take-back"), take).into_element()))
}

/// Whether the files are taken back from the app that is asked about.
fn question(defaults: &Defaults) -> Option<Dialog<DefaultsCommand>> {
    let id = defaults.question.as_ref()?;
    let held: Vec<&Held> = defaults.held.iter().filter(|held| held.app == *id).collect();
    let named: Vec<_> = held.iter().take(NAMED_MOST).map(|held| file(held)).collect();
    let named = Text::data(&named.join(", "));
    let files = match held.len().saturating_sub(NAMED_MOST) {
        0 => named,
        more => t!("defaults-files-more", files = named, more = more),
    };
    let app = called(defaults, id);
    let dialog = task_dialog(t!("defaults-take-back-ask", app = app.clone(), count = held.len()))
        .content(t!("defaults-take-back-note", files = files, app = app))
        .button(DefaultsCommand::TakeBackSo(id.clone()))
        .on_cancel(DefaultsCommand::Leave)
        .cancel_words(t!("defaults-leave"));
    Some(dialog)
}
