// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's half of DukUI's Wayland platform against windowd (ADR
//! 1202): an app that windowd started as its desktop is told the screens,
//! the windows and its keys, and shows panels, as the platform tells it.

use std::os::unix::net::UnixStream;

use display_pattern::pattern;
use dukui_platform::shell::{
    Backdrop, Layer, Panel, PanelKeyboard, PanelPlace, Screen, ScreenId, ShellEvent, ShellKeyKind,
    ShellList, ShellRequest, edge, state,
};
use dukui_platform::{
    Area, Claim, Edge, Event, Placement, Platform, Role, Size, WindowId, WindowOptions,
};
use input::abi::{KEY_A, KEY_ESC, KEY_F4, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT, KEY_X};

use super::desks::active;
use super::desktopd::titled;
use super::dukui::{App, Pump, ask, on, pressed_on};
use super::screens::set;
use super::{PERSON, World};
use crate::clients::{Kind, Serves, Who};
use crate::screens::BACKGROUND;
use crate::shell_protocol::HANGS_NS;

/// A taskbar's place: 48 rows at the bottom, which it keeps free.
const TASKBAR: PanelPlace = PanelPlace {
    size: (0, 48),
    edges: edge::BOTTOM | edge::LEFT | edge::RIGHT,
    margin: [0; 4],
    reserve: 48,
};

/// The app that windowd started as its desktop.
fn desktop(world: &mut World) -> App {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: 0, kind: Kind::Own };
    world.desktop.take_in_started(ours, who, Serves::Desktop).unwrap();
    on(theirs)
}

/// The screens the app is told of next.
fn screens(world: &mut World, app: &App) -> Vec<Screen> {
    let told = ask(world, app, |pump| {
        pump.until(|event| matches!(event, Event::Shell(ShellEvent::Screens(_)))).pop()
    });
    let Some(Event::Shell(ShellEvent::Screens(screens))) = told else { panic!("{told:?}") };
    screens
}

/// The panel `name` of `screen`, which can have the keyboard.
fn panel(screen: ScreenId, name: &'static str, place: PanelPlace) -> Panel {
    Panel {
        screen,
        layer: Layer::Panel,
        name,
        place,
        keyboard: PanelKeyboard::OnDemand,
        backdrop: Backdrop::None,
        dismiss: true,
        lent: false,
        unshared: false,
    }
}

/// Opens `panel`, shows it with the pattern of `seed`, and returns it with
/// its size and its scale.
fn show(pump: &mut Pump, panel: Panel, claim: Option<Claim>, seed: u32) -> (WindowId, Size, f64) {
    let options = WindowOptions { role: Role::Panel(panel), claim, ..WindowOptions::default() };
    let window = pump.platform.open(&options).unwrap();
    let (size, scale) = sized(pump, window);
    pump.show(window, size, seed, 1);
    (window, size, scale)
}

/// The size and the scale that `window` is told next.
fn sized(pump: &mut Pump, window: WindowId) -> (Size, f64) {
    let told =
        pump.until(|event| matches!(event, Event::Configure { window: of, .. } if *of == window));
    let Some(Event::Configure { size: Some(size), scale, .. }) = told.last() else {
        panic!("{told:?}")
    };
    (*size, *scale)
}

/// Waits until the app is told that its key `kind` was pressed.
fn pressed(pump: &mut Pump, kind: ShellKeyKind) -> Vec<Event> {
    pump.until(|event| matches!(event, Event::Shell(ShellEvent::Key(key)) if key.kind == kind))
}

/// Waits until the app is told of windows that `are` as they should be.
fn windows(pump: &mut Pump, are: impl Fn(&ShellList) -> bool) -> ShellList {
    let told =
        pump.until(|event| matches!(event, Event::Shell(ShellEvent::Windows(list)) if are(list)));
    match told.last() {
        Some(Event::Shell(ShellEvent::Windows(list))) => ShellList::clone(list),
        _ => unreachable!("it ends with such an event"),
    }
}

#[test]
fn only_the_app_that_windowd_started_as_its_desktop_is_told_the_screens_and_has_panels() {
    let mut world = World::one_screen();
    let app = desktop(&mut world);
    assert!(ask(&mut world, &app, |pump| pump.platform.is_desktop()));
    let told = screens(&mut world, &app);
    let size = Size { width: 1024, height: 768 };
    let [screen] = &told[..] else { panic!("{told:?}") };
    assert_eq!((screen.place, screen.size, screen.pixels), ((0, 0), size, size));
    assert!(!screen.name.is_empty());

    let id = screen.id;
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: 0, kind: Kind::Own };
    world.desktop.take_in(ours, who).unwrap();
    let other = on(theirs);
    ask(&mut world, &other, move |pump| {
        assert!(!pump.platform.is_desktop());
        let role = Role::Panel(panel(id, "taskbar", TASKBAR));
        assert!(pump.platform.open(&WindowOptions { role, ..WindowOptions::default() }).is_err());
        assert!(pump.platform.ask_shell(&ShellRequest::Clear, true).is_err());
    });
}

#[test]
fn a_panel_shows_where_it_lies_and_is_drawn_anew_when_its_screen_is_zoomed() {
    let mut world = World::one_screen();
    let app = desktop(&mut world);
    let id = screens(&mut world, &app)[0].id;
    let taskbar = panel(id, "taskbar", TASKBAR);
    let (window, size, scale) = ask(&mut world, &app, move |pump| show(pump, taskbar, None, 5));
    assert_eq!((size, scale), (Size { width: 1024, height: 48 }, 1.0));
    world.settle();
    for (x, y) in [(0, 0), (1023, 47), (500, 20)] {
        assert_eq!(world.colour(x, 720 + y), pattern::colour(5, x, y), "({x}, {y})");
    }
    assert_eq!(world.colour(500, 719), BACKGROUND);

    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    // Its screens and the panel's size are told in either order, and the
    // scale may come before the size.
    let screen = ask(&mut world, &app, move |pump| {
        let mut screen = None;
        let mut sized = false;
        pump.until(|event| {
            match event {
                Event::Shell(ShellEvent::Screens(screens)) => screen = screens.first().cloned(),
                Event::Configure { window: of, size: Some(size), scale, .. } if *of == window => {
                    sized = (*size, *scale) == (Size { width: 512, height: 48 }, 2.0);
                }
                _ => {}
            }
            sized && screen.is_some()
        });
        screen.expect("it waited for them")
    });
    assert_eq!(screen.size, Size { width: 512, height: 384 });
    assert_eq!((screen.id, screen.scale()), (id, 2.0));

    // Half as high: the window server says its size, and it is as it was
    // drawn until it is drawn anew.
    let size = ask(&mut world, &app, move |pump| {
        let lower = PanelPlace { size: (0, 24), reserve: 24, ..TASKBAR };
        pump.platform.place_panel(window, lower).unwrap();
        sized(pump, window).0
    });
    assert_eq!(size, Size { width: 512, height: 24 });
}

#[test]
fn a_panel_that_is_not_shared_is_a_plate_for_apps_from_its_first_frame_on_and_at_any_size() {
    let mut world = World::one_screen();
    let app = desktop(&mut world);
    let id = screens(&mut world, &app)[0].id;
    let tells = |world: &mut World, seed, y: u32| {
        world.settle();
        let told = pattern::colour(seed, 500, 9);
        assert_eq!(world.colour(500, y + 9), told, "the person sees it");
        let given = world.desktop.as_shared().unwrap().remove(0);
        super::screen_pictures::at(&given, (500, y + 9)).0 == told
    };
    let bar = Panel { unshared: true, ..panel(id, "banners", TASKBAR) };
    let (window, ..) = ask(&mut world, &app, move |pump| show(pump, bar, None, 5));
    assert!(!tells(&mut world, 5, 720));
    // It grows, as with one more notification.
    ask(&mut world, &app, move |pump| {
        let higher = PanelPlace { size: (0, 96), ..TASKBAR };
        pump.platform.place_panel(window, higher).unwrap();
        let size = sized(pump, window).0;
        pump.show(window, size, 6, 2);
    });
    assert!(!tells(&mut world, 6, 672));
    // Another panel is shown to everybody.
    let bar =
        panel(id, "taskbar", PanelPlace { edges: edge::TOP | edge::LEFT | edge::RIGHT, ..TASKBAR });
    ask(&mut world, &app, move |pump| show(pump, bar, None, 7));
    assert!(tells(&mut world, 7, 0));
}

#[test]
fn a_panel_of_a_screen_that_goes_is_told_to_close() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let app = desktop(&mut world);
    let told = screens(&mut world, &app);
    assert_eq!(told.len(), 2);
    let gone = told[1].id;
    let window =
        ask(&mut world, &app, move |pump| show(pump, panel(gone, "bar", TASKBAR), None, 5).0);
    world.kernel.borrow_mut().found(1, None);
    let events = ask(&mut world, &app, move |pump| {
        let events = pump.until(|event| *event == Event::Close(window));
        pump.platform.close(window);
        let role = Role::Panel(panel(gone, "taskbar", TASKBAR));
        assert!(pump.platform.open(&WindowOptions { role, ..WindowOptions::default() }).is_err());
        events
    });
    let mut left = events.into_iter().filter_map(|event| match event {
        Event::Shell(ShellEvent::Screens(screens)) => Some(screens),
        _ => None,
    });
    let left = left.next().unwrap_or_else(|| screens(&mut world, &app));
    assert_eq!(left, told[..1]);
}

#[test]
fn a_press_on_a_panel_opens_a_menu_above_it_that_a_press_elsewhere_dismisses() {
    let mut world = World::one_screen();
    let app = desktop(&mut world);
    let id = screens(&mut world, &app)[0].id;
    let taskbar = panel(id, "taskbar", TASKBAR);
    let window = ask(&mut world, &app, move |pump| show(pump, taskbar, None, 5).0);
    world.settle();
    world.click(100, 740);
    ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, window)));

    let size = Size { width: 160, height: 200 };
    let placement = Placement {
        anchor: Area { x: 80, y: 0, width: 40, height: 48 },
        size,
        anchor_edge: Edge::TopLeft,
        gravity: Edge::TopRight,
        flip: true,
        slide: true,
        ..Placement::default()
    };
    let menu = ask(&mut world, &app, move |pump| {
        let role = Role::Popup { parent: window, placement, grab: true, pointer: true };
        let menu = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
        let menu = menu.unwrap();
        assert_eq!(sized(pump, menu).0, size);
        pump.show(menu, size, 21, 1);
        menu
    });
    world.settle();
    // Two points from the taskbar.
    for (x, y) in [(0, 0), (159, 199)] {
        assert_eq!(world.colour(80 + x, 518 + y), pattern::colour(21, x, y), "({x}, {y})");
    }
    world.click(100, 600);
    ask(&mut world, &app, move |pump| pump.until(|event| pressed_on(event, menu)));
    world.click(5, 5);
    ask(&mut world, &app, move |pump| {
        pump.until(|event| *event == Event::Dismissed { window: menu });
        pump.platform.close(menu);
        pump.send();
    });
    world.settle();
    assert_eq!(world.colour(80, 520), BACKGROUND);
}

#[test]
fn a_key_of_its_own_opens_a_panel_with_the_keyboard_that_alt_f4_dismisses() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let app = desktop(&mut world);
    let id = screens(&mut world, &app)[0].id;
    world.tap(KEY_LEFTMETA);
    let menu = ask(&mut world, &app, move |pump| {
        let told = pressed(pump, ShellKeyKind::Menu);
        let Some(Event::Shell(ShellEvent::Key(key))) = told.last() else { panic!("{told:?}") };
        assert_eq!(key.screen, id);
        let place = PanelPlace {
            size: (400, 300),
            edges: edge::BOTTOM | edge::LEFT,
            margin: [0, 0, 12, 12],
            reserve: 0,
        };
        let (menu, size, _) = show(pump, panel(id, "menu", place), Some(Claim::Person), 9);
        assert_eq!(size, Size { width: 400, height: 300 });
        menu
    });
    world.settle();
    world.tap(KEY_A);
    ask(&mut world, &app, move |pump| {
        pump.until(|event| {
            matches!(event, Event::Key(key) if key.window == menu && key.code == u32::from(KEY_A))
        })
    });
    world.chord(KEY_LEFTALT, KEY_F4);
    ask(&mut world, &app, move |pump| {
        pump.until(|event| *event == Event::Dismissed { window: menu });
        pump.platform.close(menu);
        pump.send();
    });
    world.settle();
    assert_eq!(world.colour(12, 456), BACKGROUND);
    assert!(active(&mut world, &program), "the window has the keyboard again");
}

#[test]
fn the_windows_are_told_and_raised_by_what_the_person_did_and_minimized_without_it() {
    let mut world = World::one_screen();
    let letter = titled(&mut world, "Letter");
    let _sums = titled(&mut world, "Sums");
    let app = desktop(&mut world);
    let first = ask(&mut world, &app, |pump| {
        let list = windows(pump, |list| list.windows.len() == 2);
        let titles: Vec<&str> = list.windows.iter().map(|window| &*window.title).collect();
        assert_eq!(titles, ["Letter", "Sums"]);
        assert!(!list.windows[0].active() && list.windows[1].active());
        assert_eq!(list.desktops.len(), 1);
        let first = list.windows[0].id;
        let by_none = pump.platform.ask_shell(&ShellRequest::Activate(first), false);
        assert!(by_none.is_err(), "only the person raises a window");
        first
    });
    world.tap(KEY_LEFTMETA);
    ask(&mut world, &app, move |pump| {
        pressed(pump, ShellKeyKind::Menu);
        pump.platform.ask_shell(&ShellRequest::Activate(first), true).unwrap();
        windows(pump, |list| list.windows[0].active());
    });
    assert!(active(&mut world, &letter));
    ask(&mut world, &app, move |pump| {
        pump.platform.ask_shell(&ShellRequest::Minimize(first), false).unwrap();
        windows(pump, |list| list.windows[0].is(state::MINIMIZED));
        // One that is gone is no error.
        pump.platform.ask_shell(&ShellRequest::Minimize(first + 100), false).unwrap();
    });
}

#[test]
fn an_app_that_waits_answers_whether_it_runs_and_keeps_its_keys() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let app = desktop(&mut world);
    screens(&mut world, &app);
    for _ in 0..2 {
        world.tap(KEY_LEFTMETA);
        ask(&mut world, &app, |pump| {
            pressed(pump, ShellKeyKind::Menu);
            pump.send();
        });
        world.settle();
        assert_eq!(world.desktop.desktopd_owes_since(), None);
        world.kernel.borrow_mut().pass(2 * HANGS_NS);
        world.turn();
        assert!(!world.desktop.shows_a_panel(), "windowd's own list stays away");
    }
}

/// Opens a menu of `size` against `parent` with the pattern of `seed`, for
/// what the person did last.
fn menu_of(pump: &mut Pump, parent: WindowId, size: Size, seed: u32) -> WindowId {
    let placement = Placement {
        anchor: Area { x: 0, y: 0, width: 40, height: 48 },
        size,
        anchor_edge: Edge::TopLeft,
        gravity: Edge::TopRight,
        flip: true,
        slide: true,
        ..Placement::default()
    };
    let role = Role::Popup { parent, placement, grab: true, pointer: true };
    let menu = pump.platform.open(&WindowOptions { size, role, ..WindowOptions::default() });
    let menu = menu.unwrap();
    assert_eq!(sized(pump, menu).0, size);
    pump.show(menu, size, seed, 1);
    menu
}

/// Whether an event is a press of the key of `code`.
fn key(code: u16) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Key(key) if key.pressed && key.code == u32::from(code))
}

/// Presses Escape and has the app close `closed`, which has the keyboard.
fn escape(world: &mut World, app: &App, closed: WindowId) {
    world.tap(KEY_ESC);
    ask(world, app, move |pump| {
        pump.until(key(KEY_ESC));
        pump.platform.close(closed);
        pump.send();
    });
    world.settle();
}

#[test]
fn a_press_opens_a_menu_after_others_were_closed_by_keys() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let app = desktop(&mut world);
    let id = screens(&mut world, &app)[0].id;
    let taskbar = panel(id, "taskbar", TASKBAR);
    let bar = ask(&mut world, &app, move |pump| show(pump, taskbar, None, 5).0);
    world.settle();
    let size = Size { width: 160, height: 200 };

    // A menu of the person's in a panel that a key opened.
    world.tap(KEY_LEFTMETA);
    let start = ask(&mut world, &app, move |pump| {
        pressed(pump, ShellKeyKind::Menu);
        let edges = edge::BOTTOM | edge::LEFT;
        let place = PanelPlace { size: (400, 300), edges, margin: [0, 0, 50, 2], reserve: 0 };
        show(pump, panel(id, "menu", place), Some(Claim::Person), 9).0
    });
    world.settle();
    world.click(200, 500);
    let menu = ask(&mut world, &app, move |pump| {
        pump.until(|event| pressed_on(event, start));
        menu_of(pump, start, size, 20)
    });
    world.settle();
    escape(&mut world, &app, menu);
    escape(&mut world, &app, start);

    // The taskbar's own, which a key opens too, with one of its lines'.
    world.chord(KEY_LEFTMETA, KEY_X);
    let menu = ask(&mut world, &app, move |pump| {
        pressed(pump, ShellKeyKind::OrbMenu);
        pump.platform.activate(bar, Claim::Person).unwrap();
        menu_of(pump, bar, size, 21)
    });
    world.settle();
    world.tap(KEY_RIGHT);
    let inner = ask(&mut world, &app, move |pump| {
        pump.until(key(KEY_RIGHT));
        menu_of(pump, menu, size, 22)
    });
    world.settle();
    escape(&mut world, &app, inner);
    escape(&mut world, &app, menu);
    world.tap(KEY_ESC);

    for (x, seed) in [(30, 23), (700, 24), (300, 25)] {
        world.click(x, 740);
        let menu = ask(&mut world, &app, move |pump| {
            pump.until(|event| pressed_on(event, bar));
            menu_of(pump, bar, size, seed)
        });
        world.settle();
        // Two points from the taskbar.
        assert_eq!(world.colour(1, 519), pattern::colour(seed, 1, 1), "at {x}");
        escape(&mut world, &app, menu);
    }
}
