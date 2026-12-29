// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's settings, desktop.json(5): the system's file with the
//! person's over it, watched, and changed as the person one key at a time.
//!
//! The program waits on [`Preferences::waited_on`] and until
//! [`Preferences::due`], and asks [`Preferences::changed`] at either. A key
//! that the system's file fixes is not changed.
//!
//! What the person changes shows at once. It is written by a [`Write`],
//! which waits for the disk and so is not for the thread that draws:
//! [`Preferences::next_write`] gives one after another, and
//! [`Preferences::wrote`] takes what became of each. What a file has wrong
//! is returned as words for the system log, which `log` shows.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};

use dukui::{Text, t};
use serde_json::{Value, json};
use settings_file::desktop::{
    Desktop, Edge, ICONS_MOST, PINS_MOST, Picture, SYSTEM_PLACES, Whose, desktops_over, items_over,
    names_a_launcher, place_now, screens_over,
};
use settings_file::{Change, Watched, change, read, with};

use crate::desktop_icons::edit::Change as IconChange;
use crate::log;
use crate::menus::MenuName;
use crate::startup::APPS_MOST;

/// Which list of pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pins {
    /// `taskbar.pinned`.
    Taskbar,
    /// `super_menu.pinned`.
    SuperMenu,
}

impl Pins {
    fn key(self) -> (&'static str, &'static str) {
        match self {
            Pins::Taskbar => ("taskbar", "pinned"),
            Pins::SuperMenu => ("super_menu", "pinned"),
        }
    }

    /// The list in `desktop`.
    #[must_use]
    pub fn of(self, desktop: &Desktop) -> &[String] {
        match self {
            Pins::Taskbar => &desktop.taskbar.pinned,
            Pins::SuperMenu => &desktop.super_menu.pinned,
        }
    }
}

/// A setting of the taskbar that the taskbar itself changes, with what it is
/// to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    /// `taskbar.edge`.
    Edge(Edge),
    /// `taskbar.size`.
    Size(u32),
    /// `taskbar.locked`.
    Locked(bool),
    /// `taskbar.hide`.
    Hide(bool),
    /// `taskbar.date`.
    Date(bool),
    /// `taskbar.seconds`.
    Seconds(bool),
    /// `taskbar.look_through`.
    LookThrough(bool),
}

impl Bar {
    /// Its key within `taskbar`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Bar::Edge(_) => "edge",
            Bar::Size(_) => "size",
            Bar::Locked(_) => "locked",
            Bar::Hide(_) => "hide",
            Bar::Date(_) => "date",
            Bar::Seconds(_) => "seconds",
            Bar::LookThrough(_) => "look_through",
        }
    }

    /// As the file has it.
    fn value(self) -> Value {
        match self {
            Bar::Edge(edge) => {
                Edge::WORDS.iter().find(|(_, of)| *of == edge).map(|(word, _)| *word).into()
            }
            Bar::Size(size) => size.into(),
            Bar::Locked(on)
            | Bar::Hide(on)
            | Bar::Date(on)
            | Bar::Seconds(on)
            | Bar::LookThrough(on) => on.into(),
        }
    }
}

/// `all` with `moved` at the place of `onto`, or as it is where one of the
/// two is not in it.
fn reordered(mut all: Vec<String>, moved: &str, onto: &str) -> Vec<String> {
    let at = |all: &[String], place: &str| all.iter().position(|its| its == place);
    if let (Some(from), Some(to)) = (at(&all, moved), at(&all, onto)) {
        let place = all.remove(from);
        all.insert(to, place);
    }
    all
}

/// A part of the Super menu that can be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// `super_menu.show_pinned`.
    Pinned,
    /// `super_menu.show_recent`.
    Recent,
    /// `super_menu.show_all`.
    All,
}

impl Part {
    /// Its key within `super_menu`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Part::Pinned => "show_pinned",
            Part::Recent => "show_recent",
            Part::All => "show_all",
        }
    }
}

/// The person's settings of the window server (windowd.json(5)), below
/// their home folder. It watches the file.
const WINDOWS: &str = ".config/windowd.json";

/// The seconds that the person, or else the system, has windowd(1) show a
/// banner for, as `files` say, the system's first.
#[must_use]
pub fn banner_seconds(files: &[PathBuf]) -> Option<u32> {
    let set = |file: &PathBuf| {
        let text = read(file).ok().flatten()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let seconds = value.get("notifications")?.get("timeout_seconds")?.as_u64()?;
        u32::try_from(seconds).ok().filter(|seconds| (1..=60).contains(seconds))
    };
    files.iter().rev().find_map(set)
}

/// Has the window server at the home folder `home` draw in the `dark`
/// scheme, or in the light one. It waits for a moment if another program
/// is writing the file. Gives what it changed, or none if the file has it so.
///
/// # Errors
///
/// Why the file was not written, in words for the person.
pub fn set_dark(home: &Path, dark: bool) -> Result<Option<Change>, String> {
    let theme = if dark { "dark" } else { "light" };
    change(&home.join(WINDOWS), |before| with(before, &["look"], "theme", &theme.into()).map(Some))
}

/// What a key is to be, of the settings the files have and of what the
/// person's file has at the key, which a list keeps what it does not know
/// from.
type Made = Box<dyn Fn(&Desktop, Option<&Value>) -> Value + Send>;

/// A change of the person's file that is to be written.
pub struct Write {
    system: PathBuf,
    person: PathBuf,
    within: &'static str,
    key: String,
    value: Made,
}

impl fmt::Debug for Write {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Write({}.{})", self.within, self.key)
    }
}

impl Write {
    /// Writes it as it is to be of the settings that the files have by now,
    /// under the lock of the person's. It waits for the disk, and for a
    /// moment if another program is writing the file.
    ///
    /// # Errors
    ///
    /// Why the file was not written, in words for the person. The names of
    /// the desktops, and which has which picture, are written without the
    /// person asking, so their failure is logged and is no error.
    pub fn write(self) -> Result<Option<Change>, String> {
        let unasked =
            matches!((self.within, &*self.key), ("desktops", _) | ("wallpaper", "screens"));
        self.put().or_else(|why| {
            if !unasked {
                return Err(why);
            }
            log::say(&format!("what is the desktops' own is not kept: {why}"));
            Ok(None)
        })
    }

    fn put(self) -> Result<Option<Change>, String> {
        let mut under = Desktop::default();
        if let Some(text) =
            read(&self.system).map_err(|e| format!("{}: {e}", self.system.display()))?
        {
            // What is wrong in it is said when it is read for the desktop.
            let _ = under.lay("the system's", &text, Whose::System);
        }
        change(&self.person, |before| {
            if let Some(text) = before {
                let _ = under.lay("the person's", text, Whose::Person);
            }
            let file = before.and_then(|text| serde_json::from_str::<Value>(text).ok());
            let old = file.as_ref().and_then(|file| file.get(self.within)?.get(&self.key));
            with(before, &[self.within], &self.key, &(self.value)(&under, old)).map(Some)
        })
    }
}

/// The settings as they are, and the files they come from.
#[derive(Debug)]
pub struct Preferences {
    system: PathBuf,
    person: PathBuf,
    desktop: Desktop,
    /// Whether one of the two files was changed by another since this was
    /// last asked.
    edited: bool,
    watched: Watched,
    /// What was wrong in the files when they were read last.
    wrong: Vec<String>,
    /// What is to be written, and whether a [`Write`] is under way.
    waiting: VecDeque<Write>,
    writing: bool,
    /// The folder that is watched beside the files, and whether it was found
    /// to have others since that was last asked.
    folder: Option<PathBuf>,
    own_changed: bool,
}

impl Preferences {
    /// Reads and watches `system`, which is
    /// [`SYSTEM`](settings_file::desktop::SYSTEM) but in tests, and `person`,
    /// [`PERSONAL`](settings_file::desktop::PERSONAL) below the home folder.
    /// The words say what is wrong in them. The files `beside` are watched
    /// with them, for the caller to read when a look is due.
    #[must_use]
    pub fn new(system: PathBuf, person: PathBuf, beside: &[&Path]) -> (Preferences, Vec<String>) {
        // Watched first, so that a change between the two is heard.
        let own = [system.as_path(), person.as_path()];
        let watched = Watched::new(own.into_iter().chain(beside.iter().copied()), []);
        let (desktop, wrong) = Desktop::read(&system, Some(&person));
        let preferences = Preferences {
            system,
            person,
            edited: false,
            desktop,
            watched,
            wrong: wrong.clone(),
            waiting: VecDeque::new(),
            writing: false,
            folder: None,
            own_changed: false,
        };
        (preferences, wrong)
    }

    /// Watches the files in `folder` as well, for the caller to read when a
    /// look is due, as those beside the settings.
    pub fn watch_folder(&mut self, folder: &Path) {
        self.watched.watch_folder(folder);
        self.folder = Some(folder.to_owned());
    }

    /// Whether a look found other files in the folder that is watched, since
    /// this was last asked.
    pub fn own_changed(&mut self) -> bool {
        std::mem::take(&mut self.own_changed)
    }

    /// The settings.
    #[must_use]
    pub fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// Whether another changed one of the two files since this was asked.
    pub fn take_edited(&mut self) -> bool {
        std::mem::take(&mut self.edited)
    }

    /// The descriptor to wait on, as [`Watched::waited_on`].
    #[must_use]
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.watched.waited_on()
    }

    /// When to look, as [`Watched::due`].
    #[must_use]
    pub fn due(&self) -> Option<u64> {
        self.watched.due()
    }

    /// Why the files are not watched, as [`Watched::trouble`].
    pub fn trouble(&mut self) -> Option<String> {
        self.watched.trouble()
    }

    /// Reads the files again if they changed, at `now_ns` of a clock that
    /// only goes on. Says whether the settings are other than before, and
    /// what else is wrong in the files. While something of the person's is
    /// still to be written they are read after it.
    pub fn changed(&mut self, now_ns: u64) -> (bool, Vec<String>) {
        let changed = self.watched.changed(now_ns);
        self.own_changed |= changed.iter().any(|path| Some(path) == self.folder.as_ref());
        self.edited |= changed.iter().any(|path| *path == self.system || *path == self.person);
        if changed.is_empty() || self.writes() {
            return (false, Vec::new());
        }
        self.again()
    }

    fn again(&mut self) -> (bool, Vec<String>) {
        let (desktop, wrong) = Desktop::read(&self.system, Some(&self.person));
        let other = desktop != self.desktop;
        self.desktop = desktop;
        let told = wrong == self.wrong;
        self.wrong.clone_from(&wrong);
        (other, if told { Vec::new() } else { wrong })
    }

    /// Whether something is still to be written.
    fn writes(&self) -> bool {
        self.writing || !self.waiting.is_empty()
    }

    /// What is to be written next, once what went before it is.
    pub fn next_write(&mut self) -> Option<Write> {
        let next = if self.writing { None } else { self.waiting.pop_front() };
        self.writing |= next.is_some();
        next
    }

    /// The last [`Write`] ended, with `change` if it was done. After the
    /// last one the settings are as the files have them, so that what could
    /// not be written shows no longer. Says, as [`Preferences::changed`]
    /// does, whether they are other than before and what else is wrong in
    /// them.
    pub fn wrote(&mut self, change: Option<&Change>) -> (bool, Vec<String>) {
        self.writing = false;
        if let Some(change) = change {
            // It is no news.
            self.watched.wrote(&self.person, change);
        }
        if self.writes() { (false, Vec::new()) } else { self.again() }
    }

    /// Has the key `within`.`key` be as `value` makes it of the settings,
    /// here at once and in the person's file by a [`Write`].
    fn set(
        &mut self,
        within: &'static str,
        key: &str,
        value: impl Fn(&Desktop, Option<&Value>) -> Value + Send + 'static,
    ) -> Result<(), Text> {
        let name = format!("{within}.{key}");
        if self.desktop.is_fixed(&name) || self.desktop.is_fixed(within) {
            return Err(t!("setting-fixed", name = name, file = self.system.display().to_string()));
        }
        let key = key.to_owned();
        // The names of the desktops show from the session's own list, and
        // these settings keep what the files have, to tell when another
        // writes them.
        if within != "desktops" {
            let shown =
                json!({ within: { (key.as_str()): value(&self.desktop, None) } }).to_string();
            let _ = self.desktop.lay("what was changed", &shown, Whose::Person);
        }
        self.write_later(within, &key, value);
        Ok(())
    }

    /// Has the key `within`.`key` be as `value` makes it in the person's
    /// file, by a [`Write`].
    fn write_later(
        &mut self,
        within: &'static str,
        key: &str,
        value: impl Fn(&Desktop, Option<&Value>) -> Value + Send + 'static,
    ) {
        let (system, person, key) = (self.system.clone(), self.person.clone(), key.to_owned());
        self.waiting.push_back(Write { system, person, within, key, value: Box::new(value) });
    }

    /// Has the desktops of the screen called `screen` be called `names`, in
    /// the order of its row. A list that the system fixes stays as it is, in
    /// silence: the person did not ask for the writing of it.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn keep_desktops(&mut self, screen: &str, names: &[String]) -> Result<(), Text> {
        if self.desktop.is_fixed("desktops") {
            return Ok(());
        }
        let names = names.to_vec();
        self.set("desktops", screen, move |_, old| desktops_over(old, &names))
    }

    /// Has the pictures of the desktops' own go with the desktops of the
    /// screen called `screen`, which went as `goes` says ([`place_now`]). As
    /// for their names, a list that the system fixes stays.
    pub fn move_pictures(&mut self, screen: &str, goes: Vec<Option<u32>>) {
        let fixed =
            self.desktop.is_fixed("wallpaper.screens") || self.desktop.is_fixed("wallpaper");
        let Some(own) = self.desktop.wallpaper.screens.get_mut(screen) else { return };
        let went = |(number, picture): (&u32, &Picture)| {
            Some((place_now(&goes, number - 1)? + 1, picture.clone()))
        };
        let desktops: BTreeMap<u32, Picture> = own.desktops.iter().filter_map(went).collect();
        if fixed || desktops == own.desktops {
            return;
        }
        own.desktops = desktops;
        let name = screen.to_owned();
        let value = move |_: &Desktop, old: Option<&Value>| screens_over(old, &name, &goes);
        self.write_later("wallpaper", "screens", value);
    }

    /// Has the list of pins `pins` be as `edit` leaves it.
    fn pins(
        &mut self,
        pins: Pins,
        edit: impl Fn(&mut Vec<String>) + Send + 'static,
    ) -> Result<(), Text> {
        let (within, key) = pins.key();
        self.set(within, key, move |desktop, _| {
            let mut list = pins.of(desktop).to_vec();
            edit(&mut list);
            Value::from(list)
        })
    }

    /// Takes the place `place` out of the Super menu.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn remove_place(&mut self, place: String) -> Result<(), Text> {
        self.set("super_menu", "places", move |desktop, _| {
            let mut places = desktop.super_menu.places.clone();
            let built = SYSTEM_PLACES.iter().any(|(its, built)| *its == place && *built);
            places.show(&place, built, false);
            places.value()
        })
    }

    /// Has the place `moved` of the Super menu stand where `onto` does:
    /// after it when it comes from above, and before it from below.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn move_place(&mut self, moved: String, onto: String) -> Result<(), Text> {
        self.set("super_menu", "places", move |desktop, _| {
            let mut places = desktop.super_menu.places.clone();
            let all = places.all(&SYSTEM_PLACES).into_iter().map(|(its, _)| its);
            places.order = reordered(all.collect(), &moved, &onto);
            places.value()
        })
    }

    /// Takes `line` out of the menu `menu`, or with `hidden` unset puts it
    /// back.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn hide_line(&mut self, menu: MenuName, line: String, hidden: bool) -> Result<(), Text> {
        self.set("menus", "hidden", move |desktop, _| {
            let mut menus = desktop.hidden_lines.clone();
            let lines = menus.entry(menu.word().to_owned()).or_default();
            lines.retain(|its| *its != line);
            if hidden {
                lines.push(line.clone());
            }
            menus.retain(|_, lines| !lines.is_empty());
            json!(menus)
        })
    }

    /// Has every line of the menu `menu` show again.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn put_back(&mut self, menu: MenuName) -> Result<(), Text> {
        self.set("menus", "hidden", move |desktop, _| {
            let mut menus = desktop.hidden_lines.clone();
            menus.remove(menu.word());
            json!(menus)
        })
    }

    /// Pins the launcher `id` at the end of `pins`. One that is pinned has
    /// nothing written.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn pin(&mut self, pins: Pins, id: &str) -> Result<(), Text> {
        let there = pins.of(&self.desktop);
        if there.iter().any(|pin| pin == id) {
            return Ok(());
        }
        if !names_a_launcher(id) {
            return Err(t!("no-pin"));
        }
        if there.len() >= PINS_MOST {
            return Err(t!("pins-full", most = PINS_MOST));
        }
        let id = id.to_owned();
        self.pins(pins, move |list| {
            if !list.contains(&id) {
                list.push(id.clone());
            }
        })
    }

    /// Has `list` be the pins, as a drag leaves them.
    ///
    /// # Errors
    ///
    /// As [`Preferences::pin`].
    pub fn set_pins(&mut self, pins: Pins, list: Vec<String>) -> Result<(), Text> {
        if list.len() > PINS_MOST {
            return Err(t!("pins-full", most = PINS_MOST));
        }
        self.pins(pins, move |old| old.clone_from(&list))
    }

    /// Takes the launchers `ids` out of `pins`. A list that has none of
    /// them is not written.
    ///
    /// # Errors
    ///
    /// As [`Preferences::pin`].
    pub fn unpin(&mut self, pins: Pins, ids: &[String]) -> Result<(), Text> {
        if !pins.of(&self.desktop).iter().any(|pin| ids.contains(pin)) {
            return Ok(());
        }
        let ids = ids.to_vec();
        self.pins(pins, move |list| list.retain(|pin| !ids.contains(pin)))
    }

    /// Turns the history of what was copied on.
    ///
    /// # Errors
    ///
    /// As [`Preferences::pin`].
    pub fn keep_copies(&mut self) -> Result<(), Text> {
        self.set("clipboard", "history", |_, _| Value::from(true))
    }

    /// Has the launcher `id` start at a sign-in, or no longer.
    ///
    /// # Errors
    ///
    /// As [`Preferences::pin`], and when as many start as are started.
    pub fn start_at_sign_in(&mut self, id: &str, on: bool) -> Result<(), Text> {
        let session = &self.desktop.session;
        if on && !names_a_launcher(id) {
            return Err(t!("no-pin"));
        }
        let there = session.startup.iter().any(|app| app == id);
        if on && !there && session.startup.len() >= APPS_MOST {
            return Err(t!("startup-full", most = APPS_MOST));
        }
        let turned_off = session.startup_off.iter().any(|app| app == id);
        let its = id.to_owned();
        if on != there {
            self.set("session", "startup", move |desktop, _| {
                let mut list = desktop.session.startup.clone();
                list.retain(|app| *app != its);
                if on {
                    list.push(its.clone());
                }
                Value::from(list)
            })?;
        }
        if turned_off {
            let its = id.to_owned();
            self.set("session", "startup_off", move |desktop, _| {
                let mut list = desktop.session.startup_off.clone();
                list.retain(|app| *app != its);
                Value::from(list)
            })?;
        }
        Ok(())
    }

    /// Has the apps that are open at a sign-out open again, or not.
    ///
    /// # Errors
    ///
    /// As [`Preferences::pin`].
    pub fn set_open_again(&mut self, on: bool) -> Result<(), Text> {
        self.set("session", "open_again", move |_, _| Value::from(on))
    }

    /// Shows or hides a part of the Super menu.
    ///
    /// # Errors
    ///
    /// As [`Preferences::pin`].
    pub fn show(&mut self, part: Part, shown: bool) -> Result<(), Text> {
        self.set("super_menu", part.key(), move |_, _| Value::from(shown))
    }

    /// Sets the key `icons`.`key`, which is not the list of the icons.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn set_icons(&mut self, key: &'static str, value: Value) -> Result<(), Text> {
        self.set("icons", key, move |_, _| value.clone())
    }

    /// Has the icons be as `change` leaves them. A change of nothing is not
    /// written.
    ///
    /// # Errors
    ///
    /// Why it cannot be, in words for the person.
    pub fn change_icons(&mut self, change: IconChange) -> Result<(), Text> {
        let there = &self.desktop.icons.items;
        let mut after = there.clone();
        change.apply(&mut after);
        if let IconChange::Add { launcher, .. } = &change
            && !there.iter().any(|item| item.launcher == *launcher)
        {
            if !names_a_launcher(launcher) {
                return Err(t!("no-pin"));
            }
            if there.len() >= ICONS_MOST {
                return Err(t!("icons-full", most = ICONS_MOST));
            }
        }
        if after == *there {
            return Ok(());
        }
        self.set("icons", "items", move |desktop, old| {
            let mut items = desktop.icons.items.clone();
            change.apply(&mut items);
            items_over(old, &desktop.icons.items, &items)
        })
    }

    /// Has the taskbar be as `bar` says.
    ///
    /// # Errors
    ///
    /// As [`Preferences::pin`].
    pub fn set_bar(&mut self, bar: Bar) -> Result<(), Text> {
        self.set("taskbar", bar.key(), move |_, _| bar.value())
    }

    /// The person's file.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.person
    }
}

impl Drop for Preferences {
    fn drop(&mut self) {
        for write in self.waiting.drain(..) {
            // Nothing is left to tell of a failure at the end.
            let _ = write.write();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;
    use crate::text::english;

    #[test]
    fn a_place_dropped_on_another_takes_its_place_from_above_or_below() {
        let all = || ["a", "b", "c"].map(str::to_owned).to_vec();
        assert_eq!(reordered(all(), "a", "c"), ["b", "c", "a"]);
        assert_eq!(reordered(all(), "c", "a"), ["c", "a", "b"]);
        assert_eq!(reordered(all(), "b", "b"), all());
        assert_eq!(reordered(all(), "gone", "a"), all());
    }

    fn files(name: &str, system: &str, person: &str) -> (Preferences, Vec<String>) {
        let folder = crate::scratch::folder(name);
        let (s, p) = (folder.join("system.json"), folder.join("home/desktop.json"));
        fs::write(&s, system).unwrap();
        if !person.is_empty() {
            fs::create_dir_all(folder.join("home")).unwrap();
            fs::write(&p, person).unwrap();
        }
        Preferences::new(s, p, &[])
    }

    /// Has all that was changed written, as the desk does.
    fn write(set: &mut Preferences) {
        let shown = set.desktop().clone();
        while let Some(write) = set.next_write() {
            assert!(set.next_write().is_none(), "one after another");
            let change = write.write().unwrap();
            set.wrote(change.as_ref());
            let mut now = set.desktop().clone();
            // The names of the desktops show from the session's own list.
            now.desktops.clone_from(&shown.desktops);
            assert_eq!(now, shown, "it showed so before it was written");
        }
    }

    #[test]
    fn a_screen_s_desktops_are_written_by_their_places_and_not_over_a_fixed_key() {
        let (mut set, _) = files("desktops", "{}", r#"{"desktops": {"DP-2": [{"name": "Play"}]}}"#);
        set.keep_desktops("DP-1", &["Work".into(), String::new(), "Music".into()]).unwrap();
        assert!(!set.desktop().desktops.contains_key("DP-1"), "the settings are the files'");
        write(&mut set);
        assert_eq!(set.desktop().desktops["DP-1"], ["Work", "", "Music"]);
        let text = fs::read_to_string(set.file()).unwrap();
        let file: serde_json::Value = serde_json::from_str(&text).unwrap();
        let row = serde_json::json!([{"name": "Work"}, {}, {"name": "Music"}]);
        assert_eq!(file["desktops"]["DP-1"], row);
        assert_eq!(set.desktop().desktops["DP-2"], ["Play"]);
        let (mut set, _) = files("fixed-desktops", r#"{"fixed": ["desktops"]}"#, "");
        set.keep_desktops("DP-1", &["Work".into()]).unwrap();
        assert!(set.next_write().is_none());
    }

    #[test]
    fn a_change_of_the_icons_or_names_keeps_what_the_desktop_does_not_understand() {
        let text = r#"{"icons": {"items": [{"launcher": "a", "color": "red"}, {"note": 1}]},
            "desktops": {"DP-1": [{"name": "Play", "color": "blue"}]}}"#;
        let (mut set, _) = files("unknown", "{}", text);
        set.change_icons(IconChange::Rename("a".into(), Some("Mine".into()))).unwrap();
        set.keep_desktops("DP-1", &["Work".into()]).unwrap();
        while let Some(write) = set.next_write() {
            let change = write.write().unwrap();
            set.wrote(change.as_ref());
        }
        let file: Value = serde_json::from_str(&fs::read_to_string(set.file()).unwrap()).unwrap();
        let items = json!([{"launcher": "a", "color": "red", "name": "Mine"}, {"note": 1}]);
        assert_eq!(file["icons"]["items"], items);
        assert_eq!(file["desktops"]["DP-1"], json!([{"name": "Work", "color": "blue"}]));
    }

    #[test]
    fn names_of_desktops_that_cannot_be_written_are_no_error_for_the_person() {
        for (name, text) in [("comma", r#"{"a": 1,}"#), ("list", r#"{"desktops": []}"#)] {
            let (mut set, _) = files(name, "{}", text);
            set.keep_desktops("DP-1", &["Work".into()]).unwrap();
            let write = set.next_write().unwrap();
            assert!(write.write().unwrap().is_none(), "{name}");
            set.wrote(None);
            set.pin(Pins::Taskbar, "a/x").unwrap();
            let pin = set.next_write().unwrap().write();
            assert_eq!(pin.is_err(), name == "comma", "what the person asked for is said");
            assert_eq!(fs::read_to_string(set.file()).unwrap() == text, name == "comma");
        }
    }

    #[test]
    fn what_another_wrote_during_a_write_of_the_desks_is_said_to_be_other() {
        let (mut set, _) = files("meanwhile", "{}", "{}");
        set.pin(Pins::Taskbar, "a/x").unwrap();
        let change = set.next_write().unwrap().write().unwrap();
        let text = fs::read_to_string(set.file()).unwrap();
        fs::write(set.file(), text.replacen('{', r#"{"icons": {"show": false}, "#, 1)).unwrap();
        assert!(set.wrote(change.as_ref()).0);
    }

    #[test]
    fn a_pin_changes_one_key_of_the_persons_file_and_nothing_else() {
        let (mut set, wrong) =
            files("pin", "{}", "{\"wallpaper\": {\"fit\": \"tile\"}, \"later\": 1}\n");
        assert_eq!(wrong.len(), 1);
        set.pin(Pins::Taskbar, "a/x").unwrap();
        write(&mut set);
        set.pin(Pins::Taskbar, "a/x").unwrap();
        assert!(set.next_write().is_none(), "it is pinned");
        assert_eq!(set.desktop().taskbar.pinned, ["atlas", "terminal", "settings", "a/x"]);
        let text = fs::read_to_string(set.file()).unwrap();
        assert!(text.contains("\"fit\": \"tile\"") && text.contains("\"later\": 1"), "{text}");
        set.unpin(Pins::Taskbar, &["terminal".into()]).unwrap();
        write(&mut set);
        assert_eq!(set.desktop().taskbar.pinned, ["atlas", "settings", "a/x"]);
        set.set_pins(Pins::SuperMenu, vec!["b/x".into()]).unwrap();
        write(&mut set);
        set.show(Part::Recent, false).unwrap();
        write(&mut set);
        assert_eq!(set.desktop().super_menu.pinned, ["b/x"]);
        assert!(!set.desktop().super_menu.show_recent);
    }

    #[test]
    fn what_the_taskbar_changes_of_itself_is_read_as_it_was_set() {
        let (mut set, _) = files("bar", "{}", "");
        for bar in [
            Bar::Edge(Edge::Left),
            Bar::Size(56),
            Bar::Locked(false),
            Bar::Hide(true),
            Bar::Date(false),
            Bar::Seconds(true),
        ] {
            set.set_bar(bar).unwrap();
        }
        write(&mut set);
        let bar = &set.desktop().taskbar;
        assert_eq!((bar.edge, bar.size, bar.locked, bar.hide), (Edge::Left, 56, false, true));
        assert_eq!((bar.date, bar.seconds), (false, true));
    }

    #[test]
    fn a_fixed_key_is_not_changed_and_says_so() {
        let (mut set, _) = files("fixed", r#"{"fixed": ["taskbar.pinned"]}"#, "");
        let why = english(&set.pin(Pins::Taskbar, "a/x").unwrap_err());
        assert!(why.starts_with("taskbar.pinned is set for everyone in /"), "{why}");
        assert_eq!(set.desktop().taskbar.pinned, ["atlas", "terminal", "settings"]);
        assert!(!set.file().exists());
        set.pin(Pins::SuperMenu, "a/x").unwrap();
        write(&mut set);
    }

    #[test]
    fn taking_out_what_is_not_pinned_writes_nothing() {
        let (mut set, _) = files("none", "{}", "");
        set.unpin(Pins::Taskbar, &["a/x".into()]).unwrap();
        assert!(set.next_write().is_none());
    }

    #[test]
    fn each_change_of_the_icons_writes_one_key_and_a_fixed_one_none() {
        let (mut set, _) = files("icons", "{}", "{\"later\": 1}\n");
        set.change_icons(IconChange::Remove(vec!["terminal".into()], Vec::new())).unwrap();
        set.set_icons("size", Value::from(64)).unwrap();
        write(&mut set);
        set.change_icons(IconChange::Remove(vec!["terminal".into()], Vec::new())).unwrap();
        assert!(set.next_write().is_none(), "nothing changes");
        let file: Value = serde_json::from_str(&fs::read_to_string(set.file()).unwrap()).unwrap();
        assert_eq!(
            file,
            json!({"later": 1, "icons": {"items": [{"launcher": "settings"}], "size": 64}})
        );
        let (mut set, _) = files("fixed-icons", r#"{"fixed": ["icons.items"]}"#, "");
        assert!(set.change_icons(IconChange::Remove(vec!["terminal".into()], Vec::new())).is_err());
        assert!(set.next_write().is_none());
        set.set_icons("show", Value::from(false)).unwrap();
        write(&mut set);
    }

    #[test]
    fn what_cannot_be_pinned_is_refused_before_anything_is_written() {
        let (mut set, _) = files("refused", "{}", "");
        for id in ["", "a b/x", "a/x/y", "@3/x"] {
            assert!(set.pin(Pins::Taskbar, id).is_err(), "{id:?}");
        }
        let full: Vec<String> = (0..PINS_MOST).map(|at| format!("a.b@3.{at}/x")).collect();
        set.set_pins(Pins::Taskbar, full.clone()).unwrap();
        write(&mut set);
        assert_eq!(set.desktop().taskbar.pinned, full);
        let why = set.pin(Pins::Taskbar, "a/x").unwrap_err();
        assert_eq!(english(&why), "No more than 256 apps can be pinned there.");
        set.pin(Pins::Taskbar, "a.b@3.7/x").unwrap();
        assert!(set.next_write().is_none(), "it is pinned");
    }

    #[test]
    fn a_change_that_cannot_be_written_shows_until_the_last_write_ended() {
        let (mut set, _) = files("unwritten", "{}", "");
        set.pin(Pins::Taskbar, "a/x").unwrap();
        set.pin(Pins::Taskbar, "b/x").unwrap();
        fs::create_dir_all(set.file()).unwrap();
        let built = vec!["atlas", "terminal", "settings"];
        for pinned in [[&built[..], &["a/x", "b/x"]].concat(), built] {
            assert!(set.next_write().unwrap().write().is_err());
            set.wrote(None);
            assert_eq!(set.desktop().taskbar.pinned, pinned);
        }
    }

    #[test]
    fn what_was_not_written_yet_is_at_the_end() {
        let (mut set, _) = files("end", "{}", "");
        let file = set.file().to_owned();
        set.pin(Pins::Taskbar, "a/x").unwrap();
        set.show(Part::All, false).unwrap();
        drop(set);
        let text = fs::read_to_string(file).unwrap();
        assert!(text.contains("a/x") && text.contains("\"show_all\": false"), "{text}");
    }

    #[test]
    fn a_change_by_another_is_handed_on_once_it_is_quiet() {
        let (mut set, _) = files("watch", "{}", "{}");
        assert_eq!(set.changed(0), (false, vec![]));
        fs::write(set.file(), r#"{"super_menu": {"show_all": false}}"#).unwrap();
        // inotify has the write at once; the look waits for the quiet.
        let second = Duration::from_secs(1).as_nanos() as u64;
        set.changed(second);
        assert_eq!(set.changed(3 * second), (true, vec![]));
        assert!(!set.desktop().super_menu.show_all);
        set.show(Part::All, true).unwrap();
        write(&mut set);
        set.changed(4 * second);
        assert!(!set.changed(9 * second).0, "its own write is not news");
    }
}
