// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The place Network and the rows of the sidebar for what others have. The
//! test itself tells of the places and the computers; a remote-files is
//! played where it is asked for something.

use std::collections::VecDeque;
use std::fs;
use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dukui::access::Role;

use dukui::style::Scheme;
use dukui::testing::{TestApp, Variants};
use dukui::widget::Direction;
use file_work::lines;
use file_work::network::{Connect, Kept, KeptList, Kind, Typed};
use file_work::testing::PATIENCE;

use super::*;
use crate::kept::Kept as KeptLooks;
use crate::pane::Left;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use crate::window::tests::atlas_of;

/// A remote-files that gives the answers it was given, in turn.
pub(crate) struct Played {
    asked: Arc<Mutex<Vec<Ask>>>,
    says: Arc<Mutex<VecDeque<Say>>>,
}

impl Played {
    fn new(home: &Scratch) -> Played {
        home.folder(".others");
        let listener = UnixListener::bind(home.path(".others/network")).unwrap();
        let played = Played { asked: Arc::default(), says: Arc::default() };
        let (asked, says) = (Arc::clone(&played.asked), Arc::clone(&played.says));
        thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let (asked, says) = (Arc::clone(&asked), Arc::clone(&says));
                thread::spawn(move || answer(&stream, &asked, &says));
            }
        });
        played
    }

    /// It answers `say` to what it is asked next that has no answer yet.
    pub(crate) fn says(&self, say: Say) {
        self.says.lock().unwrap().push_back(say);
    }

    /// What it was asked.
    pub(crate) fn asked(&self) -> Vec<Ask> {
        self.asked.lock().unwrap().clone()
    }

    /// Waits until it was asked something that has no answer yet. The window
    /// doesn't settle before the answer comes, so it is left alone.
    pub(crate) fn wait_until_asked(&self) {
        let begun = Instant::now();
        while self.asked().is_empty() {
            assert!(begun.elapsed() < PATIENCE, "not asked");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The last thing that it was asked to connect to.
    pub(crate) fn connects(&self) -> Connect {
        match self.asked().pop() {
            Some(Ask::Connect(connect) | Ask::Shares(connect)) => connect,
            other => panic!("it was asked for {other:?}"),
        }
    }
}

/// Answers what is asked over `stream`. What has no answer yet waits.
fn answer(stream: &UnixStream, asked: &Mutex<Vec<Ask>>, says: &Mutex<VecDeque<Say>>) {
    let (mut to, mut from) = (stream, BufReader::new(stream));
    while let Ok(Some(ask)) = lines::read::<Ask>(&mut from) {
        asked.lock().unwrap().push(ask);
        let begun = Instant::now();
        while begun.elapsed() < PATIENCE {
            if let Some(say) = says.lock().unwrap().pop_front() {
                // Whoever asked may have given it up.
                let _ = lines::write(&mut to, &say);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// A window of somebody who knows other computers.
pub(crate) struct Stage {
    pub(crate) app: TestApp,
    pub(crate) home: Scratch,
    pub(crate) other: Played,
}

impl Stage {
    /// One at `at`, for the person whose home is `home`.
    pub(crate) fn at(home: Scratch, at: Where) -> Stage {
        let (other, common) = (Played::new(&home), home.common());
        let app = App::new("org.dukovo.atlas.test")
            .model_with(move || common)
            .model_with(|| Pictured::new(Shared::of_app()))
            .model_with(KeptLooks::default)
            .window(move || Atlas::at(at.clone(), Left::default()).window());
        let mut app = TestApp::new(app);
        let network = home.network();
        app.stream(("file-kit.places", network.clone()));
        app.stream(("file-kit.computers", network));
        app.resize(850, 640);
        app.settle();
        Stage { app, home, other }
    }

    /// These places are kept from now on, as the file says that has them.
    pub(crate) fn keeps(&self, places: &[Place]) {
        let kept = places.iter().filter(|place| place.is_kept).map(|place| Kept {
            address: place.address.clone(),
            at: None,
            is_guest: false,
            has_password: Some(true),
            name: place.name.clone(),
        });
        let list = KeptList { places: kept.collect() };
        self.home.write(".others/places.json", &serde_json::to_string(&list).unwrap());
    }

    /// remote-files says from now on that the places stand like this, and
    /// those that are kept are in the file.
    pub(crate) fn places(&mut self, places: &[Place]) {
        self.keeps(places);
        let key = ("file-kit.places", self.home.network());
        let mut stream = self.app.stream(key);
        stream.connect();
        stream.send(Arc::<[Place]>::from(places));
        self.app.settle();
    }

    /// These computers share files from now on.
    pub(crate) fn computers(&mut self, computers: &[Computer]) {
        let key = ("file-kit.computers", self.home.network());
        let mut stream = self.app.stream(key);
        stream.connect();
        stream.send(Arc::<[Computer]>::from(computers));
        self.app.settle();
    }

    /// Runs the window until `is_there`, which takes its own time.
    pub(crate) fn wait(&mut self, what: &str, mut is_there: impl FnMut(&mut Stage) -> bool) {
        let begun = Instant::now();
        while !is_there(self) {
            assert!(begun.elapsed() < PATIENCE, "{what}");
            thread::sleep(Duration::from_millis(10));
            self.app.settle();
        }
    }

    /// Compares the pictures of the element `name` alone, since the rest of
    /// the window says what there is on the computer of the test.
    pub(crate) fn pictures(&mut self, role: Role, name: &str, picture: &str) {
        let small = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight);
        let large = Variants::one(Scheme::Light, 200, Direction::RightToLeft);
        let looks = Variants::DEFAULT.union(small).union(large);
        self.app.find(role, name).snapshot_in(picture, looks);
    }

    /// The window's title, as a person reads it.
    pub(crate) fn title(&mut self) -> String {
        self.app.window(0).title().replace(['\u{2068}', '\u{2069}'], "")
    }
}

/// The place that `typed` leads to, kept, as it stands with `state`.
pub(crate) fn place(typed: &str, state: State) -> Place {
    let Typed::Folder(address) = Typed::read(typed) else { panic!("{typed}") };
    let kept = Kept { address, at: None, is_guest: false, has_password: Some(true), name: None };
    let is_there = state == State::Connected;
    Place {
        state,
        protocol: is_there.then(|| "SMB 3.1.1".to_owned()),
        is_encrypted: is_there,
        ..kept.place().unwrap()
    }
}

pub(crate) fn computer(name: &str, offers: Kind, is_windows: bool) -> Computer {
    let host = name.split(' ').next().unwrap().to_lowercase();
    Computer { name: name.into(), host, at: None, is_windows, offers: vec![(offers, None)] }
}

fn four() -> [Computer; 4] {
    [
        computer("nas", Kind::Smb, false),
        computer("Danas laptop", Kind::Smb, true),
        computer("studio", Kind::Sftp, false),
        computer("attic", Kind::Nfs, false),
    ]
}

fn two() -> [Place; 2] {
    [place("smb://nas/media", State::Connected), place("smb://nas/backups", State::Unreachable)]
}

#[test]
fn network_shows_the_places_and_the_computers_that_share_files() {
    let mut stage = Stage::at(Scratch::new(), Where::Network);
    stage.places(&two());
    stage.computers(&four());
    let app = &mut stage.app;
    app.expect(Role::GridCell, "backups on nas, Not reachable now");
    app.expect(Role::GridCell, "studio");
    app.expect(Role::TreeItem, "media on nas");
    app.check_accessibility();
    stage.pictures(Role::Grid, "Places and computers", "network");
}

#[test]
fn what_is_typed_picks_among_the_places_and_the_computers() {
    let mut stage = Stage::at(Scratch::new(), Where::Network);
    stage.places(&two());
    stage.computers(&four());
    stage.app.press("ctrl+f");
    stage.app.type_text("med");
    stage.app.settle();
    stage.app.expect(Role::GridCell, "media on nas");
    stage.app.expect_none(Role::GridCell, "backups on nas");
    stage.app.expect_none(Role::GridCell, "studio");
}

#[test]
fn a_network_with_nothing_on_it_says_how_to_go_on() {
    let mut stage = Stage::at(Scratch::new(), Where::Folder(NETWORK.into()));
    assert_eq!(stage.title(), "Network", "the folder of all places is that place");
    stage.places(&[]);
    stage.app.expect_none(Role::Heading, "No computers found on this network");
    stage.computers(&[]);
    stage.app.expect(Role::Heading, "No computers found on this network");
    stage.app.check_accessibility();
}

#[test]
fn who_may_not_connect_sees_no_network() {
    let home = Scratch::new();
    home.write(".others/shared.json", r#"{"off":["connecting"]}"#);
    let mut stage = Stage::at(home, Where::Network);
    stage.wait("no page", |stage| {
        stage.app.has(Role::Heading, "You cannot connect to other computers")
    });
    stage.app.expect_none(Role::TreeItem, "Network");
}

#[test]
fn a_place_is_left_named_and_forgotten_where_it_shows() {
    let mut stage = Stage::at(Scratch::new(), Where::Network);
    stage.places(&two());
    let does = |stage: &mut Stage, line: &str| {
        stage.app.right_click(Role::TreeItem, "media on nas");
        stage.app.click(Role::MenuItem, line);
        stage.app.settle();
    };
    let path = || "/network/nas/media".to_owned();
    stage.other.says(Say::Done);
    does(&mut stage, "Disconnect");
    stage.wait("not left", |stage| stage.other.asked() == [Ask::Disconnect(path())]);

    does(&mut stage, "Rename here");
    stage.app.type_text("Films");
    stage.other.says(Say::Failed(Why::Other("the disk is full".into())));
    stage.app.press("enter");
    let named = Ask::Keep { path: path(), name: Some("Films".into()) };
    stage.wait("not named", |stage| stage.other.asked().last() == Some(&named));
    let said = "media on nas is not kept: the disk is full";
    stage.wait("not said", |stage| stage.app.has(Role::Alert, said));

    stage.other.says(Say::Done);
    does(&mut stage, "Forget");
    stage.wait("not forgotten", |stage| stage.other.asked().last() == Some(&Ask::Forget(path())));
}

#[test]
fn a_terminal_signs_in_where_ssh_lets_people_in() {
    let mut stage = Stage::at(Scratch::new(), Where::Computer);
    stage.app.press("ctrl+l");
    stage.app.type_text("network\n");
    stage.wait("not on the page", |stage| stage.title() == "Network");
    stage.places(&[place("sftp://dana@nas", State::Connected)]);
    stage.app.type_text("dana");
    stage.app.press("shift+f10");
    stage.app.settle();
    for _ in 0..3 {
        stage.app.press("down");
    }
    assert_eq!(stage.app.focused().unwrap().text(), "Open in Terminal");
}

#[test]
fn others_here_have_rows_once_there_are_any() {
    let home = Scratch::new();
    home.folder("lake");
    let mut stage = Stage::at(home, Where::Computer);
    stage.app.expect_none(Role::TreeItem, "For everyone");
    stage.app.expect_none(Role::TreeItem, "Shared with me");
    let passwd = "alex:x:1000:1000::/users/alex:/s\ndana:x:1001:1001:Dana:/users/dana:/s\n";
    stage.home.write(".others/passwd", passwd);
    stage.wait("nobody else", |stage| stage.app.has(Role::TreeItem, "For everyone"));
    let lake = stage.home.path("lake");
    let shared = format!(r#"{{"with_me":[{{"path":"{lake}","owner":1001}}]}}"#);
    stage.home.write(".others/shared.json", &shared);
    stage.wait("nothing shared", |stage| stage.app.has(Role::TreeItem, "Shared with me"));
    stage.app.click(Role::TreeItem, "Shared with me");
    stage.wait("no folder", |stage| stage.app.has(Role::Row, "lake"));
    stage.app.expect(Role::ColumnHeader, "Shared by");
    stage.app.check_accessibility();
    fs::remove_file(stage.home.path(".others/shared.json")).unwrap();
    stage.wait("still there", |stage| {
        stage.app.has(Role::Heading, "Nobody shares a folder with you")
    });
}

#[test]
fn rooms_are_asked_for_once_and_forgotten_with_the_connection() {
    let mut others = Others::new(Network::of(1, "/", "desk"));
    others.kept(&[place("smb://nas/media", State::Waiting)]);
    let path = "/network/nas/media".to_owned();
    // One that is away may have come back since somebody missed it.
    assert_eq!(others.stand(two().into()), [&*path, "/network/nas/backups"]);
    assert_eq!(others.stand(two().into()), [&*path], "only what is connected has room");
    let room = Room { free: 1, total: 2 };
    others.told(path.clone(), Some(room));
    assert!(others.stand(two().into()).is_empty());
    assert_eq!(others.room(&path), Some(room));
    others.stand([place("smb://nas/media", State::Unreachable)].into());
    assert_eq!(others.room(&path), None);
    // The file that keeps them says nothing on how they stand.
    others.kept(&[place("smb://nas/media", State::Waiting)]);
    assert_eq!(others.place(&path).unwrap().state, State::Unreachable);
    assert_eq!(others.place_of("/network/nas/media/films").unwrap().path, path);
}

#[test]
fn a_look_at_the_page_asks_who_was_asked_before() {
    let mut others = Others::new(Network::of(1, "/", "desk"));
    let waits = place("smb://nas/music", State::Waiting);
    let asks_who = place("smb://nas/films", State::AsksWho);
    let [is_there, is_gone] = two();
    others.stand([waits, asks_who, is_there, is_gone].into());
    // Nobody looked into the first, and the second would only ask again.
    assert_eq!(others.asked(), ["/network/nas/media", "/network/nas/backups"]);
}

#[test]
fn a_computers_page_has_only_what_can_be_done_there_and_is_under_network() {
    let home = Scratch::new();
    let mut app = atlas_of(home.common(), Where::Folder("/network/nas".into()));
    app.settle();
    for gone in ["New", "Share", "Paste", "Cut", "Rename", "Move to Trash"] {
        app.expect_none(Role::Button, gone);
        app.expect_none(Role::PopupButton, gone);
    }
    assert!(app.find(Role::TreeItem, "Network").is_selected());
}
