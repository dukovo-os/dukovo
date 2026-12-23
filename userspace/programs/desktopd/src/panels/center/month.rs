// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The month at the foot of the center: today's, or the one the person
//! turned to with the arrows or the wheel. Its weeks begin on the day the
//! person's do. A day is not something to press yet. A right press has the
//! way back to today, the date to copy and the numbers of the weeks.

use dukui::format::Width;
use dukui::prelude::*;
use dukui::style::Token;
use dukui::time::Weekday;

use super::notes::NoteCommand;
use crate::look::{Face, Ground, Way, arrow, aside, ground, name, on_accent, plate, wheel};
use crate::quick::{Quick, QuickCommand};

/// How wide the column of the weeks' numbers is.
const WEEK: f64 = 22.0;

/// How high a day is, and the room between two.
const DAY: f64 = 18.0;
const GAP: f64 = 1.0;

/// The number of the week that begins on `start`. A week that begins on
/// Monday is numbered as ISO 8601 has it, by the year of its Thursday; else
/// the week that has the first of January is the first.
pub(in crate::panels) fn week(start: Date) -> i64 {
    let monday = start.weekday() == Weekday::Monday;
    let of = start.plus_days(if monday { 3 } else { 6 });
    let first = Date::new(of.year(), 1, 1).expect("every year has a first day");
    let days = if monday {
        first.days_until(of)
    } else {
        first.start_of_week(start.weekday()).days_until(start)
    };
    days / 7 + 1
}

/// The column before a week's days.
fn column(words: Element<NoteCommand>) -> Element<NoteCommand> {
    words.width(Length::Fixed(WEEK))
}

/// The names of the days, over their columns.
fn names(start: Date, numbers: bool) -> Element<NoteCommand> {
    let names = (0..7).map(|day| {
        let day: Weekday = start.plus_days(day).weekday();
        aside(format::weekday(day, Width::Short)).centered().into_element().width(Length::Fill)
    });
    let before = numbers.then(|| column(spacer().into_element()));
    let cells: Vec<_> = before.into_iter().chain(names).collect();
    dukui::row(cells).spacing(GAP).width(Length::Fill)
}

/// The day `day` as the month of `shown` has it.
fn day_of(day: Date, shown: Date, today: Date) -> Element<NoteCommand> {
    let number = format::number(f64::from(day.day()));
    let small = TextStyle::body().size(12.0);
    let inside = if day == today {
        on_accent(number).centered()
    } else if day.month() == shown.month() {
        name(number).style(small).centered()
    } else {
        aside(number).centered()
    };
    let inside = inside.into_element().width(Length::Fill).height(Length::Fixed(DAY));
    if day == today { ground(Ground::Today, inside).width(Length::Fill) } else { inside }
}

/// A button that turns to the month `by` months on.
fn turn(by: i32) -> Element<NoteCommand> {
    let (way, says) =
        if by < 0 { (Way::Up, t!("month-before")) } else { (Way::Down, t!("month-after")) };
    plate(Face::Item, says.clone(), NoteCommand::Month(by))
        .holds([arrow(way, Token::Muted)])
        .width(Length::Fixed(20.0))
        .height(Length::Fixed(20.0))
        .tooltip(says)
}

/// The month `ahead` of the one of `today`.
pub(super) fn month(quick: &Quick, today: Date, ahead: i32) -> Element<NoteCommand> {
    let numbers = quick.week_numbers();
    let shown = if ahead == 0 { today } else { today.first_of_month().plus_months(ahead) };
    let first = shown.first_of_month();
    let start = first.start_of_week(system::time_settings().first_day());
    let days = start.days_until(first) + i64::from(shown.days_in_month());
    let title = if ahead == 0 {
        name(format::date(today, DateStyle::Full)).into_element().width(Length::Fill)
    } else {
        // The way back to today.
        let title = format::month_year(shown);
        plate(Face::Item, t!("go-to-today", month = title.clone()), NoteCommand::Month(0))
            .holds([name(title).into_element().width(Length::Fill)])
            .width(Length::Fill)
    };
    let head = row![title.height(Length::Fixed(20.0)), turn(-1), turn(1)]
        .spacing(2.0)
        .align(Align::Center)
        .width(Length::Fill);
    let weeks = (0..(days + 6) / 7).map(|week| {
        let days = (0..7).map(|day| day_of(start.plus_days(week * 7 + day), shown, today));
        let number = numbers.then(|| {
            let number = self::week(start.plus_days(week * 7));
            let said = t!("week-of-year", week = number);
            let shown = aside(format::number(number as f64)).centered().into_element();
            column(shown.accessible_name(said))
        });
        let cells: Vec<_> = number.into_iter().chain(days).collect();
        dukui::row(cells).spacing(GAP).width(Length::Fill)
    });
    let grid = dukui::col(weeks.collect::<Vec<_>>()).spacing(GAP).width(Length::Fill);
    let inside =
        col![head, names(start, numbers), grid].spacing(4.0).padding(8.0).width(Length::Fill);
    let sheet = ground(Ground::Sheet, inside).width(Length::Fill);
    let menu = context_menu![
        item(NoteCommand::Month(0)),
        item(NoteCommand::Quick(QuickCommand::CopyDate(today))),
        check_item(numbers, |on| NoteCommand::Quick(QuickCommand::WeekNumbers(on))),
    ];
    wheel(sheet, NoteCommand::Month(-1), NoteCommand::Month(1))
        .width(Length::Fill)
        .context_menu(menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_is_numbered_by_the_day_it_begins_on() {
        let week_of = |year, month, day| week(Date::new(year, month, day).unwrap());
        // Mondays.
        assert_eq!(week_of(2026, 12, 21), 52);
        assert_eq!(week_of(2026, 12, 28), 53);
        assert_eq!(week_of(2027, 1, 4), 1);
        assert_eq!(week_of(2024, 12, 30), 1);
        // Sundays.
        assert_eq!(week_of(2026, 12, 20), 52);
        assert_eq!(week_of(2026, 12, 27), 1);
        assert_eq!(week_of(2027, 1, 3), 2);
    }
}
