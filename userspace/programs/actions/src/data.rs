// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `actions data NUMBER`: has the person asked about a run that reaches an
//! app's data, which waits under that number at bundled(8).
//!
//! bundle(1) runs it, with no words of the run's: actionsd has those from
//! bundled, and tells bundled of a yes. So all that comes back here is
//! whether there was one, for whoever waits to be told. Nothing is allowed
//! by what this program says or by how it ends.

use std::io::{self, BufReader};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use actions::manage::Reply;
use sysapi::poll::{PollFd, poll};

use crate::call::printable;
use crate::person::read_reply;

/// Waits for actionsd's answer on `stream`, which has greeted, for as long
/// as `asker` is open. That is standard input, which bundle holds and
/// writes nothing to: when bundle is gone, so is the card.
///
/// # Errors
///
/// Why the run does not go on.
pub fn answer(stream: UnixStream, asker: impl AsFd) -> Result<(), String> {
    let mut fds =
        [PollFd::new(stream.as_fd(), libc::POLLIN), PollFd::new(asker.as_fd(), libc::POLLIN)];
    while fds.iter().all(|fd| fd.revents() == 0) {
        match poll(&mut fds, None) {
            Err(err) if err.kind() != io::ErrorKind::Interrupted => {
                return Err(format!("waiting for the answer: {err}"));
            }
            _ => {}
        }
    }
    if fds[0].revents() == 0 {
        return Err("nobody waits for the answer any more".into());
    }
    match read_reply(&mut BufReader::new(stream))? {
        Reply::End => Ok(()),
        Reply::Error { why } => Err(printable(&why)),
        _ => Err("actionsd's answer is no answer to this".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    /// What comes of actionsd's `reply` while bundle waits, or not.
    fn answered(reply: Option<&Reply>, waits: bool) -> Result<(), String> {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (asker, bundle) = sysapi::fd::pipe().unwrap();
        let bundle = waits.then_some(bundle);
        if let Some(reply) = reply {
            writeln!(&theirs, "{}", serde_json::to_string(reply).unwrap()).unwrap();
        }
        let came = answer(ours, &asker);
        drop(bundle);
        came
    }

    #[test]
    fn only_the_end_of_the_answer_is_a_yes() {
        assert_eq!(answered(Some(&Reply::End), true), Ok(()));
        let no = Reply::Error { why: "The person declined.".into() };
        assert_eq!(answered(Some(&no), true), Err("The person declined.".into()));
        assert!(answered(Some(&Reply::Done { said: "yes".into() }), true).is_err());
    }

    #[test]
    fn an_answer_that_nobody_waits_for_is_not_waited_for() {
        assert!(answered(None, false).unwrap_err().contains("nobody waits"));
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (asker, _bundle) = sysapi::fd::pipe().unwrap();
        drop(theirs);
        assert!(answer(ours, &asker).unwrap_err().contains("before it was whole"));
    }
}
