// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of the screen (ADR 1211).
//!
//! windowd takes them itself, when the person presses Print, and at
//! desktopd's `take_picture` with the serial of a press of the person's.
//! No program takes one, and none is told of one. What drives the desktop,
//! a test or an AI client, takes none and marks none.
//!
//! An AI client can ask the person for a picture ([`crate::consent::picture`]):
//! they mark it themselves, in the same marking, look at it and send it or
//! not. It is no file of theirs, and is not on their clipboard.
//!
//! [`marking`] is what the person marks, as plain data, and how it looks.
//! [`taking`] has the pixels, from the pieces of [`crate::scene`].
//! [`saving`] writes the file, sends the notification and hears its
//! buttons, on a thread of its own. This module holds what is under way
//! ([`Picturing`]), and `desktop/picturing.rs` does each step: which key,
//! which press, what is refused.
//!
//! When Print does nothing, look there first: the session may be locked, a
//! card may be up, or a marking may be under way. When a picture was taken
//! and no file is there, `desktop:` lines on the standard error say why.
//! The boot test is `desktop-picture`.

pub mod eyedropper;
pub mod marking;
pub mod saving;
pub mod taking;

use settings_file::windows::PICTURE_FOLDER;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::{Rect, Theme, Zoom};
use window_protocols::shell::Shot;
use window_protocols::shell::held::ShotChoices;

use self::eyedropper::Eyedropper;
use self::marking::look::{Drawn, said};
use self::marking::{Countdown, Marking, Thing, Way};
use self::taking::Pixels;
use crate::desktop::shot_taken::Standing;
use crate::look::Dress;
use crate::picture::Picture;
use crate::scene::{Onto, Over, Piece};
use crate::settings::Settings;

/// How many pictures may wait to be saved. Each holds its pixels until
/// then, which are 33,177,600 bytes for a screen of 3840 by 2160, and one
/// takes a good part of a second to be written.
pub const WAITING_MOST: usize = 3;

/// What a picture is asked for of.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// What a Print key or desktopd names.
    Shot(Shot),
    /// This window, from its own menu: with its contents, which the person
    /// has in front of them, though its program calls them private.
    Window(Window),
}

/// A picture that was taken, on its way to be saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// Its pixels.
    pub pixels: Pixels,
    /// How many windows are a plate in it.
    pub left_out: usize,
    /// The folder it is saved in, as the person's settings name it.
    pub folder: String,
}

/// The screens as they stood when a marking began, and the marking.
///
/// The still pictures are of all screens at their own pixels: 33,177,600
/// bytes, about 33 MB, for each screen of 3840 by 2160, and twice those of one
/// window that something covers. They live as long as this does, which is
/// until the picture is taken or the person leaves.
#[derive(Debug)]
pub struct Shown {
    /// What is marked.
    pub marking: Marking,
    /// The picture of each of the marking's screens.
    pub stills: Vec<Picture>,
    /// The marking's windows.
    pub windows: Vec<Window>,
    /// The frames of the windows that are plates in the stills.
    pub left_out: Vec<Rectangle<i32, Logical>>,
    /// The pointer as it was when the marking began, over the still of the
    /// screen at this place, and whether the picture has it.
    pub pointer: Option<(usize, taking::Over)>,
    pub with_pointer: bool,
    /// The pointer's picture, for the still.
    pointer_drawn: Option<Picture>,
    /// The window that is lit though something covers it, by its place among
    /// the marking's, and how it is by itself, unless no picture may show it.
    raised: Option<(usize, Option<Raised>)>,
    drawn: Drawn,
}

/// A window that something covers, by itself: as the marking shows it and the
/// picture has it.
#[derive(Debug)]
struct Raised {
    pixels: Pixels,
    picture: Picture,
}

impl Shown {
    /// A marking that begins, with its boxes drawn as `dress` has them.
    pub fn new(
        dress: &Dress,
        marking: Marking,
        stills: Vec<Picture>,
        windows: Vec<Window>,
        left_out: Vec<Rectangle<i32, Logical>>,
        (pointer, with_pointer): (Option<(usize, taking::Over)>, bool),
    ) -> Shown {
        let pointer_drawn = pointer.as_ref().map(|(on, over)| {
            let (pixels, zoom) = (over.pixels.as_chunks::<4>().0, marking.screens()[*on].zoom);
            let pixels: Vec<u32> = pixels.iter().map(|pixel| u32::from_le_bytes(*pixel)).collect();
            Picture::of_pixels(zoom, over.at, &pixels)
        });
        let mut shown = Shown {
            marking,
            stills,
            windows,
            left_out,
            pointer,
            with_pointer,
            pointer_drawn,
            raised: None,
            drawn: Drawn::default(),
        };
        shown.settle(dress);
        shown
    }

    /// Draws the boxes of what is marked, if they are others than were
    /// drawn last.
    pub fn settle(&mut self, dress: &Dress) {
        self.drawn.settle(dress, &self.marking, &self.stills);
    }

    /// Adds to `pieces` what the screen whose area of the desktop is
    /// `area` shows while the person marks, from the front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        area: Rectangle<i32, Logical>,
        looks: (&Theme, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let at = self.marking.screens().iter().position(|screen| screen.area == area);
        let Some((at, still)) = at.and_then(|at| Some((at, self.stills.get(at)?))) else {
            return Ok(());
        };
        let pointer = self.pointer.as_ref().filter(|(on, _)| self.with_pointer && *on == at);
        let pointer = pointer.and(self.pointer_drawn.as_ref());
        let raised = self.raised.as_ref().and_then(|(window, raised)| {
            let is_lit = self.marking.lit() == Some(Thing::Window(*window));
            raised.as_ref().filter(|_| is_lit).map(|raised| &raised.picture)
        });
        let (marking, shows) = ((&self.marking, at), (still, raised, pointer));
        self.drawn.pieces(renderer, marking, shows, looks, pieces)
    }

    /// The window that is lit though something covers it, by its place among
    /// the marking's, if [`Shown::raise`] was not called for it last.
    pub fn to_raise(&self) -> Option<usize> {
        let Some(Thing::Window(at)) = self.marking.lit() else { return None };
        let was = self.raised.as_ref().map(|(at, _)| *at);
        (self.marking.windows()[at].covered && was != Some(at)).then_some(at)
    }

    /// The window `at` of the marking's is by itself as `pixels` have it at
    /// `zoom`: none if no picture may show it.
    pub fn raise(&mut self, at: usize, zoom: Zoom, pixels: Option<Pixels>) {
        let raised = pixels.map(|pixels| {
            let each = pixels.bytes.as_chunks::<4>().0.iter();
            let drawn: Vec<u32> = each.map(|pixel| u32::from_le_bytes(*pixel)).collect();
            let rect = Rect::new(0, 0, pixels.size.0 as i32, pixels.size.1 as i32);
            Raised { picture: Picture::of_pixels(zoom, rect, &drawn), pixels }
        });
        self.raised = Some((at, raised));
    }

    /// The pixels of `window` by itself as the marking showed them last, if
    /// something covered it.
    pub fn raised(&self, window: &Window) -> Option<&Pixels> {
        let (at, raised) = self.raised.as_ref()?;
        raised.as_ref().filter(|_| self.windows[*at] == *window).map(|raised| &raised.pixels)
    }

    /// The screen that `window` was whole on, by its place among the
    /// marking's, if it was on one where its frame `frame` is, and nothing
    /// covered any of it there.
    pub fn uncovered(&self, window: &Window, frame: Rectangle<i32, Logical>) -> Option<usize> {
        let at = self.windows.iter().position(|other| other == window)?;
        let stood = &self.marking.windows()[at];
        if stood.covered || stood.frame != frame {
            return None;
        }
        self.marking.screens().iter().position(|screen| screen.area.contains_rect(frame))
    }

    /// The pixels of the part or the screen `thing`, and how many windows
    /// are a plate in it: none for a window, which is not taken from here.
    pub fn taken(&self, thing: Thing) -> Option<(Pixels, usize)> {
        let (at, part) = match thing {
            Thing::Part(at, part) => (at, part),
            Thing::Screen(at) => (at, self.marking.screens()[at].whole()),
            Thing::Window(_) => return None,
        };
        let screen = &self.marking.screens()[at];
        let reaches =
            |frame: &&Rectangle<i32, Logical>| !screen.pixels_of(**frame).shared(&part).is_empty();
        let left_out = self.left_out.iter().filter(reaches).count();
        let Rect { w, h, .. } = part;
        let mut bytes = self.stills[at].part(part);
        if let Some((_, over)) =
            self.pointer.as_ref().filter(|(on, _)| self.with_pointer && *on == at)
        {
            taking::lay(&mut bytes, (w, h), over.at.moved(-part.x, -part.y), &over.pixels);
        }
        Some((Pixels { size: (w as u32, h as u32), bytes }, left_out))
    }
}

/// What is taken once the seconds are over, of what the screens show then.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// The person marks again.
    Marks,
    /// This part of the screen whose area of the desktop is this, or all of
    /// it, with the pointer in it or not.
    Screen(Rectangle<i32, Logical>, Option<Rect>, bool),
    /// This window, with its shadow or without.
    Window(Window, bool),
}

/// The count of the seconds until a picture is taken or the person marks
/// again, in the corner of a screen.
#[derive(Debug)]
pub struct Counting {
    /// What follows.
    pub then: Then,
    countdown: Countdown,
    /// The seconds it shows.
    left: u32,
    /// The corner of the screen it shows on, and that screen's zoom.
    on: (Point<i32, Logical>, Zoom),
    picture: Picture,
}

impl Counting {
    /// A count of `seconds` until `then` that begins at `now_ns` on the screen
    /// `area` at `zoom`.
    pub fn new(
        dress: &Dress,
        (now_ns, seconds): (u64, u32),
        (area, zoom): (Rectangle<i32, Logical>, Zoom),
        then: Then,
    ) -> Counting {
        let countdown = Countdown::new(now_ns, seconds);
        let left = countdown.left(now_ns);
        let picture = Counting::draw(dress, zoom, left);
        Counting { then, countdown, left, on: (area.loc, zoom), picture }
    }

    fn draw(dress: &Dress, zoom: Zoom, left: u32) -> Picture {
        let words = format!("A picture in {left}");
        said(dress, zoom, &words, |theme, _| (theme.banner.margin, theme.banner.margin))
    }

    /// Shows the seconds that are left at `now_ns`. Returns whether any
    /// are.
    pub fn step(&mut self, dress: &Dress, now_ns: u64) -> bool {
        let left = self.countdown.left(now_ns);
        if left != self.left && left > 0 {
            self.left = left;
            self.picture = Counting::draw(dress, self.on.1, left);
        }
        left > 0
    }

    /// When it is to be stepped next, on the monotonic clock.
    pub fn due(&self) -> u64 {
        self.countdown.due(self.left)
    }

    /// Its box, and where it lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.on.0, picture: &self.picture }
    }

    /// The seconds it shows.
    #[cfg(test)]
    pub fn left(&self) -> u32 {
        self.left
    }
}

/// What is under way.
#[derive(Debug)]
pub enum Stage {
    /// The person marks: the screens stand still, and every key and press
    /// is the marking's.
    Marking(Box<Shown>),
    /// The desktop is as ever for a few seconds, and then the picture is
    /// taken or they mark again. Escape ends it.
    Counting(Counting),
    /// The person points at a color for a program: the screens stand still
    /// too, and every key and press is the eyedropper's.
    Pointing(Box<Eyedropper>),
}

/// An arrow key that the person holds down while they mark or point.
#[derive(Clone, Copy, Debug)]
pub struct HeldArrow {
    /// Its Linux code.
    pub code: u16,
    /// When it goes a step further, on the monotonic clock.
    pub due_ns: u64,
    /// Whether it went further than by its press.
    pub again: bool,
}

/// How far desktopd is with the bar of a marking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarComes {
    /// It was asked to show it since the last frame, which says the time.
    Asked,
    /// It has until then on the monotonic clock, or windowd draws its own.
    Until(u64),
    /// Nothing is waited for: a bar shows, or nobody marks.
    Here,
}

/// Pictures as the desktop has them: what is under way, what waits to be
/// saved, and what the person has set.
#[derive(Debug)]
pub struct Picturing {
    /// What is under way, if anything is.
    pub stage: Option<Stage>,
    /// What was taken, until `main` hands it on to be saved.
    pub taken: Vec<Taken>,
    /// The capture of an app that the person marks a part of a screen for, or
    /// the color that they point at, if it is for one: nothing is kept for the
    /// person then.
    pub for_app: Option<ObjectId>,
    /// Whether the person marks what an AI client gets
    /// ([`crate::consent::picture`]): nothing is kept for them then either.
    pub for_client: bool,
    /// Where a program held the pointer when the marking began, to put it
    /// back there.
    pub held_at: Option<Point<f64, Logical>>,
    /// The arrow key that is held down, if one is.
    pub arrow: Option<HeldArrow>,
    /// What the person chose for their pictures. Whether the pointer is in one
    /// and whether a window has its shadow begin as they have set it
    /// (`picture_pointer`, `picture_shadow`).
    pub choices: ShotChoices,
    /// How they have set those two, the pointer first.
    set: (bool, bool),
    /// Whether the bar opens with what the last picture from it was of
    /// (`picture_as_last`), and not with an area.
    as_last: bool,
    /// What that picture was of.
    pub took: Shot,
    /// The part they took last, and the area of the desktop of its screen.
    pub last: Option<(Rectangle<i32, Logical>, Rect)>,
    /// How far desktopd is with its bar for the marking.
    pub bar: BarComes,
    /// The one that was taken last, while it shows small.
    pub standing: Option<Standing>,
    /// The person sent the keyboard to that one, by the key for it.
    pub shot_was_given_keys: bool,
    /// The numbers of those whose files are to be written.
    pub writes: Vec<u32>,
    /// The buttons that went down on desktopd's bar, until they come up.
    pub on_bar: Vec<u16>,
    /// Those that a program that drives the desktop holds since the marking
    /// began, until they come up.
    pub driven: Vec<u16>,
    /// The folder pictures are saved in (`picture_folder`).
    pub folder: String,
}

impl Picturing {
    /// Nothing under way, with the settings as built.
    pub fn new() -> Picturing {
        Picturing {
            stage: None,
            taken: Vec::new(),
            for_app: None,
            for_client: false,
            held_at: None,
            arrow: None,
            choices: ShotChoices::default(),
            set: (false, false),
            as_last: false,
            took: Shot::Part,
            last: None,
            bar: BarComes::Here,
            standing: None,
            shot_was_given_keys: false,
            writes: Vec::new(),
            on_bar: Vec::new(),
            driven: Vec::new(),
            folder: PICTURE_FOLDER.to_owned(),
        }
    }

    /// Pictures are taken and saved as `settings` say from now on. What the
    /// person chose on the bar holds until they set that itself otherwise: a
    /// setting of anything else brings them here too.
    pub fn set(&mut self, settings: &Settings) {
        let set = (settings.picture_pointer, settings.picture_shadow);
        if self.set.0 != set.0 {
            self.choices.pointer = set.0;
        }
        if self.set.1 != set.1 {
            self.choices.shadow = set.1;
        }
        self.set = set;
        self.choices.stays = settings.picture_stays;
        self.as_last = settings.picture_as_last;
        self.folder.clone_from(&settings.picture_folder);
    }

    /// What the bar opens with.
    pub fn begins_with(&self) -> Shot {
        if self.as_last { self.took } else { Shot::Part }
    }

    /// The marking under way, if one is.
    pub fn marking(&self) -> Option<&Marking> {
        match &self.stage {
            Some(Stage::Marking(shown)) => Some(&shown.marking),
            _ => None,
        }
    }

    /// Whether the person marks or points at a color, so that every key and
    /// press is that one's.
    pub fn marks(&self) -> bool {
        matches!(self.stage, Some(Stage::Marking(_) | Stage::Pointing(_)))
    }

    /// When something of it is due, on the monotonic clock.
    pub fn due(&self) -> Option<u64> {
        let stands = self.standing.as_ref().map(Standing::due);
        stands.into_iter().chain(self.stage_due()).min()
    }

    /// When something of what the person marks with is due.
    fn stage_due(&self) -> Option<u64> {
        match &self.stage {
            Some(Stage::Counting(counting)) => Some(counting.due()),
            _ => {
                let arrow = self.arrow.filter(|_| self.arrows_go_on()).map(|arrow| arrow.due_ns);
                let bar = match self.bar {
                    BarComes::Until(until) => Some(until),
                    BarComes::Asked | BarComes::Here => None,
                };
                arrow.into_iter().chain(bar).min()
            }
        }
    }

    /// Whether an arrow key that is held goes on: where it goes by pixels, and
    /// not where each step has another window or screen light up.
    pub fn arrows_go_on(&self) -> bool {
        match &self.stage {
            Some(Stage::Pointing(_)) => true,
            Some(Stage::Marking(shown)) => shown.marking.way() == Way::Part,
            _ => false,
        }
    }
}
