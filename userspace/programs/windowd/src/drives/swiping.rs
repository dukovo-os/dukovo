// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A swipe of three or four fingers while it goes on, where desktopd takes
//! the desktop's keys.
//!
//! What a swipe is for is settled as it begins and stays so until the fingers
//! lift, whatever they do and whatever opens meanwhile ([`Goes`]). The way
//! begins at 0 where the fingers are first a swipe, and is at 1 twice as far
//! as the touchpad arms one: half of it is where a swipe acts without
//! desktopd. Fingers that lift past half of the way finish it, and so does a
//! flick; others take it back, and so do more fingers that land and a button.
//!
//! A view is desktopd's, which is asked for it as the swipe begins, so that
//! there is something to follow the fingers. It may be there late, or after
//! the fingers have lifted: one that they finished comes by itself, and one
//! that they took back is taken back as it comes ([`Swipes::late`]).

use touchpad::{FLICK, SWIPE_BEGINS_AT, Toward};
use window_protocols::shell::{Key, SceneKind};

use crate::desktop_program::HUNG_NS;

/// What a swipe is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Goes {
    /// What it is for without desktopd, by its steps alone.
    AsEver,
    /// Nothing, and nobody hears of it.
    Nowhere,
    /// The windows one by one, by its steps: a held switch
    /// ([`super::switching`]). `began` is whether it chose one.
    Windows {
        /// See there.
        began: bool,
    },
    /// A view of the desktop's, which comes or goes.
    View {
        /// Which.
        kind: SceneKind,
        /// Whether it comes.
        comes: bool,
        /// Whether desktopd was asked for it as the swipe began, and the
        /// windows follow the fingers: else it is asked at the end.
        follows: bool,
        /// Whether windows followed.
        met: bool,
    },
    /// The desk is cleared of its windows.
    Clears,
    /// The windows that clearing the desk took off it come back.
    Uncovers,
    /// The desktop beside the one that shows.
    Desk {
        /// The screen, by its name.
        screen: String,
        /// Whether to the one before.
        back: bool,
        /// Whether the desktops follow the fingers.
        follows: bool,
    },
}

/// The desktop as a swipe begins.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Whether desktopd takes the desktop's keys, and the window manager has
    /// nothing of its own for the fingers.
    pub takes: bool,
    /// Whether a window fills its screen that has the pointer to itself.
    pub kept: bool,
    /// Whether a switch between the windows is held already.
    pub switches: bool,
    /// Whether windows are off the desk since it was cleared.
    pub cleared: bool,
    /// The view of the desktop's that is open.
    pub view: Option<SceneKind>,
    /// Whether nothing is to move on the desktop.
    pub still: bool,
    /// Whether there is a window for Spread to show.
    pub windows: bool,
    /// The screen whose desktops the fingers change, by its name.
    pub screen: String,
    /// Whether a view has the windows of that screen.
    pub viewed: bool,
}

/// What is to be done for a swipe.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// desktopd is sent this key. With `answered`, windowd does what it can
    /// for it itself if desktopd does not read it.
    Send {
        /// See there.
        key: Key,
        /// See there.
        answered: bool,
    },
    /// desktopd was sent this key before, and is to have read it.
    Await(Key),
    /// The windows of a view of this kind, which comes or not, are so far on
    /// their way.
    Follow(SceneKind, bool, f64),
    /// The fingers let go of them: they go on, or back.
    LetGo(SceneKind, bool),
    /// The desk is cleared.
    Clear,
    /// It is uncovered.
    Uncover,
    /// The desktops of this screen are off their place by this share of it,
    /// to the left for the next to come in, or less than 0 for the one before.
    FollowDesks(String, f64),
    /// The fingers let go of them: the one that comes in shows, or not.
    LetGoOfDesks(String, bool),
    /// The next desktop shows, or the one before, all at once.
    StepDesk {
        /// Whether the one before.
        back: bool,
    },
}

/// The swipe that goes on.
#[derive(Debug)]
struct Swipe {
    goes: Goes,
    /// How far it is on its way, from 0 to 1.
    at: f64,
}

/// A view that the fingers took back before it was there.
#[derive(Clone, Copy, Debug)]
struct Late {
    kind: SceneKind,
    /// Whether it was to come, or to go.
    comes: bool,
    /// Until when it is taken back.
    until_ns: u64,
}

/// The swipes of three and four fingers.
#[derive(Debug, Default)]
pub struct Swipes {
    now: Option<Swipe>,
    late: Option<Late>,
}

/// How far on its way a swipe is that has gone `share` of the way that arms
/// it.
fn on_its_way(share: f64) -> f64 {
    let at = (share - SWIPE_BEGINS_AT) / (2.0 * (1.0 - SWIPE_BEGINS_AT));
    if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.0 }
}

/// The key that opens or closes a view of `kind`.
fn key_of(kind: SceneKind) -> Key {
    match kind {
        SceneKind::Spread => Key::Spread,
        SceneKind::Overview => Key::Overview,
    }
}

/// What a swipe of `fingers` fingers `toward` a side is for on the desktop as
/// it is `found`.
fn goes(fingers: usize, toward: Toward, found: Found) -> Goes {
    if found.kept {
        return Goes::Nowhere;
    }
    if !found.takes {
        return Goes::AsEver;
    }
    let (spread, overview) = (SceneKind::Spread, SceneKind::Overview);
    let view = |kind, comes| {
        // A Spread of nothing moves nothing.
        let any = found.windows || !comes || kind == overview;
        Goes::View { kind, comes, follows: any && !found.still, met: false }
    };
    match (fingers, toward) {
        (3, Toward::Left | Toward::Right) if found.switches => Goes::Nowhere,
        (3, Toward::Left | Toward::Right) => Goes::Windows { began: false },
        // Up brings back what down cleared, and down closes what up opened:
        // one swipe never does both.
        (3, Toward::Up) if found.cleared => Goes::Uncovers,
        (3, Toward::Up) if found.view != Some(spread) => view(spread, true),
        (3, Toward::Down) if found.view == Some(spread) => view(spread, false),
        (3, Toward::Down) if found.view.is_none() => Goes::Clears,
        (4, Toward::Up) if found.view != Some(overview) => view(overview, true),
        (4, Toward::Down) if found.view == Some(overview) => view(overview, false),
        (4, Toward::Left | Toward::Right) => Goes::Desk {
            screen: found.screen,
            back: toward == Toward::Right,
            follows: !found.still && !found.viewed,
        },
        _ => Goes::Nowhere,
    }
}

impl Swipe {
    /// What has the desktop be as far as the fingers are.
    fn follow(&self) -> Option<Do> {
        match &self.goes {
            Goes::View { kind, comes, follows: true, .. } => {
                Some(Do::Follow(*kind, *comes, self.at))
            }
            Goes::Desk { screen, back, follows: true } => {
                let share = if *back { -self.at } else { self.at };
                Some(Do::FollowDesks(screen.clone(), share))
            }
            _ => None,
        }
    }
}

impl Swipes {
    /// `fingers` fingers have gone `share` of the way that arms a swipe
    /// `toward` a side. The first word of a swipe settles what it is for, by
    /// what is `found` then.
    pub fn moved(
        &mut self,
        (fingers, toward): (usize, Toward),
        share: f64,
        found: impl FnOnce() -> Found,
    ) -> Vec<Do> {
        let mut done = Vec::new();
        let now = self.now.get_or_insert_with(|| {
            let goes = goes(fingers, toward, found());
            if let Goes::View { kind, follows: true, .. } = &goes {
                done.push(Do::Send { key: key_of(*kind), answered: false });
            }
            Swipe { goes, at: 0.0 }
        });
        if !done.is_empty() {
            self.late = None;
        }
        now.at = on_its_way(share);
        done.extend(now.follow());
        done
    }

    /// Whether a swipe goes on that is for something of desktopd's.
    pub fn goes_on(&self) -> bool {
        let goes = self.goes();
        goes.is_some_and(|goes| !matches!(goes, Goes::AsEver | Goes::Nowhere))
    }

    /// What the swipe that goes on is for.
    pub fn goes(&self) -> Option<&Goes> {
        self.now.as_ref().map(|now| &now.goes)
    }

    /// The swipe through the windows chose one: what it does from here on is
    /// for the switch that it holds.
    pub fn chose(&mut self) {
        if let Some(Swipe { goes: Goes::Windows { began }, .. }) = &mut self.now {
            *began = true;
        }
    }

    /// Windows of the view that the fingers drive are there, and follow them.
    pub fn meets(&mut self) {
        if let Some(Swipe { goes: Goes::View { met, .. }, .. }) = &mut self.now {
            *met = true;
        }
    }

    /// How far on their way the windows of a view are that comes to be there
    /// now, and whether that view comes or goes.
    pub fn follows(&self) -> Option<(SceneKind, bool, f64)> {
        match self.now.as_ref()? {
            Swipe { goes: Goes::View { kind, comes, follows: true, .. }, at } => {
                Some((*kind, *comes, *at))
            }
            _ => None,
        }
    }

    /// The swipe is over at `now_ns`, `share` of the way that arms one along.
    /// The fingers went at `speed` as they lifted; none is said if they did
    /// not lift.
    pub fn ended(&mut self, share: f64, speed: Option<f64>, now_ns: u64) -> Vec<Do> {
        let Some(mut now) = self.now.take() else { return Vec::new() };
        now.at = on_its_way(share);
        let on = speed.is_some_and(|speed| speed >= FLICK || (now.at > 0.5 && speed > -FLICK));
        self.finish(now, on, now_ns)
    }

    /// Does the end of the swipe `now`, which the fingers finished if `on`.
    fn finish(&mut self, now: Swipe, on: bool, now_ns: u64) -> Vec<Do> {
        match now.goes {
            Goes::AsEver | Goes::Nowhere | Goes::Windows { .. } => Vec::new(),
            Goes::Clears if on => vec![Do::Clear],
            Goes::Uncovers if on => vec![Do::Uncover],
            Goes::Clears | Goes::Uncovers => Vec::new(),
            Goes::Desk { screen, follows: true, .. } => vec![Do::LetGoOfDesks(screen, on)],
            Goes::Desk { back, .. } if on => vec![Do::StepDesk { back }],
            Goes::Desk { .. } => Vec::new(),
            Goes::View { kind, follows: false, .. } if on => {
                vec![Do::Send { key: key_of(kind), answered: true }]
            }
            Goes::View { follows: false, .. } => Vec::new(),
            Goes::View { kind, met: true, .. } if on => vec![Do::LetGo(kind, true)],
            Goes::View { kind, comes: true, .. } if on => vec![Do::Await(key_of(kind))],
            Goes::View { .. } if on => Vec::new(),
            Goes::View { kind, comes, met, .. } => {
                // The view of another screen may come yet.
                if comes || !met {
                    let until_ns = now_ns.saturating_add(HUNG_NS);
                    self.late = Some(Late { kind, comes, until_ns });
                }
                if met { taken_back(kind, comes) } else { Vec::new() }
            }
        }
    }

    /// The swipe is over at `now_ns` for another reason than the fingers: what
    /// followed them goes back, and what they still do is for nothing.
    pub fn stop(&mut self, now_ns: u64) -> Vec<Do> {
        let Some(now) = &mut self.now else { return Vec::new() };
        let goes = core::mem::replace(&mut now.goes, Goes::Nowhere);
        let at = now.at;
        self.finish(Swipe { goes, at }, false, now_ns)
    }

    /// Nothing is known of the fingers any more: those that swipe from here on
    /// begin anew.
    pub fn forget(&mut self, now_ns: u64) -> Vec<Do> {
        let done = self.stop(now_ns);
        self.now = None;
        done
    }

    /// The person asked for a view by other means, which is not to be taken
    /// back.
    pub fn asked_otherwise(&mut self) {
        self.late = None;
    }

    /// The view that is taken back once it is there, at `now_ns`: its kind,
    /// and whether it was to come or to go.
    pub fn late(&self, now_ns: u64) -> Option<(SceneKind, bool)> {
        let late = self.late.filter(|late| now_ns < late.until_ns)?;
        Some((late.kind, late.comes))
    }

    /// That view is there: what takes it back.
    pub fn takes_back(&mut self) -> Vec<Do> {
        let Some(Late { kind, comes, .. }) = self.late else { return Vec::new() };
        // One that was to go is asked for once, and one that was to come may
        // come on each screen by itself.
        if !comes {
            self.late = None;
        }
        taken_back(kind, comes)
    }
}

/// What takes back a view of `kind` that was to come, or to go: desktopd,
/// which took it for closed, is to have it open again.
fn taken_back(kind: SceneKind, comes: bool) -> Vec<Do> {
    let mut done = vec![Do::LetGo(kind, false)];
    if !comes {
        done.push(Do::Send { key: key_of(kind), answered: false });
    }
    done
}

#[cfg(test)]
mod tests;
