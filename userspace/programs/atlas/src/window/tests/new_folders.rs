// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The word "new" on a folder that came to the home.

use super::*;

#[test]
fn a_folder_that_came_to_the_home_is_marked_until_somebody_goes_to_it() {
    let home = home();
    let mut app = atlas(&home, "");
    wait_for(&mut app, "no folder", |app| app.has(Role::TreeItem, "Music"));
    assert_eq!(app.find(Role::TreeItem, "Music").description(), "");
    home.folder("code");
    wait_for(&mut app, "it does not show", |app| app.has(Role::TreeItem, "code"));
    app.check_accessibility();
    assert_eq!(app.find(Role::TreeItem, "code").description(), "new");
    app.find(Role::TreeItem, "code").snapshot("folder-new");
    app.click(Role::TreeItem, "code");
    wait_for(&mut app, "it stays where it was", |app| title(app) == "code");
    assert_eq!(app.find(Role::TreeItem, "code").description(), "");
}
