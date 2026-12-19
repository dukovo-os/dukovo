// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sounds and haptics a `cx` records.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::{CxCore, ModelCx, TaskSeam};
use crate::chain::Chain;
use crate::feedback::{Feedback, Haptic, Sound};
use crate::ids::{Address, ModelId};
use crate::rng::Rng;
use crate::task::Inbox;
use crate::task::tasks::chain_priority;
use crate::{Attributes, Commands, Model, ModelCommands, Origin};

struct Player;

#[derive(Clone, Debug, PartialEq)]
struct Play;

impl Commands for Play {
    fn id(&self) -> &'static str {
        "player.play"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for Play {
    type Model = Player;
}

impl Model for Player {
    type Command = Play;

    fn run(&mut self, _: Play, _: &mut ModelCx<Player>) {}
}

fn core() -> CxCore {
    let chain = Arc::new(Chain::new(Origin::Person, "player.play", &Attributes::new()));
    let seam = TaskSeam {
        priority: chain_priority(&chain),
        inbox: Arc::new(Inbox::default()),
        life: Arc::new(AtomicBool::new(true)),
    };
    let now = "2026-12-12T12:00:00Z".parse().expect("an RFC 3339 instant");
    CxCore::new(Address::Model(ModelId::new()), chain, now, Rng::seeded(1), seam)
}

#[test]
fn sounds_and_haptics_are_recorded_in_the_order_they_are_asked_for() {
    let mut cx = ModelCx::<Player>::new(core());
    cx.play_sound(Sound::Done);
    cx.haptic(Haptic::Alignment);
    cx.play_sound(Sound::asset("chime"));
    assert_eq!(
        cx.into_core().feedback,
        [
            Feedback::Sound(Sound::Done),
            Feedback::Haptic(Haptic::Alignment),
            Feedback::Sound(Sound::asset("chime")),
        ]
    );
}

#[test]
fn a_fresh_core_has_asked_for_no_feedback() {
    assert!(core().feedback.is_empty());
}
