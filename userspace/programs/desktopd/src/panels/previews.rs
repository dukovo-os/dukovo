// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel of a button's previews: a card for each window with its
//! picture, or a list of titles where the cards do not fit. When it opens
//! and closes and where each card lies is [`crate::previews`]'s.

use std::sync::{Arc, Mutex, PoisonError};

use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, ScreenId, window_picture};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands};

use super::lay::{self, Over};
use super::views::parts::{Acts, Backing, Face, Lie, Spot, Takes, at, backed, list, spot, surface};
use super::views::{app_name, hidden, icon, spoken, title};
use super::{over, own_picture, points};
use crate::desk::{Desk, DeskCommand, PreviewCommand, ViewCommand};
use crate::look::{Face as PlateFace, Ground, cross, ground, plate, unsaved, words};
use crate::pictures::Own;
use crate::previews::{
    Arrangement, BESIDE, Card, LIST_WIDE, arrange, card_size, picture_box, scrolled_to, start_of,
};
use crate::taskbar::Which;
use crate::taskbar::titles::Laid;
use crate::views::Entry;

/// How large the icon beside a title is.
const SMALL_ICON: f64 = 16.0;

/// The room between an icon and its title in a card, and in the list.
const CARD_GAP: f64 = 6.0;
const LIST_GAP: f64 = 8.0;

/// The room between a card's edge and what is on it, its line with it.
const INSET: f64 = 7.0;

/// How high a card's title is, and where its picture's box starts.
const TITLE: f64 = 20.0;
const PICTURE_TOP: f64 = INSET + TITLE + 5.0;

/// The line under the picture of a window that shows something not saved: how
/// high it is, and the room before its words.
const UNSAVED: f64 = 19.0;
const UNSAVED_INSET: f64 = 4.0;

/// The room between the pictures of a group's windows.
const BETWEEN: f64 = 2.0;

/// The size of the button that closes a window.
const CLOSE: Size = Size::new(20.0, 18.0);

/// How much of the picture of a window that is minimized or does not answer
/// shows.
const DIMMED: f64 = 0.6;

/// The buttons of a taskbar as it laid them out last, which the previews
/// over them are centered on.
pub(super) type Buttons = Arc<Mutex<Option<Laid>>>;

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
    /// Its close button, or the middle button on it.
    ShutGroup(u64),
    /// A step of the wheel over a list that is longer than the screen.
    Wheel(i32),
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
            PreviewsCommand::ShutGroup(_) => "previews.shut-group",
            PreviewsCommand::Wheel(_) => "previews.wheel",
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
    buttons: Buttons,
    /// The card that the screen reader was last told of.
    said: Option<Card>,
    /// The button whose list is scrolled.
    listed: Option<Which>,
    /// The first row of a list that shows.
    first: usize,
}

/// The panel of the open previews of `desk` on `screen`, whose taskbar has
/// the `buttons`.
pub(super) fn on(screen: ScreenId, buttons: Buttons, desk: &Shared<Desk>) -> Window<PreviewsPanel> {
    let panel =
        PreviewsPanel { desk: desk.clone(), screen, buttons, said: None, listed: None, first: 0 };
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

/// What shows of the window of `entry` in `room`.
fn shown(desk: &Desk, entry: &Entry, room: Size) -> Element<PreviewsCommand> {
    if entry.private {
        return hidden(desk, entry, room.width, words(t!("contents-hidden")));
    }
    let shape = fitted(entry.place.size, room);
    let shown = window_picture(entry.id)
        .into_element()
        .width(Length::Fixed(shape.width))
        .height(Length::Fixed(shape.height));
    if entry.minimized || entry.stuck { shown.opacity(DIMMED) } else { shown }
}

/// The title of `entry`, after a dot where what it shows is not saved.
fn marked_title(entry: &Entry) -> Text {
    let title = title(entry);
    if entry.edited { t!("window-edited-title", title = title) } else { title }
}

/// The picture of `entry` in a card's box.
fn picture(desk: &Desk, entry: &Entry, within: Size) -> Placed {
    let room = rect(1.0, 1.0, within.width - 2.0, within.height - 2.0);
    vec![(room, Lie::Middle, shown(desk, entry, room.size))]
}

/// The pictures of a group's windows in a card's box, each where it stands
/// beside the others.
fn group_picture(desk: &Desk, entries: &[Entry], within: Size) -> Placed {
    let places = entries.iter().map(|entry| entry.place);
    let Some(around) = places.reduce(|all, place| all.union(&place)) else { return Vec::new() };
    let whole = fitted(around.size, Size::new(within.width - 2.0, within.height - 2.0));
    let scale = whole.width / around.width().max(1.0);
    let middle = |room: f64, of: f64| ((room - of) / 2.0).floor();
    let left = middle(within.width, whole.width);
    let top = middle(within.height, whole.height);
    let part = |entry: &Entry| {
        let from = entry.place.origin - around.origin;
        let place = rect(
            left + from.x * scale,
            top + from.y * scale,
            entry.place.width() * scale,
            entry.place.height() * scale,
        );
        let place = place.inset(BETWEEN / 2.0);
        (place, Lie::Middle, shown(desk, entry, place.size))
    };
    entries.iter().map(part).collect()
}

/// A card: `icon` and `title` over the box of `pictures`, which is as large
/// as `within`, over that what it shows is not saved where it is `edited`.
fn card(
    icon: Element<PreviewsCommand>,
    title: Text,
    (within, pictures): (Size, Placed),
    edited: bool,
    size: Size,
) -> Element<PreviewsCommand> {
    let title_left = INSET + SMALL_ICON + CARD_GAP;
    let title_width = size.width - title_left - INSET - CLOSE.width - CARD_GAP;
    // The windows of a screen lie the same whichever way its words run.
    let pictures = backed(Backing::Picture, at(within, false, pictures));
    let mut parts = vec![
        (rect(INSET, INSET, SMALL_ICON, TITLE), Lie::Middle, icon),
        (rect(title_left, INSET, title_width, TITLE), Lie::Start, words(title).into_element()),
        (rect(INSET, PICTURE_TOP, within.width, within.height), Lie::Fill, pictures),
    ];
    if edited {
        let under = PICTURE_TOP + within.height;
        let width = within.width - 2.0 * UNSAVED_INSET;
        let line = unsaved(t!("not-saved-yet"));
        let place = rect(INSET + UNSAVED_INSET, under, width, UNSAVED);
        parts.push((place, Lie::Start, line.into_element()));
    }
    at(size, true, parts)
}

/// The row of a window, or of a group, in the list.
fn row(icon: Element<PreviewsCommand>, title: Text, size: Size) -> Element<PreviewsCommand> {
    let inset = 7.0;
    let title_left = inset + SMALL_ICON + LIST_GAP;
    let title_width = size.width - title_left - CLOSE.width - 2.0 * inset;
    let title = words(title).into_element();
    let parts = vec![
        (rect(inset, 0.0, SMALL_ICON, size.height), Lie::Middle, icon),
        (rect(title_left, 0.0, title_width, size.height), Lie::Start, title),
    ];
    at(size, true, parts)
}

/// The button that closes the `count` windows of the chosen card or row,
/// for which it sends `command`.
fn close_button(count: usize, command: PreviewsCommand) -> Element<PreviewsCommand> {
    plate(PlateFace::Close, t!("close-windows", count = count), command)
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

/// The title of the group whose windows are `entries`: their apps' names.
fn group_title(entries: &[Entry]) -> Text {
    match entries {
        [] => Text::data(""),
        [one] => app_name(one),
        [first, second] => {
            t!("group-two", first = app_name(first), second = app_name(second))
        }
        [first, second, more @ ..] => {
            t!("group-more", first = app_name(first), second = app_name(second), count = more.len())
        }
    }
}

impl PreviewsPanel {
    /// The cards of the open previews of this screen.
    fn cards(&self, desk: &Desk) -> Vec<Card> {
        let open = desk.previews().filter(|open| open.screen == self.screen);
        open.map_or_else(Vec::new, |open| desk.cards(open.screen, &open.which))
    }

    /// The window that `card` of the open previews shows.
    fn window_of(desk: &Desk, card: Card) -> Option<Entry> {
        let Card::Window(id) = card else { return None };
        let open = desk.previews()?;
        desk.previewed(open.screen, &open.which).into_iter().find(|entry| entry.id == id)
    }

    /// Where the middle of the button `which` lies along the taskbar, from
    /// its start, in the screen's points.
    fn center(&self, desk: &Desk, which: &Which) -> f64 {
        let buttons = self.buttons.lock().unwrap_or_else(PoisonError::into_inner);
        buttons
            .as_ref()
            .map_or(0.0, |laid| laid.middle(laid.at(which).unwrap_or(0), &lay::measures(desk)))
    }

    /// The arrangement of the cards and where the panel lies.
    fn laid(&self, desk: &Desk) -> (Arrangement, PanelPlace) {
        let cards = self.cards(desk);
        let side = lay::measures(desk).is_side();
        let (width, height) = lay::beside_bar(desk, self.screen).size();
        // The bar takes its own room, and the ends of it stay free.
        let from_bar = f64::from(lay::ROOM);
        let around =
            if side { (from_bar + BESIDE, 2.0 * BESIDE) } else { (2.0 * BESIDE, from_bar) };
        let text = system::accessibility().text_size();
        let within = |length: u32, around: f64| ((f64::from(length) - around) / text).max(0.0);
        let room = Size::new(within(width, around.0), within(height, around.1));
        let mut card = card_size(desk.settings().previews.size);
        if cards.iter().any(|&card| Self::window_of(desk, card).is_some_and(|entry| entry.edited)) {
            card.height += UNSAVED;
        }
        let arrangement = arrange(cards.len().max(1), self.first, room, card);
        let size = (points(arrangement.size.width), points(arrangement.size.height));
        let center = desk.previews().map_or(0.0, |open| self.center(desk, &open.which));
        let (length, long) = if side { (size.1, height) } else { (size.0, width) };
        let aside = start_of(center, f64::from(length), f64::from(long)).round() as u32;
        (arrangement, lay::place(desk, self.screen, Over::Orb, size, aside))
    }

    /// What one card or row is, its name, and how many windows its close
    /// button closes.
    fn content(
        desk: &Desk,
        card_of: Card,
        list: bool,
        size: Size,
    ) -> Option<(Element<PreviewsCommand>, Text, usize)> {
        let within = picture_box(desk.settings().previews.size);
        match card_of {
            Card::Window(_) => {
                let entry = Self::window_of(desk, card_of)?;
                let (icon, title) = (icon(desk, &entry, SMALL_ICON), marked_title(&entry));
                let content = if list {
                    row(icon, title, size)
                } else {
                    let picture = picture(desk, &entry, within);
                    card(icon, title, (within, picture), entry.edited, size)
                };
                Some((content, spoken(&entry), 1))
            }
            Card::Group(group) => {
                let entries = desk.grouped(group);
                let (title, count) = (group_title(&entries), entries.len());
                let name = t!("window-group", names = title.clone(), count = count);
                let icon = own_picture(desk, Own::Layouts);
                let content = if list {
                    row(icon, title, size)
                } else {
                    let pictures = group_picture(desk, &entries, within);
                    card(icon, title, (within, pictures), false, size)
                };
                Some((content, name, count))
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
                let (content, name, count) =
                    Self::content(desk, card_of, arrangement.list, place.size)?;
                let chosen = chosen == Some(card_of);
                let (window, acts) = acts_of(card_of);
                if let Some(shut) = acts.middle.filter(|_| chosen) {
                    let button = close_button(count, shut(window));
                    close = Some((close_place(place, arrangement.list), Lie::Middle, button));
                }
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
        let corner = lay::corner(lay::work_area(desk, self.screen), &place);
        let text = system::accessibility().text_size();
        let x = f64::from(corner.0) + (left + f64::from(point.0)) * text;
        let y = f64::from(corner.1) + (card.top() + f64::from(point.1)) * text;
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

    /// Scrolls a list `by` rows.
    fn scroll(&mut self, by: i32) {
        let (arrangement, _) = self.laid(&self.desk.get());
        let first = arrangement.places.first().map_or(0, |&(at, _)| at);
        self.first = first.saturating_add_signed(by as isize);
        // Kept within the list, so that a step back is taken at once.
        let (arrangement, _) = self.laid(&self.desk.get());
        self.first = arrangement.places.first().map_or(0, |&(at, _)| at);
    }

    /// Scrolls a list as little as it takes for the card `chosen` to show.
    fn follow_choice(&mut self, chosen: Option<Card>) {
        let desk = self.desk.get();
        let cards = self.cards(&desk);
        let Some(at) = chosen.and_then(|card| cards.iter().position(|&of| of == card)) else {
            return;
        };
        let (arrangement, _) = self.laid(&desk);
        let shown = arrangement.places.len();
        let first = arrangement.places.first().map_or(0, |&(first, _)| first);
        drop(desk);
        self.first = scrolled_to(first, at, shown);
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
        let listed = self.desk.get().previews().map(|open| open.which.clone());
        if self.listed != listed {
            (self.listed, self.first) = (listed, 0);
        }
        if self.said != chosen {
            self.said = chosen;
            self.follow_choice(chosen);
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
                middle: Some(PreviewsCommand::ShutGroup),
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
        let panel = ground(Ground::Frame, list(t!("windows-list"), spots).scheme(frame));
        let leave = PreviewsCommand::Desk(PreviewCommand::PanelLeave);
        let takes = Takes {
            keys: PreviewsPanel::keys(),
            any: None,
            mirrors: true,
            ground: None,
            wheel: Some(PreviewsCommand::Wheel),
            focus: true,
            over: Some((PreviewsCommand::Desk(PreviewCommand::PanelEnter), leave)),
        };
        surface(takes, panel)
            .initial_focus()
            .offer(PreviewsCommand::Desk(PreviewCommand::Close))
            .panel_place(place)
            .window_title(t!("windows"))
    }

    fn run(&mut self, command: PreviewsCommand, cx: &mut Cx<PreviewsPanel>) {
        match command {
            PreviewsCommand::Desk(command) => self.send(command, cx),
            PreviewsCommand::Menu(id, at, rtl) => self.menu(id, at, rtl, cx),
            PreviewsCommand::MenuKey => {
                let chosen = self.desk.get().previews().and_then(|open| open.chosen);
                if let Some(Card::Window(id)) = chosen {
                    self.menu(id, (0, 0), lay::mirrored(), cx);
                }
            }
            PreviewsCommand::Hover(id, _) => {
                self.send(PreviewCommand::Point(Some(Card::Window(id))), cx);
            }
            PreviewsCommand::Press(id) => self.send(PreviewCommand::Show(Card::Window(id)), cx),
            PreviewsCommand::Shut(id) => self.send(PreviewCommand::Shut(Card::Window(id)), cx),
            PreviewsCommand::ShutGroup(group) => {
                self.send(PreviewCommand::Shut(Card::Group(group as u32)), cx);
            }
            PreviewsCommand::HoverGroup(group, _) => {
                let group = Card::Group(group as u32);
                self.send(PreviewCommand::Point(Some(group)), cx);
            }
            PreviewsCommand::PressGroup(group) => {
                self.send(PreviewCommand::Show(Card::Group(group as u32)), cx);
            }
            PreviewsCommand::Wheel(by) => self.scroll(by),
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
