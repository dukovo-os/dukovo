// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's side of the pipe: one thread that says what changed on the
//! stage and paints it, and one that hears what the window tells.
//!
//! The painting thread sends a picture only once the window said that it
//! showed the last ([`Tell::Painted`]). Until then the stage takes no
//! further frame, so an app that animates runs as fast as its window
//! shows it and no faster.

use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::desk::Desk;
use crate::icon::Kit;
use crate::paint::Painter;
use crate::wire::{Receiver, Say, Sender, Tell};

/// How long an app has to end once its window is gone.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// How much an app says that its window has not taken before the oldest of
/// its notifications are left out.
const SAID_MOST: usize = 4096;

/// What the painting thread is to do.
#[derive(Default)]
struct Duty {
    said: VecDeque<Say>,
    /// The stage changed since it was last looked at.
    changed: bool,
    /// The window showed the last picture.
    room: bool,
    /// The painting thread is to end once it said what is to be said.
    ended: bool,
}

/// Says things to the window from any thread, in their order.
#[derive(Clone, Default)]
pub struct Voice {
    duty: Arc<(Mutex<Duty>, Condvar)>,
}

impl std::fmt::Debug for Voice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Voice").finish_non_exhaustive()
    }
}

impl Voice {
    /// Says `said`, soon. While the window takes nothing, what `said` takes
    /// the place of is not said any more ([`Say::replaces`]), and an app that
    /// shows one notification after another has the newest wait.
    pub fn say(&self, said: Say) {
        self.with(|duty| {
            duty.said.retain(|before| !said.replaces(before));
            let of_notices = |said: &Say| matches!(said, Say::Notice(_) | Say::NoticeGone(_));
            if duty.said.len() >= SAID_MOST
                && let Some(oldest) = duty.said.iter().position(of_notices)
            {
                duty.said.remove(oldest);
            }
            duty.said.push_back(said);
        });
    }

    /// The window showed the last picture: there is room for the next, and
    /// for whatever changed since.
    pub fn picture_was_shown(&self) {
        self.with(|duty| (duty.room, duty.changed) = (true, true));
    }

    fn with(&self, change: impl FnOnce(&mut Duty)) {
        change(&mut self.duty.0.lock().unwrap_or_else(PoisonError::into_inner));
        self.duty.1.notify_one();
    }

    /// Waits for something to do.
    fn wait(&self) -> MutexGuard<'_, Duty> {
        let duty = self.duty.0.lock().unwrap_or_else(PoisonError::into_inner);
        let idle = |duty: &mut Duty| duty.said.is_empty() && !duty.changed && !duty.ended;
        self.duty.1.wait_while(duty, idle).unwrap_or_else(PoisonError::into_inner)
    }
}

/// The thread that paints, while the app runs.
#[derive(Debug)]
pub struct Painting {
    voice: Voice,
    thread: Option<thread::JoinHandle<()>>,
}

impl Painting {
    /// What says things to the window.
    #[must_use]
    pub fn voice(&self) -> Voice {
        self.voice.clone()
    }
}

impl Drop for Painting {
    /// What was said reaches the window before the app ends.
    fn drop(&mut self) {
        self.voice.with(|duty| duty.ended = true);
        if let Some(thread) = self.thread.take() {
            // A painter that panicked said so on standard error.
            let _ = thread.join();
        }
    }
}

/// Has what happens on the stage of `desk` go into `to`, once the window
/// said it has room for a picture. The frames are drawn with `kit`.
///
/// # Errors
///
/// When no thread can be started.
pub fn paint_into(
    desk: &Desk,
    kit: Kit,
    mut to: Sender<impl Write + Send + 'static>,
) -> io::Result<Painting> {
    let voice = Voice::default();
    let ringing = voice.clone();
    desk.on_change(move || ringing.with(|duty| duty.changed = true));
    let (desk, heard) = (desk.clone(), voice.clone());
    let thread = thread::Builder::new().name("preview-paint".into()).spawn(move || {
        let mut painter = Painter::new(&desk, &kit);
        loop {
            let mut duty = heard.wait();
            let said = std::mem::take(&mut duty.said);
            let (room, ended) = (duty.room, duty.ended);
            duty.changed = false;
            drop(duty);
            let news = desk.news().into_iter().map(Say::News);
            for said in news.chain(said) {
                if to.say(&said).is_err() {
                    return;
                }
            }
            if ended {
                return;
            }
            // Painting lets the app draw again, so without room for a
            // picture nothing is painted.
            if room && let Some(picture) = painter.paint() {
                heard.with(|duty| duty.room = false);
                if to.picture(&picture).is_err() {
                    return;
                }
            }
        }
    })?;
    Ok(Painting { voice, thread: Some(thread) })
}

/// Hears what the window tells in `from`: what the person does goes to the
/// stage of `desk` at once, and everything else to `told`, on a thread of
/// its own. Once the window is gone the app is told [`Tell::End`], and is
/// ended if it does not end by itself.
///
/// # Errors
///
/// When no thread can be started.
pub fn hear_from<R: Read + Send + 'static>(
    desk: &Desk,
    voice: Voice,
    from: Receiver<BufReader<R>>,
    mut told: impl FnMut(Tell) + Send + 'static,
) -> io::Result<()> {
    let desk = desk.clone();
    thread::Builder::new().name("preview-hear".into()).spawn(move || {
        hear(&desk, &voice, from, &mut told);
        told(Tell::End);
        thread::sleep(LAST_WORDS);
        std::process::exit(0);
    })?;
    Ok(())
}

/// Hears what is told until the pipe ends or something in it does not read.
fn hear<R: Read>(
    desk: &Desk,
    voice: &Voice,
    mut from: Receiver<BufReader<R>>,
    told: &mut impl FnMut(Tell),
) {
    loop {
        match from.told() {
            Ok(Some(Tell::Input(input))) => desk.input(input),
            Ok(Some(Tell::Painted)) => voice.picture_was_shown(),
            Ok(Some(tell)) => told(tell),
            Ok(None) => return,
            Err(error) => {
                eprintln!("{error}");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::pipe;
    use std::sync::mpsc;

    use dukui_platform::{Look, Platform, Size, WindowOptions};

    use super::*;
    use crate::desk::{Dress, Input, News, Room};
    use crate::stage::Stage;
    use crate::wire::{Heard, Notice};

    /// A stage whose window is at the other ends of two pipes.
    struct Rig {
        stage: Stage,
        painting: Option<Painting>,
        tell: Sender<io::PipeWriter>,
        heard: Receiver<BufReader<io::PipeReader>>,
        told: mpsc::Receiver<Tell>,
    }

    fn rig() -> Rig {
        let stage = Stage::new(Dress::Dukovo, Look::default());
        let (from_app, app_says) = pipe().unwrap();
        let (app_hears, to_app) = pipe().unwrap();
        let painting = paint_into(&stage.desk(), Kit::default(), Sender::new(app_says)).unwrap();
        let (voice, desk) = (painting.voice(), stage.desk());
        let (tells, told) = mpsc::channel();
        // Ending the process is for a real app's.
        thread::spawn(move || {
            let from = Receiver::new(BufReader::new(app_hears));
            hear(&desk, &voice, from, &mut |tell| tells.send(tell).unwrap());
        });
        Rig {
            stage,
            painting: Some(painting),
            tell: Sender::new(to_app),
            heard: Receiver::new(BufReader::new(from_app)),
            told,
        }
    }

    impl Rig {
        /// The next picture's size and how much of it changed, passing over
        /// what is said before it.
        fn picture(&mut self) -> ((u32, u32), usize) {
            loop {
                if let Some(Heard::Painted(painted)) = self.heard.heard().unwrap() {
                    return ((painted.width, painted.height), painted.changed.len());
                }
            }
        }

        /// The next news that `finds` something in.
        fn news<T>(&mut self, finds: impl Fn(&News) -> Option<T>) -> T {
            loop {
                match self.heard.heard().unwrap().expect("the app is there") {
                    Heard::Said(Say::News(news)) => {
                        if let Some(found) = finds(&news) {
                            return found;
                        }
                    }
                    Heard::Said(_) => {}
                    Heard::Painted(_) => panic!("a picture came with no room for it"),
                }
            }
        }
    }

    #[test]
    fn what_a_window_that_hears_nothing_is_told_does_not_pile_up() {
        let voice = Voice::default();
        let past = |step| Say::Past { file: "steps".into(), step };
        let notice = |id: usize| Notice { id: id.to_string(), ..Notice::default() };
        for turn in 0..2 * SAID_MOST {
            voice.say(past(turn as u64));
            voice.say(Say::Notice(notice(turn)));
        }
        let asks = Say::Asks { question: 1, permission: String::new(), reason: String::new() };
        voice.say(asks.clone());
        let said = voice.wait().said.clone();
        assert_eq!(said.len(), SAID_MOST);
        let last = 2 * SAID_MOST - 1;
        assert!(said.contains(&past(last as u64)) && said.contains(&asks));
        assert!(said.contains(&Say::Notice(notice(last))));
        assert!(!said.contains(&Say::Notice(notice(0))), "the oldest are left out");
    }

    #[test]
    fn a_picture_comes_once_there_is_room_for_it_and_no_sooner() {
        let mut rig = rig();
        let room = Room { width: 320, height: 200, scale: 1.0 };
        rig.tell.tell(&Tell::Input(Input::Room(room))).unwrap();
        let options = WindowOptions {
            title: "Notes".into(),
            size: Size { width: 100, height: 80 },
            ..WindowOptions::default()
        };
        rig.stage.open(&options).unwrap();
        let title = rig.news(|news| match news {
            News::Main { title, .. } => Some(title.clone()),
            _ => None,
        });
        assert_eq!(title, "Notes");
        rig.tell.tell(&Tell::Painted).unwrap();
        assert_eq!(rig.picture(), ((320, 200), 1));
        // Another change waits until the first was shown.
        let room = Room { width: 400, ..room };
        rig.tell.tell(&Tell::Input(Input::Room(room))).unwrap();
        rig.painting.as_ref().unwrap().voice().say(Say::NoticeGone("a".into()));
        loop {
            match rig.heard.heard().unwrap().unwrap() {
                Heard::Said(Say::NoticeGone(_)) => break,
                Heard::Said(_) => {}
                Heard::Painted(_) => panic!("a picture came with no room for it"),
            }
        }
        rig.tell.tell(&Tell::Painted).unwrap();
        assert_eq!(rig.picture().0, (400, 200));
    }

    #[test]
    fn what_is_no_input_goes_to_the_app() {
        let mut rig = rig();
        rig.tell.tell(&Tell::Reread(vec!["i18n/en-US/app.ftl".into()])).unwrap();
        rig.tell.tell(&Tell::End).unwrap();
        assert_eq!(rig.told.recv().unwrap(), Tell::Reread(vec!["i18n/en-US/app.ftl".into()]));
        assert_eq!(rig.told.recv().unwrap(), Tell::End);
    }

    #[test]
    fn what_was_said_last_reaches_the_window() {
        let mut rig = rig();
        let painting = rig.painting.take().unwrap();
        painting.voice().say(Say::Saved { steps: 3 });
        drop(painting);
        let mut last = None;
        while let Some(heard) = rig.heard.heard().unwrap() {
            last = Some(heard);
        }
        assert_eq!(last, Some(Heard::Said(Say::Saved { steps: 3 })));
    }
}
