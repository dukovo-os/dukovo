// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window does for the web pages it shows: it hands their views
//! what came for them, and sends their commands in their own name.

use dukui_platform::Platform;

use super::{Common, WindowHost};
use crate::Origin;
use crate::element::Act;
use crate::layout::Point;
use crate::web::{PageCall, news};
use crate::widget::Event;

impl WindowHost {
    /// Hands the views of the window's pages what came since the last turn.
    pub(super) fn deliver_web_news<P: Platform>(&mut self, app: &mut Common<P>) {
        let views = news::take(|view| self.tree.path_of_serial(view).is_some());
        if views.is_empty() {
            return;
        }
        for view in views {
            let dispatched = self.tree.deliver_to_serial(view, &Event::News);
            if let Some(shape) = dispatched.cursor
                && self.tree.hovers(view)
            {
                self.set_cursor(app, shape);
            }
            self.send(app, &dispatched.sent);
        }
        self.carry_out_effects(app);
    }

    /// Sends `act`, which the widget numbered `serial` holds, in a chain that
    /// `origin` began.
    pub(super) fn send_as<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        origin: Origin,
        act: &Act,
    ) {
        let Some(path) = self.tree.path_of_serial(serial) else { return };
        let Some(view) = self.view.clone() else { return };
        app.runtime.send_act_by(self.root, &view, &path, act, origin, None);
        self.run_batch(app);
    }

    /// Opens the menu around the widget numbered `serial` at the point `at`
    /// of the widget's.
    pub(super) fn open_menu_at<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        at: Point,
    ) {
        let Some(path) = self.tree.path_of_serial(serial) else { return };
        let Some(place) = self.tree.window_place(&path) else { return };
        let at = at + (place.origin - Point::default());
        let sent = self.tree.show_menu(&path, Some(at));
        self.send(app, &sent.sent);
    }

    /// Runs `call`, of the page that the widget numbered `serial` shows.
    pub(super) fn page_calls<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        call: PageCall,
    ) {
        let (Some(path), Some(view)) = (self.tree.path_of_serial(serial), self.view.clone()) else {
            return call.caller.refuse("The page is not shown.");
        };
        app.runtime.page_called((self.root, &view, &path), call);
        self.run_batch(app);
    }
}
