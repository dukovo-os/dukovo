// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files as a list has them, by the photos of a camera.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::time::{Date, DateTime, Time};

use crate::shown;

struct Photo {
    name: String,
    size: u64,
    taken: DateTime,
}

struct Shots {
    photos: Vec<Photo>,
    now: DateTime,
}

#[derive(Commands)]
enum ShotsCommand {}

impl Component for Shots {
    type Command = ShotsCommand;

    fn view(&self) -> Element<ShotsCommand> {
        let photos = self.photos.iter().map(|photo| {
            [
                // ANCHOR: file_name
                // Whoever named the file, no letter of it deceives.
                text(Text::data(&format::file_name(&photo.name))),
                // ANCHOR_END: file_name
                // ANCHOR: file_size
                text(format::file_size(photo.size)).caption(),
                // ANCHOR_END: file_size
                // ANCHOR: when
                text(format::when(photo.taken, self.now)).caption(),
                // ANCHOR_END: when
            ]
        });
        col![
            // ANCHOR: day
            text(format::day(self.photos[0].taken.date(), self.now.date())).heading(),
            // ANCHOR_END: day
            grid([Length::Fill, Length::Shrink, Length::Shrink]).rows(photos),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: ShotsCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn shots() -> Shots {
    let day = Date::new(2026, 6, 12).expect("June has a 12th");
    let photo = |name: &str, size, minute| Photo {
        name: name.to_owned(),
        size,
        taken: day.at(Time::new(9, minute)),
    };
    let mut photos = vec![photo("Lake 10.jpg", 4_812_000, 41), photo("Lake 2.jpg", 962_000, 12)];
    // ANCHOR: sort_key
    // "Lake 2" stands before "Lake 10".
    photos.sort_by_cached_key(|photo| format::sort_key(&photo.name));
    // ANCHOR_END: sort_key
    Shots { photos, now: day.at(Time::new(18, 0)) }
}

#[dukui::preview]
fn file_name_picture() -> App {
    shown(shots, 380.0, 130.0)
}

#[test]
fn a_file_is_said_as_everywhere_else() {
    let mut app = TestApp::showing(shots());
    app.expect(Role::Label, "Lake 2.jpg");
    app.expect(Role::Label, "4.8 MB");
    app.expect(Role::Label, "Today, 09:12");
    app.expect(Role::Heading, "Today");
}

#[test]
fn a_thread_sorts_in_the_language_of_the_window_it_sorts_for() {
    let mut names = vec!["Zebra 10", "Zebra 2", "Älg"];
    // ANCHOR: sort_key_in
    // Read where the window is, for a thread that sorts for it.
    let language = "sv-SE";
    names.sort_by_cached_key(|name| format::sort_key_in(name, language));
    // ANCHOR_END: sort_key_in
    assert_eq!(names, ["Zebra 2", "Zebra 10", "Älg"]);
}
