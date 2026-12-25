use dukui::access::Role;
use dukui::image::{Alpha, ImageKind};
use dukui::testing::{TestApp, TestFile, TestFolder};

use super::*;

/// A PNG file of a red picture, 40 by 30, in `folder`.
fn red_picture(folder: &TestFolder) -> TestFile {
    let pixels = [255, 0, 0, 255].repeat(40 * 30);
    let image = Image::new(40, 30, pixels, Alpha::Straight).unwrap();
    folder.file("red.png", image.encode(ImageKind::Png).unwrap())
}

/// Chooses `path` in the chooser that Open opens.
fn open(app: &mut TestApp, path: &std::path::Path) {
    app.click(Role::Button, "Open");
    app.answer_file_chooser([path]);
    app.settle();
}

#[test]
fn a_chosen_picture_is_shown_and_zoomed_between_its_limits() {
    let mut app = TestApp::new(pictures());
    let folder = app.test_folder();
    assert!(!app.find(Role::Button, "Zoom in").is_enabled());
    open(&mut app, red_picture(&folder).path());
    app.expect(Role::Image, "red.png");
    app.expect(Role::Label, "100%");
    app.click(Role::Button, "Zoom in");
    app.expect(Role::Label, "150%");
    for _ in 0..3 {
        app.click(Role::Button, "Zoom in");
    }
    app.expect(Role::Label, "400%");
    assert!(!app.find(Role::Button, "Zoom in").is_enabled());
    app.click(Role::Button, "Actual size");
    app.expect(Role::Label, "100%");
}

#[test]
fn a_file_that_is_no_picture_says_why_and_keeps_the_one_shown() {
    let mut app = TestApp::new(pictures());
    let folder = app.test_folder();
    open(&mut app, red_picture(&folder).path());
    let text = folder.file("notes.png", "not a picture at all");
    open(&mut app, text.path());
    app.expect(Role::Image, "red.png");
    app.expect(
        Role::Alert,
        "The file is not a picture in a format this system reads.",
    );
}

#[test]
fn a_picture_opened_with_the_app_gets_a_window() {
    let mut app = TestApp::new(pictures());
    let folder = app.test_folder();
    app.open_files([&red_picture(&folder)]);
    app.settle();
    app.expect(Role::Image, "red.png");
}

#[test]
fn a_recording_brings_the_picture_and_its_zoom_back() {
    let mut app = TestApp::new(pictures());
    let folder = app.test_folder();
    open(&mut app, red_picture(&folder).path());
    app.click(Role::Button, "Zoom in");
    let recording = app.recording();
    drop(app);
    let mut app = TestApp::new(pictures());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    app.expect(Role::Image, "red.png");
    app.expect(Role::Label, "150%");
}
