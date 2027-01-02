// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How one request goes out and its answer comes in: over the network
//! ([`web`](crate::web)), or from recorded answers in a test. All that the
//! crate promises is done above it, so that it holds for both.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body::{Body, Frame, SizeHint};
use reqwest::Method;
use reqwest::header::HeaderMap;
use url::Url;

use crate::clock::{Clock, Pulse};
use crate::limits::Limits;
use crate::problem::Problem;
#[cfg(feature = "testing")]
use crate::recorded::{play::Player, record::Notes};
use crate::web::{self, Web};

/// How many bytes of a body go out at a time, after each of which the app
/// hears how far it is.
const PIECE: usize = 16 * 1024;

/// Hears how many bytes went out, and of how many.
pub(crate) type OnSent = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// A request as it goes out.
#[derive(Clone)]
pub(crate) struct Going {
    pub(crate) method: Method,
    pub(crate) url: Url,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Option<Bytes>,
    pub(crate) on_sent: Option<OnSent>,
    /// What it is signed with, which no recording of it may hold.
    #[cfg(feature = "testing")]
    pub(crate) secrets: Vec<dukui::Secret>,
}

/// An answer whose body may still be on its way.
pub(crate) struct Heard {
    pub(crate) status: u16,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Arriving,
}

/// The body of an answer.
pub(crate) enum Arriving {
    /// It comes over the network.
    Web(reqwest::Response),
    /// It is played from a file.
    #[cfg(feature = "testing")]
    Played(crate::recorded::play::Playing),
}

impl Arriving {
    /// The next piece, or none at the end.
    pub(crate) async fn piece(&mut self, host: &str) -> Result<Option<Bytes>, Problem> {
        match self {
            Arriving::Web(response) => {
                response.chunk().await.map_err(|error| web::problem_of(&error, host))
            }
            #[cfg(feature = "testing")]
            Arriving::Played(playing) => playing.piece(host).await,
        }
    }
}

/// Carries requests to servers.
pub(crate) enum Transport {
    Web(Web),
    /// Answers from a file.
    #[cfg(feature = "testing")]
    Played(Arc<Player>),
    /// Over the network, and what came is noted.
    #[cfg(feature = "testing")]
    Noted(Web, Arc<Notes>),
}

impl Transport {
    /// Sends `going` and waits for the head of its answer.
    pub(crate) async fn send(
        &self,
        going: Going,
        limits: &Limits,
        clock: &Clock,
    ) -> Result<Heard, Problem> {
        match self {
            Transport::Web(web) => web.send(going, limits, clock).await,
            #[cfg(feature = "testing")]
            Transport::Played(player) => player.answer(&going, limits, clock).await,
            #[cfg(feature = "testing")]
            Transport::Noted(web, notes) => notes.around(web, going, limits, clock).await,
        }
    }
}

/// A body that goes out in pieces.
pub(crate) struct Outgoing {
    left: Bytes,
    size: u64,
    on_sent: Option<OnSent>,
    pulse: Pulse,
}

impl Outgoing {
    pub(crate) fn new(body: Bytes, on_sent: Option<OnSent>, pulse: Pulse) -> Outgoing {
        Outgoing { size: body.len() as u64, left: body, on_sent, pulse }
    }
}

impl Body for Outgoing {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        // That the next piece is asked for says that the one before is on
        // its way.
        self.pulse.beat();
        if self.left.is_empty() {
            return Poll::Ready(None);
        }
        let next = PIECE.min(self.left.len());
        let piece = self.left.split_to(next);
        // Nobody asks again after the last piece of a body whose size is
        // known, so a piece counts from when it is handed over.
        if let Some(on_sent) = &self.on_sent {
            on_sent(self.size - self.left.len() as u64, self.size);
        }
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left.len() as u64)
    }
}
