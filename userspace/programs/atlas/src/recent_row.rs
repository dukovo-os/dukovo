// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The row above the home folder: the files that were opened last, from any
//! folder. It is a way to them and no part of the folder: what is chosen in
//! it is not what the keys and the command bar work with.

use std::sync::Arc;

use dukui::format::{self, Width};
use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::Token;
use dukui::{GridColumns, Keys, Selecting, SelectionChange, TextAlign, Weight};
use file_kit::list::{Item, News};
use file_kit::menus::{Around, Does};
use file_kit::names::{self, Name};
use file_kit::order::{Groups, Order};
use file_kit::pictures::Wanted;
use file_kit::places::Where;
use file_kit::views::View;

use crate::commands::{About, AtlasCommand};
use crate::kept::KeptCommand;
use crate::listed::Listed;
use crate::look::{Face, Ground, Inset, Sign, ground, high_as, press, sign, toned};
use crate::pane::{Pane, PaneId, With};
use crate::preview::Preview;
use crate::views::cells;
use crate::window::Atlas;
use crate::{parts, words};

/// The most files it has.
const MOST: u8 = 6;
/// The least room for one of them, and how large its picture is, in points.
const FILE: f64 = 112.0;
const PICTURE: f64 = 40.0;
/// How far the files are from the edges of the row.
const EDGE: f64 = 8.0;

/// What is said in the row.
#[derive(Clone, Debug, PartialEq)]
pub enum OnLately {
    /// Its reader found something.
    News(News),
    /// Another file was chosen.
    Select(SelectionChange<Name>),
    /// A file was opened.
    Open(Name),
    /// The row is not to show.
    Hide,
}

/// The name of the row's files in the window, for the pane they are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RowOf(PaneId);

/// The row over the files of `pane`, if it has one.
pub fn recent_row(atlas: &Atlas, pane: &Pane) -> Option<Element<AtlasCommand>> {
    let first = atlas.last_opened(1).first().filter(|_| atlas.has_row(pane)).cloned()?;
    let id = pane.id();
    let words = t!("atlas-recent-row");
    let title =
        toned(words.clone(), TextStyle::body().weight(Weight::Semibold), Token::Instruction);
    let hide = press(Face::Sign, t!("atlas-recent-row-hide"), AtlasCommand::Lately(OnLately::Hide));
    let hide = hide.holds(Inset::of(4.0, 4.0).around(sign(Sign::Cross, 8.0, Token::Muted)));
    let head = row![title.width(Length::Fill), hide].align(Align::Center);
    let files = responsive(move |atlas: &Atlas, room: Room| files(atlas, id, room.width()));
    let inset = Inset { top: 6.0, end: 10.0, bottom: 0.0, start: 14.0 };
    let one = Inset::of(EDGE, EDGE).around(file(atlas, &first));
    let files = high_as(one, files.accessible_name(words));
    let row = col![inset.around(head), files].spacing(0.0);
    Some(ground(Ground::Head, row))
}

/// As many of the files as have room side by side in a row `width` wide.
fn files(atlas: &Atlas, id: PaneId, width: f64) -> Element<AtlasCommand> {
    let Some(lately) = &atlas.lately else { return Element::empty() };
    let list = lately.id();
    let has_room = |count: &u8| f64::from(*count) * FILE + 2.0 * EDGE <= width;
    let across = (1..=MOST).rev().find(has_room).unwrap_or(1);
    let one_press = atlas.common.get().one_press();
    grid_list(move |atlas: &Atlas| atlas.last_opened(across), file)
        .columns(GridColumns::Count(across.into()))
        .gap(0.0)
        .single()
        .selection(&lately.chosen, |change| AtlasCommand::Lately(OnLately::Select(change)))
        .selecting(Selecting::new().one_press(one_press))
        .on_activate(|key| AtlasCommand::Lately(OnLately::Open(key)))
        .row_name(|atlas: &Atlas, key: &Name| {
            atlas.recent_file(key).map_or_else(words::none, |(_, item)| Text::data(&item.name))
        })
        .drag(move |atlas: &Atlas, keys: &Keys<Name>| parts::carried(atlas, list, keys))
        .drag_preview(move |atlas: &Atlas, keys: &Keys<Name>| {
            parts::drag_preview(atlas, list, keys)
        })
        .inset(EDGE)
        .id(RowOf(id))
        .context_menu(Atlas::recent_menu)
}

/// The file `key`: its picture, its name, and the day it was opened on.
fn file(atlas: &Atlas, key: &Name) -> Element<AtlasCommand> {
    let Some((list, item)) = atlas.recent_file(key) else { return Element::empty() };
    let name = text(cells::name_of(atlas, list.id(), item)).single_line();
    let file = col![
        cells::icon_of(atlas, list.id(), item, PICTURE),
        name.text_align(TextAlign::Center),
        item.opened.map(|at| text(day(names::instant(at), atlas.now)).caption().single_line()),
    ];
    let file = file.spacing(2.0).align(Align::Center);
    let file = Inset { top: 4.0, end: 4.0, bottom: 4.0, start: 4.0 }.around(file);
    file.tooltip(cells::tip(atlas, list.id(), item))
}

/// The day of `at` as short as `now` lets it be: "Today", "Sunday",
/// "December 2".
fn day(at: DateTime, now: DateTime) -> Text {
    match at.date().days_until(now.date()) {
        2..7 => format::weekday(at.date().weekday(), Width::Long),
        _ => names::day(at.date(), now.date()),
    }
}

impl Atlas {
    /// Whether the row shows over the files of `pane`, if it has some.
    fn has_row(&self, pane: &Pane) -> bool {
        let common = self.common.get();
        let is_home = matches!(pane.place(), Where::Folder(path) if path == common.places().home());
        is_home && self.chooser.is_none() && self.kept.get().home_row && common.lists_recent()
    }

    /// Reads which files were opened last, once a home folder is to have
    /// them over it. The list stays from then on, so that the row is there
    /// with the folder when somebody comes back to it.
    pub(crate) fn follow_lately(&mut self) {
        if self.lately.is_some() || !self.halves().iter().any(|pane| self.has_row(pane)) {
            return;
        }
        let mut lately = Listed::unread(Where::Recent);
        let common = self.common.get();
        // Whatever order the page of the recent files has.
        let order = Order { groups: Groups::No, ..Order::LAST_OPENED };
        let view = View { order, ..common.view(&Where::Recent) };
        let with = With { common: &common, hidden: true, now: self.now, chooser: None };
        lately.read(&view, false, with);
        drop(common);
        self.lately = Some(lately);
    }

    /// The files opened last, at most `most`.
    fn last_opened(&self, most: u8) -> Keys<Name> {
        let keys = self.lately.as_ref().map_or_default(Listed::keys);
        keys.iter().take(most.into()).cloned().collect()
    }

    /// The pictures of the files in the row, while it shows.
    pub(crate) fn wanted_in_row(&self) -> Vec<Wanted> {
        if !self.halves().iter().any(|pane| self.has_row(pane)) {
            return Vec::new();
        }
        let keys = self.last_opened(MOST);
        let wanted = |key| {
            let (list, item) = self.recent_file(key)?;
            Wanted::of(item, list.folder_of(item)?, PICTURE, false)
        };
        keys.iter().filter_map(wanted).collect()
    }

    /// The recent file `key` and the list that has it.
    fn recent_file(&self, key: &Name) -> Option<(&Listed, &Arc<Item>)> {
        let lately = self.lately.as_ref()?;
        Some((lately, lately.get(key)?))
    }

    /// The menu of the file that is chosen in the row.
    fn recent_menu(&self) -> ContextMenu<AtlasCommand> {
        let chosen = self.lately.as_ref().map_or_default(Listed::chosen_items);
        let [item] = &chosen[..] else { return dukui::menu::Menu::untitled(|_| {}) };
        let (common, view) = (self.common.get(), self.used().view());
        let around = Around::new(common.places(), &Where::Recent, view);
        let menu = Around { chosen: &chosen, ..around }.recent_row();
        self.context(&common, menu, &About::Lately(Arc::clone(&item.key)))
    }

    /// Something was said in the row.
    pub(crate) fn on_lately(&mut self, said: OnLately, cx: &mut Cx<Atlas>) {
        match said {
            OnLately::News(news) => {
                if let Some(lately) = &mut self.lately {
                    lately.hear(news, cx);
                }
            }
            OnLately::Select(change) => {
                if let Some(lately) = &mut self.lately {
                    lately.chosen.apply(change);
                }
            }
            OnLately::Open(key) => self.act_lately(&Does::Open, &key, cx),
            OnLately::Hide => {
                cx.send(&self.kept, KeptCommand::HomeRow(false));
            }
        }
    }

    /// Does `does` with the file `key` of the row, which is named by its
    /// path.
    pub(crate) fn act_lately(&mut self, does: &Does, key: &Name, cx: &mut Cx<Atlas>) {
        let path = key.to_string();
        match does {
            Does::Open => {
                let Some(item) = self.recent_file(key).map(|(_, item)| Arc::clone(item)) else {
                    return;
                };
                if self.common.get().openers().is_looked_into(item.kind) {
                    let preview = Preview::new(self.common.clone(), None, vec![item], 0);
                    cx.open_window(preview.window());
                } else {
                    self.hand_over(vec![path], None, cx);
                }
            }
            Does::OpenItsFolder => self.show_in_folder(&path, cx),
            Does::TakeOffList => self.forget(vec![path], cx),
            Does::Properties => self.properties(&About::Lately(Arc::clone(key)), cx),
            // The menu of the row has nothing else.
            _ => {}
        }
    }
}
