// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two pictures compared: what differs, the line by pointer and keys, the
//! reader, both moving together, which side is which, and their picture.

use dukui_platform::{Button, PointerKind};
use dukui_render::image::{Alpha, Image};

use crate::access::{Action, Role};
use crate::layout::Transform;
use crate::testing::{Modifiers, TestApp};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, PictureDifference,
    SetsValue, Text, picture_compare,
};

/// A picture of `width` by `height` of one color, with a square of another
/// over its top left `corner` pixels.
fn picture(width: u16, height: u16, corner: u16, mark: [u8; 3]) -> Image {
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let [r, g, b] = if x < corner && y < corner { mark } else { [60, 120, 180] };
            [r, g, b, 255]
        })
        .collect();
    Image::new(width, height, pixels, Alpha::Straight).expect("as many pixels as it says")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Beside,
    Slider,
    Difference,
    Working,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    View(Transform),
    Line(f64),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::View(_) => "compare.view",
            Act::Line(_) => "compare.line",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

impl SetsValue<Transform> for Act {
    fn with_value(self, value: Transform) -> Act {
        Act::View(value)
    }
}

struct Compare {
    way: Way,
    view: Transform,
    line: f64,
    locked: bool,
    old: Image,
    new: Image,
    difference: PictureDifference,
}

impl Component for Compare {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let pictures = picture_compare(&self.old, &self.new, &self.view, Act::View);
        match self.way {
            Way::Beside => pictures,
            Way::Slider => pictures.slider(self.line, Act::Line),
            Way::Difference => pictures.difference(Some(&self.difference)),
            Way::Working => pictures.difference(None),
        }
        .into_element()
    }

    fn command_state(&self, command: &Act) -> CommandState {
        match command {
            Act::Line(_) if self.locked => {
                CommandState::unavailable(Text::verbatim("Still loading"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<Compare>) {
        match command {
            Act::View(view) => self.view = view,
            Act::Line(line) => self.line = line,
        }
    }
}

fn compare(way: Way, locked: bool) -> TestApp {
    shown(way, |compare| compare.locked = locked)
}

/// The two pictures in `way`, with what `with` changes of it.
fn shown(way: Way, with: impl FnOnce(&mut Compare)) -> TestApp {
    let old = picture(250, 200, 100, [240, 220, 160]);
    let new = picture(300, 200, 100, [180, 210, 250]);
    let difference = PictureDifference::of(&old, &new);
    let view = Transform::default();
    let mut compare = Compare { way, view, line: 0.5, locked: false, old, new, difference };
    with(&mut compare);
    let mut app = TestApp::showing(compare);
    app.resize(360, 240);
    app
}

const LINE: &str = "Line between before and after";

#[test]
fn a_pixel_differs_where_the_colors_do_or_only_one_picture_has_it() {
    let (one, other) = (picture(10, 10, 5, [0, 0, 0]), picture(10, 10, 5, [9, 9, 9]));
    assert_eq!(PictureDifference::of(&one, &other).share(), Some(0.25));
    assert_eq!(PictureDifference::of(&one, &one).share(), Some(0.0));
    let wider = picture(20, 10, 5, [0, 0, 0]);
    assert_eq!(PictureDifference::of(&one, &wider).share(), Some(0.5));
}

#[test]
fn what_is_clear_is_the_same_whatever_its_color_was() {
    let clear = |color: u8| {
        Image::new(2, 1, vec![color, 0, 0, 0, 9, 9, 9, 255], Alpha::Straight).expect("a picture")
    };
    assert_eq!(PictureDifference::of(&clear(0), &clear(200)).share(), Some(0.0));
}

#[test]
fn a_picture_that_grew_one_way_and_shrank_the_other_covers_both() {
    // 20 by 10 and 10 by 20, alike in the 10 by 10 they share.
    let (wide, tall) = (picture(20, 10, 0, [0; 3]), picture(10, 20, 0, [0; 3]));
    let share = PictureDifference::of(&wide, &tall).share().expect("small");
    assert!((share - 200.0 / 300.0).abs() < 1e-9, "the corner neither has is in no count");
}

#[test]
fn one_pixel_of_a_large_picture_is_marked_and_no_more_than_little_is_said() {
    let plain = |changed: Option<usize>| {
        let mut pixels = vec![255; 5_000 * 300 * 4];
        if let Some(at) = changed {
            pixels[at * 4] = 0;
        }
        Image::new(5_000, 300, pixels, Alpha::Straight).expect("a picture")
    };
    let found = PictureDifference::of(&plain(None), &plain(Some(299 * 5_000 + 4_999)));
    let marks = found.marks().expect("small enough");
    let marked: Vec<usize> = marks
        .image
        .drawn_pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, mark)| mark[3] > 0)
        .map(|(at, _)| at)
        .collect();
    let (width, height) = (usize::from(marks.image.width()), usize::from(marks.image.height()));
    assert_eq!((width, height), (1_667, 100), "a mark for 3 pixels across and down");
    assert_eq!(marked, [width * height - 1], "the last one");
    let mut app = shown(Way::Difference, |compare| compare.difference = found);
    assert!(app.has(Role::Label, "Less than 1% differs"));
}

#[test]
fn nearly_all_is_not_told_as_all() {
    let (black, mut pixels) = (picture(20, 20, 20, [0; 3]), vec![255; 20 * 20 * 4]);
    pixels[..4].copy_from_slice(&[0, 0, 0, 255]);
    let other = Image::new(20, 20, pixels, Alpha::Straight).expect("a picture");
    let found = PictureDifference::of(&black, &other);
    let mut app = shown(Way::Difference, |compare| compare.difference = found);
    assert!(app.has(Role::Label, "99% differs"));
}

#[test]
fn pictures_that_cover_more_than_64_megapixels_are_not_compared() {
    let (wide, tall) = (picture(u16::MAX, 1, 0, [0; 3]), picture(1, 1000, 0, [0; 3]));
    assert_eq!(PictureDifference::of(&wide, &tall).share(), None);
}

#[test]
fn what_differs_is_said_and_so_are_two_sizes() {
    let mut app = compare(Way::Difference, false);
    assert!(app.has(Role::Label, "33% differs"));
    assert!(app.has(Role::Label, "Before 250 × 200 pixels, after 300 × 200 pixels"));
    drop(app);
    let mut app = compare(Way::Working, false);
    assert!(app.has(Role::Label, "Comparing…"));
}

#[test]
fn the_line_follows_the_arrows_and_a_drag() {
    let mut app = compare(Way::Slider, false);
    app.find(Role::Slider, LINE).perform(Action::Focus);
    app.press("Right");
    assert_eq!(app.find(Role::Slider, LINE).value(), "51%");
    app.press("Shift+Left");
    assert_eq!(app.find(Role::Slider, LINE).value(), "41%");
    app.press("PageUp");
    assert_eq!(app.find(Role::Slider, LINE).value(), "51%");
    let [x, y, width, height] = app.find(Role::Slider, LINE).place().expect("shows");
    let middle = f64::from(y) + f64::from(height) / 2.0;
    app.press_at((f64::from(x) + f64::from(width) / 2.0, middle));
    app.drag_to((f64::from(x) + f64::from(width) / 2.0 - 75.0, middle));
    app.release_at((f64::from(x) + f64::from(width) / 2.0 - 75.0, middle));
    assert_eq!(app.find(Role::Slider, LINE).value(), "25%");
}

/// The middle of what the slider covers in the window.
fn middle(app: &mut TestApp) -> (f64, f64) {
    let [x, y, width, height] = app.find(Role::Slider, LINE).place().expect("shows");
    (f64::from(x) + f64::from(width) / 2.0, f64::from(y) + f64::from(height) / 2.0)
}

#[test]
fn another_button_than_the_first_leaves_the_line() {
    let mut app = compare(Way::Slider, false);
    let (x, y) = middle(&mut app);
    for pressed in [true, false] {
        let button = PointerKind::Button { button: Button::Secondary, pressed };
        app.pointer(button, (x - 75.0, y), Modifiers::NONE);
    }
    assert_eq!(app.find(Role::Slider, LINE).value(), "50%");
}

#[test]
fn a_drag_while_zoomed_moves_the_line_near_it_and_the_pictures_elsewhere() {
    let view = Transform { scale: 4.0, ..Transform::default() };
    let mut app = shown(Way::Slider, |compare| compare.view = view);
    let (x, y) = middle(&mut app);
    // 30 pixels of the window from the line are far, though they are less
    // than the grip's width in the picture.
    for from in [x + 30.0, x + 70.0] {
        app.press_at((from, y));
        app.drag_to((from + 40.0, y));
        app.release_at((from + 40.0, y));
    }
    assert_eq!(app.find(Role::Slider, LINE).value(), "50%");
    let (moved, _) = middle(&mut app);
    assert!(moved > x + 60.0, "the pictures went along: {x} to {moved}");
    app.press_at((moved, y));
    app.drag_to((moved - 120.0, y));
    app.release_at((moved - 120.0, y));
    assert_eq!(app.find(Role::Slider, LINE).value(), "40%");
    assert_eq!(middle(&mut app).0, moved, "the line's drag leaves the pictures");
}

#[test]
fn what_came_before_is_where_reading_starts() {
    use crate::testing::Direction;
    let left = |app: &mut TestApp, name| app.find(Role::Image, name).place().expect("shows")[0];
    let mut app = compare(Way::Beside, false);
    assert!(left(&mut app, "Before") < left(&mut app, "After"));
    app.set_direction(Direction::RightToLeft);
    assert!(left(&mut app, "Before") > left(&mut app, "After"));
    drop(app);
    let mut app = compare(Way::Slider, false);
    app.set_direction(Direction::RightToLeft);
    app.find(Role::Slider, LINE).perform(Action::Focus);
    app.press("Left");
    assert_eq!(app.find(Role::Slider, LINE).value(), "51%", "Left shows more of the old one");
}

#[test]
fn the_reader_can_move_the_line_and_a_line_that_cannot_says_why() {
    let mut app = compare(Way::Slider, false);
    app.find(Role::Slider, LINE).perform(Action::Increment);
    assert_eq!(app.find(Role::Slider, LINE).value(), "60%");
    app.find(Role::Slider, LINE).perform(Action::SetValue(0.25));
    assert_eq!(app.find(Role::Slider, LINE).value(), "25%");
    drop(app);
    let mut app = compare(Way::Slider, true);
    assert_eq!(app.find(Role::Slider, LINE).reason(), "Still loading");
    assert!(!app.find(Role::Slider, LINE).is_enabled());
}

#[test]
fn both_pictures_zoom_together_at_one_scale() {
    let mut app = compare(Way::Beside, false);
    let places = |app: &mut TestApp| {
        ["Before", "After"].map(|name| app.find(Role::Image, name).place().expect("shows"))
    };
    let [before, after] = places(&mut app);
    assert!(before[2] < after[2], "the narrower picture stays narrower: {before:?} {after:?}");
    app.press("Tab");
    app.press("Ctrl++");
    let [nearer_before, nearer_after] = places(&mut app);
    assert!(nearer_before[2] > before[2] && nearer_after[2] > after[2]);
}

#[test]
fn golden_two_pictures_compared() {
    use crate::style::Scheme;
    use crate::testing::{Direction, Variants};
    let large = Variants::one(Scheme::Dark, 200, Direction::RightToLeft);
    for (way, name) in [
        (Way::Beside, "compare-beside"),
        (Way::Slider, "compare-slider"),
        (Way::Difference, "compare-difference"),
    ] {
        // Away from the middle, so that the mirrored picture shows which of
        // the two is on which side.
        let mut app = shown(way, |compare| compare.line = 0.3);
        app.snapshot_in(name, Variants::SCHEMES);
        app.set_direction(Direction::RightToLeft);
        app.set_text_size(200);
        app.resize(720, 480);
        app.snapshot_in(&format!("{name}-mirrored-large"), large);
    }
    // The strong color shows over a picture of that very color.
    let magenta = |corner| picture(300, 200, corner, [255, 32, 200]);
    let (old, new) = (magenta(300), {
        let mut pixels = magenta(300).drawn_pixels().to_vec();
        pixels[..300 * 60 * 4]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|one| *one = [0, 0, 0, 255]);
        Image::new(300, 200, pixels, Alpha::Premultiplied).expect("a picture")
    });
    let mut app = shown(Way::Difference, |compare| {
        compare.difference = PictureDifference::of(&new, &old);
        (compare.old, compare.new) = (new, old);
    });
    app.snapshot_in("compare-difference-magenta", Variants::SCHEMES);
}
