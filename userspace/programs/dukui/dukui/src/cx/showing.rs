// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The call that shows the person a file where it is (section 20.6 of the
//! design). The window's host carries it out (`host/showing.rs`).

use super::{Cx, UiCall};
use crate::component::Component;
use crate::file::FileRef;
use crate::log;

impl<T: Component> Cx<T> {
    /// Shows the person `file` where it is, once the batch is done: Atlas
    /// opens at the folder around it with the file chosen. A folder is shown
    /// the same way, in the folder that it is in.
    ///
    /// The app needs no right for it and learns nothing by it: a
    /// `FileRef` is all that it can name, and the desktop opens Atlas, never
    /// the app itself. Where nothing can show the file, as for one that the
    /// app keeps for itself in its sandbox, a note at the foot of the window
    /// says why.
    ///
    /// Atlas opens over the person's work, so it is theirs to ask for: a
    /// timer's command, or an AI client's, shows nothing, and the client is
    /// told so. An app in a sandbox shows one file at a time: another right
    /// after it is refused.
    pub fn show_in_folder(&mut self, file: &FileRef) {
        if self.core.chain.origin().is_person() {
            self.core.ui.push(UiCall::ShowInFolder(file.clone()));
        } else if self.core.chain.is_outside() {
            self.core.for_the_person("show in folder", "dukui-refused-show-in-folder");
        } else {
            log::info(format_args!(
                "cx.show_in_folder shows nothing in a chain that the person did not begin"
            ));
        }
    }
}
