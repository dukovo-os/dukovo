// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one notification that says what waits, from the app "Updates".
//!
//! updated(8) sends it under one key, so that it is replaced and never
//! stands twice, and only when what waits is not what it last told of:
//! that set is kept in [`FILE`], one item a line. Its buttons say what
//! the desktop does, which starts the tasks of the launcher `updates` as
//! the administrator; the desktop leaves them out for an account that is
//! not one.

use std::io::{self, Read};
use std::path::Path;

use notifications::{Action, Does, Send};

use super::last::keep_in;
use crate::notifyd;
use crate::util;

/// The key of the notification.
const KEY: &str = "updates";

/// The app that it names.
pub(super) const APP: &str = "Updates";

/// The set last told of, one item a line, 0644, replaced whole.
pub(super) const FILE: &str = "/system/state/sysupdate/updates-told";

/// What the line of [`FILE`] begins with while the notification says that
/// the computer updates tonight, before the time.
const TONIGHT: &str = "tonight ";

/// The most that is read of [`FILE`]: more than the lines of every app a
/// machine may have.
const FILE_MOST: u64 = 256 * 1024;

/// What a check found that waits for a person.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Waiting {
    /// The release or the firmware set: `Dukovo 1.6.1`.
    pub system: Option<String>,
    /// Whether it is staged, so that any restart starts it.
    pub staged: bool,
    /// The apps, each with the version on offer: `org.example.app 2.0`.
    pub apps: Vec<String>,
    /// Whether the downloads wait for a connection that is not metered.
    pub metered: bool,
    /// Whether the check could not look for the system's update, as it
    /// cannot offline: then nobody knows that the one told of is gone.
    pub system_unseen: bool,
    /// The same of the apps'.
    pub apps_unseen: bool,
}

impl Waiting {
    /// The set as [`FILE`] keeps it: the same for the same updates in
    /// any order.
    fn set(&self) -> String {
        let mut items: Vec<&str> =
            self.system.iter().chain(&self.apps).map(String::as_str).collect();
        items.sort_unstable();
        // Each ends its line.
        items.push("");
        items.join("\n")
    }

    /// With what the set `told` last has of a part that the check could not
    /// look at: offline, what waited still does, and is not told of again
    /// once the server is back.
    fn or_as_told(mut self, told: &str) -> Waiting {
        let id = |item: &str| item.split(' ').next().map(str::to_owned);
        for item in told.lines().filter(|item| !item.starts_with(TONIGHT)) {
            // An app's ID has a dot, and no name of the system's does.
            let is_app = id(item).is_some_and(|id| id.contains('.'));
            if is_app && self.apps_unseen {
                if !self.apps.iter().any(|app| id(app) == id(item)) {
                    self.apps.push(item.to_owned());
                }
            } else if !is_app && self.system_unseen && self.system.is_none() {
                self.system = Some(item.to_owned());
            }
        }
        self
    }
}

/// How many apps `count` is, in words.
fn apps_words(count: usize) -> String {
    if count == 1 { "1 app".into() } else { format!("{count} apps") }
}

fn action(id: &str, label: &str, does: Does) -> Action {
    Action { id: id.into(), label: label.into(), does: Some(does) }
}

/// The notification that says that `waiting` waits, or none when nothing
/// does.
fn ready(waiting: &Waiting) -> Option<Send> {
    let apps = waiting.apps.len();
    let (title, what) = match (&waiting.system, apps) {
        (None, 0) => return None,
        (Some(system), 0) => (format!("{system} is ready"), String::new()),
        (None, 1) => ("1 update is ready".to_owned(), "1 app. ".to_owned()),
        (None, _) => (format!("{apps} updates are ready"), format!("{}. ", apps_words(apps))),
        (Some(system), _) => (
            format!("{} updates are ready", apps + 1),
            format!("{system} and {}. ", apps_words(apps)),
        ),
    };
    let how = match &waiting.system {
        // Any restart installs what is staged, and nothing else.
        Some(_) if waiting.staged && apps == 0 => "It installs when you restart.".to_owned(),
        Some(system) if waiting.staged => format!("{system} installs when you restart."),
        _ if waiting.metered => {
            "This connection is metered, so nothing is downloaded until there is another one, or \
             you ask."
                .to_owned()
        }
        Some(_) => "A restart is needed.".to_owned(),
        None => "No restart is needed.".to_owned(),
    };
    let actions = if waiting.system.is_some() {
        vec![
            action("now", "Restart now", Does::UpdateNow),
            action("tonight", "Tonight", Does::UpdateTonight),
        ]
    } else {
        vec![action("now", "Update now", Does::UpdateNow)]
    };
    Some(notice(title, format!("{what}{how}"), actions))
}

/// The notification that says that the computer updates tonight and
/// restarts at `end`, a time of day.
fn tonight(end: &str) -> Send {
    let body = format!("It restarts at {end}. Save open work before then.");
    notice("Dukovo updates tonight".into(), body, Vec::new())
}

fn notice(title: String, body: String, actions: Vec<Action>) -> Send {
    Send { title, body, app: Some(APP.into()), key: Some(KEY.into()), actions, ..Send::default() }
}

/// What to do about the notification, given the set `told` last.
#[derive(Debug, PartialEq)]
enum Step {
    /// The same set waits, or nothing did and nothing does.
    Nothing,
    /// Nothing waits.
    Withdraw,
    /// Another set waits.
    Send(Box<Send>),
}

fn step(waiting: &Waiting, told: &str) -> Step {
    match ready(waiting) {
        _ if waiting.set() == told => Step::Nothing,
        None => Step::Withdraw,
        Some(send) => Step::Send(Box::new(send)),
    }
}

/// The set last told of; none when none was, or it does not read.
fn told() -> String {
    let mut text = String::new();
    let read =
        std::fs::File::open(FILE).and_then(|file| file.take(FILE_MOST).read_to_string(&mut text));
    if read.is_ok() { text } else { String::new() }
}

fn keep(set: &str) {
    if let Err(why) = keep_in(Path::new(FILE), set) {
        println!("updated: cannot write {FILE}: {}", util::strip_os_error(&why));
    }
}

/// Tells of `waiting`, unless it is what was told of last.
pub(super) fn tell(waiting: Waiting) {
    let told = told();
    let waiting = waiting.or_as_told(&told);
    let sent = match step(&waiting, &told) {
        Step::Nothing => return,
        Step::Withdraw => notifyd::withdraw(KEY),
        Step::Send(send) => notifyd::send_notice(*send),
    };
    match sent {
        Ok(()) => keep(&waiting.set()),
        // Not kept, so that the next check tells again.
        Err(why) => println!("updated: cannot tell of the updates: {}", why.message),
    }
}

/// Says that the computer updates tonight and restarts at `end`, in the
/// place of what waits, unless it says so already.
pub(super) fn tell_tonight(end: &str) {
    let set = format!("{TONIGHT}{end}\n");
    if told() == set {
        return;
    }
    match notifyd::send_notice(tonight(end)) {
        Ok(()) => keep(&set),
        Err(why) => println!("updated: cannot tell of tonight: {}", why.message),
    }
}

/// Takes the notification away: what it told of is done, or is off. The
/// next check tells of what waits then.
pub(super) fn withdraw() {
    if let Err(why) = notifyd::withdraw(KEY) {
        println!("updated: cannot withdraw a notification: {}", why.message);
    }
    match std::fs::remove_file(FILE) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => {
            println!("updated: cannot remove {FILE}: {}", util::strip_os_error(&why));
        }
        _ => {}
    }
}

/// Withdraws the notification at the start of updated when what it says
/// is over ([`is_over`]).
pub(super) fn started(running: &str, tonight_wanted: bool) {
    if is_over(&told(), running, tonight_wanted) {
        withdraw();
    }
}

/// Whether what `told` told of is over: the release `running` started, or
/// the restart it promised for tonight is wanted no more, as after one that
/// someone made before.
fn is_over(told: &str, running: &str, tonight_wanted: bool) -> bool {
    told.lines().any(|item| item == running || item.starts_with(TONIGHT) && !tonight_wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(system: Option<&str>, apps: &[&str]) -> Waiting {
        Waiting {
            system: system.map(str::to_owned),
            apps: apps.iter().map(|app| (*app).to_owned()).collect(),
            ..Waiting::default()
        }
    }

    fn does(send: &Send) -> Vec<(&str, Option<Does>)> {
        send.actions.iter().map(|a| (a.label.as_str(), a.does.clone())).collect()
    }

    #[test]
    fn an_update_that_restarts_offers_now_and_tonight() {
        let send = ready(&waiting(Some("Dukovo 1.6.1"), &[])).unwrap();
        assert_eq!(send.title, "Dukovo 1.6.1 is ready");
        assert_eq!(send.body, "A restart is needed.");
        assert_eq!((send.app.as_deref(), send.key.as_deref()), (Some("Updates"), Some("updates")));
        let both = [("Restart now", Some(Does::UpdateNow)), ("Tonight", Some(Does::UpdateTonight))];
        assert_eq!(does(&send), both);
        let send = ready(&waiting(Some("Dukovo 1.6.1"), &["a.b 1", "a.c 2"])).unwrap();
        assert_eq!(send.title, "3 updates are ready");
        assert_eq!(send.body, "Dukovo 1.6.1 and 2 apps. A restart is needed.");
        assert_eq!(does(&send), both);
    }

    #[test]
    fn apps_alone_offer_an_update_without_a_restart() {
        let send = ready(&waiting(None, &["a.b 1"])).unwrap();
        assert_eq!(send.title, "1 update is ready");
        assert_eq!(send.body, "1 app. No restart is needed.");
        assert_eq!(does(&send), [("Update now", Some(Does::UpdateNow))]);
        let send = ready(&waiting(None, &["a.b 1", "a.c 2"])).unwrap();
        assert_eq!(send.title, "2 updates are ready");
    }

    #[test]
    fn a_restart_is_said_to_install_only_what_is_staged() {
        let metered = Waiting { metered: true, ..waiting(Some("Dukovo 1.6.1"), &[]) };
        assert!(ready(&metered).unwrap().body.starts_with("This connection is metered"));
        // What is staged is downloaded.
        let staged = Waiting { staged: true, ..metered };
        assert_eq!(ready(&staged).unwrap().body, "It installs when you restart.");
        let with_app = Waiting { apps: vec!["a.b 1".into()], ..staged };
        let body = ready(&with_app).unwrap().body;
        assert_eq!(body, "Dukovo 1.6.1 and 1 app. Dukovo 1.6.1 installs when you restart.");
    }

    #[test]
    fn a_check_made_offline_changes_nothing_that_was_told() {
        let told = waiting(Some("Dukovo 1.6.1"), &["a.b 1", "a.c 2"]).set();
        let offline = Waiting { system_unseen: true, apps_unseen: true, ..Waiting::default() };
        assert_eq!(step(&offline.clone().or_as_told(&told), &told), Step::Nothing);
        // An app that a catalog of this network offers is told of beside it.
        let newer = Waiting { apps: vec!["a.c 3".into()], ..offline.clone() }.or_as_told(&told);
        assert_eq!(newer.system.as_deref(), Some("Dukovo 1.6.1"));
        assert_eq!(newer.apps, ["a.c 3", "a.b 1"]);
        // What was looked at and is not there is gone.
        let seen = Waiting { apps_unseen: false, ..offline.clone() }.or_as_told(&told);
        assert!(seen.apps.is_empty() && seen.system.is_some());
        assert_eq!(offline.or_as_told("tonight 03:00\n").set(), "");
    }

    #[test]
    fn a_restart_before_tonight_takes_the_promise_of_tonight_away() {
        assert!(is_over("tonight 03:00\n", "Dukovo 1.6.0", false));
        // updated alone started again: the restart still comes.
        assert!(!is_over("tonight 03:00\n", "Dukovo 1.6.0", true));
        assert!(is_over("Dukovo 1.6.1\na.b 1\n", "Dukovo 1.6.1", false));
        assert!(!is_over("Dukovo 1.6.1\n", "Dukovo 1.6.0", false));
    }

    #[test]
    fn the_same_set_is_told_of_once_and_an_empty_one_withdraws() {
        let both = waiting(Some("Dukovo 1.6.1"), &["a.b 1", "a.c 2"]);
        assert!(matches!(step(&both, ""), Step::Send(_)));
        assert_eq!(step(&both, &both.set()), Step::Nothing);
        let turned = waiting(Some("Dukovo 1.6.1"), &["a.c 2", "a.b 1"]);
        assert_eq!(step(&turned, &both.set()), Step::Nothing);
        let other = waiting(Some("Dukovo 1.6.2"), &["a.b 1", "a.c 2"]);
        assert!(matches!(step(&other, &both.set()), Step::Send(_)));
        assert_eq!(step(&Waiting::default(), &both.set()), Step::Withdraw);
        assert_eq!(step(&Waiting::default(), ""), Step::Nothing);
    }

    #[test]
    fn tonight_says_when_work_must_be_saved_and_has_no_button() {
        let send = tonight("03:00");
        assert_eq!(send.title, "Dukovo updates tonight");
        assert_eq!(send.body, "It restarts at 03:00. Save open work before then.");
        assert!(send.actions.is_empty());
        assert_eq!(send.key.as_deref(), Some("updates"));
    }
}
