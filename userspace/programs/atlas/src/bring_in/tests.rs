// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page in a window of Atlas. The test says what the phone does and
//! plays docd; the person's home is a folder of the test's own.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use std::{fs, thread};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, Variants};
use dukui::time::TimeZone;
use dukui::widget::Direction;
use file_kit::menus::Does;
use file_kit::phones::{Look, News};
use file_kit::photos::Came;
use file_kit::places::{Places, Where};
use file_kit::work::Docd;
use file_work::ask::{Answer, Ask, Work};
use file_work::phones::{Kind, Phone, Photo};
use file_work::plan::Act;
use file_work::said::{Group, Why};
use file_work::testing::{PATIENCE, Played, done};

use super::{Habits, PhotosCommand, Size};
use crate::commands::{AtlasCommand, Said};
use crate::insides::Insides;
use crate::kept::Kept;
use crate::pane::{Left, PaneId};
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use crate::window::Atlas;

const PIXEL: &str = "/phones/Pixel 9";
/// The list of what came in, in the home.
const LEDGER: &str = ".local/state/files/ledgers/photos";

/// A moment of December 2026, in seconds from 1970.
fn at(day: u8, hour: u8) -> i64 {
    /// The first moment of the month.
    const BEGIN: i64 = 1_796_083_200;
    BEGIN + (i64::from(day - 1) * 24 + i64::from(hour)) * 3600
}

fn phone(kind: Kind, is_open: bool) -> Phone {
    let name = "Pixel 9".to_owned();
    Phone { path: PIXEL.into(), name, kind, known_by: "1".into(), is_open }
}

/// `count` photos of the day `day`, taken an hour after each other.
fn photos(day: u8, count: u8) -> Vec<Photo> {
    let photo = |number: u8| Photo {
        path: format!("{PIXEL}/Internal shared storage/DCIM/Camera/PXL_{day}_{number}.jpg"),
        size: 4_300_000 + u64::from(number),
        taken: Some(at(day, number % 24)),
        video: false,
    };
    (0..count).map(photo).collect()
}

/// A line of the ledger for `photo`, which came in on the day `on`.
fn came(photo: &Photo, on: u8) -> String {
    let came = Came {
        name: file_work::split(&photo.path).unwrap().1.to_owned(),
        size: photo.size,
        taken: photo.taken,
        from: "1".into(),
        on: at(on, 12),
    };
    serde_json::to_string(&came).unwrap()
}

/// A window at the page, and what it speaks with.
struct Stage {
    app: TestApp,
    pane: PaneId,
    docd: Played,
    home: Scratch,
    pictured: Rc<RefCell<Option<Shared<Pictured>>>>,
}

impl Stage {
    /// The page before anything is known of the phone, on which some photos
    /// came in on a day before.
    fn new(before: &[(Photo, u8)]) -> Stage {
        Stage::served(before, |docd, _| Docd::new(docd.socket.clone()))
    }

    /// The same with the docd that `serves` gives, of the one that is played
    /// and the person's home.
    fn served(before: &[(Photo, u8)], serves: impl FnOnce(&Played, &Scratch) -> Docd) -> Stage {
        let home = Scratch::new();
        home.folder("pictures");
        let ledger: Vec<_> = before.iter().map(|(photo, on)| came(photo, *on)).collect();
        home.write(LEDGER, &ledger.join("\n"));
        // docd's job writes the ledger before it ends.
        let ledger = home.path(LEDGER);
        let docd = Played::new(&home, move |ask| {
            let work = match ask {
                Ask::Do(work) => work,
                Ask::Trash => {
                    return vec![Answer::Trashed(Group { rows: Vec::new(), more: false })];
                }
                _ => return Vec::new(),
            };
            let entries: Vec<_> =
                work.items.items.iter().filter_map(|item| item.entry.as_deref()).collect();
            fs::write(&ledger, entries.join("\n")).unwrap();
            vec![done(Some(7), Vec::new())]
        });
        let common = home.common().served_by(serves(&docd, &home));
        let pane = Arc::new(OnceLock::new());
        let tell = Arc::clone(&pane);
        let pictured = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&pictured);
        let app = App::new("org.dukovo.atlas.test")
            .model_with(move || common)
            .model_with(|| Pictured::new(Shared::of_app()))
            .model_with(Kept::default)
            .window(move || {
                let atlas = Atlas::at(Where::Photos(PIXEL.into()), Left::default());
                tell.set(atlas.used().id()).unwrap();
                kept.replace(Some(Shared::of_app()));
                atlas.window()
            });
        let mut app = TestApp::new(app);
        // The test is the phone, from the first look on.
        app.stream("atlas.phones");
        app.set_time_zone(TimeZone::UTC);
        let now = DateTime::from(UNIX_EPOCH + Duration::from_secs(at(22, 20).cast_unsigned()));
        app.set_now(now);
        app.resize(670, 560);
        // The window took the day of the computer that runs the test.
        app.run(AtlasCommand::Day(now));
        app.settle();
        app.stream("atlas.phones").connect();
        let pane = *pane.get().unwrap();
        for turn in 1..4_u32 {
            app.stream(("atlas.photos", pane, turn));
        }
        Stage { app, pane, docd, home, pictured }
    }

    /// The same with an open phone that has `photos`.
    fn with(photos: Vec<Photo>, before: &[(Photo, u8)]) -> Stage {
        let mut stage = Stage::new(before);
        stage.phone(phone(Kind::Phone, true));
        stage.finds(1, photos);
        stage
    }

    /// The phone is like this from now on.
    fn phone(&mut self, phone: Phone) {
        self.phones(&[phone]);
    }

    fn phones(&mut self, phones: &[Phone]) {
        self.app.stream("atlas.phones").send(News(phones.into()));
        self.app.settle();
    }

    /// The look number `turn` finds `photos`, and no more.
    fn finds(&mut self, turn: u32, photos: Vec<Photo>) {
        self.looks(turn, photos, Look::Done);
    }

    /// The look number `turn` finds `photos`, and then the phone fails.
    fn fails(&mut self, turn: u32, photos: Vec<Photo>) {
        self.looks(turn, photos, Look::Failed(Why::Other("No answer".into())));
    }

    fn looks(&mut self, turn: u32, photos: Vec<Photo>, end: Look) {
        let mut look = self.app.stream(("atlas.photos", self.pane, turn));
        look.connect();
        look.send(Look::Found(photos));
        look.send(end);
        self.app.settle();
    }

    /// The window goes to `place`.
    fn go(&mut self, place: Where) {
        self.app.run(AtlasCommand::Pane(self.pane, Said::Go(place)));
        self.app.settle();
    }

    /// The window's title, as a person reads it.
    fn title(&mut self) -> String {
        self.app.window(0).title().replace(['\u{2068}', '\u{2069}'], "")
    }

    /// Settles until `done` holds: docd answers from a thread of its own.
    fn until(&mut self, mut done: impl FnMut(&mut Stage) -> bool) {
        let begun = Instant::now();
        while !done(self) {
            assert!(begun.elapsed() < PATIENCE, "it did not come to be");
            thread::sleep(Duration::from_millis(5));
            self.app.settle();
        }
    }

    fn click(&mut self, role: Role, name: &str) {
        self.app.click(role, name);
        self.app.settle();
    }

    /// Whether the photo at `path` shows a picture.
    fn is_pictured(&self, path: &str) -> bool {
        let pictured = self.pictured.borrow();
        pictured.as_ref().unwrap().get().get(path).is_some()
    }

    fn shows(&mut self, words: &str) {
        self.app.find_containing(Role::Label, words);
    }
}

/// What the drawing shows: 38 new photos on three days, and one that came
/// in before; and that one with its day.
fn drawn() -> (Vec<Photo>, Vec<(Photo, u8)>) {
    let before = photos(1, 1);
    let new = [photos(21, 6), photos(20, 12), photos(14, 20)].concat();
    let before: Vec<_> = before.into_iter().map(|photo| (photo, 1)).collect();
    let all = new.into_iter().chain(before.iter().map(|(photo, _)| photo.clone())).collect();
    (all, before)
}

fn as_drawn() -> Stage {
    let (all, before) = drawn();
    Stage::with(all, &before)
}

/// The same with the pictures that the phone has of its photos. The fourth
/// is a video, and of the fifth there is no picture.
fn with_pictures() -> Stage {
    let (mut all, before) = drawn();
    all[3].video = true;
    let photos = all.clone();
    let mut stage = Stage::served(&before, move |_, home| {
        let (insides, docd) = Insides::in_home(home);
        for (at, photo) in photos.iter().enumerate().filter(|(at, _)| *at != 4) {
            let size = if at % 3 == 1 { "120 160" } else { "160 120" };
            insides.put_away(photo.path.clone(), size);
        }
        docd
    });
    stage.phone(phone(Kind::Phone, true));
    let (first, last) = (all[0].path.clone(), all[17].path.clone());
    stage.finds(1, all);
    stage.until(|stage| stage.is_pictured(&first) && stage.is_pictured(&last));
    stage
}

#[test]
fn the_photos_of_a_phone_look_as_drawn() {
    let mut stage = with_pictures();
    stage.app.snapshot("photos");
    let contrast = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight);
    stage.app.snapshot_in("photos", contrast);
    // As narrow as a window can be with letters this large.
    stage.app.resize(960, 760);
    stage.app.snapshot_in("photos", Variants::one(Scheme::Light, 200, Direction::RightToLeft));
    stage.app.resize(1000, 700);
    stage.app.check_accessibility();
}

#[test]
fn the_new_ones_are_chosen_and_the_button_says_how_many() {
    let mut stage = as_drawn();
    stage.shows("38 new since December 1, 163 MB");
    stage.app.expect(Role::Button, "Bring in 38");
    stage.click(Role::Button, "Choose none");
    assert!(!stage.app.find(Role::Button, "Bring in").is_enabled());
    stage.click(Role::Button, "Choose all");
    stage.click(Role::GridCell, "PXL_21_5.jpg");
    stage.app.expect(Role::Button, "Bring in 37");

    // Those that came in before can be shown, and are not chosen by that.
    stage.app.run(AtlasCommand::Photos(stage.pane, PhotosCommand::ShowAll(true)));
    stage.app.settle();
    stage.app.expect(Role::Button, "Bring in 37");
    stage.app.expect(Role::PopupButton, "Show: All photos");
    stage.click(Role::Button, "Choose all");
    stage.app.expect(Role::Button, "Bring in 39");
}

/// The work that docd was asked for next.
fn work(docd: &Played) -> Work {
    loop {
        if let Ask::Do(work) = docd.asked() {
            return work;
        }
    }
}

#[test]
fn what_is_chosen_comes_in_by_month_and_is_not_new_any_more() {
    let mut stage = Stage::with(photos(21, 2), &[]);
    stage.click(Role::Button, "Bring in 2");
    let asked = work(&stage.docd);
    assert_eq!((asked.act, asked.check), (Act::Copy, false));
    assert_eq!(asked.ledger.as_deref(), Some("photos"));
    let to = stage.home.path("pictures/Camera/2026-12");
    let goes: Vec<_> = asked.items.items.iter().filter_map(|item| item.to.clone()).collect();
    assert_eq!(goes, [format!("{to}/PXL_21_0.jpg"), format!("{to}/PXL_21_1.jpg")]);
    assert!(fs::metadata(to).unwrap().is_dir(), "docd finds the folder there");

    stage.until(|stage| stage.app.find(Role::Grid, "Photos").items().is_empty());
    stage.app.expect(Role::Heading, "All photos are here already");
    stage.shows("2 came in before.");
    stage.click(Role::Button, "Open the folder");
    stage.app.expect(Role::Row, "2026-12");
    stage.app.press("alt+left");
    stage.app.settle();
    stage.finds(1, photos(21, 2));
    stage.shows("Nothing new · 2 came in before");
}

#[test]
fn what_goes_from_the_phone_is_read_back_first_and_chosen_each_time() {
    let mut stage = Stage::with(photos(21, 1), &[]);
    let delete = "Delete from the phone after each is checked";
    stage.click(Role::CheckBox, delete);
    stage.click(Role::CheckBox, "A folder for each month");
    stage.click(Role::Button, "Bring in 1");
    let asked = work(&stage.docd);
    assert_eq!((asked.act, asked.check), (Act::Move, true));
    let to = stage.home.path("pictures/Camera/PXL_21_0.jpg");
    assert_eq!(asked.items.items[0].to.as_deref(), Some(&*to));

    // Nor does the next round on this page delete anything.
    stage.until(|stage| stage.app.find(Role::Grid, "Photos").items().is_empty());
    stage.until(|stage| !stage.app.find(Role::CheckBox, delete).is_checked());

    // The next page has the folders of this one, and deletes nothing.
    stage.go(Where::Folder(stage.home.path("pictures")));
    stage.go(Where::Photos(PIXEL.into()));
    stage.finds(1, photos(20, 1));
    assert!(!stage.app.find(Role::CheckBox, delete).is_checked());
    assert!(!stage.app.find(Role::CheckBox, "A folder for each month").is_checked());
}

#[test]
fn a_locked_phone_says_what_to_do_and_goes_on_by_itself() {
    let mut stage = Stage::new(&[]);
    stage.phone(phone(Kind::Phone, false));
    stage.app.expect(Role::Heading, "Unlock Pixel 9");
    stage.shows("Then choose File transfer on the phone.");
    stage.phone(phone(Kind::Phone, true));
    stage.shows("Looking for photos");
    stage.finds(1, photos(21, 3));
    stage.app.expect(Role::Button, "Bring in 3");

    // Taken out and plugged in again, it is looked at once more.
    stage.phones(&[]);
    stage.app.expect(Role::Heading, "Pixel 9 is not plugged in");
    stage.phone(phone(Kind::Phone, true));
    stage.finds(2, photos(21, 4));
    stage.app.expect(Role::Button, "Bring in 4");
}

#[test]
fn a_phone_without_photos_says_so() {
    let mut stage = Stage::with(Vec::new(), &[]);
    stage.app.expect(Role::Heading, "No photos on this phone");
}

#[test]
fn a_fault_of_the_phone_can_be_tried_again() {
    let mut stage = Stage::new(&[]);
    stage.phone(phone(Kind::Phone, true));
    stage.fails(1, Vec::new());
    stage.app.expect(Role::Heading, "The photos could not be read");
    stage.click(Role::Button, "Look again");
    // What was found before the fault can be brought in.
    stage.fails(2, photos(21, 2));
    stage.shows("Not all photos were found.");
    stage.app.expect(Role::Button, "Bring in 2");
    stage.click(Role::Button, "Look again");
    stage.finds(3, photos(21, 3));
    stage.app.expect(Role::Button, "Bring in 3");
}

#[test]
fn photos_that_the_phone_could_not_read_are_counted_and_looked_for_again() {
    let mut stage = Stage::new(&[]);
    stage.phone(phone(Kind::Phone, true));
    stage.looks(1, Vec::new(), Look::AllBut(3));
    stage.app.expect(Role::Heading, "The photos could not be read");
    stage.shows("3 could not be read");
    stage.click(Role::Button, "Look again");
    stage.looks(2, photos(21, 2), Look::AllBut(1));
    stage.shows("1 could not be read");
    stage.click(Role::Button, "Bring in 2");
    stage.until(|stage| stage.app.find(Role::Grid, "Photos").items().is_empty());
    stage.app.expect(Role::Heading, "No other new photos were found");
    stage.click(Role::Button, "Look again");
    stage.finds(3, photos(21, 3));
    stage.app.expect(Role::Button, "Bring in 1");
}

#[test]
fn cancel_goes_to_where_the_person_came_from_or_to_the_phone() {
    let mut stage = Stage::with(photos(21, 1), &[]);
    stage.click(Role::Button, "Cancel");
    assert_eq!(stage.title(), "Pixel 9");
    stage.app.run(AtlasCommand::Key(Does::Home));
    stage.app.settle();
    let home = stage.title();
    stage.go(Where::Photos(PIXEL.into()));
    assert_eq!(stage.title(), "Bring in photos");
    stage.click(Role::Button, "Cancel");
    assert_eq!(stage.title(), home);
}

#[test]
fn the_folder_that_was_chosen_is_offered_first_from_then_on() {
    let places = Places::new("/users/dana");
    let mut habits = Habits::default();
    let camera = "/users/dana/pictures/Camera".to_owned();
    let pictures = "/users/dana/pictures".to_owned();
    assert_eq!(habits.folder(&places), camera);
    assert_eq!(habits.offered(&places), [camera.clone(), pictures.clone()]);
    habits.folder = Some(pictures.clone());
    assert_eq!(habits.offered(&places), [camera.clone(), pictures.clone()]);
    habits.folder = Some("/volumes/PHOTOS/2026".into());
    assert_eq!(habits.offered(&places), ["/volumes/PHOTOS/2026", &camera, &pictures]);
}

#[test]
fn the_photos_grow_and_shrink_as_far_as_there_is_a_size() {
    assert_eq!(Size::Small.zoomed(1), Size::Medium);
    assert_eq!(Size::Small.zoomed(5), Size::Large);
    assert_eq!(Size::Medium.zoomed(-3), Size::Small);
}

#[test]
fn a_phone_is_found_in_the_sidebar_and_in_this_computer() {
    let mut stage = Stage::new(&[]);
    stage.phone(phone(Kind::Phone, true));
    stage.go(Where::Computer);
    stage.app.expect(Role::Heading, "Phones and cameras");
    stage.click(Role::GridCell, "Pixel 9");
    stage.click(Role::Button, "Bring in photos…");
    assert_eq!(stage.title(), "Bring in photos");

    stage.app.resize(1000, 700);
    stage.click(Role::TreeItem, "Pixel 9");
    assert_eq!(stage.title(), "Pixel 9");
    stage.app.expect(Role::Button, "Bring in photos…");
    // It is not let go of here, where no phone-files runs.
    stage.app.run(AtlasCommand::Key(Does::Disconnect));
    stage.app.settle();
    stage.app.find_containing(Role::Alert, "Pixel 9 was not disconnected.");
}

#[test]
fn the_button_that_brings_in_stands_first_and_cancel_last() {
    let mut stage = as_drawn();
    stage.shows("38 new since December 1, 163 MB");
    let bring = stage.app.find(Role::Button, "Bring in 38").place().unwrap();
    let cancel = stage.app.find(Role::Button, "Cancel").place().unwrap();
    assert!(bring[0] < cancel[0], "{bring:?} {cancel:?}");
}
