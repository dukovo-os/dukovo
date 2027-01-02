// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A long list that a server gives in pages, each of which names the next in
//! its `Link` header.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use futures_core::Stream;

use crate::answer::Answer;
use crate::headers::next_page;
use crate::problem::Problem;
use crate::request::Request;

/// The pages of an answer, one after another, as [`Request::pages`] gives
/// them.
pub struct Pages {
    next: Option<Result<Request, Problem>>,
    left: usize,
}

impl Request {
    /// Asks for a list that comes in pages, and for `most` of them at most: a
    /// server could name a next one for ever.
    ///
    /// ```
    /// # async fn all(client: &web_client::Client, url: &dukui::Url) -> Result<(), web_client::Problem> {
    /// let mut pages = client.get(url).pages(20);
    /// while let Some(page) = pages.next().await? {
    ///     let names: Vec<String> = page.json()?;
    ///     # let _ = names;
    /// }
    /// if pages.has_more() {
    ///     // Say that the list goes on.
    /// }
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn pages(self, most: usize) -> Pages {
        Pages { next: Some(Ok(self)), left: most }
    }
}

impl Pages {
    /// The next page, or none after the last one.
    ///
    /// # Errors
    ///
    /// As [`Request::send`]. The same page is asked for again by the next
    /// call.
    pub async fn next(&mut self) -> Result<Option<Answer>, Problem> {
        if self.left == 0 {
            return Ok(None);
        }
        let Some(request) = self.next.clone().transpose()? else { return Ok(None) };
        let answer = request.clone().send().await?;
        self.left -= 1;
        // Where the page after this one cannot be asked for, this one is good
        // all the same, and the next call says why.
        self.next = next_page(&answer.headers, &answer.from)
            .map(|next| request.onward_to(&next, &answer.from));
        Ok(Some(answer))
    }

    /// Whether the server named a further page, be it one over the limit.
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.next.is_some()
    }

    /// The pages as a stream, for `cx.stream`. It ends after an error.
    #[must_use]
    pub fn stream(self) -> PageStream {
        PageStream(Some(Box::pin(step(self))))
    }
}

impl fmt::Debug for Pages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pages").field("next", &self.next).field("left", &self.left).finish()
    }
}

/// The next page and what is left of them.
type Step = Pin<Box<dyn Future<Output = (Result<Option<Answer>, Problem>, Pages)> + Send>>;

async fn step(mut pages: Pages) -> (Result<Option<Answer>, Problem>, Pages) {
    (pages.next().await, pages)
}

/// Pages as a stream, by [`Pages::stream`].
pub struct PageStream(Option<Step>);

impl Stream for PageStream {
    type Item = Result<Answer, Problem>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(next) = &mut self.0 else { return Poll::Ready(None) };
        let (page, left) = ready!(next.as_mut().poll(cx));
        self.0 = match &page {
            Ok(Some(_)) => Some(Box::pin(step(left))),
            Ok(None) | Err(_) => None,
        };
        Poll::Ready(page.transpose())
    }
}

impl fmt::Debug for PageStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageStream").field("ended", &self.0.is_none()).finish()
    }
}
