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
use std::time::{Duration, Instant};

use dukui_platform::{KeyEvent as PlatformKey, Platform, PointerEvent, PointerKind};
use dukui_render::layer::{LayerId, Property};

use crate::collection::{
    Apart, Entry, EntryKey, Filled, Found, ListKind, ListSource, ListWidget, Picture, Pictures,
    RowKind, RowLook, Snapshot, Ticked, first_texts, with_field,
};
use crate::context;
use crate::controls::{Draft, draft_field};
use crate::element::{Kind, Node};
use crate::holders::component_in;
use crate::ids::{Address, InstanceId};
use crate::key::ElementKey;
use crate::layout::Point;
use crate::log;
use crate::modifiers::Modifiers;
use crate::origin::Origin;
use crate::render::Arrived;
use crate::text::Text;
use crate::widget::DraftEnd;

use super::keys::{is_modifier, named_path, owner_at};
use super::{Common, WindowHost};

/// How many times one layout fills its lists again with the rows they
/// want, so rows whose heights move what shows are described in the same
/// frame; the fills after those wait for the next frame.
pub(super) const REFILLS: usize = 3;

/// How many names a search reads before it lets the frame go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// Those of one slice of time.
    Slice,
    /// All there are.
    All,
}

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
        let list_at = self.tree.list_mut(path);
        let (last, hold) =
            list_at.map_or((None, None), |widget| (widget.snapshot().cloned(), widget.holds()));
        let snapshot = match (fresh, last) {
            (false, Some(last)) => Some(last),
            (_, last) => {
                let source = Rc::clone(&list.source);
                app.runtime
                    .with_component(owner, |component| {
                        source.read(component, last.as_ref(), hold.as_deref())
                    })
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
                    busy: HashSet::new(),
                    pictures: Rc::default(),
                    texts: Vec::new(),
                    ticked: Rc::default(),
                }),
                ..list.clone()
            })),
        };
        // A row whose field opens, changes or closes is described anew.
        let anew = widget.take_redescribe();
        widget.prepare(list, &snapshot);
        let asked = widget.take_tick_asks();
        if !asked.is_empty() {
            let source = Rc::clone(&list.source);
            let made = app.runtime.with_component(owner, |component| {
                asked
                    .iter()
                    .filter_map(|(runs, on)| source.tick(component, &snapshot, runs, *on))
                    .collect::<Vec<_>>()
            });
            self.found.extend(made.unwrap_or_default().into_iter().map(|act| (path.clone(), act)));
        }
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
        if widget.has_ticks() {
            widget.set_ticked(Rc::new(ticks_of(app, owner, &snapshot, widget, &wanted, fresh)));
        }
        let renamed = widget.renamed_key().cloned();
        let renamed_at = widget.renamed_at();
        let items = items_of(source.as_ref(), &snapshot, &wanted);
        let pictures = widget.pictures();
        // The app cannot describe an item it no longer has.
        let picture_of = |entry: &Entry, key: Option<&EntryKey>| -> Option<&Picture> {
            match (entry, key?) {
                (Entry::Item(index), EntryKey::Item(key)) if source.ended(&snapshot, *index) => {
                    pictures.get(key)
                }
                _ => None,
            }
        };
        let (described, activations, busy) = app
            .runtime
            .with_component(owner, |component| {
                let described = wanted
                    .iter()
                    .zip(&keys)
                    .map(|(entry, key)| {
                        if let Some(picture) = picture_of(entry, key.as_ref()) {
                            let look = Some(RowLook::ended());
                            return Some((
                                Rc::clone(&picture.row),
                                picture.name.clone(),
                                None,
                                look,
                            ));
                        }
                        let name = match entry {
                            Entry::Item(index) => source.row_name(component, &snapshot, *index),
                            Entry::Header(_) => None,
                        };
                        // The name the field of the item being renamed
                        // holds, read anew at each fill.
                        let here = renamed_at.filter(|(at, _)| at == entry);
                        let draft = here.zip(renamed.as_ref()).and_then(|((_, cell), key)| {
                            let renames = source.renames()?;
                            let held = renames.name(component, key)?;
                            let words = translations.format(&held);
                            let selected = renames.selected(component, key, &words);
                            Some((cell, held, words, selected))
                        });
                        // The row being renamed is described at each fill,
                        // so its field is put in it again.
                        let row = kept
                            .get(entry)
                            .filter(|_| draft.is_none())
                            .cloned()
                            .or_else(|| source.describe(component, &snapshot, *entry));
                        // A grid's cells stand apart by themselves.
                        let look = match entry {
                            Entry::Item(index) if source.grid().is_none() => {
                                source.look(component, &snapshot, *index)
                            }
                            Entry::Item(_) | Entry::Header(_) => None,
                        };
                        row.map(|row| (row, name, draft, look))
                    })
                    .collect::<Vec<_>>();
                let activations = source.activations(component, &snapshot, &wanted);
                (described, activations, source.busy(component, &snapshot, &items))
            })
            .unwrap_or_default();
        let activated: HashSet<usize> = activations.iter().map(|(item, _)| *item).collect();
        let renamed_busy = widget.renamed_item().is_some_and(|item| busy.contains(&item));
        widget.set_busy(busy.clone());
        // Described first: a tree's rows say what they hold as they are described.
        let kinds: Vec<_> =
            wanted.iter().map(|entry| widget.row_kind(*entry, &activated)).collect();
        let mut entries = Vec::with_capacity(wanted.len());
        let mut rows = Vec::with_capacity(wanted.len());
        let mut texts = Vec::new();
        let steady = source.steady();
        let mut taken = Pictures::new();
        let refusal = widget.rename_refusal().cloned();
        let finds_texts = source.renames().is_some() || source.selecting().draws_frames();
        for (((entry, kind), key), row) in wanted.iter().zip(kinds).zip(keys).zip(described) {
            let (Some((row, name, draft, look)), Some(key)) = (row, key) else { continue };
            let kind = look.as_ref().map_or(kind, |look| kind.standing(look.apart()));
            let chip = look.and_then(|look| look.chip());
            let cells = source.grid().is_some() && matches!(entry, Entry::Item(_));
            let names = if finds_texts { first_texts(&row, cells) } else { Vec::new() };
            let child = rows.len();
            entries.push(*entry);
            if steady && let EntryKey::Item(key) = &key {
                taken.insert(key.clone(), Picture { row: Rc::clone(&row), name: name.clone() });
            }
            let renaming = draft.filter(|_| !renamed_busy).and_then(|draft| {
                let (cell, held, words, selected) = draft;
                let path = names.get(cell)?.as_ref()?;
                let field = draft_field(Draft {
                    selected,
                    tab_goes_on: source.renames()?.how().tab_goes_on,
                    name: words,
                    refusal: refusal.clone(),
                });
                widget.place_field([&[child, 0], path.as_slice()].concat());
                // The reader hears whose name the field holds: its row's,
                // or in a grid its cell's.
                let name = if cells { None } else { Some(name.clone().unwrap_or(held)) };
                Some(wrapped(with_field(&row, path, field), kind, key.clone(), name, true))
            });
            if renaming.is_none() && renamed_at.is_some_and(|(at, _)| at == *entry) {
                log::debug(format_args!(
                    "an item of a list of {} is busy, or shows no text to rename",
                    source.owner_type()
                ));
                widget.end_rename();
            }
            rows.push(renaming.unwrap_or_else(|| {
                let row = wrapped(row, kind, key, name, false);
                chip.map_or_else(|| Rc::clone(&row), |chip| with_chip(&row, chip))
            }));
            let inside = |path: Vec<usize>| [&[0], path.as_slice()].concat();
            texts.push(names.into_iter().map(|path| path.map(inside)).collect());
        }
        let ticked = Rc::clone(widget.ticked());
        rows.extend(parts);
        if snapshot.len == 0
            && let Some(empty) = list.source.empty()
        {
            rows.push(empty);
        }
        let children = self.fill_children(app, &rows, path, owner, fresh);
        let filled = ListKind {
            filled: Some(Filled {
                snapshot,
                entries,
                aids,
                activations,
                busy,
                pictures: Rc::new(taken),
                texts,
                ticked,
            }),
            ..list.clone()
        };
        Rc::new(Node {
            kind: Kind::Widget(Rc::new(filled)),
            children,
            from_iterator: true,
            ..Node::clone(node)
        })
    }

    /// Tells the lists whose rows hold still whether the person has the menu
    /// of a row open or drags something, which keeps the rows in place.
    pub(super) fn engage_lists(&mut self) {
        let drags = self.drag.dragging();
        let focused = context::is_active(self.public);
        let menu = self.surfaces.menu_owner().map(<[usize]>::to_vec);
        let mut moved = Vec::new();
        self.tree.each_list(|path, list| {
            let menu = menu.as_ref().is_some_and(|at| at.starts_with(path) || path.starts_with(at));
            if list.engage(drags || menu, focused) {
                moved.push(path.to_vec());
            }
        });
        for path in moved {
            self.tree.relayout_at(&path);
        }
    }

    /// Tells the lists whose rows hold still what the pointer does, which is
    /// at `at` in the window, or over none of it.
    pub(super) fn point_lists<P: Platform>(
        &mut self,
        app: &Common<P>,
        event: &PointerEvent,
        at: Option<Point>,
    ) {
        let mut steady = false;
        self.tree.each_list(|_, list| steady |= list.source().steady());
        if !steady {
            return;
        }
        let over = match (event.kind, at) {
            (PointerKind::Leave, _) | (_, None) => Vec::new(),
            (_, Some(at)) => self.hit_at(at),
        };
        let down = match event.kind {
            PointerKind::Button { pressed, .. } => Some(pressed),
            _ => None,
        };
        let now = self.age(app);
        let mut moved = Vec::new();
        self.tree.each_list(|path, list| {
            if list.note_pointer(over.iter().any(|over| over == path), down, now) {
                moved.push(path.to_vec());
            }
        });
        for path in moved {
            self.tree.relayout_at(&path);
        }
    }

    /// Tells the lists whose rows hold still that a finger came down or was
    /// lifted on `chain`, the widgets it is on: a second tap is on the row
    /// that had the first.
    pub(super) fn touch_lists<P: Platform>(&mut self, app: &Common<P>, chain: &[Vec<usize>]) {
        let now = self.age(app);
        self.tree.each_list(|path, list| {
            if chain.iter().any(|at| at.starts_with(path)) {
                list.note_step(now);
            }
        });
    }

    /// Has the rows that hold still move on, but those of the list that has
    /// what is at `path`: the person types or presses there, which may be to
    /// ask for other rows.
    pub(super) fn let_lists_go(&mut self, at: Option<&[usize]>) {
        let mut moved = Vec::new();
        self.tree.each_list(|path, list| {
            if at.is_none_or(|at| !at.starts_with(path)) && list.let_go() {
                moved.push(path.to_vec());
            }
        });
        for path in moved {
            self.tree.relayout_at(&path);
        }
    }

    /// Sends the commands the window's lists and scrolls have to send: the
    /// selection's keys the items lost, what is in view, the end coming
    /// near, where they scrolled, and what typing to find found; and those
    /// of an app's own widgets that tell it their size.
    pub(super) fn send_list_commands<P: Platform>(&mut self, app: &mut Common<P>) {
        let now = (app.clock)();
        let mut sent = self.tree.sized();
        let age = self.age(app);
        let (sends, said) = self.tree.widget_sends(age);
        sent.extend(sends);
        for said in said {
            let words = self.tree.env().text(&said);
            self.tree.say(words, crate::access::Politeness::Polite);
        }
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

    /// Has each list that `cx.reveal` or `cx.scroll_to_row` named scroll to
    /// the row it named, and each text to read to the block, at its next
    /// layout.
    pub(super) fn reveal_rows<P: Platform>(&mut self, app: &mut Common<P>) {
        let asks = app.runtime.take_reveal_asks(self.root);
        let Some(view) = self.view.clone() else { return };
        for (instance, list, (key, to_top)) in asks {
            let Some(path) = named_within(&view, self.root, instance, &list) else {
                log::debug(format_args!("cx.reveal({list:?}, {key:?}) names nothing shown"));
                continue;
            };
            if self.tree.reveal_block(&path, &key) {
                self.tree.relayout_at(&path);
                continue;
            }
            let Some(widget) = self.tree.list_mut(&path) else {
                log::debug(format_args!("cx.reveal({list:?}, {key:?}) names no list"));
                continue;
            };
            widget.reveal_key(key, to_top);
            self.tree.relayout_at(&path);
        }
    }

    /// Starts renaming the row each `cx.edit_row` named, in the list it
    /// named, at its next layout.
    pub(super) fn edit_rows<P: Platform>(&mut self, app: &mut Common<P>) {
        let asks = app.runtime.take_edit_asks(self.root);
        let Some(view) = self.view.clone() else { return };
        for (instance, list, key) in asks {
            let Some(path) = named_within(&view, self.root, instance, &list) else {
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

    /// Ends the renaming of the item whose field has the serial `serial`, as
    /// the draft in the field `end`ed. A new name goes to the app with the
    /// list's rename, unless the app says that something is wrong with it,
    /// which keeps the field open with the reason under it. A name with
    /// something wrong that the focus leaves is dropped, as Escape drops
    /// any. Once the field closes, the focus it had goes back to the list,
    /// or after Tab to the next item's field.
    pub(super) fn draft_ended<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        end: DraftEnd,
    ) {
        let Some(field) = self.tree.path_of_serial(serial) else { return };
        let Some(list) = self.renaming_list(&field) else { return };
        let leaving = matches!(end, DraftEnd::Leaving(_));
        let (name, next) = match end {
            DraftEnd::Enter(name) | DraftEnd::Leaving(name) => (name, None),
            DraftEnd::Tab { name, back } => (name, Some(back)),
            DraftEnd::Escape => return self.drop_draft(app, &list, &field),
        };
        let problem = name.as_deref().and_then(|name| self.draft_problem(app, &list, name));
        if problem.is_some() && leaving {
            return self.drop_draft(app, &list, &field);
        }
        let Some(view) = self.view.clone() else { return };
        let Some(widget) = self.tree.list_mut(&list) else { return };
        let act = name.and_then(|name| widget.rename_command(name));
        let refusal = problem.or_else(|| {
            app.runtime.act_state(self.root, &view, &list, act.as_ref()?).reason().cloned()
        });
        if refusal.is_some() {
            if widget.refuse_rename(refusal) {
                self.tree.relayout_at(&list);
            }
            return;
        }
        let selects = match next {
            Some(back) => widget.rename_next(back),
            None => {
                widget.end_rename();
                None
            }
        };
        self.close_field(&list, &field);
        let sent: Vec<_> = act.into_iter().chain(selects).map(|act| (list.clone(), act)).collect();
        self.send(app, &sent);
    }

    /// Closes the field at `field` of the list at `list`, whose item keeps
    /// its name, and tells the app where it asked for that (`.on_cancel`).
    fn drop_draft<P: Platform>(&mut self, app: &mut Common<P>, list: &[usize], field: &[usize]) {
        let Some(widget) = self.tree.list_mut(list) else { return };
        let act = widget.cancel_command();
        widget.end_rename();
        self.close_field(list, field);
        if let Some(act) = act {
            self.send(app, &[(list.to_vec(), act)]);
        }
    }

    /// Has the list at `list` lay its rows out without the field that was at
    /// `field`, and take back the focus if the field has it.
    fn close_field(&mut self, list: &[usize], field: &[usize]) {
        self.tree.relayout_at(list);
        if self.tree.focus() == Some(field) {
            self.tree.set_focus(Some(list.to_vec()));
        }
    }

    /// Shows what is wrong with `text`, which the draft in the field with
    /// the serial `serial` now holds, or that nothing is.
    pub(super) fn draft_changed<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        text: &str,
    ) {
        let Some(field) = self.tree.path_of_serial(serial) else { return };
        let Some(list) = self.renaming_list(&field) else { return };
        let problem = self.draft_problem(app, &list, text);
        let widget = self.tree.list_mut(&list);
        if widget.is_some_and(|widget| widget.refuse_rename(problem)) {
            self.tree.relayout_at(&list);
        }
    }

    /// What the app says is wrong with `name` for the item being renamed in
    /// the list at `list` (`RowEdit::check`).
    fn draft_problem<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        list: &[usize],
        name: &str,
    ) -> Option<Text> {
        let owner = owner_at(self.view.as_ref()?, self.root, list);
        let widget = self.tree.list_mut(list)?;
        let (key, source) = (widget.renamed_key()?.clone(), Rc::clone(widget.source()));
        let problem = |component: &dyn Any| source.renames()?.problem(component, &key, name);
        app.runtime.with_component(owner, problem).flatten()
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
            let Some(path) = named_within(&view, self.root, instance, &name) else {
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

    /// Goes on with typing to find in each list that searches, for a slice
    /// of time; a search that goes on has the list laid out again, so the
    /// next frame comes for its next slice.
    pub(super) fn find_in_lists<P: Platform>(&mut self, app: &mut Common<P>) {
        let searching = self.lists_that(|list| list.find.searching());
        self.search_in(app, searching, Reads::Slice);
    }

    /// Ends the searches of typing to find before the press of `key`, which
    /// is for the item whose name was typed: F2 and Delete would be done to
    /// the one the keyboard is still on. A key that goes on with the word
    /// has its search begin again and waits for none.
    pub(super) fn find_before_key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) {
        if !key.pressed || is_modifier(&key.key) {
            return;
        }
        let held = key.modifiers;
        let types = !(held.control || held.alt || held.logo)
            && key.text.as_ref().is_some_and(|text| !text.is_empty());
        let time = u64::try_from(key.time.as_nanos()).unwrap_or(u64::MAX);
        let waits =
            self.lists_that(|list| list.find.searching() && !(types && list.find.typing(time)));
        self.search_in(app, waits, Reads::All);
    }

    /// Ends the searches of typing to find before a press of the pointer or
    /// a finger, or what the screen reader asks for, which may be for the
    /// item whose name was typed, as a press on Delete is. The press on a
    /// list says itself which item is meant: a search there ends with no
    /// answer, and its rows stay under the pointer. `at` is the place in the
    /// window's content that is pressed, if one is.
    pub(super) fn find_before_press<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        at: Option<Point>,
    ) {
        for path in self.lists_that(|list| list.find.searching()) {
            let place = self.tree.window_place(&path);
            if at.is_some_and(|at| place.is_some_and(|place| place.contains(at)))
                && let Some(list) = self.tree.list_mut(&path)
            {
                list.find.stop();
            } else {
                self.search_in(app, vec![path], Reads::All);
            }
        }
    }

    /// The paths of the window's lists that are as `wanted` says.
    fn lists_that(&mut self, wanted: impl Fn(&ListWidget) -> bool) -> Vec<Vec<usize>> {
        let mut paths = Vec::new();
        self.tree.each_list(|path, list| {
            if wanted(list) {
                paths.push(path.to_vec());
            }
        });
        paths
    }

    /// Searches in the lists at `searching`, reading as many names as
    /// `reads` says. A list with `.row_name` reads each item's name with the
    /// component whose view holds the list, passing over the items of folded
    /// sections. A list without searches the rows it described, by the names
    /// the screen reader reads.
    fn search_in<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        searching: Vec<Vec<usize>>,
        reads: Reads,
    ) {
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
                        source.item_name(component, &snapshot, index).map(|name| env.text_of(name))
                    };
                    let taken = || match reads {
                        Reads::Slice => began.elapsed(),
                        Reads::All => Duration::ZERO,
                    };
                    find.search(source.items(&snapshot), name_of, taken)
                });
                let Some(widget) = self.tree.list_mut(&path) else { continue };
                widget.find = find;
                found
            } else {
                let names = self.tree.child_names(&path, source.grid().is_some());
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

/// How many states of boxes are kept with those of the rows described.
const KEPT: usize = 4096;

/// What the app says of the tick boxes of `entries`, rows of `widget`: read
/// from `owner`, whose view the list is in. Where the view is not `fresh`,
/// the app has nothing else to say of a row whose box showed before.
fn ticks_of<P: Platform>(
    app: &mut Common<P>,
    owner: InstanceId,
    snapshot: &Snapshot,
    widget: &ListWidget,
    entries: &[Entry],
    fresh: bool,
) -> Ticked {
    let source = Rc::clone(widget.source());
    let mut ticked = Ticked::default();
    if fresh {
        let asked = source
            .no_ticks()
            .and_then(|act| app.runtime.state_at(Address::Instance(owner), &*act.command));
        let refused = asked.filter(|state| !state.is_available());
        ticked.refusal = refused.and_then(|state| state.reason().cloned());
    } else {
        // A section's header may scroll away and come back, and is not to
        // have all of its items asked about again.
        let last = widget.ticked();
        ticked.refusal.clone_from(&last.refusal);
        if last.states.len() <= KEPT {
            ticked.states.clone_from(&last.states);
        } else {
            let states = last
                .states
                .iter()
                .filter(|(entry, _)| matches!(entry, Entry::Header(_)) || entries.contains(entry));
            ticked.states.extend(states.map(|(entry, state)| (*entry, *state)));
        }
    }
    let lacking: Vec<Entry> =
        entries.iter().filter(|entry| !ticked.states.contains_key(*entry)).copied().collect();
    let groups: Vec<_> = lacking.iter().map(|entry| widget.items_of_entry(*entry)).collect();
    let read = app
        .runtime
        .with_component(owner, |component| source.tick_states(component, snapshot, &groups));
    ticked.states.extend(lacking.into_iter().zip(read.unwrap_or_default()));
    ticked
}

/// The items that `entries` show, one for each cell of a grid's rows.
fn items_of(source: &dyn ListSource, snapshot: &Snapshot, entries: &[Entry]) -> Vec<usize> {
    let mut items = Vec::with_capacity(entries.len());
    for entry in entries {
        let Entry::Item(row) = *entry else { continue };
        match source.grid() {
            Some(grid) => {
                let cells = 0..grid.held(snapshot, row);
                items.extend(cells.map(|cell| source.item_of(snapshot, row, cell)));
            }
            None => items.push(row),
        }
    }
    items
}

/// `row`, wrapped, with `chip` over its end, which says what is being done
/// to its item.
fn with_chip(row: &Rc<Node>, chip: Rc<Node>) -> Rc<Node> {
    let children = row.children.iter().cloned().chain([chip]).collect();
    Rc::new(Node { children, ..Node::clone(row) })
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
        // The controls of an item that is gone take nothing.
        still: kind.apart() == Apart::Ended,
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

/// The path of the list or the scroll that the element with the ID `name`
/// shows, among those of the component `instance`: where a menu is around
/// it, the ID is on the menu's element, and this is what it is around.
fn named_within(
    view: &Node,
    root: InstanceId,
    instance: InstanceId,
    name: &ElementKey,
) -> Option<Vec<usize>> {
    let mut path = named_path(view, root, instance, name, &mut Vec::new())?;
    let mut node = path.iter().try_fold(view, |node, at| node.children.get(*at).map(|it| &**it))?;
    while node.wraps() {
        path.push(0);
        node = &node.children[0];
    }
    Some(path)
}

/// Where a test looks for a row it has not seen described.
#[cfg(feature = "testing")]
impl WindowHost {
    /// Has the first list that holds an item whose `.row_name` is `named`
    /// scroll to it. An item its section's fold hides is not one, as the
    /// person cannot see it. Returns whether there is such an item.
    pub(crate) fn seek_named_row<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        named: impl Fn(&str) -> bool,
    ) -> bool {
        let translations = Rc::clone(&self.tree.env().translations);
        for (path, owner, list) in self.lists_of_view(app) {
            let Some(widget) = self.tree.list_mut(&path) else { continue };
            let Some(snapshot) = widget.snapshot().cloned() else { continue };
            let source = Rc::clone(&list.source);
            if !source.names_rows() {
                continue;
            }
            let found = app.runtime.with_component(owner, |component| {
                (0..snapshot.len).find(|index| {
                    !widget.folded_away(*index)
                        && source
                            .row_name(component, &snapshot, *index)
                            .is_some_and(|words| named(&translations.format(&words)))
                })
            });
            if let Some(index) = found.flatten() {
                widget.reveal_key(source.key(&snapshot, index), false);
                self.tree.relayout_at(&path);
                return true;
            }
        }
        false
    }

    /// Has the `list`th list of the view, counted from 0, scroll to its
    /// item `from`, or the next that no fold hides. Returns the item to ask
    /// for next, which is a part of a view further on, or `None` when the
    /// list has no item from `from` on.
    pub(crate) fn seek_item<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        list: usize,
        from: usize,
    ) -> Option<usize> {
        let (path, _, kind) = self.lists_of_view(app).into_iter().nth(list)?;
        let widget = self.tree.list_mut(&path)?;
        let snapshot = widget.snapshot()?.clone();
        let index = (from..snapshot.len).find(|index| !widget.folded_away(*index))?;
        widget.reveal_key(kind.source.key(&snapshot, index), false);
        // Fewer than the rows described, so none is stepped over.
        let next = index + (widget.wanted().len() / 2).max(1);
        self.tree.relayout_at(&path);
        Some(next)
    }

    /// How many lists the view has.
    pub(crate) fn list_count<P: Platform>(&mut self, app: &mut Common<P>) -> usize {
        self.lists_of_view(app).len()
    }

    /// Each list of the view, with its path and the component whose view
    /// it is in, in view order.
    fn lists_of_view<P: Platform>(
        &self,
        app: &Common<P>,
    ) -> Vec<(Vec<usize>, InstanceId, ListKind)> {
        fn walk(
            node: &Node,
            owner: InstanceId,
            path: &mut Vec<usize>,
            found: &mut Vec<(Vec<usize>, InstanceId, ListKind)>,
        ) {
            if let Kind::Widget(kind) = &node.kind {
                let kind: &dyn Any = kind.as_ref();
                if let Some(list) = kind.downcast_ref::<ListKind>() {
                    found.push((path.clone(), owner, list.clone()));
                    return;
                }
            }
            let owner = component_in(node, owner);
            for (index, child) in node.children.iter().enumerate() {
                path.push(index);
                walk(child, owner, path, found);
                path.pop();
            }
        }
        let mut found = Vec::new();
        if let Some(view) = &self.view {
            walk(view, self.root, &mut Vec::new(), &mut found);
        }
        found.retain(|(_, owner, _)| app.runtime.has_instance(*owner));
        found
    }
}
