// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Capturing a screen, a window or a part of a screen (section 22.12 of the
//! design, ADR 1274, dukovo-capture(7)).
//!
//! `cx.capture(request, make)` has the window server ask the person what the
//! app may see, on a picker of its own: the app never learns what else there
//! is to pick. What comes of it is a [`CaptureStream`], whose frames a task
//! reads, or for [`CaptureRequest::screenshot`] one
//! [`Image`](crate::Image). Nothing is captured for anyone but the person:
//! in every chain that they did not begin the answer is
//! [`CaptureError::NotThePerson`].
//!
//! ```
//! use dukui::capture::{CaptureEnded, CaptureError};
//! use dukui::prelude::*;
//!
//! #[derive(Commands)]
//! enum Call {
//!     #[command(internal, uses("screen.capture"))]
//!     ShareScreen,
//!     #[command(internal)]
//!     Sharing(Result<CaptureStream, CaptureError>),
//!     #[command(internal)]
//!     Ended(CaptureEnded),
//! }
//!
//! struct Meeting {
//!     sharing: Option<CaptureStream>,
//! }
//!
//! impl Component for Meeting {
//!     type Command = Call;
//!
//!     fn view(&self) -> Element<Call> {
//!         let preview = self
//!             .sharing
//!             .as_ref()
//!             .map(|stream| capture_view(stream, Text::verbatim("What the others see")));
//!         col![button(Call::ShareScreen), preview].into_element()
//!     }
//!
//!     fn run(&mut self, command: Call, cx: &mut Cx<Self>) {
//!         match command {
//!             Call::ShareScreen => {
//!                 let why = Text::verbatim("Meeting shows the others what you pick.");
//!                 cx.capture(CaptureRequest::stream(why).max_rate(30), Call::Sharing);
//!             }
//!             Call::Sharing(Ok(stream)) => {
//!                 let (mut frames, ended) = (stream.frames(), stream.ended());
//!                 let send = async move {
//!                     let mut pixels = Vec::new();
//!                     while let Some(frame) = frames.next().await {
//!                         if frame.read(&mut pixels).is_ok() {
//!                             // An encoder takes the pixels to the others.
//!                         }
//!                     }
//!                     ended.await
//!                 };
//!                 cx.spawn(send, Call::Ended);
//!                 self.sharing = Some(stream);
//!             }
//!             // It was dropped here, and another may go on already.
//!             Call::Ended(CaptureEnded::Dropped) => {}
//!             Call::Sharing(Err(_)) | Call::Ended(_) => self.sharing = None,
//!         }
//!     }
//! }
//! ```
//!
//! The window server draws no more frames than are taken: an app has two at
//! the most until it drops one, so a slow reader is given fewer and never old
//! ones. When nothing captures although it should, the app's log says why
//! where the app is at fault, and windowd's (`log desktop windowd`) where a
//! picker did not show.

use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::ops::BitOr;
use std::panic::Location;
use std::sync::Arc;

use dukui_platform::capture::{Asks, How, Kind, Pointer, RATE_MOST, Reason, Wants, is_token};
use serde::{Deserialize, Deserializer, Serialize};

use crate::chain::Chain;
use crate::command::{AnyCommand, Commands};
use crate::cx::UiCall;
use crate::ids::Address;
use crate::image::Image;
use crate::{Component, Cx, Text, context};

mod feed;
#[cfg(test)]
mod feed_tests;
#[cfg(all(test, feature = "testing"))]
mod tests;
mod view;

pub(crate) use feed::Feed;
pub use feed::{CaptureArea, CaptureFrame, CaptureFrames};
pub use view::{CaptureView, capture_view};

/// What the person may pick from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureSources {
    screens: bool,
    windows: bool,
}

impl CaptureSources {
    /// The screens, whole; for a screenshot also a part of one, which the
    /// person marks.
    pub const SCREENS: CaptureSources = CaptureSources { screens: true, windows: false };
    /// The windows, each by itself, also where another covers it.
    pub const WINDOWS: CaptureSources = CaptureSources { screens: false, windows: true };
}

impl BitOr for CaptureSources {
    type Output = CaptureSources;

    fn bitor(self, other: CaptureSources) -> CaptureSources {
        CaptureSources {
            screens: self.screens || other.screens,
            windows: self.windows || other.windows,
        }
    }
}

/// Where the pointer is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureCursor {
    /// Drawn into each frame.
    #[default]
    Drawn,
    /// Nowhere.
    Hidden,
    /// Beside each frame, as [`CaptureFrame::pointer`], for an app that
    /// draws it itself. A picture has none.
    Metadata,
}

/// What `cx.capture` asks the person for: with
/// [`stream`](CaptureRequest::stream) frames for as long as the app keeps the
/// [`CaptureStream`], with [`screenshot`](CaptureRequest::screenshot) one
/// [`Image`](crate::Image).
///
/// It carries the app's own sentence on why it captures, which the system
/// quotes where it asks whether the app may capture at all: the first time.
#[derive(Clone, Debug)]
#[must_use = "`cx.capture` asks it"]
pub struct CaptureRequest<T = CaptureStream> {
    what: What,
    sources: CaptureSources,
    cursor: CaptureCursor,
    /// How many frames a second at the most, or 0 for as many as the screen
    /// shows.
    rate: u32,
    gives: PhantomData<fn() -> T>,
}

/// Who says what is captured.
#[derive(Clone, Debug)]
enum What {
    /// The person, on the picker, for the app's reason.
    Picker(Text),
    /// The person, when they picked it before.
    Token(CaptureToken),
}

impl<T> CaptureRequest<T> {
    fn new(what: What) -> CaptureRequest<T> {
        CaptureRequest {
            what,
            sources: CaptureSources::SCREENS | CaptureSources::WINDOWS,
            cursor: CaptureCursor::Drawn,
            rate: 0,
            gives: PhantomData,
        }
    }

    /// Has the person pick from `sources` alone, and not from the screens and
    /// the windows. What a token stands for is picked already.
    pub fn sources(mut self, sources: CaptureSources) -> CaptureRequest<T> {
        self.sources = sources;
        self
    }

    /// Where the pointer is, which is drawn into the frames otherwise.
    pub fn cursor(mut self, cursor: CaptureCursor) -> CaptureRequest<T> {
        self.cursor = cursor;
        self
    }
}

impl<T: Captured> CaptureRequest<T> {
    /// What the window server is asked for.
    fn wants(&self) -> Wants {
        let one = T::HOW == How::Picture;
        let pointer = match self.cursor {
            CaptureCursor::Drawn => Pointer::Drawn,
            CaptureCursor::Metadata if !one => Pointer::Beside,
            CaptureCursor::Metadata | CaptureCursor::Hidden => Pointer::Hidden,
        };
        match &self.what {
            What::Token(CaptureToken(token)) => {
                Wants::Again { token: token.clone(), pointer, max_rate: self.rate }
            }
            What::Picker(_) => {
                let CaptureSources { screens, windows } = self.sources;
                let offered = [
                    (Kind::Screen, screens),
                    (Kind::Window, windows),
                    (Kind::Area, screens && one),
                ];
                let sources = offered.into_iter().filter(|(_, is)| *is).map(|(kind, _)| kind);
                let asks =
                    Asks { sources: sources.collect(), how: T::HOW, pointer, max_rate: self.rate };
                Wants::Pick(asks)
            }
        }
    }
}

impl CaptureRequest<CaptureStream> {
    /// Frames of what the person picks, for `reason`: what the app does with
    /// them, in a sentence.
    pub fn stream(reason: impl Into<Text>) -> CaptureRequest<CaptureStream> {
        CaptureRequest::new(What::Picker(reason.into()))
    }

    /// Frames of what the person picked before, without the picker. It starts
    /// for the person's own command as any capture does, while the app may
    /// still capture; otherwise, and where what they picked is gone, the app
    /// asks anew with [`stream`](CaptureRequest::stream).
    pub fn restore(token: &CaptureToken) -> CaptureRequest<CaptureStream> {
        CaptureRequest::new(What::Token(token.clone()))
    }

    /// No more than `frames` frames a second, from 1 to 240. Without it they
    /// come as fast as the screen shows them.
    pub fn max_rate(mut self, frames: u32) -> CaptureRequest<CaptureStream> {
        self.rate = frames.clamp(1, RATE_MOST);
        self
    }
}

impl CaptureRequest<Image> {
    /// One picture of what the person picks or marks, for `reason`: what the
    /// app does with it, in a sentence.
    pub fn screenshot(reason: impl Into<Text>) -> CaptureRequest<Image> {
        CaptureRequest::new(What::Picker(reason.into()))
    }
}

/// Why nothing is captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CaptureError {
    /// The person did not begin the chain that asked: a client, a web page
    /// or the app itself did, as from a timer.
    NotThePerson,
    /// The person picked nothing.
    Canceled,
    /// The picker did not show, as the person last pressed something in the
    /// app too long ago, or is asked something else.
    NotNow,
    /// The person did not allow the app to capture, or its manifest does not
    /// name `screen.capture`.
    NotAllowed,
    /// What the token stands for is gone, or the token counted already.
    Gone,
    /// The window server could not make a picture of it.
    Failed,
}

impl CaptureError {
    /// It in a sentence that the app may show.
    #[must_use]
    pub fn reason(self) -> Text {
        Text::message(match self {
            CaptureError::NotThePerson => "dukui-refused-capture",
            CaptureError::Canceled => "dukui-capture-canceled",
            CaptureError::NotNow => "dukui-capture-not-now",
            CaptureError::NotAllowed => "dukui-capture-not-allowed",
            CaptureError::Gone => "dukui-capture-gone",
            CaptureError::Failed => "dukui-capture-failed",
        })
    }

    /// What the window server's `reason` is before anything was captured.
    pub(crate) fn of(reason: Reason) -> CaptureError {
        match reason {
            // One that is done or stopped before its first frame gave none.
            Reason::Canceled | Reason::Stopped => CaptureError::Canceled,
            Reason::NotNow | Reason::Away => CaptureError::NotNow,
            Reason::NotAllowed | Reason::TakenBack => CaptureError::NotAllowed,
            Reason::Gone => CaptureError::Gone,
            Reason::Failed | Reason::Done => CaptureError::Failed,
        }
    }
}

/// Why a [`CaptureStream`] has no more frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CaptureEnded {
    /// The person pressed Stop.
    StoppedByPerson,
    /// The window closed, or the screen is no longer there.
    Gone,
    /// The person took the app's permission back.
    TakenBack,
    /// The person locked the session or left it, or the window server ended.
    Away,
    /// The window server could not go on.
    Failed,
    /// The app dropped the stream.
    Dropped,
}

impl CaptureEnded {
    fn of(reason: Reason) -> CaptureEnded {
        match reason {
            Reason::Stopped | Reason::Canceled => CaptureEnded::StoppedByPerson,
            Reason::Gone => CaptureEnded::Gone,
            Reason::TakenBack | Reason::NotAllowed => CaptureEnded::TakenBack,
            Reason::Away => CaptureEnded::Away,
            Reason::Failed | Reason::Done | Reason::NotNow => CaptureEnded::Failed,
        }
    }
}

crate::recording::kept::own_variants!(CaptureError {
    NotThePerson,
    Canceled,
    NotNow,
    NotAllowed,
    Gone,
    Failed
});

crate::recording::kept::own_variants!(CaptureEnded {
    StoppedByPerson,
    Gone,
    TakenBack,
    Away,
    Failed,
    Dropped
});

/// What has the same screen or window captured again without the picker
/// ([`CaptureRequest::restore`]). It counts once, for the session it was given
/// in: the stream it restores gives the next. An app that starts again within
/// the session may have stored it.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct CaptureToken(String);

impl CaptureToken {
    fn new(token: String) -> Option<CaptureToken> {
        is_token(token.as_bytes()).then_some(CaptureToken(token))
    }
}

impl<'de> Deserialize<'de> for CaptureToken {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<CaptureToken, D::Error> {
        // The window server ends the connection of an app that sends another.
        let malformed = || serde::de::Error::custom("this is not a token of a capture");
        CaptureToken::new(String::deserialize(from)?).ok_or_else(malformed)
    }
}

impl fmt::Debug for CaptureToken {
    /// Not the token itself, which has what it stands for captured.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CaptureToken(..)")
    }
}

/// What the person picked, as frames for as long as the app keeps the stream
/// or a clone of it. The system shows meanwhile who captures what, with a
/// Stop.
pub struct CaptureStream {
    feed: Arc<Feed>,
    token: CaptureToken,
    /// Its share in the capture: none in the command that the history names a
    /// step by.
    own: Option<Arc<Own>>,
}

/// The capture itself, which ends with the last clone of its stream. A task
/// that reads its frames or waits for its end does not keep it.
struct Own(Arc<Feed>);

impl Drop for Own {
    fn drop(&mut self) {
        self.0.end(CaptureEnded::Dropped);
    }
}

impl Clone for CaptureStream {
    fn clone(&self) -> CaptureStream {
        CaptureStream {
            feed: Arc::clone(&self.feed),
            token: self.token.clone(),
            own: self.own.clone().filter(|_| !context::is_naming()),
        }
    }
}

impl CaptureStream {
    /// The stream of `feed`, or none where the window server gave no token
    /// for it.
    pub(crate) fn new(feed: Arc<Feed>, token: String) -> Option<CaptureStream> {
        let token = CaptureToken::new(token)?;
        let own = Some(Arc::new(Own(Arc::clone(&feed))));
        Some(CaptureStream { feed, token, own })
    }

    /// Its frames from the newest on, to read in a task: they end when the
    /// capture does. Of two readers each has frames of its own, and the
    /// slower one misses some.
    #[must_use]
    pub fn frames(&self) -> CaptureFrames {
        CaptureFrames::new(Arc::clone(&self.feed))
    }

    /// Waits for the end of the capture, and says why it ended.
    pub fn ended(&self) -> impl Future<Output = CaptureEnded> + Send + use<> {
        Feed::ended(Arc::clone(&self.feed))
    }

    /// What has the same captured again.
    #[must_use]
    pub fn token(&self) -> CaptureToken {
        self.token.clone()
    }
}

impl PartialEq for CaptureStream {
    /// Whether they are the same capture.
    fn eq(&self, other: &CaptureStream) -> bool {
        Arc::ptr_eq(&self.feed, &other.feed)
    }
}

impl fmt::Debug for CaptureStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaptureStream").finish_non_exhaustive()
    }
}

/// What a capture came to.
pub(crate) enum Got {
    Stream(CaptureStream),
    Picture(Image),
}

mod sealed {
    use super::{CaptureStream, Got, How};
    use crate::image::Image;

    /// What a request gives.
    pub trait Gives: Sized {
        #[doc(hidden)]
        const HOW: How;

        /// It, if it is what `got` holds.
        #[doc(hidden)]
        #[allow(private_interfaces, reason = "no one outside names or calls it")]
        fn of(got: Got) -> Option<Self>;
    }

    impl Gives for CaptureStream {
        const HOW: How = How::Stream;

        #[allow(private_interfaces, reason = "no one outside names or calls it")]
        fn of(got: Got) -> Option<CaptureStream> {
            if let Got::Stream(stream) = got { Some(stream) } else { None }
        }
    }

    impl Gives for Image {
        const HOW: How = How::Picture;

        #[allow(private_interfaces, reason = "no one outside names or calls it")]
        fn of(got: Got) -> Option<Image> {
            if let Got::Picture(picture) = got { Some(picture) } else { None }
        }
    }
}

/// What [`Cx::capture`] can ask for: a [`CaptureStream`] or an
/// [`Image`](crate::Image).
pub trait Captured: sealed::Gives + 'static {}

impl Captured for CaptureStream {}
impl Captured for Image {}

/// Makes the command that says what came of it.
type Make = Box<dyn FnOnce(Result<Got, CaptureError>) -> Box<dyn AnyCommand>>;

/// A capture on its way: who gets the answer, and how to make it.
pub(crate) struct CaptureAsk {
    pub(crate) to: Address,
    pub(crate) chain: Arc<Chain>,
    /// The app's reason, for one that the person picks.
    pub(crate) reason: Option<Text>,
    /// What the window server is asked for.
    pub(crate) wants: Wants,
    pub(crate) how: How,
    /// Where the app asks, for what the app's author is told.
    pub(crate) place: &'static Location<'static>,
    make: Make,
}

impl CaptureAsk {
    /// The owner the answer goes to, the command built from `got`, and the
    /// chain that asked.
    pub(crate) fn answer(
        self,
        got: Result<Got, CaptureError>,
    ) -> (Address, Box<dyn AnyCommand>, Arc<Chain>) {
        (self.to, self.chain.making(|| (self.make)(got)), self.chain)
    }
}

impl fmt::Debug for CaptureAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaptureAsk").field("to", &self.to).finish_non_exhaustive()
    }
}

impl<T: Component> Cx<T> {
    /// Has the person pick what the app captures, on the system's own picker,
    /// once the batch is done, and sends the command `make` builds from what
    /// came of it: a `Result<`[`CaptureStream`]`, `[`CaptureError`]`>`, or for
    /// [`CaptureRequest::screenshot`] a `Result<`[`Image`](crate::Image)`,
    /// CaptureError>`, which a command holds as
    /// `Carried<Result<Image, CaptureError>>`.
    ///
    /// The first capture asks for the permission `screen.capture` with the
    /// request's reason; the app's manifest names it, and so does `uses` of
    /// the command that begins the chain:
    /// `#[command(uses("screen.capture"))]`.
    ///
    /// Only what the person does leads to a capture: ask from the command of
    /// the button or key that starts it. In a chain that a client, a web page
    /// or the app itself began, as from a timer, nobody is asked and the
    /// answer is [`CaptureError::NotThePerson`]; a client whose call it was is
    /// told so.
    #[track_caller]
    pub fn capture<G: Captured, V>(
        &mut self,
        request: CaptureRequest<G>,
        make: impl FnOnce(V) -> T::Command + 'static,
    ) where
        Result<G, CaptureError>: Into<V>,
    {
        let build = |got: Result<G, CaptureError>| -> T::Command { make(got.into()) };
        if self.core.chain.is_outside() {
            self.core.for_the_person("capture", "dukui-refused-capture");
            self.run_next(build(Err(CaptureError::NotThePerson)));
            return;
        }
        let wants = request.wants();
        let reason = match request.what {
            What::Picker(reason) => Some(reason),
            What::Token(_) => None,
        };
        let make = Box::new(move |got: Result<Got, CaptureError>| {
            // What is asked for is what is given.
            let got = got.and_then(|got| G::of(got).ok_or(CaptureError::Failed));
            boxed(build(got))
        });
        let ask = CaptureAsk {
            to: self.core.me,
            chain: Arc::clone(&self.core.chain),
            reason,
            wants,
            how: G::HOW,
            place: Location::caller(),
            make,
        };
        self.core.ui.push(UiCall::Capture(Box::new(ask)));
    }
}

fn boxed<C: Commands>(command: C) -> Box<dyn AnyCommand> {
    Box::new(command)
}
