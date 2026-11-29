// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test looks`: the program's part of the boot test of the
//! desktop's looks (windowd(1), LOOKS).
//!
//! The program shows one window. The host rests the pointer on buttons
//! of its frame, whose names then show in tips, and the program has the
//! desktop take one look after another: it writes the look into the
//! system's windowd.json and sends the desktop SIGUSR1, as
//! windowd.json(5) says to. At each step it says what the screen shows,
//! and the host compares the screen with that, pixel for pixel, drawn
//! in the same look.
//!
//! | Step | The host has just | The program has just |
//! |---|---|---|
//! | `shown` | started the desktop | shown its window |
//! | `named` | pressed the key, then put the pointer on the close button | |
//! | `hushed` | pressed the key, which takes the tip away | |
//! | `minimize` | pressed the key, then put the pointer on the minimize button | |
//! | `light` | pressed the key, then taken the pointer off the window | chosen the light scheme |
//! | `light-named` | pressed the key, then put the pointer on the close button | |
//! | `high-contrast` | pressed the key, then taken the pointer off the window | chosen the high contrast scheme |
//! | `duke` | pressed the key | chosen the dark scheme in the colour `duke`, as strong as it goes |
//! | `own` | pressed the key | chosen the light scheme in a colour of no name, faint |
//! | `plum` | pressed the key | written the theme [`THEME`] and chosen it, light, in its own colour |
//! | `glass` | pressed the key | chosen frames of glass, in the dark scheme |
//! | `glass-named` | pressed the key, then put the pointer on the close button | |
//! | `glass-light` | pressed the key, then taken the pointer off the window | chosen frames of glass in the light scheme, in the colour `fern` |
//! | `designed` | pressed the key | written settings that say nothing of the look |
//!
//! The host presses the key a step waits for before it moves the
//! pointer: a key that goes down takes a tip away, and none comes while
//! the pointer stays on the button.
//!
//! A program is not told the desktop's look. One that draws in a part
//! of its window's title bar is told the bar's tone (ADR 0876): after
//! each change the program shows a second window that asks for a part
//! of its bar, waits until that is told the tone of the look it chose,
//! and takes it away again. The step's line is said once the first
//! window is the one worked in again.
//!
//! `window-test looks alone` is what of this needs nobody at the
//! pointer or at the screen, for a machine in the lab: a person signed
//! in there has their own desktop take the same looks, by their own
//! settings file and a theme of their own, and is told each look's
//! tone. The files are left as they were found.

use std::path::{Path, PathBuf};
use std::time::Instant;

use display_pattern::said::{BUILT_IN_THEME, FrameButton, LookSaid, SchemeSaid, THEME};
use window_frame::theme::{Chosen, Scheme, Source};
use window_frame::{Button, Colour, Theme};
use window_test::{Client, Heard, Open, Outcome, ToneSaid};

use crate::windows::{Desk, FIRST, SETTINGS, TURN, reload, settle_at};
use crate::{PATIENCE, ensure};

/// The home folder the desktop is given where the program that starts
/// it has none, as when spark runs it: a theme of a person's own is
/// looked for below their home folder, and the system's themes cannot
/// be written to.
pub const HOME: &str = "/system/state/window-test";

/// Where a person's own settings and themes are below their home
/// folder (windowd.json(5), windowd-theme(5)).
const OWN_SETTINGS: &str = ".config/windowd.json";
const OWN_THEMES: &str = ".config/windowd/themes";

/// The size of the window that asks for a part of its title bar, and
/// the seed of its picture.
const SHARING: ((u32, u32), u32) = ((200, 120), 11);

/// The looks the program has the desktop take, each with its step.
fn looks() -> [(&'static str, LookSaid); 8] {
    let look = |theme: &str, scheme, colour: Option<&str>, intensity| LookSaid {
        theme: theme.to_owned(),
        scheme,
        colour: colour.map(str::to_owned),
        intensity,
        glass: false,
    };
    let glass =
        |scheme, colour| LookSaid { glass: true, ..look(BUILT_IN_THEME, scheme, colour, None) };
    [
        ("light", look(BUILT_IN_THEME, SchemeSaid::Light, None, None)),
        ("high-contrast", look(BUILT_IN_THEME, SchemeSaid::HighContrast, None, None)),
        ("duke", look(BUILT_IN_THEME, SchemeSaid::Dark, Some("duke"), Some(85))),
        ("own", look(BUILT_IN_THEME, SchemeSaid::Light, Some("#7A3FD0"), Some(20))),
        ("plum", look(THEME.0, SchemeSaid::Light, Some(THEME.0), None)),
        ("glass", glass(SchemeSaid::Dark, None)),
        ("glass-light", glass(SchemeSaid::Light, Some("fern"))),
        ("designed", LookSaid::default()),
    ]
}

/// The settings that have the desktop take `look`: every key a person
/// chose, and nothing of the look for the one the desktop starts in.
fn settings_of(look: &LookSaid) -> String {
    if *look == LookSaid::default() {
        return "{}\n".to_owned();
    }
    let mut keys = vec![
        format!("\"name\": \"{}\"", look.theme),
        format!("\"theme\": \"{}\"", look.scheme.word()),
    ];
    keys.extend(look.colour.iter().map(|colour| format!("\"colour\": \"{colour}\"")));
    keys.extend(look.intensity.iter().map(|intensity| format!("\"intensity\": {intensity}")));
    if look.glass {
        keys.push("\"frame\": \"glass\"".to_owned());
    }
    format!("{{\"look\": {{{}}}}}\n", keys.join(", "))
}

/// The theme of `look` and its scheme, as windowd reads them.
fn theme_of(look: &LookSaid) -> Outcome<(Theme, Scheme)> {
    let built_in = Source::built_in();
    let source = match look.theme.as_str() {
        BUILT_IN_THEME => built_in.clone(),
        name if name == THEME.0 => built_in.laid_over(THEME.1).0,
        name => return Err(format!("the program knows no theme named {name}")),
    };
    let scheme = Scheme::named(look.scheme.word()).ok_or("a scheme windowd has no name for")?;
    let chosen = source.chosen(scheme, look.colour.as_deref(), look.intensity);
    Ok((source.theme(Chosen { glass: look.glass, ..chosen }), scheme))
}

/// What a program that draws in its title bar is told of bars drawn
/// with `theme` in `scheme`.
fn tone_of(theme: &Theme, scheme: Scheme) -> ToneSaid {
    let number = |colour: Colour| {
        u32::from(colour.red) << 16 | u32::from(colour.green) << 8 | u32::from(colour.blue)
    };
    let (ground, words) = theme.bar_tone();
    let scheme = match scheme {
        Scheme::Dark => window_test::Scheme::Dark,
        Scheme::Light => window_test::Scheme::Light,
        Scheme::HighContrast => window_test::Scheme::HighContrast,
    };
    ToneSaid { scheme, ground: number(ground), words: number(words) }
}

/// Shows a second window that asks for a part of its title bar, waits
/// until the window server has told it `tone`, and takes it away. The
/// desk's own window is then the one worked in again, with the keys.
fn hears_tone(desk: &mut Desk, tone: ToneSaid) -> Outcome {
    let (size, seed) = SHARING;
    let mut sharing = Client::of_environment()?;
    sharing.open(Open { shares_bar: true, ..Open::default() })?;
    sharing.show(size, seed)?;
    desk.listen("the keyboard's going", |heard| *heard == Heard::Keyboard(false))?;
    let until = Instant::now() + PATIENCE;
    loop {
        let told = sharing.tone()?;
        if told == Some(tone) {
            break;
        }
        ensure(Instant::now() < until, || {
            format!("a title bar's tone is {told:?}, not {tone:?}, {PATIENCE:?} after SIGUSR1")
        })?;
        sharing.listen(TURN)?;
    }
    drop(sharing);
    desk.listen("the keyboard's coming back", |heard| *heard == Heard::Keyboard(true))?;
    desk.front().await_active(true)
}

/// Has the desktop take `look` by the settings file `settings`, and
/// waits until it has.
fn dress(desk: &mut Desk, look: LookSaid, settings: &Path) -> Outcome {
    let (theme, scheme) = theme_of(&look)?;
    settle_at(settings, &settings_of(&look))?;
    hears_tone(desk, tone_of(&theme, scheme))?;
    let ground = theme.ground;
    desk.look = Some((look, [ground.red, ground.green, ground.blue]));
    Ok(())
}

/// The home folder of whoever the desktop is.
fn home() -> Outcome<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    Ok(PathBuf::from(home.ok_or("HOME is not set")?))
}

/// Writes the program's theme among the themes of `folder`, which is
/// made if it is not there, and gives the theme's file.
fn write_theme(folder: &Path) -> Outcome<PathBuf> {
    std::fs::create_dir_all(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
    let theme = folder.join(format!("{}.toml", THEME.0));
    std::fs::write(&theme, THEME.1).map_err(|err| format!("{}: {err}", theme.display()))?;
    Ok(theme)
}

/// Goes through the steps.
pub fn run() -> Outcome {
    let screens = Client::of_environment()?.screens();
    let [screen] = &screens[..] else {
        return Err(format!("the steps are for one screen, and the desktop has {screens:?}"));
    };
    let mut desk = Desk::on(vec![screen.clone()]);
    desk.open(0, FIRST)?;
    desk.step("shown")?;

    // The host rests the pointer on the close button: it lights, and
    // its name shows under it.
    desk.front().hot = Some(FrameButton::Close);
    desk.tip = Some((Button::Close, "Close"));
    desk.step("named")?;

    // The key the step waited for took the tip away.
    desk.tip = None;
    desk.step("hushed")?;

    desk.front().hot = Some(FrameButton::Minimize);
    desk.tip = Some((Button::Minimize, "Minimize"));
    desk.step("minimize")?;

    // The pointer leaves the window, and the tip goes with it.
    desk.front().hot = None;
    desk.tip = None;
    write_theme(&home()?.join(OWN_THEMES))?;
    for (step, look) in looks() {
        dress(&mut desk, look, Path::new(SETTINGS))?;
        desk.step(step)?;
        if step == "light" || step == "glass" {
            // A tip in the light scheme has a shadow under it, and on
            // glass a soft one all around it, where the button under
            // the pointer glows onto its frame.
            desk.front().hot = Some(FrameButton::Close);
            desk.tip = Some((Button::Close, "Close"));
            desk.step(&format!("{step}-named"))?;
            desk.front().hot = None;
            desk.tip = None;
        }
    }
    desk.listen("the close button's asking", |heard| *heard == Heard::Close)
}

/// What needs nobody at the pointer or at the screen: the person's own
/// desktop takes each look by the person's own files, and a window
/// that asks for a part of its title bar is told each look's tone.
pub fn alone() -> Outcome {
    let home = home()?;
    let (settings, themes) = (home.join(OWN_SETTINGS), home.join(OWN_THEMES));
    let screens = Client::of_environment()?.screens();
    ensure(!screens.is_empty(), || "the desktop has no screen".to_owned())?;
    let mut desk = Desk::on(screens);
    desk.open(0, FIRST)?;
    // What the person's settings were is put back whatever happens:
    // a test that fails leaves the account's desktop as it found it.
    let were = std::fs::read(&settings).ok();
    let went = write_theme(&themes).and_then(|theme| {
        let went = looks().into_iter().try_for_each(|(_, look)| dress(&mut desk, look, &settings));
        let _ = std::fs::remove_file(theme);
        went
    });
    let back = match were {
        Some(were) => std::fs::write(&settings, were),
        None => std::fs::remove_file(&settings),
    };
    went?;
    back.map_err(|err| format!("{}: {err}", settings.display()))?;
    reload()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_looks_settings_have_what_was_chosen_and_nothing_else() {
        let [light, _, duke, own, plum, glass, fern, designed] =
            looks().map(|(_, look)| settings_of(&look));
        assert_eq!(light, "{\"look\": {\"name\": \"dukovo\", \"theme\": \"light\"}}\n");
        assert_eq!(
            duke,
            "{\"look\": {\"name\": \"dukovo\", \"theme\": \"dark\", \"colour\": \"duke\", \
             \"intensity\": 85}}\n"
        );
        assert!(own.contains("\"colour\": \"#7A3FD0\", \"intensity\": 20"), "{own}");
        assert!(plum.contains("\"name\": \"plum\"") && plum.contains("\"colour\": \"plum\""));
        assert_eq!(
            glass,
            "{\"look\": {\"name\": \"dukovo\", \"theme\": \"dark\", \"frame\": \"glass\"}}\n"
        );
        assert!(fern.contains("\"colour\": \"fern\", \"frame\": \"glass\""), "{fern}");
        assert_eq!(designed, "{}\n");
    }

    #[test]
    fn every_look_of_the_steps_is_a_theme_of_its_own_and_the_last_is_the_first() {
        let themes: Vec<(Theme, Scheme)> =
            looks().iter().map(|(_, look)| theme_of(look).unwrap()).collect();
        for (at, (theme, scheme)) in themes.iter().enumerate() {
            for (other, _) in &themes[..at] {
                assert_ne!(theme, other, "the look of step {}", looks()[at].0);
                assert_ne!(tone_of(theme, *scheme).ground, tone_of(other, *scheme).ground);
            }
        }
        assert_eq!(themes[7], (Theme::basic(), Scheme::Dark));
        // The two of glass are read for frames of glass.
        assert!(themes[5].0.pane.is_some() && themes[6].0.pane.is_some());
        assert!(themes[..5].iter().all(|(theme, _)| theme.pane.is_none()));
        // The file's own colour and its light desktop are in its theme.
        let (plum, _) = &themes[4];
        assert_eq!(plum.ground, Colour::rgb(0xe6_dce6));
        assert_ne!(plum.active.fill, themes[0].0.active.fill);
        assert!(theme_of(&LookSaid { theme: "dusk".into(), ..LookSaid::default() }).is_err());
    }
}
