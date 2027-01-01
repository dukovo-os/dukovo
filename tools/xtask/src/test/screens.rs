// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens of a boot test's machine, each on its own: for the tests
//! of the display layer (ADR 0700), whose machines have a virtio
//! graphics card of several screens beside, or in place of, the screen
//! the other tests look at.
//!
//! A case gives the card the id `gpu0`, and for each screen whose
//! monitor it plugs in, resizes or pulls out, a remote viewer's socket:
//! `-vnc` with [`SCREEN_VIEW`]'s word for the screen. The script asks a
//! size of that socket as a viewer does ([`viewer`]), which is how a
//! monitor comes to a screen of the card, changes size and goes
//! ([`Vm::plug_monitor`]). A picture of one screen is the machine
//! protocol's `screendump` of that head of the card
//! ([`Vm::screenshot_of`]).
//!
//! The guest's side is `display-test` (userspace/programs/display-test),
//! which draws test patterns and says in the log what each screen
//! shows. A [`Watch`] reads those lines up to each step of the program
//! and compares a picture of every screen with what they say, pixel
//! for pixel. The tests of the desktop watch the same way
//! ([`Watch::of_desktop`]): their program is `window-test`
//! (userspace/programs/window-test), a window on the desktop, which says
//! what the screens show around it and in it. The frame around a
//! window is drawn here as windowd draws it, by the same library
//! (userspace/programs/window-frame).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use display_pattern::pattern;
use display_pattern::said::{self, BannerSaid, FrameButton, LookSaid, Rect, Said};
use screen_colors::filter::Filter;
use window_frame::banner::{self, Banner, Kind, Run};
use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::theme::{Chosen, Scheme, Source};
use window_frame::{Bar, Button, Canvas, Layout, Lit, Look, Shape, Theme, tip};

use super::{Case, QEMU_EXIT_RESET, Qmp, Vm, boot_report, screen_shows, viewer};
use crate::qemu;
use crate::screen::{self, Image};

/// A viewer of screen 0, 1, 2 or 3 of the virtio graphics card `gpu0`,
/// as `-vnc`'s argument: a Unix socket `<case>.screen<n>` in the test's
/// directory that QEMU listens on ([`view_socket`]).
pub(super) const SCREEN_VIEW: [&str; 4] =
    ["<screen view 0>", "<screen view 1>", "<screen view 2>", "<screen view 3>"];

/// The id the cases give their virtio graphics card.
const CARD: &str = "gpu0";

/// How long a screen has to show what the log says it does: the log
/// comes by the serial port, ahead of the frame.
const PATIENCE: Duration = Duration::from_secs(20);

/// The socket of case `name`'s viewer of screen `screen` in the test's
/// directory `dir`.
fn view_socket(dir: &Path, name: &str, screen: usize) -> PathBuf {
    dir.join(format!("{name}.screen{screen}"))
}

/// What `arg` stands for if it is one of [`SCREEN_VIEW`], for case
/// `name` in the test's directory `dir`.
pub(super) fn view_argument(arg: &str, dir: &Path, name: &str) -> Option<String> {
    let screen = SCREEN_VIEW.iter().position(|view| *view == arg)?;
    let socket = qemu::option_value(&view_socket(dir, name, screen));
    Some(format!("unix:{socket},display={CARD},head={screen},id=view{screen}"))
}

/// What follows each of `starts` on its line of the log so far, which
/// must have them in that order. The cards are found in the PCI scan,
/// which the boot report has read past by the time a case looks.
pub(super) fn found(vm: &Vm, starts: &[&str]) -> Result<Vec<String>, String> {
    let log = vm.log();
    let mut from = 0;
    let mut rests = Vec::new();
    for start in starts {
        let Some(at) = log[from..].find(start) else {
            return Err(format!("the kernel did not log \"{start}\" where it was looked for"));
        };
        from += at + start.len();
        rests.push(log[from..].lines().next().unwrap_or_default().trim().to_string());
    }
    Ok(rests)
}

/// Which screen of the machine the program's `name` is: `None` for the
/// first screen, the firmware's, and the head of the virtio card for
/// one of its.
fn head_of(name: &str) -> Result<Option<usize>, String> {
    let unknown = || format!("the test knows no screen named {name}");
    match name.split_once('/').ok_or_else(unknown)? {
        ("firmware0", "0") => Ok(None),
        ("virtio0", head) => head.parse().map(Some).map_err(|_| unknown()),
        _ => Err(unknown()),
    }
}

impl Vm {
    /// Plugs a monitor of `size` into screen `screen` of the virtio
    /// card, or gives the monitor that is there that size, as resizing
    /// the machine's window does.
    pub fn plug_monitor(
        &mut self,
        case: &Case,
        screen: usize,
        size: (u16, u16),
    ) -> Result<(), String> {
        viewer::ask_size(&view_socket(self.dir(), case.name, screen), size.0, size.1)
    }

    /// Pulls the monitor out of screen `screen` of the virtio card.
    pub fn unplug_monitor(&mut self, case: &Case, screen: usize) -> Result<(), String> {
        self.plug_monitor(case, screen, (0, 0))
    }

    /// Takes a picture of one screen: the machine's first for `None`,
    /// as [`Vm::screenshot`], and head `head` of the virtio card
    /// otherwise.
    pub fn screenshot_of(&mut self, head: Option<usize>) -> Result<Image, String> {
        let Some(head) = head else { return self.screenshot() };
        let socket = self.qmp.clone().ok_or("no QMP socket")?;
        let _ = std::fs::remove_file(&self.screenshot);
        Qmp::connect(&socket)?.execute(&format!(
            r#"{{"execute":"screendump","arguments":{{"filename":{},"device":"{CARD}","head":{head}}}}}"#,
            crate::bench::json_string(&self.screenshot.to_string_lossy())
        ))?;
        let bytes = std::fs::read(&self.screenshot)
            .map_err(|err| format!("reading {}: {err}", self.screenshot.display()))?;
        Image::parse_ppm(&bytes)
    }

    /// Waits until the consoles show each of `needles` on the screen
    /// consoled counts as `number`, from 1, which is the machine's
    /// screen `head` ([`Vm::screenshot_of`]): for up to 15 seconds, as
    /// [`Vm::expect_screen`] waits for the first screen.
    pub fn expect_console_on(
        &mut self,
        number: usize,
        head: Option<usize>,
        needles: &[&str],
    ) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let geometry = screen::Geometry::of_screen(&self.log(), number)
                .ok_or_else(|| format!("consoled did not say where screen {number}'s console is"));
            let shows = geometry.and_then(|geometry| {
                let text = screen::read_text(&self.screenshot_of(head)?, geometry)?;
                screen_shows(&text, needles)
            });
            match shows {
                Ok(()) => return Ok(()),
                Err(err) if Instant::now() >= until => {
                    return Err(format!("screen {number}: {err}"));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    }
}

/// What one screen should show.
#[derive(Debug, PartialEq, Eq)]
enum Expected {
    /// Nothing.
    Dark,
    /// A picture: its width and its pixels, row after row.
    Picture(usize, Vec<[u8; 3]>),
}

/// How far around a window's own pixels its frame and the frame's
/// shadow reach at the most, in pixels: the bar, the edges, and what
/// glows or is shaded around them.
const FRAME_REACH: u32 = 96;

/// How far the place `at` of a screen is from `rect`, along the axis it
/// is farther along: 0 inside it.
fn reach(rect: &Rect, at: (usize, usize)) -> u32 {
    let along = |at: usize, from: u32, length: u32| {
        let at = u32::try_from(at).unwrap_or(u32::MAX);
        from.saturating_sub(at).max((at + 1).saturating_sub(from + length))
    };
    along(at.0, rect.x, rect.width).max(along(at.1, rect.y, rect.height))
}

/// What a pixel of a screen the magnifier enlarges should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Enlarged {
    /// A pixel of a window's own.
    Own([u8; 3]),
    /// The ground, away from every window.
    Ground([u8; 3]),
    /// A frame or its shadow, drawn for the larger size: not compared.
    Frame,
}

/// Why `image` is not `wanted`, a screen `width` wide as the magnifier
/// shows it, or `None` if it is.
fn differs_enlarged(wanted: &[Enlarged], width: usize, image: &Image) -> Option<String> {
    let height = wanted.len() / width.max(1);
    if (image.width, image.height) != (width, height) {
        return Some(format!("it is {}x{}, not {width}x{height}", image.width, image.height));
    }
    let wrong = |&(x, y): &(usize, usize)| match wanted[y * width + x] {
        Enlarged::Own(pixel) | Enlarged::Ground(pixel) => image.pixel(x, y) != pixel,
        Enlarged::Frame => false,
    };
    let mut wrong =
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).filter(|place| wrong(place));
    let (x, y) = wrong.next()?;
    Some(format!(
        "{} of its {} pixels are not as enlarged, the first at ({x}, {y}): {:?}, not {:?}",
        wrong.count() + 1,
        wanted.len(),
        image.pixel(x, y),
        wanted[y * width + x]
    ))
}

/// Why `image` is not what is `expected`, or `None` if it is.
fn differs(expected: &Expected, image: &Image) -> Option<String> {
    let pixels = (0..image.height).flat_map(|y| (0..image.width).map(move |x| (x, y)));
    let Expected::Picture(width, wanted) = expected else {
        // A screen that shows nothing is black, but for the few words
        // the host may write on it to say so.
        let lit = pixels.filter(|&(x, y)| image.pixel(x, y) != [0; 3]).count();
        let dark = lit * 10 < image.width * image.height;
        return (!dark).then(|| format!("{lit} pixels are lit of a screen that shows nothing"));
    };
    let height = wanted.len() / width.max(&1);
    if (image.width, image.height) != (*width, height) {
        return Some(format!("it is {}x{}, not {width}x{height}", image.width, image.height));
    }
    let mut wrong = pixels.filter(|&(x, y)| image.pixel(x, y) != wanted[y * width + x]);
    let (x, y) = wrong.next()?;
    Some(format!(
        "{} of its {} pixels are not as drawn, the first at ({x}, {y}): {:?}, not {:?}",
        wrong.count() + 1,
        wanted.len(),
        image.pixel(x, y),
        wanted[y * width + x]
    ))
}

/// What every screen should show, by what `display-test` has said, or
/// `window-test`.
#[derive(Debug)]
pub(super) struct Watch {
    /// How each line of the program starts.
    start: &'static str,
    /// How far the log has been read.
    read: usize,
    /// Each screen the program has named.
    screens: BTreeMap<String, Expected>,
    /// Each window the program last said the frame of, by its title:
    /// its own pixels on the screen, and whether it is maximized.
    windows: BTreeMap<String, (Rect, bool)>,
    /// Where the corner of the box of the banner the program last said
    /// is on its screen.
    banner: Option<(u32, u32)>,
    /// What the words of the desktop's own things are written in.
    letters: Box<dyn Letters>,
    /// The theme the desktop's own things are drawn with: the built-in
    /// one as it is designed, until the program says another look.
    theme: Theme,
    /// The color filter the desktop has on, which changes every pixel
    /// of what the program says the screens show (ADR 0887).
    filter: Option<Filter>,
}

/// The theme of the look the program said, as windowd reads it: the
/// built-in theme, or the program's own file laid over it, in the
/// scheme, the colour and the intensity of the look.
fn theme_of(look: &LookSaid) -> Result<Theme, String> {
    let built_in = Source::built_in();
    let source = match look.theme.as_str() {
        said::BUILT_IN_THEME => built_in.clone(),
        name if name == said::THEME.0 => built_in.laid_over(said::THEME.1).0,
        name => return Err(format!("the test knows no theme named {name}")),
    };
    let scheme = Scheme::named(look.scheme.word()).ok_or("a scheme windowd has no name for")?;
    let chosen = source.chosen(scheme, look.colour.as_deref(), look.intensity);
    Ok(source.theme(Chosen { glass: look.glass, ..chosen }))
}

/// A window on the screen, for a test that points at its frame.
#[derive(Debug)]
pub(super) struct Framed {
    /// The frame's layout, from the frame's corner.
    pub layout: Layout,
    /// Where that corner is on the screen.
    corner: (i32, i32),
}

impl Framed {
    /// The place (`x`, `y`) of the frame, on the screen.
    pub(super) fn at(&self, x: i32, y: i32) -> (i32, i32) {
        (self.corner.0 + x, self.corner.1 + y)
    }
}

impl Default for Watch {
    /// A watch of what `display-test` says.
    fn default() -> Watch {
        Watch {
            start: said::START,
            read: 0,
            screens: BTreeMap::new(),
            windows: BTreeMap::new(),
            banner: None,
            letters: Box::new(Fixed::new()),
            theme: Theme::basic(),
            filter: None,
        }
    }
}

impl Watch {
    /// A watch of the screens of the desktop `vm` runs, by what
    /// `window-test` says. The desktop's words are drawn in the image's
    /// fonts, as windowd draws them, or in the consoles' letters where
    /// the image has not the theme's family, as windowd does then.
    pub(super) fn of_desktop(vm: &Vm) -> Watch {
        let named = Source::built_in().fonts();
        let letters: Box<dyn Letters> = match Fonts::load(&[vm.fonts().into()], &named) {
            Ok(fonts) => Box::new(fonts),
            Err(_) => Box::new(Fixed::new()),
        };
        Watch { start: said::WINDOW_START, letters, ..Watch::default() }
    }

    /// The program's name, as its lines have it.
    fn program(&self) -> &'static str {
        self.start.trim_end_matches(": ")
    }

    /// Colours `rect` of `screen`'s picture, each pixel as `colour`
    /// gives it for its column and row in the rectangle.
    fn paint(
        &mut self,
        screen: &str,
        rect: &Rect,
        colour: impl Fn(u32, u32) -> [u8; 3],
    ) -> Result<(), String> {
        let Some(Expected::Picture(width, pixels)) = self.screens.get_mut(screen) else {
            return Err(format!("{screen} was drawn on before it showed a picture"));
        };
        let (right, bottom) = ((rect.x + rect.width) as usize, (rect.y + rect.height) as usize);
        if right > *width || bottom * *width > pixels.len() {
            return Err(format!("{screen} was drawn on outside its picture: {rect:?}"));
        }
        for y in 0..rect.height {
            for x in 0..rect.width {
                let at = (rect.y + y) as usize * *width + (rect.x + x) as usize;
                pixels[at] = colour(x, y);
            }
        }
        Ok(())
    }

    /// Lays what windowd draws itself over `screen`'s picture, as
    /// windowd lays it over what is under it: `drawn` is the pixels of
    /// the rectangle `bounds`, whose places are from a corner that is
    /// at `corner` of the screen. What of them is off the screen is
    /// left out.
    fn lay_over(
        &mut self,
        screen: &str,
        corner: (i32, i32),
        bounds: window_frame::Rect,
        drawn: &[u8],
    ) -> Result<(), String> {
        let Some(Expected::Picture(width, pixels)) = self.screens.get_mut(screen) else {
            return Err(format!("{screen} was drawn on before it showed a picture"));
        };
        let (left, top) = (corner.0 + bounds.x, corner.1 + bounds.y);
        let (width, height) = (*width as i32, (pixels.len() / (*width).max(1)) as i32);
        for (index, pixel) in drawn.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (left + index as i32 % bounds.w, top + index as i32 / bounds.w);
            if (0..width).contains(&x) && (0..height).contains(&y) {
                let under = &mut pixels[(y * width + x) as usize];
                *under = window_frame::shown_over(*pixel, *under);
            }
        }
        Ok(())
    }

    /// Draws the frame of a window whose own pixels are `rect` of
    /// `screen` over the screen's picture, as windowd draws it for
    /// `look`.
    fn frame(
        &mut self,
        screen: &str,
        rect: &Rect,
        shape: Shape,
        look: &Look<'_>,
    ) -> Result<(), String> {
        let size = (rect.width as i32, rect.height as i32);
        let layout = Layout::of(&self.theme, size, shape, Bar::Full, None);
        let bounds = layout.bounds();
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        let canvas = &mut Canvas::over(bounds, &mut drawn);
        window_frame::draw::frame(&self.theme, self.letters.as_ref(), &layout, look, canvas);
        // The corner of the frame's box on the screen.
        let corner = (rect.x as i32 - layout.surface.x, rect.y as i32 - layout.surface.y);
        self.lay_over(screen, corner, bounds, &drawn)
    }

    /// Draws a banner whose box has its corner at `at` of `screen` over
    /// the screen's picture, as windowd draws it.
    fn banner(&mut self, screen: &str, at: (u32, u32), said: &BannerSaid) -> Result<(), String> {
        let body;
        let shown = match said {
            BannerSaid::Password => banner::PASSWORD,
            BannerSaid::Question => banner::QUESTION,
            BannerSaid::Notification { critical, from, title, body: words } => {
                body = [Run::Words(words)];
                let kind = if *critical { Kind::Critical } else { Kind::Notification };
                Banner { kind, from, title, body: &body }
            }
        };
        let letters = self.letters.as_ref();
        let bounds = banner::place(&self.theme, letters, &shown).bounds;
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        banner::draw(&self.theme, letters, &shown, &mut Canvas::over(bounds, &mut drawn));
        self.lay_over(screen, (at.0 as i32, at.1 as i32), bounds, &drawn)
    }

    /// Draws the tip of `name` over `screen`'s picture where windowd
    /// shows it: under `button`, a button's rectangle on the screen,
    /// and whole on the screen.
    fn tip(&mut self, screen: &str, button: &Rect, name: &str) -> Result<(), String> {
        let Some(Expected::Picture(width, pixels)) = self.screens.get(screen) else {
            return Err(format!("{screen} was drawn on before it showed a picture"));
        };
        let all = window_frame::Rect::new(0, 0, *width as i32, (pixels.len() / width) as i32);
        let letters = self.letters.as_ref();
        let size = tip::size(&self.theme, letters, name);
        let under = window_frame::Rect::new(
            button.x as i32,
            button.y as i32,
            button.width as i32,
            button.height as i32,
        );
        let at = tip::under(size, under, self.theme.tip.below, all);
        let bounds = tip::bounds(&self.theme, letters, name);
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        tip::draw(&self.theme, letters, name, &mut Canvas::over(bounds, &mut drawn));
        self.lay_over(screen, at, bounds, &drawn)
    }

    /// The window titled `title`, as the program last said it shows.
    pub(super) fn window(&self, title: &str) -> Result<Framed, String> {
        let Some((rect, maximized)) = self.windows.get(title) else {
            return Err(format!("{} said nothing of a window titled {title}", self.program()));
        };
        let shape = if *maximized { Shape::Maximized } else { Shape::Normal };
        let size = (rect.width as i32, rect.height as i32);
        let layout = Layout::of(&self.theme, size, shape, Bar::Full, None);
        let corner = (rect.x as i32 - layout.surface.x, rect.y as i32 - layout.surface.y);
        Ok(Framed { layout, corner })
    }

    /// The place (`x`, `y`) of the box of the banner the program last
    /// said, on the screen, for a test that points at it.
    pub(super) fn banner_at(&self, x: i32, y: i32) -> Result<(i32, i32), String> {
        let corner = self.banner.ok_or_else(|| format!("{} said no banner", self.program()))?;
        Ok((corner.0 as i32 + x, corner.1 as i32 + y))
    }

    /// Takes in one line of the program's.
    fn take(&mut self, line: &Said) -> Result<(), String> {
        match line {
            Said::Shows { screen, width, height, seed } => {
                let all = (0..*height).flat_map(|y| (0..*width).map(move |x| (x, y)));
                let pixels = all.map(|(x, y)| pattern::colour(*seed, x, y)).collect();
                self.screens.insert(screen.clone(), Expected::Picture(*width as usize, pixels));
            }
            Said::Fill { screen, width, height, colour } => {
                let pixels = vec![*colour; *width as usize * *height as usize];
                self.screens.insert(screen.clone(), Expected::Picture(*width as usize, pixels));
            }
            Said::Patch { screen, rect, seed } => {
                self.paint(screen, rect, |x, y| pattern::colour(*seed, rect.x + x, rect.y + y))?;
            }
            Said::Pointer { screen, rect, seed } => {
                self.paint(screen, rect, |x, y| pattern::colour(*seed, x, y))?;
            }
            Said::Frame { screen, rect, maximized, active, elevated, hot, title } => {
                let shape = if *maximized { Shape::Maximized } else { Shape::Normal };
                let hot = hot.map(|button| match button {
                    FrameButton::Minimize => Button::Minimize,
                    FrameButton::Maximize => Button::Maximize,
                    FrameButton::Close => Button::Close,
                });
                let lit = Lit::on(hot);
                let look = Look {
                    title,
                    active: *active,
                    elevated: *elevated,
                    developed: false,
                    edited: false,
                    opens: false,
                    acting: None,
                    lit,
                    pressed: None,
                    kept: false,
                    // The test's own program has no launcher.
                    icon: None,
                    tabs: None,
                };
                self.frame(screen, rect, shape, &look)?;
                self.windows.insert(title.clone(), (*rect, *maximized));
            }
            Said::Banner { screen, at, banner } => {
                self.banner(screen, *at, banner)?;
                self.banner = Some(*at);
            }
            Said::Look(look) => self.theme = theme_of(look)?,
            Said::Tip { screen, button, name } => self.tip(screen, button, name)?,
            Said::Dark { screen } => {
                self.screens.insert(screen.clone(), Expected::Dark);
            }
            Said::Step(_) | Said::Passed | Said::Failed(_) => {}
        }
        Ok(())
    }

    /// Takes in the program's lines of `log` from where the last call
    /// stopped up to `end`.
    fn read_to(&mut self, log: &str, end: usize) -> Result<(), String> {
        let new = log.get(self.read..end).unwrap_or_default();
        for line in new.lines().filter_map(Said::read) {
            self.take(&line)?;
        }
        self.read = end;
        Ok(())
    }

    /// From now on the desktop has the color filter `filter` on, or
    /// none: the screens are to show what the program says with every
    /// pixel changed as the filter changes it.
    pub(super) fn filtered(&mut self, filter: Option<Filter>) {
        self.filter = filter;
    }

    /// What the screen is to show where the program said `expected`:
    /// that, through the color filter that is on.
    fn through(&self, expected: &Expected) -> Expected {
        match (expected, &self.filter) {
            (Expected::Picture(width, pixels), Some(filter)) => {
                Expected::Picture(*width, pixels.iter().map(|pixel| filter.color(*pixel)).collect())
            }
            (Expected::Picture(width, pixels), None) => Expected::Picture(*width, pixels.clone()),
            (Expected::Dark, _) => Expected::Dark,
        }
    }

    /// Compares a picture of every screen the program has named with
    /// what it said of it, for as long as a frame may take to follow
    /// the log.
    pub(super) fn look(&self, vm: &mut Vm) -> Result<(), String> {
        for (name, expected) in &self.screens {
            let (head, expected) = (head_of(name)?, self.through(expected));
            let until = Instant::now() + PATIENCE;
            while let Some(why) = differs(&expected, &vm.screenshot_of(head)?) {
                if Instant::now() >= until {
                    let program = self.program();
                    return Err(format!("{name} does not show what {program} said: {why}"));
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        Ok(())
    }

    /// Waits until some screen shows something other than what the
    /// program said of it: a thing of the desktop's own lies over it,
    /// as a notification does that the program left unsaid.
    pub(super) fn covered(&self, vm: &mut Vm) -> Result<(), String> {
        let until = Instant::now() + PATIENCE;
        loop {
            for (name, expected) in &self.screens {
                let (head, expected) = (head_of(name)?, self.through(expected));
                if differs(&expected, &vm.screenshot_of(head)?).is_some() {
                    return Ok(());
                }
            }
            if Instant::now() >= until {
                let program = self.program();
                return Err(format!(
                    "the screens show only what {program} said, with nothing over it"
                ));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// Compares the picture of the screen `name` with what the program
    /// said of it as the magnifier shows it, `times` as large from the
    /// corner `shift` of the enlarged picture (ADR 0886): the pixel
    /// (x, y) of the screen shows the pixel ((x + `shift.0`) / `times`,
    /// (y + `shift.1`) / `times`) of what was said. That holds for a
    /// window's own pixels, which are enlarged as squares where the
    /// magnifier does not smooth, and for the ground. A frame is drawn
    /// anew for the larger size, so what shows a place nearer than
    /// [`FRAME_REACH`] to a window's own pixels is not compared.
    /// Returns how many pixels of the screen show a window's own.
    pub(super) fn look_enlarged(
        &self,
        vm: &mut Vm,
        name: &str,
        times: usize,
        shift: (usize, usize),
    ) -> Result<usize, String> {
        let Some(Expected::Picture(width, said)) = self.screens.get(name) else {
            return Err(format!("{} said no picture of {name}", self.program()));
        };
        let own: Vec<&Rect> = self.windows.values().map(|(rect, _)| rect).collect();
        let (width, height) = (*width, said.len() / (*width).max(1));
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let wanted: Vec<Enlarged> = places
            .map(|(x, y)| {
                let from = ((x + shift.0) / times, (y + shift.1) / times);
                let pixel = said.get(from.1 * width + from.0).filter(|_| from.0 < width);
                let pixel = pixel.map(|pixel| match &self.filter {
                    Some(filter) => filter.color(*pixel),
                    None => *pixel,
                });
                match pixel {
                    Some(pixel) if own.iter().any(|rect| reach(rect, from) == 0) => {
                        Enlarged::Own(pixel)
                    }
                    Some(pixel) if own.iter().all(|rect| reach(rect, from) > FRAME_REACH) => {
                        Enlarged::Ground(pixel)
                    }
                    _ => Enlarged::Frame,
                }
            })
            .collect();
        let head = head_of(name)?;
        let until = Instant::now() + PATIENCE;
        while let Some(why) = differs_enlarged(&wanted, width, &vm.screenshot_of(head)?) {
            if Instant::now() >= until {
                return Err(format!(
                    "{name} does not show what {} said {times} times as large from {shift:?}: \
                     {why}",
                    self.program()
                ));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(wanted.iter().filter(|wanted| matches!(wanted, Enlarged::Own(_))).count())
    }

    /// Waits until the program is at its step `name`, where it waits for
    /// a key, and takes in what it has said the screens show. The
    /// caller then looks at the screens, does what the step is for and
    /// presses a key ([`Watch::go_on`]).
    pub(super) fn arrive(&mut self, vm: &mut Vm, name: &str) -> Result<(), String> {
        let step = Said::Step(name.to_string()).said_by(self.start);
        if vm.expect_first(&[&step, &said::failure(self.start)])? != 0 {
            let from = vm.cursor;
            vm.expect("\n")?;
            let why = vm.log().get(from..vm.cursor).unwrap_or_default().trim_end().to_string();
            return Err(format!("{} failed before its step {name}{why}", self.program()));
        }
        self.read_to(&vm.log(), vm.cursor)
    }

    /// As [`Watch::arrive`], and compares the screens with what the
    /// program said of them ([`Watch::look`]).
    pub(super) fn step(&mut self, vm: &mut Vm, name: &str) -> Result<(), String> {
        self.arrive(vm, name)?;
        self.look(vm).map_err(|why| format!("at step {name}: {why}"))
    }

    /// Presses the key the program waits for at a step.
    pub(super) fn go_on(vm: &mut Vm) -> Result<(), String> {
        vm.press(&["spc"])
    }

    /// Goes through the steps `names`, one after another, with nothing
    /// for the host to do at them but look.
    pub(super) fn steps(&mut self, vm: &mut Vm, names: &[&str]) -> Result<(), String> {
        for name in names {
            self.step(vm, name)?;
            Watch::go_on(vm)?;
        }
        Ok(())
    }
}

/// Where Spark says how `display-test` ended.
const ENDED: &str = "(/system/tests/posix/display-test) exited with code ";

/// Where Spark says how the `window-test` that ran the desktop ended:
/// as the desktop did, which ends as the command it ran (desktop(1)),
/// the `window-test` in it.
const DESKTOP_ENDED: &str = "(/system/tests/posix/window-test) exited with code ";

/// Waits for `display-test` to end, and fails unless it passed.
pub(super) fn passed(vm: &mut Vm) -> Result<(), String> {
    ended_well(vm, ENDED, said::START)
}

/// Waits for the desktop that ran `window-test` to end, and fails unless
/// `window-test` passed.
pub(super) fn desktop_passed(vm: &mut Vm) -> Result<(), String> {
    ended_well(vm, DESKTOP_ENDED, said::WINDOW_START)
}

/// Waits until `window-test` says in the log how it went, and fails
/// unless it passed: for one a person started in a desktop of their
/// own, of whose end Spark says nothing.
pub(super) fn desktop_program_passed(vm: &mut Vm) -> Result<(), String> {
    let passed = Said::Passed.said_by(said::WINDOW_START);
    if vm.expect_first(&[&passed, &said::failure(said::WINDOW_START)])? != 0 {
        let from = vm.cursor;
        vm.expect("\n")?;
        let why = vm.log().get(from..vm.cursor).unwrap_or_default().trim_end().to_string();
        return Err(format!("window-test failed after its last step{why}"));
    }
    Ok(())
}

/// Waits for Spark's line `ended`, and fails unless the code on it is 0
/// and the program whose lines start with `start` said it passed, and
/// of no failure.
fn ended_well(vm: &mut Vm, ended: &str, start: &'static str) -> Result<(), String> {
    let code = super::program_line(vm, ended)?;
    let log = vm.log();
    let failure = said::failure(start);
    let failed: Vec<&str> =
        log.lines().filter(|line| line.contains(&failure)).map(str::trim).collect();
    let passed = Said::Passed.said_by(start);
    let passed = log.lines().any(|line| line.trim_end().ends_with(&passed));
    if !failed.is_empty() || !passed || code != "0x0" {
        let program = start.trim_end_matches(": ");
        return Err(format!("{program} did not pass ({code}): {}", failed.join("; ")));
    }
    Ok(())
}

/// The script of the two tests of a panic while a program has the
/// screens (`display-panic`, `display-panic-vga`): `display-test panic`
/// shows its pictures and asks for a panic, and the report is read from
/// the screen of the card the kernel's log is on, which is the
/// machine's first.
pub(super) fn panic_behind_a_program(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    let mut watch = Watch::default();
    watch.step(vm, "shown")?;
    Watch::go_on(vm)?;
    vm.expect("Crash dump: a test panic was asked for by process ")?;
    vm.expect("Radix panic on CPU ")?;
    vm.expect("dumps test: a panic asked for on purpose")?;
    vm.expect("Press a key to restart")?;
    vm.expect_screen(&[
        "RADIX KERNEL PANIC",
        "dumps test: a panic asked for on purpose",
        "Recent kernel log:",
        "Press a key to restart",
    ])?;
    // A key on the serial port restarts the machine, which ends QEMU.
    vm.send("\r")?;
    vm.expect_exit(QEMU_EXIT_RESET)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screenshot of `width` by `height` whose pixels `colour` gives.
    fn image(width: u32, height: u32, colour: impl Fn(u32, u32) -> [u8; 3]) -> Image {
        let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
        for y in 0..height {
            for x in 0..width {
                bytes.extend_from_slice(&colour(x, y));
            }
        }
        Image::parse_ppm(&bytes).unwrap()
    }

    /// A watch that has read `lines`.
    fn watched(lines: &[&str]) -> Result<Watch, String> {
        let said = |log: String, line: &&str| log + "[  1.0 cpu0] display-test: " + line + "\n";
        let log = lines.iter().fold(String::new(), said);
        let mut watch = Watch::default();
        watch.read_to(&log, log.len())?;
        Ok(watch)
    }

    #[test]
    fn a_screen_shows_what_the_lines_built_up() {
        let watch = watched(&[
            "shows virtio0/1 40x30 seed 3",
            "patch virtio0/1 10x5 at 20,10 seed 4",
            "pointer virtio0/1 4x4 at 1,2 seed 5",
            "step shown.",
        ])
        .unwrap();
        let drawn = |x: u32, y: u32| {
            if (1..5).contains(&x) && (2..6).contains(&y) {
                pattern::colour(5, x - 1, y - 2)
            } else if (20..30).contains(&x) && (10..15).contains(&y) {
                pattern::colour(4, x, y)
            } else {
                pattern::colour(3, x, y)
            }
        };
        let expected = &watch.screens["virtio0/1"];
        assert_eq!(differs(expected, &image(40, 30, drawn)), None);
        // One pixel off, a picture shown a pixel to the side, another
        // size: each is told.
        let off = |x, y| if (x, y) == (7, 9) { [1, 2, 3] } else { drawn(x, y) };
        let why = differs(expected, &image(40, 30, off)).unwrap();
        assert!(
            why.starts_with(
                "1 of its 1200 pixels are not as drawn, the first at (7, 9): [1, 2, 3]"
            ),
            "{why}"
        );
        let why = differs(expected, &image(40, 30, |x, y| drawn(x + 1, y))).unwrap();
        assert!(why.starts_with("1200 of its 1200 pixels"), "{why}");
        let why = differs(expected, &image(30, 40, drawn)).unwrap();
        assert_eq!(why, "it is 30x40, not 40x30");
    }

    #[test]
    fn a_frame_is_drawn_around_a_window_over_what_the_screen_showed() {
        let watch = watched(&[
            "fill virtio0/0 400x300 colour 12161e",
            "frame virtio0/0 200x100 at 100,80 normal active ordinary hot none title A window",
            "pointer virtio0/0 200x100 at 100,80 seed 5",
        ])
        .unwrap();
        let Expected::Picture(400, pixels) = &watch.screens["virtio0/0"] else {
            panic!("no picture of 400 across");
        };
        let at = |x: i32, y: i32| pixels[(y * 400 + x) as usize];
        // The window's own pixels, the title bar over them, the black
        // line around the frame's box and the desktop beyond it.
        assert_eq!(at(100, 80), pattern::colour(5, 0, 0));
        assert_eq!(at(299, 179), pattern::colour(5, 199, 99));
        let theme = Theme::basic();
        let bar = at(200, 80 - theme.bar + 2);
        assert_ne!(bar, [0x12, 0x16, 0x1e]);
        assert_eq!(at(200, 80 - theme.bar - 1), [0, 0, 0]);
        assert_eq!(at(200, 80 - theme.bar - 2), [0x12, 0x16, 0x1e]);
        // The shadow under the box is the desktop's colour, darker.
        let shadow = at(200, 180 + theme.border + 3);
        assert!(shadow != [0x12, 0x16, 0x1e] && shadow[2] < 0x1e && shadow[2] > 0, "{shadow:?}");
        // A frame at the screen's corner is cut by it.
        let cut = watched(&[
            "fill virtio0/0 400x300 colour 12161e",
            "frame virtio0/0 400x264 at 0,36 maximized inactive ordinary hot close title",
        ]);
        assert!(cut.is_ok(), "{cut:?}");
        let early =
            watched(&["frame virtio0/0 200x100 at 100,80 normal active ordinary hot none title A"]);
        assert!(early.unwrap_err().contains("before it showed a picture"));
        // An elevated program's frame is drawn in its own colours.
        let elevated = watched(&[
            "fill virtio0/0 400x300 colour 12161e",
            "frame virtio0/0 200x100 at 100,80 normal active elevated hot none title A window",
        ])
        .unwrap();
        let Expected::Picture(400, marked) = &elevated.screens["virtio0/0"] else {
            panic!("no picture of 400 across");
        };
        assert_ne!(marked[((80 - theme.bar + 2) * 400 + 200) as usize], bar);
    }

    #[test]
    fn a_banner_is_drawn_over_what_the_screen_showed() {
        let desktop = [0x12, 0x16, 0x1e];
        let shown = |banner: &str| {
            let watch = watched(&["fill virtio0/0 1024x768 colour 12161e", banner]).unwrap();
            let Some(Expected::Picture(1024, pixels)) = watch.screens.get("virtio0/0") else {
                panic!("no picture of 1024 across");
            };
            pixels.clone()
        };
        let theme = Theme::basic();
        let sizes = &theme.banner;
        let (left, top) = (1024 - sizes.margin - sizes.width, sizes.margin);
        let notification = shown(&format!(
            "banner virtio0/0 at {left},{top} notification from backup title Done body 3 disks."
        ));
        let at = |pixels: &[[u8; 3]], x: i32, y: i32| pixels[(y * 1024 + x) as usize];
        // The black line outside the box, the box, the desktop beside
        // it, and the shadow under it.
        let middle = left + sizes.width / 2;
        assert_eq!(at(&notification, middle, top - 1), [0, 0, 0]);
        assert_eq!(at(&notification, middle, top - 2), desktop);
        assert_ne!(at(&notification, middle, top + 3), desktop);
        assert_eq!(at(&notification, left - 2, top + 20), desktop);
        let body = [Run::Words("3 disks.")];
        let said = Banner { kind: Kind::Notification, from: "backup", title: "Done", body: &body };
        let rows = banner::place(&theme, &Fixed::new(), &said).size.1;
        let under = at(&notification, middle, top + rows + sizes.shadow_rows - 1);
        assert!(under != desktop && under[2] < 0x1e, "{under:?}");
        // The notice that a password is asked for is in colours of its
        // own, and each banner is its own picture.
        let password = shown(&format!("banner virtio0/0 at {left},{top} password"));
        let question = shown(&format!("banner virtio0/0 at {left},{top} question"));
        let critical = shown(&format!(
            "banner virtio0/0 at {left},{top} critical from backup title Done body 3 disks."
        ));
        assert_ne!(at(&password, middle, top + 3), at(&notification, middle, top + 3));
        assert!(password != question && notification != critical);
        // A banner at the screen's corner is cut by it, and one on a
        // screen that shows no picture is refused.
        let cut = watched(&[
            "fill virtio0/0 400x300 colour 12161e",
            "banner virtio0/0 at 300,0 password",
        ]);
        assert!(cut.is_ok(), "{cut:?}");
        let early = watched(&["banner virtio0/0 at 14,14 password"]);
        assert!(early.unwrap_err().contains("before it showed a picture"));
    }

    #[test]
    fn frames_and_tips_are_drawn_in_the_look_the_program_said() {
        let shown = |lines: &[&str]| {
            let watch = watched(lines).unwrap();
            let Some(Expected::Picture(400, pixels)) = watch.screens.get("virtio0/0") else {
                panic!("no picture of 400 across");
            };
            pixels.clone()
        };
        let frame = "frame virtio0/0 200x100 at 100,80 normal active ordinary hot close title A";
        let tip = "tip virtio0/0 56x22 at 250,51 name Close";
        let look = "look dukovo light colour duke intensity 85 frame basic";
        let (dark, light) =
            ("fill virtio0/0 400x300 colour 12161e", "fill virtio0/0 400x300 colour c3cedb");
        let plain = shown(&[dark, frame]);
        let named = shown(&[dark, frame, tip]);
        let duke = shown(&[look, light, frame, tip]);
        let at = |pixels: &[[u8; 3]], x: i32, y: i32| pixels[(y * 400 + x) as usize];
        // The tip is under the middle of its button, six rows under
        // it: the black line outside its box and the line inside it,
        // with what the screen showed between the button and the box.
        let theme = Theme::basic();
        let (width, _) = tip::size(&theme, &Fixed::new(), "Close");
        let (middle, top) = (250 + 56 / 2, 51 + 22 + theme.tip.below);
        let line = [0x3a, 0x56, 0x77];
        assert_eq!(at(&named, middle, top), [0, 0, 0]);
        assert_eq!(at(&named, middle, top + 1), line);
        assert_ne!(at(&plain, middle, top + 1), line);
        assert_eq!(at(&named, middle, top - 1), at(&plain, middle, top - 1));
        assert_ne!(
            at(&named, middle - width / 2, top + 4),
            at(&plain, middle - width / 2, top + 4)
        );
        assert_eq!(
            at(&named, middle - width / 2 - 2, top + 4),
            at(&plain, middle - width / 2 - 2, top + 4)
        );
        // In the light scheme in another colour the bar is another's,
        // and so is the tip.
        let bar = (200, 80 - theme.bar + 2);
        assert_ne!(at(&duke, bar.0, bar.1), at(&named, bar.0, bar.1));
        assert_ne!(at(&duke, middle, top + 1), line);
        // The program's own theme is its file laid over the built-in
        // one, and a theme the test does not know is refused.
        let plum =
            watched(&["look plum light colour plum intensity designed frame basic"]).unwrap();
        let designed = Source::built_in();
        assert_eq!(plum.theme.ground, window_frame::Colour::rgb(0xe6_dce6));
        let light = designed.chosen(Scheme::Light, None, None);
        assert_ne!(plum.theme.active.fill, designed.theme(light).active.fill);
        let designed = "look dukovo dark colour designed intensity designed frame";
        let back = watched(&[look, &format!("{designed} basic")]).unwrap();
        assert_eq!(back.theme, theme);
        // On glass the frame lets the desktop's colour show, its
        // shadow lies all around it, and so does the tip's.
        let glass = format!("{designed} glass");
        let glazed = shown(&[&glass, dark, frame, tip]);
        assert_ne!(at(&glazed, bar.0, bar.1), at(&named, bar.0, bar.1));
        let above = (200, 80 - theme.bar - 4);
        assert_eq!(at(&named, above.0, above.1), [0x12, 0x16, 0x1e]);
        assert_ne!(at(&glazed, above.0, above.1), [0x12, 0x16, 0x1e]);
        let beside = (middle - width / 2 - 3, top + 8);
        assert_eq!(at(&named, beside.0, beside.1), at(&plain, beside.0, beside.1));
        assert_ne!(
            at(&glazed, beside.0, beside.1),
            at(&shown(&[&glass, dark, frame]), beside.0, beside.1)
        );
        let unknown = watched(&["look dusk dark colour designed intensity designed frame basic"]);
        assert!(unknown.unwrap_err().contains("no theme named dusk"));
        let early = watched(&[tip]);
        assert!(early.unwrap_err().contains("before it showed a picture"));
    }

    #[test]
    fn a_dark_screen_may_have_a_few_words_on_it() {
        let watch = watched(&["shows firmware0/0 40x30 seed 3", "dark firmware0/0"]).unwrap();
        let expected = &watch.screens["firmware0/0"];
        assert_eq!(*expected, Expected::Dark);
        assert_eq!(
            differs(expected, &image(64, 48, |x, y| [u8::from(y == 3 && x < 30) * 255; 3])),
            None
        );
        let why = differs(expected, &image(40, 30, |x, y| pattern::colour(3, x, y))).unwrap();
        assert!(why.ends_with("pixels are lit of a screen that shows nothing"), "{why}");
    }

    #[test]
    fn lines_that_cannot_be_are_refused_and_the_log_is_read_once() {
        let outside =
            watched(&["shows virtio0/0 40x30 seed 3", "patch virtio0/0 10x5 at 35,10 seed 4"]);
        assert!(outside.unwrap_err().contains("outside its picture"));
        let early = watched(&["patch virtio0/0 10x5 at 0,0 seed 4"]);
        assert!(early.unwrap_err().contains("before it showed a picture"));
        // A line read once is not read again: the second read starts
        // after it, where a line says the screen is dark.
        let log = "display-test: shows virtio0/0 4x4 seed 1\ndisplay-test: dark virtio0/0\n";
        let mut watch = Watch::default();
        let first = log.find("display-test: dark").unwrap();
        watch.read_to(log, first).unwrap();
        assert!(matches!(watch.screens["virtio0/0"], Expected::Picture(4, _)));
        watch.read_to(log, log.len()).unwrap();
        assert_eq!(watch.screens["virtio0/0"], Expected::Dark);
    }

    /// The host draws the desktop's words as windowd does only with
    /// the same versions of what finds, shapes and draws the glyphs:
    /// the tool's lock file and the programs' pin the same ones.
    /// Versions the programs pin for DukUI alone, which draws no word the
    /// host tool compares: dukui-render's glyph cache reads outlines with a
    /// skrifa of its own, the host tool links the same read-fonts for the
    /// font index (`font-index`), Parley shapes DukUI's text with a harfrust
    /// of its own, and krilla cuts fonts down for a PDF with a skrifa of its
    /// own.
    const DUKUI_ONLY: &[(&str, &str)] = &[
        ("skrifa", "0.50.0"),
        ("read-fonts", "0.47.0"),
        ("harfrust", "0.16.2"),
        ("skrifa", "0.42.1"),
        ("read-fonts", "0.39.2"),
    ];

    #[test]
    fn the_host_and_the_desktop_draw_words_with_the_same_crates() {
        let versions = |lock: &str, name: &str| -> Vec<String> {
            let named = format!("name = \"{name}\"\nversion = \"");
            let found = lock.match_indices(&named).map(|(at, _)| {
                let rest = &lock[at + named.len()..];
                rest[..rest.find('"').unwrap()].to_string()
            });
            found.collect()
        };
        let host = include_str!("../../../../Cargo.lock");
        let desktop = include_str!("../../../../userspace/programs/Cargo.lock");
        for name in [
            "cosmic-text",
            "fontdb",
            "ttf-parser",
            "harfrust",
            "swash",
            "zeno",
            "skrifa",
            "read-fonts",
            "font-types",
            "core_maths",
            "libm",
            "unicode-bidi",
            "unicode-linebreak",
            "unicode-script",
            "unicode-segmentation",
        ] {
            let mut pinned = versions(host, name);
            pinned.retain(|version| !DUKUI_ONLY.contains(&(name, version.as_str())));
            assert!(!pinned.is_empty(), "{name} is not in the tool's lock file");
            let mut drawing = versions(desktop, name);
            drawing.retain(|version| !DUKUI_ONLY.contains(&(name, version.as_str())));
            assert_eq!(pinned, drawing, "{name}");
        }
    }

    #[test]
    fn a_screens_name_says_which_head_it_is() {
        assert_eq!(head_of("firmware0/0"), Ok(None));
        assert_eq!(head_of("virtio0/2"), Ok(Some(2)));
        assert!(head_of("virtio1/0").is_err());
        assert!(head_of("firmware0").is_err());
        let view = view_argument(SCREEN_VIEW[2], Path::new("/tmp/t"), "display-virtio");
        assert_eq!(
            view.as_deref(),
            Some("unix:/tmp/t/display-virtio.screen2,display=gpu0,head=2,id=view2")
        );
        assert_eq!(view_argument("-vnc", Path::new("/tmp/t"), "display-virtio"), None);
    }
}
