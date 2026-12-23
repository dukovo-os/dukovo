// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notification area: the network, the volume and the battery as marks
//! with a tip, on the main screen, and the clock on every one.

use dukui::CanvasCx;
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};

use super::super::{BAR, own_picture};
use super::{Part, Taskbar, TaskbarCommand, fixed, gap, point};
use crate::look::{Face, mark, words};
use crate::machine::{Battery, Machine};
use crate::pictures::Own;

/// The place of a mark, and the mark in it.
const PLACE: Size = Size::new(24.0, 30.0);
const MARK: f64 = 16.0;

/// The room between the time and the date beside it.
const BESIDE: f64 = 6.0;

/// How large the clock's words are, how high a line of them is, and how
/// high the clock can be.
const CLOCK: f64 = 12.0;
const LINE: f64 = 16.0;
const HIGH: f64 = BAR - 4.0;

/// A mark of the area, drawn as `drawing`, whose tip is `said`.
fn state(said: Text, drawing: Element<TaskbarCommand>) -> Element<TaskbarCommand> {
    mark(Face::Tray, said.clone())
        .in_points(point())
        .holds([drawing.width(fixed(MARK)).height(fixed(MARK))])
        .width(fixed(PLACE.width))
        .height(fixed(PLACE.height))
        .tooltip(said)
}

/// The number of the ISO week that `day` is in: the week of its Thursday,
/// counted from the first Thursday of the year.
fn week(day: Date) -> i64 {
    let thursday = day.plus_days(3 - i64::from(day.weekday().days_from_monday()));
    let first = Date::new(thursday.year(), 1, 1).expect("every year has a first day");
    first.days_until(thursday) / 7 + 1
}

/// A battery filled as far as `battery` is charged, with a bolt while it
/// takes charge.
fn battery(battery: Battery) -> Element<TaskbarCommand> {
    canvas(move |painter, cx| draw_battery(painter, cx, battery)).into_element()
}

fn draw_battery(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, battery: Battery) {
    let (percent, charging) = (battery.charge.percent, battery.charging());
    let white = Color::rgb8(255, 255, 255);
    let green = Color::rgb8(108, 210, 96);
    let unit = cx.size().width / MARK;
    let part = |x: f64, y: f64, width: f64, height: f64| {
        Rect::new(Point::new(x * unit, y * unit), Size::new(width * unit, height * unit))
    };
    painter.stroke(
        &RoundedRect::new(part(1.5, 4.5, 11.0, 7.0), 1.5 * unit),
        white,
        &StrokeStyle::new(unit),
    );
    painter.fill(&part(13.5, 6.5, 1.0, 3.0), white);
    let fill =
        if percent <= supplies::LOW && !charging { Color::rgb8(255, 120, 90) } else { green };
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

impl Taskbar {
    /// The area at the taskbar's end.
    pub(super) fn area(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let main = desk.main_screen() == Some(self.screen);
        let Machine { battery: charge, network, volume } =
            if main { desk.machine().clone() } else { Machine::default() };
        let network = network.map(|network| {
            let own = if network.connected() { Own::Network } else { Own::NetworkOff };
            state(network.words(), own_picture(&desk, own))
        });
        let volume = volume.map(|volume| {
            let own = if volume.muted { Own::VolumeMuted } else { Own::Volume };
            state(volume.words(), own_picture(&desk, own))
        });
        let charge = charge.map(|charge| state(charge.words(), battery(charge)));
        row![network, volume, charge, self.clock(), gap(2.0)]
            .spacing(2.0 * point())
            .align(Align::Center)
            .id(Part::Area)
    }

    /// The time over the date, or beside it where the person's text size
    /// leaves no room for two lines.
    fn clock(&self) -> Element<TaskbarCommand> {
        let (time, day) = (self.now.time(), self.now.date());
        let high = HIGH * point();
        // Words too high for the taskbar are as high as it.
        let size = CLOCK * (high / LINE).min(1.0);
        let line =
            |text: Text| words(text).style(TextStyle::caption().size(size as f32)).centered();
        let (clock, date) = (line(format::time(time)), line(format::date(day, DateStyle::Digits)));
        let lines = if 2.0 * LINE <= high {
            col![clock, date].spacing(0.0)
        } else {
            row![clock, date].spacing(BESIDE)
        };
        let lines = lines.align(Align::Center);
        let full = format::date(day, DateStyle::Full);
        mark(Face::Tray, t!("clock", time = format::time(time), date = full.clone()))
            .in_points(point())
            .holds([row![gap(8.0), lines, gap(8.0)].spacing(0.0)])
            .height(fixed(PLACE.height))
            .tooltip(t!("clock-tip", date = full, week = week(day)))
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
