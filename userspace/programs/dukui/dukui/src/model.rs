// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Models: the data an app shares between components (section 8.8 of the
//! design).

use std::any::{Any, TypeId};
use std::cell::{Ref, RefCell, RefMut};
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

use dukui_actions_protocol::Arguments;

use crate::actions::ActsOn;
use crate::command::{AnyCommand, downcast};
use crate::component::Declare;
use crate::context::{self, Glance};
use crate::cx::{CxCore, ModelCx};
use crate::ids::ModelId;
use crate::query::Offering;
use crate::recording::kept::Unfit;
use crate::subscription::{ErasedSubscription, Subscriptions};
use crate::{CommandState, ModelCommands, Text, TrimLevel};

/// Plain data with commands of its own and a `run`: a component without a
/// view, which several components read.
pub trait Model: Sized + 'static {
    /// Its commands, which name it with `#[commands(model = ..)]`.
    type Command: ModelCommands<Model = Self>;

    /// The only place the model changes.
    fn run(&mut self, command: Self::Command, cx: &mut ModelCx<Self>);

    /// Puts each setting that is outside its range back to its default, and
    /// gives their names: `#[derive(Settings)]` writes it for a stored type.
    #[doc(hidden)]
    fn __hold_to_ranges(&mut self) -> Vec<&'static str> {
        Vec::new()
    }

    /// Whether a command can run now. Every command is available unless
    /// this says otherwise.
    fn command_state(&self, command: &Self::Command) -> CommandState {
        let _ = command;
        CommandState::available()
    }

    /// How a command reads to a person, as
    /// [`Component::describe`](crate::Component::describe) says. Nothing
    /// unless this says otherwise.
    fn describe(&self, command: &Self::Command) -> Option<Text> {
        let _ = command;
        None
    }

    /// What a command will read besides its arguments, as
    /// [`Component::acts_on`](crate::Component::acts_on) says. Nothing
    /// unless this says otherwise.
    fn acts_on(&self, command: &Self::Command, on: &mut ActsOn) {
        let _ = (command, on);
    }

    /// What the card of an AI client's query is to say besides its
    /// arguments, as [`Component::reads`](crate::Component::reads) says.
    /// Nothing unless this says otherwise.
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        let _ = (query, arguments, on);
    }

    /// Inputs that last as long as the state says. None unless this says
    /// otherwise.
    fn subscriptions(&self) -> Subscriptions<Self::Command> {
        Subscriptions::none()
    }

    /// Gives memory back, as `level` asks: caches and other things that
    /// can be made again, and nothing the person made or chose. Views that
    /// read the model are built again after it. Gives nothing back unless
    /// this says otherwise.
    fn trim(&mut self, level: TrimLevel) {
        let _ = level;
    }

    /// Called once: for the app's one model when the app starts, before
    /// its first window; for one made with [`Shared::new`] after the
    /// command that made it.
    fn start(&self, cx: &mut ModelCx<Self>) {
        let _ = cx;
    }

    /// Whether the model is ready for scripts, clients and queries: false
    /// while its data is still loading.
    fn ready(&self) -> bool {
        true
    }

    /// What this model offers besides its commands (section 9.14).
    fn declare(d: &mut Declare<Self>) {
        let _ = d;
    }
}

impl<T: Model> Declare<T> {
    /// Says the model names every key it changes with `cx.touched(key)`,
    /// and `cx.touched_all()` when everything may have changed: a command
    /// that names no key then changed nothing. Its `changes` and
    /// `changed_keys` subscribers hear nothing, and no view that reads the
    /// model is described again, so a command that changes anything a view
    /// shows, such as why a save failed, names a key too.
    pub fn reports_touched(&mut self) -> &mut Declare<T> {
        self.reports_touched = true;
        self
    }
}

/// A handle to a model. Clones share it; the app's one model of a type
/// lasts as long as the app, and one made with [`Shared::new`] as long as
/// its last handle.
pub struct Shared<T>(Rc<ModelCell<T>>);

pub(crate) struct ModelCell<T> {
    id: ModelId,
    state: RefCell<T>,
}

impl<T> Drop for ModelCell<T> {
    fn drop(&mut self) {
        context::model_ended(self.id);
    }
}

impl<T: Model> Shared<T> {
    /// A model that is not the app's one of its type: a document's draft,
    /// an account's mailbox. In a running app its `start` runs and its
    /// subscriptions open right after the command, the window's opening
    /// or the `start` that made it, before the views; it ends when its
    /// last handle goes.
    #[must_use]
    pub fn new(model: T) -> Shared<T> {
        let shared = Shared(Rc::new(ModelCell { id: ModelId::new(), state: RefCell::new(model) }));
        if context::is_running() {
            let weak: std::rc::Weak<dyn AnyModel> = Rc::downgrade(&shared.0) as _;
            context::model_born(weak);
        }
        shared
    }

    /// The app's one model of this type.
    ///
    /// # Panics
    ///
    /// If the app made none, or outside a running app: the message names
    /// the type and the call to add to `main`. A model that holds another is
    /// made while the app runs, so `main` gives it with
    /// [`App::model_with`](crate::App::model_with).
    #[must_use]
    pub fn of_app() -> Shared<T> {
        let Some(cell) = context::app_model(TypeId::of::<T>())
            .and_then(|cell| cell.downcast::<ModelCell<T>>().ok())
        else {
            assert!(
                context::is_running(),
                "the app has no model of type {} yet, as it does not run. A model that holds \
                 another one is not made for `.model(..)`: give it with `.model_with(|| ..)`, \
                 after the one it holds, which makes it once the app runs",
                std::any::type_name::<T>()
            );
            panic!(
                "the app has no model of type {0}: add `.model(..)` or `.model_with(..)` for it to `App::new` \
                 in main, or hand the component a `Shared<{0}>` made with `Shared::new`",
                std::any::type_name::<T>()
            )
        };
        Shared(cell)
    }

    /// Reads the model, noting the read so a view that reads it is
    /// described again after the model's next change.
    ///
    /// # Panics
    ///
    /// If the model's own `run` is running, as when a model reads itself
    /// through a handle it holds.
    #[must_use]
    pub fn get(&self) -> Read<'_, T> {
        context::note_read(self.0.id);
        Read(self.0.state())
    }

    /// Reads the model for a view that shows only what `by` gives of it:
    /// the view is described again once `by` gives another value, and not
    /// after each change of the model. Whatever else the view reads there it
    /// shows as it was, so `by` gives all that the view needs, or a number
    /// that the model raises whenever something of that changes. Anywhere
    /// but in a view it reads as [`get`](Shared::get) does. For a view that
    /// a profile shows is described over and over for nothing.
    ///
    /// # Panics
    ///
    /// As [`get`](Shared::get) does.
    #[must_use]
    pub fn get_by<R: PartialEq + 'static>(&self, by: impl Fn(&T) -> R + 'static) -> Read<'_, T> {
        let state = self.0.state();
        if context::notes_reads() {
            let (cell, given) = (Rc::downgrade(&self.0), by(&state));
            let is_same = move || cell.upgrade().is_none_or(|cell| by(&cell.state()) == given);
            context::note_glance(Glance::new(self.0.id, is_same));
        }
        Read(state)
    }

    pub(crate) fn id(&self) -> ModelId {
        self.0.id
    }

    /// The model, for the runtime of an app that it was made before.
    #[cfg(feature = "testing")]
    pub(crate) fn untyped(&self) -> Rc<dyn AnyModel> {
        Rc::clone(&self.0) as _
    }

    /// The model, for a change outside its own `run`: a document's edit,
    /// which the runtime is told of apart.
    ///
    /// # Panics
    ///
    /// While the model is read, or its own `run` is running.
    pub(crate) fn change(&self) -> RefMut<'_, T> {
        self.0.state_mut()
    }

    /// Copies the model, for its stored file.
    pub(crate) fn copy(&self) -> T
    where
        T: Clone,
    {
        self.0.state().clone()
    }

    /// Has the model hold `value`, which its stored file has.
    pub(crate) fn set(&self, value: T) {
        *self.0.state_mut() = value;
    }

    /// The app's own model, made when the app starts.
    pub(crate) fn of_app_value(model: T) -> (Shared<T>, Rc<dyn AnyModel>) {
        let cell = Rc::new(ModelCell { id: ModelId::new(), state: RefCell::new(model) });
        context::add_app_model(TypeId::of::<T>(), Rc::clone(&cell) as Rc<dyn Any>);
        (Shared(Rc::clone(&cell)), cell)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Shared<T> {
        Shared(Rc::clone(&self.0))
    }
}

impl<T> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Shared<{}>", std::any::type_name::<T>())
    }
}

/// A model read with [`Shared::get`]: it derefs to the model.
pub struct Read<'a, T>(Ref<'a, T>);

impl<T> Deref for Read<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

/// A model whose type the runtime does not know.
pub(crate) trait AnyModel: 'static {
    fn id(&self) -> ModelId;
    fn type_name(&self) -> &'static str;
    fn reports_touched(&self) -> bool;
    fn run(&self, command: Box<dyn AnyCommand>, core: CxCore) -> CxCore;
    fn command_state(&self, command: &dyn AnyCommand) -> CommandState;
    fn describe(&self, command: &dyn AnyCommand) -> Option<Text>;
    fn acts_on(&self, command: &dyn AnyCommand, on: &mut ActsOn);
    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn);
    fn offering(&self) -> Offering;
    /// Calls `look` with the model itself.
    fn look(&self, look: &mut dyn FnMut(&dyn Any));
    fn subscriptions(&self) -> Vec<ErasedSubscription>;
    fn start(&self, core: CxCore) -> CxCore;
    fn trim(&self, level: TrimLevel);
    /// The commands of its group a key reaches without an offer.
    fn keyed(&self) -> Vec<crate::command::ErasedKeyed>;

    /// The group's commands that take a value a query lists.
    fn asked(&self) -> Vec<crate::command::ErasedAsked>;
    /// The type of its command group, which a test's `run` is sent by.
    fn group(&self) -> std::any::TypeId;
    /// Whether it can take a client's call ([`Model::ready`]).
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

impl<T: Model> ModelCell<T> {
    fn state_mut(&self) -> RefMut<'_, T> {
        self.state.try_borrow_mut().unwrap_or_else(|_| {
            panic!("{} runs a command while it is read", std::any::type_name::<T>())
        })
    }

    fn state(&self) -> Ref<'_, T> {
        self.state.try_borrow().unwrap_or_else(|_| {
            panic!("{} is read while its own command runs", std::any::type_name::<T>())
        })
    }
}

impl<T: Model> AnyModel for ModelCell<T> {
    fn id(&self) -> ModelId {
        self.id
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn reports_touched(&self) -> bool {
        let mut declared = Declare::of_type();
        T::declare(&mut declared);
        declared.reports_touched
    }

    fn run(&self, command: Box<dyn AnyCommand>, core: CxCore) -> CxCore {
        let mut cx = ModelCx::new(core);
        self.state_mut().run(downcast(command), &mut cx);
        cx.into_core()
    }

    fn command_state(&self, command: &dyn AnyCommand) -> CommandState {
        match command.as_any().downcast_ref::<T::Command>() {
            Some(command) => self.state().command_state(command),
            None => {
                unreachable!("a {} was asked about in {}", command.group_name(), self.type_name())
            }
        }
    }

    fn describe(&self, command: &dyn AnyCommand) -> Option<Text> {
        self.state().describe(command.as_any().downcast_ref()?)
    }

    fn acts_on(&self, command: &dyn AnyCommand, on: &mut ActsOn) {
        if let Some(command) = command.as_any().downcast_ref() {
            self.state().acts_on(command, on);
        }
    }

    fn reads(&self, query: &str, arguments: &Arguments, on: &mut ActsOn) {
        self.state().reads(query, arguments, on);
    }

    fn offering(&self) -> Offering {
        let mut declare = Declare::of_type();
        T::declare(&mut declare);
        declare.offering()
    }

    fn look(&self, look: &mut dyn FnMut(&dyn Any)) {
        look(&*self.state());
    }

    fn trim(&self, level: TrimLevel) {
        self.state_mut().trim(level);
    }

    fn subscriptions(&self) -> Vec<ErasedSubscription> {
        self.state().subscriptions().erase(self.type_name())
    }

    fn keyed(&self) -> Vec<crate::command::ErasedKeyed> {
        crate::command::erased_keyed::<T::Command>()
    }

    fn asked(&self) -> Vec<crate::command::ErasedAsked> {
        crate::command::erased_asked::<T::Command>()
    }

    fn start(&self, core: CxCore) -> CxCore {
        let mut cx = ModelCx::new(core);
        self.state().start(&mut cx);
        cx.into_core()
    }

    fn group(&self) -> std::any::TypeId {
        std::any::TypeId::of::<T::Command>()
    }

    fn is_ready(&self) -> bool {
        self.state().ready()
    }

    fn read_called(
        &self,
        id: &str,
        arguments: &dukui_actions_protocol::Arguments,
    ) -> Option<Result<Box<dyn AnyCommand>, String>> {
        crate::command::read_called::<T::Command>(id, arguments)
    }

    fn read_down(&self, id: &str, kept: &serde_json::Value) -> Result<Box<dyn AnyCommand>, Unfit> {
        <T::Command as crate::Commands>::read_down(id, kept)
            .map(|command| Box::new(command) as Box<dyn AnyCommand>)
    }

    #[cfg(any(test, feature = "unstable-dynamic"))]
    fn read_command(&self, command: &crate::dynamic::Command) -> Option<crate::command::Read> {
        crate::command::read::<T::Command>(command)
    }
}
