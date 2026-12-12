// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Elements: what `view` returns (sections 8.3 and 8.7 of the design).
//!
//! An element is a cheap description, made again in every view: a node of
//! some kind (a control, a layout, a part), with its key, its name, the
//! commands it offers and its children. DukUI compares each view's
//! elements with the last ones (`reconcile`) to keep the state widgets
//! hold where the person left it.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;
use std::panic::Location;
use std::rc::Rc;

use crate::command::{AnyCommand, Route};
use crate::context;
use crate::ids::ModelId;
use crate::key::ElementKey;
use crate::model::{Model, Shared};
use crate::part::PartNode;
use crate::{Commands, Uses};

/// A description of part of the screen, for a component whose commands are
/// `C`. Controls, layouts and modifiers make or wrap one; it hides the type
/// of what it holds.
pub struct Element<C> {
    pub(crate) node: Rc<Node>,
    _commands: PhantomData<fn() -> C>,
}

/// One node of an element tree.
#[derive(Clone)]
pub(crate) struct Node {
    pub(crate) kind: Kind,
    pub(crate) key: Option<ElementKey>,
    pub(crate) name: Option<ElementKey>,
    pub(crate) offers: Vec<Act>,
    /// The models `.model(&handle)` names for the commands in this subtree.
    pub(crate) models: Vec<ModelRoute>,
    pub(crate) children: Vec<Rc<Node>>,
    /// Whether the children came from an iterator, so their number may
    /// change and each needs a key.
    pub(crate) from_iterator: bool,
}

/// What a node is.
#[derive(Clone)]
pub(crate) enum Kind {
    /// Nothing shows.
    Empty,
    /// A control or a layout.
    Widget(Rc<dyn ElementKind>),
    /// A part, shown where its holder's view places it.
    Part(PartNode),
}

/// A control or a layout: DukUI's own (section 10 on), which are the only
/// kinds an element can hold; a canvas is how an app draws what they do not.
pub(crate) trait ElementKind: Any {
    /// Its name in a debug build's messages: `button`, `text_field`.
    fn name(&self) -> &'static str;

    /// For a value control, a digest of what its command acts on (the note
    /// whose title a field edits): when it differs from the last view's,
    /// the control starts fresh (section 8.7).
    fn target(&self) -> Option<u64> {
        None
    }
}

/// A command held in a view, with where it goes.
#[derive(Clone)]
pub(crate) struct Act {
    pub(crate) command: Rc<dyn AnyCommand>,
    pub(crate) route: Route,
}

/// A model instance that `.model(&handle)` names for the model commands in
/// its subtree.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ModelRoute {
    pub(crate) model: TypeId,
    pub(crate) id: ModelId,
}

impl<C> Element<C> {
    pub(crate) fn from_node(node: Node) -> Element<C> {
        Element { node: Rc::new(node), _commands: PhantomData }
    }

    pub(crate) fn from_rc(node: Rc<Node>) -> Element<C> {
        Element { node, _commands: PhantomData }
    }

    /// An element of `kind` with `children`.
    pub(crate) fn new(kind: Kind, children: Vec<Element<C>>, from_iterator: bool) -> Element<C> {
        Element::from_node(Node {
            kind,
            key: None,
            name: None,
            offers: Vec::new(),
            models: Vec::new(),
            children: children.into_iter().map(|child| child.node).collect(),
            from_iterator,
        })
    }

    /// An element that shows nothing, for a view with nothing to show yet.
    #[must_use]
    pub fn empty() -> Element<C> {
        Element::new(Kind::Empty, Vec::new(), false)
    }

    fn node_mut(&mut self) -> &mut Node {
        // An element is changed only while it is being built, when it is
        // the only handle to its node; a memo's shared node is copied.
        Rc::make_mut(&mut self.node)
    }
}

impl<C> Clone for Element<C> {
    fn clone(&self) -> Element<C> {
        Element::from_rc(Rc::clone(&self.node))
    }
}

impl<C> fmt::Debug for Element<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.node, f)
    }
}

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct(self.kind.name());
        if let Some(key) = &self.key {
            out.field("key", key);
        }
        if let Some(name) = &self.name {
            out.field("id", name);
        }
        if !self.offers.is_empty() {
            let ids: Vec<&str> = self.offers.iter().map(|act| act.command.id()).collect();
            out.field("offers", &ids);
        }
        if !self.children.is_empty() {
            out.field("children", &self.children);
        }
        out.finish_non_exhaustive()
    }
}

impl Kind {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Kind::Empty => "empty",
            Kind::Widget(widget) => widget.name(),
            Kind::Part(part) => part.type_name,
        }
    }
}

/// Anything that becomes an [`Element`] of a component whose commands are
/// `C`: a builder, an element, a helper's result. The modifiers are its
/// methods, so they apply to each alike, and each returns an `Element`.
pub trait IntoElement<C>: Sized {
    /// The element.
    fn into_element(self) -> Element<C>;

    /// Keys this element among its siblings, so the state its widget keeps
    /// follows its item when the items move (section 8.7).
    fn key<K: Hash + Eq + fmt::Debug + 'static>(self, key: K) -> Element<C> {
        let mut element = self.into_element();
        element.node_mut().key = Some(ElementKey::new(key));
        element
    }

    /// Names this element, so `run` can focus it or scroll to it:
    /// `.id("title")`, then `cx.focus("title")`. Names are a component's
    /// own; an enum's variant names as well as a string does.
    fn id<N: Hash + Eq + fmt::Debug + 'static>(self, name: N) -> Element<C> {
        let mut element = self.into_element();
        element.node_mut().name = Some(ElementKey::new(name));
        element
    }

    /// Offers `command` while this element shows, for the shortcut, menu
    /// or palette that runs it (section 9.8). It may be one of the
    /// component's commands, or of a group its commands `uses`.
    fn offer<G: Commands>(self, command: G) -> Element<C>
    where
        C: Uses<G>,
    {
        let mut element = self.into_element();
        element.node_mut().offers.push(Act { command: Rc::new(command), route: C::route() });
        element
    }

    /// Sends the commands of `handle`'s model type held in this element to
    /// that instance, when the app has no model of that type of its own: a
    /// document's draft that an editor's controls change.
    fn model<M: Model>(self, handle: &Shared<M>) -> Element<C> {
        let mut element = self.into_element();
        element.node_mut().models.push(ModelRoute { model: TypeId::of::<M>(), id: handle.id() });
        element
    }
}

impl<C> IntoElement<C> for Element<C> {
    fn into_element(self) -> Element<C> {
        self
    }
}

/// Keeps the last view's subtree while `key` is equal, describing it again
/// only when the key changes: the escape hatch for a view a profile shows
/// is costly (section 8.6). Outside a view, it describes it every time.
#[track_caller]
pub fn memo<C, K>(key: &K, describe: impl FnOnce() -> Element<C>) -> Element<C>
where
    K: Hash + Eq + fmt::Debug + Clone + 'static,
{
    let place = (Location::caller(), ElementKey::new(key.clone()));
    if let Some(Some(node)) = context::with_memos(|memos| memos.find(&place)) {
        return Element::from_rc(node);
    }
    let element = describe();
    context::with_memos(|memos| memos.keep(place, Rc::clone(&element.node)));
    element
}

type MemoPlace = (&'static Location<'static>, ElementKey);

/// A component's memos: the subtrees its last view kept, and those its
/// current view keeps.
#[derive(Default)]
pub(crate) struct Memos {
    last: HashMap<MemoPlace, Rc<Node>>,
    next: HashMap<MemoPlace, Rc<Node>>,
}

impl Memos {
    /// The last view's subtree for `place`, kept for the next view too.
    /// A place met twice in one view is described afresh the second time.
    fn find(&mut self, place: &MemoPlace) -> Option<Rc<Node>> {
        if self.next.contains_key(place) {
            return None;
        }
        let node = self.last.remove(place)?;
        self.next.insert(place.clone(), Rc::clone(&node));
        Some(node)
    }

    fn keep(&mut self, place: MemoPlace, node: Rc<Node>) {
        self.next.entry(place).or_insert(node);
    }

    /// Ends a view: what it kept is what the next one finds.
    pub(crate) fn finish(&mut self) {
        self.last = std::mem::take(&mut self.next);
    }
}

/// An element kind for the runtime's own tests: a box with a name and an
/// optional target, which holds children.
#[cfg(test)]
pub(crate) mod test_kind {
    use std::rc::Rc;

    use super::{Element, ElementKind, Kind};

    pub(crate) struct Boxed {
        pub(crate) name: &'static str,
    }

    impl ElementKind for Boxed {
        fn name(&self) -> &'static str {
            self.name
        }
    }

    pub(crate) struct Field {
        pub(crate) target: u64,
    }

    impl ElementKind for Field {
        fn name(&self) -> &'static str {
            "field"
        }

        fn target(&self) -> Option<u64> {
            Some(self.target)
        }
    }

    /// A box named `name` holding `children`.
    pub(crate) fn boxed<C>(name: &'static str, children: Vec<Element<C>>) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(Boxed { name })), children, false)
    }

    /// A box whose children came from an iterator.
    pub(crate) fn listed<C>(name: &'static str, children: Vec<Element<C>>) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(Boxed { name })), children, true)
    }

    /// A value control acting on `target`.
    pub(crate) fn field<C>(target: u64) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(Field { target })), Vec::new(), false)
    }
}

#[cfg(test)]
mod tests {
    use super::test_kind::boxed;
    use super::{Element, IntoElement, Memos, memo};
    use crate::context;
    use crate::{Attributes, Commands};

    #[derive(Clone, Debug, PartialEq)]
    enum Command {
        Save,
    }

    impl Commands for Command {
        fn id(&self) -> &'static str {
            "editor.save"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    #[test]
    fn modifiers_set_the_outer_node() {
        let element: Element<Command> =
            boxed("row", vec![Element::empty()]).key(3_u64).id("row").offer(Command::Save);
        let node = &element.node;
        assert_eq!(node.key, Some(crate::key::ElementKey::new(3_u64)));
        assert_eq!(node.name, Some(crate::key::ElementKey::new("row")));
        assert_eq!(node.offers.len(), 1);
        assert_eq!(
            format!("{element:?}"),
            "row { key: 3, id: \"row\", offers: [\"editor.save\"], children: [empty { .. }], .. }"
        );
    }

    #[test]
    fn a_memo_keeps_its_subtree_while_its_key_is_equal() {
        context::begin();
        let view = |version: u32, described: &mut u32| -> Element<Command> {
            memo(&version, || {
                *described += 1;
                boxed("costly", Vec::new())
            })
        };
        let mut described = 0;
        let mut memos = Memos::default();
        for version in [1, 1, 2, 2] {
            context::set_memos(Some(std::mem::take(&mut memos)));
            let _ = view(version, &mut described);
            memos = context::set_memos(None).unwrap();
            memos.finish();
        }
        context::end();
        assert_eq!(described, 2);
    }
}
