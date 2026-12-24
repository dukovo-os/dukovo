// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use core::cell::RefCell;

use super::*;

const ALICE: u32 = 1000;
const BOB: u32 = 1001;

/// A tree of files by path, each with where it leads if it is a link.
#[derive(Clone, Default)]
struct Tree(Rc<RefCell<BTreeMap<String, (Part, String)>>>);

impl Tree {
    /// A tree with root's `/`, `/system`, `/system/settings` and `/shared`,
    /// and alice's `/shared/web` with `html` in it.
    fn new() -> Tree {
        let tree = Tree::default();
        for path in ["/", "/system", "/system/settings", "/shared"] {
            tree.put(path, Kind::Folder, 0, 0o755);
        }
        for path in ["/shared/web", "/shared/web/html"] {
            tree.put(path, Kind::Folder, ALICE, 0o755);
        }
        tree
    }

    fn put(&self, path: &str, kind: Kind, owner: u32, mode: u32) {
        self.0.borrow_mut().insert(path.into(), (Part { kind, owner, mode }, String::new()));
    }

    fn link(&self, path: &str, owner: u32, target: &str) {
        let part = Part { kind: Kind::Link, owner, mode: 0o777 };
        self.0.borrow_mut().insert(path.into(), (part, target.into()));
    }

    fn walk(&self, path: &str, rule: Rule) -> Result<End<At>, String> {
        walk(|| Ok(At { tree: self.clone(), path: String::new() }), path, rule, false)
    }

    fn make(&self, path: &str) -> Result<End<At>, String> {
        let root = || Ok(At { tree: self.clone(), path: String::new() });
        walk(root, path, Rule::Service { user: 0 }, true)
    }

    fn has(&self, path: &str) -> bool {
        self.0.borrow().contains_key(path)
    }
}

/// An open folder of a [`Tree`].
#[derive(Debug)]
struct At {
    tree: Tree,
    path: String,
}

impl core::fmt::Debug for Tree {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Tree")
    }
}

impl Folder for At {
    fn this(&self) -> Result<Part, String> {
        let path = if self.path.is_empty() { "/" } else { &self.path };
        Ok(self.tree.0.borrow()[path].0)
    }

    fn look(&self, name: &str) -> Result<Option<Part>, String> {
        let path = format!("{}/{name}", self.path);
        Ok(self.tree.0.borrow().get(&path).map(|(part, _)| *part))
    }

    fn enter(&self, name: &str) -> Result<At, String> {
        match self.look(name)? {
            Some(part) if part.kind == Kind::Folder => {
                Ok(At { tree: self.tree.clone(), path: format!("{}/{name}", self.path) })
            }
            _ => Err("not a directory".into()),
        }
    }

    fn target(&self, name: &str) -> Result<String, String> {
        Ok(self.tree.0.borrow()[&format!("{}/{name}", self.path)].1.clone())
    }

    fn make(&self, name: &str) -> Result<(), String> {
        self.tree.put(&format!("{}/{name}", self.path), Kind::Folder, 0, 0o755);
        Ok(())
    }
}

const GIVEN: Rule = Rule::Container { asker: Some(ALICE) };
const UNKNOWN: Rule = Rule::Container { asker: None };
const ROOTS: Rule = Rule::Service { user: 0 };

#[test]
fn a_containers_folder_is_reached_through_no_link() {
    let tree = Tree::new();
    let end = tree.walk("/shared/web/html", GIVEN).unwrap();
    assert_eq!((end.name.as_str(), end.path.as_str()), ("html", "/shared/web/html"));
    assert_eq!((end.folder.path.as_str(), end.kind), ("/shared/web", Kind::Folder));
    // The folder swapped for a link, whoever asked for it.
    tree.link("/shared/web/html", ALICE, "/system/settings");
    for rule in [GIVEN, UNKNOWN] {
        let refused = tree.walk("/shared/web/html", rule).unwrap_err();
        assert_eq!(refused, "/shared/web/html is a symbolic link: give the folder it leads to");
    }
    // A folder on the way, and a link that root made.
    let tree = Tree::new();
    tree.put("/system/settings/html", Kind::Folder, 0, 0o755);
    tree.link("/shared/web", 0, "/system/settings");
    let refused = tree.walk("/shared/web/html", UNKNOWN).unwrap_err();
    assert!(refused.starts_with("/shared/web is a symbolic link"), "{refused}");
}

#[test]
fn a_containers_folder_stays_roots_and_the_askers() {
    let tree = Tree::new();
    tree.put("/shared/web", Kind::Folder, BOB, 0o755);
    let refused = tree.walk("/shared/web/html", GIVEN).unwrap_err();
    assert_eq!(refused, "/shared/web belongs to an account other than root and the asker");
    // The end itself too, and a mode that lets others in.
    let tree = Tree::new();
    tree.put("/shared/web/html", Kind::Folder, BOB, 0o755);
    assert!(tree.walk("/shared/web/html", GIVEN).unwrap_err().starts_with("/shared/web/html b"));
    tree.put("/shared/web/html", Kind::Folder, ALICE, 0o775);
    let refused = tree.walk("/shared/web/html", GIVEN).unwrap_err();
    assert_eq!(refused, "/shared/web/html may be changed by its group or by others");
    // A file that names nobody says nothing of owners.
    assert!(tree.walk("/shared/web/html", UNKNOWN).is_ok());
}

#[test]
fn a_container_is_given_no_pipe_and_no_socket() {
    let tree = Tree::new();
    tree.put("/shared/web/html", Kind::Other, ALICE, 0o644);
    let refused = tree.walk("/shared/web/html", UNKNOWN).unwrap_err();
    assert_eq!(refused, "/shared/web/html is a pipe or a socket, which no container is given");
    assert!(tree.walk("/shared/web/html", ROOTS).is_ok());
}

#[test]
fn a_service_follows_the_links_that_root_made() {
    let tree = Tree::new();
    tree.link("/etc", 0, "system/settings");
    tree.put("/system/settings/web", Kind::File, 0, 0o644);
    let end = tree.walk("/etc/web", ROOTS).unwrap();
    assert_eq!((end.path.as_str(), end.kind), ("/system/settings/web", Kind::File));
    // Relative with `..`, and absolute.
    tree.link("/system/other", 0, "../etc/web");
    assert_eq!(tree.walk("/system/other", ROOTS).unwrap().path, "/system/settings/web");
    tree.link("/system/other", 0, "/etc/./web");
    assert_eq!(tree.walk("/system/other", ROOTS).unwrap().path, "/system/settings/web");
    tree.link("/system/round", 0, "round");
    assert!(tree.walk("/system/round", ROOTS).unwrap_err().contains("more than 40"));
}

#[test]
fn a_service_follows_no_link_that_a_person_may_have_made() {
    let tree = Tree::new();
    tree.link("/shared/web/html", ALICE, "/system/settings");
    let refused = tree.walk("/shared/web/html", ROOTS).unwrap_err();
    assert!(refused.starts_with("/shared/web/html is a symbolic link in a folder"), "{refused}");
    // Nor one in root's folder that is reached through a person's.
    let tree = Tree::new();
    tree.put("/shared/web/html", Kind::Folder, 0, 0o755);
    tree.link("/shared/web/html/x", 0, "/system/settings");
    assert!(tree.walk("/shared/web/html/x", ROOTS).is_err());
    // Nor one where everyone may put a name.
    let tree = Tree::new();
    tree.put("/shared", Kind::Folder, 0, 0o1777);
    tree.link("/shared/web", BOB, "/system/settings");
    assert!(tree.walk("/shared/web", ROOTS).is_err());
    // A service that acts for the person goes where their own links lead.
    let tree = Tree::new();
    tree.link("/shared/web/html", ALICE, "/system/settings");
    let end = tree.walk("/shared/web/html", Rule::Service { user: ALICE }).unwrap();
    assert_eq!(end.path, "/system/settings");
}

#[test]
fn a_folder_is_made_where_its_path_says_and_nowhere_else() {
    let tree = Tree::new();
    let end = tree.make("/shared/web/a/b").unwrap();
    assert_eq!(end.made.map(|made| made.path).as_deref(), Some("/shared/web/a/b"));
    assert!(tree.has("/shared/web/a/b"));
    // One that is there is not made, so not given to anyone.
    assert!(tree.make("/shared/web/a/b").unwrap().made.is_none());
    // A person's link leads the making nowhere.
    tree.link("/shared/web/out", ALICE, "/system");
    assert!(tree.make("/shared/web/out/new").is_err());
    assert!(!tree.has("/system/new"));
}

#[test]
fn a_missing_part_is_named() {
    let refused = Tree::new().walk("/shared/gone/html", UNKNOWN).unwrap_err();
    assert_eq!(refused, "/shared/gone is not there");
    let tree = Tree::new();
    tree.put("/shared/web", Kind::File, ALICE, 0o644);
    let refused = tree.walk("/shared/web/html", UNKNOWN).unwrap_err();
    assert_eq!(refused, "/shared/web: not a directory");
}
