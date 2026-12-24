// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the windows of a screen are while a view of the desktop's moves
//! them, as Spread does (`dukovo_shell_scene_v1`, ADR 1202).
//!
//! desktopd says where each window goes and how much of it shows, and
//! windowd takes them there ([`Scenes::commit`]) and back to their own places
//! ([`Scenes::leave`]). Every way starts from where the windows are at that
//! moment, so that the person can turn a view round at any time. A window
//! that has no place in the view fades out where it is, and one that did not
//! show fades in where it goes: nothing flies in from a place where the
//! person did not see it. What lies behind the windows darkens on the same
//! way, and a window that reaches onto the screen from another one fades
//! with it.
//!
//! Nothing here draws, and nothing knows what a window is: the windows are
//! told apart as `W`, and how each is without a view is given with every
//! question ([`Own`]), since a window may move or change its size meanwhile.

use std::collections::BTreeMap;

use smithay::utils::{Logical, Rectangle};

use crate::motion::{Pose, Way, between, fitted};

/// A window of a screen as it is without a view.
#[derive(Clone, Debug)]
pub struct Own<W> {
    /// The window.
    pub window: W,
    /// Its frame on the desktop, as large as it is.
    pub frame: Rectangle<i32, Logical>,
    /// Where it shows, if it does.
    pub shows: Option<Pose>,
}

impl<W> Own<W> {
    /// Where it shows, or would.
    fn pose(&self) -> Pose {
        self.shows.unwrap_or_else(|| Pose::whole(self.frame).at_strength(0.0))
    }
}

/// Where a view has a window.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    /// Where it is without a view.
    Own,
    /// Fitted into this box, with so much of it showing, of 1.
    Within(Rectangle<i32, Logical>, f64),
    /// Nowhere: it fades out where it is.
    Nowhere,
}

impl Goal {
    /// The pose that brings `own` to there, from `from`.
    fn pose<W>(self, own: &Own<W>, from: Pose) -> Pose {
        match self {
            Goal::Own => own.pose(),
            Goal::Within(within, strength) => {
                Pose { place: fitted(own.frame.size, within), strength }
            }
            Goal::Nowhere => from.at_strength(0.0),
        }
    }
}

/// Where desktopd wants a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target<W> {
    /// The window.
    pub window: W,
    /// The box it is fitted into, on the desktop.
    pub within: Rectangle<i32, Logical>,
    /// How much of it shows, of 1.
    pub strength: f64,
}

/// What a view is to look like.
#[derive(Clone, Debug)]
pub struct Asked<W> {
    /// Where the windows go, each once. One that is not there does not show.
    pub targets: Vec<Target<W>>,
    /// The window over the others.
    pub front: Option<W>,
    /// How much shows of what lies behind the windows, of 1.
    pub ground: f64,
}

impl<W> Default for Asked<W> {
    fn default() -> Asked<W> {
        Asked { targets: Vec::new(), front: None, ground: 1.0 }
    }
}

/// What became of a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The windows are where it has them.
    Arrived,
    /// They are in their own places, and the view is over.
    Left,
    /// They are there because fingers took back a view that was to come.
    TakenBack,
}

/// A window on its way.
#[derive(Clone, Copy, Debug)]
struct Moving<W> {
    window: W,
    from: Pose,
    to: Goal,
    /// Where it was to go before: where it turns round to.
    back: Goal,
}

/// A strength on its way, as a window's place is.
#[derive(Clone, Copy, Debug)]
struct Level {
    from: f64,
    to: f64,
    back: f64,
}

impl Level {
    const WHOLE: Level = Level { from: 1.0, to: 1.0, back: 1.0 };

    /// It goes to `to` from where it is at `share` of its way.
    fn turn(&mut self, to: f64, share: f64) {
        *self = Level { from: between(self.from, self.to, share), to, back: self.to };
    }
}

/// The view of one screen.
#[derive(Debug)]
struct View<W> {
    windows: Vec<Moving<W>>,
    front: Option<W>,
    ground: Level,
    /// How much shows of the windows that reach here from another screen.
    others: Level,
    way: Way,
    /// Whether the end of the way was reached.
    over: bool,
    /// Whether the windows go to their own places, and whether that is
    /// where they were before this way.
    home: bool,
    was_home: bool,
    /// Whether they do so because fingers took the view back.
    taken_back: bool,
}

impl<W: Clone + PartialEq> View<W> {
    /// The windows as they are without a view.
    fn new() -> View<W> {
        View {
            windows: Vec::new(),
            front: None,
            ground: Level::WHOLE,
            others: Level::WHOLE,
            way: Way::new(0, false),
            over: true,
            home: true,
            was_home: true,
            taken_back: false,
        }
    }

    /// `window` on its way, if it was there as that began.
    fn moving(&self, window: &W) -> Option<&Moving<W>> {
        self.windows.iter().find(|moving| moving.window == *window)
    }

    /// Where the view has `window` in the end.
    fn goal(&self, window: &W) -> Goal {
        let come_since = if self.home { Goal::Own } else { Goal::Nowhere };
        self.moving(window).map_or(come_since, |moving| moving.to)
    }

    /// Where `own` is now.
    fn pose(&self, own: &Own<W>) -> Pose {
        let share = if self.over { 1.0 } else { self.way.share() };
        let from = self.moving(&own.window).map_or_else(
            // One that opened since fades in, if it is to show at all.
            || own.pose().at_strength(0.0),
            |moving| moving.from,
        );
        from.towards(self.goal(&own.window).pose(own, from), share)
    }

    /// Has each of `windows` go to its goal by `goals`, from where it is, on
    /// `way`, and what shows behind them to `ground`, of 1.
    fn turn(&mut self, way: Way, home: bool, ground: f64, windows: &[Own<W>], goals: &[Goal]) {
        let moving = windows.iter().zip(goals).filter_map(|(own, &to)| {
            let (now, back) = (self.pose(own), self.goal(&own.window));
            let end = to.pose(own, now);
            let shown = now.strength > 0.0;
            let from = if shown { now } else { end.at_strength(0.0) };
            let counts = shown || end.strength > 0.0 || back != Goal::Nowhere;
            counts.then(|| Moving { window: own.window.clone(), from, to, back })
        });
        self.windows = moving.collect();
        let share = if self.over { 1.0 } else { self.way.share() };
        self.ground.turn(ground, share);
        self.others.turn(if home { 1.0 } else { 0.0 }, share);
        (self.was_home, self.home) = (self.home, home);
        (self.way, self.over, self.taken_back) = (way, false, false);
    }

    /// Has the windows go to their own places on `way`.
    fn go_home(&mut self, way: Way, windows: &[Own<W>]) {
        self.turn(way, true, 1.0, windows, &vec![Goal::Own; windows.len()]);
        self.front = None;
    }

    /// Has the windows go on to where they are to be, or `on` not, back to
    /// where they were, once fingers let go of them. A view that was to come
    /// goes, though it was changed on its way.
    fn let_go(&mut self, on: bool, windows: &[Own<W>]) {
        let way = self.way.let_go(on);
        if !on && !self.home {
            self.go_home(way, windows);
            self.taken_back = true;
            return;
        }
        let goal = |own: &Own<W>| {
            let came_since = if self.was_home { Goal::Own } else { Goal::Nowhere };
            match self.moving(&own.window) {
                Some(moving) => {
                    if on {
                        moving.to
                    } else {
                        moving.back
                    }
                }
                None => {
                    if on {
                        self.goal(&own.window)
                    } else {
                        came_since
                    }
                }
            }
        };
        let goals: Vec<Goal> = windows.iter().map(goal).collect();
        let home = if on { self.home } else { self.was_home };
        let ground = if on { self.ground.to } else { self.ground.back };
        self.turn(way, home, ground, windows, &goals);
    }

    /// It is `now_ns`. Returns what became of the view, once for each way.
    fn step(&mut self, now_ns: u64) -> Option<Told> {
        if self.over || !self.way.step(now_ns) {
            return None;
        }
        self.over = true;
        Some(match (self.home, self.taken_back) {
            (false, _) => Told::Arrived,
            (true, false) => Told::Left,
            (true, true) => Told::TakenBack,
        })
    }
}

/// The views of the screens, each by its screen's name: a screen has one at
/// a time, from the first [`Scenes::commit`] until the windows are in their
/// own places.
#[derive(Debug)]
pub struct Scenes<W> {
    views: BTreeMap<String, View<W>>,
    /// What became of them, which desktopd is told next.
    told: Vec<(String, Told)>,
}

impl<W> Default for Scenes<W> {
    fn default() -> Scenes<W> {
        Scenes { views: BTreeMap::new(), told: Vec::new() }
    }
}

impl<W: Clone + PartialEq> Scenes<W> {
    /// Has the windows of the screen named `screen`, which are `windows`, go
    /// on `way` from where they are to where `asked` has them.
    pub fn commit(&mut self, screen: &str, asked: &Asked<W>, way: Way, windows: &[Own<W>]) {
        let goal = |own: &Own<W>| {
            let target = asked.targets.iter().find(|target| target.window == own.window);
            target.map_or(Goal::Nowhere, |target| Goal::Within(target.within, target.strength))
        };
        let goals: Vec<Goal> = windows.iter().map(goal).collect();
        let view = self.views.entry(screen.to_owned()).or_insert_with(View::new);
        view.turn(way, false, asked.ground, windows, &goals);
        view.front.clone_from(&asked.front);
    }

    /// Has them go on `way` to their own places. A screen with no view has
    /// left it already.
    pub fn leave(&mut self, screen: &str, way: Way, windows: &[Own<W>]) {
        let Some(view) = self.views.get_mut(screen) else {
            self.told.push((screen.to_owned(), Told::Left));
            return;
        };
        view.go_home(way, windows);
    }

    /// Fingers have hold of the windows, and have them at `share` of the
    /// present way, of 1.
    pub fn follow(&mut self, screen: &str, share: f64) {
        if let Some(view) = self.views.get_mut(screen).filter(|view| !view.over) {
            view.way.follow(share);
        }
    }

    /// The fingers let go: the windows go on by themselves, or `on` not, back
    /// to where they were, in what is left of the time.
    pub fn let_go(&mut self, screen: &str, on: bool, windows: &[Own<W>]) {
        if let Some(view) = self.views.get_mut(screen).filter(|view| !view.way.runs()) {
            view.let_go(on, windows);
        }
    }

    /// The windows of `screen` are in their own places at once, and nothing
    /// more is told of its view.
    pub fn end(&mut self, screen: &str) {
        self.views.remove(screen);
        self.told.retain(|(of, _)| of != screen);
    }

    /// It is `now_ns`. Returns whether any window goes on by itself, and is
    /// due another frame.
    pub fn step(&mut self, now_ns: u64) -> bool {
        for (screen, view) in &mut self.views {
            self.told.extend(view.step(now_ns).map(|told| (screen.clone(), told)));
        }
        self.views.retain(|_, view| !(view.over && view.home));
        self.views.values().any(|view| !view.over && view.way.runs())
    }

    /// What became of the views since this was last asked, by the screens'
    /// names.
    pub fn take_told(&mut self) -> Vec<(String, Told)> {
        core::mem::take(&mut self.told)
    }

    /// Whether a view has the windows of `screen`.
    pub fn lives(&self, screen: &str) -> bool {
        self.views.contains_key(screen)
    }

    /// The screens that have one, by their names.
    pub fn screens(&self) -> impl Iterator<Item = &String> {
        self.views.keys()
    }

    /// Whether any screen has one.
    pub fn any(&self) -> bool {
        !self.views.is_empty()
    }

    /// Whether the windows of `screen` move.
    pub fn moves(&self, screen: &str) -> bool {
        self.views.get(screen).is_some_and(|view| !view.over)
    }

    /// Whether `screen` has a view whose windows are not on their way home.
    pub fn is_open(&self, screen: &str) -> bool {
        self.views.get(screen).is_some_and(|view| !view.home)
    }

    /// Whether the windows of `screen` are on their way home because fingers
    /// took its view back.
    pub fn is_taken_back(&self, screen: &str) -> bool {
        self.views.get(screen).is_some_and(|view| view.taken_back)
    }

    /// Where the window `own` of `screen` shows, if it does. The screen has a
    /// view.
    pub fn pose(&self, screen: &str, own: &Own<W>) -> Option<Pose> {
        let pose = self.views.get(screen)?.pose(own);
        (pose.strength > 0.0).then_some(pose)
    }

    /// The window that is over the others of `screen`.
    pub fn front(&self, screen: &str) -> Option<&W> {
        self.views.get(screen)?.front.as_ref()
    }

    /// How much shows of what lies behind the windows of `screen`, of 1.
    pub fn ground(&self, screen: &str) -> f64 {
        self.level(screen, |view| view.ground)
    }

    /// How much shows on `screen` of the windows that reach onto it from
    /// another, of 1.
    pub fn others(&self, screen: &str) -> f64 {
        self.level(screen, |view| view.others)
    }

    fn level(&self, screen: &str, of: impl Fn(&View<W>) -> Level) -> f64 {
        self.views.get(screen).map_or(1.0, |view| {
            let share = if view.over { 1.0 } else { view.way.share() };
            let level = of(view);
            between(level.from, level.to, share)
        })
    }

    /// The way of `screen`'s view, while its windows move.
    pub fn way(&self, screen: &str) -> Option<&Way> {
        self.views.get(screen).filter(|view| !view.over).map(|view| &view.way)
    }
}

#[cfg(test)]
mod tests;
