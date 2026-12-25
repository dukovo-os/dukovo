// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who draws an animation of their own, by `frames` (section 18.2 of the
//! design), and when they rest: while their window cannot be seen, and
//! while the person reduces motion, unless what moves follows the person's
//! input. The window's host paces the frames (`host.rs`), and asks here
//! whether anyone wants one.

use super::Runtime;
use crate::ids::{Address, InstanceId};
use crate::subscription::{Delivery, Options, SubscriptionIdentity};
use crate::time::{Frame, FrameTime};
use crate::{log, system};

/// A component that takes each frame of its window.
#[derive(Debug)]
pub(super) struct Follower {
    owner: Address,
    identity: SubscriptionIdentity,
    options: Options,
    /// The frame it took last, unless it has rested since.
    last: Option<FrameTime>,
}

/// How the frames a window's components want are paced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FramePace {
    /// None wants any.
    None,
    /// Animations that run by themselves, which slow down on battery.
    ByItself,
    /// At least one follows the person's input.
    WithInput,
}

impl Runtime {
    pub(super) fn follow_frames(
        &mut self,
        owner: Address,
        identity: SubscriptionIdentity,
        options: Options,
    ) {
        if let Address::Model(_) = owner {
            return log::bug(format_args!(
                "{} is a model, which has no window whose frames it could follow",
                self.type_name(owner)
            ));
        }
        self.frames.push(Follower { owner, identity, options, last: None });
    }

    pub(super) fn keep_frames(
        &mut self,
        owner: Address,
        identity: &SubscriptionIdentity,
        options: Options,
    ) {
        let follows = |found: &&mut Follower| found.owner == owner && found.identity == *identity;
        if let Some(found) = self.frames.iter_mut().find(follows) {
            found.options = options;
        }
    }

    pub(super) fn leave_frames(&mut self, owner: Address, identity: &SubscriptionIdentity) {
        self.frames.retain(|found| found.owner != owner || found.identity != *identity);
    }

    /// How the window whose root is `window` paces the frames its
    /// components want now.
    pub(crate) fn frame_pace(&self, window: InstanceId) -> FramePace {
        let moving = self
            .frames
            .iter()
            .filter(|found| self.window_of(found.owner) == Some(window) && !self.is_hidden(window));
        // An app that shows its past draws the frame it stands at.
        let moving = moving.filter(|found| !self.is_still_app_s(found.owner));
        let still = system::accessibility().reduce_motion();
        let mut pace = FramePace::None;
        for found in moving {
            if found.options.follows_input {
                return FramePace::WithInput;
            }
            if !still {
                pace = FramePace::ByItself;
            }
        }
        pace
    }

    /// Queues the frame to be shown at `shown_at`, for each component of
    /// the window whose root is `window` that wants it. A window that was
    /// hidden since the frame was planned shows none.
    pub(crate) fn queue_frame(&mut self, window: InstanceId, shown_at: FrameTime) {
        if self.is_hidden(window) {
            return;
        }
        let still = system::accessibility().reduce_motion();
        let mut frames = std::mem::take(&mut self.frames);
        for found in &mut frames {
            if self.window_of(found.owner) != Some(window) {
                continue;
            }
            if still && !found.options.follows_input {
                found.last = None;
                continue;
            }
            let frame = Frame::new(shown_at, found.last.replace(shown_at));
            self.queue_made(found.owner, &found.identity, Delivery::Frame(frame));
        }
        self.frames = frames;
    }

    /// The window whose root is `window` can no longer be seen: its
    /// animations rest.
    pub(super) fn rest_frames(&mut self, window: InstanceId) {
        let mut frames = std::mem::take(&mut self.frames);
        for found in &mut frames {
            if self.window_of(found.owner) == Some(window) {
                found.last = None;
            }
        }
        self.frames = frames;
    }
}
