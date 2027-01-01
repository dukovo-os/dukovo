// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The address: the steps to the folder, or a field with its path.

use std::sync::atomic::Ordering;

use dukui::prelude::*;
use dukui::style::Token;
use dukui::{icon, menu};
use file_kit::places::{self, Step, Where};

use super::{drops, name_at};
use crate::acts::FieldId;
use crate::address::field::{Astray, Field};
use crate::commands::{About, AtlasCommand, MenuOf, OnAddress, Said};
use crate::common::Common;
use crate::look::{Face, Ground, Sign, ground, press, sign, sized, steps};
use crate::pane::Pane;
use crate::window::Atlas;

/// How high the field is, in points.
const HEIGHT: f64 = 24.0;
/// The icon in front, and the arrows between the steps.
const ICON: f64 = 14.0;
const ARROW: f64 = 9.0;

/// The address of `pane`.
pub fn address(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    match &pane.field {
        Some(field) => written(pane, field),
        None => as_steps(atlas, pane),
    }
    .width(Length::Fill)
}

fn said(pane: &Pane, said: OnAddress) -> AtlasCommand {
    AtlasCommand::Pane(pane.id(), Said::Address(said))
}

fn written(pane: &Pane, field: &Field) -> Element<AtlasCommand> {
    let id = pane.id();
    let typed = move |text| AtlasCommand::Pane(id, Said::Address(OnAddress::Typed(text)));
    let line = text_field(&field.text, typed).mono();
    // One that began with a typed letter goes on after it.
    let line = if field.is_begun { line.caret_at_end() } else { line.selected() };
    line.suggestions(move |atlas: &Atlas, _: &str| found(atlas, id))
        .tab_completes()
        .on_submit(said(pane, OnAddress::Enter))
        .on_cancel(said(pane, OnAddress::Leave))
        .id(FieldId(id, field.again))
        .popover(
            field.wrong.is_some(),
            |_| said(pane, OnAddress::Read),
            || field.wrong.as_ref().map_or_else(Element::empty, |wrong| astray(pane, wrong)),
        )
        .leaves_keyboard()
        .popover_edge(Token::Warn)
        .own_focus_ring()
}

/// Why the path that was entered leads nowhere, with a link to the folder
/// that may have been meant.
fn astray(pane: &Pane, wrong: &Astray) -> Element<AtlasCommand> {
    let near = wrong.near.as_ref().map(|near| {
        let go = AtlasCommand::Pane(pane.id(), Said::Go(near.at.clone()));
        let question = text(near.question.clone()).filled_in(Token::Link);
        press(Face::Step, near.question.clone(), go).holds(question)
    });
    wrap![text(wrong.why.clone()), near].spacing(Space::Tight)
}

fn found(atlas: &Atlas, id: crate::pane::PaneId) -> Vec<dukui::Suggestion<AtlasCommand>> {
    let field = atlas.pane(id).and_then(|pane| pane.field.as_ref());
    let found = field.map_or_default(|field| &field.found[..]);
    found.iter().map(|path| dukui::Suggestion::new(path.as_str()).icon("folder")).collect()
}

fn as_steps(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let all = match pane.place() {
        Where::Folder(path) => common.places().steps(path),
        Where::Administrator(path) => as_administrator(common.places().steps(path)),
        Where::Computer => vec![Step { to: Where::Computer, words: places::computer() }],
        Where::Trash => vec![Step { to: Where::Trash, words: places::trash() }],
        Where::Recent => vec![Step { to: Where::Recent, words: places::recent() }],
        Where::Shared => vec![Step { to: Where::Shared, words: places::shared() }],
        Where::Network => vec![Step { to: Where::Network, words: places::network() }],
        place @ Where::Search(search) => {
            vec![Step { to: place.clone(), words: search.address(common.places()) }]
        }
        place @ Where::Earlier(was) => {
            let name = common.places().words(&was.now());
            vec![Step { to: place.clone(), words: was.address(name, atlas.now) }]
        }
        place @ Where::Photos(path) => {
            let page = Step { to: place.clone(), words: places::photos() };
            common.places().steps(path).into_iter().chain([page]).collect()
        }
    };
    let (_, icon) = name_at(pane.place(), common.places(), atlas.now);
    let begin = choices(pane, first_places(atlas));
    let begin = menu::Menu::untitled(|entries| entries.push(begin));
    let lead =
        row![sized(icon::decorative(icon), ICON), arrow(pane, 0, t!("atlas-places"), begin, None),];
    let dots = MenuOf::Dots(pane.id());
    let above = row![
        press(Face::Step, t!("atlas-steps-above"), AtlasCommand::Opens(dots))
            .opens(false)
            .holds(text(Text::verbatim("…")).padding(Inset::vertical(1.0).horizontal(3.0)))
            .id(dots)
            .context_menu(steps_above(pane, &all)),
        row![sign(Sign::Beneath, ARROW, Token::Muted)]
            .padding(Inset::vertical(4.0).horizontal(6.0)),
    ];
    let row = |part: Element<_>| part.spacing(Space::Tight).align(Align::Center);
    let units = all.iter().enumerate().map(|(at, step)| {
        let beneath = match pane.beneath.as_ref().filter(|(of, _)| *of == at + 1) {
            Some((_, folders)) => listed(pane, folders),
            None => menu::Menu::untitled(|_| {}),
        };
        let words = t!("atlas-folders-in", name = step.words.clone());
        let drives =
            || menu::Menu::untitled(|entries| entries.push(choices(pane, drives(&common))));
        let behind = match &step.to {
            to @ (Where::Folder(_) | Where::Earlier(_)) => {
                Some(arrow(pane, at + 1, words, beneath, Some(to.clone())))
            }
            Where::Computer => Some(arrow(pane, at + 1, t!("atlas-drives"), drives(), None)),
            Where::Network => {
                let there = menu::Menu::untitled(|entries| {
                    entries.push(choices(pane, on_network(&common)));
                });
                Some(arrow(pane, at + 1, words, there, None))
            }
            Where::Administrator(_)
            | Where::Trash
            | Where::Recent
            | Where::Shared
            | Where::Search(_)
            | Where::Photos(_) => None,
        };
        // Where there is no room for both, the name ends sooner.
        let behind = behind.map(|arrow| arrow.shrink_priority(1));
        row(row![self::step(atlas, pane, step), behind]).key(at)
    });
    let empty = said(pane, OnAddress::Edit);
    let steps =
        steps(&pane.folded, row(lead).key("lead"), row(above).key("above"), units.collect(), empty);
    ground(
        Ground::Field { past: pane.was().is_some() },
        steps.padding(Inset::default().horizontal(6.0)),
    )
    .height(Length::Fixed(HEIGHT))
}

/// A step, which takes files and has a menu.
fn step(atlas: &Atlas, pane: &Pane, step: &Step) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let about = About::Place(step.to.clone());
    let around = atlas.around(&common, pane, &[], &[]);
    let around = file_kit::menus::Around { at: &step.to, ..around };
    let go = AtlasCommand::Pane(pane.id(), Said::Go(step.to.clone()));
    let middle = AtlasCommand::OpenTab(step.to.clone());
    let step_menu = atlas.context(&common, around.step(), &about);
    let element = press(Face::Step, step.words.clone(), go)
        .middle(middle)
        .holds(text(step.words.clone()).single_line().padding(Inset::vertical(1.0).horizontal(3.0)))
        .context_menu(step_menu);
    drops::onto(element, &step.to)
}

/// The arrow behind a step, which lists what is beneath it.
fn arrow(
    pane: &Pane,
    at: usize,
    name: Text,
    menu: ContextMenu<AtlasCommand>,
    above: Option<Where>,
) -> Element<AtlasCommand> {
    let id = MenuOf::Arrow(pane.id(), at);
    let lists = match above {
        Some(above) => said(pane, OnAddress::Beneath(at, above)),
        None => AtlasCommand::Opens(id),
    };
    press(Face::Step, name, lists)
        .opens(false)
        .holds(
            row![sign(Sign::Beneath, ARROW, Token::Muted)]
                .padding(Inset::vertical(4.0).horizontal(6.0)),
        )
        .id(id)
        .context_menu(menu)
}

fn listed(pane: &Pane, folders: &[crate::address::beneath::Beneath]) -> ContextMenu<AtlasCommand> {
    let folders = folders.iter().map(|one| (one.words.clone(), one.icon, one.to.clone()));
    menu::Menu::untitled(|entries| entries.push(choices(pane, folders)))
}

/// The lines of a menu that go to `places`.
pub(super) fn choices(
    pane: &Pane,
    places: impl IntoIterator<Item = (Text, &'static str, Where)>,
) -> Vec<menu::Entry<AtlasCommand>> {
    let line = |(words, icon, to)| {
        let go = AtlasCommand::Pane(pane.id(), Said::Go(to));
        item(AtlasCommand::choice(words, icon, go))
    };
    places.into_iter().map(line).collect()
}

/// Where one can begin: the home, the recent files, the drives, the phones,
/// other computers and, but in a chooser, the Trash.
pub(super) fn first_places(atlas: &Atlas) -> Vec<(Text, &'static str, Where)> {
    let common = &*atlas.common.get();
    let home = Where::Folder(common.places().home().to_owned());
    let named = |to: Where| {
        let (words, icon) = name_at(&to, common.places(), atlas.now);
        (words, icon, to)
    };
    let trash = atlas.chooser.is_none().then(|| named(Where::Trash));
    let first = [named(home), named(Where::Recent), named(Where::Computer)];
    let network = common.may_connect().then(|| named(Where::Network));
    first.into_iter().chain(drives(common)).chain(network).chain(trash).collect()
}

/// The places on other computers.
fn on_network(common: &Common) -> impl Iterator<Item = (Text, &'static str, Where)> {
    common.others().places().iter().map(|place| {
        let (places, path) = (common.places(), &place.path);
        (places.words(path), places.icon(path), Where::Folder(path.clone()))
    })
}

/// The drives that can be looked into, and the phones.
fn drives(common: &Common) -> impl Iterator<Item = (Text, &'static str, Where)> {
    let drives = common.drives().all().iter().filter_map(|drive| {
        Some((drive.words(), drive.icon(), Where::Folder(drive.path()?.to_owned())))
    });
    let phones = common.phones_there().unwrap_or_default().iter().map(|phone| {
        let (places, path) = (common.places(), &phone.path);
        (places.words(path), places.icon(path), Where::Folder(path.clone()))
    });
    drives.chain(phones)
}

/// The steps that the row has no room for, the nearest first.
fn steps_above(pane: &Pane, all: &[Step]) -> impl Fn(&Atlas) -> ContextMenu<AtlasCommand> + use<> {
    let (id, all) = (pane.id(), all.to_vec());
    move |atlas| {
        menu::Menu::untitled(|entries| {
            let Some(pane) = atlas.pane(id) else { return };
            for step in all.iter().take(pane.folded.load(Ordering::Relaxed)).rev() {
                let (_, icon) = name_at(&step.to, atlas.common.get().places(), atlas.now);
                let go = AtlasCommand::Pane(id, Said::Go(step.to.clone()));
                entries.push(item(AtlasCommand::choice(step.words.clone(), icon, go)));
            }
        })
    }
}

/// `steps` as they are gone when an administrator lets the person look:
/// what is beneath stays with that, and what is above does not need it.
fn as_administrator(mut steps: Vec<Step>) -> Vec<Step> {
    if let Some(Step { to: to @ Where::Folder(_), .. }) = steps.last_mut()
        && let Where::Folder(path) = std::mem::replace(to, Where::Computer)
    {
        *to = Where::Administrator(path);
    }
    steps
}
