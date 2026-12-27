// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does to a bar of tabs with the pointer: turning,
//! closing, scrolling, a tab's menu, and a tab that is dragged along its bar,
//! to a frame of its own and into another.

use input::abi::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, KEY_ESC};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::tabs::TabPart;
use window_protocols::client::TabsTold;
use window_protocols::tabs::Mode;
use window_protocols::tabs::object::{ALWAYS, MAKES_TABS};

use window_test::TabOf;

use super::tabs::{tab, tab_of};
use super::{Program, World};
use crate::manager::Showing;
use crate::settings::{Locale, Settings};

impl World {
    /// The middle of `part` of the bar of the frame that shows `title`.
    pub(super) fn on_bar(&mut self, title: &str, part: TabPart) -> (i32, i32) {
        let framed = self.tab_frame(title);
        let laid = framed.layout().tabs.expect("no bar of tabs");
        let rect = match part {
            TabPart::Tab(tab) => laid.tab(tab),
            TabPart::Close(tab) => laid.close(tab),
            TabPart::New => laid.plus(),
            TabPart::Earlier => laid.arrows().map(|arrows| arrows[0]),
            TabPart::Later => laid.arrows().map(|arrows| arrows[1]),
        };
        let rect = rect.unwrap_or_else(|| panic!("{part:?} does not show"));
        (framed.at().x + rect.x + rect.w / 2, framed.at().y + rect.y + rect.h / 2)
    }

    /// Clicks `part` of the bar of the frame that shows `title` with the
    /// button `code`.
    fn click_bar(&mut self, title: &str, part: TabPart, code: u16) {
        let (x, y) = self.on_bar(title, part);
        self.point(x, y);
        self.settle();
        self.button(code, true);
        self.settle();
        self.button(code, false);
        self.settle();
    }

    /// Takes the tab `tab` of the frame that shows `title` in hand and moves
    /// it to `to`.
    pub(super) fn takes_tab(&mut self, title: &str, tab: usize, to: (i32, i32)) {
        let (x, y) = self.on_bar(title, TabPart::Tab(tab));
        self.point(x, y);
        self.button(BTN_LEFT, true);
        self.moves_to(to);
    }

    fn moves_to(&mut self, (x, y): (i32, i32)) {
        self.point(x, y);
        self.settle();
    }

    pub(super) fn lets_go(&mut self) {
        self.button(BTN_LEFT, false);
        self.settle();
    }

    /// The place that the line in the bar of `title` shows, if one does.
    pub(super) fn line_in(&mut self, title: &str) -> Option<usize> {
        let laid = self.tab_frame(title);
        let bar = laid.tab_bar()?;
        let tabs = bar.drawn();
        bar.shown(&tabs).place
    }

    /// How many boxes of windowd's own lie over the windows: the label and
    /// the four sides of the outline of a tab that is dragged.
    pub(super) fn over(&self) -> usize {
        self.desktop.boxes_over()
    }

    /// Two frames of one program: `Tab 1` and `Tab 2`, and beside it `Tab 3`
    /// alone, with their corners at (50, 50) and (100, 420).
    pub(super) fn two_frames(&mut self) -> Program {
        let program = self.tabbed(3);
        let third = self.window("Tab 3");
        self.desktop.shell_mut().move_tab_out(&third, Some((100, 420).into()));
        let first = self.window("Tab 2");
        self.desktop.shell_mut().windows.move_to(&first, (50, 50).into());
        self.desktop.shell_mut().focus(Some(&first));
        self.desktop.shell_mut().changed.windows = true;
        self.follow_tabs(&program);
        assert_eq!(self.frames(), [vec!["Tab 1", "[Tab 2]"], vec!["[Tab 3]"]]);
        program
    }
}

#[test]
fn a_click_turns_to_a_tab_with_the_keyboard_and_its_cross_and_the_middle_button_close() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.click_bar("Tab 3", TabPart::Tab(0), BTN_LEFT);
    assert_eq!(world.frames(), [["[Tab 1]", "Tab 2", "Tab 3"]]);
    assert_eq!(world.keys_on(&program), Some(0));
    let closed = |world: &mut World| {
        world
            .ask(&program, |client| [0, 1, 2].map(|number| client.tab_told(number).unwrap().closed))
    };
    world.click_bar("Tab 1", TabPart::Close(1), BTN_LEFT);
    assert_eq!(closed(&mut world), [0, 1, 0]);
    world.click_bar("Tab 1", TabPart::Tab(2), BTN_MIDDLE);
    assert_eq!(closed(&mut world), [0, 1, 1]);
    // Neither turned the frame: a program asks about its changes itself.
    assert_eq!(world.frames(), [["[Tab 1]", "Tab 2", "Tab 3"]]);
}

#[test]
fn a_button_that_goes_up_beside_the_part_it_went_down_on_does_nothing() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    for (down, up) in [
        (TabPart::Close(0), TabPart::Close(1)),
        (TabPart::Close(0), TabPart::Tab(0)),
        (TabPart::New, TabPart::Close(2)),
    ] {
        let (x, y) = world.on_bar("Tab 3", down);
        world.moves_to((x, y));
        world.button(BTN_LEFT, true);
        let to = world.on_bar("Tab 3", up);
        world.moves_to(to);
        world.lets_go();
    }
    let told = world.ask(&program, |client| {
        let closed = [0, 1, 2].map(|number| client.tab_told(number).unwrap().closed);
        (closed, client.tabs_told(2).unwrap())
    });
    assert_eq!(told.0, [0; 3]);
    assert!(!told.1.contains(&TabsTold::NewTab));
}

#[test]
fn the_plus_asks_the_program_of_the_tab_that_shows_for_another() {
    let mut world = World::one_screen();
    let program = world.tabbed(2);
    world.ask(&program, |client| client.tabs_told(1)).unwrap();
    world.click_bar("Tab 2", TabPart::New, BTN_LEFT);
    let told = world.ask(&program, |client| [0, 1].map(|at| client.tabs_told(at).unwrap()));
    assert!(told[1].contains(&TabsTold::NewTab) && !told[0].contains(&TabsTold::NewTab));
}

#[test]
fn the_frame_s_close_button_asks_every_tab_to_close() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    let close = {
        let framed = world.tab_frame("Tab 3");
        let rect = framed.layout().button(window_frame::Button::Close);
        (framed.at().x + rect.x + rect.w / 2, framed.at().y + rect.y + rect.h / 2)
    };
    world.click(close.0, close.1);
    world.settle();
    let closed = world
        .ask(&program, |client| [0, 1, 2].map(|number| client.tab_told(number).unwrap().closed));
    assert_eq!(closed, [1; 3]);
}

#[test]
fn a_tab_s_menu_has_the_window_move_out_and_the_others_close() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.click_bar("Tab 3", TabPart::Tab(0), BTN_RIGHT);
    assert!(matches!(world.desktop.window_menu(), Some(Showing::Menu(_, "Tab menu", _))));
    world.clicks("Close the others");
    let closed = world
        .ask(&program, |client| [0, 1, 2].map(|number| client.tab_told(number).unwrap().closed));
    assert_eq!(closed, [0, 1, 1]);
    world.click_bar("Tab 3", TabPart::Tab(0), BTN_RIGHT);
    world.clicks("Move to a new window");
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [vec!["[Tab 1]"], vec!["Tab 2", "[Tab 3]"]]);
    assert_eq!(world.keys_on(&program), Some(0));
}

#[test]
fn the_only_tab_s_menu_says_why_it_cannot_move_out() {
    let mut world = World::one_screen();
    let program = world.program();
    world.open_tab(&program, tab_of(1, Mode::Preferred, ALWAYS, ""));
    world.click_bar("Tab 1", TabPart::Tab(0), BTN_RIGHT);
    let line = world.menu_line("Move to a new window");
    assert!(line.off);
    let Some(Showing::Menu(panel, ..)) = world.desktop.window_menu() else { panic!("no menu") };
    assert!(format!("{:?}", panel.rows().next()).contains("This is the only tab"));
    world.clicks("Move to a new window");
    assert_eq!(world.frames(), [["[Tab 1]"]]);
}

#[test]
fn a_tab_dragged_along_its_bar_goes_where_the_line_shows_and_esc_leaves_it() {
    let mut world = World::one_screen();
    let _program = world.tabbed(3);
    let to = world.on_bar("Tab 3", TabPart::Close(2));
    world.takes_tab("Tab 3", 0, to);
    assert_eq!((world.line_in("Tab 1"), world.over()), (Some(3), 0));
    world.key(KEY_ESC, true);
    world.key(KEY_ESC, false);
    world.settle();
    assert_eq!(
        (world.line_in("Tab 1"), world.frames()),
        (None, vec![vec!["[Tab 1]".to_owned(), "Tab 2".to_owned(), "Tab 3".to_owned(),]])
    );
    world.lets_go();
    world.takes_tab("Tab 1", 0, to);
    world.lets_go();
    assert_eq!(world.frames(), [["Tab 2", "Tab 3", "[Tab 1]"]]);
}

#[test]
fn a_tab_let_go_off_the_bar_is_a_window_there_of_the_old_one_s_size() {
    let mut world = World::one_screen();
    let program = world.tabbed(2);
    let front = world.window("Tab 2");
    world.desktop.shell_mut().windows.move_to(&front, (20, 20).into());
    world.settle();
    let size = world.tab_frame("Tab 2").frame().size;
    let from = world.on_bar("Tab 2", TabPart::Tab(0));
    world.takes_tab("Tab 2", 0, (from.0 + 300, from.1 + 350));
    assert_eq!(world.over(), 5);
    // Nothing changes before it is let go.
    assert_eq!(world.frames(), [["[Tab 1]", "Tab 2"]]);
    world.lets_go();
    world.follow_tabs(&program);
    assert_eq!(
        (world.frames(), world.over()),
        (vec![vec!["[Tab 1]".to_owned()], vec!["[Tab 2]".to_owned(),]], 0)
    );
    let framed = world.tab_frame("Tab 1");
    assert_eq!(framed.frame().size, size);
    let at = framed.at();
    // The title bar is under the pointer.
    let hand: Point<i32, Logical> = (from.0 + 300, from.1 + 350).into();
    let bar = Rectangle::new(at, (size.w, framed.layout().bar_rows()).into());
    assert!(bar.contains(hand), "{at:?}");
    assert_eq!(world.keys_on(&program), Some(0));
    assert_eq!(world.tab_frame("Tab 2").at(), (20, 20).into());
}

#[test]
fn a_tab_let_go_on_another_frame_of_its_group_goes_into_its_bar() {
    let mut world = World::one_screen();
    let program = world.two_frames();
    // A frame with one tab has no bar, and shows one for the line.
    let onto = world.tab_frame("Tab 3").at() + Point::from((60, 10));
    world.takes_tab("Tab 2", 0, (onto.x, onto.y));
    // The label shows under the bar, clear of the line.
    assert_eq!((world.line_in("Tab 3"), world.over()), (Some(0), 1));
    world.moves_to((900, 200));
    assert!(world.tab_frame("Tab 3").tab_bar().is_none());
    world.moves_to((onto.x, onto.y));
    world.lets_go();
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [vec!["[Tab 1]", "Tab 3"], vec!["[Tab 2]"]]);
    assert_eq!(world.keys_on(&program), Some(0));
}

#[test]
fn a_tab_goes_into_no_frame_of_another_program_nor_a_private_one() {
    let mut world = World::one_screen();
    let program = world.tabbed(2);
    let other = world.program();
    world.open_tab(&other, tab_of(7, Mode::Preferred, ALWAYS | MAKES_TABS, ""));
    let theirs = world.window("Tab 7");
    world.desktop.shell_mut().windows.move_to(&theirs, (500, 300).into());
    let ours = world.window("Tab 2");
    world.desktop.shell_mut().windows.move_to(&ours, (20, 20).into());
    world.desktop.shell_mut().focus(Some(&ours));
    world.settle();
    let onto = world.on_bar("Tab 7", TabPart::Tab(0));
    world.takes_tab("Tab 2", 0, onto);
    assert_eq!((world.line_in("Tab 7"), world.over()), (None, 5));
    world.lets_go();
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["[Tab 1]"], ["[Tab 2]"], ["[Tab 7]"]]);
    let private = tab_of(8, Mode::Preferred, ALWAYS | MAKES_TABS, "");
    world.open_tab(&program, TabOf { private: true, ..private });
    let hidden = world.window("Tab 8");
    world.desktop.shell_mut().windows.move_to(&hidden, (400, 600).into());
    let ours = world.window("Tab 2");
    world.desktop.shell_mut().merge_tabs(&ours);
    world.follow_tabs(&program);
    let onto = world.on_bar("Tab 8", TabPart::Tab(0));
    world.takes_tab("Tab 2", 0, onto);
    assert_eq!((world.line_in("Tab 8"), world.over()), (None, 5));
    world.lets_go();
    assert_eq!(world.frames().len(), 4);
}

#[test]
fn the_only_tab_of_a_frame_moves_the_window() {
    let mut world = World::one_screen();
    let program = world.program();
    world.open_tab(&program, tab_of(1, Mode::Preferred, ALWAYS, ""));
    let window = world.window("Tab 1");
    world.desktop.shell_mut().windows.move_to(&window, (100, 100).into());
    world.settle();
    let from = world.on_bar("Tab 1", TabPart::Tab(0));
    world.takes_tab("Tab 1", 0, (from.0 + 80, from.1 + 50));
    world.lets_go();
    assert_eq!(world.tab_frame("Tab 1").at(), (180, 150).into());
}

#[test]
fn a_drag_ends_where_the_program_of_the_tab_does_or_its_window_goes() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.takes_tab("Tab 3", 0, (900, 700));
    assert_eq!(world.over(), 5);
    world.ask(&program, |client| client.end_tab(0)).unwrap();
    world.settle();
    assert_eq!(world.over(), 0);
    world.lets_go();
    assert_eq!(world.frames().len(), 1);
    // With two left, one that goes leaves the other nothing to part from.
    let shows = world.seen()[0].clone();
    world.takes_tab(&shows, 0, (900, 700));
    assert_eq!(world.over(), 5);
    program.ends(&mut world);
    assert_eq!((world.over(), world.frames().len()), (0, 0));
    world.lets_go();
    // The next program's windows are as ever.
    let next = world.program();
    world.open_tab(&next, tab(5));
    assert_eq!(world.frames(), [["[Tab 5]"]]);
}

#[test]
fn the_wheel_and_the_arrows_scroll_a_bar_that_is_full() {
    let mut world = World::one_screen();
    let _program = world.tabbed(20);
    let first = |world: &mut World| world.tab_frame("Tab 20").layout().tabs.unwrap().row().first;
    // It scrolled to the tab that opened last.
    let last = first(&mut world);
    assert!(last > 0);
    world.click_bar("Tab 20", TabPart::Earlier, BTN_LEFT);
    let paged = first(&mut world);
    assert!(paged < last);
    let (x, y) = world.on_bar("Tab 20", TabPart::Tab(paged));
    world.point(x, y);
    let now = world.now();
    world.desktop.wheel(now, 120, 0);
    world.settle();
    assert_eq!(first(&mut world), paged - 1);
    for _ in 0..30 {
        let now = world.now();
        world.desktop.wheel(now, 120, 0);
    }
    world.settle();
    assert_eq!(first(&mut world), 0);
}

#[test]
fn a_tab_tells_its_title_in_a_tip_and_the_bar_runs_from_the_right_where_the_person_reads_so() {
    let mut world = World::one_screen();
    let program = world.tabbed(2);
    let (x, y) = world.on_bar("Tab 2", TabPart::Tab(0));
    world.point(x, y);
    world.passes(600);
    assert!(world.desktop.tip_shows());
    let x_of = |world: &mut World, tab| world.on_bar("Tab 2", TabPart::Tab(tab)).0;
    assert!(x_of(&mut world, 0) < x_of(&mut world, 1));
    let locale = Locale { languages: vec!["ar".into()], ..Locale::default() };
    let settings = Settings { locale, ..Settings::default() };
    world.desktop.set(&settings).unwrap();
    world.follow_tabs(&program);
    assert!(x_of(&mut world, 0) > x_of(&mut world, 1));
}

#[test]
fn the_only_tab_goes_back_among_the_tabs_of_another_frame_it_is_let_go_on() {
    let mut world = World::one_screen();
    let program = world.program();
    for seed in 1..=3 {
        let of = tab_of(seed, Mode::Preferred, ALWAYS, "");
        world.open_tab(&program, TabOf { size: (640, 300), ..of });
    }
    let third = world.window("Tab 3");
    world.desktop.shell_mut().move_tab_out(&third, Some((100, 420).into()));
    let second = world.window("Tab 2");
    world.desktop.shell_mut().windows.move_to(&second, (300, 50).into());
    world.follow_tabs(&program);
    let from = world.on_bar("Tab 3", TabPart::Tab(0));
    let to = world.on_bar("Tab 2", TabPart::Tab(0));
    world.takes_tab("Tab 3", 0, (from.0 + 40, from.1 - 60));
    assert_eq!((world.tab_frame("Tab 3").at(), world.over()), ((140, 360).into(), 0));
    // The bar it is over shows the line, above the window that is moved.
    world.moves_to((to.0 - 20, to.1));
    assert_eq!((world.line_in("Tab 2"), world.over()), (Some(0), 1));
    assert_eq!(world.seen(), ["Tab 2", "Tab 3"]);
    assert_eq!(world.tab_frame("Tab 3").at(), (140, 360).into());
    // Off it again, the window follows as before.
    world.moves_to((from.0, from.1));
    assert_eq!((world.line_in("Tab 2"), world.over()), (None, 0));
    assert_eq!(
        (world.seen()[0].as_str(), world.tab_frame("Tab 3").at()),
        ("Tab 3", (100, 420).into())
    );
    world.moves_to((to.0 - 20, to.1));
    world.key(KEY_ESC, true);
    world.key(KEY_ESC, false);
    world.lets_go();
    assert_eq!(world.frames().len(), 2);
    world.takes_tab("Tab 3", 0, (to.0 + 20, to.1));
    world.lets_go();
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["Tab 1", "[Tab 3]", "Tab 2"]]);
    assert_eq!((world.keys_on(&program), world.over()), (Some(2), 0));
}
