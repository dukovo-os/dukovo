// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the thread of a folder tells, on folders of the host.

use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use file_work::allow::Refused;
use file_work::apps::{self, Manage, Recent};
use file_work::ask::{Answer, Ask, Back, Doing, Refusal, Trashed};
use file_work::plan::{Act, Moment};
use file_work::said::{Entry, Group, Why};
use futures_core::Stream;
use tokio::runtime::Runtime;

use super::item::{Inside, Item, May, There, What};
use super::line::{self, Line};
use super::news::{About, Change, News, Told};
use super::reader::CLOCK_EVERY;
use super::{AT_ONCE, Phase, Source};
use crate::kinds::Kind;
use crate::names::Name;
use crate::order::{Column, Order};
use crate::scratch::{Scratch, said};
use crate::work::played::Played;

/// How long a test waits for what is to come, however busy the machine is.
const PATIENCE: Duration = Duration::from_secs(20);

/// Stands for the window: it has the rows as it was told of them.
struct Window {
    line: Arc<Line>,
    news: Pin<Box<dyn Stream<Item = News> + Send>>,
    runtime: Runtime,
    rows: BTreeMap<String, Arc<Item>>,
    /// The rows each piece of news was about.
    pieces: Vec<Vec<Name>>,
    inside: BTreeMap<String, Inside>,
    phases: Vec<Phase>,
    facts: Vec<(usize, usize)>,
    about: Option<About>,
}

impl Window {
    fn open(path: &str) -> Window {
        Window::with(path, Column::Name, false)
    }

    /// Opens `path`, sorted by `column`, with what folders hold if `sizes`.
    fn with(path: &str, column: Column, sizes: bool) -> Window {
        Window::of(Source::Folder(path.to_owned()), column, sizes)
    }

    fn of(source: Source, column: Column, sizes: bool) -> Window {
        Window::on(Line::for_test(Order::default().sorted_by(column), sizes), source)
    }

    fn on(line: Line, source: Source) -> Window {
        let line = Arc::new(line);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let news = Box::pin(line::start(&line, source));
        Window {
            line,
            news,
            runtime,
            rows: BTreeMap::new(),
            pieces: Vec::new(),
            inside: BTreeMap::new(),
            phases: Vec::new(),
            facts: Vec::new(),
            about: None,
        }
    }

    /// Hears news until `there` says that what was waited for is there.
    fn until(&mut self, what: &str, there: impl Fn(&Window) -> bool) {
        while !there(self) {
            let news = {
                let _runtime = self.runtime.enter();
                let next = std::future::poll_fn(|context| self.news.as_mut().poll_next(context));
                self.runtime.block_on(async { tokio::time::timeout(PATIENCE, next).await })
            };
            let Ok(Some(news)) = news else {
                panic!("no news of {what}: {:?} {:?}", self.names(), self.phases)
            };
            self.hear(&news.0);
        }
    }

    fn hear(&mut self, told: &Told) {
        match told {
            Told::Rows { changes, .. } => {
                let key = |change: &Change| match change {
                    Change::Here(item) => Arc::clone(&item.key),
                    Change::Gone(key) => Arc::clone(key),
                };
                self.pieces.push(changes.iter().map(key).collect());
                for change in changes {
                    match change {
                        Change::Here(item) => {
                            self.rows.insert(item.key.to_string(), Arc::clone(item));
                        }
                        Change::Gone(key) => {
                            self.rows.remove(&**key).expect("a row that goes was there");
                        }
                    }
                }
            }
            Told::Only(names) => self.rows.retain(|name, _| names.contains(&**name)),
            Told::Inside(inside) => {
                self.inside.extend(inside.iter().map(|(name, inside)| (name.to_string(), *inside)));
            }
            Told::Phase(phase) => self.phases.push(phase.clone()),
            Told::Facts(there, of) => self.facts.push((*there, *of)),
            Told::About(about) => self.about = Some(*about),
            Told::Search(_) => {}
        }
    }

    fn until_ready(&mut self) {
        self.until("the folder", |window| window.phases.last() == Some(&Phase::Ready));
    }

    fn names(&self) -> Vec<&str> {
        self.rows.keys().map(String::as_str).collect()
    }

    fn size(&self, name: &str) -> Option<u64> {
        self.rows.get(name)?.size()
    }
}

fn names(names: &[&str]) -> Vec<Name> {
    names.iter().map(|name| Name::from(*name)).collect()
}

#[test]
fn a_small_folder_comes_in_one_piece_with_its_facts() {
    let folder = Scratch::new();
    folder.write("notes.txt", "twelve bytes");
    folder.write(".profile", "");
    folder.folder("photos");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    assert_eq!(window.names(), [".profile", "notes.txt", "photos"]);
    assert_eq!(window.pieces.iter().map(Vec::len).collect::<Vec<_>>(), [3]);
    assert_eq!(window.size("notes.txt"), Some(12));
    let notes = &window.rows["notes.txt"];
    assert_eq!((notes.what, notes.hidden), (What::File, false));
    assert_eq!(said(&notes.kind.words()), "Text document");
    assert!(notes.facts.as_ref().unwrap().seen.is_some());
    assert!(window.rows[".profile"].hidden);
    assert_eq!(window.rows["photos"].kind, Kind::Folder);
    let About { may, room, is_far } = window.about.expect("the folder itself was looked at");
    assert_eq!((may, is_far), (May { open: true, change: true }, false));
    assert!(room.unwrap().total >= room.unwrap().free);
}

#[test]
fn each_change_moves_its_own_row_and_no_other() {
    let folder = Scratch::new();
    folder.write("a", "");
    folder.write("b", "");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    folder.write("c", "new");
    window.until("the new file", |window| window.size("c") == Some(3));
    folder.write("a", "longer now");
    window.until("the write", |window| window.size("a") == Some(10));
    folder.rename("b", "d");
    window.until("the new name", |window| window.names() == ["a", "c", "d"]);
    folder.remove("a");
    window.until("the end of a file", |window| window.names() == ["c", "d"]);
    folder.remove("d");
    folder.folder("d");
    window.until("a folder in its place", |window| {
        window.rows.get("d").is_some_and(|row| row.what == What::Folder)
    });
    assert!(window.pieces.iter().all(|rows| rows.len() <= 2), "{:?}", window.pieces);
}

#[test]
fn a_file_with_new_rights_or_a_new_date_is_told_again() {
    let folder = Scratch::new();
    folder.write("a", "same");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    fs::set_permissions(folder.path("a"), Permissions::from_mode(0o700)).unwrap();
    window.until("the rights", |window| {
        window.rows["a"].facts.as_ref().unwrap().mode & 0o7777 == 0o700
    });
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "a name on Dukovo is text")]
fn a_name_that_is_no_text_has_no_row() {
    let folder = Scratch::new();
    let odd = std::ffi::OsStr::from_bytes(b"caf\xe9");
    fs::write(std::path::Path::new(&folder.path("")).join(odd), "").unwrap();
    folder.write("cafe", "");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    assert_eq!(window.names(), ["cafe"]);
}

#[test]
fn the_hidden_file_hides_names_and_its_change_shows_them() {
    let folder = Scratch::new();
    folder.write("bin", "");
    folder.write("notes", "");
    folder.write(".hidden", "bin\nmissing\n");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    assert!(window.rows["bin"].hidden);
    assert!(!window.rows["notes"].hidden);
    folder.write(".hidden", "notes\n");
    window.until("the other names", |window| {
        window.rows["notes"].hidden && !window.rows["bin"].hidden
    });
}

#[test]
fn a_link_says_where_it_leads_from_the_start() {
    let folder = Scratch::new();
    folder.folder("there");
    folder.write("file", "");
    for (to, name) in [("there", "to-folder"), ("file", "to-file"), ("nowhere", "broken")] {
        symlink(to, folder.path(name)).unwrap();
    }
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    let leads = |name: &str| window.rows[name].facts.as_ref().unwrap().leads.clone().unwrap();
    assert_eq!(leads("to-folder").there, There::Is(What::Folder));
    assert_eq!(leads("to-file").there, There::Is(What::File));
    assert_eq!(leads("broken").there, There::Nothing);
    assert_eq!(leads("broken").to, "nowhere");
    assert!(window.rows["to-folder"].is_folder());
    assert_eq!(window.rows["broken"].kind, Kind::BrokenLink);
}

#[test]
fn only_rows_on_the_screen_are_asked_what_may_be_done_with_them() {
    let folder = Scratch::new();
    folder.write("seen", "");
    folder.write("unseen", "");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    assert!(window.rows["seen"].access().is_none());
    window.line.want(names(&["seen"]));
    window.until("the row on the screen", |window| window.rows["seen"].access().is_some());
    let may = window.rows["seen"].access().unwrap().may;
    assert_eq!(may, May { open: true, change: true });
    assert!(window.rows["unseen"].access().is_none());
    // It stays known when the file changes.
    folder.write("seen", "more");
    window.until("the write", |window| window.size("seen") == Some(4));
    assert!(window.rows["seen"].access().is_some());
}

#[test]
fn a_downloaded_script_is_marked_until_it_may_be_run() {
    let folder = Scratch::new();
    folder.write("get.sh", "#!/bin/sh\n");
    folder.write("page.html", "");
    let marked = |name: &str| {
        let dir = sysapi::dir::Dir::open(&folder.path("")).unwrap();
        dir.set_xattr_at(name, "user.xdg.origin.url", Some(b"https://example.org/")).is_ok()
    };
    if !marked("get.sh") || !marked("page.html") {
        // The filesystem of the temporary files keeps no such mark.
        return;
    }
    let mut window = Window::open(&folder.path(""));
    window.line.want(names(&["get.sh", "page.html"]));
    window.until("the marks", |window| {
        window.rows.len() == 2 && window.rows.values().all(|row| row.access().is_some())
    });
    let downloaded = |window: &Window, name: &str| window.rows[name].access().unwrap().downloaded;
    assert!(downloaded(&window, "get.sh"));
    assert!(!downloaded(&window, "page.html"));
    // The right to run is not a yes: an archive or a copy brings it too.
    fs::set_permissions(folder.path("get.sh"), Permissions::from_mode(0o755)).unwrap();
    window.until("the right to run", |window| window.rows["get.sh"].runs());
    assert!(downloaded(&window, "get.sh"));
    file_types::marks::trust(fs::File::open(folder.path("get.sh")).unwrap()).unwrap();
    window.until("the yes", |window| !downloaded(window, "get.sh"));
}

#[test]
fn a_large_folder_comes_in_pieces_and_the_order_hears_how_far_it_is() {
    let folder = Scratch::new();
    let count = 20_000;
    (0..count).for_each(|number| folder.write(&format!("{number}"), ""));
    let mut window = Window::with(&folder.path(""), Column::Changed, false);
    window.until("all facts", |window| {
        window.phases.last() == Some(&Phase::Ready)
            && window.facts.last().is_none_or(|(there, of)| there == of)
            && window.rows.values().all(|row| row.facts.is_some())
    });
    assert_eq!(window.rows.len(), count);
    assert!(window.facts.is_sorted_by_key(|(there, _)| *there), "{:?}", window.facts);
}

#[test]
fn a_large_folder_begins_with_the_rows_at_the_top_of_its_order() {
    let folder = Scratch::new();
    let count = 4 * AT_ONCE;
    (0..count).for_each(|number| folder.write(&format!("{number:05}"), ""));
    let order = Order { down: true, ..Order::default() };
    let source = Source::Folder(folder.path(""));
    let mut window = Window::on(Line::for_test(order, false), source);
    window.until_ready();
    assert_eq!(window.rows.len(), count);
    let first = &window.pieces[0];
    assert!(first.len() <= AT_ONCE, "{}", first.len());
    // So few that the facts of all come with them are left for the window to
    // sort. A busy machine may have read no more by then.
    let few = first.len() <= CLOCK_EVERY;
    assert!(few || first.iter().rev().is_sorted(), "{first:?}");
    assert!(window.rows[&*first[0]].facts.is_some());

    // The files that were read before the last of these and are left for
    // later stand below them.
    let read = fs::read_dir(folder.path("")).unwrap().map(|entry| entry.unwrap().file_name());
    let read: Vec<Name> = read.map(|name| name.to_str().unwrap().into()).collect();
    let last = read.iter().rposition(|name| first.contains(name)).unwrap();
    let mut left = read[..last].iter().filter(|name| !first.contains(name));
    let lowest = first.iter().min().unwrap();
    assert!(left.all(|name| name < lowest));
}

#[test]
fn when_files_were_made_is_asked_of_all_only_for_the_order_by_it() {
    let folder = Scratch::new();
    folder.write("seen", "");
    folder.write("unseen", "");
    // The folder of the temporary files may be on a drive that keeps none.
    let kept = fs::metadata(folder.path("seen")).unwrap().created().is_ok();
    let made = |window: &Window, name: &str| window.rows[name].facts.as_ref()?.made;
    let mut window = Window::with(&folder.path(""), Column::Changed, false);
    window.until_ready();
    window.line.want(names(&["seen"]));
    window.until("the row on the screen", |window| window.rows["seen"].access().is_some());
    assert_eq!(made(&window, "seen").is_some(), kept);
    assert_eq!(made(&window, "unseen"), None);
    window.line.want_for(Order::default().sorted_by(Column::Made));
    window.until("the other", |window| made(window, "unseen").is_some() == kept);
}

#[test]
fn an_order_that_needs_no_facts_any_more_stops_waiting() {
    let folder = Scratch::new();
    folder.write("a", "");
    let mut window = Window::with(&folder.path(""), Column::Changed, false);
    window.until_ready();
    window.line.want_for(Order::default());
    folder.write("b", "");
    window.until("the next file", |window| window.rows.contains_key("b"));
    assert!(window.facts.last().is_none_or(|(there, of)| there == of));
}

#[test]
fn a_folder_that_goes_and_comes_back_is_there_again() {
    let above = Scratch::new();
    above.folder("way/folder");
    above.write("way/folder/a", "");
    let mut window = Window::open(&above.path("way/folder"));
    window.until_ready();
    // The folder above it gets another name: nothing in it changed.
    above.rename("way", "other");
    window.until("the end", |window| window.phases.last() == Some(&Phase::Gone));
    above.write("other/folder/b", "");
    above.rename("other", "way");
    window.until("the return", |window| {
        window.phases.last() == Some(&Phase::Ready) && window.names() == ["a", "b"]
    });
    above.remove("way");
    window.until("the end", |window| window.phases.last() == Some(&Phase::Gone));
    above.folder("way/folder");
    window.until("an empty one", |window| {
        window.phases.last() == Some(&Phase::Ready) && window.names().is_empty()
    });
}

#[test]
fn what_is_no_folder_is_said_to_be_none() {
    let folder = Scratch::new();
    folder.write("a", "");
    let mut window = Window::open(&folder.path("a"));
    window.until("the file", |window| window.phases.last() == Some(&Phase::NotAFolder));
    let mut window = Window::open(&folder.path("missing"));
    window.until("nothing", |window| window.phases.last() == Some(&Phase::Gone));
    folder.folder("missing");
    window.until_ready();
}

#[test]
fn a_closed_folder_names_its_owner_and_opens_when_it_may() {
    let above = Scratch::new();
    above.folder("closed");
    above.write("closed/a", "");
    fs::set_permissions(above.path("closed"), Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(above.path("closed")).is_ok() {
        // Nothing is closed to whoever runs the tests.
        return;
    }
    let mut window = Window::open(&above.path("closed"));
    window.until(
        "the closed folder",
        |window| matches!(window.phases.last(), Some(Phase::Closed { owner }) if !owner.is_empty()),
    );
    fs::set_permissions(above.path("closed"), Permissions::from_mode(0o700)).unwrap();
    // The rights of a closed folder tell nobody; the window asks.
    window.line.read_again();
    window.until("the open folder", |window| window.names() == ["a"]);
}

#[test]
fn a_new_thread_takes_out_what_went_while_there_was_none() {
    let folder = Scratch::new();
    folder.write("a", "");
    folder.write("b", "");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    window.line.stop();
    folder.remove("a");
    folder.write("c", "");
    window.line.read_again();
    window.until("the files of now", |window| window.names() == ["b", "c"]);
}

#[test]
fn a_row_the_window_asks_about_is_told_as_it_is_even_if_it_is_the_same() {
    let folder = Scratch::new();
    folder.write("a", "");
    let mut window = Window::open(&folder.path(""));
    window.until_ready();
    window.rows.clear();
    window.line.look_at(names(&["a", "missing"]));
    window.until("the row", |window| window.names() == ["a"]);
}

#[test]
fn what_folders_hold_is_counted_once_for_each_file() {
    let folder = Scratch::new();
    folder.folder("full/deep/deeper");
    folder.write("full/one", "12345");
    folder.write("full/deep/deeper/two", "123");
    fs::hard_link(folder.path("full/one"), folder.path("full/deep/again")).unwrap();
    symlink("/", folder.path("full/everything")).unwrap();
    folder.folder("empty");
    let mut window = Window::with(&folder.path(""), Column::Name, true);
    window.until("both folders", |window| window.inside.len() == 2);
    let full = Inside { bytes: 8, files: 3, folders: 2, closed: 0, whole: true };
    assert_eq!(window.inside["full"], full);
    assert_eq!(window.inside["empty"], Inside { whole: true, ..Inside::default() });
    folder.folder("late/one");
    window.until("a new folder", |window| {
        window.inside.get("late").is_some_and(|inside| inside.folders == 1)
    });
}

#[test]
fn a_count_for_the_properties_adds_up_and_ends() {
    let folder = Scratch::new();
    folder.folder("full");
    folder.write("full/one", "12345");
    folder.write("two", "123");
    let mut counts = Box::pin(super::inside(vec![folder.path("full"), folder.path("two")]));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let mut last = None;
    while let Some(inside) = runtime.block_on(async {
        let next = std::future::poll_fn(|context| counts.as_mut().poll_next(context));
        tokio::time::timeout(PATIENCE, next).await.expect("the count ends")
    }) {
        last = Some(inside);
    }
    let all = Inside { bytes: 8, files: 2, folders: 0, closed: 0, whole: true };
    assert_eq!(last, Some(all));
}

fn trashed(at: &str, from: Option<&str>) -> Trashed {
    Trashed {
        at: at.to_owned(),
        from: from.map(str::to_owned),
        when: Some("2026-12-23T17:04:09".into()),
        until: Some(2_000_000_000),
        folder: false,
        size: 7,
        drive: "/".into(),
    }
}

#[test]
fn the_trash_is_what_docd_says_with_the_names_things_had() {
    let folder = Scratch::new();
    folder.write("a.txt.2", "12345");
    let at = folder.path("a.txt.2");
    let mut played = Played::new();
    let mut window = Window::of(Source::Trash(played.docd()), Column::Deleted, false);
    played.accept();
    let back = played.asked_for(&Ask::Back);
    let trash = played.asked_for(&Ask::Trash);
    played.answer(back, Answer::Back(Box::default()));
    let gone = trashed("/nowhere/files/b", None);
    let rows = vec![trashed(&at, Some("/users/dana/a.txt")), gone];
    played.answer(trash, Answer::Trashed(Group { rows, more: false }));
    window.until_ready();
    let row = &window.rows[&*at];
    assert_eq!(&*row.name, "a.txt", "and not the one it has in the Trash");
    assert_eq!(row.size(), Some(5));
    let trashed_row = row.trashed.as_ref().unwrap();
    assert_eq!(trashed_row.from.as_deref(), Some("/users/dana/a.txt"));
    assert!(trashed_row.deleted.is_some() && trashed_row.goes.is_some());
    assert_eq!(&*window.rows["/nowhere/files/b"].name, "b", "its folder does not open");
    assert_eq!(window.rows["/nowhere/files/b"].size(), Some(7), "and docd says how large it is");
    // Something was put back: docd says that another act is the last, and
    // is asked again.
    let doing = Doing {
        id: 2,
        act: Act::PutBack,
        count: 1,
        first: "b".into(),
        from: None,
        to: None,
        client: None,
    };
    played.answer(back, Answer::Back(Box::new(Back { undo: Some(doing), redo: None })));
    let trash = played.asked_for(&Ask::Trash);
    let rows = vec![trashed(&at, Some("/users/dana/a.txt"))];
    played.answer(trash, Answer::Trashed(Group { rows, more: false }));
    window.until("the row that went", |window| window.rows.len() == 1);
    // Another program takes the last one out.
    folder.remove("a.txt.2");
    let trash = played.asked_for(&Ask::Trash);
    played.answer(trash, Answer::Trashed(Group { rows: Vec::new(), more: false }));
    window.until("an empty Trash", |window| window.rows.is_empty());
}

#[test]
fn recent_files_are_those_docd_says_that_are_there_and_no_folders() {
    let folder = Scratch::new();
    folder.write("a.txt", "12345");
    folder.write("b.txt", "1");
    fs::create_dir(folder.path("sub")).unwrap();
    let ask = Ask::Manage(Manage::Recent { since: None });
    let used = |names: &[(&str, i64)]| {
        let rows = names.iter().map(|&(name, at)| Recent {
            path: folder.path(name),
            at: Moment(at, 0),
            times: 1,
            app: None,
        });
        Answer::App(apps::Answer::Recent(Group { rows: rows.collect(), more: false }))
    };
    let mut played = Played::new();
    let mut window = Window::of(Source::Recent(played.docd()), Column::Opened, false);
    played.accept();
    let follows = played.asked_for(&Ask::Manage(Manage::Recents));
    let recent = played.asked_for(&ask);
    played.answer(follows, Answer::App(apps::Answer::Recents));
    played.answer(recent, used(&[("a.txt", 50), ("sub", 40), ("gone.txt", 30)]));
    window.until_ready();
    let row = &window.rows[&*folder.path("a.txt")];
    assert_eq!((&*row.name, row.size()), ("a.txt", Some(5)));
    assert_eq!(row.opened, Some(Box::new(Moment(50, 0))));
    assert_eq!(window.rows.len(), 1);
    // Another file is opened.
    played.answer(follows, Answer::App(apps::Answer::Recents));
    let recent = played.asked_for(&ask);
    played.answer(recent, used(&[("b.txt", 60), ("a.txt", 50)]));
    window.until("the second file", |window| window.rows.len() == 2);
    // One of them goes, and docd says nothing of it.
    folder.remove("a.txt");
    let recent = played.asked_for(&ask);
    played.answer(recent, used(&[("b.txt", 60), ("a.txt", 50)]));
    window.until("the row that went", |window| window.rows.len() == 1);
}

#[test]
fn an_administrators_folder_is_asked_for_once_and_again_only_on_request() {
    let folder = Scratch::new();
    let path = folder.path("");
    let mut played = Played::new();
    let source = Source::Administrator(path.clone(), played.docd());
    let mut window = Window::of(source, Column::Name, false);
    played.accept();
    let ask = Ask::Look { folder: path };
    let look = played.asked_for(&ask);
    let refusal = Refusal::NotAllowed(Refused::Canceled);
    played.answer(look, Answer::Refused(refusal));
    let is_closed =
        |phase: Option<&Phase>| matches!(phase, Some(Phase::Closed { owner }) if !owner.is_empty());
    window.until("the no", |window| is_closed(window.phases.last()));
    window.line.read_again();
    let look = played.asked_for(&ask);
    let entry = |name: &str, mode| Entry {
        name: name.into(),
        mode,
        size: 7,
        modified: Moment(5, 0),
        owner: (0, 0),
    };
    let rows = vec![entry("secret", 0o100_600), entry("deep", 0o040_700)];
    played.answer(look, Answer::Folder(Group { rows, more: false }));
    window.until_ready();
    assert_eq!(window.size("secret"), Some(7));
    assert_eq!(window.rows["deep"].what, What::Folder);
    window.line.read_again();
    let look = played.asked_for(&ask);
    played.answer(look, Answer::NoFolder(Why::Missing));
    window.until("the folder that went", |window| window.phases.last() == Some(&Phase::Gone));
}
