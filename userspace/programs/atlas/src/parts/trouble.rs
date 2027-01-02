// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands in place of the files when there are none, or when the
//! folder cannot be read: what is the matter, and what can be done.

use dukui::StatusPage;
use dukui::format;
use dukui::prelude::*;
use file_kit::list::{Folder, Only, Phase};
use file_kit::menus::{Does, Line};
use file_kit::names;
use file_kit::phones;
use file_kit::places::{SERVER, Where, computer_of, phone_of};
use file_kit::search::{Search, Within};
use file_kit::work::words;
use file_work::network::State;

use crate::commands::{AtlasCommand, Said};
use crate::connecting::OnConnecting;
use crate::network;
use crate::pane::Pane;
use crate::parts::name_at;
use crate::programs;
use crate::searching::{OnSearch, says};
use crate::window::Atlas;

/// What shows in place of the rows of `pane`, if they cannot be there.
pub fn instead(atlas: &Atlas, pane: &Pane, rows: &Folder) -> Option<Element<AtlasCommand>> {
    if let Some(page) = not_reached(atlas, pane, rows) {
        return Some(page.into_element());
    }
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
        // Nobody here is an administrator there.
        Phase::Closed { .. } if network::is_at(pane.place()) => {
            status_page("dialog-blocked", t!("atlas-closed")).description(t!("atlas-closed-there"))
        }
        Phase::Closed { owner } => {
            let path = pane.path().unwrap_or("/").to_owned();
            let look = AtlasCommand::Pane(pane.id(), Said::Go(Where::Administrator(path)));
            let page = status_page("dialog-blocked", t!("atlas-closed"))
                .description(t!("atlas-closed-whose", owner = owner.as_str()));
            // A program gets what the person may open, and no more.
            if atlas.chooser.is_some() {
                return Some(page.into_element());
            }
            page.command(AtlasCommand::choice(t!("atlas-look-as-administrator"), "shield", look))
        }
        Phase::Gone => match pane.was() {
            Some(was) => {
                let now = AtlasCommand::Pane(pane.id(), Said::Go(Where::Folder(was.now())));
                status_page("folder", t!("atlas-earlier-cleared"))
                    .description(t!("atlas-earlier-cleared-why"))
                    .command(AtlasCommand::choice(t!("atlas-earlier-back"), "folder", now))
            }
            None => gone(atlas, pane),
        },
        Phase::NotAFolder => {
            with_way_out(atlas, pane, status_page("text-x-generic", t!("atlas-not-a-folder")))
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

/// A folder on another computer that is not reached: it asks who the person
/// is, or is away, or nobody is connected to it any more.
fn not_reached(atlas: &Atlas, pane: &Pane, rows: &Folder) -> Option<StatusPage<AtlasCommand>> {
    if matches!(rows.phase(), Phase::Reading | Phase::Ready | Phase::Waiting) {
        return None;
    }
    let path = pane.path().filter(|_| network::is_at(pane.place()))?;
    let common = atlas.common.get();
    let again = |said: &OnConnecting| {
        let words = said.words().unwrap_or_else(crate::words::none);
        let again = AtlasCommand::Connecting(OnConnecting::Again(pane.id()));
        AtlasCommand::choice(words, None, again)
    };
    let Some(place) = common.others().place_of(path) else {
        let name = common.places().words(path);
        return Some(status_page(SERVER, t!("atlas-place-gone", place = name)));
    };
    let computer = format::file_name(&place.address.host).into_owned();
    match place.state {
        State::AsksWho => Some(
            status_page("lock", t!("atlas-place-asks", computer = computer))
                .command(again(&OnConnecting::SignIn)),
        ),
        State::Unreachable => Some(
            status_page(SERVER, t!("atlas-place-away", computer = computer))
                .description(t!("atlas-place-away-why"))
                .command(again(&OnConnecting::TryAgain)),
        ),
        // Whatever it is, it is a matter of that folder.
        State::Waiting | State::Connected => None,
    }
}

/// A folder that is gone: with its drive, into the Trash, or nobody knows
/// where.
fn gone(atlas: &Atlas, pane: &Pane) -> StatusPage<AtlasCommand> {
    let common = atlas.common.get();
    let drive = pane.path().and_then(file_kit::places::drive_of);
    if let Some(phone) = drive.filter(|top| !common.is_plugged_in(top)).and_then(phone_of) {
        let name = common.places().words(phone);
        return status_page(common.places().icon(phone), t!("atlas-photos-gone", name = name))
            .description(t!("atlas-photos-gone-why"));
    }
    if let Some(drive) = drive.filter(|top| !common.is_plugged_in(top)) {
        let drive = common.places().drive_words(drive);
        return status_page("drive-removable-media-usb", t!("atlas-taken-out", drive = drive))
            .description(t!("atlas-taken-out-why"));
    }
    let Some(thrown) = pane.thrown() else {
        return with_way_out(atlas, pane, status_page("folder", t!("atlas-gone")));
    };
    let page = status_page("user-trash", t!("atlas-gone-thrown"));
    let page = match thrown.when.map(names::instant) {
        Some(when) => {
            page.description(t!("atlas-gone-since", since = names::since(when, atlas.now)))
        }
        None => page.description(t!("atlas-gone-in-trash")),
    };
    let back = AtlasCommand::Pane(pane.id(), Said::PutBack);
    with_way_out(
        atlas,
        pane,
        page.command(AtlasCommand::choice(t!("atlas-put-it-back"), "edit-undo", back)),
    )
}

/// `page` with a button for the folder above.
fn with_way_out(
    atlas: &Atlas,
    pane: &Pane,
    page: StatusPage<AtlasCommand>,
) -> StatusPage<AtlasCommand> {
    let Some((above, _)) = atlas.above_of(pane) else { return page };
    let (name, _) = name_at(&above, atlas.common.get().places(), atlas.now);
    let words = t!("atlas-go-to", place = name);
    let go = AtlasCommand::Pane(pane.id(), Said::Go(above));
    page.command(AtlasCommand::choice(words, "go-up", go))
}

/// What an empty list says.
pub fn nothing_here(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    // While nothing is known yet a word would only flash by.
    let Some(rows) = pane.rows().filter(|rows| *rows.phase() == Phase::Ready) else {
        return Element::empty();
    };
    if let Some(search) = pane.search() {
        return nothing_found(pane, search, rows).into_element();
    }
    let common = atlas.common.get();
    let phone = pane.path().and_then(|path| common.phone(path)).filter(|phone| !phone.is_open);
    let computer = pane.path().and_then(computer_of);
    // A chooser for a folder lists nothing else, and there may be files.
    let chooses = atlas.chooser.as_ref().map(|chooser| chooser.only());
    let folders = matches!(chooses, Some(Only::Folders));
    let only = |words| if folders { t!("atlas-no-folders") } else { words };
    let page = if pane.is_sifted() && !pane.sifted().is_empty() {
        status_page("edit-find", t!("atlas-search-nothing"))
    } else if let Some((title, below)) = phone.and_then(phones::words::closed) {
        let icon = pane.path().map_or("phone", |path| common.places().icon(path));
        status_page(icon, title).description(below)
    } else if let Some(computer) = computer {
        let computer = format::file_name(computer).into_owned();
        status_page(SERVER, t!("atlas-empty-computer", computer = computer))
    } else if *pane.place() == Where::Recent {
        nothing_opened(atlas)
    } else if *pane.place() == Where::Trash {
        status_page("user-trash", t!("atlas-trash-empty"))
    } else if *pane.place() == Where::Shared {
        status_page("system-users", t!("atlas-shared-empty"))
            .description(t!("atlas-shared-empty-why"))
    } else if rows.hidden_count() > 0 && !rows.shows_hidden() {
        let show = named(atlas, pane, Does::ShowHidden, t!("atlas-show-them"));
        status_page("folder", only(t!("atlas-only-hidden")))
            .description(t!("atlas-only-hidden-count", count = rows.hidden_count()))
            .command(show)
    } else if rows.may().change && pane.was().is_none() {
        let page = status_page("folder", only(t!("atlas-empty")));
        let new = named(atlas, pane, Does::NewFolder, t!("atlas-new-folder"));
        let page = page.command(new);
        if dukui::system::clipboard().has(DataKind::Files) {
            page.command(command(atlas, pane, Does::Paste))
        } else {
            page
        }
    } else {
        status_page("folder", only(t!("atlas-empty")))
    };
    page.into_element()
}

/// What is said where no file was opened lately, or where the person does
/// not want them to be listed.
fn nothing_opened(atlas: &Atlas) -> StatusPage<AtlasCommand> {
    if atlas.common.get().lists_recent() {
        return status_page("text-x-generic", t!("atlas-recent-empty"));
    }
    let settings = AtlasCommand::OpenSettings(programs::SUPER_MENU_PAGE);
    let settings = AtlasCommand::choice(t!("atlas-open-settings"), "preferences-system", settings);
    status_page("text-x-generic", t!("atlas-recent-off"))
        .description(t!("atlas-recent-off-how"))
        .command(settings)
}

/// What is said where nothing fits, or nothing is asked for yet.
fn nothing_found(pane: &Pane, search: &Search, rows: &Folder) -> StatusPage<AtlasCommand> {
    if search.is_empty() {
        return status_page("edit-find", t!("atlas-search-empty"))
            .description(t!("atlas-search-empty-how"));
    }
    if !rows.progress().is_done {
        return status_page("edit-find", t!("atlas-search-begins"));
    }
    // "Nothing found" does not stand alone where something was not looked at.
    let why = rows.progress().note(search).unwrap_or_else(|| t!("atlas-search-nothing-how"));
    let page = status_page("edit-find", t!("atlas-search-nothing")).description(why);
    if search.within == Within::Everywhere {
        return page;
    }
    let everywhere = says(pane.id(), OnSearch::Within(Within::Everywhere));
    let back = AtlasCommand::Pane(pane.id(), Said::LookBack(search.folder.clone()));
    let page =
        page.command(AtlasCommand::choice(t!("atlas-search-everywhere"), "computer", everywhere));
    // In the home as a whole there are too many folders to look into.
    if search.within != Within::Folder {
        return page;
    }
    page.command(AtlasCommand::choice(t!("atlas-search-earlier"), "clock", back))
}

fn command(atlas: &Atlas, pane: &Pane, does: Does) -> AtlasCommand {
    let common = atlas.common.get();
    AtlasCommand::line(&atlas.around(&common, pane, &[], &[]).line(does), &pane.about())
}

/// The same in the words of the page it stands on.
fn named(atlas: &Atlas, pane: &Pane, does: Does, words: Text) -> AtlasCommand {
    let common = atlas.common.get();
    let line = atlas.around(&common, pane, &[], &[]).line(does);
    AtlasCommand::line(&Line { words, ..line }, &pane.about())
}
