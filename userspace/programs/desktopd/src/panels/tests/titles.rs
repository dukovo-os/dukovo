// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icons that the window server asks for and is given, for the title
//! bars of the windows.

use std::fs::File;
use std::os::unix::fs::FileExt;

use launchers::own::Own;

use super::*;
use crate::desk::OwnCommand;

/// What an icon is told with: its app, how many pixels it is wide and high,
/// and the pixel in its middle; none for an app without an icon.
type Given = (String, Option<(u32, u32)>);

impl Stage {
    /// Has the window server ask for the icon of `app` at `side` pixels.
    fn wants_icon(&mut self, app: &str, side: u32) {
        self.app.tell_shell(ShellEvent::IconWanted { app: app.to_owned(), side });
    }

    /// The icons that were given since the last call, once all that was
    /// started is done.
    fn icons(&mut self) -> Vec<Given> {
        self.app.settle();
        let given = |request| match request {
            ShellRequest::Icon { app, picture } => {
                Some((app, picture.map(|picture| (picture.size.width, middle(&picture)))))
            }
            _ => None,
        };
        self.asked().into_iter().filter_map(given).collect()
    }

    /// Has the person's own launcher `file`, and no other, have the picture
    /// at `icon`.
    fn has_icon(&mut self, file: &str, icon: &Path) {
        let icon = icon.to_str().unwrap().to_owned();
        let own = Own { file: file.into(), name: file.into(), icon, ..Own::default() };
        self.app.run(DeskCommand::Own(OwnCommand::Listed(vec![own], Vec::new())));
    }
}

/// The pixel in the middle of `picture`, which is as high as it is wide and
/// has nothing between its rows.
fn middle(picture: &dukui::shell::Picture) -> u32 {
    let side = picture.size.width;
    assert_eq!((picture.size.height, picture.stride), (side, side * 4));
    let file = File::from(picture.file.try_clone().unwrap());
    assert_eq!(file.metadata().unwrap().len(), u64::from(side * side * 4));
    let mut pixel = [0; 4];
    file.read_exact_at(&mut pixel, u64::from(side / 2 * side + side / 2) * 4).unwrap();
    u32::from_ne_bytes(pixel)
}

/// A picture that is `color` all over.
fn plain(stage: &Stage, name: &str, color: &str) -> PathBuf {
    let drawing = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="{color}"/></svg>"#
    );
    let file = stage.home.join(name);
    fs::write(&file, drawing).unwrap();
    file
}

const NOTES: &str = "own/notes";

#[test]
fn an_icon_is_given_at_the_size_asked_for_and_again_at_each_when_it_changes() {
    let mut stage = Stage::new(&[]);
    let [red, blue] = [("red.svg", "#ff0000"), ("blue.svg", "#0000ff")];
    let [red, blue] = [red, blue].map(|(name, color)| plain(&stage, name, color));
    stage.has_icon("notes", &red);
    assert_eq!(stage.icons(), [], "nobody asked");
    stage.wants_icon(NOTES, 19);
    assert_eq!(stage.icons(), [(NOTES.into(), Some((19, 0xffff_0000)))]);
    stage.wants_icon(NOTES, 38);
    assert_eq!(stage.icons(), [(NOTES.into(), Some((38, 0xffff_0000)))]);
    // The list is read again with nothing new, and the scale is another.
    stage.apps(Vec::new());
    stage.look((Scheme::Dark, 200, Direction::LeftToRight));
    assert_eq!(stage.icons(), []);
    stage.has_icon("notes", &blue);
    let blue = [19, 38].map(|side| (NOTES.to_owned(), Some((side, 0xff00_00ff))));
    assert_eq!(stage.icons(), blue);
}

#[test]
fn an_app_with_no_icon_that_can_be_drawn_is_said_to_have_none() {
    let mut stage = Stage::new(&[]);
    let broken = stage.home.join("broken.svg");
    fs::write(&broken, "no drawing").unwrap();
    for icon in [&broken, &stage.home.join("not-there.svg")] {
        stage.has_icon("notes", icon);
        stage.icons();
        stage.wants_icon(NOTES, 19);
        assert_eq!(stage.icons(), [(NOTES.into(), None)], "{}", icon.display());
    }
    // It gets one, and has none again.
    let red = plain(&stage, "red.svg", "#ff0000");
    stage.has_icon("notes", &red);
    assert_eq!(stage.icons(), [(NOTES.into(), Some((19, 0xffff_0000)))]);
    stage.has_icon("notes", &broken);
    assert_eq!(stage.icons(), [(NOTES.into(), None)]);
}

#[test]
fn an_app_that_is_not_listed_yet_has_its_icon_once_it_is() {
    let mut stage = Stage::new(&[]);
    let red = plain(&stage, "red.svg", "#ff0000");
    stage.wants_icon("own/letters", 19);
    assert_eq!(stage.icons(), []);
    stage.has_icon("letters", &red);
    assert_eq!(stage.icons(), [("own/letters".into(), Some((19, 0xffff_0000)))]);
}
