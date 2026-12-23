// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person is asked before a command reaches an app's data (ADR
//! 1099): one for `bundle data`, and the arguments of an app that says they
//! reach its data (`arguments_reach_data`, manifest.json(5)).
//!
//! The run's runner, which authd started, writes down what it is about to
//! run ([`DataAsk`]) and says it to bundled(8) on the run's connection.
//! bundled keeps it, and the folder with it, under a number of its own. The
//! program that asked takes that number, and nothing else, to actionsd(8)
//! with `actions data`: there it is known by its lineage, as every client
//! is. actionsd has the words from bundled, shows them on a card, and tells
//! bundled of the yes. So no program of the person's carries the question,
//! the answer or the folder, and what runs is what the card showed: the
//! runner runs the words it wrote down.

use std::ffi::OsStr;
use std::io::{BufRead, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;

use manifest::unseen::shown_as_is;

use super::minisign::PublicKey;
use super::protocol::Answer;

/// The most bytes of what one run asks: a card's part shows all of it, and
/// the person is to read it. More goes into a script, which the card names.
pub(crate) const ASK_MAX: usize = 16 * 1024;

/// What a run's command does with an app's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// It reads it.
    Read,
    /// It reads and changes it.
    Change,
    /// It reads it as the snapshot of this name has it.
    Snapshot(String),
    /// It is the app itself, run with arguments that reach its data.
    Arguments,
}

impl Reach {
    /// Its word: `read`, `change`, `arguments`, or `snapshot:` and a name.
    pub(crate) fn word(&self) -> String {
        match self {
            Reach::Read => "read".into(),
            Reach::Change => "change".into(),
            Reach::Snapshot(name) => format!("snapshot:{name}"),
            Reach::Arguments => "arguments".into(),
        }
    }

    pub(crate) fn from_word(word: &str) -> Option<Reach> {
        match word {
            "read" => Some(Reach::Read),
            "change" => Some(Reach::Change),
            "arguments" => Some(Reach::Arguments),
            _ => {
                let name = word.strip_prefix("snapshot:").filter(|name| is_snapshot_name(name))?;
                Some(Reach::Snapshot(name.into()))
            }
        }
    }
}

/// Whether `name` can be a snapshot's: one name in a folder, on one line.
pub(crate) fn is_snapshot_name(name: &str) -> bool {
    let one = !name.contains('/') && !name.contains(char::is_control);
    one && (1..=255).contains(&name.len()) && name != "." && name != ".."
}

/// What a run's runner says it is about to run, for the person to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DataAsk {
    pub(crate) reach: Reach,
    /// The folder it runs in.
    pub(crate) folder: String,
    /// The program, as [`words`] writes it.
    pub(crate) program: String,
    /// Its arguments, so too.
    pub(crate) args: String,
}

impl DataAsk {
    /// What `program`, run in `folder` with `args`, asks.
    ///
    /// # Errors
    ///
    /// When it is more than a card asks about.
    pub(crate) fn new<S: AsRef<OsStr>>(
        reach: Reach,
        folder: &OsStr,
        program: &OsStr,
        args: &[S],
    ) -> Result<DataAsk, String> {
        let ask = DataAsk {
            reach,
            folder: words(&[folder]),
            program: words(&[program]),
            args: words(args),
        };
        if ask.line().len() > ASK_MAX {
            return Err(format!(
                "the command is longer than a card can ask you about, {ASK_MAX} bytes: put it in \
                 a script"
            ));
        }
        Ok(ask)
    }

    /// The line that says it, on the run's connection.
    pub(crate) fn line(&self) -> String {
        let DataAsk { reach, folder, program, args } = self;
        format!("asks\t{}\t{folder}\t{program}\t{args}\n", reach.word())
    }

    /// Reads [`DataAsk::line`], without its newline; `None` for another
    /// line, and for one whose words would not show as they are.
    pub(crate) fn read(line: &str) -> Option<DataAsk> {
        let ["asks", reach, folder, program, args] = line.split('\t').collect::<Vec<_>>()[..]
        else {
            return None;
        };
        let shows = |text: &str| text.chars().all(shows);
        if line.len() >= ASK_MAX || folder.is_empty() || program.is_empty() {
            return None;
        }
        let ask = DataAsk {
            reach: Reach::from_word(reach)?,
            folder: folder.into(),
            program: program.into(),
            args: args.into(),
        };
        (shows(folder) && shows(program) && shows(args)).then_some(ask)
    }
}

/// A run that waits for the person's answer, as bundled keeps it and says
/// it to actionsd.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asker {
    /// The app whose data it is, and the key that signed it.
    pub(crate) id: String,
    pub(crate) key: PublicKey,
    /// The process that asked authd for the run, which alone may ask the
    /// person of it.
    pub(crate) by: u64,
    pub(crate) ask: DataAsk,
}

impl Asker {
    /// `wants ID KEY PROCESS REACH FOLDER PROGRAM ARGUMENTS`, tab-separated:
    /// bundled's answer to `asked`.
    pub(crate) fn line(&self) -> String {
        let Asker { id, key, by, ask } = self;
        let DataAsk { reach, folder, program, args } = ask;
        let (key, reach) = (key.encoded(), reach.word());
        format!("wants\t{id}\t{key}\t{by}\t{reach}\t{folder}\t{program}\t{args}\n")
    }
}

/// `words` in one line, as a person would type them at a shell's prompt:
/// each is one word however it is read, and shows whole. What a shell would
/// read as more stands in quotes, and what has no picture of its own, or is
/// not text, is written as its escape in `$'…'`.
pub(crate) fn words<S: AsRef<OsStr>>(words: &[S]) -> String {
    words.iter().map(|word| quoted(word.as_ref().as_bytes())).collect::<Vec<_>>().join(" ")
}

/// Whether `letter` shows as itself in a line of words.
fn shows(letter: char) -> bool {
    letter == ' ' || shown_as_is(letter) && !letter.is_whitespace()
}

fn quoted(word: &[u8]) -> String {
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"-_./:=@%+,".contains(byte);
    let text = str::from_utf8(word);
    match text {
        Ok(text) if !word.is_empty() && word.iter().all(plain) => text.into(),
        Ok(text) if text.chars().all(shows) => format!("'{}'", text.replace('\'', "'\\''")),
        _ => format!("$'{}'", word.utf8_chunks().map(|chunk| escaped(&chunk)).collect::<String>()),
    }
}

/// Part of a word as `$'…'` has it.
fn escaped(chunk: &std::str::Utf8Chunk<'_>) -> String {
    let mut out = String::new();
    for letter in chunk.valid().chars() {
        match letter {
            '\'' | '\\' => out.extend(['\\', letter]),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            letter if shows(letter) => out.push(letter),
            letter if letter.is_ascii() => out += &format!("\\x{:02x}", u32::from(letter)),
            letter => out += &format!("\\U{:08x}", u32::from(letter)),
        }
    }
    out.extend(chunk.invalid().iter().map(|byte| format!("\\x{byte:02x}")));
    out
}

/// Has the person asked about `ask` on `connection`, a run's, whose answers
/// `input` reads, and waits for the yes: `asks` is told the number that the
/// program that asked takes to them. bundled's next answer is then to what
/// the run asks next.
///
/// # Errors
///
/// Why the run does not go on. What the app may do is read before this, and
/// a wait may be long, so a permission taken away meanwhile ends the run.
pub(crate) fn allowed(
    connection: &UnixStream,
    input: &mut impl BufRead,
    ask: &DataAsk,
    asks: impl FnOnce(u64),
) -> Result<(), String> {
    let gone = || "bundled, which asks you, went away: run it again".to_string();
    { connection }.write_all(ask.line().as_bytes()).map_err(|_| gone())?;
    let mut asks = Some(asks);
    loop {
        match Answer::read(input).ok().flatten().ok_or_else(gone)? {
            Answer::Asks(number) => {
                let asks = asks.take().ok_or("bundled answered out of turn")?;
                asks(number);
            }
            Answer::Ok(_) if asks.is_none() => return Ok(()),
            Answer::Error(why) => return Err(why),
            Answer::Revoked(name) => {
                return Err(format!("you took {name} away from it as it waited: run it again"));
            }
            Answer::Withdrawn(why) => return Err(format!("it was stopped: {why}")),
            _ => return Err("bundled answered out of turn".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use super::*;
    use crate::bundles::minisign::SecretKey;

    fn line(all: &[&[u8]]) -> String {
        words(&all.iter().map(|word| OsStr::from_bytes(word)).collect::<Vec<_>>())
    }

    #[test]
    fn words_show_as_a_shell_reads_them_back() {
        assert_eq!(line(&[b"grep", b"-r", b"x=1", b"./a,b"]), "grep -r x=1 ./a,b");
        assert_eq!(line(&[b"", b"two words", b"$HOME", b"a;b"]), "'' 'two words' '$HOME' 'a;b'");
        assert_eq!(line(&[b"it's", "ångström".as_bytes()]), "'it'\\''s' 'ångström'");
    }

    #[test]
    fn what_does_not_show_is_written_as_its_escape() {
        assert_eq!(line(&[b"a\nb", b"\t'\\", b"\x1b[2J"]), r"$'a\nb' $'\t\'\\' $'\x1b[2J'");
        // Text that would turn the line around, a space that is none, and
        // bytes that are no text.
        let hidden = "a\u{202e}b\u{a0}".as_bytes();
        assert_eq!(line(&[hidden, b"\xff.txt"]), r"$'a\U0000202eb\U000000a0' $'\xff.txt'");
    }

    fn ask(reach: Reach) -> DataAsk {
        let args = ["-r", "Ada Lovelace", "app-data/mail"];
        DataAsk::new(reach, "/users/ada/my work".as_ref(), "grep".as_ref(), &args).unwrap()
    }

    #[test]
    fn what_is_asked_goes_over_a_line_whole() {
        for reach in
            [Reach::Read, Reach::Change, Reach::Snapshot("daily 2".into()), Reach::Arguments]
        {
            let ask = ask(reach);
            assert_eq!(DataAsk::read(ask.line().trim_end_matches('\n')), Some(ask));
        }
        let none = DataAsk::new(Reach::Read, "/".as_ref(), "ls".as_ref(), &[] as &[&str]).unwrap();
        assert_eq!(DataAsk::read(none.line().trim_end_matches('\n')), Some(none));
    }

    #[test]
    fn a_line_that_hides_something_is_no_question() {
        for bad in [
            "",
            "data",
            "asks\tread\t/\tls",
            "asks\tread\t/\t\t",
            "asks\tread\t\tls\t",
            "asks\twrite\t/\tls\t",
            "asks\tread\t/\tls\ta\tb",
            "asks\tread\t/\tls\ta\u{202e}b",
            "asks\tsnapshot:..\t/\tls\t",
            "asks\tsnapshot:a/b\t/\tls\t",
            "asks\tsnapshot:\t/\tls\t",
        ] {
            assert_eq!(DataAsk::read(bad), None, "{bad:?}");
        }
        let long = format!("asks\tread\t/\tls\t{}", "a".repeat(ASK_MAX));
        assert_eq!(DataAsk::read(&long), None);
        let long = DataAsk::new(Reach::Read, "/".as_ref(), "ls".as_ref(), &["a".repeat(ASK_MAX)]);
        assert!(long.unwrap_err().contains("put it in a script"));
    }

    #[test]
    fn actionsd_hears_who_may_ask_and_of_what() {
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        let asker = Asker { id: "org.example.mail".into(), key, by: 310, ask: ask(Reach::Change) };
        let says = format!(
            "wants\torg.example.mail\t{}\t310\tchange\t'/users/ada/my work'\tgrep\t-r 'Ada \
             Lovelace' app-data/mail\n",
            key.encoded()
        );
        assert_eq!(asker.line(), says);
    }

    /// What a runner makes of `answers`, and the numbers it passed on.
    fn waits(answers: &str) -> (Result<(), String>, Vec<u64>) {
        let (runner, bundled) = UnixStream::pair().unwrap();
        { &bundled }.write_all(answers.as_bytes()).unwrap();
        bundled.shutdown(std::net::Shutdown::Write).unwrap();
        let mut input = BufReader::new(runner.try_clone().unwrap());
        let mut numbers = Vec::new();
        let asked = allowed(&runner, &mut input, &ask(Reach::Read), |n| numbers.push(n));
        (asked, numbers)
    }

    #[test]
    fn a_run_goes_on_only_after_a_yes_to_its_own_question() {
        assert_eq!(waits("asks\t4\nok allowed\n"), (Ok(()), vec![4]));
        assert!(waits("ok allowed\n").0.is_err(), "nobody was asked");
        assert!(waits("asks\t4\n").0.unwrap_err().contains("went away"));
        assert_eq!(waits("asks\t4\nerror no\n").0, Err("no".into()));
        assert!(waits("asks\t4\nasks\t5\nok allowed\n").0.is_err());
    }

    #[test]
    fn what_is_taken_away_while_the_person_is_asked_ends_the_run() {
        let taken = waits("asks\t4\nrevoked\tfiles.folder\nok allowed\n").0.unwrap_err();
        assert!(taken.contains("files.folder"), "{taken}");
        assert!(waits("asks\t4\nwithdrawn\tit steals\nok allowed\n").0.is_err());
    }
}
