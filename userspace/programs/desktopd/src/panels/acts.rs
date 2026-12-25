// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a line of a menu does, whichever panel shows it.

use dukui::prelude::*;
use dukui::shell::ScreenId;
use notifications::{Change, Request};

use super::center::notes::press;
use super::super_menu::{self, At};
use super::{edit, leave, remove, run, views};
use crate::desk::{Desk, DeskCommand};
use crate::menus::{Action, NoteAsk, RowAct};
use crate::notes::{self, Notes, NotesCommand};

/// Does what `action` asks, from a panel on `screen`: what opens a panel
/// opens it there, and the rest is the desk's.
pub(super) fn act<T: Component>(
    action: Action,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    match action {
        Action::Search => super_menu::open(&At::Top, screen, desk, cx),
        Action::AllApps => super_menu::open(&At::All, screen, desk, cx),
        Action::Details(id) => super_menu::open(&At::Details(id), screen, desk, cx),
        Action::Uninstall(id) => remove::open(id, screen, desk, cx),
        Action::Run => run::open(screen, desk, cx),
        Action::UpdateAndRestart => leave::open_to_update(screen, desk, cx),
        Action::RunLine { line, terminal } => run::start(&line, terminal, screen, desk, cx),
        Action::Edit(menu, lines) => edit::open(menu, lines, screen, None, desk, cx),
        Action::Session(ask) if leave::asks_first(ask) => leave::open(ask, screen, desk, cx),
        Action::EveryWindow => views::spread(screen, desk, cx),
        Action::Row(screen, RowAct::Name(place) | RowAct::NameShown(place)) => {
            views::overview(screen, Some(place as usize), desk, cx);
        }
        Action::Row(screen, RowAct::EveryDesktop) => views::overview(screen, None, desk, cx),
        Action::Notes(NoteAsk::Press(id, button)) => {
            press(id, Some(&button), screen, &Shared::of_app(), desk, cx);
        }
        Action::Notes(ask) => {
            let request = match ask {
                NoteAsk::Press(..) => return,
                NoteAsk::Show(app, show) => notes::choose(app, show),
                NoteAsk::Quiet(switch) => Request::Set { change: Change::DoNotDisturb(switch) },
                NoteAsk::Remove(id) => Request::Clear { ids: vec![id] },
                NoteAsk::Clear(ids) => Request::Clear { ids },
                NoteAsk::ClearAll => Request::ClearAll,
            };
            cx.send(&Shared::<Notes>::of_app(), NotesCommand::Ask(request));
        }
        action => {
            cx.send(desk, DeskCommand::Do(action));
        }
    }
}
