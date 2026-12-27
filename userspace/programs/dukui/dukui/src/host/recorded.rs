// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window's elements draw, recorded for the pictures commands take
//! of them ([`Cx::picture_of`](crate::Cx::picture_of)).

use dukui_platform::Platform;

use super::keys::named_path;
use super::{Common, WindowHost};
use crate::log;

impl WindowHost {
    /// Records what each element `cx.picture_of` named draws, as the window
    /// is laid out now, and hands it to the task that makes its picture.
    pub(super) fn picture_named<P: Platform>(&mut self, app: &mut Common<P>) {
        let asks = app.runtime.take_picture_asks(self.root);
        let Some(view) = self.view.clone() else { return };
        for (instance, name, take) in asks {
            let path = named_path(&view, self.root, instance, &name, &mut Vec::new());
            match path.and_then(|path| self.tree.record(&path)) {
                // The task may have been canceled meanwhile.
                Some(recorded) => drop(take.send(recorded)),
                None => log::debug(format_args!("cx.picture_of({name:?}) names nothing shown")),
            }
        }
    }
}
