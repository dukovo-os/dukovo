// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Accounts' end dates and the mark that has a password changed at the
//! next sign-in (ADR 1115), and the mark of the guest (ADR 1126), which
//! only authd reads and writes.
//!
//! [`LIFECYCLE`] has a line for each fact, `NUMBER KEY VALUE`, as the
//! managed accounts' file has: `expires DAY`, the last day the account is
//! usable; `change-password yes`, the mark; `password-changed SECONDS`,
//! when its password was last set; and `guest yes`, on the guest's
//! account alone. Numbers are never given again (ADR 0220), so a rename
//! keeps the lines; the guest's are, from its block, and its lines go
//! with each number it leaves. A line whose key this
//! does not know is kept as it is when the file is written again, and one
//! of a known key whose value cannot be read is kept and said once in the
//! log; its fact is then none.
//!
//! An account ends at the midnight after its last day, in the machine's
//! time zone, read at each check: a change of the zone or of the clocks
//! moves the end with them. From then on nothing signs in to it, as to a
//! disabled one, and authd ends what runs for it: it looks at the end
//! dates of the people with a resource domain (ADR 0630) when the next
//! one is due, and tells them ten and two minutes before, by a
//! notification, so that they can save their work.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use accounts::User;
use accounts::lifecycle::{self, Day};
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{Authd, replace};
use crate::timerd::next::moment;
use crate::util;

/// The accounts' end dates and marks.
pub(crate) const LIFECYCLE: &str = "/system/state/authd/lifecycle";

/// What the file says first, when authd writes it the first time.
const HEADER: &str = "# Account lifecycle (ADR 1115): NUMBER KEY VALUE, written by authd.";

/// The minutes before an account's end at which its person is told.
const WARNINGS: [i64; 2] = [10, 2];

/// The days before an account's end from which a sign-in says when it
/// ends.
const SAY_END_DAYS: i64 = 7;

/// Whether the lines the file has that cannot be read were said in the
/// log: once while authd runs, as the file is read for each request.
static SAID: AtomicBool = AtomicBool::new(false);

/// A fact of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fact {
    /// The account's last usable day.
    Expires(Day),
    /// Its password is to be changed at its next sign-in.
    ChangePassword,
    /// When its password was last set, in seconds since 1970.
    PasswordChanged(i64),
    /// It is the guest's account (ADR 1126).
    Guest,
}

impl Fact {
    fn read(key: &str, value: &str) -> Option<Fact> {
        Some(match key {
            "expires" => Fact::Expires(Day::parse(value).ok()?),
            "change-password" if value == "yes" => Fact::ChangePassword,
            "password-changed" => Fact::PasswordChanged(value.parse().ok()?),
            "guest" if value == "yes" => Fact::Guest,
            _ => return None,
        })
    }

    fn key(self) -> &'static str {
        match self {
            Fact::Expires(_) => "expires",
            Fact::ChangePassword => "change-password",
            Fact::PasswordChanged(_) => "password-changed",
            Fact::Guest => "guest",
        }
    }

    fn value(self) -> String {
        match self {
            Fact::Expires(day) => day.to_string(),
            Fact::ChangePassword | Fact::Guest => "yes".into(),
            Fact::PasswordChanged(at) => at.to_string(),
        }
    }

    /// Whether it is a fact of the same kind as `other`, which an account
    /// has one of at most.
    fn alike(self, other: Fact) -> bool {
        self.key() == other.key()
    }
}

/// The keys this reads: a line of one of them that cannot be read is said.
const KNOWN: [&str; 4] = ["expires", "change-password", "password-changed", "guest"];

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

/// The accounts' end dates and marks, as the file has them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lifecycle {
    lines: Vec<Line>,
}

impl Lifecycle {
    /// The file in `text`; its lines that cannot be read are said in the
    /// log, the first time.
    pub(crate) fn parse(text: &str) -> Lifecycle {
        let lines: Vec<Line> = text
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
        let unread = lines.iter().filter_map(|line| match line {
            Line::Kept { text, .. }
                if split(text).is_some_and(|(_, key, _)| KNOWN.contains(&key)) =>
            {
                Some(text)
            }
            _ => None,
        });
        for text in unread {
            if !SAID.swap(true, Ordering::Relaxed) {
                eprintln!("authd: {LIFECYCLE}: {text:?} cannot be read, and is taken as no fact");
            }
        }
        Lifecycle { lines }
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
        replace(LIFECYCLE, &self.text(), 0o600)
    }

    fn facts(&self, number: u32) -> impl Iterator<Item = Fact> + '_ {
        self.lines.iter().filter_map(move |line| match line {
            Line::Fact { number: n, fact } if *n == number => Some(*fact),
            _ => None,
        })
    }

    /// The last usable day of the account `number`, if it ends.
    pub(crate) fn expires(&self, number: u32) -> Option<Day> {
        self.facts(number).find_map(|fact| match fact {
            Fact::Expires(day) => Some(day),
            _ => None,
        })
    }

    /// Whether the password of `number` is to be changed at its next
    /// sign-in.
    pub(super) fn must_change(&self, number: u32) -> bool {
        self.facts(number).any(|fact| fact == Fact::ChangePassword)
    }

    /// Whether `number` is marked the guest's account.
    pub(super) fn is_guest(&self, number: u32) -> bool {
        self.facts(number).any(|fact| fact == Fact::Guest)
    }

    /// The numbers marked the guest's: one, when the guest is on.
    pub(super) fn guests(&self) -> impl Iterator<Item = u32> + '_ {
        self.lines.iter().filter_map(|line| match line {
            Line::Fact { number, fact: Fact::Guest } => Some(*number),
            _ => None,
        })
    }

    /// What authd answers of `number`.
    pub(super) fn of(&self, number: u32) -> lifecycle::Lifecycle {
        lifecycle::Lifecycle {
            expires: self.expires(number),
            change_password: self.must_change(number),
            password_changed: self.facts(number).find_map(|fact| match fact {
                Fact::PasswordChanged(at) => Some(at),
                _ => None,
            }),
        }
    }

    /// Makes `fact` the one of its kind that `number` has, or with `None`
    /// for `kind` takes that kind away: whether the file changed. The new
    /// line goes after the account's last, so that each account's lines
    /// stay together.
    fn set(&mut self, number: u32, kind: Fact, fact: Option<Fact>) -> bool {
        let had: Vec<Fact> = self.facts(number).filter(|f| f.alike(kind)).collect();
        if had == Vec::from_iter(fact) {
            return false;
        }
        self.lines.retain(|line| {
            !matches!(line, Line::Fact { number: n, fact } if *n == number && fact.alike(kind))
        });
        if let Some(fact) = fact {
            let at = self.lines.iter().rposition(|line| line.number() == Some(number));
            let line = Line::Fact { number, fact };
            match at {
                Some(at) => self.lines.insert(at + 1, line),
                None => self.lines.push(line),
            }
        }
        true
    }

    /// Sets the last usable day of `number`, or with `None` lets it never
    /// end: whether that changed it.
    pub(super) fn set_expires(&mut self, number: u32, day: Option<Day>) -> bool {
        let kind = Fact::Expires(Day { year: 2000, month: 1, day: 1 });
        self.set(number, kind, day.map(Fact::Expires))
    }

    /// Marks the password of `number` to be changed at its next sign-in,
    /// or not: whether that changed it.
    pub(super) fn set_change_password(&mut self, number: u32, change: bool) -> bool {
        self.set(number, Fact::ChangePassword, change.then_some(Fact::ChangePassword))
    }

    /// Records that the password of `number` was set at `at`, in seconds
    /// since 1970.
    pub(super) fn set_password_changed(&mut self, number: u32, at: i64) -> bool {
        self.set(number, Fact::PasswordChanged(0), Some(Fact::PasswordChanged(at)))
    }

    /// Marks `number` the guest's account, or not: whether that changed
    /// it.
    pub(super) fn set_guest(&mut self, number: u32, guest: bool) -> bool {
        self.set(number, Fact::Guest, guest.then_some(Fact::Guest))
    }

    /// Takes away every line of `number`, those this does not read too:
    /// its account is gone, or new. Whether a line went.
    pub(super) fn forget(&mut self, number: u32) -> bool {
        let before = self.lines.len();
        self.lines.retain(|line| line.number() != Some(number));
        self.lines.len() != before
    }
}

/// A line's number, key and value, when it has them.
fn split(line: &str) -> Option<(u32, &str, &str)> {
    let (number, rest) = line.split_once(' ')?;
    let (key, value) = rest.split_once(' ')?;
    Some((number.parse().ok()?, key, value))
}

/// The machine's time zone, which end dates are in: UTC when it cannot be
/// read, which the log says.
pub(crate) fn zone() -> TimeZone {
    crate::timerd::next::load_zone(None).unwrap_or_else(|why| {
        eprintln!("authd: {why}; end dates are read in UTC");
        TimeZone::UTC
    })
}

/// Now, in seconds since 1970.
pub(crate) fn wall_now() -> i64 {
    i64::try_from(util::now_ns() / 1_000_000_000).unwrap_or(i64::MAX)
}

/// The moment an account whose last day is `day` ends in `zone`: the
/// start of the day after, in seconds since 1970. `None` for the last day
/// of the calendar, which has no day after: such an account does not end.
pub(super) fn end_of(day: Day, zone: &TimeZone) -> Option<i64> {
    moment(date(day)?.tomorrow().ok()?.at(0, 0, 0, 0), zone)
}

/// `day`, as jiff has days.
fn date(day: Day) -> Option<Date> {
    let year = i16::try_from(day.year).ok()?;
    let month = i8::try_from(day.month).ok()?;
    Date::new(year, month, i8::try_from(day.day).ok()?).ok()
}

/// The day an account whose last day is `day` ended, if it ended by `now`
/// in `zone`.
pub(crate) fn ended(day: Option<Day>, now: i64, zone: &TimeZone) -> Option<Day> {
    let day = day?;
    end_of(day, zone).is_some_and(|end| now >= end).then_some(day)
}

/// Why `name` signs in to nothing: its account ended after `day`, and
/// what an administrator does about it (ACC-114).
pub(super) fn ended_words(name: &str, day: Day) -> String {
    format!(
        "the account {name} has ended: its last day was {day}; an administrator gives it a new \
         end date with elevate user set --expires DATE {name}, or none with --expires never \
         (ACC-114)"
    )
}

/// Why `name` signs in only where a new password can be asked for: its
/// password is to be changed first, which a session without a terminal,
/// or a passkey alone, cannot ask for (ACC-115). Short enough for the
/// log's 200 bytes after sshd's words before it.
pub(super) fn change_first_words(name: &str) -> String {
    format!(
        "the password of {name} must be changed first: sign in with it at the machine, with ssh \
         -t or in the web console (ACC-115)"
    )
}

/// The line a person whose account ends within [`SAY_END_DAYS`] is told
/// as they sign in, if it ends so soon: its last day, in `zone`.
pub(super) fn end_line(day: Option<Day>, now: i64, zone: &TimeZone) -> Option<String> {
    let day = day?;
    let end = end_of(day, zone)?;
    let weekday = date(day)?.strftime("%A").to_string();
    (end > now && end - now <= SAY_END_DAYS * 24 * 60 * 60)
        .then(|| format!("This account ends after {weekday} {day}, at midnight."))
}

/// What authd did about the ends of the accounts of the people with a
/// resource domain.
#[derive(Debug, Default)]
pub(super) struct Ends {
    /// The people with a domain when authd last looked.
    seen: Vec<u32>,
    /// When to look again, in seconds since 1970.
    next: Option<i64>,
    /// The end each person was told of, and the fewest minutes they were
    /// told.
    told: HashMap<u32, (i64, i64)>,
    /// Whether an end date changed since authd looked.
    changed: bool,
}

impl Ends {
    /// Has authd look at everyone's end again at its next turn: an end
    /// date changed.
    pub(super) fn look_again(&mut self) {
        self.changed = true;
    }
}

impl Authd {
    /// Ends what runs for the people with a domain whose account's end
    /// came, and tells those whose end is near; when to look again, or
    /// `None` while no one signed in has an end date.
    pub(super) fn keep_ends(&mut self, now: Instant) -> Option<Instant> {
        let wall = wall_now();
        let seen = self.people.numbers();
        let due = self.ends.next.is_some_and(|next| next <= wall);
        if due || self.ends.changed || seen != self.ends.seen {
            self.ends.changed = false;
            self.ends.seen = seen;
            self.ends.next = self.look_at_ends(wall);
        }
        let next = self.ends.next?;
        let wait = u64::try_from(next.saturating_sub(wall)).unwrap_or(0);
        Some(now + Duration::from_secs(wait))
    }

    /// [`Authd::keep_ends`]'s look, at `wall`: the next moment to look.
    fn look_at_ends(&mut self, wall: i64) -> Option<i64> {
        let files = match super::Files::read() {
            Ok(files) => files,
            Err(why) => {
                eprintln!("authd: {why}; no account's end is kept until it can be read");
                return None;
            }
        };
        self.ends.told.retain(|number, _| self.ends.seen.contains(number));
        let zone = zone();
        let mut next: Option<i64> = None;
        for number in self.ends.seen.clone() {
            let Some(user) = files.users.entries().find(|u| u.uid == number).cloned() else {
                continue;
            };
            let Some(day) = files.lifecycle.expires(number) else {
                self.ends.told.remove(&number);
                continue;
            };
            // The last day of the calendar has no end.
            let Some(end) = end_of(day, &zone) else { continue };
            let at = if wall >= end {
                self.end_account(&user, day);
                // Its domain goes as its processes do, and a new one is
                // looked at again; until then, every minute.
                wall + 60
            } else {
                self.warn_of_end(&user, end, wall)
            };
            next = Some(next.map_or(at, |next| next.min(at)));
        }
        next
    }

    /// Tells `user`, whose account ends at `end`, that it does, when the
    /// end is near: the next moment to look at it.
    fn warn_of_end(&mut self, user: &User, end: i64, wall: i64) -> i64 {
        let number = user.uid;
        let told = self.ends.told.get(&number).copied().filter(|&(told_end, _)| told_end == end);
        let left = end - wall;
        let due = WARNINGS.iter().copied().filter(|&minutes| left <= minutes * 60).min();
        if let Some(minutes) = due
            && told.is_none_or(|(_, fewest)| minutes < fewest)
        {
            super::managing::notify(
                vec![number],
                format!("{}'s account ends at {}", user.name, util::local_time(end, "%H:%M")),
                "Save your work: what runs for it ends then. An administrator can give it a new \
                 end date."
                    .into(),
            );
            self.ends.told.insert(number, (end, minutes));
        }
        WARNINGS.iter().map(|&minutes| end - minutes * 60).find(|&at| at > wall).unwrap_or(end)
    }

    /// Ends what runs for `user`, whose account ended after `day`.
    fn end_account(&mut self, user: &User, day: Day) {
        self.ends.told.remove(&user.uid);
        let why = format!("the account ended: its last day was {day}");
        self.end_console_sessions(&user.name, &why);
        match self.end(user) {
            Ok(ended) => audit!(
                "ended what ran for {} ({}): {why}; {ended} of its processes ended",
                user.name,
                user.uid
            ),
            Err(failed) => eprintln!(
                "authd: {}'s account ended, but what runs for it did not: {failed}",
                user.name
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# Account lifecycle (ADR 1115): NUMBER KEY VALUE, written by authd.
1001 expires 2027-06-30
1001 change-password yes
1001 web-only yes
1002 expires 2027-02-30
1002 password-changed 1765432100
";

    fn day(text: &str) -> Day {
        Day::parse(text).unwrap()
    }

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
        let lifecycle = Lifecycle::parse(FILE);
        assert_eq!(lifecycle.text(), FILE);
        assert_eq!(lifecycle.expires(1001), Some(day("2027-06-30")));
        assert!(lifecycle.must_change(1001));
        // A day that is not one is no end.
        assert_eq!(lifecycle.expires(1002), None);
        assert!(!lifecycle.must_change(1002));
        assert_eq!(
            lifecycle.of(1002),
            lifecycle::Lifecycle {
                expires: None,
                change_password: false,
                password_changed: Some(1_765_432_100)
            }
        );
        assert_eq!(lifecycle.of(1003), lifecycle::Lifecycle::default());
        assert_eq!(Lifecycle::parse("").text(), "");
    }

    #[test]
    fn a_change_says_whether_it_changed_the_file_and_keeps_lines_together() {
        let mut lifecycle = Lifecycle::parse(FILE);
        assert!(!lifecycle.set_expires(1001, Some(day("2027-06-30"))));
        assert!(!lifecycle.set_change_password(1001, true));
        assert!(!lifecycle.set_change_password(1003, false));
        assert!(!lifecycle.set_expires(1003, None));
        assert!(lifecycle.set_expires(1001, Some(day("2027-12-31"))));
        assert!(lifecycle.set_change_password(1001, false));
        assert!(lifecycle.set_password_changed(1001, 1_800_000_000));
        assert!(lifecycle.set_expires(1003, Some(day("2028-01-01"))));
        assert_eq!(
            lifecycle.text(),
            "# Account lifecycle (ADR 1115): NUMBER KEY VALUE, written by authd.
1001 web-only yes
1001 expires 2027-12-31
1001 password-changed 1800000000
1002 expires 2027-02-30
1002 password-changed 1765432100
1003 expires 2028-01-01
"
        );
        // The line that could not be read is replaced by a new day.
        assert!(lifecycle.set_expires(1002, Some(day("2027-03-01"))));
        assert_eq!(lifecycle.expires(1002), Some(day("2027-03-01")));
        assert!(lifecycle.forget(1001));
        assert!(!lifecycle.forget(1001));
        assert_eq!(lifecycle.expires(1001), None);
        // A file with no header gets one.
        let mut new = Lifecycle::default();
        assert!(new.set_change_password(1004, true));
        assert_eq!(new.text(), format!("{HEADER}\n1004 change-password yes\n"));
    }

    #[test]
    fn the_guest_is_marked_by_its_number() {
        let mut lifecycle = Lifecycle::parse(FILE);
        assert!(!lifecycle.is_guest(59_000));
        assert!(lifecycle.set_guest(59_000, true));
        assert!(!lifecycle.set_guest(59_000, true));
        assert!(lifecycle.text().ends_with("59000 guest yes\n"), "{}", lifecycle.text());
        assert!(lifecycle.is_guest(59_000) && !lifecycle.is_guest(1001));
        assert_eq!(lifecycle.guests().collect::<Vec<_>>(), [59_000]);
        // Read back as written; a value other than `yes` marks nothing.
        let read = Lifecycle::parse(&lifecycle.text());
        assert!(read.is_guest(59_000));
        assert!(!Lifecycle::parse("59001 guest no\n").is_guest(59_001));
        // Its next number takes the mark from the last.
        assert!(lifecycle.forget(59_000));
        assert!(lifecycle.set_guest(59_001, true));
        assert_eq!(lifecycle.guests().collect::<Vec<_>>(), [59_001]);
        assert!(lifecycle.set_guest(59_001, false));
        assert_eq!(lifecycle.guests().count(), 0);
    }

    #[test]
    fn an_account_ends_at_the_midnight_after_its_last_day() {
        let zone = denver();
        let last = day("2027-06-30");
        let end = end_of(last, &zone).unwrap();
        assert_eq!(end, local("2027-07-01T00:00"));
        assert_eq!(ended(Some(last), end - 1, &zone), None);
        assert_eq!(ended(Some(last), end, &zone), Some(last));
        assert_eq!(ended(None, end, &zone), None);
        // In UTC it is the same day's end there.
        let utc = end_of(last, &TimeZone::UTC).unwrap();
        assert_eq!(utc - end, -6 * 60 * 60);
        // Across the change to daylight time the day is 23 hours long,
        // and its end still midnight.
        let spring = end_of(day("2027-03-14"), &zone).unwrap();
        assert_eq!(spring, local("2027-03-15T00:00"));
        // The calendar's last day has no day after.
        assert_eq!(end_of(day("9999-12-31"), &zone), None);
        assert_eq!(ended(Some(day("9999-12-31")), i64::MAX, &zone), None);
    }

    #[test]
    fn a_sign_in_says_when_the_account_ends_in_its_last_week() {
        let zone = TimeZone::UTC;
        let last = day("2027-06-30");
        let end = end_of(last, &zone).unwrap();
        let week = 7 * 24 * 60 * 60;
        assert_eq!(end_line(Some(last), end - week - 1, &zone), None);
        assert!(end_line(Some(last), end - week, &zone).unwrap().contains("2027-06-30"));
        assert!(end_line(Some(last), end - 1, &zone).is_some());
        assert_eq!(end_line(Some(last), end, &zone), None);
        assert_eq!(end_line(None, end - 1, &zone), None);
    }

    #[test]
    fn the_words_name_the_error_and_what_to_do() {
        let words = ended_words("bob", day("2027-06-30"));
        assert!(words.contains("last day was 2027-06-30"), "{words}");
        assert!(words.contains("elevate user set --expires DATE bob"), "{words}");
        assert!(words.ends_with("(ACC-114)"), "{words}");
        assert!(change_first_words("bob").ends_with("(ACC-115)"));
    }
}
