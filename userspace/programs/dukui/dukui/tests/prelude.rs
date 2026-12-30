// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui::prelude::*` beside an app's own items and Rust's standard
//! prelude (section 46.1's API row). Both globs are imported and every
//! macro of the standard prelude is used, so a name the prelude takes
//! from either fails the build here. The same file shows `t!` against
//! `i18n/en-US/tests-text.ftl` and the layout macros from the prelude.

#![forbid(unsafe_code)]

use app::*;
use dukui::prelude::*;

/// The items of an app that glob-imports the prelude, named as an app
/// names things.
mod app {
    pub struct Notes {
        pub titles: Vec<String>,
    }

    pub struct Tab;

    pub enum Mode {
        Reading,
        Editing,
    }

    pub fn greeting() -> &'static str {
        "hello"
    }

    pub fn wrap_up(notes: &Notes) -> usize {
        notes.titles.len()
    }
}

impl Component for Tab {
    type Command = TabCommand;

    fn view(&self) -> Element<TabCommand> {
        Element::empty()
    }

    fn run(&mut self, _: TabCommand, _: &mut Cx<Tab>) {}
}

/// Why a save failed, with the derive the prelude brings.
#[derive(Debug, Reason)]
pub enum SaveError {
    /// The disk is full.
    #[reason("tests-text-disk-full")]
    DiskFull,
}

/// How notes are sorted, a value a person picks, with the derive the
/// prelude brings.
#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
pub enum SortOrder {
    /// By title.
    Title,
}

/// What a query answers with, with the derive the prelude brings.
#[derive(QueryValue)]
pub struct Summary {
    /// The note's title.
    pub title: String,
}

#[test]
fn the_standard_prelude_macros_work_beside_the_glob_imports() {
    let notes = Notes { titles: vec!["Plans".to_owned(), "Recipes".to_owned()] };
    let line = format!("{} {}", greeting(), wrap_up(&notes));
    assert_eq!(line, "hello 2");
    assert_eq!(vec![1, 2, 3].len(), 3);
    assert_eq!(line.len(), 7, "{}", "a message");
    assert_ne!(line.len(), 0);
    assert!(matches!(Mode::Reading, Mode::Reading));
    assert!(!matches!(Mode::Editing, Mode::Reading));
    debug_assert!(line.starts_with("hello"));
    debug_assert_eq!(line.len(), 7);
    debug_assert_ne!(line.len(), 0);

    let mut out = String::new();
    {
        use std::fmt::Write as _;
        write!(out, "a").unwrap();
        writeln!(out, "b").unwrap();
    }
    assert_eq!(out, "ab\n");
    assert_eq!(concat!("a", 1, true), "a1true");
    assert_eq!(stringify!(x + y), "x + y");
    let first = line!();
    let second = line!();
    assert_eq!(second, first + 1);
    let width = column!();
    assert!(width > 1);
    assert!(file!().ends_with("prelude.rs"));
    assert!(module_path!().starts_with("prelude"));
    assert_eq!(env!("CARGO_PKG_NAME"), "dukui");
    assert_eq!(option_env!("DUKUI_PRELUDE_TEST_UNSET"), None);
    assert!(include_str!("prelude.rs").contains("dukui::prelude"));
    assert!(include_bytes!("prelude.rs").starts_with(b"// SPDX"));
    let testing = cfg!(test);
    assert!(testing);

    let pair = (1, "a");
    let (number, letter) = pair;
    assert_eq!((number, letter), (1, "a"));
    let _ = format_args!("{number}").to_string();
    assert!(dbg_free(&notes));
}

/// A helper that calls the macros whose arms never run, so each is
/// resolved by the compiler without a panic at run time.
fn dbg_free(notes: &Notes) -> bool {
    if notes.titles.is_empty() {
        panic!("no titles");
    }
    if notes.titles.len() > 100 {
        unreachable!("a hundred titles");
    }
    if notes.titles.len() > 200 {
        todo!("more titles");
    }
    if notes.titles.len() > 300 {
        unimplemented!("even more titles");
    }
    if notes.titles.len() > 400 {
        assert_eq!(compile_error_free(), 0);
    }
    true
}

fn compile_error_free() -> i32 {
    0
}

#[test]
fn the_prelude_names_what_an_app_writes_in_most_files() {
    let names = [
        std::any::type_name::<(Cx<Tab>, ModelCx<Tab>, Declare<Tab>, Shared<Tab>)>(),
        std::any::type_name::<(Keys<u8>, CommandState, Carried<u8>, Text, Element<TabCommand>)>(),
    ];
    assert_eq!(names.len(), 2);
    needs_component::<Tab>();
}

fn needs_component<T: Component>() {}

/// The collections an app builds with the prelude's names alone.
struct Collections;

// The builders take methods that read the component and the item by
// reference, so these keep the shapes though they use neither.
#[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
impl Collections {
    fn items(&self) -> Keys<u8> {
        Keys::from([1, 2])
    }

    fn children(&self, _: &u8) -> TreeChildren<u8> {
        TreeChildren::None
    }

    fn cell(&self, item: &u8) -> Element<TabCommand> {
        text(item.to_string()).into_element()
    }
}

impl Component for Collections {
    type Command = TabCommand;

    fn view(&self) -> Element<TabCommand> {
        let columns = [table_column(Text::verbatim("Number"), Collections::cell)];
        col![
            list(Collections::items, Collections::cell),
            grid_list(Collections::items, Collections::cell),
            table(Collections::items, columns),
            tree(Collections::items, Collections::children, Collections::cell),
        ]
    }

    fn run(&mut self, _: TabCommand, _: &mut Cx<Collections>) {}
}

#[test]
fn the_prelude_builds_a_list_a_grid_a_table_and_a_tree() {
    let view = Collections.view();
    let text = format!("{view:?}");
    assert!(text.starts_with("col {"), "{text}");
    let names = std::any::type_name::<(Selection<u8>, SelectionChange<u8>, Sorted<u8, u8, u8>)>();
    assert!(names.contains("SelectionChange") && names.contains("Sorted"), "{names}");
}

// Only its bound is checked: that `Model` names the trait, which nothing
// here implements, so the function is never called.
#[allow(dead_code)]
fn names_model<T: Model>() {}

fn needs_reason<T: Reason>() {}

fn needs_command_arg<T: CommandArg>() {}

fn names_a_folder_type<T: dukui::__private::folder::FolderType>() {}

#[test]
fn the_derives_share_their_names_with_their_traits() {
    needs_reason::<SaveError>();
    needs_command_arg::<SortOrder>();
    names_a_folder_type::<Summary>();
    assert_eq!(SaveError::DiskFull.reason(), Text::message("tests-text-disk-full"));
}

#[test]
fn a_message_with_its_arguments_is_a_text() {
    let count = 3_i64;
    let error = SaveError::DiskFull;
    assert_eq!(t!("tests-text-greeting"), Text::message("tests-text-greeting"));
    assert_eq!(
        t!("tests-text-notes-count", notes_count = count),
        Text::message("tests-text-notes-count").arg("notes-count", 3_i64)
    );
    assert_eq!(
        t!("tests-text-failed", reason = &error),
        Text::message("tests-text-failed").arg("reason", Text::message("tests-text-disk-full"))
    );
    assert_eq!(
        t!("tests-text-renamed", old_title = "Plans", title = String::from("Ideas")),
        Text::message("tests-text-renamed").arg("old-title", "Plans").arg("title", "Ideas")
    );
}

#[test]
fn a_message_reads_the_terms_and_messages_it_places_in_english() {
    let welcome = t!("tests-text-welcome", reason = &SaveError::DiskFull);
    assert_eq!(
        welcome.in_english(),
        "Welcome to Notes. Could not save: \u{2068}The disk is full.\u{2069}"
    );
}

#[test]
fn a_message_is_an_expression_in_any_position() {
    let texts = [t!("tests-text-greeting"), t!("tests-text-greeting")];
    let same = |text: Text| text == t!("tests-text-greeting");
    assert!(texts.into_iter().all(same));
    let _ = t!("tests-text-greeting");
    assert_eq!(Some(t!("tests-text-greeting")), Some(Text::message("tests-text-greeting")));
}

#[test]
fn the_layout_macros_make_nodes_of_their_kinds() {
    let view: Element<TabCommand> = col![
        row![Element::empty(), Element::empty()],
        button_row![Element::empty()],
        wrap![Element::empty()],
        stack![Element::empty(), Element::empty()],
        split![Element::empty(), Element::empty(), Element::empty()],
        wrap(["a", "b"].map(|key| Element::empty().key(key))),
    ];
    let text = format!("{view:?}");
    for kind in ["col", "row", "button_row", "wrap", "stack", "split"] {
        assert!(text.contains(&format!("{kind} {{")), "{kind} in {text}");
    }
    assert!(text.starts_with("col { children: [row {"), "{text}");
}

/// The commands of a component that has none.
#[derive(Commands)]
#[commands(component = Tab)]
pub enum TabCommand {}

/// The prelude's names that nothing else in this file uses: an app's file
/// writes each of them with no other import, so one that goes missing
/// fails the build here.
#[allow(unused_imports, reason = "the import itself is the test")]
mod every_file {
    use dukui::prelude::{
        // The types of an app's everyday calls.
        Align,
        App,
        Changed,
        Circle,
        Color,
        Content,
        ContextMenu,
        Currency,
        DataKind,
        Date,
        DateStyle,
        DateTime,
        Decimal,
        Dialog,
        DragData,
        DropData,
        DropOffer,
        DropOperation,
        Duration,
        Edge,
        Feature,
        FileError,
        FileKind,
        FileRef,
        FileRequest,
        FileToken,
        FirstClick,
        Fit,
        FolderRequest,
        Gradient,
        Idiom,
        Image,
        ImageFailure,
        ImageSource,
        InfoKind,
        Later,
        Length,
        Menu,
        MenuBar,
        Motion,
        Move,
        NameStyle,
        Notification,
        NumberFormat,
        Opened,
        Origin,
        Outline,
        Page,
        Painter,
        Panned,
        Part,
        PermissionKind,
        PermissionRequest,
        PermissionState,
        PersonName,
        Place,
        PointerEvent,
        PointerPhase,
        Presence,
        Priority,
        Progress,
        Prompt,
        Rect,
        Report,
        Scheme,
        ScrollMark,
        Secret,
        SettingsPage,
        SizeClass,
        Sort,
        Sorts,
        Sound,
        Space,
        Standard,
        Subscriptions,
        Suggestion,
        Tabbing,
        TaskEnd,
        TextStyle,
        Time,
        Token,
        Transition,
        Url,
        Width,
        Window,
        WindowId,
        WindowKind,
    };
    use dukui::prelude::{
        // The traits an app implements or names.
        Layout,
        Names,
        Restore,
        SetsValue,
        Settings,
        Shape,
        Stored,
        Uses,
    };
    use dukui::prelude::{
        // The modules whose functions are written with their module.
        app,
        collate,
        format,
        icon,
        image,
        menu,
        render,
        system,
        text,
    };
}

/// A component written with the prelude alone that names its menus, its
/// subscriptions and the functions that are written with their module.
struct Clock;

#[allow(clippy::unused_self, reason = "a menu's method takes the component")]
impl Clock {
    fn menu(&self) -> ContextMenu<ClockCommand> {
        context_menu![
            item(ClockCommand::Copy),
            separator(),
            submenu![Text::verbatim("More"), item(ClockCommand::Copy)],
        ]
    }
}

/// What a person can do with the clock.
#[derive(Commands)]
#[commands(component = Clock, prefix = "tests-clock")]
pub enum ClockCommand {
    /// Copies the time.
    Copy,
}

impl Component for Clock {
    type Command = ClockCommand;

    fn view(&self) -> Element<ClockCommand> {
        let today = system::today();
        let day = format::date(today, DateStyle::Long);
        let first = if collate::compare("Zebra", "ape").is_gt() { "ape" } else { "Zebra" };
        col![
            menu_bar![menu![Text::verbatim("Clock"), item(ClockCommand::Copy)]],
            icon("clock", Text::verbatim("Clock")),
            text(day).context_menu(Clock::menu),
            text(Text::verbatim(first)),
        ]
    }

    fn run(&mut self, _: ClockCommand, _: &mut Cx<Clock>) {}

    fn subscriptions(&self) -> Subscriptions<ClockCommand> {
        subscriptions![]
    }
}

#[test]
fn an_app_is_written_with_the_prelude_and_no_other_import() {
    use dukui::testing::*;
    let mut app = TestApp::showing(Clock);
    app.expect(Role::Label, "ape");
    app.set_layout(KeyboardLayout::French);
}
