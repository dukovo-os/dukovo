// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dates, times, known forms, ranges and stars, by a program that finds a
//! hotel and one that records a voice.

use std::ops::RangeInclusive;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Stay {
    nights: RangeInclusive<Date>,
    arrival: Time,
    price: RangeInclusive<u32>,
    stars: f32,
}

impl Default for Stay {
    fn default() -> Stay {
        let june = |day| Date::new(2026, 6, day).expect("a day of June");
        Stay {
            nights: june(12)..=june(15),
            arrival: Time::new(18, 30),
            price: 60..=140,
            stars: 3.0,
        }
    }
}

#[derive(Commands)]
enum StayCommand {
    /// Sets the first and the last day.
    Nights(RangeInclusive<Date>),
    /// Sets when the guests arrive.
    Arrival(Time),
    /// Sets the least and the most a night may cost.
    Price(RangeInclusive<u32>),
    /// Sets how many stars the hotel has at least.
    Stars(f32),
}

impl Component for Stay {
    type Command = StayCommand;

    fn view(&self) -> Element<StayCommand> {
        form![
            // ANCHOR: date_range_field
            date_range_field(self.nights.clone(), StayCommand::Nights)
                .shortcuts([RangeShortcut::LastDays(7), RangeShortcut::ThisMonth]),
            // ANCHOR_END: date_range_field
            // ANCHOR: time_field
            time_field(self.arrival, StayCommand::Arrival),
            // ANCHOR_END: time_field
            // ANCHOR: range_slider
            range_slider(self.price.clone(), StayCommand::Price).range(20..=300).step(10).gap(20),
            // ANCHOR_END: range_slider
            // ANCHOR: rating
            rating(self.stars, StayCommand::Stars).clearable(),
            // ANCHOR_END: rating
            // ANCHOR: rating_shown
            labeled(t!("stay-guests"), rating_shown(4.5).accessible_name(t!("stay-guests"))),
            // ANCHOR_END: rating_shown
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: StayCommand, _cx: &mut Cx<Self>) {
        match command {
            StayCommand::Nights(nights) => self.nights = nights,
            StayCommand::Arrival(arrival) => self.arrival = arrival,
            StayCommand::Price(price) => self.price = price,
            StayCommand::Stars(stars) => self.stars = stars,
        }
    }
}

#[dukui::preview]
fn date_range_field_picture() -> App {
    shown(Stay::default, 460.0, 260.0)
}

#[dukui::preview]
fn time_field_picture() -> App {
    date_range_field_picture()
}

#[dukui::preview]
fn range_slider_picture() -> App {
    date_range_field_picture()
}

#[dukui::preview]
fn rating_picture() -> App {
    date_range_field_picture()
}

#[dukui::preview]
fn rating_shown_picture() -> App {
    date_range_field_picture()
}

struct Guest {
    born: Date,
    phone: String,
}

#[derive(Commands)]
enum GuestCommand {
    /// Sets the birthday.
    Born(Date),
    /// Sets the phone number.
    Phone(String),
}

impl Component for Guest {
    type Command = GuestCommand;

    fn view(&self) -> Element<GuestCommand> {
        let today = Date::new(2026, 6, 12).expect("a day of June");
        // ANCHOR: InputPattern
        let phone = InputPattern::Phone;
        let wrong = phone.check(&self.phone).err();
        // ANCHOR_END: InputPattern
        form![
            // ANCHOR: date_field
            date_field(self.born, GuestCommand::Born).range(today.plus_months(-1440)..=today),
            // ANCHOR_END: date_field
            text_field(&self.phone, GuestCommand::Phone).pattern(phone).error(wrong),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: GuestCommand, _cx: &mut Cx<Self>) {
        match command {
            GuestCommand::Born(born) => self.born = born,
            GuestCommand::Phone(phone) => self.phone = phone,
        }
    }
}

fn guest() -> Guest {
    let born = Date::new(1995, 12, 10).expect("a day of December");
    Guest { born, phone: "+12125550123".to_owned() }
}

#[dukui::preview]
fn date_field_picture() -> App {
    shown(guest, 360.0, 130.0)
}

#[dukui::preview]
fn input_pattern_picture() -> App {
    date_field_picture()
}

struct Recorder {
    record: Option<Shortcut>,
    stop: Option<Shortcut>,
    hint: bool,
}

#[derive(Commands)]
enum RecorderCommand {
    /// Records the voice.
    Record,
    /// Sets the keys that begin a recording.
    RecordKeys(Option<Shortcut>),
    /// Gives the keys of Stop to Record.
    TakeFromStop,
    /// Closes the hint.
    GotIt,
}

impl Component for Recorder {
    type Command = RecorderCommand;

    fn view(&self) -> Element<RecorderCommand> {
        let stop = self.stop;
        form![
            // ANCHOR: teaching_tip
            button(RecorderCommand::Record).teaching_tip(
                self.hint,
                teaching_tip(t!("recorder-hint"), t!("recorder-hint-words"))
                    .dismiss(RecorderCommand::GotIt),
            ),
            // ANCHOR_END: teaching_tip
            // ANCHOR: shortcut_field
            shortcut_field(self.record, RecorderCommand::RecordKeys).taken_by(move |keys| {
                (stop == Some(*keys)).then(|| Taken {
                    name: t!("recorder-stop"),
                    take: Some(RecorderCommand::TakeFromStop),
                })
            }),
            // ANCHOR_END: shortcut_field
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: RecorderCommand, _cx: &mut Cx<Self>) {
        match command {
            RecorderCommand::Record | RecorderCommand::GotIt => self.hint = false,
            RecorderCommand::RecordKeys(keys) => self.record = keys,
            RecorderCommand::TakeFromStop => self.record = self.stop.take(),
        }
    }
}

// ANCHOR: NotAShortcut
fn keys(written: &str) -> Result<Shortcut, dukui::NotAShortcut> {
    written.parse()
}
// ANCHOR_END: NotAShortcut

fn recorder() -> Recorder {
    let of = |written| Some(keys(written).expect("the keys of a shortcut"));
    Recorder { record: of("Ctrl+R"), stop: of("Ctrl+."), hint: false }
}

#[dukui::preview]
fn shortcut_field_picture() -> App {
    shown(recorder, 360.0, 130.0)
}

#[dukui::preview]
fn teaching_tip_picture() -> App {
    shown(|| Recorder { hint: true, ..recorder() }, 360.0, 260.0)
}

#[test]
fn a_stay_is_found_by_the_keys() {
    let mut app = TestApp::showing(Stay::default());
    app.click(Role::TimeField, "Arrival");
    app.press("Home");
    app.press("Up");
    assert_eq!(app.find(Role::TimeField, "Arrival").value(), "19:30");
    app.find(Role::Slider, "Stars").perform(dukui::access::Action::Focus);
    app.press("5");
    assert_eq!(app.find(Role::Slider, "Stars").value(), "5 stars of 5");
}

#[test]
fn a_phone_number_that_is_cut_short_is_named() {
    let mut app = TestApp::showing(guest());
    app.find(Role::TextField, "Phone").perform(dukui::access::Action::Focus);
    app.press("End");
    for _ in 0..8 {
        app.press("Backspace");
    }
    assert!(!app.find(Role::TextField, "Phone").description().is_empty());
}

#[test]
fn keys_that_stop_has_are_taken_from_it() {
    let mut app = TestApp::showing(recorder());
    app.click(Role::Button, "Record keys");
    app.press("Ctrl+.");
    app.click(Role::Link, "Take it from there");
    assert_eq!(app.find(Role::Button, "Record keys").value(), "Control+.");
}

#[test]
fn a_hint_is_closed_with_its_button() {
    let mut app = TestApp::new(teaching_tip_picture());
    app.click(Role::Button, "Got it");
    app.expect_none(Role::Button, "Got it");
}

#[test]
fn days_times_and_ranges_are_read_as_what_they_are() {
    let mut app = TestApp::showing(Stay::default());
    roles::hold(
        &mut app,
        &[
            ("date_range_field", Role::DateField, "From"),
            ("time_field", Role::TimeField, "Arrival"),
            ("range_slider", Role::Slider, "Price, lowest"),
            ("rating", Role::Slider, "Stars"),
            ("rating_shown", Role::Meter, "Guests say"),
        ],
    );
}

#[test]
fn a_day_is_read_as_a_field_of_a_date() {
    let mut app = TestApp::showing(guest());
    roles::hold(&mut app, &[("date_field", Role::DateField, "Born")]);
}

#[test]
fn the_field_of_keys_is_read_as_a_button() {
    let mut app = TestApp::showing(recorder());
    roles::hold(&mut app, &[("shortcut_field", Role::Button, "Record keys")]);
}
