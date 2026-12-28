// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person picks what an app captures ([`Picker`]), and marks the part of
//! a screen that it gets a picture of.

use input::abi::BTN_LEFT;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::element::Id as ElementId;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use window_frame::Rect;
use window_protocols::capture::Reason;
use window_protocols::shell::held::Sees;

use super::{Desktop, seen_of};
use crate::capture::Source;
use crate::capture::picker::{Picked, Picker};
use crate::capture::sign::{Shares, Sign};
use crate::cards::{Id, Told};
use crate::link::Link;
use crate::picture::On;
use crate::scene::Live;
use crate::shell::Shell;
use crate::windows::Framed;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Has the person asked for the capture that waits for them at `now_ns`,
    /// and takes the card back of one that does not any more: its app gave it
    /// up, or may not capture, or the session locked.
    pub(super) fn settle_picker(&mut self, now_ns: u64) {
        let Shell { windows, cards, captures, permissions, desktopd, .. } = &mut self.shell;
        let dress = windows.dress().clone();
        let picking = captures.picking();
        let color = captures.color();
        let waits = |object: &ObjectId| {
            picking.is_some_and(|picking| picking.object == object)
                || color.is_some_and(|wanted| wanted.object == *object)
        };
        if let Some(object) = &self.picturing.for_app {
            if waits(object) {
                return;
            }
            return self.drop_marking();
        }
        if let Some(picker) = &mut self.picker {
            if waits(&picker.object) {
                return picker.renew(windows, &dress, cards);
            }
            cards.withdraw(&dress, now_ns, picker.card);
            self.picker = None;
            self.shell.changed.windows = true;
            return;
        }
        if let Some(picking) = picking {
            let name = permissions.name_of(picking.process).unwrap_or(picking.bundle);
            self.picker =
                Some(Picker::ask(now_ns, cards, (windows, &desktopd.owners), (picking, name)));
        }
    }

    /// `told` became of the card `id`. Returns whether it is the one that the
    /// person picks with.
    pub(super) fn picker_told(&mut self, id: Id, told: Told) -> bool {
        let Some(picker) = self.picker.as_ref().filter(|picker| picker.card == id) else {
            return false;
        };
        let Some(picked) = picker.told(&self.shell.windows, told) else { return true };
        let object = picker.object.clone();
        self.picker = None;
        match picked {
            Picked::Source(source) => self.shell.captures.choose(&object, source),
            Picked::Nothing => self.shell.captures.end(&object, Reason::Canceled),
            Picked::Area => self.mark_for(&object),
        }
        true
    }

    /// The person picks `source`, as if it was on the card that shows or
    /// waits.
    #[cfg(test)]
    pub fn picks(&mut self, source: Source) {
        let picker = self.picker.take().expect("the person is to pick");
        self.shell.cards.end_of(sysapi::time::monotonic_ns(), picker.card);
        self.shell.captures.choose(&picker.object, source);
        self.settle();
    }

    /// `told` became of the card that the person is to pick with.
    #[cfg(test)]
    pub fn becomes_of_picker(&mut self, told: Told) {
        let card = self.picker.as_ref().expect("the person is to pick").card;
        self.shell.cards.end_of(sysapi::time::monotonic_ns(), card);
        assert!(self.picker_told(card, told));
        self.settle();
    }

    /// Has the sign on each screen say which app captures what, and the windows
    /// that are captured have a line around them. desktopd is told for its
    /// mark. The reader says it as it begins, and that it is over.
    pub(super) fn settle_signs(&mut self) {
        let shown = !self.signs.is_empty() || self.shell.desktopd.knows_captures();
        if !shown && self.shell.captures.streams().next().is_none() {
            return;
        }
        let viewed = self.screens.viewed();
        let Shell { windows, captures, permissions, changed, reader, desktopd, .. } =
            &mut self.shell;
        let screens = windows.screens();
        // Each app, by its ID, with its name, what it sees and of how many.
        let mut apps: Vec<(String, String, Sees, u32)> = Vec::new();
        let mut shared = Vec::new();
        for (process, bundle, source) in captures.streams() {
            let sees = match source {
                Source::Window(surface) => {
                    let is = |framed: &&Framed| {
                        framed.window.wl_surface().is_some_and(|own| own.id() == *surface)
                    };
                    let framed = windows.by_use().into_iter().find(is);
                    shared.extend(framed.map(|framed| framed.window.clone()));
                    Sees::Window(framed.map_or("", Framed::title).to_owned())
                }
                Source::Screen(name) | Source::Area(name, _) => {
                    match screens.iter().position(|(of, _)| of == name) {
                        Some(at) if screens.len() > 1 => {
                            Sees::Screen(u32::try_from(at + 1).unwrap_or(u32::MAX))
                        }
                        _ => Sees::WholeScreen,
                    }
                }
            };
            let name = permissions.name_of(process).unwrap_or(bundle).to_owned();
            if let Some((.., count)) = apps.iter_mut().find(|(its, ..)| its == bundle) {
                *count += 1;
            } else {
                apps.push((bundle.to_owned(), name, sees, 1));
            }
        }
        let shares: Vec<Shares> = apps
            .into_iter()
            .map(|(bundle, name, sees, count)| {
                let sees = if count == 1 { sees } else { Sees::Things(count) };
                Shares::new(bundle, name, sees)
            })
            .collect();
        desktopd.tell_captures(&shares);
        let on: Vec<On> = screens
            .iter()
            .filter(|_| !shares.is_empty())
            .map(|(_, area)| seen_of(windows, viewed, *area))
            .collect();
        let same = self.signs.len() == on.len()
            && self.signs.iter().zip(&on).all(|(sign, on)| sign.is_for(&shares, *on));
        if !same {
            for shares in &shares {
                if !self.signs.first().is_some_and(|sign| sign.has(shares)) {
                    reader.did(&shares.says);
                }
            }
            if shares.is_empty() {
                reader.did("No app sees the screen any more");
            }
            let dress = windows.dress();
            self.signs = on.into_iter().map(|on| Sign::new(dress, shares.clone(), on)).collect();
            changed.windows = true;
        }
        if !windows.shared.iter().map(|(window, _)| window).eq(&shared) {
            let ids = || core::array::from_fn(|_| ElementId::new());
            windows.shared = shared.into_iter().map(|window| (window, ids())).collect();
            changed.windows = true;
        }
    }

    /// The person pressed the button `code` of the pointer at `at`, on a sign:
    /// on the button of an app, what that captures is over.
    pub(super) fn sign_pressed(&mut self, at: Point<f64, Logical>, code: u16) {
        let stops = self.signs.iter().find_map(|sign| sign.stops(at));
        if let Some(bundle) = stops.filter(|_| code == BTN_LEFT) {
            self.shell.captures.stop(bundle);
        }
    }

    /// What says on each screen which app captures what.
    #[cfg(test)]
    pub fn signs(&self) -> &[Sign] {
        &self.signs
    }

    /// The live pictures on the card that the person picks with, if it shows.
    pub(super) fn live(&self) -> Option<Live> {
        self.picker.as_ref()?.live(&self.shell.windows, &self.shell.cards)
    }

    /// The person marked `part` of the screen at `area` of the desktop, or
    /// nothing, for the capture `object`.
    pub(super) fn marked_for(
        &mut self,
        object: &ObjectId,
        marked: Option<(Rectangle<i32, Logical>, Rect)>,
    ) {
        let screens = self.shell.windows.screens();
        let source = marked.and_then(|(area, part)| {
            let (name, _) = screens.iter().find(|(_, of)| *of == area)?;
            let part = Rectangle::new((part.x, part.y).into(), (part.w, part.h).into());
            Some(Source::Area(name.clone(), part))
        });
        match source {
            Some(source) => self.shell.captures.choose(object, source),
            None => self.shell.captures.end(object, Reason::Canceled),
        }
    }
}
