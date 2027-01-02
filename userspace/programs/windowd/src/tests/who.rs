// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who a program is to the desktop (ADR 0840): the person's own, a
//! bundle's app or elevated, and what follows for a window's frame, its
//! title bar and the name its application goes by (ADRs 0841 and
//! 0843).

use std::sync::Arc;

use input::abi::{KEY_LEFTALT, KEY_SPACE, KEY_TAB};
use manifest::bundle::FromFolder;
use window_frame::letters::Fixed;
use window_frame::panel::{Entry, Mark};
use window_frame::{Canvas, Layout, Look, Theme};
use window_test::{Heard, Open};

use super::desktopd::{Desktopd, shows};
use super::kept::{closes, drags, file, opens, world_on};
use super::shared::{FULL_BAR, SHARED_BAR};
use super::window_menu::menu_of;
use super::{World, framed, look, middle, pattern};
use crate::clients::{App, Kind};
use crate::screens::BACKGROUND;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (600, 400);

/// How far from a window the next one first shows.
const STEP: i32 = 32;

/// How wide the list of windows is.
const LIST_WIDTH: i32 = 480;

/// The look of the test program's window as an elevated program's.
fn elevated(active: bool) -> Look<'static> {
    Look { elevated: true, ..look(active) }
}

/// A program of the bundle `id`, which was started quietly.
pub(super) fn quiet_app(id: &str) -> Kind {
    Kind::App(Arc::new(App { id: id.to_owned(), reads_clipboard: false, quiet: true }))
}

/// A program of the bundle `id`.
pub(super) fn app(id: &str) -> Kind {
    Kind::App(Arc::new(App { id: id.to_owned(), reads_clipboard: false, quiet: false }))
}

impl World {
    /// Fails unless the first screen shows every pixel of the frame of
    /// `layout` that covers all, with the corner of its box at
    /// `corner`, as [`window_frame`] draws it for `look`: for a frame
    /// that has another window behind it, which shows through the
    /// pixels that cover a part.
    fn shows_frame_over(&mut self, layout: &Layout, corner: (i32, i32), look: &Look<'_>) {
        let bounds = layout.bounds();
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        let canvas = &mut Canvas::over(bounds, &mut drawn);
        window_frame::draw::frame(&Theme::basic(), &Fixed::new(), layout, look, canvas);
        self.shows_drawn((bounds, &drawn), corner, &[layout.content], false);
    }
}

/// What `program` is told of its title bar when it asks for a part of
/// it before its window shows.
fn asks_for_the_bar(world: &mut World, program: &super::Program) -> Option<window_test::BarSaid> {
    world.ask(program, |client| {
        client.open(Open { shares_bar: true, ..Open::default() }).unwrap();
        client.bar().unwrap()
    })
}

#[test]
fn an_elevated_window_s_frame_says_so_in_front_and_behind() {
    let mut world = World::one_screen();
    let own = world.program();
    world.show(&own, SIZE, 7);
    let (layout, first) = framed(SIZE);
    world.shows_frame(&layout, first, &look(true));
    // A program of root's shows its window in front: every pixel of
    // its frame is the elevated one, shield and word with it, and its
    // own pixels are its own.
    let root = world.program_as(Kind::Elevated);
    world.show(&root, SIZE, 8);
    let second = (first.0 + STEP, first.1 + STEP);
    world.shows_frame_over(&layout, second, &elevated(true));
    world.shows_own(&layout, second, 8);
    // Behind the person's own window it is elevated still, in the
    // quieter colours: its right edge shows beside the window in front.
    world.click(first.0 + 100, first.1 + 15);
    world.settle();
    world.shows_frame_over(&layout, first, &look(true));
    let right = (second.0 + layout.frame.w - 1) as u32;
    assert_eq!(world.colour(right, (second.1 + 200) as u32), [0x8f, 0x72, 0x34]);
    // In front again, and alone once the other is gone.
    world.click(right as i32 - 1, second.1 + 200);
    world.settle();
    world.shows_frame_over(&layout, second, &elevated(true));
    world.ask(&own, window_test::Client::close_window).unwrap();
    world.settle();
    world.shows_frame(&layout, second, &elevated(true));
    assert_eq!(world.colour(first.0 as u32 + 10, first.1 as u32 + 10), BACKGROUND);
}

#[test]
fn an_elevated_program_is_never_given_a_part_of_its_title_bar() {
    let mut world = World::one_screen();
    // The person's own program of the same application is.
    let own = world.program();
    assert_eq!(asks_for_the_bar(&mut world, &own), Some(SHARED_BAR));
    let root = world.program_as(Kind::Elevated);
    assert_eq!(asks_for_the_bar(&mut world, &root), Some(FULL_BAR));
    world.show(&root, SIZE, 7);
    let (layout, corner) = framed(SIZE);
    world.shows_frame(&layout, corner, &elevated(true));
    world.shows_own(&layout, corner, 7);
    // Its menu has no line to let it, nor any on pictures: the other lines
    // of a window that never asked.
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    let mut menu = menu_of(&["Restore"], &[], false);
    let on_pictures = |words: &str| words.contains("picture") || words.starts_with("Keep out");
    menu.retain(|entry| !matches!(entry, Entry::Choice(line) if on_pictures(line.words)));
    world.shows_menu(&menu, None, (corner.0, corner.1 + 36));
}

#[test]
fn the_list_of_windows_marks_an_elevated_window_s_line_as_its_frame_is_marked() {
    let mut world = World::one_screen();
    let own = world.program();
    world.show(&own, SIZE, 7);
    let root = world.program_as(Kind::Elevated);
    world.show(&root, SIZE, 8);
    world.settle();
    // Alt+Tab: the elevated window, used last, is the first line, with
    // the shield and the word; the person's own has its icon.
    world.key(KEY_LEFTALT, true);
    world.tap(KEY_TAB);
    world.settle();
    let line = |mark| Entry::Line { words: "window-test", key: "", mark, off: false };
    let entries = [line(Mark::Shield), line(Mark::Icon)];
    let (width, height) = window_frame::panel::place(&Theme::basic(), LIST_WIDTH, &entries).size;
    let corner = ((1024 - width) / 2, (768 - height) / 2);
    world.shows_panel(LIST_WIDTH, &entries, Some(1), corner);
    world.key(KEY_LEFTALT, false);
}

#[test]
fn in_root_s_own_desktop_a_program_of_root_s_is_like_any_other() {
    // What `Kind::of` makes of root in root's desktop is the person's
    // own, and that has the usual frame and may share its bar.
    let mut world = World::one_screen();
    let program = world.program_as(Kind::Own);
    assert_eq!(asks_for_the_bar(&mut world, &program), Some(SHARED_BAR));
}

#[test]
fn the_person_s_say_in_an_app_s_title_bar_is_kept_under_its_bundle_s_id() {
    let mut world = World::one_screen();
    let notes = world.program_as(app("org.example.notes"));
    assert_eq!(asks_for_the_bar(&mut world, &notes), Some(SHARED_BAR));
    world.show(&notes, (SIZE.0, SIZE.1 + 36), 7);
    // The test program says its application is org.dukovo.window-test.
    // What the person chooses for its window is chosen for the bundle.
    world.choose_full_bar();
    assert_eq!(world.ask(&notes, |client| client.bar().unwrap()), Some(FULL_BAR));
    assert_eq!(world.desktop.chosen(), [("org.example.notes".to_owned(), false)]);
    // Another window of the bundle is told the same. A program of the
    // person's own that gives the same name, and one of another
    // bundle, are not that application.
    let again = world.program_as(app("org.example.notes"));
    assert_eq!(asks_for_the_bar(&mut world, &again), Some(FULL_BAR));
    let own = world.program();
    assert_eq!(asks_for_the_bar(&mut world, &own), Some(SHARED_BAR));
    let other = world.program_as(app("org.example.other"));
    assert_eq!(asks_for_the_bar(&mut world, &other), Some(SHARED_BAR));
}

#[test]
fn a_named_window_s_place_is_its_bundle_s_and_no_other_program_s() {
    let small = (320, 200);
    let file = file("bundle");
    let mut world = world_on(&file, &[Some((1024, 768))]);
    let notes = world.program_as(app("org.example.notes"));
    assert_eq!(opens(&mut world, &notes, "main", small, 7), (small, false));
    let (layout, corner) = framed(small);
    let moved = drags(&mut world, corner);
    world.shows_frame(&layout, moved, &look(true));
    closes(&mut world, &notes);
    // A program of the person's own that gives the same application
    // name and the same window name is placed as a new window.
    let own = world.program();
    opens(&mut world, &own, "main", small, 8);
    world.shows_frame(&layout, (corner.0 + STEP, corner.1 + STEP), &look(true));
    closes(&mut world, &own);
    // So is another bundle's. The bundle's own shows where it was.
    let other = world.program_as(app("org.example.other"));
    opens(&mut world, &other, "main", small, 9);
    world.shows_frame(&layout, (corner.0 + 2 * STEP, corner.1 + 2 * STEP), &look(true));
    closes(&mut world, &other);
    let again = world.program_as(app("org.example.notes"));
    opens(&mut world, &again, "main", small, 10);
    world.shows_frame(&layout, moved, &look(true));
}

#[test]
fn every_program_is_offered_the_same_interfaces_but_for_the_clipboard_s_watch_and_every_key() {
    // Whatever is added here acts on a program's own windows alone, or
    // is listed with who may have it (ADR 0843): nothing a program is
    // offered shows it another program's windows or sends them input.
    const EVERY: [&str; 38] = [
        "dukovo_accessibility_manager_v1",
        "dukovo_app_actions_v1",
        "dukovo_capture_v1",
        "dukovo_frame_clock_manager_v1",
        "dukovo_global_shortcuts_v1",
        "dukovo_launchers_v1",
        "dukovo_look_v1",
        "dukovo_permissions_v1",
        "dukovo_power_v1",
        SCREENS,
        "dukovo_session_manager_v1",
        "dukovo_taskbar_v1",
        "dukovo_tabs_manager_v1",
        "dukovo_title_bar_manager_v1",
        "wl_compositor",
        "wl_data_device_manager",
        "wl_output",
        "wl_seat",
        "wl_shm",
        "wl_subcompositor",
        "wp_cursor_shape_manager_v1",
        "wp_fractional_scale_manager_v1",
        "wp_presentation",
        "wp_single_pixel_buffer_manager_v1",
        "wp_tearing_control_manager_v1",
        "wp_viewporter",
        "xdg_activation_v1",
        "xdg_wm_base",
        "xdg_wm_dialog_v1",
        "zwp_input_timestamps_manager_v1",
        "zwp_pointer_constraints_v1",
        "zwp_primary_selection_device_manager_v1",
        "zwp_relative_pointer_manager_v1",
        "zwp_text_input_manager_v3",
        "zxdg_decoration_manager_v1",
        "zxdg_output_manager_v1",
        WATCHING,
        EVERY_KEY,
    ];
    const WATCHING: &str = "ext_data_control_manager_v1";
    const EVERY_KEY: &str = "zwp_keyboard_shortcuts_inhibit_manager_v1";
    const SCREENS: &str = "dukovo_screens_v1";
    let reader = Kind::App(Arc::new(App {
        id: "org.example.b".to_owned(),
        reads_clipboard: true,
        quiet: false,
    }));
    let mut world = World::one_screen();
    let kinds: [(Kind, &[&str]); 4] = [
        (Kind::Own, &[]),
        (Kind::Elevated, &[]),
        (reader, &[EVERY_KEY, SCREENS]),
        (app("org.example.a"), &[WATCHING, EVERY_KEY, SCREENS]),
    ];
    for (kind, lacks) in kinds {
        let program = world.program_as(kind.clone());
        let mut offered = world.ask(&program, |client| client.offered());
        offered.sort();
        let mut wanted: Vec<&str> =
            EVERY.into_iter().filter(|name| !lacks.contains(name)).collect();
        // The window server of a test image offers its person's own
        // programs the test input, which neither a program in a sandbox
        // nor root's has (ADR 1039).
        if cfg!(feature = "test-input") && kind == Kind::Own {
            wanted.push("dukovo_test_input_v1");
        }
        // Files go between the person's own programs and their apps, and
        // root's have a chooser of their own.
        if kind != Kind::Elevated {
            wanted.extend(["dukovo_drag_v1", "zxdg_exporter_v2"]);
        }
        // An app alone has the system's Terminal in its window: the person's
        // own programs start one themselves (ADR 1476).
        if matches!(kind, Kind::App(_)) {
            wanted.push("dukovo_terminal_panes_v1");
        }
        // They alone may have the window of another process shown, and hang
        // one of theirs on it.
        if kind == Kind::Own {
            wanted.extend(["dukovo_find_window_v1", "zxdg_importer_v2"]);
        }
        wanted.sort_unstable();
        assert_eq!(offered, wanted, "{kind:?}");
    }
}

#[test]
fn a_quiet_app_s_windows_open_behind_until_the_person_uses_one() {
    let mut world = World::one_screen();
    let own = world.program();
    world.show(&own, (320, 200), 7);
    let notes = world.program_as(quiet_app("org.example.notes"));
    world.show(&notes, (320, 200), 8);
    // The app's shows a step down and to the right, behind.
    let (left, top) = middle((320, 200));
    let at = |world: &mut World, x: u32, y: u32| world.colour(left + x, top + y);
    assert_eq!(at(&mut world, 40, 40), pattern::colour(7, 40, 40));
    assert_eq!(at(&mut world, 340, 220), pattern::colour(8, 308, 188));
    assert!(world.ask(&own, |client| client.active()));
    assert!(!world.ask(&notes, |client| client.active()));
    // The person takes it up, and it is like any other app's.
    world.click(left as i32 + 340, top as i32 + 220);
    world.settle();
    assert_eq!(at(&mut world, 40, 40), pattern::colour(8, 8, 8));
    world.heard(&notes, |heard| *heard == Heard::Active(true));
}

#[test]
fn a_quiet_app_takes_no_keyboard_on_an_empty_desktop() {
    let mut world = World::one_screen();
    let notes = world.program_as(quiet_app("org.example.notes"));
    world.show(&notes, (320, 200), 8);
    assert!(!world.ask(&notes, |client| client.active()));
}

#[test]
fn a_window_of_an_app_in_the_making_says_so_however_its_program_names_it() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let program = world.program_as(app("org.example.notes.dev"));
    shows(&mut world, &program, "Letter");
    let installed = world.program_as(app("org.example.notes"));
    shows(&mut world, &installed, "Letter");
    let titles = |world: &mut World| {
        let mut titles: Vec<_> =
            desktopd.list(world).windows.iter().map(|window| window.title.clone()).collect();
        titles.sort();
        titles
    };
    assert_eq!(titles(&mut world), ["Letter", "Letter (developing)"]);
    // The words are those behind the app's name in the menus and Settings.
    let marks = [FromFolder::Build, FromFolder::Package].map(FromFolder::mark);
    assert_eq!(window_frame::developed::WORDS, marks);
    // A title with no room behind it for the word gives way to it.
    let long: &'static str = "w".repeat(4000).leak();
    world.ask(&program, move |client| client.title(long).unwrap());
    world.settle();
    let [other, own] = &titles(&mut world)[..] else { panic!("two windows") };
    assert_eq!(other, "Letter");
    assert!(own.ends_with("ww (developing)"), "{own}");
}

#[test]
fn a_window_of_a_package_has_the_word_that_the_menus_have() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let program = world.program_as(app("org.example.notes.dev-package"));
    shows(&mut world, &program, "Letter");
    assert_eq!(desktopd.list(&mut world).windows[0].title, "Letter (package)");
}
