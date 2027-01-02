// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The launchers bundled gives the desktop (launchers(5), ADR 1203): the
//! list of a person's and everyone's, the same list again each time it
//! changes for a connection that follows it, and a launcher's icon from
//! its sealed bundle. The apps a person runs from their developer's folders
//! (ADR 1244) are among them, as long as the folder holds one that may run,
//! and so are the launchers that their apps added ([`super::added`]).
//!
//! A follower has a thread of its own, which does all its writing, so a
//! reader that is slow holds up no install: whoever changes something only
//! wakes the thread ([`changed`]).

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use launchers::{Developed, Launcher, Task};
use manifest::bundle::Manifest;
use sysapi::deadline::Deadline;
use sysapi::poll::{self, PollFd};
use sysapi::watch::{Changed, Watch};

use super::{
    REQUEST_TIME, Shared, bundle_folder, develop, installed_for, installed_manifest, newer_listed,
    open_place, stopped_refusal,
};
use crate::bundles::folder::{Dir, fd_stat};
use crate::bundles::protocol::Answer;
use crate::bundles::registry::{Installed, Place};
use crate::bundles::{developed, names};

/// The most connections that follow one thing for one account: its launchers
/// for the window server and the desktop of each of a few sessions, and the
/// apps' pages for a few windows of Settings.
const FOLLOWERS_OF_ONE_MAX: usize = 8;

/// The most that follow one thing at all, each with a thread of its own:
/// eight people at the most each may have.
const FOLLOWERS_MAX: usize = 64;

/// How long the first list waits for the folders of the apps in the making,
/// which a computer elsewhere may hold that does not answer.
const FOLDERS_WITHIN: Duration = Duration::from_secs(3);

/// What a connection follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Follows {
    /// The launchers of the account.
    Launchers,
    /// An app's page in Settings.
    Page,
    /// What the apps may do, for the page of the permissions.
    Permissions,
}

/// How long after what a [`Stirs`] told of the next look at it is, for one
/// that a program stirs all the time, and how long a look is good for where
/// nothing can be watched.
const LOOKS_AGAIN: Duration = Duration::from_secs(1);
const LOOKS_BLINDLY: Duration = Duration::from_secs(3);

/// The files that a list is made of beside what bundled itself changes: a
/// watch on their folder, and what they are called in it.
pub(super) struct Stirs {
    pub(super) watch: Watch,
    pub(super) names: Vec<String>,
}

impl Stirs {
    /// Whether one of the files is another. What else the folder holds may
    /// change as it likes.
    fn stirred(&self) -> bool {
        let is_its = |changed: &Changed| match changed {
            Changed::Of(_, Some(name)) => self.names.iter().any(|its| **its == **name),
            Changed::Of(_, None) | Changed::Written(_) | Changed::Ended(_) | Changed::Any => true,
        };
        self.watch.changes().map_or(true, |changes| changes.iter().any(is_its))
    }
}

/// A connection that follows something of an account.
pub(super) struct Follower {
    uid: u32,
    what: Follows,
    /// Written to have its thread look again.
    wake: UnixStream,
}

/// What a follower's thread runs with.
pub(super) struct Following {
    follower: Arc<Follower>,
    woken: UnixStream,
    stream: UnixStream,
}

/// Whether `asker` may have the launchers of the account `uid`: their own,
/// as `list` answers, and root anyone's.
fn may_ask(asker: u32, uid: u32) -> Result<(), String> {
    if asker == uid || asker == 0 {
        Ok(())
    } else {
        Err("another person's launchers are theirs: ask for your own".into())
    }
}

/// Adds a follower of `what` of `uid`, within the bounds, and gives what wakes
/// it.
fn keep(
    followers: &mut Vec<Arc<Follower>>,
    uid: u32,
    what: Follows,
) -> Result<(Arc<Follower>, UnixStream), String> {
    let alike = || followers.iter().filter(|f| f.what == what);
    let theirs = alike().filter(|f| f.uid == uid).count();
    if theirs >= FOLLOWERS_OF_ONE_MAX || alike().count() >= FOLLOWERS_MAX {
        return Err("too many connections follow the same: close one first".into());
    }
    let (wake, woken) = UnixStream::pair().map_err(|e| format!("{e}"))?;
    wake.set_nonblocking(true).map_err(|e| format!("{e}"))?;
    woken.set_nonblocking(true).map_err(|e| format!("{e}"))?;
    let follower = Arc::new(Follower { uid, what, wake });
    followers.push(Arc::clone(&follower));
    Ok((follower, woken))
}

/// `launchers UID follow`: keeps the connection `stream`, to be run once
/// it no longer holds a request's place.
///
/// # Errors
///
/// When `asker` may not ask, and when too many follow already.
pub(super) fn follow(
    shared: &Shared,
    asker: u32,
    uid: u32,
    stream: &UnixStream,
) -> Result<Following, String> {
    may_ask(asker, uid)?;
    follows(shared, uid, Follows::Launchers, stream)
}

/// Keeps the connection `stream`, which may follow `what` of `uid`.
///
/// # Errors
///
/// When too many follow already.
pub(super) fn follows(
    shared: &Shared,
    uid: u32,
    what: Follows,
    stream: &UnixStream,
) -> Result<Following, String> {
    let stream = stream.try_clone().map_err(|e| format!("{e}"))?;
    let (follower, woken) = keep(&mut followers(shared), uid, what)?;
    Ok(Following { follower, woken, stream })
}

fn followers(shared: &Shared) -> std::sync::MutexGuard<'_, Vec<Arc<Follower>>> {
    shared.followers.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Following {
    /// Sends the list, and again each time it changes, until the reader
    /// closes its side, says anything more, or takes a list too slowly. The
    /// installed apps show without those in the making if the folders of
    /// these are not read in time.
    pub(super) fn run(self, shared: &Arc<Shared>) {
        let uid = self.follower.uid;
        let reading = Arc::clone(shared);
        let read = move || drop(develop::with_manifests(&reading, uid));
        if !done_within(FOLDERS_WITHIN, read) {
            let list = launchers::write(&with_developed(shared, uid, &[]));
            // The next list finds a reader that is gone.
            let _ = send(&self.stream, &list, &[]);
        }
        send_changes(&self.stream, &self.woken, || launchers::write(&collect(shared, uid)));
        self.ends(shared);
    }

    /// As [`Following::run`], for what `now` gives, with the files that it is
    /// made of, or none where these cannot be watched.
    pub(super) fn run_with(self, shared: &Shared, now: impl FnMut() -> (Vec<u8>, Option<Stirs>)) {
        send_as_stirred(&self.stream, &self.woken, now);
        self.ends(shared);
    }

    fn ends(self, shared: &Shared) {
        followers(shared).retain(|other| !Arc::ptr_eq(other, &self.follower));
    }
}

#[cfg(test)]
impl Following {
    /// Whether something changed since this was asked last.
    pub(super) fn is_woken(&self) -> bool {
        let mut taken = [0u8; 64];
        matches!((&self.woken).read(&mut taken), Ok(read) if read > 0)
    }
}

/// Whether `work` is done in `most`. If not, it goes on by itself.
fn done_within(most: Duration, work: impl FnOnce() + Send + 'static) -> bool {
    let (works, done) = std::sync::mpsc::channel::<()>();
    let started = std::thread::Builder::new().name("folders".into()).spawn(move || {
        work();
        drop(works);
    });
    // The other end closes once it is done, which is an error of its own.
    started.is_err() || done.recv_timeout(most) != Err(RecvTimeoutError::Timeout)
}

/// Writes what `list` gives on `stream`, and again after each wake that
/// finds it different, until the connection is done with.
fn send_changes(stream: &UnixStream, woken: &UnixStream, mut list: impl FnMut() -> Vec<u8>) {
    let mut sent = Vec::new();
    loop {
        let now = list();
        if now != sent {
            if send(stream, &now, &[]).is_err() {
                return;
            }
            sent = now;
        }
        let mut fds =
            [PollFd::new(stream.as_fd(), libc::POLLIN), PollFd::new(woken.as_fd(), libc::POLLIN)];
        match poll::poll(&mut fds, None) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
        // A follower has nothing more to say.
        if fds[0].revents() != 0 {
            return;
        }
        // Every wake that came is answered by the one look that follows.
        let mut taken = [0u8; 64];
        while matches!((&*woken).read(&mut taken), Ok(read) if read > 0) {}
    }
}

/// Writes what `now` gives on `stream`, and again after each wake and each
/// change of its files that finds it different, until the connection is done
/// with. A program that writes its files all the time has them looked at once
/// a second.
fn send_as_stirred(
    stream: &UnixStream,
    woken: &UnixStream,
    mut now: impl FnMut() -> (Vec<u8>, Option<Stirs>),
) {
    let mut sent = Vec::new();
    loop {
        let looked = Instant::now();
        let (is, stirs) = now();
        if is != sent {
            if send(stream, &is, &[]).is_err() {
                return;
            }
            sent = is;
        }
        let within = stirs.is_none().then_some(LOOKS_BLINDLY);
        loop {
            // Where nothing is watched, what is waited on twice does no harm.
            let watched = stirs.as_ref().map_or(woken.as_fd(), |stirs| stirs.watch.as_fd());
            let mut fds =
                [stream.as_fd(), woken.as_fd(), watched].map(|fd| PollFd::new(fd, libc::POLLIN));
            match poll::poll(&mut fds, within) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
            // A follower has nothing more to say.
            if fds[0].revents() != 0 {
                return;
            }
            let was_woken = fds[1].revents() != 0;
            let mut taken = [0u8; 64];
            while matches!((&*woken).read(&mut taken), Ok(read) if read > 0) {}
            if was_woken || stirs.is_none() {
                break;
            }
            if stirs.as_ref().is_some_and(Stirs::stirred) {
                std::thread::sleep(LOOKS_AGAIN.saturating_sub(looked.elapsed()));
                break;
            }
        }
    }
}

fn send(stream: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    Deadline::new(stream, REQUEST_TIME)?.send_with_fds(bytes, fds)
}

/// Has each follower of a list that a change in `place` is part of look
/// again: everyone's, or that person's alone.
pub(super) fn changed(shared: &Shared, place: Place) {
    for follower in followers(shared).iter() {
        if place == Place::Everyone || place == Place::User(follower.uid) {
            // A full pipe holds a wake that is not yet taken, which does.
            let _ = (&follower.wake).write(&[0]);
        }
    }
}

/// Has each page of the permissions of `uid`'s look again.
pub(super) fn permissions_changed(shared: &Shared, uid: u32) {
    for follower in followers(shared).iter() {
        if follower.uid == uid && follower.what == Follows::Permissions {
            // As in `changed`.
            let _ = (&follower.wake).write(&[0]);
        }
    }
}

/// `launchers UID`: writes the list on `stream`.
///
/// # Errors
///
/// When `asker` may not ask, and when the connection takes nothing.
pub(super) fn list(
    shared: &Shared,
    asker: u32,
    uid: u32,
    stream: &UnixStream,
) -> Result<(), String> {
    may_ask(asker, uid)?;
    send(stream, &launchers::write(&collect(shared, uid)), &[]).map_err(|e| format!("{e}"))
}

/// The launchers the account `uid` has: those of the apps they run from
/// folders, of their bundles and of everyone's, in the order of their IDs.
fn collect(shared: &Shared, uid: u32) -> Vec<Launcher> {
    with_developed(shared, uid, &develop::with_manifests(shared, uid))
}

/// As [`collect`], with `developed` for the apps they run from folders.
fn with_developed(
    shared: &Shared,
    uid: u32,
    developed: &[(developed::Developed, Manifest)],
) -> Vec<Launcher> {
    // Their own of an ID before everyone's, as `run` chooses. On a test
    // machine, one that runs from a folder may have the ID of its release.
    let installed: Vec<(Installed, bool)> = {
        let registry = shared.lock();
        [Place::User(uid), Place::Everyone]
            .iter()
            .flat_map(|place| registry.installed.iter().filter(move |i| i.place == *place))
            .filter(|i| registry.developed(uid, &i.id).is_none())
            .map(|i| (i.clone(), registry.stopped(i.place, &i.id).is_some()))
            .collect()
    };
    let mut indexes = HashMap::new();
    let mut all = of_bundles(
        &installed,
        |i| {
            let manifest = installed_manifest(&shared.lock(), i.place, &i.id);
            manifest.inspect_err(|why| eprintln!("bundled: {}'s launchers: {why}", i.id)).ok()
        },
        |i| {
            let registry = shared.lock();
            let bound = registry.catalog_bound(i.place, &i.id).map(|b| b.catalog.clone());
            drop(registry);
            newer_listed(&mut indexes, bound.as_deref(), i).is_some()
        },
    );
    for (one, manifest) in developed {
        let from = Developed { folder: one.path.clone(), build: one.app.list.clone() };
        let theirs = declared(&one.app, manifest, false);
        all.extend(theirs.map(|l| Launcher { developed: Some(from.clone()), ..l }));
    }
    with_added(shared, uid, &mut all);
    let registry = shared.lock();
    for launcher in &mut all {
        let bundle = launcher.id.split_once('/').map_or(&*launcher.id, |(bundle, _)| bundle);
        launcher.maker = registry.maker_for(uid, bundle);
    }
    drop(registry);
    all.sort_by(|a, b| a.id.cmp(&b.id));
    all
}

/// Adds to `all`, the launchers that the manifests declare, those that the
/// apps added themselves for the account `uid` ([`super::added`]), and which
/// of them are gone.
fn with_added(shared: &Shared, uid: u32, all: &mut Vec<Launcher>) {
    let mut apps = BTreeSet::new();
    let mut added = Vec::new();
    for launcher in all.iter_mut().filter(|launcher| launcher.adds) {
        let Some((app, _)) = launcher.id.split_once('/') else { continue };
        if apps.insert(app.to_owned()) {
            added.extend(shared.added.launchers(uid, app, launcher));
            launcher.removed = shared.added.removed(uid, app);
        }
    }
    // One that a newer version of the app declares stands for both.
    added.retain(|one| all.iter().all(|launcher| launcher.id != one.id));
    all.extend(added);
}

/// The launchers of the bundles `installed`, each with whether it was
/// stopped: the first of an ID hides the later ones, and a stopped one,
/// which cannot run, shows none.
fn of_bundles(
    installed: &[(Installed, bool)],
    mut manifest_of: impl FnMut(&Installed) -> Option<Manifest>,
    mut update_waits: impl FnMut(&Installed) -> bool,
) -> Vec<Launcher> {
    let mut seen = BTreeSet::new();
    let mut all = Vec::new();
    for (i, stopped) in installed {
        if !seen.insert(&i.id) || *stopped {
            continue;
        }
        let Some(manifest) = manifest_of(i) else { continue };
        if !manifest.launchers().is_empty() {
            all.extend(declared(i, &manifest, update_waits(i)));
        }
    }
    all
}

/// The launchers that the manifest of `app` declares.
fn declared(
    app: &Installed,
    manifest: &Manifest,
    update_waits: bool,
) -> impl Iterator<Item = Launcher> {
    let publisher = &manifest.publisher.name.0;
    let adds = manifest.added_launchers().is_some();
    manifest.launchers().into_iter().map(move |l| Launcher {
        id: format!("{}/{}", app.id, l.id),
        name: l.name.map_or_default(|n| n.0),
        summary: l.summary.map_or_default(|s| s.0),
        keywords: l.keywords.into_iter().map(|k| k.0).collect(),
        icon: l.icon.map_or_default(|icon| icon.0),
        terminal: l.terminal,
        tasks: l.tasks.into_iter().map(|t| Task { id: t.id.0, name: t.name.0 }).collect(),
        listed: true,
        update_waits,
        everyones: app.place == Place::Everyone,
        publisher: publisher.clone(),
        maker: 0,
        version: app.version.clone(),
        developed: None,
        added: false,
        adds,
        removed: Vec::new(),
    })
}

/// `launcher-icon ID FILE`: the icon `file` of the launcher `id`, of the app
/// the asker runs from a folder, their bundle or everyone's, or of one that
/// the app added, open to read.
///
/// # Errors
///
/// When there is no such launcher, `file` is not its icon, or the bundle
/// holds no file there.
pub(super) fn icon(shared: &Shared, asker: u32, id: &str, file: &str) -> Result<OwnedFd, String> {
    let (bundle, launcher) =
        id.split_once('/').ok_or_else(|| format!("{id} is not a bundle's launcher"))?;
    if let Some(picture) = shared.added.picture(asker, (bundle, launcher), file)? {
        return Ok(picture);
    }
    if let Some((folder, manifest)) = develop::opened(shared, asker, bundle)? {
        named_icon(&manifest, launcher, file)?;
        return open_beneath(&folder, file).map_err(|e| format!("{id}'s icon {file}: {e}"));
    }
    let installed = installed_for(shared, asker, bundle)?;
    let registry = shared.lock();
    if let Some(why) = stopped_refusal(&registry, &installed) {
        return Err(why);
    }
    let manifest = installed_manifest(&registry, installed.place, &installed.id)?;
    named_icon(&manifest, launcher, file)?;
    let (places, path) = open_place(installed.place)?;
    let (_, entry) = bundle_folder(&registry, installed.place, &installed.id)?;
    let folder = names::entry(&places, &installed.id, &entry)
        .and_then(|at| places.dir_at(&at))
        .map_err(|e| format!("{path}/{entry}: {e}"))?;
    open_beneath(&folder, file).map_err(|e| format!("{id}'s icon {file}: {e}"))
}

/// Checks that `file` is the icon `manifest` gives its launcher `id`.
fn named_icon(manifest: &Manifest, id: &str, file: &str) -> Result<(), String> {
    let launcher = manifest.launchers().into_iter().find(|l| l.id.0 == id);
    let launcher = launcher.ok_or_else(|| format!("the bundle has no launcher {id}"))?;
    if launcher.icon.is_some_and(|icon| icon.0 == file) {
        Ok(())
    } else {
        Err(format!("{file} is not the icon of launcher {id}"))
    }
}

/// Opens the regular file at `path` below `folder` to read, a name at a
/// time and never through a link.
fn open_beneath(folder: &Dir, path: &str) -> io::Result<OwnedFd> {
    let (folders, name) = path.rsplit_once('/').map_or((None, path), |(a, b)| (Some(a), b));
    let mut inner = None;
    for part in folders.iter().flat_map(|f| f.split('/')) {
        inner = Some(inner.as_ref().unwrap_or(folder).dir_at(part)?);
    }
    let file = inner.as_ref().unwrap_or(folder).open_at(name, false)?;
    if fd_stat(&file)?.st_mode & libc::S_IFMT != libc::S_IFREG {
        return Err(io::Error::other("it is not a file"));
    }
    Ok(file)
}

/// Sends the answer to `launcher-icon`, with the icon's descriptor.
///
/// # Errors
///
/// When the connection takes nothing.
pub(super) fn send_icon(stream: &UnixStream, id: &str, icon: OwnedFd) -> Result<(), String> {
    let icon = File::from(icon);
    let answer = Answer::Ok(format!("the icon of {id}")).bytes();
    send(stream, &answer, &[icon.as_fd()]).map_err(|e| format!("{e}"))
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;
    use std::time::Duration;

    use sysapi::deadline::Quiet;

    use super::*;
    use crate::bundles::minisign::PublicKey;

    fn manifest(more: &str) -> Manifest {
        let text = format!(
            r#"{{"manifest_version": 2, "id": "org.example.app", "name": "App",
                "summary": "Does things", "version": "1.0", "publisher": {{"name": "Example"}},
                "license": "MIT", "requires_os": "1.0", "architectures": ["x86_64"],
                "programs": {{"app": {{"path": {{"x86_64": "bin/app"}}}}}}{more}}}"#
        );
        manifest::bundle::from_json(&text).unwrap()
    }

    fn installed(place: Place, id: &str, version: &str) -> (Installed, bool) {
        let key =
            PublicKey::decode("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3").unwrap();
        let installed = Installed {
            place,
            id: id.into(),
            version: version.into(),
            key,
            when: 1,
            list: "ab".repeat(32),
        };
        (installed, false)
    }

    #[test]
    fn a_persons_bundle_hides_everyones_and_a_stopped_one_shows_nothing() {
        let display = r#", "permissions": {"display": {"need": "required"}}"#;
        let mut all = vec![
            installed(Place::User(1000), "org.example.a", "2.0"),
            installed(Place::Everyone, "org.example.a", "1.0"),
            installed(Place::Everyone, "org.example.b", "1.0"),
            installed(Place::Everyone, "org.example.c", "1.0"),
        ];
        all[3].1 = true;
        let launchers = of_bundles(&all, |_| Some(manifest(display)), |i| i.id == "org.example.b");
        let seen: Vec<_> = launchers
            .iter()
            .map(|l| (l.id.as_str(), l.version.as_str(), l.everyones, l.update_waits))
            .collect();
        assert_eq!(
            seen,
            [
                ("org.example.a/main", "2.0", false, false),
                ("org.example.b/main", "1.0", true, true),
            ]
        );
        assert_eq!(launchers[0].name, "App");
        assert_eq!(launchers[0].publisher, "Example");
    }

    #[test]
    fn only_the_icon_a_launcher_names_is_given() {
        let manifest = manifest(
            r#", "icon": "app.svg", "entries": {"launchers": [
                {"id": "own", "program": "app", "icon": "icons/own.svg"},
                {"id": "plain", "program": "app"}]}"#,
        );
        assert_eq!(named_icon(&manifest, "own", "icons/own.svg"), Ok(()));
        assert_eq!(named_icon(&manifest, "plain", "app.svg"), Ok(()));
        for (id, file) in [("own", "app.svg"), ("plain", "bin/app"), ("other", "app.svg")] {
            assert!(named_icon(&manifest, id, file).is_err(), "{id} {file}");
        }
    }

    #[test]
    fn an_icon_is_never_reached_through_a_link() {
        let root = std::env::temp_dir().join(format!("bundled-icon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("icons")).unwrap();
        std::fs::write(root.join("icons/a.svg"), "<svg/>").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("icons/out.svg")).unwrap();
        std::os::unix::fs::symlink("icons", root.join("linked")).unwrap();
        let folder = Dir::open(root.to_str().unwrap()).unwrap();
        let mut text = String::new();
        File::from(open_beneath(&folder, "icons/a.svg").unwrap())
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "<svg/>");
        for path in ["icons/out.svg", "linked/a.svg", "icons", "../a.svg", "icons/none.svg"] {
            assert!(open_beneath(&folder, path).is_err(), "{path}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_oneself_and_root_may_ask_for_an_accounts_launchers() {
        assert_eq!(may_ask(1000, 1000), Ok(()));
        assert_eq!(may_ask(0, 1000), Ok(()));
        assert!(may_ask(1001, 1000).is_err());
    }

    #[test]
    fn followers_are_bounded_for_each_account_and_in_all() {
        let mut followers = Vec::new();
        for _ in 0..FOLLOWERS_OF_ONE_MAX {
            keep(&mut followers, 1000, Follows::Launchers).unwrap();
        }
        assert!(keep(&mut followers, 1000, Follows::Launchers).is_err());
        for uid in (1001..).take(FOLLOWERS_MAX - FOLLOWERS_OF_ONE_MAX) {
            keep(&mut followers, uid, Follows::Launchers).unwrap();
        }
        assert!(keep(&mut followers, 5000, Follows::Launchers).is_err());
        // Who fills the one takes no place of the other.
        assert!(keep(&mut followers, 1000, Follows::Page).is_ok());
    }

    #[test]
    fn a_page_hears_of_its_files_alone_and_of_one_that_changes_all_the_time_once_a_second() {
        let folder = std::env::temp_dir().join(format!("bundled-stirs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (stream, reader) = UnixStream::pair().unwrap();
        let (_wake, woken) = UnixStream::pair().unwrap();
        woken.set_nonblocking(true).unwrap();
        let looks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (its, counts) = (folder.clone(), Arc::clone(&looks));
        let sending = std::thread::spawn(move || {
            send_as_stirred(&stream, &woken, || {
                counts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let watch = Watch::new().unwrap();
                watch.folder_and_written_files(&its).unwrap();
                let is = std::fs::read(its.join("prefs.toml")).unwrap_or_else(|_| b"none\n".into());
                (is, Some(Stirs { watch, names: vec!["prefs.toml".into()] }))
            });
        });
        let reader = Quiet::new(reader, Duration::from_secs(30)).unwrap();
        let mut input = BufReader::new(reader);
        let mut next = || {
            let mut line = String::new();
            io::BufRead::read_line(&mut input, &mut line).unwrap();
            line
        };
        assert_eq!(next(), "none\n");
        for of_no_page in 0..100 {
            std::fs::write(folder.join("cache"), format!("{of_no_page}")).unwrap();
        }
        let began = Instant::now();
        for count in 0..100 {
            std::fs::write(folder.join(".coming"), format!("{count}\n")).unwrap();
            std::fs::rename(folder.join(".coming"), folder.join("prefs.toml")).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        while next() != "99\n" {}
        let most = 3 + usize::try_from(began.elapsed().as_secs()).unwrap();
        let looks = looks.load(std::sync::atomic::Ordering::SeqCst);
        assert!((2..=most).contains(&looks), "{looks} looks");
        drop(input);
        sending.join().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn folders_that_do_not_answer_hold_up_no_list() {
        let (answers, waits) = std::sync::mpsc::channel::<()>();
        let slow = move || {
            // It ends as the other end goes, which is an error.
            let _ = waits.recv();
        };
        assert!(!done_within(Duration::from_millis(20), slow));
        drop(answers);
        assert!(done_within(Duration::from_secs(60), || {}));
    }

    #[test]
    fn a_follower_hears_the_list_again_only_when_it_changes_and_ends_with_its_reader() {
        let (stream, reader) = UnixStream::pair().unwrap();
        let (wake, woken) = UnixStream::pair().unwrap();
        woken.set_nonblocking(true).unwrap();
        let (looked, looks) = std::sync::mpsc::channel();
        let sending = std::thread::spawn(move || {
            let lists = ["one", "one", "two"];
            let mut at = 0;
            send_changes(&stream, &woken, || {
                let list = lists[at.min(2)];
                at += 1;
                looked.send(()).unwrap();
                format!("{list}\n").into_bytes()
            });
        });
        let reader = Quiet::new(reader, Duration::from_secs(30)).unwrap();
        let mut input = BufReader::new(reader);
        let mut next = || {
            let mut line = String::new();
            io::BufRead::read_line(&mut input, &mut line).unwrap();
            line
        };
        let look = || looks.recv_timeout(Duration::from_secs(30)).unwrap();
        look();
        assert_eq!(next(), "one\n");
        (&wake).write_all(&[0]).unwrap();
        look();
        (&wake).write_all(&[0]).unwrap();
        look();
        assert_eq!(next(), "two\n");
        drop(input);
        sending.join().unwrap();
    }
}
