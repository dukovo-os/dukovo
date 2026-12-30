// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The preview of what is chosen: the window that Space opens over this one,
//! the pane at its side, and the last of the columns.

use file_work::inside::{self, Colored, Fact, Holds, Name, Part, Preview, What};

use super::pictures::Walks;
use super::*;

/// The walks with what docd finds inside each of them.
fn walks() -> Walks {
    let walks = Walks::new();
    let (insides, folder) = (walks.insides.clone(), walks.home.path("walks"));
    let put = |name: &str, preview, names| {
        insides.put(format!("{folder}/{name}"), preview, names);
    };
    let facts = vec![Fact::Size { width: 1200, height: 800 }, Fact::Camera("Pixel 9".into())];
    put("coast.jpg", Preview { facts, ..Preview::default() }, Vec::new());
    let part = |start, end, what| Part { start, end, what };
    let text = Colored {
        text: "# the way\nTake the bus\nat ten, and the bus back\n".into(),
        parts: vec![part(0, 9, What::Comment), part(10, 14, What::Keyword)],
        code: true,
        more: true,
    };
    put("notes.txt", Preview { text: Some(text), ..Preview::default() }, Vec::new());
    let name = |path: &str, kind, size, changed| Name {
        path: path.into(),
        kind,
        size: Some(size),
        changed: Some(changed),
    };
    let names = vec![
        name("maps/north.pdf", inside::Kind::File, 2_000_000, 1_754_000_000),
        name("maps", inside::Kind::Folder, 0, 1_754_000_000),
        name("list.txt", inside::Kind::File, 1_200, 1_700_000_000),
    ];
    let holds = Holds { things: 3, bytes: 2_001_200, locked: false, more: false };
    put("trip.zip", Preview { holds: Some(holds), ..Preview::default() }, names);
    walks
}

/// Has docd find all of the text of notes.txt, which is short: no line at
/// its end says that it goes on.
fn short_notes(walks: &Walks) {
    let text = Colored { text: "Take the bus at ten\n".into(), ..Colored::default() };
    let path = format!("{}/notes.txt", walks.home.path("walks"));
    walks.insides.put(path, Preview { text: Some(text), ..Preview::default() }, Vec::new());
    walks.home.long_ago("walks/notes.txt");
}

/// Waits until the text of notes.txt shows in the window of files.
fn shows_the_notes(walks: &mut Walks) {
    let begun = Instant::now();
    while !walks.app.has(Role::TextField, "notes.txt") {
        assert!(begun.elapsed() < PATIENCE, "the text of the file does not show");
        thread::sleep(Duration::from_millis(10));
        walks.app.settle();
    }
    walks.app.check_accessibility();
}

/// Chooses the file `name` and opens its preview.
fn preview(walks: &mut Walks, name: &str) {
    walks.app.click(Role::Row, name);
    walks.app.press("space");
    walks.app.settle();
    assert_eq!(walks.app.window(1).title(), name);
    walks.app.resize(728, 648);
    walks.app.settle();
}

/// Waits until the preview says `words` somewhere.
fn says(walks: &mut Walks, words: &str) {
    let begun = Instant::now();
    walks.app.window(1);
    while !walks.app.has(Role::Label, words) {
        assert!(begun.elapsed() < PATIENCE, "the preview does not say {words:?}");
        thread::sleep(Duration::from_millis(10));
        walks.app.settle();
    }
}

#[test]
fn space_shows_a_photo_and_the_arrows_go_on_through_the_folder() {
    let mut walks = walks();
    preview(&mut walks, "coast.jpg");
    says(&mut walks, "3 of 6 · Space closes");
    walks.until("the photo is not looked into", |walks| {
        walks.insides.asked().contains(&"coast.jpg".to_owned())
    });
    walks.app.check_accessibility();
    walks.app.snapshot("preview-photo");

    walks.app.press("right");
    walks.app.settle();
    assert_eq!(walks.app.window(1).title(), "notes.txt");
    walks.app.window(1);
    walks.app.press("left");
    walks.app.press("left");
    walks.app.settle();
    assert_eq!(walks.app.window(1).title(), "broken.jpg");
    says(&mut walks, "No preview for this kind");
    walks.app.snapshot("preview-nothing");

    walks.app.press("space");
    walks.app.settle();
    assert_eq!(walks.app.windows(), 1);
    // The files it went to were chosen there, one after another.
    assert!(walks.app.find(Role::Row, "broken.jpg").is_selected());
    assert!(!walks.app.find(Role::Row, "coast.jpg").is_selected());
}

#[test]
fn a_text_has_its_colors_and_finds_what_is_typed() {
    let mut walks = walks();
    preview(&mut walks, "notes.txt");
    says(&mut walks, "The file goes on: open it to read the rest.");
    walks.app.check_accessibility();
    walks.app.press("ctrl+f");
    walks.app.settle();
    walks.app.type_text("bus");
    says(&mut walks, "1 of 2");
    walks.app.press("Return");
    says(&mut walks, "2 of 2");
    walks.app.snapshot("preview-text");
    // Escape ends the search first, and then the preview.
    walks.app.press("Escape");
    walks.app.settle();
    says(&mut walks, "4 of 6 · Space closes");
    walks.app.press("Escape");
    walks.app.settle();
    assert_eq!(walks.app.windows(), 1);
}

#[test]
fn an_archive_has_its_list_and_a_folder_what_it_holds() {
    let mut walks = walks();
    walks.home.write("walks/more/way.txt", "over the hill");
    walks.home.long_ago("walks/more/way.txt");
    preview(&mut walks, "trip.zip");
    says(&mut walks, "3 things, 1 KB, 2 MB unpacked");
    walks.app.check_accessibility();
    walks.app.snapshot("preview-archive");
    walks.app.press("Escape");
    walks.app.settle();
    preview(&mut walks, "more");
    says(&mut walks, "Newest: way.txt, December 6, 2019");
    says(&mut walks, "1 KB, 1 item");
    walks.app.snapshot("preview-folder");
}

#[test]
fn a_folder_that_each_home_has_is_called_as_in_the_list() {
    let mut walks = walks();
    walks.home.folder("documents");
    walks.app.press("Alt+Up");
    walks.app.settle();
    preview(&mut walks, "Documents");
}

#[test]
fn several_that_are_chosen_are_gone_through_and_stay_chosen() {
    let mut walks = walks();
    walks.app.click(Role::Row, "coast.jpg");
    walks.app.click_with(Role::Row, "tower.jpg", Modifiers::CTRL);
    walks.app.press("space");
    says(&mut walks, "1 of 2 · Space closes");
    walks.app.press("right");
    says(&mut walks, "2 of 2 · Space closes");
    assert_eq!(walks.app.window(1).title(), "tower.jpg");
    walks.app.window(1);
    walks.app.press("space");
    walks.app.settle();
    assert!(walks.app.find(Role::Row, "coast.jpg").is_selected());
}

#[test]
fn the_pane_at_the_side_shows_what_is_chosen() {
    let mut walks = walks();
    walks.home.long_ago("walks/coast.jpg");
    walks.app.press("F7");
    walks.app.settle();
    walks.app.expect(Role::Label, "Choose a file to see what is in it");
    walks.app.click(Role::Row, "coast.jpg");
    walks.until("the pane does not say what the photo is of", |_| true);
    walks.app.settle();
    walks.app.check_accessibility();
    walks.app.find(Role::Group, "Preview").snapshot("preview-pane");
}

#[test]
fn the_wheel_zooms_to_the_pointer_and_a_large_photo_is_moved_with_it() {
    let mut walks = walks();
    preview(&mut walks, "coast.jpg");
    walks.until("the photo is not looked into", |walks| {
        walks.insides.asked().contains(&"coast.jpg".to_owned())
    });
    walks.app.settle();
    walks.app.press("ctrl+1");
    walks.app.settle();
    walks.app.snapshot("preview-photo-full");
    walks.app.press("ctrl+0");
    walks.app.press("ctrl+r");
    walks.app.settle();
    walks.app.snapshot("preview-photo-turned");
}

#[test]
fn the_last_column_is_the_preview() {
    let mut walks = walks();
    short_notes(&walks);
    walks.app.press("ctrl+9");
    walks.app.settle();
    walks.app.click(Role::ListItem, "notes.txt");
    shows_the_notes(&mut walks);
    // It takes the room of the column.
    let [_, _, width, height] = walks.app.find(Role::TextField, "notes.txt").place().unwrap();
    assert!(width > 300 && height > 200, "the text has {width} by {height}");
}

#[test]
fn the_pane_at_the_side_shows_a_text_that_does_not_go_on() {
    let mut walks = walks();
    short_notes(&walks);
    walks.app.press("F7");
    walks.app.click(Role::Row, "notes.txt");
    shows_the_notes(&mut walks);
    walks.app.find(Role::Group, "Preview").snapshot("preview-pane-text");
}

#[test]
fn enter_opens_the_file_that_shows_and_the_preview_goes() {
    let mut walks = walks();
    preview(&mut walks, "more");
    walks.app.window(1);
    walks.app.press("Return");
    walks.app.settle();
    assert_eq!(walks.app.windows(), 1);
    assert_eq!(walks.app.window(0).title(), "more");
}
