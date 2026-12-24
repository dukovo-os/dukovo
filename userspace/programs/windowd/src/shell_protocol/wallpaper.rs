// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures behind the windows, which desktopd gives
//! (`dukovo_shell_manager_v1.set_wallpaper`, ADR 1202).
//!
//! desktopd draws a picture for one screen in that screen's own pixels
//! and hands it over as a sealed memory file. windowd reads the pixels
//! into a buffer of its own, in the format its renderer draws in, so that
//! showing one is a copy and nothing desktopd does later changes it: the
//! picture stays when desktopd ends, and is part of the picture of the
//! desktop that sessiond's prompt shows. The file is never mapped.
//!
//! A screen has one picture for all of its desktops, or one for a desktop
//! of its own, and a picture that is given twice is kept once. A new
//! picture comes over the old one within the time desktopd names, or at
//! once where nothing moves on the desktop. A screen that went has its
//! pictures again if it comes back within [`KEPT_NS`]. With no picture the
//! desktop has the theme's plain ground.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs::File;
use std::hash::Hasher;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::rc::Rc;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::pixman::{PixmanError, PixmanFrame, PixmanRenderer, PixmanTexture};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Frame, ImportMem};
use smithay::output::Output;
use smithay::utils::{Buffer, Logical, Physical, Rectangle, Scale, Size, Transform};
use sysapi::memory::is_sealed;
use window_protocols::shell::{EVERY_DESKTOP, FADE_MOST_MS, manager};

use super::Fault;
use crate::scene::{Onto, Piece};
use crate::shell::Shell;
use crate::windows::desks::{self, Moved};

/// How long the pictures of a screen that went are kept for its coming
/// back, in nanoseconds: a minute, in which a monitor that is turned off
/// and on, or a cable that is moved, is back.
const KEPT_NS: u64 = 60_000_000_000;

/// How many bytes a pixel has.
const PIXEL: usize = 4;

/// A picture as desktopd gives it.
#[derive(Debug)]
pub struct Given {
    /// The sealed memory file its pixels are in.
    pub file: OwnedFd,
    /// Its size.
    pub size: (u32, u32),
    /// The bytes from a row to the next.
    pub stride: u32,
    /// How long it takes to come, in milliseconds.
    pub fade_ms: u32,
}

/// The pixels of a picture: as they were read, until the renderer takes
/// them in with the first frame that shows them.
#[derive(Debug)]
enum Pixels {
    Read(Vec<u8>),
    Taken(PixmanTexture),
}

/// A picture.
#[derive(Debug)]
struct Paper {
    size: Size<i32, Buffer>,
    /// The sum of its pixels, which tells it from any other.
    sum: u64,
    /// What the renderer knows it by, and how often what it shows changed
    /// as it came.
    id: Id,
    commit: Cell<CommitCounter>,
    pixels: RefCell<Pixels>,
}

impl Paper {
    /// The renderer's picture of the pixels, which are let go of when the
    /// renderer has them.
    fn texture(&self, renderer: &mut PixmanRenderer) -> Result<PixmanTexture, PixmanError> {
        let mut pixels = self.pixels.borrow_mut();
        let texture = match &*pixels {
            Pixels::Taken(texture) => return Ok(texture.clone()),
            Pixels::Read(read) => {
                renderer.import_memory(read, Fourcc::Xrgb8888, self.size, false)?
            }
        };
        *pixels = Pixels::Taken(texture.clone());
        Ok(texture)
    }

    /// Has the frames that show it draw it anew.
    fn touch(&self) {
        let mut commit = self.commit.get();
        commit.increment();
        self.commit.set(commit);
    }
}

/// A picture on its way over another.
#[derive(Debug)]
struct Fade {
    /// The one that showed, or none over the plain ground.
    from: Option<Rc<Paper>>,
    to: Rc<Paper>,
    /// When its first frame was, once it was, and how long it takes.
    since_ns: Option<u64>,
    for_ns: u64,
    /// How much of it shows, of 1.
    share: f32,
}

/// The pictures of a screen.
#[derive(Debug, Default)]
struct Held {
    /// The one of every desktop that has none of its own.
    every: Option<Rc<Paper>>,
    /// Those of one desktop each, by its number.
    own: BTreeMap<u32, Rc<Paper>>,
    fade: Option<Fade>,
    /// Since when the screen is gone, if it is.
    gone_ns: Option<u64>,
}

impl Held {
    /// The picture of the desktop at `desk`.
    fn of(&self, desk: usize) -> Option<&Rc<Paper>> {
        let own = u32::try_from(desk).ok().and_then(|desk| self.own.get(&desk));
        own.or(self.every.as_ref())
    }

    /// Every picture it holds.
    fn papers(&self) -> impl Iterator<Item = &Rc<Paper>> {
        self.every.iter().chain(self.own.values())
    }
}

/// The pictures, by the name of their screen. A screen has an entry from
/// its first picture until it has been gone for [`KEPT_NS`], so there are
/// no more than the machine has outputs.
#[derive(Debug, Default)]
pub struct Wallpapers {
    screens: BTreeMap<String, Held>,
}

/// How many pixels `screen` is drawn in, wide and high, as it is turned.
fn pixels_of(screen: &Output) -> Option<Size<i32, Physical>> {
    let mode = screen.current_mode()?;
    Some(screen.current_transform().transform_size(mode.size))
}

/// Why the pixels of a file are not taken.
const BAD: Fault =
    Fault(manager::BAD_PICTURE, c"the picture is not in a sealed file that is long enough for it");

/// The rows of the picture in `file` with nothing between them, if the
/// file is sealed and has them all, or `None` if the picture is not as
/// large as `screen`: it is `width` wide and `height` high, with `stride`
/// bytes from a row to the next.
fn read(
    file: OwnedFd,
    (width, height): (u32, u32),
    stride: u32,
    screen: Option<Size<i32, Physical>>,
) -> Result<Option<Vec<u8>>, Fault> {
    let [width, height, stride] = [width, height, stride].map(|length| length as usize);
    let row = width.checked_mul(PIXEL).filter(|row| *row <= stride).ok_or(BAD)?;
    let all = stride.checked_mul(height).ok_or(BAD)?;
    if !is_sealed(file.as_fd()) {
        return Err(BAD);
    }
    let file = File::from(file);
    let long = file.metadata().map_err(|_| BAD)?.len();
    if u64::try_from(all).map_or(true, |all| long < all) {
        return Err(BAD);
    }
    // Before any pixel is read: the screen's size bounds what is held.
    let fits = |size: Size<i32, Physical>| {
        (i32::try_from(width), i32::try_from(height)) == (Ok(size.w), Ok(size.h))
    };
    if !screen.is_some_and(fits) {
        return Ok(None);
    }
    // No more than `all`, which did not overflow.
    let mut pixels = vec![0; row * height];
    if row == stride {
        file.read_exact_at(&mut pixels, 0).map_err(|_| BAD)?;
        return Ok(Some(pixels));
    }
    for (at, into) in pixels.chunks_exact_mut(row).enumerate() {
        file.read_exact_at(into, (at * stride) as u64).map_err(|_| BAD)?;
    }
    Ok(Some(pixels))
}

/// Takes `given` as the picture of `desktop` of `screen`.
///
/// # Errors
///
/// What desktopd did wrong, for its manager.
pub fn set(shell: &mut Shell, screen: &Output, desktop: u32, given: Given) -> Result<(), Fault> {
    let Given { file, size, stride, fade_ms } = given;
    // There is no desktop of a greater number.
    if desktop != EVERY_DESKTOP && desktop as usize >= desks::MOST {
        return Ok(());
    }
    let Some(pixels) = read(file, size, stride, pixels_of(screen))? else { return Ok(()) };
    let size = Size::from((size.0 as i32, size.1 as i32));
    let name = screen.name();
    let desk = shell.windows.shown_desk(&name);
    let wallpapers = &mut shell.desktopd.wallpapers;
    let paper = wallpapers.paper_of(pixels, size);
    let held = wallpapers.screens.entry(name).or_default();
    let before = held.of(desk).cloned();
    if desktop == EVERY_DESKTOP {
        held.every = Some(paper);
        held.own.clear();
    } else {
        held.own.insert(desktop, paper);
    }
    let Some(now) = held.of(desk).cloned() else { return Ok(()) };
    if before.as_ref().is_some_and(|before| Rc::ptr_eq(before, &now)) {
        return Ok(());
    }
    let for_ms = fade_ms.min(FADE_MOST_MS);
    let comes = for_ms > 0 && !shell.windows.still;
    held.fade = comes.then(|| Fade {
        from: before,
        to: now,
        since_ns: None,
        for_ns: u64::from(for_ms) * 1_000_000,
        share: 0.0,
    });
    shell.changed.windows = true;
    Ok(())
}

impl Wallpapers {
    /// The picture of `pixels`, which is `size` large: the one that is
    /// held already, if it is the same.
    fn paper_of(&self, pixels: Vec<u8>, size: Size<i32, Buffer>) -> Rc<Paper> {
        let mut sum = DefaultHasher::new();
        sum.write(&pixels);
        let sum = sum.finish();
        let mut held = self.screens.values().flat_map(Held::papers);
        let same = held.find(|paper| paper.sum == sum && paper.size == size);
        same.cloned().unwrap_or_else(|| {
            Rc::new(Paper {
                size,
                sum,
                id: Id::new(),
                commit: Cell::default(),
                pixels: RefCell::new(Pixels::Read(pixels)),
            })
        })
    }

    /// Whether the screen named `screen` has a picture.
    pub fn has_one(&self, screen: &str) -> bool {
        self.screens.get(screen).is_some_and(|held| held.papers().next().is_some())
    }

    /// The desktops of the screen named `screen`, which were `count`, are
    /// where `moved` says: the picture of one goes with it, and that of a
    /// closed one is let go of. One that was given for a desktop that is
    /// not there yet waits in its place.
    pub fn desks_moved(&mut self, screen: &str, count: usize, moved: Moved) {
        let Some(held) = self.screens.get_mut(screen) else { return };
        let there = held.own.keys().copied().filter(|desk| (*desk as usize) < count);
        let there: Vec<u32> = there.collect();
        let went: Vec<(u32, Rc<Paper>)> = there
            .into_iter()
            .filter_map(|desk| {
                let paper = held.own.remove(&desk)?;
                Some((u32::try_from(moved.stays(desk as usize)?).ok()?, paper))
            })
            .collect();
        held.own.extend(went);
    }

    /// The screens there are at `now_ns` are those named `screens`.
    pub fn screens_are(&mut self, screens: &[String], now_ns: u64) {
        for (name, held) in &mut self.screens {
            if screens.contains(name) {
                held.gone_ns = None;
            } else {
                held.gone_ns.get_or_insert(now_ns);
            }
        }
    }

    /// When the pictures of a screen that went are let go of next, on the
    /// monotonic clock.
    pub fn due(&self) -> Option<u64> {
        let gone = self.screens.values().filter_map(|held| held.gone_ns);
        gone.min().map(|gone| gone.saturating_add(KEPT_NS))
    }

    /// It is `now_ns`: a picture that comes is as far as it is by now,
    /// and those of a screen that has been gone for long are let go of.
    /// Returns whether one still comes, and is due another frame.
    pub fn step(&mut self, now_ns: u64) -> bool {
        let long =
            |held: &Held| held.gone_ns.is_some_and(|gone| gone.saturating_add(KEPT_NS) <= now_ns);
        self.screens.retain(|_, held| !long(held));
        let mut comes = false;
        for held in self.screens.values_mut() {
            let Some(fade) = &mut held.fade else { continue };
            let since = *fade.since_ns.get_or_insert(now_ns);
            let gone = now_ns.saturating_sub(since);
            fade.to.touch();
            if gone >= fade.for_ns {
                held.fade = None;
                continue;
            }
            fade.share = (gone as f64 / fade.for_ns as f64) as f32;
            comes |= held.gone_ns.is_none();
        }
        comes
    }

    /// Adds to `pieces` the picture of the desktop at `under` of `screen`,
    /// whose area of the desktop is `area`, and over it that of the one at
    /// `over`, if there is one, with how much of it shows, of 1: from the
    /// front to the back.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take the pixels in.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        (screen, area): (&Output, Rectangle<i32, Logical>),
        (under, over): (usize, Option<(usize, f64)>),
        onto: Onto,
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let Some(held) = self.screens.get(&screen.name()) else { return Ok(()) };
        let Some(size) = pixels_of(screen) else { return Ok(()) };
        // The screen's own pixels, as many times larger as the magnifier
        // shows them: the picture is that large exactly, whatever the
        // screen's points round to.
        let times = onto.zoom() / screen.current_scale().fractional_scale();
        let onto = Rectangle::new(
            onto.place(area.loc),
            size.to_f64().upscale(times).to_i32_round::<i32>(),
        );
        let mut lay = |paper: &Paper, share: f32| {
            pieces.push(Piece::Paper(Laid {
                texture: paper.texture(renderer)?,
                id: paper.id.clone(),
                commit: paper.commit.get(),
                size: paper.size,
                onto,
                share,
            }));
            Ok(())
        };
        let under = held.of(under);
        // Two desktops with one picture show it as they do at rest.
        let over = over.and_then(|(desk, share)| Some((held.of(desk)?, share)));
        let is_under = |over: &Rc<Paper>| under.is_some_and(|under| Rc::ptr_eq(over, under));
        if let Some((over, share)) = over.filter(|(over, _)| !is_under(over)) {
            lay(over, share as f32)?;
        }
        let Some(paper) = under else { return Ok(()) };
        let fade = held.fade.as_ref().filter(|fade| Rc::ptr_eq(&fade.to, paper));
        lay(paper, fade.map_or(1.0, |fade| fade.share))?;
        fade.and_then(|fade| fade.from.as_ref()).map_or(Ok(()), |from| lay(from, 1.0))
    }
}

/// A picture where it lies in a screen's frame.
#[derive(Debug)]
pub struct Laid {
    texture: PixmanTexture,
    id: Id,
    commit: CommitCounter,
    size: Size<i32, Buffer>,
    /// The pixels of the frame it fills.
    onto: Rectangle<i32, Physical>,
    /// How much of it shows, of 1.
    share: f32,
}

impl Element for Laid {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.size.to_f64())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.onto
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[Rectangle::from_size(self.onto.size)])
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.share < 1.0 {
            OpaqueRegions::default()
        } else {
            OpaqueRegions::from_slice(&[Rectangle::from_size(self.onto.size)])
        }
    }

    fn alpha(&self) -> f32 {
        self.share
    }
}

impl RenderElement<PixmanRenderer> for Laid {
    fn draw(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), PixmanError> {
        let (upright, share) = (Transform::Normal, self.share);
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            upright,
            share,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pictures of a screen that is called `one`, which has `paper`.
    fn of_one_screen(paper: Rc<Paper>) -> Wallpapers {
        let held = Held { every: Some(paper), ..Held::default() };
        Wallpapers { screens: BTreeMap::from([("one".to_owned(), held)]) }
    }

    fn paper(shade: u8) -> Rc<Paper> {
        Wallpapers::default().paper_of(vec![shade; 16], (2, 2).into())
    }

    #[test]
    fn the_pictures_of_a_screen_that_went_are_kept_for_a_minute() {
        let here = ["one".to_owned()];
        let mut wallpapers = of_one_screen(paper(1));
        wallpapers.screens_are(&here, 1);
        assert_eq!(wallpapers.due(), None);
        wallpapers.screens_are(&[], 5);
        // It is gone since then, whatever else of the screens changes.
        wallpapers.screens_are(&["two".to_owned()], 50);
        assert_eq!(wallpapers.due(), Some(5 + KEPT_NS));
        wallpapers.step(4 + KEPT_NS);
        assert!(wallpapers.has_one("one"));
        wallpapers.screens_are(&here, 4 + KEPT_NS);
        assert_eq!(wallpapers.due(), None);
        wallpapers.step(5 + KEPT_NS);
        assert!(wallpapers.has_one("one"));
        wallpapers.screens_are(&[], 100);
        assert!(!wallpapers.step(100 + KEPT_NS));
        assert!(!wallpapers.has_one("one") && wallpapers.due().is_none());
    }

    #[test]
    fn a_picture_that_is_held_is_held_once() {
        let held = paper(1);
        let wallpapers = of_one_screen(held.clone());
        assert!(Rc::ptr_eq(&held, &wallpapers.paper_of(vec![1; 16], (2, 2).into())));
        assert!(!Rc::ptr_eq(&held, &wallpapers.paper_of(vec![2; 16], (2, 2).into())));
        assert!(!Rc::ptr_eq(&held, &wallpapers.paper_of(vec![1; 16], (4, 1).into())));
    }
}
