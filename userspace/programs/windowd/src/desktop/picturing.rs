// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of a picture of the screen (ADR 1211): who may take one, the
//! input while the person marks, and the pixels handed on to be saved.
//!
//! A picture is asked for by a Print key of the person's, by desktopd with
//! the serial of a press of theirs, or by a window's own menu. It is passed
//! over while the session is locked, the desktop is not in front, a card is
//! up or another picture is being marked.

use input::abi::BTN_LEFT;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};
use sysapi::time::monotonic_ns;
use window_frame::Rect;
use window_protocols::shell::{Layer, Shot};

use super::{Desktop, own_notice, shown};
use crate::consent::Status;
use crate::constraints::{Held, Kind};
use crate::link::Link;
use crate::osd::OnScreen;
use crate::picture::Picture;
use crate::pointer::Shape;
use crate::scene::{Behind, Scene};
use crate::screen_picture::marking::look::bar;
use crate::screen_picture::marking::{Does, Marking, Screen, Seen, Thing};
use crate::screen_picture::saving::Png;
use crate::screen_picture::taking::{self, Hides, On, Pixels, Plate};
use crate::screen_picture::{Asked, Counting, Shown, Stage, Taken, WAITING_MOST};
use crate::screens::Pointing;
use crate::shell_protocol::Desktopd;
use crate::shell_protocol::surfaces::Panel;
use crate::tips::Help;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// The pictures that were taken since this was last asked, for `main`
    /// to have saved.
    pub fn take_pictures(&mut self) -> Vec<Taken> {
        std::mem::take(&mut self.picturing.taken)
    }

    /// The clipboard holds the picture `png` from now on.
    pub fn copy_picture(&mut self, png: Png) {
        self.shell.clipboard.copy_picture(png);
        self.settle();
    }

    /// What the person marks, if they do, and the seconds that are left
    /// until they mark again.
    #[cfg(test)]
    pub fn picturing(&self) -> (Option<&Marking>, Option<u32>) {
        let left = match &self.picturing.stage {
            Some(Stage::Counting(counting)) => Some(counting.left()),
            _ => None,
        };
        (self.picturing.marking(), left)
    }

    /// Whether a picture may be taken now.
    fn lets_picture(&self) -> bool {
        !self.locked
            && self.screens.front()
            && self.shell.cards.area().is_none()
            && self.picturing.stage.is_none()
    }

    /// Takes the picture `asked` for, or has the person mark one. One that
    /// may not be taken is passed over.
    pub(super) fn take_picture(&mut self, asked: Asked) {
        if !self.lets_picture() {
            return;
        }
        let at = self.shell.pointer_at();
        let done = match asked {
            Asked::Shot(Shot::Part) => self.mark(at),
            Asked::Shot(Shot::Screen) => self.picture_screen(at),
            Asked::Shot(Shot::Window) => match self.shell.active().cloned() {
                Some(window) => self.picture_window(&window, None),
                None => {
                    self.tell("No picture", "No window is worked in.");
                    Ok(())
                }
            },
            Asked::Window(window) => self.picture_own(&window, None),
        };
        self.say_failed(done);
    }

    /// Tells the person why no picture was taken where the renderer failed,
    /// as it does when a program cut its pixels short.
    fn say_failed(&mut self, done: Result<(), PixmanError>) {
        if let Err(why) = done {
            self.said.push(format!("no picture of the screen was taken: {why}"));
            self.tell("No picture", "The screen could not be drawn. Try again.");
        }
    }

    fn tell(&mut self, title: &str, body: &str) {
        self.notified(monotonic_ns(), own_notice(title, body));
    }

    /// The pictures of the screens `on` as they are now, with the pointer
    /// if the person wants it. What a frame shows for a moment is not in
    /// them: the pointer's rings, the box around what the screen reader
    /// reads, and what the magnifier makes larger.
    fn stills(&mut self, on: &[On]) -> Result<Vec<Pixels>, PixmanError> {
        if self.shell.windows.draw_for(None) {
            // The frames are drawn for the magnifier, and are again once
            // the desktop settles.
            let active = self.shell.active().cloned();
            self.shell.windows.redraw(active.as_ref(), None, None);
        }
        let plates = self.glaze_over_plates()?;
        let Desktopd { surfaces: panels, wallpapers, .. } = &self.shell.desktopd;
        let (offered, overs) = (self.manager.picture_places(), self.manager.overs());
        let scene = Scene {
            windows: &self.shell.windows,
            panels,
            wallpapers,
            card: None,
            card_elsewhere: &[],
            acting: &self.status,
            over: &overs,
            over_on: self.manager.overs_on(),
            offered: &offered,
            help: self.help.as_ref().map(Help::over),
            preview: self.manager.preview(),
            banners: &self.banners,
            // It may be of a window that the picture leaves out.
            dragged: None,
            level: self.level.as_ref().map(OnScreen::over),
            numbers: &self.shell.numbers,
            mark: None,
            locator: None,
            drag_edge: None,
            plates: Some(&plates),
            picturing: None,
        };
        scene.glaze_panels(&mut self.renderer)?;
        let pointing = Pointing {
            at: self.shell.pointer_at(),
            shown: shown(self.own, &self.shell),
            picture: self.pointer_picture,
            turn: self.turn,
            own: &self.pictures,
        };
        let pointing = self.picturing.pointer.then_some(&pointing);
        on.iter().map(|on| taking::screen(&mut self.renderer, &scene, on, pointing)).collect()
    }

    /// Has the glass of the frames show what a picture has beneath them:
    /// the plates that it is given, and none of the windows they stand for.
    /// The next frame looks beneath them again.
    fn glaze_over_plates(&mut self) -> Result<Vec<Plate>, PixmanError> {
        let plates = taking::plates(&self.shell.windows);
        let Desktopd { surfaces: panels, wallpapers, .. } = &self.shell.desktopd;
        let behind = Behind { panels, wallpapers };
        let preview = self.manager.preview();
        self.shell.windows.glaze(&mut self.renderer, preview, behind, &plates)?;
        Ok(plates)
    }

    /// Where something lies over the windows: the desktop's own panels, and
    /// what windowd shows itself.
    fn over_windows(&self) -> Vec<Rectangle<i32, Logical>> {
        let (windows, panels) = (&self.shell.windows, &self.shell.desktopd.surfaces);
        let mut over = Vec::new();
        for screen in windows.space.outputs() {
            over.extend(panels.shown(Layer::Top, screen).map(Panel::area));
            // The taskbar lies under a window that fills the screen.
            if windows.over_panels(&screen.name()) == 0 {
                over.extend(panels.shown(Layer::Panel, screen).map(Panel::area));
            }
        }
        let level = self.level.as_ref().map(OnScreen::over);
        let own = self.status.iter().map(Status::over).chain(level).chain(self.banners.overs());
        let own = own.chain(self.shell.numbers.overs());
        over.extend(own.map(|own| own.picture.lies(own.at)));
        over
    }

    /// Takes the screen the place `at` is on.
    fn picture_screen(&mut self, at: Point<f64, Logical>) -> Result<(), PixmanError> {
        let screens = self.screens.as_pictured();
        let on = screens.iter().find(|on| on.area.to_f64().contains(at)).or(screens.first());
        let Some(on) = on.copied() else { return Ok(()) };
        let stills = self.stills(&[on])?;
        let left_out = taking::left_out(&self.shell.windows);
        let left_out = left_out.iter().filter(|place| place.overlaps(on.area)).count();
        for pixels in stills {
            self.keep_picture(pixels, left_out);
        }
        Ok(())
    }

    /// Takes `window`, unless it is one that is left out: the person is
    /// told why then. `stood` is as [`Desktop::picture_own`] has it.
    fn picture_window(
        &mut self,
        window: &Window,
        stood: Option<&Shown>,
    ) -> Result<(), PixmanError> {
        let why = match taking::hides(&self.shell.windows, window) {
            None => return self.picture_own(window, stood),
            Some(Hides::Private) => {
                "This window hides its contents. Its own menu has \
                 \u{201c}Take a picture of it\u{201d}."
            }
            Some(Hides::Elevated) => "This window is an administrator's, and is in no picture.",
        };
        self.tell("No picture", why);
        Ok(())
    }

    /// Takes `window` with its contents. With `stood`, the screens as they
    /// stood when the person marked it, it is as it was then wherever
    /// nothing covered it.
    fn picture_own(&mut self, window: &Window, stood: Option<&Shown>) -> Result<(), PixmanError> {
        self.glaze_over_plates()?;
        let windows = &self.shell.windows;
        let Some(framed) = windows.framed(window) else {
            self.tell("No picture", "The window is gone.");
            return Ok(());
        };
        let mut pixels = taking::window(&mut self.renderer, windows, framed)?;
        let stood = stood.and_then(|shown| Some((shown, shown.uncovered(window, framed.frame())?)));
        if let Some((shown, at)) = stood {
            let screen = &shown.marking.screens()[at];
            let Rect { x, y, .. } = screen.pixels_of(framed.frame());
            if screen.zoom == framed.zoom() {
                taking::as_it_stood(&mut pixels, (x, y), &shown.stills[at], screen.size);
            }
        }
        self.keep_picture(pixels, 0);
        Ok(())
    }

    /// Keeps `pixels` for `main` to have saved, unless too many wait.
    fn keep_picture(&mut self, pixels: Pixels, left_out: usize) {
        if self.picturing.taken.len() >= WAITING_MOST {
            self.pictures_wait();
            return;
        }
        let folder = self.picturing.folder.clone();
        self.picturing.taken.push(Taken { pixels, left_out, folder });
        self.shell.reader.did("Picture taken");
    }

    /// Tells the person that a picture was not kept, as too many wait to be
    /// saved.
    pub fn pictures_wait(&mut self) {
        self.tell("No picture", "The pictures before it are still being saved.");
    }

    /// Has the screens stand still for the person, whose pointer is at
    /// `at`, to mark what they want.
    fn mark(&mut self, at: Point<f64, Logical>) -> Result<(), PixmanError> {
        let on = self.screens.as_pictured();
        if on.is_empty() {
            return Ok(());
        }
        let stills = self.stills(&on)?;
        let dress = self.shell.windows.dress().clone();
        let screens: Vec<Screen> = on
            .iter()
            .map(|&On { area, zoom, size }| Screen {
                area,
                zoom,
                size,
                bar: bar(&dress, zoom, size.0),
            })
            .collect();
        let still =
            |(on, pixels): (&On, Pixels)| Picture::of_screen(on.zoom, on.size, &pixels.bytes);
        let stills = on.iter().zip(stills).map(still).collect();
        let mut over = self.over_windows();
        let seen = self.shell.windows.seen().into_iter().map(|(framed, frame)| {
            let covered = over.iter().any(|over| over.overlaps(frame));
            over.push(frame);
            (Seen { frame, title: framed.title().to_owned(), covered }, framed.window.clone())
        });
        let (seen, windows) = seen.unzip();
        let left_out = taking::left_out(&self.shell.windows);
        let marking = Marking::new(screens, seen, at);
        let holds = matches!(self.shell.held, Some(Held { kind: Kind::Locked { .. }, .. }));
        self.picturing.held_at = holds.then_some(at);
        self.shell.reader.did("Take a picture");
        self.shell.reader.did(&marking.says());
        let shown = Shown::new(&dress, marking, stills, windows, left_out);
        self.picturing.stage = Some(Stage::Marking(Box::new(shown)));
        self.shell.changed.windows = true;
        Ok(())
    }

    /// The key `code` went down while the person marks.
    pub(super) fn marking_key(&mut self, time_ns: u64, code: u16, shift: bool, ctrl: bool) {
        self.marks_on(time_ns, |marking| marking.key(code, shift, ctrl), true);
    }

    /// The button `code` went down or up with the pointer at `at`. Returns
    /// whether that is the marking's: a button that was down before it
    /// began goes up for whom it went down.
    pub(super) fn marking_button(
        &mut self,
        time_ns: u64,
        at: Point<f64, Logical>,
        code: u16,
        pressed: bool,
    ) -> bool {
        if !self.picturing.marks() {
            return false;
        }
        if pressed {
            // Its release is no program's either, should the marking be
            // over by then.
            self.on_banner.push(code);
        } else if let Some(was) = self.on_banner.iter().position(|other| *other == code) {
            self.on_banner.swap_remove(was);
        } else {
            return false;
        }
        if code == BTN_LEFT {
            let does = |marking: &mut Marking| {
                if pressed { marking.pressed(at) } else { marking.released(at) }
            };
            self.marks_on(time_ns, does, false);
        }
        true
    }

    /// The pointer is to go to `at`. Returns whether the person marks: no
    /// program hears of the motion then.
    pub(super) fn marking_moves(&mut self, time_ns: u64, at: Point<f64, Logical>) -> bool {
        if !self.picturing.marks() {
            return false;
        }
        if let Some(pointer) = self.shell.seat.get_pointer() {
            pointer.set_location(at);
        }
        self.screens.point(at);
        self.marks_on(time_ns, |marking| marking.moved(at), false);
        true
    }

    /// Does what follows from `input` to the marking. With `says` the
    /// screen reader says what is lit then, as after a key.
    fn marks_on(&mut self, time_ns: u64, input: impl FnOnce(&mut Marking) -> Does, says: bool) {
        let Some(Stage::Marking(shown)) = &mut self.picturing.stage else { return };
        match input(&mut shown.marking) {
            Does::Nothing => {}
            Does::Changed => {
                shown.settle(self.shell.windows.dress());
                if says {
                    self.shell.reader.did(&shown.marking.says());
                }
                self.screens.stale();
            }
            Does::Takes(thing) => {
                let Some(Stage::Marking(shown)) = self.picturing.stage.take() else { return };
                let done = self.taken(&shown, thing);
                self.say_failed(done);
                self.end_marking(time_ns);
            }
            Does::Later => {
                let on = shown.marking.screens()[shown.marking.on()];
                let counting =
                    Counting::new(self.shell.windows.dress(), time_ns, (on.area, on.zoom));
                self.picturing.stage = Some(Stage::Counting(counting));
                self.shell.reader.did("In 5 seconds");
                self.end_marking(time_ns);
            }
            Does::Leaves => {
                self.picturing.stage = None;
                self.shell.reader.did("No picture taken");
                self.end_marking(time_ns);
            }
        }
        self.settle();
    }

    /// Takes `thing` of what `shown` has.
    fn taken(&mut self, shown: &Shown, thing: Thing) -> Result<(), PixmanError> {
        if let Thing::Window(at) = thing {
            return self.picture_window(&shown.windows[at], Some(shown));
        }
        if let Some((pixels, left_out)) = shown.taken(thing) {
            self.keep_picture(pixels, left_out);
        }
        Ok(())
    }

    /// The desktop is the programs' again: the one under the pointer hears
    /// where it is, and one that held it has it back where it was.
    fn end_marking(&mut self, time_ns: u64) {
        self.shell.changed.windows = true;
        let at = self.picturing.held_at.take().unwrap_or_else(|| self.shell.pointer_at());
        self.put(time_ns, at);
    }

    /// Whatever is under way of a picture ends without one: the session
    /// locks, the desktop goes to the back or its screens are others.
    pub(super) fn drop_marking(&mut self) {
        self.picturing.held_at = None;
        if self.picturing.stage.take().is_some() {
            self.shell.changed.windows = true;
        }
    }

    /// Counts the seconds at `now_ns` until the person marks again, and has
    /// them mark once they are over.
    pub(super) fn picture_step(&mut self, now_ns: u64) {
        let Some(Stage::Counting(counting)) = &mut self.picturing.stage else { return };
        if counting.due() > now_ns {
            return;
        }
        if !counting.step(self.shell.windows.dress(), now_ns) {
            self.picturing.stage = None;
            self.take_picture(Asked::Shot(Shot::Part));
        }
        self.shell.changed.windows = true;
        self.settle();
    }

    /// The shape the pointer shows while the person marks: a cross, and an
    /// arrow over the bar.
    pub(super) fn marking_shape(&self) -> Option<Shape> {
        let marking = self.picturing.marking()?;
        let over_bar = marking.way_at(self.shell.pointer_at()).is_some();
        Some(if over_bar { Shape::Default } else { Shape::Crosshair })
    }
}
