// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `number_field` and `stepper`: the text a person types read as a number
//! of their language, what is sent and what is refused, the steps, and the
//! node the screen reader gets.

use std::cell::RefCell;
use std::ops::RangeInclusive;

use super::said;
use crate::access::{Action, Role};
use crate::testing::{Direction, TestApp};
use crate::{
    Attributes, Commands, Component, Currency, Cx, Decimal, Element, IntoElement, NumberFormat,
    SetsValue, Text, TextAlign, col, number_field, stepper,
};

thread_local! {
    static SENT: RefCell<Vec<Sheet>> = const { RefCell::new(Vec::new()) };
}

/// What the sheet was sent, in order.
fn sent() -> Vec<Sheet> {
    SENT.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Sheet {
    Price(f64),
    Quantity(i32),
    Rate(f64),
    Amount(Decimal),
}

impl Commands for Sheet {
    fn id(&self) -> &'static str {
        match self {
            Sheet::Price(_) => "sheet.price",
            Sheet::Quantity(_) => "sheet.quantity",
            Sheet::Rate(_) => "sheet.rate",
            Sheet::Amount(_) => "sheet.amount",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Sheet::Price(_) => "Price",
            Sheet::Quantity(_) => "Quantity",
            Sheet::Rate(_) => "Rate",
            Sheet::Amount(_) => "Amount",
        }))
    }

    fn value_range(&self) -> Option<RangeInclusive<f64>> {
        matches!(self, Sheet::Quantity(_)).then_some(0.0..=20.0)
    }
}

impl SetsValue<f64> for Sheet {
    fn with_value(self, value: f64) -> Sheet {
        match self {
            Sheet::Price(_) => Sheet::Price(value),
            Sheet::Rate(_) => Sheet::Rate(value),
            other => panic!("{other:?} has no float"),
        }
    }
}

impl SetsValue<i32> for Sheet {
    fn with_value(self, value: i32) -> Sheet {
        match self {
            Sheet::Quantity(_) => Sheet::Quantity(value),
            other => panic!("{other:?} has no integer"),
        }
    }
}

impl SetsValue<Decimal> for Sheet {
    fn with_value(self, value: Decimal) -> Sheet {
        match self {
            Sheet::Amount(_) => Sheet::Amount(value),
            other => panic!("{other:?} has no decimal"),
        }
    }
}

/// A price, a quantity, a rate and an amount of money, each in a field.
struct Order {
    price: f64,
    quantity: i32,
    rate: f64,
    amount: Decimal,
}

impl Component for Order {
    type Command = Sheet;

    fn view(&self) -> Element<Sheet> {
        col![
            number_field(self.price, Sheet::Price)
                .format(NumberFormat::decimal(2).range(0.0..=100.0).step(0.5)),
            stepper(self.quantity, Sheet::Quantity).format(NumberFormat::integer().range(0..=10)),
            number_field(self.rate, Sheet::Rate)
                .format(NumberFormat::percent().range(0.0..=1.0).step(0.05)),
            number_field(self.amount, Sheet::Amount).format(
                NumberFormat::currency(Currency::EUR)
                    .range(Decimal::from(0)..=Decimal::from(10_000)),
            ),
        ]
        .into_element()
    }

    fn run(&mut self, command: Sheet, cx: &mut Cx<Order>) {
        SENT.with_borrow_mut(|sent| sent.push(command.clone()));
        match command {
            Sheet::Price(price) => {
                let before = std::mem::replace(&mut self.price, price);
                cx.undo(Sheet::Price(before));
            }
            Sheet::Quantity(quantity) => {
                let before = std::mem::replace(&mut self.quantity, quantity);
                cx.undo(Sheet::Quantity(before));
            }
            Sheet::Rate(rate) => {
                let before = std::mem::replace(&mut self.rate, rate);
                cx.undo(Sheet::Rate(before));
            }
            Sheet::Amount(amount) => {
                let before = std::mem::replace(&mut self.amount, amount);
                cx.undo(Sheet::Amount(before));
            }
        }
    }
}

fn order() -> TestApp {
    sent();
    let mut app = TestApp::showing(Order {
        price: 4.0,
        quantity: 2,
        rate: 0.25,
        amount: Decimal::new(1250, 2).unwrap(),
    });
    app.settle();
    app
}

fn field(app: &mut TestApp, name: &str) -> String {
    app.find(Role::SpinButton, name).value()
}

/// Selects the text of the field and types `text` over it.
fn enter(app: &mut TestApp, name: &str, text: &str) {
    app.click(Role::SpinButton, name);
    app.press("Ctrl+a");
    app.type_text(text);
}

#[test]
fn the_fields_show_their_numbers_with_the_places_of_their_format() {
    let mut app = order();
    assert_eq!(field(&mut app, "Price"), "4.00");
    assert_eq!(field(&mut app, "Quantity"), "2");
    assert_eq!(field(&mut app, "Rate"), "25");
    assert_eq!(field(&mut app, "Amount"), "12.50");
}

#[test]
fn a_number_in_range_is_sent_as_it_is_typed() {
    let mut app = order();
    enter(&mut app, "Price", "12.5");
    let last = sent().pop();
    assert_eq!(last, Some(Sheet::Price(12.5)));
    assert_eq!(field(&mut app, "Price"), "12.5");
}

#[test]
fn the_text_is_written_in_full_once_the_focus_leaves() {
    let mut app = order();
    enter(&mut app, "Price", "12.5");
    app.click(Role::SpinButton, "Quantity");
    assert_eq!(field(&mut app, "Price"), "12.50");
}

#[test]
fn text_that_is_no_number_sends_nothing_and_says_why() {
    let mut app = order();
    app.click(Role::SpinButton, "Price");
    app.press("Ctrl+a");
    sent();
    app.type_text("abc");
    assert!(sent().is_empty());
    let node = super::node(&mut app, Role::SpinButton, "Price");
    assert!(node.states.contains(&reading::tree::State::Invalid));
    assert_eq!(app.find(Role::SpinButton, "Price").description(), "Enter a number.");
    assert_eq!(said(&mut app), ["Enter a number."]);
}

#[test]
fn a_number_out_of_range_sends_nothing_and_names_the_range() {
    let mut app = order();
    enter(&mut app, "Price", "150");
    assert!(sent().iter().all(|sent| *sent != Sheet::Price(150.0)));
    assert_eq!(app.find(Role::SpinButton, "Price").description(), "Enter a number from 0 to 100.");
}

#[test]
fn a_refused_text_goes_back_to_the_last_value_when_the_focus_leaves() {
    let mut app = order();
    enter(&mut app, "Price", "7");
    enter(&mut app, "Price", "abc");
    app.click(Role::SpinButton, "Quantity");
    assert_eq!(field(&mut app, "Price"), "7.00");
    let node = super::node(&mut app, Role::SpinButton, "Price");
    assert!(!node.states.contains(&reading::tree::State::Invalid));
}

#[test]
fn up_and_down_step_by_the_step_of_the_format() {
    let mut app = order();
    app.click(Role::SpinButton, "Price");
    sent();
    app.press("Up");
    assert_eq!(sent(), [Sheet::Price(4.5)]);
    app.press("Down");
    app.press("Down");
    assert_eq!(sent(), [Sheet::Price(4.0), Sheet::Price(3.5)]);
    assert_eq!(field(&mut app, "Price"), "3.50");
}

/// A quantity in a field whose format has no range.
struct Unformatted {
    quantity: i32,
}

impl Component for Unformatted {
    type Command = Sheet;

    fn view(&self) -> Element<Sheet> {
        stepper(self.quantity, Sheet::Quantity).into_element()
    }

    fn run(&mut self, command: Sheet, _cx: &mut Cx<Unformatted>) {
        SENT.with_borrow_mut(|sent| sent.push(command.clone()));
        if let Sheet::Quantity(quantity) = command {
            self.quantity = quantity;
        }
    }
}

#[test]
fn a_field_without_a_range_holds_to_the_range_of_its_command() {
    sent();
    let mut app = TestApp::showing(Unformatted { quantity: 2 });
    enter(&mut app, "Quantity", "42");
    assert_eq!(sent(), [Sheet::Quantity(4)]);
    let range = super::node(&mut app, Role::SpinButton, "Quantity").range.expect("a range");
    assert_eq!((range.min, range.max), (0.0, 20.0));
}

#[test]
fn stepping_stops_at_the_ends_of_the_range() {
    let mut app = order();
    enter(&mut app, "Quantity", "10");
    sent();
    app.press("Up");
    assert!(sent().is_empty());
    assert_eq!(field(&mut app, "Quantity"), "10");
}

#[test]
fn the_buttons_of_a_stepper_step_it() {
    let mut app = order();
    let [x, y, width, height] = super::node(&mut app, Role::SpinButton, "Quantity").at.unwrap();
    sent();
    app.tap_at((f64::from(x + width - 10), f64::from(y + height / 4)));
    assert_eq!(sent(), [Sheet::Quantity(3)]);
    app.tap_at((f64::from(x + width - 10), f64::from(y + height * 3 / 4)));
    assert_eq!(sent().pop(), Some(Sheet::Quantity(2)));
}

#[test]
fn a_percentage_is_typed_in_percent() {
    let mut app = order();
    enter(&mut app, "Rate", "30");
    let last = sent().pop();
    assert_eq!(last, Some(Sheet::Rate(0.3)));
    enter(&mut app, "Rate", "40 %");
    assert_eq!(sent().pop(), Some(Sheet::Rate(0.4)));
    app.press("Up");
    assert_eq!(sent().pop(), Some(Sheet::Rate(0.45)));
}

#[test]
fn an_amount_of_money_is_exact() {
    let mut app = order();
    enter(&mut app, "Amount", "0.10");
    assert_eq!(sent().pop(), Some(Sheet::Amount(Decimal::new(10, 2).unwrap())));
    enter(&mut app, "Amount", "20000");
    let description = app.find(Role::SpinButton, "Amount").description();
    assert_eq!(description, "Enter a number from 0 to 10,000.");
}

#[test]
fn the_text_is_in_the_language_of_the_person() {
    let mut app = order();
    app.set_languages(&["de-DE"], "de-DE");
    assert_eq!(field(&mut app, "Price"), "4,00");
    enter(&mut app, "Price", "99,5");
    assert_eq!(sent().pop(), Some(Sheet::Price(99.5)));
}

#[test]
fn the_grouping_of_the_language_is_read_and_left_out() {
    let mut app = order();
    app.set_languages(&["de-DE"], "de-DE");
    enter(&mut app, "Amount", "1.234,5");
    assert_eq!(sent().pop(), Some(Sheet::Amount(Decimal::new(12345, 1).unwrap())));
    app.click(Role::SpinButton, "Price");
    assert_eq!(field(&mut app, "Amount"), "1234,50");
}

#[test]
fn a_change_of_language_writes_the_number_again() {
    let mut app = order();
    app.set_languages(&["de-DE"], "de-DE");
    assert_eq!(field(&mut app, "Price"), "4,00");
    app.set_languages(&["en-US"], "en-US");
    assert_eq!(field(&mut app, "Price"), "4.00");
}

#[test]
fn typing_is_undone_as_a_step_named_for_the_command() {
    let mut app = order();
    enter(&mut app, "Price", "12");
    app.click(Role::SpinButton, "Quantity");
    assert_eq!(app.undo_label(), "Undo Price");
    app.press("Ctrl+z");
    assert_eq!(field(&mut app, "Price"), "4.00");
}

#[test]
fn the_reader_gets_a_spin_button_with_its_value_range_and_actions() {
    let mut app = order();
    let node = super::node(&mut app, Role::SpinButton, "Price");
    assert_eq!(node.value, "4.00");
    let range = node.range.expect("a range");
    assert_eq!((range.min, range.max), (0.0, 100.0));
    app.find(Role::SpinButton, "Price").perform(Action::Increment);
    assert_eq!(sent().pop(), Some(Sheet::Price(4.5)));
    app.find(Role::SpinButton, "Price").perform(Action::SetValue(60.0));
    assert_eq!(sent().pop(), Some(Sheet::Price(60.0)));
    app.find(Role::SpinButton, "Price").perform(Action::Decrement);
    assert_eq!(sent().pop(), Some(Sheet::Price(59.5)));
}

#[test]
fn a_language_with_its_own_digits_is_written_and_read_in_them() {
    let mut app = order();
    app.set_languages(&["ar-EG"], "ar-EG");
    assert_eq!(field(&mut app, "Price"), "٤٫٠٠");
    enter(&mut app, "Price", "٧٫٥");
    assert_eq!(sent().pop(), Some(Sheet::Price(7.5)));
}

#[test]
fn text_that_is_no_number_is_drawn_as_an_error_is() {
    use dukui_render::golden;
    use dukui_render::tiles::CallingThread;

    use crate::layout::Size;
    use crate::widget::Event;
    use crate::window_tree::WindowTree;
    use crate::window_tree::env::Env;

    // The color of the middle of the field's left edge, once `typed` is.
    let edge = |field: Element<Sheet>, typed: Option<&str>| {
        let view: Element<Sheet> = col![field].into_element();
        let mut window = WindowTree::new(Env::for_tests());
        window.show(&view.node);
        window.layout(Size::new(200.0, 60.0));
        if let Some(typed) = typed {
            window.deliver(&[vec![0]], &Event::Text(typed.to_owned()));
        }
        let place = window.node(&[0]).expect("the field shows").place;
        let scene = window.paint();
        let data =
            golden::draw(&scene, 200.0, 60.0, &golden::scalar_renderer(), &CallingThread).data;
        let (x, y) = (place.left().ceil() as usize, place.center().y as usize);
        let at = (y * 200 + x) * 4;
        data[at..at + 4].to_vec()
    };
    // The error color is a red.
    let red = |pixel: &[u8]| {
        pixel[0] > pixel[1].saturating_add(40) && pixel[0] > pixel[2].saturating_add(40)
    };
    let plain = edge(number_field(4.0, Sheet::Price).into_element(), None);
    let refused = edge(number_field(4.0, Sheet::Price).into_element(), Some("abc"));
    assert!(!red(&plain), "{plain:?}");
    assert!(red(&refused), "{refused:?}");
}

/// A quantity at the end of its field, then a rate with its unit there, and
/// a price as fields are made.
struct Ends;

impl Component for Ends {
    type Command = Sheet;

    fn view(&self) -> Element<Sheet> {
        let quantity = number_field(7, Sheet::Quantity).text_align(TextAlign::End);
        let rate = number_field(0.5, Sheet::Rate)
            .format(NumberFormat::percent())
            .text_align(TextAlign::End)
            .unit(Text::verbatim("%"));
        col![quantity, rate, number_field(3.0, Sheet::Price)].into_element()
    }

    fn run(&mut self, _command: Sheet, _cx: &mut Cx<Ends>) {}
}

/// How far the cursor before the first digit of the field called `name` and
/// the one after its last are from the field's left and right edges.
fn room_beside(app: &mut TestApp, name: &str) -> (f64, f64) {
    app.click(Role::SpinButton, name);
    let [left, _, width, _] = app.find(Role::SpinButton, name).place().expect("it shows");
    app.press("Home");
    let first = app.caret().expect("the field has the cursor").left();
    app.press("End");
    let last = app.caret().expect("the field has the cursor").right();
    (first - f64::from(left), f64::from(left + width) - last)
}

#[test]
fn a_number_at_the_end_of_its_field_stands_against_that_edge_with_its_unit_after_it() {
    let mut app = TestApp::showing(Ends);
    let (before, after) = room_beside(&mut app, "Price");
    assert!(before < after, "{before} {after}");
    let edge = before;
    let (before, after) = room_beside(&mut app, "Quantity");
    assert!((after - edge).abs() < 2.0, "{after} {edge}");
    assert!(before > 2.0 * after, "{before} {after}");
    let (_, beside_unit) = room_beside(&mut app, "Rate");
    assert!(beside_unit > after + 4.0, "{beside_unit} {after}");
    assert_eq!(app.find(Role::SpinButton, "Rate").description(), "%");
}

#[test]
fn a_field_that_reads_right_to_left_has_its_end_and_its_unit_at_the_left() {
    let mut app = TestApp::showing(Ends);
    app.set_direction(Direction::RightToLeft);
    let (before, after) = room_beside(&mut app, "Price");
    assert!(after < before, "{before} {after}");
    let edge = after;
    let (before, _) = room_beside(&mut app, "Quantity");
    assert!((before - edge).abs() < 2.0, "{before} {edge}");
    let (beside_unit, _) = room_beside(&mut app, "Rate");
    assert!(beside_unit > before + 4.0, "{beside_unit} {before}");
}

/// A field without a unit, and two whose units differ by one letter.
struct Units(&'static str, &'static str);

impl Component for Units {
    type Command = Sheet;

    fn view(&self) -> Element<Sheet> {
        let field = |name| {
            number_field(7, Sheet::Quantity).text_align(TextAlign::End).accessible_name(name)
        };
        let unit = |name, unit| {
            number_field(7, Sheet::Quantity)
                .text_align(TextAlign::End)
                .unit(Text::verbatim(unit))
                .accessible_name(name)
        };
        col![field(Text::verbatim("Bare")), unit(Text::verbatim("One"), self.0), {
            unit(Text::verbatim("Two"), self.1)
        }]
        .into_element()
    }

    fn run(&mut self, _command: Sheet, _cx: &mut Cx<Units>) {}
}

/// The room between the number and the unit of the first of `Units`, whose
/// second differs from it by its last character once more.
fn gap(units: Units, direction: Direction) -> f64 {
    let mut app = TestApp::showing(units);
    app.set_direction(direction);
    let mut room = |name| {
        let (before, after) = room_beside(&mut app, name);
        if direction == Direction::LeftToRight { after } else { before }
    };
    let (bare, one, two) = (room("Bare"), room("One"), room("Two"));
    (one - bare) - (two - one)
}

#[test]
fn a_space_stands_between_a_number_and_its_unit_but_not_its_sign() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let word = gap(Units("m", "mm"), direction);
        assert!(word >= 2.0, "{direction:?}: {word}");
        let sign = gap(Units("%", "%%"), direction);
        assert!(sign.abs() < 1.0, "{direction:?}: {sign}");
    }
}
