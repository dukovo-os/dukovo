// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Clear…" on the page of an app in Settings: what the app keeps for the
//! person is deleted, and the app is as if it had just been installed.
//!
//! **Who may.** Settings alone, and only where the window server saw the person
//! press in its window, as for a permission that they give
//! ([`super::permitted`]). What is deleted comes back from a snapshot or a
//! backup alone, so no program's word is enough.
//!
//! **What goes.** The files in the app's own folder, the copies that its
//! earlier versions left there, and its `/tmp`. What the person allowed it
//! stays, and so does what it keeps in their keyring, which Settings deletes
//! where they tick that. What an app that runs services keeps for everyone
//! is an administrator's, and stays too.
//!
//! **When.** The app is closed first: files deleted under an app that runs come
//! back as it saves. No run of it gets its folder until all is gone
//! ([`super::app_data::Store::purge_after`]). An app that ran as bundled itself
//! was started again is not followed, and cannot be told to close: authd's notes
//! ([`run_notes`]) say that it runs, and nothing is deleted before the person
//! closed it.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use accounts::User;
use launchers::clear::Clear;

use super::{Shared, account, adds, clear_tmp, data_name, runs};
use crate::authd::run_notes;
use crate::bundles::registry::Installed;
use crate::proc;

/// What the runner of an app that is closed says.
const WHY: &str = "you cleared what it keeps, in Settings";

/// How long a runner whose connection closed may take to end.
const LEAVES_WITHIN: Duration = Duration::from_secs(1);

/// `clear-app-data`: closes an app of `asker`'s, and deletes what it keeps for
/// them.
///
/// # Errors
///
/// When it is not the person's Settings that asks, when they did not press for
/// it, and why some of it stays.
pub(super) fn clear(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    clear: &Clear,
) -> Result<String, String> {
    let settings = adds::settings_process(stream, asker)
        .ok_or("only Settings, opened from the desktop, clears what an app keeps")?;
    let Clear { id, serial } = clear;
    account(asker)
        .and_then(|user| {
            cleared(shared, &user, id, || shared.links.person_did(asker, settings, *serial))
        })
        .inspect_err(|why| eprintln!("bundled: {id}: Settings does not clear its files: {why}"))
}

/// [`clear`], for a program that is Settings of `user`'s. `press` says whether
/// the person pressed for it, and is asked last, as that spends the press.
fn cleared(
    shared: &Shared,
    user: &User,
    id: &str,
    press: impl FnOnce() -> Result<(), String>,
) -> Result<String, String> {
    let folder = {
        let registry = shared.lock();
        let Installed { id, .. } =
            registry.runs(user.uid, id).ok_or_else(|| format!("{id} is not installed"))?;
        data_name(shared, &registry, user.uid, id)
    };
    press()?;
    let closes = || {
        runs::end(shared, user.uid, id, WHY)?;
        none_is_left(Path::new(run_notes::FOLDER), user.uid, id, runs_still)
    };
    let gone = shared.data.purge_after(user, (id, &folder), closes)?;
    clear_tmp(user.uid, &folder);
    audit!("{} cleared what {id} keeps, in Settings: {}", user.name, gone.join(" and "));
    Ok(format!("cleared what {id} keeps"))
}

/// Finds that no run of `uid`'s app `id` is left of those that authd noted in
/// `notes`, which has each one on a desktop. `runs` says whether a process does.
///
/// # Errors
///
/// When one is left: bundled does not follow it.
fn none_is_left(
    notes: &Path,
    uid: u32,
    id: &str,
    runs: impl Fn(u64) -> bool,
) -> Result<(), String> {
    let until = Instant::now() + LEAVES_WITHIN;
    while run_notes::of_app(notes, uid, id).into_iter().any(&runs) {
        if Instant::now() >= until {
            return Err(format!(
                "{id} is open since before the system's service for apps was started again: \
                 close it, and try again"
            ));
        }
        sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Whether the process `number` runs, as far as is known.
fn runs_still(number: u64) -> bool {
    match proc::process(number) {
        Ok(found) => !found.zombie(),
        Err(err) => err.kind() != io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{BufReader, Read};
    use std::path::Path;

    use super::super::app_data::Store;
    use super::super::runs::tests::run_that_asks;
    use super::*;
    use crate::authd::run_notes::Note;
    use crate::bundles::minisign::SecretKey;
    use crate::bundles::protocol::{Answer, Started};
    use crate::bundles::registry::Place;

    const NOTES: &str = "org.lantern.notes";

    /// A person with the app [`NOTES`], which keeps a draft in their home, as
    /// on a machine that has apps' data there.
    fn person() -> (Shared, User, String) {
        let home = format!("{}/home", super::super::tests::state_folder());
        let uid = sysapi::process::uid();
        let user = User::parse(&format!("alice:x:{uid}:{uid}::{home}:/system/commands/nukesh"));
        let user = user.unwrap();
        let shared = Shared { data: Store::new(false), ..Shared::empty() };
        let key = SecretKey::generate(&[7; 40]).unwrap().public();
        let (place, version) = (Place::User(user.uid), "1.0".into());
        let one =
            Installed { place, id: NOTES.into(), version, key, list: "ab".repeat(32), when: 1 };
        shared.lock().record(one, None);
        let folder = data_name(&shared, &shared.lock(), user.uid, NOTES);
        let draft = format!("{home}/app-data/{folder}/draft");
        fs::create_dir_all(Path::new(&draft).parent().unwrap()).unwrap();
        fs::write(&draft, "words").unwrap();
        (shared, user, draft)
    }

    #[test]
    fn without_a_press_of_the_person_s_nothing_is_closed_or_deleted() {
        let (shared, user, draft) = person();
        let mut runner = run_that_asks(&shared, user.uid, NOTES, Started::Launched, &[]);
        let why = cleared(&shared, &user, NOTES, || Err("no press".into()));
        assert_eq!(why, Err("no press".into()));
        assert!(fs::exists(&draft).unwrap() && runs::is_running(&shared, user.uid, NOTES));
        runner.set_nonblocking(true).unwrap();
        assert!(runner.read(&mut [0]).is_err(), "it was told something");
        let other = cleared(&shared, &user, "org.example.other", || panic!("asked for a press"));
        assert_eq!(other, Err("org.example.other is not installed".into()));
    }

    #[test]
    fn an_app_is_closed_and_only_then_are_its_files_deleted() {
        let (shared, user, draft) = person();
        let runner = run_that_asks(&shared, user.uid, NOTES, Started::Launched, &[]);
        let there = draft.clone();
        let closes = std::thread::spawn(move || {
            let mut says = BufReader::new(runner);
            let told = Answer::read(&mut says).unwrap();
            // It saves as it closes.
            std::thread::sleep(std::time::Duration::from_millis(50));
            let was_there = fs::exists(&there).unwrap();
            fs::write(&there, "more words").unwrap();
            (told, was_there)
        });
        assert_eq!(
            cleared(&shared, &user, NOTES, || Ok(())),
            Ok(format!("cleared what {NOTES} keeps"))
        );
        assert_eq!(closes.join().unwrap(), (Some(Answer::Withdrawn(WHY.into())), true));
        assert!(!fs::exists(&draft).unwrap());
        assert!(!runs::is_running(&shared, user.uid, NOTES));
    }

    #[test]
    fn while_the_app_does_not_close_all_that_it_keeps_stays() {
        let (shared, user, draft) = person();
        let _runner = run_that_asks(&shared, user.uid, NOTES, Started::Launched, &[]);
        for _ in 0..2 {
            let why = cleared(&shared, &user, NOTES, || Ok(())).unwrap_err();
            assert!(why.contains("still runs"), "{why}");
            assert!(fs::exists(&draft).unwrap());
            assert!(runs::is_running(&shared, user.uid, NOTES), "it is followed on");
        }
    }

    #[test]
    fn an_app_that_bundled_does_not_follow_is_found_by_the_note_of_its_run() {
        let notes = format!("{}/runs", super::super::tests::state_folder());
        let notes = Path::new(&notes);
        fs::create_dir_all(notes).unwrap();
        assert_eq!(none_is_left(notes, 1000, NOTES, |_| true), Ok(()));
        let note = Note { uid: 1000, screen: None, how: Started::Launched, id: NOTES.into() };
        run_notes::write(notes, 640, &note).unwrap();
        let why = none_is_left(notes, 1000, NOTES, |process| process == 640).unwrap_err();
        assert!(why.contains("close it"), "{why}");
        assert_eq!(none_is_left(notes, 1000, NOTES, |_| false), Ok(()), "it ended");
        assert_eq!(none_is_left(notes, 1001, NOTES, |_| true), Ok(()));
        assert_eq!(none_is_left(notes, 1000, "org.example.other", |_| true), Ok(()));
    }
}
