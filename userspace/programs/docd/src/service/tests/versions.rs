// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What programs ask of earlier versions, moves and drafts, and what the
//! versions hear of jobs. Threads and jobs are played.

use std::time::Duration;

use file_work::apps::{self, Manage, Refused as Not};
use file_work::ask::{Answer, Ask, Asked, Refusal, Saying, State};
use file_work::plan::{Act, Item, Moment, Seen, Step, Word};
use file_work::said::{Group, How, Left, Limits, Report, Why};
use file_work::versions::{Draft, Drafted, Kept};

use super::apps::{DRAW, NOT_ITS, PLAY, app, home, refused, world};
use super::{Does, Heard, ONE, World, ended, stopped};
use crate::desk::Conn;
use crate::handing::Given;
use crate::hands::{Entry, Hands};
use crate::tasks::{Came, Moves, Task};
use crate::versions::{Follow, Moved};

/// `x.txt` in the folder that `org.draw` has.
const ITS: &str = "/documents/1/work/x.txt";

fn keep(file: &str, app: Option<&str>) -> apps::Ask {
    let app = app.map(str::to_owned);
    apps::Ask::Keep { file: file.into(), why: Kept::Saved, beside: false, app }
}

fn rename(file: &str, name: &str) -> apps::Ask {
    apps::Ask::Move { file: file.into(), name: Some(name.into()), folder: None }
}

fn goes_to(file: &str, folder: &str) -> apps::Ask {
    apps::Ask::Move { file: file.into(), name: None, folder: Some(folder.into()) }
}

fn put_back(file: &str) -> apps::Ask {
    apps::Ask::PutBack { file: file.into() }
}

fn moves(from: &str, to: &str) -> Moves {
    Moves { from: home(from), to: home(to), back: false }
}

fn moved(from: &str, to: &str) -> Moved {
    Moved { from: home(from), to: home(to), joins: false }
}

fn step(from: &str, to: &str) -> Step {
    Step::Moved { from: home(from), to: home(to), seen: seen() }
}

fn seen() -> Seen {
    let then = Moment(1, 0);
    Seen { dev: 1, ino: 2, folder: false, size: 1, modified: then, changed: then }
}

impl World {
    fn hands(&self) -> &Hands {
        &self.service.apps.common.hands
    }

    /// Whether nobody is kept from changing the file at `place`.
    fn is_free(&self, place: &str) -> bool {
        let is_free = self.hands().begin_move(place);
        if is_free {
            self.hands().is_moved(place, None);
        }
        is_free
    }

    /// Has the thread find that the file can be moved, and gives the job
    /// that does it.
    fn may_move(&mut self, id: u32, moves: Moves) -> u64 {
        assert!(self.hands().begin_move(&moves.from));
        self.does.clear();
        self.hears(Heard::Came { conn: DRAW, id, came: Came::Moves(Ok(moves)) });
        self.started()[0]
    }

    /// The thread that has the versions follow and hands the file over.
    fn hands_over(&mut self) -> ((Conn, u32), Vec<Moved>, Option<Given>) {
        let handed = self.does().into_iter().find_map(|does| match does {
            Does::Task { conn, id, task: Task::Moved(moved, given) } => {
                Some(((conn, id), moved, given))
            }
            _ => None,
        });
        handed.expect("a thread that hands it over")
    }

    fn ends(&mut self, job: u64, steps: Vec<Step>) {
        self.says(job, Report::Steps(steps));
        self.says(job, Report::Ended(ended(0)));
    }
}

#[test]
fn an_app_asks_only_for_what_is_in_its_hands_to_be_changed() {
    let mut world = world();
    let mut id = 0;
    // The last one it may only read.
    for path in NOT_ITS.into_iter().chain(["/documents/2/a.txt"]) {
        for ask in [
            keep(path, None),
            apps::Ask::Versions { file: path.into() },
            apps::Ask::Version { file: path.into(), id: "1".into() },
            rename(path, "z.txt"),
            goes_to(path, "/documents/1/work"),
            goes_to(ITS, path),
            put_back(path),
        ] {
            id += 1;
            world.asks_app(DRAW, id, ask.clone());
            assert_eq!(world.told_app(DRAW, id), refused(Not::NotYours), "{ask:?}");
        }
    }
    assert_eq!(world.does, []);
}

#[test]
fn versions_are_a_threads_to_keep_for_whoever_asks() {
    let mut world = world();
    let file = || home("work/x.txt");
    // A confined app does not say for whom.
    world.asks_app(DRAW, 1, keep(ITS, Some("org.play")));
    world.asks_app(DRAW, 2, apps::Ask::Versions { file: ITS.into() });
    world.asks_app(DRAW, 3, apps::Ask::Version { file: ITS.into(), id: "7".into() });
    let kept =
        |app: &str| Task::Keep { file: file(), app: app.into(), why: Kept::Saved, beside: false };
    assert_eq!(
        world.tasks(),
        [
            (DRAW, 1, kept("org.draw")),
            (DRAW, 2, Task::Versions(file())),
            (DRAW, 3, Task::Version { file: file(), id: "7".into() }),
        ]
    );
    // Any other program does.
    world.asks_app(ONE, 1, keep(&file(), Some("text-editor")));
    assert_eq!(world.tasks(), [(ONE, 1, kept("text-editor"))]);
    for (id, app) in [(2, None), (3, Some("")), (4, Some("a/b"))] {
        world.asks_app(ONE, id, keep(&file(), app));
        assert_eq!(world.told_app(ONE, id), refused(Not::Unknown));
    }
    world.asks_app(DRAW, 4, apps::Ask::Settings);
    assert_eq!(world.tasks(), [(DRAW, 4, Task::Settings)]);
    world.manages(ONE, 5, Manage::VersionsUse);
    world.manages(ONE, 6, Manage::ClearVersions { app: "org.draw".into() });
    let clears = Task::ClearVersions("org.draw".into());
    assert_eq!(world.tasks(), [(ONE, 5, Task::VersionsUse), (ONE, 6, clears)]);
}

#[test]
fn drafts_are_listed_until_the_person_deletes_them() {
    let mut world = world();
    let draft = |id: &str, title: &str, at| Draft {
        id: id.into(),
        title: title.into(),
        detail: "Text\u{7}".into(),
        changed: Moment(at, 0),
    };
    let says = |world: &mut World, conn, id, drafts: Vec<Draft>, app: Option<&str>| {
        let app = app.map(str::to_owned);
        world.asks_app(conn, id, apps::Ask::Drafts { drafts, app });
        world.told_app(conn, id)
    };
    let dropped =
        |ids: &[&str]| vec![apps::Answer::Dropped(ids.iter().map(|id| (*id).to_owned()).collect())];
    let two = || vec![draft("1", "Unt\nitled", 5), draft("2", &"x".repeat(999), 9)];
    assert_eq!(says(&mut world, DRAW, 1, two(), None), dropped(&[]));
    let one = vec![draft("1", "Mine", 7)];
    assert_eq!(says(&mut world, ONE, 1, one, Some("text-editor")), dropped(&[]));
    world.manages(ONE, 2, Manage::Drafts);
    let told = world.told_app(ONE, 2);
    let [apps::Answer::Drafts(Group { rows, more: false })] = &told[..] else { panic!("{told:?}") };
    let mut listed: Vec<(&str, &str, usize)> = rows
        .iter()
        .map(|Drafted { app, draft, .. }| (&app[..], &draft.id[..], draft.title.len()))
        .collect();
    listed.sort_unstable();
    assert_eq!(listed, [("org.draw", "1", 8), ("org.draw", "2", 200), ("text-editor", "1", 4)]);
    assert!(rows.iter().all(|row| row.draft.detail == "Text"));

    world.manages(ONE, 3, Manage::DropDraft { app: "org.draw".into(), key: None, id: "2".into() });
    assert_eq!(world.told_app(ONE, 3), [apps::Answer::Ok]);
    // The app hears of it as it says again what it has, until it is gone.
    assert_eq!(says(&mut world, DRAW, 2, two(), None), dropped(&["2"]));
    assert_eq!(says(&mut world, DRAW, 3, Vec::new(), None), dropped(&[]));
    assert_eq!(says(&mut world, DRAW, 4, two(), None), dropped(&[]));
    world.asks_app(DRAW, 5, apps::Ask::Drafts { drafts: vec![draft("", "x", 1)], app: None });
    assert_eq!(world.answers(DRAW, 5), [Answer::Refused(Refusal::Words)]);
    world.hears(Heard::Said {
        conn: DRAW,
        asked: Asked { id: 6, ask: Ask::Manage(Manage::Drafts) },
    });
    assert_eq!(world.told_app(DRAW, 6), refused(Not::NotAllowed));
}

#[test]
fn an_app_gives_a_file_no_name_that_makes_it_something_else() {
    let mut world = world();
    for (id, name, why) in [
        (1, "x.sh", Not::NotAllowed),
        (2, "x", Not::NotAllowed),
        (3, ".x.txt", Not::NotAllowed),
        (4, "../x.txt", Not::Failed(Why::Name)),
        (5, "", Not::Failed(Why::Name)),
        (6, "a\nb.txt", Not::Failed(Why::Name)),
        (7, "..", Not::Failed(Why::Name)),
    ] {
        world.asks_app(DRAW, id, rename(ITS, name));
        assert_eq!(world.told_app(DRAW, id), refused(why), "{name:?}");
    }
    // Nor does it move the folder that it was handed.
    world.asks_app(DRAW, 8, rename("/documents/1/work", "other"));
    assert_eq!(world.told_app(DRAW, 8), refused(Not::NotAllowed));
    assert_eq!(world.does, []);
    // A program outside a sandbox could do it without being asked.
    world.asks_app(ONE, 1, rename(&home("x"), ".x.sh"));
    assert_eq!(world.tasks(), [(ONE, 1, Task::Move(moves("x", ".x.sh")))]);
}

#[test]
fn a_file_that_an_app_renames_is_its_own_at_the_new_place() {
    let mut world = world();
    let draw = app("org.draw", 71);
    let entry =
        Entry { place: home("b.txt"), change: true, ..super::apps::entry(("", false, true)) };
    assert_eq!(world.hands().hand(&draw.key, None, vec![entry.clone()]), Some(vec![3]));
    world.asks_app(DRAW, 1, rename("/documents/3/b.txt", "c.txt"));
    assert_eq!(world.tasks(), [(DRAW, 1, Task::Move(moves("b.txt", "c.txt")))]);
    assert!(world.hands().begin_move(&home("b.txt")));
    world.hears(Heard::Came { conn: DRAW, id: 1, came: Came::Moves(Ok(moves("b.txt", "c.txt"))) });
    let does = world.does();
    let [Does::Start { job, order }] = &does[..] else { panic!("{does:?}") };
    assert_eq!(order.plan.act, Act::Rename);
    assert_eq!(order.items, [Item::going(home("b.txt"), home("c.txt"))]);
    // It is no business of the app that this is a job.
    world.pass(Duration::from_secs(2));
    assert!(world.answers(DRAW, 1).is_empty());
    world.does.clear();
    world.ends(*job, vec![step("b.txt", "c.txt")]);
    let (asker, steps, given) = world.hands_over();
    assert_eq!((asker, steps), ((DRAW, 1), vec![moved("b.txt", "c.txt")]));
    let given = given.unwrap();
    assert_eq!((given.path(), &given.entry.place), ("/documents/3/c.txt".into(), &home("c.txt")));
    // The other app with that file has nothing there any more.
    let held = world.hands().held(|key| key.id == "org.draw");
    assert!(format!("{held:?}").contains("c.txt"));
    // Whoever writes to it by the old name comes to the new one.
    assert_eq!(world.hands().went_to(&home("b.txt"), 0), Some(home("c.txt")));
    assert!(world.is_free(&home("b.txt")) && world.is_free(&home("c.txt")));
    assert!(world.rows().is_empty() && world.service.apps.moves.is_empty());
    // It is an act like others.
    world.undo(9, *job);
    assert_eq!(world.started().len(), 1);
}

#[test]
fn a_file_goes_to_another_folder_that_the_app_has() {
    let mut world = world();
    let other = super::apps::entry(("other", true, true));
    let read = super::apps::entry(("read", true, false));
    let hands = world.hands();
    let handed = hands.hand(&app("org.draw", 71).key, None, vec![other, read]);
    assert_eq!(handed, Some(vec![3, 4]));
    world.asks_app(DRAW, 1, goes_to(ITS, "/documents/4/read"));
    assert_eq!(world.told_app(DRAW, 1), refused(Not::NotYours));
    let both = |name: &str| apps::Ask::Move {
        file: ITS.into(),
        name: Some(name.into()),
        folder: Some("/documents/3/other/deep".into()),
    };
    world.asks_app(DRAW, 2, both("y.txt"));
    let there = || moves("work/x.txt", "other/deep/y.txt");
    assert_eq!(world.tasks(), [(DRAW, 2, Task::Move(there()))]);
    let job = world.may_move(2, there());
    world.ends(job, vec![step("work/x.txt", "other/deep/y.txt")]);
    let (_, _, given) = world.hands_over();
    assert_eq!(given.unwrap().path(), "/documents/3/other/deep/y.txt");
    // Where it is already it goes at once.
    world.asks_app(DRAW, 3, goes_to(ITS, "/documents/1/work"));
    let tasks = world.tasks();
    let [(DRAW, 3, Task::Moved(none, Some(given)))] = &tasks[..] else { panic!("{tasks:?}") };
    assert_eq!((none.len(), Given::path(given)), (0, ITS.into()));
}

#[test]
fn what_an_app_asks_for_goes_through_no_link() {
    let mut world = world();
    let order = |world: &mut World| {
        let does = world.does();
        let [.., Does::Start { job, order }] = &does[..] else { panic!("{does:?}") };
        (*job, order.clone())
    };
    let came = |world: &mut World, conn, id, moves: Moves| {
        assert!(world.hands().begin_move(&moves.from));
        world.does.clear();
        world.hears(Heard::Came { conn, id, came: Came::Moves(Ok(moves)) });
    };
    world.asks_app(DRAW, 1, rename(ITS, "y.txt"));
    came(&mut world, DRAW, 1, moves("work/x.txt", "work/y.txt"));
    let (job, moved) = order(&mut world);
    assert!(moved.plan.through_none);
    world.ends(job, vec![step("work/x.txt", "work/y.txt")]);
    // Where it goes back to is what docd saw, whatever the Trash says later.
    let (bin, to) = (home(".local/share/Trash/files/x.txt"), home("work/x.txt"));
    world.asks_app(DRAW, 2, put_back(ITS));
    came(&mut world, DRAW, 2, Moves { from: bin.clone(), to: to.clone(), back: true });
    let (job, back) = order(&mut world);
    assert!(back.plan.through_none);
    assert_eq!(back.items, [Item::going(&*bin, &*to)]);
    world.ends(job, vec![Step::Back { at: bin, path: to, seen: seen() }]);
    // A program outside a sandbox may come by a link.
    world.asks_app(ONE, 1, rename(&home("x"), "y"));
    came(&mut world, ONE, 1, moves("x", "y"));
    assert!(!order(&mut world).1.plan.through_none);
}

#[test]
fn a_question_that_a_move_has_is_a_refusal() {
    let clashes = |more| Report::Clashes { rows: Vec::new(), more };
    let before = |limits| Report::Before(limits);
    let held = Report::Held { why: Why::DriveGone, path: home("x"), by_itself: false };
    for (report, why) in [
        (clashes(false), Why::Taken),
        (before(Limits { too_large_of: 1, ..Limits::default() }), Why::TooLarge),
        (before(Limits { renamed_of: 1, ..Limits::default() }), Why::Name),
        (before(Limits::default()), Why::Full),
        (held, Why::DriveGone),
    ] {
        let mut world = world();
        world.asks_app(DRAW, 1, rename(ITS, "y.txt"));
        let job = world.may_move(1, moves("work/x.txt", "work/y.txt"));
        world.says(job, report.clone());
        world.says(job, report);
        assert_eq!(world.told(), [(job, Word::Stop)]);
        // Nobody is asked.
        assert!(world.rows().iter().all(|row| row.state == State::Stopping));
        assert!(!world.is_free(&home("work/x.txt")));
        world.says(job, Report::Ended(stopped()));
        assert_eq!(world.told_app(DRAW, 1), refused(Not::Failed(why)));
        assert!(world.is_free(&home("work/x.txt")) && world.rows().is_empty());
        assert_eq!(world.hands().went_to(&home("work/x.txt"), 0), None);
    }
}

#[test]
fn a_move_that_fails_leaves_the_file_where_it_was() {
    let mut world = world();
    let there = || moves("work/x.txt", "work/y.txt");
    world.asks_app(DRAW, 1, rename(ITS, "y.txt"));
    world.does.clear();
    world.hears(Heard::Came { conn: DRAW, id: 1, came: Came::Moves(Err(Not::Busy)) });
    assert_eq!((world.told_app(DRAW, 1), world.does()), (refused(Not::Busy), vec![]));

    world.asks_app(DRAW, 2, rename(ITS, "y.txt"));
    let job = world.may_move(2, there());
    let left = Left { path: home("work/x.txt"), to: None, entry: None, why: Why::Denied };
    world.says(job, Report::Left(vec![left]));
    world.says(job, Report::Ended(ended(1)));
    assert_eq!(world.told_app(DRAW, 2), refused(Not::Failed(Why::Denied)));
    // It is the app that heard of it: nothing stays in the list.
    assert!(world.rows().is_empty() && world.is_free(&home("work/x.txt")));

    // A place of the system's.
    world.asks_app(DRAW, 3, rename(ITS, "y.txt"));
    let job = world.may_move(3, there());
    world.says(job, Report::Kept(home("work/y.txt")));
    assert_eq!(world.told_app(DRAW, 3), refused(Not::NotAllowed));
    assert!(world.is_free(&home("work/x.txt")) && world.service.apps.moves.is_empty());

    // The job is cut off.
    world.asks_app(DRAW, 4, rename(ITS, "y.txt"));
    let job = world.may_move(4, there());
    world.hears(Heard::Over { job });
    let cut_off = Why::Other("the work was cut off".into());
    assert_eq!(world.told_app(DRAW, 4), refused(Not::Failed(cut_off)));
    assert!(world.is_free(&home("work/x.txt")));

    // The person stops it.
    world.asks_app(DRAW, 5, rename(ITS, "y.txt"));
    let job = world.may_move(5, there());
    world.says_to(job, Saying::Stop);
    world.says(job, Report::Ended(stopped()));
    let stopped = Why::Other("the work was stopped".into());
    assert_eq!(world.told_app(DRAW, 5), refused(Not::Failed(stopped)));
}

#[test]
fn a_move_that_was_cut_off_can_go_on_without_the_app() {
    let mut world = world();
    world.asks_app(DRAW, 1, rename(ITS, "y.txt"));
    let job = world.may_move(1, moves("work/x.txt", "work/y.txt"));
    world.pass(Duration::from_secs(2));
    world.hears(Heard::Over { job });
    let cut_off = Why::Other("the work was cut off".into());
    assert_eq!(world.told_app(DRAW, 1), refused(Not::Failed(cut_off)));
    assert!(world.is_free(&home("work/x.txt")));
    assert_eq!(world.rows().len(), 1);
    world.says_to(job, Saying::Go);
    world.does.clear();
    world.ends(job, vec![step("work/x.txt", "work/y.txt")]);
    let follow = Does::Follow(Follow::Did(vec![moved("work/x.txt", "work/y.txt")]));
    assert!(world.does().contains(&follow));
    assert!(world.told_app(DRAW, 1).is_empty() && world.service.apps.moves.is_empty());
}

#[test]
fn a_move_goes_on_when_the_app_leaves() {
    let mut world = world();
    let entry = Entry { place: home("b.txt"), ..super::apps::entry(("", false, true)) };
    let key = app("org.draw", 71).key;
    assert_eq!(world.hands().hand(&key, None, vec![entry]), Some(vec![3]));
    // Before the thread is done: nothing is moved.
    world.asks_app(DRAW, 1, rename(ITS, "y.txt"));
    world.hears(Heard::Said { conn: DRAW, asked: Asked { id: 1, ask: Ask::Close } });
    assert!(world.hands().begin_move(&home("work/x.txt")));
    world.does.clear();
    let came = Came::Moves(Ok(moves("work/x.txt", "work/y.txt")));
    world.hears(Heard::Came { conn: DRAW, id: 1, came });
    assert_eq!(world.does(), []);
    assert!(world.is_free(&home("work/x.txt")) && world.service.apps.to_move.is_empty());
    // After: it is done, and the app has the file when it is back.
    world.asks_app(DRAW, 2, rename("/documents/3/b.txt", "c.txt"));
    let job = world.may_move(2, moves("b.txt", "c.txt"));
    world.hears(Heard::Left { conn: DRAW });
    world.does.clear();
    world.ends(job, vec![step("b.txt", "c.txt")]);
    let follow = Does::Follow(Follow::Did(vec![moved("b.txt", "c.txt")]));
    assert!(world.does().contains(&follow));
    assert_eq!(world.hands().entry(&key, 3).unwrap().place, home("c.txt"));
    assert!(world.is_free(&home("b.txt")));
}

#[test]
fn what_an_app_threw_away_goes_back_to_its_place() {
    let mut world = world();
    let bin = home(".local/share/Trash/files/x.txt");
    world.asks_app(DRAW, 1, put_back(ITS));
    assert_eq!(world.tasks(), [(DRAW, 1, Task::PutBack(home("work/x.txt")))]);
    let job = world.may_move(1, Moves { from: bin.clone(), to: home("work/x.txt"), back: true });
    let back = Step::Back { at: bin.clone(), path: home("work/x.txt"), seen: seen() };
    world.ends(job, vec![back]);
    let from_bin = vec![Moved { from: bin.clone(), to: home("work/x.txt"), joins: false }];
    assert_eq!(world.hands_over(), ((DRAW, 1), from_bin, None));
    assert!(world.is_free(&bin));
    // The other app has it not, and one without the right not either.
    world.asks_app(PLAY, 1, put_back(ITS));
    assert_eq!(world.told_app(PLAY, 1), refused(Not::NotYours));
}

/// What the versions hear since a test looked.
fn follows(world: &mut World) -> Vec<Follow> {
    let follows = world.does().into_iter().filter_map(|does| match does {
        Does::Follow(follow) => Some(follow),
        _ => None,
    });
    follows.collect()
}

#[test]
fn versions_hear_what_jobs_move_and_delete() {
    let mut world = World::new();
    // To the Trash and back, and what a move found there already.
    world.does_work(1, Act::Trash, vec![Item::new("/a")]);
    let trashed = Step::Trashed { from: "/a".into(), at: "/T/a".into(), seen: seen() };
    let found = Step::Found { from: "/b".into(), to: "/c".into(), seen: seen() };
    world.ends(1, vec![trashed, super::made("/d"), found]);
    let moved = |from: &str, to: &str, joins| Moved { from: from.into(), to: to.into(), joins };
    let all = vec![moved("/a", "/T/a", false), moved("/b", "/c", true)];
    assert_eq!(follows(&mut world), [Follow::Did(all)]);
    world.undo(2, 1);
    let undone = world.started()[0];
    let back = Step::Back { at: "/T/a".into(), path: "/a".into(), seen: seen() };
    world.ends(undone, vec![back]);
    assert_eq!(follows(&mut world), [Follow::Did(vec![moved("/T/a", "/a", false)])]);
    // What is copied has versions of its own.
    world.copies(3);
    let copies = world.started()[0];
    world.ends(copies, vec![super::made("/b")]);
    assert_eq!(follows(&mut world), []);
}

#[test]
fn versions_hear_what_is_deleted_for_good_before_and_after() {
    let mut world = World::new();
    let both = vec![Item::new("/a"), Item::new("/b")];
    world.does_work(1, Act::Delete, both);
    let paths = Some(vec!["/a".into(), "/b".into()]);
    assert_eq!(follows(&mut world), [Follow::Goes { job: 1, paths }]);
    world.says(1, Report::Ended(ended(0)));
    assert_eq!(follows(&mut world), [Follow::Went { job: 1 }]);
    world.asks(ONE, 2, Ask::Empty { drive: None });
    assert_eq!(follows(&mut world), [Follow::Goes { job: 2, paths: None }]);
    // Whatever it left is looked at by who hears of it.
    world.says(2, Report::Ended(file_work::said::Ended { how: How::Stopped, ..ended(0) }));
    assert_eq!(follows(&mut world), [Follow::Went { job: 2 }]);
    // What the Trash held too long.
    world.hears(Heard::Old(vec![Item::new("/T/old")]));
    let paths = Some(vec!["/T/old".into()]);
    assert_eq!(follows(&mut world), [Follow::Goes { job: 3, paths }]);
    // One that did nothing.
    world.says(3, Report::Kept("/T/old".into()));
    assert_eq!(follows(&mut world), [Follow::Went { job: 3 }]);
}
