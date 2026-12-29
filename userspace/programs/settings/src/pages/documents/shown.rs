// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two lists as they show for what docd said: the versions of each app
//! with the room they take, and what was never saved.

use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::{TextAlign, Truncate};
use file_kit::names::{self, Units};
use file_work::versions::{AppUse, Drafted, VersionsUse};

use super::{Kept, KeptCommand, Question};
use crate::look::Ground;
use crate::pages::power::heading;
use crate::pages::startup::icon;
use crate::rows::labeled;

/// The icon of an app, across.
const ICON: f64 = 20.0;

/// How wide the bar of an app's room is, how high, and how wide the words
/// beside it are.
const BAR: f64 = 180.0;
const HIGH: f64 = 11.0;
const SIZE: f64 = 70.0;

/// The room between the parts of a row, and around all of them.
const BESIDE: f64 = 11.0;
const AROUND: f64 = 5.0;

/// The room between two rows of the page.
const BETWEEN: f64 = 10.0;

/// All that the page draws itself.
pub(super) fn parts(kept: &Kept) -> Element<KeptCommand> {
    let trouble = kept.trouble.clone().map(|why| {
        let bar = info_bar(InfoKind::Error, why).command(KeptCommand::Dismiss);
        bar.into_element().key("trouble")
    });
    let room = kept.room.as_ref().map(|room| versions(kept, room).key("room"));
    let drafts = kept.drafts.as_ref().map(|drafts| {
        let list = if drafts.is_empty() {
            text(t!("documents-none-unsaved")).caption().into_element()
        } else {
            let rows = drafts.iter().map(|drafted| {
                draft_row(kept, drafted).key((drafted.app.clone(), drafted.draft.id.clone()))
            });
            Ground::Edge.under(col(rows).spacing(0.0))
        };
        let heading = heading(t!("documents-never-saved"), false);
        col![heading, list].spacing(BETWEEN).into_element().key("drafts")
    });
    col![trouble, room, drafts].spacing(BETWEEN).dialog(question(kept))
}

fn size(kept: &Kept, bytes: u64) -> Text {
    let in_1024s = kept.store.get().files().in_1024s;
    names::size(bytes, if in_1024s { Units::Binary } else { Units::Thousand })
}

/// What all versions take and those of each app.
fn versions(kept: &Kept, room: &VersionsUse) -> Element<KeptCommand> {
    let most = size(kept, room.most);
    let said = if room.apps.is_empty() {
        t!("documents-room-none", most = most)
    } else {
        t!("documents-room-taken", size = size(kept, room.bytes), most = most)
    };
    let now = labeled(Some(&t!("documents-room-now")), text(said).into_element());
    let list = (!room.apps.is_empty()).then(|| {
        let rows = room.apps.iter().map(|app| app_row(kept, app, room.bytes).key(app.app.clone()));
        Ground::Edge.under(col(rows).spacing(0.0))
    });
    col![now, list].spacing(BETWEEN)
}

/// A row of either list: the picture of the app with the ID `app`, `said`
/// and what is beside it.
fn row_of(
    kept: &Kept,
    app: &str,
    said: Element<KeptCommand>,
    rest: Vec<Element<KeptCommand>>,
) -> Element<KeptCommand> {
    let store = kept.store.get();
    let its = store.app_of(app);
    let picture = match kept.icons.get(app) {
        Some(Some(icon)) => dukui::image::decorative(icon.clone()).into_element(),
        _ => decorative(icon(its.as_ref().map_or(app, |app| &app.id), false)),
    };
    let picture = picture.width(Length::Fixed(ICON)).height(Length::Fixed(ICON));
    let is_developed = its.is_some_and(|app| app.is_developed());
    let picture = if is_developed { app_icon::developed(picture, ICON) } else { picture };
    let all = [picture, said.width(Length::Fill)].into_iter().chain(rest);
    Ground::Line.under(row(all).spacing(BESIDE).align(Align::Center).padding(AROUND))
}

/// What the app with this ID is called in a line about its versions. Those that
/// were found again on a drive have none ([`AppUse::app`]).
fn versions_of(kept: &Kept, app: &str) -> Text {
    if app.is_empty() { t!("documents-of-unknown-app") } else { kept.store.get().called(app) }
}

/// What the versions of one app take of the `whole`.
fn app_row(kept: &Kept, app: &AppUse, whole: u64) -> Element<KeptCommand> {
    let name = if app.app.is_empty() {
        t!("documents-unknown-app")
    } else {
        kept.store.get().called(&app.app)
    };
    // A share of a bar needs few of the digits.
    let share = app.bytes as f64 / whole.max(1) as f64;
    let bar = meter(share, 0.0..=1.0)
        .into_element()
        .accessible_name(t!("documents-share", app = name.clone()))
        .width(Length::Fixed(BAR))
        .height(Length::Fixed(HIGH));
    let size = text(size(kept, app.bytes)).muted().text_align(TextAlign::End);
    let clear = button(KeptCommand::Ask(Question::Clear(app.app.clone())))
        .accessible_name(t!("documents-clear-of", app = versions_of(kept, &app.app)));
    let name = text(name).single_line().into_element();
    row_of(kept, &app.app, name, vec![bar, size.width(Length::Fixed(SIZE)), clear.into_element()])
}

/// Something that was never saved: what it begins with, and in which app,
/// when and how much it is.
fn draft_row(kept: &Kept, drafted: &Drafted) -> Element<KeptCommand> {
    let title = Text::data(&drafted.draft.title);
    let app = kept.store.get().called(&drafted.app);
    let changed = names::instant(drafted.draft.changed).date();
    let today = dukui::system::today();
    let when = match changed.days_until(today) {
        0 => "today",
        1 => "yesterday",
        _ => "before",
    };
    let day = names::day(changed, today);
    let about = if drafted.draft.detail.is_empty() {
        t!("documents-draft", app = app, when = when, day = day)
    } else {
        let holds = Text::data(&drafted.draft.detail);
        t!("documents-draft-holds", app = app, when = when, day = day, holds = holds)
    };
    let said = wrap![text(title.clone()).truncate(Truncate::End), text(about).muted(),]
        .spacing(Space::Tight);
    let open = button(KeptCommand::Open(drafted.clone()))
        .accessible_name(t!("documents-open-of", title = title.clone()));
    let delete = button(KeptCommand::Ask(Question::Delete(drafted.clone())))
        .accessible_name(t!("documents-delete-of", title = title));
    let both = row![open, delete].spacing(Space::Tight);
    row_of(kept, &drafted.app, said, vec![both])
}

/// What is asked before something goes for good.
fn question(kept: &Kept) -> Option<Dialog<KeptCommand>> {
    let question = kept.question.clone()?;
    let (ask, note, leave) = match &question {
        Question::Clear(app) => {
            let its = kept.room.iter().flat_map(|room| &room.apps).find(|its| its.app == *app)?;
            let note = t!("documents-clear-note", count = its.count, size = size(kept, its.bytes));
            let ask = t!("documents-clear-ask", app = versions_of(kept, app));
            (ask, note, t!("documents-clear-leave"))
        }
        Question::Delete(drafted) => {
            let title = Text::data(&drafted.draft.title);
            let ask = t!("documents-delete-ask", title = title);
            (ask, t!("documents-delete-note"), t!("documents-delete-leave"))
        }
    };
    let dialog = task_dialog(ask)
        .content(note)
        .button(KeptCommand::Do(question))
        .on_cancel(KeptCommand::Leave)
        .cancel_words(leave);
    Some(dialog)
}
