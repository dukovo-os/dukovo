// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus of the command bar and of the foot (drawing 05), and whether
//! each command can run.

use dukui::Choices;
use dukui::document::{Encoding, LineEnding};
use dukui::menu::{
    self, Entry, Menu, check_item, heading, item, radio_item, radio_items_of, separator, submenu,
};
use dukui::prelude::*;
use dukui::submenu as submenu_of;

use super::choices::{Code, Ends, Level};
use super::{Editor, EditorCommand};
use crate::file::{LEGACY, UNICODE, code, encoding, encoding_name};
use crate::kinds::{Kind, OTHERS, USUAL};
use crate::page::Sides;

/// How many of the legacy encodings stand in the menu itself.
const NEAR: usize = 3;

/// The choices of `named` with a dot at `value`, each with the words that
/// `hint` has for it at the end of its line.
fn hinted<V: Clone + PartialEq>(
    value: &V,
    named: impl IntoIterator<Item = (V, Text)>,
    make: impl Fn(V) -> EditorCommand,
    hint: impl Fn(&V) -> Option<Text>,
) -> Vec<Entry<EditorCommand>> {
    let item = |(choice, label): (V, Text)| {
        let words = hint(&choice);
        let item = radio_items_of(value.clone(), [(choice, label)], &make);
        match words {
            Some(words) => item.hint(words),
            None => item,
        }
    };
    named.into_iter().map(item).collect()
}

#[expect(clippy::unused_self, reason = "a menu is a method of the component it is in")]
impl Editor {
    pub(super) fn file_menu(&self) -> Menu<EditorCommand> {
        menu::file![
            separator(),
            item(EditorCommand::ShowInAtlas),
            item(EditorCommand::OpenWith),
            check_item(self.for_clients, EditorCommand::LetClients),
            submenu(t!("text-menu-window"), Editor::window_menu),
            submenu(t!("text-menu-help"), Editor::help_menu),
        ]
    }

    fn window_menu(&self) -> Menu<EditorCommand> {
        menu::window![]
    }

    fn help_menu(&self) -> Menu<EditorCommand> {
        menu::help![]
    }

    pub(super) fn edit_menu(&self) -> Menu<EditorCommand> {
        menu::edit![
            separator(),
            item(Standard::GoToLine),
            separator(),
            submenu_of![
                t!("text-menu-lines"),
                item(Standard::MoveLineUp),
                item(Standard::MoveLineDown),
                item(Standard::Duplicate),
                item(Standard::DeleteLine),
            ],
            item(Standard::ToggleComment),
            item(EditorCommand::Tidy),
            self.kind.is_json().then(|| item(EditorCommand::OneLine)),
            item(EditorCommand::CheckNow),
        ]
    }

    pub(super) fn view_menu(&self) -> Menu<EditorCommand> {
        let kept = self.kept.get();
        menu::view![
            separator(),
            check_item(self.sides() != Sides::Text, EditorCommand::ShowPage),
            separator(),
            check_item(self.has_numbers(), EditorCommand::Numbers),
            check_item(kept.wrap(self.kind), EditorCommand::Wrap),
            check_item(self.spaces, EditorCommand::Spaces),
            separator(),
            item(Standard::Fold),
            item(Standard::Unfold),
            item(Standard::FoldAll),
            item(Standard::UnfoldAll),
            separator(),
            check_item(self.only_reading, EditorCommand::OnlyReading),
            check_item(self.follow.is_some(), EditorCommand::Follow),
            check_item(self.listing, EditorCommand::Listing),
        ]
    }

    pub(super) fn kind_menu(&self) -> Menu<EditorCommand> {
        // The one that was found stands above the others with its dot.
        let said = self.kind_said.then_some(self.kind);
        let kinds = |kinds: &[Kind]| {
            let named = kinds.iter().map(|kind| (Some(*kind), kind.label()));
            let kind = |kind: Option<Kind>| EditorCommand::BeKind(kind.unwrap_or(Kind::Text));
            radio_items_of(said, named, kind)
        };
        let found = if self.kind_said {
            radio_item(false, EditorCommand::FindKind)
        } else {
            radio_items_of((), [((), self.kind_words())], |()| EditorCommand::FindKind)
                .hint(t!("text-hint-found"))
        };
        context_menu![
            found,
            separator(),
            kinds(&USUAL),
            submenu_of![t!("text-menu-more"), kinds(&OTHERS)],
            separator(),
            heading(t!("text-menu-checked-with")),
            self.has_chosen_schema().then(|| item(EditorCommand::FindSchema)),
            item(EditorCommand::ChooseSchema),
            check_item(self.unchecked, EditorCommand::Unchecked),
        ]
    }

    pub(super) fn encoding_menu(&self) -> Menu<EditorCommand> {
        let named = |names: &[&str]| -> Vec<(Code, Text)> {
            names.iter().map(|name| (Code((*name).into()), encoding_name(encoding(name)))).collect()
        };
        let form = self.form();
        let save = |names: &[&str]| {
            hinted(&Code(code(form.encoding)), named(names), EditorCommand::SaveIn, |code| {
                (code.0 == UNICODE[0]).then(|| t!("text-hint-usual"))
            })
        };
        let is_legacy = matches!(form.encoding, Encoding::Legacy(_));
        let read = |names: &[&str]| {
            let now = if is_legacy { code(form.encoding) } else { String::new() };
            hinted(&Code(now), named(names), EditorCommand::ReadAgain, |code| {
                (code.0 == LEGACY[0]).then(|| t!("text-hint-guess"))
            })
        };
        context_menu![
            heading(t!("text-menu-save-as")),
            save(&[UNICODE[0], UNICODE[2], LEGACY[0]]),
            submenu_of![t!("text-menu-more"), save(&[UNICODE[1], UNICODE[3]]), save(&LEGACY[1..]),],
            separator(),
            heading(t!("text-menu-read-again")),
            read(&LEGACY[..NEAR]),
            submenu_of![t!("text-menu-more-to-read"), read(&LEGACY[NEAR..])],
        ]
    }

    pub(super) fn ending_menu(&self) -> Menu<EditorCommand> {
        let ends = match self.form().ending {
            LineEnding::Lf => Some(Ends::Feed),
            LineEnding::CrLf => Some(Ends::Both),
            _ => None,
        };
        let is_mixed = self.form().ending == LineEnding::Mixed;
        let named =
            [(Some(Ends::Feed), t!("text-ending-lf")), (Some(Ends::Both), t!("text-ending-crlf"))];
        let ending = |ends: Option<Ends>| EditorCommand::EndLines(ends.unwrap_or(Ends::Feed));
        context_menu![
            is_mixed.then(|| {
                let (all, other) = self.endings();
                heading(t!("text-menu-ends-otherwise", other = other, all = all))
            }),
            is_mixed.then(|| heading(t!("text-menu-make-same"))),
            hinted(&ends, named, ending, |ends| match ends {
                Some(Ends::Feed) => Some(t!("text-hint-lf")),
                Some(Ends::Both) => Some(t!("text-hint-crlf")),
                None => None,
            }),
        ]
    }

    pub(super) fn indent_menu(&self) -> Menu<EditorCommand> {
        let level = match self.indent {
            Indent::Tabs => Some(Level::Tabs),
            Indent::Spaces(2) => Some(Level::Two),
            Indent::Spaces(4) => Some(Level::Four),
            Indent::Spaces(_) => None,
        };
        let levels = [
            (Some(Level::Tabs), Level::Tabs.label()),
            (Some(Level::Two), Level::Two.label()),
            (Some(Level::Four), Level::Four.label()),
        ];
        let indent = |level: Option<Level>| EditorCommand::Indent(level.unwrap_or(Level::Four));
        context_menu![
            hinted(&level, levels, indent, |choice| {
                (self.indent_found && *choice == level).then(|| t!("text-hint-found"))
            }),
            separator(),
            submenu_of![
                t!("text-menu-indent-all"),
                item(EditorCommand::IndentAllWithTabs),
                item(EditorCommand::IndentAllByTwo),
                item(EditorCommand::IndentAllByFour),
            ],
        ]
    }

    /// Whether `command` can run, and why not.
    pub(super) fn state_of(&self, command: &EditorCommand) -> CommandState {
        let unless = |refused: bool, why: fn() -> Text| {
            if refused { CommandState::unavailable(why()) } else { CommandState::available() }
        };
        match command {
            EditorCommand::ShowInAtlas | EditorCommand::OpenWith => {
                unless(self.doc.is_untitled(), || t!("text-no-file"))
            }
            EditorCommand::OnlyReading(_) => {
                unless(self.doc.is_only_read() || !self.has_text(), || t!("text-cannot-write"))
            }
            EditorCommand::ReadAgain(_) => self.may_read_again(),
            EditorCommand::Tidy if !self.is_editable() => {
                CommandState::unavailable(t!("text-cannot-write"))
            }
            EditorCommand::Tidy => {
                unless(!self.kind.tidies(), || crate::checks::said("not-tidied-kind", Vec::new()))
            }
            EditorCommand::LetClients(_) => self.may_let_clients(),
            EditorCommand::Follow(true) => self.may_follow(),
            EditorCommand::ChooseSchema | EditorCommand::Unchecked(_) => {
                if self.doc.is_untitled() {
                    CommandState::unavailable(t!("text-no-file"))
                } else {
                    unless(!self.kind.is_data(), || t!("text-no-schemas"))
                }
            }
            // Following a log puts into the text what its file has.
            EditorCommand::SaveIn(_) | EditorCommand::SaveInUnicode => {
                let is_kept = !self.has_text() || self.follow.is_some() || self.only_reading;
                unless(is_kept, || t!("text-cannot-write"))
            }
            // Undo is such an edit too.
            EditorCommand::Edit(_)
            | EditorCommand::Spell(_)
            | EditorCommand::TakeOutHidden
            | EditorCommand::OneLine
            | EditorCommand::EndLines(_)
            | EditorCommand::IndentAllWithTabs
            | EditorCommand::IndentAllByTwo
            | EditorCommand::IndentAllByFour
            | EditorCommand::Mend(_) => unless(!self.is_editable(), || t!("text-cannot-write")),
            EditorCommand::ShowSides(Sides::Text) | EditorCommand::ShowPage(false) => {
                CommandState::available()
            }
            EditorCommand::ShowPage(_) | EditorCommand::ShowSides(_) => match self.lacks_page() {
                Some(why) => CommandState::unavailable(why),
                None => unless(!self.has_text(), || t!("text-no-text")),
            },
            EditorCommand::NextInPage | EditorCommand::BackInPage => {
                unless(!self.finds_in_page(), || t!("text-page-not-looked"))
            }
            EditorCommand::Tick(..) => unless(!self.is_editable(), || t!("text-cannot-write")),
            EditorCommand::Find
            | EditorCommand::GoToLine
            | EditorCommand::CheckNow
            | EditorCommand::BeKind(_)
            | EditorCommand::FindKind => unless(!self.has_text(), || t!("text-no-text")),
            _ => CommandState::available(),
        }
    }
}
