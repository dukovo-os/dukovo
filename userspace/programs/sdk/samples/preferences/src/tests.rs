use dukui::access::Role;
use dukui::testing::TestApp;

use super::*;
use prefs::Prefs;

#[test]
fn glasses_are_counted_up_to_a_goal_and_started_again() {
    let mut app = TestApp::new(water());
    app.expect(Role::Heading, "0 of 8 glasses");
    assert!(!app.find(Role::Button, "Start again").is_enabled());
    for _ in 0..8 {
        app.click(Role::Button, "Add a glass");
    }
    app.expect(Role::Heading, "8 of 8 glasses");
    app.expect(Role::Status, "You reached the day's goal.");
    app.click(Role::Button, "Start again");
    app.expect(Role::Heading, "0 of 8 glasses");
}

#[test]
fn the_preferences_window_changes_the_goal_and_is_kept() {
    let mut app = TestApp::new(water());
    app.press("Ctrl+,");
    assert_eq!(app.windows(), 2);
    // What follows is done in the Preferences window.
    let _ = app.window(1);
    app.click(Role::CheckBox, "Show a progress bar");
    app.click(Role::SpinButton, "Glasses in a day");
    app.press("Up");
    let kept = app.stored::<Prefs>();
    assert_eq!((kept.goal, kept.show_bar), (9, false));
    let _ = app.window(0);
    app.expect(Role::Heading, "0 of 9 glasses");
    let _ = app.window(1);
    app.click(Role::Button, "Use the usual");
    let kept = app.stored::<Prefs>();
    assert_eq!((kept.goal, kept.show_bar), (8, true));
}

#[test]
fn a_recording_brings_both_windows_back() {
    let mut app = TestApp::new(water());
    app.click(Role::Button, "Add a glass");
    app.press("Ctrl+,");
    let _ = app.window(1);
    app.click(Role::SpinButton, "Glasses in a day");
    app.press("Up");
    let recording = app.recording();
    drop(app);
    let mut app = TestApp::new(water());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    assert_eq!(app.windows(), 2);
    let _ = app.window(0);
    app.expect(Role::Heading, "1 of 9 glasses");
}
