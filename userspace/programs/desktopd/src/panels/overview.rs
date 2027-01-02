// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel of the desktops' overview, over the windows that the window
//! server moves: the ember around the chosen window, the row of desktops with
//! their pictures and names, the field a name is typed in, and a desktop's
//! menu. Where each thing lies, and what a press on it does, is
//! [`crate::overview`]'s.

mod look;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui::prelude::*;
use dukui::shell::{ScreenId, desktop_picture};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands};

use self::look::{Decor, Item, Kind, decor, item, pointed};
use super::views::parts::{Backing, GLOW, Lie, Takes, at, backed, list, surface};
use super::views::{on_plate, spoken};
use super::{lines, over, spread};
use crate::desk::{Desk, DeskCommand, ViewCommand};
use crate::look::{cross, words};
use crate::menus::{self, Action, Line};
use crate::overview::row::Row;
use crate::overview::{Choice, Input, Overview, Thing, cross as cross_at};
use crate::spread::places::Direction;
use crate::views::View;

/// How high the field for a name is.
const FIELD: f64 = 24.0;

/// The narrowest field, which a name needs.
const FIELD_WIDE: f64 = 140.0;

/// What reaches the panel.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum OverviewCommand {
    /// Something the person did.
    Do(Input),
    /// The field holds this.
    Typed(String),
    /// A line of a desktop's menu.
    Act(Box<Line>),
    /// The Menu key.
    Menu,
    /// The desktop's state changed.
    Look,
}

impl Commands for OverviewCommand {
    fn id(&self) -> &'static str {
        match self {
            OverviewCommand::Do(_) => "overview.do",
            OverviewCommand::Typed(_) => "overview.typed",
            OverviewCommand::Act(_) => "overview.act",
            OverviewCommand::Menu => "overview.menu",
            OverviewCommand::Look => "overview.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            OverviewCommand::Act(line) => lines::attributes(line),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            OverviewCommand::Typed(_) => Some(t!("desktop-name-field")),
            OverviewCommand::Act(line) => lines::message(line),
            _ => None,
        }
    }
}

impl SetsValue<String> for OverviewCommand {
    fn with_value(self, value: String) -> OverviewCommand {
        OverviewCommand::Typed(value)
    }
}

/// What the keyboard goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// The desktop at this place, for its menu.
    Desktop(usize),
    Field,
}

/// The panel while the overview is open.
pub(super) struct OverviewPanel {
    desk: Shared<Desk>,
    screen: ScreenId,
    /// Which view of the desk's it is.
    number: u64,
    shown: Overview,
    /// What the field holds, which is ahead of the desk's.
    typed: Option<String>,
    /// What the screen reader was last told of the choice.
    said: Option<Text>,
    /// Whether the row is read from the right, as it was last drawn.
    mirrored: Arc<AtomicBool>,
}

/// The panel of `overview`, which is view `number` of `desk`.
pub(super) fn on(overview: Overview, number: u64, desk: &Shared<Desk>) -> Window<OverviewPanel> {
    let screen = overview.screen();
    let typed = overview.naming().map(|(_, naming)| naming.text.clone());
    let panel = OverviewPanel {
        desk: desk.clone(),
        screen,
        number,
        shown: overview,
        typed,
        said: None,
        mirrored: Arc::default(),
    };
    Window::new(panel).panel(over(screen, "overview", spread::place()))
}

fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(left, top), Size::new(width, height))
}

/// A box of its own size for [`at`], from the corner of the one around it.
fn within(outer: Rect, inner: Rect) -> Rect {
    rect(inner.left() - outer.left(), inner.top() - outer.top(), inner.width(), inner.height())
}

type Placed = Vec<(Rect, Lie, Element<OverviewCommand>)>;

/// The button that closes what `press` names, at `place`.
fn shut_button(name: Text, press: Thing, place: Rect) -> (Rect, Lie, Element<OverviewCommand>) {
    let shown = Item { name, kind: Kind::Dot, press: OverviewCommand::Do(Input::Press(press)) };
    let inside = col![row![cross()].align(Align::Center)]
        .align(Align::Center)
        .width(Length::Fixed(place.width()))
        .height(Length::Fixed(place.height()))
        .padding((place.width() - 9.0) / 2.0);
    (place, Lie::Fill, item(shown, inside.into_element()))
}

fn ember(around: Rect) -> (Rect, Lie, Element<OverviewCommand>) {
    let ring = backed(Backing::Ember, spacer().width(Length::Fill));
    (around.inset(-GLOW), Lie::Fill, ring)
}

impl OverviewPanel {
    /// What lies over the windows: each one's place for the reader, and the
    /// ember and the close button of the chosen one.
    fn windows(&self) -> Placed {
        let count = self.shown.windows().count();
        let chosen = match self.shown.choice() {
            Choice::Window(id) => Some(id),
            Choice::Desktop(_) | Choice::New => None,
        };
        let mut below = Vec::new();
        let mut spots = Vec::new();
        for (at_place, (entry, window)) in self.shown.windows().enumerate() {
            let is_chosen = chosen == Some(entry.id);
            let shown = Item {
                name: spoken(entry),
                kind: Kind::Listed(at_place + 1, count, is_chosen),
                press: OverviewCommand::Do(Input::Press(Thing::Window(entry.id))),
            };
            let lies = self.shown.lies(entry.id, window);
            let inside = on_plate(&self.desk.get(), entry, lies.size);
            let inside = inside.opacity(if self.shown.arrived() { 1.0 } else { 0.0 });
            let element = item(shown, inside.animate(Motion::Short)).key(entry.id);
            spots.push((lies, Lie::Fill, element));
            if is_chosen {
                let (around, lie, ring) = ember(window);
                let ring = ring.opacity(if self.shown.arrived() { 1.0 } else { 0.0 });
                below.push((around, lie, ring.animate(Motion::Short)));
            }
        }
        if let Some((id, place)) = self.shown.shut_shown() {
            let name = t!("close-windows", count = 1);
            spots.push(shut_button(name, Thing::Shut(id), place));
        }
        below.into_iter().chain(spots).collect()
    }

    /// The tile of the desktop at `place`, its picture, its name and its
    /// menu, `dx` from where it lies while it is dragged.
    fn desktop(&self, row: &Row, place: usize, dx: f64) -> Placed {
        let Some(tile) = row.tile(place) else { return Vec::new() };
        let Some(name) = row.name(place) else { return Vec::new() };
        let moved = |r: Rect| Rect::new(Point::new(r.left() + dx, r.top()), r.size);
        let (tile, name) = (moved(tile), moved(name));
        let whole = rect(tile.left(), tile.top(), tile.width(), name.bottom() - tile.top());
        let desktop = &self.shown.contents().desktops[place];
        let present = place == self.shown.contents().shown;
        let chosen = self.shown.choice() == Choice::Desktop(place);
        let called = self.desk.get().desktop_name(self.screen, place);
        let spoken = self.desktop_said(&self.shown, place);
        let picture = desktop_picture(position(place)).into_element();
        let mut inside = vec![(within(whole, tile), Lie::Fill, picture)];
        if self.shown.naming().is_none_or(|(at, _)| at != place) {
            let label = words(called).halo().centered().into_element().width(Length::Fill);
            inside.push((within(whole, name), Lie::Middle, label));
        }
        let shown = Item {
            name: spoken,
            kind: Kind::Listed(place + 1, self.shown.contents().desktops.len(), chosen),
            press: OverviewCommand::Do(Input::Press(Thing::Desktop(place))),
        };
        let desk = self.desk.get();
        let name = desk.screen(self.screen).map_or("", |screen| &screen.name);
        let menu = menus::desktop(
            (self.screen, name),
            position(place),
            position(self.shown.contents().desktops.len()),
            self.mirrored.load(Ordering::Relaxed),
            desk.rules(),
        );
        let element = item(shown, at(whole.size, false, inside))
            .context_menu(lines::menu(&desk, menu, |line| OverviewCommand::Act(Box::new(line))))
            .id(Part::Desktop(place))
            .key(desktop.number);
        let ring = if self.highlighted() == place {
            ember(tile)
        } else {
            let edge = if present { Decor::Present } else { Decor::Edge };
            let wide = if present { 2.0 } else { 1.0 };
            (tile.inset(-wide), Lie::Fill, decor(edge))
        };
        vec![ring, (whole, Lie::Fill, element)]
    }

    /// The tile that has the ember: the chosen one, or the desktop that
    /// shows while a window is chosen.
    fn highlighted(&self) -> usize {
        match self.shown.choice() {
            Choice::Desktop(at) => at,
            Choice::New => self.shown.contents().desktops.len(),
            Choice::Window(_) => self.shown.contents().shown,
        }
    }

    fn plate(&self, row: &Row) -> Placed {
        let place = self.shown.contents().desktops.len();
        let tiles = self.shown.tiles();
        let (Some(tile), Some(name)) = (row.tile(place), row.name(place)) else {
            return Vec::new();
        };
        if place >= tiles {
            return Vec::new();
        }
        let whole = rect(tile.left(), tile.top(), tile.width(), name.bottom() - tile.top());
        let label = words(t!("new-desktop")).halo().centered().into_element().width(Length::Fill);
        let inside = vec![
            (within(whole, tile), Lie::Fill, decor(Decor::Plate)),
            (within(whole, name), Lie::Middle, label),
        ];
        let shown = Item {
            name: t!("new-desktop"),
            kind: Kind::Button,
            press: OverviewCommand::Do(Input::Press(Thing::New)),
        };
        let mut placed = Vec::new();
        if self.highlighted() == place {
            placed.push(ember(tile));
        }
        placed.push((whole, Lie::Fill, item(shown, at(whole.size, false, inside))));
        placed
    }

    /// The row's tiles, the dragged one over the others.
    fn desktops(&self) -> Placed {
        let row = self.shown.row();
        let dragged = self.shown.dragged_desktop();
        let count = self.shown.contents().desktops.len();
        let still = (0..count).filter(|&at| dragged.is_none_or(|(of, _)| of != at));
        let mut placed: Placed = still.flat_map(|at| self.desktop(row, at, 0.0)).collect();
        placed.extend(self.plate(row));
        if let Some((of, dx)) = dragged {
            placed.extend(self.desktop(row, of, dx));
        }
        if let Some(of) = self.shown.cross_shown()
            && let Some(tile) = row.tile(of)
        {
            placed.push(shut_button(t!("close-desktop"), Thing::Cross(of), cross_at(tile)));
        }
        placed.extend(self.field(row));
        placed
    }

    /// The field of the name that is being typed, in place of the name.
    fn field(&self, row: &Row) -> Option<(Rect, Lie, Element<OverviewCommand>)> {
        let (place, _) = self.shown.naming()?;
        let name = row.name(place)?;
        let width = name.width().max(FIELD_WIDE);
        let top = name.center().y - FIELD / 2.0;
        let field = text_field(self.typed.as_deref().unwrap_or_default(), OverviewCommand::Typed)
            .placeholder(self.desk.get().desktop_name(self.screen, place))
            .on_submit(OverviewCommand::Do(Input::Named))
            .width(Length::Fill)
            .into_element()
            .id(Part::Field);
        Some((rect(name.center().x - width / 2.0, top, width, FIELD), Lie::Fill, field))
    }

    fn keys(&self) -> Vec<(KeyCode, bool, OverviewCommand)> {
        let input = |key, input| (key, false, OverviewCommand::Do(input));
        if self.shown.naming().is_some() {
            return vec![input(KeyCode::Escape, Input::Escape)];
        }
        let arrow = |key, direction| input(key, Input::Arrow(direction));
        vec![
            arrow(KeyCode::ArrowLeft, Direction::Left),
            arrow(KeyCode::ArrowRight, Direction::Right),
            arrow(KeyCode::ArrowUp, Direction::Up),
            arrow(KeyCode::ArrowDown, Direction::Down),
            input(KeyCode::Enter, Input::Enter),
            input(KeyCode::Delete, Input::Delete),
            input(KeyCode::Escape, Input::Escape),
            input(KeyCode::F2, Input::Rename),
            input(KeyCode::PageUp, Input::Step(-1)),
            input(KeyCode::PageDown, Input::Step(1)),
            (KeyCode::ContextMenu, false, OverviewCommand::Menu),
            (KeyCode::F10, true, OverviewCommand::Menu),
        ]
    }

    /// The panel's content, with nothing while the windows go back.
    fn content(&self, room: Room) -> Element<OverviewCommand> {
        let size = Size::new(room.width(), room.height());
        if self.shown.closing() {
            return spacer().width(Length::Fill).height(Length::Fill);
        }
        let whole = rect(0.0, 0.0, size.width, size.height);
        let windows = list(t!("windows-list"), at(size, false, self.windows()));
        let desktops = list(t!("desktops-list"), at(size, true, self.desktops()));
        at(size, false, vec![(whole, Lie::Fill, windows), (whole, Lie::Fill, desktops)])
    }

    fn send(&self, input: Input, cx: &mut Cx<OverviewPanel>) {
        cx.send(&self.desk, DeskCommand::View(ViewCommand::Overview(input)));
    }

    /// Opens the menu of what the keys act on.
    fn menu(&mut self, cx: &mut Cx<OverviewPanel>) {
        match self.shown.choice() {
            Choice::Desktop(at) => cx.show_menu(Part::Desktop(at)),
            Choice::Window(id) => {
                let Some((_, window)) = self.shown.windows().find(|(entry, _)| entry.id == id)
                else {
                    return;
                };
                let middle = self.shown.on_screen(window).center();
                let at = (middle.x.round() as i32, middle.y.round() as i32);
                let menu = ViewCommand::Menu(id, self.screen, at);
                cx.send(&self.desk, DeskCommand::View(menu));
            }
            Choice::New => {}
        }
    }

    /// What the screen reader calls the desktop at `place` of `shown`: its
    /// name, how many windows it has and whether it is the one that shows.
    fn desktop_said(&self, shown: &Overview, place: usize) -> Text {
        let name = self.desk.get().desktop_name(self.screen, place);
        let windows = shown.contents().desktops.get(place).map_or(0, |desktop| desktop.windows);
        let said = t!("desktop-item", name = name, count = windows);
        let present = place == shown.contents().shown;
        if present { t!("desktop-present", desktop = said) } else { said }
    }

    /// What the screen reader says of what is chosen.
    fn choice_said(&self) -> Option<Text> {
        match self.shown.choice() {
            Choice::Window(id) => {
                let entry = self.shown.windows().find(|(entry, _)| entry.id == id);
                entry.map(|(entry, _)| spoken(entry))
            }
            Choice::Desktop(at) => Some(self.desktop_said(&self.shown, at)),
            Choice::New => Some(t!("new-desktop")),
        }
    }

    /// Has the reader say what is chosen, once that would be said otherwise,
    /// or else the desktop that the row gained since it had those of `had`.
    fn announce(&mut self, had: &[u32], cx: &mut Cx<OverviewPanel>) {
        let now = self.choice_said();
        if self.said != now {
            self.said.clone_from(&now);
            if let Some(said) = now {
                cx.announce(said);
            }
        } else if !had.is_empty() {
            let desktops = &self.shown.contents().desktops;
            let gained = desktops.iter().position(|desktop| !had.contains(&desktop.number));
            if let Some(at) = gained {
                cx.announce(self.desktop_said(&self.shown, at));
            }
        }
    }

    /// Follows the desk's view, or closes once it is done.
    fn look(&mut self, cx: &mut Cx<OverviewPanel>) {
        let (now, opened) = {
            let desk = self.desk.get();
            let view = match desk.view() {
                Some(View::Overview(view)) if desk.views_opened() == self.number => {
                    Some((**view).clone())
                }
                _ => None,
            };
            (view, desk.views_opened())
        };
        match now {
            Some(overview) => {
                let named_before = self.shown.naming().map(|(_, naming)| naming.number);
                let naming = overview.naming().map(|(_, naming)| naming.number);
                if named_before != naming {
                    self.typed = overview.naming().map(|(_, naming)| naming.text.clone());
                    if naming.is_some() {
                        cx.focus(Part::Field);
                    }
                }
                // Nothing is gained by the first that the reader hears of.
                let desktops = self.shown.contents().desktops.iter();
                let had: Vec<u32> = desktops.map(|desktop| desktop.number).collect();
                self.shown = overview;
                self.announce(&had, cx);
            }
            None if opened >= self.number => cx.close_window(),
            // The desk has not heard of this one yet.
            None => {}
        }
    }
}

/// A place of the row as the window server counts it.
fn position(place: usize) -> u32 {
    u32::try_from(place).unwrap_or(u32::MAX)
}

impl Component for OverviewPanel {
    type Command = OverviewCommand;

    fn view(&self) -> Element<OverviewCommand> {
        let takes = Takes {
            keys: self.keys(),
            any: None,
            // The row is mirrored in a language read from the right, and the
            // windows are not.
            mirrors: !matches!(self.shown.choice(), Choice::Window(_)),
            ground: None,
            wheel: Some(|step| OverviewCommand::Do(Input::Step(step))),
            focus: self.shown.naming().is_none(),
            over: None,
        };
        let frame = self.desk.get().on_frame();
        let content = responsive(OverviewPanel::content)
            .width(Length::Fill)
            .height(Length::Fill)
            .scheme(frame);
        let content = pointed(OverviewCommand::Do, Arc::clone(&self.mirrored), content);
        let element =
            surface(takes, content).panel_place(spread::place()).window_title(t!("desktops-list"));
        if self.shown.naming().is_none() { element.initial_focus() } else { element }
    }

    fn run(&mut self, command: OverviewCommand, cx: &mut Cx<OverviewPanel>) {
        match command {
            OverviewCommand::Do(input) => self.send(input, cx),
            OverviewCommand::Typed(text) => {
                self.typed = Some(text.clone());
                self.send(Input::Typed(text), cx);
            }
            OverviewCommand::Act(line) => match line.action {
                Some(Action::Row(_, act)) => self.send(Input::Do(act), cx),
                // The page opens under the overview, which goes first.
                Some(action @ Action::Settings(_)) => {
                    self.send(Input::Leave, cx);
                    cx.send(&self.desk, DeskCommand::Do(action));
                }
                _ => {}
            },
            OverviewCommand::Menu => self.menu(cx),
            OverviewCommand::Look => self.look(cx),
        }
    }

    fn start(&self, cx: &mut Cx<OverviewPanel>) {
        cx.run_next(OverviewCommand::Look);
        if self.shown.naming().is_some() {
            cx.focus(Part::Field);
        }
    }

    fn subscriptions(&self) -> Subscriptions<OverviewCommand> {
        subscriptions![changes(&self.desk, OverviewCommand::Look)]
    }
}
