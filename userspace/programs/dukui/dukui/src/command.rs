// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Commands: the named, typed verbs that are the only way an app's state
//! changes (sections 9.1, 9.3 and 9.4 of the design, ADR 1022).
//!
//! A command group is an enum that `#[derive(Commands)]` makes a
//! [`Commands`]: each variant's ID, and what its attributes say of it, as
//! [`Attributes`]. The runtime reads those to check a command before it
//! runs: whether `command_state` is asked again (not for an internal
//! command, which only a control asks about), what a client's chain may
//! reach (`uses`), and what a reply must be (`returns`). [`Uses`] lets a
//! component's views hold a model's commands, and [`ModelCommands`] names
//! the model a group belongs to, so `impl Model` does not compile for a
//! group that does not say so.
//!
//! [`CommandState`] is a command's answer to "can it run now", which
//! every surface asks and shows alike.

use std::any::{Any, TypeId};
use std::fmt;
use std::marker::PhantomData;
use std::ops::{Bound, RangeBounds, RangeInclusive};
use std::rc::Rc;

use serde::{Deserializer, Serializer, de, ser};

use crate::Text;
use crate::actions::{Node, Treed};
use crate::encoding::{Out, Value};
use crate::folder::{TypeRef, Types};
use crate::recording::kept::{self, Unfit, Unkept};

/// A group of commands: an enum whose variants are a component's or a
/// model's verbs. `#[derive(Commands)]` writes it, with `Clone`, `Debug`
/// and `PartialEq`, since controls hold commands and DukUI compares them
/// between views.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a command group",
    note = "derive it on the enum of commands: `#[derive(Commands)]`"
)]
pub trait Commands: Clone + fmt::Debug + PartialEq + Send + 'static {
    /// This command's ID: the group's prefix and the variant's name in
    /// kebab case (`note.set-pinned`), unless `#[command(id = ..)]` fixes
    /// it. Scripts, clients, the log and the commands folder name it so.
    fn id(&self) -> &'static str;

    /// What this command's attributes say of it.
    fn attributes(&self) -> Attributes;

    /// The command's Fluent message with its English entry and the
    /// arguments that read as text, which the translations format as the
    /// command's label and attributes. `#[derive(Commands)]` writes it;
    /// a command with no message answers none.
    fn message(&self) -> Option<Text> {
        None
    }

    /// Whether the value it carries lies within its `#[command(range =
    /// ..)]`, and no number it carries is NaN, which equals nothing: the
    /// runtime refuses it otherwise, from every sender, a screen reader and
    /// a client as well as a control. An internal command may carry NaN.
    /// `#[derive(Commands)]` writes it.
    #[doc(hidden)]
    fn in_range(&self) -> bool {
        true
    }

    /// The bounds of the value it carries, as its `#[command(range = ..)]`
    /// gives them: what a slider spans when the view names no range. An
    /// end the range leaves out is the last value inside it, and an open
    /// end of an integer is the least or the greatest the type holds; an
    /// open end of a float is infinite, which no slider spans.
    /// `#[derive(Commands)]` writes it for a group with a range.
    #[doc(hidden)]
    fn value_range(&self) -> Option<RangeInclusive<f64>> {
        None
    }

    /// Hands the command's arguments to `to`, as the record of their names
    /// (section 27.5 of the design). An internal command never leaves the
    /// app, so it has none to give. `#[derive(Commands)]` writes it.
    #[doc(hidden)]
    fn write_args<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let _ = to;
        no_args(self)
    }

    /// The command `id` of this group, with the arguments that `from`
    /// holds, or none, before anything is read, when the group has no such
    /// command or keeps it internal. `#[derive(Commands)]` writes it.
    #[doc(hidden)]
    fn read_args<'de, D: Deserializer<'de>>(id: &str, from: D) -> Option<Result<Self, D::Error>>
    where
        Self: Sized,
    {
        let _ = (id, from);
        None
    }

    /// The command as a recording keeps it: what it carries, which
    /// [`Commands::read_down`] makes the command of again. The arguments of
    /// one that is not internal; `#[derive(Commands)]` writes it for the
    /// others in a debug build.
    ///
    /// # Errors
    ///
    /// When a field is of a type that no recording can hold.
    #[doc(hidden)]
    fn write_down(&self) -> Result<serde_json::Value, Unkept> {
        kept::by_arguments(self)
    }

    /// The command `id` of this group of what [`Commands::write_down`]
    /// gave.
    ///
    /// # Errors
    ///
    /// When the group has no such command, or it carries something else now.
    #[doc(hidden)]
    fn read_down(id: &str, kept: &serde_json::Value) -> Result<Self, Unfit>
    where
        Self: Sized,
    {
        kept::from_arguments(id, kept)
    }

    /// Whether this command carries anything in a field, which may be what
    /// the chain that sends it met. `#[derive(Commands)]` writes it; a group
    /// that does not say is taken to carry something.
    #[doc(hidden)]
    fn has_args(&self) -> bool {
        true
    }

    /// Whether this command and `other` are one variant with a value
    /// field and differ in nothing but that value, so that undo merges
    /// their steps while the person keeps editing (section 9.10).
    /// `#[derive(Commands)]` writes it.
    #[doc(hidden)]
    fn same_but_value(&self, other: &Self) -> bool {
        let _ = other;
        false
    }

    /// What the command's value reads as, when it is one of an enum's
    /// choices that the label does not say: the palette reads the command
    /// with it, or its commands of other choices would read the same.
    /// `#[derive(Commands)]` writes it.
    #[doc(hidden)]
    fn choice(&self) -> Option<Text> {
        None
    }

    /// The group's commands that take nothing but one of the values a query
    /// of their owner lists (`#[arg(choices = ..)]`), which the command
    /// palette offers with no control to hold them. `#[derive(Commands)]`
    /// writes it.
    #[doc(hidden)]
    fn asked() -> Vec<Asked>
    where
        Self: Sized,
    {
        Vec::new()
    }

    /// The group's commands a key reaches with no control or offer to take
    /// their arguments from (section 9.9): each one without arguments
    /// that has keys, and each `bind`, whole when it fixes every field and
    /// otherwise as a change of the value of the nearest offer of its
    /// command. `#[derive(Commands)]` writes it.
    #[doc(hidden)]
    fn keyed() -> Vec<Keyed<Self>>
    where
        Self: Sized,
    {
        Vec::new()
    }
}

/// The commands of a component that has none, such as one that only shows
/// others beside one another. There is no such command, so nothing sends one.
///
/// ```
/// use dukui::NoCommands;
/// use dukui::prelude::*;
///
/// struct Hint;
///
/// impl Component for Hint {
///     type Command = NoCommands;
///
///     fn view(&self) -> Element<NoCommands> {
///         text(Text::verbatim("Nothing here yet")).into_element()
///     }
///
///     fn run(&mut self, command: NoCommands, _: &mut Cx<Hint>) {
///         match command {}
///     }
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoCommands {}

impl Commands for NoCommands {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

/// A command whose one field a query of its owner lists, as
/// [`Commands::asked`] gives it.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Asked {
    /// The command's ID.
    pub id: &'static str,
    /// The field's name.
    pub arg: &'static str,
    /// The query's name, the part of its ID after the prefix.
    pub query: String,
    /// The field's type, as the commands folder has it.
    pub kind: fn(&mut Types) -> TypeRef,
}

/// [`Asked`] with the group's type hidden.
pub(crate) struct ErasedAsked {
    pub(crate) asked: Asked,
    pub(crate) read: Called,
}

/// Reads a command of one group by its ID and a client's arguments.
pub(crate) type Called =
    fn(&str, &dukui_actions_protocol::Arguments) -> Option<Result<Box<dyn AnyCommand>, String>>;

/// What [`Commands::asked`] gives for the group `C`.
pub(crate) fn erased_asked<C: Commands>() -> Vec<ErasedAsked> {
    C::asked().into_iter().map(|asked| ErasedAsked { asked, read: read_called::<C> }).collect()
}

/// A command a key reaches, as [`Commands::keyed`] gives it.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct Keyed<C> {
    /// Its keys, as `#[command(shortcut = ..)]` or `bind` writes them; a
    /// standard command's come from the desktop style's keymap and are
    /// left empty here.
    pub keys: &'static [&'static str],
    /// The command it makes.
    pub make: KeyedMake<C>,
}

/// How a [`Keyed`] command is made.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub enum KeyedMake<C> {
    /// This command, as it is.
    Whole(C),
    /// The nearest offer of the command `id`, with its value field
    /// changed by `rebind` (`bind` on a variant with other fields).
    Rebind {
        /// The command whose offer it changes.
        id: &'static str,
        /// Gives the offer the bound value.
        rebind: fn(C) -> C,
    },
}

/// Lets a component's views show the commands of the group `G`, which run
/// where `G` runs: `#[commands(uses(NoteCommand))]` on a window's
/// commands lets its controls offer the notes model's, and
/// `#[commands(uses(WindowCommand))]` on a part's those of the window that
/// holds it. It adds no variant, so the component's `run` never sees a `G`.
/// Every group uses itself.
#[diagnostic::on_unimplemented(
    message = "the views of `{Self}` cannot hold commands of `{G}`",
    note = "add `uses({G})` to the group's `#[commands(..)]`"
)]
pub trait Uses<G: Commands>: Commands {
    /// Where a `G` held in a view of `Self` goes: `Route::Own` for a
    /// group's own commands, `Route::model::<G>()` for a model's and
    /// `Route::holder::<G>()` for a component's.
    #[doc(hidden)]
    fn route() -> Route;
}

impl<C: Commands> Uses<C> for C {
    fn route() -> Route {
        Route::Own
    }
}

/// Lets the views of a test's group written by hand show the standard
/// commands, as `#[derive(Commands)]` does for every other.
#[cfg(test)]
macro_rules! shows_standard {
    ($group:ty) => {
        impl crate::command::Uses<crate::Standard> for $group {
            fn route() -> crate::command::Route {
                crate::command::Route::Standard
            }
        }
    };
}

#[cfg(test)]
pub(crate) use shows_standard;

/// Where a command held in a view goes when it is sent.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// To the component whose view holds it.
    Own,
    /// To a model of this type: the app's one, or else the one named by
    /// the nearest `.model(&handle)` around it (section 8.8).
    Model {
        /// The model's type.
        model: TypeId,
        /// The model's type's name, for a debug build's message.
        name: &'static str,
    },
    /// To the root component of the window, which has this group: what DukUI
    /// shows in the view of a part of its own.
    Window {
        /// The group's type.
        group: TypeId,
    },
    /// To the nearest component whose commands these are among those that
    /// hold the one whose view holds it.
    Holder {
        /// The type of the group.
        group: TypeId,
        /// Its name, for a debug build's message.
        name: &'static str,
    },
    /// To the control that shows the popup it is on, or that it is on
    /// itself, whose own it is (`controls::own`).
    Shower,
    /// To what handles the standard command it is, by the window's rule: what
    /// the nearest element around the one that holds it offers for that, else
    /// what the command's key would reach.
    Standard,
}

impl Route {
    /// The route of a command of the group `G` of a component.
    #[must_use]
    pub fn holder<G: Commands>() -> Route {
        Route::Holder { group: TypeId::of::<G>(), name: std::any::type_name::<G>() }
    }

    /// The route of a command of the model group `G`.
    #[must_use]
    pub fn model<G: ModelCommands>() -> Route {
        Route::Model { model: TypeId::of::<G::Model>(), name: std::any::type_name::<G::Model>() }
    }

    /// The route of a command of the group `G` that the window's root
    /// component has.
    pub(crate) fn window<G: Commands>() -> Route {
        Route::Window { group: TypeId::of::<G>() }
    }
}

/// A group that `uses(..)` names, to tell a model's from a component's: the
/// derive writes `(&&Used::<G>::NAMED).route()` with both traits in scope,
/// which is resolved as [`Probe`](crate::text::Probe) is.
#[doc(hidden)]
pub struct Used<G>(PhantomData<fn() -> G>);

impl<G: Commands> Used<G> {
    /// The group `G`.
    pub const NAMED: Used<G> = Used(PhantomData);
}

/// The route to a group of a model.
#[doc(hidden)]
pub trait OfModel {
    /// The route.
    fn route(&self) -> Route;
}

impl<G: ModelCommands> OfModel for &Used<G> {
    fn route(&self) -> Route {
        Route::model::<G>()
    }
}

/// The route to any other group, which a component has.
#[doc(hidden)]
pub trait OfHolder {
    /// The route.
    fn route(&self) -> Route;
}

impl<G: Commands> OfHolder for Used<G> {
    fn route(&self) -> Route {
        Route::holder::<G>()
    }
}

/// [`Keyed`] with its group's type hidden, as a component or a model
/// lists its group's keyed commands to the window.
pub(crate) struct ErasedKeyed {
    pub(crate) keys: &'static [&'static str],
    pub(crate) make: ErasedMake,
}

/// Changes an offered command of a group, with the group's type hidden:
/// none for one of another group.
pub(crate) type Rebinds = dyn Fn(&dyn AnyCommand) -> Option<Box<dyn AnyCommand>>;

/// [`KeyedMake`] with its group's type hidden.
pub(crate) enum ErasedMake {
    Whole(Rc<dyn AnyCommand>),
    /// Changes an offer of the command `id` of the same group; none for
    /// an offer of another group.
    Rebind {
        id: &'static str,
        rebind: Rc<Rebinds>,
    },
}

/// The keyed commands of the group `C`, with its type hidden.
pub(crate) fn erased_keyed<C: Commands>() -> Vec<ErasedKeyed> {
    C::keyed()
        .into_iter()
        .map(|keyed| ErasedKeyed {
            keys: keyed.keys,
            make: match keyed.make {
                KeyedMake::Whole(command) => ErasedMake::Whole(Rc::new(command)),
                KeyedMake::Rebind { id, rebind } => ErasedMake::Rebind {
                    id,
                    rebind: Rc::new(move |offered: &dyn AnyCommand| {
                        let offered = offered.as_any().downcast_ref::<C>()?;
                        Some(Box::new(rebind(offered.clone())) as Box<dyn AnyCommand>)
                    }),
                },
            },
        })
        .collect()
}

/// A command whose group is not known where it is held: in the runtime's
/// queue, in an element, in an undo step.
pub(crate) trait AnyCommand: Send + 'static {
    fn id(&self) -> &'static str;
    fn attributes(&self) -> Attributes;
    /// The keys that reach it with the very value it has, as `bind` gives
    /// them.
    fn bound(&self) -> &'static [&'static str];
    fn message(&self) -> Option<Text>;
    fn choice(&self) -> Option<Text>;
    fn in_range(&self) -> bool;
    fn has_args(&self) -> bool;
    /// The arguments with what each is, none for an internal command.
    fn args_tree(&self) -> Option<Node>;
    /// What it carries, as a recording keeps it.
    fn write_down(&self) -> Result<serde_json::Value, Unkept>;
    fn clone_command(&self) -> Box<dyn AnyCommand>;
    fn same(&self, other: &dyn AnyCommand) -> bool;
    fn same_but_value(&self, other: &dyn AnyCommand) -> bool;
    fn as_any(&self) -> &dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
    fn group_name(&self) -> &'static str;
    fn fmt_command(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result;
}

impl<C: Commands> AnyCommand for C {
    fn id(&self) -> &'static str {
        Commands::id(self)
    }

    fn attributes(&self) -> Attributes {
        Commands::attributes(self)
    }

    fn bound(&self) -> &'static [&'static str] {
        let is_this = |made: &KeyedMake<C>| match made {
            KeyedMake::Whole(command) => self.same(command),
            KeyedMake::Rebind { id, rebind } => {
                *id == Commands::id(self) && self.same(&rebind(self.clone()))
            }
        };
        let keyed = C::keyed().into_iter().find(|keyed| is_this(&keyed.make));
        keyed.map_or(&[], |keyed| keyed.keys)
    }

    fn message(&self) -> Option<Text> {
        Commands::message(self)
    }

    fn choice(&self) -> Option<Text> {
        Commands::choice(self)
    }

    fn in_range(&self) -> bool {
        Commands::in_range(self)
    }

    fn has_args(&self) -> bool {
        Commands::has_args(self)
    }

    fn args_tree(&self) -> Option<Node> {
        Commands::write_args(self, Treed).ok()
    }

    fn write_down(&self) -> Result<serde_json::Value, Unkept> {
        Commands::write_down(self)
    }

    fn clone_command(&self) -> Box<dyn AnyCommand> {
        Box::new(self.clone())
    }

    fn same(&self, other: &dyn AnyCommand) -> bool {
        other.as_any().downcast_ref::<C>() == Some(self)
    }

    fn same_but_value(&self, other: &dyn AnyCommand) -> bool {
        other
            .as_any()
            .downcast_ref::<C>()
            .is_some_and(|other| Commands::same_but_value(self, other))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }

    fn group_name(&self) -> &'static str {
        std::any::type_name::<C>()
    }

    fn fmt_command(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// A command given by its ID, read as one of a group that is not known
/// where it is sent, or why its arguments are not the command's.
#[cfg(any(test, feature = "unstable-dynamic"))]
pub(crate) type Read = Result<Box<dyn AnyCommand>, crate::dynamic::DecodeError>;

/// `command` as one of the group `C`, if the group has it.
#[cfg(any(test, feature = "unstable-dynamic"))]
pub(crate) fn read<C: Commands>(command: &crate::dynamic::Command) -> Option<Read> {
    let read = command.read::<C>()?;
    Some(read.map(|command| Box::new(command) as Box<dyn AnyCommand>))
}

/// The command `id` of the group `C` with a client's `arguments`, if the
/// group has it and does not keep it internal, or why they are not its
/// arguments.
pub(crate) fn read_called<C: Commands>(
    id: &str,
    arguments: &dukui_actions_protocol::Arguments,
) -> Option<Result<Box<dyn AnyCommand>, String>> {
    let read = C::read_args(id, arguments)?;
    Some(match read {
        Ok(command) => Ok(Box::new(command)),
        Err(why) => Err(why.to_string()),
    })
}

impl fmt::Debug for dyn AnyCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_command(f)
    }
}

/// The message that is `command`'s label: the one its derive names, with
/// its English built in, or else its ID with the group's dot a hyphen, as
/// the commands' Fluent files name it (`note.set-pinned` is
/// `note-set-pinned`).
pub(crate) fn label_message(command: &dyn AnyCommand) -> Text {
    command.message().unwrap_or_else(|| Text::message(command.id().replace('.', "-")))
}

/// The label of `command`, which names its control; none for an internal
/// command without a message, which has no label: the view names the
/// control that sends it, as a password's field (section 9.2).
pub(crate) fn control_label(command: &dyn AnyCommand) -> Option<Text> {
    let unlabeled = command.attributes().internal && command.message().is_none();
    (!unlabeled).then(|| label_message(command))
}

/// Takes the command of group `C` out of `command`.
///
/// # Panics
///
/// If it is of another group: the runtime hands each component and model
/// only its own group's commands.
pub(crate) fn downcast<C: Commands>(command: Box<dyn AnyCommand>) -> C {
    let group = command.group_name();
    match command.into_any().downcast::<C>() {
        Ok(command) => *command,
        Err(_) => unreachable!("a {group} was handed to a {}", std::any::type_name::<C>()),
    }
}

/// A model's commands, which name their model: `#[commands(model =
/// Library)]`. A derive cannot see the `impl Model` that uses a group, so
/// the group says whose it is.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not say which model its commands belong to",
    note = "add `model = ..` to the group's `#[commands(..)]`, naming the model"
)]
pub trait ModelCommands: Commands {
    /// The model whose `run` takes these commands.
    type Model: 'static;
}

/// A group whose commands a value control can send with a new value
/// (section 10.1): `#[derive(Commands)]` writes it for every `V`, so a
/// command's value field may be spelled as the enum likes. A control
/// keeps the command `make` gave it and sends `command.with_value(value)`
/// when the person changes the value; a custom widget does the same.
pub trait SetsValue<V>: Commands {
    /// This command with `value` in its value field, and every other field
    /// as it was.
    ///
    /// # Panics
    ///
    /// In a debug build, if the command has no value field or `V` is not
    /// its type, naming both: `make` fixed `V` to that type when the view
    /// was built, so only a custom widget that passes another type gets
    /// here. A release build logs it and keeps the command as it was.
    #[must_use]
    fn with_value(self, value: V) -> Self;
}

/// `value` as the type `F` of `command`'s value field, for the
/// `with_value` that `#[derive(Commands)]` writes: `None`, after the
/// debug build's panic or the release build's log line, when it is of
/// another type.
#[doc(hidden)]
pub fn fill_value<V: 'static, F: 'static>(value: V, command: &str) -> Option<F> {
    match (Box::new(value) as Box<dyn Any>).downcast::<F>() {
        Ok(value) => Some(*value),
        Err(_) => {
            crate::log::bug(format_args!(
                "{command} takes `{}` as its value, and was given `{}`",
                std::any::type_name::<F>(),
                std::any::type_name::<V>()
            ));
            None
        }
    }
}

/// What a field of an internal command must be, for the `Clone`, `Debug`
/// and `PartialEq` that `#[derive(Commands)]` writes: a value that is none
/// of these travels in [`Carried`](crate::Carried). The error names the
/// field:
///
/// ```compile_fail,E0277
/// struct Handle;
///
/// #[derive(dukui::Commands)]
/// enum NoteCommand {
///     #[command(internal)]
///     Opened(Handle),
/// }
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not `Clone`, `Debug` and `PartialEq`, which a command's fields are. \
               Wrap the field in `Carried`.",
    label = "wrap this in `Carried`"
)]
pub trait CommandField: Clone + fmt::Debug + PartialEq {}

impl<T: Clone + fmt::Debug + PartialEq> CommandField for T {}

/// What a field of a `#[command(bridge)]` command is: a value a client
/// could give, since a web page may ask for no more. A password
/// ([`Secret`](crate::Secret)), a file ([`FileRef`](crate::FileRef)) and an
/// edit ([`Edit`](crate::Edit)) only the person gives, under any name:
///
/// ```compile_fail,E0277
/// use dukui::Secret as Token;
///
/// #[derive(dukui::Commands)]
/// enum SignInCommand {
///     /// Opens what the token names.
///     #[command(bridge, standard = Open)]
///     Open(Token),
/// }
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`#[command(bridge)]` cannot carry `{Self}`: a page may ask only for what a client \
               could"
)]
pub trait BridgeArg {}

impl<T: crate::CommandArg> BridgeArg for T {}

/// A field's clone, for the `Clone` that `#[derive(Commands)]` writes.
#[doc(hidden)]
pub fn clone_field<T: CommandField>(field: &T) -> T {
    field.clone()
}

/// A field as `Debug`, for the `Debug` that `#[derive(Commands)]` writes.
#[doc(hidden)]
pub fn debug_field<T: CommandField>(field: &T) -> &dyn fmt::Debug {
    field
}

/// Whether two fields are equal, for the `PartialEq` that
/// `#[derive(Commands)]` writes.
#[doc(hidden)]
pub fn eq_field<T: CommandField>(left: &T, right: &T) -> bool {
    left == right
}

/// The answer of [`Commands::write_args`] for an internal command, and for
/// one that carries a [`Secret`](crate::Secret).
#[doc(hidden)]
pub fn no_args<C: Commands, T, E: ser::Error>(command: &C) -> Result<T, E> {
    let why = if command.attributes().secret { "carries a secret" } else { "is internal" };
    Err(E::custom(format_args!("`{}` {why}, so it has no form outside the app", command.id())))
}

/// The answer of [`Commands::read_args`] for a command that carries a
/// [`Secret`](crate::Secret), whatever it was given: a client that names the
/// command learns whose part it is, and nothing of what is in the window.
/// actionsd says the same of a command that it does not hand on.
#[doc(hidden)]
pub fn typed_by_the_person<T, E: de::Error>() -> Result<T, E> {
    Err(E::custom(
        "Only the person gives what this takes, such as a password. Ask them to type it in the \
         app's window.",
    ))
}

/// The debug build's panic, or the release build's log line, for
/// `with_value` on `command`, which has no value field.
#[doc(hidden)]
pub fn no_value_field(command: &str) {
    crate::log::bug(format_args!(
        "{command} has no value field, so no control can send it with a value"
    ));
}

/// A number, which `#[command(range = ..)]` can bound.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a number, so `range` cannot bound it",
    note = "`range` goes on a command whose value is an integer or a float"
)]
pub trait Number {
    /// The number as a float, rounded when it has more digits than a float
    /// holds.
    fn as_float(&self) -> f64;

    /// The float of the value just below this one: one less for an
    /// integer, the next float down for a float.
    fn below(&self) -> f64;

    /// The float of the value just above this one.
    fn above(&self) -> f64;

    /// The float of the least value the type holds, and of the greatest:
    /// infinite for a float, which holds no end a slider could span.
    const LEAST: f64;
    /// See [`Number::LEAST`].
    const MOST: f64;
}

macro_rules! whole_numbers {
    ($($kind:ty),*) => {$(impl Number for $kind {
        fn as_float(&self) -> f64 {
            *self as f64
        }

        fn below(&self) -> f64 {
            self.as_float() - 1.0
        }

        fn above(&self) -> f64 {
            self.as_float() + 1.0
        }

        const LEAST: f64 = <$kind>::MIN as f64;
        const MOST: f64 = <$kind>::MAX as f64;
    })*};
}

macro_rules! float_numbers {
    ($($kind:ty),*) => {$(impl Number for $kind {
        fn as_float(&self) -> f64 {
            f64::from(*self)
        }

        fn below(&self) -> f64 {
            f64::from(self.next_down())
        }

        fn above(&self) -> f64 {
            f64::from(self.next_up())
        }

        const LEAST: f64 = f64::NEG_INFINITY;
        const MOST: f64 = f64::INFINITY;
    })*};
}

whole_numbers!(i8, i16, i32, i64, i128, u8, u16, u32, u64, u128);
float_numbers!(f32, f64);

/// `range`, the command's `range`, as the floats a control spans, both
/// ends included: an end the range leaves out is the value before it, and
/// an open end is the least or the greatest value the type holds (infinite
/// for a float).
#[doc(hidden)]
pub fn float_range<T: Number>(range: impl RangeBounds<T>) -> RangeInclusive<f64> {
    let start = match range.start_bound() {
        Bound::Included(value) => value.as_float(),
        Bound::Excluded(value) => value.above(),
        Bound::Unbounded => T::LEAST,
    };
    let end = match range.end_bound() {
        Bound::Included(value) => value.as_float(),
        Bound::Excluded(value) => value.below(),
        Bound::Unbounded => T::MOST,
    };
    start..=end
}

/// Whether `value` lies within `range`, the command's `range`: a value
/// that is not equal to itself is NaN, which no range holds.
#[doc(hidden)]
pub fn in_range<T: Number + PartialOrd>(value: &T, range: impl RangeBounds<T>) -> bool {
    value.partial_cmp(value).is_some() && range.contains(value)
}

/// What a command's attributes say of it (section 9.1): `#[derive(Commands)]`
/// writes one for each variant, from `Attributes::new()` and a method for
/// each attribute it carries, so an attribute a later version adds is a
/// method more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Attributes {
    /// Only the app sends it: no script or client reaches it. `command_state`
    /// locks the control that sends it, and is not asked again as it runs.
    pub internal: bool,
    /// It changes only what the window shows, and records no undo step.
    pub view: bool,
    /// Its work never sends data out of the app.
    pub local: bool,
    /// A script's or client's call of it waits for the tasks it starts.
    pub long: bool,
    /// A person can run it, but no script or client ever can.
    pub not_scriptable: bool,
    /// It carries a [`Secret`](crate::Secret), which only the person gives,
    /// by typing it: no script or client can run it, no undo step holds it,
    /// and the command palette does not list it.
    pub secret: bool,
    /// It loses data; a client's call of it is asked about every time.
    pub destructive: bool,
    /// DukUI asks the person before running it.
    pub confirm: bool,
    /// Every script's or client's call of it is asked about, on a card
    /// that cannot be relaxed.
    pub always_ask: bool,
    /// The app permissions its work relies on, by their identifiers in
    /// [`uses`].
    pub uses: &'static [&'static str],
    /// The type of the value it answers with, for a command marked
    /// `returns`.
    pub returns: Option<Returns>,
    /// Undo keeps each of its steps apart, even when a run of them
    /// differs only in the value.
    pub no_merge: bool,
    /// A page in the component's web views may send it.
    pub bridge: bool,
    /// Anyone at the machine may run it from the lock screen.
    pub while_locked: bool,
    /// The ID of the standard command it handles (`edit.delete`), whose
    /// label, icon and shortcut it takes.
    pub standard: Option<&'static str>,
    /// Its default shortcuts, as the attribute writes them (`Ctrl+Up`).
    pub shortcuts: &'static [&'static str],
    /// The name of its icon in the system's set (`pin`), which an
    /// `icon_only` button shows.
    pub icon: Option<&'static str>,
    /// The key it proposes to reach it from anywhere, while another app is
    /// in front (`#[command(global_shortcut = ..)]`): the person accepts
    /// it, picks another or refuses it.
    pub global_shortcut: Option<&'static str>,
    /// Its game controller buttons (`#[command(gamepad = ..)]`, section
    /// 16.8), as its shortcuts are its keyboard's.
    pub gamepad: &'static [&'static str],
    /// Its shortcuts do nothing while the focus is in a text control, which
    /// a screen reader is told.
    pub not_while_typing: bool,
}

/// The type a command answers with, which `cx.reply` is checked against
/// when it runs.
#[derive(Clone, Copy)]
pub struct Returns {
    id: fn() -> TypeId,
    name: fn() -> &'static str,
    json: fn(&dyn Any) -> Option<serde_json::Value>,
}

impl Returns {
    /// Whether a reply of type `T` is of this type.
    #[must_use]
    pub fn is<T: 'static>(self) -> bool {
        (self.id)() == TypeId::of::<T>()
    }

    pub(crate) fn id(self) -> TypeId {
        (self.id)()
    }

    /// The type's name, as `std::any::type_name` gives it, for the error
    /// a debug build panics with.
    #[must_use]
    pub fn name(self) -> &'static str {
        (self.name)()
    }

    /// The reply `value` as a client reads it, or none when it is not of
    /// this type or has no such form, as NaN.
    pub(crate) fn json(self, value: &dyn Any) -> Option<serde_json::Value> {
        (self.json)(value)
    }
}

fn json_of<T: Value + 'static>(value: &dyn Any) -> Option<serde_json::Value> {
    let value = value.downcast_ref::<T>().filter(|value| !value.holds_nan())?;
    serde_json::to_value(Out(value)).ok()
}

impl PartialEq for Returns {
    fn eq(&self, other: &Returns) -> bool {
        (self.id)() == (other.id)()
    }
}

impl Eq for Returns {}

impl fmt::Debug for Returns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Returns").field(&self.name()).finish()
    }
}

impl Attributes {
    /// A command with none of the attributes.
    #[must_use]
    pub const fn new() -> Attributes {
        Attributes {
            internal: false,
            view: false,
            local: false,
            long: false,
            not_scriptable: false,
            secret: false,
            destructive: false,
            confirm: false,
            always_ask: false,
            uses: &[],
            returns: None,
            no_merge: false,
            bridge: false,
            while_locked: false,
            standard: None,
            shortcuts: &[],
            icon: None,
            global_shortcut: None,
            gamepad: &[],
            not_while_typing: false,
        }
    }

    /// `#[command(internal)]`.
    #[must_use]
    pub const fn internal(mut self) -> Attributes {
        self.internal = true;
        self
    }

    /// `#[command(view)]`.
    #[must_use]
    pub const fn view(mut self) -> Attributes {
        self.view = true;
        self
    }

    /// `#[command(local)]`.
    #[must_use]
    pub const fn local(mut self) -> Attributes {
        self.local = true;
        self
    }

    /// `#[command(long)]`.
    #[must_use]
    pub const fn long(mut self) -> Attributes {
        self.long = true;
        self
    }

    /// `#[command(not_scriptable)]`.
    #[must_use]
    pub const fn not_scriptable(mut self) -> Attributes {
        self.not_scriptable = true;
        self
    }

    /// It carries a [`Secret`](crate::Secret), as `#[derive(Commands)]` sees
    /// by its fields.
    #[must_use]
    pub const fn secret(mut self) -> Attributes {
        self.secret = true;
        self
    }

    /// `#[command(destructive)]`.
    #[must_use]
    pub const fn destructive(mut self) -> Attributes {
        self.destructive = true;
        self
    }

    /// `#[command(confirm)]`.
    #[must_use]
    pub const fn confirm(mut self) -> Attributes {
        self.confirm = true;
        self
    }

    /// `#[command(always_ask)]`.
    #[must_use]
    pub const fn always_ask(mut self) -> Attributes {
        self.always_ask = true;
        self
    }

    /// `#[command(uses(..))]`, with identifiers of [`uses`], which the
    /// derive has checked.
    #[must_use]
    pub const fn uses(mut self, identifiers: &'static [&'static str]) -> Attributes {
        self.uses = identifiers;
        self
    }

    /// `#[command(no_merge)]`.
    #[must_use]
    pub const fn no_merge(mut self) -> Attributes {
        self.no_merge = true;
        self
    }

    /// `#[command(bridge)]`.
    #[must_use]
    pub const fn bridge(mut self) -> Attributes {
        self.bridge = true;
        self
    }

    /// `#[command(while_locked)]`.
    #[must_use]
    pub const fn while_locked(mut self) -> Attributes {
        self.while_locked = true;
        self
    }

    /// The icon a menu shows for it: its own, or that of the standard
    /// command it handles.
    pub(crate) fn menu_icon(&self) -> Option<&'static str> {
        let standard = || Commands::attributes(&crate::Standard::from_id(self.standard?)?).icon;
        self.icon.or_else(standard)
    }

    /// `#[command(standard = ..)]`, with the standard command's ID.
    #[must_use]
    pub const fn standard(mut self, id: &'static str) -> Attributes {
        self.standard = Some(id);
        self
    }

    /// `#[command(shortcut = ..)]`: its default shortcuts.
    #[must_use]
    pub const fn shortcuts(mut self, keys: &'static [&'static str]) -> Attributes {
        self.shortcuts = keys;
        self
    }

    /// `#[command(global_shortcut = ..)]`.
    #[must_use]
    pub const fn global_shortcut(mut self, key: &'static str) -> Attributes {
        self.global_shortcut = Some(key);
        self
    }

    /// `#[command(gamepad = ..)]`.
    #[must_use]
    pub const fn gamepad(mut self, buttons: &'static [&'static str]) -> Attributes {
        self.gamepad = buttons;
        self
    }

    /// Its shortcuts do nothing while the focus is in a text control, for a
    /// command on something else that is selected in the window: a person
    /// who types means the text. A screen reader is told so, and the key goes
    /// no further.
    #[must_use]
    pub const fn not_while_typing(mut self) -> Attributes {
        self.not_while_typing = true;
        self
    }

    /// `#[command(icon = ..)]`: the name of its icon in the system's set.
    #[must_use]
    pub const fn icon(mut self, name: &'static str) -> Attributes {
        self.icon = Some(name);
        self
    }

    /// `#[command(returns = T)]`.
    #[must_use]
    pub const fn returns<T: Value + 'static>(mut self) -> Attributes {
        self.returns = Some(Returns {
            id: TypeId::of::<T>,
            name: std::any::type_name::<T>,
            json: json_of::<T>,
        });
        self
    }
}

impl Default for Attributes {
    fn default() -> Attributes {
        Attributes::new()
    }
}

/// The app permissions a command's or a query's `uses` may name (section
/// 9.1): every identifier the derive accepts, as the constants Rust may
/// write in place of the strings every language shares.
pub mod uses {
    /// Names the permission of DukUI's fetch and of `dukui::outbound` for an
    /// address on the internet.
    pub const NETWORK_OUTBOUND: &str = "network.outbound";
    /// Names the permission of DukUI's fetch and of `dukui::outbound` for an
    /// address on the local network.
    pub const NETWORK_LOCAL: &str = "network.local";
    /// Names the permission to open the share sheet.
    pub const SHARE: &str = "share";
    /// Names the permission to print.
    pub const PRINT: &str = "print";
    /// Names the permission to hand a mail to the system's mail service.
    pub const MAIL_SEND: &str = "mail.send";
    /// Names the permission to hand a message to the system's message service.
    pub const MESSAGES_SEND: &str = "messages.send";
    /// Names the permission to open a link outside the app, and to load pages
    /// in a web view.
    pub const LINK_OPEN: &str = "link.open";
    /// Names the permission to use a camera.
    pub const DEVICE_CAMERA: &str = "device.camera";
    /// Names the permission to use a microphone.
    pub const DEVICE_MICROPHONE: &str = "device.microphone";
    /// Names the permission to read the person's location.
    pub const LOCATION: &str = "location";
    /// Names the permission to capture the screen or a window.
    pub const SCREEN_CAPTURE: &str = "screen.capture";
    /// Names the permission to ask consoled to raise a program above the
    /// person's rights.
    pub const SYSTEM_ELEVATE: &str = "system.elevate";

    /// Lists the identifiers that send data out of the app: a chain may reach
    /// one only through a first command that names it.
    pub const SENDING: [&str; 7] =
        [NETWORK_OUTBOUND, NETWORK_LOCAL, SHARE, PRINT, MAIL_SEND, MESSAGES_SEND, LINK_OPEN];

    /// Lists the identifiers that send nothing by themselves, but whose every
    /// call by a script, a client or a page is asked about, on a card that
    /// cannot be relaxed.
    pub const ALWAYS_ASKED: [&str; 5] =
        [DEVICE_CAMERA, DEVICE_MICROPHONE, LOCATION, SCREEN_CAPTURE, SYSTEM_ELEVATE];
}

/// An AI client whose call the app is asked about, as [`calling_client`] gives
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallingClient {
    name: String,
    key: String,
}

impl CallingClient {
    /// What it is called, as the person's cards show it. Another client may
    /// be called the same.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What tells it from every other client for good, as
    /// [`Cx::client_key`](crate::Cx::client_key) does while a command runs.
    /// None for a call from an older system, which has no such word.
    #[must_use]
    pub fn key(&self) -> Option<&str> {
        Some(&*self.key).filter(|key| !key.is_empty())
    }
}

/// The AI client for whose call the app is asked now: in `command_state`,
/// `describe`, `acts_on` and `reads`, and as a query is answered. An app can
/// say there what only this client may do, such as taking back its own
/// changes and no other's, before the person is asked about it. None while
/// the person's own work or the app's is asked about, as when a button is
/// drawn, so a view does not go by it. While a command runs, `cx.origin()`
/// and `cx.client_key()` say who began it.
///
/// ```
/// use dukui::{CommandState, Text, calling_client};
///
/// /// Whether what the client of the key `by` changed can be taken back.
/// fn can_take_back(by: &str) -> CommandState {
///     match calling_client() {
///         Some(client) if client.key() != Some(by) => {
///             CommandState::unavailable(Text::verbatim("Another client changed this."))
///         }
///         _ => CommandState::available(),
///     }
/// }
/// assert!(can_take_back("7f").is_available());
/// ```
#[must_use]
pub fn calling_client() -> Option<CallingClient> {
    let client = crate::context::calling()?;
    Some(CallingClient { name: client.name, key: client.key })
}

/// Whether a command can run now (section 9.3): available, unavailable for
/// now with a reason, or gone for good because what it names no longer
/// exists. Every surface asks the same function and shows the answer
/// alike, and `run` never receives a command that is not available.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandState(State);

#[derive(Clone, Debug, PartialEq)]
enum State {
    Available,
    Unavailable { reason: Text, managed: bool },
    Gone { reason: Text },
}

impl CommandState {
    /// It can run.
    #[must_use]
    pub fn available() -> CommandState {
        CommandState(State::Available)
    }

    /// It cannot run now, for `reason`: nothing is selected, the notes are
    /// still loading.
    #[must_use]
    pub fn unavailable(reason: Text) -> CommandState {
        CommandState(State::Unavailable { reason, managed: false })
    }

    /// It can never run, because what it names is gone, for `reason`. Undo
    /// drops a step that names something deleted elsewhere, and a client
    /// learns the item is gone rather than busy.
    #[must_use]
    pub fn gone(reason: Text) -> CommandState {
        CommandState(State::Gone { reason })
    }

    /// An unavailable command that someone else turned off: the machine's
    /// administrator, or the account's managers. Its controls show the
    /// lock mark beside the reason. It marks only an unavailable state;
    /// any other is returned as it is.
    #[must_use]
    pub fn managed(self) -> CommandState {
        match self.0 {
            State::Unavailable { reason, .. } => {
                CommandState(State::Unavailable { reason, managed: true })
            }
            state => CommandState(state),
        }
    }

    /// Whether it can run.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.0 == State::Available
    }

    /// Whether what it names is gone for good.
    #[must_use]
    pub fn is_gone(&self) -> bool {
        matches!(self.0, State::Gone { .. })
    }

    /// Whether someone else turned it off.
    #[must_use]
    pub fn is_managed(&self) -> bool {
        matches!(self.0, State::Unavailable { managed: true, .. })
    }

    /// Why it cannot run, when it cannot.
    #[must_use]
    pub fn reason(&self) -> Option<&Text> {
        match &self.0 {
            State::Available => None,
            State::Unavailable { reason, .. } | State::Gone { reason } => Some(reason),
        }
    }
}

/// An ID that `cx.new_id` can make: `u64`, `u128`, or a newtype of either
/// that derives `CommandArg`. It is drawn at random from DukUI's
/// generator, so two windows, two runs or two devices that later sync
/// never make the same one in practice, and replay makes the same again.
pub trait NewId: Sized {
    /// The ID made from `bits`, 128 random bits, of which it keeps as many
    /// as it holds.
    fn from_random(bits: u128) -> Self;
}

impl NewId for u64 {
    fn from_random(bits: u128) -> u64 {
        // The low 64 of 128 random bits are as random as any 64.
        bits as u64
    }
}

impl NewId for u128 {
    fn from_random(bits: u128) -> u128 {
        bits
    }
}

#[cfg(test)]
mod tests {
    use super::{Attributes, CommandState, NewId, float_range, uses};
    use crate::Text;

    #[test]
    fn attributes_are_what_the_derive_names() {
        let send = Attributes::new().always_ask().uses(&[uses::MAIL_SEND]);
        assert!(send.always_ask && !send.internal && !send.view);
        assert_eq!(send.uses, [uses::MAIL_SEND]);
        assert_eq!(send.returns, None);
        assert_eq!(Attributes::default(), Attributes::new());
    }

    #[test]
    fn a_range_is_the_floats_of_the_values_it_holds() {
        assert_eq!(float_range(0.5..=4.0), 0.5..=4.0);
        assert_eq!(float_range::<u8>(1..=10), 1.0..=10.0);
        assert_eq!(float_range::<i32>(-3..4), -3.0..=3.0, "an end left out is not held");
        assert_eq!(float_range::<i32>(0..10), 0.0..=9.0);
        assert_eq!(float_range::<f64>(0.0..1.0), 0.0..=1.0_f64.next_down());
        assert_eq!(float_range::<f32>(0.0..1.0), 0.0..=f64::from(1.0_f32.next_down()));
        assert_eq!(float_range::<u16>(5..), 5.0..=f64::from(u16::MAX));
        assert_eq!(float_range::<i8>(..=5), f64::from(i8::MIN)..=5.0);
        assert_eq!(float_range::<f32>(..=2.5), f64::NEG_INFINITY..=2.5);
    }

    #[test]
    fn a_returns_type_is_checked_by_type() {
        let returns = Attributes::new().returns::<u64>().returns.unwrap();
        assert!(returns.is::<u64>());
        assert!(!returns.is::<u32>());
        assert_eq!(returns.name(), "u64");
        assert_eq!(returns, Attributes::new().returns::<u64>().returns.unwrap());
        assert_eq!(format!("{returns:?}"), "Returns(\"u64\")");
        // A client reads a long integer as its digits.
        assert_eq!(returns.json(&7_u64), Some("7".into()));
        assert_eq!(returns.json(&7_u32), None);
    }

    #[test]
    fn the_twelve_identifiers_are_sending_or_always_asked() {
        let mut all: Vec<&str> = uses::SENDING.iter().chain(&uses::ALWAYS_ASKED).copied().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 12);
    }

    #[test]
    fn a_state_says_whether_and_why() {
        let loading = Text::message("note-still-loading");
        assert!(CommandState::available().is_available());
        assert_eq!(CommandState::available().reason(), None);
        let unavailable = CommandState::unavailable(loading.clone());
        assert!(!unavailable.is_available() && !unavailable.is_gone() && !unavailable.is_managed());
        assert_eq!(unavailable.reason(), Some(&loading));
        assert!(unavailable.managed().is_managed());
        let gone = CommandState::gone(Text::message("note-missing"));
        assert!(gone.is_gone());
        assert!(!gone.managed().is_managed(), "only an unavailable command is managed");
    }

    #[test]
    fn an_id_keeps_the_bits_it_holds() {
        let bits = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210_u128;
        assert_eq!(u64::from_random(bits), 0xfedc_ba98_7654_3210);
        assert_eq!(u128::from_random(bits), bits);
    }
}
