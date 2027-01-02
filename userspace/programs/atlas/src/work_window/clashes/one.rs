// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The question about the one name that is taken: which file it is, how the
//! one that is there compares, and three answers.

use dukui::format;
use dukui::icon;
use dukui::prelude::*;
use file_kit::names;
use file_work::said::{Choice, Clash};
use file_work::split;

use super::rows::muted;
use super::{ClashCommand, Clashes};

/// How large the question's sign is, in points.
const SIGN: f64 = 32.0;

impl Clashes {
    /// The whole window for one name.
    pub(super) fn one(&self) -> Element<ClashCommand> {
        let Some(clash) = self.all().first() else { return Element::empty() };
        let name = split(&clash.to.path).map_or(&*clash.to.path, |(_, name)| name);
        let sign = icon::decorative("dialog-question")
            .into_element()
            .width(Length::Fixed(SIGN))
            .height(Length::Fixed(SIGN));
        let words = col![
            text(t!("atlas-clash-one", name = format::file_name(name).into_owned())).heading(),
            muted(t!("atlas-clash-one-below", compared = self.compared(clash), fate = fate(clash))),
        ]
        .spacing(Space::Tight)
        .width(Length::Fill);
        // Enter gives the answer that keeps every file: the one that is
        // there is replaced by it only where it goes to the Trash.
        let leave = button(ClashCommand::One(Choice::LeaveOut));
        let both = button(ClashCommand::One(Choice::KeepBoth));
        let replace = button(ClashCommand::One(Choice::Replace));
        let (both, replace) = if clash.trash {
            (both.into_element(), replace.primary().into_element())
        } else {
            let for_good = t!("atlas-clash-replace-for-good");
            let replace = replace.content(text(for_good.clone())).into_element();
            (both.primary().into_element(), replace.accessible_name(for_good))
        };
        col![
            row![sign, words].spacing(Space::Unrelated).align(Align::Start),
            spacer(),
            row![spacer(), leave, both, replace].spacing(Space::Related),
        ]
        .spacing(Space::Unrelated)
        .padding(Space::Margin)
    }

    /// How the file that is there compares with the one that comes: "The one
    /// in Documents is older, from December 2, and has 2 KB."
    fn compared(&self, clash: &Clash) -> Text {
        let common = self.common.get();
        let folder = split(&clash.to.path).map_or("/", |(folder, _)| folder);
        let folder = common.places().words(folder);
        let when = format::when(names::instant(clash.to.modified), self.now);
        let size = format::file_size(clash.to.size);
        match clash.to.modified.cmp(&clash.from.modified) {
            std::cmp::Ordering::Less => {
                t!("atlas-clash-one-older", folder = folder, when = when, size = size)
            }
            std::cmp::Ordering::Greater => {
                t!("atlas-clash-one-newer", folder = folder, when = when, size = size)
            }
            std::cmp::Ordering::Equal => {
                t!("atlas-clash-one-as-old", folder = folder, when = when, size = size)
            }
        }
    }
}

/// What becomes of the file that is there if it is replaced.
fn fate(clash: &Clash) -> Text {
    if clash.trash { t!("atlas-clash-one-trash") } else { t!("atlas-clash-one-gone") }
}
