// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A widget's popup driven as a person drives it: a press on the widget
//! opens a menu on a surface of its own, placed below it or flipped above
//! it at the screen's edge; a press or a finger's tap in the menu reaches
//! the menu's button, and one on a widget in the menu opens a submenu
//! against the menu; Tab goes round the menu alone; Escape, a press or a
//! touch in the window and a press in another program each close it, and
//! the focus goes back to the widget. A popup draws only what changed in
//! it, and nothing when only the window changed. A dialog opens as a
//! window of its own that takes the focus until the person closes it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Area, CursorShape, Role as Shell, Size as Points, WindowId};
use dukui_render::geometry::{Point, Rect, Size};

use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::render::Painter;
use crate::render::frames::{REFRESH, Rig};
use crate::testing::TestApp;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Capitalize, Constraints, Content, Edge, Event, EventCx, Focus,
    Handled, LayoutCx, PaintCx, PointerPhase, PopupEvent, SubmitLabel, Surface, SurfaceKind,
    TextInputState, UpdateCx,
};
use crate::{Attributes, Commands, Component, Cx, Text, button, col, row, text};

thread_local! {
    /// The commands the menu's button ran, in order.
    static PICKED: RefCell<usize> = const { RefCell::new(0) };
    /// The dismissals the widget was told of.
    static DISMISSED: RefCell<usize> = const { RefCell::new(0) };
}

/// A widget that opens `menu` on a surface of `kind` while it is open.
#[derive(Clone)]
struct Opener {
    name: &'static str,
    menu: Rc<Node>,
    kind: SurfaceKind,
}

/// A popup below the widget, from its start.
const BELOW: SurfaceKind = SurfaceKind::Popup {
    anchor: None,
    anchor_edge: Edge::BottomLeft,
    gravity: Edge::BottomRight,
    offset: (0.0, 0.0),
    grab: true,
    pointer: true,
};

impl ElementKind for Opener {
    fn name(&self) -> &'static str {
        "opener"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(OpenerWidget {
            name: self.name,
            menu: Rc::clone(&self.menu),
            kind: self.kind,
            open: false,
            version: 0,
        })
    }
}

struct OpenerWidget {
    name: &'static str,
    menu: Rc<Node>,
    kind: SurfaceKind,
    open: bool,
    version: u64,
}

impl AnyWidget for OpenerWidget {
    fn update(&mut self, element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {
        let element: &dyn std::any::Any = element;
        if let Some(opener) = element.downcast_ref::<Opener>() {
            self.menu = Rc::clone(&opener.menu);
            self.version += 1;
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(120.0, 30.0))
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Down => {
                self.open = !self.open;
                self.version += 1;
            }
            Event::Popup(PopupEvent::Dismiss) => {
                DISMISSED.with_borrow_mut(|dismissed| *dismissed += 1);
                self.open = false;
            }
            _ => return Handled::No,
        }
        cx.relayout();
        Handled::Yes
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        self.open.then(|| Surface {
            content: Rc::clone(&self.menu),
            version: self.version,
            kind: self.kind,
        })
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(Text::verbatim(self.name));
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Menu {
    Pick,
    Done,
}

impl Commands for Menu {
    fn id(&self) -> &'static str {
        match self {
            Menu::Pick => "menu.pick",
            Menu::Done => "menu.done",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Menu::Pick => "Pick",
            Menu::Done => "Done",
        }))
    }
}

struct Window {
    kind: SurfaceKind,
    /// Whether the menu holds a widget that opens a submenu.
    nested: bool,
    /// Whether the menu holds a field that takes typed text.
    field: bool,
}

/// A field of 80 by 20 that takes typed text and asks for the text
/// cursor's shape.
struct Field;

impl ElementKind for Field {
    fn name(&self) -> &'static str {
        "field"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FieldWidget)
    }
}

struct FieldWidget;

impl AnyWidget for FieldWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(80.0, 20.0))
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Pointer(_) = event else { return Handled::No };
        cx.set_cursor(CursorShape::Text);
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
            caret: Rect::new(Point::new(4.0, 2.0), Size::new(1.0, 16.0)),
        })
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::TextField);
        node.set_name(Text::verbatim("Find"));
    }
}

/// The element of an opener named `name` of `menu` on a surface of `kind`.
fn opener_of(name: &'static str, menu: Element<Menu>, kind: SurfaceKind) -> Element<Menu> {
    let opener = Opener { name, menu: menu.node, kind };
    Element::new(Kind::Widget(Rc::new(opener)), Vec::new(), false)
}

impl Component for Window {
    type Command = Menu;

    fn view(&self) -> Element<Menu> {
        let menu: Element<Menu> = if self.field {
            let field = Element::new(Kind::Widget(Rc::new(Field)), Vec::new(), false);
            col![field, button(Menu::Pick)].into_element()
        } else if self.nested {
            let sub: Element<Menu> = col![button(Menu::Pick)].into_element();
            col![opener_of("More", sub, BELOW), button(Menu::Pick)].into_element()
        } else {
            col![button(Menu::Pick)].into_element()
        };
        opener_of("Open", menu, self.kind)
    }

    fn run(&mut self, command: Menu, _cx: &mut Cx<Window>) {
        if command == Menu::Pick {
            PICKED.with_borrow_mut(|picked| *picked += 1);
        }
    }
}

/// A window with the opener of a menu and a button beside it, which the
/// menu below the opener leaves in sight. The menu's words are wider and
/// taller than its button.
struct Beside;

impl Component for Beside {
    type Command = Menu;

    fn view(&self) -> Element<Menu> {
        let words = text(Text::verbatim("Pick one of the ways below to go on with the work"));
        let menu: Element<Menu> = col![words, button(Menu::Pick)].into_element();
        row![opener_of("Open", menu, BELOW), button(Menu::Done)].into_element()
    }

    fn run(&mut self, _command: Menu, _cx: &mut Cx<Beside>) {}
}

fn app_with(kind: SurfaceKind) -> TestApp {
    PICKED.with_borrow_mut(|picked| *picked = 0);
    DISMISSED.with_borrow_mut(|dismissed| *dismissed = 0);
    TestApp::showing(Window { kind, nested: false, field: false })
}

fn app() -> TestApp {
    app_with(BELOW)
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

fn opener(app: &mut TestApp) -> Area {
    let found = app.find(Role::Button, "Open");
    let id = found.id();
    let [x, y, width, height] = app.tree().node(id).and_then(|node| node.at).unwrap_or_default();
    Area { x, y, width: width.unsigned_abs(), height: height.unsigned_abs() }
}

fn dismissed() -> usize {
    DISMISSED.with_borrow(|dismissed| *dismissed)
}

#[test]
fn a_press_opens_a_popup_below_the_widget_whose_button_takes_a_press() {
    let mut app = app();
    app.expect_none(Role::Button, "Pick");
    app.click(Role::Button, "Open");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    let (popup, place) = surfaces[0];
    let window = app.engine().window();
    let shell = app.engine().host.platform().role(popup);
    assert!(matches!(shell, Some(Shell::Popup { parent, grab: true, .. }) if parent == window));
    let anchor = opener(&mut app);
    let place = place.expect("the popup was placed");
    assert_eq!((place.x, place.y), (anchor.x, anchor.y + i32::try_from(anchor.height).unwrap()));
    app.click(Role::Button, "Pick");
    assert_eq!(PICKED.with_borrow(|picked| *picked), 1);
    assert_eq!(app.surfaces().len(), 1, "a press in the popup keeps it open");
}

#[test]
fn a_popup_past_the_screen_s_edge_flips_above_the_widget() {
    let mut app = app();
    // The window's top is 100 points down a screen 140 tall: below the
    // widget is too little room, above it enough.
    app.set_screen(0, 100, 1000, 140);
    app.click(Role::Button, "Open");
    let (_, place) = app.surfaces()[0];
    let place = place.expect("the popup was placed");
    let anchor = opener(&mut app);
    assert_eq!(place.y + i32::try_from(place.height).unwrap(), anchor.y);
    app.click(Role::Button, "Pick");
    assert_eq!(PICKED.with_borrow(|picked| *picked), 1, "the flipped popup takes the press");
}

#[test]
fn escape_closes_the_popup_and_the_focus_goes_back_to_the_widget() {
    let mut app = app();
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Open"));
    app.click(Role::Button, "Open");
    assert_eq!(focused(&mut app).as_deref(), Some("Pick"));
    app.press("Escape");
    assert!(app.surfaces().is_empty());
    assert_eq!(dismissed(), 1);
    assert_eq!(focused(&mut app).as_deref(), Some("Open"));
    app.expect_none(Role::Button, "Pick");
}

#[test]
fn a_press_in_the_window_or_in_another_program_closes_the_popup() {
    let mut app = app();
    app.click(Role::Button, "Open");
    // The press closes the popup and goes no further: the widget does
    // not open it again.
    app.click(Role::Button, "Open");
    assert!(app.surfaces().is_empty());
    assert_eq!(dismissed(), 1);
    app.click(Role::Button, "Open");
    assert_eq!(app.surfaces().len(), 1);
    app.press_elsewhere();
    assert!(app.surfaces().is_empty());
    assert_eq!(dismissed(), 2);
}

#[test]
fn a_tap_in_the_popup_reaches_its_button_and_a_touch_in_the_window_closes_it() {
    let mut app = app();
    app.click(Role::Button, "Open");
    app.tap(Role::Button, "Pick");
    assert_eq!(PICKED.with_borrow(|picked| *picked), 1);
    assert_eq!(app.surfaces().len(), 1, "a tap in the popup keeps it open");
    // The touch closes the popup and goes no further: the widget does not
    // open it again, and the finger's lift reaches nothing.
    app.tap(Role::Button, "Open");
    assert!(app.surfaces().is_empty());
    assert_eq!(dismissed(), 1);
    app.tap(Role::Button, "Open");
    assert_eq!(app.surfaces().len(), 1, "with no popup open, the touch is the widget's");
}

#[test]
fn a_dialog_is_a_window_of_its_own_that_has_the_focus_until_it_is_closed() {
    let mut app = app_with(SurfaceKind::Dialog { modal: true, step: 0 });
    app.click(Role::Button, "Open");
    let surfaces = app.surfaces();
    let (dialog, place) = surfaces[0];
    assert_eq!(place, None, "a dialog is not placed against the window");
    let window = app.engine().window();
    let platform = app.engine().host.platform();
    assert_eq!(platform.role(dialog), Some(Shell::Dialog { parent: window, modal: true }));
    let app_id = platform.app_id(dialog);
    assert!(app_id == platform.app_id(window) && app_id.is_some_and(|id| !id.is_empty()));
    assert_eq!(focused(&mut app).as_deref(), Some("Pick"));
    app.click(Role::Button, "Pick");
    assert_eq!(PICKED.with_borrow(|picked| *picked), 1);
    app.engine_mut().host.platform_mut().push(dukui_platform::Event::Close(dialog));
    app.show();
    assert!(app.surfaces().is_empty());
    assert_eq!(dismissed(), 1);
    assert_eq!(focused(&mut app).as_deref(), Some("Open"));
}

#[test]
fn a_golden_image_has_the_popup_drawn_over_the_window_past_its_edge() {
    let mut app = app();
    app.resize(160, 60);
    app.click(Role::Button, "Open");
    // The menu fades in as it opens: the image is of where it ends.
    app.settle();
    app.snapshot("popup-over-window");
}

#[test]
fn a_submenu_is_placed_against_its_menu_and_escape_closes_it_alone() {
    PICKED.with_borrow_mut(|picked| *picked = 0);
    let mut app = TestApp::showing(Window { kind: BELOW, nested: true, field: false });
    app.click(Role::Button, "Open");
    app.click(Role::Button, "More");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 2, "{surfaces:?}");
    let (menu, menu_place) = surfaces[0];
    let (sub, sub_place) = surfaces[1];
    let shell = app.engine().host.platform().role(sub);
    assert!(matches!(shell, Some(Shell::Popup { parent, .. }) if parent == menu));
    // Against the menu, the submenu is below the widget that opened it,
    // which is at the menu's top.
    let more = app.find(Role::Button, "More").id();
    let [_, more_y, _, more_height] = app.tree().node(more).and_then(|node| node.at).unwrap();
    let (menu_place, sub_place) = (menu_place.unwrap(), sub_place.unwrap());
    assert_eq!(menu_place.y + sub_place.y, more_y + more_height);
    assert_eq!(focused(&mut app).as_deref(), Some("Pick"));
    app.press("Escape");
    assert_eq!(app.surfaces().len(), 1, "the submenu alone closed");
    assert_eq!(focused(&mut app).as_deref(), Some("More"));
    app.press_elsewhere();
    assert!(app.surfaces().is_empty());
}

#[test]
fn tab_goes_round_the_popup_and_not_into_the_window_behind_it() {
    let mut app = TestApp::showing(Window { kind: BELOW, nested: true, field: false });
    app.click(Role::Button, "Open");
    assert_eq!(focused(&mut app).as_deref(), Some("More"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Pick"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("More"));
}

#[test]
fn the_render_thread_draws_the_popup_on_its_own_surface_at_its_size() {
    let mut app = TestApp::showing(Window { kind: BELOW, nested: false, field: false }).frames();
    app.click(Role::Button, "Open");
    let (popup, place) = app.surfaces()[0];
    let place = place.expect("the popup was placed");
    // The render thread draws on its own: its frame shows once it has.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let shown = loop {
        if let Some(shown) = app.engine().host.platform().shown(popup) {
            break shown;
        }
        assert!(std::time::Instant::now() < deadline, "the popup's frame never came");
        let soon = std::time::Instant::now() + std::time::Duration::from_millis(10);
        app.engine_mut().host.wait(soon).expect("the test's loop waits");
    };
    let drawn = with_its_shadow(&app, popup, place);
    assert_eq!((shown.width, shown.height), (drawn.width, drawn.height));
}

/// The size in points of the surface of the popup at `place`: the popup and
/// the room its shadow falls in.
fn with_its_shadow(app: &TestApp, popup: WindowId, place: Area) -> Points {
    let Some(Shell::Popup { placement, .. }) = app.engine().host.platform().role(popup) else {
        panic!("no popup")
    };
    placement.around.of(Points { width: place.width, height: place.height })
}

#[test]
fn a_field_in_the_popup_is_told_to_the_input_method_and_shapes_the_pointer_on_the_popup() {
    let mut app = TestApp::showing(Window { kind: BELOW, nested: false, field: true });
    app.click(Role::Button, "Open");
    let (popup, _) = app.surfaces()[0];
    assert_eq!(focused(&mut app).as_deref(), Some("Find"));
    app.hover(Role::TextField, "Find");
    let window = app.engine().window();
    let platform = app.engine().host.platform();
    assert_eq!(platform.cursor(popup), Some(CursorShape::Text));
    assert_eq!(platform.cursor(window), Some(CursorShape::Default));
    let told = platform.text_input(popup).expect("the field is told on the popup");
    // The caret is in the popup's points, from its corner: the field is
    // the popup's first child.
    assert_eq!((told.caret.x, told.caret.y), (4, 2));
    assert!(platform.text_input(window).is_none());
    app.press("Escape");
    assert!(app.engine().host.platform().text_input(popup).is_none());
}

#[test]
fn the_magnifier_is_told_of_a_popup_s_focus_on_the_popup_though_it_is_past_the_window() {
    let mut app = TestApp::showing(Window { kind: BELOW, nested: false, field: true });
    // The window is the opener alone, so the popup below it is wholly
    // outside the window.
    app.resize(120, 30);
    app.click(Role::Button, "Open");
    let (popup, _) = app.surfaces()[0];
    assert_eq!(focused(&mut app).as_deref(), Some("Find"));
    let window = app.engine().window();
    let platform = app.engine().host.platform();
    let field = dukui_platform::Rect { x: 0, y: 0, width: 80, height: 20 };
    let caret = dukui_platform::Rect { x: 4, y: 2, width: 1, height: 16 };
    assert_eq!(
        platform.spots(popup),
        dukui_platform::Spots { focus: Some(field), caret: Some(caret) },
        "in the popup's points, from its corner"
    );
    assert_eq!(platform.spots(window), dukui_platform::Spots::default());
    app.press("Escape");
    let opener = dukui_platform::Rect { x: 0, y: 0, width: 120, height: 30 };
    let platform = app.engine().host.platform();
    assert_eq!(platform.spots(window).focus, Some(opener), "the focus is back on the opener");
}

/// The pixels each of `frames` drew on `rig`, as the render thread draws
/// them, a refresh apart from `now` on.
fn drawn(rig: &mut Rig, frames: Vec<crate::render::Frame>, now: &mut u64) -> Vec<u64> {
    let before = rig.records().len();
    for frame in frames {
        rig.window.frame(frame);
        rig.step(*now);
        *now += REFRESH;
    }
    rig.records()[before..].iter().map(|record| record.damage).collect()
}

#[test]
fn a_popup_draws_only_what_changed_in_it_and_nothing_when_only_the_window_changed() {
    let mut app = TestApp::showing(Beside);
    app.settle();
    app.engine_mut().host.shown_mut().keep_frames();
    app.click(Role::Button, "Open");
    let (popup, place) = app.surfaces()[0];
    let place = place.expect("the popup was placed");
    let of_popup = |app: &mut TestApp| {
        let kept = app.engine_mut().host.shown_mut().kept_frames();
        kept.into_iter().filter(|(window, _)| *window == popup).map(|(_, frame)| frame).collect()
    };
    let surface = with_its_shadow(&app, popup, place);
    let mut rig = Rig::sized(surface.width, surface.height);
    let mut now = 0;
    let whole = u64::from(surface.width) * u64::from(surface.height);
    let opened = drawn(&mut rig, of_popup(&mut app), &mut now);
    assert_eq!(opened.first(), Some(&whole), "its first frame draws all of it: {opened:?}");
    // It fades in, and then shows its button.
    app.advance(Duration::from_secs(1));
    let faded: u64 = drawn(&mut rig, of_popup(&mut app), &mut now).iter().sum();
    assert!(faded > 0, "the popup shows nothing");
    // The pointer comes onto the window's button, which looks different.
    app.hover(Role::Button, "Done");
    let beside = drawn(&mut rig, of_popup(&mut app), &mut now);
    assert_eq!(beside.iter().sum::<u64>(), 0, "the popup drew {beside:?}");
    // The pointer comes onto the popup's button: that alone is drawn.
    app.hover(Role::Button, "Pick");
    let picked: u64 = drawn(&mut rig, of_popup(&mut app), &mut now).iter().sum();
    assert!(picked > 0 && picked < whole, "{picked} of the popup's {whole} pixels");
}
