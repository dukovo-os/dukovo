// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pack of the repository's own handbook, man pages and answers.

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
    ("unistall a program", "remove-an-app"),
    ("disk is full", "free-room-on-a-disk"),
    ("why is my computer so slow", "find-out-why-the-computer-is-slow"),
    ("text is too small", "make-text-larger"),
    ("eject usb stick", "take-a-drive-out"),
    ("why does this app open when I sign in", "stop-an-app-starting-by-itself"),
    ("which app opens a pdf", "choose-what-opens-a-file"),
    ("share a folder with windows", "share-a-folder"),
    ("turn off notifications", "quiet-an-app"),
    ("keybord layout", "add-a-keyboard-layout"),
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
