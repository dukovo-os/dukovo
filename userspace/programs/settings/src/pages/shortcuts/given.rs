// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What has keys now, and the changes of them.
//!
//! Three settings of windowd.json(5) give keys: the changes of the
//! desktop's own, the person's list of what they open, and what they allowed
//! apps. A key that goes from one to another changes two entries, often of
//! two of these settings, which is one edit of the file
//! ([`StoreCommand::EditAll`]): no program ever reads that both have it, or
//! neither. Which keys something can have, and what has them, is for
//! [`desktop_keys::Table`] to say, but for the keys of apps, of which it
//! knows nothing.

use desktop_keys::shortcut::Named;
use desktop_keys::{Change, For, Group, Key as Pressed, Keys, Row, TABLE, Table, Why};
use dukui::{Text, t};
use manifest::bundle::id_said;
use serde_json::{Map, Value, json};
use settings_file::windows::{OWN_MOST, OwnKey};

use crate::change::Edit;
use crate::key::Key::{self, Windows};
use crate::pages::installed::languages;
use crate::pages::{PAGES, Page, startup};
use crate::store::{App, Store, StoreCommand};

/// The changes of the desktop's keys, by the IDs of its table.
pub(super) const CHANGED: Key = Windows("keys.changed");
/// The keys that open what the person chose.
pub(super) const OWN: Key = Windows("keys.own");
/// The keys that apps have wherever the person works, by bundle and command.
pub(super) const APPS: Key = Windows("global_shortcuts");

/// The most keys of apps that are listed, which a file written by hand can
/// have any number of: a desktop where every key of a keyboard is an app's
/// has fewer.
const APPS_MOST: usize = 256;

/// The most characters of an ID that show: a launcher's and a command's have
/// no more.
const ID_MOST: usize = 128;

/// The launcher whose tasks are the pages of this program.
const SETTINGS: &str = "settings";

/// Something that has keys, or can have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum What {
    /// What the desktop does by itself, a row of its table.
    Row(&'static Row),
    /// The entry at this place of the person's list, from 1.
    Own(u32),
    /// A command of an app, by the name of what is said of the app
    /// (`Adds::said_id`) and the command's ID.
    App(String, String),
    /// What the person is about to add to their list.
    New,
    /// The keys of the screen reader, which are in no table: every key while
    /// one of its own is held.
    Reader,
}

/// What a key can open: a launcher, or one of its tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Opens {
    pub(super) launcher: String,
    pub(super) task: Option<String>,
}

/// The key that an app was allowed for a command, or none that the person
/// took from it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AppKey {
    bundle: String,
    command: String,
    keys: String,
}

/// A command that an app's manifest asks to have keys for (ADR 1291).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asks {
    bundle: String,
    command: String,
    /// What it does, in the app's words.
    name: String,
}

/// Everything that has keys, as the settings are.
#[derive(Clone, Debug, Default)]
pub(super) struct Given {
    table: Table,
    /// The changes of the system's file alone, and those that hold.
    built: Value,
    changed: Value,
    own: Vec<Option<OwnKey>>,
    of_apps: Vec<AppKey>,
    asks: Vec<Asks>,
    apps: Vec<App>,
    /// The icons of the set that the person chose for programs of their own,
    /// by the launchers' IDs.
    icons: Vec<(String, String)>,
}

/// `id` as it shows, whatever a file has for one.
fn shown_id(id: &str) -> String {
    id.chars().filter(|letter| !letter.is_control()).take(ID_MOST).collect()
}

/// `first`, the keys of a row, as they show for a row of `run` keys: from
/// the first of them to the last.
fn of_several(first: String, run: u8) -> String {
    match run {
        1 => first,
        of if first.ends_with("F1") => format!("{first} to F{of}"),
        of => format!("{first} to {of}"),
    }
}

/// Whether `icon`, that of a launcher of the person's own, is a name of the
/// set and not a picture's path.
fn is_of_the_set(icon: &str) -> bool {
    !icon.is_empty() && !icon.starts_with('/')
}

/// The text at `id` in the object `of`.
fn text_at<'a>(of: &'a Value, id: &str) -> Option<&'a str> {
    of.get(id).and_then(Value::as_str)
}

/// The keys that `value`, the setting of the apps' keys, has.
fn of_apps(value: &Value) -> Vec<AppKey> {
    let bundles = value.as_object().into_iter().flatten();
    let commands = bundles.flat_map(|(bundle, commands)| {
        commands.as_object().into_iter().flatten().filter_map(move |(command, keys)| {
            let (bundle, command) = (bundle.clone(), command.clone());
            Some(AppKey { bundle, command, keys: keys.as_str()?.to_owned() })
        })
    });
    commands.take(APPS_MOST).collect()
}

/// The commands that the installed apps ask to have keys for.
fn asks(store: &Store) -> Vec<Asks> {
    let languages = languages();
    let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
    let all = store.adds().iter().flat_map(|adds| {
        let languages = &languages;
        adds.entries.shortcuts.iter().map(move |its| {
            let (bundle, command) = (adds.said_id(), its.command.0.clone());
            let entry = format!("shortcuts.{command}");
            let name = adds.called(&entry, &its.name.0, languages).to_owned();
            Asks { bundle, command, name }
        })
    });
    all.take(APPS_MOST).collect()
}

impl Given {
    /// What has keys as `store` has the settings.
    pub(super) fn of(store: &Store) -> Given {
        let icons = store.own().iter().filter(|own| is_of_the_set(&own.icon));
        Given {
            icons: icons.map(|own| (own.id(), own.icon.clone())).collect(),
            table: store.windows().key_table(),
            built: store.built(CHANGED),
            changed: store.value(CHANGED),
            own: store.windows().keys().own().to_vec(),
            of_apps: of_apps(&store.value(APPS)),
            asks: asks(store),
            apps: store.apps(),
        }
    }

    /// The entries of the person's list that are none that is wrong.
    pub(super) fn own(&self) -> impl Iterator<Item = What> {
        let places = (1..).zip(&self.own);
        places.filter(|(_, own)| own.is_some()).map(|(place, _)| What::Own(place))
    }

    /// Whether the person's list has room for one more.
    pub(super) fn has_room(&self) -> bool {
        self.own.len() < OWN_MOST
    }

    /// The commands of apps that the person gave a key once, and those that
    /// an installed app asks to have one for.
    pub(super) fn of_apps(&self) -> impl Iterator<Item = What> {
        let given = self.of_apps.iter().map(|its| (&its.bundle, &its.command));
        let asks = self.asks.iter().map(|its| (&its.bundle, &its.command));
        let asks = asks.filter(|(bundle, command)| self.app_key(bundle, command).is_none());
        given.chain(asks).map(|(bundle, command)| What::App(bundle.clone(), command.clone()))
    }

    fn own_at(&self, place: u32) -> Option<&OwnKey> {
        self.own.get(usize::try_from(place).ok()?.checked_sub(1)?)?.as_ref()
    }

    fn app_key(&self, bundle: &str, command: &str) -> Option<&str> {
        let its = self.of_apps.iter().find(|its| its.bundle == bundle && its.command == command);
        its.map(|its| &its.keys[..])
    }

    /// What `row` is built with on this computer, as a file writes it: what
    /// the system's file has, or else the table.
    fn built_with(&self, row: &Row) -> &str {
        text_at(&self.built, row.id).unwrap_or(row.keys[0])
    }

    /// Whether the person gave `row` other keys than it is built with.
    pub(super) fn is_changed(&self, row: &Row) -> bool {
        let written = text_at(&self.changed, row.id);
        written.is_some_and(|written| written != self.built_with(row))
    }

    /// Whether `keys`, as a person typed them to search, are among those of
    /// `what`: also one of several, such as Super+3, and in any order.
    pub(super) fn holds(&self, what: &What, keys: Keys) -> bool {
        match (self.table.holder(keys), what) {
            (Some(held), What::Row(row)) => held.row == Some(row),
            (Some(held), What::Own(place)) => held.row.is_none() && held.number == *place,
            _ => {
                let its = match what {
                    What::App(bundle, command) => self.app_key(bundle, command),
                    _ => None,
                };
                its.and_then(Keys::read).is_some_and(|its| its.clashes(keys))
            }
        }
    }

    /// The keys that `written` writes as they show once `what` has them.
    pub(super) fn shows(what: &What, written: &str) -> Text {
        match Keys::read(written) {
            Some(keys) => {
                let first = keys.to_string();
                let shown = match what {
                    What::Row(row) => of_several(first, row.run),
                    _ => first,
                };
                Text::data(&shown)
            }
            None => t!("shortcut-none"),
        }
    }

    /// The keys that do `what` now, as they show; none if none does.
    pub(super) fn keys(&self, what: &What) -> Option<String> {
        match what {
            What::Row(row) => Some(of_several(self.table.shown(row.id)?, row.run)),
            What::Own(place) => {
                let held = self.table.held().iter();
                let mut its = held.filter(|held| held.row.is_none() && held.number == *place);
                its.next().map(|held| held.keys.to_string())
            }
            What::App(bundle, command) => {
                let keys = self.app_key(bundle, command).filter(|keys| !keys.is_empty())?;
                Some(Keys::read(keys).map_or_else(|| shown_id(keys), |keys| keys.to_string()))
            }
            What::New | What::Reader => None,
        }
    }

    /// The keys that `what` is built with, as they show.
    pub(super) fn as_built(&self, what: &What) -> String {
        match what {
            What::Row(row) => self.built_with(row).to_owned(),
            _ => String::new(),
        }
    }

    /// What `what` is called.
    pub(super) fn name(&self, what: &What) -> Text {
        match what {
            What::Row(row) => does(row),
            What::Own(place) => self.own_at(*place).map_or_else(
                || Text::verbatim(""),
                |own| {
                    let OwnKey { launcher, task, .. } = own.clone();
                    self.opens(&Opens { launcher, task })
                },
            ),
            What::App(bundle, command) => {
                let of_bundle = |app: &&App| {
                    app.said.strip_prefix(&bundle[..]).is_some_and(|rest| rest.starts_with('/'))
                };
                let app = self.apps.iter().find(of_bundle);
                let app = app.map_or_else(|| shown_id(id_said(bundle)), |app| app.name.clone());
                let asks = |its: &&Asks| its.bundle == *bundle && its.command == *command;
                if let Some(its) = self.asks.iter().find(asks) {
                    let does = Text::data(&its.name);
                    return t!("shortcut-of", app = Text::data(&app), does = does);
                }
                // An app whose manifest does not say it names a command by
                // its own ID alone, as "player.toggle-pause".
                let command = shown_id(command.rsplit(['.', ':']).next().unwrap_or(command));
                let command = command.replace(['-', '_'], " ");
                t!("shortcut-of", app = Text::data(&app), does = Text::data(&command))
            }
            What::New => t!("shortcut-new"),
            What::Reader => t!("does-reader"),
        }
    }

    /// What `opens` is called: the app, and what of it.
    pub(super) fn opens(&self, opens: &Opens) -> Text {
        let app = self.apps.iter().find(|app| app.id == opens.launcher);
        let name = app.map_or_else(|| shown_id(&opens.launcher), |app| app.name.clone());
        let Some(task) = &opens.task else { return Text::data(&name) };
        let page = (opens.launcher == SETTINGS).then(|| Page::named(task)).flatten();
        let does = match page {
            Some(page) => (page.title)(),
            None => {
                let its = app.and_then(|app| app.tasks.iter().find(|its| its.id == *task));
                its.map_or_else(|| Text::data(&shown_id(task)), |its| Text::data(&its.name))
            }
        };
        t!("shortcut-of", app = Text::data(&name), does = does)
    }

    /// The icon of `what`, which only what the person or an app added has.
    pub(super) fn icon(&self, what: &What) -> Option<&str> {
        match what {
            What::Own(place) => Some(self.icon_of(&self.own_at(*place)?.launcher)),
            What::App(..) => Some(startup::icon("", false)),
            What::Row(_) | What::New | What::Reader => None,
        }
    }

    /// The icon of the launcher `id`.
    pub(super) fn icon_of(&self, id: &str) -> &str {
        let own = self.apps.iter().any(|app| app.own && app.id == id);
        let chosen = self.icons.iter().find(|(of, _)| of == id).map(|(_, icon)| &icon[..]);
        chosen.unwrap_or_else(|| startup::icon(id, own))
    }

    /// All that a key can be made to open: every app with its tasks, the
    /// person's own programs among them, and the pages of Settings.
    pub(super) fn offers(&self) -> Vec<Opens> {
        let all = self.apps.iter().flat_map(|app| {
            let pages = PAGES.iter().map(|page| page.id.to_owned());
            let pages = pages.filter(|_| app.id == SETTINGS);
            let tasks = app.tasks.iter().map(|task| task.id.clone()).chain(pages);
            let launcher = app.id.clone();
            [None]
                .into_iter()
                .chain(tasks.map(Some))
                .map(move |task| Opens { launcher: launcher.clone(), task })
        });
        all.collect()
    }

    /// `keys`, which the person pressed for `what`, as its setting writes
    /// them: for a row of several keys the first of them, whichever of its
    /// digits or function keys was pressed.
    pub(super) fn written(what: &What, keys: Keys) -> String {
        let first = match (what, keys.key) {
            (What::Row(Row { run: 2.., .. }), Pressed::Digit(_)) => Pressed::Digit(1),
            (What::Row(Row { run: 2.., .. }), Pressed::Named(Named::F(_))) => {
                Pressed::Named(Named::F(1))
            }
            (_, key) => key,
        };
        Keys { key: first, ..keys }.to_string()
    }

    /// What has to give up its keys for `what` to have those that `written`
    /// writes, or for none the ones that it is built with.
    ///
    /// # Errors
    ///
    /// Why it cannot have them at all.
    pub(super) fn others(&self, what: &What, written: Option<&str>) -> Result<Vec<What>, Why> {
        let (asks, written) = match what {
            What::Row(row) => (For::Row(row), written.or_else(|| text_at(&self.built, row.id))),
            What::Own(place) => (For::Own(Some(*place)), written),
            What::App(..) => (For::App, written),
            What::New => (For::Own(None), written),
            What::Reader => return Err(Why::Never),
        };
        let held = self.table.others(asks, written)?;
        let own = |held: &desktop_keys::Held| held.row.map_or(What::Own(held.number), What::Row);
        let mut others: Vec<What> = held.iter().map(own).collect();
        let wanted = asks.keys(written)?;
        for its in &self.of_apps {
            let app = What::App(its.bundle.clone(), its.command.clone());
            let its = Keys::read(&its.keys);
            if app != *what && its.is_some_and(|its| wanted.iter().any(|keys| keys.clashes(its))) {
                others.push(app);
            }
        }
        Ok(others)
    }

    /// The change that gives `what` the keys `written`, or for none those
    /// that it is built with, and leaves each of `from` with none.
    pub(super) fn give(&self, what: &What, written: Option<&str>, from: &[What]) -> StoreCommand {
        let mut edits = Edits::default();
        for other in from {
            self.edit(&mut edits, other, Some(""));
        }
        self.edit(&mut edits, what, written);
        edits.command()
    }

    /// The change that has the keys `written` open `opens`, and leaves each
    /// of `from` with none.
    pub(super) fn add(&self, opens: &Opens, written: &str, from: &[What]) -> StoreCommand {
        let mut edits = Edits::default();
        for other in from {
            self.edit(&mut edits, other, Some(""));
        }
        let Opens { launcher, task } = opens.clone();
        edits.own.push(Listed::Add(OwnKey { keys: written.to_owned(), launcher, task }));
        edits.command()
    }

    /// The change that takes `what`, which the person or an app added, away.
    /// An app that is refused its key asks for it no more, so what it asked
    /// for stays, with none.
    pub(super) fn remove(&self, what: &What) -> StoreCommand {
        let mut edits = Edits::default();
        match what {
            What::Own(place) => {
                let own = self.own_at(*place).cloned();
                edits.own.extend(own.map(|own| Listed::Remove(*place, own)));
            }
            _ => self.edit(&mut edits, what, Some("")),
        }
        edits.command()
    }

    fn edit(&self, edits: &mut Edits, what: &What, written: Option<&str>) {
        match what {
            What::Row(row) => {
                // Keys as built are no change.
                let written = written.filter(|written| *written != self.built_with(row));
                edits.rows.push((row.id, written.map(str::to_owned)));
            }
            What::Own(place) => {
                let keys = written.unwrap_or_default().to_owned();
                let own = self.own_at(*place).cloned();
                edits.own.extend(own.map(|own| Listed::Keys(*place, own, keys)));
            }
            What::App(bundle, command) => {
                let keys = written.unwrap_or_default().to_owned();
                let (bundle, command) = (bundle.clone(), command.clone());
                edits.apps.push(AppKey { bundle, command, keys });
            }
            What::New | What::Reader => {}
        }
    }

    /// The setting that the keys of `what` are in.
    pub(super) fn setting(what: &What) -> Key {
        match what {
            What::Row(_) | What::Reader => CHANGED,
            What::Own(_) | What::New => OWN,
            What::App(..) => APPS,
        }
    }

    /// The rows of the desktop's table that show among `group`, and the
    /// screen reader's keys among the aids.
    pub(super) fn rows(group: Group) -> impl Iterator<Item = What> {
        let its = TABLE.iter().filter(move |row| row.group == group).map(What::Row);
        its.chain((group == Group::Aids).then_some(What::Reader))
    }

    /// Whether `what` can be given other keys: neither what a person gets
    /// out of trouble with nor Super alone can.
    pub(super) fn can_change(what: &What) -> bool {
        let is_fast = |row: &Row| matches!(row.change, Change::Never | Change::Off);
        !(matches!(what, What::Row(row) if is_fast(row)) || *what == What::Reader)
    }

    /// Whether nobody changes the keys of `what`, not even to none.
    pub(super) fn is_kept(what: &What) -> bool {
        let never = |row: &Row| row.change == Change::Never;
        matches!(what, What::Row(row) if never(row)) || *what == What::Reader
    }
}

/// A change of an entry of the person's list. The entry is known by all that
/// it is, as another program may have moved it since.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Listed {
    Add(OwnKey),
    Keys(u32, OwnKey, String),
    Remove(u32, OwnKey),
}

/// The changes of the three settings that are one edit of their file.
#[derive(Default)]
struct Edits {
    /// The rows, each with its keys or none for those as built.
    rows: Vec<(&'static str, Option<String>)>,
    own: Vec<Listed>,
    apps: Vec<AppKey>,
}

impl Edits {
    fn command(self) -> StoreCommand {
        let Edits { rows, own, apps } = self;
        let mut edits = Vec::new();
        if !rows.is_empty() {
            edits.push((CHANGED, Edit::new(move |value| with_rows(value, &rows))));
        }
        if !own.is_empty() {
            edits.push((OWN, Edit::new(move |value| with_listed(value, &own))));
        }
        if !apps.is_empty() {
            edits.push((APPS, Edit::new(move |value| with_apps(value, &apps))));
        }
        StoreCommand::EditAll(edits)
    }
}

/// The object that `value` is, or an empty one.
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        _ => Map::new(),
    }
}

fn with_rows(value: Value, rows: &[(&'static str, Option<String>)]) -> Value {
    let mut changed = object(value);
    for (id, keys) in rows {
        match keys {
            Some(keys) => drop(changed.insert((*id).to_owned(), json!(keys))),
            None => drop(changed.remove(*id)),
        }
    }
    Value::Object(changed)
}

fn with_apps(value: Value, apps: &[AppKey]) -> Value {
    let mut bundles = object(value);
    for AppKey { bundle, command, keys } in apps {
        let mut commands = object(bundles.remove(bundle).unwrap_or_default());
        commands.insert(command.clone(), json!(keys));
        bundles.insert(bundle.clone(), Value::Object(commands));
    }
    Value::Object(bundles)
}

fn with_listed(value: Value, changes: &[Listed]) -> Value {
    let mut list = match value {
        Value::Array(list) => list,
        _ => Vec::new(),
    };
    for change in changes {
        match change {
            Listed::Add(own) if list.len() < OWN_MOST => {
                let mut entry = json!({ "keys": own.keys, "launcher": own.launcher });
                if let Some(task) = &own.task {
                    entry["task"] = json!(task);
                }
                list.push(entry);
            }
            Listed::Add(_) => {}
            Listed::Keys(place, own, keys) => {
                if let Some(at) = place_of(&list, *place, own) {
                    list[at]["keys"] = json!(keys);
                }
            }
            Listed::Remove(place, own) => {
                if let Some(at) = place_of(&list, *place, own) {
                    list.remove(at);
                }
            }
        }
    }
    Value::Array(list)
}

/// Where `own`, which was at `place` from 1, is in `list`, if it still is.
fn place_of(list: &[Value], place: u32, own: &OwnKey) -> Option<usize> {
    let is = |entry: &Value| {
        text_at(entry, "keys") == Some(&own.keys)
            && text_at(entry, "launcher") == Some(&own.launcher)
            && text_at(entry, "task") == own.task.as_deref()
    };
    let at = usize::try_from(place).ok()?.checked_sub(1)?;
    if list.get(at).is_some_and(is) { Some(at) } else { list.iter().position(is) }
}

/// What a row of the desktop's table does, in words. A test holds every row
/// to words of its own.
pub(super) fn does(row: &Row) -> Text {
    match row.id {
        "switch" => t!("does-switch"),
        "switch_back" => t!("does-switch-back"),
        "switch_app" => t!("does-switch-app"),
        "switch_app_back" => t!("does-switch-app-back"),
        "spread" => t!("does-spread"),
        "spread_app" => t!("does-spread-app"),
        "look_through" => t!("does-look-through"),
        "close" => t!("does-close"),
        "window_menu" => t!("does-window-menu"),
        "pane" => t!("does-pane"),
        "pane_switch" => t!("does-pane-switch"),
        "layouts" => t!("does-layouts"),
        "snap_left" => t!("does-snap-left"),
        "snap_right" => t!("does-snap-right"),
        "snap_up" => t!("does-snap-up"),
        "snap_down" => t!("does-snap-down"),
        "screen_before" => t!("does-screen-before"),
        "screen_after" => t!("does-screen-after"),
        "clear" => t!("does-clear"),
        "overview" => t!("does-overview"),
        "desktop_new" => t!("does-desktop-new"),
        "desktop_close" => t!("does-desktop-close"),
        "desktop_before" => t!("does-desktop-before"),
        "desktop_after" => t!("does-desktop-after"),
        "carry_before" => t!("does-carry-before"),
        "carry_after" => t!("does-carry-after"),
        "super_menu" => t!("does-super-menu"),
        "search" => t!("does-search"),
        "orb_menu" => t!("does-orb-menu"),
        "run" => t!("does-run"),
        "files" => t!("does-files"),
        "settings" => t!("does-settings"),
        "clipboard" => t!("does-clipboard"),
        "app" => t!("does-app"),
        "new_window" => t!("does-new-window"),
        "taskbar" => t!("does-taskbar"),
        "area" => t!("does-area"),
        "center" => t!("does-center"),
        "notices_close" => t!("does-notices-close"),
        "card" => t!("does-card"),
        "stop_clients" => t!("does-stop-clients"),
        "terminal" => t!("does-terminal"),
        "lock" => t!("does-lock"),
        "sleep" => t!("does-sleep"),
        "end" => t!("does-end"),
        "secure" => t!("does-secure"),
        "console" => t!("does-console"),
        "picture_part" => t!("does-picture-part"),
        "picture_window" => t!("does-picture-window"),
        "picture_screen" => t!("does-picture-screen"),
        "magnify" => t!("does-magnify"),
        "magnify_less" => t!("does-magnify-less"),
        "magnify_off" => t!("does-magnify-off"),
        "screens_back" => t!("does-screens-back"),
        "lens" => t!("does-lens"),
        "colors" => t!("does-colors"),
        "larger" => t!("does-larger"),
        "smaller" => t!("does-smaller"),
        "mouse_keys" => t!("does-mouse-keys"),
        "reader" => t!("does-turn-reader"),
        "touchpad" => t!("does-touchpad"),
        "brighter" => t!("does-brighter"),
        "darker" => t!("does-darker"),
        "brightness_next" => t!("does-brightness-next"),
        "darkest" => t!("does-darkest"),
        "louder" => t!("does-louder"),
        "quieter" => t!("does-quieter"),
        "mute" => t!("does-mute"),
        id => Text::verbatim(id),
    }
}

/// Why keys cannot be what the person pressed them for, for them to read
/// after `keys`.
pub(super) fn why_not(why: Why, keys: &str) -> Text {
    let keys = Text::data(keys);
    match why {
        Why::Types => t!("keys-type", keys = keys),
        Why::Reader => t!("keys-reader", keys = keys),
        Why::Desktop => t!("keys-desktop", keys = keys),
        Why::Taken(row) => t!("keys-never", keys = keys, by = does(row)),
        Why::NoKeys => t!("keys-not-first", keys = keys),
        // These are of what has no key to press.
        Why::Alone | Why::OnlyOff | Why::Never | Why::Unknown | Why::TakenByOwn => {
            t!("keys-none-such", keys = keys)
        }
    }
}
