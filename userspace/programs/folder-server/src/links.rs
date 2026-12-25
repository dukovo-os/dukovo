// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Links of a folder that is elsewhere, for whoever does not trust its
//! server with where they lead.
//!
//! A link is a text, and it is this computer's kernel that follows it, from
//! where the folder is seen here. A server's `../../../../home/alex/notes`
//! would have a program that means to write to the server write to a file of
//! this computer, which the server chose. [`Links`] gives each link a text
//! that leads to the same file of the server's folder, or none if it leads
//! out of it.

use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};

/// The links of one place.
#[derive(Clone, Debug)]
pub struct Links {
    seen_at: PathBuf,
    top: Option<PathBuf>,
}

impl Links {
    /// The links of a place that is seen at `seen_at`, an absolute path, and
    /// is `top` on its server, if absolute links there begin at a root that
    /// `top` does too.
    #[must_use]
    pub fn new(seen_at: PathBuf, top: Option<PathBuf>) -> Links {
        Links { seen_at, top }
    }

    /// The text for a link to `target`, or `None` if it leads out of the
    /// place.
    ///
    /// `folder` is where the link is, a path from the place's top on, and
    /// whether that is so for all who look at it. A text that climbs says
    /// how far, so it holds for one folder alone. For a link that may be
    /// seen in two, as when its folder was moved just now, such a text
    /// begins at the root instead.
    ///
    /// The names that go down again are the last of every text: each may be
    /// a link that is asked for in turn, and none is climbed out of.
    #[must_use]
    pub fn text(&self, target: &[u8], folder: Option<(&Path, bool)>) -> Option<Vec<u8>> {
        if target.is_empty() || target.contains(&0) {
            return None;
        }
        let target = Path::new(OsStr::from_bytes(target));
        let to = if target.is_absolute() {
            normal(target)?.strip_prefix(self.top.as_deref()?).ok()?.to_owned()
        } else {
            let climbs = target.components().any(|part| part == Component::ParentDir);
            if !climbs {
                return Some(or_dot(normal(target)?));
            }
            normal(&folder?.0.join(target))?
        };
        let Some((folder, true)) = folder else {
            return Some(self.seen_at.join(to).into_os_string().into_vec());
        };
        let shared = folder.components().zip(to.components()).take_while(|(a, b)| a == b).count();
        let up = folder.components().skip(shared).map(|_| Component::ParentDir);
        Some(or_dot(up.chain(to.components().skip(shared)).collect()))
    }
}

/// `path` without `.` and `..`, or `None` if it climbs out of where it
/// begins.
fn normal(path: &Path) -> Option<PathBuf> {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir | Component::Prefix(_) => {}
            Component::ParentDir if normal.pop() => {}
            Component::ParentDir => return None,
            Component::RootDir | Component::Normal(_) => normal.push(part),
        }
    }
    Some(normal)
}

fn or_dot(path: PathBuf) -> Vec<u8> {
    let path = if path.as_os_str().is_empty() { PathBuf::from(".") } else { path };
    path.into_os_string().into_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(target: &str, folder: &str, is_sure: bool) -> Option<String> {
        let links = Links::new("/network/nas:/srv".into(), Some("/srv".into()));
        let text = links.text(target.as_bytes(), Some((Path::new(folder), is_sure)))?;
        Some(String::from_utf8(text).unwrap())
    }

    #[test]
    fn a_link_within_the_place_leads_to_the_same_file() {
        for (target, folder, expected) in [
            ("song", "music", "song"),
            ("./a//b/../c/", "music", "a/c"),
            (".", "music", "."),
            ("../song", "music/new", "../song"),
            ("../../photos/a", "music/new", "../../photos/a"),
            ("../new/a", "music/new", "a"),
            ("..", "music", ".."),
            ("../music", "music", "."),
            ("/srv/photos/a", "music", "../photos/a"),
            ("/srv/music/a", "music", "a"),
            ("/srv", "", "."),
        ] {
            assert_eq!(text(target, folder, true).as_deref(), Some(expected), "{target}");
        }
    }

    #[test]
    fn a_link_out_of_the_place_has_no_text() {
        for (target, folder) in [
            ("..", ""),
            ("../../a", "music"),
            ("a/../../..", "music"),
            ("../../srv/a", "music"),
            ("/etc/passwd", "music"),
            ("/srv/../etc/passwd", "music"),
            ("/srvs/a", "music"),
            ("/../srv/a", "music"),
            ("", "music"),
            ("a\0b", "music"),
        ] {
            assert_eq!(text(target, folder, true), None, "{target:?}");
            assert_eq!(text(target, folder, false), None, "{target:?}");
        }
        let nowhere = Links::new("/network/nas/media".into(), None);
        assert_eq!(nowhere.text(b"/media/a", Some((Path::new(""), true))), None);
        assert_eq!(nowhere.text(b"../a", None), None);
        assert_eq!(nowhere.text(b"a", None).as_deref(), Some(&b"a"[..]));
    }

    #[test]
    fn a_link_that_may_be_in_two_folders_climbs_out_of_neither() {
        for (target, folder, expected) in [
            ("../song", "music/new", "/network/nas:/srv/music/song"),
            ("/srv/photos/a", "music", "/network/nas:/srv/photos/a"),
            ("a/b", "music", "a/b"),
        ] {
            assert_eq!(text(target, folder, false).as_deref(), Some(expected), "{target}");
        }
    }

    #[test]
    fn no_text_climbs_after_it_went_down() {
        for target in ["a/../../b/../c", "a/b/../../../music/x/..", "../new/../a/./b"] {
            let text = text(target, "music/new", true).unwrap();
            let down = text.split('/').skip_while(|name| *name == "..");
            assert!(!down.clone().any(|name| name == ".."), "{target}: {text}");
        }
    }
}
