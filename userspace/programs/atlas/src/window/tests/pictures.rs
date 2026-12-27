// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures of files in the views, and what a file says of itself
//! in Content.

use std::cell::RefCell;
use std::rc::Rc;

use file_kit::settings::Change;
use file_work::inside::{Colored, Fact, Preview};
use settings_file::files::When;

use super::*;
use crate::common::CommonCommand;
use crate::insides::Insides;

/// A window on photos and other files.
pub(super) struct Walks {
    pub(super) app: TestApp,
    pub(super) home: Scratch,
    pub(super) insides: Insides,
    pictured: Rc<RefCell<Option<Shared<Pictured>>>>,
}

impl Walks {
    pub(super) fn new() -> Walks {
        let home = Scratch::new();
        for (name, size) in [("coast.jpg", "1200 800"), ("tower.jpg", "600 900")] {
            home.write(&format!("walks/{name}"), size);
        }
        home.write("walks/broken.jpg", "no size");
        home.write("walks/notes.txt", "Take the bus\nat ten");
        home.write("walks/trip.zip", "zip");
        home.folder("walks/more");
        let (insides, docd) = Insides::in_home(&home);
        let common = home.common().served_by(docd);
        let at = Where::Folder(home.path("walks"));
        let pictured = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&pictured);
        let app = App::new("org.dukovo.atlas.test")
            .model_with(move || common)
            .model_with(|| Pictured::new(Shared::of_app()))
            .model_with(Kept::default)
            .window(move || {
                kept.replace(Some(Shared::of_app()));
                Atlas::at(at.clone(), Left::default()).window()
            });
        let mut app = TestApp::new(app);
        app.resize(1280, 760);
        app.settle();
        app.expect(Role::Row, "coast.jpg");
        Walks { app, home, insides, pictured }
    }

    /// The size of the picture that there is of the file `name`.
    fn picture(&self, name: &str) -> Option<(u16, u16)> {
        let pictured = self.pictured.borrow();
        let pictured = pictured.as_ref().unwrap().get();
        let picture = pictured.get(&self.home.path(&format!("walks/{name}")))?;
        Some((picture.width(), picture.height()))
    }

    /// The line that Content has about the file `name`, once docd said what
    /// is in it: none in it if there is nothing to say.
    fn line(&self, name: &str) -> Option<Option<String>> {
        let pictured = self.pictured.borrow();
        let pictured = pictured.as_ref().unwrap().get();
        let about = pictured.about(&self.home.path(&format!("walks/{name}")))?;
        Some(crate::inside::line(about).map(|line| crate::scratch::said(&line)))
    }

    /// Runs the window until `is_there`.
    pub(super) fn until(&mut self, what: &str, is_there: impl Fn(&Walks) -> bool) {
        let begun = Instant::now();
        while !is_there(self) {
            assert!(begun.elapsed() < PATIENCE, "{what}");
            thread::sleep(Duration::from_millis(10));
            self.app.settle();
        }
    }
}

#[test]
fn a_photo_has_its_picture_in_the_place_of_the_icon() {
    let mut walks = Walks::new();
    walks.until("the photos have no pictures", |walks| {
        walks.picture("coast.jpg").is_some() && walks.picture("tower.jpg").is_some()
    });
    assert_eq!(walks.picture("coast.jpg"), Some((128, 85)));
    assert_eq!(walks.picture("broken.jpg"), None);
    // A text and a folder have none to ask for here.
    let mut asked = walks.insides.asked();
    asked.sort();
    assert_eq!(asked, ["broken.jpg", "coast.jpg", "tower.jpg"]);

    // Large icons ask for larger ones, and none twice.
    walks.app.press("ctrl+2");
    walks.app.settle();
    walks.until("the pictures stay small", |walks| walks.picture("tower.jpg") == Some((171, 256)));
    walks.app.check_accessibility();
}

#[test]
fn a_folder_on_a_large_icon_shows_the_photos_in_it() {
    let mut walks = Walks::new();
    walks.home.write("walks/lake/lake.jpg", "1200 800");
    walks.app.press("ctrl+2");
    walks.app.settle();
    walks.until("the folder shows none", |walks| walks.picture("lake") == Some((256, 128)));
    assert_eq!(walks.picture("more"), None);
    walks.app.find(Role::GridCell, "lake").snapshot("folder-with-photos");
}

#[test]
fn content_says_what_a_file_says_of_itself() {
    let mut walks = Walks::new();
    let photo = vec![Fact::Size { width: 1200, height: 800 }, Fact::Camera("Pixel 9".into())];
    let coast = walks.home.path("walks/coast.jpg");
    walks.insides.put(coast, Preview { facts: photo, ..Preview::default() }, Vec::new());
    let text = Colored { text: "Take the bus\nat ten".into(), ..Colored::default() };
    let notes = walks.home.path("walks/notes.txt");
    walks.insides.put(notes, Preview { text: Some(text), ..Preview::default() }, Vec::new());
    walks.app.press("ctrl+8");
    walks.app.settle();
    for (name, line) in [
        ("coast.jpg", Some("1200 × 800 · Pixel 9")),
        ("notes.txt", Some("Take the bus at ten")),
        // What says nothing keeps its kind.
        ("tower.jpg", None),
    ] {
        walks.until(name, |walks| walks.line(name).is_some_and(|said| said.as_deref() == line));
    }
}

#[test]
fn a_photo_that_changes_has_another_picture_and_shows_the_last_one_until_then() {
    let mut walks = Walks::new();
    walks.until("the photo has no picture", |walks| walks.picture("coast.jpg").is_some());
    walks.home.write("walks/coast.jpg", "200 1000");
    walks.until("the picture stays the old one", |walks| {
        assert!(walks.picture("coast.jpg").is_some());
        walks.picture("coast.jpg") == Some((26, 128))
    });
}

#[test]
fn other_settings_of_pictures_ask_for_them_anew() {
    let mut walks = Walks::new();
    walks.until("the photos have no pictures", |walks| walks.picture("tower.jpg").is_some());
    let _ = walks.insides.asked();
    walks.app.run(CommonCommand::Change(Change::Pictures(When::Never)));
    walks.app.settle();
    walks.until("nobody asked again", |walks| walks.insides.asked().len() == 3);
}
