// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `merge_editor` in a window, as a person and the screen reader meet it.
//!
//! `Joining` is the app the tests share: a draft in an editor, whose component
//! applies what the editor sends and records how to undo it.

mod answers;
mod golden;
mod keys;
mod result;
mod scroll;
mod sides;

use std::cell::RefCell;
use std::rc::Rc;

use super::{MergeEditor, PastEnd, merge_editor};
use crate::access::{Action, Role};
use crate::merging::tests::draft_by;
use crate::merging::{Answer, MergeDraft, MergeEdit, Rules, Side, Standing};
use crate::testing::{Announcement, TestApp};
use crate::{Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Text, text};

/// The text before both sides.
pub(super) const BASE: &str = "\
//! Ways to a harbor.

/// The harbor that is nearest.
fn nearest(harbors: &[Harbor], ship: &Ship) -> Option<&Harbor> {
    let tide = Tide::now();
    let open = harbors.iter().filter(|harbor| harbor.is_open(tide));
    open.min_by_key(|harbor| harbor.way(ship))
}

/// How long a way takes.
fn hours(way: Way, speed: Knots) -> Hours {
    way.miles() / speed
}

/// What is found at most.
const LIMIT: usize = 20;
const LEAST: usize = 1;

/// How deep a ship goes.
fn depth(ship: &Ship) -> Feet {
    ship.keel() + ship.load()
}
";

/// The one side: the tide follows the moon, and the limit is higher.
pub(super) fn one() -> String {
    BASE.replace(
        "    let tide = Tide::now();\n",
        "    let moon = Moon::tonight();\n    let tide = Tide::at(moon.phase());\n",
    )
    .replace("usize = 20", "usize = 50")
}

/// The other side: the tide is the harbor's own, the limit is the map's, and a
/// way takes a moment more.
pub(super) fn other() -> String {
    BASE.replace("Tide::now()", "Tide::of(&harbors[0])")
        .replace("usize = 20", "usize = map::HARBORS")
        .replace("way.miles() / speed", "way.miles() / speed + MOORING")
}

/// Two places that both sides changed, and lines that the other one changed
/// alone.
pub(super) fn harbor() -> MergeDraft {
    draft_by(BASE, &one(), &other(), Rules::NONE)
}

/// The regions of `harbor`: the two places, and what the other side changed.
pub(super) const TIDE: usize = 1;
pub(super) const HOURS: usize = 3;
pub(super) const LIMIT: usize = 5;

/// The commands of `Joining`.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    Merge(MergeEdit),
    GoOn(PastEnd),
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Merge(_) => "joining.merge",
            Do::GoOn(_) => "joining.go-on",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

type Dress = fn(MergeEditor<Do, Do>) -> MergeEditor<Do, Do>;

/// What the tests see of the app while it runs.
#[derive(Clone)]
struct Seen {
    draft: Rc<RefCell<MergeDraft>>,
    told: Rc<RefCell<Vec<Do>>>,
}

impl Seen {
    fn text(&self) -> String {
        self.draft.borrow().text_so_far().to_string()
    }

    fn answer(&self, region: usize) -> Option<Answer> {
        self.draft.borrow().place_at(region).and_then(|place| place.answer().cloned())
    }

    fn at(&self) -> Option<usize> {
        self.draft.borrow().at()
    }

    fn told(&self) -> Vec<Do> {
        self.told.take()
    }
}

/// A draft in an editor.
struct Joining {
    draft: MergeDraft,
    dress: Dress,
    /// Nothing can be done now.
    locked: bool,
    seen: Seen,
}

impl Joining {
    fn new(draft: MergeDraft) -> Joining {
        let seen = Seen { draft: Rc::new(RefCell::new(draft.clone())), told: Rc::default() };
        Joining { draft, dress: |view| view, locked: false, seen }
    }

    fn dressed(mut self, dress: Dress) -> Joining {
        self.dress = dress;
        self
    }

    fn locked(mut self) -> Joining {
        self.locked = true;
        self
    }

    /// In a window `width` wide.
    fn shown(self, width: u32) -> (TestApp, Seen) {
        let seen = self.seen.clone();
        let mut app = TestApp::showing(self);
        app.resize(width, 900);
        app.settle();
        (app, seen)
    }
}

/// The editor as the tests and the pictures show it.
fn editor(draft: &MergeDraft) -> MergeEditor<Do, Do> {
    merge_editor(draft, Do::Merge)
        .accessible_name(Text::verbatim("find.rs"))
        .side(Side::One, Text::verbatim("moon-phases"), text(Text::verbatim("moon-phases")))
        .side(Side::Other, Text::verbatim("harbor-search"), text(Text::verbatim("harbor-search")))
        .settled_by(Text::verbatim("Settled already"))
}

impl Component for Joining {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        (self.dress)(editor(&self.draft)).into_element()
    }

    fn run(&mut self, command: Do, cx: &mut Cx<Joining>) {
        self.seen.told.borrow_mut().push(command.clone());
        if let Do::Merge(edit) = command
            && let Some(back) = self.draft.apply(edit)
        {
            cx.undo(Do::Merge(back));
        }
        *self.seen.draft.borrow_mut() = self.draft.clone();
    }

    fn command_state(&self, _: &Do) -> CommandState {
        if self.locked {
            CommandState::unavailable(Text::verbatim("The merge is over"))
        } else {
            CommandState::available()
        }
    }
}

/// What the reader was given to say since `before`.
fn said(app: &mut TestApp, before: usize) -> Vec<String> {
    app.announcements().into_iter().skip(before).map(|Announcement { text, .. }| text).collect()
}

/// The middle of a line's box on a side.
fn box_of(app: &mut TestApp, line: &str) -> (f64, f64) {
    let place = app.find(Role::ListItem, line).place().expect("the line is in view");
    let [x, y, _, height] = place.map(f64::from);
    (x + BOX, y + height / 2.0)
}

/// How far from the left edge of a side the middle of its boxes is.
const BOX: f64 = 18.0;

/// Presses and lets go at `at`.
fn click_at(app: &mut TestApp, at: (f64, f64)) {
    app.press_at(at);
    app.release_at(at);
    app.settle();
}

/// The name of the place's lines, as the reader has them.
const MOON: &str = "moon-phases, line 5, changed,     let moon = Moon::tonight();";
const PHASE: &str = "moon-phases, line 6, changed,     let tide = Tide::at(moon.phase());";
const OWN: &str = "harbor-search, line 5, changed,     let tide = Tide::of(&harbors[0]);";

/// What a place has is another answer, and what it stands at.
fn standing(seen: &Seen, region: usize) -> Standing {
    seen.draft.borrow().place_at(region).expect("it is a place").standing()
}
