// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the windows were, for those that show again to show there
//! (`dukovo_session_v1`, ADR 0729).
//!
//! A program gives a window a name that lasts longer than the window
//! does: its main window, the terminal of one profile. With the name
//! of the window's application it is the window's [`Key`]. windowd
//! keeps a table of where each window with a key last was (a
//! [`Place`]): the screen, the corner and the size of its frame there,
//! what of the screen it filled, its desktop, and whether it was
//! minimized, kept on top or on all desktops. A window that shows with a
//! key the table has shows on that screen, at that corner and size, filling
//! what it filled ([`crate::windows`]).
//!
//! The table is a file among the person's own, written a second after
//! the windows last changed, whole and beside the old one, which it
//! then takes the place of. It outlives windowd, and so do the places.
//!
//! The file also says what a window server finds that is started again
//! in its desktop, in the place of one that ended (ADR 0848): which of
//! the windows were open, and each screen's desktops with where their
//! zones meet. Such a server has the desktops as they were, and for
//! [`AWAITED_NS`] from its start it awaits the windows that were open:
//! one that shows again within them is put back on its desktop,
//! minimized if it was. A desktop's first window server awaits none:
//! a program the person starts shows where they are. It has the desktops
//! as they were too, and a window of a program that the sign-in started
//! shows on the one it was on, unless the person keeps no desktops
//! (windowd.json(5), `windows.keep_desktops`). Nothing of them is in the
//! file then.
//!
//! The protocol is spoken from the table of `window-protocols`, with
//! no code written by a tool.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value, json};
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use window_protocols::session::{MANAGER, NAME_MOST, manager};

use crate::session_protocol;
use crate::shell::{Shell, app_of};
use crate::windows::desks::{self, Desks, Row};
use crate::windows::tabs::sets::Saved;
use crate::windows::zones::{Fills, Level, Place as Column, Side, Splits, Zone};

/// The file the table is kept in, from the person's home folder.
pub const FILE: &str = ".config/windowd-session.json";

/// The file that says what a trial of the screens puts back, while one runs
/// ([`Desktop::keep_trial`](crate::desktop::Desktop::keep_trial)), from the
/// person's home folder. What it says is laid at the next start with no
/// question, so it is in the folder of windowd's that an app with all of the
/// person's files only reads (systools' `bundles::guarded`, ADR 1214).
pub const TRIAL: &str = ".local/state/windowd/screens.json";

/// How many windows' places are kept at the most. When there are more,
/// those that changed longest ago are let go of.
const KEPT_MOST: usize = 256;

/// How long the windows have to have stayed as they are before the
/// table is written, in nanoseconds: a window that is dragged changes
/// its place with every motion.
const QUIET_NS: u64 = 1_000_000_000;

/// How long a window server that was started again awaits the windows
/// that were open, in nanoseconds. A program that finds the desktop
/// again shows its windows in a moment; a window that shows later is
/// one the person opened, and shows where they are.
pub const AWAITED_NS: u64 = 30_000_000_000;

/// How many screens' desktops are read from the file at the most.
const SCREENS_MOST: usize = 64;

/// What a window is known again by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The name of its application (`xdg_toplevel.set_app_id`).
    pub app: String,
    /// The name its program gave it.
    pub name: String,
}

/// Where a window was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The name of the screen it was on, and how wide and high that
    /// screen's area of the desktop was.
    pub screen: String,
    pub screen_size: (i32, i32),
    /// Which of the screen's desktops it was on.
    pub desk: usize,
    /// The corner of its frame's box, from the corner of the screen's
    /// area, while it filled nothing of the screen; `None` for a window
    /// that never did.
    pub at: Option<(i32, i32)>,
    /// How wide and high its frame's box was then.
    pub frame: Option<(i32, i32)>,
    /// What of the screen it filled: nothing, all of it, or a zone.
    pub fills: Fills,
    /// Whether it was minimized.
    pub minimized: bool,
    /// The number of the group of windows it was in, 0 for none.
    pub group: u32,
    /// Which tab of a frame it was, if it shared one.
    pub tab: Option<Saved>,
    /// Whether the person kept it on top, and had it on all desktops.
    pub above: bool,
    pub everywhere: bool,
}

/// The name a program gave a window, kept with the window.
#[derive(Debug, Default)]
struct Named(RefCell<Option<String>>);

/// The key of `window`: none for a window whose program gave it no
/// name, or whose application has none.
pub fn key_of(window: &Window) -> Option<Key> {
    let name = window.user_data().get::<Named>()?.0.borrow().clone()?;
    let app = app_of(window.toplevel()?);
    (!app.is_empty()).then_some(Key { app, name })
}

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Table {
    /// Where each window was. The one that changed last is last.
    kept: Vec<(Key, Place)>,
    /// The keys of the windows that are open.
    open: Vec<Key>,
    /// Each screen's desktops, and where their zones meet.
    desks: Desks,
}

impl Table {
    /// The same with every window on the first desktop, and with nothing of
    /// the screens' desktops.
    fn without_desks(&self) -> Table {
        let mut table = Table { desks: Desks::default(), ..self.clone() };
        table.kept.iter_mut().for_each(|(_, place)| place.desk = 0);
        table
    }
}

/// The table of the places, and the file it is kept in.
#[derive(Debug, Default)]
pub struct Places {
    table: Table,
    /// Whether the desktops stay for the next sign-in, and whether they did
    /// from the one before to this window server, a desktop's first.
    desks_stay: bool,
    desks_stayed: bool,
    /// The keys of the windows that were open when the window server
    /// before this one ended and have not shown since, and until when
    /// they are awaited. None in a desktop's first window server.
    awaited: Vec<Key>,
    awaited_until: u64,
    file: Option<PathBuf>,
    /// Whether the table has changes the file has not, and the time it
    /// was first asked when it is due since the last of them.
    changed: bool,
    since: Cell<Option<u64>>,
}

impl Places {
    /// The table that is kept in `file`, and what is wrong with the
    /// file if it cannot be read: the table is then empty, and the file
    /// is written anew with the next change.
    ///
    /// `again_at` is the time on the monotonic clock, for a window
    /// server that is started again in its desktop: the windows that
    /// were open are awaited from then. A desktop's first window server
    /// awaits none, and writes the file without them. The desktops are as
    /// the file has them if `desks_stay`, and else each screen has one.
    pub fn read(
        file: PathBuf,
        again_at: Option<u64>,
        desks_stay: bool,
    ) -> (Places, Option<String>) {
        let (table, wrong) = match fs::read_to_string(&file) {
            Ok(text) => match table_of(&text) {
                Ok(table) => (table, None),
                Err(why) => (Table::default(), Some(format!("{}: {why}", file.display()))),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Table::default(), None),
            Err(error) => (Table::default(), Some(format!("{}: {error}", file.display()))),
        };
        let desks_stayed = desks_stay && again_at.is_none();
        let mut places =
            Places { table, desks_stay, desks_stayed, file: Some(file), ..Places::default() };
        // No window is open under a window server that has just
        // started: those that were are awaited, or forgotten.
        let were_open = core::mem::take(&mut places.table.open);
        match again_at {
            Some(now_ns) => {
                (places.awaited, places.awaited_until) = (were_open, now_ns + AWAITED_NS);
            }
            None => places.changed = !were_open.is_empty(),
        }
        if !desks_stay && places.table != places.table.without_desks() {
            (places.table, places.changed) = (places.table.without_desks(), true);
        }
        (places, wrong)
    }

    /// The largest number of a group the table has, 0 with none: the
    /// numbers above it are not used yet.
    pub fn highest_group(&self) -> u32 {
        self.table.kept.iter().map(|(_, place)| place.group).max().unwrap_or(0)
    }

    /// The largest number of a frame's set of tabs the table has, 0 with none.
    pub fn highest_set(&self) -> u32 {
        let sets = self.table.kept.iter().filter_map(|(_, place)| place.tab);
        sets.map(|tab| tab.set).max().unwrap_or(0)
    }

    /// Where the window of `key` last was.
    pub fn of(&self, key: &Key) -> Option<&Place> {
        self.table.kept.iter().find(|(kept, _)| kept == key).map(|(_, place)| place)
    }

    /// Whether the window of `key` is awaited: it was open when the
    /// window server before this one ended, and has not shown since.
    pub fn awaits(&self, key: &Key) -> bool {
        self.awaited.contains(key)
    }

    /// Whether the desktops are those the person had when they signed out: a
    /// window that the sign-in brings belongs on the one it was on.
    pub fn desks_stayed(&self) -> bool {
        self.desks_stayed
    }

    /// The desktops, and which of them each window is on, are kept in the
    /// file from now on if they `stay`, and else nothing of them is.
    pub fn keep_desks(&mut self, stay: bool) {
        if core::mem::replace(&mut self.desks_stay, stay) != stay {
            (self.changed, self.since) = (true, Cell::new(None));
        }
    }

    /// When the windows that are awaited are awaited no more, on the
    /// monotonic clock, if any is.
    pub fn awaited_until(&self) -> Option<u64> {
        (!self.awaited.is_empty()).then_some(self.awaited_until)
    }

    /// Lets go, at `now_ns`, of the windows that were awaited until
    /// then and have not shown.
    pub fn tick(&mut self, now_ns: u64) {
        if self.awaited_until().is_some_and(|until| until <= now_ns) {
            self.awaited.clear();
            (self.changed, self.since) = (true, Cell::new(None));
        }
    }

    /// Each screen's desktops and where their zones meet, as the table
    /// has them.
    pub fn desks(&self) -> &Desks {
        &self.table.desks
    }

    /// The windows with keys are `placed` now, each where it is said to
    /// be if it has a place, and the screens' desktops are `desks`.
    pub fn note(&mut self, placed: Vec<(Key, Option<Place>)>, desks: &Desks) {
        let table = &mut self.table;
        let mut changed = false;
        // A key is one window's, so as many keys that are all known as
        // open are the same keys.
        let open = |key: &Key| placed.iter().any(|(open, _)| open == key);
        if table.open.len() != placed.len() || !table.open.iter().all(open) {
            table.open = placed.iter().map(|(key, _)| key.clone()).collect();
            changed = true;
        }
        // A window that shows is awaited no more.
        self.awaited.retain(|key| !open(key));
        if table.desks != *desks {
            table.desks = desks.clone();
            changed = true;
        }
        for (key, place) in placed {
            let Some(place) = place else { continue };
            let known = table.kept.iter().position(|(kept, _)| *kept == key);
            if known.is_some_and(|known| table.kept[known].1 == place) {
                continue;
            }
            if let Some(known) = known {
                table.kept.remove(known);
            }
            table.kept.push((key, place));
            changed = true;
        }
        let over = table.kept.len().saturating_sub(KEPT_MOST);
        table.kept.drain(..over);
        if changed {
            (self.changed, self.since) = (true, Cell::new(None));
        }
    }

    /// When the table is to be written, on the monotonic clock, if it
    /// has changes the file has not: [`QUIET_NS`] after the first time
    /// this is asked since the last of them, which is `now_ns` if this
    /// is that time.
    pub fn due(&self, now_ns: u64) -> Option<u64> {
        if !self.changed || self.file.is_none() {
            return None;
        }
        let since = self.since.get().unwrap_or(now_ns);
        self.since.set(Some(since));
        Some(since + QUIET_NS)
    }

    /// Writes the table to its file, if it has changes the file has
    /// not. The file is written whole beside the old one, for the
    /// person alone to read, and then takes its place, so that no
    /// reader finds half of it.
    ///
    /// # Errors
    ///
    /// Why the file was not written, for the person to read. The
    /// changes are written with the next ones.
    pub fn write(&mut self) -> Result<(), String> {
        let Some(file) = self.file.as_deref().filter(|_| self.changed) else { return Ok(()) };
        (self.changed, self.since) = (false, Cell::new(None));
        let said = |why: &dyn Display| format!("{}: {why}", file.display());
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder).map_err(|err| said(&err))?;
        }
        let mut beside = file.as_os_str().to_owned();
        beside.push(".new");
        let beside = PathBuf::from(beside);
        // The names are the programs' and the windows the person's: the
        // file is for nobody else to read. It is on the disk before it
        // takes the old one's place, so that a machine that stops then
        // has one of the two whole.
        let mut how = fs::OpenOptions::new();
        how.write(true).create(true).truncate(true).mode(0o600);
        let written = how.open(&beside).and_then(|mut new| {
            // A window that is awaited is open still, to a window
            // server that takes this one's place before it shows.
            let open = |key: &Key| self.table.open.contains(key) || self.awaited.contains(key);
            let text = if self.desks_stay {
                text_of(&self.table, open)
            } else {
                text_of(&self.table.without_desks(), open)
            };
            new.write_all(text.as_bytes())?;
            new.sync_all()
        });
        written.and_then(|()| fs::rename(&beside, file)).map_err(|err| said(&err))
    }
}

/// The names of the zones in the file.
const ZONES: [(&str, Zone); 9] = [
    ("left", Zone::Half(Side::Left)),
    ("right", Zone::Half(Side::Right)),
    ("left-upper", Zone::Quarter(Side::Left, Level::Upper)),
    ("left-lower", Zone::Quarter(Side::Left, Level::Lower)),
    ("right-upper", Zone::Quarter(Side::Right, Level::Upper)),
    ("right-lower", Zone::Quarter(Side::Right, Level::Lower)),
    ("left-third", Zone::Third(Column::Left)),
    ("middle-third", Zone::Third(Column::Middle)),
    ("right-third", Zone::Third(Column::Right)),
];

/// What a window fills as the file names it. A window that is full
/// screen is kept as what it filled before.
fn fills_name(fills: Fills) -> &'static str {
    match fills {
        Fills::Nothing | Fills::Screen => "nothing",
        Fills::All => "all",
        Fills::Zone(zone) => {
            ZONES.iter().find(|(_, named)| *named == zone).map_or("nothing", |z| z.0)
        }
    }
}

/// What the file names so.
fn fills_named(name: &str) -> Option<Fills> {
    match name {
        "nothing" => Some(Fills::Nothing),
        "all" => Some(Fills::All),
        zone => ZONES.iter().find(|(named, _)| *named == zone).map(|(_, zone)| Fills::Zone(*zone)),
    }
}

/// The file's text for `table`, in which the windows `open` says are
/// open are marked so.
fn text_of(table: &Table, open: impl Fn(&Key) -> bool) -> String {
    let pair =
        |pair: Option<(i32, i32)>| pair.map_or(Value::Null, |(one, other)| json!([one, other]));
    let window = |(key, place): &(Key, Place)| {
        json!({
            "app": key.app,
            "name": key.name,
            "screen": place.screen,
            "screen_size": pair(Some(place.screen_size)),
            "desktop": place.desk,
            "at": pair(place.at),
            "frame": pair(place.frame),
            "fills": fills_name(place.fills),
            "minimized": place.minimized,
            "group": place.group,
            "tab": place.tab.map(|tab| {
                json!({ "set": tab.set, "place": tab.place, "front": tab.front })
            }),
            "on_top": place.above,
            "all_desktops": place.everywhere,
            "open": open(key),
        })
    };
    let screen = |(name, row): (&String, &Row)| json!({ "name": name, "desktops": row.numbers(), "shown": row.shown() });
    let splits = |((screen, desk), splits): (&(String, usize), &Splits)| {
        let [across, left, right] = splits.shares();
        let [first, second] = splits.columns();
        json!({
            "screen": screen, "desktop": desk, "across": across, "left": left, "right": right,
            "first": first, "second": second,
        })
    };
    let root = json!({
        "windows": table.kept.iter().map(window).collect::<Vec<Value>>(),
        "screens": table.desks.rows.iter().map(screen).collect::<Vec<Value>>(),
        "splits": table.desks.splits.iter().map(splits).collect::<Vec<Value>>(),
    });
    let mut text = serde_json::to_string_pretty(&root).unwrap_or_default();
    text.push('\n');
    text
}

/// The table the file's `text` holds. An entry that is not what
/// windowd writes is left out. A file with no `screens` or `splits` is
/// one of a windowd that kept neither.
///
/// # Errors
///
/// What is wrong with a text that holds no table.
fn table_of(text: &str) -> Result<Table, String> {
    let root = serde_json::from_str::<Value>(text).map_err(|err| format!("not JSON: {err}"))?;
    let windows = root.get("windows").and_then(Value::as_array).ok_or("no list of `windows`")?;
    let mut entries: Vec<(Key, Place, bool)> = windows.iter().filter_map(entry_of).collect();
    let over = entries.len().saturating_sub(KEPT_MOST);
    entries.drain(..over);
    let is_open = |(key, _, open): &(Key, Place, bool)| open.then(|| key.clone());
    let open = entries.iter().filter_map(is_open).collect();
    let kept = entries.into_iter().map(|(key, place, _)| (key, place)).collect();
    let list = |name: &str| root.get(name).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let rows: BTreeMap<String, Row> =
        list("screens").iter().filter_map(row_of).take(SCREENS_MOST).collect();
    // A desktop its screen's row has not has no splits to keep.
    let on_row = |((screen, desk), _): &((String, usize), Splits)| {
        *desk < rows.get(screen).copied().unwrap_or_default().count()
    };
    let splits = list("splits").iter().filter_map(splits_of).filter(on_row);
    let splits = splits.take(SCREENS_MOST * desks::MOST).collect();
    Ok(Table { kept, open, desks: Desks { rows, splits, ..Desks::default() } })
}

/// A whole number of the file's that is none below zero.
fn count_of(entry: &Value, name: &str) -> Option<usize> {
    usize::try_from(entry.get(name)?.as_u64()?).ok()
}

/// One screen's row of desktops in the file: by their numbers, or how many
/// there are from a windowd that gave them none.
fn row_of(entry: &Value) -> Option<(String, Row)> {
    let name = entry.get("name")?.as_str().filter(|name| !name.is_empty())?;
    let number = |number: &Value| u32::try_from(number.as_u64()?).ok();
    let shown = count_of(entry, "shown")?;
    let row = if let Some(numbers) = entry.get("desktops")?.as_array() {
        let numbers = numbers.iter().take(desks::MOST + 1).map(number);
        Row::numbered(&numbers.collect::<Option<Vec<u32>>>()?, shown)?
    } else {
        Row::of(count_of(entry, "desktops")?, shown)?
    };
    Some((name.to_owned(), row))
}

/// The splits of one desktop of a screen in the file.
fn splits_of(entry: &Value) -> Option<((String, usize), Splits)> {
    let screen = entry.get("screen")?.as_str().filter(|name| !name.is_empty())?;
    let share = |name: &str| entry.get(name)?.as_i64();
    let mut splits = Splits::of_shares([share("across")?, share("left")?, share("right")?])?;
    // A file of a windowd that had no columns names none.
    if entry.get("first").is_some() || entry.get("second").is_some() {
        splits = splits.with_columns([share("first")?, share("second")?])?;
    }
    Some(((screen.to_owned(), count_of(entry, "desktop")?), splits))
}

/// The tab a window's entry of the file says it was.
fn tab_of(entry: &Value) -> Option<Saved> {
    let number = |name: &str| u32::try_from(entry.get(name)?.as_u64()?).ok();
    let front = entry.get("front")?.as_bool()?;
    Some(Saved { set: number("set")?, place: number("place")?, front })
}

/// One window's entry of the file: its key, where it was, and whether
/// it was open. An entry of a windowd that kept no such mark was not.
fn entry_of(entry: &Value) -> Option<(Key, Place, bool)> {
    let entry: &Map<String, Value> = entry.as_object()?;
    let text = |name: &str| entry.get(name)?.as_str().map(str::to_owned);
    let pair = |name: &str| -> Option<Option<(i32, i32)>> {
        match entry.get(name)? {
            Value::Null => Some(None),
            Value::Array(pair) => {
                let [one, other] = &pair[..] else { return None };
                let side = |side: &Value| i32::try_from(side.as_i64()?).ok();
                Some(Some((side(one)?, side(other)?)))
            }
            _ => None,
        }
    };
    // An older windowd wrote neither mark.
    let flag = |name: &str| entry.get(name).map_or(Some(false), Value::as_bool);
    let key = Key { app: text("app")?, name: text("name")? };
    let named = !key.app.is_empty() && (1..=NAME_MOST).contains(&key.name.len());
    let place = Place {
        screen: text("screen")?,
        screen_size: pair("screen_size")??,
        desk: usize::try_from(entry.get("desktop")?.as_u64()?).ok()?,
        at: pair("at")?,
        frame: pair("frame")?,
        fills: fills_named(entry.get("fills")?.as_str()?)?,
        minimized: entry.get("minimized")?.as_bool()?,
        // A windowd that kept no groups wrote none.
        group: match entry.get("group") {
            Some(group) => u32::try_from(group.as_u64()?).ok()?,
            None => 0,
        },
        // Nor one that had no tabs.
        tab: match entry.get("tab") {
            Some(Value::Null) | None => None,
            Some(tab) => Some(tab_of(tab)?),
        },
        above: flag("on_top")?,
        everywhere: flag("all_desktops")?,
    };
    let open = match entry.get("open") {
        Some(open) => open.as_bool()?,
        None => false,
    };
    let sized = |(width, height): (i32, i32)| width > 0 && height > 0;
    let whole = named && sized(place.screen_size) && place.frame.is_none_or(sized);
    whole.then_some((key, place, open))
}

/// The global, and each program's bound manager: a manager keeps
/// nothing. Its `get_session` makes the session object
/// ([`session_protocol`]).
#[derive(Debug)]
struct Manager;

/// Offers the session manager on `display`. The global stays for as
/// long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&MANAGER, MANAGER.version, Arc::new(Manager))
}

impl GlobalHandler<Shell> for Manager {
    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _manager: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Manager {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        if request.opcode == manager::GET_SESSION {
            return session_protocol::get_session(handle, shell, &request);
        }
        // The backend has held the arguments to the table: the other
        // request, `destroy`, has none.
        let [Argument::Object(toplevel), Argument::Str(Some(name))] = &request.args[..] else {
            return None;
        };
        debug_assert_eq!(request.opcode, manager::NAME_WINDOW);
        let name = name.to_str().ok().filter(|name| (1..=NAME_MOST).contains(&name.len()));
        let Some(name) = name else {
            let said = c"a window's name is 1 to 255 bytes of UTF-8 text".to_owned();
            handle.post_error(request.sender_id, manager::BAD_NAME, said);
            return None;
        };
        let display = DisplayHandle::from(handle.clone());
        let toplevel = XdgToplevel::from_id(&display, toplevel.clone()).ok()?;
        // A window that is gone has no name to give.
        let window = shell.window_of_toplevel(&toplevel)?;
        let named = window.user_data().get_or_insert(Named::default);
        // The name is one window's at a time: while another of the
        // application's has it, this one has none.
        *named.0.borrow_mut() = None;
        let key = Key { app: app_of(window.toplevel()?), name: name.to_owned() };
        if !shell.has_key(&key) {
            *named.0.borrow_mut() = Some(key.name);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _manager: ObjectId,
    ) {
    }
}

/// The files the person's windows' places ([`FILE`]) and the trial of
/// their screens ([`TRIAL`]) are kept in, if the environment says where
/// their home folder is.
pub fn personal() -> Option<[PathBuf; 2]> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some([FILE, TRIAL].map(|file| Path::new(&home).join(file)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Key {
        Key { app: "org.example.editor".to_owned(), name: name.to_owned() }
    }

    fn place(at: (i32, i32), fills: Fills) -> Place {
        Place {
            screen: "Virtual-1".to_owned(),
            screen_size: (1024, 768),
            desk: 1,
            at: Some(at),
            frame: Some((322, 232)),
            fills,
            minimized: false,
            group: 0,
            tab: None,
            above: false,
            everywhere: false,
        }
    }

    #[test]
    fn a_window_s_group_its_tab_and_the_columns_are_kept_and_an_older_file_has_none() {
        let mut desks = Desks::default();
        let columns = Splits::default().with_columns([16384, 49152]).unwrap();
        desks.splits.insert(("One".to_owned(), 0), columns);
        let third = Fills::Zone(Zone::Third(Column::Middle));
        let tab = Some(Saved { set: 2, place: 1, front: true });
        let grouped = Place { group: 3, tab, ..place((0, 0), third) };
        let kept = vec![(key("main"), grouped)];
        let table = Table { kept, desks, ..Table::default() };
        let read = table_of(&text_of(&table, |_| false)).unwrap();
        assert_eq!(read.kept, table.kept);
        assert_eq!(read.desks.splits, table.desks.splits);
        let older = r#"{"windows": [{"app": "a", "name": "n", "screen": "One",
            "screen_size": [800, 600], "desktop": 0, "at": null, "frame": null,
            "fills": "left", "minimized": false}],
            "splits": [{"screen": "One", "desktop": 0, "across": 20000, "left": 32768,
            "right": 32768}]}"#;
        let read = table_of(older).unwrap();
        assert_eq!((read.kept[0].1.group, read.kept[0].1.tab), (0, None));
        let splits = read.desks.splits[&("One".to_owned(), 0)];
        assert_eq!(splits.columns(), Splits::default().columns());
    }

    #[test]
    fn the_table_reads_back_from_the_text_it_is_written_as() {
        let upper = Fills::Zone(Zone::Quarter(Side::Right, Level::Upper));
        let never = Place {
            at: None,
            frame: None,
            minimized: true,
            above: true,
            everywhere: true,
            ..place((0, 0), Fills::All)
        };
        let kept = vec![
            (key("main"), place((40, -3), Fills::Nothing)),
            (key("side"), place((7, 9), upper)),
            (key("log"), never),
        ];
        let mut desks = Desks::default();
        desks.rows.insert("Virtual-1".to_owned(), Row::of(3, 1).unwrap());
        desks.rows.insert("Virtual-2".to_owned(), Row::default());
        let splits = Splits::of_shares([20000, 32768, 9000]).unwrap();
        desks.splits.insert(("Virtual-1".to_owned(), 2), splits);
        desks.splits.insert(("Virtual-3".to_owned(), 0), splits);
        let table = Table { kept, open: vec![key("side"), key("log")], desks };
        let text = text_of(&table, |key| table.open.contains(key));
        assert!(text.ends_with("}\n") && text.contains("\"fills\": \"right-upper\""), "{text}");
        assert_eq!(table_of(&text).as_ref(), Ok(&table));
        for (name, zone) in ZONES {
            assert_eq!(
                fills_named(fills_name(Fills::Zone(zone))),
                Some(Fills::Zone(zone)),
                "{name}"
            );
        }
        // A window that is full screen is kept as one that fills
        // nothing: where it was before is what is kept of it.
        assert_eq!(fills_name(Fills::Screen), "nothing");
    }

    /// A table of the windows `kept`, none of which is open.
    fn table(kept: &[(Key, Place)]) -> Table {
        Table { kept: kept.to_vec(), ..Table::default() }
    }

    #[test]
    fn an_entry_that_is_not_what_windowd_writes_is_left_out() {
        let good = text_of(&table(&[(key("main"), place((1, 2), Fills::Nothing))]), |_| true);
        let mut root: Value = serde_json::from_str(&good).unwrap();
        let entry = root["windows"][0].clone();
        let spoiled = |name: &str, value: Value| {
            let mut entry = entry.clone();
            entry[name] = value;
            entry
        };
        root["windows"] = json!([
            spoiled("name", json!("")),
            spoiled("app", json!("")),
            spoiled("fills", json!("middle")),
            spoiled("frame", json!([0, 10])),
            spoiled("at", json!([1])),
            spoiled("desktop", json!(-1)),
            spoiled("screen_size", Value::Null),
            spoiled("open", json!("yes")),
            json!("a window"),
            entry,
        ]);
        let read = table_of(&root.to_string()).unwrap();
        assert_eq!(read.kept, [(key("main"), place((1, 2), Fills::Nothing))]);
        assert_eq!(read.open, [key("main")]);
        assert!(table_of("[]").unwrap_err().contains("no list"));
        assert!(table_of("{").unwrap_err().starts_with("not JSON"));
    }

    #[test]
    fn a_file_of_a_windowd_that_kept_no_desktops_is_read_and_one_that_is_wrong_in_them_too() {
        // As Phase 20's first windowd wrote it: no mark of what is
        // open, no desktops.
        let mut root: Value = serde_json::from_str(&text_of(
            &table(&[(key("main"), place((1, 2), Fills::All))]),
            |_| false,
        ))
        .unwrap();
        let whole = root.as_object_mut().unwrap();
        whole.remove("screens");
        whole.remove("splits");
        whole["windows"][0].as_object_mut().unwrap().remove("open");
        let read = table_of(&root.to_string()).unwrap();
        assert_eq!(read, table(&[(key("main"), place((1, 2), Fills::All))]));

        // What is no row or no split is left out, and so are the
        // splits of a desktop its screen has not.
        root["screens"] = json!([
            { "name": "Virtual-1", "desktops": 2, "shown": 1 },
            { "name": "Virtual-2", "desktops": 2, "shown": 2 },
            { "name": "Virtual-3", "desktops": 17, "shown": 0 },
            { "name": "", "desktops": 1, "shown": 0 },
            { "name": "Virtual-4", "desktops": -1, "shown": 0 },
            { "name": "Virtual-5", "desktops": [4, 1], "shown": 1 },
            { "name": "Virtual-6", "desktops": [4, 4], "shown": 1 },
            { "name": "Virtual-7", "desktops": [4, -1], "shown": 1 },
            "a screen",
        ]);
        let split = |screen: &str, desktop: i64, across: i64| {
            json!({
                "screen": screen, "desktop": desktop, "across": across, "left": 32768,
                "right": 32768,
            })
        };
        root["splits"] = json!([
            split("Virtual-1", 1, 20000),
            split("Virtual-1", 2, 20000),
            split("Virtual-1", -1, 20000),
            split("Virtual-1", 0, 100),
            split("Virtual-1", 0, 65536),
            split("Virtual-9", 0, 30000),
            split("Virtual-9", 1, 30000),
            split("", 0, 30000),
            json!({ "screen": "Virtual-1", "desktop": 0, "across": 30000 }),
        ]);
        let desks = table_of(&root.to_string()).unwrap().desks;
        let rows: Vec<_> = desks.rows.iter().map(|(name, row)| (name.as_str(), *row)).collect();
        let numbered = Row::numbered(&[4, 1], 1).unwrap();
        assert_eq!(rows, [("Virtual-1", Row::of(2, 1).unwrap()), ("Virtual-5", numbered)]);
        let splits: Vec<_> =
            desks.splits.keys().map(|(name, desk)| (name.as_str(), *desk)).collect();
        // A screen with no row has the one desktop.
        assert_eq!(splits, [("Virtual-1", 1), ("Virtual-9", 0)]);
        root["screens"] = json!("none");
        assert_eq!(table_of(&root.to_string()).unwrap().desks.rows.len(), 0);
    }

    #[test]
    fn a_place_that_changed_is_due_a_second_after_it_is_first_asked_about() {
        let mut places =
            Places { file: Some(PathBuf::from("/nowhere/kept.json")), ..Places::default() };
        assert_eq!(places.due(5), None);
        let none = Desks::default();
        let at = |name: &str, at: (i32, i32)| vec![(key(name), Some(place(at, Fills::Nothing)))];
        places.note(at("main", (1, 2)), &none);
        assert_eq!(places.due(100), Some(100 + QUIET_NS));
        assert_eq!(places.due(900), Some(100 + QUIET_NS));
        // The same place again is no change; another is, and the wait
        // starts anew.
        places.note(at("main", (1, 2)), &none);
        assert_eq!(places.due(950), Some(100 + QUIET_NS));
        places.note(at("main", (3, 2)), &none);
        assert_eq!(places.due(2000), Some(2000 + QUIET_NS));
        assert_eq!(places.of(&key("main")), Some(&place((3, 2), Fills::Nothing)));
        // A table with no file is never due.
        let mut nowhere = Places::default();
        nowhere.note(at("main", (1, 2)), &none);
        assert_eq!(nowhere.due(5), None);
    }

    #[test]
    fn a_window_that_opens_or_closes_and_a_desktop_that_changes_are_changes_to_write() {
        let mut places =
            Places { file: Some(PathBuf::from("/nowhere/kept.json")), ..Places::default() };
        let mut desks = Desks::default();
        let main = || (key("main"), Some(place((1, 2), Fills::Nothing)));
        places.note(vec![main()], &desks);
        places.changed = false;
        // A window with no place now is open all the same, and where
        // it was before stays.
        places.note(vec![(key("main"), None), (key("full"), None)], &desks);
        assert!(core::mem::take(&mut places.changed));
        assert_eq!(places.table.open, [key("main"), key("full")]);
        assert_eq!(places.of(&key("main")), Some(&place((1, 2), Fills::Nothing)));
        assert_eq!(places.of(&key("full")), None);
        places.note(vec![(key("full"), None), (key("main"), None)], &desks);
        assert!(!places.changed);
        // One closes: its place stays, and it is open no more.
        places.note(vec![main()], &desks);
        assert!(core::mem::take(&mut places.changed));
        assert_eq!(places.table.open, [key("main")]);
        // A desktop is made.
        desks.rows.insert("Virtual-1".to_owned(), Row::of(2, 1).unwrap());
        places.note(vec![main()], &desks);
        assert!(core::mem::take(&mut places.changed));
        assert_eq!(*places.desks(), desks);
        places.note(vec![main()], &desks);
        assert!(!places.changed);
    }

    #[test]
    fn the_places_that_changed_longest_ago_are_let_go_of_first() {
        let mut places = Places::default();
        let none = Desks::default();
        let at = |name: &str, at: (i32, i32)| vec![(key(name), Some(place(at, Fills::Nothing)))];
        for number in 0..KEPT_MOST + 2 {
            places.note(at(&format!("w{number}"), (1, 2)), &none);
        }
        // The first is noted again before the table is full.
        assert_eq!(places.table.kept.len(), KEPT_MOST);
        assert_eq!(places.of(&key("w0")), None);
        assert_eq!(places.of(&key("w1")), None);
        assert!(places.of(&key("w2")).is_some());
        places.note(at("w2", (9, 9)), &none);
        places.note(at("new", (1, 2)), &none);
        assert!(places.of(&key("w2")).is_some());
        assert_eq!(places.of(&key("w3")), None);
    }

    #[test]
    fn the_file_is_written_whole_and_read_again() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = std::env::temp_dir().join(format!("windowd-places-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("home/.config/kept.json");
        let (mut places, wrong) = Places::read(file.clone(), None, true);
        assert_eq!((places.table.kept.len(), wrong), (0, None));
        let none = Desks::default();
        places.note(vec![(key("main"), Some(place((40, 60), Fills::All)))], &none);
        places.write().unwrap();
        assert_eq!(places.due(7), None);
        let (again, wrong) = Places::read(file.clone(), None, true);
        assert_eq!(wrong, None);
        assert_eq!(again.of(&key("main")), Some(&place((40, 60), Fills::All)));
        let beside: Vec<_> = fs::read_dir(file.parent().unwrap()).unwrap().collect();
        assert_eq!(beside.len(), 1, "{beside:?}");
        // It is the person's alone to read.
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // A file that is no table is said to be, and written over.
        fs::write(&file, "windows").unwrap();
        let (mut spoiled, wrong) = Places::read(file.clone(), None, true);
        assert!(wrong.unwrap().contains("kept.json: not JSON"));
        spoiled.note(vec![(key("side"), Some(place((1, 1), Fills::Nothing)))], &none);
        spoiled.write().unwrap();
        assert!(Places::read(file, None, true).0.of(&key("side")).is_some());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_window_server_started_again_awaits_what_was_open_and_a_first_one_forgets_it() {
        let folder = std::env::temp_dir().join(format!("windowd-awaited-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("kept.json");
        let mut desks = Desks::default();
        desks.rows.insert("Virtual-1".to_owned(), Row::of(3, 2).unwrap());
        let at = |name: &str| (key(name), Some(place((1, 2), Fills::Nothing)));
        let (mut first, _) = Places::read(file.clone(), None, true);
        first.note(vec![at("main"), at("side"), at("log")], &desks);
        first.note(vec![at("main"), at("side")], &desks);
        first.write().unwrap();

        // Started again at 1000: the two that were open are awaited,
        // and the desktops are as they were.
        let (mut again, wrong) = Places::read(file.clone(), Some(1000), true);
        assert_eq!(wrong, None);
        assert_eq!(*again.desks(), desks);
        assert!(again.awaits(&key("main")) && again.awaits(&key("side")));
        assert!(!again.awaits(&key("log")) && !again.awaits(&key("other")));
        assert_eq!(again.awaited_until(), Some(1000 + AWAITED_NS));
        // Nothing changed that the file has not.
        assert_eq!(again.due(1000), None);
        // One shows, and is awaited no more. The other is open still
        // to a window server that takes this one's place.
        again.note(vec![at("main")], &desks);
        assert!(!again.awaits(&key("main")) && again.awaits(&key("side")));
        again.write().unwrap();
        let (third, _) = Places::read(file.clone(), Some(5000), true);
        assert!(third.awaits(&key("main")) && third.awaits(&key("side")));
        // The time passes: the other is let go, which the file is
        // written for.
        again.tick(1000 + AWAITED_NS - 1);
        assert!(again.awaits(&key("side")));
        again.tick(1000 + AWAITED_NS);
        assert!(!again.awaits(&key("side")));
        assert_eq!(again.awaited_until(), None);
        assert!(again.due(7).is_some());
        again.write().unwrap();
        let (fourth, _) = Places::read(file.clone(), Some(9000), true);
        assert!(fourth.awaits(&key("main")) && !fourth.awaits(&key("side")));

        // A desktop's first window server awaits nothing, and writes the file
        // so. It has the desktops as they were.
        let (mut first, _) = Places::read(file.clone(), None, true);
        assert!(!first.awaits(&key("main")));
        assert_eq!((first.awaited_until(), first.desks()), (None, &desks));
        assert!(first.desks_stayed() && !again.desks_stayed());
        assert!(first.of(&key("main")).is_some());
        assert!(first.due(7).is_some());
        first.write().unwrap();
        let (after, _) = Places::read(file, Some(1000), true);
        assert_eq!((after.awaited_until(), after.desks()), (None, &desks));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn desktops_that_do_not_stay_are_in_no_file_and_every_window_is_on_the_first() {
        let folder = std::env::temp_dir().join(format!("windowd-one-desk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("kept.json");
        let mut desks = Desks::default();
        desks.rows.insert("Virtual-1".to_owned(), Row::of(3, 2).unwrap());
        desks.splits.insert(("Virtual-1".to_owned(), 1), Splits::of_shares([20000; 3]).unwrap());
        let main = || vec![(key("main"), Some(place((1, 2), Fills::Nothing)))];
        let (mut places, _) = Places::read(file.clone(), None, true);
        places.note(main(), &desks);
        places.write().unwrap();
        // The person lets go of them while the desktop runs: they are out of
        // the file with the next writing, and the desktop still has them.
        assert_eq!(places.due(7), None);
        places.keep_desks(false);
        assert!(places.due(7).is_some());
        places.write().unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let read = table_of(&text).unwrap();
        assert_eq!((read.desks, read.kept[0].1.desk), (Desks::default(), 0));
        assert_eq!((places.desks(), places.of(&key("main")).unwrap().desk), (&desks, 1));
        // Kept again, they are there again.
        places.keep_desks(true);
        places.write().unwrap();
        for again_at in [None, Some(5)] {
            let (stayed, _) = Places::read(file.clone(), again_at, true);
            assert_eq!((stayed.desks(), stayed.of(&key("main")).unwrap().desk), (&desks, 1));
            // A file that still has them is written without.
            let (gone, _) = Places::read(file.clone(), again_at, false);
            assert!(!gone.desks_stayed() && gone.due(7).is_some());
            assert_eq!(gone.desks(), &Desks::default());
            assert_eq!(gone.of(&key("main")).unwrap().desk, 0);
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
