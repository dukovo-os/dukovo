// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app driven as a person and the screen reader drive it.

use dukui::access::Role;
use dukui::testing::{
    Announcement, Found, FrameTimes, KeyboardLayout, Modifiers, Moving, MovingKind,
    PendingAuthentication, PostedNotification, ScanStop, ShownNote, TestApp, TestWindow, budget,
};

use super::chores::Chores;

fn app() -> TestApp {
    TestApp::showing(Chores::default())
}

#[test]
fn an_element_is_read_as_the_screen_reader_reads_it() {
    let mut app = app();
    // ANCHOR: Found
    let add: Found<'_> = app.find(Role::Button, "Add");
    assert!(add.is_enabled());
    // ANCHOR_END: Found
    // ANCHOR: Moving
    // ANCHOR: MovingKind
    let motion: Option<Moving> = app.find(Role::Button, "Add").motion();
    assert!(motion.is_none_or(|moving| moving.kind == MovingKind::Opacity));
    // ANCHOR_END: MovingKind
    // ANCHOR_END: Moving
}

#[test]
fn a_window_is_asked_about_itself() {
    let mut app = app();
    // ANCHOR: TestWindow
    let window: TestWindow<'_> = app.window(0);
    assert!(window.is_open() && !window.is_edited());
    // ANCHOR_END: TestWindow
}

#[test]
fn keys_and_clicks_go_in_as_the_person_s() {
    let mut app = app();
    // ANCHOR: KeyboardLayout
    app.set_layout(KeyboardLayout::French);
    // ANCHOR_END: KeyboardLayout
    // ANCHOR: Modifiers
    app.click_with(Role::Button, "Add", Modifiers::CTRL | Modifiers::SHIFT);
    // ANCHOR_END: Modifiers
}

#[test]
fn a_new_chore_is_said_and_reached_by_a_switch() {
    let mut app = app();
    app.click(Role::Button, "Add");
    // ANCHOR: Announcement
    let said: Vec<Announcement> = app.announcements();
    assert_eq!(said.last().map(|said| said.text.as_str()), Some("Chore added"));
    // ANCHOR_END: Announcement
    // ANCHOR: ScanStop
    let stops: Vec<ScanStop> = app.scan_order();
    assert!(stops.iter().any(|stop| !stop.group && stop.name == "Add"));
    // ANCHOR_END: ScanStop
}

#[test]
fn clearing_the_list_is_noted() {
    let mut app = app();
    app.click(Role::Button, "Clear");
    // ANCHOR: ShownNote
    let note: Option<ShownNote> = app.note();
    assert_eq!(note.map(|note| note.text), Some("The list is empty".to_owned()));
    // ANCHOR_END: ShownNote
}

#[test]
fn a_reminder_is_posted() {
    let mut app = app();
    app.click(Role::Button, "Remind");
    // ANCHOR: PostedNotification
    let posted: Vec<PostedNotification> = app.notifications();
    assert_eq!(posted[0].title(), "Chores are waiting");
    // ANCHOR_END: PostedNotification
}

#[test]
fn a_sign_in_waits_for_the_person() {
    let mut app = app();
    app.click(Role::Button, "Sign in");
    // ANCHOR: PendingAuthentication
    let waiting: Option<PendingAuthentication> = app.pending_authentication();
    assert_eq!(waiting.map(|asked| asked.is_private()), Some(false));
    app.answer_authenticate(Ok("org.example.app:/signed-in?code=4"));
    // ANCHOR_END: PendingAuthentication
}

#[test]
fn adding_a_chore_is_quick_to_build() {
    let mut app = app();
    // ANCHOR: FrameTimes
    // ANCHOR: FRAME_P99_60HZ
    // ANCHOR: FRAME_P99_120HZ
    let frames: FrameTimes = app.frame_times(|app| app.click(Role::Button, "Add"));
    assert!(frames.count() > 0);
    assert!(budget::FRAME_P99_120HZ < budget::FRAME_P99_60HZ);
    // ANCHOR_END: FRAME_P99_120HZ
    // ANCHOR_END: FRAME_P99_60HZ
    // ANCHOR_END: FrameTimes
}

#[test]
fn the_budgets_of_a_typist_and_a_resize_are_named() {
    // ANCHOR: TYPING_MEDIAN
    // ANCHOR: TYPING_P99
    // ANCHOR: RESIZE_P99
    let limits = [budget::TYPING_MEDIAN, budget::TYPING_P99, budget::RESIZE_P99];
    // ANCHOR_END: RESIZE_P99
    // ANCHOR_END: TYPING_P99
    // ANCHOR_END: TYPING_MEDIAN
    assert!(limits.is_sorted());
}
