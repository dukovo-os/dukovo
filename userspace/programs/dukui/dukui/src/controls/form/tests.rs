// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Forms in a window: where the labels, the controls and the sections sit,
//! how the spacing grid shows between them, what the narrow window does,
//! and what the screen reader is told. The choices are stubs of a control
//! of another module, which a form treats as it treats every value
//! control: by its `form_label`.

use std::rc::Rc;

use dukui_render::geometry::{Rect, Size};

use crate::access::{self, Role};
use crate::controls::golden::sheets;
use crate::controls::{form_row, labeled, password_field, slider, text, toggle};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::render::Painter;
use crate::testing::TestApp;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, Length,
    PaintCx, UpdateCx,
};
use crate::{Attributes, Commands, Component, Cx, Secret, Text, col};

/// The size of a stub choice.
const CHOICE: Size = Size::new(120.0, 30.0);

/// A value control of another module: it gives its label to the form and
/// is `CHOICE` big.
struct StubKind {
    label: &'static str,
}

impl ElementKind for StubKind {
    fn name(&self) -> &'static str {
        "stub"
    }

    fn form_label(&self) -> Option<Text> {
        Some(Text::verbatim(self.label))
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Stub { label: self.label })
    }
}

struct Stub {
    label: &'static str,
}

impl AnyWidget for Stub {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(CHOICE)
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::ComboBox);
        node.set_name(Text::verbatim(self.label));
    }
}

/// A stub choice whose label is `label`.
fn choice(label: &'static str) -> Element<Prefs> {
    Element::new(Kind::Widget(Rc::new(StubKind { label })), Vec::new(), false)
}

#[derive(Clone, Debug, PartialEq)]
enum Prefs {
    Volume(f64),
    Wrap(bool),
    Admin(bool),
    /// Internal, as every command that carries a password is.
    Code(Secret),
}

impl Commands for Prefs {
    fn id(&self) -> &'static str {
        match self {
            Prefs::Volume(_) => "prefs.volume",
            Prefs::Wrap(_) => "prefs.wrap",
            Prefs::Admin(_) => "prefs.admin",
            Prefs::Code(_) => "prefs.code",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Prefs::Code(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Prefs::Volume(_) => "Volume",
            Prefs::Wrap(_) => "Wrap lines",
            Prefs::Admin(_) => "Administrator",
            Prefs::Code(_) => return None,
        }))
    }
}

impl crate::SetsValue<f64> for Prefs {
    fn with_value(self, value: f64) -> Prefs {
        match self {
            Prefs::Volume(_) => Prefs::Volume(value),
            other => panic!("{other:?} has no float value"),
        }
    }
}

impl crate::SetsValue<bool> for Prefs {
    fn with_value(self, value: bool) -> Prefs {
        match self {
            Prefs::Wrap(_) => Prefs::Wrap(value),
            Prefs::Admin(_) => Prefs::Admin(value),
            other => panic!("{other:?} has no bool value"),
        }
    }
}

impl crate::SetsValue<Secret> for Prefs {
    fn with_value(self, value: Secret) -> Prefs {
        match self {
            Prefs::Code(_) => Prefs::Code(value),
            other => panic!("{other:?} has no secret value"),
        }
    }
}

/// A window of the form `view` makes, which a press of the toggle
/// `Prefs::Wrap` makes `grown`.
struct Window {
    view: Box<dyn Fn(bool) -> Element<Prefs>>,
    grown: bool,
}

impl Component for Window {
    type Command = Prefs;

    fn view(&self) -> Element<Prefs> {
        (self.view)(self.grown)
    }

    fn run(&mut self, command: Prefs, _cx: &mut Cx<Window>) {
        self.grown = matches!(command, Prefs::Wrap(true));
    }
}

fn showing(view: impl Fn() -> Element<Prefs> + 'static) -> TestApp {
    TestApp::showing(Window { view: Box::new(move |_| view()), grown: false })
}

/// Where the element of `role` named `name` is: its left, top, right and
/// bottom in points.
fn edges(app: &mut TestApp, role: Role, name: &str) -> [i32; 4] {
    let id = app.find(role, name).id();
    let [x, y, width, height] =
        app.tree().node(id).and_then(|node| node.at).expect("it has a place");
    [x, y, x + width, y + height]
}

fn account() -> Element<Prefs> {
    form![
        choice("Name"),
        choice("Time zone"),
        slider(5.0, Prefs::Volume).range(0.0..=10.0),
        section![
            Text::verbatim("Advanced"),
            choice("Quota"),
            toggle(false, Prefs::Admin),
            toggle(true, Prefs::Wrap).indent(),
        ],
    ]
}

#[test]
fn a_row_left_out_takes_no_gap() {
    let zone =
        |view: fn() -> Element<Prefs>| edges(&mut showing(view), Role::ComboBox, "Time zone");
    let with = || {
        form![None::<Element<Prefs>>, choice("Name"), None::<Element<Prefs>>, choice("Time zone")]
    };
    assert_eq!(zone(with), zone(|| form![choice("Name"), choice("Time zone")]));
}

#[test]
fn labels_stand_in_one_column_and_each_control_begins_after_the_widest_label() {
    let mut app = showing(account);
    let widest = edges(&mut app, Role::Label, "Time zone");
    for (label, control, role) in [
        ("Name", "Name", Role::ComboBox),
        ("Time zone", "Time zone", Role::ComboBox),
        ("Volume", "Volume", Role::Slider),
    ] {
        assert_eq!(edges(&mut app, Role::Label, label)[0], 0, "{label} starts the row");
        assert_eq!(
            edges(&mut app, role, control)[0],
            widest[2] + 5,
            "{control} begins Space::Label after the widest label"
        );
    }
}

#[test]
fn a_field_whose_command_has_no_label_stands_after_the_name_the_view_gave_it() {
    let code = || password_field(&Secret::default(), Prefs::Code);
    let mut app = showing(move || form![code().accessible_name(Text::verbatim("Code"))]);
    let label = edges(&mut app, Role::Label, "Code");
    let field = edges(&mut app, Role::PasswordField, "Code");
    assert_eq!(field[0], label[2] + 5, "Space::Label after the label");
    app.check_accessibility();
}

#[test]
fn a_control_with_no_label_that_shows_has_any_name_the_view_gives_it() {
    let kind = || choice("Name").accessible_name(Text::verbatim("Kind of account"));
    showing(move || col![kind()]).check_accessibility();
}

#[test]
#[should_panic(expected = "shows \"Name\" but is named \"Kind of account\"")]
fn a_name_leaves_out_no_label_that_a_form_puts_before_its_control() {
    let kind = || choice("Name").accessible_name(Text::verbatim("Kind of account"));
    showing(move || form![kind()]).check_accessibility();
}

#[test]
#[should_panic(expected = "at 0,0 has no name")]
fn a_field_nobody_names_fails_the_accessibility_check() {
    let mut app = showing(|| col![password_field(&Secret::default(), Prefs::Code)]);
    app.check_accessibility();
}

#[test]
fn words_that_are_no_control_stand_in_the_forms_columns() {
    let mut app = showing(|| {
        let first = labeled(Text::verbatim("First press"), text(Text::verbatim("Opens")));
        form![choice("Name"), first]
    });
    let column = edges(&mut app, Role::ComboBox, "Name")[0];
    assert_eq!(edges(&mut app, Role::Label, "First press")[0], 0);
    assert_eq!(edges(&mut app, Role::Label, "Opens")[0], column);
    app.check_accessibility();
}

#[test]
fn a_section_shares_the_forms_column_of_labels() {
    let mut app = showing(account);
    let above = edges(&mut app, Role::ComboBox, "Time zone")[0];
    assert_eq!(edges(&mut app, Role::ComboBox, "Quota")[0], above);
}

#[test]
fn rows_are_a_related_space_apart_and_a_section_an_unrelated_space_after_them() {
    let mut app = showing(account);
    let name = edges(&mut app, Role::ComboBox, "Name");
    let zone = edges(&mut app, Role::ComboBox, "Time zone");
    assert_eq!(zone[1] - name[3], 7, "Space::Related");
    let volume = edges(&mut app, Role::Slider, "Volume");
    let heading = edges(&mut app, Role::Heading, "Advanced");
    assert_eq!(heading[1] - volume[3].max(zone[3]), 11, "Space::Unrelated");
    let quota = edges(&mut app, Role::ComboBox, "Quota");
    assert_eq!(quota[1] - heading[3], 7, "the first row of a section is a related space from it");
}

#[test]
fn a_form_has_no_space_before_its_first_row() {
    let mut app = showing(|| form![choice("Name")]);
    assert_eq!(edges(&mut app, Role::ComboBox, "Name")[1], 0);
}

#[test]
fn a_section_has_no_space_before_its_heading_when_it_is_the_first_row() {
    let mut app = showing(|| form![section![Text::verbatim("Advanced"), choice("Name")]]);
    assert_eq!(edges(&mut app, Role::Heading, "Advanced")[1], 0);
}

#[test]
fn a_toggle_takes_its_row_alone_with_its_label_after_its_box() {
    let mut app = showing(account);
    let check = edges(&mut app, Role::CheckBox, "Administrator");
    assert_eq!(check[0], 0);
    app.expect_none(Role::Label, "Administrator");
}

#[test]
fn an_indented_toggle_is_set_in_by_the_indent() {
    let mut app = showing(account);
    assert_eq!(edges(&mut app, Role::CheckBox, "Wrap lines")[0], 18);
}

#[test]
fn an_indented_labeled_row_moves_its_label_and_keeps_its_control_in_the_column() {
    let mut app = showing(|| form![choice("Name"), choice("Kind").indent()]);
    assert_eq!(edges(&mut app, Role::Label, "Name")[0], 0);
    let kind = edges(&mut app, Role::Label, "Kind");
    assert_eq!(kind[0], 18);
    let column = edges(&mut app, Role::ComboBox, "Name")[0];
    assert_eq!(edges(&mut app, Role::ComboBox, "Kind")[0], column, "both controls start together");
    assert_eq!(column, kind[2] + 5, "after the indented label, the longer of the two");
}

#[test]
fn a_label_and_its_control_are_centered_on_each_other() {
    let mut app = showing(|| form![choice("Name")]);
    let label = edges(&mut app, Role::Label, "Name");
    let control = edges(&mut app, Role::ComboBox, "Name");
    let (above, below) = (label[1] - control[1], control[3] - label[3]);
    assert!((above - below).abs() <= 1, "{above} above, {below} below");
}

#[test]
fn any_element_takes_a_row_of_its_own() {
    let mut app = showing(|| {
        form![choice("Name"), text(Text::verbatim("Only letters are allowed.")).caption()]
    });
    let note = edges(&mut app, Role::Label, "Only letters are allowed.");
    let name = edges(&mut app, Role::ComboBox, "Name");
    assert_eq!(note[0], 0);
    assert_eq!(note[1] - name[3], 7);
}

#[test]
fn in_a_narrow_window_the_labels_move_above_their_controls() {
    let mut app = showing(account);
    app.resize(160, 400);
    let label = edges(&mut app, Role::Label, "Time zone");
    let control = edges(&mut app, Role::ComboBox, "Time zone");
    assert_eq!(control[0], label[0], "both start at the edge");
    assert_eq!(control[1] - label[3], 5, "Space::Label between them");
    let toggle = edges(&mut app, Role::CheckBox, "Administrator");
    assert!(toggle[1] > control[3], "the rows still follow each other");
}

#[test]
fn a_control_that_fills_its_row_needs_its_least_width_beside_its_label() {
    let mut app = showing(|| {
        form![choice("Time zone").width(Length::Fill).min_width(60.0)].width(Length::Fill)
    });
    app.resize(150, 400);
    let label = edges(&mut app, Role::Label, "Time zone");
    let control = edges(&mut app, Role::ComboBox, "Time zone");
    assert_eq!(control[0], label[2] + 5, "beside it, though it likes to be 120 wide");
    app.resize(100, 400);
    let label = edges(&mut app, Role::Label, "Time zone");
    let control = edges(&mut app, Role::ComboBox, "Time zone");
    assert!(control[1] >= label[3], "above it, where that is not there either");
    assert_eq!([control[0], control[2]], [0, 100], "all of the row is the control's");
}

#[test]
fn the_labels_return_beside_their_controls_when_the_window_widens() {
    let mut app = showing(account);
    app.resize(160, 400);
    app.resize(800, 400);
    let label = edges(&mut app, Role::Label, "Time zone");
    let control = edges(&mut app, Role::ComboBox, "Time zone");
    assert!(control[0] > label[2]);
}

#[test]
fn in_a_right_to_left_window_the_labels_are_at_the_right() {
    let mut app = showing(account);
    app.set_direction(crate::testing::Direction::RightToLeft);
    let label = edges(&mut app, Role::Label, "Time zone");
    let control = edges(&mut app, Role::ComboBox, "Time zone");
    assert!(label[0] > control[0], "the label is after the control, from the left");
    let check = edges(&mut app, Role::CheckBox, "Administrator");
    assert_eq!(check[2], label[2].max(edges(&mut app, Role::Label, "Name")[2]));
}

#[test]
fn the_reader_is_told_each_label_names_the_control_after_it() {
    let mut app = showing(account);
    for (label, control, role) in
        [("Time zone", "Time zone", Role::ComboBox), ("Volume", "Volume", Role::Slider)]
    {
        let named = app.find(Role::Label, label).id();
        let id = app.find(role, control).id();
        let node = app.tree().node(id).expect("the control is in the tree");
        assert_eq!(node.relations.labeled_by, [named], "{control}");
    }
}

#[test]
fn a_toggle_and_a_heading_are_named_by_no_label() {
    let mut app = showing(account);
    let id = app.find(Role::CheckBox, "Administrator").id();
    assert!(app.tree().node(id).expect("in the tree").relations.labeled_by.is_empty());
}

#[test]
fn a_sections_title_is_a_heading_of_the_second_level() {
    let mut app = showing(account);
    let id = app.find(Role::Heading, "Advanced").id();
    assert_eq!(app.tree().node(id).expect("in the tree").level, Some(2));
}

#[test]
fn a_section_on_its_own_lays_its_rows_out_as_a_form_does() {
    let mut app = showing(|| {
        col![section![
            Text::verbatim("Sound"),
            choice("Output"),
            slider(1.0, Prefs::Volume).range(0.0..=2.0)
        ]]
    });
    let heading = edges(&mut app, Role::Heading, "Sound");
    let output = edges(&mut app, Role::ComboBox, "Output");
    let volume = edges(&mut app, Role::Slider, "Volume");
    assert_eq!(edges(&mut app, Role::Label, "Output")[0], 0);
    assert_eq!(volume[0], output[0]);
    assert_eq!(output[1] - heading[3], 7);
}

#[test]
fn a_section_with_modifiers_of_its_own_keeps_its_own_column() {
    let mut app = showing(|| {
        form![
            choice("A very long label"),
            section![Text::verbatim("Short"), choice("Id")].padding(crate::layout::Space::Margin),
        ]
    });
    let own = edges(&mut app, Role::ComboBox, "Id")[0];
    let forms = edges(&mut app, Role::ComboBox, "A very long label")[0];
    assert!(own < forms, "the padded section's labels are not in the form's column");
}

#[test]
fn a_form_inside_a_form_gives_its_rows_to_the_outer_one() {
    let mut app = showing(|| form![choice("A very long label"), form![choice("Id")]]);
    assert_eq!(
        edges(&mut app, Role::ComboBox, "Id")[0],
        edges(&mut app, Role::ComboBox, "A very long label")[0]
    );
}

#[test]
fn a_form_takes_a_row_that_a_later_view_adds_and_lays_it_out() {
    let view = |grown: bool| {
        if grown {
            form![toggle(false, Prefs::Wrap), choice("Surname")]
        } else {
            form![toggle(false, Prefs::Wrap)]
        }
    };
    let mut app = TestApp::showing(Window { view: Box::new(view), grown: false });
    app.expect_none(Role::ComboBox, "Surname");
    let toggle = edges(&mut app, Role::CheckBox, "Wrap lines");
    app.click(Role::CheckBox, "Wrap lines");
    let surname = edges(&mut app, Role::ComboBox, "Surname");
    assert_eq!(surname[1] - toggle[3], 7);
}

#[test]
fn a_form_is_as_wide_as_its_widest_row_and_as_tall_as_its_rows() {
    let view = account();
    let mut window = crate::window_tree::WindowTree::new(crate::window_tree::env::Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(600.0, 600.0));
    let form: Rect = window.node(&[]).expect("the form is the root").place;
    assert!(form.width() >= 120.0 + 5.0, "a label and a control");
    assert!(form.height() >= 4.0 * 30.0, "four rows of choices are at least this tall");
}

#[test]
fn a_control_with_a_context_menu_keeps_its_label_in_a_form() {
    let mut app = showing(|| {
        let menu = crate::context_menu![crate::menu::item(Prefs::Admin(true))];
        form![choice("Name").context_menu(menu)]
    });
    app.expect(Role::Label, "Name");
}

fn with_a_button() -> Element<Prefs> {
    let save = crate::button(Prefs::Admin(true)).accessible_name(Text::verbatim("Administrator"));
    form![choice("Time zone"), form_row(choice("Name"), save)]
}

#[test]
fn a_control_with_another_beside_it_keeps_its_label_and_the_columns() {
    let mut app = showing(with_a_button);
    let above = edges(&mut app, Role::ComboBox, "Time zone");
    let first = edges(&mut app, Role::ComboBox, "Name");
    assert_eq!(first[0], above[0], "in the column of the controls");
    let label = edges(&mut app, Role::Label, "Name");
    assert_eq!(label[0], 0, "with its label in the column of the labels");
    let button = edges(&mut app, Role::Button, "Administrator");
    assert!(button[0] > first[2] && button[1] < first[3], "beside it: {button:?} {first:?}");
    let named = app.find(Role::Label, "Name").id();
    let id = app.find(Role::ComboBox, "Name").id();
    let node = app.tree().node(id).expect("the control is in the tree");
    assert_eq!(node.relations.labeled_by, [named]);
    app.check_accessibility();
}

#[test]
fn a_form_with_each_kind_of_row_in_its_variants() {
    let said = Text::verbatim;
    let view: Element<Prefs> = form![
        password_field(&Secret::default(), Prefs::Code).accessible_name(said("Key")),
        form_row(slider(0.4, Prefs::Volume).range(0.0..=1.0), crate::button(Prefs::Admin(true))),
        labeled(said("Folder"), text(said("Documents"))),
        section![said("Sharing"), toggle(true, Prefs::Admin)],
    ]
    .padding(10.0)
    .into_element();
    sheets("form", Size::new(480.0, 190.0), &view);
}
