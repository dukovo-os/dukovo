// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A person who has not cleared their notifications for long: as many as
//! notifyd(8) keeps, of 20 of the apps in `apps.rs`. This answers the
//! desktop in notifyd's place, so that no notification is sent to whoever
//! uses the machine, and none of theirs is counted.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use notifications::{Action, KEPT, Notification, Told};
use sysapi::deadline::Deadline;

use crate::apps;

/// How many apps they are of, the same number of each.
const SENDERS: usize = 20;

/// From one to the one before it.
const APART: i64 = 7 * 60;

/// How long the desktop may take to read what it is told.
const WAIT: Duration = Duration::from_secs(5);

/// What the notifications say, one after another.
const SAYS: [(&str, &str); 5] = [
    ("Backup finished", "4,218 files are safe on the disk in the study."),
    ("Rowan wrote to you", "Shall we meet at the harbor at ten?\nI can bring the maps."),
    ("Download finished", "spring-walk.zip is in Downloads."),
    ("Dentist at 14:30", "Mill Street 12, second floor. Leave at 14:05."),
    ("Update ready", "It is put into place when the app starts next."),
];

/// Tells every desktop that connects at `socket` of the notifications, from
/// here on until this program ends.
///
/// # Errors
///
/// When there can be no such socket.
pub fn serve(socket: &Path) -> Result<(), String> {
    let failed = |why: io::Error| format!("{}: {why}", socket.display());
    let listener = UnixListener::bind(socket).map_err(failed)?;
    let serving = move || {
        // One desktop runs at a time, so the next connects once the last
        // has ended.
        for desktop in listener.incoming().flatten() {
            // One that ended meanwhile says nothing about the next one.
            let _ = tell(desktop);
        }
    };
    std::thread::Builder::new().name("notices".into()).spawn(serving).map(drop).map_err(failed)
}

/// Tells `desktop` what is kept, and reads what it asks until it ends: that
/// they were seen, which changes nothing here.
fn tell(mut desktop: UnixStream) -> io::Result<()> {
    let mut lines = Vec::new();
    let settings = Told::Settings(Box::default());
    let kept = (0..KEPT).map(|number| Told::Notification(Box::new(notice(number))));
    for told in [settings].into_iter().chain(kept).chain([Told::Ready]) {
        serde_json::to_writer(&mut lines, &told)?;
        lines.push(b'\n');
    }
    Deadline::new(&desktop, WAIT)?.write_all(&lines)?;
    // The deadline left the socket one that does not wait.
    desktop.set_nonblocking(false)?;
    let mut asked = [0; 512];
    while desktop.read(&mut asked)? > 0 {}
    Ok(())
}

/// The notification `number`, of which 0 is the oldest.
fn notice(number: usize) -> Notification {
    let (title, body) = SAYS[number % SAYS.len()];
    let age = i64::try_from(KEPT - number).unwrap_or(0) * APART;
    // No machine's clock is so near the end of time that this has none.
    let time = Timestamp::from_second(Timestamp::now().as_second() - age).unwrap_or_default();
    let open = || Action { id: "open".into(), label: "Open".into(), does: None };
    Notification {
        id: number as u64 + 1,
        time: time.to_string(),
        bundle: Some(apps::bundle(number % SENDERS)),
        title: title.into(),
        body: body.into(),
        seconds: notifications::SECONDS_DEFAULT,
        actions: number.is_multiple_of(4).then(open).into_iter().collect(),
        ..Notification::default()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use notifications::Client;

    use super::*;

    #[test]
    fn each_desktop_is_told_as_many_notifications_as_are_kept() {
        let socket = std::env::temp_dir().join(format!("speed-notices-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        serve(&socket).unwrap();
        for _ in 0..2 {
            let mut desktop = Client::connect_to(&socket).unwrap();
            let mut next = || desktop.read(Some(WAIT)).unwrap().unwrap().told;
            assert_eq!(next(), Told::Settings(Box::default()));
            let mut of = BTreeMap::new();
            loop {
                match next() {
                    Told::Notification(note) => {
                        assert!(!note.banner && !note.seen);
                        assert!(note.time.parse::<Timestamp>().unwrap() < Timestamp::now());
                        *of.entry(note.group().to_string()).or_insert(0) += 1;
                    }
                    told => break assert_eq!(told, Told::Ready),
                }
            }
            assert_eq!(of.len(), SENDERS);
            assert!(of.values().all(|&of| of == KEPT / SENDERS));
            let more = desktop.read(Some(Duration::from_millis(200))).unwrap();
            assert!(more.is_none(), "the connection stays, with nothing more to say");
        }
        std::fs::remove_file(socket).unwrap();
    }
}
