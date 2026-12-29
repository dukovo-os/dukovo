// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for what moves its windows
//! ([`crate::windows::views`]): it takes them on with each frame, keeps the
//! pictures that fade out where nothing moves, and shows the windows
//! themselves where nobody else does.

use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{Bind, Renderer};
use smithay::output::Output;
use window_protocols::shell::Key;

use super::Desktop;
use crate::link::Link;
use crate::scene::{Behind, Desk};
use crate::shell::Shell;
use crate::shell_protocol::HANGS_NS;
use crate::windows::desks::Desk as Change;
use crate::windows::glaze;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// While nobody sees the desktop, every window is in its place, and so
    /// it is where the desktopd that had it elsewhere is gone.
    pub(super) fn settle_views(&mut self) {
        let unseen = self.locked || !self.screens.front();
        self.shell.settle_scenes(unseen);
        if unseen {
            self.shell.windows.end_views();
        }
    }

    /// Tells desktopd of a desk that was cleared, with the first frame that
    /// shows it: what lies on the desktop takes the keys then. Returns
    /// whether there was one.
    fn tell_of_cleared(&mut self, now_ns: u64) -> bool {
        let cleared = self.shell.windows.views.cleared.take_untold();
        if cleared {
            self.send_key((Key::Desk, 0), None, self.desktop_takes_keys(now_ns), now_ns);
        }
        cleared
    }

    /// When the windows that desktopd has elsewhere are to be in their own
    /// places because it hangs, on the monotonic clock, unless it answers.
    pub(super) fn views_due(&self) -> Option<u64> {
        let has_some = self.shell.windows.views.any_is_the_desktops();
        let owes = self.shell.desktopd.owes_since().filter(|_| has_some);
        owes.map(|since| since.saturating_add(HANGS_NS))
    }

    /// It is `now_ns`: what moves windows is as far as it is by now. Returns
    /// whether anything goes on, and is due another frame.
    pub(super) fn views_step(&mut self, now_ns: u64) -> bool {
        self.keep_pictures();
        let hangs = self.views_due().is_some_and(|due| due <= now_ns);
        let ended = hangs && self.shell.settle_scenes(true);
        let (goes_on, rests) = self.shell.windows.step_views(now_ns);
        let told = self.shell.tell_scenes() | self.tell_of_cleared(now_ns);
        if ended || rests || told {
            // Other windows may be seen, and others under the pointer.
            self.shell.changed.windows = true;
            self.settle();
        }
        goes_on
    }

    /// Takes the picture of each screen that is to fade into how it will be,
    /// as it is until the next step.
    fn keep_pictures(&mut self) {
        for (screen, area, zoom) in self.shell.windows.wanting_before() {
            let desktopd = &self.shell.desktopd;
            let (panels, wallpapers) = (&desktopd.surfaces, &desktopd.wallpapers);
            let behind = Behind { panels, wallpapers, leaves: None };
            let desk = Desk { windows: &self.shell.windows, preview: None, mark: None, behind };
            // As the screen's own frames have it, or its windows would look
            // otherwise as the picture fades.
            let filter = desk.smoothing(&screen.name(), glaze::smoothing(zoom));
            let picture = self
                .renderer
                .upscale_filter(filter)
                .and_then(|()| desk.picture(&mut self.renderer, (&screen, area), zoom));
            // A screen whose picture cannot be taken, as when a program cut
            // its pixels short, is as it will be at once.
            if let Ok(picture) = picture {
                self.shell.windows.keep_before(&screen.name(), picture);
            }
        }
    }

    /// A frame of `screen` showed at `now_ns`. While windows move there by
    /// themselves, it says whether the machine keeps up.
    pub(super) fn beat_of_views(&mut self, screen: &Output, now_ns: u64) {
        if self.shell.windows.views.runs_on(&screen.name()) {
            let beats = self.screens.beats();
            let refresh = beats.iter().find(|(of, ..)| of == screen);
            let refresh_ns = refresh.map_or(0, |(_, timing, _)| u64::from(timing.refresh_ns));
            self.shell.windows.views.beats.shown(&screen.name(), now_ns, refresh_ns);
        }
    }

    /// The shell, for a test to do what fingers on a touchpad do.
    #[cfg(test)]
    pub fn shell(&mut self) -> &mut Shell {
        &mut self.shell
    }
}

/// What fingers on a touchpad do with what moves the windows.
impl Shell {
    /// Fingers have the view of the screen named `screen` at `share` of its
    /// present way, of 1.
    pub fn follow_scene(&mut self, screen: &str, share: f64) {
        self.windows.views.scenes.follow(screen, share);
        self.changed.windows = true;
    }

    /// They let go of it: it goes on, or `on` not, back to where that way
    /// began.
    pub fn let_go_of_scene(&mut self, screen: &str, on: bool) {
        let own = self.windows.own_on(screen);
        self.windows.views.scenes.let_go(screen, on, &own);
        self.changed.windows = true;
    }

    /// Fingers have the desktops of the screen named `screen` off their
    /// place by `share` of its width, from -1 to 1: over 0 the next comes in
    /// from the right, and under 0 the one before from the left. They move
    /// nothing while the desktop has a view there. The other screens'
    /// desktops come along where they go together.
    pub fn follow_desks(&mut self, screen: &str, share: f64) {
        if self.windows.views.scenes.lives(screen) {
            return;
        }
        let row = self.windows.desks().row(screen);
        let beside = if share < 0.0 { row.shown().checked_sub(1) } else { Some(row.shown() + 1) };
        let beside = beside.filter(|place| *place < row.count());
        self.hold_desks(screen, share, beside);
        if self.windows.together {
            for (other, _) in self.windows.screens() {
                if other != screen {
                    self.follow_along(&other, share, beside);
                }
            }
        }
        self.changed.windows = true;
    }

    /// The desktops of the screen named `other` come along with those of the
    /// one that fingers have off its place by `share`, on its way to the
    /// desktop at `to`, if it has one there: they go to the same place, or to
    /// their last.
    fn follow_along(&mut self, other: &str, share: f64, to: Option<usize>) {
        if self.windows.views.scenes.lives(other) {
            return;
        }
        let row = self.windows.desks().row(other);
        match to.map(|to| row.nearest(to)).filter(|to| *to != row.shown()) {
            Some(to) => {
                let share = if to > row.shown() { share.abs() } else { -share.abs() };
                self.hold_desks(other, share, Some(to));
            }
            None => self.windows.views.slides.go_back(other),
        }
    }

    /// Fingers have the desktops of the screen named `screen` off their
    /// place by `share`, on the way to the one at `beside`, if there is one.
    fn hold_desks(&mut self, screen: &str, share: f64, beside: Option<usize>) {
        let windows = &mut self.windows;
        let (row, still) = (windows.desks().row(screen), windows.still);
        let beside = beside.and_then(|place| row.numbers().get(place).copied());
        let (shown, stays) = (row.numbers()[row.shown()], windows.everywhere_on(screen));
        windows.views.slides.follow(screen, (share, still), (shown, beside), stays);
    }

    /// They let go of them: the desktop that came in shows, or `on` not, the
    /// one that did goes back to its place.
    pub fn let_go_of_desks(&mut self, screen: &str, on: bool) {
        let row = self.windows.desks().row(screen);
        let coming = self.windows.views.slides.coming(screen).filter(|_| on);
        if let Some(coming) = coming.and_then(|coming| row.place_of(coming)) {
            self.change_desks(screen, Change::Show(coming), None);
        }
        // Every screen whose desktops went on goes by itself by now. Any that
        // is still held goes back, also one whose desktops came along until
        // the person had them go alone.
        for (screen, _) in self.windows.screens() {
            self.windows.views.slides.go_back(&screen);
        }
        self.changed.windows = true;
    }
}
