// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's app (section 7.11): its panels on each screen, what the
//! window server tells it, what it asks for, and how it ends.

use std::cell::Cell;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Instant;

use dukui_platform::{Claim, Event, Look, Offer, PlatformError, WindowColor};
use dukui_render::golden;
use dukui_render::tiles::{CallingThread, Renderer};
use window_protocols::drag::FILES_KIND;

use super::{TestApp, screen};
use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::element::{Element, IntoElement};
use crate::file::FileRef;
use crate::file::service::stand_in::StandIn;
use crate::layout::{Length, Point, Rect, Size};
use crate::menu::item;
use crate::render::Painter;
use crate::shell::{
    self, Backdrop, Layer, Panel, PanelKeyboard, PanelManner, PanelPlace, PictureOf, Pictured,
    ScreenId, ShellEvent, ShellKey, ShellKeyKind, ShellKeyPhase, ShellList, ShellRequest,
    ShellWindow, WHOLE, desktop_picture, edge, window_picture,
};
use crate::style::{Color, Scheme};
use crate::widget::{
    AccessCx, BuildCx, Constraints, Event as WidgetEvent, EventCx, Handled, LayoutCx, PaintCx,
    UpdateCx, Widget,
};
use crate::window::Window;
use crate::{
    App, Attributes, Commands, Component, Cx, Model, ModelCommands, ModelCx, SetsValue, Shared,
    Subscriptions, Text, button, col, context_menu, log, row, subscriptions, system, text,
    text_field,
};

#[derive(Clone, Debug, PartialEq)]
enum DeskCommand {
    Told(ShellEvent),
}

impl Commands for DeskCommand {
    fn id(&self) -> &'static str {
        "desk.told"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for DeskCommand {
    type Model = Desk;
}

/// What the panels know of the windows and the screens.
#[derive(Debug, Default)]
struct Desk {
    windows: Vec<String>,
    screens: usize,
    looks: Vec<(Scheme, u32)>,
}

impl Model for Desk {
    type Command = DeskCommand;

    fn run(&mut self, DeskCommand::Told(event): DeskCommand, _cx: &mut ModelCx<Desk>) {
        match event {
            ShellEvent::Windows(list) => {
                self.windows = list.windows.iter().map(|window| window.title.clone()).collect();
            }
            ShellEvent::Screens(screens) => self.screens = screens.len(),
            ShellEvent::Look(look) => self.looks.push((look.scheme, look.text_size)),
            _ => {}
        }
    }

    fn subscriptions(&self) -> Subscriptions<DeskCommand> {
        subscriptions![shell::events(DeskCommand::Told)]
    }
}

#[derive(Clone, Debug, PartialEq)]
enum BarCommand {
    Show(u64),
    Taller,
    Turn,
    Told(ShellEvent),
    Raise,
    Quiet,
    Offer(Arc<Offer>),
}

impl Commands for BarCommand {
    fn id(&self) -> &'static str {
        match self {
            BarCommand::Show(_) => "bar.show",
            BarCommand::Taller => "bar.taller",
            BarCommand::Turn => "bar.turn",
            BarCommand::Told(_) => "bar.told",
            BarCommand::Raise => "bar.raise",
            BarCommand::Quiet => "bar.quiet",
            BarCommand::Offer(_) => "bar.offer",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            BarCommand::Show(_) => Some(Text::verbatim("Show")),
            BarCommand::Taller => Some(Text::verbatim("Taller")),
            BarCommand::Quiet => Some(Text::verbatim("Quiet")),
            _ => None,
        }
    }
}

/// A taskbar, which opens a menu at its key.
struct Bar {
    desk: Shared<Desk>,
    screen: ScreenId,
    height: u32,
    /// Whether it lies along the left of its screen.
    turned: bool,
}

impl Component for Bar {
    type Command = BarCommand;

    fn view(&self) -> Element<BarCommand> {
        let desk = self.desk.get();
        let points = f64::from(self.height) * system::accessibility().text_size();
        col![
            text(format!("Screen {} of {}", self.screen.0, desk.screens)),
            text(format!("Open: {}", desk.windows.join(", "))),
            button(BarCommand::Show(7)),
            button(BarCommand::Taller)
                .context_menu(context_menu![item(BarCommand::Quiet)])
                .id("bar"),
        ]
        .panel_place(match (self.turned, along_the_bottom(points as u32)) {
            (true, bar) => PanelPlace {
                size: (bar.size.1, 0),
                edges: edge::TOP | edge::BOTTOM | edge::LEFT,
                ..bar
            },
            (false, bar) => bar,
        })
    }

    fn run(&mut self, command: BarCommand, cx: &mut Cx<Bar>) {
        match command {
            BarCommand::Show(window) => cx.ask_shell(ShellRequest::Activate(window)),
            BarCommand::Taller => self.height = 60,
            BarCommand::Turn => self.turned = true,
            BarCommand::Told(ShellEvent::Key(key)) if key.kind == ShellKeyKind::OrbMenu => {
                cx.take_keyboard();
                cx.show_menu("bar");
            }
            BarCommand::Told(ShellEvent::Key(key)) if key.screen == self.screen => {
                cx.open_window(menu_on(self.screen));
                cx.ask_shell(ShellRequest::Clear);
            }
            // Of the app's own work, which may not.
            BarCommand::Told(ShellEvent::Launched { .. }) => cx.run_next(BarCommand::Raise),
            BarCommand::Raise => cx.ask_shell(ShellRequest::Activate(9)),
            BarCommand::Offer(offer) => {
                cx.ask_shell(ShellRequest::OfferCopy { offer, instead: Some(4) });
            }
            BarCommand::Told(ShellEvent::Windows(_)) => {
                cx.announce(Text::verbatim("Other windows"));
            }
            BarCommand::Told(_) | BarCommand::Quiet => {}
        }
    }

    fn subscriptions(&self) -> Subscriptions<BarCommand> {
        subscriptions![shell::events(BarCommand::Told)]
    }
}

/// A line, and one more for each window.
struct Notice(Shared<Desk>);

impl Component for Notice {
    type Command = MenuCommand;

    fn view(&self) -> Element<MenuCommand> {
        let desk = self.0.get();
        let lines = desk
            .windows
            .iter()
            .map(|title| text(title.clone()).key(title.clone()))
            .collect::<Vec<_>>();
        col![text(Text::verbatim("Open:")), crate::col(lines)].into_element()
    }

    fn run(&mut self, _command: MenuCommand, _cx: &mut Cx<Notice>) {}
}

struct Menu;

#[derive(Clone, Debug, PartialEq)]
struct MenuCommand;

impl Commands for MenuCommand {
    fn id(&self) -> &'static str {
        "menu.none"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Menu {
    type Command = MenuCommand;

    fn view(&self) -> Element<MenuCommand> {
        text(Text::verbatim("The menu")).into_element()
    }

    fn run(&mut self, _command: MenuCommand, _cx: &mut Cx<Menu>) {}
}

fn along_the_bottom(height: u32) -> PanelPlace {
    PanelPlace {
        size: (0, height),
        edges: edge::LEFT | edge::RIGHT | edge::BOTTOM,
        margin: [0; 4],
        reserve: height,
    }
}

fn bar_on(screen: ScreenId) -> Panel {
    Panel {
        screen,
        layer: Layer::Panel,
        name: "taskbar",
        place: along_the_bottom(40),
        keyboard: PanelKeyboard::OnDemand,
        backdrop: Backdrop::Glass,
        dismiss: false,
        lent: true,
        unshared: false,
    }
}

fn menu_on(screen: ScreenId) -> Window<Menu> {
    let place = PanelPlace {
        size: (300, 400),
        edges: edge::LEFT | edge::BOTTOM,
        margin: [0, 0, 8, 8],
        reserve: 0,
    };
    let panel = Panel { layer: Layer::Top, name: "menu", place, dismiss: true, ..bar_on(screen) };
    Window::new(Menu).panel(panel).unique(())
}

fn desktop() -> TestApp {
    let app = App::new("org.dukovo.desktop").model(Desk::default()).shell(|screen| {
        let bar = Bar { desk: Shared::of_app(), screen: screen.id, height: 40, turned: false };
        Window::new(bar).panel(bar_on(screen.id))
    });
    TestApp::new(app)
}

/// The key `kind`, pressed while the person works on `screen`.
fn pressed(kind: ShellKeyKind, screen: ScreenId) -> ShellEvent {
    ShellEvent::Key(ShellKey { kind, phase: ShellKeyPhase::Pressed, number: 0, screen })
}

/// The Super key, pressed while the person works on `screen`.
fn super_key(screen: u32) -> ShellEvent {
    pressed(ShellKeyKind::Menu, ScreenId(screen))
}

fn windows(titles: &[&str]) -> ShellEvent {
    let window = |(at, title): (usize, &&str)| ShellWindow {
        id: at as u64,
        title: (*title).to_owned(),
        ..ShellWindow::default()
    };
    let windows = titles.iter().enumerate().map(window).collect();
    ShellEvent::Windows(Arc::new(ShellList { windows, ..ShellList::default() }))
}

/// The pixels of what `app` shows.
fn drawn(app: &mut TestApp) -> Vec<u8> {
    let (scene, (width, height)) = app.scene();
    golden::draw(&scene, width, height, &Renderer::new(), &CallingThread).data
}

fn at(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(x, y), Size::new(width, height))
}

#[test]
fn every_screen_has_the_panels_from_when_it_is_there_until_it_goes() {
    let mut app = desktop();
    app.expect(Role::Label, "Screen 1 of 1");
    assert_eq!(app.panel_area(), at(0.0, 760.0, 1280.0, 40.0));
    app.set_screens(vec![screen(1), screen(2)]);
    assert_eq!(app.windows(), 2);
    app.expect(Role::Label, "Screen 1 of 2");
    app.window(1);
    app.expect(Role::Label, "Screen 2 of 2");
    assert_eq!(app.panel_area(), at(1280.0, 760.0, 1280.0, 40.0));
    app.set_screens(vec![screen(2)]);
    assert_eq!(app.windows(), 1);
    app.expect(Role::Label, "Screen 2 of 1");
    app.set_screens(Vec::new());
    assert_eq!(app.windows(), 0);
    assert!(app.is_running(), "a desktop with no screen waits for one");
    app.set_screens(vec![screen(3)]);
    app.expect(Role::Label, "Screen 3 of 1");
}

#[test]
fn a_desktop_that_was_without_a_screen_still_ends_with_its_window_server() {
    let mut app = desktop();
    app.expect(Role::Label, "Screen 1 of 1");
    app.set_screens(Vec::new());
    app.settle();
    app.set_screens(vec![screen(2)]);
    app.expect(Role::Label, "Screen 2 of 1");
    let host = &mut app.engine_mut().host;
    host.platform_mut().end_server();
    host.wait(Instant::now()).expect("the end is found at the next turn");
    assert!(matches!(host.turn(), Err(PlatformError::Gone)));
}

#[test]
fn what_the_window_server_tells_shows_and_what_the_person_presses_asks_it() {
    let mut app = desktop();
    app.tell_shell(windows(&["Notes", "Mail"]));
    app.expect(Role::Label, "Open: Notes, Mail");
    app.shell_asked();
    app.click(Role::Button, "Show");
    let asked = app.shell_asked();
    assert!(matches!(asked[..], [(ShellRequest::Activate(7), true)]), "{asked:?}");
    // What the app does of itself raises no window.
    log::take();
    app.tell_shell(ShellEvent::Launched { token: 1, refused: None });
    assert!(app.shell_asked().is_empty());
    let lines = log::take();
    let refused = |line: &String| line.starts_with("Activate(9) was refused");
    assert!(lines.iter().any(refused), "{lines:?}");
}

#[test]
fn files_that_the_desktop_offers_again_go_by_a_ticket() {
    let docd = StandIn::new(false);
    let file = docd.file("notes.txt", b"notes");
    let mut app = desktop();
    app.start();
    app.engine_mut().host.runtime_mut().hand_over_by(Some(docd.service.clone()));
    app.shell_asked();
    let mut offered = |data: ClipboardData| {
        // What the desktop keeps of a copy is its bytes.
        app.run(BarCommand::Offer(Arc::new(data.offer())));
        match app.shell_asked().remove(0).0 {
            ShellRequest::OfferCopy { offer, instead: Some(4) } => offer,
            other => panic!("{other:?}"),
        }
    };
    let offer = offered(ClipboardData::files([FileRef::at(&file)]));
    assert_eq!(offer.kinds(), [FILES_KIND, "text/uri-list"]);
    assert_eq!(docd.asked(), [], "a ticket is made when it is asked for");
    let ticket = String::from_utf8(offer.bytes(FILES_KIND).unwrap().get().to_vec()).unwrap();
    let taken = docd.service.take(ticket, false).unwrap();
    assert_eq!(taken[0].place(), file);
    let text = offered(ClipboardData::text("a note"));
    assert!(!text.kinds().contains(&FILES_KIND.to_owned()));
}

#[test]
fn a_key_of_the_desktop_s_is_the_person_s_and_opens_a_menu_on_its_screen() {
    let mut app = desktop();
    app.set_screens(vec![screen(1), screen(2)]);
    app.tell_shell(super_key(2));
    assert_eq!(app.windows(), 3);
    let asked = app.shell_asked();
    assert!(matches!(asked[..], [(ShellRequest::Clear, true)]), "{asked:?}");
    app.window(2);
    app.expect(Role::Label, "The menu");
    assert_eq!(app.panel_area(), at(1288.0, 352.0, 300.0, 400.0));
    // Pressing elsewhere is done with the menu, and with it alone.
    assert!(app.dismiss_panel());
    assert_eq!(app.windows(), 2);
    assert!(!app.dismiss_panel(), "the taskbar stays");
    assert_eq!(app.windows(), 2);
    app.press("Escape");
    assert_eq!(app.windows(), 2, "at Escape too");
    app.tell_shell(super_key(1));
    assert_eq!(app.windows(), 3);
    app.window(2);
    app.press("Escape");
    assert_eq!(app.windows(), 2, "a menu closes at an Escape that nothing in it took");
}

#[test]
fn a_key_of_the_desktop_s_opens_a_panel_s_menu_with_the_keyboard_in_it() {
    let mut app = desktop();
    app.tell_shell(pressed(ShellKeyKind::OrbMenu, ScreenId(1)));
    app.expect(Role::MenuItem, "Quiet");
    app.press("Down");
    app.press("Enter");
    app.expect_none(Role::MenuItem, "Quiet");
}

#[test]
fn a_menu_of_the_taskbar_s_covers_none_of_it() {
    let mut app = desktop();
    app.right_click(Role::Button, "Taller");
    app.expect(Role::MenuItem, "Quiet");
    let area = app.surfaces()[0].1.expect("the window server placed it");
    assert_eq!(area.y + area.height.cast_signed(), -2, "{area:?}");
}

#[test]
fn a_panel_lies_where_its_view_says() {
    let mut app = desktop();
    app.click(Role::Button, "Taller");
    assert_eq!(app.panel_area(), at(0.0, 740.0, 1280.0, 60.0));
    // Its lengths are the screen's, so the view counts the text size in.
    app.set_text_size(150);
    assert_eq!(app.panel_area(), at(0.0, 710.0, 1280.0, 90.0));
}

#[test]
fn a_panel_that_goes_to_another_edge_is_drawn_first_as_large_as_it_is_there() {
    let mut app = desktop().frames();
    app.settle();
    let turn = app.frame_times(|app| app.run(BarCommand::Turn));
    assert_eq!(app.panel_area(), at(0.0, 0.0, 40.0, 800.0));
    assert_eq!(turn.count(), 1, "a frame of the new view is as large as the panel was before");
}

#[test]
fn a_panel_is_blurred_behind_and_hides_as_its_view_says() {
    struct Glass(PanelManner);

    impl Component for Glass {
        type Command = BarCommand;

        fn view(&self) -> Element<BarCommand> {
            button(BarCommand::Taller).panel_manner(self.0)
        }

        fn run(&mut self, _command: BarCommand, _cx: &mut Cx<Glass>) {
            self.0 = PanelManner { blur: 400, hides: true };
        }
    }
    let shown = |screen: &shell::Screen| {
        Window::new(Glass(PanelManner::default())).panel(bar_on(screen.id))
    };
    let mut app = TestApp::new(App::new("org.dukovo.test").shell(shown));
    assert_eq!(app.panel().1, PanelManner { blur: shell::BLUR_WHOLE, hides: false });
    app.click(Role::Button, "Taller");
    assert_eq!(app.panel().1, PanelManner { blur: 400, hides: true });
}

/// A desktop with a notice on each screen that leaves its height to its view.
fn noticing() -> TestApp {
    let place = PanelPlace {
        size: (300, 0),
        edges: edge::BOTTOM | edge::LEFT,
        margin: [0, 0, 48, 8],
        reserve: 0,
    };
    let app = App::new("org.dukovo.desktop").model(Desk::default());
    TestApp::new(app.shell(move |screen| {
        let panel = Panel { layer: Layer::Top, place, ..bar_on(screen.id) };
        Window::new(Notice(Shared::of_app())).panel(panel)
    }))
}

#[test]
fn a_panel_that_leaves_its_height_is_as_high_as_its_view() {
    let mut app = noticing();
    let line = app.panel_area().size.height;
    assert_eq!(app.panel_area(), at(8.0, 752.0 - line, 300.0, line));
    app.tell_shell(windows(&["Notes", "Mail"]));
    let lines = app.panel_area().size.height;
    assert_eq!(app.panel_area(), at(8.0, 752.0 - lines, 300.0, lines));
    assert!(lines > 2.0 * line, "{line} for one line, {lines} for three");
    app.set_text_size(200);
    let large = app.panel_area().size;
    assert!(large.width == 300.0 && large.height > 1.9 * lines, "{large:?}");
}

#[test]
fn a_menu_open_over_a_panel_leaves_it_as_high_as_its_view() {
    struct Row;

    impl Component for Row {
        type Command = BarCommand;

        fn view(&self) -> Element<BarCommand> {
            button(BarCommand::Taller).context_menu(context_menu![item(BarCommand::Quiet)])
        }

        fn run(&mut self, _command: BarCommand, _cx: &mut Cx<Row>) {}
    }
    let place = PanelPlace { size: (300, 0), edges: edge::BOTTOM, margin: [0; 4], reserve: 0 };
    let shown =
        move |screen: &shell::Screen| Window::new(Row).panel(Panel { place, ..bar_on(screen.id) });
    let mut app = TestApp::new(App::new("org.dukovo.desktop").shell(shown));
    let area = app.panel_area();
    app.right_click(Role::Button, "Taller");
    app.expect(Role::MenuItem, "Quiet");
    assert_eq!(app.panel_area(), area);
}

#[test]
fn an_element_with_a_focus_ring_of_its_own_gets_no_other() {
    /// A button, whose focus only the ring shows.
    struct Page(bool);

    impl Component for Page {
        type Command = BarCommand;

        fn view(&self) -> Element<BarCommand> {
            let button = button(BarCommand::Taller).width(Length::Fixed(90.0));
            col![if self.0 { button.own_focus_ring() } else { button }].padding(20.0)
        }

        fn run(&mut self, _command: BarCommand, _cx: &mut Cx<Page>) {}
    }
    let changes = [false, true].map(|own| {
        let mut app = TestApp::showing(Page(own));
        let before = drawn(&mut app);
        app.press("Tab");
        drawn(&mut app) != before
    });
    assert_eq!(changes, [true, false]);
}

#[test]
fn neither_the_keyboard_nor_a_sign_out_takes_the_taskbar_away() {
    let mut app = desktop();
    app.tell_shell(super_key(1));
    assert_eq!(app.windows(), 2);
    app.press("Ctrl+W");
    app.press("Ctrl+Q");
    let signed_out = app.sign_out();
    assert!(signed_out.done && signed_out.unsaved.is_empty());
    assert_eq!(app.windows(), 1, "the menu is closed");
    app.expect(Role::Label, "Screen 1 of 1");
}

#[test]
fn the_keys_of_a_window_do_nothing_of_their_own_in_a_panel() {
    let mut app = desktop();
    app.tell_shell(orb_menu_key());
    app.press("Escape");
    app.press("Ctrl+Shift+P");
    assert!(app.surfaces().is_empty(), "no palette opens over the taskbar");
    app.press("F11");
    assert_eq!(app.panel_area(), at(0.0, 760.0, 1280.0, 40.0));
}

#[test]
fn a_panel_with_more_to_say_than_a_surface_has_room_for_is_as_high_as_one() {
    let mut app = noticing();
    let titles: Vec<String> = (0..2000).map(|at| format!("Window {at}")).collect();
    app.tell_shell(windows(&titles.iter().map(String::as_str).collect::<Vec<_>>()));
    // It lies on the whole of its screen, over its margin.
    assert_eq!(app.panel_area(), at(8.0, 0.0, 300.0, 752.0));
}

#[test]
fn a_panel_has_no_ground_of_its_own() {
    // The last pixel of what `app` shows, where its view draws nothing.
    let last = |mut app: TestApp| drawn(&mut app).last_chunk::<4>().copied().unwrap();
    assert_eq!(last(desktop()), [0; 4], "what lies behind shows");
    assert_eq!(last(TestApp::showing(Menu))[3], 255, "a window is opaque");
}

#[test]
fn what_is_no_window_server_starts_no_desktop() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    drop(theirs);
    let app = App::new("org.dukovo.desktop");
    let error = app.launch_as_desktop(ours).unwrap_err();
    assert_eq!(error.message(), "org.dukovo.desktop cannot start: it cannot reach the desktop");
}

/// What the desktop's model heard of the look.
struct Looks(Shared<Desk>);

impl Component for Looks {
    type Command = MenuCommand;

    fn view(&self) -> Element<MenuCommand> {
        text(format!("{:?}", self.0.get().looks)).into_element()
    }

    fn run(&mut self, _command: MenuCommand, _cx: &mut Cx<Looks>) {}
}

#[test]
fn a_model_hears_the_scheme_and_the_text_size_at_the_start_and_at_each_change_once() {
    let app = App::new("org.dukovo.desktop").model(Desk::default());
    let mut app = TestApp::new(
        app.shell(|screen| Window::new(Looks(Shared::of_app())).panel(bar_on(screen.id))),
    );
    app.set_scheme(Scheme::Light);
    app.set_text_size(100);
    app.expect(Role::Label, "[(Light, 100)]");
    app.set_text_size(150);
    app.expect(Role::Label, "[(Light, 100), (Light, 150)]");
    // What the desktop's pictures do not follow is not told of again.
    app.set_reduce_motion(true);
    app.set_screens(vec![screen(1), screen(2)]);
    app.expect(Role::Label, "[(Light, 100), (Light, 150)]");
    app.set_scheme(Scheme::HighContrast);
    app.expect(Role::Label, "[(Light, 100), (Light, 150), (HighContrast, 150)]");
}

thread_local! {
    /// The window color and its share that the swatch was last drawn in.
    static TINT: Cell<Option<(Color, f64)>> = const { Cell::new(None) };
}

struct Swatch;

struct SwatchWidget;

impl Widget<MenuCommand> for SwatchWidget {
    type Element = Swatch;

    fn build(_element: &Swatch, _cx: &mut BuildCx<'_>) -> Self {
        SwatchWidget
    }

    fn update(&mut self, _element: &Swatch, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> crate::layout::Size {
        room.fit(Size::new(10.0, 10.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {
        TINT.set(Some(shell::window_color(cx)));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, MenuCommand>, _event: &WidgetEvent) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut crate::access::Node) {}
}

impl Component for Swatch {
    type Command = MenuCommand;

    fn view(&self) -> Element<MenuCommand> {
        SwatchWidget::element(Swatch)
    }

    fn run(&mut self, _command: MenuCommand, _cx: &mut Cx<Swatch>) {}
}

#[test]
fn a_panel_is_tinted_with_the_window_color_the_person_chose() {
    let mut app = TestApp::showing(Swatch);
    drawn(&mut app);
    let WindowColor { rgb: [red, green, blue], .. } = WindowColor::default();
    assert_eq!(TINT.get(), Some((Color::rgb8(red, green, blue), 0.42)));
    let window_color = WindowColor { rgb: [200, 40, 10], intensity: 60 };
    let look = Look { window_color, text_size: 100, ..Look::default() };
    app.engine_mut().host.platform_mut().push(Event::Look(look));
    app.settle_work();
    drawn(&mut app);
    assert_eq!(TINT.get(), Some((Color::rgb8(200, 40, 10), 0.6)));
}

/// The key that gives the taskbar of the first screen the keyboard.
fn orb_menu_key() -> ShellEvent {
    pressed(ShellKeyKind::OrbMenu, ScreenId(1))
}

#[test]
fn what_a_panel_announces_is_heard_with_the_keyboard_elsewhere() {
    let mut app = desktop();
    app.expect(Role::Label, "Screen 1 of 1");
    app.tell_shell(windows(&["Notes"]));
    let asked = app.shell_asked();
    let [(ShellRequest::Say(words), false)] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!(words, "Other windows");
    // With the keyboard, the reader reads it in the panel itself.
    app.tell_shell(orb_menu_key());
    app.tell_shell(windows(&["Notes", "Mail"]));
    assert!(app.shell_asked().is_empty());
    let said = app.announcements();
    assert_eq!(said.iter().map(|said| &said.text[..]).collect::<Vec<_>>(), ["Other windows"; 2]);
}

/// Whether the panel that the test drives has the keyboard.
fn has_keyboard(app: &TestApp) -> bool {
    let engine = app.engine();
    engine.host.platform().keyboard_on() == Some(engine.window())
}

#[test]
fn escape_in_a_panel_that_stays_gives_the_keyboard_back() {
    let mut app = desktop();
    app.tell_shell(orb_menu_key());
    app.press("Escape");
    assert!(has_keyboard(&app), "the first closes the menu");
    app.press("Escape");
    assert!(!has_keyboard(&app));
    assert_eq!(app.windows(), 1, "the taskbar stays");
}

#[test]
fn a_press_lends_the_keyboard_until_what_it_opened_has_closed() {
    let mut app = desktop();
    app.give_panel_keyboard();
    app.right_click(Role::Button, "Taller");
    let on = app.engine().host.platform().keyboard_on();
    assert!(on.is_some_and(|on| on != app.engine().window()), "the menu takes the keys");
    app.press("Down");
    app.press("Enter");
    app.expect_none(Role::MenuItem, "Quiet");
    assert!(!has_keyboard(&app));
    // A press that opens nothing keeps it no longer than the button is
    // down.
    app.give_panel_keyboard();
    app.click(Role::Button, "Taller");
    assert!(!has_keyboard(&app));
}

/// A panel with a field and a button beside it, which go once it is pressed.
#[derive(Default)]
struct Answer {
    said: String,
    sent: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum AnswerCommand {
    Typed(String),
    Send,
}

impl Commands for AnswerCommand {
    fn id(&self) -> &'static str {
        match self {
            AnswerCommand::Typed(_) => "answer.typed",
            AnswerCommand::Send => "answer.send",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        let words = if *self == AnswerCommand::Send { "Send" } else { "Reply" };
        Some(Text::verbatim(words))
    }
}

impl SetsValue<String> for AnswerCommand {
    fn with_value(self, value: String) -> AnswerCommand {
        AnswerCommand::Typed(value)
    }
}

impl Component for Answer {
    type Command = AnswerCommand;

    fn view(&self) -> Element<AnswerCommand> {
        if self.sent {
            return text(Text::verbatim("Sent")).into_element();
        }
        let field = text_field(&self.said, AnswerCommand::Typed);
        row![field, button(AnswerCommand::Send)].into_element()
    }

    fn run(&mut self, command: AnswerCommand, _cx: &mut Cx<Answer>) {
        match command {
            AnswerCommand::Typed(said) => self.said = said,
            AnswerCommand::Send => self.sent = true,
        }
    }
}

#[test]
fn a_press_in_a_field_lends_the_keyboard_until_what_was_used_goes() {
    let mut app = TestApp::new(
        App::new("org.dukovo.desktop")
            .shell(|screen| Window::new(Answer::default()).panel(bar_on(screen.id))),
    );
    app.give_panel_keyboard();
    app.click(Role::TextField, "Reply");
    app.type_text("Yes");
    app.press("Tab");
    assert!(has_keyboard(&app), "the keys go on in the panel");
    app.press("Enter");
    app.expect_none(Role::TextField, "Reply");
    assert!(!has_keyboard(&app));
}

#[test]
fn a_panel_takes_the_keyboard_only_in_what_the_person_began() {
    let mut app = desktop();
    let claim = |app: &mut TestApp| {
        let engine = app.engine();
        engine.host.platform().claim(engine.window()).cloned()
    };
    app.expect(Role::Label, "Screen 1 of 1");
    assert_ne!(claim(&mut app), Some(Claim::Person));
    app.tell_shell(orb_menu_key());
    assert_eq!(claim(&mut app), Some(Claim::Person));
}

/// Pictures of the windows 0 and 1, of one that is not there and of the
/// desktop 1, side by side.
struct Pictures;

impl Component for Pictures {
    type Command = BarCommand;

    fn view(&self) -> Element<BarCommand> {
        let place = |picture: shell::WindowPicture| {
            picture.width(Length::Fixed(64.0)).height(Length::Fixed(24.0))
        };
        row![
            place(window_picture(1)),
            place(window_picture(0).strength(0.5)),
            place(window_picture(9)),
            place(desktop_picture(1)),
        ]
        .spacing(10.0)
    }

    fn run(&mut self, _command: BarCommand, _cx: &mut Cx<Pictures>) {}
}

#[test]
fn a_panel_s_pictures_are_told_with_their_places_in_the_screen_s_points() {
    let app = App::new("org.dukovo.desktop")
        .shell(|screen| Window::new(Pictures).panel(bar_on(screen.id)));
    let mut app = TestApp::new(app);
    // In the middle of the bar, which is 40 high.
    let picture = |of, x, strength| Pictured { of, place: (x, 8, 64, 24), strength };
    let desktop = |x| picture(PictureOf::Desktop(1), x, WHOLE);
    assert_eq!(app.window_pictures(), [desktop(222)], "no window is there yet");
    app.tell_shell(windows(&["Notes", "Mail"]));
    app.set_text_size(150);
    let larger = |of, x, strength| Pictured { of, place: (x, 2, 96, 36), strength };
    assert_eq!(
        app.window_pictures(),
        [
            larger(PictureOf::Window(1), 0, WHOLE),
            larger(PictureOf::Window(0), 111, 500),
            larger(PictureOf::Desktop(1), 333, WHOLE),
        ]
    );
}

/// A panel with a picture only while it is asked for.
#[derive(Default)]
struct Sometimes(bool);

impl Component for Sometimes {
    type Command = BarCommand;

    fn view(&self) -> Element<BarCommand> {
        let picture = self.0.then(|| window_picture(1).width(Length::Fixed(64.0)));
        row![picture]
    }

    fn run(&mut self, _command: BarCommand, _cx: &mut Cx<Sometimes>) {
        self.0 = !self.0;
    }
}

#[test]
fn a_tree_counts_its_pictures_so_that_one_with_none_is_not_walked() {
    let app = App::new("org.dukovo.desktop")
        .shell(|screen| Window::new(Sometimes::default()).panel(bar_on(screen.id)));
    let mut app = TestApp::new(app);
    let count = |app: &mut TestApp| {
        app.settle();
        app.engine().host.shown().tree().env().picture_widgets.get()
    };
    app.tell_shell(windows(&["Notes", "Mail"]));
    assert_eq!(count(&mut app), 0);
    app.send_as(BarCommand::Raise, crate::Origin::App);
    assert_eq!(count(&mut app), 1);
    // Another text size is another environment over the same widgets.
    app.set_text_size(150);
    assert_eq!(count(&mut app), 1);
    app.send_as(BarCommand::Raise, crate::Origin::App);
    assert_eq!(count(&mut app), 0);
    assert_eq!(app.window_pictures(), [], "the one it had is gone");
}

/// The window server hands the desktop the connection that actionsd calls it
/// over, and the app's host speaks on it as it does on one it listened for.
#[cfg(target_os = "linux")]
#[test]
fn the_connection_that_the_window_server_hands_the_desktop_is_greeted() {
    use std::io::Read as _;

    use dukui_actions_protocol::FromApp;
    use dukui_actions_protocol::frame::Frames;

    use crate::shell::Handed;

    let mut app = desktop();
    let (near, mut far) = UnixStream::pair().unwrap();
    app.tell_shell(ShellEvent::Calls(Handed::new(near.into())));
    // Read on a thread, so that a connection that says nothing fails the
    // test and does not hang it.
    let (heard, hears) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut frames, mut bytes) = (Frames::<FromApp>::default(), [0; 4096]);
        while let Ok(read @ 1..) = far.read(&mut bytes) {
            frames.take(&bytes[..read]);
            if let Ok(Some(message)) = frames.message() {
                let _ = heard.send(message);
                return;
            }
        }
    });
    let said = hears.recv_timeout(std::time::Duration::from_secs(20)).expect("a hello");
    assert!(matches!(said, FromApp::Hello { .. }), "{said:?}");
}

/// A test's stand-in gives a command with acts the serial that the window
/// server would, and shows the acts with the card.
#[test]
fn a_tests_card_holds_the_acts_and_the_yes_gives_a_serial() {
    use crate::actions::memos_app::{Memos, on_screen};

    let mut app = TestApp::new(on_screen());
    let call = app.mcp_call("memo.rename", serde_json::json!({ "memo": 1, "title": "Front" }));
    let card = app.card().expect("a card");
    assert_eq!(card.acts, [crate::DesktopAct::Show { window: 1 }]);
    app.answer_card(crate::testing::Answer::Allow);
    assert!(call.result().is_ok(), "{:?}", call.result());
    assert_eq!(Memos::title(1).as_deref(), Some("Front 1"));
}
