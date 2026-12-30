// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of what a page of numbers is made of: a week, figures, how the last
//! ones went, facts and a table of words, for the eye and the screen reader.

use std::time::Duration;

use super::golden::sheets;
use super::{badge, divider, facts, figure, outcomes, text, text_table, week};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Length, Size};
use crate::testing::TestApp;
use crate::time::settings::{begin_batch, forget_batches, set_zone_for_test};
use crate::time::{Date, TimeZone};
use crate::{Component, Cx, Text, button, col, format, row, system};

fn said(words: &'static str) -> Text {
    Text::verbatim(words)
}

fn day(day: u8) -> Date {
    Date::new(2026, 12, day).expect("a day")
}

fn table() -> super::TextTable {
    text_table(
        [said("Day"), said("Best time"), said("Wins")],
        [
            [said("Monday, December 7"), said("1:42"), format::number(3)],
            [said("Tuesday, December 8"), said("0:58"), format::number(12)],
        ],
    )
}

/// A page of what a person did.
struct Page;

impl Component for Page {
    type Command = super::tests::Cmd;

    fn view(&self) -> Element<Self::Command> {
        col![
            week(system::today()).marked([day(7), day(8), day(30)]),
            figure(said("Moves"), format::number(27)),
            figure(said("Best time"), said("1:42")).tile(),
            outcomes([true, false, true], said("W"), said("3 games, 2 won")),
            facts([(said("Time"), text(said("2:05"))), (said("Moves"), text(said("88")))])
                .at_ends(),
            table(),
            button(super::tests::Cmd::Save),
        ]
        .into_element()
    }

    fn run(&mut self, _command: Self::Command, _cx: &mut Cx<Page>) {}
}

fn showing(now: &str, formats: &str) -> TestApp {
    let mut app = TestApp::showing(Page);
    app.set_time_zone(TimeZone::UTC);
    app.set_languages(&["en-US"], formats);
    app.set_now(now.parse().expect("an instant"));
    app.resize(400, 600);
    app
}

/// The names of the days of the week the page shows, in their order.
fn days(app: &mut TestApp) -> Vec<String> {
    let mut cells: Vec<([i32; 4], String)> = Vec::new();
    for name in (6..=20).map(|at| format::date(day(at), format::DateStyle::Full)) {
        let name = format::in_words(&name);
        if app.has(Role::GridCell, &name) {
            cells.push((app.find(Role::GridCell, &name).place().expect("a place"), name));
        }
    }
    cells.sort_unstable();
    cells.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn a_week_starts_where_the_persons_region_starts_it() {
    let mut app = showing("2026-12-09T12:00:00Z", "en-US-u-fw-sun");
    let american = days(&mut app);
    assert_eq!(american.len(), 7);
    assert_eq!(american[0], "Sunday, December 6, 2026");
    app.expect(Role::Grid, "Week of December 6, 2026");
    app.set_languages(&["en-US"], "de-DE");
    app.expect(Role::Grid, "Week of 7. Dezember 2026");
}

#[test]
fn a_day_of_a_week_says_what_a_calendar_says_of_it() {
    let mut app = showing("2026-12-08T12:00:00Z", "en-US");
    let about = |app: &mut TestApp, name: &str| app.find(Role::GridCell, name).description();
    assert_eq!(about(&mut app, "Monday, December 7, 2026"), "Has entries");
    assert_eq!(about(&mut app, "Tuesday, December 8, 2026"), "Today, Has entries");
    assert_eq!(about(&mut app, "Wednesday, December 9, 2026"), "");
}

#[test]
fn the_ring_of_a_week_moves_at_midnight_and_the_week_with_it() {
    let mut app = showing("2026-12-12T23:59:00Z", "en-US-u-fw-sun");
    let about = |app: &mut TestApp, name: &str| app.find(Role::GridCell, name).description();
    assert_eq!(about(&mut app, "Saturday, December 12, 2026"), "Today");
    app.advance(Duration::from_secs(60));
    app.expect(Role::Grid, "Week of December 13, 2026");
    assert_eq!(about(&mut app, "Sunday, December 13, 2026"), "Today");
}

#[test]
fn a_figure_is_read_as_one_beside_its_label_and_on_a_tile() {
    let mut app = showing("2026-12-09T12:00:00Z", "en-US");
    app.expect(Role::Group, "Moves, 27");
    app.expect(Role::Group, "1:42, Best time");
}

#[test]
fn how_the_last_ones_went_is_a_picture_that_says_so() {
    let mut app = showing("2026-12-09T12:00:00Z", "en-US");
    app.expect(Role::Image, "3 games, 2 won");
}

#[test]
fn facts_at_their_ends_are_read_a_row_at_a_time() {
    let mut app = showing("2026-12-09T12:00:00Z", "en-US");
    app.expect(Role::Group, "Time, 2:05");
    let row = app.find(Role::Group, "Moves, 88").place().expect("a place");
    assert_eq!(row[2], 400, "it goes from end to end");
}

#[test]
fn a_table_has_a_row_of_cells_for_each_row() {
    let mut app = showing("2026-12-09T12:00:00Z", "en-US");
    app.expect(Role::ColumnHeader, "Best time");
    let mut place = |role, name: &str| app.find(role, name).place().expect("a place");
    let (title, time) = (place(Role::ColumnHeader, "Wins"), place(Role::Cell, "0:58"));
    let wins = place(Role::Cell, "12");
    assert_eq!((wins[0], wins[2]), (title[0], title[2]), "a cell is under its title");
    assert_eq!(wins[1], time[1], "the cells of a row are side by side");
    assert_eq!(wins[0] + wins[2], 400, "the first column has the width that is left");
}

#[test]
fn a_table_narrower_than_its_words_wraps_those_of_its_widest_columns() {
    let mut app = showing("2026-12-09T12:00:00Z", "en-US");
    let places = |app: &mut TestApp| {
        ["Monday, December 7", "1:42", "3"]
            .map(|words| app.find(Role::Cell, words).place().expect("a place"))
    };
    let [name, _, wins] = places(&mut app);
    app.resize(220, 600);
    let [narrow, _, still] = places(&mut app);
    assert!(narrow[2] < name[2] && narrow[3] >= name[3] + 15, "{narrow:?} after {name:?}");
    assert_eq!((still[2], still[3]), (wins[2], narrow[3]), "a narrow column stays as it is");
    assert_eq!(still[0] + still[2], 220);
}

#[test]
fn a_table_as_text_has_tabs_between_its_cells() {
    let text = "Day\tBest time\tWins\nMonday, December 7\t1:42\t3\nTuesday, December 8\t0:58\t12";
    assert_eq!(table().as_text(), text);
}

#[test]
fn a_page_of_numbers_in_its_variants() {
    forget_batches();
    set_zone_for_test(TimeZone::UTC);
    begin_batch("2026-12-09T12:00:00Z".parse().expect("an instant"));
    let count = |label, value| figure(said(label), said(value));
    let games = [false, true, true, false, true, true, true];
    let view: Element<super::tests::Cmd> = col![
        week(day(9)).marked([day(6), day(7), day(9)]),
        row![count("Moves", "27"), count("Time", "2:05")].spacing(20.0),
        row![count("Best time", "1:42").tile(), count("Wins", "19").tile()].spacing(8.0),
        outcomes(games, said("W"), said("7 games")),
        divider(),
        facts([(said("Time"), text(said("2:05"))), (said("Moves"), text(said("88")))]).at_ends(),
        table(),
    ]
    .spacing(12.0)
    .padding(10.0)
    .width(Length::Fill);
    sheets("figures", Size::new(290.0, 450.0), &view);
}

#[test]
fn a_cell_of_a_table_as_text_is_one_cell() {
    let cell = |words: &'static str| said(words);
    let table = text_table([cell("Deal"), cell("Wins")], [[cell("Ada\tand\nBob"), cell("3")]]);
    assert_eq!(table.as_text(), "Deal\tWins\nAda and Bob\t3");
}

#[test]
fn a_badge_stands_in_a_row_by_the_line_of_its_words() {
    let words = |app: &mut TestApp, role, name| {
        let [_, top, _, high] = app.find(role, name).place().expect("a place");
        (top, top + high)
    };
    let mut app = TestApp::showing(ByLine);
    let (top, bottom) = words(&mut app, Role::Heading, "Large words");
    let (pill, foot) = words(&mut app, Role::Label, "today");
    assert!(pill > top && foot > bottom - 8, "{top} to {bottom}, the pill {pill} to {foot}");
}

/// Words with a badge beside them, both by their line.
struct ByLine;

impl Component for ByLine {
    type Command = super::tests::Cmd;

    fn view(&self) -> Element<Self::Command> {
        let both = row![text(said("Large words")).title(), badge(said("today"))];
        both.align(Align::Baseline).into_element()
    }

    fn run(&mut self, _command: Self::Command, _cx: &mut Cx<ByLine>) {}
}
