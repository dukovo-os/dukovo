// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows read from elsewhere, by the record of a weather station: a line for
//! each minute of twenty years, which is too long to hold.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Need, Paged, Ranges, paged_list, paged_table};

use crate::shown;

/// How many minutes the station has written down.
const MINUTES: u64 = 20 * 365 * 24 * 60;

/// One line of the record.
#[derive(Clone, Debug, PartialEq)]
struct Minute {
    number: u64,
    degrees: i32,
}

/// Reads the lines `range` where the station keeps them.
fn read(range: std::ops::Range<u64>) -> Vec<Minute> {
    range.map(|number| Minute { number, degrees: (number % 23) as i32 }).collect()
}

struct Station {
    // ANCHOR: Paged
    /// The lines near those in view, by their positions in the record.
    lines: Paged<Minute>,
    // ANCHOR_END: Paged
    // ANCHOR: Ranges
    /// The lines chosen: all ten million are one range.
    chosen: Ranges,
    // ANCHOR_END: Ranges
    in_columns: bool,
}

impl Station {
    fn new(in_columns: bool) -> Station {
        let mut lines = Paged::new();
        lines.set_positions(0..MINUTES);
        Station { lines, chosen: Ranges::new(), in_columns }
    }
}

#[derive(Commands)]
enum MinuteCommand {
    /// Reads the lines the list needs.
    #[command(internal)]
    Need(Need),
    /// Takes the lines that were read.
    #[command(internal)]
    Read(Need, Minutes),
    /// Chooses lines.
    #[command(internal)]
    Choose(Ranges),
}

type Minutes = Vec<Minute>;

impl Component for Station {
    type Command = MinuteCommand;

    fn view(&self) -> Element<MinuteCommand> {
        if self.in_columns {
            // ANCHOR: paged_table
            let columns = [
                table_column(t!("minute-line"), |_: &Self, line: &Minute| {
                    text(format::number(line.number))
                }),
                table_column(t!("minute-degrees"), |_: &Self, line: &Minute| {
                    text(format::number(line.degrees))
                }),
            ];
            return paged_table(&self.lines, columns)
                .on_need(MinuteCommand::Need)
                .accessible_name(t!("minute-record"));
            // ANCHOR_END: paged_table
        }
        // ANCHOR: paged_list
        paged_list(&self.lines, |_: &Self, line: &Minute| {
            text(t!("minute-words", line = line.number, degrees = line.degrees))
        })
        .on_need(MinuteCommand::Need)
        .selection(&self.chosen, MinuteCommand::Choose)
        .accessible_name(t!("minute-record"))
        // ANCHOR_END: paged_list
    }

    fn run(&mut self, command: MinuteCommand, cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: Need
            MinuteCommand::Need(need) => {
                let range = need.range();
                cx.spawn_blocking(
                    move || read(range),
                    move |lines: Minutes| MinuteCommand::Read(need, lines),
                );
            }
            MinuteCommand::Read(need, lines) => {
                self.lines.take(&need, lines);
            }
            // ANCHOR_END: Need
            MinuteCommand::Choose(chosen) => self.chosen = chosen,
        }
    }
}

#[dukui::preview]
fn paged_list_picture() -> App {
    shown(|| Station::new(false), 260.0, 190.0)
}

#[dukui::preview]
fn paged_table_picture() -> App {
    shown(|| Station::new(true), 260.0, 190.0)
}

#[test]
fn the_last_of_ten_million_lines_is_read_as_the_person_goes_there() {
    let mut app = TestApp::showing(Station::new(false));
    app.resize(260, 190);
    app.press("Tab End");
    app.settle();
    assert_eq!(MINUTES, 10_512_000);
    app.expect(Role::ListItem, "Line 10,511,999: 10 degrees");
}
