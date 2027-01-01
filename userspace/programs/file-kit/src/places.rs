// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the folders that everybody has are called and look like: the main
//! disk with what is in it, a home with its folders, the drives, the Trash.
//!
//! A folder a person made is always shown by its own name. The ones each
//! home is made with, and the ones at the top of the main disk, have words
//! in the person's language; the path stays what it is, and the address
//! bar's field shows it so.

use std::sync::Arc;

use dukui::format;
use dukui::{Text, t};
use file_work::network;
use file_work::phones::{Kind, Phone};
use file_work::places::EVERYONE;
use file_work::served::Folder;
use file_work::{is_in, join};

use crate::earlier::Was;
use crate::search::Search;

/// Where drives are attached.
pub(crate) const VOLUMES: &str = "/volumes";
/// Where phones and cameras are.
pub(crate) const PHONES: &str = "/phones";
/// Where the homes are.
pub(crate) const USERS: &str = "/users";

/// The folder with the places on other computers.
pub const NETWORK: &str = "/network";

/// The icon of a place on another computer.
pub const SERVER: &str = "network-server";

/// The icons of a phone and of a camera.
const PHONE: &str = "phone";
const CAMERA: &str = "camera-photo";

/// Somewhere a window can be.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Where {
    /// In the folder with this path.
    Folder(String),
    /// Looking, as an administrator, into the folder with this path, which
    /// the person may not open.
    Administrator(String),
    /// At the drives and phones of this computer.
    Computer,
    /// In the Trash.
    Trash,
    /// At the files that were opened or saved lately.
    Recent,
    /// At the folders that others who use this computer share with the
    /// person.
    Shared,
    /// At the other computers that share files, and the places on them.
    Network,
    /// At the files that this finds.
    Search(Arc<Search>),
    /// In a folder as it was at a moment, in which nothing can be changed.
    Earlier(Was),
    /// Bringing in photos from the phone or camera with this folder.
    Photos(String),
}

impl Where {
    /// Whether it gathers files that lie in folders of their own anywhere.
    #[must_use]
    pub fn gathers(&self) -> bool {
        matches!(self, Where::Search(_) | Where::Recent | Where::Shared)
    }

    /// Where the folder is read that this is, whoever looks at it and as of
    /// whatever moment.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        match self {
            Where::Folder(path) | Where::Administrator(path) => Some(path),
            Where::Earlier(was) => Some(was.path()),
            Where::Computer
            | Where::Trash
            | Where::Recent
            | Where::Shared
            | Where::Network
            | Where::Search(_)
            | Where::Photos(_) => None,
        }
    }

    /// The folder called `name` in this one, as somebody looks at it who
    /// looks at this one so.
    #[must_use]
    pub fn beneath(&self, name: &str) -> Option<Where> {
        match self {
            Where::Folder(path) => Some(Where::Folder(join(path, name))),
            Where::Administrator(path) => Some(Where::Administrator(join(path, name))),
            Where::Earlier(was) => Some(Where::Earlier(was.child(name))),
            Where::Computer
            | Where::Trash
            | Where::Recent
            | Where::Shared
            | Where::Network
            | Where::Search(_)
            | Where::Photos(_) => None,
        }
    }
}

/// A folder that has words of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// The folder everything is in, `/`.
    MainDisk,
    /// The person's home.
    Home,
    /// Documents, in the home.
    Documents,
    /// Downloads, in the home.
    Downloads,
    /// What lies on the desktop, in the home.
    Desktop,
    /// Development, in the home.
    Development,
    /// Music, in the home.
    Music,
    /// Pictures, in the home.
    Pictures,
    /// Videos, in the home.
    Videos,
    /// The person's own apps, in the home.
    OwnApplications,
    /// The apps for everyone.
    Applications,
    /// What people and services share.
    Shared,
    /// Dukovo itself.
    System,
    /// The homes.
    Users,
    /// Earlier versions of the disk.
    Snapshots,
    /// The drives that are plugged in.
    Volumes,
    /// The folder of everybody with an account here.
    Everyone,
    /// The places on other computers.
    Network,
    /// The phones and cameras that are.
    Phones,
    /// What runs, as files.
    Processes,
    /// The computer's parts, as files.
    Devices,
}

impl Place {
    /// Its words, but for the home, which has the person's name
    /// ([`Places::words`]).
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Place::MainDisk => t!("file-kit-place-main-disk"),
            Place::Home => t!("file-kit-place-home"),
            Place::Documents => t!("file-kit-place-documents"),
            Place::Downloads => t!("file-kit-place-downloads"),
            Place::Desktop => t!("file-kit-place-desktop"),
            Place::Development => t!("file-kit-place-development"),
            Place::Music => t!("file-kit-place-music"),
            Place::Pictures => t!("file-kit-place-pictures"),
            Place::Videos => t!("file-kit-place-videos"),
            Place::Applications | Place::OwnApplications => t!("file-kit-place-applications"),
            Place::Shared => t!("file-kit-place-shared"),
            Place::System => t!("file-kit-place-system"),
            Place::Users => t!("file-kit-place-users"),
            Place::Snapshots => t!("file-kit-place-snapshots"),
            Place::Volumes => t!("file-kit-place-volumes"),
            Place::Phones => t!("file-kit-place-phones"),
            Place::Everyone => t!("file-kit-place-everyone"),
            Place::Network => t!("file-kit-place-network"),
            Place::Processes => t!("file-kit-place-processes"),
            Place::Devices => t!("file-kit-place-devices"),
        }
    }

    /// A line on what is in it, for a folder at the top of the main disk.
    #[must_use]
    pub fn line(self) -> Option<Text> {
        Some(match self {
            Place::Applications => t!("file-kit-place-applications-line"),
            Place::Shared => t!("file-kit-place-shared-line"),
            Place::System => t!("file-kit-place-system-line"),
            Place::Users => t!("file-kit-place-users-line"),
            Place::Snapshots => t!("file-kit-place-snapshots-line"),
            Place::Volumes => t!("file-kit-place-volumes-line"),
            Place::Phones => t!("file-kit-place-phones-line"),
            Place::Network => t!("file-kit-place-network-line"),
            Place::Processes => t!("file-kit-place-processes-line"),
            Place::Devices => t!("file-kit-place-devices-line"),
            _ => return None,
        })
    }

    /// What to know before this folder gets another name, for one of the
    /// home that apps look for by its name. The person is asked first.
    #[must_use]
    pub fn before_renaming(self) -> Option<Text> {
        Some(match self {
            Place::Documents => t!("file-kit-rename-documents"),
            Place::Downloads => t!("file-kit-rename-downloads"),
            Place::Desktop => t!("file-kit-rename-desktop"),
            Place::Development => t!("file-kit-rename-development"),
            Place::Music => t!("file-kit-rename-music"),
            Place::Pictures => t!("file-kit-rename-pictures"),
            Place::Videos => t!("file-kit-rename-videos"),
            Place::OwnApplications => t!("file-kit-rename-applications"),
            _ => return None,
        })
    }

    /// Its icon, by its name in the system's set.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Place::MainDisk => "drive-harddisk-solidstate",
            Place::Home => "user-home",
            Place::Documents => "folder-documents",
            Place::Downloads => "folder-download",
            Place::Desktop => "user-desktop",
            Place::Development => "folder-code",
            Place::Music => "folder-music",
            Place::Pictures => "folder-pictures",
            Place::Videos => "folder-videos",
            Place::OwnApplications => "folder",
            Place::Applications => "software-store",
            Place::Shared => "folder-publicshare",
            Place::System => "preferences-system",
            Place::Users => "system-users",
            Place::Snapshots => "folder-snapshots",
            Place::Volumes => "drive-removable-media-usb",
            Place::Phones => PHONE,
            Place::Everyone => "folder-publicshare",
            Place::Network => "network-workgroup",
            Place::Processes => "utilities-system-monitor",
            Place::Devices => "disks",
        }
    }

    /// The folder of the home called `name`, if each home has it.
    fn in_home(name: &str) -> Option<Place> {
        Some(match name {
            "documents" => Place::Documents,
            "downloads" => Place::Downloads,
            "desktop" => Place::Desktop,
            "development" => Place::Development,
            "music" => Place::Music,
            "pictures" => Place::Pictures,
            "videos" => Place::Videos,
            "applications" => Place::OwnApplications,
            _ => return None,
        })
    }

    /// The folder at the top of the main disk called `name`.
    fn at_the_top(name: &str) -> Option<Place> {
        Some(match name {
            "applications" => Place::Applications,
            "shared" => Place::Shared,
            "system" => Place::System,
            "users" => Place::Users,
            "snapshots" => Place::Snapshots,
            "volumes" => Place::Volumes,
            "phones" => Place::Phones,
            "network" => Place::Network,
            "processes" => Place::Processes,
            "devices" => Place::Devices,
            _ => return None,
        })
    }
}

/// One step of the way to a folder, as the address bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Where a press on it goes.
    pub to: Where,
    /// Its words.
    pub words: Text,
}

/// The places as one person has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    home: String,
    /// The folders of the cameras that are plugged in.
    cameras: Arc<[String]>,
    /// The places on other computers that the person gave a name, by their
    /// paths.
    named: Arc<[(String, String)]>,
}

impl Places {
    /// The places of the person whose home is `home`, a whole path without
    /// a slash at its end.
    #[must_use]
    pub fn new(home: impl Into<String>) -> Places {
        Places { home: home.into(), cameras: Arc::default(), named: Arc::default() }
    }

    /// Takes in which phones and cameras are plugged in, since a camera has
    /// an icon of its own.
    pub fn plugged_in(&mut self, phones: &[Phone]) {
        let cameras = phones.iter().filter(|phone| phone.kind == Kind::Camera);
        self.cameras = cameras.map(|camera| camera.path.clone()).collect();
    }

    /// Takes in which places on other computers there are, for the names
    /// that the person gave them.
    pub fn connected(&mut self, places: &[network::Place]) {
        let named =
            places.iter().filter_map(|place| Some((place.path.clone(), place.name.clone()?)));
        self.named = named.collect();
    }

    /// The person's Desktop folder.
    #[must_use]
    pub fn desktop(&self) -> String {
        file_work::join(&self.home, "desktop")
    }

    /// The person's home.
    #[must_use]
    pub fn home(&self) -> &str {
        &self.home
    }

    /// The whole path of the folder that a list of places in a settings file
    /// calls `word`: `home`, or one that each home is made with, such as
    /// `documents`.
    #[must_use]
    pub fn of_word(&self, word: &str) -> Option<String> {
        if word == "home" {
            return Some(self.home.clone());
        }
        Place::in_home(word).map(|_| format!("{}/{word}", self.home))
    }

    /// The place that the folder `path` is, if it is one.
    #[must_use]
    pub fn place(&self, path: &str) -> Option<Place> {
        if path == "/" {
            return Some(Place::MainDisk);
        }
        if path == self.home {
            return Some(Place::Home);
        }
        let (folder, name) = file_work::split(path)?;
        self.place_in(folder, name)
    }

    /// The place that the folder `name` in the folder `folder` is, if it is
    /// one.
    #[must_use]
    pub fn place_in(&self, folder: &str, name: &str) -> Option<Place> {
        if folder == self.home {
            return Place::in_home(name);
        }
        if file_work::split(EVERYONE) == Some((folder, name)) {
            return Some(Place::Everyone);
        }
        Place::at_the_top(name).filter(|_| folder == "/")
    }

    /// What the folder `path` is called: the words of a place, the name of
    /// the person for the home, and else its own name, safe to show.
    #[must_use]
    pub fn words(&self, path: &str) -> Text {
        if let Some((_, name)) = self.named.iter().find(|(named, _)| named == path) {
            return Text::from(format::file_name(name).into_owned());
        }
        match self.place(path) {
            Some(place) if place != Place::Home => place.words(),
            _ if network_of(path) == Some(path) => place_on_network(path),
            _ => {
                let name = file_work::split(path).map_or(path, |(_, name)| name);
                Text::from(format::file_name(name).into_owned())
            }
        }
    }

    /// What the folder `path` is called in a list of places that everybody
    /// has, such as the Super menu's, which has the person's name over it:
    /// as [`Places::words`], but for the home, which is "Home".
    #[must_use]
    pub fn words_in_list(&self, path: &str) -> Text {
        self.place(path).map_or_else(|| self.words(path), Place::words)
    }

    /// The icon of the folder `path`.
    #[must_use]
    pub fn icon(&self, path: &str) -> &'static str {
        if let Some(place) = self.place(path) {
            return place.icon();
        }
        match file_work::split(path) {
            Some((VOLUMES, _)) => "drive-removable-media-usb",
            Some((PHONES, _)) if self.cameras.iter().any(|camera| camera == path) => CAMERA,
            Some((PHONES, _)) => PHONE,
            _ if network_of(path) == Some(path) || computer_of(path).is_some() => SERVER,
            Some((USERS, _)) => "user-home",
            _ => "folder",
        }
    }

    /// The steps to the folder `path`: from the home for what is in it, from
    /// Computer for what is on a drive or a phone that was plugged in, from
    /// Network for what is on another computer, and else from the main disk.
    #[must_use]
    pub fn steps(&self, path: &str) -> Vec<Step> {
        let mut steps = Vec::new();
        let start = if is_in(path, &self.home) {
            self.home.as_str()
        } else if is_in(path, EVERYONE) {
            EVERYONE
        } else if is_in(path, NETWORK) {
            steps.push(Step { to: Where::Network, words: network() });
            let Some(place) = network_of(path) else {
                steps.extend((path != NETWORK).then(|| self.step(path)));
                return steps;
            };
            place
        } else if let Some(drive) = drive_of(path) {
            steps.push(Step { to: Where::Computer, words: computer() });
            drive
        } else {
            "/"
        };
        steps.push(self.step(start));
        let ends = path[start.len()..].match_indices('/').map(|(at, _)| start.len() + at);
        let ends = ends.filter(|&end| end > start.len()).chain([path.len()]);
        steps.extend(ends.filter(|&end| end > start.len()).map(|end| self.step(&path[..end])));
        steps
    }

    /// Whether what is at `a` and at `b` is on one drive.
    #[must_use]
    pub fn same_drive(&self, a: &str, b: &str) -> bool {
        drive_of(a) == drive_of(b)
    }

    /// What the drive or the phone that `path` is on is called.
    #[must_use]
    pub fn drive_words(&self, path: &str) -> Text {
        self.words(drive_of(path).unwrap_or("/"))
    }

    fn step(&self, path: &str) -> Step {
        Step { to: Where::Folder(path.to_owned()), words: self.words(path) }
    }
}

/// The folder of the drive or the phone that `path` is on, if that was
/// plugged in, or of the place on another computer.
#[must_use]
pub fn drive_of(path: &str) -> Option<&str> {
    beneath(path, VOLUMES).or_else(|| phone_of(path)).or_else(|| network_of(path))
}

/// The folder of the place on another computer that `path` is on:
/// `/network/nas/media` with Windows file sharing, whose computers each
/// have a folder with their shares, and `/network/nas:` with others.
#[must_use]
pub fn network_of(path: &str) -> Option<&str> {
    let computer = beneath(path, NETWORK)?;
    if computer.ends_with(':') { Some(computer) } else { beneath(path, computer) }
}

/// The name of the computer whose folder `path` is, with what it shares as
/// Windows does: `nas` of `/network/nas`.
#[must_use]
pub fn computer_of(path: &str) -> Option<&str> {
    let (above, name) = file_work::split(path)?;
    (above == NETWORK && !name.ends_with(':')).then_some(name)
}

/// What the place at `path`, a [`network_of`], is called before the person
/// gives it a name.
fn place_on_network(path: &str) -> Text {
    let names = path[NETWORK.len() + 1..].split_once('/');
    let shown = |name: &str| format::file_name(name).into_owned();
    if let Some((computer, share)) = names {
        return t!("file-kit-network-share", share = shown(share), computer = shown(computer));
    }
    let computer = path[NETWORK.len() + 1..].trim_end_matches(':');
    match computer.rsplit_once('@') {
        Some((user, computer)) => {
            t!("file-kit-network-share", share = shown(user), computer = shown(computer))
        }
        None => t!("file-kit-network-nfs", computer = shown(computer)),
    }
}

/// The folder of the phone or the camera that `path` is on, if it is on one.
#[must_use]
pub fn phone_of(path: &str) -> Option<&str> {
    beneath(path, PHONES)
}

/// Whether what is deleted at `path` goes to the Trash. What a program
/// serves, as the files of a phone, is deleted for good.
#[must_use]
pub fn has_trash(path: &str) -> bool {
    !Folder::ALL.iter().any(|folder| is_in(path, &folder.path()))
}

/// The folder in `top` that `path` is, or is beneath.
fn beneath<'a>(path: &'a str, top: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(top)?.strip_prefix('/')?;
    let name = rest.split('/').next().filter(|name| !name.is_empty())?;
    Some(&path[..top.len() + 1 + name.len()])
}

/// The words for the phones and cameras that are plugged in.
#[must_use]
pub fn phones() -> Text {
    t!("file-kit-place-phones")
}

/// The words for the drives and phones of this computer.
#[must_use]
pub fn computer() -> Text {
    t!("file-kit-place-computer")
}

/// The words for the other computers and the places on them.
#[must_use]
pub fn network() -> Text {
    t!("file-kit-place-network")
}

/// The words for the folders that others here share with the person.
#[must_use]
pub fn shared() -> Text {
    t!("file-kit-place-shared-with-me")
}

/// The words for the files that were opened or saved lately.
#[must_use]
pub fn recent() -> Text {
    t!("file-kit-place-recent")
}

/// The words for the page that brings in photos.
#[must_use]
pub fn photos() -> Text {
    t!("file-kit-place-photos")
}

/// The words for the Trash.
#[must_use]
pub fn trash() -> Text {
    t!("file-kit-place-trash")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::said;

    fn steps(path: &str) -> Vec<String> {
        Places::new("/users/dana").steps(path).iter().map(|step| said(&step.words)).collect()
    }

    #[test]
    fn an_address_begins_at_the_nearest_place() {
        assert_eq!(steps("/users/dana"), ["dana"]);
        assert_eq!(steps("/users/dana/documents/work"), ["dana", "Documents", "work"]);
        assert_eq!(steps("/"), ["Main disk"]);
        assert_eq!(steps("/users/eva/a"), ["Main disk", "Users", "eva", "a"]);
        assert_eq!(steps("/volumes/SANDISK/a"), ["Computer", "SANDISK", "a"]);
        assert_eq!(steps("/volumes"), ["Main disk", "Drives"]);
        let steps = Places::new("/users/dana").steps("/users/dana/documents/work");
        assert_eq!(steps[1].to, Where::Folder("/users/dana/documents".into()));
    }

    #[test]
    fn only_the_folders_everybody_has_get_words() {
        let places = Places::new("/users/dana");
        let words = |path| said(&places.words(path));
        assert_eq!(words("/users/dana/downloads"), "Downloads");
        assert_eq!(words("/users/dana/work/downloads"), "downloads");
        assert_eq!(words("/users/eva/downloads"), "downloads");
        assert_eq!(words("/system"), "System");
        assert_eq!(words("/users/dana/a\u{202e}b"), "a□b");
        assert_eq!(places.icon("/users/dana/music"), "folder-music");
        assert_eq!(places.icon("/users/dana/other"), "folder");
        assert_eq!(places.place("/users/dana/downloads/"), None, "it is no path of ours");
    }

    #[test]
    fn each_folder_a_home_is_made_with_says_who_looks_for_it() {
        let places = Places::new("/users/dana");
        for name in file_work::places::HOME_FOLDERS {
            let place = places.place(&format!("/users/dana/{name}")).unwrap();
            assert!(place.before_renaming().is_some(), "{name}");
        }
        assert_eq!(Place::Home.before_renaming(), None, "it cannot be renamed at all");
        assert_eq!(Place::Applications.before_renaming(), None);
    }

    #[test]
    fn a_folder_is_on_the_drive_it_is_beneath() {
        let places = Places::new("/users/dana");
        assert!(places.same_drive("/users/dana/a", "/shared/b"));
        assert!(places.same_drive("/volumes/A/a", "/volumes/A/b/c"));
        assert!(!places.same_drive("/volumes/A/a", "/volumes/AB/a"));
        assert!(!places.same_drive("/volumes/A/a", "/users/dana"));
        assert_eq!(said(&places.drive_words("/volumes/A/a/b")), "A");
        assert_eq!(said(&places.drive_words("/users/dana")), "Main disk");
        assert_eq!(drive_of("/volumes"), None);
        assert_eq!(drive_of("/volumes/"), None);
    }

    #[test]
    fn a_place_on_another_computer_is_found_from_the_network_on() {
        let mut places = Places::new("/users/dana");
        let steps = |places: &Places, path: &str| -> Vec<String> {
            places.steps(path).iter().map(|step| said(&step.words)).collect()
        };
        let share = "/network/nas/media";
        assert_eq!(
            steps(&places, "/network/nas/media/Films"),
            ["Network", "media on nas", "Films"]
        );
        assert_eq!(steps(&places, "/network/nas"), ["Network", "nas"]);
        assert_eq!(steps(&places, "/network"), ["Network"]);
        assert_eq!(steps(&places, "/network/dana@nas:/srv"), ["Network", "dana on nas", "srv"]);
        assert_eq!(said(&places.words("/network/nas:")), "nas, by NFS");
        assert_eq!(network_of("/network/nas/media/Films/a"), Some(share));
        assert_eq!(network_of("/network/nas:/srv/a"), Some("/network/nas:"));
        assert_eq!((network_of("/network/nas"), network_of("/networks/a/b")), (None, None));
        assert_eq!(computer_of("/network/nas"), Some("nas"));
        for other in ["/network", "/network/nas:", "/network/nas/media", "/networks/nas"] {
            assert_eq!(computer_of(other), None, "{other}");
        }
        for (path, icon) in
            [(share, SERVER), ("/network/nas", SERVER), (&*format!("{share}/a"), "folder")]
        {
            assert_eq!(places.icon(path), icon, "{path}");
        }
        assert!(!places.same_drive(share, "/network/nas/backups"));
        assert!(!has_trash(share));
        let text = r#"{"address":{"kind":"smb","host":"nas","folder":["media"]},"name":"Films"}"#;
        let kept: file_work::network::Kept = serde_json::from_str(text).unwrap();
        places.connected(&[kept.place().unwrap()]);
        assert_eq!(steps(&places, share), ["Network", "Films"]);
    }

    #[test]
    fn the_folder_for_everyone_is_where_its_steps_begin() {
        assert_eq!(steps("/shared/everyone/Holiday"), ["For everyone", "Holiday"]);
        assert_eq!(steps("/shared/web"), ["Main disk", "Shared", "web"]);
    }

    #[test]
    fn a_phone_is_found_from_the_computer_on_and_a_camera_looks_like_one() {
        let mut places = Places::new("/users/dana");
        let steps = places.steps("/phones/Pixel 9/DCIM");
        assert_eq!(steps[0].to, Where::Computer);
        let words: Vec<_> = steps.iter().map(|step| said(&step.words)).collect();
        assert_eq!(words, ["Computer", "Pixel 9", "DCIM"]);
        assert!(!places.same_drive("/phones/Pixel 9/DCIM", "/users/dana"));
        assert_eq!(phone_of("/phones/Pixel 9/DCIM/a.jpg"), Some("/phones/Pixel 9"));
        assert_eq!(phone_of("/volumes/A/a.jpg"), None);
        assert!(has_trash("/volumes/A") && !has_trash("/phones/Pixel 9/DCIM"));
        places.plugged_in(&[Phone {
            path: "/phones/X100".into(),
            name: "X100".into(),
            kind: Kind::Camera,
            known_by: "7".into(),
            is_open: true,
        }]);
        assert_eq!(places.icon("/phones/X100"), "camera-photo");
        assert_eq!(places.icon("/phones/Pixel 9"), "phone");
        assert_eq!(places.icon("/phones/X100/DCIM"), "folder");
    }
}
