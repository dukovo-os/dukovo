// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags between programs (section 7.4 of the Atlas design, ADR 1227).
//!
//! What another program drags over a window of the app's becomes a drag
//! session as one of the app's own is, asked of the same targets, with
//! three differences. Only its kinds are known until it is dropped: the
//! data is read then, off the UI thread, as a source's `later` data is
//! made. windowd draws its picture, and the window only what stands beside
//! that. And it ends with a word to its program.
//!
//! Files come by a ticket of docd's, which hands them to this app, to be
//! read alone unless the person held Alt as they dropped them.

use std::io;
use std::sync::Arc;

use dukui_platform::{Button, DragEnd, DropEffect, Incoming, Platform};

use super::{AppDrag, Carrier, Common, HeldDrop, Session, State, Whose, WindowHost};
use crate::clipboard::{ClipboardData, DataKind, Piped, brought, pick};
use crate::drag::{DragData, DropOperation, Wanted};
use crate::file::service::Service;
use crate::layout::{Point, Size};
use crate::log;

impl AppDrag {
    /// The drag that another program brought over a window of the app's.
    pub(in crate::host) fn brought(incoming: Incoming) -> AppDrag {
        let modifiers = incoming.held;
        AppDrag { from: Whose::Theirs(incoming), session: None, modifiers }
    }
}

impl<P: Platform> Common<P> {
    /// Whether windowd carries a drag that the app started.
    pub(in crate::host) fn drags(&self) -> bool {
        matches!(self.drag, Some(AppDrag { from: Whose::Own(_), .. }))
    }
}

/// The data of `incoming`, whose files `service` hands over.
fn data_of(incoming: &Incoming, service: Option<Arc<Service>>) -> DragData {
    let held = brought(incoming.kinds.clone(), service.as_ref());
    let kinds: Vec<DataKind> =
        DataKind::ALL.into_iter().filter(|kind| pick(&held, &[*kind]).is_some()).collect();
    let operations = incoming.effects.iter().copied().map(DropOperation::of).collect();
    // The person says what happens with those they are asked of, and files
    // are moved by whoever takes them: its program has nothing to take away.
    let stays = incoming.asks || kinds.contains(&DataKind::Files);
    let (from, told) = (Arc::clone(&incoming.data), Arc::clone(&incoming.data));
    let read = move |wanted: &Wanted| {
        let mut read: Option<ClipboardData> = None;
        for kind in &wanted.kinds {
            let Some((kind, mime)) = pick(&held, &[*kind]) else { continue };
            let service = service.clone();
            let piped = from.receive(&mime).map_err(io::Error::other).and_then(|pipe| {
                let piped = Piped { kind, mime, pipe, service, change: wanted.change };
                piped.read().map_err(io::Error::other)
            });
            match piped {
                Ok(data) => {
                    read = Some(match read {
                        Some(before) => before.and(data),
                        None => data,
                    });
                }
                Err(error) => log::info(format_args!("what was dropped was not read: {error}")),
            }
        }
        read.ok_or_else(|| io::Error::other("the other app did not hand it over"))
    };
    let tell = move |done: Option<DropOperation>| {
        told.finish(done.map(|done| if stays { DropEffect::Copy } else { done.effect() }));
    };
    DragData::brought((kinds, operations), read, tell)
}

impl WindowHost {
    /// The session of the drag that another program brings to this window,
    /// at `at`, if one does.
    pub(super) fn brought_here<P: Platform>(
        &self,
        app: &Common<P>,
        at: Point,
    ) -> Option<Box<Session>> {
        let Some(AppDrag { from: Whose::Theirs(incoming), .. }) = &app.drag else { return None };
        let data = data_of(incoming, app.runtime.service().cloned());
        let mut session = Session::new(self.root, self.view.clone()?, data, at);
        (session.carrier, session.brought) = (Carrier::Desktop, true);
        if incoming.asks {
            session.button = Button::Secondary;
        }
        Some(Box::new(session))
    }

    /// Has the caption and the ring stand beside the picture that windowd
    /// draws of another program's drag, with the pointer at `at`.
    pub(in crate::host) fn show_beside<P: Platform>(&mut self, app: &Common<P>, at: Point) {
        let Some(AppDrag { from: Whose::Theirs(incoming), .. }) = &app.drag else { return };
        let State::Dragging(session) = &mut self.drag.state else { return };
        let (place, text_size) = (incoming.picture, self.tree.env().text_size);
        session.grab = Point::new(-place.x / text_size, -place.y / text_size);
        let size = Size::new(place.width / text_size, place.height / text_size);
        let corner = Point::new(at.x - session.grab.x, at.y - session.grab.y);
        self.tree.set_drag_beside(size, corner, session.grab);
    }

    /// The picture of another program's drag, which this window may have,
    /// is of another size or lies elsewhere.
    pub(in crate::host) fn beside_changed<P: Platform>(&mut self, app: &Common<P>) {
        if let State::Dragging(session) = &self.drag.state {
            let at = session.pointer;
            self.show_beside(app, at);
        }
    }

    /// The drag `session`, which began in this window and was over none of
    /// the app's, ended as `end` says.
    pub(in crate::host) fn carried_away<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        mut session: Box<Session>,
        end: DragEnd,
    ) {
        let effect = match end {
            DragEnd::Elsewhere(effect) => effect,
            DragEnd::LetGo => return self.let_go_outside(app, session),
            DragEnd::Here | DragEnd::Nowhere => return self.end_drag(app, *session),
        };
        // Whoever takes files does with them what the drop does.
        let files = session.kinds.contains(&DataKind::Files);
        let operation = if files { DropOperation::Copy } else { DropOperation::of(effect) };
        let mut drop = HeldDrop {
            done: session.data.take_done_alone(),
            root: session.root,
            view: session.view,
            source: session.source,
            operation,
            count: session.data.how_many(),
            name: None,
        };
        self.say_dropped(&mut drop);
        let source = (drop.root, &drop.view, &drop.source[..]);
        self.tell_source(app, &mut drop.done, source, Some(operation));
    }
}
