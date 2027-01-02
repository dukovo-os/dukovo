// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar over the text, which says what the person is to know (design
//! section 6, drawings 02 and 06). What keeps the file from being saved DukUI
//! says, in a strip of its own; of what is said here the first shows.

use dukui::InfoBar;
use dukui::document::Encoding;
use dukui::prelude::*;

use super::{Editor, EditorCommand};
use crate::checks::said;
use crate::content::Holds;
use crate::schemas::Held;

impl Editor {
    /// The bar, if something needs saying.
    pub(super) fn bar(&self) -> Option<Element<EditorCommand>> {
        let bar = match &self.unread {
            Some(error) => {
                info_bar(InfoKind::Error, t!("text-bar-unread", reason = error.reason()))
            }
            None if self.is_reading => return None,
            None => match self.doc.get().holds {
                Holds::Text => self.of_text()?,
                Holds::TooMuch(_) => return None,
                Holds::NoText => info_bar(InfoKind::Warning, t!("text-bar-not-text"))
                    .command(EditorCommand::OpenAnyway)
                    .command(EditorCommand::OpenWith),
            },
        };
        Some(bar.into_element())
    }

    /// What holds for the text as it is.
    fn of_text(&self) -> Option<InfoBar<EditorCommand>> {
        let hidden = self.checks.hidden();
        let in_one_line = self.doc.get().in_one_line.filter(|_| self.kind.tidies());
        Some(match () {
            () if hidden > 0 => info_bar(InfoKind::Warning, t!("text-bar-hidden", count = hidden))
                .command(EditorCommand::ShowHidden)
                .command(EditorCommand::TakeOutHidden),
            () if self.is_plain() => info_bar(InfoKind::Info, t!("text-bar-large"))
                .command(EditorCommand::ColorIt)
                .command(EditorCommand::CheckNow),
            () if let Some(count) = in_one_line => {
                info_bar(InfoKind::Info, t!("text-bar-one-line", count = count))
                    .command(EditorCommand::TidyInNewTab)
            }
            () if self.is_secret => {
                info_bar(InfoKind::Warning, t!("text-bar-secret", name = self.doc.name()))
                    .command(EditorCommand::WhySecret)
            }
            () => return self.of_schema(),
        })
    }

    fn of_schema(&self) -> Option<InfoBar<EditorCommand>> {
        let bar = match &self.schema {
            Held::None | Held::To(..) => return None,
            Held::Web(_) => info_bar(InfoKind::Info, t!("text-bar-web-schema"))
                .command(EditorCommand::CopyAddress),
            Held::Unread(error) => {
                info_bar(InfoKind::Warning, t!("text-bar-schema-unread", reason = error.reason()))
            }
            Held::Unusable(error) => info_bar(InfoKind::Warning, said(error.id(), error.facts())),
        };
        Some(bar.command(EditorCommand::ChooseSchema))
    }

    /// Whether the file is spelled as new files are.
    pub(super) fn is_unicode(&self) -> bool {
        !matches!(self.form().encoding, Encoding::Legacy(_))
    }
}
