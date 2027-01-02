// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A [`WatchTree`] for a task of tokio's runtime.

use std::io;
use std::os::fd::AsFd;
use std::time::Duration;

use tokio::net::unix::pipe::Receiver;
use tokio::time::{sleep, timeout};

use super::{TreeChange, WatchTree};
use crate::poll::wait_readable;

/// How long the kernel gathers events before they are read, so that a program
/// that writes all the time is no reason to wake for each of its writes.
const PAUSE: Duration = Duration::from_millis(25);

/// A [`WatchTree`] a task of tokio's runtime waits on.
#[derive(Debug)]
pub struct AsyncWatchTree {
    tree: WatchTree,
    /// As [`AsyncWatch`](crate::watch::AsyncWatch)'s.
    ready: Receiver,
}

impl AsyncWatchTree {
    /// `tree`, for the runtime this runs in.
    ///
    /// # Errors
    ///
    /// When no descriptor is free, or the runtime cannot wait for it.
    ///
    /// # Panics
    ///
    /// Outside a runtime.
    pub fn new(tree: WatchTree) -> io::Result<AsyncWatchTree> {
        let copy = tree.as_fd().try_clone_to_owned()?;
        Ok(AsyncWatchTree { tree, ready: Receiver::from_owned_fd_unchecked(copy)? })
    }

    /// Waits until [`AsyncWatchTree::changes`] has something to do. Dropped
    /// while it waits, it loses no change.
    ///
    /// # Errors
    ///
    /// When the runtime cannot wait.
    pub async fn ready(&mut self) -> io::Result<()> {
        loop {
            match self.tree.due_in() {
                Some(Duration::ZERO) => return Ok(()),
                Some(wait) => match timeout(wait, self.ready.readable()).await {
                    Ok(ready) => ready?,
                    Err(_) => return Ok(()),
                },
                None => self.ready.readable().await?,
            }
            // With nothing to read, the pipe is told so, and waits again.
            let has_events = self.ready.try_io(|| {
                if wait_readable(&self.tree, Duration::ZERO)? {
                    Ok(())
                } else {
                    Err(io::ErrorKind::WouldBlock.into())
                }
            });
            match has_events {
                Ok(()) => {
                    sleep(PAUSE).await;
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// What [`WatchTree::changes`] gives, often nothing yet. It reads
    /// folders, which may take long: call it where a thread may wait.
    ///
    /// # Errors
    ///
    /// As [`WatchTree::changes`].
    pub fn changes(&mut self) -> io::Result<Vec<TreeChange>> {
        self.tree.changes()
    }
}
