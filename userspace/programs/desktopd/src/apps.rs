// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every app the desktop's menus can show: the bundles' launchers, which
//! bundled(8) lists, and the system's own files (launchers(5)), in one list
//! in the order of "All apps".
//!
//! [`Follow`] hands on bundled's list each time it changes, and
//! [`changes`] says what differs between two joined lists. When apps are
//! missing from a menu, `log` shows why bundled passed over a bundle, and
//! `log` of the desktop why it lost bundled.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use launchers::own::Own;
use launchers::{Launcher, System, id_in, mark_of};

use crate::text::Language;

/// Where bundled answers.
pub const SOCKET: &str = "/system/live/bundled/socket";

/// The longest wait before the follower connects again, in seconds.
const WAIT_MOST_S: u64 = 30;

/// An app the menus can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// What menus show of it. Its name has its publisher's behind it where
    /// another app has the same.
    pub launcher: Launcher,
    /// Whether it is one of the system's own and not a bundle's.
    pub systems: bool,
    /// What it starts, if it is one of the person's own launchers.
    pub own: Option<Own>,
}

impl App {
    /// Whether an administrator may start it as one, which nothing of a
    /// bundle's is.
    #[must_use]
    pub fn elevates(&self) -> bool {
        self.systems || self.own.is_some()
    }

    /// Whether it runs from its developer's folder, which its ID says and
    /// not the app.
    #[must_use]
    pub fn is_developed(&self) -> bool {
        !self.elevates() && launchers::is_developed(&self.launcher.id)
    }
}

/// The apps, in the order of "All apps".
#[derive(Clone, Debug, Default)]
pub struct Apps {
    apps: Vec<App>,
    by_id: HashMap<String, usize>,
}

impl Apps {
    /// Joins bundled's list, the system's files and the person's `own`
    /// launchers, sorted by name in `language` and then by ID. A bundle's
    /// launcher has its bundle in its ID, so one without is passed over: it
    /// cannot take the place of an app of the system's. Of two launchers with
    /// one ID the first counts. A bundle's that is called as another app is
    /// shows with its publisher, or with the app that added it, and one that
    /// runs from its developer's folder
    /// with [`mark_of`], so that nobody takes it for the other.
    #[must_use]
    pub fn join(bundles: &[Launcher], system: &[System], own: &[Own], language: &Language) -> Apps {
        let app = |launcher: Launcher, systems| App { launcher, systems, own: None };
        let system = system.iter().map(|s| app(s.launcher.clone(), true));
        let bundles = bundles.iter().filter(|l| l.id.contains('/')).map(|l| app(l.clone(), false));
        let own = own.iter().map(|o| App { own: Some(o.clone()), ..app(o.launcher(), false) });
        let mut seen = HashSet::new();
        // The person's own come before a bundle that takes the ID of one.
        let all = system.chain(own).chain(bundles);
        let mut apps: Vec<App> = all.filter(|app| seen.insert(app.launcher.id.clone())).collect();
        for app in apps.iter_mut().filter(|app| app.is_developed()) {
            app.launcher.name += mark_of(&app.launcher.id);
        }
        // An app chooses the name of what it adds, and could call it as the
        // app of somebody else.
        let adders: HashMap<String, String> = apps
            .iter()
            .filter(|app| app.launcher.added)
            .filter_map(|app| Some((app.launcher.id.clone(), adder(&apps, app)?)))
            .collect();
        let mut called: HashMap<String, u32> = HashMap::new();
        for app in &apps {
            *called.entry(language.plain(&app.launcher.name)).or_default() += 1;
        }
        for app in apps.iter_mut().filter(|app| !app.elevates()) {
            let launcher = &mut app.launcher;
            if called.get(&language.plain(&launcher.name)).is_some_and(|&n| n > 1) {
                let whose = adders.get(&launcher.id).unwrap_or(&launcher.publisher);
                launcher.name = format!("{} ({whose})", launcher.name);
            }
        }
        let mut apps: Vec<(Vec<u8>, App)> =
            apps.into_iter().map(|app| (language.sort_key(&app.launcher.name), app)).collect();
        apps.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.launcher.id.cmp(&b.1.launcher.id)));
        let apps: Vec<App> = apps.into_iter().map(|(_, app)| app).collect();
        let by_id =
            apps.iter().enumerate().map(|(at, app)| (app.launcher.id.clone(), at)).collect();
        Apps { apps, by_id }
    }

    /// The app with the ID `id`, listed or not.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&App> {
        self.by_id.get(id).map(|&at| &self.apps[at])
    }

    /// What people call the app that added `app`, if one did.
    #[must_use]
    pub fn adder(&self, app: &App) -> Option<String> {
        adder(&self.apps, app)
    }

    /// The ID of the app that `said` is the settings' name of
    /// ([`Launcher::said_id`]); none for what was said of an app that is not
    /// here, also where another maker's has its ID now (ADR 1291).
    #[must_use]
    pub fn id_of(&self, said: &str) -> Option<&str> {
        let launcher = &self.get(&id_in(said))?.launcher;
        (launcher.said_id() == said).then_some(&*launcher.id)
    }

    /// Every app, in order, those no menu lists included.
    pub fn all(&self) -> impl Iterator<Item = &App> {
        self.apps.iter()
    }

    /// The apps of "All apps", in its order.
    pub fn listed(&self) -> impl Iterator<Item = &App> {
        self.apps.iter().filter(|app| app.launcher.listed)
    }
}

/// What people call the app of `apps` that added `app`, if one did.
fn adder(apps: &[App], app: &App) -> Option<String> {
    let all = apps.iter().map(|app| &app.launcher);
    launchers::added::adder(all, &app.launcher).map(|by| by.name.clone())
}

/// What differs between two lists, by ID, each in the order of its list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The apps only the new list has.
    pub came: Vec<String>,
    /// The apps only the old list has.
    pub went: Vec<String>,
    /// The apps of another version than before, or of another build in
    /// their developer's folder.
    pub updated: Vec<String>,
}

/// What `new` has that `old` had not, and the other way round.
#[must_use]
pub fn changes(old: &Apps, new: &Apps) -> Changes {
    let only_in = |these: &Apps, those: &Apps| {
        these
            .all()
            .map(|app| &app.launcher.id)
            .filter(|id| those.get(id).is_none())
            .cloned()
            .collect()
    };
    let updated = new
        .all()
        .filter(|app| {
            let now = &app.launcher;
            old.get(&now.id).map(|before| &before.launcher).is_some_and(|before| {
                before.version != now.version || before.developed != now.developed
            })
        })
        .map(|app| app.launcher.id.clone())
        .collect();
    Changes { came: only_in(new, old), went: only_in(old, new), updated }
}

/// What the follower's thread and its owner share.
#[derive(Debug, Default)]
struct Link {
    /// Whether the follower is to end.
    stop: bool,
    /// The connection in use, to end a read that waits on it.
    stream: Option<UnixStream>,
}

#[derive(Debug, Default)]
struct Shared {
    link: Mutex<Link>,
    stopped: Condvar,
}

impl Shared {
    fn link(&self) -> MutexGuard<'_, Link> {
        self.link.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A thread that follows bundled's list of launchers. Dropping it ends it.
#[derive(Debug)]
pub struct Follow {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// How long to wait before connecting again after `tries` connections that
/// gave no list: 1, 2, 4, 8, 16 and then 30 seconds.
fn wait_after(tries: u32) -> Duration {
    Duration::from_secs(1_u64.checked_shl(tries).map_or(WAIT_MOST_S, |s| s.min(WAIT_MOST_S)))
}

impl Follow {
    /// Follows the launchers of the account `uid` at `socket`, which is
    /// [`SOCKET`] but in tests. `heard` gets each whole list, or why the
    /// connection was lost, on the follower's thread; it must not block.
    ///
    /// # Errors
    ///
    /// When no thread can be made.
    pub fn start(
        socket: PathBuf,
        uid: u32,
        mut heard: impl FnMut(Result<Vec<Launcher>, String>) + Send + 'static,
    ) -> io::Result<Follow> {
        let shared = Arc::new(Shared::default());
        let theirs = Arc::clone(&shared);
        let thread = thread::Builder::new().name("launchers".into()).spawn(move || {
            let mut tries = 0;
            loop {
                let why = match follow(&theirs, &socket, uid, &mut |list| {
                    tries = 0;
                    heard(Ok(list));
                }) {
                    Ok(()) => "bundled closed the connection".to_string(),
                    Err(why) => why.to_string(),
                };
                if theirs.link().stop {
                    return;
                }
                heard(Err(format!("{}: {why}", socket.display())));
                let link = theirs.link();
                let waited =
                    theirs.stopped.wait_timeout_while(link, wait_after(tries), |link| !link.stop);
                if waited.unwrap_or_else(PoisonError::into_inner).0.stop {
                    return;
                }
                tries = tries.saturating_add(1);
            }
        })?;
        Ok(Follow { shared, thread: Some(thread) })
    }
}

/// Reads lists from one connection until it ends.
fn follow(
    shared: &Shared,
    socket: &Path,
    uid: u32,
    heard: &mut impl FnMut(Vec<Launcher>),
) -> io::Result<()> {
    let stream = UnixStream::connect(socket)?;
    {
        let mut link = shared.link();
        if link.stop {
            return Ok(());
        }
        link.stream = Some(stream.try_clone()?);
    }
    (&stream).write_all(launchers::request(uid, true).as_bytes())?;
    let mut input = BufReader::new(stream);
    while let Some(list) = launchers::read(&mut input)? {
        heard(list);
    }
    Ok(())
}

impl Drop for Follow {
    fn drop(&mut self) {
        {
            let mut link = self.shared.link();
            link.stop = true;
            if let Some(stream) = &link.stream {
                // A connection that is closed already needs no shutdown.
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        self.shared.stopped.notify_all();
        if let Some(thread) = self.thread.take() {
            // A thread that panicked has said so.
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::BufRead;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    use super::*;

    fn launcher(id: &str, name: &str, version: &str) -> Launcher {
        Launcher {
            id: id.into(),
            name: name.into(),
            listed: true,
            version: version.into(),
            ..Launcher::default()
        }
    }

    fn system(id: &str, name: &str) -> System {
        System {
            launcher: launcher(id, name, ""),
            program: "/system/commands/log".into(),
            arguments: vec!["-f".into()],
            task_arguments: std::collections::BTreeMap::new(),
            pages: Vec::new(),
            links: None,
            app: None,
            starts: true,
            administrator: Vec::new(),
        }
    }

    fn joined(bundles: &[Launcher], system: &[System]) -> Apps {
        Apps::join(bundles, system, &[], &Language::new("de"))
    }

    #[test]
    fn the_persons_own_launchers_keep_the_names_and_the_ids_they_have() {
        let command =
            launchers::run::Command { words: vec!["./b.sh".into()], ..Default::default() };
        let mut own = Own { file: "b".into(), name: "Zed".into(), command, ..Own::default() };
        own.icon = "backup".into();
        // A bundle cannot take the ID of one, and is the one of two with a
        // name that says whose it is.
        let bundles = [
            Launcher { publisher: "Eve".into(), ..launcher("own/b", "Other", "1") },
            Launcher { publisher: "Zed Industries".into(), ..launcher("a.b/zed", "Zed", "1") },
        ];
        let system = [system("logs", "Logs")];
        let apps = Apps::join(&bundles, &system, &[own.clone()], &Language::new("en"));
        assert_eq!(ids(&apps), ["logs", "own/b", "a.b/zed"]);
        let of = |id: &str| apps.get(id).unwrap();
        assert_eq!(of("own/b").own.as_ref(), Some(&own));
        assert_eq!(of("own/b").launcher.name, "Zed");
        assert_eq!(of("a.b/zed").launcher.name, "Zed (Zed Industries)");
        assert_eq!(["logs", "own/b", "a.b/zed"].map(|id| of(id).elevates()), [true, true, false]);
    }

    fn ids(apps: &Apps) -> Vec<&str> {
        apps.all().map(|app| app.launcher.id.as_str()).collect()
    }

    #[test]
    fn an_app_that_runs_from_a_folder_says_so_behind_its_name() {
        let of = |id: &str, name: &str| Launcher {
            publisher: "Dana's folder".into(),
            ..launcher(id, name, "1")
        };
        let bundles = [
            of("org.a.notes/main", "Notes"),
            of("org.a.notes.dev/main", "Notes"),
            of("org.b.board.dev/main", "Board"),
            of("org.c.board.dev/main", "Board"),
            of("org.a.notes.dev-package/main", "Notes"),
        ];
        let apps = joined(&bundles, &[system("x.dev", "Logs")]);
        for (id, name, developed) in [
            ("org.a.notes/main", "Notes", false),
            ("org.a.notes.dev/main", "Notes (developing)", true),
            ("org.b.board.dev/main", "Board (developing) (Dana's folder)", true),
            ("org.a.notes.dev-package/main", "Notes (package)", true),
            ("x.dev", "Logs", false),
        ] {
            let app = apps.get(id).unwrap();
            assert_eq!((app.launcher.name.as_str(), app.is_developed()), (name, developed));
        }
    }

    #[test]
    fn both_lists_join_in_the_order_of_the_language_with_ties_by_id() {
        let bundles = [
            launcher("org.b.zoo/main", "Zoo", "1"),
            launcher("org.b.air/main", "Ärger", "1"),
            launcher("org.z.same/main", "Same", "1"),
            launcher("org.a.same/main", "Same", "1"),
        ];
        let apps = joined(&bundles, &[system("logs", "Logs")]);
        assert_eq!(
            ids(&apps),
            ["org.b.air/main", "logs", "org.a.same/main", "org.z.same/main", "org.b.zoo/main"]
        );
        assert!(apps.get("logs").unwrap().systems);
        assert!(!apps.get("org.b.zoo/main").unwrap().systems);
        assert!(apps.get("org.b.none/main").is_none());
    }

    #[test]
    fn what_an_app_added_shows_which_did_where_it_is_called_as_another() {
        let of = |id: &str, name: &str, added| Launcher {
            publisher: "Example".into(),
            added,
            ..launcher(id, name, "1")
        };
        let hidden = Launcher { listed: false, ..of("a.web/check", "Check", false) };
        let all = [
            of("a.web/maps", "Maps", true),
            of("a.web/settings", "Settings", true),
            hidden,
            of("a.web/main", "Browser", false),
            of("b.maps/main", "Maps", false),
        ];
        let system = [system("settings", "Settings")];
        let apps = joined(&all, &system);
        let name = |id: &str| apps.get(id).unwrap().launcher.name.clone();
        assert_eq!(name("a.web/maps"), "Maps (Browser)");
        assert_eq!(name("b.maps/main"), "Maps (Example)");
        assert_eq!(name("a.web/settings"), "Settings (Browser)");
        assert_eq!(apps.adder(apps.get("a.web/maps").unwrap()), Some("Browser".into()));
        assert_eq!(apps.adder(apps.get("a.web/main").unwrap()), None);
    }

    #[test]
    fn a_bundles_app_that_is_called_as_another_shows_whose_it_is() {
        let of = |id: &str, name: &str, publisher: &str| Launcher {
            publisher: publisher.into(),
            ..launcher(id, name, "1")
        };
        let bundles = [
            of("org.evil.t/main", " TÉRMINAL", "Evil"),
            of("org.a.notes/main", "Notes", "Ada"),
            of("org.b.notes/main", "Notes", "Ben"),
            of("org.c.mail/main", "Mail", "Cy"),
        ];
        let apps = joined(&bundles, &[system("terminal", "Terminal")]);
        for (id, name) in [
            ("terminal", "Terminal"),
            ("org.evil.t/main", " TÉRMINAL (Evil)"),
            ("org.a.notes/main", "Notes (Ada)"),
            ("org.b.notes/main", "Notes (Ben)"),
            ("org.c.mail/main", "Mail"),
        ] {
            assert_eq!(apps.get(id).unwrap().launcher.name, name);
        }
    }

    #[test]
    fn a_bundles_launcher_never_takes_a_systems_bare_id() {
        let apps = joined(&[launcher("logs", "Not the log", "1")], &[system("logs", "Logs")]);
        assert_eq!(ids(&apps), ["logs"]);
        assert_eq!(apps.get("logs").unwrap().launcher.name, "Logs");
        assert!(ids(&joined(&[launcher("terminal", "Terminal", "1")], &[])).is_empty());
    }

    #[test]
    fn an_unlisted_app_is_found_by_its_id_and_not_listed() {
        let mut hidden = system("disks", "Disks");
        hidden.launcher.listed = false;
        let apps = joined(&[], &[hidden]);
        assert_eq!((apps.listed().count(), apps.get("disks").is_some()), (0, true));
    }

    #[test]
    fn changes_say_what_came_went_and_was_updated() {
        let old = joined(&[launcher("a/x", "A", "1"), launcher("b/x", "B", "1")], &[]);
        let new = joined(&[launcher("b/x", "B", "2"), launcher("c/x", "C", "1")], &[]);
        let changes = changes(&old, &new);
        assert_eq!(
            changes,
            Changes {
                came: vec!["c/x".into()],
                went: vec!["a/x".into()],
                updated: vec!["b/x".into()]
            }
        );
    }

    #[test]
    fn the_waits_double_up_to_half_a_minute() {
        let waits: Vec<u64> = (0..8).map(|n| wait_after(n).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(wait_after(u32::MAX).as_secs(), 30);
    }

    #[test]
    fn the_follower_hands_on_each_list_and_connects_again() {
        let folder = crate::scratch::folder("follow");
        let socket = folder.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = thread::spawn(move || {
            for name in ["One", "Two"] {
                let (stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                assert_eq!(request, "launchers\t7\tfollow\n");
                let list = [launcher("org.example.a/main", name, "1")];
                (&stream).write_all(&launchers::write(&list)).unwrap();
            }
            // Held open, so that the follower waits in its read.
            listener.accept().unwrap()
        });
        let (sender, heard) = mpsc::channel();
        let follow = Follow::start(socket.clone(), 7, move |list| {
            // The test has ended when nothing receives.
            let _ = sender.send(list);
        })
        .unwrap();
        let next = || heard.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(next().unwrap()[0].name, "One");
        assert!(next().unwrap_err().contains("closed"));
        assert_eq!(next().unwrap()[0].name, "Two");
        assert!(next().unwrap_err().contains("closed"));
        let held = server.join().unwrap();
        drop(follow);
        drop(held);
        fs::remove_dir_all(folder).unwrap();
    }
}
