// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop has the person's settings file hold: what they chose
//! from a window's menu or by a key, and the screens as they were before a
//! change of them that was not kept (windowd.json(5), SCREENS).
//!
//! The file is written on a thread of its own (`settings::writer`), so what
//! is asked for in one turn of the window server's loop is settled in a later
//! one.

use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;

use crate::desktop::Desktop;
use crate::link::Link;
use crate::screens::Failed;
use crate::settings::{Edit, Files, OwnScreens, Settings, Written};

/// Has the person's file hold the screens as they were before a trial that
/// a window server before this one ended in. Done before the files are
/// read for the first time, so that the change is not laid again: nothing is
/// drawn yet, and it is waited for. Where the file cannot be written, the
/// screens are laid as they were all the same.
pub fn put_left_trial_back<L: Link>(desktop: &mut Desktop<L>, files: &mut Files)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    let Some(own) = desktop.trial_left() else { return };
    files.put_screens_back(own.clone());
    let made = files.finish().pop().map(|written| written.made);
    match made.unwrap_or_else(|| Err("it is not written yet".to_owned())) {
        Ok(()) => {
            eprintln!("desktop: the screens are put back: their last change was not kept");
            desktop.trial_settled();
        }
        Err(why) => {
            say_owed(&why);
            desktop.lay_trial_left(files.screens_with(&own), files.screens());
            desktop.trial_owes(own);
        }
    }
}

/// Says why the person's file does not have the screens that show.
fn say_owed(why: &str) {
    eprintln!("desktop: the screens are put back, but not in your file: {why}");
}

/// Has the desktop be as `settings` say, which `files` came to hold while
/// it runs. `before` is what the person's file had of the screens until
/// then.
///
/// # Errors
///
/// As [`Desktop::set`].
pub fn lay_changed<L: Link>(
    desktop: &mut Desktop<L>,
    files: &Files,
    settings: &Settings,
    before: OwnScreens,
    now_ns: u64,
) -> Result<(), Failed>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    if before != files.own_screens() {
        desktop.screens_chosen();
    }
    desktop.set_changed(settings, before, now_ns)
}

/// Has the person's file hold what they chose, and the screens that went
/// back, and settles what became of what it was to hold before. A choice that
/// cannot be kept holds until the settings are next read.
pub fn keep<L: Link>(desktop: &mut Desktop<L>, files: &mut Files)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    if let Some(own) = desktop.screens_put_back() {
        files.put_screens_back(own);
    }
    if let Some(screens) = desktop.screens_as_built() {
        let screens: Vec<_> = screens.iter().map(|(name, at)| (&**name, &**at)).collect();
        files.put_screens_back(files.own_screens().without(&screens));
    }
    for (app, lets) in desktop.chosen() {
        files.keep_app(app, lets);
    }
    for choice in desktop.chose() {
        files.keep_choice(choice);
    }
    let written = files.written();
    settle(desktop, files, written);
}

/// As [`keep`], as the desktop ends: what is under way is waited for.
pub fn finish<L: Link>(desktop: &mut Desktop<L>, files: &mut Files)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    keep(desktop, files);
    let written = files.finish();
    settle(desktop, files, written);
    if files.is_writing() {
        eprintln!("desktop: what was chosen last may not be in your file: it is not written yet");
    }
}

/// Says which of `written` is not in the person's file, and looks at the
/// screens that the files have now, where they were written.
fn settle<L: Link>(desktop: &mut Desktop<L>, files: &Files, written: Vec<Written>)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    let (mut went_back, mut owed, mut chosen) = (false, false, false);
    for Written { edit, made } in written {
        match (edit, made) {
            (Edit::Screens(_), Ok(())) => {
                went_back = true;
                desktop.trial_settled();
            }
            (Edit::Screens(own), Err(why)) => {
                owed = true;
                say_owed(&why);
                desktop.trial_owes(own);
            }
            (Edit::App { app, .. }, Err(why)) => {
                eprintln!("desktop: the choice for {app} is not kept: {why}");
            }
            (Edit::Choice(choice), Err(why)) => {
                eprintln!("desktop: `{}` is not kept: {why}", choice.name());
            }
            (Edit::Choice(choice), Ok(())) => chosen |= choice.group == "screens",
            (Edit::App { .. }, Ok(())) => {}
        }
    }
    // The person's own scale is beside the screens that went back.
    let changed = went_back || owed || (chosen && desktop.refuses_screens());
    if !changed {
        return;
    }
    if desktop.files_have_screens(files.screens()) && went_back {
        eprintln!(
            "desktop: {} has the change of the screens that went back: they stay as they are \
             until `screens` or `layouts` is another",
            files.system().display()
        );
    }
}
