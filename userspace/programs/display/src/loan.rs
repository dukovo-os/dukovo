// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of consoled's loan of the screens (consoled(8), ADR 0713),
//! as both ends write and read them.
//!
//! A program that draws the screens itself connects to [`SOCKET`], and
//! connecting is the request. consoled answers with one line, an
//! [`Answer`]. With [`Answer::Lent`] comes a descriptor (SCM_RIGHTS): a
//! holder of _/devices/display/control_ of the borrower's own, which is
//! in front, and the number of the console the borrower stands in, which
//! is the one that showed. The connection then stays open for as long as
//! the borrower wants that console: it writes an [`Ask`] before it gives
//! the screens back for another console, and consoled lends them to it
//! again when the person chooses its console. A borrower that closes the
//! connection has the screens until it gives them back or ends, and is
//! not lent them again.
//!
//! On the same connection consoled writes the borrower a [`Told`] when
//! what is asked for on its console changes: a password, an answer, or
//! nothing any more (ADR 0846). The borrower shows the person that one
//! waits, and the person presses the secure key to answer it at
//! consoled's own prompt.
//!
//! A borrower whose connection is gone, as when consoled was started
//! again under it, asks to stand in its console again (ADR 0849). It
//! connects to [`STANDS`] and writes a [`Stands`] with a descriptor of
//! its holder that consoled may read: the display layer lends the
//! screens to a description its lender may read. consoled answers with the same line and keeps the
//! connection as the one above, or with [`Answer::Busy`] if another
//! program stands in a console, or [`Answer::Refused`] for a program it
//! would not lend the screens to in that console. Nothing is lent by
//! the answer: the borrower has the screens still, or is lent them when
//! the person next chooses its console.
//!
//! Every line ends with a newline and is no longer than [`LINE_MAX`].
//! Each end puts the other's lines together with [`said`].

/// Where consoled listens for a program that asks for the screens.
pub const SOCKET: &str = "/system/live/consoled/display";

/// Where consoled listens for a borrower that asks to stand in its
/// console again.
pub const STANDS: &str = "/system/live/consoled/stands";

/// The bytes of the longest line, with its newline.
pub const LINE_MAX: usize = 32;

/// The consoles a line may name: 1 to this.
pub const CONSOLES_MAX: u32 = 12;

/// A console's number, if `word` is one.
fn console(word: &str) -> Option<u32> {
    // No sign, no space and no leading zero: one way to write each.
    let plain = !word.starts_with('0') && word.bytes().all(|byte| byte.is_ascii_digit());
    word.parse().ok().filter(|number| plain && (1..=CONSOLES_MAX).contains(number))
}

/// What consoled answers a program that asked for the screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The screens are the asker's, which stands in the console of this
    /// number. Its holder's descriptor comes with the line.
    Lent(u32),
    /// consoled has not the screens to lend: another program has
    /// borrowed them, or no screen shows the consoles.
    Busy,
    /// The loan could not be made; consoled's log says why.
    Failed,
    /// The asker is not root, and was not started at the console that
    /// shows.
    Refused,
}

impl Answer {
    /// The line that says it.
    pub fn line(self) -> String {
        match self {
            Answer::Lent(console) => format!("lent {console}\n"),
            Answer::Busy => "busy\n".to_owned(),
            Answer::Failed => "failed\n".to_owned(),
            Answer::Refused => "refused\n".to_owned(),
        }
    }

    /// The answer `line` is, with or without its newline, if it is one.
    pub fn parse(line: &str) -> Option<Answer> {
        match line.strip_suffix('\n').unwrap_or(line) {
            "busy" => Some(Answer::Busy),
            "failed" => Some(Answer::Failed),
            "refused" => Some(Answer::Refused),
            lent => lent.strip_prefix("lent ").and_then(console).map(Answer::Lent),
        }
    }
}

/// What a borrower asks of consoled on the connection it kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The console of this number is to show when the borrower gives the
    /// screens back, which it does next.
    Console(u32),
}

impl Ask {
    /// The line that says it.
    pub fn line(self) -> String {
        match self {
            Ask::Console(console) => format!("console {console}\n"),
        }
    }

    /// What `line` asks, with or without its newline, if it is a line a
    /// borrower may send.
    pub fn parse(line: &str) -> Option<Ask> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        line.strip_prefix("console ").and_then(console).map(Ask::Console)
    }
}

/// What a borrower whose connection is gone writes on [`STANDS`], with
/// a descriptor of its holder that consoled may read: that it stands in the console of
/// this number. And what consoled answers a borrower that then does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stands(pub u32);

impl Stands {
    /// The line that says it.
    pub fn line(self) -> String {
        format!("stands {}\n", self.0)
    }

    /// What `line` says, with or without its newline, if it is such a
    /// line.
    pub fn parse(line: &str) -> Option<Stands> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        line.strip_prefix("stands ").and_then(console).map(Stands)
    }
}

/// What is asked for at consoled's own prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A password.
    Password,
    /// The answer to a question, such as whether an app may have what
    /// it asks for.
    Question,
}

/// What consoled tells a borrower on the connection it kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// What is asked for on the borrower's console, at consoled's own
    /// prompt there: what the prompt shows first when several wait. Or
    /// that nothing is asked for any more.
    Prompt(Option<Asked>),
}

impl Told {
    /// The line that says it.
    pub fn line(self) -> &'static str {
        match self {
            Told::Prompt(Some(Asked::Password)) => "prompt password\n",
            Told::Prompt(Some(Asked::Question)) => "prompt question\n",
            Told::Prompt(None) => "prompt none\n",
        }
    }

    /// What `line` tells, with or without its newline, if it is a line
    /// consoled may send a borrower.
    pub fn parse(line: &str) -> Option<Told> {
        match line.strip_suffix('\n').unwrap_or(line) {
            "prompt password" => Some(Told::Prompt(Some(Asked::Password))),
            "prompt question" => Some(Told::Prompt(Some(Asked::Question))),
            "prompt none" => Some(Told::Prompt(None)),
            _ => None,
        }
    }
}

/// Takes `bytes`, which the other end wrote on the connection, after
/// what `line` holds of a line that was not whole, and returns what its
/// whole lines say, each as `parse` reads it: `None` if one of them is
/// no line of that end's, or is longer than a line is. That end is then
/// heard no more, as nothing says where its next line would start.
pub fn said<T>(
    line: &mut Vec<u8>,
    bytes: &[u8],
    parse: impl Fn(&str) -> Option<T>,
) -> Option<Vec<T>> {
    let mut said = Vec::new();
    for &byte in bytes {
        line.push(byte);
        if byte == b'\n' {
            said.push(parse(str::from_utf8(line).ok()?)?);
            line.clear();
        } else if line.len() >= LINE_MAX {
            return None;
        }
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_read_as_what_it_was_written_for() {
        let answers = [Answer::Lent(1), Answer::Lent(12), Answer::Busy, Answer::Failed];
        for answer in answers.into_iter().chain([Answer::Refused]) {
            let line = answer.line();
            assert!(line.ends_with('\n') && line.len() <= LINE_MAX, "{line:?}");
            assert_eq!(Answer::parse(&line), Some(answer));
            assert_eq!(Answer::parse(line.trim_end()), Some(answer));
        }
        for console in 1..=CONSOLES_MAX {
            let line = Ask::Console(console).line();
            assert!(line.len() <= LINE_MAX);
            assert_eq!(Ask::parse(&line), Some(Ask::Console(console)));
        }
        for console in 1..=CONSOLES_MAX {
            let line = Stands(console).line();
            assert!(line.ends_with('\n') && line.len() <= LINE_MAX, "{line:?}");
            assert_eq!(Stands::parse(&line), Some(Stands(console)));
            assert_eq!(Stands::parse(line.trim_end()), Some(Stands(console)));
            // It is no line of the loan's own connection.
            assert_eq!(
                (Ask::parse(&line), Told::parse(&line), Answer::parse(&line)),
                (None, None, None)
            );
        }
        let asked = [Some(Asked::Password), Some(Asked::Question), None];
        for told in asked.map(Told::Prompt) {
            let line = told.line();
            assert!(line.ends_with('\n') && line.len() <= LINE_MAX, "{line:?}");
            assert_eq!(Told::parse(line), Some(told));
            assert_eq!(Told::parse(line.trim_end()), Some(told));
        }
    }

    #[test]
    fn a_line_that_is_none_of_them_is_nothing() {
        for line in ["", "lent", "lent ", "lent 0", "lent 13", "lent 01", "lent +1", "lent 1 2"] {
            assert_eq!(Answer::parse(line), None, "{line:?}");
        }
        assert_eq!(Answer::parse("lent 4294967297"), None);
        assert_eq!(Answer::parse("Busy"), None);
        assert_eq!(Answer::parse("busy\n\n"), None);
        for line in ["console", "console 0", "console 13", "console -1", "console 2 ", "lent 2"] {
            assert_eq!(Ask::parse(line), None, "{line:?}");
        }
        for line in ["prompt", "prompt 1", "prompt none ", "prompt  none", "Prompt password"] {
            assert_eq!(Told::parse(line), None, "{line:?}");
        }
        for line in ["stands", "stands 0", "stands 13", "stands 02", "stands 2 3", "lent 2"] {
            assert_eq!(Stands::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn lines_are_put_together_however_the_socket_cuts_them() {
        let mut line = Vec::new();
        assert_eq!(said(&mut line, b"cons", Ask::parse), Some(vec![]));
        assert_eq!(
            said(&mut line, b"ole 3\nconsole 1\ncon", Ask::parse),
            Some(vec![Ask::Console(3), Ask::Console(1)])
        );
        assert_eq!(said(&mut line, b"sole 12\n", Ask::parse), Some(vec![Ask::Console(12)]));
        assert!(line.is_empty());
        assert_eq!(
            said(&mut line, b"prompt password\nprompt none\n", Told::parse),
            Some(vec![Told::Prompt(Some(Asked::Password)), Told::Prompt(None)])
        );
        // What is no line of that end's, and a line with no end.
        assert_eq!(said(&mut Vec::new(), b"console 0\n", Ask::parse), None);
        assert_eq!(said(&mut Vec::new(), b"lent 2\n", Ask::parse), None);
        assert_eq!(said(&mut Vec::new(), b"console 2\n", Told::parse), None);
        assert_eq!(said(&mut Vec::new(), &[0xff, b'\n'], Ask::parse), None);
        assert_eq!(said(&mut Vec::new(), &[b'c'; LINE_MAX], Ask::parse), None);
        assert_eq!(said(&mut Vec::new(), &[b'c'; LINE_MAX - 1], Ask::parse), Some(vec![]));
    }
}
