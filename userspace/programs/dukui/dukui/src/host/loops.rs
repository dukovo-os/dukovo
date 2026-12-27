// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The games' loops, as the window's host has to do with them: the commands
//! they send go to the component whose view shows them (section 22.10).
//!
//! The loops run on the render thread, which finds them in the frames it is
//! handed. A test's run here, at its animation clock: a test steps its
//! clock, and a loop has to have drawn before the test's next line.

use std::rc::Rc;
use std::time::{Duration, Instant};

use dukui_platform::Platform;

use super::{AppHost, Common, WindowHost};
use crate::element::Node;
use crate::game::link::Game;
use crate::log;
use crate::origin::Origin;

/// How long a window that closes waits for its games' last frames: long for
/// a loop that draws in time, and short for a person when one hangs.
const LAST_FRAME: Duration = Duration::from_millis(250);

/// The most batches that run for what the loops sent in them, for a component
/// that answers every command with another.
const LAST_BATCHES: usize = 16;

/// A game's view that went while its window goes on.
pub(super) struct Gone {
    game: Game,
    /// The window's view that it was in, by which what it sends finds its
    /// component.
    view: Rc<Node>,
}

impl WindowHost {
    /// Sends what the loop of the view whose widget is numbered `view` sent,
    /// in order, in the next batch. No person's act is behind it that anyone
    /// saw, so it is the app's own.
    pub(super) fn loop_sent<P: Platform>(&mut self, app: &mut Common<P>, view: u64) {
        let shown = self.tree.games().into_iter().find(|game| game.serial == view);
        if let Some((game, shown)) = shown.zip(self.view.clone()) {
            self.sent_by(app, &game, &shown);
        }
        self.gone_sent(app, |gone| gone.game.serial == view);
    }

    /// Sends what the loops of the views that went and are `these` sent, and
    /// forgets each whose loop has ended.
    fn gone_sent<P: Platform>(&mut self, app: &mut Common<P>, these: impl Fn(&Gone) -> bool) {
        for gone in self.games_gone.extract_if(.., |gone| these(gone)).collect::<Vec<_>>() {
            // Asked before what it sent is taken: a loop sends its last just
            // before it ends.
            let runs = gone.game.link.runs();
            self.sent_by(app, &gone.game, &gone.view);
            if runs {
                self.games_gone.push(gone);
            }
        }
    }

    /// Sends what the loops of the window's games sent as the render thread
    /// they ran on ended, before others are made on the next: their worlds go
    /// on in those.
    pub(super) fn loops_ended<P: Platform>(&mut self, app: &mut Common<P>) {
        let gone = self.games_gone.iter().map(|gone| gone.game.serial);
        let views = self.tree.games().into_iter().map(|game| game.serial);
        for view in views.chain(gone).collect::<Vec<u64>>() {
            self.loop_sent(app, view);
        }
    }

    /// Sends what the loop of `game`, a view in `shown`, sent.
    fn sent_by<P: Platform>(&mut self, app: &mut Common<P>, game: &Game, shown: &Node) {
        for act in game.link.take_sent() {
            #[cfg(feature = "testing")]
            self.test_loops.sent.push(act.clone());
            app.runtime.send_act_by(self.root, shown, &game.path, &act, Origin::App, None);
        }
    }

    /// Of `games`, those in the window's view `before`, keeps the ones that
    /// went with it until their loops' last frames came.
    pub(super) fn games_went<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        games: Vec<Game>,
        before: Option<Rc<Node>>,
    ) {
        let Some(view) = before else { return };
        let went = games.into_iter().filter(|game| game.link.is_closed());
        let went: Vec<Gone> = went.map(|game| Gone { game, view: Rc::clone(&view) }).collect();
        if went.is_empty() {
            return;
        }
        self.gone_sent(app, |_| true);
        self.games_gone.extend(went);
        #[cfg(feature = "testing")]
        self.let_test_loops_go(app);
        #[cfg(not(feature = "testing"))]
        let _ = app;
    }

    /// Has the loops of the window's games draw their last frames, and the
    /// components run what they send in them, before the window's components
    /// end or are saved.
    pub(super) fn games_leave<P: Platform>(&mut self, app: &mut Common<P>) {
        let gone = self.games_gone.iter().map(|gone| gone.game.clone());
        let games: Vec<Game> = self.tree.games().into_iter().chain(gone).collect();
        if games.is_empty() {
            return;
        }
        let asked: Vec<bool> = games.iter().map(|game| game.link.ask_to_leave()).collect();
        #[cfg(feature = "testing")]
        self.let_test_loops_go(app);
        let latest = Instant::now() + LAST_FRAME;
        for (game, asked) in games.into_iter().zip(asked) {
            if asked && !game.link.wait_for_it_to_leave(latest) {
                log::info(format_args!("a game did not draw its last frame in time"));
            }
            // What one sent that left before may not have been read either.
            self.loop_sent(app, game.serial);
        }
        for _ in 0..LAST_BATCHES {
            if !app.runtime.has_input() {
                break;
            }
            app.run_batch();
        }
    }
}

impl<P: Platform> AppHost<P> {
    /// Has the loops of every window's games draw their last frames, as the
    /// app is about to end or to be saved.
    pub(crate) fn games_leave(&mut self) {
        for window in self.windows.iter_mut().filter(|window| window.open) {
            window.enter();
            window.games_leave(&mut self.app);
        }
    }
}

#[cfg(feature = "testing")]
pub(super) use in_tests::TestLoops;

/// The loops of a test's windows, which run on its animation clock.
#[cfg(feature = "testing")]
mod in_tests {
    use std::collections::BTreeMap;

    use dukui_platform::WindowId;

    use super::*;
    use crate::element::Act;
    use crate::game::loops::{Loops, Refresh};
    use crate::host::AppHost;
    use crate::render::Frame;
    use crate::render::pacing::Pacing;
    use crate::widget::KeySet;

    /// A window's loops, in it and in its surfaces.
    #[derive(Default)]
    pub(in crate::host) struct TestLoops {
        loops: BTreeMap<WindowId, Loops>,
        /// What they sent since a test last asked.
        pub(super) sent: Vec<Act>,
    }

    impl WindowHost {
        /// Takes note of `frame` of `window`, this one or a surface of it,
        /// before the render thread has it: makes the loops that it is the
        /// first to show, which the render thread then finds taken.
        pub(in crate::host) fn handing(&mut self, window: WindowId, frame: &Frame) {
            #[cfg(test)]
            if let Some(handed) = &mut self.handed {
                handed.push((window, frame.clone()));
            }
            if self.motion_clock.is_some() {
                self.test_loops.loops.entry(window).or_default().framed(frame);
            }
        }

        /// The keys held in the window.
        pub(crate) fn keys_down(&self) -> &KeySet {
            &self.keys.down
        }

        /// Runs the last frames of the loops that are to leave, and sends what
        /// they send.
        pub(super) fn let_test_loops_go<P: Platform>(&mut self, app: &mut Common<P>) {
            let shows = self.motion_clock.unwrap_or_default();
            let refresh = Refresh { shows, pacing: Pacing::default(), in_test: true };
            let loops = self.test_loops.loops.values_mut();
            let sent: Vec<u64> = loops.flat_map(|loops| loops.let_go(&refresh)).collect();
            for view in sent {
                self.loop_sent(app, view);
            }
        }

        /// Whether a loop it shows wants another frame.
        fn wants_loop_frame(&mut self) -> bool {
            self.open && !self.state.suspended && self.test_loops.loops.values().any(Loops::want)
        }

        /// Runs the loops that want a frame at `time`.
        fn run_loops<P: Platform>(&mut self, app: &mut Common<P>, time: u64) -> bool {
            if !self.open || self.state.suspended {
                self.test_loops.loops.values_mut().for_each(Loops::pause);
                return false;
            }
            let refresh = Refresh { shows: time, pacing: Pacing::default(), in_test: true };
            let (mut drew, mut sent) = (false, Vec::new());
            for loops in self.test_loops.loops.values_mut() {
                let ran = loops.run(&refresh, &mut |live, scene| live.show(scene));
                drew |= ran.drew;
                sent.extend(ran.sent);
            }
            for view in sent {
                self.loop_sent(app, view);
            }
            drew
        }
    }

    impl<P: Platform> AppHost<P> {
        /// Whether a loop in a window that can be seen wants another frame.
        pub(crate) fn wants_loop_frames(&mut self) -> bool {
            self.windows.iter_mut().any(WindowHost::wants_loop_frame)
        }

        /// Runs the loops that want a frame at `time` of a test's animation
        /// clock. Returns whether one drew.
        pub(crate) fn run_loops(&mut self, time: u64) -> bool {
            let mut drew = false;
            for window in &mut self.windows {
                window.enter();
                drew |= window.run_loops(&mut self.app, time);
            }
            drew
        }

        /// What the loops of the window the test drives sent since this was
        /// last asked.
        pub(crate) fn take_loop_sends(&mut self) -> Vec<Act> {
            std::mem::take(&mut self.shown_mut().test_loops.sent)
        }
    }
}
