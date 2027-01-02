// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Alt+Tab's panel: the cards of the windows in rows, or their lines where
//! the cards do not fit, in the middle of the screen. What is chosen and
//! where each lies is [`crate::switcher`]'s.

use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, edge, window_picture};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands};

use super::views::parts::{Acts, Backing, Face, Lie, Spot, Takes, at, backed, list, spot, surface};
use super::views::{hidden, icon, instead, spoken, title};
use super::{lay, over, points};
use crate::desk::{Desk, DeskCommand, SwitcherInput, ViewCommand};
use crate::look::{Face as PlateFace, Ground, cross, ground, plate, words};
use crate::switcher::{Arrangement, INSET, Key, PICTURE, Switcher, TITLE, UNDER_TITLE};
use crate::views::{Entry, View};

/// How large the icon beside a title is.
const SMALL_ICON: f64 = 16.0;

/// The size of the button that closes a window.
const CLOSE: Size = Size::new(20.0, 18.0);

/// How much of a minimized window's card shows.
const DIMMED: f64 = 0.6;

/// What reaches the panel.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SwitcherCommand {
    /// A key.
    Key(Key),
    /// A step of the wheel.
    Wheel(i32),
    /// The pointer moved over a window, at a point of its card.
    Hover(u64, (i32, i32)),
    /// A window was pressed.
    Press(u64),
    /// Its close button, or the middle button on it.
    Shut(u64),
    /// Its menu is asked for, at a point of its card, in a region that is
    /// read from right to left or not.
    Menu(u64, (i32, i32), bool),
    /// The menu of the chosen window is asked for by a key.
    MenuKey,
    /// Escape, or the panel was done with.
    Cancel,
    /// The desktop's state changed.
    Look,
}

impl Commands for SwitcherCommand {
    fn id(&self) -> &'static str {
        match self {
            SwitcherCommand::Key(_) => "switcher.key",
            SwitcherCommand::Wheel(_) => "switcher.wheel",
            SwitcherCommand::Hover(..) => "switcher.hover",
            SwitcherCommand::Press(_) => "switcher.press",
            SwitcherCommand::Shut(_) => "switcher.shut",
            SwitcherCommand::Menu(..) => "switcher.menu",
            SwitcherCommand::MenuKey => "switcher.menu-key",
            SwitcherCommand::Cancel => "switcher.cancel",
            SwitcherCommand::Look => "switcher.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SwitcherCommand::Cancel => Attributes::new().standard("app.close"),
            _ => Attributes::new(),
        }
    }
}

/// The panel while it is open.
pub(super) struct SwitcherPanel {
    desk: Shared<Desk>,
    /// Which view of the desk's it is.
    number: u64,
    shown: Switcher,
    /// The window that the screen reader was last told of.
    said: Option<u64>,
}

/// The panel of `switcher`, which is view `number` of `desk`.
pub(super) fn on(
    switcher: Switcher,
    number: u64,
    desk: &Shared<Desk>,
    held: &Desk,
) -> Window<SwitcherPanel> {
    let screen = switcher.screen();
    let place = place(&switcher, held);
    let panel = SwitcherPanel { desk: desk.clone(), number, shown: switcher, said: None };
    Window::new(panel).panel(Panel { dismiss: true, ..over(screen, "switcher", place) })
}

/// Where the panel's box lies on its screen, in points: its corner and its
/// size. It is in the middle, but for a taskbar at a side, beside which it
/// has the middle of the rest.
fn boxed(switcher: &Switcher, desk: &Desk) -> ((i32, i32), (u32, u32)) {
    let size = switcher.arrangement().size;
    let size = (points(size.width), points(size.height));
    let free = lay::work_area(desk, switcher.screen());
    let high = desk.screen(switcher.screen()).map_or(0, |screen| screen.size.height);
    let middle = |all: u32, part: u32| (all.saturating_sub(part) / 2) as i32;
    ((free.left + middle(free.size().0, size.0), middle(high, size.1)), size)
}

/// In the middle of the screen, the taskbar's rows with it.
fn place(switcher: &Switcher, desk: &Desk) -> PanelPlace {
    let ((_, top), size) = boxed(switcher, desk);
    let top = (top - lay::work_area(desk, switcher.screen()).top).max(0);
    PanelPlace { size, edges: edge::TOP, margin: [top, 0, 0, 0], reserve: 0 }
}

fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(left, top), Size::new(width, height))
}

/// What stands in place of the picture of a window that shows none, in a box
/// `width` wide.
fn stands(desk: &Desk, entry: &Entry, width: f64) -> Option<Element<SwitcherCommand>> {
    if entry.minimized {
        Some(instead(desk, entry, words(t!("minimized"))))
    } else if entry.private {
        Some(hidden(desk, entry, width, words(t!("contents-hidden"))))
    } else {
        None
    }
}

/// The picture of a card in its box.
fn picture(desk: &Desk, entry: &Entry, size: Size) -> Element<SwitcherCommand> {
    let inner = rect(1.0, 1.0, size.width - 2.0, size.height - 2.0);
    let (lie, shown) = match stands(desk, entry, inner.width()) {
        Some(stands) => (Lie::Middle, stands),
        None => (Lie::Fill, window_picture(entry.id).into_element()),
    };
    backed(Backing::Picture, at(size, true, vec![(inner, lie, shown)]))
}

/// The button that closes the window of the chosen card or line.
fn close_button(entry: &Entry) -> Element<SwitcherCommand> {
    plate(PlateFace::Close, t!("close-windows", count = 1), SwitcherCommand::Shut(entry.id))
        .reached(false)
        .holds([cross()])
        .width(Length::Fixed(CLOSE.width))
        .height(Length::Fixed(CLOSE.height))
}

/// The name of the desktop that the window of `entry` is on, where that is
/// not the one that shows.
fn elsewhere(desk: &Desk, entry: &Entry) -> Option<Text> {
    let place = usize::try_from(entry.elsewhere?).ok()?;
    Some(desk.desktop_name(entry.screen, place))
}

/// What the screen reader says of `entry`: as [`spoken`], with its desktop.
fn said_of(desk: &Desk, entry: &Entry) -> Text {
    match elsewhere(desk, entry) {
        Some(on) => t!("window-on-desktop", window = spoken(entry), desktop = on),
        None => spoken(entry),
    }
}

/// How high the line with a desktop's name in a picture is.
const CAPTION: f64 = 18.0;

/// The icon and title over a card's picture, with its close button while it
/// is chosen.
fn card(desk: &Desk, entry: &Entry, size: Size) -> Element<SwitcherCommand> {
    let inner = size.width - 2.0 * INSET;
    let title_left = INSET + SMALL_ICON + 6.0;
    let title_width = inner - SMALL_ICON - 12.0 - CLOSE.width;
    let mut parts = vec![
        (rect(INSET, INSET, SMALL_ICON, TITLE), Lie::Middle, icon(desk, entry, SMALL_ICON).key(0)),
        (
            rect(title_left, INSET, title_width, TITLE),
            Lie::Start,
            words(title(entry)).into_element().key(1),
        ),
        (
            rect(INSET, INSET + TITLE + UNDER_TITLE, inner, PICTURE),
            Lie::Fill,
            picture(desk, entry, Size::new(inner, PICTURE)).key(2),
        ),
    ];
    if let Some(name) = elsewhere(desk, entry) {
        let under = INSET + TITLE + UNDER_TITLE + PICTURE - CAPTION - 3.0;
        let name = words(name).style(TextStyle::caption()).centered().into_element();
        let line = backed(Backing::Pill, col![name].align(Align::Center).width(Length::Fill));
        parts.push((rect(INSET + 3.0, under, inner - 6.0, CAPTION), Lie::Fill, line.key(3)));
    }
    at(size, true, parts)
}

/// Where the close button of the card or line at `whole` lies.
fn close_place(whole: Rect, cards: bool) -> Rect {
    if cards {
        rect(whole.right() - INSET - CLOSE.width, whole.top() + INSET, CLOSE.width, TITLE)
    } else {
        rect(whole.right() - CLOSE.width - 6.0, whole.top(), CLOSE.width, whole.height())
    }
}

/// The line of a window in the list.
fn line(desk: &Desk, entry: &Entry, size: Size) -> Element<SwitcherCommand> {
    let title_left = 8.0 + SMALL_ICON + 8.0;
    let title_width = size.width - title_left - CLOSE.width - 12.0;
    // A line has no picture for the desktop's name to stand in.
    let shown = match elsewhere(desk, entry) {
        Some(on) => t!("window-on-desktop", window = title(entry), desktop = on),
        None => title(entry),
    };
    let parts = vec![
        (rect(8.0, 0.0, SMALL_ICON, size.height), Lie::Middle, icon(desk, entry, SMALL_ICON)),
        (rect(title_left, 0.0, title_width, size.height), Lie::Start, words(shown).into_element()),
    ];
    at(size, true, parts)
}

impl SwitcherPanel {
    /// The cards or lines of `arrangement`.
    fn windows(&self, arrangement: &Arrangement) -> Vec<(Rect, Lie, Element<SwitcherCommand>)> {
        let desk = self.desk.get();
        let entries = self.shown.entries();
        let mut close = None;
        let windows = arrangement.windows.iter().map(|&(place, rect)| {
            let entry = &entries[place];
            let chosen = place == self.shown.chosen_at();
            let (face, content) = if arrangement.cards {
                (Face::Card, card(&desk, entry, rect.size))
            } else {
                (Face::Line, line(&desk, entry, rect.size))
            };
            if chosen {
                let button = close_button(entry);
                close = Some((close_place(rect, arrangement.cards), Lie::Middle, button));
            }
            let shown = Spot {
                window: entry.id,
                face,
                name: said_of(&desk, entry),
                chosen,
                position: Some((place + 1, entries.len())),
                acts: Acts {
                    hover: Some(SwitcherCommand::Hover),
                    press: SwitcherCommand::Press,
                    middle: Some(SwitcherCommand::Shut),
                    menu: Some(SwitcherCommand::Menu),
                },
            };
            let element = spot(shown, content).key(entry.id);
            let element = if entry.minimized { element.opacity(DIMMED) } else { element };
            (rect, Lie::Fill, element)
        });
        let mut windows: Vec<_> = windows.collect();
        windows.extend(close);
        windows
    }

    /// The point of the screen at `point` of the card of the window `id`, in
    /// a language that is read in the direction of `right_to_left`.
    fn on_screen(&self, id: u64, point: (i32, i32), right_to_left: bool) -> Option<(i32, i32)> {
        let arrangement = self.shown.arrangement();
        let entries = self.shown.entries();
        let (_, card) = arrangement.windows.iter().find(|(at, _)| entries[*at].id == id)?;
        let left = if right_to_left { arrangement.size.width - card.right() } else { card.left() };
        let ((x, y), _) = boxed(&self.shown, &self.desk.get());
        let text = system::accessibility().text_size();
        let at = |start: i32, lengths: f64| start + (lengths * text).round() as i32;
        Some((at(x, left + f64::from(point.0)), at(y, card.top() + f64::from(point.1))))
    }

    /// Opens the menu of the chosen window in the middle of its card.
    fn menu(&self, cx: &mut Cx<SwitcherPanel>) {
        let Some(id) = self.shown.chosen().map(|entry| entry.id) else { return };
        let arrangement = self.shown.arrangement();
        let entries = self.shown.entries();
        let card = arrangement.windows.iter().find(|(at, _)| entries[*at].id == id);
        let Some((_, card)) = card else { return };
        let middle = |length: f64| (length / 2.0).round() as i32;
        let point = (middle(card.width()), middle(card.height()));
        if let Some(at) = self.on_screen(id, point, false) {
            let menu = ViewCommand::Menu(id, self.shown.screen(), at);
            cx.send(&self.desk, DeskCommand::View(menu));
        }
    }

    fn send(&self, input: SwitcherInput, cx: &mut Cx<SwitcherPanel>) {
        cx.send(&self.desk, DeskCommand::View(ViewCommand::Switcher(input)));
    }

    /// Has the reader say what is chosen, once it is another.
    fn announce(&mut self, cx: &mut Cx<SwitcherPanel>) {
        let Some(entry) = self.shown.chosen() else { return };
        if self.said != Some(entry.id) {
            self.said = Some(entry.id);
            let said = said_of(&self.desk.get(), entry);
            cx.announce(said);
        }
    }

    fn keys() -> Vec<(KeyCode, bool, SwitcherCommand)> {
        [
            (KeyCode::Tab, false, Key::Step(1)),
            (KeyCode::Tab, true, Key::Step(-1)),
            // The key above Tab, whose own panel this may be.
            (KeyCode::Backquote, false, Key::Step(1)),
            (KeyCode::Backquote, true, Key::Step(-1)),
            (KeyCode::ArrowRight, false, Key::Step(1)),
            (KeyCode::ArrowLeft, false, Key::Step(-1)),
            (KeyCode::ArrowDown, false, Key::Row(1)),
            (KeyCode::ArrowUp, false, Key::Row(-1)),
            (KeyCode::Home, false, Key::First),
            (KeyCode::End, false, Key::Last),
            (KeyCode::Delete, false, Key::Delete),
        ]
        .into_iter()
        .map(|(code, shift, key)| (code, shift, SwitcherCommand::Key(key)))
        .chain([
            (KeyCode::Escape, false, SwitcherCommand::Cancel),
            (KeyCode::ContextMenu, false, SwitcherCommand::MenuKey),
            (KeyCode::F10, true, SwitcherCommand::MenuKey),
        ])
        .collect()
    }

    /// Follows the desk's view, or closes once it is gone.
    fn look(&mut self, cx: &mut Cx<SwitcherPanel>) {
        let now = {
            let desk = self.desk.get();
            match desk.view() {
                Some(View::Switcher(switcher)) if desk.views_opened() == self.number => {
                    Some(Some(switcher.clone()))
                }
                _ if desk.views_opened() >= self.number => Some(None),
                // The desk has not heard of this one yet.
                _ => None,
            }
        };
        match now {
            Some(Some(switcher)) => {
                self.shown = switcher;
                self.announce(cx);
            }
            Some(None) => cx.close_window(),
            None => {}
        }
    }
}

impl Component for SwitcherPanel {
    type Command = SwitcherCommand;

    fn view(&self) -> Element<SwitcherCommand> {
        let arrangement = self.shown.arrangement();
        let size = arrangement.size;
        let windows = at(size, true, self.windows(&arrangement));
        let frame = self.desk.get().on_frame();
        let panel = ground(Ground::Frame, list(t!("windows-list"), windows).scheme(frame));
        let takes = Takes {
            keys: SwitcherPanel::keys(),
            any: None,
            mirrors: true,
            ground: None,
            wheel: Some(SwitcherCommand::Wheel),
            focus: true,
            over: None,
        };
        surface(takes, panel)
            .initial_focus()
            .offer(SwitcherCommand::Cancel)
            .panel_place(place(&self.shown, &self.desk.get()))
            .window_title(t!("windows"))
    }

    fn run(&mut self, command: SwitcherCommand, cx: &mut Cx<SwitcherPanel>) {
        match command {
            SwitcherCommand::Key(key) => self.send(SwitcherInput::Key(key), cx),
            SwitcherCommand::Wheel(by) => self.send(SwitcherInput::Key(Key::Step(by)), cx),
            SwitcherCommand::Hover(window, point) => {
                self.send(SwitcherInput::Hover(window, point), cx);
            }
            SwitcherCommand::Press(window) => self.send(SwitcherInput::Press(window), cx),
            SwitcherCommand::Shut(window) => self.send(SwitcherInput::Close(window), cx),
            SwitcherCommand::Menu(window, point, right_to_left) => {
                if let Some(at) = self.on_screen(window, point, right_to_left) {
                    let menu = ViewCommand::Menu(window, self.shown.screen(), at);
                    cx.send(&self.desk, DeskCommand::View(menu));
                }
            }
            SwitcherCommand::MenuKey => self.menu(cx),
            SwitcherCommand::Cancel => self.send(SwitcherInput::Cancel, cx),
            SwitcherCommand::Look => self.look(cx),
        }
    }

    fn start(&self, cx: &mut Cx<SwitcherPanel>) {
        cx.run_next(SwitcherCommand::Look);
    }

    fn subscriptions(&self) -> Subscriptions<SwitcherCommand> {
        subscriptions![changes(&self.desk, SwitcherCommand::Look)]
    }
}
