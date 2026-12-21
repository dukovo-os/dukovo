// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The state of one menu an element shows: its entries, what the window
//! answered for the entries that wait on it, and the content built from
//! them.
//!
//! A bar's menu, a menu button's, a context menu and a submenu each keep
//! a [`Panel`] while they are open. The panel has content once every
//! entry is known: at once for entries that hold only commands, and after
//! the window's answer (`host/menus.rs`) for standard commands, standard
//! menus and a menu built by a component's method. When a view is built
//! again while the menu is open, the old content stays until the new
//! answer comes, so the menu does not flicker.

use std::rc::Rc;

use super::spec::{Ask, Link, MenuSource, Need, Spec};
use super::widget::content;
use crate::element::Node;
use crate::i18n::Translations;

/// How far apart the versions of two opens of one element's menu start. A
/// panel counts its content's version up by one each time it builds, and the
/// window shows a surface again only when its version grows, so a menu
/// opened again starts above whatever the one before it reached; a menu is
/// rebuilt far fewer times than this while it stays open.
pub(crate) const VERSIONS_PER_OPEN: u64 = 1000;

/// Where a menu's entries come from.
#[derive(Clone)]
pub(crate) enum Entries {
    /// Entries a view built.
    Items(Rc<Vec<Spec>>),
    /// A method of the component that builds them when the menu opens.
    Source(Rc<dyn MenuSource>),
}

/// An open menu.
pub(crate) struct Panel {
    link: Rc<Link>,
    entries: Entries,
    top: bool,
    /// The entries as the window answered for them.
    resolved: Option<Rc<Vec<Spec>>>,
    /// The entries changed since the answer.
    stale: bool,
    content: Option<Rc<Node>>,
    version: u64,
}

impl Panel {
    /// A menu of `entries` opening now, as version `version` of its
    /// element's surface.
    pub(crate) fn new(
        entries: Entries,
        link: Rc<Link>,
        top: bool,
        version: u64,
        t: &Translations,
    ) -> Panel {
        let mut panel =
            Panel { link, entries, top, resolved: None, stale: false, content: None, version };
        panel.build(t);
        panel
    }

    /// Whether the entries need no answer from the window.
    fn plain(&self) -> bool {
        match &self.entries {
            Entries::Items(items) => !items.iter().any(Spec::unresolved),
            Entries::Source(_) => false,
        }
    }

    fn build(&mut self, t: &Translations) {
        let shown = match (&self.entries, &self.resolved) {
            (Entries::Items(items), _) if self.plain() => Some(Rc::clone(items)),
            (_, Some(resolved)) => Some(Rc::clone(resolved)),
            _ => None,
        };
        if let Some(shown) = shown {
            self.content = Some(content(&shown, &self.link, t, self.top));
            self.version += 1;
        }
    }

    /// Takes the entries a later view built.
    pub(crate) fn replace(&mut self, entries: Entries, t: &Translations) {
        self.entries = entries;
        if self.plain() {
            self.stale = false;
            self.build(t);
        } else {
            self.stale = true;
        }
    }

    /// What the menu waits for from the window, if it waits.
    pub(crate) fn ask(&self) -> Option<Ask> {
        if self.plain() || (self.resolved.is_some() && !self.stale) {
            return None;
        }
        let need = match &self.entries {
            Entries::Items(items) => Need::Resolve(Rc::clone(items)),
            Entries::Source(source) => Need::Build(Rc::clone(source)),
        };
        Some(Ask { need, link: Rc::clone(&self.link) })
    }

    /// Takes the window's answer.
    pub(crate) fn give(&mut self, specs: Vec<Spec>, t: &Translations) {
        self.resolved = Some(Rc::new(specs));
        self.stale = false;
        self.build(t);
    }

    /// The content and its version, once the menu has any.
    pub(crate) fn content(&self) -> Option<(Rc<Node>, u64)> {
        self.content.as_ref().map(|content| (Rc::clone(content), self.version))
    }

    /// Whether it was closed: an item ran, or a key or press ended it.
    pub(crate) fn closed(&self) -> bool {
        self.link.closed()
    }
}
