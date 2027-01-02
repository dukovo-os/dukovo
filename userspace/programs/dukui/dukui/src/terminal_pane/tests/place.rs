// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Terminal stands where its element does and is no larger than what shows
//! of it, and it is put away wherever something of the app's is over it.

use dukui_render::geometry::Vector;

use super::Act::{self, Ended, Line, Open, Second, Show, Turn};
use super::{Work, allowed, heard, open};
use crate::access::Role;
use crate::layout::{Length, scroll};
use crate::testing::TestApp;
use crate::window_tree::env::Direction;
use crate::{CommandArg, Element, IntoElement, Text, col, dialog, tab, tabs, terminal_pane, text};

/// Where the app has the element of its pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Shape {
    #[default]
    Alone,
    /// 300 points high in a page that scrolls, 400 from the top.
    Scrolled,
    /// On the first of two tabs.
    OnTab,
    /// With a dialog of the app's over the window.
    UnderDialog,
    InDialog,
    /// Two elements for it, one over the other.
    Twice,
    /// 200 points high and this wide.
    Wide(u16),
    Absent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, CommandArg)]
pub(super) enum WorkPage {
    #[default]
    Terminal,
    Notes,
}

impl Work {
    /// The view with the element where the app has it.
    pub(super) fn shaped(&self) -> Element<Act> {
        let element = || terminal_pane(&self.pane).on_command_ended(Ended).into_element();
        // With the 7 pixels to the next part that is 400.
        let tall = |name| text(Text::verbatim(name)).height(Length::Fixed(393.0));
        let words = || text(Text::verbatim("Nothing else"));
        let done = Text::verbatim("Done");
        match self.shape {
            Shape::Alone => element(),
            Shape::Scrolled => scroll(col![
                tall("Above"),
                element().height(Length::Fixed(300.0)),
                tall("Below"),
                tall("Last")
            ])
            .into_element(),
            Shape::OnTab => tabs(
                &self.page,
                Turn,
                [
                    tab(Text::verbatim("Terminal"), element),
                    tab(Text::verbatim("Notes"), || words().into_element()),
                ],
            )
            .into_element(),
            Shape::UnderDialog => element().dialog(Some(dialog(words()).answer(done, Ended))),
            Shape::InDialog => {
                let (width, height) = (Length::Fixed(400.0), Length::Fixed(300.0));
                let element = element().width(width).height(height);
                words().dialog(Some(dialog(col![element]).answer(done, Ended)))
            }
            Shape::Twice => col![element(), element()].into_element(),
            Shape::Wide(width) => {
                let width = Length::Fixed(f64::from(width));
                col![element().width(width).height(Length::Fixed(200.0))].into_element()
            }
            Shape::Absent => words().into_element(),
        }
    }
}

/// The app with its Terminal open and its element where `shape` has it.
fn shaped(shape: Shape) -> TestApp {
    let mut app = open();
    app.resize(800, 600);
    app.run(Show(shape));
    app
}

#[test]
fn a_terminal_takes_the_place_of_its_element_and_follows_it() {
    let mut app = shaped(Shape::Alone);
    assert_eq!(app.terminal_place(), Some([0, 0, 800, 600]));
    app.resize(640, 400);
    assert_eq!(app.terminal_place(), Some([0, 0, 640, 400]));
    app.run(Show(Shape::Wide(400)));
    assert_eq!(app.terminal_place(), Some([0, 0, 400, 200]));
    app.set_direction(Direction::RightToLeft);
    assert_eq!(app.terminal_place(), Some([240, 0, 400, 200]), "the other end is the start");
}

#[test]
fn a_terminal_is_as_large_in_the_windows_points_as_its_element_at_any_text_size() {
    let mut app = shaped(Shape::Wide(300));
    assert_eq!(app.terminal_place(), None, "320 points is the least");
    app.set_text_size(150);
    assert_eq!(app.terminal_place(), Some([0, 0, 450, 300]));
}

#[test]
fn a_terminal_shows_no_further_than_the_page_that_it_scrolls_in() {
    let mut app = shaped(Shape::Scrolled);
    assert_eq!(app.terminal_place(), Some([0, 400, 790, 200]), "the window ends there");
    // With a touchpad no bar stands beside the page.
    app.scroll(Role::Label, "Above", Vector::new(0.0, 150.0));
    assert_eq!(app.terminal_place(), Some([0, 250, 800, 300]), "all of it");
    app.scroll(Role::Group, "Terminal", Vector::new(0.0, 350.0));
    assert_eq!(app.terminal_place(), Some([0, 0, 800, 200]), "its head is out of sight");
    app.scroll(Role::Label, "Below", Vector::new(0.0, 100.0));
    assert_eq!(app.terminal_place(), None, "100 points are too few");
    assert_eq!(heard(&mut app), [""; 0], "and it stays open");
    app.scroll(Role::Label, "Below", Vector::new(0.0, -100.0));
    assert!(app.terminal_shows());
}

#[test]
fn a_terminal_on_a_tab_that_is_not_in_front_is_put_away_and_comes_back() {
    let mut app = shaped(Shape::OnTab);
    assert!(app.terminal_shows());
    app.run(Turn(WorkPage::Notes));
    assert!(!app.terminal_shows());
    app.run(Turn(WorkPage::Terminal));
    assert!(app.terminal_shows());
    assert_eq!(heard(&mut app), [""; 0], "nothing ended");
}

#[test]
fn a_dialog_of_the_apps_puts_the_terminal_away_while_it_is_over_the_window() {
    let mut app = shaped(Shape::UnderDialog);
    assert!(!app.terminal_shows());
    app.run(Show(Shape::Alone));
    assert!(app.terminal_shows());
    app.run(Show(Shape::InDialog));
    assert!(!app.terminal_shows(), "no Terminal shows in a dialog");
}

#[test]
fn a_terminal_whose_element_leaves_the_view_goes_on_out_of_sight() {
    let mut app = shaped(Shape::Absent);
    assert!(!app.terminal_shows() && !app.panes_opened()[0].is_gone());
    app.run(Line("make".to_owned()));
    assert_eq!(heard(&mut app), ["NotNow"], "the person would not see it");
    app.run(Show(Shape::Alone));
    assert!(app.terminal_shows());
    app.run(Line("make".to_owned()));
    assert_eq!(heard(&mut app), ["There"]);
}

#[test]
fn an_element_too_small_for_a_terminal_says_so_until_there_is_room() {
    let mut app = shaped(Shape::Wide(319));
    assert_eq!(heard(&mut app), ["TooSmall"]);
    assert!(!app.terminal_shows());
    app.find_containing(Role::Label, "room");
    app.run(Show(Shape::Wide(320)));
    assert_eq!(heard(&mut app), ["Open"]);
    assert_eq!(app.terminal_place(), Some([0, 0, 320, 200]));
}

#[test]
fn of_two_elements_for_one_pane_the_first_has_the_terminal() {
    let mut app = shaped(Shape::Twice);
    assert_eq!(app.terminal_place(), Some([0, 0, 800, 297]), "half the window");
    assert_eq!(app.all_said().matches("\"Terminal\"").count(), 1, "{}", app.all_said());
}

#[test]
fn a_pane_stays_in_the_window_that_opened_it() {
    let mut app = open();
    let place = app.terminal_place();
    app.run(Second);
    assert_eq!(app.windows(), 2);
    let _ = app.window(1);
    app.run(Open);
    assert!(!app.all_said().contains("\"Terminal\""), "its element there stays empty");
    assert_eq!(app.terminal_place(), place);
    assert_eq!(app.panes_opened().len(), 1);
}

#[test]
fn a_window_that_closes_takes_its_terminal_out_and_another_may_open_it() {
    let mut app = open();
    app.run(Second);
    app.window(0).close();
    let _ = app.window(0);
    app.run(Open);
    assert!(app.terminal_shows());
    assert_eq!(heard(&mut app).last().map(String::as_str), Some("Open"));
}

#[test]
fn the_screen_reader_has_one_terminal_that_says_how_to_get_there() {
    let mut app = open();
    let found = app.find(Role::Group, "Terminal");
    assert!(found.description().contains("Control+`"), "{}", found.description());
    assert_eq!(found.value(), "", "nothing of what is in it is the app's");
    app.close_terminal();
    app.expect_none(Role::Group, "Terminal");
}

#[test]
fn the_app_looks_again_when_a_command_has_ended() {
    let mut app = open();
    app.command_ended();
    assert_eq!(heard(&mut app), ["look again"]);
    app.run(Show(Shape::Absent));
    app.command_ended();
    assert_eq!(heard(&mut app), [""; 0], "the element hears it");
    app.run(Show(Shape::Alone));
    app.terminal_leaves();
    let _ = heard(&mut app);
    app.command_ended();
    assert_eq!(heard(&mut app), [""; 0], "what runs in a window of its own is not the app's");
}

#[test]
fn a_place_is_told_of_once_and_an_app_without_one_tells_of_none() {
    let mut app = allowed();
    app.run(Show(Shape::Alone));
    assert_eq!(app.terminal_place(), None);
    app.run(Open);
    assert!(app.terminal_shows());
}
