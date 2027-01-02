// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages are told of the person: how their desktop looks, their
//! languages and their time zone, as a browser of theirs would tell them.

use window_protocols::web::look;

use super::engine::{self, Person};
use crate::style::{Scheme, Token};
use crate::system::time_settings;
use crate::window_tree::env::{Env, Inherited};

impl Person {
    /// The person whose window has `env`. A region with a scheme of its own
    /// is the app's doing, so the pages follow the window's.
    fn of(env: &Env) -> Person {
        let bits = [
            (env.scheme != Scheme::Light, look::DARK),
            (env.scheme == Scheme::HighContrast, look::HIGH_CONTRAST),
            (env.reduce_motion, look::REDUCED_MOTION),
            (env.reduce_transparency, look::REDUCED_TRANSPARENCY),
        ];
        let accent = Inherited::root(env).tokens.color(Token::Accent);
        let languages: Vec<String> =
            env.translations.languages().iter().map(ToString::to_string).collect();
        Person {
            look: bits.into_iter().filter(|(is, _)| *is).fold(0, |all, (_, bit)| all | bit),
            accent: u32::from_be_bytes([0, accent.red, accent.green, accent.blue]),
            languages: languages.join(","),
            time_zone: time_settings().zone().name(),
        }
    }
}

/// Tells the engine how the desktop of the window with `env` looks. One that
/// was told the same does nothing.
pub(super) fn tell(env: &Env) {
    engine::of_app().set_person(Person::of(env));
}
