// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The managed accounts' file (ADR 1110): who manages each, and its
//! rules, which only authd reads and writes.
//!
//! [`MANAGED`] has a line for each fact, `NUMBER KEY VALUE`, as the jobs
//! file has: an account is managed while a `manager` line names a manager
//! for its number, and a rule it has no line for has its default
//! ([`Installs::Ask`], [`Places::DEFAULT`], any hour,
//! [`AiActions::Ask`]), which are the balanced ones. Numbers are never
//! given again (ADR 0220), so a rename keeps the lines and nothing else
//! can take them. A key is never given a new meaning: a later rule is a
//! new key, and a line whose key this does not know is kept as it is when
//! the file is written again, so that a release that goes back keeps the
//! rules of the one it left, and they are in force again after the update.
//! A line of a known key whose value cannot be read is kept too, and
//! said once in the log when the file is read; its rule is then the
//! default.
//!
//! [`Rules::allowed`] says until when a managed person may be signed in,
//! from their hours, in the machine's time zone, and the more time a
//! manager gave.

use std::fmt::Write as _;

use accounts::managed::{AiActions, Allows, Installs, Places, RulesChange, Window, windows_text};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{read_text, replace};
use crate::timerd::next::moment;

/// The managed accounts and their rules.
pub(super) const MANAGED: &str = "/system/state/authd/managed";

/// The most bundles an account keeps a manager's yes for; the oldest yes
/// goes first.
const APPROVED_MAX: usize = 256;

/// What the file says first, when authd writes it the first time.
const HEADER: &str = "# Managed accounts (ADR 1110): NUMBER KEY VALUE, written by authd.";

/// A fact of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fact {
    /// A manager of the account, by number.
    Manager(u32),
    /// What it may install.
    Installs(Installs),
    /// Whether an AI client may act for its person.
    AiActions(AiActions),
    /// Whether the person connects to other computers.
    Connecting(Allows),
    /// Whether the person shares folders.
    Sharing(Allows),
    /// Where it signs in.
    Places(Places),
    /// One of its sign-in windows.
    Hours(Window),
    /// The end of the more time a manager gave, in seconds since 1970.
    MoreUntil(i64),
    /// A bundle a manager said yes to, by ID and its publisher's key.
    Approved { id: String, key: String },
    /// A version of an approved bundle that a manager said yes to, though
    /// it asks for more than the one before.
    ApprovedVersion { id: String, version: String },
}

impl Fact {
    fn read(key: &str, value: &str) -> Option<Fact> {
        let pair = || value.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string()));
        Some(match key {
            "manager" => Fact::Manager(value.parse().ok()?),
            "installs" => Fact::Installs(Installs::parse(value)?),
            "ai-actions" => Fact::AiActions(AiActions::parse(value)?),
            "connecting" => Fact::Connecting(Allows::parse(value)?),
            "sharing" => Fact::Sharing(Allows::parse(value)?),
            "places" => Fact::Places(Places::parse(value).ok()?),
            "hours" => Fact::Hours(Window::parse(value).ok()?),
            "more-until" => Fact::MoreUntil(value.parse().ok()?),
            "approved" => pair().map(|(id, key)| Fact::Approved { id, key })?,
            "approved-version" => {
                pair().map(|(id, version)| Fact::ApprovedVersion { id, version })?
            }
            _ => return None,
        })
    }

    fn key(&self) -> &'static str {
        match self {
            Fact::Manager(_) => "manager",
            Fact::Installs(_) => "installs",
            Fact::AiActions(_) => "ai-actions",
            Fact::Connecting(_) => "connecting",
            Fact::Sharing(_) => "sharing",
            Fact::Places(_) => "places",
            Fact::Hours(_) => "hours",
            Fact::MoreUntil(_) => "more-until",
            Fact::Approved { .. } => "approved",
            Fact::ApprovedVersion { .. } => "approved-version",
        }
    }

    fn value(&self) -> String {
        match self {
            Fact::Manager(number) => number.to_string(),
            Fact::Installs(installs) => installs.word().into(),
            Fact::AiActions(ai_actions) => ai_actions.word().into(),
            Fact::Connecting(allows) | Fact::Sharing(allows) => allows.word().into(),
            Fact::Places(places) => places.to_string(),
            Fact::Hours(window) => window.to_string(),
            Fact::MoreUntil(until) => until.to_string(),
            Fact::Approved { id, key } => format!("{id} {key}"),
            Fact::ApprovedVersion { id, version } => format!("{id} {version}"),
        }
    }
}

/// A line of the file: a fact of an account, or a line kept as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Fact { number: u32, fact: Fact },
    Kept { number: Option<u32>, text: String },
}

impl Line {
    fn number(&self) -> Option<u32> {
        match self {
            Line::Fact { number, .. } => Some(*number),
            Line::Kept { number, .. } => *number,
        }
    }
}

/// The managed accounts, as the file has them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Managed {
    lines: Vec<Line>,
}

/// One managed account's rules, with the defaults for those it has no
/// line for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Rules {
    /// Its managers' numbers.
    pub managers: Vec<u32>,
    /// What it may install.
    pub installs: Installs,
    /// Whether an AI client may act for its person.
    pub ai_actions: AiActions,
    /// Whether the person connects to other computers.
    pub connecting: Allows,
    /// Whether the person shares folders.
    pub sharing: Allows,
    /// Where it signs in.
    pub places: Places,
    /// When it signs in: any time when there are none.
    pub hours: Vec<Window>,
    /// The end of the more time a manager gave, in seconds since 1970.
    pub more_until: Option<i64>,
    /// The bundles a manager said yes to, by ID and key.
    pub approved: Vec<(String, String)>,
    /// The versions a manager said yes to, by ID and version.
    pub approved_versions: Vec<(String, String)>,
}

/// Until when a managed person may be signed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Allowed {
    /// Any time: they have no hours.
    Always,
    /// Now, until this moment, in seconds since 1970.
    Until(i64),
    /// Not now: from this moment on, or `None` when the time zone gives
    /// no moment for their next window.
    NotUntil(Option<i64>),
}

impl Managed {
    /// The file, or none when it is not there.
    ///
    /// # Errors
    ///
    /// If it is there and cannot be read.
    pub(super) fn read() -> Result<Managed, String> {
        let text = read_text(MANAGED).map_err(|err| format!("cannot read {MANAGED}: {err}"))?;
        let managed = Managed::parse(&text);
        for line in &managed.lines {
            if let Line::Kept { text, .. } = line
                && split(text).is_some_and(|(_, key, _)| KNOWN.contains(&key))
            {
                eprintln!("authd: {MANAGED}: {text:?} cannot be read, and its rule is the default");
            }
        }
        Ok(managed)
    }

    /// The file in `text`.
    pub(super) fn parse(text: &str) -> Managed {
        let lines = text
            .lines()
            .map(|text| {
                let read = split(text).and_then(|(number, key, value)| {
                    Some(Line::Fact { number, fact: Fact::read(key, value)? })
                });
                read.unwrap_or_else(|| Line::Kept {
                    number: split(text).map(|(number, _, _)| number),
                    text: text.to_string(),
                })
            })
            .collect();
        Managed { lines }
    }

    /// Its text.
    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        if self.lines.is_empty() {
            return text;
        }
        if !matches!(self.lines.first(), Some(Line::Kept { number: None, .. })) {
            text.push_str(HEADER);
            text.push('\n');
        }
        for line in &self.lines {
            match line {
                Line::Fact { number, fact } => {
                    let _ = writeln!(text, "{number} {} {}", fact.key(), fact.value());
                }
                Line::Kept { text: kept, .. } => {
                    text.push_str(kept);
                    text.push('\n');
                }
            }
        }
        text
    }

    /// Writes it whole, into a new file renamed over the old one.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub(super) fn write(&self) -> Result<(), String> {
        replace(MANAGED, &self.text(), 0o600)
    }

    fn facts(&self, number: u32) -> impl Iterator<Item = &Fact> {
        self.lines.iter().filter_map(move |line| match line {
            Line::Fact { number: n, fact } if *n == number => Some(fact),
            _ => None,
        })
    }

    /// The rules of the account `number`, or `None` when it is not managed.
    pub(super) fn rules(&self, number: u32) -> Option<Rules> {
        let mut rules = Rules {
            managers: Vec::new(),
            installs: Installs::Ask,
            ai_actions: AiActions::Ask,
            connecting: Allows::Allowed,
            sharing: Allows::Allowed,
            places: Places::DEFAULT,
            hours: Vec::new(),
            more_until: None,
            approved: Vec::new(),
            approved_versions: Vec::new(),
        };
        for fact in self.facts(number) {
            match fact {
                Fact::Manager(manager) => rules.managers.push(*manager),
                Fact::Installs(installs) => rules.installs = *installs,
                Fact::AiActions(ai_actions) => rules.ai_actions = *ai_actions,
                Fact::Connecting(allows) => rules.connecting = *allows,
                Fact::Sharing(allows) => rules.sharing = *allows,
                Fact::Places(places) => rules.places = *places,
                Fact::Hours(window) => rules.hours.push(*window),
                Fact::MoreUntil(until) => rules.more_until = Some(*until),
                Fact::Approved { id, key } => rules.approved.push((id.clone(), key.clone())),
                Fact::ApprovedVersion { id, version } => {
                    rules.approved_versions.push((id.clone(), version.clone()));
                }
            }
        }
        (!rules.managers.is_empty()).then_some(rules)
    }

    /// The numbers of the managed accounts.
    pub(super) fn accounts(&self) -> Vec<u32> {
        let mut numbers: Vec<u32> = self
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Fact { number, fact: Fact::Manager(_) } => Some(*number),
                _ => None,
            })
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }

    /// The accounts `manager` manages.
    pub(super) fn managed_by(&self, manager: u32) -> Vec<u32> {
        self.accounts()
            .into_iter()
            .filter(|&number| self.facts(number).any(|f| *f == Fact::Manager(manager)))
            .collect()
    }

    /// Takes away every fact of `number` that `drop` picks.
    fn drop_facts(&mut self, number: u32, drop: impl Fn(&Fact) -> bool) {
        self.lines.retain(
            |line| !matches!(line, Line::Fact { number: n, fact } if *n == number && drop(fact)),
        );
    }

    /// Adds `fact` for `number`, after the account's last line, so that
    /// each account's lines stay together.
    fn add(&mut self, number: u32, fact: Fact) {
        let at = self.lines.iter().rposition(|line| line.number() == Some(number));
        let line = Line::Fact { number, fact };
        match at {
            Some(at) => self.lines.insert(at + 1, line),
            None => self.lines.push(line),
        }
    }

    /// Makes `managers` the managers of `number`: none makes it a Standard
    /// account again, and takes away all its lines, those this does not
    /// read too.
    pub(super) fn set_managers(&mut self, number: u32, managers: &[u32]) {
        if managers.is_empty() {
            self.forget(number);
            return;
        }
        self.drop_facts(number, |fact| matches!(fact, Fact::Manager(_)));
        for &manager in managers {
            self.add(number, Fact::Manager(manager));
        }
    }

    /// Changes the rules of `number` that `change` gives, but its more
    /// time, which [`Managed::set_more_until`] sets; what changed, in
    /// words, for the log and for the person.
    pub(super) fn change(&mut self, number: u32, change: &RulesChange) -> Vec<String> {
        let Some(before) = self.rules(number) else { return Vec::new() };
        let mut changed = Vec::new();
        if let Some(installs) = change.installs
            && installs != before.installs
        {
            self.drop_facts(number, |fact| matches!(fact, Fact::Installs(_)));
            self.add(number, Fact::Installs(installs));
            changed.push(format!("installs {} -> {}", before.installs.word(), installs.word()));
        }
        if let Some(ai_actions) = change.ai_actions
            && ai_actions != before.ai_actions
        {
            self.drop_facts(number, |fact| matches!(fact, Fact::AiActions(_)));
            self.add(number, Fact::AiActions(ai_actions));
            let (was, is) = (before.ai_actions.word(), ai_actions.word());
            changed.push(format!("ai-actions {was} -> {is}"));
        }
        if let Some(connecting) = change.connecting
            && connecting != before.connecting
        {
            self.drop_facts(number, |fact| matches!(fact, Fact::Connecting(_)));
            self.add(number, Fact::Connecting(connecting));
            let (was, is) = (before.connecting.word(), connecting.word());
            changed.push(format!("connecting {was} -> {is}"));
        }
        if let Some(sharing) = change.sharing
            && sharing != before.sharing
        {
            self.drop_facts(number, |fact| matches!(fact, Fact::Sharing(_)));
            self.add(number, Fact::Sharing(sharing));
            changed.push(format!("sharing {} -> {}", before.sharing.word(), sharing.word()));
        }
        if let Some(places) = change.places
            && places != before.places
        {
            self.drop_facts(number, |fact| matches!(fact, Fact::Places(_)));
            self.add(number, Fact::Places(places));
            changed.push(format!(
                "places {} -> {}",
                words(&before.places.to_string()),
                words(&places.to_string())
            ));
        }
        if let Some(hours) = &change.hours
            && *hours != before.hours
        {
            self.drop_facts(number, |fact| matches!(fact, Fact::Hours(_)));
            for &window in hours {
                self.add(number, Fact::Hours(window));
            }
            changed.push(format!("hours {} -> {}", hours_words(&before.hours), hours_words(hours)));
        }
        changed
    }

    /// Sets the end of the more time `number` has, or with `None` takes it
    /// away.
    pub(super) fn set_more_until(&mut self, number: u32, until: Option<i64>) {
        self.drop_facts(number, |fact| matches!(fact, Fact::MoreUntil(_)));
        if let Some(until) = until {
            self.add(number, Fact::MoreUntil(until));
        }
    }

    /// Keeps a manager's yes to the bundle `id` of the key `key` for
    /// `number`, and to its `version` when that asks for more than the one
    /// before; the oldest yes goes when it has [`APPROVED_MAX`].
    pub(super) fn approve(&mut self, number: u32, id: &str, key: &str, version: Option<&str>) {
        let approved = Fact::Approved { id: id.into(), key: key.into() };
        if !self.facts(number).any(|fact| *fact == approved) {
            let count = self.facts(number).filter(|f| matches!(f, Fact::Approved { .. })).count();
            let oldest = self.facts(number).find_map(|fact| match fact {
                Fact::Approved { id, .. } => Some(id.clone()),
                _ => None,
            });
            if count >= APPROVED_MAX
                && let Some(oldest) = oldest
            {
                self.drop_facts(number, |fact| match fact {
                    Fact::Approved { id, .. } | Fact::ApprovedVersion { id, .. } => *id == oldest,
                    _ => false,
                });
            }
            self.add(number, approved);
        }
        if let Some(version) = version {
            let fact = Fact::ApprovedVersion { id: id.into(), version: version.into() };
            self.drop_facts(
                number,
                |f| matches!(f, Fact::ApprovedVersion { id: i, .. } if i == id),
            );
            self.add(number, fact);
        }
    }

    /// Takes away every line of `number`, and `number` from the managers
    /// of the others: its account is gone. Whether a line went.
    pub(super) fn forget(&mut self, number: u32) -> bool {
        let before = self.lines.len();
        self.lines.retain(|line| line.number() != Some(number));
        self.lines.retain(
            |line| !matches!(line, Line::Fact { fact: Fact::Manager(m), .. } if *m == number),
        );
        self.lines.len() != before
    }
}

/// The keys this reads: a line of one of them that cannot be read is said.
const KNOWN: [&str; 10] = [
    "manager",
    "installs",
    "ai-actions",
    "connecting",
    "sharing",
    "places",
    "hours",
    "more-until",
    "approved",
    "approved-version",
];

/// A line's number, key and value, when it has them.
fn split(line: &str) -> Option<(u32, &str, &str)> {
    let (number, rest) = line.split_once(' ')?;
    let (key, value) = rest.split_once(' ')?;
    Some((number.parse().ok()?, key, value))
}

/// Places in words: "none" for none.
fn words(places: &str) -> String {
    if places.is_empty() { "none".into() } else { places.into() }
}

/// Hours in words: "any time" for none.
pub(super) fn hours_words(hours: &[Window]) -> String {
    if hours.is_empty() { "any time".into() } else { windows_text(hours).replace(';', ", ") }
}

impl Rules {
    /// Until when its person may be signed in, at `now`, in `zone`: the
    /// end of the run of windows and more time `now` is in, or the start
    /// of the next.
    pub(super) fn allowed(&self, now: i64, zone: &TimeZone) -> Allowed {
        if self.hours.is_empty() {
            return Allowed::Always;
        }
        let mut spans = self.spans(now, zone);
        if let Some(until) = self.more_until.filter(|&until| until > now) {
            spans.push((now, until));
        }
        spans.sort_unstable();
        // Runs of spans that touch or overlap are one.
        let mut runs: Vec<(i64, i64)> = Vec::new();
        for (start, end) in spans {
            match runs.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => runs.push((start, end)),
            }
        }
        if let Some(&(_, end)) = runs.iter().find(|(start, end)| *start <= now && now < *end) {
            return Allowed::Until(end);
        }
        Allowed::NotUntil(runs.iter().map(|(start, _)| *start).find(|&start| start > now))
    }

    /// The moments of its windows from the day before `now` to eight days
    /// after: enough to hold the run `now` is in and the next start, as a
    /// run of windows longer than a week is the whole week.
    fn spans(&self, now: i64, zone: &TimeZone) -> Vec<(i64, i64)> {
        let Ok(stamp) = Timestamp::from_second(now) else { return Vec::new() };
        let today = zone.to_datetime(stamp).date();
        let mut spans = Vec::new();
        let Ok(mut day) = today.yesterday() else { return spans };
        for _ in 0..10 {
            let weekday = usize::try_from(day.weekday().to_monday_zero_offset()).unwrap_or(0);
            for window in self.hours.iter().filter(|window| window.days[weekday]) {
                if let (Some(start), Some(end)) =
                    (at(day, window.from, zone), at(day, window.to, zone))
                    && start < end
                {
                    spans.push((start, end));
                }
            }
            let Ok(next) = day.tomorrow() else { break };
            day = next;
        }
        spans
    }
}

/// The moment of `minute` after the start of local `day` in `zone`, where
/// 1440 is the next day's start.
fn at(day: Date, minute: u16, zone: &TimeZone) -> Option<i64> {
    let (day, minute) = if minute >= 1440 { (day.tomorrow().ok()?, 0) } else { (day, minute) };
    let hour = i8::try_from(minute / 60).ok()?;
    let minute = i8::try_from(minute % 60).ok()?;
    moment(day.at(hour, minute, 0, 0), zone)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# Managed accounts (ADR 1110): NUMBER KEY VALUE, written by authd.
1002 manager 1000
1002 installs never
1002 hours mon-fri 07:00-20:00
1002 web strict
1002 places nowhere
1003 manager 1000
1003 manager 1001
";

    fn denver() -> TimeZone {
        TimeZone::posix("MST7MDT,M3.2.0,M11.1.0").unwrap()
    }

    /// The moment of a local time in Denver.
    fn local(text: &str) -> i64 {
        let time: jiff::civil::DateTime = text.parse().unwrap();
        moment(time, &denver()).unwrap()
    }

    #[test]
    fn the_file_reads_back_with_what_it_does_not_read() {
        let managed = Managed::parse(FILE);
        assert_eq!(managed.text(), FILE);
        let rules = managed.rules(1002).unwrap();
        assert_eq!(rules.managers, [1000]);
        assert_eq!(rules.installs, Installs::Never);
        // A line that cannot be read leaves the default.
        assert_eq!(rules.places, Places::DEFAULT);
        assert_eq!(rules.hours.len(), 1);
        assert_eq!(managed.rules(1004), None);
        assert_eq!(managed.accounts(), [1002, 1003]);
        assert_eq!(managed.managed_by(1001), [1003]);
    }

    #[test]
    fn a_change_keeps_each_account_s_lines_together() {
        let mut managed = Managed::parse(FILE);
        let change = RulesChange {
            installs: Some(Installs::Ask),
            places: Some(Places::parse("screen ssh").unwrap()),
            hours: Some(Vec::new()),
            more: None,
            ai_actions: None,
            connecting: None,
            sharing: None,
        };
        let said = managed.change(1002, &change);
        assert_eq!(
            said,
            [
                "installs never -> ask",
                "places screen -> screen ssh",
                "hours mon-fri 07:00-20:00 -> any time"
            ]
        );
        assert_eq!(
            managed.text(),
            "# Managed accounts (ADR 1110): NUMBER KEY VALUE, written by authd.
1002 manager 1000
1002 web strict
1002 places nowhere
1002 installs ask
1002 places screen ssh
1003 manager 1000
1003 manager 1001
"
        );
        assert!(managed.change(1002, &change).is_empty());
        assert!(managed.change(1004, &change).is_empty());
    }

    #[test]
    fn no_managers_make_an_account_standard_and_forget_its_lines() {
        let mut managed = Managed::parse(FILE);
        managed.set_managers(1002, &[]);
        assert_eq!(managed.rules(1002), None);
        assert!(!managed.text().contains("1002 "));
        managed.set_managers(1004, &[1000, 1001]);
        assert_eq!(managed.rules(1004).unwrap().managers, [1000, 1001]);
    }

    #[test]
    fn a_removed_account_leaves_no_line_and_manages_nothing() {
        let mut managed = Managed::parse(FILE);
        assert!(managed.forget(1000));
        assert_eq!(managed.accounts(), [1003]);
        assert_eq!(managed.rules(1003).unwrap().managers, [1001]);
        // An account that was never managed changes nothing.
        assert!(!managed.forget(1999));
    }

    #[test]
    fn a_new_file_starts_with_what_it_is() {
        let mut managed = Managed::default();
        assert_eq!(managed.text(), "");
        managed.set_managers(1002, &[1000]);
        assert_eq!(managed.text(), format!("{HEADER}\n1002 manager 1000\n"));
    }

    #[test]
    fn the_ai_actions_rule_is_read_and_written_and_is_to_ask_without_a_line() {
        let mut managed = Managed::parse("1002 manager 1000\n");
        assert_eq!(managed.rules(1002).unwrap().ai_actions, AiActions::Ask);
        let never = RulesChange { ai_actions: Some(AiActions::Never), ..RulesChange::default() };
        assert_eq!(managed.change(1002, &never), ["ai-actions ask -> never"]);
        assert_eq!(managed.rules(1002).unwrap().ai_actions, AiActions::Never);
        assert!(managed.text().contains("1002 ai-actions never\n"), "{}", managed.text());
        assert!(managed.change(1002, &never).is_empty());
        // A change of managers leaves the rule as it is.
        managed.set_managers(1002, &[1001]);
        assert_eq!(managed.rules(1002).unwrap().ai_actions, AiActions::Never);
    }

    #[test]
    fn a_value_of_ai_actions_it_does_not_know_is_kept_as_it_is() {
        let file = "# Kept.\n1002 manager 1000\n1002 ai-actions later-word\n";
        let mut managed = Managed::parse(file);
        assert_eq!(managed.rules(1002).unwrap().ai_actions, AiActions::Ask);
        assert_eq!(managed.text(), file);
        let allowed = Some(AiActions::Allowed);
        managed.change(1002, &RulesChange { ai_actions: allowed, ..RulesChange::default() });
        assert!(managed.text().contains("1002 ai-actions later-word\n"));
        assert_eq!(managed.rules(1002).unwrap().ai_actions, AiActions::Allowed);
    }

    #[test]
    fn connecting_and_sharing_are_allowed_without_a_line() {
        let mut managed = Managed::parse("1002 manager 1000\n");
        let rules = managed.rules(1002).unwrap();
        assert_eq!((rules.connecting, rules.sharing), (Allows::Allowed, Allows::Allowed));
        let change = RulesChange {
            connecting: Some(Allows::Never),
            sharing: Some(Allows::Never),
            ..RulesChange::default()
        };
        let said = managed.change(1002, &change);
        assert_eq!(said, ["connecting allowed -> never", "sharing allowed -> never"]);
        assert!(managed.text().ends_with("1002 connecting never\n1002 sharing never\n"));
        let rules = Managed::parse(&managed.text()).rules(1002).unwrap();
        assert_eq!((rules.connecting, rules.sharing), (Allows::Never, Allows::Never));
        assert!(managed.change(1002, &change).is_empty());
    }

    #[test]
    fn the_oldest_yes_goes_first() {
        let mut managed = Managed::default();
        managed.set_managers(1002, &[1000]);
        for n in 0..APPROVED_MAX {
            managed.approve(1002, &format!("org.example.app{n}"), "KEY", None);
        }
        managed.approve(1002, "org.example.app0", "KEY", Some("2.0"));
        managed.approve(1002, "org.example.new", "KEY", None);
        let rules = managed.rules(1002).unwrap();
        assert_eq!(rules.approved.len(), APPROVED_MAX);
        assert!(!rules.approved.iter().any(|(id, _)| id == "org.example.app0"));
        assert!(rules.approved_versions.is_empty());
        managed.approve(1002, "org.example.new", "KEY", Some("1.1"));
        managed.approve(1002, "org.example.new", "KEY", Some("1.2"));
        let rules = managed.rules(1002).unwrap();
        assert_eq!(rules.approved_versions, [("org.example.new".to_string(), "1.2".to_string())]);
    }

    fn weekdays() -> Rules {
        let mut managed = Managed::parse(FILE);
        managed.change(
            1002,
            &RulesChange {
                hours: Some(vec![
                    Window::parse("mon-fri 07:00-20:00").unwrap(),
                    Window::parse("fri 20:00-24:00").unwrap(),
                    Window::parse("sat 00:00-01:00").unwrap(),
                ]),
                ..RulesChange::default()
            },
        );
        managed.rules(1002).unwrap()
    }

    #[test]
    fn no_hours_is_any_time() {
        let rules = Managed::parse("1002 manager 1000\n").rules(1002).unwrap();
        assert_eq!(rules.allowed(local("2026-12-09T03:00"), &denver()), Allowed::Always);
    }

    #[test]
    fn hours_end_where_the_windows_end() {
        let rules = weekdays();
        // Wednesday 2026-12-09.
        let wednesday = local("2026-12-09T12:00");
        assert_eq!(rules.allowed(wednesday, &denver()), Allowed::Until(local("2026-12-09T20:00")));
        assert_eq!(
            rules.allowed(local("2026-12-09T20:00"), &denver()),
            Allowed::NotUntil(Some(local("2026-12-10T07:00")))
        );
        // Friday's windows run on into Saturday's first hour.
        assert_eq!(
            rules.allowed(local("2026-12-11T19:00"), &denver()),
            Allowed::Until(local("2026-12-12T01:00"))
        );
        // Saturday after one: next Monday.
        assert_eq!(
            rules.allowed(local("2026-12-12T09:00"), &denver()),
            Allowed::NotUntil(Some(local("2026-12-14T07:00")))
        );
    }

    #[test]
    fn more_time_runs_past_the_hours_and_joins_the_next_window() {
        let mut rules = weekdays();
        rules.more_until = Some(local("2026-12-09T21:30"));
        assert_eq!(
            rules.allowed(local("2026-12-09T19:00"), &denver()),
            Allowed::Until(local("2026-12-09T21:30"))
        );
        rules.more_until = Some(local("2026-12-10T07:00"));
        assert_eq!(
            rules.allowed(local("2026-12-09T23:00"), &denver()),
            Allowed::Until(local("2026-12-10T20:00"))
        );
        // More time that has run out is none.
        rules.more_until = Some(local("2026-12-09T21:00"));
        assert_eq!(
            rules.allowed(local("2026-12-09T22:00"), &denver()),
            Allowed::NotUntil(Some(local("2026-12-10T07:00")))
        );
    }

    #[test]
    fn hours_are_local_times_across_the_clock_changes() {
        let mut managed = Managed::parse("1002 manager 1000\n");
        let change = RulesChange {
            hours: Some(vec![Window::parse("daily 01:00-03:00").unwrap()]),
            ..RulesChange::default()
        };
        managed.change(1002, &change);
        let rules = managed.rules(1002).unwrap();
        // 2026-03-08: the clocks skip from 02:00 to 03:00, so the window
        // holds one hour.
        let start = local("2026-03-08T01:00");
        assert_eq!(rules.allowed(start, &denver()), Allowed::Until(start + 3600));
        // 2026-11-01: the clocks go back from 02:00 to 01:00, so it holds
        // three.
        let start = local("2026-11-01T01:00");
        assert_eq!(rules.allowed(start, &denver()), Allowed::Until(start + 3 * 3600));
    }
}
