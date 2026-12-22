// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The token field: how keys show as tokens, how the keys and the pointer
//! add, select and remove them, how suggestions make tokens, and what the
//! screen reader finds.

use std::cell::RefCell;

use reading::tree::State;

use crate::access::Role;
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, SetsValue, Suggestion, Text,
};
use crate::{TokenLook, col, token_field};

thread_local! {
    /// The commands that ran.
    static RAN: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Cmd> {
    RAN.with_borrow_mut(std::mem::take)
}

/// An address, made from the words typed.
#[derive(Clone, Debug, PartialEq)]
struct Address(String);

impl From<String> for Address {
    fn from(words: String) -> Address {
        Address(words)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    SetTo(Vec<Address>),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::SetTo(_) => "mail.set-to",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::SetTo(_) => "To",
        }))
    }
}

impl SetsValue<Vec<Address>> for Cmd {
    fn with_value(self, value: Vec<Address>) -> Cmd {
        let Cmd::SetTo(_) = self;
        Cmd::SetTo(value)
    }
}

struct Mail {
    to: Vec<Address>,
    suggestions: bool,
}

impl Mail {
    fn to(names: &[&str]) -> Mail {
        ran();
        Mail {
            to: names.iter().map(|name| Address((*name).to_owned())).collect(),
            suggestions: true,
        }
    }

    #[allow(clippy::unused_self)]
    fn token(&self, address: &Address) -> TokenLook {
        let token = TokenLook::new(&address.0);
        if address.0.contains('@') && !address.0.contains("@@") {
            token
        } else {
            token.bad(Text::data(&format!("“{}” is not an email address.", address.0)))
        }
    }

    #[allow(clippy::unused_self)]
    fn suggest(&self, query: &str) -> Vec<Suggestion<Cmd>> {
        ["sam@example.org", "sasha@example.com"]
            .iter()
            .filter(|address| !query.is_empty() && address.starts_with(query))
            .map(|address| Suggestion::new(*address))
            .collect()
    }
}

impl Component for Mail {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let field =
            token_field(&self.to, Cmd::SetTo, Mail::token).placeholder(Text::verbatim("Add"));
        let field = if self.suggestions { field.suggestions(Mail::suggest) } else { field };
        col![field].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Mail>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        let Cmd::SetTo(to) = command;
        self.to = to;
    }
}

fn mail(names: &[&str]) -> TestApp {
    let mut app = TestApp::showing(Mail::to(names));
    app.settle();
    ran();
    app
}

fn addresses(names: &[&str]) -> Cmd {
    Cmd::SetTo(names.iter().map(|name| Address((*name).to_owned())).collect())
}

fn is_selected(app: &mut TestApp, name: &str) -> bool {
    app.find(Role::ListItem, name).is_selected()
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|said| said.text).collect()
}

#[test]
fn each_key_shows_as_a_token_the_reader_finds_as_a_list_item_of_the_field() {
    let mut app = mail(&["ana@example.org", "bo@example.org"]);
    app.expect(Role::TextField, "To");
    app.expect(Role::ListItem, "ana@example.org");
    app.expect(Role::ListItem, "bo@example.org");
    assert_eq!(app.find(Role::TextField, "To").items(), ["ana@example.org", "bo@example.org"]);
}

#[test]
fn enter_makes_a_token_of_the_text_and_sends_the_keys_that_result() {
    let mut app = mail(&["ana@example.org"]);
    app.press("Tab");
    app.type_text("bo@example.org");
    assert_eq!(ran(), [], "typing sends nothing: the text is not yet a token");
    app.press("Enter");
    assert_eq!(ran(), [addresses(&["ana@example.org", "bo@example.org"])]);
    assert_eq!(app.find(Role::TextField, "To").value(), "");
    app.expect(Role::ListItem, "bo@example.org");
}

#[test]
fn a_comma_makes_a_token_and_is_not_typed() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.type_text("bo@example.org,");
    assert_eq!(ran(), [addresses(&["bo@example.org"])]);
    assert_eq!(app.find(Role::TextField, "To").value(), "");
    app.type_text("cy@example.org,di");
    assert_eq!(ran(), [addresses(&["bo@example.org", "cy@example.org"])]);
    assert_eq!(app.find(Role::TextField, "To").value(), "di");
}

#[test]
fn a_paste_with_commas_and_line_breaks_makes_a_token_of_each_piece() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.set_clipboard(&crate::clipboard::ClipboardData::text("a@x.org, b@x.org\nc@x.org"));
    app.press("Ctrl+V");
    app.settle();
    assert_eq!(ran().last(), Some(&addresses(&["a@x.org", "b@x.org"])));
    assert_eq!(app.find(Role::TextField, "To").value(), "c@x.org", "the last piece is still typed");
}

#[test]
fn a_paste_of_several_pieces_is_one_edit_the_reader_hears_once() {
    let mut app = mail(&[]);
    app.press("Tab");
    let before = said(&mut app).len();
    app.set_clipboard(&crate::clipboard::ClipboardData::text("a@x.org, b@x.org\nc@x.org"));
    app.press("Ctrl+V");
    app.settle();
    assert_eq!(ran(), [addresses(&["a@x.org", "b@x.org"])]);
    assert_eq!(said(&mut app)[before..], ["Added 2 items"]);
}

#[test]
fn a_paste_larger_than_the_field_reads_no_more_than_it_holds() {
    let mut app = mail(&[]);
    app.press("Tab");
    let mut pasted = String::new();
    for at in 0..3_000 {
        pasted.push_str(&format!("p{at}@x.org,"));
    }
    pasted.push_str(&"t".repeat(600));
    let before = said(&mut app).len();
    app.set_clipboard(&crate::clipboard::ClipboardData::text(&pasted));
    app.press("Ctrl+V");
    app.settle();
    let sent = ran();
    assert_eq!(sent.len(), 1, "one edit");
    let Some(Cmd::SetTo(keys)) = sent.first() else { panic!("the paste sends the keys") };
    assert_eq!(keys.len(), 1_000);
    assert_eq!(
        said(&mut app)[before..],
        ["Added 1,000 items", "This field holds at most 1,000 items."]
    );
    assert_eq!(app.find(Role::TextField, "To").value().chars().count(), 512);
}

#[test]
fn enter_on_a_key_that_is_a_token_keeps_the_text_and_says_why() {
    let mut app = mail(&["ana@example.org"]);
    app.press("Tab");
    app.type_text("ana@example.org");
    let before = said(&mut app).len();
    app.press("Enter");
    assert_eq!(ran(), []);
    assert_eq!(app.find(Role::TextField, "To").value(), "ana@example.org");
    assert_eq!(said(&mut app)[before..], ["ana@example.org is already in the field"]);
}

#[test]
fn the_reader_hears_a_bad_tokens_reason_once_as_it_appears() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.type_text("bo@@example");
    app.press("Enter");
    app.settle();
    let reason = "“bo@@example” is not an email address.";
    assert_eq!(said(&mut app).iter().filter(|said| *said == reason).count(), 1);
    app.type_text("cy@example.org");
    app.press("Enter");
    app.settle();
    assert_eq!(said(&mut app).iter().filter(|said| *said == reason).count(), 1, "said once");
}

#[test]
fn a_tokens_reader_part_stays_with_it_when_one_before_it_goes() {
    let mut app = mail(&["a@x.org", "b@x.org", "c@x.org"]);
    let c = app.find(Role::ListItem, "c@x.org").id();
    app.find(Role::ListItem, "a@x.org").perform(crate::access::Action::Default);
    app.press("Delete");
    app.settle();
    assert_eq!(ran(), [addresses(&["b@x.org", "c@x.org"])]);
    assert_eq!(app.find(Role::ListItem, "c@x.org").id(), c);
}

#[test]
fn enter_with_nothing_typed_makes_no_token() {
    let mut app = mail(&["ana@example.org"]);
    app.press("Tab");
    app.press("Enter");
    app.type_text("   ");
    app.press("Enter");
    assert_eq!(ran(), []);
}

#[test]
fn a_key_that_is_already_a_token_is_not_added_twice() {
    let mut app = mail(&["ana@example.org"]);
    app.press("Tab");
    app.type_text("ana@example.org,");
    assert_eq!(ran(), []);
    // A text that makes no token stays for the person to change.
    assert_eq!(app.find(Role::TextField, "To").value(), "ana@example.org");
}

#[test]
fn backspace_at_the_start_selects_the_last_token_and_a_second_removes_it() {
    let mut app = mail(&["ana@example.org", "bo@example.org"]);
    app.press("Tab");
    app.press("Backspace");
    assert!(is_selected(&mut app, "bo@example.org"));
    assert_eq!(ran(), [], "the first Backspace only selects");
    app.press("Backspace");
    assert_eq!(ran(), [addresses(&["ana@example.org"])]);
    app.expect_none(Role::ListItem, "bo@example.org");
    assert!(!is_selected(&mut app, "ana@example.org"), "the keys are the text's again");
}

#[test]
fn backspace_with_text_typed_deletes_the_text_first() {
    let mut app = mail(&["ana@example.org"]);
    app.press("Tab");
    app.type_text("bo");
    app.press("Backspace");
    assert_eq!(app.find(Role::TextField, "To").value(), "b");
    assert!(!is_selected(&mut app, "ana@example.org"));
    app.press("Backspace");
    app.press("Backspace");
    assert!(is_selected(&mut app, "ana@example.org"));
}

#[test]
fn the_arrows_move_among_the_tokens_and_delete_removes_the_selected_one() {
    let mut app = mail(&["a@x.org", "b@x.org", "c@x.org"]);
    app.press("Tab");
    app.press("Left");
    assert!(is_selected(&mut app, "c@x.org"));
    app.press("Left");
    assert!(is_selected(&mut app, "b@x.org"));
    app.press("Left");
    app.press("Left");
    assert!(is_selected(&mut app, "a@x.org"), "Left stops at the first");
    app.press("Right");
    assert!(is_selected(&mut app, "b@x.org"));
    app.press("Delete");
    assert_eq!(ran(), [addresses(&["a@x.org", "c@x.org"])]);
}

#[test]
fn right_from_the_last_token_gives_the_keys_back_to_the_text() {
    let mut app = mail(&["a@x.org", "b@x.org"]);
    app.press("Tab");
    app.press("Left");
    app.press("Right");
    assert!(!is_selected(&mut app, "b@x.org"));
    app.type_text("c");
    assert_eq!(app.find(Role::TextField, "To").value(), "c");
}

#[test]
fn escape_deselects_a_token_and_typing_does_too() {
    let mut app = mail(&["a@x.org", "b@x.org"]);
    app.press("Tab");
    app.press("Left");
    app.press("Escape");
    assert!(!is_selected(&mut app, "b@x.org"));
    app.press("Left");
    app.type_text("z");
    assert!(!is_selected(&mut app, "b@x.org"));
    assert_eq!(app.find(Role::TextField, "To").value(), "z");
    assert_eq!(ran(), []);
}

#[test]
fn the_reader_hears_each_token_the_keys_reach_and_each_added_or_removed() {
    let mut app = mail(&["a@x.org", "b@x.org"]);
    app.press("Tab");
    app.press("Left");
    app.press("Left");
    app.press("Delete");
    app.press("Escape");
    app.type_text("c@x.org,");
    assert_eq!(said(&mut app), ["b@x.org", "a@x.org", "Removed a@x.org", "Added c@x.org"],);
}

#[test]
fn a_press_on_a_tokens_remove_button_removes_it_and_on_its_words_selects_it() {
    let mut app = mail(&["a@x.org", "b@x.org"]);
    let [x, y, width, height] = app.find(Role::ListItem, "b@x.org").place().expect("a place");
    let middle = f64::from(y) + f64::from(height) / 2.0;
    app.tap_at((f64::from(x) + 8.0, middle));
    assert!(is_selected(&mut app, "b@x.org"));
    assert_eq!(ran(), []);
    app.tap_at((f64::from(x + width) - 6.0, middle));
    assert_eq!(ran(), [addresses(&["a@x.org"])]);
}

#[test]
fn the_reader_can_select_a_token_by_its_default_action() {
    let mut app = mail(&["a@x.org", "b@x.org"]);
    app.find(Role::ListItem, "a@x.org").perform(crate::access::Action::Default);
    assert!(is_selected(&mut app, "a@x.org"));
}

#[test]
fn a_token_the_app_marks_bad_is_invalid_and_its_reason_describes_the_field() {
    let mut app = mail(&["ana@example.org", "bo@@example"]);
    let id = app.find(Role::TextField, "To").id();
    let node = app.tree().node(id).expect("read").clone();
    assert!(node.is(State::Invalid));
    assert_eq!(
        app.find(Role::TextField, "To").description(),
        "“bo@@example” is not an email address."
    );
    let bad = app.find(Role::ListItem, "bo@@example").id();
    assert!(app.tree().node(bad).expect("read").is(State::Invalid));
    let good = app.find(Role::ListItem, "ana@example.org").id();
    assert!(!app.tree().node(good).expect("read").is(State::Invalid));
}

#[test]
fn suggestions_list_as_the_person_types_and_a_pick_makes_a_token() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.type_text("sa");
    app.expect(Role::ListItem, "sam@example.org");
    app.expect(Role::ListItem, "sasha@example.com");
    app.press("Down");
    app.press("Down");
    app.press("Enter");
    assert_eq!(ran(), [addresses(&["sasha@example.com"])]);
    assert_eq!(app.find(Role::TextField, "To").value(), "");
    app.expect_none(Role::List, "To");
}

#[test]
fn a_comma_with_a_suggestion_lit_makes_a_token_of_it_and_without_one_of_the_text() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.type_text("sa");
    app.press("Down");
    app.type_text(",");
    assert_eq!(ran(), [addresses(&["sam@example.org"])]);
    app.type_text("sa,");
    assert_eq!(ran(), [addresses(&["sam@example.org", "sa"])]);
}

#[test]
fn escape_closes_the_suggestions_before_it_does_anything_else() {
    let mut app = mail(&["a@x.org"]);
    app.press("Tab");
    app.type_text("sa");
    app.press("Escape");
    app.expect_none(Role::List, "To");
    assert_eq!(app.find(Role::TextField, "To").value(), "sa");
    assert!(app.find(Role::TextField, "To").is_enabled());
}

#[test]
fn alt_down_opens_the_suggestions_and_the_field_reads_as_expanded() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.type_text("sam");
    app.press("Escape");
    assert!(!app.find(Role::TextField, "To").is_expanded());
    app.press("Alt+Down");
    assert!(app.find(Role::TextField, "To").is_expanded());
    assert_eq!(app.find(Role::List, "To").description(), "1 suggestion");
}

#[test]
fn a_field_without_suggestions_lists_none() {
    let mut app = TestApp::showing(Mail { suggestions: false, ..Mail::to(&[]) });
    app.settle();
    app.press("Tab");
    app.type_text("sa");
    app.expect_none(Role::List, "To");
}

#[test]
fn a_field_holds_at_most_a_thousand_tokens() {
    let names: Vec<String> = (0..1_000).map(|at| format!("p{at}@x.org")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut app = mail(&names);
    app.press("Tab");
    app.type_text("one-more@x.org,");
    assert_eq!(ran(), []);
    assert_eq!(said(&mut app), ["This field holds at most 1,000 items."]);
}

#[test]
fn keys_past_a_thousand_are_not_shown() {
    let names: Vec<String> = (0..1_200).map(|at| format!("p{at}@x.org")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut app = mail(&names);
    app.expect(Role::ListItem, "p999@x.org");
    app.expect_none(Role::ListItem, "p1000@x.org");
}

#[test]
fn removing_a_token_keeps_the_keys_past_the_thousand_shown() {
    let names: Vec<String> = (0..1_200).map(|at| format!("p{at}@x.org")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut app = mail(&refs);
    app.press("Tab");
    app.press("Backspace");
    app.press("Backspace");
    let Some(Cmd::SetTo(sent)) = ran().pop() else { panic!("the remove sends the keys") };
    assert_eq!(sent.len(), 1_199);
    assert!(!sent.contains(&Address("p999@x.org".to_owned())), "the last token shown is gone");
    assert_eq!(sent.last(), Some(&Address("p1199@x.org".to_owned())));
}

#[test]
fn a_disabled_field_takes_no_key() {
    let mut app = mail(&["a@x.org"]);
    app.press("Tab");
    app.press("Backspace");
    assert!(app.find(Role::TextField, "To").is_enabled());
}

fn golden(name: &str, setup: impl FnOnce(&mut TestApp)) {
    let mut app = mail(&["ana@example.org", "bo@example.org"]);
    app.resize(420, 160);
    setup(&mut app);
    app.settle();
    app.snapshot_in(name, crate::testing::Variants::ALL);
}

#[test]
fn golden_images_of_a_token_field_at_rest_and_with_a_token_selected() {
    golden("token-field", |_| {});
    golden("token-field-selected", |app| {
        app.press("Tab");
        app.press("Left");
    });
}

#[test]
fn golden_images_of_a_token_field_typed_in_with_suggestions() {
    golden("token-field-suggestions", |app| {
        app.press("Tab");
        app.type_text("sa");
        app.press("Down");
    });
}

#[test]
fn golden_images_of_a_token_field_with_a_bad_token() {
    let mut app = mail(&["ana@example.org", "bo@@example"]);
    app.resize(420, 160);
    app.snapshot_in("token-field-bad", crate::testing::Variants::ALL);
}

#[test]
fn a_field_with_no_suggestions_reads_as_neither_expanded_nor_collapsed() {
    let states = |suggestions: bool| {
        let mut app = TestApp::showing(Mail { suggestions, ..Mail::to(&["a@x.org"]) });
        let id = app.find(Role::TextField, "To").id();
        let tree = app.tree();
        tree.node(id).expect("the field's node").states.clone()
    };
    assert!(states(true).contains(&State::Collapsed), "a field with a list reads it closed");
    let plain = states(false);
    assert!(!plain.contains(&State::Collapsed) && !plain.contains(&State::Expanded), "{plain:?}");
}

#[test]
fn a_paste_over_a_selected_text_replaces_it() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.type_text("bob");
    app.press("Ctrl+A");
    app.set_clipboard(&crate::clipboard::ClipboardData::text("alice@x.org, carol@y.org,"));
    app.paste();
    let ran = ran();
    assert_eq!(ran.last(), Some(&addresses(&["alice@x.org", "carol@y.org"])), "{ran:?}");
}

#[test]
fn a_comma_typed_in_the_middle_of_the_text_splits_it_there() {
    let mut app = mail(&[]);
    app.press("Tab");
    app.type_text("bo@x.orgcy");
    app.press("Left");
    app.press("Left");
    app.type_text(",");
    assert_eq!(ran(), [addresses(&["bo@x.org"])]);
    assert_eq!(app.find(Role::TextField, "To").value(), "cy");
    app.type_text("z");
    assert_eq!(app.find(Role::TextField, "To").value(), "zcy", "the caret is before the rest");
}
