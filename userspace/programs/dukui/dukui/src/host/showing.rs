// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `cx.show_in_folder` asks: docd(8) is asked on the blocking pool,
//! since it may have to look for the file first, and has the desktop open
//! Atlas. When a file is not shown and nothing says so, start at
//! [`WindowHost::say_not_shown`].

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::{io, mem};

use dukui_platform::Platform;

use super::{Common, WindowHost};
use crate::file::FileRef;
use crate::file::service::NotDone;
use crate::pool::{self, BlockingKind};
use crate::{Priority, Text, log};

/// A file that docd is asked to have shown.
#[derive(Debug)]
pub(super) struct Showing {
    file: FileRef,
    done: Receiver<Result<(), NotDone>>,
}

impl WindowHost {
    /// Has each file shown in its folder that the app asked for in this
    /// window.
    pub(super) fn show_in_folders<P: Platform>(&mut self, app: &mut Common<P>) {
        for file in app.runtime.take_folder_asks(self.root) {
            let (answer, done) = mpsc::channel();
            if let Some(service) = app.runtime.service().cloned() {
                let (waker, asked) = (app.event_loop.waker(), file.clone());
                let job = move || {
                    // A window that closed meanwhile has no one to tell.
                    let _ = answer.send(service.show(&asked.path()));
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
        self.showing.len()
    }
}
