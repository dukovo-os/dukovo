// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tooltips, popovers, popover buttons and hover cards driven as a person
//! drives them (section 20.2 of the design): the pointer rests on an
//! element and its tip shows after the rest; the keyboard's focus shows
//! one too; a popover opens from state and closes by Escape or a press
//! outside; a hover card opens from its rest and, held, from Show Details;
//! a meter's tooltip says what its color means, and a failed picture's
//! Retry button's why it failed.
//! Reduce transparency and the time to read are set as the person's
//! settings are. The golden images are of each, in every variant.

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Key, Named, Role as Shell};

use crate::access::{Action, Role};
use crate::image::{ImageFailure, ImageSource, retry_button};
use crate::testing::{TestApp, Variants};
use crate::widget::Edge;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, SetsValue, Text,
    button, col, command_bar, image, menu, meter, popover_button, row, text,
};

thread_local! {
    /// The commands that ran, in order.
    static RAN: RefCell<Vec<Act>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Save,
    Export,
    Write,
    Open(bool),
    Menu(bool),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Save => "tip.save",
            Act::Export => "tip.export",
            Act::Write => "tip.write",
            Act::Open(_) => "tip.open",
            Act::Menu(_) => "tip.menu",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Act::Save => Attributes::new().shortcuts(&["Ctrl+S"]),
            Act::Open(_) | Act::Menu(_) => Attributes::new().view(),
            Act::Export | Act::Write => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Act::Save => Text::message_in("tip-save", "tip-save = Save\n"),
            Act::Export => Text::message_in(
                "tip-export",
                "tip-export = Export\n    .tooltip = Export the notes as a file\n",
            ),
            Act::Write => Text::message_in("tip-write", "tip-write = Write\n"),
            Act::Open(_) => Text::message_in("tip-open", "tip-open = Open\n"),
            Act::Menu(_) => Text::message_in("tip-menu", "tip-menu = Share\n"),
        })
    }
}

impl SetsValue<bool> for Act {
    fn with_value(self, value: bool) -> Act {
        match self {
            Act::Open(_) => Act::Open(value),
            Act::Menu(_) => Act::Menu(value),
            other => panic!("{other:?} has no value field"),
        }
    }
}

/// What the window shows, which the tests switch.
struct Window {
    open: bool,
    menu: bool,
    placement: Edge,
    arrow: bool,
}

impl Window {
    fn new() -> Window {
        Window { open: false, menu: false, placement: Edge::Bottom, arrow: true }
    }

    fn panel() -> Element<Act> {
        col![text(Text::verbatim("Share with the team")), button(Act::Write)].into_element()
    }

    fn card() -> Element<Act> {
        col![
            text(Text::verbatim("Ana Silva")),
            text(Text::verbatim("Last message two hours ago")),
            button(Act::Write)
        ]
        .into_element()
    }
}

impl Component for Window {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        col![
            button(Act::Save),
            button(Act::Export),
            text(Text::verbatim("Plain")).tooltip(Text::verbatim("A note about it")),
            text(Text::verbatim("Anchor"))
                .popover(self.open, Act::Open, Window::panel)
                .placement(self.placement)
                .arrow(self.arrow),
            popover_button(self.menu, Act::Menu, Window::panel),
            text(Text::verbatim("Ana")).hover_card(Window::card),
        ]
        .into_element()
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<Window>) {
        match &command {
            Act::Open(open) => self.open = *open,
            Act::Menu(open) => self.menu = *open,
            Act::Save | Act::Export | Act::Write => {}
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

fn app_of(window: Window) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(window);
    app.resize(260, 200);
    app
}

fn app() -> TestApp {
    app_of(Window::new())
}

/// The path in the window's tree of the element of `role` named `name`.
fn path_of(app: &mut TestApp, role: Role, name: &str) -> Vec<usize> {
    let id = app.find(role, name).id();
    let node = accesskit::NodeId(u64::from(id));
    app.engine().host.shown().tree().path_of(node).expect("the element is in the tree")
}

fn ran() -> Vec<Act> {
    RAN.with_borrow(Clone::clone)
}

const MS: fn(u64) -> Duration = Duration::from_millis;

#[test]
fn a_tooltip_shows_after_the_rest_as_a_popup_that_takes_no_input() {
    let mut app = app();
    app.hover(Role::Button, "Save");
    app.advance(MS(400));
    assert!(app.surfaces().is_empty(), "the rest is 500 ms");
    app.advance(MS(150));
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    assert!(matches!(shell, Some(Shell::Popup { grab: false, .. })), "{shell:?}");
    app.expect(Role::Label, "Save (Ctrl+S)");
}

#[test]
fn a_command_with_a_tooltip_shows_it() {
    let mut app = app();
    app.hover(Role::Button, "Export");
    app.advance(MS(600));
    app.expect(Role::Label, "Export the notes as a file");
}

/// A button of a command that has a label and no more to say.
struct Plain {
    icon_only: bool,
}

impl Component for Plain {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let button = button(Act::Write);
        if self.icon_only { button.icon_only().into_element() } else { button.into_element() }
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Plain>) {}
}

#[test]
fn a_label_shows_as_a_tooltip_only_where_the_button_does_not_show_it() {
    for icon_only in [true, false] {
        let mut app = TestApp::showing(Plain { icon_only });
        app.hover(Role::Button, "Write");
        app.advance(MS(600));
        assert_eq!(app.surfaces().len(), usize::from(icon_only));
    }
}

/// A button of a command, with these words as content of its own.
struct Filled {
    command: Act,
    words: &'static [&'static str],
}

impl Component for Filled {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let words = self.words.iter().map(|words| text(Text::verbatim(words)));
        button(self.command.clone()).content(row(words)).into_element()
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Filled>) {}
}

#[test]
fn a_tooltip_says_only_what_the_content_of_its_button_does_not() {
    let tips: [(Act, &str, &[&str], Option<&str>); 5] = [
        (Act::Save, "Save", &["Save", "Ctrl+S"], None),
        (Act::Save, "Save", &["Save as well"], Some("Save (Ctrl+S)")),
        (Act::Write, "Write", &["Write to Ana"], None),
        (Act::Write, "Write", &["To Ana"], Some("Write")),
        (Act::Export, "Export", &["Export"], Some("Export the notes as a file")),
    ];
    for (command, name, words, tip) in tips {
        let mut app = TestApp::showing(Filled { command, words });
        app.hover(Role::Button, name);
        app.advance(MS(600));
        assert_eq!(app.surfaces().len(), usize::from(tip.is_some()), "{words:?}");
        if let Some(tip) = tip {
            app.expect(Role::Label, tip);
        }
    }
}

/// A bar of commands and a button, of which Save and Export can't run.
struct Bar;

impl Component for Bar {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        col![
            command_bar![
                menu::item(Act::Save),
                menu::radio_items_of(1, [(1, Text::verbatim("Write it down"))], |_| Act::Write)
                    .keys("F2"),
                menu::item(Act::Menu(true)),
            ],
            button(Act::Export),
        ]
        .into_element()
    }

    fn command_state(&self, command: &Act) -> CommandState {
        match command {
            Act::Save | Act::Export => {
                CommandState::unavailable(Text::verbatim("Nothing has changed"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Bar>) {}
}

/// The keys the reader says of the element of `role` called `name`.
fn keys_read(app: &mut TestApp, role: Role, name: &str) -> String {
    let id = app.find(role, name).id();
    app.tree().node(id).expect("the element is read").hint.clone()
}

/// The bar's window, with the pointer resting on the element of `role`
/// called `name`.
fn resting_on(role: Role, name: &str) -> TestApp {
    let mut app = TestApp::showing(Bar);
    app.resize(520, 200);
    app.hover(role, name);
    app.advance(MS(800));
    app
}

#[test]
fn an_entry_of_a_bar_says_its_key_and_why_it_can_not_run() {
    let mut app = resting_on(Role::Button, "Save");
    app.expect(Role::Label, "Save (Ctrl+S)");
    app.expect(Role::Label, "Nothing has changed");
    assert_eq!(app.find(Role::Button, "Save").reason(), "Nothing has changed");
    assert_eq!(keys_read(&mut app, Role::Button, "Save"), "Control+S");
}

#[test]
fn an_entry_says_the_keys_and_the_label_that_the_view_gave_it() {
    let mut app = resting_on(Role::ToggleButton, "Write it down");
    app.expect(Role::Label, "Write it down (F2)");
    assert_eq!(keys_read(&mut app, Role::ToggleButton, "Write it down"), "F2");
}

#[test]
fn an_entry_with_no_more_to_say_than_its_label_has_no_tooltip() {
    assert!(resting_on(Role::Button, "Share").surfaces().is_empty());
}

#[test]
fn a_button_that_can_not_run_says_why_under_the_pointer() {
    let mut app = resting_on(Role::Button, "Export");
    app.expect(Role::Label, "Export the notes as a file");
    app.expect(Role::Label, "Nothing has changed");
}

/// A button that can't run, with `says` above the row it is in.
struct Said {
    says: &'static str,
}

impl Component for Said {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let buttons = row![button(Act::Menu(true)), button(Act::Export)];
        col![text(Text::verbatim(self.says)), buttons].into_element()
    }

    fn command_state(&self, _command: &Act) -> CommandState {
        Bar.command_state(&Act::Export)
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Said>) {}
}

/// Else the tip would lie over the line that says the same.
#[test]
fn a_tip_leaves_out_the_reason_that_stands_beside_its_button() {
    for (says, tips) in [("Nothing has changed", false), ("All is well", true)] {
        let mut app = TestApp::showing(Said { says });
        app.hover(Role::Button, "Share");
        app.advance(MS(800));
        assert_eq!(app.surfaces().len(), usize::from(tips), "{says}");
        assert_eq!(app.find(Role::Button, "Share").reason(), "Nothing has changed");
    }
    let mut app = TestApp::showing(Said { says: "Nothing has changed" });
    app.hover(Role::Button, "Export");
    app.advance(MS(800));
    assert_eq!(app.surfaces().len(), 1, "the tip still says what the button does");
    app.expect(Role::Label, "Export the notes as a file");
}

#[test]
fn an_element_is_described_by_the_tooltip_that_shows_for_it() {
    let mut app = app();
    app.hover(Role::Button, "Save");
    app.advance(MS(800));
    assert_eq!(app.surfaces().len(), 1);
    let tree = app.tree();
    let tip = tree.order().into_iter().filter_map(|id| tree.node(id));
    let tip = tip.into_iter().find(|node| node.role == reading::tree::Role::Tooltip);
    let tip = tip.expect("the tooltip is read in the window's tree").id;
    let save = app.find(Role::Button, "Save").id();
    let node = app.tree().node(save).expect("the button is read");
    assert_eq!(node.relations.described_by, [tip]);
}

#[test]
fn the_tooltip_of_an_element_shows_on_its_rest() {
    let mut app = app();
    app.hover(Role::Label, "Plain");
    app.advance(MS(600));
    app.expect(Role::Label, "A note about it");
}

#[test]
fn the_keyboards_focus_shows_the_tooltip_after_the_same_rest() {
    let mut app = app();
    // The first control has the focus when the window opens, without its
    // ring; Tab moves the focus on to the second and shows the ring.
    app.press("Tab");
    app.advance(MS(400));
    assert!(app.surfaces().is_empty());
    app.advance(MS(150));
    app.expect(Role::Label, "Export the notes as a file");
}

/// Saving asks what to do next, on a button that has the focus from then on.
struct Asks {
    asks: bool,
    icon_only: bool,
}

impl Component for Asks {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let next = button(Act::Export);
        let next = if self.icon_only { next.icon_only() } else { next };
        let next = self.asks.then(|| next.id("next"));
        col![button(Act::Save), next].into_element()
    }

    fn run(&mut self, command: Act, cx: &mut Cx<Asks>) {
        if command == Act::Save {
            self.asks = true;
            cx.focus("next");
        }
    }
}

#[test]
fn the_focus_that_the_app_put_on_a_button_with_its_label_brings_no_tooltip() {
    let mut app = TestApp::showing(Asks { asks: false, icon_only: false });
    app.press("Ctrl+S");
    app.advance(MS(2000));
    assert!(app.find(Role::Button, "Export").has_focus());
    assert!(app.engine().host.shown().tree().ring_shown());
    assert!(app.surfaces().is_empty(), "the person did not go there");
    app.press("Shift+Tab");
    app.press("Tab");
    app.advance(MS(600));
    app.expect(Role::Label, "Export the notes as a file");
}

#[test]
fn the_focus_that_the_app_put_on_an_icon_brings_the_tooltip_that_names_it() {
    let mut app = TestApp::showing(Asks { asks: false, icon_only: true });
    app.press("Ctrl+S");
    app.advance(MS(600));
    app.expect(Role::Label, "Export the notes as a file");
}

#[test]
fn the_next_tooltip_shows_at_once_while_one_shows() {
    let mut app = app();
    app.hover(Role::Button, "Save");
    app.advance(MS(600));
    app.hover(Role::Button, "Export");
    app.advance(MS(1));
    app.expect(Role::Label, "Export the notes as a file");
    app.expect_none(Role::Label, "Save (Ctrl+S)");
}

#[test]
fn a_tooltip_leaves_a_tenth_of_a_second_after_the_pointer_does() {
    let mut app = app();
    app.hover(Role::Button, "Save");
    app.advance(MS(600));
    app.hover(Role::Label, "Anchor");
    app.advance(MS(50));
    assert_eq!(app.surfaces().len(), 1, "it stays a moment");
    app.advance(MS(100));
    assert!(app.surfaces().is_empty());
}

#[test]
fn more_time_keeps_a_tooltip_longer() {
    let mut app = app();
    app.set_more_time(3.0);
    app.hover(Role::Button, "Save");
    app.advance(MS(600));
    app.hover(Role::Label, "Anchor");
    app.advance(MS(250));
    assert_eq!(app.surfaces().len(), 1, "300 ms, not 100");
    app.advance(MS(100));
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_press_hides_the_tooltip_and_it_stays_away_until_the_pointer_moves_on() {
    let mut app = app();
    app.hover(Role::Button, "Save");
    app.advance(MS(600));
    app.click(Role::Button, "Save");
    assert!(app.surfaces().is_empty());
    app.advance(MS(1000));
    assert!(app.surfaces().is_empty(), "never after a click");
    app.hover(Role::Button, "Export");
    app.advance(MS(600));
    assert_eq!(app.surfaces().len(), 1);
}

#[test]
fn a_key_hides_the_tooltip_a_resting_pointer_brought() {
    let mut app = app();
    app.hover(Role::Button, "Export");
    app.advance(MS(600));
    assert_eq!(app.surfaces().len(), 1);
    app.press("X");
    assert!(app.surfaces().is_empty(), "it would lie over what the person types");
    app.advance(MS(1000));
    assert!(app.surfaces().is_empty(), "the pointer still rests");
    app.hover(Role::Label, "Anchor");
    app.hover(Role::Button, "Export");
    app.advance(MS(400));
    app.press("X");
    app.advance(MS(600));
    assert!(app.surfaces().is_empty(), "nor does one come while the person types");
}

#[test]
fn a_key_leaves_the_tooltip_of_the_focus_and_a_hover_card() {
    let mut app = app();
    app.press("Tab");
    app.advance(MS(600));
    app.press("X");
    app.expect(Role::Label, "Export the notes as a file");
    app.hover(Role::Label, "Ana");
    app.advance(MS(800));
    app.press("X");
    app.expect(Role::Label, "Last message two hours ago");
}

#[test]
fn escape_closes_a_tooltip() {
    let mut app = app();
    app.hover(Role::Button, "Save");
    app.advance(MS(600));
    app.press("Escape");
    assert!(app.surfaces().is_empty());
}

#[test]
fn an_open_popover_is_a_popup_that_grabs_and_escape_sends_its_dismissal() {
    let mut app = app_of(Window { open: true, ..Window::new() });
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    assert!(matches!(shell, Some(Shell::Popup { grab: true, .. })), "{shell:?}");
    app.expect(Role::Label, "Share with the team");
    app.press("Escape");
    assert_eq!(ran(), [Act::Open(false)]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_key_let_go_after_its_popover_closed_closes_the_next_one_too() {
    let mut app = app();
    for _ in 0..2 {
        app.click(Role::PopupButton, "Share");
        // The window server hears that the popover is gone only after it
        // sent it the release.
        let popover = app.surfaces()[0].0;
        app.press_key_in(popover, &Key::Named(Named::Escape), 1);
        assert_eq!(ran().last(), Some(&Act::Menu(false)));
        assert!(app.surfaces().is_empty());
    }
}

#[test]
fn a_press_outside_a_popover_dismisses_it_and_the_press_goes_no_further() {
    let mut app = app_of(Window { open: true, ..Window::new() });
    app.click(Role::Button, "Save");
    assert_eq!(ran(), [Act::Open(false)], "Save did not run");
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_button_in_a_popover_sends_its_command_and_keeps_it_open() {
    let mut app = app_of(Window { open: true, ..Window::new() });
    app.click(Role::Button, "Write");
    assert_eq!(ran(), [Act::Write]);
    assert_eq!(app.surfaces().len(), 1);
}

#[test]
fn a_popover_is_below_its_element_and_above_it_when_asked_to() {
    let anchor = |app: &mut TestApp| {
        let id = app.find(Role::Label, "Anchor").id();
        app.tree().node(id).and_then(|node| node.at).expect("a place")
    };
    {
        let mut below = app_of(Window { open: true, ..Window::new() });
        let [_, y, _, height] = anchor(&mut below);
        let (_, place) = below.surfaces()[0];
        assert!(place.expect("placed").y >= y + height, "under the element");
    }
    let mut above = app_of(Window { open: true, placement: Edge::Top, ..Window::new() });
    let [_, y, _, _] = anchor(&mut above);
    let (_, place) = above.surfaces()[0];
    let place = place.expect("placed");
    assert!(i32::try_from(place.height).unwrap() + place.y <= y, "over the element");
}

#[test]
fn the_arrow_takes_room_that_arrow_false_gives_back() {
    let high = |window: Window| app_of(window).surfaces()[0].1.expect("placed").height;
    let with = high(Window { open: true, ..Window::new() });
    let without = high(Window { open: true, arrow: false, ..Window::new() });
    assert!(with > without, "{with} against {without}");
}

#[test]
fn a_popover_button_opens_and_closes_its_popover() {
    let mut app = app();
    app.click(Role::PopupButton, "Share");
    assert_eq!(ran(), [Act::Menu(true)]);
    assert_eq!(app.surfaces().len(), 1);
    app.press("Escape");
    assert_eq!(ran(), [Act::Menu(true), Act::Menu(false)]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_screen_reader_opens_and_closes_a_popover_as_a_menu() {
    let mut app = app();
    assert!(!app.find(Role::PopupButton, "Share").is_expanded());
    app.find(Role::PopupButton, "Share").perform(Action::Expand);
    assert!(app.find(Role::PopupButton, "Share").is_expanded());
    app.find(Role::PopupButton, "Share").perform(Action::Collapse);
    assert_eq!(ran(), [Act::Menu(true), Act::Menu(false)]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_hover_card_shows_after_a_longer_rest_and_grabs_nothing() {
    let mut app = app();
    app.hover(Role::Label, "Ana");
    app.advance(MS(600));
    assert!(app.surfaces().is_empty(), "the card's rest is 700 ms");
    app.advance(MS(150));
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    assert!(matches!(shell, Some(Shell::Popup { grab: false, .. })), "{shell:?}");
    app.expect(Role::Label, "Ana Silva");
    app.hover(Role::Label, "Anchor");
    app.advance(MS(200));
    assert_eq!(app.surfaces().len(), 1, "it stays 300 ms");
    app.advance(MS(150));
    assert!(app.surfaces().is_empty());
}

#[test]
fn show_details_opens_the_card_as_a_popup_that_grabs_and_has_the_focus() {
    let mut app = app();
    let path = path_of(&mut app, Role::Label, "Ana");
    assert!(app.engine_mut().host.shown().has_details(&path));
    assert!(app.engine_mut().host.show_details(&path));
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    assert!(matches!(shell, Some(Shell::Popup { grab: true, .. })), "{shell:?}");
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Write"));
    app.press("Escape");
    assert!(app.surfaces().is_empty());
    let save = path_of(&mut app, Role::Button, "Save");
    assert!(!app.engine_mut().host.show_details(&save));
}

#[test]
fn the_palette_is_a_popup_of_the_window_that_a_press_outside_closes() {
    let mut app = app();
    app.press("Ctrl+Shift+P");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    assert!(matches!(shell, Some(Shell::Popup { grab: true, .. })), "{shell:?}");
    app.press_elsewhere();
    assert!(app.surfaces().is_empty());
    app.press("Ctrl+Shift+P");
    app.press("Escape");
    assert!(app.surfaces().is_empty());
}

/// Two meters of a disk, whose best is to be nearly empty: one past its
/// high threshold, and one with no threshold, which the accent colors.
struct Disks;

impl Component for Disks {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        col![
            meter(91.0, 0.0..=100.0)
                .low(20.0)
                .high(80.0)
                .optimum(0.0)
                .accessible_name(Text::verbatim("System disk")),
            meter(40.0, 0.0..=100.0).accessible_name(Text::verbatim("Backup disk")),
        ]
        .into_element()
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Disks>) {}
}

#[test]
fn a_meter_s_tooltip_says_what_its_color_means() {
    let mut app = TestApp::showing(Disks);
    app.resize(260, 200);
    app.hover(Role::Meter, "System disk");
    app.advance(MS(400));
    assert!(app.surfaces().is_empty(), "the rest is a tooltip's");
    app.advance(MS(150));
    app.expect(Role::Label, "Needs attention");
    let described = app.find(Role::Meter, "System disk").description();
    assert_eq!(described, "Needs attention", "the reader hears it once");
    app.hover(Role::Meter, "Backup disk");
    app.advance(MS(800));
    assert!(app.surfaces().is_empty(), "the accent means nothing to say");
}

/// Two things with a tooltip, which for the first repeats its name.
struct Tipped;

impl Component for Tipped {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let words = Text::verbatim;
        col![
            text(words("Eject")).tooltip(words("Eject")),
            text(words("Drive")).tooltip(words("SD"))
        ]
        .into_element()
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Tipped>) {}
}

#[test]
fn a_tooltip_that_repeats_the_name_is_not_read_after_it() {
    let mut app = TestApp::showing(Tipped);
    assert_eq!(app.find(Role::Label, "Eject").description(), "");
    assert_eq!(app.find(Role::Label, "Drive").description(), "SD");
}

/// A picture whose file is not there, with a button to load it again.
struct Gone;

impl Component for Gone {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        col![
            image(ImageSource::asset("gone"), Text::verbatim("Gone"))
                .size_hint(40.0, 20.0)
                .failed(|failure: &ImageFailure| retry_button(failure)),
        ]
        .into_element()
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Gone>) {}
}

#[test]
fn a_failed_picture_s_retry_button_says_why_in_its_tooltip() {
    let mut app = TestApp::showing(Gone);
    app.resize(260, 200);
    app.settle();
    app.hover(Role::Button, "Try Again");
    app.advance(MS(600));
    app.expect(Role::Label, "The picture was not found.");
    let described = app.find(Role::Button, "Try Again").description();
    assert_eq!(described, "The picture was not found.");
}

#[test]
fn more_time_and_the_cursors_way_are_the_persons_and_outlast_another_setting() {
    use dukui_text::edit::Movement;

    let mut app = app();
    app.settle();
    let base = MS(1000);
    app.set_more_time(3.0);
    app.set_logical_cursor(true);
    app.set_reduce_motion(true);
    assert_eq!(crate::system::accessibility().timeout(base), MS(3000));
    assert_eq!(crate::system::cursor_movement(), Movement::Logical);
    // A factor that would hold a message up for good is held to ten.
    app.set_more_time(1000.0);
    assert_eq!(crate::system::accessibility().timeout(base), MS(10_000));
    app.set_more_time(1.0);
    app.set_logical_cursor(false);
    assert_eq!(crate::system::accessibility().timeout(base), base);
    assert_eq!(crate::system::cursor_movement(), Movement::Visual);
}

#[test]
fn the_view_reads_the_settings_the_person_made() {
    let mut app = app();
    app.settle();
    app.set_reduce_motion(true);
    app.set_reduce_transparency(true);
    let settings = crate::system::accessibility();
    assert!(settings.reduce_motion() && settings.reduce_transparency());
    app.set_reduce_transparency(false);
    assert!(!crate::system::accessibility().reduce_transparency());
}

fn golden(name: &str, window: Window, hover: Option<(Role, &str)>) {
    let mut app = app_of(window);
    if let Some((role, label)) = hover {
        app.hover(role, label);
        app.advance(MS(800));
    }
    // A popover fades in as it opens: the images are of where it ends.
    app.settle();
    app.snapshot_in(name, Variants::ALL);
}

#[test]
fn golden_images_of_a_tooltip() {
    golden("tooltip", Window::new(), Some((Role::Button, "Save")));
}

#[test]
fn golden_images_of_the_tooltip_of_an_entry_that_can_not_run() {
    resting_on(Role::Button, "Save").snapshot_in("tooltip-reason", Variants::ALL);
}

#[test]
fn golden_images_of_a_hover_card() {
    golden("hover-card", Window::new(), Some((Role::Label, "Ana")));
}

#[test]
fn golden_images_of_a_popover() {
    golden("popover", Window { open: true, ..Window::new() }, None);
}

#[test]
fn a_golden_image_of_a_popover_part_way_through_its_fade() {
    let mut app = app();
    app.run(Act::Open(true));
    app.advance(MS(80));
    app.snapshot_in("popover-fading", Variants::DEFAULT);
}

/// The opacity the newest surface's layer is drawn at now, at the
/// animation clock: none at rest.
fn surface_opacity(app: &mut TestApp) -> Option<f64> {
    app.show();
    let tree = app.engine().host.shown().tree();
    let layer = tree.node(&[])?.children.last()?;
    crate::window_tree::motion::opacity(layer, tree.motion().now)
}

#[test]
fn a_popover_fades_in_over_motion_medium_and_closes_at_once() {
    let mut app = app();
    app.run(Act::Open(true));
    assert_eq!(surface_opacity(&mut app), Some(0.0), "it opens unseen");
    app.advance(MS(80));
    let half = surface_opacity(&mut app).expect("still fading in");
    assert!(half > 0.0 && half < 1.0, "{half}");
    // The animation clock is sampled at whole refreshes: the tenth is the
    // first past 160 ms.
    app.advance(MS(90));
    assert_eq!(surface_opacity(&mut app), None, "160 ms on it shows whole");
    app.run(Act::Open(false));
    assert!(app.surfaces().is_empty(), "it closes at once");
    assert!(app.engine().host.shown().tree().motion().idle(), "with nothing left to draw");
}

#[test]
fn with_reduce_motion_a_popover_fades_in_over_motion_short() {
    let mut app = app();
    app.set_reduce_motion(true);
    app.run(Act::Open(true));
    assert_eq!(surface_opacity(&mut app), Some(0.0));
    app.advance(MS(84));
    assert!(surface_opacity(&mut app).is_some_and(|opacity| opacity > 0.5), "most of the way");
    app.advance(MS(17));
    assert_eq!(surface_opacity(&mut app), None, "100 ms on it shows whole");
}

#[test]
fn a_tooltip_shows_at_once_with_no_fade() {
    let mut app = app();
    app.hover(Role::Label, "Plain");
    app.advance(MS(800));
    assert_eq!(app.surfaces().len(), 1, "the tooltip shows");
    assert_eq!(surface_opacity(&mut app), None);
}

#[test]
fn golden_images_of_a_popover_with_no_arrow_above_its_element() {
    let window = Window { open: true, placement: Edge::Top, arrow: false, ..Window::new() };
    golden("popover-above", window, None);
}

#[test]
fn golden_images_of_a_popover_flipped_above_its_element_with_its_arrow_turned() {
    let mut app = app();
    // The screen ends under the window's last row, so a popover below
    // the anchor would cross it, and the window server flips it above.
    app.set_screen(0, 0, 260, 120);
    app.run(Act::Open(true));
    let id = app.find(Role::Label, "Anchor").id();
    let [_, y, _, _] = app.tree().node(id).and_then(|node| node.at).expect("a place");
    let (_, place) = app.surfaces()[0];
    let place = place.expect("placed");
    assert!(i32::try_from(place.height).unwrap() + place.y <= y, "flipped over the element");
    app.settle();
    app.snapshot_in("popover-flipped", Variants::ALL);
}

#[test]
fn golden_images_of_a_popover_button_with_its_popover_open() {
    golden("popover-button", Window { menu: true, ..Window::new() }, None);
}

#[test]
fn golden_images_of_glass_with_transparency_reduced_and_not() {
    for (name, reduced) in [("glass", false), ("glass-solid", true)] {
        let mut app = TestApp::showing(Glass);
        app.resize(160, 80);
        app.set_reduce_transparency(reduced);
        app.snapshot_in(name, Variants::ALL);
    }
}

/// A window with a ground that extends the glass.
struct Glass;

impl Component for Glass {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        col![text(Text::verbatim("Glass")).padding(16.0)].extend_glass().into_element()
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Glass>) {}
}
