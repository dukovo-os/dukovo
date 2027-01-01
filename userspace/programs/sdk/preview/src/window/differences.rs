// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden pictures that the app is not drawn as any more: each as it
//! was, as it is and what differs, to take or to leave.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use app_watch::pictures::{Change, Difference};
use dukui::menu::{self, ContextMenu};
use dukui::prelude::*;
use dukui::style::{Border, Corner};
use dukui_host::report::Listed;
use window_parts::ground::ground;

use super::Window;
use super::command::PreviewCommand;
use super::words::{Look, said};
use crate::session::golden::Seen;
use crate::session::screen::Starts;

/// The shape of the room for each picture.
const SHAPE: f64 = 1.5;

/// How wide the middle is at least where what is said of a picture and the
/// buttons for it are in one line.
const HEAD_IN_A_LINE: f64 = 480.0;

/// The pictures that differ, as they are shown.
#[derive(Default)]
pub struct Differing {
    names: Keys<String>,
    chosen: Selection<String>,
    /// Their files. Each is known as long as it is shown, by which it is
    /// seen that another picture is in it.
    files: HashMap<PathBuf, FileRef>,
}

impl Differing {
    pub fn select(&mut self, change: SelectionChange<String>) {
        self.chosen.apply(change);
    }

    /// Shows those that were `seen` last.
    pub fn follow(&mut self, seen: &Seen) {
        self.names = seen.differing.iter().map(|one| one.name.clone()).collect();
        let names = self.names.clone();
        self.chosen.retain(|name| names.contains(name));
        let mut before = std::mem::take(&mut self.files);
        for one in &seen.differing {
            let before_it = (!one.is_checksum).then_some(&one.before);
            for path in [before_it, Some(&one.now), one.differs.as_ref()] {
                let Some(path) = path else { continue };
                let file = before.remove(path).unwrap_or_else(|| FileRef::at(path));
                // To look at it is what finds the change. One that is not
                // there says so where it is shown.
                _ = file.metadata_blocking();
                self.files.insert(path.clone(), file);
            }
        }
    }
}

impl<S: Starts + 'static> Window<S> {
    /// The pictures that differ, in a middle that is `wide` wide.
    pub(super) fn differences(&self, wide: f64) -> Element<PreviewCommand> {
        let failed = self.session.golden().failed();
        let failed =
            failed.map(|why| info_bar(InfoKind::Error, t!("differences-failed", reason = why)));
        // Those that were seen before are still there to take or to leave.
        if failed.is_some() && self.differing.names.is_empty() {
            return col![self.trouble_bar(), failed];
        }
        let is_wide = wide >= HEAD_IN_A_LINE;
        let rows = list(Self::differing_shown, move |window: &Window<S>, name: &String| {
            window.difference(name, is_wide)
        });
        let rows = rows
            .row_name(|window: &Window<S>, name: &String| window.title_of(name))
            .selection(&self.differing.chosen, PreviewCommand::SelectDifference)
            .single()
            .letters_act()
            .empty(self.no_differences())
            .accessible_name(t!("differences-name"))
            .context_menu(Self::difference_menu)
            .id("differences")
            .height(Length::Fill)
            .offer(PreviewCommand::TakeChosen)
            .offer(PreviewCommand::LeaveChosen);
        col![self.trouble_bar(), failed, ground(Token::Sunken, None, rows).height(Length::Fill)]
            .spacing(0.0)
    }

    fn differing_shown(&self) -> Keys<String> {
        self.differing.names.clone()
    }

    fn no_differences(&self) -> Element<PreviewCommand> {
        let golden = self.session.golden();
        if golden.is_looking() {
            return col![progress::ring(), text(t!("status-compares"))]
                .align(Align::Center)
                .center();
        }
        let page = if golden.seen().count == 0 {
            status_page("image-x-generic", t!("differences-no-pictures"))
                .description(t!("differences-how-to-keep"))
        } else {
            status_page("dialog-success", t!("differences-none"))
        };
        page.into_element()
    }

    fn difference_of(&self, name: &str) -> Option<&Difference> {
        self.session.golden().seen().differing.iter().find(|one| one.name == name)
    }

    /// The picture the person chose, or else the first.
    pub(super) fn chosen_difference(&self) -> Option<&Difference> {
        let name = self.differing.chosen.only().or_else(|| self.differing.names.first())?;
        self.difference_of(name)
    }

    /// The names of all that differ.
    pub(super) fn names(&self) -> Vec<String> {
        self.differing.names.to_vec()
    }

    /// The names of those of the preview of the chosen one.
    pub(super) fn names_of_preview(&self) -> Vec<String> {
        let preview = self.chosen_difference().and_then(|one| self.session.preview_of(one));
        let Some((preview, _)) = preview else { return Vec::new() };
        self.differing_from(preview).map(|one| one.name.clone()).collect()
    }

    /// The pictures of `preview` that differ.
    fn differing_from<'a>(&'a self, preview: &'a Listed) -> impl Iterator<Item = &'a Difference> {
        let all = self.session.golden().seen().differing.iter();
        all.filter(|one| one.preview(std::slice::from_ref(preview)).is_some())
    }

    /// How many pictures of the preview of `test` differ.
    pub(super) fn differing_of(&self, test: &str) -> usize {
        self.found_by(test).map_or(0, |found| self.differing_from(&found.listed).count())
    }

    /// What the picture `name` shows: the preview it is of, and in which
    /// look.
    fn title_of(&self, name: &str) -> Text {
        let preview = self.difference_of(name).and_then(|one| self.session.preview_of(one));
        match preview {
            Some((listed, "")) => Text::data(&listed.name),
            Some((listed, variant)) => {
                t!("differences-title", preview = listed.name.as_str(), look = look(variant))
            }
            None => Text::data(name),
        }
    }

    fn difference(&self, name: &str, is_wide: bool) -> Element<PreviewCommand> {
        let Some(difference) = self.difference_of(name) else { return Element::empty() };
        let title = self.title_of(name);
        let preview = self.session.preview_of(difference);
        let made = preview.map(|(listed, _)| self.code_link(&listed.file, listed.line));
        let words =
            wrap![said(title, Look::Strong), made, said(change(&difference.change), Look::Quiet)];
        let buttons = wrap![
            button(PreviewCommand::Leave(name.to_owned())),
            button(PreviewCommand::Take(name.to_owned())).primary(),
        ];
        let head = if is_wide {
            row![words.width(Length::Fill), buttons]
        } else {
            col![words, buttons].align(Align::Start)
        };
        let has_before = !difference.is_checksum && difference.change != Change::New;
        let before = has_before.then_some(&difference.before);
        let differs = difference.differs.as_ref();
        let pictures = row![
            before.map(|file| self.picture_in(file, t!("differences-before"))),
            self.picture_in(&difference.now, t!("differences-now")),
            differs.map(|file| self.picture_in(file, t!("differences-differs"))),
        ];
        let card = card(
            col![head.spacing(Space::Related), pictures.spacing(Space::Margin)]
                .spacing(Space::Related),
        );
        col![card].padding(Space::Related)
    }

    /// The picture in `file` below its `title`.
    fn picture_in(&self, file: &Path, title: Text) -> Element<PreviewCommand> {
        let Some(file) = self.differing.files.get(file) else { return Element::empty() };
        let picture = image(ImageSource::file(file), title.clone())
            .width(Length::Fill)
            .aspect_ratio(SHAPE)
            .clip(Outline::Rounded(Corner::Window))
            .border(Border::Normal);
        col![said(title, Look::Strong), picture].spacing(Space::Tight).width(Length::Fill)
    }

    fn difference_menu(&self) -> ContextMenu<PreviewCommand> {
        // A test's own picture is of no preview.
        let has_preview = !self.names_of_preview().is_empty();
        context_menu![
            menu::item(PreviewCommand::TakeChosen),
            menu::item(PreviewCommand::LeaveChosen),
            has_preview.then(|| menu::item(PreviewCommand::TakeAllOfPreview)),
            menu::separator(),
            menu::item(PreviewCommand::CopyPicture),
        ]
    }
}

/// What the variant of a golden picture shows, in words that follow the
/// preview's name.
fn look(variant: &str) -> Text {
    let mut parts = variant.rsplitn(3, '-');
    match [parts.next(), parts.next(), parts.next()] {
        [Some(lines @ ("ltr" | "rtl")), Some(percent), Some(theme)] => {
            t!("differences-look", theme = theme, percent = percent, lines = lines)
        }
        _ => t!("differences-look-of", variant = variant),
    }
}

/// How a picture changed, in words.
fn change(change: &Change) -> Text {
    match change {
        Change::New => t!("differences-new"),
        Change::Checksum(_) => t!("differences-checksum"),
        Change::Unread(why) => t!("differences-unread", reason = why.as_str()),
        Change::Differs(differs) => {
            let count = differs.places.len();
            let percent = (differs.percent * 10.0).round() / 10.0;
            t!("differences-places", count = count, percent = percent)
        }
    }
}
