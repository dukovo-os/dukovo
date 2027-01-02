// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Measures, as each person reads them.

use dukui_platform::{Look, Measurement, Temperature};

use super::{UNITS, Unit, Width, measure};
use crate::access::Role;
use crate::controls::golden::sheets_with;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::testing::TestApp;
use crate::time::settings::report;
use crate::{Attributes, Commands, Component, Cx, Text, col, text};

fn told(measurement: Measurement, temperature: Temperature) {
    report("en-US", measurement, temperature);
}

fn metric() {
    let look = Look::default();
    told(look.measurement, look.temperature);
}

fn us() {
    told(Measurement::Us, Temperature::Fahrenheit);
}

fn shown(measure: impl Into<Text>) -> String {
    crate::format::in_words(&measure.into())
}

#[test]
fn a_measure_is_converted_into_the_persons_units() {
    metric();
    assert_eq!(shown(measure(5.0, Unit::Kilometer)), "5 km");
    assert_eq!(shown(measure(3.0, Unit::Mile)), "4.83 km");
    assert_eq!(shown(measure(212.0, Unit::Fahrenheit)), "100 °C");
    us();
    assert_eq!(shown(measure(5.0, Unit::Kilometer)), "3.11 mi");
    assert_eq!(shown(measure(2.54, Unit::Centimeter)), "1 in");
    assert_eq!(shown(measure(100.0, Unit::Celsius)), "212 °F");
    assert_eq!(shown(measure(300.0, Unit::Kelvin)), "300 K");
    assert_eq!(shown(measure(1.0, Unit::Kilogram)), "2.2 lb");
    assert_eq!(shown(measure(4.0, Unit::Liter)), "1.06 gal");
}

#[test]
fn the_united_kingdom_reads_miles_and_keeps_the_rest_metric() {
    told(Measurement::Uk, Temperature::Celsius);
    assert_eq!(shown(measure(100.0, Unit::KilometerPerHour)), "62.1 mph");
    assert_eq!(shown(measure(2.0, Unit::Mile)), "2 mi");
    assert_eq!(shown(measure(11.0, Unit::Stone)), "11 st");
    assert_eq!(shown(measure(1.0, Unit::ImperialPint)), "1 pt");
    assert_eq!(shown(measure(12.0, Unit::Inch)), "30.5 cm");
    assert_eq!(shown(measure(2.0, Unit::Kilogram)), "2 kg");
}

#[test]
fn the_unit_given_is_kept_where_it_is_the_point() {
    us();
    assert_eq!(shown(measure(250.0, Unit::Gram).exact()), "250 g");
}

#[test]
fn words_count_one_apart_from_many() {
    us();
    let long = |value| shown(measure(value, Unit::Mile).width(Width::Long));
    assert_eq!(long(1.0), "1 mile");
    assert_eq!(long(3.1), "3.1 miles");
    assert_eq!(long(0.0), "0 miles");
    assert_eq!(shown(measure(1.0, Unit::Foot).width(Width::Long)), "1 foot");
    let whole = |value| shown(measure(value, Unit::Mile).width(Width::Long).places(0));
    assert_eq!(whole(1.2), "1 mile", "the words count what shows");
    assert_eq!(whole(-0.2), "0 miles");
}

#[test]
fn a_value_keeps_three_meaningful_digits_or_the_places_asked() {
    metric();
    assert_eq!(shown(measure(12_345.0, Unit::Meter)), "12,300 m");
    assert_eq!(shown(measure(0.001_234_5, Unit::Meter)), "0.00123 m");
    assert_eq!(shown(measure(-0.0, Unit::Meter)), "0 m");
    assert_eq!(shown(measure(12_345.0, Unit::Meter).places(0)), "12,345 m");
    assert_eq!(shown(measure(2.0, Unit::Meter).places(2)), "2.00 m");
}

#[test]
fn a_value_at_the_ends_of_what_a_number_holds_is_shown() {
    us();
    for value in [f64::NAN, f64::INFINITY, f64::MAX, f64::MIN, f64::MIN_POSITIVE] {
        for unit in [Unit::Kilometer, Unit::Celsius, Unit::Byte] {
            for measure in [measure(value, unit), measure(value, unit).places(6)] {
                assert!(shown(measure).chars().count() > 2, "{measure:?}");
            }
        }
    }
}

#[test]
fn data_reads_as_a_size_does() {
    metric();
    for bytes in [1_u32, 999, 1_500_000, 999_960] {
        let size = shown(crate::format::bytes(u64::from(bytes)));
        assert_eq!(shown(measure(f64::from(bytes), Unit::Byte)), size);
    }
    assert_eq!(shown(measure(1500.0, Unit::Megabyte)), "1.5 GB");
    assert_eq!(shown(measure(1500.0, Unit::Megabyte).exact()), "1,500 MB");
    assert_eq!(shown(measure(29_000.0, Unit::KilobytePerSecond)), "29 MB/s");
    assert_eq!(shown(measure(5000.0, Unit::GigabytePerSecond)), "5,000 GB/s");
    assert_eq!(shown(measure(0.5, Unit::GigabitPerSecond)), "500 Mbit/s");
}

#[test]
fn every_unit_has_its_words() {
    metric();
    for (place, (unit, ..)) in UNITS.iter().enumerate() {
        assert_eq!(*unit as usize, place, "{unit:?} is out of order");
        for width in [Width::Short, Width::Long] {
            let words = shown(measure(2.0, *unit).exact().width(width));
            assert!(words.starts_with("2"), "{unit:?} {width:?}: {words}");
            assert!(words.len() > 1, "{unit:?} {width:?}: {words}");
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Nothing;

impl Commands for Nothing {
    fn id(&self) -> &'static str {
        "trip.look"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Look"))
    }
}

struct Trip;

impl Component for Trip {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        col![text(measure(5.0, Unit::Kilometer))]
    }

    fn run(&mut self, _command: Nothing, _cx: &mut Cx<Trip>) {}
}

#[test]
fn a_view_is_built_again_when_the_person_changes_units_and_the_reader_hears_it() {
    let mut app = TestApp::showing(Trip);
    app.expect(Role::Label, "5 km");
    us();
    app.press("Tab");
    app.expect(Role::Label, "3.11 mi");
}

#[test]
fn measures_in_their_variants() {
    metric();
    let view: Element<Nothing> = col![
        text(measure(5.0, Unit::Kilometer)),
        text(measure(1.0, Unit::Mile).exact().width(Width::Long)),
        text(measure(21.5, Unit::KilometerPerHour)),
        text(measure(1_500.0, Unit::Megabyte)),
    ]
    .padding(8.0)
    .spacing(4.0);
    sheets_with("measures", Size::new(130.0, 110.0), &view, false);
}
