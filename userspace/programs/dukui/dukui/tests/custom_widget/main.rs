// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Section 22.3's rating widget (`rating.rs`), written as an app outside
//! DukUI writes a custom widget with `unstable-widget-api`, and tested as
//! the worked example the gallery app will hold: what a view shows, what
//! the keys, a press and the screen reader's actions send, a recycled
//! place acting on its new item, a widget that holds children, and the
//! debug check of `value_command`. Its messages are in
//! `i18n/en-US/review.ftl`, and the record of its commands in
//! `commands/review.toml`.

#![forbid(unsafe_code)]

mod rating;

use dukui::access::{Node, Role};
use dukui::layout::{Point, Size};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};
use rating::rating;

/// A badge that holds what it badges and a count over its top corner: a
/// custom widget with children, which it lays out, places and paints, and
/// whose nodes the screen reader finds inside the badge's.
pub struct Badged<C> {
    count: u32,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// The widget half of [`Badged`].
pub struct BadgedWidget<C> {
    count: u32,
    _commands: std::marker::PhantomData<fn() -> C>,
}

impl<C: Commands> Widget<C> for BadgedWidget<C> {
    type Element = Badged<C>;

    fn build(element: &Badged<C>, _cx: &mut BuildCx<'_>) -> Self {
        BadgedWidget { count: element.count, _commands: std::marker::PhantomData }
    }

    fn update(&mut self, element: &Badged<C>, cx: &mut UpdateCx<'_>) {
        if self.count != element.count {
            self.count = element.count;
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let mut size = Size::new(0.0, 0.0);
        for child in 0..cx.child_count() {
            let taken = cx.layout_child(child, room);
            cx.place_child(child, Point::new(size.width, 0.0));
            size = Size::new(size.width + taken.width, size.height.max(taken.height));
        }
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Group);
        node.set_name(format!("{} new", self.count));
    }
}

/// Two reviews, one shown at a time, each with its stars.
#[derive(Default)]
struct Reviews {
    stars: [u8; 2],
    shown: u32,
}

#[derive(Commands)]
enum ReviewCommand {
    /// Rates a review.
    #[command(shortcut = "Ctrl+R")]
    Rate {
        /// The review's number.
        review: u32,
        /// How many stars it has.
        #[value]
        stars: u8,
    },
    /// Shows the other review.
    Next,
}

impl Component for Reviews {
    type Command = ReviewCommand;

    fn view(&self) -> Element<ReviewCommand> {
        let review = self.shown;
        let stars = self.stars[review as usize];
        let badged = Badged::<ReviewCommand> { count: 2, _commands: std::marker::PhantomData };
        col![
            rating(stars, |stars| ReviewCommand::Rate { review, stars }),
            BadgedWidget::element_with(badged, [button(ReviewCommand::Next).into_element()]),
        ]
    }

    fn run(&mut self, command: ReviewCommand, _cx: &mut Cx<Self>) {
        match command {
            ReviewCommand::Rate { review, stars } => self.stars[review as usize] = stars,
            ReviewCommand::Next => self.shown = 1 - self.shown,
        }
    }
}

fn main() -> dukui::Result {
    App::new("org.example.reviews").window(Reviews::default).launch()
}

#[cfg(test)]
mod tests {
    use dukui::access::Action;
    use dukui::testing::{self, TestApp};

    use super::*;

    fn stars(app: &mut TestApp) -> String {
        app.find(Role::Slider, "Rate").value()
    }

    #[test]
    fn the_screen_reader_reads_a_slider_named_by_its_command() {
        let mut app = TestApp::showing(Reviews { stars: [3, 0], shown: 0 });
        assert_eq!(stars(&mut app), "3");
        app.check_accessibility();
    }

    #[test]
    fn a_press_on_a_star_rates_with_it_and_the_arrows_step_the_way_the_text_reads() {
        let mut app = TestApp::showing(Reviews { stars: [1, 0], shown: 0 });
        // A click lands in the middle of the five stars: the third.
        app.click(Role::Slider, "Rate");
        assert_eq!(stars(&mut app), "3");
        app.press("Right");
        assert_eq!(stars(&mut app), "4");
        app.press("Left");
        app.press("Left");
        assert_eq!(stars(&mut app), "2");
        app.set_direction(testing::Direction::RightToLeft);
        app.press("Left");
        assert_eq!(stars(&mut app), "3");
        app.press("Right");
        assert_eq!(stars(&mut app), "2");
        // Right to left the first star is at the right end, the last at
        // the left.
        let [left, top, width, height] = app.find(Role::Slider, "Rate").place().expect("placed");
        let middle = f64::from(top) + f64::from(height) / 2.0;
        app.tap_at((f64::from(left + width) - 3.0, middle));
        assert_eq!(stars(&mut app), "1");
        app.tap_at((f64::from(left) + 3.0, middle));
        assert_eq!(stars(&mut app), "5");
    }

    #[test]
    fn the_keys_stop_at_the_ends() {
        let mut app = TestApp::showing(Reviews { stars: [5, 0], shown: 0 });
        // The click rates with the third star, and the keys go up to the
        // fifth and no further.
        app.click(Role::Slider, "Rate");
        app.press("Right");
        app.press("Right");
        app.press("Right");
        assert_eq!(stars(&mut app), "5");
        for _ in 0..5 {
            app.press("Left");
        }
        assert_eq!(stars(&mut app), "0");
    }

    #[test]
    fn the_readers_increment_and_decrement_step_one_star() {
        let mut app = TestApp::showing(Reviews { stars: [2, 0], shown: 0 });
        app.find(Role::Slider, "Rate").perform(Action::Increment);
        assert_eq!(stars(&mut app), "3");
        app.find(Role::Slider, "Rate").perform(Action::Decrement);
        app.find(Role::Slider, "Rate").perform(Action::Decrement);
        assert_eq!(stars(&mut app), "1");
    }

    #[test]
    fn a_recycled_rating_acts_on_its_new_item() {
        let mut app = TestApp::showing(Reviews { stars: [4, 1], shown: 0 });
        app.click(Role::Button, "Next");
        // The same widget now shows the second review, and its step sends
        // that review's command.
        assert_eq!(stars(&mut app), "1");
        app.find(Role::Slider, "Rate").perform(Action::Increment);
        assert_eq!(stars(&mut app), "2");
        app.click(Role::Button, "Next");
        assert_eq!(stars(&mut app), "4");
    }

    #[test]
    fn a_widget_with_children_places_them_and_the_reader_finds_them_inside_it() {
        let mut app = TestApp::showing(Reviews::default());
        app.within(Role::Group, "2 new").expect(Role::Button, "Next");
        app.click(Role::Button, "Next");
        app.click(Role::Button, "Next");
        app.expect(Role::Slider, "Rate");
    }

    #[test]
    #[should_panic(expected = "does more than place its argument")]
    fn a_make_that_does_more_than_place_the_value_is_found_in_a_debug_build() {
        let _ = rating(2, |_| ReviewCommand::Rate { review: 0, stars: 0 });
    }
}
