// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Instants and time zones, by the departure of a flight.

use std::time::Duration;

use dukui::prelude::*;
use dukui::system;
use dukui::time::{DateTimeError, ParseError, TimeZone};

#[test]
fn a_flight_lands_hours_after_it_leaves() -> Result<(), DateTimeError> {
    // ANCHOR: DateTime
    let leaves: DateTime = "2026-06-12T13:30:00Z".parse()?;
    let lands = leaves + Duration::from_hours(9);
    let flying = lands - leaves;
    // ANCHOR_END: DateTime
    assert_eq!(flying, Duration::from_hours(9));
    Ok(())
}

#[test]
fn a_text_that_is_no_instant_says_so() {
    // ANCHOR: DateTimeError
    let read: Result<DateTime, DateTimeError> = "next Friday".parse();
    // ANCHOR_END: DateTimeError
    assert!(read.is_err());
}

#[test]
fn an_instant_is_later_than_the_one_before() {
    // ANCHOR: now
    let asked = system::now();
    let again = asked + Duration::from_secs(60);
    // ANCHOR_END: now
    assert!(again > asked);
}

#[test]
fn one_instant_is_two_times_of_day_in_two_zones() -> Result<(), DateTimeError> {
    let leaves: DateTime = "2026-06-12T13:30:00Z".parse()?;
    // ANCHOR: TimeZone
    let there = TimeZone::named("Asia/Tokyo").map(|zone| leaves.time_in(zone));
    // ANCHOR_END: TimeZone
    assert_eq!(there, Some(Time::new(22, 30)));
    Ok(())
}

#[test]
fn a_date_in_the_wrong_form_is_refused() {
    // ANCHOR: ParseError
    let day: Result<Date, ParseError> = "12 June".parse();
    let said = day.map_err(|error| error.to_string());
    // ANCHOR_END: ParseError
    assert!(said.is_err());
}
