// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What tests share: a folder that goes with the test, which can be a
//! person's home, and a docd that a test plays on a thread.

use std::io::{BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use std::{fs, thread};

use dukui::Text;
use dukui::i18n::{Catalog, Translations};
use file_kit::places::Places;
use file_work::ask::{Answer, Answered, Ask, Asked, End, Hello};
use file_work::lines;
use file_work::said::{Checked, Ended, How};

use crate::common::Common;

/// Counts the folders of this process, so that no two tests share one.
static MADE: AtomicU32 = AtomicU32::new(0);

/// A folder that is there while this is.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Scratch {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("atlas-{}-{number}", std::process::id());
        // The folder's own path, since the one of the temporary files may
        // be a link.
        let folder = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&folder).unwrap();
        Scratch(folder)
    }

    /// Its path, with `rest` behind it.
    pub(crate) fn path(&self, rest: &str) -> String {
        let path = if rest.is_empty() { self.0.clone() } else { self.0.join(rest) };
        path.into_os_string().into_string().unwrap()
    }

    /// Writes `text` to the file `name`, and makes the folders above it.
    pub(crate) fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Makes the folder `name`, and those above it.
    pub(crate) fn folder(&self, name: &str) {
        fs::create_dir_all(self.0.join(name)).unwrap();
    }

    /// What the windows of somebody share whose home this is.
    pub(crate) fn common(&self) -> Common {
        Common::new(Places::new(self.path("")), NOBODY)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A docd that answers each request as `script` says, and hands on what was
/// asked.
pub(crate) struct Played {
    pub(crate) socket: String,
    asked: Receiver<Ask>,
}

impl Played {
    pub(crate) fn new(
        scratch: &Scratch,
        mut script: impl FnMut(&Ask) -> Vec<Answer> + Send + 'static,
    ) -> Played {
        let socket = scratch.path("docd");
        let listener = UnixListener::bind(&socket).unwrap();
        let (sender, asked) = channel();
        thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut to: UnixStream = stream.try_clone().unwrap();
            let mut from = BufReader::new(stream);
            let hello: Hello = lines::read(&mut from).unwrap().unwrap();
            lines::write(&mut to, &hello).unwrap();
            while let Ok(Some(Asked { id, ask })) = lines::read::<Asked>(&mut from) {
                let answers = script(&ask);
                if sender.send(ask).is_err() {
                    return;
                }
                for answer in answers {
                    lines::write(&mut to, &Answered { id, answer }).unwrap();
                }
                to.flush().unwrap();
            }
        });
        Played { socket, asked }
    }

    /// What was asked next.
    pub(crate) fn asked(&self) -> Ask {
        self.asked.recv_timeout(PATIENCE).expect("nothing was asked of docd")
    }

    /// What was asked next, if something was yet.
    pub(crate) fn asked_yet(&self) -> Option<Ask> {
        self.asked.try_recv().ok()
    }

    /// Whether nothing was asked.
    pub(crate) fn was_left_alone(&self) -> bool {
        self.asked_yet().is_none()
    }
}

/// docd's word that work on one file is done: it can be undone as `act`,
/// and made `made`.
pub(crate) fn done(act: Option<u64>, made: Vec<String>) -> Answer {
    let ended = Ended {
        how: How::Done,
        done: 1,
        of: 1,
        bytes: 0,
        stayed: 0,
        left: 0,
        not_kept: Vec::new(),
        checked: Checked::No,
    };
    Answer::Ended(Box::new(End { act, ended, left: Vec::new(), made }))
}

/// How long a test waits for what is to come, however busy the machine is.
pub(crate) const PATIENCE: Duration = Duration::from_secs(20);

/// A person that no computer has, so that no docd answers a test.
const NOBODY: u32 = 4_000_000_000;

/// What `text` says in English, without the marks around its parts.
pub(crate) fn said(text: &Text) -> String {
    let translations = Translations::new(&["en-US"], &Catalog::new());
    translations.format(text).replace(['\u{2068}', '\u{2069}'], "")
}
