// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Date and time: the computer's time zone and clock, which an administrator
//! sets, and how the person reads them (`region` in windowd.json(5)).
//!
//! One question of the system's unlocks the zone and the network's clock
//! (ADR 1272). A time by hand is no setting that authd(8) lists: it is asked
//! about by itself, through elevate(8).
//!
//! A time zone is found by a city, a country or the zone's name in the
//! tables of the time zone database, and each result shows its time. The
//! ticks of the taskbar's clock are here too; their home is the taskbar's
//! page.

use std::path::Path;
use std::time::Duration;

use dukui::command::uses;
use dukui::format::{DateStyle, Width};
use dukui::prelude::*;
use dukui::subscription::every;
use dukui::time::Weekday;
use dukui::{AdministratorPlan, Attributes, Carried, NotAdministered, UnlockedPage};
use icu_normalizer::DecomposingNormalizerBorrowed;
use serde_json::{Value, json};
use settings_file::region::{self, DateOrder, Day, Formats, Hours, Region, is_tag};

use super::lock::{self, Lock};
use super::power::{heading, labeled};
use super::{Group, Page};
use crate::ai::{Ai, Can};
use crate::computer::{self, Computer, Outcome};
use crate::key::Key::{self, Desktop, Windows};
use crate::look::{Face, Ground, Press, press};
use crate::rows::{Leaves, Row, note, own_that_leaves, ticks};
use crate::store::{Changes, Store, StoreCommand};
use crate::whole::{self, Changing};

const HOURS: Key = Windows("region.hours");
const DATE: Key = Windows("region.date");
const FIRST_DAY: Key = Windows("region.first_day");

/// Where the locale of the person's formats is, the first that has it.
const FORMATS: [Key; 2] = [Windows("region.formats"), Windows("locale.formats")];

/// The element that says why the last change was not made.
const REFUSED: &str = "date-refused";

/// How high the row of a zone that was found is.
const RESULT: f64 = 26.0;

/// The most zones that show for what is typed.
const FOUND_MOST: usize = 8;

/// The most zones that are read of the database's table, well over the
/// some 450 that it has.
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
        own_that_leaves("time-zone", [HOURS, DATE, FIRST_DAY], Clock::new)
            .words(t!("time-zone"))
            .words(t!("time-zone-words"))
            .words(t!("over-network"))
            .words(t!("by-hand"))
            .words(t!("set-clock"))
            .words(t!("hours"))
            .words(t!("hours-12"))
            .words(t!("hours-24"))
            .words(t!("dates"))
            .words(t!("week-starts"))
            .words(t!("reading-words"))
            .ai(Ai::Read)
            .reads()
            .lets(HOURS, t!("hours"), hours_can(), Ai::Change)
            .lets(DATE, t!("dates"), dates_can(), Ai::Change)
            .lets(FIRST_DAY, t!("week-starts"), first_day_can(), Ai::Change)
            .for_everyone("time.zone", t!("time-zone"), whole::zones_can(), None)
            .for_everyone("time.automatic", t!("over-network"), TRUE_FALSE, None),
        ticks([
            (Desktop("taskbar.date"), t!("clock-date")),
            (Desktop("taskbar.seconds"), t!("clock-seconds")),
        ])
        .label(t!("on-the-taskbar"))
        .ai(Ai::Change),
        note(t!("follow-country")).beside(),
    ]
}

/// timedatectl(1)'s words for the clock that the network sets.
const TRUE_FALSE: Can = Can::OnOff(Some(["true", "false"]));

/// What the hours of the day can be written as.
fn hours_can() -> Can {
    Can::One { of: vec![("12", t!("hours-12")), ("24", t!("hours-24"))], unset: None }
}

/// The orders that a date can be written in, each as today reads in it.
fn dates_can() -> Can {
    let today = dukui::system::today();
    Can::One {
        of: DateOrder::WORDS.map(|(word, _)| (word, dated(word, today))).into(),
        unset: None,
    }
}

/// The days that a week can begin on, as the box of the page has them.
fn first_day_can() -> Can {
    let of = ["monday", "saturday", "sunday"].map(|day| (day, weekday(day))).into();
    Can::One { of, unset: None }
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

/// The zones of the database in `zoneinfo`, with their countries' names,
/// and UTC. The table read has a line for each country, so that one that
/// shares its clock with a neighbor is found by its own name.
fn zones(zoneinfo: &Path) -> Vec<Zone> {
    let read = |name: &str| std::fs::read_to_string(zoneinfo.join(name)).unwrap_or_default();
    let countries = read("iso3166.tab");
    let country = |code: &str| {
        let lines = countries.lines().filter_map(|line| line.split_once('\t'));
        lines.filter(|(its, _)| *its == code).map(|(_, name)| name).next()
    };
    let table = read("zone.tab");
    let lines = table.lines().filter(|line| !line.starts_with('#'));
    let zone = |line: &str| {
        let mut fields = line.split('\t');
        let code = fields.next()?;
        let name = fields.nth(1)?;
        let comment = fields.next().unwrap_or_default();
        let place = match country(code) {
            Some(country) => format!("{}, {country}", city(name)),
            None => city(name),
        };
        Some(Zone { name: name.to_owned(), place, comment: comment.to_owned() })
    };
    let utc = Zone {
        name: "UTC".into(),
        place: "UTC".into(),
        comment: "Coordinated Universal Time".into(),
    };
    std::iter::once(utc).chain(lines.filter_map(zone)).take(ZONES_MOST).collect()
}

/// `text` as the search compares it: without case and accents, as the search
/// of the desktop's menu takes a name.
fn folded(text: &str) -> String {
    let apart = DecomposingNormalizerBorrowed::new_nfkd();
    let letters = apart.normalize_iter(text.chars()).filter_map(|letter| match letter {
        // The combining accents.
        '\u{300}'..='\u{36f}' => None,
        // A letter with a stroke has no parts to take apart.
        'ø' | 'Ø' => Some('o'),
        'ł' | 'Ł' => Some('l'),
        'đ' | 'Đ' => Some('d'),
        _ => Some(letter),
    });
    letters.flat_map(char::to_lowercase).collect()
}

/// The zones that every word of `typed` finds, at most [`FOUND_MOST`], those
/// whose city begins with the first word before the others.
fn found<'a>(zones: &'a [Zone], typed: &str) -> Vec<&'a Zone> {
    let words: Vec<String> = typed.split_whitespace().map(folded).collect();
    let Some(first) = words.first() else { return Vec::new() };
    let all = |zone: &&Zone| {
        let text = folded(&format!("{} {} {}", zone.place, zone.comment, zone.name));
        words.iter().all(|word| text.contains(word))
    };
    let mut found: Vec<&Zone> = zones.iter().filter(all).collect();
    found.sort_by_cached_key(|zone| !folded(&zone.place).starts_with(first));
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
    /// Has the system ask an administrator to unlock the page.
    Unlock,
    /// The page is unlocked, or not.
    Unlocked(Carried<Result<UnlockedPage, NotAdministered>>),
    /// The person locks the page.
    Lock,
    /// A page that was unlocked is locked.
    Locked,
    /// Whether the clock is set over the network.
    Heard(Result<bool, Text>),
    /// The same, asked because time has passed.
    Seen(Result<bool, Text>),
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
    /// Sets a key of `region` to a word of the file's.
    Read(Key, String),
}

impl Commands for ClockCommand {
    fn id(&self) -> &'static str {
        match self {
            ClockCommand::Unlock => "clock.unlock",
            ClockCommand::Unlocked(_) => "clock.unlocked",
            ClockCommand::Lock => "clock.lock",
            ClockCommand::Locked => "clock.locked",
            ClockCommand::Heard(_) => "clock.heard",
            ClockCommand::Typed(_) => "clock.typed",
            ClockCommand::Zone(_) => "clock.zone",
            ClockCommand::Network(_) => "clock.network",
            ClockCommand::ByHand(_) => "clock.by-hand",
            ClockCommand::Set => "clock.set",
            ClockCommand::Changed(_) => "clock.changed",
            ClockCommand::Tick => "clock.tick",
            ClockCommand::Seen(_) => "clock.seen",
            ClockCommand::Read(..) => "clock.read",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ClockCommand::Heard(_)
            | ClockCommand::Seen(_)
            | ClockCommand::Changed(_)
            | ClockCommand::Unlocked(_)
            | ClockCommand::Locked
            | ClockCommand::Tick => Attributes::new().internal(),
            // The person's alone: no page is unlocked for a client's call.
            ClockCommand::Unlock => {
                Attributes::new().uses(&[uses::SYSTEM_ELEVATE]).not_scriptable()
            }
            ClockCommand::Zone(_) | ClockCommand::Network(_) | ClockCommand::Set => {
                Attributes::new().uses(&[uses::SYSTEM_ELEVATE])
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ClockCommand::Unlock => Some(t!("unlock-page")),
            ClockCommand::Lock => Some(t!("lock-page")),
            ClockCommand::Typed(_) => Some(t!("time-zone")),
            ClockCommand::Network(_) => Some(t!("over-network")),
            ClockCommand::ByHand(_) => Some(t!("by-hand")),
            ClockCommand::Set => Some(t!("set-clock")),
            ClockCommand::Read(HOURS, _) => Some(t!("hours")),
            ClockCommand::Read(DATE, _) => Some(t!("dates")),
            ClockCommand::Read(..) => Some(t!("week-starts")),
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
            ClockCommand::Read(key, _) => ClockCommand::Read(key, value),
            other => other,
        }
    }
}

struct Clock {
    store: Shared<Store>,
    computer: Computer,
    zones: Vec<Zone>,
    /// The computer's zone, none for UTC or an unknown one.
    zone: Option<String>,
    /// The country of that zone, whose habits hold where the person chose
    /// none.
    country: Option<String>,
    typed: String,
    by_hand: String,
    network: Option<Result<bool, Text>>,
    lock: Lock,
    busy: bool,
    /// What an administrator is being asked to change, for the notes.
    changing: Option<Changing>,
    /// Whether the question of the network's clock waits for its answer.
    listening: bool,
    why: Option<Text>,
}

impl Clock {
    fn new(store: Shared<Store>) -> Clock {
        let computer = store.get().computer().clone();
        let mut clock = Clock {
            store,
            zones: zones(&computer.zoneinfo),
            zone: None,
            country: None,
            computer,
            typed: String::new(),
            by_hand: String::new(),
            network: None,
            lock: Lock::default(),
            busy: false,
            changing: None,
            listening: false,
            why: None,
        };
        clock.look();
        clock
    }

    /// Reads which zone the computer is in, and whose country that is where
    /// the zone is another: the zone costs one link, the country a table.
    fn look(&mut self) {
        let zone = region::zone_of(&self.computer.localtime);
        if zone == self.zone {
            return;
        }
        let zoneinfo = &self.computer.zoneinfo;
        self.country = zone.as_deref().and_then(|zone| region::country_of(zoneinfo, zone));
        self.zone = zone;
    }

    fn listen(&self, heard: fn(Result<bool, Text>) -> ClockCommand, cx: &mut Cx<Clock>) {
        let timedatectl = self.computer.timedatectl.clone();
        cx.spawn_blocking(
            move || {
                let status = computer::ask(&timedatectl, &[])?;
                network(&status).ok_or_else(|| t!("computer-unread"))
            },
            heard,
        );
    }

    /// Has the system make the setting `key` of the computer `value`.
    fn set(&mut self, key: &str, value: &str, cx: &mut Cx<Clock>) {
        (self.busy, self.why) = (true, None);
        let plan = AdministratorPlan::setting(key, value);
        let sets = [(key.to_owned(), value.to_owned())];
        self.changing = Some(Changing::by_administrator(&self.store.get(), sets));
        cx.as_administrator(plan, |came| ClockCommand::Changed(lock::outcome(came)));
    }

    /// Sets the clock to what is typed, as an administrator.
    fn set_time(&mut self, cx: &mut Cx<Clock>) {
        (self.busy, self.why) = (true, None);
        let elevate = self.computer.elevate.clone();
        let words = ["timedatectl", "set-time", self.by_hand.trim()].map(str::to_owned);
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
        let found = found(&self.zones, &self.typed);
        if found.is_empty() && !self.typed.trim().is_empty() {
            return text(t!("no-place")).caption().into_element();
        }
        let why = self.lock.why_not();
        let rows = found.into_iter().map(|zone| {
            let words = Text::data(&zone.place);
            let one: Press<ClockCommand> =
                press(Face::Link, words, ClockCommand::Zone(zone.name.clone())).dimmed(why.clone());
            let comment = if zone.comment.is_empty() { &zone.name } else { &zone.comment };
            let time = Self::time_in(Some(&zone.name)).map(|time| text(time).single_line());
            let side = || Element::empty().width(Length::Fixed(8.0));
            let row = row![
                side(),
                col![one.into_element()].width(Length::Fixed(230.0)),
                text(Text::data(comment)).caption().width(Length::Fill),
                time,
                side(),
            ]
            .align(Align::Center)
            .width(Length::Fill)
            .min_height(RESULT);
            Ground::Line.under(row).key(zone.name.clone())
        });
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            return Element::empty();
        }
        Ground::Edge.under(col(rows).spacing(0.0))
    }
}

impl Leaves for Clock {
    fn leaves(&mut self) {
        self.lock.close();
    }
}

impl Component for Clock {
    type Command = ClockCommand;

    fn start(&self, cx: &mut Cx<Clock>) {
        self.listen(ClockCommand::Heard, cx);
    }

    fn subscriptions(&self) -> Subscriptions<ClockCommand> {
        subscriptions![Some(every(Duration::from_secs(10), |_| ClockCommand::Tick))]
    }

    fn view(&self) -> Element<ClockCommand> {
        let today = dukui::system::today();
        let date = dukui::format::date(today, DateStyle::Full);
        let zone = self.zone.as_deref().map_or_else(|| "UTC".into(), city);
        let large = TextStyle::body().size(34.0);
        let now = Self::time_in(None).map(|time| text(time).style(large).into_element());
        let top = row![now, text(t!("date-and-city", date = date, city = zone)).caption()]
            .spacing(14.0)
            .align(Align::Baseline);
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
                        .on_submit(ClockCommand::Set)
                        .placeholder(t!("by-hand-like"))
                        .max_length(19)
                        .width(Length::Fixed(200.0));
                    row![field, button(ClockCommand::Set)].spacing(10.0).align(Align::Center)
                });
                col![labeled(None, tick), hand.map(|hand| labeled(None, hand))].spacing(10.0)
            }
        };
        let why = self.why.clone().map(|why| {
            let words = text(t!("not-changed", why = why)).into_element();
            words.id(REFUSED)
        });
        let lock = self.lock.row(ClockCommand::Unlock, ClockCommand::Lock);
        let zone = col![top, heading(t!("time-zone"), true), lock, search, results, network, why];
        col![zone.spacing(12.0), self.reading()].spacing(12.0)
    }

    fn command_state(&self, command: &ClockCommand) -> CommandState {
        match command {
            ClockCommand::Zone(_) | ClockCommand::Network(_) | ClockCommand::Set if self.busy => {
                CommandState::unavailable(t!("asking"))
            }
            ClockCommand::Zone(_) | ClockCommand::Network(_) => {
                self.lock.why_not().map_or_else(CommandState::available, CommandState::unavailable)
            }
            ClockCommand::Unlock if matches!(self.lock, Lock::Asks) => {
                CommandState::unavailable(t!("asking"))
            }
            ClockCommand::Set if self.by_hand.trim().is_empty() => {
                CommandState::unavailable(t!("by-hand-none"))
            }
            ClockCommand::Read(key, _) if self.store.get().is_fixed(*key) => {
                CommandState::unavailable(t!("fixed")).managed()
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ClockCommand, cx: &mut Cx<Clock>) {
        match command {
            ClockCommand::Unlock => {
                (self.lock, self.why) = (Lock::Asks, None);
                cx.unlock_page(PAGE.id, |page| ClockCommand::Unlocked(Carried::new(page)));
            }
            ClockCommand::Unlocked(said) => {
                let said = said.into_inner();
                // The person went to another page before they answered.
                if !matches!(self.lock, Lock::Asks) {
                    return;
                }
                self.why = self.lock.heard(said);
                if let Lock::Open(page) = &self.lock {
                    cx.spawn(page.locked(), |()| ClockCommand::Locked).latest("lock");
                }
                if matches!(self.lock, Lock::EachAsks) {
                    // The button that the person pressed is gone.
                    cx.announce(t!("page-asks-each"));
                }
                if let Some(why) = &self.why {
                    cx.announce(t!("not-changed", why = why.clone()));
                    cx.scroll_into_sight(REFUSED);
                }
            }
            ClockCommand::Lock => self.lock.close(),
            ClockCommand::Locked => {
                if self.lock.ended() {
                    cx.announce(t!("page-locked"));
                }
            }
            ClockCommand::Heard(network) => {
                self.network = Some(network);
                self.busy = false;
            }
            ClockCommand::Typed(typed) => self.typed = typed,
            ClockCommand::Zone(zone) => self.set("time.zone", &zone, cx),
            ClockCommand::Network(on) => {
                self.set("time.automatic", if on { "true" } else { "false" }, cx);
            }
            ClockCommand::ByHand(typed) => self.by_hand = typed,
            ClockCommand::Set => self.set_time(cx),
            ClockCommand::Changed(outcome) => {
                let changing = self.changing.take();
                match outcome {
                    Outcome::Done => {
                        self.typed.clear();
                        if let Some(changing) = changing {
                            cx.spawn_blocking(move || changing.note(), |()| ClockCommand::Tick);
                        }
                    }
                    Outcome::Canceled => {}
                    Outcome::Failed(why) => {
                        cx.announce(t!("not-changed", why = why.clone()));
                        cx.scroll_into_sight(REFUSED);
                        self.why = Some(why);
                    }
                }
                self.look();
                self.listen(ClockCommand::Heard, cx);
            }
            // Something else than this page may set the zone.
            ClockCommand::Tick => {
                self.look();
                if !self.busy && !self.listening {
                    self.listening = true;
                    self.listen(ClockCommand::Seen, cx);
                }
            }
            // A service that is away for a moment leaves what it said.
            ClockCommand::Seen(network) => {
                self.listening = false;
                if !self.busy && (network.is_ok() || !matches!(self.network, Some(Ok(_)))) {
                    self.network = Some(network);
                }
            }
            ClockCommand::Read(key, value) => self.choose(key, &value, cx),
        }
    }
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

impl Clock {
    /// The formats as windowd(8) tells them to every program: what the person
    /// chose, then the locale they or their session have the formats of, and
    /// the rest their country's.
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
        let named = |key: &Key| word(*key).filter(|tag| is_tag(tag));
        chosen.formats = FORMATS.iter().find_map(named).or_else(|| self.computer.formats.clone());
        Formats::of(&chosen, "en-US", self.country.as_deref())
    }

    /// How the person reads the time and the date.
    fn reading(&self) -> Element<ClockCommand> {
        let formats = self.formats();
        let today = dukui::system::today();
        let hours = dukui::choice(word_of(&Hours::WORDS, &formats.hours), |value: String| {
            ClockCommand::Read(HOURS, value)
        })
        .of(Hours::WORDS.map(|(word, _)| word.to_owned()))
        .label(|word: &String| if word == "12" { t!("hours-12") } else { t!("hours-24") })
        .radio_row();
        let dates = dukui::choice(word_of(&DateOrder::WORDS, &formats.order()), |value: String| {
            ClockCommand::Read(DATE, value)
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
        let week = dukui::choice(first, |value: String| ClockCommand::Read(FIRST_DAY, value))
            .of(days)
            .label(|word: &String| weekday(word))
            .combo()
            .width(Length::Fixed(240.0));
        col![
            heading(t!("how-i-read-it"), false),
            labeled(Some(t!("hours")), hours.into_element()),
            labeled(Some(t!("dates")), dates.into_element()),
            labeled(Some(t!("week-starts")), week.into_element()),
        ]
        .spacing(10.0)
    }

    /// Gives `key` of `region` the word `value`.
    fn choose(&self, key: Key, value: &str, cx: &mut Cx<Clock>) {
        let label = ClockCommand::Read(key, String::new()).message();
        let value: Value = json!(value);
        let set = StoreCommand::Set(Changes {
            key,
            label: label.unwrap_or_else(|| t!("hours")),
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
    fn a_client_unlocks_no_page_and_is_asked_about_for_each_change_of_the_computer() {
        assert!(ClockCommand::Unlock.attributes().not_scriptable);
        let (zone, network) = (ClockCommand::Zone("UTC".into()), ClockCommand::Network(true));
        for command in [zone, network, ClockCommand::Set] {
            assert_eq!(command.attributes().uses, [uses::SYSTEM_ELEVATE], "{command:?}");
        }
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
    fn a_city_is_found_with_and_without_its_accents() {
        let zones = [zone("America/Sao_Paulo", "Sao Paulo, Brazil", "")];
        for typed in ["São Paulo", "sao", "SÃO"] {
            assert_eq!(found(&zones, typed).len(), 1, "{typed}");
        }
        let zones = [zone("Africa/Abidjan", "Abidjan, Côte d'Ivoire", "")];
        assert_eq!(found(&zones, "cote").len(), 1);
    }

    #[test]
    fn every_country_is_found_by_its_own_line_and_utc_beside_them() {
        let folder = std::env::temp_dir().join(format!("zones-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let countries = "DE\tGermany\nSE\tSweden\nNL\tNetherlands\nIS\tIceland\n";
        std::fs::write(folder.join("iso3166.tab"), countries).unwrap();
        let table = "# comment\nDE\t+5\tEurope/Berlin\nSE\t+5\tEurope/Stockholm\n\
                     NL\t+5\tEurope/Amsterdam\nIS\t+6\tAtlantic/Reykjavik\n";
        std::fs::write(folder.join("zone.tab"), table).unwrap();
        let zones = zones(&folder);
        for (typed, name) in [
            ("Stockholm", "Europe/Stockholm"),
            ("Sweden", "Europe/Stockholm"),
            ("Amsterdam", "Europe/Amsterdam"),
            ("Netherlands", "Europe/Amsterdam"),
            ("Iceland", "Atlantic/Reykjavik"),
            ("utc", "UTC"),
        ] {
            assert_eq!(found(&zones, typed)[0].name, name, "{typed}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn whether_the_network_sets_the_clock_is_what_timedatectl_says() {
        assert_eq!(network("              NTP service: active\n"), Some(true));
        assert_eq!(network("NTP service: inactive"), Some(false));
        assert_eq!(network("Local time: x"), None);
    }
}
