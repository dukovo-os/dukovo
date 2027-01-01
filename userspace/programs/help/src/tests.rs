// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use dukui::access::Role;
use dukui::testing::{TestApp, Variants};
use help_pack::Pack;
use help_pack::make::{Sources, pack};
use serde_json::json;

use super::app;
use super::reader::{HelpCommand, Section};

fn packed() -> Vec<u8> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    let from = Sources {
        handbook: &docs.join("handbook/src"),
        man: &docs.join("man"),
        answers: &docs.join("help/answers"),
        programs: None,
    };
    pack(&from).expect("a pack")
}

fn pages() -> Rc<Pack> {
    Rc::new(Pack::read(packed()).expect("a pack that reads"))
}

/// The pages of the pictures: these and no others, so that no picture changes
/// for a page that is written later.
const ANSWERS: [&str; 6] = [
    "change-the-wallpaper",
    "find-out-why-the-computer-is-slow",
    "free-room-on-a-disk",
    "get-a-deleted-file-back",
    "remove-an-app",
    "share-a-folder",
];
const CHAPTERS: [&str; 4] = ["desktop", "files", "networking", "updates"];
const MANUALS: [&str; 12] = [
    "admin.8",
    "alerts.8",
    "at.1",
    "atlas.1",
    "audio.1",
    "backup.8",
    "firewall.8",
    "help.1",
    "monitor.1",
    "nukesh.1",
    "log.1",
    "logger.1",
];

/// Those pages, each as the system has it.
fn pictured() -> Rc<Pack> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    let name = format!("help-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let own = std::env::temp_dir().join(name);
    let copy = |from: &str, to: &str, names: &[&str], ending: &str| {
        std::fs::create_dir_all(own.join(to)).expect("a folder");
        for name in names.iter().map(|name| format!("{name}.{ending}")) {
            std::fs::copy(docs.join(from).join(&name), own.join(to).join(&name)).expect(&name);
        }
    };
    copy("help/answers", "answers", &ANSWERS, "md");
    copy("handbook/src", "chapters", &CHAPTERS, "md");
    copy("man", "man", &MANUALS, "scd");
    let summary: Vec<String> =
        CHAPTERS.iter().map(|name| format!("- [{name}]({name}.md)\n")).collect();
    let summary = summary.concat();
    std::fs::write(own.join("chapters/SUMMARY.md"), summary).expect("the list");
    let from = Sources {
        handbook: &own.join("chapters"),
        man: &own.join("man"),
        answers: &own.join("answers"),
        programs: None,
    };
    let pack = Pack::read(pack(&from).expect("a pack")).expect("a pack that reads");
    let _ = std::fs::remove_dir_all(&own);
    Rc::new(pack)
}

fn at(page: Option<&str>) -> TestApp {
    TestApp::new(app(Ok(pages()), page.map(str::to_owned)))
}

/// The window as the drawing has it, at `page`.
fn drawn(page: Option<&str>) -> TestApp {
    let mut app = at(page);
    app.resize(1078, 680);
    app
}

/// The same over the pages of the pictures.
fn pictured_at(page: Option<&str>) -> TestApp {
    let mut app = TestApp::new(app(Ok(pictured()), page.map(str::to_owned)));
    app.resize(1078, 680);
    app
}

#[test]
fn an_answer_shows_its_button_which_opens_its_page_of_settings() {
    let mut app = at(Some("free-room-on-a-disk"));
    app.expect(Role::Heading, "Free room on a drive");
    app.click(Role::Button, "Do it");
    assert_eq!(app.opened_settings(), ["storage".into()]);
}

#[test]
fn the_button_of_an_answer_opens_a_tool_of_the_system_too() {
    let mut app = at(Some("find-out-why-the-computer-is-slow"));
    app.click(Role::Button, "Do it");
    let opened = app.opened_links();
    assert_eq!(
        opened.iter().map(|link| link.url().as_str()).collect::<Vec<_>>(),
        ["tool://monitor"]
    );
}

#[test]
fn a_search_finds_a_page_that_opens_and_back_returns() {
    let mut app = at(None);
    assert!(!app.find(Role::Button, "Back").is_enabled());
    app.click(Role::SearchField, "Ask in your own words");
    app.type_text("deleted file back");
    app.expect(Role::Heading, "Results for “deleted file back”");
    app.click(Role::Link, "Get a deleted file back");
    app.expect(Role::Heading, "Get a deleted file back");
    app.press("Alt+Left");
    app.expect(Role::Heading, "Results for “deleted file back”");
    app.press("Alt+Right");
    app.expect(Role::Heading, "Get a deleted file back");
}

#[test]
fn a_search_that_the_window_opened_with_can_be_cleared() {
    let mut app = at(Some("nosuchpage"));
    app.expect(Role::Heading, "Results for “nosuchpage”");
    app.click(Role::SearchField, "Ask in your own words");
    app.press("Ctrl+A");
    app.press("Delete");
    app.expect(Role::Heading, "Things you may want to do");
    app.expect_none(Role::Heading, "Results for “nosuchpage”");
}

#[test]
fn a_topic_lists_its_pages_and_a_page_links_to_another() {
    let mut app = at(None);
    app.click(Role::ListItem, "Backups");
    app.click(Role::Link, "Updates, snapshots, backups and recovery");
    app.expect(Role::Heading, "Updates, snapshots, backups and recovery");
}

#[test]
fn a_man_page_opens_by_its_name() {
    let mut app = at(Some("backup(8)"));
    app.expect(Role::Heading, "backup(8)");
}

#[test]
fn the_window_as_drawn() {
    for (name, page) in [
        ("start", None),
        ("answer", Some("get-a-deleted-file-back")),
        ("manual", Some("backup(8)")),
    ] {
        pictured_at(page).snapshot(name);
    }
    let mut app = pictured_at(None);
    app.run(HelpCommand::Show(Section::Commands));
    app.snapshot("commands");
}

/// In the light scheme, in high contrast, from right to left and with text
/// twice as large, wide and as small as the window gets.
#[test]
fn the_window_in_every_look() {
    pictured_at(Some("get-a-deleted-file-back"))
        .snapshot_in("answer-looks", Variants::ALL.as_checksums());
    pictured_at(None).snapshot_in("start-looks", Variants::ALL.as_checksums());
    let mut app = pictured_at(Some("free-room-on-a-disk"));
    app.resize(480, 360);
    app.snapshot_in("narrow-looks", Variants::ALL.as_checksums());
}

#[test]
fn a_narrow_window_has_the_topics_above_the_page() {
    let mut app = at(Some("free-room-on-a-disk"));
    app.resize(480, 360);
    app.expect(Role::ComboBox, "Show a topic");
    app.expect(Role::Heading, "Free room on a drive");
    app.expect_none(Role::Heading, "On this page");
    drop(app);
    let mut app = pictured_at(Some("free-room-on-a-disk"));
    app.resize(480, 360);
    app.snapshot("narrow");
}

#[test]
fn the_first_page_has_every_answer_and_each_shows_its_icon() {
    let pack = pages();
    let answers: Vec<_> =
        pack.pages().iter().filter(|page| page.kind == help_pack::Kind::Answer).collect();
    assert!(answers.len() >= 12);
    let mut app = drawn(None);
    for answer in &answers {
        app.click(Role::Link, &answer.title);
        app.expect(Role::Heading, &answer.title);
        app.expect(Role::Button, "Do it");
        app.press("Alt+Left");
    }
    app.expect_none(Role::Link, "Introduction");
}

#[test]
fn a_page_opens_again_where_the_person_left_it() {
    let mut app = drawn(Some("backup(8)"));
    app.click(Role::Link, "KEYS");
    app.expect(Role::Heading, "KEYS");
    app.expect_none(Role::Heading, "backup(8)");
    app.click(Role::ListItem, "Network");
    app.press("Alt+Left");
    app.expect(Role::Heading, "KEYS");
    app.expect_none(Role::Heading, "backup(8)");
    // An answer begins at its top.
    app.run(HelpCommand::OpenPage("get-a-deleted-file-back".into()));
    app.click(Role::ListItem, "Network");
    app.press("Alt+Left");
    app.expect(Role::Heading, "Get a deleted file back");
}

#[test]
fn a_file_of_pages_that_is_cut_short_or_missing_is_said_in_the_window() {
    let folder = std::env::temp_dir().join(format!("help-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let cut = folder.join("cut.help");
    std::fs::write(&cut, b"DKHELP2\n\xff\xff\0\0{").unwrap();
    for (path, why) in [(cut, "wrong size"), (folder.join("none"), "No such file")] {
        let read = super::pages(&path);
        assert!(read.as_ref().is_err_and(|told| told.contains(why)));
        let mut app = TestApp::new(app(read, None));
        app.expect(Role::Heading, "Help's pages cannot be read");
        app.snapshot_in(
            &format!("unreadable-{}", why[..2].to_lowercase()),
            Variants::SCHEMES.as_checksums(),
        );
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn every_part_is_used_with_the_keyboard_alone() {
    let mut app = at(None);
    app.press("Ctrl+F");
    app.type_text("wallpaper");
    app.expect(Role::Link, "Change the wallpaper");
    for _ in 0..3 {
        app.press("Tab");
    }
    app.press("Enter");
    app.expect(Role::Heading, "Change the wallpaper");
}

#[test]
fn a_client_runs_each_command_by_its_name_and_opens_no_page_of_settings() {
    let mut app = at(None);
    app.mcp_call("help.search", json!({ "value": "wallpaper" }));
    app.expect(Role::Heading, "Results for “wallpaper”");
    app.mcp_call("help.show", json!({ "value": "backups" }));
    app.expect(Role::Heading, "Backups");
    app.mcp_call("help.open-page", json!({ "value": "change-the-wallpaper" }));
    app.expect(Role::Heading, "Change the wallpaper");
    app.mcp_call("help.back", json!({}));
    app.expect(Role::Heading, "Backups");
    app.mcp_call("help.forward", json!({}));
    app.expect(Role::Heading, "Change the wallpaper");
    app.mcp_call("help.do-it", json!({}));
    assert!(app.opened_settings().is_empty());
}

#[test]
fn a_client_asks_for_pages_and_reads_one_and_nothing_moves_in_the_window() {
    let mut app = at(None);
    let words = json!({ "words": "how do I get a file back" });
    let found = app.mcp_call("help.find-pages", words).result();
    let found = found.structured().expect("pages").clone();
    assert_eq!(found[0]["page"], json!("get-a-deleted-file-back"), "{found}");
    assert_eq!(found[0]["title"], json!("Get a deleted file back"));

    let read = |app: &mut TestApp, page: &str, from: Option<u32>| {
        let asked = json!({ "page": page, "from": from });
        app.mcp_call("help.page-text", asked).result()
    };
    let text = read(&mut app, "get-a-deleted-file-back", None);
    let text = text.structured().expect("a page");
    assert!(text["text"].as_str().unwrap().starts_with("# Get a deleted file back\n"));
    assert_eq!(text["next"], json!(null));
    let pack = pages();
    let long = pack.pages().iter().max_by_key(|page| pack.markdown(page).unwrap().lines().count());
    let long = &long.expect("a page").id;
    let first = read(&mut app, long, None);
    assert_eq!(first.structured().expect("a page")["next"], json!(401));
    let last = read(&mut app, long, Some(1_000_000));
    assert_eq!(last.structured().expect("a page")["text"], json!(""));
    let none = read(&mut app, "no-such-page", None);
    assert!(none.is_error());
    assert_eq!(none.text(), "There is no page called no-such-page.");
    app.expect(Role::Heading, "Things you may want to do");
}

/// `cargo test --release -p help -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_first_picture_and_what_the_window_takes_of_the_memory() {
    let kib = |key: &str| {
        let all = std::fs::read_to_string("/proc/self/status").expect("what the process takes");
        let line = all.lines().find_map(|line| line.strip_prefix(key)).expect("the line");
        line.trim_end_matches("kB").trim().parse::<u32>().expect("a number")
    };
    // The kit's own fonts and icons are there before either count.
    let mut other = TestApp::new(app(super::pages(Path::new("/none")), None));
    other.snapshot_in("unreadable-no", Variants::DEFAULT.as_checksums());
    drop(other);
    let file = std::env::temp_dir().join(format!("pages-{}.help", std::process::id()));
    std::fs::write(&file, packed()).expect("the pages");
    let before = kib("VmRSS:");

    let begun = std::time::Instant::now();
    let pack = super::pages(&file);
    let read = begun.elapsed();
    let mut app = TestApp::new(app(pack, None));
    app.resize(1078, 680);
    let _ = app.frame_times(|app| app.advance(std::time::Duration::from_millis(1)));
    let first = begun.elapsed();
    println!("read in {read:?}, first picture in {first:?}, {} KiB more", kib("VmRSS:") - before);
    for page in ["nukesh(1)", "files", "get-a-deleted-file-back"] {
        let times = app.frame_times(|app| app.run(HelpCommand::OpenPage(page.into())));
        println!("{page} in {:?}", times.build_p99());
    }
    std::fs::remove_file(&file).expect("the file goes");
    assert!(first.as_millis() < 500, "{first:?}");
}
