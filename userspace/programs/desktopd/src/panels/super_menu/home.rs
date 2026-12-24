// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the Super menu shows while nothing is typed: the tiles of
//! "Pinned" over the lines of "Recent", and "All apps" by its letters.

use super::*;
use crate::look::{Way, heading, link};
use crate::super_menu::{Section, Used, UsedFile};

/// How high a tile is.
pub(super) const TILE: f64 = 87.0;

/// How high a line of "Recent" is, and of "All apps".
const RECENT: f64 = 40.0;
pub(super) const LISTED: f64 = 32.0;

/// What is between the rows of either.
pub(super) const UNDER: f64 = 2.0;

/// How large the icon of a line is.
const ICON: f64 = 22.0;

/// The room around the panel's content.
const AROUND: f64 = 12.0;

/// The head of a part of the panel: what it is called, and what goes
/// elsewhere from it.
fn head(name: Text, goes: Option<Element<SuperCommand>>) -> Element<SuperCommand> {
    row![beside(2.0), heading(name), spacer().width(Length::Fill), goes]
        .spacing(0.0)
        .align(Align::Center)
        .width(Length::Fill)
        .height(Length::Fixed(26.0))
}

/// `elements` in rows of `columns` that are as wide as each other.
fn rows(elements: Vec<Element<SuperCommand>>, columns: usize) -> Element<SuperCommand> {
    let mut elements = elements.into_iter().peekable();
    let mut rows = Vec::new();
    while elements.peek().is_some() {
        let mut row: Vec<_> = elements.by_ref().take(columns).collect();
        row.resize_with(columns, spacer);
        rows.push(row);
    }
    let rows = rows.into_iter().enumerate().map(|(at, row)| {
        let row = row.into_iter().enumerate().map(|(at, one)| one.width(Length::Fill).key(at));
        dukui::row(row).spacing(UNDER).width(Length::Fill).key(at)
    });
    dukui::col(rows).spacing(UNDER).width(Length::Fill)
}

/// The mark of an app that came since the menu last was open.
fn new() -> Element<SuperCommand> {
    link(t!("new")).style(TextStyle::caption().weight(dukui::Weight::Semibold)).into_element()
}

/// `element`, which the person drags to the pins as the app `app`. It is the
/// plate itself: a press that a plate took starts no drag of what holds it,
/// such as its context menu.
pub(super) fn carried(element: Element<SuperCommand>, app: &str) -> Element<SuperCommand> {
    drags::<SuperMenu>(
        element,
        Dragged { launcher: app.to_owned(), elevated: false, from_bar: false },
    )
}

impl SuperMenu {
    /// The button `item` at the end of a head, which says `words` and goes
    /// elsewhere.
    fn goes_on(&self, item: &Item, words: Text) -> Element<SuperCommand> {
        let inside = row![beside(4.0), link(words), beside(5.0), arrow(Way::On, Token::Link)];
        self.plate(Face::Item, item, self.name_of(item))
            .holds([inside.spacing(0.0).align(Align::Center)])
            .height(Length::Fixed(24.0))
            .id(item.clone())
    }

    /// "Pinned" and "Recent".
    pub(super) fn home(&self) -> Element<SuperCommand> {
        let model = self.menu.model();
        let mut all = model.all_button.then(|| self.goes_on(&Item::AllApps, t!("all-apps")));
        let nothing = |words: Text| {
            let words = text(words).caption().text_align(dukui::TextAlign::Center);
            row![words.into_element().width(Length::Fill)].padding(8.0).width(Length::Fill)
        };
        let mut parts = Vec::new();
        if let Some(pinned) = &model.pinned {
            let of = pinned.len();
            let tiles = pinned.iter().enumerate();
            let tiles = tiles.map(|(at, tile)| self.tile(tile, (at + 1, of))).collect();
            let part = col![
                head(t!("pinned"), all.take()),
                pinned.is_empty().then(|| nothing(t!("pinned-empty"))),
                rows(tiles, self.menu.size().columns),
            ];
            let part = takes(part.spacing(4.0), move |app| SuperCommand::Drop(app, of));
            parts.push(part.width(Length::Fill));
        }
        if let Some(recent) = &model.recent {
            let more =
                model.has_recent_files().then(|| self.goes_on(&Item::MoreRecent, t!("more")));
            parts.push(head(t!("recent"), all.take().or(more)));
            if recent.is_empty() {
                parts.push(nothing(t!("recent-empty")));
            }
            let lines = recent.iter().enumerate().map(|(at, used)| {
                let place = (at + 1, recent.len());
                match used {
                    Used::App(tile) => self.recent(tile, place),
                    Used::File(file) => self.recent_file(file, place),
                }
            });
            parts.push(rows(lines.collect(), self.menu.size().list_columns));
        }
        let parts = parts.into_iter().enumerate().map(|(at, part)| part.key(at));
        scroll(dukui::col(parts).spacing(4.0).padding(AROUND).width(Length::Fill)).into_element()
    }

    /// A pinned app: its icon over its name.
    fn tile(&self, tile: &Tile, place: (usize, usize)) -> Element<SuperCommand> {
        let desk = self.desk.get();
        let item = Item::App(tile.app.clone());
        let name = text(Text::data(&tile.name))
            .style(TextStyle::body().size(12.0))
            // The word "New" takes the second line.
            .max_lines(if tile.new { 1 } else { 2 })
            .text_align(dukui::TextAlign::Center);
        let inside = col![
            spacer().height(Length::Fixed(9.0)),
            super::super::app_icon(&desk, Some(&tile.app), Side::Tile, Side::Tile.points()),
            spacer().height(Length::Fixed(5.0)),
            name,
            tile.new.then(new),
        ];
        let inside = inside.spacing(0.0).align(Align::Center);
        let menu = menus::app(&tile.app, desk.apps(), desk.settings(), desk.rules());
        let element = self
            .opener(Face::Item, &item, self.tile_name(tile, false), place)
            .holds([inside.width(Length::Fill).height(Length::Fill)])
            .height(Length::Fixed(TILE));
        let element = carried(element, &tile.app).context_menu(self.menu_of(menu)).id(item);
        let at = place.0 - 1;
        let (app, about) = (tile.app.clone(), (tile.app.as_str(), Text::data(&tile.name)));
        takes_files::<SuperMenu>(element, &self.files.get(), about, move |landed| match landed {
            Landed::App(app) => SuperCommand::Drop(app, at),
            Landed::Files(paths) => SuperCommand::Files(app.clone(), paths),
        })
    }

    /// An app that was open not long ago, with when that was.
    fn recent(&self, tile: &Tile, place: (usize, usize)) -> Element<SuperCommand> {
        let desk = self.desk.get();
        let when = tile.last.map(|last| format::relative(from_seconds(last), self.now));
        let when = when.map(|when| text(when).caption());
        let name = text(Text::data(&tile.name)).single_line();
        let menu = menus::recent(&tile.app, desk.apps(), desk.settings());
        let words = col![name, when].spacing(0.0).width(Length::Fill);
        self.line(&Item::Recent(tile.app.clone()), tile, words, RECENT, menu, place)
    }

    /// What the reader calls the file at `path` in "Recent": with when it was
    /// used.
    pub(super) fn recent_file_name(&self, path: &str) -> Text {
        let used = self.menu.model().recent.iter().flatten().find_map(|used| match used {
            Used::File(file) if file.path == path => Some(file.at),
            _ => None,
        });
        match (self.file(path), used) {
            (Some((item, _)), Some(at)) => {
                let when = format::relative(from_seconds(at), self.now);
                t!("file-recent", file = self.file_name(&item), when = when)
            }
            _ => Text::data(path),
        }
    }

    /// A file that was used not long ago, with when that was.
    fn recent_file(&self, file: &UsedFile, place: (usize, usize)) -> Element<SuperCommand> {
        let Some((found, _)) = self.file(&file.path) else { return Element::empty() };
        let item = Item::RecentFile(file.path.clone());
        let when = format::relative(from_seconds(file.at), self.now);
        let name = text(self.file_name(&found)).single_line();
        let words = col![name, text(when).caption()].spacing(0.0).width(Length::Fill);
        let icon = icon::decorative(self.file_icon(&found));
        let icon = icon.width(Length::Fixed(ICON)).height(Length::Fixed(ICON));
        let inside = row![beside(7.0), icon, beside(9.0), words, beside(7.0)];
        self.plate(Face::Item, &item, self.name_of(&item))
            .item(self.has_chosen(&item), place)
            .holds([inside.spacing(0.0).align(Align::Center).width(Length::Fill)])
            .height(Length::Fixed(RECENT))
            .context_menu(self.file_menu(&file.path))
            .id(item)
    }

    /// The line of `tile` in a list of apps: its icon beside `words`.
    fn line(
        &self,
        item: &Item,
        tile: &Tile,
        words: Element<SuperCommand>,
        height: f64,
        menu: Vec<Entry>,
        place: (usize, usize),
    ) -> Element<SuperCommand> {
        let (app, recent) = (tile.app.as_str(), matches!(item, Item::Recent(_)));
        let icon = super::super::app_icon(&self.desk.get(), Some(app), Side::Bar, ICON);
        let inside = row![beside(7.0), icon, beside(9.0), words, beside(7.0)];
        let element = self
            .opener(Face::Item, item, self.tile_name(tile, recent), place)
            .holds([inside.spacing(0.0).align(Align::Center).width(Length::Fill)])
            .height(Length::Fixed(height));
        carried(element, app).context_menu(self.menu_of(menu)).id(item.clone())
    }

    /// Every app, by its letter, under the letters to jump by.
    pub(super) fn all(&self) -> Element<SuperCommand> {
        let model = self.menu.model();
        let back = (!model.list_only).then(|| self.back());
        let letters = model.all.iter().map(|section| {
            let letter = section.letter;
            let name = text(Text::data(&letter.to_string()))
                .style(TextStyle::caption().weight(dukui::Weight::Semibold));
            plate(
                Face::Item,
                t!("jump-to", letter = letter.to_string()),
                SuperCommand::Jump(letter),
            )
            .reached(false)
            .holds([name.into_element()])
            .width(Length::Fixed(19.0))
            .height(Length::Fixed(19.0))
            .key(letter)
        });
        let of = model.all.iter().map(|section| section.apps.len()).sum();
        let mut at = 0;
        let sections: Vec<_> = model
            .all
            .iter()
            .flat_map(|section| {
                let before = at;
                at += section.apps.len();
                self.section(section, before, of)
            })
            .collect();
        let above = spacer().height(Length::Fixed(AROUND));
        let top = col![above, head(t!("all-apps"), back), wrap(letters).spacing(1.0)].spacing(0.0);
        let list = dukui::col(sections).spacing(0.0).width(Length::Fill);
        let list = col![list, spacer().height(Length::Fixed(6.0))].spacing(0.0);
        col![
            row![beside(AROUND), top.width(Length::Fill), beside(AROUND)].spacing(0.0),
            scroll(row![beside(AROUND), list.width(Length::Fill), beside(AROUND)].spacing(0.0))
                .into_element()
                .height(Length::Fill),
        ]
        .spacing(4.0)
    }

    /// The letter of `section` over its apps, which come after `before` of
    /// all `of`.
    fn section(&self, section: &Section, before: usize, of: usize) -> [Element<SuperCommand>; 2] {
        let desk = self.desk.get();
        let letter = text(Text::data(&section.letter.to_string())).category();
        let lines = section.apps.iter().zip(before + 1..).map(|(tile, at)| {
            let name =
                text(Text::data(&tile.name)).single_line().into_element().width(Length::Fill);
            let words = row![name, tile.new.then(new)].spacing(6.0).width(Length::Fill);
            let menu = menus::app(&tile.app, desk.apps(), desk.settings(), desk.rules());
            self.line(&Item::App(tile.app.clone()), tile, words, LISTED, menu, (at, of))
        });
        let lines = rows(lines.collect(), self.menu.size().list_columns);
        let letter = row![beside(7.0), letter].spacing(0.0).height(Length::Fixed(22.0));
        [letter.key((section.letter, 0)), lines.key((section.letter, 1))]
    }

    /// The way back from "All apps" and "App details", which is also the
    /// way to the pins for an app that is dragged.
    pub(super) fn back(&self) -> Element<SuperCommand> {
        let inside = row![beside(4.0), link(t!("back")), beside(4.0)].spacing(0.0);
        let element = self
            .plate(Face::Item, &Item::Back, t!("back"))
            .holds([inside])
            .height(Length::Fixed(24.0))
            .id(Item::Back);
        let last = self.menu.model().pinned.as_ref().map_or(0, Vec::len);
        takes(element, move |app| SuperCommand::Drop(app, last))
    }
}
