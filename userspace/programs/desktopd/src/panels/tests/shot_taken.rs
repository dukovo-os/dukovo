// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small picture of the one that was taken last: when it goes, and that
//! what the person does with it waits for its file.

use std::sync::Arc;

use dukui::shell::{SHOT_TAKEN, ScreenId, ShotTaken};

use super::quick::stage;
use super::*;

/// What the screen reader calls it.
const NAME: &str = "Picture of the screen, 412 by 260 pixels";

/// A picture of a sky over a field. The window server gives a PNG, which is
/// read as this is.
const SMALL: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="206" height="130"><rect width="206" height="130" fill="#7fb2dd"/><rect y="80" width="206" height="50" fill="#2f6b3f"/></svg>"##;

fn taken(stage: &mut Stage, number: u32) {
    let path = "/home/pictures/screenshots/2026-12-23 21.41.07.png";
    taken_as(stage, number, (412, 260), path);
}

/// The picture `number` of `size` was taken, whose file is to be at `path`.
fn taken_as(stage: &mut Stage, number: u32, size: (u32, u32), path: &str) {
    let small = Arc::new(SMALL.to_vec());
    let (screen, path) = (ScreenId(1), path.to_owned());
    let taken = ShotTaken { number, screen, size, png: small.clone(), small, path };
    stage.app.tell_shell(ShellEvent::ShotTaken(taken));
    stage.app.settle();
    stage.app.window(2);
}

fn open(stage: &mut Stage) {
    taken(stage, 1);
}

/// How many small pictures stand on the screens.
fn stand(stage: &mut Stage) -> usize {
    let open = stage.app.windows();
    let is_one = |at: &usize| {
        stage.app.window(*at);
        stage.app.panel_name() == SHOT_TAKEN
    };
    (0..open).filter(is_one).count()
}

/// The number of the picture whose file the window server was asked for.
fn saves(stage: &mut Stage) -> Option<u32> {
    let asked = stage.asked();
    asked.iter().find_map(|request| match request {
        ShellRequest::SaveShot(number) => Some(*number),
        _ => None,
    })
}

#[test]
fn the_small_picture_shows_what_was_taken_and_says_where_it_goes() {
    pictures("shot-taken", stage, open);
}

#[test]
fn it_says_which_folder_it_goes_to() {
    let mut stage = stage();
    for (path, folder) in [
        ("/home/pictures/screenshots/one.png", "screenshots"),
        ("/volumes/stick/one.png", "stick"),
        ("/one.png", "Main disk"),
    ] {
        taken_as(&mut stage, 1, (412, 260), path);
        let says = format!("Press to open it, or drag it anywhere. Then it goes to {folder}.");
        stage.app.expect(Role::Label, &says);
        assert_eq!(stage.app.find(Role::Button, NAME).value(), "", "its name is said once");
        stage.app.tell_shell(ShellEvent::ShotPutAway(1));
        stage.app.settle();
    }
}

#[test]
fn a_picture_of_a_few_dots_is_large_enough_to_be_seen_and_pressed() {
    let mut stage = stage();
    for size in [(1, 1), (6, 4), (3, 900), (900, 3)] {
        taken_as(&mut stage, 1, size, "/home/pictures/one.png");
        let name = format!("Picture of the screen, {} by {} pixels", size.0, size.1);
        let [_, _, wide, high] = stage.app.find(Role::Button, &name).place().unwrap();
        assert!(wide >= 48 && high >= 48, "{size:?}: {wide} by {high}");
        stage.app.tell_shell(ShellEvent::ShotPutAway(1));
        stage.app.settle();
    }
    taken_as(&mut stage, 1, (6, 4), "/home/pictures/one.png");
    stage.app.snapshot("shot-taken-dots");
}

#[test]
fn it_goes_when_the_window_server_says_so_and_the_next_takes_its_place() {
    let mut stage = stage();
    open(&mut stage);
    taken(&mut stage, 2);
    assert_eq!(stand(&mut stage), 1);
    // The time of the first is over, and not that of the second.
    stage.app.tell_shell(ShellEvent::ShotPutAway(1));
    assert_eq!(stand(&mut stage), 1);
    stage.app.tell_shell(ShellEvent::ShotPutAway(2));
    stage.app.settle();
    assert_eq!(stand(&mut stage), 0);
}

#[test]
fn what_is_done_with_it_waits_for_its_file() {
    let mut stage = stage();
    open(&mut stage);
    stage.asked();
    stage.app.click(Role::Button, NAME);
    assert_eq!(saves(&mut stage), Some(1));
    // It stays until that is done, though its time is over.
    stage.app.tell_shell(ShellEvent::ShotPutAway(1));
    assert_eq!(stand(&mut stage), 1);
    let path = Some("/home/pictures/screenshots/one.png".to_owned());
    stage.app.tell_shell(ShellEvent::ShotSaved(1, path));
    stage.app.settle();
    assert_eq!(stand(&mut stage), 0);
}

#[test]
fn a_right_press_offers_what_can_be_done_with_it() {
    let mut stage = stage();
    open(&mut stage);
    stage.app.right_click(Role::Button, NAME);
    for line in ["Open the picture", "Open with", "Save as...", "Move to Trash"] {
        stage.app.expect(Role::MenuItem, line);
    }
    stage.app.click(Role::MenuItem, "Save as...");
    assert_eq!(saves(&mut stage), Some(1));
    // A file that could not be written is told of by windowd.
    stage.app.tell_shell(ShellEvent::ShotSaved(1, None));
    stage.app.settle();
    assert_eq!(stand(&mut stage), 0);
}
