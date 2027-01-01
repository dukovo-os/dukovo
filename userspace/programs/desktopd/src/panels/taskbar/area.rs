// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notification area: on the main screen the signs of the apps that see
//! the screen and of the AI clients that act, the volumes there are, the network, the sound, the battery and
//! the notifications, and the clock on every one. In a column the signs lie
//! under each other, and the clock in short lines. The network, the sound
//! and the battery can be hidden, and show again behind a chevron.

use audio::state::Output;
use dukui::CanvasCx;
use dukui::image::Image;
use dukui::menu::{Entry, Menu};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::time::Weekday;
use file_work::drives::Drive;
use settings_file::desktop::{AreaIcon, Edge};
use supplies::mode::{Mode, Now};

use super::super::center::week;
use super::apps::badge;
use super::{Part, Taskbar, TaskbarCommand, fixed, gap, menu_of, point, space};
use crate::desk::Desk;
use crate::look::{Face, Under, plate, toned, wheel, words};
use crate::machine::{Battery, Machine, Network, Volume};
use crate::menus;
use crate::pictures::Own;
use crate::quick::{List, QuickCommand};
use crate::taskbar::ink::Ink;
use crate::taskbar::measure::Clock;

/// The place of a sign, and the drawing in it.
const PLACE: Size = Size::new(24.0, 30.0);
const MARK: f64 = 16.0;

/// The least of the bar that shows over a sign's place and under it,
/// together.
const AROUND: f64 = 4.0;

/// The room between the time and the date beside it, at the sides of the
/// clock, and beside a sign that has words.
const BESIDE: f64 = 6.0;
const EDGE: f64 = 8.0;
const INSET: f64 = 4.0;

/// How large the area's words are, and the date in a narrow column.
pub(super) const WORDS: f32 = 12.0;
const SMALL: f32 = 10.0;

/// How much of a plate's height a line of them takes, whose letters are
/// not as high as the line.
const LINE: f64 = 15.0;

/// The room under the clock of a column.
const FOOT: f64 = 6.0;

/// How long the name of who began to act shows beside the sign.
pub(super) const NAMED_FOR: Duration = Duration::from_secs(10);

/// The most characters of an AI client's name shown.
const NAME_MOST: usize = 32;

/// The most volumes that the menu of their sign has lines for. The list
/// that the sign opens has them all.
const VOLUMES_MOST: usize = 8;

/// The time of day as the clock shows it.
pub(super) fn time(time: Time, seconds: bool) -> Text {
    if seconds { format::time_with_seconds(time) } else { format::time(time) }
}

/// The mark `own` of the area in `ink`.
fn drawn(desk: &Desk, own: Own, ink: Ink) -> Element<TaskbarCommand> {
    let picture: Option<Image> = desk.mark(own, ink).cloned();
    match picture {
        Some(picture) => image::decorative(picture).into_element(),
        None => spacer(),
    }
}

/// `text` on a line of the bar in `ink`.
pub(super) fn line(ink: Ink, text: &Text, size: f32) -> Element<TaskbarCommand> {
    let style = TextStyle::caption().size(size);
    words(text.clone()).style(style).in_ink(ink).centered().into_element()
}

/// The number of the ISO week that `day` is in.
fn iso_week(day: Date) -> i64 {
    week(day.start_of_week(Weekday::Monday))
}

/// A battery filled as far as `battery` is charged, with a bolt while it
/// takes charge, drawn in `ink`.
fn battery(battery: Battery, ink: Ink) -> Element<TaskbarCommand> {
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

/// The sign of the AI clients in `ink`: a star of four points.
fn star(ink: Ink) -> Element<TaskbarCommand> {
    let color = match ink {
        Ink::Light => Color::rgb8(255, 214, 110),
        Ink::Dark => Color::rgb8(130, 76, 0),
    };
    canvas(move |painter, cx| {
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
        painter.fill(&path, color);
    })
    .into_element()
}

/// The sign of the apps that see the screen in `ink`: a screen with a dot in
/// it, as of a camera that runs.
fn seen(ink: Ink) -> Element<TaskbarCommand> {
    let dot = match ink {
        Ink::Light => Color::rgb8(255, 120, 90),
        Ink::Dark => Color::rgb8(176, 32, 16),
    };
    canvas(move |painter, cx| {
        let unit = cx.size().width / MARK;
        let screen =
            Rect::new(Point::new(1.5 * unit, 2.5 * unit), Size::new(13.0 * unit, 9.0 * unit));
        painter.stroke(&RoundedRect::new(screen, 1.5 * unit), ink.color(), &StrokeStyle::new(unit));
        let foot = Rect::new(Point::new(5.0 * unit, 13.0 * unit), Size::new(6.0 * unit, unit));
        painter.fill(&foot, ink.color());
        painter.fill(&Circle::new(Point::new(8.0 * unit, 7.0 * unit), 2.5 * unit), dot);
    })
    .into_element()
}

/// The chevron of the hidden signs, which points away from the edge
/// `at`, in `ink`.
fn chevron(at: Edge, ink: Ink) -> Element<TaskbarCommand> {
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

/// What a sign is drawn over, and how high its place is.
type On = (Under, f64);

/// The drawing `drawn` of a sign on `on`, in the ink that is read there,
/// with the words `beside` it.
fn marked(
    (under, _): On,
    drawn: impl Fn(Ink) -> Element<TaskbarCommand>,
    beside: Option<&Text>,
) -> Element<TaskbarCommand> {
    let side = fixed(MARK);
    // One shade under both, so that none lies over the mark.
    let both = toned(under, |ink| {
        let mark = drawn(ink).width(side).height(side);
        match beside {
            Some(beside) => {
                row![mark, gap(INSET), line(ink, beside, WORDS)].spacing(0.0).align(Align::Center)
            }
            None => mark,
        }
    });
    match beside {
        Some(_) => row![gap(INSET), both, gap(INSET)].spacing(0.0).align(Align::Center),
        None => both,
    }
}

/// The sign of how something is on `on`, drawn as `drawn` with the words
/// `beside` it, whose tip is `said`: a press opens the center, a middle
/// press does `middle`.
fn sign(
    on: On,
    said: Text,
    drawn: impl Fn(Ink) -> Element<TaskbarCommand>,
    beside: Option<&Text>,
    middle: Option<TaskbarCommand>,
) -> Element<TaskbarCommand> {
    let mut plate = plate(Face::Tray, said.clone(), TaskbarCommand::Center).in_points(point());
    if let Some(middle) = middle {
        plate = plate.another(middle);
    }
    let sign = plate.holds([marked(on, drawn, beside)]).height(fixed(on.1)).tooltip(said);
    if beside.is_some() { sign } else { sign.width(fixed(PLACE.width)) }
}

fn quick(command: QuickCommand) -> TaskbarCommand {
    TaskbarCommand::Quick(command)
}

/// What the menus of the signs that can be hidden end with: the way to
/// choose them, where there is Settings.
fn choose_icons(desk: &Desk) -> Vec<Entry<TaskbarCommand>> {
    menus::choose_icons(desk.rules()).map(TaskbarCommand::Act).map(item).into_iter().collect()
}

/// The menu of `rows`, and of `last` in a group of its own.
fn ended(
    mut rows: Vec<Entry<TaskbarCommand>>,
    last: Vec<Entry<TaskbarCommand>>,
) -> Menu<TaskbarCommand> {
    if !last.is_empty() {
        rows.push(separator());
    }
    rows.extend(last);
    context_menu![rows]
}

/// The menu of the network's sign.
fn network_menu(network: &Network, desk: &Desk) -> Menu<TaskbarCommand> {
    let mut rows = vec![item(TaskbarCommand::Nothing(network.words()))];
    rows.extend(network.address.map(|address| item(TaskbarCommand::CopyAddress(address))));
    rows.push(item(TaskbarCommand::OpenAt(List::Network)));
    ended(rows, choose_icons(desk))
}

/// The menu of the sound's sign.
fn sound_menu(outputs: &[Output], muted: bool, desk: &Desk) -> Menu<TaskbarCommand> {
    let mut rows = vec![check_item(muted, |_| quick(QuickCommand::Mute))];
    if !outputs.is_empty() {
        rows.extend([separator(), heading(t!("play-on"))]);
    }
    rows.extend(outputs.iter().map(|output| {
        let (name, label) = (output.name.clone(), output.label.clone());
        radio_item(output.plays, TaskbarCommand::Output(name, label))
    }));
    ended(rows, choose_icons(desk))
}

/// The menu of the battery's sign, with the modes if the person may change
/// that of `power`.
fn battery_menu(power: Option<&Now>, desk: &Desk) -> Menu<TaskbarCommand> {
    let mut rows = Vec::new();
    if let Some(now) = power.filter(|now| now.may_change) {
        rows.push(heading(t!("power-mode")));
        rows.extend(
            Mode::ALL
                .map(|mode| radio_item(now.mode() == Some(mode), quick(QuickCommand::Mode(mode)))),
        );
        rows.push(separator());
    }
    rows.push(item(TaskbarCommand::OpenAt(List::Power)));
    ended(rows, choose_icons(desk))
}

/// The menu of the volumes' sign: each with what its row in the list has.
fn volumes_menu(volumes: &[Drive]) -> Menu<TaskbarCommand> {
    let rows = volumes.iter().take(VOLUMES_MOST).enumerate().flat_map(|(at, volume)| {
        let name = volume.called().to_owned();
        [
            (at > 0).then(separator),
            Some(item(TaskbarCommand::OpenVolume(name.clone()))),
            Some(item(TaskbarCommand::Eject(name))),
        ]
    });
    let rows: Vec<_> = rows.flatten().collect();
    context_menu![rows]
}

impl Taskbar {
    /// How high the place of what is on the area is, whose words have
    /// `lines` lines.
    fn high(&self, lines: f64) -> f64 {
        let words = lines * LINE / point();
        PLACE.height.max(words).min(f64::from(self.measures().thick()) - AROUND)
    }

    /// The area at the taskbar's end.
    pub(super) fn area(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let main = desk.main_screen() == Some(self.screen);
        let signs = if main { self.signs(&desk) } else { Vec::new() };
        let measures = self.measures();
        let clock = self.clock().key("clock");
        let (among, foot) = (2.0 * point(), space(FOOT).key("foot"));
        let area = if measures.is_wide() {
            let signs = dukui::row(signs).spacing(among).align(Align::Center).key("signs");
            col![signs, clock, foot].spacing(0.0)
        } else if measures.is_side() {
            dukui::col(signs.into_iter().chain([clock, foot])).spacing(0.0)
        } else {
            dukui::row(signs.into_iter().chain([clock, gap(2.0).key("end")])).spacing(among)
        };
        area.align(Align::Center).id(Part::Area)
    }

    /// The signs of what there is, each with its key.
    fn signs(&self, desk: &Desk) -> Vec<Element<TaskbarCommand>> {
        let quick = self.quick.get();
        let bar = &desk.settings().taskbar;
        let on = (self.under(), self.high(1.0));
        let Machine { battery: charge, network, volume } = desk.machine().clone();
        let network = network.map(|network| {
            let own = if network.connected() { Own::Network } else { Own::NetworkOff };
            let menu = network_menu(&network, desk);
            sign(on, network.words(), |ink| drawn(desk, own, ink), None, None).context_menu(menu)
        });
        // audiod's word, and without it what audio.toml(5) keeps.
        let sound = quick
            .sound()
            .or_else(|| volume.map(|volume| (volume.percent, volume.muted)))
            .filter(|_| !quick.no_sound());
        let sound = sound.map(|(percent, muted)| {
            let own = if muted { Own::VolumeMuted } else { Own::Volume };
            let words = Volume { percent, muted }.words();
            let mute = Some(self::quick(QuickCommand::Mute));
            let sound = sign(on, words, |ink| drawn(desk, own, ink), None, mute);
            let step = |by| self::quick(QuickCommand::Step(by));
            wheel(sound.context_menu(sound_menu(quick.outputs(), muted, desk)), step(2), step(-2))
        });
        let charge = charge.map(|charge| {
            let percent = f64::from(charge.charge.percent) / 100.0;
            let percent = bar.battery_percent.then(|| format::percent(percent));
            sign(on, charge.words(), |ink| battery(charge, ink), percent.as_ref(), None)
                .context_menu(battery_menu(quick.power(), desk))
        });
        let all =
            [(AreaIcon::Network, network), (AreaIcon::Volume, sound), (AreaIcon::Battery, charge)];
        let all = all.into_iter().filter_map(|(icon, sign)| Some((icon, sign?)));
        let all: Vec<_> = all.collect();
        // Those the person hid show while the chevron before them is open.
        let hidden = all.iter().any(|(icon, _)| bar.hides(*icon));
        let shown = all.into_iter().filter(|(icon, _)| self.hidden_show || !bar.hides(*icon));
        let shown = shown.map(|(icon, sign)| sign.key(icon.word()));
        let more = hidden.then(|| self.more_signs(desk, on));
        let volumes = (!quick.volumes().is_empty()).then(|| {
            let said = t!("usb");
            plate(Face::Tray, said.clone(), TaskbarCommand::Volumes)
                .in_points(point())
                .opens(quick.lists_on(self.screen))
                .holds([marked(on, |ink| drawn(desk, Own::Stick, ink), None)])
                .width(fixed(PLACE.width))
                .height(fixed(on.1))
                .tooltip(said)
                .context_menu(volumes_menu(quick.volumes()))
                .key("volumes")
        });
        let before = [more, self.seen_by(on), self.ai(on), volumes].into_iter().flatten();
        before.chain(shown).chain([self.bell(desk, on).key("bell")]).collect()
    }

    /// The chevron that shows the signs the person hid, and hides them.
    fn more_signs(&self, desk: &Desk, on: On) -> Element<TaskbarCommand> {
        let edge = self.measures().edge;
        plate(Face::Tray, t!("hidden-signs"), TaskbarCommand::HiddenSigns)
            .in_points(point())
            .opens(self.hidden_show)
            .holds([marked(on, |ink| chevron(edge, ink), None)])
            .width(fixed(PLACE.width))
            .height(fixed(on.1))
            .tooltip(t!("hidden-signs"))
            .context_menu(context_menu![choose_icons(desk)])
            .key("hidden signs")
    }

    /// The mark of the apps that see the screen, with their number when there
    /// is more than one, which opens the list of them. Any of them may have
    /// the taskbar in what it is given, so it names none: the list does
    /// ([`super::super::captures`]).
    fn seen_by(&self, on: On) -> Option<Element<TaskbarCommand>> {
        let count = self.captures.len();
        let beside = (count > 1).then(|| Text::data(&count.to_string()));
        let said = t!("captures", count = count);
        let mark = plate(Face::Tray, said.clone(), TaskbarCommand::Captures)
            .in_points(point())
            .either()
            .holds([marked(on, seen, beside.as_ref())])
            .height(fixed(on.1))
            .tooltip(said);
        let mark = if beside.is_some() { mark } else { mark.width(fixed(PLACE.width)) };
        (count > 0).then(|| mark.key("captures"))
    }

    /// The mark of the AI clients that act: the sign, and for [`NAMED_FOR`]
    /// the newest name where the bar has the room, then the count when there
    /// is more than one.
    fn ai(&self, on: On) -> Option<Element<TaskbarCommand>> {
        let newest = self.acting.names.first()?;
        let name: String = newest.chars().filter(|c| !c.is_control()).take(NAME_MOST).collect();
        let count = self.acting.names.len() as u32 + self.acting.more;
        let said = t!("ai-acting", name = Text::data(&name), count = count);
        let beside = if self.acting.named && !self.measures().is_side() {
            Some(Text::data(&name))
        } else {
            (count > 1).then(|| Text::data(&count.to_string()))
        };
        let mark = plate(Face::Tray, said.clone(), TaskbarCommand::Clients)
            .in_points(point())
            .either()
            .holds([marked(on, star, beside.as_ref())])
            .height(fixed(on.1))
            .tooltip(said);
        let mark = if beside.is_some() { mark } else { mark.width(fixed(PLACE.width)) };
        Some(mark.key("ai"))
    }

    /// The bell, or a moon while do not disturb is on, with the number not
    /// seen as its badge.
    fn bell(&self, desk: &Desk, on: On) -> Element<TaskbarCommand> {
        let (unseen, quiet) = {
            let notes = self.notes.get();
            (notes.unseen(), notes.quiet())
        };
        let mut name = t!("bell", count = unseen);
        if quiet {
            name = t!("bell-quiet", bell = name);
        }
        let own = if quiet { Own::Moon } else { Own::Bell };
        let number = badge(u32::try_from(unseen).unwrap_or(u32::MAX));
        plate(Face::Counted, name.clone(), TaskbarCommand::Center)
            .in_points(point())
            .holds([marked(on, |ink| drawn(desk, own, ink), None), number])
            .width(fixed(PLACE.width))
            .height(fixed(on.1))
            .tooltip(name)
            .context_menu(menu_of(move |_, desk| menus::bell(quiet, desk.rules())))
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
        let name = t!("clock", time = now, date = full.clone());
        let clock = plate(Face::Tray, name, TaskbarCommand::Center)
            .in_points(point())
            .opens(self.notes.get().center().is_some());
        let clock = match lies {
            // A column has the room for all of them.
            Clock::Short => clock.holds([lines]),
            Clock::Lines | Clock::Row | Clock::Time => {
                let high = self.high(if lies == Clock::Lines { 2.0 } else { 1.0 });
                clock.holds([row![gap(EDGE), lines, gap(EDGE)].spacing(0.0)]).height(fixed(high))
            }
        };
        clock.tooltip(t!("clock-tip", date = full, week = iso_week(day))).context_menu(menu_of(
            |bar, desk| menus::clock(desk.settings(), desk.rules(), bar.measures().has_date()),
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
            assert_eq!(iso_week(day), number, "{day:?}");
        }
    }
}
