// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use accesskit::{Node, NodeId, TreeId, TreeInfo, TreeUpdate};
use dukui_platform::{
    Area, Around, Button, Content, DragEnd, DragEvent, DropEffect, Edge, KeyEvent, Modifiers,
    PointerEvent, PointerKind,
};
use window_frame::Button as Knob;

use super::*;

const PRESS: PointerKind = PointerKind::Button { button: Button::Primary, pressed: true };
const LET_GO: PointerKind = PointerKind::Button { button: Button::Primary, pressed: false };

/// A stage of 1,000 by 700 points at `scale`, and an app that draws every
/// window it opens at once.
struct Rig(Server);

impl Rig {
    fn new(dress: Dress, scale: f64) -> Rig {
        let mut rig = Rig(Server::new(dress, Look::default()));
        let side = |points: f64| (points * scale) as u32;
        let room = Room { width: side(1000.0), height: side(700.0), scale };
        rig.0.input(Input::Room(room));
        rig.told();
        rig
    }

    fn dressed() -> Rig {
        Rig::new(Dress::Dukovo, 1.0)
    }

    fn open(&mut self, role: Role, (width, height): (u32, u32)) -> WindowId {
        let size = Size { width, height };
        let options =
            WindowOptions { title: "Notes".into(), size, role, ..WindowOptions::default() };
        let window = self.0.open(&options).unwrap();
        self.draw(window);
        window
    }

    fn window(&mut self) -> WindowId {
        self.open(Role::Toplevel, (400, 300))
    }

    fn menu(&mut self, parent: WindowId, grab: bool) -> WindowId {
        let placement = Placement {
            anchor: Area { x: 10, y: 10, width: 50, height: 20 },
            size: Size { width: 100, height: 120 },
            anchor_edge: Edge::BottomLeft,
            gravity: Edge::BottomRight,
            flip: true,
            slide: true,
            ..Placement::default()
        };
        self.open(Role::Popup { parent, placement, grab, pointer: false }, (1, 1))
    }

    /// The app draws the window at the size it was last told.
    fn draw(&mut self, window: WindowId) {
        let scale = self.0.zoom.number();
        let shown = &self.0.windows[&window];
        let around = match &shown.role {
            Role::Popup { placement, .. } => placement.around,
            _ => Around::default(),
        };
        let size = around.of(shown.size).pixels(scale);
        let pixels = vec![0xff; stride_of(size.width) * size.height as usize];
        let commit =
            Commit { number: 1, damage: &[], covers: false, configure: None, scale, panes: &[] };
        self.0.commit(window, (size.width, size.height), &pixels, &commit).unwrap();
    }

    fn told(&mut self) -> Vec<Event> {
        self.0.take_events()
    }

    fn news(&mut self) -> Vec<News> {
        self.0.take_news()
    }

    fn point(&mut self, kind: PointerKind, (x, y): (i32, i32)) {
        let (x, y) = (f64::from(x), f64::from(y));
        self.0.input(Input::Pointer { kind, x, y, modifiers: Modifiers::default() });
    }

    fn click(&mut self, at: (i32, i32)) {
        self.point(PointerKind::Move, at);
        self.point(PRESS, at);
        self.point(LET_GO, at);
    }

    fn drag(&mut self, from: (i32, i32), by: (i32, i32)) {
        self.point(PRESS, from);
        self.point(PointerKind::Move, (from.0 + by.0, from.1 + by.1));
        self.point(LET_GO, (from.0 + by.0, from.1 + by.1));
    }

    /// The middle of a button of the window's frame.
    fn knob(&self, window: WindowId, knob: Knob) -> (i32, i32) {
        let (corner, rect) = (self.0.corner(window), self.0.layout(window).button(knob));
        (corner.0 + rect.x + rect.w / 2, corner.1 + rect.y + rect.h / 2)
    }

    /// A place of the window's title bar that is no button.
    fn bar(&self, window: WindowId) -> (i32, i32) {
        let (corner, title) = (self.0.corner(window), self.0.layout(window).title);
        (corner.0 + title.x + 10, corner.1 + title.h / 2)
    }

    /// The pointer's events of `told` for `window`: what, and where.
    fn pointer(told: &[Event], window: WindowId) -> Vec<(PointerKind, f64, f64)> {
        let of = |event: &Event| match event {
            Event::Pointer(PointerEvent { window: on, kind, x, y, .. }) if *on == window => {
                Some((*kind, *x, *y))
            }
            _ => None,
        };
        told.iter().filter_map(of).collect()
    }
}

/// The last size and state `window` was told.
fn configured(told: &[Event], window: WindowId) -> Option<(Size, WindowState)> {
    told.iter().rev().find_map(|event| match event {
        Event::Configure { window: of, size, state, .. } if *of == window => {
            Some((size.unwrap(), *state))
        }
        _ => None,
    })
}

#[test]
fn the_first_window_is_in_the_middle_and_is_told_its_size_scale_and_the_keyboard() {
    let mut rig = Rig::new(Dress::Dukovo, 1.5);
    let window = rig.window();
    let told = rig.told();
    let (size, state) = configured(&told, window).unwrap();
    assert_eq!(size, Size { width: 400, height: 300 });
    assert!(state.active && !state.fullscreen && !state.suspended);
    assert!(told.contains(&Event::Focus { window, focused: true }));
    assert!(told.iter().any(|event| matches!(event, Event::Configure { scale: 1.5, .. })));

    let layout = rig.0.layout(window);
    assert_eq!((layout.surface.w, layout.surface.h), (600, 450), "in the picture's pixels");
    let corner = rig.0.corner(window);
    let around = (1500 - layout.frame.w, 1050 - layout.frame.h);
    assert!((corner.0 * 2 - around.0).abs() <= 3, "{corner:?} of {around:?}");
    assert!((corner.1 * 2 - around.1).abs() <= 3, "{corner:?} of {around:?}");
}

#[test]
fn a_stage_with_no_dress_is_filled_by_the_first_window_which_is_not_in_full_screen() {
    let mut rig = Rig::new(Dress::Bare, 2.0);
    let window = rig.window();
    let (size, state) = configured(&rig.told(), window).unwrap();
    assert_eq!(size, Size { width: 1000, height: 700 });
    assert!(!state.fullscreen && !state.maximized);
    assert_eq!(rig.0.surface(window), Rect::new(0, 0, 2000, 1400));

    rig.0.input(Input::Room(Room { width: 1200, height: 800, scale: 2.0 }));
    assert_eq!(configured(&rig.told(), window).unwrap().0, Size { width: 600, height: 400 });

    // A second window has Dukovo's frame, inside.
    let second = rig.open(Role::Toplevel, (200, 100));
    assert!(rig.0.layout(second).shape.framed());
}

#[test]
fn a_menu_goes_where_its_placement_says_and_has_the_keyboard_until_it_closes() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    rig.told();
    let menu = rig.menu(window, true);
    let told = rig.told();
    let rect = Area { x: 10, y: 30, width: 100, height: 120 };
    assert!(told.contains(&Event::Placed { window: menu, rect }));
    assert_eq!(configured(&told, menu).unwrap().0, Size { width: 100, height: 120 });
    let parent = rig.0.surface(window);
    assert_eq!(rig.0.surface(menu), Rect::new(parent.x + 10, parent.y + 30, 100, 120));
    assert!(told.contains(&Event::Focus { window, focused: false }));
    assert!(told.contains(&Event::Focus { window: menu, focused: true }));
    assert!(rig.0.is_active(window), "its frame stays that of the window the person works in");

    rig.0.close(menu);
    assert!(rig.told().contains(&Event::Focus { window, focused: true }));
}

#[test]
fn the_shadow_around_a_menu_is_drawn_and_is_no_part_of_the_menu() {
    let mut rig = Rig::dressed();
    rig.0.input(Input::Room(Room { width: 1200, height: 900, scale: 2.0 }));
    let window = rig.window();
    let around = Around { left: 12, top: 8, right: 12, bottom: 16 };
    let placement = Placement {
        anchor: Area { x: 10, y: 10, width: 50, height: 20 },
        size: Size { width: 100, height: 120 },
        anchor_edge: Edge::BottomLeft,
        gravity: Edge::BottomRight,
        around,
        ..Placement::default()
    };
    let role = |parent| Role::Popup { parent, placement, grab: true, pointer: false };
    let menu = rig.open(role(window), (1, 1));
    let submenu = rig.open(role(menu), (1, 1));
    let parent = rig.0.surface(window);
    let shown = Rect::new(parent.x + 20, parent.y + 60, 200, 240);
    assert_eq!(rig.0.surface(menu), shown);
    assert_eq!(rig.0.corner(menu), (shown.x - 24, shown.y - 16), "the shadow begins there");
    assert_eq!(rig.0.surface(submenu), shown.moved(20, 60), "placed against the menu itself");
    rig.0.close(submenu);

    rig.told();
    rig.point(PointerKind::Move, (shown.x + 4, shown.y + 6));
    let told = rig.told();
    assert_eq!(Rig::pointer(&told, menu).last(), Some(&(PointerKind::Enter, 2.0, 3.0)));
    rig.click((shown.x - 4, shown.y + 6));
    let told = rig.told();
    let on = |on| Rig::pointer(&told, on).into_iter().find(|(kind, ..)| *kind == PRESS);
    assert_eq!(on(window), Some((PRESS, 8.0, 33.0)), "the shadow is not in the way");
    assert_eq!(on(menu), None);
}

#[test]
fn a_menu_near_the_edge_of_the_room_is_flipped_back_into_it() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let bottom = rig.0.layout(window).frame.h;
    rig.0.windows.get_mut(&window).unwrap().at = (0, 700 - bottom);
    let placement = Placement {
        anchor: Area { x: 0, y: 280, width: 50, height: 20 },
        size: Size { width: 100, height: 120 },
        anchor_edge: Edge::BottomLeft,
        gravity: Edge::BottomRight,
        flip: true,
        ..Placement::default()
    };
    let role = Role::Popup { parent: window, placement, grab: true, pointer: false };
    let menu = rig.open(role, (1, 1));
    let rect = Area { x: 0, y: 160, width: 100, height: 120 };
    assert!(rig.told().contains(&Event::Placed { window: menu, rect }));
}

#[test]
fn a_press_on_nothing_of_the_app_s_takes_the_grab_of_its_menus_and_does_no_more() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let menu = rig.menu(window, true);
    let tip = rig.menu(window, false);
    for at in [(2, 2), rig.knob(window, Knob::Close)] {
        rig.told();
        rig.click(at);
        let told = rig.told();
        assert!(told.contains(&Event::Dismissed { window: menu }), "{at:?}");
        assert!(!told.contains(&Event::Dismissed { window: tip }), "{at:?}");
        assert!(!told.contains(&Event::Close(window)), "{at:?}");
    }
    // One in the app's own window is the app's to answer.
    let surface = rig.0.surface(window);
    rig.told();
    rig.click((surface.x + 300, surface.y + 200));
    let told = rig.told();
    assert!(!told.contains(&Event::Dismissed { window: menu }));
    assert!(Rig::pointer(&told, window).iter().any(|(kind, ..)| *kind == PRESS));
}

#[test]
fn a_modal_dialog_lies_under_the_title_bar_and_keeps_the_person_from_its_window() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let dialog = rig.open(Role::Dialog { parent: window, modal: true }, (200, 100));
    let (corner, content) = (rig.0.corner(window), rig.0.layout(window).content);
    let place = Rect::new(corner.0 + content.x + 100, corner.1 + content.y, 200, 100);
    assert_eq!(rig.0.surface(dialog), place);
    assert!(rig.0.veiled(window) && rig.0.is_active(window));
    assert_eq!(rig.0.keys, Some(dialog));

    rig.told();
    let below = (corner.0 + content.x + 5, corner.1 + content.y + 250);
    rig.click(below);
    assert_eq!(Rig::pointer(&rig.told(), window), [], "the window hears nothing");
    assert_eq!(rig.0.keys, Some(dialog));

    rig.0.close(dialog);
    assert_eq!(rig.0.keys, Some(window));
    rig.click(below);
    assert!(!Rig::pointer(&rig.told(), window).is_empty());
}

#[test]
fn a_later_window_opens_all_of_it_in_the_room() {
    let mut rig = Rig::new(Dress::Dukovo, 1.0);
    rig.open(Role::Toplevel, (1200, 300));
    for asked in [(300, 200), (900, 600), (5000, 5000)] {
        let window = rig.open(Role::Toplevel, asked);
        let (corner, frame) = (rig.0.corner(window), rig.0.layout(window).frame);
        let (room_width, room_height) = pair(rig.0.room);
        assert!(corner.0 >= 0 && corner.0 + frame.w <= room_width, "{asked:?}: {corner:?}");
        assert!(corner.1 >= 0 && corner.1 + frame.h <= room_height, "{asked:?}: {corner:?}");
        let size = configured(&rig.told(), window).unwrap().0;
        let as_asked = (size.width, size.height) == asked;
        assert_eq!(as_asked, asked.0 < 1000, "{size:?}");
        rig.0.resize(window, Size { width: 5000, height: 200 }).unwrap();
        assert!(rig.0.corner(window).0 + rig.0.layout(window).frame.w <= room_width);
    }
}

/// The room the news says the app's windows need.
fn needs(news: &[News]) -> Option<Size> {
    news.iter().rev().find_map(|news| match news {
        News::Main { room, .. } => Some(*room),
        _ => None,
    })
}

impl Rig {
    /// A stage whose room is made as large as its windows need, up to `most`.
    fn made_to_measure(most: Size, scale: f64) -> Rig {
        let mut rig = Rig::new(Dress::Dukovo, scale);
        rig.0.input(Input::Most(most));
        rig
    }

    fn make_room(&mut self, (width, height): (u32, u32)) {
        let pixels = |points: u32| (f64::from(points) * self.0.zoom.number()) as u32;
        let room =
            Room { width: pixels(width), height: pixels(height), scale: self.0.zoom.number() };
        self.0.input(Input::Room(room));
        for window in self.0.windows.keys().copied().collect::<Vec<_>>() {
            self.draw(window);
        }
    }

    /// The frame of the window in points: left, top, right and bottom.
    fn frame(&self, window: WindowId) -> [i32; 4] {
        let (at, size) = (self.0.windows[&window].at, self.0.windows[&window].size);
        let theme = &self.0.dressing.theme;
        let (width, height) = Margins::of(theme, Shape::Normal, Bar::Full).around(pair(size));
        [at.0, at.1, at.0 + width, at.1 + height]
    }
}

#[test]
fn windows_stand_side_by_side_in_a_room_that_is_made_for_them() {
    for scale in [1.0, 2.0] {
        let mut rig = Rig::made_to_measure(Size { width: 1600, height: 900 }, scale);
        let app = rig.window();
        let alone = needs(&rig.news()).unwrap();
        rig.make_room((alone.width + 48, alone.height + 48));
        let [left, top, right, bottom] = rig.frame(app);
        assert_eq!((left, top), (24, 24));

        let inspector = rig.open(Role::Toplevel, (600, 500));
        let news = rig.news();
        assert_eq!(asks_for(&news), Some(alone), "the first asks for no more than it did");
        let both = needs(&news).unwrap();
        rig.make_room((both.width + 48, both.height + 48));
        assert_eq!(rig.frame(app), [left, top, right, bottom], "it stays where it was");
        let beside = rig.frame(inspector);
        assert_eq!((beside[0], beside[1]), (right + 24, 24));
        assert_eq!(pair(both), (beside[2] - 24, beside[3] - 24));
        assert_eq!(rig.0.windows[&inspector].size, Size { width: 600, height: 500 });

        rig.0.close(inspector);
        assert_eq!(needs(&rig.news()), Some(alone));
    }
}

#[test]
fn a_room_too_small_for_every_window_shows_all_of_their_buttons() {
    let most = Size { width: 700, height: 500 };
    let mut rig = Rig::made_to_measure(most, 1.0);
    let sizes = [(400, 300), (500, 400), (5000, 5000)];
    let windows = sizes.map(|size| rig.open(Role::Toplevel, size));
    let least = Limits { min: Some(Size { width: 900, height: 200 }), ..Limits::default() };
    assert_eq!(needs(&rig.news()), Some(most));
    rig.make_room((700, 500));
    let frames = windows.map(|window| rig.frame(window));
    for (frame, before) in frames.iter().zip([None].into_iter().chain(frames.iter().map(Some))) {
        let [left, top, right, bottom] = *frame;
        assert!(left >= 0 && top >= 0 && right <= 700 && bottom <= 500, "{frames:?}");
        assert!(before.is_none_or(|before| before[..2] != frame[..2]), "{frames:?}");
    }
    assert_eq!(rig.0.windows[&windows[0]].size, Size { width: 400, height: 300 });
    // One that cannot be so small reaches out of the room on the left.
    rig.0.set_limits(windows[2], least).unwrap();
    let [left, top, right, _] = rig.frame(windows[2]);
    assert!(left < 0 && top >= 0 && right == 700, "{left} {top} {right}");

    // The person moves one, and makes the room larger, and small.
    rig.draw(windows[2]);
    let (from, before) = (rig.bar(windows[1]), rig.frame(windows[1]));
    rig.0.raise(windows[1]);
    rig.drag(from, (40, 30));
    rig.make_room((1500, 900));
    let [left, top, ..] = rig.frame(windows[1]);
    assert_eq!((left, top), (before[0] + 40, before[1] + 30), "it is where the person put it");
    assert!(rig.0.windows[&windows[2]].size.height > 800, "it has what room there is");
    rig.make_room((80, 60));
    let [left, top, ..] = rig.frame(windows[1]);
    assert!(left < 80 && top < 60, "{left} {top}");
}

#[test]
fn an_app_that_was_busy_hears_how_things_are_and_every_press() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let surface = rig.0.surface(window);
    rig.point(PointerKind::Move, (surface.x + 5, surface.y + 5));
    rig.told();
    let key = |code, repeat| {
        Input::Key(KeyEvent {
            window,
            key: dukui_platform::Key::Character("a".into()),
            code,
            text: None,
            latin: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::default(),
            time: Duration::ZERO,
        })
    };
    for step in 0..500 {
        rig.point(PointerKind::Move, (surface.x + step % 300, surface.y + 9));
        rig.0.input(Input::Room(Room { width: 1000 + step as u32, height: 700, scale: 1.5 }));
        rig.0.input(Input::Room(Room { width: 1000 + step as u32, height: 700, scale: 1.0 }));
        rig.0.input(Input::Look(Box::default()));
    }
    for step in 0..500 {
        rig.0.input(key(30, step > 0));
    }
    let surface = rig.0.surface(window);
    for _ in 0..3 {
        rig.point(PointerKind::Move, (surface.x + 20, surface.y + 20));
        rig.point(PointerKind::Move, (surface.x + 30, surface.y + 30));
        rig.point(PRESS, (surface.x + 30, surface.y + 30));
        rig.point(LET_GO, (surface.x + 30, surface.y + 30));
    }
    let told = rig.told();
    assert!(told.len() < 40, "{}", told.len());
    assert_eq!(configured(&told, window).unwrap().0, Size { width: 400, height: 300 });
    let keys = told.iter().filter(|event| matches!(event, Event::Key(_))).count();
    assert_eq!(keys, 2, "the key and that it is held");
    let kinds: Vec<_> = Rig::pointer(&told, window).iter().map(|(kind, ..)| *kind).collect();
    let of = |kind| kinds.iter().filter(|told| **told == kind).count();
    assert_eq!((of(PRESS), of(LET_GO)), (3, 3));
    assert!(of(PointerKind::Move) < 10, "{kinds:?}");
}

#[test]
fn a_press_whose_pointer_is_taken_away_does_nothing() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let surface = rig.0.surface(window);
    let inside = (surface.x + 20, surface.y + 20);
    rig.click(inside);
    rig.told();
    rig.point(PRESS, inside);
    rig.point(PointerKind::Leave, inside);
    let kinds = |told: &[Event]| -> Vec<PointerKind> {
        let kinds = Rig::pointer(told, window).into_iter().map(|(kind, ..)| kind);
        kinds.filter(|kind| *kind != PointerKind::Move).collect()
    };
    assert_eq!(kinds(&rig.told()), [PRESS, PointerKind::Leave]);
    // The button comes up elsewhere, and the pointer is back.
    rig.point(LET_GO, inside);
    rig.point(PointerKind::Move, inside);
    assert_eq!(kinds(&rig.told()), [PointerKind::Enter]);

    rig.point(PRESS, rig.knob(window, Knob::Close));
    rig.point(PointerKind::Leave, (0, 0));
    assert_eq!(rig.0.buttons(window), (None, None));
    let edge = (surface.right() + 2, surface.y + 100);
    rig.point(PRESS, edge);
    rig.point(PointerKind::Move, (edge.0 + 50, edge.1));
    assert!(configured(&rig.told(), window).unwrap().1.resizing);
    rig.point(PointerKind::Leave, edge);
    let told = rig.told();
    assert!(!configured(&told, window).unwrap().1.resizing);
    assert!(!told.contains(&Event::Close(window)));

    rig.point(PRESS, inside);
    rig.0.start_drag(window).unwrap();
    rig.told();
    rig.point(PointerKind::Leave, inside);
    let left = Event::Drag { window, event: DragEvent::Leave };
    assert_eq!(rig.told(), [left, Event::DragEnded(DragEnd::Nowhere)]);
}

#[test]
fn the_pointer_is_told_in_the_window_s_points_and_a_press_holds_it() {
    let mut rig = Rig::new(Dress::Dukovo, 2.0);
    let window = rig.window();
    let surface = rig.0.surface(window);
    rig.told();
    rig.point(PointerKind::Move, (surface.x + 20, surface.y + 40));
    rig.point(PRESS, (surface.x + 20, surface.y + 40));
    rig.point(PointerKind::Move, (surface.x - 200, surface.y + 40));
    rig.point(LET_GO, (surface.x - 200, surface.y + 40));
    let heard = Rig::pointer(&rig.told(), window);
    let wanted = [
        (PointerKind::Enter, 10.0, 20.0),
        (PointerKind::Move, 10.0, 20.0),
        (PRESS, 10.0, 20.0),
        (PointerKind::Move, -100.0, 20.0),
        (LET_GO, -100.0, 20.0),
        (PointerKind::Leave, -100.0, 20.0),
    ];
    assert_eq!(heard, wanted);
}

#[test]
fn a_title_bar_moves_its_window_which_never_leaves_the_room_whole() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let (from, before) = (rig.bar(window), rig.0.corner(window));
    rig.drag(from, (30, -20));
    assert_eq!(rig.0.corner(window), (before.0 + 30, before.1 - 20));
    rig.drag(rig.bar(window), (5000, 5000));
    let corner = rig.0.corner(window);
    assert!(corner.0 < 1000 && corner.1 < 700, "{corner:?}");
    rig.0.input(Input::Room(Room { width: 1100, height: 720, scale: 1.0 }));
    assert_eq!(rig.0.corner(window), corner, "the person put it there");
}

#[test]
fn an_edge_makes_its_window_larger_within_its_limits_and_the_other_edge_stays() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let limits = Limits { max: Some(Size { width: 450, height: 0 }), ..Limits::default() };
    rig.0.set_limits(window, limits).unwrap();
    rig.told();
    let (corner, frame) = (rig.0.corner(window), rig.0.layout(window).frame);
    let right = corner.0 + frame.w;
    let left_edge = (corner.0 + 1, corner.1 + frame.h / 2);
    rig.point(PointerKind::Move, left_edge);
    assert!(rig.news().contains(&News::Cursor(Cursor::Side(crate::desk::Side::Across))));
    rig.point(PRESS, left_edge);
    rig.point(PointerKind::Move, (left_edge.0 - 80, left_edge.1));
    let (size, state) = configured(&rig.told(), window).unwrap();
    assert_eq!((size, state.resizing), (Size { width: 450, height: 300 }, true));
    rig.draw(window);
    assert_eq!(rig.0.corner(window).0 + rig.0.layout(window).frame.w, right);
    rig.point(LET_GO, (left_edge.0 - 80, left_edge.1));
    assert!(!configured(&rig.told(), window).unwrap().1.resizing);
}

#[test]
fn the_buttons_of_a_frame_close_fill_the_room_and_minimize() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    rig.told();
    rig.click(rig.knob(window, Knob::Close));
    assert!(rig.told().contains(&Event::Close(window)));

    rig.click(rig.knob(window, Knob::Maximize));
    let (size, state) = configured(&rig.told(), window).unwrap();
    assert!(state.maximized && size.width == 1000 && size.height < 700, "{size:?}");
    rig.draw(window);
    assert_eq!(rig.0.corner(window), (0, 0));
    rig.click(rig.knob(window, Knob::Maximize));
    let (size, state) = configured(&rig.told(), window).unwrap();
    assert_eq!((size, state.maximized), (Size { width: 400, height: 300 }, false));
    rig.draw(window);

    rig.news();
    rig.click(rig.knob(window, Knob::Minimize));
    assert!(configured(&rig.told(), window).unwrap().1.suspended);
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![], None));
    assert!(rig.news().contains(&News::Minimized(true)));
    // There is no taskbar: the wallpaper brings it back.
    rig.click((5, 5));
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![window], Some(window)));
    assert!(rig.news().contains(&News::Minimized(false)));
    // So does the app.
    rig.click(rig.knob(window, Knob::Minimize));
    rig.news();
    rig.0.activate(window, &Claim::Person).unwrap();
    assert_eq!(rig.0.stack(), [window]);
    assert!(rig.news().contains(&News::Minimized(false)));
}

#[test]
fn where_no_wallpaper_brings_a_window_back_the_picture_is_minimized_in_its_place() {
    let mut rig = Rig::new(Dress::Bare, 1.0);
    let first = rig.window();
    let second = rig.window();
    rig.news();
    rig.click(rig.knob(second, Knob::Minimize));
    assert!(rig.news().contains(&News::Minimized(true)));
    assert_eq!(rig.0.stack(), [first, second], "both are there once the picture is back");
    // It is asked for again the next time, though it did not say it is back.
    rig.click(rig.knob(second, Knob::Minimize));
    assert!(rig.news().contains(&News::Minimized(true)));
}

#[test]
fn a_button_let_go_elsewhere_does_nothing_and_a_double_press_on_the_bar_fills_the_room() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    rig.told();
    let close = rig.knob(window, Knob::Close);
    rig.point(PRESS, close);
    assert_eq!(rig.0.buttons(window), (Some(Knob::Close), Some(Knob::Close)));
    rig.point(PointerKind::Move, (close.0, close.1 + 200));
    assert_eq!(rig.0.buttons(window), (None, None));
    rig.point(LET_GO, (close.0, close.1 + 200));
    assert!(!rig.told().contains(&Event::Close(window)));

    let bar = rig.bar(window);
    rig.click(bar);
    rig.click(bar);
    assert!(configured(&rig.told(), window).unwrap().1.maximized);
}

#[test]
fn a_press_brings_a_window_forward_and_one_kept_above_stays_in_front() {
    let mut rig = Rig::dressed();
    let first = rig.window();
    let second = rig.window();
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![first, second], Some(second)));
    let corner = rig.0.corner(first);
    rig.told();
    rig.click((corner.0 + 60, corner.1 + 5));
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![second, first], Some(first)));
    assert!(!configured(&rig.told(), second).unwrap().1.active);

    rig.0.set_above(second, true).unwrap();
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![first, second], Some(first)));
}

/// A window that ignores its first click knows by this order which press
/// that is.
#[test]
fn a_window_brought_forward_has_the_keyboard_before_it_hears_of_the_press() {
    let mut rig = Rig::dressed();
    let first = rig.window();
    rig.window();
    let corner = rig.0.corner(first);
    rig.told();
    rig.click((corner.0 + 12, corner.1 + 70));
    let told = rig.told();
    let keys =
        told.iter().position(|event| *event == Event::Focus { window: first, focused: true });
    let press = told.iter().position(|event| {
        matches!(event, Event::Pointer(PointerEvent { kind: PointerKind::Button { .. }, .. }))
    });
    assert!(keys.is_some() && press.is_some() && keys < press, "{told:?}");
}

#[test]
fn a_window_nobody_asked_for_opens_behind_and_takes_no_keys() {
    let mut rig = Rig::dressed();
    let first = rig.window();
    let options = WindowOptions {
        size: Size { width: 100, height: 100 },
        claim: Some(Claim::Nobody),
        ..WindowOptions::default()
    };
    let second = rig.0.open(&options).unwrap();
    rig.draw(second);
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![second, first], Some(first)));
    rig.0.activate(second, &Claim::Nobody).unwrap();
    assert_eq!(rig.0.keys, Some(first));
    rig.0.activate(second, &Claim::Person).unwrap();
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![first, second], Some(second)));
}

#[test]
fn keys_and_typed_text_go_to_the_window_with_the_keyboard_alone() {
    let mut rig = Rig::dressed();
    let (_, window) = (rig.window(), rig.window());
    rig.told();
    let key = KeyEvent {
        window: WindowId(0),
        key: dukui_platform::Key::Character("a".into()),
        code: 30,
        text: Some("a".into()),
        latin: Some('a'),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        time: Duration::ZERO,
    };
    rig.0.input(Input::Key(key.clone()));
    let text = dukui_platform::TextInputEvent::Commit("か".into());
    rig.0.input(Input::Text(text.clone()));
    let told = rig.told();
    assert!(matches!(&told[0], Event::Key(told) if told.window == window && told.text == key.text));
    assert_eq!(told[1], Event::TextInput { window, event: text });

    rig.0.input(Input::Focus(false));
    let told = rig.told();
    assert!(told.contains(&Event::Focus { window, focused: false }));
    assert!(!configured(&told, window).unwrap().1.active);
    rig.0.input(Input::Key(key));
    assert_eq!(rig.told(), [], "the picture has no keyboard");
}

#[test]
fn a_key_tells_what_it_prints_before_its_press_and_once() {
    let mut rig = Rig::dressed();
    rig.window();
    let mut told = |code: u32, typed: &str, modifiers: Modifiers| {
        rig.told();
        rig.0.input(Input::Key(KeyEvent {
            window: WindowId(0),
            key: dukui_platform::Key::Character(typed.into()),
            code,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers,
            time: Duration::ZERO,
        }));
        match rig.told().swap_remove(0) {
            Event::KeyPrints(prints) => prints.into_iter().collect::<Vec<_>>(),
            _ => Vec::new(),
        }
    };
    let (none, shift) = (Modifiers::default(), Modifiers { shift: true, ..Modifiers::default() });
    assert_eq!(told(30, "a", none), [], "as on a US keyboard");
    assert_eq!(told(17, "Z", shift), [(17, 'z')]);
    assert_eq!(told(17, "z", none), []);
    assert_eq!(told(3, "2", shift), [], "a sign typed with Shift is not what the key is");
    assert_eq!(told(3, "é", none), [(3, 'é'), (17, 'z')]);
    assert_eq!(told(79, "1", none), [], "the number pad's keys are named");
}

#[test]
fn a_frame_waits_until_the_one_before_it_was_painted() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    assert!(!rig.0.free(window).unwrap());
    rig.0.take_presented();
    rig.0.painted(Duration::from_secs(1));
    assert!(rig.0.free(window).unwrap());
    let told = rig.0.take_presented();
    assert!(matches!(told[0], Event::Presented { frame: 1, time, .. } if time.as_secs() == 1));
    assert_eq!(told[1], Event::Free(window));
    rig.0.painted(Duration::from_secs(2));
    assert_eq!(rig.0.take_presented(), [], "nothing was drawn since");
}

#[test]
fn a_new_scale_is_told_every_window_and_a_picture_that_is_not_seen_suspends_them() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let menu = rig.menu(window, true);
    rig.told();
    rig.0.input(Input::Room(Room { width: 2000, height: 1400, scale: 2.04 }));
    let told = rig.told();
    for of in [window, menu] {
        let scaled = |event: &Event| matches!(event, Event::Configure { window, scale: 2.0, .. } if *window == of);
        assert!(told.iter().any(scaled), "{of:?} in {told:?}");
    }
    rig.0.input(Input::Seen(false));
    assert!(configured(&rig.told(), window).unwrap().1.suspended);
}

#[test]
fn an_app_s_drag_goes_over_its_windows_and_drops_where_that_does_something() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let surface = rig.0.surface(window);
    let at = (surface.x + 10, surface.y + 10);
    assert!(rig.0.start_drag(window).is_err(), "no press holds the pointer");
    for (effect, dropped) in [(Some(DropEffect::Move), true), (None, false)] {
        rig.news();
        rig.point(PRESS, at);
        rig.0.start_drag(window).unwrap();
        rig.told();
        rig.point(PointerKind::Move, (at.0 + 50, at.1));
        assert!(rig.news().contains(&News::Cursor(Cursor::Shape(CursorShape::NotAllowed))));
        rig.0.set_drop(effect);
        rig.point(LET_GO, (at.0 + 50, at.1));
        let told = rig.told();
        let event = DragEvent::Motion { x: 60.0, y: 10.0 };
        assert_eq!(told[0], Event::Drag { window, event });
        let end = if dropped { DragEvent::Drop { x: 60.0, y: 10.0 } } else { DragEvent::Leave };
        assert_eq!(told[1], Event::Drag { window, event: end });
        let end = if dropped { DragEnd::Here } else { DragEnd::Nowhere };
        assert_eq!(told[2], Event::DragEnded(end));
        assert!(matches!(told[3], Event::Pointer(PointerEvent { kind: PointerKind::Enter, .. })));
    }
}

#[test]
fn the_desk_hears_of_the_first_window_what_shows_and_the_field_that_is_typed_in() {
    let mut rig = Rig::new(Dress::Dukovo, 2.0);
    rig.news();
    let window = rig.window();
    let news = rig.news();
    let frame = Margins::of(&rig.0.dressing.theme, Shape::Normal, Bar::Full).around((400, 300));
    let main = |title: &str, edited| News::Main {
        title: title.into(),
        size: size_of(frame),
        room: size_of(frame),
        limits: Limits::default(),
        edited,
    };
    assert!(news.contains(&main("Notes", false)), "{news:?}");
    let area = place::area(rig.0.surface(window));
    let placed = Placed { window, parent: None, title: "Notes".into(), area, keyboard: true };
    assert!(news.contains(&News::Windows(vec![placed])));

    rig.0.set_title(window, "Shopping").unwrap();
    rig.0.set_hints(window, Hints { edited: true, ..Hints::default() }).unwrap();
    assert!(rig.news().contains(&main("Shopping", true)));

    let caret = dukui_platform::Rect { x: 10, y: 20, width: 1, height: 16 };
    let state = TextInputState { caret, ..TextInputState::default() };
    rig.0.set_field(window, Some(&state)).unwrap();
    let caret = Area { x: area.x + 20, y: area.y + 40, width: 2, height: 32 };
    assert_eq!(rig.news(), [News::Field(Some(Field { state, caret }))]);
    rig.0.close(window);
    let news = rig.news();
    assert!(news.contains(&News::Field(None)) && news.contains(&News::Empty), "{news:?}");
}

/// The size the news says the first window asks for.
fn asks_for(news: &[News]) -> Option<Size> {
    news.iter().rev().find_map(|news| match news {
        News::Main { size, .. } => Some(*size),
        _ => None,
    })
}

#[test]
fn the_desk_hears_the_size_the_app_asks_for_and_not_what_was_made_of_it() {
    let size = |width, height| Size { width, height };
    let mut rig = Rig::new(Dress::Bare, 2.0);
    let window = rig.window();
    assert_eq!(asks_for(&rig.news()), Some(size(400, 300)), "the room is 1000 by 700");
    rig.0.input(Input::Room(Room { width: 1200, height: 800, scale: 2.0 }));
    assert_eq!(asks_for(&rig.news()), None);
    rig.0.input(Input::Size(Some(size(500, 350))));
    assert_eq!(asks_for(&rig.news()), Some(size(500, 350)));
    rig.0.input(Input::Size(None));
    assert_eq!(asks_for(&rig.news()), Some(size(400, 300)), "as the app opened it");
    rig.0.input(Input::Size(Some(size(500, 350))));
    assert_eq!(asks_for(&rig.news()), Some(size(500, 350)));
    let limits = Limits { max: Some(size(450, 0)), ..Limits::default() };
    rig.0.set_limits(window, limits).unwrap();
    assert_eq!(asks_for(&rig.news()), Some(size(450, 350)));

    let mut rig = Rig::dressed();
    let window = rig.window();
    let asked = asks_for(&rig.news());
    let edge = rig.0.surface(window);
    rig.drag((edge.right() + 2, edge.y + 100), (80, 0));
    assert!(configured(&rig.told(), window).unwrap().0.width > 400);
    rig.0.set_title(window, "Shopping").unwrap();
    assert_eq!(asks_for(&rig.news()), asked, "the person made it larger");
}

#[test]
fn the_apps_first_window_makes_the_room_and_what_opens_after_it_keeps_to_it() {
    let mut rig = Rig::new(Dress::Bare, 2.0);
    assert_eq!(rig.0.screen(), None);
    rig.open(Role::Toplevel, (1200, 900));
    assert_eq!(asks_for(&rig.news()), Some(Size { width: 1200, height: 900 }));
    assert_eq!(rig.0.screen(), Some(Size { width: 1000, height: 700 }));
}

#[test]
fn the_desk_hears_which_window_has_the_keyboard() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let menu = rig.menu(window, true);
    let keyboard = |rig: &mut Rig| -> Vec<WindowId> {
        let news = rig.news();
        let placed = news.iter().rev().find_map(|news| match news {
            News::Windows(windows) => Some(windows.clone()),
            _ => None,
        });
        let windows = placed.unwrap().into_iter();
        windows.filter(|placed| placed.keyboard).map(|placed| placed.window).collect()
    };
    assert_eq!(keyboard(&mut rig), [menu]);
    rig.0.close(menu);
    assert_eq!(keyboard(&mut rig), [window]);
    rig.0.input(Input::Focus(false));
    assert_eq!(keyboard(&mut rig), []);
}

#[test]
fn whoever_shows_the_stage_is_told_once_until_it_looks() {
    let mut rig = Rig::dressed();
    rig.0.take_stale();
    rig.news();
    assert!(!rig.0.rings().desk);
    let window = rig.window();
    assert!(rig.0.rings().desk);
    rig.draw(window);
    assert!(!rig.0.rings().desk, "it was told, and has not looked");
    rig.news();
    assert!(!rig.0.rings().desk, "it knows that the picture is still to be painted");
    rig.0.set_title(window, "Shopping").unwrap();
    assert!(rig.0.rings().desk, "that is news");
    rig.0.take_stale();
    rig.news();
    assert!(!rig.0.rings().desk);
    rig.draw(window);
    assert!(rig.0.rings().desk, "the picture is another");
}

#[test]
fn what_belonged_to_a_window_that_closed_stands_by_itself() {
    // A menu that is opened anew closes before those placed against it do.
    let mut rig = Rig::dressed();
    let window = rig.window();
    let menu = rig.menu(window, true);
    let submenu = rig.menu(menu, true);
    rig.0.close(menu);
    assert_eq!(rig.0.keys, Some(submenu));
    let placement = Placement { size: Size { width: 90, height: 40 }, ..Placement::default() };
    rig.0.reposition(submenu, &placement).unwrap();
    rig.0.input(Input::Room(Room { width: 1200, height: 900, scale: 1.0 }));
    rig.0.close(submenu);
    assert_eq!(rig.0.keys, Some(window));

    let other = rig.window();
    let dialog = rig.open(Role::Dialog { parent: window, modal: true }, (200, 100));
    rig.news();
    rig.0.close(window);
    rig.0.activate(other, &Claim::Person).unwrap();
    rig.0.activate(dialog, &Claim::Person).unwrap();
    assert_eq!((rig.0.stack(), rig.0.keys), (vec![other, dialog], Some(dialog)));
    assert!(rig.0.is_active(dialog) && !rig.0.is_active(other));
    let parents = |news: &[News]| {
        news.iter().find_map(|news| match news {
            News::Windows(shown) => Some(shown.iter().map(|it| it.parent).collect::<Vec<_>>()),
            _ => None,
        })
    };
    assert_eq!(parents(&rig.news()), Some(vec![None, None]), "nobody is told of what is gone");
}

#[test]
fn whoever_was_held_up_hears_how_it_is_now_and_is_not_told_everything_since() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    rig.news();
    let copied = |byte: usize| Offer {
        contents: vec![Content { mime: "text/plain".into(), bytes: byte.to_ne_bytes().into() }],
        sensitive: false,
    };
    let last = NEWS_MOST + 1;
    for turn in 0..=last {
        rig.0.set_title(window, &turn.to_string()).unwrap();
        rig.0.set_cursor(window, CursorShape::Wait).unwrap();
        rig.0.copied(copied(turn));
        rig.0.open_link("https://dukovo.org/");
        rig.0.rings();
    }
    let news = rig.news();
    assert!(news.len() < NEWS_MOST + 10, "{}", news.len());
    let titles = news.iter().filter_map(|news| match news {
        News::Main { title, .. } => Some(title.clone()),
        _ => None,
    });
    assert_eq!(titles.collect::<Vec<_>>(), [last.to_string()]);
    let copies: Vec<_> = news.iter().filter(|news| matches!(news, News::Copied(_))).collect();
    assert_eq!(copies, [&News::Copied(copied(last))]);
}

#[test]
fn a_tree_of_which_a_part_found_no_room_is_asked_for_anew_and_told_whole() {
    let update = |whole: bool| TreeUpdate {
        nodes: vec![(NodeId(1), Node::new(accesskit::Role::Window))],
        tree: whole.then(|| TreeInfo::new(NodeId(1))),
        tree_id: TreeId::ROOT,
        focus: NodeId(1),
    };
    let trees = |news: Vec<News>| news.into_iter().filter(|it| matches!(it, News::Tree { .. }));
    let mut rig = Rig::dressed();
    let window = rig.window();
    rig.0.input(Input::Read(true));
    for turn in 0..=NEWS_MOST {
        rig.0.access(window, update(turn == 0)).unwrap();
    }
    rig.told();
    assert!(trees(rig.news()).count() < NEWS_MOST + 1, "the last found no room");
    assert_eq!(rig.told(), [Event::TreeWanted { window, wanted: true }]);
    rig.0.access(window, update(false)).unwrap();
    assert_eq!(trees(rig.news()).count(), 0, "it changes a tree that is not whole");
    rig.0.access(window, update(true)).unwrap();
    rig.0.access(window, update(false)).unwrap();
    rig.told();
    let told: Vec<News> = trees(rig.news()).collect();
    let expected = [true, false].map(|whole| News::Tree { window, update: update(whole) });
    assert_eq!(told, expected);
    assert_eq!(rig.told(), [], "all of it is there");
}

#[test]
fn the_window_at_a_place_is_the_one_that_a_press_there_goes_to() {
    let mut rig = Rig::dressed();
    let window = rig.window();
    let corner = rig.0.surface(window);
    let at = (corner.x + 20, corner.y + 30);
    rig.click(at);
    let place = |at: (i32, i32)| rig.0.window_at((f64::from(at.0), f64::from(at.1)));
    assert_eq!(place(at), Some((window, (20.0, 30.0))));
    assert_eq!(place(rig.bar(window)), None, "its title bar is Dukovo's");
    assert_eq!(place((1, 1)), None);
}
