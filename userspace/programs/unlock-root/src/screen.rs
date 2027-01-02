// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The question on the screen, answered at the keyboards: the sign-in's own
//! prompt (session-screens), drawn straight on the screens before consoled
//! or any session runs.
//!
//! [`asking`] decides what shows and what a key does, [`keys`] reads the
//! layout, [`keyboards`] and [`display`] are the devices. The place ends
//! when the disk is open, or at once when there is no graphics card, and
//! closing its files gives the screens back. With no keyboard it asks for one
//! and waits: one that is plugged in works.
//!
//! When the screen has no question, the log says why in a line that begins
//! with `unlock-root:`. The boot test `encrypted-root` covers it.

use std::io;
use std::os::fd::AsFd as _;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use root_encryption::tokens;
use session_screens::{View, draw};
use sysapi::poll::{self, PollFd};
use window_frame::Zoom;
use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::theme::{Chosen, Scheme, Size, Source, Theme};

use crate::people::{Answer, Ear, Everywhere, Tell};
use crate::voice::{Saying, Voice};
use asking::{Asking, Done};
use display::Display;
use keyboards::{Keyboards, Said};
use keys::Keys;

mod asking;
mod display;
mod keyboards;
mod keys;

/// The fonts of the theme, as the startup archive has them.
const FONTS: &str = "/system/resources/fonts";

/// How long there may be no keyboard before the screen asks for one: USB
/// keyboards are still being found when the question is asked.
const KEYBOARD_WAIT: Duration = Duration::from_secs(5);

/// Adds the screen as a place. `root` is what the disk's header says of how
/// to ask.
pub fn add(people: &mut Everywhere, root: tokens::Root) {
    let added = people.add("screen", move |ear, answers| {
        if let Err(why) = serve(&root, ear, &answers) {
            println!("unlock-root: nobody is asked at the screen: {why}");
        }
    });
    if let Err(err) = added {
        println!("unlock-root: nobody is asked at the screen: {err}");
    }
}

/// The theme the header's settings ask for.
fn theme(root: &tokens::Root) -> Theme {
    let source = Source::built_in();
    let first = source.first();
    let scheme = if root.high_contrast { Scheme::HighContrast } else { first.scheme };
    let size = Size::WORDS.iter().find(|(word, _)| *word == root.text_size);
    source.theme(Chosen { scheme, ..first }).sized(size.map_or_default(|(_, size)| *size))
}

/// The theme's fonts, or the consoles' letters if they are not there.
fn letters(folder: &Path) -> Box<dyn Letters> {
    match Fonts::load(&[folder.to_path_buf()], &Source::built_in().fonts()) {
        Ok(fonts) => Box::new(fonts),
        Err(why) => {
            println!("unlock-root: {why}; words are written in the consoles' letters");
            Box::new(Fixed::new())
        }
    }
}

/// The pixels of `view` on a screen of `size`, the first of them for
/// `panel_here`, at the zoom sessiond(8) takes.
fn pixels(
    view: &View,
    theme: &Theme,
    letters: &dyn Letters,
    size: (u32, u32),
    panel_here: bool,
) -> Vec<u8> {
    let zoom = Zoom::nearest((f64::from(size.1) / 1080.0).floor().max(1.0));
    let look = draw::Look { theme, letters, zoom, backdrop: None };
    draw::draw(view, &look, size, panel_here).pixels
}

/// The screen and what it shows.
struct Screen<'a> {
    display: Display,
    keyboards: Keyboards,
    keys: Keys,
    asking: Asking,
    theme: Theme,
    letters: Box<dyn Letters>,
    voice: Option<Voice>,
    answers: &'a Sender<Answer>,
    /// Whether the screens are to be drawn again.
    dirty: bool,
    /// Whether the log says that the question is on a screen.
    is_said: bool,
}

/// What poll(2) found ready.
struct Ready {
    told: bool,
    display: bool,
    /// Places in [`Keyboards::waited_on`].
    keyboards: Vec<usize>,
}

fn serve(root: &tokens::Root, mut ear: Ear, answers: &Sender<Answer>) -> io::Result<()> {
    let display = Display::open()?;
    let keyboards = Keyboards::open(display.slot())?;
    let mut screen = Screen {
        display,
        keyboards,
        keys: Keys::new(&root.layout),
        asking: Asking::new(),
        theme: theme(root),
        letters: letters(Path::new(FONTS)),
        voice: root.speech.then(Voice::new).flatten(),
        answers,
        dirty: false,
        is_said: false,
    };
    let keyboard_by = Instant::now() + KEYBOARD_WAIT;
    loop {
        let waiting = !screen.keyboards.any() && Instant::now() < keyboard_by;
        let missing = !screen.keyboards.any() && !waiting;
        screen.dirty |= screen.asking.keyboard_missing(missing);
        if screen.dirty {
            screen.paint();
        }
        let ready = screen.wait(&ear, waiting.then_some(keyboard_by))?;
        if ready.told {
            while let Some(tell) = ear.next()? {
                if screen.told(tell) {
                    return Ok(());
                }
            }
        }
        if ready.display && screen.display.changed() {
            screen.display.arrange()?;
            screen.dirty = true;
        }
        if !ready.keyboards.is_empty() {
            for said in screen.keyboards.read(&ready.keyboards) {
                screen.heard(said);
            }
        }
    }
}

impl Screen<'_> {
    fn wait(&self, ear: &Ear, until: Option<Instant>) -> io::Result<Ready> {
        let keyboards = self.keyboards.waited_on();
        let mut waited: Vec<PollFd<'_>> = [ear.as_fd(), self.display.fd()]
            .into_iter()
            .chain(keyboards)
            .map(|fd| PollFd::new(fd, libc::POLLIN))
            .collect();
        match poll::poll_until(&mut waited, until) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
        let ready = |at: usize| waited[at].revents() != 0;
        Ok(Ready {
            told: ready(0),
            display: ready(1),
            keyboards: (2..waited.len()).filter(|&at| ready(at)).map(|at| at - 2).collect(),
        })
    }

    /// Takes what the place is told; whether the place is done.
    fn told(&mut self, tell: Tell) -> bool {
        let open = matches!(tell, Tell::Open(_));
        if let Some(saying) = self.asking.told(tell) {
            self.say(saying);
        }
        self.dirty = true;
        open
    }

    fn say(&self, saying: Saying) {
        if let Some(voice) = &self.voice {
            voice.say(saying);
        }
    }

    fn heard(&mut self, said: Said) {
        let press = match said {
            Said::Key(code, value) => self.keys.key(code, value),
            Said::Lost => {
                self.keys.let_go();
                None
            }
        };
        let Some(press) = press else { return };
        self.dirty = true;
        match self.asking.press(press) {
            Done::Nothing => {}
            Done::SwitchLayout => self.keys.switch(),
            Done::Say(saying) => self.say(saying),
            Done::Send(reply) => {
                // The others are gone when nobody listens.
                let _ = self.answers.send(Answer { place: "at the screen".to_owned(), reply });
            }
        }
    }

    fn paint(&mut self) {
        self.dirty = false;
        let view = self.asking.view(self.keys.layout());
        let (theme, letters) = (&self.theme, &*self.letters);
        let shown = self.display.show(|at, size| pixels(&view, theme, letters, size, at == 0));
        match shown {
            Err(why) => println!("unlock-root: cannot show on the screens: {why}"),
            Ok(()) if !self.is_said && self.display.any() => {
                self.is_said = true;
                println!("unlock-root: asking at the screen");
            }
            Ok(()) => {}
        }
    }
}
