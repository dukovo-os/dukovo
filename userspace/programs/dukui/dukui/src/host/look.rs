// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's look as a window's environment: the tokens of the scheme
//! that shows, as windowd resolved them, and the built-in theme's tokens
//! of the other two for `.scheme(..)` regions; the text size; the reading
//! direction of the person's first language; and the desktop style,
//! Horizon until the look carries one.
//!
//! Tokens windowd gives that do not read are refused whole, logged once
//! for each look, and the built-in theme's for that scheme stand in.

use std::rc::Rc;

use dukui_platform::Look;
use dukui_tokens::Resolved;

use crate::keymap::Keymap;
use crate::log;
use crate::style::Scheme;
use crate::time::settings;
use crate::window_tree::env::{Env, Shared};

/// The environment of a window at `scale` device pixels a point, in
/// `look`, with `shared`'s shaper and icons, translated into the look's
/// languages.
pub(crate) fn env(look: &Look, scale: f64, shared: &mut Shared) -> Env {
    hold(look, shared);
    let mut env = Env::new(look.scheme, Rc::new(tokens(look)), shared);
    for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
        if scheme != look.scheme {
            env.add_scheme(scheme, Rc::new(built_in(scheme).clone()));
        }
    }
    env.scale = scale;
    let keys: Vec<(&str, Vec<&str>)> = (look.app_keys.iter())
        .map(|(id, keys)| (id.as_str(), keys.iter().map(String::as_str).collect()))
        .collect();
    env.keymap = Keymap::with_bindings(keys.iter().map(|(id, keys)| (*id, keys.as_slice())));
    env.window_color = look.window_color;
    env.text_size = text_size(look);
    env.reduce_motion = look.reduce_motion;
    env.reduce_transparency = look.reduce_transparency;
    crate::print::looks_as(&env);
    env
}

/// Has an app that has no window open yet speak, print and draw pictures as
/// its first window would.
pub(super) fn without_windows(look: &Look, shared: &mut Shared) {
    env(look, 1.0, shared);
}

/// Puts in place what `look` says of the languages, the formats and the
/// units, and what the person asks of motion and transparency.
pub(super) fn hold(look: &Look, shared: &mut Shared) {
    shared.set_languages(&look.languages);
    shared.set_formats(&look.formats);
    // As for the formats themselves, the first language says what they don't.
    let formats = Some(&look.formats).filter(|formats| !formats.is_empty());
    let formats = formats.or(look.languages.first()).map_or("", String::as_str);
    settings::report(formats, look.measurement, look.temperature);
    crate::system::set_accessibility(look.reduce_motion, look.reduce_transparency, text_size(look));
    // The window server's own bounds: a factor past ten would hold a
    // message up for good.
    crate::system::set_more_time(f64::from(look.reading_time.clamp(100, 1000)) / 100.0);
    crate::system::set_logical_cursor(look.logical_cursor);
}

/// How many times its own size text is in `look`, which has no size before
/// the window server gives one.
fn text_size(look: &Look) -> f64 {
    if look.text_size == 0 { 1.0 } else { f64::from(look.text_size) / 100.0 }
}

/// The tokens of the scheme that shows.
fn tokens(look: &Look) -> Resolved {
    if look.tokens.is_empty() {
        return built_in(look.scheme).clone();
    }
    Resolved::read(&look.tokens).unwrap_or_else(|refusal| {
        log::info(format_args!(
            "the desktop's tokens for its {:?} scheme do not read ({refusal}); the built-in \
             theme's are used",
            look.scheme
        ));
        built_in(look.scheme).clone()
    })
}

fn built_in(scheme: Scheme) -> &'static Resolved {
    match scheme {
        Scheme::Dark => Resolved::built_in(),
        Scheme::Light => Resolved::built_in_light(),
        Scheme::HighContrast => Resolved::built_in_high_contrast(),
    }
}

#[cfg(test)]
mod tests {
    use dukui_tokens::Token;

    use crate::window_tree::env::Direction;

    use super::*;

    #[test]
    fn the_look_gives_the_scheme_its_tokens_text_size_and_direction() {
        let mut shared = Shared::for_tests();
        let look = Look {
            scheme: Scheme::Light,
            text_size: 150,
            languages: vec!["he-IL".into(), "en-US".into()],
            ..Look::default()
        };
        let env = env(&look, 2.0, &mut shared);
        assert_eq!(env.scheme, Scheme::Light);
        assert_eq!(env.tokens().color(Token::Text), Resolved::built_in_light().color(Token::Text));
        assert_eq!(env.device_scale(), 3.0);
        assert_eq!(env.direction, Direction::RightToLeft);
        let (_, dark) = env.region(Scheme::Light, Scheme::Dark).unwrap();
        assert_eq!(dark, Resolved::built_in());
        assert!(env.region(Scheme::Light, Scheme::HighContrast).is_some());
    }

    #[test]
    fn tokens_that_do_not_read_give_way_to_the_built_in_theme() {
        let mut shared = Shared::for_tests();
        let look = Look { tokens: b"not tokens".to_vec(), ..Look::default() };
        let env = env(&look, 1.0, &mut shared);
        assert_eq!(env.tokens(), Resolved::built_in());
        assert_eq!(env.text_size, 1.0);
        assert_eq!(log::take().len(), 1);
    }
}
