// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking bundled(8) which apps open what, and having it keep what the
//! person chose. Each call waits for the answer, and is not for the thread
//! that draws.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;

use super::{
    At, CHOSEN_MAX, Openers, all_request, choose_request, lines_request, read, read_lines,
};
pub use crate::ask::SOCKET;
use crate::ask::{asked, done};

/// The apps for every kind that some app opens on a desktop, from bundled at
/// `socket`, which is [`SOCKET`] but in tests.
///
/// # Errors
///
/// When bundled is not there, and when it gives no such answer.
pub fn all(socket: &Path) -> io::Result<Vec<Openers>> {
    let stream = UnixStream::connect(socket)?;
    read(&mut asked(&stream, &all_request(At::Desktop), &[])?)
}

/// The lines that apps add to the menu of files, by the kinds of the files,
/// from bundled at `socket`, in the words of `languages`, the one that the
/// person likes best first.
///
/// # Errors
///
/// As [`all`].
pub fn lines(socket: &Path, languages: &[&str]) -> io::Result<Vec<Openers>> {
    let stream = UnixStream::connect(socket)?;
    read_lines(&mut asked(&stream, &lines_request(languages), &[])?)
}

/// Has bundled at `socket` keep that the app `launcher` opens `kinds` by
/// itself for the person who asks, or with none forget what they chose.
/// Each [`CHOSEN_MAX`] of them are kept together.
///
/// # Errors
///
/// As [`all`], and why bundled does not keep it.
pub fn choose(socket: &Path, kinds: &[impl AsRef<str>], launcher: Option<&str>) -> io::Result<()> {
    for kinds in kinds.chunks(CHOSEN_MAX) {
        let stream = UnixStream::connect(socket)?;
        done(asked(&stream, &choose_request(kinds, launcher, false), &[])?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{Opener, Step, write};
    use super::*;
    use crate::ask::testing::bundled;

    #[test]
    fn every_kind_is_asked_for_with_its_apps() {
        let app = Opener {
            launcher: "org.example.draw/main".into(),
            key: Some("0a".into()),
            name: "Draw".into(),
            change: true,
            terminal: false,
            step: Some(Step::Person),
            related: Vec::new(),
        };
        let kinds = vec![Openers {
            kind: "image/png".into(),
            words: "PNG picture".into(),
            apps: [app].into(),
        }];
        let (socket, heard) = bundled("all", write(&kinds));
        assert_eq!(all(&socket).unwrap(), kinds);
        assert_eq!(heard.join().unwrap(), "openers\tdesktop\n");
        assert!(all(&socket).is_err(), "nobody answers any more");
    }

    #[test]
    fn the_lines_of_the_menu_are_asked_for_in_the_person_s_languages() {
        let (socket, heard) = bundled("lines", b"end\n".to_vec());
        assert_eq!(lines(&socket, &["pt-BR", "de\tx", "", "en"]).unwrap(), []);
        assert_eq!(heard.join().unwrap(), "file-lines\tpt-BR\ten\n");
        assert_eq!(lines_request(&["de"; 20]).matches("de").count(), 8);
    }

    #[test]
    fn a_choice_is_kept_or_bundled_says_why_not() {
        let (socket, heard) = bundled("ok", b"ok Draw opens PNG pictures now\n".to_vec());
        choose(&socket, &["image/png"], Some("org.example.draw/main")).unwrap();
        assert!(heard.join().unwrap().contains("org.example.draw/main"));
        let (socket, _heard) = bundled("error", b"error there is no such app\n".to_vec());
        let why = choose(&socket, &["image/png"], None).unwrap_err();
        assert_eq!(why.to_string(), "there is no such app");
        let (socket, _heard) = bundled("odd", b"hello\n".to_vec());
        assert!(choose(&socket, &["image/png"], None).is_err());
    }
}
