// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The file and folder choosers as a person meets them, in a folder of the
//! test's own, and what an app hears from them.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use super::{DialogKind, Modifiers, TestApp, TestFolder, Variants};
use crate::access::Role;
use crate::style::Scheme;
use crate::window_tree::env::Direction;
use crate::{
    App, Attributes, Commands, Component, Cx, Element, FileKind, FileRef, FileRequest,
    FolderRequest, Origin, Text, button, col, text,
};

thread_local! {
    /// What each chooser answered, as the names chosen.
    static ANSWERS: RefCell<Vec<Option<Vec<PathBuf>>>> = const { RefCell::new(Vec::new()) };
}

fn answers() -> Vec<Option<Vec<PathBuf>>> {
    ANSWERS.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Open,
    OpenMany,
    OpenText,
    OpenDrawing,
    Note,
    Save,
    Folder,
    Twice,
    Answered(Option<Vec<FileRef>>),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Open => "editor.open",
            Cmd::OpenMany => "editor.open-many",
            Cmd::OpenText => "editor.open-text",
            Cmd::OpenDrawing => "editor.open-drawing",
            Cmd::Note => "editor.note",
            Cmd::Save => "editor.save",
            Cmd::Folder => "editor.folder",
            Cmd::Twice => "editor.twice",
            Cmd::Answered(_) => "editor.answered",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Answered(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(match self {
            Cmd::Open => "Open one",
            Cmd::OpenMany => "Open many",
            Cmd::OpenText => "Open text",
            Cmd::OpenDrawing => "Open drawing",
            Cmd::Note => "Note",
            Cmd::Save => "Save it",
            Cmd::Folder => "Pick folder",
            Cmd::Twice => "Twice",
            Cmd::Answered(_) => "Answered",
        }))
    }
}

#[derive(Default)]
struct Editor {
    notes: u32,
}

impl Component for Editor {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![
            text(Text::verbatim("Editor")),
            button(Cmd::Open),
            button(Cmd::OpenMany),
            button(Cmd::OpenText),
            button(Cmd::OpenDrawing),
            button(Cmd::Save),
            button(Cmd::Folder),
            button(Cmd::Twice),
        ]
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Editor>) {
        match command {
            Cmd::Open => cx.choose_file(FileRequest::open(), |file| {
                Cmd::Answered(file.map(|file| vec![file]))
            }),
            Cmd::OpenMany => cx.choose_file(FileRequest::open().multiple(), Cmd::Answered),
            Cmd::OpenText => cx.choose_file(
                FileRequest::open().kinds([FileKind::Markdown, FileKind::Png]),
                |file| Cmd::Answered(file.map(|file| vec![file])),
            ),
            Cmd::OpenDrawing => cx.choose_file(
                FileRequest::open().kinds([FileKind::named("org.example.drawing")]),
                |file| Cmd::Answered(file.map(|file| vec![file])),
            ),
            Cmd::Note => self.notes += 1,
            Cmd::Save => cx.save_file(FileRequest::save("note.txt"), |file| {
                Cmd::Answered(file.map(|file| vec![file]))
            }),
            Cmd::Folder => cx.choose_folder(FolderRequest::new(), |folder| {
                Cmd::Answered(folder.map(|folder| vec![folder]))
            }),
            Cmd::Twice => {
                cx.choose_file(FileRequest::open().multiple(), Cmd::Answered);
                cx.choose_file(FileRequest::open().multiple(), Cmd::Answered);
            }
            Cmd::Answered(files) => ANSWERS.with_borrow_mut(|answers| {
                answers.push(files.map(|files| files.iter().map(FileRef::path).collect()));
            }),
        }
    }
}

/// The app in a home folder with a folder, two files and a hidden one.
fn editor() -> (TestApp, TestFolder) {
    ANSWERS.with_borrow_mut(Vec::clear);
    let mut app = TestApp::new(App::new("org.example.editor").window(Editor::default));
    let home = app.test_folder();
    home.file("Documents/inside.md", "in");
    home.file("alpha.md", "a");
    home.file("beta.png", "bb");
    home.file("gamma.txt", "ccc");
    home.file(".secret", "s");
    app.set_home(home.path());
    (app, home)
}

fn open(app: &mut TestApp, button: &str) {
    app.click(Role::Button, button);
    app.settle();
}

/// The names of the rows of the chooser's list, in order.
fn rows(app: &mut TestApp) -> Vec<String> {
    let mut rows = app.find(Role::Table, "Files").items();
    // The first is the headers' row.
    rows.remove(0);
    rows
}

#[test]
fn a_double_click_on_a_file_chooses_it() {
    let (mut app, home) = editor();
    open(&mut app, "Open one");
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    app.double_click(Role::Row, "alpha.md");
    app.settle();
    assert_eq!(answers(), [Some(vec![home.path().join("alpha.md")])]);
    assert_eq!(app.open_dialog(), None);
}

#[test]
fn the_dialog_lists_folders_first_and_hides_hidden_files_until_ctrl_h() {
    let (mut app, _home) = editor();
    open(&mut app, "Open one");
    assert_eq!(rows(&mut app), ["Documents", "alpha.md", "beta.png", "gamma.txt"]);
    app.press("Ctrl+H");
    app.settle();
    assert!(rows(&mut app).contains(&".secret".to_owned()));
}

#[test]
fn the_keyboard_alone_opens_a_folder_goes_up_and_chooses() {
    let (mut app, home) = editor();
    open(&mut app, "Open one");
    // The first row is the folder.
    app.press("Down");
    app.press("Up");
    app.press("Enter");
    app.settle();
    assert_eq!(rows(&mut app), ["inside.md"]);
    app.press("Backspace");
    app.settle();
    assert_eq!(rows(&mut app)[1], "alpha.md");
    app.type_text("gam");
    app.press("Enter");
    app.settle();
    assert_eq!(answers(), [Some(vec![home.path().join("gamma.txt")])]);
}

#[test]
#[cfg(feature = "preview")]
fn a_preview_s_chooser_shows_nothing_outside_of_its_home() {
    let (mut app, home) = editor();
    let kept = home.path().join("Documents");
    app.engine_mut().host.runtime_mut().keep_choosers_within(kept.clone());
    open(&mut app, "Open one");
    assert_eq!(rows(&mut app), ["inside.md"]);
    app.press("Backspace");
    app.settle();
    assert_eq!(rows(&mut app), ["inside.md"], "there is nothing above it");
    app.press("Ctrl+L");
    app.type_text(home.path().to_str().unwrap());
    app.press("Enter");
    app.settle();
    assert_eq!(rows(&mut app), ["inside.md"], "nor by its path");
    app.double_click(Role::Row, "inside.md");
    app.settle();
    assert_eq!(answers(), [Some(vec![kept.join("inside.md")])]);
}

#[test]
#[cfg(feature = "preview")]
fn the_inspector_of_a_preview_saves_among_the_developer_s_own_files() {
    let (mut app, home) = editor();
    let runtime = app.engine_mut().host.runtime_mut();
    runtime.keep_choosers_within(home.path().join("Documents"));
    runtime.open_developer_s_choosers_in(home.path().to_path_buf());
    open(&mut app, "Open one");
    app.press("Escape");
    app.press("Ctrl+Shift+I");
    let _ = app.window(1);
    app.click(Role::Tab, "Commands");
    app.advance(std::time::Duration::from_secs(1));
    app.click(Role::Button, "Save…");
    app.settle();
    assert_eq!(rows(&mut app)[1], "alpha.md");
    app.press("Enter");
    app.settle();
    assert!(home.path().join("recording.jsonl").is_file());
    // Where the developer saved is nothing to the app.
    let _ = app.window(0);
    open(&mut app, "Open one");
    assert_eq!(rows(&mut app), ["inside.md"]);
}

#[test]
fn escape_cancels_and_the_app_hears_none() {
    let (mut app, _home) = editor();
    open(&mut app, "Open one");
    app.press("Escape");
    app.settle();
    assert_eq!(answers(), [None]);
    assert_eq!(app.open_dialog(), None);
}

#[test]
fn several_files_are_chosen_together() {
    let (mut app, home) = editor();
    open(&mut app, "Open many");
    app.click(Role::Row, "alpha.md");
    app.click_with(Role::Row, "gamma.txt", Modifiers::CTRL);
    open(&mut app, "Open");
    assert_eq!(
        answers(),
        [Some(vec![home.path().join("alpha.md"), home.path().join("gamma.txt")])]
    );
}

#[test]
fn a_request_with_kinds_shows_only_those_files_and_every_folder() {
    let (mut app, _home) = editor();
    open(&mut app, "Open text");
    assert_eq!(rows(&mut app), ["Documents", "alpha.md", "beta.png"]);
}

#[test]
fn saving_names_a_file_that_the_apps_own_write_makes() {
    let (mut app, home) = editor();
    open(&mut app, "Save it");
    open(&mut app, "Save");
    let path = home.path().join("note.txt");
    assert_eq!(answers(), [Some(vec![path.clone()])]);
    assert!(!path.exists(), "the chooser makes no file");
}

#[test]
fn saving_over_a_file_asks_first_and_enter_does_not_replace() {
    let (mut app, home) = editor();
    home.file("note.txt", "old");
    open(&mut app, "Save it");
    open(&mut app, "Save");
    app.find_containing(Role::Label, "is already here");
    app.press("Enter");
    app.settle();
    assert_eq!(answers(), []);
    app.expect_none(Role::Button, "Replace");
    open(&mut app, "Save");
    open(&mut app, "Replace");
    assert_eq!(answers(), [Some(vec![home.path().join("note.txt")])]);
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "/proc/self, which refuses root too, is Linux's")]
fn a_folder_that_refuses_a_save_says_so_and_the_dialog_stays() {
    let (mut app, _home) = editor();
    open(&mut app, "Save it");
    app.press("Ctrl+L");
    app.settle();
    app.press("Ctrl+A");
    app.type_text("/proc/self");
    app.press("Enter");
    app.settle();
    open(&mut app, "Save");
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    assert_eq!(answers(), []);
    let said = app.announcements();
    let last = said.last().map(|said| said.text.as_str());
    // /proc answers a new file with "not found", which is what the person reads.
    assert_eq!(last, Some("The file was not found."), "{said:?}");
}

#[test]
fn a_folder_that_cannot_be_read_says_why_in_place_of_the_list() {
    let (mut app, _home) = editor();
    open(&mut app, "Open one");
    app.press("Ctrl+L");
    app.settle();
    app.press("Ctrl+A");
    app.type_text("nowhere");
    app.press("Enter");
    app.settle();
    app.expect_none(Role::Table, "Files");
    app.find(Role::Label, "The file was not found.");
}

#[test]
fn a_new_folder_is_made_and_opened_and_choose_gives_it() {
    let (mut app, home) = editor();
    open(&mut app, "Pick folder");
    assert_eq!(app.open_dialog(), Some(DialogKind::FolderChooser));
    open(&mut app, "New Folder");
    app.type_text("Trip");
    app.press("Enter");
    app.settle();
    assert!(home.path().join("Trip").is_dir());
    open(&mut app, "Choose");
    assert_eq!(answers(), [Some(vec![home.path().join("Trip")])]);
}

#[test]
fn the_next_chooser_opens_where_the_last_one_chose() {
    let (mut app, _home) = editor();
    open(&mut app, "Open one");
    app.double_click(Role::Row, "Documents");
    app.settle();
    app.double_click(Role::Row, "inside.md");
    app.settle();
    open(&mut app, "Open one");
    assert_eq!(rows(&mut app), ["inside.md"]);
}

#[test]
fn a_second_chooser_of_a_window_is_answered_none_at_once() {
    let (mut app, _home) = editor();
    open(&mut app, "Twice");
    assert_eq!(answers(), [None]);
    app.cancel_file_chooser();
    assert_eq!(answers(), [None, None]);
}

#[test]
fn a_client_never_opens_a_chooser() {
    let (mut app, _home) = editor();
    app.send_as(Cmd::Open, Origin::client("Terminal"));
    app.settle();
    assert_eq!(app.open_dialog(), None);
    assert_eq!(answers(), [None]);
}

#[test]
fn the_answer_goes_on_in_the_app_s_own_chain_and_begins_one_for_the_person() {
    let (mut app, home) = editor();
    for origin in [Origin::App, Origin::Person] {
        app.send_as(Cmd::Open, origin.clone());
        app.answer_file_chooser([home.path().join("beta.png")]);
        let chain = app.last_chain().expect("the chain of the answer");
        assert_eq!(chain.origin, origin);
        let begins = chain.first == Commands::id(&Cmd::Answered(None));
        assert_eq!(begins, origin.is_person(), "{:?}", chain.first);
    }
    assert_eq!(answers().len(), 2);
}

#[test]
fn a_test_answers_the_chooser_without_the_dialog() {
    let (mut app, home) = editor();
    open(&mut app, "Open many");
    app.answer_file_chooser([home.path().join("beta.png")]);
    assert_eq!(answers(), [Some(vec![home.path().join("beta.png")])]);
    open(&mut app, "Open many");
    app.answer_file_chooser::<PathBuf>([]);
    assert_eq!(answers()[1], None);
}

#[test]
fn the_screen_reader_meets_a_named_dialog_with_its_list_places_and_buttons() {
    let (mut app, _home) = editor();
    open(&mut app, "Open one");
    app.find(Role::Dialog, "Open a file");
    app.find(Role::Table, "Files");
    app.find(Role::Tree, "Places");
    app.find(Role::Button, "Up");
    app.find(Role::Button, "Open");
    app.find(Role::Button, "Cancel");
}

#[test]
fn typed_names_keep_the_caret_at_their_end() {
    let (mut app, home) = editor();
    open(&mut app, "Save it");
    app.press("Ctrl+A");
    app.type_text("draft.md");
    open(&mut app, "Save");
    assert_eq!(answers(), [Some(vec![home.path().join("draft.md")])]);
}

#[test]
fn golden_chooser_in_light_and_dark() {
    let (mut app, _home) = editor();
    app.resize(700, 520);
    open(&mut app, "Open one");
    let look = |scheme| Variants::one(scheme, 100, Direction::LeftToRight);
    app.snapshot_in("chooser", look(Scheme::Light));
    app.snapshot_in("chooser", look(Scheme::Dark));
}

#[test]
fn alt_up_goes_to_the_folder_above() {
    let (mut app, _home) = editor();
    open(&mut app, "Open one");
    app.double_click(Role::Row, "Documents");
    app.settle();
    app.press("Alt+Up");
    app.settle();
    assert_eq!(rows(&mut app), ["Documents", "alpha.md", "beta.png", "gamma.txt"]);
}

#[test]
fn a_click_on_the_size_header_sorts_by_size_with_folders_still_first() {
    let (mut app, home) = editor();
    home.file("0-large.bin", [0; 64]);
    open(&mut app, "Open one");
    app.click(Role::ColumnHeader, "Size");
    app.settle();
    assert_eq!(rows(&mut app), ["Documents", "alpha.md", "beta.png", "gamma.txt", "0-large.bin"]);
}

#[test]
fn a_folder_of_many_files_is_listed_whole_and_in_order() {
    let (mut app, home) = editor();
    for at in 0..5000 {
        home.file(&format!("Documents/file-{at:05}"), "");
    }
    open(&mut app, "Open one");
    app.double_click(Role::Row, "Documents");
    app.settle();
    app.press("End");
    app.press("Enter");
    app.settle();
    assert_eq!(answers(), [Some(vec![home.path().join("Documents/inside.md")])]);
}

/// Chooses the last entry of the file type filter.
fn filter_last(app: &mut TestApp) {
    app.click(Role::ComboBox, "File type");
    app.press("End");
    app.press("Enter");
    app.settle();
}

/// Types `path` into the field Ctrl+L opens, and goes there.
fn go_to(app: &mut TestApp, path: &str) {
    app.press("Ctrl+L");
    app.settle();
    app.press("Ctrl+A");
    app.type_text(path);
    app.press("Enter");
    app.settle();
}

#[test]
fn links_that_lead_out_of_the_folder_show_as_what_they_lead_to() {
    let (mut app, home) = editor();
    let outside = app.test_folder();
    outside.file("Projects/plan.md", "plan");
    outside.file("large.md", [0; 64]);
    symlink(outside.path().join("Projects"), home.path().join("Projects")).unwrap();
    symlink(outside.path().join("large.md"), home.path().join("large.md")).unwrap();
    open(&mut app, "Open text");
    assert_eq!(rows(&mut app), ["Documents", "Projects", "alpha.md", "beta.png", "large.md"]);
    app.find(Role::Cell, "64 bytes");
    app.double_click(Role::Row, "Projects");
    app.settle();
    assert_eq!(rows(&mut app), ["plan.md"]);
}

#[test]
fn going_elsewhere_drops_the_question_about_replacing() {
    let (mut app, home) = editor();
    // The folder above is the test's own too: above that one is a folder
    // that every program shares, which may hold any number of files.
    app.set_home(home.path().join("Documents"));
    home.file("Documents/note.txt", "old");
    open(&mut app, "Save it");
    open(&mut app, "Save");
    app.find_containing(Role::Label, "is already here");
    app.press("Alt+Up");
    app.settle();
    app.expect_none(Role::Button, "Replace");
    app.find(Role::Button, "Save");
}

#[test]
fn opening_offers_all_files_and_starts_there_for_an_unknown_kind() {
    let (mut app, _home) = editor();
    open(&mut app, "Open text");
    filter_last(&mut app);
    assert_eq!(rows(&mut app), ["Documents", "alpha.md", "beta.png", "gamma.txt"]);
    app.press("Escape");
    app.settle();
    open(&mut app, "Open drawing");
    assert_eq!(rows(&mut app), ["Documents", "alpha.md", "beta.png", "gamma.txt"]);
}

#[test]
fn a_folder_with_no_file_of_the_kind_does_not_say_it_is_empty() {
    let (mut app, home) = editor();
    home.file("Code/main.rs", "");
    open(&mut app, "Open text");
    app.double_click(Role::Row, "Code");
    app.settle();
    app.find(Role::Label, "No files of this type here.");
}

#[test]
fn open_and_save_with_nothing_to_act_on_say_why() {
    let (mut app, _home) = editor();
    open(&mut app, "Open one");
    open(&mut app, "Open");
    app.find(Role::Label, "Choose a file first.");
    let said = app.announcements();
    assert_eq!(said.last().map(|said| said.text.as_str()), Some("Choose a file first."));
    app.press("Escape");
    app.settle();
    open(&mut app, "Save it");
    app.press("Ctrl+A");
    app.press("Delete");
    open(&mut app, "Save");
    let said = app.announcements();
    assert!(said.last().is_some_and(|said| said.text.starts_with("A name cannot be")), "{said:?}");
}

#[test]
fn a_typed_path_of_a_file_selects_it_in_its_folder() {
    let (mut app, home) = editor();
    open(&mut app, "Open one");
    go_to(&mut app, "Documents/../Documents/./inside.md");
    assert_eq!(rows(&mut app), ["inside.md"]);
    open(&mut app, "Open");
    assert_eq!(answers(), [Some(vec![home.path().join("Documents/inside.md")])]);
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "a name on Dukovo is text")]
fn a_file_whose_name_is_not_utf8_is_opened_by_its_name() {
    let (mut app, home) = editor();
    let path = home.path().join("Documents").join(OsStr::from_bytes(b"old-\xff.txt"));
    fs::write(&path, "old").unwrap();
    open(&mut app, "Open one");
    app.double_click(Role::Row, "Documents");
    app.settle();
    app.double_click(Role::Row, "old-\u{fffd}.txt");
    app.settle();
    assert_eq!(answers(), [Some(vec![path])]);
}

#[test]
fn a_file_removed_since_the_listing_is_not_handed_over() {
    let (mut app, home) = editor();
    open(&mut app, "Open one");
    fs::remove_file(home.path().join("alpha.md")).unwrap();
    app.double_click(Role::Row, "alpha.md");
    app.settle();
    assert_eq!(answers(), []);
    app.find(Role::Label, "The file was not found.");
}

#[test]
fn a_new_folder_shows_in_the_sidebar() {
    let (mut app, _home) = editor();
    open(&mut app, "Pick folder");
    app.click(Role::TreeItem, "Home");
    app.press("Right");
    app.settle();
    open(&mut app, "New Folder");
    app.type_text("Trip");
    app.press("Enter");
    app.settle();
    app.find(Role::TreeItem, "Trip");
}

#[test]
fn a_chooser_asked_for_over_what_a_client_changed_does_not_open() {
    let (mut app, _home) = editor();
    app.send_as(Cmd::Note, Origin::client("Terminal"));
    app.settle();
    app.send_as(Cmd::Open, Origin::App);
    app.settle();
    assert_eq!(app.open_dialog(), None);
    assert_eq!(answers(), [None]);
}
