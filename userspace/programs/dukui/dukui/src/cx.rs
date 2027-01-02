// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Cx` and `ModelCx`: how `run` and `start` cause anything outside the
//! state (section 8.4 of the design).
//!
//! `run` never waits. Every call here records what it asks for, and the
//! runtime applies it after `run` returns, in the batch's order: the
//! commands queued run before the views, the undo step is recorded, the
//! views are rebuilt, focus, reveal and scroll_to apply to the rebuilt
//! views, and the rest after the frame, sounds and haptics among them.
//! `now`, `new_id`, `random`, `origin` and `sending_from` act at once.

use std::any::{Any, TypeId};
use std::cell::OnceCell;
use std::fmt;
use std::future::Future;
use std::hash::Hash;
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use dukui_platform::shell::ShellRequest;
use futures_core::Stream;
use serde::Serialize;

use crate::bar::{BASE, BarAsk};
use crate::capture::CaptureAsk;
use crate::chain::{Chain, DialogKind};
use crate::clipboard::{self, Calls, ClipboardData, DataKind, PasteError};
use crate::command::{AnyCommand, Returns};
use crate::context;
use crate::document::{Document, ToOpen};
use crate::drag::DropData;
use crate::emoji::Pick;
use crate::feedback::{Feedback, Haptic, Sound};
use crate::file::FileRef;
use crate::find_window::WindowAsk;
use crate::global_shortcuts::Proposal;
use crate::host::MadeWindow;
use crate::i18n::pieces;
use crate::ids::{Address, ModelId};
use crate::key::{ElementKey, ModelKey};
use crate::layout::{Edge, Point};
use crate::log;
use crate::model::{Model, Shared};
use crate::notification::NotifyCall;
use crate::part::Part;
use crate::permission::PermissionCall;
use crate::print::PrintOutcome;
use crate::rng::Rng;
use crate::runtime::{Ask, By, PrintAsk};
use crate::sign_in::SignInCall;
use crate::stored::{self, StoredFile, Turn};
use crate::task::{Handing, Inbox, MadeIn, Progress, Sender, Spawning, TaskRecord};
use crate::time::{Date, settings::time_settings};
use crate::verify::{Verified, VerifyAsk, VerifyRequest};
use crate::window::{IntoWindow, MakeRoot, UniqueKey, WindowCall, WindowId};
use crate::{
    Commands, Component, DateTime, FileError, NewId, Origin, Priority, Reason, Report, Text, Url,
};

/// An address that a `run` or a `start` opens outside the app.
pub(crate) struct OutsideLink {
    pub(crate) url: Url,
    /// Whether the person followed it in a web page.
    pub(crate) followed: bool,
}

/// What a `cx` holds for one `run` or `start`, and what it gathers.
pub(crate) struct CxCore {
    pub(crate) me: Address,
    pub(crate) chain: Arc<Chain>,
    /// The ID of the command running; `None` in `start`.
    pub(crate) command: Option<&'static str>,
    pub(crate) returns: Option<Returns>,
    pub(crate) now: DateTime,
    /// The clock of spans as the batch began.
    pub(crate) steady: std::time::Duration,
    pub(crate) rng: Rng,
    /// The priority of the tasks spawned here that ask for none.
    pub(crate) priority: Priority,
    pub(crate) inbox: Arc<Inbox>,
    /// The owner's life, which its senders read.
    pub(crate) life: Arc<AtomicBool>,

    pub(crate) outgoing: Vec<Outgoing>,
    pub(crate) apart: Vec<Box<dyn AnyCommand>>,
    pub(crate) undo: Vec<Box<dyn AnyCommand>>,
    pub(crate) reply: Option<Box<dyn Any>>,
    pub(crate) failed: Option<Text>,
    pub(crate) touched: Vec<ModelKey>,
    pub(crate) touched_all: bool,
    /// The keys among those touched whose items are gone.
    pub(crate) removed: Vec<ModelKey>,
    pub(crate) ui: Vec<UiCall>,
    /// Whether the command says that it changed nothing that shows.
    pub(crate) keeps_view: bool,
    pub(crate) tasks: Vec<TaskRecord>,
    /// Each `cancel`, after how many of `tasks` it was asked.
    pub(crate) cancels: Vec<(usize, ElementKey, Option<Text>)>,
    pub(crate) progress: Vec<Report>,
    /// The sounds and haptics asked for, in order, which the runtime
    /// hands to the window host after the frame.
    pub(crate) feedback: Vec<Feedback>,
    /// The copies and pastes asked for, which the runtime carries out.
    pub(crate) clipboard: Calls,
    /// The commands proposed as global shortcuts.
    pub(crate) shortcuts: Vec<Proposal>,
    /// The addresses to open outside the app.
    pub(crate) links: Vec<OutsideLink>,
    /// What the desktop asks of the window server.
    pub(crate) shell_asks: Vec<ShellRequest>,
    /// What was asked about the windows of other programs.
    pub(crate) window_asks: Vec<WindowAsk>,
    /// What docd is to ask an administrator or a program of the system.
    pub(crate) administrator_asks: Vec<crate::runtime::administrator::Asks>,
    /// What was asked of the permissions and of Settings.
    pub(crate) permission_calls: Vec<PermissionCall>,
    /// Why something that a client or a page asked for does not come: it is
    /// the person's alone to ask for.
    pub(crate) unopened: Option<Text>,
    /// The kinds of permission asked for, those answered at once included,
    /// for a test to read.
    #[cfg(feature = "testing")]
    pub(crate) permissions_asked: Vec<crate::PermissionKind>,
    /// The notifications posted and withdrawn, in order.
    pub(crate) notices: Vec<NotifyCall>,
    /// The sign-ins asked for.
    pub(crate) sign_ins: Vec<SignInCall>,
    /// Where the senders made here read what the chain had met, once the
    /// command ended; none was made in most.
    pub(crate) handing: OnceCell<Handing>,
}

/// What a `cx` needs for the tasks it spawns: the runtime's inbox, the
/// owner's life, and the priority its chain gives.
pub(crate) struct TaskSeam {
    pub(crate) priority: Priority,
    pub(crate) inbox: Arc<Inbox>,
    pub(crate) life: Arc<AtomicBool>,
}

impl CxCore {
    /// Records `inverse` in the step, unless it carries a secret.
    fn undo_with(&mut self, inverse: Box<dyn AnyCommand>) {
        if inverse.attributes().secret {
            return crate::log::bug(format_args!(
                "{} carries a secret, so no undo step takes it. Undo with a command that carries \
                 none, and ask the person again for what they typed.",
                inverse.id()
            ));
        }
        self.undo.push(inverse);
    }

    pub(crate) fn new(
        me: Address,
        chain: Arc<Chain>,
        now: DateTime,
        rng: Rng,
        seam: TaskSeam,
    ) -> CxCore {
        let TaskSeam { priority, inbox, life } = seam;
        CxCore {
            me,
            chain,
            command: None,
            returns: None,
            now,
            steady: std::time::Duration::ZERO,
            rng,
            priority,
            inbox,
            life,
            outgoing: Vec::new(),
            apart: Vec::new(),
            undo: Vec::new(),
            reply: None,
            failed: None,
            touched: Vec::new(),
            touched_all: false,
            removed: Vec::new(),
            ui: Vec::new(),
            keeps_view: false,
            tasks: Vec::new(),
            cancels: Vec::new(),
            progress: Vec::new(),
            feedback: Vec::new(),
            clipboard: Calls::default(),
            shortcuts: Vec::new(),
            links: Vec::new(),
            shell_asks: Vec::new(),
            window_asks: Vec::new(),
            administrator_asks: Vec::new(),
            permission_calls: Vec::new(),
            unopened: None,
            #[cfg(feature = "testing")]
            permissions_asked: Vec::new(),
            notices: Vec::new(),
            sign_ins: Vec::new(),
            handing: OnceCell::new(),
        }
    }

    /// The command asked for what only the person may, in a chain that a
    /// client or a page began. The log that the actions service keeps calls
    /// it `dialog`, and the client is answered with the message `why`.
    pub(crate) fn for_the_person(&mut self, dialog: &str, why: &'static str) {
        self.chain.note_unopened(dialog);
        self.unopened.get_or_insert_with(|| Text::message(why));
    }

    fn spawn<C: Commands>(&mut self, task: TaskRecord) -> Spawning<'_, C> {
        let index = self.tasks.len();
        self.tasks.push(task);
        Spawning::new(&mut self.tasks[index])
    }

    /// The core for running the command `command`.
    pub(crate) fn running(mut self, command: &dyn AnyCommand) -> CxCore {
        let attributes = command.attributes();
        self.command = Some(command.id());
        self.returns = attributes.returns;
        self.clipboard.running(attributes.standard);
        self
    }

    fn what(&self) -> &'static str {
        self.command.unwrap_or("start")
    }

    /// What the sends of a sender made here take from this command.
    fn made_in(&self) -> MadeIn {
        if self.chain.leaves_marks() {
            MadeIn::Chain(Arc::clone(&self.chain))
        } else if *self.chain.origin() == Origin::App {
            MadeIn::App(Arc::clone(self.handing.get_or_init(Handing::default)))
        } else {
            MadeIn::Person
        }
    }

    fn queue(&mut self, to: Address, command: Box<dyn AnyCommand>) -> usize {
        self.outgoing.push(Outgoing { to, command, then: None });
        self.outgoing.len() - 1
    }

    fn reply(&mut self, value: Box<dyn Any>, type_id: TypeId, type_name: &'static str) {
        let what = self.what();
        // A later command, as the one a task ends in, replies for the first.
        let wrong = match self.returns.or(self.chain.returns()) {
            None => Some(format!(
                "{what} replied, but neither it nor the command its chain began with is marked \
                 `returns`"
            )),
            Some(returns) if returns.id() != type_id => {
                Some(format!("{what} returns {}, but replied with {type_name}", returns.name()))
            }
            Some(_) if self.reply.is_some() => Some(format!("{what} replied twice")),
            Some(_) => None,
        };
        match wrong {
            Some(problem) => log::bug(format_args!("{problem}; the reply is dropped")),
            None => self.reply = Some(value),
        }
    }

    fn fail(&mut self, reason: Text) {
        if self.failed.is_none() {
            self.failed = Some(reason);
        }
    }
}

/// A command `run` queued for a component, a part or a model.
pub(crate) struct Outgoing {
    pub(crate) to: Address,
    pub(crate) command: Box<dyn AnyCommand>,
    pub(crate) then: Option<Then>,
}

/// How a `.then` turns the end of a command into a command for its sender.
pub(crate) struct Then {
    pub(crate) expects: TypeId,
    pub(crate) expects_name: &'static str,
    pub(crate) make: MakeAnswer,
}

/// Makes the sender's command from how a command ended.
pub(crate) type MakeAnswer = Box<dyn FnOnce(Result<Box<dyn Any>, Text>) -> Box<dyn AnyCommand>>;

/// A window call that applies to the rebuilt views (step 4 of the batch).
#[derive(Debug)]
pub(crate) enum UiCall {
    Focus(ElementKey),
    /// As near as it takes, or to the top of the list.
    Reveal {
        list: ElementKey,
        key: ElementKey,
        to_top: bool,
    },
    /// To the edge of the scroll itself, or with none so far that the
    /// element shows in what scrolls around it.
    ScrollTo {
        name: ElementKey,
        edge: Option<Edge>,
    },
    EditRow {
        list: ElementKey,
        key: ElementKey,
    },
    /// With the point of the window to open it at, if it is not to open as
    /// the Menu key opens it.
    ShowMenu(ElementKey, Option<Point>),
    /// Record what the element draws, for its picture.
    Picture(ElementKey, picture::Take),
    Announce(Text),
    PickEmoji(Pick),
    Verify(Box<VerifyAsk>),
    Capture(Box<CaptureAsk>),
    Choose(Box<Ask>, By),
    Chosen(Vec<FileRef>, Option<PathBuf>),
    Print(Box<PrintAsk>),
    PrintDone(PrintOutcome),
    /// Atlas shows this file in the folder around it.
    ShowInFolder(FileRef),
    Bar(BarAsk),
    Window(WindowCall),
}

impl UiCall {
    /// The element name the call needs in the rebuilt view, if it needs
    /// one.
    pub(crate) fn name(&self) -> Option<&ElementKey> {
        match self {
            UiCall::Focus(name)
            | UiCall::Reveal { list: name, .. }
            | UiCall::ScrollTo { name, .. }
            | UiCall::EditRow { list: name, .. }
            | UiCall::ShowMenu(name, _)
            | UiCall::Picture(name, _) => Some(name),
            UiCall::Announce(_)
            | UiCall::Choose(..)
            | UiCall::Chosen(..)
            | UiCall::Print(_)
            | UiCall::PrintDone(_)
            | UiCall::ShowInFolder(_)
            | UiCall::PickEmoji(_)
            | UiCall::Verify(_)
            | UiCall::Capture(_)
            | UiCall::Bar(_)
            | UiCall::Window(_) => None,
        }
    }

    /// Whether `newer`, made while the window was hidden too, leaves this
    /// call nothing to do once the window shows.
    pub(crate) fn is_replaced_by(&self, newer: &UiCall) -> bool {
        match (self, newer) {
            (UiCall::Focus(_), UiCall::Focus(_))
            | (UiCall::ShowMenu(..), UiCall::ShowMenu(..))
            | (UiCall::Announce(_), UiCall::Announce(_))
            | (UiCall::Bar(_), UiCall::Bar(_)) => true,
            (UiCall::Reveal { list: of, .. }, UiCall::Reveal { list, .. })
            | (UiCall::EditRow { list: of, .. }, UiCall::EditRow { list, .. }) => of == list,
            // An element is brought into sight in what is around it, and
            // to an edge of its own.
            (UiCall::ScrollTo { name: of, edge: to }, UiCall::ScrollTo { name, edge }) => {
                of == name && to.is_some() == edge.is_some()
            }
            _ => false,
        }
    }
}

/// Something a command can be sent to with `cx.send`: a model's handle or
/// a part.
pub trait Recipient {
    /// The commands it takes.
    type Command: Commands;

    /// Where its commands go.
    #[doc(hidden)]
    fn destination(&self) -> Destination;
}

/// Where a [`Recipient`]'s commands go.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Destination(pub(crate) Address);

impl<M: Model> Recipient for Shared<M> {
    type Command = M::Command;

    fn destination(&self) -> Destination {
        Destination(Address::Model(self.id()))
    }
}

impl<P: Component> Recipient for Part<P> {
    type Command = P::Command;

    fn destination(&self) -> Destination {
        Destination(Address::Instance(self.id()))
    }
}

/// A command `cx.send` queued, which `.then` may ask to hear the end of.
pub struct Sending<'a, C> {
    core: &'a mut CxCore,
    index: usize,
    _sender: PhantomData<fn() -> C>,
}

impl<C: Commands> Sending<'_, C> {
    /// Turns how the command ended into a command for the sender: `make`
    /// gets `Ok` with the reply of a command that `returns` a value, or
    /// `Ok(())` for one that does not, and `Err(reason)` when
    /// `command_state` refused it or it failed. It runs before the views,
    /// in the sender's chain.
    pub fn then<V: 'static>(self, make: impl FnOnce(Result<V, Text>) -> C + 'static) {
        let then = Then {
            expects: TypeId::of::<V>(),
            expects_name: std::any::type_name::<V>(),
            make: Box::new(move |result: Result<Box<dyn Any>, Text>| {
                let result = result.and_then(|value| {
                    // The runtime checked the type before calling this.
                    value.downcast::<V>().map(|value| *value).map_err(|_| crate::text::no_answer())
                });
                Box::new(make(result)) as Box<dyn AnyCommand>
            }),
        };
        self.core.outgoing[self.index].then = Some(then);
    }
}

/// The calls a component's `cx` and a model's `cx` share.
macro_rules! shared_calls {
    ($owner:ident, $bound:path) => {
        impl<T: $bound> $owner<T> {
            pub(crate) fn new(core: CxCore) -> $owner<T> {
                $owner { core, _owner: PhantomData }
            }

            pub(crate) fn into_core(self) -> CxCore {
                self.core
            }

            /// Runs `command` in this component or model after this one,
            /// in the same chain and the same undo step, before the views.
            pub fn run_next(&mut self, command: T::Command) {
                let me = self.core.me;
                self.core.queue(me, Box::new(command));
            }

            /// Runs `command` here in a new chain of the app's own, after
            /// the frame, as a subscription's command arrives: for work the
            /// app does on its own after this command, such as the next
            /// send of a queue a client's command added to.
            ///
            /// The new chain is held to what this one is (section 8.4). In a
            /// client's or a page's chain it carries their mark, and runs no
            /// command the person would be asked about apart from the first
            /// one. In a chain of the app's own it has met the marks this
            /// one met when `command` has arguments, which may hold what
            /// this one read; one with none takes nothing along, so a queue
            /// goes on past an item that was held back.
            pub fn run_apart(&mut self, command: T::Command) {
                self.core.apart.push(Box::new(command));
            }

            /// Sends `command` to a model or a part after this one, in the
            /// same chain and undo step, before the views. It is checked
            /// by the recipient's `command_state` like any command.
            pub fn send<R: Recipient>(&mut self, to: &R, command: R::Command) -> Sending<'_, T::Command> {
                let index = self.core.queue(to.destination().0, Box::new(command));
                Sending { core: &mut self.core, index, _sender: PhantomData }
            }

            /// Records `inverse`, the command that undoes this one's
            /// change. Everything one command and the commands it sends
            /// record is one undo step; a command that fails records none.
            ///
            /// # Panics
            ///
            /// In a debug build, if `inverse` carries a
            /// [`Secret`](crate::Secret), which the window's history would
            /// hold long after it was used. A release build logs it and
            /// records nothing.
            pub fn undo(&mut self, inverse: T::Command) {
                self.core.undo_with(Box::new(inverse));
            }

            /// Answers whoever sent this command, which is marked
            /// `returns`: a sender's `.then`, a script or a client. A script
            /// or a client may also be answered by a later command, such as
            /// the internal one that a task of the marked command ends in.
            ///
            /// # Panics
            ///
            /// In a debug build, if neither this command nor the first of its
            /// chain is marked `returns`, if that returns another type, or if
            /// the command has replied already.
            pub fn reply<V: Send + 'static>(&mut self, value: V) {
                self.core.reply(Box::new(value), TypeId::of::<V>(), std::any::type_name::<V>());
            }

            /// Ends this command as failed, for `reason`, a whole sentence
            /// a person reads ("The disk is full."). Nothing it recorded
            /// becomes an undo step, and whoever waits on it learns why.
            pub fn fail(&mut self, reason: impl Reason) {
                self.core.fail(reason.reason());
            }

            /// The instant the current batch began, the same for every
            /// command of the batch.
            ///
            /// It is the computer's clock, which the person or the network
            /// sets, forward and back: right for the date of a note, and wrong
            /// for how long something took or is to last. For how long it took
            /// compare two of [`steady`](Self::steady); for a thing to happen
            /// after a while give `subscriptions` an [`after`](crate::after)
            /// or an [`every`](crate::every).
            #[must_use]
            pub fn now(&self) -> DateTime {
                self.core.now
            }

            /// The instant the current batch began on a clock that only goes
            /// forward, which nobody sets: what one of them takes from a
            /// later one is how long went by between their batches, such as
            /// the time a game took. It counts from a start that says
            /// nothing, so it is not kept beyond the app's run. In a test
            /// [`TestApp::advance`](crate::testing::TestApp::advance) moves
            /// it and [`TestApp::set_now`](crate::testing::TestApp::set_now)
            /// does not.
            #[must_use]
            pub fn steady(&self) -> std::time::Duration {
                self.core.steady
            }

            /// The person's local date at the instant the current batch
            /// began: what `system::today()` gives a view in the same
            /// frame.
            #[must_use]
            pub fn today(&self) -> Date {
                self.core.now.date_in(time_settings().zone())
            }

            /// What `text` says in the person's language, for a name the app
            /// writes down, such as that of a new folder. What a person
            /// reads in a window stays a [`Text`], which follows the
            /// language.
            #[must_use]
            pub fn words(&self, text: &Text) -> String {
                pieces::without_isolates(&pieces::current().0.format(text))
            }

            /// A new random ID, from DukUI's generator.
            #[must_use]
            pub fn new_id<I: NewId>(&mut self) -> I {
                I::from_random(self.core.rng.next_u128())
            }

            /// A random number from DukUI's generator, to seed anything
            /// the app draws by chance.
            #[must_use]
            pub fn random(&mut self) -> u64 {
                self.core.rng.next_u64()
            }

            /// Plays `sound` after the frame that shows this command's
            /// change.
            pub fn play_sound(&mut self, sound: Sound) {
                self.core.feedback.push(Feedback::Sound(sound));
            }

            /// Gives the tap `haptic` on a touchpad or a pen that can,
            /// after the frame that shows this command's change.
            pub fn haptic(&mut self, haptic: Haptic) {
                self.core.feedback.push(Feedback::Haptic(haptic));
            }

            /// Shows `count` on the app's taskbar button, such as unread
            /// mail, until a call with `None` or the app quits; the taskbar
            /// shows "99+" past 99. It does nothing where the window server
            /// has no taskbar to tell. `TestApp::badge` reads it.
            pub fn set_badge(&mut self, count: Option<u32>) {
                context::set_badge(count);
            }

            /// Has the app's taskbar button ask for attention, without
            /// taking the focus, until the person comes to the app; while
            /// one of the app's windows is active it does nothing, and
            /// nothing where the window server has no taskbar to tell.
            /// `TestApp::attention` reads it.
            pub fn request_attention(&mut self) {
                context::request_attention();
            }

            /// Puts `data` on the clipboard, after this command. It copies
            /// only what the person asked: in a chain begun by a client or
            /// a page, or one that such a chain set going, it does nothing,
            /// and in the app's own it copies only within a second of the
            /// person's real input. The log names the command when it does
            /// nothing.
            pub fn copy(&mut self, data: ClipboardData) {
                let what = self.core.what();
                self.core.clipboard.copy(&self.core.chain, what, data);
            }

            /// Asks for the clipboard's data in the first of `kinds` it
            /// holds, and sends it back as the command `make` builds from
            /// it (from the `Result` itself, or from what it converts into,
            /// as `cx.spawn` takes a task's output), since reading another
            /// app's clipboard may take time.
            /// It answers only because the person pasted: in a chain the
            /// person's input began, or in the standard Paste. Anywhere
            /// else `make` gets `Err(PasteError::NotAsked)` and the log
            /// names the command.
            pub fn paste<V>(
                &mut self,
                kinds: &[DataKind],
                make: impl FnOnce(V) -> T::Command + 'static,
            ) where
                Result<ClipboardData, PasteError>: Into<V>,
            {
                let what = self.core.what();
                let origin = self.core.chain.origin().clone();
                match self.core.clipboard.paste(&origin, what, kinds) {
                    Some(answer) => {
                        let work = move || clipboard::read(&answer);
                        self.core.spawn::<T::Command>(TaskRecord::closure(
                            false,
                            move |_| work(),
                            make,
                            false,
                        ));
                    }
                    None => self.run_next(make(Err(PasteError::NotAsked).into())),
                }
            }

            /// Proposes the key `command` names in its `global_shortcut`
            /// (section 9.9) to work from anywhere, in any program. The
            /// window server asks the person once, and the person may
            /// choose another key or none. A press of the key sends
            /// `command` here with the person as its origin. A command
            /// that names no `global_shortcut` is not proposed, and the
            /// log says so. Proposing it again proposes it again.
            pub fn global_shortcut(&mut self, command: T::Command) {
                let to = self.core.me;
                let press = Box::new(command);
                self.core.shortcuts.push(Proposal { to, press, release: None });
            }

            /// Proposes the key of a command that is held, as push to talk
            /// is: `make(true)` is sent here when the key goes down, and
            /// `make(false)` when it, or one of its modifiers, is let go.
            /// `make(true)` names the `global_shortcut`, as
            /// [`global_shortcut`](Self::global_shortcut) takes it.
            pub fn global_shortcut_held(&mut self, make: impl Fn(bool) -> T::Command) {
                let to = self.core.me;
                let (press, release) = (Box::new(make(true)), Box::new(make(false)));
                self.core.shortcuts.push(Proposal { to, press, release: Some(release) });
            }

            /// Who began the chain this command belongs to.
            #[must_use]
            pub fn origin(&self) -> &Origin {
                self.core.chain.origin()
            }

            /// The app that the client is or runs in whose call began the
            /// chain, as the system knows it: none for another program, and
            /// for a chain that no client's call began. Only a program of
            /// the system is told. What it does for an app beyond its
            /// sandbox it holds to what that app may do itself.
            #[must_use]
            pub fn client_app(&self) -> Option<&crate::ClientApp> {
                self.core.chain.call()?.client.app.as_ref()
            }

            /// What tells the AI client whose call this command belongs to
            /// from every other for good, for notes of who changed what: the
            /// name in [`origin`](Self::origin) may be another client's too.
            /// None for what no client's call set going, and for a
            /// call from an older system, which has no such word.
            #[must_use]
            pub fn client_key(&self) -> Option<&str> {
                let call = self.core.chain.call()?;
                Some(call.client.key.as_str()).filter(|key| !key.is_empty())
            }

            /// The serial under which the window server does what the
            /// command said the desktop is to do
            /// ([`ActsOn::act`](crate::ActsOn::act)), once. The desktop's own
            /// app has one for a client's call that it said acts for, and
            /// nothing else has any.
            #[must_use]
            pub fn may_act(&self) -> Option<NonZeroU32> {
                self.core.chain.call().and_then(|call| call.may_act)
            }

            /// Runs `future` on DukUI's async runtime, after the frame
            /// that shows this command's change (at once in `start`), and
            /// sends its output back here as the command `make` builds
            /// from it, or from anything the output converts into with
            /// `Into`, as a `Carried<T>` field takes a `T`. The future
            /// is `Send + 'static`: what it uses moves into it.
            ///
            /// The task is canceled when the component or model that spawned
            /// it ends and when the app quits, unless it has
            /// [`latest`](crate::Spawning::latest).
            pub fn spawn<F, V>(
                &mut self,
                future: F,
                make: impl FnOnce(V) -> T::Command + 'static,
            ) -> Spawning<'_, T::Command>
            where
                F: Future + Send + 'static,
                F::Output: Into<V> + Send + 'static,
            {
                self.core.spawn(TaskRecord::future(move |_| future, make, false))
            }

            /// As [`spawn`](Self::spawn), with the future made by `work`
            /// from the task's `Progress`, through which it reports.
            pub fn spawn_with_progress<W, F, V>(
                &mut self,
                work: W,
                make: impl FnOnce(V) -> T::Command + 'static,
            ) -> Spawning<'_, T::Command>
            where
                W: FnOnce(Progress) -> F + 'static,
                F: Future + Send + 'static,
                F::Output: Into<V> + Send + 'static,
            {
                self.core.spawn(TaskRecord::future(work, make, true))
            }

            /// Runs `work`, which computes, on the app's CPU pool, and
            /// sends its output back as [`spawn`](Self::spawn) does.
            pub fn spawn_compute<W, O, V>(
                &mut self,
                work: W,
                make: impl FnOnce(V) -> T::Command + 'static,
            ) -> Spawning<'_, T::Command>
            where
                W: FnOnce() -> O + Send + 'static,
                O: Into<V> + Send + 'static,
            {
                self.core.spawn(TaskRecord::closure(true, move |_| work(), make, false))
            }

            /// As [`spawn_compute`](Self::spawn_compute), with the task's
            /// `Progress`, which also says when it was canceled.
            pub fn spawn_compute_with_progress<W, O, V>(
                &mut self,
                work: W,
                make: impl FnOnce(V) -> T::Command + 'static,
            ) -> Spawning<'_, T::Command>
            where
                W: FnOnce(Progress) -> O + Send + 'static,
                O: Into<V> + Send + 'static,
            {
                self.core.spawn(TaskRecord::closure(true, work, make, true))
            }

            /// Runs `work`, which waits in the kernel (a file, a service
            /// call that blocks, a library doing its own input and
            /// output), on the app's blocking pool, and sends its output
            /// back as [`spawn`](Self::spawn) does.
            ///
            /// An app that quits waits only for tasks with
            /// [`latest`](crate::Spawning::latest), so what must not be
            /// lost, such as a file that `work` writes, has it:
            /// `cx.spawn_blocking(work, make).latest("save")`.
            pub fn spawn_blocking<W, O, V>(
                &mut self,
                work: W,
                make: impl FnOnce(V) -> T::Command + 'static,
            ) -> Spawning<'_, T::Command>
            where
                W: FnOnce() -> O + Send + 'static,
                O: Into<V> + Send + 'static,
            {
                self.core.spawn(TaskRecord::closure(false, move |_| work(), make, false))
            }

            /// As [`spawn_blocking`](Self::spawn_blocking), with the
            /// task's `Progress`, which also says when it was canceled.
            pub fn spawn_blocking_with_progress<W, O, V>(
                &mut self,
                work: W,
                make: impl FnOnce(V) -> T::Command + 'static,
            ) -> Spawning<'_, T::Command>
            where
                W: FnOnce(Progress) -> O + Send + 'static,
                O: Into<V> + Send + 'static,
            {
                self.core.spawn(TaskRecord::closure(false, work, make, true))
            }

            /// Sends each item of `stream` back here as the command `make`
            /// builds from it, for results that come in parts.
            pub fn stream<S, V>(
                &mut self,
                stream: S,
                make: impl FnMut(V) -> T::Command + 'static,
            ) -> Spawning<'_, T::Command>
            where
                S: Stream + Send + 'static,
                S::Item: Into<V> + Send + 'static,
            {
                self.core.spawn(TaskRecord::stream(stream, make))
            }

            /// Cancels this owner's tasks with `key`, running or waiting.
            /// Their `on_end` hears `TaskEnd::Canceled` with DukUI's
            /// reason, "The app stopped this work."
            pub fn cancel<K: Hash + Eq + Send + fmt::Debug + 'static>(&mut self, key: K) {
                let spawned = self.core.tasks.len();
                self.core.cancels.push((spawned, ElementKey::new(key), None));
            }

            /// Cancels this owner's tasks with `key`, for `reason`, which
            /// a client waiting on them hears.
            pub fn cancel_with<K: Hash + Eq + Send + fmt::Debug + 'static>(
                &mut self,
                key: K,
                reason: impl Reason,
            ) {
                let spawned = self.core.tasks.len();
                self.core.cancels.push((spawned, ElementKey::new(key), Some(reason.reason())));
            }

            /// Writes `value` as its type's file in `folder`, such as
            /// [`app::data_folder()`](crate::app::data_folder), off the UI
            /// thread, and sends the command `make` builds from how it went.
            /// The app does not quit before it is written.
            ///
            /// A file is written once at a time. A value that waits for that
            /// gives way to a newer one of the same file, and no command
            /// tells of it.
            ///
            /// [`stored::write`](crate::stored::write) says what stays in
            /// the file and what can go wrong. A model of
            /// [`App::stored`](crate::App::stored) is written by itself.
            pub fn write_stored<V: StoredFile>(
                &mut self,
                folder: impl Into<PathBuf>,
                value: V,
                make: impl FnOnce(Result<(), FileError>) -> T::Command + 'static,
            ) {
                let folder = folder.into();
                let (file, today) = ((V::NAME, folder.clone()), self.today());
                let refused = context::refused_writes();
                let write = move || match refused {
                    Some(kind) => Err(FileError::of(kind)),
                    None => stored::write_on(today, &folder, &value),
                };
                self.spawn_blocking(write, make).latest(file);
            }

            /// Has the app's stored models take what another program wrote in
            /// their files. DukUI looks by itself as soon as the system says
            /// that one changed, before it writes one and when the person
            /// comes back to the app, so this is for a time that only the app
            /// knows of: it took a
            /// [`Turn`](crate::stored::Turn).
            pub fn read_stored_again(&mut self) {
                context::look_at_stored();
            }

            /// Lets go of `turn` once everything the app still writes is on
            /// the disk, its stored models too, or could not be written.
            pub fn let_go(&mut self, turn: Turn) {
                context::let_go(turn);
            }

            /// Reports how far this command's own work has come, from 0
            /// to 1, for a command whose work `run` does in steps: a
            /// script's or a client's call waiting on it hears it.
            pub fn progress(&mut self, fraction: f64, text: Text) {
                self.core.progress.push(Report::new(Some(fraction), Some(text)));
            }

            /// Opens `url` outside the app: a web address in the person's
            /// browser, once the batch is done. The command names
            /// `link.open` in its `uses`.
            ///
            /// In a client's or a page's chain, and in one of the app's own
            /// that met a mark of one, the person is asked first on a card
            /// that shows the address, and a yes opens that address alone.
            pub fn open_url(&mut self, url: &Url) {
                self.core.links.push(OutsideLink { url: url.clone(), followed: false });
            }

            /// Asks whether the process of the number `process`, as one
            /// that holds a file open, shows itself in a window, and sends
            /// the answer back as the command `make` builds from it. The
            /// window may be its own or that of the nearest process above
            /// it that has one: a command in a shell has its terminal's.
            /// It is no for a window of this app's, which the person is at
            /// already, for a process that is gone, and always in a
            /// bundle's app, which may not ask.
            pub fn find_window_of(
                &mut self,
                process: u64,
                make: impl FnOnce(bool) -> T::Command + 'static,
            ) {
                let (ask, answer) = WindowAsk::find(process);
                self.core.window_asks.push(ask);
                self.core.spawn::<T::Command>(TaskRecord::future(move |_| answer, make, false));
            }

            /// Shows the person the window
            /// [`find_window_of`](Self::find_window_of) told of, with the
            /// keyboard: on another desktop or minimized too. It does
            /// nothing if there is none by now.
            ///
            /// Only in a chain the person began, and within a second of
            /// what they pressed, which shows one window; else nothing
            /// happens but a line in the app's log or the window server's.
            pub fn show_window_of(&mut self, process: u64) {
                self.core.window_asks.push(WindowAsk::Show(process));
            }

            /// Asks the window server for `request`, which it takes from
            /// desktopd(8) alone, once the batch is done.
            ///
            /// Only in a chain the person began does it raise or close a
            /// window, clear the desk, go to another desktop or start an
            /// app, and only at once: in the batch of what they pressed.
            /// One press buys one of these, or the closing of as many
            /// windows as they asked to close. Else it is refused, and the
            /// app's log says so.
            #[cfg(any(test, feature = "shell"))]
            pub fn ask_shell(&mut self, request: ShellRequest) {
                self.core.shell_asks.push(request);
            }

            /// A sender of commands to this component or model, from any
            /// thread. Made in a client's or a page's chain, or in one that
            /// such a chain set going apart, it carries that chain;
            /// otherwise each send begins one of the app's own.
            ///
            /// Made in a chain of the app's own, its sends have met the
            /// marks that chain had met by the end of this command, since
            /// this command may hand what it read to whoever sends. A send
            /// from a task, or from a `run`, whose chain is a client's or a
            /// page's, or met a mark of one, begins its chain as
            /// [`run_apart`](Self::run_apart) there would. DukUI cannot tell
            /// for whom a thread of the app's own sends, so a client's words
            /// belong in a task.
            #[must_use]
            pub fn sender(&self) -> Sender<T::Command> {
                let core = &self.core;
                Sender::new(Arc::clone(&core.inbox), core.me, Arc::clone(&core.life), core.made_in())
            }

            /// Names the item a later sending call in this chain sends: a
            /// model and one of its keys. A chain of the app's own then
            /// meets that key's marks and no others of what it read; in
            /// any other chain it changes nothing.
            ///
            /// It also names the item the chain copies. A chain of the
            /// app's own leaves the marks of the keys it named on each key
            /// it touches in a model later, or when it named none, those on
            /// the windows and the parts it met: a draft saved from a window
            /// that a client changed is still the client's. It does not
            /// leave the marks of a model it only read, nor any on a whole
            /// model or a component. So a command that copies an item from
            /// one model to another names it first, or the copy is taken
            /// for the app's own and is sent with no one asked.
            pub fn sending_from<M, K>(&mut self, model: &Shared<M>, key: &K)
            where
                M: Model,
                K: Hash + Eq + fmt::Debug + Clone + Serialize + Send + Sync + 'static,
            {
                if *self.core.chain.origin() == Origin::App {
                    self.core.chain.name_key(model.id(), ModelKey::of_item(key.clone()));
                } else {
                    log::debug(format_args!(
                        "{} named what it sends in a chain that is not the app's own; it changes nothing",
                        self.core.what()
                    ));
                }
            }
        }
    };
}

/// What a component's `run` and `start` cause outside its state.
pub struct Cx<T> {
    pub(crate) core: CxCore,
    _owner: PhantomData<fn() -> T>,
}

/// A note `cx.show_note` showed, which may be given its one button.
pub struct Noting<'a, C> {
    core: &'a mut CxCore,
    index: usize,
    me: Address,
    _commands: PhantomData<fn() -> C>,
}

impl<C: Commands> Noting<'_, C> {
    /// Has the note stay for `time`, before the person's accessibility
    /// setting lengthens it, in place of the five seconds that a glance
    /// takes: for a note whose button is all that takes back what was done.
    #[must_use]
    pub fn stays(self, time: Duration) -> Self {
        if let Some(UiCall::Bar(ask)) = self.core.ui.get_mut(self.index) {
            ask.time = time;
        }
        self
    }

    /// Gives the note one button that sends `command`, named by its
    /// label, such as Show in Files.
    pub fn command(self, command: C) {
        if let Some(UiCall::Bar(ask)) = self.core.ui.get_mut(self.index) {
            ask.command = Some((self.me, Box::new(command)));
        }
    }
}

/// What a model's `run` and `start` cause outside its state: every call of
/// [`Cx`] that needs no window, and what the model touched.
pub struct ModelCx<T> {
    pub(crate) core: CxCore,
    _owner: PhantomData<fn() -> T>,
}

shared_calls!(Cx, Component);
shared_calls!(ModelCx, Model);

impl CxCore {
    /// Asks for `window`, or for the open one with its `.unique` key to come
    /// forward.
    fn open_window<C: Component>(&mut self, window: impl IntoWindow<C>) -> WindowId {
        self.open_made(MadeWindow::of(window.into_window()))
    }

    /// Opens a window with a new document that holds `value`.
    fn open_new<D: Document>(&mut self, value: D) {
        let window = context::desk().and_then(|desk| desk.window_with(Box::new(value), self.now));
        let window = window.expect("the app has documents of this type: `App::documents` in main");
        self.open_made(window);
    }

    /// Opens a window whose component's type is not known, as
    /// [`Core::open_window`] does.
    fn open_made(&mut self, MadeWindow { component, make, spec }: MadeWindow) -> WindowId {
        let origin = self.chain.origin().clone();
        if let Some(key) = &spec.unique
            && let Some(id) = context::unique_window(component, key)
        {
            self.ui.push(UiCall::Window(WindowCall::Focus { id, origin }));
            return id;
        }
        let id = WindowId::new();
        context::window_asked(id, component, spec.unique.clone());
        // What a client's command makes a window of is the client's.
        let marks = self.chain.leaves(self.what(), self.now);
        let make: MakeRoot = Box::new(move |runtime| runtime.made_with(marks, make));
        self.ui.push(UiCall::Window(WindowCall::Open { id, make, spec: Box::new(spec), origin }));
        id
    }
}

impl<T: Component> Cx<T> {
    /// Opens `window` and returns its ID; for a `.unique` key that is
    /// already open, brings that window forward and returns its ID, making
    /// nothing new (section 7.2). The window opens once the batch is done;
    /// an `.owned()` one belongs to this component's window.
    pub fn open_window<C: Component>(&mut self, window: impl IntoWindow<C>) -> WindowId {
        self.core.open_window(window)
    }

    /// Opens `file` as a document in a window of its own, as File > Open
    /// does, or brings forward the window that has it: for an app's own list
    /// of documents.
    ///
    /// # Panics
    ///
    /// In an app that has no [`App::documents`](crate::App::documents).
    pub fn open_document(&mut self, file: impl Into<ToOpen>) {
        let desk = context::desk().expect("the app has documents: `App::documents` in main");
        self.core.open_made(desk.window_of(file.into()));
    }

    /// Opens a window with a new document, as File > New does.
    ///
    /// # Panics
    ///
    /// In an app that has no [`App::documents`](crate::App::documents).
    pub fn new_document(&mut self) {
        let desk = context::desk().expect("the app has documents: `App::documents` in main");
        self.core.open_made(desk.window_of_new());
    }

    /// Opens a window with a new document that holds `value`, which no file
    /// has yet: what the app made of another document, say.
    ///
    /// # Panics
    ///
    /// In an app whose [`App::documents`](crate::App::documents) are of
    /// another type.
    pub fn new_document_with<D: Document>(&mut self, value: D) {
        self.core.open_new(value);
    }

    /// Brings the window `id` forward, if it is open.
    pub fn focus_window(&mut self, id: WindowId) {
        let origin = self.core.chain.origin().clone();
        self.core.ui.push(UiCall::Window(WindowCall::Focus { id, origin }));
    }

    /// Has the window server give the keyboard to the panel this component
    /// is in, as for the desktop's own key that goes to the taskbar: what
    /// `cx.focus` names then has it. It is the person's to ask for, so a
    /// command no person began asks for nothing.
    #[cfg(any(test, feature = "shell"))]
    pub fn take_keyboard(&mut self) {
        let origin = self.core.chain.origin().clone();
        self.core.ui.push(UiCall::Window(WindowCall::TakeKeyboard { origin }));
    }

    /// Opens the context menu of the element named `name` with `.id`, or of
    /// the one around it, in the rebuilt view, as the Menu key does with the
    /// focus on it: for the desktop's own key that opens a menu of a panel's.
    #[cfg(any(test, feature = "shell"))]
    pub fn show_menu<N: Hash + Eq + fmt::Debug + 'static>(&mut self, name: N) {
        self.core.ui.push(UiCall::ShowMenu(ElementKey::new(name), None));
    }

    /// Opens the context menu of the element named `name` with `.id`, in the
    /// rebuilt view, where `dropped` was dropped: what a target does with a
    /// drop that asks ([`DropData::asks`]). The menu has nothing to do with
    /// a press on the element, so it is one with no size, which holds the
    /// menu and shows nothing.
    pub fn show_drop_menu<N>(&mut self, name: N, dropped: &DropData)
    where
        N: Hash + Eq + fmt::Debug + 'static,
    {
        let at = Some(dropped.in_window());
        self.core.ui.push(UiCall::ShowMenu(ElementKey::new(name), at));
    }

    /// Opens the command palette over the window this component is in, as
    /// Ctrl+Shift+P does, for a line of a menu that says so to people who do
    /// not know the key.
    pub fn show_palette(&mut self) {
        self.core.ui.push(UiCall::Window(WindowCall::Palette));
    }

    /// Says that the window this component is the root of is that of the
    /// document `model`.
    pub(crate) fn shows_document(&self, model: ModelId) {
        if let Address::Instance(me) = self.core.me {
            context::document_opened(model, me);
        }
    }

    /// Has the window this component is the root of found by the `.unique`
    /// key `key` from now on, or by none.
    pub(crate) fn rekey_window(&mut self, key: Option<UniqueKey>) {
        self.core.ui.push(UiCall::Window(WindowCall::Rekey(key)));
    }

    /// Undoes the last step of the window this component is in, as Ctrl+Z
    /// does.
    pub(crate) fn undo_in_window(&mut self) {
        self.core.ui.push(UiCall::Window(WindowCall::Undo));
    }

    /// Runs `standard` where the keyboard is in the window this component
    /// is in, as its key does: for a button that opens the find bar of the
    /// editor that `cx.focus` names. Nothing happens where nothing takes it.
    /// It is the person's to ask for, so a command no person began asks for
    /// nothing.
    pub fn run_standard(&mut self, standard: crate::Standard) {
        if self.core.chain.origin().is_person() {
            self.core.ui.push(UiCall::Window(WindowCall::Standard(standard)));
        }
    }

    /// Closes the window this component is in, once the batch is done and
    /// with nothing asked: the window's Close command, which may ask about
    /// changes not saved, calls it when the window may go.
    pub fn close_window(&mut self) {
        self.core.ui.push(UiCall::Window(WindowCall::Close(None)));
    }

    /// Closes the window `id`, if it is open, as the person's close does:
    /// its Close command runs if it has one, so it can still ask about
    /// changes not saved, and with none the window closes.
    pub fn close_window_id(&mut self, id: WindowId) {
        self.core.ui.push(UiCall::Window(WindowCall::Close(Some(id))));
    }

    /// Keeps the view as it is: says that this command changed nothing that
    /// shows, here or in a part or a holder that reads this component. They
    /// are all described again after a command that does not say so. It is
    /// for a command that comes often and mostly changes nothing to be seen,
    /// such as the word of a list which rows are on the screen. A view is
    /// described all the same after a change of a model it reads, and when
    /// the command asks something of the window, such as the focus.
    pub fn keep_view(&mut self) {
        self.core.keeps_view = true;
    }

    /// Moves the keyboard focus to the element named `name` with `.id`,
    /// in the rebuilt view of this component. A part names its own: send it
    /// a command that calls this. A name that nothing has leaves the focus
    /// where it is, and fails a test.
    pub fn focus<N: Hash + Eq + fmt::Debug + 'static>(&mut self, name: N) {
        self.core.ui.push(UiCall::Focus(ElementKey::new(name)));
    }

    /// Has the screen reader say `text`, politely, once the batch is done:
    /// something that is not on screen, such as "3 files moved"
    /// (section 17.4).
    pub fn announce(&mut self, text: impl Into<Text>) {
        self.core.ui.push(UiCall::Announce(text.into()));
    }

    /// Offers the undo step this command records, in a bar at the window's
    /// foot: `text` ("3 notes moved to the trash") with an Undo button,
    /// which runs the step Ctrl+Z would. The bar stays for the time the
    /// person's accessibility setting gives, longer while the pointer or
    /// the focus is in it, and goes when the person does something else
    /// that records a step; a newer offer replaces it. Where a task does
    /// the work, the bar shows once the task's result records the step. A
    /// command that recorded no step shows no bar, which a debug build's
    /// log says.
    ///
    /// The screen reader reads `text` politely, and F6 reaches the bar.
    /// Call it from a command that can be undone, as the better answer to
    /// asking "Are you sure?" (section 20.3).
    pub fn offer_undo(&mut self, text: impl Into<Text>) {
        self.core.ui.push(UiCall::Bar(BarAsk {
            text: text.into(),
            undo: true,
            step: None,
            command: None,
            time: BASE,
        }));
    }

    /// Shows `text` in the same bar with no Undo, for something the person
    /// should see happen that changed nothing they would undo: "Link
    /// copied", "Saved to Downloads". `.command(command)` gives it one
    /// button. A note never asks a question and never holds an error,
    /// which belongs in an info bar or a dialog; a newer note or offer
    /// replaces it.
    pub fn show_note(&mut self, text: impl Into<Text>) -> Noting<'_, T::Command> {
        let me = self.core.me;
        let index = self.core.ui.len();
        self.core.ui.push(UiCall::Bar(BarAsk {
            text: text.into(),
            undo: false,
            step: None,
            command: None,
            time: BASE,
        }));
        Noting { core: &mut self.core, index, me, _commands: PhantomData }
    }

    /// Opens the emoji and symbols picker beside the focused control, once
    /// the batch is done, and sends the command `make` builds from the
    /// emoji the person picked, `make(Some(text))`, or from `None` when
    /// the person closes the picker without one. It is for a choice that
    /// is not typing, such as a reaction in a chat; a pick in a text
    /// control is committed to it as typing, and an app writes nothing for
    /// it.
    ///
    /// The picker is the person's own, as a chooser is: in a chain begun by
    /// a client or a web page it never opens and `make(None)` runs at once,
    /// and so it does when another overlay is open in the window.
    pub fn pick_emoji(&mut self, make: impl FnOnce(Option<String>) -> T::Command + 'static) {
        let chain = &self.core.chain;
        if chain.is_outside() {
            let origin = chain.origin().clone();
            log::info(format_args!(
                "{} asked for the emoji picker in a chain begun by {origin:?}; it does not open \
                 and is answered with None",
                self.core.what()
            ));
            chain.note_canceled(DialogKind::EmojiPicker);
            self.run_next(make(None));
            return;
        }
        let pick = Pick::new(self.core.me, Arc::clone(chain), make);
        self.core.ui.push(UiCall::PickEmoji(pick));
    }

    /// Has the system confirm that the person at the machine is the one
    /// signed in, on its own screen, and sends the command `make` builds
    /// from what came of it. The app never sees what they typed.
    ///
    /// The prompt shows only for a command of the person's own, sent from
    /// a window that has the keyboard just after a key or a button they
    /// pressed. In a chain begun by a client, a web page or the app itself
    /// it never shows and `make(Verified::Canceled)` runs at once.
    pub fn verify_person(
        &mut self,
        request: VerifyRequest,
        make: impl FnOnce(Verified) -> T::Command + 'static,
    ) {
        let ask = VerifyAsk::new(self.core.me, Arc::clone(&self.core.chain), request, make);
        self.core.ui.push(UiCall::Verify(Box::new(ask)));
    }

    /// Scrolls the list named `list` to the row of `key`, in the rebuilt
    /// view, once it is laid out: the list may be one a deferred view
    /// builds for the room that layout gives it.
    ///
    /// A text to read ([`rich_text`](crate::rich_text)) that has this name
    /// scrolls so that the block of the [`BlockId`](crate::rich::BlockId)
    /// `key` is at the top, as when the person picks a heading in a list of
    /// them. An editor ([`code_editor`](crate::code_editor)) scrolls to the
    /// line with the number `key`, a `usize` counted from 0 as its
    /// `.on_scroll(..)` tells it, and leaves the cursor where it is.
    pub fn reveal<N, K>(&mut self, list: N, key: K)
    where
        N: Hash + Eq + fmt::Debug + 'static,
        K: Hash + Eq + fmt::Debug + 'static,
    {
        self.reveal_row(ElementKey::new(list), ElementKey::new(key), false);
    }

    /// Scrolls the list named `list` as [`Cx::reveal`] does, but so that the
    /// row of `key` is the first in view, or as near to that as the end of
    /// the list allows: for a list that is to look as the person left it, or
    /// that takes the place of another list of the same items.
    pub fn scroll_to_row<N, K>(&mut self, list: N, key: K)
    where
        N: Hash + Eq + fmt::Debug + 'static,
        K: Hash + Eq + fmt::Debug + 'static,
    {
        self.reveal_row(ElementKey::new(list), ElementKey::new(key), true);
    }

    fn reveal_row(&mut self, list: ElementKey, key: ElementKey, to_top: bool) {
        self.core.ui.push(UiCall::Reveal { list, key, to_top });
    }

    /// Scrolls the scroll or the list named `name` to `edge`, in the
    /// rebuilt view. Like [`Cx::focus`], it applies after the views the
    /// command rebuilds and their layout, so it may name a scroll the same
    /// command's new view makes, or a deferred view builds for the room
    /// that layout gives it.
    pub fn scroll_to<N: Hash + Eq + fmt::Debug + 'static>(&mut self, name: N, edge: Edge) {
        self.core.ui.push(UiCall::ScrollTo { name: ElementKey::new(name), edge: Some(edge) });
    }

    /// Scrolls what is around the element named `name` until it shows, in
    /// the rebuilt view, as the focus does that moves onto it: for an item
    /// that is chosen while the focus stays in a field. The row of a list
    /// is named by its list, with [`Cx::reveal`].
    pub fn scroll_into_sight<N: Hash + Eq + fmt::Debug + 'static>(&mut self, name: N) {
        self.core.ui.push(UiCall::ScrollTo { name: ElementKey::new(name), edge: None });
    }

    /// Starts renaming the row of `key` in the list named `list`, in the
    /// rebuilt view, as F2 does: the list has `.edit_row`, and the row
    /// scrolls into sight with its field focused, as after a New.
    pub fn edit_row<N, K>(&mut self, list: N, key: K)
    where
        N: Hash + Eq + fmt::Debug + 'static,
        K: Hash + Eq + fmt::Debug + 'static,
    {
        self.core
            .ui
            .push(UiCall::EditRow { list: ElementKey::new(list), key: ElementKey::new(key) });
    }

    /// Runs `work` on the CPU pool as [`spawn_compute`](Cx::spawn_compute)
    /// does. Its output goes to `land` on the UI thread in the frame the
    /// task ends in. `land` returns the command to send here, or none: the
    /// view is then built again without a command, for a result that
    /// `land` has put where the view reads it.
    pub(crate) fn spawn_compute_landing<W, O>(
        &mut self,
        work: W,
        land: impl FnOnce(O) -> Option<T::Command> + 'static,
    ) -> Spawning<'_, T::Command>
    where
        W: FnOnce() -> O + Send + 'static,
        O: Send + 'static,
    {
        self.core.spawn(TaskRecord::landing(true, move |_| work(), land, false))
    }
}

impl<T: Model> ModelCx<T> {
    /// Opens `url` as [`open_url`](Self::open_url) does, for a link
    /// in a web page that the person followed: they saw the page and
    /// chose it, so no card asks them again.
    pub(crate) fn open_followed(&mut self, url: &Url) {
        self.core.links.push(OutsideLink { url: url.clone(), followed: true });
    }

    /// Opens `window` and returns its ID, as
    /// [`Cx::open_window`] does: for a command that a client, a widget or a
    /// notification's button sends, which finds no window of the app open. A
    /// window that no person asked for opens behind the one in front, and an
    /// `.owned()` one belongs to no other.
    pub fn open_window<C: Component>(&mut self, window: impl IntoWindow<C>) -> WindowId {
        self.core.open_window(window)
    }

    /// Opens a window with a new document that holds `value`, as
    /// [`Cx::new_document_with`] does: for a command that a client sends.
    ///
    /// # Panics
    ///
    /// In an app whose [`App::documents`](crate::App::documents) are of
    /// another type.
    pub fn new_document_with<D: Document>(&mut self, value: D) {
        self.core.open_new(value);
    }

    /// Says this command changed the item of `key`, for `changed_keys`
    /// subscribers and for a client's mark (section 18.2).
    pub fn touched<K>(&mut self, key: K)
    where
        K: Hash + Eq + fmt::Debug + Clone + Serialize + Send + Sync + 'static,
    {
        let key = ModelKey::of_item(key);
        self.core.removed.retain(|removed| *removed != key);
        if !self.core.touched.contains(&key) {
            self.core.touched.push(key);
        }
    }

    /// Says this command removed the item of `key` for good, which is a
    /// change of it as [`touched`](ModelCx::touched) says, and that the
    /// marks clients and web pages left on the item end with it (section
    /// 8.4). An item in the app's own trash is still there: the command
    /// that empties the trash removes it. An undo that brings the item
    /// back touches its key, which has its marks again, and the work that
    /// read the item before is still held to them.
    ///
    /// A key that comes back is taken to be the item it was, whoever
    /// touches it, as an app that restores from a trash of its own uses the
    /// same key: a new item under a removed one's name has that one's marks.
    /// Where the person chooses the names, give each item an ID as its key.
    pub fn removed<K>(&mut self, key: K)
    where
        K: Hash + Eq + fmt::Debug + Clone + Serialize + Send + Sync + 'static,
    {
        self.touched(key.clone());
        self.core.removed.push(ModelKey::of_item(key));
    }

    /// Says this command may have changed every item, as a load that
    /// replaces them all does.
    pub fn touched_all(&mut self) {
        self.core.touched_all = true;
    }
}

mod administrator;
mod chooser;
pub(crate) mod picture;
mod print;
mod showing;
#[cfg(test)]
mod tests;

pub(crate) use chooser::dialog_kind;
