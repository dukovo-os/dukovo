// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients may do with each setting.
//!
//! Every row of a page says it beside its keys, with [`Row::ai`]: whether a
//! client may change it, whether the person is asked each time, whether a
//! client may only find it and show it, or whether it is not there for a
//! client at all. A row that says nothing is not there. A key that is on two
//! pages has the stricter of the two classes, so that no page is the way
//! around another.
//!
//! What a client asks for may be stricter than its setting, by the value it
//! has and the one it would get ([`Setting::class`]): to turn an aid on helps,
//! and to turn it off may leave the person unable to read the next question.
//!
//! [`settings`] is the list that the clients' commands go by. A setting that
//! a client does not find, though its page shows it, has [`Ai::Never`] or is
//! of a thing that this computer does not have. `ai/classes.txt` has the
//! class of every row, and a test holds the pages to it.
//!
//! [`Row::ai`]: crate::rows::Row::ai

use std::ops::RangeInclusive;

use dukui::{Text, t};
use file_work::administrator::VALUE_MAX;
use serde_json::{Value, json};
use settings_file::hours::minute_of_day;

use crate::key::{Key, word_of};
use crate::pages::{PAGES, Page};
use crate::rows::Shows;
use crate::search::Finds;
use crate::store::{Store, rounded};
use crate::whole::{self, after};

/// The most seconds of [`Can::After`]: a day.
const DAY: u32 = 24 * 60 * 60;

/// What an AI client may do with a setting, from the freest to the strictest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ai {
    /// It may change it. The person is asked, until they say that it need not
    /// be.
    Change,
    /// It may change it, and the person is asked each time: what could leave
    /// them unable to go on, or without noticing it.
    Ask,
    /// It may find it and show it to the person, who changes it.
    Read,
    /// There is no such setting for it.
    Never,
}

/// What a setting can be, for whoever does not set it by its control.
#[derive(Clone, Debug)]
pub enum Can {
    /// On or off. The two words are what the file has for each, where it has
    /// no flag.
    OnOff(Option<[&'static str; 2]>),
    /// One of these, each with what it is called.
    One {
        /// The words, as [`Key::value_of`] takes them.
        of: Vec<(&'static str, Text)>,
        /// The one that it is while the key has no value.
        unset: Option<&'static str>,
    },
    /// A whole number, said as the slider says it.
    Whole(RangeInclusive<u32>, Shows),
    /// A number.
    Number(RangeInclusive<f64>),
    /// A time of the day, "HH:MM". Without a value it is this one.
    Time(&'static str),
    /// So many seconds after the last touch, up to a day, or `off`.
    After,
    /// A name that the computer looks up.
    Name {
        /// Which, for a client.
        such: String,
        /// What one is called.
        said: fn(&str) -> Text,
    },
    /// What the person alone sets, on its page.
    ByHand,
}

/// One setting: a key of a row, or an element that a page draws itself.
#[derive(Clone, Debug)]
pub struct Setting {
    /// The ID of its page.
    pub page: &'static str,
    /// What a client names it by: the name of its key, or for an element
    /// `PAGE/NAME`.
    pub name: String,
    /// The row of the page that has it, by the name it is scrolled to by.
    pub row: &'static str,
    /// Its key, unless it is an element or of the whole computer.
    pub key: Option<Key>,
    /// Whether it is of the whole computer, by the name that authd(8) lists it
    /// by ([`crate::whole`]).
    pub whole: bool,
    /// What the page calls it.
    pub title: Text,
    /// What it is called away from its page: with the page, where another
    /// setting has the same title, and with the heading, where that is on the
    /// same page.
    pub called: Text,
    /// The heading that it is under, if one is.
    pub heading: Option<Text>,
    /// What else finds it.
    pub words: Vec<Text>,
    /// What it can be.
    pub can: Can,
    /// What a client may do with it.
    pub ai: Ai,
    /// Whether what it is says something of the person, so that a client
    /// that wants to know it is asked about.
    pub reads: bool,
    /// Whether this computer has it.
    pub(crate) there: Option<fn(&Store) -> bool>,
    /// What a search reads of it, which [`settings`] puts together.
    pub(crate) finds: Finds,
}

impl Can {
    /// What `value` is, with what counts while the key has none.
    #[must_use]
    pub fn now(&self, value: &Value) -> Value {
        match (self, value) {
            (Can::One { unset: Some(word), .. } | Can::Time(word), Value::Null) => json!(word),
            _ => value.clone(),
        }
    }

    /// `value` in the person's words, as its row shows it.
    #[must_use]
    pub fn said(&self, value: &Value) -> Text {
        let value = self.now(value);
        if value.is_null() {
            return t!("setting-unset");
        }
        match self {
            Can::OnOff(None) if value == true => t!("setting-on"),
            Can::OnOff(None) => t!("setting-off"),
            Can::OnOff(Some([on, _])) if value == *on => t!("setting-on"),
            Can::OnOff(Some(_)) => t!("setting-off"),
            Can::One { of, .. } => {
                let word = word_of(&value);
                let its = of.iter().find(|(its, _)| *its == word);
                its.map_or_else(|| Text::data(&word), |(_, words)| words.clone())
            }
            Can::Whole(_, shows) => {
                match value.as_u64().and_then(|value| u32::try_from(value).ok()) {
                    Some(number) => shows.words(number),
                    None => Text::data(&word_of(&value)),
                }
            }
            Can::Number(_) => match value.as_f64() {
                Some(number) => t!("number", value = number),
                None => Text::data(&word_of(&value)),
            },
            Can::Time(_) => Text::data(&word_of(&value)),
            Can::After => after(word_of(&value).parse().unwrap_or(0)),
            Can::Name { said, .. } => said(&word_of(&value)),
            Can::ByHand => Text::verbatim(""),
        }
    }

    /// `value` as a client writes it.
    #[must_use]
    pub fn plain(&self, value: &Value) -> String {
        let value = self.now(value);
        match self {
            Can::OnOff(words) => {
                let on = words.map_or(json!(true), |[on, _]| json!(on));
                if value == on { "on" } else { "off" }.to_owned()
            }
            // A whole one without the point that the file has.
            Can::Number(_) => value.as_f64().map_or_else(String::new, |number| number.to_string()),
            _ => word_of(&value),
        }
    }

    /// The value of `key`, or of a setting of the whole computer, that a
    /// client writes as `word`, if it can be that.
    #[must_use]
    pub fn read(&self, key: Option<Key>, word: &str) -> Option<Value> {
        let value_of = |word: &str| key.map_or_else(|| word.into(), |key| key.value_of(word));
        match self {
            Can::OnOff(words) => {
                let on = match word {
                    "on" | "true" => true,
                    "off" | "false" => false,
                    _ => return None,
                };
                Some(words.map_or(json!(on), |[ticked, not]| json!(if on { ticked } else { not })))
            }
            Can::One { of, .. } => of.iter().any(|(its, _)| *its == word).then(|| value_of(word)),
            Can::Whole(range, _) => {
                word.parse::<u32>().ok().filter(|number| range.contains(number)).map(Value::from)
            }
            Can::Number(range) => {
                let number = word.parse::<f64>().ok().filter(|number| range.contains(number))?;
                Some(rounded(number))
            }
            Can::Time(_) => minute_of_day(word).map(|_| json!(word)),
            // Written in one way only, as authd takes it.
            Can::After => {
                let seconds = word.parse::<u32>().ok().filter(|it| (1..=DAY).contains(it));
                let is = word == "off" || seconds.is_some_and(|it| it.to_string() == word);
                is.then(|| json!(word))
            }
            Can::Name { .. } => is_name(word).then(|| json!(word)),
            Can::ByHand => None,
        }
    }

    /// What it can be, for a client: words that [`Can::read`] takes.
    #[must_use]
    pub fn takes(&self) -> String {
        match self {
            Can::OnOff(_) => "on, off".to_owned(),
            Can::One { of, .. } => of.iter().map(|(word, _)| *word).collect::<Vec<_>>().join(", "),
            Can::Whole(range, shows) => {
                format!("{} to {}{}", range.start(), range.end(), shows.unit())
            }
            Can::Number(range) => format!("{} to {}", range.start(), range.end()),
            Can::Time(_) => "00:00 to 23:59".to_owned(),
            Can::After => format!("off, or 1 to {DAY} seconds"),
            Can::Name { such, .. } => such.clone(),
            Can::ByHand => "set on its page alone".to_owned(),
        }
    }
}

impl Setting {
    /// What it takes to have it go from `from` to `to`: the class of its row,
    /// or [`Ai::Ask`] where that takes something from the person.
    #[must_use]
    pub fn class(&self, from: &Value, to: &Value) -> Ai {
        let takes = self.key.is_some_and(|key| takes_away(key, &self.can.now(from), to));
        if takes { self.ai.max(Ai::Ask) } else { self.ai }
    }

    /// Whether a client can find it on this computer.
    #[must_use]
    pub fn is_offered(&self, store: &Store) -> bool {
        self.ai != Ai::Never && self.there.is_none_or(|there| there(store))
    }

    /// What it is now, or nothing for an element, and for a setting of the
    /// whole computer that cannot be read.
    #[must_use]
    pub fn now(&self, store: &Store) -> Value {
        if self.whole {
            let word = whole::now(store.computer(), &self.name);
            return word.and_then(|word| self.can.read(None, &word)).unwrap_or(Value::Null);
        }
        self.key.map_or(Value::Null, |key| self.can.now(&store.value(key)))
    }
}

/// Whether `word` can be a name that the computer looks up: no option of a
/// command, and no way out of a folder. authd(8) holds each plan to the same.
fn is_name(word: &str) -> bool {
    word.len() <= VALUE_MAX
        && word.bytes().next().is_some_and(|byte| byte.is_ascii_alphanumeric())
        && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_/+".contains(&b))
}

/// Whether `key` going from `from` to `to` may leave the person unable to go
/// on or to notice it, though a change of the setting is otherwise a small
/// matter: an aid that goes off or gets weaker, files that are kept for a
/// shorter time, or more kept of what they do.
fn takes_away(key: Key, from: &Value, to: &Value) -> bool {
    let less = |order: &[&str]| {
        let at = |value: &Value| order.iter().position(|word| value == word);
        at(to) < at(from)
    };
    let lower = || to.as_f64() < from.as_f64();
    match key {
        // The aids that show or say more. The next question is drawn and
        // read out by them.
        Key::Windows("look.theme") => from == "high-contrast" && to != "high-contrast",
        Key::Windows("look.transparency" | "look.motion") => from == "reduced" && to != "reduced",
        Key::Windows("look.time") => from == "longer" && to != "longer",
        Key::Windows("look.size") => less(&["normal", "larger", "largest"]),
        Key::Windows("colors.filter") => from != "none" && to != from,
        Key::Windows("colors.strength" | "magnifier.percent" | "pointer.size") => lower(),
        Key::Windows("magnifier.on" | "reader.mark" | "pointer.locate") => to == false,
        // Without a mouse the touchpad is what the person says no with.
        Key::Windows("touchpad.enabled") => to != "on",
        // What is thrown away sooner, or not kept.
        Key::Files("trash.days") => {
            let days = |value: &Value| value.as_f64().unwrap_or(f64::INFINITY);
            days(to) < days(from)
        }
        Key::Files("ask_trash") => to == false,
        Key::Documents("saving.how") => to != "by-itself",
        Key::Documents("saving.when_leaving" | "versions.keep") => to == false,
        Key::Documents("versions.percent") => lower(),
        // What is kept of what the person copied and looked for.
        Key::Desktop("clipboard.history") => to == true,
        Key::Desktop("clipboard.hours") => to.as_f64() > from.as_f64(),
        Key::Files("search.remember") => to == true,
        _ => false,
    }
}

/// Every setting of the pages, in their order, also those that no client
/// hears of. A key is there once, on the first page that has it.
#[must_use]
pub fn settings() -> Vec<Setting> {
    let mut all: Vec<Setting> = Vec::new();
    for page in PAGES {
        for its in page.settings() {
            match all.iter_mut().find(|other| other.key.is_some() && other.key == its.key) {
                Some(other) => {
                    other.ai = other.ai.max(its.ai);
                    other.reads |= its.reads;
                    other.words.push(its.title);
                    other.words.extend(its.words);
                    other.there = other.there.and(its.there);
                }
                None => all.push(its),
            }
        }
    }
    let titles: Vec<(&str, String)> =
        all.iter().map(|its| (its.page, its.title.in_english())).collect();
    for (at, its) in all.iter_mut().enumerate() {
        its.finds = Finds::of(its);
        let is_same = |(_, title): &&(&str, String)| *title == titles[at].1;
        if titles.iter().filter(is_same).count() < 2 {
            continue;
        }
        let Some(page) = Page::named(its.page) else { continue };
        let (row, title) = (its.title.clone(), (page.title)());
        let on_page = titles.iter().filter(is_same).filter(|(page, _)| *page == its.page).count();
        its.called = match &its.heading {
            Some(heading) if on_page > 1 => {
                t!("found-under", row = row, page = title, heading = heading.clone())
            }
            _ => t!("found-row", row = row, page = title),
        };
    }
    all
}

#[cfg(test)]
mod tests;
