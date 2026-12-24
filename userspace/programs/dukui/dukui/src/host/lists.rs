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
//!
//! The row of an item being renamed in place (`collection/rename.rs`) is
//! described at each fill with a field in place of its first text, and
//! the host carries out what the field asks when the person ends it.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use dukui_platform::Platform;
use dukui_render::layer::{LayerId, Property};

use crate::collection::{
    Entry, EntryKey, Filled, Found, ListKind, ListWidget, RowKind, first_text, with_field,
};
use crate::controls::draft_field;
use crate::element::{Kind, Node};
use crate::holders::component_in;
use crate::ids::InstanceId;
use crate::key::ElementKey;
use crate::log;
use crate::modifiers::Modifiers;
use crate::origin::Origin;
use crate::render::Arrived;
use crate::text::Text;

use super::keys::{named_path, owner_at};
use super::{Common, WindowHost};

/// How many times one layout fills its lists again with the rows they
/// want, so rows whose heights move what shows are described in the same
/// frame; one more fill waits for the next frame.
pub(super) const REFILLS: usize = 3;

impl WindowHost {
    /// `view` with each list in it filled with the rows its widget wants.
    /// A `fresh` view, which the runtime just gave, has its lists read
    /// their items again; otherwise only lists that want rows are filled,
    /// from the items they hold.
    pub(super) fn fill_lists<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Rc<Node>,
        fresh: bool,
    ) -> Rc<Node> {
        let mut path = Vec::new();
        let root = self.root;
        self.fill(app, view, &mut path, root, fresh)
    }

    /// [`WindowHost::fill_lists`] of `node`, at `path` of the window's view,
    /// which is in the view of `owner`.
    pub(super) fn fill<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        node: &Rc<Node>,
        path: &mut Vec<usize>,
        owner: InstanceId,
        fresh: bool,
    ) -> Rc<Node> {
        if let Kind::Widget(kind) = &node.kind {
            let kind: &dyn Any = kind.as_ref();
            if let Some(list) = kind.downcast_ref::<ListKind>() {
                return self.fill_list(app, node, list, path, owner, fresh);
            }
        }
        // The children of a part are its view's, whose lists its
        // component describes.
        let holder = component_in(node, owner);
        // A component that has ended has its view in a surface that is about
        // to close, as a chooser's is once it is answered: nothing describes
        // it.
        if holder != owner && !app.runtime.has_instance(holder) {
            return Rc::clone(node);
        }
        let owner = holder;
        let children = self.fill_children(app, &node.children, path, owner, fresh);
        if children.iter().zip(&node.children).all(|(new, old)| Rc::ptr_eq(new, old)) {
            return Rc::clone(node);
        }
        Rc::new(Node { children, ..Node::clone(node) })
    }

    fn fill_children<P: Platform>(
        &mut self,
        app: &mut Common<P>,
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
                let filled = self.fill(app, child, path, owner, fresh);
                path.pop();
                filled
            })
            .collect()
    }

    /// The list `node`, at `path`, filled with the rows its widget wants.
    fn fill_list<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        node: &Rc<Node>,
        list: &ListKind,
        path: &mut Vec<usize>,
        owner: InstanceId,
        fresh: bool,
    ) -> Rc<Node> {
        let translations = Rc::clone(&self.tree.env().translations);
        // A surface's content is stacked as the view gave it, with none of
        // the rows the list was shown with.
        let asks =
            list.filled.is_none() || self.tree.list_mut(path).is_none_or(|widget| widget.asks());
        // A tree whose expansion changed reads its items again, and its
        // rows, which shift, are all described anew.
        let fresh = fresh || self.tree.list_mut(path).is_some_and(|widget| widget.rereads());
        if !fresh && !asks {
            let children = self.fill_children(app, &node.children, path, owner, fresh);
            return Rc::new(Node { children, ..Node::clone(node) });
        }
        let last = self.tree.list_mut(path).and_then(|widget| widget.snapshot().cloned());
        let snapshot = match (fresh, last) {
            (false, Some(last)) => Some(last),
            (_, last) => {
                let source = Rc::clone(&list.source);
                app.runtime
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
                app.runtime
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
                    texts: Vec::new(),
                }),
                ..list.clone()
            })),
        };
        // A row whose field opens, changes or closes is described anew.
        let anew = widget.take_redescribe();
        widget.prepare(list, &snapshot);
        if let Some(aids) = &aids {
            widget.take_aids(aids);
        }
        let wanted = widget.wanted();
        let keys: Vec<Option<EntryKey>> =
            wanted.iter().map(|entry| widget.entry_key(*entry)).collect();
        let parts = if snapshot.len > 0 { widget.accessories(&translations) } else { Vec::new() };
        let kept: HashMap<Entry, Rc<Node>> = match (&list.filled, fresh || anew) {
            (Some(filled), false) => filled
                .entries
                .iter()
                .zip(&node.children)
                .filter_map(|(entry, row)| Some((*entry, Rc::clone(row.children.first()?))))
                .collect(),
            _ => HashMap::new(),
        };
        let source = Rc::clone(&list.source);
        let renamed = widget.renamed_key().cloned();
        let refusal = widget.rename_refusal().cloned();
        let (described, activations) = app
            .runtime
            .with_component(owner, |component| {
                let described = wanted
                    .iter()
                    .map(|entry| {
                        // The name the field of the row being renamed
                        // holds, read anew at each fill.
                        let (name, draft) = match entry {
                            Entry::Item(index) => {
                                let key = renamed
                                    .as_ref()
                                    .filter(|renamed| **renamed == source.key(&snapshot, *index));
                                let draft = key.and_then(|key| source.rename_text(component, key));
                                (source.row_name(component, &snapshot, *index), draft)
                            }
                            Entry::Header(_) => (None, None),
                        };
                        // The row being renamed is described at each fill,
                        // so its field is put in it again.
                        let row = kept
                            .get(entry)
                            .filter(|_| draft.is_none())
                            .cloned()
                            .or_else(|| source.describe(component, &snapshot, *entry));
                        row.map(|row| (row, name, draft))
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
        let mut texts = Vec::new();
        let finds_texts = list.source.renames();
        for (((entry, kind), key), row) in wanted.iter().zip(kinds).zip(keys).zip(described) {
            let (Some((row, name, draft)), Some(key)) = (row, key) else { continue };
            if finds_texts {
                let text = first_text(&row).map(|path| [&[0], path.as_slice()].concat());
                texts.push(text);
            }
            let child = rows.len();
            entries.push(*entry);
            let Some(draft) = draft else {
                rows.push(wrapped(row, kind, key, name, false));
                continue;
            };
            let field = draft_field(translations.format(&draft), refusal.clone());
            match with_field(&row, field) {
                Some((row, path)) => {
                    widget.place_field([&[child, 0], path.as_slice()].concat());
                    rows.push(wrapped(row, kind, key, Some(name.unwrap_or(draft)), true));
                }
                None => {
                    log::debug(format_args!(
                        "a row of a list of {} shows no text to rename",
                        list.source.owner_type()
                    ));
                    widget.end_rename();
                    rows.push(wrapped(row, kind, key, name, false));
                }
            }
        }
        rows.extend(parts);
        if snapshot.len == 0
            && let Some(empty) = list.source.empty()
        {
            rows.push(empty);
        }
        let children = self.fill_children(app, &rows, path, owner, fresh);
        let filled = ListKind {
            filled: Some(Filled { snapshot, entries, aids, activations, texts }),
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
    /// near, where they scrolled, and what typing to find found; and those
    /// of an app's own widgets that tell it their size.
    pub(super) fn send_list_commands<P: Platform>(&mut self, app: &mut Common<P>) {
        let now = (app.clock)();
        let mut sent = self.tree.sized();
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
        if !sent.is_empty() {
            for (path, act) in &sent {
                app.runtime.send_act(self.root, &view, path, act, Origin::App);
            }
            self.run_batch(app);
        }
        // What typing to find sent is the person's: a command marked
        // `confirm` is asked about.
        self.send(app, &found);
    }

    /// Has each list `cx.reveal` named scroll to the row it named, at its
    /// next layout.
    pub(super) fn reveal_rows<P: Platform>(&mut self, app: &mut Common<P>) {
        let asks = app.runtime.take_reveal_asks(self.root);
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

    /// Starts renaming the row each `cx.edit_row` named, in the list it
    /// named, at its next layout.
    pub(super) fn edit_rows<P: Platform>(&mut self, app: &mut Common<P>) {
        let asks = app.runtime.take_edit_asks(self.root);
        let Some(view) = self.view.clone() else { return };
        for (instance, list, key) in asks {
            let Some(path) = named_path(&view, self.root, instance, &list, &mut Vec::new()) else {
                log::debug(format_args!("cx.edit_row({list:?}, {key:?}) names nothing shown"));
                continue;
            };
            let Some(widget) = self.tree.list_mut(&path) else {
                log::debug(format_args!("cx.edit_row({list:?}, {key:?}) names no list"));
                continue;
            };
            if !widget.rename_key(key.clone()) {
                log::debug(format_args!(
                    "cx.edit_row({list:?}, {key:?}) names a list without `.edit_row`, or a row \
                     it lacks"
                ));
                continue;
            }
            self.tree.relayout_at(&path);
        }
    }

    /// Gives the focus to the field of each row whose renaming began,
    /// once the field shows.
    pub(super) fn focus_fields(&mut self) {
        let mut fields = Vec::new();
        self.tree.each_list(|path, list| {
            if let Some(field) = list.take_field_focus() {
                fields.push([path, field.as_slice()].concat());
            }
        });
        for field in fields {
            self.ask_focus(field);
        }
    }

    /// Ends the renaming of the row whose field has the serial `serial`,
    /// as the field asks. With `text`, the list's rename is sent, unless
    /// the app's `command_state` refuses it, which keeps the field open
    /// with the reason under it. Otherwise, and once it is sent, the field
    /// closes and the focus it had goes back to the list.
    pub(super) fn renamed<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        text: Option<String>,
    ) {
        let Some(field) = self.tree.path_of_serial(serial) else { return };
        let Some(list) = self.renaming_list(&field) else { return };
        let Some(view) = self.view.clone() else { return };
        let Some(widget) = self.tree.list_mut(&list) else { return };
        let act = text.and_then(|text| widget.rename_command(text));
        let refusal = act
            .as_ref()
            .and_then(|act| app.runtime.act_state(self.root, &view, &list, act).reason().cloned());
        if let Some(reason) = refusal {
            widget.refuse_rename(reason);
            self.tree.relayout_at(&list);
            return;
        }
        widget.end_rename();
        self.tree.relayout_at(&list);
        if self.tree.focus() == Some(field.as_slice()) {
            self.tree.set_focus(Some(list.clone()));
        }
        if let Some(act) = act {
            self.send(app, &[(list, act)]);
        }
    }

    /// The path of the list whose row being renamed has its field at
    /// `field`, if one does.
    fn renaming_list(&mut self, field: &[usize]) -> Option<Vec<usize>> {
        (0..field.len()).rev().find_map(|end| {
            let widget = self.tree.list_mut(&field[..end])?;
            (widget.rename_field() == Some(&field[end..])).then(|| field[..end].to_vec())
        })
    }

    /// Ends the renaming of a row when a press that went to `chain` lands
    /// outside its field, on nothing that takes the focus: the focus goes
    /// back to the list, and the field, losing it, renames the row.
    pub(super) fn pressed_outside_field(&mut self, chain: &[Vec<usize>]) {
        let Some(focus) = self.tree.focus().map(<[usize]>::to_vec) else { return };
        if chain.contains(&focus) {
            return;
        }
        if let Some(list) = self.renaming_list(&focus) {
            self.tree.set_focus(Some(list));
        }
    }

    /// Starts renaming the row of each slow click that is due at `now`:
    /// a press on the text of a selected row that no second press made a
    /// double-click.
    pub(super) fn rename_slow_clicks(&mut self, now: u64) {
        let mut due = Vec::new();
        self.tree.each_list(|path, list| {
            if list.rename_slow_click(now) {
                due.push(path.to_vec());
            }
        });
        for path in due {
            self.tree.relayout_at(&path);
        }
    }

    /// When the first slow click the window's lists wait on is due, in
    /// the host's clock's nanoseconds.
    pub(super) fn slow_click_due(&mut self) -> Option<u64> {
        let mut first: Option<u64> = None;
        self.tree.each_list(|_, list| {
            if let Some(due) = list.slow_click_due() {
                first = Some(first.map_or(due, |first| first.min(due)));
            }
        });
        first
    }

    /// Has each scroll and list `cx.scroll_to` named move to the edge it
    /// named, and what is around each element `cx.scroll_into_sight` named
    /// move until it shows, at its next layout.
    pub(super) fn scroll_named<P: Platform>(&mut self, app: &mut Common<P>) {
        let asks = app.runtime.take_scroll_asks(self.root);
        let Some(view) = self.view.clone() else { return };
        for (instance, name, edge) in asks {
            let Some(path) = named_path(&view, self.root, instance, &name, &mut Vec::new()) else {
                log::debug(format_args!("a scroll to {name:?} ({edge:?}) names nothing shown"));
                continue;
            };
            let Some(edge) = edge else {
                self.tree.reveal(&path);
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
    pub(super) fn find_in_lists<P: Platform>(&mut self, app: &mut Common<P>) {
        let mut searching = Vec::new();
        self.tree.each_list(|path, list| {
            if list.find.searching() {
                searching.push(path.to_vec());
            }
        });
        let Some(view) = self.view.clone() else { return };
        for path in searching {
            let owner = owner_at(&view, self.root, &path);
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
                let found = app.runtime.with_component(owner, |component| {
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
    pub(super) fn scroll_wants<P: Platform>(&mut self, app: &mut Common<P>, layer: LayerId) {
        let now = (app.clock)();
        let Some(serial) = self.layering.scroll_of(layer) else { return };
        if let Some((path, list)) = self.tree.list_by_serial(serial) {
            list.follow(now);
            self.tree.relayout_at(&path);
        } else if let Some((path, scroll)) = self.tree.scroll_by_serial(serial) {
            scroll.follow(now);
            self.tree.relayout_at(&path);
        }
    }
}

/// `row`, the row of an entry, in the wrapper that tells the screen
/// reader its place, keyed by its item's or section's key. The reader
/// reads a row as one, named by `.row_name` where it was given, or else by
/// its first text, and described by the rest of what it shows, or by the
/// row's own `.description` (`window_tree/access.rs`), so what a row shows
/// besides its name (a pin, a preview) reaches the reader; the cells of a
/// table's row are read one by one, and so is a row `renaming` in place,
/// whose field the reader reaches.
fn wrapped(
    row: Rc<Node>,
    kind: RowKind,
    key: EntryKey,
    name: Option<Text>,
    renaming: bool,
) -> Rc<Node> {
    let modifiers = Modifiers {
        read_as_one: kind.reads_as_one() && !renaming,
        accessible_name: name,
        description: row.wrapped().modifiers.description.clone(),
        ..Modifiers::default()
    };
    Rc::new(Node {
        kind: Kind::Widget(Rc::new(kind)),
        key: Some(ElementKey::new(key)),
        name: None,
        offers: Vec::new(),
        models: Vec::new(),
        modifiers: Rc::new(modifiers),
        made: row.made,
        children: vec![row],
        from_iterator: false,
    })
}
