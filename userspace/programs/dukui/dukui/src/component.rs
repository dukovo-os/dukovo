// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Components: state, a view of it, and the commands that change it
//! (section 8.1 of the design).

use std::any::{Any, TypeId};
use std::marker::PhantomData;
use std::rc::Rc;

use dukui_actions_protocol::Arguments;

use crate::actions::ActsOn;
use crate::command::{AnyCommand, downcast};
use crate::cx::{Cx, CxCore};
use crate::element::{Element, Node};
use crate::folder::{PromptSchema, QuerySchema, Types};
use crate::query::{NameOf, Names, OfferedPrompts, OfferedQueries, Offering, Prompts, Queries};
use crate::recording::kept::Unfit;
use crate::subscription::{ErasedSubscription, Subscriptions};
use crate::{CommandArg, CommandState, Commands, Text, TrimLevel};

/// A piece of an app's screen: plain state, how it looks, and the only
/// place it changes. `view` and `run` are required; the rest have
/// defaults.
pub trait Component: Sized + 'static {
    /// What a person (or the app itself) can do to this component.
    type Command: Commands;

    /// Describes the screen from the state. Called after each command that
    /// touches this component, and when the theme, language, text size or
    /// formats change. Has no effects.
    fn view(&self) -> Element<Self::Command>;

    /// The only place the state changes.
    fn run(&mut self, command: Self::Command, cx: &mut Cx<Self>);

    /// Whether a command can run now. Every command is available unless
    /// this says otherwise.
    ///
    /// What the app's own code sends is not held to it where the command is
    /// `internal`; a control that shows such a command, as a text editor
    /// does, is.
    fn command_state(&self, command: &Self::Command) -> CommandState {
        let _ = command;
        CommandState::available()
    }

    /// How a command reads to a person, for the card that asks before a
    /// client's change: "Delete 2 notes: Groceries and Plans". When it
    /// answers, it comes before the command's `.card` and label, and every
    /// argument is listed under it. Nothing unless this says otherwise.
    ///
    /// ```
    /// # use dukui::{Component, Cx, Element, Text};
    /// # #[derive(Clone, Debug, PartialEq)]
    /// # struct Send;
    /// # impl dukui::Commands for Send {
    /// #     fn id(&self) -> &'static str { "draft.send" }
    /// #     fn attributes(&self) -> dukui::Attributes { dukui::Attributes::new() }
    /// # }
    /// struct Draft {
    ///     subject: String,
    /// }
    ///
    /// impl Component for Draft {
    ///     type Command = Send;
    ///     # fn view(&self) -> Element<Send> { Element::empty() }
    ///     # fn run(&mut self, _: Send, _: &mut Cx<Self>) {}
    ///
    ///     fn describe(&self, _: &Send) -> Option<Text> {
    ///         Some(Text::data(&self.subject))
    ///     }
    /// }
    /// ```
    fn describe(&self, command: &Self::Command) -> Option<Text> {
        let _ = command;
        None
    }

    /// What a command will read besides its arguments, for the card that
    /// asks before a client's change: the draft's body for "Send Draft 3".
    /// The card shows what this adds, and the command runs at the person's
    /// yes only if this gives the same then. Nothing unless this says
    /// otherwise.
    ///
    /// ```
    /// # use dukui::{ActsOn, Component, Cx, Element, Text};
    /// # #[derive(Clone, Debug, PartialEq)]
    /// # struct Send;
    /// # impl dukui::Commands for Send {
    /// #     fn id(&self) -> &'static str { "draft.send" }
    /// #     fn attributes(&self) -> dukui::Attributes { dukui::Attributes::new() }
    /// # }
    /// struct Draft {
    ///     body: String,
    /// }
    ///
    /// impl Component for Draft {
    ///     type Command = Send;
    ///     # fn view(&self) -> Element<Send> { Element::empty() }
    ///     # fn run(&mut self, _: Send, _: &mut Cx<Self>) {}
    ///
    ///     fn acts_on(&self, _: &Send, on: &mut ActsOn) {
    ///         on.text(Text::verbatim("Body"), Text::data(&self.body));
    ///     }
    /// }
    /// ```
    fn acts_on(&self, command: &Self::Command, on: &mut ActsOn) {
        let _ = (command, on);
    }

    /// What the card of an AI client's query is to say besides its
    /// arguments, as [`Component::acts_on`] does for a command: a line for
    /// each part it adds. A query whose arguments reach something more
    /// private than the rest says so with [`ActsOn::stricter`], and the
    /// person is asked before it is answered. `query` is the query's ID as a
    /// client calls it, and `arguments` are what it was given, which nothing
    /// has read yet. Nothing unless this says otherwise.
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        let _ = (query, arguments, on);
    }

    /// Inputs that last as long as the state says. None unless this says
    /// otherwise.
    fn subscriptions(&self) -> Subscriptions<Self::Command> {
        Subscriptions::none()
    }

    /// Called once, before the component's first view, to start work such
    /// as loading its data. It takes `&self`: work comes back as commands.
    fn start(&self, cx: &mut Cx<Self>) {
        let _ = cx;
    }

    /// Gives memory back, as `level` asks: caches, previews and other
    /// things that can be made again, and nothing the person made or
    /// chose. The component's view is built again after it, so a view that
    /// read a cache asks for it again. Gives nothing back unless this says
    /// otherwise.
    fn trim(&mut self, level: TrimLevel) {
        let _ = level;
    }

    /// Whether the component is ready for scripts, clients and queries:
    /// false while the data they would act on is still loading.
    fn ready(&self) -> bool {
        true
    }

    /// What this component offers besides its commands (section 9.14).
    /// It takes no `self`, because it describes the type.
    fn declare(d: &mut Declare<Self>) {
        let _ = d;
    }
}

/// What a component or a model declares about its type (section 9.14).
pub struct Declare<T> {
    pub(crate) reports_touched: bool,
    pub(crate) names: Vec<TypeId>,
    pub(crate) queries: Option<fn(&mut Types) -> Vec<QuerySchema>>,
    pub(crate) prompts: Option<fn(&mut Types) -> Vec<PromptSchema>>,
    offered_names: Vec<NameOf>,
    offered_queries: Option<OfferedQueries>,
    offered_prompts: Option<OfferedPrompts>,
    _type: PhantomData<fn() -> T>,
}

impl<T> Declare<T> {
    pub(crate) fn of_type() -> Declare<T> {
        Declare {
            reports_touched: false,
            names: Vec::new(),
            queries: None,
            prompts: None,
            offered_names: Vec::new(),
            offered_queries: None,
            offered_prompts: None,
            _type: PhantomData,
        }
    }

    /// Says the type gives names for the IDs of type `K`, through its
    /// `impl Names<K>` (section 9.2).
    ///
    /// Without the impl, this does not compile:
    ///
    /// ```compile_fail,E0277
    /// use dukui::{Attributes, Commands, Declare, Model, ModelCommands, ModelCx};
    ///
    /// struct Library;
    ///
    /// #[derive(Clone, Debug, PartialEq)]
    /// enum NoteCommand {}
    ///
    /// impl Commands for NoteCommand {
    ///     fn id(&self) -> &'static str { "note" }
    ///     fn attributes(&self) -> Attributes { Attributes::new() }
    /// }
    /// impl ModelCommands for NoteCommand { type Model = Library; }
    ///
    /// impl Model for Library {
    ///     type Command = NoteCommand;
    ///     fn declare(d: &mut Declare<Library>) { d.names::<u64>(); }
    ///     fn run(&mut self, _: NoteCommand, _: &mut ModelCx<Library>) {}
    /// }
    /// ```
    pub fn names<K: CommandArg>(&mut self) -> &mut Declare<T>
    where
        T: Names<K> + 'static,
    {
        self.names.push(TypeId::of::<K>());
        self.offered_names.push(NameOf {
            kind: match K::folder_type(&mut Types::default()) {
                crate::folder::TypeRef::Declared(name) => name,
                crate::folder::TypeRef::Builtin(name) => name.to_owned(),
                _ => String::new(),
            },
            name: |owner, id| {
                let id = <K as crate::encoding::Value>::read(id.clone()).ok()?;
                owner.downcast_ref::<T>()?.name(&id)
            },
        });
        self
    }

    /// Says the type has a `#[queries]` block (section 9.12).
    ///
    /// Without the block, this does not compile:
    ///
    /// ```compile_fail,E0277
    /// use dukui::{Attributes, Commands, Declare, Model, ModelCommands, ModelCx};
    ///
    /// struct Library;
    ///
    /// #[derive(Clone, Debug, PartialEq)]
    /// enum NoteCommand {}
    ///
    /// impl Commands for NoteCommand {
    ///     fn id(&self) -> &'static str { "note" }
    ///     fn attributes(&self) -> Attributes { Attributes::new() }
    /// }
    /// impl ModelCommands for NoteCommand { type Model = Library; }
    ///
    /// impl Model for Library {
    ///     type Command = NoteCommand;
    ///     fn declare(d: &mut Declare<Library>) { d.queries(); }
    ///     fn run(&mut self, _: NoteCommand, _: &mut ModelCx<Library>) {}
    /// }
    /// ```
    pub fn queries(&mut self) -> &mut Declare<T>
    where
        T: Queries + 'static,
    {
        self.queries = Some(T::query_schemas);
        self.offered_queries = Some(OfferedQueries {
            prefix: T::query_prefix(),
            schemas: T::query_schemas,
            ask: |owner, name, arguments| T::query_ask(owner.downcast_ref()?, name, arguments),
        });
        self
    }

    /// Says the type has a `#[prompts]` block (section 9.13).
    pub fn prompts(&mut self) -> &mut Declare<T>
    where
        T: Prompts + 'static,
    {
        self.prompts = Some(T::prompt_schemas);
        self.offered_prompts = Some(OfferedPrompts {
            prefix: T::prompt_prefix(),
            schemas: T::prompt_schemas,
            build: |owner, name, arguments| T::prompt_build(owner.downcast_ref()?, name, arguments),
        });
        self
    }
}

impl<T> Declare<T> {
    /// What was listed, to use at run time.
    pub(crate) fn offering(self) -> Offering {
        Offering {
            names: self.offered_names,
            queries: self.offered_queries,
            prompts: self.offered_prompts,
        }
    }
}

/// A component whose type the runtime does not know: a window's root, or a
/// part reached through its holder.
pub(crate) trait AnyComponent: 'static {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn type_name(&self) -> &'static str;
    fn view(&self) -> Rc<Node>;
    fn run(&mut self, command: Box<dyn AnyCommand>, core: CxCore) -> CxCore;
    fn command_state(&self, command: &dyn AnyCommand) -> CommandState;
    fn describe(&self, command: &dyn AnyCommand) -> Option<Text>;
    fn acts_on(&self, command: &dyn AnyCommand, on: &mut ActsOn);
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn);
    fn offering(&self) -> Offering;
    fn as_any(&self) -> &dyn Any;
    fn subscriptions(&self) -> Vec<ErasedSubscription>;
    fn start(&self, core: CxCore) -> CxCore;
    fn trim(&mut self, level: TrimLevel);
    /// The commands of its group a key reaches without an offer.
    fn keyed(&self) -> Vec<crate::command::ErasedKeyed>;

    /// The group's commands that take a value a query lists.
    fn asked(&self) -> Vec<crate::command::ErasedAsked>;
    /// The type of its command group, which a test's `run` and a
    /// notification's button are sent by.
    fn group(&self) -> std::any::TypeId;
    /// Whether it can take a client's call ([`Component::ready`]).
    fn is_ready(&self) -> bool;
    /// The command `id` of its group with a client's `arguments`
    /// ([`crate::command::read_called`]).
    fn read_called(
        &self,
        id: &str,
        arguments: &dukui_actions_protocol::Arguments,
    ) -> Option<Result<Box<dyn AnyCommand>, String>>;
    /// The command `id` of its group of what a recording kept of it.
    fn read_down(&self, id: &str, kept: &serde_json::Value) -> Result<Box<dyn AnyCommand>, Unfit>;
    /// `command` as one of its group, if the group has it.
    #[cfg(any(test, feature = "unstable-dynamic"))]
    fn read_command(&self, command: &crate::dynamic::Command) -> Option<crate::command::Read>;
}

impl<T: Component> AnyComponent for T {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn view(&self) -> Rc<Node> {
        Component::view(self).node
    }

    fn run(&mut self, command: Box<dyn AnyCommand>, core: CxCore) -> CxCore {
        let mut cx = Cx::new(core);
        Component::run(self, downcast(command), &mut cx);
        cx.into_core()
    }

    fn command_state(&self, command: &dyn AnyCommand) -> CommandState {
        match command.as_any().downcast_ref::<T::Command>() {
            Some(command) => Component::command_state(self, command),
            None => {
                unreachable!("a {} was asked about in {}", command.group_name(), self.type_name())
            }
        }
    }

    fn describe(&self, command: &dyn AnyCommand) -> Option<Text> {
        Component::describe(self, command.as_any().downcast_ref()?)
    }

    fn acts_on(&self, command: &dyn AnyCommand, on: &mut ActsOn) {
        if let Some(command) = command.as_any().downcast_ref() {
            Component::acts_on(self, command, on);
        }
    }

    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        Component::reads(self, query, arguments, on);
    }

    fn offering(&self) -> Offering {
        let mut declare = Declare::of_type();
        T::declare(&mut declare);
        declare.offering()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn subscriptions(&self) -> Vec<ErasedSubscription> {
        Component::subscriptions(self).erase(self.type_name())
    }

    fn trim(&mut self, level: TrimLevel) {
        Component::trim(self, level);
    }

    fn keyed(&self) -> Vec<crate::command::ErasedKeyed> {
        crate::command::erased_keyed::<T::Command>()
    }

    fn asked(&self) -> Vec<crate::command::ErasedAsked> {
        crate::command::erased_asked::<T::Command>()
    }

    fn start(&self, core: CxCore) -> CxCore {
        let mut cx = Cx::new(core);
        Component::start(self, &mut cx);
        cx.into_core()
    }

    fn group(&self) -> std::any::TypeId {
        std::any::TypeId::of::<T::Command>()
    }

    fn is_ready(&self) -> bool {
        Component::ready(self)
    }

    fn read_called(
        &self,
        id: &str,
        arguments: &dukui_actions_protocol::Arguments,
    ) -> Option<Result<Box<dyn AnyCommand>, String>> {
        crate::command::read_called::<T::Command>(id, arguments)
    }

    fn read_down(&self, id: &str, kept: &serde_json::Value) -> Result<Box<dyn AnyCommand>, Unfit> {
        <T::Command as Commands>::read_down(id, kept)
            .map(|command| Box::new(command) as Box<dyn AnyCommand>)
    }

    #[cfg(any(test, feature = "unstable-dynamic"))]
    fn read_command(&self, command: &crate::dynamic::Command) -> Option<crate::command::Read> {
        crate::command::read::<T::Command>(command)
    }
}
