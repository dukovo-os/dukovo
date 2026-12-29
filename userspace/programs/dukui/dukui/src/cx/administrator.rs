// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The calls that save a file of the system's by an administrator's yes, take
//! that back, and have a text checked by the program that reads it (ADR
//! 1351), those that have other work of an administrator's done (ADR 1272), and
//! the number of a press, by which the system's services know one.

#[cfg(feature = "testing")]
use std::sync::Arc;

use file_work::write::Hash;
use tokio::sync::oneshot;

use super::{Cx, CxCore, ModelCx};
use crate::administrator::not_allowed;
use crate::chain::WorkOf;
use crate::command::uses;
use crate::component::Component;
use crate::file::service::Open;
use crate::file::{FileCheck, FileMistake, FileRef, NotChecked, NotSaved, SavedAsAdministrator};
use crate::log;
use crate::runtime::administrator::{Asks, By, Waits};
use crate::task::{Spawning, TaskRecord};
use crate::{
    AdministratorPlan, AdministratorsWork, Commands, Model, NotAdministered, Origin, UnlockedPage,
};

impl<T: Component> Cx<T> {
    /// Has the system ask an administrator to let `bytes` be what `file`
    /// holds, and sends the command `make` builds from what came of it. It is
    /// for a file that the person may read and not change
    /// ([`FileRef::saving`]).
    ///
    /// The question is the system's own: it names the file, the app and how
    /// many lines change, and nothing that the app says. The new file has the
    /// owner, the rights and the access list of the old one. It is written
    /// only if the file still holds what the app read last by this `FileRef`
    /// with [`FileRef::read`]; else the answer is [`NotSaved::Changed`].
    ///
    /// The person alone is asked such a thing: in a chain that a client or a
    /// web page began or set going, nobody is, and the answer is
    /// [`NotSaved::NotAllowed`]. A task that is canceled takes the question
    /// from the screen.
    pub fn save_as_administrator(
        &mut self,
        file: &FileRef,
        bytes: impl Into<Vec<u8>>,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        let was = file.was_read();
        self.core.save_as_administrator(file, was, bytes.into(), make)
    }

    /// Has an administrator asked again, to let the file of `saved` hold what
    /// it did before, if it still holds what was saved. The answer is as that
    /// of [`Cx::save_as_administrator`], and can be taken back in turn. The
    /// app reads the file anew to show what is there.
    pub fn undo_as_administrator(
        &mut self,
        saved: &SavedAsAdministrator,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.undo_as_administrator(saved, make)
    }

    /// Has the system ask an administrator to let `plan` be done, and sends
    /// the command `make` builds once it is, or with why it is not. Only a
    /// program of the system's whose launcher in the image names such work
    /// has it asked for; any other hears [`NotAdministered::NotAllowed`].
    ///
    /// The question is the system's own, made of the plan. It opens for what
    /// the person did in the app just now, once for each press: a command
    /// that a timer or `start` sent hears [`NotAdministered::NotNow`]. A web
    /// page has nobody asked. For an AI client, the command names
    /// [`uses::SYSTEM_ELEVATE`](crate::command::uses::SYSTEM_ELEVATE) in its
    /// `uses`, so the client's call is asked about each time, and the question
    /// names the client. It is the only question when the command says its
    /// plan first ([`ActsOn::administrator`](crate::ActsOn::administrator)):
    /// without that a card comes before it.
    ///
    /// A task that is canceled takes the question away. Work that was
    /// allowed goes on without the app, and a window that opens later finds
    /// it by [`Cx::administrators_work`].
    ///
    /// ```
    /// use dukui::prelude::*;
    /// use dukui::command::uses;
    /// use dukui::{AdministratorPlan, NotAdministered};
    ///
    /// struct Clock {
    ///     says: Text,
    /// }
    ///
    /// #[derive(Commands)]
    /// enum ClockCommand {
    ///     /// Has the computer use the time of Berlin.
    ///     #[command(uses(uses::SYSTEM_ELEVATE))]
    ///     Berlin,
    ///     #[command(internal)]
    ///     Came(Result<(), NotAdministered>),
    /// }
    ///
    /// impl Component for Clock {
    ///     type Command = ClockCommand;
    ///
    ///     fn view(&self) -> Element<ClockCommand> {
    ///         col![text(self.says.clone()), button(ClockCommand::Berlin)].into_element()
    ///     }
    ///
    ///     fn run(&mut self, command: ClockCommand, cx: &mut Cx<Self>) {
    ///         match command {
    ///             ClockCommand::Berlin => {
    ///                 let plan = AdministratorPlan::setting("time.zone", "Europe/Berlin");
    ///                 cx.as_administrator(plan, ClockCommand::Came);
    ///             }
    ///             ClockCommand::Came(Ok(())) => self.says = Text::data("Done"),
    ///             ClockCommand::Came(Err(why)) => self.says = why.reason(),
    ///         }
    ///     }
    /// }
    /// ```
    pub fn as_administrator(
        &mut self,
        plan: AdministratorPlan,
        make: impl FnOnce(Result<(), NotAdministered>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.as_administrator(plan, make)
    }

    /// Has the system ask an administrator to let the app change what the
    /// system's image lists for its page `page`, and sends the command `make`
    /// builds: with the page once it is unlocked, or with why it is not. Only
    /// Settings has such pages.
    ///
    /// From then on [`Cx::as_administrator`] does each plan for what the
    /// person did in this window, and that names nothing off the list, with no
    /// question. The app calls it as before: any other plan is asked about as
    /// ever, and so is what an AI client called. The page is locked again as
    /// the app drops the [`UnlockedPage`], five minutes after the last change,
    /// as the session locks, and as the window closes.
    ///
    /// The question opens for a press as that of a plan does. No page is
    /// unlocked for a web page or an AI client, so the command that asks is
    /// `not_scriptable`. `NotAllowed` is also the answer
    /// for an app that the desktop did not start, as from a terminal: the page
    /// then has each change asked about.
    ///
    /// ```
    /// use dukui::prelude::*;
    /// use dukui::command::uses;
    /// use dukui::{NotAdministered, UnlockedPage};
    ///
    /// #[derive(Default)]
    /// struct Clock {
    ///     page: Option<UnlockedPage>,
    ///     says: Option<Text>,
    /// }
    ///
    /// #[derive(Commands)]
    /// enum ClockCommand {
    ///     /// Has an administrator unlock the page.
    ///     #[command(uses(uses::SYSTEM_ELEVATE), not_scriptable)]
    ///     Unlock,
    ///     /// Locks the page.
    ///     Lock,
    ///     #[command(internal)]
    ///     Unlocked(Carried<Result<UnlockedPage, NotAdministered>>),
    /// }
    ///
    /// impl Component for Clock {
    ///     type Command = ClockCommand;
    ///
    ///     fn view(&self) -> Element<ClockCommand> {
    ///         let is_open = self.page.is_some();
    ///         let lock = if is_open { ClockCommand::Lock } else { ClockCommand::Unlock };
    ///         col![button(lock), self.says.clone().map(text)].into_element()
    ///     }
    ///
    ///     fn run(&mut self, command: ClockCommand, cx: &mut Cx<Self>) {
    ///         match command {
    ///             ClockCommand::Unlock => {
    ///                 cx.unlock_page("date-and-time", |page| {
    ///                     ClockCommand::Unlocked(Carried::new(page))
    ///                 });
    ///             }
    ///             ClockCommand::Unlocked(page) => match page.into_inner() {
    ///                 Ok(page) => {
    ///                     cx.spawn(page.locked(), |()| ClockCommand::Lock).latest("unlocked");
    ///                     self.page = Some(page);
    ///                 }
    ///                 Err(why) => self.says = Some(why.reason()),
    ///             },
    ///             ClockCommand::Lock => self.page = None,
    ///         }
    ///     }
    /// }
    /// ```
    pub fn unlock_page(
        &mut self,
        page: impl Into<String>,
        make: impl FnOnce(Result<UnlockedPage, NotAdministered>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.unlock_page(page.into(), make)
    }

    /// Finds the plans of this app that an administrator allowed and that
    /// are done now, or were in the last ten minutes, the oldest first, and
    /// sends the command `make` builds from them. It asks the person
    /// nothing: a window calls it in `start` to show work that a window
    /// before it began.
    pub fn administrators_work(
        &mut self,
        make: impl FnOnce(Result<Vec<AdministratorsWork>, NotAdministered>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.asks(|waits| Asks::Work { waits }, NotAdministered::Gone, make)
    }

    /// Has the program that reads such a file say what is wrong with `bytes`,
    /// before they are saved, and sends the command `make` builds from the
    /// mistakes it found: none when the program can use the text. No file is
    /// touched, and nobody is asked.
    pub fn check_file(
        &mut self,
        check: FileCheck,
        bytes: impl Into<Vec<u8>>,
        make: impl FnOnce(Result<Vec<FileMistake>, NotChecked>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.check_file(check, bytes.into(), make)
    }

    /// Sends the command `make` builds with the number that the window server
    /// gave what the person did last in the app, or with none in a chain that
    /// the person did not begin. A service of the system that is told the number
    /// asks the window server whether they did it a moment ago, once for each
    /// press: 0 is an act that reached the app as no event, as from a screen
    /// reader.
    ///
    /// It is for a program of the system's that such a service knows, as
    /// Settings, whose button has an app run a command. To any other app the
    /// number is good for nothing.
    ///
    /// ```
    /// use dukui::prelude::*;
    ///
    /// struct Page;
    ///
    /// #[derive(Commands)]
    /// enum PageCommand {
    ///     /// Has the service do it.
    ///     #[command(not_scriptable)]
    ///     Do,
    ///     #[command(internal)]
    ///     Pressed(Option<u32>),
    /// }
    ///
    /// impl Component for Page {
    ///     type Command = PageCommand;
    ///
    ///     fn view(&self) -> Element<PageCommand> {
    ///         button(PageCommand::Do).into_element()
    ///     }
    ///
    ///     fn run(&mut self, command: PageCommand, cx: &mut Cx<Self>) {
    ///         match command {
    ///             PageCommand::Do => {
    ///                 cx.last_press(PageCommand::Pressed);
    ///             }
    ///             PageCommand::Pressed(Some(serial)) => println!("tell the service {serial}"),
    ///             PageCommand::Pressed(None) => {}
    ///         }
    ///     }
    /// }
    /// ```
    pub fn last_press(
        &mut self,
        make: impl FnOnce(Option<u32>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.last_press(make)
    }
}

impl<T: Model> ModelCx<T> {
    /// Has the system ask an administrator to let `plan` be done, and sends the
    /// command `make` builds once it is, or with why it is not, as
    /// [`Cx::as_administrator`] does: for what an AI client asks of the app
    /// with no window open. The question names the client, and is the only one
    /// where the model's `acts_on` says the same plan
    /// ([`ActsOn::administrator`](crate::ActsOn::administrator)).
    ///
    /// ```
    /// use dukui::prelude::*;
    /// use dukui::command::uses;
    /// use dukui::{ActsOn, AdministratorPlan, NotAdministered};
    ///
    /// struct Clocks;
    ///
    /// #[derive(Commands)]
    /// #[commands(prefix = "clock", model = Clocks)]
    /// enum ClocksCommand {
    ///     /// Has the computer use the time of a zone.
    ///     #[command(uses(uses::SYSTEM_ELEVATE))]
    ///     Use {
    ///         /// Such as Europe/Berlin.
    ///         zone: String,
    ///     },
    ///     #[command(internal)]
    ///     Came(Result<(), NotAdministered>),
    /// }
    ///
    /// impl Model for Clocks {
    ///     type Command = ClocksCommand;
    ///
    ///     fn acts_on(&self, command: &ClocksCommand, on: &mut ActsOn) {
    ///         if let ClocksCommand::Use { zone } = command {
    ///             on.administrator(AdministratorPlan::setting("time.zone", zone));
    ///         }
    ///     }
    ///
    ///     fn run(&mut self, command: ClocksCommand, cx: &mut ModelCx<Self>) {
    ///         match command {
    ///             ClocksCommand::Use { zone } => {
    ///                 let plan = AdministratorPlan::setting("time.zone", zone);
    ///                 cx.as_administrator(plan, ClocksCommand::Came);
    ///             }
    ///             ClocksCommand::Came(Ok(())) => {}
    ///             ClocksCommand::Came(Err(why)) => cx.fail(why.reason()),
    ///         }
    ///     }
    /// }
    /// ```
    pub fn as_administrator(
        &mut self,
        plan: AdministratorPlan,
        make: impl FnOnce(Result<(), NotAdministered>) -> T::Command + 'static,
    ) -> Spawning<'_, T::Command> {
        self.core.as_administrator(plan, make)
    }
}

/// The same, for DukUI's own models as well.
impl CxCore {
    /// [`Cx::save_as_administrator`], for a file that held what has the hash
    /// `was`, if it was read.
    pub(crate) fn save_as_administrator<C: Commands>(
        &mut self,
        file: &FileRef,
        was: Option<Hash>,
        bytes: Vec<u8>,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> C + 'static,
    ) -> Spawning<'_, C> {
        let file = file.clone();
        self.ask_administrator(move |waits| Asks::Save { file, was, bytes, waits }, make)
    }

    /// [`Cx::undo_as_administrator`].
    pub(crate) fn undo_as_administrator<C: Commands>(
        &mut self,
        saved: &SavedAsAdministrator,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> C + 'static,
    ) -> Spawning<'_, C> {
        let saved = saved.clone();
        self.ask_administrator(move |waits| Asks::Undo { saved, waits }, make)
    }

    /// [`Cx::check_file`].
    pub(crate) fn check_file<C: Commands>(
        &mut self,
        check: FileCheck,
        bytes: Vec<u8>,
        make: impl FnOnce(Result<Vec<FileMistake>, NotChecked>) -> C + 'static,
    ) -> Spawning<'_, C> {
        self.asks(move |waits| Asks::Check { check, bytes, waits }, NotChecked::Failed, make)
    }

    /// [`Cx::as_administrator`].
    pub(crate) fn as_administrator<C: Commands>(
        &mut self,
        plan: AdministratorPlan,
        make: impl FnOnce(Result<(), NotAdministered>) -> C + 'static,
    ) -> Spawning<'_, C> {
        if let Some(answer) = self.administered(&plan) {
            return self.spawn(TaskRecord::future(move |_| async { answer }, make, false));
        }
        match self.by_whom() {
            Ok(by) => {
                self.asks(move |waits| Asks::Plan { plan, by, waits }, NotAdministered::Gone, make)
            }
            Err(not) => {
                let answer = Err::<(), _>(not);
                self.spawn(TaskRecord::future(move |_| async { answer }, make, false))
            }
        }
    }

    /// The answer for `plan` in a chain whose client's call the trusted prompt
    /// asked about before the command ran: that plan is done, and nobody said
    /// yes to another.
    fn administered(&self, plan: &AdministratorPlan) -> Option<Result<(), NotAdministered>> {
        let done = self.chain.call()?.administered.as_ref()?;
        if done == plan {
            return Some(Ok(()));
        }
        log::bug(format_args!(
            "{} asks for a plan that is not the one its `acts_on` said",
            self.what()
        ));
        Some(Err(NotAdministered::NotAllowed))
    }

    /// [`Cx::unlock_page`].
    pub(crate) fn unlock_page<C: Commands>(
        &mut self,
        page: String,
        make: impl FnOnce(Result<UnlockedPage, NotAdministered>) -> C + 'static,
    ) -> Spawning<'_, C> {
        let by = match self.by_whom() {
            Ok(By::Client(name)) => {
                log::info(format_args!(
                    "{} is of a call of {name}'s, and a page is unlocked for the person alone",
                    self.what()
                ));
                Err(NotAdministered::PersonOnly)
            }
            by => by,
        };
        match by {
            Ok(by) => {
                let ask = move |waits| Asks::Unlock { page, by, waits };
                self.asks(ask, NotAdministered::Gone, make)
            }
            Err(not) => {
                let answer = Err::<UnlockedPage, _>(not);
                self.spawn(TaskRecord::future(move |_| async { answer }, make, false))
            }
        }
    }

    /// [`Cx::last_press`].
    fn last_press<C: Commands>(
        &mut self,
        make: impl FnOnce(Option<u32>) -> C + 'static,
    ) -> Spawning<'_, C> {
        if !self.chain.origin().is_person() || self.chain.leaves_marks() {
            return self.spawn(TaskRecord::future(move |_| async { None }, make, false));
        }
        // The window that sends it knows the serial.
        let make = |said: Result<u32, ()>| make(said.ok());
        self.asks(|waits| Asks::Press { serial: 0, waits }, (), make)
    }

    /// Who has an administrator's work asked for in this chain.
    ///
    /// # Errors
    ///
    /// Why nobody is asked: a web page's chain asks nobody, a client's only
    /// where its first command says that it does, and the app's own has no
    /// act of the person's.
    fn by_whom(&self) -> Result<By, NotAdministered> {
        let chain = &self.chain;
        let origin = chain.origin();
        if let Origin::Client(name) = origin {
            let work = WorkOf::start();
            return match chain.use_refusal(work, uses::SYSTEM_ELEVATE) {
                None => Ok(By::Client(name.name().to_owned())),
                Some(refusal) => {
                    chain.note_refused(self.what(), refusal);
                    Err(not_allowed(&refusal))
                }
            };
        }
        if chain.leaves_marks() {
            let why = format_args!("{} is of a chain of {origin:?}'s", self.what());
            return Err(not_allowed(&why));
        }
        if !origin.is_person() {
            log::info(format_args!(
                "{} asked for an administrator's work with no act of the person's",
                self.what()
            ));
            return Err(NotAdministered::NotNow);
        }
        // The window that sends it knows the serial.
        Ok(By::Person(0))
    }

    /// Asks what the person alone is asked, or answers that they are not.
    fn ask_administrator<C: Commands>(
        &mut self,
        ask: impl FnOnce(Waits<SavedAsAdministrator, NotSaved>) -> Asks,
        make: impl FnOnce(Result<SavedAsAdministrator, NotSaved>) -> C + 'static,
    ) -> Spawning<'_, C> {
        if self.chain.leaves_marks() {
            log::info(format_args!(
                "{} asked for an administrator in a chain of {:?}'s; nobody is asked",
                self.what(),
                self.chain.origin()
            ));
            let answer = Err::<SavedAsAdministrator, _>(NotSaved::NotAllowed);
            return self.spawn(TaskRecord::future(move |_| async { answer }, make, false));
        }
        self.asks(ask, NotSaved::Failed, make)
    }

    /// Puts what `ask` makes to docd once the batch is done. `failed` is the
    /// answer if it goes unanswered.
    fn asks<C: Commands, V: Send + 'static, E: Send + 'static>(
        &mut self,
        ask: impl FnOnce(Waits<V, E>) -> Asks,
        failed: E,
        make: impl FnOnce(Result<V, E>) -> C + 'static,
    ) -> Spawning<'_, C> {
        let (tell, told) = oneshot::channel();
        let open = Open::default();
        #[cfg(feature = "testing")]
        let task = Arc::new(());
        self.administrator_asks.push(ask(Waits {
            tell,
            link: open.link(),
            #[cfg(feature = "testing")]
            task: Arc::downgrade(&task),
        }));
        let answer = async move {
            // It closes the question if the task is canceled.
            let _open = open;
            told.await.unwrap_or(Err(failed))
        };
        // The app's thread keeps this until the task ends or is canceled.
        #[cfg(feature = "testing")]
        let make = move |said| {
            drop(task);
            make(said)
        };
        self.spawn(TaskRecord::future(move |_| answer, make, false))
    }
}
