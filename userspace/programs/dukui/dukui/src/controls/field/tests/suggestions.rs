// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The suggestions of a search field and a combo field: what the component's
//! method is asked, how the list opens and moves, what picking one does, and
//! what the screen reader hears.

use std::cell::RefCell;

use crate::access::{Action, Role};
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, SetsValue, Suggestion, Text,
};
use crate::{button, col, combo_field, search_field, text_field};

thread_local! {
    /// The commands that ran.
    static RAN: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
    /// The texts the method was called with.
    static ASKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Cmd> {
    RAN.with_borrow_mut(std::mem::take)
}

fn asked() -> Vec<String> {
    ASKED.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    SetQuery(String),
    SetAddress(String),
    Show(&'static str),
    Submit,
    Cancel,
    Grow,
    Arrive,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::SetQuery(_) => "mail.set-query",
            Cmd::SetAddress(_) => "mail.set-address",
            Cmd::Show(_) => "mail.show",
            Cmd::Submit => "mail.submit",
            Cmd::Cancel => "mail.cancel",
            Cmd::Grow => "mail.grow",
            Cmd::Arrive => "mail.arrive",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::SetQuery(_) => "Search mail",
            Cmd::SetAddress(_) => "Address",
            Cmd::Show(_) => "Show",
            Cmd::Submit => "Search",
            Cmd::Cancel => "Cancel",
            Cmd::Grow => "Grow",
            Cmd::Arrive => "Arrive",
        }))
    }
}

impl SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        match self {
            Cmd::SetQuery(_) => Cmd::SetQuery(value),
            Cmd::SetAddress(_) => Cmd::SetAddress(value),
            other => panic!("{other:?} has no text"),
        }
    }
}

const PEOPLE: [&str; 5] = ["Sam Rivera", "Sasha Adams", "Sara Okafor", "Tom Weber", "Sami Haas"];

struct Mail {
    query: String,
    address: String,
    /// How many suggestions the method makes besides the people.
    extra: usize,
    /// Whether one more has arrived, listed before the rest.
    arrived: bool,
}

impl Mail {
    fn new() -> Mail {
        ran();
        asked();
        Mail { query: String::new(), address: String::new(), extra: 0, arrived: false }
    }

    fn suggest(&self, query: &str) -> Vec<Suggestion<Cmd>> {
        ASKED.with_borrow_mut(|asked| asked.push(query.to_owned()));
        let wanted = query.to_lowercase();
        let mut found: Vec<Suggestion<Cmd>> = PEOPLE
            .iter()
            .filter(|name| !wanted.is_empty() && name.to_lowercase().contains(&wanted))
            .map(|name| Suggestion::new(*name).icon("go-home").command(Cmd::Show(name)))
            .collect();
        found.extend((0..self.extra).map(|at| Suggestion::new(format!("Extra {at}"))));
        if self.arrived {
            found.insert(0, Suggestion::new("Just arrived").command(Cmd::Submit));
        }
        found
    }

    #[allow(clippy::unused_self)]
    fn addresses(&self, query: &str) -> Vec<Suggestion<Cmd>> {
        ASKED.with_borrow_mut(|asked| asked.push(query.to_owned()));
        ["https://dukovo.org/docs/", "https://dukovo.org/download/"]
            .iter()
            .filter(|address| address.contains(query))
            .map(|address| Suggestion::new(*address))
            .collect()
    }
}

impl Component for Mail {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![
            search_field(&self.query, Cmd::SetQuery)
                .suggestions(Mail::suggest)
                .on_submit(Cmd::Submit)
                .on_cancel(Cmd::Cancel),
            combo_field(&self.address, Cmd::SetAddress, Mail::addresses),
        ]
        .into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Mail>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Cmd::SetQuery(query) => self.query = query,
            Cmd::SetAddress(address) => self.address = address,
            Cmd::Grow => self.extra = 2,
            Cmd::Arrive => self.arrived = true,
            Cmd::Show(_) | Cmd::Submit | Cmd::Cancel => {}
        }
    }
}

fn mail() -> TestApp {
    let mut app = TestApp::showing(Mail::new());
    app.settle();
    ran();
    app
}

fn announced(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|said| said.text).collect()
}

fn is_lit(app: &mut TestApp, name: &str) -> bool {
    app.find(Role::ListItem, name).is_selected()
}

#[test]
fn typing_in_a_search_field_lists_the_suggestions_for_what_is_typed() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.expect_none(Role::List, "Search mail");
    app.type_text("sa");
    assert_eq!(asked().last().map(String::as_str), Some("sa"));
    for name in ["Sam Rivera", "Sasha Adams", "Sara Okafor", "Sami Haas"] {
        app.expect(Role::ListItem, name);
    }
    app.expect_none(Role::ListItem, "Tom Weber");
    assert_eq!(app.find(Role::List, "Search mail").description(), "4 suggestions");
}

#[test]
fn a_suggestion_says_its_place_in_the_list() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    assert_eq!(app.find(Role::ListItem, "Sasha Adams").position(), Some((2, 4)));
}

#[test]
fn the_list_follows_the_text_as_it_changes() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.type_text("sh");
    app.expect(Role::ListItem, "Sasha Adams");
    app.expect_none(Role::ListItem, "Sam Rivera");
    app.type_text("zzz");
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn no_list_shows_for_a_field_that_was_not_typed_in() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.settle();
    assert_eq!(asked(), Vec::<String>::new(), "nothing is asked until the text changes");
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn the_reader_hears_how_many_suggestions_when_the_list_opens() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.type_text("m");
    assert_eq!(announced(&mut app), ["4 suggestions"], "once, when it opens");
}

#[test]
fn a_list_of_one_says_suggestion_not_suggestions() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("tom");
    assert_eq!(app.find(Role::List, "Search mail").description(), "1 suggestion");
}

#[test]
fn the_field_reads_as_expanded_while_its_list_shows() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    assert!(!app.find(Role::SearchField, "Search mail").is_expanded());
    app.type_text("sa");
    assert!(app.find(Role::SearchField, "Search mail").is_expanded());
}

#[test]
fn at_most_fifty_suggestions_show_whatever_the_method_gives() {
    let mut app = TestApp::showing(Mail { extra: 500, ..Mail::new() });
    app.settle();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    assert_eq!(app.find(Role::List, "Search mail").description(), "50 suggestions");
}

#[test]
fn down_and_up_move_through_the_suggestions_and_the_focus_stays_in_the_field() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.press("Down");
    assert!(is_lit(&mut app, "Sam Rivera"));
    app.press("Down");
    assert!(is_lit(&mut app, "Sasha Adams"));
    assert!(!is_lit(&mut app, "Sam Rivera"));
    app.press("Up");
    assert!(is_lit(&mut app, "Sam Rivera"));
    app.press("Up");
    assert!(!is_lit(&mut app, "Sam Rivera"), "Up from the first leaves the list");
    assert_eq!(app.focused().map(|found| found.text()), Some("Search mail".to_owned()));
    assert_eq!(
        announced(&mut app),
        ["4 suggestions", "Sam Rivera", "Sasha Adams", "Sam Rivera"],
        "the count when the list opens, then each suggestion the keys reach"
    );
}

#[test]
fn down_stops_at_the_last_suggestion_and_page_keys_jump_a_page() {
    // "sam" lists Sam Rivera and Sami Haas, then Extra 0 to Extra 19.
    let mut app = TestApp::showing(Mail { extra: 20, ..Mail::new() });
    app.settle();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sam");
    app.press("PageDown");
    assert!(is_lit(&mut app, "Extra 5"));
    for _ in 0..40 {
        app.press("Down");
    }
    assert!(is_lit(&mut app, "Extra 19"));
    app.press("PageUp");
    assert!(is_lit(&mut app, "Extra 11"));
    app.press("PageUp");
    assert!(is_lit(&mut app, "Extra 3"));
}

#[test]
fn the_light_stays_on_its_suggestion_when_one_arrives_above_it() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.press("Down");
    app.press("Down");
    assert!(is_lit(&mut app, "Sasha Adams"));
    // As results from a server do.
    app.run(Cmd::Arrive);
    app.settle();
    assert!(is_lit(&mut app, "Sasha Adams"));
    ran();
    app.press("Enter");
    assert_eq!(ran(), [Cmd::Show("Sasha Adams")]);
}

#[test]
fn enter_on_a_suggestion_with_a_command_runs_it_and_closes_the_list() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("tom");
    ran();
    app.press("Down");
    app.press("Enter");
    assert_eq!(ran(), [Cmd::Show("Tom Weber")]);
    app.expect_none(Role::List, "Search mail");
    assert_eq!(app.find(Role::SearchField, "Search mail").value(), "tom", "the text is kept");
}

#[test]
fn enter_on_a_suggestion_without_a_command_fills_the_field_and_submits() {
    let mut app = TestApp::showing(Mail { extra: 1, ..Mail::new() });
    app.settle();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sam");
    app.settle();
    ran();
    for _ in 0..3 {
        app.press("Down");
    }
    app.press("Enter");
    assert_eq!(ran(), [Cmd::SetQuery("Extra 0".into()), Cmd::Submit]);
    assert_eq!(app.find(Role::SearchField, "Search mail").value(), "Extra 0");
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn enter_with_no_suggestion_lit_submits_the_text_and_closes_the_list() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    ran();
    app.press("Enter");
    assert_eq!(ran(), [Cmd::Submit]);
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn escape_closes_the_list_and_a_second_escape_clears_the_field() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    ran();
    app.press("Escape");
    app.expect_none(Role::List, "Search mail");
    assert_eq!(app.find(Role::SearchField, "Search mail").value(), "sa");
    assert_eq!(ran(), [], "the first Escape only closes the list");
    app.press("Escape");
    assert_eq!(ran(), [Cmd::SetQuery(String::new())]);
    assert_eq!(app.find(Role::SearchField, "Search mail").value(), "");
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn escape_in_an_empty_search_field_sends_its_cancel_command() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.press("Escape");
    assert_eq!(ran(), [Cmd::Cancel]);
}

#[test]
fn typing_after_escape_opens_the_list_again() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.press("Escape");
    app.type_text("m");
    app.expect(Role::ListItem, "Sam Rivera");
    assert_eq!(
        announced(&mut app),
        ["4 suggestions", "2 suggestions"],
        "the list that opens again is counted as it opens"
    );
}

#[test]
fn typing_that_keeps_the_same_list_leaves_no_suggestion_lit() {
    let mut app = mail();
    app.click(Role::ComboBox, "Address");
    app.type_text("h");
    app.press("Down");
    assert!(is_lit(&mut app, "https://dukovo.org/docs/"));
    app.type_text("t");
    assert!(!is_lit(&mut app, "https://dukovo.org/docs/"), "typing takes the light away");
    ran();
    app.press("Enter");
    assert!(!ran().contains(&Cmd::SetAddress("https://dukovo.org/docs/".into())));
    assert_eq!(app.find(Role::ComboBox, "Address").value(), "ht", "Enter keeps what was typed");
}

#[test]
fn tab_closes_the_list_and_moves_on() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.press("Tab");
    app.expect_none(Role::List, "Search mail");
    assert_eq!(app.focused().map(|found| found.text()), Some("Address".to_owned()));
}

#[test]
fn a_press_on_a_suggestion_picks_it() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    ran();
    app.click(Role::ListItem, "Sasha Adams");
    assert_eq!(ran(), [Cmd::Show("Sasha Adams")]);
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn the_reader_picks_a_suggestion() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    ran();
    app.find(Role::ListItem, "Sasha Adams").perform(Action::Default);
    app.settle();
    assert_eq!(ran(), [Cmd::Show("Sasha Adams")]);
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn the_pointer_over_a_suggestion_lights_it() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.hover(Role::ListItem, "Sara Okafor");
    assert!(is_lit(&mut app, "Sara Okafor"));
}

#[test]
fn a_press_elsewhere_closes_the_list() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.click(Role::ComboBox, "Address");
    app.expect_none(Role::List, "Search mail");
}

#[test]
fn the_list_is_asked_for_again_when_the_components_state_changes() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("sa");
    app.expect_none(Role::ListItem, "Extra 0");
    app.run(Cmd::Grow);
    app.settle();
    app.expect(Role::ListItem, "Extra 0");
}

#[test]
fn a_suggestion_with_an_icon_reads_as_its_words_alone() {
    let mut app = mail();
    app.click(Role::SearchField, "Search mail");
    app.type_text("tom");
    app.expect(Role::ListItem, "Tom Weber");
}

#[test]
fn a_combo_field_reads_as_a_combo_box_with_its_text() {
    let mut app = mail();
    assert_eq!(app.find(Role::ComboBox, "Address").value(), "");
    app.click(Role::ComboBox, "Address");
    app.type_text("https://dukovo.org/do");
    assert_eq!(app.find(Role::ComboBox, "Address").value(), "https://dukovo.org/do");
    assert!(app.find(Role::ComboBox, "Address").is_expanded());
    app.expect(Role::ListItem, "https://dukovo.org/docs/");
}

#[test]
fn alt_down_opens_a_combo_fields_list_for_its_text() {
    let mut app = mail();
    app.click(Role::ComboBox, "Address");
    app.type_text("https://dukovo.org/");
    app.press("Escape");
    app.expect_none(Role::List, "Address");
    asked();
    app.press("Alt+Down");
    assert_eq!(asked().last().map(String::as_str), Some("https://dukovo.org/"));
    app.expect(Role::ListItem, "https://dukovo.org/download/");
}

#[test]
fn alt_down_lists_the_suggestions_for_an_empty_combo_field() {
    let mut app = mail();
    app.click(Role::ComboBox, "Address");
    app.press("Alt+Down");
    app.expect(Role::ListItem, "https://dukovo.org/docs/");
    assert_eq!(app.find(Role::List, "Address").description(), "2 suggestions");
}

#[test]
fn picking_a_combo_fields_suggestion_fills_the_field_and_sends_no_submit() {
    let mut app = mail();
    app.click(Role::ComboBox, "Address");
    app.press("Alt+Down");
    app.press("Down");
    app.press("Down");
    ran();
    app.press("Enter");
    assert_eq!(ran(), [Cmd::SetAddress("https://dukovo.org/download/".into())]);
    app.expect_none(Role::List, "Address");
}

#[test]
fn a_combo_field_takes_anything_typed_and_enter_keeps_it() {
    let mut app = mail();
    app.click(Role::ComboBox, "Address");
    app.type_text("example.org");
    app.press("Enter");
    assert_eq!(app.find(Role::ComboBox, "Address").value(), "example.org");
    assert_eq!(ran().last(), Some(&Cmd::SetAddress("example.org".into())));
}

#[test]
fn clicking_a_combo_fields_arrow_opens_the_list_and_again_closes_it() {
    let mut app = mail();
    app.click(Role::ComboBox, "Address");
    let [x, y, width, height] =
        app.find(Role::ComboBox, "Address").place().expect("it has a place");
    let arrow = (f64::from(x + width) - 10.0, f64::from(y) + f64::from(height) / 2.0);
    app.tap_at(arrow);
    app.expect(Role::ListItem, "https://dukovo.org/docs/");
    app.tap_at(arrow);
    app.expect_none(Role::List, "Address");
}

fn golden(name: &str, setup: impl FnOnce(&mut TestApp)) {
    let mut app = mail();
    app.resize(380, 220);
    setup(&mut app);
    app.settle();
    app.snapshot_in(name, crate::testing::Variants::ALL);
}

#[test]
fn golden_images_of_a_search_field_closed_and_with_its_suggestions_open() {
    golden("search-suggestions-closed", |_| {});
    golden("search-suggestions-open", |app| {
        app.type_text("sa");
        app.press("Down");
    });
}

#[test]
fn golden_images_of_a_combo_field_closed_and_with_its_suggestions_open() {
    golden("combo-field-closed", |app| app.press("Tab"));
    golden("combo-field-open", |app| {
        app.press("Tab");
        app.press("Alt+Down");
    });
}

/// What is said of an address that leads nowhere, in more than one line.
const ASTRAY: &str = "There is no page “dcos” on this site. Did you mean the pages of docs?";

/// A plain field for an address, which Tab completes and whose list says
/// that an address leads nowhere, before another control.
struct Bar {
    mail: Mail,
    wrong: bool,
}

impl Bar {
    fn new() -> Bar {
        Bar { mail: Mail::new(), wrong: false }
    }

    /// For an address that leads nowhere, the one that was meant.
    fn addresses(&self, query: &str) -> Vec<Suggestion<Cmd>> {
        self.mail.addresses(if self.wrong { "https://dukovo.org/do" } else { query })
    }
}

impl Component for Bar {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let wrong = self.wrong.then(|| Text::verbatim(ASTRAY));
        let field = text_field(&self.mail.address, Cmd::SetAddress);
        let field = field.suggestions(Bar::addresses).tab_completes().on_submit(Cmd::Submit);
        col![field.error(wrong).error_in_list(), button(Cmd::Grow)].into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Bar>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Cmd::SetAddress(address) => {
                self.mail.address = address;
                self.wrong = false;
            }
            Cmd::Submit => self.wrong = !self.mail.address.ends_with('/'),
            _ => {}
        }
    }
}

#[test]
fn tab_writes_the_first_suggestion_into_a_field_that_it_completes() {
    let mut app = TestApp::showing(Bar::new());
    app.click(Role::TextField, "Address");
    app.type_text("https://dukovo.org/d");
    app.expect(Role::ListItem, "https://dukovo.org/docs/");
    app.press("Tab");
    assert_eq!(app.find(Role::TextField, "Address").value(), "https://dukovo.org/docs/");
    assert!(!ran().contains(&Cmd::Submit), "the person types on");
    app.press("Escape");
    app.press("Tab");
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Grow"));
}

#[test]
fn tab_writes_the_suggestion_that_is_lit() {
    let mut app = TestApp::showing(Bar::new());
    app.click(Role::TextField, "Address");
    app.type_text("https://dukovo.org/d");
    app.press("Down");
    app.press("Down");
    app.press("Tab");
    assert_eq!(app.find(Role::TextField, "Address").value(), "https://dukovo.org/download/");
}

/// The bar once an address was typed that leads nowhere.
fn astray() -> TestApp {
    let mut app = TestApp::showing(Bar::new());
    app.resize(380, 220);
    app.click(Role::TextField, "Address");
    app.type_text("https://dukovo.org/dcos");
    app.press("Enter");
    app.settle();
    app
}

#[test]
fn a_list_says_what_is_wrong_with_the_text_and_what_may_be_meant() {
    let mut app = astray();
    assert!(announced(&mut app).iter().any(|said| said == ASTRAY));
    let field = app.find(Role::TextField, "Address");
    assert_eq!(field.description(), ASTRAY);
    app.expect(Role::List, "Address");
    app.expect(Role::ListItem, "https://dukovo.org/docs/");
    app.press("Enter");
    app.expect(Role::ListItem, "https://dukovo.org/docs/");
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Address"));
    app.press("Tab");
    assert_eq!(app.find(Role::TextField, "Address").value(), "https://dukovo.org/docs/");
    assert_eq!(app.find(Role::TextField, "Address").description(), "");
}

#[test]
fn escape_closes_what_the_list_says_is_wrong() {
    let mut app = astray();
    app.press("Escape");
    app.expect_none(Role::List, "Address");
    app.type_text("/");
    app.press("Enter");
    app.expect_none(Role::List, "Address");
}

#[test]
fn golden_images_of_a_list_that_says_what_is_wrong() {
    astray().snapshot_in("suggestions-refused", crate::testing::Variants::ALL);
}
