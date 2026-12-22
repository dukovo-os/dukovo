// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `pages` driven as a person drives a settings window: a button on each
//! page that leads to the next, Back and Forward from the header and the
//! keyboard, the state each page keeps, and what the screen reader hears.

use std::cell::RefCell;

use dukui_platform::{Button, PointerKind};

use super::{Page, pages};
use crate::access::Role;
use crate::command::SetsValue;
use crate::element::Element;
use crate::testing::{Modifiers, TestApp};
use crate::{
    Attributes, CommandArg, CommandState, Commands, Component, Cx, IntoElement, Text, button, col,
    text, text_field,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, CommandArg)]
pub(super) enum Topic {
    Home,
    Network,
    Wifi,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    GoTo(Vec<Topic>),
    Open(Topic),
    Field(String),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::GoTo(_) => "settings.go-to",
            Cmd::Open(_) => "settings.open",
            Cmd::Field(_) => "settings.field",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Cmd::GoTo(_) => Text::verbatim("Go to"),
            Cmd::Open(Topic::Network) => Text::verbatim("Network settings"),
            Cmd::Open(Topic::Wifi) => Text::verbatim("Wi-Fi settings"),
            Cmd::Open(Topic::Home) => Text::verbatim("Home settings"),
            Cmd::Field(_) => Text::verbatim("Note"),
        })
    }
}

impl SetsValue<Vec<Topic>> for Cmd {
    fn with_value(self, value: Vec<Topic>) -> Cmd {
        match self {
            Cmd::GoTo(_) => Cmd::GoTo(value),
            other => panic!("{other:?} has no path"),
        }
    }
}

impl SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        match self {
            Cmd::Field(_) => Cmd::Field(value),
            other => panic!("{other:?} has no text"),
        }
    }
}

thread_local! {
    /// The pages the component was asked to make, in order.
    static MADE: RefCell<Vec<Topic>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn made() -> Vec<Topic> {
    MADE.with_borrow_mut(std::mem::take)
}

/// A settings window over a path of topics, with a note field on the
/// home page.
pub(super) struct Settings {
    pub(super) path: Vec<Topic>,
    pub(super) note: String,
}

impl Settings {
    pub(super) fn new() -> Settings {
        Settings { path: vec![Topic::Home], note: String::new() }
    }

    fn page(&self, topic: &Topic) -> Page<Cmd> {
        MADE.with_borrow_mut(|made| made.push(topic.clone()));
        match topic {
            Topic::Home => Page::new(
                Text::verbatim("Settings"),
                col![text_field(&self.note, Cmd::Field), button(Cmd::Open(Topic::Network))],
            ),
            Topic::Network => Page::new(
                Text::verbatim("Network"),
                col![
                    text(Text::verbatim("Connections")),
                    button(Cmd::Open(Topic::Wifi)),
                    button(Cmd::Open(Topic::Home))
                ],
            ),
            Topic::Wifi => {
                Page::new(Text::verbatim("Wi-Fi"), text(Text::verbatim("Networks nearby")))
                    .actions([button(Cmd::Open(Topic::Home))])
            }
        }
    }
}

impl Component for Settings {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        pages(&self.path, Cmd::GoTo, Settings::page)
    }

    fn run(&mut self, command: Cmd, _: &mut Cx<Settings>) {
        match command {
            Cmd::GoTo(path) => self.path = path,
            Cmd::Open(topic) => self.path.push(topic),
            Cmd::Field(note) => self.note = note,
        }
    }
}

fn settings() -> TestApp {
    let mut app = TestApp::showing(Settings::new());
    app.settle();
    app
}

#[test]
fn the_root_page_shows_its_title_and_has_no_back() {
    let mut app = settings();
    app.expect(Role::Heading, "Settings");
    app.expect_none(Role::Button, "Back");
    app.expect(Role::Toolbar, "");
}

#[test]
fn a_button_opens_the_next_page_with_a_back_that_names_the_page_below() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    app.expect(Role::Heading, "Network");
    app.expect_none(Role::Heading, "Settings");
    app.expect(Role::Button, "Back to Settings");
    app.expect(Role::Group, "Network");
}

#[test]
fn back_shortens_the_path_by_a_page_and_the_page_below_comes_back() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    app.click(Role::Button, "Back to Settings");
    app.settle();
    app.expect(Role::Heading, "Settings");
    app.expect_none(Role::Heading, "Network");
    app.expect(Role::Button, "Forward");
}

#[test]
fn forward_puts_back_the_page_back_left_and_ends_when_a_page_opens_another_way() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    app.press("Alt+Left");
    app.settle();
    app.expect(Role::Heading, "Settings");
    app.press("Alt+Right");
    app.settle();
    app.expect(Role::Heading, "Network");
    app.expect_none(Role::Button, "Forward");
    app.press("Escape");
    app.settle();
    app.expect(Role::Heading, "Settings");
    app.click(Role::Button, "Forward");
    app.settle();
    app.expect(Role::Heading, "Network");
}

#[test]
fn a_page_opened_after_a_back_ends_the_forward_history() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    app.click(Role::Button, "Wi-Fi settings");
    app.settle();
    app.press("Alt+Left");
    app.settle();
    app.expect(Role::Button, "Forward");
    app.click(Role::Button, "Home settings");
    app.settle();
    app.expect(Role::Heading, "Settings");
    app.expect_none(Role::Button, "Forward");
}

#[test]
fn the_page_below_keeps_the_text_a_person_typed_in_it() {
    let mut app = settings();
    app.click(Role::TextField, "Note");
    app.type_text("milk");
    app.click(Role::Button, "Network settings");
    app.settle();
    app.expect_none(Role::TextField, "Note");
    app.press("Alt+Left");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Note").value(), "milk");
}

#[test]
fn the_component_is_asked_for_the_page_shown_and_the_one_below_only() {
    let mut app = settings();
    assert_eq!(made(), [Topic::Home]);
    app.click(Role::Button, "Network settings");
    app.settle();
    made();
    app.click(Role::Button, "Wi-Fi settings");
    app.settle();
    let asked = made();
    assert!(asked.contains(&Topic::Wifi) && asked.contains(&Topic::Network), "{asked:?}");
    assert!(!asked.contains(&Topic::Home), "{asked:?}");
}

#[test]
fn a_pages_actions_stand_in_its_header() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.click(Role::Button, "Wi-Fi settings");
    app.settle();
    app.expect(Role::Button, "Home settings");
    app.click(Role::Button, "Home settings");
    app.settle();
    app.expect(Role::Button, "Back to Wi-Fi");
}

#[test]
fn a_new_page_slides_in_from_the_end_and_settles_in_its_place() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    assert!(app.find(Role::Group, "Network").motion().is_some(), "the page is moving");
    app.settle();
    assert!(app.find(Role::Group, "Network").motion().is_none(), "the page rests");
}

#[test]
fn with_reduce_motion_a_new_page_fades_in_place() {
    let mut app = settings();
    app.set_reduce_motion(true);
    app.click(Role::Button, "Network settings");
    let moving = app.find(Role::Group, "Network").motion().expect("the page fades");
    assert_eq!(format!("{:?}", moving.kind), "Opacity");
    app.settle();
    app.expect(Role::Heading, "Network");
}

/// Presses and releases the mouse's `button` over the stack's header.
fn press_side_button(app: &mut TestApp, button: Button) {
    let at = app.middle_of(Role::Toolbar, "");
    for pressed in [true, false] {
        app.pointer(PointerKind::Button { button, pressed }, at, Modifiers::NONE);
    }
    app.settle();
}

#[test]
fn a_push_moves_the_focus_to_the_first_control_of_the_new_page() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    let focused = app.focused().expect("the new page holds the focus");
    assert_eq!(focused.text(), "Wi-Fi settings");
}

#[test]
fn back_moves_the_focus_to_the_control_that_opened_the_page() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    app.click(Role::Button, "Back to Settings");
    app.settle();
    let focused = app.focused().expect("the page below holds the focus again");
    assert_eq!(focused.text(), "Network settings");
}

#[test]
fn the_pointers_back_button_goes_back_and_its_forward_button_goes_forward() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    press_side_button(&mut app, Button::Back);
    app.expect(Role::Heading, "Settings");
    app.expect_none(Role::Heading, "Network");
    press_side_button(&mut app, Button::Forward);
    app.expect(Role::Heading, "Network");
    app.expect_none(Role::Heading, "Settings");
}

#[derive(Clone, Debug, PartialEq)]
enum TwinCmd {
    GoA(Vec<Topic>),
    GoB(Vec<Topic>),
    OpenA,
    OpenB,
    /// The button outside both stacks, which opens the first's second page.
    ShowA,
    /// A button that does nothing, named by its words.
    Rest(&'static str),
}

impl Commands for TwinCmd {
    fn id(&self) -> &'static str {
        match self {
            TwinCmd::GoA(_) => "twin.go-a",
            TwinCmd::GoB(_) => "twin.go-b",
            TwinCmd::OpenA => "twin.open-a",
            TwinCmd::OpenB => "twin.open-b",
            TwinCmd::ShowA => "twin.show-a",
            TwinCmd::Rest(_) => "twin.rest",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            TwinCmd::GoA(_) | TwinCmd::GoB(_) => Text::verbatim("Go to"),
            TwinCmd::OpenA => Text::verbatim("Open A network"),
            TwinCmd::OpenB => Text::verbatim("Open B network"),
            TwinCmd::ShowA => Text::verbatim("Show A network"),
            TwinCmd::Rest(words) => Text::verbatim(words),
        })
    }
}

impl SetsValue<Vec<Topic>> for TwinCmd {
    fn with_value(self, value: Vec<Topic>) -> TwinCmd {
        match self {
            TwinCmd::GoA(_) => TwinCmd::GoA(value),
            TwinCmd::GoB(_) => TwinCmd::GoB(value),
            other => panic!("{other:?} has no path"),
        }
    }
}

/// Two stacks over one page type side by side, with a button outside
/// both that opens a page in the first.
struct Twin {
    a: Vec<Topic>,
    b: Vec<Topic>,
}

impl Twin {
    fn page(side: &'static str, topic: &Topic) -> Page<TwinCmd> {
        let (home, network, open) = match side {
            "A" => ("A home", "A network", TwinCmd::OpenA),
            _ => ("B home", "B network", TwinCmd::OpenB),
        };
        match topic {
            Topic::Home => Page::new(
                Text::verbatim(home),
                col![
                    button(TwinCmd::Rest(if side == "A" { "A first" } else { "B first" })),
                    button(open)
                ],
            ),
            // The marked control stands after the place the button that
            // opened the page had in its own page.
            _ => Page::new(
                Text::verbatim(network),
                col![
                    button(TwinCmd::Rest(if side == "A" { "A plain" } else { "B plain" })),
                    button(TwinCmd::Rest(if side == "A" { "A second" } else { "B second" })),
                    button(TwinCmd::Rest(if side == "A" { "A third" } else { "B third" })),
                    button(TwinCmd::Rest(if side == "A" { "A marked" } else { "B marked" }))
                        .initial_focus()
                ],
            ),
        }
    }

    #[allow(clippy::unused_self, reason = "a page method takes the component, as a view does")]
    fn page_a(&self, topic: &Topic) -> Page<TwinCmd> {
        Twin::page("A", topic)
    }

    #[allow(clippy::unused_self, reason = "a page method takes the component, as a view does")]
    fn page_b(&self, topic: &Topic) -> Page<TwinCmd> {
        Twin::page("B", topic)
    }
}

impl Component for Twin {
    type Command = TwinCmd;

    fn view(&self) -> Element<TwinCmd> {
        crate::row![
            button(TwinCmd::ShowA),
            pages(&self.a, TwinCmd::GoA, Twin::page_a).width(crate::widget::Length::Fill),
            pages(&self.b, TwinCmd::GoB, Twin::page_b).width(crate::widget::Length::Fill)
        ]
        .into_element()
    }

    fn run(&mut self, command: TwinCmd, _: &mut Cx<Twin>) {
        match command {
            TwinCmd::GoA(path) => self.a = path,
            TwinCmd::GoB(path) => self.b = path,
            TwinCmd::OpenA | TwinCmd::ShowA => self.a.push(Topic::Network),
            TwinCmd::OpenB => self.b.push(Topic::Network),
            TwinCmd::Rest(_) => {}
        }
    }
}

fn twin() -> TestApp {
    let mut app = TestApp::showing(Twin { a: vec![Topic::Home], b: vec![Topic::Home] });
    app.resize(900, 400);
    app.settle();
    app
}

#[test]
fn a_push_moves_the_focus_to_the_control_the_new_page_marks_for_it() {
    let mut app = twin();
    app.click(Role::Button, "Open A network");
    app.settle();
    assert_eq!(app.focused().expect("the new page holds the focus").text(), "A marked");
}

#[test]
fn back_in_one_stack_returns_the_focus_that_stack_kept_and_not_the_others() {
    let mut app = twin();
    app.click(Role::Button, "Open A network");
    app.settle();
    app.click(Role::Button, "Open B network");
    app.settle();
    app.click(Role::Button, "Back to A home");
    app.settle();
    assert_eq!(app.focused().expect("the page below holds the focus").text(), "Open A network");
}

#[test]
fn each_stack_keeps_a_forward_history_of_its_own() {
    let mut app = twin();
    app.click(Role::Button, "Open A network");
    app.settle();
    app.expect_none(Role::Button, "Forward");
    app.click(Role::Button, "Back to A home");
    app.settle();
    let [forward, ..] = app.find(Role::Button, "Forward").place().expect("Forward shows");
    let [b_home, ..] = app.find(Role::Heading, "B home").place().expect("B shows its root");
    assert!(forward < b_home, "Forward is the first stack's: {forward} against {b_home}");
}

#[test]
fn a_page_opened_from_outside_the_stack_is_said_by_its_title() {
    let mut app = twin();
    let _ = app.announcements();
    app.click(Role::Button, "Show A network");
    app.settle();
    let focused = app.focused().expect("the focus stays where it was");
    assert_eq!(focused.text(), "Show A network");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert!(said.iter().any(|words| words == "A network"), "{said:?}");
}

#[test]
fn back_and_forward_are_unavailable_with_a_reason_at_the_ends() {
    let mut app = settings();
    let _ = app.announcements();
    app.press("Alt+Left");
    app.press("Alt+Right");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["This is the first page.", "There is no page to go forward to."]);
}

/// A stack over a path a test gives, with the last path the stack sent.
struct Bare {
    path: Vec<Topic>,
}

thread_local! {
    static SENT: RefCell<Option<Vec<Topic>>> = const { RefCell::new(None) };
}

impl Bare {
    #[allow(clippy::unused_self, reason = "a page method takes the component, as a view does")]
    fn page(&self, topic: &Topic) -> Page<Cmd> {
        Page::new(Text::data(&format!("{topic:?}")), text(Text::verbatim("Body")))
    }
}

impl Component for Bare {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        crate::layout::scroll(pages(&self.path, Cmd::GoTo, Bare::page)).into_element()
    }

    fn run(&mut self, command: Cmd, _: &mut Cx<Bare>) {
        if let Cmd::GoTo(path) = command {
            SENT.with_borrow_mut(|sent| *sent = Some(path.clone()));
            self.path = path;
        }
    }
}

#[test]
fn an_empty_path_shows_no_page_and_offers_no_back() {
    let mut app = TestApp::showing(Bare { path: Vec::new() });
    app.settle();
    app.expect_none(Role::Toolbar, "");
    app.expect_none(Role::Group, "Home");
    let _ = app.announcements();
    app.press("Alt+Left");
    assert!(app.announcements().iter().all(|said| !said.text.contains("first page")));
    app.run(Cmd::GoTo(vec![Topic::Home]));
    app.settle();
    app.expect(Role::Heading, "Home");
}

#[test]
fn a_stack_in_a_scroll_takes_the_height_of_its_page() {
    let mut app = TestApp::showing(Bare { path: vec![Topic::Home] });
    app.settle();
    let [.., height] = app.find(Role::Group, "Home").place().expect("the page shows");
    assert!(height > 20, "the page has a height: {height}");
}

#[test]
fn back_from_a_path_deeper_than_the_stack_keeps_sends_the_whole_path_one_shorter() {
    let path: Vec<Topic> = (0..super::DEEPEST + 6).map(|_| Topic::Network).collect();
    let mut app = TestApp::showing(Bare { path: path.clone() });
    app.settle();
    app.click(Role::Button, "Back to Network");
    app.settle();
    let sent = SENT.with_borrow_mut(Option::take).expect("Back sent a path");
    assert_eq!(sent.len(), path.len() - 1);
}

#[test]
fn back_names_the_page_below_on_the_button_and_the_title_has_a_row_of_its_own() {
    let mut app = settings();
    app.click(Role::Button, "Network settings");
    app.settle();
    let [back_x, back_y, back_width, back_height] =
        app.find(Role::Button, "Back to Settings").place().expect("Back shows");
    let [_, title_y, _, _] = app.find(Role::Heading, "Network").place().expect("the title shows");
    assert!(title_y >= back_y + back_height, "the title is below the row of buttons");
    assert!(back_width > 100, "the button shows the words that name the page: {back_width}");
    assert!(back_x < 20, "Back stands at the start: {back_x}");
}

#[test]
fn in_a_narrow_stack_back_says_back_and_a_long_title_is_shortened() {
    let mut app = settings();
    app.resize(130, 300);
    app.click(Role::Button, "Network settings");
    app.settle();
    let [_, _, back_width, _] =
        app.find(Role::Button, "Back to Settings").place().expect("Back shows");
    assert!(back_width < 90, "the button shows only Back: {back_width}");
    let [_, _, title_width, _] = app.find(Role::Heading, "Network").place().expect("title shows");
    assert!(title_width <= 130, "the title stays inside the header: {title_width}");
}

/// A stack two pages deep whose path cannot be changed.
struct Held;

impl Held {
    #[allow(clippy::unused_self)]
    fn page(&self, _: &Topic) -> Page<Cmd> {
        Page::new(Text::verbatim("Held"), text(Text::verbatim("Nothing moves")))
    }
}

impl Component for Held {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        // The window asks about the commands its own view holds, not those
        // of a page built after it, so Back's is held here too.
        col![
            button(Cmd::GoTo(vec![Topic::Home])),
            pages(&[Topic::Home, Topic::Network], Cmd::GoTo, Held::page)
        ]
        .into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<Held>) {}

    fn command_state(&self, _: &Cmd) -> CommandState {
        CommandState::unavailable(Text::verbatim("The path is held"))
    }
}

#[test]
fn a_back_whose_path_cannot_change_reads_as_disabled_with_its_reason() {
    let mut app = TestApp::showing(Held);
    app.settle();
    let back = app.find(Role::Button, "Back to Held");
    assert!(!back.is_enabled(), "Back reads as enabled");
    assert_eq!(back.reason(), "The path is held");
}
