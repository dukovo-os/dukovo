// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Filling the window's lists with rows (section 13.1).
//!
//! A list's element comes from a view with no rows. Before the window
//! tree shows a view, the host finds each list in it, reads its items with
//! the component whose view holds it, and describes the rows its widget
//! wants with that component's `row` method, with no call of `view`. The
//! rows go into the window's view as the list's children, so a control in
//! a row sends its command where a control of the view would. After a
//! layout, a list scrolled to rows it lacks is filled again from the items
//! it holds, reusing the rows it has.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use dukui_platform::Platform;
use dukui_render::layer::{LayerId, Property};

use crate::collection::{Entry, EntryKey, Filled, Found, ListKind, ListWidget, RowKind};
use crate::element::{Act, Kind, Node};
use crate::ids::InstanceId;
use crate::key::ElementKey;
use crate::log;
use crate::modifiers::Modifiers;
use crate::origin::Origin;
use crate::render::Arrived;
use crate::text::Text;

use super::WindowHost;
use super::keys::named_path;

/// How many times one layout fills its lists again with the rows they
/// want, so rows whose heights move what shows are described in the same
/// frame; one more fill waits for the next frame.
pub(super) const REFILLS: usize = 3;

impl<P: Platform> WindowHost<P> {
    /// `view` with each list in it filled with the rows its widget wants.
    /// A `fresh` view, which the runtime just gave, has its lists read
    /// their items again; otherwise only lists that want rows are filled,
    /// from the items they hold.
    pub(super) fn fill_lists(&mut self, view: &Rc<Node>, fresh: bool) -> Rc<Node> {
        let mut path = Vec::new();
        let root = self.root;
        self.fill(view, &mut path, root, fresh)
    }

    fn fill(
        &mut self,
        node: &Rc<Node>,
        path: &mut Vec<usize>,
        owner: InstanceId,
        fresh: bool,
    ) -> Rc<Node> {
        if let Kind::Widget(kind) = &node.kind {
            let kind: &dyn Any = kind.as_ref();
            if let Some(list) = kind.downcast_ref::<ListKind>() {
                return self.fill_list(node, list, path, owner, fresh);
            }
        }
        // The children of a part are its view's, whose lists its
        // component describes.
        let owner = match &node.kind {
            Kind::Part(part) => part.id,
            _ => owner,
        };
        let children = self.fill_children(&node.children, path, owner, fresh);
        if children.iter().zip(&node.children).all(|(new, old)| Rc::ptr_eq(new, old)) {
            return Rc::clone(node);
        }
        Rc::new(Node { children, ..Node::clone(node) })
    }

    fn fill_children(
        &mut self,
        children: &[Rc<Node>],
        path: &mut Vec<usize>,
        owner: InstanceId,
        fresh: bool,
    ) -> Vec<Rc<Node>> {
        children
            .iter()
            .enumerate()
            .map(|(index, child)| {
                path.push(index);
                let filled = self.fill(child, path, owner, fresh);
                path.pop();
                filled
            })
            .collect()
    }

    /// The list `node`, at `path`, filled with the rows its widget wants.
    fn fill_list(
        &mut self,
        node: &Rc<Node>,
        list: &ListKind,
        path: &mut Vec<usize>,
        owner: InstanceId,
        fresh: bool,
    ) -> Rc<Node> {
        let translations = Rc::clone(&self.tree.env().translations);
        let asks = self.tree.list_mut(path).is_none_or(|widget| widget.asks());
        // A tree whose expansion changed reads its items again, and its
        // rows, which shift, are all described anew.
        let fresh = fresh || self.tree.list_mut(path).is_some_and(|widget| widget.rereads());
        if !fresh && !asks {
            let children = self.fill_children(&node.children, path, owner, fresh);
            return Rc::new(Node { children, ..Node::clone(node) });
        }
        let last = self.tree.list_mut(path).and_then(|widget| widget.snapshot().cloned());
        let snapshot = match (fresh, last) {
            (false, Some(last)) => Some(last),
            (_, last) => {
                let source = Rc::clone(&list.source);
                self.runtime
                    .with_component(owner, |component| source.read(component, last.as_ref()))
                    .flatten()
            }
        };
        let Some(snapshot) = snapshot else {
            log::bug(format_args!(
                "a list of {} is in the view of another component, which cannot describe its rows",
                list.source.owner_type()
            ));
            return Rc::clone(node);
        };
        // What the marks and the index need of the items is read with them.
        let aids = fresh
            .then(|| {
                let source = Rc::clone(&list.source);
                self.runtime
                    .with_component(owner, |component| source.aids(component, &snapshot))
                    .map(Rc::new)
            })
            .flatten();
        let mut probe = None;
        let widget = match self.tree.list_mut(path) {
            Some(widget) => widget,
            // A list showing for the first time gets the rows its first
            // screen is likely to show.
            None => probe.insert(ListWidget::new(&ListKind {
                filled: Some(Filled {
                    snapshot: snapshot.clone(),
                    entries: Vec::new(),
                    aids: None,
                    activations: Vec::new(),
                }),
                ..list.clone()
            })),
        };
        widget.prepare(list, &snapshot);
        if let Some(aids) = &aids {
            widget.take_aids(aids);
        }
        let wanted = widget.wanted();
        let keys: Vec<Option<EntryKey>> =
            wanted.iter().map(|entry| widget.entry_key(*entry)).collect();
        let parts = if snapshot.len > 0 { widget.accessories(&translations) } else { Vec::new() };
        let kept: HashMap<Entry, Rc<Node>> = match (&list.filled, fresh) {
            (Some(filled), false) => filled
                .entries
                .iter()
                .zip(&node.children)
                .filter_map(|(entry, row)| Some((*entry, Rc::clone(row.children.first()?))))
                .collect(),
            _ => HashMap::new(),
        };
        let source = Rc::clone(&list.source);
        let (described, activations) = self
            .runtime
            .with_component(owner, |component| {
                let described = wanted
                    .iter()
                    .map(|entry| {
                        let row = kept
                            .get(entry)
                            .cloned()
                            .or_else(|| source.describe(component, &snapshot, *entry));
                        let name = match entry {
                            Entry::Item(index) => source.row_name(component, &snapshot, *index),
                            Entry::Header(_) => None,
                        };
                        row.map(|row| (row, name))
                    })
                    .collect::<Vec<_>>();
                (described, source.activations(component, &snapshot, &wanted))
            })
            .unwrap_or_default();
        let activated: HashSet<usize> = activations.iter().map(|(item, _)| *item).collect();
        // Described first: a tree's rows say what they hold as they are described.
        let kinds: Vec<_> =
            wanted.iter().map(|entry| widget.row_kind(*entry, &activated)).collect();
        let mut entries = Vec::with_capacity(wanted.len());
        let mut rows = Vec::with_capacity(wanted.len());
        for (((entry, kind), key), row) in wanted.iter().zip(kinds).zip(keys).zip(described) {
            let (Some((row, name)), Some(key)) = (row, key) else { continue };
            entries.push(*entry);
            rows.push(wrapped(row, kind, key, name));
        }
        rows.extend(parts);
        if snapshot.len == 0
            && let Some(empty) = list.source.empty()
        {
            rows.push(empty);
        }
        let children = self.fill_children(&rows, path, owner, fresh);
        let filled = ListKind {
            filled: Some(Filled { snapshot, entries, aids, activations }),
            ..list.clone()
        };
        Rc::new(Node {
            kind: Kind::Widget(Rc::new(filled)),
            children,
            from_iterator: true,
            ..Node::clone(node)
        })
    }

    /// Sends the commands the window's lists and scrolls have to send: the
    /// selection's keys the items lost, what is in view, the end coming
    /// near, where they scrolled, and what typing to find found.
    pub(super) fn send_list_commands(&mut self) {
        let now = (self.clock)();
        let mut sent: Vec<(Vec<usize>, Act)> = Vec::new();
        self.tree.each_list(|path, list| {
            sent.extend(list.take_sends(now).into_iter().map(|act| (path.to_vec(), act)));
        });
        self.tree.each_scroll(|path, scroll| {
            sent.extend(scroll.take_sends(now).map(|act| (path.to_vec(), act)));
        });
        let found = std::mem::take(&mut self.found);
        let Some(view) = self.view.clone() else { return };
        if sent.is_empty() && found.is_empty() {
            return;
        }
        for (path, act) in &sent {
            self.runtime.send_act(self.root, &view, path, act, Origin::App);
        }
        for (path, act) in &found {
            self.runtime.send_act(self.root, &view, path, act, Origin::Person);
        }
        let ran = self.runtime.run_batch();
        self.show_view(ran);
    }

    /// Has each list `cx.reveal` named scroll to the row it named, at its
    /// next layout.
    pub(super) fn reveal_rows(&mut self) {
        let asks = self.runtime.take_reveal_asks(self.root);
        let Some(view) = self.view.clone() else { return };
        for (instance, list, key) in asks {
            let Some(path) = named_path(&view, self.root, instance, &list, &mut Vec::new()) else {
                log::debug(format_args!("cx.reveal({list:?}, {key:?}) names nothing shown"));
                continue;
            };
            let Some(widget) = self.tree.list_mut(&path) else {
                log::debug(format_args!("cx.reveal({list:?}, {key:?}) names no list"));
                continue;
            };
            widget.reveal_key(key);
            self.tree.relayout_at(&path);
        }
    }

    /// Has each scroll and list `cx.scroll_to` named move to the edge it
    /// named, at its next layout.
    pub(super) fn scroll_named(&mut self) {
        let asks = self.runtime.take_scroll_asks(self.root);
        let Some(view) = self.view.clone() else { return };
        for (instance, name, edge) in asks {
            let Some(path) = named_path(&view, self.root, instance, &name, &mut Vec::new()) else {
                log::debug(format_args!("cx.scroll_to({name:?}, {edge:?}) names nothing shown"));
                continue;
            };
            match self.tree.scroll_to(&path, edge) {
                Some(true) => {}
                Some(false) => log::debug(format_args!(
                    "cx.scroll_to({name:?}, {edge:?}) names a scroll that does not run that way"
                )),
                None => log::debug(format_args!(
                    "cx.scroll_to({name:?}, {edge:?}) names no scroll or list"
                )),
            }
        }
    }

    /// Goes on with typing to find in each list that searches. A list with
    /// `.row_name` reads each item's name with the component whose view
    /// holds the list, for one slice of time each frame, passing over the
    /// items of folded sections; a search that goes on has the list laid
    /// out again, so the next frame comes for its next slice. A list
    /// without searches the rows it described, by the names the screen
    /// reader reads.
    pub(super) fn find_in_lists(&mut self) {
        let mut searching = Vec::new();
        self.tree.each_list(|path, list| {
            if list.find.searching() {
                searching.push(path.to_vec());
            }
        });
        for path in searching {
            let Some(owner) = self.owner_at(&path) else { continue };
            let Some(widget) = self.tree.list_mut(&path) else { continue };
            let (Some(snapshot), source) = (widget.snapshot().cloned(), Rc::clone(widget.source()))
            else {
                continue;
            };
            let found = if source.names_rows() {
                let mut find = std::mem::take(&mut widget.find);
                let folded = widget.folded_items();
                let env = self.tree.env();
                let began = Instant::now();
                let found = self.runtime.with_component(owner, |component| {
                    let name_of = |index: usize| {
                        let at = folded.partition_point(|items| items.end <= index);
                        if folded.get(at).is_some_and(|items| items.contains(&index)) {
                            return None;
                        }
                        source.row_name(component, &snapshot, index).map(|name| env.text(&name))
                    };
                    find.search(snapshot.len, name_of, || began.elapsed())
                });
                let Some(widget) = self.tree.list_mut(&path) else { continue };
                widget.find = find;
                found
            } else {
                let names = self.tree.child_names(&path);
                let Some(widget) = self.tree.list_mut(&path) else { continue };
                Some(widget.find_described(names))
            };
            let Some(widget) = self.tree.list_mut(&path) else { continue };
            if let Some(Found::At(index)) = found
                && let Some(act) = widget.found(index)
            {
                self.found.push((path.clone(), act));
            }
            self.tree.relayout_at(&path);
        }
    }

    /// The render thread's motion `arrived`, by the frame numbered
    /// `frame`: a list or a scroll whose scroll it is rests where the
    /// motion stopped, unless a later frame told it another.
    pub(super) fn scroll_settled(&mut self, arrived: Arrived, frame: u64) {
        if arrived.property != Property::Scroll {
            return;
        }
        let Some(serial) = self.layering.scroll_arrived(arrived.layer, frame) else { return };
        if let Some((path, list)) = self.tree.list_by_serial(serial) {
            list.settled(arrived.value);
            self.tree.relayout_at(&path);
        } else if let Some((path, scroll)) = self.tree.scroll_by_serial(serial) {
            scroll.settled(arrived.value);
            self.tree.relayout_at(&path);
        }
    }

    /// The render thread's scroll of `layer` nears the content it was
    /// given: the list or the scroll is laid out again where it is, so its
    /// rows are described or its content drawn.
    pub(super) fn scroll_wants(&mut self, layer: LayerId) {
        let now = (self.clock)();
        let Some(serial) = self.layering.scroll_of(layer) else { return };
        if let Some((path, list)) = self.tree.list_by_serial(serial) {
            list.follow(now);
            self.tree.relayout_at(&path);
        } else if let Some((path, scroll)) = self.tree.scroll_by_serial(serial) {
            scroll.follow(now);
            self.tree.relayout_at(&path);
        }
    }

    /// The component whose view holds the node at `path` of the window's
    /// view: the window's root, or the part around it.
    fn owner_at(&self, path: &[usize]) -> Option<InstanceId> {
        let mut node = self.view.as_ref()?;
        let mut owner = self.root;
        for &index in path {
            if let Kind::Part(part) = &node.kind {
                owner = part.id;
            }
            node = node.children.get(index)?;
        }
        Some(owner)
    }
}

/// `row`, the row of an entry, in the wrapper that tells the screen
/// reader its place, keyed by its item's or section's key. The reader
/// reads a row as one, named by `.row_name` where it was given, or else by
/// its first text, and described by the rest of what it shows, or by the
/// row's own `.description` (`window_tree/access.rs`), so what a row shows
/// besides its name (a pin, a preview) reaches the reader; the cells of a
/// table's row are read one by one.
fn wrapped(row: Rc<Node>, kind: RowKind, key: EntryKey, name: Option<Text>) -> Rc<Node> {
    let modifiers = Modifiers {
        read_as_one: kind.reads_as_one(),
        accessible_name: name,
        description: row.modifiers.description.clone(),
        ..Modifiers::default()
    };
    Rc::new(Node {
        kind: Kind::Widget(Rc::new(kind)),
        key: Some(ElementKey::new(key)),
        name: None,
        offers: Vec::new(),
        models: Vec::new(),
        modifiers: Rc::new(modifiers),
        children: vec![row],
        from_iterator: false,
    })
}
