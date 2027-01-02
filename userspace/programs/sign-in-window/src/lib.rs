// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window in which a person signs in with another party's account for an
//! app (sign-in-window(1), ADR 1406).
//!
//! The app asks docd(8), and docd has the desktop start this program with the
//! number of the sign-in. The program asks docd what that is, shows the page
//! in a web engine that it runs for itself ([`engine`]), and tells docd the
//! address when the page goes back to the app. So the app has neither the
//! page nor the cookies, and the person sees whose page it is.
//!
//! The window is private: it is left out of pictures and recordings, and no
//! AI client reaches it. What the sites keep is this program's, one store
//! for the sign-ins of all apps, so that a person who signed in for one app
//! is known to the same site for the next.

#![forbid(unsafe_code)]

mod asker;
mod engine;
#[cfg(test)]
mod tests;
mod window;

use std::cell::OnceCell;
use std::time::Duration;

use dukui::prelude::*;
use dukui::{App, Url};
use file_kit::work::Docd;

use crate::engine::Engine;

/// Its ID among the programs.
const ID: &str = "org.dukovo.sign-in";
/// The scheme and the host of the link that it is started with.
const LINK: (&str, &str) = ("dukovo", "sign-in");
/// How long docd has to say what a sign-in is. It is on this computer.
const WAITS: Duration = Duration::from_secs(5);

/// What the windows share.
pub(crate) struct Common {
    pub(crate) docd: Docd,
    /// The person's home folder.
    home: String,
    /// The engine, once a page was shown; none where it could not start.
    engine: OnceCell<Option<Engine>>,
}

/// What reaches [`Common`]: nothing does.
#[derive(Commands)]
#[commands(model = Common)]
pub(crate) enum CommonCommand {}

impl Model for Common {
    type Command = CommonCommand;

    fn run(&mut self, command: CommonCommand, _cx: &mut ModelCx<Common>) {
        match command {}
    }
}

impl Common {
    fn new(docd: Docd, home: String) -> Common {
        Common { docd, home, engine: OnceCell::new() }
    }

    /// Has an engine there for the page that is about to open.
    fn starts_engine(&self) {
        self.engine.get_or_init(|| {
            Engine::start(ID, &self.home)
                .inspect_err(|why| eprintln!("sign-in-window: no web engine: {why}"))
                .ok()
        });
    }

    /// What the app with the bundle's ID `id` is called.
    pub(crate) fn name_of(&self, id: Option<&str>) -> Text {
        match id {
            Some(id) => {
                let name = asker::name(&self.home, id);
                Text::data(&dukui::format::file_name(name.as_deref().unwrap_or(id)))
            }
            None => t!("sign-in-some-program"),
        }
    }
}

/// Runs it until its last window is closed.
///
/// # Errors
///
/// When there is no desktop to open a window on.
pub fn launch() -> dukui::Result {
    let home = std::env::home_dir().and_then(|home| home.into_os_string().into_string().ok());
    let common = move || {
        let common =
            Common::new(Docd::of(sysapi::process::uid()), home.unwrap_or_else(|| "/".to_owned()));
        common.starts_engine();
        common
    };
    app(common).launch()
}

fn app(common: impl FnOnce() -> Common + 'static) -> App {
    App::new(ID)
        .model_with(common)
        .window(window::over)
        .opens_links(|link| window::of_number(number(link)?))
}

/// The number of the sign-in that `link` names.
fn number(link: &Url) -> Option<u64> {
    let is_ours = (link.scheme(), link.host()) == LINK;
    is_ours.then(|| link.path().trim_start_matches('/').parse().ok()).flatten()
}
