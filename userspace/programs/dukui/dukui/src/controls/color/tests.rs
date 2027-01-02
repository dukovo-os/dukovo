// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A color well in a window, as a person and the screen reader meet it: the
//! button, each part of the chooser, what they send and undo, the keyboard,
//! right to left, a well that cannot run, and the pictures of both.

use std::cell::RefCell;

use super::color_well;
use super::panel::Shown;
use crate::access::{Action, Role};
use crate::clipboard::ClipboardData;
use crate::controls::golden::{sheets, sheets_in_scheme};
use crate::controls::own::Own;
use crate::layout::{Size, Vector};
use crate::style::{Color, NamedColor, Scheme, Token};
use crate::testing::{Announcement, Direction, TestApp};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, SetsValue, Text, col,
};

thread_local! {
    static RAN: RefCell<Vec<Color>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Color> {
    RAN.with_borrow_mut(std::mem::take)
}

fn hex(code: &str) -> Color {
    Color::parse(code).expect("a color")
}

/// The color of the drawing.
fn blue() -> Color {
    hex("#5C8FCB")
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Ink(Color),
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        "pen.ink"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Ink"))
    }

    fn same_but_value(&self, _other: &Command) -> bool {
        true
    }
}

impl SetsValue<Color> for Command {
    fn with_value(self, value: Color) -> Command {
        Command::Ink(value)
    }
}

/// A pen whose ink the person chooses.
#[derive(Default)]
struct Pen {
    ink: Option<Color>,
    has_alpha: bool,
    readable: bool,
    own_swatches: bool,
    is_dry: bool,
}

impl Component for Pen {
    type Command = Command;

    fn run(&mut self, command: Command, cx: &mut Cx<Pen>) {
        let Command::Ink(color) = command;
        RAN.with_borrow_mut(|ran| ran.push(color));
        let before = self.ink.replace(color).unwrap_or_else(blue);
        cx.undo(Command::Ink(before));
    }

    fn view(&self) -> Element<Command> {
        let mut well = color_well(self.ink.unwrap_or_else(blue), Command::Ink).eyedropper();
        if self.has_alpha {
            well = well.alpha();
        }
        if self.readable {
            well = well.readable_on(Token::Background);
        }
        if self.own_swatches {
            well = well.swatches([hex("#102030"), hex("#FFEECC")]);
        }
        col![well].padding(20.0)
    }

    fn command_state(&self, _command: &Command) -> CommandState {
        if self.is_dry {
            CommandState::unavailable(Text::verbatim("The pen is dry"))
        } else {
            CommandState::available()
        }
    }
}

fn showing(pen: Pen) -> TestApp {
    ran();
    let mut app = TestApp::showing(pen);
    app.settle();
    app
}

/// The pen with its chooser open, and the keyboard in the field.
fn open(pen: Pen) -> TestApp {
    let mut app = showing(pen);
    app.click(Role::Button, "Ink");
    app.settle();
    said(&mut app);
    app
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|Announcement { text, .. }| text).collect()
}

fn code(app: &mut TestApp) -> String {
    app.find(Role::TextField, "Code").value()
}

/// Puts the keyboard in the box, with all of its text selected.
fn into_code(app: &mut TestApp) {
    app.find(Role::TextField, "Code").perform(Action::Focus);
    app.press("Ctrl+A");
}

fn is_open(app: &mut TestApp) -> bool {
    app.find(Role::Button, "Ink").is_expanded()
}

#[test]
fn a_well_reads_as_a_button_with_the_name_and_the_code_of_its_color() {
    let mut app = showing(Pen::default());
    assert_eq!(app.find(Role::Button, "Ink").value(), "Blue, #5C8FCB");
    assert!(!is_open(&mut app));
}

#[test]
fn a_press_opens_the_chooser_with_the_keyboard_in_its_field() {
    let mut app = open(Pen::default());
    assert!(is_open(&mut app));
    assert_eq!(code(&mut app), "#5C8FCB");
    app.press("Down");
    assert_eq!(ran().len(), 1, "the arrow is the field's");
    assert_eq!(said(&mut app), ["Blue, saturation 55%, brightness 79%"]);
}

#[test]
fn the_arrows_move_the_ring_by_a_hundredth_and_with_shift_by_ten() {
    let mut app = open(Pen { ink: Some(hex("#804040")), ..Pen::default() });
    app.press("Right");
    assert_eq!(ran(), [hex("#803F3F")], "a saturation of 51 percent");
    app.press("Shift+Up");
    assert_eq!(ran(), [hex("#994B4B")], "a brightness of 60 percent");
    app.press("Home");
    assert_eq!(ran(), [hex("#999999")]);
    app.press("End");
    assert_eq!(ran(), [hex("#990000")], "the gray kept its hue");
}

#[test]
fn the_field_reads_as_two_sliders() {
    let mut app = open(Pen { ink: Some(hex("#804040")), ..Pen::default() });
    assert_eq!(app.find(Role::Slider, "Saturation").value(), "50%");
    app.find(Role::Slider, "Brightness").perform(Action::SetValue(100.0));
    assert_eq!(ran(), [hex("#FF8080")]);
}

#[test]
fn a_drag_in_the_field_is_one_step_to_undo() {
    let mut app = open(Pen::default());
    let place = app.find(Role::Group, "Saturation and brightness").place();
    let [left, top, width, height] = place.expect("the field shows").map(f64::from);
    let middle = (left + width / 2.0, top + height / 2.0);
    app.drag_by(middle, Vector::new(width, -height));
    let sent = ran();
    assert!(sent.len() > 1, "each place on the way is sent");
    assert_eq!(sent.last(), Some(&hex("#0074FF")), "the pure color of the hue");
    app.press("Enter");
    app.press("Ctrl+Z");
    assert_eq!(ran(), [blue()], "one step gives back the first color");
}

#[test]
fn escape_gives_back_the_color_from_before_and_enter_keeps_the_new_one() {
    let mut app = open(Pen::default());
    app.press("Shift+Up Shift+Right");
    ran();
    app.press("Escape");
    assert_eq!(ran(), [blue()]);
    assert!(!is_open(&mut app));

    app.press("Space");
    app.press("Shift+Up");
    let kept = ran();
    app.press("Enter");
    assert_eq!(ran(), []);
    assert!(!is_open(&mut app));
    assert_eq!(kept.len(), 1);
}

#[test]
fn escape_with_nothing_changed_sends_nothing() {
    let mut app = open(Pen::default());
    app.press("Escape");
    assert_eq!(ran(), []);
    assert!(!is_open(&mut app));
}

#[test]
fn a_press_outside_keeps_the_color() {
    let mut app = open(Pen::default());
    app.press("Shift+Up");
    let sent = ran();
    app.drag_by((5.0, 5.0), Vector::new(0.0, 0.0));
    app.settle();
    assert_eq!(ran(), []);
    assert!(!is_open(&mut app));
    assert_eq!(sent.len(), 1);
}

#[test]
fn the_bar_of_hues_says_the_hue_and_moves_with_the_keys() {
    let mut app = open(Pen { ink: Some(hex("#FF0000")), ..Pen::default() });
    assert_eq!(app.find(Role::Slider, "Hue").value(), "Red, 0");
    app.find(Role::Slider, "Hue").perform(Action::SetValue(120.0));
    assert_eq!(ran(), [hex("#00FF00")]);
    app.press("Tab Shift+Right");
    assert_eq!(app.find(Role::Slider, "Hue").value(), "Mint, light, 156");
}

#[test]
fn the_bar_of_opacity_shows_only_where_the_app_asks_for_it() {
    let mut app = open(Pen::default());
    app.expect_none(Role::Slider, "Opacity");
    drop(app);
    let mut app = open(Pen { has_alpha: true, ..Pen::default() });
    app.find(Role::Slider, "Opacity").perform(Action::SetValue(0.5));
    assert_eq!(ran(), [hex("#5C8FCB80")]);
    assert_eq!(code(&mut app), "#5C8FCB80");
}

#[test]
fn a_code_typed_is_taken_once_it_is_whole() {
    let mut app = open(Pen::default());
    into_code(&mut app);
    app.type_text("#1E90");
    assert_eq!(ran(), [], "more digits may follow");
    app.type_text("FF");
    assert_eq!(ran(), [hex("#1E90FF")]);
    assert_eq!(code(&mut app), "#1E90FF");
}

#[test]
fn a_short_code_and_the_names_of_css_are_taken_with_enter() {
    for (typed, color) in [("#abc", "#AABBCC"), ("tomato", "#FF6347"), ("rgb(1 2 3)", "#010203")] {
        let mut app = open(Pen::default());
        into_code(&mut app);
        app.type_text(typed);
        app.press("Enter");
        assert_eq!(ran().last(), Some(&hex(color)), "{typed}");
        assert!(!is_open(&mut app), "{typed}");
    }
}

#[test]
fn a_code_that_is_no_color_is_said_under_the_box_and_changes_nothing() {
    let mut app = open(Pen::default());
    into_code(&mut app);
    app.type_text("blurple");
    let wrong = "This is not a color.";
    let is_said = |app: &mut TestApp| app.find(Role::TextField, "Code").description() == wrong;
    assert!(!is_said(&mut app), "not while typing");
    said(&mut app);
    app.press("Enter");
    assert_eq!(said(&mut app), [wrong]);
    assert!(is_said(&mut app));
    assert_eq!(code(&mut app), "blurple");
    assert_eq!(ran(), []);
    assert!(is_open(&mut app));
}

#[test]
fn a_swatch_sets_the_color_and_the_chooser_stays() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Red");
    let red = ran();
    assert_eq!(red.len(), 1);
    assert_eq!(code(&mut app), super::code::write(red[0]));
    assert!(app.find(Role::Button, "Red").is_selected());
    assert!(is_open(&mut app));
}

#[test]
fn the_swatches_are_one_stop_with_the_arrows_between_them() {
    let mut app = open(Pen { own_swatches: true, ..Pen::default() });
    app.find(Role::Button, "Blue, dark").perform(Action::Focus);
    app.press("Right Space");
    assert_eq!(ran(), [hex("#FFEECC")]);
}

#[test]
fn a_color_that_was_kept_is_offered_the_next_time() {
    let mut app = open(Pen::default());
    app.expect_none(Role::Group, "Used last");
    app.press("Home Enter Space");
    app.settle();
    app.expect(Role::Group, "Used last");
    app.press("End Escape Space");
    app.settle();
    let mut used = app.within(Role::Group, "Used last");
    used.expect(Role::Button, "Gray, light");
    used.expect_none(Role::Button, "Blue");
}

#[test]
fn what_can_be_read_is_said_with_the_nearest_color_that_can() {
    let mut app = open(Pen { ink: Some(hex("#203040")), readable: true, ..Pen::default() });
    app.find_containing(Role::Label, "Readable on this window: no");
    app.click(Role::Button, "Use Nearest Readable");
    app.find_containing(Role::Label, "Readable on this window: yes");
    assert_eq!(ran().len(), 1);
}

#[test]
fn a_color_is_picked_from_the_screen() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Pick from Screen");
    assert_eq!(ran(), []);
    app.pick_color_at((2.0, 2.0));
    let ground = ran();
    assert_eq!(ground.len(), 1);
    assert_eq!(code(&mut app), super::code::write(ground[0]));
}

#[test]
fn a_color_that_the_person_points_at_anywhere_is_the_wells() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Pick from Screen");
    app.answer_color(Some(hex("#2E8B57")));
    assert_eq!(ran(), [hex("#2E8B57")]);
    assert_eq!(code(&mut app), "#2E8B57");
}

#[test]
fn a_person_who_leaves_the_eyedropper_changes_nothing_and_may_ask_again() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Pick from Screen");
    app.answer_color(None);
    assert_eq!(ran(), []);
    app.click(Role::Button, "Pick from Screen");
    app.answer_color(Some(hex("#2E8B57")));
    assert_eq!(ran(), [hex("#2E8B57")]);
}

#[test]
#[should_panic(expected = "nothing asked for a color from the screen")]
fn a_color_that_came_leaves_nobody_waiting_for_another() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Pick from Screen");
    app.answer_color(Some(hex("#2E8B57")));
    app.answer_color(Some(hex("#FFFFFF")));
}

#[test]
fn the_person_is_told_what_the_color_is_for_and_is_asked_once() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Pick from Screen");
    app.click(Role::Button, "Pick from Screen");
    let asked = app.colors_asked();
    let reasons: Vec<_> = asked.iter().map(|asked| asked.reason.as_str()).collect();
    assert_eq!(reasons, ["Ink", "Ink"]);
    let waits: Vec<_> = asked.iter().map(|asked| !asked.end.is_stopped()).collect();
    assert_eq!(waits, [false, true], "the first is taken back");
}

#[test]
fn a_window_that_closes_takes_its_question_back() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Pick from Screen");
    app.window(0).close();
    assert!(app.colors_asked().iter().all(|asked| asked.end.is_stopped()));
}

#[test]
fn a_window_server_that_ends_leaves_the_well_as_it_was() {
    let mut app = open(Pen::default());
    app.click(Role::Button, "Pick from Screen");
    let asked = app.colors_asked();
    app.end_window_server();
    app.settle();
    app.start_window_server();
    app.settle();
    assert!(asked[0].end.is_stopped());
    assert_eq!(ran(), []);
}

#[test]
fn a_well_copies_its_code_and_takes_one_that_is_pasted() {
    let mut app = showing(Pen::default());
    app.find(Role::Button, "Ink").perform(Action::Focus);
    app.press("Ctrl+C");
    assert_eq!(app.clipboard().expect("a copy").as_text(), Some("#5C8FCB"));
    app.set_clipboard(&ClipboardData::text("gold"));
    app.press("Ctrl+V");
    app.settle();
    assert_eq!(ran(), [hex("#FFD700")]);
}

#[test]
fn right_to_left_the_field_is_mirrored() {
    let mut app = showing(Pen { ink: Some(hex("#804040")), ..Pen::default() });
    app.set_direction(Direction::RightToLeft);
    app.click(Role::Button, "Ink");
    app.settle();
    app.press("Left");
    assert_eq!(ran(), [hex("#803F3F")], "left is toward the pure color");
}

#[test]
fn a_well_that_cannot_run_takes_no_focus_and_says_why() {
    let mut app = showing(Pen { is_dry: true, ..Pen::default() });
    app.press("Tab Space");
    app.click(Role::Button, "Ink");
    assert_eq!(ran(), []);
    app.expect_none(Role::TextField, "Code");
    assert_eq!(app.find(Role::Button, "Ink").reason(), "The pen is dry");
}

#[test]
fn a_color_set_from_elsewhere_while_the_chooser_is_open_is_not_taken_back() {
    let mut app = open(Pen::default());
    app.press("Shift+Up");
    app.run(Command::Ink(hex("#FF6347")));
    app.settle();
    assert_eq!(code(&mut app), "#FF6347", "the chooser shows what the app holds");
    ran();
    app.press("Escape");
    assert_eq!(ran(), [], "the person changed nothing since");

    app.press("Space");
    app.run(Command::Ink(hex("#00FF00")));
    app.press("Shift+Down");
    ran();
    app.press("Escape");
    assert_eq!(ran(), [hex("#00FF00")]);
}

#[test]
fn without_the_bar_of_opacity_every_color_chosen_is_opaque() {
    let mut app = open(Pen { ink: Some(hex("#80404080")), ..Pen::default() });
    app.press("Right");
    assert_eq!(ran(), [hex("#803F3F")], "the field");
    app.press("Escape");
    assert_eq!(ran(), [hex("#80404080")], "what the app held comes back whole");
}

#[test]
fn a_long_text_pasted_into_the_box_is_cut_and_is_no_color() {
    let mut app = open(Pen::default());
    into_code(&mut app);
    app.set_clipboard(&ClipboardData::text("f".repeat(10_000_000)));
    app.press("Ctrl+V");
    app.settle();
    assert!(code(&mut app).len() <= super::code::LONGEST);
    app.press("Enter");
    assert_eq!(ran(), []);
    assert!(is_open(&mut app));
}

#[test]
fn a_code_left_half_typed_keeps_the_last_whole_color() {
    let mut app = open(Pen::default());
    into_code(&mut app);
    app.type_text("#1E90F");
    app.drag_by((5.0, 5.0), Vector::new(0.0, 0.0));
    app.settle();
    assert!(!is_open(&mut app));
    assert_eq!(ran(), []);
    assert_eq!(app.find(Role::Button, "Ink").value(), "Blue, #5C8FCB");
}

/// Two wells, the second of which the app takes away.
struct Pair {
    has_second: bool,
}

/// Which well a color is for, or that the second goes.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    First(Color),
    Second(Color),
    Drop,
}

impl Commands for Of {
    fn id(&self) -> &'static str {
        match self {
            Of::First(_) => "pair.first",
            Of::Second(_) => "pair.second",
            Of::Drop => "pair.drop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Of::First(_) => "First",
            Of::Second(_) => "Second",
            Of::Drop => "Drop",
        }))
    }
}

impl SetsValue<Color> for Of {
    fn with_value(self, value: Color) -> Of {
        match self {
            Of::First(_) => Of::First(value),
            Of::Second(_) => Of::Second(value),
            Of::Drop => Of::Drop,
        }
    }
}

impl Component for Pair {
    type Command = Of;

    fn view(&self) -> Element<Of> {
        let second = self.has_second.then(|| color_well(blue(), Of::Second));
        col![color_well(blue(), Of::First), second].padding(20.0).spacing(40.0)
    }

    fn run(&mut self, command: Of, _: &mut Cx<Pair>) {
        match command {
            Of::First(color) | Of::Second(color) => RAN.with_borrow_mut(|ran| ran.push(color)),
            Of::Drop => self.has_second = false,
        }
    }
}

#[test]
fn a_chooser_goes_with_its_well_and_the_keyboard_to_what_is_left() {
    ran();
    let mut app = TestApp::showing(Pair { has_second: true });
    app.settle();
    app.click(Role::Button, "Second");
    app.settle();
    app.expect(Role::TextField, "Code");

    app.run(Of::Drop);
    app.settle();
    app.expect_none(Role::TextField, "Code");
    assert_eq!(ran(), [], "it sent no color as it went");
    app.press("Space");
    app.settle();
    assert!(app.find(Role::Button, "First").is_expanded(), "the keyboard is on what is left");
}

#[test]
fn whether_a_color_can_be_read_is_told_of_the_scheme_in_use() {
    let mut app = showing(Pen { readable: true, ..Pen::default() });
    let mut told = |scheme| {
        app.set_scheme(scheme);
        app.click(Role::Button, "Ink");
        app.settle();
        let words = app.find_containing(Role::Label, "Readable on this window").text();
        app.press("Escape");
        words
    };
    assert!(told(Scheme::Dark).contains(": yes"));
    assert!(told(Scheme::Light).contains(": no"));
}

/// The chooser as its popover shows it in `scheme`, without the popover.
fn chooser(readable: bool, scheme: Scheme) -> Element<Own> {
    let tokens = crate::controls::golden::tokens(scheme);
    let of = |token| crate::window_tree::paint::color(tokens.color(token));
    let named = NamedColor::ALL.map(|named| of(Token::Label(named)));
    let color = if readable { blue() } else { hex("#2B466480") };
    let shown = Shown {
        name: Text::verbatim("Ink"),
        shade: super::hue::Shade::of(color),
        color,
        code: if readable { "#5C8FCB" } else { "blurple" },
        is_wrong: !readable,
        has_alpha: !readable,
        swatches: &named,
        used: if readable { &[] } else { &named[2..5] },
        ground: Some(of(Token::Pane)),
        eyedropper: readable,
    };
    shown.view()
}

#[test]
fn a_chooser_in_its_variants() {
    let view = |scheme| col![chooser(true, scheme)].padding(16.0);
    sheets_in_scheme("color-chooser", Size::new(306.0, 330.0), &view);
}

#[test]
fn a_chooser_with_a_wrong_code_in_its_variants() {
    let view = |scheme| col![chooser(false, scheme)].padding(16.0);
    sheets_in_scheme("color-chooser-wrong", Size::new(306.0, 400.0), &view);
}

#[test]
fn wells_in_their_variants() {
    let well = |code: &str| color_well::<Command, _>(hex(code), Command::Ink);
    let view: Element<Command> =
        col![well("#5C8FCB"), well("#FFFFFF"), well("#000000"), well("#E5484D60")]
            .spacing(8.0)
            .padding(12.0);
    sheets("color-well", Size::new(72.0, 160.0), &view);
}
