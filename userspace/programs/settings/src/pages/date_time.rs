// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Date and time: the computer's time zone and clock, which
//! timedatectl(1) sets as an administrator, and how the person reads them
//! (`region` in windowd.json(5)).
//!
//! A time zone is found by a city, a country or the zone's name in the
//! tables of the time zone database, and each result shows its time.

use std::path::Path;
use std::time::Duration;

use dukui::Attributes;
use dukui::format::{DateStyle, Width};
use dukui::prelude::*;
use dukui::subscription::every;
use dukui::time::Weekday;
use serde_json::{Value, json};
use settings_file::region::{self, DateOrder, Day, Formats, Hours, Region};

use super::power::{heading, labeled};
use super::{Group, Page};
use crate::computer::{self, Computer, Outcome};
use crate::key::Key::{self, Windows};
use crate::look::{Face, Press, press, title};
use crate::rows::{Row, link, own};
use crate::store::{Changes, Store, StoreCommand};

const HOURS: Key = Windows("region.hours");
const DATE: Key = Windows("region.date");
const FIRST_DAY: Key = Windows("region.first_day");

/// The most zones that show for what is typed.
const FOUND_MOST: usize = 8;

/// The most zones that are read of the database's table, well over the
/// some 350 that it has.
const ZONES_MOST: usize = 1000;

/// The most characters of what is typed, more than any city's or zone's
/// name has.
const TYPED_MOST: usize = 64;

/// How wide the search and its results are.
const SEARCH: f64 = 520.0;

pub(super) const PAGE: Page = Page {
    id: "date-and-time",
    group: Group::DateAndTime,
    title: || t!("date-and-time"),
    words: || t!("date-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        own("time-zone", [], Clock::new).words(t!("time-zone")).words(t!("time-zone-words")),
        own("reading", [HOURS, DATE, FIRST_DAY], Reading::new)
            .words(t!("hours"))
            .words(t!("reading-words")),
        link(None, t!("seconds-on-taskbar"), "taskbar"),
    ]
}

/// A zone of the database.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Zone {
    /// Its name, such as `America/Denver`.
    name: String,
    /// Its city and country, as they show.
    place: String,
    /// What the database says of it, such as `Mountain (most areas)`.
    comment: String,
}

/// The city of the zone `name`.
fn city(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).replace('_', " ")
}

/// The zones of the database in `zoneinfo`, with their countries' names.
fn zones(zoneinfo: &Path) -> Vec<Zone> {
    let read = |name: &str| std::fs::read_to_string(zoneinfo.join(name)).unwrap_or_default();
    let countries = read("iso3166.tab");
    let country = |code: &str| {
        let lines = countries.lines().filter_map(|line| line.split_once('\t'));
        lines.filter(|(its, _)| *its == code).map(|(_, name)| name).next()
    };
    let table = read("zone1970.tab");
    let lines = table.lines().filter(|line| !line.starts_with('#'));
    let zone = |line: &str| {
        let mut fields = line.split('\t');
        let codes = fields.next()?;
        let name = fields.nth(1)?;
        let comment = fields.next().unwrap_or_default();
        let first = codes.split(',').next().and_then(country);
        let place = match first {
            Some(country) => format!("{}, {country}", city(name)),
            None => city(name),
        };
        Some(Zone { name: name.to_owned(), place, comment: comment.to_owned() })
    };
    lines.filter_map(zone).take(ZONES_MOST).collect()
}

/// The zones that every word of `typed` finds, at most [`FOUND_MOST`], those
/// whose city begins with the first word before the others.
fn found<'a>(zones: &'a [Zone], typed: &str) -> Vec<&'a Zone> {
    let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
    let Some(first) = words.first() else { return Vec::new() };
    let all = |zone: &&Zone| {
        let text = format!("{} {} {}", zone.place, zone.comment, zone.name).to_lowercase();
        words.iter().all(|word| text.contains(word))
    };
    let mut found: Vec<&Zone> = zones.iter().filter(all).collect();
    found.sort_by_key(|zone| !zone.place.to_lowercase().starts_with(first));
    found.truncate(FOUND_MOST);
    found
}

/// Whether what `timedatectl` says has the clock set over the network.
fn network(status: &str) -> Option<bool> {
    let line = status.lines().find_map(|line| line.trim().strip_prefix("NTP service:"))?;
    Some(line.trim() == "active")
}

#[derive(Clone, Debug, PartialEq)]
enum ClockCommand {
    /// Whether the clock is set over the network.
    Heard(Result<bool, Text>),
    /// The search box holds this.
    Typed(String),
    /// The person chose a zone.
    Zone(String),
    /// The person ticked whether the network sets the clock.
    Network(bool),
    /// The box of the time by hand holds this.
    ByHand(String),
    /// Sets the clock to what that box holds.
    Set,
    /// The change was made, or not.
    Changed(Outcome),
    /// The time shown is older.
    Tick,
}

impl Commands for ClockCommand {
    fn id(&self) -> &'static str {
        match self {
            ClockCommand::Heard(_) => "clock.heard",
            ClockCommand::Typed(_) => "clock.typed",
            ClockCommand::Zone(_) => "clock.zone",
            ClockCommand::Network(_) => "clock.network",
            ClockCommand::ByHand(_) => "clock.by-hand",
            ClockCommand::Set => "clock.set",
            ClockCommand::Changed(_) => "clock.changed",
            ClockCommand::Tick => "clock.tick",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ClockCommand::Heard(_) | ClockCommand::Changed(_) | ClockCommand::Tick => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ClockCommand::Typed(_) => Some(t!("time-zone")),
            ClockCommand::Network(_) => Some(t!("over-network")),
            ClockCommand::ByHand(_) => Some(t!("by-hand")),
            ClockCommand::Set => Some(t!("set-clock")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for ClockCommand {
    fn with_value(self, value: bool) -> ClockCommand {
        match self {
            ClockCommand::Network(_) => ClockCommand::Network(value),
            other => other,
        }
    }
}

impl SetsValue<String> for ClockCommand {
    fn with_value(self, value: String) -> ClockCommand {
        match self {
            ClockCommand::Typed(_) => ClockCommand::Typed(value),
            ClockCommand::ByHand(_) => ClockCommand::ByHand(value),
            other => other,
        }
    }
}

struct Clock {
    computer: Computer,
    zones: Vec<Zone>,
    /// The computer's zone, none for UTC or an unknown one.
    zone: Option<String>,
    typed: String,
    by_hand: String,
    network: Option<Result<bool, Text>>,
    busy: bool,
    why: Option<Text>,
}

impl Clock {
    #[expect(clippy::needless_pass_by_value, reason = "`own` takes a maker of this shape")]
    fn new(store: Shared<Store>) -> Clock {
        let computer = store.get().computer().clone();
        Clock {
            zones: zones(&computer.zoneinfo),
            zone: region::zone_of(&computer.localtime),
            computer,
            typed: String::new(),
            by_hand: String::new(),
            network: None,
            busy: false,
            why: None,
        }
    }

    fn listen(&self, cx: &mut Cx<Clock>) {
        let timedatectl = self.computer.timedatectl.clone();
        cx.spawn_blocking(
            move || {
                let status = computer::ask(&timedatectl, &[])?;
                network(&status).ok_or_else(|| t!("computer-unread"))
            },
            ClockCommand::Heard,
        );
    }

    /// Runs `timedatectl` with `words` as an administrator.
    fn change(&mut self, words: [&str; 2], cx: &mut Cx<Clock>) {
        if self.busy {
            return;
        }
        (self.busy, self.why) = (true, None);
        let elevate = self.computer.elevate.clone();
        let words = ["timedatectl", words[0], words[1]].map(str::to_owned);
        cx.spawn_blocking(
            move || computer::as_administrator(&elevate, &words),
            ClockCommand::Changed,
        );
    }

    /// The time in the zone `name`, or in the person's for none.
    fn time_in(name: Option<&str>) -> Option<Text> {
        let now = dukui::system::now();
        let zone = match name {
            Some(name) => dukui::time::TimeZone::named(name)?,
            None => dukui::system::time_settings().zone(),
        };
        let time = now.time_in(zone);
        Some(dukui::format::time(time))
    }

    fn results(&self) -> Element<ClockCommand> {
        let rows = found(&self.zones, &self.typed).into_iter().map(|zone| {
            let words = Text::data(&zone.place);
            let one: Press<ClockCommand> =
                press(Face::Link, words, ClockCommand::Zone(zone.name.clone()));
            let comment = if zone.comment.is_empty() { &zone.name } else { &zone.comment };
            let time = Self::time_in(Some(&zone.name)).map(|time| text(time).single_line());
            row![
                col![one.into_element()].width(Length::Fixed(220.0)),
                text(Text::data(comment)).caption().width(Length::Fill),
                time,
            ]
            .spacing(10.0)
            .align(Align::Center)
        });
        col(rows).spacing(6.0)
    }
}

impl Component for Clock {
    type Command = ClockCommand;

    fn start(&self, cx: &mut Cx<Clock>) {
        self.listen(cx);
    }

    fn subscriptions(&self) -> Subscriptions<ClockCommand> {
        subscriptions![Some(every(Duration::from_secs(10), |_| ClockCommand::Tick))]
    }

    fn view(&self) -> Element<ClockCommand> {
        let today = dukui::system::today();
        let date = dukui::format::date(today, DateStyle::Full);
        let zone = self.zone.as_deref().map_or_else(|| "UTC".into(), city);
        let large = TextStyle::body().size(34.0);
        let now = Self::time_in(None).map(|time| title(time, large, 2).into_element());
        let top = row![now, text(t!("date-and-city", date = date, city = zone)).caption()]
            .spacing(14.0)
            .align(Align::Center);
        let search = dukui::search_field(&self.typed, ClockCommand::Typed)
            .placeholder(t!("find-zone"))
            .max_length(TYPED_MOST)
            .width(Length::Fixed(SEARCH));
        let results = col![self.results()].max_width(SEARCH);
        let network = match &self.network {
            None => Element::empty(),
            Some(Err(why)) => text(why.clone()).caption().into_element(),
            Some(Ok(on)) => {
                let tick = toggle(*on, ClockCommand::Network).into_element();
                // A time by hand is for a clock that nothing else sets.
                let hand = (!on).then(|| {
                    let field = text_field(&self.by_hand, ClockCommand::ByHand)
                        .placeholder(t!("by-hand-like"))
                        .max_length(19)
                        .width(Length::Fixed(200.0));
                    row![field, button(ClockCommand::Set)].spacing(10.0).align(Align::Center)
                });
                col![labeled(None, tick), hand.map(|hand| labeled(None, hand))].spacing(10.0)
            }
        };
        let why = self.why.clone().map(|why| text(t!("not-changed", why = why)).into_element());
        col![top, heading(t!("time-zone"), true), search, results, network, why].spacing(12.0)
    }

    fn command_state(&self, command: &ClockCommand) -> CommandState {
        match command {
            ClockCommand::Zone(_) | ClockCommand::Network(_) | ClockCommand::Set if self.busy => {
                CommandState::unavailable(t!("asking"))
            }
            ClockCommand::Set if self.by_hand.trim().is_empty() => {
                CommandState::unavailable(t!("by-hand-none"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ClockCommand, cx: &mut Cx<Clock>) {
        match command {
            ClockCommand::Heard(network) => {
                self.network = Some(network);
                self.busy = false;
            }
            ClockCommand::Typed(typed) => self.typed = typed,
            ClockCommand::Zone(zone) => self.change(["set-timezone", &zone], cx),
            ClockCommand::Network(on) => {
                self.change(["set-ntp", if on { "true" } else { "false" }], cx);
            }
            ClockCommand::ByHand(typed) => self.by_hand = typed,
            ClockCommand::Set => {
                let time = self.by_hand.trim().to_owned();
                self.change(["set-time", &time], cx);
            }
            ClockCommand::Changed(outcome) => {
                match outcome {
                    Outcome::Done => self.typed.clear(),
                    Outcome::Canceled => {}
                    Outcome::Failed(why) => self.why = Some(why),
                }
                self.zone = region::zone_of(&self.computer.localtime);
                self.listen(cx);
            }
            ClockCommand::Tick => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ReadingCommand {
    /// Sets a key of `region` to a word of the file's.
    Set(Key, String),
}

impl Commands for ReadingCommand {
    fn id(&self) -> &'static str {
        "reading.set"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        let ReadingCommand::Set(key, _) = self;
        Some(match *key {
            HOURS => t!("hours"),
            DATE => t!("dates"),
            _ => t!("week-starts"),
        })
    }
}

impl SetsValue<String> for ReadingCommand {
    fn with_value(self, value: String) -> ReadingCommand {
        let ReadingCommand::Set(key, _) = self;
        ReadingCommand::Set(key, value)
    }
}

struct Reading {
    store: Shared<Store>,
    /// The country of the computer's time zone, whose habits hold where the
    /// person chose none.
    country: Option<String>,
}

/// The word of the file for `is` among `words`.
fn word_of<T: PartialEq>(words: &[(&'static str, T)], is: &T) -> String {
    words.iter().find(|(_, its)| its == is).map_or_else(String::new, |(word, _)| (*word).into())
}

/// The day `day` of the file in DukUI's words.
fn weekday(day: &str) -> Text {
    let at = Day::WORDS.iter().position(|(word, _)| *word == day).unwrap_or(0);
    let days = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];
    dukui::format::weekday(days[at], Width::Long)
}

/// Today's date in digits in the order `order` of the file.
fn dated(order: &str, today: Date) -> Text {
    let (year, month, day) = (today.year(), today.month(), today.day());
    let written = match order {
        "day-first" => format!("{day}/{month}/{year}"),
        "year-first" => format!("{year}-{month:02}-{day:02}"),
        _ => format!("{month}/{day}/{year}"),
    };
    Text::data(&written)
}

impl Reading {
    fn new(store: Shared<Store>) -> Reading {
        let computer = store.get().computer().clone();
        let zone = region::zone_of(&computer.localtime);
        let country = zone.and_then(|zone| region::country_of(&computer.zoneinfo, &zone));
        Reading { store, country }
    }

    /// The formats as they are for the person: what they chose, and the
    /// rest their country's.
    fn formats(&self) -> Formats {
        let store = self.store.get();
        let word = |key| store.value(key).as_str().map(str::to_owned);
        let of = |words: &[(&str, Hours)], key| {
            word(key).and_then(|is| words.iter().find(|(word, _)| *word == is).map(|w| w.1))
        };
        let mut chosen = Region { hours: of(&Hours::WORDS, HOURS), ..Region::default() };
        chosen.date = word(DATE)
            .and_then(|is| DateOrder::WORDS.iter().find(|(word, _)| *word == is).map(|w| w.1));
        chosen.first_day = word(FIRST_DAY)
            .and_then(|is| Day::WORDS.iter().find(|(word, _)| *word == is).map(|w| w.1));
        Formats::of(&chosen, "en-US", self.country.as_deref())
    }
}

impl Component for Reading {
    type Command = ReadingCommand;

    fn view(&self) -> Element<ReadingCommand> {
        let formats = self.formats();
        let today = dukui::system::today();
        let hours = dukui::choice(word_of(&Hours::WORDS, &formats.hours), |value: String| {
            ReadingCommand::Set(HOURS, value)
        })
        .of(Hours::WORDS.map(|(word, _)| word.to_owned()))
        .label(|word: &String| if word == "12" { t!("hours-12") } else { t!("hours-24") })
        .radio();
        let order = formats.date.unwrap_or(DateOrder::MonthFirst);
        let dates = dukui::choice(word_of(&DateOrder::WORDS, &order), |value: String| {
            ReadingCommand::Set(DATE, value)
        })
        .of(DateOrder::WORDS.map(|(word, _)| word.to_owned()))
        .label(move |word: &String| dated(word, today))
        .combo()
        .width(Length::Fixed(240.0));
        let first = word_of(&Day::WORDS, &formats.first_day);
        let mut days: Vec<String> = ["monday", "saturday", "sunday"].map(str::to_owned).into();
        if !days.contains(&first) {
            days.push(first.clone());
        }
        let week = dukui::choice(first, |value: String| ReadingCommand::Set(FIRST_DAY, value))
            .of(days)
            .label(|word: &String| weekday(word))
            .combo()
            .width(Length::Fixed(240.0));
        let note = text(t!("follow-country")).caption();
        col![
            heading(t!("how-i-read-it"), false),
            labeled(Some(t!("hours")), hours.into_element()),
            labeled(Some(t!("dates")), dates.into_element()),
            labeled(Some(t!("week-starts")), week.into_element()),
            labeled(None, note.into_element()),
        ]
        .spacing(10.0)
    }

    fn command_state(&self, command: &ReadingCommand) -> CommandState {
        let ReadingCommand::Set(key, _) = command;
        if self.store.get().is_fixed(*key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: ReadingCommand, cx: &mut Cx<Reading>) {
        let ReadingCommand::Set(key, value) = command;
        let label =
            ReadingCommand::Set(key, String::new()).message().unwrap_or_else(|| t!("hours"));
        let value: Value = json!(value);
        let set = StoreCommand::Set(Changes {
            key,
            label,
            dimmed: None,
            value,
            percent: false,
            mirror: None,
        });
        cx.send(&self.store, set);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(name: &str, place: &str, comment: &str) -> Zone {
        Zone { name: name.into(), place: place.into(), comment: comment.into() }
    }

    #[test]
    fn a_zone_is_found_by_its_city_its_country_its_name_and_what_is_said_of_it() {
        let zones = [
            zone("America/Denver", "Denver, United States", "Mountain (most areas)"),
            zone("Europe/Berlin", "Berlin, Germany", ""),
        ];
        let names = |typed| found(&zones, typed).iter().map(|z| &z.name[..]).collect::<Vec<_>>();
        for typed in ["denv", "united states", "america/den", "Mountain"] {
            assert_eq!(names(typed), ["America/Denver"], "{typed}");
        }
        assert_eq!(names("germany berlin"), ["Europe/Berlin"]);
        assert!(names("  ").is_empty() && names("paris").is_empty());
    }

    #[test]
    fn no_more_than_eight_zones_show_and_those_that_begin_so_come_first() {
        let mut zones: Vec<Zone> =
            (0..12).map(|at| zone(&format!("A/{at}"), &format!("Old Tex {at}"), "")).collect();
        zones.push(zone("B/Tex", "Tex, Land", ""));
        let found = found(&zones, "tex");
        assert_eq!(found.len(), FOUND_MOST);
        assert_eq!(found[0].name, "B/Tex");
    }

    #[test]
    fn whether_the_network_sets_the_clock_is_what_timedatectl_says() {
        assert_eq!(network("              NTP service: active\n"), Some(true));
        assert_eq!(network("NTP service: inactive"), Some(false));
        assert_eq!(network("Local time: x"), None);
    }
}
