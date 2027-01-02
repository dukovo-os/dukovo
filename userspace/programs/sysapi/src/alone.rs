// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program that says what is wrong with a text before that is the file
//! which the program reads (ADR 1351): `service check --input` and
//! `sshd -t -f -`.
//!
//! The text may be anyone's, so nothing reads it but a process that has
//! nothing else ([`walls`]): it comes on the standard input, and before its
//! first word is looked at the process has let go of all but its standard
//! output. It opens no file then, the one that the text is for neither.
//!
//! A process that let go of itself has no exit status left to give. So it
//! says each mistake on a line, and [`DONE`] on the last one: without that
//! line the text was not read to its end, whatever ended the process.

use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::time::Duration;

use crate::process::{end_after, set_limit};
use crate::walls;

/// The last line, once all of the text was read.
pub const DONE: &str = "checked";

/// The most bytes that a check says, [`DONE`] among them. Of a text that is
/// wrong all over, the first mistakes are told and not the rest.
pub const SAID_MAX: usize = 64 << 10;

/// The most characters of one mistake. It may quote the text, whose words can
/// have any length.
const MISTAKE_MAX: usize = 500;

/// For how long it has a processor.
const PROCESSOR: Duration = Duration::from_secs(5);

/// Reads the standard input, at most `most` bytes, and says on the standard
/// output what `mistakes` finds in it, each on a line. It must be called by
/// the one thread of the process, and ends that.
///
/// # Errors
///
/// When the text cannot be read, is longer, or the process does not get rid
/// of what it has. Then nothing was looked at.
pub fn check(most: u64, mistakes: impl FnOnce(&[u8]) -> Vec<String>) -> io::Result<()> {
    let mut text = Vec::new();
    io::stdin().lock().take(most + 1).read_to_end(&mut text)?;
    if text.len() as u64 > most {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    // A crash writes down no memory: the text is in it.
    set_limit(libc::RLIMIT_CORE as _, 0, 0)?;
    end_after(PROCESSOR)?;
    let mut to = std::fs::File::from(io::stdout().as_fd().try_clone_to_owned()?);
    walls::keep_only(&[to.as_fd()])?;
    // Whoever asked may hear no more: there is nobody else to tell.
    let _ = to.write_all(said(&mistakes(&text)).as_bytes());
    walls::end()
}

/// The lines that say `mistakes`, as many as there is room for.
fn said(mistakes: &[String]) -> String {
    let mut said = String::new();
    for mistake in mistakes {
        let one_line = |c| if matches!(c, '\n' | '\r') { ' ' } else { c };
        let mut line: String = mistake.chars().take(MISTAKE_MAX).map(one_line).collect();
        if mistake.chars().nth(MISTAKE_MAX).is_some() {
            line.push('…');
        }
        if said.len() + line.len() + DONE.len() + 2 > SAID_MAX {
            break;
        }
        said = said + &line + "\n";
    }
    said + DONE + "\n"
}

#[cfg(test)]
mod tests {
    use super::{DONE, MISTAKE_MAX, SAID_MAX, said};

    #[test]
    fn a_mistake_cannot_pass_for_the_last_line() {
        assert_eq!(said(&["a:1: no\nchecked".into()]), "a:1: no checked\nchecked\n");
        assert_eq!(said(&[]), "checked\n");
    }

    #[test]
    fn a_text_that_is_wrong_all_over_was_checked_all_the_same() {
        let many: Vec<String> = (1..=100_000).map(|line| format!("a:{line}: no")).collect();
        let told = said(&many);
        assert!(told.len() <= SAID_MAX && told.starts_with("a:1: no\na:2: no\n"));
        assert_eq!(told.lines().last(), Some(DONE));
        let long = said(&["é".repeat(SAID_MAX)]);
        assert_eq!(long, format!("{}…\nchecked\n", "é".repeat(MISTAKE_MAX)));
    }
}
