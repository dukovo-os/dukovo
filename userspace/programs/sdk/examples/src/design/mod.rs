// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The right and the wrong of the design pages: each file makes one page's pair, the same
//! window with the one thing that is wrong.

mod accessibility;
mod commands;
mod empty;
mod errors;
mod icons;
mod keys;
mod layout;
mod lists;
mod notifications;
mod permission;
mod questions;
mod settings;
mod windows;
mod words;

use dukui::testing::TestApp;

#[test]
fn every_right_picture_passes_the_accessibility_check() {
    let pictures = [
        accessibility::accessibility_right,
        commands::commands_right,
        empty::empty_right,
        errors::errors_right,
        icons::icons_right,
        keys::keys_right,
        layout::layout_right,
        lists::lists_right,
        notifications::notifications_right,
        permission::permission_right,
        questions::questions_right,
        questions::undo_right,
        settings::settings_right,
        windows::windows_right,
        words::words_right,
    ];
    for picture in pictures {
        TestApp::new(picture()).check_accessibility();
    }
}
