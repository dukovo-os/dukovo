// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The captures of an app, from `cx.capture` until the window server says
//! that one is over. Each request waits for the permission where the person
//! was not asked for it yet, then for its window to send it, then for what
//! the person picks. Where one is answered with no picker, the log says why.

use std::sync::{Arc, Weak};

use dukui_platform::Waker;
use dukui_platform::capture::{How, Link, Told};

use super::Runtime;
use crate::capture::{CaptureAsk, CaptureEnded, CaptureError, CaptureStream, Feed, Got};
use crate::ids::InstanceId;
use crate::image::Image;
use crate::permission::{PermissionKind, PermissionState};
use crate::pool::ask::Ask;
use crate::{Priority, log};

/// The most requests that wait at once; the window server has one picker.
const WAITING_MOST: usize = 8;

/// The captures of one app.
#[derive(Default)]
pub(crate) struct Capturing {
    /// The number of the last request that was sent.
    last: u32,
    /// Those that may be sent, each with its window.
    asks: Vec<(InstanceId, CaptureAsk)>,
    /// Those sent whose answer the app does not have yet.
    sent: Vec<Sent>,
    /// The streams the app has, by the number each was sent with.
    streams: Vec<(u32, Weak<Feed>)>,
    /// The pictures that the pool makes for the app.
    pictures: Vec<(CaptureAsk, Ask<Option<Image>>)>,
}

/// A request that the window server has.
struct Sent {
    number: u32,
    window: InstanceId,
    ask: CaptureAsk,
    feed: Arc<Feed>,
}

impl Runtime {
    /// Takes the request `ask` of the window `window`. One of a chain that
    /// the person did not begin asks nobody.
    pub(crate) fn take_capture(&mut self, window: InstanceId, ask: CaptureAsk) {
        if !ask.chain.origin().is_person() || self.is_from_outside(&ask.chain) {
            log::info(format_args!(
                "cx.capture runs only for the person's own command; it is answered NotThePerson"
            ));
            self.refuse_capture(ask, CaptureError::NotThePerson);
            return;
        }
        if self.capturing.asks.len() + self.capturing.sent.len() >= WAITING_MOST {
            log::info(format_args!(
                "{WAITING_MOST} requests of cx.capture wait for their answer; one more is \
                 answered NotNow"
            ));
            self.refuse_capture(ask, CaptureError::NotNow);
            return;
        }
        match (crate::permission::current(PermissionKind::ScreenCapture), ask.reason.clone()) {
            (PermissionState::NotAsked, Some(reason)) => {
                self.ask_to_capture(window, ask, reason);
            }
            (state, _) => self.capture_decided(window, ask, state),
        }
    }

    /// The permission of `ask` stands at `state`, which the person said or
    /// did not.
    pub(crate) fn capture_decided(
        &mut self,
        window: InstanceId,
        ask: CaptureAsk,
        state: PermissionState,
    ) {
        match state {
            PermissionState::Granted | PermissionState::GrantedOnce => {
                // A window that closed meanwhile asks for nothing.
                if self.window_of(ask.to).is_some() {
                    self.capturing.asks.push((window, ask));
                }
            }
            // A question that was not answered may be put again.
            PermissionState::NotAsked if ask.reason.is_some() => {
                self.refuse_capture(ask, CaptureError::NotNow);
            }
            PermissionState::NotAsked | PermissionState::Denied | PermissionState::Restricted => {
                self.refuse_capture(ask, CaptureError::NotAllowed);
            }
        }
    }

    /// The requests of the window `window` to send, in order.
    pub(crate) fn take_capture_asks(&mut self, window: InstanceId) -> Vec<CaptureAsk> {
        self.capturing.asks.extract_if(.., |(asking, _)| *asking == window).map(|it| it.1).collect()
    }

    /// The number the next request is sent with.
    pub(crate) fn capture_number(&mut self) -> u32 {
        self.capturing.last = self.capturing.last.wrapping_add(1);
        self.capturing.last
    }

    /// The request `ask` of `window` was sent with `number`.
    pub(crate) fn capture_sent(
        &mut self,
        number: u32,
        window: InstanceId,
        ask: CaptureAsk,
        link: Arc<dyn Link>,
    ) {
        self.capturing.sent.push(Sent { number, window, ask, feed: Feed::new(link) });
    }

    /// Takes in what the window server told of the capture `number`. The loop
    /// of `waker` is woken when a picture is made.
    pub(crate) fn capture_told(&mut self, number: u32, told: Told, waker: Option<Waker>) {
        let Some(at) = self.capturing.sent.iter().position(|sent| sent.number == number) else {
            self.capturing.streams.retain(|(_, feed)| feed.strong_count() > 0);
            let stream = self.capturing.streams.iter().find(|(of, _)| *of == number);
            if let Some(feed) = stream.and_then(|(_, feed)| feed.upgrade()) {
                feed.hear(told);
            }
            return;
        };
        let sent = &self.capturing.sent[at];
        match (sent.ask.how, told) {
            (How::Stream, Told::Chosen { token, .. }) => {
                let Sent { ask, feed, .. } = self.capturing.sent.remove(at);
                self.capturing.streams.push((number, Arc::downgrade(&feed)));
                // Without a stream to hold it the feed ends the capture.
                let stream = CaptureStream::new(Arc::clone(&feed), token);
                if stream.is_none() {
                    log::info(format_args!("a capture came with no token: it is ended"));
                    feed.end(CaptureEnded::Failed);
                }
                self.answer_capture(ask, stream.map(Got::Stream).ok_or(CaptureError::Failed));
            }
            (_, Told::Ended(reason)) => {
                let Sent { ask, feed, .. } = self.capturing.sent.remove(at);
                feed.hear(Told::Ended(reason));
                let error = CaptureError::of(reason);
                if error == CaptureError::NotNow {
                    log::info(format_args!(
                        "the person was not asked what to capture: the window server asks only \
                         just after they pressed something in the app, and one thing at a time"
                    ));
                }
                self.answer_capture(ask, Err(error));
            }
            (How::Picture, told @ Told::Frame(_)) => {
                let Sent { ask, feed, .. } = self.capturing.sent.remove(at);
                feed.hear(told);
                let frame = feed.newest().map(|(_, frame)| frame);
                feed.end(CaptureEnded::Dropped);
                let work = move || frame.and_then(|frame| frame.image().ok());
                let picture = Ask::start(Priority::UserInitiated, waker, work);
                self.capturing.pictures.push((ask, picture));
            }
            (_, told) => sent.feed.hear(told),
        }
    }

    /// Hands the app the pictures that were made since.
    pub(crate) fn answer_captured(&mut self) {
        let made: Vec<_> =
            self.capturing.pictures.extract_if(.., |(_, picture)| picture.is_ready()).collect();
        for (ask, picture) in made {
            let picture = picture.take().flatten().map(Got::Picture);
            self.answer_capture(ask, picture.ok_or(CaptureError::Failed));
        }
    }

    /// The window server ended: nobody answers what was sent to it, and no
    /// frame comes any more.
    pub(crate) fn captures_ended(&mut self) {
        for (_, stream) in std::mem::take(&mut self.capturing.streams) {
            if let Some(feed) = stream.upgrade() {
                feed.end(CaptureEnded::Away);
            }
        }
        let sent = std::mem::take(&mut self.capturing.sent).into_iter().map(|sent| sent.ask);
        let unsent = std::mem::take(&mut self.capturing.asks).into_iter().map(|(_, ask)| ask);
        for ask in sent.chain(unsent).collect::<Vec<_>>() {
            self.refuse_capture(ask, CaptureError::NotNow);
        }
    }

    /// The window `window` closed: what it asked for is gone with it, and so
    /// is the picker.
    pub(crate) fn drop_capture_asks(&mut self, window: InstanceId) {
        self.capturing.asks.retain(|(asking, _)| *asking != window);
        for sent in self.capturing.sent.extract_if(.., |sent| sent.window == window) {
            sent.feed.end(CaptureEnded::Dropped);
        }
    }

    /// Sends what the person's choice came to, which begins a new chain of
    /// theirs.
    fn answer_capture(&mut self, ask: CaptureAsk, got: Result<Got, CaptureError>) {
        let (to, command, chain) = ask.answer(got);
        self.send_answer(to, command, chain);
    }

    /// Answers `ask`, about which nobody was asked, in its own chain, which
    /// keeps what it met.
    pub(crate) fn refuse_capture(&mut self, ask: CaptureAsk, why: CaptureError) {
        let (to, command, chain) = ask.answer(Err(why));
        self.send_in(to, command, chain);
    }
}
