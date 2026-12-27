// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What widgets wait for from the window host besides a layout: the
//! suggestions a field lists (`controls::field::suggestions`) and the
//! moment a surface that goes away on its own is due to (a slider's value
//! tip). See `host/waits.rs` for how the host answers.

use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::{Rect, Vector};

use super::{WindowTree, mark_path};
use crate::controls::{AboutAsk, Offered, SuggestionsAsk, TokenLook};
use crate::element::{Act, Node};
use crate::text::Text;
use crate::widget::{AnyWidget, Dirty};

impl WindowTree {
    /// The suggestions that wait for the window, each with the path of the
    /// field that lists them, in tree order.
    pub(crate) fn suggestions_asks(&self) -> Vec<(Vec<usize>, SuggestionsAsk)> {
        let mut asks = Vec::new();
        self.each_wanting(&mut |node, path| {
            if let Some(ask) = node.state.as_ref().and_then(|widget| widget.suggestions_ask()) {
                asks.push((path.to_vec(), ask));
            }
        });
        asks
    }

    /// Gives the field at `path` the suggestions it asked for, and returns
    /// what the screen reader is to say of them, in order.
    pub(crate) fn suggestions_give(
        &mut self,
        path: &[usize],
        offered: Option<Vec<Offered>>,
        looks: Option<Vec<Option<TokenLook>>>,
    ) -> Vec<Text> {
        self.give(path, |widget| widget.suggestions_give(offered, looks))
    }

    /// The editors that ask what the app says of a place in their text, and
    /// what they ask, by their paths in the retained tree.
    pub(crate) fn about_asks(&self) -> Vec<(Vec<usize>, AboutAsk)> {
        let mut asks = Vec::new();
        self.each_wanting(&mut |node, path| {
            if let Some(ask) = node.state.as_ref().and_then(|widget| widget.about_ask()) {
                asks.push((path.to_vec(), ask));
            }
        });
        asks
    }

    /// Gives the editor at `path` what the app says of the place it asked
    /// about. Returns what the screen reader is to say.
    pub(crate) fn about_give(&mut self, path: &[usize], about: Option<Rc<Node>>) -> Vec<Text> {
        self.give(path, |widget| widget.about_give(about))
    }

    /// Gives the widget at `path` an answer it asked for, after which it is
    /// laid out and drawn again, and gives what the screen reader is to say.
    fn give(
        &mut self,
        path: &[usize],
        answer: impl FnOnce(&mut dyn AnyWidget) -> Vec<Text>,
    ) -> Vec<Text> {
        let Some(root) = self.root.as_mut() else { return Vec::new() };
        let mut node = &mut *root;
        for &index in path {
            let Some(child) = node.children.get_mut(index) else { return Vec::new() };
            node = child;
        }
        let Some(widget) = node.state.as_mut() else { return Vec::new() };
        let said = answer(&mut **widget);
        mark_path(root, path, Dirty::ALL);
        said
    }

    /// The hover card of the part of the widget at `path` that the person
    /// rests on, and the part's place in the window; or the one the pointer
    /// is `on_card` of.
    pub(crate) fn part_card(&self, path: &[usize], on_card: bool) -> Option<(Rc<Node>, Rect)> {
        let node = super::focus::node_at(self.root.as_ref()?, path)?;
        let (card, part) = node.state.as_ref()?.part_card(on_card)?;
        let place = self.place_of(path)?;
        let at = place.origin + Vector::new(part.origin.x, part.origin.y);
        Some((card, Rect::new(at, part.size)))
    }

    /// The commands the widgets have to send at `now`, each with the path of
    /// its widget, and what they have to say to the reader.
    pub(crate) fn widget_sends(&mut self, now: Duration) -> (Vec<(Vec<usize>, Act)>, Vec<Text>) {
        let mut paths = Vec::new();
        self.each_wanting(&mut |_, path| paths.push(path.to_vec()));
        let (mut sends, mut said) = (Vec::new(), Vec::new());
        for path in paths {
            let widget = self.root.as_mut().and_then(|root| {
                let on = path.iter().try_fold(root, |node, &at| node.children.get_mut(at))?;
                on.state.as_mut()
            });
            if let Some(widget) = widget {
                sends.extend(widget.take_sends(now).into_iter().map(|act| (path.clone(), act)));
                said.extend(widget.take_said());
            }
        }
        (sends, said)
    }

    /// When the first widget that waits for the clock is due, on the
    /// window's clock.
    pub(crate) fn widgets_due(&self) -> Option<Duration> {
        let mut first: Option<Duration> = None;
        self.each_wanting(&mut |node, _| {
            if let Some(due) = node.state.as_ref().and_then(|widget| widget.due()) {
                first = Some(first.map_or(due, |first| first.min(due)));
            }
        });
        first
    }

    /// Tells each widget that was due by `now` that it is. Returns whether
    /// any changed what it shows.
    pub(crate) fn tick_widgets(&mut self, now: Duration) -> bool {
        self.each_due(now, &|widget| widget.tick(now))
    }

    /// Ends what widgets show on their way to what the view says. Returns
    /// whether any was on its way.
    #[cfg(feature = "testing")]
    pub(crate) fn settle_widgets(&mut self) -> bool {
        self.each_due(Duration::MAX, &|widget| widget.settle())
    }

    /// Has `change` change each widget that is due by `now`. Returns whether
    /// it changed any, as it says.
    fn each_due(&mut self, now: Duration, change: &dyn Fn(&mut dyn AnyWidget) -> bool) -> bool {
        let mut ready = Vec::new();
        self.each_wanting(&mut |node, path| {
            if node.state.as_ref().and_then(|widget| widget.due()).is_some_and(|due| due <= now) {
                ready.push(path.to_vec());
            }
        });
        let mut changed = false;
        for path in ready {
            let Some(root) = self.root.as_mut() else { break };
            let mut node = &mut *root;
            for &index in &path {
                let Some(child) = node.children.get_mut(index) else { break };
                node = child;
            }
            if node.state.as_mut().is_some_and(|widget| change(&mut **widget)) {
                mark_path(root, &path, Dirty::ALL);
                changed = true;
            }
        }
        changed
    }
}
