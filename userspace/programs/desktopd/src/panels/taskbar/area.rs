// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notification area: on the main screen the signs of the volumes there
//! are, the network, the sound, the battery and the AI clients that act, and
//! the clock on every one.

use dukui::CanvasCx;
use dukui::menu::Entry;
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::time::Weekday;
use supplies::mode::Mode;

use super::super::center::week;
use super::super::{BAR, lines, own_picture};
use super::{Part, Taskbar, TaskbarCommand, fixed, gap, point};
use crate::desk::Desk;
use crate::look::{Face, plate, wheel, words};
use crate::machine::{Battery, Machine, Volume};
use crate::menus;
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

/// How long the name of who began to act shows beside the sign.
pub(super) const NAMED_FOR: Duration = Duration::from_secs(10);

/// The most characters of an AI client's name shown.
const NAME_MOST: usize = 32;

/// What a sign's menu asks.
#[derive(Clone, Debug, PartialEq)]
pub(in super::super) enum SignAct {
    /// Mute, or unmute.
    Mute,
    /// The sound on the output of this name, which is called the second.
    Output(String, String),
    /// This power mode.
    Mode(Mode),
    /// Open the center, at what has the settings.
    Settings,
}

/// The sign of how something is, drawn as `drawing`, whose tip is `said`: a
/// press opens what `press` opens, a middle press does `middle`.
fn sign(
    said: Text,
    drawing: Element<TaskbarCommand>,
    press: TaskbarCommand,
    middle: Option<TaskbarCommand>,
) -> Element<TaskbarCommand> {
    let mut plate = plate(Face::Tray, said.clone(), press).in_points(point());
    if let Some(middle) = middle {
        plate = plate.another(middle);
    }
    plate
        .holds([drawing.width(fixed(MARK)).height(fixed(MARK))])
        .width(fixed(PLACE.width))
        .height(fixed(PLACE.height))
        .tooltip(said)
}

/// A sign of the system's set.
fn icon_of(name: &'static str) -> Element<TaskbarCommand> {
    dukui::icon::decorative(name).into_element()
}

/// The sign of the AI clients: a star of four points.
fn star() -> Element<TaskbarCommand> {
    canvas(|painter, cx| {
        let unit = cx.size().width / MARK;
        let at = |x: f64, y: f64| Point::new(x * unit, y * unit);
        let mut path = Path::new();
        path.move_to(at(8.0, 1.0));
        for (x, y) in
            [(9.8, 6.2), (15.0, 8.0), (9.8, 9.8), (8.0, 15.0), (6.2, 9.8), (1.0, 8.0), (6.2, 6.2)]
        {
            path.line_to(at(x, y));
        }
        path.close();
        painter.fill(&path, Color::rgb8(255, 214, 110));
    })
    .into_element()
}

fn item_of(act: SignAct, chosen: Option<bool>) -> Entry<TaskbarCommand> {
    let command = TaskbarCommand::Sign(act);
    match chosen {
        Some(chosen) => check_item(chosen, move |_| command.clone()),
        None => item(command),
    }
}

/// The number of the ISO week that `day` is in.
fn iso_week(day: Date) -> i64 {
    week(day.start_of_week(Weekday::Monday))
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
        let quick = self.quick.get();
        let main = desk.main_screen() == Some(self.screen);
        let Machine { battery: charge, network, volume } =
            if main { desk.machine().clone() } else { Machine::default() };
        let volumes = (main && !quick.volumes().is_empty()).then(|| {
            let drawing = icon_of("drive-removable-media-usb");
            let open = self.listed.is_some_and(system::window_is_open);
            let said = t!("usb");
            plate(Face::Tray, said.clone(), TaskbarCommand::Volumes)
                .in_points(point())
                .opens(open)
                .holds([drawing.width(fixed(MARK)).height(fixed(MARK))])
                .width(fixed(PLACE.width))
                .height(fixed(PLACE.height))
                .tooltip(said)
                .key("volumes")
        });
        let network = network.map(|network| {
            let own = if network.connected() { Own::Network } else { Own::NetworkOff };
            let words = network.words();
            let drawing = own_picture(&desk, own);
            let menu = context_menu![
                item(TaskbarCommand::Nothing(words.clone())),
                item_of(SignAct::Settings, None),
            ];
            sign(words, drawing, TaskbarCommand::Center, None).context_menu(menu).key("network")
        });
        // audiod's word, and without it what audio.toml(5) keeps.
        let sound = quick.sound().filter(|_| main);
        let sound = sound
            .or_else(|| volume.map(|volume| (volume.percent, volume.muted)))
            .filter(|_| !quick.no_sound());
        let sound = sound.map(|(percent, muted)| {
            let own = if muted { Own::VolumeMuted } else { Own::Volume };
            let words = Volume { percent, muted }.words();
            let drawing = own_picture(&desk, own);
            let mute = TaskbarCommand::Sign(SignAct::Mute);
            let outputs = quick.outputs().iter().map(|output| {
                let act = SignAct::Output(output.name.clone(), output.label.clone());
                item_of(act, Some(output.plays))
            });
            let rows: Vec<_> = outputs
                .chain([separator(), item_of(SignAct::Mute, Some(muted))])
                .chain([item_of(SignAct::Settings, None)])
                .collect();
            let drawn = sign(words, drawing, TaskbarCommand::Center, Some(mute))
                .context_menu(context_menu![rows]);
            let step = |by| TaskbarCommand::Step(by);
            wheel(drawn, step(2), step(-2)).key("sound")
        });
        let charge = charge.map(|charge| {
            let may = quick.power().filter(|now| now.may_change);
            let modes = may.into_iter().flat_map(|now| {
                Mode::ALL.map(|mode| item_of(SignAct::Mode(mode), Some(now.mode() == Some(mode))))
            });
            let rows: Vec<_> = modes.chain([item_of(SignAct::Settings, None)]).collect();
            sign(charge.words(), battery(charge), TaskbarCommand::Center, None)
                .context_menu(context_menu![rows])
                .key("battery")
        });
        let ai = self.ai().filter(|_| main);
        let bell = main.then(|| self.bell(&desk));
        row![ai, volumes, network, sound, charge, bell, self.clock(), gap(2.0)]
            .spacing(2.0 * point())
            .align(Align::Center)
            .id(Part::Area)
    }

    /// The mark of the AI clients that act: the sign, and for [`NAMED_FOR`]
    /// the newest name, then the count when there is more than one.
    fn ai(&self) -> Option<Element<TaskbarCommand>> {
        let newest = self.acting.names.first()?;
        let name: String = newest.chars().filter(|c| !c.is_control()).take(NAME_MOST).collect();
        let count = self.acting.names.len() as u32 + self.acting.more;
        let said = t!("ai-acting", name = Text::data(&name), count = count);
        let beside = if self.acting.named {
            Some(Text::data(&name))
        } else {
            (count > 1).then(|| Text::data(&count.to_string()))
        };
        let beside = beside.map(|beside| words(beside).style(TextStyle::caption()).centered());
        let side = fixed(MARK);
        let inside = row![gap(4.0), star().width(side).height(side), beside, gap(4.0)]
            .spacing(4.0 * point())
            .align(Align::Center);
        let mark = plate(Face::Tray, said.clone(), TaskbarCommand::Clients)
            .in_points(point())
            .holds([inside])
            .height(fixed(PLACE.height))
            .tooltip(said)
            .key("ai");
        Some(mark)
    }

    /// The bell, with the number not seen, or a moon while do not disturb
    /// is on.
    fn bell(&self, desk: &Desk) -> Element<TaskbarCommand> {
        let (unseen, quiet) = {
            let notes = self.notes.get();
            (notes.unseen(), notes.quiet())
        };
        let mut name = t!("bell", count = unseen);
        if quiet {
            name = t!("bell-quiet", bell = name);
        }
        let side = fixed(MARK);
        let own = if quiet { Own::Moon } else { Own::Bell };
        let picture = own_picture(desk, own).width(side).height(side);
        let number = (unseen > 0).then(|| {
            let shown = if unseen > 99 { "99+".to_owned() } else { unseen.to_string() };
            let style = TextStyle::caption().size((10.0 * point()) as f32);
            words(Text::data(&shown)).style(style).into_element()
        });
        let wide = PLACE.width + if unseen > 0 { 14.0 } else { 0.0 };
        let mark = row![picture, number].spacing(point()).align(Align::Center);
        plate(Face::Tray, name.clone(), TaskbarCommand::Center)
            .in_points(point())
            .holds([mark])
            .width(fixed(wide))
            .height(fixed(PLACE.height))
            .tooltip(name)
            .context_menu(lines::menu(desk, menus::bell(), TaskbarCommand::Act))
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
        let name = t!("clock", time = format::time(time), date = full.clone());
        plate(Face::Tray, name, TaskbarCommand::Center)
            .in_points(point())
            .opens(self.notes.get().center().is_some())
            .holds([row![gap(8.0), lines, gap(8.0)].spacing(0.0)])
            .height(fixed(PLACE.height))
            .tooltip(t!("clock-tip", date = full, week = iso_week(day)))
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
            assert_eq!(iso_week(day), number, "{day:?}");
        }
    }
}
