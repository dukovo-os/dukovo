// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card that the person picks with, held to its picture
//! ([`crate::cards::golden`]). The live pictures are not in it: a test on the
//! whole desktop has those.

use super::*;
use crate::cards::golden::are_as_their_pictures;

fn tile(name: &str, says: &str) -> Tile {
    Tile { name: name.to_owned(), says: says.to_owned(), off: None }
}

#[test]
fn the_card_that_the_person_picks_with_is_as_its_picture() {
    let app = ("Meeting", "org.lantern.meeting");
    let both = [Kind::Screen, Kind::Window];
    let tiles = vec![
        tile("The whole screen", "All that shows on it"),
        tile("Holiday pictures", "org.dukovo.atlas"),
        Tile { off: Some("Closed"), ..tile("Notes", "org.lantern.notes") },
        tile("A letter with a name that is longer than its tile", "org.lantern.writer"),
    ];
    let area = [Kind::Area];
    let part = vec![tile("A part of the screen", "You mark it next")];
    are_as_their_pictures(&[
        ("capture-share", sheet(app, (&both, How::Stream), tiles)),
        ("capture-part", sheet(app, (&area, How::Picture), part)),
        ("capture-nothing", sheet(app, (&[Kind::Window], How::Stream), Vec::new())),
    ]);
}
