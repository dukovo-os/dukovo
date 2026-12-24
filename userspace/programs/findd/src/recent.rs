// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that the person opened lately, which docd(8) keeps: what is
//! found by its name comes sooner the more it is opened.

use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use file_work::apps::{self, Manage};
use file_work::ask::{Answer, Answered, Ask, Asked, Hello, VERSION};
use file_work::lines;
use finding::order::Opened;
use sysapi::deadline::Deadline;

/// How long docd has for all of it. Somebody waits for what was found, and
/// the order without this is a good one too.
const WAIT: Duration = Duration::from_millis(500);

/// The files opened lately, of the docd at `socket`; none if it has no such
/// list or does not say.
#[must_use]
pub fn recent(socket: &str) -> Vec<(String, Opened)> {
    UnixStream::connect(socket).and_then(|docd| asked(&docd)).unwrap_or_default()
}

fn asked(docd: &UnixStream) -> io::Result<Vec<(String, Opened)>> {
    let mut says = Deadline::new(docd, WAIT)?;
    lines::write(&mut says, &Hello { version: VERSION })?;
    lines::write(&mut says, &Asked { id: 1, ask: Ask::Manage(Manage::Recent { since: None }) })?;
    let mut hears = BufReader::new(says);
    let _: Option<Hello> = lines::read(&mut hears)?;
    let mut files = Vec::new();
    while let Some(Answered { answer, .. }) = lines::read(&mut hears)? {
        let Answer::App(apps::Answer::Recent(group)) = answer else { break };
        let opened =
            |file: apps::Recent| (file.path, Opened { times: file.times, last: file.at.0 });
        files.extend(group.rows.into_iter().map(opened));
        if !group.more {
            break;
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::thread;

    use file_work::ask::Refusal;
    use file_work::plan::Moment;
    use file_work::said::Group;

    use super::*;

    /// What is made of docd's `answers`, after which it says no more.
    fn told(answers: Vec<Answer>) -> io::Result<Vec<(String, Opened)>> {
        let (ours, docd) = UnixStream::pair().unwrap();
        let docd = thread::spawn(move || {
            let mut hears = BufReader::new(&docd);
            assert!(lines::read::<Hello>(&mut hears).unwrap().is_some());
            let asked: Asked = lines::read(&mut hears).unwrap().unwrap();
            assert_eq!(asked.ask, Ask::Manage(Manage::Recent { since: None }));
            let mut says = &docd;
            lines::write(&mut says, &Hello { version: VERSION }).unwrap();
            for answer in answers {
                lines::write(&mut says, &Answered { id: asked.id, answer }).unwrap();
            }
            says.flush().unwrap();
        });
        let files = asked(&ours);
        docd.join().unwrap();
        files
    }

    fn group(paths: &[&str], more: bool) -> Answer {
        let row = |path: &&str| apps::Recent {
            path: (*path).to_owned(),
            at: Moment(70, 5),
            times: 3,
            app: None,
        };
        Answer::App(apps::Answer::Recent(Group { rows: paths.iter().map(row).collect(), more }))
    }

    #[test]
    fn all_groups_of_files_are_heard() {
        let files = told(vec![group(&["/a", "/b"], true), group(&["/c"], false)]).unwrap();
        let opened = Opened { times: 3, last: 70 };
        assert_eq!(files, ["/a", "/b", "/c"].map(|path| (path.to_owned(), opened)));
    }

    #[test]
    fn a_docd_without_such_a_list_gives_none() {
        assert_eq!(told(vec![Answer::Refused(Refusal::Words)]).unwrap(), []);
        assert!(recent("/none/such").is_empty());
    }
}
