// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop of one screen: a clear panel under the windows, as large as
//! the work area, with the icons on it, their menus and the menu of the
//! ground between them.
//!
//! What the person does goes to the screen's [`Surface`], which is the model,
//! and what changes the settings goes to the desk. The panel is there with
//! the icons hidden too, for a right press on the ground.

mod add;
mod cell;
mod drag;
mod step;
mod surface;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui::drag::{DataKind, DropData};
use dukui::layout::{Point, Rect, Size};
use dukui::prelude::*;
use dukui::shell;
use dukui::shell::{
    Backdrop, Layer, Panel, PanelKeyboard, PanelPlace, ScreenId, ShellEvent, ShellKeyKind,
    ShellWindow, edge,
};
use dukui::{Attributes, Commands};
use settings_file::desktop::ICON_NAME_MOST;

use self::cell::{Cell, cell};
use self::drag::Moved;
use self::step::Moving;
use self::surface::{Field, surface};
use super::super_menu::{self, At as MenuAt};
use super::views::parts::{Lie, at as boxes, list};
use super::{Dragged, acts, app_icon, lay, lines};
use crate::desk::{Desk, DeskCommand, DesktopCommand as Desked};
use crate::desktop_icons::edit::Change;
use crate::desktop_icons::grid::{self, ABOVE, Grid, LINE, Placed, Rules as Drops};
use crate::desktop_icons::keys::by_order;
use crate::desktop_icons::pointer::Held;
use crate::desktop_icons::{Deed, Icon, Key, Surface};
use crate::icons::Side;
use crate::look::{Ground, ground, words};
use crate::menus::{self, Action, Entry, IconsAct, Line};

/// The room of the line that offers to undo a removal.
const UNDO: Size = Size::new(300.0, 40.0);

/// What reaches a desktop.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DesktopCommand {
    /// The primary button went down, on an icon or on the ground.
    Press(Option<String>, Point, Held),
    /// The pointer moved with it down.
    Move(Point),
    /// It came up.
    Up(Option<String>),
    /// The pointer was lost, or Escape ended the frame.
    Cancel,
    /// A key, and whether Shift is held.
    Key(Key, bool),
    /// The menu is asked for with the secondary button.
    MenuAt(Option<String>),
    /// The keyboard is on this icon.
    Focused(String),
    /// The screen reader asks to open this icon's app.
    Open(String),
    /// A line of a menu was chosen.
    Act(Line),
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
    /// Something was dropped.
    Drop(DropData),
    /// The window server told something.
    Told(ShellEvent),
    /// The desktop's state changed.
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
            DesktopCommand::Name(_) => "desktop.name",
            DesktopCommand::KeepName => "desktop.keep-name",
            DesktopCommand::LeaveName => "desktop.leave-name",
            DesktopCommand::Undo => "desktop.undo",
            DesktopCommand::Due => "desktop.due",
            DesktopCommand::System(_) => "desktop.system",
            DesktopCommand::Rested => "desktop.rested",
            DesktopCommand::Drop(_) => "desktop.drop",
            DesktopCommand::Told(_) => "desktop.told",
            DesktopCommand::Look => "desktop.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            DesktopCommand::Act(line) => lines::attributes(line),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            DesktopCommand::Act(line) => lines::message(line),
            DesktopCommand::Undo => Some(t!("undo")),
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
}

/// The desktop of one screen.
pub(super) struct Desktop {
    desk: Shared<Desk>,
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
}

/// The desktop of `screen`.
pub(super) fn on(screen: ScreenId) -> Window<Desktop> {
    let desktop = Desktop {
        desk: Shared::of_app(),
        screen,
        surface: Surface::default(),
        mirrored: Arc::default(),
        from: Point::new(0.0, 0.0),
        moving: None,
        in_window: false,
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
    })
}

impl Desktop {
    /// How large the panel is: what the taskbar leaves of its screen.
    fn area(&self, desk: &Desk) -> Size {
        let text = system::accessibility().text_size();
        let (width, height) = lay::work_area(desk, self.screen).size();
        Size::new(f64::from(width) / text, f64::from(height) / text)
    }

    fn grid(&self, desk: &Desk) -> Grid {
        Grid::new(self.area(desk), desk.icon_settings().size)
    }

    fn rules(desk: &Desk) -> Drops {
        let icons = desk.icon_settings();
        Drops { grid: icons.grid, arrange: icons.arrange }
    }

    /// The icons as this screen shows them, in the grid's order.
    fn icons(&self, desk: &Desk) -> Vec<Icon> {
        if !desk.icons_on(self.screen) {
            return Vec::new();
        }
        let grid = self.grid(desk);
        let items = desk.desktop_items();
        let own: Vec<_> = items.iter().map(|icon| icon.item.at).collect();
        let places = grid.place(&own, Self::rules(desk));
        let mut icons: Vec<Icon> = items
            .into_iter()
            .zip(places)
            .map(|(icon, at)| {
                let drifts = icon.item.at.is_none();
                let mut placed = Placed { launcher: icon.item.launcher, at, drifts };
                if let Some(moved) = self.moving.as_ref().and_then(|m| m.of(&placed.launcher)) {
                    placed.at = moved;
                }
                Icon { rect: grid.rect(placed.at), placed, name: icon.name }
            })
            .collect();
        icons.sort_by(by_order);
        icons
    }

    fn placed(&self, desk: &Desk) -> Vec<Placed> {
        self.icons(desk).into_iter().map(|icon| icon.placed).collect()
    }

    fn send(&self, command: Desked, cx: &mut Cx<Desktop>) {
        cx.send(&self.desk, DeskCommand::Desktop(command));
    }

    /// Has the keyboard on the icon of `launcher`, or on the ground.
    fn focus(&self, launcher: Option<&str>, cx: &mut Cx<Desktop>) {
        let icons = self.icons(&self.desk.get());
        let found = launcher.and_then(|id| icons.iter().position(|icon| icon.launcher() == id));
        cx.focus(found.map_or(Part::Ground, Part::Icon));
    }

    fn deed(&mut self, deed: Deed, cx: &mut Cx<Desktop>) {
        // An administrator's list takes no change, so none is offered.
        let changes = matches!(deed, Deed::Rename(_) | Deed::Remove(_) | Deed::Move(..));
        if changes && menus::desktop::fixed(self.desk.get().settings(), "items") {
            return;
        }
        match deed {
            Deed::Open(apps) => self.send(Desked::Open(apps), cx),
            Deed::Rename(id) => {
                let icons = self.icons(&self.desk.get());
                self.surface.rename(&id, &icons);
                cx.focus(Part::Name);
            }
            Deed::Remove(ids) => self.remove(&ids, cx),
            Deed::Details(id) => {
                super_menu::open(&MenuAt::Details(id), self.screen, &self.desk, cx);
            }
            Deed::Move(way, ids) => self.step(way, ids, cx),
            Deed::Undo => self.bring_back(cx),
        }
    }

    fn bring_back(&mut self, cx: &mut Cx<Desktop>) {
        if let Some(change) = self.surface.undo() {
            self.send(Desked::Change(change), cx);
        }
    }

    /// Takes the icons of `ids` off, and offers to undo that.
    fn remove(&mut self, ids: &[String], cx: &mut Cx<Desktop>) {
        let (icons, items, arrange) = {
            let desk = self.desk.get();
            let set = desk.icon_settings();
            (self.icons(&desk), set.items.clone(), set.arrange)
        };
        let Some(first) = icons.iter().find(|icon| ids.contains(&icon.placed.launcher)) else {
            return;
        };
        let mut taken = Change::taken(&items, ids);
        let mut kept = Vec::new();
        if !arrange {
            for (_, item) in &mut taken {
                let placed = icons.iter().find(|icon| icon.placed.launcher == item.launcher);
                item.at = item.at.or(placed.map(|icon| icon.placed.at));
            }
            let placed: Vec<_> = icons.iter().map(|icon| icon.placed.clone()).collect();
            kept = grid::kept(&placed, ids);
        }
        self.surface.took(taken, first.rect, cx.now());
        self.send(Desked::Change(Change::Remove(ids.to_vec(), kept)), cx);
        cx.announce(t!("removed-said"));
    }

    fn act(&mut self, line: Line, cx: &mut Cx<Desktop>) {
        let Some(action) = line.action else { return };
        let Action::Icons(act) = action else {
            acts::act(action, self.screen, &self.desk, cx);
            return;
        };
        match act {
            IconsAct::Rename(id) => self.deed(Deed::Rename(id), cx),
            IconsAct::Remove(ids) => self.remove(&ids, cx),
            IconsAct::Details(id) => self.deed(Deed::Details(id), cx),
            IconsAct::AddDialog => add::open(self.screen, &self.desk, cx),
            act => {
                // Each of these keeps the icons where they are now.
                let change = {
                    let desk = self.desk.get();
                    let placed = self.placed(&desk);
                    match act {
                        IconsAct::Arrange(true) => {
                            let order = placed.into_iter().map(|icon| icon.launcher).collect();
                            Some(Change::Order(order))
                        }
                        IconsAct::Grid(true) => Some(grid::lined_up(&self.grid(&desk), &placed)),
                        _ => None,
                    }
                };
                if let Some(change) = change {
                    self.send(Desked::Change(change), cx);
                }
                if let Some(command) = Desked::of(act) {
                    self.send(command, cx);
                }
            }
        }
    }

    fn keep_name(&mut self, cx: &mut Cx<Desktop>) {
        let own = |id: &str| {
            let desk = self.desk.get();
            let app = desk.apps().get(id);
            app.map_or_else(String::new, |app| app.launcher.name.clone())
        };
        if let Some(change) = self.surface.keep_name(own) {
            self.send(Desked::Change(change), cx);
        }
    }

    fn press(&mut self, hit: Option<&str>, at: Point, held: Held, cx: &mut Cx<Desktop>) {
        let other = self.surface.renaming().is_some_and(|r| Some(r.launcher.as_str()) != hit);
        if other {
            self.keep_name(cx);
        }
        let icons = self.icons(&self.desk.get());
        self.from = at;
        self.surface.down(hit, at, held, &icons);
        if self.surface.renaming().is_none() {
            self.focus(hit, cx);
        }
    }

    fn key(&mut self, key: &Key, shift: bool, cx: &mut Cx<Desktop>) {
        if self.surface.renaming().is_some() {
            return;
        }
        let icons = self.icons(&self.desk.get());
        let deed = self.surface.key(key, shift, &icons, self.desk.get().steady().now());
        let moves =
            matches!(key, Key::Arrow(_) | Key::Walk(_) | Key::Home | Key::End | Key::Letters(_));
        if moves {
            let focus = self.surface.focus().map(str::to_owned);
            self.focus(focus.as_deref(), cx);
        }
        if let Some(deed) = deed {
            self.deed(deed, cx);
        }
    }

    /// What is dropped at `point`: icons of the desktop, or an app from
    /// elsewhere.
    fn dropped(&mut self, data: &DropData, cx: &mut Cx<Desktop>) {
        let mut point = data.point();
        let change = {
            let desk = self.desk.get();
            if !desk.icons_on(self.screen) {
                return;
            }
            if self.mirrored.load(Ordering::Relaxed) {
                point.x = self.area(&desk).width - point.x;
            }
            let (grid, placed) = (self.grid(&desk), self.placed(&desk));
            let rules = Self::rules(&desk);
            if let Some(moved) = data.own::<Moved>() {
                let by = point - moved.from();
                grid::dropped(&grid, rules, &placed, &moved.launchers, (&moved.pressed, by))
            } else if let Some(app) = data.own::<Dragged>() {
                let launcher = app.launcher;
                match placed.iter().find(|icon| icon.launcher == launcher) {
                    Some(there) => {
                        let middle = grid.rect(there.at).center();
                        let moved = [launcher.clone()];
                        grid::dropped(&grid, rules, &placed, &moved, (&launcher, point - middle))
                    }
                    None => Some(grid::added(&grid, rules, &placed, &launcher, point)),
                }
            } else {
                None
            }
        };
        self.surface.canceled();
        if let Some(change) = change {
            self.send(Desked::Change(change), cx);
        }
    }

    fn told(&mut self, event: &ShellEvent, cx: &mut Cx<Desktop>) {
        if let ShellEvent::Windows(list) = event {
            let in_window = list.windows.iter().any(ShellWindow::active);
            if in_window && !self.in_window {
                self.surface.leave();
            }
            self.in_window = in_window;
        }
        let ShellEvent::Key(key) = event else { return };
        if key.kind != ShellKeyKind::Desk
            || self.desk.get().keyboard_desktop(key.screen) != self.screen
        {
            return;
        }
        cx.take_keyboard();
        let icons = self.icons(&self.desk.get());
        self.surface.enter(&icons);
        let focus = self.surface.focus().map(str::to_owned);
        self.focus(focus.as_deref(), cx);
    }

    /// The icon number `n` of `icons`, with its menu.
    fn icon(&self, desk: &Desk, icons: &[Icon], n: usize) -> Element<DesktopCommand> {
        let icon = &icons[n];
        let id = icon.launcher();
        let size = desk.icon_settings().size;
        let side = f64::from(size);
        let renaming = self.surface.renaming().is_some_and(|r| r.launcher == id);
        let words = if renaming { "" } else { &icon.name };
        let shaded = desk.bright_under(self.screen, self.under_name(desk, icon.rect, side));
        let chosen = self.surface.is_chosen(id);
        let shown = Cell {
            launcher: id.to_owned(),
            name: Text::data(&icon.name),
            icon: side,
            chosen,
            resting: self.in_window,
            shaded,
            position: (n + 1, icons.len()),
        };
        let with = if chosen { self.surface.chosen(icons) } else { vec![id.to_owned()] };
        let menu = menu_of(move |desk| {
            menus::desktop::icon(&with, desk.apps(), desk.settings(), desk.rules())
        });
        cell(shown, picture(desk, id), name(words))
            .context_menu(menu)
            .id(Part::Icon(n))
            .key(id.to_owned())
    }

    /// Where the name of the icon in `cell` lies, in the points of the
    /// screen.
    fn under_name(&self, desk: &Desk, cell: Rect, icon: f64) -> Rect {
        let text = system::accessibility().text_size();
        let left = if self.mirrored.load(Ordering::Relaxed) {
            self.area(desk).width - cell.right()
        } else {
            cell.left()
        };
        let top = cell.top() + ABOVE + icon;
        let free = lay::work_area(desk, self.screen);
        Rect::new(
            Point::new(f64::from(free.left) + left * text, f64::from(free.top) + top * text),
            Size::new(cell.width() * text, 2.0 * LINE * text),
        )
    }

    /// The field that types a name, over the name of its icon.
    fn field(&self, desk: &Desk, icons: &[Icon]) -> Option<(Rect, Lie, Element<DesktopCommand>)> {
        let renaming = self.surface.renaming()?;
        let icon = icons.iter().find(|icon| icon.launcher() == renaming.launcher)?;
        let top = icon.rect.top() + ABOVE + f64::from(desk.icon_settings().size);
        let place = Rect::new(
            Point::new((icon.rect.left() - 12.0).max(0.0), top),
            Size::new(icon.rect.width() + 24.0, 28.0),
        );
        let field = text_field(&renaming.text, DesktopCommand::Name)
            .on_submit(DesktopCommand::KeepName)
            .on_cancel(DesktopCommand::LeaveName)
            .max_length(ICON_NAME_MOST)
            .selected()
            .width(Length::Fill)
            .into_element()
            .accessible_name(t!("name-of-icon"))
            .initial_focus()
            .id(Part::Name)
            .key("name");
        Some((place, Lie::Fill, field))
    }

    /// The line that offers to undo, where the icon was.
    fn undo(&self, desk: &Desk) -> Option<(Rect, Lie, Element<DesktopCommand>)> {
        let removed = self.surface.removed()?;
        let area = self.area(desk);
        let within = |at: f64, most: f64| at.min(most).max(0.0);
        let corner = Point::new(
            within(removed.at.left(), area.width - UNDO.width),
            within(removed.at.top(), area.height - UNDO.height),
        );
        let said = words(t!("removed-from-desktop")).halo().into_element();
        let line = row![said, spacer().width(Length::Fill), button(DesktopCommand::Undo)]
            .spacing(8.0)
            .padding(8.0)
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .scheme(desk.on_frame());
        Some((Rect::new(corner, UNDO), Lie::Fill, ground(Ground::Frame, line).key("undo")))
    }
}

/// The menu of `entries`, made when it opens: every icon has one.
fn menu_of(
    entries: impl Fn(&Desk) -> Vec<Entry> + 'static,
) -> impl Fn(&Desktop) -> Menu<DesktopCommand> + 'static {
    move |desktop| {
        let desk = desktop.desk.get();
        lines::menu(&desk, entries(&desk), DesktopCommand::Act)
    }
}

/// The picture of the icon of `launcher`.
fn picture(desk: &Desk, launcher: &str) -> Element<DesktopCommand> {
    let size = desk.icon_settings().size;
    app_icon(desk, Some(launcher), Side::Desktop(size as u16), f64::from(size))
}

/// The name under an icon.
fn name(words: &str) -> Element<DesktopCommand> {
    let words = crate::look::words(Text::data(words)).style(TextStyle::caption());
    words.two_lines(LINE).centered().halo().into_element()
}

impl Component for Desktop {
    type Command = DesktopCommand;

    fn view(&self) -> Element<DesktopCommand> {
        let desk = self.desk.get();
        let icons = self.icons(&desk);
        let size = self.area(&desk);
        let rects = icons.iter().map(|icon| (icon.launcher().to_owned(), icon.rect)).collect();
        let cells =
            (0..icons.len()).map(|n| (icons[n].rect, Lie::Fill, self.icon(&desk, &icons, n)));
        let placed = cells.chain(self.field(&desk, &icons)).chain(self.undo(&desk)).collect();
        let field = Field {
            icons: rects,
            frame: self.surface.frame(),
            typing: self.surface.renaming().is_some(),
            mirrored: self.mirrored.clone(),
        };
        let ground = surface(field, list(t!("desktop-list"), boxes(size, true, placed)));
        let menu =
            menu_of(|desk| menus::desktop::ground(desk.apps(), desk.settings(), desk.rules()));
        ground
            .drag(Desktop::carry)
            .drag_preview(Desktop::copies)
            .drop(&[DataKind::own::<Moved>(), DataKind::own::<Dragged>()], DesktopCommand::Drop)
            .drop_unmarked()
            .context_menu(menu)
            .id(Part::Ground)
    }

    fn run(&mut self, command: DesktopCommand, cx: &mut Cx<Desktop>) {
        // What else the person does goes by the places as the file has them.
        let waits = matches!(
            command,
            DesktopCommand::Key(Key::Move(_), _)
                | DesktopCommand::Focused(_)
                | DesktopCommand::Told(_)
                | DesktopCommand::Due
                | DesktopCommand::Look
        );
        if !waits {
            self.rest(cx);
        }
        match command {
            DesktopCommand::Press(hit, at, held) => self.press(hit.as_deref(), at, held, cx),
            DesktopCommand::Move(at) => {
                let icons = self.icons(&self.desk.get());
                self.surface.moved(at, &icons);
            }
            DesktopCommand::Up(hit) => {
                let (one_press, now) = {
                    let desk = self.desk.get();
                    (desk.icon_settings().one_press, desk.steady().now())
                };
                if let Some(deed) = self.surface.up(hit.as_deref(), now, one_press) {
                    self.deed(deed, cx);
                }
            }
            DesktopCommand::Cancel => self.surface.canceled(),
            DesktopCommand::Key(key, shift) => self.key(&key, shift, cx),
            DesktopCommand::MenuAt(hit) => self.surface.menu_at(hit.as_deref()),
            DesktopCommand::Focused(id) => self.surface.follow_focus(&id),
            DesktopCommand::Open(id) => self.send(Desked::Open(vec![id]), cx),
            DesktopCommand::Act(line) => self.act(line, cx),
            DesktopCommand::Name(name) => self.surface.typed_name(&name),
            DesktopCommand::KeepName => {
                let focus = self.surface.renaming().map(|r| r.launcher.clone());
                self.keep_name(cx);
                self.focus(focus.as_deref(), cx);
            }
            DesktopCommand::LeaveName => {
                let focus = self.surface.renaming().map(|r| r.launcher.clone());
                self.surface.leave_name();
                self.focus(focus.as_deref(), cx);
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
            DesktopCommand::Told(event) => self.told(&event, cx),
            DesktopCommand::Look => {
                self.written();
                let icons = self.icons(&self.desk.get());
                self.surface.keep(&icons);
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<DesktopCommand> {
        let due = self.surface.removed().map(|removed| removed.until);
        let rests = self.moving.as_ref().and_then(Moving::due);
        subscriptions![
            shell::events(DesktopCommand::Told),
            system::events(DesktopCommand::System),
            changes(&self.desk, DesktopCommand::Look),
            due.map(|due| at(due, |_| DesktopCommand::Due)),
            rests.map(|due| at(due, |_| DesktopCommand::Rested)),
        ]
    }
}
