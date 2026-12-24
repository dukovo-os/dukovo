// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notification area: the network, the volume and the battery as marks
//! with a tip, on the main screen, and the clock on every one. In a column
//! the marks lie under each other, and the clock in short lines. A mark that
//! the person hid stands behind an arrow at the area's inner end
//! ([`super::tray`]).

use dukui::image::Image;
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::{CanvasCx, Commands};
use settings_file::desktop::{AreaIcon, Edge};

use super::super::lines;
use super::{Part, Taskbar, TaskbarCommand, fixed, gap, point, space};
use crate::desk::Desk;
use crate::look::{Face, Under, mark, plate, spot, toned, words};
use crate::machine::{Battery, Machine};
use crate::menus;
use crate::pictures::Own;
use crate::taskbar::ink::Ink;
use crate::taskbar::measure::Clock;

/// The place of a mark, and the mark in it.
pub(super) const PLACE: Size = Size::new(24.0, 30.0);
const MARK: f64 = 16.0;

/// The least of the bar that shows over a mark's place and under it,
/// together.
const AROUND: f64 = 4.0;

/// The room between the time and the date beside it, and at the sides of
/// the clock and of the battery's percent.
const BESIDE: f64 = 6.0;
const EDGE: f64 = 8.0;
const PERCENT: f64 = 4.0;

/// How large the area's words are, and the date in a narrow column.
const WORDS: f32 = 12.0;
const SMALL: f32 = 10.0;

/// How much of a plate's height a line of them takes, whose letters are
/// not as high as the line.
const LINE: f64 = 15.0;

/// The room under the clock of a column.
const FOOT: f64 = 6.0;

/// The time of day as the clock shows it.
pub(super) fn time(time: Time, seconds: bool) -> Text {
    if seconds { format::time_with_seconds(time) } else { format::time(time) }
}

/// The mark `own` of the area in `ink`.
fn drawn<C: Commands>(desk: &Desk, own: Own, ink: Ink) -> Element<C> {
    let picture: Option<Image> = desk.mark(own, ink).cloned();
    match picture {
        Some(picture) => image::decorative(picture).into_element(),
        None => spacer(),
    }
}

/// `text` on a line of the bar in `ink`.
fn line<C: Commands>(ink: Ink, text: &Text, size: f32) -> Element<C> {
    let style = TextStyle::caption().size(size);
    words(text.clone()).style(style).in_ink(ink).centered().into_element()
}

/// The number of the ISO week that `day` is in: the week of its Thursday,
/// counted from the first Thursday of the year.
fn week(day: Date) -> i64 {
    let thursday = day.plus_days(3 - i64::from(day.weekday().days_from_monday()));
    let first = Date::new(thursday.year(), 1, 1).expect("every year has a first day");
    first.days_until(thursday) / 7 + 1
}

/// A battery filled as far as `battery` is charged, with a bolt while it
/// takes charge, drawn in `ink`.
fn battery<C: Commands>(battery: Battery, ink: Ink) -> Element<C> {
    canvas(move |painter, cx| draw_battery(painter, cx, battery, ink)).into_element()
}

fn draw_battery(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, battery: Battery, ink: Ink) {
    let (percent, charging) = (battery.charge.percent, battery.charging());
    let (ink, low, held) = match ink {
        Ink::Light => (ink.color(), Color::rgb8(255, 120, 90), Color::rgb8(108, 210, 96)),
        Ink::Dark => (ink.color(), Color::rgb8(176, 32, 16), Color::rgb8(24, 112, 32)),
    };
    let unit = cx.size().width / MARK;
    let part = |x: f64, y: f64, width: f64, height: f64| {
        Rect::new(Point::new(x * unit, y * unit), Size::new(width * unit, height * unit))
    };
    painter.stroke(
        &RoundedRect::new(part(1.5, 4.5, 11.0, 7.0), 1.5 * unit),
        ink,
        &StrokeStyle::new(unit),
    );
    painter.fill(&part(13.5, 6.5, 1.0, 3.0), ink);
    let fill = if percent <= supplies::LOW && !charging { low } else { held };
    painter.fill(&part(3.0, 6.0, 8.0 * f64::from(percent.min(100)) / 100.0, 4.0), fill);
    if charging {
        let bolt = [(8.2, 2.6), (4.6, 8.6), (6.8, 8.6), (5.8, 13.4), (9.6, 7.2), (7.4, 7.2)];
        let mut path = Path::new();
        path.move_to(Point::new(bolt[0].0 * unit, bolt[0].1 * unit));
        for (x, y) in &bolt[1..] {
            path.line_to(Point::new(x * unit, y * unit));
        }
        path.close();
        painter.stroke(&path, Color::rgb8(20, 30, 45), &StrokeStyle::new(1.6 * unit));
        painter.fill(&path, Color::rgb8(255, 226, 140));
    }
}

/// A mark of the area, `high`, whose tip is `said`, `drawn` in an ink over
/// what `under` says, with `beside` it.
fn state<C: Commands>(
    (under, high): (Under, f64),
    said: Text,
    drawn: impl Fn(Ink) -> Element<C>,
    beside: Option<Text>,
) -> Element<C> {
    let side = fixed(MARK);
    let mark_of = |ink| drawn(ink).width(side).height(side);
    let plate = mark(Face::Tray, said.clone()).in_points(point());
    let place = match beside {
        Some(beside) => {
            // One shade under both, so that none lies over the mark.
            let both = toned(under, |ink| {
                let words = line(ink, &beside, WORDS);
                row![mark_of(ink), gap(PERCENT), words].spacing(0.0).align(Align::Center)
            });
            let row = row![gap(PERCENT), both, gap(PERCENT)];
            plate.holds([row.spacing(0.0).align(Align::Center)])
        }
        None => plate.holds([toned(under, mark_of)]).width(fixed(PLACE.width)),
    };
    place.height(fixed(high)).tooltip(said)
}

/// The marks of what `machine` has, in the order that they show, each with
/// the icon that it is, over what `under` says and `high`.
pub(super) fn marks<C: Commands>(
    desk: &Desk,
    machine: &Machine,
    under: Under,
    high: f64,
) -> Vec<(AreaIcon, Element<C>)> {
    let on = (under, high);
    let network = machine.network.as_ref().map(|network| {
        let own = if network.connected() { Own::Network } else { Own::NetworkOff };
        let mark = state(on, network.words(), |ink| drawn(desk, own, ink), None);
        (AreaIcon::Network, mark)
    });
    let volume = machine.volume.map(|volume| {
        let own = if volume.muted { Own::VolumeMuted } else { Own::Volume };
        (AreaIcon::Volume, state(on, volume.words(), |ink| drawn(desk, own, ink), None))
    });
    let charge = machine.battery.map(|charge| {
        let percent = f64::from(charge.charge.percent) / 100.0;
        let percent = desk.settings().taskbar.battery_percent.then(|| format::percent(percent));
        let mark = state(on, charge.words(), move |ink| battery(charge, ink), percent);
        (AreaIcon::Battery, mark)
    });
    network.into_iter().chain(volume).chain(charge).collect()
}

/// The icons of what `machine` has that the person hid.
pub(super) fn hidden(desk: &Desk, machine: &Machine) -> Vec<AreaIcon> {
    let has = [
        (AreaIcon::Network, machine.network.is_some()),
        (AreaIcon::Volume, machine.volume.is_some()),
        (AreaIcon::Battery, machine.battery.is_some()),
    ];
    let bar = &desk.settings().taskbar;
    has.into_iter().filter(|&(icon, has)| has && bar.hides(icon)).map(|(icon, _)| icon).collect()
}

/// The head of an arrow that points away from the edge `at`, in `ink`.
fn chevron<C: Commands>(at: Edge, ink: Ink) -> Element<C> {
    canvas(move |painter, cx| {
        let unit = cx.size().width / MARK;
        // As it points up, from a bar at the bottom, and turned for another.
        let points = [(4.0, 10.0), (8.0, 6.0), (12.0, 10.0)].map(|(x, y)| match at {
            Edge::Bottom => Point::new(x * unit, y * unit),
            Edge::Top => Point::new(x * unit, (MARK - y) * unit),
            Edge::Left => Point::new((MARK - y) * unit, x * unit),
            Edge::Right => Point::new(y * unit, x * unit),
        });
        let mut path = Path::new();
        path.move_to(points[0]);
        path.line_to(points[1]);
        path.line_to(points[2]);
        painter.stroke(&path, ink.color(), &StrokeStyle::new(1.6 * unit));
    })
    .into_element()
}

impl Taskbar {
    /// How high the place of what is on the area is, whose words have
    /// `lines` lines.
    fn high(&self, lines: f64) -> f64 {
        let words = lines * LINE / point();
        PLACE.height.max(words).min(f64::from(self.measures().thick()) - AROUND)
    }

    /// The arrow that the hidden icons stand behind.
    fn arrow(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let open = desk.tray().is_some_and(|open| open.screen == self.screen);
        let (edge, side) = (self.measures().edge, fixed(MARK));
        let head = toned(self.under(), |ink| chevron(edge, ink).width(side).height(side));
        let arrow = plate(Face::Tray, t!("hidden-icons"), TaskbarCommand::Hidden)
            .opens(open)
            .at_once()
            .in_points(point())
            .holds([head])
            .width(fixed(PLACE.width))
            .height(fixed(self.high(1.0)))
            .tooltip(t!("hidden-icons"))
            .id(Part::Hidden);
        spot(arrow, &self.arrow).key("arrow")
    }

    /// The area at the taskbar's end.
    pub(super) fn area(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let main = desk.main_screen() == Some(self.screen);
        let machine = if main { desk.machine().clone() } else { Machine::default() };
        let arrow = (!hidden(&desk, &machine).is_empty()).then(|| self.arrow());
        let shown = marks(&desk, &machine, self.under(), self.high(1.0));
        let shown = shown.into_iter().filter(|(icon, _)| !desk.settings().taskbar.hides(*icon));
        let shown = shown.map(|(icon, mark)| mark.key(icon.word()));
        let marks: Vec<_> = arrow.into_iter().chain(shown).collect();
        let measures = self.measures();
        let clock = self.clock().key("clock");
        let (among, foot) = (2.0 * point(), space(FOOT).key("foot"));
        let area = if measures.is_wide() {
            let marks = dukui::row(marks).spacing(among).align(Align::Center).key("marks");
            col![marks, clock, foot].spacing(0.0)
        } else if measures.is_side() {
            dukui::col(marks.into_iter().chain([clock, foot])).spacing(0.0)
        } else {
            dukui::row(marks.into_iter().chain([clock, gap(2.0).key("end")])).spacing(among)
        };
        area.align(Align::Center).id(Part::Area)
    }

    /// The time, and the date over or beside it as there is room.
    fn clock(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let bar = &desk.settings().taskbar;
        let (now, day, under) = (time(self.now.time(), bar.seconds), self.now.date(), self.under());
        let lies = self.measures().clock(bar.date);
        // One shade under all the words: a shade reaches past what it lies
        // behind, and one for each line would lie over the line before it.
        let lines = toned(under, |ink| {
            let date = |date: Text, size| bar.date.then(|| line(ink, &date, size));
            let short = || date(format::date(day, DateStyle::Digits), WORDS);
            let lines = match lies {
                Clock::Lines => col![line(ink, &now, WORDS), short()].spacing(0.0),
                Clock::Row => row![line(ink, &now, WORDS), short()].spacing(BESIDE),
                Clock::Time => row![line(ink, &now, WORDS)],
                Clock::Short => {
                    // "PM" has a line of its own.
                    let words = format::in_words(&now);
                    let words =
                        words.split_whitespace().map(|word| line(ink, &Text::data(word), WORDS));
                    let day = date(format::month_day(day), SMALL);
                    let lines = words.chain(day).enumerate().map(|(at, line)| line.key(at));
                    dukui::col(lines).spacing(0.0)
                }
            };
            lines.align(Align::Center)
        });
        let full = format::date(day, DateStyle::Full);
        let clock =
            mark(Face::Tray, t!("clock", time = now, date = full.clone())).in_points(point());
        let clock = match lies {
            // A column has the room for all of them.
            Clock::Short => clock.holds([lines]),
            Clock::Lines | Clock::Row | Clock::Time => {
                let high = self.high(if lies == Clock::Lines { 2.0 } else { 1.0 });
                clock.holds([row![gap(EDGE), lines, gap(EDGE)].spacing(0.0)]).height(fixed(high))
            }
        };
        clock.tooltip(t!("clock-tip", date = full, week = week(day))).context_menu(lines::menu(
            &desk,
            menus::clock(desk.settings(), desk.rules(), self.measures().has_date()),
            TaskbarCommand::Act,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_is_that_of_its_thursday() {
        for ((year, month, day), number) in [
            ((2026, 12, 23), 52),
            ((2026, 12, 31), 53),
            ((2027, 1, 3), 53),
            ((2027, 1, 4), 1),
            ((2024, 12, 30), 1),
            ((2023, 1, 1), 52),
        ] {
            let day = Date::new(year, month, day).unwrap();
            assert_eq!(week(day), number, "{day:?}");
        }
    }
}
