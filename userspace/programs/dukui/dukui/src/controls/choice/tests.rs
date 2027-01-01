// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `choice` and `choices` driven as a person drives them: a form of
//! buttons around one control, which the tests click, Tab through and type
//! at, and read back through the screen reader's nodes. The combo box's
//! list is the window's layer (`host::popup`), so its tests go through
//! the host too.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use reading::tree::State;

use super::{choice, choices};
use crate::access::{Action, Role};
use crate::command::SetsValue;
use crate::controls::tests::{Cmd, pixel, pixels, shown_in};
use crate::element::{Element, IntoElement};
use crate::i18n::Catalog;
use crate::layout::{Align, Length, Point, Size, Vector, spacer};
use crate::style::{Outline, Scheme};
use crate::testing::TestApp;
use crate::widget::{PointerPhase, pointer};
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Env, Shared};
use crate::{Attributes, CommandArg, CommandState, Commands, Component, Cx, Text, button, col};
use dukui_text::Direction;
use dukui_tokens::Resolved;

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
enum Lid {
    Sleep,
    Dim,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
enum Shade {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Violet,
}

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
enum Face {
    Bold,
    Italic,
    Underline,
}

/// The choices a person picks a time zone from, known when the app runs.
const ZONES: [&str; 12] = [
    "Berlin", "Cairo", "Dhaka", "Dublin", "Lima", "Lisbon", "Nairobi", "Oslo", "Paris", "Quito",
    "Rome", "Tokyo",
];

#[derive(Clone, Debug, PartialEq)]
enum Prefs {
    Before,
    After,
    Lid(Lid),
    Frozen(Lid),
    Shade(Shade),
    Zone(String),
    Faces(Vec<Face>),
    Ink(u32),
    /// What a second press on an ink does: writes with it.
    Write(u32),
}

impl Commands for Prefs {
    fn id(&self) -> &'static str {
        match self {
            Prefs::Before => "prefs.before",
            Prefs::After => "prefs.after",
            Prefs::Lid(_) => "prefs.lid",
            Prefs::Frozen(_) => "prefs.frozen",
            Prefs::Shade(_) => "prefs.shade",
            Prefs::Zone(_) => "prefs.zone",
            Prefs::Faces(_) => "prefs.faces",
            Prefs::Ink(_) => "prefs.ink",
            Prefs::Write(_) => "prefs.write",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Prefs::Before => Text::verbatim("Before"),
            Prefs::After => Text::verbatim("After"),
            Prefs::Lid(_) => {
                Text::message_in("prefs-lid", "prefs-lid = Lid\n    .title = When the lid closes\n")
            }
            Prefs::Frozen(_) => Text::message_in("prefs-frozen", "prefs-frozen = Frozen\n"),
            Prefs::Shade(_) => Text::message_in("prefs-shade", "prefs-shade = Color\n"),
            Prefs::Zone(_) => Text::message_in("prefs-zone", "prefs-zone = Time zone\n"),
            Prefs::Faces(_) => Text::message_in("prefs-faces", "prefs-faces = Text style\n"),
            Prefs::Ink(_) => Text::message_in("prefs-ink", "prefs-ink = Ink\n"),
            Prefs::Write(_) => Text::verbatim("Write"),
        })
    }
}

impl SetsValue<Lid> for Prefs {
    fn with_value(self, value: Lid) -> Prefs {
        match self {
            Prefs::Lid(_) => Prefs::Lid(value),
            Prefs::Frozen(_) => Prefs::Frozen(value),
            other => panic!("{other:?} has no lid"),
        }
    }
}

impl SetsValue<Shade> for Prefs {
    fn with_value(self, value: Shade) -> Prefs {
        match self {
            Prefs::Shade(_) => Prefs::Shade(value),
            other => panic!("{other:?} has no shade"),
        }
    }
}

impl SetsValue<String> for Prefs {
    fn with_value(self, value: String) -> Prefs {
        match self {
            Prefs::Zone(_) => Prefs::Zone(value),
            other => panic!("{other:?} has no zone"),
        }
    }
}

impl SetsValue<Vec<Face>> for Prefs {
    fn with_value(self, value: Vec<Face>) -> Prefs {
        match self {
            Prefs::Faces(_) => Prefs::Faces(value),
            other => panic!("{other:?} has no faces"),
        }
    }
}

thread_local! {
    /// The commands the form ran, in order.
    static RAN: RefCell<Vec<Prefs>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Prefs> {
    RAN.with_borrow_mut(std::mem::take)
}

/// The control the form shows between two buttons.
#[derive(Clone, Copy)]
enum Show {
    Lid,
    LidStrip,
    Frozen,
    Shade,
    ShadeRadios,
    ShadeRow,
    Zone,
    ZoneLow,
    Faces,
    FaceStrip,
    /// A group, a combo box and a set, each in a form.
    InForm,
    StripInForm,
}

struct Form {
    show: Show,
    lid: Lid,
    shade: Shade,
    zone: String,
    faces: Vec<Face>,
}

impl Form {
    fn new(show: Show) -> Form {
        Form {
            show,
            lid: Lid::Dim,
            shade: Shade::Green,
            zone: "Berlin".to_owned(),
            faces: vec![Face::Bold],
        }
    }

    fn control(&self) -> Element<Prefs> {
        let zones = || ZONES.iter().map(|zone| (*zone).to_owned());
        match self.show {
            Show::Lid => choice(self.lid, Prefs::Lid).into_element(),
            Show::LidStrip => choice(self.lid, Prefs::Lid).segmented().into_element(),
            Show::Frozen => choice(self.lid, Prefs::Frozen).into_element(),
            Show::Shade => choice(self.shade, Prefs::Shade).into_element(),
            Show::ShadeRadios => choice(self.shade, Prefs::Shade).radio().into_element(),
            Show::ShadeRow => choice(self.shade, Prefs::Shade).radio_row().into_element(),
            Show::Zone | Show::ZoneLow => choice(self.zone.clone(), Prefs::Zone)
                .of(zones())
                .label(|zone| Text::data(zone))
                .into_element(),
            Show::Faces => choices(self.faces.clone(), Prefs::Faces).into_element(),
            Show::InForm => crate::form![
                choice(self.lid, Prefs::Lid),
                choice(self.shade, Prefs::Shade),
                choices(self.faces.clone(), Prefs::Faces),
            ],
            Show::StripInForm => crate::form![choice(self.lid, Prefs::Lid).segmented()],
            Show::FaceStrip => choices(self.faces.clone(), Prefs::Faces).segmented().into_element(),
        }
    }
}

impl Component for Form {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        let below = match self.show {
            Show::ZoneLow => spacer().height(Length::Fixed(300.0)).into_element(),
            _ => spacer().height(Length::Fixed(0.0)).into_element(),
        };
        col![button(Prefs::Before), below, self.control(), button(Prefs::After)].into_element()
    }

    fn run(&mut self, command: Prefs, _cx: &mut Cx<Form>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Prefs::Lid(lid) | Prefs::Frozen(lid) => self.lid = lid,
            Prefs::Shade(shade) => self.shade = shade,
            Prefs::Zone(zone) => self.zone = zone,
            Prefs::Faces(faces) => self.faces = faces,
            Prefs::Before | Prefs::After | Prefs::Ink(_) | Prefs::Write(_) => {}
        }
    }

    fn command_state(&self, command: &Prefs) -> CommandState {
        match command {
            Prefs::Frozen(_) => CommandState::unavailable(Text::verbatim("The lid is locked")),
            _ => CommandState::available(),
        }
    }
}

fn showing(show: Show) -> TestApp {
    ran();
    TestApp::showing(Form::new(show))
}

fn focused(app: &mut TestApp) -> String {
    app.focused().map_or_else(String::new, |found| found.text())
}

/// Whether the screen reader's node of the element has `state`.
fn has(app: &mut TestApp, role: Role, name: &str, state: State) -> bool {
    let id = app.find(role, name).id();
    app.tree().node(id).is_some_and(|node| node.is(state))
}

/// Where the screen reader puts the element, as x, y, width, height.
fn at(app: &mut TestApp, role: Role, name: &str) -> [i32; 4] {
    let id = app.find(role, name).id();
    app.tree().node(id).and_then(|node| node.at).expect("the element has a place")
}

/// Tabs to the control: past the button before it.
fn tab_to_control(app: &mut TestApp) {
    app.press("Tab");
}

// Radio groups.

#[test]
fn up_to_five_variants_are_a_radio_group_in_the_enums_order() {
    let mut app = showing(Show::Lid);
    app.expect(Role::RadioGroup, "When the lid closes");
    for label in ["Sleep", "Turn off the screen", "Do nothing"] {
        app.expect(Role::RadioButton, label);
    }
    assert!(app.find(Role::RadioButton, "Turn off the screen").is_checked());
    assert!(!app.find(Role::RadioButton, "Sleep").is_checked());
    assert!(!app.find(Role::RadioButton, "Do nothing").is_checked());
}

#[test]
fn clicking_a_radio_button_sends_the_command_with_its_variant() {
    let mut app = showing(Show::Lid);
    app.click(Role::RadioButton, "Do nothing");
    assert_eq!(ran(), [Prefs::Lid(Lid::Nothing)]);
    assert!(app.find(Role::RadioButton, "Do nothing").is_checked());
    assert!(!app.find(Role::RadioButton, "Turn off the screen").is_checked());
}

#[test]
fn clicking_the_chosen_radio_button_sends_nothing() {
    let mut app = showing(Show::Lid);
    app.click(Role::RadioButton, "Turn off the screen");
    assert_eq!(ran(), []);
}

#[test]
fn a_radio_group_is_one_stop_that_lands_on_the_chosen_item() {
    let mut app = showing(Show::Lid);
    tab_to_control(&mut app);
    assert_eq!(focused(&mut app), "Turn off the screen");
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app), "Turn off the screen");
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app), "Before");
}

#[test]
fn the_arrows_move_within_a_radio_group_and_choose_the_item_they_reach() {
    let mut app = showing(Show::Lid);
    tab_to_control(&mut app);
    app.press("Down");
    assert_eq!(focused(&mut app), "Do nothing");
    assert_eq!(ran(), [Prefs::Lid(Lid::Nothing)]);
    app.press("Down");
    assert_eq!(focused(&mut app), "Do nothing", "the group stops at its end");
    assert_eq!(ran(), []);
    app.press("Up");
    app.press("Up");
    assert_eq!(focused(&mut app), "Sleep");
    assert_eq!(ran(), [Prefs::Lid(Lid::Dim), Prefs::Lid(Lid::Sleep)]);
    assert!(app.find(Role::RadioButton, "Sleep").is_checked());
}

#[test]
fn space_on_the_chosen_radio_button_sends_nothing() {
    let mut app = showing(Show::Lid);
    tab_to_control(&mut app);
    assert_eq!(focused(&mut app), "Turn off the screen");
    app.press("Space");
    assert_eq!(ran(), [], "it is chosen already");
}

#[test]
fn six_variants_are_a_combo_box_unless_radio_buttons_are_asked_for() {
    let mut app = showing(Show::Shade);
    app.expect(Role::ComboBox, "Color");
    app.expect_none(Role::RadioGroup, "Color");
    drop(app);
    let mut app = showing(Show::ShadeRadios);
    app.expect(Role::RadioGroup, "Color");
    app.expect(Role::RadioButton, "Violet");
}

#[test]
fn radio_buttons_side_by_side_go_on_in_a_row_below_and_the_arrows_go_through_them() {
    let mut app = showing(Show::ShadeRow);
    let place = |app: &mut TestApp, name| {
        app.find(Role::RadioButton, name).place().expect("the radio button shows")
    };
    let (red, violet) = (place(&mut app, "Red"), place(&mut app, "Violet"));
    assert_eq!(red[1], violet[1], "one row");
    assert!(violet[0] > red[0]);

    app.resize(170, 480);
    let (red, violet) = (place(&mut app, "Red"), place(&mut app, "Violet"));
    assert!(violet[1] >= red[1] + red[3], "{violet:?} is under {red:?}");
    assert!(violet[0] + violet[2] <= 170);

    tab_to_control(&mut app);
    assert_eq!(focused(&mut app), "Green");
    app.press("Right");
    assert_eq!(ran().len(), 1);
}

#[test]
fn a_group_is_named_by_the_title_of_its_commands_label() {
    let mut app = showing(Show::Lid);
    app.expect(Role::RadioGroup, "When the lid closes");
    drop(app);
    let mut app = showing(Show::Shade);
    assert_eq!(app.find(Role::ComboBox, "Color").value(), "Green");
}

#[test]
fn a_form_labels_each_real_choice_and_the_reader_hears_the_label() {
    let mut app = showing(Show::InForm);
    for (role, name, label) in [
        (Role::RadioGroup, "When the lid closes", "Lid"),
        (Role::ComboBox, "Color", "Color"),
        (Role::Group, "Text style", "Text style"),
    ] {
        let named = app.find(Role::Label, label).id();
        let id = app.find(role, name).id();
        let node = app.tree().node(id).expect("the control is in the tree");
        assert_eq!(node.relations.labeled_by, [named], "{name}");
    }
}

#[test]
fn a_group_whose_command_cannot_run_is_disabled_and_skipped_by_tab() {
    let mut app = showing(Show::Frozen);
    let group = app.find(Role::RadioGroup, "Frozen");
    assert!(!group.is_enabled());
    assert!(!app.find(Role::RadioButton, "Sleep").is_enabled());
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
    app.press("Tab");
    assert_eq!(focused(&mut app), "Before");
    app.click(Role::RadioButton, "Sleep");
    assert_eq!(ran(), []);
}

#[test]
#[should_panic(expected = "does more than place its argument")]
fn a_make_that_does_more_than_place_the_value_is_refused_in_a_debug_build() {
    let make = |lid| if lid == Lid::Sleep { Prefs::Lid(lid) } else { Prefs::Frozen(lid) };
    let _ = choice::<Prefs, Prefs, Lid>(Lid::Dim, make).into_element();
}

#[test]
#[should_panic(expected = "does more than place its argument")]
fn a_make_of_choices_that_does_more_than_place_the_set_is_refused_in_a_debug_build() {
    let make = |faces: Vec<Face>| {
        if faces.is_empty() { Prefs::Faces(faces) } else { Prefs::Frozen(Lid::Sleep) }
    };
    let _ = choices::<Prefs, Prefs, Face>(Vec::new(), make).into_element();
}

// Segmented strips.

#[test]
fn a_strip_of_one_choice_reads_as_a_radio_group_of_radio_buttons() {
    let mut app = showing(Show::LidStrip);
    app.expect(Role::RadioGroup, "When the lid closes");
    for label in ["Sleep", "Turn off the screen", "Do nothing"] {
        app.expect(Role::RadioButton, label);
    }
    assert!(app.find(Role::RadioButton, "Turn off the screen").is_checked());
    app.click(Role::RadioButton, "Sleep");
    assert_eq!(ran(), [Prefs::Lid(Lid::Sleep)]);
}

#[test]
fn the_arrows_of_a_strip_move_the_focus_and_space_chooses() {
    let mut app = showing(Show::LidStrip);
    tab_to_control(&mut app);
    assert_eq!(focused(&mut app), "Turn off the screen");
    app.press("Right");
    assert_eq!(focused(&mut app), "Do nothing");
    assert_eq!(ran(), [], "an arrow only moves the focus along a strip");
    app.press("Space");
    assert_eq!(ran(), [Prefs::Lid(Lid::Nothing)]);
}

#[test]
fn a_strip_remembers_the_item_last_focused_when_the_focus_comes_back() {
    let mut app = showing(Show::LidStrip);
    tab_to_control(&mut app);
    app.press("Left");
    assert_eq!(focused(&mut app), "Sleep");
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app), "Sleep", "not the chosen item, which is one over");
}

#[test]
fn the_arrows_of_a_strip_follow_the_way_it_reads() {
    let mut app = showing(Show::LidStrip);
    app.set_direction(Direction::RightToLeft);
    tab_to_control(&mut app);
    app.press("Right");
    assert_eq!(focused(&mut app), "Sleep", "Right goes back in a strip that reads from the right");
    app.press("Left");
    app.press("Left");
    assert_eq!(focused(&mut app), "Do nothing");
}

/// Its items keep to their own places, and none is drawn past the room.
#[test]
fn a_strip_whose_choices_do_not_fit_side_by_side_is_a_combo_box() {
    let mut app = showing(Show::LidStrip);
    app.expect(Role::RadioGroup, "When the lid closes");
    let width = {
        let [first, _, _, _] = at(&mut app, Role::RadioButton, "Sleep");
        let [last, _, width, _] = at(&mut app, Role::RadioButton, "Do nothing");
        u32::try_from(last + width - first).unwrap()
    };
    app.resize(width - 1, 300);
    app.expect_none(Role::RadioGroup, "When the lid closes");
    let value = app.find(Role::ComboBox, "When the lid closes").value();
    assert_eq!(value, "Turn off the screen");
    // It is one stop, and the strip that doesn't show is none.
    tab_to_control(&mut app);
    assert_eq!(focused(&mut app), "When the lid closes");
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
    app.press("Shift+Tab");
    app.press("Down");
    app.press("Down");
    app.press("Enter");
    assert_eq!(ran(), [Prefs::Lid(Lid::Nothing)]);
    app.resize(width, 300);
    app.expect(Role::RadioGroup, "When the lid closes");
}

#[test]
fn a_form_labels_a_strip_and_the_combo_box_in_its_place() {
    let mut app = showing(Show::StripInForm);
    app.resize(600, 300);
    app.expect(Role::RadioGroup, "When the lid closes");
    let [label, ..] = at(&mut app, Role::Label, "Lid");
    assert!(at(&mut app, Role::RadioButton, "Sleep")[0] > label, "the label is before it");
    app.resize(180, 300);
    app.expect(Role::ComboBox, "When the lid closes");
}

#[test]
fn a_strip_of_several_in_too_little_room_shares_it_among_its_items() {
    let places = |app: &mut TestApp| {
        ["Bold", "Italic", "Underline"].map(|name| at(app, Role::ToggleButton, name))
    };
    let mut app = showing(Show::FaceStrip);
    let wide = places(&mut app);
    app.resize(100, 300);
    let narrow = places(&mut app);
    for pair in narrow.windows(2) {
        let [x, _, width, _] = pair[0];
        // Neighbors share the line between them.
        assert!((x + width - 1..=x + width).contains(&pair[1][0]), "{narrow:?}");
    }
    let [x, _, width, _] = narrow[2];
    assert!((99..=100).contains(&(x + width)), "{narrow:?}");
    let shares = [0, 1, 2].map(|at| f64::from(narrow[at][2]) / f64::from(wide[at][2]));
    assert!(shares.iter().all(|share| (share - shares[0]).abs() < 0.05), "{shares:?}");
}

// Several choices.

#[test]
fn several_choices_are_check_boxes_checked_for_the_set() {
    let mut app = showing(Show::Faces);
    app.expect(Role::Group, "Text style");
    for label in ["Bold", "Italic", "Underline"] {
        app.expect(Role::CheckBox, label);
    }
    assert!(app.find(Role::CheckBox, "Bold").is_checked());
    assert!(!app.find(Role::CheckBox, "Italic").is_checked());
}

#[test]
fn a_check_box_sends_the_set_with_its_variant_flipped_in_the_enums_order() {
    let mut app = showing(Show::Faces);
    app.click(Role::CheckBox, "Underline");
    app.click(Role::CheckBox, "Italic");
    app.click(Role::CheckBox, "Bold");
    assert_eq!(
        ran(),
        [
            Prefs::Faces(vec![Face::Bold, Face::Underline]),
            Prefs::Faces(vec![Face::Bold, Face::Italic, Face::Underline]),
            Prefs::Faces(vec![Face::Italic, Face::Underline]),
        ]
    );
}

#[test]
fn check_boxes_are_a_stop_each() {
    let mut app = showing(Show::Faces);
    tab_to_control(&mut app);
    assert_eq!(focused(&mut app), "Bold");
    app.press("Tab");
    assert_eq!(focused(&mut app), "Italic");
    app.press("Space");
    assert_eq!(ran(), [Prefs::Faces(vec![Face::Bold, Face::Italic])]);
}

#[test]
fn toggle_buttons_in_a_strip_are_one_stop_that_toggles_with_space() {
    let mut app = showing(Show::FaceStrip);
    assert!(app.find(Role::ToggleButton, "Bold").is_checked());
    tab_to_control(&mut app);
    assert_eq!(focused(&mut app), "Bold");
    app.press("Right");
    app.press("Space");
    assert_eq!(ran(), [Prefs::Faces(vec![Face::Bold, Face::Italic])]);
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
}

#[test]
fn a_press_on_an_item_of_a_strip_sets_the_item_the_group_remembers() {
    let mut app = showing(Show::FaceStrip);
    app.click(Role::ToggleButton, "Underline");
    ran();
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app), "Underline", "where the press was, not the first one on");
}

// Values known when the app runs.

#[test]
fn values_given_to_of_are_listed_with_the_words_label_makes() {
    let mut app = showing(Show::Zone);
    assert_eq!(app.find(Role::ComboBox, "Time zone").value(), "Berlin");
    app.click(Role::ComboBox, "Time zone");
    app.expect(Role::ListItem, "Cairo");
    app.click(Role::ListItem, "Cairo");
    assert_eq!(ran(), [Prefs::Zone("Cairo".to_owned())]);
    assert_eq!(app.find(Role::ComboBox, "Time zone").value(), "Cairo");
}

#[test]
fn a_value_that_is_not_among_the_choices_shows_none() {
    let mut form = Form::new(Show::Zone);
    form.zone = "Atlantis".to_owned();
    let mut app = TestApp::showing(form);
    assert_eq!(app.find(Role::ComboBox, "Time zone").value(), "");
}

// The combo box and its list.

#[test]
fn a_combo_box_reads_with_its_value_and_whether_its_list_shows() {
    let mut app = showing(Show::Zone);
    assert!(!has(&mut app, Role::ComboBox, "Time zone", State::Expanded));
    app.expect_none(Role::List, "Time zone");
    tab_to_control(&mut app);
    app.press("Enter");
    assert!(has(&mut app, Role::ComboBox, "Time zone", State::Expanded));
    assert_eq!(app.find(Role::List, "Time zone").description(), "12 choices");
}

#[test]
fn a_combo_box_shows_another_choice_that_it_did_not_make_itself() {
    let from_the_start = {
        let mut app = TestApp::showing(Form { zone: "Cairo".to_owned(), ..Form::new(Show::Zone) });
        app.drawn_twice()
    };
    let mut app = showing(Show::Zone);
    let before = app.drawn_twice();
    app.run(Prefs::Zone("Cairo".to_owned()));
    let after = app.drawn_twice();
    assert!(after != before, "the box still shows the choice before");
    assert!(after == from_the_start, "the box shows the choice as one that never had another");
}

#[test]
fn the_list_shows_eight_choices_with_the_chosen_one_marked_and_lit() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Down");
    for shown in &ZONES[..8] {
        app.expect(Role::ListItem, shown);
    }
    for hidden in &ZONES[8..] {
        app.expect_none(Role::ListItem, hidden);
    }
    assert!(has(&mut app, Role::ListItem, "Berlin", State::Selected));
    assert_eq!(focused(&mut app), "Time zone", "the box keeps the focus");
}

#[test]
fn a_row_says_its_place_among_all_the_choices() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Down");
    assert_eq!(app.find(Role::ListItem, ZONES[2]).position(), Some((3, ZONES.len())));
    app.press("End");
    let last = ZONES[ZONES.len() - 1];
    assert_eq!(app.find(Role::ListItem, last).position(), Some((ZONES.len(), ZONES.len())));
}

#[test]
fn the_reader_picks_a_row_of_an_open_list() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Down");
    app.find(Role::ListItem, "Cairo").perform(Action::Default);
    app.settle();
    assert_eq!(ran(), [Prefs::Zone("Cairo".to_owned())]);
    app.expect_none(Role::List, "Time zone");
}

#[test]
fn up_and_down_move_the_light_and_enter_picks_the_lit_choice() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.press("Down");
    app.press("Down");
    assert!(has(&mut app, Role::ListItem, "Dhaka", State::Selected));
    app.press("Up");
    assert!(has(&mut app, Role::ListItem, "Cairo", State::Selected));
    assert!(!has(&mut app, Role::ListItem, "Dhaka", State::Selected));
    app.press("Enter");
    assert_eq!(ran(), [Prefs::Zone("Cairo".to_owned())]);
    app.expect_none(Role::List, "Time zone");
    assert!(!has(&mut app, Role::ComboBox, "Time zone", State::Expanded));
    assert_eq!(focused(&mut app), "Time zone");
}

#[test]
fn the_reader_is_told_each_choice_the_light_moves_to() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.press("Down");
    app.press("Down");
    app.press("Up");
    app.press("End");
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["Cairo", "Dhaka", "Cairo", "Tokyo"]);
}

#[test]
fn escape_closes_the_list_without_picking() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Space");
    app.press("Down");
    app.press("Escape");
    app.expect_none(Role::List, "Time zone");
    assert_eq!(ran(), []);
    assert_eq!(app.find(Role::ComboBox, "Time zone").value(), "Berlin");
}

#[test]
fn picking_the_choice_that_shows_sends_nothing() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.press("Enter");
    assert_eq!(ran(), []);
    app.expect_none(Role::List, "Time zone");
}

#[test]
fn the_list_scrolls_to_keep_the_lit_choice_in_view() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.press("End");
    app.expect(Role::ListItem, "Tokyo");
    app.expect_none(Role::ListItem, "Berlin");
    assert!(has(&mut app, Role::ListItem, "Tokyo", State::Selected));
    app.press("Home");
    app.expect(Role::ListItem, "Berlin");
    app.press("PageDown");
    assert!(has(&mut app, Role::ListItem, "Paris", State::Selected));
    app.press("PageUp");
    assert!(has(&mut app, Role::ListItem, "Berlin", State::Selected));
}

#[test]
fn typing_lights_the_first_choice_that_starts_with_it_or_else_holds_it() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.type_text("lis");
    assert!(has(&mut app, Role::ListItem, "Lisbon", State::Selected));
    app.press("Backspace");
    assert!(has(&mut app, Role::ListItem, "Lima", State::Selected));
    app.press("Backspace");
    app.press("Backspace");
    app.type_text("kyo");
    assert!(has(&mut app, Role::ListItem, "Tokyo", State::Selected), "held, not started with");
    app.press("Enter");
    assert_eq!(ran(), [Prefs::Zone("Tokyo".to_owned())]);
}

#[test]
fn typing_starts_again_after_a_pause() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.type_text("p");
    assert!(has(&mut app, Role::ListItem, "Paris", State::Selected));
    app.advance(Duration::from_millis(1_100));
    app.type_text("o");
    assert!(has(&mut app, Role::ListItem, "Oslo", State::Selected), "not \"po\"");
}

#[test]
fn a_space_picks_until_something_is_typed_and_then_is_typed() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.press("Down");
    app.press("Space");
    assert_eq!(ran(), [Prefs::Zone("Cairo".to_owned())]);
}

#[test]
fn clicking_a_row_picks_it_and_closes_the_list() {
    let mut app = showing(Show::Zone);
    app.click(Role::ComboBox, "Time zone");
    app.expect(Role::List, "Time zone");
    app.click(Role::ListItem, "Oslo");
    assert_eq!(ran(), [Prefs::Zone("Oslo".to_owned())]);
    app.expect_none(Role::List, "Time zone");
}

#[test]
fn the_pointer_over_a_row_lights_it() {
    let mut app = showing(Show::Zone);
    app.click(Role::ComboBox, "Time zone");
    app.hover(Role::ListItem, "Lima");
    assert!(has(&mut app, Role::ListItem, "Lima", State::Selected));
    assert!(!has(&mut app, Role::ListItem, "Berlin", State::Selected));
}

#[test]
fn a_press_outside_closes_the_list_and_reaches_nothing_beneath() {
    let mut app = showing(Show::Zone);
    app.click(Role::ComboBox, "Time zone");
    app.click(Role::Button, "After");
    app.expect_none(Role::List, "Time zone");
    assert_eq!(ran(), [], "the press only closed the list");
}

#[test]
fn a_press_on_the_box_while_its_list_shows_closes_it() {
    let mut app = showing(Show::Zone);
    app.click(Role::ComboBox, "Time zone");
    app.expect(Role::List, "Time zone");
    app.click(Role::ComboBox, "Time zone");
    app.expect_none(Role::List, "Time zone");
}

#[test]
fn tab_closes_the_list_and_moves_on() {
    let mut app = showing(Show::Zone);
    tab_to_control(&mut app);
    app.press("Enter");
    app.press("Tab");
    app.expect_none(Role::List, "Time zone");
    assert_eq!(focused(&mut app), "After");
}

#[test]
fn the_wheel_scrolls_the_list_without_moving_the_light() {
    let mut app = showing(Show::Zone);
    app.click(Role::ComboBox, "Time zone");
    app.scroll(Role::ListItem, "Cairo", Vector::new(0.0, 30.0));
    app.expect_none(Role::ListItem, "Berlin");
    app.expect(Role::ListItem, "Dublin");
    assert!(!has(&mut app, Role::ListItem, "Dublin", State::Selected));
    app.scroll(Role::ListItem, "Dublin", Vector::new(0.0, -30.0));
    app.expect(Role::ListItem, "Berlin");
}

#[test]
fn the_list_opens_under_the_box_at_least_as_wide_as_it() {
    let mut app = showing(Show::Zone);
    app.click(Role::ComboBox, "Time zone");
    let [box_x, box_y, box_width, box_height] = at(&mut app, Role::ComboBox, "Time zone");
    let [list_x, list_y, list_width, _] = at(&mut app, Role::List, "Time zone");
    assert!(list_x >= box_x && list_x - box_x <= 4, "{list_x} against {box_x}");
    assert!(list_width >= box_width);
    assert!(list_y >= box_y + box_height, "under the box: {list_y} against {box_y} + {box_height}");
}

#[test]
fn the_list_opens_over_the_box_when_the_window_has_more_room_there() {
    let mut app = showing(Show::ZoneLow);
    app.resize(320, 400);
    // The window server flips the list against the screen, which is the
    // window's size here.
    app.set_screen(0, 0, 320, 400);
    app.click(Role::ComboBox, "Time zone");
    let [_, box_y, _, _] = at(&mut app, Role::ComboBox, "Time zone");
    let [_, list_y, _, list_height] = at(&mut app, Role::List, "Time zone");
    assert!(list_y + list_height <= box_y, "over the box: {list_y} + {list_height} to {box_y}");
    app.click(Role::ListItem, "Oslo");
    assert_eq!(ran(), [Prefs::Zone("Oslo".to_owned())]);
}

#[test]
fn a_derived_enums_combo_lists_its_variants_by_their_messages() {
    let mut app = showing(Show::Shade);
    app.click(Role::ComboBox, "Color");
    for shade in ["Red", "Orange", "Yellow", "Green", "Blue", "Violet"] {
        app.expect(Role::ListItem, shade);
    }
    assert!(has(&mut app, Role::ListItem, "Green", State::Selected));
    app.click(Role::ListItem, "Violet");
    assert_eq!(ran(), [Prefs::Shade(Shade::Violet)]);
}

#[test]
fn a_combo_box_with_no_choices_says_so_and_picks_nothing() {
    let mut app = TestApp::showing(EmptyForm);
    ran();
    app.click(Role::ComboBox, "Time zone");
    app.expect(Role::ListItem, "No choices");
    app.click(Role::ListItem, "No choices");
    assert_eq!(ran(), []);
    app.expect_none(Role::List, "Time zone");
}

/// A form whose combo box has nothing to list.
struct EmptyForm;

impl Component for EmptyForm {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        let none = std::iter::empty();
        col![choice("None".to_owned(), Prefs::Zone).of(none).label(|zone| Text::data(zone)).combo()]
            .into_element()
    }

    fn run(&mut self, command: Prefs, _cx: &mut Cx<EmptyForm>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

// Words in the person's language.

impl SetsValue<Lid> for Cmd {
    fn with_value(self, value: Lid) -> Cmd {
        Cmd::Pin(value == Lid::Sleep)
    }
}

#[test]
fn a_change_of_language_reads_the_choices_again() {
    let mut shared = Shared::for_tests();
    let mut catalog = Catalog::new();
    catalog.add(
        "fr",
        "lid-sleep = Mettre en veille\n\
         lid-dim = \u{00C9}teindre l\u{2019}\u{00E9}cran compl\u{00E8}tement\n\
         lid-nothing = Ne rien faire\n",
    );
    shared.catalog = Arc::new(catalog);
    let tokens = Rc::new(Resolved::built_in().clone());
    let view = col![choice(Lid::Dim, |lid| Cmd::Pin(lid == Lid::Sleep))];
    let english = Env::new(Scheme::Dark, Rc::clone(&tokens), &shared);
    let mut window = shown_in(english, &view, 600.0, 200.0);
    let width = |window: &WindowTree| window.node(&[0, 0]).unwrap().place.width();
    let before = width(&window);

    shared.set_languages(&["fr".to_owned()]);
    window.set_env(Env::new(Scheme::Dark, tokens, &shared));
    window.layout(Size::new(600.0, 200.0));
    assert!(width(&window) > before, "the group is as wide as the French labels");
}

#[test]
fn a_combo_boxs_list_hangs_from_the_edge_the_box_starts_at() {
    use crate::widget::Edge;
    for rtl in [false, true] {
        let mut app = showing(Show::Zone);
        if rtl {
            app.set_direction(crate::testing::Direction::RightToLeft);
        }
        tab_to_control(&mut app);
        app.press("Enter");
        let (from, toward) = if rtl {
            (Edge::BottomRight, Edge::BottomLeft)
        } else {
            (Edge::BottomLeft, Edge::BottomRight)
        };
        assert_eq!(app.declared_popups(), [(from, toward)], "rtl {rtl}");
    }
}

#[test]
fn a_choice_reads_in_english_where_the_app_has_no_translation() {
    use crate::i18n::Translations;
    let label = |lid: Lid| crate::arg::Choices::label(&lid);
    let said = Translations::new(&["fr-FR"], &Catalog::new()).format(&label(Lid::Sleep));
    assert_eq!(said, "Sleep");
}

/// What is wrong with it is told at that line, and allowed there.
#[test]
fn a_choice_knows_the_line_that_made_it() {
    let line = line!() + 1;
    let (one, several) = (choice(Lid::Sleep, Prefs::Lid), choices(Vec::new(), Prefs::Faces));
    let made: [Element<Prefs>; 2] = [one.segmented().into_element(), several.into_element()];
    for element in made {
        assert!(element.node.made.place().is_none_or(|made| made.line() == line), "{line}");
    }
}

impl SetsValue<u32> for Prefs {
    fn with_value(self, value: u32) -> Prefs {
        match self {
            Prefs::Ink(_) => Prefs::Ink(value),
            other => panic!("{other:?} has no ink"),
        }
    }
}

#[derive(Default)]
struct Inks(u32);

impl Component for Inks {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        let inks = choice(self.0, Prefs::Ink)
            .of([0, 1, 2])
            .label(|ink| Text::verbatim(["Black", "Red", "Blue"][*ink as usize]))
            .drawn(|_| crate::text(Text::verbatim("drawn words")).into_element());
        col![button(Prefs::Before), inks, button(Prefs::After)].into_element()
    }

    fn run(&mut self, command: Prefs, _: &mut Cx<Inks>) {
        if let Prefs::Ink(ink) = command {
            self.0 = ink;
        }
    }
}

#[test]
fn drawn_items_are_one_radio_group_and_one_stop_whose_arrows_choose() {
    let mut app = TestApp::showing(Inks(1));
    app.expect(Role::RadioGroup, "Ink");
    assert!(app.find(Role::RadioButton, "Red").is_checked());
    app.expect_none(Role::Label, "drawn words");
    app.press("Tab");
    assert_eq!(focused(&mut app), "Red", "Tab lands on the chosen item");
    app.press("Right");
    assert_eq!(focused(&mut app), "Blue");
    assert!(app.find(Role::RadioButton, "Blue").is_checked());
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
}

thread_local! {
    /// What the pots' commands were, since a test last asked.
    static WROTE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Three inks that a second press writes with, but for the dry one.
#[derive(Default)]
struct Pots {
    ink: u32,
}

impl Component for Pots {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        choice(self.ink, Prefs::Ink)
            .of([0, 1, 2])
            .label(|ink| Text::verbatim(["Black", "Red", "Dry"][*ink as usize]))
            .drawn(|_| crate::text(Text::verbatim("a pot")).into_element())
            .describe(|_| Text::verbatim(""))
            .on_activate(Prefs::Write)
            .into_element()
    }

    fn run(&mut self, command: Prefs, _: &mut Cx<Pots>) {
        WROTE.with_borrow_mut(|wrote| wrote.push(format!("{command:?}")));
        if let Prefs::Ink(ink) = command {
            self.ink = ink;
        }
    }

    fn command_state(&self, command: &Prefs) -> CommandState {
        match command {
            Prefs::Write(2) => CommandState::unavailable(Text::verbatim("It is dry")),
            _ => CommandState::available(),
        }
    }
}

fn wrote() -> Vec<String> {
    WROTE.with_borrow_mut(std::mem::take)
}

#[test]
fn a_second_press_on_a_drawn_item_and_enter_send_what_on_activate_gives() {
    let mut app = TestApp::showing(Pots::default());
    app.click(Role::RadioButton, "Red");
    assert_eq!(wrote(), ["Ink(1)"]);
    app.advance(Duration::from_secs(1));
    app.click(Role::RadioButton, "Red");
    app.advance(Duration::from_secs(1));
    assert!(wrote().is_empty(), "two single presses, the second on the chosen one");
    app.double_click(Role::RadioButton, "Red");
    app.advance(Duration::from_secs(1));
    assert_eq!(wrote(), ["Write(1)"]);
    app.double_tap(Role::RadioButton, "Black");
    assert_eq!(wrote(), ["Ink(0)", "Write(0)"]);
    // A finger moves no focus, which the click before gave to "Red".
    app.press("Space");
    app.press("Enter");
    assert_eq!(wrote(), ["Ink(1)", "Write(1)"]);
}

#[test]
fn the_reader_chooses_a_drawn_item_and_then_activates_it() {
    let mut app = TestApp::showing(Pots::default());
    for sent in ["Ink(1)", "Write(1)"] {
        app.find(Role::RadioButton, "Red").perform(Action::Default);
        assert_eq!(wrote(), [sent]);
    }
}

#[test]
fn a_drawn_item_whose_activation_cannot_run_is_chosen_and_sends_nothing_more() {
    let mut app = TestApp::showing(Pots::default());
    app.double_click(Role::RadioButton, "Dry");
    app.press("Enter");
    assert_eq!(wrote(), ["Ink(2)"]);
}

#[test]
#[should_panic(expected = "`.on_activate` is for a choice whose items `.drawn` shows")]
fn on_activate_of_a_choice_that_shows_words_is_a_bug() {
    let _: Element<Prefs> =
        choice(Lid::Sleep, Prefs::Lid).on_activate(|_| Prefs::After).into_element();
}

/// Two cards, of which the first is higher.
#[derive(Default)]
struct Cards;

impl Component for Cards {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        let card = |high: &u32| {
            crate::canvas(|_, _| {})
                .describe(Text::verbatim("A card"))
                .width(Length::Fixed(80.0))
                .min_height(f64::from(*high))
        };
        choice(40, Prefs::Ink)
            .of([40, 20])
            .label(|high| Text::verbatim(["Low", "High"][usize::from(*high == 40)]))
            .drawn(card)
            .spacing(14.0)
            .align_self(Align::Start)
    }

    fn run(&mut self, _: Prefs, _: &mut Cx<Cards>) {}
}

#[test]
fn drawn_items_in_a_row_are_equally_high_and_as_far_apart_as_the_app_says() {
    let mut app = TestApp::showing(Cards);
    let [left, top, width, height] = at(&mut app, Role::RadioButton, "High");
    let low = at(&mut app, Role::RadioButton, "Low");
    assert_eq!(low, [left + width + 14, top, width, height]);
}

#[test]
fn the_ground_under_a_card_the_pointer_is_over_is_as_round_as_the_card() {
    let drawn = |outline: Option<Outline>| {
        let item = move |_: &bool| {
            let item = col![].width(Length::Fixed(40.0)).height(Length::Fixed(40.0));
            outline.map_or_else(|| item.clone(), |outline| item.clone().clip(outline))
        };
        let one = choice(true, Cmd::Pin).of([true]).label(|_| Text::verbatim("High"));
        let view = col![one.drawn(item)].padding(10.0);
        let mut window = shown_in(Env::for_tests(), &view, 60.0, 60.0);
        let ground = pixel(&pixels(&mut window, 60, 60), 60, 7, 30);
        window.event(&pointer(PointerPhase::Move, Point::new(30.0, 30.0)));
        let data = pixels(&mut window, 60, 60);
        // Three past the item, in the middle of its side and at its corner.
        [(7, 30), (9, 9)].map(|(x, y)| pixel(&data, 60, x, y) != ground)
    };
    assert_eq!(drawn(None), [true, true]);
    assert_eq!(drawn(Some(Outline::Circle)), [true, false]);
}

#[derive(Default)]
struct SomeLids;

impl Component for SomeLids {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        choice(Lid::Dim, Prefs::Lid).of([Lid::Nothing, Lid::Dim]).into_element()
    }

    fn run(&mut self, _: Prefs, _: &mut Cx<SomeLids>) {}
}

#[test]
fn some_of_an_enum_s_values_read_as_the_enum_names_them() {
    let mut app = TestApp::showing(SomeLids);
    assert!(app.find(Role::RadioButton, "Turn off the screen").is_checked());
    app.expect(Role::RadioButton, "Do nothing");
    app.expect_none(Role::RadioButton, "Sleep");
}

/// Two drawn items, the first of which says what its drawing shows when
/// `said`.
struct Records {
    said: bool,
}

impl Component for Records {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        let drawn = choice(1, Prefs::Ink)
            .of([1, 2])
            .label(|game| Text::verbatim(["One", "Two"][*game as usize - 1]))
            .drawn(|_| crate::text(Text::verbatim("Won 23 of 41")).into_element());
        if self.said {
            drawn
                .describe(|game| Text::verbatim(["Won 23 of 41", ""][*game as usize - 1]))
                .into_element()
        } else {
            drawn.into_element()
        }
    }

    fn run(&mut self, _: Prefs, _: &mut Cx<Records>) {}
}

#[test]
fn a_drawn_item_tells_the_reader_what_it_shows() {
    let mut app = TestApp::showing(Records { said: true });
    let one = app.find(Role::RadioButton, "One").description();
    assert_eq!(one, "Won 23 of 41");
    // An empty text says that the name tells all.
    app.check_accessibility();
}

#[test]
#[should_panic(expected = "is drawn and nothing describes it")]
fn a_drawn_item_that_nothing_describes_fails_the_accessibility_check() {
    TestApp::showing(Records { said: false }).check_accessibility();
}

/// Cards that wrap into rows, beside a line of words.
struct Beside {
    cards_first: bool,
}

impl Component for Beside {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        let words = crate::text(Text::verbatim("Best times of the last week and month"));
        let cards = choice(0, Prefs::Ink)
            .of([0, 1, 2, 3, 4])
            .label(|card| Text::verbatim(["A", "B", "C", "D", "E"][*card as usize]))
            .drawn(|_| {
                crate::text(Text::verbatim("A card")).into_element().width(Length::Fixed(150.0))
            });
        if self.cards_first {
            crate::row![cards, words].into_element()
        } else {
            crate::row![words, cards].into_element()
        }
    }

    fn run(&mut self, _: Prefs, _: &mut Cx<Beside>) {}
}

#[test]
fn a_wrapped_choice_in_a_row_takes_no_more_from_its_neighbor_than_it_fills() {
    for cards_first in [true, false] {
        let mut app = TestApp::showing(Beside { cards_first });
        app.resize(640, 480);
        let cards = at(&mut app, Role::RadioGroup, "Ink");
        let words = at(&mut app, Role::Label, "Best times of the last week and month");
        // Two cards fill a row, and the words stay whole on one line.
        assert_eq!(cards[2], 309, "{cards_first}: {cards:?}");
        assert!(words[3] < 25, "{cards_first}: {words:?}");
    }
}

#[test]
fn the_focus_stays_with_a_choice_that_becomes_a_combo_box() {
    let mut app = showing(Show::LidStrip);
    tab_to_control(&mut app);
    let on = focused(&mut app);
    assert!(app.find(Role::RadioButton, &on).has_focus());
    app.resize(100, 300);
    assert!(app.find(Role::ComboBox, "When the lid closes").has_focus());
    app.resize(700, 300);
    assert!(app.find(Role::RadioButton, &on).has_focus());
}

#[test]
#[should_panic(expected = "`.describe` is for a choice whose items `.drawn` shows")]
fn a_choice_that_shows_words_takes_no_description() {
    let described = choice(Lid::Sleep, Prefs::Lid).describe(|_| Text::verbatim("Quiet"));
    let _: Element<Prefs> = described.segmented().into_element();
}

/// What a pen may write with, in a box, with how much there is of each.
#[derive(Default)]
struct Pens(u32);

impl Component for Pens {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        let pens = choice(self.0, Prefs::Ink)
            .of([0, 1, 2])
            .label(|ink| Text::verbatim(["Black", "Red", "Blue"][*ink as usize]))
            .listed()
            .icon(|ink| ["folder", "edit-copy", "edit-delete"][*ink as usize])
            .trailing(|ink| Text::verbatim(["6 pens", "nobody", "System only"][*ink as usize]));
        col![button(Prefs::Before), pens, button(Prefs::After)].into_element()
    }

    fn run(&mut self, command: Prefs, _: &mut Cx<Pens>) {
        if let Prefs::Ink(ink) = command {
            self.0 = ink;
        }
    }
}

#[test]
fn a_listed_choice_is_a_radio_group_of_lines_whose_arrows_choose() {
    let mut app = TestApp::showing(Pens(1));
    app.expect(Role::RadioGroup, "Ink");
    assert!(app.find(Role::RadioButton, "Red").is_checked());
    app.press("Tab");
    assert_eq!(focused(&mut app), "Red", "Tab lands on the chosen line");
    app.press("Down");
    assert!(app.find(Role::RadioButton, "Blue").is_checked());
    app.click(Role::RadioButton, "Black");
    assert!(app.find(Role::RadioButton, "Black").is_checked());
    app.press("Tab");
    assert_eq!(focused(&mut app), "After");
    app.check_accessibility();
}

#[test]
fn the_reader_says_what_is_at_the_end_of_a_listed_line_after_its_name_and_once() {
    let mut app = TestApp::showing(Pens(1));
    let id = app.find(Role::RadioButton, "Red").id();
    let said = app.tree().node(id).map(|node| node.description.clone());
    assert_eq!(said.as_deref(), Some("nobody"));
    app.expect_none(Role::Label, "nobody");
}

#[test]
fn a_listed_choice_in_its_variants() {
    let view = col![Pens(1).view()].padding(8.0);
    crate::controls::golden::sheets("choice_listed", Size::new(240.0, 170.0), &view);
}
