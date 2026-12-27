// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines under the command bar that stay until they are read: what
//! went wrong, and, once, what the keys do.

use dukui::prelude::*;

use crate::commands::{AtlasCommand, Notice, Said};
use crate::window::Atlas;

/// The lines there are now, the most serious first. The one that greets
/// waits for a window that `is_high` enough for files beside it.
pub fn notices(atlas: &Atlas, is_high: bool) -> Element<AtlasCommand> {
    let read = AtlasCommand::Read;
    let pane = atlas.used();
    let as_administrator = pane.looking().map(|looking| {
        info_bar(InfoKind::Warning, t!("atlas-administrator", minutes = looking.minutes()))
            .command(AtlasCommand::Pane(pane.id(), Said::StopLooking))
    });
    // It is of files and their names, which the page with photos has not.
    let greeting = (!atlas.kept.get().greeted && is_high && pane.photos.is_none())
        .then(|| info_bar(InfoKind::Info, t!("atlas-greeting")).command(read(Notice::Greeting)));
    col![troubles(atlas), as_administrator, greeting].spacing(0.0)
}

/// What went wrong, and was not read yet.
pub(crate) fn troubles(atlas: &Atlas) -> Option<Element<AtlasCommand>> {
    let common = atlas.common.get();
    let wrong = |words: &Text, notice| {
        info_bar(InfoKind::Error, words.clone()).command(AtlasCommand::Read(notice))
    };
    let trouble = atlas.trouble.as_ref().map(|words| wrong(words, Notice::Trouble));
    let unwritten = common.unwritten().map(|words| wrong(words, Notice::Unwritten));
    let is_none = trouble.is_none() && unwritten.is_none();
    (!is_none).then(|| col![trouble, unwritten].spacing(0.0).into_element())
}
