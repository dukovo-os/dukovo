// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the inspector's window shows, as its host takes it from the app
//! (`host/inspecting.rs`), and what its controls ask of the host.
//!
//! Every panel is an [`Outline`]: lines that hold lines, with facts of the
//! chosen one. A [`Seen`] holds nothing of the app, only words, so showing
//! one keeps nothing alive and reads nothing twice.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::steps::{Row, TimeLine};
use super::switches::Switches;
use crate::layout::Rect;
use crate::{FileRef, Text};

/// A part of the inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Panel {
    #[default]
    Elements,
    Commands,
    Accessibility,
    Frames,
    State,
    Memory,
    Network,
    Switches,
}

impl Panel {
    pub(crate) const ALL: [Panel; 8] = [
        Panel::Elements,
        Panel::Commands,
        Panel::Accessibility,
        Panel::Frames,
        Panel::State,
        Panel::Memory,
        Panel::Network,
        Panel::Switches,
    ];

    /// The end of its messages' names.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Panel::Elements => "elements",
            Panel::Accessibility => "accessibility",
            Panel::Commands => "commands",
            Panel::Frames => "frames",
            Panel::State => "state",
            Panel::Memory => "memory",
            Panel::Network => "network",
            Panel::Switches => "switches",
        }
    }

    /// Whether what it shows changes with nothing the runtime records, so
    /// the host looks at it again by the clock.
    pub(crate) fn runs_by_itself(self) -> bool {
        matches!(self, Panel::Frames | Panel::State | Panel::Network)
    }
}

/// The message `dukui-inspector-{name}`.
pub(crate) fn message(name: &str) -> Text {
    Text::message(format!("dukui-inspector-{name}"))
}

/// What a line is of, within its panel: it stays the same from one look at
/// the app to the next.
pub(crate) type Key = u64;

/// A line of an [`Outline`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub(crate) title: Text,
    /// Smaller words after the title.
    pub(crate) note: Option<Text>,
    /// Something is wrong with it: a rule it breaks, a frame over its
    /// budget, a request that was refused.
    pub(crate) wrong: bool,
    pub(crate) children: Vec<Key>,
}

impl Line {
    pub(crate) fn new(title: Text) -> Line {
        Line { title, note: None, wrong: false, children: Vec::new() }
    }

    pub(crate) fn note(mut self, note: Option<Text>) -> Line {
        self.note = note;
        self
    }

    pub(crate) fn wrong(mut self, wrong: bool) -> Line {
        self.wrong = wrong;
        self
    }
}

/// One thing told of the chosen line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fact {
    pub(crate) name: Text,
    pub(crate) says: Text,
}

impl Fact {
    /// The fact whose name is the message `dukui-inspector-fact-{name}`.
    pub(crate) fn new(name: &str, says: impl Into<Text>) -> Fact {
        Fact { name: message(&format!("fact-{name}")), says: says.into() }
    }

    /// The fact that the app's code calls `name`.
    pub(crate) fn of_code(name: &str, says: &str) -> Fact {
        Fact { name: Text::data(name), says: Text::data(says) }
    }
}

/// Lines that hold lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Outline {
    pub(crate) roots: Vec<Key>,
    pub(crate) lines: HashMap<Key, Line>,
}

impl Outline {
    /// Adds `line` as the last in `parent`, or as the last root. One whose
    /// key the outline has already is left out.
    pub(crate) fn add(&mut self, parent: Option<Key>, key: Key, line: Line) {
        if self.lines.contains_key(&key) {
            return;
        }
        match parent.and_then(|parent| self.lines.get_mut(&parent)) {
            Some(parent) => parent.children.push(key),
            None => self.roots.push(key),
        }
        self.lines.insert(key, line);
    }

    pub(crate) fn line(&self, key: Key) -> Option<&Line> {
        self.lines.get(&key)
    }

    /// The lines around `key`, the outermost first.
    pub(crate) fn around(&self, key: Key) -> Vec<Key> {
        let mut parents = HashMap::new();
        for (parent, line) in &self.lines {
            parents.extend(line.children.iter().map(|child| (*child, *parent)));
        }
        let mut around = Vec::new();
        let mut at = key;
        while let Some(parent) = parents.get(&at) {
            around.push(*parent);
            at = *parent;
        }
        around.reverse();
        around
    }
}

/// How long one frame took in each of its steps, in milliseconds, in the
/// order they ran: views, layout, drawing, and the render thread's part.
pub(crate) type Steps = [f64; 4];

/// The last frames, the oldest first, for the chart over the Frames
/// panel's lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Chart {
    pub(crate) frames: Vec<Steps>,
    /// The time a frame may take, in milliseconds.
    pub(crate) budget: f64,
}

/// What the inspector shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Seen {
    /// The titles of the app's windows, in the order they opened.
    pub(crate) windows: Vec<Text>,
    /// Which of them is inspected.
    pub(crate) window: u32,
    pub(crate) panel: Panel,
    /// What holds for the panel as a whole, over its lines.
    pub(crate) summary: Vec<Text>,
    pub(crate) outline: Outline,
    /// The rows of the Commands panel, the newest last.
    pub(crate) rows: Vec<Row>,
    /// Whether what enters the app is written down, from its start.
    pub(crate) recording: bool,
    /// What the Commands panel shows of that, at its foot.
    pub(crate) line: Option<TimeLine>,
    /// What the host can do with that past.
    pub(crate) beside: Can,
    /// What went wrong as it was shown or saved.
    pub(crate) trouble: Option<Text>,
    /// The line whose facts these are.
    pub(crate) chosen: Option<Key>,
    pub(crate) facts: Vec<Fact>,
    pub(crate) chart: Option<Chart>,
    /// The next press in the app's window picks an element.
    pub(crate) picking: bool,
    /// Each frame flashes what it drew.
    pub(crate) flashing: bool,
    pub(crate) switches: Switches,
}

/// A [`Seen`] on its way in a command. Two are the same when they are one.
#[derive(Clone, Debug)]
pub(crate) struct Look(pub(crate) Arc<Seen>);

impl PartialEq for Look {
    fn eq(&self, other: &Look) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What the host can do with an app's past.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Can {
    /// Show the app as it was, in a second window.
    pub(crate) go: bool,
    /// Have a test written into the app's project.
    pub(crate) make_tests: bool,
}

/// What the inspector's window asks of the host.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    /// Shows another panel.
    Show(Panel),
    /// Inspects the window of that place among [`Seen::windows`].
    Inspect(u32),
    /// Tells of the line, and marks its element in the app's window.
    Choose(Option<Key>),
    /// The next press in the app's window picks an element, or no longer.
    Pick(bool),
    /// Flashes what each frame draws, or no longer.
    Flash(bool),
    /// Forgets the commands that ran.
    Clear,
    /// Shows the app as it was after the step of this number, in a second
    /// window, or in none any more.
    Go(Option<usize>),
    /// Has a test written that begins after the step of this number.
    MakeTest(usize),
    /// Writes the app's recording into the file, up to the step of this
    /// number, or all of it.
    Save(FileRef, Option<usize>),
    /// Gives memory back at that level, as [`super::memory::LEVELS`]
    /// numbers it.
    Trim(u32),
    /// Turns a switch to its option of that number.
    Switch(super::switches::Switch, u32),
}

/// The asks of the inspector's window, until its host takes them.
#[derive(Debug, Default)]
pub(crate) struct Asks(RefCell<Vec<Ask>>);

impl Asks {
    pub(crate) fn push(&self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }

    pub(crate) fn take(&self) -> Vec<Ask> {
        self.0.take()
    }
}

/// The place `rect` as a developer writes one: `240 × 32 at 12, 48`, in
/// logical pixels.
pub(crate) fn place(rect: Rect) -> Text {
    message("place")
        .arg("width", tenths(rect.width()))
        .arg("height", tenths(rect.height()))
        .arg("x", tenths(rect.left()))
        .arg("y", tenths(rect.top()))
}

/// `value` rounded to a tenth.
pub(crate) fn tenths(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// `bytes` as a person reads a size.
pub(crate) fn size(bytes: usize) -> Text {
    const KIB: f64 = 1024.0;
    let bytes = bytes as f64;
    if bytes < KIB {
        message("bytes").arg("count", bytes)
    } else if bytes < KIB * KIB {
        message("kib").arg("count", tenths(bytes / KIB))
    } else {
        message("mib").arg("count", tenths(bytes / (KIB * KIB)))
    }
}

/// `time` in milliseconds.
pub(crate) fn milliseconds(time: std::time::Duration) -> Text {
    let time = time.as_secs_f64() * 1e3;
    message("ms").arg("time", (time * 100.0).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_around_a_line_are_told_outermost_first() {
        let mut outline = Outline::default();
        let line = || Line::new(Text::verbatim("line"));
        outline.add(None, 1, line());
        outline.add(Some(1), 2, line());
        outline.add(Some(2), 3, line());
        outline.add(Some(1), 4, line());
        outline.add(Some(1), 3, line());
        assert_eq!(outline.around(3), [1, 2]);
        assert_eq!(outline.line(1).unwrap().children, [2, 4], "a key is in one place");
        assert_eq!(outline.roots, [1]);
        assert!(outline.around(9).is_empty());
    }

    #[test]
    fn a_size_is_read_in_the_unit_that_fits_it() {
        let read = |bytes| format!("{:?}", size(bytes));
        assert!(read(512).contains("bytes") && read(2048).contains("kib"));
        assert!(read(3 << 20).contains("mib"));
    }
}
