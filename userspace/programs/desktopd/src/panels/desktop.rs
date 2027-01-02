// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop of one screen: a clear panel under the windows, as large as
//! the work area, with the icons on it, their menus and the menu of the
//! ground between them.
//!
//! What the person does goes to the screen's [`Surface`], which is the model.
//! What changes the settings goes to the desk, and work on files to docd(8).
//! The panel is there with the icons hidden too, for a right press on the
//! ground.

mod acts;
mod add;
mod cell;
mod drag;
mod files;
mod menu;
mod shown;
mod step;
mod surface;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dukui::drag::{DataKind, DropData};
use dukui::layout::{Point, Rect};
use dukui::prelude::*;
use dukui::shell;
use dukui::shell::{
    Backdrop, Layer, Panel, PanelKeyboard, PanelPlace, ScreenId, ShellEvent, ShellKeyKind,
    ShellWindow, edge,
};
use dukui::{Attributes, Commands};
use file_kit::in_front::in_front;
use file_kit::list::{Folder, News};
use file_kit::names::Name;
use file_kit::paste::Came;
use file_kit::pictures::Wanted;
use file_kit::work::{Step, Working};
use settings_file::desktop::Sort;

use self::drag::{Asked, Moved};
use self::files::{Landing, Made};
use self::step::Moving;
use self::surface::{Field, surface};
use super::views::parts::{Lie, at as boxes, list};
use super::{Dragged, lines};
use crate::desk::{Desk, DeskCommand, DesktopCommand as Desked};
use crate::desktop_files::DesktopFiles;
use crate::desktop_icons::pointer::Held;
use crate::desktop_icons::{Deed, Id, Key, Surface};
use crate::files::Opens;
use crate::menus::Line;

/// What reaches a desktop.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DesktopCommand {
    /// The primary button went down, on an icon or on the ground.
    Press(Option<Id>, Point, Held),
    /// The pointer moved with it down.
    Move(Point),
    /// It came up.
    Up(Option<Id>),
    /// The pointer was lost, or Escape ended the frame.
    Cancel,
    /// A key, and whether Shift is held.
    Key(Key, bool),
    /// The menu is asked for with the secondary button.
    MenuAt(Option<Id>),
    /// The keyboard is on this icon.
    Focused(Id),
    /// The screen reader asks to open what this icon is.
    Open(Id),
    /// A line of a menu was chosen.
    Act(Line),
    /// The same of the menu of these icons.
    ActOn(Vec<Id>, Line),
    /// A menu opened in front of the desktop, or none is there.
    Covered(bool),
    /// The system told of a change.
    System(SystemEvent),
    /// The field of the name holds this.
    Name(String),
    /// Keep the name.
    KeepName,
    /// Leave the name as it was.
    LeaveName,
    /// Bring back what was removed.
    Undo,
    /// The time to undo is over.
    Due,
    /// The keys that move icons rest.
    Rested,
    /// Something was dropped on the ground.
    Drop(DropData),
    /// Something was dropped on this icon.
    DropOn(Id, DropData),
    /// Something was found about the Desktop folder.
    Files(News),
    /// docd told something of the work with this number.
    Work(u64, Step),
    /// Undo the act with this number.
    TakeBack(u64),
    /// The clipboard's files are here, or there are none any more.
    Pasted(Came),
    /// Open the folder with this path.
    OpenFolder(String),
    /// Copy the files with these paths into this folder.
    CopyTo(Vec<String>, String),
    /// The window server told something.
    Told(ShellEvent),
    /// The desktop's state changed.
    Desk,
    /// What shows here is to be brought up to what the models say.
    Look,
}

impl Commands for DesktopCommand {
    fn id(&self) -> &'static str {
        match self {
            DesktopCommand::Press(..) => "desktop.press",
            DesktopCommand::Move(_) => "desktop.move",
            DesktopCommand::Up(_) => "desktop.up",
            DesktopCommand::Cancel => "desktop.cancel",
            DesktopCommand::Key(..) => "desktop.key",
            DesktopCommand::MenuAt(_) => "desktop.menu-at",
            DesktopCommand::Focused(_) => "desktop.focused",
            DesktopCommand::Open(_) => "desktop.open",
            DesktopCommand::Act(_) => "desktop.act",
            DesktopCommand::ActOn(..) => "desktop.act-on",
            DesktopCommand::Covered(_) => "desktop.covered",
            DesktopCommand::Name(_) => "desktop.name",
            DesktopCommand::KeepName => "desktop.keep-name",
            DesktopCommand::LeaveName => "desktop.leave-name",
            DesktopCommand::Undo => "desktop.undo",
            DesktopCommand::Due => "desktop.due",
            DesktopCommand::System(_) => "desktop.system",
            DesktopCommand::Rested => "desktop.rested",
            DesktopCommand::Drop(_) => "desktop.drop",
            DesktopCommand::DropOn(..) => "desktop.drop-on",
            DesktopCommand::Files(_) => "desktop.files",
            DesktopCommand::Work(..) => "desktop.work",
            DesktopCommand::TakeBack(_) => "desktop.take-back",
            DesktopCommand::Pasted(_) => "desktop.pasted",
            DesktopCommand::OpenFolder(_) => "desktop.open-folder",
            DesktopCommand::CopyTo(..) => "desktop.copy-to",
            DesktopCommand::Told(_) => "desktop.told",
            DesktopCommand::Desk => "desktop.desk",
            DesktopCommand::Look => "desktop.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            DesktopCommand::Act(line) | DesktopCommand::ActOn(_, line) => lines::attributes(line),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            DesktopCommand::Act(line) | DesktopCommand::ActOn(_, line) => lines::message(line),
            DesktopCommand::Undo | DesktopCommand::TakeBack(_) => Some(t!("undo")),
            _ => None,
        }
    }
}

impl SetsValue<String> for DesktopCommand {
    fn with_value(self, name: String) -> DesktopCommand {
        DesktopCommand::Name(name)
    }
}

/// What a desktop has that the keyboard goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Ground,
    /// The icon at this place of the list.
    Icon(usize),
    Name,
    /// What holds the menu of files that were dropped with the other button.
    Dropped,
}

/// The desktop of one screen.
pub(super) struct Desktop {
    desk: Shared<Desk>,
    files: Shared<DesktopFiles>,
    screen: ScreenId,
    surface: Surface,
    /// Whether it is read from the right.
    mirrored: Arc<AtomicBool>,
    /// Where the button went down, for a drag.
    from: Point,
    /// The icons the keys are moving.
    moving: Option<Moving>,
    /// Whether the person works in a window.
    in_window: bool,
    /// Which [`Desk::ground`] shows.
    ground: u64,
    /// The Desktop folder, while its files show here.
    folder: Option<Folder>,
    /// The order that the settings had last.
    sort: Option<Sort>,
    /// The files whose facts were asked for: those that show.
    asked_for: Vec<Name>,
    /// The files whose pictures it asked for.
    pictured: Vec<Wanted>,
    /// The work on files that was asked for here.
    working: Working,
    /// The number of the work whose files are expected.
    expected_of: u64,
    /// The number of the work that had been asked for last when the person
    /// last chose icons.
    chosen_after: u64,
    /// Whether a menu is open in front of the desktop.
    is_covered: bool,
    /// The files that arrived while it was, for when it is gone.
    held: Option<Vec<Name>>,
    landing: Option<Landing>,
    made: Option<Made>,
    /// The name that a file was given here last, after the one it had, until
    /// it shows with it.
    named: Option<(Name, Name)>,
    asking: Option<Asked>,
}

/// The desktop of `screen`.
pub(super) fn on(screen: ScreenId) -> Window<Desktop> {
    let desktop = Desktop {
        desk: Shared::of_app(),
        files: Shared::of_app(),
        screen,
        surface: Surface::default(),
        mirrored: Arc::default(),
        from: Point::new(0.0, 0.0),
        moving: None,
        in_window: false,
        ground: 0,
        folder: None,
        sort: None,
        asked_for: Vec::new(),
        pictured: Vec::new(),
        working: Working::default(),
        expected_of: 0,
        chosen_after: 0,
        is_covered: false,
        held: None,
        landing: None,
        made: None,
        named: None,
        asking: None,
    };
    let place = PanelPlace {
        size: (0, 0),
        edges: edge::TOP | edge::BOTTOM | edge::LEFT | edge::RIGHT,
        margin: [0; 4],
        reserve: 0,
    };
    Window::new(desktop).panel(Panel {
        screen,
        layer: Layer::Background,
        name: "desktop",
        place,
        keyboard: PanelKeyboard::OnDemand,
        backdrop: Backdrop::None,
        dismiss: false,
        lent: false,
        unshared: false,
    })
}

impl Desktop {
    fn send(&self, command: Desked, cx: &mut Cx<Desktop>) {
        cx.send(&self.desk, DeskCommand::Desktop(command));
    }

    /// Has the keyboard on the icon of `id`, or on the ground.
    fn focus(&self, id: Option<&Id>, cx: &mut Cx<Desktop>) {
        let icons = self.icons(&self.desk.get());
        let found = id.and_then(|id| icons.iter().position(|icon| icon.id() == id));
        cx.focus(found.map_or(Part::Ground, Part::Icon));
    }

    fn press(&mut self, hit: Option<&Id>, at: Point, held: Held, cx: &mut Cx<Desktop>) {
        let other = self.surface.renaming().is_some_and(|renaming| Some(&renaming.id) != hit);
        if other && !self.keep_name(cx) {
            // Something is wrong with it, and the person went on.
            self.leave_name(cx);
        }
        let icons = self.icons(&self.desk.get());
        self.from = at;
        self.chosen_after = self.working.last();
        self.surface.down(hit, at, held, &icons);
        if self.surface.renaming().is_none() {
            self.focus(hit, cx);
        }
    }

    fn leave_name(&mut self, cx: &mut Cx<Desktop>) {
        self.surface.leave_name();
        self.forget_made(true, cx);
    }

    fn key(&mut self, key: &Key, shift: bool, cx: &mut Cx<Desktop>) {
        if self.surface.renaming().is_some() {
            return;
        }
        let icons = self.icons(&self.desk.get());
        let now = self.desk.get().steady().now();
        let deed = self.surface.key(key, shift, &icons, now, &|name| cx.words(name));
        let moves =
            matches!(key, Key::Arrow(_) | Key::Walk(_) | Key::Home | Key::End | Key::Letters(_));
        if moves || matches!(key, Key::Choose | Key::All) {
            self.chosen_after = self.working.last();
        }
        if moves {
            let focus = self.surface.focus().cloned();
            self.focus(focus.as_ref(), cx);
        }
        if let Some(deed) = deed {
            self.deed(deed, cx);
        }
    }

    fn told(&mut self, event: &ShellEvent, cx: &mut Cx<Desktop>) {
        if let ShellEvent::Windows(list) = event {
            let in_window = list.windows.iter().any(ShellWindow::active);
            if in_window == self.in_window {
                return cx.keep_view();
            }
            if in_window {
                self.surface.leave();
            }
            self.in_window = in_window;
            return;
        }
        let ShellEvent::Key(key) = event else { return cx.keep_view() };
        if key.kind != ShellKeyKind::Desk
            || self.desk.get().keyboard_desktop(key.screen) != self.screen
        {
            return cx.keep_view();
        }
        cx.take_keyboard();
        let icons = self.icons(&self.desk.get());
        self.surface.enter(&icons);
        let focus = self.surface.focus().cloned();
        self.focus(focus.as_ref(), cx);
    }
}

impl Component for Desktop {
    type Command = DesktopCommand;

    fn view(&self) -> Element<DesktopCommand> {
        let (desk, files) = (self.desk.get_by(Desk::ground), self.files.get());
        let icons = self.icons(&desk);
        let size = self.area(&desk);
        let rects = icons.iter().map(|icon| (icon.id().clone(), icon.rect)).collect();
        let cells = (0..icons.len())
            .map(|n| (icons[n].rect, Lie::Fill, self.icon(&desk, &files, &icons, n)));
        let placed = cells.chain(self.field(&desk, &icons)).chain(self.undo(&desk));
        let covered = in_front(DesktopCommand::Covered(true), DesktopCommand::Covered(false));
        let covered = (Rect::default(), Lie::Fill, covered);
        let placed = placed.chain(self.drop_menu()).chain([covered]).collect();
        let field = Field {
            icons: rects,
            frame: self.surface.frame(),
            typing: self.surface.renaming().is_some(),
            mirrored: self.mirrored.clone(),
        };
        let kinds = [DataKind::own::<Moved>(), DataKind::own::<Dragged>(), DataKind::Files];
        surface(field, list(t!("desktop-list"), boxes(size, true, placed)))
            .drag(Desktop::carry)
            .drag_with_secondary()
            .drag_preview(Desktop::copies)
            .drop(&kinds, DesktopCommand::Drop)
            .accepts(Desktop::ground_takes)
            .drop_words(Desktop::ground_words)
            .drop_unmarked()
            .context_menu(Desktop::ground_menu)
            .id(Part::Ground)
            .window_title(t!("desktop"))
    }

    fn start(&self, cx: &mut Cx<Desktop>) {
        cx.run_next(DesktopCommand::Look);
    }

    fn run(&mut self, command: DesktopCommand, cx: &mut Cx<Desktop>) {
        // What else the person does goes by the places as the file has them.
        let waits = matches!(
            command,
            DesktopCommand::Key(Key::Move(_), _)
                | DesktopCommand::Focused(_)
                | DesktopCommand::Covered(_)
                | DesktopCommand::Told(_)
                | DesktopCommand::Files(_)
                | DesktopCommand::Work(..)
                | DesktopCommand::Due
                | DesktopCommand::Desk
                | DesktopCommand::Look
        );
        if !waits {
            self.rest(cx);
        }
        match command {
            DesktopCommand::Press(hit, at, held) => self.press(hit.as_ref(), at, held, cx),
            DesktopCommand::Move(at) => {
                let icons = self.icons(&self.desk.get());
                self.surface.moved(at, &icons);
            }
            DesktopCommand::Up(hit) => {
                let (one_press, now) = {
                    let desk = self.desk.get();
                    (desk.icon_settings().one_press, desk.steady().now())
                };
                if let Some(deed) = self.surface.up(hit.as_ref(), now, one_press) {
                    self.deed(deed, cx);
                }
            }
            DesktopCommand::Cancel => self.surface.canceled(),
            DesktopCommand::Key(key, shift) => self.key(&key, shift, cx),
            DesktopCommand::MenuAt(hit) => self.surface.menu_at(hit.as_ref()),
            DesktopCommand::Focused(id) => self.surface.follow_focus(id),
            DesktopCommand::Open(id) => self.deed(Deed::Open(vec![id]), cx),
            DesktopCommand::Act(line) => self.act(line, cx),
            DesktopCommand::ActOn(ids, line) => self.act_on(ids, line, cx),
            DesktopCommand::Covered(is_covered) => {
                self.is_covered = is_covered;
                if let Some(names) = self.held.take_if(|_| !is_covered) {
                    self.arrived(names, cx);
                }
                cx.keep_view();
            }
            DesktopCommand::Name(name) => self.surface.typed_name(&name),
            DesktopCommand::KeepName => {
                let focus = self.surface.renaming().map(|renaming| renaming.id.clone());
                if self.keep_name(cx) {
                    self.focus(focus.as_ref(), cx);
                }
            }
            DesktopCommand::LeaveName => {
                let focus = self.surface.renaming().map(|renaming| renaming.id.clone());
                self.leave_name(cx);
                self.focus(focus.as_ref(), cx);
            }
            DesktopCommand::Undo => self.bring_back(cx),
            // It did its work above.
            DesktopCommand::Rested => {}
            DesktopCommand::Due => self.surface.expire(cx.now()),
            // A span that runs as the clock is set begins again, as its
            // timer is one of the wall clock.
            DesktopCommand::System(SystemEvent::ClockChanged) => {
                self.surface.restart_undo(cx.now());
                if let Some(moving) = &mut self.moving {
                    moving.restart(cx.now());
                }
            }
            DesktopCommand::System(_) => {}
            DesktopCommand::Drop(data) => self.dropped(&data, cx),
            DesktopCommand::DropOn(id, data) => self.dropped_on(&id, &data, cx),
            DesktopCommand::Files(news) => self.heard(news, cx),
            DesktopCommand::Work(number, step) => self.worked(number, step, cx),
            DesktopCommand::TakeBack(act) => self.take_back(act, cx),
            DesktopCommand::Pasted(came) => self.pasted(came, cx),
            DesktopCommand::OpenFolder(folder) => self.open(Opens::Folder(folder.into()), cx),
            DesktopCommand::CopyTo(paths, folder) => self.copy_to(paths, folder, cx),
            DesktopCommand::Told(event) => self.told(&event, cx),
            DesktopCommand::Desk if self.desk.get().ground() == self.ground => cx.keep_view(),
            DesktopCommand::Desk | DesktopCommand::Look => {
                self.ground = self.desk.get().ground();
                self.written();
                self.follow_files(cx);
                self.look(cx);
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<DesktopCommand> {
        let due = self.surface.removed().map(|removed| removed.until);
        let rests = self.moving.as_ref().and_then(Moving::due);
        subscriptions![
            shell::events(DesktopCommand::Told),
            system::events(DesktopCommand::System),
            changes(&self.desk, DesktopCommand::Desk),
            changes(&self.files, DesktopCommand::Look),
            self.folder.as_ref().map(|folder| folder.news(DesktopCommand::Files)),
            due.map(|due| at(due, |_| DesktopCommand::Due)),
            rests.map(|due| at(due, |_| DesktopCommand::Rested)),
        ]
    }
}
