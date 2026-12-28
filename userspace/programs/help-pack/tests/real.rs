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
    };
    pack(&from).expect("a pack")
}

#[test]
fn the_repository_s_pages_pack_and_are_found() {
    let bytes = real();
    let size = bytes.len();
    let begun = Instant::now();
    let pack = Pack::read(bytes).expect("a pack that reads");
    let read = begun.elapsed();
    let begun = Instant::now();
    let found = pack.search("how do I get a deleted file back", 10);
    let search = begun.elapsed();
    println!("{} pages, {size} bytes, read {read:?}, search {search:?}", pack.pages().len());
    assert_eq!(found[0].id, "get-a-deleted-file-back");
    assert_eq!(pack.search("backup(8)", 3)[0].id, "backup(8)");
    assert!(pack.search("qzxv", 3).is_empty());
    assert!(pack.pages().len() > 400);
    assert!(size < 9 << 20, "{size}");

    for page in pack.pages() {
        let text = pack.markdown(page);
        assert!(!text.contains("<!--") || text.contains('`'), "{}", page.id);
        assert!(text.starts_with("# "), "{}: {:?}", page.id, &text[..40.min(text.len())]);
    }
}

#[test]
fn every_link_to_a_page_and_every_button_leads_somewhere() {
    let pack = Pack::read(real()).expect("a pack");
    let mut lost = Vec::new();
    for page in pack.pages().iter().filter(|page| page.kind == Kind::Answer) {
        for link in pack.markdown(page).split("](<page:").skip(1) {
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
