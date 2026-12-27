// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the sheet for the names of several files shows: the three ways and
//! their fields, and each old name beside the new one.

use dukui::TextStyle;
use dukui::format;
use dukui::icon;
use dukui::prelude::*;
use dukui::style::Token;
use file_kit::kinds;
use file_kit::naming::{self, wrong};

use super::rules::{self, Given, RenameWay, Wrong};
use super::{Field, OnNames, RenameMany, SHOWN};
use crate::commands::AtlasCommand;
use crate::look::{Ground, Sign, ground, sign, sized};
use crate::window::{Atlas, Sheet};

/// How wide the sheet is: two names stand beside each other in it.
const WIDTH: f64 = 526.0;
/// How wide the words before a field are at least, so that the fields begin
/// under each other.
const LABEL: f64 = 90.0;
/// How high one row of the list is, its icon, and the number's field.
const ROW: f64 = 27.0;
const ICON: f64 = 20.0;
const START: f64 = 90.0;
/// How far the list is from the edge of its frame.
const EDGE: f64 = 1.0;
/// The room in which the first number stands beside the pattern, whose field
/// would be too short for a name in less.
const WIDE: f64 = 400.0;

/// `words` in the color of what is wrong.
fn red(words: Text, style: TextStyle) -> Element<AtlasCommand> {
    text(words).style(style).color(Token::Bad).into_element()
}

fn said(said: OnNames) -> AtlasCommand {
    AtlasCommand::Names(said)
}

/// A field for words, with its words before it.
fn field(label: Text, value: &str, which: Field) -> Element<AtlasCommand> {
    let typed = move |text| said(OnNames::Typed(which, text));
    let field = text_field(value, typed)
        .on_submit(said(OnNames::Done(0)))
        .into_element()
        .accessible_name(label.clone())
        .width(Length::Fill);
    let field = match which {
        Field::With => field,
        _ => field.id(RenameMany::FIELD),
    };
    row![text(label).into_element().min_width(LABEL), field]
        .spacing(Space::Related)
        .align(Align::Center)
}

/// Why a file cannot get the name made for it, in words.
fn why(given: &Given, sheet: &RenameMany) -> Option<Text> {
    Some(match given.wrong? {
        Wrong::Refused(_) => wrong(&given.name, sheet.drive)?,
        Wrong::Twice => t!("atlas-names-twice"),
        Wrong::Taken => naming::is_there(false),
        Wrong::NoDay => t!("atlas-names-no-day"),
    })
}

impl RenameMany {
    /// The sheet's window.
    #[must_use]
    pub fn dialog(&self) -> Dialog<AtlasCommand> {
        let count = self.items.len();
        let way = choice(self.recipe.way, |way| said(OnNames::Way(way))).segmented();
        let changed = self.preview.changed;
        let below = if self.preview.wrong == 0 {
            text(t!("atlas-names-one-undo")).caption().into_element()
        } else {
            red(t!("atlas-names-bad", count = self.preview.wrong), TextStyle::caption())
        };
        let content = col![
            text(t!("atlas-names-title", count = count)).heading(),
            way,
            self.fields(),
            ground(Ground::Card { chosen: false }, self.list().padding(EDGE)),
            below,
        ]
        .spacing(Space::Related);
        dialog(content)
            .width(WIDTH)
            .button(said(OnNames::Done(changed)))
            .on_cancel(said(OnNames::Leave))
    }

    /// The fields of the way that is chosen.
    fn fields(&self) -> Element<AtlasCommand> {
        let recipe = &self.recipe;
        match recipe.way {
            RenameWay::Replace => col![
                field(t!("atlas-names-find"), &recipe.find, Field::Find),
                field(t!("atlas-names-with"), &recipe.with, Field::With),
            ],
            RenameWay::Add => {
                let side = choice(recipe.side, |side| said(OnNames::Side(side)));
                col![field(t!("atlas-names-added"), &recipe.added, Field::Added), side,]
            }
            RenameWay::Number => responsive(Atlas::numbering),
        }
        .spacing(Space::Related)
    }

    fn numbering(&self, is_wide: bool) -> Element<AtlasCommand> {
        let start = number_field(self.recipe.start, |start| said(OnNames::Start(start)))
            .into_element()
            .accessible_name(t!("atlas-names-start"))
            .width(Length::Fixed(START));
        let pattern = field(t!("atlas-names-pattern"), &self.recipe.pattern, Field::Pattern)
            .width(Length::Fill);
        let words = text(t!("atlas-names-start")).into_element();
        let words = if is_wide { words } else { words.min_width(LABEL) };
        let start = row![words, start].spacing(Space::Related).align(Align::Center);
        let insert = |token| button(said(OnNames::Insert(token))).into_element();
        let tokens = wrap![insert(rules::NUMBER), insert(rules::DAY), insert(rules::OLD),]
            .spacing(Space::Related);
        let under = row![row![].min_width(LABEL), tokens].spacing(Space::Related);
        let fields = if is_wide {
            col![row![pattern, start].spacing(Space::Related).align(Align::Center), under]
        } else {
            col![pattern, under, start]
        };
        fields.spacing(Space::Related)
    }

    /// The old and the new names, a row for each file.
    fn list(&self) -> Element<AtlasCommand> {
        let rows = self.order.len().min(SHOWN);
        let height = ROW * rows as f64 + 2.0 * EDGE;
        list(Atlas::name_rows, |atlas: &Atlas, &at| atlas.name_row(at))
            .row_name(|atlas, &at| atlas.name_row_words(at))
            .version(self.shown)
            .ruled()
            .into_element()
            .accessible_name(t!("atlas-names-list"))
            .height(Length::Fixed(height))
    }
}

impl Atlas {
    fn numbering(&self, room: dukui::Room) -> Element<AtlasCommand> {
        let is_wide = room.width() >= WIDE;
        self.renaming().map_or_else(Element::empty, |sheet| sheet.numbering(is_wide))
    }

    fn renaming(&self) -> Option<&RenameMany> {
        match &self.sheet {
            Some(Sheet::Rename(sheet)) => Some(sheet),
            _ => None,
        }
    }

    fn name_rows(&self) -> &[usize] {
        self.renaming().map_or(&[], |sheet| &sheet.order)
    }

    /// What a reader says of a row, and why the name cannot be given.
    fn name_row_words(&self, at: usize) -> Text {
        let Some((sheet, item, given)) = self.name_at(at) else { return Text::verbatim("") };
        let from = format::file_name(&item.name).into_owned();
        let to = format::file_name(&given.name).into_owned();
        match why(given, sheet) {
            Some(why) => t!("atlas-names-row-wrong", from = from, to = to, why = why),
            None => t!("atlas-names-row", from = from, to = to),
        }
    }

    fn name_at(&self, at: usize) -> Option<(&RenameMany, &file_kit::list::Item, &Given)> {
        let sheet = self.renaming()?;
        Some((sheet, sheet.items.get(at)?, sheet.preview.given.get(at)?))
    }

    fn name_row(&self, at: usize) -> Element<AtlasCommand> {
        let Some((sheet, item, given)) = self.name_at(at) else { return row![] };
        let picture = sized(icon::decorative(kinds::icon(item)), ICON);
        let old = text(Text::data(&format::file_name(&item.name))).caption().single_line();
        let new = Text::data(&format::file_name(&given.name));
        let why = why(given, sheet);
        let new = match why {
            Some(_) => red(new, TextStyle::body()),
            None => text(new).single_line().into_element(),
        };
        let names = row![
            picture,
            old.into_element().width(Length::Fill),
            sign(Sign::Beneath, 8.0, Token::Muted),
            new.width(Length::Fill),
        ]
        .spacing(Space::Related)
        .align(Align::Center);
        let Some(why) = why else {
            return names.min_height(ROW).padding(Inset::default().horizontal(8.0));
        };
        // The reason has the width of the whole row, close under its names.
        let under = row![row![].width(Length::Fixed(ICON)), red(why, TextStyle::caption())]
            .spacing(Space::Related);
        col![names, under].spacing(Space::Tight).padding(Inset::vertical(6.0).horizontal(8.0))
    }
}
