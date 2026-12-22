// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Components: state, a view of it, and the commands that change it
//! (section 8.1 of the design).

use std::any::{Any, TypeId};
use std::marker::PhantomData;
use std::rc::Rc;

use crate::command::{AnyCommand, downcast};
use crate::cx::{Cx, CxCore};
use crate::element::{Element, Node};
use crate::folder::{PromptSchema, QuerySchema, Types};
use crate::query::{Names, Prompts, Queries};
use crate::subscription::{ErasedSubscription, Subscriptions};
use crate::{CommandState, Commands, TrimLevel};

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
    fn command_state(&self, command: &Self::Command) -> CommandState {
        let _ = command;
        CommandState::available()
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
    _type: PhantomData<fn() -> T>,
}

impl<T> Declare<T> {
    pub(crate) fn of_type() -> Declare<T> {
        Declare {
            reports_touched: false,
            names: Vec::new(),
            queries: None,
            prompts: None,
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
    pub fn names<K: 'static>(&mut self) -> &mut Declare<T>
    where
        T: Names<K>,
    {
        self.names.push(TypeId::of::<K>());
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
        T: Queries,
    {
        self.queries = Some(T::query_schemas);
        self
    }

    /// Says the type has a `#[prompts]` block (section 9.13).
    pub fn prompts(&mut self) -> &mut Declare<T>
    where
        T: Prompts,
    {
        self.prompts = Some(T::prompt_schemas);
        self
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
    fn subscriptions(&self) -> Vec<ErasedSubscription>;
    fn start(&self, core: CxCore) -> CxCore;
    fn trim(&mut self, level: TrimLevel);
    /// The commands of its group a key reaches without an offer.
    fn keyed(&self) -> Vec<crate::command::ErasedKeyed>;
    /// The type of its command group, which a test's `run` and a
    /// notification's button are sent by.
    fn group(&self) -> std::any::TypeId;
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

    fn subscriptions(&self) -> Vec<ErasedSubscription> {
        Component::subscriptions(self).erase(self.type_name())
    }

    fn trim(&mut self, level: TrimLevel) {
        Component::trim(self, level);
    }

    fn keyed(&self) -> Vec<crate::command::ErasedKeyed> {
        crate::command::erased_keyed::<T::Command>()
    }

    fn start(&self, core: CxCore) -> CxCore {
        let mut cx = Cx::new(core);
        Component::start(self, &mut cx);
        cx.into_core()
    }

    fn group(&self) -> std::any::TypeId {
        std::any::TypeId::of::<T::Command>()
    }

    #[cfg(any(test, feature = "unstable-dynamic"))]
    fn read_command(&self, command: &crate::dynamic::Command) -> Option<crate::command::Read> {
        crate::command::read::<T::Command>(command)
    }
}
