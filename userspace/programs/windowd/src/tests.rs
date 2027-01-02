// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop whole: a Wayland program ([`window_test`]) on one end,
//! the kernel's own display layer on the other ([`rig`]), and the
//! desktop told of each thing as `main` tells it.

mod across;
mod acting;
mod activation;
mod after_stop;
mod again;
mod any;
mod appearance;
mod area;
mod asked_picture;
mod buttons;
mod capture;
mod checked;
mod cleared;
mod clipboard;
mod consent;
mod covered;
mod desks;
mod desktopd;
mod dialogs;
mod direct;
mod drag_edge;
mod dragged;
mod drawn;
mod dukui;
mod dukui_panels;
mod dukui_tabs;
mod eyedropper;
mod feedback;
mod find_window;
mod for_client;
mod foreign;
mod full;
mod given;
mod glass;
mod held;
mod hinted;
#[cfg(feature = "test-input")]
mod input_method;
mod inputd;
mod kept;
mod laid;
mod layouts;
mod leave_out;
mod levels;
mod locked;
mod managed;
mod moving;
mod notices;
mod numbers;
mod offers;
mod outlines;
mod paced;
mod pads;
mod panels;
mod panes;
mod permissions;
mod picking;
mod pointers;
mod power;
mod presses;
mod primary;
mod reader;
mod requests;
mod rig;
mod screen_pictures;
mod screens;
mod screens_trial;
mod seeing;
mod session;
mod shared;
mod shell_copies;
mod shell_icons;
mod shell_keys;
mod shell_launch;
mod shell_windows;
mod shortcuts;
mod shot_bar;
mod shot_taken;
mod side_by_side;
mod signed_in;
mod signs;
mod slides;
mod snap;
mod stuck;
mod suspended;
mod tab_bar;
mod tabs;
mod taskbar;
mod terminal_pane;
#[cfg(feature = "test-input")]
mod test_input;
// The test driver is used only by the tests of the test input, which a
// windowd without the feature has none of.
#[cfg(not(feature = "test-input"))]
use dukui_driver as _;
mod text_input;
mod together;
mod typed;
mod typing;
mod who;
mod window_menu;
mod zoomed;

use std::cell::RefCell;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::Duration;

use display_pattern::pattern;
use input::abi::{
    BTN_LEFT, KEY_A, KEY_DELETE, KEY_F2, KEY_KPDOT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT,
    KEY_RIGHTALT, KEY_RIGHTCTRL,
};
use sysapi::poll::{PollFd, poll};
use window_frame::letters::Fixed;
use window_frame::panel::Entry;
use window_frame::{Bar, Canvas, Layout, Lit, Look, Rect, Shape, Theme};
use window_test::{Client, Heard};

use crate::clients::{Kind, Serves, Who};
use crate::desktop::Desktop;
use crate::keys::Chord;
use crate::panel::menu_width;
use crate::screens::BACKGROUND;
use crate::settings::{Looks, Settings};
use rig::{FakeCard, FakeKernel, Showed, Wire};

/// The number of the account the tests' desktops are of.
const PERSON: u32 = 1000;

/// How long a program waits for the desktop before a test fails.
const PATIENCE: Duration = Duration::from_secs(20);

/// The most that passes on the tests' clock in a turn of windowd's loop.
const TURN_NS: u64 = 2_000_000;

/// What a test asks a program to do, in the program's thread.
type Job = Box<dyn FnOnce(&mut Client) + Send>;

/// A program: a thread with a connection to the desktop.
struct Program {
    /// Shared with nobody for longer than a call: the thread ends once the
    /// program is dropped.
    jobs: Rc<Sender<Job>>,
    thread: JoinHandle<()>,
}

impl Program {
    /// A program in a thread of its own, on its end `theirs` of a
    /// connection the desktop took in.
    fn on(theirs: UnixStream) -> Program {
        let (jobs, todo) = mpsc::channel::<Job>();
        let thread = std::thread::spawn(move || {
            let mut client = Client::on(theirs).expect("the program could not start");
            for job in todo {
                job(&mut client);
            }
        });
        Program { jobs: Rc::new(jobs), thread }
    }

    /// Ends the program and has `world` settle without it. One that is
    /// only dropped closes its connection some time after.
    fn ends(self, world: &mut World) {
        drop(self.jobs);
        // One that failed has said so.
        let _ = self.thread.join();
        world.settle();
    }
}

/// A desktop on a stand-in kernel.
struct World {
    desktop: Desktop<Wire>,
    kernel: Rc<RefCell<FakeKernel>>,
    card: Rc<FakeCard>,
    /// The programs that did something here, for [`World::all_pong`].
    asked: Vec<Weak<Sender<Job>>>,
}

impl Drop for World {
    /// Lets the programs go before the desktop. windowd's process ends with
    /// its desktop; the tests' goes on, and what Smithay holds for a window
    /// that is still there, such as the file of its pixels, would stay open
    /// to its end.
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let waited_on = self.desktop.waited_on();
        let connections = waited_on.filter_map(|fd| fd.try_clone_to_owned().ok());
        let connections: Vec<UnixStream> = connections.map(UnixStream::from).collect();
        for connection in &connections {
            // One whose program is gone already has nothing to end.
            let _ = connection.shutdown(Shutdown::Both);
        }
        self.desktop.programs_wrote(0..connections.len());
    }
}

/// How wide the menu of `entries` is as built.
fn wide(entries: &[Entry<'_>]) -> i32 {
    menu_width(&Theme::basic(), &Fixed::new(), entries)
}

impl World {
    /// A desktop on a card with `screens`, as [`rig::lent`] takes them.
    fn new(screens: &[Option<(u32, u32)>], shared: bool) -> World {
        let (holder, card) = rig::lent(screens, shared);
        let kernel = holder.file().0.clone();
        let desktop = Desktop::new(holder, "us").unwrap();
        let mut world = World { desktop, kernel, card, asked: Vec::new() };
        // Nothing fades on the tests' desktop, as a person may have it
        // (windowd.json(5), `look.motion`): a frame shows what it is to
        // at once. The fade has a test of its own.
        world.motion(false);
        world.settle();
        world
    }

    /// A desktop on one screen of 1024 by 768.
    fn one_screen() -> World {
        World::new(&[Some((1024, 768))], false)
    }

    fn now(&self) -> u64 {
        self.kernel.borrow().now
    }

    /// Has what changes on the desktop fade on its way, or not.
    fn motion(&mut self, full: bool) {
        let look = Looks { still: !full, ..Looks::default() };
        self.desktop.set(&Settings { look, ..Settings::default() }).unwrap();
    }

    /// Tells the desktop each event the layer has for it.
    fn hear_layer(&mut self) {
        loop {
            let event = self.kernel.borrow_mut().event();
            let Some(event) = event else { break };
            self.desktop.layer_said(&event).unwrap();
        }
    }

    /// One turn of windowd's loop: the programs that wrote are heard,
    /// the layer's events are, the frames that are due are drawn, and
    /// [`TURN_NS`] passes, or less if something is due before, which
    /// windowd wakes for: a frame that draws quickly is due less than that
    /// before the last moment for it, and would miss its beat.
    fn turn(&mut self) {
        let wrote: Vec<usize> = {
            let waited_on = self.desktop.waited_on();
            let mut fds: Vec<PollFd<'_>> =
                waited_on.map(|fd| PollFd::new(fd, libc::POLLIN)).collect();
            poll(&mut fds, Some(Duration::from_millis(1))).unwrap();
            let wrote = fds.iter().enumerate().filter(|(_, fd)| fd.revents() != 0);
            wrote.map(|(at, _)| at).collect()
        };
        self.desktop.programs_wrote(wrote);
        self.hear_layer();
        let now = self.now();
        if self.desktop.due(now).is_some_and(|due| due <= now) {
            self.desktop.draw(now).unwrap();
        }
        let left = self.desktop.due(now).and_then(|due| due.checked_sub(now));
        let passes = left.filter(|left| *left > 0).unwrap_or(TURN_NS).min(TURN_NS);
        self.kernel.borrow_mut().pass(passes);
        self.hear_layer();
    }

    /// Turns until nothing has been drawn for two beats.
    fn settle(&mut self) {
        let mut quiet = 0;
        while quiet < 20 {
            let before = self.card.showed.borrow().len();
            self.turn();
            quiet = if self.card.showed.borrow().len() == before { quiet + 1 } else { 0 };
        }
    }

    /// Starts a program of the person's own.
    fn program(&mut self) -> Program {
        self.program_as(Kind::Own)
    }

    /// Starts a program that is `kind` to the desktop. On the build
    /// machine no kernel says who a program is, so the test does.
    fn program_as(&mut self, kind: Kind) -> Program {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let user = if kind.elevated() { 0 } else { PERSON };
        self.desktop.take_in(ours, Who { user, process: 0, kind }).unwrap();
        Program::on(theirs)
    }

    /// Starts the desktop's screen reader, as windowd takes in the one
    /// it started itself (ADR 0881). It is a program like the others,
    /// which is offered the reader's protocol.
    fn reader(&mut self) -> Program {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let who = Who { user: PERSON, process: 0, kind: Kind::Own };
        self.desktop.take_in_started(ours, who, Serves::Reader).unwrap();
        Program::on(theirs)
    }

    /// Has `program` do `job`, and runs the desktop until it has.
    fn ask<T: Send + 'static>(
        &mut self,
        program: &Program,
        job: impl FnOnce(&mut Client) -> T + Send + 'static,
    ) -> T {
        let jobs = Rc::downgrade(&program.jobs);
        if !self.asked.iter().any(|asked| asked.ptr_eq(&jobs)) {
            self.asked.push(jobs);
        }
        self.has_done(&program.jobs, job).expect("the program ended")
    }

    /// Runs the desktop until the program that `jobs` goes to has done
    /// `job`. Returns what it made, or nothing if the program ended.
    fn has_done<T: Send + 'static>(
        &mut self,
        jobs: &Sender<Job>,
        job: impl FnOnce(&mut Client) -> T + Send + 'static,
    ) -> Option<T> {
        let (answer, answered) = mpsc::channel();
        let job = move |client: &mut Client| {
            // The test that asked may have failed meanwhile.
            let _ = answer.send(job(client));
        };
        jobs.send(Box::new(job)).ok()?;
        loop {
            match answered.try_recv() {
                Ok(answer) => return Some(answer),
                Err(TryRecvError::Empty) => self.turn(),
                Err(TryRecvError::Disconnected) => return None,
            }
        }
    }

    /// Has `program` answer what windowd asked it: whether it is there. A
    /// test's program hears nothing while it has no job.
    fn pongs(&mut self, program: &Program) {
        self.ask(program, |client| client.caught_up().unwrap());
        self.settle();
    }

    /// Has every program that did something here and has not ended answer, as
    /// programs do by themselves: for a test that lets seconds pass, or sees
    /// that the desktop waits for nothing.
    fn all_pong(&mut self) {
        self.asked.retain(|jobs| jobs.strong_count() > 0);
        for jobs in self.asked.clone() {
            // One whose connection the desktop ended has nothing to answer.
            jobs.upgrade().and_then(|jobs| self.has_done(&jobs, |client| client.caught_up().ok()));
        }
        self.settle();
    }

    /// Has `program` show its window of `size` with the pattern of
    /// `seed`, and waits until it was told of the frame that shows it.
    fn show(&mut self, program: &Program, size: (u32, u32), seed: u32) {
        self.ask(program, move |client| {
            client.show(size, seed).unwrap();
            let frame = |heard: &Heard| matches!(heard, Heard::Frame(_)).then_some(());
            client.wait(PATIENCE, frame).unwrap();
        });
    }

    /// What `program` heard of the things `wanted` takes, up to the
    /// first that `last` takes.
    fn heard(
        &mut self,
        program: &Program,
        last: impl Fn(&Heard) -> bool + Send + 'static,
    ) -> Vec<Heard> {
        self.ask(program, move |client| {
            let mut heard = Vec::new();
            loop {
                heard.push(client.heard(PATIENCE).unwrap());
                if heard.last().is_some_and(&last) {
                    return heard;
                }
            }
        })
    }

    /// What the screen at place `screen` shows: its width, and its
    /// pixels as FORMAT_XRGB8888 rows with nothing between them. They
    /// are the frame windowd drew last, or a program's own, read from
    /// the program's file, while the screen shows those.
    fn shows(&mut self, screen: usize) -> (u32, Vec<u8>) {
        let (Some(picture), _) = self.desktop.straight(screen) else {
            return self.desktop.shows(screen);
        };
        let brought = self.card.brought.borrow();
        let shown = brought.iter().rev().find(|brought| brought.picture == picture);
        let shown = shown.expect("a picture the card was not asked for");
        (shown.source.size.0, shown.pixels())
    }

    /// The colour the first screen shows at (`x`, `y`): red, green and
    /// blue.
    fn colour(&mut self, x: u32, y: u32) -> [u8; 3] {
        let (width, pixels) = self.shows(0);
        let at = ((y * width + x) * 4) as usize;
        [pixels[at + 2], pixels[at + 1], pixels[at]]
    }

    /// Fails unless the first screen shows `drawn`, as
    /// [`World::shows_drawn_on`] has it.
    fn shows_drawn(
        &mut self,
        drawn: (Rect, &[u8]),
        corner: (i32, i32),
        left_out: &[Rect],
        on_desktop: bool,
    ) {
        self.shows_drawn_on(0, drawn, corner, left_out, on_desktop);
    }

    /// Fails unless the screen at place `screen` shows `drawn`, the
    /// pixels of `rect` as [`window_frame`] draws them, with the place
    /// (0, 0) of `rect`'s plane at the screen's pixel `corner`. A
    /// pixel in one of `left_out` is not looked at, nor one that is
    /// off the screen. One that covers a part or nothing shows over
    /// the desktop's own colour if `on_desktop`, and is not looked at
    /// otherwise.
    fn shows_drawn_on(
        &mut self,
        screen: usize,
        (rect, drawn): (Rect, &[u8]),
        corner: (i32, i32),
        left_out: &[Rect],
        on_desktop: bool,
    ) {
        let (width, shows) = self.shows(screen);
        let (across, down) = (width as i32, (shows.len() / 4) as i32 / width as i32);
        let (pixels, _) = drawn.as_chunks::<4>();
        for (index, [blue, green, red, cover]) in pixels.iter().enumerate() {
            let (x, y) = (rect.x + index as i32 % rect.w, rect.y + index as i32 / rect.w);
            let whole = *cover == 255;
            if left_out.iter().any(|left_out| left_out.contains(x, y)) || !(whole || on_desktop) {
                continue;
            }
            let (column, row) = (corner.0 + x, corner.1 + y);
            if !(0..across).contains(&column) || !(0..down).contains(&row) {
                continue;
            }
            let at = ((row * across + column) * 4) as usize;
            let shows = [shows[at + 2], shows[at + 1], shows[at]];
            let expected = window_frame::shown_over([*blue, *green, *red, *cover], BACKGROUND);
            assert_eq!(shows, expected, "({x}, {y})");
        }
    }

    /// Fails unless the first screen shows the frame of `layout`, with
    /// the corner of its box at `corner`, as [`window_frame`] draws it
    /// for `look`, with the desktop's own colour behind it. Where the
    /// window's own pixels show is not looked at.
    fn shows_frame(&mut self, layout: &Layout, corner: (i32, i32), look: &Look<'_>) {
        let bounds = layout.bounds();
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        let canvas = &mut Canvas::over(bounds, &mut drawn);
        window_frame::draw::frame(&Theme::basic(), &Fixed::new(), layout, look, canvas);
        let own = [layout.content, layout.region.unwrap_or_default()];
        self.shows_drawn((bounds, &drawn), corner, &own, true);
    }

    /// Fails unless the first screen shows, in the region of the shared
    /// title bar of `layout`, the bar itself as [`window_frame`]
    /// draws it for `look`: what lies under a program's pixels there.
    /// The corner of the frame's box is at `corner`.
    fn shows_bar_in_region(&mut self, layout: &Layout, corner: (i32, i32), look: &Look<'_>) {
        let bounds = layout.bounds();
        let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
        window_frame::draw::under_region(
            &Theme::basic(),
            layout,
            look,
            &mut Canvas::over(bounds, &mut drawn),
        );
        assert!(layout.region.is_some(), "the layout has no region");
        self.shows_drawn((bounds, &drawn), corner, &[], false);
    }

    /// Fails unless the first screen shows the pattern of `seed`, as a
    /// window draws it from the corner of its surface, in every pixel
    /// `layout` has for the window's own: the content, and the region
    /// of a shared title bar. The corner of the frame's box is at
    /// `corner`.
    fn shows_own(&mut self, layout: &Layout, corner: (i32, i32), seed: u32) {
        let (width, shows) = self.shows(0);
        for part in [Some(layout.content), layout.region].into_iter().flatten() {
            for (x, y) in
                (part.y..part.bottom()).flat_map(|y| (part.x..part.right()).map(move |x| (x, y)))
            {
                let at = (((corner.1 + y) as u32 * width + (corner.0 + x) as u32) * 4) as usize;
                let own = ((x - layout.surface.x) as u32, (y - layout.surface.y) as u32);
                let shows = [shows[at + 2], shows[at + 1], shows[at]];
                assert_eq!(shows, pattern::colour(seed, own.0, own.1), "({x}, {y})");
            }
        }
    }

    /// Fails unless the first screen shows the panel of `entries`,
    /// `width` wide with the entry `chosen` chosen, with its corner at
    /// `corner`.
    fn shows_panel(
        &mut self,
        width: i32,
        entries: &[Entry<'_>],
        chosen: Option<usize>,
        corner: (i32, i32),
    ) {
        let theme = Theme::basic();
        let (width, height) = window_frame::panel::place(&theme, width, entries).size;
        let all = Rect::new(0, 0, width, height);
        let mut drawn = vec![0; Canvas::bytes_of(&all)];
        let canvas = &mut Canvas::over(all, &mut drawn);
        window_frame::panel::draw(&theme, &Fixed::new(), width, entries, chosen, canvas);
        self.shows_drawn((all, &drawn), corner, &[], false);
    }

    /// Fails unless the first screen shows the menu of `entries`, as
    /// [`World::shows_panel`] does.
    fn shows_menu(&mut self, entries: &[Entry<'_>], chosen: Option<usize>, corner: (i32, i32)) {
        self.shows_panel(wide(entries), entries, chosen, corner);
    }

    /// Moves the pointer to the middle of the pixel (`x`, `y`) of the
    /// first screen.
    fn point(&mut self, x: i32, y: i32) {
        let now = self.now();
        let (x, y) = ((f64::from(x) + 0.5) / 1023.0, (f64::from(y) + 0.5) / 767.0);
        self.desktop.pointed(now, Some(x), Some(y));
    }

    /// Presses or lets go of the pointer's button of `code`.
    fn button(&mut self, code: u16, pressed: bool) {
        let now = self.now();
        self.desktop.button(now, code, pressed);
    }

    /// Clicks the left button with the pointer at (`x`, `y`).
    fn click(&mut self, x: i32, y: i32) {
        self.point(x, y);
        self.button(BTN_LEFT, true);
        self.button(BTN_LEFT, false);
    }

    /// Presses or lets go of the key of `code`.
    fn key(&mut self, code: u16, pressed: bool) {
        let now = self.now();
        self.desktop.key(now, code, pressed);
    }

    /// Has `program` wait until the desktop asks for its window to be
    /// of another size or shape, draw it so with the pattern of `seed`,
    /// and wait for the frame that shows it. A side the desktop leaves
    /// to the program is `own`'s. Returns the size drawn, and whether
    /// the window is maximized.
    fn follow(&mut self, program: &Program, own: (u32, u32), seed: u32) -> ((u32, u32), bool) {
        self.ask(program, move |client| {
            let asked = |heard: &Heard| match heard {
                Heard::Size { width, height, maximized } => Some((*width, *height, *maximized)),
                _ => None,
            };
            let (width, height, maximized) = client.wait(PATIENCE, asked).unwrap();
            let side = |asked: i32, own: u32| if asked > 0 { asked as u32 } else { own };
            let size = (side(width, own.0), side(height, own.1));
            client.show(size, seed).unwrap();
            let frame = |heard: &Heard| matches!(heard, Heard::Frame(_)).then_some(());
            client.wait(PATIENCE, frame).unwrap();
            (size, maximized)
        })
    }

    /// Everything `program` was told and no test has asked about, once
    /// it has all the desktop sent it. Its window must be one that
    /// shows.
    fn told(&mut self, program: &Program) -> Vec<Heard> {
        self.ask(program, |client| client.ask_frame().unwrap());
        let mut heard = self.heard(program, |heard| matches!(heard, Heard::Frame(_)));
        heard.pop();
        heard
    }

    /// What the card was asked to show since `from` things before.
    fn showed_since(&self, from: usize) -> Vec<Showed> {
        self.card.showed.borrow()[from..].to_vec()
    }

    fn showed(&self) -> usize {
        self.card.showed.borrow().len()
    }

    /// Presses and lets go of the key of `code`.
    fn tap(&mut self, code: u16) {
        self.key(code, true);
        self.key(code, false);
    }

    /// Presses the key of `code` with the key of `held` down.
    fn chord(&mut self, held: u16, code: u16) {
        self.key(held, true);
        self.tap(code);
        self.key(held, false);
    }
}

/// The frame of a window whose own pixels are `size`, which is neither
/// maximized nor shares its title bar, and where the corner of its box
/// is when it first shows on a screen of 1024 by 768: in the middle.
fn framed((width, height): (u32, u32)) -> (Layout, (i32, i32)) {
    let size = (width as i32, height as i32);
    let layout = Layout::of(&Theme::basic(), size, Shape::Normal, Bar::Full, None);
    (layout, ((1024 - layout.frame.w) / 2, (768 - layout.frame.h) / 2))
}

/// Where the own pixels of a window of `size` first show on a screen of
/// 1024 by 768.
fn middle(size: (u32, u32)) -> (u32, u32) {
    let (layout, (left, top)) = framed(size);
    ((left + layout.surface.x) as u32, (top + layout.surface.y) as u32)
}

/// The look of the test program's window with nothing of it under the
/// pointer.
fn look(active: bool) -> Look<'static> {
    Look {
        title: "window-test",
        acting: None,
        active,
        icon: None,
        elevated: false,
        developed: false,
        edited: false,
        opens: false,
        kept: false,
        lit: Lit::NONE,
        pressed: None,
        tabs: None,
    }
}

#[test]
fn a_program_s_window_shows_in_the_middle_of_the_screen_pixel_for_pixel() {
    let mut world = World::one_screen();
    assert_eq!(world.colour(0, 0), BACKGROUND);
    // The middle of an empty desktop has its help line, which a window
    // takes away.
    assert_eq!(world.colour(512, 200), BACKGROUND);
    let program = world.program();
    world.show(&program, (320, 200), 7);
    let (left, top) = middle((320, 200));
    for (x, y) in [(0, 0), (319, 0), (0, 199), (319, 199), (160, 100)] {
        assert_eq!(world.colour(left + x, top + y), pattern::colour(7, x, y), "({x}, {y})");
    }
    // Around them is the window's frame, and around that the desktop.
    let (layout, corner) = framed((320, 200));
    world.shows_frame(&layout, corner, &look(true));
    let around = layout.bounds().moved(corner.0, corner.1).grown(1);
    for (x, y) in [
        (around.x, around.y),
        (around.right() - 1, around.y),
        (around.x, around.bottom() - 1),
        (around.right() - 1, around.bottom() - 1),
        (around.x + 160, around.y),
        (around.x + 160, around.bottom() - 1),
    ] {
        assert_eq!(world.colour(x as u32, y as u32), BACKGROUND, "({x}, {y})");
    }
    let told = world.ask(&program, |client| {
        (client.screens(), client.layout_bytes(), client.repeat(), client.has(), client.active())
    });
    let (screens, layout_bytes, repeat, has, active) = told;
    assert_eq!(screens.len(), 1);
    let screen = &screens[0];
    assert_eq!((screen.name.as_str(), screen.width, screen.height), ("virtio0/0", 1024, 768));
    assert!(layout_bytes.is_some_and(|bytes| bytes > 1000), "{layout_bytes:?}");
    assert_eq!(repeat, Some((250, 30)));
    assert_eq!(has, (true, true));
    assert!(active);
}

#[test]
fn a_frame_drawn_before_the_one_before_it_showed_takes_its_place() {
    let (holder, card) = rig::lent(&[Some((1024, 768))], false);
    let kernel = holder.file().0.clone();
    let desktop = Desktop::new(holder, "us").unwrap();
    let mut world = World { desktop, kernel, card, asked: Vec::new() };
    // The first frame is drawn before the layer's word that the desktop
    // is in front is read, as when both wait at the desktop's start. The
    // word has every screen drawn anew, before the first frame's beat.
    let now = world.now();
    world.desktop.draw(now).unwrap();
    world.hear_layer();
    assert_eq!(world.desktop.due(now), Some(now));
    world.desktop.draw(now).unwrap();
    assert!(world.desktop.front());
    world.settle();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(7, 0, 0));
}

#[test]
fn a_desktop_lent_the_screens_after_it_started_sets_their_modes_then() {
    // A screen session's window server arranges its screens before
    // sessiond lends it the front: the change that sets their modes is
    // refused, and frames alone would leave the screens dark.
    let (holder, card) = rig::unlent(&[Some((1024, 768))], false);
    let kernel = holder.file().0.clone();
    let desktop = Desktop::new(holder, "us").unwrap();
    let mut world = World { desktop, kernel, card, asked: Vec::new() };
    world.motion(false);
    world.settle();
    assert!(!world.desktop.front());
    assert_eq!(world.kernel.borrow().running(), []);
    world.kernel.borrow_mut().lend(true);
    world.settle();
    assert!(world.desktop.front());
    assert_eq!(world.kernel.borrow().running(), [(1024, 768)]);
    let program = world.program();
    world.show(&program, (320, 200), 7);
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(7, 0, 0));
}

#[test]
fn a_still_desktop_draws_nothing_and_is_not_woken() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    // Until the program answers whether it runs, windowd waits for that.
    world.ask(&program, |client| client.caught_up().unwrap());
    world.settle();
    let before = world.showed();
    for _ in 0..100 {
        world.turn();
        assert_eq!(world.desktop.due(world.now()), None);
    }
    assert_eq!(world.showed(), before);
}

#[test]
fn only_what_changed_is_drawn_and_the_card_is_told_where() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.settle();
    let before = world.showed();
    world.show(&program, (320, 200), 8);
    world.settle();
    let (left, top) = middle((320, 200));
    let window = radix_display::Rect { x: left as i32, y: top as i32, width: 320, height: 200 };
    let showed = world.showed_since(before);
    let drawn: Vec<&Showed> = showed.iter().filter(|showed| !showed.damage.is_empty()).collect();
    assert_eq!(drawn.len(), 1, "{showed:?}");
    assert_eq!(drawn[0].damage, [window]);
    assert!(!drawn[0].mode && !drawn[0].main);
    assert_eq!(world.colour(left, top), pattern::colour(8, 0, 0));
    // The frame beside it is as it was.
    let (layout, corner) = framed((320, 200));
    world.shows_frame(&layout, corner, &look(true));
}

#[test]
fn a_card_that_reads_the_pages_at_any_moment_gets_its_frames_in_two_pictures_in_turn() {
    let mut world = World::new(&[Some((1024, 768))], true);
    let program = world.program();
    let (left, top) = middle((320, 200));
    for seed in 7..11 {
        world.show(&program, (320, 200), seed);
        world.settle();
        // The picture that shows has the whole frame, whatever the one
        // before it had.
        assert_eq!(world.colour(left + 5, top + 5), pattern::colour(seed, 5, 5));
        assert_eq!(world.colour(3, 3), BACKGROUND);
    }
    let showed = world.showed_since(0);
    let frames: Vec<&Showed> = showed.iter().filter(|showed| !showed.damage.is_empty()).collect();
    assert!(frames.len() >= 5, "{frames:?}");
    // Every frame is in the picture the card is not reading.
    for pair in frames.windows(2) {
        assert!(pair[1].main && pair[0].picture != pair[1].picture, "{pair:?}");
    }
    assert_eq!(frames[0].picture, frames[2].picture);
    // The frame after a window's first redraws no more than that window.
    let window = radix_display::Rect { x: left as i32, y: top as i32, width: 320, height: 200 };
    assert_eq!(frames.last().unwrap().damage, [window]);
}

#[test]
fn a_program_that_asks_for_a_frame_with_nothing_new_is_told_at_the_next_beat() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.settle();
    let before = world.showed();
    for _ in 0..3 {
        world.ask(&program, |client| client.ask_frame().unwrap());
        let heard = world.heard(&program, |heard| matches!(heard, Heard::Frame(_)));
        assert!(matches!(heard.last(), Some(Heard::Frame(_))));
    }
    // Nothing was shown for it: the beats alone were asked for.
    assert_eq!(world.showed_since(before), []);
}

#[test]
fn keys_reach_the_window_with_the_keyboard_and_windowd_s_chords_reach_none() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.tap(KEY_A);
    let now = world.now();
    world.desktop.key(now, KEY_LEFTCTRL, true);
    world.desktop.key(now, KEY_LEFTALT, true);
    assert_eq!(world.desktop.asked(), []);
    world.tap(KEY_F2);
    assert_eq!(world.desktop.asked(), [Chord::Console(2)]);
    world.desktop.key(now, KEY_LEFTALT, false);
    world.desktop.key(now, KEY_LEFTCTRL, false);
    let last = Heard::Key { code: u32::from(KEY_LEFTCTRL), pressed: false };
    let ends = last.clone();
    let heard = world.heard(&program, move |heard| *heard == ends);
    let keys: Vec<Heard> =
        heard.into_iter().filter(|heard| matches!(heard, Heard::Key { .. })).collect();
    let key = |code: u16, pressed| Heard::Key { code: u32::from(code), pressed };
    assert_eq!(
        keys,
        [
            key(KEY_A, true),
            key(KEY_A, false),
            key(KEY_LEFTCTRL, true),
            key(KEY_LEFTALT, true),
            key(KEY_LEFTALT, false),
            last,
        ]
    );
}

#[test]
fn the_secure_key_reaches_no_program_even_where_the_kernel_did_not_keep_it() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    let key = |code: u16, pressed| Heard::Key { code: u32::from(code), pressed };
    let mut expected = Vec::new();
    // Either Ctrl with either Alt, Delete of the keys or of the keypad,
    // and with Shift held too: the program reads the keys held, and
    // never the Delete.
    let chords = [
        (KEY_LEFTCTRL, KEY_LEFTALT, KEY_DELETE, None),
        (KEY_RIGHTCTRL, KEY_RIGHTALT, KEY_KPDOT, None),
        (KEY_LEFTCTRL, KEY_RIGHTALT, KEY_DELETE, Some(KEY_LEFTSHIFT)),
    ];
    for (ctrl, alt, delete, shift) in chords {
        let held: Vec<u16> = [Some(ctrl), Some(alt), shift].into_iter().flatten().collect();
        for &code in &held {
            world.key(code, true);
            expected.push(key(code, true));
        }
        world.tap(delete);
        for &code in held.iter().rev() {
            world.key(code, false);
            expected.push(key(code, false));
        }
        assert_eq!(world.desktop.asked(), []);
    }
    // Delete with Ctrl or Alt alone is the program's, as Delete is.
    for held in [KEY_LEFTCTRL, KEY_LEFTALT] {
        world.chord(held, KEY_DELETE);
        expected.extend([key(held, true), key(KEY_DELETE, true)]);
        expected.extend([key(KEY_DELETE, false), key(held, false)]);
    }
    world.tap(KEY_DELETE);
    expected.extend([key(KEY_DELETE, true), key(KEY_DELETE, false)]);
    world.tap(KEY_A);
    expected.extend([key(KEY_A, true), key(KEY_A, false)]);
    let ends = key(KEY_A, false);
    let heard = world.heard(&program, move |heard| *heard == ends);
    let keys: Vec<Heard> =
        heard.into_iter().filter(|heard| matches!(heard, Heard::Key { .. })).collect();
    assert_eq!(keys, expected);
}

#[test]
fn a_program_that_asks_is_told_each_event_s_time_to_the_nanosecond_before_the_event() {
    let mut world = World::one_screen();
    let (asked, other) = (world.program(), world.program());
    world.show(&other, (320, 200), 8);
    world.show(&asked, (320, 200), 7);
    for program in [&asked, &other] {
        world.ask(program, |client| client.ask_times().unwrap());
    }
    world.told(&asked);
    world.told(&other);
    // The window in front has the keyboard and the pointer over it:
    // its program is told the time of each key, motion and button, and
    // then the event. The other program is told nothing.
    let at = 5_000_000_123_456_789;
    world.desktop.key(at, KEY_A, true);
    world.desktop.moved(at + 1, 1, 0);
    world.desktop.button(at + 2, BTN_LEFT, true);
    world.desktop.button(at + 3, BTN_LEFT, false);
    world.desktop.key(at + 4, KEY_A, false);
    let told = world.told(&asked);
    let kinds: Vec<&Heard> =
        told.iter().filter(|heard| !matches!(heard, Heard::Motion(..))).collect();
    let (down, up) = (true, false);
    let key = u32::from(KEY_A);
    let left = u32::from(BTN_LEFT);
    assert_eq!(
        kinds,
        [
            &Heard::At(at),
            &Heard::Key { code: key, pressed: down },
            &Heard::At(at + 1),
            &Heard::At(at + 2),
            &Heard::Button { code: left, pressed: down },
            &Heard::At(at + 3),
            &Heard::Button { code: left, pressed: up },
            &Heard::At(at + 4),
            &Heard::Key { code: key, pressed: up },
        ]
    );
    assert!(matches!(told[3], Heard::Motion(..)), "{told:?}");
    assert_eq!(world.told(&other), []);
    // A chord of windowd's own is no program's: no time is told of it.
    world.desktop.key(at + 5, KEY_LEFTCTRL, true);
    world.desktop.key(at + 6, KEY_LEFTALT, true);
    world.desktop.key(at + 7, KEY_F2, true);
    let told = world.told(&asked);
    assert!(!told.contains(&Heard::At(at + 7)), "{told:?}");
    assert_eq!(world.desktop.asked(), [Chord::Console(2)]);
}

#[test]
fn the_pointer_moves_at_once_and_the_window_under_it_is_told() {
    let mut world = World::one_screen();
    let program = world.program();
    // The pointer starts in the middle, where the window shows.
    world.show(&program, (320, 200), 7);
    let (left, top) = middle((320, 200));
    let (x, y) = (f64::from(512 - left), f64::from(384 - top));
    let heard = world.heard(&program, |heard| matches!(heard, Heard::Enter(..)));
    assert_eq!(heard.last(), Some(&Heard::Enter(x, y)));
    world.settle();
    let before = world.showed();
    let now = world.now();
    world.desktop.moved(now, 4, -2);
    // No frame was drawn or waited for.
    let showed = world.showed_since(before);
    assert_eq!(showed.len(), 1, "{showed:?}");
    assert!(showed[0].moved && showed[0].damage.is_empty());
    // The picture's corner, with the arrow's tip 4 across and 2 down.
    assert_eq!(showed[0].pointer_at, Some((512, 380)));
    let heard = world.heard(&program, |heard| matches!(heard, Heard::Motion(..)));
    assert_eq!(heard.last(), Some(&Heard::Motion(x + 4.0, y - 2.0)));
    // Off the window, and against the screen's edge.
    world.desktop.moved(now + 20_000_000, -4000, -4000);
    let heard = world.heard(&program, |heard| *heard == Heard::Leave);
    assert_eq!(heard.last(), Some(&Heard::Leave));
    assert_eq!(world.showed_since(before).last().unwrap().pointer_at, Some((-4, -2)));
    world.desktop.pointed(now, Some(1.0), Some(1.0));
    assert_eq!(world.showed_since(before).last().unwrap().pointer_at, Some((1019, 765)));
}

#[test]
fn a_click_gives_a_window_the_keyboard_and_brings_it_to_the_front() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.show(&second, (320, 200), 8);
    // The second shows a step down and to the right, in front.
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left + 40, top + 40), pattern::colour(8, 8, 8));
    assert_eq!(world.colour(left + 5, top + 5), pattern::colour(7, 5, 5));
    assert!(!world.ask(&first, |client| {
        client.wait(PATIENCE, |heard| (*heard == Heard::Active(false)).then_some(())).unwrap();
        client.active()
    }));
    // A click on the corner of the first that still shows.
    let now = world.now();
    world.desktop.pointed(
        now,
        Some(f64::from(left + 5) / 1023.0),
        Some(f64::from(top + 5) / 767.0),
    );
    world.desktop.button(now, BTN_LEFT, true);
    world.desktop.button(now, BTN_LEFT, false);
    let pressed = Heard::Button { code: u32::from(BTN_LEFT), pressed: true };
    let ends = pressed.clone();
    let heard = world.heard(&first, move |heard| *heard == ends);
    assert!(heard.contains(&Heard::Keyboard(true)) && heard.contains(&Heard::Active(true)));
    world.settle();
    assert_eq!(world.colour(left + 40, top + 40), pattern::colour(7, 40, 40));
    world.tap(KEY_A);
    let heard = world.heard(&first, |heard| matches!(heard, Heard::Key { pressed: false, .. }));
    assert!(heard.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }));
    let heard = world.heard(&second, |heard| *heard == Heard::Keyboard(false));
    assert!(!heard.iter().any(|heard| matches!(heard, Heard::Key { .. })));
}

#[test]
fn a_program_that_goes_takes_its_window_and_the_one_behind_has_the_keyboard() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.show(&second, (320, 200), 8);
    let (left, top) = middle((320, 200));
    drop(second);
    let heard = world.heard(&first, |heard| *heard == Heard::Keyboard(true));
    assert!(heard.contains(&Heard::Active(true)));
    world.settle();
    assert_eq!(world.colour(left + 40, top + 40), pattern::colour(7, 40, 40));
    assert_eq!(world.colour(left + 330, top + 210), BACKGROUND);
}

#[test]
fn a_program_whose_pixels_are_cut_short_is_let_go_and_the_desktop_draws_on() {
    let mut world = World::one_screen();
    let (first, broken) = (world.program(), world.program());
    world.show(&first, (320, 200), 7);
    world.ask(&broken, |client| client.cut_short((320, 200))).unwrap();
    // The window that stays is drawn anew, and nothing shows of the
    // other, which was a step right and down of it.
    world.show(&first, (320, 200), 9);
    world.settle();
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left + 40, top + 40), pattern::colour(9, 40, 40));
    assert_eq!(world.colour(left + 330, top + 210), BACKGROUND);
    let has_keyboard = world.ask(&first, |client| {
        let keyboard = |heard: &Heard| match heard {
            Heard::Keyboard(has) => Some(*has),
            _ => None,
        };
        client.take_heard().iter().rev().find_map(keyboard)
    });
    assert_ne!(has_keyboard, Some(false));
}

#[test]
fn a_program_s_own_pointer_shows_over_its_window_with_no_frame_drawn() {
    assert_eq!(BACKGROUND, window_test::DESKTOP);
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.heard(&program, |heard| matches!(heard, Heard::Enter(..)));
    world.settle();
    let before = world.showed();
    world.ask(&program, |client| client.point_with(16, 9)).unwrap();
    world.settle();
    let showed = world.showed_since(before);
    assert!(showed.iter().any(|showed| showed.pointer), "{showed:?}");
    assert!(showed.iter().all(|showed| !showed.main && showed.damage.is_empty()), "{showed:?}");
    assert_eq!(showed.last().unwrap().pointer_at, Some((512, 384)));
    // Off the window the pointer is windowd's arrow again, and the
    // program gives its own again when the pointer comes back.
    for (place, comes) in [(0.0, false), (0.5, true)] {
        let before = world.showed();
        let now = world.now();
        world.desktop.pointed(now, Some(place), Some(place));
        world.heard(&program, move |heard| match heard {
            Heard::Enter(..) => comes,
            Heard::Leave => !comes,
            _ => false,
        });
        world.settle();
        let showed = world.showed_since(before);
        assert!(showed.iter().any(|showed| showed.pointer), "{place}: {showed:?}");
    }
}

#[test]
fn nothing_is_drawn_in_the_back_and_the_keys_held_are_let_go() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.settle();
    let now = world.now();
    world.desktop.key(now, KEY_A, true);
    world.desktop.button(now, BTN_LEFT, true);
    // The person chose a console: the lender has the screens.
    world.kernel.borrow_mut().lend(false);
    world.hear_layer();
    assert!(!world.desktop.front());
    world.desktop.let_go(now);
    let heard =
        world.heard(&program, |heard| matches!(heard, Heard::Button { pressed: false, .. }));
    assert!(heard.contains(&Heard::Key { code: u32::from(KEY_A), pressed: false }));
    let before = world.showed();
    world.ask(&program, |client| client.show((320, 200), 9).unwrap());
    for _ in 0..50 {
        world.turn();
    }
    assert_eq!(world.desktop.due(world.now()), None);
    // And back: the frame the program drew meanwhile shows.
    world.kernel.borrow_mut().lend(true);
    world.settle();
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(9, 0, 0));
    let showed = world.showed_since(before);
    assert!(showed.iter().any(|showed| !showed.damage.is_empty()), "{showed:?}");
}

#[test]
fn a_screen_that_comes_is_shown_on_beside_the_first_and_the_window_stays() {
    let mut world = World::new(&[Some((1024, 768)), None], false);
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.kernel.borrow_mut().found(1, Some((800, 600)));
    world.settle();
    let screens = world.ask(&program, |client| {
        // The window server's news of the screen is read with a frame.
        client.ask_frame().unwrap();
        client.wait(PATIENCE, |heard| matches!(heard, Heard::Frame(_)).then_some(())).unwrap();
        client.screens()
    });
    assert_eq!(screens.len(), 2, "{screens:?}");
    let second = screens.iter().find(|screen| screen.name == "virtio0/1").unwrap();
    assert_eq!((second.width, second.height, second.x, second.y), (800, 600, 1024, 0));
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(7, 0, 0));
    let (width, pixels) = world.shows(1);
    assert_eq!(width, 800);
    assert_eq!(pixels[..3], [BACKGROUND[2], BACKGROUND[1], BACKGROUND[0]]);
    // The pointer crosses to it, and shows there.
    let before = world.showed();
    let now = world.now();
    world.desktop.moved(now, 400, 0);
    world.settle();
    let on_second = world.showed_since(before);
    let on_second: Vec<&Showed> = on_second.iter().filter(|showed| showed.pipe == 1).collect();
    assert!(on_second.iter().any(|showed| showed.pointer_at.is_some()), "{on_second:?}");
}
