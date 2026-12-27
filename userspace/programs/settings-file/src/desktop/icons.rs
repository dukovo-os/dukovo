// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `icons` of desktop.json(5): the icons that stand on the desktop, and
//! how they are laid out there.

use std::ops::RangeInclusive;

use serde_json::{Map, Value, json};

use super::names_a_launcher;
use crate::Reading;

/// How many icons the desktop holds at the most: more than a screen of
/// 3840 by 2160 has cells for.
pub const ICONS_MOST: usize = 512;

/// How many bytes an icon's own name has at the most: two lines under an
/// icon hold far fewer letters.
pub const ICON_NAME_MOST: usize = 128;

/// The sizes an icon can be.
pub const ICON_SIZES: RangeInclusive<u32> = 32..=96;

/// How far down or across a cell can be counted: no screen has so many.
pub const CELLS_MOST: u32 = 4096;

/// The parts of a cell that a place counts.
const THOUSAND: f64 = 1000.0;

/// Where an icon stands, in cells from the top start corner. A place may
/// lie between cells, and is kept to a thousandth of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    column: u32,
    row: u32,
}

impl At {
    /// The place `column` cells across and `row` cells down, held within
    /// what can be counted.
    #[must_use]
    pub fn new(column: f64, row: f64) -> At {
        let parts = |cells: f64| {
            let most = f64::from(CELLS_MOST);
            // The value is held within 0 and 4096000 before the cast.
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let parts = (cells.clamp(0.0, most) * THOUSAND).round() as u32;
            parts
        };
        At { column: parts(column), row: parts(row) }
    }

    /// Cells across.
    #[must_use]
    pub fn column(self) -> f64 {
        f64::from(self.column) / THOUSAND
    }

    /// Cells down.
    #[must_use]
    pub fn row(self) -> f64 {
        f64::from(self.row) / THOUSAND
    }

    fn value(self) -> Value {
        let cell = |parts: u32| {
            if parts.is_multiple_of(1000) {
                Value::from(parts / 1000)
            } else {
                Value::from(f64::from(parts) / THOUSAND)
            }
        };
        json!([cell(self.column), cell(self.row)])
    }
}

/// One icon of the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The launcher it opens, by its ID.
    pub launcher: String,
    /// The name the person gave it, if they gave one.
    pub name: Option<String>,
    /// Where it stands, or the first free cell.
    pub at: Option<At>,
}

impl Item {
    /// The icon of `launcher` with no name and no place of its own.
    #[must_use]
    pub fn new(launcher: &str) -> Item {
        Item { launcher: launcher.to_owned(), name: None, at: None }
    }

    /// The item as the file has it.
    #[must_use]
    pub fn value(&self) -> Value {
        let mut entry = Map::new();
        entry.insert("launcher".into(), self.launcher.clone().into());
        if let Some(name) = &self.name {
            entry.insert("name".into(), name.clone().into());
        }
        if let Some(at) = self.at {
            entry.insert("at".into(), at.value());
        }
        Value::Object(entry)
    }
}

/// The order that was chosen last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// None was.
    #[default]
    None,
    /// By name.
    Name,
    /// By when they were changed last, the newest first.
    Changed,
    /// By kind.
    Kind,
    /// By size, the largest first.
    Size,
}

impl Sort {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, Sort); 5] = [
        ("none", Sort::None),
        ("name", Sort::Name),
        ("changed", Sort::Changed),
        ("kind", Sort::Kind),
        ("size", Sort::Size),
    ];

    /// The word the file has for it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Sort::None => "none",
            Sort::Name => "name",
            Sort::Changed => "changed",
            Sort::Kind => "kind",
            Sort::Size => "size",
        }
    }
}

/// Which screens show the icons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IconScreens {
    /// The main one.
    #[default]
    Main,
    /// Every one.
    All,
}

impl IconScreens {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, IconScreens); 2] =
        [("main", IconScreens::Main), ("all", IconScreens::All)];
}

/// `icons`: what stands on the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icons {
    /// Whether they show.
    pub show: bool,
    /// The icons, in order.
    pub items: Vec<Item>,
    /// How large an icon is.
    pub size: u32,
    /// Whether a dropped icon goes to a cell.
    pub grid: bool,
    /// Whether they are kept in order with no gaps.
    pub arrange: bool,
    /// The order that was chosen last.
    pub sort: Sort,
    /// Whether one press opens.
    pub one_press: bool,
    /// The screens that show them.
    pub screens: IconScreens,
    /// Whether what is in the person's Desktop folder stands among them.
    pub files: bool,
    /// Whether the home folder does.
    pub home: bool,
    /// Whether the drives and phones of the computer do, as one icon.
    pub computer: bool,
    /// Whether the Trash does.
    pub trash: bool,
    /// Whether each drive that is plugged in does.
    pub drives: bool,
}

impl Default for Icons {
    fn default() -> Icons {
        Icons {
            show: true,
            items: vec![Item::new("settings"), Item::new("terminal")],
            size: 48,
            grid: true,
            arrange: false,
            sort: Sort::None,
            one_press: false,
            screens: IconScreens::Main,
            files: true,
            home: false,
            computer: false,
            trash: true,
            drives: false,
        }
    }
}

/// `value` if it can be a launcher's ID.
fn launcher(value: &Value) -> Option<&str> {
    value.as_str().filter(|id| names_a_launcher(id))
}

impl Reading<'_> {
    /// `value`, which is to be a list of icons. A launcher that is in it
    /// twice stands once.
    pub(super) fn icon_items(&mut self, key: &str, value: &Value) -> Option<Vec<Item>> {
        let Some(list) = value.as_array() else {
            self.complain(key, "is not a list of icons");
            return None;
        };
        let mut items: Vec<Item> = Vec::new();
        for (at, entry) in list.iter().enumerate() {
            let Some(item) = self.icon_item(&format!("{key}.{at}"), entry) else { continue };
            if items.iter().any(|other| other.launcher == item.launcher) {
                continue;
            }
            if items.len() == ICONS_MOST {
                self.complain(key, format_args!("has more than {ICONS_MOST} icons"));
                break;
            }
            items.push(item);
        }
        Some(items)
    }

    /// The icon `value`, a launcher's ID or an object; none for one whose
    /// launcher cannot be.
    pub(super) fn icon_item(&mut self, key: &str, value: &Value) -> Option<Item> {
        if value.is_string() {
            let Some(id) = launcher(value) else {
                self.complain(key, "is not a launcher such as \"terminal\"");
                return None;
            };
            return Some(Item::new(id));
        }
        let entry = self.object(key, value)?;
        let Some(id) = entry.get("launcher").and_then(launcher) else {
            self.complain(key, "has no launcher such as \"terminal\"");
            return None;
        };
        let mut item = Item::new(id);
        for (within, value) in entry {
            let key = format!("{key}.{within}");
            match within.as_str() {
                "launcher" => {}
                "name" => item.name = self.icon_name(&key, value),
                "at" => item.at = self.icon_at(&key, value),
                _ => self.complain(&key, "is not a setting the desktop knows"),
            }
        }
        Some(item)
    }

    fn icon_name(&mut self, key: &str, value: &Value) -> Option<String> {
        let name = value.as_str().filter(|name| {
            !name.is_empty() && name.len() <= ICON_NAME_MOST && !name.chars().any(char::is_control)
        });
        if name.is_none() {
            self.complain(key, format_args!("is not a name of 1 to {ICON_NAME_MOST} bytes"));
        }
        name.map(str::to_owned)
    }

    fn icon_at(&mut self, key: &str, value: &Value) -> Option<At> {
        let cells = 0.0..=f64::from(CELLS_MOST);
        let pair = value.as_array().filter(|pair| pair.len() == 2);
        let cell = |value: &Value| value.as_f64().filter(|cell| cells.contains(cell));
        let at = pair.and_then(|pair| Some(At::new(cell(&pair[0])?, cell(&pair[1])?)));
        if at.is_none() {
            self.complain(key, format_args!("is not [column, row], each from 0 to {CELLS_MOST}"));
        }
        at
    }
}
