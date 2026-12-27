// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way to a file through the links on it, one name at a time. The kernel
//! says where a path leads in the end. Here is asked what it goes by, or
//! whether it goes where nothing is to be asked.

use std::fs;

use file_work::{join, split};

/// How many links are followed on the way to a file, as the kernel does.
const LINKS_MAX: usize = 40;

/// The way that a path takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Way {
    /// The links on it, each by its real path.
    pub links: Vec<String>,
    /// The real path of what is at its end, there or not.
    pub end: String,
}

/// The way of `path`, or none if a link on it leads to a place at which it
/// `stops`: nothing there is looked at. One that goes round in links ends at
/// the last that is followed.
#[must_use]
pub fn way(path: &str, stops: impl Fn(&str) -> bool) -> Option<Way> {
    let parts = |path: &str| path.split('/').rev().map(str::to_owned).collect::<Vec<_>>();
    let mut rest = parts(path);
    let (mut at, mut links) = (String::from("/"), Vec::new());
    while let Some(part) = rest.pop() {
        match &*part {
            "" | "." => continue,
            ".." => {
                at = split(&at).map_or_else(|| "/".to_owned(), |(folder, _)| folder.to_owned());
                continue;
            }
            _ => {}
        }
        let next = join(&at, &part);
        // Where the path itself begins is known to whoever asks.
        if !links.is_empty() && stops(&next) {
            return None;
        }
        let target = fs::read_link(&next).ok().filter(|_| links.len() < LINKS_MAX);
        let Some(target) = target.as_ref().and_then(|target| target.to_str()) else {
            at = next;
            continue;
        };
        if target.starts_with('/') {
            "/".clone_into(&mut at);
        }
        rest.extend(parts(target));
        links.push(next);
    }
    Some(Way { links, end: at })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let folder =
                std::env::temp_dir().join(format!("docd-way-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Scratch(folder.canonicalize().unwrap())
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_owned()
        }

        fn link(&self, name: &str, to: &str) -> String {
            symlink(to, self.0.join(name)).unwrap();
            self.path(name)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_link_to_another_computer_is_known_without_asking_it() {
        let scratch = Scratch::new("away");
        fs::write(scratch.path("a.png"), "").unwrap();
        // Nothing is at `server`, as with one that does not answer.
        let server = scratch.path("server");
        let leads = |path: &str| way(path, |at| at.starts_with(&server)).is_none();
        let share = scratch.link("share", &format!("{server}/share"));
        assert!(leads(&format!("{share}/c.png")));
        assert!(leads(&scratch.link("b.png", "none/.././share/b.png")));
        let here = [
            scratch.path("a.png"),
            scratch.path("none"),
            scratch.link("own.png", "a.png"),
            scratch.link("round", "round"),
        ];
        for here in here {
            assert!(!leads(&here), "{here}");
        }
    }

    #[test]
    fn a_way_has_each_link_and_the_end_there_or_not() {
        let scratch = Scratch::new("links");
        fs::create_dir_all(scratch.path("home/x")).unwrap();
        let first = scratch.link("home/settings", "x/../../dotfiles");
        let second = scratch.link("dotfiles", &scratch.path("kept"));
        let way = way(&scratch.path("home/settings/desktop.json"), |_| false).unwrap();
        assert_eq!(way.links, [first, second]);
        assert_eq!(way.end, scratch.path("kept/desktop.json"));
    }
}
