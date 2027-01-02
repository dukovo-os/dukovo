// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's accessibility nodes (section 17.1 of the design): each
//! widget's [`Node`], with what its element's modifiers add, its bounds on
//! the screen after every transform, and its children.
//!
//! A node with no role is not read by itself: its children take its place
//! in its parent, so the columns and rows that only arrange things are not
//! read. A group read as one keeps its parts' names, joined, as its own,
//! and drops its parts; a list's row is named by its first text instead,
//! and described by the rest of what it shows (section 13.1). The commands
//! its parts offer, and the controls in it, are offered as its own named
//! commands (section 17.2), which the window tree runs on the part.
//! Children the last layout did not place are not in the tree. The
//! AccessKit adapter (`adapter`) reads what this gives, and joins a group's
//! parts' names once it has formatted them in the person's language.
//!
//! A widget's node takes a number the first time it is described, which
//! it keeps while it lives (`Retained::access_id`): the reader names a
//! node by it. A widget that draws parts the reader moves between (a
//! canvas's, a calendar's days) writes a node for each with a key
//! (`Node::add_part`); each is numbered as a widget's is, keeps its number
//! under its key (`Retained::part_ids`) and shares the widget's path, and
//! the reader's action on it reaches the widget with the key. A widget that reads its children in groups (`access_groups`,
//! as a list reads each section) has a group node made around each, named
//! by the text of the first, which is numbered from its number (`group`).

use std::ops::Range;
use std::rc::Rc;

use dukui_render::geometry::{self, Point, Rect};

use super::focus::covered_to;
use crate::Text;
use crate::access::{Action, Node, PartNode, Role, RowFold};
use crate::command::label_message;
use crate::element::Act;
use crate::keymap::Keymap;
use crate::reconcile::Retained;
use crate::widget::AccessCx;
use crate::window_tree::env::Env;

/// One node of the tree, with its place in the window's tree.
#[derive(Clone)]
pub(crate) struct AccessNode {
    /// The number the reader knows it by.
    pub(crate) id: u32,
    /// The child indexes from the root to the node.
    pub(crate) path: Vec<usize>,
    /// What its widget says of it. A part's is the widget's own while the
    /// part is as it was.
    pub(crate) node: Rc<Node>,
    /// Its bounds in the window's points, after every transform.
    pub(crate) bounds: Rect,
    /// The commands its element offers, which the reader runs by name.
    pub(crate) offers: Vec<Act>,
    /// The command its widget sends when it is pressed.
    pub(crate) sends: Option<Act>,
    pub(crate) children: Vec<AccessNode>,
    /// For a node its widget wrote for a part of what it draws, the part's
    /// key: the node shares the widget's path.
    pub(crate) part: Option<u64>,
}

/// The words the reader reads for `node` in the language of `env`, or for
/// the first node under it that has any.
pub(crate) fn first_words(node: &AccessNode, env: &Env) -> Option<String> {
    let own = node.node.words(env).filter(|words| !words.trim().is_empty());
    own.or_else(|| node.children.iter().find_map(|child| first_words(child, env)))
}

/// The numbers a window gives its widgets' nodes, in turn.
#[derive(Debug)]
pub(crate) struct Numbers {
    next: u32,
}

impl Numbers {
    /// The number of the window's own node, which no widget's takes.
    pub(crate) const WINDOW: u32 = 1;

    /// Past this many, a window numbers its widgets anew from the start:
    /// one pass numbers no more widgets than a window holds, far fewer
    /// than the half of the numbers left.
    const MOST: u32 = u32::MAX / 2;

    /// The numbers of a window none of whose widgets has one yet.
    pub(crate) fn new() -> Numbers {
        Numbers { next: Numbers::WINDOW + 1 }
    }

    /// Whether the numbers are spent, and the window's widgets are to be
    /// numbered anew.
    pub(crate) fn spent(&self) -> bool {
        self.next > Numbers::MOST
    }

    /// Numbers that are spent, so the next pass numbers the widgets anew.
    #[cfg(test)]
    pub(crate) fn spent_for_tests() -> Numbers {
        Numbers { next: Numbers::MOST + 1 }
    }

    fn take(&mut self) -> u32 {
        let number = self.next;
        self.next += 1;
        number
    }

    /// The number of the group node made around the node numbered
    /// `header` and the nodes after it, counted down from the largest
    /// number, which no widget's number reaches (`MOST`).
    pub(crate) fn group(header: u32) -> u32 {
        u32::MAX - header
    }

    /// Whether `id` numbers a group node made around a widget's children,
    /// which shares its parent's path and is never focused itself.
    pub(crate) fn is_group(id: u32) -> bool {
        id > Numbers::MOST
    }
}

/// What describing a window's widgets goes by.
pub(crate) struct Describing<'a> {
    /// The person's keyboard, whose layout names the keys of commands.
    pub(crate) keymap: &'a Keymap,
    /// Where a node that is described for the first time takes its number.
    pub(crate) numbers: &'a mut Numbers,
    /// The path of the widget that has the keyboard, where that matters.
    pub(crate) focus: Option<&'a [usize]>,
}

/// The nodes `node` gives its parent: its own, or its children's in its
/// place, but for what a cover lies over, which waits. `to_window` takes
/// logical pixels in `node`'s parent's space to the window's points.
/// `menu` is whether a context menu is around it.
pub(crate) fn describe(
    node: &mut Retained,
    to_window: geometry::Transform,
    path: &mut Vec<usize>,
    by: &mut Describing<'_>,
    menu: bool,
    out: &mut Vec<AccessNode>,
) {
    let keymap = by.keymap;
    let mut written = said_by_itself(node, keymap, menu);
    // Whether it opens a context menu itself, around what it holds.
    let opens = written.actions().contains(&Action::ShowMenu);
    let own = node.transform.map_or(to_window, |transform| transform.then(&to_window));
    let inner = node.turn.map_or(own, |turn| turn.then(&own));
    let mut children = Vec::new();
    let covered = covered_to(node);
    for (index, child) in node.children.iter_mut().enumerate().skip(covered) {
        if child.laid.placed {
            path.push(index);
            describe(child, inner, path, by, menu || opens, &mut children);
            path.pop();
        }
    }
    if node.modifiers.still {
        children.iter_mut().for_each(only_read);
    }
    link_labels(&mut children);
    if let Some(widget) = &node.state {
        let groups = widget.access_groups();
        if !groups.is_empty() {
            children = grouped(children, &groups, path);
        }
    }
    if menu && written.is_row() {
        // The menu around a list is about the row it is asked on.
        written.add_action(Action::ShowMenu);
    }
    for run in written.text_runs_mut() {
        run.rect = bounds(inner, run.rect);
    }
    let parts = written.take_part_nodes();
    if !parts.is_empty() || !node.part_ids.is_empty() {
        let mut ids = PartIds::after(std::mem::take(&mut node.part_ids), by.numbers);
        let parts = parts.iter().map(|part| describe_part(part, inner, path, &mut ids));
        children = among(children, parts, &written.take_children_among(), path.len());
        node.part_ids = ids.into_sorted();
    }
    let modifiers = &node.modifiers;
    if let Some(name) = &modifiers.accessible_name {
        written.set_name(name.clone());
        // A container that the view names is a group of what it holds.
        if written.role().is_none() {
            written.set_role(Role::Group);
        }
    }
    if let Some(description) = modifiers.description.as_ref().filter(|_| !written.is_row()) {
        written.set_description(description.clone());
    }
    if let Some(level) = modifiers.heading_level {
        written.set_heading_level(level);
    }
    if modifiers.labels_next {
        written.set_labels_next();
    }
    let gathers = written.is_row() || modifiers.read_as_one;
    let fold = if gathers { fold_of(&children) } else { None };
    if modifiers.read_as_one {
        if written.role().is_none() {
            written.set_role(Role::Group);
        }
        if written.is_row() {
            name_row(&mut written, &children, modifiers.description.as_ref());
        } else {
            if written.name().is_none() {
                written.set_parts(names(&children));
            }
            if written.description().is_none()
                && let Some(words) = badge_words(&children)
            {
                written.set_description(words.clone());
            }
        }
        offer_parts(&children, path.len(), &mut written);
        if menu_within(node, keymap).is_some() {
            written.add_action(Action::ShowMenu);
        }
        // The keyboard on a control in it is on that control, not on the
        // whole, which was read before.
        children = by.focus.and_then(|at| take(children, at)).into_iter().collect();
    }
    if let Some(fold) = fold {
        if written.is_row() {
            written.take_fold(&fold);
        } else {
            // A table's cell, whose parts its row does not see.
            written.set_fold(fold);
        }
    }
    if node.modifiers.tooltip.is_some() || node.modifiers.hover_card.is_some() {
        let mut words: Vec<Text> = node.modifiers.tooltip.iter().cloned().collect();
        if let Some(card) = &node.modifiers.hover_card {
            content_words(&card.content, &mut words);
        }
        if written.role().is_some() {
            // One that has the whole of words that are trimmed says to who
            // hears them what they heard already.
            words.retain(|word| Some(word) != written.name());
            written.add_to_description(words);
        } else if let Some(first) = children.first_mut() {
            // A wrapper with no role of its own, as a context menu's is,
            // passes what it describes to the control inside it.
            Rc::make_mut(&mut first.node).add_to_description(words);
        }
    }
    if written.reads_content() {
        let mut parts = names(&children);
        if written.named_by_title() && !parts.is_empty() {
            written.set_name(parts.remove(0));
        }
        written.set_value_parts(parts);
        children.clear();
    }
    if written.leaves_content_out() {
        children.clear();
    }
    if written.role().is_none() {
        if opens {
            // The menu is of what it is around: the reader finds it there.
            for child in &mut children {
                Rc::make_mut(&mut child.node).add_action(Action::ShowMenu);
            }
        }
        if out.is_empty() {
            // Nothing is copied through the wrappers around one element.
            *out = children;
        } else {
            out.append(&mut children);
        }
        return;
    }
    out.push(AccessNode {
        id: *node.access_id.get_or_insert_with(|| by.numbers.take()),
        path: path.clone(),
        node: Rc::new(written),
        bounds: bounds(own, node.place),
        offers: node.offers.clone(),
        sends: node.sends.clone(),
        children,
        part: None,
    });
}

/// What the widget of `node` says of itself, with a context menu around it
/// where `menu` says so.
fn said_by_itself(node: &Retained, keymap: &Keymap, menu: bool) -> Node {
    let mut said = Node::default();
    if let Some(widget) = &node.state {
        let cx = AccessCx { bounds: node.content, keymap: keymap.clone(), menu };
        widget.accessibility(&cx, &mut said);
    }
    said
}

/// Whether the reader may press `node`, which is no control that cannot be
/// used.
pub(super) fn takes_press(node: &Retained, keymap: &Keymap) -> bool {
    said_by_itself(node, keymap, false).actions().contains(&Action::Default)
}

/// The path, from `node` on, of the context menu that is around all that
/// `node` holds: none where it holds several things side by side, or a
/// control, whose menu is its own. What is read as one has that menu, since
/// the reader finds nothing inside it.
pub(crate) fn menu_within(node: &Retained, keymap: &Keymap) -> Option<Vec<usize>> {
    let mut path = Vec::new();
    let mut within = node;
    loop {
        let mut placed = within.children.iter().enumerate().filter(|(_, child)| child.laid.placed);
        let (index, only) = placed.next().filter(|_| placed.next().is_none())?;
        let said = said_by_itself(only, keymap, false);
        if said.role().is_some() {
            return None;
        }
        path.push(index);
        if said.actions().contains(&Action::ShowMenu) {
            return Some(path);
        }
        within = only;
    }
}

/// Has nothing offered of `node` and what is in it but to be read.
fn only_read(node: &mut AccessNode) {
    Rc::make_mut(&mut node.node).offer_nothing();
    node.offers.clear();
    node.sends = None;
    node.children.iter_mut().for_each(only_read);
}

/// The words that the content at `node` shows, in reading order: a hover
/// card's, which the reader gives as its element's description, or a
/// button's.
pub(crate) fn content_words(node: &crate::element::Node, out: &mut Vec<Text>) {
    if let crate::element::Kind::Widget(kind) = &node.kind
        && let Some(words) = kind.words()
    {
        out.push(words.clone());
    }
    for child in &node.children {
        content_words(child, out);
    }
}

/// The numbers of a widget's parts, by their keys.
struct PartIds<'a> {
    numbers: &'a mut Numbers,
    /// Those the parts had, in the order of their keys, and which of them a
    /// part has again.
    kept: Vec<(u64, u32)>,
    taken: Vec<bool>,
    /// Those the parts have.
    ids: Vec<(u64, u32)>,
}

impl<'a> PartIds<'a> {
    fn after(kept: Vec<(u64, u32)>, numbers: &'a mut Numbers) -> PartIds<'a> {
        let taken = vec![false; kept.len()];
        PartIds { numbers, ids: Vec::with_capacity(kept.len()), kept, taken }
    }

    /// The number of the part `key`: the one it had, or else one of the
    /// window's.
    fn number(&mut self, key: u64) -> u32 {
        let had = self.kept.binary_search_by_key(&key, |(had, _)| *had).ok();
        let had = had.filter(|at| !std::mem::replace(&mut self.taken[*at], true));
        let id = had.map_or_else(|| self.numbers.take(), |at| self.kept[at].1);
        self.ids.push((key, id));
        id
    }

    fn into_sorted(mut self) -> Vec<(u64, u32)> {
        self.ids.sort_by_key(|(key, _)| *key);
        self.ids
    }
}

/// The node of `part`, which the widget at `path` wrote, and of its own
/// parts below it, each with its number among `ids`.
fn describe_part(
    part: &PartNode,
    to_window: geometry::Transform,
    path: &[usize],
    ids: &mut PartIds<'_>,
) -> AccessNode {
    let PartNode { key, rect, node } = part;
    let id = ids.number(*key);
    let mut written = Rc::clone(node);
    if !written.text_runs().is_empty() {
        for run in Rc::make_mut(&mut written).text_runs_mut() {
            run.rect = bounds(to_window, run.rect);
        }
    }
    let below = node.part_nodes().iter();
    let children = below.map(|child| describe_part(child, to_window, path, ids)).collect();
    AccessNode {
        id,
        path: path.to_vec(),
        node: written,
        bounds: bounds(to_window, *rect),
        offers: Vec::new(),
        sends: None,
        children,
        part: Some(*key),
    }
}

/// `children`, the nodes of the children of a node that is `depth` deep, and
/// its `parts` after them, but for the children that `places` names, each
/// with how many parts are before it.
fn among(
    children: Vec<AccessNode>,
    parts: impl ExactSizeIterator<Item = AccessNode>,
    places: &[(usize, usize)],
    depth: usize,
) -> Vec<AccessNode> {
    let mut all = Vec::with_capacity(children.len() + parts.len());
    let mut later: Vec<(usize, AccessNode)> = Vec::new();
    for child in children {
        let place = child
            .path
            .get(depth)
            .and_then(|index| places.iter().position(|(child, _)| child == index));
        match place {
            Some(place) => later.push((place, child)),
            None => all.push(child),
        }
    }
    later.sort_by_key(|(place, _)| *place);
    let mut later = later.into_iter().peekable();
    for (before, part) in parts.enumerate() {
        while let Some((_, child)) = later.next_if(|(place, _)| places[*place].1 <= before) {
            all.push(child);
        }
        all.push(part);
    }
    all.extend(later.map(|(_, child)| child));
    all
}

/// The node of the widget at `path` in `nodes` or under them.
fn take(nodes: Vec<AccessNode>, path: &[usize]) -> Option<AccessNode> {
    let mut on_the_way = nodes.into_iter().filter(|node| path.starts_with(&node.path));
    on_the_way.find_map(|node| {
        let is_it = node.path == path && node.part.is_none() && !Numbers::is_group(node.id);
        if is_it { Some(node) } else { take(node.children, path) }
    })
}

/// Names each node that follows a label by the label's node: a form's
/// control is read with the text before it as its name.
fn link_labels(nodes: &mut [AccessNode]) {
    for index in 1..nodes.len() {
        if nodes[index - 1].node.labels_next() {
            let label = nodes[index - 1].id;
            Rc::make_mut(&mut nodes[index].node).set_labelled_by(label);
        }
    }
}

/// `children`, the nodes of the children of the node at `path`, with those
/// of each of `groups`, which name children by index, made the children of
/// a group node. A group is named by its first child, its header; a run
/// with no header stays as it is.
fn grouped(children: Vec<AccessNode>, groups: &[Range<usize>], path: &[usize]) -> Vec<AccessNode> {
    let child_of = |node: &AccessNode| node.path[path.len()];
    let mut out = Vec::with_capacity(children.len());
    let mut children = children.into_iter();
    let mut next = children.next();
    while let Some(first) = next.take() {
        let Some(group) = groups.iter().find(|group| group.contains(&child_of(&first))) else {
            out.push(first);
            next = children.next();
            continue;
        };
        let mut members = vec![first];
        for node in children.by_ref() {
            if group.contains(&child_of(&node)) {
                members.push(node);
            } else {
                next = Some(node);
                break;
            }
        }
        out.extend(group_node(members, path));
    }
    out
}

/// The group node `members` make when the first is a heading, or the
/// members as they are.
fn group_node(members: Vec<AccessNode>, path: &[usize]) -> Vec<AccessNode> {
    let Some(header) = members.first().filter(|first| first.node.heading_level().is_some()) else {
        return members;
    };
    let mut written = Node::default();
    written.set_role(Role::Group);
    match header.node.name() {
        Some(name) => written.set_name(name.clone()),
        None => written.set_parts(header.node.parts().to_vec()),
    }
    let bounds = members.iter().fold(header.bounds, |all, member| all.union(&member.bounds));
    vec![AccessNode {
        id: Numbers::group(header.id),
        path: path.to_vec(),
        node: Rc::new(written),
        bounds,
        offers: Vec::new(),
        sends: None,
        children: members,
        part: None,
    }]
}

/// What ends a command's ID in the name of an action, before the path of the
/// control to press, where a group has several that send the same command.
pub(super) const WITHIN: char = '@';

/// The name of the action that presses the control at `path`, from the group
/// it is in on, which sends the command `id` as another one before it does.
fn press_within(id: &str, path: &[usize]) -> String {
    let steps: Vec<String> = path.iter().map(usize::to_string).collect();
    format!("{id}{WITHIN}{}", steps.join("."))
}

/// The path that [`press_within`] put in `id`, if it did.
pub(super) fn pressed_within(id: &str) -> Option<Vec<usize>> {
    let (_, steps) = id.split_once(WITHIN)?;
    steps.split('.').map(|step| step.parse().ok()).collect()
}

/// Offers on `group`, whose path has `at` steps, what `parts` and the nodes
/// below them offer: their elements' commands and their own named ones, and
/// each control that takes a press, named as the part is.
fn offer_parts(parts: &[AccessNode], at: usize, group: &mut Node) {
    for part in parts {
        for offer in &part.offers {
            group.add_command(offer.command.id(), label_message(&*offer.command));
        }
        for (id, label) in part.node.commands() {
            group.add_command(id.clone(), label.clone());
        }
        if let Some(act) =
            part.sends.as_ref().filter(|_| part.node.actions().contains(&Action::Default))
        {
            let (id, name) = (act.command.id(), part.node.name().cloned());
            let name = name.unwrap_or_else(|| label_message(&*act.command));
            // Buttons such as "Move up" and "Move down" send one command with
            // another argument.
            match group.commands().iter().find(|(known, _)| known == id) {
                None => group.add_command(id, name),
                Some((_, other)) if *other == name => {}
                Some(_) => group.add_command(press_within(id, &part.path[at..]), name),
            }
        }
        offer_parts(&part.children, at, group);
    }
}

/// Takes the numbers of the nodes of `node`'s subtree, so the next pass
/// numbers them anew.
pub(crate) fn forget_numbers(node: &mut Retained) {
    node.access_id = None;
    node.part_ids.clear();
    node.children.iter_mut().for_each(forget_numbers);
}

/// The words of the first badge among `nodes` and the nodes below them.
fn badge_words(nodes: &[AccessNode]) -> Option<&Text> {
    nodes.iter().find_map(|node| node.node.badge_words().or_else(|| badge_words(&node.children)))
}

/// Names `row`, a list's row read as one, whose parts are `parts`, and
/// describes it (section 13.1). Its name is the list's `.row_name` where
/// it gave one, or else the row's first text. Its description is the rest
/// of what it shows, in reading order: its other texts, its icons'
/// descriptions and its busy rings' names, leaving out a text the same as its
/// name; or `given`, the row's own `.description`, where it has one. What the
/// row says of itself, as that it is not checked, comes first, and the
/// badge's words end it. The controls in the row are in neither.
fn name_row(row: &mut Node, parts: &[AccessNode], given: Option<&Text>) {
    let mut shown = Vec::new();
    shown_words(parts, &mut shown);
    let name = match row.name() {
        Some(name) => Some(name.clone()),
        None => {
            let first = shown.iter().position(|(_, text)| *text).map(|at| shown.remove(at).0);
            if let Some(first) = &first {
                row.set_name(first.clone());
            }
            first
        }
    };
    let mut words = row.description_parts().to_vec();
    match given {
        Some(given) => words.push(given.clone()),
        None => words.extend(
            shown
                .into_iter()
                .filter(|(words, text)| !*text || Some(words) != name.as_ref())
                .map(|(words, _)| words),
        ),
    }
    words.extend(badge_words(parts).cloned());
    row.set_description_parts(words);
}

/// The words `nodes` and the nodes below them show, in reading order,
/// each with whether it is a text's, or else an icon's description. A
/// control's words are its own and not the row's: the reader reaches the
/// control by itself. A context menu around a text makes no control of it,
/// nor does folding what the row stands for, which the row does.
fn shown_words(nodes: &[AccessNode], out: &mut Vec<(Text, bool)>) {
    for node in nodes {
        let does = node.node.actions().iter().any(|action| *action != Action::ShowMenu);
        let controls = does || node.sends.is_some() || !node.offers.is_empty();
        if controls && node.node.fold().is_none() {
            continue;
        }
        match node.node.role() {
            Some(Role::Label) => out.extend(node.node.name().map(|name| (name.clone(), true))),
            // A busy ring's name ("Loading") says what the row is waiting on.
            Some(Role::Image | Role::ProgressBar) => {
                out.extend(node.node.name().map(|name| (name.clone(), false)));
            }
            _ => {}
        }
        shown_words(&node.children, out);
    }
}

/// What the first of `nodes` and the nodes below them that folds the row it
/// is in says of it. A row within them keeps its own.
fn fold_of(nodes: &[AccessNode]) -> Option<RowFold> {
    nodes.iter().filter(|node| !node.node.is_row()).find_map(|node| match node.node.fold() {
        Some(fold) => Some(fold.clone()),
        None => fold_of(&node.children),
    })
}

/// The names of `nodes` and the nodes below them, in reading order.
fn names(nodes: &[AccessNode]) -> Vec<Text> {
    let mut names = Vec::new();
    for node in nodes {
        names.extend(node.node.name().cloned());
        names.extend(self::names(&node.children));
    }
    names
}

/// Where `to_window` moves the corners of `place`, in order around it.
pub(super) fn corners(to_window: geometry::Transform, place: Rect) -> [Point; 4] {
    [
        Point::new(place.left(), place.top()),
        Point::new(place.right(), place.top()),
        Point::new(place.right(), place.bottom()),
        Point::new(place.left(), place.bottom()),
    ]
    .map(|corner| to_window.apply(corner))
}

/// The smallest rectangle in the window holding `place` moved by
/// `to_window`.
pub(crate) fn bounds(to_window: geometry::Transform, place: Rect) -> Rect {
    let [first, rest @ ..] = corners(to_window, place);
    rest.iter().fold(Rect::new(first, geometry::Size::default()), |rect, corner| {
        rect.union(&Rect::new(*corner, geometry::Size::default()))
    })
}
