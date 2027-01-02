// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files in the hands of apps, choosers and tickets, and what comes of
//! callers that mean harm.

use std::sync::mpsc::channel;

use file_work::apps::{
    self, Asker as By, Choose, Choosing, FILES_MAX, How, Kind, Manage, NotOpened, NotOpenedWhy,
    OPEN_AT_ONCE, Offer, Offered, Opens, Refused as Not, Sender, Start, Which, With,
};

use super::*;
use crate::documents::Common;
use crate::drafts::Drafts;
use crate::handing::Given;
use crate::hands::{Entry, Hands};
use crate::opening::{LinkGoes, Named};
use crate::recent::Recents;
use crate::service::apps::{LINKS_EVERY, SHOWS_EVERY};
use crate::tasks::{Came, Source, Task};
use crate::tickets::File;
use crate::who::App;

/// The connections of two apps, and of the program that is the desktop.
pub(super) const DRAW: Conn = Conn(11);
pub(super) const PLAY: Conn = Conn(12);
pub(super) const DESKTOP: Conn = Conn(13);

const HOME: &str = "/users/dana";

/// org.draw, as the desktop is told that it asks, with the token `press`.
fn by_draw(press: Option<&str>) -> By {
    By { app: Some("org.draw".into()), press: press.map(str::to_owned), sent: None }
}

pub(super) fn common() -> Common {
    // Nothing is written down.
    let changed = channel().0;
    Common {
        hands: Hands::new(BTreeMap::new(), changed.clone()),
        drafts: Drafts::new(BTreeMap::new(), changed.clone()),
        recents: Recents::new(Vec::new(), <_>::default(), changed),
        home: HOME.into(),
        state: format!("{HOME}/.local/state/files"),
        now: Moment::default,
        runners: <_>::default(),
    }
}

pub(super) fn app(id: &str, run: u64) -> App {
    App {
        key: AppKey { id: id.into(), key: "0a".into() },
        run,
        network: false,
        git_settings: false,
        in_place: false,
    }
}

/// A world with the two apps, `org.draw` with the home's `work` as its number
/// 1 and `a.txt` as number 2, to be read, and `org.play` with `b.txt`.
pub(super) fn world() -> World {
    let mut world = World::new();
    for (conn, who) in [
        (DRAW, Who::App(app("org.draw", 71).into())),
        (PLAY, Who::App(app("org.play", 72).into())),
        (DESKTOP, Who::Person(5)),
    ] {
        world.hears(Heard::Connected { conn, who });
        world.hears(Heard::Greeted { conn, hello: Hello { version: VERSION } });
    }
    let hands = &world.service.apps.common.hands;
    let entries = [("work", true, true), ("a.txt", false, false)].map(entry).to_vec();
    assert_eq!(hands.hand(&app("org.draw", 71).key, None, entries), Some(vec![1, 2]));
    let entries = vec![entry(("b.txt", false, true))];
    assert_eq!(hands.hand(&app("org.play", 72).key, None, entries), Some(vec![1]));
    world.does.clear();
    world
}

pub(super) fn entry((name, folder, change): (&str, bool, bool)) -> Entry {
    let place = home(name);
    Entry {
        place,
        folder,
        change,
        along: Vec::new(),
        used: Moment::default(),
        copy: false,
        in_place: false,
        goes: false,
    }
}

pub(super) fn home(name: &str) -> String {
    format!("{HOME}/{name}")
}

impl World {
    pub(super) fn asks_app(&mut self, conn: Conn, id: u32, ask: apps::Ask) {
        self.hears(Heard::Said { conn, asked: Asked { id, ask: Ask::App(ask) } });
    }

    pub(super) fn manages(&mut self, conn: Conn, id: u32, ask: Manage) {
        self.hears(Heard::Said { conn, asked: Asked { id, ask: Ask::Manage(ask) } });
    }

    /// The answers about files in the hands of apps.
    pub(super) fn told_app(&mut self, conn: Conn, id: u32) -> Vec<apps::Answer> {
        let answers = self.answers.remove(&(conn, id)).unwrap_or_default();
        let told = |answer| match answer {
            Answer::App(answer) => answer,
            other => panic!("{other:?}"),
        };
        answers.into_iter().map(told).collect()
    }

    /// A desktop comes, which is told at once that there is a list of recent
    /// files to ask for.
    pub(super) fn has_desktop(&mut self) {
        self.manages(DESKTOP, 1, Manage::Desktop);
        assert_eq!(self.told_app(DESKTOP, 1), [apps::Answer::Recents]);
    }

    /// The tasks there are since a test looked, by who asked.
    pub(super) fn tasks(&mut self) -> Vec<(Conn, u32, Task)> {
        let does = std::mem::take(&mut self.does).into_iter();
        does.map(|does| match does {
            Does::Task { conn, id, task } => (conn, id, task),
            other => panic!("{other:?}"),
        })
        .collect()
    }
}

pub(super) fn refused(why: Not) -> Vec<apps::Answer> {
    vec![apps::Answer::Refused(why)]
}

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn choose(window: &str) -> Choose {
    Choose { how: How::One, kinds: Vec::new(), title: None, window: window.into(), folder: None }
}

/// What names a file that `org.draw` does not have, one way or another.
pub(super) const NOT_ITS: [&str; 12] = [
    "/users/dana/a.txt",
    "/documents/3/b.txt",
    "/documents/1/b.txt",
    "/documents/2/work",
    "/documents/02/a.txt",
    "/documents/1",
    "/documents",
    "/",
    "/documents/1/work/../../.ssh/id",
    "/documents/2/a.txt/x",
    "documents/2/a.txt",
    "",
];

#[test]
fn an_app_names_only_what_is_in_its_hands() {
    let mut world = world();
    let mut id = 0;
    world.has_desktop();
    for path in NOT_ITS {
        let all = || files(&["/documents/2/a.txt", path]);
        let offer = Offer { files: vec![Offered::At(path.into())], change: true };
        for ask in [
            apps::Ask::Show { file: path.into(), press: None },
            apps::Ask::Again { files: all() },
            apps::Ask::Open { files: all(), press: None },
            apps::Ask::Offer(offer),
            apps::Ask::Choose(Choose { folder: Some(path.into()), ..choose("w") }),
        ] {
            id += 1;
            world.asks_app(DRAW, id, ask.clone());
            assert_eq!(world.told_app(DRAW, id), refused(Not::NotYours), "{ask:?}");
        }
        id += 1;
        world.asks_app(DRAW, id, apps::Ask::Trash { files: files(&[path]) });
        let left = vec![(path.to_owned(), Not::NotYours)];
        assert_eq!(world.told_app(DRAW, id), [apps::Answer::Left(left)]);
        id += 1;
        world.asks_app(DRAW, id, apps::Ask::LetGo { files: files(&[path]) });
        assert_eq!(world.told_app(DRAW, id), [apps::Answer::Ok]);
    }
    assert_eq!(world.does, []);
    assert_eq!(world.service.apps.common.hands.held(|_| true).len(), 3);
}

#[test]
fn an_apps_chooser_begins_in_a_folder_that_every_home_has() {
    let mut world = world();
    world.has_desktop();
    let folder = Some(home("downloads"));
    world.asks_app(DRAW, 1, apps::Ask::Choose(Choose { folder, ..choose("w") }));
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Chooser(1)]);
    world.manages(ONE, 1, Manage::Choosing { chooser: 1 });
    let told = world.told_app(ONE, 1);
    let [apps::Answer::Choosing(choosing)] = &told[..] else { panic!("{told:?}") };
    assert_eq!(choosing.folder, Some(home("downloads")));
}

#[test]
fn an_app_with_the_whole_home_is_not_shown_what_programs_keep() {
    let mut world = world();
    let hands = &world.service.apps.common.hands;
    let whole = Entry { place: HOME.into(), ..entry(("", true, true)) };
    assert_eq!(hands.hand(&app("org.draw", 71).key, None, vec![whole]), Some(vec![3]));
    for (id, path) in [(1, ".ssh/id"), (2, ".local/state/files/recent.json"), (3, ".config")] {
        let path = format!("/documents/3/dana/{path}");
        let offer = Offer { files: vec![Offered::At(path)], change: false };
        world.asks_app(DRAW, id, apps::Ask::Offer(offer));
        assert_eq!(world.told_app(DRAW, id), refused(Not::NotYours));
    }
    let offer = Offer { files: vec![Offered::At("/documents/3/dana/x".into())], change: false };
    world.asks_app(DRAW, 4, apps::Ask::Offer(offer));
    let file = File { place: home("x"), change: false, copy: false };
    assert_eq!(world.tasks(), [(DRAW, 4, Task::Make(vec![Source::At(file)]))]);
}

#[test]
fn an_app_manages_nothing_and_has_no_jobs() {
    let mut world = world();
    let asks = [
        Ask::Manage(Manage::Desktop),
        Ask::Manage(Manage::Held { app: None }),
        Ask::Manage(Manage::Choosing { chooser: 1 }),
        Ask::Manage(Manage::Documents { process: 72, before: 0 }),
        Ask::Manage(Manage::Open(apps::Open {
            files: files(&["/documents/2/a.txt"]),
            with: None,
            read_only: false,
            by: None,
        })),
        Ask::Jobs,
        Ask::Back,
        Ask::Trash,
        Ask::Undo { act: 1 },
        Ask::Look { folder: "/".into() },
    ];
    for (id, ask) in (1..).zip(asks) {
        // One that makes sense comes between, or it would be let go.
        world.asks_app(DRAW, 100 + id, apps::Ask::Held);
        world.hears(Heard::Said { conn: DRAW, asked: Asked { id, ask } });
        assert_eq!(world.told_app(DRAW, id), refused(Not::NotAllowed));
    }
    assert_eq!(world.does, []);
}

#[test]
fn an_app_is_told_of_its_own_files_alone_and_can_let_go_of_them() {
    let mut world = world();
    let paths = |world: &mut World, conn, id| {
        let told = world.told_app(conn, id);
        let [apps::Answer::Held(group)] = &told[..] else { panic!("{told:?}") };
        group.rows.iter().map(|row| row.path.clone()).collect::<Vec<_>>()
    };
    world.asks_app(DRAW, 1, apps::Ask::Held);
    assert_eq!(paths(&mut world, DRAW, 1), ["/documents/2/a.txt", "/documents/1/work"]);
    world.asks_app(PLAY, 1, apps::Ask::Held);
    assert_eq!(paths(&mut world, PLAY, 1), ["/documents/1/b.txt"]);
    // A file in a folder that it has does not go alone.
    let gone = files(&["/documents/2/a.txt", "/documents/1/work/x"]);
    world.asks_app(DRAW, 2, apps::Ask::LetGo { files: gone });
    world.asks_app(DRAW, 3, apps::Ask::Held);
    assert_eq!(paths(&mut world, DRAW, 3), ["/documents/1/work"]);
    world.manages(ONE, 1, Manage::TakeBack { app: "org.draw".into(), files: Vec::new() });
    assert_eq!(world.told_app(ONE, 1), [], "it is not on the disk yet");
    world.hears(Heard::Came { conn: ONE, id: 1, came: Came::TakenBack(Ok(())) });
    assert_eq!(world.told_app(ONE, 1), [apps::Answer::Ok]);
    world.manages(ONE, 2, Manage::Held { app: None });
    assert_eq!(paths(&mut world, ONE, 2), ["/documents/1/b.txt"]);
    // What a program outside a sandbox gets at is in nobody's hands.
    world.asks_app(ONE, 3, apps::Ask::Held);
    assert!(paths(&mut world, ONE, 3).is_empty());
}

#[test]
fn a_ticket_is_good_once_and_gives_no_more_than_was_offered() {
    let mut world = world();
    let at = |path: &str| Offered::At(path.into());
    let offered = vec![at("/documents/1/work/x.png"), at("/documents/2/a.txt")];
    let made = [offered.clone(), vec![Offered::Made("drawn.png".into())]].concat();
    world.asks_app(DRAW, 1, apps::Ask::Offer(Offer { files: made, change: true }));
    let file = |name: &str, change| File { place: home(name), change, copy: false };
    let sources = vec![
        Source::At(file("work/x.png", true)),
        Source::At(file("a.txt", false)),
        Source::Made("drawn.png".into()),
    ];
    assert_eq!(world.tasks(), [(DRAW, 1, Task::Make(sources))]);
    let copy = File { place: "/copies/drawn.png".into(), change: true, copy: true };
    let ready = vec![file("work/x.png", true), file("a.txt", false), copy.clone()];
    let ticket = |world: &mut World, id, files| {
        world.hears(Heard::Came { conn: DRAW, id, came: Came::Made(Ok(files)) });
        let told = world.told_app(DRAW, id);
        let [apps::Answer::Ticket(ticket)] = &told[..] else { panic!("{told:?}") };
        ticket.clone()
    };
    let first = ticket(&mut world, 1, ready.clone());
    // To be changed only if the person said so.
    world.asks_app(PLAY, 1, apps::Ask::Take { ticket: first.clone(), change: false });
    let read = vec![file("work/x.png", false), file("a.txt", false), copy.clone()];
    assert_eq!(world.tasks(), [(PLAY, 1, Task::Give(read))]);
    world.asks_app(PLAY, 2, apps::Ask::Take { ticket: first, change: true });
    assert_eq!(world.told_app(PLAY, 2), refused(Not::NoTicket));

    world.asks_app(DRAW, 2, apps::Ask::Offer(Offer { files: offered, change: true }));
    world.does.clear();
    let second = ticket(&mut world, 2, ready.clone());
    world.asks_app(ONE, 1, apps::Ask::Take { ticket: second, change: true });
    assert_eq!(world.tasks(), [(ONE, 1, Task::Give(ready.clone()))]);

    // One that nobody comes for goes, and what was made for it.
    world.asks_app(
        DRAW,
        3,
        apps::Ask::Offer(Offer { files: vec![Offered::Made("x".into())], change: false }),
    );
    world.does.clear();
    let third = ticket(&mut world, 3, ready);
    world.pass(Duration::from_secs(apps::TICKET_SECONDS));
    assert_eq!(world.does, [Does::DropCopies(vec![copy.place])]);
    world.does.clear();
    world.asks_app(PLAY, 3, apps::Ask::Take { ticket: third, change: false });
    assert_eq!(world.told_app(PLAY, 3), refused(Not::NoTicket));
}

#[test]
fn what_was_made_for_an_app_that_left_goes_too() {
    let mut world = world();
    let offer = Offer { files: vec![Offered::Made("x".into())], change: false };
    world.asks_app(DRAW, 1, apps::Ask::Offer(offer));
    world.hears(Heard::Left { conn: DRAW });
    world.does.clear();
    let copy = File { place: "/copies/x".into(), change: true, copy: true };
    world.hears(Heard::Came { conn: DRAW, id: 1, came: Came::Made(Ok(vec![copy])) });
    assert_eq!(world.does, [Does::DropCopies(vec!["/copies/x".into()])]);
    assert!(world.answers(DRAW, 1).is_empty());
}

#[test]
fn a_chooser_begins_in_the_folder_of_a_file_that_the_app_has() {
    let mut world = world();
    world.has_desktop();
    let copy = Entry { copy: true, ..entry(("copies/c.txt", false, true)) };
    let hands = &world.service.apps.common.hands;
    assert_eq!(hands.hand(&app("org.draw", 71).key, None, vec![copy]), Some(vec![3]));
    let folders = [
        ("/documents/1/work", Some(home("work"))),
        ("/documents/2/a.txt", Some(HOME.to_owned())),
        // The person has no use for the folder of a copy.
        ("/documents/3/c.txt", None),
    ];
    for ((at, folder), chooser) in folders.into_iter().zip(1..) {
        let id = u32::try_from(chooser).unwrap();
        let window = choose(at);
        let asked = Choose { folder: Some(at.into()), ..window.clone() };
        world.asks_app(DRAW, id, apps::Ask::Choose(asked));
        world.manages(ONE, id, Manage::Choosing { chooser });
        let choosing = Choosing { choose: window, app: Some("org.draw".into()), folder };
        assert_eq!(world.told_app(ONE, id), [apps::Answer::Choosing(Box::new(choosing))]);
    }
}

#[test]
fn a_chooser_is_started_by_the_desktop_and_answers_who_asked() {
    let mut world = world();
    world.asks_app(DRAW, 1, apps::Ask::Choose(choose("w")));
    assert_eq!(world.told_app(DRAW, 1), refused(Not::NoDesktop));
    world.has_desktop();
    let kinds = vec![Kind { name: "Pic\ntures".into(), endings: files(&["png"]) }];
    let folder = Some("/documents/1/work/deep".into());
    let asked =
        Choose { kinds, title: Some("\u{1b}".into()), folder, how: How::Many, ..choose("w") };
    world.asks_app(DRAW, 2, apps::Ask::Choose(asked));
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Chooser(1)]);
    // The window has one already, and another window of the same app not.
    world.asks_app(DRAW, 3, apps::Ask::Choose(choose("w")));
    assert_eq!(world.told_app(DRAW, 3), refused(Not::Busy));

    world.manages(ONE, 1, Manage::Choosing { chooser: 1 });
    let kinds = vec![Kind { name: "Pictures".into(), endings: files(&["png"]) }];
    let choosing = Choosing {
        choose: Choose { kinds, how: How::Many, ..choose("w") },
        app: Some("org.draw".into()),
        folder: Some(home("work/deep")),
    };
    assert_eq!(world.told_app(ONE, 1), [apps::Answer::Choosing(Box::new(choosing))]);
    // Nobody else shows it, or chooses in it.
    world.manages(TWO, 1, Manage::Choosing { chooser: 1 });
    assert_eq!(world.told_app(TWO, 1), [apps::Answer::Ok]);
    let chosen = files(&["/users/dana/c.txt", "/users/dana/d.txt"]);
    let choose =
        |files: &[String]| Manage::Chosen { chooser: 1, files: files.to_vec(), over: None };
    world.manages(TWO, 2, choose(&chosen));
    assert_eq!(world.told_app(TWO, 2), refused(Not::NotYours));

    world.manages(ONE, 2, Manage::Along { chooser: 1, files: chosen.clone() });
    let key = app("org.draw", 71).key;
    assert_eq!(world.tasks(), [(ONE, 2, Task::Along(key, chosen.clone()))]);
    // It is looked at first, and what cannot be handed over is told to the
    // person, who chooses again.
    let check = || Task::Check { chooser: 1, how: How::Many, files: chosen.clone(), over: None };
    let checked = |files| Came::Checked { chooser: 1, files };
    world.manages(ONE, 3, choose(&chosen));
    assert_eq!(world.tasks(), [(ONE, 3, check())]);
    let gone = Not::Failed(Why::Missing);
    world.hears(Heard::Came { conn: ONE, id: 3, came: checked(Err(gone.clone())) });
    assert_eq!(world.told_app(ONE, 3), refused(gone));
    assert!(world.told_app(ONE, 1).is_empty() && world.told_app(DRAW, 2).is_empty());
    world.manages(ONE, 4, choose(&chosen));
    assert_eq!(world.tasks(), [(ONE, 4, check())]);
    assert!(world.told_app(ONE, 4).is_empty());
    world.hears(Heard::Came { conn: ONE, id: 4, came: checked(Ok(chosen.clone())) });
    assert_eq!(world.told_app(ONE, 4), [apps::Answer::Ok]);
    assert_eq!(world.told_app(ONE, 1), [apps::Answer::Ok], "the window closes");
    let task = Task::Chosen { how: How::Many, files: chosen };
    assert_eq!(world.tasks(), [(DRAW, 2, task)]);
    assert!(world.told_app(DRAW, 2).is_empty(), "the thread answers it");
}

#[test]
fn either_side_ends_a_chooser() {
    let none = || apps::Answer::Handed(Group { rows: Vec::new(), more: false });
    let mut world = world();
    world.has_desktop();
    let begin = |world: &mut World, id, number| {
        world.asks_app(DRAW, id, apps::Ask::Choose(choose("w")));
        world.manages(ONE, id, Manage::Choosing { chooser: number });
        world.answers.clear();
    };
    begin(&mut world, 1, 1);
    world.hears(Heard::Said { conn: DRAW, asked: Asked { id: 1, ask: Ask::Close } });
    assert_eq!((world.told_app(ONE, 1), world.told_app(DRAW, 1)), (vec![apps::Answer::Ok], vec![]));
    begin(&mut world, 2, 2);
    world.hears(Heard::Said { conn: ONE, asked: Asked { id: 2, ask: Ask::Close } });
    assert_eq!((world.told_app(ONE, 2), world.told_app(DRAW, 2)), (vec![], vec![none()]));
    begin(&mut world, 3, 3);
    world.hears(Heard::Left { conn: ONE });
    assert_eq!(world.told_app(DRAW, 3), [none()]);
    // The desktop does not start it.
    world.asks_app(DRAW, 4, apps::Ask::Choose(choose("w")));
    world.pass(Duration::from_secs(9));
    assert!(world.told_app(DRAW, 4).is_empty());
    world.pass(Duration::from_secs(1));
    assert_eq!(world.told_app(DRAW, 4), refused(Not::NoDesktop));
    world.manages(TWO, 1, Manage::Choosing { chooser: 4 });
    assert_eq!(world.told_app(TWO, 1), [apps::Answer::Ok], "it came too late");
    assert!(world.service.apps.choosers.is_empty());
    assert_eq!(world.does, []);
}

#[test]
fn a_chooser_that_makes_no_sense_is_none() {
    let mut world = world();
    world.has_desktop();
    let kind = |ending: &str| Kind { name: "x".into(), endings: files(&[ending]) };
    for (id, choose) in (1..).zip([
        Choose { how: How::Save("../a".into()), ..choose("w") },
        Choose { how: How::Save("a\0".into()), ..choose("w") },
        Choose { kinds: vec![kind("")], ..choose("w") },
        Choose { kinds: vec![kind("a/b")], ..choose("w") },
        choose(&"w".repeat(200)),
    ]) {
        world.asks_app(DRAW, 100 + id, apps::Ask::Held);
        world.asks_app(DRAW, id, apps::Ask::Choose(choose));
        assert_eq!(world.answers(DRAW, id), [Answer::Refused(Refusal::Words)]);
    }
    let kinds = vec![kind("a"); 33];
    world.asks_app(DRAW, 50, apps::Ask::Choose(Choose { kinds, ..choose("w") }));
    assert_eq!(world.told_app(DRAW, 50), refused(Not::TooMany));
    // So many windows, and no more.
    for id in 60..68 {
        world.asks_app(DRAW, id, apps::Ask::Choose(choose(&id.to_string())));
        assert!(world.told_app(DRAW, id).is_empty());
    }
    world.asks_app(DRAW, 68, apps::Ask::Choose(choose("w")));
    assert_eq!(world.told_app(DRAW, 68), refused(Not::Busy));
    // Nor by another connection of the app's. A window has one, whoever asks.
    let more = Conn(14);
    let who = Who::App(app("org.draw", 73).into());
    world.hears(Heard::Connected { conn: more, who });
    world.hears(Heard::Greeted { conn: more, hello: Hello { version: VERSION } });
    world.asks_app(more, 1, apps::Ask::Choose(choose("other")));
    assert_eq!(world.told_app(more, 1), refused(Not::Busy));
    world.asks_app(PLAY, 1, apps::Ask::Choose(choose("60")));
    assert_eq!(world.told_app(PLAY, 1), refused(Not::Busy));
    world.asks_app(PLAY, 2, apps::Ask::Choose(choose("other")));
    assert!(world.told_app(PLAY, 2).is_empty());
}

#[test]
fn a_name_to_save_under_is_shown_whole_and_as_it_reads() {
    let mut world = world();
    world.has_desktop();
    let long = format!("{}.sh", "a".repeat(250));
    for (id, (name, shown)) in (1..).zip([
        ("invoice\u{202e}fdp.sh", "invoicefdp.sh"),
        ("a\nb\u{200b}.txt", "ab.txt"),
        ("\u{202e}", ""),
        (&*long, &*long),
    ]) {
        let how = How::Save(name.into());
        world.asks_app(DRAW, id, apps::Ask::Choose(Choose { how, ..choose(&id.to_string()) }));
        let chooser = world.service.apps.choosers.last_key_value().unwrap().1;
        assert_eq!(chooser.choose.how, How::Save(shown.into()));
    }
}

#[test]
fn an_app_opens_its_files_with_others_by_the_desktop() {
    let mut world = world();
    let two = || files(&["/documents/2/a.txt", "/documents/1/work/x.sh"]);
    world.asks_app(DRAW, 1, apps::Ask::Open { files: two(), press: None });
    assert_eq!(world.told_app(DRAW, 1), refused(Not::NoDesktop));
    world.has_desktop();
    world.asks_app(DRAW, 2, apps::Ask::Open { files: two(), press: Some("a1".into()) });
    let named = |named: &str, name: &str, change| Named {
        named: named.into(),
        file: File { place: home(name), change, copy: false },
    };
    let files_named = vec![
        named("/documents/2/a.txt", "a.txt", false),
        named("/documents/1/work/x.sh", "work/x.sh", true),
    ];
    let desktop = Some(by_draw(Some("a1")));
    let task = Task::Open { files: files_named, with: None, read_only: false, desktop, by: None };
    assert_eq!(world.tasks(), [(DRAW, 2, task)]);
    let start = Start {
        with: With::of("org.text"),
        name: "Text".into(),
        terminal: false,
        files: files(&["/documents/1/a.txt"]),
        asked: Some(by_draw(Some("a1"))),
    };
    let left = NotOpened {
        file: "/documents/1/work/x.sh".into(),
        why: NotOpenedWhy::Acts("text/x-shellscript".into()),
    };
    let opens = Opens { starts: vec![start.clone()], left: vec![left.clone()] };
    world.hears(Heard::Came { conn: DRAW, id: 2, came: Came::Opens(Ok(opens)) });
    // Nothing that runs is opened for an app, which is told no more than
    // that.
    assert_eq!(world.told_app(DRAW, 2), [apps::Answer::Left(vec![(left.file, Not::NotAllowed)])]);
    // The desktop is told which app asks: it starts nothing for one that the
    // person does not work in.
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Start(start)]);
    let many = vec!["/documents/2/a.txt".to_owned(); OPEN_AT_ONCE + 1];
    world.asks_app(DRAW, 3, apps::Ask::Open { files: many, press: None });
    assert_eq!(world.told_app(DRAW, 3), refused(Not::TooMany));
    for id in 4..1_000 {
        world.asks_app(DRAW, id, apps::Ask::Open { files: two(), press: None });
        assert_eq!(world.told_app(DRAW, id), refused(Not::Busy), "each starts an app");
    }
    world.pass(LINKS_EVERY);
    world.asks_app(DRAW, 1_000, apps::Ask::Open { files: two(), press: None });
    assert_eq!(world.tasks().len(), 1);
}

#[test]
fn an_app_has_a_file_of_its_own_shown_in_the_folder_it_is_in() {
    let mut world = world();
    let shows = |file: &str| apps::Ask::Show { file: file.into(), press: None };
    world.asks_app(DRAW, 1, shows("/documents/2/a.txt"));
    assert_eq!(world.told_app(DRAW, 1), refused(Not::NoDesktop));
    world.has_desktop();
    // One it may only read, one in a folder it has, and that folder.
    let its = ["/documents/2/a.txt", "/documents/1/work/x.sh", "/documents/1/work"];
    let shown = |path: String, app: Option<&str>| {
        [apps::Answer::Show { path, by: By { app: app.map(str::to_owned), ..By::default() } }]
    };
    for (id, (file, name)) in (2..).zip(its.into_iter().zip(["a.txt", "work/x.sh", "work"])) {
        world.asks_app(DRAW, id, shows(file));
        assert_eq!(world.told_app(DRAW, id), [apps::Answer::Ok], "and no word of where it is");
        assert_eq!(world.told_app(DESKTOP, 1), shown(home(name), Some("org.draw")));
        world.pass(SHOWS_EVERY);
    }
    // A copy is in no folder of the person's, but in docd's own.
    let copy = Entry { copy: true, ..entry(("copy.png", false, true)) };
    let hands = &world.service.apps.common.hands;
    assert_eq!(hands.hand(&app("org.play", 72).key, None, vec![copy]), Some(vec![2]));
    world.asks_app(PLAY, 1, shows("/documents/2/copy.png"));
    assert_eq!(world.told_app(PLAY, 1), refused(Not::NotAllowed));
    // A program outside a sandbox names a path.
    world.asks_app(DESKTOP, 2, shows("/users/dana/b.txt"));
    assert_eq!(world.told_app(DESKTOP, 2), [apps::Answer::Ok]);
    assert_eq!(world.told_app(DESKTOP, 1), shown("/users/dana/b.txt".into(), None));
    assert_eq!(world.does, []);
}

#[test]
fn an_app_opens_no_window_after_window_over_the_person_s_work() {
    let mut world = world();
    world.has_desktop();
    let shows = |file: &str| apps::Ask::Show { file: file.into(), press: None };
    for id in 2..1_000 {
        world.asks_app(DRAW, id, shows("/documents/2/a.txt"));
        assert_eq!(world.told_app(DRAW, id), [apps::Answer::Ok]);
    }
    assert_eq!(world.told_app(DESKTOP, 1).len(), 1, "it is on its way already");
    world.asks_app(DRAW, 1_000, shows("/documents/1/work"));
    assert_eq!(world.told_app(DRAW, 1_000), refused(Not::Busy));
    assert_eq!(world.told_app(DESKTOP, 1), []);
    // Another app has its own time.
    world.asks_app(PLAY, 1, shows("/documents/1/b.txt"));
    assert_eq!(world.told_app(DESKTOP, 1).len(), 1);
    world.pass(SHOWS_EVERY);
    world.asks_app(DRAW, 1_001, shows("/documents/1/work"));
    assert_eq!(world.told_app(DESKTOP, 1).len(), 1);
}

#[test]
fn an_app_trashes_what_it_may_change_and_hears_of_its_own_paths() {
    let mut world = world();
    let all =
        ["/documents/1/work/x", "/documents/1/work/y", "/documents/2/a.txt", "/documents/1/work"];
    world.asks_app(DRAW, 1, apps::Ask::Trash { files: files(&all) });
    let tasks = world.tasks();
    let [(DRAW, 1, Task::Trash { found, left })] = &tasks[..] else { panic!("{tasks:?}") };
    // Whether a link is on the way is looked at first.
    let named = found.iter().map(|(found, called)| (found.place(), called.clone())).collect();
    let came = Came::Trash { named, left: left.clone() };
    world.hears(Heard::Came { conn: DRAW, id: 1, came });
    let started = std::mem::take(&mut world.does);
    let [Does::Start { job, order }] = &started[..] else { panic!("{started:?}") };
    assert_eq!(order.items, [Item::new(home("work/x")), Item::new(home("work/y"))]);
    assert!(order.plan.through_none);
    // It is nobody's business of an app that this is a job, or how far.
    world.pass(Duration::from_secs(2));
    assert!(world.answers(DRAW, 1).is_empty());
    let row = Left { path: home("work/y/deep"), to: None, why: Why::InUse, entry: None };
    world.says(*job, Report::Left(vec![row]));
    world.says(*job, Report::Ended(ended(1)));
    let left = vec![
        ("/documents/2/a.txt".to_owned(), Not::NotYours),
        ("/documents/1/work".to_owned(), Not::NotYours),
        ("/documents/1/work/y/deep".to_owned(), Not::Failed(Why::InUse)),
    ];
    assert_eq!(world.told_app(DRAW, 1), [apps::Answer::Left(left)]);
    assert!(world.service.apps.trashes.is_empty());
    // Nor does the rest of it go through one, if the person has it tried
    // again.
    world.does.clear();
    let again = Saying::Again { administrator: false };
    world.asks(ONE, 7, Ask::Say(Say { job: *job, say: again }));
    let does = std::mem::take(&mut world.does);
    let [.., Does::Start { order, .. }] = &does[..] else { panic!("{does:?}") };
    assert_eq!(order.items, [Item::new(home("work/y/deep"))]);
    assert!(order.plan.through_none);
}

#[test]
fn nothing_is_put_where_the_app_that_it_is_done_for_has_files() {
    let mut world = world();
    let mut id = 100;
    let mut asks = |act: &Act, items: &[Item], app: Option<&str>| {
        let app = app.map(|id| AppKey { id: id.into(), key: "0a".into() });
        let client = Some(Client { name: "Helper".into(), app });
        let items = Items { items: items.to_vec(), more: false };
        id += 1;
        let work = Work { act: act.clone(), items, check: false, ledger: None, client };
        world.asks(ONE, id, Ask::Do(work));
        let is_begun = !std::mem::take(&mut world.does).is_empty();
        for job in world.service.jobs.iter().map(|job| job.doing.id).collect::<Vec<_>>() {
            world.service.drop_job(job);
        }
        match &world.answers(ONE, id)[..] {
            [] if is_begun => None,
            [Answer::Refused(Refusal::Handed(path))] if !is_begun => Some(path.clone()),
            other => panic!("{other:?}"),
        }
    };
    let pack = Pack { format: Format::Zip, locked: false, password: None, throw: false };
    let thrown = home(".local/share/Trash/files/x");
    let from = home("x.txt");
    let going = |from: &str, to: &str| Item { free: true, ..Item::going(from, home(to)) };
    for (act, from) in [
        (Act::Rename, &*from),
        (Act::Copy, &from),
        (Act::Move, &from),
        (Act::Link, &from),
        (Act::MakeFolder, ""),
        (Act::MakeFile, ""),
        (Act::Pack(pack), &from),
        (Act::Unpack(Unpack::default()), &from),
        (Act::PutBack, &thrown),
    ] {
        let is_rename = act == Act::Rename;
        let into = [going(from, "work/x.txt")];
        let own = [going(from, "a.txt")];
        let free = [going(from, "x2.txt")];
        if !is_rename {
            assert_eq!(asks(&act, &into, Some("org.draw")), Some(home("work/x.txt")), "{act:?}");
        }
        assert_eq!(asks(&act, &own, Some("org.draw")), Some(home("a.txt")), "{act:?}");
        assert_eq!(asks(&act, &free, Some("org.draw")), None, "{act:?}");
        // What another app has, and what a client has done that is none, is
        // asked about like any other work.
        assert_eq!(asks(&act, &own, Some("org.play")), None, "{act:?}");
        assert_eq!(asks(&act, &own, None), None, "{act:?}");
    }
    // Each of the items counts, and one that does not say where it goes.
    let some = [going(&from, "x2.txt"), going(&home("y.txt"), "work/y.txt")];
    assert_eq!(asks(&Act::Copy, &some, Some("org.draw")), Some(home("work/y.txt")));
    assert_eq!(asks(&Act::PutBack, &[Item::new(&thrown)], Some("org.draw")), Some(thrown.clone()));
    assert_eq!(asks(&Act::Trash, &[Item::new(home("work/y"))], Some("org.draw")), None);
}

#[test]
fn the_items_that_come_later_are_held_to_the_same() {
    let mut world = world();
    let app = Some(AppKey { id: "org.draw".into(), key: "0a".into() });
    let items = |name: &str, more| Items { items: vec![Item::going("/x", home(name))], more };
    world.asks(
        ONE,
        1,
        Ask::Do(Work {
            act: Act::Copy,
            items: items("x", true),
            check: false,
            ledger: None,
            client: Some(Client { name: "Helper".into(), app }),
        }),
    );
    world.asks(ONE, 1, Ask::Items(items("work/x", false)));
    assert_eq!(world.answers(ONE, 1), [Answer::Refused(Refusal::Handed(home("work/x")))]);
    assert_eq!(world.does, []);
}

#[test]
fn an_app_has_an_administrator_asked_only_about_what_it_may_change() {
    let mut world = world();
    let write = |file: &str| apps::Ask::Write { file: file.into(), hash: [7; 32] };
    for file in NOT_ITS.into_iter().chain(["/documents/2/a.txt"]) {
        world.asks_app(DRAW, 1, write(file));
        assert_eq!(world.told_app(DRAW, 1), refused(Not::NotYours), "{file:?}");
    }
    world.asks_app(DRAW, 2, write("/documents/1/work/x.toml"));
    let place = home("work/x.toml");
    assert_eq!(world.tasks(), [(DRAW, 2, Task::Write { place, was: [7; 32] })]);
    // A program outside a sandbox has the person's rights, and names a path.
    world.asks_app(DESKTOP, 3, write("/system/settings/x"));
    let place = "/system/settings/x".to_owned();
    assert_eq!(world.tasks(), [(DESKTOP, 3, Task::Write { place, was: [7; 32] })]);
}

#[test]
fn an_app_uses_again_what_it_has() {
    let mut world = world();
    let again = files(&["/documents/2/a.txt", "/documents/1/work/x"]);
    world.asks_app(DRAW, 1, apps::Ask::Again { files: again });
    let tasks = world.tasks();
    let [(DRAW, 1, Task::Again(given))] = &tasks[..] else { panic!("{tasks:?}") };
    let paths: Vec<String> = given.iter().map(Given::path).collect();
    assert_eq!(paths, ["/documents/2/a.txt", "/documents/1/work/x"]);
    // To a program outside a sandbox a path is a path.
    world.asks_app(ONE, 1, apps::Ask::Again { files: files(&["/etc/x"]) });
    let file = File { place: "/etc/x".into(), change: true, copy: false };
    assert_eq!(world.tasks(), [(ONE, 1, Task::Give(vec![file]))]);
}

#[test]
fn an_app_follows_what_is_in_its_hands_until_it_closes_the_request() {
    let mut world = world();
    let watch = |file: &str| apps::Ask::Watch { file: file.into() };
    for (id, file, name) in
        [(1, "/documents/2/a.txt", "a.txt"), (2, "/documents/1/work/x", "work/x")]
    {
        world.asks_app(DRAW, id, watch(file));
        let does = Does::Watch { conn: DRAW, id, file: file.into(), place: home(name) };
        assert_eq!(std::mem::take(&mut world.does), [does]);
    }
    world.hears(Heard::Said { conn: DRAW, asked: Asked { id: 1, ask: Ask::Close } });
    assert_eq!(std::mem::take(&mut world.does), [Does::Unwanted { conn: DRAW, id: 1 }]);
    // The other is over by itself, so that nothing is left to be closed.
    world.hears(Heard::Listed { conn: DRAW, id: 2 });
    world.hears(Heard::Said { conn: DRAW, asked: Asked { id: 2, ask: Ask::Close } });
    world.asks_app(DRAW, 3, watch("/documents/3/b.txt"));
    assert_eq!(world.told_app(DRAW, 3), refused(Not::NotYours));
    // A program outside a sandbox watches its files itself.
    world.asks_app(ONE, 1, watch("/etc/x"));
    assert_eq!(world.told_app(ONE, 1), refused(Not::NotAllowed));
    assert_eq!(world.does, []);
}

#[test]
fn no_request_names_too_much_or_nothing() {
    let mut world = world();
    let many = || vec!["/documents/2/a.txt".to_owned(); FILES_MAX + 1];
    for (id, ask) in (1..).zip([
        apps::Ask::Again { files: many() },
        apps::Ask::Trash { files: many() },
        apps::Ask::LetGo { files: many() },
    ]) {
        world.asks_app(DRAW, id, ask);
        assert_eq!(world.told_app(DRAW, id), refused(Not::TooMany));
    }
    world.asks_app(DRAW, 9, apps::Ask::Again { files: Vec::new() });
    assert_eq!(world.answers(DRAW, 9), [Answer::Refused(Refusal::Words)]);
    world.manages(ONE, 1, Manage::Forget { files: files(&["a/../b"]) });
    assert_eq!(world.answers(ONE, 1), [Answer::Refused(Refusal::Words)]);
}

#[test]
fn the_desktop_hears_each_time_that_the_files_used_last_are_others() {
    let mut world = world();
    world.hears(Heard::Used);
    world.has_desktop();
    world.hears(Heard::Used);
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Recents]);
}

#[test]
fn each_window_that_shows_the_files_used_last_hears_of_others_until_it_shows_them_no_more() {
    let mut world = world();
    world.has_desktop();
    for window in [ONE, TWO] {
        world.manages(window, 1, Manage::Recents);
        assert_eq!(world.told_app(window, 1), [apps::Answer::Recents]);
        assert_eq!(world.told_app(DESKTOP, 1), [], "nothing changed");
    }
    world.asks(ONE, 1, Ask::Close);
    world.answers.clear();
    world.hears(Heard::Used);
    assert_eq!(world.told_app(ONE, 1), []);
    assert_eq!(world.told_app(TWO, 1), [apps::Answer::Recents]);
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Recents]);
}

#[test]
fn an_app_sends_no_link_of_the_systems_no_broken_one_and_one_a_second() {
    let mut world = world();
    let link = |link: &str| apps::Ask::Link { link: link.into(), press: None, client: None };
    world.has_desktop();
    let long = format!("mailto:{}", "a".repeat(1 << 20));
    let refused_ones =
        [long.as_str(), "settings://network", "manual://ls", "file:///etc", "javascript:x", "a:\n"];
    for (id, address) in (1..).zip(refused_ones) {
        world.asks_app(DRAW, id, link(address));
        assert_eq!(world.told_app(DRAW, id), refused(Not::NotAllowed));
    }
    assert_eq!(world.does, []);
    world.asks_app(DRAW, 20, link("http://example.org/"));
    let tasks = world.tasks();
    let [(DRAW, 20, Task::Link { link: goes, scheme, asked })] = &tasks[..] else {
        panic!("{tasks:?}")
    };
    assert_eq!((goes.as_str(), scheme.as_str()), ("http://example.org/", "http"));
    assert_eq!((asked.app.as_deref(), asked.press.as_deref()), (Some("org.draw"), None));
    for id in 21..1_000 {
        world.asks_app(DRAW, id, link("mailto:ana@example.org"));
        assert_eq!(world.told_app(DRAW, id), refused(Not::Busy));
    }
    world.pass(LINKS_EVERY);
    world.asks_app(DRAW, 1_000, link("mailto:ana@example.org"));
    assert_eq!(world.tasks().len(), 1);
    let start = Start {
        with: With::of("org.mail"),
        name: "Mail".into(),
        terminal: false,
        files: vec!["mailto:ana@example.org".into()],
        asked: Some(by_draw(None)),
    };
    world.hears(Heard::Came {
        conn: DRAW,
        id: 1_000,
        came: Came::Link(Ok(LinkGoes::To(start.clone()))),
    });
    assert_eq!(world.told_app(DRAW, 1_000), [apps::Answer::Ok]);
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Start(start)]);
    world.pass(LINKS_EVERY);
    world.asks_app(DRAW, 1_001, link("gopher://example.org/"));
    world.hears(Heard::Came { conn: DRAW, id: 1_001, came: Came::Link(Err(Not::NoApp)) });
    assert_eq!(world.told_app(DRAW, 1_001), refused(Not::NoApp));
}

#[test]
fn the_desktop_asks_where_a_link_goes_that_no_app_has_and_that_app_hears_who_sent_it() {
    let mut world = world();
    world.has_desktop();
    let link = "https://example.org/".to_owned();
    let ask = apps::Ask::Link { link: link.clone(), press: None, client: None };
    world.asks_app(DRAW, 1, ask);
    let tasks = world.tasks();
    let [(DRAW, 1, Task::Link { asked, .. })] = &tasks[..] else { panic!("{tasks:?}") };
    let sent = asked.sent.clone().expect("a number");
    let apps = vec![(With::of("org.play/main"), "Play".into())];
    let which = Which { kind: "https".into(), link, apps, asked: asked.clone() };
    let came = Came::Link(Ok(LinkGoes::ToOneOf(which.clone())));
    world.hears(Heard::Came { conn: DRAW, id: 1, came });
    // The app that sent it does not learn that the person is asked.
    assert_eq!(world.told_app(DRAW, 1), [apps::Answer::Ok]);
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Which(which)]);
    // No app says for the person where it goes, and nobody hears who sent it
    // before the person said that.
    let to = |to: &str| Manage::Pressed { sent: sent.clone(), to: Some(With::of(to)) };
    world.manages(DRAW, 2, to("org.draw/main"));
    assert_eq!(world.told_app(DRAW, 2), refused(Not::NotAllowed));
    world.asks_app(PLAY, 1, apps::Ask::SentBy { sent: sent.clone() });
    assert_eq!(world.told_app(PLAY, 1), refused(Not::NoTicket));
    world.manages(DESKTOP, 2, to("org.play/main"));
    assert_eq!(world.told_app(DESKTOP, 2), [apps::Answer::Ok]);
    world.asks_app(PLAY, 2, apps::Ask::SentBy { sent });
    let sender = apps::Sender { app: Some("org.draw".into()), client: None, pressed: true };
    assert_eq!(world.told_app(PLAY, 2), [apps::Answer::SentBy(sender)]);
}

#[test]
fn the_app_that_a_link_goes_to_hears_who_sent_it_and_no_app_can_say_it_for_itself() {
    let mut world = world();
    world.has_desktop();
    // A link of org.draw's that org.play opens: who sent it, as org.play is
    // told, once the desktop said that a press led to it, if it did.
    let mut sends = |id: u32, press: Option<&str>, client: Option<&str>, pressed: bool| {
        let [press, client] = [press, client].map(|text| text.map(str::to_owned));
        world.pass(LINKS_EVERY);
        world.asks_app(DRAW, id, apps::Ask::Link { link: "play:a".into(), press, client });
        let tasks = world.tasks();
        let [(DRAW, _, Task::Link { link, asked, .. })] = &tasks[..] else { panic!("{tasks:?}") };
        let sent = asked.sent.clone().expect("a number");
        let start = Start {
            with: With::of("org.play/main"),
            name: "Play".into(),
            terminal: false,
            files: vec![link.clone()],
            asked: Some(asked.clone()),
        };
        let came = Came::Link(Ok(LinkGoes::To(start.clone())));
        world.hears(Heard::Came { conn: DRAW, id, came });
        assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Start(start)]);
        // Neither the sender nor an app that the link is not for.
        world.asks_app(DRAW, id + 1, apps::Ask::SentBy { sent: sent.clone() });
        assert_eq!(world.told_app(DRAW, id + 1), refused(Not::NoTicket));
        world.manages(DRAW, id + 2, Manage::Pressed { sent: sent.clone(), to: None });
        assert_eq!(world.told_app(DRAW, id + 2), refused(Not::NotAllowed));
        if pressed {
            world.manages(DESKTOP, id, Manage::Pressed { sent: sent.clone(), to: None });
            assert_eq!(world.told_app(DESKTOP, id), [apps::Answer::Ok]);
        }
        let press = asked.press.clone();
        world.asks_app(PLAY, id, apps::Ask::SentBy { sent: sent.clone() });
        let told = world.told_app(PLAY, id);
        world.asks_app(PLAY, id + 1, apps::Ask::SentBy { sent });
        assert_eq!(world.told_app(PLAY, id + 1), refused(Not::NoTicket), "it is told once");
        let [apps::Answer::SentBy(sender)] = &told[..] else { panic!("{told:?}") };
        (press, sender.clone())
    };
    let by = |client: Option<&str>, pressed| Sender {
        app: Some("org.draw".into()),
        client: client.map(str::to_owned),
        pressed,
    };
    assert_eq!(sends(10, Some("a1"), None, true), (Some("a1".into()), by(None, true)));
    assert_eq!(sends(20, Some("a1"), None, false), (Some("a1".into()), by(None, false)));
    // What is no token goes no further, and none goes along with a client.
    assert_eq!(sends(30, Some("a b"), None, false), (None, by(None, false)));
    let told = sends(40, Some("a1"), Some("Note\u{202e}taker"), true);
    assert_eq!(told, (None, by(Some("Notetaker"), false)));
    let long = "a".repeat(10_000);
    let (_, sender) = sends(50, None, Some(&long), false);
    assert_eq!(sender.client.map(|name| name.len()), Some(100));
}

#[test]
fn an_app_has_a_page_shown_by_its_words_alone_and_one_a_second() {
    let mut world = world();
    let settings = |page: &str| apps::Ask::Page {
        page: apps::Page::Settings(page.into()),
        press: Some("a1".into()),
    };
    world.asks_app(DRAW, 1, settings("sound"));
    assert_eq!(world.told_app(DRAW, 1), refused(Not::NoDesktop));
    world.has_desktop();
    for (id, page) in (2..).zip(["--list", "a/../b", "", "Sound"]) {
        world.asks_app(DRAW, id, settings(page));
        assert_eq!(world.told_app(DRAW, id), refused(Not::NotAllowed));
    }
    world.asks_app(DRAW, 10, settings("sound"));
    assert_eq!(world.told_app(DRAW, 10), [apps::Answer::Ok]);
    let start = Start {
        with: With::of("settings"),
        name: "settings".into(),
        terminal: false,
        files: vec!["sound".into()],
        // The desktop starts it only while the person is in the app, and in
        // front with the press alone.
        asked: Some(By { app: Some("org.draw".into()), press: Some("a1".into()), sent: None }),
    };
    assert_eq!(world.told_app(DESKTOP, 1), [apps::Answer::Start(start)]);
    let ls = apps::Page::Manual { name: "ls".into(), section: "1".into() };
    world.asks_app(DRAW, 11, apps::Ask::Page { page: ls, press: None });
    assert_eq!(world.told_app(DRAW, 11), refused(Not::Busy));
    assert_eq!(world.told_app(DESKTOP, 1), []);
    assert_eq!(world.does, []);
}
