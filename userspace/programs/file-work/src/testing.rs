// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A docd that a test plays on a thread, for the programs that have docd(8)
//! work on files.

use std::io::{BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use crate::ask::{Answer, Answered, Ask, Asked, End, Hello};
use crate::lines;
use crate::said::{Checked, Ended, How};

/// How long a test waits for what is to come, however busy the machine is.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// A docd that answers each request as its script says, and hands on what was
/// asked.
#[derive(Debug)]
pub struct Played {
    /// Its socket.
    pub socket: String,
    asked: Receiver<Ask>,
}

impl Played {
    /// The docd of the socket `docd` in `folder`, which answers what is asked
    /// with what `script` makes of it.
    ///
    /// # Panics
    ///
    /// If the socket cannot be made.
    #[must_use]
    pub fn new(
        folder: &Path,
        mut script: impl FnMut(&Ask) -> Vec<Answer> + Send + 'static,
    ) -> Played {
        let socket = folder.join("docd").into_os_string().into_string().unwrap();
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
    ///
    /// # Panics
    ///
    /// If nothing is asked.
    #[must_use]
    pub fn asked(&self) -> Ask {
        self.asked.recv_timeout(PATIENCE).expect("nothing was asked of docd")
    }

    /// What was asked next, if something was yet.
    #[must_use]
    pub fn asked_yet(&self) -> Option<Ask> {
        self.asked.try_recv().ok()
    }

    /// Whether nothing was asked.
    #[must_use]
    pub fn was_left_alone(&self) -> bool {
        self.asked_yet().is_none()
    }
}

/// docd's word that work on one file is done: it can be undone as `act`,
/// and made `made`.
#[must_use]
pub fn done(act: Option<u64>, made: Vec<String>) -> Answer {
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
