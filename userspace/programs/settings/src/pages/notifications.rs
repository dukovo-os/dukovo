// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications: do not disturb, what is kept, how each sender's show, and
//! the tiles of the quick settings.
//!
//! All but the tiles is notifyd(8)'s, which keeps it and not a settings
//! file. The page asks it over its socket and is told of what the quick settings
//! and notifications(1) change ([`crate::followed`]), and asks again every few
//! seconds while it is not told. While notifyd does not answer, its part is
//! dimmed and says why. The tiles are
//! `center.tiles` of desktop.json(5).
//!
//! An app's manifest names the kinds of notices it sends (ADR 1291), each of
//! which is turned off by itself, here and on the page of the app.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::subscription::at;
use dukui::time::Weekday;
use launchers::adds::Adds;
use manifest::bundle::id_said;
use notifications::{
    App as Chosen, Change, Client, Group as Sender, History, Minute, Request, Schedule, Settings,
    Show, Switch, Told, Why,
};
use serde_json::{Value, json};
use settings_file::desktop::{AreaIcon, TILES};
use supplies::mode::Now;

use super::display::half_hours;
use super::installed::languages;
use super::power::{heading, labeled};
use super::startup::icon;
use super::{Elsewhere, Group, Page, PutBack, Undoes};
use crate::ai::Ai;
use crate::change::Edit;
use crate::followed::{self, Followed};
use crate::key::Files;
use crate::key::Key::{self, Desktop};
use crate::rows::{Row, TARGET, own};
use crate::store::{App, Store, StoreCommand};

const CENTER: Key = Desktop("center.tiles");

/// How long after notifyd told no more it is asked again, while the page shows.
const OFTEN: Duration = Duration::from_secs(3);

/// How long notifyd has to answer.
const WAIT: Duration = Duration::from_secs(5);

/// The most senders listed: notifyd keeps a choice for each that ever sent,
/// and no person has more apps.
const SENDERS_MOST: usize = 256;

/// The most characters of notifyd's reason that show.
const WHY_MOST: usize = 300;

pub(super) const PAGE: Page = Page {
    id: "notifications",
    group: Group::System,
    title: || t!("notifications"),
    words: || t!("notifications-words"),
    rows,
    elsewhere: Some(Elsewhere { asks: true, put_back }),
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        own("notifications", [CENTER], Notified::new)
            .words(t!("do-not-disturb"))
            .words(t!("quiet-schedule"))
            .words(t!("quiet-full-screen"))
            .words(t!("keep-notifications"))
            .words(t!("sender-apps"))
            .words(t!("quick-tiles"))
            .words(t!("tile-quiet-spoken"))
            .words(t!("night-light"))
            .words(t!("dark-theme"))
            .words(t!("accessibility"))
            .ai(Ai::Read),
    ]
}

/// What notifyd answers to `request`.
fn ask(socket: &Path, request: &Request) -> Result<Told, Text> {
    let silent = |why: std::io::Error| t!("notifications-silent", why = why.to_string());
    let mut client = Client::connect_to(socket).map_err(silent)?;
    client.ask(request, &[]).map_err(silent)?;
    match client.read(Some(WAIT)).map_err(silent)? {
        Some(heard) => match heard.told {
            Told::Error(why) => {
                let why: String = why.chars().filter(|c| !c.is_control()).take(WHY_MOST).collect();
                Err(Text::data(&why))
            }
            told => Ok(told),
        },
        None => Err(silent(std::io::ErrorKind::TimedOut.into())),
    }
}

/// The settings that notifyd keeps.
pub(super) fn hear(socket: &Path) -> Result<Settings, Text> {
    match ask(socket, &Request::Settings)? {
        Told::Settings(settings) => Ok(*settings),
        _ => Err(t!("notifications-unread")),
    }
}

/// Has `heard` get the settings that notifyd at `socket` keeps, and again each
/// time that they change ([`followed::follow`]).
pub(super) fn follow(
    socket: PathBuf,
    heard: impl FnMut(Option<Settings>) -> bool + Send + 'static,
) -> io::Result<Followed> {
    let connect = move || {
        let stream = UnixStream::connect(&socket)?;
        let client = Client::new(stream.try_clone()?)?;
        client.ask(&Request::FollowSettings, &[])?;
        Ok((client, stream))
    };
    let next = |client: &mut Client| match client.read(None)?.map(|heard| heard.told) {
        Some(Told::Settings(settings)) => Ok(*settings),
        _ => Err(io::Error::other("notifyd tells of no settings")),
    };
    followed::follow(connect, next, heard)
}

/// Has notifyd make `changes`, one after the other.
pub(super) fn make(socket: &Path, changes: Vec<Change>) -> Result<(), Text> {
    changes.into_iter().try_for_each(|change| ask(socket, &Request::Set { change }).map(drop))
}

/// What takes `settings` back to how they are built, each with what undoes
/// it. Do not disturb stays as it is, and the senders' choices unless `apps`.
fn as_built(settings: &Settings, apps: bool) -> Vec<(Change, Change)> {
    let quiet = &settings.do_not_disturb;
    let mut changes = Vec::new();
    if let Some(hours) = &quiet.schedule {
        changes.push((Change::Schedule(None), Change::Schedule(Some(hours.clone()))));
    }
    if !quiet.full_screen {
        changes.push((Change::FullScreen(true), Change::FullScreen(false)));
    }
    if settings.history != History::Kept {
        changes.push((Change::History(History::Kept), Change::History(settings.history)));
    }
    for (app, chosen) in settings.apps.iter().filter(|_| apps) {
        if let Some(show) = chosen.show.filter(|show| *show != Show::Banner) {
            let built = Change::Show { app: app.clone(), show: Show::Banner };
            changes.push((built, Change::Show { app: app.clone(), show }));
        }
        if !chosen.critical {
            let built = Change::Critical { app: app.clone(), on: true };
            changes.push((built, Change::Critical { app: app.clone(), on: false }));
        }
        for kind in &chosen.kinds_off {
            let to = |on| Change::Kind { app: app.clone(), kind: kind.clone(), on };
            changes.push((to(true), to(false)));
        }
    }
    changes
}

/// Puts back what of the page is notifyd's, and gives what undoes that.
/// What was done before a refusal can be undone like the rest.
fn put_back(files: &Files, apps: bool) -> PutBack {
    let socket = files.computer.notifyd.clone();
    let settings = match hear(&socket) {
        Ok(settings) => settings,
        Err(why) => return (None, Some(why)),
    };
    let (mut undoes, mut refused) = (Vec::new(), None);
    for (change, undo) in as_built(&settings, apps) {
        if let Err(why) = make(&socket, vec![change]) {
            refused = Some(why);
            break;
        }
        undoes.push(undo);
    }
    let undoes = (!undoes.is_empty()).then(|| Undoes::by(move || make(&socket, undoes.clone())));
    (undoes, refused)
}

/// What the page asked and heard.
#[derive(Clone, Debug, PartialEq)]
struct Heard {
    settings: Result<Settings, Text>,
    /// Whether the computer has power modes, which have a tile.
    modes: bool,
}

fn listen_to(notifyd: &Path, sessiond: &Path) -> Heard {
    let modes: Result<Option<Now>, Text> = super::power::mode_of(sessiond, "power-mode");
    Heard { settings: hear(notifyd), modes: matches!(modes, Ok(Some(_))) }
}

#[derive(Clone, Debug, PartialEq)]
enum NotifiedCommand {
    Heard(Heard),
    /// notifyd told its settings, as they changed.
    Told(Box<Settings>),
    /// It tells no more.
    Untold,
    /// The time to ask again.
    Tick,
    /// A change was made, or why not.
    Changed(Result<(), Text>),
    Quiet(bool),
    Scheduled(bool),
    From(String),
    To(String),
    /// A day of the schedule, from 1 for Monday.
    Day(u8, bool),
    FullScreen(bool),
    Keep(String),
    Show(Sender, String),
    Critical(Sender, bool),
    Kind(Sender, Notices, bool),
    Tile(&'static str, bool),
}

impl Commands for NotifiedCommand {
    fn id(&self) -> &'static str {
        match self {
            NotifiedCommand::Heard(_) => "notifications.heard",
            NotifiedCommand::Told(_) => "notifications.told",
            NotifiedCommand::Untold => "notifications.untold",
            NotifiedCommand::Tick => "notifications.tick",
            NotifiedCommand::Changed(_) => "notifications.changed",
            NotifiedCommand::Quiet(_) => "notifications.quiet",
            NotifiedCommand::Scheduled(_) => "notifications.scheduled",
            NotifiedCommand::From(_) => "notifications.from",
            NotifiedCommand::To(_) => "notifications.to",
            NotifiedCommand::Day(..) => "notifications.day",
            NotifiedCommand::FullScreen(_) => "notifications.full-screen",
            NotifiedCommand::Keep(_) => "notifications.keep",
            NotifiedCommand::Show(..) => "notifications.show",
            NotifiedCommand::Critical(..) => "notifications.critical",
            NotifiedCommand::Kind(..) => "notifications.kind",
            NotifiedCommand::Tile(..) => "notifications.tile",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NotifiedCommand::Heard(_) | NotifiedCommand::Tick | NotifiedCommand::Changed(_) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            NotifiedCommand::Quiet(_) => t!("do-not-disturb"),
            NotifiedCommand::Scheduled(_) => t!("quiet-schedule"),
            NotifiedCommand::From(_) => t!("quiet-from"),
            NotifiedCommand::To(_) => t!("quiet-to"),
            NotifiedCommand::Day(day, _) => weekday(*day),
            NotifiedCommand::FullScreen(_) => t!("quiet-full-screen"),
            NotifiedCommand::Keep(_) => t!("keep-notifications"),
            NotifiedCommand::Show(..) => t!("notifications"),
            NotifiedCommand::Critical(..) => t!("sender-critical"),
            NotifiedCommand::Kind(_, kind, _) => Text::data(&kind.name),
            NotifiedCommand::Tile(tile, _) => tile_name(tile),
            _ => return None,
        })
    }
}

impl SetsValue<bool> for NotifiedCommand {
    fn with_value(self, value: bool) -> NotifiedCommand {
        match self {
            NotifiedCommand::Quiet(_) => NotifiedCommand::Quiet(value),
            NotifiedCommand::Scheduled(_) => NotifiedCommand::Scheduled(value),
            NotifiedCommand::Day(day, _) => NotifiedCommand::Day(day, value),
            NotifiedCommand::FullScreen(_) => NotifiedCommand::FullScreen(value),
            NotifiedCommand::Critical(app, _) => NotifiedCommand::Critical(app, value),
            NotifiedCommand::Kind(app, kind, _) => NotifiedCommand::Kind(app, kind, value),
            NotifiedCommand::Tile(tile, _) => NotifiedCommand::Tile(tile, value),
            other => other,
        }
    }
}

impl SetsValue<String> for NotifiedCommand {
    fn with_value(self, value: String) -> NotifiedCommand {
        match self {
            NotifiedCommand::From(_) => NotifiedCommand::From(value),
            NotifiedCommand::To(_) => NotifiedCommand::To(value),
            NotifiedCommand::Keep(_) => NotifiedCommand::Keep(value),
            NotifiedCommand::Show(app, _) => NotifiedCommand::Show(app, value),
            other => other,
        }
    }
}

/// A kind of notices that an app sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Notices {
    /// Its ID in the app's manifest.
    pub(super) id: String,
    /// What it is called, in the app's words.
    pub(super) name: String,
}

/// The kinds of notices that the app of `adds` sends.
pub(super) fn kinds(adds: &Adds) -> Vec<Notices> {
    let languages = languages();
    let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
    let all = adds.entries.notices.iter().map(|its| {
        let id = its.id.0.clone();
        let name = adds.called(&format!("notices.{id}"), &its.name.0, &languages).to_owned();
        Notices { id, name }
    });
    all.collect()
}

struct Notified {
    store: Shared<Store>,
    heard: Option<Heard>,
    /// How notifyd tells what changes, while it does.
    told: Option<Followed>,
    /// When it is asked again, while it does not tell. A time, since a timer
    /// that began anew each time that it ends would ask it without a pause.
    again: Option<DateTime>,
    /// The schedule that was on last, which turning it on again gives back.
    hours: Schedule,
}

const WEEK: [Weekday; 7] = [
    Weekday::Monday,
    Weekday::Tuesday,
    Weekday::Wednesday,
    Weekday::Thursday,
    Weekday::Friday,
    Weekday::Saturday,
    Weekday::Sunday,
];

/// The name of the day `day`, from 1 for Monday.
fn weekday(day: u8) -> Text {
    let day = WEEK[usize::from(day.saturating_sub(1)) % 7];
    dukui::format::weekday(day, dukui::format::Width::Short)
}

/// The days' numbers in the order of a week that begins on `first`.
fn week_from(first: Weekday) -> [u8; 7] {
    let start = (0..7).find(|&at| WEEK[at] == first).unwrap_or(0);
    std::array::from_fn(|at| ((start + at) % 7 + 1) as u8)
}

fn minute(word: &str) -> Option<Minute> {
    Minute::try_from(word.to_owned()).ok()
}

fn hour_words(word: &str) -> Text {
    word.parse::<Time>().map_or_else(|_| Text::data(word), dukui::format::time)
}

/// Why do not disturb is on, as the quick settings say it.
fn holds(now: notifications::Quiet) -> Text {
    let until = now.until.and_then(|until| {
        let begins: DateTime = "1970-01-01T00:00:00Z".parse().ok()?;
        let until = begins.checked_add(Duration::from_secs(until.try_into().ok()?))?;
        Some(dukui::format::time(until.time_in(dukui::system::time_settings().zone())))
    });
    match (now.why, until) {
        (Why::Person, Some(until)) => t!("quiet-until", time = until),
        (Why::Person, None) => t!("quiet-without-end"),
        (Why::Schedule, Some(until)) => t!("quiet-by-schedule", time = until),
        (Why::Schedule, None) => t!("quiet-by-its-schedule"),
        (Why::FullScreen, _) => t!("quiet-while-full-screen"),
    }
}

fn tile_name(tile: &str) -> Text {
    match tile {
        "do-not-disturb" => t!("do-not-disturb"),
        "night-light" => t!("night-light"),
        "dark-theme" => t!("dark-theme"),
        "accessibility" => t!("group-accessibility"),
        "power-mode" => t!("power-mode"),
        _ => t!("tile-network"),
    }
}

/// The name and the icon of a sender.
fn face(sender: &Sender, apps: &[App]) -> (Text, &'static str) {
    let of = |app: &App| (Text::data(&app.name), icon(&app.id, app.own));
    match sender {
        Sender::System => (t!("sender-system"), "computer"),
        Sender::App(bundle) => {
            let its = |app: &&App| {
                !app.added && app.said.split_once('/').is_some_and(|(its, _)| its == bundle)
            };
            let none = || (Text::data(id_said(bundle)), "application-x-executable");
            apps.iter().find(its).map_or_else(none, of)
        }
        Sender::Program(name) => {
            let none = || (Text::data(name), "application-x-executable");
            apps.iter().find(|app| app.id == *name).map_or_else(none, of)
        }
    }
}

pub(super) fn show_word(show: Show) -> &'static str {
    match show {
        Show::Banner => "banner",
        Show::Center => "center",
        Show::Off => "off",
    }
}

/// How a sender's show, by its word of [`show_word`].
pub(super) fn show_of(word: &str) -> Show {
    match word {
        "center" => Show::Center,
        "off" => Show::Off,
        _ => Show::Banner,
    }
}

/// The words of the tiles with `tile` among them or not, and the others as
/// they were.
fn tiles(value: &Value, tile: &str, shown: bool) -> Value {
    let words = value.as_array().into_iter().flatten().filter_map(Value::as_str);
    let mut words: Vec<&str> = words.filter(|word| !shown || *word != tile).collect();
    if shown {
        words.push(tile);
    } else {
        words.retain(|word| *word != tile);
    }
    json!(words)
}

impl Notified {
    fn new(store: Shared<Store>) -> Notified {
        Notified { store, heard: None, told: None, again: None, hours: Schedule::nights() }
    }

    fn listen(&self, cx: &mut Cx<Notified>) {
        let computer = self.store.get().computer().clone();
        cx.spawn_blocking(
            move || listen_to(&computer.notifyd, &computer.sessiond),
            NotifiedCommand::Heard,
        );
    }

    /// Has notifyd tell what changes elsewhere, unless it does.
    fn follow(&mut self, cx: &mut Cx<Notified>) {
        if self.told.is_none() {
            let (sender, notifyd) = (cx.sender(), self.store.get().computer().notifyd.clone());
            let heard = move |settings: Option<Settings>| {
                let told = settings.map(|settings| NotifiedCommand::Told(Box::new(settings)));
                sender.send(told.unwrap_or(NotifiedCommand::Untold))
            };
            self.told = follow(notifyd, heard).ok();
            self.again = self.told.is_none().then(|| cx.now().plus(OFTEN));
        }
    }

    /// The hours that the page has, by `settings` if they have any.
    fn hours_of(&mut self, settings: &Settings) {
        if let Some(hours) = &settings.do_not_disturb.schedule {
            self.hours = hours.clone();
        }
    }

    fn settings(&self) -> Option<&Settings> {
        self.heard.as_ref()?.settings.as_ref().ok()
    }

    fn change(&mut self, change: Change, cx: &mut Cx<Notified>) {
        let socket = self.store.get().computer().notifyd.clone();
        cx.spawn_blocking(move || make(&socket, vec![change]), NotifiedCommand::Changed);
    }

    fn quiet(settings: &Settings) -> Element<NotifiedCommand> {
        let quiet = &settings.do_not_disturb;
        let on = toggle(quiet.now.is_some(), NotifiedCommand::Quiet).switch();
        let why = quiet.now.map(|now| labeled(None, text(holds(now)).caption().into_element()));
        let scheduled = toggle(quiet.schedule.is_some(), NotifiedCommand::Scheduled);
        let hours = quiet.schedule.as_ref().map(|hours| {
            let (from, to) = (hours.from.to_string(), hours.to.to_string());
            let time = |now: &str, other: &str, make: fn(String) -> NotifiedCommand, name: Text| {
                dukui::choice(now.to_owned(), make)
                    .of(half_hours(now, other))
                    .label(|word: &String| hour_words(word))
                    .combo()
                    .accessible_name(name)
                    .width(Length::Fixed(108.0))
                    .into_element()
            };
            let times = row![
                text(t!("quiet-from")),
                time(&from, &to, NotifiedCommand::From, t!("quiet-from")),
                text(t!("quiet-to")),
                time(&to, &from, NotifiedCommand::To, t!("quiet-to")),
            ]
            .spacing(10.0)
            .align(Align::Center);
            let first = dukui::system::time_settings().first_day();
            let days = week_from(first).map(|day| {
                let on = hours.days.contains(&day);
                let tick = toggle(on, move |on| NotifiedCommand::Day(day, on));
                tick.id(("day", day)).key(day).min_height(TARGET)
            });
            col![
                labeled(None, times.into_element()),
                labeled(None, wrap(days).spacing(Space::Unrelated)),
            ]
            .spacing(10.0)
        });
        let full = toggle(quiet.full_screen, NotifiedCommand::FullScreen);
        col![
            heading(t!("do-not-disturb"), false),
            labeled(None, on.into_element()),
            why,
            labeled(None, scheduled.into_element()),
            hours,
            labeled(None, full.into_element()),
        ]
        .spacing(10.0)
    }

    fn kept(settings: &Settings) -> Element<NotifiedCommand> {
        let now = match settings.history {
            History::Kept => "kept",
            History::Session => "session",
            History::Off => "off",
        };
        let choice = dukui::choice(now.to_owned(), NotifiedCommand::Keep)
            .of(["kept", "session", "off"].map(str::to_owned))
            .label(|word: &String| match word.as_str() {
                "session" => t!("keep-session"),
                "off" => t!("keep-off"),
                _ => t!("keep-kept"),
            })
            .combo()
            .accessible_name(t!("keep-notifications"))
            .width(Length::Fixed(240.0));
        col![
            heading(t!("kept-heading"), false),
            labeled(Some(t!("keep-notifications")), choice.into_element()),
        ]
        .spacing(10.0)
    }

    fn sender(
        sender: &Sender,
        chosen: &Chosen,
        apps: &[App],
        kinds: &[Notices],
    ) -> Element<NotifiedCommand> {
        let (name, picture) = face(sender, apps);
        let its = sender.clone();
        let now = show_word(chosen.show.unwrap_or(Show::Banner));
        let show =
            dukui::choice(now.to_owned(), move |word| NotifiedCommand::Show(its.clone(), word))
                .of(["banner", "center", "off"].map(str::to_owned))
                .label(|word: &String| match word.as_str() {
                    "center" => t!("show-center"),
                    "off" => t!("show-off"),
                    _ => t!("show-banner"),
                })
                .combo()
                .accessible_name(t!("sender-shows", name = name.clone()))
                .width(Length::Fixed(190.0));
        let line = row![
            decorative(picture).width(Length::Fixed(22.0)).height(Length::Fixed(22.0)),
            text(name.clone()).single_line().width(Length::Fill),
            show,
        ]
        .spacing(12.0)
        .align(Align::Center)
        .padding(4.0);
        let critical = (chosen.may_be_critical && *sender != Sender::System).then(|| {
            let its = sender.clone();
            let tick =
                toggle(chosen.critical, move |on| NotifiedCommand::Critical(its.clone(), on));
            labeled(None, tick.min_height(TARGET))
        });
        // Of one that is off no kind comes.
        let kinds = kinds.iter().filter(|_| chosen.show != Some(Show::Off)).map(|kind| {
            let (its, of) = (sender.clone(), kind.clone());
            let tick = toggle(!chosen.kinds_off.contains(&kind.id), move |on| {
                NotifiedCommand::Kind(its.clone(), of.clone(), on)
            });
            let tick = tick.description(name.clone()).min_height(TARGET);
            labeled(None, tick.into_element()).key(kind.id.clone())
        });
        let kinds = dukui::col(kinds).spacing(2.0);
        col![line.max_width(560.0), critical, kinds].spacing(2.0).key(sender.to_string())
    }

    fn senders(&self, settings: &Settings) -> Element<NotifiedCommand> {
        let store = self.store.get();
        let apps = store.apps();
        let kinds_of = |sender: &Sender| {
            let Sender::App(id) = sender else { return Vec::new() };
            store.adds().iter().find(|adds| adds.said_id() == *id).map_or_else(Vec::new, kinds)
        };
        let senders = settings.apps.iter().take(SENDERS_MOST);
        let rows: Vec<_> = senders
            .map(|(sender, chosen)| Self::sender(sender, chosen, &apps, &kinds_of(sender)))
            .collect();
        let none = rows.is_empty().then(|| text(t!("senders-none")).caption());
        col![heading(t!("sender-apps"), false), none, dukui::col(rows).spacing(4.0)].spacing(10.0)
    }

    fn quick(&self) -> Element<NotifiedCommand> {
        let store = self.store.get();
        let chosen = store.value(CENTER);
        let chosen: Vec<&str> =
            chosen.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let modes = self.heard.as_ref().is_some_and(|heard| heard.modes);
        // A tile that the computer cannot have does not show in the panel.
        let there = |tile: &&str| match *tile {
            "power-mode" => modes,
            "network" => store.area_icons().contains(&AreaIcon::Network),
            _ => true,
        };
        let boxes = TILES.into_iter().filter(there).map(|tile| {
            let on = chosen.contains(&tile);
            let tick = toggle(on, move |on| NotifiedCommand::Tile(tile, on));
            let tick = tick.id(tile).key(tile).min_height(TARGET);
            // The switch at the head of the page has the same words.
            if tile == "do-not-disturb" {
                tick.accessible_name(t!("tile-quiet-spoken"))
            } else {
                tick
            }
        });
        let fixed = store.is_fixed(CENTER).then(|| text(t!("fixed")).caption());
        col![
            heading(t!("quick-tiles"), false),
            labeled(None, wrap(boxes).spacing(Space::Unrelated)),
            fixed.map(|fixed| labeled(None, fixed.into_element())),
        ]
        .spacing(10.0)
    }
}

impl Component for Notified {
    type Command = NotifiedCommand;

    fn start(&self, cx: &mut Cx<Notified>) {
        self.listen(cx);
    }

    fn view(&self) -> Element<NotifiedCommand> {
        let built = Settings::default();
        let settings = self.settings().unwrap_or(&built);
        let why = match &self.heard {
            Some(Heard { settings: Err(why), .. }) => Some(text(why.clone()).caption()),
            _ => None,
        };
        col![
            why,
            Self::quiet(settings),
            Self::kept(settings),
            self.senders(settings),
            self.quick(),
        ]
        .spacing(10.0)
    }

    fn command_state(&self, command: &NotifiedCommand) -> CommandState {
        match command {
            NotifiedCommand::Heard(_)
            | NotifiedCommand::Told(_)
            | NotifiedCommand::Untold
            | NotifiedCommand::Tick
            | NotifiedCommand::Changed(_) => CommandState::available(),
            NotifiedCommand::Tile(..) if self.store.get().is_fixed(CENTER) => {
                CommandState::unavailable(t!("fixed")).managed()
            }
            NotifiedCommand::Tile(..) => CommandState::available(),
            _ => match &self.heard {
                Some(Heard { settings: Ok(settings), .. }) => {
                    // A schedule needs a day.
                    let days = settings.do_not_disturb.schedule.as_ref().map(|its| &its.days);
                    match command {
                        NotifiedCommand::Day(day, _) if days.is_some_and(|d| d == &[*day]) => {
                            CommandState::unavailable(t!("quiet-one-day"))
                        }
                        _ => CommandState::available(),
                    }
                }
                Some(Heard { settings: Err(why), .. }) => CommandState::unavailable(why.clone()),
                None => CommandState::unavailable(t!("asking")),
            },
        }
    }

    fn subscriptions(&self) -> Subscriptions<NotifiedCommand> {
        subscriptions![self.again.map(|then| at(then, |_| NotifiedCommand::Tick))]
    }

    fn run(&mut self, command: NotifiedCommand, cx: &mut Cx<Notified>) {
        let schedule = self.settings().and_then(|its| its.do_not_disturb.schedule.clone());
        let change = match command {
            NotifiedCommand::Heard(heard) => {
                if let Ok(settings) = &heard.settings {
                    self.hours_of(settings);
                }
                self.heard = Some(heard);
                return self.follow(cx);
            }
            NotifiedCommand::Told(settings) => {
                self.hours_of(&settings);
                let modes = self.heard.as_ref().is_some_and(|heard| heard.modes);
                self.heard = Some(Heard { settings: Ok(*settings), modes });
                return;
            }
            NotifiedCommand::Untold => {
                (self.told, self.again) = (None, Some(cx.now().plus(OFTEN)));
                return;
            }
            NotifiedCommand::Tick => return self.listen(cx),
            NotifiedCommand::Changed(done) => {
                if let Err(why) = done {
                    cx.announce(t!("not-changed", why = why));
                }
                return self.listen(cx);
            }
            NotifiedCommand::Tile(tile, shown) => {
                let edit = Edit::new(move |value| tiles(&value, tile, shown));
                cx.send(&self.store, StoreCommand::Edit(CENTER, edit));
                return;
            }
            NotifiedCommand::Quiet(on) => {
                Change::DoNotDisturb(if on { Switch::On } else { Switch::Off })
            }
            NotifiedCommand::Scheduled(on) => Change::Schedule(on.then(|| self.hours.clone())),
            NotifiedCommand::From(word) => {
                let Some((mut hours, from)) = schedule.zip(minute(&word)) else { return };
                hours.from = from;
                Change::Schedule(Some(hours))
            }
            NotifiedCommand::To(word) => {
                let Some((mut hours, to)) = schedule.zip(minute(&word)) else { return };
                hours.to = to;
                Change::Schedule(Some(hours))
            }
            NotifiedCommand::Day(day, on) => {
                let Some(mut hours) = schedule else { return };
                hours.days.retain(|its| *its != day);
                if on {
                    hours.days.push(day);
                    hours.days.sort_unstable();
                }
                Change::Schedule(Some(hours))
            }
            NotifiedCommand::FullScreen(on) => Change::FullScreen(on),
            NotifiedCommand::Keep(word) => Change::History(match word.as_str() {
                "session" => History::Session,
                "off" => History::Off,
                _ => History::Kept,
            }),
            NotifiedCommand::Show(app, word) => Change::Show { app, show: show_of(&word) },
            NotifiedCommand::Critical(app, on) => Change::Critical { app, on },
            NotifiedCommand::Kind(app, kind, on) => Change::Kind { app, kind: kind.id, on },
        };
        self.change(change, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_week_begins_on_the_person_s_first_day() {
        assert_eq!(week_from(Weekday::Monday), [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(week_from(Weekday::Sunday), [7, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_tile_that_is_ticked_goes_last_and_the_others_stay() {
        let now = json!(["network", "dark-theme"]);
        assert_eq!(
            tiles(&now, "night-light", true),
            json!(["network", "dark-theme", "night-light"])
        );
        assert_eq!(tiles(&now, "network", false), json!(["dark-theme"]));
    }

    #[test]
    fn putting_back_leaves_do_not_disturb_and_the_apps_choices_until_asked() {
        let mut settings = Settings { history: History::Off, ..Settings::default() };
        settings.do_not_disturb.full_screen = false;
        let chosen = Chosen {
            show: Some(Show::Off),
            critical: false,
            may_be_critical: true,
            kinds_off: ["joined".to_owned()].into(),
        };
        settings.apps.insert(Sender::System, chosen);
        let built: Vec<_> = as_built(&settings, false).into_iter().map(|(to, _)| to).collect();
        assert_eq!(built, [Change::FullScreen(true), Change::History(History::Kept)]);
        assert_eq!(as_built(&settings, true).len(), 5);
        assert!(as_built(&Settings::default(), true).is_empty());
    }
}
