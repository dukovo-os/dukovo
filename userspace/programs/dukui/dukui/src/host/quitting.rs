// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's end: once its last window has closed it cancels its tasks
//! but its writes, and waits for those (sections 7.6 and 18.1 of the
//! design).
//!
//! A write that is still not done three seconds later is named in a small
//! window (`quit_window.rs`), so that a disk that stopped answering never
//! holds the app without a word. Keep Waiting, or closing the window,
//! puts it away for thirty seconds; Stop ends the app, with a line in its
//! log for each write lost. With no window server there is no window, and
//! the app waits. An app that does not end after its windows closed is in
//! this wait: its log names what it gave up on.

use std::rc::Rc;
use std::time::{Duration, Instant};

use dukui_platform::{Platform, PlatformError};

use super::AppHost;
use super::quit_window::{Choice, QuitWindow, Shared};
use super::windows::{Opening, nanos, or_logged};
use crate::context;
use crate::inspector::record::SystemValue;
use crate::log;
use crate::runtime::writes::Waited;
use crate::window::{Window, WindowId as PublicId};
use crate::{Text, app};

/// How long after the windows are gone the window that names a write
/// opens.
const FIRST: Duration = Duration::from_secs(3);

/// How long the window stays away after Keep Waiting.
const MORE: Duration = Duration::from_secs(30);

/// The window's size.
const SIZE: (f64, f64) = (380.0, 130.0);

/// An app whose windows are gone and which waits for its writes.
pub(super) struct Leaving {
    /// When, on the frames' clock, the window that names a write opens,
    /// while it is not open.
    opens: u64,
    window: Option<PublicId>,
    shared: Rc<Shared>,
    /// Whether nothing is left to wait for.
    done: bool,
}

impl<P: Platform> AppHost<P> {
    /// Cancels every task but the writes, which the app waits for.
    pub(super) fn leave(&mut self) {
        if self.leaving.is_some() {
            return;
        }
        self.session.ending();
        self.games_leave();
        self.app.runtime.quit();
        // The pastes still being read have no window to go to.
        self.windows.clear();
        // Its only windows from here on are the one that names a write.
        (self.app.new_window, self.app.preferences) = (false, false);
        let now = (self.app.clock)();
        self.leaving = Some(Leaving {
            opens: now.saturating_add(nanos(FIRST)),
            window: None,
            shared: Rc::default(),
            done: false,
        });
        self.app.runtime.turn_stored(now);
    }

    /// Lets the app's last writes end.
    ///
    /// # Errors
    ///
    /// When the loop cannot wait for them.
    pub(super) fn finish(&mut self) -> Result<(), PlatformError> {
        self.leave();
        loop {
            self.turn()?;
            if !self.is_leaving() {
                self.let_service_go();
                return Ok(());
            }
            let left = self.wake_in();
            self.wait(Instant::now() + left)?;
        }
    }

    /// Whether the app waits for its writes before it ends.
    pub(crate) fn is_leaving(&self) -> bool {
        self.leaving.as_ref().is_some_and(|leaving| !leaving.done)
    }

    /// The window that names a write is for this app alone to show: its
    /// notices are not.
    pub(super) fn is_quit_window(&self, window: PublicId) -> bool {
        self.leaving.as_ref().is_some_and(|leaving| leaving.window == Some(window))
    }

    /// When, on the frames' clock, the window that names a write opens.
    pub(super) fn leaving_due(&self) -> Option<u64> {
        let leaving = self.leaving.as_ref().filter(|leaving| !leaving.done)?;
        (leaving.window.is_none() && self.away.is_none()).then_some(leaving.opens)
    }

    /// Whether the app goes on with no window open: it runs for clients
    /// alone, or has something of its own to see through
    /// (`App::stays_while`), which a sign-out does not wait for.
    pub(super) fn goes_on_unseen(&self) -> bool {
        let stays = self.own.as_ref().and_then(|own| own.stays.as_ref());
        self.is_quiet_start() || (!self.is_closing() && stays.is_some_and(|stays| stays()))
    }

    /// Begins to leave once the last window has closed, and goes on with
    /// it at `now`. The desktop has no panel while there is no screen, and
    /// leaves only as its window server ends.
    pub(super) fn turn_leaving(&mut self, now: u64) {
        if self.leaving.is_none() {
            let stays = self.is_desktop() || self.goes_on_unseen() || self.behind();
            if stays || self.open_count() > 0 {
                return;
            }
            self.save_at_quit();
            self.leave();
        }
        if !self.is_leaving() {
            return;
        }
        if self.app.runtime.writes_left() == 0 && !self.app.runtime.has_input() {
            return self.left();
        }
        let Some(leaving) = &mut self.leaving else { return };
        let (answer, open) = (leaving.shared.answer.take(), leaving.window);
        match answer {
            Some(Choice::Stop) => return self.give_up(),
            Some(Choice::KeepWaiting) => return self.put_away(now),
            None => {}
        }
        match open {
            // The person closed it, which keeps the app waiting.
            Some(id) if !self.windows.iter().any(|window| window.public == id) => {
                self.put_away(now);
            }
            Some(_) => self.say_what(),
            None if leaving.opens <= now && self.away.is_none() => self.open_quit_window(),
            None => {}
        }
    }

    /// Nothing is left to wait for.
    fn left(&mut self) {
        self.close_quit_window();
        if let Some(leaving) = &mut self.leaving {
            leaving.done = true;
        }
    }

    /// The person will wait longer, without the window.
    fn put_away(&mut self, now: u64) {
        self.close_quit_window();
        if let Some(leaving) = &mut self.leaving {
            leaving.opens = now.saturating_add(nanos(MORE));
        }
    }

    /// The person will not wait: each write lost is named in the log.
    fn give_up(&mut self) {
        for write in self.app.runtime.writes() {
            match write {
                Waited::Task { command, .. } => log::info(format_args!(
                    "not saved: the write of {command} had not ended when the person stopped the app"
                )),
                Waited::File(path) => log::info(format_args!(
                    "not saved: {} had not been written when the person stopped the app",
                    path.display()
                )),
            }
        }
        self.app.runtime.stop_writes();
        self.say_signed_out();
        self.left();
    }

    fn close_quit_window(&mut self) {
        let Some(id) = self.leaving.as_mut().and_then(|leaving| leaving.window.take()) else {
            return;
        };
        if let Some(window) = self.windows.iter_mut().find(|window| window.public == id) {
            window.enter();
            window.close(&mut self.app);
            self.retire_closed();
        }
    }

    fn open_quit_window(&mut self) {
        let Some(shared) = self.leaving.as_ref().map(|leaving| Rc::clone(&leaving.shared)) else {
            return;
        };
        *shared.words.borrow_mut() = self.waiting_for();
        let (component, spec) =
            Window::new(QuitWindow(shared)).size(SIZE.0, SIZE.1).private().into_parts();
        let public = PublicId::new();
        context::window_asked(public, std::any::TypeId::of::<QuitWindow>(), None);
        let root = self.app.runtime.open_root(component);
        or_logged(self.open_window(public, root, &spec, Opening::default()));
        if let Some(leaving) = &mut self.leaving {
            leaving.window = Some(public);
        }
    }

    /// Has the window say what the app waits for now.
    fn say_what(&mut self) {
        let words = self.waiting_for();
        let Some(leaving) = &self.leaving else { return };
        if *leaving.shared.words.borrow() != words {
            *leaving.shared.words.borrow_mut() = words;
            self.app.runtime.rebuild_every_view(SystemValue::Stored);
        }
    }

    /// The app's name, as its windows are titled by.
    pub(crate) fn app_name(&self) -> String {
        app::name_in(&self.app.shared.translations).unwrap_or_else(|| self.options.title.clone())
    }

    /// "Notes is saving Plans", for the first write not done.
    fn waiting_for(&self) -> Option<Text> {
        let name = self.app_name();
        let what = match self.app.runtime.writes().next()? {
            Waited::Task { command, name } => {
                name.unwrap_or_else(|| Text::message(command.replace('.', "-")))
            }
            Waited::File(_) => Text::message("dukui-quit-settings"),
        };
        Some(Text::message("dukui-quit-saving").arg("app", name).arg("what", what))
    }
}
