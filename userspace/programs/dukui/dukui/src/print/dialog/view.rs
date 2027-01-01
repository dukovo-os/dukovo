// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the sheet of Print shows.

use std::rc::Rc;

use super::choices::{Choices, Field, SOME_PAGES};
use super::layout::{Parts, rule, standing};
use super::{Cmd, Sheet, message};
use crate::command::Uses;
use crate::controls::look::Emphasis;
use crate::controls::progress;
use crate::dialog::{FrameKind, Press, framed, own_button};
use crate::element::{Act, Element, IntoElement};
use crate::format;
use crate::image::ImageSource;
use crate::layout::{Align, Arrangement, Length, Size, Space, arrange, grid, scroll, spacer};
use crate::style::{Border, Elevation};
use crate::text::Text;
use crate::{Room, button, choice, image, list, responsive, text, text_field, toggle};

/// The largest a page is in the strip, in logical pixels.
const THUMBNAIL: Size = Size::new(68.0, 88.0);

/// How much higher a row of the strip is than its page.
const AROUND: f64 = 12.0;

/// How wide the labels beside the choices are.
const LABELS: f64 = 92.0;

/// What is left free beside the page, and above it with its controls.
const BESIDE: f64 = 48.0;
const ABOVE: f64 = 104.0;

/// The logical pixels in a point, at a page's own size.
const PER_POINT: f64 = 96.0 / 72.0;

/// How many of the choices a small sheet shows first.
const FIRST: usize = 4;

/// The act that sends `command` to the sheet.
fn own(command: Cmd) -> Act {
    Act::new(Rc::new(command), <Cmd as Uses<Cmd>>::route())
}

impl Sheet {
    pub(super) fn whole(&self) -> Element<Cmd> {
        let kind = FrameKind {
            name: Some(message("title")),
            task: false,
            enter: self.saving.is_none().then(|| Press::Act(own(Cmd::Save))),
            width: None,
            default: Some(Parts::path_of_first_button()),
            to_edges: true,
        };
        framed(
            kind,
            standing(Parts {
                strip: Sheet::strip(),
                page: responsive(Sheet::looked_at),
                choices: self.choices(true),
                small_choices: self.choices(false),
                buttons: self.buttons(),
            }),
        )
    }

    /// The picture of the sheet of paper `page`, or none before it is known
    /// what is on it.
    fn picture(&self, page: usize) -> Option<ImageSource> {
        let count = match self.counted {
            Some(counted) => (page < self.rows.len()).then_some(counted.pages)?,
            // The first page is the first whatever comes after it.
            None if page == 0 => {
                let printing = &self.setting.printing;
                (printing.pages.is_none() && printing.on_a_sheet == 1).then_some(1)?
            }
            None => return None,
        };
        (self.sheets() != Some(0)).then(|| self.setting.picture(page, count))
    }

    /// The sheet of paper `page` in `size` logical pixels.
    fn paper(&self, page: usize, size: Size) -> Element<Cmd> {
        let shown = match self.picture(page) {
            Some(source) => image(source, self.page_words(page))
                .size_hint(size.width, size.height)
                .placeholder(super::layout::blank())
                .into_element(),
            None => super::layout::blank(),
        };
        shown.width(Length::Fixed(size.width)).height(Length::Fixed(size.height))
    }

    /// "Page 2 of 3", or "Sheet 2 of 3" where a sheet has several pages.
    pub(super) fn page_words(&self, page: usize) -> Text {
        let sheets = self.choices.on_a_sheet > 1;
        let Some(all) = self.sheets() else {
            return message("page").arg("page", page as u64 + 1);
        };
        message(if sheets { "sheet-of" } else { "page-of" })
            .arg("page", page as u64 + 1)
            .arg("all", all as u64)
    }

    fn rows(&self) -> &[u32] {
        &self.rows
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "a list calls it by reference")]
    fn row_name(&self, row: &u32) -> Text {
        self.page_words(*row as usize)
    }

    /// How large a page is in the strip.
    fn thumbnail_size(&self) -> Size {
        let sheet = self.setting.printing.sheet_size();
        let scale = (THUMBNAIL.width / sheet.width).min(THUMBNAIL.height / sheet.height);
        sheet * scale
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "a list calls it by reference")]
    fn thumbnail(&self, row: &u32) -> Element<Cmd> {
        let size = self.thumbnail_size();
        // A line and no shadow: the pages stand close, and the list cuts a
        // shadow off at its edge.
        arrange(Arrangement::Col, vec![self.paper(*row as usize, size).border(Border::Normal)])
            .align(Align::Center)
            .width(Length::Fill)
            .padding(AROUND / 2.0)
    }

    /// The pages, one under the other, and how many there are.
    fn strip() -> Element<Cmd> {
        responsive(|sheet: &Sheet, room: Room| {
            let count = match sheet.sheets() {
                Some(_) if sheet.choices.on_a_sheet > 1 => {
                    message("sheets").arg("count", sheet.rows.len() as u64)
                }
                Some(sheets) => message("pages").arg("count", sheets as u64),
                None => message("counting"),
            };
            let row = sheet.thumbnail_size().height + AROUND;
            // The count stands under the last page where all of them show.
            let all = row * sheet.rows.len() as f64;
            let height = if all < room.height() - 60.0 { Length::Fixed(all) } else { Length::Fill };
            let pages = list(Sheet::rows, Sheet::thumbnail)
                .version(sheet.version)
                .row_name(Sheet::row_name)
                .selection(&sheet.strip, Cmd::Look)
                .single()
                .into_element()
                .id("strip")
                .accessible_name(message("strip"))
                .width(Length::Fill)
                .height(height);
            let count = text(count).caption().muted().into_element();
            arrange(Arrangement::Col, vec![pages.key("pages"), count.key("count")])
                .align(Align::Center)
                .spacing(Space::Related)
                .padding(Space::Related)
                .width(Length::Fill)
                .height(Length::Fill)
        })
    }

    /// The page looked at, with what turns the pages under it.
    fn looked_at(&self, room: Room) -> Element<Cmd> {
        if self.sheets() == Some(0) {
            let nothing = text(message("nothing")).muted().into_element();
            return arrange(Arrangement::Col, vec![spacer(), nothing.key("nothing"), spacer()])
                .align(Align::Center)
                .width(Length::Fill)
                .height(Length::Fill);
        }
        let own = self.setting.printing.sheet_size() * PER_POINT;
        let free = Size::new((room.width() - BESIDE).max(40.0), (room.height() - ABOVE).max(40.0));
        let fits = (free.width / own.width).min(free.height / own.height);
        self.fits.set((fits * 100.0).round().clamp(1.0, 999.0) as u16);
        let scale = self.zoom.map_or(fits, |percent| f64::from(percent) / 100.0);
        let size = own * scale;
        let page = self.paper(self.page(), size).shadow(Elevation::Raised);
        let turning = self.turning(scale).key("turning");
        let shown = if scale > fits + 0.005 {
            let page = scroll(page.padding(Space::Section))
                .both()
                .into_element()
                .accessible_name(self.page_words(self.page()))
                .width(Length::Fill)
                .height(Length::Fill);
            vec![page.key("scrolled"), turning.padding(Space::Unrelated)]
        } else {
            let page = arrange(Arrangement::Col, vec![page, turning])
                .align(Align::Center)
                .spacing(Space::Unrelated);
            vec![spacer(), page.key("whole"), spacer()]
        };
        arrange(Arrangement::Col, shown)
            .align(Align::Center)
            .spacing(0.0)
            .width(Length::Fill)
            .height(Length::Fill)
    }

    /// The controls under the page, which is shown at `scale`.
    fn turning(&self, scale: f64) -> Element<Cmd> {
        let words = |words: Text| text(words).caption().muted().into_element();
        let small = |command: Cmd| button(command).flat().icon_only().into_element();
        let page = vec![
            small(Cmd::Back).key("back"),
            words(self.page_words(self.page())).key("page"),
            small(Cmd::Forward).key("forward"),
        ];
        let zoom = vec![
            small(Cmd::ZoomOut).key("smaller"),
            words(format::percent(scale)).key("zoom"),
            small(Cmd::ZoomIn).key("larger"),
        ];
        let group =
            |parts| arrange(Arrangement::Row, parts).align(Align::Center).spacing(Space::Related);
        arrange(Arrangement::Row, vec![group(page), group(zoom)])
            .align(Align::Center)
            .spacing(Space::Section)
    }

    /// The control of the choice `field`.
    fn choice(&self, field: Field) -> Element<Cmd> {
        let count = self.counted.map(|counted| counted.pages);
        let offered = choice(self.choices.chosen(field), |place| Cmd::Choose(field, place))
            .of(0..Choices::count(field))
            .label(|place| self.choices.words(field, *place, count));
        if field == Field::Turned {
            offered.radio_row().into_element()
        } else {
            offered.combo().into_element()
        }
    }

    /// Each choice with its label, the first ones first.
    fn labeled(&self) -> Vec<(Text, Element<Cmd>)> {
        let labeled = |name: &str, control: Element<Cmd>| {
            let label = message(name);
            (label.clone(), control.accessible_name(label).width(Length::Fill))
        };
        let mut all = vec![
            labeled("printer", self.choice(Field::Printer)),
            labeled("which", self.choice(Field::Which)),
        ];
        if self.choices.which == SOME_PAGES {
            let typed = text_field(&self.choices.typed, Cmd::Typed)
                .placeholder(message("which-example"))
                .into_element()
                .id("typed");
            all.push(labeled("which-typed", typed));
        }
        all.extend([
            labeled("paper", self.choice(Field::Paper)),
            labeled("margins", self.choice(Field::Margins)),
            labeled("turned", self.choice(Field::Turned)),
            labeled("scale", self.choice(Field::Scale)),
            labeled("on-a-sheet", self.choice(Field::OnASheet)),
            labeled("color", self.choice(Field::Color)),
        ]);
        all
    }

    /// The choices with their labels beside them, or, on a small sheet,
    /// above them and the first ones alone until the person asks for more.
    fn choices(&self, beside: bool) -> Element<Cmd> {
        let mut shown = vec![text(message("title")).heading().into_element().key("title")];
        let labeled = self.labeled();
        let numbers = toggle(self.choices.numbers, Cmd::Numbers).into_element();
        let label = |label: Text| text(label).muted().into_element();
        if beside {
            let mut rows: Vec<[Element<Cmd>; 2]> =
                labeled.into_iter().map(|(name, control)| [label(name), control]).collect();
            // As the drawing has it: how the paper lies is under the paper.
            let margins = rows.len() - 5;
            rows.swap(margins, margins + 1);
            rows.push([Element::empty(), numbers]);
            let rows = grid([Length::Fixed(LABELS), Length::Fill]).rows(rows).into_element();
            shown.push(rows.spacing(Space::Unrelated).width(Length::Fill).key("choices"));
        } else {
            let first = FIRST + usize::from(self.choices.which == SOME_PAGES);
            let some = if self.more { labeled.len() } else { first };
            for (at, (name, control)) in labeled.into_iter().take(some).enumerate() {
                let row = arrange(Arrangement::Col, vec![label(name), control]);
                shown.push(row.spacing(Space::Tight).width(Length::Fill).key(("choice", at)));
            }
            shown.push(if self.more {
                numbers.key("numbers")
            } else {
                let words = text(message("more")).link();
                let more = button(Cmd::More).flat().content(words).into_element();
                more.align_self(Align::Start).key("more")
            });
        }
        shown.push(rule().key("rule"));
        shown.extend(self.said());
        arrange(Arrangement::Col, shown)
            .spacing(Space::Unrelated)
            .align(Align::Stretch)
            .width(Length::Fill)
    }

    /// What the sheet says under the choices: how the file comes out, how far
    /// it is written, and why it was not.
    fn said(&self) -> Vec<Element<Cmd>> {
        let line = |words: Text, name: &'static str| {
            text(words).caption().muted().into_element().key(name)
        };
        if let Some((done, all)) = self.saving {
            let words = if self.is_stopping() {
                message("stopping")
            } else {
                message("saving").arg("page", done as u64 + 1).arg("all", all as u64)
            };
            let bar = progress(done as f64 / all.max(1) as f64)
                .into_element()
                .accessible_name(message("save-progress"))
                .width(Length::Fill);
            return vec![line(words, "saving"), bar.key("bar")];
        }
        let mut said = Vec::new();
        if let Some(reason) = &self.refused {
            said.push(text(reason.clone()).into_element().key("refused"));
        }
        if self.unread {
            said.push(line(message("which-unread"), "unread"));
        }
        let fits = self.counted.map_or(1.0, |counted| counted.fits);
        if fits < 0.995 {
            said.push(line(message("smaller").arg("size", format::percent(fits)), "smaller"));
        }
        let words = match self.weight {
            Some(bytes) => message("words-and-size").arg("size", format::bytes(rounded(bytes))),
            None => message("words"),
        };
        said.push(line(words, "words"));
        said
    }

    fn buttons(&self) -> Element<Cmd> {
        let accept = if self.saving.is_some() {
            button(Cmd::Stop).primary().into_element().key("stop")
        } else {
            button(Cmd::Save).primary().into_element().key("save")
        };
        // The fields of the choices would take the focus otherwise, and what
        // most people do here is save.
        let accept = accept.initial_focus();
        let press = Press::Act(own(Cmd::Cancel));
        let cancel = own_button(Text::message("dukui-dialog-cancel"), press, Emphasis::Plain);
        arrange(Arrangement::ButtonRow, vec![accept, cancel.key("cancel")]).width(Length::Fill)
    }
}

/// `bytes` to two digits, as what is about right is said.
fn rounded(bytes: u64) -> u64 {
    let mut unit = 1;
    while bytes / unit >= 100 {
        unit *= 10;
    }
    (bytes + unit / 2) / unit * unit
}

#[cfg(test)]
mod tests {
    use super::rounded;

    #[test]
    fn a_size_is_told_to_two_digits() {
        assert_eq!([7, 99, 61_499, 1_250_000].map(rounded), [7, 99, 61_000, 1_300_000]);
    }
}
