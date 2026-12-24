// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The code and the pictures of developer.dukovo.org that are not a
//! sample's (ADR 1254): the examples of the reference, the code of the
//! guides, and the right and the wrong of the design pages. `ob docs
//! developer` takes them into the pages by name.
//!
//! An example is short, does one thing, and uses the words of an app that
//! someone could have.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use dukui::prelude::*;

mod design;
mod guides;
mod reference;

/// An app that is one window of `component`, `width` by `height` points, for
/// a picture.
fn shown<C: Component>(component: fn() -> C, width: f64, height: f64) -> App {
    App::new("org.example.app").window(move || Window::new(component()).size(width, height))
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` on the test's thread until it ends.
fn wait<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}
