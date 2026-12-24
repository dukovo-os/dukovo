// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen reader of the developer's own system, and every other
//! program that reads or works windows by their contents.
//!
//! The app's trees are asked for only while something reads. A reader may
//! come and go at any time, on another thread, and one that came has
//! nothing yet: its number says which one it is, and what was meant for the
//! one before it is not given to it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use accesskit_winit::Adapter;
use dukui_platform::WindowId;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::Window;

use super::run::Wake;
use crate::desk::{Desk, Input, Placed};
use joint::Joint;

mod joint;

/// What the system's side calls, on whichever thread it does.
struct Handler {
    desk: Desk,
    wakes: EventLoopProxy<Wake>,
    /// The number of the reader that is there.
    newest: Arc<AtomicU64>,
}

impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let number = self.newest.fetch_add(1, Ordering::AcqRel) + 1;
        // Once the loop is over, there is no tree to read.
        let _ = self.wakes.send_event(Wake::Reader(Some(number)));
        // The first update is the first it has.
        None
    }
}

impl DeactivationHandler for Handler {
    fn deactivate_accessibility(&mut self) {
        // Once the loop is over, nothing is told anyway.
        let _ = self.wakes.send_event(Wake::Reader(None));
    }
}

impl ActionHandler for Handler {
    fn do_action(&mut self, request: ActionRequest) {
        if let Some((window, request)) = joint::ask_of(request) {
            self.desk.input(Input::Act { window, request });
        }
    }
}

/// What reads the window.
pub(super) struct Reader {
    adapter: Adapter,
    joint: Joint,
    newest: Arc<AtomicU64>,
    /// The number of the reader that is told, if one is.
    told: Option<u64>,
}

impl Reader {
    /// `window` has not shown yet, as each system's side asks.
    pub fn new(
        event_loop: &ActiveEventLoop,
        window: &Window,
        desk: &Desk,
        wakes: &EventLoopProxy<Wake>,
    ) -> Reader {
        let newest = Arc::new(AtomicU64::new(0));
        let handler =
            || Handler { desk: desk.clone(), wakes: wakes.clone(), newest: Arc::clone(&newest) };
        let adapter =
            Adapter::with_direct_handlers(event_loop, window, handler(), handler(), handler());
        Reader { adapter, joint: Joint::default(), newest, told: None }
    }

    /// The window's side of the system hears of every event of it.
    pub fn event(&mut self, window: &Window, event: &WindowEvent) {
        self.adapter.process_event(window, event);
    }

    /// The reader with this number came, or the last one went. Gives
    /// whether the app's trees are wanted, where that is another.
    pub fn meet(&mut self, number: Option<u64>) -> Option<bool> {
        let before = std::mem::replace(&mut self.told, number).is_some();
        match number {
            Some(_) => self.joint.untold(),
            None => self.joint.forget(),
        }
        (before != number.is_some()).then_some(number.is_some())
    }

    /// The window has this title.
    pub fn set_title(&mut self, title: &str) {
        self.joint.set_title(title);
    }

    /// The picture is this large, at `zoom` pixels to a point.
    pub fn set_picture(&mut self, size: (u32, u32), zoom: f64) {
        self.joint.set_picture(size, zoom);
    }

    /// These windows show.
    pub fn place(&mut self, placed: Vec<Placed>) {
        self.joint.place(placed);
    }

    /// The app says this of the window's tree.
    pub fn hear(&mut self, window: WindowId, update: TreeUpdate) {
        if self.told.is_some() {
            self.joint.hear(window, update);
        }
    }

    /// Tells the reader what is new.
    pub fn tell(&mut self) {
        let Some(told) = self.told else { return };
        // Asked while no reader can come: another one that did is told of
        // everything once its wake is heard.
        let same = || self.newest.load(Ordering::Acquire) == told;
        self.joint.tell(same, |update| self.adapter.update_if_active(update));
    }
}
