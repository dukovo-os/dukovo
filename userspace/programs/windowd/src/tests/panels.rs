// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd's panels (`dukovo_shell_surface_v1`, ADR 1202): when one
//! shows and where, what it is told, and what ends a desktopd that
//! breaks the protocol. What is over and under a panel, the keyboard,
//! the popups, what a panel keeps free of windows, one that slides away and
//! the pictures behind the windows have files of their own.

mod any;
mod carried;
mod corners;
mod driven;
mod hiding;
mod keyboard;
mod layers;
mod pictures;
mod popups;
mod private;
mod reach;
mod scenes;
mod seen;
mod spoken;
mod swiped;
mod switched;
mod tabs;
mod thumbnails;
mod wheel;
mod work_area;

use std::os::unix::net::UnixStream;

use display_pattern::pattern;
use window_protocols::shell::edge::{BOTTOM, LEFT, RIGHT, TOP};
use window_protocols::shell::surface;
use window_test::Client;
use window_test::panels::{Ink, Layer, Lies, PanelTold};

use super::screens::{pixel, set};
use super::{PERSON, Program, World, middle};
use crate::clients::{Kind, Serves, Who};
use crate::screens::BACKGROUND;

/// A taskbar of 48 rows at the bottom of a screen, which it keeps free of
/// windows.
const TASKBAR: Lies =
    Lies { size: (0, 48), edges: BOTTOM | LEFT | RIGHT, margin: [0; 4], reserve: 48 };

/// A panel of `size` in the corner at the top and the left.
const fn corner(size: (u32, u32)) -> Lies {
    Lies { size, edges: TOP | LEFT, margin: [0; 4], reserve: 0 }
}

/// desktopd, as a test program speaks for it.
struct Desk {
    program: Program,
}

impl Desk {
    /// desktopd as windowd starts it, with its manager bound.
    fn on(world: &mut World) -> Desk {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let who = Who { user: PERSON, process: 0, kind: Kind::Own };
        world.desktop.take_in_started(ours, who, Serves::Desktop).unwrap();
        let desk = Desk { program: Program::on(theirs) };
        desk.does(world, Client::be_the_desktop);
        desk
    }

    /// Has it do `job`, which breaks nothing, and waits for what the
    /// desktop shows then.
    fn does<T: Send + 'static>(
        &self,
        world: &mut World,
        job: impl FnOnce(&mut Client) -> Result<T, String> + Send + 'static,
    ) -> T {
        let done = world.ask(&self.program, job).unwrap();
        world.settle();
        done
    }

    /// Shows a panel of the first screen, and returns its number.
    fn shows(&self, world: &mut World, layer: Layer, lies: Lies, ink: Ink) -> usize {
        self.does(world, move |client| client.show_panel(0, layer, lies, ink))
    }

    /// What the panel `number` was told since this was last asked.
    fn told(&self, world: &mut World, number: usize) -> Vec<PanelTold> {
        world.settle();
        world.ask(&self.program, move |client| client.panel_told(number)).unwrap()
    }

    /// Ends the program, as when desktopd ended.
    fn ends(self, world: &mut World) {
        self.program.ends(world);
    }
}

/// Why the desktop ends a desktopd that does `job`, which has a window.
fn wrong(
    world: &mut World,
    job: impl FnOnce(&mut Client) -> Result<(), String> + Send + 'static,
) -> String {
    let desk = Desk::on(world);
    let why = world.ask(&desk.program, job).unwrap_err();
    desk.ends(world);
    why
}

/// Fails unless `why` is the error `code` of an object of `interface`.
fn is_error(why: &str, interface: &str, code: u32) {
    let error = format!("Protocol error {code} on object {interface}@");
    assert!(why.contains(&error), "{why}");
}

const MANAGER: &str = "dukovo_shell_manager_v1";
const SURFACE: &str = "dukovo_shell_surface_v1";

#[test]
fn a_panel_that_never_commits_is_nothing() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = desk.does(&mut world, |client| client.make_panel(0, Layer::Panel, TASKBAR));
    assert_eq!(desk.told(&mut world, panel), []);
    assert_eq!(world.colour(500, 760), BACKGROUND);
    // Nothing is kept free for it: a window is in the screen's middle.
    let program = world.program();
    world.show(&program, (320, 200), 5);
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(5, 0, 0));
}

#[test]
fn a_panel_is_told_its_size_after_its_first_commit_and_each_time_that_changes() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = desk.does(&mut world, |client| client.make_panel(0, Layer::Panel, TASKBAR));
    desk.does(&mut world, move |client| client.commit_panel(panel));
    let size = |serial, size| PanelTold::Configure { serial, size };
    assert_eq!(desk.told(&mut world, panel), [size(1, (1024, 48))]);
    assert_eq!(world.colour(500, 760), BACKGROUND);
    desk.does(&mut world, move |client| client.draw_panel(panel, Ink::Pattern(3)));
    assert_eq!(world.colour(500, 720), pattern::colour(3, 500, 0));
    assert_eq!(world.colour(500, 719), BACKGROUND);
    desk.does(&mut world, move |client| client.commit_panel(panel));
    assert_eq!(desk.told(&mut world, panel), []);
    // What is set of it holds from its next commit.
    let taller = Lies { size: (0, 60), reserve: 60, ..TASKBAR };
    desk.does(&mut world, move |client| client.lay_panel(panel, taller));
    assert_eq!(desk.told(&mut world, panel), []);
    desk.does(&mut world, move |client| client.commit_panel(panel));
    assert_eq!(desk.told(&mut world, panel), [size(2, (1024, 60))]);
}

#[test]
fn a_panel_lies_at_its_edges_as_far_in_as_its_margins_and_in_the_middle_with_none() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let size = (100, 50);
    let at_corner = Lies { size, edges: TOP | RIGHT, margin: [10, 20, 0, 0], reserve: 0 };
    let (ink, inner) = (Ink::Pattern(3), Ink::Pattern(4));
    desk.shows(&mut world, Layer::Panel, at_corner, ink);
    assert_eq!(world.colour(904, 10), pattern::colour(3, 0, 0));
    assert_eq!(world.colour(1003, 59), pattern::colour(3, 99, 49));
    assert_eq!(world.colour(1004, 59), BACKGROUND);
    let nowhere = Lies { size, edges: 0, margin: [0; 4], reserve: 0 };
    desk.shows(&mut world, Layer::Panel, nowhere, inner);
    assert_eq!(world.colour(462, 359), pattern::colour(4, 0, 0));
    assert_eq!(world.colour(461, 359), BACKGROUND);
}

#[test]
fn a_panel_that_goes_to_another_edge_stays_where_it_is_until_it_is_drawn_for_it() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(3));
    let turns = |world: &mut World, lies| {
        desk.does(world, move |client| {
            client.lay_panel(panel, lies)?;
            client.commit_panel(panel)
        });
    };
    let is_at_the_bottom = |world: &mut World| {
        assert_eq!(world.colour(500, 720), pattern::colour(3, 500, 0));
        assert_eq!(world.colour(500, 384), BACKGROUND);
    };
    let at_the_left =
        Lies { size: (62, 0), edges: LEFT | TOP | BOTTOM, margin: [0; 4], reserve: 62 };
    turns(&mut world, at_the_left);
    is_at_the_bottom(&mut world);
    // A commit that does not answer the size it is told leaves it there,
    // and so does one that has it go to a third edge meanwhile.
    desk.does(&mut world, move |client| client.commit_panel(panel));
    is_at_the_bottom(&mut world);
    turns(&mut world, Lies { edges: RIGHT | TOP | BOTTOM, ..at_the_left });
    is_at_the_bottom(&mut world);
    desk.does(&mut world, move |client| client.draw_panel(panel, Ink::Pattern(4)));
    assert_eq!(world.colour(962, 0), pattern::colour(4, 0, 0));
    assert_eq!(world.colour(500, 720), BACKGROUND);
    // It is as large at the edge across from there, and lies there at once.
    turns(&mut world, at_the_left);
    assert_eq!(world.colour(0, 767), pattern::colour(4, 0, 767));
    assert_eq!(world.colour(962, 0), BACKGROUND);
}

#[test]
fn a_panel_that_reserves_nothing_lies_in_what_the_others_leave() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let at_bottom = Lies { size: (100, 50), edges: BOTTOM | LEFT, margin: [0; 4], reserve: 0 };
    let menu = desk.shows(&mut world, Layer::Panel, at_bottom, Ink::Pattern(4));
    assert_eq!(world.colour(0, 718), pattern::colour(4, 0, 0));
    let taskbar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(3));
    assert_eq!(world.colour(0, 670), pattern::colour(4, 0, 0));
    assert_eq!(world.colour(0, 720), pattern::colour(3, 0, 0));
    // Its size is what it was, so it is told nothing.
    let told = desk.told(&mut world, menu);
    assert_eq!(told, [PanelTold::Configure { serial: 1, size: (100, 50) }]);
    desk.does(&mut world, move |client| client.end_panel(taskbar));
    assert_eq!(world.colour(0, 718), pattern::colour(4, 0, 0));
}

#[test]
fn panels_that_reserve_at_one_edge_stack_in_the_order_they_were_made() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let row = |height| Lies { size: (0, height), reserve: height, ..TASKBAR };
    let first = desk.shows(&mut world, Layer::Panel, row(48), Ink::Pattern(3));
    desk.shows(&mut world, Layer::Panel, row(30), Ink::Pattern(4));
    assert_eq!(world.colour(0, 720), pattern::colour(3, 0, 0));
    assert_eq!(world.colour(0, 690), pattern::colour(4, 0, 0));
    assert_eq!(world.colour(0, 689), BACKGROUND);
    // The one below goes, and the other lies at the edge.
    desk.does(&mut world, move |client| client.unmap_panel(first));
    assert_eq!(world.colour(0, 738), pattern::colour(4, 0, 0));
    assert_eq!(world.colour(0, 737), BACKGROUND);
}

#[test]
fn a_surface_with_a_role_or_a_buffer_is_made_no_panel() {
    let mut world = World::one_screen();
    let why = wrong(&mut world, |client| {
        client.show((320, 200), 5)?;
        client.make_the_window_a_panel()
    });
    is_error(&why, MANAGER, 0);
    is_error(&wrong(&mut world, Client::make_a_drawn_surface_a_panel), MANAGER, 0);
}

#[test]
fn a_layer_there_is_not_and_a_name_that_is_no_name_end_the_connection() {
    let mut world = World::one_screen();
    is_error(&wrong(&mut world, |client| client.ask_shell_wrongly(3, "x", None)), MANAGER, 2);
    let name = |name: String| move |client: &mut Client| client.ask_shell_wrongly(1, &name, None);
    is_error(&wrong(&mut world, name("a\nb".into())), MANAGER, 3);
    is_error(&wrong(&mut world, name("a".repeat(65))), MANAGER, 3);
    // The desktop goes on, and one that is right is served.
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(3));
    assert_eq!(world.colour(0, 720), pattern::colour(3, 0, 0));
}

#[test]
fn a_length_that_is_none_and_a_value_of_no_enum_end_the_connection() {
    let mut world = World::one_screen();
    let asks = |opcode, numbers: &'static [u32]| {
        move |client: &mut Client| client.ask_shell_wrongly(1, "x", Some((opcode, numbers)))
    };
    is_error(&wrong(&mut world, asks(surface::SET_SIZE, &[16385, 1])), SURFACE, 0);
    is_error(&wrong(&mut world, asks(surface::SET_ANCHOR, &[16])), SURFACE, 1);
    is_error(&wrong(&mut world, asks(surface::SET_KEYBOARD, &[2])), SURFACE, 1);
    is_error(&wrong(&mut world, asks(surface::SET_BACKDROP, &[2])), SURFACE, 1);
    // A width of 0 is from one edge to the other, and needs both.
    let why = wrong(&mut world, |client| {
        let lies = Lies { edges: BOTTOM | LEFT, ..TASKBAR };
        let panel = client.make_panel(0, Layer::Panel, lies)?;
        client.commit_panel(panel)
    });
    is_error(&why, SURFACE, 0);
}

#[test]
fn a_buffer_before_the_first_configure_is_acknowledged_and_a_serial_never_sent_are_errors() {
    let mut world = World::one_screen();
    let why = wrong(&mut world, |client| {
        let panel = client.make_panel(0, Layer::Panel, TASKBAR)?;
        client.commit_panel(panel)?;
        client.attach_to_panel(panel, (1024, 48), Ink::Pattern(3))?;
        client.commit_panel(panel)
    });
    is_error(&why, SURFACE, 3);
    for serial in [0, 2] {
        let why = wrong(&mut world, move |client| {
            let panel = client.make_panel(0, Layer::Panel, TASKBAR)?;
            client.commit_panel(panel)?;
            client.ack_panel_with(panel, serial)
        });
        is_error(&why, SURFACE, 2);
    }
}

#[test]
fn one_panel_more_than_there_may_be_is_closed_at_once() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let last = desk.does(&mut world, |client| {
        for _ in 0..64 {
            client.make_panel(0, Layer::Panel, TASKBAR)?;
        }
        client.make_panel(0, Layer::Panel, TASKBAR)
    });
    assert_eq!(desk.told(&mut world, last), [PanelTold::Closed]);
    assert_eq!(desk.told(&mut world, last - 1), []);
    // What is asked of it still is held to the protocol, and is nothing.
    desk.does(&mut world, move |client| client.commit_panel(last));
    assert_eq!(desk.told(&mut world, last), []);
}

#[test]
fn a_panel_whose_screen_goes_is_told_so_and_is_gone() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let desk = Desk::on(&mut world);
    let show = |client: &mut Client| client.show_panel(1, Layer::Panel, TASKBAR, Ink::Pattern(3));
    let panel = desk.does(&mut world, show);
    assert_eq!(desk.told(&mut world, panel).len(), 1);
    assert_eq!(pixel(&mut world, 1, (0, 552)), pattern::colour(3, 0, 0));
    assert_eq!(world.colour(0, 552), BACKGROUND);
    world.kernel.borrow_mut().found(1, None);
    world.settle();
    assert_eq!(desk.told(&mut world, panel), [PanelTold::Closed]);
    // The screen comes back, and the panel does not by itself.
    world.kernel.borrow_mut().found(1, Some((800, 600)));
    world.settle();
    desk.does(&mut world, move |client| client.commit_panel(panel));
    assert_eq!(pixel(&mut world, 1, (0, 552)), BACKGROUND);
    desk.does(&mut world, move |client| client.end_panel(panel));
    desk.does(&mut world, show);
    assert_eq!(pixel(&mut world, 1, (0, 552)), pattern::colour(3, 0, 0));
}

#[test]
fn a_panel_is_told_its_size_again_when_its_screen_is_zoomed() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(3));
    desk.told(&mut world, panel);
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    let told = desk.told(&mut world, panel);
    assert_eq!(told, [PanelTold::Configure { serial: 2, size: (512, 48) }]);
    assert_eq!(desk.does(&mut world, move |client| client.panel_zoom(panel)), Some(2));
    desk.does(&mut world, move |client| client.draw_panel(panel, Ink::Pattern(4)));
    assert_eq!(world.colour(0, 672), pattern::colour(4, 0, 0));
    assert_eq!(world.colour(1, 671), BACKGROUND);
}

#[test]
fn a_panel_drawn_in_the_pixels_of_a_screen_at_one_and_a_half_shows_them_one_for_one() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.5}}}"#);
    let desk = Desk::on(&mut world);
    let panel = desk.does(&mut world, |client| {
        let panel = client.make_panel(0, Layer::Panel, TASKBAR)?;
        client.commit_panel(panel)?;
        // 1024 pixels are 683 points and are drawn in as many pixels
        // as those are, the last of which is off the screen.
        client.draw_panel_in(panel, (1025, 72), Ink::Pattern(3))?;
        Ok(panel)
    });
    assert_eq!(desk.does(&mut world, move |client| client.panel_size(panel)).1, 48);
    for (x, y) in [(0, 0), (500, 30), (1000, 71)] {
        assert_eq!(world.colour(x, 696 + y), pattern::colour(3, x, y), "({x}, {y})");
    }
    assert_eq!(world.colour(500, 695), BACKGROUND);
}
