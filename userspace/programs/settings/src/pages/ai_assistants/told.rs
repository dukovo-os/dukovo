// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What actionsd(8) tells the page, and what the page has it do, both through
//! actions(1), which finds the service of this session.
//!
//! `actions page` prints the whole page and all of it again as it changes, one
//! line of JSON for each thing on it. It runs for as long as the page shows. A
//! page that stays empty is looked at with that command, which only Settings
//! is answered: `log desktop actionsd` says what else happened.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, ErrorKind, Read as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use actions::manage::Reply;
use actions::page::{Act, Client, Done, Page};
use dukui::{Text, t};

use crate::computer::{self, Outcome};
use crate::followed::{Followed, follow};

/// The most bytes of a line: a client with a hundred apps has some tens of
/// thousands.
const LINE_MOST: u64 = 1 << 20;

/// The most clients that are taken, more than actionsd tells of.
const CLIENTS_MOST: usize = 1000;

/// The most bytes of why it does not go.
const WHY_MOST: u64 = 4096;

/// The most lines of a client's log that the page shows, the last ones: nobody
/// reads further, and `actions log` prints every one.
pub(super) const LOG_MOST: usize = 200;

/// All that the page shows of the clients.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::pages) struct Seen {
    pub all: Page,
    pub clients: Vec<Client>,
}

/// `actions` as it runs, with what it prints.
struct Told {
    child: Child,
    lines: BufReader<UnixStream>,
    /// Whether it was said why it ended.
    is_over: bool,
}

impl Drop for Told {
    fn drop(&mut self) {
        // It has ended already, or does with this: nothing is left to do.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Told {
    /// Runs `program` with `words`, whose output is the stream beside it.
    fn of(program: &Path, words: &[&str]) -> io::Result<(Told, UnixStream)> {
        let (ours, its) = UnixStream::pair()?;
        let child = Command::new(program)
            .args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(its)))
            .stderr(Stdio::piped())
            .spawn()?;
        let told = Told { child, lines: BufReader::new(ours.try_clone()?), is_over: false };
        Ok((told, ours))
    }

    /// The next thing it prints, or none once it ended.
    fn reply(&mut self) -> io::Result<Option<Reply>> {
        let mut line = Vec::new();
        self.lines.by_ref().take(LINE_MOST).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(None);
        }
        let whole = line.ends_with(b"\n");
        let reply = whole.then(|| serde_json::from_slice(&line)).transpose()?;
        reply.map(Some).ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "a line has no end"))
    }

    /// Why it ended, in its own words.
    fn why(&mut self) -> Text {
        // One that still runs, though nobody reads it any more, says nothing.
        let _ = self.child.kill();
        let mut said = Vec::new();
        if let Some(stderr) = self.child.stderr.take() {
            // What cannot be read of it is missing from the reason.
            let _ = stderr.take(WHY_MOST).read_to_end(&mut said);
        }
        computer::why(&said).map_or_else(|| t!("ai-silent"), |why| Text::data(&why))
    }

    /// The next whole page, or once why there is none.
    fn page(&mut self) -> io::Result<Result<Seen, Text>> {
        if self.is_over {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let page = self.whole();
        self.is_over = !matches!(page, Ok(Some(_)));
        Ok(match page {
            Ok(Some(seen)) => Ok(seen),
            Ok(None) => Err(self.why()),
            Err(error) => Err(t!("computer-silent", why = error.to_string())),
        })
    }

    fn whole(&mut self) -> io::Result<Option<Seen>> {
        let odd = |what: &str| io::Error::new(ErrorKind::InvalidData, what);
        let all = match self.reply()? {
            None => return Ok(None),
            Some(Reply::Page(all)) if all.clients <= CLIENTS_MOST => all,
            Some(_) => return Err(odd("the page begins with something else")),
        };
        let mut clients = Vec::with_capacity(all.clients);
        while clients.len() < all.clients {
            match self.reply()? {
                Some(Reply::Client(client)) => clients.push(*client),
                Some(_) => return Err(odd("the page has less clients than it says")),
                None => return Ok(None),
            }
        }
        Ok(Some(Seen { all, clients }))
    }
}

/// Has `heard` get the page of `program` now and whenever it is another, then
/// once why it ended, and then none.
pub(in crate::pages) fn pages(
    program: PathBuf,
    heard: impl FnMut(Option<Result<Seen, Text>>) -> bool + Send + 'static,
) -> io::Result<Followed> {
    follow(move || Told::of(&program, &["page"]), Told::page, heard)
}

/// Has actionsd do `act`.
pub(super) fn has_done(program: &Path, act: &Act) -> Result<(), Text> {
    let act =
        serde_json::to_string(act).map_err(|why| t!("computer-silent", why = why.to_string()))?;
    match computer::as_the_person(program, &["page".to_owned(), act], None) {
        Outcome::Done => Ok(()),
        Outcome::Canceled => Err(t!("ai-silent")),
        Outcome::Failed(why) => Err(why),
    }
}

/// The last lines of what the client with the key `key` did, the last first.
pub(super) fn log(program: &Path, key: &str) -> Result<Vec<Done>, Text> {
    let silent = |why: io::Error| t!("computer-silent", why = why.to_string());
    let (mut told, _stream) = Told::of(program, &["page", "log", key]).map_err(silent)?;
    let mut last = VecDeque::new();
    while let Some(reply) = told.reply().map_err(silent)? {
        let Reply::Did(done) = reply else { continue };
        if last.len() == LOG_MOST {
            last.pop_back();
        }
        last.push_front(done);
    }
    if told.child.wait().map_err(silent)?.success() { Ok(last.into()) } else { Err(told.why()) }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::computer::tests::{folder, program};

    /// How long a thread has to say something.
    const SOON: Duration = Duration::from_secs(20);

    #[test]
    fn a_page_comes_whole_each_time_and_then_why_it_ended() {
        let path = folder("page").join("actions");
        let client = r#"{"say":"client","key":"0f","name":"Agent","kind":{"is":"program"},"today":2,"used":9,"apps":[],"done":[]}"#;
        let body = format!(
            "echo '{{\"say\":\"page\",\"stopped\":false,\"asks_each\":false,\"clients\":1}}'\n\
             echo '{client}'\n\
             echo '{{\"say\":\"page\",\"stopped\":true,\"asks_each\":true,\"clients\":0}}'\n\
             echo 'actions: there is no actionsd' >&2\nexit 1\n"
        );
        program(&path, &body);
        let (sender, hears) = mpsc::channel();
        let _followed = pages(path, move |told| sender.send(told).is_ok()).unwrap();
        let next = || hears.recv_timeout(SOON).unwrap();
        let first = next().unwrap().unwrap();
        assert_eq!((first.all.stopped, first.clients.len()), (false, 1));
        assert_eq!(first.clients[0].today, 2);
        let second = next().unwrap().unwrap();
        assert!(second.all.stopped && second.clients.is_empty());
        let why = next().unwrap().unwrap_err();
        assert_eq!(why, Text::data("actions: there is no actionsd"));
        assert!(next().is_none());
    }

    #[test]
    fn a_log_has_its_last_lines_with_the_last_first() {
        let path = folder("log").join("actions");
        let line = r#"{"say":"did","at":'$n',"app":"a.b","name":"A","action":"a","title":"T","answer":"yes","ran":true}"#;
        let body = format!(
            "[ \"$1 $2 $3\" = \"page log 0f\" ] || exit 1\n\
             n=0; while [ $n -lt 210 ]; do n=$((n+1)); echo '{line}'; done\n"
        );
        program(&path, &body);
        let did = log(&path, "0f").unwrap();
        assert_eq!((did.len(), did[0].at, did[LOG_MOST - 1].at), (LOG_MOST, 210, 11));
        assert!(log(&path, "1f").is_err());
    }
}
