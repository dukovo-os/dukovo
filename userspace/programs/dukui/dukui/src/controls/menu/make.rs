// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The values a view builds menus from (section 20.1 of the design): the
//! entries `item`, `check_item`, `radio_items`, `separator`, `submenu`
//! and `submenu!`, the `Menu` and `MenuBar` that hold them, the menu
//! macros that take `Option`s of entries, and the standard menus.

use std::marker::PhantomData;
use std::rc::Rc;

use super::spec::{Check, Group, Method, Spec};
use crate::arg::Choices;
use crate::command::{Commands, Uses};
use crate::element::{Act, MadeAt};
use crate::image::Image;
use crate::standard::Standard;
use crate::{Component, Text};

/// Entries as the menu macros collect them: opaque to an app.
#[doc(hidden)]
#[derive(Default)]
pub struct Specs(pub(crate) Vec<Spec>);

impl Specs {
    /// Adds `more` after the entries held.
    pub fn extend(&mut self, more: Specs) {
        self.0.extend(more.0);
    }
}

/// Entries of a menu, built by `item`, `check_item`, `radio_items`,
/// `separator` and `submenu`, for a component whose commands are `C`.
pub struct Entry<C> {
    pub(crate) specs: Vec<Spec>,
    _commands: PhantomData<fn() -> C>,
}

impl<C> Entry<C> {
    pub(crate) fn of(specs: Vec<Spec>) -> Entry<C> {
        Entry { specs, _commands: PhantomData }
    }

    /// The same submenu with the icon `name` of the system's set before its
    /// label. An item has its command's icon.
    #[must_use]
    pub fn icon(mut self, name: &'static str) -> Entry<C> {
        for spec in &mut self.specs {
            if let Spec::Submenu { icon, .. } | Spec::Lazy { icon, .. } = spec {
                *icon = Some(name);
            }
        }
        self
    }

    /// The same item with `image` before its label, in place of its
    /// command's icon: for what is not in the system's set, such as an
    /// app's own icon. A check item or a radio item keeps its mark, and a
    /// command bar shows the command's own icon.
    #[must_use]
    pub fn picture(mut self, image: &Image) -> Entry<C> {
        for spec in &mut self.specs {
            if let Spec::Command { check: check @ Check::None, .. } = spec {
                *check = Check::Picture(image.clone());
            }
        }
        self
    }
}

/// What a menu macro takes as an entry: an [`Entry`], or an `Option` of
/// one, whose `None` leaves the entry out.
pub trait IntoEntries<C> {
    /// The entries.
    fn into_entries(self) -> Specs;
}

impl<C> IntoEntries<C> for Entry<C> {
    fn into_entries(self) -> Specs {
        Specs(self.specs)
    }
}

impl<C, E: IntoEntries<C>> IntoEntries<C> for Option<E> {
    fn into_entries(self) -> Specs {
        self.map_or_else(Specs::default, E::into_entries)
    }
}

impl<C, E: IntoEntries<C>> IntoEntries<C> for Vec<E> {
    fn into_entries(self) -> Specs {
        Specs(self.into_iter().flat_map(|entry| entry.into_entries().0).collect())
    }
}

/// What a menu macro pushes its entries into: it ties the entries to the
/// component's commands `C`, which the entries alone do not name.
#[doc(hidden)]
pub struct Collector<C> {
    specs: Vec<Spec>,
    _commands: PhantomData<fn() -> C>,
}

impl<C> Collector<C> {
    fn new() -> Collector<C> {
        Collector { specs: Vec::new(), _commands: PhantomData }
    }

    /// Adds `entry`, which may be an `Option`.
    pub fn push(&mut self, entry: impl IntoEntries<C>) {
        self.specs.extend(entry.into_entries().0);
    }
}

/// A menu: its title, when it has one, and its entries. A context menu
/// has no title.
pub struct Menu<C> {
    pub(crate) title: Option<Text>,
    pub(crate) specs: Vec<Spec>,
    _commands: PhantomData<fn() -> C>,
}

/// A context menu, built as a menu is (section 16.6).
pub type ContextMenu<C> = Menu<C>;

impl<C> Menu<C> {
    /// A menu titled `title` of the entries `fill` pushes, as `menu!`
    /// makes it.
    #[doc(hidden)]
    pub fn titled(title: impl Into<Text>, fill: impl FnOnce(&mut Collector<C>)) -> Menu<C> {
        let mut entries = Collector::new();
        fill(&mut entries);
        Menu { title: Some(title.into()), specs: entries.specs, _commands: PhantomData }
    }

    /// A menu with no title, as `context_menu!` makes it.
    #[doc(hidden)]
    pub fn untitled(fill: impl FnOnce(&mut Collector<C>)) -> Menu<C> {
        let mut entries = Collector::new();
        fill(&mut entries);
        Menu { title: None, specs: entries.specs, _commands: PhantomData }
    }

    /// A standard menu, as `menu::file!` and the rest make it, with the
    /// entries `fill` pushes after the standard ones.
    #[doc(hidden)]
    pub fn standard(group: StandardMenu, fill: impl FnOnce(&mut Collector<C>)) -> Menu<C> {
        let mut entries = Collector::new();
        fill(&mut entries);
        let spec = Spec::Group { group: group.group(), extra: entries.specs };
        Menu { title: Some(group.group().title()), specs: vec![spec], _commands: PhantomData }
    }
}

/// The standard menus, by name, for the `menu::file!` macros.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum StandardMenu {
    /// `menu::file!`.
    File,
    /// `menu::edit!`.
    Edit,
    /// `menu::view!`.
    View,
    /// `menu::format!`.
    Format,
    /// `menu::window!`.
    Window,
    /// `menu::help!`.
    Help,
}

impl StandardMenu {
    pub(crate) fn group(self) -> Group {
        match self {
            StandardMenu::File => Group::File,
            StandardMenu::Edit => Group::Edit,
            StandardMenu::View => Group::View,
            StandardMenu::Format => Group::Format,
            StandardMenu::Window => Group::Window,
            StandardMenu::Help => Group::Help,
        }
    }
}

/// The menus of a window's menu bar, as `menu_bar!` makes it.
pub struct MenuBar<C> {
    pub(crate) menus: Vec<Menu<C>>,
    /// Where the app's code made it.
    pub(super) made: MadeAt,
}

impl<C> MenuBar<C> {
    /// The bar of `menus`.
    #[doc(hidden)]
    #[track_caller]
    pub fn of(menus: Vec<Menu<C>>) -> MenuBar<C> {
        MenuBar { menus, made: MadeAt::here() }
    }
}

/// What `item` takes as a command: one of the component's commands, or
/// a standard one, which goes to the nearest offer (section 9.8). `M`
/// tells the two apart and is never named.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a menu item of `{C}`",
    note = "the group of the command must be one the component's commands `uses`"
)]
pub trait MenuCommand<C, M> {
    /// The entry.
    #[doc(hidden)]
    fn into_spec(self) -> Specs;
}

/// Marks a command of the component's own groups.
#[doc(hidden)]
pub struct OwnCommand;

/// Marks a standard command.
#[doc(hidden)]
pub struct StandardCommand;

impl<C: Uses<G>, G: Commands> MenuCommand<C, OwnCommand> for G {
    fn into_spec(self) -> Specs {
        Specs(vec![Spec::Command {
            act: Act::new(Rc::new(self), C::route()),
            label: None,
            check: Check::None,
            state: None,
        }])
    }
}

impl<C> MenuCommand<C, StandardCommand> for Standard {
    fn into_spec(self) -> Specs {
        Specs(vec![Spec::Standard { standard: self, state: None, label: None }])
    }
}

/// An item that sends `command`, with the label, icon and shortcut the
/// command has. A standard command goes to the nearest offer.
pub fn item<C, G, M>(command: G) -> Entry<C>
where
    G: MenuCommand<C, M>,
{
    Entry::of(command.into_spec().0)
}

/// An item with a check mark for a `bool`: `make` gives the command that
/// sets the value the item does not show now. The command's label is the
/// item's.
pub fn check_item<C, G>(value: bool, make: impl Fn(bool) -> G) -> Entry<C>
where
    C: Uses<G>,
    G: Commands,
{
    let act = Act::new(Rc::new(make(!value)), C::route());
    Entry::of(vec![Spec::Command { act, label: None, check: Check::Mark(value), state: None }])
}

/// An item for each choice of the enum `V`, with a dot by the one that is
/// `value`: `make` gives the command that sets a choice. The choices' own
/// labels are the items'.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the design passes the value, as `check_item` does"
)]
pub fn radio_items<C, G, V>(value: V, make: impl Fn(V) -> G) -> Entry<C>
where
    C: Uses<G>,
    G: Commands,
    V: Choices + PartialEq,
{
    let specs = V::all()
        .iter()
        .map(|choice| Spec::Command {
            act: Act::new(Rc::new(make(choice.clone())), C::route()),
            label: Some(choice.label()),
            check: Check::Radio(*choice == value),
            state: None,
        })
        .collect();
    Entry::of(specs)
}

/// An item with a dot while it is the one of several that is `chosen`, for
/// choices that are no enum's, as [`radio_items`]' are.
pub fn radio_item<C, G>(chosen: bool, command: G) -> Entry<C>
where
    C: Uses<G>,
    G: Commands,
{
    let act = Act::new(Rc::new(command), C::route());
    Entry::of(vec![Spec::Command { act, label: None, check: Check::Radio(chosen), state: None }])
}

/// The commands a person uses most, as a row of their icons over the full
/// width of the menu, with a line under it: the first entry of a menu. Each
/// has its label and its keys as its tooltip, and Left and Right go along
/// the row. A command without an icon has no place in it.
pub fn icon_row<C, G>(commands: impl IntoIterator<Item = G>) -> Entry<C>
where
    C: Uses<G>,
    G: Commands,
{
    let tile = |command: G| Spec::Command {
        act: Act::new(Rc::new(command), C::route()),
        label: None,
        check: Check::Tile,
        state: None,
    };
    Entry::of(commands.into_iter().map(tile).collect())
}

/// A line between groups of items.
#[must_use]
pub fn separator<C>() -> Entry<C> {
    Entry::of(vec![Spec::Separator])
}

/// A submenu built when it opens: DukUI calls `method` of the component
/// then, and again while it stays open if the component's view is built
/// again.
pub fn submenu<C, T, M>(label: impl Into<Text>, method: M) -> Entry<C>
where
    T: Component<Command = C>,
    M: Fn(&T) -> Menu<C> + 'static,
{
    let source = Method { method: move |owner: &T| method(owner).specs, _owner: PhantomData };
    Entry::of(vec![Spec::Lazy { label: label.into(), icon: None, source: Rc::new(source) }])
}

/// A submenu built with the menu it is in, as `submenu![label, ..]` makes
/// it.
#[doc(hidden)]
pub fn submenu_of<C>(label: impl Into<Text>, fill: impl FnOnce(&mut Collector<C>)) -> Entry<C> {
    let mut entries = Collector::new();
    fill(&mut entries);
    let items = Rc::new(entries.specs);
    Entry::of(vec![Spec::Submenu { label: label.into(), icon: None, items }])
}

/// A menu: its title, then its entries, each an item, a separator, a
/// submenu or an `Option` of one.
#[macro_export]
macro_rules! menu {
    ($title:expr $(, $entry:expr)* $(,)?) => {
        $crate::menu::Menu::titled($title, |entries| { $(entries.push($entry);)* })
    };
}

/// A context menu: the same entries as a menu, with no title.
#[macro_export]
macro_rules! context_menu {
    ($($entry:expr),* $(,)?) => {
        $crate::menu::Menu::untitled(|entries| {
            // Of a menu with no entries, too.
            let _ = &entries;
            $(entries.push($entry);)*
        })
    };
}

/// A menu bar of menus, each made by `menu!` or a standard menu.
#[macro_export]
macro_rules! menu_bar {
    ($($menu:expr),* $(,)?) => {
        $crate::menu::MenuBar::of(::std::vec![$($menu),*])
    };
}

/// A submenu built with its menu: its label, then its entries.
#[macro_export]
macro_rules! submenu {
    ($label:expr $(, $entry:expr)* $(,)?) => {
        $crate::menu::submenu_of($label, |entries| { $(entries.push($entry);)* })
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __standard_menu {
    ($which:ident; $($entry:expr),*) => {
        $crate::menu::Menu::standard($crate::menu::StandardMenu::$which, |entries| {
            // A standard menu with no entries of its own is written `menu::view![]`.
            let _ = &entries;
            $(entries.push($entry);)*
        })
    };
}

/// The File menu: the File group's commands the window handles, then the
/// entries given.
#[macro_export]
macro_rules! __menu_file {
    ($($entry:expr),* $(,)?) => { $crate::__standard_menu!(File; $($entry),*) };
}

/// The Edit menu.
#[macro_export]
macro_rules! __menu_edit {
    ($($entry:expr),* $(,)?) => { $crate::__standard_menu!(Edit; $($entry),*) };
}

/// The View menu.
#[macro_export]
macro_rules! __menu_view {
    ($($entry:expr),* $(,)?) => { $crate::__standard_menu!(View; $($entry),*) };
}

/// The Format menu.
#[macro_export]
macro_rules! __menu_format {
    ($($entry:expr),* $(,)?) => { $crate::__standard_menu!(Format; $($entry),*) };
}

/// The Window menu.
#[macro_export]
macro_rules! __menu_window {
    ($($entry:expr),* $(,)?) => { $crate::__standard_menu!(Window; $($entry),*) };
}

/// The Help menu.
#[macro_export]
macro_rules! __menu_help {
    ($($entry:expr),* $(,)?) => { $crate::__standard_menu!(Help; $($entry),*) };
}
