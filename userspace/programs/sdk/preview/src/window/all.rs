// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chosen preview in every variant at once, each with what is to be
//! looked at in it.

use std::sync::Arc;

use dukui::menu::{self, ContextMenu};
use dukui::prelude::*;
use dukui::style::{Border, Corner};
use window_parts::ground::{framed, ground};

use super::command::PreviewCommand;
use super::with::{Theme, With};
use super::words::{Look, said};
use super::{Width, Window};
use crate::session::grid::Cell;
use crate::session::screen::Starts;

/// How wide a variant is at least, in points.
const LEAST_WIDE: f64 = 200.0;
/// The most beside each other.
const COLUMNS_MOST: usize = 5;
/// The shape of the room for each picture.
const SHAPE: f64 = 1.5;
/// How many pixels a picture is drawn with at most, across and down: twice
/// the points it has in a large window.
const PIXELS_MOST: (u16, u16) = (1200, 800);

/// The variants as they are shown.
#[derive(Default)]
pub struct Variants {
    names: Keys<String>,
    /// Only those in this theme are shown, if it is one.
    only: Option<Theme>,
    chosen: Selection<String>,
    /// The pictures, with the bytes each was made of.
    pictures: Vec<(Arc<[u8]>, Image)>,
}

impl Variants {
    pub fn select(&mut self, change: SelectionChange<String>) {
        self.chosen.apply(change);
    }

    /// Shows only those in the theme of the one that is chosen, or all.
    pub fn show_one_theme(&mut self, only: bool, cells: &[Cell]) {
        self.only = self.chosen.only().filter(|_| only).and_then(|name| theme_of(name));
        self.follow(cells);
    }

    /// Shows what the session has of each variant now.
    pub fn follow(&mut self, cells: &[Cell]) {
        let shows = |cell: &&Cell| self.only.is_none() || theme_of(&cell.variant) == self.only;
        let names = || cells.iter().filter(shows).map(|cell| &cell.variant);
        if !self.names.iter().eq(names()) {
            self.names = names().cloned().collect();
        }
        if self.chosen.is_empty()
            && let Some(first) = self.names.iter().next()
        {
            self.chosen.select(first.clone());
        }
        let wanted = |bytes: &Arc<[u8]>| {
            cells.iter().filter_map(|cell| cell.picture.as_ref()).any(|one| Arc::ptr_eq(one, bytes))
        };
        self.pictures.retain(|(bytes, _)| wanted(bytes));
        for bytes in cells.iter().filter_map(|cell| cell.picture.as_ref()) {
            if self.of(bytes).is_none()
                && let Ok(image) = Image::decode_within(bytes, PIXELS_MOST.0, PIXELS_MOST.1)
            {
                self.pictures.push((Arc::clone(bytes), image));
            }
        }
    }

    fn of(&self, bytes: &Arc<[u8]>) -> Option<&Image> {
        self.pictures.iter().find(|(one, _)| Arc::ptr_eq(one, bytes)).map(|(_, image)| image)
    }
}

/// The theme that the variant `name` shows.
fn theme_of(name: &str) -> Option<Theme> {
    let mut variants = app_watch::variants().into_iter();
    let variant = variants.find(|variant| variant.name == name)?;
    Some(With::of(&variant.shown).theme)
}

impl<S: Starts + 'static> Window<S> {
    /// The variants, in as many columns as there is room for in a window
    /// with `room`.
    pub(super) fn all(&self, width: Width, room: Room) -> Element<PreviewCommand> {
        if self.is_without_previews() {
            return self.no_previews(room);
        }
        let failed = self.session.grid().failed();
        let failed = failed.map(|why| info_bar(InfoKind::Error, t!("all-failed", reason = why)));
        // Those drawn before are still there to look at.
        if failed.is_some() && self.variants.names.is_empty() {
            return col![self.trouble_bar(), failed];
        }
        let room = self.middle_of(width, room);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few columns"
        )]
        let columns = ((room / LEAST_WIDE) as usize).clamp(1, COLUMNS_MOST);
        let columns = if width == Width::Wide { columns.min(3) } else { columns };
        let grid = grid_list(Self::variants_shown, |window: &Window<S>, name: &String| {
            window.variant(name)
        });
        let grid = grid
            .columns(columns)
            .selection(&self.variants.chosen, PreviewCommand::SelectVariant)
            .single()
            .on_activate(PreviewCommand::OpenVariant)
            .empty(col![progress::ring(), text(t!("all-draws"))].align(Align::Center).center())
            .accessible_name(t!("all-name"))
            .context_menu(Self::variant_menu)
            .id("variants")
            .height(Length::Fill);
        col![self.trouble_bar(), failed, ground(Token::Sunken, None, grid).height(Length::Fill)]
            .spacing(0.0)
    }

    fn variants_shown(&self) -> Keys<String> {
        self.variants.names.clone()
    }

    fn cell(&self, name: &str) -> Option<&Cell> {
        self.session.grid().cells().iter().find(|cell| cell.variant == name)
    }

    /// The variant that the person chose.
    pub(super) fn chosen_cell(&self) -> Option<&Cell> {
        self.cell(self.variants.chosen.only()?)
    }

    /// How many variants have something to look at.
    pub(super) fn to_look_at(&self) -> usize {
        let cells = self.session.grid().cells().iter();
        cells.filter(|cell| !cell.findings.is_empty() || cell.failed.is_some()).count()
    }

    /// The words below the picture of the variant `name`, and how they look.
    fn variant_words(&self, name: &str) -> (Text, Look) {
        let variant = t!("all-variant", name = name);
        let Some(cell) = self.cell(name) else { return (variant, Look::Quiet) };
        if let Some(why) = &cell.failed {
            return (t!("all-variant-failed", variant = variant, reason = why.as_str()), Look::Bad);
        }
        match &cell.findings[..] {
            [] => (variant, Look::Quiet),
            [one] => (t!("all-finding", variant = variant, what = one.short.as_str()), Look::Warn),
            [first, others @ ..] => {
                let (what, count) = (first.short.as_str(), others.len());
                (t!("all-findings", variant = variant, what = what, count = count), Look::Warn)
            }
        }
    }

    fn variant(&self, name: &str) -> Element<PreviewCommand> {
        let cell = self.cell(name);
        let (words, look) = self.variant_words(name);
        let picture = cell.and_then(|cell| self.variants.of(cell.picture.as_ref()?));
        let shown = match picture {
            Some(picture) => {
                dukui::image::decorative(ImageSource::held(picture.clone())).into_element()
            }
            None if look == Look::Bad => Element::empty(),
            None => progress::ring().center(),
        };
        let shown =
            shown.width(Length::Fill).aspect_ratio(SHAPE).clip(Outline::Rounded(Corner::Window));
        // One of the code before is there until the new one is.
        let shown = if cell.is_some_and(|cell| cell.old) { shown.opacity(0.6) } else { shown };
        let shown = match look {
            Look::Warn => framed(Token::Warn, shown),
            Look::Bad => framed(Token::Bad, shown),
            Look::Strong | Look::Quiet => shown.border(Border::Normal),
        };
        col![shown, said(words, look)]
            .spacing(Space::Tight)
            .align(Align::Center)
            .padding(Space::Related)
            .width(Length::Fill)
    }

    fn variant_menu(&self) -> ContextMenu<PreviewCommand> {
        let chosen = self.variants.chosen.only();
        context_menu![
            chosen.map(|name| {
                menu::item(PreviewCommand::OpenVariant(name.clone())).keys("Enter")
            }),
            menu::separator(),
            menu::item(PreviewCommand::SavePicture),
            menu::item(PreviewCommand::CopyPicture),
            menu::check_item(self.variants.only.is_some(), PreviewCommand::OnlyThisTheme),
        ]
    }
}
