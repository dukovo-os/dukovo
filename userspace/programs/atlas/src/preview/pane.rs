// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The preview in a window of files, of the file that is chosen there: in a
//! pane at its side, or in the last of the columns. It has what is inside
//! the file over its name and its facts.
//!
//! The window of a preview has its files opened by the window of files too,
//! whose questions these are.

use std::sync::Arc;

use dukui::layout::Size;
use dukui::prelude::*;
use dukui::{TextAlign, icon};
use file_kit::kinds;
use file_kit::list::Item;
use file_kit::menus::Does;
use file_kit::names::Name;
use file_kit::order::Column;
use file_kit::pictures::print;
use file_kit::places::Where;
use file_work::apps::With;
use settings_file::files::Look;

use super::parts::{self, quiet, strong};
use super::peek::{OnPeek, Peek, Peeks, Seen, Subject};
use super::window::{From, Preview};
use crate::commands::AtlasCommand;
use crate::inside;
use crate::listed::ListId;
use crate::look::{Ground, ground, sized};
use crate::views::cells;
use crate::window::Atlas;
use crate::words;

/// The longer side of the pictures of the pane, in pixels: enough for one of
/// twice its width, on a screen with two for each point.
pub(crate) const SIDE: u32 = 1024;
/// How large the icon is of what has no picture, in points.
const ICON: f64 = 96.0;
/// How far what is in the pane stays from its edges, in points.
const INSET: f64 = 11.0;
/// How much of the pane a picture takes at the most, so that its name and
/// its facts are there without a turn of the wheel.
const SHARE: f64 = 0.6;

/// What the window of a preview asks of the one it was opened from.
#[derive(Clone, Debug, PartialEq)]
pub enum OnPreview {
    /// It went to this file of this list.
    Went(ListId, Name),
    /// This is to be done with the file, which is at this path.
    Does(Box<Does>, Arc<Item>, String),
}

/// The pane at the side: a look into the file that is chosen.
pub fn pane(atlas: &Atlas) -> Element<AtlasCommand> {
    let chosen = atlas.used().chosen_items();
    let content = match &chosen[..] {
        [item] => about(atlas.used().list(), item),
        _ => {
            let words = text(t!("atlas-preview-choose")).caption().text_align(TextAlign::Center);
            stack![words.center()].width(Length::Fill).height(Length::Fill)
        }
    };
    let content = content.padding(INSET).height(Length::Fill);
    ground(Ground::Side, content).height(Length::Fill).accessible_name(t!("atlas-preview"))
}

/// What the file `item` of the list `list` is, with what is inside it.
pub fn about(list: ListId, item: &Arc<Item>) -> Element<AtlasCommand> {
    let item = Arc::clone(item);
    responsive(move |atlas: &Atlas, room| within(atlas, list, &item, room.size()))
        .height(Length::Fill)
}

fn within(atlas: &Atlas, list: ListId, item: &Arc<Item>, room: Size) -> Element<AtlasCommand> {
    let name = cells::name_of(atlas, list, item);
    // The other of two folders side by side has a file chosen as well.
    let peek = Some(&atlas.peek)
        .filter(|peek| peek.subject().is_some_and(|subject| Arc::ptr_eq(&subject.item, item)));
    let units = atlas.common.get().units();
    let whole = peek.and_then(|peek| {
        let text = parts::text_of::<Atlas>(peek, name.clone(), None);
        text.or_else(|| parts::holds::<Atlas>(peek, name.clone(), atlas.now, units))
    });
    let fills = whole.is_some();
    let shown = match whole {
        Some(whole) => ground(Ground::Frame, whole).height(Length::Fill),
        None => picture(atlas, list, item, peek, room),
    };
    let about = col![strong(name), col(said(atlas, item, peek)).spacing(Space::Tight)];
    let about = col![about.spacing(Space::Tight), parts::facts(facts(atlas, list, item, peek))];
    let about = about.spacing(Space::Related);
    let about = if fills { about } else { scroll(about).height(Length::Fill) };
    col![shown, about].spacing(Space::Unrelated)
}

/// The picture of the file, or else its icon.
fn picture(
    atlas: &Atlas,
    list: ListId,
    item: &Arc<Item>,
    peek: Option<&Peek>,
    room: Size,
) -> Element<AtlasCommand> {
    let pictured = atlas.pictured.get();
    let small = || pictured.get(&atlas.listed(list)?.path_of(item)?);
    let shown = match peek.and_then(Peek::picture).or_else(small) {
        Some(picture) => print(picture).max_width(room.width).max_height(room.height * SHARE),
        None => match atlas.app(&atlas.common.get(), list, item) {
            Some(_) => cells::icon_of(atlas, list, item, ICON),
            None => sized(icon::decorative(kinds::icon(item)), ICON),
        },
    };
    stack![shown.center()].width(Length::Fill)
}

/// What is said under the name: how much a folder holds, or why nothing of
/// the file is shown.
fn said(atlas: &Atlas, item: &Item, peek: Option<&Peek>) -> Vec<Element<AtlasCommand>> {
    let units = atlas.common.get().units();
    let lines = match peek.map(Peek::seen) {
        Some(Seen::Folder { .. }) => {
            peek.map_or_else(Vec::new, |peek| parts::of_folder(peek, atlas.now, units))
        }
        // A kind that has no preview has its icon and its facts, and no
        // more is to be said each time that it is chosen.
        Some(Seen::Nothing(why)) if parts::is_worth_saying(*why) => {
            vec![parts::why(*why, item.kind.class())]
        }
        _ => Vec::new(),
    };
    lines.into_iter().enumerate().map(|(at, line)| quiet(line).key(at)).collect()
}

/// The facts of a file, each with what it is of: what is inside it where
/// there is more to say than its kind.
fn facts(atlas: &Atlas, list: ListId, item: &Item, peek: Option<&Peek>) -> Vec<(Text, Text)> {
    let common = atlas.common.get();
    let cell = |column| words::cell(item, column, &common, atlas.now);
    let inside = peek.and_then(Peek::inside);
    let inside = inside.map(|inside| inside::pairs(&inside.facts, atlas.now.date()));
    let mut facts: Vec<_> = inside.into_iter().flatten().collect();
    if facts.is_empty() {
        facts.push((words::label(Column::Kind), cells::kind_of(atlas, list, item)));
    }
    if !item.is_folder() {
        facts.extend(cell(Column::Size).map(|size| (t!("atlas-preview-file"), size)));
    }
    facts.extend(cell(Column::Changed).map(|when| (words::label(Column::Changed), when)));
    facts
}

impl Peeks for Atlas {
    fn peek(&self) -> &Peek {
        &self.peek
    }

    fn peeked(said: OnPeek) -> AtlasCommand {
        AtlasCommand::Peek(said)
    }
}

impl Atlas {
    /// Whether the person wants the preview at the side of the files.
    pub(crate) fn has_preview(&self) -> bool {
        let of_window = || self.kept.get().preview;
        self.chooser.as_ref().map_or_else(of_window, |chooser| chooser.has_preview())
    }

    /// Looks into the file that is chosen, while something shows that.
    pub(crate) fn follow_chosen(&mut self, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let shows = self.has_preview() || pane.view().look == Look::Columns;
        let chosen = if shows { pane.chosen_items() } else { Vec::new() };
        let subject = match &chosen[..] {
            [item] if *pane.place() != Where::Computer => {
                let path = item.path(pane.path().unwrap_or("/"));
                Some(Subject { path, item: Arc::clone(item) })
            }
            _ => None,
        };
        let docd = self.common.get().docd().clone();
        self.peek.at(subject, &docd, cx);
    }

    /// Opens the preview of what is chosen over this window: the arrows go
    /// on through all that shows, or through what is chosen if that is more
    /// than one.
    pub(crate) fn preview(&mut self, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let chosen = pane.chosen_items();
        let (files, at, list) = match &chosen[..] {
            [] => return,
            [one] => {
                let keys = pane.keys();
                let files: Vec<_> = keys.iter().filter_map(|key| pane.get(key)).cloned().collect();
                let at = files.iter().position(|item| item.key == one.key);
                (files, at.unwrap_or(0), Some(pane.list()))
            }
            _ => (chosen, 0, None),
        };
        let from = From {
            tell: cx.sender(),
            place: pane.place().clone(),
            view: pane.view().clone(),
            list,
            chooses: self.chooser.is_some(),
        };
        self.show_preview(Some(from), files, at, cx);
    }

    /// Opens the window of the preview, in the place of the one before, with
    /// `files` and that at `at` first.
    pub(crate) fn show_preview(
        &mut self,
        from: Option<From>,
        files: Vec<Arc<Item>>,
        at: usize,
        cx: &mut Cx<Atlas>,
    ) {
        if files.is_empty() {
            return;
        }
        let preview = Preview::new(self.common.clone(), from, files, at);
        if let Some(before) = self.shown_preview.take() {
            cx.close_window_id(before);
        }
        self.shown_preview = Some(cx.open_window(preview.window()));
    }

    /// Does what the window of the preview asks for.
    pub(crate) fn previewed(&mut self, said: OnPreview, cx: &mut Cx<Atlas>) {
        match said {
            OnPreview::Went(list, key) => {
                if self.used().list() == list {
                    self.halves_mut().used_mut().point_to(vec![key], cx);
                }
            }
            OnPreview::Does(does, item, path) => self.does_with(*does, &item, path, cx),
        }
    }

    fn does_with(&mut self, does: Does, item: &Arc<Item>, path: String, cx: &mut Cx<Atlas>) {
        match does {
            Does::Open if self.chooser.is_some() => self.open_previewed(item, path, cx),
            Does::Open => {
                if let Some(file) = self.open_one(item, path, true, cx) {
                    self.hand_over(vec![file], None, cx);
                }
            }
            Does::OpenWith(app) => self.hand_over(vec![path], Some(With::of(&app)), cx),
            Does::OpenWithOther => {
                self.ask_open_with(vec![(path, item.name.clone(), item.kind)], cx);
            }
            Does::ExtractHere => self.unpack(&[path], None, cx),
            Does::ExtractTo => Atlas::ask_where_to_unpack(vec![path], cx),
            Does::OpenItsFolder => self.show_in_folder(&path, cx),
            // No line of the preview's menu does anything else.
            _ => {}
        }
    }
}
