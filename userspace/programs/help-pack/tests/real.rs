// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pack of the repository's own handbook, man pages and answers.

#![forbid(unsafe_code)]

use std::path::Path;
use std::time::Instant;

use help_pack::make::{Sources, pack};
use help_pack::{Kind, Pack};

fn real() -> Vec<u8> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    let from = Sources {
        handbook: &docs.join("handbook/src"),
        man: &docs.join("man"),
        answers: &docs.join("help/answers"),
        programs: Some(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pages")),
    };
    pack(&from).expect("a pack")
}

#[test]
fn the_repository_s_pages_pack_and_read() {
    let bytes = real();
    let size = bytes.len();
    let begun = Instant::now();
    let pack = Pack::read(bytes).expect("a pack that reads");
    println!("{} pages, {size} bytes, read in {:?}", pack.pages().len(), begun.elapsed());
    assert!(pack.pages().len() > 400);
    assert!(size < 4 << 20, "{size}");
    for page in pack.pages() {
        let text = pack.markdown(page).expect("a page that reads");
        assert!(!text.contains("<!--") || text.contains('`'), "{}", page.id);
        assert!(text.starts_with("# "), "{}: {:?}", page.id, text.get(..40));
    }
    // A program's page, which mandoc wrote as HTML, is a page like the others.
    let page = pack.page("fetch(1)").expect("a program's page");
    assert_eq!(page.summary, "get a file by its address");
    assert_eq!(pack.page("lessecho(1)").expect("one more").summary, "expand metacharacters");
}

/// What people ask, and the page that answers it.
const ASKED: &[(&str, &str)] = &[
    ("how do I get a deleted file back", "get-a-deleted-file-back"),
    ("how do I get a file back", "get-a-deleted-file-back"),
    ("I deleted a photo by accident", "get-a-deleted-file-back"),
    ("undelete", "get-a-deleted-file-back"),
    ("restore files", "get-a-deleted-file-back"),
    ("change wallpaper", "change-the-wallpaper"),
    ("how can I change the walpaper", "change-the-wallpaper"),
    ("desktop background", "change-the-wallpaper"),
    ("the clock is wrong", "set-the-time"),
    ("uninstall an app", "remove-an-app"),
    ("install an app", "install-an-app"),
    ("how do I install a program", "install-an-app"),
    ("connect to wifi", "connect-to-the-internet"),
    ("unistall a program", "remove-an-app"),
    ("disk is full", "free-room-on-a-disk"),
    ("why is my computer so slow", "find-out-why-the-computer-is-slow"),
    ("text is too small", "make-text-larger"),
    ("eject usb stick", "take-a-drive-out"),
    ("why does this app open when I sign in", "stop-an-app-starting-by-itself"),
    ("which app opens a pdf", "choose-what-opens-a-file"),
    ("share a folder with windows", "share-a-folder"),
    ("take a screenshot", "take-a-picture-of-the-screen"),
    ("how do I take a picture of the screen", "take-a-picture-of-the-screen"),
    ("print screen", "take-a-picture-of-the-screen"),
    ("turn off notifications", "quiet-an-app"),
    ("take back a permission", "change-what-an-app-may-do"),
    ("is my computer safe", "check-how-safe-this-computer-is"),
    ("security check", "check-how-safe-this-computer-is"),
    ("keybord layout", "add-a-keyboard-layout"),
    ("connect an ai assistant", "connect-an-ai-assistant"),
    ("how do i set up an mcp server", "connect-an-ai-assistant"),
    ("keep an ai agent out of my files", "run-an-ai-assistant-in-a-box"),
    ("backup(8)", "backup(8)"),
    ("screen reader", "screen-reader"),
];

#[test]
fn a_question_has_its_answer_first() {
    let pack = Pack::read(real()).expect("a pack");
    let mut wrong = Vec::new();
    for (asked, answer) in ASKED {
        let found: Vec<&str> = pack.search(asked, 5).iter().map(|page| page.id.as_str()).collect();
        if found.first() != Some(answer) {
            wrong.push(format!("{asked}: {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    for nothing in ["", " ?! ", "qzxvqzxv"] {
        assert!(pack.search(nothing, 3).is_empty(), "{nothing:?}");
    }
}

#[test]
fn the_manual_of_another_program_comes_after_the_system_s_pages_unless_it_is_named() {
    let pack = Pack::read(real()).expect("a pack");
    let place = |asked: &str, id: &str| {
        let found = pack.search(asked, 50);
        found.iter().position(|page| page.id == id).unwrap_or(usize::MAX)
    };
    const FILTER: &str = "git-filter-branch(1)";
    let asked = "how do i get a deleted file back";
    assert_eq!(place(asked, "get-a-deleted-file-back"), 0);
    for own in ["backup(8)", "updates", "files"] {
        assert!(place(asked, own) < place(asked, FILTER), "{own}");
    }
    assert_eq!(place("git-filter-branch", FILTER), 0);
    assert!(place("git", FILTER) < 2, "it counts in full by its first word");
}

/// `cargo test --release -p help-pack -- --ignored --nocapture`
#[test]
#[ignore = "it measures times, which a release build alone has"]
fn a_search_takes_less_than_five_milliseconds() {
    let pack = Pack::read(real()).expect("a pack");
    let long = "zqwertyu zasdfghj zyxcvbnm zpoiuztr how do I get the files of my old computer back";
    let mut most = std::time::Duration::ZERO;
    for asked in ASKED.iter().map(|(asked, _)| *asked).chain(["a", "s", long]) {
        let begun = Instant::now();
        let found = pack.search(asked, 50).len();
        let took = begun.elapsed();
        println!("{took:?} {asked}: {found}");
        most = most.max(took);
    }
    assert!(most.as_millis() < 5, "{most:?}");
}

#[test]
fn every_link_to_a_page_and_every_button_leads_somewhere() {
    let pack = Pack::read(real()).expect("a pack");
    let mut lost = Vec::new();
    for page in pack.pages().iter().filter(|page| page.kind == Kind::Answer) {
        for link in pack.markdown(page).expect("a page that reads").split("](<page:").skip(1) {
            let id = link.split(">)").next().unwrap_or_default();
            if pack.page(id).is_none() {
                lost.push(format!("{}: {id}", page.id));
            }
        }
        if let Some(id) = page.do_it.as_ref().and_then(|d| d.link.strip_prefix("page:"))
            && pack.page(id).is_none()
        {
            lost.push(format!("{}: {id}", page.id));
        }
    }
    assert!(lost.is_empty(), "{lost:?}");
}
