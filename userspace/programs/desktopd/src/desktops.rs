// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of the desktops and the order they are kept in
//! (desktop.json(5), `desktops`): at a sign-in the desktops that were named
//! are made again, the window server is told what each is called, and what
//! the person changes is written by the screen's name and the place in its
//! row.
//!
//! The window server numbers each desktop once, and a number stays with its
//! desktop wherever it goes in the row, so names go by the numbers while the
//! session lasts.

use std::collections::{BTreeMap, HashMap};

use dukui::shell::{Screen, ShellDesktops, ShellRequest};
use settings_file::desktop::{DESKTOP_NAME_MOST, DESKTOPS_MOST};
use window_protocols::shell::ScreenId;

/// The names of each screen's desktops as desktop.json holds them: one for
/// each place of the row, empty for a desktop without one.
pub type Kept = BTreeMap<String, Vec<String>>;

/// `name` as a desktop may be called: without control characters, at most
/// [`DESKTOP_NAME_MOST`] bytes, and without space around it.
#[must_use]
pub fn cleaned(name: &str) -> String {
    let mut name: String = name.chars().filter(|c| !c.is_control()).collect();
    name.truncate(name.floor_char_boundary(DESKTOP_NAME_MOST));
    name.trim().to_owned()
}

/// A row of names without the desktops at its end that have none, which
/// need not be made again.
fn trimmed(mut names: Vec<String>) -> Vec<String> {
    while names.last().is_some_and(String::is_empty) {
        names.pop();
    }
    names
}

/// The names of one screen's desktops.
#[derive(Clone, Debug, Default)]
struct Screenful {
    /// The name of each desktop that has one, by its number.
    numbered: HashMap<u32, String>,
    /// The names of the desktops that were asked for and are not all there.
    awaited: Vec<String>,
    /// The row as the window server was last told of it.
    told: Vec<(u32, String)>,
}

impl Screenful {
    fn row(&self, row: &[u32]) -> Vec<(u32, String)> {
        let name = |number| self.numbered.get(number).cloned().unwrap_or_default();
        row.iter().map(|number| (*number, name(number))).collect()
    }
}

/// What has to be done after the desktops or their names changed.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// What the window server is asked.
    pub requests: Vec<ShellRequest>,
    /// Each screen whose names desktop.json has to hold anew, by its name.
    pub kept: Vec<(String, Vec<String>)>,
}

/// The names of the session's desktops.
#[derive(Clone, Debug, Default)]
pub struct Names {
    screens: HashMap<ScreenId, Screenful>,
}

impl Names {
    /// What the desktop `number` of `screen` is called; empty for none.
    #[must_use]
    pub fn name(&self, screen: ScreenId, number: u32) -> &str {
        let of = self.screens.get(&screen).and_then(|s| s.numbered.get(&number));
        of.map_or("", String::as_str)
    }

    /// Calls the desktop `number` of `screen` by `name`, or by none.
    pub fn rename(&mut self, screen: ScreenId, number: u32, name: &str) {
        let numbered = &mut self.screens.entry(screen).or_default().numbered;
        match cleaned(name) {
            name if name.is_empty() => numbered.remove(&number),
            name => numbered.insert(number, name),
        };
    }

    /// The window server told of the `desktops`, on `screens`, while
    /// desktop.json holds `kept`.
    pub fn heard(
        &mut self,
        screens: &[Screen],
        desktops: &[ShellDesktops],
        kept: &Kept,
    ) -> Changes {
        let mut changes = Changes::default();
        // A screen that is gone is restored from the file when it is back.
        self.screens.retain(|id, _| screens.iter().any(|screen| screen.id == *id));
        for row in desktops {
            let Some(screen) = screens.iter().find(|screen| screen.id == row.screen) else {
                continue;
            };
            let of_screen = kept.get(&screen.name).map_or(&[][..], Vec::as_slice);
            let new = !self.screens.contains_key(&row.screen);
            let names = self.screens.entry(row.screen).or_default();
            if new {
                names.awaited = of_screen.iter().take(DESKTOPS_MOST).cloned().collect();
                let missing = names.awaited.len().saturating_sub(row.row.len());
                let add = ShellRequest::AddDesktop(row.screen);
                changes.requests.extend(std::iter::repeat_n(add, missing));
            }
            if let Some(kept) = settle(names, row, of_screen, &mut changes.requests) {
                changes.kept.push((screen.name.clone(), kept));
            }
        }
        changes
    }
}

/// Gives the desktops of `row` their awaited names, tells the window server
/// what changed, and returns what desktop.json is to hold if it holds
/// something else than `kept`.
fn settle(
    names: &mut Screenful,
    row: &ShellDesktops,
    kept: &[String],
    requests: &mut Vec<ShellRequest>,
) -> Option<Vec<String>> {
    for (&number, name) in row.row.iter().zip(&names.awaited) {
        if !name.is_empty() {
            names.numbered.entry(number).or_insert_with(|| name.clone());
        }
    }
    if row.row.len() >= names.awaited.len() {
        names.awaited.clear();
    }
    names.numbered.retain(|number, _| row.row.contains(number));
    let now = names.row(&row.row);
    if now != names.told {
        for (place, (_, name)) in (0u32..).zip(&now) {
            requests.push(ShellRequest::NameDesktop(row.screen, place, name.as_str().into()));
        }
        names.told.clone_from(&now);
    }
    // While desktops are still to come, the file holds more than the row.
    let whole = trimmed(now.into_iter().map(|(_, name)| name).collect());
    (names.awaited.is_empty() && whole != kept).then_some(whole)
}

#[cfg(test)]
mod tests;
