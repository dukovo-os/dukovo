// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel of a button's previews: a card for each window with its
//! picture, or a list of titles where the cards do not fit. When it opens
//! and closes and where each card lies is [`crate::previews`]'s.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, ScreenId, edge, window_picture};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands};

use super::views::parts::{Acts, Backing, Face, Lie, Spot, Takes, at, backed, list, spot, surface};
use super::views::{icon, spoken, title};
use super::{over, points};
use crate::desk::{Desk, DeskCommand, PreviewCommand, ViewCommand};
use crate::look::{Face as PlateFace, Ground, cross, ground, plate, words};
use crate::previews::{Arrangement, BESIDE, Card, LIST_WIDE, arrange, left_of};
use crate::taskbar::{Key, Row};
use crate::views::Entry;

/// How large the icon beside a title is, and in place of a picture.
const SMALL_ICON: f64 = 16.0;
const LARGE_ICON: f64 = 40.0;

/// The room between an icon and its title in a card, and in the list.
const CARD_GAP: f64 = 6.0;
const LIST_GAP: f64 = 8.0;

/// The room between a card's edge and what is on it, its line with it.
const INSET: f64 = 7.0;

/// How high a card's title is, and where its picture's box starts.
const TITLE: f64 = 20.0;
const PICTURE_TOP: f64 = INSET + TITLE + 5.0;

/// A card's picture box, with its line.
const PICTURE_BOX: Size = Size::new(162.0, 104.0);

/// The size of the button that closes a window.
const CLOSE: Size = Size::new(20.0, 18.0);

/// How much of the picture of a window that is minimized or does not answer
/// shows.
const DIMMED: f64 = 0.6;

/// How far the panel stands above the taskbar.
const ABOVE: i32 = 2;

/// What a panel over a taskbar needs to know of it.
#[derive(Clone, Debug, Default)]
pub(super) struct BarShape {
    /// Which buttons are on the bar, and how large.
    pub row: Arc<Mutex<Option<Row>>>,
    /// Whether it is read from right to left.
    pub mirrored: Arc<AtomicBool>,
}

/// What reaches the panel.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PreviewsCommand {
    /// Something for the desk to do.
    Desk(PreviewCommand),
    /// The window's menu is asked for, at a point of its card, in a region
    /// that is read from right to left or not.
    Menu(u64, (i32, i32), bool),
    /// The menu of the window of the chosen card is asked for by a key.
    MenuKey,
    /// The pointer moved onto a window's card.
    Hover(u64, (i32, i32)),
    /// A window's card was pressed.
    Press(u64),
    /// Its close button, or the middle button on it.
    Shut(u64),
    /// The pointer moved onto a group's card.
    HoverGroup(u64, (i32, i32)),
    /// A group's card was pressed.
    PressGroup(u64),
    /// The desktop's state changed.
    Look,
}

impl Commands for PreviewsCommand {
    fn id(&self) -> &'static str {
        match self {
            PreviewsCommand::Desk(_) => "previews.desk",
            PreviewsCommand::Menu(..) => "previews.menu",
            PreviewsCommand::MenuKey => "previews.menu-key",
            PreviewsCommand::Hover(..) => "previews.hover",
            PreviewsCommand::Press(_) => "previews.press",
            PreviewsCommand::Shut(_) => "previews.shut",
            PreviewsCommand::HoverGroup(..) => "previews.hover-group",
            PreviewsCommand::PressGroup(_) => "previews.press-group",
            PreviewsCommand::Look => "previews.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PreviewsCommand::Desk(PreviewCommand::Close) => Attributes::new().standard("app.close"),
            _ => Attributes::new(),
        }
    }
}

/// The panel while it is open.
pub(super) struct PreviewsPanel {
    desk: Shared<Desk>,
    screen: ScreenId,
    bar: BarShape,
    /// The card that the screen reader was last told of.
    said: Option<Card>,
}

/// The panel of the open previews of `desk` on `screen`, over the bar of
/// shape `bar`.
pub(super) fn on(screen: ScreenId, bar: BarShape, desk: &Shared<Desk>) -> Window<PreviewsPanel> {
    let panel = PreviewsPanel { desk: desk.clone(), screen, bar, said: None };
    let (_, place) = panel.laid(&desk.get());
    Window::new(panel).panel(Panel { dismiss: true, ..over(screen, "previews", place) })
}

fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(left, top), Size::new(width, height))
}

/// `shape` made to fit in `room`, with the same proportions.
fn fitted(shape: Size, room: Size) -> Size {
    if shape.width <= 0.0 || shape.height <= 0.0 {
        return room;
    }
    let scale = (room.width / shape.width).min(room.height / shape.height);
    Size::new((shape.width * scale).floor(), (shape.height * scale).floor())
}

/// What stands in place of the picture of a window whose contents are not
/// shown.
fn hidden(desk: &Desk, entry: &Entry) -> Element<PreviewsCommand> {
    let why = words(t!("contents-hidden")).style(TextStyle::caption()).centered().into_element();
    let column = col![icon(desk, entry, LARGE_ICON), why].spacing(4.0).align(Align::Center);
    column.into_element()
}

/// The picture of `entry` in a box of `size`.
fn picture(desk: &Desk, entry: &Entry, size: Size) -> Element<PreviewsCommand> {
    let room = Size::new(size.width - 2.0, size.height - 2.0);
    let shown = if entry.private {
        hidden(desk, entry)
    } else {
        let shape = fitted(entry.place.size, room);
        let shown = window_picture(entry.id)
            .into_element()
            .width(Length::Fixed(shape.width))
            .height(Length::Fixed(shape.height));
        let dim = entry.minimized || entry.stuck;
        if dim { shown.opacity(DIMMED) } else { shown }
    };
    let inner = rect(1.0, 1.0, room.width, room.height);
    backed(Backing::Picture, at(size, true, vec![(inner, Lie::Middle, shown)]))
}

/// The icon and title over a window's picture.
fn card(desk: &Desk, entry: &Entry, size: Size) -> Element<PreviewsCommand> {
    let title_left = INSET + SMALL_ICON + CARD_GAP;
    let title_width = size.width - title_left - INSET - CLOSE.width - CARD_GAP;
    let parts = vec![
        (rect(INSET, INSET, SMALL_ICON, TITLE), Lie::Middle, icon(desk, entry, SMALL_ICON)),
        (
            rect(title_left, INSET, title_width, TITLE),
            Lie::Start,
            words(title(entry)).into_element(),
        ),
        (
            rect(INSET, PICTURE_TOP, PICTURE_BOX.width, PICTURE_BOX.height),
            Lie::Fill,
            picture(desk, entry, PICTURE_BOX),
        ),
    ];
    at(size, true, parts)
}

/// The icons of a group's windows over their pictures side by side.
fn group_card(desk: &Desk, entries: &[Entry], size: Size) -> Element<PreviewsCommand> {
    let fit = ((size.width - 2.0 * INSET + CARD_GAP) / (SMALL_ICON + CARD_GAP)) as usize;
    let icons = entries.iter().take(fit).enumerate().map(|(at, entry)| {
        let left = INSET + at as f64 * (SMALL_ICON + CARD_GAP);
        (rect(left, INSET, SMALL_ICON, TITLE), Lie::Middle, icon(desk, entry, SMALL_ICON))
    });
    let mut parts: Vec<_> = icons.collect();
    let across = entries.len().max(1) as f64;
    let width = (PICTURE_BOX.width / across).floor();
    let pictures = entries.iter().enumerate().map(|(at, entry)| {
        let left = INSET + at as f64 * width;
        let shown = picture(desk, entry, Size::new(width, PICTURE_BOX.height));
        (rect(left, PICTURE_TOP, width, PICTURE_BOX.height), Lie::Fill, shown)
    });
    parts.extend(pictures);
    at(size, true, parts)
}

/// The row of a window, or of a group, in the list.
fn row(desk: &Desk, entry: &Entry, name: Text, size: Size) -> Element<PreviewsCommand> {
    let inset = 7.0;
    let title_left = inset + SMALL_ICON + LIST_GAP;
    let title_width = size.width - title_left - CLOSE.width - 2.0 * inset;
    let parts = vec![
        (rect(inset, 0.0, SMALL_ICON, size.height), Lie::Middle, icon(desk, entry, SMALL_ICON)),
        (rect(title_left, 0.0, title_width, size.height), Lie::Start, words(name).into_element()),
    ];
    at(size, true, parts)
}

/// The button that closes the window of the chosen card or row.
fn close_button(entry: &Entry) -> Element<PreviewsCommand> {
    plate(PlateFace::Close, t!("close-windows", count = 1), PreviewsCommand::Shut(entry.id))
        .reached(false)
        .holds([cross()])
        .width(Length::Fixed(CLOSE.width))
        .height(Length::Fixed(CLOSE.height))
}

/// Where the close button of the card or row at `whole` lies.
fn close_place(whole: Rect, list: bool) -> Rect {
    let top = if list { whole.top() } else { whole.top() + INSET };
    let height = if list { whole.height() } else { TITLE };
    rect(whole.right() - INSET - CLOSE.width, top, CLOSE.width, height)
}

/// The name of the group whose windows are `entries`.
fn group_name(entries: &[Entry]) -> Text {
    t!("window-group", count = entries.len())
}

impl PreviewsPanel {
    /// The cards of the open previews of this screen.
    fn cards(&self, desk: &Desk) -> Vec<Card> {
        let open = desk.previews().filter(|open| open.screen == self.screen);
        open.map_or_else(Vec::new, |open| desk.cards(open.screen, &open.key))
    }

    /// The center of the button `key` from the start edge of the taskbar, in
    /// the screen's points.
    fn center(&self, desk: &Desk, key: &Key) -> f64 {
        let at = desk.buttons(self.screen).iter().position(|button| button.key == *key);
        let row = self.bar.row.lock().unwrap_or_else(PoisonError::into_inner);
        row.as_ref().map_or(0.0, |row| row.center(at.unwrap_or(0)))
    }

    /// The arrangement of the cards and where the panel lies.
    fn laid(&self, desk: &Desk) -> (Arrangement, PanelPlace) {
        let cards = self.cards(desk);
        let open = desk.previews();
        let chosen = open.and_then(|open| cards.iter().position(|&c| Some(c) == open.chosen));
        let screen = desk.screen(self.screen);
        let whole = screen.map_or((0, 0), |screen| (screen.size.width, screen.size.height));
        let text = system::accessibility().text_size();
        let above = crate::taskbar::HEIGHT + f64::from(ABOVE);
        let screen_width = f64::from(whole.0);
        let wide = (screen_width - 2.0 * BESIDE).max(0.0);
        let room = Size::new(wide / text, (f64::from(whole.1) - above) / text);
        let arrangement = arrange(cards.len().max(1), chosen, room);
        let (width, height) = (points(arrangement.size.width), points(arrangement.size.height));
        let center = open.map_or(0.0, |open| self.center(desk, &open.key));
        let center =
            if self.bar.mirrored.load(Ordering::Relaxed) { screen_width - center } else { center };
        let left = left_of(center, f64::from(width), screen_width).round() as i32;
        let place = PanelPlace {
            size: (width, height),
            edges: edge::LEFT | edge::BOTTOM,
            margin: [0, 0, ABOVE, left],
            reserve: 0,
        };
        (arrangement, place)
    }

    /// What one card or row is, its name and whether a window of it can be
    /// closed from it.
    fn content(
        desk: &Desk,
        card_of: Card,
        list: bool,
        size: Size,
    ) -> Option<(Element<PreviewsCommand>, Text, Option<Entry>)> {
        match card_of {
            Card::Window(id) => {
                let open = desk.previews()?;
                let entry = desk.previewed(open.screen, &open.key).into_iter().find(|e| e.id == id);
                let entry = entry?;
                let content = if list {
                    row(desk, &entry, title(&entry), size)
                } else {
                    card(desk, &entry, size)
                };
                Some((content, spoken(&entry), Some(entry)))
            }
            Card::Group(group) => {
                let entries = desk.grouped(group);
                let name = group_name(&entries);
                let content = if list {
                    row(desk, entries.first()?, name.clone(), size)
                } else {
                    group_card(desk, &entries, size)
                };
                Some((content, name, None))
            }
        }
    }

    /// The cards or rows, and the close button of the chosen one.
    fn spots(&self, desk: &Desk, arrangement: &Arrangement) -> Placed {
        let cards = self.cards(desk);
        let chosen = desk.previews().and_then(|open| open.chosen);
        let face = if arrangement.list { Face::Line } else { Face::Preview };
        let mut close = None;
        let mut placed: Placed = arrangement
            .places
            .iter()
            .filter_map(|&(at_place, place)| {
                let card_of = *cards.get(at_place)?;
                let (content, name, entry) =
                    Self::content(desk, card_of, arrangement.list, place.size)?;
                let chosen = chosen == Some(card_of);
                if let Some(entry) = entry.filter(|_| chosen) {
                    let button = close_button(&entry);
                    close = Some((close_place(place, arrangement.list), Lie::Middle, button));
                }
                let (window, acts) = acts_of(card_of);
                let position = Some((at_place + 1, cards.len()));
                let shown = Spot { window, face, name, chosen, position, acts };
                Some((place, Lie::Fill, spot(shown, content).key((window, acts.menu.is_some()))))
            })
            .collect();
        placed.extend(close);
        placed
    }

    /// The point of the screen at `point` of the card of the window `id`.
    fn on_screen(
        &self,
        desk: &Desk,
        id: u64,
        point: (i32, i32),
        right_to_left: bool,
    ) -> Option<(i32, i32)> {
        let (arrangement, place) = self.laid(desk);
        let cards = self.cards(desk);
        let (_, card) =
            arrangement.places.iter().find(|(at, _)| cards.get(*at) == Some(&Card::Window(id)))?;
        let left = if right_to_left { arrangement.size.width - card.right() } else { card.left() };
        let screen = desk.screen(self.screen)?;
        let bottom = f64::from(screen.size.height) - crate::taskbar::HEIGHT - f64::from(ABOVE);
        let top = bottom - f64::from(place.size.1);
        let text = system::accessibility().text_size();
        let x = f64::from(place.margin[3]) + (left + f64::from(point.0)) * text;
        let y = top + (card.top() + f64::from(point.1)) * text;
        Some((x.round() as i32, y.round() as i32))
    }

    fn menu(&self, id: u64, at: (i32, i32), rtl: bool, cx: &mut Cx<PreviewsPanel>) {
        let point = self.on_screen(&self.desk.get(), id, at, rtl);
        if let Some(point) = point {
            let menu = ViewCommand::Menu(id, self.screen, point);
            cx.send(&self.desk, DeskCommand::View(menu));
        }
    }

    fn send(&self, command: PreviewCommand, cx: &mut Cx<PreviewsPanel>) {
        cx.send(&self.desk, DeskCommand::Preview(command));
    }

    fn keys() -> Vec<(KeyCode, bool, PreviewsCommand)> {
        let step = |by| PreviewsCommand::Desk(PreviewCommand::Step(by));
        vec![
            (KeyCode::ArrowRight, false, step(1)),
            (KeyCode::ArrowDown, false, step(1)),
            (KeyCode::ArrowLeft, false, step(-1)),
            (KeyCode::ArrowUp, false, step(-1)),
            (KeyCode::Enter, false, PreviewsCommand::Desk(PreviewCommand::Enter)),
            (KeyCode::Delete, false, PreviewsCommand::Desk(PreviewCommand::Delete)),
            (KeyCode::Escape, false, PreviewsCommand::Desk(PreviewCommand::Back)),
            (KeyCode::ContextMenu, false, PreviewsCommand::MenuKey),
            (KeyCode::F10, true, PreviewsCommand::MenuKey),
        ]
    }

    /// Follows the desk: closes once the previews are gone, and has the
    /// reader say what is chosen once it is another.
    fn look(&mut self, cx: &mut Cx<PreviewsPanel>) {
        let (chosen, name) = {
            let desk = self.desk.get();
            if desk.previews().is_none_or(|open| open.screen != self.screen) {
                cx.close_window();
                return;
            }
            let chosen = desk.previews().and_then(|open| open.chosen);
            let name =
                chosen.and_then(|card| Self::content(&desk, card, true, Size::new(0.0, 0.0)));
            (chosen, name.map(|(_, name, _)| name))
        };
        if self.said != chosen {
            self.said = chosen;
            if let Some(name) = name {
                cx.announce(name);
            }
        }
    }
}

/// The elements of the panel, each at its place.
type Placed = Vec<(Rect, Lie, Element<PreviewsCommand>)>;

/// The number a spot of `card` tells of, and what the pointer does on it.
fn acts_of(card: Card) -> (u64, Acts<PreviewsCommand>) {
    match card {
        Card::Window(id) => (
            id,
            Acts {
                hover: Some(PreviewsCommand::Hover),
                press: PreviewsCommand::Press,
                middle: Some(PreviewsCommand::Shut),
                menu: Some(PreviewsCommand::Menu),
            },
        ),
        Card::Group(group) => (
            u64::from(group),
            Acts {
                hover: Some(PreviewsCommand::HoverGroup),
                press: PreviewsCommand::PressGroup,
                middle: None,
                menu: None,
            },
        ),
    }
}

impl Component for PreviewsPanel {
    type Command = PreviewsCommand;

    fn view(&self) -> Element<PreviewsCommand> {
        let desk = self.desk.get();
        let (arrangement, place) = self.laid(&desk);
        let size = if arrangement.list {
            Size::new(LIST_WIDE, arrangement.size.height)
        } else {
            arrangement.size
        };
        let spots = at(size, true, self.spots(&desk, &arrangement));
        let frame = desk.on_frame();
        let panel = ground(Ground::Frame, list(t!("windows-list"), spots)).scheme(frame);
        let leave = PreviewsCommand::Desk(PreviewCommand::PanelLeave);
        let takes = Takes {
            keys: PreviewsPanel::keys(),
            any: None,
            mirrors: true,
            ground: None,
            wheel: None,
            focus: true,
            over: Some((PreviewsCommand::Desk(PreviewCommand::PanelEnter), leave)),
        };
        surface(takes, panel)
            .initial_focus()
            .offer(PreviewsCommand::Desk(PreviewCommand::Close))
            .panel_place(place)
    }

    fn run(&mut self, command: PreviewsCommand, cx: &mut Cx<PreviewsPanel>) {
        match command {
            PreviewsCommand::Desk(command) => self.send(command, cx),
            PreviewsCommand::Menu(id, at, rtl) => self.menu(id, at, rtl, cx),
            PreviewsCommand::MenuKey => {
                let chosen = self.desk.get().previews().and_then(|open| open.chosen);
                if let Some(Card::Window(id)) = chosen {
                    self.menu(id, (0, 0), self.bar.mirrored.load(Ordering::Relaxed), cx);
                }
            }
            PreviewsCommand::Hover(id, _) => {
                self.send(PreviewCommand::Point(Some(Card::Window(id))), cx);
            }
            PreviewsCommand::Press(id) => self.send(PreviewCommand::Show(Card::Window(id)), cx),
            PreviewsCommand::Shut(id) => self.send(PreviewCommand::Shut(id), cx),
            PreviewsCommand::HoverGroup(group, _) => {
                let group = Card::Group(group as u32);
                self.send(PreviewCommand::Point(Some(group)), cx);
            }
            PreviewsCommand::PressGroup(group) => {
                self.send(PreviewCommand::Show(Card::Group(group as u32)), cx);
            }
            PreviewsCommand::Look => self.look(cx),
        }
    }

    fn start(&self, cx: &mut Cx<PreviewsPanel>) {
        if self.desk.get().previews().is_some_and(|open| open.keyboard) {
            cx.take_keyboard();
        }
        cx.run_next(PreviewsCommand::Look);
    }

    fn subscriptions(&self) -> Subscriptions<PreviewsCommand> {
        subscriptions![changes(&self.desk, PreviewsCommand::Look)]
    }
}
