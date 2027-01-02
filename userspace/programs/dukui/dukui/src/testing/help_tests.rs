// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window that names its page of Help: F1 and the menus open it.

use super::TestApp;
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::{
    App, Attributes, Commands, Component, Cx, Text, Window, button, col, menu, menu_bar, text,
};

#[derive(Clone, Debug, PartialEq)]
enum NoCommand {}

impl Commands for NoCommand {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

struct Page;

impl Component for Page {
    type Command = NoCommand;

    fn view(&self) -> Element<NoCommand> {
        col![menu_bar![menu::help![]], text(Text::verbatim("Backups"))].into_element()
    }

    fn run(&mut self, command: NoCommand, _cx: &mut Cx<Page>) {
        match command {}
    }
}

fn showing(help: Option<&'static str>) -> TestApp {
    TestApp::new(App::new("org.dukovo.test").window(move || {
        let window = Window::new(Page);
        match help {
            Some(page) => window.help(page),
            None => window,
        }
    }))
}

fn opened(app: &mut TestApp) -> Vec<String> {
    app.opened_links().iter().map(|link| link.url().as_str().to_owned()).collect()
}

#[test]
fn f1_opens_the_page_that_the_window_names() {
    let mut app = showing(Some("backup(8)"));
    app.press("F1");
    assert_eq!(opened(&mut app), ["manual://8/backup"]);
}

#[test]
fn f1_opens_a_topic_of_help_by_its_name() {
    let mut app = showing(Some("backups"));
    app.press("F1");
    assert_eq!(opened(&mut app), ["manual://help/backups"]);
}

#[test]
fn what_names_no_page_of_help_says_that_there_is_none() {
    // A page of Settings or an option of a program is none.
    for page in ["settings://sound", "-K(1)", "../backups", "back ups"] {
        let mut app = showing(Some(page));
        app.press("F1");
        assert!(opened(&mut app).is_empty(), "{page}");
        app.expect(Role::Status, "There is no help page for this window yet.");
    }
}

#[test]
fn a_window_that_names_no_page_leaves_f1_alone() {
    let mut app = showing(None);
    app.press("F1");
    assert!(opened(&mut app).is_empty());
}

#[test]
fn help_in_the_menus_opens_the_page_too_and_is_not_there_without_one() {
    let mut app = showing(Some("backup(8)"));
    // The menu has the name of its item.
    app.click(Role::MenuItem, "Help");
    app.find_nth(Role::MenuItem, "Help", 1).perform(Action::Default);
    assert_eq!(opened(&mut app), ["manual://8/backup"]);
    drop(app);
    let mut app = showing(None);
    app.click(Role::MenuItem, "Help");
    app.expect(Role::MenuItem, "Show Keyboard Shortcuts");
    // The menu alone has the name: two of it are none that can be found.
    let _ = app.find(Role::MenuItem, "Help");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Printers,
    Backups,
    Other,
}

impl Commands for Part {
    fn id(&self) -> &'static str {
        match self {
            Part::Printers => "printers",
            Part::Backups => "backups",
            Part::Other => "other",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Part::Printers => "Printers",
            Part::Backups => "Backups",
            Part::Other => "Other",
        }))
    }
}

/// Two parts with a page of Help each, and one that has none.
struct Parts {
    helps: bool,
}

impl Component for Parts {
    type Command = Part;

    fn view(&self) -> Element<Part> {
        let part = |part: Part, page: &'static str| {
            let part = col![button(part)];
            if self.helps { part.help(page) } else { part.into_element() }
        };
        col![button(Part::Other), part(Part::Printers, "lp(1)"), part(Part::Backups, "backup(8)"),]
            .into_element()
    }

    fn run(&mut self, _: Part, _cx: &mut Cx<Parts>) {}
}

#[test]
fn a_part_of_a_window_has_a_page_of_its_own_which_the_focus_finds() {
    let parts = |helps, own: Option<&'static str>| {
        TestApp::new(App::new("org.dukovo.test").window(move || {
            let window = Window::new(Parts { helps });
            match own {
                Some(page) => window.help(page),
                None => window,
            }
        }))
    };
    let of = |app: &mut TestApp, button: &str| {
        app.find(Role::Button, button).perform(Action::Focus);
        app.press("F1");
        opened(app).pop()
    };
    let mut app = parts(true, Some("dukovo(1)"));
    assert_eq!(of(&mut app, "Backups").as_deref(), Some("manual://8/backup"));
    assert_eq!(of(&mut app, "Printers").as_deref(), Some("manual://1/lp"));
    // Beside both the person sees the first, as a page beside its list.
    assert_eq!(of(&mut app, "Other").as_deref(), Some("manual://1/lp"));
    drop(app);
    let mut app = parts(false, Some("dukovo(1)"));
    assert_eq!(of(&mut app, "Backups").as_deref(), Some("manual://1/dukovo"));
    drop(app);
    assert_eq!(of(&mut parts(true, None), "Backups").as_deref(), Some("manual://8/backup"));
}
