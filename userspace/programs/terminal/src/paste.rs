// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a paste sends to the program in a tab.
//!
//! Pasted text is somebody else's: a page copied from may hold what
//! the eye does not see. A program that asked for bracketed paste gets
//! the text between the two marks and knows it was pasted, so a shell
//! does not run a line of it until Return is typed. The end mark
//! inside the text would end the paste early and leave the rest typed,
//! so the escape character never goes through, with or without the
//! marks, and neither do the other control characters a terminal acts
//! on: what is left is text, tabs and line ends.

/// What starts and ends a bracketed paste.
const START: &[u8] = b"\x1b[200~";
const END: &[u8] = b"\x1b[201~";

/// Whether a pasted character is sent on. Tab and the line ends are;
/// no other control character is, of the C0 set, DEL, or the C1 set,
/// which a terminal reads as escape sequences of one character.
fn sent(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\r') || !character.is_control()
}

/// The bytes a paste of `text` sends, between the marks when the
/// program asked for them (`bracketed`). A line end is sent as Return,
/// which is what the key sends; within the marks a program takes it
/// for a line end without running anything.
pub fn bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + START.len() + END.len());
    if bracketed {
        out.extend_from_slice(START);
    }
    let mut characters = text.chars().filter(|&character| sent(character)).peekable();
    let mut utf8 = [0u8; 4];
    while let Some(character) = characters.next() {
        match character {
            // Windows' line end is one line end.
            '\r' if characters.peek() == Some(&'\n') => {}
            '\n' | '\r' => out.push(b'\r'),
            other => out.extend_from_slice(other.encode_utf8(&mut utf8).as_bytes()),
        }
    }
    if bracketed {
        out.extend_from_slice(END);
    }
    out
}

/// `paths`, a line for each, as a shell takes them: each between single
/// quotes if it has anything in it that a shell acts on, and a space after
/// it, for what is typed next. A line end in a name begins a path of its own
/// here, which is quoted too, so that no name can have a shell run anything.
pub fn quoted(paths: &str) -> String {
    let plain = |character: char| character.is_alphanumeric() || "/._-+,:@%".contains(character);
    let quoted = |path: &str| {
        if path.chars().all(plain) {
            format!("{path} ")
        } else {
            format!("'{}' ", path.replace('\'', r"'\''"))
        }
    };
    paths.split(['\n', '\r']).filter(|path| !path.is_empty()).map(quoted).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_are_paths_that_a_shell_takes_as_they_are() {
        assert_eq!(quoted("/users/sam/notes.txt"), "/users/sam/notes.txt ");
        assert_eq!(quoted("/users/sam/my film.mkv\n/a"), "'/users/sam/my film.mkv' /a ");
        assert_eq!(quoted("/it's $(reboot)"), r"'/it'\''s $(reboot)' ");
        assert_eq!(quoted("/a\nreboot;\r~"), "/a 'reboot;' '~' ");
    }

    #[test]
    fn a_paste_is_sent_as_typed_with_return_for_each_line_end() {
        assert_eq!(bytes("ls -l", false), b"ls -l");
        assert_eq!(bytes("one\ntwo\r\nthree\rfour", false), b"one\rtwo\rthree\rfour");
        assert_eq!(bytes("a\tb é 日本", false), "a\tb é 日本".as_bytes());
        assert_eq!(bytes("", false), b"");
    }

    #[test]
    fn a_program_that_asked_gets_the_paste_between_the_marks() {
        assert_eq!(bytes("ls\n", true), b"\x1b[200~ls\r\x1b[201~");
        assert_eq!(bytes("", true), b"\x1b[200~\x1b[201~");
    }

    #[test]
    fn no_control_character_a_terminal_acts_on_goes_through() {
        // The end mark in the text would end the paste early.
        let early = "safe\x1b[201~rm -rf ~\n";
        assert_eq!(bytes(early, true), b"\x1b[200~safe[201~rm -rf ~\r\x1b[201~");
        // Ctrl+C, backspace, DEL and the one-character CSI.
        assert_eq!(bytes("a\x03b\x08c\x7fd\u{9b}e", false), b"abcde");
    }
}
