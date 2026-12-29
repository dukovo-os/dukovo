// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files, streams, restarts, recordings and random use, and a test on a
//! machine.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{
    Ending, Explore, MachineApp, Step, TestApp, TestFile, TestFolder, TestStream, Variants,
    advanced, file_ref, layout_of,
};
use dukui::{Played, Recording};

use super::chores::Chores;
use crate::shown;

fn app() -> App {
    shown(Chores::default, 360.0, 240.0)
}

#[test]
fn a_file_of_the_test_is_handed_to_the_app() {
    let testing = TestApp::new(app());
    // ANCHOR: TestFolder
    // ANCHOR: TestFile
    // ANCHOR: file_ref
    let folder: TestFolder = testing.test_folder();
    let list: TestFile = folder.file("chores.txt", "Water the plants\n");
    // What the person hands over, as by choosing it.
    let handed: FileRef = file_ref(list.path());
    assert_eq!(handed.name(), "chores.txt");
    // ANCHOR_END: file_ref
    // ANCHOR_END: TestFile
    // ANCHOR_END: TestFolder
}

#[test]
fn a_test_drives_a_stream_of_the_app() {
    let mut app = TestApp::showing(Chores { shared: true, ..Chores::default() });
    let folder = app.test_folder();
    let entry = file_ref(folder.file("Feed the cat", "").path());
    // ANCHOR: TestStream
    let mut stream: TestStream<'_> = app.stream("shared");
    stream.send(Ok::<FileRef, FileError>(entry));
    // ANCHOR_END: TestStream
    app.expect(Role::Label, "Feed the cat");
}

#[test]
fn a_crashed_app_starts_again() {
    let mut first = TestApp::new(app());
    first.click(Role::Button, "Add");
    // ANCHOR: Ending
    let mut again = first.restarted(Ending::Crash, app());
    // ANCHOR_END: Ending
    again.expect(Role::Button, "Add");
}

#[test]
fn a_recording_brings_another_app_to_the_same_state() {
    let mut first = TestApp::new(app());
    first.click(Role::Button, "Add");
    // ANCHOR: Recording
    // ANCHOR: Played
    let recording: Recording = first.recording();
    drop(first);
    let mut second = TestApp::new(app());
    let played: Played = second.replay(&recording);
    assert!(played.is_whole());
    // ANCHOR_END: Played
    // ANCHOR_END: Recording
    second.expect(Role::Label, "Chore 1");
}

#[test]
fn random_use_breaks_nothing() {
    let mut app = TestApp::showing(Chores::default());
    // ANCHOR: Explore
    // ANCHOR: Step
    app.explore(Explore::steps(50).seed(7).skip("housework.sign-in").skip("housework.help"));
    // The steps of a failure, as it prints them, run again.
    app.explore(Explore::steps(1).replay([Step::Press("Tab".to_owned())]));
    // ANCHOR_END: Step
    // ANCHOR_END: Explore
}

#[test]
fn a_golden_image_can_be_kept_in_several_looks() {
    // ANCHOR: Variants
    // For `app.snapshot_in("chores", LOOKS)`.
    const LOOKS: Variants = Variants::DEFAULT
        .union(Variants::SCHEMES.as_checksums())
        .union(Variants::SIZE_CLASSES.as_checksums());
    // ANCHOR_END: Variants
    assert_eq!(LOOKS.count(), 6);
}

/// Puts each child below the one before it.
struct Stack;

impl Layout for Stack {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let sizes = (0..children.len()).map(|child| children.measure(child, room));
        sizes.fold(Size::new(0.0, 0.0), |all, one| {
            Size::new(all.width.max(one.width), all.height + one.height)
        })
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let mut top = bounds.top();
        for child in 0..children.len() {
            let size = children.measure(child, Constraints::loose(bounds.size));
            children.place(child, Point::new(bounds.left(), top), size);
            top += size.height;
        }
    }
}

#[test]
fn a_layout_of_the_app_s_own_is_tested_without_a_window() {
    let sizes = [Size::new(80.0, 20.0), Size::new(60.0, 30.0)];
    // ANCHOR: layout_of
    let places = layout_of(Stack, &sizes, Constraints::loose(Size::new(200.0, 200.0)));
    assert_eq!(places[1], Some(Rect::new(Point::new(0.0, 20.0), sizes[1])));
    // ANCHOR_END: layout_of
}

#[test]
fn a_test_moves_the_clock_by_itself() {
    // ANCHOR: advanced
    let mut app = TestApp::new(app());
    let before = advanced();
    app.advance(Duration::from_secs(90));
    assert_eq!(Duration::from_nanos(advanced() - before), Duration::from_secs(90));
    // ANCHOR_END: advanced
}

// ANCHOR: MachineApp
#[dukui::test(machine)]
fn a_chore_is_added_on_a_machine(app: &mut MachineApp) {
    app.click(Role::Button, "Add");
    app.expect(Role::Label, "Chore 1");
}
// ANCHOR_END: MachineApp
