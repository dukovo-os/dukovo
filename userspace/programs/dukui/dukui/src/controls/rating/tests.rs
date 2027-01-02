// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ratings as a person uses them.

use std::cell::Cell;
use std::rc::Rc;

use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::testing::TestApp;
use crate::window_tree::env::Direction;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, SetsValue, Text, col, rating, rating_shown,
};

#[derive(Clone, Debug, PartialEq)]
enum Review {
    Stars(f32),
    Halves(f32),
    Clearable(f32),
    Locked(f32),
}

impl Commands for Review {
    fn id(&self) -> &'static str {
        match self {
            Review::Stars(_) => "review.stars",
            Review::Halves(_) => "review.halves",
            Review::Clearable(_) => "review.clearable",
            Review::Locked(_) => "review.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Review::Stars(_) => "Stars",
            Review::Halves(_) => "Halves",
            Review::Clearable(_) => "Taken back",
            Review::Locked(_) => "Locked",
        }))
    }

    fn same_but_value(&self, other: &Review) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

impl SetsValue<f32> for Review {
    fn with_value(self, value: f32) -> Review {
        match self {
            Review::Stars(_) => Review::Stars(value),
            Review::Halves(_) => Review::Halves(value),
            Review::Clearable(_) => Review::Clearable(value),
            Review::Locked(_) => Review::Locked(value),
        }
    }
}

struct Shop {
    value: Rc<Cell<f32>>,
}

impl Component for Shop {
    type Command = Review;

    fn view(&self) -> Element<Review> {
        let value = self.value.get();
        col![
            rating(value, Review::Stars),
            rating(value, Review::Halves).halves(),
            rating(value, Review::Clearable).clearable(),
            rating(value, Review::Locked),
            rating_shown(4.4).accessible_name(Text::verbatim("Given by others")),
        ]
    }

    fn run(&mut self, command: Review, _cx: &mut Cx<Shop>) {
        match command {
            Review::Stars(value)
            | Review::Halves(value)
            | Review::Clearable(value)
            | Review::Locked(value) => self.value.set(value),
        }
    }

    fn command_state(&self, command: &Review) -> CommandState {
        match command {
            Review::Locked(_) => CommandState::unavailable(Text::verbatim("Not now")),
            _ => CommandState::available(),
        }
    }
}

fn shop() -> (TestApp, Rc<Cell<f32>>) {
    let value = Rc::new(Cell::new(3.0));
    (TestApp::showing(Shop { value: Rc::clone(&value) }), value)
}

/// A point `stars` stars from the start of the rating named `name`.
fn point(app: &mut TestApp, name: &str, stars: f64) -> (f64, f64) {
    let [left, top, width, height] = app.find(Role::Slider, name).place().expect("a place");
    let star = f64::from(width) / 5.0;
    (f64::from(left) + stars * star, f64::from(top) + f64::from(height) / 2.0)
}

fn click(app: &mut TestApp, at: (f64, f64)) {
    app.press_at(at);
    app.release_at(at);
}

#[test]
fn a_press_sets_the_star_it_is_on_and_halves_where_asked() {
    let (mut app, value) = shop();
    let at = point(&mut app, "Stars", 3.2);
    click(&mut app, at);
    assert_eq!(value.get(), 4.0);
    let at = point(&mut app, "Halves", 1.3);
    click(&mut app, at);
    assert_eq!(value.get(), 1.5);
}

#[test]
fn a_press_on_the_value_takes_it_back_only_where_clearable() {
    let (mut app, value) = shop();
    let at = point(&mut app, "Stars", 2.5);
    click(&mut app, at);
    assert_eq!(value.get(), 3.0);
    let at = point(&mut app, "Taken back", 2.5);
    click(&mut app, at);
    assert_eq!(value.get(), 0.0);
}

#[test]
fn keys_set_a_rating_and_stay_within_its_stars() {
    let (mut app, value) = shop();
    for (keys, expected) in [("Right", 4.0), ("Left Left", 2.0), ("End", 5.0), ("Right", 5.0)] {
        app.press(keys);
        assert_eq!(value.get(), expected, "{keys}");
    }
    app.press("Home");
    assert_eq!(value.get(), 1.0, "a rating that is not clearable has a star at least");
    app.press("4");
    assert_eq!(value.get(), 4.0);
    app.press("Tab");
    app.press("Right");
    assert_eq!(value.get(), 4.5, "a half");
    app.press("Tab 0");
    assert_eq!(value.get(), 0.0, "0 takes a clearable one back");
}

/// What others gave is often between two stars, or nothing yet.
#[test]
fn a_step_from_between_two_stars_goes_to_the_next_and_none_goes_up_for_down() {
    let (mut app, value) = shop();
    for (from, action, to) in [
        (3.5, Action::Increment, 4.0),
        (3.5, Action::Decrement, 3.0),
        (0.5, Action::Decrement, 0.5),
        (0.0, Action::Decrement, 0.0),
        (0.0, Action::Increment, 1.0),
    ] {
        app.run(Review::Halves(from));
        app.find(Role::Slider, "Stars").perform(action.clone());
        assert_eq!(value.get(), to, "{action:?} from {from}");
    }
    app.run(Review::Stars(4.0));
    app.find(Role::Slider, "Stars").perform(Action::Focus);
    app.press("0");
    assert_eq!(value.get(), 4.0, "a rating that cannot be taken back has no 0");
}

#[test]
fn the_arrows_of_a_rating_follow_the_reading_direction() {
    let (mut app, value) = shop();
    app.set_direction(Direction::RightToLeft);
    app.press("Left");
    assert_eq!(value.get(), 4.0);
    let at = point(&mut app, "Stars", 4.5);
    click(&mut app, at);
    assert_eq!(value.get(), 1.0, "the first star is at the right");
}

#[test]
fn the_reader_reads_stars_in_words_and_may_set_them() {
    let (mut app, value) = shop();
    assert_eq!(app.find(Role::Slider, "Stars").value(), "3 stars of 5");
    assert_eq!(app.find(Role::Meter, "Given by others").value(), "4 and a half stars of 5");
    app.find(Role::Slider, "Stars").perform(Action::Increment);
    assert_eq!(value.get(), 4.0);
    app.find(Role::Slider, "Halves").perform(Action::SetValue(0.6));
    assert_eq!(value.get(), 0.5);
    assert_eq!(app.find(Role::Slider, "Stars").value(), "Half a star of 5");
}

#[test]
fn a_rating_that_cannot_run_takes_no_press_and_says_why() {
    let (mut app, value) = shop();
    let locked = app.find(Role::Slider, "Locked");
    assert!(!locked.is_enabled());
    assert_eq!(locked.reason(), "Not now");
    let at = point(&mut app, "Locked", 4.5);
    click(&mut app, at);
    assert_eq!(value.get(), 3.0);
}

#[test]
fn ratings_in_their_variants() {
    let view: Element<Review> = col![
        rating(3.0, Review::Stars),
        rating(2.5, Review::Halves).halves(),
        rating(0.0, Review::Clearable).clearable(),
        rating_shown(4.5),
    ]
    .padding(8.0)
    .spacing(4.0);
    sheets("rating_stars", Size::new(110.0, 130.0), &view);
}
