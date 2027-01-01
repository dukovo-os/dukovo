// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text_field`, `search_field` and `text_area`: what each sends, what a
//! person can do in them, and what the screen reader finds.

use std::time::Duration;

use super::{Account, Command, account, node, ran, said, showing};
use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::controls::field::input::{LAID_OUT, cover};
use crate::testing::TestApp;
use crate::{Component, Cx, Element, IntoElement, text_field};
use dukui_platform::ContentPurpose;
use dukui_render::color::Color;

fn name_is(app: &mut TestApp) -> String {
    app.find(Role::TextField, "Name").value()
}

/// The rows of the name's text as the reader reads them, composition and all.
fn shown(app: &mut TestApp) -> Vec<String> {
    node(app, Role::TextField, "Name").lines
}

fn clipboard_text(app: &mut TestApp) -> Option<String> {
    app.clipboard().and_then(|data| data.as_text().map(str::to_owned))
}

#[test]
fn typing_sends_the_text_so_far_on_every_change() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    ran();
    app.type_text("Ada");
    assert_eq!(name_is(&mut app), "Ada");
    assert_eq!(
        ran(),
        [
            Command::SetName("A".into()),
            Command::SetName("Ad".into()),
            Command::SetName("Ada".into()),
        ]
    );
}

#[test]
fn the_keys_of_a_line_move_and_delete_by_character_and_word() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada Lovelace");
    app.press("Home");
    app.press("Delete");
    assert_eq!(name_is(&mut app), "da Lovelace");
    app.press("End");
    app.press("Backspace");
    assert_eq!(name_is(&mut app), "da Lovelac");
    app.press("Ctrl+Left");
    app.press("Ctrl+Backspace");
    assert_eq!(name_is(&mut app), "Lovelac");
    app.press("End");
    app.press("Left");
    app.press("Shift+Home");
    app.press("Backspace");
    assert_eq!(name_is(&mut app), "c");
}

#[test]
fn the_reader_gets_the_role_the_text_and_the_selection() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.press("Shift+Left");
    let read = node(&mut app, Role::TextField, "Name");
    assert_eq!(read.value, "Ada");
    assert_eq!(read.selection, Some([0, 3, 0, 2]));
    assert_eq!(read.caret, Some([0, 2]));
}

#[test]
fn an_empty_field_shows_its_placeholder_to_the_reader() {
    let mut app = account();
    let read = node(&mut app, Role::TextField, "Name");
    assert_eq!(read.description, "Your name");
    assert_eq!(read.value, "");
}

#[test]
fn a_composition_is_shown_underlined_and_committed_in_its_place() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("A");
    app.compose("に");
    assert_eq!(shown(&mut app), ["Aに"]);
    assert_eq!(name_is(&mut app), "A");
    ran();
    app.commit("日");
    assert_eq!(name_is(&mut app), "A日");
    assert_eq!(ran().last(), Some(&Command::SetName("A日".into())));
}

#[test]
fn a_composition_replaced_by_another_is_shown_in_place_of_the_first() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    ran();
    app.compose("に");
    app.compose("にほ");
    assert_eq!(shown(&mut app), ["にほ"]);
    app.compose("");
    assert!(shown(&mut app).is_empty());
    assert!(ran().is_empty());
}

#[test]
fn a_dead_key_and_the_letter_after_it_make_one_accented_letter() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.press_key(&dukui_platform::Key::Other(0xfe51), 40);
    app.type_text("e");
    assert_eq!(name_is(&mut app), "é");
}

#[test]
fn the_input_method_deletes_text_around_the_caret_by_its_bytes() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("naïve");
    app.press("Left");
    app.delete_around("ïv".len(), 1);
    assert_eq!(name_is(&mut app), "na");
}

#[test]
fn pasting_inserts_the_clipboard_and_a_line_field_keeps_one_line() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.set_clipboard(&ClipboardData::text("Ada\r\nLovelace\n"));
    app.paste();
    assert_eq!(name_is(&mut app), "Ada Lovelace ");
}

#[test]
fn copy_cut_and_select_all_use_the_clipboard() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada Lovelace");
    app.press("Ctrl+a");
    app.press("Ctrl+c");
    assert_eq!(clipboard_text(&mut app).as_deref(), Some("Ada Lovelace"));
    assert_eq!(said(&mut app).last().map(String::as_str), Some("Copied"));
    app.press("Home");
    app.press("Shift+Right");
    app.press("Shift+Right");
    app.press("Shift+Right");
    app.press("Ctrl+x");
    assert_eq!(clipboard_text(&mut app).as_deref(), Some("Ada"));
    assert_eq!(name_is(&mut app), " Lovelace");
}

#[test]
fn copy_with_nothing_selected_leaves_the_clipboard_alone() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.set_clipboard(&ClipboardData::text("kept"));
    app.press("Ctrl+c");
    assert_eq!(clipboard_text(&mut app).as_deref(), Some("kept"));
}

#[test]
fn typing_is_undone_as_one_step_named_for_the_command() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.click(Role::TextField, "Bio");
    app.click(Role::TextField, "Name");
    app.type_text("!");
    assert_eq!(app.undo_label(), "Undo Name");
    app.press("Ctrl+z");
    assert_eq!(name_is(&mut app), "Ada");
    assert_eq!(app.undo_label(), "Undo Name");
    app.press("Ctrl+z");
    assert_eq!(name_is(&mut app), "");
    assert_eq!(app.redo_label(), "Redo Name");
}

#[test]
fn a_pause_in_typing_starts_a_new_undo_step() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.advance(Duration::from_millis(1500));
    app.type_text("!");
    app.press("Ctrl+z");
    assert_eq!(name_is(&mut app), "Ada");
}

#[test]
fn a_value_the_view_gives_that_the_field_did_not_make_replaces_the_text() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.click(Role::TextField, "Bio");
    app.press("Ctrl+z");
    assert_eq!(name_is(&mut app), "");
    assert_eq!(app.find(Role::TextField, "Name").value(), "");
}

#[test]
fn selecting_offers_the_primary_selection_and_a_middle_click_pastes_it() {
    let mut app = account();
    app.set_middle_click_paste(true);
    app.click(Role::TextField, "Name");
    app.type_text("Ada Lovelace");
    app.press("Shift+Home");
    assert_eq!(app.primary_selection().as_deref(), Some("Ada Lovelace"));
    app.press("End");
    assert_eq!(app.primary_selection(), None);
    app.offer_primary_selection("Byron");
    app.middle_click(Role::TextField, "Bio");
    app.settle();
    assert_eq!(app.find(Role::TextField, "Bio").value(), "Byron");
}

#[test]
fn nothing_is_offered_while_middle_click_paste_is_off() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.press("Ctrl+a");
    assert_eq!(app.primary_selection(), None);
}

#[test]
fn a_double_click_selects_a_word() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.double_click(Role::TextField, "Name");
    assert_eq!(node(&mut app, Role::TextField, "Name").selection, Some([0, 0, 0, 3]));
}

#[test]
fn a_field_made_selected_opens_with_all_of_its_value_selected() {
    let account = Account { name: "Ada".into(), name_selected: Some(usize::MAX), ..<_>::default() };
    let mut app = showing(account);
    app.type_text("Grace");
    assert_eq!(name_is(&mut app), "Grace");
}

#[test]
fn a_field_opens_with_a_part_of_its_value_selected() {
    let account = Account { name: "é.txt".into(), name_selected: Some(2), ..<_>::default() };
    let mut app = showing(account);
    app.type_text("notes");
    assert_eq!(name_is(&mut app), "notes.txt");
}

#[test]
fn a_field_goes_on_after_what_was_begun_elsewhere() {
    let account = Account { name: "/é".into(), name_goes_on: true, ..<_>::default() };
    let mut app = showing(account);
    app.type_text("tc");
    assert_eq!(name_is(&mut app), "/étc");
}

#[test]
fn the_length_limit_stops_typing_and_pasting_and_says_so() {
    let mut app = showing(Account { max_name: Some(3), ..Account::default() });
    app.click(Role::TextField, "Name");
    app.type_text("Adam");
    assert_eq!(name_is(&mut app), "Ada");
    assert_eq!(said(&mut app).last().map(String::as_str), Some("No more than 3 characters"));
    app.set_clipboard(&ClipboardData::text("xyz"));
    app.paste();
    assert_eq!(name_is(&mut app), "Ada");
    app.press("Home");
    app.press("Shift+Right");
    app.paste();
    assert_eq!(name_is(&mut app), "xda");
}

#[test]
fn enter_submits_and_escape_cancels() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    ran();
    app.press("Enter");
    app.press("Escape");
    assert_eq!(ran(), [Command::Submit, Command::Cancel]);
}

#[test]
fn the_focus_moving_in_and_out_is_sent() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.click(Role::TextField, "Bio");
    assert_eq!(ran(), [Command::NameFocus(true), Command::NameFocus(false)]);
}

#[test]
fn an_error_is_shown_marked_and_announced_once_it_appears() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("A");
    let read = node(&mut app, Role::TextField, "Name");
    assert!(read.states.contains(&reading::tree::State::Invalid));
    assert!(read.description.contains("Too short"));
    assert_eq!(said(&mut app), ["Too short"]);
    app.type_text("d");
    assert_eq!(said(&mut app), ["Too short"]);
    app.type_text("a");
    let read = node(&mut app, Role::TextField, "Name");
    assert!(!read.states.contains(&reading::tree::State::Invalid));
}

#[test]
fn a_search_field_has_a_clear_button_that_empties_it() {
    let mut app = account();
    app.click(Role::SearchField, "Search accounts");
    app.type_text("ada");
    assert_eq!(app.find(Role::SearchField, "Search accounts").value(), "ada");
    ran();
    let [x, y, width, height] = node(&mut app, Role::SearchField, "Search accounts").at.unwrap();
    app.tap_at((f64::from(x + width - 10), f64::from(y + height / 2)));
    assert_eq!(app.find(Role::SearchField, "Search accounts").value(), "");
    assert_eq!(ran(), [Command::SetSearch(String::new())]);
}

#[test]
fn a_text_area_takes_enter_as_a_line_break() {
    let mut app = account();
    app.click(Role::TextField, "Bio");
    app.type_text("one");
    app.press("Enter");
    app.type_text("two");
    assert_eq!(app.find(Role::TextField, "Bio").value(), "one\ntwo");
    assert!(app.told_text_input().is_some_and(|told| told.hints.multiline));
}

#[test]
fn a_line_field_is_told_to_the_input_method_as_one_line() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    let told = app.told_text_input().expect("a field has the focus");
    assert!(!told.hints.multiline);
    assert_eq!(told.purpose, ContentPurpose::Normal);
}

/// A form with a name field in a row, and a field of other contents.
struct Signup;

impl crate::Component for Signup {
    type Command = Command;

    fn view(&self) -> crate::Element<Command> {
        use crate::IntoElement;
        crate::form![
            crate::text_field("", Command::SetName)
                .content(crate::widget::Content::Email)
                .capitalize(crate::widget::Capitalize::Words)
                .autocorrect(false),
            crate::password_field(&crate::Secret::default(), Command::SetPassword)
                .content(crate::widget::Content::NewPassword),
        ]
        .into_element()
    }

    fn run(&mut self, _: Command, _: &mut crate::Cx<Signup>) {}
}

fn signup() -> crate::testing::TestApp {
    let mut app = crate::testing::TestApp::showing(Signup);
    app.settle();
    app
}

#[test]
fn a_field_in_a_form_is_labeled_with_its_commands_label() {
    let mut app = signup();
    app.expect(Role::Label, "Name");
    app.expect(Role::Label, "Password");
}

#[test]
fn what_the_field_holds_is_told_to_the_input_method() {
    let mut app = signup();
    app.click(Role::TextField, "Name");
    let told = app.told_text_input().expect("a field has the focus");
    assert_eq!(told.purpose, ContentPurpose::Email);
    assert!(told.hints.lowercase);
    assert!(told.hints.latin);
    assert!(told.hints.titlecase);
    assert!(!told.hints.spellcheck);
}

#[test]
fn a_new_password_is_hidden_and_never_stored_in_the_input_methods_history() {
    let mut app = signup();
    app.click(Role::PasswordField, "Password");
    let told = app.told_text_input().expect("a field has the focus");
    assert_eq!(told.purpose, ContentPurpose::Password);
    assert!(told.hints.hidden_text);
    assert!(told.hints.sensitive_data);
}

#[test]
fn the_screen_reader_selects_a_range_of_the_text() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.type_text("Ada");
    app.find(Role::TextField, "Name").perform(crate::access::Action::SetSelection(1..3));
    assert_eq!(node(&mut app, Role::TextField, "Name").selection, Some([0, 1, 0, 3]));
}

#[test]
fn the_reader_steps_through_thai_by_the_words_ctrl_arrows_stop_at() {
    use crate::element::IntoElement;
    use crate::layout::Size;
    use crate::window_tree::WindowTree;
    use crate::window_tree::env::Env;

    let thai = "ภาษาไทยง่ายนิดเดียว";
    let view: crate::Element<Command> =
        crate::col![crate::text_area(thai, Command::SetBio)].into_element();
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(300.0, 200.0));
    let area = window.access_nodes().into_iter().next().expect("the text area has a node").node;
    let mut starts = Vec::new();
    let mut at = 0;
    for run in area.text_runs() {
        starts.extend(run.word_starts.iter().map(|start| at + start));
        at += run.text.len();
    }
    assert_eq!(at, thai.len());
    assert_eq!(starts, dukui_text::edit::word_starts(thai));
    assert!(starts.len() > 1, "{starts:?}");
}

#[test]
fn a_text_area_told_to_be_taller_than_its_text_fills_the_room() {
    use crate::controls::tests::{pixel, pixels};
    use crate::element::IntoElement;
    use crate::layout::Size;
    use crate::widget::Length;
    use crate::window_tree::WindowTree;
    use crate::window_tree::env::Env;

    let area = crate::text_area("one\ntwo", Command::SetBio).height(Length::Fill);
    let view: crate::Element<Command> = crate::col![area].into_element();
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(300.0, 200.0));
    let shown = pixels(&mut window, 300, 200);
    // The foot of its box is that of the room it was given.
    assert_ne!(pixel(&shown, 300, 150, 199), pixel(&shown, 300, 150, 190));
}

#[test]
fn the_reader_is_told_a_text_area_holds_several_lines_and_a_field_one() {
    let mut app = account();
    let multiline = reading::tree::State::Multiline;
    assert!(node(&mut app, Role::TextField, "Bio").states.contains(&multiline));
    assert!(!node(&mut app, Role::TextField, "Name").states.contains(&multiline));
}

#[test]
fn a_middle_click_moves_no_cursor_while_middle_click_paste_is_off() {
    let long = "A name long enough to reach past the middle of the field, and on and on";
    let mut app = showing(Account { name: long.to_owned(), ..Account::default() });
    app.click(Role::TextField, "Name");
    app.press("End");
    app.middle_click(Role::TextField, "Name");
    app.type_text("!");
    assert_eq!(name_is(&mut app), format!("{long}!"));
}

#[test]
fn a_drag_offers_the_primary_selection_once_as_it_ends() {
    use crate::element::IntoElement;
    use crate::layout::{Point, Size};
    use crate::widget::{Effect, PointerPhase, pointer};
    use crate::window_tree::WindowTree;
    use crate::window_tree::env::Env;

    let view: crate::Element<Command> =
        crate::col![crate::text_field("hello world", Command::SetName)].into_element();
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(300.0, 100.0));
    let place = window.node(&[0]).expect("the field shows").place;
    let at = |x: f64| Point::new(x, place.center().y);
    let offers = |window: &mut WindowTree| {
        let effects = window.take_effects();
        effects.iter().filter(|(_, effect)| matches!(effect, Effect::PrimarySelection(_))).count()
    };
    window.event(&pointer(PointerPhase::Down, at(place.left() + 2.0)));
    window.event(&pointer(PointerPhase::Move, at(place.left() + 30.0)));
    window.event(&pointer(PointerPhase::Move, at(place.right() - 2.0)));
    assert_eq!(offers(&mut window), 0);
    window.event(&pointer(PointerPhase::Up, at(place.right() - 2.0)));
    assert_eq!(offers(&mut window), 1);
}

/// How many paragraphs a key at the end of a text area that holds `lines`
/// lines lays out.
fn laid_out_by_a_key(lines: usize) -> usize {
    LAID_OUT.set(0);
    let mut app = showing(Account { bio: "A line\n".repeat(lines), ..Account::default() });
    app.click(Role::TextField, "Bio");
    app.press("Ctrl+End");
    app.type_text("x");
    let before = LAID_OUT.get();
    app.type_text("x");
    LAID_OUT.get() - before
}

#[test]
fn a_key_in_a_long_text_area_lays_out_only_the_line_it_is_in() {
    for lines in [100, 5_000] {
        let laid = laid_out_by_a_key(lines);
        assert!((1..=2).contains(&laid), "{laid} of {lines} lines");
    }
}

#[test]
fn a_paste_into_a_field_keeps_only_its_first_part() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.set_clipboard(&ClipboardData::text("é".repeat(100_000)));
    said(&mut app);
    app.press("Ctrl+V");
    app.settle();
    assert_eq!(name_is(&mut app).len(), 64 * 1024);
    let cut = "Only the first part was pasted";
    assert!(said(&mut app).iter().any(|said| said == cut));
    let shown = |app: &mut TestApp| app.find(Role::TextField, "Name").place().expect("it shows")[3];
    let with_note = shown(&mut app);
    app.type_text("x");
    assert!(shown(&mut app) < with_note, "the note under the field goes with the next edit");
}

#[test]
fn the_note_on_a_paste_cut_short_goes_as_the_clear_button_empties_the_field() {
    let mut app = account();
    app.click(Role::SearchField, "Search accounts");
    let tall = |app: &mut TestApp| {
        app.find(Role::SearchField, "Search accounts").place().expect("it shows")[3]
    };
    let plain = tall(&mut app);
    app.set_clipboard(&ClipboardData::text("a".repeat(100_000)));
    app.press("Ctrl+V");
    app.settle();
    let noted = tall(&mut app);
    assert!(noted > plain, "the note shows");
    let [x, y, width, _] = node(&mut app, Role::SearchField, "Search accounts").at.unwrap();
    app.tap_at((f64::from(x + width - 10), f64::from(y + plain / 2)));
    assert_eq!(app.find(Role::SearchField, "Search accounts").value(), "");
    assert_eq!(tall(&mut app), plain, "the note stayed");
}

/// A field for a command.
struct Typed(String);

impl Component for Typed {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        text_field(&self.0, Command::SetName).mono().into_element()
    }

    fn run(&mut self, command: Command, _: &mut Cx<Typed>) {
        if let Command::SetName(name) = command {
            self.0 = name;
        }
    }
}

#[test]
fn every_letter_is_as_wide_as_another_in_a_field_for_a_command() {
    let after = |typed: &str| {
        let mut app = TestApp::showing(Typed(String::new()));
        app.click(Role::TextField, "Name");
        app.type_text(typed);
        app.caret().expect("the field has the keyboard").left()
    };
    assert_eq!(after("iiii"), after("mmmm"));
    assert!(after("iiiii") > after("iiii"));
}

#[test]
fn each_text_has_steps_of_its_own_to_undo_and_redo() {
    for (role, name) in [
        (Role::TextField, "Name"),
        (Role::TextField, "Bio"),
        (Role::SearchField, "Search accounts"),
    ] {
        let mut app = showing(Account { keeps_no_steps: true, ..Account::default() });
        app.click(role, name);
        let text = |app: &mut TestApp| app.find(role, name).value();
        // What the field says of what is in it comes before.
        let last = |app: &mut TestApp| said(app).pop().unwrap_or_default();
        app.type_text("ab");
        app.press("Left");
        app.type_text("c");
        assert_eq!(text(&mut app), "acb", "{name}");
        app.press("Ctrl+Z");
        assert_eq!(text(&mut app), "ab", "{name}: the last run of typing");
        app.press("Ctrl+Z");
        assert_eq!(text(&mut app), "", "{name}");
        said(&mut app);
        app.press("Ctrl+Z");
        assert_eq!(last(&mut app), "There is nothing to undo.", "{name}");
        app.press("Ctrl+Y");
        app.press("Ctrl+Shift+Z");
        assert_eq!(text(&mut app), "acb", "{name}");
        app.press("Ctrl+Y");
        assert_eq!(last(&mut app), "There is nothing to redo.", "{name}");
        app.press("Ctrl+Z");
        app.type_text("d");
        assert_eq!(text(&mut app), "adb", "{name}: at the caret that the step had");
        app.press("Ctrl+Y");
        assert_eq!(last(&mut app), "There is nothing to redo.", "{name}");
    }
}

#[test]
fn a_password_keeps_no_steps_and_says_so() {
    let mut app = showing(Account { keeps_no_steps: true, ..Account::default() });
    app.click(Role::PasswordField, "Password");
    app.type_text("ab");
    ran();
    said(&mut app);
    app.press("Ctrl+Z");
    assert_eq!(said(&mut app), ["There is nothing to undo."]);
    assert!(ran().is_empty());
}

#[test]
fn undo_in_a_text_that_nobody_changed_is_the_windows() {
    let mut app = account();
    let text = |app: &mut TestApp, name: &str| app.find(Role::TextField, name).value();
    app.run(Command::SetName("Ann".into()));
    app.click(Role::TextField, "Bio");
    app.press("Ctrl+Z");
    assert_eq!(text(&mut app, "Name"), "", "a client did it, or a button");
    app.press("Ctrl+Y");
    assert_eq!(text(&mut app, "Name"), "Ann");
}

#[test]
fn undo_in_a_text_that_was_typed_in_undoes_nothing_done_elsewhere() {
    let mut app = showing(Account { keeps_no_steps: true, ..Account::default() });
    app.run(Command::Submit);
    for (role, name) in [(Role::TextField, "Bio"), (Role::PasswordField, "Password")] {
        app.click(role, name);
        app.type_text("ab");
        ran();
        app.press("Ctrl+Z");
        app.press("Ctrl+Z");
        assert!(!ran().contains(&Command::Cancel), "{name}");
    }
    app.click(Role::SearchField, "Search accounts");
    app.press("Ctrl+Z");
    assert_eq!(ran(), [Command::Cancel]);
}

#[test]
fn what_is_selected_has_one_color_whatever_the_text_has_there() {
    let [red, blue, black] = [(255, 0, 0), (0, 0, 255), (0, 0, 0)]
        .map(|(red, green, blue)| Color::rgb8(red, green, blue));
    let parts = || vec![(0..4, red), (6..10, blue)];
    for (selected, all) in [
        (3..3, parts()),
        (1..3, vec![(0..1, red), (1..3, black), (3..4, red), (6..10, blue)]),
        (4..6, vec![(0..4, red), (4..6, black), (6..10, blue)]),
        (3..8, vec![(0..3, red), (3..8, black), (8..10, blue)]),
        (0..12, vec![(0..12, black)]),
    ] {
        let mut colors = parts();
        cover(&mut colors, selected, black);
        assert_eq!(colors, all);
    }
}
