// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table of the keys, and a person's changes laid over it.

use std::fmt;
use std::sync::LazyLock;

use window_protocols::shell;

use crate::keys::{Key, Keys};
use crate::shortcut::{Modifiers, Named};

/// What a row is shown among.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Windows.
    Windows,
    /// Desktops.
    Desktops,
    /// The Super menu and the panels, and what is asked of the computer.
    Panels,
    /// Pictures of the screen.
    Pictures,
    /// Aids for seeing, hearing and typing, and the keys of the hardware.
    Aids,
}

/// Who does what a key asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// desktopd(8), which is sent this kind of key, and for a row of
    /// several keys the number of the one pressed. While it does not run the
    /// key is a program's.
    Desktop(shell::Key),
    /// The window server, by the row's ID.
    Server,
}

/// Whether a row's keys can be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// To any keys that are free.
    Any,
    /// To none, and back.
    Off,
    /// Not at all: they are what a person gets out of trouble with.
    Never,
}

/// One thing that a key of the desktop's does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// What a settings file and a program name it by.
    pub id: &'static str,
    /// What it is shown among.
    pub group: Group,
    /// Its keys as built, any of which does it. The first is the one that
    /// is shown.
    pub keys: &'static [&'static str],
    /// How many keys there are from each of them on: nine from a digit 1,
    /// twelve from F1, and one of every other.
    pub run: u8,
    /// Whether they can be changed.
    pub change: Change,
    /// Who does it.
    pub does: Does,
}

const fn any(id: &'static str, group: Group, keys: &'static [&'static str], does: Does) -> Row {
    Row { id, group, keys, run: 1, change: Change::Any, does }
}

const fn windows(id: &'static str, keys: &'static [&'static str]) -> Row {
    any(id, Group::Windows, keys, Does::Server)
}

const fn desktops(id: &'static str, keys: &'static [&'static str]) -> Row {
    any(id, Group::Desktops, keys, Does::Server)
}

const fn panels(id: &'static str, keys: &'static [&'static str]) -> Row {
    any(id, Group::Panels, keys, Does::Server)
}

/// A key of a panel's, which desktopd is sent as `key`.
const fn sent(id: &'static str, keys: &'static [&'static str], key: shell::Key) -> Row {
    any(id, Group::Panels, keys, Does::Desktop(key))
}

const fn pictures(id: &'static str, keys: &'static [&'static str]) -> Row {
    any(id, Group::Pictures, keys, Does::Server)
}

const fn aids(id: &'static str, keys: &'static [&'static str]) -> Row {
    any(id, Group::Aids, keys, Does::Server)
}

/// Every key of the desktop's. Where two rows come to have the same keys
/// the first has them, but for a row that cannot be changed, which keeps
/// its own whatever is before it.
pub const TABLE: &[Row] = &[
    windows("switch", &["Alt+Tab"]),
    windows("switch_back", &["Alt+Shift+Tab"]),
    windows("switch_app", &["Alt+`"]),
    windows("switch_app_back", &["Alt+Shift+`"]),
    Row { group: Group::Windows, ..sent("spread", &["Super+W"], shell::Key::Spread) },
    Row { group: Group::Windows, ..sent("spread_app", &["Super+Shift+W"], shell::Key::SpreadApp) },
    windows("look_through", &["Super+Space"]),
    windows("close", &["Alt+F4"]),
    windows("window_menu", &["Alt+Space"]),
    windows("layouts", &["Super+Z"]),
    windows("snap_left", &["Super+Left"]),
    windows("snap_right", &["Super+Right"]),
    windows("snap_up", &["Super+Up"]),
    windows("snap_down", &["Super+Down"]),
    windows("screen_before", &["Super+Shift+Left"]),
    windows("screen_after", &["Super+Shift+Right"]),
    windows("clear", &["Super+D"]),
    windows("pane", &["Ctrl+`"]),
    windows("pane_switch", &["Ctrl+F6"]),
    Row { group: Group::Desktops, ..sent("overview", &["Super+Tab"], shell::Key::Overview) },
    desktops("desktop_new", &["Super+Ctrl+D"]),
    desktops("desktop_close", &["Super+Ctrl+F4"]),
    desktops("desktop_before", &["Super+Ctrl+Left"]),
    desktops("desktop_after", &["Super+Ctrl+Right"]),
    desktops("carry_before", &["Super+Ctrl+Shift+Left"]),
    desktops("carry_after", &["Super+Ctrl+Shift+Right"]),
    // The window server shows its list where there is no desktopd.
    Row { change: Change::Off, ..panels("super_menu", &["Super"]) },
    sent("search", &["Super+S"], shell::Key::Menu),
    sent("orb_menu", &["Super+X"], shell::Key::OrbMenu),
    sent("run", &["Super+R"], shell::Key::Run),
    sent("files", &["Super+E"], shell::Key::Files),
    sent("settings", &["Super+I"], shell::Key::Settings),
    sent("clipboard", &["Super+V"], shell::Key::Clipboard),
    Row { run: 9, ..sent("app", &["Super+1"], shell::Key::App) },
    Row { run: 9, ..sent("new_window", &["Super+Shift+1"], shell::Key::NewWindow) },
    sent("taskbar", &["Super+T"], shell::Key::Taskbar),
    sent("area", &["Super+B"], shell::Key::Area),
    sent("center", &["Super+N"], shell::Key::Center),
    panels("notices_close", &["Super+Shift+N"]),
    panels("card", &["Super+A"]),
    Row { change: Change::Never, ..panels("stop_clients", &["Super+Shift+Escape"]) },
    panels("terminal", &["Ctrl+Alt+T"]),
    panels("lock", &["Super+L"]),
    panels("sleep", &["Sleep"]),
    panels("end", &["Ctrl+Alt+Backspace"]),
    Row { change: Change::Never, ..panels("secure", &["Ctrl+Alt+Delete"]) },
    Row { run: 12, change: Change::Never, ..panels("console", &["Ctrl+Alt+F1"]) },
    // Many small keyboards have no Print.
    pictures("picture_part", &["Print", "Super+Shift+S"]),
    pictures("picture_window", &["Alt+Print"]),
    pictures("picture_screen", &["Super+Print"]),
    aids("magnify", &["Super++"]),
    aids("magnify_less", &["Super+-"]),
    Row { change: Change::Never, ..aids("magnify_off", &["Super+Escape"]) },
    Row { change: Change::Never, ..aids("screens_back", &["Ctrl+Alt+Shift+R"]) },
    aids("lens", &["Super+Ctrl+M"]),
    aids("colors", &["Super+Ctrl+C"]),
    aids("larger", &["Ctrl+Alt++"]),
    aids("smaller", &["Ctrl+Alt+-"]),
    aids("mouse_keys", &["Alt+Shift+NumLock"]),
    aids("reader", &["Super+Ctrl+S"]),
    // Super and Ctrl with F24 is what some laptops' key for it sends.
    aids("touchpad", &["Touchpad", "Super+Ctrl+F24"]),
    aids("brighter", &["BrightnessUp"]),
    aids("darker", &["BrightnessDown"]),
    aids("brightness_next", &["BrightnessCycle"]),
    aids("darkest", &["BrightnessZero"]),
    aids("louder", &["VolumeUp"]),
    aids("quieter", &["VolumeDown"]),
    aids("mute", &["Mute"]),
];

/// The row with the ID `id`.
#[must_use]
pub fn row(id: &str) -> Option<&'static Row> {
    TABLE.iter().find(|row| row.id == id)
}

impl Row {
    /// The keys from `first` on that the row has, each with its number:
    /// from 1 for a row of several, and else 0. None if a row of several
    /// cannot begin there.
    fn run_from(&self, first: Keys) -> Option<Vec<(Keys, u32)>> {
        if self.run == 1 {
            return Some(vec![(first, 0)]);
        }
        let at = |number: u8| match first.key {
            Key::Digit(1) if self.run <= 9 => Some(Key::Digit(number)),
            Key::Named(Named::F(1)) => Some(Key::Named(Named::F(number))),
            _ => None,
        };
        (1..=self.run)
            .map(|number| Some((Keys { key: at(number)?, ..first }, u32::from(number))))
            .collect()
    }

    /// The row's keys as built.
    fn built(&self) -> Vec<(Keys, u32)> {
        let keys = self.keys.iter().filter_map(|written| Keys::read(written));
        keys.filter_map(|first| self.run_from(first)).flatten().collect()
    }
}

/// Keys that do something now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// What: a row, or none for the person's own.
    pub row: Option<&'static Row>,
    /// The number of the key in a row of several, or the place in the list
    /// of the person's own, from 1. Else 0.
    pub number: u32,
    /// The keys.
    pub keys: Keys,
}

/// What asks for keys ([`Table::others`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// This row.
    Row(&'static Row),
    /// The entry at this place of the person's own, from 1, or one more.
    Own(Option<u32>),
    /// An app that asks for a key wherever the person works (ADR 1087).
    App,
}

impl For {
    /// The keys that this would have where `written` writes them, or for
    /// none the ones it is built with.
    ///
    /// # Errors
    ///
    /// Why it cannot have them, whatever has them now.
    pub fn keys(self, written: Option<&str>) -> Result<Vec<Keys>, Why> {
        let keys = match (self, written) {
            (For::Row(row), Some(written)) => changed(row, written)?,
            (For::Row(row), None) => row.built(),
            (_, None | Some("")) => Vec::new(),
            (For::Own(_), Some(written)) => vec![(may_be(written)?, 0)],
            (For::App, Some(written)) => vec![(may_be_an_app_s(written)?, 0)],
        };
        Ok(keys.into_iter().map(|(keys, _)| keys).collect())
    }
}

/// Why keys cannot be what a file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The table has no such row.
    Unknown,
    /// The row is one that nobody changes.
    Never,
    /// The row can only be turned off.
    OnlyOff,
    /// They are no keys, or a row of several cannot begin with them.
    NoKeys,
    /// They type, as a letter does.
    Types,
    /// They are Super alone, which is given to nothing else.
    Alone,
    /// The screen reader has every key pressed with Insert.
    Reader,
    /// The desktop keeps them from apps ([`is_desktops`]).
    Desktop,
    /// This row has them.
    Taken(&'static Row),
    /// An earlier one of the person's own has them.
    TakenByOwn,
}

impl fmt::Display for Why {
    /// What is wrong, after the value and a comma.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Unknown => f.write_str("for a key the desktop does not know"),
            Why::Never => f.write_str("for a key that cannot be changed"),
            Why::OnlyOff => f.write_str("for a key that can only be turned off, with \"\""),
            Why::NoKeys => f.write_str("not a key such as \"Super+J\" or \"\""),
            Why::Types => f.write_str("which types: hold Ctrl, Alt or Super with it"),
            Why::Alone => f.write_str("which is for the Super menu alone"),
            Why::Reader => f.write_str("which is the screen reader's"),
            Why::Desktop => f.write_str("which the desktop keeps"),
            Why::Taken(row) => write!(f, "which `{}` has", row.id),
            Why::TakenByOwn => f.write_str("which another of these has"),
        }
    }
}

/// A change that cannot be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    /// The ID the file gives.
    pub id: String,
    /// The keys it gives.
    pub keys: String,
    /// Why they cannot be.
    pub why: Why,
}

/// Every key as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    held: Vec<Held>,
}

/// The table as built. Who reads settings asks for it each time, and most
/// people change none of its keys.
static BUILT: LazyLock<Table> = LazyLock::new(|| Table::changed_by(&[]).0);

impl Default for Table {
    /// The table as built.
    fn default() -> Table {
        BUILT.clone()
    }
}

/// The keys `written` writes, if they can be the desktop's.
fn may_be(written: &str) -> Result<Keys, Why> {
    let keys = Keys::read(written).ok_or(Why::NoKeys)?;
    if keys.key == Key::Alone {
        return Err(Why::Alone);
    }
    if keys.key == Key::Named(Named::Insert) {
        return Err(Why::Reader);
    }
    // Whatever else is held, the secure key stays what it is: no row and no
    // app gets a press that a person means it with.
    if keys.key == Key::Named(Named::Delete) && keys.ctrl && keys.alt {
        return Err(row("secure").map_or(Why::Never, Why::Taken));
    }
    if keys.types_nothing() { Ok(keys) } else { Err(Why::Types) }
}

/// Whether a key pressed with the modifiers `held` is the desktop's and no
/// app's, whichever key it is: one with Super and neither Ctrl nor Alt, which
/// are the desktop's to give a meaning later. One that a row is built with
/// and that nothing has is an app's to ask for all the same
/// ([`Table::freed`]).
#[must_use]
pub fn is_desktops(held: Modifiers) -> bool {
    held.logo && !held.control && !held.alt
}

/// The keys `written` writes, if they can be an app's.
fn may_be_an_app_s(written: &str) -> Result<Keys, Why> {
    let keys = may_be(written)?;
    if !(keys.ctrl || keys.alt || keys.logo) {
        return Err(Why::Types);
    }
    let shift = keys.shift == Some(true);
    let held = Modifiers { control: keys.ctrl, alt: keys.alt, shift, logo: keys.logo };
    let is_a_row_s = TABLE.iter().flat_map(Row::built).any(|(built, _)| built.clashes(keys));
    // Keys of a row that has them still are said by the row's name.
    if is_desktops(held) && !is_a_row_s {
        return Err(Why::Desktop);
    }
    Ok(keys)
}

/// The keys `row` has where a file has `written` for it.
fn changed(row: &'static Row, written: &str) -> Result<Vec<(Keys, u32)>, Why> {
    match row.change {
        Change::Never => Err(Why::Never),
        _ if written.is_empty() => Ok(Vec::new()),
        _ if row.keys == [written] => Ok(row.built()),
        Change::Off => Err(Why::OnlyOff),
        Change::Any => row.run_from(may_be(written)?).ok_or(Why::NoKeys),
    }
}

/// A row with what a file has written for it, if it has, and the keys it is
/// to have, each with its number in the row.
type Wanted<'a> = (&'static Row, Option<&'a str>, Vec<(Keys, u32)>);

impl Table {
    /// The table with `changes` over it, each a row's ID with its keys, or
    /// with no text for none. With it come those that cannot be, whose rows
    /// have the keys they are built with, and those whose keys two rows are
    /// to have.
    pub fn new<'a>(changes: impl IntoIterator<Item = (&'a str, &'a str)>) -> (Table, Vec<Mistake>) {
        let changes: Vec<_> = changes.into_iter().collect();
        if changes.is_empty() {
            return (Table::default(), Vec::new());
        }
        Table::changed_by(&changes)
    }

    /// As [`Table::new`], worked out.
    fn changed_by(changes: &[(&str, &str)]) -> (Table, Vec<Mistake>) {
        let mut mistakes = Vec::new();
        let mut wanted: Vec<Wanted> = TABLE.iter().map(|row| (row, None, row.built())).collect();
        let mistake = |id: &str, keys: &str, why| Mistake { id: id.into(), keys: keys.into(), why };
        for &(id, written) in changes {
            let Some(entry) = wanted.iter_mut().find(|(row, ..)| row.id == id) else {
                mistakes.push(mistake(id, written, Why::Unknown));
                continue;
            };
            match changed(entry.0, written) {
                Ok(keys) => (entry.1, entry.2) = (Some(written), keys),
                Err(why) => mistakes.push(mistake(id, written, why)),
            }
        }
        // The rows that nobody changes have theirs before all others.
        let never = |row: &Row| row.change == Change::Never;
        wanted.sort_by_key(|(row, ..)| !never(row));
        let mut table = Table { held: Vec::new() };
        for (row, written, keys) in &wanted {
            let taken = keys.iter().find_map(|(keys, _)| table.holder(*keys)?.row);
            if let Some(by) = taken {
                // The file has given the keys to one of the two at least.
                let of = |id: &str| wanted.iter().find(|(row, ..)| row.id == id)?.1;
                let (id, written, other) = match written {
                    Some(written) => (row.id, *written, by),
                    None => (by.id, of(by.id).unwrap_or_default(), *row),
                };
                mistakes.push(mistake(id, written, Why::Taken(other)));
            }
            for (keys, number) in keys {
                if table.holder(*keys).is_none() {
                    table.held.push(Held { row: Some(row), number: *number, keys: *keys });
                }
            }
        }
        (table, mistakes)
    }

    /// Gives the keys `written` to the entry at `place` of the person's own,
    /// from 1.
    ///
    /// # Errors
    ///
    /// Why it cannot have them.
    pub fn give_own(&mut self, place: u32, written: &str) -> Result<(), Why> {
        let keys = self.free(written)?;
        self.held.push(Held { row: None, number: place, keys });
        Ok(())
    }

    /// The keys `written` writes, if nothing has them and they can be the
    /// desktop's.
    fn free(&self, written: &str) -> Result<Keys, Why> {
        let keys = may_be(written)?;
        match self.holder(keys) {
            None => Ok(keys),
            Some(held) => Err(held.row.map_or(Why::TakenByOwn, Why::Taken)),
        }
    }

    /// What would lose keys if `asks` had those that `written` writes, or
    /// for none the ones it is built with: nothing, or each that has one of
    /// them now, once. Of what an app has, the table knows nothing.
    ///
    /// # Errors
    ///
    /// Why it cannot have them, whatever another gives up.
    pub fn others(&self, asks: For, written: Option<&str>) -> Result<Vec<Held>, Why> {
        let wanted = asks.keys(written)?;
        let itself = |held: &Held| match asks {
            For::Row(row) => held.row.is_some_and(|its| its.id == row.id),
            For::Own(place) => held.row.is_none() && place == Some(held.number),
            For::App => false,
        };
        let mut others: Vec<Held> = Vec::new();
        for held in self.held.iter().filter(|held| !itself(held)) {
            if !wanted.iter().any(|keys| keys.clashes(held.keys)) {
                continue;
            }
            match held.row {
                Some(row) if row.change == Change::Never => return Err(Why::Taken(row)),
                Some(row) if others.iter().any(|other| other.row == Some(row)) => {}
                _ => others.push(*held),
            }
        }
        Ok(others)
    }

    /// What has `keys`, or keys that a press could be as well.
    #[must_use]
    pub fn holder(&self, keys: Keys) -> Option<&Held> {
        self.held.iter().find(|held| held.keys.clashes(keys))
    }

    /// Everything that keys do now, in the order in which a press is looked
    /// up.
    #[must_use]
    pub fn held(&self) -> &[Held] {
        &self.held
    }

    /// The keys that show for the row `id`, as they are written: the first
    /// of its keys. None for one that has none.
    #[must_use]
    pub fn shown(&self, id: &str) -> Option<String> {
        let its = |held: &&Held| held.row.is_some_and(|row| row.id == id);
        self.held.iter().find(its).map(|held| held.keys.to_string())
    }

    /// The keys of the one with `number` in the row `id` of several.
    #[must_use]
    pub fn numbered(&self, id: &str, number: u32) -> Option<String> {
        let its = |held: &&Held| held.number == number && held.row.is_some_and(|row| row.id == id);
        self.held.iter().find(its).map(|held| held.keys.to_string())
    }

    /// The keys that rows are built with and that nothing has now: an app
    /// may have them.
    #[must_use]
    pub fn freed(&self) -> Vec<Keys> {
        let built = TABLE.iter().flat_map(Row::built).map(|(keys, _)| keys);
        built.filter(|keys| self.holder(*keys).is_none()).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn read(written: &str) -> Keys {
        Keys::read(written).unwrap_or_else(|| panic!("{written}"))
    }

    fn has(table: &Table, written: &str) -> Option<&'static str> {
        table.holder(read(written)).map(|held| held.row.map_or("own", |row| row.id))
    }

    #[test]
    fn the_ids_of_windowd_json_5_are_those_of_the_table() {
        let page = include_str!("../../../../docs/man/windowd.json.5.scd");
        let line = |row: &Row| {
            let built = row.built();
            let first = built[0].0;
            let keys = match built.last() {
                Some((last, _)) if row.run > 1 => format!("{first} to {last}"),
                _ => row.keys.join(" or "),
            };
            format!("{:<18}{keys}\n", row.id)
        };
        let lines: String = TABLE.iter().map(line).collect();
        assert!(page.contains(&format!("```\n{lines}```\n")), "it has to have\n{lines}");
    }

    #[test]
    fn each_row_has_an_id_of_its_own_and_keys_that_read_and_that_no_other_row_has() {
        let ids: BTreeSet<&str> = TABLE.iter().map(|row| row.id).collect();
        assert_eq!(ids.len(), TABLE.len());
        for row in TABLE {
            assert!(!row.keys.is_empty(), "{}", row.id);
            for written in row.keys {
                let keys = read(written);
                assert_eq!(keys.to_string(), *written);
                assert!(row.run_from(keys).is_some(), "{written}");
                assert!(keys.types_nothing(), "{written}");
            }
        }
        let (table, mistakes) = Table::new([]);
        assert_eq!(mistakes, []);
        assert_eq!(table.held().len(), TABLE.iter().map(|row| row.built().len()).sum::<usize>());
        assert_eq!(table.freed(), []);
    }

    #[test]
    fn a_change_takes_the_place_of_a_row_s_keys_and_no_text_is_none() {
        let (table, mistakes) =
            Table::new([("clear", "Super+J"), ("lock", ""), ("super_menu", "")]);
        assert_eq!(mistakes, []);
        assert_eq!((has(&table, "Super+J"), has(&table, "Super+D")), (Some("clear"), None));
        assert_eq!((table.shown("clear").as_deref(), table.shown("lock")), (Some("Super+J"), None));
        assert_eq!((has(&table, "Super+L"), has(&table, "Super")), (None, None));
        assert_eq!(table.freed(), ["Super+D", "Super", "Super+L"].map(read));
        // The keys as built are a change that changes nothing.
        let (table, mistakes) = Table::new([("super_menu", "Super"), ("clear", "Super+D")]);
        assert_eq!((table, mistakes), (Table::default(), vec![]));
    }

    #[test]
    fn a_row_of_several_keys_is_changed_from_its_first() {
        let (table, mistakes) = Table::new([("app", "Ctrl+Alt+1"), ("new_window", "Ctrl+Alt+F")]);
        assert_eq!(table.holder(read("Ctrl+Alt+7")).unwrap().number, 7);
        assert_eq!(
            (has(&table, "Super+7"), has(&table, "Super+Shift+7")),
            (None, Some("new_window"))
        );
        assert_eq!(mistakes.len(), 1);
        assert_eq!((&mistakes[0].id[..], mistakes[0].why), ("new_window", Why::NoKeys));
    }

    #[test]
    fn what_cannot_be_is_said_and_the_row_keeps_what_it_is_built_with() {
        let changes = [
            ("spin", "Super+E"),
            ("secure", ""),
            ("console", "Super+F1"),
            ("magnify_off", "Super+Q"),
            ("super_menu", "Super+Q"),
            ("clear", "Hyper+D"),
            ("lock", "L"),
            ("card", "Super"),
            ("search", "Super+Insert"),
        ];
        let (table, mistakes) = Table::new(changes);
        assert_eq!(table, Table::default());
        let why: Vec<Why> = mistakes.iter().map(|mistake| mistake.why).collect();
        let expected = [
            Why::Unknown,
            Why::Never,
            Why::Never,
            Why::Never,
            Why::OnlyOff,
            Why::NoKeys,
            Why::Types,
            Why::Alone,
            Why::Reader,
        ];
        assert_eq!(why, expected);
    }

    #[test]
    fn delete_with_ctrl_and_alt_is_the_secure_key_s_whatever_else_is_held() {
        let secure = Why::Taken(row("secure").unwrap());
        for written in ["Ctrl+Alt+Delete", "Ctrl+Alt+Shift+Delete", "Super+Ctrl+Alt+Delete"] {
            let (mut table, mistakes) = Table::new([("lock", written)]);
            assert_eq!(mistakes.iter().map(|wrong| wrong.why).collect::<Vec<_>>(), [secure]);
            assert_eq!(table.shown("lock").as_deref(), Some("Super+L"), "{written}");
            assert_eq!(table.give_own(1, written), Err(secure));
            assert_eq!(table.others(For::App, Some(written)), Err(secure));
        }
        let (table, mistakes) = Table::new([("lock", "Ctrl+Delete")]);
        assert_eq!((table.shown("lock").as_deref(), mistakes), (Some("Ctrl+Delete"), Vec::new()));
    }

    #[test]
    fn what_has_the_keys_that_another_asks_for_is_said_once_and_never_is_itself() {
        let (mut table, _) = Table::new([("lock", "Super+Ctrl+1")]);
        table.give_own(1, "Super+Ctrl+2").unwrap();
        let others = |asks, written| {
            let others = table.others(asks, written)?;
            Ok(others.iter().map(|held| (held.row.map(|row| row.id), held.number)).collect())
        };
        let row = |id| For::Row(row(id).unwrap());
        // Nine keys from a 1 on, two of which others have.
        let two: Result<Vec<_>, Why> = Ok(vec![(Some("lock"), 0), (None, 1)]);
        assert_eq!(others(row("app"), Some("Super+Ctrl+1")), two);
        assert_eq!(others(row("app"), Some("Super+Ctrl+2")), Err(Why::NoKeys));
        let nine = Ok(vec![(Some("app"), 1)]);
        assert_eq!(others(For::Own(None), Some("Super+1")), nine);
        for (asks, written) in [
            (row("app"), Some("Super+1")),
            (row("app"), None),
            (row("lock"), Some("")),
            (row("lock"), None),
            (For::Own(Some(1)), Some("Super+Ctrl+2")),
            (For::Own(None), Some("")),
            (For::App, Some("Ctrl+Alt+P")),
        ] {
            assert_eq!(others(asks, written), Ok(vec![]), "{asks:?} {written:?}");
        }
        assert_eq!(others(For::Own(None), Some("Super+Ctrl+2")), Ok(vec![(None, 1)]));
        // What nobody changes gives nothing up.
        let magnifier = super::row("magnify_off").unwrap();
        let off = Some("Super+Escape");
        assert_eq!(others(For::Own(None), off), Err(Why::Taken(magnifier)));
        assert_eq!(others(row("secure"), Some("")), Err(Why::Never));
        assert_eq!(others(row("super_menu"), Some("Super+M")), Err(Why::OnlyOff));
    }

    #[test]
    fn an_app_has_no_key_that_types_and_none_that_the_desktop_keeps() {
        let (table, _) = Table::new([("clear", "")]);
        let app = |written| table.others(For::App, Some(written)).map(|others| others.len());
        assert_eq!((app("Ctrl+Alt+P"), app("Super+Ctrl+X"), app("Alt+F13")), (Ok(0), Ok(0), Ok(0)));
        assert_eq!(
            (app("F13"), app("Print"), app("P")),
            (Err(Why::Types), Err(Why::Types), Err(Why::Types))
        );
        assert_eq!((app("Super+Q"), app("Super+`")), (Err(Why::Desktop), Err(Why::Desktop)));
        // One that a row has is that row's to give, and one that a row gave
        // up is free.
        assert_eq!((app("Super+L"), app("Alt+`"), app("Super+D")), (Ok(1), Ok(1), Ok(0)));
    }

    #[test]
    fn of_two_that_clash_the_first_in_the_table_has_the_keys_and_the_change_is_said() {
        // `lock` is after `clear` in the table.
        let (table, mistakes) = Table::new([("lock", "Super+D")]);
        assert_eq!((has(&table, "Super+D"), table.shown("lock")), (Some("clear"), None));
        let said = Mistake {
            id: "lock".into(),
            keys: "Super+D".into(),
            why: Why::Taken(row("clear").unwrap()),
        };
        assert_eq!(mistakes, [said]);
        // `clear` is before it.
        let (table, mistakes) = Table::new([("clear", "Super+L")]);
        assert_eq!((has(&table, "Super+L"), table.shown("lock")), (Some("clear"), None));
        assert_eq!(
            (&mistakes[0].id[..], mistakes[0].why),
            ("clear", Why::Taken(row("lock").unwrap()))
        );
        // With the other one turned off nothing is wrong.
        let (table, mistakes) = Table::new([("lock", "Super+D"), ("clear", "")]);
        assert_eq!((has(&table, "Super+D"), mistakes), (Some("lock"), vec![]));
    }

    #[test]
    fn a_row_that_nobody_changes_keeps_its_keys_from_those_before_it() {
        let (table, mistakes) = Table::new([("switch", "Ctrl+Alt+F3"), ("clear", "Super+Escape")]);
        assert_eq!(has(&table, "Ctrl+Alt+F3"), Some("console"));
        assert_eq!(has(&table, "Super+Escape"), Some("magnify_off"));
        assert_eq!(mistakes.len(), 2);
    }

    #[test]
    fn the_person_s_own_have_what_no_row_and_no_earlier_one_has() {
        let (mut table, _) = Table::new([("clear", "")]);
        assert_eq!(table.give_own(1, "Super+D"), Ok(()));
        assert_eq!(table.give_own(2, "Super+L"), Err(Why::Taken(row("lock").unwrap())));
        assert_eq!(table.give_own(3, "super+d"), Err(Why::TakenByOwn));
        assert_eq!(table.give_own(4, "D"), Err(Why::Types));
        assert_eq!(table.give_own(5, "F9"), Ok(()));
        let held = table.holder(read("F9")).unwrap();
        assert_eq!((held.row, held.number), (None, 5));
        assert_eq!(table.freed(), []);
    }

    /// `term`, a key as desktop(1) writes it, as the table does.
    fn of_the_page(term: &str) -> String {
        let term = term.replace("Left Shift", "Shift").replace("Num Lock", "NumLock");
        term.replace("+Plus", "++").replace("+Minus", "+-").replace("+Esc", "+Escape")
    }

    #[test]
    fn the_keys_of_desktop_1_are_those_of_the_table() {
        let page = include_str!("../../../../docs/man/desktop.1.scd");
        let section = page.split("# KEYS\n").nth(1).unwrap();
        // The words before the first key's own lines are of all of them.
        let from = section.find("\n*Alt+Tab*").unwrap();
        let section = section[from..].split("\nWhile the Super menu is open").next().unwrap();
        let table = Table::default();
        let mut documented = BTreeSet::new();
        for line in section.lines().filter(|line| !line.starts_with('\t')) {
            // The keys of a line stand between stars; `*A* to *B*` are all
            // from the one to the other, whose rows have several.
            for term in line.split('*').skip(1).step_by(2) {
                if matches!(term, "Shift" | "Alt") {
                    // Five times, which no table of single presses has, and
                    // with the key above Tab, which is named by its place.
                    continue;
                }
                let written = of_the_page(term);
                let keys = Keys::read(&written);
                let held = keys.and_then(|keys| table.holder(keys));
                let held = held.unwrap_or_else(|| panic!("{term} is no key of the table"));
                documented.insert(held.row.unwrap().id);
            }
        }
        // The keys that a keyboard has for one thing are named by it.
        for (words, ids) in [
            ("The brightness keys", &["brighter", "darker", "brightness_next", "darkest"][..]),
            ("The volume keys", &["louder", "quieter", "mute"]),
            ("*Alt* with the key above Tab", &["switch_app", "switch_app_back"]),
            ("The sleep key", &["sleep"]),
            ("The touchpad key", &["touchpad"]),
        ] {
            assert!(section.contains(words));
            documented.extend(ids);
        }
        let every: BTreeSet<&str> = TABLE.iter().map(|row| row.id).collect();
        assert_eq!(documented, every);
    }
}
