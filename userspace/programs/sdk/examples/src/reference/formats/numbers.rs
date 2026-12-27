// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Numbers, by the price of a day of a trip.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Number, NumberError, NumberStyle, ParseDecimalError};

use crate::shown;

struct Budget {
    price: Decimal,
}

#[derive(Commands)]
enum BudgetCommand {
    /// Sets the price of a day.
    Price(Decimal),
}

impl Component for Budget {
    type Command = BudgetCommand;

    fn view(&self) -> Element<BudgetCommand> {
        // ANCHOR: Currency
        let euros = NumberFormat::currency(Currency::EUR);
        // A code read from a file or a server.
        let other = Currency::code("JPY");
        // ANCHOR_END: Currency
        col![
            number_field(self.price, BudgetCommand::Price).format(euros),
            // ANCHOR: number
            text(format::number(1_234_567)),
            // ANCHOR_END: number
            // ANCHOR: percent
            text(format::percent(0.256)),
            // ANCHOR_END: percent
            // ANCHOR: currency
            text(format::currency(self.price, Currency::EUR)),
            // ANCHOR_END: currency
            // ANCHOR: bytes
            text(format::bytes(1_500_000)),
            // ANCHOR_END: bytes
            // ANCHOR: measure
            text(format::measure(420.0, format::Unit::Kilometer)),
            // ANCHOR_END: measure
            other.map(|currency| text(Text::data(currency.as_str()))),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: BudgetCommand, _cx: &mut Cx<Self>) {
        match command {
            BudgetCommand::Price(price) => self.price = price,
        }
    }
}

fn budget() -> Budget {
    Budget { price: Decimal::from(85) }
}

#[dukui::preview]
fn number_picture() -> App {
    shown(budget, 280.0, 225.0)
}

#[test]
fn numbers_are_written_as_the_person_writes_them() {
    let mut app = TestApp::showing(budget());
    app.expect(Role::Label, "1,234,567");
    app.expect(Role::Label, "€85.00");
    app.set_languages(&["en-US"], "de-DE");
    app.expect(Role::Label, "1.234.567");
    app.expect(Role::Label, "85,00\u{a0}€");
    app.expect(Role::Label, "420\u{a0}km");
}

#[test]
fn a_total_keeps_its_cents() -> Result<(), ParseDecimalError> {
    // ANCHOR: Decimal
    let night: Decimal = "84.50".parse()?;
    let total = night.checked_mul(Decimal::from(3));
    let share = total.and_then(|total| total.divide(Decimal::from(2), 2));
    // ANCHOR_END: Decimal
    assert_eq!(total.map(|total| total.to_string()), Some("253.50".to_owned()));
    assert_eq!(share.map(|share| share.to_string()), Some("126.75".to_owned()));
    Ok(())
}

#[test]
fn a_text_that_is_no_number_is_refused() {
    // ANCHOR: ParseDecimalError
    let price: Result<Decimal, ParseDecimalError> = "about 80".parse();
    // ANCHOR_END: ParseDecimalError
    assert!(price.is_err());
}

#[test]
fn a_price_out_of_range_says_what_is_accepted() {
    // ANCHOR: NumberError
    let nights = NumberFormat::integer().range(1..=30);
    let said = match nights.check(45) {
        Err(error @ NumberError::Range { .. }) => Some(error.reason()),
        _ => None,
    };
    // ANCHOR_END: NumberError
    assert!(said.is_some());
}

// ANCHOR: NumberStyle
/// The sign a column of amounts has in its header.
fn sign<T: Number>(format: &NumberFormat<T>) -> &'static str {
    match format.style() {
        NumberStyle::Currency(currency) => currency.as_str(),
        NumberStyle::Percent => "%",
        _ => "",
    }
}
// ANCHOR_END: NumberStyle

// ANCHOR: Number
/// A format for a count of any number type, from none to `most`.
fn up_to<T: Number>(none: T, most: T) -> NumberFormat<T> {
    NumberFormat::decimal(0).range(none..=most)
}
// ANCHOR_END: Number

#[test]
fn a_column_is_headed_by_its_sign() {
    assert_eq!(sign(&NumberFormat::<Decimal>::currency(Currency::EUR)), "EUR");
    assert_eq!(sign(&up_to(0, 10)), "");
}

#[test]
fn a_typed_amount_is_read_with_the_person_s_separator() {
    // ANCHOR: decimal_point
    let typed = "12.50";
    let amount: Option<Decimal> = Decimal::parse(&typed.replace(format::decimal_point(), "."));
    // ANCHOR_END: decimal_point
    assert_eq!(amount, Decimal::new(1250, 2));
}
