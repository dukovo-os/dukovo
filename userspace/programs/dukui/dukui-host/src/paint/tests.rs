// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dukui_platform::present::stride_of;
use dukui_platform::{
    Commit, Hints, Look, Modifiers, Platform, PointerKind, Presenter, Role, Scheme, Size, WindowId,
    WindowOptions,
};

use super::*;
use crate::desk::{Input, Room};
use crate::icon::Icon;
use crate::stage::Stage;

/// A stage, the presenter its windows are drawn through, and its painter.
struct Rig {
    stage: Stage,
    frames: Box<dyn Presenter>,
    desk: Desk,
    painter: Painter,
    /// Paints all of each picture, with nothing of the one before.
    anew: Painter,
    number: u64,
}

const WIDTH: u32 = 480;
const HEIGHT: u32 = 360;

impl Rig {
    fn new(dress: Dress, scheme: Scheme, scale: f64) -> Rig {
        Rig::with(dress, scheme, scale, &Kit::default())
    }

    fn with(dress: Dress, scheme: Scheme, scale: f64, kit: &Kit) -> Rig {
        let mut stage = Stage::new(dress, Look { scheme, ..Look::default() });
        let (frames, desk) = (stage.presenter().unwrap(), stage.desk());
        desk.input(Input::Room(Room { width: WIDTH, height: HEIGHT, scale }));
        let (painter, anew) = (Painter::new(&desk, kit), Painter::new(&desk, kit));
        Rig { stage, frames, desk, painter, anew, number: 0 }
    }

    fn open(&mut self, role: Role, (width, height): (u32, u32), color: u32) -> WindowId {
        let size = Size { width, height };
        let options =
            WindowOptions { title: "Notes".into(), size, role, ..WindowOptions::default() };
        let window = self.stage.open(&options).unwrap();
        self.fill(window, color, None);
        window
    }

    /// The app fills the window with `color`, or `rows` of it alone.
    fn fill(&mut self, window: WindowId, color: u32, rows: Option<std::ops::Range<u32>>) {
        let (size, scale) = self.desk.shared.with(|server| {
            let scale = server.zoom().number();
            (server.windows[&window].size.pixels(scale), scale)
        });
        let canvas = self.frames.canvas(window, size.width, size.height).unwrap().unwrap();
        let rows = rows.unwrap_or(0..size.height);
        for y in rows.clone() {
            let row = &mut canvas.pixels[y as usize * canvas.stride..][..size.width as usize * 4];
            for pixel in row.as_chunks_mut::<4>().0 {
                *pixel = color.to_ne_bytes();
            }
        }
        let part = Changed { x: 0, y: rows.start, width: size.width, height: rows.len() as u32 };
        self.number += 1;
        let commit = Commit {
            number: self.number,
            damage: &[part],
            covers: false,
            configure: None,
            scale,
            panes: &[],
        };
        self.frames.commit(window, &commit).unwrap();
    }

    fn point(&self, x: f64, y: f64) {
        let modifiers = Modifiers::default();
        self.desk.input(Input::Pointer { kind: PointerKind::Move, x, y, modifiers });
    }

    /// Paints what changed, and checks that it is what is painted anew.
    fn paint(&mut self, after: &str) -> Vec<Changed> {
        let anew = &mut self.anew;
        (anew.whole, anew.framed) = (true, Vec::new());
        self.desk.shared.with(|server| anew.compose(server));
        let before = self.painter.pixels.clone();
        let Some(picture) = self.painter.paint() else {
            assert!(anew.pixels == before, "something changed after {after}");
            return Vec::new();
        };
        let differs = (0..picture.pixels.len()).find(|at| picture.pixels[*at] != anew.pixels[*at]);
        let place = differs.map(|at| (at as u32 % picture.width, at as u32 / picture.width));
        assert_eq!(place, None, "after {after}: the first pixel that is not as painted anew");
        if before.len() == picture.pixels.len() {
            let told = |at: usize| {
                let (x, y) = (at as u32 % picture.width, at as u32 / picture.width);
                let holds = |part: &Changed| {
                    (part.x..part.x + part.width).contains(&x)
                        && (part.y..part.y + part.height).contains(&y)
                };
                picture.changed.iter().any(holds)
            };
            let untold =
                (0..before.len()).find(|at| before[*at] != picture.pixels[*at] && !told(*at));
            assert_eq!(untold, None, "a change that is not told after {after}");
        }
        picture.changed
    }

    fn pixel(&self, x: i32, y: i32) -> u32 {
        self.painter.pixels[(y * WIDTH as i32 + x) as usize]
    }

    fn area(&self, window: WindowId) -> Rect {
        self.desk.shared.with(|server| server.surface(window))
    }
}

/// An opaque color, and one that lets half of what is beneath through.
const RED: u32 = 0xffc0_2010;
const GREEN: u32 = 0xff20_a040;
const HALF: u32 = 0x8000_0060;

#[test]
fn whatever_changes_the_picture_is_as_one_painted_anew() {
    for (scheme, scale) in [
        (Scheme::Dark, 1.0),
        (Scheme::Light, 1.25),
        (Scheme::HighContrast, 1.0),
        (Scheme::Dark, 2.0),
    ] {
        let mut rig = Rig::new(Dress::Dukovo, scheme, scale);
        let side = |points: f64| (points / scale) as u32;
        rig.paint("nothing");
        let first = rig.open(Role::Toplevel, (side(260.0), side(150.0)), RED);
        rig.paint("a window opened");
        let second = rig.open(Role::Toplevel, (side(200.0), side(120.0)), GREEN);
        rig.paint("a second one opened");
        rig.fill(first, HALF, Some(10..40));
        rig.paint("the one behind drew a part");
        rig.fill(second, HALF, Some(0..30));
        rig.paint("the front one drew a part");
        let role = Role::Dialog { parent: second, modal: true };
        let dialog = rig.open(role, (side(120.0), side(60.0)), GREEN);
        rig.paint("a dialog opened");
        rig.stage.set_title(second, "Shopping").unwrap();
        rig.paint("a title changed");
        let area = rig.area(first);
        rig.point(f64::from(area.right() - 8), f64::from(area.y - 10));
        rig.paint("the pointer is on a button");
        rig.stage.close(dialog);
        rig.paint("the dialog closed");
        rig.stage.activate(first, dukui_platform::Claim::Person).unwrap();
        rig.paint("the first came forward");
        rig.stage.resize(first, Size { width: side(180.0), height: side(100.0) }).unwrap();
        rig.fill(first, RED, None);
        rig.paint("it is smaller");
        rig.stage.set_hints(first, Hints { edited: true, ..Hints::default() }).unwrap();
        rig.paint("it has changes not saved");
        rig.desk.input(Input::Look(Box::new(Look { scheme: Scheme::Light, ..Look::default() })));
        rig.paint("the light theme");
        rig.desk.input(Input::Focus(false));
        rig.paint("the picture lost the keyboard");
        rig.stage.close(first);
        rig.paint("the first closed");
        assert_eq!(rig.paint("nothing"), []);
    }
}

#[test]
fn an_app_that_draws_a_line_has_that_line_painted_and_no_more() {
    let mut rig = Rig::new(Dress::Dukovo, Scheme::Dark, 1.0);
    let window = rig.open(Role::Toplevel, (200, 100), RED);
    rig.paint("a window opened");
    // Far from the frame, whose glass would look at what is beneath it: a
    // window's own pixels are not.
    rig.fill(window, GREEN, Some(50..52));
    let area = rig.area(window);
    let side = |length: i32| length as u32;
    let line = Changed { x: side(area.x), y: side(area.y + 50), width: 200, height: 2 };
    assert_eq!(rig.paint("a line"), [line]);
}

#[test]
fn a_window_lies_over_the_wallpaper_in_its_frame_and_lets_through_what_it_does_not_cover() {
    let mut rig = Rig::new(Dress::Dukovo, Scheme::Dark, 1.0);
    rig.paint("nothing");
    let ground = rig.painter.pixels.clone();
    let window = rig.open(Role::Toplevel, (200, 100), HALF);
    rig.paint("a window opened");
    let area = rig.area(window);
    let (x, y) = (area.x + 100, area.y + 50);
    let under = ground[(y * WIDTH as i32 + x) as usize];
    assert_eq!(rig.pixel(x, y), laid(HALF, under));
    assert_ne!(rig.pixel(x, area.y - 10), ground[((area.y - 10) * WIDTH as i32 + x) as usize]);
    assert_eq!(rig.pixel(1, 1), ground[WIDTH as usize + 1], "far from the window");
}

#[test]
fn a_window_whose_dialog_shows_is_dimmed_and_striped_in_high_contrast() {
    for scheme in [Scheme::Dark, Scheme::HighContrast] {
        let mut rig = Rig::new(Dress::Dukovo, scheme, 1.0);
        let window = rig.open(Role::Toplevel, (200, 100), GREEN);
        rig.open(Role::Dialog { parent: window, modal: true }, (100, 40), RED);
        rig.paint("a dialog opened");
        let area = rig.area(window);
        let row: Vec<u32> = (0..16).map(|x| rig.pixel(area.x + 20 + x, area.y + 80)).collect();
        if scheme == Scheme::Dark {
            let dimmed = laid(u32::from(window_frame::veil::COVER) << 24, GREEN);
            assert!(row.iter().all(|pixel| *pixel == dimmed), "{row:x?}");
        } else {
            for shown in [GREEN, 0xff00_0000, 0xffff_ffff] {
                assert!(row.contains(&shown), "{shown:x} in {row:x?}");
            }
        }
    }
}

#[test]
fn a_frame_has_the_app_s_icon_or_the_one_its_window_names() {
    /// A dot, which leaves the corners of its square free.
    const DOT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">
        <circle cx="8" cy="8" r="4" fill="#12ab34"/></svg>"##;
    let dot = 0xff12_ab34;
    for scale in [1.0, 2.0] {
        let kit = Kit { icon: Icon::new(DOT.into()), resources: None };
        let mut rig = Rig::with(Dress::Dukovo, Scheme::HighContrast, scale, &kit);
        let window = rig.open(Role::Toplevel, (200, 80), 0xffff_ffff);
        rig.paint("it opened");
        let square = |rig: &Rig| {
            let (icon, corner) =
                rig.desk.shared.with(|server| (server.layout(window).icon, server.corner(window)));
            let icon = icon.moved(corner.0, corner.1);
            let across = |y| (icon.x..icon.right()).map(move |x| (x, y));
            let places = (icon.y..icon.bottom()).flat_map(across);
            let pixels: Vec<u32> = places.map(|(x, y)| rig.pixel(x, y)).collect();
            (rig.pixel(icon.x + icon.w / 2, icon.y + icon.h / 2), pixels)
        };
        let (middle, own) = square(&rig);
        assert_eq!(middle, dot);
        // Above the dot nothing of another icon shows.
        let above = |pixels: &[u32]| {
            pixels[..pixels.len() / 5].iter().filter(|pixel| **pixel != pixels[0]).count()
        };
        assert_eq!(above(&own), 0);

        // The set is not there, so the window has the one of any window.
        rig.stage.set_icon(window, "edit-find").unwrap();
        rig.paint("its icon is another");
        let (_, other) = square(&rig);
        assert!(!other.contains(&dot) && above(&other) > 0);
    }
}

#[test]
fn with_no_dress_the_picture_is_the_app_s_pixels() {
    let mut rig = Rig::new(Dress::Bare, Scheme::Dark, 1.0);
    rig.open(Role::Toplevel, (1, 1), GREEN);
    rig.paint("a window opened");
    assert!(rig.painter.pixels.iter().all(|pixel| *pixel == GREEN));
    let again = rig.painter.again();
    let all = Changed { x: 0, y: 0, width: WIDTH, height: HEIGHT };
    assert_eq!((again.changed.as_slice(), again.pixels.len()), (&[all][..], 480 * 360));
}

#[test]
fn a_pixel_is_laid_over_another_as_the_frames_reckon_it() {
    for under in [0xff00_0000_u32, 0xffff_ffff, 0xff12_80fe, 0xff7f_0180] {
        for over in [0, HALF, RED, 0x0100_0001, 0xfe80_fe00, 0x20ff_ffff] {
            let [blue, green, red, _] = under.to_le_bytes();
            let shown = window_frame::shown_over(u32::to_le_bytes(over), [red, green, blue]);
            let wanted = u32::from_be_bytes([0xff, shown[0], shown[1], shown[2]]);
            assert_eq!(laid(over, under), wanted, "{over:08x} over {under:08x}");
        }
    }
}

#[test]
fn the_rows_of_a_window_may_have_room_between_them() {
    // The rows of a frame are longer than its pixels, at most widths.
    assert!(stride_of(201) > 201 * 4);
    let mut rig = Rig::new(Dress::Dukovo, Scheme::Dark, 1.0);
    let window = rig.open(Role::Toplevel, (201, 50), GREEN);
    rig.paint("a window opened");
    let area = rig.area(window);
    for (x, y) in [(0, 0), (200, 0), (100, 49)] {
        assert_eq!(rig.pixel(area.x + x, area.y + y) | 0xff00_0000, GREEN, "{x}, {y}");
    }
}
