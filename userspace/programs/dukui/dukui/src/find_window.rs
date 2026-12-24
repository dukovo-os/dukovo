// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows of other programs: `cx.find_window_of` and
//! `cx.show_window_of`, for an app that tells the person which program is
//! in the way and offers to show it.
//!
//! A `run` only records a [`WindowAsk`]. The host puts it to the platform
//! after the batch (`host/windows.rs`), and the answer lands as a task's
//! does. A platform with no answer to give drops the [`WindowAnswer`],
//! which the task takes for no window.

use dukui_platform::WindowAnswer;
use tokio::sync::oneshot;

/// What an app asks about the window of another program's process.
#[derive(Debug)]
pub(crate) enum WindowAsk {
    /// Whether it has one.
    Find(u64, WindowAnswer),
    /// To show it to the person.
    Show(u64),
}

impl WindowAsk {
    /// The question whether `process` has a window, and what ends with the
    /// answer to it.
    pub(crate) fn find(process: u64) -> (WindowAsk, impl Future<Output = bool> + Send + 'static) {
        let (tell, told) = oneshot::channel();
        // A task that was canceled hears no answer.
        let answer = WindowAnswer::new(move |has| {
            let _ = tell.send(has);
        });
        (WindowAsk::Find(process, answer), async { told.await.unwrap_or(false) })
    }
}
