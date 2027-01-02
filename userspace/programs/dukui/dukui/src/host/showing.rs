// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `cx.show_in_folder` and `cx.open_url` ask of the system: docd(8)
//! is asked on the blocking pool, since it may have to look for the file or
//! the app first, and has the desktop open it. When a file is not shown or a
//! link not opened and nothing says so, start at
//! [`WindowHost::say_not_shown`] and [`WindowHost::say_not_opened`].
//!
//! A token of the person's press goes along, so that what opens comes in
//! front. The window server judges it, and what it finds no press for opens
//! behind (windowd(8), `activation`).

use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;
use std::{io, mem};

use dukui_platform::Platform;

use super::{Common, WindowHost};
use crate::file::FileRef;
use crate::file::service::NotDone;
use crate::pool::{self, BlockingKind};
use crate::{Origin, Priority, Text, Url, log};

/// How long the window server has to give a token: what opens without one
/// opens behind, and a window server that is this late has more to do than
/// to bring a window forward.
const TOKEN_WITHIN: Duration = Duration::from_secs(1);

/// The token that the window server gives, once it does. It is waited for on
/// the blocking pool, since the event loop is what hears it.
fn token(press: Option<Receiver<String>>) -> Option<String> {
    press?.recv_timeout(TOKEN_WITHIN).ok()
}

/// A link that docd is asked to have opened.
#[derive(Debug)]
pub(super) struct Opening {
    link: Url,
    done: Receiver<Result<(), NotDone>>,
}

/// A file that docd is asked to have shown.
#[derive(Debug)]
pub(super) struct Showing {
    file: FileRef,
    done: Receiver<Result<(), NotDone>>,
}

impl<P: Platform> Common<P> {
    /// Asks docd to have `link` opened, which the chain that `by` began
    /// opens, and gives what tells of the answer; none where there is no
    /// docd. A press of the person's goes along in a chain of theirs alone,
    /// and the name of a client or a page with what it opens.
    pub(super) fn ask_to_open(
        &mut self,
        link: &Url,
        by: &Origin,
    ) -> Option<Receiver<Result<(), NotDone>>> {
        let service = self.runtime.service().cloned()?;
        let press = by.is_person().then(|| self.platform.press_token()).flatten();
        let client = match by {
            Origin::Person | Origin::App => None,
            Origin::Client(client) => Some(client.name().to_owned()),
            Origin::Page(page) => Some(page.as_str().to_owned()),
        };
        let (answer, done) = mpsc::channel();
        let (waker, address) = (self.event_loop.waker(), link.as_str().to_owned());
        let job = move || {
            let _ = answer.send(service.link(address, token(press), client));
            waker.wake();
        };
        pool::pools().blocking.push(
            Priority::UserInitiated,
            BlockingKind::App,
            false,
            Box::new(job),
        );
        Some(done)
    }
}

impl WindowHost {
    /// Hands `link`, which the chain that `by` began opens, to the platform,
    /// or where that opens none, to docd.
    pub(super) fn open_outside<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        link: Url,
        by: &Origin,
    ) {
        if app.platform.open_link(link.as_str()) {
            return;
        }
        match app.ask_to_open(&link, by) {
            Some(done) => self.opening.push(Opening { link, done }),
            None => self.say_not_opened(app, &link),
        }
    }

    /// The page of Help that says what the window does, or the part of it
    /// that the person is in.
    pub(super) fn help_page(&self) -> Option<Rc<str>> {
        self.tree.help_page().or_else(|| self.help.as_deref().map(Rc::from))
    }

    /// Opens the window's page of Help, or says that there is none.
    pub(super) fn open_help<P: Platform>(&mut self, app: &mut Common<P>) {
        let page = self.help_page().and_then(|page| crate::permission::help_address(&page));
        match page {
            Some(address) => app.runtime.open_for_control(address),
            None => {
                app.runtime.show_note(self.root, Text::message("dukui-help-none"));
            }
        }
    }

    /// Says that no app opens `link`: the place of the window that offers
    /// browsers of the Store for a web link (docs/deferred.md).
    fn say_not_opened<P: Platform>(&self, app: &mut Common<P>, link: &Url) {
        app.runtime.show_note(self.root, crate::permission::unopened(link));
    }

    /// Has each file shown in its folder that the app asked for in this
    /// window.
    pub(super) fn show_in_folders<P: Platform>(&mut self, app: &mut Common<P>) {
        for file in app.runtime.take_folder_asks(self.root) {
            let (answer, done) = mpsc::channel();
            if let Some(service) = app.runtime.service().cloned() {
                let (waker, asked) = (app.event_loop.waker(), file.clone());
                let press = app.platform.press_token();
                let job = move || {
                    // A window that closed meanwhile has no one to tell.
                    let _ = answer.send(service.show(&asked.path(), token(press)));
                    waker.wake();
                };
                pool::pools().blocking.push(
                    Priority::UserInitiated,
                    BlockingKind::App,
                    false,
                    Box::new(job),
                );
                self.showing.push(Showing { file, done });
            } else if cfg!(not(feature = "testing")) {
                let nobody = NotDone::Gone(io::ErrorKind::NotFound.into());
                self.say_not_shown(app, &file, &nobody);
            }
        }
    }

    /// Tells the person of each file that could not be shown since the last
    /// turn.
    pub(super) fn end_showing<P: Platform>(&mut self, app: &mut Common<P>) {
        for opening in mem::take(&mut self.opening) {
            match opening.done.try_recv() {
                Err(TryRecvError::Empty) => self.opening.push(opening),
                Ok(Ok(())) | Err(TryRecvError::Disconnected) => {}
                Ok(Err(why)) => {
                    log::info(format_args!("a link is not opened: {why}"));
                    self.say_not_opened(app, &opening.link);
                }
            }
        }
        for showing in mem::take(&mut self.showing) {
            match showing.done.try_recv() {
                Err(TryRecvError::Empty) => self.showing.push(showing),
                // The pool drops a job only when the app ends.
                Ok(Ok(())) | Err(TryRecvError::Disconnected) => {}
                Ok(Err(why)) => self.say_not_shown(app, &showing.file, &why),
            }
        }
    }

    fn say_not_shown<P: Platform>(&self, app: &mut Common<P>, file: &FileRef, why: &NotDone) {
        log::info(format_args!("a file is not shown in its folder: {why}"));
        let text = Text::message("dukui-show-in-folder-failed")
            .arg("name", file.shown_name())
            .arg("reason", why.reason());
        app.runtime.show_note(self.root, text);
    }

    /// How many files docd is still asked to have shown.
    pub(super) fn showing_left(&self) -> usize {
        self.showing.len() + self.opening.len()
    }
}
