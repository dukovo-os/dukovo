// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

mod judge;

use alloc::string::{String, ToString};
use alloc::{format, vec};

use super::*;

fn refused(text: &str) -> Option<Refused> {
    Line::new(text).err()
}

#[test]
fn a_command_as_people_write_them_is_a_line() {
    for text in [
        "git rebase --continue",
        "git commit -m \"Name the phases in the legend\"",
        "git commit -m 'Done!' && echo 'So long!  Bye'",
        "echo \"Done!\" a! b",
        "[ 1 != 2 ]",
        "[ ! -f notes.txt ] || cat notes.txt",
        "awk '!seen[$0]++' names.txt | sort -u",
        "ls ~/Bilder/Köln 東京 🌊 ☀\u{fe0f}",
        "printf '%s\\n' \"it's\" \\' a\\\\",
    ] {
        assert_eq!(Line::new(text).map(|line| line.as_str().to_string()), Ok(text.to_string()));
    }
}

#[test]
fn no_control_character_is_in_a_line() {
    for code in (0..0x20).chain(0x7f..0xa0) {
        let c = char::from_u32(code).unwrap();
        for text in [format!("ls{c}rm"), format!("{c}ls"), format!("ls{c}")] {
            assert!(
                matches!(refused(&text), Some(Refused::Ends | Refused::Hidden)),
                "{code:#x}: {:?}",
                refused(&text)
            );
        }
    }
    assert_eq!(refused("ls\nrm"), Some(Refused::Ends));
    assert_eq!(refused("ls\u{2028}rm"), Some(Refused::Ends));
}

#[test]
fn no_part_of_a_line_is_hidden() {
    for text in [
        // Turned around, of no width, a filler, a tag, a blank picture.
        "ls \u{202e}fdp.exe",
        "ls \u{2066}a\u{2069}",
        "l\u{200b}s",
        "ls\u{feff}",
        "ls \u{3164}a",
        "ls \u{e0061}",
        "ls \u{2800}a",
        "ls \u{200d}a",
        // As a digit or a star to the eye, and another name to the shell.
        "rm *\u{fe0f}",
        "ls 1\u{fe0e}>all",
    ] {
        assert_eq!(refused(text), Some(Refused::Hidden), "{text:?}");
    }
    for text in [" ls", "ls ", "ls   -l", "ls\u{a0}-l", "\u{3000}ls", "ls a\u{2003}b"] {
        assert_eq!(refused(text), Some(Refused::Spaces), "{text:?}");
    }
}

#[test]
fn a_line_has_a_length() {
    assert_eq!(refused(""), Some(Refused::Empty));
    assert_eq!(refused(&"a".repeat(LINE_MOST)), None);
    assert_eq!(refused(&"a".repeat(LINE_MOST + 1)), Some(Refused::TooLong));
}

#[test]
fn a_line_refers_to_no_history() {
    for text in ["!!", "sudo !!", "!ls", "echo \"!ls\"", "echo \\!ls", "^a^b", "echo 'a' !$", "a!b"]
    {
        assert_eq!(refused(text), Some(Refused::History), "{text:?}");
    }
}

#[test]
fn a_name_is_shown_without_what_hides_and_at_its_length() {
    assert_eq!(shown_name("Fern").as_deref(), Some("Fern"));
    assert_eq!(shown_name(" Fe\u{202e}rn\x1b\n ").as_deref(), Some("Fern"));
    assert_eq!(shown_name("\u{200b}\x07 "), None);
    // The quotes around a name are the shell's.
    assert_eq!(shown_name("Fern”. “Enter\" \"").as_deref(), Some("Fern. Enter"));
    let long = shown_name(&"é".repeat(100)).unwrap();
    assert_eq!(long, "é".repeat(NAME_MOST / 2));
}

#[test]
fn a_message_is_read_as_it_was_written() {
    let text = "\"\\".repeat(LINE_MOST / 2);
    let from = "\"".repeat(NAME_MOST);
    let longest = ToShell::Lay { number: u32::MAX, prompt: u32::MAX, text, from };
    let bytes = encode(&longest);
    assert!(bytes.len() <= MESSAGE_MOST + 1, "{}", bytes.len());
    let mut reader = Reader::default();
    // In pieces, with the start of the next.
    let (first, rest) = bytes.split_at(100);
    reader.push(first);
    assert_eq!(reader.take::<ToShell>(), Ok(None));
    reader.push(rest);
    reader.push(&encode(&longest)[..10]);
    assert_eq!(reader.take(), Ok(Some(longest)));
    assert_eq!(reader.take::<ToShell>(), Ok(None));
}

#[test]
fn the_shell_says_when_and_not_what() {
    let said = |message| String::from_utf8(encode(&message)).unwrap();
    assert_eq!(said(ToTerminal::Waits { prompt: 3 }), "{\"waits\":{\"prompt\":3}}\n");
    assert_eq!(said(ToTerminal::Runs), "\"runs\"\n");
    assert_eq!(said(ToTerminal::Laid { number: 7 }), "{\"laid\":{\"number\":7}}\n");
    assert_eq!(
        said(ToTerminal::Refused { number: 7, why: Why::Busy }),
        "{\"refused\":{\"number\":7,\"why\":\"busy\"}}\n"
    );
}

#[test]
fn what_is_no_message_breaks_the_connection() {
    for bytes in [
        &b"\n"[..],
        b"ls\n",
        b"\"run\"\n",
        b"{\"lay\":{\"number\":1,\"prompt\":1,\"text\":\"ls\",\"from\":\"a\",\"run\":true}}\n",
        b"{\"lay\":{\"number\":-1,\"prompt\":1,\"text\":\"ls\",\"from\":\"a\"}}\n",
        b"{\"lay\":{\"number\":1,\"text\":\"ls\"}}\n",
        b"\xff\n",
    ] {
        let mut reader = Reader::default();
        reader.push(bytes);
        assert_eq!(reader.take::<ToShell>(), Err(Broken), "{bytes:?}");
    }
    // Nor does one without an end fill the memory.
    let mut reader = Reader::default();
    reader.push(&vec![b' '; MESSAGE_MOST + 1]);
    assert_eq!(reader.take::<ToShell>(), Err(Broken));
}
