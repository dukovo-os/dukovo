// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that shares a folder, with a docd and an elevate that are played.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::{fs, iter};

use acl::{Acl, Entry, NO_ID, Tag};
use dukui::access::Role;
use dukui::testing::TestApp;
use file_kit::places::Where;
use file_kit::work::Docd;
use file_work::ask::{Ask, Work};
use file_work::plan::{Act, Rights};
use file_work::testing::{Played, done};

use super::*;
use crate::scratch::Scratch;
use crate::window::tests::{atlas_of, wait_for};

const DANA: u32 = 5001;
const FAMILY: u32 = 5050;
const SHEET: &str = "Share “At the lake”";

/// A window at the pictures of alex, whose home is closed to others, and the
/// docd and the elevate that it asks.
struct Stage {
    app: TestApp,
    home: Scratch,
    docd: Played,
}

impl Stage {
    /// One where `elevate` is a script that does this.
    fn new(elevate: &str) -> Stage {
        let home = Scratch::of_alex();
        let me = sysapi::process::uid();
        home.folder("Pictures/At the lake");
        home.write(
            ".others/passwd",
            &format!(
                "alex:x:{me}:{me}::/users/alex:/s\ndana:x:5001:5001:Dana:/users/dana:/s\n\
                 kim:x:5002:5002:Kim:/users/kim:/s\n"
            ),
        );
        home.write(".others/group", "family:x:5050:alex,dana,kim\n");
        let script = home.path(".others/elevate");
        fs::write(&script, format!("#!/bin/sh\ncd {}\n{elevate}\n", home.path(".others"))).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(home.path(""), fs::Permissions::from_mode(0o700)).unwrap();
        let docd = Played::new(&home, |ask| match ask {
            Ask::Do(_) => vec![done(None, Vec::new())],
            _ => Vec::new(),
        });
        let ways = Ways {
            me,
            computer: "alex-pc".into(),
            shares: home.path(".others/shares.toml").into(),
            share: home.path(".others/share").into(),
            elevate: script.into(),
        };
        let common = home.common().with_ways(ways).served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path("Pictures")));
        app.resize(850, 760);
        app.settle();
        Stage { app, home, docd }
    }

    /// Opens the sheet for the pictures from the lake.
    fn share(&mut self, does: Does) {
        self.app.click(Role::Row, "At the lake");
        self.app.run(AtlasCommand::Key(does));
        self.app.settle();
        self.app.expect(Role::Dialog, SHEET);
        self.app.check_accessibility();
    }

    /// Picks `name` from the menu of those who can be added.
    fn add(&mut self, name: &str) {
        self.app.click(Role::PopupButton, "Add a person or group…");
        self.app.settle();
        self.app.click(Role::MenuItem, name);
        self.app.settle();
    }

    /// The rights that docd is asked for: of the pictures and of the home,
    /// where they change.
    fn asked(&self) -> [Rights; 2] {
        loop {
            if let Ask::Do(Work { act: Act::Share(each), items, .. }) = self.docd.asked() {
                assert!(items.items.iter().all(|item| item.seen.is_some()));
                let of = |folder| each.get(&self.home.path(folder)).cloned().unwrap_or_default();
                return ["Pictures/At the lake", ""].map(of);
            }
        }
    }

    /// Whether docd was asked to do nothing.
    fn did_nothing(&self) -> bool {
        iter::from_fn(|| self.docd.asked_yet()).all(|ask| !matches!(ask, Ask::Do(_)))
    }

    /// What elevate was told, if it was run.
    fn told(&self) -> Option<String> {
        fs::read_to_string(self.home.path(".others/told")).ok()
    }
}

fn is_disabled(app: &mut TestApp, name: &str) -> bool {
    !app.find(Role::Button, name).is_enabled()
}

#[test]
fn a_folder_is_shared_with_people_here_and_the_way_to_it_opened() {
    let mut stage = Stage::new("touch told");
    stage.share(Does::Share);
    assert!(is_disabled(&mut stage.app, "Share"), "with nobody");
    stage.add("Dana");
    stage.add("family");
    stage.app.expect(Role::Label, "Can open it from Shared with me");
    stage.app.expect(Role::Label, "3 people");
    stage.app.expect(Role::Label, "It is in the folder alex, which is closed to them.");
    stage.app.click(Role::ComboBox, "family");
    stage.app.click(Role::ListItem, "Can change");
    stage.app.settle();
    stage.app.check_accessibility();
    stage.app.find(Role::Dialog, SHEET).snapshot("share-people");
    stage.app.click(Role::Button, "Share");
    stage.app.settle();
    stage.app.expect_none(Role::Dialog, SHEET);
    let (dana, family) = (Whom::Person(DANA), Whom::People(FAMILY));
    let [lake, home] = stage.asked();
    assert_eq!((lake.may, lake.inside), (vec![(dana, May::Read), (family, May::Change)], true));
    assert_eq!((home.may, home.inside), (vec![(dana, May::Pass), (family, May::Pass)], false));
    assert_eq!(stage.told(), None, "no administrator is needed for people here");
}

#[test]
fn a_folder_is_shared_on_the_network_by_an_administrator() {
    let mut stage = Stage::new(r#"echo "$*" > told"#);
    stage.share(Does::ShareOnNetwork);
    stage.app.expect(Role::Label, r"\\alex-pc\At the lake");
    stage.app.click(Role::CheckBox, "Linux and Unix");
    stage.app.settle();
    stage.app.expect(Role::Label, "alex-pc:/At the lake");
    stage.app.check_accessibility();
    stage.app.find(Role::Dialog, SHEET).snapshot("share-network");
    stage.app.click(Role::Button, "Share");
    stage.app.settle();
    stage.app.expect_none(Role::Dialog, SHEET);
    let told = format!(
        "share set --read-only --nfs here -- At the lake {}\n",
        stage.home.path("Pictures/At the lake")
    );
    assert_eq!(stage.told(), Some(told));
    assert!(stage.did_nothing(), "nothing changes for people here");
}

#[test]
fn nothing_is_shared_when_the_administrator_says_no() {
    let mut stage = Stage::new("touch told; echo 'elevate: canceled' >&2; exit 1");
    stage.share(Does::ShareOnNetwork);
    stage.add("Dana");
    stage.app.click(Role::Button, "Share");
    stage.app.settle();
    assert!(stage.told().is_some());
    stage.app.expect(Role::Dialog, SHEET);
    stage.app.expect(Role::Label, "elevate: canceled");
    assert!(stage.did_nothing());
    assert!(!is_disabled(&mut stage.app, "Share"), "it can be tried again");
}

#[test]
fn a_name_that_the_network_does_not_take_is_said_beside_its_field() {
    let mut stage = Stage::new("touch told");
    stage.share(Does::ShareOnNetwork);
    stage.app.click(Role::TextField, "Its name there");
    stage.app.press("ctrl+a");
    stage.app.type_text("a:b");
    stage.app.settle();
    let field = stage.app.find(Role::TextField, "Its name there");
    assert!(field.description().contains("none of"), "{:?}", field.description());
    assert!(is_disabled(&mut stage.app, "Share"));
    stage.app.expect_none(Role::Label, r"\\alex-pc\a:b");
}

#[test]
fn a_folder_that_is_shared_on_the_network_has_the_mark() {
    let mut stage = Stage::new("touch told");
    let mark = |app: &mut TestApp| app.has(Role::RowHeader, "Shared with others, At the lake");
    assert!(!mark(&mut stage.app));
    let lake = stage.home.path("Pictures/At the lake");
    let share = format!("[[share]]\nname = \"lake\"\nfolder = \"{lake}\"\n");
    stage.home.write(".others/shares.toml", &share);
    wait_for(&mut stage.app, "the mark", mark);
}

#[test]
fn at_another_network_a_shared_folder_opens_only_if_somebody_says_so() {
    let mut stage = Stage::new(r#"echo "$*" > told"#);
    let lake = stage.home.path("Pictures/At the lake");
    let shares = format!(
        "[[share]]\nname = \"lake\"\nfolder = \"{lake}\"\n\
         [[share]]\nname = \"films\"\nfolder = \"/shared/films\"\n"
    );
    stage.home.write(".others/shares.toml", &shares);
    let share = stage.home.path(".others/share");
    fs::write(&share, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&share, fs::Permissions::from_mode(0o755)).unwrap();

    stage.share(Does::ShareOnNetwork);
    let films = "films is shared already, and opens on this network with it.";
    stage.app.expect(Role::Label, "Computers on the network that you are on now cannot open it");
    stage.app.expect_none(Role::Label, films);
    assert!(is_disabled(&mut stage.app, "Share"), "it is shared as it was");
    // People here are another matter, and open nothing.
    stage.add("Dana");
    stage.app.click(Role::Button, "Share");
    stage.app.settle();
    assert_eq!((stage.told(), stage.did_nothing()), (None, false));

    stage.share(Does::ShareOnNetwork);
    stage.app.click(Role::CheckBox, "Open it for them too");
    stage.app.expect(Role::Label, films);
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "Share");
    stage.app.settle();
    assert_eq!(stage.told(), Some(format!("share set -- lake {lake}\n")));
}

/// Gives the folder at `path` the rights that a job would: Dana may do there
/// what `perm` says.
fn let_dana(path: &str, perm: u8) {
    let mut list = Acl::from_mode(0o700);
    list.set(Entry { tag: Tag::User, id: DANA, perm });
    list.set(Entry { tag: Tag::Mask, id: NO_ID, perm: 7 });
    acl::write_access(Path::new(path), &list, 0o700).unwrap();
}

/// The boot test atlas-sharing presses these keys, and sees what comes of
/// it.
#[test]
fn keys_alone_share_a_folder_and_take_it_back() {
    let mut stage = Stage::new(r#"echo "$*" > told"#);
    let lake = stage.home.path("Pictures/At the lake");
    stage.app.type_text("At the");
    let shares = |stage: &mut Stage, keys: &[&str]| {
        for key in ["Shift+F10", "s", "Enter"].iter().chain(keys) {
            stage.app.press(key);
            stage.app.settle();
        }
        stage.app.expect_none(Role::Dialog, SHEET);
    };
    let changed = |stage: &Stage| stage.asked().map(|rights| (rights.may, rights.out));
    let dana = Whom::Person(DANA);

    shares(&mut stage, &["Space", "Enter", "Tab", "Tab", "Tab", "Enter"]);
    let let_in = [May::Read, May::Pass].map(|may| (vec![(dana, may)], vec![]));
    assert_eq!(changed(&stage), let_in);
    let_dana(&lake, 5);
    let_dana(&stage.home.path(""), 1);

    shares(&mut stage, &["Down", "Down", "Enter", "Tab", "Tab", "Tab", "Enter"]);
    assert_eq!(changed(&stage), [(vec![(dana, May::Change)], vec![]), (vec![], vec![])]);
    let_dana(&lake, 7);

    shares(&mut stage, &["Down", "End", "Enter", "Tab", "Tab", "Enter"]);
    assert_eq!(changed(&stage), [(vec![], vec![dana]), (vec![], vec![dana])]);
    acl::write_access(Path::new(&lake), &Acl::from_mode(0o700), 0o700).unwrap();

    shares(&mut stage, &["Tab", "Space", "Tab", "Enter"]);
    assert_eq!(stage.told(), Some(format!("share set --read-only -- At the lake {lake}\n")));
}
