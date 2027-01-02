// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal's one thread: it waits for the window server, for what
//! the programs in its tabs write, for a program that ended, and for
//! the next of its own times, and does what came.
//!
//! Each turn: draw every window that changed and that the window server
//! is ready for, and send what is to be sent; wait; take what the
//! window server said and what each tab's program wrote, a tab at most
//! [`crate::tab::READ_MOST`] a turn, so that a flood in one tab leaves
//! the others, and the keys, their turn; do what is due. Nothing waits
//! on a clock while nothing is due: a cursor that blinks, a held key
//! and a name to look up again are the only times there are.
//!
//! The window server may go and another be started in its place. The
//! terminal then keeps its tabs, whose programs run on and are read,
//! and connects again to the socket the environment names, which the
//! desktop keeps through the restart (ADRs 0847 and 0865). Its windows
//! are made anew under their names, so each shows where it was.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::time::{Duration, Instant};

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::term::TermMode;
use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};
use sysapi::{fd, process};
use window_protocols::client::{PaneTerminal, PaneTerminalTold};
use window_protocols::pane_terminal::Why;
use xkbcommon::xkb::keysyms as sym;

use crate::clipboard::{Came, Clipboard};
use crate::desktop::{Desktop, Heard, Number, Pointing};
use crate::keys::{self, Action};
use crate::notice::{Notice, Paste};
use crate::pane::{self, Pane};
use crate::seat::{Keyboard, Pressed};
use crate::select;
use crate::shell::{self, Launch};
use crate::tab::{self, Tab, Took};
use crate::text::Fonts;
use crate::window::{self, Window, Wish};

/// A child ended.
static CHILDREN: Caught = Caught::new();

/// How long the terminal looks for a window server that is gone or has
/// not answered, and how long it waits between two tries.
const FIND_WITHIN: Duration = Duration::from_secs(30);
/// See [`FIND_WITHIN`].
const FIND_EVERY: Duration = Duration::from_millis(250);

/// How long a cursor that blinks shows, and is away.
const BLINK: Duration = Duration::from_millis(500);

/// How long after a tab's program wrote the tabs are named anew, and
/// how long after its last writing once more: a command that was just
/// typed is not yet what runs in the tab.
const NAME_AFTER: Duration = Duration::from_millis(100);
/// See [`NAME_AFTER`].
const NAME_AGAIN: Duration = Duration::from_secs(1);

/// How often the view moves a line while text is selected beyond the
/// screen's edge.
const PULL_EVERY: Duration = Duration::from_millis(50);

const POLL_GONE: i16 = libc::POLLHUP | libc::POLLERR | libc::POLLNVAL;

/// The terminal's own times: when each is next due.
#[derive(Clone, Copy, Debug, Default)]
struct Due {
    blink: Option<Instant>,
    names: Option<Instant>,
    names_again: Option<Instant>,
    pull: Option<Instant>,
    /// When a window server is next looked for, while there is none.
    find: Option<Instant>,
    /// When the terminal stops looking for one, while none has said
    /// what it offers.
    give_up: Option<Instant>,
}

/// The terminal.
#[derive(Debug)]
pub struct Terminal {
    letters: Fonts,
    keyboard: Keyboard,
    desktop: Option<Desktop>,
    /// Whether the window server said what it offers: windows show.
    ready: bool,
    /// Whether the connection took less than was to be sent.
    full: bool,
    /// Why the window server was last lost.
    why: Option<io::Error>,
    windows: Vec<Window>,
    /// The place of an app's window that the terminal was started for, until
    /// its window lies there no more.
    pane: Option<Pane>,
    /// The number of the last window made.
    made: Number,
    /// The windows the keyboard and the pointer are in.
    keys: Option<Number>,
    under: Option<Number>,
    /// What the pointer was last asked to show since it came onto a
    /// window.
    pointing: Option<Pointing>,
    /// The serial of the last key or button, which a copy names.
    serial: u32,
    clipboard: Clipboard,
    /// The person's home folder, which a tab's name writes `~` for.
    home: Vec<u8>,
    /// Whether a cursor that blinks shows now.
    lit: bool,
    due: Due,
    /// Where a signal says that a child ended.
    children: OwnedFd,
    /// What the tabs read through.
    buffer: Vec<u8>,
}

/// The earlier of two times that may not be.
fn sooner(one: Option<Instant>, other: Option<Instant>) -> Option<Instant> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (one, other) => one.or(other),
    }
}

/// Whether the time `due` has come at `now`.
fn is_due(due: Option<Instant>, now: Instant) -> bool {
    due.is_some_and(|due| due <= now)
}

/// Starts what `launch` names on a pseudo-terminal, as a tab whose
/// screen is `screen`.
fn start_tab(launch: &Launch, screen: tab::Size) -> io::Result<Tab> {
    let started = shell::start(launch, screen.of_terminal())?;
    let mut tab = Tab::of(started.master, started.child, started.name, screen);
    tab.set_terminal(started.terminal);
    if let Some(lines) = started.lines {
        tab.set_lines(lines);
    }
    if launch.stays {
        tab.stay();
    }
    Ok(tab)
}

impl Terminal {
    /// The terminal with one window, whose one tab runs what `launch`
    /// names, connected to the window server the environment names.
    ///
    /// # Errors
    ///
    /// When the terminal's typeface is not there, there is no window
    /// server to connect to, or the tab's program cannot be started.
    pub fn start(launch: &Launch) -> io::Result<Terminal> {
        let mut terminal = Terminal::connected()?;
        let tab = start_tab(launch, window::first_screen(&mut terminal.letters))?;
        terminal.windows.push(Window::new(1, tab, &mut terminal.letters));
        terminal.made = 1;
        Ok(terminal)
    }

    /// The terminal for a place of an app's window, connected to the window
    /// server the environment names. It has no window until that says which
    /// folder it opens in.
    ///
    /// # Errors
    ///
    /// When the terminal's typeface is not there, or there is no window
    /// server to connect to.
    pub fn start_in_pane() -> io::Result<Terminal> {
        let mut terminal = Terminal::connected()?;
        terminal.pane = Some(Pane::new(Instant::now()));
        Ok(terminal)
    }

    /// The terminal with no window, connected to the window server.
    fn connected() -> io::Result<Terminal> {
        let letters = Fonts::load(&font_index::folders::folders())?;
        let desktop = Desktop::connect()?;
        let (children, wake) = fd::pipe()?;
        fd::set_nonblocking(&children, true)?;
        fd::set_nonblocking(&wake, true)?;
        CHILDREN.wake_through(wake)?;
        signal::catch(libc::SIGCHLD, &CHILDREN, libc::SA_RESTART | libc::SA_NOCLDSTOP)?;
        let give_up = Some(Instant::now() + FIND_WITHIN);
        Ok(Terminal {
            letters,
            keyboard: Keyboard::new(),
            desktop: Some(desktop),
            ready: false,
            full: false,
            why: None,
            windows: Vec::new(),
            pane: None,
            made: 0,
            keys: None,
            under: None,
            pointing: None,
            serial: 0,
            clipboard: Clipboard::default(),
            home: std::env::var_os("HOME").map_or_default(OsStringExt::into_vec),
            lit: true,
            due: Due { give_up, ..Due::default() },
            children,
            buffer: vec![0; 64 * 1024],
        })
    }

    /// Runs the terminal until its last window closes.
    ///
    /// # Errors
    ///
    /// When the window server is gone and none is found in its place
    /// in [`FIND_WITHIN`], a terminal for a pane is told of none, or waiting
    /// fails. The tabs' programs are hung up on either way, as their
    /// terminals close.
    pub fn run(&mut self) -> io::Result<()> {
        while !self.windows.is_empty() || self.waits_for_folder() {
            self.show();
            self.wait()?;
            self.act();
            self.hear_pane()?;
            self.keep_time(Instant::now())?;
            self.close_ended();
        }
        Ok(())
    }

    /// Whether the folder that a terminal for a pane opens in is still to be
    /// said.
    fn waits_for_folder(&self) -> bool {
        self.pane.as_ref().is_some_and(|pane| pane.until.is_some())
    }

    /// Does what the window server said of the pane, and tells it what became
    /// of what it asked.
    ///
    /// # Errors
    ///
    /// When it did not say in time which folder the terminal opens in, or
    /// that cannot be done there.
    fn hear_pane(&mut self) -> io::Result<()> {
        let Some(pane) = &self.pane else { return Ok(()) };
        if is_due(pane.until, Instant::now()) {
            let why = "no window server had this terminal started for an app";
            return Err(io::Error::new(io::ErrorKind::TimedOut, why));
        }
        let Some(desktop) = self.desktop.as_mut().filter(|_| self.ready) else { return Ok(()) };
        desktop.look_for_pane();
        for told in desktop.pane.as_ref().map_or_default(PaneTerminal::told) {
            match told {
                PaneTerminalTold::Folder { path, open } => self.open_in(&path, &open)?,
                PaneTerminalTold::Lay { number, line, from } => {
                    let window = self.windows.iter_mut().find(|window| window.in_pane());
                    if let Some((pane, window)) = self.pane.as_ref().zip(window) {
                        pane.lay(window.front_tab(), number, &line, &from);
                    }
                }
                PaneTerminalTold::Left(why) => self.leave_pane(why),
            }
        }
        let link = self.desktop.as_ref().and_then(|desktop| desktop.pane.as_ref());
        if let Some((pane, link)) = self.pane.as_ref().zip(link) {
            // That a window server is gone is found when it is read.
            let _ = pane.tell(link);
        }
        Ok(())
    }

    /// Opens the window for the pane, with the person's shell in the folder
    /// at `path`, if that is the one that the app has open as `named`.
    ///
    /// # Errors
    ///
    /// When the shell cannot be started, or the window server is gone.
    fn open_in(&mut self, path: &str, named: &OwnedFd) -> io::Result<()> {
        let (Some(pane), Some(desktop)) = (&mut self.pane, &self.desktop) else { return Ok(()) };
        pane.until = None;
        let Some(folder) = pane::folder(path, named) else {
            if let Some(link) = &desktop.pane {
                let _ = link.no_folder();
                desktop.flush()?;
            }
            return Ok(());
        };
        let screen = window::first_screen(&mut self.letters);
        let start = || start_tab(&Launch::default(), screen);
        let mut tab = sysapi::fs::in_folder(&folder, start)?;
        pane.has(&mut tab);
        self.made += 1;
        let mut window = Window::new(self.made, tab, &mut self.letters);
        window.lies_in_pane(true);
        window.show(desktop)?;
        self.windows.push(window);
        Ok(())
    }

    /// The window lies in no app's any more, because of `why`. It closes where
    /// nothing runs in it, unless the person had made it a window of its own,
    /// and else is one like another and says what became of it.
    fn leave_pane(&mut self, why: Why) {
        self.pane = None;
        let Some(at) = self.windows.iter().position(Window::in_pane) else { return };
        let stays = why == Why::OwnWindow || !self.windows[at].is_idle();
        let link = self.desktop.as_ref().and_then(|desktop| desktop.pane.as_ref());
        if let Some(link) = link.filter(|_| why != Why::OwnWindow) {
            let _ = link.decides(stays);
        }
        if stays {
            let window = &mut self.windows[at];
            window.lies_in_pane(false);
            let front = window.front_tab().child();
            if let Some(notice) = Notice::left(why, Instant::now()) {
                window.tells(front, notice);
            }
        } else {
            self.windows.remove(at).close();
        }
    }

    /// The place of the window of the number `number`.
    fn place(&self, number: Number) -> Option<usize> {
        self.windows.iter().position(|window| window.number() == number)
    }

    /// The window of the number `number`.
    fn window(&mut self, number: Number) -> Option<&mut Window> {
        self.windows.iter_mut().find(|window| window.number() == number)
    }

    /// Asks for the pointer the window under it would show now, if
    /// that is not what was asked for last: the tab in front, a held
    /// Shift and a program that takes the mouse all change it.
    fn point(&mut self) {
        let mods = self.keyboard.mods();
        let under = self.under.and_then(|under| self.place(under));
        let Some(wanted) = under.map(|at| self.windows[at].pointing(mods)) else { return };
        if self.pointing != Some(wanted)
            && let Some(desktop) = &mut self.desktop
        {
            desktop.point_as(wanted);
            self.pointing = Some(wanted);
        }
    }

    /// Tells the taskbar what each window's button is to show.
    fn tell_taskbar(&mut self) {
        let Some(taskbar) = self.desktop.as_mut().and_then(Desktop::taskbar) else { return };
        for window in &mut self.windows {
            window.tell_taskbar(taskbar);
        }
    }

    /// Draws the windows that changed and sends what is to be sent.
    fn show(&mut self) {
        self.point();
        self.tell_taskbar();
        let Some(desktop) = &self.desktop else { return };
        if self.ready {
            for window in &mut self.windows {
                window.describe();
                window.tell_cursor();
                if let Err(error) = window.draw(&mut self.letters, desktop, self.lit) {
                    eprintln!("terminal: window {}: {error}", window.number());
                }
            }
        }
        match desktop.flush() {
            Ok(all) => self.full = !all,
            Err(error) => self.lost(error),
        }
    }

    /// The window server is gone, because of `why`: the windows are
    /// nobody's, and one is looked for.
    fn lost(&mut self, why: io::Error) {
        self.desktop = None;
        self.ready = false;
        self.full = false;
        self.why = Some(why);
        for window in &mut self.windows {
            window.hide();
        }
        // The one in its place knows of no pane.
        self.pane.take_if(|pane| pane.until.is_none());
        self.keys = None;
        self.under = None;
        self.keyboard.left();
        self.clipboard.lost();
        let now = Instant::now();
        self.due.find = Some(now + FIND_EVERY);
        self.due.give_up.get_or_insert(now + FIND_WITHIN);
    }

    /// When the next of the terminal's own times is due.
    fn next_due(&self) -> Option<Instant> {
        let due = &self.due;
        let tabs = self.windows.iter().flat_map(Window::tabs).filter_map(Tab::held_until);
        [
            self.keyboard.due(),
            due.blink,
            due.names,
            due.names_again,
            due.pull,
            due.find,
            due.give_up,
            self.pane.as_ref().and_then(|pane| pane.until),
        ]
        .into_iter()
        .chain(tabs.map(Some))
        .fold(None, sooner)
    }

    /// Waits for something to come or to be due, and takes what came:
    /// what the window server sent, what the tabs' programs wrote, the
    /// children that ended, and the clipboard's text.
    fn wait(&mut self) -> io::Result<()> {
        let due = self.next_due();
        let mut waited = Vec::new();
        waited.push(PollFd::new(self.children.as_fd(), libc::POLLIN));
        let sends = if self.full { libc::POLLIN | libc::POLLOUT } else { libc::POLLIN };
        waited.push(PollFd::optional(self.desktop.as_ref().map(Desktop::waited), sends));
        for tab in self.windows.iter().flat_map(Window::tabs) {
            let owed = if tab.owes() { libc::POLLIN | libc::POLLOUT } else { libc::POLLIN };
            waited.push(PollFd::optional(tab.waited(), owed));
        }
        let tabs_end = waited.len();
        for tab in self.windows.iter().flat_map(Window::tabs) {
            waited.push(PollFd::optional(tab.waited_lines(), libc::POLLIN));
        }
        let lines_end = waited.len();
        waited.extend(self.clipboard.waited().map(|(pipe, events)| PollFd::new(pipe, events)));
        match poll::poll_until(&mut waited, due) {
            Ok(_) => {}
            // A signal: what it says is in its pipe, for the next wait.
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(()),
            Err(error) => return Err(error),
        }
        let ready: Vec<i16> = waited.iter().map(PollFd::revents).collect();
        drop(waited);

        if ready[1] & (libc::POLLIN | POLL_GONE) != 0
            && let Some(desktop) = &mut self.desktop
            && let Err(error) = desktop.read(true)
        {
            self.lost(error);
        }
        self.take_from_tabs(&ready[2..tabs_end]);
        let tabs = self.windows.iter_mut().flat_map(Window::tabs_mut);
        for (tab, &said) in tabs.zip(&ready[tabs_end..lines_end]) {
            if said != 0 {
                tab.hear_shell();
            }
        }
        if ready[0] != 0 {
            self.reap();
        }
        for pasted in self.clipboard.ready(&ready[lines_end..]) {
            let Some(window) = self.window(pasted.window) else { continue };
            match pasted.came {
                Came::Dropped(text) if window.in_pane() && !pane::takes_drop(&text) => {}
                Came::Text(text) | Came::Dropped(text) => window.pasted(pasted.tab, &text),
                Came::Client { name, of } => {
                    window.tells(pasted.tab, Notice::new(of, &name, Instant::now()));
                }
            }
        }
        Ok(())
    }

    /// Takes in what the tabs' programs wrote, and writes what they
    /// are owed; `ready` is what poll said of each tab, in the windows'
    /// and the tabs' order.
    fn take_from_tabs(&mut self, ready: &[i16]) {
        let now = Instant::now();
        let mut ready = ready.iter().copied();
        let mut copied = None;
        for window in &mut self.windows {
            let front = window.front();
            for at in 0..window.tabs().len() {
                let said = ready.next().unwrap_or(0);
                let tab = &mut window.tabs_mut()[at];
                if said & libc::POLLOUT != 0 {
                    tab.write_owed();
                }
                if said & (libc::POLLIN | POLL_GONE) == 0 {
                    continue;
                }
                let mut took = tab.take(&mut self.buffer, at == front);
                copied = took.copied.take().or(copied);
                window.took(at, &took);
                // A title names the tab at once; what runs in it is
                // looked up a little later, and once more when its
                // program has been quiet.
                if took.titled {
                    self.due.names = Some(now);
                } else if took.changed {
                    self.due.names.get_or_insert(now + NAME_AFTER);
                    self.due.names_again = Some(now + NAME_AGAIN);
                }
            }
        }
        if let Some(text) = copied {
            self.copy(text);
        }
    }

    /// Takes the children that ended out of the process table. A tab
    /// whose program ended has ended, when it has given what the
    /// program last wrote: what the program started may hold its
    /// terminal open still.
    fn reap(&mut self) {
        while fd::read(&self.children, &mut [0; 64]).is_ok_and(|count| count > 0) {}
        while let Some((child, status)) = process::reap() {
            for window in &mut self.windows {
                let front = window.front();
                let Some(at) = window.tabs().iter().position(|tab| tab.child() == child) else {
                    continue;
                };
                let tab = &mut window.tabs_mut()[at];
                let mut took = tab.take(&mut self.buffer, at == front);
                took.changed |= tab.end(status);
                window.took(at, &took);
            }
        }
    }

    /// Closes the tabs whose programs ended, and the windows whose last
    /// tab closed.
    fn close_ended(&mut self) {
        let mut at = 0;
        while at < self.windows.len() {
            while let Some(ended) = self.windows[at].ended() {
                self.windows[at].shut(ended);
            }
            if self.windows[at].tabs().is_empty() {
                self.windows.remove(at).close();
            } else {
                at += 1;
            }
        }
    }

    /// Acts on what the window server said.
    fn act(&mut self) {
        while let Some(heard) =
            self.desktop.as_mut().and_then(|desktop| desktop.told.heard.pop_front())
        {
            self.act_on(heard);
        }
    }

    fn act_on(&mut self, heard: Heard) {
        let mods = self.keyboard.mods();
        match heard {
            Heard::Ready => self.make_windows(),
            Heard::Configure { window, asked, serial } => {
                if let Some(at) = self.place(window) {
                    self.windows[at].configure(&mut self.letters, asked, serial);
                }
            }
            Heard::Close(window) => {
                if let Some(at) = self.place(window) {
                    self.windows.remove(at).close();
                }
            }
            Heard::Scale { window, scale } => {
                if let Some(at) = self.place(window) {
                    self.windows[at].rescale(&mut self.letters, scale);
                }
            }
            Heard::Shown(window) => {
                if let Some(window) = self.window(window) {
                    window.showed();
                }
            }
            Heard::Free { window, buffer } => {
                if let Some(window) = self.window(window) {
                    window.given_back(buffer);
                }
            }
            Heard::Layout { file, size } => {
                if let Err(error) = self.keyboard.layout(file, size) {
                    eprintln!("terminal: the keyboard's layout: {error}");
                }
            }
            Heard::Repeat { rate, delay } => self.keyboard.repeat(rate, delay),
            Heard::Keys(window) => {
                self.keys = window;
                if window.is_none() {
                    self.keyboard.left();
                }
            }
            Heard::Key { code, pressed: true, serial } => {
                self.serial = serial;
                if let Some(pressed) = self.keyboard.press(code, Instant::now()) {
                    self.key(&pressed, Some(serial));
                }
            }
            Heard::Key { code, pressed: false, .. } => self.keyboard.release(code),
            Heard::Answered(asked) => self.keyboard.answered(asked),
            Heard::Modifiers { held, latched, locked, layout } => {
                self.keyboard.modifiers(held, latched, locked, layout);
            }
            Heard::Enter { window, at } => {
                self.under = Some(window);
                // The window server shows what it is asked after the
                // pointer came, whatever it showed here before.
                self.pointing = None;
                if let Some(window) = self.window(window) {
                    window.entered(at, mods);
                }
            }
            Heard::Leave => {
                if let Some(window) = self.under.take().and_then(|under| self.window(under)) {
                    window.left();
                }
            }
            Heard::Motion { at } => {
                if let Some(window) = self.under.and_then(|under| self.window(under)) {
                    window.moved(at, mods);
                }
            }
            Heard::Button { button, pressed, serial, time } => {
                self.serial = serial;
                let Some(at) = self.under.and_then(|under| self.place(under)) else { return };
                if let Some(wish) = self.windows[at].button(button, pressed, (serial, time), mods) {
                    self.grant(at, wish);
                }
            }
            Heard::Wheel { notches, slid } => {
                if let Some(window) = self.under.and_then(|under| self.window(under)) {
                    window.wheel(notches, slid, mods);
                }
            }
            Heard::Send { to } => self.clipboard.send(to),
            Heard::Replaced => self.clipboard.replaced(),
            Heard::Dropped(window) => self.take_drop(window),
        }
    }

    /// The window server said what it offers: every window is made at
    /// it.
    fn make_windows(&mut self) {
        let Some(desktop) = &mut self.desktop else { return };
        let made = desktop
            .ready()
            .and_then(|()| self.windows.iter_mut().try_for_each(|window| window.show(desktop)));
        match made {
            Ok(()) => {
                self.ready = true;
                self.due.give_up = None;
            }
            Err(error) => self.lost(error),
        }
    }

    /// Does what the key press `pressed` does in the window the
    /// keyboard is in: one of the terminal's own actions, or the
    /// program in the tab in front gets it. `serial` is that of the key
    /// event, which a repeat has none of.
    fn key(&mut self, pressed: &Pressed, serial: Option<u32>) {
        let Some(at) = self.keys.and_then(|keys| self.place(keys)) else { return };
        // A key that is held is no second word to what the first was told.
        let only_held = serial.is_none() && self.held_back();
        let window = &mut self.windows[at];
        if pressed.sym == sym::KEY_Escape && window.puts_away() {
            return;
        }
        let tab = window.front_tab();
        let mode = tab.mode();
        let state = keys::Tab {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            app_keypad: mode.contains(TermMode::APP_KEYPAD),
            selected: select::text(tab.screen()).is_some(),
        };
        let press = keys::Press {
            sym: pressed.sym,
            code: pressed.code,
            latin: pressed.latin,
            text: &pressed.text,
            mods: pressed.mods,
        };
        match keys::pressed(&press, state) {
            keys::Pressed::Does(Action::Paste) if only_held => {}
            keys::Pressed::Does(action) => self.does(at, action),
            // Nothing runs in it any more: the key is what it waits for.
            keys::Pressed::Types(bytes) if !bytes.is_empty() && window.front_tab().is_over() => {
                window.shut(window.front());
            }
            // A held Enter is none for a line that an app put at the prompt.
            keys::Pressed::Types(bytes)
                if !bytes.is_empty() && !window.front_tab().takes_key(serial.is_none()) => {}
            keys::Pressed::Types(bytes) if !bytes.is_empty() => {
                // The window server has the word before the shell has
                // the Enter, so it is there when the shell asks.
                if let Some(serial) = keys::enter(pressed.sym, serial)
                    && let Some(desktop) = &mut self.desktop
                {
                    desktop.entered(serial, window.front_tab().terminal());
                }
                window.types(&bytes);
                // A cursor that blinks shows while its person types.
                self.lit = true;
                self.due.blink = None;
            }
            keys::Pressed::Types(_) | keys::Pressed::Nothing => {}
        }
    }

    /// Does the terminal's own action `action` in the window at the
    /// place `at`.
    fn does(&mut self, at: usize, action: Action) {
        let window = &mut self.windows[at];
        match action {
            Action::NewTab => self.open_tab(at),
            Action::CloseTab => {
                window.shut(window.front());
            }
            Action::NewWindow => self.open_window(at),
            Action::NextTab => window.step(1),
            Action::TabBefore => window.step(-1),
            // The ninth is the last, however many there are.
            Action::TabAt(8) => window.bring_front(window.tabs().len() - 1),
            Action::TabAt(place) => window.bring_front(place),
            Action::MoveTabEarlier => window.move_front(-1),
            Action::MoveTabLater => window.move_front(1),
            Action::Copy => self.copy_selected(at),
            Action::Paste => self.paste(at),
            Action::PageBack => window.scroll(Scroll::PageUp),
            Action::PageOn => window.scroll(Scroll::PageDown),
            Action::ToFirst => window.scroll(Scroll::Top),
            Action::ToEnd => window.scroll(Scroll::Bottom),
            Action::Larger => window.zoom(&mut self.letters, Some(1.0)),
            Action::Smaller => window.zoom(&mut self.letters, Some(-1.0)),
            Action::OwnSize => window.zoom(&mut self.letters, None),
        }
    }

    /// Does what the window at the place `at` wished.
    fn grant(&mut self, at: usize, wish: Wish) {
        match wish {
            Wish::NewTab => self.open_tab(at),
            Wish::Close(tab) => {
                self.windows[at].shut(tab);
            }
            Wish::Copy => self.copy_selected(at),
            Wish::Paste => self.paste(at),
            Wish::Move(serial) => {
                if let Some(desktop) = &self.desktop {
                    self.windows[at].drag(desktop, serial);
                }
            }
        }
    }

    /// What a tab opened from the window at the place `at` runs: the
    /// person's shell, in the folder the shell of the tab in front is
    /// in.
    fn launch_from(&mut self, at: usize) -> Launch {
        Launch { folder: self.windows[at].front_tab().folder(), ..Launch::default() }
    }

    /// Opens a tab in the window at the place `at`.
    fn open_tab(&mut self, at: usize) {
        let launch = self.launch_from(at);
        let window = &mut self.windows[at];
        match start_tab(&launch, window.screen()) {
            Ok(mut tab) => {
                if let Some(pane) = self.pane.as_ref().filter(|_| window.in_pane()) {
                    pane.has(&mut tab);
                }
                window.open(tab, &mut self.letters);
            }
            Err(error) => eprintln!("terminal: a new tab: {error}"),
        }
    }

    /// Opens a window, as large as the one at the place `at`.
    fn open_window(&mut self, at: usize) {
        let launch = self.launch_from(at);
        let tab = match start_tab(&launch, self.windows[at].screen()) {
            Ok(tab) => tab,
            Err(error) => return eprintln!("terminal: a new window: {error}"),
        };
        self.made += 1;
        let mut window = Window::new(self.made, tab, &mut self.letters);
        if let Some(desktop) = self.desktop.as_ref().filter(|_| self.ready)
            && let Err(error) = window.show(desktop)
        {
            eprintln!("terminal: a new window: {error}");
        }
        self.windows.push(window);
    }

    /// Copies what is selected in the window at the place `at`.
    fn copy_selected(&mut self, at: usize) {
        if let Some(text) = self.windows[at].take_selected() {
            self.copy(text);
        }
    }

    /// Makes `text` the clipboard's.
    fn copy(&mut self, text: String) {
        if let Some(desktop) = &mut self.desktop {
            self.clipboard.copy(text);
            desktop.copy(self.serial);
        }
    }

    /// Whether an AI client put the clipboard's text there, which is pasted
    /// once the person was told so.
    fn held_back(&self) -> bool {
        self.desktop.as_ref().is_some_and(|desktop| desktop.of_client().is_some())
    }

    /// Asks for the clipboard's text for the tab in front of the window
    /// at the place `at`; for one that an AI client put there, first for
    /// that client's name, and for the text as the person pastes again.
    fn paste(&mut self, at: usize) {
        let Some(desktop) = &self.desktop else { return };
        let window = &mut self.windows[at];
        let (number, tab) = (window.number(), window.front_tab().child());
        let asked = match desktop.of_client() {
            Some(of) => match window.pastes_of_client(&of, Instant::now()) {
                Paste::First => self.clipboard.ask_whose(desktop, (number, tab), of),
                Paste::TooSoon => return,
                Paste::Meant => self.clipboard.paste(desktop, number, tab),
            },
            None => {
                window.puts_away();
                self.clipboard.paste(desktop, number, tab)
            }
        };
        if let Err(error) = asked {
            eprintln!("terminal: a paste: {error}");
        }
    }

    /// Asks for what the person dropped on the window with this number, for
    /// its tab in front.
    fn take_drop(&mut self, number: Number) {
        let Some(at) = self.windows.iter().position(|window| window.number() == number) else {
            return;
        };
        let tab = self.windows[at].front_tab().child();
        let Some(desktop) = &mut self.desktop else { return };
        if let Err(error) = self.clipboard.take_drop(desktop, number, tab) {
            eprintln!("terminal: a drop: {error}");
        }
    }

    /// Does what is due at `now`.
    ///
    /// # Errors
    ///
    /// When no window server was found in the time the terminal looks
    /// for one.
    fn keep_time(&mut self, now: Instant) -> io::Result<()> {
        if let Some(pressed) = self.keyboard.repeated(now) {
            self.key(&pressed, None);
        }
        if let Some(desktop) = &self.desktop
            && let Some(asked) = self.keyboard.asks(now)
        {
            desktop.ask(asked);
        }
        self.blink(now);
        if is_due(self.due.names, now) || is_due(self.due.names_again, now) {
            if is_due(self.due.names_again, now) {
                self.due.names_again = None;
            }
            self.due.names = None;
            for window in &mut self.windows {
                window.rename(&self.home, &mut self.letters);
            }
        }
        let pulled = self.windows.iter().any(Window::pulled);
        if !pulled {
            self.due.pull = None;
        } else if self.due.pull.is_none_or(|due| due <= now) {
            if self.due.pull.is_some() {
                self.windows.iter_mut().for_each(Window::pull);
            }
            self.due.pull = Some(now + PULL_EVERY);
        }
        for window in &mut self.windows {
            for at in 0..window.tabs().len() {
                if window.tabs_mut()[at].release_held(now) {
                    window.took(at, &Took { changed: true, ..Took::default() });
                }
            }
        }
        self.find(now)
    }

    /// Turns the cursors that blink on or off when it is time, and
    /// leaves them on when none blinks.
    fn blink(&mut self, now: Instant) {
        let blinking = self.windows.iter().any(Window::blinks);
        let lit = match self.due.blink {
            _ if !blinking => {
                self.due.blink = None;
                true
            }
            Some(due) if due > now => return,
            Some(_) => !self.lit,
            None => true,
        };
        if blinking {
            self.due.blink = Some(now + BLINK);
        }
        if lit != self.lit {
            self.lit = lit;
            self.windows.iter_mut().for_each(Window::blink);
        }
    }

    /// Looks for a window server while there is none.
    ///
    /// # Errors
    ///
    /// When the time to find one in has passed.
    fn find(&mut self, now: Instant) -> io::Result<()> {
        if is_due(self.due.give_up, now) {
            let why = self.why.take().map_or_else(String::new, |why| format!(" ({why})"));
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                format!("no window server answered in {} seconds{why}", FIND_WITHIN.as_secs()),
            ));
        }
        if self.desktop.is_none() && is_due(self.due.find, now) {
            match Desktop::connect() {
                Ok(desktop) => {
                    self.desktop = Some(desktop);
                    self.due.find = None;
                }
                Err(error) => {
                    self.why = Some(error);
                    self.due.find = Some(now + FIND_EVERY);
                }
            }
        }
        Ok(())
    }
}
