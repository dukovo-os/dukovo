// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands in place of the files when there are none, or when the
//! folder cannot be read: what is the matter, and what can be done.

use dukui::prelude::*;
use file_kit::list::{Folder, Phase};
use file_kit::menus::Does;
use file_kit::places::Where;
use file_kit::work::words;

use crate::commands::{About, AtlasCommand, Said};
use crate::pane::Pane;
use crate::window::Atlas;

/// What shows in place of the rows of `pane`, if they cannot be there.
pub fn instead(atlas: &Atlas, pane: &Pane, rows: &Folder) -> Option<Element<AtlasCommand>> {
    let above = || command(atlas, pane, Does::Up);
    let again = || command(atlas, pane, Does::ReadAgain);
    let page = match rows.phase() {
        Phase::Reading | Phase::Ready => return None,
        Phase::Waiting if !rows.keys().is_empty() => return None,
        Phase::Waiting => status_page("network-server", t!("atlas-waiting"))
            .description(t!("atlas-waiting-why"))
            .command(AtlasCommand::choice(
                t!("atlas-stop-waiting"),
                "dialog-blocked",
                AtlasCommand::Pane(pane.id(), Said::Stop),
            )),
        Phase::Stopped => status_page("network-server", t!("atlas-stopped")).command(again()),
        Phase::Closed { owner } => {
            let path = pane.path().unwrap_or("/").to_owned();
            let look = AtlasCommand::Pane(pane.id(), Said::Go(Where::Administrator(path)));
            status_page("lock", t!("atlas-closed"))
                .description(t!("atlas-closed-whose", owner = owner.as_str()))
                .command(AtlasCommand::choice(t!("atlas-look-as-administrator"), "shield", look))
        }
        Phase::Gone => status_page("folder", t!("atlas-gone")).command(above()),
        Phase::NotAFolder => {
            status_page("text-x-generic", t!("atlas-not-a-folder")).command(above())
        }
        Phase::Trouble(why) => status_page("dialog-warning", t!("atlas-unreadable"))
            .description(words::why(why))
            .command(again()),
        Phase::Refused(failure) => {
            let common = atlas.common.get();
            status_page("dialog-warning", t!("atlas-unreadable"))
                .description(words::refused(failure, common.places()))
                .command(again())
        }
    };
    Some(page.into_element())
}

/// What an empty list says.
pub fn nothing_here(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    // While nothing is known yet a word would only flash by.
    let Some(rows) = pane.rows().filter(|rows| *rows.phase() == Phase::Ready) else {
        return Element::empty();
    };
    let page = if *pane.place() == Where::Trash {
        status_page("user-trash", t!("atlas-trash-empty"))
    } else if rows.hidden_count() > 0 && !rows.shows_hidden() {
        status_page("folder", t!("atlas-only-hidden")).command(command(
            atlas,
            pane,
            Does::ShowHidden,
        ))
    } else if rows.may().change {
        let page = status_page("folder", t!("atlas-empty"));
        let page = page.command(command(atlas, pane, Does::NewFolder));
        if dukui::system::clipboard().has(DataKind::Files) {
            page.command(command(atlas, pane, Does::Paste))
        } else {
            page
        }
    } else {
        status_page("folder", t!("atlas-empty"))
    };
    page.into_element()
}

fn command(atlas: &Atlas, pane: &Pane, does: Does) -> AtlasCommand {
    let common = atlas.common.get();
    AtlasCommand::line(&atlas.around(&common, pane, &[], &[]).line(does), &About::Chosen)
}
