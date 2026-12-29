// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spread's panel, one on each screen over the windows that the window
//! server moves: the field on the screen of the key, the label under each
//! window, the ember around the chosen one and its close button. The panel
//! takes the presses; which window they are for is where [`crate::spread`]
//! put it.

use dukui::prelude::*;
use dukui::shell::{PanelPlace, ScreenId, edge};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands};

use super::views::parts::{
    Acts, Backing, Face, GLOW, Lie, Spot, Takes, at, backed, list, pill, spot, surface,
};
use super::views::{icon, on_plate, spoken, title};
use super::{beside, over};
use crate::desk::{Desk, DeskCommand, SpreadInput, ViewCommand};
use crate::look::{cross, words};
use crate::spread::places::{Direction, LABEL};
use crate::spread::{Board, FIELD_ROW, Spread};
use crate::views::{Entry, View};

/// How large the field is, and how far from the top.
const FIELD: Size = Size::new(240.0, 30.0);
const FIELD_TOP: f64 = FIELD_ROW - FIELD.height;

/// How large the icon of a label is, and how high its pill.
const ICON: f64 = 14.0;
const PILL: f64 = 22.0;

/// The narrowest room that a label has under its window.
const LABEL_LEAST: f64 = 120.0;

/// How much of the label of a window shows that does not match.
const FADED: f64 = 0.35;

/// How large the close button at a window's corner is.
const DOT: f64 = 20.0;

/// What reaches a panel of Spread.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SpreadCommand {
    /// The field holds this.
    Typed(String),
    /// An arrow.
    Arrow(Direction),
    /// Enter.
    Enter,
    /// Delete, with an empty field.
    Delete,
    /// Escape, which clears the field first.
    Escape,
    /// A press on the ground, or any key while no window is open.
    Leave,
    /// The pointer moved over a window, at a point of it.
    Hover(u64, (i32, i32)),
    /// A window was pressed.
    Press(u64),
    /// Its close button, or the middle button on it.
    Shut(u64),
    /// Its menu is asked for, at a point of it.
    Menu(u64, (i32, i32), bool),
    /// The menu of the chosen window is asked for by a key.
    MenuKey,
    /// The desktop's state changed.
    Look,
}

impl Commands for SpreadCommand {
    fn id(&self) -> &'static str {
        match self {
            SpreadCommand::Typed(_) => "spread.typed",
            SpreadCommand::Arrow(_) => "spread.arrow",
            SpreadCommand::Enter => "spread.enter",
            SpreadCommand::Delete => "spread.delete",
            SpreadCommand::Escape => "spread.escape",
            SpreadCommand::Leave => "spread.leave",
            SpreadCommand::Hover(..) => "spread.hover",
            SpreadCommand::Press(_) => "spread.press",
            SpreadCommand::Shut(_) => "spread.shut",
            SpreadCommand::Menu(..) => "spread.menu",
            SpreadCommand::MenuKey => "spread.menu-key",
            SpreadCommand::Look => "spread.look",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        matches!(self, SpreadCommand::Typed(_)).then(|| t!("spread-field"))
    }
}

impl SetsValue<String> for SpreadCommand {
    fn with_value(self, value: String) -> SpreadCommand {
        SpreadCommand::Typed(value)
    }
}

/// The panel of one screen while Spread is open.
pub(super) struct SpreadPanel {
    desk: Shared<Desk>,
    screen: ScreenId,
    /// Which view of the desk's it is.
    number: u64,
    shown: Spread,
    /// What the field holds, which is ahead of the desk's.
    query: String,
    /// The window that the screen reader was last told of.
    said: Option<u64>,
    /// The query that the reader was last told the number found for.
    counted: String,
}

/// The panel of `screen` in `spread`, which is view `number` of `desk`.
pub(super) fn on(
    screen: ScreenId,
    spread: Spread,
    number: u64,
    desk: &Shared<Desk>,
) -> Window<SpreadPanel> {
    let said = spread.chosen().map(|entry| entry.id);
    let panel = SpreadPanel {
        desk: desk.clone(),
        screen,
        number,
        shown: spread,
        query: String::new(),
        said,
        counted: String::new(),
    };
    Window::new(panel).panel(over(screen, "spread", place()))
}

/// All of the screen but the taskbar.
pub(super) fn place() -> PanelPlace {
    PanelPlace {
        size: (0, 0),
        edges: edge::TOP | edge::BOTTOM | edge::LEFT | edge::RIGHT,
        margin: [0; 4],
        reserve: 0,
    }
}

fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(left, top), Size::new(width, height))
}

/// `element` at `strength` of it, which it fades to once the windows are in
/// their places.
fn faded<C: Commands>(element: Element<C>, arrived: bool, strength: f64) -> Element<C> {
    element.opacity(if arrived { strength } else { 0.0 }).animate(Motion::Short)
}

/// The icon and title in a pill under the window at `window`.
fn label(desk: &Desk, entry: &Entry, window: Rect) -> (Rect, Lie, Element<SpreadCommand>) {
    let width = window.width().max(LABEL_LEAST);
    let left = window.center().x - width / 2.0;
    let shown = words(title(entry)).into_element();
    let pill = pill(ICON, PILL, icon(desk, entry, ICON), shown);
    let room = rect(left, window.bottom() + (LABEL - PILL) / 2.0, width, PILL);
    (room, Lie::Middle, backed(Backing::Pill, pill))
}

/// The button at the corner of the window at `window` that closes it.
fn close_dot(entry: &Entry, window: Rect) -> (Rect, Lie, Element<SpreadCommand>) {
    let shown = Spot {
        window: entry.id,
        face: Face::Dot,
        name: t!("close-windows", count = 1),
        chosen: false,
        position: None,
        acts: Acts { hover: None, press: SpreadCommand::Shut, middle: None, menu: None },
    };
    let inside = col![row![cross()].align(Align::Center)]
        .align(Align::Center)
        .width(Length::Fixed(DOT))
        .height(Length::Fixed(DOT))
        .padding((DOT - 9.0) / 2.0);
    let place = rect(window.right() - DOT / 2.0, window.top() - DOT / 2.0, DOT, DOT);
    (place, Lie::Fill, spot(shown, inside.into_element()))
}

impl SpreadPanel {
    /// What lies over the windows of `board`: each one's spot and label, and
    /// the ember and the close button of the chosen one.
    fn windows(&self, board: &Board) -> Vec<(Rect, Lie, Element<SpreadCommand>)> {
        let desk = self.desk.get();
        let chosen = self.shown.chosen().map(|entry| entry.id);
        let count = board.windows().count();
        let mut below = Vec::new();
        let mut spots = Vec::new();
        let mut above = Vec::new();
        for (at_place, (entry, window)) in board.windows().enumerate() {
            let is_chosen = chosen == Some(entry.id);
            let shown = Spot {
                window: entry.id,
                face: Face::Window,
                name: spoken(entry),
                chosen: is_chosen,
                position: Some((at_place + 1, count)),
                acts: Acts {
                    hover: Some(SpreadCommand::Hover),
                    press: SpreadCommand::Press,
                    middle: Some(SpreadCommand::Shut),
                    menu: Some(SpreadCommand::Menu),
                },
            };
            let matches = self.shown.matches(entry.id);
            let strength = if matches { 1.0 } else { FADED };
            let inside = faded(on_plate(&desk, entry, window.size), board.arrived(), strength);
            spots.push((window, Lie::Fill, spot(shown, inside).key(entry.id)));
            if desk.settings().spread.titles {
                let (place, lie, element) = label(&desk, entry, window);
                above.push((place, lie, faded(element, board.arrived(), strength)));
            }
            if is_chosen && matches {
                let around = window.inset(-GLOW);
                let ring = backed(Backing::Ember, spacer().width(Length::Fill));
                below.push((around, Lie::Fill, faded(ring, board.arrived(), 1.0)));
                let (place, lie, dot) = close_dot(entry, window);
                above.push((place, lie, faded(dot, board.arrived(), 1.0)));
            }
        }
        below.into_iter().chain(spots).chain(above).collect()
    }

    /// The field, with how many of the windows match once something is typed.
    fn field(&self) -> Element<SpreadCommand> {
        let field = search_field(&self.query, SpreadCommand::Typed)
            .placeholder(t!("spread-field"))
            .initial_focus()
            .own_focus_ring()
            .width(Length::Fill);
        let field = row![backed(Backing::Cut, field.into_element())].width(Length::Fill);
        // The row stays as it is while the count comes and goes, or the field
        // would be made anew and lose where its caret is.
        let (found, all) = self.shown.count();
        let typed = !self.query.trim().is_empty();
        let count =
            if typed { t!("spread-count", found = found, all = all) } else { Text::data("") };
        let count = words(count).style(TextStyle::caption()).into_element();
        let inside = row![beside(6.0), field, count, beside(12.0)]
            .spacing(4.0)
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fixed(FIELD.height));
        backed(Backing::Field, inside.into_element())
    }

    fn keys(&self) -> Vec<(KeyCode, bool, SpreadCommand)> {
        let mut keys = vec![
            (KeyCode::ArrowLeft, false, SpreadCommand::Arrow(Direction::Left)),
            (KeyCode::ArrowRight, false, SpreadCommand::Arrow(Direction::Right)),
            (KeyCode::ArrowUp, false, SpreadCommand::Arrow(Direction::Up)),
            (KeyCode::ArrowDown, false, SpreadCommand::Arrow(Direction::Down)),
            (KeyCode::Enter, false, SpreadCommand::Enter),
            (KeyCode::Escape, false, SpreadCommand::Escape),
            (KeyCode::ContextMenu, false, SpreadCommand::MenuKey),
            (KeyCode::F10, true, SpreadCommand::MenuKey),
        ];
        // With something typed, Delete is the field's.
        if self.query.is_empty() {
            keys.push((KeyCode::Delete, false, SpreadCommand::Delete));
        }
        keys
    }

    /// The panel's content, with nothing while the windows go back.
    fn content(&self, room: Room) -> Element<SpreadCommand> {
        let size = Size::new(room.width(), room.height());
        let board = self.shown.board(self.screen).filter(|_| !self.shown.closing());
        let Some(board) = board else {
            return spacer().width(Length::Fill).height(Length::Fill);
        };
        let whole = rect(0.0, 0.0, size.width, size.height);
        let listed = list(t!("windows-list"), at(size, false, self.windows(board)));
        let mut parts = vec![(whole, Lie::Fill, listed)];
        if !self.shown.any_window() {
            let none = words(t!("no-windows")).centered().into_element().width(Length::Fill);
            parts.push((whole, Lie::Middle, none));
        } else if self.screen == self.shown.screen() {
            let left = (size.width - FIELD.width) / 2.0;
            let field = rect(left, FIELD_TOP, FIELD.width, FIELD.height);
            parts.push((field, Lie::Fill, self.field()));
        }
        at(size, false, parts)
    }

    fn send(&self, input: SpreadInput, cx: &mut Cx<SpreadPanel>) {
        cx.send(&self.desk, DeskCommand::View(ViewCommand::Spread(input)));
    }

    /// Opens the menu of the chosen window, which may be on another screen,
    /// in the middle of it.
    fn menu(&self, cx: &mut Cx<SpreadPanel>) {
        let Some(id) = self.shown.chosen().map(|entry| entry.id) else { return };
        let found = self.shown.boards().iter().find_map(|board| {
            let (_, window) = board.windows().find(|(entry, _)| entry.id == id)?;
            Some((board.screen, board.on_screen(window, self.shown.text()).center()))
        });
        let Some((screen, middle)) = found else { return };
        let at = (middle.x.round() as i32, middle.y.round() as i32);
        let menu = ViewCommand::Menu(id, screen, at);
        cx.send(&self.desk, DeskCommand::View(menu));
    }

    /// Has the reader say how many windows were found, or what is chosen.
    fn announce(&mut self, cx: &mut Cx<SpreadPanel>) {
        if self.screen != self.shown.screen() {
            return;
        }
        let chosen = self.shown.chosen();
        if self.counted != self.shown.query() {
            self.counted = self.shown.query().to_owned();
            self.said = chosen.map(|entry| entry.id);
            let found = t!("spread-found", count = self.shown.count().0);
            match chosen {
                Some(entry) => {
                    cx.announce(t!("spread-chosen", found = found, window = spoken(entry)));
                }
                None => cx.announce(found),
            }
        } else if let Some(entry) = chosen
            && self.said != Some(entry.id)
        {
            self.said = Some(entry.id);
            cx.announce(spoken(entry));
        }
    }

    /// Follows the desk's view, or closes once this screen is done.
    fn look(&mut self, cx: &mut Cx<SpreadPanel>) {
        let (now, opened) = {
            let desk = self.desk.get();
            let spread = match desk.view() {
                Some(View::Spread(spread)) if desk.views_opened() == self.number => {
                    spread.board(self.screen).is_some().then(|| spread.clone())
                }
                _ => None,
            };
            (spread, desk.views_opened())
        };
        match now {
            Some(spread) => {
                self.shown = spread;
                self.announce(cx);
            }
            None if opened >= self.number => cx.close_window(),
            // The desk has not heard of this one yet.
            None => {}
        }
    }

    /// The point of the screen at `point` of the window `id`.
    fn on_screen(&self, id: u64, point: (i32, i32), right_to_left: bool) -> Option<(i32, i32)> {
        let board = self.shown.board(self.screen)?;
        let (_, window) = board.windows().find(|(entry, _)| entry.id == id)?;
        // The places are not mirrored, but the point in one is.
        let x =
            if right_to_left { window.width() - f64::from(point.0) } else { f64::from(point.0) };
        let at = Point::new(window.left() + x, window.top() + f64::from(point.1));
        let on = board.on_screen(Rect::new(at, Size::new(0.0, 0.0)), self.shown.text());
        Some((on.left().round() as i32, on.top().round() as i32))
    }
}

impl Component for SpreadPanel {
    type Command = SpreadCommand;

    fn view(&self) -> Element<SpreadCommand> {
        let takes = Takes {
            keys: self.keys(),
            any: (!self.shown.any_window()).then_some(SpreadCommand::Leave),
            mirrors: false,
            ground: Some(SpreadCommand::Leave),
            wheel: None,
            focus: !self.shown.any_window(),
            over: None,
        };
        let frame = self.desk.get().on_frame();
        let content =
            responsive(SpreadPanel::content).width(Length::Fill).height(Length::Fill).scheme(frame);
        let element = surface(takes, content).panel_place(place()).window_title(t!("windows"));
        if self.shown.any_window() { element } else { element.initial_focus() }
    }

    fn run(&mut self, command: SpreadCommand, cx: &mut Cx<SpreadPanel>) {
        match command {
            SpreadCommand::Typed(query) => {
                self.query.clone_from(&query);
                self.send(SpreadInput::Typed(query), cx);
            }
            SpreadCommand::Arrow(direction) => self.send(SpreadInput::Arrow(direction), cx),
            SpreadCommand::Enter => self.send(SpreadInput::Enter, cx),
            SpreadCommand::Delete => self.send(SpreadInput::Delete, cx),
            SpreadCommand::Escape if self.query.is_empty() => self.send(SpreadInput::Leave, cx),
            SpreadCommand::Escape => {
                self.query.clear();
                self.send(SpreadInput::Typed(String::new()), cx);
            }
            SpreadCommand::Leave => self.send(SpreadInput::Leave, cx),
            SpreadCommand::Hover(window, point) => {
                self.send(SpreadInput::Hover(window, point), cx);
            }
            SpreadCommand::Press(window) => self.send(SpreadInput::Press(window), cx),
            SpreadCommand::Shut(window) => self.send(SpreadInput::Close(window), cx),
            SpreadCommand::Menu(window, point, right_to_left) => {
                if let Some(at) = self.on_screen(window, point, right_to_left) {
                    let menu = ViewCommand::Menu(window, self.screen, at);
                    cx.send(&self.desk, DeskCommand::View(menu));
                }
            }
            SpreadCommand::MenuKey => self.menu(cx),
            SpreadCommand::Look => self.look(cx),
        }
    }

    fn start(&self, cx: &mut Cx<SpreadPanel>) {
        cx.run_next(SpreadCommand::Look);
    }

    fn subscriptions(&self) -> Subscriptions<SpreadCommand> {
        subscriptions![changes(&self.desk, SpreadCommand::Look)]
    }
}
