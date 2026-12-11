// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An account's end date, and the mark that has its password changed at
//! its next sign-in (ADR 1115), as the `user` command sends them and
//! authd(8) answers them.
//!
//! An account with an end date is usable through that day, in the
//! machine's time zone, and ends at the midnight after it: nothing signs
//! in to it, and what runs for it ends. An account marked to change its
//! password asks for a new one at its next sign-in with a terminal,
//! before anything else runs. authd keeps both in its own file, which
//! only it reads; authd(8) tells how.

use std::fmt;

/// The first year an end date may name.
const FIRST_YEAR: u16 = 2000;
/// The last.
const LAST_YEAR: u16 = 9999;

/// A day of the calendar, as an end date names it: `YYYY-MM-DD`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    /// The year, 2000 to 9999.
    pub year: u16,
    /// The month, 1 to 12.
    pub month: u8,
    /// The day of the month, from 1.
    pub day: u8,
}

impl Day {
    /// The day `text` names, `YYYY-MM-DD`: a real day, of a year from
    /// 2000 to 9999.
    ///
    /// # Errors
    ///
    /// What is wrong with it, in words.
    pub fn parse(text: &str) -> Result<Day, String> {
        let wrong = || format!("{text:?} is no day: write it as 2027-06-30");
        let fields: Vec<&str> = text.split('-').collect();
        let [year, month, day] = fields[..] else { return Err(wrong()) };
        let digits = |field: &str, width: usize| {
            field.len() == width && field.bytes().all(|b| b.is_ascii_digit())
        };
        if !digits(year, 4) || !digits(month, 2) || !digits(day, 2) {
            return Err(wrong());
        }
        let (Ok(year), Ok(month), Ok(day)) = (year.parse(), month.parse(), day.parse()) else {
            return Err(wrong());
        };
        if !(FIRST_YEAR..=LAST_YEAR).contains(&year) {
            return Err(format!("{text} is not a day from {FIRST_YEAR} to {LAST_YEAR}"));
        }
        if !(1..=12).contains(&month) || day == 0 || day > days_in(year, month) {
            return Err(format!("{text} is no day of the calendar"));
        }
        Ok(Day { year, month, day })
    }
}

impl fmt::Display for Day {
    /// As [`Day::parse`] reads it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// How many days `month` of `year` has.
fn days_in(year: u16, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// When an account ends, as a change gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    /// It does not end.
    Never,
    /// It is usable through this day, and ends after it.
    After(Day),
}

impl Expiry {
    /// The expiry `word` names: `never`, or a day.
    ///
    /// # Errors
    ///
    /// What is wrong with it, in words.
    pub fn parse(word: &str) -> Result<Expiry, String> {
        if word == "never" { Ok(Expiry::Never) } else { Day::parse(word).map(Expiry::After) }
    }

    /// Its day, if it has one.
    pub fn day(self) -> Option<Day> {
        match self {
            Expiry::Never => None,
            Expiry::After(day) => Some(day),
        }
    }
}

impl fmt::Display for Expiry {
    /// As [`Expiry::parse`] reads it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expiry::Never => f.write_str("never"),
            Expiry::After(day) => day.fmt(f),
        }
    }
}

/// What a request changes of an account's end date and its mark: each
/// that it names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifecycleChange {
    /// Its end date, or none.
    pub expires: Option<Expiry>,
    /// Whether its password is to be changed at its next sign-in.
    pub change_password: Option<bool>,
}

impl LifecycleChange {
    /// Whether it changes nothing.
    pub fn is_empty(self) -> bool {
        self.expires.is_none() && self.change_password.is_none()
    }

    /// The fields that send it: a key and its value for each change.
    pub(crate) fn fields(self) -> Vec<Vec<u8>> {
        let mut fields = Vec::new();
        if let Some(expires) = self.expires {
            fields.extend([b"expires".to_vec(), expires.to_string().into_bytes()]);
        }
        if let Some(change) = self.change_password {
            let word: &[u8] = if change { b"yes" } else { b"no" };
            fields.extend([b"change-password".to_vec(), word.to_vec()]);
        }
        fields
    }

    /// Takes the pair `key` and `value` into it, if it is one of its own
    /// that it does not have yet: whether it did. A value that is not one
    /// is `Err`.
    pub(crate) fn take(&mut self, key: &[u8], value: &[u8]) -> Result<bool, ()> {
        match key {
            b"expires" if self.expires.is_none() => {
                let word = std::str::from_utf8(value).map_err(|_| ())?;
                self.expires = Some(Expiry::parse(word).map_err(|_| ())?);
                Ok(true)
            }
            b"change-password" if self.change_password.is_none() => {
                self.change_password = Some(match value {
                    b"yes" => true,
                    b"no" => false,
                    _ => return Err(()),
                });
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

/// An account's end date and mark, and when its password was last set,
/// as authd answers [`crate::request::Request::Lifecycle`]: `expires=DAY
/// change-password=yes password-changed=SECONDS`, with `-` for none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lifecycle {
    /// The last day it is usable, if it ends.
    pub expires: Option<Day>,
    /// Whether its password is to be changed at its next sign-in.
    pub change_password: bool,
    /// When its password was last set, in seconds since 1970, if authd
    /// recorded it.
    pub password_changed: Option<i64>,
}

impl Lifecycle {
    /// Its text, as authd answers it.
    pub fn text(&self) -> String {
        let expires = self.expires.map_or_else(|| "-".into(), |day| day.to_string());
        let change = if self.change_password { "yes" } else { "no" };
        let changed = self.password_changed.map_or_else(|| "-".into(), |at| at.to_string());
        format!("expires={expires} change-password={change} password-changed={changed}")
    }

    /// The lifecycle in `text`, as [`Lifecycle::text`] wrote it.
    pub fn parse(text: &str) -> Option<Lifecycle> {
        let mut lifecycle = Lifecycle::default();
        let mut seen = [false; 3];
        for word in text.split(' ') {
            let (key, value) = word.split_once('=')?;
            let at = match key {
                "expires" => 0,
                "change-password" => 1,
                "password-changed" => 2,
                _ => return None,
            };
            if std::mem::replace(&mut seen[at], true) {
                return None;
            }
            match (key, value) {
                (_, "-") if at != 1 => {}
                ("expires", day) => lifecycle.expires = Some(Day::parse(day).ok()?),
                ("change-password", "yes") => lifecycle.change_password = true,
                ("change-password", "no") => {}
                ("password-changed", seconds) => {
                    lifecycle.password_changed = Some(seconds.parse().ok()?);
                }
                _ => return None,
            }
        }
        seen.iter().all(|&seen| seen).then_some(lifecycle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_a_real_day_of_the_calendar() {
        let day = Day::parse("2027-06-30").unwrap();
        assert_eq!(day, Day { year: 2027, month: 6, day: 30 });
        assert_eq!(day.to_string(), "2027-06-30");
        assert!(Day::parse("2028-02-29").is_ok());
        assert!(Day::parse("2000-02-29").is_ok());
        for wrong in ["2027-02-29", "2100-02-29", "2027-04-31", "2027-13-01", "2027-00-10"] {
            assert!(Day::parse(wrong).unwrap_err().contains("no day of the calendar"), "{wrong}");
        }
        for wrong in ["2027-6-30", "27-06-30", "2027/06/30", "2027-06-30 ", "+027-06-30", ""] {
            assert!(Day::parse(wrong).unwrap_err().contains("write it as"), "{wrong:?}");
        }
        assert!(Day::parse("1999-12-31").unwrap_err().contains("from 2000 to 9999"));
        assert!(Day::parse("2027-06-01").unwrap() < day);
    }

    #[test]
    fn never_is_no_day() {
        assert_eq!(Expiry::parse("never"), Ok(Expiry::Never));
        assert_eq!(Expiry::Never.day(), None);
        let after = Expiry::parse("2027-06-30").unwrap();
        assert_eq!(after.to_string(), "2027-06-30");
        assert!(Expiry::parse("Never").is_err());
    }

    #[test]
    fn a_change_takes_each_of_its_keys_once() {
        let mut change = LifecycleChange::default();
        assert!(change.is_empty());
        assert_eq!(change.take(b"expires", b"2027-06-30"), Ok(true));
        assert_eq!(change.take(b"expires", b"never"), Ok(false));
        assert_eq!(change.take(b"change-password", b"maybe"), Err(()));
        assert_eq!(change.take(b"change-password", b"yes"), Ok(true));
        assert_eq!(change.take(b"admin", b"yes"), Ok(false));
        assert_eq!(
            change.fields(),
            [
                b"expires".to_vec(),
                b"2027-06-30".to_vec(),
                b"change-password".to_vec(),
                b"yes".to_vec()
            ]
        );
        assert_eq!(LifecycleChange::default().take(b"expires", b"2027-02-30"), Err(()));
    }

    #[test]
    fn the_answer_reads_back() {
        let lifecycle = Lifecycle {
            expires: Some(Day { year: 2027, month: 6, day: 30 }),
            change_password: true,
            password_changed: Some(1_765_432_100),
        };
        let text = lifecycle.text();
        assert_eq!(text, "expires=2027-06-30 change-password=yes password-changed=1765432100");
        assert_eq!(Lifecycle::parse(&text), Some(lifecycle));
        let none = Lifecycle::default();
        assert_eq!(none.text(), "expires=- change-password=no password-changed=-");
        assert_eq!(Lifecycle::parse(&none.text()), Some(none));
        for wrong in [
            "expires=- change-password=- password-changed=-",
            "expires=- change-password=no",
            "expires=- expires=- change-password=no password-changed=-",
            "expires=- change-password=no password-changed=- more=1",
            "expires=2027-02-30 change-password=no password-changed=-",
        ] {
            assert_eq!(Lifecycle::parse(wrong), None, "{wrong}");
        }
    }
}
