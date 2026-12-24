// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Frames of glass (windowd.json(5), `look.frame`; ADR 0879): what
//! lies beneath a frame shows through it, blurred, and is looked at
//! again only when it changes.

use input::abi::{KEY_DOWN, KEY_ESC, KEY_LEFTALT, KEY_SPACE, KEY_UP};
use window_frame::letters::Fixed;
use window_frame::theme::{Chosen, Scheme, Source};
use window_frame::{Bar, Beneath, Canvas, Layout, Look, Rect, Shape, Theme, Zoom, backdrop};

use super::managed::menu;
use super::screens::set;
use super::zoomed::step;
use super::{Program, World, look, wide};
use crate::clients::Kind;
use crate::look::Places;
use crate::screens::BACKGROUND;
use crate::settings::Looks;

/// The window behind, which is bright, and the one in front of it,
/// which lies across it and reaches past it at both sides: on a
/// screen of 1024 by 768 the frame behind is at (407, 213) and is 210
/// by 341, and the one in front at (359, 345) and 370 by 141.
const BEHIND: ((u32, u32), u8) = ((200, 300), 240);
const FRONT: ((u32, u32), u8) = ((360, 100), 40);

/// How many steps of sixteen points up the window in front is carried
/// for nothing of it to be within the blur's reach of where it was,
/// nor anything of where it was within the blur's reach of it.
const AWAY: usize = 18;

/// Has the desktop drawn as `looks` has it, with nothing fading as on
/// every test's desktop.
pub(super) fn dress(world: &mut World, looks: Looks) {
    let places =
        Places { themes: Vec::new(), pointers: Vec::new(), fonts: "/no/fonts/here".into() };
    let looks = Looks { still: true, ..looks };
    let (dress, _) = world.desktop.dress().as_set(&looks, &places);
    world.desktop.dress_in(dress);
    world.settle();
}

/// Has the frames be of glass.
fn glaze(world: &mut World) {
    dress(world, Looks { glass: true, ..Looks::default() });
}

/// The built-in theme of `scheme` read for frames of glass.
fn glass(scheme: Scheme) -> Theme {
    let source = Source::built_in();
    source.theme(Chosen { glass: true, ..source.chosen(scheme, None, None) })
}

/// The frame of a window of `size` laid out from `theme`, and where
/// the corner of its box is on a screen of 1024 by 768 for the window
/// that shows after `before` others: in the middle, a step down and
/// to the right for each.
fn frame_of(theme: &Theme, (width, height): (u32, u32), before: i32) -> (Layout, (i32, i32)) {
    let layout = Layout::of(theme, (width as i32, height as i32), Shape::Normal, Bar::Full, None);
    let step = before * 32;
    (layout, ((1024 - layout.frame.w) / 2 + step, (768 - layout.frame.h) / 2 + step))
}

/// A frame of `layout` drawn whole from `theme`, over the desktop's
/// own colour.
fn whole(theme: &Theme, layout: &Layout, look: &Look<'_>) -> (Rect, Vec<u8>) {
    let bounds = layout.bounds();
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    let canvas = &mut Canvas::over(bounds, &mut drawn);
    window_frame::draw::frame(theme, &Fixed::new(), layout, look, canvas);
    (bounds, drawn)
}

/// The pixels of `band` of the plane whose corner is at `corner` of a
/// picture `width` wide, as [`Beneath::of`] takes them. What is off
/// the picture is the desktop's own colour.
fn seen_in(shows: &[u8], width: i32, corner: (i32, i32), band: Rect) -> Vec<u32> {
    let height = (shows.len() / 4) as i32 / width;
    let places = (band.y..band.bottom()).flat_map(|y| (band.x..band.right()).map(move |x| (x, y)));
    let [red, green, blue] = BACKGROUND.map(u32::from);
    let colour = |(x, y): (i32, i32)| {
        let (column, row) = (corner.0 + x, corner.1 + y);
        if !(0..width).contains(&column) || !(0..height).contains(&row) {
            return 0xff00_0000 | red << 16 | green << 8 | blue;
        }
        let at = ((row * width + column) * 4) as usize;
        let part = |part: usize| u32::from(shows[at + part]);
        0xff00_0000 | part(2) << 16 | part(1) << 8 | part(0)
    };
    places.map(colour).collect()
}

/// Fails unless the first screen shows, in each strip of the frame of
/// `layout` whose box's corner is at `corner`, the frame as it is
/// drawn from `theme` over the blurred picture of what `under`, a
/// picture of the screen without the window, has there.
fn shows_glass_over(
    world: &mut World,
    under: &(u32, Vec<u8>),
    theme: &Theme,
    (layout, corner): (&Layout, (i32, i32)),
    look: &Look<'_>,
) {
    let pane = theme.pane.expect("a theme read for frames of glass");
    let which = usize::from(!look.active);
    for strip in layout.strips() {
        let band = backdrop::band(strip, pane.blur);
        let seen = seen_in(&under.1, under.0 as i32, corner, band);
        let beneath =
            Beneath::of(band, &seen, pane.blur, pane.saturate[which], pane.brighten[which]);
        let mut drawn = vec![0; Canvas::bytes_of(&strip)];
        let canvas = &mut Canvas::over(strip, &mut drawn);
        window_frame::draw::frame_over(theme, &Fixed::new(), layout, look, &beneath, canvas);
        // At its round corners the frame lets what is around it show.
        world.shows_drawn((strip, &drawn), corner, &[layout.content], false);
    }
}

/// A desktop with frames of glass and two windows, the one in front
/// lying across the bright one behind it.
fn two_windows() -> (World, Program, Program) {
    let mut world = World::one_screen();
    glaze(&mut world);
    let behind = world.program();
    world.ask(&behind, |client| client.show_plain(BEHIND.0, BEHIND.1).unwrap());
    world.settle();
    let front = world.program();
    world.ask(&front, |client| client.show_plain(FRONT.0, FRONT.1).unwrap());
    world.settle();
    (world, behind, front)
}

/// The colour the first screen shows at `at`.
fn colour(world: &mut World, (x, y): (i32, i32)) -> [u8; 3] {
    world.colour(x as u32, y as u32)
}

/// Fails if anything is drawn or due in a hundred turns once `programs`
/// have answered what windowd asked them.
fn rests(world: &mut World, programs: &[&Program]) {
    programs.iter().for_each(|program| world.pongs(program));
    let before = world.showed();
    for _ in 0..100 {
        world.turn();
        assert_eq!(world.desktop.due(world.now()), None);
    }
    assert_eq!(world.showed(), before);
}

#[test]
fn a_frame_of_glass_over_the_bare_desktop_is_glass_over_the_desktop_s_colour() {
    for (scale, area) in [("1", (1024, 768)), ("1.5", (683, 512))] {
        let mut world = World::one_screen();
        set(&mut world, &format!(r#"{{"screens": {{"virtio0/0": {{"scale": {scale}}}}}}}"#));
        glaze(&mut world);
        let program = world.program();
        world.ask(&program, |client| client.show_plain(FRONT.0, FRONT.1).unwrap());
        world.settle();
        let zoom = Zoom::of(scale.parse().unwrap()).unwrap();
        let theme = glass(Scheme::Dark).zoomed(zoom);
        let surface = zoom.size((FRONT.0.0 as i32, FRONT.0.1 as i32));
        let layout = Layout::of(&theme, surface, Shape::Normal, Bar::Full, None);
        // The frame, its shadow and the warm light around it, every
        // pixel: over the desktop's colour, as the frame library has a
        // frame over nothing else.
        let (points, _) = frame_of(&glass(Scheme::Dark), FRONT.0, 0);
        let corner = ((area.0 - points.frame.w) / 2, (area.1 - points.frame.h) / 2);
        let pixel = |points: i32| (f64::from(points) * zoom.number()).round() as i32;
        let (bounds, drawn) = whole(&theme, &layout, &look(true));
        let corner = (pixel(corner.0), pixel(corner.1));
        world.shows_drawn((bounds, &drawn), corner, &[layout.content], true);
        // It is not the frame that is not of glass, and at rest
        // nothing more is drawn.
        let (_, basic) = whole(&Theme::basic().zoomed(zoom), &layout, &look(true));
        assert_ne!(drawn, basic);
        rests(&mut world, &[&program]);
    }
}

#[test]
fn another_title_on_a_frame_of_glass_leaves_the_frame_as_if_drawn_whole_with_it() {
    let mut world = World::one_screen();
    glaze(&mut world);
    let program = world.program();
    world.ask(&program, |client| client.show_plain(FRONT.0, FRONT.1).unwrap());
    world.settle();
    let theme = glass(Scheme::Dark);
    let (layout, corner) = frame_of(&theme, FRONT.0, 0);
    for title in ["A longer name", "Short", "A name so long that the title bar has no room for it"]
    {
        world.ask(&program, |client| client.title(title)).unwrap();
        world.settle();
        let (bounds, drawn) = whole(&theme, &layout, &Look { title, ..look(true) });
        world.shows_drawn((bounds, &drawn), corner, &[layout.content], true);
    }
}

#[test]
fn what_lies_under_a_frame_of_glass_shows_through_it_blurred() {
    let (mut world, back, front) = two_windows();
    let theme = glass(Scheme::Dark);
    let (layout, corner) = frame_of(&theme, FRONT.0, 1);
    let (behind, behind_at) = frame_of(&theme, BEHIND.0, 0);
    assert_eq!((corner, behind_at), ((359, 345), (407, 213)));
    // The frame's bottom edge lies over the bright window's content
    // in its middle, and its right edge over the bare desktop.
    let over_bright = (corner.0 + 150, corner.1 + layout.frame.h - 2);
    let over_desktop = (corner.0 + layout.frame.w - 3, corner.1 + layout.frame.h / 2);
    assert!(over_desktop.0 > behind_at.0 + behind.frame.w + 100);
    let (bright, dark) = (colour(&mut world, over_bright), colour(&mut world, over_desktop));
    assert!(bright[0] > dark[0] + 60 && bright[1] > dark[1] + 60, "{bright:?} {dark:?}");
    // What it shows is no one colour: the bright window's edge is
    // spread along the frame's.
    let near_edge = (behind_at.0 - corner.0 + 4, layout.frame.h - 2);
    let spread = colour(&mut world, (corner.0 + near_edge.0, corner.1 + near_edge.1));
    assert!(
        dark[1] + 20 < spread[1] && spread[1] + 20 < bright[1],
        "{dark:?} {spread:?} {bright:?}"
    );

    // Carried away, the window leaves what was under it to be seen;
    // there and back, it is drawn over just what the screen has under
    // it, blurred.
    let at_home = world.shows(0);
    step(&mut world, KEY_UP, AWAY);
    let away = (corner.0, corner.1 - 16 * AWAY as i32);
    shows_glass_over(&mut world, &at_home, &theme, (&layout, away), &look(true));
    let gone = world.shows(0);
    step(&mut world, KEY_DOWN, AWAY);
    shows_glass_over(&mut world, &gone, &theme, (&layout, corner), &look(true));
    rests(&mut world, &[&back, &front]);
}

#[test]
fn a_frame_of_glass_is_drawn_again_when_what_lies_under_it_changes_and_not_otherwise() {
    let (mut world, behind, front) = two_windows();
    let theme = glass(Scheme::Dark);
    let (layout, corner) = frame_of(&theme, FRONT.0, 1);
    rests(&mut world, &[&behind, &front]);

    // The window behind draws itself dark: the frame in front of it is
    // dark there too, at the next frame.
    let over = (corner.0 + 150, corner.1 + layout.frame.h - 2);
    let bright = colour(&mut world, over);
    world.ask(&behind, |client| client.repaint(30).unwrap());
    world.settle();
    let dark = colour(&mut world, over);
    assert!(bright[0] > dark[0] + 60 && bright[1] > dark[1] + 60, "{bright:?} {dark:?}");
    // And what it is drawn over is what is under it now: the screen
    // as it shows with the window in front carried away.
    step(&mut world, KEY_UP, AWAY);
    let gone = world.shows(0);
    step(&mut world, KEY_DOWN, AWAY);
    shows_glass_over(&mut world, &gone, &theme, (&layout, corner), &look(true));
    assert_eq!(colour(&mut world, over), dark);
    rests(&mut world, &[&behind, &front]);
}

#[test]
fn the_frame_behind_one_of_glass_is_glass_too() {
    let (mut world, _behind, _front) = two_windows();
    let theme = glass(Scheme::Dark);
    // The window behind is over the bare desktop, and is not the one
    // the person works in: its frame is that glass, whole.
    let (behind, behind_at) = frame_of(&theme, BEHIND.0, 0);
    let (front, front_at) = frame_of(&theme, FRONT.0, 1);
    let (bounds, drawn) = whole(&theme, &behind, &look(false));
    // The window in front and what it draws around itself are not
    // looked at.
    let reach = theme.pane.unwrap().reach();
    let covered = Rect::new(
        front_at.0 - behind_at.0 - reach[0],
        front_at.1 - behind_at.1 - reach[1],
        front.frame.w + reach[0] + reach[2],
        front.frame.h + reach[1] + reach[3],
    );
    world.shows_drawn((bounds, &drawn), behind_at, &[behind.content, covered], true);
}

#[test]
fn high_contrast_and_an_elevated_window_s_frame_let_nothing_show_through() {
    // High contrast has no glass, whatever the frames are set to.
    let mut world = World::one_screen();
    dress(&mut world, Looks { glass: true, scheme: Scheme::HighContrast, ..Looks::default() });
    let program = world.program();
    world.ask(&program, |client| client.show_plain(FRONT.0, FRONT.1).unwrap());
    world.settle();
    let source = Source::built_in();
    let plain = source.theme(source.chosen(Scheme::HighContrast, None, None));
    assert_eq!(glass(Scheme::HighContrast), plain);
    let (layout, corner) = frame_of(&plain, FRONT.0, 0);
    let (bounds, drawn) = whole(&plain, &layout, &look(true));
    world.shows_drawn((bounds, &drawn), corner, &[layout.content], false);
    drop(program);

    // An elevated program's window over a bright one: its frame is
    // the same over anything.
    let mut world = World::one_screen();
    glaze(&mut world);
    let behind = world.program();
    world.ask(&behind, |client| client.show_plain(BEHIND.0, BEHIND.1).unwrap());
    world.settle();
    let root = world.program_as(Kind::Elevated);
    world.ask(&root, |client| client.show_plain(FRONT.0, FRONT.1).unwrap());
    world.settle();
    let theme = glass(Scheme::Dark);
    let (layout, corner) = frame_of(&theme, FRONT.0, 1);
    let elevated = Look { elevated: true, ..look(true) };
    for strip in layout.strips() {
        let mut drawn = vec![0; Canvas::bytes_of(&strip)];
        let canvas = &mut Canvas::over(strip, &mut drawn);
        window_frame::draw::frame(&theme, &Fixed::new(), &layout, &elevated, canvas);
        world.shows_drawn((strip, &drawn), corner, &[layout.content], false);
    }
    rests(&mut world, &[&behind, &root]);
}

#[test]
fn on_glass_the_window_menu_is_solid_and_casts_a_soft_shadow() {
    let mut world = World::one_screen();
    glaze(&mut world);
    let program = world.program();
    world.ask(&program, |client| client.show_plain(FRONT.0, FRONT.1).unwrap());
    world.settle();
    let theme = glass(Scheme::Dark);
    let (layout, corner) = frame_of(&theme, FRONT.0, 0);
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    let entries = menu(false);
    let width = wide(&entries);
    let size = window_frame::panel::place(&theme, width, &entries).size;
    let all = Rect::new(0, 0, size.0, size.1);
    let mut drawn = vec![0; Canvas::bytes_of(&all)];
    let canvas = &mut Canvas::over(all, &mut drawn);
    window_frame::panel::draw(&theme, &Fixed::new(), width, &entries, None, canvas);
    let under_bar = (corner.0, corner.1 + layout.bar_rows());
    world.shows_drawn((all, &drawn), under_bar, &[], false);
    // Its shadow darkens the window's own pixels beside it, less and
    // less of it outwards.
    let soft = theme.pane.unwrap().boxes;
    let row = under_bar.1 + 40;
    let content_ends = corner.0 + layout.content.right();
    assert!(under_bar.0 + size.0 + soft.blur < content_ends);
    let beside: Vec<u8> = (2..soft.blur)
        .map(|far| colour(&mut world, (under_bar.0 + size.0 + far, row))[0])
        .collect();
    assert!(beside[0] < FRONT.1 - 5, "{beside:?}");
    assert!(beside.is_sorted(), "{beside:?}");
    world.tap(KEY_ESC);
    world.settle();
    assert_eq!(colour(&mut world, (under_bar.0 + size.0 + 2, row)), [FRONT.1; 3]);
}
