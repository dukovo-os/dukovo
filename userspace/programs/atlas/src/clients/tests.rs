// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What clients can do with files, asked for as a client asks: through the
//! service for them, with a card for the person where one is due, over the
//! files of a home of the test's own and a docd that works on them.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{Answer as Says, CallResult, TestApp, TestCall, json};
use file_kit::opening::Table;
use file_kit::places::Where;
use file_kit::search::Finder;
use file_kit::work::Docd;
use file_work::apps;
use file_work::ask::{
    Answer, Ask, Client, Doing, End, Refusal, Row, Say, Saying, State, Trashed, Went, Work,
};
use file_work::plan::{Act, Item, Moment};
use file_work::said::{Ended, Group, How, Left as Remains, Progress, Why};
use file_work::testing::{PATIENCE, Played, done};
use finding::ask::{Answer as Told, Ask as Asks};
use finding::lines::Line;
use finding::order::Why as Found;
use finding::testing::{done as told, findd, row};
use launchers::openers::{Opener, Openers, Step};

use super::Files;
use super::numbers::Numbers;
use crate::common::Common;
use crate::kept::Kept;
use crate::pane::Left;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use crate::window::Atlas;

/// A home with a few folders and files.
fn home() -> Scratch {
    let home = Scratch::of_alex();
    home.write("documents/letters/anna.txt", "Dear Anna");
    home.write("documents/plan.txt", "First");
    home.write("documents/budget.txt", "0");
    home.write("documents/.secret", "x");
    home.folder("music");
    home
}

/// Atlas for the person whom `common` is of.
fn atlas(common: Common) -> TestApp {
    let at = Where::Folder(format!("{}/music", common.places().home().trim_end_matches('/')));
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .model_with(|| Files::with(Shared::of_app(), Numbers::default()))
        .model_with(Kept::default)
        .window(move || Atlas::at(at.clone(), Left::default()).window());
    let mut app = TestApp::new(app);
    app.settle();
    app
}

/// Atlas with a docd that answers what `script` makes of each request.
fn with_docd(
    home: &Scratch,
    script: impl FnMut(&Ask) -> Vec<Answer> + Send + 'static,
) -> (TestApp, Played) {
    let docd = Played::new(home, script);
    (atlas(home.common().served_by(Docd::new(docd.socket.clone()))), docd)
}

/// A path that has nothing, `path` or one like it, as docd finds one.
fn free(path: &str) -> String {
    let others = (2..).map(|number| format!("{path} {number}"));
    let mut all = [path.to_owned()].into_iter().chain(others);
    all.find(|path| fs::symlink_metadata(path).is_err()).unwrap()
}

/// What a docd answers that does the work, with a Trash in `home`. As the
/// real one does, it tells of the items in another order than it got them,
/// and of the folder that it makes for one that comes back.
fn works(home: &Scratch) -> impl FnMut(&Ask) -> Vec<Answer> + Send + 'static {
    let (trash, mut thrown) = (home.path(".trash"), Vec::<Trashed>::new());
    fs::create_dir(&trash).unwrap();
    let mut last = 0;
    move |ask| match ask {
        Ask::Do(Work { act, items, .. }) => {
            let (mut made, mut went) = (Vec::new(), Vec::new());
            for Item { path, to, .. } in items.items.iter().rev() {
                let mut to = to.as_deref().map(free);
                match act {
                    Act::MakeFolder => fs::create_dir(to.as_deref().unwrap()).unwrap(),
                    Act::Copy => drop(fs::copy(path, to.as_deref().unwrap()).unwrap()),
                    Act::Pack(_) => {
                        fs::write(to.as_deref().unwrap(), "ZIP").unwrap();
                        made.extend(to);
                        break;
                    }
                    Act::Trash => {
                        last += 1;
                        let at = format!("{trash}/{last}");
                        fs::rename(path, &at).unwrap();
                        thrown.push(Trashed {
                            at: at.clone(),
                            from: Some(path.clone()),
                            when: Some(format!("2026-12-23T17:04:{last:02}")),
                            until: None,
                            folder: false,
                            size: 5,
                            drive: "/".into(),
                        });
                        to = Some(at);
                    }
                    _ => {
                        let to = to.as_deref().unwrap();
                        let folder = Path::new(to).parent().unwrap();
                        if *act == Act::PutBack && !folder.exists() {
                            fs::create_dir(folder).unwrap();
                            made.push(folder.to_str().unwrap().to_owned());
                        }
                        fs::rename(path, to).unwrap();
                        thrown.retain(|trashed| trashed.at != *path);
                    }
                }
                match (act, to) {
                    (Act::MakeFolder | Act::Copy, to) => made.extend(to),
                    (_, to) => went.extend(to.map(|to| Went { from: path.clone(), to })),
                }
            }
            let Answer::Ended(end) = done(Some(1), made) else { unreachable!() };
            vec![Answer::Job(1), Answer::Ended(Box::new(End { went, ..*end }))]
        }
        Ask::Trash => vec![Answer::Trashed(Group { rows: thrown.clone(), more: false })],
        _ => vec![Answer::Ok],
    }
}

/// Runs `app` until `call` has ended.
fn ends(app: &mut TestApp, call: &TestCall) -> CallResult {
    let begun = Instant::now();
    while !call.is_done() {
        assert!(begun.elapsed() < PATIENCE, "the call does not end, with {:?} shown", app.card());
        app.settle();
        std::thread::sleep(Duration::from_millis(2));
    }
    call.result()
}

/// What the client gets for `action`, which the person allows on a card that
/// says `card`.
fn allowed(app: &mut TestApp, action: &str, with: serde_json::Value, card: &str) -> CallResult {
    let call = app.mcp_call(action, with);
    let shown = app.card().unwrap_or_else(|| panic!("no card for {action}: {:?}", call.is_done()));
    assert_eq!(plain(&shown.text), card);
    app.answer_card(Says::Allow);
    ends(app, &call)
}

/// The same, whatever the card says.
fn allow(app: &mut TestApp, action: &str, with: serde_json::Value) -> CallResult {
    let call = app.mcp_call(action, with);
    if app.card().is_some() {
        app.answer_card(Says::Allow);
    }
    ends(app, &call)
}

/// `text` without the marks around what is put in it.
fn plain(text: &str) -> String {
    text.replace(['\u{2068}', '\u{2069}'], "")
}

/// The number of the file at `path`, as the client learns it.
fn number(app: &mut TestApp, path: &str) -> serde_json::Value {
    let result = allow(app, "files.at", json!({ "path": path }));
    assert!(result.is_ok(), "{path}: {}", result.text());
    result.structured().unwrap()["file"].clone()
}

/// The words of the names that `rows` have.
fn names(rows: &serde_json::Value) -> Vec<&str> {
    rows.as_array().unwrap().iter().map(|row| row["name"].as_str().unwrap()).collect()
}

/// The work that docd is asked for next, and for whom.
fn work(docd: &Played) -> (Act, Vec<Item>, Option<Client>) {
    loop {
        if let Ask::Do(Work { act, items, client, .. }) = docd.asked() {
            return (act, items.items, client);
        }
    }
}

/// Whether docd was asked for no work.
fn was_not_asked(docd: &Played) -> bool {
    std::iter::from_fn(|| docd.asked_yet()).all(|ask| !matches!(ask, Ask::Do(_)))
}

mod looks {
    use super::*;

    #[test]
    fn a_folder_is_listed_once_the_person_said_yes() {
        let home = home();
        let mut app = atlas(home.common());
        // The places say nothing of the person's files.
        let call = app.mcp_call("files.places", json!({}));
        assert!(app.card().is_none());
        let places = ends(&mut app, &call).structured().unwrap()["places"].clone();
        let mut named = names(&places);
        // The folder for everyone is there on a Dukovo.
        named.retain(|name| *name != "For everyone");
        assert_eq!(named, ["Home", "Documents", "Music"]);
        let documents = &places[1]["folder"];

        let call = app.mcp_call("files.list", json!({ "folder": documents }));
        assert_eq!(plain(&app.card().unwrap().text), "the names in Documents");
        app.answer_card(Says::Deny);
        assert!(ends(&mut app, &call).is_error());

        let list = allow(&mut app, "files.list", json!({ "folder": documents }));
        let list = list.structured().unwrap();
        assert_eq!(names(&list["files"]), ["letters", "budget.txt", "plan.txt"]);
        assert_eq!((&list["of"], &list["next"]), (&json!(3), &json!(null)));
        let [letters, budget] = [&list["files"][0], &list["files"][1]];
        assert_eq!((&letters["kind"], &letters["size"]), (&json!("Folder"), &json!(null)));
        assert_eq!((&budget["kind"], &budget["size"]), (&json!("Text document"), &json!("1")));
        assert_eq!(number(&mut app, "~/documents/budget.txt"), budget["file"]);
    }

    #[test]
    fn a_long_folder_comes_in_parts() {
        let home = home();
        for number in 0..450 {
            home.write(&format!("music/{number:03}.flac"), "");
        }
        let mut app = atlas(home.common());
        let music = number(&mut app, "~/music");
        let mut all = Vec::new();
        let mut from = json!(null);
        loop {
            let with = json!({ "folder": music, "from": from });
            let part = allow(&mut app, "files.list", with);
            let part = part.structured().unwrap();
            assert_eq!(part["of"], json!(450));
            all.extend(names(&part["files"]).into_iter().map(str::to_owned));
            from = part["next"].clone();
            if from.is_null() {
                break;
            }
        }
        assert_eq!(all, (0..450).map(|number| format!("{number:03}.flac")).collect::<Vec<_>>());
    }

    #[test]
    fn details_say_whose_a_file_is_and_what_the_person_may() {
        let home = home();
        symlink("/etc", home.path("documents/system")).unwrap();
        let mut app = atlas(home.common());
        let plan = number(&mut app, "documents/plan.txt");
        let card = "the details of ~/documents/plan.txt";
        let details = allowed(&mut app, "files.details", json!({ "file": plan }), card);
        let details = details.structured().unwrap();
        assert_eq!(details["folder"], json!(home.path("documents")));
        assert_eq!((&details["may-open"], &details["size"]), (&json!(true), &json!("5")));
        // The link is one of the person's files; what it leads to is not.
        let link = number(&mut app, "documents/system");
        let details = allow(&mut app, "files.details", json!({ "file": link }));
        assert_eq!(details.structured().unwrap()["leads-to"], json!(null));
        symlink("../music", home.path("documents/songs")).unwrap();
        let songs = number(&mut app, "documents/songs");
        let details = allow(&mut app, "files.details", json!({ "file": songs }));
        let leads = details.structured().unwrap()["leads-to"].clone();
        let music = number(&mut app, "music");
        assert_eq!(number(&mut app, leads.as_str().unwrap()), music);
        let list = allow(&mut app, "files.list", json!({ "folder": link }));
        assert!(list.text().contains("not among the person's own files"), "{}", list.text());
    }

    #[test]
    fn what_is_hidden_is_not_found_and_a_number_nobody_gave_asks_nothing() {
        let home = home();
        let mut app = atlas(home.common());
        let hidden = allow(&mut app, "files.at", json!({ "path": "~/documents/.secret" }));
        assert!(hidden.is_error() && hidden.text().contains("hidden"), "{}", hidden.text());
        let call = app.mcp_call("files.trash", json!({ "files": [77] }));
        assert!(app.card().is_none(), "there is nothing to say yes to");
        assert!(ends(&mut app, &call).text().contains("No file has this number"));
    }

    #[test]
    fn a_search_says_when_not_all_was_looked_at() {
        let home = home();
        let documents = home.path("documents");
        findd(home.path(".find"), move |ask| match ask {
            Asks::Find(_) => {
                let rows = vec![row(&documents, "plan.txt", Found::Begins)];
                let half =
                    Told::Done(finding::ask::Done { found: 1, half: true, ..<_>::default() });
                vec![(0, Told::Found(rows)), (0, half)]
            }
            _ => Vec::new(),
        });
        let finder = Finder::at(home.path(".find"), home.path(""));
        let mut app = atlas(home.common().finding_with(finder));
        let found = allow(&mut app, "files.search", json!({ "words": "plan" }));
        let found = found.structured().unwrap();
        assert_eq!((names(&found["files"]), &found["whole"]), (vec!["plan.txt"], &json!(false)));
    }

    #[test]
    fn it_is_said_that_a_search_gives_lines_of_files() {
        let offered = include_str!("../../actions.toml");
        let commands = include_str!("../../commands/files.toml");
        assert!(offered.contains("gives the lines"), "{offered}");
        assert!(!offered.contains("does not read what is in a file"), "{offered}");
        assert!(commands.contains("it gives the line"), "{commands}");
        let title = t!("files-query-search").in_english();
        assert_eq!(title, "Search for files and read the lines found");
    }

    #[test]
    fn a_search_gives_the_line_with_the_words() {
        let home = home();
        let documents = home.path("documents");
        findd(home.path(".find"), move |ask| match ask {
            Asks::Find(_) => {
                let rows = vec![
                    row(&documents, "plan.txt", Found::Begins),
                    row(&documents, ".secret", Found::Begins),
                    row(&format!("{documents}/letters"), "anna.txt", Found::Inside),
                ];
                vec![(0, Told::Found(rows)), told(3)]
            }
            Asks::Lines { paths, .. } => {
                let line = |path: &String| {
                    let text = String::from("Dear Anna");
                    let hits = std::iter::once(5..9).collect();
                    path.ends_with("anna.txt").then_some(Line { text, hits })
                };
                vec![(0, Told::Lines(paths.iter().map(line).collect()))]
            }
            _ => Vec::new(),
        });
        let finder = Finder::at(home.path(".find"), home.path(""));
        let mut app = atlas(home.common().finding_with(finder));
        let documents = number(&mut app, "documents");
        let with = json!({ "words": "anna", "folder": documents });
        let card = "the files in Documents that anna finds, and the lines with it";
        let found = allowed(&mut app, "files.search", with, card);
        let found = found.structured().unwrap();
        assert_eq!(names(&found["files"]), ["plan.txt", "anna.txt"], "nothing hidden");
        assert_eq!(found["files"][1]["line"], json!("Dear Anna"));
        assert_eq!(found["whole"], json!(true));
        assert_eq!(found["files"][0]["file"], number(&mut app, "documents/plan.txt"));
    }
}

mod changes {
    use super::*;

    #[test]
    fn a_file_keeps_its_number_wherever_it_goes() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let plan = number(&mut app, "documents/plan.txt");
        let card = "Rename plan.txt to list.txt\nFrom: ~/documents";
        let with = json!({ "file": plan, "name": "list.txt" });
        let renamed = allowed(&mut app, "files.rename", with, card);
        let made = json!([{ "file": plan, "name": "list.txt" }]);
        assert_eq!(renamed.structured().unwrap()["files"], made, "{}", renamed.text());
        let (act, items, client) = work(&docd);
        assert_eq!((act, client), (Act::Rename, Some(Client { name: "Test".into(), app: None })));
        assert!(items[0].free && items[0].seen.is_some());

        let letters = number(&mut app, "documents/letters");
        let card = "Move list.txt to letters\nFrom: ~/documents\nTo: ~/documents/letters";
        let with = json!({ "files": [plan], "folder": letters });
        let moved = allowed(&mut app, "files.move", with.clone(), card);
        assert_eq!(moved.structured().unwrap()["files"], made);
        assert_eq!(work(&docd).0, Act::Move);
        assert!(fs::exists(home.path("documents/letters/list.txt")).unwrap());

        // Once more it is there already, and docd has nothing to do.
        let again = allow(&mut app, "files.move", with);
        let again = again.structured().unwrap();
        assert_eq!((&again["files"], names(&again["left"])), (&json!([]), vec!["list.txt"]));
        assert_eq!(again["left"][0]["why"], json!("It is in that folder already."));
        assert!(was_not_asked(&docd));

        // A number of the folder follows with all that is in it.
        let with = json!({ "file": letters, "name": "post" });
        assert!(allow(&mut app, "files.rename", with).is_ok());
        let details = allow(&mut app, "files.details", json!({ "file": plan }));
        let folder = home.path("documents/post");
        assert_eq!(details.structured().unwrap()["folder"], json!(folder), "{}", details.text());
    }

    #[test]
    fn copies_and_new_folders_have_numbers_of_their_own_and_free_names() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let [documents, plan] =
            ["documents", "documents/plan.txt"].map(|path| number(&mut app, path));
        let with = json!({ "files": [plan], "folder": documents });
        let card = "Copy plan.txt to Documents\nFrom: ~/documents\nTo: ~/documents";
        let copied = allowed(&mut app, "files.copy", with, card);
        let copy = copied.structured().unwrap()["files"][0].clone();
        assert_eq!(copy["name"], json!("plan.txt 2"), "{}", copied.text());
        assert_ne!(copy["file"], plan);
        assert_eq!(work(&docd).0, Act::Copy);

        let with = json!({ "folder": documents, "name": "letters" });
        let card = "Make the folder letters in Documents\nTo: ~/documents";
        let made = allowed(&mut app, "files.new-folder", with, card);
        let made = made.structured().unwrap()["files"][0].clone();
        assert_eq!(made["name"], json!("letters 2"), "the name was taken");
        // The new one can be used at once.
        let with = json!({ "files": [plan, copy["file"]], "folder": made["file"] });
        let moved = allow(&mut app, "files.move", with);
        let moved = moved.structured().unwrap()["files"].clone();
        assert_eq!(names(&moved), ["plan.txt", "plan.txt 2"]);
    }

    #[test]
    fn each_number_stays_with_its_file_in_whatever_order_the_work_was_done() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let names = ["plan.txt", "budget.txt", "letters/anna.txt"];
        let files = names.map(|name| number(&mut app, &format!("documents/{name}")));
        let folder = |app: &mut TestApp, file: &serde_json::Value| {
            let details = allow(app, "files.details", json!({ "file": file }));
            let details = details.structured().unwrap_or_else(|| panic!("{}", details.text()));
            (details["name"].clone(), details["folder"].clone())
        };
        let music = number(&mut app, "music");
        // One of them twice is that one once.
        let with = json!({ "files": [files[0], files[1], files[0], files[2]], "folder": music });
        let moved = allow(&mut app, "files.move", with);
        let moved = moved.structured().unwrap();
        let of = |file: usize, name: &str| json!({ "file": files[file], "name": name });
        let all = json!([of(0, "plan.txt"), of(1, "budget.txt"), of(2, "anna.txt")]);
        assert_eq!((&moved["files"], &moved["more"]), (&all, &json!(0)));
        assert_eq!(work(&docd).1.len(), 3);
        assert_eq!(folder(&mut app, &files[0]), (json!("plan.txt"), json!(home.path("music"))));

        // Its folder is made again for what comes back, and has no part in
        // it.
        let with = json!({ "files": [files[0], files[1]] });
        assert!(allow(&mut app, "files.trash", with.clone()).is_ok());
        fs::remove_dir_all(home.path("music")).unwrap();
        let back = allow(&mut app, "files.put-back", with);
        let both = json!([of(0, "plan.txt"), of(1, "budget.txt")]);
        assert_eq!(back.structured().unwrap()["files"], both, "{}", back.text());
        assert_eq!(folder(&mut app, &files[1]), (json!("budget.txt"), json!(home.path("music"))));
    }

    #[test]
    fn files_that_docd_has_no_room_to_name_are_counted() {
        let home = home();
        let mut works = works(&home);
        let (mut app, _docd) = with_docd(&home, move |ask| {
            let mut answers = works(ask);
            if let Some(Answer::Ended(end)) = answers.last_mut() {
                end.went.truncate(1);
                end.made.truncate(1);
            }
            answers
        });
        let [plan, budget, music] = ["documents/plan.txt", "documents/budget.txt", "music"]
            .map(|path| number(&mut app, path));
        let with = json!({ "files": [plan, budget], "folder": music });
        for action in ["files.copy", "files.move"] {
            let done = allow(&mut app, action, with.clone());
            let done = done.structured().unwrap();
            assert_eq!((names(&done["files"]).len(), &done["more"]), (1, &json!(1)), "{action}");
        }
    }

    #[test]
    fn what_has_its_name_in_the_trash_by_now_is_not_put_back_for_it() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let [plan, budget] =
            ["plan.txt", "budget.txt"].map(|name| number(&mut app, &format!("documents/{name}")));
        assert!(allow(&mut app, "files.trash", json!({ "files": [plan, budget] })).is_ok());
        for _ in 0..2 {
            let trash = allow(&mut app, "files.trashed", json!({}));
            let rows = trash.structured().unwrap()["files"].clone();
            let ids: Vec<_> = rows.as_array().unwrap().iter().map(|row| &row["file"]).collect();
            assert_eq!(ids, [&plan, &budget], "the numbers stay");
        }
        let (_, was, _) = work(&docd);
        assert!(allow(&mut app, "files.put-back", json!({ "files": [plan] })).is_ok());
        let (_, items, _) = work(&docd);
        assert_eq!(items[0].to, was.iter().map(|item| Some(item.path.clone())).next().unwrap());
        assert!(items[0].seen.is_some(), "docd leaves another file alone");

        // The way back leads somewhere else by now.
        fs::rename(home.path("documents"), home.path("papers")).unwrap();
        symlink("music", home.path("documents")).unwrap();
        let back = allow(&mut app, "files.put-back", json!({ "files": [budget] }));
        assert!(back.is_error() && back.text().contains("a link"), "{}", back.text());
        assert!(was_not_asked(&docd));
    }

    #[test]
    fn a_link_takes_nothing_and_opens_nothing() {
        let home = home();
        symlink("../music", home.path("documents/invoices")).unwrap();
        symlink("plan.txt", home.path("documents/plan")).unwrap();
        let (mut app, docd) = with_docd(&home, works(&home));
        let [plan, folder, file] = ["plan.txt", "invoices", "plan"]
            .map(|name| number(&mut app, &format!("documents/{name}")));
        let music = number(&mut app, "music");
        for (action, with) in [
            ("files.move", json!({ "files": [plan], "folder": folder })),
            ("files.new-folder", json!({ "folder": folder, "name": "2027" })),
            ("files.open", json!({ "file": file })),
            ("files.rename", json!({ "file": file, "name": "plans" })),
            ("files.copy", json!({ "files": [plan, file], "folder": music })),
            ("files.move", json!({ "files": [folder], "folder": music })),
            ("files.trash", json!({ "files": [file] })),
            ("files.compress", json!({ "files": [plan, file], "name": "all" })),
        ] {
            let result = allow(&mut app, action, with);
            assert!(result.text().starts_with("This is a link."), "{action}: {}", result.text());
        }
        assert!(was_not_asked(&docd));
    }

    #[test]
    fn what_goes_to_the_trash_comes_back_by_the_same_number() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let [plan, budget] =
            ["plan.txt", "budget.txt"].map(|name| number(&mut app, &format!("documents/{name}")));
        let with = json!({ "files": [plan, budget] });
        let card = "Put 2 items in the Trash\nItems: plan.txt and budget.txt\nFrom: ~/documents";
        let thrown = allowed(&mut app, "files.trash", with, card);
        let thrown = thrown.structured().unwrap();
        assert_eq!(names(&thrown["files"]), ["plan.txt", "budget.txt"], "{thrown}");
        assert!(!fs::exists(home.path("documents/plan.txt")).unwrap());

        let trash = allowed(&mut app, "files.trashed", json!({}), "what is in the Trash");
        let trash = trash.structured().unwrap();
        assert_eq!(names(&trash["files"]), ["plan.txt", "budget.txt"], "the last one first");
        assert_eq!(trash["files"][0]["file"], plan);
        assert_eq!(trash["files"][0]["from"], json!(home.path("documents")));

        // In the Trash it can only be put back.
        let opened = allow(&mut app, "files.open", json!({ "file": plan }));
        assert!(opened.text().contains("in the Trash"), "{}", opened.text());
        let card = "Put plan.txt back where it was\nTo: ~/documents";
        let back = allowed(&mut app, "files.put-back", json!({ "files": [plan] }), card);
        assert_eq!(back.structured().unwrap()["files"][0]["file"], plan, "{}", back.text());
        assert_eq!(fs::read(home.path("documents/plan.txt")).unwrap(), b"First");
        let again = allow(&mut app, "files.put-back", json!({ "files": [plan] }));
        assert_eq!(again.text(), "This is not in the Trash.");
        let acts: Vec<_> = (0..2).map(|_| work(&docd).0).collect();
        assert_eq!(acts, [Act::Trash, Act::PutBack]);
    }

    #[test]
    fn files_are_packed_beside_the_first_of_them() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let [plan, letters] =
            ["documents/plan.txt", "documents/letters"].map(|path| number(&mut app, path));
        let with = json!({ "files": [plan, letters], "name": "papers" });
        let card = "Pack 2 items into the ZIP file papers\nItems: plan.txt and letters\n\
                    From: ~/documents\nHidden files in them: Go too";
        let packed = allowed(&mut app, "files.compress", with, card);
        let packed = packed.structured().unwrap()["files"].clone();
        assert_eq!(names(&packed), ["papers.zip"]);
        assert_ne!(packed[0]["file"], plan);
        let (act, items, _) = work(&docd);
        assert!(matches!(act, Act::Pack(pack) if pack.password.is_none() && !pack.throw));
        let to = Some(home.path("documents/papers.zip"));
        assert!(items.iter().all(|item| item.to == to && item.free), "{items:?}");
    }

    #[test]
    fn another_file_in_the_place_of_one_is_left_alone() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let plan = number(&mut app, "documents/plan.txt");
        // Both are there for a moment, so that they are two.
        fs::write(home.path("documents/new"), "Another").unwrap();
        fs::rename(home.path("documents/new"), home.path("documents/plan.txt")).unwrap();
        let call = app.mcp_call("files.trash", json!({ "files": [plan] }));
        app.answer_card(Says::Allow);
        let gone = ends(&mut app, &call);
        assert!(gone.is_error() && gone.text().contains("no longer there"), "{}", gone.text());
        assert!(was_not_asked(&docd));
    }

    #[test]
    fn a_new_file_with_the_name_and_the_place_on_the_drive_of_one_that_is_gone_is_another() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let path = home.path("documents/plan.txt");
        let list = number(&mut app, "documents");
        let was = fs::metadata(&path).unwrap();
        let rows = allow(&mut app, "files.list", json!({ "folder": list }));
        let rows = rows.structured().unwrap()["files"].clone();
        let plan = &rows.as_array().unwrap().iter().find(|row| row["name"] == "plan.txt").unwrap();
        // Many drives give the number of a file that is gone to the next.
        fs::remove_file(&path).unwrap();
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(5));
            fs::write(&path, "Another").unwrap();
            if fs::metadata(&path).unwrap().ino() == was.ino() {
                break;
            }
            fs::remove_file(&path).unwrap();
        }
        fs::write(&path, "Another").unwrap();
        let gone = allow(&mut app, "files.trash", json!({ "files": [plan["file"]] }));
        assert!(gone.is_error() && gone.text().contains("no longer there"), "{}", gone.text());
        assert!(was_not_asked(&docd));
    }

    #[test]
    fn what_makes_no_sense_is_not_asked_of_docd() {
        let home = home();
        let (mut app, docd) = with_docd(&home, works(&home));
        let plan = number(&mut app, "documents/plan.txt");
        let documents = number(&mut app, "documents");
        let top = number(&mut app, "~");
        home.write("documents/.hidden", "kept.txt\n");
        let many = vec![plan.clone(); 201];
        for (action, with, why) in [
            ("files.trash", json!({ "files": [] }), "Say which files."),
            ("files.trash", json!({ "files": many }), "This is more than 200 files."),
            ("files.rename", json!({ "file": plan, "name": ".plan" }), "cannot begin with a dot"),
            ("files.rename", json!({ "file": plan, "name": "a/b" }), "/"),
            ("files.rename", json!({ "file": plan, "name": "" }), "name"),
            ("files.new-folder", json!({ "folder": documents, "name": ".." }), ".."),
            ("files.new-folder", json!({ "folder": plan, "name": "in" }), "This is not a folder."),
            (
                "files.copy",
                json!({ "files": [documents], "folder": plan }),
                "This is not a folder.",
            ),
            ("files.put-back", json!({ "files": [plan] }), "This is not in the Trash."),
            (
                "files.copy",
                json!({ "files": [top], "folder": documents }),
                "This is the whole home of the person",
            ),
            (
                "files.trash",
                json!({ "files": [plan, documents] }),
                "One of these is in another of them.",
            ),
            (
                "files.rename",
                json!({ "file": plan, "name": "kept.txt" }),
                "That folder hides this name",
            ),
        ] {
            let result = allow(&mut app, action, with.clone());
            let text = plain(result.text());
            assert!(result.is_error() && text.contains(why), "{action} {with}: {text}");
        }
        assert!(was_not_asked(&docd));
    }

    #[test]
    fn what_was_left_out_is_told_and_nobody_is_asked_for_a_password() {
        let home = home();
        let left = |path: &str, why| Remains { path: path.into(), to: None, why, entry: None };
        let (budget, top) = (home.path("documents/budget.txt"), home.path("music"));
        let mut denies_all = false;
        let (mut app, docd) = with_docd(&home, move |ask| match ask {
            Ask::Do(Work { items, .. }) => {
                let Answer::Ended(end) = done(None, Vec::new()) else { unreachable!() };
                let end = if std::mem::replace(&mut denies_all, true) {
                    End { left: vec![left(&items.items[0].path, Why::Denied)], ..*end }
                } else {
                    let made = vec![format!("{top}/plan.txt")];
                    End { left: vec![left(&budget, Why::Denied)], made, ..*end }
                };
                fs::write(format!("{top}/plan.txt"), "First").unwrap();
                vec![Answer::Job(4), Answer::Ended(Box::new(end))]
            }
            _ => vec![Answer::Ok],
        });
        let [plan, budget, music] = ["documents/plan.txt", "documents/budget.txt", "music"]
            .map(|path| number(&mut app, path));
        let with = json!({ "files": [plan, budget], "folder": music });
        let copied = allow(&mut app, "files.copy", with);
        let copied = copied.structured().unwrap();
        assert_eq!(names(&copied["files"]), ["plan.txt"]);
        let why = "This needs an administrator. The person can do it in Atlas.";
        assert_eq!(copied["left"], json!([{ "name": "budget.txt", "why": why }]));
        // The client heard of it, so no row stays for the person.
        let seen = Ask::Say(Say { job: 4, say: Saying::Seen });
        while docd.asked() != seen {}
        // With nothing done the call fails.
        let denied = allow(&mut app, "files.trash", json!({ "files": [plan] }));
        assert!(denied.is_error());
        assert_eq!(denied.text(), why);
    }
}

mod cards {
    use super::*;

    #[test]
    fn what_was_left_out_in_a_folder_is_told_by_the_folder_that_the_client_named() {
        let home = home();
        home.write("documents/.keys/work", "x");
        let documents = home.path("documents");
        let (mut app, _docd) = with_docd(&home, move |ask| match ask {
            Ask::Do(_) => {
                let left = |name: &str, why| {
                    let path = format!("{documents}/{name}");
                    Remains { path, to: None, why, entry: None }
                };
                let Answer::Ended(end) = done(None, vec![documents.clone()]) else {
                    unreachable!()
                };
                let left = vec![
                    left(".keys/work", Why::Denied),
                    left(".keys/other", Why::Denied),
                    left("letters/anna.txt", Why::InUse),
                ];
                vec![Answer::Ended(Box::new(End { left, ..*end }))]
            }
            _ => vec![Answer::Ok],
        });
        let [documents, music] = ["documents", "music"].map(|path| number(&mut app, path));
        let with = json!({ "files": [documents], "folder": music });
        let copied = allow(&mut app, "files.copy", with);
        let left = copied.structured().unwrap()["left"].clone();
        assert_eq!(names(&left), ["documents", "documents"], "{left}");
        for (row, why) in left.as_array().unwrap().iter().zip(["administrator", "using"]) {
            let said = plain(row["why"].as_str().unwrap());
            assert!(said.starts_with("Something in it: ") && said.contains(why), "{said}");
        }
        assert!(!copied.text().contains("keys") && !copied.text().contains("anna"));
    }

    #[test]
    fn files_of_many_folders_are_asked_about_on_one_card() {
        let home = home();
        for number in 0..70 {
            home.write(&format!("music/{number:02}/a.flac"), "");
        }
        let (mut app, _docd) = with_docd(&home, works(&home));
        let documents = number(&mut app, "documents");
        let files: Vec<_> =
            (0..70).map(|folder| number(&mut app, &format!("music/{folder:02}/a.flac"))).collect();
        let call = app.mcp_call("files.move", json!({ "files": files, "folder": documents }));
        let text = plain(&app.card().expect("a card").text);
        assert!(text.contains("From: ~/music/00\n") && text.contains("From: 50 more folders\n"));
        assert!(text.lines().count() < 64, "{text}");
        assert!(text.contains("To: ~/documents"), "{text}");
        app.answer_card(Says::Allow);
        assert!(ends(&mut app, &call).is_ok());
    }

    #[test]
    fn a_folder_that_apps_look_for_is_renamed_after_a_warning() {
        let home = home();
        let (mut app, _docd) = with_docd(&home, works(&home));
        let documents = number(&mut app, "documents");
        let card = "Rename Documents to papers\nFrom: ~\nTo know: Apps that write look for your \
                    documents here, and will not find them under another name";
        let with = json!({ "file": documents, "name": "papers" });
        assert!(allowed(&mut app, "files.rename", with, card).is_ok());
    }

    #[test]
    fn a_folder_that_other_computers_see_is_named_as_that() {
        let home = home();
        home.write(
            ".others/shares.toml",
            &format!("[[share]]\nname = \"music\"\nfolder = \"{}\"\n", home.path("music")),
        );
        home.folder("music/new");
        let (mut app, _docd) = with_docd(&home, works(&home));
        let [plan, new, letters] = ["documents/plan.txt", "music/new", "documents/letters"]
            .map(|path| number(&mut app, path));
        let shared = "\nTo know: Other computers on your network can see what is in ~/music";
        let with = json!({ "files": [plan], "folder": new });
        let card = format!("Copy plan.txt to new\nFrom: ~/documents\nTo: ~/music/new{shared}");
        assert!(allowed(&mut app, "files.copy", with, &card).is_ok());
        let with = json!({ "folder": new, "name": "a" });
        let card = format!("Make the folder a in new\nTo: ~/music/new{shared}");
        assert!(allowed(&mut app, "files.new-folder", with, &card).is_ok());
        let with = json!({ "files": [plan], "folder": letters });
        let card = "Copy plan.txt to letters\nFrom: ~/documents\nTo: ~/documents/letters";
        assert!(allowed(&mut app, "files.copy", with, card).is_ok());
    }

    #[test]
    fn a_client_s_name_has_room_with_docd_whatever_its_letters_are() {
        for name in ["\u{1d504}".repeat(60), "Helper".into(), "a".repeat(300)] {
            let line = super::super::line_of(&name);
            assert!(line.len() <= Client::NAME_MAX && name.starts_with(&line), "{line}");
            assert!(!line.is_empty());
        }
    }
}

mod for_an_app {
    use super::*;

    const AGENT: (&str, &str) = ("org.example.agent", "0a");

    fn agent() -> Option<apps::AppKey> {
        Some(apps::AppKey { id: AGENT.0.into(), key: AGENT.1.into() })
    }

    #[test]
    fn docd_hears_for_which_app_a_client_s_work_is() {
        let home = home();
        let taken = home.path("music/plan.txt");
        let (mut app, docd) = with_docd(&home, move |ask| match ask {
            Ask::Do(_) => vec![Answer::Refused(Refusal::Handed(taken.clone()))],
            _ => vec![Answer::Ok],
        });
        let [plan, music] = ["documents/plan.txt", "music"].map(|path| number(&mut app, path));
        app.client_is_app(Some(AGENT));
        let with = json!({ "files": [plan], "folder": music });
        let refused = allow(&mut app, "files.copy", with);
        assert_eq!(work(&docd).2, Some(Client { name: "Test".into(), app: agent() }));
        let text = plain(refused.text());
        assert!(refused.is_error() && text.contains("The app that asks has files there"), "{text}");
    }

    /// A docd that says that `app` opens each file and then hands it over.
    fn opens_with(home: &Scratch, app: &'static str) -> (TestApp, Played) {
        let docd = Played::new(home, move |ask| match ask {
            Ask::Manage(apps::Manage::Openers { .. }) => {
                let opener = apps::Opener {
                    with: apps::With { app: app.into(), launcher: Some("main".into()), way: None },
                    name: "It".into(),
                    change: true,
                    terminal: false,
                    first: true,
                    confined: true,
                };
                let openers = apps::Openers { apps: vec![opener], ..<_>::default() };
                vec![Answer::App(apps::Answer::Openers(openers))]
            }
            Ask::Manage(apps::Manage::Open(open)) => {
                let left =
                    apps::NotOpened { file: open.files[0].clone(), why: apps::NotOpenedWhy::Asks };
                let opens = apps::Opens { starts: Vec::new(), left: vec![left] };
                vec![Answer::App(apps::Answer::Opens(opens))]
            }
            _ => vec![Answer::Ok],
        });
        let pages = Opener {
            launcher: "org.example.pages/main".into(),
            key: Some("0a".into()),
            name: "Pages".into(),
            change: true,
            terminal: false,
            step: Some(Step::First),
            related: Vec::new(),
        };
        let texts =
            Openers { kind: "text/plain".into(), words: String::new(), apps: vec![pages].into() };
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        (atlas(common.with_openers(Table::of(vec![texts], []))), docd)
    }

    fn opened(docd: &Played) -> Vec<apps::Open> {
        let asked = std::iter::from_fn(|| docd.asked_yet());
        let open = |ask| match ask {
            Ask::Manage(apps::Manage::Open(open)) => Some(open),
            _ => None,
        };
        asked.filter_map(open).collect()
    }

    #[test]
    fn a_card_says_which_app_a_file_opens_with() {
        let home = home();
        let (mut app, docd) = opens_with(&home, "org.example.pages");
        let plan = number(&mut app, "documents/plan.txt");
        app.client_is_app(Some(AGENT));
        let card = "Open plan.txt\nFrom: ~/documents\nOpens with: Pages";
        let refused = allowed(&mut app, "files.open", json!({ "file": plan }), card);
        let opened = opened(&docd);
        assert_eq!(opened.len(), 1);
        assert_eq!((opened[0].by.clone(), &opened[0].with), (agent(), &None));
        let text = refused.text();
        assert!(text.contains("the app that asks would get this file"), "{text}");
    }

    #[test]
    fn a_file_opens_with_no_other_app_than_the_card_said() {
        let home = home();
        let (mut app, docd) = opens_with(&home, "org.example.paint");
        let plan = number(&mut app, "documents/plan.txt");
        let card = "Open plan.txt\nFrom: ~/documents\nOpens with: Pages";
        let refused = allowed(&mut app, "files.open", json!({ "file": plan }), card);
        assert!(refused.text().contains("Ask again"), "{}", refused.text());
        assert!(opened(&docd).is_empty());
        // What is in it says that it is something else than its name does.
        let card = "Open plan.txt\nFrom: ~/documents\nOpens with: It";
        allowed(&mut app, "files.open", json!({ "file": plan }), card);
        assert_eq!(opened(&docd).len(), 1);
    }
}

mod long_work {
    use super::*;

    /// A docd whose job is at the third of four files until it is told to
    /// stop, which `stopped` counts.
    fn never_done(stopped: &Arc<AtomicU64>) -> impl FnMut(&Ask) -> Vec<Answer> + Send + 'static {
        until_told(Saying::Stop, stopped)
    }

    /// The same until it is told `what`, which `told` counts.
    fn until_told(
        what: Saying,
        told: &Arc<AtomicU64>,
    ) -> impl FnMut(&Ask) -> Vec<Answer> + Send + 'static {
        let told = Arc::clone(told);
        move |ask| match ask {
            Ask::Do(_) => vec![Answer::Job(1)],
            Ask::Jobs => {
                let row = Row {
                    doing: Doing {
                        id: 1,
                        act: Act::Copy,
                        count: 4,
                        first: "/a/secret name".into(),
                        from: None,
                        to: Some("/b".into()),
                        client: Some("Test".into()),
                    },
                    back: false,
                    administrator: false,
                    check: false,
                    began: Moment::default(),
                    state: State::Running,
                    progress: Some(Progress {
                        done: 2,
                        of: 4,
                        bytes: 50,
                        bytes_of: 100,
                        now: Some("/a/secret name".into()),
                        left_s: None,
                    }),
                    left: 0,
                };
                vec![Answer::Jobs(Group { rows: vec![row], more: false })]
            }
            Ask::Say(Say { say, .. }) if *say == what => {
                told.fetch_add(1, Ordering::Relaxed);
                vec![Answer::Ok]
            }
            _ => vec![Answer::Ok],
        }
    }

    /// Runs `app` until `is_there`. An app does not settle while a call of
    /// it goes on.
    fn until(app: &mut TestApp, what: &str, is_there: impl Fn(&mut TestApp) -> bool) {
        let begun = Instant::now();
        while !is_there(app) {
            assert!(begun.elapsed() < PATIENCE, "{what}");
            std::thread::sleep(Duration::from_millis(5));
            // Asked for its windows, it takes what has come.
            let _ = app.windows();
        }
    }

    #[test]
    fn it_shows_to_the_person_and_stops_with_the_call() {
        let home = home();
        let stopped = Arc::default();
        let (mut app, _docd) = with_docd(&home, never_done(&stopped));
        let [plan, music] = ["documents/plan.txt", "music"].map(|path| number(&mut app, path));
        let call = app.mcp_call("files.copy", json!({ "files": [plan], "folder": music }));
        app.answer_card(Says::Allow);
        until(&mut app, "the window with the work", |app| app.windows() == 2);
        until(&mut app, "how far it is", |_| {
            call.progress().iter().any(|report| report.fraction() == Some(0.5))
        });
        let told: Vec<String> =
            call.progress().iter().filter_map(|report| Some(report.text()?.in_english())).collect();
        assert!(told.iter().any(|text| plain(text) == "2 of 4 done"), "{told:?}");
        assert!(told.iter().all(|text| !text.contains("secret")), "{told:?}");
        call.cancel();
        until(&mut app, "docd to hear of it", |_| stopped.load(Ordering::Relaxed) == 1);
    }

    #[test]
    fn it_is_paused_and_not_ended_when_the_person_stops_every_client() {
        let home = home();
        let (paused, ended) = (Arc::<AtomicU64>::default(), Arc::<AtomicU64>::default());
        let mut docd = until_told(Saying::Pause, &paused);
        let count = Arc::clone(&ended);
        let (mut app, _docd) = with_docd(&home, move |ask: &Ask| {
            if matches!(ask, Ask::Say(Say { say: Saying::Stop, .. })) {
                count.fetch_add(1, Ordering::Relaxed);
            }
            docd(ask)
        });
        let [plan, music] = ["documents/plan.txt", "music"].map(|path| number(&mut app, path));
        let call = app.mcp_call("files.copy", json!({ "files": [plan], "folder": music }));
        app.answer_card(Says::Allow);
        until(&mut app, "how far it is", |_| !call.progress().is_empty());
        call.stop_client();
        until(&mut app, "docd to hear of it", |_| paused.load(Ordering::Relaxed) == 1);
        assert_eq!(ended.load(Ordering::Relaxed), 0);
        assert!(app.windows() == 2, "its row is there for the person to say what becomes of it");
    }

    #[test]
    fn only_so_many_calls_change_something_at_once() {
        let home = home();
        let stopped = Arc::default();
        let (mut app, _docd) = with_docd(&home, never_done(&stopped));
        let [plan, music] = ["documents/plan.txt", "music"].map(|path| number(&mut app, path));
        app.relax_for_client("Test", "files.copy");
        let with = json!({ "files": [plan], "folder": music });
        let calls: Vec<_> = (0..11).map(|_| app.mcp_call("files.copy", with.clone())).collect();
        until(&mut app, "the last to be refused", |_| calls[10].is_done());
        let last = calls[10].result();
        assert!(last.text().contains("as much work for AI clients"), "{}", last.text());
        assert!(calls[..10].iter().all(|call| !call.is_done()));
        calls.iter().for_each(TestCall::cancel);
        until(&mut app, "docd to hear of each", |_| stopped.load(Ordering::Relaxed) == 10);
    }

    #[test]
    fn the_person_can_stop_it_and_the_file_is_not_taken_for_an_older_one() {
        let home = home();
        home.write(".trash/1", "Older");
        let older = Trashed {
            at: home.path(".trash/1"),
            from: Some(home.path("documents/plan.txt")),
            when: Some("2026-12-23T17:04:09".into()),
            until: None,
            folder: false,
            size: 5,
            drive: "/".into(),
        };
        let (mut app, _docd) = with_docd(&home, move |ask| match ask {
            Ask::Trash => {
                vec![Answer::Trashed(Group { rows: vec![older.clone()], more: false })]
            }
            Ask::Do(_) => {
                let Answer::Ended(end) = done(None, Vec::new()) else { unreachable!() };
                let ended = Ended { how: How::Stopped, done: 0, ..end.ended.clone() };
                vec![Answer::Job(1), Answer::Ended(Box::new(End { ended, ..*end }))]
            }
            _ => vec![Answer::Ok],
        });
        let plan = number(&mut app, "documents/plan.txt");
        let result = allow(&mut app, "files.trash", json!({ "files": [plan] }));
        assert_eq!(result.text(), "The person stopped it.");
        assert_eq!(number(&mut app, "documents/plan.txt"), plan);
    }
}

mod shown {
    use super::*;

    #[test]
    fn a_file_shows_in_its_folder_and_a_folder_opens() {
        let home = home();
        let mut app = atlas(home.common());
        let [plan, letters] =
            ["documents/plan.txt", "documents/letters"].map(|path| number(&mut app, path));
        let call = app.mcp_call("files.show", json!({ "file": plan }));
        assert!(app.card().is_none(), "it only shows the person something");
        assert!(ends(&mut app, &call).is_ok());
        app.settle();
        assert_eq!(app.windows(), 2);
        assert_eq!(plain(&app.window(1).title()), "Documents");
        assert!(app.find(Role::Row, "plan.txt").is_selected());
        assert!(allow(&mut app, "files.show", json!({ "file": letters })).is_ok());
        app.settle();
        assert_eq!(plain(&app.window(2).title()), "letters");
        // A client in a loop does not fill the screen.
        let mut shown = 2;
        let refused = loop {
            let call = allow(&mut app, "files.show", json!({ "file": letters }));
            app.settle();
            if call.is_error() {
                break call;
            }
            shown += 1;
            assert_eq!(app.windows(), shown + 1);
        };
        assert_eq!(shown, 10, "{}", refused.text());
        assert!(refused.text().contains("windows of Atlas"), "{}", refused.text());
    }

    #[test]
    fn docd_says_what_opens_a_file_and_nothing_starts_that_acts() {
        let home = home();
        home.write("documents/run.sh", "#!/bin/sh\n");
        let runs = fs::Permissions::from_mode(0o755);
        fs::set_permissions(home.path("documents/run.sh"), runs).unwrap();
        home.write("documents/odd.zzz", "");
        let (mut app, docd) = with_docd(&home, |ask| {
            let open = match ask {
                Ask::Manage(apps::Manage::Open(open)) => open,
                Ask::Manage(apps::Manage::Openers { .. }) => {
                    return vec![Answer::App(apps::Answer::Openers(<_>::default()))];
                }
                _ => return vec![Answer::Ok],
            };
            let file = open.files[0].clone();
            let why = apps::NotOpenedWhy::NoApp("application/x-odd".into());
            let left = vec![apps::NotOpened { file, why }];
            vec![Answer::App(apps::Answer::Opens(apps::Opens { starts: Vec::new(), left }))]
        });
        let [script, letters, odd] = ["run.sh", "letters", "odd.zzz"]
            .map(|name| number(&mut app, &format!("documents/{name}")));
        let card = "Open run.sh\nFrom: ~/documents";
        let refused = allowed(&mut app, "files.open", json!({ "file": script }), card);
        assert!(refused.text().contains("starts for the person alone"), "{}", refused.text());
        let refused = allow(&mut app, "files.open", json!({ "file": letters }));
        assert!(refused.text().starts_with("This is a folder."), "{}", refused.text());
        let refused = allow(&mut app, "files.open", json!({ "file": odd }));
        assert_eq!(refused.text(), "No app opens files of this kind.");
        let opens = std::iter::from_fn(|| docd.asked_yet());
        let opens: Vec<Ask> =
            opens.filter(|ask| matches!(ask, Ask::Manage(apps::Manage::Open(_)))).collect();
        assert_eq!(opens.len(), 1, "of the other two docd hears nothing: {opens:?}");
    }
}
