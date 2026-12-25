// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the items of a collection drew, drawn again while nothing in them
//! changes, and their icons and grounds, each made once: which items paint
//! at each change, and that the window looks as it does with everything
//! painted.

use std::cell::RefCell;
use std::collections::HashMap;

use dukui_platform::{Button, PointerKind, ScrollPhase};

use super::{
    GridColumns, GridFlow, RowState, Selecting, Selection, SelectionChange, grid_list, list,
};
use crate::element::{ElementKind, Kind};
use crate::layout::Size;
use crate::render::Painter;
use crate::style::{Scheme, Token};
use crate::testing::{Direction, Modifiers, TestApp};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Keys, Origin, Text, access, button,
    row, text,
};

thread_local! {
    /// The files whose marks painted, in order.
    static PAINTED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// The files that painted since this was last asked.
fn painted() -> Vec<u32> {
    PAINTED.with_borrow_mut(std::mem::take)
}

/// The mark of the file `0`, a square that notes when it paints.
struct Mark(u32);

impl ElementKind for Mark {
    fn name(&self) -> &'static str {
        "mark"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(MarkWidget(self.0))
    }
}

struct MarkWidget(u32);

impl AnyWidget for MarkWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn std::any::Any = element;
        if let Some(mark) = element.downcast_ref::<Mark>()
            && mark.0 != self.0
        {
            self.0 = mark.0;
            cx.repaint();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(12.0, 12.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        PAINTED.with_borrow_mut(|painted| painted.push(self.0));
        painter.fill(&cx.bounds(), cx.color(Token::Accent));
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    List,
    Icons,
    Down,
}

const SHAPES: [Shape; 3] = [Shape::List, Shape::Icons, Shape::Down];

#[derive(Clone, Debug, PartialEq)]
enum Work {
    Choose(SelectionChange<u32>),
    /// The app chooses these files.
    Mark(Vec<u32>),
    /// Stars the file, which already has a star or not.
    Star(u32, bool),
    Name(u32, String),
    Delete(u32),
}

impl Commands for Work {
    fn id(&self) -> &'static str {
        match self {
            Work::Choose(_) => "work.choose",
            Work::Mark(_) => "work.mark",
            Work::Star(..) => "work.star",
            Work::Name(..) => "work.name",
            Work::Delete(_) => "work.delete",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        match self {
            Work::Star(_, true) => Some(Text::verbatim("Starred")),
            Work::Star(_, false) => Some(Text::verbatim("Star")),
            _ => None,
        }
    }
}

/// Nine hundred files, some of which got other names.
struct Files {
    shape: Shape,
    chosen: Selection<u32>,
    names: HashMap<u32, String>,
    starred: Option<u32>,
    deleting: Option<u32>,
}

// The builders call these with the component, read or not, and give an item
// by reference, which a number is.
#[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
impl Files {
    fn show(shape: Shape) -> TestApp {
        let files = Files {
            shape,
            chosen: Selection::default(),
            names: HashMap::new(),
            starred: None,
            deleting: None,
        };
        let mut app = TestApp::showing(files);
        app.resize(420, 200);
        app.settle();
        // The first look, which paints every item described.
        let _ = app.drawn_twice();
        painted();
        app
    }

    fn ids(&self) -> Keys<u32> {
        (1..=900).collect()
    }

    fn name(&self, file: &u32) -> Text {
        Text::from(self.names.get(file).cloned().unwrap_or_else(|| format!("File {file}")))
    }

    fn state(&self, file: &u32) -> RowState<Work> {
        if self.deleting == Some(*file) {
            RowState::busy(Text::verbatim("Deleting"))
        } else {
            RowState::plain()
        }
    }

    fn row(&self, file: &u32) -> Element<Work> {
        row![
            Element::new(Kind::Widget(std::rc::Rc::new(Mark(*file))), Vec::new(), false),
            crate::icon::decorative("folder"),
            text(self.name(file)).single_line(),
            button(Work::Star(*file, self.starred == Some(*file))),
        ]
        .padding(4.0)
        .into_element()
    }
}

impl Component for Files {
    type Command = Work;

    fn view(&self) -> Element<Work> {
        macro_rules! files {
            ($collection:expr) => {
                $collection
                    .selection(&self.chosen, Work::Choose)
                    .selecting(Selecting::new().by_frame().check_boxes(true))
                    .row_state(Files::state)
                    .accessible_name(Text::verbatim("Files"))
                    .into_element()
            };
        }
        let icons = || grid_list(Files::ids, Files::row).columns(GridColumns::Fill(130.0));
        match self.shape {
            Shape::List => files!(list(Files::ids, Files::row)),
            Shape::Icons => files!(icons()),
            Shape::Down => files!(icons().flow(GridFlow::Down)),
        }
    }

    fn run(&mut self, command: Work, _: &mut Cx<Files>) {
        match command {
            Work::Choose(change) => self.chosen.apply(change),
            Work::Mark(files) => self.chosen.select_keys(files),
            Work::Star(file, _) => self.starred = Some(file),
            Work::Name(file, name) => drop(self.names.insert(file, name)),
            Work::Delete(file) => self.deleting = Some(file),
        }
    }
}

const NONE: [u32; 0] = [];

/// Has the window drawn, and says which files' marks painted for it.
fn painted_by(app: &mut TestApp) -> Vec<u32> {
    app.settle();
    drop(app.scroll_layers());
    let mut files = painted();
    files.sort_unstable();
    files.dedup();
    files
}

/// Places on the name of file 1, on its button, and on the item under it.
const FIRST: (f64, f64) = (40.0, 16.0);
const BUTTON: (f64, f64) = (98.0, 16.0);
const BELOW: (f64, f64) = (40.0, 48.0);

fn press(app: &mut TestApp, pressed: bool, at: (f64, f64)) {
    app.pointer(PointerKind::Button { button: Button::Primary, pressed }, at, Modifiers::NONE);
}

fn send(app: &mut TestApp, work: Work) {
    app.send_as(work, Origin::App);
}

#[test]
fn only_the_items_that_changed_paint() {
    for shape in SHAPES {
        let mut app = Files::show(shape);
        app.pointer(PointerKind::Move, FIRST, Modifiers::NONE);
        assert_eq!(painted_by(&mut app), NONE, "{shape:?}: the pointer on file 1");
        app.pointer(PointerKind::Move, BELOW, Modifiers::NONE);
        assert_eq!(painted_by(&mut app), NONE, "{shape:?}: the pointer on the one below");
        send(&mut app, Work::Name(3, "Holiday".to_owned()));
        assert_eq!(painted_by(&mut app), [3], "{shape:?}: another name");
        send(&mut app, Work::Star(2, false));
        assert_eq!(painted_by(&mut app), [2], "{shape:?}: other words on its button");
        send(&mut app, Work::Mark(vec![1, 3]));
        assert_eq!(painted_by(&mut app), [1, 3], "{shape:?}: chosen, on another ground");
        send(&mut app, Work::Mark(vec![1]));
        assert_eq!(painted_by(&mut app), [3], "{shape:?}: chosen no more");
    }
}

/// Two fingers on a touchpad that move the items by `by` pixels.
fn scroll(app: &mut TestApp, by: f64) {
    let phase = ScrollPhase::Update;
    let kind = PointerKind::Scroll { x: 0.0, y: by, precise: true, phase };
    app.pointer(kind, BELOW, Modifiers::NONE);
}

#[test]
fn a_scroll_paints_only_the_items_it_brings() {
    for shape in SHAPES {
        let mut app = Files::show(shape);
        // The bar leaves its track for a touchpad, which gives the items
        // other places, and the first items are described before their
        // sizes are known.
        scroll(&mut app, 3_000.0);
        painted_by(&mut app);
        let mut seen = Vec::new();
        for _ in 0..4 {
            scroll(&mut app, 200.0);
            let brought = painted_by(&mut app);
            assert!(
                brought.iter().all(|file| !seen.contains(file)),
                "{shape:?}: {brought:?} again"
            );
            seen.extend(brought);
        }
        assert!(seen.len() > 20, "{shape:?}: four screens brought {seen:?}");
    }
}

/// Something that happens to the window, and what to call it.
type Step = (&'static str, fn(&mut TestApp));

/// What a person, the app and the desktop do, one after the other.
const STEPS: [Step; 15] = [
    ("the pointer on a file", |app| {
        app.pointer(PointerKind::Move, FIRST, Modifiers::NONE);
    }),
    ("the pointer on its button", |app| {
        app.pointer(PointerKind::Move, BUTTON, Modifiers::NONE);
    }),
    ("its button pressed", |app| {
        press(app, true, BUTTON);
        press(app, false, BUTTON);
    }),
    ("the focus on the files", |app| app.press("Tab")),
    ("the keyboard on the next file", |app| app.press("Down")),
    ("files added to the chosen", |app| app.press("Shift+Down")),
    ("a frame drawn over files", |app| {
        app.pointer(PointerKind::Move, (400.0, 190.0), Modifiers::NONE);
        press(app, true, (400.0, 190.0));
        app.pointer(PointerKind::Move, BELOW, Modifiers::NONE);
        app.settle();
        press(app, false, BELOW);
    }),
    ("a scroll by less than a row", |app| {
        scroll(app, 7.0);
    }),
    ("another name", |app| send(app, Work::Name(4, "Holiday".to_owned()))),
    ("a file being deleted", |app| send(app, Work::Delete(4))),
    ("everything chosen", |app| app.press("Ctrl+A")),
    ("the dark look", |app| app.set_scheme(Scheme::Dark)),
    ("larger text", |app| app.set_text_size(200)),
    ("a screen further", |app| app.press("PageDown")),
    ("a language that runs to the left", |app| app.set_direction(Direction::RightToLeft)),
];

#[test]
fn what_is_drawn_again_looks_as_what_is_drawn_anew() {
    for shape in SHAPES {
        let mut app = Files::show(shape);
        for (what, step) in STEPS {
            step(&mut app);
            app.settle();
            let [again, anew] = app.drawn_twice();
            assert!(again == anew, "{shape:?}: after {what}, an item shows what it was before");
        }
    }
}
