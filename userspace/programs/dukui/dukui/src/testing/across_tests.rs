// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags to and from other programs, driven through a test app: a note and
//! a file to drag out of a desk, and a tray that takes text and files.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use dukui_platform::{DropEffect, PicturePlace, PointerKind};
use window_protocols::drag::{FILES_KIND, FILES_TO_CHANGE};

use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
use crate::element::{Element, IntoElement};
use crate::file::FileRef;
use crate::file::service::stand_in::StandIn;
use crate::layout::Length;
use crate::testing::{Modifiers, TestApp};
use crate::{Attributes, Commands, Component, Cx, Text, col, context_menu, menu, stack, text};

#[derive(Clone, Debug, PartialEq)]
enum Desk {
    Dropped(DropData),
    Done(Option<DropOperation>),
    Opened,
    Asked(DropData),
}

impl Commands for Desk {
    fn id(&self) -> &'static str {
        match self {
            Desk::Dropped(_) => "desk.dropped",
            Desk::Done(_) => "desk.done",
            Desk::Opened => "desk.opened",
            Desk::Asked(_) => "desk.asked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

thread_local! {
    static RAN: RefCell<Vec<Desk>> = const { RefCell::new(Vec::new()) };
}

struct Window {
    file: PathBuf,
}

/// What the tray says of a drag over it.
fn words(offer: &DropOffer) -> Text {
    match offer.proposed() {
        DropOperation::Copy => Text::verbatim("Copy it here"),
        _ => Text::verbatim("Take it here"),
    }
}

impl Component for Window {
    type Command = Desk;

    fn view(&self) -> Element<Desk> {
        let label = |name| text(Text::verbatim(name)).width(Length::Fixed(120.0));
        col![
            label("Note").drag(|_: &Window| DragData::text("a note").on_done(Desk::Done)),
            label("File").drag(|window: &Window| {
                DragData::files([FileRef::at(&window.file)]).on_done(Desk::Done)
            }),
            label("Card").drag(|_: &Window| DragData::own(7_u32).on_done(Desk::Done)),
            label("Tray")
                .drop(&[DataKind::Files, DataKind::Text], Desk::Dropped)
                .drop_words(|_: &Window, offer| words(offer)),
            label("Shelf")
                .drop(&[DataKind::Image], Desk::Dropped)
                .spring_loaded(|| Desk::Opened)
                .springs_for(&[DataKind::Files]),
        ]
        .spacing(20.0)
        .into_element()
    }

    fn run(&mut self, command: Desk, _: &mut Cx<Window>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

/// What ran since it was last asked.
fn ran() -> Vec<Desk> {
    RAN.take()
}

/// The one drop that ran.
fn dropped() -> DropData {
    match &ran()[..] {
        [Desk::Dropped(data)] => data.clone(),
        other => panic!("one drop: {other:?}"),
    }
}

const NOTE: (Role, &str) = (Role::Label, "Note");
const FILE: (Role, &str) = (Role::Label, "File");
const CARD: (Role, &str) = (Role::Label, "Card");
const TRAY: (Role, &str) = (Role::Label, "Tray");
const SHELF: (Role, &str) = (Role::Label, "Shelf");

fn desk(file: PathBuf) -> TestApp {
    ran();
    TestApp::showing(Window { file })
}

/// The desk, whose files `docd` hands over.
fn served(docd: &StandIn, file: PathBuf) -> TestApp {
    let mut app = desk(file);
    app.start();
    app.engine_mut().host.runtime_mut().hand_over_by(Some(docd.service.clone()));
    app
}

#[test]
fn what_opens_under_files_stays_shut_under_anything_else() {
    let mut app = desk(PathBuf::from("/a/file"));
    app.hold_from_another_app(&ClipboardData::text("a note"), SHELF);
    app.advance(Duration::from_secs(1));
    assert_eq!(ran(), []);
    drop(app);
    let mut app = desk(PathBuf::from("/a/file"));
    app.hold_from_another_app(&ClipboardData::files([FileRef::at("/a/file")]), SHELF);
    app.advance(Duration::from_millis(500));
    assert_eq!(ran(), [], "it did not rest for long enough");
    app.advance(Duration::from_secs(1));
    assert_eq!(ran(), [Desk::Opened], "once for a rest");
}

#[test]
fn another_app_is_offered_what_it_can_read_and_its_answer_ends_the_drag() {
    let mut app = desk(PathBuf::from("/a/file"));
    let note = app.drag_to_another_app(NOTE, DropOperation::Move).expect("it is for others");
    assert_eq!(note.as_text(), Some("a note"));
    assert_eq!(ran(), [Desk::Done(Some(DropOperation::Move))]);
    // Whoever takes files moves them: there is nothing left to take away.
    let file = app.drag_to_another_app(FILE, DropOperation::Move).expect("it is for others");
    assert_eq!(file.as_files(), Some(vec![FileRef::at("/a/file")]));
    assert_eq!(ran(), [Desk::Done(Some(DropOperation::Copy))]);
    assert_eq!(app.drag_to_another_app(CARD, DropOperation::Move), None, "the app's own value");
    let to = app.middle_of(TRAY.0, TRAY.1);
    app.start_drag(CARD, to, Modifiers::NONE);
    app.settle();
    assert!(app.engine().host.platform().dragged().is_none());
}

#[test]
fn a_drag_that_is_for_others_brings_its_picture() {
    let mut app = desk(PathBuf::from("/a/file"));
    app.start_drag(NOTE, (0.0, 0.0), Modifiers::NONE);
    let out = app.engine().host.platform().dragged().expect("a drag").clone();
    assert_eq!(out.effects, [DropEffect::Move, DropEffect::Copy, DropEffect::Link]);
    assert!(!out.asks);
    let picture = out.picture.expect("a picture");
    assert_eq!((picture.width, picture.scale), (120, 1.0));
    assert_eq!(picture.pixels.len(), 120 * usize::from(picture.height) * 4);
    assert!(picture.pixels.chunks(4).any(|pixel| pixel[3] > 0), "the note is seen");
    let middle = (-60.0, -f64::from(picture.height) / 2.0);
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let (x, y) = picture.corner;
    assert!(near(x, middle.0) && near(y, middle.1), "{:?} by {middle:?}", picture.corner);
}

#[test]
fn what_another_app_drags_is_copied_here_unless_shift_moves_it() {
    let mut app = desk(PathBuf::new());
    let told = app.drag_from_another_app(&ClipboardData::text("theirs"), TRAY, Modifiers::NONE);
    assert_eq!(told, Some(DropOperation::Copy));
    let data = dropped();
    assert_eq!((data.text(), data.operation()), (Some("theirs"), DropOperation::Copy));
    let told = app.drag_from_another_app(&ClipboardData::text("theirs"), TRAY, Modifiers::SHIFT);
    assert_eq!(told, Some(DropOperation::Move));
    assert_eq!(dropped().operation(), DropOperation::Move);
    let told = app.drag_from_another_app(&ClipboardData::text("theirs"), SHELF, Modifiers::NONE);
    assert_eq!((told, ran()), (None, vec![]), "no place for text");
}

#[test]
fn another_apps_drag_that_leaves_is_forgotten_and_shows_as_it_comes_again() {
    let mut app = desk(PathBuf::new());
    let at = app.middle_of(TRAY.0, TRAY.1);
    let effects = [DropEffect::Copy];
    let platform = app.engine_mut().host.platform_mut();
    let brought = platform.drag_in(ClipboardData::text("theirs").offer(), &effects, false);
    let shown = |app: &mut TestApp, kind| {
        app.carry_drag(kind, at, Modifiers::NONE);
        app.settle();
        (app.drop_highlight().is_some(), app.drag_caption().map(|(words, _)| words))
    };
    let over = (true, Some("Copy it here".to_owned()));
    assert_eq!(shown(&mut app, PointerKind::Move), over);
    assert_eq!(app.drag_preview(), None, "the window server draws the picture");
    assert_eq!(shown(&mut app, PointerKind::Leave), (false, None));
    assert_eq!(shown(&mut app, PointerKind::Move), over);
    assert_eq!((brought.finished(), ran()), (None, vec![]));
}

#[test]
fn what_a_drop_does_is_said_beside_the_picture_that_the_window_server_draws() {
    let mut app = desk(PathBuf::new());
    let at = app.middle_of(TRAY.0, TRAY.1);
    let platform = app.engine_mut().host.platform_mut();
    platform.drag_in(ClipboardData::text("theirs").offer(), &[DropEffect::Copy], false);
    app.carry_drag(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
    let place = PicturePlace { x: -10.0, y: -20.0, width: 80.0, height: 60.0 };
    app.engine_mut().host.platform_mut().drag_picture(place);
    app.settle();
    let beside = app.engine().host.shown().tree().drag_beside().expect("where the picture is");
    assert_eq!((beside.left(), beside.top()), (at.0 - 10.0, at.1 - 20.0));
    assert_eq!((beside.width(), beside.height()), (80.0, 60.0));
    assert!(app.drag_caption().is_some(), "the words stay");
}

#[test]
fn a_drop_the_person_is_asked_about_asks_here_and_takes_nothing_from_its_app() {
    let mut app = desk(PathBuf::new());
    let at = app.middle_of(TRAY.0, TRAY.1);
    let effects = [DropEffect::Copy, DropEffect::Move];
    let platform = app.engine_mut().host.platform_mut();
    let brought = platform.drag_in(ClipboardData::text("theirs").offer(), &effects, true);
    app.carry_drag(PointerKind::Move, at, Modifiers::SHIFT);
    app.settle();
    app.engine_mut().host.platform_mut().let_go_drag();
    app.settle();
    assert!(dropped().asks());
    assert_eq!(brought.finished(), Some(Some(DropEffect::Copy)));
}

#[test]
fn files_go_from_app_to_app_by_a_ticket_and_to_be_changed_with_alt() {
    let docd = StandIn::new(true);
    let file = docd.file("notes.txt", b"notes");
    let mut app = served(&docd, file.clone());
    app.start_drag(FILE, (0.0, 0.0), Modifiers::NONE);
    let out = app.engine().host.platform().dragged().expect("a drag").offer.clone();
    assert_eq!(out.kinds(), [FILES_KIND, FILES_TO_CHANGE, "text/uri-list"]);
    assert_eq!(docd.asked(), [], "a ticket is made when it is asked for");
    app.engine_mut().host.platform_mut().cancel_drag();
    app.settle();
    ran();

    // The window server asks for the other kind when Alt was held.
    let brought = |app: &mut TestApp, asked_as: &str, held| {
        let mut offer = out.clone();
        offer.contents.retain(|content| content.mime == asked_as);
        FILES_KIND.clone_into(&mut offer.contents[0].mime);
        let at = app.middle_of(TRAY.0, TRAY.1);
        let effects = DropOperation::ALL.map(DropOperation::effect);
        let brought = app.engine_mut().host.platform_mut().drag_in(offer, &effects, false);
        app.carry_drag(PointerKind::Move, at, held);
        app.settle();
        app.engine_mut().host.platform_mut().let_go_drag();
        app.settle();
        assert_eq!(brought.finished(), Some(Some(DropEffect::Copy)));
        dropped().files().expect("files").remove(0)
    };
    let read = brought(&mut app, FILES_KIND, Modifiers::SHIFT);
    assert_eq!((read.place(), read.may_change()), (file.clone(), false));
    assert_eq!(read.read_blocking().unwrap(), b"notes");
    let changed = brought(&mut app, FILES_TO_CHANGE, Modifiers::ALT);
    assert_eq!((changed.place(), changed.may_change()), (file, true));
}

#[test]
fn files_whose_ticket_is_worth_nothing_are_not_dropped() {
    let docd = StandIn::new(true);
    let mut app = served(&docd, PathBuf::new());
    let mut data = ClipboardData::files([FileRef::at("/a/file")]).offer();
    data.contents[0].mime = FILES_KIND.to_owned();
    data.contents[0].bytes = b"ticket-9".to_vec().into();
    let at = app.middle_of(TRAY.0, TRAY.1);
    let platform = app.engine_mut().host.platform_mut();
    let brought = platform.drag_in(data, &[DropEffect::Copy], false);
    app.carry_drag(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
    app.engine_mut().host.platform_mut().let_go_drag();
    app.settle();
    assert_eq!((brought.finished(), ran()), (Some(None), vec![]));
}

#[test]
fn a_file_that_changed_since_is_dropped_as_it_is() {
    let docd = StandIn::new(false);
    let file = docd.file("notes.txt", b"notes");
    let mut app = served(&docd, file.clone());
    fs::write(&file, b"later").unwrap();
    let told = app.drag_from_another_app(
        &ClipboardData::files([FileRef::at(&file)]),
        TRAY,
        Modifiers::NONE,
    );
    assert_eq!(told, Some(DropOperation::Copy));
    let files = dropped().files().expect("files by their paths");
    assert_eq!(files[0].path(), file);
    assert_eq!(files[0].read_blocking().unwrap(), b"later");
}

/// A card that either button drags to a tray, which asks what to do with it.
struct Asking;

impl Component for Asking {
    type Command = Desk;

    fn view(&self) -> Element<Desk> {
        let label = |name| text(Text::verbatim(name)).width(Length::Fixed(120.0));
        let card = label("Card").drag(|_: &Asking| DragData::own(7_u32)).drag_with_secondary();
        col![
            card.context_menu(context_menu![menu::item(Desk::Opened)]),
            label("Tray").height(Length::Fixed(80.0)).drop(&[DataKind::own::<u32>()], Desk::Asked),
            stack![].context_menu(context_menu![menu::item(Desk::Done(None))]).id("asks"),
        ]
        .into_element()
    }

    fn run(&mut self, command: Desk, cx: &mut Cx<Asking>) {
        if let Desk::Asked(data) = &command
            && data.asks()
        {
            cx.show_drop_menu("asks", data);
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

#[test]
fn a_drop_with_the_other_button_opens_a_menu_where_it_was() {
    ran();
    let mut app = TestApp::showing(Asking);
    app.drag_with_secondary(CARD, TRAY);
    app.expect_none(Role::MenuItem, "desk-opened");
    let at = app.middle_of(TRAY.0, TRAY.1);
    let [(_, Some(menu))] = &app.surfaces()[..] else { panic!("one menu") };
    let away = (f64::from(menu.x) - at.0).hypot(f64::from(menu.y) - at.1);
    assert!(away < 6.0, "{menu:?} {at:?}");
    app.click(Role::MenuItem, "desk-done");
    assert!(matches!(&ran()[..], [Desk::Asked(_), Desk::Done(None)]));
    // With the first button nothing is asked, and a press of the other
    // alone opens the menu of what is pressed.
    app.drag(CARD, TRAY);
    assert!(app.surfaces().is_empty());
    app.right_click(CARD.0, CARD.1);
    app.expect(Role::MenuItem, "desk-opened");
}
