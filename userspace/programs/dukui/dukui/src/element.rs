// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Elements: what `view` returns (sections 8.3 and 8.7 of the design).
//!
//! An element is a cheap description, made again in every view: a node of
//! some kind (a control, a layout, a part), with its key, its name, the
//! commands it offers, its modifiers and its children. DukUI compares each
//! view's elements with the last ones (`reconcile`) to keep the state
//! widgets hold where the person left it.
//!
//! The modifiers are `IntoElement`'s methods (sections 11, 15 and 17):
//! each sets a field of the node's one shared `Modifiers`, which the window
//! tree reads as it lays out, paints and describes the node.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;
use std::panic::Location;
use std::rc::Rc;
use std::time::Duration;

#[cfg(any(test, feature = "shell"))]
use dukui_platform::shell::{PanelManner, PanelPlace};
use dukui_text::edit::Changes;

use crate::access::Politeness;
use crate::command::{AnyCommand, Route};
use crate::context;
use crate::controls;
use crate::controls::look::Emphasis;
use crate::document::EditKind;
use crate::game_keys::GameKeys;
use crate::gesture::Gesture;
use crate::holders::Holders;
use crate::ids::ModelId;
use crate::key::{ElementKey, ModelKey};
use crate::layout::{Align, Anchor, Gap, Inset, Length, OverlayKind, Point, Transform, Vector};
use crate::model::{Model, Shared};
use crate::modifiers::{
    FullScreen, LayoutData, Modifiers, OnEscape, OnKey, OnSettled, PressOutside, TitleBar,
};
use crate::motion::{Motion, Transition};
use crate::part::PartNode;
use crate::style::{Border, ControlSize, DataColor, Elevation, Ground, Outline, Scheme};
use crate::widget::{AnyWidget, BuildCx};
use crate::{Commands, Text, Uses};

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
    pub(crate) modifiers: Rc<Modifiers>,
    pub(crate) children: Vec<Rc<Node>>,
    /// Whether the children came from an iterator, so their number may
    /// change and each needs a key.
    pub(crate) from_iterator: bool,
    /// Where the app's code made it.
    pub(crate) made: MadeAt,
}

/// Where in the app's code an element was made, which the inspector shows:
/// the call of its builder. Only a debug build keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MadeAt(#[cfg(debug_assertions)] &'static Location<'static>);

impl MadeAt {
    /// The place that called the caller, which is `#[track_caller]`, as
    /// each function between it and the app's code is.
    #[track_caller]
    pub(crate) fn here() -> MadeAt {
        MadeAt(
            #[cfg(debug_assertions)]
            Location::caller(),
        )
    }

    /// The place, in a debug build.
    pub(crate) fn place(self) -> Option<&'static Location<'static>> {
        #[cfg(debug_assertions)]
        return Some(self.0);
        #[cfg(not(debug_assertions))]
        None
    }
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

    /// For a value control, the label a form shows before it: its
    /// command's label. A control that draws its own label, as a toggle
    /// does after its box, gives none.
    fn form_label(&self) -> Option<Text> {
        None
    }

    /// Whether it only stands around its one child, as a context menu and a
    /// badge do.
    fn wraps(&self) -> bool {
        false
    }

    /// The words a text shows, for the reader of a hover card that holds
    /// them and for the tip of a button that does: other kinds give none.
    fn words(&self) -> Option<&Text> {
        None
    }

    /// The tooltip it shows when the view gives it none, which its widget's
    /// node already says to the reader: a meter's says what its color
    /// means, and a failed picture's Retry button why it failed. Its other
    /// kinds have none.
    fn tooltip(&self) -> Option<Text> {
        None
    }

    /// The command a control holds and sends when pressed, which a key of
    /// the command's shortcut runs while the control shows (section 9.8).
    fn command(&self) -> Option<&Act> {
        None
    }

    /// What else it sends, for a widget that sends several commands: the
    /// app says of each whether it can run now, and the widget shows that and
    /// guards it. No key runs them, since each is about what the person does
    /// in the widget.
    fn sends(&self) -> Vec<Act> {
        Vec::new()
    }

    /// The values a person can give its command through it, each as the
    /// command that sets it and the words that say the value, in their
    /// order: what the command palette lists (section 9.9).
    fn values(&self) -> Vec<(Act, Text)> {
        Vec::new()
    }

    /// The standard command of the window's own that it shows and runs, which
    /// is no offer of the command: Undo or Redo in a command bar.
    fn standard(&self) -> Option<crate::Standard> {
        None
    }

    /// Whether it shows the label of its [`command`](ElementKind::command)
    /// where the view gives it no content of its own, so that a tooltip has
    /// no need to.
    fn shows_label(&self) -> bool {
        false
    }

    /// For a widget that keeps children that leave its view, as a page
    /// stack keeps the pages below the one shown: the keys of the children
    /// whose nodes, widget state and all, wait out of the view to come
    /// back. A child with another key that leaves is dropped, as is a kept
    /// one once its key leaves this list.
    fn keeps(&self) -> Option<&[ElementKey]> {
        None
    }

    /// For a surface's layer, whose view the element that shows the
    /// surface is in, which is whose view its content is in too.
    fn holders(&self) -> Option<&Holders> {
        None
    }

    /// Makes the widget the first time an element of this kind shows.
    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget>;
}

/// A command held in a view, with where it goes.
#[derive(Clone)]
pub(crate) struct Act {
    pub(crate) command: Rc<dyn AnyCommand>,
    pub(crate) route: Route,
    /// Sent by a value control (a switch, a slider, a field) as the
    /// person changes its value: the undo steps of such sends merge while
    /// the person keeps editing. A button's, a key's or the palette's
    /// never do (section 9.10).
    pub(crate) edit: bool,
    /// What a text control's editing core said of the edit the command
    /// carries: its kind, which names the undo step it begins, and
    /// whether it begins one (section 14.6).
    pub(crate) run: Option<RunMark>,
    /// The person is asked before it runs, as for a command marked
    /// `confirm`: a press that stands for a hold.
    pub(crate) ask: bool,
    /// The control that sends it says that it destroys something, as a
    /// command marked `destructive` does.
    pub(crate) destructive: bool,
    /// The control did not ask ahead whether this very command can run, so
    /// it could not show it dimmed: the window asks before it sends it, and
    /// tells the person why it cannot run.
    pub(crate) unasked: bool,
}

/// Two are equal when they hold one command, and not one like it: a command
/// need not say whether it equals another.
impl PartialEq for Act {
    fn eq(&self, other: &Act) -> bool {
        Rc::ptr_eq(&self.command, &other.command) && self.route == other.route
    }
}

impl fmt::Debug for Act {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Act").field(&self.command.id()).finish()
    }
}

/// What a text control's editing core says of one edit, for the undo
/// history: what kind of edit it is, whether it begins a step of its own
/// rather than joining the run of typing before it (section 14.6), and
/// whether the command carries the control's whole value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunMark {
    pub(crate) kind: EditKind,
    pub(crate) starts_new_step: bool,
    /// The command carries the whole value, as a field's string does,
    /// so the first inverse of a run undoes all of it; otherwise it
    /// carries a splice, as an editor's edit does, whose inverse undoes
    /// that splice alone.
    pub(crate) whole: bool,
}

impl RunMark {
    /// The mark of an edit the editing core made, sent as a splice:
    /// `changes`' kind, as the document's edits name it, and whether they
    /// begin a step.
    pub(crate) fn of(changes: &Changes) -> RunMark {
        RunMark {
            kind: EditKind::of_change(changes.kind),
            starts_new_step: changes.starts_new_step,
            whole: false,
        }
    }

    /// The mark of an edit the editing core made, sent as the control's
    /// whole value.
    pub(crate) fn of_whole(changes: &Changes) -> RunMark {
        RunMark { whole: true, ..RunMark::of(changes) }
    }
}

impl Act {
    /// The act that sends `command` to the component whose view holds it, of
    /// whose group it is.
    pub(crate) fn own<C: Commands>(command: C) -> Act {
        Act::new(Rc::new(command), <C as Uses<C>>::route())
    }

    /// `command`, going where `route` says, sent other than by editing a
    /// value.
    pub(crate) fn new(command: Rc<dyn AnyCommand>, route: Route) -> Act {
        Act {
            command,
            route,
            edit: false,
            run: None,
            ask: false,
            destructive: false,
            unasked: false,
        }
    }

    /// How a button that sends it stands out among plain ones.
    pub(crate) fn emphasis(&self) -> Emphasis {
        if self.destructive { Emphasis::Destructive } else { Emphasis::of(&*self.command) }
    }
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
    #[track_caller]
    pub(crate) fn new(kind: Kind, children: Vec<Element<C>>, from_iterator: bool) -> Element<C> {
        Element::from_node(Node {
            kind,
            key: None,
            name: None,
            offers: Vec::new(),
            models: Vec::new(),
            modifiers: Modifiers::none(),
            children: children.into_iter().map(|child| child.node).collect(),
            from_iterator,
            made: MadeAt::here(),
        })
    }

    /// The element as the app's code made it at `made`, by its builder.
    pub(crate) fn made(mut self, made: MadeAt) -> Element<C> {
        self.node_mut().made = made;
        self
    }

    /// An element that shows nothing, for a view with nothing to show yet.
    #[must_use]
    #[track_caller]
    pub fn empty() -> Element<C> {
        Element::new(Kind::Empty, Vec::new(), false)
    }

    fn node_mut(&mut self) -> &mut Node {
        // An element is changed only while it is being built, when it is
        // the only handle to its node; a memo's shared node is copied.
        Rc::make_mut(&mut self.node)
    }

    /// A node of `kind` around this element that takes over everything
    /// that places the element in its parent (its key, name, offers,
    /// models and modifiers), so the parent lays out, finds and offers the
    /// wrapper as it did the element; the element is the wrapper's one
    /// child.
    pub(crate) fn wrapped_in(mut self, kind: Kind) -> Element<C> {
        let inner = self.node_mut();
        let mut outer = Node {
            kind,
            key: inner.key.take(),
            name: inner.name.take(),
            offers: std::mem::take(&mut inner.offers),
            models: std::mem::take(&mut inner.models),
            modifiers: std::mem::replace(&mut inner.modifiers, Modifiers::none()),
            children: Vec::new(),
            from_iterator: false,
            made: inner.made,
        };
        outer.children.push(self.node);
        Element::from_node(outer)
    }

    /// The command the element's own control sends.
    pub(crate) fn sends(&self) -> Option<&Act> {
        match &self.node.kind {
            Kind::Widget(kind) => kind.command(),
            Kind::Empty | Kind::Part(_) => None,
        }
    }

    /// The node of the element that the wrappers around it (a badge, a
    /// context menu) stand for, which the view's words, names and offers
    /// are about in whatever order it gives them.
    pub(crate) fn wrapped_mut(&mut self) -> &mut Node {
        let mut node = self.node_mut();
        while node.wraps() {
            node = Rc::make_mut(&mut node.children[0]);
        }
        node
    }

    /// The element with `change` made to what the reader is told of it.
    fn said(mut self, change: impl FnOnce(&mut Modifiers)) -> Element<C> {
        change(Rc::make_mut(&mut self.wrapped_mut().modifiers));
        self
    }

    /// The element with `act` offered while it shows.
    pub(crate) fn offering(mut self, act: Act) -> Element<C> {
        self.wrapped_mut().offers.push(act);
        self
    }

    /// The element with `change` made to its modifiers.
    pub(crate) fn modified(mut self, change: impl FnOnce(&mut Modifiers)) -> Element<C> {
        change(Rc::make_mut(&mut self.node_mut().modifiers));
        self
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

impl Node {
    /// Whether it only stands around the element it is about, as a badge and
    /// a context menu do.
    pub(crate) fn wraps(&self) -> bool {
        matches!(&self.kind, Kind::Widget(kind) if kind.wraps())
    }

    /// The node of the element that the wrappers around it stand for.
    pub(crate) fn wrapped(&self) -> &Node {
        let mut node = self;
        while node.wraps() {
            node = &node.children[0];
        }
        node
    }

    /// What the element shows in a dialog, a popover and a hover card, and
    /// what a deferred node shows once its room is known: part of the view
    /// that holds the element, though none is among its children.
    pub(crate) fn surfaces(&self) -> impl Iterator<Item = &Rc<Node>> {
        let dialog = crate::dialog::open_of(self).map(|open| &open.content);
        let popover = self.modifiers.popover.as_ref().map(|popover| &popover.content);
        let card = self.modifiers.hover_card.as_ref().map(|card| &card.content);
        let held = crate::deferred::kind_of(self).map(|kind| kind.source.held());
        dialog.into_iter().chain(popover).chain(card).chain(held.into_iter().flatten())
    }

    /// Puts `contents` in the place of what [`Node::surfaces`] gives, in
    /// the same order.
    pub(crate) fn set_surfaces(&mut self, contents: Vec<Rc<Node>>) {
        let mut contents = contents.into_iter();
        if let Some(open) = crate::dialog::open_of(self)
            && let Some(content) = contents.next()
        {
            self.kind = crate::dialog::showing(crate::dialog::Open { content, ..open.clone() });
        }
        if self.modifiers.popover.is_some()
            && let Some(content) = contents.next()
            && let Some(popover) = &mut Rc::make_mut(&mut self.modifiers).popover
        {
            popover.content = content;
        }
        if self.modifiers.hover_card.is_some()
            && let Some(content) = contents.next()
            && let Some(card) = &mut Rc::make_mut(&mut self.modifiers).hover_card
        {
            card.content = content;
        }
        if let Some(kind) = crate::deferred::kind_of(self)
            && let Some(source) = kind.source.holding(contents.collect())
        {
            self.kind = Kind::Widget(Rc::new(crate::deferred::DeferredKind::new(source)));
        }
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
    #[track_caller]
    fn into_element(self) -> Element<C>;

    /// Keys this element among its siblings, so the state its widget keeps
    /// follows its item when the items move (section 8.7).
    #[track_caller]
    fn key<K: Hash + Eq + fmt::Debug + 'static>(self, key: K) -> Element<C> {
        let mut element = self.into_element();
        element.node_mut().key = Some(ElementKey::new(key));
        element
    }

    /// Names this element, so `run` can focus it or scroll to it:
    /// `.id("title")`, then `cx.focus("title")`. Names are a component's
    /// own; an enum's variant names as well as a string does.
    #[track_caller]
    fn id<N: Hash + Eq + fmt::Debug + 'static>(self, name: N) -> Element<C> {
        let mut element = self.into_element();
        element.wrapped_mut().name = Some(ElementKey::new(name));
        element
    }

    /// Shows `dialog` over the window while it is `Some`, as a surface of
    /// its own attached to the window (section 20.3): the window behind it
    /// takes no input, the focus moves into the dialog and comes back when
    /// it closes. Escape and the dialog's close button send its
    /// `on_cancel` command.
    #[track_caller]
    fn dialog(self, dialog: Option<crate::Dialog<C>>) -> Element<C> {
        crate::dialog::attach(self.into_element(), dialog)
    }

    /// Offers `command` while this element shows, for the shortcut, menu
    /// or palette that runs it (section 9.8). It may be one of the
    /// component's commands, or of a group its commands `uses`.
    #[track_caller]
    fn offer<G: Commands>(self, command: G) -> Element<C>
    where
        C: Uses<G>,
    {
        self.into_element().offering(Act::new(Rc::new(command), C::route()))
    }

    /// Sends `command` when the person presses the pointer's first button
    /// or a finger beside this element, where nothing takes the press: on a
    /// shade, a picture or the page's ground, and not on a control or on a
    /// game's view. It is for a plate that lies over what waits for it:
    ///
    /// ```
    /// use dukui::prelude::*;
    ///
    /// fn waiting<C: Commands + Clone>(shade: Element<C>, go_on: C) -> Element<C> {
    ///     let plate = card(button(go_on.clone()));
    ///     stack![shade, plate.on_press_outside(go_on)]
    /// }
    /// ```
    ///
    /// The keyboard and a screen reader have no such press, so a control in
    /// the element or a shortcut does the same. For what opens from a control
    /// and closes when the person presses elsewhere there is `.popover(..)`.
    #[track_caller]
    fn on_press_outside<G: Commands>(self, command: G) -> Element<C>
    where
        C: Uses<G>,
    {
        let act = PressOutside(Act::new(Rc::new(command), C::route()));
        self.into_element().modified(|m| m.press_outside = Some(Box::new(act)))
    }

    /// Sends `command` when the person presses Escape while this element
    /// shows: for a part of a window that closes by itself, such as a way
    /// back over a game's table, before the window's own Escape does its
    /// work. The element hears no other key. Of several that show, the
    /// inmost one does, and of two beside each other the later, which lies
    /// over the other. A menu, a sheet, a popover and a control with the
    /// keyboard that takes Escape, such as a text field, come before it. One
    /// whose command cannot run is passed over.
    #[track_caller]
    fn on_escape<G: Commands>(self, command: G) -> Element<C>
    where
        C: Uses<G>,
    {
        let act = OnEscape(Act::new(Rc::new(command), C::route()));
        self.into_element().modified(|m| m.on_escape = Some(Box::new(act)))
    }

    /// Sends `command` when the person presses one of the keys they chose for
    /// `action` while this element shows: for a key of a game that is heard
    /// where no canvas has the keyboard, such as the one for Pause, which
    /// goes on again from the plate that lies over the field. Call it once
    /// for each action.
    ///
    /// The key is known by its place on the keyboard, as the game's canvas
    /// knows it, and comes before a shortcut of the same key. A control with
    /// the keyboard that takes the key comes first, as a text field does and
    /// a button does with Space and Enter, and so do a menu, a sheet and a
    /// popover. With Ctrl, Alt or Super held it is another key. A key that is
    /// held down sends one command. Which of several elements hears it is as
    /// for `.on_escape(command)`, and what a cover lies over doesn't.
    #[track_caller]
    fn on_key_of<A, G>(self, keys: &GameKeys<A>, action: A, command: G) -> Element<C>
    where
        A: Copy + PartialEq,
        G: Commands,
        C: Uses<G>,
    {
        let act = Act::new(Rc::new(command), C::route());
        let on_key = OnKey { keys: keys.places(action), act };
        self.into_element().modified(|m| m.on_keys.push(on_key))
    }

    /// Sends the commands of `handle`'s model type held in this element to
    /// that instance, when the app has no model of that type of its own: a
    /// document's draft that an editor's controls change.
    #[track_caller]
    fn model<M: Model>(self, handle: &Shared<M>) -> Element<C> {
        let mut element = self.into_element();
        element.node_mut().models.push(ModelRoute { model: TypeId::of::<M>(), id: handle.id() });
        element
    }

    /// Has the standard commands held in this element, such as those of Back
    /// and Refresh buttons beside a [`web_view`](crate::web::web_view), run on
    /// `page` where nothing nearer takes them.
    #[track_caller]
    fn page(self, page: &Shared<crate::web::WebPage>) -> Element<C> {
        crate::web::of_page(self.into_element(), page)
    }

    /// Room inside the element's edge, around its content: a [`Space`]
    /// token, such as `Space::Margin` around a page, or logical pixels, or an
    /// [`Inset`] where it is not the same on each side.
    ///
    /// [`Space`]: crate::layout::Space
    #[track_caller]
    fn padding(self, padding: impl Into<Inset>) -> Element<C> {
        let padding = padding.into();
        self.into_element().modified(|m| m.padding = Some(padding))
    }

    /// The gap between a stack's, a grid's or a wrap's children. Stacks
    /// and wraps leave `Space::Related` when it is not set.
    #[track_caller]
    fn spacing(self, spacing: impl Into<Gap>) -> Element<C> {
        let spacing = spacing.into();
        self.into_element().modified(|m| m.spacing = Some(spacing))
    }

    /// The gap between a wrap's lines, or a grid's rows; `Space::Related`
    /// when it is not set.
    #[track_caller]
    fn line_spacing(self, spacing: impl Into<Gap>) -> Element<C> {
        let spacing = spacing.into();
        self.into_element().modified(|m| m.line_spacing = Some(spacing))
    }

    /// How wide the element is (section 11.2): `Length::Shrink`, the
    /// default, `Fill`, `Share(n)` or `Fixed(px)`.
    #[track_caller]
    fn width(self, width: Length) -> Element<C> {
        self.into_element().modified(|m| m.width = width)
    }

    /// How tall the element is.
    #[track_caller]
    fn height(self, height: Length) -> Element<C> {
        self.into_element().modified(|m| m.height = height)
    }

    /// The narrowest the element may be, within what its parent allows.
    #[track_caller]
    fn min_width(self, px: f64) -> Element<C> {
        self.into_element().modified(|m| m.min_width = Some(px))
    }

    /// The widest the element may be.
    #[track_caller]
    fn max_width(self, px: f64) -> Element<C> {
        self.into_element().modified(|m| m.max_width = Some(px))
    }

    /// The shortest the element may be.
    #[track_caller]
    fn min_height(self, px: f64) -> Element<C> {
        self.into_element().modified(|m| m.min_height = Some(px))
    }

    /// The tallest the element may be.
    #[track_caller]
    fn max_height(self, px: f64) -> Element<C> {
        self.into_element().modified(|m| m.max_height = Some(px))
    }

    /// Has the element as high as `other` would be, however large the
    /// letters are: a list that takes one row's height and no more. `other`
    /// does not show.
    #[track_caller]
    fn height_of(self, other: impl IntoElement<C>) -> Element<C> {
        crate::layout::high_as(other.into_element(), self.into_element())
    }

    /// Keeps the element's width over its height at `ratio`, as a video's
    /// frame or an avatar needs: it takes the largest size of that shape
    /// that its parent allows.
    #[track_caller]
    fn aspect_ratio(self, ratio: f64) -> Element<C> {
        self.into_element().modified(|m| m.aspect_ratio = Some(ratio))
    }

    /// When a row or a column has too little room, a child with a higher
    /// number keeps its size longer (section 11.2); the default is 0.
    #[track_caller]
    fn shrink_priority(self, priority: i32) -> Element<C> {
        self.into_element().modified(|m| m.shrink_priority = priority)
    }

    /// Where a stack places its children across it.
    #[track_caller]
    fn align(self, align: Align) -> Element<C> {
        self.into_element().modified(|m| m.align = Some(align))
    }

    /// Where the element sits in the room its parent gives it.
    #[track_caller]
    fn align_self(self, align: Align) -> Element<C> {
        self.into_element().modified(|m| m.align_self = Some(align))
    }

    /// Centers the element in the room its parent gives it: both ways in a
    /// window and in `stack!`, across a column or a row. What a column holds
    /// comes to its middle with a [`spacer`](crate::spacer) at each end.
    #[track_caller]
    fn center(self) -> Element<C> {
        self.align_self(Align::Center)
    }

    /// Makes a grid's cell cover `columns` columns and `rows` rows.
    #[track_caller]
    fn span(self, columns: usize, rows: usize) -> Element<C> {
        self.into_element().modified(|m| m.span = Some((columns.max(1), rows.max(1))))
    }

    /// Sits a grid's cell at the start, the middle or the end of its cell
    /// rather than filling it. `Align::Baseline` is at the start too, with its
    /// first line of text on one line with those of the row's other cells
    /// that have it.
    #[track_caller]
    fn cell_align(self, align: Align) -> Element<C> {
        self.into_element().modified(|m| m.cell_align = Some(align))
    }

    /// Pins `over`, a small element such as a badge, to a corner or an
    /// edge of this one, without changing this one's size.
    ///
    /// For something that comes and goes, give an `Option`: `None` pins
    /// nothing. An element with an overlay is another view than the same one
    /// without, so where `.overlay` itself comes and goes this one begins
    /// anew, with its scroll position or its game:
    ///
    /// ```
    /// use dukui::prelude::*;
    ///
    /// fn page<C: 'static>(content: Element<C>, note: Option<Text>) -> Element<C> {
    ///     content.overlay(note.map(text), Anchor::Bottom)
    /// }
    /// ```
    #[track_caller]
    fn overlay(self, over: impl IntoElement<C>, anchor: Anchor) -> Element<C> {
        let children = vec![self.into_element(), over.into_element()];
        Element::new(Kind::Widget(Rc::new(OverlayKind { anchor })), children, false)
    }

    /// Moves the element from the place the layout gave it, without
    /// moving anything around it (section 11.5).
    #[track_caller]
    fn offset(self, by: Vector) -> Element<C> {
        self.into_element().modified(|m| m.offset = by)
    }

    /// Moves the element across.
    #[track_caller]
    fn offset_x(self, px: f64) -> Element<C> {
        self.into_element().modified(|m| m.offset.x = px)
    }

    /// Moves the element down.
    #[track_caller]
    fn offset_y(self, px: f64) -> Element<C> {
        self.into_element().modified(|m| m.offset.y = px)
    }

    /// Sizes the element by `factor` about its center, without changing
    /// its layout.
    #[track_caller]
    fn scale(self, factor: f64) -> Element<C> {
        self.into_element().modified(|m| m.scale = Some(factor))
    }

    /// Turns the element `degrees` clockwise about its center, without
    /// changing its layout.
    #[track_caller]
    fn rotate(self, degrees: f64) -> Element<C> {
        self.into_element().modified(|m| m.rotate = degrees)
    }

    /// The point, in the element from its top-left corner, that `.scale`,
    /// `.rotate` and `.transform` size and turn about instead of its
    /// center.
    #[track_caller]
    fn anchor_point(self, point: Point) -> Element<C> {
        self.into_element().modified(|m| m.anchor_point = Some(point))
    }

    /// Draws the element and everything in it at `fraction` of its
    /// opacity, from 0 (not drawn, though still laid out and read) to 1.
    #[track_caller]
    fn opacity(self, fraction: f64) -> Element<C> {
        self.into_element().modified(|m| m.opacity = Some(fraction.clamp(0.0, 1.0)))
    }

    /// Moves changes to the element's place among its parent's content,
    /// its size, opacity, offset, scale and rotation between one view and
    /// the next with `motion` (section 19.2). A change part-way through
    /// starts from where the element is, at the speed it moves.
    #[track_caller]
    fn animate(self, motion: Motion) -> Element<C> {
        self.into_element().modified(|m| m.motion = Some(motion))
    }

    /// Brings the element in with `transition` when it shows for the first
    /// time, after the window's first view, and takes it out with the
    /// transition's leaving one when a view no longer has it. A leaving
    /// element is drawn until its motion ends, but is gone at once from
    /// the screen reader's tree and takes no input.
    #[track_caller]
    fn transition(self, transition: Transition) -> Element<C> {
        self.into_element().modified(|m| m.transition = Some(transition))
    }

    /// Names the element in the whole window, by a key no other element of
    /// the view has as its own: where another view has it in another
    /// container, as a card on another pile, it stays the same element, with
    /// its state and the keyboard, and glides from the one place to the other
    /// above all else, with its `.animate(..)` motion or else
    /// `Motion::Medium` (section 19.6). It is its `.key(..)` as well, unless
    /// it has another.
    /// A debug build's log names two elements of a view that share one.
    ///
    /// It is followed where both views have it as an element of the same
    /// kind; one in a list's row or on a page that is kept is not.
    #[track_caller]
    fn transition_id<K: Hash + Eq + fmt::Debug + 'static>(self, key: K) -> Element<C> {
        let key = ElementKey::new(key);
        let mut element = self.into_element();
        element.node_mut().key.get_or_insert_with(|| key.clone());
        element.modified(|m| m.transition_id = Some(key))
    }

    /// Sends `command` once the element has come to rest after a view, or the
    /// person's hand, moved it: when its motion is over, or at once where
    /// there is none, as while the person reduces motion (section 19.2). The
    /// first view sends nothing.
    #[track_caller]
    fn on_settled<G: Commands>(self, command: G) -> Element<C>
    where
        C: Uses<G>,
    {
        let act = OnSettled(Act::new(Rc::new(command), C::route()));
        self.into_element().modified(|m| m.on_settled = Some(Box::new(act)))
    }

    /// Has the motions that a view starts in this element begin one after
    /// another, `interval` apart, in the order of the view: cards that are
    /// dealt, rows that arrive. All of them have begun after 300 milliseconds,
    /// however many they are, as many come closer together (section 19.2).
    /// What is on its way already waits for none and goes on at once.
    #[track_caller]
    fn stagger(self, interval: Duration) -> Element<C> {
        self.into_element().modified(|m| m.stagger = Some(interval))
    }

    /// Has the element answer `gesture`: [`pan`](crate::pan), in which the
    /// person takes it with the pointer and moves it, or
    /// [`long_press`](crate::long_press), in which a finger rests on it. It can
    /// have both, each by a `.gesture(..)` of its own.
    #[track_caller]
    fn gesture(self, gesture: impl Gesture<C>) -> Element<C> {
        gesture.give_to(self.into_element())
    }

    /// Whether the element is in the person's hand: it is drawn above all
    /// else in the window, whatever clips it where it stands, with a shadow
    /// under it, and goes with the pointer while a [`pan`](crate::pan) runs,
    /// its own or another element's, as the cards below a card do. The pan's
    /// moves build no view. `.shadow(Elevation::Flat)` leaves the shadow out,
    /// where one under all that is held does.
    ///
    /// Once the view says `false`, or the pan ends, it flies to where the
    /// view has it, with its `.animate(..)` motion or else a quick spring.
    /// Leave it in its place in the view while it is held: that is where it
    /// flies back to.
    ///
    /// In a list, a scroll or something moved, turned or faded it stays among
    /// what is around it.
    #[track_caller]
    fn lifted(self, lifted: bool) -> Element<C> {
        self.into_element().modified(|m| m.lifted = lifted)
    }

    /// Names the element as a place that something in the hand is put down
    /// on: a [`pan`](crate::pan) hears `key` while its element covers more of
    /// this one than of any other, and as it ends there. Only what the
    /// hand's element is over counts, not the pointer. Where the pan is a
    /// container's, that is the lifted element under the press. Give it to those
    /// alone that take what is held, and the others are passed over.
    #[track_caller]
    fn landing<K>(self, key: K) -> Element<C>
    where
        K: Hash + Eq + fmt::Debug + Send + Sync + 'static,
    {
        let key = ModelKey::new(key);
        self.into_element().modified(|m| m.landing = Some(key))
    }

    /// Moves, sizes and turns the element by `transform`, after its
    /// `.scale` and `.rotate`.
    #[track_caller]
    fn transform(self, transform: Transform) -> Element<C> {
        self.into_element().modified(|m| m.transform = transform)
    }

    /// Turns the element `turns` quarters clockwise (counterclockwise when
    /// negative) before it is laid out, so a portrait photo turned once is
    /// given a landscape box.
    #[track_caller]
    fn quarter_turns(self, turns: i32) -> Element<C> {
        self.into_element().modified(|m| m.quarter_turns = turns)
    }

    /// Clips the element and everything in it to `outline`, for drawing
    /// and for the pointer alike.
    #[track_caller]
    fn clip(self, outline: Outline) -> Element<C> {
        self.into_element().modified(|m| m.clip = Some(outline))
    }

    /// Draws the element on a ground of its own, following its clip: a
    /// `.ground(Ground::Pane)` for the tools beside a picture, or a
    /// `.ground(Ground::Chosen)` under the chosen one of the rows that a
    /// `choice(..).drawn(..)` has. The words on it have the color that is
    /// read there, in high contrast too.
    #[track_caller]
    fn ground(self, ground: Ground) -> Element<C> {
        self.into_element().modified(|m| m.ground = Some(ground))
    }

    /// Draws a border token around the element, following its clip.
    #[track_caller]
    fn border(self, border: Border) -> Element<C> {
        self.into_element().modified(|m| m.border = Some(border))
    }

    /// Draws the theme's shadow for `elevation` under the element,
    /// following its clip.
    #[track_caller]
    fn shadow(self, elevation: Elevation) -> Element<C> {
        self.into_element().modified(|m| m.shadow = Some(elevation))
    }

    /// Draws the element and all in it in `scheme`, whatever the person's:
    /// `.scheme(Scheme::Dark)` round what stands over a photo, a video or a
    /// night picture, whose words are light there in the light scheme too.
    /// Controls, the focus ring, glass, and the menus and popovers that open
    /// from it follow; a dialog is a window of its own and does not, and neither
    /// does what a panel of the desktop opens over the screen. In high
    /// contrast it stays high contrast. It draws no ground: that is the
    /// picture's.
    #[track_caller]
    fn scheme(self, scheme: Scheme) -> Element<C> {
        self.into_element().modified(|m| m.scheme = Some(scheme))
    }

    /// Draws the standard controls in the element at `size`.
    #[track_caller]
    fn control_size(self, size: ControlSize) -> Element<C> {
        self.into_element().modified(|m| m.control_size = Some(size))
    }

    /// Keeps the element's content left to right in a right-to-left
    /// language, for content with a direction of its own: a timeline, a
    /// chart's time axis, a map.
    #[track_caller]
    fn keep_direction(self) -> Element<C> {
        self.into_element().modified(|m| m.keep_direction = true)
    }

    /// Gives an app's own layout a value for this child, which it reads
    /// with `children.data::<T>(index)`.
    #[track_caller]
    fn layout_data<T: 'static>(self, value: T) -> Element<C> {
        let data = LayoutData(Rc::new(value));
        self.into_element().modified(|m| m.layout_data = Some(data))
    }

    /// The name the screen reader reads, when a label alone does not say
    /// enough or the element has none.
    #[track_caller]
    fn accessible_name(self, name: impl Into<Text>) -> Element<C> {
        let name = name.into();
        self.into_element().said(|m| m.accessible_name = Some(name))
    }

    /// Has the screen reader say the words the element shows when they
    /// change: after what it is saying where `politeness` is polite, at
    /// once where it is assertive, which is for errors and also says words
    /// as they first show. Words that change all the time are heard once a
    /// second at the most.
    #[track_caller]
    fn live(self, politeness: Politeness) -> Element<C> {
        self.into_element().said(|m| m.live = Some(politeness))
    }

    /// What the screen reader reads after the name.
    #[track_caller]
    fn description(self, description: impl Into<Text>) -> Element<C> {
        let description = description.into();
        self.into_element().said(|m| m.description = Some(description))
    }

    /// Shows `text` in a tooltip after the pointer rests on the element,
    /// and when the keyboard's focus reaches it; the screen reader reads it
    /// as the element's description. A control placed with a command shows
    /// the command's own tooltip, or its label and shortcut, with no call,
    /// and a meter with thresholds what its color means.
    #[track_caller]
    fn tooltip(self, text: impl Into<Text>) -> Element<C> {
        let text = text.into();
        self.into_element().modified(|m| m.tooltip = Some(text))
    }

    /// The page that says what this part of a window does, as the manual
    /// names it: `"backup(8)"`. F1 and Help in the menus open it in place of
    /// the window's own ([`Window::help`](crate::Window::help)): the page of
    /// the part with the keyboard's focus, or of the first that shows, as of
    /// the page beside a [`nav_pane`](crate::nav_pane).
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # fn page<C: 'static>() -> Element<C> {
    /// # let (title, last) = (Text::verbatim("Backups"), Text::verbatim("Today"));
    /// col![text(title), text(last)].help("backup(8)")
    /// # }
    /// ```
    #[track_caller]
    fn help(self, page: impl Into<Rc<str>>) -> Element<C> {
        let page = page.into();
        self.into_element().modified(|m| m.help = Some(page))
    }

    /// Shows a small panel anchored to the element while `open` is true,
    /// built by `content` only then, and sends `make(false)` when the
    /// person dismisses it with Escape or a press outside. `.placement`,
    /// `.arrow` and `.leaves_keyboard` come after it.
    ///
    /// A component passes its method as `|| self.content()`: an element's
    /// modifier holds no `&Self`.
    #[track_caller]
    fn popover<G: Commands>(
        self,
        open: bool,
        make: impl Fn(bool) -> G,
        content: impl FnOnce() -> Element<C>,
    ) -> Element<C>
    where
        C: Uses<G>,
    {
        let popover = crate::popover::Popover::shown(open, make, content);
        let popover = popover.map(Box::new);
        self.into_element().modified(|m| {
            // One that is closed leaves a hint of the same element.
            let hint = m.popover.take().filter(|before| before.hint.is_some());
            m.popover = popover.or(hint);
        })
    }

    /// Shows `tip` below the element, pointing at it, while `shown` is
    /// true: a hint for what the person has not found yet. The app keeps
    /// whether they have answered it. It gives way to the element's own
    /// `.popover` while that is open.
    #[track_caller]
    fn teaching_tip(self, shown: bool, tip: crate::popover::TeachingTip<C>) -> Element<C> {
        let popover = if shown { tip.popover().map(Box::new) } else { None };
        self.into_element().modified(|m| {
            if m.popover.is_none() {
                m.popover = popover;
            }
        })
    }

    /// Says which side of its element the popover before it prefers; it
    /// opens below by default.
    #[track_caller]
    fn placement(self, edge: crate::widget::Edge) -> Element<C> {
        self.into_element().modified(|m| {
            if let Some(popover) = &mut m.popover {
                popover.placement = edge;
            }
        })
    }

    /// Takes the arrow off the popover before it, or puts it back.
    #[track_caller]
    fn arrow(self, shown: bool) -> Element<C> {
        self.into_element().modified(|m| {
            if let Some(popover) = &mut m.popover {
                popover.arrow = shown;
            }
        })
    }

    /// Has the popover before it leave the keyboard where it is, for what a
    /// person reads while they go on typing, such as why a field's text
    /// will not do. Keys and presses go where they would without it, so
    /// Escape does not close it either: it shows until `open` is false.
    ///
    /// It has no arrow, and one below its element begins where that does,
    /// as a field's suggestions do. Tab goes from the element into it and
    /// on to what is next in the window, and Escape in it dismisses it.
    #[track_caller]
    fn leaves_keyboard(self) -> Element<C> {
        self.into_element().modified(|m| {
            if let Some(popover) = &mut m.popover {
                popover.grab = false;
                popover.arrow = false;
            }
        })
    }

    /// Draws the edge of the popover before it in `color`, as
    /// `Token::Warn` for one that says what is wrong.
    #[track_caller]
    fn popover_edge(self, color: crate::style::Token) -> Element<C> {
        self.into_element().modified(|m| {
            if let Some(popover) = &mut m.popover {
                popover.edge = color;
            }
        })
    }

    /// Shows a card the person can move into when the pointer rests on the
    /// element for the hover card's delay, and from Show Details in the
    /// element's context menu. It is never the only way to what it holds.
    ///
    /// A component passes its method as `|| self.content()`.
    #[track_caller]
    fn hover_card(self, content: impl FnOnce() -> Element<C>) -> Element<C> {
        let card = crate::popover::HoverCard::new(content().node);
        self.into_element().modified(|m| m.hover_card = Some(card))
    }

    /// Has the element's ground go on from the window's frame over it: in
    /// the window color, and plain when the person reduces transparency. One
    /// that begins at the window's top and is as wide as the window, as a
    /// header under the title bar, lies on the frame itself where the window
    /// server draws it: the bar, the header and the window's sides are one
    /// piece (section 7.2).
    #[track_caller]
    fn extend_glass(self) -> Element<C> {
        self.into_element().modified(|m| m.glass = true)
    }

    /// The window's title; without one, the app's name. A window modifier:
    /// it may be anywhere in the window's tree, and of several the one
    /// nearest the keyboard focus on the focus path wins, else the one
    /// nearest the window's root (section 7.3).
    #[track_caller]
    fn window_title(self, title: impl Into<Option<Text>>) -> Element<C> {
        let title = title.into();
        self.into_element().modified(|m| m.window_title = Some(title))
    }

    /// Shows the unsaved-changes dot on the close button and in the taskbar
    /// while `edited` is true. A window modifier: the window shows unsaved
    /// changes if any element of its tree says so (section 7.3).
    #[track_caller]
    fn edited(self, edited: bool) -> Element<C> {
        self.into_element().modified(|m| m.edited = Some(edited))
    }

    /// Makes whether the window fills its screen the app's state: `value`
    /// says whether it does, and when the person asks for a change DukUI
    /// sends `make(new)`, as `.expanded(value, make)` does for a tree. A
    /// window modifier, as `.window_title` is (sections 7.3 and 7.8).
    #[track_caller]
    fn full_screen<G: Commands>(self, value: bool, make: impl Fn(bool) -> G) -> Element<C>
    where
        C: Uses<G>,
    {
        let toggle = Act::new(Rc::new(make(!value)), C::route());
        let full_screen = FullScreen { full: value, toggle };
        self.into_element().modified(|m| m.full_screen = Some(Box::new(full_screen)))
    }

    /// Draws `content` in the window's own region of the title bar, such as
    /// tabs or a search box, or in a strip under the title bar when the
    /// person has turned shared title bars off or the content is higher than
    /// the bar, as at a large text size. The room no control of it takes
    /// is the title bar still: a drag there moves the window, a double click
    /// maximizes it and the secondary button opens the window's menu. A window
    /// modifier, as `.window_title` is (section 7.3).
    #[track_caller]
    fn title_bar(self, content: impl IntoElement<C>) -> Element<C> {
        let title_bar = TitleBar(content.into_element().node);
        self.into_element().modified(|m| m.title_bar = Some(title_bar))
    }

    /// Shows a fraction from 0 to 1 as a bar on the window's taskbar button
    /// and its preview; `None` shows none. A fraction outside 0 to 1 is
    /// taken to the nearer end, and one that is not a number to `None`. A
    /// window modifier, as `.window_title` is (section 7.3).
    #[track_caller]
    fn taskbar_progress(self, fraction: Option<f64>) -> Element<C> {
        let fraction =
            fraction.filter(|fraction| !fraction.is_nan()).map(|fraction| fraction.clamp(0.0, 1.0));
        self.into_element().modified(|m| m.taskbar_progress = Some(fraction))
    }

    /// Where the panel of the desktop's that shows this lies on its screen,
    /// in place of where it opened. One of a width of its own that lies at
    /// the top or the bottom, or at neither, is as high as its view where
    /// its height is 0. A window modifier, as `.window_title` is (section
    /// 7.3).
    #[cfg(any(test, feature = "shell"))]
    #[track_caller]
    fn panel_place(self, place: PanelPlace) -> Element<C> {
        self.into_element().modified(|m| m.panel_place = Some(place))
    }

    /// How the panel of the desktop's that shows this is: how much of the
    /// blur there is behind it, and whether it slides away while nobody
    /// needs it. A window modifier, as `.window_title` is (section 7.3).
    #[cfg(any(test, feature = "shell"))]
    #[track_caller]
    fn panel_manner(self, manner: PanelManner) -> Element<C> {
        self.into_element().modified(|m| m.panel_manner = Some(manner))
    }

    /// Has the window's notes, which `cx.offer_undo` and `cx.show_note`
    /// show, stand over the middle of this element's foot in place of the
    /// window's, where they would cover what an app always shows there.
    #[track_caller]
    fn holds_notes(self) -> Element<C> {
        self.into_element().modified(|m| m.holds_notes = true)
    }

    /// Draws no focus ring around the element, which shows by itself that
    /// it has the keyboard: one at the edge of the screen, where the ring
    /// would be cut off, a search field whose keys choose among what it
    /// found, or a field in a bar no higher than itself, whose own border
    /// says it.
    #[track_caller]
    fn own_focus_ring(self) -> Element<C> {
        self.into_element().modified(|m| m.own_ring = true)
    }

    /// Draws the element as a placeholder while `loading` is true, as Mail
    /// or a store page shows its layout before its data: its text becomes
    /// soft bars of the text's line height and width, and its other
    /// leaves soft blocks of their size, in the theme's placeholder color,
    /// so the window keeps its shape as the data arrive. The bars pulse
    /// slowly, and hold still while the person reduces motion. The screen
    /// reader finds
    /// one node, "Loading", marked busy, and the element's controls cannot
    /// be focused or pressed until it loads. Build the element from sample
    /// values of the right length (`Note::sample()`).
    #[track_caller]
    fn placeholder_while(self, loading: bool) -> Element<C> {
        self.into_element().wrapped_in(crate::controls::placeholder::kind(loading))
    }

    /// Reads a group whose parts mean one thing together as one node, its
    /// parts' names joined.
    #[track_caller]
    fn read_as_one(self) -> Element<C> {
        self.into_element().modified(|m| m.read_as_one = true)
    }

    /// Gives the element the keyboard's focus when its window, dialog or
    /// popover opens, in place of the first control (section 16.1).
    #[track_caller]
    fn initial_focus(self) -> Element<C> {
        self.into_element().modified(|m| m.initial_focus = true)
    }

    /// Makes the element a heading of `level`, from 1, for long pages.
    #[track_caller]
    fn heading_level(self, level: u8) -> Element<C> {
        self.into_element().said(|m| m.heading_level = Some(level.max(1)))
    }

    /// Keeps the element on one page where its view is printed
    /// ([`print::View`](crate::print::View)): a signature with its line, or
    /// a total with its label. One that is higher than a page is cut all the
    /// same. In a window it changes nothing.
    #[track_caller]
    fn keep_together(self) -> Element<C> {
        self.into_element().modified(|m| m.keep_together = true)
    }

    /// Sets the element in by `Space::Indent` in a form, as a dependent
    /// option is set in under the one it depends on.
    #[track_caller]
    fn indent(self) -> Element<C> {
        self.into_element().modified(|m| m.indent = true)
    }

    /// Marks a row or a list item with a color from the person's data, a
    /// [`NamedColor`](crate::style::NamedColor) or any color, drawn as a
    /// bar along its start edge.
    #[track_caller]
    fn marker(self, color: impl Into<DataColor>) -> Element<C> {
        let color = color.into();
        self.into_element().modified(|m| m.marker = Some(color))
    }

    /// Shows a count at the end of the element, as Mail's folders show how
    /// many messages are unread: `row![icon, text(&folder.name)]
    /// .badge(folder.unread)`. A count of 0 shows nothing. The screen
    /// reader reads it after the name of the list row the element is in,
    /// as "3 unread" (section 13.1); `.badge_label` gives other words.
    #[track_caller]
    fn badge(self, count: u32) -> Element<C> {
        controls::badge::counted(self.into_element(), count)
    }

    /// Says in `label` what the count of the `.badge` before it counts,
    /// for the screen reader to read in place of "unread": "2 waiting".
    /// The badge still shows the count.
    #[track_caller]
    fn badge_label(self, label: impl Into<Text>) -> Element<C> {
        controls::badge::labeled(self.into_element(), label.into())
    }

    /// Opens a menu as this element's context menu: with the pointer's
    /// secondary button, the Menu key or Shift+F10 (section 16.6). `menu`
    /// is a method of the component that builds it from the state at that
    /// moment, or a [`Menu`](crate::menu::Menu) the view built; one with no
    /// entries opens nothing, and the press opens the menu around it.
    ///
    /// The method of an element that draws several things takes the place of
    /// the press as well, `fn menu(&self, press: Option<Point>)`: from the
    /// element's corner, and `None` when a key asks, for what the keyboard
    /// is on, or when the reader asks on the whole element. When it asks on
    /// a part of a canvas, that is the middle of the part.
    #[track_caller]
    fn context_menu<M>(self, menu: impl controls::menu::IntoMenuSource<C, M>) -> Element<C> {
        controls::menu::context_menu_of(self.into_element(), &menu.into_source())
    }

    /// Lets the person drag the element (section 16.4): `method`, a
    /// method of the component, gives what the drag carries when it
    /// starts, after a press on the element moves 4 logical pixels.
    #[track_caller]
    fn drag<T, F>(self, method: F) -> Element<C>
    where
        T: crate::Component<Command = C>,
        F: Fn(&T) -> crate::drag::DragData + 'static,
    {
        crate::drag::drag(self.into_element(), method)
    }

    /// Starts the element's drag only once the press has moved more to a
    /// side than up or down, so that a drag up or down reaches the element
    /// itself.
    #[track_caller]
    fn drag_sideways(self) -> Element<C> {
        let across = Some(crate::layout::Axis::Across);
        crate::drag::dragging(self.into_element(), |dragging| dragging.only = across)
    }

    /// As [`IntoElement::drag_sideways`], for a drag that has moved more up
    /// or down than to a side.
    #[track_caller]
    fn drag_up_or_down(self) -> Element<C> {
        let down = Some(crate::layout::Axis::Down);
        crate::drag::dragging(self.into_element(), |dragging| dragging.only = down)
    }

    /// Takes drops of `kinds`: a drop that lands on the element sends
    /// `make` with the data, served once, after the drop.
    #[track_caller]
    fn drop<G, F>(self, kinds: &[crate::drag::DataKind], make: F) -> Element<C>
    where
        G: Commands,
        C: Uses<G>,
        F: Fn(crate::drag::DropData) -> G + 'static,
    {
        crate::drag::drop_target(self.into_element(), kinds, make)
    }

    /// Outlines nothing while a drop would go to the element: for a ground
    /// that fills its window, where the outline would say nothing.
    #[track_caller]
    fn drop_unmarked(self) -> Element<C> {
        crate::drag::dragging(self.into_element(), |dragging| dragging.unmarked = true)
    }

    /// The operations a drop on the element supports; all three when not
    /// given.
    #[track_caller]
    fn operations(self, operations: &[crate::drag::DropOperation]) -> Element<C> {
        crate::drag::operations(self.into_element(), operations)
    }

    /// Asks `method`, a method of the component, while a drag is over the
    /// element: it sees the kinds offered, the place, the proposed
    /// operation and the modifiers, never the data, and answers with the
    /// operation to perform there, or `None` for "not here".
    #[track_caller]
    fn accepts<T, F>(self, method: F) -> Element<C>
    where
        T: crate::Component<Command = C>,
        F: Fn(&T, &crate::drag::DropOffer) -> Option<crate::drag::DropOperation> + 'static,
    {
        crate::drag::accepts(self.into_element(), method)
    }

    /// Draws `method`'s element at the pointer in place of the element
    /// while it is dragged, at 80 percent opacity: `method` is a method of
    /// the component, called when the drag starts.
    #[track_caller]
    fn drag_preview<T, F>(self, method: F) -> Element<C>
    where
        T: crate::Component<Command = C>,
        F: Fn(&T) -> Element<C> + 'static,
    {
        crate::drag::preview(self.into_element(), method)
    }

    /// Lets the secondary button drag the element as well: what it drops
    /// [asks](crate::drag::DropData::asks) the person what to do, so the
    /// target opens a menu with "Copy here" and "Move here". The menu that a
    /// press of that button opens waits for the button to come up. It comes
    /// with `.drag`.
    #[track_caller]
    fn drag_with_secondary(self) -> Element<C> {
        crate::drag::with_secondary(self.into_element())
    }

    /// Says `method`'s words under what is dragged while a drop on the
    /// element would land, as "Move to Receipts": a method of the
    /// component, given the offer with the operation the drop would
    /// perform.
    #[track_caller]
    fn drop_words<T, F>(self, method: F) -> Element<C>
    where
        T: crate::Component<Command = C>,
        F: Fn(&T, &crate::drag::DropOffer) -> crate::Text + 'static,
    {
        crate::drag::drop_words(self.into_element(), method)
    }

    /// Sends `make`'s command when a drag rests over the element for the
    /// system's spring time (600 ms, longer where the person's
    /// accessibility settings lengthen timeouts), as a folder row or a tab
    /// opens under a drag: a rest that ends sends nothing, and the command
    /// is sent once for a rest.
    #[track_caller]
    fn spring_loaded<G, F>(self, make: F) -> Element<C>
    where
        G: Commands,
        C: Uses<G>,
        F: Fn() -> G + 'static,
    {
        crate::drag::spring_loaded(self.into_element(), make)
    }

    /// Has `.spring_loaded` go by drags alone that carry one of `kinds`, as
    /// a button that opens under files stays as it is while buttons are put
    /// in another order.
    #[track_caller]
    fn springs_for(self, kinds: &[crate::drag::DataKind]) -> Element<C> {
        crate::drag::springs_for(self.into_element(), kinds)
    }

    /// Asks for an icon in a color from the person's data, a
    /// [`NamedColor`](crate::style::NamedColor) or any color, such as a
    /// calendar's. The whole symbol is drawn in it, moved in lightness as
    /// far as 3:1 contrast with its ground needs. On an element with icons
    /// in it, such as a button, it colors them all.
    #[track_caller]
    fn tint(self, color: impl Into<DataColor>) -> Element<C> {
        let color = color.into();
        self.into_element().modified(|m| m.tint = Some(color))
    }
}

impl<C> IntoElement<C> for Element<C> {
    fn into_element(self) -> Element<C> {
        self
    }
}

/// `None` shows nothing and takes no room, a stack's spacing included, and
/// the elements beside it keep their state as it comes and goes.
impl<C, E: IntoElement<C>> IntoElement<C> for Option<E> {
    fn into_element(self) -> Element<C> {
        self.map_or_else(Element::empty, E::into_element)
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
    use crate::layout::Layers;
    use crate::widget::{AnyWidget, BuildCx};

    pub(crate) struct Boxed {
        pub(crate) name: &'static str,
    }

    impl ElementKind for Boxed {
        fn name(&self) -> &'static str {
            self.name
        }

        fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
            Box::new(Layers)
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

        fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
            Box::new(Layers)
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
