// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The emoji and symbols picker, driven as a person drives it: Ctrl+.
//! opens it beside the caret of a text control (a stand-in that takes
//! commits and offers `EmojiAndSymbols`, as a text control does), typing
//! finds, the arrows move, Enter picks, Escape closes; and
//! `cx.pick_emoji` opens it for a command, which hears the pick.

use std::cell::RefCell;
use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, Size};

use crate::CommandState;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::emoji::{Tone, data};
use crate::render::Painter;
use crate::standard::Standard;
use crate::testing::{Direction, TestApp};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Capitalize, Constraints, Content, Event, EventCx, Focus, Handled,
    LayoutCx, PaintCx, SubmitLabel, TextInputState, UpdateCx,
};
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{Attributes, Commands, Component, Cx, Origin, Text, Url, button, col};

thread_local! {
    /// What the stand-in control was committed, in order.
    static COMMITTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The answers `Chat::Reacted` got, each with the origin of its chain.
    static REACTED: RefCell<Vec<(Option<String>, Origin)>> = const { RefCell::new(Vec::new()) };
}

fn committed() -> Vec<String> {
    COMMITTED.with_borrow_mut(std::mem::take)
}

fn reacted() -> Vec<(Option<String>, Origin)> {
    REACTED.with_borrow_mut(std::mem::take)
}

/// A control that takes typed text, says where its caret is, and offers
/// the picker.
struct StandIn;

impl ElementKind for StandIn {
    fn name(&self) -> &'static str {
        "stand-in"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(StandInWidget)
    }
}

struct StandInWidget;

impl AnyWidget for StandInWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(200.0, 24.0))
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Commit(text) = event else { return Handled::No };
        COMMITTED.with_borrow_mut(|committed| committed.push(text.clone()));
        Handled::Yes
    }

    fn text_input(&self) -> Option<TextInputState> {
        Some(TextInputState {
            surrounding: String::new(),
            cursor: 0..0,
            content: Content::Text,
            capitalize: Capitalize::Sentences,
            autocorrect: true,
            submit: SubmitLabel::Return,
            multiline: false,
            composing: false,
            caret: Rect::new(Point::new(40.0, 2.0), Size::new(1.0, 20.0)),
        })
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        vec![(Standard::EmojiAndSymbols, CommandState::available())]
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::TextField);
        node.set_name(Text::verbatim("Note"));
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Chat {
    React,
    Reacted(Option<String>),
    Swap,
}

impl Commands for Chat {
    fn id(&self) -> &'static str {
        match self {
            Chat::React => "chat.react",
            Chat::Reacted(_) => "chat.reacted",
            Chat::Swap => "chat.swap",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            Chat::React => Some(Text::verbatim("React")),
            Chat::Reacted(_) | Chat::Swap => None,
        }
    }
}

/// A text control and a button that asks for a reaction.
#[derive(Default)]
struct Window;

impl Component for Window {
    type Command = Chat;

    fn view(&self) -> Element<Chat> {
        let note = Element::new(Kind::Widget(Rc::new(StandIn)), Vec::new(), false);
        col![note, button(Chat::React)].into_element()
    }

    fn run(&mut self, command: Chat, cx: &mut Cx<Window>) {
        match command {
            Chat::React => cx.pick_emoji(Chat::Reacted),
            Chat::Reacted(text) => {
                let origin = cx.origin().clone();
                REACTED.with_borrow_mut(|reacted| reacted.push((text, origin)));
            }
            Chat::Swap => {}
        }
    }
}

/// A window whose text control is another one after `Chat::Swap`.
#[derive(Default)]
struct Swapping {
    swapped: bool,
}

impl Component for Swapping {
    type Command = Chat;

    fn view(&self) -> Element<Chat> {
        let note = Element::new(Kind::Widget(Rc::new(StandIn)), Vec::new(), false);
        col![note.key(self.swapped), button(Chat::React)].into_element()
    }

    fn run(&mut self, command: Chat, _cx: &mut Cx<Swapping>) {
        if command == Chat::Swap {
            self.swapped = true;
        }
    }
}

fn app() -> TestApp {
    committed();
    reacted();
    TestApp::showing(Window)
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

fn open(app: &mut TestApp) {
    app.press("Ctrl+.");
    app.expect(Role::Dialog, "Emoji & Symbols");
}

#[test]
fn the_shortcut_opens_the_picker_with_its_search_field_focused() {
    let mut app = app();
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    open(&mut app);
    assert_eq!(focused(&mut app).as_deref(), Some("Search emoji and symbols"));
    app.expect(Role::Heading, "Smileys & Emotion");
    app.expect(Role::ListItem, "grinning face");
}

#[test]
fn the_shortcut_does_nothing_when_the_focus_is_not_in_a_text_control() {
    let mut app = app();
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("React"));
    app.press("Ctrl+.");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
}

#[test]
fn the_shortcut_held_down_opens_the_picker_once_and_leaves_it_open() {
    let mut app = app();
    app.hold("Ctrl+.", 3);
    app.expect(Role::Dialog, "Emoji & Symbols");
}

#[test]
fn the_shortcut_pressed_again_closes_the_picker() {
    let mut app = app();
    open(&mut app);
    app.press("Ctrl+.");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), Vec::<String>::new());
}

#[test]
fn an_emoji_is_not_typed_into_another_control_when_the_one_it_was_for_is_gone() {
    committed();
    let mut app = TestApp::showing(Swapping::default());
    open(&mut app);
    app.run(Chat::Swap);
    app.expect(Role::Dialog, "Emoji & Symbols");
    app.press("Enter");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), Vec::<String>::new());
}

#[test]
fn enter_commits_the_choice_to_the_control_and_gives_it_the_focus_back() {
    let mut app = app();
    open(&mut app);
    app.press("Enter");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), ["😀"]);
    assert_eq!(focused(&mut app).as_deref(), Some("Note"));
}

#[test]
fn escape_closes_the_picker_and_commits_nothing() {
    let mut app = app();
    open(&mut app);
    app.press("Escape");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), Vec::<String>::new());
    assert_eq!(focused(&mut app).as_deref(), Some("Note"));
}

#[test]
fn typing_finds_emoji_by_name_and_by_keyword() {
    let mut app = app();
    open(&mut app);
    app.type_text("wave");
    app.expect(Role::ListItem, "waving hand");
    app.expect_none(Role::ListItem, "grinning face");
    assert_eq!(app.find(Role::SearchField, "Search emoji and symbols").value(), "wave");
    app.press("Backspace");
    app.press("Backspace");
    app.press("Backspace");
    app.press("Backspace");
    app.expect(Role::ListItem, "grinning face");
    app.type_text("bye");
    app.expect(Role::ListItem, "waving hand");
}

#[test]
fn a_query_that_finds_nothing_says_so() {
    let mut app = app();
    open(&mut app);
    app.type_text("qqqq");
    app.expect(Role::Label, "No emoji or symbol matches.");
    app.press("Enter");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), Vec::<String>::new());
}

#[test]
fn symbols_are_found_by_their_unicode_names_too() {
    let mut app = app();
    open(&mut app);
    app.type_text("rightwards arrow");
    app.press("Enter");
    assert_eq!(committed(), ["→"]);
}

#[test]
fn the_arrow_keys_move_the_choice_along_a_line_and_between_lines() {
    let mut app = app();
    open(&mut app);
    app.press("Right");
    app.press("Enter");
    assert_eq!(committed(), ["😃"]);
    // The person's recent picks head the list now: from the first of them,
    // Down reaches the first emoji of the first group.
    open(&mut app);
    app.press("Down");
    app.press("Enter");
    assert_eq!(committed(), ["😀"]);
    // Two picks are recent: Down, Right and Up land on the second of them.
    open(&mut app);
    app.press("Down");
    app.press("Right");
    app.press("Up");
    app.press("Enter");
    assert_eq!(committed(), ["😃"]);
}

#[test]
fn the_reader_is_told_the_name_of_each_emoji_the_choice_moves_to() {
    let mut app = app();
    open(&mut app);
    app.press("Right");
    app.press("Right");
    app.press("End");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    let last = data().entries().last().map(|entry| entry.name);
    assert_eq!(said.len(), 3, "{said:?}");
    assert_eq!(said[0], "grinning face with big eyes");
    assert_eq!(Some(said[2].as_str()), last);
}

#[test]
fn home_and_end_choose_the_first_and_the_last_cell() {
    let mut app = app();
    open(&mut app);
    app.press("End");
    app.press("Enter");
    let last = data().entries().last().map(|entry| entry.text(Tone::Plain));
    assert_eq!(committed(), [last.unwrap_or_default()]);
    open(&mut app);
    app.press("End");
    app.press("Home");
    app.press("Enter");
    assert_eq!(committed().len(), 1);
}

#[test]
fn the_right_arrow_moves_toward_the_start_in_a_right_to_left_window() {
    let mut app = app();
    app.set_direction(Direction::RightToLeft);
    open(&mut app);
    app.press("Left");
    app.press("Enter");
    assert_eq!(committed(), ["😃"]);
}

#[test]
fn a_pick_is_listed_first_as_recent_the_next_time() {
    let mut app = app();
    open(&mut app);
    app.expect_none(Role::Heading, "Recent");
    app.type_text("waving hand");
    app.press("Enter");
    open(&mut app);
    app.expect(Role::Heading, "Recent");
    app.press("Enter");
    assert_eq!(committed(), ["👋", "👋"]);
}

#[test]
fn the_skin_tones_are_one_stop_of_tab_whose_arrows_choose() {
    let mut app = app();
    open(&mut app);
    app.type_text("waving hand");
    app.expect(Role::ListItem, "waving hand");
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("default skin tone"));
    app.press("Right Down");
    assert_eq!(focused(&mut app).as_deref(), Some("medium-light skin tone"));
    app.expect(Role::ListItem, "waving hand: medium-light skin tone");
    assert!(app.find(Role::RadioButton, "medium-light skin tone").is_checked());
    assert!(!app.find(Role::RadioButton, "default skin tone").is_checked());
    app.press("Up");
    app.expect(Role::ListItem, "waving hand: light skin tone");
    // The tones end where they begin: an arrow past an end stays.
    app.press("Left Left");
    assert_eq!(focused(&mut app).as_deref(), Some("default skin tone"));
    app.press("Right Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Search emoji and symbols"));
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("light skin tone"));
    app.press("Enter");
    assert_eq!(committed(), ["👋🏻"]);
}

#[test]
fn the_picker_passes_the_screen_readers_rules() {
    let mut app = app();
    open(&mut app);
    app.check_accessibility();
    // A recent pick shows again in its group, and the two read apart.
    app.press("Enter");
    open(&mut app);
    app.expect(Role::Heading, "Recent");
    app.check_accessibility();
}

#[test]
fn the_skin_tone_is_kept_for_the_next_time_the_picker_opens() {
    let mut app = app();
    open(&mut app);
    app.click(Role::RadioButton, "dark skin tone");
    app.press("Escape");
    open(&mut app);
    assert!(app.find(Role::RadioButton, "dark skin tone").is_checked());
    app.type_text("waving hand");
    app.press("Enter");
    assert_eq!(committed(), ["👋🏿"]);
}

#[test]
fn an_emoji_without_skin_tones_is_the_same_in_every_tone() {
    let mut app = app();
    open(&mut app);
    app.press("Tab Right Tab");
    app.type_text("grinning face");
    app.expect(Role::ListItem, "grinning face");
    app.press("Enter");
    assert_eq!(committed(), ["😀"]);
}

#[test]
fn a_click_on_a_cell_commits_it() {
    let mut app = app();
    open(&mut app);
    app.click(Role::ListItem, "grinning face");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), ["😀"]);
}

#[test]
fn a_click_outside_the_panel_closes_the_picker() {
    let mut app = app();
    open(&mut app);
    app.click(Role::TextField, "Note");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), Vec::<String>::new());
}

#[test]
fn the_picker_works_at_twice_the_text_size() {
    let mut app = app();
    app.set_text_size(200);
    open(&mut app);
    app.click(Role::ListItem, "grinning face");
    assert_eq!(committed(), ["😀"]);
}

#[test]
fn answering_the_picker_picks_as_enter_would() {
    let mut app = app();
    open(&mut app);
    app.answer_emoji_picker("👍");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(committed(), ["👍"]);
    assert_eq!(focused(&mut app).as_deref(), Some("Note"));
}

#[test]
#[should_panic(expected = "the emoji picker is not open")]
fn answering_a_picker_that_is_not_open_is_a_mistake() {
    let mut app = app();
    app.answer_emoji_picker("👍");
}

#[test]
fn pick_emoji_opens_the_picker_and_sends_the_pick() {
    let mut app = app();
    app.run(Chat::React);
    app.expect(Role::Dialog, "Emoji & Symbols");
    assert_eq!(reacted(), []);
    app.answer_emoji_picker("👍");
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(reacted(), [(Some("👍".to_owned()), Origin::Person)]);
    assert_eq!(committed(), Vec::<String>::new());
}

#[test]
fn pick_emoji_sends_none_when_the_person_closes_the_picker() {
    let mut app = app();
    app.run(Chat::React);
    app.press("Escape");
    assert_eq!(reacted(), [(None, Origin::Person)]);
}

#[test]
fn pick_emoji_opens_beside_a_control_that_takes_no_text_too() {
    let mut app = app();
    app.press("Tab");
    app.run(Chat::React);
    app.press("Enter");
    assert_eq!(reacted(), [(Some("😀".to_owned()), Origin::Person)]);
    assert_eq!(focused(&mut app).as_deref(), Some("React"));
}

#[test]
fn pick_emoji_in_a_clients_chain_never_opens_and_sends_none_at_once() {
    let mut app = app();
    let client = Origin::client("Terminal");
    app.send_as(Chat::React, client.clone());
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(reacted(), [(None, client)]);
}

#[test]
fn pick_emoji_in_a_pages_chain_never_opens_and_sends_none_at_once() {
    let mut app = app();
    let page = Origin::page(&Url::parse("https://example.org/chat").unwrap());
    app.send_as(Chat::React, page.clone());
    app.expect_none(Role::Dialog, "Emoji & Symbols");
    assert_eq!(reacted(), [(None, page)]);
}

#[test]
fn pick_emoji_in_the_apps_own_chain_opens() {
    let mut app = app();
    app.send_as(Chat::React, Origin::App);
    app.expect(Role::Dialog, "Emoji & Symbols");
    app.answer_emoji_picker("👍");
    assert_eq!(reacted(), [(Some("👍".to_owned()), Origin::App)]);
}

#[test]
fn pick_emoji_while_the_picker_is_open_sends_none_at_once() {
    let mut app = app();
    open(&mut app);
    app.run(Chat::React);
    assert_eq!(reacted(), [(None, Origin::Person)]);
    app.expect(Role::Dialog, "Emoji & Symbols");
    app.answer_emoji_picker("👍");
    assert_eq!(committed(), ["👍"]);
}

#[test]
fn the_picker_sits_beside_the_caret_of_the_focused_control() {
    let element = Element::<()>::new(Kind::Widget(Rc::new(StandIn)), Vec::new(), false);
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&element.node);
    window.layout(Size::new(300.0, 200.0));
    assert_eq!(window.focused_caret(), None);
    window.focus_first();
    assert_eq!(
        window.focused_caret(),
        Some(Rect::new(Point::new(40.0, 2.0), Size::new(1.0, 20.0)))
    );
    assert_eq!(
        window.focused_place(),
        Some(Rect::new(Point::new(0.0, 0.0), Size::new(300.0, 200.0)))
    );
    let dispatched = window.deliver_focused(&Event::Commit("🙂".to_owned()));
    assert!(dispatched.handled);
    assert_eq!(committed(), ["🙂"]);
}

/// Opens the picker, and gives the place of its popup and of the caret of
/// the control it was opened beside, in points.
fn picker_and_caret(app: &mut TestApp) -> (dukui_platform::Area, Rect) {
    let caret = app.caret().expect("the control has a caret");
    open(app);
    let (_, place) = app.surfaces()[0];
    (place.expect("the popup was placed"), caret)
}

#[test]
fn the_picker_goes_under_the_caret_from_its_start_edge() {
    let mut app = app();
    let (place, caret) = picker_and_caret(&mut app);
    assert_eq!(f64::from(place.x), caret.left());
    assert_eq!(f64::from(place.y), caret.bottom() + 6.0);
}

#[test]
fn the_picker_goes_over_the_caret_when_there_is_no_room_under_it() {
    let mut app = app();
    // The window's top is 400 points down a screen 600 tall: the picker is
    // 355 tall, and fits over the caret but not under it.
    app.set_screen(0, 400, 1000, 600);
    let (place, caret) = picker_and_caret(&mut app);
    assert!(
        f64::from(place.y) + f64::from(place.height) <= caret.top(),
        "over the caret: {place:?} against {caret:?}"
    );
}

#[test]
fn a_picker_that_reads_right_to_left_ends_at_the_carets_far_edge() {
    let mut app = app();
    app.set_direction(Direction::RightToLeft);
    let (place, caret) = picker_and_caret(&mut app);
    assert_eq!(f64::from(place.x) + f64::from(place.width), caret.right());
}

mod between_runs {
    //! What the picker remembers is there in the app's next run.

    use std::fs;

    use super::{StandIn, committed};
    use crate::access::Role;
    use crate::element::{Element, IntoElement, Kind};
    use crate::testing::{Ending, TestApp};
    use crate::{App, Attributes, Commands, Component, Cx, Text, Window, button, col};

    use std::rc::Rc;

    #[derive(Clone, Debug, PartialEq)]
    struct OpenPrivate;

    impl Commands for OpenPrivate {
        fn id(&self) -> &'static str {
            "note.private"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }

        fn message(&self) -> Option<Text> {
            Some(Text::verbatim("Private"))
        }
    }

    #[derive(Default)]
    struct Notes;

    impl Component for Notes {
        type Command = OpenPrivate;

        fn view(&self) -> Element<OpenPrivate> {
            let note = Element::new(Kind::Widget(Rc::new(StandIn)), Vec::new(), false);
            col![note, button(OpenPrivate)].into_element()
        }

        fn run(&mut self, _: OpenPrivate, cx: &mut Cx<Notes>) {
            cx.open_window(Window::new(Notes).private());
        }
    }

    fn notes() -> App {
        App::new("org.example.notes").window(Notes::default)
    }

    /// Opens the picker, and picks what `keys` lead to.
    fn pick(app: &mut TestApp, keys: &str) -> Vec<String> {
        app.press("Ctrl+.");
        app.expect(Role::Dialog, "Emoji & Symbols");
        app.press(keys);
        committed()
    }

    #[test]
    fn a_pick_is_first_among_the_recents_and_the_tone_comes_back_after_a_restart() {
        committed();
        let mut app = TestApp::new(notes());
        app.press("Tab Shift+Tab");
        assert_eq!(pick(&mut app, "Right Enter"), ["😃"]);
        app.press("Ctrl+.");
        for letter in ["w", "a", "v", "i", "n", "g"] {
            app.press(letter);
        }
        // Two tones along from the plain one.
        app.press("Tab Right Right Escape");

        let mut app = app.restarted(Ending::Quit, notes());
        assert_eq!(pick(&mut app, "Enter"), ["😃"]);
        app.press("Ctrl+.");
        app.expect(Role::Heading, "Recent");
        for letter in ["w", "a", "v", "i", "n", "g"] {
            app.press(letter);
        }
        app.press("Enter");
        assert_eq!(committed(), ["👋🏼"]);
    }

    #[test]
    fn a_private_windows_picks_and_tone_are_not_kept() {
        committed();
        let mut app = TestApp::new(notes());
        app.click(Role::Button, "Private");
        app.window(1);
        assert_eq!(pick(&mut app, "Tab Right Tab Right Enter"), ["😃"]);
        app.window(0);
        app.press("Ctrl+.");
        app.expect_none(Role::Heading, "Recent");
        app.press("Escape");
        let folder = app.data_folder().join(".dukui");
        let app = app.restarted(Ending::Quit, notes());
        assert!(!folder.join("emoji.toml").exists());
        drop(app);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_empty_one_and_a_long_one_is_cut() {
        committed();
        for (file, first) in [
            ("this is no TOML [", "😀".to_owned()),
            ("recent = 7\ntone = \"mauve\"", "😀".to_owned()),
            (&format!("recent = [\"{}\", \"\", \"🙂\"]", "x".repeat(1_000)), "🙂".to_owned()),
        ] {
            let mut app = TestApp::new(notes());
            let folder = app.data_folder().join(".dukui");
            fs::create_dir_all(&folder).expect("the test's own folder");
            fs::write(folder.join("emoji.toml"), file).expect("the test writes its own file");
            assert_eq!(pick(&mut app, "Enter"), [first]);
        }
    }
}
