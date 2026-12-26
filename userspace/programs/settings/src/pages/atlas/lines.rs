// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of Atlas's menus: a menu to choose, and a box at each line that
//! a person can take out of it. The lines keep the order that the menus have
//! everywhere, so they are not dragged.
//!
//! Which menus and lines there are says `file_kit::menus::edited`. Those of
//! the desktop's own menus are in the same setting and stay as they are.

use dukui::Attributes;
use dukui::prelude::*;
use file_kit::menus::edited::{Choice, EDITED, Edited};
use serde_json::{Value, json};
use settings_file::desktop::Hidden;

use super::lists::{ROW, line};
use crate::change::Edit;
use crate::key::Key::{self, Desktop};
use crate::look::Ground;
use crate::store::{Store, StoreCommand};

/// The lines that were taken out, of every menu.
pub(super) const HIDDEN: Key = Desktop("menus.hidden");

/// How wide the list of the menus is.
const MENUS: f64 = 220.0;

/// The setting `value`, read as the file is.
fn hidden_of(value: &Value) -> Hidden {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

/// What `menus.hidden` keeps when the page is put back: what the person took
/// out of the menus that are not Atlas's. None if that is nothing.
pub(super) fn stays(built: &Value, value: &Value) -> Option<Value> {
    let is_ours = |menu: &str| EDITED.iter().any(|its| its.name == menu);
    let mut kept = hidden_of(value);
    kept.retain(|menu, _| !is_ours(menu));
    if kept.is_empty() {
        return None;
    }
    let ours = hidden_of(built).into_iter().filter(|(menu, _)| is_ours(menu));
    kept.extend(ours);
    Some(json!(kept))
}

/// Takes the lines `ids` out of the menu `menu` of `hidden`, or has them
/// back.
fn turn(hidden: &mut Hidden, menu: &str, ids: &[&str], shown: bool) {
    let out = hidden.entry(menu.to_owned()).or_default();
    out.retain(|its| !ids.contains(&its.as_str()));
    if !shown {
        out.extend(ids.iter().map(|id| (*id).to_owned()));
    }
    if out.is_empty() {
        hidden.remove(menu);
    }
}

/// What is done with the lines.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum LinesCommand {
    /// Another menu is chosen, by its name in the settings.
    Menu(String),
    /// The line shows or does not.
    Show(&'static str, bool),
    /// The line shows if it did not, and does not if it did.
    Turn(&'static str),
    /// The person went to another row.
    Pick(SelectionChange<&'static str>),
}

impl Commands for LinesCommand {
    fn id(&self) -> &'static str {
        match self {
            LinesCommand::Menu(_) => "menus.menu",
            LinesCommand::Show(..) => "menus.show",
            LinesCommand::Turn(_) => "menus.turn",
            LinesCommand::Pick(_) => "menus.pick",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            LinesCommand::Pick(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            LinesCommand::Menu(_) => Some(t!("menu-of")),
            // The line's name stands after its icon, not at the box.
            LinesCommand::Show(..) => Some(Text::verbatim("")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for LinesCommand {
    fn with_value(self, value: bool) -> LinesCommand {
        match self {
            LinesCommand::Show(line, _) => LinesCommand::Show(line, value),
            other => other,
        }
    }
}

impl SetsValue<String> for LinesCommand {
    fn with_value(self, value: String) -> LinesCommand {
        match self {
            LinesCommand::Menu(_) => LinesCommand::Menu(value),
            other => other,
        }
    }
}

/// The menus and the lines of the one that is chosen.
pub(super) struct Lines {
    store: Shared<Store>,
    menu: &'static Edited,
    picked: Selection<&'static str>,
}

/// What a line of the list is known by.
fn key(choice: &Choice) -> &'static str {
    choice.ids.first().copied().unwrap_or_default()
}

impl Lines {
    pub(super) fn new(store: Shared<Store>) -> Lines {
        Lines { store, menu: &EDITED[0], picked: Selection::default() }
    }

    /// The lines of the menu, by what each is known by, and whether the
    /// menu has it.
    fn rows(&self) -> Vec<(&'static str, bool)> {
        self.menu.choices().map(|choice| (key(&choice), self.shows(&choice))).collect()
    }

    fn choice(&self, id: &str) -> Option<Choice> {
        self.menu.choices().find(|choice| key(choice) == id)
    }

    /// Whether the menu has the line of `choice`.
    fn shows(&self, choice: &Choice) -> bool {
        let store = self.store.get();
        let out = store.desktop().hidden_lines.get(self.menu.name);
        !out.is_some_and(|out| choice.ids.iter().all(|id| out.iter().any(|its| its == id)))
    }

    fn row(lines: &Lines, (id, shows): &(&'static str, bool)) -> Element<LinesCommand> {
        let (id, shows) = (*id, *shows);
        let Some(choice) = lines.choice(id) else { return Element::empty() };
        let tick = toggle(shows, move |on| LinesCommand::Show(id, on))
            .accessible_name(t!("line-show"))
            .into_element();
        // A row is read as one, so its words say what its box shows.
        let said = if shows { t!("place-shown") } else { t!("place-hidden") };
        Ground::Line.under(line([tick], choice.icon, choice.words, shows)).description(said)
    }

    /// Has the line with the key `id` be in the menu, or not.
    fn show(&self, id: &str, shown: Option<bool>, cx: &mut Cx<Lines>) {
        let Some(choice) = self.choice(id) else { return };
        let shown = shown.unwrap_or(!self.shows(&choice));
        let menu = self.menu.name;
        let edit = Edit::new(move |value| {
            let mut hidden = hidden_of(&value);
            turn(&mut hidden, menu, &choice.ids, shown);
            json!(hidden)
        });
        cx.send(&self.store, StoreCommand::Edit(HIDDEN, edit));
    }
}

impl Component for Lines {
    type Command = LinesCommand;

    fn view(&self) -> Element<LinesCommand> {
        let menus = dukui::choice(self.menu.name.to_owned(), LinesCommand::Menu)
            .of(EDITED.iter().map(|menu| menu.name.to_owned()))
            .label(|name: &String| {
                let menu = EDITED.iter().find(|menu| menu.name == name);
                menu.map_or_else(|| Text::data(name), Edited::words)
            })
            .combo()
            .accessible_name(t!("menu-of"))
            .width(Length::Fixed(MENUS));
        let lines = list(Self::rows, Self::row)
            .key_by(|(id, _): &(&'static str, bool)| *id)
            .row_name(|lines: &Lines, (id, _): &(&'static str, bool)| {
                lines.choice(id).map_or_else(|| Text::verbatim(""), |choice| choice.words)
            })
            .selection(&self.picked, LinesCommand::Pick)
            .single()
            .on_activate(LinesCommand::Turn)
            .accessible_name(self.menu.words())
            .height(Length::Fixed(ROW * self.menu.choices().count() as f64));
        let head = row![text(t!("menu-of")), menus].spacing(8.0).align(Align::Center);
        col![head, Ground::Edge.under(lines)].spacing(6.0)
    }

    fn command_state(&self, command: &LinesCommand) -> CommandState {
        let changes = matches!(command, LinesCommand::Show(..) | LinesCommand::Turn(_));
        if changes && self.store.get().is_fixed(HIDDEN) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: LinesCommand, cx: &mut Cx<Lines>) {
        match command {
            LinesCommand::Menu(name) => {
                self.menu = EDITED.iter().find(|menu| menu.name == name).unwrap_or(self.menu);
                self.picked = Selection::default();
            }
            LinesCommand::Show(id, shown) => self.show(id, Some(shown), cx),
            LinesCommand::Turn(id) => self.show(id, None, cx),
            LinesCommand::Pick(change) => self.picked.apply(change),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_and_comes_and_leaves_no_empty_menu_behind() {
        let mut hidden = hidden_of(&json!({"file": ["copy-path"], "taskbar": ["lock"]}));
        turn(&mut hidden, "file", &["add-favorite", "remove-favorite"], false);
        assert_eq!(hidden["file"], ["copy-path", "add-favorite", "remove-favorite"]);
        turn(&mut hidden, "file", &["add-favorite", "remove-favorite"], true);
        turn(&mut hidden, "file", &["copy-path"], true);
        assert_eq!(json!(hidden), json!({"taskbar": ["lock"]}));
    }

    #[test]
    fn putting_the_page_back_leaves_the_desktops_own_menus() {
        let value = json!({"file": ["cut"], "taskbar": ["lock"]});
        let built = json!({"drive": ["rename"], "taskbar": []});
        let kept = json!({"drive": ["rename"], "taskbar": ["lock"]});
        assert_eq!(stays(&built, &value), Some(kept));
        assert_eq!(stays(&built, &json!({"file": ["cut"]})), None);
    }
}
