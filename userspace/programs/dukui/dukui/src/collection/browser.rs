// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `column_browser([..])`: columns side by side, as a file manager's
//! Columns view shows a folder, the folder in it, and what is chosen.
//!
//! The browser is a [`scroll`](crate::layout::scroll) across whose content
//! is the strip (`strip`): a node for each column (`column`), keyed by the
//! column's key, then one for the handle at each column's end (`handle`),
//! so a handle is drawn and hit over the columns beside it. The scroll
//! follows the strip (`layout/scroll/follow.rs`): the strip is at least as
//! wide as the room, a column added at the end and the column that gets the
//! focus are brought into sight, and Shift turns the wheel sideways
//! (`widget/event.rs`). Left and Right move between columns only when no
//! widget took them, so the window moves that focus
//! (`window_tree/columns.rs`).
//!
//! The widths the person chose are the strip's own state, by the columns'
//! keys, for as long as the browser shows. When a column is as wide as it
//! should not be, compare the widths the last layout wrote (`State::laid`)
//! with what the column was built with ([`Spec`]) and what the person chose
//! (`State::chosen`): a chosen width stands over `.width(..)`, neither goes
//! under `.least_width(..)`, and the last column takes the room left over.

mod column;
mod handle;
mod strip;
#[cfg(all(test, feature = "testing"))]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;
use std::rc::Rc;

use crate::command::{Commands, Route};
use crate::element::{Act, Element, IntoElement, MadeAt};
use crate::key::ElementKey;
use crate::layout::{Follow, scroll};
use crate::text::Text;

/// How wide a column is when the app says nothing.
const WIDTH: f64 = 220.0;

/// How narrow a column goes when the app says nothing.
const LEAST_WIDTH: f64 = 96.0;

/// The widest a handle makes a column, far past any screen, so that a
/// screen reader's value cannot ask for a layout of endless size.
const WIDEST: f64 = 16_384.0;

/// The width of the line at the end of a column.
const LINE: f64 = 1.0;

/// The width of a handle's grab strip.
const GRAB: f64 = 8.0;

/// Where in its grab strip a line starts, along the reading direction: a
/// whole pixel, so that the line is not smeared over two.
const LINE_IN_GRAB: f64 = 3.0;

/// What sends the command that tells the app a column's new width.
type Resized = Rc<dyn Fn(f64) -> Act>;

/// One column of a [`column_browser`], from [`browser_column`].
pub struct BrowserColumn<C, K> {
    key: K,
    content: Element<C>,
    label: Option<Text>,
    width: f64,
    least: f64,
}

/// A column of `content`, known by `key`: the width the person gives it
/// stays with the key while the browser shows, so no two columns of a
/// browser take the same one.
///
/// ```
/// # use dukui::{Text, ColumnBrowser, Element, browser_column, column_browser, text};
/// # fn view() -> ColumnBrowser<(), &'static str> {
/// column_browser([browser_column("home", text(Text::verbatim("Home"))).label(Text::verbatim("Home")).width(200.0)])
/// # }
/// ```
pub fn browser_column<C, K>(key: K, content: impl IntoElement<C>) -> BrowserColumn<C, K>
where
    K: Clone + Hash + Eq + Debug + 'static,
{
    let content = content.into_element();
    BrowserColumn { key, content, label: None, width: WIDTH, least: LEAST_WIDTH }
}

impl<C, K> BrowserColumn<C, K> {
    /// The column's name, for the screen reader.
    ///
    /// ```
    /// # use dukui::{Text, BrowserColumn, browser_column, text};
    /// # fn column() -> BrowserColumn<(), u32> {
    /// browser_column(1, text(Text::verbatim("Beach"))).label(Text::verbatim("Photos"))
    /// # }
    /// ```
    #[must_use]
    pub fn label(mut self, label: impl Into<Text>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// How wide the column is until the person changes it, in logical
    /// pixels: 220 when not set.
    ///
    /// ```
    /// # use dukui::{Text, BrowserColumn, browser_column, text};
    /// # fn column() -> BrowserColumn<(), u32> {
    /// browser_column(1, text(Text::verbatim("Beach"))).width(300.0)
    /// # }
    /// ```
    #[must_use]
    pub fn width(mut self, px: f64) -> Self {
        if px.is_finite() {
            self.width = px.clamp(0.0, WIDEST);
        }
        self
    }

    /// The narrowest the column goes, in logical pixels: 96 when not set.
    ///
    /// ```
    /// # use dukui::{Text, BrowserColumn, browser_column, text};
    /// # fn column() -> BrowserColumn<(), u32> {
    /// browser_column(1, text(Text::verbatim("Beach"))).least_width(140.0)
    /// # }
    /// ```
    #[must_use]
    pub fn least_width(mut self, px: f64) -> Self {
        if px.is_finite() {
            self.least = px.clamp(0.0, WIDEST);
        }
        self
    }
}

/// What tells the app a column's new width.
type OnResize<K> = Rc<dyn Fn(K, f64) -> Act>;

/// Columns side by side, from [`column_browser`].
pub struct ColumnBrowser<C, K> {
    columns: Vec<BrowserColumn<C, K>>,
    on_resize: Option<OnResize<K>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// `columns` side by side in reading order, each with a handle at its end
/// that changes its width; the last also takes the room left over. The
/// browser scrolls sideways when they are wider than its room.
///
/// ```
/// # use dukui::{Text, ColumnBrowser, browser_column, column_browser, text};
/// # fn view() -> ColumnBrowser<(), &'static str> {
/// column_browser([
///     browser_column("home", text(Text::verbatim("Documents"))).label(Text::verbatim("Home")),
///     browser_column("documents", text(Text::verbatim("Letter.txt"))).label(Text::verbatim("Documents")),
/// ])
/// # }
/// ```
#[track_caller]
pub fn column_browser<C, K>(
    columns: impl IntoIterator<Item = BrowserColumn<C, K>>,
) -> ColumnBrowser<C, K> {
    let columns = columns.into_iter().collect();
    ColumnBrowser { columns, on_resize: None, made: MadeAt::here() }
}

impl<C: Commands, K: Clone + 'static> ColumnBrowser<C, K> {
    /// Tells the app a column's width, with the command `make` gives for
    /// its key: once when a drag of its handle ends, and each time a key, a
    /// double press or the screen reader changes it.
    ///
    /// ```
    /// # use dukui::{Text, Attributes, ColumnBrowser, Commands, browser_column, column_browser, text};
    /// # #[derive(Clone, Debug, PartialEq)]
    /// # struct Width(&'static str, f64);
    /// # impl Commands for Width {
    /// #     fn id(&self) -> &'static str { "files.width" }
    /// #     fn attributes(&self) -> Attributes { Attributes::new().internal() }
    /// # }
    /// # fn view() -> ColumnBrowser<Width, &'static str> {
    /// column_browser([browser_column("home", text(Text::verbatim("Home")))])
    ///     .on_resize(|key, width| Width(key, width))
    /// # }
    /// ```
    #[must_use]
    pub fn on_resize(mut self, make: impl Fn(K, f64) -> C + 'static) -> Self {
        self.on_resize =
            Some(Rc::new(move |key, width| Act::new(Rc::new(make(key, width)), Route::Own)));
        self
    }
}

/// What the strip and its handles know of a column before it is laid out.
struct Spec {
    key: ElementKey,
    label: Option<Text>,
    width: f64,
    least: f64,
    resized: Option<Resized>,
}

impl PartialEq for Spec {
    fn eq(&self, other: &Spec) -> bool {
        (&self.key, &self.label) == (&other.key, &other.label)
            && self.width == other.width
            && self.least == other.least
    }
}

/// What a browser's strip and handles share, which outlives each view's
/// elements.
#[derive(Default)]
struct Shared {
    follow: Rc<Follow>,
    state: RefCell<State>,
}

/// What the browser keeps from view to view.
#[derive(Default)]
struct State {
    /// The widths the person chose, by column.
    chosen: HashMap<ElementKey, f64>,
    /// The columns of the last layout, in order.
    keys: Vec<ElementKey>,
    /// The widths the last layout gave them.
    laid: Vec<f64>,
    /// The width the last column has at least, which is the room the
    /// others left it.
    fill: f64,
    /// While a handle is held: its column, and the width the strip keeps
    /// at least, so that the scroll does not move under the pointer as the
    /// column narrows.
    held: Option<(ElementKey, f64)>,
    /// The column whose end the next layout brings into sight, after a key
    /// moved it.
    moved: Option<usize>,
}

impl State {
    /// Where the last layout ended: past the last column's line.
    fn total(&self) -> f64 {
        self.laid.iter().map(|width| width + LINE).sum()
    }
}

impl<C: 'static, K: Clone + Hash + Eq + Debug + 'static> IntoElement<C> for ColumnBrowser<C, K> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let on_resize = self.on_resize;
        let mut specs = Vec::with_capacity(self.columns.len());
        let mut contents = Vec::with_capacity(self.columns.len());
        for column in self.columns {
            let resized = on_resize.clone().map(|make| {
                let key = column.key.clone();
                Rc::new(move |width| make(key.clone(), width)) as Resized
            });
            let BrowserColumn { key, content, label, width, least } = column;
            let key = ElementKey::new(key);
            specs.push(Spec { key, label, width, least, resized });
            contents.push(content);
        }
        let shared = Rc::new(Shared::default());
        let follow = Rc::clone(&shared.follow);
        let strip = strip::element(shared, specs.into(), contents);
        scroll(strip).following(follow).into_element().made(made)
    }
}

impl<C: 'static, K: Clone + Hash + Eq + Debug + 'static> From<ColumnBrowser<C, K>> for Element<C> {
    fn from(browser: ColumnBrowser<C, K>) -> Element<C> {
        browser.into_element()
    }
}
