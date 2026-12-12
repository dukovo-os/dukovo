// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of the link between sessiond(8) and the window server of a
//! screen session (windowd(1), ADR 1120): one line a message, ended by
//! a newline, of at most [`LINE_MAX`] bytes with it.
//!
//! authd makes the link, a connected Unix stream socket, and hands one
//! end to the session's keeper, which hands it on to each window server
//! it starts; sessiond keeps the other. When sessiond starts again, a
//! window server connects to sessiond's `screens` socket in its place
//! (sessiond(8)).
//!
//! sessiond lends the window server the front and says [`Said::Front`],
//! and asks for it back with [`Said::GiveBack`], which the window server
//! answers by returning it at once. The window server says
//! [`Says::Up`] once it serves, what the person set of locking and how
//! their desktop looks, and what the person asks of sessiond. Each end
//! passes over a line it does not know, so that either may later say
//! more than the other hears; sessiond also drops, with a line in its
//! log, a line that is out of turn for the session's state.
//!
//! [`Lines`] cuts what is read into lines, the same at both ends.

use std::fmt;

/// The longest line, with its newline.
pub const LINE_MAX: usize = 512;

/// The most bytes of the words of an inhibit, so that the line fits.
pub const WORDS_MAX: usize = 200;

/// Why sessiond asks for the front back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The screen is to lock.
    Lock,
    /// Another person's session is to show.
    Switch,
    /// sessiond has a prompt to show.
    Prompt,
    /// A text console is to show.
    Console,
    /// The power menu is to show.
    Power,
}

impl Why {
    /// Every reason, in no order that matters.
    pub const ALL: [Why; 5] = [Why::Lock, Why::Switch, Why::Prompt, Why::Console, Why::Power];

    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            Why::Lock => "lock",
            Why::Switch => "switch",
            Why::Prompt => "prompt",
            Why::Console => "console",
            Why::Power => "power",
        }
    }

    fn of(word: &str) -> Option<Why> {
        Why::ALL.into_iter().find(|why| why.word() == word)
    }
}

/// A line sessiond says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// The window server is lent the front.
    Front,
    /// The front is to be returned.
    GiveBack(Why),
    /// The session is locked: its toplevels are suspended and no banner
    /// shows.
    Locked,
    /// The session is unlocked.
    Unlocked,
    /// The text console was shown and left.
    ConsoleDone,
    /// The session is to sign out; a forced one may not be held
    /// (section 4.10 of the design).
    SignOut {
        /// Whether nothing may hold it.
        forced: bool,
    },
    /// An aid of the accessibility menu was on at the sign-in, by its
    /// word (`screen-reader`, `magnifier`, `high-contrast`,
    /// `larger-text`, `sticky-keys`).
    Access {
        /// The aid's word.
        aid: String,
        /// Whether it is on.
        on: bool,
    },
}

impl Said {
    /// What `line`, which has no newline, says; nothing for a line not
    /// known.
    pub fn parse(line: &str) -> Option<Said> {
        let mut words = line.split(' ');
        let said = match (words.next()?, words.next(), words.next()) {
            ("front", None, _) => Said::Front,
            ("locked", None, _) => Said::Locked,
            ("unlocked", None, _) => Said::Unlocked,
            ("console-done", None, _) => Said::ConsoleDone,
            ("give-back", Some(why), None) => Said::GiveBack(Why::of(why)?),
            ("sign-out", None, _) => Said::SignOut { forced: false },
            ("sign-out", Some("forced"), None) => Said::SignOut { forced: true },
            ("access", Some(aid), Some(on)) if is_word(aid) && words.next().is_none() => {
                Said::Access { aid: aid.to_owned(), on: yes_or_no(on, "on", "off")? }
            }
            _ => return None,
        };
        Some(said)
    }

    /// The line, with its newline.
    pub fn line(&self) -> String {
        format!("{self}\n")
    }
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Said::Front => f.write_str("front"),
            Said::GiveBack(why) => write!(f, "give-back {}", why.word()),
            Said::Locked => f.write_str("locked"),
            Said::Unlocked => f.write_str("unlocked"),
            Said::ConsoleDone => f.write_str("console-done"),
            Said::SignOut { forced: false } => f.write_str("sign-out"),
            Said::SignOut { forced: true } => f.write_str("sign-out forced"),
            Said::Access { aid, on } => {
                write!(f, "access {aid} {}", if *on { "on" } else { "off" })
            }
        }
    }
}

/// How a person's desktop looks, as their lock screen is to look
/// (section 4.14 of the design): `look SCHEME COLOR INTENSITY SIZE`,
/// with `-` for a color or an intensity the person has not set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The theme's scheme: `dark`, `light` or `high-contrast`.
    pub scheme: String,
    /// The window color as written in windowd.json(5): one of the
    /// theme's names or `#RRGGBB`.
    pub color: Option<String>,
    /// How much of the window color the frames take, from 15 to 85.
    pub intensity: Option<u8>,
    /// The text size: `normal`, `larger` or `largest`.
    pub size: String,
}

/// A line the window server says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Says {
    /// The server serves.
    Up,
    /// How the person's desktop looks.
    Look(Look),
    /// What the person set of locking.
    Settings {
        /// Seconds without input before the session locks; 0 for never.
        lock_after: u32,
        /// Whether closing the lid locks it.
        lock_on_lid: bool,
    },
    /// The person asked for the screen to lock.
    Lock,
    /// The person asked to switch to another person.
    Switch,
    /// The person asked for the text console of this number.
    Console(u32),
    /// A window of the session asks the screens to stay on.
    Inhibit {
        /// The window server's number for it.
        id: u32,
        /// Why, for the log.
        words: String,
    },
    /// The inhibit of this number is gone.
    Uninhibit(u32),
    /// The session may end: nothing holds the sign-out.
    SignOutReady,
    /// The person canceled the sign-out on the sheet.
    SignOutCanceled,
}

impl Says {
    /// What `line`, which has no newline, says; nothing for a line not
    /// known.
    pub fn parse(line: &str) -> Option<Says> {
        let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
        let said = match (head, rest) {
            ("up", "") => Says::Up,
            ("lock", "") => Says::Lock,
            ("switch", "") => Says::Switch,
            ("console", number) => Says::Console(number_of(number)?),
            ("look", rest) => Says::Look(look_of(rest)?),
            ("settings", rest) => {
                let (after, lid) = rest.split_once(' ')?;
                let lock_after = number_of(after.strip_prefix("lock_after=")?)?;
                let lid = lid.strip_prefix("lock_on_lid=")?;
                Says::Settings { lock_after, lock_on_lid: yes_or_no(lid, "yes", "no")? }
            }
            ("inhibit", rest) => {
                let (id, words) = rest.split_once(' ').unwrap_or((rest, ""));
                if words.len() > WORDS_MAX || words.chars().any(char::is_control) {
                    return None;
                }
                Says::Inhibit { id: number_of(id)?, words: words.to_owned() }
            }
            ("uninhibit", id) => Says::Uninhibit(number_of(id)?),
            ("sign-out", "ready") => Says::SignOutReady,
            ("sign-out", "canceled") => Says::SignOutCanceled,
            _ => return None,
        };
        Some(said)
    }

    /// The line, with its newline. The words of an inhibit are cut to
    /// [`WORDS_MAX`] bytes and their control characters made spaces, so
    /// that the line parses.
    pub fn line(&self) -> String {
        format!("{self}\n")
    }
}

impl fmt::Display for Says {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".to_owned());
        match self {
            Says::Up => f.write_str("up"),
            Says::Look(look) => {
                let intensity = look.intensity.map(|i| i.to_string());
                let (color, intensity) = (set(&look.color), set(&intensity));
                write!(f, "look {} {color} {intensity} {}", look.scheme, look.size)
            }
            Says::Settings { lock_after, lock_on_lid } => {
                let lid = if *lock_on_lid { "yes" } else { "no" };
                write!(f, "settings lock_after={lock_after} lock_on_lid={lid}")
            }
            Says::Lock => f.write_str("lock"),
            Says::Switch => f.write_str("switch"),
            Says::Console(console) => write!(f, "console {console}"),
            Says::Inhibit { id, words } => {
                let mut end = words.len().min(WORDS_MAX);
                while !words.is_char_boundary(end) {
                    end -= 1;
                }
                let words: String =
                    words[..end].chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                write!(f, "inhibit {id} {words}")
            }
            Says::Uninhibit(id) => write!(f, "uninhibit {id}"),
            Says::SignOutReady => f.write_str("sign-out ready"),
            Says::SignOutCanceled => f.write_str("sign-out canceled"),
        }
    }
}

/// A word of a line: lowercase letters, digits and `-`, as the
/// schemes', sizes' and aids' are.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 32
        && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A number of decimal digits alone.
fn number_of(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn yes_or_no(word: &str, yes: &str, no: &str) -> Option<bool> {
    (word == yes).then_some(true).or((word == no).then_some(false))
}

/// The look of `SCHEME COLOR INTENSITY SIZE`.
fn look_of(rest: &str) -> Option<Look> {
    let mut words = rest.split(' ');
    let (scheme, color, intensity, size) =
        (words.next()?, words.next()?, words.next()?, words.next()?);
    if words.next().is_some() || !is_word(scheme) || !is_word(size) {
        return None;
    }
    let color = match color {
        "-" => None,
        named if is_word(named) => Some(named.to_owned()),
        written => {
            let digits = written.strip_prefix('#')?;
            if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            Some(written.to_owned())
        }
    };
    let intensity = match intensity {
        "-" => None,
        number => Some(u8::try_from(number_of(number)?).ok()?),
    };
    Some(Look { scheme: scheme.to_owned(), color, intensity, size: size.to_owned() })
}

/// Bytes read from the link, cut into lines.
#[derive(Debug, Default)]
pub struct Lines {
    /// The start of a line whose end has not come.
    part: Vec<u8>,
    /// Whether the line that is coming is too long, and is dropped to
    /// its end.
    dropping: bool,
}

impl Lines {
    /// Takes `bytes` and returns the whole lines in them, without their
    /// newlines. A line longer than [`LINE_MAX`] with its newline, or
    /// that is not text, is not among them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut whole = Vec::new();
        for piece in bytes.split_inclusive(|&byte| byte == b'\n') {
            let ends = piece.last() == Some(&b'\n');
            if !self.dropping {
                self.part.extend_from_slice(piece);
                if self.part.len() > LINE_MAX {
                    self.dropping = true;
                }
            }
            if !ends {
                if self.dropping {
                    self.part.clear();
                }
                continue;
            }
            let line = std::mem::take(&mut self.part);
            if !std::mem::take(&mut self.dropping)
                && let Ok(text) = str::from_utf8(&line[..line.len() - 1])
            {
                whole.push(text.to_owned());
            }
        }
        whole
    }

    /// Forgets the line that came in part.
    pub fn clear(&mut self) {
        self.part.clear();
        self.dropping = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look {
            scheme: "light".into(),
            color: Some("duke".into()),
            intensity: Some(60),
            size: "larger".into(),
        }
    }

    #[test]
    fn what_sessiond_says_reads_back_as_it_was_said() {
        let mut said = vec![
            Said::Front,
            Said::Locked,
            Said::Unlocked,
            Said::ConsoleDone,
            Said::SignOut { forced: false },
            Said::SignOut { forced: true },
            Said::Access { aid: "screen-reader".into(), on: true },
            Said::Access { aid: "sticky-keys".into(), on: false },
        ];
        said.extend(Why::ALL.map(Said::GiveBack));
        for one in said {
            let line = one.line();
            assert!(line.len() <= LINE_MAX);
            assert_eq!(Said::parse(line.trim_end_matches('\n')), Some(one), "{line:?}");
        }
        assert_eq!(Said::GiveBack(Why::Console).line(), "give-back console\n");
        assert_eq!(Said::SignOut { forced: true }.line(), "sign-out forced\n");
    }

    #[test]
    fn lines_sessiond_does_not_say_are_passed_over() {
        for unknown in [
            "",
            "lid closed",
            "brightness 40",
            "give-back",
            "give-back soon",
            "give-back lock now",
            "front now",
            "Front",
            " front",
            "sign-out now",
            "access magnifier",
            "access magnifier yes",
            "access Magnifier on",
            "access magnifier on now",
        ] {
            assert_eq!(Said::parse(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn what_the_window_server_says_reads_back_as_it_was_said() {
        let says = [
            Says::Up,
            Says::Look(look()),
            Says::Look(Look { color: None, intensity: None, ..look() }),
            Says::Look(Look { color: Some("#1a2B3c".into()), ..look() }),
            Says::Settings { lock_after: 300, lock_on_lid: true },
            Says::Settings { lock_after: 0, lock_on_lid: false },
            Says::Lock,
            Says::Switch,
            Says::Console(3),
            Says::Inhibit { id: 7, words: "Playing a video".into() },
            Says::Inhibit { id: 8, words: String::new() },
            Says::Uninhibit(7),
            Says::SignOutReady,
            Says::SignOutCanceled,
        ];
        for one in says {
            let line = one.line();
            assert!(line.len() <= LINE_MAX);
            assert_eq!(Says::parse(line.trim_end_matches('\n')), Some(one), "{line:?}");
        }
        assert_eq!(
            Says::Settings { lock_after: 60, lock_on_lid: false }.line(),
            "settings lock_after=60 lock_on_lid=no\n"
        );
        assert_eq!(Says::Look(look()).line(), "look light duke 60 larger\n");
    }

    #[test]
    fn the_words_of_an_inhibit_are_made_to_fit_one_line() {
        let long = Says::Inhibit { id: 1, words: format!("{}\n{}", "é".repeat(150), "x") };
        let line = long.line();
        assert!(line.len() <= LINE_MAX);
        assert_eq!(line.matches('\n').count(), 1);
        let Some(Says::Inhibit { words, .. }) = Says::parse(line.trim_end_matches('\n')) else {
            panic!("{line:?}");
        };
        assert_eq!(words.len(), WORDS_MAX);
    }

    #[test]
    fn lines_the_window_server_does_not_say_are_passed_over() {
        for unknown in [
            "",
            "up now",
            "console",
            "console -1",
            "console 99999999999",
            "settings lock_after=x lock_on_lid=yes",
            "settings lock_after=5 lock_on_lid=maybe",
            "settings lock_on_lid=yes lock_after=5",
            "look dark",
            "look dark - - normal extra",
            "look Dark - - normal",
            "look dark #12345 - normal",
            "look dark - 300 normal",
            "inhibit x why",
            "uninhibit",
            "sign-out",
            "sign-out maybe",
            "verify 1 app words 5",
        ] {
            assert_eq!(Says::parse(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn lines_are_cut_where_they_end_however_the_bytes_come() {
        let mut lines = Lines::default();
        assert_eq!(lines.push(b"fro"), Vec::<String>::new());
        assert_eq!(lines.push(b"nt\nlocked\nunl"), ["front", "locked"]);
        assert_eq!(lines.push(b"ocked\n\n"), ["unlocked", ""]);
        // A line that is not text is dropped, and the next is heard.
        assert_eq!(lines.push(b"\xff\xfe\nfront\n"), ["front"]);
        lines.push(b"half a li");
        lines.clear();
        assert_eq!(lines.push(b"ne\n"), ["ne"]);
    }

    #[test]
    fn a_line_that_is_too_long_is_dropped_whole_and_the_next_is_heard() {
        let mut lines = Lines::default();
        let long = "x".repeat(LINE_MAX);
        // LINE_MAX bytes with the newline are the most.
        let longest = format!("{}\n", "y".repeat(LINE_MAX - 1));
        assert_eq!(lines.push(longest.as_bytes()).len(), 1);
        assert_eq!(lines.push(format!("{long}\nfront\n").as_bytes()), ["front"]);
        // One that comes in pieces, with no end for a long while.
        assert_eq!(lines.push(&[b'z'; 2 * LINE_MAX]), Vec::<String>::new());
        assert_eq!(lines.push(&[b'z'; 2 * LINE_MAX]), Vec::<String>::new());
        assert!(lines.part.is_empty());
        assert_eq!(lines.push(b"zz\nlocked\n"), ["locked"]);
    }
}
