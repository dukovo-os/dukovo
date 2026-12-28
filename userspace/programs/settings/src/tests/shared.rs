// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of the shared folders, for alex, who shares one folder on the
//! network and one with Dana, and keeps places on other computers.

use acl::{Acl, Entry, NO_ID, Tag};
use file_work::ask::Ask;
use file_work::lines;
use file_work::network::{Address, Ask as AskNetwork, Kept, KeptList, Kind, Say, Why};
use file_work::plan::{Act, Whom};
use file_work::shared::{List, Mine, Off};
use file_work::testing::{Played, done};
use manifest::shares::{Share, Shares};

use super::*;

/// The people of the computer besides alex.
const DANA: u32 = 5001;

struct Sharing {
    stage: Stage,
    docd: Played,
}

fn place(kind: Kind, host: &str, user: Option<&str>, folder: &[&str]) -> Kept {
    let address = Address {
        kind,
        host: host.into(),
        port: None,
        user: user.map(str::to_owned),
        folder: folder.iter().map(|&name| name.to_owned()).collect(),
        from_top: false,
    };
    Kept { address, at: None, is_guest: false, has_password: None, name: None }
}

/// Lets Dana change what is in the folder at `path`.
fn let_dana_in(path: &Path) {
    let mut acl = Acl::from_mode(0o755);
    acl.set(Entry { tag: Tag::User, id: DANA, perm: 7 });
    acl.set(Entry { tag: Tag::Mask, id: NO_ID, perm: 7 });
    acl::write_access(path, &acl, 0o755).unwrap();
}

impl Sharing {
    /// The page, where the folders are shared and `places` kept, `off` is
    /// turned off, and `elevate` and `share` are scripts that do this.
    fn new(places: Vec<Kept>, off: Vec<Off>, elevate: &str, share: &str) -> Sharing {
        let folder = Folder::with("", "");
        let computer = folder.files().computer;
        let home = folder.path().to_owned();
        let at = |name: &str| home.join(name);
        let (lake, projects) = (at("Pictures/At the lake"), at("Projects"));
        for path in [&lake, &projects, &at("machine")] {
            fs::create_dir_all(path).unwrap();
        }
        let_dana_in(&projects);
        let me = sysapi::process::uid();
        let people =
            format!("alex:x:{me}:{me}::/users/alex:/s\ndana:x:{DANA}:{DANA}:Dana:/users/dana:/s\n");
        fs::write(&computer.household.passwd, people).unwrap();
        fs::write(&computer.household.group, "").unwrap();
        let text = |path: &Path| path.to_str().unwrap().to_owned();
        let by_me = vec![Mine { path: text(&projects), with: vec![DANA] }];
        let list = List { by_me, off, ..List::default() };
        fs::write(&computer.household.shared, serde_json::to_string(&list).unwrap()).unwrap();
        let share_of = Share {
            name: "lake".into(),
            folder: text(&lake),
            inode: None,
            comment: String::new(),
            read_only: true,
            smb: true,
            nfs: Vec::new(),
            nfs_sec: Vec::new(),
        };
        let shares = Shares { shares: vec![share_of] };
        fs::write(&computer.household.served, shares.to_toml()).unwrap();
        let kept = serde_json::to_string(&KeptList { places }).unwrap();
        fs::write(at("machine/places.json"), kept).unwrap();
        let machine = text(&at("machine"));
        program(&computer.elevate, &format!("cd {machine}\n{elevate}"));
        program(&computer.share, &format!("cd {machine}\n{share}"));
        let docd = Played::new(&at("machine"), |ask| match ask {
            Ask::Do(_) => vec![done(Some(3), Vec::new())],
            Ask::Undo { .. } => vec![done(None, Vec::new())],
            _ => Vec::new(),
        });
        let mut stage = Stage::opened(folder);
        stage.go("Shared folders");
        stage.until(|app| app.has(Role::Label, "At the lake"));
        Sharing { stage, docd }
    }

    /// What `name`, a script of the test, wrote down.
    fn told(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.stage.folder.path().join("machine").join(name)).ok()
    }
}

/// A remote-files that answers one ask with `say`, and gives what it was
/// asked.
fn remote_files(sharing: &Sharing, say: Say) -> std::thread::JoinHandle<AskNetwork> {
    let socket = sharing.stage.folder.path().join("machine/network");
    let listener = UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let asked = lines::read(&mut BufReader::new(stream.try_clone().unwrap()));
        lines::write(&mut stream, &say).unwrap();
        asked.unwrap().unwrap()
    })
}

/// Three places: one with a password that is kept, one without, and one of
/// a Unix computer.
fn three() -> Vec<Kept> {
    let media = place(Kind::Smb, "nas", Some("alex"), &["media"]);
    let backups = place(Kind::Smb, "nas", Some("alex"), &["backups"]);
    vec![
        Kept { has_password: Some(true), ..media },
        Kept { has_password: Some(false), ..backups },
        Kept { name: Some("Films".into()), ..place(Kind::Nfs, "attic", None, &["films"]) },
    ]
}

fn plain() -> Sharing {
    Sharing::new(three(), Vec::new(), "touch told", "touch told")
}

/// What the row of the folder `path` can do, by its place in it.
fn press(sharing: &mut Sharing, path: &str, at: usize) {
    sharing.stage.app.find_id((path.to_owned(), at)).perform(Action::Default);
    sharing.stage.app.settle();
}

/// The same for a folder of alex, whose sharing ends.
fn end(sharing: &mut Sharing, folder: &str) {
    let path = sharing.stage.folder.path().join(folder);
    press(sharing, path.to_str().unwrap(), 1);
}

#[test]
fn the_page_of_the_shared_folders_as_it_is_drawn() {
    let mut sharing = plain();
    let app = &mut sharing.stage.app;
    for said in [
        "Network, can look",
        "Dana, can change",
        "media on nas",
        "as alex, password kept",
        "as alex, asks each time",
        "Films",
        "without a name",
    ] {
        app.expect(Role::Label, said);
    }
    app.snapshot("shared-folders");
    app.check_accessibility();
}

#[test]
fn a_folder_that_people_here_have_is_shared_no_more_and_an_undo_brings_it_back() {
    let mut sharing = plain();
    end(&mut sharing, "Projects");
    let Ask::Do(work) = sharing.docd.asked() else { panic!("it is a work of docd's") };
    let projects = sharing.stage.folder.path().join("Projects");
    let Act::Share(rights) = &work.act else { panic!("{:?}", work.act) };
    assert_eq!(rights[projects.to_str().unwrap()].out, [Whom::Person(DANA)]);
    sharing.stage.until(|app| app.has(Role::Status, "Projects is no longer shared"));
    assert_eq!(sharing.told("told"), None, "no administrator is asked");
    sharing.stage.app.click(Role::Button, "Undo");
    sharing.stage.app.settle();
    assert_eq!(sharing.docd.asked(), Ask::Undo { act: 3 });
}

#[test]
fn a_folder_goes_off_the_network_when_an_administrator_lets_it() {
    let mut sharing = Sharing::new(Vec::new(), Vec::new(), "echo \"$*\" > told", "");
    sharing.stage.app.expect(Role::Label, "No place on another computer is kept");
    end(&mut sharing, "Pictures/At the lake");
    sharing.stage.until(|app| app.has(Role::Status, "At the lake is no longer shared"));
    assert_eq!(sharing.told("told").as_deref(), Some("share remove -- lake\n"));
    assert!(sharing.docd.was_left_alone(), "nobody here had rights to it");
    sharing.stage.app.expect_none(Role::Button, "Undo");
}

#[test]
fn a_folder_stays_shared_when_the_administrator_says_no() {
    let refuses = "echo 'share: the file is damaged' >&2; exit 1";
    let mut sharing = Sharing::new(Vec::new(), Vec::new(), refuses, "");
    end(&mut sharing, "Pictures/At the lake");
    let why = "At the lake is still shared: share: the file is damaged";
    sharing.stage.until(|app| app.has(Role::Alert, why));
}

#[test]
fn whoever_closes_the_administrators_prompt_knows_that_nothing_changed() {
    let closes = "echo 'elevate: no password was typed' >&2; touch told; exit 1";
    let mut sharing = Sharing::new(Vec::new(), Vec::new(), closes, "");
    end(&mut sharing, "Pictures/At the lake");
    assert!(sharing.told("told").is_some());
    sharing.stage.app.expect_none(Role::Alert, "At the lake is still shared");
    sharing.stage.app.expect(Role::Label, "Network, can look");
}

#[test]
fn a_place_is_forgotten_or_it_says_why_not() {
    let mut sharing = plain();
    let heard = remote_files(&sharing, Say::Failed(Why::NoAnswer));
    press(&mut sharing, "/network/nas/backups", 0);
    assert_eq!(heard.join().unwrap(), AskNetwork::Forget("/network/nas/backups".into()));
    let said = "The place on nas was not forgotten: nas does not answer";
    sharing.stage.until(|app| app.has(Role::Alert, said));
}

#[test]
fn a_sharing_password_is_set_with_the_one_the_person_signs_in_with() {
    let script = "cat > typed; echo 'It is a common one.' >&2; echo 'It is set.' >&2";
    let mut sharing = Sharing::new(Vec::new(), Vec::new(), "", script);
    let app = &mut sharing.stage.app;
    app.click(Role::Button, "Set your sharing password...");
    app.settle();
    app.check_accessibility();
    app.snapshot("shared-password");
    for (field, typed) in [
        ("The password you sign in with", "mine"),
        ("New sharing password", "lake house"),
        ("The same again", "lake hose"),
    ] {
        app.click(Role::PasswordField, field);
        app.type_text(typed);
    }
    app.click(Role::Button, "Set password");
    app.settle();
    let wrong = app.find(Role::PasswordField, "The same again").description();
    assert_eq!(wrong, "This is not the same as the line above");
    assert_eq!(sharing.told("typed"), None);
    let app = &mut sharing.stage.app;
    app.click(Role::PasswordField, "The same again");
    app.press("ctrl+a");
    app.type_text("lake house");
    app.click(Role::Button, "Set password");
    sharing
        .stage
        .until(|app| app.has(Role::Status, "Your sharing password is set. It is a common one."));
    assert_eq!(sharing.told("typed").as_deref(), Some("mine\nlake house\n"));
    sharing.stage.app.expect_none(Role::Button, "Set password");
}

#[test]
fn a_sharing_password_that_is_refused_says_why_and_can_be_typed_again() {
    let script = "echo 'share: the password is wrong' >&2; exit 1";
    let mut sharing = Sharing::new(Vec::new(), Vec::new(), "", script);
    let app = &mut sharing.stage.app;
    app.click(Role::Button, "Set your sharing password...");
    app.settle();
    for field in ["The password you sign in with", "New sharing password", "The same again"] {
        app.click(Role::PasswordField, field);
        app.type_text("x");
    }
    app.press("Enter");
    sharing.stage.until(|app| app.has(Role::Alert, "the password is wrong"));
    assert!(sharing.stage.app.find(Role::Button, "Set password").is_enabled());
}

#[test]
fn whoever_may_not_connect_is_told_so() {
    let mut sharing = Sharing::new(Vec::new(), vec![Off::Connecting], "", "");
    let connect = sharing.stage.app.find(Role::Button, "Connect to one...");
    assert!(!connect.is_enabled());
    assert!(sharing.stage.app.find(Role::Button, "Share a folder...").is_enabled());
}
