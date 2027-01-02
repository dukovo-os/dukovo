// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drag and drop (section 16.4 of the design): what a drag carries
//! ([`DragData`]), what a target learns while the drag is over it
//! ([`DropOffer`]), what it is given once the drop lands ([`DropData`]),
//! and the operation performed ([`DropOperation`]).
//!
//! An element offers a drag with `.drag(Self::method)` and takes drops
//! with `.drop(kinds, make)`; the window host runs the session between
//! them (`host/drag.rs`). The rule the session keeps: before the drop a
//! target learns only the kinds offered, the place, the operation and the
//! modifiers held, never the data; the data is served once, after the
//! drop, to the one element it landed on, and a value of the app's own
//! ([`DragData::own`]) never leaves the process. When a drop goes to the
//! wrong place or carries the wrong data, compare what the target's
//! `.accepts` method was offered with what it answered, and read
//! `drag_outcome` in a test; the log names a place read as the wrong type
//! and a drop whose data could not be made.

pub(crate) mod caption;
mod stack;

use std::any::Any;
use std::cell::RefCell;
use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

pub use stack::drag_stack;

use dukui_platform::{DropEffect, Offer};

use crate::clipboard::ClipboardData;
pub use crate::clipboard::{DataKind, OwnKind};
use crate::collection::Place;
use crate::command::{AnyCommand, Route};
use crate::element::{Act, Element, Node};
use crate::file::service::Service;
use crate::key::ElementKey;
use crate::layout::{Axis, Point, Rect};
use crate::{CommandArg, Commands, Component, FileRef, Text, Uses};

/// What a drop does with what is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropOperation {
    /// The target makes a copy; the source keeps its own.
    Copy,
    /// The target takes it; the source removes its own once told.
    Move,
    /// The target makes a link to it.
    Link,
}

impl DropOperation {
    /// Every operation, in the order a drop without modifiers prefers.
    pub(crate) const ALL: [DropOperation; 3] =
        [DropOperation::Move, DropOperation::Copy, DropOperation::Link];

    /// The operation as the window server has it.
    pub(crate) fn effect(self) -> DropEffect {
        match self {
            DropOperation::Copy => DropEffect::Copy,
            DropOperation::Move => DropEffect::Move,
            DropOperation::Link => DropEffect::Link,
        }
    }

    /// What the window server says that a drop does.
    pub(crate) fn of(effect: DropEffect) -> DropOperation {
        match effect {
            DropEffect::Copy => DropOperation::Copy,
            DropEffect::Move => DropOperation::Move,
            DropEffect::Link => DropOperation::Link,
        }
    }
}

/// A value of the app's own that a drag carries.
type OwnValue = Arc<dyn Any + Send + Sync>;

/// Bytes a drag offers that a task makes only once a drop takes them.
type LaterTask = Box<dyn FnOnce(&Wanted) -> io::Result<ClipboardData> + Send>;

/// What a drop takes of the data that is made for it.
pub(crate) struct Wanted {
    pub(crate) kinds: Vec<DataKind>,
    /// Whether the person let files be changed too, by holding Alt.
    pub(crate) change: bool,
}

/// Tells the program that the drag came from how it ended.
type Teller = Box<dyn FnOnce(Option<DropOperation>)>;

/// The command `on_done` makes for the source.
type DoneMaker = Box<dyn FnOnce(Option<DropOperation>) -> Box<dyn AnyCommand>>;
/// The command `on_dropped_outside` makes for the source.
type OutsideMaker = Box<dyn FnOnce() -> Box<dyn AnyCommand>>;

/// What a drag carries, as the source's `.drag` method gives it when the
/// drag starts: the data in each kind a target can pick from, the
/// operations the source allows, and what to tell it afterwards. A
/// target sees none of it before the drop.
pub struct DragData {
    shared: Option<ClipboardData>,
    own: Vec<(DataKind, OwnValue)>,
    later: Option<(Vec<DataKind>, LaterTask)>,
    operations: Vec<DropOperation>,
    count: Option<usize>,
    on_done: Option<DoneMaker>,
    on_outside: Option<OutsideMaker>,
    /// What another program that the drag came from is told.
    tell: Option<Teller>,
}

impl DragData {
    fn of(shared: Option<ClipboardData>) -> DragData {
        DragData {
            shared,
            own: Vec::new(),
            later: None,
            operations: DropOperation::ALL.to_vec(),
            count: None,
            on_done: None,
            on_outside: None,
            tell: None,
        }
    }

    /// What another program drags: `kinds`, which `read` reads once they
    /// were dropped, with the `operations` that it allows. It hears how the
    /// drag ended through `tell`.
    pub(crate) fn brought(
        (kinds, operations): (Vec<DataKind>, Vec<DropOperation>),
        read: impl FnOnce(&Wanted) -> io::Result<ClipboardData> + Send + 'static,
        tell: impl FnOnce(Option<DropOperation>) + 'static,
    ) -> DragData {
        let mut data = DragData::of(None);
        data.later = Some((kinds, Box::new(read)));
        data.operations = operations;
        data.tell = Some(Box::new(tell));
        data
    }

    /// What a web page lets the person drag out of it, whose engine `tell`
    /// tells how it ended. The app's pages take it whatever it holds.
    pub(crate) fn from_page(
        data: Option<ClipboardData>,
        operations: &[DropOperation],
        tell: impl FnOnce(Option<DropOperation>) + 'static,
    ) -> DragData {
        let mut data = DragData::of(data).operations(operations);
        data.own.push((DataKind::of_page(), Arc::new(())));
        data.tell = Some(Box::new(tell));
        data
    }

    /// Nothing that a target takes: rows on their way to another place in
    /// their own list.
    pub(crate) fn in_order() -> DragData {
        DragData::of(None).operations(&[DropOperation::Move])
    }

    /// Nothing: a press that would carry it never becomes a drag. A
    /// `.drag` method gives it for a press on a part that is not to be
    /// dragged, as the empty ground of something that has things on it.
    #[must_use]
    pub fn nothing() -> DragData {
        DragData::of(None)
    }

    /// Plain text.
    #[must_use]
    pub fn text(text: impl Into<String>) -> DragData {
        DragData::of(Some(ClipboardData::text(text)))
    }

    /// Marked-up text as `html`, with `plain` for a target that takes no
    /// HTML.
    #[must_use]
    pub fn rich(html: impl Into<String>, plain: impl Into<String>) -> DragData {
        DragData::of(Some(ClipboardData::rich(html, plain)))
    }

    /// A picture, as the bytes of a PNG file.
    #[must_use]
    pub fn image(png: impl Into<Vec<u8>>) -> DragData {
        DragData::of(Some(ClipboardData::image(png)))
    }

    /// Files, ones the app was given or its own by [`FileRef::at`]; the
    /// count the preview and the reader give is how many there are.
    #[must_use]
    pub fn files(files: impl IntoIterator<Item = impl Into<FileRef>>) -> DragData {
        let files: Vec<FileRef> = files.into_iter().map(Into::into).collect();
        let count = files.len();
        DragData::of(Some(ClipboardData::files(files))).count(count)
    }

    /// Marks files as being on the computer's main disk, all of them, so
    /// that a target in another program can say beforehand whether a drop
    /// moves them: [`DropOffer::kinds`] has [`DataKind::MainDisk`] then.
    #[must_use]
    pub fn on_main_disk(self) -> DragData {
        self.and(DragData::of(Some(ClipboardData::mark(DataKind::MainDisk))))
    }

    /// A value of the app's own, any [`CommandArg`], such as the keys of
    /// the messages dragged: a target lists `DataKind::own::<T>()` among
    /// its kinds and reads it with [`DropData::own`]. It never leaves the
    /// app's process.
    #[must_use]
    pub fn own<T: CommandArg + Sync>(value: T) -> DragData {
        let mut data = DragData::of(None);
        data.own.push((DataKind::own::<T>(), Arc::new(value)));
        data
    }

    /// Offers `kinds` whose bytes `task` makes on the blocking pool only
    /// once a target takes one of them, as a file that must be downloaded
    /// or exported first: a drag that is canceled makes nothing. An error
    /// fails the drop, which the reader and the log say. Another app is not
    /// offered them.
    #[must_use]
    pub fn later(
        kinds: &[DataKind],
        task: impl FnOnce() -> io::Result<ClipboardData> + Send + 'static,
    ) -> DragData {
        let mut data = DragData::of(None);
        data.later = Some((kinds.to_vec(), Box::new(move |_: &Wanted| task())));
        data
    }

    /// This and the kinds of `other`, offered together: a target is given
    /// the ones it takes. The operations allowed are those both allow.
    /// One drag has one `later` task and one `on_done`: where both give
    /// one, this one's is kept, and the log names the one left out.
    #[must_use]
    pub fn and(mut self, other: DragData) -> DragData {
        self.shared = match (self.shared, other.shared) {
            (Some(one), Some(more)) => Some(one.and(more)),
            (one, more) => one.or(more),
        };
        self.own.extend(other.own);
        if self.later.is_some() && other.later.is_some() {
            crate::log::bug(format_args!("a drag joins two `later` tasks; the second is left out"));
        }
        if self.on_done.is_some() && other.on_done.is_some() {
            crate::log::bug(format_args!("a drag joins two `on_done`s; the second is left out"));
        }
        self.later = self.later.or(other.later);
        self.operations.retain(|operation| other.operations.contains(operation));
        self.count = self.count.or(other.count);
        self.on_done = self.on_done.or(other.on_done);
        self.on_outside = self.on_outside.or(other.on_outside);
        self.tell = self.tell.or(other.tell);
        self
    }

    /// The operations the source allows; all three when not given.
    #[must_use]
    pub fn operations(mut self, operations: &[DropOperation]) -> DragData {
        self.operations = operations.to_vec();
        self
    }

    /// How many things are dragged, which the preview's badge shows and
    /// the reader says ("Dragging 3 items").
    #[must_use]
    pub fn count(mut self, count: usize) -> DragData {
        self.count = Some(count);
        self
    }

    /// Sends the source the command `make` builds when the drag ends: with
    /// the operation the target performed, or `None` when nothing was
    /// dropped, so a move removes its originals once, and only once, they
    /// have arrived. Files dropped on another app always end as a copy:
    /// what moves them there took them away itself. `C` is the source
    /// component's command.
    #[must_use]
    pub fn on_done<C: Commands>(
        mut self,
        make: impl FnOnce(Option<DropOperation>) -> C + 'static,
    ) -> DragData {
        self.on_done = Some(Box::new(move |operation| Box::new(make(operation))));
        self
    }

    /// Sends the source the command `make` builds, after that of
    /// [`DragData::on_done`], when the person lets go of the drag off the
    /// app's windows and nothing there takes it, as a tab is let go to have
    /// a window of its own. A drag given up with Escape, or let go on a
    /// window of the app's that does not take it, sends none. `C` is the
    /// source component's command.
    #[must_use]
    pub fn on_dropped_outside<C: Commands>(
        mut self,
        make: impl FnOnce() -> C + 'static,
    ) -> DragData {
        self.on_outside = Some(Box::new(move || Box::new(make())));
        self
    }

    /// The command of [`DragData::on_dropped_outside`]; taken, so it is sent
    /// once.
    pub(crate) fn take_outside(&mut self) -> Option<Box<dyn AnyCommand>> {
        self.on_outside.take().map(|make| make())
    }

    /// What other programs can read of it, files through `service` too if
    /// there is one: neither the app's own values nor what is made later.
    pub(crate) fn offer(&self, service: Option<&Arc<Service>>) -> Offer {
        self.shared.as_ref().map_or_default(|shared| shared.offer_through(service, true))
    }

    /// The kinds offered, in the order given.
    pub(crate) fn kinds(&self) -> Vec<DataKind> {
        let mut kinds = self.shared.as_ref().map_or_default(ClipboardData::kinds);
        kinds.extend(self.own.iter().map(|(kind, _)| *kind));
        if let Some((later, _)) = &self.later {
            kinds.extend(
                later.iter().filter(|kind| !kinds.contains(kind)).copied().collect::<Vec<_>>(),
            );
        }
        kinds
    }

    pub(crate) fn allowed(&self) -> &[DropOperation] {
        &self.operations
    }

    /// This with `count` things dragged, unless the source said how many.
    pub(crate) fn counted_unless_given(mut self, count: usize) -> DragData {
        self.count.get_or_insert(count);
        self
    }

    pub(crate) fn how_many(&self) -> usize {
        self.count.unwrap_or(1)
    }

    /// A drag that holds only this one's `on_done`, taken from it: what is
    /// left to tell the source once its data was served.
    pub(crate) fn take_done_alone(&mut self) -> DragData {
        let (on_done, tell) = (self.on_done.take(), self.tell.take());
        DragData { on_done, tell, ..DragData::of(None) }
    }

    /// The command the source is sent when the drag ends with `operation`;
    /// taken, so it is sent once. Another program is told of it here.
    pub(crate) fn take_done(
        &mut self,
        operation: Option<DropOperation>,
    ) -> Option<Box<dyn AnyCommand>> {
        if let Some(tell) = self.tell.take() {
            tell(operation);
        }
        self.on_done.take().map(|make| make(operation))
    }

    /// Whether a target that takes `kinds` needs the `later` task run
    /// first: one of the kinds is not held now, and the task makes it.
    pub(crate) fn needs_later(&self, kinds: &[DataKind]) -> bool {
        let held = |kind: &DataKind| {
            self.shared.as_ref().is_some_and(|shared| shared.has(*kind))
                || self.own.iter().any(|(own, _)| own == kind)
        };
        let Some((later, _)) = &self.later else { return false };
        kinds.iter().any(|kind| !held(kind) && later.contains(kind))
    }

    /// The task that makes the `later` kinds; taken, so it runs once.
    pub(crate) fn take_later(&mut self) -> Option<LaterTask> {
        self.later.take().map(|(_, task)| task)
    }

    /// The data of the kinds `wanted` takes, for the one target a drop
    /// landed on: what the source holds now, or what its `later` task
    /// made.
    pub(crate) fn serve(
        self,
        wanted: &[DataKind],
        made: Option<ClipboardData>,
        landed: Landed,
    ) -> DropData {
        let shared = match (self.shared, made) {
            (Some(held), Some(made)) => Some(held.and(made)),
            (held, made) => held.or(made),
        };
        let kinds: Vec<DataKind> = wanted
            .iter()
            .filter(|kind| {
                shared.as_ref().is_some_and(|shared| shared.has(**kind))
                    || self.own.iter().any(|(own, _)| own == *kind)
            })
            .copied()
            .collect();
        let own = self.own.into_iter().filter(|(kind, _)| kinds.contains(kind)).collect();
        let shared = shared
            .map(|shared| shared.only(&kinds))
            .filter(|shared| kinds.iter().any(|kind| shared.has(*kind)));
        DropData {
            kinds,
            place: landed.place,
            operation: landed.operation,
            point: landed.point,
            in_window: landed.in_window,
            asks: landed.asks,
            shared,
            own,
        }
    }
}

/// A drag that a widget begins by itself, where only what it shows knows what
/// the person drags.
#[derive(Clone, Debug)]
pub(crate) struct Begun {
    /// What is dragged, which the window takes once.
    pub(crate) data: Rc<RefCell<Option<DragData>>>,
    /// What shows at the pointer.
    pub(crate) picture: Option<Rc<Node>>,
    /// Where in that the pointer is.
    pub(crate) grab: Point,
}

impl PartialEq for Begun {
    fn eq(&self, other: &Begun) -> bool {
        Rc::ptr_eq(&self.data, &other.data)
    }
}

impl fmt::Debug for DragData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragData")
            .field("kinds", &self.kinds())
            .field("operations", &self.operations)
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

/// Where a drop landed, as the session found it.
pub(crate) struct Landed {
    pub(crate) place: PlaceAny,
    pub(crate) operation: DropOperation,
    pub(crate) point: Point,
    /// The same point, from the window's corner.
    pub(crate) in_window: Point,
    /// Whether the person is to be asked what the drop does.
    pub(crate) asks: bool,
}

/// A place in a target with its type hidden: a list's `Place<K, S>`, as
/// its `Keys` are, with the name of its type, or none for the whole of an
/// element, which reads as `Place::End`.
#[derive(Clone, Default)]
pub(crate) struct PlaceAny(Option<(Arc<dyn Any + Send + Sync>, &'static str)>);

impl PlaceAny {
    /// The place `place` of a list, table, tree or grid list.
    pub(crate) fn of<K: Send + Sync + 'static, S: Send + Sync + 'static>(
        place: Place<K, S>,
    ) -> PlaceAny {
        PlaceAny(Some((Arc::new(place), std::any::type_name::<Place<K, S>>())))
    }

    /// The place as a `Place<K, S>`: `Place::End` for the whole of an
    /// element, and for a place of other types, which is the app's bug
    /// and is logged as one. A place of a list without sections reads as
    /// one of any `S`, for an app that shows its list with sections at one
    /// time and without them at another.
    fn get<K: Clone + 'static, S: Clone + 'static>(&self) -> Place<K, S> {
        let Some((place, held)) = &self.0 else { return Place::End };
        if let Some(place) = place.downcast_ref::<Place<K, S>>() {
            return place.clone();
        }
        if let Some(place) = place.downcast_ref::<Place<K>>() {
            return match place {
                Place::Before(key) => Place::Before(key.clone()),
                Place::On(key) => Place::On(key.clone()),
                Place::EndOf(()) | Place::End => Place::End,
            };
        }
        crate::log::bug(format_args!(
            "a drop's place is a {held}, but it was read as a {}",
            std::any::type_name::<Place<K, S>>()
        ));
        Place::End
    }
}

impl PartialEq for PlaceAny {
    fn eq(&self, other: &PlaceAny) -> bool {
        match (&self.0, &other.0) {
            (Some((one, _)), Some((other, _))) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        }
    }
}

impl fmt::Debug for PlaceAny {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() { "PlaceAny(..)" } else { "PlaceAny(End)" })
    }
}

/// What a widget says of the place under the pointer while a drag is
/// over it (`AnyWidget::drop_place`): the place a drop would go, the
/// rectangle highlighted for it, and the item a rest there opens, as a
/// folder's row does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DropPlace {
    /// Where a drop there goes.
    pub(crate) place: PlaceAny,
    /// What is highlighted, from the corner of the widget's content.
    pub(crate) highlight: Rect,
    /// The item a rest there opens, if it opens one.
    pub(crate) spring: Option<ElementKey>,
    /// The path below the widget of the row or the cell that a drop there
    /// goes onto, where it goes onto one that shows.
    pub(crate) onto: Option<Vec<usize>>,
    /// For a place on a row: the place between rows that the same point
    /// goes to, and its highlight, when the target refuses a drop onto
    /// the row, as a file list refuses one onto a file.
    pub(crate) between: Option<(PlaceAny, Rect)>,
}

/// What a drop between the rows of the list they were dragged from does
/// (`AnyWidget::reorder_place`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum OwnDrop {
    /// Puts them at this line, from the corner of the widget's content.
    At(Rect),
    /// Leaves them where they are.
    Same,
}

/// What a target is told while a drag is over it, asked through its
/// `.accepts` method: never the data.
#[derive(Clone, Debug, PartialEq)]
pub struct DropOffer {
    pub(crate) kinds: Vec<DataKind>,
    pub(crate) place: PlaceAny,
    pub(crate) proposed: DropOperation,
    pub(crate) modifiers: dukui_platform::Modifiers,
    pub(crate) asks: bool,
    /// The point under the pointer, from the corner of the target's content.
    pub(crate) point: Point,
    /// What the source allows.
    pub(crate) allowed: Vec<DropOperation>,
}

impl DropOffer {
    /// The kinds the drag offers.
    #[must_use]
    pub fn kinds(&self) -> &[DataKind] {
        &self.kinds
    }

    /// Where a drop would go: in a list a row's place, on an element
    /// `Place::End`.
    #[must_use]
    pub fn place<K: Clone + 'static, S: Clone + 'static>(&self) -> Place<K, S> {
        self.place.get()
    }

    /// The operation the platform's rules propose, from the modifiers
    /// held and what source and target allow.
    #[must_use]
    pub fn proposed(&self) -> DropOperation {
        self.proposed
    }

    /// The modifiers held.
    #[must_use]
    pub fn modifiers(&self) -> dukui_platform::Modifiers {
        self.modifiers
    }

    /// Whether the person is to be asked what the drop does, as
    /// [`DropData::asks`] says of it.
    #[must_use]
    pub fn asks(&self) -> bool {
        self.asks
    }
}

/// What a target's `make` is given once a drop lands on it: the kinds it
/// takes that the drag held, the place, the operation performed, the
/// point, and the data itself, served once.
#[derive(Clone)]
pub struct DropData {
    kinds: Vec<DataKind>,
    place: PlaceAny,
    operation: DropOperation,
    point: Point,
    in_window: Point,
    asks: bool,
    shared: Option<ClipboardData>,
    own: Vec<(DataKind, OwnValue)>,
}

impl DropData {
    /// The kinds it holds.
    #[must_use]
    pub fn kinds(&self) -> &[DataKind] {
        &self.kinds
    }

    /// Where it was dropped: in a list a row's place, on an element
    /// `Place::End`.
    #[must_use]
    pub fn place<K: Clone + 'static, S: Clone + 'static>(&self) -> Place<K, S> {
        self.place.get()
    }

    /// The operation performed.
    #[must_use]
    pub fn operation(&self) -> DropOperation {
        self.operation
    }

    /// Where it was dropped, in logical pixels from the corner of the
    /// element's content (inside its padding and border).
    #[must_use]
    pub fn point(&self) -> Point {
        self.point
    }

    /// Where in the window it was dropped.
    pub(crate) fn in_window(&self) -> Point {
        self.in_window
    }

    /// Whether the person is to be asked what the drop does: they dragged
    /// with the secondary button (`.drag_with_secondary`), so the target
    /// opens a menu there, with [`Cx::show_drop_menu`](crate::Cx::show_drop_menu),
    /// that has what it can do, as "Copy here" and "Move here", and does
    /// what is chosen. The operation is then the one a drag with the primary button would have done.
    #[must_use]
    pub fn asks(&self) -> bool {
        self.asks
    }

    /// The plain text, if it holds some.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.shared.as_ref()?.as_text()
    }

    /// The marked-up text, as HTML, if it holds some.
    #[must_use]
    pub fn rich(&self) -> Option<&str> {
        self.shared.as_ref()?.as_rich()
    }

    /// The bytes of the PNG, if it holds a picture.
    #[must_use]
    pub fn image(&self) -> Option<&[u8]> {
        self.shared.as_ref()?.as_image()
    }

    /// The files, if it holds files, as [`ClipboardData::as_files`] gives
    /// them: making them reads nothing, since a drop is handled on the UI
    /// thread.
    #[must_use]
    pub fn files(&self) -> Option<Vec<FileRef>> {
        self.shared.as_ref()?.as_files()
    }

    /// The app's own value of type `T`, if it holds one.
    #[must_use]
    pub fn own<T: CommandArg + Sync>(&self) -> Option<T> {
        let kind = DataKind::own::<T>();
        let (_, value) = self.own.iter().find(|(own, _)| *own == kind)?;
        value.downcast_ref::<T>().cloned()
    }
}

/// Two are equal when they hold the same data; an own value is the same
/// only as the one value.
impl PartialEq for DropData {
    fn eq(&self, other: &DropData) -> bool {
        self.kinds == other.kinds
            && self.place == other.place
            && self.operation == other.operation
            && self.point == other.point
            && self.shared == other.shared
            && self.own.len() == other.own.len()
            && self
                .own
                .iter()
                .zip(&other.own)
                .all(|(one, two)| one.0 == two.0 && Arc::ptr_eq(&one.1, &two.1))
    }
}

/// What it prints leaves out the bytes.
impl fmt::Debug for DropData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DropData")
            .field("kinds", &self.kinds)
            .field("operation", &self.operation)
            .field("point", &self.point)
            .finish_non_exhaustive()
    }
}

/// A component's method that gives what a drag from its element carries,
/// with the component's type hidden.
pub(crate) trait DragSource {
    fn owner_type(&self) -> &'static str;

    /// What `owner`'s method gives, for the rows `keys` a widget's
    /// `drag_keys` named, if any. The outer none is another type of
    /// owner; the inner none is a press that carries nothing, as a press
    /// on a list's section header does, which never becomes a drag.
    fn build(&self, owner: &dyn Any, keys: Option<&dyn Any>) -> Option<Option<DragData>>;
}

/// A component's `.drag_preview` method, with its type hidden.
pub(crate) trait PreviewSource {
    /// The element `owner`'s method draws in place of the dragged one, or
    /// of the rows `keys` a widget's `drag_keys` named; none when `owner`
    /// is another type.
    fn build(&self, owner: &dyn Any, keys: Option<&dyn Any>) -> Option<Rc<Node>>;
}

/// A component's `.drop_words` method, with its type hidden.
pub(crate) trait WordsSource {
    fn owner_type(&self) -> &'static str;

    /// What `owner`'s method says of the drop `offer` describes; none when
    /// `owner` is another type.
    fn words(&self, owner: &dyn Any, offer: &DropOffer) -> Option<Text>;
}

/// A component's `.accepts` method, with its type hidden.
pub(crate) trait AcceptSource {
    fn owner_type(&self) -> &'static str;

    /// What `owner`'s method answers for `offer`: the operation, or none
    /// for "not here". The outer none is another type of owner.
    fn accepts(&self, owner: &dyn Any, offer: &DropOffer) -> Option<Option<DropOperation>>;

    /// The drag that it was asked of last left the target, or ended with
    /// nothing dropped there.
    fn left(&self) {}
}

/// A method `F` of the component `T`.
struct Method<T, F> {
    method: F,
    owner: PhantomData<fn(&T)>,
}

impl<T, F> Method<T, F> {
    fn new(method: F) -> Method<T, F> {
        Method { method, owner: PhantomData }
    }
}

impl<T: Component, F: Fn(&T) -> DragData + 'static> DragSource for Method<T, F> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, _keys: Option<&dyn Any>) -> Option<Option<DragData>> {
        owner.downcast_ref::<T>().map(|owner| Some((self.method)(owner)))
    }
}

impl<T: Component, F: Fn(&T) -> Element<T::Command> + 'static> PreviewSource for Method<T, F> {
    fn build(&self, owner: &dyn Any, _keys: Option<&dyn Any>) -> Option<Rc<Node>> {
        owner.downcast_ref::<T>().map(|owner| Rc::clone(&(self.method)(owner).node))
    }
}

impl<T: Component, F: Fn(&T, &DropOffer) -> Text + 'static> WordsSource for Method<T, F> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn words(&self, owner: &dyn Any, offer: &DropOffer) -> Option<Text> {
        owner.downcast_ref::<T>().map(|owner| (self.method)(owner, offer))
    }
}

impl<T: Component, F: Fn(&T, &DropOffer) -> Option<DropOperation> + 'static> AcceptSource
    for Method<T, F>
{
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn accepts(&self, owner: &dyn Any, offer: &DropOffer) -> Option<Option<DropOperation>> {
        owner.downcast_ref::<T>().map(|owner| (self.method)(owner, offer))
    }
}

/// The command a drop target's `make` builds.
type DropMaker = Rc<dyn Fn(DropData) -> Rc<dyn AnyCommand>>;

/// What an element takes as a drop target.
#[derive(Clone)]
pub(crate) struct DropSpec {
    pub(crate) kinds: Vec<DataKind>,
    make: DropMaker,
    route: Route,
}

impl DropSpec {
    /// A target that is told itself of a drop of `kinds`, by the command of
    /// its own that `make` builds (`controls::own`).
    pub(crate) fn own<G: Commands>(
        kinds: &[DataKind],
        make: impl Fn(DropData) -> G + 'static,
    ) -> DropSpec {
        let make: DropMaker = Rc::new(move |data| Rc::new(make(data)));
        DropSpec { kinds: kinds.to_vec(), make, route: Route::Shower }
    }

    /// The command its `make` builds for `data`, sent from the element.
    pub(crate) fn act(&self, data: DropData) -> Act {
        Act::new((self.make)(data), self.route)
    }
}

/// What a press of the secondary button may begin a drag of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Secondary {
    /// Nothing.
    #[default]
    Nothing,
    /// The row under it: beside the rows the press does what it does
    /// elsewhere.
    Row,
    /// The element, wherever it is pressed.
    Whole,
}

/// An element's drag and drop modifiers.
#[derive(Clone, Default)]
pub(crate) struct Dragging {
    pub(crate) source: Option<Rc<dyn DragSource>>,
    /// What a drag of a collection's rows carries where the collection
    /// lets the person put them in another order: nothing, where it has no
    /// `source` that says more.
    pub(crate) reorder: Option<Rc<dyn DragSource>>,
    /// What the secondary button drags as well, for a drop that asks.
    pub(crate) secondary: Secondary,
    pub(crate) drop: Option<DropSpec>,
    /// The operations the target supports; all three when not given.
    pub(crate) operations: Option<Vec<DropOperation>>,
    pub(crate) accepts: Option<Rc<dyn AcceptSource>>,
    /// What is drawn at the pointer in place of the dragged element.
    pub(crate) preview: Option<Rc<dyn PreviewSource>>,
    /// What a rest of the pointer over the element sends while a drag is
    /// over it.
    pub(crate) spring: Option<SpringSpec>,
    /// The kinds of data that `spring` is for; any if there are none.
    pub(crate) springs_for: Vec<DataKind>,
    /// What is said under what is dragged of a drop here.
    pub(crate) words: Option<Rc<dyn WordsSource>>,
    /// The way that a press has to move more along than along the other for
    /// the drag to start, if it is not to start along both.
    pub(crate) only: Option<Axis>,
    /// Whether nothing is outlined while a drop would go to the element.
    pub(crate) unmarked: bool,
}

/// The command `.spring_loaded`'s `make` builds.
type SpringMaker = Rc<dyn Fn() -> Rc<dyn AnyCommand>>;

/// What an element does when a drag rests over it.
#[derive(Clone)]
pub(crate) struct SpringSpec {
    make: SpringMaker,
    route: Route,
}

impl SpringSpec {
    /// The command its `make` builds, sent from the element.
    pub(crate) fn act(&self) -> Act {
        Act::new((self.make)(), self.route)
    }
}

impl Dragging {
    /// What the element supports as a target.
    pub(crate) fn supports(&self) -> &[DropOperation] {
        self.operations.as_deref().unwrap_or(&DropOperation::ALL)
    }
}

/// Two are the same when they have the same parts and kinds: their
/// methods do not change what is laid out, painted or described, and the
/// host reads them from the view it shows, so a view that makes them anew
/// does not lay the element out again.
impl PartialEq for Dragging {
    fn eq(&self, other: &Dragging) -> bool {
        self.source.is_some() == other.source.is_some()
            && self.reorder.is_some() == other.reorder.is_some()
            && self.secondary == other.secondary
            && self.drop.as_ref().map(|spec| &spec.kinds)
                == other.drop.as_ref().map(|spec| &spec.kinds)
            && self.operations == other.operations
            && self.accepts.is_some() == other.accepts.is_some()
            && self.preview.is_some() == other.preview.is_some()
            && self.spring.is_some() == other.spring.is_some()
            && self.springs_for == other.springs_for
            && self.words.is_some() == other.words.is_some()
    }
}

impl fmt::Debug for Dragging {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dragging")
            .field("source", &self.source.is_some())
            .field("drop", &self.drop.as_ref().map(|spec| &spec.kinds))
            .field("operations", &self.operations)
            .finish_non_exhaustive()
    }
}

/// `element` with `change` made to its drag and drop modifiers.
pub(crate) fn dragging<C>(element: Element<C>, change: impl FnOnce(&mut Dragging)) -> Element<C> {
    element.modified(|modifiers| {
        let mut dragging = modifiers.drag.as_deref().cloned().unwrap_or_default();
        change(&mut dragging);
        modifiers.drag = Some(Rc::new(dragging));
    })
}

/// `.drag(method)`.
pub(crate) fn drag<C, T, F>(element: Element<C>, method: F) -> Element<C>
where
    T: Component<Command = C>,
    F: Fn(&T) -> DragData + 'static,
{
    let source = Method::<T, F>::new(method);
    dragging(element, |dragging| dragging.source = Some(Rc::new(source)))
}

/// `.drop(kinds, make)`.
pub(crate) fn drop_target<C, G>(
    element: Element<C>,
    kinds: &[DataKind],
    make: impl Fn(DropData) -> G + 'static,
) -> Element<C>
where
    G: Commands,
    C: Uses<G>,
{
    let spec = drop_spec::<C, G>(kinds, make);
    dragging(element, |dragging| dragging.drop = Some(spec))
}

/// `.operations(..)` on an element.
pub(crate) fn operations<C>(element: Element<C>, operations: &[DropOperation]) -> Element<C> {
    dragging(element, |dragging| dragging.operations = Some(operations.to_vec()))
}

/// `.accepts(method)`.
pub(crate) fn accepts<C, T, F>(element: Element<C>, method: F) -> Element<C>
where
    T: Component<Command = C>,
    F: Fn(&T, &DropOffer) -> Option<DropOperation> + 'static,
{
    let source = accept_source(method);
    dragging(element, |dragging| dragging.accepts = Some(source))
}

/// `method`, an `.accepts` method of the component `T`, with its type
/// hidden, for an element or a collection.
pub(crate) fn accept_source<T, F>(method: F) -> Rc<dyn AcceptSource>
where
    T: Component,
    F: Fn(&T, &DropOffer) -> Option<DropOperation> + 'static,
{
    Rc::new(Method::<T, F>::new(method))
}

/// `.drag_preview(method)`.
pub(crate) fn preview<C, T, F>(element: Element<C>, method: F) -> Element<C>
where
    T: Component<Command = C>,
    F: Fn(&T) -> Element<C> + 'static,
{
    let source = Method::<T, F>::new(method);
    dragging(element, |dragging| dragging.preview = Some(Rc::new(source)))
}

/// `.drop_words(method)`.
pub(crate) fn drop_words<C, T, F>(element: Element<C>, method: F) -> Element<C>
where
    T: Component<Command = C>,
    F: Fn(&T, &DropOffer) -> Text + 'static,
{
    dragging(element, |dragging| dragging.words = Some(words_source(method)))
}

/// `method`, a `.drop_words` method of the component `T`, with its type
/// hidden, for an element or a collection.
pub(crate) fn words_source<T, F>(method: F) -> Rc<dyn WordsSource>
where
    T: Component,
    F: Fn(&T, &DropOffer) -> Text + 'static,
{
    Rc::new(Method::<T, F>::new(method))
}

/// `.spring_loaded(make)`.
pub(crate) fn spring_loaded<C, G>(element: Element<C>, make: impl Fn() -> G + 'static) -> Element<C>
where
    G: Commands,
    C: Uses<G>,
{
    let make: SpringMaker = Rc::new(move || Rc::new(make()));
    let spec = SpringSpec { make, route: C::route() };
    dragging(element, |dragging| dragging.spring = Some(spec))
}

/// `.springs_for(kinds)`.
pub(crate) fn springs_for<C>(element: Element<C>, kinds: &[DataKind]) -> Element<C> {
    dragging(element, |dragging| dragging.springs_for = kinds.to_vec())
}

/// `.drag_with_secondary()`.
pub(crate) fn with_secondary<C>(element: Element<C>) -> Element<C> {
    dragging(element, |dragging| dragging.secondary = Secondary::Whole)
}

/// `element` as `.spring_loaded` makes it, for a control that has its
/// command made: a drag that rests on it sends `act`.
pub(crate) fn springs<C>(element: Element<C>, act: &Act) -> Element<C> {
    let command = Rc::clone(&act.command);
    let spec = SpringSpec { make: Rc::new(move || Rc::clone(&command)), route: act.route };
    dragging(element, |dragging| dragging.spring = Some(spec))
}

/// What `kinds`, `make` and the route of `C` make as a drop target, for a
/// collection that keeps its drop options until it is an element.
pub(crate) fn drop_spec<C, G>(
    kinds: &[DataKind],
    make: impl Fn(DropData) -> G + 'static,
) -> DropSpec
where
    G: Commands,
    C: Uses<G>,
{
    let make: DropMaker = Rc::new(move |data| Rc::new(make(data)));
    DropSpec { kinds: kinds.to_vec(), make, route: C::route() }
}

#[cfg(test)]
mod tests;
