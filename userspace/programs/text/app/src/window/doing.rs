// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each command does, or the method that does it.

use dukui::clipboard::ClipboardData;
use dukui::document::Encoding;
use dukui::prelude::*;
use file_kit::menus::Does;

use super::{Editor, EditorCommand, TEXT};
use crate::content::Holds;
use crate::file::{self, Form};
use crate::kept::KeptCommand;
use crate::page::Sides;
use crate::schemas::Held;
use crate::sizes::Part;

impl Editor {
    /// Does `command`.
    pub(super) fn does(&mut self, command: EditorCommand, cx: &mut Cx<Editor>) {
        match command {
            EditorCommand::Opened => self.opened(cx),
            EditorCommand::Replaced(change) => self.replaced(change, cx),
            EditorCommand::Stands => self.stands(cx),
            EditorCommand::BringBack(files) => {
                let gives_way = !files.is_empty() && self.is_blank();
                for file in files {
                    cx.open_document(file);
                }
                if gives_way {
                    cx.close_window();
                }
            }
            EditorCommand::Came(read) => self.came(read.into_inner(), cx),
            EditorCommand::Dismiss => {
                self.asks_why = false;
                if self.doc.get().holds != Holds::Text {
                    // Without a part to show there is no text to stay with.
                    cx.close_window();
                }
            }
            EditorCommand::ShowInAtlas => self.ask_atlas(&Does::OpenItsFolder, cx),
            EditorCommand::OpenWith => self.ask_atlas(&Does::OpenWithOther, cx),
            EditorCommand::OpenAnyway => self.open_anyway(cx),
            EditorCommand::SaveIn(code) => {
                self.spell(Form { encoding: file::encoding(&code.0), ..self.form() }, cx);
            }
            EditorCommand::Spell(form) => self.spell(form, cx),
            EditorCommand::SaveInUnicode => {
                self.spell(Form { encoding: Encoding::Utf8, ..self.form() }, cx);
                self.doc.save(cx);
            }
            EditorCommand::ReadEnd => self.open_part(Part::End, cx),
            EditorCommand::ReadBeginning => self.open_part(Part::Beginning, cx),
            EditorCommand::ReadAll => self.open_part(Part::All, cx),
            EditorCommand::Reached(reach) => {
                self.is_reached = reach.is_reached;
                self.leads_to_secret = reach.is_secret;
            }
            EditorCommand::LetClients(may) => self.for_clients = may,
            EditorCommand::WhySecret => self.asks_why = true,
            EditorCommand::ReadAgain(code) => self.read_again(file::encoding(&code.0), cx),
            EditorCommand::Papers(_) => {
                let order = self.papers.get().order_for(self.id);
                if let Some(order) = order {
                    self.ordered(order, cx);
                }
            }

            EditorCommand::Find => self.look(cx),
            EditorCommand::NextInPage => self.go_on(false),
            EditorCommand::BackInPage => self.go_on(true),
            EditorCommand::EndLooking => self.end_looking(cx),
            EditorCommand::LookFor(words) => self.look_for(words),
            EditorCommand::ShowSides(sides) => self.show(sides, cx),
            EditorCommand::ShowPage(shown) => {
                self.show(if shown { Sides::Both } else { Sides::Text }, cx);
            }
            EditorCommand::CountWords => self.count_words(cx),
            EditorCommand::WordsCounted(counted) => self.counted = Some(counted.into_inner()),
            EditorCommand::ReadPage => self.read_page(cx),
            EditorCommand::PageRead(read) => self.page_read(read.into_inner(), cx),
            EditorCommand::PageScrolled(part) => self.page_scrolled(part),
            EditorCommand::Tick(task, ticked) => self.tick(task, ticked, cx),
            EditorCommand::OpenBeside(file) => Editor::open_beside(file, cx),
            EditorCommand::Beside(file, true) => cx.open_document(file),
            EditorCommand::Beside(file, false) => {
                cx.show_note(t!("text-page-no-file", name = file.name()));
            }
            EditorCommand::Numbers(shown) => {
                cx.send(&self.kept, KeptCommand::Numbers(self.kind, shown));
            }
            EditorCommand::Wrap(wrap) => {
                cx.send(&self.kept, KeptCommand::Wrap(self.kind, wrap));
            }
            EditorCommand::Spaces(shown) => self.spaces = shown,
            EditorCommand::OnlyReading(only) => self.only_reading = only,
            EditorCommand::Larger => self.zoom += 1,
            EditorCommand::Smaller => self.zoom -= 1,
            EditorCommand::UsualSize => self.zoom = 0,

            EditorCommand::Follow(follows) => self.follow(follows, cx),
            EditorCommand::ToEnd => self.at_end(true),
            EditorCommand::AtEnd(is_at_end) => self.at_end(is_at_end),
            EditorCommand::LookForMore => self.look_for_more(cx),
            EditorCommand::Added(found) => self.added(found.into_inner(), cx),
            EditorCommand::ColorIt => {
                if let Some(colors) = &mut self.colors {
                    colors.color_large(&self.doc.get().text);
                }
            }

            EditorCommand::BeKind(kind) => self.say_kind(Some(kind), cx),
            EditorCommand::FindKind => self.say_kind(None, cx),
            EditorCommand::Indent(indent) => {
                self.indent = indent.into();
                self.indent_found = false;
            }

            EditorCommand::ChooseSchema => Editor::choose_schema(cx),
            EditorCommand::SchemaChosen(file) => {
                if let Some(file) = file {
                    self.hold_to(Some(file.keep()), cx);
                }
            }
            EditorCommand::FindSchema => self.hold_to(None, cx),
            EditorCommand::SchemaCame(schema) => self.schema_came(schema.into_inner()),
            EditorCommand::Unchecked(unchecked) => {
                self.unchecked = unchecked;
                self.checks.clear();
                self.say(|said| said.unchecked = unchecked, cx);
            }
            EditorCommand::CopyAddress => {
                if let Held::Web(address) = &self.schema {
                    cx.copy(ClipboardData::text(address.clone()));
                }
            }

            EditorCommand::Tidy => self.tidy(cx),
            EditorCommand::TidyInNewTab => self.tidy_in_new_tab(cx),
            EditorCommand::OneLine => self.one_line(cx),
            EditorCommand::EndLines(ends) => self.end_lines(ends.into(), cx),
            EditorCommand::GoToLine => {
                self.needs_text(cx);
                cx.focus(TEXT);
                cx.run_standard(Standard::GoToLine);
            }
            EditorCommand::IndentAllWithTabs => self.indent_all(Indent::Tabs, cx),
            EditorCommand::IndentAllByTwo => self.indent_all(Indent::Spaces(2), cx),
            EditorCommand::IndentAllByFour => self.indent_all(Indent::Spaces(4), cx),
            EditorCommand::Edit(edit) => self.edit(edit, cx),
            EditorCommand::Selected(range) => self.selected(range),
            EditorCommand::Scrolled(line) => {
                self.line = line;
                if let Some(colors) = &mut self.colors {
                    colors.show(line, &self.doc.get().text);
                }
            }
            EditorCommand::GoTo(range) => self.reveal(range, cx),
            EditorCommand::ShowHidden => {
                let place = self.checks.first_hidden(&self.doc.get().text);
                if let Some(place) = place {
                    self.reveal(place, cx);
                }
            }
            EditorCommand::TakeOutHidden => {
                let edit = self.checks.without_hidden(&self.doc.get().text);
                if let Some(edit) = edit {
                    self.edit(edit, cx);
                }
            }
            EditorCommand::GoToLetter => {
                let lacking = self.doc.get().lacking();
                if let Some(letter) = lacking {
                    self.reveal(letter, cx);
                }
            }
            EditorCommand::Colored => {
                if let Some(colors) = &mut self.colors {
                    colors.look(&self.doc.get().text);
                }
            }

            EditorCommand::Check => self.check(cx),
            EditorCommand::CheckNow => {
                self.check_asked = true;
                self.check(cx);
            }
            EditorCommand::HideList => self.listing = false,
            EditorCommand::Checked(checked) => self.checked(checked.into_inner(), cx),
            EditorCommand::ShowHeld => self.checks.show_held(&self.doc.get().text),
            EditorCommand::Mend(at) => self.mend(at, cx),
            EditorCommand::Listing(shown) => self.listing = shown,
            EditorCommand::PrefsChanged => {
                if !self.is_checked_by_itself() {
                    self.checks.end();
                }
            }
        }
    }
}
