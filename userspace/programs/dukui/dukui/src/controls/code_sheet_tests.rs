// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet of a sign-in with a code, over an app's window: pointer, keys,
//! reader, the time, the clipboard, and its picture.

use std::time::Duration;

use crate::access::Role;
use crate::layout::Length;
use crate::testing::{TestApp, Variants};
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Part, SignInCode, Text, Url,
    code_sheet, text,
};

const PAGE: &str = "https://example.org/device";

#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// The server gave this code for this page.
    Came(String, String),
    Stop,
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Came(..) => "app.came",
            Act::Stop => "app.stop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

struct Signing {
    code: Option<Part<SignInCode>>,
}

impl Component for Signing {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let code = crate::part!(self.code);
        text(Text::verbatim("Notes"))
            .into_element()
            .width(Length::Fill)
            .height(Length::Fill)
            .dialog(code.map(|code| code_sheet(code).on_cancel(Act::Stop)))
    }

    fn run(&mut self, command: Act, cx: &mut Cx<Signing>) {
        self.code = match command {
            Act::Came(code, page) => {
                let page = Url::parse(&page).expect("an address");
                let ends = cx.now() + Duration::from_mins(15);
                Some(Part::new(SignInCode::new(&code, &page, ends)))
            }
            Act::Stop => None,
        };
    }
}

/// The sheet with `code` for `page`, which is good for a quarter of an hour.
fn signing(code: &str, page: &str) -> TestApp {
    let mut app = TestApp::showing(Signing { code: None });
    app.resize(460, 340);
    app.run(Act::Came(code.to_owned(), page.to_owned()));
    app.settle();
    app
}

#[test]
fn the_page_opens_when_the_person_presses_the_button_and_never_by_itself() {
    let mut app = signing("WDJB-MJHT", PAGE);
    app.advance(Duration::from_mins(2));
    assert!(app.opened_links().is_empty());
    app.click(Role::Button, "Open the Page");
    let opened: Vec<String> = app.opened_links().iter().map(|link| link.url.to_string()).collect();
    assert_eq!(opened, [PAGE]);
}

#[test]
fn enter_opens_the_page_and_escape_calls_the_sign_in_off() {
    let mut app = signing("WDJB-MJHT", PAGE);
    let focused = app.focused().map(|focused| focused.text());
    assert_eq!(focused.as_deref(), Some("Open the Page"));
    app.press("Enter");
    assert_eq!(app.opened_links().len(), 1);
    app.press("Tab");
    app.press("Enter");
    assert_eq!(
        app.clipboard().and_then(|data| data.as_text().map(str::to_owned)).as_deref(),
        Some("WDJB-MJHT")
    );
    app.press("Escape");
    app.expect_none(Role::Button, "Copy the Code");
}

#[test]
fn a_copied_code_stays_out_of_the_history_and_goes_when_it_runs_out() {
    let mut app = signing("WDJB-MJHT", PAGE);
    app.advance(Duration::from_mins(5));
    app.click(Role::Button, "Copy the Code");
    let held = app.clipboard().expect("the code");
    assert!(held.is_sensitive());
    app.expect(Role::Label, "Copied");
    assert!(app.announcements().iter().any(|said| said.text == "Copied"));
    app.advance(Duration::from_secs(3));
    app.expect_none(Role::Label, "Copied");
    app.advance(Duration::from_mins(9));
    assert!(app.clipboard().is_some());
    app.advance(Duration::from_mins(1));
    assert!(app.clipboard().is_none());
}

#[test]
fn the_reader_says_the_code_by_its_letters_and_the_time_in_words() {
    let mut app = signing("WDJB-MJHT", PAGE);
    app.advance(Duration::from_secs(28));
    app.expect(Role::Label, "Code: W D J B hyphen M J H T");
    app.expect(Role::Label, "14 minutes 32 seconds left");
    app.expect(Role::Label, "Waiting for you in the browser");
    assert!(app.announcements().is_empty(), "the time is not said each second");
}

#[test]
fn a_code_that_ran_out_says_so_and_opens_nothing() {
    let mut app = signing("WDJB-MJHT", PAGE);
    app.advance(Duration::from_mins(15));
    let ran_out = "This code ran out. Cancel, and start the sign-in again for another one.";
    app.expect(Role::Label, ran_out);
    assert_eq!(app.announcements().iter().filter(|said| said.text == ran_out).count(), 1);
    app.press("Enter");
    assert!(app.opened_links().is_empty());
    app.click(Role::Button, "Cancel");
    app.expect_none(Role::Label, ran_out);
}

#[test]
fn no_sign_of_the_address_passes_for_another() {
    let mut app = signing("WDJB-MJHT", "https://example.org/a\u{2044}b");
    let asks = "Open https://example.org/a%E2%81%84b in your browser and enter this code:";
    app.expect(Role::Label, asks);
}

#[test]
fn the_sheet_of_a_code() {
    let mut app = signing("WDJB-MJHT", PAGE);
    app.snapshot_in("code-sheet", Variants::SCHEMES | Variants::ALL.as_checksums());
}

#[test]
fn the_sheet_of_a_long_code_that_was_copied() {
    let mut app = signing(
        "QWER-TYUI-OPAS-DFGH-JKLZ",
        "https://accounts.example.org/o/oauth2/device/usercode?app=recipes",
    );
    app.click(Role::Button, "Copy the Code");
    app.snapshot("code-sheet-long");
}
