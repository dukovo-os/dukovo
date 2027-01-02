// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Models kept in files, in an app (section 21.1): when each is read and
//! written, what the person is told when that fails, and the app's folders.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Ending, TestApp};
use crate::access::Role;
use crate::element::Element;
use crate::layout::spacer;
use crate::subscription::changes;
use crate::{
    App, Attributes, Commands, Component, Cx, FileErrorKind, Model, ModelCommands, ModelCx, Shared,
    Stored, StoredStatus, Subscriptions, Text, app, button, col, stored, text,
};

thread_local! {
    /// What the models' constructors and `start`s saw, in order.
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn seen() -> Vec<String> {
    SEEN.with_borrow_mut(std::mem::take)
}

fn note(what: impl Into<String>) {
    SEEN.with_borrow_mut(|seen| seen.push(what.into()));
}

#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "prefs")]
struct Prefs {
    size: u16,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { size: 12 }
    }
}

/// The one command of each model and of the window: the size to have.
macro_rules! sizes {
    ($($name:ident $id:literal $(of $model:ty)?;)*) => {$(
        #[derive(Clone, Debug, PartialEq)]
        struct $name(u16);

        impl Commands for $name {
            fn id(&self) -> &'static str {
                $id
            }

            fn attributes(&self) -> Attributes {
                Attributes::new()
            }

            fn message(&self) -> Option<Text> {
                Some(Text::data(&format!("Size {}", self.0)))
            }
        }

        $(impl ModelCommands for $name {
            type Model = $model;
        })?
    )*};
}

sizes! {
    SetSize "prefs.set-size" of Prefs;
    Shelve "library.shelve" of Library;
    Pick "picks.pick" of Picks;
    Choose "window.choose";
}

impl Model for Prefs {
    type Command = SetSize;

    fn run(&mut self, SetSize(size): SetSize, _cx: &mut ModelCx<Prefs>) {
        self.size = size;
    }

    fn start(&self, _cx: &mut ModelCx<Prefs>) {
        note(format!("prefs start at {}", self.size));
    }
}

/// A number is stored as its digits, which serde reads back as a name.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
enum Picked {
    Number(u64),
    Name(String),
}

#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "picks")]
struct Picks {
    picked: Picked,
}

impl Default for Picks {
    fn default() -> Picks {
        Picks { picked: Picked::Name("none".to_owned()) }
    }
}

impl Model for Picks {
    type Command = Pick;

    fn run(&mut self, Pick(number): Pick, _cx: &mut ModelCx<Picks>) {
        self.picked = Picked::Number(number.into());
    }
}

/// A model of the app's that reads the stored one as it is made.
struct Library {
    folder: PathBuf,
}

impl Library {
    fn new() -> Library {
        note(format!("library made with {}", Shared::<Prefs>::of_app().get().size));
        Library { folder: app::data_folder() }
    }
}

impl Model for Library {
    type Command = Shelve;

    fn run(&mut self, _command: Shelve, _cx: &mut ModelCx<Library>) {}

    fn start(&self, _cx: &mut ModelCx<Library>) {
        note("library start");
    }
}

struct Window {
    prefs: Shared<Prefs>,
}

impl Window {
    fn new() -> Window {
        note("window made");
        Window { prefs: Shared::of_app() }
    }
}

impl Component for Window {
    type Command = Choose;

    fn view(&self) -> Element<Choose> {
        let status = match app::stored_status::<Prefs>() {
            StoredStatus::Saved => "Saved",
            StoredStatus::Writing => "Writing",
            StoredStatus::Failed(_) => "Failed",
        };
        col![
            text(Text::data(&format!("The size is {}", self.prefs.get().size))),
            text(Text::verbatim(status)),
            button(Choose(14)),
            spacer(),
            text(Text::data("Foot")),
        ]
    }

    fn run(&mut self, Choose(size): Choose, cx: &mut Cx<Window>) {
        cx.send(&self.prefs, SetSize(size));
    }
}

fn prefs_app() -> App {
    App::new("org.dukovo.test").model_with(Library::new).stored::<Prefs>().window(Window::new)
}

/// Whom the marks on the app's stored model name.
fn marked(app: &mut TestApp) -> Vec<String> {
    app.settle();
    app.marks::<Prefs>().iter().map(|mark| format!("{:?}", mark.origin)).collect()
}

/// Where the last line of the window's view is, down from its top.
fn foot(app: &mut TestApp) -> i32 {
    app.find(Role::Label, "Foot").place().expect("the line has a place")[1]
}

fn names(app: &TestApp) -> Vec<String> {
    let entries = fs::read_dir(app.data_folder()).expect("the data folder is read");
    let mut names: Vec<_> =
        entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn a_stored_model_is_read_before_anything_is_made() {
    let mut app = TestApp::new(prefs_app());
    app.set_stored(Prefs { size: 20 });
    app.expect(Role::Label, "The size is 20");
    let order = ["library made with 20", "prefs start at 20", "library start", "window made"];
    assert_eq!(seen(), order);
}

#[test]
fn a_change_is_in_the_file_and_the_next_run() {
    let mut app = TestApp::new(prefs_app());
    app.expect(Role::Label, "The size is 12");
    assert!(names(&app).is_empty(), "a model nothing changed has no file");
    app.click(Role::Button, "Size 14");
    app.expect(Role::Label, "Writing");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 14 });
    app.expect(Role::Label, "Saved");
    let text = fs::read_to_string(app.data_folder().join("prefs.toml")).unwrap();
    assert_eq!(text, "size = 14\n");
}

#[test]
fn a_file_in_the_data_folder_is_there_before_the_app_starts() {
    let mut app = TestApp::new(prefs_app());
    fs::write(app.data_folder().join("prefs.toml"), "size = 8\n").unwrap();
    app.expect(Role::Label, "The size is 8");
}

#[test]
fn what_another_program_wrote_is_marked_as_its_own() {
    let mut app = TestApp::new(prefs_app());
    fs::write(app.data_folder().join("prefs.toml"), "size = 8\n").unwrap();
    let marks = marked(&mut app);
    assert!(matches!(&marks[..], [mark] if mark.contains("Another program")), "{marks:?}");

    drop(app);
    let mut app = TestApp::new(prefs_app());
    app.set_stored(Prefs { size: 8 });
    assert!(marked(&mut app).is_empty());
}

#[test]
fn the_edits_of_other_programs_leave_one_mark_however_many_there_are() {
    let mut app = TestApp::new(prefs_app());
    let file = app.data_folder().join("prefs.toml");
    fs::write(&file, "size = 8\n").unwrap();
    app.click(Role::Button, "Size 14");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 14 });
    let ours = fs::read_to_string(&file).unwrap();
    assert!(ours.contains("Another program"), "{ours}");

    let mut app = app.restarted(Ending::SignOut, prefs_app());
    fs::write(&file, ours.replace("size = 14", "size = 15")).unwrap();
    app.expect(Role::Label, "The size is 15");
    let marks = marked(&mut app);
    assert_eq!(marks.len(), 1, "{marks:?}");
}

#[test]
fn a_failed_write_is_told_until_one_succeeds() {
    let mut app = TestApp::new(prefs_app());
    app.fail_stored_writes(FileErrorKind::Full);
    app.click(Role::Button, "Size 14");
    app.expect_none(Role::Alert, "Your changes are not being saved. The disk is full.");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 12 }, "nothing is in the file");
    app.expect(Role::Alert, "Your changes are not being saved. The disk is full.");
    app.expect(Role::Label, "Failed");

    app.click(Role::Button, "Try Again");
    app.settle();
    app.expect(Role::Alert, "Your changes are not being saved. The disk is full.");

    app.fail_stored_writes(None);
    app.click(Role::Button, "Try Again");
    app.settle();
    app.expect_none(Role::Alert, "Your changes are not being saved. The disk is full.");
    app.expect(Role::Label, "Saved");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 14 });
}

#[test]
fn a_value_that_would_not_read_back_leaves_the_file_as_it_was() {
    let mut app = TestApp::new(prefs_app().stored::<Picks>());
    let good = Picks { picked: Picked::Name("a".to_owned()) };
    app.set_stored(good.clone());
    app.settle();
    app.run(Pick(5));
    assert_eq!(app.stored::<Picks>(), good);
    app.find_containing(Role::Alert, "Your changes are not being saved.");
}

#[test]
fn a_damaged_file_is_told_with_its_new_name() {
    let mut app = TestApp::new(prefs_app());
    fs::write(app.data_folder().join("prefs.toml"), "size = \"large\"").unwrap();
    let told = "A settings file was damaged, so its settings are back to the defaults. The \
                damaged file was kept as prefs.damaged.toml.";
    app.expect(Role::Label, "The size is 12");
    app.expect(Role::Status, told);
    assert_eq!(names(&app), ["prefs.damaged.toml"]);
    app.press("F6");
    app.press("Enter");
    app.expect_none(Role::Status, told);
}

/// Has another program of the app write its own value over the file.
fn write_elsewhere(app: &TestApp, prefs: &Prefs) {
    stored::write(&app.data_folder(), prefs).unwrap();
}

#[test]
fn what_another_program_of_the_app_wrote_is_there_when_the_person_comes_back() {
    let mut app = TestApp::new(prefs_app());
    app.click(Role::Button, "Size 14");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 14 });
    write_elsewhere(&app, &Prefs { size: 20 });
    app.expect(Role::Label, "The size is 14");
    app.go_and_come_back();
    app.expect(Role::Label, "The size is 20");
    assert!(marked(&mut app).is_empty(), "the app's own program leaves no mark");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 20 });
}

/// Has the system's Settings set `keys` of the file that holds `prefs` now.
fn set_in_settings(app: &TestApp, prefs: &Prefs, keys: &str) {
    write_elsewhere(app, prefs);
    let file = fs::File::open(app.data_folder().join("prefs.toml")).unwrap();
    sysapi::fs::set_xattr_of(&file, "user.dukui.set", Some(keys.as_bytes())).unwrap();
}

#[test]
fn what_settings_wrote_is_a_change_of_the_person_s_and_what_others_wrote_is_not() {
    let hears = || {
        App::new("org.dukovo.test").stored::<Prefs>().window(|| Hears { prefs: Shared::of_app() })
    };
    let mut app = TestApp::new(hears());
    app.expect(Role::Label, "12");
    seen();
    for (keys, whose) in [("size", "Person"), ("other", "App"), ("size other", "Person")] {
        let size = app.stored::<Prefs>().size + 1;
        set_in_settings(&app, &Prefs { size }, keys);
        app.go_and_come_back();
        assert_eq!(seen(), [format!("{size} by {whose}")], "{keys}");
    }
    // Written again by the app the file says nothing of Settings.
    app.click(Role::Button, "Size 14");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 14 });
    seen();
    write_elsewhere(&app, &Prefs { size: 30 });
    app.go_and_come_back();
    assert_eq!(seen(), ["30 by App"]);
}

/// Notes who changed the size.
struct Hears {
    prefs: Shared<Prefs>,
}

impl Component for Hears {
    type Command = Choose;

    fn view(&self) -> Element<Choose> {
        col![text(Text::data(&format!("{}", self.prefs.get().size))), button(Choose(14))]
    }

    fn subscriptions(&self) -> Subscriptions<Choose> {
        Subscriptions::none().add(changes(&self.prefs, Choose(0)))
    }

    fn run(&mut self, Choose(size): Choose, cx: &mut Cx<Hears>) {
        if size == 0 {
            note(format!("{} by {:?}", self.prefs.get().size, cx.origin()));
        } else {
            cx.send(&self.prefs, SetSize(size));
        }
    }
}

#[test]
fn a_file_that_another_program_makes_is_taken_whole() {
    let mut app = TestApp::new(prefs_app());
    app.expect(Role::Label, "The size is 12");
    write_elsewhere(&app, &Prefs { size: 20 });
    app.go_and_come_back();
    app.expect(Role::Label, "The size is 20");
}

#[test]
fn a_notice_takes_its_own_room_under_the_view() {
    let mut app = TestApp::new(prefs_app());
    let before = foot(&mut app);
    drop(app);
    let mut told = TestApp::new(prefs_app());
    fs::write(told.data_folder().join("prefs.toml"), "size = \"large\"").unwrap();
    let after = foot(&mut told);
    assert!(after < before, "{after} is not less than {before}");
}

#[test]
fn the_app_s_folders_are_made_when_asked_for() {
    let mut app = TestApp::new(prefs_app());
    app.settle();
    let folder = app.data_folder();
    assert_eq!(Shared::<Library>::of_app().get().folder, folder);
    assert!(!folder.join("cache").exists());
    assert_eq!(app::cache_folder(), folder.join("cache"));
    assert!(folder.join("cache").is_dir());
}

#[test]
#[should_panic(expected = "make the model that needs the folder with `.model_with(|| ..)`")]
fn a_folder_asked_for_before_the_app_runs_says_what_to_do() {
    let _ = app::data_folder();
}

#[test]
#[should_panic(expected = "the app has a model of type")]
fn a_model_is_made_or_stored_not_both() {
    let _ = App::new("org.dukovo.test").model(Prefs::default()).stored::<Prefs>();
}

/// A component that writes a file of its own with `cx.write_stored`, and
/// shows how that went.
#[derive(Default)]
struct Own {
    went: Option<Result<(), FileErrorKind>>,
}

#[derive(Clone, Debug, PartialEq)]
enum OwnCommand {
    Write,
    Went(Result<(), FileErrorKind>),
}

impl Commands for OwnCommand {
    fn id(&self) -> &'static str {
        match self {
            OwnCommand::Write => "own.write",
            OwnCommand::Went(_) => "own.went",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Write"))
    }
}

impl Component for Own {
    type Command = OwnCommand;

    fn view(&self) -> Element<OwnCommand> {
        let went = match self.went {
            None => "Not written",
            Some(Ok(())) => "Written",
            Some(Err(FileErrorKind::Full)) => "Full",
            Some(Err(_)) => "Failed",
        };
        col![button(OwnCommand::Write), text(Text::verbatim(went))]
    }

    fn run(&mut self, command: OwnCommand, cx: &mut Cx<Own>) {
        match command {
            OwnCommand::Write => {
                cx.write_stored(app::data_folder(), Prefs { size: 14 }, |went| {
                    OwnCommand::Went(went.map_err(|error| error.kind()))
                });
            }
            OwnCommand::Went(went) => self.went = Some(went),
        }
    }
}

#[test]
fn a_full_disk_in_a_test_fails_cx_write_stored_too() {
    let mut app = TestApp::showing(Own::default());
    app.fail_stored_writes(FileErrorKind::Full);
    app.click(Role::Button, "Write");
    app.settle();
    app.expect(Role::Label, "Full");
    assert_eq!(app.stored::<Prefs>(), Prefs::default(), "nothing is written");
    app.fail_stored_writes(None);
    app.click(Role::Button, "Write");
    app.settle();
    app.expect(Role::Label, "Written");
    assert_eq!(app.stored::<Prefs>(), Prefs { size: 14 });
}
