// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of Nukesh other programs read commands with: its parser, and
//! [`words`], which splits a command as the shell does and runs nothing.
//!
//! The desktop's Run box takes a command as the person would type it in a
//! terminal, quotes and all, and starts its program itself. Whoever would
//! split one goes through [`words`], so that no second reading of the
//! shell's quotes comes to differ from the shell's own.

#![forbid(unsafe_code)]

#[doc(hidden)]
#[allow(missing_docs, reason = "the shell's own, which its program shares")]
pub mod ast;
#[doc(hidden)]
#[allow(missing_docs, reason = "the shell's own, which its program shares")]
pub mod parse;
#[doc(hidden)]
#[allow(missing_docs, reason = "the shell's own, which its program shares")]
pub mod show;
#[doc(hidden)]
#[allow(missing_docs, reason = "the shell's own, which its program shares")]
pub mod text;

use ast::{Command, Sep, SimpleCommand, WordPart};
use parse::{Error, Options, Parser, Unfinished};

/// Why text is not the words of one command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotWords {
    /// A quote that nothing closes.
    Open(char),
    /// It asks for what only a shell does: another command after a `|` or a
    /// `;`, a file for what it prints, a variable, or one put in place of
    /// words.
    Shell,
}

/// The words of `text`, a program and its arguments, split as Nukesh splits
/// them: at blanks, with `'`, `"` and `\\` keeping what they quote. A
/// comment is left out. Nothing is put in the place of a word: a `~` or a `*`
/// stays one.
///
/// # Errors
///
/// When a quote is not closed, or when only a shell could do what the text
/// asks for, as starting two programs or filling in a variable.
pub fn words(text: &str) -> Result<Vec<String>, NotWords> {
    let program = Parser::new(text, "".into(), 1, Options::default()).parse();
    let program = program.map_err(|error| match error {
        Error::Incomplete(Unfinished::Matching { close: close @ ('\'' | '"'), .. }) => {
            NotWords::Open(close)
        }
        _ => NotWords::Shell,
    })?;
    let mut items = program.commands.iter().flat_map(|command| &command.items);
    let Some((list, sep)) = items.next() else { return Ok(Vec::new()) };
    let line = &list.first;
    let alone = items.next().is_none() && *sep == Sep::Seq && list.rest.is_empty();
    let [Command::Simple(command)] = &line.commands[..] else { return Err(NotWords::Shell) };
    let SimpleCommand { assigns, words, redirects, .. } = command;
    if !alone || line.bang || line.time.is_some() || !assigns.is_empty() || !redirects.is_empty() {
        return Err(NotWords::Shell);
    }
    let plain = |word: &ast::Word| {
        let mut text = String::new();
        add(&word.parts, &mut text)?;
        // A byte that is no text, as `$'\\xff'` gives one.
        (!text.contains(|character| self::text::char_byte(character).is_some())).then_some(text)
    };
    words.iter().map(plain).collect::<Option<_>>().ok_or(NotWords::Shell)
}

/// Adds the text of `parts` to `text`; none when one of them is for a shell to
/// fill in.
fn add(parts: &[WordPart], text: &mut String) -> Option<()> {
    for part in parts {
        match part {
            WordPart::Lit(part) | WordPart::Quoted(part) => text.push_str(part),
            WordPart::Escaped(character) => text.push(*character),
            WordPart::Double(parts) => add(parts, text)?,
            WordPart::Param(_)
            | WordPart::Command(_)
            | WordPart::Arith(_)
            | WordPart::ProcSub(..)
            | WordPart::ArrayAssign(_) => return None,
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_split_as_the_shell_splits_it_and_nothing_is_filled_in() {
        for (text, expected) in [
            ("", &[][..]),
            ("   ", &[]),
            ("# nothing", &[]),
            ("network show", &["network", "show"]),
            ("  copy 'my file' \"to here\"/a\\ b '' ", &["copy", "my file", "to here/a b", ""]),
            ("find ~ -name *.rs {a,b}", &["find", "~", "-name", "*.rs", "{a,b}"]),
            (r#"echo "a \"b\" 'c'""#, &["echo", "a \"b\" 'c'"]),
            ("ls # all of it", &["ls"]),
            ("/system/commands/log -f;", &["/system/commands/log", "-f"]),
        ] {
            assert_eq!(words(text).unwrap(), expected, "{text:?}");
        }
    }

    #[test]
    fn a_command_only_a_shell_can_do_is_no_words() {
        for text in [
            "a | b",
            "a; b",
            "a && b",
            "a &",
            "a > file",
            "a < file",
            "A=1 b",
            "A=1",
            "echo $HOME",
            "echo \"$HOME\"",
            "echo `date`",
            "echo $((1+1))",
            "! a",
            "time a",
            "(a)",
            "if a",
            "a\nb",
            r"echo $'\xff'",
        ] {
            assert_eq!(words(text), Err(NotWords::Shell), "{text:?}");
        }
        assert_eq!(words("echo 'a"), Err(NotWords::Open('\'')));
        assert_eq!(words("echo \"a"), Err(NotWords::Open('"')));
    }
}
