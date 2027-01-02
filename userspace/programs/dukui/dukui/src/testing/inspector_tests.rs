// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The inspector over a test's app: how it opens, closes and picks, what
//! each of its panels shows, and that an app under it stays the app it was
//! (section 24.1 of the design).

use std::time::{Duration, Instant};

use dukui_platform::Event;

use super::{TestApp, TestPower};
use crate::access::Role;
use crate::command::uses;
use crate::element::{Element, IntoElement};
use crate::host::Pointed;
use crate::layout::{Arrangement, Length, Point, arrange, scroll};
use crate::outbound::outbound;
use crate::system::Feature;
use crate::{
    App, Attributes, Commands, Component, Cx, Edit, Model, ModelCommands, ModelCx, Part, SetsValue,
    Shared, SizeClass, Text, TextDocument, TrimLevel, Url, button, col, list, part, system, text,
    text_editor, text_field,
};

#[derive(Default)]
struct Shelf {
    books: u32,
    /// The levels at which it was asked to give memory back.
    trimmed: Vec<TrimLevel>,
}

#[derive(Clone, Debug, PartialEq)]
enum ShelfCommand {
    Add,
}

impl Commands for ShelfCommand {
    fn id(&self) -> &'static str {
        "shelf.add"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for ShelfCommand {
    type Model = Shelf;
}

impl Model for Shelf {
    type Command = ShelfCommand;

    fn run(&mut self, _: ShelfCommand, _: &mut ModelCx<Shelf>) {
        self.books += 1;
    }

    fn trim(&mut self, level: TrimLevel) {
        self.trimmed.push(level);
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Buy,
    Order,
    Ordered,
    Another,
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Buy => "do.buy",
            Do::Order => "do.order",
            Do::Ordered => "do.ordered",
            Do::Another => "do.another",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Do::Order => Attributes::new().uses(&[uses::NETWORK_OUTBOUND]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Do::Buy => "Buy",
            Do::Order => "Order",
            Do::Ordered => "Ordered",
            Do::Another => "Another",
        }))
    }
}

/// The app's window: buttons, and a part that counts the books.
struct Desk {
    shelf: Shared<Shelf>,
    count: Part<Count>,
}

impl Desk {
    fn new() -> Desk {
        let shelf = Shared::of_app();
        Desk { count: Part::new(Count { shelf: shelf.clone() }), shelf }
    }
}

impl Component for Desk {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let class = match system::size_class() {
            SizeClass::Compact => "Compact",
            SizeClass::Regular => "Regular",
            SizeClass::Expanded => "Expanded",
        };
        let saving = if system::power().saving() { "Saving" } else { "Not saving" };
        let online = if system::network().online() { "Online" } else { "Offline" };
        let touch = if system::supports(Feature::Touch) { "Touch" } else { "No touch" };
        let words =
            [class, saving, online, touch].map(|word| text(Text::verbatim(word)).into_element());
        col![
            button(Do::Buy),
            button(Do::Order).id("order"),
            button(Do::Another),
            arrange(Arrangement::Col, words),
            part!(self.count),
        ]
        .window_title(Text::verbatim("Desk"))
    }

    fn run(&mut self, command: Do, cx: &mut Cx<Desk>) {
        match command {
            Do::Buy => {
                cx.send(&self.shelf, ShelfCommand::Add);
            }
            Do::Order => {
                let to = Url::parse("https://ada:secret@shop.example/order?card=1");
                let to = to.expect("an address");
                cx.spawn(async move { outbound(&to).await.is_ok() }, |_: bool| Do::Ordered);
            }
            Do::Ordered => {
                cx.announce(Text::verbatim("Ordered"));
                cx.announce(Text::verbatim("Two on their way"));
            }
            Do::Another => {
                cx.open_window(Desk::new());
            }
        }
    }
}

struct Count {
    shelf: Shared<Shelf>,
}

impl Component for Count {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let shelf = self.shelf.get();
        let books = text(Text::data(&format!("{} books", shelf.books)));
        if shelf.trimmed.is_empty() {
            return books.into_element();
        }
        col![books, text(Text::data(&format!("Trimmed at {:?}", shelf.trimmed)))].into_element()
    }

    fn run(&mut self, _: Do, _: &mut Cx<Count>) {}
}

fn desk() -> TestApp {
    TestApp::new(App::new("org.dukovo.desk").model(Shelf::default()).window(Desk::new))
}

/// The app with its inspector open, in whose window the test is.
fn inspected() -> TestApp {
    let mut app = desk();
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 2);
    let _ = app.window(1);
    app
}

/// Closes the window the test is in, as its close button does.
fn close(app: &mut TestApp) {
    let window = app.engine().window();
    app.engine_mut().host.platform_mut().push(Event::Close(window));
    app.settle();
}

/// Has the inspector, in whose window the test is, look at what the app
/// did since.
fn look(app: &mut TestApp) {
    app.advance(Duration::from_secs(1));
}

/// Shows `panel` and returns its lines.
fn show(app: &mut TestApp, panel: &str) -> Vec<String> {
    app.click(Role::Tab, panel);
    look(app);
    lines(app, panel)
}

fn lines(app: &mut TestApp, panel: &str) -> Vec<String> {
    app.find(Role::Tree, panel).items()
}

/// Chooses the line `line` of the panel that shows.
fn choose(app: &mut TestApp, line: &str) {
    app.click(Role::TreeItem, line);
    look(app);
}

#[test]
fn its_shortcut_opens_the_inspector_brings_it_forward_and_closes_it() {
    let mut app = inspected();
    assert_eq!(app.window(1).title(), "Inspector: \u{2068}Desk\u{2069}");
    let _ = app.window(0);
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 2, "an app has one inspector");
    let _ = app.window(1);
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 1);
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 2, "it opens again");
}

#[test]
fn the_inspector_closes_with_the_last_of_the_app_s_windows() {
    let mut app = desk();
    app.click(Role::Button, "Another");
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 3);
    let _ = app.window(1);
    close(&mut app);
    assert_eq!(app.windows(), 2);
    let _ = app.window(0);
    close(&mut app);
    assert!(!app.is_running(), "an inspector alone keeps no app running");
}

#[test]
fn an_app_at_rest_rests_with_its_inspector_open() {
    let mut app = inspected();
    // State also shows the program's thread pools, which other tests use.
    for panel in ["Elements", "Accessibility", "Commands", "Frames", "Memory", "Network"] {
        app.click(Role::Tab, panel);
        look(&mut app);
        // What the render thread weighed comes back when it does, once.
        let rests = (0..20).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            app.frame_times(|app| (0..20).for_each(|_| look(app))).count() == 0
        });
        assert!(rests, "{panel} goes on drawing while nothing happens");
    }
}

#[test]
fn elements_shows_the_window_s_tree_and_what_is_set_on_the_chosen_one() {
    let mut app = inspected();
    let lines = show(&mut app, "Elements");
    assert_eq!(lines[0], "Desk");
    assert!(lines.contains(&"Count".to_owned()), "{lines:?}");
    choose(&mut app, "Count");
    let _ = app.find_containing(Role::Label, "inspector_tests::Count");
    let _ = app.find_containing(Role::Label, "inspector_tests.rs:");
}

/// The element whose middle is that of the control of `role` named `name`.
fn pointed(app: &mut TestApp, role: Role, name: &str) -> Option<Pointed> {
    let [x, y, width, height] = app.find(role, name).place().unwrap().map(f64::from);
    point_at(app, Point::new(x + width / 2.0, y + height / 2.0))
}

fn point_at(app: &mut TestApp, at: Point) -> Option<Pointed> {
    let window = app.engine().window();
    app.engine_mut().host.pointed(Some((window, at)))
}

#[test]
fn an_element_pointed_at_from_outside_says_where_it_is_and_shows_in_the_inspector() {
    let mut app = desk();
    let order = pointed(&mut app, Role::Button, "Order").unwrap();
    assert_eq!(order.path, "Desk > col > button (\"order\")");
    let saving = pointed(&mut app, Role::Label, "Not saving").unwrap();
    assert_eq!(saving.path, "Desk > col > col > text (Not saving)");
    assert!(saving.made.unwrap().file().ends_with("inspector_tests.rs"));
    app.engine_mut().host.inspect_pointed(&order);
    app.settle();
    assert_eq!(app.windows(), 2);
    let _ = app.window(1);
    look(&mut app);
    let _ = app.find_containing(Role::Label, "inspector_tests.rs:");
    let _ = app.find(Role::Label, "\"order\"");
    let _ = app.window(0);
    assert!(point_at(&mut app, Point::new(-5.0, -5.0)).is_none(), "nothing is there");
    app.press("Tab");
    let focused = app.engine_mut().host.pointed(None).unwrap();
    assert_eq!(focused.path, "Desk > col > button (\"order\")");
}

#[test]
fn a_press_picks_the_element_under_the_pointer_and_sends_nothing() {
    let mut app = inspected();
    let _ = app.window(0);
    app.press("Ctrl+Shift+C");
    app.click(Role::Button, "Buy");
    app.expect(Role::Label, "0 books");
    let _ = app.window(1);
    look(&mut app);
    let chosen = app.find(Role::Tree, "Elements");
    assert!(chosen.items().iter().any(|line| line == "button"));
    let _ = app.find(Role::Label, "Buy");
    let _ = app.window(0);
    app.click(Role::Button, "Buy");
    app.expect(Role::Label, "1 books");
}

#[test]
fn escape_ends_a_pick_and_the_next_press_is_the_app_s() {
    let mut app = inspected();
    let _ = app.window(0);
    app.press("Ctrl+Shift+C");
    app.press("Escape");
    app.click(Role::Button, "Buy");
    app.expect(Role::Label, "1 books");
}

#[test]
fn accessibility_shows_what_a_reader_reads_and_the_rules_it_breaks() {
    let mut app = inspected();
    let lines = show(&mut app, "Accessibility");
    assert!(lines.iter().filter(|line| *line == "Button").count() >= 3, "{lines:?}");
    let _ = app.find_containing(Role::Label, "keeps the screen reader");
}

#[test]
fn commands_shows_each_command_with_the_views_it_built_again() {
    let mut app = inspected();
    app.click(Role::Tab, "Commands");
    let _ = app.window(0);
    app.click(Role::Button, "Buy");
    let _ = app.window(1);
    look(&mut app);
    let rows = app.find(Role::Table, "Commands").items();
    assert_eq!(rows[1..], ["Buy", "Add"], "the newest is last, under the headers");
    app.click(Role::Cell, "Add");
    look(&mut app);
    app.expect(Role::Label, "sent by do.buy");
    app.expect(Role::Label, "The person");
    app.expect(Role::Label, "Rebuilt because shelf.add changed Shelf, which it reads");
    let _ = app.find_containing(Role::Label, "Count, ");
}

#[test]
fn an_app_that_is_not_recorded_has_no_line_of_time() {
    let mut app = inspected();
    app.engine_mut().host.runtime_mut().lose_past();
    app.click(Role::Tab, "Commands");
    let _ = app.window(0);
    app.click(Role::Button, "Buy");
    let _ = app.window(1);
    look(&mut app);
    app.expect(Role::Label, "Not recording");
    app.expect_none(Role::Slider, "Line of time");
    assert_eq!(app.find(Role::Table, "Commands").items()[1..], ["Buy", "Add"]);
    app.click(Role::Button, "Clear");
    look(&mut app);
    // Not only by its words: the tip of "Clear", on which the pointer rests,
    // says the same.
    let mut table = app.within(Role::Table, "Commands");
    let _ = table.find_containing(Role::Label, "No command has run");
}

#[test]
fn frames_charts_the_last_frames_of_the_window() {
    let mut app = desk().frames();
    app.press("Ctrl+Shift+I");
    let _ = app.window(1);
    let mut lines = show(&mut app, "Frames");
    // The render thread tells of a frame once it is drawn, for which a busy
    // machine may need a while.
    let given_up = Instant::now() + Duration::from_secs(10);
    while lines.is_empty() && Instant::now() < given_up {
        std::thread::sleep(Duration::from_millis(5));
        look(&mut app);
        lines = self::lines(&mut app, "Frames");
    }
    assert!(!lines.is_empty(), "the window drew at least its first frame");
    assert!(lines.iter().all(|line| line.starts_with("Frame ")), "{lines:?}");
    // The keys choose the line: the frames are drawn by the real clock, and
    // one that is told of late moves the lines away from a pointer.
    app.press("Tab Tab Home");
    look(&mut app);
    app.expect(Role::Label, "Layout");
}

#[test]
fn state_shows_the_components_and_who_reads_each_model() {
    let mut app = inspected();
    let lines = show(&mut app, "State");
    assert!(lines.iter().any(|line| line == "Components"), "{lines:?}");
    assert!(!lines.iter().any(|line| line.contains("Inspector")), "{lines:?}");
    choose(&mut app, "Shelf");
    let _ = app.find_containing(Role::Label, "Count");
}

#[test]
fn memory_shows_what_dukui_keeps_and_a_trim_frees_it() {
    let mut app = inspected();
    let lines = show(&mut app, "Memory");
    assert_eq!(lines, ["Pictures", "Text layouts", "Glyphs", "Layers", "Window buffers"]);
    choose(&mut app, "Text layouts");
    app.expect(Role::Label, "Freed when hidden");
    // Lines of the app's that no longer show stay kept until a trim.
    let _ = app.window(0);
    for _ in 0..20 {
        app.click(Role::Button, "Buy");
    }
    let _ = app.window(1);
    app.click(Role::Tab, "State");
    let _ = show(&mut app, "Memory");
    let holds = |app: &mut TestApp| {
        let size = app.find(Role::TreeItem, "Text layouts").description();
        size.strip_suffix(" KiB").and_then(|size| size.parse::<f64>().ok()).expect("a size")
    };
    let before = holds(&mut app);
    app.click(Role::Button, "Free as When Memory Is Critical");
    look(&mut app);
    let after = holds(&mut app);
    assert!(after < before, "{after} KiB of {before} KiB");
    let _ = app.window(0);
    app.expect(Role::Label, "Trimmed at [Critical]");
}

#[test]
fn an_app_whose_windows_are_hidden_gives_memory_back_beside_its_inspector() {
    let mut app = inspected();
    app.window(0).hide();
    app.advance(Duration::from_secs(31));
    app.window(0).show();
    app.expect(Role::Label, "Trimmed at [Hidden]");
}

#[test]
fn accessibility_counts_the_announcements_and_says_when_they_come_too_fast() {
    let mut app = inspected();
    let _ = show(&mut app, "Accessibility");
    app.expect(Role::Label, "Nothing was announced since the inspector opened.");
    let _ = app.window(0);
    app.click(Role::Button, "Order");
    app.settle();
    let _ = app.window(1);
    look(&mut app);
    app.expect(Role::Label, "2 announcements since the inspector opened.");
    let _ = app.find_containing(Role::Label, "Up to 2 announcements came within a second");
}

#[test]
fn a_frame_flashes_once_what_it_drew_and_then_the_app_rests() {
    let mut app = inspected();
    app.click(Role::Tab, "Frames");
    app.click(Role::CheckBox, "Flash What Each Frame Draws");
    let _ = app.window(0);
    // The tip of the button in focus comes up and is closed: beside one,
    // the window has no layer to flash in.
    app.advance(Duration::from_secs(1));
    app.press("Escape");
    app.engine_mut().host.shown_mut().keep_frames();
    let frames = |app: &mut TestApp| app.engine_mut().host.shown_mut().kept_frames().len();
    let began = app.engine_mut().now();
    app.run(Do::Buy);
    app.settle();
    let shown = frames(&mut app);
    // The frames' clock goes on while the test runs: on a busy machine the
    // flash can end before a frame shows it, or before this looks.
    let quick = app.engine_mut().now() - began < 100_000_000;
    assert!(!quick || shown == 2, "{shown} frames, not the app's and one that shows what it drew");
    app.advance(Duration::from_millis(200));
    let gone = frames(&mut app);
    assert!(!quick || gone == 1, "the flash goes in {gone} frames");
    assert!((2..=3).contains(&(shown + gone)), "{shown} frames, then {gone}");
    app.advance(Duration::from_secs(5));
    assert_eq!(frames(&mut app), 0, "the app does not rest");
}

#[test]
fn network_shows_what_was_sent_without_what_may_be_secret() {
    let mut app = inspected();
    let _ = app.window(0);
    app.click(Role::Button, "Order");
    app.settle();
    let _ = app.window(1);
    let lines = show(&mut app, "Network");
    assert_eq!(lines, ["https://shop.example/order"]);
    choose(&mut app, "https://shop.example/order");
    app.expect(Role::Label, "do.order");
    app.expect(Role::Label, "network.outbound");
}

/// The words of the app's window `n`.
fn words(app: &mut TestApp, n: usize) -> Vec<String> {
    let _ = app.window(n);
    let words = ["Compact", "Regular", "Expanded", "Saving", "Offline", "Touch"];
    let tree = app.tree();
    let read: Vec<&str> =
        (tree.order().into_iter()).filter_map(|id| Some(tree.node(id)?.name.as_str())).collect();
    words.iter().filter(|word| read.contains(*word)).map(|word| (*word).to_owned()).collect()
}

#[test]
fn each_switch_changes_the_app_and_goes_back_with_the_inspector() {
    let mut app = desk();
    app.set_power(TestPower::mains());
    app.set_supports(Feature::Touch, false);
    let before = words(&mut app, 0);
    app.press("Ctrl+Shift+I");
    let _ = app.window(1);
    app.click(Role::Tab, "Switches");
    for (switch, option) in
        [("Size class", "Compact"), ("Power saving", "On"), ("Network", "Offline"), ("Touch", "On")]
    {
        app.click(Role::ComboBox, switch);
        app.click(Role::ListItem, option);
    }
    assert_eq!(words(&mut app, 0), ["Compact", "Saving", "Offline", "Touch"]);
    app.click(Role::Button, "Another");
    assert_eq!(words(&mut app, 2), ["Compact", "Saving", "Offline", "Touch"]);
    let _ = app.window(1);
    app.press("Ctrl+Shift+I");
    assert_eq!(app.windows(), 2);
    assert_eq!([words(&mut app, 0), words(&mut app, 1)], [before.clone(), before]);
}

#[derive(Clone, Debug, PartialEq)]
enum FormCommand {
    Name(String),
    Note(Edit),
}

impl Commands for FormCommand {
    fn id(&self) -> &'static str {
        match self {
            FormCommand::Name(_) => "form.name",
            FormCommand::Note(_) => "form.note",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl SetsValue<String> for FormCommand {
    fn with_value(self, value: String) -> FormCommand {
        FormCommand::Name(value)
    }
}

impl SetsValue<Edit> for FormCommand {
    fn with_value(self, value: Edit) -> FormCommand {
        FormCommand::Note(value)
    }
}

/// A window whose widgets keep something of their own.
struct Form {
    name: String,
    note: TextDocument,
    rows: Vec<u32>,
}

impl Form {
    fn rows(&self) -> &[u32] {
        &self.rows
    }
}

impl Component for Form {
    type Command = FormCommand;

    fn view(&self) -> Element<FormCommand> {
        let row = |_: &Form, row: &u32| text(Text::data(&format!("Row {row}")));
        col![
            scroll(text(Text::verbatim("Scrolled"))),
            text_field(&self.name, FormCommand::Name).accessible_name(Text::verbatim("Name")),
            text_editor(&self.note, FormCommand::Note).accessible_name(Text::verbatim("Note")),
            list(Form::rows, row).into_element().height(Length::Fixed(100.0)),
        ]
        .into_element()
    }

    fn run(&mut self, command: FormCommand, _: &mut Cx<Form>) {
        match command {
            FormCommand::Name(name) => self.name = name,
            FormCommand::Note(edit) => drop(self.note.apply(edit)),
        }
    }
}

#[test]
fn elements_shows_what_a_widget_keeps_of_its_own() {
    let form = Form {
        name: "Ada".to_owned(),
        note: TextDocument::from("one\ntwo"),
        rows: (0..50).collect(),
    };
    let mut app = TestApp::showing(form);
    app.press("Ctrl+Shift+I");
    let _ = app.window(1);
    let lines = show(&mut app, "Elements");
    for (kind, told) in [
        ("scroll", "content"),
        ("text_field", "selection"),
        ("text_editor", "undo steps"),
        ("list", "rows"),
    ] {
        assert!(lines.iter().any(|line| line == kind), "{kind}: {lines:?}");
        choose(&mut app, kind);
        app.expect(Role::Label, told);
    }
}

#[test]
fn the_inspector_looks_like_its_goldens() {
    let mut app = inspected();
    // With no line chosen: what is told of one names a line of this file.
    let _ = show(&mut app, "Elements");
    app.snapshot("inspector-elements");
    app.click(Role::Tab, "Switches");
    look(&mut app);
    app.snapshot("inspector-switches");
}
