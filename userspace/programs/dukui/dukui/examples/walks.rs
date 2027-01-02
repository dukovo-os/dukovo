// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window of pages with the walks of the last days, as the handbook's page
//! on layout has it. Its messages are in `i18n/en-US/walks.ftl`.

#![forbid(unsafe_code)]

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::{Choices, TextTable};

/// A day's walk.
struct Walk {
    day: Date,
    miles: f64,
}

/// Below this a day doesn't count.
const MILES_A_DAY: f64 = 2.0;

// ANCHOR: pages
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Show {
    Week,
    Walks,
}

struct Walks {
    show: Show,
    /// The place of the walk the pager shows.
    walk: u32,
    walks: Vec<Walk>,
}

#[derive(Commands)]
#[commands(prefix = "walks")]
enum WalksCommand {
    /// Shows a page.
    #[command(view)]
    Show(Show),
    /// Copies the walks to the clipboard.
    CopyAsText,
    /// Shows one walk of those there are.
    #[command(view)]
    Turn(u32),
    /// Shows every walk.
    #[command(view)]
    SeeAll,
}

impl Component for Walks {
    type Command = WalksCommand;

    fn view(&self) -> Element<WalksCommand> {
        let rows = [
            nav_item("office-calendar", Show::Week.label(), Show::Week),
            nav_item("view-list", Show::Walks.label(), Show::Walks),
        ];
        let page = match self.show {
            Show::Week => self.week(),
            Show::Walks => self.every_walk(),
        };
        nav_pane(&self.show, WalksCommand::Show, rows)
            .beside(col![text(self.show.label()).title(), page].spacing(Space::Section))
            .height(Length::Fill)
    }

    fn run(&mut self, command: WalksCommand, cx: &mut Cx<Walks>) {
        match command {
            WalksCommand::Show(show) => self.show = show,
            WalksCommand::Turn(walk) => self.walk = walk,
            WalksCommand::SeeAll => self.show = Show::Walks,
            WalksCommand::CopyAsText => {
                let walks = self.table().as_text();
                cx.copy(ClipboardData::text(walks));
            }
        }
    }
}
// ANCHOR_END: pages

impl Walks {
    // ANCHOR: week
    fn week(&self) -> Element<WalksCommand> {
        let far_enough = |walk: &&Walk| walk.miles >= MILES_A_DAY;
        let days = self.walks.iter().filter(far_enough).map(|walk| walk.day);
        let went = self.walks.iter().map(|walk| walk.miles >= MILES_A_DAY);
        let good = went.clone().filter(|&good| good).count();
        let said = t!("walks-went", good = good, all = self.walks.len());
        let miles: f64 = self.walks.iter().map(|walk| walk.miles).sum();
        col![
            week(system::today()).marked(days),
            grid_auto(
                118.0,
                [
                    figure(t!("walks-count"), format::number(self.walks.len())).tile().key(0),
                    figure(t!("walks-miles"), format::number(miles)).tile().key(1),
                ]
            ),
            outcomes(went, t!("walks-good-letter"), said),
            self.latest(),
            self.one_at_a_time(),
        ]
    }
    // ANCHOR_END: week

    // ANCHOR: shelf
    fn latest(&self) -> Element<WalksCommand> {
        let cards = self.walks.iter().map(|walk| {
            let day = text(format::date(walk.day, DateStyle::Medium)).heading();
            card(col![day, text(format::number(walk.miles))]).width(Length::Fixed(150.0))
        });
        shelf(t!("walks-latest"), cards).see_all(WalksCommand::SeeAll).into_element()
    }
    // ANCHOR_END: shelf

    // ANCHOR: pager
    fn one_at_a_time(&self) -> Element<WalksCommand> {
        let count = u32::try_from(self.walks.len()).unwrap_or(u32::MAX);
        pager(self.walk, count, WalksCommand::Turn, Self::walk_page).dots(true).into_element()
    }

    fn walk_page(&self, index: u32) -> Element<WalksCommand> {
        let walk = &self.walks[index as usize];
        figure(format::date(walk.day, DateStyle::Long), format::number(walk.miles)).into_element()
    }
    // ANCHOR_END: pager

    // ANCHOR: table
    fn table(&self) -> TextTable {
        let row =
            |walk: &Walk| [format::date(walk.day, DateStyle::Medium), format::number(walk.miles)];
        text_table([t!("walks-day"), t!("walks-miles")], self.walks.iter().map(row))
    }

    fn every_walk(&self) -> Element<WalksCommand> {
        col![self.table(), divider(), button(WalksCommand::CopyAsText)]
    }
    // ANCHOR_END: table
}

/// Walks on the days before `today`.
fn walks_before(today: Date) -> Walks {
    let miles: [f64; 4] = [3.5, 1.0, 4.0, 2.5];
    let walk = |(before, miles)| Walk { day: today.plus_days(-before), miles };
    Walks { show: Show::Week, walk: 0, walks: (1_i64..).zip(miles).map(walk).collect() }
}

fn main() -> dukui::Result {
    App::new("org.example.walks").window(|| walks_before(system::today())).launch()
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use dukui::testing::{Role, TestApp};

    use super::*;

    #[test]
    fn each_page_shows_beside_the_list_of_them() {
        let day = Date::new(2026, 6, 17).expect("a day");
        let mut app = TestApp::showing(walks_before(day));
        app.settle();
        app.expect(Role::Heading, "This Week");
        app.check_accessibility();
        app.run(WalksCommand::Show(Show::Walks));
        app.settle();
        app.expect(Role::Heading, "Every Walk");
        app.click(Role::Button, "Copy as Text");
        app.settle();
        let copied = app.clipboard().and_then(|data| data.as_text().map(str::to_owned));
        assert!(copied.is_some_and(|text| text.starts_with("Day\tMiles\nJun 16, 2026\t3.5\n")));
    }
}
