// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the page shows the apps, one of them, and a page of its settings. The
//! texts of an app are a stranger's: each stands by itself, so that none
//! changes how the words around it read.

use dukui::format::{self, DateStyle};
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::{TextAlign, Weight};
use manifest::bundle::settings::value::{SettingValue, shown};
use manifest::bundle::settings::{SettingsPage, SettingsRow};

use super::asks::Keeps;
use super::{
    At, ButtonOf, Facts, Installed, InstalledCommand, Place, Typing, app_id, called, launcher_of,
    pages_of, title_of,
};
use crate::look::{Face, Ground, press};
use crate::pages::permissions::PermissionsCommand;
use crate::pages::power::heading;
use crate::rows::{COMBO, NUMBER, TARGET, TRACK, labeled};

/// How wide the rows of an app's settings are at the most, and what else is
/// on the page.
const ROWS: f64 = 640.0;
const WIDE: f64 = 820.0;

/// How large the picture of an app is in the list, and in the head of its
/// own page.
const PICTURE: f64 = 28.0;
const HEAD: f64 = 40.0;

/// How wide a field of text is.
const FIELD: f64 = 320.0;

/// The most steps between the ends of a number that a slider is for: with
/// more, a finger or a pointer hits none of them.
const STEPS_MOST: i64 = 1000;

/// The name that the control of a row of an app's page is found by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct RowOf(pub(super) String);

/// `number` of a row with `decimals`, as a control has it.
fn number(number: i64, decimals: u8) -> f64 {
    shown(number, usize::from(decimals)).parse().unwrap_or_default()
}

/// What a control's `number` is, counted as the row counts it.
#[expect(clippy::cast_possible_truncation, reason = "a row's numbers are under 2^53")]
pub(super) fn counted(number: f64, decimals: u8) -> i64 {
    (number * 10_f64.powi(i32::from(decimals))).round() as i64
}

impl Installed {
    pub(super) fn drawn(&self) -> Element<InstalledCommand> {
        let why = self.why.as_ref().map(|why| info_bar(InfoKind::Error, why.clone()));
        let what = match &self.at {
            At::List => self.list(),
            At::App(id) => self.app(id, None),
            At::Page(id, page) => self.app(id, Some(page)),
        };
        col![why, what].spacing(10.0).max_width(WIDE)
    }

    /// The app's own picture, or the plain one until it is there, with the
    /// wrench on that of an app in the making.
    fn picture(&self, id: &str, size: f64) -> Element<InstalledCommand> {
        super::picture(self.pictures.get(id).and_then(Option::as_ref), id, size)
    }

    /// The apps, by name.
    fn list(&self) -> Element<InstalledCommand> {
        let store = self.store.get();
        let mut apps: Vec<(String, String, String)> = Vec::new();
        for launcher in store.bundles().iter().filter(|launcher| launcher.listed) {
            let id = app_id(launcher);
            if apps.iter().all(|(known, ..)| known != id) {
                apps.push((id.to_owned(), called(&store, id), launcher.version.clone()));
            }
        }
        for adds in store.adds() {
            if apps.iter().all(|(known, ..)| *known != adds.id) {
                apps.push((adds.id.clone(), called(&store, &adds.id), adds.version.clone()));
            }
        }
        apps.sort_by(|a, b| collate::compare(&a.1, &b.1));
        if apps.is_empty() {
            let none = match store.knows_installed() {
                Some(false) => t!("startup-unknown"),
                _ => t!("installed-none"),
            };
            return text(none).into_element();
        }
        let last = apps.len() - 1;
        let rows = apps.into_iter().enumerate().map(|(at, (id, name, version))| {
            let open = press(Face::Word, Text::data(&name), InstalledCommand::Open(id.clone()));
            let line = row![
                self.picture(&id, PICTURE),
                row![open].width(Length::Fill),
                text(t!("installed-version", version = Text::data(&version))).caption(),
            ];
            let line = line.spacing(11.0).align(Align::Center).padding(8.0).width(Length::Fill);
            let line = if at == last { line } else { Ground::Line.under(line) };
            line.key(id)
        });
        let rows = Ground::Edge.under(dukui::col(rows).spacing(0.0).width(Length::Fill));
        col![text(t!("installed-note")).caption(), rows].spacing(10.0)
    }

    /// The version, the maker and the day of the app `id`, as far as they are
    /// known, under the app's name and beside its picture.
    fn head(&self, id: &str, name: &str) -> Element<InstalledCommand> {
        let store = self.store.get();
        let launcher = launcher_of(&store, id);
        let version = self.app.as_ref().map(|app| app.version.clone());
        let version = version.or_else(|| launcher.map(|launcher| launcher.version.clone()));
        let name = match version.filter(|version| !version.is_empty()) {
            Some(version) => {
                t!("installed-of", name = Text::data(name), version = Text::data(&version))
            }
            None => Text::data(name),
        };
        let Facts { maker, since, .. } = &self.facts;
        let known = || launcher.map(|launcher| &launcher.publisher).filter(|its| !its.is_empty());
        let maker = maker.as_ref().or_else(known).map(|maker| Text::data(maker));
        let since = since.map(|day| {
            let this_year = day.year() == dukui::system::today().year();
            if this_year { format::long_month_day(day) } else { format::date(day, DateStyle::Long) }
        });
        let said = match (maker, since) {
            (Some(maker), Some(day)) => Some(t!("installed-by-since", maker = maker, day = day)),
            (Some(maker), None) => Some(maker),
            (None, Some(day)) => Some(t!("installed-since", day = day)),
            (None, None) => None,
        };
        let opened = self.may_use.as_ref().and_then(|its| its.opened());
        let said = match (said, opened) {
            (Some(said), Some(opened)) => {
                Some(t!("installed-and-opened", said = said, opened = opened))
            }
            (said, opened) => said.or(opened),
        };
        let style = TextStyle::body().weight(Weight::Semibold);
        let words = col![text(name).style(style), said.map(|said| text(said).caption())];
        row![self.picture(id, HEAD), words.spacing(1.0).width(Length::Fill)]
            .spacing(12.0)
            .align(Align::Center)
    }

    /// The app `id`, or its page of the ID `page`, under the app's own name
    /// and picture whatever the page is called.
    fn app(&self, id: &str, page: Option<&str>) -> Element<InstalledCommand> {
        let name = called(&self.store.get(), id);
        let body = match &self.app {
            None => Element::empty(),
            Some(app) => {
                let pages = pages_of(app);
                match pages.iter().find(|its| page.is_some_and(|page| its.id == *page)) {
                    Some(page) => self.page(page, &name),
                    None => {
                        let keeps = self.facts.keeps.map(files);
                        col![self.also(app), keeps, Self::pages(&pages, &name)].spacing(12.0)
                    }
                }
            }
        };
        // It is asked for by itself, and does not wait for the rest.
        let may_use = self.may_use.as_ref().map(|its| {
            part(its, |page: &mut Installed| page.may_use.as_mut()).on_command(|command| {
                matches!(command, PermissionsCommand::Told(_) | PermissionsCommand::Heard(_))
                    .then_some(InstalledCommand::Looked)
            })
        });
        col![self.head(id, &name), may_use, body]
            .spacing(12.0)
            .key((id.to_owned(), page.map(str::to_owned)))
    }

    /// The ways to the pages of an app's settings.
    fn pages(pages: &[SettingsPage], app: &str) -> Element<InstalledCommand> {
        if pages.is_empty() {
            return text(t!("installed-no-settings")).caption().into_element();
        }
        let ways = pages.iter().map(|page| {
            let name = Text::data(&title_of(page, app));
            button(InstalledCommand::Page(page.id.0.clone()))
                .pill("")
                .content(text(name.clone()).style(TextStyle::caption()))
                .accessible_name(name)
                .key(page.id.0.clone())
        });
        col![heading(t!("installed-settings"), false), wrap(ways).spacing(8.0)].spacing(8.0)
    }

    /// A page of an app's settings: its rows, drawn as this window's own.
    fn page(&self, page: &SettingsPage, app: &str) -> Element<InstalledCommand> {
        let fixed = self.app.as_ref().and_then(|app| app.fixed.as_ref());
        let fixed = fixed.map(|_| text(t!("installed-fixed")).caption());
        let rows = page.rows.iter().map(|row| {
            let id = row.id().0.clone();
            self.one(page, row).key(id)
        });
        let rows = dukui::col(rows).spacing(10.0).max_width(ROWS);
        col![heading(Text::data(&title_of(page, app)), false), fixed, rows].spacing(10.0)
    }

    /// One row of a page.
    fn one(&self, page: &SettingsPage, row: &SettingsRow) -> Element<InstalledCommand> {
        let place: Place = (page.model.0.clone(), row.id().0.clone());
        let name = || RowOf(row.id().0.clone());
        let at = place.clone();
        let set = move |value| InstalledCommand::Set(at.clone(), value);
        let (label, detail, control) = match (row, self.value(&place, row)) {
            (SettingsRow::Heading { title, .. }, _) => {
                return heading(Text::data(&title.0), false);
            }
            (SettingsRow::Button { id, label, detail, command }, _) => {
                let words = Text::data(&label.0);
                let [page, row] = [&page.id, id].map(|id| id.0.clone());
                let (command, label) = (command.0.clone(), label.0.clone());
                let its = ButtonOf { page, row, command, label };
                let press = button(InstalledCommand::Press(its))
                    .content(text(words.clone()).single_line())
                    .accessible_name(words)
                    .id(name());
                return with_detail(None, detail.as_ref().map(|d| &*d.0), row![press]);
            }
            (SettingsRow::Switch { label, detail, .. }, Some(SettingValue::Switch(on))) => {
                let control = toggle(on, move |on| set(SettingValue::Switch(on))).switch();
                (label, detail, control.id(name()))
            }
            (
                SettingsRow::Number { label, detail, min, max, step, decimals, default, .. },
                Some(SettingValue::Number(now)),
            ) => {
                let of = |n: &i64| number(*n, *decimals);
                let (range, by, places) = (of(min)..=of(max), of(step), *decimals);
                let format = NumberFormat::decimal(u32::from(places));
                let at = place.clone();
                let to =
                    move |n: f64| InstalledCommand::Count(at.clone(), places, counted(n, places));
                let field = number_field(of(&now), to.clone())
                    .format(format.range(range.clone()).step(by))
                    .text_align(TextAlign::End)
                    .accessible_name(Text::data(&label.0));
                let track = ((max - min) / step <= STEPS_MOST).then(|| {
                    dukui::slider(of(&now), to)
                        .range(range)
                        .step(by)
                        .page(5.0 * by)
                        .mark(of(default))
                        .accessible_name(Text::data(&label.0))
                        .width(Length::Fill)
                });
                // The field is named as the slider is: this tells them apart.
                let field = field.description(t!("type-number")).width(Length::Fixed(NUMBER));
                let field = field.id(name());
                // As wide as this window's own.
                let both = row![track, field].spacing(10.0).align(Align::Center);
                (label, detail, both.max_width(TRACK + 10.0 + NUMBER))
            }
            (
                SettingsRow::Choice { label, detail, choices, .. },
                Some(SettingValue::Choice(now)),
            ) => {
                let words = |id: &String| {
                    let its = choices.iter().find(|choice| choice.id == *id);
                    Text::data(its.map_or(id, |choice| &choice.label.0))
                };
                let control = dukui::choice(now, move |id| set(SettingValue::Choice(id)))
                    .of(choices.iter().map(|choice| choice.id.0.clone()))
                    .label(words)
                    .combo()
                    .width(Length::Fixed(COMBO));
                (label, detail, control.id(name()))
            }
            (SettingsRow::Text { label, detail, .. }, Some(SettingValue::Text(now))) => {
                let typed = self.typing.as_ref().filter(|typing| typing.place == place);
                let now = typed.map_or(now, |Typing { text, .. }| text.clone());
                let typed = move |text| InstalledCommand::Typed(place.clone(), text);
                (label, detail, text_field(&now, typed).max_width(FIELD).id(name()))
            }
            // A value of another kind than its row: no row gives one.
            _ => return Element::empty(),
        };
        let label = Text::data(&label.0);
        let control = control.accessible_name(label.clone()).min_height(TARGET);
        with_detail(Some(&label), detail.as_ref().map(|detail| &*detail.0), control)
    }
}

/// The files that an app keeps for itself, and the room they take.
fn files(keeps: Keeps) -> Element<InstalledCommand> {
    let Keeps { bytes, files, complete } = keeps;
    let size = format::file_size(bytes);
    // What is not all counted is more than this.
    let size = if complete { size } else { t!("installed-at-least", size = size) };
    let words = col![
        text(t!("installed-own-files")),
        text(t!("installed-files-count", count = files)).caption()
    ];
    let line = box_line(words.spacing(2.0)).icon(decorative("folder")).at_end(text(size));
    col![heading(t!("installed-keeps"), false), line_box([line])].spacing(8.0)
}

/// `control` beside its `label`, with the line `detail` under it.
fn with_detail(
    label: Option<&Text>,
    detail: Option<&str>,
    control: Element<InstalledCommand>,
) -> Element<InstalledCommand> {
    let row = labeled(label, control);
    match detail {
        Some(detail) => {
            let detail = text(Text::data(detail)).caption().into_element();
            col![row, labeled(None, detail)].spacing(Space::Tight)
        }
        None => row,
    }
}
