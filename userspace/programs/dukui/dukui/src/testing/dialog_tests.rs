// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dialogs as a person meets them: the buttons in the desktop style's
//! order, which one is the default and where the focus lands, Escape and
//! Cancel, a question before a `confirm` command, a task dialog's parts,
//! and the bar at the window's foot with its time and F6.

use std::cell::RefCell;
use std::time::Duration;

use crate::window_tree::env::DesktopStyle;
use dukui_render::geometry::{Rect, Size};

use super::{TestApp, Variants};
use crate::access::Role;
use crate::dialog::{Default, Dialog, Order, dialog, order, task_dialog};
use crate::element::IntoElement;
use crate::layout::{Arrangement, arrange};
use crate::style::Scheme;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Direction;
use crate::window_tree::env::Env;
use crate::{
    Attributes, Commands, Component, Cx, Element, SetsValue, Text, button, col, text, text_field,
};

thread_local! {
    /// The commands that ran, in order.
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<&'static str> {
    RAN.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Doc {
    /// Opens the save dialog.
    Close,
    /// Opens a dialog whose only choice is destructive.
    Danger,
    Save,
    Discard,
    KeepOpen,
    /// Loses data.
    Wipe,
    /// Loses data, and asks first.
    Erase,
    Name(String),
    Quiet(bool),
    Link,
    Trash,
    Restore,
    Copy,
    Reveal,
}

impl Commands for Doc {
    fn id(&self) -> &'static str {
        match self {
            Doc::Close => "doc.close",
            Doc::Danger => "doc.danger",
            Doc::Save => "doc.save",
            Doc::Discard => "doc.discard",
            Doc::KeepOpen => "doc.keep-open",
            Doc::Wipe => "doc.wipe",
            Doc::Erase => "doc.erase",
            Doc::Name(_) => "doc.name",
            Doc::Quiet(_) => "doc.quiet",
            Doc::Link => "doc.link",
            Doc::Trash => "doc.trash",
            Doc::Restore => "doc.restore",
            Doc::Copy => "doc.copy",
            Doc::Reveal => "doc.reveal",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Doc::Wipe => Attributes::new().destructive(),
            Doc::Erase => Attributes::new().destructive().confirm(),
            Doc::KeepOpen => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Doc::Close => Text::verbatim("Close"),
            Doc::Danger => Text::verbatim("Danger"),
            Doc::Save => Text::verbatim("Save"),
            Doc::Discard => Text::verbatim("Don't save"),
            Doc::KeepOpen => Text::verbatim("Keep open"),
            Doc::Wipe => Text::verbatim("Wipe"),
            Doc::Erase => Text::message_in(
                "test-dialog-erase",
                "test-dialog-erase = Erase\n    .confirm = Erase the whole disk?\n",
            ),
            Doc::Name(_) => Text::verbatim("Name"),
            Doc::Quiet(_) => Text::verbatim("Don't ask me again"),
            Doc::Link => Text::message_in(
                "test-dialog-link",
                "test-dialog-link = Show the files\n    .tooltip = Opens the folder that holds them.\n",
            ),
            Doc::Trash => Text::verbatim("Trash"),
            Doc::Restore => Text::verbatim("Restore"),
            Doc::Copy => Text::verbatim("Copy link"),
            Doc::Reveal => Text::verbatim("Show in Files"),
        })
    }
}

impl SetsValue<String> for Doc {
    fn with_value(self, value: String) -> Doc {
        Doc::Name(value)
    }
}

impl SetsValue<bool> for Doc {
    fn with_value(self, value: bool) -> Doc {
        Doc::Quiet(value)
    }
}

/// Which dialog the window shows.
#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Nothing,
    Save,
    Marked,
    Danger,
    /// One to be read before anything is done.
    Read,
    Task,
    Picture,
    OwnPicture,
    /// Answers that name what they are about.
    Answers,
    /// More than a small screen shows.
    Long,
    Wide,
    Told,
}

struct Editor {
    shows: Shows,
    name: String,
}

impl Editor {
    fn new(shows: Shows) -> Editor {
        RAN.with_borrow_mut(Vec::clear);
        Editor { shows, name: String::new() }
    }

    fn dialog(&self) -> Option<Dialog<Doc>> {
        match self.shows {
            Shows::Nothing => None,
            Shows::Wide => {
                Some(dialog(text(Text::verbatim("Names"))).width(500.0).on_cancel(Doc::Save))
            }
            Shows::Save => Some(
                dialog(col![text(Text::verbatim("File name")), text_field(&self.name, Doc::Name)])
                    .button(Doc::Save)
                    .button(Doc::Discard)
                    .on_cancel(Doc::KeepOpen),
            ),
            Shows::Marked => Some(
                dialog(text(Text::verbatim("Which one?")))
                    .button(Doc::Save)
                    .button(Doc::Discard)
                    .primary()
                    .on_cancel(Doc::KeepOpen),
            ),
            Shows::Danger => Some(
                task_dialog(Text::verbatim("Wipe it?")).button(Doc::Wipe).on_cancel(Doc::KeepOpen),
            ),
            Shows::Read => Some(
                task_dialog(Text::verbatim("It is a program"))
                    .button(Doc::Copy)
                    .on_cancel(Doc::KeepOpen)
                    .cancel_by_default(),
            ),
            Shows::Picture => Some(
                task_dialog(Text::verbatim("Wipe it for good?"))
                    .icon("user-trash")
                    .content(Text::verbatim("It cannot be brought back."))
                    .button(Doc::Wipe)
                    .on_cancel(Doc::KeepOpen)
                    .cancel_words(Text::verbatim("Keep it")),
            ),
            Shows::OwnPicture => Some(
                task_dialog(Text::verbatim("Letters has to close for this"))
                    .picture(crate::icon::decorative("folder-pictures"))
                    .content(
                        Text::message_in("test-had", "test-had = It was given { $what } before.\n")
                            .arg("what", "Pictures"),
                    )
                    .filled_in_strong()
                    .button(Doc::Save)
                    .primary()
                    .on_cancel(Doc::KeepOpen),
            ),
            Shows::Answers => Some(
                task_dialog(Text::verbatim("Close the letter?"))
                    .answer(Text::verbatim("Throw the letter away"), Doc::Discard)
                    .destructive()
                    .answer(Text::verbatim("Save the letter"), Doc::Save)
                    .on_cancel(Doc::KeepOpen),
            ),
            Shows::Long => {
                let field = |name| {
                    let field = text_field(&self.name, Doc::Name).into_element();
                    field.accessible_name(Text::verbatim(name))
                };
                let lines = (0..30).map(|line| text(Text::data(&format!("Line {line}"))));
                let lines = arrange(Arrangement::Col, lines.map(IntoElement::into_element));
                Some(
                    dialog(col![field("First"), lines, field("Last")])
                        .button(Doc::Save)
                        .on_cancel(Doc::KeepOpen),
                )
            }
            Shows::Task => Some(
                task_dialog(Text::verbatim("Save changes?"))
                    .content(Text::verbatim("They will be lost otherwise."))
                    .command_link(Doc::Link)
                    .verification(false, Doc::Quiet)
                    .details(Text::verbatim("Three files changed."))
                    .footer(Text::verbatim("Saved files go to Documents."))
                    .on_cancel(Doc::KeepOpen),
            ),
            Shows::Told => Some(
                dialog(text(Text::verbatim("It is saved.")))
                    .button(Doc::Discard)
                    .on_cancel(Doc::Discard),
            ),
        }
    }
}

impl Component for Editor {
    type Command = Doc;

    fn view(&self) -> Element<Doc> {
        col![
            text(Text::verbatim("Editor")),
            button(Doc::Close),
            button(Doc::Danger).tooltip(Text::verbatim("Asks first")),
            button(Doc::Erase),
            button(Doc::Trash),
            button(Doc::Copy)
        ]
        .dialog(self.dialog())
    }

    fn run(&mut self, command: Doc, cx: &mut Cx<Editor>) {
        RAN.with_borrow_mut(|ran| ran.push(Commands::id(&command)));
        match command {
            Doc::Close => self.shows = Shows::Save,
            Doc::Danger => self.shows = Shows::Danger,
            Doc::Save | Doc::Discard | Doc::KeepOpen | Doc::Link => self.shows = Shows::Nothing,
            Doc::Name(name) => self.name = name,
            Doc::Trash => {
                cx.undo(Doc::Restore);
                cx.offer_undo(Text::verbatim("Moved to the trash"));
            }
            Doc::Copy => {
                cx.show_note(Text::verbatim("Link copied")).command(Doc::Reveal);
            }
            Doc::Wipe | Doc::Erase | Doc::Quiet(_) | Doc::Restore | Doc::Reveal => {}
        }
    }
}

fn editor(shows: Shows) -> TestApp {
    TestApp::showing(Editor::new(shows))
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

/// The dialog's content laid out in a window of its own under `style`.
fn laid(style: DesktopStyle, shows: Shows) -> WindowTree {
    let open = Editor::new(shows).dialog().expect("a dialog").into_open();
    let mut env = Env::for_tests();
    env.style = style;
    let mut tree = WindowTree::new(env);
    tree.show(&open.content);
    tree.layout(Size::new(600.0, 600.0));
    tree
}

fn place(tree: &WindowTree, path: &[usize]) -> Rect {
    tree.place_of(path).expect("the part is laid out")
}

#[test]
fn the_first_button_is_the_default_and_the_style_orders_the_row() {
    // The row of buttons is the first of what stands under the content, and
    // Cancel is the third of its children.
    let horizon = laid(DesktopStyle::Horizon, Shows::Marked);
    let (save, discard, cancel) =
        (place(&horizon, &[1, 0, 0]), place(&horizon, &[1, 0, 1]), place(&horizon, &[1, 0, 2]));
    assert!(save.left() < discard.left() && discard.left() < cancel.left(), "{save:?}");
    let meridian = laid(DesktopStyle::Meridian, Shows::Marked);
    let (save, discard, cancel) =
        (place(&meridian, &[1, 0, 0]), place(&meridian, &[1, 0, 1]), place(&meridian, &[1, 0, 2]));
    assert!(cancel.left() < discard.left() && discard.left() < save.left(), "{save:?}");
}

#[test]
fn a_button_marked_primary_leads_the_row_and_is_the_default() {
    let ordered = order([(false, false), (false, true)].into_iter(), true);
    assert_eq!(ordered, Order { listed: vec![1, 0], default: Default::Button(1) });
}

#[test]
fn a_destructive_button_is_never_the_default_even_when_marked() {
    crate::log::take();
    let marked = std::panic::catch_unwind(|| {
        order([(true, true), (false, false)].into_iter(), true);
    });
    // A debug build says so by panicking, a release build by its log.
    assert!(marked.is_err() || crate::log::take().len() == 1);
    let ordered = order([(true, false), (false, false)].into_iter(), true);
    assert_eq!(ordered.default, Default::Button(1));
    assert_eq!(ordered.listed, vec![1, 0]);
}

#[test]
fn a_dialog_of_destructive_choices_has_cancel_as_its_default() {
    let ordered = order([(true, false)].into_iter(), true);
    assert_eq!(ordered, Order { listed: vec![0], default: Default::Cancel });
    assert_eq!(order([(true, false)].into_iter(), false).default, Default::None);
}

#[test]
fn the_dialog_is_attached_modal_and_takes_the_focus_on_its_first_field() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Close");
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    let shell = app.engine().host.platform().role(surfaces[0].0);
    let window = app.engine().window();
    assert_eq!(shell, Some(dukui_platform::Role::Dialog { parent: window, modal: true }));
    assert_eq!(focused(&mut app).as_deref(), Some("Name"));
}

/// A dialog that asks for a name, then twice whether to go on.
struct Asks(u64);

impl Component for Asks {
    type Command = Doc;

    fn view(&self) -> Element<Doc> {
        let asked = match self.0 {
            0 => dialog(text_field("", Doc::Name)).button(Doc::Save),
            _ => task_dialog(Text::verbatim("Go on?")).button(Doc::Save).cancel_by_default(),
        };
        text(Text::verbatim("Editor")).dialog(Some(asked.on_cancel(Doc::KeepOpen).step(self.0)))
    }

    fn run(&mut self, command: Doc, _cx: &mut Cx<Asks>) {
        if command == Doc::Save {
            self.0 += 1;
        }
    }
}

#[test]
fn a_dialog_at_another_step_takes_the_focus_as_one_that_opens() {
    let mut app = TestApp::showing(Asks(0));
    assert_eq!(focused(&mut app).as_deref(), Some("Name"));
    app.press("enter");
    app.expect(Role::Heading, "Go on?");
    assert_eq!(focused(&mut app).as_deref(), Some("Cancel"), "the field gave way to the buttons");
    // The button that was pressed is there again, and asks something else.
    app.click(Role::Button, "Save");
    assert_eq!(focused(&mut app).as_deref(), Some("Cancel"));
}

#[test]
fn one_escape_closes_a_dialog_over_what_the_pointer_rests_on() {
    let mut app = editor(Shows::Nothing);
    app.hover(Role::Button, "Danger");
    app.advance(Duration::from_secs(2));
    assert_eq!(app.surfaces().len(), 1, "the button behind has its tip");
    app.run(Doc::Close);
    app.advance(Duration::from_secs(2));
    assert_eq!(app.surfaces().len(), 1, "the dialog alone is open");
    app.press("Escape");
    assert_eq!(ran().last(), Some(&"doc.keep-open"), "the dialog heard the first Escape");
}

#[test]
fn the_magnifier_is_told_of_the_dialog_s_focus_on_the_dialog_from_its_corner() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Close");
    let dialog = app.surfaces()[0].0;
    let (width, height) = app.surface_size(dialog).expect("the dialog is configured");
    let window = app.engine().window();
    let platform = app.engine().host.platform();
    let spots = platform.spots(dialog);
    let field = spots.focus.expect("the dialog's field has the focus");
    assert!(field.x + field.width <= width && field.y + field.height <= height, "{field:?}");
    // Under the label, the frame's top and its 15 pixels.
    assert!(field.y > 15, "{field:?}");
    assert!(spots.caret.is_some());
    assert_eq!(platform.spots(window), dukui_platform::Spots::default());
}

#[test]
fn the_dialog_is_read_as_a_modal_window_of_its_own_and_not_in_its_window() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Close");
    let dialog = app.surfaces()[0].0;
    app.show();
    let window = app.engine().window();
    let platform = app.engine().host.platform();
    let tree = platform.tree(dialog).expect("the dialog's window is open");
    let root = tree.root().expect("the reader has the dialog's tree");
    assert_eq!(root.role, reading::tree::Role::Dialog);
    assert_eq!(root.name, "File name", "named by its first text, as it has no title");
    assert!(root.is(reading::tree::State::Modal));
    let read = |tree: &reading::tree::Tree, name: &str| {
        let mut found = tree.order().into_iter().filter_map(|id| tree.node(id));
        let control = |node: &&reading::tree::Node| node.role != reading::tree::Role::Dialog;
        found.find(|node| control(node) && node.name == name).and_then(|node| node.at)
    };
    let [x, y, ..] = read(tree, "File name").expect("the label is in the dialog's tree");
    // From the dialog's corner: the frame's side and its top.
    assert!(x >= 14 && y >= 15, "{x}, {y}");
    let behind = platform.tree(window).expect("the window is open");
    assert!(read(behind, "File name").is_none(), "the window's tree leaves the dialog out");
    assert!(read(behind, "Close").is_some());
    app.find(Role::Button, "Cancel").perform(crate::access::Action::Default);
    assert_eq!(ran(), ["doc.close", "doc.keep-open"], "the reader's press reaches the dialog");
}

#[test]
fn a_task_dialog_is_read_as_an_alert_named_by_its_main_instruction() {
    let mut app = editor(Shows::Task);
    let dialog = app.surfaces()[0].0;
    app.show();
    let tree = app.engine().host.platform().tree(dialog).expect("the dialog's window is open");
    let root = tree.root().expect("the reader has the dialog's tree");
    assert_eq!(root.role, reading::tree::Role::AlertDialog);
    assert_eq!(root.name, "Save changes?");
}

#[test]
fn without_a_field_the_focus_lands_on_the_default_button() {
    {
        let mut app = editor(Shows::Marked);
        app.show();
        assert_eq!(focused(&mut app).as_deref(), Some("Don't save"));
    }
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Danger");
    assert_eq!(focused(&mut app).as_deref(), Some("Cancel"), "the only choice is destructive");
}

#[test]
fn a_dialog_can_have_cancel_as_the_button_that_enter_presses() {
    let mut app = editor(Shows::Read);
    app.show();
    assert_eq!(focused(&mut app).as_deref(), Some("Cancel"));
    app.press("Enter");
    assert_eq!(ran(), ["doc.keep-open"]);
}

#[test]
fn enter_in_the_field_presses_the_default_button() {
    let mut app = editor(Shows::Save);
    for typed in ["n", "o", "t", "e", "s"] {
        app.type_text(typed);
    }
    assert_eq!(app.find(Role::TextField, "Name").value(), "notes");
    app.press("Enter");
    let ran = ran();
    assert_eq!(ran.last(), Some(&"doc.save"), "{ran:?}");
    assert!(ran[..ran.len() - 1].iter().all(|id| *id == "doc.name"), "{ran:?}");
    assert!(app.surfaces().is_empty());
}

#[test]
fn escape_and_cancel_send_on_cancel_and_the_focus_goes_back() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Close");
    let before = Some("Close".to_owned());
    app.press("Escape");
    assert_eq!(ran(), ["doc.close", "doc.keep-open"]);
    assert!(app.surfaces().is_empty());
    assert_eq!(focused(&mut app), before);
    app.click(Role::Button, "Close");
    app.click(Role::Button, "Cancel");
    assert_eq!(ran(), ["doc.close", "doc.keep-open", "doc.close", "doc.keep-open"]);
}

#[test]
fn escape_presses_a_button_that_does_the_same_and_there_is_no_cancel_beside_it() {
    let mut app = editor(Shows::Told);
    app.expect_none(Role::Button, "Cancel");
    app.press("Escape");
    assert_eq!(ran(), ["doc.discard"]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_press_in_the_window_behind_the_dialog_does_nothing() {
    let mut app = editor(Shows::Save);
    app.expect_none(Role::Button, "Trash");
    assert_eq!(app.surfaces().len(), 1);
    app.show();
    let window = app.engine().window();
    let behind = app.engine().host.platform().tree(window).expect("the window is open");
    let [x, y, width, height] = behind
        .order()
        .into_iter()
        .filter_map(|id| behind.node(id))
        .find(|node| node.name == "Trash")
        .and_then(|node| node.at)
        .expect("the window's tree reads its Trash button");
    let trash = (f64::from(x) + f64::from(width) / 2.0, f64::from(y) + f64::from(height) / 2.0);
    super::modal_tests::click_in_window(&mut app, trash);
    assert_eq!(ran(), [] as [&str; 0], "the press reached the window behind the dialog");
    assert_eq!(app.surfaces().len(), 1, "and left the dialog open");
    app.click(Role::Button, "Save");
    assert_eq!(ran(), ["doc.save"]);
}

#[test]
fn a_task_dialog_shows_its_parts() {
    let mut app = editor(Shows::Task);
    app.show();
    app.find(Role::Heading, "Save changes?");
    app.find(Role::Label, "They will be lost otherwise.");
    app.find(Role::Button, "Show the files");
    app.find(Role::Label, "Saved files go to Documents.");
    app.find(Role::Button, "Show details");
    app.expect_none(Role::Label, "Three files changed.");
    app.click(Role::Button, "Show details");
    app.find(Role::Button, "Hide details");
    app.click(Role::Button, "Show the files");
    assert_eq!(ran(), ["doc.link"]);
}

#[test]
fn a_dialog_grows_when_its_details_open() {
    let mut app = editor(Shows::Task);
    let dialog = app.surfaces()[0].0;
    let (width, height) = app.surface_size(dialog).expect("the dialog is configured");
    app.click(Role::Button, "Show details");
    app.find(Role::Button, "Hide details");
    let (wider, taller) = app.surface_size(dialog).expect("the dialog is configured");
    assert_eq!(wider, width);
    assert!(taller > height, "{height} became {taller}");
    app.click(Role::Button, "Hide details");
    assert_eq!(app.surface_size(dialog), Some((width, height)));
}

#[test]
fn a_dialog_is_its_own_width_in_a_wide_window_and_the_window_s_in_a_narrow_one() {
    let mut app = editor(Shows::Task);
    app.resize(800, 600);
    let dialog = app.surfaces()[0].0;
    let (wide, tall) = app.surface_size(dialog).expect("the dialog is configured");
    // The content's own 380 pixels and the frame's sides, 14 each.
    assert_eq!(wide, 408);
    app.resize(200, 600);
    let (narrow, taller) = app.surface_size(dialog).expect("the dialog is configured");
    // The window less its margin, 11 pixels, on each side.
    assert_eq!(narrow, 178);
    assert!(taller > tall, "its text wraps in less room: {tall} became {taller}");
}

#[test]
fn a_dialog_with_a_list_is_as_wide_as_it_says_in_a_wide_window() {
    let mut app = editor(Shows::Wide);
    app.resize(800, 600);
    let dialog = app.surfaces()[0].0;
    assert_eq!(app.surface_size(dialog).expect("the dialog is configured").0, 528);
    app.resize(400, 600);
    assert_eq!(app.surface_size(dialog).expect("the dialog is configured").0, 378);
}

#[test]
fn a_command_link_reads_its_description_and_the_verification_sends_its_value() {
    let mut app = editor(Shows::Task);
    app.show();
    let link = app.find(Role::Button, "Show the files");
    assert_eq!(link.description(), "Opens the folder that holds them.");
    app.click(Role::CheckBox, "Don't ask me again");
    assert_eq!(ran(), ["doc.quiet"]);
}

#[test]
fn a_confirm_command_runs_on_yes_alone() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Erase");
    assert_eq!(ran(), [] as [&str; 0], "nothing runs before the answer");
    assert_eq!(app.surfaces().len(), 1);
    app.find(Role::Heading, "Erase the whole disk?");
    assert_eq!(focused(&mut app).as_deref(), Some("Cancel"), "Cancel is the default");
    app.click(Role::Button, "Cancel");
    assert_eq!(ran(), [] as [&str; 0]);
    assert!(app.surfaces().is_empty());
    app.click(Role::Button, "Erase");
    app.press("Escape");
    assert_eq!(ran(), [] as [&str; 0], "Escape answers no");
    assert!(app.surfaces().is_empty());
    // The button named for what the command does is the other stop.
    app.click(Role::Button, "Erase");
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Erase"));
    app.press("Enter");
    assert_eq!(ran(), ["doc.erase"]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn enter_on_a_confirm_question_answers_no() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Erase");
    app.press("Enter");
    assert_eq!(ran(), [] as [&str; 0]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn an_undo_offer_shows_the_bar_and_its_button_undoes_the_step() {
    let mut app = editor(Shows::Nothing);
    assert_eq!(app.note(), None);
    app.click(Role::Button, "Trash");
    let note = app.note().expect("the bar shows");
    assert_eq!(note.text, "Moved to the trash");
    assert!(note.undo);
    assert_eq!(note.button.as_deref(), Some("Undo"));
    app.click(Role::Button, "Undo");
    assert_eq!(ran(), ["doc.trash", "doc.restore"]);
    assert_eq!(app.note(), None);
}

#[test]
fn the_app_above_the_bar_still_takes_the_pointer() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Trash");
    assert!(app.note().is_some());
    app.click(Role::Button, "Close");
    assert_eq!(ran(), ["doc.trash", "doc.close"]);
}

#[test]
fn the_undo_bar_s_close_mark_takes_it_down_and_undoes_nothing() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Trash");
    app.click(Role::Button, "Dismiss");
    assert_eq!(app.note(), None);
    assert_eq!(ran(), ["doc.trash"]);
}

#[test]
fn the_bar_stays_for_its_time_and_goes() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Trash");
    app.advance(Duration::from_secs(4));
    assert!(app.note().is_some(), "still there at four seconds");
    app.advance(Duration::from_secs(2));
    assert_eq!(app.note(), None, "gone after five");
}

#[test]
fn the_bar_stays_while_the_focus_is_in_it() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Trash");
    app.press("F6");
    assert_eq!(focused(&mut app).as_deref(), Some("Moved to the trash"));
    app.advance(Duration::from_secs(30));
    assert!(app.note().is_some(), "the focus holds it");
    app.press("F6");
    assert_ne!(focused(&mut app).as_deref(), Some("Moved to the trash"), "F6 leaves the bar");
    app.advance(Duration::from_secs(6));
    assert_eq!(app.note(), None);
}

#[test]
fn a_note_has_no_undo_and_one_button_of_its_command() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Copy link");
    let note = app.note().expect("the note shows");
    assert_eq!((note.text.as_str(), note.undo), ("Link copied", false));
    assert_eq!(note.button.as_deref(), Some("Show in Files"));
    app.click(Role::Button, "Show in Files");
    assert_eq!(ran(), ["doc.copy", "doc.reveal"]);
    assert_eq!(app.note(), None);
}

#[test]
fn a_newer_note_replaces_the_bar_and_the_reader_hears_it_politely() {
    let mut app = editor(Shows::Nothing);
    app.click(Role::Button, "Trash");
    app.click(Role::Button, "Copy link");
    assert_eq!(app.note().map(|note| note.text).as_deref(), Some("Link copied"));
    let said = app.announcements();
    assert!(
        said.iter().any(|said| {
            said.text == "Link copied" && said.politeness == crate::access::Politeness::Polite
        }),
        "{said:?}"
    );
}

#[test]
fn golden_save_dialog() {
    let mut app = editor(Shows::Save);
    app.resize(440, 300);
    app.snapshot_in("dialog-save", Variants::ALL);
}

#[test]
fn golden_task_dialog() {
    let mut app = editor(Shows::Task);
    app.resize(440, 380);
    app.snapshot_in("dialog-task", Variants::ALL);
}

#[test]
fn a_dialog_says_in_its_own_words_what_stays_as_it_is() {
    let mut app = editor(Shows::Picture);
    app.show();
    assert_eq!(focused(&mut app).as_deref(), Some("Keep it"));
    app.click(Role::Button, "Keep it");
    assert_eq!(ran(), ["doc.keep-open"]);
    app.expect_none(Role::Button, "Cancel");
}

#[test]
fn an_answer_says_its_own_words_and_one_marked_destructive_is_no_default() {
    let mut app = editor(Shows::Answers);
    app.show();
    assert_eq!(focused(&mut app).as_deref(), Some("Save the letter"));
    app.press("Enter");
    assert_eq!(ran(), ["doc.save"]);
    drop(app);
    let mut app = editor(Shows::Answers);
    app.click(Role::Button, "Throw the letter away");
    assert_eq!(ran(), ["doc.discard"]);
}

#[test]
fn golden_dialog_with_a_picture() {
    let mut app = editor(Shows::Picture);
    app.resize(440, 300);
    app.snapshot_in("dialog-picture", Variants::ALL);
}

#[test]
fn golden_dialog_with_a_picture_of_the_app_s_and_a_name_in_bold() {
    let mut app = editor(Shows::OwnPicture);
    app.resize(440, 300);
    let looks = Variants::one(Scheme::Dark, 100, Direction::LeftToRight).union(Variants::one(
        Scheme::Light,
        100,
        Direction::RightToLeft,
    ));
    app.snapshot_in("dialog-own-picture", looks);
}

#[test]
fn golden_confirm_dialog() {
    let mut app = editor(Shows::Nothing);
    app.resize(440, 300);
    app.click(Role::Button, "Erase");
    app.snapshot_in("dialog-confirm", Variants::ALL);
}

#[test]
fn golden_undo_bar() {
    let mut app = editor(Shows::Nothing);
    app.resize(440, 200);
    app.click(Role::Button, "Trash");
    app.snapshot_in("undo-bar", Variants::ALL);
}

#[test]
fn golden_note() {
    let mut app = editor(Shows::Nothing);
    app.resize(440, 200);
    app.click(Role::Button, "Copy link");
    app.snapshot_in("note", Variants::ALL);
}

#[test]
fn a_dialog_open_when_the_window_first_shows_has_its_initial_focus() {
    {
        let mut app = editor(Shows::Danger);
        app.show();
        assert_eq!(focused(&mut app).as_deref(), Some("Cancel"), "the only choice is destructive");
    }
    let mut app = editor(Shows::Save);
    app.show();
    assert_eq!(focused(&mut app).as_deref(), Some("Name"), "the field comes first");
    app.press("Escape");
    assert_eq!(focused(&mut app), None, "nothing had the focus behind the dialog");
}

#[test]
fn a_dialog_taller_than_the_screen_scrolls_and_keeps_its_buttons_in_sight() {
    let mut app = editor(Shows::Long);
    let bottom = |app: &mut TestApp, role, name: &str| {
        let [_, y, _, height] = app.find(role, name).place().expect("it is laid out");
        y + height
    };
    let save = bottom(&mut app, Role::Button, "Save");
    assert!(save > 600, "the button ends at {save}, under all there is");
    app.set_room(640, 400);
    app.resize(640, 360);
    let save = bottom(&mut app, Role::Button, "Save");
    assert!((360..=400).contains(&save), "the button ends at {save} of 400");
    assert!(bottom(&mut app, Role::TextField, "Last") > save, "the last field is out of sight");
    // The keyboard brings what it goes to into sight.
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Last"));
    let last = bottom(&mut app, Role::TextField, "Last");
    assert!(last < save, "the field ends at {last}, over the button that ends at {save}");
}
