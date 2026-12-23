// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop has the person's settings file hold: what they chose
//! from a window's menu or by a key, and the screens as they were before a
//! change of them that was not kept (windowd.json(5), SCREENS).

use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;

use crate::desktop::Desktop;
use crate::link::Link;
use crate::screens::Failed;
use crate::settings::{Files, OwnScreens, Settings};

/// Has the person's file hold the screens as they were before a trial that
/// a window server before this one ended in. Done before the files are
/// read for the first time, so that the change is not laid again.
pub fn put_left_trial_back<L: Link>(desktop: &mut Desktop<L>, files: &mut Files)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    let Some(own) = desktop.trial_left() else { return };
    match files.put_screens_back(&own) {
        Ok(()) => {
            eprintln!("desktop: the screens are put back: their last change was not kept");
            desktop.trial_settled();
        }
        // The note stays, for the next start.
        Err(why) => eprintln!("desktop: the screens are not put back in your file: {why}"),
    }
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

/// Keeps what the person chose in their file, and the screens that went
/// back. A choice that cannot be kept holds until the settings are next
/// read.
pub fn keep<L: Link>(desktop: &mut Desktop<L>, files: &mut Files)
where
    PixmanRenderer: Bind<L::Pixels>,
{
    if let Some(own) = desktop.screens_put_back() {
        match files.put_screens_back(&own) {
            Ok(()) => desktop.trial_settled(),
            Err(why) => eprintln!("desktop: the screens are not put back in your file: {why}"),
        }
        if desktop.files_have_screens(files.screens()) {
            eprintln!(
                "desktop: {} has the change of the screens that went back: they stay as they are \
                 until `screens` or `layouts` is another",
                files.system().display()
            );
        }
    }
    for (app, lets) in desktop.chosen() {
        if let Err(why) = files.keep_app(&app, lets) {
            eprintln!("desktop: the choice for {app} is not kept: {why}");
        }
    }
    for choice in desktop.chose() {
        if let Err(why) = files.keep_choice(&choice) {
            eprintln!("desktop: `{}` is not kept: {why}", choice.name());
        } else if choice.group == "screens" && desktop.refuses_screens() {
            // The person's own scale, beside the screens that went back.
            desktop.files_have_screens(files.screens());
        }
    }
}
