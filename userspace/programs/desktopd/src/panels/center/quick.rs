// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The center's quick settings: the tiles, the two sliders and the
//! battery's line, or in their place the list that a tile unfolded. What the
//! computer does not have is not there.

use dukui::access::Node;
use dukui::menu::Menu;
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;
use dukui::time::Weekday;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyCode, LayoutCx, PaintCx, UpdateCx,
    Widget,
};
use notifications::{Quiet, Schedule, Why};
use settings_file::hours;
use supplies::mode::Mode;

use super::super::{lines, own_picture};
use super::notes::NoteCommand;
use crate::desk::Desk;
use crate::look::{Face, Ground, Stroke, Way, arrow, aside, dot, ground, name, plate, strokes};
use crate::menus;
use crate::notes::Notes;
use crate::pictures::Own;
use crate::quick::{Asker, List, Quick, QuickCommand, Switch, Tile, Warmth, mode_name};

/// The room between two tiles, and how many stand beside each other.
const GAP: f64 = 6.0;
const ACROSS: usize = 3;

/// How large a tile's sign is.
const SIGN: f64 = 20.0;

/// How high a tile is.
const TILE: f64 = 68.0;

/// The room before a tile's words, and after them.
const INSET: f64 = 7.0;
const INSET_END: f64 = 3.0;

/// The least side of a small press.
const ARROW: f64 = 24.0;

/// The most height of a list that is as long as the computer makes it: ten
/// rows.
const LIST_MOST: f64 = 240.0;

/// How strongly a tile that cannot be changed shows.
const DIMMED: f64 = 0.5;

/// How wide the words after a slider are.
const AFTER: f64 = 78.0;

/// A press of what is on a tile of `quick`, and of its menu.
fn quick_of(command: QuickCommand) -> NoteCommand {
    NoteCommand::Quick(command)
}

/// How a tile is pressed.
struct Press {
    /// Whether it is lit.
    lit: bool,
    /// What it turns on or off, if that is what a press does.
    turns: Option<bool>,
    command: NoteCommand,
    /// Its list, which the arrow after its words opens.
    list: Option<List>,
    /// Whether the computer's administrator fixed what a press changes.
    fixed: bool,
}

impl Press {
    /// Whether a press opens the list, so that the arrow is the tile's.
    fn opens(&self) -> bool {
        self.list.is_some() && self.command == unfold(self.list)
    }
}

/// A small triangle, after the words of what opens.
fn on() -> Element<NoteCommand> {
    arrow(Way::On, Token::Muted).width(Length::Fixed(5.0)).height(Length::Fixed(7.0))
}

/// The room beside and below the press on a tile's last line.
const BESIDE: f64 = 7.0;
const UNDER: f64 = 3.0;

/// `face` with `last` on its foot. What is not pressed on `last` is pressed
/// on `face`, which layers of the same size would not let through.
/// While the tile is `lit` it is drawn as `face` is, in the colors of what is
/// on.
fn cornered(
    lit: bool,
    face: Element<NoteCommand>,
    last: Element<NoteCommand>,
) -> Element<NoteCommand> {
    <Cornered as Widget<NoteCommand>>::element_with(Cornered { lit }, [face, last])
}

/// The widget of [`cornered`].
#[derive(Clone, Copy, PartialEq)]
struct Cornered {
    lit: bool,
}

impl<C: Commands> Widget<C> for Cornered {
    type Element = Cornered;

    fn build(element: &Cornered, _cx: &mut BuildCx<'_>) -> Self {
        *element
    }

    fn update(&mut self, element: &Cornered, cx: &mut UpdateCx<'_>) {
        if *self != *element {
            *self = *element;
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        let width = (size.width - BESIDE).max(0.0);
        let room = Constraints::loose(Size::new(width, size.height));
        let last = cx.layout_child(1, room);
        cx.place_child(1, Point::new(BESIDE, size.height - last.height - UNDER));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
        cx.paint_child_of_item(1, self.lit, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// A tile: its sign, what it is called and how it is. One whose list is not
/// what a press opens has a press of its own at the end of its last line.
fn tile(sign: Element<NoteCommand>, called: Tile, how: Text, press: Press) -> Element<NoteCommand> {
    let side = Length::Fixed(SIGN);
    let opens = press.opens();
    let words = col![
        sign.width(side).height(side),
        name(called.name()),
        row![aside(how.clone()), opens.then(on)].spacing(4.0).align(Align::Center),
    ]
    .spacing(1.0)
    .align(Align::Start)
    .width(Length::Fill);
    // Less room after the words than before them: at the largest size the
    // longest name takes it. The tile centers them from top to bottom.
    let inside = row![spacer().width(Length::Fixed(INSET - INSET_END)), words]
        .spacing(0.0)
        .padding(INSET_END)
        .width(Length::Fill);
    let face = plate(Face::Tile(press.lit), called.name(), press.command.clone());
    let face = match press.turns {
        _ if opens => face.opens(false),
        Some(on) => face.turns(on),
        None => face,
    };
    let face =
        face.holds([inside]).width(Length::Fill).height(Length::Fixed(TILE)).id(called.key());
    // The tip is heard as the description, in place of how it is.
    let face = if press.fixed {
        face.tooltip(t!("fixed")).opacity(DIMMED)
    } else {
        face.description(how.clone())
    };
    let Some(list) = press.list.filter(|_| !opens) else { return face };
    // As wide as the words, so that the arrow comes after them.
    let under = plate(Face::Item, how.clone(), press.command)
        .unsaid()
        .holds([aside(how).unsaid().into_element()])
        .height(Length::Fixed(ARROW));
    let more = t!("more-of", name = called.name());
    let more = plate(Face::Item, more, unfold(Some(list)))
        .opens(false)
        .reached(false)
        .holds([row![on(), spacer().width(Length::Fill)]
            .align(Align::Center)
            .padding(4.0)
            .width(Length::Fill)])
        .width(Length::Fill)
        .min_width(ARROW)
        .height(Length::Fixed(ARROW));
    let last = row![under, more].spacing(0.0).width(Length::Fill);
    cornered(press.lit, face, last.into_element()).width(Length::Fill)
}

fn unfold(list: Option<List>) -> NoteCommand {
    quick_of(QuickCommand::Unfold(list))
}

fn system_icon(name: &str) -> Element<NoteCommand> {
    icon::decorative(name).into_element()
}

fn on_off(on: bool) -> Text {
    if on { t!("on") } else { t!("off") }
}

/// The minute of the day on the person's clock.
fn minute_now() -> u16 {
    let now = dukui::system::now().time_in(dukui::system::time_settings().zone());
    u16::from(now.hour()) * 60 + u16::from(now.minute())
}

/// What there is to say to who asked.
fn said(quick: &Quick, asker: Asker) -> Option<Element<NoteCommand>> {
    quick.said(asker).map(|said| text(said.clone()).caption().into_element())
}

/// The minute `minute` of a day in the person's way.
fn time(minute: u16) -> Text {
    let (hour, minute) = ((minute / 60) as u8, (minute % 60) as u8);
    format::time(Time::new(hour, minute))
}

/// The tiles that show: those chosen that the computer can have.
fn shown(quick: &Quick, desk: &Desk) -> Vec<Tile> {
    let mut chosen = quick.chosen();
    chosen.retain(|&tile| has(quick, desk, tile));
    chosen
}

/// Whether the computer can have `tile`.
fn has(quick: &Quick, desk: &Desk, tile: Tile) -> bool {
    match tile {
        Tile::Power => quick.power().is_some(),
        Tile::Network => desk.machine().network.is_some(),
        _ => true,
    }
}

/// The sign of `tile`, what it says and how it is pressed.
fn tile_of(quick: &Quick, desk: &Desk, quiet: bool, tile_is: Tile) -> Element<NoteCommand> {
    let turns =
        |on: bool, command, list, fixed| Press { lit: on, turns: Some(on), command, list, fixed };
    let opens = |lit, list| Press {
        lit,
        turns: None,
        command: unfold(Some(list)),
        list: Some(list),
        fixed: false,
    };
    let (sign, how, press) = match tile_is {
        Tile::Quiet => (
            own_picture(desk, Own::Quiet),
            on_off(quiet),
            turns(quiet, NoteCommand::Quiet(!quiet), Some(List::Quiet), false),
        ),
        Tile::Night => {
            let night = quick.is_on(Switch::NightLight);
            let how = match quick.night_from().zip(quick.night_to()) {
                Some((from, to)) if night && !hours::holds(from, to, minute_now()) => {
                    t!("night-light-at", time = time(from))
                }
                _ => on_off(night),
            };
            let flip = quick_of(QuickCommand::Flip(Switch::NightLight, !night));
            let fixed = quick.is_fixed(Switch::NightLight);
            (own_picture(desk, Own::Night), how, turns(night, flip, Some(List::Night), fixed))
        }
        Tile::Dark => {
            let dark = desk.dark();
            let turn = quick_of(QuickCommand::Dark(!dark));
            let fixed = quick.is_fixed(Switch::Contrast);
            (own_picture(desk, Own::Dark), on_off(dark), turns(dark, turn, None, fixed))
        }
        Tile::Aids => (system_icon("accessibility"), t!("options"), opens(false, List::Aids)),
        Tile::Power => {
            let now = quick.power();
            let how = now.map_or_else(
                || t!("off"),
                |now| now.mode().map_or_else(|| Text::data(&now.profile), mode_name),
            );
            let command = quick_of(QuickCommand::NextMode);
            let list = Some(List::Power);
            let press = Press { lit: true, turns: None, command, list, fixed: false };
            (system_icon("battery"), how, press)
        }
        Tile::Network => {
            let connected =
                desk.machine().network.as_ref().is_some_and(crate::machine::Network::connected);
            let how = if connected { t!("connected") } else { t!("not-connected") };
            (system_icon("network-workgroup"), how, opens(connected, List::Network))
        }
    };
    tile(sign, tile_is, how, press)
}

/// The menu of `tile`: what its arrow has, or on and off, then what takes it
/// off or chooses the tiles, and its page of Settings.
fn menu_of(quick: &Quick, desk: &Desk, quiet: bool, tile: Tile) -> Menu<NoteCommand> {
    let turn = |on| check_item(on, move |on| quick_of(QuickCommand::On(tile, on)));
    let modes = quick.power().filter(|now| now.may_change);
    Menu::untitled(|menu| {
        match tile {
            Tile::Quiet => lines::fill(menu, desk, menus::quiet(quiet), NoteCommand::Act),
            Tile::Night => {
                menu.push(turn(quick.is_on(Switch::NightLight)));
                menu.push(separator());
                menu.push(heading(t!("warmth")));
                for warmth in Warmth::ALL {
                    let command = quick_of(QuickCommand::Warmth(warmth));
                    menu.push(radio_item(warmth == quick.warmth(), command));
                }
            }
            Tile::Dark => menu.push(turn(desk.dark())),
            Tile::Aids => {
                for aid in Switch::AIDS {
                    let flip = move |on| quick_of(QuickCommand::Flip(aid, on));
                    menu.push(check_item(quick.is_on(aid), flip));
                }
            }
            Tile::Power => {
                for mode in Mode::ALL.into_iter().filter(|_| modes.is_some()) {
                    let holds = modes.is_some_and(|now| now.mode() == Some(mode));
                    menu.push(radio_item(holds, quick_of(QuickCommand::Mode(mode))));
                }
            }
            Tile::Network => {}
        }
        let first = tile == Tile::Network || tile == Tile::Power && modes.is_none();
        menu.push((!first).then(separator));
        menu.push(item(quick_of(QuickCommand::TakeOff(tile))));
        menu.push(item(unfold(Some(List::Tiles))));
        let settings = menus::tile_settings(tile, desk.rules());
        let settings = settings.into_iter().map(menus::Entry::Line).collect();
        lines::fill(menu, desk, settings, NoteCommand::Act);
    })
}

/// The tiles, with the arrows between them: left and right along the row,
/// up and down to the row above and below. Right on one with a list opens
/// it.
fn tiles_of(quick: &Quick, desk: &Desk, quiet: bool) -> Element<NoteCommand> {
    let shown = shown(quick, desk);
    let plain = |code| Stroke { code, control: false, shift: false };
    let cell = |(at, &of): (usize, &Tile)| {
        let list = match of {
            Tile::Quiet => Some(List::Quiet),
            Tile::Night => Some(List::Night),
            Tile::Aids => Some(List::Aids),
            Tile::Power => Some(List::Power),
            Tile::Network => Some(List::Network),
            Tile::Dark => None,
        };
        let go = |to: Option<usize>| {
            to.and_then(|to| shown.get(to)).map(|tile| NoteCommand::Focus(tile.key()))
        };
        let right = list.map(|list| unfold(Some(list))).or_else(|| go(Some(at + 1)));
        let keys = [
            (KeyCode::ArrowLeft, go(at.checked_sub(1))),
            (KeyCode::ArrowRight, right),
            (KeyCode::ArrowUp, go(at.checked_sub(ACROSS))),
            (KeyCode::ArrowDown, go(Some(at + ACROSS))),
        ];
        let keys = keys.into_iter().filter_map(|(code, to)| Some((plain(code), to?))).collect();
        let face = tile_of(quick, desk, quiet, of).context_menu(menu_of(quick, desk, quiet, of));
        strokes(keys, face).width(Length::Fill).key(of.key())
    };
    let mut cells: Vec<_> = shown.iter().enumerate().map(cell).collect();
    let mut rows = Vec::new();
    while !cells.is_empty() {
        let rest = cells.split_off(cells.len().min(ACROSS));
        // A row that is not full leaves the room of those that miss.
        let missing = (cells.len()..ACROSS).map(|_| spacer().width(Length::Fill));
        let row: Vec<_> = cells.into_iter().chain(missing).collect();
        rows.push(dukui::row(row).spacing(GAP).width(Length::Fill));
        cells = rest;
    }
    dukui::col(rows).spacing(GAP).width(Length::Fill)
}

/// A slider's line: its sign, the slider and what comes after it.
fn line(
    sign: Element<NoteCommand>,
    value: u8,
    command: fn(u8) -> QuickCommand,
    after: Element<NoteCommand>,
) -> Element<NoteCommand> {
    let side = Length::Fixed(SIGN);
    row![
        sign.width(side).height(side),
        slider(value, move |value| NoteCommand::Quick(command(value)))
            .range(0..=100)
            .width(Length::Fill),
        after.width(Length::Fixed(AFTER)),
    ]
    .spacing(8.0)
    .align(Align::Center)
    .width(Length::Fill)
}

/// The sign of the brightness, which the system's set has none for.
fn sun() -> Element<NoteCommand> {
    canvas(|painter, cx| {
        let middle = Point::new(cx.size().width / 2.0, cx.size().height / 2.0);
        let ink = cx.color(Token::Text);
        painter.fill(&Circle::new(middle, 3.5), ink);
        for (x, y) in [(1.0, 0.0), (0.7, 0.7), (0.0, 1.0), (-0.7, 0.7)] {
            for way in [1.0, -1.0] {
                let at = |far: f64| Point::new(middle.x + x * far * way, middle.y + y * far * way);
                let mut ray = Path::new();
                ray.move_to(at(5.5));
                ray.line_to(at(7.5));
                painter.stroke(&ray, ink, &StrokeStyle::new(1.3));
            }
        }
    })
    .into_element()
}

/// The sign of the sound: a loudspeaker with its waves, or crossed out.
fn speaker(muted: bool) -> Element<NoteCommand> {
    canvas(move |painter, cx| {
        let ink = cx.color(Token::Text);
        // Drawn on a square of 16, in the middle.
        let left = (cx.size().width - 16.0) / 2.0;
        let top = (cx.size().height - 16.0) / 2.0;
        let at = |x: f64, y: f64| Point::new(left + x, top + y);
        let mut body = Path::new();
        for (index, (x, y)) in
            [(2.0, 6.0), (5.0, 6.0), (9.0, 2.5), (9.0, 13.5), (5.0, 10.0), (2.0, 10.0)]
                .into_iter()
                .enumerate()
        {
            if index == 0 { body.move_to(at(x, y)) } else { body.line_to(at(x, y)) }
        }
        body.close();
        painter.fill(&body, ink);
        let line = StrokeStyle::new(1.4);
        let mut waves = Path::new();
        if muted {
            waves.move_to(at(11.0, 6.0));
            waves.line_to(at(15.0, 10.0));
            waves.move_to(at(15.0, 6.0));
            waves.line_to(at(11.0, 10.0));
        } else {
            waves.move_to(at(11.0, 5.5));
            waves.quad_to(at(13.2, 8.0), at(11.0, 10.5));
            waves.move_to(at(12.8, 3.5));
            waves.quad_to(at(16.4, 8.0), at(12.8, 12.5));
        }
        painter.stroke(&waves, ink, &line);
    })
    .into_element()
}

fn sound(quick: &Quick) -> Option<Element<NoteCommand>> {
    let (percent, muted) = quick.sound()?;
    let plays = quick.outputs().iter().find(|output| output.plays);
    let label = plays.map_or_else(|| t!("output"), |output| Text::data(&output.label));
    let after =
        plate(Face::Item, t!("output-is", name = label.clone()), unfold(Some(List::Outputs)))
            .opens(false)
            .holds([row![aside(label), on()].spacing(4.0).align(Align::Center).width(Length::Fill)])
            .width(Length::Fill)
            .height(Length::Fixed(SIGN));
    let mute = if muted { t!("unmute") } else { t!("mute") };
    let sign = plate(Face::Item, mute, NoteCommand::Quick(QuickCommand::Mute))
        .turns(muted)
        .holds([speaker(muted).width(Length::Fill).height(Length::Fill)]);
    Some(line(sign, percent, QuickCommand::Volume, after))
}

fn brightness(quick: &Quick) -> Option<Element<NoteCommand>> {
    let percent = quick.brightness()?;
    let after = aside(t!("percent", percent = percent)).into_element();
    Some(line(sun(), percent, QuickCommand::Brightness, after))
}

/// A row of a list, which has a dot where it is the one that is `chosen`.
fn choice(chosen: bool, command: NoteCommand, name: Text) -> Element<NoteCommand> {
    let inside = row![spacer().width(Length::Fixed(2.0)), dot(chosen), text(name.clone())]
        .spacing(GAP)
        .align(Align::Center)
        .width(Length::Fill);
    plate(Face::Item, name, command)
        .turns(chosen)
        .holds([inside])
        .width(Length::Fill)
        .height(Length::Fixed(ARROW))
}

/// A row that says how `name` is, at its end.
fn told(name: Text, how: Text) -> Element<NoteCommand> {
    row![text(name).into_element().width(Length::Fill), aside(how)]
        .spacing(GAP)
        .align(Align::Center)
        .width(Length::Fill)
}

fn caption(words: Text) -> Element<NoteCommand> {
    text(words).caption().into_element()
}

/// The list of the cards and tunnels, each with its state and address.
fn network(quick: &Quick, desk: &Desk) -> Vec<Element<NoteCommand>> {
    let cards = quick.cards().iter().map(|card| {
        let shown = if card.tunnel {
            t!("tunnel-name", name = Text::data(&card.name))
        } else {
            Text::data(&card.name)
        };
        let state = if card.up { t!("card-up") } else { t!("card-down") };
        let state = card.address.map_or(state, |address| Text::data(&address.to_string()));
        told(shown, state).key(card.name.clone())
    });
    let mut rows: Vec<_> = cards.collect();
    // Without the kernel's list, what the area's sign says.
    if rows.is_empty() {
        let network = desk.machine().network.as_ref();
        rows.extend(network.map(|network| text(network.words()).into_element()));
    }
    rows.push(caption(t!("network-change")));
    rows
}

/// The modes, and what uses power.
fn power(quick: &Quick) -> Vec<Element<NoteCommand>> {
    let now = quick.power();
    let modes = now.filter(|now| now.may_change).map(|now| {
        Mode::ALL.map(|mode| {
            let chosen = now.mode() == Some(mode);
            choice(chosen, quick_of(QuickCommand::Mode(mode)), mode_name(mode))
        })
    });
    let held = now
        .filter(|now| !now.may_change || now.mode().is_none())
        .map(|now| caption(t!("power-managed", profile = Text::data(&now.profile))));
    let mut rows: Vec<_> =
        modes.into_iter().flatten().chain(held).chain(said(quick, Asker::Power)).collect();
    rows.push(name(t!("using-power")).into_element());
    if quick.uses().is_empty() {
        rows.push(caption(t!("counting")));
    }
    rows.extend(quick.uses().iter().map(|(program, share)| {
        let share = format::percent(f64::from(*share) / 100.0);
        let name = Text::data(&program.name);
        let shown = match &program.folder {
            Some(folder) => t!("using-power-in", name = name, folder = Text::data(folder)),
            None => name,
        };
        told(shown, share).key(format!("{} {:?}", program.name, program.folder))
    }));
    rows
}

/// The tiles the computer can have, those that show first and in their
/// order, each with its box and the ways to move it.
fn chooser(quick: &Quick, desk: &Desk) -> Vec<Element<NoteCommand>> {
    let chosen = shown(quick, desk);
    let others = Tile::ALL.into_iter().filter(|&t| has(quick, desk, t) && !chosen.contains(&t));
    let all: Vec<Tile> = chosen.iter().copied().chain(others).collect();
    let move_it = |tile: Tile, up: bool, may: bool| {
        let side = Length::Fixed(ARROW);
        if !may {
            return spacer().width(side).height(side);
        }
        let way = if up { Way::Up } else { Way::Down };
        let said = if up {
            t!("move-up", name = tile.name())
        } else {
            t!("move-down", name = tile.name())
        };
        plate(Face::Item, said, quick_of(QuickCommand::Move(tile, up)))
            .holds([arrow(way, Token::Muted)])
            .width(side)
            .height(side)
    };
    let row = |(at, tile): (usize, Tile)| {
        let shows = at < chosen.len();
        let pick = toggle(shows, move |on| quick_of(QuickCommand::Show(tile, on)))
            .into_element()
            .accessible_name(tile.name())
            .width(Length::Fill);
        row![
            pick,
            move_it(tile, true, shows && at > 0),
            move_it(tile, false, shows && at + 1 < chosen.len()),
        ]
        .spacing(2.0)
        .align(Align::Center)
        .width(Length::Fill)
        .key(tile.key())
    };
    let mut rows: Vec<_> = all.into_iter().enumerate().map(row).collect();
    rows.extend(said(quick, Asker::Settings));
    rows.extend(menus::notification_settings(desk.rules()).map(|line| link(line).key("settings")));
    rows
}

/// A line that leads to a page of Settings, as a link.
fn link(line: menus::Line) -> Element<NoteCommand> {
    let words = line.words.clone();
    let inside = crate::look::link(words.clone()).into_element();
    plate(Face::Item, words, NoteCommand::Act(line))
        .holds([row![spacer().width(Length::Fixed(2.0)), inside].spacing(0.0).width(Length::Fill)])
        .width(Length::Fill)
        .height(Length::Fixed(ARROW))
}

/// Until when do not disturb is on, and what turned it on.
fn quiet_now(now: Quiet) -> Text {
    let until = now.until.and_then(|until| {
        let begins: DateTime = "1970-01-01T00:00:00Z".parse().ok()?;
        let until = begins.checked_add(Duration::from_secs(until.try_into().ok()?))?;
        Some(format::time(until.time()))
    });
    match (now.why, until) {
        (Why::Person, Some(until)) => t!("quiet-until", time = until),
        (Why::Person, None) => t!("quiet-without-end"),
        (Why::Schedule, Some(until)) => t!("quiet-by-schedule", time = until),
        (Why::Schedule, None) => t!("on"),
        (Why::FullScreen, _) => t!("quiet-full-screen"),
    }
}

/// When do not disturb comes on by itself.
fn quiet_hours(hours: &Schedule) -> Text {
    let (from, to) = (time(hours.from.of_day()), time(hours.to.of_day()));
    if hours.days.len() == 7 {
        return t!("quiet-schedule-daily", from = from, to = to);
    }
    // From the first, as the schedule numbers them.
    let week = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];
    let days = (1..).zip(week).filter(|(number, _)| hours.days.contains(number));
    let days = days.map(|(_, day)| format::weekday(day, format::Width::Short));
    let days = days.reduce(|before, day| t!("quiet-days", before = before, day = day));
    let days = days.unwrap_or_else(|| Text::data(""));
    t!("quiet-schedule", from = from, to = to, days = days)
}

/// The list `list` in place of the tiles.
fn list_of(quick: &Quick, desk: &Desk, notes: &Notes, list: List) -> Element<NoteCommand> {
    let (title, rows): (Text, Vec<Element<NoteCommand>>) = match list {
        List::Outputs => {
            let rows = quick.outputs().iter().map(|output| {
                let command = quick_of(QuickCommand::Output(output.name.clone()));
                choice(output.plays, command, Text::data(&output.label)).key(output.name.clone())
            });
            (t!("output"), rows.chain(said(quick, Asker::Sound)).collect())
        }
        List::Aids => {
            let rows = Switch::AIDS.map(|aid| {
                toggle(quick.is_on(aid), move |on| quick_of(QuickCommand::Flip(aid, on)))
                    .into_element()
                    .width(Length::Fill)
            });
            // Only root turns the reader on: the window server has no key
            // for it.
            let reader = caption(t!("reader-change"));
            let rows = rows.into_iter().chain([reader]).chain(said(quick, Asker::Settings));
            (t!("accessibility"), rows.collect())
        }
        List::Quiet => {
            let rows = menus::quiet(notes.quiet()).into_iter().filter_map(|entry| match entry {
                menus::Entry::Line(line) => {
                    let words = line.words.clone();
                    Some(choice(false, NoteCommand::Act(line), words))
                }
                _ => None,
            });
            let asked = &notes.settings().do_not_disturb;
            let now = asked.now.map(|now| caption(quiet_now(now)));
            let hours = asked.schedule.as_ref().map(|hours| caption(quiet_hours(hours)));
            (t!("do-not-disturb"), now.into_iter().chain(rows).chain(hours).collect())
        }
        List::Night => {
            let warmth = Warmth::ALL.map(|warmth| {
                let command = quick_of(QuickCommand::Warmth(warmth));
                choice(quick.warmth() == warmth, command, warmth.name())
            });
            let hours = match quick.night_from().zip(quick.night_to()) {
                Some((from, to)) => Some(t!("night-hours", from = time(from), to = time(to))),
                None => quick.is_on(Switch::NightLight).then(|| t!("night-no-hours")),
            };
            let head = name(t!("warmth")).into_element();
            let rows = [head].into_iter().chain(warmth).chain(hours.map(caption));
            (t!("night-light"), rows.chain(said(quick, Asker::Settings)).collect())
        }
        List::Power => (t!("power-mode"), power(quick)),
        List::Network => (t!("network"), network(quick, desk)),
        List::Tiles => (t!("tiles-title"), chooser(quick, desk)),
    };
    let side = Length::Fixed(24.0);
    let back = plate(Face::Item, t!("back"), unfold(None))
        .holds([icon::decorative("go-previous")
            .width(Length::Fixed(16.0))
            .height(Length::Fixed(16.0))])
        .width(side)
        .height(side);
    let head = row![back, name(title)].spacing(GAP).align(Align::Center);
    let rows = dukui::col(rows).spacing(4.0).width(Length::Fill);
    // The computer says how many outputs and cards there are, and the
    // notifications under the list keep their place.
    let rows = match list {
        List::Outputs | List::Network => {
            scroll(rows).width(Length::Fill).into_element().max_height(LIST_MOST)
        }
        _ => rows,
    };
    let inside = col![head, rows].spacing(GAP).width(Length::Fill);
    let plain = |code| Stroke { code, control: false, shift: false };
    // Escape is the center's, which goes back the same way.
    strokes(vec![(plain(KeyCode::ArrowLeft), unfold(None))], inside).width(Length::Fill)
}

/// The battery's line, with the gear at its end, or the gear on a line of
/// its own.
fn foot(desk: &Desk) -> Element<NoteCommand> {
    let side = Length::Fixed(SIGN);
    let battery = desk.machine().battery.map(|battery| {
        let sign = system_icon("battery");
        row![
            sign.width(side).height(side),
            name(battery.words()).style(TextStyle::body().size(12.0))
        ]
        .spacing(8.0)
        .align(Align::Center)
    });
    let gear = plate(Face::Item, t!("choose-tiles"), unfold(Some(List::Tiles)))
        .opens(false)
        .holds([system_icon("gear").width(Length::Fixed(14.0)).height(Length::Fixed(14.0))])
        .width(Length::Fixed(ARROW))
        .height(Length::Fixed(ARROW))
        .tooltip(t!("choose-tiles"));
    row![battery, spacer().width(Length::Fill), gear]
        .spacing(0.0)
        .align(Align::Center)
        .width(Length::Fill)
}

/// The quick settings of `quick`, and do not disturb, which `notes` have.
pub(super) fn tiles(quick: &Quick, desk: &Desk, notes: &Notes) -> Element<NoteCommand> {
    let inside = match quick.unfolded() {
        Some(list) => list_of(quick, desk, notes, list),
        None => col![
            tiles_of(quick, desk, notes.quiet()),
            said(quick, Asker::Settings),
            said(quick, Asker::Power),
            sound(quick),
            said(quick, Asker::Sound),
            brightness(quick),
            said(quick, Asker::Brightness),
            foot(desk),
        ]
        .spacing(GAP)
        .width(Length::Fill),
    };
    let inside = col![inside].padding(8.0).width(Length::Fill);
    ground(Ground::Sheet, inside).width(Length::Fill)
}
