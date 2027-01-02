// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Installed apps: each app of the person's, what it adds to the system, and
//! its own settings (ADR 1273).
//!
//! An app draws nothing here. Its pages are lists of rows in its signed
//! manifest, which bundled(8) reads out, and the rows are drawn as this
//! window's own are: under the app's name and icon, below "Installed apps",
//! so that no page of an app's can be taken for one of the system's. One
//! that is called as a page of the system has the app's name for its title.
//!
//! A button has the app run the command that it names, by bundled too and only
//! for a press of the person's, which the window server knows of.
//!
//! What a setting is, bundled says too, and it writes what the person
//! chooses into the app's file (ADR 1273). A change shows at once and is
//! written after those before it; while one is written, the next of the same
//! setting waits and only the last goes on. The app changes its settings as
//! well, so bundled tells of each change while a page shows, as notifyd does of
//! what the person chose about its notifications, and each is asked again every
//! few seconds while it does not tell ([`crate::followed`]).

mod also;
mod asks;
mod clear;
mod drawn;
mod places;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dukui::prelude::*;
use dukui::subscription::at;
use dukui::{Attributes, SetsValue};
use launchers::added::app_of;
use launchers::adds::{Adds, Pressed};
use launchers::{Launcher, mark_of};
use manifest::bundle::settings::value::SettingValue;
use manifest::bundle::settings::{SettingsPage, SettingsRow};
use notifications::{Change, Group as Sender, Settings as Noticed};

use super::permissions::Permissions;
use super::{Group, PAGES, Page, notifications as notices, shortcuts, startup};
use crate::ai::Ai;
use crate::followed::Followed;
use crate::place::{Go, Place as Placed};
use crate::rows::{Leaves, Row, own_placed};
use crate::store::Store;
pub(crate) use also::starter;
pub(super) use also::{KeyOf, keys_asked};
pub(super) use asks::Asked;
use asks::Facts;
pub(crate) use asks::all;
use clear::{Clearing, Stays};
use drawn::counted;
use places::Places;

/// The page's ID, by which a search leads to an app's.
pub(crate) const ID: &str = "installed-apps";

pub(super) const PAGE: Page = Page {
    id: ID,
    group: Group::Apps,
    title: || t!("installed-apps"),
    words: || t!("installed-apps-words"),
    rows,
    spot,
    steps,
    footed: false,
    ..Page::PLAIN
};

/// No AI client is offered an app's page: what the app may do is on it.
fn rows() -> Vec<Row> {
    let row = own_placed(ID, Installed::new).leaving::<Installed>();
    vec![row.words(t!("installed-apps")).ai(Ai::Never)]
}

/// How long after bundled or notifyd told no more it is asked again, while an
/// app's settings show.
const OFTEN: Duration = Duration::from_secs(3);

/// How long a person has stopped typing before a text is written.
const QUIET: Duration = Duration::from_millis(600);

/// The most apps whose own pictures are asked for: the rest have the plain
/// one, for each is a megabyte at the most to be read and drawn.
const PICTURES_MOST: usize = 128;

/// A setting of the app that shows: its model and its key.
type Place = (String, String);

/// The apps' own pictures, by their IDs, and none for one that has none. Two
/// answers are never taken for the same.
#[derive(Clone, Debug)]
pub(super) struct Pictures(pub(super) Vec<(String, Option<Image>)>);

impl PartialEq for Pictures {
    fn eq(&self, _: &Pictures) -> bool {
        false
    }
}

/// The change that is being written. The thread that writes holds it
/// meanwhile, so that whoever writes the next waits for it, and takes over one
/// that was not begun.
type Doing = Arc<Mutex<Option<(Place, SettingValue)>>>;

/// What is done on the page.
#[derive(Clone, Debug, PartialEq)]
enum InstalledCommand {
    /// The settings of the window changed: a search may lead somewhere.
    Look,
    /// Goes to the app of this ID.
    Open(String),
    /// Goes to a page of the app that shows.
    Page(String),
    /// bundled said what the app is, or not, after this many changes.
    Heard(u64, Box<Result<Adds, String>>),
    /// bundled told what an app is that shows, as it became another.
    Told(Box<Adds>),
    /// bundled or notifyd tells no more what was followed with this number.
    Untold(u64),
    /// bundled said what the app that shows may do, which its head reads too.
    Looked,
    /// How the app of this ID came to the computer.
    Facts(String, Facts),
    /// It is time to ask again.
    Again,
    /// The pictures of these apps, or none of one that has none.
    Pictures(Pictures),
    /// A setting is to be this.
    Set(Place, SettingValue),
    /// A number with so many decimal places is to be this, counted in the
    /// last of them.
    Count(Place, u8, i64),
    /// The person types this into a setting.
    Typed(Place, String),
    /// They stopped typing.
    Rests,
    /// A setting was written, or not, and why.
    Wrote(Result<(), String>),
    /// The launcher of this ID starts when the person signs in, or not.
    Starts(String, bool),
    /// Keys of the app that shows work everywhere, or not.
    Key(KeyOf, bool),
    /// What notifyd keeps of every sender, or why that is not known.
    Notices(Result<Noticed, Text>),
    /// The app's notifications show as this word says.
    Show(String),
    /// Its notices of this kind come, or not.
    Kind(notices::Notices, bool),
    /// notifyd made a change, or not, and why.
    Noticed(Result<(), Text>),
    /// The app that shows runs the command of a button of its page.
    Press(ButtonOf),
    /// The window server's number of that press, if the person made it.
    Pressed(ButtonOf, Option<u32>),
    /// Why the app does not run it.
    Ran(Result<(), String>),
    /// Asks whether what the app that shows keeps is to be deleted.
    Clear,
    /// What it keeps in the person's keyring is deleted too, or not.
    KeyringToo(bool),
    /// It is to be deleted.
    ClearSo,
    /// It stays.
    NotClear,
    /// The window server's number of the press of that, if the person made it.
    ClearPressed(Option<u32>),
    /// What the app of this ID kept is gone, or what stays.
    Cleared(String, Result<(), Stays>),
    /// The folders at these paths are the ones that the app of this ID works
    /// in, or why that is not known.
    WorksIn(String, Result<Vec<String>, Text>),
    /// Asks whether the folder at this path is to be taken back.
    TakeBack(String),
    /// It is to be.
    TakeBackSo,
    /// It stays with the app.
    NotBack,
    /// The app of this ID has the folder no more, or why it still does.
    TakenBack(String, Result<(), Text>),
}

/// A button on a page of the app that shows.
#[derive(Clone, Debug, PartialEq)]
struct ButtonOf {
    /// The page's ID.
    page: String,
    /// The button's.
    row: String,
    /// The command that it names.
    command: String,
    /// What it says.
    label: String,
}

impl Commands for InstalledCommand {
    fn id(&self) -> &'static str {
        match self {
            InstalledCommand::Look => "installed.look",
            InstalledCommand::Open(_) => "installed.open",
            InstalledCommand::Page(_) => "installed.page",
            InstalledCommand::Heard(..) => "installed.heard",
            InstalledCommand::Looked => "installed.looked",
            InstalledCommand::Facts(..) => "installed.facts",
            InstalledCommand::Again => "installed.again",
            InstalledCommand::Told(..) => "installed.told",
            InstalledCommand::Untold(_) => "installed.untold",
            InstalledCommand::Pictures(_) => "installed.pictures",
            InstalledCommand::Set(..) => "installed.set",
            InstalledCommand::Count(..) => "installed.count",
            InstalledCommand::Typed(..) => "installed.typed",
            InstalledCommand::Rests => "installed.rests",
            InstalledCommand::Wrote(_) => "installed.wrote",
            InstalledCommand::Starts(..) => "installed.starts",
            InstalledCommand::Key(..) => "installed.key",
            InstalledCommand::Notices(_) => "installed.notices",
            InstalledCommand::Show(_) => "installed.show",
            InstalledCommand::Kind(..) => "installed.kind",
            InstalledCommand::Noticed(_) => "installed.noticed",
            InstalledCommand::Press(_) => "installed.press",
            InstalledCommand::Pressed(..) => "installed.pressed",
            InstalledCommand::Ran(_) => "installed.ran",
            InstalledCommand::Clear => "installed.clear",
            InstalledCommand::KeyringToo(_) => "installed.keyring-too",
            InstalledCommand::ClearSo => "installed.clear-so",
            InstalledCommand::NotClear => "installed.not-clear",
            InstalledCommand::ClearPressed(_) => "installed.clear-pressed",
            InstalledCommand::Cleared(..) => "installed.cleared",
            InstalledCommand::WorksIn(..) => "installed.works-in",
            InstalledCommand::TakeBack(_) => "installed.take-back",
            InstalledCommand::TakeBackSo => "installed.take-back-so",
            InstalledCommand::NotBack => "installed.not-back",
            InstalledCommand::TakenBack(..) => "installed.taken-back",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            InstalledCommand::Open(_)
            | InstalledCommand::Page(_)
            | InstalledCommand::Set(..)
            | InstalledCommand::Count(..)
            | InstalledCommand::Typed(..)
            | InstalledCommand::Starts(..)
            | InstalledCommand::Key(..)
            | InstalledCommand::Show(_)
            | InstalledCommand::Kind(..) => Attributes::new(),
            // Nobody but the person's own press has an app run anything, or
            // deletes what one keeps.
            InstalledCommand::Press(_)
            | InstalledCommand::Clear
            | InstalledCommand::KeyringToo(_)
            | InstalledCommand::TakeBack(_)
            | InstalledCommand::TakeBackSo => Attributes::new().not_scriptable(),
            InstalledCommand::ClearSo => Attributes::new().not_scriptable().destructive(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            // The setting's name stands beside its control.
            InstalledCommand::Set(..)
            | InstalledCommand::Count(..)
            | InstalledCommand::Typed(..) => Text::verbatim(""),
            InstalledCommand::Show(_) => t!("notifications"),
            InstalledCommand::Kind(kind, _) => Text::data(&kind.name),
            InstalledCommand::Starts(..) => t!("installed-at-sign-in"),
            InstalledCommand::Key(KeyOf { shows, does, .. }, _) => {
                t!("installed-key", keys = Text::data(shows), does = Text::data(does))
            }
            InstalledCommand::Press(button) => Text::data(&button.label),
            InstalledCommand::Clear => t!("installed-clear"),
            InstalledCommand::KeyringToo(_) => t!("installed-keyring-too"),
            InstalledCommand::ClearSo => t!("installed-clear-so"),
            InstalledCommand::TakeBack(_) => t!("installed-take-back"),
            InstalledCommand::TakeBackSo => t!("installed-take-back-so"),
            _ => return None,
        })
    }
}

impl SetsValue<bool> for InstalledCommand {
    fn with_value(self, on: bool) -> InstalledCommand {
        match self {
            InstalledCommand::Set(place, _) => {
                InstalledCommand::Set(place, SettingValue::Switch(on))
            }
            InstalledCommand::Starts(id, _) => InstalledCommand::Starts(id, on),
            InstalledCommand::Key(key, _) => InstalledCommand::Key(key, on),
            InstalledCommand::Kind(kind, _) => InstalledCommand::Kind(kind, on),
            InstalledCommand::KeyringToo(_) => InstalledCommand::KeyringToo(on),
            other => other,
        }
    }
}

impl SetsValue<f64> for InstalledCommand {
    fn with_value(self, number: f64) -> InstalledCommand {
        match self {
            InstalledCommand::Count(place, decimals, _) => {
                InstalledCommand::Count(place, decimals, counted(number, decimals))
            }
            other => other,
        }
    }
}

impl SetsValue<String> for InstalledCommand {
    fn with_value(self, text: String) -> InstalledCommand {
        match self {
            InstalledCommand::Set(place, _) => {
                InstalledCommand::Set(place, SettingValue::Choice(text))
            }
            InstalledCommand::Typed(place, _) => InstalledCommand::Typed(place, text),
            InstalledCommand::Show(_) => InstalledCommand::Show(text),
            other => other,
        }
    }
}

/// Where the person is on the page.
#[derive(Clone, Debug, PartialEq)]
enum At {
    List,
    App(String),
    /// A page of an app's: the app's ID and the page's.
    Page(String, String),
}

/// What the person types and has not stopped to.
#[derive(Clone, Debug, PartialEq)]
struct Typing {
    place: Place,
    text: String,
    until: DateTime,
}

struct Installed {
    store: Shared<Store>,
    /// Where the window is.
    place: Shared<Placed>,
    asked: Asked,
    at: At,
    /// The app that shows, as bundled said last, with its values.
    app: Option<Adds>,
    /// How bundled tells what it becomes, and notifyd what the person chooses
    /// elsewhere, each while it does and with a number of its own, and the last
    /// number.
    app_told: Option<(u64, Followed)>,
    notices_told: Option<(u64, Followed)>,
    followed: u64,
    /// When one that does not tell is asked again. A time, since a timer that
    /// began anew each time that one ends would ask it without a pause.
    again: Option<DateTime>,
    /// Who made it, since when it is here, and what it keeps.
    facts: Facts,
    /// What becomes of what it keeps, from "Clear…" until it is gone.
    clearing: Option<Clearing>,
    /// Whether its files are gone and what it has in the keyring is not, which
    /// can be tried again.
    secrets_stay: bool,
    /// The folders of the person's that it works in.
    places: Places,
    /// What it may do, while it shows.
    may_use: Option<Part<Permissions>>,
    /// What notifyd keeps, as it said last.
    notices: Option<Result<Noticed, Text>>,
    /// What the person changed and is not written yet, which shows already.
    changed: BTreeMap<Place, SettingValue>,
    /// Whether a change is being written, and which.
    writing: bool,
    doing: Doing,
    typing: Option<Typing>,
    /// How many changes were made and written: what bundled said before the
    /// last one is out of date.
    changes: u64,
    why: Option<Text>,
    /// The apps' own pictures, by their IDs, as far as they were asked for.
    pictures: HashMap<String, Option<Image>>,
    /// The row that the keyboard goes to once the page shows.
    row: Option<String>,
    /// How often the window had gone anywhere when this looked last.
    led: u64,
}

/// Where on the page `its`, words that lead to an app, leads the window: the
/// app, or a page of its settings, as `APP` or `APP/PAGE`. `None` for words
/// that lead to neither.
fn spot(its: &str) -> Option<String> {
    let (id, rest) = its.split_once('/').unwrap_or((its, ""));
    manifest::bundle::check_full_id(id).ok()?;
    let page = rest.split('/').next().filter(|page| !page.is_empty());
    Some(page.map_or_else(|| id.to_owned(), |page| format!("{id}/{page}")))
}

/// What the spots on the way to `spot`, one of [`spot`]'s, are called, below
/// "Installed apps": the app and, if that is known, the page of its settings.
fn steps(store: &Store, spot: &str) -> Vec<Text> {
    let (id, page) = spot.split_once('/').map_or((spot, None), |(id, page)| (id, Some(page)));
    let name = called(store, id);
    let adds = page.and_then(|page| Some((page, store.adds().iter().find(|adds| adds.id == id)?)));
    let page = adds.and_then(|(page, adds)| {
        let pages = pages_of(adds);
        pages.iter().find(|its| its.id == *page).map(|its| title_of(its, &name))
    });
    [Some(name), page].into_iter().flatten().map(|name| Text::data(&name)).collect()
}

/// What the app `id` is called, with what says that it is in the making, or
/// its ID while its name is not known.
fn called(store: &Store, id: &str) -> String {
    let known = launcher_of(store, id).map(|launcher| launcher.name.clone());
    let added = || store.adds().iter().find(|adds| adds.id == id).map(|adds| adds.name.clone());
    known.or_else(added).unwrap_or_else(|| id.to_owned()) + mark_of(id)
}

/// The launcher of the app `id` by which the menus know it.
fn launcher_of<'a>(store: &'a Store, id: &str) -> Option<&'a Launcher> {
    app_of(store.bundles().iter(), id)
}

/// The launchers that the apps brought and the menus list. One that an app
/// added later (ADR 1408) has a name and a picture that are not the app's.
fn brought(store: &Store) -> impl Iterator<Item = &Launcher> {
    store.bundles().iter().filter(|launcher| launcher.listed && !launcher.added)
}

/// `name` as two titles are compared: in whatever case, with one space
/// between its words.
fn plain(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// What the page `page` of the app called `app` shows as its title: the app's
/// name for one that is called as a page or a group of this window's own.
pub(crate) fn title_of(page: &SettingsPage, app: &str) -> String {
    let title = plain(&page.title.0);
    let pages = PAGES.iter().map(|page| (page.title)());
    let mut ours = pages.chain(Group::ALL.map(Group::title)).chain([t!("settings")]);
    let taken = ours.any(|name| plain(&name.in_english()) == title);
    if taken { app.to_owned() } else { page.title.0.clone() }
}

/// The languages that the person reads, the first before the others.
pub(crate) fn languages() -> Vec<String> {
    vec![dukui::system::locale().to_string()]
}

/// The pages of `adds` as the person reads them.
pub(crate) fn pages_of(adds: &Adds) -> Vec<SettingsPage> {
    let languages = languages();
    adds.pages(&languages.iter().map(String::as_str).collect::<Vec<_>>())
}

/// What reads the pictures of the apps that `store` has launchers of, or of
/// the app `only` alone, for a thread that may wait.
pub(super) fn pictures(
    store: &Store,
    only: Option<&str>,
) -> impl FnOnce() -> Pictures + Send + 'static {
    let mut asks: Vec<(String, String, String)> = Vec::new();
    for launcher in brought(store) {
        let id = app_id(launcher);
        let is_asked = only.is_none_or(|only| only == id);
        if is_asked && asks.len() < PICTURES_MOST && !asks.iter().any(|(its, ..)| its == id) {
            asks.push((id.to_owned(), launcher.id.clone(), launcher.icon.clone()));
        }
    }
    let asked = Asked::of(store);
    move || Pictures(asked.pictures(asks))
}

/// The picture `own` of the app `id`, or the plain one of an app that has
/// none, with the wrench on that of an app in the making.
pub(super) fn picture<C: Commands>(own: Option<&Image>, id: &str, size: f64) -> Element<C> {
    let side = Length::Fixed(size);
    let its = match own {
        Some(own) => dukui::image::decorative(own.clone()).width(side).height(side),
        None => dukui::icon::decorative("application-x-executable").width(side).height(side),
    };
    if manifest::bundle::is_developed(id) { app_icon::developed(its, size) } else { its }
}

/// The ID of the app that the launcher `launcher` is one of.
fn app_id(launcher: &Launcher) -> &str {
    launcher.id.split_once('/').map_or(&*launcher.id, |(app, _)| app)
}

fn held(doing: &Doing) -> MutexGuard<'_, Option<(Place, SettingValue)>> {
    doing.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes the change `doing` of the app `id`, if nobody has yet.
fn does(asked: &Asked, id: &str, doing: &Doing) -> Result<(), String> {
    let mut doing = held(doing);
    doing.take().map_or(Ok(()), |(place, value)| asked.set(id, &place, &value))
}

impl Installed {
    fn new(store: Shared<Store>, place: Shared<Placed>) -> Installed {
        let asked = Asked::of(&store.get());
        Installed {
            store,
            place,
            asked,
            at: At::List,
            app: None,
            app_told: None,
            notices_told: None,
            followed: 0,
            again: None,
            facts: Facts::default(),
            clearing: None,
            secrets_stay: false,
            places: Places::default(),
            may_use: None,
            notices: None,
            changed: BTreeMap::new(),
            writing: false,
            doing: Doing::default(),
            typing: None,
            changes: 0,
            why: None,
            pictures: HashMap::new(),
            row: None,
            led: 0,
        }
    }

    /// The ID of the app that shows, if one does.
    fn open(&self) -> Option<&str> {
        match &self.at {
            At::List => None,
            At::App(id) | At::Page(id, _) => Some(id),
        }
    }

    /// The name by which the settings keep what the person says of the app that
    /// shows, once it is known what it adds.
    fn said(&self) -> Option<String> {
        self.app.as_ref().map(Adds::said_id)
    }

    /// Goes to `at`, and asks what the app there is.
    fn go(&mut self, to: At, cx: &mut Cx<Installed>) {
        self.rests(cx);
        self.row = None;
        let other = match &to {
            At::List => true,
            At::App(id) | At::Page(id, _) => self.open() != Some(id),
        };
        if other {
            (self.app, self.facts, self.why) = (None, Facts::default(), None);
            (self.app_told, self.clearing, self.secrets_stay) = (None, None, false);
            self.places = Places::default();
        }
        self.at = to;
        // A page of its settings has no room for it, and nobody follows there.
        self.may_use = match &self.at {
            At::App(id) if other || self.may_use.is_none() => {
                Some(Part::new(Permissions::of_app(self.store.clone(), id.clone())))
            }
            At::App(_) => self.may_use.take(),
            At::List | At::Page(..) => None,
        };
        self.ask(cx);
        self.follow(cx);
        if other {
            self.ask_facts(cx);
            self.ask_places(cx);
        }
    }

    /// Asks how the app that shows came here, and what it keeps.
    fn ask_facts(&self, cx: &mut Cx<Installed>) {
        let Some(id) = self.open().map(str::to_owned) else { return };
        let (asked, of) = (self.asked.clone(), id.clone());
        cx.spawn_blocking(
            move || asked.facts(&of),
            move |facts| InstalledCommand::Facts(id, facts),
        );
    }

    /// Has bundled tell what the app that shows becomes, and notifyd what the
    /// person chooses elsewhere about notifications, each unless it does.
    fn follow(&mut self, cx: &mut Cx<Installed>) {
        let Some(id) = self.open().map(str::to_owned) else {
            (self.app_told, self.notices_told, self.again) = (None, None, None);
            return;
        };
        if self.app_told.is_none() {
            self.followed += 1;
            let (sender, number) = (cx.sender(), self.followed);
            let heard = move |adds: Option<Adds>| {
                let told = adds.map(|adds| InstalledCommand::Told(Box::new(adds)));
                sender.send(told.unwrap_or(InstalledCommand::Untold(number)))
            };
            self.app_told = self.asked.follow(&id, heard).ok().map(|told| (number, told));
        }
        if self.notices_told.is_none() {
            self.followed += 1;
            let (sender, number) = (cx.sender(), self.followed);
            let heard = move |settings: Option<Noticed>| {
                let told = settings.map(|settings| InstalledCommand::Notices(Ok(settings)));
                sender.send(told.unwrap_or(InstalledCommand::Untold(number)))
            };
            let notifyd = self.store.get().computer().notifyd.clone();
            self.notices_told = notices::follow(notifyd, heard).ok().map(|told| (number, told));
        }
        if self.app_told.is_none() || self.notices_told.is_none() {
            self.again = Some(cx.now().plus(OFTEN));
        }
    }

    /// bundled said what the app `app` is. While a change is on its way there
    /// it may say what was before that.
    fn heard(&mut self, app: Adds, cx: &mut Cx<Installed>) {
        if !self.writing && Some(&*app.id) == self.open() {
            self.app = Some(app);
            self.go_to_row(cx);
        }
    }

    /// Asks both.
    fn ask(&self, cx: &mut Cx<Installed>) {
        if self.open().is_some() {
            self.ask_notifyd(cx);
            self.ask_bundled(cx);
        }
    }

    /// Asks notifyd what the person chose about the app's notifications.
    fn ask_notifyd(&self, cx: &mut Cx<Installed>) {
        let notifyd = self.store.get().computer().notifyd.clone();
        cx.spawn_blocking(move || notices::hear(&notifyd), InstalledCommand::Notices);
    }

    /// Asks bundled what the app that shows is.
    fn ask_bundled(&self, cx: &mut Cx<Installed>) {
        let Some(id) = self.open().map(str::to_owned) else { return };
        let (asked, changes) = (self.asked.clone(), self.changes);
        cx.spawn_blocking(
            move || Box::new(asked.app(&id)),
            move |heard| InstalledCommand::Heard(changes, heard),
        );
    }

    /// What the setting at `place`, a row `row`, is as it shows.
    fn value(&self, place: &Place, row: &SettingsRow) -> Option<SettingValue> {
        let stored = || {
            let its = self.app.as_ref()?.values.get(&place.0)?.get(&place.1)?;
            Some(its.clone())
        };
        self.changed.get(place).cloned().or_else(stored).or_else(|| row.default_value())
    }

    /// The row of the setting at `place`.
    fn row_of(&self, place: &Place) -> Option<&SettingsRow> {
        let pages = self.app.as_ref()?.entries.settings.iter();
        let mut rows = pages.filter(|page| page.model == place.0).flat_map(|page| &page.rows);
        rows.find(|row| row.is_stored() && *row.id() == place.1)
    }

    /// Has the setting at `place` be `value`, if its row takes it.
    fn set(&mut self, place: Place, value: SettingValue, cx: &mut Cx<Installed>) {
        let Some(row) = self.row_of(&place) else { return };
        if row.takes(&value).is_err() || self.value(&place, row).as_ref() == Some(&value) {
            return;
        }
        self.changed.insert(place, value);
        self.changes += 1;
        self.why = None;
        self.write(cx);
    }

    /// Writes the next change, if none is being written.
    fn write(&mut self, cx: &mut Cx<Installed>) {
        let Some(id) = self.open().map(str::to_owned) else { return };
        if self.writing {
            return;
        }
        let Some((place, value)) = self.changed.iter().next() else { return };
        let (asked, place, value) = (self.asked.clone(), place.clone(), value.clone());
        // It shows by what is kept of it until bundled says it again.
        self.changed.remove(&place);
        self.keep(&place, &value);
        self.writing = true;
        *held(&self.doing) = Some((place, value));
        let doing = Arc::clone(&self.doing);
        cx.spawn_blocking(move || does(&asked, &id, &doing), InstalledCommand::Wrote);
    }

    /// Takes `value` for what bundled said of the setting at `place`.
    fn keep(&mut self, place: &Place, value: &SettingValue) {
        if let Some(app) = &mut self.app {
            let its = app.values.entry(place.0.clone()).or_default();
            its.insert(place.1.clone(), value.clone());
        }
    }

    /// The person stopped typing, or goes on elsewhere: the text is written.
    fn rests(&mut self, cx: &mut Cx<Installed>) {
        if let Some(Typing { place, text, .. }) = self.typing.take() {
            self.set(place, SettingValue::Text(text), cx);
        }
    }

    /// Writes what is still to be written, on a thread that outlives the
    /// page.
    fn flush(&mut self) -> Option<std::thread::JoinHandle<()>> {
        let id = self.open()?.to_owned();
        if let Some(Typing { place, text, .. }) = self.typing.take() {
            let text = SettingValue::Text(text);
            if self.row_of(&place).is_some_and(|row| row.takes(&text).is_ok()) {
                self.keep(&place, &text);
                self.changed.insert(place, text);
            }
        }
        let changed = std::mem::take(&mut self.changed);
        if changed.is_empty() && !std::mem::take(&mut self.writing) {
            return None;
        }
        let (asked, doing) = (self.asked.clone(), Arc::clone(&self.doing));
        Some(std::thread::spawn(move || {
            let fails = |why| eprintln!("settings: a setting of {id} is not saved: {why}");
            does(&asked, &id, &doing).unwrap_or_else(fails);
            for (place, value) in changed {
                asked.set(&id, &place, &value).unwrap_or_else(fails);
            }
        }))
    }

    /// Has notifyd make `change`.
    fn notify(&self, change: Change, cx: &mut Cx<Installed>) {
        let notifyd = self.store.get().computer().notifyd.clone();
        cx.spawn_blocking(move || notices::make(&notifyd, vec![change]), InstalledCommand::Noticed);
    }

    /// Has the keys of `key`, one of the app's that shows, work everywhere or
    /// not. Those that something has already are left to it, which the page
    /// says.
    fn key(&mut self, key: &KeyOf, on: bool, cx: &mut Cx<Installed>) {
        let Some(id) = self.said() else { return };
        let store = self.store.get();
        let change = if on {
            shortcuts::allow(&store, &id, &key.command, &key.asks)
        } else {
            Ok(shortcuts::take(&store, &id, &key.command))
        };
        drop(store);
        self.why = None;
        match change {
            Ok(change) => {
                cx.send(&self.store, change);
            }
            Err(why) => {
                let why = t!("installed-key-taken", why = why);
                cx.announce(why.clone());
                self.why = Some(why);
            }
        }
    }

    /// Asks for the pictures of the apps that have none yet.
    fn look(&mut self, cx: &mut Cx<Installed>) {
        let store = self.store.get();
        let mut asks = Vec::new();
        for launcher in brought(&store) {
            let id = app_id(launcher);
            if self.pictures.len() < PICTURES_MOST && !self.pictures.contains_key(id) {
                self.pictures.insert(id.to_owned(), None);
                asks.push((id.to_owned(), launcher.id.clone(), launcher.icon.clone()));
            }
        }
        drop(store);
        if !asks.is_empty() {
            let asked = self.asked.clone();
            cx.spawn_blocking(move || Pictures(asked.pictures(asks)), InstalledCommand::Pictures);
        }
    }

    /// Has the keyboard go to the row that was asked for, once it shows.
    fn go_to_row(&mut self, cx: &mut Cx<Installed>) {
        let (Some(app), At::Page(_, page)) = (&self.app, &self.at) else { return };
        let Some(row) = self.row.take() else { return };
        let mut pages = app.entries.settings.iter().filter(|its| its.id == *page);
        if pages.any(|page| page.rows.iter().any(|its| *its.id() == row)) {
            cx.scroll_into_sight(drawn::RowOf(row.clone()));
            cx.focus(drawn::RowOf(row));
        }
    }

    /// Goes where the person, a search or the command line leads: `APP`,
    /// `APP/PAGE`, or `APP/PAGE/ROW`, whose control the keyboard goes to.
    fn lead(&mut self, cx: &mut Cx<Installed>) {
        let place = self.place.get();
        let (to, led) = (place.on(ID).map(|its| its.map(str::to_owned)), place.goes());
        drop(place);
        let Some(to) = to.filter(|_| led != self.led) else { return };
        self.led = led;
        let Some(to) = to else { return self.go(At::List, cx) };
        let mut parts = to.splitn(3, '/');
        let id = parts.next().unwrap_or_default().to_owned();
        if manifest::bundle::check_full_id(&id).is_err() {
            return;
        }
        let page = parts.next().map(str::to_owned);
        self.go(page.map_or_else(|| At::App(id.clone()), |page| At::Page(id.clone(), page)), cx);
        self.row = parts.next().map(str::to_owned);
        self.go_to_row(cx);
    }
}

impl Component for Installed {
    type Command = InstalledCommand;

    fn start(&self, cx: &mut Cx<Installed>) {
        cx.run_next(InstalledCommand::Look);
    }

    fn view(&self) -> Element<InstalledCommand> {
        self.drawn()
    }

    fn command_state(&self, command: &InstalledCommand) -> CommandState {
        if let InstalledCommand::Starts(id, _) = command {
            return startup::state(&self.store.get(), id);
        }
        if matches!(command, InstalledCommand::Show(_) | InstalledCommand::Kind(..)) {
            return match &self.notices {
                Some(Ok(_)) => CommandState::available(),
                Some(Err(why)) => CommandState::unavailable(why.clone()),
                None => CommandState::unavailable(t!("asking")),
            };
        }
        if matches!(command, InstalledCommand::Key(..)) && shortcuts::is_fixed(&self.store.get()) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        if *command == InstalledCommand::Clear {
            return self.clear_state();
        }
        if matches!(command, InstalledCommand::TakeBack(_)) {
            return self.places.state();
        }
        let fixed = self.app.as_ref().and_then(|app| app.fixed.as_ref());
        let changes = matches!(
            command,
            InstalledCommand::Set(..) | InstalledCommand::Count(..) | InstalledCommand::Typed(..)
        );
        if changes && fixed.is_some() {
            CommandState::unavailable(t!("installed-fixed"))
        } else {
            CommandState::available()
        }
    }

    fn subscriptions(&self) -> Subscriptions<InstalledCommand> {
        subscriptions![
            changes(&self.store, InstalledCommand::Look),
            changes(&self.place, InstalledCommand::Look),
            self.again.map(|then| at(then, |_| InstalledCommand::Again)),
            self.typing.as_ref().map(|typing| at(typing.until, |_| InstalledCommand::Rests)),
        ]
    }

    fn run(&mut self, command: InstalledCommand, cx: &mut Cx<Installed>) {
        match command {
            InstalledCommand::Look => {
                self.look(cx);
                self.lead(cx);
            }
            InstalledCommand::Pictures(Pictures(its)) => self.pictures.extend(its),
            // The window hears of it too, whose way Back leads here.
            InstalledCommand::Open(id) => {
                cx.send(&self.place, Go::Its(Some(id)));
            }
            InstalledCommand::Page(page) => {
                if let Some(id) = self.open() {
                    let to = Some(format!("{id}/{page}"));
                    cx.send(&self.place, Go::Its(to));
                }
            }
            InstalledCommand::Facts(id, facts) => {
                if self.open() == Some(&id) {
                    self.facts = facts;
                }
            }
            // What the app may do became another, and with it perhaps this.
            InstalledCommand::Looked => self.ask_places(cx),
            InstalledCommand::Heard(changes, heard) => {
                // One that was asked before a change says what was before it.
                if changes != self.changes || self.writing {
                    return;
                }
                match *heard {
                    Ok(app) => self.heard(app, cx),
                    Err(why) => self.why = Some(t!("installed-unread", why = Text::data(&why))),
                }
            }
            InstalledCommand::Told(app) => self.heard(*app, cx),
            InstalledCommand::Untold(number) => {
                // One that an app was left with is told of too, and is over.
                for told in [&mut self.app_told, &mut self.notices_told] {
                    if told.take_if(|(its, _)| *its == number).is_some() {
                        self.again = Some(cx.now().plus(OFTEN));
                    }
                }
            }
            InstalledCommand::Again => {
                self.again = None;
                if self.app_told.is_none() {
                    self.ask_bundled(cx);
                }
                if self.notices_told.is_none() {
                    self.ask_notifyd(cx);
                }
                self.follow(cx);
            }
            InstalledCommand::Set(place, value) => self.set(place, value, cx),
            InstalledCommand::Count(place, _, number) => {
                self.set(place, SettingValue::Number(number), cx);
            }
            InstalledCommand::Typed(place, text) => {
                let Some(SettingsRow::Text { max, .. }) = self.row_of(&place) else { return };
                // A line that was pasted may be longer, or have a tab.
                let text = text.chars().filter(|c| !c.is_control()).take(*max as usize).collect();
                if self.typing.as_ref().is_some_and(|typing| typing.place != place) {
                    self.rests(cx);
                }
                self.changes += 1;
                self.typing = Some(Typing { place, text, until: cx.now().plus(QUIET) });
            }
            InstalledCommand::Rests => self.rests(cx),
            InstalledCommand::Wrote(done) => {
                self.writing = false;
                self.changes += 1;
                if let Err(why) = done {
                    self.why = Some(t!("not-saved", why = Text::data(&why)));
                    cx.announce(t!("not-saved", why = Text::data(&why)));
                }
                if self.changed.is_empty() {
                    self.ask(cx);
                } else {
                    self.write(cx);
                }
            }
            InstalledCommand::Starts(id, on) => {
                let changes = startup::have_start(&self.store.get(), &id, on);
                for change in changes {
                    cx.send(&self.store, change);
                }
            }
            InstalledCommand::Key(key, on) => self.key(&key, on, cx),
            InstalledCommand::Notices(heard) => self.notices = Some(heard),
            InstalledCommand::Show(word) => {
                if let Some(app) = self.said().map(Sender::App) {
                    self.notify(Change::Show { app, show: notices::show_of(&word) }, cx);
                }
            }
            InstalledCommand::Kind(kind, on) => {
                if let Some(app) = self.said().map(Sender::App) {
                    self.notify(Change::Kind { app, kind: kind.id, on }, cx);
                }
            }
            InstalledCommand::Noticed(done) => {
                if let Err(why) = done {
                    let why = t!("not-changed", why = why);
                    cx.announce(why.clone());
                    self.why = Some(why);
                }
                self.ask(cx);
            }
            InstalledCommand::Press(button) => {
                self.why = None;
                cx.last_press(|serial| InstalledCommand::Pressed(button, serial));
            }
            InstalledCommand::Pressed(button, serial) => {
                let Some((id, serial)) = self.open().map(str::to_owned).zip(serial) else { return };
                let ButtonOf { page, row, command, .. } = button;
                let pressed = Pressed { id, page, row, command, serial };
                let asked = self.asked.clone();
                cx.spawn_blocking(move || asked.press(&pressed), InstalledCommand::Ran);
            }
            InstalledCommand::Ran(done) => {
                if let Err(why) = done {
                    let why = t!("installed-not-run", why = Text::data(&why));
                    cx.announce(why.clone());
                    self.why = Some(why);
                    // The app may have been updated.
                    self.ask(cx);
                }
            }
            InstalledCommand::Clear => {
                self.why = None;
                self.clearing = Some(Clearing::Asks { keyring: false });
            }
            InstalledCommand::KeyringToo(keyring) => {
                self.clearing = Some(Clearing::Asks { keyring });
            }
            InstalledCommand::ClearSo => {
                cx.last_press(InstalledCommand::ClearPressed);
            }
            InstalledCommand::NotClear => self.clearing = None,
            InstalledCommand::ClearPressed(serial) => self.clear(serial, cx),
            InstalledCommand::Cleared(id, done) => self.cleared(&id, &done, cx),
            InstalledCommand::WorksIn(id, its) => self.works_in(&id, its),
            InstalledCommand::TakeBack(path) => self.places.asks(path),
            InstalledCommand::TakeBackSo => self.take_back(cx),
            InstalledCommand::NotBack => self.places.leaves(),
            InstalledCommand::TakenBack(id, done) => self.taken_back(&id, done, cx),
        }
    }
}

impl Leaves for Installed {
    fn leaves(&mut self) {
        // The thread ends by itself.
        drop(self.flush());
        self.may_use = None;
    }
}

impl Drop for Installed {
    /// Writes what is still on its way, as the window is closed right after a
    /// change.
    fn drop(&mut self) {
        if let Some(thread) = self.flush() {
            let _ = thread.join();
        }
    }
}
