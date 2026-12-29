// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The drag session, driven through a test app: a photo dragged onto an
//! album beside a trash that takes the same kinds.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use dukui_platform::{Button, CursorShape, PointerKind};

use super::propose;
use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::collection::Place;
use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
use crate::element::{Element, IntoElement};
use crate::layout::Length;
use crate::testing::{Modifiers, TestApp};
use crate::{Attributes, Commands, Component, Cx, Text, row, text};

#[derive(Clone, Debug, PartialEq)]
enum PhotoCommand {
    Album(DropData),
    Trash(DropData),
    Bin(DropData),
    Done(Option<DropOperation>),
    Outside,
}

impl Commands for PhotoCommand {
    fn id(&self) -> &'static str {
        match self {
            PhotoCommand::Album(_) => "photos.album",
            PhotoCommand::Trash(_) => "photos.trash",
            PhotoCommand::Bin(_) => "photos.bin",
            PhotoCommand::Done(_) => "photos.done",
            PhotoCommand::Outside => "photos.outside",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PhotoCommand::Trash(_) => Attributes::new().confirm(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        let PhotoCommand::Trash(_) = self else { return None };
        Some(Text::message_in(
            "test-photos-trash",
            "test-photos-trash = Trash\n    .confirm = Move the photo to the trash?\n",
        ))
    }
}

/// How the photo offers its text.
#[derive(Clone, Copy, PartialEq)]
enum Later {
    /// Held now.
    No,
    /// Made by a `later` task.
    Made,
    /// By a `later` task that fails to find the file.
    Fails,
    /// By a `later` task that panics.
    Panics,
    /// Nothing at all: the press is not to be dragged.
    Nothing,
}

thread_local! {
    /// Each offer the album's `accepts` was asked about.
    static OFFERS: RefCell<Vec<DropOffer>> = const { RefCell::new(Vec::new()) };
    /// What the component was sent, in order.
    static SENT: RefCell<Vec<PhotoCommand>> = const { RefCell::new(Vec::new()) };
}

/// A photo that drags its name and its number, an album that takes them,
/// and a trash that takes the same.
struct Photos {
    source_allows: Vec<DropOperation>,
    album_supports: Vec<DropOperation>,
    album_accepts: bool,
    /// Whether the album is outlined under a drag.
    album_marked: bool,
    later: Later,
    /// Whether the drag carries the app's own value alone, which keeps it in
    /// its window while that is the only one.
    own_alone: bool,
    /// Whether all of it stands in the title bar.
    in_title_bar: bool,
    /// How many times the `later` task ran.
    made: Arc<AtomicUsize>,
}

impl Default for Photos {
    fn default() -> Photos {
        Photos {
            source_allows: DropOperation::ALL.to_vec(),
            album_supports: DropOperation::ALL.to_vec(),
            album_accepts: true,
            album_marked: true,
            later: Later::No,
            own_alone: false,
            in_title_bar: false,
            made: Arc::default(),
        }
    }
}

impl Photos {
    fn drag_photo(&self) -> DragData {
        let made = Arc::clone(&self.made);
        let later = self.later;
        let data = match later {
            Later::No => DragData::text("sunset"),
            Later::Nothing => return DragData::nothing(),
            Later::Made | Later::Fails | Later::Panics => {
                DragData::later(&[DataKind::Text], move || {
                    made.fetch_add(1, Ordering::SeqCst);
                    match later {
                        Later::Fails => Err(std::io::Error::from_raw_os_error(2)),
                        Later::Panics => panic!("the export broke"),
                        _ => Ok(ClipboardData::text("sunset, exported")),
                    }
                })
            }
        };
        let data =
            if self.own_alone { DragData::own(7_u64) } else { data.and(DragData::own(7_u64)) };
        data.count(3)
            .operations(&self.source_allows)
            .on_done(PhotoCommand::Done)
            .on_dropped_outside(|| PhotoCommand::Outside)
    }

    fn can_drop(&self, offer: &DropOffer) -> Option<DropOperation> {
        OFFERS.with_borrow_mut(|offers| offers.push(offer.clone()));
        self.album_accepts.then_some(offer.proposed())
    }
}

impl Component for Photos {
    type Command = PhotoCommand;

    fn view(&self) -> Element<PhotoCommand> {
        let kinds = [DataKind::Text, DataKind::own::<u64>()];
        let album = text(Text::verbatim("Album"))
            .tooltip(Text::verbatim("Photos to share"))
            .drop(&kinds, PhotoCommand::Album)
            .operations(&self.album_supports)
            .accepts(Photos::can_drop);
        let all = row![
            text(Text::verbatim("Photo")).drag(Photos::drag_photo),
            if self.album_marked { album } else { album.drop_unmarked() },
            text(Text::verbatim("Trash")).drop(&kinds, PhotoCommand::Trash),
            text(Text::verbatim("Nowhere")),
            // A target the reader has no name for, 40 by 20 after the
            // spacing past "Nowhere".
            crate::layout::spacer()
                .width(Length::Fixed(40.0))
                .height(Length::Fixed(20.0))
                .drop(&kinds, PhotoCommand::Bin),
        ]
        .spacing(40.0)
        .into_element();
        if self.in_title_bar { crate::layout::spacer().title_bar(all) } else { all }
    }

    fn run(&mut self, command: PhotoCommand, _: &mut Cx<Photos>) {
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

fn sent() -> Vec<PhotoCommand> {
    SENT.with_borrow(Clone::clone)
}

fn dropped() -> Vec<DropData> {
    sent()
        .into_iter()
        .filter_map(|command| match command {
            PhotoCommand::Album(data) | PhotoCommand::Trash(data) | PhotoCommand::Bin(data) => {
                Some(data)
            }
            PhotoCommand::Done(_) | PhotoCommand::Outside => None,
        })
        .collect()
}

fn told() -> Vec<Option<DropOperation>> {
    let told = sent().into_iter().filter_map(|command| match command {
        PhotoCommand::Done(operation) => Some(operation),
        _ => None,
    });
    told.collect()
}

const PHOTO: (Role, &str) = (Role::Label, "Photo");
const ALBUM: (Role, &str) = (Role::Label, "Album");
const NOWHERE: (Role, &str) = (Role::Label, "Nowhere");

#[test]
fn a_drop_serves_the_data_once_to_the_target_alone_and_tells_the_source() {
    let mut app = TestApp::showing(Photos::default());
    app.drag(PHOTO, ALBUM);
    let commands = sent();
    assert_eq!(commands.len(), 2, "one drop and one answer: {commands:?}");
    let PhotoCommand::Album(data) = &commands[0] else { panic!("the album gets it: {commands:?}") };
    assert_eq!(data.text(), Some("sunset"));
    assert_eq!(data.own::<u64>(), Some(7));
    assert_eq!(data.operation(), DropOperation::Move);
    assert_eq!(data.place::<u64, ()>(), Place::End);
    assert_eq!(told(), [Some(DropOperation::Move)]);
    assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Move)));
}

#[test]
fn what_stands_in_the_title_bar_is_dragged_and_takes_drops() {
    let mut app = TestApp::showing(Photos { in_title_bar: true, ..Photos::default() });
    app.drag(PHOTO, ALBUM);
    assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Move)));
    assert_eq!(dropped().len(), 1);
}

#[test]
fn a_press_that_offers_nothing_never_becomes_a_drag() {
    let mut app = TestApp::showing(Photos { later: Later::Nothing, ..Photos::default() });
    app.drag(PHOTO, ALBUM);
    assert_eq!(app.drag_outcome(), None);
    assert!(sent().is_empty(), "nothing is dropped and nothing is done: {:?}", sent());
}

#[test]
fn accepts_sees_the_kinds_the_place_the_operation_and_the_modifiers_and_no_data() {
    let mut app = TestApp::showing(Photos::default());
    app.drag_with(PHOTO, ALBUM, Modifiers::CTRL);
    let offers = OFFERS.with_borrow(Clone::clone);
    let offer = offers.last().expect("the album was asked");
    assert_eq!(offer.kinds(), [DataKind::Text, DataKind::own::<u64>()]);
    assert_eq!(offer.place::<u64, ()>(), Place::End);
    assert_eq!(offer.proposed(), DropOperation::Copy);
    assert!(offer.modifiers().control && !offer.modifiers().shift);
    assert!(dropped().iter().all(|data| data.operation() == DropOperation::Copy));
}

#[test]
fn the_modifiers_propose_copy_move_and_link_within_what_both_sides_allow() {
    let all = DropOperation::ALL;
    let held = |control, shift| dukui_platform::Modifiers {
        control,
        shift,
        ..dukui_platform::Modifiers::default()
    };
    assert_eq!(propose(held(false, false), (&all, false), &all), Some(DropOperation::Move));
    assert_eq!(propose(held(true, false), (&all, false), &all), Some(DropOperation::Copy));
    assert_eq!(propose(held(false, true), (&all, false), &all), Some(DropOperation::Move));
    assert_eq!(propose(held(true, true), (&all, false), &all), Some(DropOperation::Link));
    let copies = [DropOperation::Copy];
    assert_eq!(propose(held(false, false), (&all, false), &copies), Some(DropOperation::Copy));
    assert_eq!(
        propose(held(false, true), (&copies, false), &all),
        None,
        "a move the source refuses"
    );
    assert_eq!(propose(held(true, true), (&all, false), &[DropOperation::Move]), None);
    let brought = |held, source: &[DropOperation]| propose(held, (source, true), &all);
    assert_eq!(brought(held(false, false), &all), Some(DropOperation::Copy), "another program's");
    assert_eq!(brought(held(false, true), &all), Some(DropOperation::Move));
    assert_eq!(brought(held(false, false), &[DropOperation::Move]), Some(DropOperation::Move));
}

#[test]
fn a_drag_with_ctrl_and_shift_links() {
    let mut app = TestApp::showing(Photos::default());
    app.drag_with(PHOTO, ALBUM, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Link)));
    assert!(dropped().iter().all(|data| data.operation() == DropOperation::Link));
}

#[test]
fn an_operation_one_side_refuses_makes_nothing_and_a_plain_drag_takes_what_both_allow() {
    let copies_only = Photos { album_supports: vec![DropOperation::Copy], ..Photos::default() };
    let mut app = TestApp::showing(copies_only);
    app.drag_with(PHOTO, ALBUM, Modifiers::SHIFT);
    assert!(dropped().is_empty());
    assert_eq!(told(), [None]);
    app.drag(PHOTO, ALBUM);
    assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Copy)), "a plain drag copies there");
}

#[test]
fn a_place_that_refuses_makes_nothing_and_tells_the_source_none() {
    let mut app = TestApp::showing(Photos { album_accepts: false, ..Photos::default() });
    app.drag(PHOTO, ALBUM);
    assert!(dropped().is_empty());
    assert_eq!(told(), [None]);
    assert!(!OFFERS.with_borrow(Vec::is_empty), "the album was asked");
}

#[test]
fn a_release_where_nothing_takes_drops_cancels() {
    let mut app = TestApp::showing(Photos::default());
    app.drag(PHOTO, NOWHERE);
    assert!(dropped().is_empty());
    assert_eq!(app.drag_outcome(), Some(None));
}

#[test]
fn a_drag_let_go_outside_the_windows_tells_the_source_so() {
    for own_alone in [true, false] {
        SENT.with_borrow_mut(Vec::clear);
        let mut app = TestApp::showing(Photos { own_alone, ..Photos::default() });
        app.drag(PHOTO, NOWHERE);
        assert_eq!(told(), [None]);
        assert!(!sent().contains(&PhotoCommand::Outside), "let go on a window of its own");
        SENT.with_borrow_mut(Vec::clear);
        let from = app.middle_of(PHOTO.0, PHOTO.1);
        let primary = |pressed| PointerKind::Button { button: Button::Primary, pressed };
        app.pointer(PointerKind::Move, from, Modifiers::NONE);
        app.pointer(primary(true), from, Modifiers::NONE);
        app.pointer(PointerKind::Move, (-20.0, -20.0), Modifiers::NONE);
        app.pointer(primary(false), (-20.0, -20.0), Modifiers::NONE);
        app.settle();
        assert_eq!(sent(), [PhotoCommand::Done(None), PhotoCommand::Outside], "{own_alone}");
    }
}

#[test]
fn escape_cancels_a_drag_and_tells_the_source_none() {
    let mut app = TestApp::showing(Photos::default());
    let (from, to) = (app.middle_of(PHOTO.0, PHOTO.1), app.middle_of(ALBUM.0, ALBUM.1));
    let primary = |pressed| PointerKind::Button { button: Button::Primary, pressed };
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(primary(true), from, Modifiers::NONE);
    app.pointer(PointerKind::Move, to, Modifiers::NONE);
    app.press("Escape");
    app.pointer(primary(false), to, Modifiers::NONE);
    app.settle();
    assert!(dropped().is_empty());
    assert_eq!(told(), [None]);
    assert!(!sent().contains(&PhotoCommand::Outside), "a drag given up was let go nowhere");
}

#[test]
fn later_data_is_made_only_after_a_drop_and_never_for_a_cancel() {
    let photos = Photos { later: Later::Made, ..Photos::default() };
    let made = Arc::clone(&photos.made);
    let mut app = TestApp::showing(photos);
    app.drag(PHOTO, NOWHERE);
    assert_eq!(made.load(Ordering::SeqCst), 0, "a canceled drag makes nothing");
    app.drag(PHOTO, ALBUM);
    assert_eq!(made.load(Ordering::SeqCst), 1);
    let dropped = dropped();
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].text(), Some("sunset, exported"));
    assert_eq!(told(), [None, Some(DropOperation::Move)]);
}

#[test]
fn the_reader_hears_the_start_of_a_drag_and_where_it_went() {
    let mut app = TestApp::showing(Photos::default());
    app.drag(PHOTO, ALBUM);
    let heard: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(heard, ["Dragging 3 items", "Moved 3 items to Album"]);
}

#[test]
fn a_value_of_the_apps_own_never_reaches_the_clipboard_or_the_platform() {
    let own = DataKind::own::<u64>();
    assert!(own.mimes().is_empty(), "no other program is offered its kind");
    let held = vec!["text/plain".to_owned(), "application/x-dukui-own".to_owned()];
    assert_eq!(crate::clipboard::pick(&held, &[own]), None, "no paste reads it");
    let mut app = TestApp::showing(Photos::default());
    app.drag(PHOTO, ALBUM);
    assert_eq!(app.clipboard(), None, "the drag put nothing on the clipboard");
}

const TRASH: (Role, &str) = (Role::Label, "Trash");

fn primary(pressed: bool) -> PointerKind {
    PointerKind::Button { button: Button::Primary, pressed }
}

fn heard(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|said| said.text).collect()
}

/// Presses the photo, moves past the distance that starts a drag and on
/// to `to`'s middle, and leaves the button down.
fn hold_over(app: &mut TestApp, to: (Role, &str)) -> (f64, f64) {
    let (from, at) = (app.middle_of(PHOTO.0, PHOTO.1), app.middle_of(to.0, to.1));
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(primary(true), from, Modifiers::NONE);
    app.pointer(PointerKind::Move, (from.0 + 12.0, from.1), Modifiers::NONE);
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
    at
}

#[test]
fn no_tooltip_shows_while_something_is_dragged() {
    let mut app = TestApp::showing(Photos::default());
    let at = hold_over(&mut app, ALBUM);
    app.advance(Duration::from_secs(1));
    assert!(app.surfaces().is_empty(), "what the drop does is said, not what the album is");
    app.pointer(primary(false), at, Modifiers::NONE);
    app.settle();
    app.hover(ALBUM.0, ALBUM.1);
    app.advance(Duration::from_secs(1));
    assert_eq!(app.surfaces().len(), 1, "it is pointed at again");
}

#[test]
fn a_drop_whose_command_asks_first_runs_only_once_the_person_says_yes() {
    let mut app = TestApp::showing(Photos::default());
    app.drag(PHOTO, TRASH);
    assert!(sent().is_empty(), "nothing is trashed or told before the answer: {:?}", sent());
    assert_eq!(app.drag_outcome(), None, "the source waits for the answer");
    assert_eq!(heard(&mut app), ["Dragging 3 items"], "the reader waits for the answer too");
    app.find(Role::Heading, "Move the photo to the trash?");
    app.click(Role::Button, "Trash");
    assert!(
        matches!(
            sent()[..],
            [PhotoCommand::Trash(_), PhotoCommand::Done(Some(DropOperation::Move))]
        ),
        "{:?}",
        sent()
    );
    assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Move)));
    assert_eq!(heard(&mut app).last().map(String::as_str), Some("Moved 3 items to Trash"));
}

#[test]
fn a_drop_the_person_says_no_to_makes_nothing_and_tells_the_source_none() {
    let mut app = TestApp::showing(Photos::default());
    app.drag(PHOTO, TRASH);
    app.click(Role::Button, "Cancel");
    assert!(dropped().is_empty(), "nothing is trashed: {:?}", sent());
    assert_eq!(told(), [None]);
    assert_eq!(app.drag_outcome(), Some(None));
    assert_eq!(heard(&mut app), ["Dragging 3 items", "Drag canceled"]);
}

#[test]
fn the_pointer_shape_is_the_default_again_after_a_drop() {
    let mut app = TestApp::showing(Photos::default());
    app.drag(PHOTO, ALBUM);
    assert_eq!(app.pointer_shape(), Some(CursorShape::Default));
}

#[test]
fn a_target_is_outlined_under_a_drag_unless_it_is_unmarked() {
    for album_marked in [true, false] {
        let mut app = TestApp::showing(Photos { album_marked, ..Photos::default() });
        let at = hold_over(&mut app, ALBUM);
        assert_eq!(app.drop_highlight().is_some(), album_marked);
        app.pointer(primary(false), at, Modifiers::NONE);
        assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Move)), "it takes the drop");
    }
}

#[test]
fn ctrl_pressed_with_the_pointer_still_asks_the_target_for_a_copy() {
    let mut app = TestApp::showing(Photos::default());
    let at = hold_over(&mut app, ALBUM);
    let asked = |app: &mut TestApp| {
        let offers = OFFERS.with_borrow(Clone::clone);
        (offers.last().map(DropOffer::proposed), app.pointer_shape())
    };
    assert_eq!(asked(&mut app), (Some(DropOperation::Move), Some(CursorShape::Move)));
    app.hold_modifiers(Modifiers::CTRL);
    assert_eq!(asked(&mut app), (Some(DropOperation::Copy), Some(CursorShape::Copy)));
    app.pointer(primary(false), at, Modifiers::CTRL);
    assert_eq!(app.drag_outcome(), Some(Some(DropOperation::Copy)));
}

#[test]
fn a_window_that_loses_the_pointer_cancels_the_drag() {
    let mut app = TestApp::showing(Photos::default());
    let at = hold_over(&mut app, ALBUM);
    app.pointer(PointerKind::Leave, at, Modifiers::NONE);
    app.pointer(primary(false), at, Modifiers::NONE);
    app.settle();
    assert!(dropped().is_empty());
    assert_eq!(told(), [None]);
}

#[test]
fn a_later_task_that_fails_says_why_in_plain_words_and_tells_the_source_none() {
    let mut app = TestApp::showing(Photos { later: Later::Fails, ..Photos::default() });
    app.drag(PHOTO, ALBUM);
    assert!(dropped().is_empty());
    assert_eq!(told(), [None]);
    let heard = heard(&mut app);
    let failed = "The dropped items could not be made: No such file or directory";
    assert!(heard.iter().any(|words| words == failed), "{heard:?}");
}

#[test]
fn a_later_task_that_panics_fails_the_drop_and_tells_the_source_none() {
    let mut app = TestApp::showing(Photos { later: Later::Panics, ..Photos::default() });
    app.drag(PHOTO, ALBUM);
    assert!(dropped().is_empty());
    assert_eq!(told(), [None]);
    let heard = heard(&mut app);
    let failed = "The dropped items could not be made.";
    assert!(heard.iter().any(|words| words == failed), "{heard:?}");
}

#[test]
fn a_drop_on_a_target_without_a_name_is_read_without_one() {
    let mut app = TestApp::showing(Photos::default());
    let [x, y, width, height] = app.find(NOWHERE.0, NOWHERE.1).place().expect("it shows");
    let bin = (f64::from(x + width) + 60.0, f64::from(y) + f64::from(height) / 2.0);
    hold_over(&mut app, NOWHERE);
    app.pointer(PointerKind::Move, bin, Modifiers::NONE);
    app.pointer(primary(false), bin, Modifiers::NONE);
    app.settle();
    assert!(matches!(dropped()[..], [_]), "{:?}", sent());
    let heard = heard(&mut app);
    assert_eq!(heard.last().map(String::as_str), Some("Moved 3 items"), "{heard:?}");
}

#[test]
fn a_drag_with_no_keyboard_twin_fails_the_accessibility_check() {
    let mut app = TestApp::showing(Photos::default());
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.check_accessibility();
    }));
    let failure = checked.expect_err("the photo drags with no Cut, Copy or Move To");
    let words = failure.downcast_ref::<String>().map_or("", String::as_str);
    assert!(words.contains("\"Photo\" can be dragged, but no Cut, Copy or Move To"), "{words}");
}

#[derive(Clone, Debug, PartialEq)]
enum CardCommand {
    Open(bool),
    Copy,
    Dropped(DropData),
}

impl Commands for CardCommand {
    fn id(&self) -> &'static str {
        match self {
            CardCommand::Open(_) => "cards.open",
            CardCommand::Copy => "cards.copy",
            CardCommand::Dropped(_) => "cards.dropped",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            CardCommand::Open(_) => Attributes::new().view(),
            CardCommand::Copy => Attributes::new().standard("edit.copy"),
            CardCommand::Dropped(_) => Attributes::new(),
        }
    }
}

/// A card of an icon and a name that drags whole, with a small preview
/// of its own where asked, a note that drags too in a popover open where
/// asked, and a Copy that does by keyboard what a drag does.
struct Cards {
    small_preview: bool,
    note_open: bool,
}

// The methods take the component, as `.drag`'s and `.drag_preview`'s
// signatures give them, whether or not they read it.
#[allow(clippy::unused_self)]
impl Cards {
    fn carry(&self) -> DragData {
        DragData::text("a card")
    }

    fn small(&self) -> Element<CardCommand> {
        text(Text::verbatim("1")).into_element()
    }

    fn note() -> Element<CardCommand> {
        text(Text::verbatim("Note")).drag(Cards::carry).into_element()
    }
}

impl Component for Cards {
    type Command = CardCommand;

    fn view(&self) -> Element<CardCommand> {
        let card = row![text(Text::verbatim("Icon")), text(Text::verbatim("Name"))]
            .spacing(30.0)
            .drag(Cards::carry);
        let card = if self.small_preview { card.drag_preview(Cards::small) } else { card };
        crate::col![
            card,
            text(Text::verbatim("Desk")).drop(&[DataKind::Text], CardCommand::Dropped),
            text(Text::verbatim("Anchor")).popover(self.note_open, CardCommand::Open, Cards::note),
            crate::button(CardCommand::Copy),
        ]
        .spacing(40.0)
        .into_element()
    }

    fn run(&mut self, _command: CardCommand, _: &mut Cx<Cards>) {}
}

/// Presses `name`'s middle and moves the pointer 12 points down,
/// leaving the button down: where the preview is and its size.
fn press_and_pull(app: &mut TestApp, name: &str) -> crate::layout::Rect {
    let from = app.middle_of(Role::Label, name);
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(primary(true), from, Modifiers::NONE);
    app.pointer(PointerKind::Move, (from.0, from.1 + 12.0), Modifiers::NONE);
    app.settle();
    app.drag_preview().expect("a drag shows its preview")
}

#[test]
fn a_composite_element_is_previewed_whole_with_the_pointer_where_it_pressed() {
    let mut app = TestApp::showing(Cards { small_preview: false, note_open: false });
    let [icon_x, top, ..] = app.find(Role::Label, "Icon").place().expect("the icon shows");
    let [name_x, _, name_width, _] = app.find(Role::Label, "Name").place().expect("shows");
    let preview = press_and_pull(&mut app, "Name");
    let whole = f64::from(name_x + name_width - icon_x);
    assert!((preview.width() - whole).abs() < 1.5, "{preview:?} spans icon and name");
    assert!((preview.left() - f64::from(icon_x)).abs() < 1.0, "{preview:?}");
    // The pointer moved straight down from where it pressed.
    assert!((preview.top() - (f64::from(top) + 12.0)).abs() < 1.0, "{preview:?}");
}

#[test]
fn a_preview_an_app_makes_is_laid_out_at_its_own_size() {
    let mut app = TestApp::showing(Cards { small_preview: true, note_open: false });
    let [_, _, width, _] = app.find(Role::Label, "Name").place().expect("the name shows");
    let preview = press_and_pull(&mut app, "Name");
    assert!(preview.width() < f64::from(width), "{preview:?}");
}

#[test]
fn a_press_and_release_in_a_popover_leaves_no_drag_behind() {
    let mut app = TestApp::showing(Cards { small_preview: false, note_open: true });
    let note = app.middle_of(Role::Label, "Note");
    app.pointer(PointerKind::Move, note, Modifiers::NONE);
    app.pointer(primary(true), note, Modifiers::NONE);
    app.pointer(primary(false), note, Modifiers::NONE);
    app.settle();
    let desk = app.middle_of(Role::Label, "Desk");
    app.pointer(PointerKind::Move, (desk.0, desk.1 - 20.0), Modifiers::NONE);
    app.pointer(PointerKind::Move, desk, Modifiers::NONE);
    app.settle();
    assert_eq!(app.drag_outcome(), None, "no drag began with no button down");
    let heard = heard(&mut app);
    assert!(!heard.iter().any(|words| words.starts_with("Dragging")), "{heard:?}");
}

#[test]
fn a_drag_with_a_copy_the_keyboard_reaches_passes_the_twin_rule() {
    let mut app = TestApp::showing(Cards { small_preview: false, note_open: false });
    let twinless = app.drags_without_twin();
    assert!(twinless.is_empty(), "{twinless:?}");
}
