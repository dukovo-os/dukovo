// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The date and time fields in a window, as a person and the screen reader
//! meet them: the parts, what each key sends, the calendar, the clipboard,
//! the reader's nodes and a field that cannot run.

use std::cell::RefCell;
use std::ops::RangeInclusive;

use super::parts::{
    Names, Part, Reach, Typed, Value, read_date, read_range, read_time, without_isolates, write,
};
use super::range::{Popup, panel};
use super::{RangeShortcut, date_field, date_range_field, time_field};
use crate::access::{Action, Role};
use crate::clipboard::ClipboardData;
use crate::controls::golden::sheets;
use crate::i18n::{Catalog, Translations};
use crate::layout::Size;
use crate::rng::Rng;
use crate::testing::{Announcement, TestApp};
use crate::time::Weekday;
use crate::time::settings::{
    begin_batch, forget_batches, set_hour_cycle_for_test, set_zone_for_test,
};
use crate::time::{Date, HourCycle, Time, TimeZone};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, SetsValue, Text, col,
};

thread_local! {
    static RAN: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Command> {
    RAN.with_borrow_mut(std::mem::take)
}

fn day(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).expect("a day")
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Day(Date),
    Time(Time),
    Span(RangeInclusive<Date>),
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::Day(_) => "trip.day",
            Command::Time(_) => "trip.time",
            Command::Span(_) => "trip.span",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Command::Day(_) => "Day",
            Command::Time(_) => "Time",
            Command::Span(_) => "Stay",
        }))
    }
}

impl SetsValue<Date> for Command {
    fn with_value(self, value: Date) -> Command {
        Command::Day(value)
    }
}

impl SetsValue<Time> for Command {
    fn with_value(self, value: Time) -> Command {
        Command::Time(value)
    }
}

impl SetsValue<RangeInclusive<Date>> for Command {
    fn with_value(self, value: RangeInclusive<Date>) -> Command {
        Command::Span(value)
    }
}

struct Trip {
    day: Date,
    time: Time,
    span: (Date, Date),
    reach: Option<RangeInclusive<Date>>,
    locked: bool,
}

impl Default for Trip {
    fn default() -> Trip {
        Trip {
            day: day(2026, 12, 23),
            time: Time::new(21, 41),
            span: (day(2026, 12, 14), day(2026, 12, 23)),
            reach: None,
            locked: false,
        }
    }
}

impl Component for Trip {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        let mut field = date_field(self.day, Command::Day);
        if let Some(reach) = &self.reach {
            field = field.range(reach.clone());
        }
        col![
            field,
            time_field(self.time, Command::Time),
            date_range_field(self.span.0..=self.span.1, Command::Span)
                .shortcuts([RangeShortcut::LastDays(7), RangeShortcut::ThisMonth]),
        ]
        .into_element()
    }

    fn command_state(&self, _command: &Command) -> CommandState {
        if self.locked {
            CommandState::unavailable(Text::verbatim("The trip is booked."))
        } else {
            CommandState::available()
        }
    }

    fn run(&mut self, command: Command, cx: &mut Cx<Trip>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Command::Day(day) => {
                let before = std::mem::replace(&mut self.day, day);
                cx.undo(Command::Day(before));
            }
            Command::Time(time) => self.time = time,
            Command::Span(span) => self.span = (*span.start(), *span.end()),
        }
    }
}

fn showing(trip: Trip) -> TestApp {
    ran();
    let mut app = TestApp::showing(trip);
    app.set_time_zone(TimeZone::UTC);
    app.set_now("2026-12-23T12:00:00Z".parse().expect("an instant"));
    app.set_hour_cycle(HourCycle::H12);
    app.settle();
    app
}

fn trip() -> TestApp {
    showing(Trip::default())
}

fn value(app: &mut TestApp, role: Role, name: &str) -> String {
    app.find(role, name).value()
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|Announcement { text, .. }| text).collect()
}

/// Puts the keyboard in the field of `role` named `name`, at its first part.
fn into(app: &mut TestApp, role: Role, name: &str) {
    app.find(role, name).perform(Action::Focus);
    app.press("Home");
    said(app);
}

#[test]
fn a_field_reads_its_value_in_full_words() {
    let mut app = trip();
    assert_eq!(value(&mut app, Role::DateField, "Day"), "Wednesday, December 23, 2026");
    assert_eq!(value(&mut app, Role::TimeField, "Time"), "9:41 PM");
    app.expect(Role::DateField, "From");
    assert_eq!(value(&mut app, Role::DateField, "To"), "Wednesday, December 23, 2026");
}

#[test]
fn right_goes_to_the_next_part_and_says_it_and_up_steps_that_part() {
    let mut app = trip();
    into(&mut app, Role::DateField, "Day");
    app.press("Right");
    assert_eq!(said(&mut app), ["Day, 23"]);
    app.press("Up");
    assert_eq!(ran(), [Command::Day(day(2026, 12, 24))]);
    app.press("End Down");
    assert_eq!(ran(), [Command::Day(day(2025, 12, 24))]);
}

#[test]
fn a_part_goes_around_and_a_day_the_month_lacks_becomes_its_last() {
    let mut app = showing(Trip { day: day(2026, 12, 31), ..Trip::default() });
    into(&mut app, Role::DateField, "Day");
    app.press("Up");
    assert_eq!(ran(), [Command::Day(day(2026, 1, 31))], "December goes around to January");
    app.press("Up");
    assert_eq!(ran(), [Command::Day(day(2026, 2, 28))]);
    app.press("Right Up");
    assert_eq!(ran(), [Command::Day(day(2026, 2, 1))]);
}

#[test]
fn page_up_steps_a_day_field_by_a_month() {
    let mut app = trip();
    into(&mut app, Role::DateField, "Day");
    app.press("Right PageDown");
    assert_eq!(ran(), [Command::Day(day(2026, 11, 23))]);
}

#[test]
fn digits_type_a_part_and_go_on_once_no_digit_can_follow() {
    let mut app = trip();
    into(&mut app, Role::DateField, "Day");
    app.type_text("3");
    assert_eq!(ran(), [Command::Day(day(2026, 3, 23))], "no month begins with 3 and more");
    app.type_text("1");
    assert_eq!(ran(), [], "1 may be followed, so it is not sent yet");
    app.type_text("5");
    assert_eq!(ran(), [Command::Day(day(2026, 3, 15))]);
    app.type_text("2027");
    assert_eq!(ran(), [Command::Day(day(2027, 3, 15))]);
}

/// What shows in the box is what the person leaves behind, whichever way
/// they go on.
#[test]
fn a_part_that_more_digits_may_follow_is_taken_as_the_person_goes_on() {
    for on in ["Tab", "Right", "Enter"] {
        let mut app = trip();
        into(&mut app, Role::DateField, "Day");
        app.type_text("1");
        app.press(on);
        assert_eq!(ran(), [Command::Day(day(2026, 1, 23))], "{on}");
    }
}

#[test]
fn a_year_is_taken_whole_or_by_its_last_two_digits() {
    for (typed, year) in [("27", Some(2027)), ("99", Some(1999)), ("202", None), ("2", None)] {
        let mut app = trip();
        into(&mut app, Role::DateField, "Day");
        app.press("End");
        app.type_text(typed);
        app.press("Tab");
        let sent = year.map(|year| Command::Day(day(year, 12, 23)));
        assert_eq!(ran(), Vec::from_iter(sent), "{typed}");
    }
}

/// Where the day comes first, it is typed while the month before still
/// shows.
#[test]
fn a_day_typed_before_its_month_is_kept_for_a_month_that_has_it() {
    let mut app = showing(Trip { day: day(2026, 11, 5), ..Trip::default() });
    app.set_languages(&["en-GB"], "en-GB");
    into(&mut app, Role::DateField, "Day");
    app.type_text("31");
    assert_eq!(ran(), [Command::Day(day(2026, 11, 30))], "November has no 31st");
    app.type_text("12");
    assert_eq!(ran(), [Command::Day(day(2026, 12, 31))]);
    // The person chose the 30th since.
    app.press("Home Down Right Down");
    assert_eq!(ran(), [Command::Day(day(2026, 12, 30)), Command::Day(day(2026, 11, 30))]);
    app.press("Up");
    assert_eq!(ran(), [Command::Day(day(2026, 12, 30))]);
}

#[test]
fn the_reader_hears_which_end_the_keys_come_to() {
    let mut app = trip();
    into(&mut app, Role::DateField, "From");
    app.press("Right Right Right");
    assert_eq!(said(&mut app), ["Day, 14", "To, Month, December", "Day, 23"]);
}

#[test]
fn a_letter_picks_the_month_or_the_half_of_the_day() {
    let mut app = trip();
    into(&mut app, Role::DateField, "Day");
    app.type_text("j");
    app.type_text("j");
    assert_eq!(ran(), [Command::Day(day(2026, 1, 23)), Command::Day(day(2026, 6, 23))]);
    into(&mut app, Role::TimeField, "Time");
    app.press("End");
    app.type_text("a");
    assert_eq!(ran(), [Command::Time(Time::new(9, 41))]);
}

#[test]
fn an_hour_steps_within_its_half_of_the_day_and_the_period_crosses() {
    let mut app = showing(Trip { time: Time::new(23, 0), ..Trip::default() });
    into(&mut app, Role::TimeField, "Time");
    app.press("Up");
    assert_eq!(ran(), [Command::Time(Time::new(12, 0))]);
    app.press("End Down");
    assert_eq!(ran(), [Command::Time(Time::new(0, 0))]);
}

#[test]
fn a_day_out_of_reach_is_neither_typed_nor_stepped_to() {
    let reach = day(2026, 12, 20)..=day(2026, 12, 24);
    let mut app = showing(Trip { reach: Some(reach), ..Trip::default() });
    into(&mut app, Role::DateField, "Day");
    app.press("Right Up Up Up");
    assert_eq!(ran(), [Command::Day(day(2026, 12, 24))]);
}

#[test]
fn alt_down_opens_the_calendar_arrows_move_in_it_and_enter_chooses() {
    let mut app = trip();
    into(&mut app, Role::DateField, "Day");
    app.press("Alt+Down");
    assert!(app.find(Role::DateField, "Day").is_expanded());
    app.press("Down Left");
    assert_eq!(ran(), [], "moving in the calendar chooses nothing");
    app.press("Enter");
    assert_eq!(ran(), [Command::Day(day(2026, 12, 29))]);
    assert!(!app.find(Role::DateField, "Day").is_expanded());
    app.press("F4");
    app.press("Escape");
    assert!(!app.find(Role::DateField, "Day").is_expanded());
    assert_eq!(ran(), []);
}

#[test]
fn a_press_on_a_day_of_the_calendar_sends_it_and_closes() {
    let mut app = trip();
    app.find(Role::DateField, "Day").perform(Action::Default);
    app.click(Role::GridCell, "Tuesday, December 8, 2026");
    assert_eq!(ran(), [Command::Day(day(2026, 12, 8))]);
    app.expect_none(Role::GridCell, "Tuesday, December 8, 2026");
}

#[test]
fn a_range_takes_one_end_and_then_the_other() {
    let mut app = trip();
    into(&mut app, Role::DateField, "From");
    app.press("Alt+Down");
    app.click(Role::GridCell, "Thursday, December 17, 2026");
    assert_eq!(ran(), [], "one end is not a range");
    app.click(Role::GridCell, "Thursday, December 3, 2026");
    assert_eq!(ran(), [Command::Span(day(2026, 12, 3)..=day(2026, 12, 17))]);
}

#[test]
fn a_shortcut_under_the_calendar_chooses_its_days() {
    let mut app = trip();
    into(&mut app, Role::DateField, "From");
    app.press("Alt+Down");
    app.click(Role::Button, "Last 7 days");
    assert_eq!(ran(), [Command::Span(day(2026, 12, 17)..=day(2026, 12, 23))]);
}

#[test]
fn tab_goes_from_the_days_to_the_shortcuts_and_out_of_the_field() {
    let mut app = trip();
    into(&mut app, Role::DateField, "From");
    app.press("Alt+Down Tab");
    assert_eq!(said(&mut app).last().map(String::as_str), Some("Last 7 days"));
    app.press("Tab Tab");
    assert!(!app.find(Role::Group, "Stay").has_focus(), "after the last one Tab leaves");
    app.expect_none(Role::Button, "Last 7 days");
    assert_eq!(ran(), []);

    into(&mut app, Role::DateField, "From");
    app.press("Alt+Down Tab Down Enter");
    assert_eq!(ran(), [Command::Span(day(2026, 12, 1)..=day(2026, 12, 23))]);

    app.press("Alt+Down Tab Up");
    let days = said(&mut app);
    assert_eq!(days.last().map(String::as_str), Some("Wednesday, December 23, 2026"));
    app.press("Left Enter Enter");
    assert_eq!(ran(), [Command::Span(day(2026, 12, 22)..=day(2026, 12, 22))]);
}

#[test]
fn a_range_that_is_copied_can_be_pasted() {
    let mut app = trip();
    into(&mut app, Role::DateField, "From");
    app.press("Ctrl+c");
    assert_eq!(app.clipboard(), Some(ClipboardData::text("Dec 14 to Dec 23")));
    app.run(Command::Span(day(2025, 1, 1)..=day(2025, 1, 2)));
    ran();
    into(&mut app, Role::DateField, "From");
    app.paste();
    assert_eq!(ran(), [Command::Span(day(2026, 12, 14)..=day(2026, 12, 23))]);
    app.set_clipboard(&ClipboardData::text("2027-03-09/2027-03-02"));
    app.paste();
    assert_eq!(ran(), [Command::Span(day(2027, 3, 2)..=day(2027, 3, 9))]);
}

#[test]
fn why_a_text_was_no_date_goes_with_the_next_value() {
    let mut app = trip();
    into(&mut app, Role::DateField, "Day");
    app.set_clipboard(&ClipboardData::text("next week"));
    app.paste();
    app.run(Command::Day(day(2026, 12, 24)));
    assert_eq!(app.find(Role::DateField, "Day").description(), "");
}

#[test]
fn a_box_that_is_narrower_than_its_date_shows_the_part_in_hand() {
    let mut app = trip();
    app.resize(120, 90);
    into(&mut app, Role::DateField, "Day");
    app.press("End");
    app.snapshot("date_field_narrow");
}

#[test]
fn a_copy_and_a_paste_go_through_the_clipboard_and_bad_text_says_why() {
    let mut app = trip();
    into(&mut app, Role::DateField, "Day");
    app.press("Ctrl+c");
    assert_eq!(app.clipboard(), Some(ClipboardData::text("December 23, 2026")));
    for text in ["2027-01-05", "1/5/2027", "Jan 5, 2027", "5 January 2027"] {
        app.set_clipboard(&ClipboardData::text(text));
        into(&mut app, Role::DateField, "Day");
        app.paste();
        assert_eq!(ran(), [Command::Day(day(2027, 1, 5))], "{text}");
        app.run(Command::Day(day(2026, 12, 23)));
        ran();
    }
    app.set_clipboard(&ClipboardData::text("next week"));
    into(&mut app, Role::DateField, "Day");
    app.paste();
    assert_eq!(ran(), []);
    assert_eq!(
        said(&mut app).last().map(String::as_str),
        Some("This is not a date that can be chosen here.")
    );
    assert_eq!(
        app.find(Role::DateField, "Day").description(),
        "This is not a date that can be chosen here."
    );
}

#[test]
fn the_reader_steps_and_sets_the_current_part() {
    let mut app = trip();
    app.find(Role::DateField, "Day").perform(Action::Increment);
    assert_eq!(ran(), [Command::Day(day(2026, 1, 23))]);
    app.find(Role::DateField, "Day").perform(Action::SetValue(7.0));
    assert_eq!(ran(), [Command::Day(day(2026, 7, 23))]);
    app.find(Role::DateField, "To").perform(Action::Decrement);
    assert_eq!(ran(), [Command::Span(day(2026, 11, 23)..=day(2026, 11, 23))]);
}

#[test]
fn a_field_that_cannot_run_takes_nothing_and_says_why() {
    let mut app = showing(Trip { locked: true, ..Trip::default() });
    for (role, name) in [(Role::DateField, "Day"), (Role::TimeField, "Time")] {
        let found = app.find(role, name);
        assert!(!found.is_enabled());
        assert_eq!(found.reason(), "The trip is booked.");
    }
    app.click(Role::DateField, "Day");
    app.press("Up Alt+Down");
    assert_eq!(ran(), []);
    app.expect_none(Role::GridCell, "Tuesday, December 8, 2026");
}

#[test]
fn a_part_takes_the_digits_it_can_hold() {
    let first = Typed::default();
    assert_eq!(first.with(1, Part::Month, 12), (Typed { number: 1, digits: 1 }, false));
    assert_eq!(first.with(2, Part::Month, 12), (Typed { number: 2, digits: 1 }, true));
    let one = Typed { number: 1, digits: 1 };
    assert_eq!(one.with(2, Part::Month, 12), (Typed { number: 12, digits: 2 }, true));
    assert_eq!(one.with(9, Part::Month, 12), (Typed { number: 9, digits: 1 }, true));
    let year = Typed { number: 202, digits: 3 };
    assert!(year.with(7, Part::Year, 9999).1);
}

#[test]
fn pasted_times_read_as_the_clock_writes_them() {
    let words = Translations::new(&["en-US"], &Catalog::new());
    let names = Names::of(&words, &words.formatting_language());
    assert_eq!(read_time("9:41 PM", &names, &words), Some(Time::new(21, 41)));
    assert_eq!(read_time("12:05 am", &names, &words), Some(Time::new(0, 5)));
    assert_eq!(read_time("21:41:09", &names, &words), Some(Time::new(21, 41).with_second(9)));
    for bad in ["13:00 PM", "9 PM", "soon", "9:75", "1:2:3:4"] {
        assert_eq!(read_time(bad, &names, &words), None, "{bad}");
    }
}

/// Languages that write a month beside a day otherwise than by itself, with
/// digits in its name or of their own, or the year first.
const LANGUAGES: [&str; 20] = [
    "en-US", "en-GB", "de", "fr", "es", "pt-BR", "pl", "cs", "ru", "uk", "el", "tr", "hu", "fi",
    "ja", "zh-CN", "ko", "vi", "ar", "he",
];

#[test]
fn a_field_reads_back_what_it_writes_in_every_kind_of_language() {
    begin_batch("2026-12-23T12:00:00Z".parse().expect("an instant"));
    for tag in LANGUAGES {
        let words = Translations::new(&[tag], &Catalog::new());
        let language = words.formatting_language();
        let names = Names::of(&words, &language);
        let copied = |value| without_isolates(&write(value, false, &words, &language).text);
        for month in 1..=12 {
            let date = day(2026, month, 23);
            let text = copied(Value::Date(date));
            assert_eq!(read_date(&text, &names, &words, &language), Some(date), "{tag}: {text}");
            for year in [2026, 2031] {
                let days = (day(year, month, 4), day(year, month, 23));
                let text = copied(Value::Range(days.0, days.1));
                let read = read_range(&text, &names, &words, &language);
                assert_eq!(read, Some(days), "{tag}: {text}");
            }
        }
    }
    forget_batches();
}

#[test]
fn a_word_that_begins_like_a_month_is_none() {
    let words = Translations::new(&["en-US"], &Catalog::new());
    let language = words.formatting_language();
    let names = Names::of(&words, &language);
    for text in ["Marketing 5, 2026", "mayor 5 2026", "9:30", "12/23"] {
        assert_eq!(read_date(text, &names, &words, &language), None, "{text}");
    }
}

/// How many draws a property is tried with, from a seed that draws the same
/// on every machine.
const DRAWS: usize = 4000;

#[test]
fn whatever_is_pasted_reads_as_a_day_or_as_nothing() {
    let words = Translations::new(&["en-US"], &Catalog::new());
    let language = words.formatting_language();
    let names = Names::of(&words, &language);
    let pieces =
        ["1", "99", "2026", "-", "/", ":", " ", "Dec", "PM", "é", "٣", "x", ".", "0", " to "];
    let mut rng = Rng::seeded(7);
    for _ in 0..DRAWS {
        let count = rng.next_u64() % 12;
        let text: String =
            (0..count).map(|_| pieces[(rng.next_u64() % pieces.len() as u64) as usize]).collect();
        let _ = read_date(&text, &names, &words, &language);
        let _ = read_time(&text, &names, &words);
        let _ = read_range(&text, &names, &words, &language);
    }
}

#[test]
fn a_step_or_a_typed_number_leaves_a_day_in_reach() {
    let reach: Reach = Some((day(2000, 3, 15), day(2040, 8, 2)));
    let mut rng = Rng::seeded(9);
    for _ in 0..DRAWS {
        let date = day(1970, 1, 1).plus_days((rng.next_u64() % 40_000) as i64);
        let part = [Part::Month, Part::Day, Part::Year][(rng.next_u64() % 3) as usize];
        let number = (rng.next_u64() % 100_000) as u32;
        let value = Value::Date(super::parts::within(date, reach));
        let stepped = value.step(0, part, number.is_multiple_of(2), HourCycle::H23, reach);
        let set = value.set(0, part, number, HourCycle::H23, reach);
        for got in [stepped, set] {
            let got = got.date(0).expect("a day");
            assert!((day(2000, 3, 15)..=day(2040, 8, 2)).contains(&got), "{got} from {date}");
        }
    }
}

#[test]
fn date_and_time_fields_in_their_variants() {
    forget_batches();
    set_zone_for_test(TimeZone::UTC);
    set_hour_cycle_for_test(HourCycle::H12);
    begin_batch("2026-12-23T12:00:00Z".parse().expect("an instant"));
    let mut popup = Popup::new(day(2026, 12, 17), true);
    popup.narrow.set(true);
    let span = (day(2026, 12, 14), day(2026, 12, 23));
    let reach = Some((day(2026, 12, 4), day(2026, 12, 28)));
    let shortcuts = [RangeShortcut::LastDays(7), RangeShortcut::ThisMonth];
    popup.two = false;
    let cells = popup.cells(span, true, day(2026, 12, 23), Weekday::Sunday, reach, &shortcuts);
    let calendar = panel(&cells, Text::verbatim("Stay"), &popup.narrow);
    let view: Element<Command> = col![
        date_field(day(2026, 12, 23), Command::Day),
        time_field(Time::new(21, 41), Command::Time),
        date_range_field(span.0..=span.1, Command::Span),
        Element::from_rc(calendar),
    ]
    .padding(8.0)
    .spacing(8.0)
    .into_element();
    sheets("date_fields", Size::new(246.0, 370.0), &view);
}

#[test]
fn a_range_calendar_of_two_months_in_its_variants() {
    forget_batches();
    set_zone_for_test(TimeZone::UTC);
    begin_batch("2026-12-23T12:00:00Z".parse().expect("an instant"));
    let popup = Popup::new(day(2026, 12, 23), true);
    let span = (day(2026, 11, 27), day(2026, 12, 9));
    let cells = popup.cells(span, true, day(2026, 12, 23), Weekday::Monday, None, &[]);
    let view: Element<Command> =
        col![Element::from_rc(panel(&cells, Text::verbatim("Stay"), &popup.narrow))]
            .padding(8.0)
            .into_element();
    sheets("date_range_calendar", Size::new(460.0, 240.0), &view);
}
