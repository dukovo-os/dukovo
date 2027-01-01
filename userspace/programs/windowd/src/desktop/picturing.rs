// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of a picture of the screen (ADR 1211): who may take one, the
//! input while the person marks, and the pixels handed on to be saved.
//!
//! A picture is asked for by a Print key of the person's, by desktopd with
//! the serial of a press of theirs, or by a window's own menu. It is passed
//! over while the session is locked, the desktop is not in front, a card is
//! up or another picture is being marked.

use input::abi::{BTN_LEFT, KEY_DOWN, KEY_ESC, KEY_LEFT, KEY_RIGHT, KEY_UP};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::backend::ObjectId;
#[cfg(test)]
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use sysapi::time::monotonic_ns;
use window_frame::{Rect, Zoom};
use window_protocols::capture::Reason;
use window_protocols::shell::held::ShotChoices;
use window_protocols::shell::{Layer, Shot};

use super::{Desktop, own_notice, shown};
use crate::capture::sign::Sign;
use crate::consent::Status;
use crate::constraints::{Held, Kind};
use crate::link::Link;
use crate::osd::OnScreen;
use crate::picture::Picture;
use crate::pointer::Shape;
use crate::scene::leave_out::{self, For, Has, Hides, LeaveOut, has, hides, places};
use crate::scene::{Behind, Scene};
use crate::screen_picture::eyedropper::look::code;
use crate::screen_picture::marking::look::{bar, color_of};
use crate::screen_picture::marking::{
    Bar, COUNTDOWN_SECONDS, Does, Holds, Marking, Screen, Seen, Thing, Way,
};
use crate::screen_picture::saving::Png;
use crate::screen_picture::taking::{self, On, Pixels};
use crate::screen_picture::{
    Asked, Counting, HeldArrow, Picturing, Shown, Stage, Taken, Then, WAITING_MOST,
};
use crate::screens::Pointing;
use crate::shell_protocol::Desktopd;
use crate::shell_protocol::surfaces::Panel;
use crate::tips::Help;
use crate::windows::Framed;

/// What the reader calls a picture of a part of a screen.
const A_PART: &str = "a part";

/// Who gets what the person marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    /// The person, who has it saved.
    Person,
    /// The app of this capture, which gets a part of a screen.
    App(ObjectId),
    /// An AI client ([`crate::consent::picture`]).
    Client,
}

impl Whose {
    /// Whom the picture is for, as far as it says what is left out.
    fn whom(&self) -> For {
        match self {
            Whose::Person => For::Person,
            Whose::App(_) => For::Others,
            Whose::Client => For::Client,
        }
    }

    /// What windowd's own bar offers for it.
    fn ways(&self) -> &'static [Way] {
        match self {
            Whose::Person => &Way::ALL,
            Whose::App(_) => &Way::OF_AREA,
            Whose::Client => &Way::OF_CLIENT,
        }
    }
}

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// The pictures that were taken since this was last asked, for `main`
    /// to have saved.
    pub fn take_pictures(&mut self) -> Vec<Taken> {
        std::mem::take(&mut self.picturing.taken)
    }

    /// The numbers of the pictures whose files are to be written, since this
    /// was last asked.
    pub fn take_pictures_to_write(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.picturing.writes)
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
    pub(super) fn lets_picture(&self) -> bool {
        self.shows_here() && self.shell.cards.area().is_none() && self.picturing.stage.is_none()
    }

    /// Whether the screens show this desktop, and not what windowd does not
    /// draw and has no picture of: the trusted prompt, the lock screen, the
    /// shield over a paused session, or another person's desktop.
    fn shows_here(&self) -> bool {
        !self.locked && self.screens.front()
    }

    /// The pictures of all screens as an app may have them, which shows them
    /// to others, or none while something else is in front.
    ///
    /// # Errors
    ///
    /// What the renderer fails with, as when a program cut its pixels short.
    #[cfg_attr(not(test), expect(dead_code, reason = "the tests of captures ask it"))]
    pub fn as_shared(&mut self) -> Result<Vec<Pixels>, PixmanError> {
        if !self.shows_here() {
            return Ok(Vec::new());
        }
        let on = self.screens.as_pictured();
        self.stills(&on, For::Others, false)
    }

    /// The window of `surface` as an app that captures it has it, drawn at
    /// once and whole.
    #[cfg(test)]
    pub fn window_alone(&mut self, surface: &WlSurface) -> Result<Pixels, PixmanError> {
        self.glaze_over_plates(For::Others)?;
        let windows = &self.shell.windows;
        let framed = windows.of_surface(surface).and_then(|window| windows.framed(window));
        taking::window(&mut self.renderer, windows, framed.unwrap())
    }

    /// Takes the picture `asked` for, or has the person mark one. One that
    /// may not be taken is passed over.
    pub(super) fn take_picture(&mut self, asked: Asked) {
        if !self.lets_picture() {
            return;
        }
        let at = self.shell.pointer_at();
        let done = match asked {
            Asked::Shot(Shot::Part) => self.mark(at, Whose::Person),
            Asked::Shot(Shot::Screen) => self.picture_screen_at(at),
            Asked::Shot(Shot::Window) => match self.shell.active().cloned() {
                Some(window) => self.picture_window(&window, For::Person, (None, false)),
                None => {
                    self.tell("No picture", "No window is worked in.");
                    Ok(())
                }
            },
            Asked::Window(window) => self.picture_window(&window, For::PersonOfOne, (None, false)),
        };
        self.say_failed(done);
    }

    /// Tells the person why no picture was taken where the renderer failed,
    /// as it does when a program cut its pixels short.
    pub(super) fn say_failed(&mut self, done: Result<(), PixmanError>) {
        if let Err(why) = done {
            self.said.push(format!("no picture of the screen was taken: {why}"));
            self.tell("No picture", "The screen could not be drawn. Try again.");
        }
    }

    fn tell(&mut self, title: &str, body: &str) {
        self.notified(monotonic_ns(), own_notice(title, body));
    }

    /// The pictures of the screens `on` for `whom` as they are now, and with
    /// the pointer if a picture of the person's is to have it. What a frame
    /// shows for a moment is not in them ([`crate::scene::leave_out`]), nor is
    /// what the magnifier makes larger.
    pub(super) fn stills(
        &mut self,
        on: &[On],
        whom: For,
        pointer: bool,
    ) -> Result<Vec<Pixels>, PixmanError> {
        if self.shell.windows.draw_for(None) {
            // The frames are drawn for the magnifier, and are again once
            // the desktop settles.
            let active = self.shell.active().cloned();
            self.shell.windows.redraw(active.as_ref(), None, None);
        }
        let leaves = self.glaze_over_plates(whom)?;
        let own = whom == For::Person && pointer;
        self.with_scene(&leaves, |renderer, scene, pointing| {
            let pointing = own.then_some(pointing);
            on.iter().map(|on| taking::screen(renderer, scene, on, pointing)).collect()
        })
    }

    /// What `draw` makes of what the screens show, without what `leaves`
    /// leaves out, and of the pointer. The frames of glass are drawn over the plates by then
    /// ([`Desktop::glaze_over`]).
    pub(super) fn with_scene<T>(
        &mut self,
        leaves: &LeaveOut,
        draw: impl FnOnce(&mut PixmanRenderer, &Scene<'_>, &Pointing<'_>) -> Result<T, PixmanError>,
    ) -> Result<T, PixmanError> {
        let Desktopd { surfaces: panels, wallpapers, .. } = &self.shell.desktopd;
        let (offered, overs) = (self.manager.picture_places(), self.manager.overs());
        let elsewhere: Vec<_> = self.shell.cards.over_elsewhere().collect();
        let live = self.live();
        let scene = Scene {
            windows: &self.shell.windows,
            panels,
            wallpapers,
            card: self.shell.cards.over(),
            card_elsewhere: &elsewhere,
            acting: &self.status,
            signs: &self.signs,
            over: &overs,
            over_is: self.manager.overs_are(),
            over_on: self.manager.overs_on(),
            offered: &offered,
            live: live.as_ref(),
            help: self.help.as_ref().map(Help::over),
            preview: self.manager.preview(),
            banners: &self.banners,
            dragged: self.shell.dragged(),
            level: self.level.as_ref().map(OnScreen::over),
            numbers: &self.shell.numbers,
            mark: None,
            locator: None,
            drag_edge: None,
            leaves: None,
            picturing: self.picturing.stage.as_ref(),
        };
        let scene = scene.pictured(leaves);
        scene.glaze_panels(&mut self.renderer)?;
        let pointing = Pointing {
            at: self.shell.pointer_at(),
            shown: shown(self.own, &self.shell),
            picture: self.pointer_picture,
            turn: self.turn,
            own: &self.pictures,
        };
        draw(&mut self.renderer, &scene, &pointing)
    }

    /// What a picture for `whom` leaves out. The glass of the frames shows
    /// the plates of that beneath it then, and none of the windows they stand
    /// for: the next frame looks beneath it again.
    fn glaze_over_plates(&mut self, whom: For) -> Result<LeaveOut, PixmanError> {
        let leaves =
            LeaveOut::new(&self.shell.windows, whom, self.shell.text_input.takes_secrets());
        self.glaze_over(&leaves)?;
        Ok(leaves)
    }

    /// Has the glass of the frames show the plates of `leaves`.
    pub(super) fn glaze_over(&mut self, leaves: &LeaveOut) -> Result<(), PixmanError> {
        let Desktopd { surfaces: panels, wallpapers, .. } = &self.shell.desktopd;
        let behind = Behind { panels, wallpapers, leaves: Some(leaves) };
        let preview = self.manager.preview();
        self.shell.windows.glaze(&mut self.renderer, preview, behind).map(|_| ())
    }

    /// Where something lies over the windows: the desktop's own panels, and
    /// what windowd shows itself.
    pub(super) fn over_windows(&self) -> Vec<Rectangle<i32, Logical>> {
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
        let own = own.chain(self.shell.numbers.overs()).chain(self.signs.iter().map(Sign::over));
        over.extend(own.map(|own| own.picture.lies(own.at)));
        over
    }

    /// Takes the screen the place `at` is on.
    fn picture_screen_at(&mut self, at: Point<f64, Logical>) -> Result<(), PixmanError> {
        let screens = self.screens.as_pictured();
        let on = screens.iter().find(|on| on.area.to_f64().contains(at)).or(screens.first());
        let Some(on) = on.copied() else { return Ok(()) };
        self.picture_screen(on, None, self.picturing.choices.pointer)
    }

    /// Takes the screen `on`, or this `part` of its pixels, with the pointer
    /// if `pointer`.
    fn picture_screen(
        &mut self,
        on: On,
        part: Option<Rect>,
        pointer: bool,
    ) -> Result<(), PixmanError> {
        let stills = self.stills(&[on], For::Person, pointer)?;
        let whole = Rect::new(0, 0, on.size.0, on.size.1);
        let part = part.unwrap_or(whole);
        let screen = Screen { area: on.area, zoom: on.zoom, size: on.size, bar: Bar::default() };
        let is_in = |place: &&Rectangle<i32, Logical>| {
            place.overlaps(on.area) && !screen.pixels_of(**place).shared(&part).is_empty()
        };
        let left_out = places(&self.shell.windows, For::Person).iter().filter(is_in).count();
        let of = if part == whole { self.called(on.area) } else { A_PART.to_owned() };
        for pixels in stills {
            let pixels = if part == whole {
                pixels
            } else {
                let still = Picture::of_screen(on.zoom, on.size, &pixels.bytes);
                Pixels { size: (part.w as u32, part.h as u32), bytes: still.part(part) }
            };
            self.keep_picture(pixels, left_out, &of);
        }
        Ok(())
    }

    /// Takes `window` for `whom`, unless it is one that such a picture leaves
    /// out: the person is told why then. With `stood`, the screens as they
    /// stood when the person marked it, it is as it was then, and where
    /// something covered it as the marking showed it. With `shadow` its
    /// frame's shadow is around it.
    fn picture_window(
        &mut self,
        window: &Window,
        whom: For,
        how: (Option<&Shown>, bool),
    ) -> Result<(), PixmanError> {
        if let Some((pixels, title)) = self.window_pixels(window, whom, how)? {
            self.keep_picture(pixels, 0, &format!("the window {title}"));
        }
        Ok(())
    }

    /// The pixels of `window` as [`Desktop::picture_window`] takes them, and
    /// its title: none, and the person is told why, if it is left out or gone.
    pub(super) fn window_pixels(
        &mut self,
        window: &Window,
        whom: For,
        (stood, shadow): (Option<&Shown>, bool),
    ) -> Result<Option<(Pixels, String)>, PixmanError> {
        let why = hides(&self.shell.windows, window);
        if has(leave_out::Thing::Window(why), whom) != Has::Itself {
            let why = if why == Some(Hides::Elevated) {
                "This window is an administrator's, and is in no picture."
            } else {
                "This window hides its contents. Its own menu has \
                 \u{201c}Take a picture of it\u{201d}."
            };
            self.tell("No picture", why);
            return Ok(None);
        }
        self.glaze_over_plates(whom)?;
        let windows = &self.shell.windows;
        let Some(framed) = windows.framed(window) else {
            self.tell("No picture", "The window is gone.");
            return Ok(None);
        };
        let mut pixels = taking::window(&mut self.renderer, windows, framed)?;
        let stood_by = stood;
        let stood = stood.and_then(|shown| Some((shown, shown.uncovered(window, framed.frame())?)));
        if let Some((shown, at)) = stood {
            let screen = &shown.marking.screens()[at];
            let Rect { x, y, .. } = screen.pixels_of(framed.frame());
            if screen.zoom == framed.zoom() {
                taking::as_it_stood(&mut pixels, (x, y), &shown.stills[at], screen.size);
            }
        }
        // What was covered is as the marking showed it, unless its program
        // made it another size since.
        let raised = stood_by.and_then(|shown| shown.raised(window));
        if let Some(raised) = raised.filter(|raised| raised.size == pixels.size) {
            pixels = raised.clone();
        }
        if shadow {
            pixels = taking::with_shadow(&mut self.renderer, windows, framed, &pixels)?;
        }
        Ok(Some((pixels, framed.title().to_owned())))
    }

    /// Has the marking show the window that is lit by itself where something
    /// covers it, as its picture will be. One that the picture leaves out
    /// stays as it is on the screen.
    pub(super) fn raise_lit(&mut self) {
        let Some(Stage::Marking(shown)) = &self.picturing.stage else { return };
        let Some(at) = shown.to_raise() else { return };
        let window = shown.windows[at].clone();
        let raised = self.by_itself(&window);
        let zoom = self.shell.windows.framed(&window).map_or_default(Framed::zoom);
        let Some(Stage::Marking(shown)) = &mut self.picturing.stage else { return };
        match raised {
            Ok(pixels) => shown.raise(at, zoom, pixels),
            Err(why) => {
                // Not tried again at every frame.
                shown.raise(at, zoom, None);
                self.said.push(format!("a window that is marked does not show whole: {why}"));
            }
        }
    }

    /// The pixels of `window` for the picture that the person marks: none if
    /// that leaves it out, or if it is gone.
    fn by_itself(&mut self, window: &Window) -> Result<Option<Pixels>, PixmanError> {
        let whom = if self.picturing.for_client { For::Client } else { For::Person };
        let why = hides(&self.shell.windows, window);
        if has(leave_out::Thing::Window(why), whom) != Has::Itself {
            return Ok(None);
        }
        self.glaze_over_plates(whom)?;
        let windows = &self.shell.windows;
        let Some(framed) = windows.framed(window) else { return Ok(None) };
        taking::window(&mut self.renderer, windows, framed).map(Some)
    }

    /// What the reader calls a picture of the screen at `area`: by its number
    /// where there are several.
    fn called(&self, area: Rectangle<i32, Logical>) -> String {
        let screens = self.screens.as_pictured();
        match screens.iter().position(|screen| screen.area == area) {
            Some(at) if screens.len() > 1 => format!("screen {} of {}", at + 1, screens.len()),
            _ => "the screen".to_owned(),
        }
    }

    /// Keeps `pixels` for `main` to have saved, unless too many wait. The
    /// reader says that they are `of` this, and how many, which is what a
    /// person sees of the small picture.
    fn keep_picture(&mut self, pixels: Pixels, left_out: usize, of: &str) {
        if self.picturing.taken.len() >= WAITING_MOST {
            self.pictures_wait();
            return;
        }
        let folder = self.picturing.folder.clone();
        let (width, height) = pixels.size;
        self.picturing.taken.push(Taken { pixels, left_out, folder });
        let says = format!("Picture of {of} taken, {width} by {height} pixels");
        self.shell.reader.did(&says);
    }

    /// Tells the person that a picture was not kept, as too many wait to be
    /// saved.
    pub fn pictures_wait(&mut self) {
        self.tell("No picture", "The pictures before it are still being saved.");
    }

    /// Has the person mark the part of a screen that the app of the capture
    /// `object` gets a picture of. The screens stand still as the app may
    /// have them, and the picture is of what they show once it is marked.
    pub(super) fn mark_for(&mut self, object: &ObjectId) {
        let done = self.mark(self.shell.pointer_at(), Whose::App(object.clone()));
        if !self.picturing.marks() {
            self.shell.captures.end(object, Reason::Failed);
        }
        self.say_failed(done);
    }

    /// Has the screens stand still for the person, whose pointer is at
    /// `at`, to mark what `whose` is to be: for an app, a part of a screen.
    pub(super) fn mark(
        &mut self,
        at: Point<f64, Logical>,
        whose: Whose,
    ) -> Result<(), PixmanError> {
        let on = self.screens.as_pictured();
        if on.is_empty() {
            return Ok(());
        }
        let (whom, ways, is_own) = (whose.whom(), whose.ways(), whose == Whose::Person);
        let stills = self.stills(&on, whom, false)?;
        let pointer = if whom == For::Person { self.pointer_over_still(&on, at)? } else { None };
        let dress = self.shell.windows.dress().clone();
        let screens: Vec<Screen> = on
            .iter()
            .map(|&On { area, zoom, size }| Screen {
                area,
                zoom,
                size,
                bar: bar(&dress, zoom, size.0, ways),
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
        let left_out = places(&self.shell.windows, whom);
        let mut marking = match whose {
            Whose::Person => Marking::new(screens, seen, at),
            Whose::App(_) => Marking::of_area(screens, at),
            Whose::Client => Marking::for_client(screens, seen, at),
        };
        marking.have_parts_stay(self.picturing.choices.stays && is_own);
        if let Some((area, part)) = self.picturing.last.filter(|_| is_own) {
            let screen = marking.screens().iter().position(|screen| screen.area == area);
            screen.into_iter().for_each(|screen| marking.with_part(screen, part));
        }
        self.picturing.held_at = self.holds_pointer().then_some(at);
        let does = match whose {
            Whose::Person => Some("Take a picture"),
            Whose::App(_) => Some("Mark what it gets"),
            // Its name was said.
            Whose::Client => None,
        };
        does.into_iter().for_each(|does| self.shell.reader.did(does));
        let says_part = matches!(whose, Whose::App(_));
        self.picturing.for_client = whose == Whose::Client;
        self.picturing.for_app = match whose {
            Whose::App(object) => Some(object),
            Whose::Person | Whose::Client => None,
        };
        let pointer = (pointer, self.picturing.choices.pointer);
        let shown = Shown::new(&dress, marking, stills, windows, left_out, pointer);
        self.picturing.stage = Some(Stage::Marking(Box::new(shown)));
        if is_own {
            self.begin_shot_bar(monotonic_ns());
        }
        if let Some(marking) = self.picturing.marking() {
            let says = if says_part { marking.says() } else { marking.says_way() };
            self.shell.reader.did(&says);
        }
        self.shell.changed.windows = true;
        Ok(())
    }

    /// The pointer as it lies at `at` over the picture of one of the screens
    /// `on`, by the screen's place among them.
    fn pointer_over_still(
        &mut self,
        on: &[On],
        at: Point<f64, Logical>,
    ) -> Result<Option<(usize, taking::Over)>, PixmanError> {
        let Some(place) = on.iter().position(|on| on.area.to_f64().contains(at)) else {
            return Ok(None);
        };
        let pointing = Pointing {
            at,
            shown: shown(self.own, &self.shell),
            picture: self.pointer_picture,
            turn: self.turn,
            own: &self.pictures,
        };
        let over = taking::pointer_over(&mut self.renderer, &pointing, &on[place])?;
        Ok(over.map(|over| (place, over)))
    }

    /// Whether a program holds the pointer where it is.
    pub(super) fn holds_pointer(&self) -> bool {
        matches!(self.shell.held, Some(Held { kind: Kind::Locked { .. }, .. }))
    }

    /// The key `code` went down while the person marks or points at a color.
    pub(super) fn marking_key(&mut self, time_ns: u64, code: u16, shift: bool, ctrl: bool) {
        let is_arrow = [KEY_LEFT, KEY_RIGHT, KEY_UP, KEY_DOWN].contains(&code);
        let due_ns = time_ns.saturating_add(u64::from(self.repeat.0) * 1_000_000);
        self.picturing.arrow = is_arrow.then_some(HeldArrow { code, due_ns, again: false });
        self.key_steps(time_ns, code, (shift, ctrl), true);
    }

    /// Does what the key `code` is for, with Shift and Ctrl held or not. With
    /// `says` the screen reader says where that led.
    fn key_steps(&mut self, time_ns: u64, code: u16, (shift, ctrl): (bool, bool), says: bool) {
        if let Some(Stage::Counting(_)) = &self.picturing.stage {
            if code == KEY_ESC && !self.shell.clipboard.inputs.driven {
                self.picturing.stage = None;
                self.shell.reader.did("No picture taken");
                self.shell.changed.windows = true;
            }
            return;
        }
        self.pointing_key(time_ns, code, shift, says);
        self.marks_on(time_ns, |marking| marking.key(code, shift, ctrl), says);
    }

    /// The arrow key that is held goes one step further, if that is due at
    /// `now_ns`. One step also where several are: a desktop that was busy
    /// goes no further than the person sees.
    fn arrow_goes_on(&mut self, now_ns: u64) {
        if !self.picturing.arrows_go_on() {
            return;
        }
        let each_ns = 1_000_000_000 / u64::from(self.repeat.1.max(1));
        let arrow = self.picturing.arrow.as_mut().filter(|arrow| arrow.due_ns <= now_ns);
        let Some(arrow) = arrow else { return };
        (arrow.due_ns, arrow.again) = (now_ns.saturating_add(each_ns), true);
        let code = arrow.code;
        let held = self.shell.seat.get_keyboard().map(|keyboard| keyboard.modifier_state());
        let held = held.map_or((false, false), |held| (held.shift, held.ctrl));
        self.key_steps(now_ns, code, held, false);
    }

    /// The key `code` came up: an arrow goes no further, and a screen reader
    /// says where it went, which it does not say at each step.
    pub(super) fn marking_key_up(&mut self, code: u16) {
        let arrow = self.picturing.arrow.take_if(|arrow| arrow.code == code);
        if !arrow.is_some_and(|arrow| arrow.again) {
            return;
        }
        let says = match &self.picturing.stage {
            Some(Stage::Pointing(dropper)) => dropper.says(),
            Some(Stage::Marking(shown)) => shown.marking.says(),
            _ => return,
        };
        self.shell.reader.did(&says);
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
        if self.shell.clipboard.inputs.driven {
            return self.driven_button(code, pressed);
        }
        if self.bar_button(time_ns, at, code, pressed) {
            return true;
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
        self.pointing_button(time_ns, code, pressed);
        if code == BTN_LEFT {
            let does = |marking: &mut Marking| {
                if pressed { marking.pressed(at) } else { marking.released(at) }
            };
            self.marks_on(time_ns, does, false);
        }
        true
    }

    /// A program that drives the desktop has the button `code` go down or up
    /// while the person marks: nothing hears it, and what the person holds they
    /// hold still. Returns whether that is so, and not where the button went
    /// down before the marking began.
    fn driven_button(&mut self, code: u16, pressed: bool) -> bool {
        let Picturing { driven, on_bar, .. } = &mut self.picturing;
        if pressed {
            driven.push(code);
        } else if let Some(was) = driven.iter().position(|other| *other == code) {
            driven.swap_remove(was);
        } else {
            return self.on_banner.contains(&code) || on_bar.contains(&code);
        }
        true
    }

    /// The pointer is to go to `at`. Returns whether the person marks: no
    /// program hears of the motion then. It goes nowhere for a program that
    /// drives the desktop, which would move what the person drags.
    pub(super) fn marking_moves(&mut self, time_ns: u64, at: Point<f64, Logical>) -> bool {
        if !self.picturing.marks() {
            return false;
        }
        if self.shell.clipboard.inputs.driven {
            return true;
        }
        let on_bar = self.bar_moves(time_ns, at);
        self.screens.point(at);
        if on_bar {
            self.settle();
            return true;
        }
        self.pointing_moves(time_ns);
        self.marks_on(time_ns, |marking| marking.moved(at), false);
        true
    }

    /// Does what follows from `input` to the marking. With `says` the
    /// screen reader says what is lit then, as after a key.
    pub(super) fn marks_on(
        &mut self,
        time_ns: u64,
        input: impl FnOnce(&mut Marking) -> Does,
        says: bool,
    ) {
        // A picture is the person's to mark, and no program's that drives the
        // desktop.
        if self.shell.clipboard.inputs.driven {
            return;
        }
        let held = self.shell.seat.get_keyboard().map(|keyboard| keyboard.modifier_state());
        let holds =
            held.map_or_else(Holds::default, |held| Holds { shift: held.shift, alt: held.alt });
        let Some(Stage::Marking(shown)) = &mut self.picturing.stage else { return };
        shown.marking.hold(holds);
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
                if self.picturing.for_client {
                    if !self.client_may_have(&shown, thing) {
                        self.picturing.stage = Some(Stage::Marking(shown));
                        return;
                    }
                    self.picturing.for_client = false;
                    let done = self.marked_for_client(Some((&shown, thing)));
                    self.say_failed(done);
                } else if let Some(object) = self.picturing.for_app.take() {
                    let marked = match thing {
                        Thing::Part(on, part) => Some((shown.marking.screens()[on].area, part)),
                        Thing::Window(_) | Thing::Screen(_) => None,
                    };
                    self.marked_for(&object, marked);
                } else {
                    self.keep_marked(&shown, thing);
                    match self.picturing.choices.delay {
                        0 => {
                            let done = self.taken(&shown, thing);
                            self.say_failed(done);
                        }
                        seconds => self.takes_in(time_ns, seconds, &shown, thing),
                    }
                }
                self.end_marking(time_ns);
            }
            Does::Later => {
                let on = shown.marking.screens()[shown.marking.on()];
                self.counts((time_ns, COUNTDOWN_SECONDS), (on.area, on.zoom), Then::Marks);
                self.end_marking(time_ns);
            }
            Does::Copies => {
                let (on, at, _) = shown.marking.pointed();
                if let Some(color) = color_of(&shown.stills[on], at) {
                    let code = code(color);
                    shown.settle(self.shell.windows.dress());
                    self.shell.clipboard.copy_words(&code);
                    self.shell.reader.did(&format!("{code} copied"));
                    self.screens.stale();
                }
            }
            Does::Leaves => {
                self.picturing.stage = None;
                if let Some(object) = self.picturing.for_app.take() {
                    self.marked_for(&object, None);
                }
                if std::mem::take(&mut self.picturing.for_client) {
                    self.shell.consents.pictures.declined();
                }
                self.shell.reader.did("No picture taken");
                self.end_marking(time_ns);
            }
        }
        self.settle();
    }

    /// Keeps that the person took `thing` of `shown`, and where it is if it is
    /// a part, which is there again when they mark next.
    fn keep_marked(&mut self, shown: &Shown, thing: Thing) {
        self.picturing.took = match thing {
            Thing::Part(on, part) => {
                self.picturing.last = Some((shown.marking.screens()[on].area, part));
                Shot::Part
            }
            Thing::Window(_) => Shot::Window,
            Thing::Screen(_) => Shot::Screen,
        };
    }

    /// Counts `seconds` from `now_ns` in the corner of the screen `on` until
    /// `then`.
    fn counts(
        &mut self,
        (now_ns, seconds): (u64, u32),
        on: (Rectangle<i32, Logical>, Zoom),
        then: Then,
    ) {
        let dress = self.shell.windows.dress();
        let counting = Counting::new(dress, (now_ns, seconds), on, then);
        self.picturing.stage = Some(Stage::Counting(counting));
        self.shell.reader.did(&format!("In {seconds} seconds. Escape ends it."));
    }

    /// Has `thing` of what `shown` has taken `seconds` after `now_ns`, as it
    /// is then.
    fn takes_in(&mut self, now_ns: u64, seconds: u32, shown: &Shown, thing: Thing) {
        let screens = shown.marking.screens();
        let ShotChoices { pointer, shadow, .. } = self.picturing.choices;
        let (on, then) = match thing {
            Thing::Part(on, part) => (on, Then::Screen(screens[on].area, Some(part), pointer)),
            Thing::Screen(on) => (on, Then::Screen(screens[on].area, None, pointer)),
            Thing::Window(at) => {
                (shown.marking.on(), Then::Window(shown.windows[at].clone(), shadow))
            }
        };
        self.counts((now_ns, seconds), (screens[on].area, screens[on].zoom), then);
    }

    /// The seconds are over: does what was to follow.
    fn does_then(&mut self, then: Then) {
        // The session may be locked by now, or a card up.
        if !self.lets_picture() {
            if self.shows_here() {
                self.tell("No picture", "A question came first. Answer it, and press Print again.");
            }
            return;
        }
        let done = match then {
            Then::Marks => return self.take_picture(Asked::Shot(Shot::Part)),
            Then::Window(window, shadow) => {
                self.picture_window(&window, For::Person, (None, shadow))
            }
            Then::Screen(area, part, pointer) => {
                let on = self.screens.as_pictured().into_iter().find(|on| on.area == area);
                on.map_or(Ok(()), |on| self.picture_screen(on, part, pointer))
            }
        };
        self.say_failed(done);
    }

    /// Takes `thing` of what `shown` has.
    fn taken(&mut self, shown: &Shown, thing: Thing) -> Result<(), PixmanError> {
        if let Thing::Window(at) = thing {
            let how = (Some(shown), self.picturing.choices.shadow);
            return self.picture_window(&shown.windows[at], For::Person, how);
        }
        let of = match thing {
            Thing::Screen(on) => self.called(shown.marking.screens()[on].area),
            Thing::Part(..) | Thing::Window(_) => A_PART.to_owned(),
        };
        if let Some((pixels, left_out)) = shown.taken(thing) {
            self.keep_picture(pixels, left_out, &of);
        }
        Ok(())
    }

    /// The desktop is the programs' again: the one under the pointer hears
    /// where it is, and one that held it has it back where it was.
    pub(super) fn end_marking(&mut self, time_ns: u64) {
        self.shell.changed.windows = true;
        self.let_buttons_go();
        let at = self.picturing.held_at.take().unwrap_or_else(|| self.shell.pointer_at());
        self.put(time_ns, at);
    }

    /// The buttons that are held as a marking ends are the next one's no more:
    /// one that the bar had comes up for it as for any panel, and one that a
    /// program held for nobody.
    fn let_buttons_go(&mut self) {
        self.picturing.on_bar.clear();
        self.on_banner.append(&mut self.picturing.driven);
    }

    /// Whatever is under way of a picture ends without one: the session
    /// locks, the desktop goes to the back or its screens are others.
    pub(super) fn drop_marking(&mut self) {
        self.picturing.held_at = None;
        self.picturing.arrow = None;
        self.let_buttons_go();
        if let Some(object) = self.picturing.for_app.take() {
            // The app hears of the lock, if it is that.
            self.settle_captures();
            self.marked_for(&object, None);
            self.shell.captures.end_color(&object, Reason::Canceled);
        }
        // Nobody marked anything for the client, if its call is not over.
        if std::mem::take(&mut self.picturing.for_client) && self.shell.consents.pictures.marks() {
            self.shell.consents.pictures.declined();
        }
        if self.picturing.stage.take().is_some() {
            self.shell.changed.windows = true;
        }
    }

    /// Counts the seconds at `now_ns` until the person marks again, and has
    /// them mark once they are over. An arrow key that is held goes on.
    pub(super) fn picture_step(&mut self, now_ns: u64) {
        self.arrow_goes_on(now_ns);
        self.shot_bar_step(now_ns);
        self.shot_stands_step(now_ns);
        if let Some(Stage::Pointing(dropper)) = &mut self.picturing.stage {
            dropper.shows(now_ns);
        }
        let Some(Stage::Counting(counting)) = &mut self.picturing.stage else { return };
        if counting.due() > now_ns {
            return;
        }
        if !counting.step(self.shell.windows.dress(), now_ns) {
            let then = counting.then.clone();
            self.picturing.stage = None;
            self.does_then(then);
        }
        self.shell.changed.windows = true;
        self.settle();
    }

    /// The shape the pointer shows while the person marks or points at a
    /// color: a cross, and an arrow over the marking's bar.
    pub(super) fn marking_shape(&self) -> Option<Shape> {
        if matches!(self.picturing.stage, Some(Stage::Pointing(_))) {
            return Some(Shape::Crosshair);
        }
        let marking = self.picturing.marking()?;
        let over_bar = marking.way_at(self.shell.pointer_at()).is_some() || self.is_on_bar();
        Some(if over_bar { Shape::Default } else { Shape::Crosshair })
    }
}
