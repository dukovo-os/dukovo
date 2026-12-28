// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that were opened or saved lately, whichever program it was: what
//! Atlas shows in Recent, and the Super menu and the taskbar in their lists.
//!
//! The list stays on this computer, and there is none for a person who turned
//! it off (`super_menu.show_recent` in desktop.json(5)).

use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use file_work::apps::Recent;
use file_work::plan::Moment;

use crate::kept::Changed;

/// How long a file is in the list after it was used last, in seconds.
const KEPT_FOR: i64 = 30 * 24 * 60 * 60;

/// How many files are in the list at the most.
const RECENT_MAX: usize = 1_000;

/// The list. Every thread of docd that needs it has it.
#[derive(Clone, Debug)]
pub struct Recents {
    /// The last used first.
    files: Arc<Mutex<Vec<Recent>>>,
    /// The system's settings of the desktop, and the person's own.
    settings: Arc<(PathBuf, PathBuf)>,
    /// Told when the list is to be written down.
    changed: Sender<Changed>,
}

impl Recents {
    /// The list that was written `down`. `changed` hears when it is to be
    /// written down again.
    #[must_use]
    pub fn new(
        down: Vec<Recent>,
        settings: (PathBuf, PathBuf),
        changed: Sender<Changed>,
    ) -> Recents {
        Recents { files: Arc::new(Mutex::new(down)), settings: Arc::new(settings), changed }
    }

    fn files(&self) -> MutexGuard<'_, Vec<Recent>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_on(&self) -> bool {
        // The programs that show the settings say what is wrong in them.
        let (system, own) = &*self.settings;
        settings_file::desktop::Desktop::read(system, Some(own)).0.super_menu.show_recent
    }

    /// The list as it is to be written down.
    #[must_use]
    pub fn to_write(&self) -> Vec<Recent> {
        self.files().clone()
    }

    /// Takes that `app`, or a program outside a sandbox, opened or saved the
    /// files at `places` at `now`.
    pub fn used(&self, places: &[String], app: Option<&str>, now: Moment) {
        if places.is_empty() || !self.is_on() {
            return;
        }
        let mut files = self.files();
        for place in places {
            let known = files.iter().position(|recent| recent.path == *place);
            let times = known.map_or(0, |at| files.remove(at).times);
            let app = app.map(str::to_owned);
            files.push(Recent { path: place.clone(), at: now, times: times + 1, app });
        }
        files.retain(|recent| recent.at.0 > now.0 - KEPT_FOR);
        files.sort_by_key(|recent| Reverse(recent.at));
        files.truncate(RECENT_MAX);
        drop(files);
        self.changed();
    }

    /// The files used at `now` or in the thirty days before, or `since` then.
    #[must_use]
    pub fn since(&self, since: Option<Moment>, now: Moment) -> Vec<Recent> {
        if !self.is_on() {
            // Whoever turned it off wants none to be known.
            self.forget(&[]);
            return Vec::new();
        }
        let since = since.unwrap_or_default().max(Moment(now.0 - KEPT_FOR, now.1));
        let files = self.files();
        files.iter().take_while(|recent| recent.at >= since).cloned().collect()
    }

    /// Takes that the file at `from` is at `to` now.
    pub fn follow(&self, from: &str, to: &str) {
        let mut files = self.files();
        if !files.iter().any(|recent| recent.path == from) {
            return;
        }
        files.retain(|recent| recent.path != to);
        for recent in files.iter_mut().filter(|recent| recent.path == from) {
            to.clone_into(&mut recent.path);
        }
        drop(files);
        self.changed();
    }

    /// Takes the files at `places` off the list, or all if there are none.
    pub fn forget(&self, places: &[String]) {
        let mut files = self.files();
        let before = files.len();
        files.retain(|recent| !places.is_empty() && !places.contains(&recent.path));
        let is_other = files.len() != before;
        drop(files);
        if is_other {
            self.changed();
        }
    }

    fn changed(&self) {
        // Nobody writes any more once docd ends.
        let _ = self.changed.send(Changed::Recent);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::channel;

    use file_work::plan::Moment;

    use super::{KEPT_FOR, RECENT_MAX, Recents};
    use crate::kept::tests::Folder;

    fn paths(recents: &Recents, since: Option<Moment>, now: i64) -> Vec<String> {
        recents.since(since, Moment(now, 0)).into_iter().map(|recent| recent.path).collect()
    }

    #[test]
    fn the_last_used_come_first_and_the_old_go() {
        let folder = Folder::new("recent");
        let (changed, hears) = channel();
        let own = folder.0.join("desktop.json");
        let recents = Recents::new(Vec::new(), (folder.0.join("none"), own.clone()), changed);
        let used = |place: &str, at: i64| {
            recents.used(&[place.to_owned()], Some("org.one"), Moment(at, 0));
        };
        used("/a", 1);
        used("/b", 2);
        used("/a", 3);
        let list = recents.since(None, Moment(3, 0));
        assert_eq!((list[0].path.as_str(), list[0].times), ("/a", 2));
        assert_eq!(list[1].app.as_deref(), Some("org.one"));
        assert_eq!(paths(&recents, Some(Moment(3, 0)), 3), ["/a"]);
        assert_eq!(paths(&recents, None, KEPT_FOR + 2), ["/a", "/b"]);
        assert_eq!(paths(&recents, None, KEPT_FOR + 3), ["/a"]);
        used("/c", KEPT_FOR + 3);
        assert_eq!(recents.to_write().len(), 1);
        recents.follow("/c", "/e");
        recents.follow("/c", "/f");
        assert_eq!(paths(&recents, None, KEPT_FOR + 3), ["/e"]);
        recents.forget(&["/e".into()]);
        assert!(recents.to_write().is_empty());
        assert_eq!(hears.try_iter().count(), 6);

        let many: Vec<String> = (0..RECENT_MAX + 3).map(|number| format!("/{number}")).collect();
        recents.used(&many, None, Moment(9, 0));
        assert_eq!(recents.to_write().len(), RECENT_MAX);
        // Once it is turned off, nothing is known any more.
        fs::write(&own, r#"{"super_menu": {"show_recent": false}}"#).unwrap();
        used("/d", 9);
        assert!(paths(&recents, None, 9).is_empty() && recents.to_write().is_empty());
        fs::write(&own, "{}").unwrap();
        assert!(paths(&recents, None, 9).is_empty());
    }
}
