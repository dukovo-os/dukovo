// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows of one program as tabs of one frame (ADR 1357): which go
//! together, which shows, what the frame does for all of them, and what a
//! program that means ill cannot have.

use display_pattern::pattern;
use smithay::desktop::Window;
use window_protocols::client::{Among, TabsTold};
use window_protocols::tabs::Mode;
use window_protocols::tabs::object::{ALWAYS, MAKES_TABS};
use window_test::{Client, TabOf};

use super::kept::{file, world_on};
use super::{Program, World};
use crate::windows::Framed;
use crate::windows::zones::{Fills, Side, Zone};

/// A window that opens as a tab with the pattern of `seed`, and has the
/// title of that number.
pub(super) fn tab(seed: u32) -> TabOf {
    TabOf { title: format!("Tab {seed}"), seed, ..TabOf::default() }
}

/// One of the group `name`.
pub(super) fn tab_of(seed: u32, mode: Mode, flags: u32, name: &str) -> TabOf {
    TabOf { group: Some((mode, flags, name.to_owned())), ..tab(seed) }
}

impl World {
    /// Has `program` open the window `of`. Returns its number.
    pub(super) fn open_tab(&mut self, program: &Program, of: TabOf) -> usize {
        let number = self.ask(program, move |client| client.open_tab(&of)).unwrap();
        self.follow_tabs(program);
        number
    }

    /// Has `program` draw its windows as they are asked to be by now.
    pub(super) fn follow_tabs(&mut self, program: &Program) {
        self.settle();
        self.ask(program, Client::follow_tabs).unwrap();
        self.settle();
    }

    /// Has `program` do `job`, and the desktop what it asks.
    pub(super) fn tells(
        &mut self,
        program: &Program,
        job: impl FnOnce(&mut Client) + Send + 'static,
    ) {
        self.ask(program, |client| {
            job(client);
            client.caught_up().unwrap();
        });
        self.settle();
    }

    /// A program whose windows with the seeds 1 to `count` are the tabs of
    /// one frame, of which the last shows.
    pub(super) fn tabbed(&mut self, count: u32) -> Program {
        let program = self.program();
        // From this version on a window is told that nobody can see it.
        self.ask(&program, |client| client.speak_xdg_shell_of(6)).unwrap();
        for seed in 1..=count {
            let of = tab_of(seed, Mode::Preferred, MAKES_TABS, "");
            self.open_tab(&program, TabOf { size: (640, 300), ..of });
        }
        assert_eq!(self.frames().last().map(Vec::len), Some(count as usize));
        program
    }

    pub(super) fn window(&mut self, title: &str) -> Window {
        self.tab_frame(title).window.clone()
    }

    /// The window titled `title` with its frame.
    pub(super) fn tab_frame(&mut self, title: &str) -> &Framed {
        let mut opened = self.desktop.shell_mut().windows.opened().iter();
        opened.find(|framed| framed.title() == title).expect("no window of that title")
    }

    /// The titles of the tabs of each frame, the frame that opened first
    /// first, with the one that shows in brackets.
    pub(super) fn frames(&mut self) -> Vec<Vec<String>> {
        let windows = &self.desktop.shell_mut().windows;
        let title = |window: &Window| windows.framed(window).unwrap().title().to_owned();
        let mut frames: Vec<Vec<String>> = Vec::new();
        for framed in windows.opened() {
            let front = windows.front_tab(&framed.window);
            let shown = |tab: &Window| {
                if tab == front { format!("[{}]", title(tab)) } else { title(tab) }
            };
            let tabs: Vec<String> = windows.tabs_of(&framed.window).iter().map(shown).collect();
            if !frames.contains(&tabs) {
                frames.push(tabs);
            }
        }
        frames
    }

    /// The titles of the windows that lie on the screens, from the front.
    pub(super) fn seen(&mut self) -> Vec<String> {
        self.desktop.shell_mut().windows.stacked().map(|framed| framed.title().to_owned()).collect()
    }

    /// Fails unless the pattern of `seed` shows in the frame that shows
    /// `title`.
    fn shows_tab(&mut self, title: &str, seed: u32) {
        let at = self.tab_frame(title).surface_at();
        let (x, y) = (at.x as u32 + 40, at.y as u32 + 60);
        assert_eq!(self.colour(x, y), pattern::colour(seed, 40, 60), "{title}");
    }

    pub(super) fn keys_on(&mut self, program: &Program) -> Option<usize> {
        self.ask(program, Client::keyboard_on_tab).unwrap()
    }
}

#[test]
fn a_window_that_prefers_it_opens_as_a_tab_and_only_it_shows_has_the_keys_and_is_seen() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    assert_eq!(world.frames(), [["Tab 1", "Tab 2", "[Tab 3]"]]);
    assert_eq!(world.seen(), ["Tab 3"]);
    world.shows_tab("Tab 3", 3);
    assert_eq!(world.keys_on(&program), Some(2));
    let told = world.ask(&program, |client| {
        [0, 1, 2].map(|number| client.tab_told(number).map(|told| (told.active, told.suspended)))
    });
    let told: Vec<(bool, bool)> = told.into_iter().map(Result::unwrap).collect();
    assert_eq!(told, [(false, true), (false, true), (true, false)]);
    let among = world.ask(&program, |client| client.tabs_told(0)).unwrap();
    assert_eq!(among.last(), Some(&TabsTold::Tabs(Among { place: 0, count: 3, others: 0 })));
}

#[test]
fn a_window_opens_alone_where_its_program_leaves_it_to_the_person_or_says_never() {
    let mut world = World::one_screen();
    let program = world.program();
    for (seed, mode) in [(1, Mode::Automatic), (2, Mode::Automatic), (3, Mode::Never)] {
        world.open_tab(&program, tab_of(seed, mode, 0, ""));
    }
    assert_eq!(world.frames(), [["[Tab 1]"], ["[Tab 2]"], ["[Tab 3]"]]);
    // Beside a window that its program names it is a tab all the same, after
    // that one and those opened beside it, but for a window that is to be alone.
    let beside = TabOf { beside: Some(0), ..tab_of(4, Mode::Automatic, 0, "") };
    world.open_tab(&program, beside);
    let beside = TabOf { beside: Some(0), ..tab_of(5, Mode::Automatic, 0, "") };
    world.open_tab(&program, beside);
    let beside = TabOf { beside: Some(0), ..tab_of(6, Mode::Never, 0, "") };
    world.open_tab(&program, beside);
    let frames = world.frames();
    assert_eq!(frames[0], ["Tab 1", "Tab 4", "[Tab 5]"]);
    assert_eq!(frames.last().unwrap(), &["[Tab 6]"]);
}

#[test]
fn windows_of_another_program_app_group_or_privacy_never_share_a_frame() {
    let mut world = World::one_screen();
    let one = world.tabbed(1);
    let other = world.program();
    world.open_tab(&other, tab(2));
    assert_eq!(world.frames(), [["[Tab 1]"], ["[Tab 2]"]]);
    let of_app = TabOf { app: "org.example.other".to_owned(), ..tab(3) };
    world.open_tab(&one, TabOf { beside: Some(0), ..of_app });
    world.open_tab(&one, TabOf { beside: Some(0), ..tab_of(4, Mode::Preferred, 0, "notes") });
    world.open_tab(&one, TabOf { beside: Some(0), private: true, ..tab(5) });
    assert_eq!(world.frames().len(), 5);
    // Two private ones do.
    world.open_tab(&one, TabOf { private: true, ..tab(6) });
    assert_eq!(world.frames().last().unwrap(), &["Tab 5", "[Tab 6]"]);
    // Merging gathers those that go together alone.
    world.tells(&one, |client| client.tabs_object(0).unwrap().merge_all().unwrap());
    world.settle();
    assert_eq!(world.frames().len(), 5);
}

#[test]
fn a_tab_that_turns_private_or_says_another_group_leaves_the_frame_at_once() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.ask(&program, |client| {
        client.tab_hints(1, true, false).unwrap();
        client.commit_tab(1).unwrap();
    });
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [vec!["Tab 1", "[Tab 3]"], vec!["[Tab 2]"]]);
    world.tells(&program, |client| {
        let tabs = client.tabs_object(2).unwrap();
        tabs.set_group(Mode::Preferred, 0, "other").unwrap();
    });
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["[Tab 1]"], ["[Tab 2]"], ["[Tab 3]"]]);
    world.shows_tab("Tab 3", 3);
}

#[test]
fn a_tab_that_says_it_is_of_another_app_leaves_the_frame_at_once() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.tells(&program, |client| client.tab_app(1, "org.dukovo.other").unwrap());
    assert_eq!(world.frames(), [vec!["Tab 1", "[Tab 3]"], vec!["[Tab 2]"]]);
}

#[test]
fn a_program_turns_its_frame_round_and_back() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.tells(&program, |client| client.tabs_object(0).unwrap().show_next().unwrap());
    world.settle();
    assert_eq!(world.frames(), [["[Tab 1]", "Tab 2", "Tab 3"]]);
    world.shows_tab("Tab 1", 1);
    assert_eq!(world.keys_on(&program), Some(0));
    world.tells(&program, |client| {
        let tabs = client.tabs_object(0).unwrap();
        tabs.show_previous().unwrap();
        tabs.show_previous().unwrap();
    });
    world.settle();
    assert_eq!(world.frames(), [["Tab 1", "[Tab 2]", "Tab 3"]]);
    assert_eq!(world.keys_on(&program), Some(1));
}

#[test]
fn a_frame_turned_by_a_program_the_person_does_not_work_in_leaves_the_keyboard() {
    let mut world = World::one_screen();
    let tabs = world.tabbed(2);
    let other = world.program();
    world.show(&other, (200, 100), 9);
    world.tells(&tabs, |client| client.tabs_object(0).unwrap().show_next().unwrap());
    world.settle();
    assert_eq!(world.frames()[0], ["[Tab 1]", "Tab 2"]);
    assert_eq!(world.keys_on(&tabs), None);
    // It stays under the window that lay over it.
    assert_eq!(world.seen(), ["window-test", "Tab 1"]);
}

#[test]
fn the_tab_after_the_one_that_closes_shows_in_its_place_with_the_keyboard() {
    let mut world = World::one_screen();
    let other = world.program();
    world.show(&other, (200, 100), 9);
    let program = world.tabbed(3);
    let at = world.tab_frame("Tab 3").at();
    world.tells(&program, |client| client.tabs_object(0).unwrap().show_previous().unwrap());
    world.settle();
    world.ask(&program, |client| client.end_tab(1)).unwrap();
    world.settle();
    assert_eq!(world.frames().last().unwrap(), &["Tab 1", "[Tab 3]"]);
    assert_eq!((world.tab_frame("Tab 3").at(), world.keys_on(&program)), (at, Some(2)));
    world.shows_tab("Tab 3", 3);
    // The last of the row gives way to the one before it, and one behind
    // goes from the row alone.
    world.ask(&program, |client| client.end_tab(2)).unwrap();
    world.settle();
    assert_eq!((world.seen()[0].as_str(), world.keys_on(&program)), ("Tab 1", Some(0)));
    world.ask(&program, |client| client.end_tab(0)).unwrap();
    world.settle();
    assert_eq!(world.seen(), ["window-test"]);
}

#[test]
fn what_is_done_to_the_frame_is_done_to_every_tab_and_a_turn_asks_for_nothing_more() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    let front = world.window("Tab 3");
    world.desktop.shell_mut().windows.fill(&front, Fills::All);
    world.desktop.shell_mut().changed.windows = true;
    world.follow_tabs(&program);
    let told = |world: &mut World, number: usize| {
        let told = world.ask(&program, move |client| client.tab_told(number)).unwrap();
        (told.maximized, told.size)
    };
    let filled = told(&mut world, 2);
    assert!(filled.0);
    assert_eq!((told(&mut world, 0), told(&mut world, 1)), (filled, filled));
    let first = world.window("Tab 1");
    world.desktop.shell_mut().focus(Some(&first));
    world.settle();
    world.shows_tab("Tab 1", 1);
    let work = world.desktop.shell_mut().windows.work_at((500.0, 300.0).into());
    assert_eq!(world.tab_frame("Tab 1").frame(), work);
    // Restored from the tab in front, all are as they were.
    world.desktop.shell_mut().windows.fill(&first, Fills::Nothing);
    world.desktop.shell_mut().changed.windows = true;
    world.follow_tabs(&program);
    for number in 0..3 {
        assert!(!told(&mut world, number).0);
    }
    let mut stands = |title| {
        let framed = world.tab_frame(title);
        (framed.frame(), framed.fills(), framed.desk(), framed.minimized())
    };
    assert_eq!((stands("Tab 2"), stands("Tab 3")), (stands("Tab 1"), stands("Tab 1")));
}

#[test]
fn a_frame_minimizes_with_all_its_tabs_and_a_tab_that_is_gone_to_brings_it_back() {
    let mut world = World::one_screen();
    let program = world.tabbed(2);
    let front = world.window("Tab 2");
    world.desktop.shell_mut().minimize(&front);
    world.settle();
    assert!(world.seen().is_empty());
    let behind = world.window("Tab 1");
    assert!(world.tab_frame("Tab 1").minimized());
    world.desktop.shell_mut().go_to(&behind);
    world.settle();
    assert_eq!(world.seen(), ["Tab 1"]);
    assert_eq!(world.frames(), [["[Tab 1]", "Tab 2"]]);
    assert_eq!(world.keys_on(&program), Some(0));
}

#[test]
fn a_tab_moves_out_to_a_frame_of_the_same_size_and_all_are_gathered_again() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    let size = world.tab_frame("Tab 3").frame().size;
    world.tells(&program, |client| client.tabs_object(0).unwrap().move_out().unwrap());
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [vec!["[Tab 1]"], vec!["Tab 2", "[Tab 3]"]]);
    assert_eq!(world.tab_frame("Tab 1").frame().size, size);
    // The only window of a frame has one of its own already.
    world.tells(&program, |client| client.tabs_object(0).unwrap().move_out().unwrap());
    world.settle();
    assert_eq!(world.frames().len(), 2);
    let told = world.ask(&program, |client| client.tabs_told(0)).unwrap();
    assert_eq!(told.last(), Some(&TabsTold::Tabs(Among { place: 0, count: 1, others: 2 })));
    world.tells(&program, |client| client.tabs_object(0).unwrap().merge_all().unwrap());
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["[Tab 1]", "Tab 2", "Tab 3"]]);
}

#[test]
fn a_tab_that_moves_out_stays_on_the_screen_whole() {
    let mut world = World::one_screen();
    let _program = world.tabbed(2);
    let (one, two) = (world.window("Tab 1"), world.window("Tab 2"));
    let began = world.tab_frame("Tab 1").frame().loc;
    // Each time the other one goes a step on from where the last came to.
    for turn in 0..60 {
        let (stays, goes) = if turn % 2 == 0 { (&one, &two) } else { (&two, &one) };
        let shell = world.desktop.shell_mut();
        shell.tab_in(goes, stays, None);
        shell.move_tab_out(goes, None);
        world.settle();
    }
    let screen = world.desktop.shell_mut().windows.screen_at((0.0, 0.0).into());
    for title in ["Tab 1", "Tab 2"] {
        let frame = world.tab_frame(title).frame();
        assert!(frame.loc.x > began.x && frame.loc.y > began.y, "{frame:?}");
        assert!(screen.contains_rect(frame), "{title} is at {frame:?}");
    }
}

#[test]
fn a_bar_shows_for_one_tab_where_the_program_has_it_and_else_for_two() {
    let mut world = World::one_screen();
    let program = world.program();
    world.open_tab(&program, tab_of(1, Mode::Preferred, 0, "plain"));
    world.open_tab(&program, tab_of(2, Mode::Preferred, ALWAYS, "always"));
    let bar = |world: &mut World, title: &str| {
        world.tab_frame(title).tab_bar().map(|bar| bar.tabs().len())
    };
    assert_eq!((bar(&mut world, "Tab 1"), bar(&mut world, "Tab 2")), (None, Some(1)));
    world.open_tab(&program, tab_of(3, Mode::Preferred, 0, "plain"));
    assert_eq!((bar(&mut world, "Tab 3"), bar(&mut world, "Tab 1")), (Some(2), None));
}

#[test]
fn a_loop_of_requests_turns_the_frame_once_and_leaves_it_whole() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    world.tells(&program, |client| {
        for _ in 0..3001 {
            client.tabs_object(1).unwrap().show_next().unwrap();
        }
    });
    world.settle();
    // Two on from the third: 3001 is 1 more than a whole number of rounds.
    assert_eq!(world.frames(), [["[Tab 1]", "Tab 2", "Tab 3"]]);
    world.tells(&program, |client| {
        for number in (0..3).cycle().take(3000) {
            let tabs = client.tabs_object(number).unwrap();
            tabs.move_out().unwrap();
            tabs.merge_all().unwrap();
        }
    });
    world.follow_tabs(&program);
    assert_eq!(world.frames().len(), 1);
    assert_eq!(world.seen().len(), 1);
}

#[test]
fn a_mode_or_a_name_the_protocol_does_not_have_ends_the_program_alone() {
    let mut world = World::one_screen();
    let good = world.tabbed(2);
    for (mode, flags, length) in [(3, 0, 1), (2, 4, 1), (2, 0, 129)] {
        let bad = world.program();
        world.open_tab(&bad, tab(8));
        let ended = world.ask(&bad, move |client| {
            let tabs = client.tabs_object(0).unwrap();
            tabs.set_group_numbered(mode, flags, &"n".repeat(length)).unwrap();
            client.caught_up().is_err()
        });
        assert!(ended, "{mode} {flags} {length}");
        world.settle();
    }
    assert_eq!(world.frames(), [["Tab 1", "[Tab 2]"]]);
    world.shows_tab("Tab 2", 2);
    assert_eq!(world.keys_on(&good), Some(1));
}

#[test]
fn a_program_that_ends_takes_its_frame_with_all_its_tabs() {
    let mut world = World::one_screen();
    let other = world.program();
    world.show(&other, (200, 100), 9);
    let program = world.tabbed(4);
    program.ends(&mut world);
    assert_eq!(world.seen(), ["window-test"]);
    assert_eq!(world.frames(), [["[window-test]"]]);
}

#[test]
fn a_frame_takes_no_more_than_a_hundred_tabs() {
    let mut world = World::one_screen();
    let program = world.program();
    world.ask(&program, |client| {
        for seed in 1..=101 {
            client.open_tab(&tab(seed)).unwrap();
        }
    });
    world.follow_tabs(&program);
    let mut counts: Vec<usize> = world.frames().iter().map(Vec::len).collect();
    counts.sort_unstable();
    assert_eq!(counts, [1, 100]);
}

/// A tab the window server knows again by the name of its title.
fn named(seed: u32) -> TabOf {
    TabOf { name: Some(format!("window {seed}")), ..tab_of(seed, Mode::Preferred, 0, "") }
}

#[test]
fn the_tabs_of_a_frame_are_put_back_in_their_order_with_the_one_that_showed() {
    let file = file("tabs");
    let mut world = world_on(&file, &[Some((1024, 768))]);
    let program = world.program();
    for seed in 1..=3 {
        world.open_tab(&program, named(seed));
    }
    let first = world.window("Tab 1");
    world.desktop.shell_mut().windows.reorder_tab(&first, 3);
    let second = world.window("Tab 2");
    world.desktop.shell_mut().focus(Some(&second));
    world.settle();
    assert_eq!(world.frames(), [["[Tab 2]", "Tab 3", "Tab 1"]]);
    world.passes(1200);
    drop(program);
    drop(world);
    // The program opens them again in the order it likes.
    let mut world = world_on(&file, &[Some((1024, 768))]);
    let program = world.program();
    for seed in [3, 1, 2] {
        world.open_tab(&program, named(seed));
    }
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["[Tab 2]", "Tab 3", "Tab 1"]]);
    drop(world);
    let mut world = world_on(&file, &[Some((1024, 768))]);
    let program = world.program();
    for seed in [3, 1, 2] {
        world.open_tab(&program, TabOf { group: None, ..named(seed) });
        world.settle();
    }
    // A program that does not say that they go together has them apart.
    assert_eq!(world.frames().len(), 3);
    std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
}

#[test]
fn a_tab_that_closed_alone_comes_back_to_its_place_in_its_frame() {
    let mut world = World::one_screen();
    let program = world.program();
    for seed in 1..=3 {
        world.open_tab(&program, named(seed));
    }
    world.tells(&program, |client| client.end_tab(0).unwrap());
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["Tab 2", "[Tab 3]"]]);
    world.open_tab(&program, named(1));
    let frames = world.frames();
    assert_eq!(frames[0].len(), 3, "{frames:?}");
    assert!(frames[0][0].contains("Tab 1"), "{frames:?}");
}

#[test]
fn no_program_has_a_tab_come_up_over_the_window_the_person_works_in() {
    let mut world = World::one_screen();
    let program = world.tabbed(4);
    let other = world.program();
    world.open_tab(&other, tab_of(9, Mode::Automatic, 0, ""));
    let theirs = world.window("Tab 9");
    world.desktop.shell_mut().keep_above(&theirs, true);
    world.tells(&program, |client| client.tabs_object(0).unwrap().move_out().unwrap());
    world.follow_tabs(&program);
    assert_eq!(world.seen(), ["Tab 9", "Tab 1", "Tab 4"]);
    // Nor by one that goes no longer with the others.
    world.tells(&program, |client| {
        client.tab_hints(1, true, false).unwrap();
        client.commit_tab(1).unwrap();
    });
    world.follow_tabs(&program);
    assert_eq!(world.seen(), ["Tab 9", "Tab 2", "Tab 1", "Tab 4"]);
    assert_eq!(world.keys_on(&other), Some(0));
    // One of a minimized frame stays so.
    let fourth = world.window("Tab 4");
    world.desktop.shell_mut().minimize(&fourth);
    world.tells(&program, |client| client.tabs_object(2).unwrap().move_out().unwrap());
    world.follow_tabs(&program);
    assert_eq!(world.seen(), ["Tab 9", "Tab 2", "Tab 1"]);
}

#[test]
fn windows_that_show_are_not_gathered_into_a_frame_nobody_sees() {
    let mut world = World::one_screen();
    let program = world.program();
    for seed in 1..=3 {
        world.open_tab(&program, tab_of(seed, Mode::Automatic, 0, ""));
    }
    let other = world.program();
    world.open_tab(&other, tab_of(9, Mode::Automatic, 0, ""));
    let gathers = |world: &mut World| {
        world.tells(&program, |client| client.tabs_object(0).unwrap().merge_all().unwrap());
        world.follow_tabs(&program);
    };
    let first = world.window("Tab 1");
    world.desktop.shell_mut().minimize(&first);
    gathers(&mut world);
    assert_eq!(world.frames(), [vec!["[Tab 1]", "Tab 2", "Tab 3"], vec!["[Tab 9]"]]);
    assert_eq!(world.seen(), ["Tab 9", "Tab 1"]);
    assert_eq!(world.keys_on(&other), Some(0));
    // Where none shows, none comes to.
    let second = world.window("Tab 2");
    world.desktop.shell_mut().move_tab_out(&second, None);
    for title in ["Tab 1", "Tab 2"] {
        let window = world.window(title);
        world.desktop.shell_mut().minimize(&window);
    }
    gathers(&mut world);
    assert_eq!(world.frames()[0], ["[Tab 1]", "Tab 3", "Tab 2"]);
    assert_eq!(world.seen(), ["Tab 9"]);
}

#[test]
fn a_window_that_could_not_open_beside_another_does_not_join_it_later() {
    let mut world = World::one_screen();
    let program = world.program();
    world.open_tab(&program, tab_of(1, Mode::Automatic, 0, ""));
    let of = tab_of(2, Mode::Automatic, 0, "");
    world.open_tab(&program, TabOf { private: true, beside: Some(0), ..of });
    world.tells(&program, |client| {
        client.tab_hints(1, false, false).unwrap();
        client.commit_tab(1).unwrap();
    });
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["[Tab 1]"], ["[Tab 2]"]]);
    // Asked again, it does.
    world.tells(&program, |client| client.tab_beside(1, 0).unwrap());
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [["Tab 1", "[Tab 2]"]]);
}

#[test]
fn a_modal_dialog_goes_behind_with_its_tab_and_has_the_keyboard_as_that_shows_again() {
    let mut world = World::one_screen();
    let program = world.tabbed(2);
    let dialog = TabOf { title: "Ask".into(), dialog_of: Some(1), size: (200, 100), ..tab(5) };
    world.open_tab(&program, dialog);
    assert_eq!(
        (world.seen(), world.keys_on(&program)),
        (vec!["Ask".into(), "Tab 2".into()], Some(2))
    );
    world.tells(&program, |client| client.tabs_object(1).unwrap().show_next().unwrap());
    assert_eq!((world.seen(), world.keys_on(&program)), (vec!["Tab 1".into()], Some(0)));
    world.tells(&program, |client| client.tabs_object(0).unwrap().show_next().unwrap());
    assert_eq!(
        (world.seen(), world.keys_on(&program)),
        (vec!["Ask".into(), "Tab 2".into()], Some(2))
    );
    world.tells(&program, |client| client.tabs_object(1).unwrap().move_out().unwrap());
    world.follow_tabs(&program);
    assert_eq!(world.seen(), ["Ask", "Tab 2", "Tab 1"]);
    assert_eq!(world.keys_on(&program), Some(2));
}

#[test]
fn a_frame_put_back_in_a_group_of_snapped_windows_is_one_of_its_windows() {
    let file = file("tabs-group");
    let mut world = world_on(&file, &[Some((1024, 768))]);
    let program = world.program();
    let of = |seed| match seed {
        4 => TabOf { group: None, ..named(4) },
        _ => named(seed),
    };
    for seed in 1..=4 {
        world.open_tab(&program, of(seed));
    }
    for (title, side) in [("Tab 3", Side::Left), ("Tab 4", Side::Right)] {
        let window = world.window(title);
        let shell = world.desktop.shell_mut();
        shell.focus(Some(&window));
        shell.windows.fill(&window, Fills::Zone(Zone::Half(side)));
        shell.changed.windows = true;
        world.follow_tabs(&program);
    }
    let group = |world: &mut World, title| {
        let window = world.window(title);
        world.desktop.shell_mut().windows.group_of(&window)
    };
    assert_ne!(group(&mut world, "Tab 3"), 0);
    world.passes(1200);
    drop(program);
    drop(world);
    let mut world = world_on(&file, &[Some((1024, 768))]);
    let program = world.program();
    for seed in 1..=4 {
        world.open_tab(&program, of(seed));
    }
    world.follow_tabs(&program);
    assert_eq!(world.frames(), [vec!["Tab 1", "Tab 2", "[Tab 3]"], vec!["[Tab 4]"]]);
    assert_ne!(group(&mut world, "Tab 3"), 0);
    assert_eq!(group(&mut world, "Tab 3"), group(&mut world, "Tab 4"));
    // The frame alone is no group.
    world.tells(&program, |client| client.end_tab(3).unwrap());
    assert_eq!(group(&mut world, "Tab 3"), 0);
    std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
}
