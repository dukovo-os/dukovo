// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Surfaces over surfaces, as a person meets them: a popup opened in a
//! modal dialog, a dialog opened from a popup, the keys and the presses a
//! modal dialog keeps from the window behind it, the focus as surfaces
//! close in any order, a tooltip under the keys, and the keyboard
//! leaving the app from a surface.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Event as PlatformEvent, KeyEvent, Named, Role as Shell, WindowId};
use dukui_render::geometry::{Rect, Size, Vector};
use dukui_render::golden;
use dukui_render::tiles::{CallingThread, Renderer};

use crate::access::{self, Role};
use crate::dialog::dialog;
use crate::element::{Element, ElementKind, Kind, Node};
use crate::render::Painter;
use crate::testing::TestApp;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, LayoutCx,
    Length, PaintCx, PointerPhase, PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::{
    Attributes, Commands, Component, Cx, IntoElement, Text, button, col, menu, menu_bar, text,
};

thread_local! {
    /// The commands that ran, in order.
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// The dismissals the openers were told of.
    static DISMISSED: RefCell<usize> = const { RefCell::new(0) };
}

/// A menu below its widget, which grabs.
const BELOW: SurfaceKind = SurfaceKind::Popup {
    anchor: None,
    anchor_edge: Edge::BottomLeft,
    gravity: Edge::BottomRight,
    offset: (0.0, 0.0),
    grab: true,
    pointer: true,
};

/// A widget that opens `menu` on a surface of `kind` when pressed.
#[derive(Clone)]
struct Opener {
    name: &'static str,
    menu: Rc<Node>,
    kind: SurfaceKind,
}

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

fn opener_of<C>(name: &'static str, menu: Element<C>, kind: SurfaceKind) -> Element<C> {
    let opener = Opener { name, menu: menu.node, kind };
    Element::new(Kind::Widget(Rc::new(opener)), Vec::new(), false)
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Pick,
    Done,
    Keep,
    Save,
    Item,
}

impl crate::SetsValue<String> for Cmd {
    fn with_value(self, _value: String) -> Cmd {
        self
    }
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Pick => "modal.pick",
            Cmd::Done => "modal.done",
            Cmd::Keep => "modal.keep",
            Cmd::Save => "modal.save",
            Cmd::Item => "modal.item",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Save => Attributes::new().shortcuts(&["Ctrl+S"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::Pick => "Pick",
            Cmd::Done => "Done",
            Cmd::Keep => "Keep",
            Cmd::Save => "Save",
            Cmd::Item => "Item",
        }))
    }
}

fn reset() {
    RAN.with_borrow_mut(Vec::clear);
    DISMISSED.with_borrow_mut(|dismissed| *dismissed = 0);
}

fn ran() -> Vec<&'static str> {
    RAN.with_borrow(Clone::clone)
}

fn record(command: &Cmd) {
    RAN.with_borrow_mut(|ran| ran.push(Commands::id(command)));
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

fn role_of(app: &TestApp, window: WindowId) -> Option<Shell> {
    app.engine().host.platform().role(window)
}

/// A window with a Save button behind a modal dialog that holds a menu's
/// opener, open from the start; with `on_cancel` when `cancels`.
struct Behind {
    asking: bool,
    cancels: bool,
}

impl Component for Behind {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let asked = self.asking.then(|| {
            let menu: Element<Cmd> = col![button(Cmd::Pick)].into_element();
            let content = col![text(Text::verbatim("Sure?")), opener_of("Inner", menu, BELOW)];
            let asked = dialog(content).button(Cmd::Done);
            if self.cancels { asked.on_cancel(Cmd::Keep) } else { asked }
        });
        col![text(Text::verbatim("Editor")), button(Cmd::Save)].dialog(asked)
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Behind>) {
        record(&command);
        if matches!(command, Cmd::Done | Cmd::Keep) {
            self.asking = false;
        }
    }
}

fn behind(cancels: bool) -> TestApp {
    reset();
    let mut app = TestApp::showing(Behind { asking: true, cancels });
    app.show();
    assert_eq!(app.surfaces().len(), 1, "the dialog");
    app
}

/// Where the element named `name` is in the window's own reader tree, in
/// the window's points: the middle of it.
fn in_window(app: &mut TestApp, name: &str) -> (f64, f64) {
    app.show();
    let window = app.engine().window();
    let tree = app.engine().host.platform().tree(window).expect("the window is open");
    let found =
        tree.order().into_iter().filter_map(|id| tree.node(id)).find(|node| node.name == name);
    let [x, y, width, height] = found.and_then(|node| node.at).expect("the element is read");
    (f64::from(x) + f64::from(width) / 2.0, f64::from(y) + f64::from(height) / 2.0)
}

#[test]
fn a_popup_opens_in_a_modal_dialog_placed_against_it_and_takes_a_press() {
    let mut app = behind(true);
    let dialog = app.surfaces()[0].0;
    app.click(Role::Button, "Inner");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 2, "the popup in the dialog opens: {surfaces:?}");
    let (popup, place) = surfaces[1];
    assert!(
        matches!(role_of(&app, popup), Some(Shell::Popup { parent, grab: true, .. }) if parent == dialog),
        "{:?}",
        role_of(&app, popup)
    );
    // Below the opener, from the dialog's corner: under the text and the
    // frame's top, within the dialog.
    let place = place.expect("the popup is placed");
    let (_, height) = app.surface_size(dialog).expect("the dialog is configured");
    assert!(place.y > 15 && place.y < i32::try_from(height).unwrap_or(i32::MAX), "{place:?}");
    let (width, tall) = app.surface_size(popup).expect("the popup is configured");
    let middle =
        (f64::from(place.x) + f64::from(width) / 2.0, f64::from(place.y) + f64::from(tall) / 2.0);
    app.press_at(middle);
    app.release_at(middle);
    assert_eq!(ran(), ["modal.pick"], "the press in the popup reaches its button");
}

#[test]
fn a_picture_has_a_dialog_and_its_popup_in_the_middle_of_the_window_s_upper_edge() {
    let mut app = behind(true);
    app.resize(600, 400);
    app.click(Role::Button, "Inner");
    app.show();
    let shown = app.engine().host.shown();
    let places = |scenes: Vec<(_, Rect)>| scenes.into_iter().map(|(_, place)| place);
    let from_corner: Vec<Rect> = places(shown.surface_scenes()).collect();
    let hung: Vec<Rect> = places(shown.hung_scenes()).collect();
    let across = ((600.0 - from_corner[0].width()) / 2.0).trunc();
    assert!(across > 0.0 && hung.len() == 2, "{hung:?}");
    for (hung, from_corner) in hung.iter().zip(from_corner) {
        assert_eq!(hung.origin, from_corner.origin + Vector::new(across, 0.0));
    }
}

#[test]
fn a_shortcut_of_the_window_behind_a_modal_dialog_does_not_run() {
    let mut app = behind(true);
    app.press("Ctrl+S");
    assert_eq!(ran(), [] as [&str; 0], "Ctrl+S reached the window behind the dialog");
    app.click(Role::Button, "Done");
    app.press("Ctrl+S");
    assert_eq!(ran(), ["modal.done", "modal.save"], "it runs once the dialog closed");
}

/// A window that asks before it saves, with the same command as the yes.
struct Sure {
    asking: bool,
}

impl Component for Sure {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let asked = self
            .asking
            .then(|| dialog(text(Text::verbatim("Sure?"))).button(Cmd::Save).on_cancel(Cmd::Keep));
        col![button(Cmd::Save)].dialog(asked)
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Sure>) {
        record(&command);
        self.asking = command == Cmd::Save && !self.asking;
    }
}

#[test]
fn a_key_held_as_a_dialog_opens_does_not_answer_it() {
    reset();
    let mut app = TestApp::showing(Sure { asking: false });
    for keys in ["Ctrl+S", "Enter", "Space"] {
        app.press("Tab");
        app.hold(keys, 3);
        assert_eq!(ran(), ["modal.save"], "{keys} was held, and only asked");
        app.press("Ctrl+S");
        assert_eq!(ran(), ["modal.save", "modal.save"], "pressed anew it is the answer");
        reset();
    }
}

#[test]
fn a_key_held_as_a_dialog_closes_does_nothing_in_the_window_behind_it() {
    reset();
    let mut app = TestApp::showing(Sure { asking: true });
    app.show();
    app.hold("Ctrl+S", 3);
    assert_eq!(ran(), ["modal.save"]);
    app.hold("Ctrl+S", 0);
    assert_eq!(ran(), ["modal.save", "modal.save"]);
}

#[test]
fn an_access_key_of_the_window_behind_a_modal_dialog_neither_shows_nor_presses() {
    let mut app = behind(true);
    app.press("Alt+S");
    assert_eq!(ran(), [] as [&str; 0], "Alt+S reached the window behind the dialog");
    app.press("Alt+D");
    assert_eq!(ran(), ["modal.done"], "the dialog's own access key presses its button");
}

#[test]
fn escape_in_a_dialog_with_no_cancel_keeps_it_as_it_is() {
    let mut app = behind(false);
    let dialog = app.surfaces()[0].0;
    let before = focused(&mut app);
    app.press("Escape");
    assert_eq!(app.surfaces().len(), 1);
    assert_eq!(app.surfaces()[0].0, dialog, "the same window, not one opened again");
    assert_eq!(focused(&mut app), before);
    app.press("Ctrl+S");
    assert_eq!(app.surfaces(), [(dialog, None)]);
    app.click(Role::Button, "Done");
    assert!(app.surfaces().is_empty());
    assert_eq!(ran(), ["modal.done"]);
}

#[test]
fn a_dialog_whose_cancel_keeps_it_open_stays_the_same_window() {
    /// A dialog whose `on_cancel` only counts.
    struct Stubborn;

    impl Component for Stubborn {
        type Command = Cmd;

        fn view(&self) -> Element<Cmd> {
            let asked = dialog(text(Text::verbatim("Stay"))).button(Cmd::Done).on_cancel(Cmd::Keep);
            col![button(Cmd::Save)].dialog(Some(asked))
        }

        fn run(&mut self, command: Cmd, _cx: &mut Cx<Stubborn>) {
            record(&command);
        }
    }

    reset();
    let mut app = TestApp::showing(Stubborn);
    let dialog = app.surfaces()[0].0;
    app.press("Escape");
    app.press("Escape");
    assert_eq!(ran(), ["modal.keep", "modal.keep"]);
    assert_eq!(app.surfaces(), [(dialog, None)], "never closed and opened again");
}

#[test]
fn the_palette_over_a_modal_dialog_opens_on_it_and_runs_only_its_commands() {
    let mut app = behind(true);
    let dialog = app.surfaces()[0].0;
    app.press("Ctrl+Shift+P");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 2, "{surfaces:?}");
    assert!(
        matches!(role_of(&app, surfaces[1].0), Some(Shell::Popup { parent, .. }) if parent == dialog),
        "the palette is a popup of the dialog: {:?}",
        role_of(&app, surfaces[1].0)
    );
    app.type_text("Save");
    app.press("Enter");
    assert_eq!(ran(), [] as [&str; 0], "the palette ran a command of the window behind");
    app.press("Ctrl+Shift+P");
    app.type_text("Done");
    app.press("Enter");
    assert_eq!(ran(), ["modal.done"]);
}

#[test]
fn the_emoji_picker_of_a_field_in_a_dialog_opens_on_the_dialog() {
    /// A dialog that holds a text field.
    struct Named {
        name: String,
    }

    impl Component for Named {
        type Command = Cmd;

        fn view(&self) -> Element<Cmd> {
            let field = crate::text_field(&self.name, |_| Cmd::Pick);
            let asked = dialog(col![field]).button(Cmd::Done);
            col![button(Cmd::Save)].dialog(Some(asked))
        }

        fn run(&mut self, _command: Cmd, _cx: &mut Cx<Named>) {}
    }

    reset();
    let mut app = TestApp::showing(Named { name: String::new() });
    let dialog = app.surfaces()[0].0;
    app.press("Ctrl+.");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 2, "{surfaces:?}");
    let picker = surfaces[1];
    assert!(
        matches!(role_of(&app, picker.0), Some(Shell::Popup { parent, .. }) if parent == dialog),
        "{:?}",
        role_of(&app, picker.0)
    );
    let (_, height) = app.surface_size(dialog).expect("the dialog is configured");
    let place = picker.1.expect("the picker is placed");
    assert!(place.y > 15 && place.y < i32::try_from(height).unwrap_or(i32::MAX), "{place:?}");
}

#[test]
fn the_reader_cannot_press_a_button_of_the_window_behind_a_modal_dialog() {
    let mut app = behind(true);
    app.show();
    let window = app.engine().window();
    let tree = app.engine().host.platform().tree(window).expect("the window is open");
    let save = tree
        .order()
        .into_iter()
        .filter_map(|id| tree.node(id))
        .find(|node| node.name == "Save")
        .map(|node| node.id)
        .expect("the window's tree reads Save");
    let request = accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: accesskit::NodeId(u64::from(save)),
        data: None,
    };
    app.engine_mut().host.platform_mut().push(PlatformEvent::Act { window, request });
    app.show();
    assert_eq!(ran(), [] as [&str; 0], "the reader's press reached the window behind");
}

/// Has the platform send a press and its release at `at`, in points, to
/// the app's window itself, as windowd would not while a modal dialog
/// shows over it.
pub(super) fn click_in_window(app: &mut TestApp, (x, y): (f64, f64)) {
    app.show();
    let window = app.engine().window();
    for kind in [
        dukui_platform::PointerKind::Move,
        dukui_platform::PointerKind::Button {
            button: dukui_platform::Button::Primary,
            pressed: true,
        },
        dukui_platform::PointerKind::Button {
            button: dukui_platform::Button::Primary,
            pressed: false,
        },
    ] {
        let event = dukui_platform::PointerEvent {
            window,
            kind,
            x,
            y,
            modifiers: dukui_platform::Modifiers::default(),
            time: Duration::ZERO,
        };
        app.engine_mut().host.platform_mut().push(PlatformEvent::Pointer(event));
    }
    app.show();
}

#[test]
fn a_press_on_the_window_behind_a_modal_dialog_reaches_nothing() {
    let mut app = behind(true);
    let save = in_window(&mut app, "Save");
    click_in_window(&mut app, save);
    assert_eq!(ran(), [] as [&str; 0]);
    assert_eq!(app.surfaces().len(), 1, "the dialog stays");
    app.click(Role::Button, "Done");
    click_in_window(&mut app, save);
    assert_eq!(ran(), ["modal.done", "modal.save"], "the window takes it once the dialog closed");
}

/// A popup whose button opens a dialog while the popup stays open.
struct Asking {
    asking: bool,
}

impl Component for Asking {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let menu: Element<Cmd> = col![button(Cmd::Pick)].into_element();
        let asked = self
            .asking
            .then(|| dialog(text(Text::verbatim("Sure?"))).button(Cmd::Done).on_cancel(Cmd::Keep));
        col![opener_of("Open", menu, BELOW), button(Cmd::Save)].dialog(asked)
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Asking>) {
        record(&command);
        match command {
            Cmd::Pick => self.asking = true,
            Cmd::Done | Cmd::Keep => self.asking = false,
            Cmd::Save | Cmd::Item => {}
        }
    }
}

fn asking() -> TestApp {
    reset();
    let mut app = TestApp::showing(Asking { asking: false });
    app.click(Role::Button, "Open");
    app.click(Role::Button, "Pick");
    app
}

#[test]
fn surfaces_stack_in_the_order_they_opened() {
    let mut app = asking();
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 2, "{surfaces:?}");
    assert!(matches!(role_of(&app, surfaces[0].0), Some(Shell::Popup { .. })));
    assert!(matches!(role_of(&app, surfaces[1].0), Some(Shell::Dialog { .. })));
    assert_eq!(focused(&mut app).as_deref(), Some("Done"), "the dialog's default button");
}

#[test]
fn escape_in_a_dialog_opened_over_a_popup_cancels_the_dialog() {
    let mut app = asking();
    app.press("Escape");
    assert_eq!(ran(), ["modal.pick", "modal.keep"], "Escape sends the dialog's on_cancel");
    assert_eq!(DISMISSED.with_borrow(|dismissed| *dismissed), 0, "the popup behind stays");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    assert!(matches!(role_of(&app, surfaces[0].0), Some(Shell::Popup { .. })));
    assert_eq!(focused(&mut app).as_deref(), Some("Pick"), "back where it was");
}

#[test]
fn a_popup_the_window_server_dismisses_leaves_the_focus_in_the_dialog() {
    let mut app = asking();
    let popup = app.surfaces()[0].0;
    // windowd ends the popup's grab as the dialog takes the keyboard.
    app.engine_mut().host.platform_mut().push(PlatformEvent::Dismissed { window: popup });
    app.show();
    assert_eq!(DISMISSED.with_borrow(|dismissed| *dismissed), 1);
    assert_eq!(app.surfaces().len(), 1);
    assert_eq!(focused(&mut app).as_deref(), Some("Done"), "the focus stays in the dialog");
    // The dialog gives the focus back where the popup would have.
    app.press("Escape");
    assert!(app.surfaces().is_empty());
    assert_eq!(focused(&mut app).as_deref(), Some("Open"));
}

#[test]
fn a_press_in_a_popup_behind_a_modal_dialog_reaches_nothing() {
    let mut app = asking();
    let (popup, place) = app.surfaces()[0];
    let place = place.expect("the popup is placed");
    let (width, height) = app.surface_size(popup).expect("the popup is configured");
    let middle =
        (f64::from(place.x) + f64::from(width) / 2.0, f64::from(place.y) + f64::from(height) / 2.0);
    app.press_at(middle);
    app.release_at(middle);
    assert_eq!(ran(), ["modal.pick"]);
    assert_eq!(app.surfaces().len(), 2, "the dialog stays");
}

/// A menu bar and two buttons, the second with a tooltip.
struct Barred;

impl Component for Barred {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let bar = menu_bar![crate::menu![Text::verbatim("File"), menu::item(Cmd::Item)]];
        col![button(Cmd::Pick), button(Cmd::Save).tooltip(Text::verbatim("A tip")), bar]
            .into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Barred>) {
        record(&command);
    }
}

#[test]
fn f10_opens_the_menu_bar_while_the_focus_s_tooltip_shows() {
    reset();
    let mut app = TestApp::showing(Barred);
    app.press("Tab");
    app.advance(Duration::from_millis(600));
    app.expect(Role::Label, "A tip");
    app.press("F10");
    app.expect(Role::MenuItem, "Item");
    app.expect_none(Role::Label, "A tip");
}

#[test]
fn escape_that_hides_a_tooltip_closes_nothing_under_it() {
    /// A dialog whose button has a tooltip.
    struct Tipped;

    impl Component for Tipped {
        type Command = Cmd;

        fn view(&self) -> Element<Cmd> {
            let content = col![button(Cmd::Pick).tooltip(Text::verbatim("A tip"))];
            let asked = dialog(content).button(Cmd::Done).on_cancel(Cmd::Keep);
            col![button(Cmd::Save)].dialog(Some(asked))
        }

        fn run(&mut self, command: Cmd, _cx: &mut Cx<Tipped>) {
            record(&command);
        }
    }

    reset();
    let mut app = TestApp::showing(Tipped);
    app.hover(Role::Button, "Pick");
    app.advance(Duration::from_millis(600));
    assert_eq!(app.surfaces().len(), 2, "the dialog and the tip");
    app.press("Escape");
    assert_eq!(app.surfaces().len(), 1, "the tip went");
    assert_eq!(ran(), [] as [&str; 0], "and the dialog was not cancelled");
    app.press("Escape");
    assert_eq!(ran(), ["modal.keep"]);
}

#[test]
fn the_keyboard_leaving_the_app_from_a_popup_ends_what_it_held() {
    reset();
    let mut app = TestApp::showing(Asking { asking: false });
    app.click(Role::Button, "Open");
    let popup = app.surfaces()[0].0;
    let window = app.engine().window();
    let platform = app.engine_mut().host.platform_mut();
    platform.push(PlatformEvent::Focus { window, focused: false });
    platform.push(PlatformEvent::Focus { window: popup, focused: true });
    let alt = |pressed| KeyEvent {
        window: popup,
        key: dukui_platform::Key::Named(Named::Alt),
        code: 56,
        text: None,
        latin: None,
        pressed,
        repeat: false,
        modifiers: dukui_platform::Modifiers { alt: true, ..dukui_platform::Modifiers::default() },
        time: Duration::ZERO,
    };
    platform.push(PlatformEvent::Key(alt(true)));
    app.show();
    assert!(app.engine().host.shown().tree().env().access_keys_shown(), "Alt held shows them");
    let platform = app.engine_mut().host.platform_mut();
    platform.push(PlatformEvent::Focus { window: popup, focused: false });
    app.show();
    assert!(
        !app.engine().host.shown().tree().env().access_keys_shown(),
        "the keyboard left with Alt"
    );
    // Alt let go in another program opens no menu bar when it comes back.
    let platform = app.engine_mut().host.platform_mut();
    platform.push(PlatformEvent::Focus { window: popup, focused: true });
    platform.push(PlatformEvent::Key(alt(false)));
    app.show();
    assert_eq!(app.surfaces().len(), 1, "only the popup");
}

#[test]
fn the_keyboard_moving_from_the_window_to_its_popup_stays_in_the_app() {
    reset();
    let mut app = TestApp::showing(Asking { asking: false });
    app.show();
    let window = app.engine().window();
    app.engine_mut().host.platform_mut().push(PlatformEvent::Focus { window, focused: true });
    app.click(Role::Button, "Open");
    let popup = app.surfaces()[0].0;
    let platform = app.engine_mut().host.platform_mut();
    platform.push(PlatformEvent::Key(KeyEvent {
        window,
        key: dukui_platform::Key::Named(Named::Alt),
        code: 56,
        text: None,
        latin: None,
        pressed: true,
        repeat: false,
        modifiers: dukui_platform::Modifiers { alt: true, ..dukui_platform::Modifiers::default() },
        time: Duration::ZERO,
    }));
    platform.push(PlatformEvent::Focus { window, focused: false });
    platform.push(PlatformEvent::Focus { window: popup, focused: true });
    app.show();
    assert!(app.engine().host.shown().tree().env().access_keys_shown(), "Alt is still held");
}

#[test]
fn the_focus_ring_hides_while_the_keyboard_is_in_another_program() {
    reset();
    let mut app = TestApp::showing(Asking { asking: false });
    app.press("Tab");
    let window = app.engine().window();
    let ring = |app: &TestApp| app.engine().host.shown().tree().ring_shown();
    assert!(ring(&app));
    app.engine_mut().host.platform_mut().push(PlatformEvent::Focus { window, focused: false });
    app.show();
    assert!(!ring(&app));
    app.engine_mut().host.platform_mut().push(PlatformEvent::Focus { window, focused: true });
    app.show();
    assert!(ring(&app), "it is where it was");
}

/// A button with a menu beside another.
struct Two;

impl Component for Two {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let one = button(Cmd::Keep)
            .tooltip(Text::verbatim("Keeps the notes"))
            .context_menu(crate::context_menu![menu::item(Cmd::Pick)]);
        // The menu does not reach the other.
        crate::row![one, button(Cmd::Save)].spacing(400.0).into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<Two>) {}
}

#[test]
fn the_ring_hides_when_the_keyboard_that_a_menu_had_leaves_the_app_as_the_menu_closes() {
    reset();
    let mut app = TestApp::showing(Two);
    let ring = |app: &TestApp| app.engine().host.shown().tree().ring_shown();
    let focus = |app: &mut TestApp, window, focused| {
        app.engine_mut().host.platform_mut().push(PlatformEvent::Focus { window, focused });
        app.show();
    };
    app.press("Tab");
    app.press("Shift+Tab");
    let window = app.engine().window();
    for back in [true, false] {
        app.press("Shift+F10");
        let menu = app.surfaces()[0].0;
        focus(&mut app, window, false);
        focus(&mut app, menu, true);
        app.press("Escape");
        assert!(app.surfaces().is_empty());
        // The menu's surface is gone, and nothing tells of it.
        focus(&mut app, window, back);
        assert_eq!(ring(&app), back);
    }
}

#[test]
fn nothing_else_under_an_open_context_menu_is_lit() {
    reset();
    let mut app = TestApp::showing(Two);
    let lit = |app: &TestApp| app.engine().host.shown().hovered();
    app.hover(Role::Button, "Save");
    let other = lit(&app);
    app.right_click(Role::Button, "Keep");
    let pressed = lit(&app);
    assert_ne!(pressed, other);
    app.hover(Role::Button, "Save");
    assert_eq!(lit(&app), pressed, "a press there would only close the menu");
    app.hover(Role::MenuItem, "Pick");
    assert!(![&other, &pressed].contains(&&lit(&app)));
    app.press("Escape");
    app.hover(Role::Button, "Save");
    assert_eq!(lit(&app), other);
}

#[test]
fn what_an_open_menu_lit_stays_painted_lit_until_the_last_menu_closes() {
    reset();
    let mut app = TestApp::showing(Two);
    let lit = |app: &TestApp| app.engine().host.shown().hovered();
    let painted = |app: &mut TestApp| {
        // Long enough for a hover to fade in or out, too short for a tooltip.
        app.advance(Duration::from_millis(200));
        let (scene, (width, height)) = app.scene();
        golden::draw(&scene, width, height, &Renderer::new(), &CallingThread).data
    };
    app.hover(Role::Button, "Save");
    let other = lit(&app);
    app.right_click(Role::Button, "Keep");
    let opened = painted(&mut app);
    app.hover(Role::Button, "Save");
    assert!(painted(&mut app) == opened, "the pressed button stays as the menu found it");
    app.press("Escape");
    assert_eq!(lit(&app), other, "lit anew where the pointer lies, with no move");

    app.right_click(Role::Button, "Keep");
    app.leave_at((1.0, 1.0));
    app.press("Escape");
    assert!(lit(&app).is_empty(), "the pointer is elsewhere");
}

#[test]
fn no_tooltip_opens_under_a_menu_that_a_key_opened_where_the_pointer_rests() {
    reset();
    let mut app = TestApp::showing(Two);
    app.press("Tab");
    app.press("Shift+Tab");
    app.hover(Role::Button, "Keep");
    app.press("Shift+F10");
    let menu = app.surfaces();
    assert_eq!(menu.len(), 1);
    app.advance(Duration::from_secs(3));
    assert_eq!(app.surfaces(), menu, "Escape is the menu's");
    app.press("Escape");
    app.advance(Duration::from_secs(3));
    assert_eq!(app.surfaces().len(), 1, "the tooltip has its turn");
}

#[test]
fn a_popup_is_measured_no_wider_than_the_screen() {
    /// A popup whose content fills the width it is given.
    struct Wide;

    impl Component for Wide {
        type Command = Cmd;

        fn view(&self) -> Element<Cmd> {
            let fill = crate::row![text(Text::verbatim("A")), crate::layout::spacer::<Cmd>()];
            let menu: Element<Cmd> = col![fill].width(Length::Fill);
            col![opener_of("Open", menu, BELOW)].into_element()
        }

        fn run(&mut self, _command: Cmd, _cx: &mut Cx<Wide>) {}
    }

    reset();
    let mut app = TestApp::showing(Wide);
    app.set_screen(0, 0, 1000, 700);
    app.click(Role::Button, "Open");
    let popup = app.surfaces()[0].0;
    let Some(Shell::Popup { placement, .. }) = role_of(&app, popup) else {
        panic!("the popup is open");
    };
    let width = placement.size.width;
    assert!(width <= 1000, "{width} points asked across a screen of 1000");
}

#[test]
fn a_popup_the_window_server_cannot_move_opens_again_where_it_goes() {
    /// An opener that moves down when its popup's button is pressed.
    struct Moving {
        low: bool,
    }

    impl Component for Moving {
        type Command = Cmd;

        fn view(&self) -> Element<Cmd> {
            let menu: Element<Cmd> = col![button(Cmd::Pick)].into_element();
            let gap = if self.low { 200.0 } else { 0.0 };
            let gap = crate::layout::spacer::<Cmd>().height(Length::Fixed(gap));
            col![button(Cmd::Save), gap, opener_of("Open", menu, BELOW)].into_element()
        }

        fn run(&mut self, command: Cmd, _cx: &mut Cx<Moving>) {
            record(&command);
            self.low = true;
        }
    }

    reset();
    let mut app = TestApp::showing(Moving { low: false });
    app.click(Role::Button, "Open");
    let (first, place) = app.surfaces()[0];
    app.engine_mut().host.platform_mut().set_moves_popups(false);
    app.click(Role::Button, "Pick");
    assert_eq!(ran(), ["modal.pick"]);
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    assert_ne!(surfaces[0].0, first, "a new popup in the old one's place");
    let (was, now) = (place.expect("placed"), surfaces[0].1.expect("placed"));
    assert!(now.y >= was.y + 200, "{was:?} moved to {now:?}");
}
