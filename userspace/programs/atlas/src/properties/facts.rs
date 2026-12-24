// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is read from the disk for the window, on a thread of the pool: what
//! each file and folder is, its times, where a link leads, where a download
//! came from, its access list, and the manifest of an app's folder.

use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::SystemTime;

use acl::Acl;
use dukui::DateTime;
use file_kit::kinds::{self, Kind};
use file_kit::list::What;
use file_kit::names;
use file_work::plan::{Item, Moment, Seen};
use file_work::{join, split};
use sysapi::dir::Dir;
use sysapi::fs::Link;

use super::access::Owned;

/// The attribute with the address a file was downloaded from.
pub const ORIGIN: &str = "user.xdg.origin.url";
/// The one with the zone it came from, as Windows writes it.
pub const ZONE: &str = "user.Zone.Identifier";
/// The file of an app's folder that says what the app is.
const MANIFEST: &str = "manifest.json";
/// The longest manifest that is read.
const MANIFEST_MAX: u64 = 1 << 20;

/// Where a link leads.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The words the link holds.
    pub to: String,
    /// The whole path they mean.
    pub path: String,
    /// What is there, if anything that can be looked at.
    pub there: Option<What>,
    /// How many things a folder there holds, if it can be looked into.
    pub items: Option<usize>,
}

/// Where a file was downloaded from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// This computer on the network.
    Host(String),
    /// Some computer that the mark does not name.
    Network,
}

/// What the manifest of an app's folder says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its version.
    pub version: String,
    /// Who publishes it.
    pub publisher: String,
}

/// One file or folder as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    /// Its path.
    pub path: String,
    /// Its name.
    pub name: String,
    /// What it is.
    pub what: What,
    /// Its kind.
    pub kind: Kind,
    /// What tells it from another file with its name, for docd.
    pub seen: Seen,
    /// Its owner, group and rights.
    pub rights: Owned,
    /// What it takes on the drive, in bytes.
    pub on_drive: u64,
    /// When it was made, if its drive keeps that.
    pub made: Option<DateTime>,
    /// When its content was changed last.
    pub changed: DateTime,
    /// When it was opened last.
    pub opened: DateTime,
    /// Where it leads, for a link.
    pub target: Option<Target>,
    /// Where it came from, for a download.
    pub origin: Option<Origin>,
    /// What app it is, for an app's folder.
    pub app: Option<App>,
}

impl Thing {
    /// Its size in bytes: that of a file.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.seen.size
    }

    /// The item of a plan for it, which docd finds only while it is this file.
    #[must_use]
    pub fn item(&self, to: Option<String>) -> Item {
        Item { to, seen: Some(self.seen), ..Item::new(&self.path) }
    }

    /// The folder it is in.
    #[must_use]
    pub fn folder(&self) -> Option<&str> {
        split(&self.path).map(|(folder, _)| folder)
    }
}

/// The names in the folder at `folder`, and whether each is a folder, for a
/// name that is taken.
#[must_use]
pub fn beside(folder: &str) -> Vec<(String, bool)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let entry = |entry: fs::DirEntry| {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        (entry.file_name().to_string_lossy().into_owned(), is_folder)
    };
    entries.map(entry).collect()
}

/// What is at each of `paths`, but for those where nothing is. A folder right
/// in one of `apps` can be an app.
#[must_use]
pub fn read(paths: &[String], apps: &[String]) -> Vec<Thing> {
    paths.iter().filter_map(|path| thing(path, apps)).collect()
}

/// The time of a file, as docd is told it.
fn moment(seconds: i64, nanoseconds: i64) -> Moment {
    Moment(seconds, u32::try_from(nanoseconds).unwrap_or_default())
}

/// What is at `path`, unless nothing is.
fn thing(path: &str, apps: &[String]) -> Option<Thing> {
    let meta = fs::symlink_metadata(path).ok()?;
    let name = split(path).map_or(path, |(_, name)| name).to_owned();
    let what = what(&meta);
    let target = (what == What::Link).then(|| target(path));
    let kind = kind(&name, what, meta.mode(), target.as_ref());
    let rights = Owned {
        uid: meta.uid(),
        gid: meta.gid(),
        mode: meta.mode() & 0o7777,
        // A link has no list, and a drive that keeps none has its mode.
        acl: acl::access_list(Path::new(path), meta.mode(), true)
            .unwrap_or_else(|_| Acl::from_mode(meta.mode())),
    };
    let seen = Seen {
        dev: meta.dev(),
        ino: meta.ino(),
        folder: what == What::Folder,
        size: if what == What::File { meta.len() } else { 0 },
        modified: moment(meta.mtime(), meta.mtime_nsec()),
        changed: moment(meta.ctime(), meta.ctime_nsec()),
    };
    let is_app = what == What::Folder
        && split(path).is_some_and(|(above, _)| apps.iter().any(|folder| folder == above));
    Some(Thing {
        path: path.to_owned(),
        what,
        kind,
        seen,
        rights,
        on_drive: meta.blocks().saturating_mul(512),
        made: made(path).map(DateTime::from),
        changed: names::instant(seen.modified),
        opened: names::instant(moment(meta.atime(), meta.atime_nsec())),
        origin: (what == What::File).then(|| origin(path)).flatten(),
        app: is_app.then(|| app(path)).flatten(),
        target,
        name,
    })
}

/// Whether it is a file, a folder, a link or something else.
fn what(meta: &Metadata) -> What {
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        What::Link
    } else if file_type.is_dir() {
        What::Folder
    } else if file_type.is_file() {
        What::File
    } else {
        What::Special
    }
}

/// The kind that the name, the mode and a link's target tell.
fn kind(name: &str, what: What, mode: u32, target: Option<&Target>) -> Kind {
    match target.map(|target| target.there) {
        Some(Some(What::Folder)) => Kind::LinkToFolder,
        Some(None) => Kind::BrokenLink,
        Some(Some(_)) => Kind::Link,
        // A file that may be run and whose name says nothing is a program.
        None if what == What::File
            && mode & 0o111 != 0
            && kinds::of(name, what, None) == Kind::File =>
        {
            Kind::Program
        }
        None => kinds::of(name, what, None),
    }
}

/// Where the link at `path` leads.
fn target(path: &str) -> Target {
    let to = fs::read_link(path).map_or_default(|to| to.to_string_lossy().into_owned());
    let whole = whole(split(path).map_or("/", |(folder, _)| folder), &to);
    let meta = fs::metadata(path).ok();
    let there = meta.as_ref().map(what);
    let items = (there == Some(What::Folder))
        .then(|| fs::read_dir(path).ok().map(Iterator::count))
        .flatten();
    Target { to, path: whole, there, items }
}

/// The path that a link in `folder` holding `to` leads to, as the names tell.
fn whole(folder: &str, to: &str) -> String {
    let mut path = if to.starts_with('/') { String::new() } else { folder.to_owned() };
    for part in to.split('/').filter(|part| !matches!(*part, "" | ".")) {
        if part == ".." {
            path.truncate(path.rfind('/').unwrap_or(0));
        } else {
            path = join(&path, part);
        }
    }
    if path.is_empty() { "/".to_owned() } else { path }
}

/// When the file was made, where the drive keeps that.
fn made(path: &str) -> Option<SystemTime> {
    let (folder, name) = split(path)?;
    Dir::open(folder).ok()?.made_at(name).ok()?
}

/// Where the file was downloaded from, as its marks say.
fn origin(path: &str) -> Option<Origin> {
    let attribute = |name| sysapi::fs::xattr(Path::new(path), name, Link::Itself).ok();
    let url = attribute(ORIGIN);
    if url.is_none() && attribute(ZONE).is_none() {
        return None;
    }
    let url = url.map(|url| String::from_utf8_lossy(&url).into_owned());
    Some(url.as_deref().and_then(host).map_or(Origin::Network, Origin::Host))
}

/// The computer that the address `url` names, made safe to show.
fn host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    // What stands before an `@` is a sign-in, not the computer.
    let host = authority.rsplit('@').next()?;
    let host = match host.strip_prefix('[') {
        Some(address) => address.split(']').next()?,
        None => host.split(':').next()?,
    };
    (!host.is_empty()).then(|| names::shown(host).into_owned())
}

/// What the app in the folder `folder` says of itself.
fn app(folder: &str) -> Option<App> {
    let path = join(folder, MANIFEST);
    if fs::metadata(&path).ok()?.len() > MANIFEST_MAX {
        return None;
    }
    let manifest = manifest::bundle::from_json(&fs::read_to_string(path).ok()?).ok()?;
    Some(App {
        version: manifest.version.0,
        publisher: names::shown(&manifest.publisher.name.0).into_owned(),
    })
}

/// What the files in the Trash at `folder` take, in bytes, with all that is
/// in the folders there. What cannot be looked at counts for nothing.
#[must_use]
pub fn taken(folder: &str) -> u64 {
    /// The bytes that the folder at `path` takes, with all in it.
    fn of(path: &Path) -> u64 {
        let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
        if !meta.is_dir() {
            return meta.len();
        }
        let inside = fs::read_dir(path).into_iter().flatten().flatten();
        inside.map(|entry| of(&entry.path())).sum()
    }
    of(Path::new(folder))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use file_kit::kinds::Kind;
    use file_kit::list::What;

    use super::{host, read, taken, whole};
    use crate::scratch::Scratch;

    #[test]
    fn a_file_a_link_and_what_is_gone() {
        let scratch = Scratch::new();
        scratch.write("docs/a.txt", "12345");
        std::os::unix::fs::symlink("docs", scratch.path("to docs")).unwrap();
        std::os::unix::fs::symlink("nowhere", scratch.path("broken")).unwrap();
        let paths = ["docs/a.txt", "to docs", "broken", "gone"].map(|name| scratch.path(name));
        let all = read(&paths, &[]);
        assert_eq!(all.len(), 3, "what is not there is left out");
        assert_eq!((all[0].what, all[0].kind, all[0].size()), (What::File, Kind::Text, 5));
        assert_eq!(all[1].kind, Kind::LinkToFolder);
        let target = all[1].target.as_ref().unwrap();
        assert_eq!((target.to.as_str(), target.items), ("docs", Some(1)));
        assert_eq!(target.path, scratch.path("docs"));
        assert_eq!(all[2].kind, Kind::BrokenLink);
    }

    #[test]
    fn a_program_without_an_ending_is_one() {
        let scratch = Scratch::new();
        scratch.write("tool", "x");
        fs::set_permissions(scratch.path("tool"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(read(&[scratch.path("tool")], &[])[0].kind, Kind::Program);
    }

    #[test]
    fn an_app_is_a_folder_with_a_manifest_where_apps_are() {
        let scratch = Scratch::new();
        let manifest = manifest::bundle::template("org.example.notes", "Notes", "Example", "MIT");
        scratch.write("applications/notes/manifest.json", &manifest);
        let folder = scratch.path("applications/notes");
        let found = read(std::slice::from_ref(&folder), &[scratch.path("applications")]);
        let app = found[0].app.as_ref().unwrap();
        assert_eq!((app.version.as_str(), app.publisher.as_str()), ("0.1.0", "Example"));
        assert_eq!(read(&[folder], &[])[0].app, None, "elsewhere it is a folder like any");
    }

    #[test]
    fn a_download_names_its_computer_alone() {
        assert_eq!(host("https://example.org/a/b?c").as_deref(), Some("example.org"));
        assert_eq!(host("http://me:pw@host.example:8080/").as_deref(), Some("host.example"));
        assert_eq!(host("http://[2001:db8::1]:80/x").as_deref(), Some("2001:db8::1"));
        assert_eq!(host("file.iso"), None);
        assert_eq!(host("file:///tmp/x"), None);
    }

    #[test]
    fn paths_and_sizes() {
        assert_eq!(whole("/a/b", "../c"), "/a/c");
        assert_eq!(whole("/a/b", "/x/./y"), "/x/y");
        let scratch = Scratch::new();
        scratch.write("t/one", "123");
        scratch.write("t/deep/two", "45");
        assert_eq!(taken(&scratch.path("t")), 5);
        assert_eq!(taken(&scratch.path("gone")), 0);
    }
}
