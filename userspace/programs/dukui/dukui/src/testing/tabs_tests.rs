// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows as tabs of one frame (section 7.8): which open as tabs of which,
//! what the Window group's commands do with them from a key, a menu and the
//! bar's button, and when each cannot run.

use dukui_platform::Event;

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::window::{Tabbing, Window, WindowKind};
use crate::{
    App, Attributes, Commands, Component, Cx, Standard, Text, button, col, menu, menu_bar, text,
};

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Page(Tabbing),
    Private,
    Picture,
    Tool,
    Notes,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Page(_) => "book.page",
            Cmd::Private => "book.private",
            Cmd::Picture => "book.picture",
            Cmd::Tool => "book.tool",
            Cmd::Notes => "book.notes",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(&format!("{self:?}")))
    }
}

/// A page of a book, whose windows open as tabs.
struct Page;

/// The window that `Page` opens its pages as.
fn page() -> Window<Page> {
    Window::new(Page).tabbing(Tabbing::Preferred)
}

impl Component for Page {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![menu_bar![menu::window![]], text(Text::verbatim("A page")), button(Cmd::Private)]
            .into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Page>) {
        match command {
            Cmd::Page(tabbing) => cx.open_window(Window::new(Page).tabbing(tabbing)),
            Cmd::Private => cx.open_window(page().private()),
            Cmd::Picture => cx.open_window(Window::new(Picture).tabbing(Tabbing::Preferred)),
            Cmd::Tool => cx.open_window(page().owned()),
            Cmd::Notes => {
                let notes = Window::new(Picture).tabbing(Tabbing::Preferred).tab_group("notes");
                cx.open_window(notes);
                cx.open_window(page().tab_group("notes"))
            }
        };
    }
}

/// A window of another kind.
struct Picture;

impl Component for Picture {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        text(Text::verbatim("A picture")).into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<Picture>) {}
}

fn book() -> TestApp {
    let mut app = TestApp::new(App::new("org.example.Book").window(page));
    app.settle();
    app
}

/// A book with `count` pages, all tabs of one frame.
fn pages(count: usize) -> TestApp {
    let mut app = book();
    for _ in 1..count {
        app.run(Cmd::Page(Tabbing::Preferred));
    }
    assert_eq!(app.window(0).tabs().len(), count);
    app
}

/// The items of the Window menu of the window `n`.
fn window_menu(app: &mut TestApp, n: usize) -> Vec<String> {
    app.window(n);
    app.click(Role::MenuItem, "Window");
    let items = app.find(Role::Menu, "").items();
    app.press("Escape");
    app.press("Escape");
    items
}

/// Which window has the keyboard, of those `app` has open.
fn in_front(app: &TestApp) -> Option<usize> {
    let windows = app.engine().host.windows();
    windows.iter().position(|window| crate::context::is_active(window.public()))
}

#[test]
fn a_window_that_prefers_tabs_opens_as_the_tab_after_the_one_in_front() {
    let mut app = pages(3);
    assert_eq!(app.window(0).tabs(), [0, 1, 2]);
    app.window(0);
    app.run_standard(Standard::ShowNextTab);
    assert_eq!(in_front(&app), Some(0), "round from the last to the first");
    app.window(0);
    app.run(Cmd::Page(Tabbing::Preferred));
    assert_eq!(app.window(0).tabs(), [0, 3, 1, 2]);
}

#[test]
fn a_window_opens_in_a_frame_of_its_own_unless_it_prefers_tabs() {
    for tabbing in [Tabbing::Automatic, Tabbing::Never] {
        let mut app = book();
        app.run(Cmd::Page(tabbing));
        assert_eq!(app.window(1).tabs(), [1], "{tabbing:?}");
    }
}

#[test]
fn a_private_window_never_shares_a_frame_with_one_that_is_not() {
    let mut app = book();
    app.run(Cmd::Private);
    assert_eq!(app.window(1).tabs(), [1]);
    app.window(0);
    app.run(Cmd::Private);
    assert_eq!(app.window(1).tabs(), [1, 2], "private windows go together");
}

#[test]
fn windows_of_another_component_and_windows_owned_by_one_are_no_tabs_of_it() {
    let mut app = book();
    app.run(Cmd::Picture);
    app.window(0);
    app.run(Cmd::Tool);
    assert_eq!(app.windows(), 3);
    assert_eq!(app.window(0).tabs(), [0]);
    app.window(2);
    assert!(!window_menu(&mut app, 2).contains(&"New Tab".to_owned()), "a tool is no tab");
}

#[test]
fn a_named_group_holds_windows_of_several_components_and_no_others() {
    let mut app = book();
    app.run(Cmd::Notes);
    assert_eq!(app.window(1).tabs(), [1, 2]);
    assert_eq!(app.window(0).tabs(), [0]);
}

#[test]
fn the_new_tab_command_and_key_and_the_bars_button_open_a_tab_beside_this_one() {
    let ways: [fn(&mut TestApp); 3] = [
        |app| app.run_standard(Standard::NewTab),
        |app| app.press("Ctrl+T"),
        |app| {
            let window = app.engine().window();
            app.engine_mut().host.platform_mut().push(Event::NewTab(window));
            app.settle();
        },
    ];
    for new_tab in ways {
        let mut app = pages(2);
        app.window(0);
        new_tab(&mut app);
        assert_eq!(app.window(0).tabs(), [0, 2, 1]);
        assert_eq!(in_front(&app), Some(2));
    }
}

#[test]
fn a_new_tab_beside_a_private_window_is_private() {
    let mut app = book();
    app.run(Cmd::Private);
    app.window(1);
    app.run_standard(Standard::NewTab);
    assert_eq!(app.window(1).tabs(), [1, 2]);
}

#[test]
fn a_new_tab_is_in_the_group_of_the_window_it_is_beside() {
    let mut app = book();
    app.run(Cmd::Notes);
    app.window(2);
    app.run_standard(Standard::NewTab);
    assert_eq!(app.window(2).tabs(), [1, 2, 3]);
}

#[test]
fn a_window_asks_for_the_bar_while_it_is_alone_and_so_does_a_new_tab_beside_it() {
    let editor = || Window::new(Page).tab_bar();
    let mut app = TestApp::new(App::new("org.example.Book").window(editor));
    app.press("Ctrl+T");
    let always = |app: &TestApp| {
        let platform = app.engine().host.platform();
        platform.tab_group(app.engine().window()).unwrap().always
    };
    for window in [0, 1] {
        app.window(window);
        assert!(always(&app));
    }
    drop(app);
    assert!(!always(&book()), "no other window has it");
}

#[test]
fn a_new_tab_opens_beside_a_window_that_follows_the_persons_setting() {
    let mut app = TestApp::new(App::new("org.example.Book").window(|| Window::new(Page)));
    app.press("Ctrl+T");
    assert_eq!(app.window(0).tabs(), [0, 1]);
}

#[test]
fn only_a_window_of_the_kind_the_app_opens_with_makes_another_tab() {
    let mut app = book();
    app.run(Cmd::Notes);
    app.window(1);
    app.press("Ctrl+T");
    assert_eq!(app.windows(), 3);
}

#[test]
fn an_app_of_a_single_window_has_none_of_the_commands() {
    let single = App::new("org.example.Book").window(page).single_window();
    let mut app = TestApp::new(single);
    app.press("Ctrl+T");
    assert_eq!(app.windows(), 1);
    assert!(window_menu(&mut app, 0).is_empty(), "nothing in it has a use");
}

#[test]
fn a_window_that_is_never_a_tab_has_none_of_the_commands() {
    let utility = || Window::new(Page).kind(WindowKind::Utility);
    let mut app = TestApp::new(App::new("org.example.Book").window(utility));
    app.press("Ctrl+T");
    assert_eq!(app.windows(), 1);
    assert!(window_menu(&mut app, 0).is_empty());
}

#[test]
fn the_keys_go_round_the_tabs_both_ways() {
    let mut app = pages(3);
    for (key, front) in
        [("Ctrl+Tab", 0), ("Ctrl+PageDown", 1), ("Ctrl+Shift+Tab", 0), ("Ctrl+PageUp", 2)]
    {
        let shown = in_front(&app).expect("a page has the keyboard");
        app.window(shown);
        app.press(key);
        assert_eq!(in_front(&app), Some(front), "{key}");
    }
}

#[test]
fn a_tab_moves_out_and_all_windows_merge_again() {
    let mut app = pages(3);
    app.window(1);
    app.run_standard(Standard::MoveTabToNewWindow);
    assert_eq!(app.window(1).tabs(), [1]);
    assert_eq!(app.window(0).tabs(), [0, 2]);
    app.window(1);
    app.run_standard(Standard::MergeAllWindows);
    assert_eq!(app.window(1).tabs(), [1, 0, 2]);
}

#[test]
fn a_closed_tab_leaves_the_others_and_the_next_one_shows() {
    let mut app = pages(3);
    app.window(2).close();
    assert_eq!(app.window(0).tabs(), [0, 1]);
    assert_eq!(in_front(&app), Some(1));
}

#[test]
fn the_window_menu_has_the_commands_of_tabs() {
    let mut app = pages(2);
    let items = window_menu(&mut app, 1);
    let tabs = [
        "New Tab",
        "Show Next Tab",
        "Show Previous Tab",
        "Move Tab to New Window",
        "Merge All Windows",
    ];
    assert_eq!(items, tabs);
}

#[test]
fn a_command_with_no_tabs_to_act_on_is_dim_and_says_why() {
    let mut app = book();
    app.click(Role::MenuItem, "Window");
    let next = app.find(Role::MenuItem, "Show Next Tab");
    assert!(!next.is_enabled());
    assert_eq!(next.reason(), "This window has no other tabs.");
    let merge = app.find(Role::MenuItem, "Merge All Windows");
    assert!(!merge.is_enabled());
    assert_eq!(merge.reason(), "No other window can join this one as a tab.");
    assert!(app.find(Role::MenuItem, "New Tab").is_enabled());
}

#[test]
fn a_key_with_no_tabs_to_act_on_says_why_and_does_nothing() {
    let mut app = book();
    app.press("Ctrl+PageDown");
    let said = app.announcements();
    let last = said.last().expect("the window says why");
    assert!(format!("{last:?}").contains("no other tabs"), "{last:?}");
}

#[test]
#[should_panic(expected = "This window has no other tabs.")]
fn a_test_that_runs_a_command_that_cannot_run_is_told_why() {
    book().run_standard(Standard::MoveTabToNewWindow);
}

#[test]
fn the_palette_finds_the_commands_of_tabs() {
    let mut app = pages(2);
    app.window(0);
    app.press("Ctrl+Shift+P");
    app.type_text("merge all");
    app.expect(Role::ListItem, "Merge All Windows");
}

#[test]
fn the_tabs_are_there_again_on_the_next_window_server() {
    let mut app = pages(3);
    app.end_window_server();
    app.start_window_server();
    assert_eq!(app.window(0).tabs(), [0, 1, 2]);
}
