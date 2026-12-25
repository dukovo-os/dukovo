// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the developer asks of an element from outside of the app's windows,
//! pointing at it in the preview window's picture of them: where the app's
//! code makes it, what it is in, and to see it in the inspector.

use std::panic::Location;

use dukui_platform::{Platform, WindowId};
use dukui_render::geometry::Point;

use super::{AppHost, WindowHost};
use crate::ids::Address;
use crate::inspector;
use crate::window::WindowId as PublicId;

/// An element that shows, as its developer looks for it.
#[derive(Debug)]
pub(crate) struct Pointed {
    /// The window it is in.
    window: PublicId,
    /// Its serial in that window's view, or for one of a menu or a dialog
    /// that of the element which shows it.
    serial: u64,
    /// Where the app's code makes it, in a debug build.
    pub(crate) made: Option<&'static Location<'static>>,
    /// What it is in, from the window's component down, and it: as
    /// `Counter > col > button (Add one)`.
    pub(crate) path: String,
}

impl<P: Platform> AppHost<P> {
    /// The element at a place in one of the platform's windows, in its
    /// points, or with no place the one with the focus.
    pub(crate) fn pointed(&mut self, at: Option<(WindowId, Point)>) -> Option<Pointed> {
        let index = match at {
            Some((id, _)) => self.windows.iter().position(|window| window.shows_window(id))?,
            None => self.used_last()?,
        };
        let window = &mut self.windows[index];
        window.enter();
        window.lay_out(&mut self.app);
        let path = match at {
            Some((id, at)) => window.path_under(id, at)?,
            None => window.tree.focused_path()?.to_vec(),
        };
        let component = self.app.runtime.type_name(Address::Instance(window.root));
        window.pointed(&path, component)
    }

    /// Opens the inspector on `pointed`, or has the open one show it.
    pub(crate) fn inspect_pointed(&mut self, pointed: &Pointed) {
        self.inspect_element(pointed.window, pointed.serial);
    }
}

impl WindowHost {
    /// The element at `path` of the window, whose view is `component`'s.
    fn pointed(&self, path: &[usize], component: &'static str) -> Option<Pointed> {
        let made = self.tree.node(path)?.made.place();
        let told = self.told(path, component)?;
        let mut in_view = path;
        while let Some((owner, ..)) = self.surface_around(in_view) {
            in_view = owner;
        }
        let serial = self.tree.serial_at(in_view)?;
        Some(Pointed { window: self.public, serial, made, path: told })
    }

    fn told(&self, path: &[usize], component: &'static str) -> Option<String> {
        let env = self.tree.env();
        Some(match self.surface_around(path) {
            Some((owner, content, inside)) => {
                let around = self.told(owner, component)?;
                format!("{around} > {}", inspector::path_to(content, inside, None, env))
            }
            None => inspector::path_to(self.view.as_deref()?, path, Some(component), env),
        })
    }
}
