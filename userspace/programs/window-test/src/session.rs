// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test session`: the program's part of the boot test of a
//! person's desktop from their sign-in to its end (ADRs 0845 to 0850).
//!
//! A person set their desktop to start when they sign in at a console,
//! with this program in it, and signs in. The program is theirs. It
//! shows a window under a name, for the window server to know it again
//! by, and then:
//!
//! - sends a notification, as any program of the person's does
//!   (`notify-send`): its banner shows in the screen's corner until the
//!   host presses on it;
//! - runs `elevate -v`, which has the console ask for the person's
//!   password: the desktop shows its notice that one is asked for, the
//!   host presses the secure key and types the password at the
//!   console's own prompt, and the desktop shows again;
//! - has its window maximized, and the window server started again:
//!   first as after an update (SIGUSR2 to `desktop`), then by ending it
//!   with a signal nothing catches. Each time the program loses the
//!   window server, finds the one `desktop` started in its place, and
//!   shows its window anew under its name: the window server asks for
//!   it maximized, as it was.
//!
//! | Step | The screen shows |
//! |---|---|
//! | `own` | the person's window |
//! | `notified` | the notification's banner in the corner |
//! | `dismissed` | the window alone again |
//! | `asked` | the notice that a password is asked for |
//! | `answered` | the window alone again |
//! | `maximized` | the window, all over the screen |
//! | `again` | the same, from the window server started again |
//! | `back` | the same, from the one started after a signal |
//!
//! At every step but `asked` the program waits for the space bar. At
//! `asked` it waits for `elevate` to end, which it does once the
//! password is typed.
//!
//! `window-test session alone` is the part that needs nobody at the
//! keyboard, for a machine in the lab: the window maximized and the
//! window server started again twice. First of all it turns the
//! desktop's start at sign-in off, which the lab's test turned on to
//! start it: a test that ends early then leaves the account as it
//! found it. It says how it went on its output, which the console
//! shows once the desktop has ended.
//!
//! In the boot test the program's output is the console's terminal,
//! which no screen shows while the desktop does, so it says its lines
//! in the system's log ([`crate::say_in_log`]).

use std::time::Instant;

use display_pattern::said::{BannerSaid, Rect, Said};
use window_frame::{Bar, Layout, Shape, Theme};
use window_test::{Client, DESKTOP, Heard, Open, Outcome, Screen};

use crate::{
    KEY_SPACE, PATIENCE, STEP_PATIENCE, TURN, does, ended, ensure, say, say_in_log, start,
};

/// What the kernel starts each of the program's lines in the log with:
/// the name of the thread that wrote it. It is not the program's own
/// name, which the lines start with already and the host looks for
/// once in a line.
const THREAD: &str = "desktop-session";

/// The size of the window's own pixels while it fills nothing of the
/// screen, its title, the seed of its picture, and the name the window
/// server knows it again by.
const OWN: (u32, u32) = (320, 240);
const TITLE: &str = "window-test";
const SEED: u32 = 7;
const NAME: &str = "main";

/// The notification the program sends, to stay until it is dismissed:
/// its title and its body. The banner says it is from the program that
/// sent it.
const NOTIFY: [&str; 5] =
    ["/system/commands/notify-send", "-t", "0", "The backup is done", "All 3 disks are copied."];
const SENDER: &str = "notify-send";

/// The command that has the console ask for the person's password, to
/// unlock elevate in the console's pane.
const UNLOCK: [&str; 2] = ["/system/commands/elevate", "-v"];

/// The commands that have the window server started again: as after an
/// update, which `desktop` passes on to it, and by ending it. Each
/// names its process whole, so that neither reaches the other.
const START_AGAIN: [&str; 4] = ["/system/commands/pkill", "-x", "-USR2", "desktop"];
const END_SERVER: [&str; 4] = ["/system/commands/pkill", "-x", "-KILL", "windowd"];

/// The command that turns the desktop's start at sign-in off
/// (desktop(1)).
const NOT_AT_SIGN_IN: [&str; 3] = ["/system/commands/desktop", "--at-sign-in", "off"];

/// The program's window, as the program reckons its screen shows it.
struct Kept {
    client: Client,
    /// The screen it is on: the first.
    screen: Screen,
    /// The size of its own pixels.
    size: (u32, u32),
    /// Whether it fills the screen.
    maximized: bool,
}

impl Kept {
    /// Connects to the window server and shows the window under its
    /// name, at the size the window server asks for, or at the
    /// program's own where it asks for none. Waits until the window is
    /// the one the person works in and has the keys.
    fn open() -> Outcome<Kept> {
        let mut client = Client::of_environment()?;
        let screens = client.screens();
        let first = screens.iter().find(|screen| (screen.x, screen.y) == (0, 0)).cloned();
        let screen = first.ok_or_else(|| format!("no screen is at the corner: {screens:?}"))?;
        client.open(Open { name: Some(NAME), ..Open::default() })?;
        client.title(TITLE)?;
        let (width, height, maximized) = client.asked();
        // A side of 0 is the program's to choose.
        let side =
            |asked: i32, own: u32| u32::try_from(asked).ok().filter(|&s| s > 0).unwrap_or(own);
        let mut kept =
            Kept { client, screen, size: (side(width, OWN.0), side(height, OWN.1)), maximized };
        kept.draw()?;
        let client = &mut kept.client;
        client.wait(PATIENCE, |heard| (*heard == Heard::Active(true)).then_some(()))?;
        client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
        Ok(kept)
    }

    /// Draws the window at its size, and waits for the frame that shows
    /// it.
    fn draw(&mut self) -> Outcome {
        self.client.show(self.size, SEED)?;
        self.client.wait(PATIENCE, |heard| matches!(heard, Heard::Frame(_)).then_some(()))
    }

    /// The frame's layout around the window as it is drawn.
    fn layout(&self) -> Layout {
        let shape = if self.maximized { Shape::Maximized } else { Shape::Normal };
        let size = (self.size.0 as i32, self.size.1 as i32);
        Layout::of(&Theme::basic(), size, shape, Bar::Full, None)
    }

    /// Fails unless the window with its frame is all the screen.
    fn fills_screen(&self) -> Outcome {
        let (layout, screen) = (self.layout(), &self.screen);
        let fills = (layout.frame.w, layout.frame.h) == (screen.width as i32, screen.height as i32);
        ensure(self.maximized && fills, || {
            format!(
                "the window is asked to be {:?}, maximized: {}, which with its frame is not the \
                 screen's {}x{}",
                self.size, self.maximized, screen.width, screen.height
            )
        })
    }

    /// Where the window's own pixels are on the screen: a maximized
    /// window's frame is at the screen's corner, and the desktop's
    /// first window has its frame in the screen's middle (windowd(1)).
    fn rect(&self) -> Outcome<Rect> {
        let layout = self.layout();
        let (width, height) = (self.screen.width as i32, self.screen.height as i32);
        let corner = if self.maximized {
            (0, 0)
        } else {
            ((width - layout.frame.w) / 2, (height - layout.frame.h) / 2)
        };
        let (x, y) = (corner.0 + layout.surface.x, corner.1 + layout.surface.y);
        let place = |at: i32| {
            u32::try_from(at).map_err(|_| format!("the screen has no room for the window: {at}"))
        };
        Ok(Rect { x: place(x)?, y: place(y)?, width: self.size.0, height: self.size.1 })
    }

    /// Says the whole screen: the desktop, the window, which the person
    /// works in, and over them the banner `banner`, if one shows. The
    /// first banner lies in the screen's top right corner (windowd(1)).
    fn say(&self, banner: Option<BannerSaid>) -> Outcome {
        let Screen { name, width, height, .. } = self.screen.clone();
        let rect = self.rect()?;
        say(&Said::Fill { screen: name.clone(), width, height, colour: DESKTOP });
        say(&Said::Frame {
            screen: name.clone(),
            rect,
            maximized: self.maximized,
            active: true,
            elevated: false,
            hot: None,
            title: TITLE.to_owned(),
        });
        say(&Said::Pointer { screen: name.clone(), rect, seed: SEED });
        if let Some(banner) = banner {
            let sizes = Theme::basic().banner;
            let left = u32::try_from(width as i32 - sizes.margin - sizes.width);
            let left =
                left.map_err(|_| format!("a screen {width} wide has no room for a banner"))?;
            say(&Said::Banner { screen: name, at: (left, sizes.margin as u32), banner });
        }
        Ok(())
    }

    /// Says the screen, with `banner` if one shows, and that the
    /// program is at the step `name`, and waits for the space bar to
    /// go down and up.
    fn step(&mut self, name: &str, banner: Option<BannerSaid>) -> Outcome {
        self.say(banner)?;
        say(&Said::Step(name.to_owned()));
        for pressed in [true, false] {
            let key = Heard::Key { code: KEY_SPACE, pressed };
            self.client.wait(STEP_PATIENCE, |heard| (*heard == key).then_some(()))?;
        }
        Ok(())
    }

    /// Asks for the window to be maximized, as a program may, and draws
    /// it at the size the window server then asks for.
    fn maximize(&mut self) -> Outcome {
        self.client.take_heard();
        self.client.maximize(true)?;
        let (width, height) = self.client.wait(PATIENCE, |heard| match *heard {
            Heard::Size { width, height, maximized: true } => Some((width, height)),
            _ => None,
        })?;
        ensure(width > 0 && height > 0, || {
            format!("maximized, the window is asked to be {width}x{height}")
        })?;
        (self.size, self.maximized) = ((width as u32, height as u32), true);
        self.fills_screen()?;
        self.draw()
    }

    /// Has the window server end by `command`, waits until it is gone,
    /// and shows the window anew, under its name, in the window server
    /// that `desktop` starts in its place. Fails unless that one asks
    /// for the window as it was: maximized, at the same size.
    fn again(mut self, command: &[&str]) -> Outcome<Kept> {
        does(command)?;
        let until = Instant::now() + PATIENCE;
        while self.client.listen(TURN).is_ok() {
            ensure(Instant::now() < until, || {
                format!("the window server did not end after {}", command.join(" "))
            })?;
        }
        let size = self.size;
        drop(self);
        let kept = Kept::open()?;
        kept.fills_screen()?;
        ensure(kept.size == size, || {
            format!("the window is put back {:?}, and it was {size:?}", kept.size)
        })?;
        Ok(kept)
    }
}

/// The window maximized, and the window server started again twice.
/// With `steps`, the host looks at the screen after each.
fn kept_through_restarts(mut kept: Kept, steps: bool) -> Outcome {
    kept.maximize()?;
    if steps {
        kept.step("maximized", None)?;
    }
    for (command, step) in [(START_AGAIN, "again"), (END_SERVER, "back")] {
        kept = kept.again(&command)?;
        if steps {
            kept.step(step, None)?;
        }
    }
    Ok(())
}

/// The program in the boot test.
pub fn run() -> Outcome {
    say_in_log(THREAD)?;
    let mut kept = Kept::open()?;
    kept.step("own", None)?;

    // A notification of the person's own shows as a banner, until the
    // host presses on it at the step.
    let sent = ended(&NOTIFY, &mut start(&NOTIFY)?, &mut kept.client)?;
    ensure(sent.success(), || format!("{}: {sent}", NOTIFY.join(" ")))?;
    let (title, body) = (NOTIFY[3].to_owned(), NOTIFY[4].to_owned());
    let banner = BannerSaid::Notification { critical: false, from: SENDER.to_owned(), title, body };
    kept.step("notified", Some(banner))?;
    kept.step("dismissed", None)?;

    // The console asks for the password, and the desktop shows that it
    // does: `elevate` ends once the host has typed it there.
    let mut unlocking = start(&UNLOCK)?;
    kept.say(Some(BannerSaid::Password))?;
    say(&Said::Step("asked".to_owned()));
    let unlocked = ended(&UNLOCK, &mut unlocking, &mut kept.client)?;
    ensure(unlocked.success(), || format!("{}: {unlocked}", UNLOCK.join(" ")))?;
    kept.step("answered", None)?;

    kept_through_restarts(kept, true)
}

/// What needs nobody at the keyboard.
pub fn alone() -> Outcome {
    does(&NOT_AT_SIGN_IN)?;
    kept_through_restarts(Kept::open()?, false)
}
