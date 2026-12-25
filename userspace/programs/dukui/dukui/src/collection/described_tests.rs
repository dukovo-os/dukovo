// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How many rows a list describes with each frame: first what is in view,
//! then a part of the screens around it at a time.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use dukui_platform::{Button, PointerKind, ScrollPhase};

use super::{GridColumns, GridFlow, Selection, SelectionChange, grid_list, list};
use crate::layout::Length;
use crate::testing::{Modifiers, TestApp};
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Keys, Text, row, text};

thread_local! {
    /// How many files were described until the app's first look was done.
    static FIRST: Cell<usize> = const { Cell::new(0) };
    /// The files described, in order.
    static DESCRIBED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    List,
    Icons,
    Down,
    /// More to a quarter of a screen than are but a few.
    Small,
}

const SHAPES: [Shape; 4] = [Shape::List, Shape::Icons, Shape::Down, Shape::Small];

/// How many items a frame describes at the least.
const FEW: usize = 100;

#[derive(Clone, Debug, PartialEq)]
enum Work {
    Choose(SelectionChange<u32>),
    /// Opens another folder: shows files that none of those before are.
    Go(u32),
}

impl Commands for Work {
    fn id(&self) -> &'static str {
        match self {
            Work::Choose(_) => "work.choose",
            Work::Go(_) => "work.go",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

/// Files 40 pixels tall in a window of 400 by 800: 20 to a screen of the
/// list, 4 to a row of the grid, and 20 to a column. Small ones are 10 pixels
/// tall and 20 to a row.
struct Files {
    shape: Shape,
    chosen: Selection<u32>,
    first: u32,
}

// The builders call these with the component, read or not, and give an item
// by reference, which a number is.
#[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
impl Files {
    fn show(shape: Shape) -> TestApp {
        let mut app = TestApp::showing(Files { shape, chosen: Selection::default(), first: 1 });
        app.resize(400, 800);
        app.settle();
        FIRST.set(DESCRIBED.take().len());
        app
    }

    fn ids(&self) -> Keys<u32> {
        (self.first..self.first + 100_000).collect()
    }

    fn row(&self, file: &u32) -> Element<Work> {
        DESCRIBED.with_borrow_mut(|described| described.push(*file));
        let height = if self.shape == Shape::Small { 10.0 } else { 40.0 };
        row![text(Text::from(file.to_string()))].height(Length::Fixed(height)).into_element()
    }
}

impl Component for Files {
    type Command = Work;

    fn view(&self) -> Element<Work> {
        let wide = if self.shape == Shape::Small { 20.0 } else { 90.0 };
        let icons = || grid_list(Files::ids, Files::row).columns(GridColumns::Fill(wide));
        match self.shape {
            Shape::List => list(Files::ids, Files::row)
                .selection(&self.chosen, Work::Choose)
                .on_activate(Work::Go)
                .into_element(),
            Shape::Icons | Shape::Small => {
                icons().selection(&self.chosen, Work::Choose).on_activate(Work::Go).into_element()
            }
            Shape::Down => icons()
                .flow(GridFlow::Down)
                .selection(&self.chosen, Work::Choose)
                .on_activate(Work::Go)
                .into_element(),
        }
    }

    fn run(&mut self, command: Work, _: &mut Cx<Files>) {
        match command {
            Work::Choose(change) => self.chosen.apply(change),
            Work::Go(file) => {
                self.first = file + 500_000;
                self.chosen = Selection::default();
            }
        }
    }
}

/// How many files each of the app's next frames describes, but for those
/// that describe none.
fn described_by_frame(app: &mut TestApp) -> Vec<usize> {
    let mut frames = Vec::new();
    loop {
        let more = app.next_frame();
        frames.push(DESCRIBED.take().len());
        if !more {
            frames.retain(|files| *files > 0);
            return frames;
        }
    }
}

/// How many files are in view, with a row or a column that is partly, and
/// how many a quarter of a screen has.
fn view_and_step(shape: Shape) -> (usize, usize) {
    match shape {
        Shape::List => (21, 5),
        Shape::Icons => (4 * 21, 4 * 5),
        Shape::Down => (20 * 5, 20),
        Shape::Small => (20 * 81, 20 * 20),
    }
}

/// The frames of a view that has nothing described, in the middle: each
/// describes a few files at the least, as long as there are any.
fn view_then_steps(shape: Shape) -> Vec<usize> {
    let (view, step) = view_and_step(shape);
    let mut left = view + 8 * step;
    let mut frames = Vec::new();
    while left > 0 {
        let part = if frames.is_empty() { view } else { step };
        frames.push(part.max(FEW).min(left));
        left -= frames[frames.len() - 1];
    }
    frames
}

/// Presses `times` times on a file, with no frame between them, and gives
/// what the frames after describe.
fn click(app: &mut TestApp, times: usize) -> Vec<usize> {
    for pressed in [true, false].repeat(times) {
        let kind = PointerKind::Button { button: Button::Primary, pressed };
        app.pointer(kind, (50.0, 50.0), Modifiers::NONE);
    }
    described_by_frame(app)
}

fn scroll(app: &mut TestApp, by: f64) -> Vec<usize> {
    let kind = PointerKind::Scroll { x: 0.0, y: by, precise: true, phase: ScrollPhase::Update };
    app.pointer(kind, (50.0, 50.0), Modifiers::NONE);
    described_by_frame(app)
}

#[test]
fn a_jump_describes_what_is_in_view_and_then_a_part_with_each_frame() {
    for shape in SHAPES {
        let mut app = Files::show(shape);
        assert_eq!(scroll(&mut app, 50_000.0), view_then_steps(shape), "{shape:?}");
        assert!(scroll(&mut app, 0.0).is_empty(), "{shape:?}: and then no more");
    }
}

#[test]
fn a_scroll_describes_what_is_a_screen_ahead_once_some_of_it_is_missing() {
    for shape in SHAPES {
        let mut app = Files::show(shape);
        scroll(&mut app, 50_000.0);
        let (_, step) = view_and_step(shape);
        // A quarter of a screen, a few pixels at a time.
        let screen = if shape == Shape::Down { 400.0 } else { 800.0 };
        let frames: Vec<usize> = (0..20).flat_map(|_| scroll(&mut app, screen / 80.0)).collect();
        assert!((1..=2).contains(&frames.len()), "{shape:?}: {frames:?}");
        assert!(frames.iter().sum::<usize>() >= step / 2, "{shape:?}: {frames:?}");
    }
}

#[test]
fn another_folder_is_described_as_a_jump_is() {
    for shape in SHAPES {
        let mut app = Files::show(shape);
        scroll(&mut app, 50_000.0);
        let (view, step) = view_and_step(shape);
        let all = view + 8 * step;
        assert_eq!(click(&mut app, 1), [all], "{shape:?}: the same files, one of them chosen");
        app.advance(Duration::from_secs(1));
        assert!(DESCRIBED.take().is_empty(), "{shape:?}: nothing changes meanwhile");
        let frames = click(&mut app, 2);
        // The first describes what is in view, and may take the next part.
        assert!(frames[0] <= view.max(FEW) + step.max(FEW), "{shape:?}: {frames:?}");
        assert!(frames[1..].iter().all(|files| *files <= step.max(FEW)), "{shape:?}: {frames:?}");
        assert_eq!(frames.iter().sum::<usize>(), all, "{shape:?}: {frames:?}");
    }
}

#[test]
fn the_first_look_describes_few_rows_to_learn_their_height() {
    for shape in SHAPES {
        Files::show(shape);
        let (view, step) = view_and_step(shape);
        let (first, wanted) = (FIRST.take(), view + 4 * step);
        // Less than a part may be left for a scroll to take in.
        assert!(
            (wanted - step / 2..wanted / 4 * 5).contains(&first),
            "{shape:?}: {first} for {wanted}"
        );
    }
}
