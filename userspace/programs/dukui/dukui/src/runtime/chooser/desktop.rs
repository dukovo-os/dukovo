// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's chooser over a window of the app's (section 7.3 of the
//! Atlas design, ADR 1226): Atlas's, which docd(8) has opened, and which
//! hands the app what the person chose.
//!
//! The window server names the window first ([`Runtime::chooser_wanted`]),
//! for the chooser to be put over it. docd is then asked on a thread of its
//! own, as the person takes their time. A window that closes takes its
//! chooser with it. Where there is no desktop to open one, or it ends before
//! the person was done, DukUI's own chooser opens in its place, so that an
//! app is always answered by the person.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use file_work::apps::{self, Choose, How, Refused};

use super::{Ask, Asking, By, Choosers, Mode, Runtime};
use crate::chooser::kind_name;
use crate::file::FileRef;
use crate::file::service::{Closer, NotDone, Service};
use crate::ids::InstanceId;
use crate::log;
use crate::task::Event;
use crate::text::Text;

/// A chooser of the desktop's that a window waits for.
pub(super) struct Away {
    number: u64,
    ask: Ask,
    by: By,
    stage: Stage,
}

/// How far it is.
enum Stage {
    /// The window has no name for other programs yet, and whether it was
    /// asked for.
    Nameless { asked: bool },
    /// docd was asked. It is closed with this.
    Asked { _open: Open },
}

/// What the person did with the desktop's chooser.
pub(crate) struct Chosen {
    window: InstanceId,
    number: u64,
    files: Result<Vec<FileRef>, NotDone>,
}

/// The connection by which a chooser is open, which closes it as it is
/// dropped. It is there once docd was reached.
#[derive(Default)]
struct Open(Arc<Mutex<Link>>);

#[derive(Default)]
enum Link {
    #[default]
    Awaited,
    There(
        #[cfg_attr(
            any(target_os = "linux", target_os = "radix"),
            expect(dead_code, reason = "it is held to be dropped")
        )]
        Closer,
    ),
    /// Nobody waits any more.
    Closed,
}

impl Drop for Open {
    fn drop(&mut self) {
        *locked(&self.0) = Link::Closed;
    }
}

fn locked(link: &Mutex<Link>) -> MutexGuard<'_, Link> {
    // Each change is one assignment.
    link.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Away {
    pub(super) fn mode(&self) -> Mode {
        self.ask.mode
    }
}

impl Choosers {
    /// Has `window` wait for the desktop's chooser.
    pub(super) fn send_away(&mut self, window: InstanceId, ask: Ask, by: By) {
        self.asked += 1;
        let stage = Stage::Nameless { asked: false };
        self.away.insert(window, Away { number: self.asked, ask, by, stage });
    }

    /// Ends the desktop's chooser over `window`, and gives back who waits
    /// for it, if there is one.
    pub(super) fn end_away(&mut self, window: InstanceId) -> Option<By> {
        Some(self.away.remove(&window)?.by)
    }
}

/// What docd is told of `ask`, over the window that is named `window`, with
/// its texts as `words` gives them.
fn told(ask: &Ask, window: String, words: &dyn Fn(&Text) -> String) -> Choose {
    let how = match ask.mode {
        Mode::Open { many: false } => How::One,
        Mode::Open { many: true } => How::Many,
        Mode::Folder => How::Folder,
        Mode::Save => How::Save(ask.name.clone()),
    };
    let kinds = ask.kinds.iter().map(|kind| apps::Kind {
        name: words(&kind_name(*kind)),
        endings: kind.extensions().into_iter().map(str::to_owned).collect(),
    });
    // A kind that no name tells would show no file.
    let kinds = kinds.filter(|kind| !kind.endings.is_empty()).collect();
    // docd knows the folder of a file that it handed over by itself, and the
    // app does not.
    let folder = ask.beside.as_ref().and_then(|file| {
        let path = file.path();
        let named = if file.has_neighbors() { path.parent()? } else { &path };
        named.to_str().map(str::to_owned)
    });
    Choose { how, kinds, title: ask.title.as_ref().map(words), window, folder }
}

/// Has the person choose, by `service`, until they are done or `link` is
/// closed.
fn chosen(
    service: &Arc<Service>,
    choose: Choose,
    link: &Mutex<Link>,
) -> Result<Vec<FileRef>, NotDone> {
    let choosing = service.choose(choose)?;
    let closer = choosing.closer()?;
    {
        let mut link = locked(link);
        if matches!(*link, Link::Closed) {
            return Ok(Vec::new());
        }
        *link = Link::There(closer);
    }
    choosing.wait()
}

impl Runtime {
    /// Whether the window server is to name `window` for a chooser of the
    /// desktop's, which this says once for each.
    pub(crate) fn chooser_wanted(&mut self, window: InstanceId) -> bool {
        let stage = self.choosers.away.get_mut(&window).map(|away| &mut away.stage);
        let Some(Stage::Nameless { asked }) = stage else { return false };
        !std::mem::replace(asked, true)
    }

    /// The window server is gone, and with it the names of windows that were
    /// on their way: a chooser asks for its window's again.
    pub(crate) fn names_are_gone(&mut self) {
        for away in self.choosers.away.values_mut() {
            if let Stage::Nameless { asked } = &mut away.stage {
                *asked = false;
            }
        }
    }

    /// The window server named `window`: `name`. The chooser that waits for
    /// it opens, with its texts as `words` gives them.
    pub(crate) fn choose_over(
        &mut self,
        window: InstanceId,
        name: String,
        words: &dyn Fn(&Text) -> String,
    ) {
        let Some(service) = self.clipboard.service().cloned() else { return };
        let Some(away) = self.choosers.away.get_mut(&window) else { return };
        if !matches!(away.stage, Stage::Nameless { .. }) {
            return;
        }
        let choose = told(&away.ask, name, words);
        let (number, open) = (away.number, Open::default());
        let (link, inbox) = (Arc::clone(&open.0), Arc::clone(self.tasks.inbox()));
        away.stage = Stage::Asked { _open: open };
        let ask = move || {
            let files = match chosen(&service, choose.clone(), &link) {
                // The person took the file back that it was to begin at.
                Err(NotDone::Refused(Refused::NotYours)) if choose.folder.is_some() => {
                    chosen(&service, Choose { folder: None, ..choose }, &link)
                }
                files => files,
            };
            inbox.push(Event::Chosen(Chosen { window, number, files }));
        };
        if let Err(error) = thread::Builder::new().name("dukui-chooser".to_owned()).spawn(ask) {
            self.choose_here(window, &format_args!("no thread to wait for it: {error}"));
        }
    }

    /// The desktop's chooser did not open over `window`, for the reason
    /// `why`: DukUI's own does.
    pub(crate) fn choose_here(&mut self, window: InstanceId, why: &dyn std::fmt::Display) {
        let Some(Away { ask, by, .. }) = self.choosers.away.remove(&window) else { return };
        log::info(format_args!("DukUI's own chooser opens, not the desktop's: {why}"));
        self.open_own_chooser(window, ask, by);
    }

    /// The person is done with the desktop's chooser over a window, or it
    /// did not open.
    pub(in crate::runtime) fn chosen_there(&mut self, chosen: Chosen) {
        let Chosen { window, number, files } = chosen;
        if self.choosers.away.get(&window).is_none_or(|away| away.number != number) {
            return;
        }
        match files {
            Ok(files) => self.answer_away(window, files),
            // Another program of the app's has one over the same window, or
            // the desktop's did open and what was chosen there is gone since.
            // DukUI's own would show an app in a sandbox none of the
            // person's files.
            Err(why @ NotDone::Refused(Refused::Busy | Refused::Failed(_))) => {
                log::info(format_args!("nothing was chosen: {why}"));
                self.answer_away(window, Vec::new());
            }
            Err(why) => self.choose_here(window, &why),
        }
    }

    /// Ends the desktop's chooser over `window` and sends its asker the
    /// answer, `files`.
    pub(super) fn answer_away(&mut self, window: InstanceId, files: Vec<FileRef>) {
        let Some(By { asker, chain, reply }) = self.choosers.end_away(window) else { return };
        let command = chain.making(|| reply(files));
        self.note_answer(Asking::Files { window, folder: None }, asker, &*command);
        self.send_answer(asker, command, chain);
    }
}
