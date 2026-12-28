// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Documents, with apps of the test's and a docd that it plays.

use std::os::fd::AsFd as _;
use std::os::unix::net::UnixListener;

use file_work::plan::Moment;
use file_work::versions::{AppUse, Draft, Drafted, VersionsUse};

use super::storage::Docd;
use super::*;

const MARKDOWN: &str = "org.dukovo.markdown";
const PAINT: &str = "org.dukovo.paint";
const EDITOR: &str = "org.dukovo.editor";

/// The test's day, in seconds since 1970.
const TODAY: i64 = 1_797_076_800;

/// The apps of drawing 26, as bundled lists them.
fn apps() -> String {
    let line = |(id, name): (&str, &str)| {
        format!(
            "launcher\t{id}/main\tme\tlisted\twindow\tcurrent\t1.0\tExample\t{name}.svg\t{name}\tWrites\n"
        )
    };
    let apps = [(MARKDOWN, "Markdown"), (PAINT, "Paint"), (EDITOR, "Text editor")];
    apps.map(line).concat() + "end\n"
}

/// An icon as a bundle has one.
const ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">
<rect x="1" y="1" width="14" height="14" rx="3" fill="#f5a623"/>
<path d="M4 8h8M8 4v8" stroke="#202020" stroke-width="2"/></svg>"##;

/// bundled, which has the apps of the drawing, each with [`ICON`].
fn bundled(folder: &Folder) {
    let at = folder.files().bundled;
    let file = at.with_file_name("icon.svg");
    fs::write(&file, ICON).unwrap();
    let socket = UnixListener::bind(at).unwrap();
    std::thread::spawn(move || {
        for stream in socket.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut asked = [0; 256];
            let Ok(read) = stream.read(&mut asked) else { continue };
            let _ = if asked[..read].starts_with(b"launcher-icon\t") {
                let icon = fs::File::open(&file).unwrap();
                sysapi::net::send_with_fds(&stream, b"ok \n", &[icon.as_fd()])
            } else {
                stream.write_all(apps().as_bytes())
            };
        }
    });
}

fn drafted(app: &str, title: &str, detail: &str, days_ago: i64) -> Drafted {
    let draft = Draft {
        id: title.into(),
        title: title.into(),
        detail: detail.into(),
        changed: Moment(TODAY - days_ago * 86_400, 0),
    };
    Drafted { app: app.into(), key: "k".into(), draft }
}

fn on_page(personal: &str) -> (Stage, Docd) {
    let folder = Folder::with("", "");
    bundled(&folder);
    let file = folder.files().documents.1;
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, personal).unwrap();
    let docd = Docd::listen(&folder.files().computer.docd, Vec::new());
    let takes = |app: &str, megabytes: u64, count| AppUse {
        app: app.into(),
        bytes: megabytes * 1_000_000,
        count,
    };
    docd.has().room = VersionsUse {
        apps: vec![takes(MARKDOWN, 208, 340), takes(PAINT, 96, 12), takes(EDITOR, 8, 1)],
        bytes: 312_000_000,
        most: 25_000_000_000,
    };
    docd.has().drafts = vec![
        drafted(MARKDOWN, "“Things to ask the ferry company”", "46 words", 0),
        drafted(PAINT, "Untitled", "", 12),
    ];
    let mut stage = Stage::opened(folder);
    stage.go("Documents");
    stage.app.settle();
    (stage, docd)
}

#[test]
fn documents_as_the_drawing_has_them() {
    let (mut stage, _docd) = on_page("{}");
    stage.app.snapshot("documents");
    stage.app.check_accessibility();
}

#[test]
fn how_documents_are_saved_is_chosen() {
    let (mut stage, _docd) = on_page("{}");
    let leaving = "Also when I go to another window";
    let tick = stage.app.find(Role::CheckBox, leaving);
    assert_eq!(tick.reason(), "They save by themselves");
    stage.app.click(Role::RadioButton, "When I press Save");
    stage.app.settle();
    stage.app.click(Role::CheckBox, leaving);
    stage.app.settle();
    let has = |stage: &Stage, key| stage.folder.has(Key::Documents(key));
    assert_eq!(has(&stage, "saving.how"), Some(json!("when-asked")));
    assert_eq!(has(&stage, "saving.when_leaving"), Some(json!(true)));
    // Without new versions there is no room to choose for them.
    stage.app.click(Role::ComboBox, "Keep earlier versions");
    stage.app.click(Role::ListItem, "No new ones");
    stage.app.settle();
    assert_eq!(has(&stage, "versions.keep"), Some(json!(false)));
    let room = stage.app.find(Role::Slider, "Room, at the most");
    assert_eq!(room.reason(), "No new versions are kept");
    stage.app.click(Role::Link, "Put this page back as it was built");
    stage.app.settle();
    assert_eq!((has(&stage, "saving.how"), has(&stage, "versions.keep")), (None, None));
}

#[test]
fn the_paper_is_the_country_s_until_one_is_chosen() {
    let (mut stage, _docd) = on_page("{}");
    let paper = |stage: &mut Stage, name| stage.app.find(Role::RadioButton, name).is_checked();
    assert!(paper(&mut stage, "Letter"));
    // It is below what the window shows.
    stage.search("paper size");
    assert_eq!(stage.focused(), "Letter");
    stage.app.press("Right");
    stage.app.settle();
    assert!(paper(&mut stage, "A4"));
    assert_eq!(stage.folder.has(Key::Documents("paper")), Some(json!("a4")));
}

#[test]
fn the_versions_of_an_app_go_after_a_question() {
    let (mut stage, docd) = on_page("{}");
    stage.app.expect(Role::Label, "312 MB, and 25 GB at the most for each app");
    stage.app.click(Role::Button, "Clear the earlier versions of Paint");
    stage.app.settle();
    let note = "12 versions, 96 MB, go for good. The documents stay as they are.";
    stage.app.expect(Role::Label, note);
    stage.app.click(Role::Button, "Leave them");
    stage.app.settle();
    assert_eq!(docd.has().room.apps.len(), 3);
    stage.app.click(Role::Button, "Clear the earlier versions of Paint");
    stage.app.settle();
    // Enter presses the button that deletes nothing.
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(docd.has().room.apps.len(), 3);
    stage.app.click(Role::Button, "Clear the earlier versions of Paint");
    stage.app.settle();
    stage.app.click(Role::Button, "Clear");
    stage.app.settle();
    assert_eq!(docd.has().room.apps.len(), 2);
    stage.app.expect(Role::Label, "216 MB, and 25 GB at the most for each app");
    stage.app.expect_none(Role::Button, "Clear the earlier versions of Paint");
}

#[test]
fn versions_that_nobody_knows_the_app_of_have_a_row_and_can_go() {
    let (mut stage, docd) = on_page("{}");
    let found = AppUse { app: String::new(), bytes: 4_000_000, count: 2 };
    docd.has().room.apps.push(found);
    stage.app.advance(Duration::from_secs(5));
    stage.app.settle();
    stage.app.expect(Role::Label, "Unknown app");
    stage.app.click(Role::Button, "Clear the earlier versions of an unknown app");
    stage.app.settle();
    stage.app.expect(Role::Heading, "Clear the earlier versions of an unknown app?");
    stage.app.click(Role::Button, "Clear");
    stage.app.settle();
    assert_eq!(docd.has().room.apps.len(), 3);
    stage.app.expect_none(Role::Label, "Unknown app");
}

#[test]
fn what_was_never_saved_is_deleted_after_a_question() {
    let (mut stage, docd) = on_page("{}");
    stage.app.resize(1040, 1100);
    stage.app.expect(Role::Label, "Markdown, today, 46 words");
    stage.app.click(Role::Button, "Delete Untitled");
    stage.app.settle();
    stage.app.click(Role::Button, "Keep it");
    stage.app.settle();
    assert_eq!(docd.has().drafts.len(), 2);
    stage.app.click(Role::Button, "Delete Untitled");
    stage.app.settle();
    // Enter presses the button that deletes nothing.
    stage.app.press("Enter");
    stage.app.settle();
    assert_eq!(docd.has().drafts.len(), 2);
    stage.app.click(Role::Button, "Delete Untitled");
    stage.app.settle();
    // It was saved in the app meanwhile: nothing is left to ask.
    docd.has().drafts.pop();
    stage.app.advance(Duration::from_secs(5));
    stage.app.settle();
    stage.app.expect_none(Role::Button, "Keep it");
    stage.app.click(Role::Button, "Delete “Things to ask the ferry company”");
    stage.app.settle();
    stage.app.click(Role::Button, "Delete");
    stage.app.settle();
    assert!(docd.has().drafts.is_empty());
    let none = "What you write and do not save is listed here until you save or delete it.";
    stage.app.expect(Role::Label, none);
}

#[test]
fn an_app_that_is_gone_opens_nothing() {
    let (mut stage, docd) = on_page("{}");
    docd.has().drafts = vec![drafted("org.example.gone", "Untitled", "", 1)];
    stage.app.advance(Duration::from_secs(5));
    stage.app.settle();
    stage.app.expect(Role::Label, "org.example.gone, yesterday");
    let open = stage.app.find(Role::Button, "Open Untitled");
    assert_eq!(open.reason(), "The app is not on this computer any more");
}
