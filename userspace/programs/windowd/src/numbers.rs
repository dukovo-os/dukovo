// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens' numbers (`dukovo_screens_v1`): a program, as Settings
//! is, has a screen show its number for [`SHOWS_FOR`], so that the
//! person can tell the screens apart.
//!
//! A request is kept in [`Numbers`] until the desktop draws it, which is
//! when it knows the time. Each screen shows one number at most, in
//! [`window_frame::number`]'s plate, drawn once for the pixels of the
//! screen. The numbers go when their time is over, when the session is
//! locked or not in front, and when the screens are arranged anew:
//! moving them along is not worth it for three seconds. A program in a
//! sandbox is not offered the global, since what it asks for lies over
//! other programs' windows.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::utils::{Logical, Point};
use window_frame::Rect;
use window_frame::number;
use window_protocols::screens::{NAME_MOST, NUMBER_MOST, SCREENS, object};

use crate::clients::Peer;
use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;
use crate::shell::Shell;
use crate::windows::Windows;

/// How long a number shows, in nanoseconds.
pub const SHOWS_FOR: u64 = 3_000_000_000;

/// A number that shows.
#[derive(Debug)]
struct OnScreen {
    /// The name of its screen.
    screen: String,
    /// When it goes, on the monotonic clock.
    until: u64,
    /// Where on the desktop its plate lies.
    at: Point<i32, Logical>,
    picture: Picture,
}

impl OnScreen {
    /// `number` from `now_ns` on, in a bottom corner of the screen of the
    /// name `screen`, whose work area and zoom `on` are.
    fn new(
        dress: &Dress,
        (screen, number): (String, u32),
        (area, zoom): On,
        mirrored: bool,
        until: u64,
    ) -> OnScreen {
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let size = number::size(theme, letters, number);
        let area = Rect::new(area.loc.x, area.loc.y, area.size.w, area.size.h);
        let at = Point::from(number::place(theme, size, area, mirrored));
        let theme = theme.zoomed(zoom);
        let all = number::bounds(&theme, letters, number);
        let picture =
            Picture::of(zoom, all, |canvas| number::draw(&theme, letters, number, canvas));
        OnScreen { screen, until, at, picture }
    }
}

/// What programs asked to show on the screens, and what shows.
#[derive(Debug, Default)]
pub struct Numbers {
    /// The screens' names and numbers that are not drawn yet: one for a
    /// screen that is there, so no more than there are screens.
    asked: Vec<(String, u32)>,
    shown: Vec<OnScreen>,
}

impl Numbers {
    /// The screen of the name `screen` is to show `number`, in place of
    /// what it was to show.
    fn ask(&mut self, screen: String, number: u32) {
        self.asked.retain(|(other, _)| *other != screen);
        self.asked.push((screen, number));
    }

    /// When something is due, on the monotonic clock: at once while a
    /// number is not drawn yet.
    pub fn due(&self, now_ns: u64) -> Option<u64> {
        let asked = (!self.asked.is_empty()).then_some(now_ns);
        asked.into_iter().chain(self.shown.iter().map(|shown| shown.until)).min()
    }

    /// Draws what was asked for on the screens of `windows`, from
    /// `now_ns` on, and takes away the numbers whose time is over. The
    /// corner is the right one where the desktop is `mirrored`. A number that
    /// comes to show stays `until` then. Returns whether what shows changed.
    pub fn step(&mut self, windows: &Windows, mirrored: bool, (now_ns, until): (u64, u64)) -> bool {
        let before = self.shown.len();
        self.shown.retain(|shown| shown.until > now_ns);
        let mut changed = self.shown.len() != before;
        let screens = windows.screens();
        for (screen, number) in std::mem::take(&mut self.asked) {
            let Some((_, area)) = screens.iter().find(|(name, _)| *name == screen) else {
                continue;
            };
            let on = windows.on_at(area.loc.to_f64());
            self.shown.retain(|shown| shown.screen != screen);
            let shown = OnScreen::new(windows.dress(), (screen, number), on, mirrored, until);
            self.shown.push(shown);
            changed = true;
        }
        changed
    }

    /// Takes away what shows and forgets what was asked for. Returns
    /// whether something showed.
    pub fn clear(&mut self) -> bool {
        self.asked.clear();
        let showed = !self.shown.is_empty();
        self.shown.clear();
        showed
    }

    /// Whether no number shows.
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The pictures of those that show, and where they lie on the
    /// desktop.
    pub fn overs(&self) -> impl Iterator<Item = Over<'_>> {
        self.shown.iter().map(|shown| Over { at: shown.at, picture: &shown.picture })
    }
}

/// The global, and each program's object: they keep nothing.
#[derive(Debug)]
struct Global;

/// Offers the screens' numbers on `display`, to every program but one in
/// a sandbox. The global stays for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&SCREENS, SCREENS.version, Arc::new(Global))
}

impl GlobalHandler<Shell> for Global {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        data.downcast_ref::<Peer>().is_some_and(|peer| peer.app().is_none())
    }

    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Global {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // The backend has held the arguments to the table: `destroy` has
        // none.
        let [Argument::Str(Some(screen)), Argument::Uint(number)] = &request.args[..] else {
            return None;
        };
        if request.opcode != object::SHOW_NUMBER || !(1..=NUMBER_MOST).contains(number) {
            return None;
        }
        let Ok(screen) = screen.to_str() else { return None };
        // A monitor may have been pulled out since the program looked.
        let there = shell.windows.screens().iter().any(|(name, _)| name == screen);
        if there && screen.len() <= NAME_MOST {
            shell.numbers.ask(screen.to_owned(), *number);
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _object: ObjectId,
    ) {
    }
}
