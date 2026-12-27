// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's windows: opening, bringing forward and closing them, what a
//! window's view says of the window, its options, the app's own window
//! commands and drags between its windows (sections 7.1 to 7.4).

use std::cell::RefCell;

use dukui_platform::{Button, DropEffect, Event, PointerKind};

use super::{Modifiers, TestApp};
use crate::access::Role;
use crate::drag::{DataKind, DragData, DropData, DropOperation};
use crate::element::{Element, IntoElement};
use crate::ids::Address;
use crate::layout::Point;
use crate::window::{FirstClick, Window, WindowId, WindowKind};
use crate::{App, Attributes, Commands, Component, Cx, Origin, Text};
use crate::{button, col, dialog, responsive, system, text};

thread_local! {
    /// What the app's components ran, in order.
    static RAN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<String> {
    RAN.with_borrow_mut(std::mem::take)
}

fn note(what: impl Into<String>) {
    RAN.with_borrow_mut(|ran| ran.push(what.into()));
}

#[derive(Clone, Debug, PartialEq)]
enum Desk {
    Open(u32),
    Owned,
    Measured,
    Game,
    CloseOne,
    FocusOne,
    Badge,
    Attention,
    Done(Option<DropOperation>),
    Frame(DropData),
}

impl Commands for Desk {
    fn id(&self) -> &'static str {
        match self {
            Desk::Open(_) => "desk.open",
            Desk::Owned => "desk.owned",
            Desk::Measured => "desk.measured",
            Desk::Game => "desk.game",
            Desk::CloseOne => "desk.close-one",
            Desk::FocusOne => "desk.focus-one",
            Desk::Badge => "desk.badge",
            Desk::Attention => "desk.attention",
            Desk::Done(_) => "desk.done",
            Desk::Frame(_) => "desk.frame",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Desk::Open(1) => "Open One",
            Desk::Open(_) => "Open Two",
            Desk::Owned => "Open Owned",
            Desk::Measured => "Open Measured",
            Desk::Game => "Open Game",
            Desk::CloseOne => "Close One",
            Desk::FocusOne => "Focus One",
            Desk::Badge => "Badge",
            Desk::Attention => "Attention",
            Desk::Done(_) => "Done",
            Desk::Frame(_) => "Frame",
        }))
    }
}

/// The app's first window: it opens books, one of each number.
#[derive(Default)]
struct Shelf {
    one: Option<WindowId>,
}

impl Component for Shelf {
    type Command = Desk;

    fn view(&self) -> Element<Desk> {
        let one_open = self.one.is_some_and(crate::system::window_is_open);
        let said = if one_open { "Book 1 is open" } else { "Book 1 is closed" };
        col![
            button(Desk::Open(1)),
            button(Desk::Open(2)),
            button(Desk::Owned),
            button(Desk::Measured),
            button(Desk::Game),
            button(Desk::CloseOne),
            button(Desk::FocusOne),
            button(Desk::Badge),
            button(Desk::Attention),
            text(Text::verbatim(said)),
            text(Text::verbatim("Photo")).drag(|_: &Shelf| {
                DragData::text("sunset").operations(&[DropOperation::Copy]).on_done(Desk::Done)
            }),
            // Of no use to another program, so it stays with the app.
            text(Text::verbatim("Card")).drag(|_: &Shelf| {
                DragData::own(7_u32).operations(&[DropOperation::Copy]).on_done(Desk::Done)
            }),
            text(Text::verbatim("Frame"))
                .drop(&[DataKind::Text, DataKind::own::<u32>()], Desk::Frame),
        ]
        .into_element()
    }

    fn run(&mut self, command: Desk, cx: &mut Cx<Shelf>) {
        match &command {
            Desk::Open(n) => {
                let id = cx.open_window(Window::new(Book::new(*n)).unique(*n));
                if *n == 1 {
                    self.one = Some(id);
                }
            }
            Desk::Owned => {
                cx.open_window(Window::new(Book::new(9)).owned());
            }
            Desk::Measured => {
                let book = Window::new(Book::new(3))
                    .min_size(200.0, 100.0)
                    .max_size(800.0, 600.0)
                    .aspect_ratio(1.5)
                    .keep_above();
                cx.open_window(book);
            }
            Desk::Game => {
                cx.open_window(Window::new(Book::new(4)).kind(WindowKind::Game));
            }
            Desk::CloseOne => {
                if let Some(one) = self.one {
                    cx.close_window_id(one);
                }
            }
            Desk::FocusOne => {
                if let Some(one) = self.one {
                    cx.focus_window(one);
                }
            }
            Desk::Badge => cx.set_badge(Some(3)),
            Desk::Attention => cx.request_attention(),
            Desk::Done(_) | Desk::Frame(_) => {}
        }
        note(format!("shelf {command:?}"));
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Page {
    Edit,
    Full(bool),
    Progress,
    /// The book's Close command, which the person's close sends.
    AskClose,
    Shut,
    Album(DropData),
    /// Opens the book's modal question.
    Ask,
}

impl Commands for Page {
    fn id(&self) -> &'static str {
        match self {
            Page::Edit => "book.edit",
            Page::Full(_) => "book.full",
            Page::Progress => "book.progress",
            Page::AskClose => "book.ask-close",
            Page::Shut => "book.shut",
            Page::Album(_) => "book.album",
            Page::Ask => "book.ask",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Page::AskClose => Attributes::new().standard("app.close"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Page::Edit => "Edit",
            Page::Full(_) => "Full",
            Page::Progress => "Progress",
            Page::AskClose => "Close Book",
            Page::Shut => "Shut",
            Page::Album(_) => "Album",
            Page::Ask => "Ask",
        }))
    }
}

/// A window the shelf opens.
struct Book {
    n: u32,
    edited: bool,
    full: bool,
    progress: Option<f64>,
    /// Whether its Close command closes it, as one with nothing to save
    /// does.
    closes: bool,
    asks: bool,
}

impl Book {
    fn new(n: u32) -> Book {
        Book { n, edited: false, full: false, progress: None, closes: false, asks: false }
    }
}

impl Component for Book {
    type Command = Page;

    fn view(&self) -> Element<Page> {
        let kinds = [DataKind::Text];
        col![
            button(Page::Edit),
            button(Page::Progress),
            button(Page::AskClose),
            button(Page::Shut),
            button(Page::Ask),
            text(Text::verbatim("Album")).drop(&kinds, Page::Album),
        ]
        .window_title(Text::data(&format!("Book {}", self.n)))
        .edited(self.edited)
        .full_screen(self.full, Page::Full)
        .taskbar_progress(self.progress)
        .dialog(self.asks.then(|| dialog(text(Text::verbatim("Sure?"))).button(Page::Shut)))
    }

    fn run(&mut self, command: Page, cx: &mut Cx<Book>) {
        note(format!("book {} {command:?}", self.n));
        match command {
            Page::Edit => self.edited = !self.edited,
            Page::Full(full) => self.full = full,
            Page::Progress => self.progress = Some(0.25),
            Page::AskClose if self.closes => cx.close_window(),
            Page::AskClose => self.closes = true,
            Page::Shut => {
                cx.announce(Text::verbatim("The book is shut"));
                cx.close_window();
            }
            Page::Ask => self.asks = true,
            Page::Album(_) => {}
        }
    }
}

fn shelf() -> TestApp {
    TestApp::new(App::new("org.dukovo.shelf").window(Shelf::default))
}

#[test]
fn a_component_opens_a_window_that_the_test_drives_by_its_place() {
    let mut app = shelf();
    assert_eq!(app.windows(), 1);
    app.click(Role::Button, "Open One");
    assert_eq!(app.windows(), 2);
    assert_eq!(app.window(1).title(), "Book 1");
    app.expect(Role::Button, "Close Book");
    app.expect_none(Role::Button, "Open One");
    let _ = app.window(0);
    app.expect(Role::Button, "Open One");
}

#[test]
fn a_unique_key_brings_its_window_forward_rather_than_opening_another() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(0);
    app.click(Role::Button, "Open One");
    assert_eq!(app.windows(), 2, "the second ask brought Book 1 forward");
    assert!(app.window_of::<Book>(&1_u32).is_some());
    assert!(app.window_of::<Book>(&2_u32).is_none());
    assert!(app.window_of::<Shelf>(&1_u32).is_none(), "the key is the component's");
    let one = app.window_of::<Book>(&1_u32).map(|_| ()).and(Some(app.engine().window()));
    assert_eq!(app.engine().host.platform().active(), one);
}

#[test]
fn focus_window_brings_the_window_forward() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(1);
    let one = app.engine().window();
    let _ = app.window(0);
    app.click(Role::Button, "Focus One");
    assert_eq!(app.engine().host.platform().active(), Some(one));
}

#[test]
fn an_owned_window_closes_with_its_owner_and_others_stay() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(0);
    app.click(Role::Button, "Open Owned");
    assert_eq!(app.windows(), 3);
    assert_eq!(app.window(2).title(), "Book 9");
    let _ = app.window(0);
    app.press("Ctrl+W");
    assert_eq!(app.windows(), 1, "the owned window closed with the shelf");
    assert_eq!(app.window(0).title(), "Book 1");
    assert!(app.is_running());
}

#[test]
fn the_persons_close_sends_the_windows_close_command_which_decides() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    ran();
    app.window(1).close();
    assert_eq!(ran(), ["book 1 AskClose"]);
    assert_eq!(app.windows(), 2, "the book kept its window, as one asking to save does");
    app.window(1).close();
    assert_eq!(ran(), ["book 1 AskClose"]);
    assert_eq!(app.windows(), 1);
}

#[test]
fn close_window_id_sends_the_close_command_as_the_persons_close_does() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(0);
    ran();
    app.click(Role::Button, "Close One");
    assert_eq!(ran(), ["shelf CloseOne", "book 1 AskClose"]);
    assert_eq!(app.windows(), 2);
}

#[test]
fn a_view_that_reads_whether_a_window_is_open_is_built_again() {
    let mut app = shelf();
    app.expect(Role::Label, "Book 1 is closed");
    app.click(Role::Button, "Open One");
    let _ = app.window(0);
    app.expect(Role::Label, "Book 1 is open");
    let _ = app.window(1);
    app.click(Role::Button, "Shut");
    let _ = app.window(0);
    app.expect(Role::Label, "Book 1 is closed");
}

#[test]
fn what_a_window_announces_as_it_closes_is_said_in_one_that_is_there() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(1);
    app.click(Role::Button, "Shut");
    let _ = app.window(0);
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["The book is shut"]);
}

#[test]
fn new_window_opens_another_window_of_the_apps_first_kind() {
    let mut app = shelf();
    app.press("Ctrl+Shift+N");
    assert_eq!(app.windows(), 2);
    let _ = app.window(1);
    app.expect(Role::Button, "Open One");
}

#[test]
fn a_single_window_app_opens_no_second_window_of_its_first_kind() {
    let mut app = TestApp::new(App::new("org.dukovo.shelf").window(Shelf::default).single_window());
    app.press("Ctrl+Shift+N");
    assert_eq!(app.windows(), 1);
}

#[test]
fn quit_sends_every_window_its_close_command() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    app.press("Ctrl+Q");
    // The shelf has no such command and closed; the book's kept it open.
    assert_eq!(ran(), ["shelf Open(1)", "book 1 AskClose"]);
    assert_eq!(app.windows(), 1);
    app.press("Ctrl+Q");
    assert!(!app.is_running());
}

#[test]
fn a_window_asked_to_close_before_its_first_frame_runs_its_close_command() {
    let mut app = shelf();
    app.settle();
    let to = app.engine().host.shown().root();
    let runtime = app.engine_mut().host.runtime_mut();
    runtime.send(Address::Instance(to), Box::new(Desk::Open(1)), Origin::Person);
    while app.engine().host.windows().len() < 2 {
        app.turn();
    }
    let _ = app.sign_out();
    assert_eq!(ran(), ["shelf Open(1)", "book 1 AskClose"]);
}

#[test]
fn f11_takes_the_window_full_screen_and_escape_brings_it_back() {
    let mut app = shelf();
    app.press("F11");
    assert!(app.window(0).is_full_screen());
    app.press("Escape");
    assert!(!app.window(0).is_full_screen());
    app.press("F11");
    app.press("F11");
    assert!(!app.window(0).is_full_screen());
}

/// A page that says whether it has the whole screen, itself and from a part
/// that is built by its room.
struct Film;

impl Component for Film {
    type Command = Desk;

    fn view(&self) -> Element<Desk> {
        let says = |part: &str| {
            let has = if system::is_full_screen() { "has" } else { "lacks" };
            text(Text::data(&format!("The {part} {has} the screen")))
        };
        col![says("page"), responsive(move |_: &Film, _| says("part").into_element())]
    }

    fn run(&mut self, _: Desk, _: &mut Cx<Self>) {}
}

#[test]
fn a_view_says_whether_its_window_is_full_screen_and_is_built_again_when_that_changes() {
    let mut app = TestApp::showing(Film);
    for (key, has) in [(None, "lacks"), (Some("F11"), "has"), (Some("Escape"), "lacks")] {
        key.into_iter().for_each(|key| app.press(key));
        for part in ["page", "part"] {
            app.expect(Role::Label, &format!("The {part} {has} the screen"));
        }
    }
}

#[test]
fn a_view_that_keeps_full_screen_is_sent_its_command_and_says_the_state() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(1);
    ran();
    app.press("F11");
    assert_eq!(ran(), ["book 1 Full(true)"]);
    assert!(app.window(1).is_full_screen());
    app.press("Escape");
    assert_eq!(ran(), ["book 1 Full(false)"]);
    assert!(!app.window(1).is_full_screen());
}

#[test]
fn the_view_titles_the_window_marks_it_edited_and_shows_its_progress() {
    let mut app = shelf();
    app.click(Role::Button, "Open Two");
    assert_eq!(app.window(1).title(), "Book 2");
    assert!(!app.window(1).is_edited());
    app.click(Role::Button, "Edit");
    assert!(app.window(1).is_edited());
    assert_eq!(app.window(1).taskbar_progress(), None);
    app.click(Role::Button, "Progress");
    assert_eq!(app.window(1).taskbar_progress(), Some(0.25));
}

#[test]
fn a_window_opens_with_its_limits_shape_and_keep_above() {
    let mut app = shelf();
    app.click(Role::Button, "Open Measured");
    let window = app.window(1);
    let limits = window.limits();
    assert_eq!(limits.min, Some(dukui_platform::Size { width: 200, height: 100 }));
    assert_eq!(limits.max, Some(dukui_platform::Size { width: 800, height: 600 }));
    assert_eq!(limits.aspect, Some(1.5));
    assert!(window.is_above());
}

#[test]
fn a_games_window_opens_full_screen() {
    let mut app = shelf();
    app.click(Role::Button, "Open Game");
    assert!(app.window(1).is_full_screen());
    app.press("Escape");
    assert!(!app.window(1).is_full_screen());
}

/// windowd has no size for such a window to go back to.
#[test]
fn a_window_that_opened_full_screen_leaves_it_at_the_size_it_would_have_opened_at() {
    let mut app = shelf();
    app.click(Role::Button, "Open Game");
    let full = app.window(1).size();
    app.press("F11");
    let own = app.window(1).size();
    assert_ne!(own, full);
    app.press("F11");
    assert_eq!(app.window(1).size(), full);
    app.press("F11");
    assert_eq!(app.window(1).size(), own);
}

#[test]
fn the_badge_and_the_attention_are_kept_for_the_taskbar_until_the_person_comes() {
    let mut app = shelf();
    assert_eq!(app.badge(), None);
    app.click(Role::Button, "Badge");
    assert_eq!(app.badge(), Some(3));
    app.click(Role::Button, "Attention");
    assert!(app.attention());
    app.settle();
    let window = app.engine().window();
    let taskbar = app.engine().host.platform();
    assert_eq!((taskbar.badge(), taskbar.on_taskbar(window).1), (3, true));
    app.engine_mut().host.platform_mut().push(Event::Focus { window, focused: true });
    app.settle();
    assert!(!app.attention());
}

/// The shelf and Book 1, with the shelf driven and nothing run yet.
fn shelf_and_book() -> TestApp {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(0);
    ran();
    app
}

const PHOTO: (Role, &str) = (Role::Label, "Photo");
const ALBUM: (Role, &str) = (Role::Label, "Album");

/// The pointer moves to the middle of `to` in the driven window.
fn point_at(app: &mut TestApp, to: (Role, &str)) {
    let at = app.middle_of(to.0, to.1);
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
}

/// The person lets the primary button go at the middle of `to`.
fn let_go_at(app: &mut TestApp, to: (Role, &str)) {
    let at = app.middle_of(to.0, to.1);
    let up = PointerKind::Button { button: Button::Primary, pressed: false };
    app.pointer(up, at, Modifiers::NONE);
    app.settle();
}

fn drop_effect(app: &mut TestApp) -> Option<DropEffect> {
    app.engine().host.platform().drop_effect()
}

#[test]
fn a_drag_leaves_its_window_and_drops_in_another_of_the_apps() {
    let mut app = shelf_and_book();
    app.drag_to_window(PHOTO, 1, ALBUM);
    let ran = ran();
    assert!(ran.iter().any(|ran| ran.starts_with("book 1 Album(")), "{ran:?}");
    assert!(ran.contains(&"shelf Done(Some(Copy))".to_owned()), "{ran:?}");
    assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Copy)));
}

#[test]
fn a_drags_preview_shows_in_the_window_the_drag_is_over_alone() {
    let mut app = shelf_and_book();
    app.start_drag_away(PHOTO);
    let size = app.drag_preview().expect("the shelf shows the photo").size;
    let _ = app.window(1);
    assert_eq!(app.drag_preview(), None);
    point_at(&mut app, ALBUM);
    let preview = app.drag_preview().expect("the book shows the photo");
    assert_eq!(preview.size, size);
    let (x, y) = app.middle_of(ALBUM.0, ALBUM.1);
    assert!(preview.contains(Point::new(x, y)), "{preview:?} is not at {x}, {y}");
    assert!(app.drop_highlight().is_some());
    let _ = app.window(0);
    assert_eq!(app.drag_preview(), None);
    // Back in the window it began in, it shows there again.
    point_at(&mut app, PHOTO);
    assert!(app.drag_preview().is_some());
    let _ = app.window(1);
    assert_eq!((app.drag_preview(), app.drop_highlight()), (None, None));
}

#[test]
fn the_window_server_shows_what_a_drop_would_do_where_the_drag_is() {
    let mut app = shelf_and_book();
    app.start_drag_away(PHOTO);
    assert_eq!(drop_effect(&mut app), None);
    let _ = app.window(1);
    point_at(&mut app, ALBUM);
    assert_eq!(drop_effect(&mut app), Some(DropEffect::Copy));
    point_at(&mut app, (Role::Button, "Edit"));
    assert_eq!(drop_effect(&mut app), None);
}

#[test]
fn the_modifiers_held_during_a_drag_reach_the_window_it_is_over() {
    let mut app = shelf_and_book();
    app.start_drag_away(PHOTO);
    let _ = app.window(1);
    point_at(&mut app, ALBUM);
    // The keyboard is the shelf's still, which was pressed on. A photo is
    // only copied, so a move asked for by Shift is refused.
    let _ = app.window(0);
    app.hold_modifiers(Modifiers::SHIFT);
    assert_eq!(drop_effect(&mut app), None);
    app.hold_modifiers(Modifiers::CTRL);
    assert_eq!(drop_effect(&mut app), Some(DropEffect::Copy));
}

#[test]
fn a_drag_let_go_where_no_window_of_the_app_is_drops_nothing() {
    let mut app = shelf_and_book();
    app.drag_out_and_drop_nowhere(PHOTO);
    assert_eq!(ran(), ["shelf Done(None)"]);
}

#[test]
fn a_drag_over_a_window_that_refuses_it_or_that_it_left_tells_its_source_once() {
    let mut app = shelf_and_book();
    app.drag_to_window(PHOTO, 1, (Role::Button, "Edit"));
    assert_eq!(ran(), ["shelf Done(None)"]);
    let _ = app.window(0);
    app.start_drag_away(PHOTO);
    let _ = app.window(1);
    point_at(&mut app, ALBUM);
    app.pointer(PointerKind::Move, (-5.0, -5.0), Modifiers::NONE);
    let_go_at(&mut app, ALBUM);
    assert_eq!(ran(), ["shelf Done(None)"]);
}

#[test]
fn a_drag_that_comes_back_to_its_window_drops_there() {
    let mut app = shelf_and_book();
    app.start_drag_away(PHOTO);
    let _ = app.window(1);
    point_at(&mut app, ALBUM);
    let _ = app.window(0);
    point_at(&mut app, (Role::Label, "Frame"));
    let_go_at(&mut app, (Role::Label, "Frame"));
    let ran = ran();
    assert!(ran.iter().any(|ran| ran.starts_with("shelf Frame(")), "{ran:?}");
    assert!(ran.contains(&"shelf Done(Some(Copy))".to_owned()), "{ran:?}");
}

#[test]
fn escape_ends_a_drag_the_window_server_carries() {
    let mut app = shelf_and_book();
    app.start_drag_away(PHOTO);
    let _ = app.window(1);
    point_at(&mut app, ALBUM);
    app.press("Escape");
    assert_eq!(ran(), ["shelf Done(None)"]);
    assert_eq!(app.engine().host.platform().dragging(), None);
    assert_eq!((app.drag_preview(), app.drop_highlight()), (None, None));
}

#[test]
fn a_drag_whose_window_closes_ends_windowd_s_drag_and_drops_nothing() {
    let mut app = shelf_and_book();
    app.start_drag_away(PHOTO);
    let _ = app.window(1);
    point_at(&mut app, ALBUM);
    let _ = app.window(0);
    app.press("Ctrl+W");
    assert_eq!(app.windows(), 1);
    assert_eq!(app.engine().host.platform().dragging(), None);
    assert_eq!((app.drag_preview(), app.drop_highlight()), (None, None));
    // The next press in the book is a press, with no drag to take it.
    ran();
    app.click(Role::Button, "Edit");
    assert_eq!(ran(), ["book 1 Edit"]);
}

#[test]
fn a_drag_goes_on_when_the_window_it_is_over_closes() {
    let mut app = shelf_and_book();
    app.start_drag_away(PHOTO);
    let _ = app.window(1);
    point_at(&mut app, ALBUM);
    app.press("Ctrl+W");
    app.press("Ctrl+W");
    assert_eq!(app.windows(), 1);
    ran();
    point_at(&mut app, (Role::Label, "Frame"));
    let_go_at(&mut app, (Role::Label, "Frame"));
    assert!(ran().contains(&"shelf Done(Some(Copy))".to_owned()));
}

#[test]
fn a_window_behind_its_modal_dialog_takes_no_drop() {
    let mut app = shelf_and_book();
    let _ = app.window(1);
    let album = app.middle_of(ALBUM.0, ALBUM.1);
    app.click(Role::Button, "Ask");
    let _ = app.window(0);
    ran();
    app.start_drag_away(PHOTO);
    let _ = app.window(1);
    app.pointer(PointerKind::Move, album, Modifiers::NONE);
    app.settle();
    assert_eq!(drop_effect(&mut app), None);
    assert_eq!((app.drag_preview(), app.drop_highlight()), (None, None));
    app.drop_at(album, Modifiers::NONE);
    assert_eq!(ran(), ["shelf Done(None)"]);
}

#[test]
fn a_window_that_opens_during_a_drag_can_take_it() {
    const CARD: (Role, &str) = (Role::Label, "Card");
    let mut app = shelf();
    app.start_drag(CARD, (0.0, 0.0), Modifiers::NONE);
    app.settle();
    assert_eq!(app.engine().host.platform().dragging(), None, "the app has one window open");
    app.press("Ctrl+Shift+N");
    assert_eq!(app.windows(), 2);
    let _ = app.window(0);
    point_at(&mut app, CARD);
    assert!(app.engine().host.platform().dragging().is_some());
    let _ = app.window(1);
    ran();
    point_at(&mut app, (Role::Label, "Frame"));
    let_go_at(&mut app, (Role::Label, "Frame"));
    assert!(ran().contains(&"shelf Done(Some(Copy))".to_owned()));
}

#[test]
fn a_window_that_cannot_be_reached_is_not_listed() {
    let mut app = shelf();
    app.click(Role::Button, "Open One");
    let _ = app.window(1);
    app.click(Role::Button, "Shut");
    assert!(app.window_of::<Book>(&1_u32).is_none());
    assert_eq!(app.windows(), 1);
}

/// The app's count, which its windows show.
#[derive(Default)]
struct Tally {
    n: u32,
}

#[derive(Clone, Debug, PartialEq)]
enum TallyCommand {
    Add,
}

impl Commands for TallyCommand {
    fn id(&self) -> &'static str {
        "tally.add"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl crate::ModelCommands for TallyCommand {
    type Model = Tally;
}

impl crate::Model for Tally {
    type Command = TallyCommand;

    fn run(&mut self, _: TallyCommand, _: &mut crate::ModelCx<Tally>) {
        self.n += 1;
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Count {
    Add,
    Watch,
}

impl Commands for Count {
    fn id(&self) -> &'static str {
        match self {
            Count::Add => "count.add",
            Count::Watch => "count.watch",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Count::Add => "Add",
            Count::Watch => "Watch",
        }))
    }
}

/// The window that counts, and opens a window that watches the count.
struct Counter {
    tally: crate::Shared<Tally>,
}

impl Component for Counter {
    type Command = Count;

    fn view(&self) -> Element<Count> {
        col![button(Count::Add), button(Count::Watch)].into_element()
    }

    fn run(&mut self, command: Count, cx: &mut Cx<Counter>) {
        match command {
            Count::Add => {
                cx.send(&self.tally, TallyCommand::Add);
            }
            Count::Watch => {
                cx.open_window(Watcher { tally: self.tally.clone() });
            }
        }
    }
}

/// A window titled with the count.
struct Watcher {
    tally: crate::Shared<Tally>,
}

impl Component for Watcher {
    type Command = Count;

    fn view(&self) -> Element<Count> {
        let n = self.tally.get().n;
        text(Text::verbatim("Watching")).window_title(Text::data(&format!("Seen {n}")))
    }

    fn run(&mut self, _: Count, _: &mut Cx<Watcher>) {}
}

#[test]
fn a_hidden_window_still_tells_its_title_when_its_view_changes() {
    let app = App::new("org.dukovo.tally")
        .model(Tally::default())
        .window(|| Counter { tally: crate::Shared::of_app() });
    let mut app = TestApp::new(app);
    app.click(Role::Button, "Watch");
    assert_eq!(app.window(1).title(), "Seen 0");
    let watcher = app.engine().window();
    let hidden = dukui_platform::WindowState { suspended: true, ..Default::default() };
    let configure =
        Event::Configure { window: watcher, size: None, state: hidden, scale: 1.0, serial: None };
    app.engine_mut().host.platform_mut().push(configure);
    app.settle();
    let _ = app.window(0);
    app.click(Role::Button, "Add");
    assert_eq!(app.window(1).title(), "Seen 1", "read once a second at most");
}

/// The shelf in a window whose first click does what `does` says, behind
/// another program's window.
fn shelf_behind(does: FirstClick) -> TestApp {
    let shelf = move || Window::new(Book::new(1)).first_click(does);
    let mut app = TestApp::new(App::new("org.dukovo.shelf").window(shelf));
    app.click(Role::Button, "Edit");
    app.tap(Role::Button, "Edit");
    assert_eq!(ran().len(), 2, "a window that just opened takes each press");
    app.window(0).set_focused(false);
    app
}

#[test]
fn the_click_that_brings_a_window_back_does_nothing_else_where_the_app_says_so() {
    let mut app = shelf_behind(FirstClick::Ignored);
    app.click(Role::Button, "Edit");
    assert_eq!(ran(), [""; 0]);
    app.click(Role::Button, "Edit");
    assert_eq!(ran().len(), 1, "the next one acts");

    app.window(0).set_focused(false);
    app.tap(Role::Button, "Edit");
    assert_eq!(ran(), [""; 0], "a finger's touch is a press");
    app.tap(Role::Button, "Edit");
    assert_eq!(ran().len(), 1);
}

#[test]
fn a_click_after_the_person_came_back_by_keyboard_acts() {
    let mut app = shelf_behind(FirstClick::Ignored);
    app.window(0).set_focused(true);
    app.click(Role::Button, "Edit");
    assert_eq!(ran().len(), 1);
}

#[test]
fn a_click_that_brings_a_window_back_acts_in_every_other_window() {
    let mut app = shelf_behind(FirstClick::Acts);
    app.click(Role::Button, "Edit");
    assert_eq!(ran().len(), 1);
}
