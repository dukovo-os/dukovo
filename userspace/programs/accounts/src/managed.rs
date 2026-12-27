// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of a managed account (ADR 1110), as authd(8) keeps them and
//! the `user` command and the web console send and show them.
//!
//! A managed account is a Standard account with one to [`MANAGERS_MAX`]
//! managers, who set its rules and answer its asks. Its rules here are
//! those enforced now: what it may install ([`Installs`]), where it signs
//! in ([`Places`]) and when ([`Window`]); whether an AI client may act for
//! its person ([`AiActions`]); and whether the person connects to other
//! computers and shares folders ([`Allows`]). A preset ([`Preset`]) is a
//! way to fill them, named for what a person needs, never for an age:
//! Dukovo asks for, estimates and keeps no age (ADR 0126).
//!
//! authd's file of these rules, and what it does at their limits, are in
//! authd(8); `user rules` shows and changes them.

use std::fmt;

/// The most managers an account has.
pub const MANAGERS_MAX: usize = 8;
/// The most sign-in windows an account has: two a day.
pub const WINDOWS_MAX: usize = 14;
/// The most minutes a manager gives, or a person asks for, at a time:
/// four hours.
pub const MORE_MAX: u32 = 240;

/// What a managed account may install for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installs {
    /// Anything a Standard account may.
    Allowed,
    /// What a manager said yes to: an app not yet approved is asked for.
    Ask,
    /// Nothing.
    Never,
}

impl Installs {
    /// The rule named `word`.
    pub fn parse(word: &str) -> Option<Installs> {
        match word {
            "allowed" => Some(Installs::Allowed),
            "ask" => Some(Installs::Ask),
            "never" => Some(Installs::Never),
            _ => None,
        }
    }

    /// Its name.
    pub fn word(self) -> &'static str {
        match self {
            Installs::Allowed => "allowed",
            Installs::Ask => "ask",
            Installs::Never => "never",
        }
    }
}

/// Whether an AI client may take actions on a person's behalf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiActions {
    /// The person decides, as on an account with no managers.
    Allowed,
    /// A manager is asked first. What a managed account has with no rule.
    Ask,
    /// None.
    Never,
}

impl AiActions {
    /// The rule named `word`.
    pub fn parse(word: &str) -> Option<AiActions> {
        match word {
            "allowed" => Some(AiActions::Allowed),
            "ask" => Some(AiActions::Ask),
            "never" => Some(AiActions::Never),
            _ => None,
        }
    }

    /// Its name.
    pub fn word(self) -> &'static str {
        match self {
            AiActions::Allowed => "allowed",
            AiActions::Ask => "ask",
            AiActions::Never => "never",
        }
    }
}

/// Whether a person may do a thing that is never asked for, such as
/// connecting to other computers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allows {
    /// As on an account with no managers. What a managed account has with
    /// no rule.
    Allowed,
    /// The person does not.
    Never,
}

impl Allows {
    /// The rule named `word`.
    pub fn parse(word: &str) -> Option<Allows> {
        match word {
            "allowed" => Some(Allows::Allowed),
            "never" => Some(Allows::Never),
            _ => None,
        }
    }

    /// Its name.
    pub fn word(self) -> &'static str {
        match self {
            Allows::Allowed => "allowed",
            Allows::Never => "never",
        }
    }
}

/// A place an account signs in from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The machine's own terminals: its consoles, its serial lines and
    /// its desktop.
    Screen,
    /// SSH, from another machine.
    Ssh,
    /// The machine's shared folders, over SMB.
    Shares,
}

impl Place {
    /// Every place, in the order they are written.
    pub const ALL: [Place; 3] = [Place::Screen, Place::Ssh, Place::Shares];

    /// The place named `word`.
    pub fn parse(word: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|place| place.word() == word)
    }

    /// Its name.
    pub fn word(self) -> &'static str {
        match self {
            Place::Screen => "screen",
            Place::Ssh => "ssh",
            Place::Shares => "shares",
        }
    }

    fn bit(self) -> u8 {
        match self {
            Place::Screen => 1,
            Place::Ssh => 2,
            Place::Shares => 4,
        }
    }
}

/// The places an account signs in from. None is a rule too: the account
/// signs in nowhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Places(u8);

impl Places {
    /// The places a managed account signs in from when no rule says.
    pub const DEFAULT: Places = Places(1);

    /// Whether it holds `place`.
    pub fn has(self, place: Place) -> bool {
        self.0 & place.bit() != 0
    }

    /// The places of a list of their names, `screen ssh` or `screen,ssh`.
    ///
    /// # Errors
    ///
    /// A word that names no place, in words.
    pub fn parse(text: &str) -> Result<Places, String> {
        let mut places = Places(0);
        for word in text.split([' ', ',']).filter(|word| !word.is_empty()) {
            let place = Place::parse(word).ok_or_else(|| {
                format!("{word:?} is no place: the places are screen, ssh and shares")
            })?;
            places.0 |= place.bit();
        }
        Ok(places)
    }

    /// The places it holds.
    pub fn list(self) -> impl Iterator<Item = Place> {
        Place::ALL.into_iter().filter(move |&place| self.has(place))
    }
}

impl fmt::Display for Places {
    /// Their names with a space between, as `screen ssh`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words: Vec<&str> = self.list().map(Place::word).collect();
        f.write_str(&words.join(" "))
    }
}

/// The names of the days, Monday first, as a window writes them.
pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// When an account may be signed in on some days: from a time to a later
/// one, in the machine's time zone, as `mon-fri 07:00-20:00`. A window
/// does not run past midnight; one that would is two windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// Whether it holds each day, Monday first.
    pub days: [bool; 7],
    /// Its start, in minutes after midnight.
    pub from: u16,
    /// Its end, in minutes after midnight, after its start: 1440 for
    /// midnight at the day's end.
    pub to: u16,
}

impl Window {
    /// The window `text` writes: days, a space and two times.
    ///
    /// The days are `daily`, or a list with commas of days (`sat`) and
    /// runs of days (`mon-fri`); the times are `HH:MM-HH:MM`, where the
    /// end may be `24:00`.
    ///
    /// # Errors
    ///
    /// What in `text` is wrong, in words.
    pub fn parse(text: &str) -> Result<Window, String> {
        let (days, times) = text.trim().split_once(' ').ok_or_else(|| {
            format!("{text:?} is no window: write its days and its times, as mon-fri 07:00-20:00")
        })?;
        let days = parse_days(days)?;
        let (from, to) = times.trim().split_once('-').ok_or_else(|| {
            format!("{times:?} are no times: write a start and an end, as 07:00-20:00")
        })?;
        let (from, to) = (parse_time(from)?, parse_time(to)?);
        if from >= to {
            return Err(format!(
                "{times} ends before it starts: a window across midnight is two, as \
                 {} 20:00-24:00 and the next day's 00:00-07:00",
                days_text(days)
            ));
        }
        Ok(Window { days, from, to })
    }

    /// Whether it holds the day `weekday` (0 is Monday) at `minute` after
    /// midnight.
    pub fn holds(&self, weekday: usize, minute: u16) -> bool {
        self.days[weekday] && (self.from..self.to).contains(&minute)
    }
}

impl fmt::Display for Window {
    /// As [`Window::parse`] reads it, its days in their shortest form.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let time = |minutes: u16| format!("{:02}:{:02}", minutes / 60, minutes % 60);
        write!(f, "{} {}-{}", days_text(self.days), time(self.from), time(self.to))
    }
}

fn parse_days(text: &str) -> Result<[bool; 7], String> {
    let day = |word: &str| {
        DAYS.iter().position(|&day| day == word).ok_or_else(|| {
            format!("{word:?} is no day: the days are mon, tue, wed, thu, fri, sat and sun")
        })
    };
    if text == "daily" {
        return Ok([true; 7]);
    }
    let mut days = [false; 7];
    for item in text.split(',') {
        match item.split_once('-') {
            Some((first, last)) => {
                let (first, last) = (day(first)?, day(last)?);
                if first > last {
                    return Err(format!(
                        "{item} runs backward, as a week starts on Monday: write it as {}-sun,mon-{}",
                        DAYS[first], DAYS[last]
                    ));
                }
                days[first..=last].fill(true);
            }
            None => days[day(item)?] = true,
        }
    }
    Ok(days)
}

/// The days in their shortest form: `daily`, runs of three days or more as
/// `mon-fri`, and the rest listed with commas.
fn days_text(days: [bool; 7]) -> String {
    if days.iter().all(|&held| held) {
        return "daily".into();
    }
    let mut items = Vec::new();
    let mut at = 0;
    while at < 7 {
        if !days[at] {
            at += 1;
            continue;
        }
        let start = at;
        while at < 7 && days[at] {
            at += 1;
        }
        if at - start >= 3 {
            items.push(format!("{}-{}", DAYS[start], DAYS[at - 1]));
        } else {
            items.extend(DAYS[start..at].iter().map(|day| (*day).to_string()));
        }
    }
    items.join(",")
}

fn parse_time(text: &str) -> Result<u16, String> {
    let wrong = || format!("{text:?} is no time: write it as 07:00, from 00:00 to 24:00");
    let (hours, minutes) = text.split_once(':').ok_or_else(wrong)?;
    if hours.len() != 2 || minutes.len() != 2 {
        return Err(wrong());
    }
    let hours: u16 = hours.parse().map_err(|_| wrong())?;
    let minutes: u16 = minutes.parse().map_err(|_| wrong())?;
    if minutes > 59 || hours > 24 || (hours == 24 && minutes != 0) {
        return Err(wrong());
    }
    Ok(hours * 60 + minutes)
}

/// The windows of a list with `;` between them, as a request sends them;
/// none for an empty one.
///
/// # Errors
///
/// What is wrong with a window, or more than [`WINDOWS_MAX`] of them.
pub fn parse_windows(text: &str) -> Result<Vec<Window>, String> {
    let windows: Vec<Window> = text
        .split(';')
        .filter(|item| !item.trim().is_empty())
        .map(Window::parse)
        .collect::<Result<_, _>>()?;
    if windows.len() > WINDOWS_MAX {
        return Err(format!(
            "{} windows are more than the {WINDOWS_MAX} an account has",
            windows.len()
        ));
    }
    Ok(windows)
}

/// The windows as [`parse_windows`] reads them.
pub fn windows_text(windows: &[Window]) -> String {
    let texts: Vec<String> = windows.iter().map(Window::to_string).collect();
    texts.join(";")
}

/// A change to a managed account's rules: each one given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RulesChange {
    /// What it may install.
    pub installs: Option<Installs>,
    /// Where it signs in.
    pub places: Option<Places>,
    /// When it signs in: none for any time.
    pub hours: Option<Vec<Window>>,
    /// Minutes more from now, past its hours; 0 ends what was given.
    pub more: Option<u32>,
    /// Whether an AI client may act for its person.
    pub ai_actions: Option<AiActions>,
    /// Whether the person connects to other computers.
    pub connecting: Option<Allows>,
    /// Whether the person shares folders with other people here.
    pub sharing: Option<Allows>,
}

impl RulesChange {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == RulesChange::default()
    }
}

/// A way to fill a managed account's rules, by what its person needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// Installs asked for, the machine's screen only, 07:00 to 20:00.
    Strict,
    /// Installs asked for, the machine's screen only, any time: what an
    /// account gets when it is made managed.
    Balanced,
    /// Installs allowed, the screen and SSH, any time.
    Light,
}

impl Preset {
    /// Every preset, strictest first.
    pub const ALL: [Preset; 3] = [Preset::Strict, Preset::Balanced, Preset::Light];

    /// The preset named `word`.
    pub fn parse(word: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| preset.word() == word)
    }

    /// Its name.
    pub fn word(self) -> &'static str {
        match self {
            Preset::Strict => "strict",
            Preset::Balanced => "balanced",
            Preset::Light => "light",
        }
    }

    /// Its rules, as one change that sets each.
    pub fn rules(self) -> RulesChange {
        let every_day = Window { days: [true; 7], from: 7 * 60, to: 20 * 60 };
        let (installs, places, hours, ai_actions) = match self {
            Preset::Strict => (Installs::Ask, Places::DEFAULT, vec![every_day], AiActions::Never),
            Preset::Balanced => (Installs::Ask, Places::DEFAULT, Vec::new(), AiActions::Ask),
            Preset::Light => (
                Installs::Allowed,
                Places(Place::Screen.bit() | Place::Ssh.bit()),
                Vec::new(),
                AiActions::Allowed,
            ),
        };
        let allows = match self {
            Preset::Strict => Allows::Never,
            Preset::Balanced | Preset::Light => Allows::Allowed,
        };
        RulesChange {
            installs: Some(installs),
            places: Some(places),
            hours: Some(hours),
            more: None,
            ai_actions: Some(ai_actions),
            connecting: Some(allows),
            sharing: Some(allows),
        }
    }

    /// The preset whose rules are `rules`, if any: each rule of an account
    /// and no more time.
    pub fn of(rules: &RulesChange) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| preset.rules() == *rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_read_back_as_written() {
        for text in [
            "mon-fri 07:00-20:00",
            "sat,sun 08:30-21:00",
            "daily 00:00-24:00",
            "mon,wed,fri 15:00-17:45",
            "mon-wed,sat 06:00-07:00",
        ] {
            let window = Window::parse(text).unwrap();
            assert_eq!(window.to_string(), text);
        }
    }

    #[test]
    fn days_are_written_in_their_shortest_form() {
        let window = Window::parse("tue,mon,wed,thu,fri 09:00-10:00").unwrap();
        assert_eq!(window.to_string(), "mon-fri 09:00-10:00");
        let all = Window::parse("mon-sun 09:00-10:00").unwrap();
        assert_eq!(all.to_string(), "daily 09:00-10:00");
    }

    #[test]
    fn a_window_holds_its_start_and_not_its_end() {
        let window = Window::parse("mon-fri 07:00-20:00").unwrap();
        assert!(window.holds(0, 7 * 60));
        assert!(window.holds(4, 20 * 60 - 1));
        assert!(!window.holds(4, 20 * 60));
        assert!(!window.holds(5, 12 * 60));
        let to_midnight = Window::parse("sun 20:00-24:00").unwrap();
        assert!(to_midnight.holds(6, 1439));
    }

    #[test]
    fn wrong_windows_say_what_is_wrong() {
        let wrong = |text: &str| Window::parse(text).unwrap_err();
        assert!(wrong("mon-fri").contains("is no window"));
        assert!(wrong("monday 07:00-08:00").contains("is no day"));
        assert!(wrong("fri-mon 07:00-08:00").contains("runs backward"));
        assert!(wrong("mon 7:00-08:00").contains("is no time"));
        assert!(wrong("mon 07:60-08:00").contains("is no time"));
        assert!(wrong("mon 24:30-08:00").contains("is no time"));
        assert!(wrong("mon 20:00-07:00").contains("across midnight is two"));
        assert!(wrong("mon 08:00-08:00").contains("ends before it starts"));
        assert!(wrong("mon 24:00-24:00").contains("ends before it starts"));
    }

    #[test]
    fn windows_go_in_one_field_with_semicolons() {
        let windows = parse_windows("mon-fri 07:00-20:00; sat,sun 08:00-21:00").unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows_text(&windows), "mon-fri 07:00-20:00;sat,sun 08:00-21:00");
        assert_eq!(parse_windows("").unwrap(), Vec::new());
        let many = vec!["mon 01:00-02:00"; WINDOWS_MAX + 1].join(";");
        assert!(parse_windows(&many).unwrap_err().contains("more than the 14"));
    }

    #[test]
    fn places_read_in_either_form_and_write_in_one() {
        let places = Places::parse("ssh,screen").unwrap();
        assert!(places.has(Place::Screen) && places.has(Place::Ssh) && !places.has(Place::Shares));
        assert_eq!(places.to_string(), "screen ssh");
        assert_eq!(Places::parse("screen ssh").unwrap(), places);
        assert_eq!(Places::parse("").unwrap().to_string(), "");
        assert!(Places::parse("web").unwrap_err().contains("is no place"));
    }

    #[test]
    fn ai_actions_reads_back_its_three_words() {
        for rule in [AiActions::Allowed, AiActions::Ask, AiActions::Never] {
            assert_eq!(AiActions::parse(rule.word()), Some(rule));
        }
        assert_eq!(AiActions::parse("sometimes"), None);
    }

    #[test]
    fn allows_reads_back_its_two_words() {
        for rule in [Allows::Allowed, Allows::Never] {
            assert_eq!(Allows::parse(rule.word()), Some(rule));
        }
        assert_eq!(Allows::parse("ask"), None);
    }

    #[test]
    fn presets_are_found_from_their_rules() {
        for preset in Preset::ALL {
            assert_eq!(Preset::of(&preset.rules()), Some(preset));
        }
        let balanced = Preset::Balanced.rules();
        for other in [
            RulesChange { installs: Some(Installs::Never), ..balanced.clone() },
            RulesChange { ai_actions: Some(AiActions::Allowed), ..balanced.clone() },
            RulesChange { connecting: Some(Allows::Never), ..balanced.clone() },
            RulesChange { sharing: Some(Allows::Never), ..balanced },
        ] {
            assert_eq!(Preset::of(&other), None);
        }
    }
}
