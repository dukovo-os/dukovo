// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words that the screen reader says as they change, those of an element
//! with `.live(..)` (section 17.4 of the design).
//!
//! The words are what the element's texts say, or its accessible name where
//! the view gives one. A view that changes them is heard once. An element
//! that first shows is heard only if it is assertive. The words of one
//! element come a second apart at the closest, and those that wait are
//! replaced by any that follow: a reader that is cut short a hundred times
//! a second says nothing at all. When an element is not heard, look at
//! `app.announcements()`, and at whether its words are a `text`'s: what a
//! widget draws of its own is not read here, and is said with
//! `cx.announce`.

use std::time::Duration;

use super::WindowTree;
use super::access::content_words;
use super::env::Env;
use crate::access::Politeness;
use crate::element::Node;

/// The closest one element's words come to each other.
const STEP: Duration = Duration::from_secs(1);

/// What a live element shows and what was said of it.
pub(crate) struct Live {
    politeness: Politeness,
    /// The words it shows, as the reader is to hear them.
    words: String,
    /// The words last said, or shown at first and left unsaid.
    heard: String,
    /// When words were last said.
    said_at: Option<Duration>,
}

impl Live {
    /// Takes what `element` shows into `live`, which is that of its node.
    pub(super) fn take(live: &mut Option<Box<Live>>, element: &Node, env: &Env) {
        let Some(politeness) = element.modifiers.live else {
            *live = None;
            return;
        };
        let words = words_of(element, env);
        match live {
            Some(live) => {
                live.politeness = politeness;
                live.words = words;
            }
            None => {
                let heard = match politeness {
                    Politeness::Polite => words.clone(),
                    Politeness::Assertive => String::new(),
                };
                *live = Some(Box::new(Live { politeness, words, heard, said_at: None }));
            }
        }
    }

    /// When the words that wait to be said are due, if any wait.
    pub(super) fn due(&self) -> Option<Duration> {
        if self.words == self.heard || self.words.is_empty() {
            return None;
        }
        Some(self.said_at.map_or(Duration::ZERO, |at| at + STEP))
    }

    /// The words to say at `now`, if their time has come.
    fn say_at(&mut self, now: Duration) -> Option<(String, Politeness)> {
        if self.due()? > now {
            return None;
        }
        self.heard.clone_from(&self.words);
        self.said_at = Some(now);
        Some((self.words.clone(), self.politeness))
    }
}

/// The words `element` shows.
fn words_of(element: &Node, env: &Env) -> String {
    if let Some(name) = &element.modifiers.accessible_name {
        return env.text(name);
    }
    let mut words = Vec::new();
    content_words(element, &mut words);
    let words: Vec<String> = words.iter().map(|text| env.text(text)).collect();
    words.join(" ")
}

impl WindowTree {
    /// Says the words of the live elements whose time has come.
    pub(super) fn say_live(&mut self) {
        let now = self.time();
        let mut said = Vec::new();
        for path in &self.paths.wanting {
            let Some(root) = self.root.as_mut() else { break };
            let node = path.iter().try_fold(root, |node, &at| node.children.get_mut(at));
            if let Some(live) = node.and_then(|node| node.live.as_mut()) {
                said.extend(live.say_at(now));
            }
        }
        for (words, politeness) in said {
            self.say(words, politeness);
        }
    }
}

#[cfg(test)]
mod tests;
