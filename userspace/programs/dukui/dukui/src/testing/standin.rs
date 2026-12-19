// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window that stands in for Mail's until the list and the split are
//! built (PR 4a and 4b): a column of rows beside a pane of wrapped text
//! and buttons, made of DukUI's own widgets and laid out and painted by
//! the window tree an app's window has.
//!
//! The nightly speed report resizes it (`dukui-test resize`), so what it
//! holds is what a resize costs in Mail: many rows that are measured
//! again when the window's height changes, and paragraphs that are
//! wrapped again when its width does. [`Standin::frame`] lays the window
//! out at a size and scale and returns what the render thread draws.
//!
//! When a resize row is slow, time [`Standin::frame`] apart from the
//! render thread: the layout of the rows and the wrapping of the text
//! are in it, and the drawing is not.

use std::rc::Rc;
use std::sync::Arc;

use dukui_render::scene::Scene;
use dukui_text::{Fonts, Shaper};
use dukui_tokens::Resolved;

use crate::command::Commands;
use crate::controls::{button, text};
use crate::element::{Element, IntoElement};
use crate::i18n::Catalog;
use crate::layout::{Arrangement, Length, Size, arrange, scroll};
use crate::style::Scheme;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Env, Shared};
use crate::{Attributes, Text, button_row, col, row};

/// How many rows the column holds: more than a window shows at any size
/// of the speed report, so that the column scrolls as Mail's list does.
pub const ROWS: usize = 400;

/// How wide the column is, in points.
const COLUMN: f64 = 320.0;

/// The commands the buttons send. Nothing runs them: the window is drawn,
/// never used.
#[derive(Clone, Debug, PartialEq)]
enum Pane {
    Reply,
    Archive,
    Delete,
}

impl Commands for Pane {
    fn id(&self) -> &'static str {
        match self {
            Pane::Reply => "standin.reply",
            Pane::Archive => "standin.archive",
            Pane::Delete => "standin.delete",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// The words of the row `number`: a sender, a subject and a time, as a
/// list of mail has them, different in length from row to row so that no
/// two rows wrap alike.
fn row_words(number: usize) -> (String, String, String) {
    const SENDERS: [&str; 5] =
        ["Ada Lovelace", "Grace Hopper", "Alan Turing", "Mary Jackson", "Dennis"];
    const SUBJECTS: [&str; 4] = [
        "Lunch on Thursday?",
        "The schedule for the next release, with the changes we talked about",
        "Re: photos",
        "Your receipt from the corner shop",
    ];
    let sender = SENDERS[number % SENDERS.len()].to_owned();
    let subject = format!("{} ({number})", SUBJECTS[number % SUBJECTS.len()]);
    let time = format!("{}:{:02}", 8 + number % 12, number * 7 % 60);
    (sender, subject, time)
}

/// The paragraph the pane holds several times over: long enough to wrap
/// on several lines at the narrowest size of the report.
const PARAGRAPH: &str = "The notes from Tuesday are attached. The first part covers the \
    schedule, the second the open questions, and the last one what each of us has promised to \
    do before we meet again. Please read it before Thursday, and reply with anything that is \
    missing or wrong, so that the next version is the one everybody has seen.";

/// How many paragraphs the pane holds.
const PARAGRAPHS: usize = 6;

/// The column of rows.
fn column() -> Element<Pane> {
    let rows = (0..ROWS).map(|number| {
        let (sender, subject, time) = row_words(number);
        col![row![text(sender), text(time).caption()].spacing(8.0), text(subject),].padding(8.0)
    });
    scroll(arrange(Arrangement::Col, rows)).width(Length::Fixed(COLUMN)).into_element()
}

/// The pane of wrapped text and buttons.
fn pane() -> Element<Pane> {
    let paragraphs = (0..PARAGRAPHS).map(|_| text(Text::data(PARAGRAPH)).into_element());
    col![
        text(Text::data("Notes from Tuesday")).heading(),
        arrange(Arrangement::Col, paragraphs).spacing(8.0),
        button_row![button(Pane::Reply).primary(), button(Pane::Archive), button(Pane::Delete)],
    ]
    .spacing(12.0)
    .padding(16.0)
    .width(Length::Fill)
}

/// The stand-in window's whole view.
fn view() -> Element<Pane> {
    row![column(), pane()].spacing(0.0)
}

/// The stand-in window: its view in a window tree, laid out and painted
/// at the size and scale a configure gives.
pub struct Standin {
    tree: WindowTree,
    shared: Shared,
    scale: f64,
}

impl Standin {
    /// The stand-in with the system's fonts and icons, as a window of an
    /// app has them.
    #[must_use]
    pub fn system() -> Standin {
        let shared = Shared::new(Shaper::new(Fonts::system()), Catalog::new());
        Standin::with(shared)
    }

    /// The stand-in with the fonts built into the tests, which draw the
    /// same on every machine.
    #[must_use]
    pub fn for_tests() -> Standin {
        Standin::with(Shared::for_tests())
    }

    fn with(shared: Shared) -> Standin {
        let mut tree = WindowTree::new(environment(&shared, 1.0));
        tree.show(&view().node);
        Standin { tree, shared, scale: 1.0 }
    }

    /// Lays the window out at `width` by `height` points at `scale`
    /// device pixels to a point, and draws it.
    ///
    /// A new scale makes a new environment, as a window that moves to
    /// another screen has, so every row is measured again; a size alone
    /// measures what its constraints change.
    pub fn frame(&mut self, width: f64, height: f64, scale: f64) -> Arc<Scene> {
        // A scale is a number the window server gives, never a calculated
        // one, so an exact comparison finds the same scale again.
        #[expect(clippy::float_cmp, reason = "the window server's scale is compared with itself")]
        let changed = scale != self.scale;
        if changed {
            self.scale = scale;
            self.tree.set_env(environment(&self.shared, scale));
        }
        self.tree.layout(Size::new(width, height));
        Arc::new(self.tree.paint())
    }

    /// The nodes of the window that were placed by the last layout: the
    /// rows' texts and the pane's, and the buttons.
    #[must_use]
    pub fn placed(&self) -> usize {
        let mut count = 0;
        let mut paths = vec![Vec::new()];
        while let Some(path) = paths.pop() {
            let Some(node) = self.tree.node(&path) else { continue };
            if node.laid.placed {
                count += 1;
            }
            paths
                .extend((0..node.children.len()).map(|child| [path.clone(), vec![child]].concat()));
        }
        count
    }
}

/// The environment of a window at `scale`: the dark scheme's tokens.
fn environment(shared: &Shared, scale: f64) -> Env {
    let mut env = Env::new(Scheme::Dark, Rc::new(Resolved::built_in().clone()), shared);
    env.scale = scale;
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The height of the pane, which holds the wrapped paragraphs.
    fn pane_height(standin: &Standin) -> f64 {
        standin.tree.node(&[1]).unwrap().place.height()
    }

    #[test]
    fn the_window_places_every_row_of_the_column_the_pane_and_its_buttons() {
        let mut standin = Standin::for_tests();
        standin.frame(1280.0, 800.0, 1.0);
        assert!(standin.placed() > ROWS * 4, "{} nodes were placed", standin.placed());
    }

    #[test]
    fn the_column_has_its_width_and_the_pane_the_rest() {
        let mut standin = Standin::for_tests();
        standin.frame(1280.0, 800.0, 1.0);
        let column = standin.tree.node(&[0]).unwrap().place;
        let pane = standin.tree.node(&[1]).unwrap().place;
        assert_eq!(column.width(), COLUMN);
        assert_eq!(pane.width(), 1280.0 - COLUMN);
        assert_eq!(column.height(), 800.0);
    }

    #[test]
    fn a_narrower_pane_wraps_its_text_on_more_lines() {
        let mut standin = Standin::for_tests();
        standin.frame(1280.0, 1600.0, 1.0);
        let wide = pane_height(&standin);
        standin.frame(700.0, 1600.0, 1.0);
        let narrow = pane_height(&standin);
        assert!(narrow > wide, "{narrow} is not taller than {wide}");
    }

    #[test]
    fn a_scale_draws_the_same_window_in_more_pixels() {
        let mut standin = Standin::for_tests();
        let one = standin.frame(640.0, 400.0, 1.0);
        let two = standin.frame(640.0, 400.0, 2.0);
        assert_eq!((one.scale(), two.scale()), (1.0, 2.0));
        assert!(!one.is_empty() && !two.is_empty());
    }

    #[test]
    fn a_frame_at_the_same_size_and_scale_lays_nothing_out_again() {
        let mut standin = Standin::for_tests();
        standin.frame(900.0, 600.0, 1.0);
        assert!(!standin.tree.needs_layout());
        standin.frame(900.0, 600.0, 1.0);
        assert!(!standin.tree.needs_layout());
    }
}
