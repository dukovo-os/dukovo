// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desk's part in the slide show: when it waits, and the folder that is
//! read off the thread that draws.

use std::path::PathBuf;

use dukui::shell::ShellWindow;
use window_protocols::shell::state;

use super::*;
use crate::wallpaper::slides;

/// What reaches the desk of the slide show.
#[derive(Clone, Debug, PartialEq)]
pub enum SlidesCommand {
    /// The next picture may be due.
    Due,
    /// The pictures there are, or why they are not known.
    Listed(Result<Vec<settings_file::desktop::Picture>, String>),
}

impl Desk {
    /// Whether nobody sees a picture change, or the machine should not spend
    /// its battery on one.
    fn slides_wait(&self) -> bool {
        let on_battery = self.machine.battery.is_some_and(|battery| !battery.charge.on_mains);
        !self.shows()
            || on_battery
            || self.look.scheme == Scheme::HighContrast
            || self.screens.iter().all(|screen| self.is_covered(screen.id))
    }

    /// Whether a full-screen window covers `screen`.
    fn is_covered(&self, screen: ScreenId) -> bool {
        // Until the window server has told, a screen shows its first desktop.
        let shown = self.shown_desktop(screen).unwrap_or(0);
        let covers = |window: &ShellWindow| {
            window.screen == Some(screen)
                && window.is(state::FULLSCREEN)
                && !window.is(state::MINIMIZED)
                && (window.desktop == shown || window.is(state::EVERYWHERE))
        };
        self.list.windows.iter().any(covers)
    }

    /// The number of the desktop that `screen` shows, from 0.
    pub(super) fn shown_desktop(&self, screen: ScreenId) -> Option<u32> {
        let its = self.list.desktops.iter().find(|desktops| desktops.screen == screen);
        its.map(|desktops| desktops.shown)
    }

    /// Has the slide show know of what is around it now.
    pub(super) fn follow_slides(&mut self) {
        let settings = &self.settings().wallpaper;
        let mut settings = settings.clone();
        if self.plain {
            settings.slide_minutes = 0;
        }
        let waits = self.slides_wait();
        self.slides.follow(&settings, waits, self.now);
    }

    /// When the slide show is next to be looked at.
    pub(super) fn slides_due(&self) -> Option<DateTime> {
        self.slides.due().map(|due| self.clock.time_of(due, self.now))
    }

    pub(super) fn slides_command(&mut self, command: SlidesCommand, cx: &mut ModelCx<Desk>) {
        match command {
            SlidesCommand::Due => {
                if let Some(folder) = self.slides.ask(self.now) {
                    self.read_slides(folder, cx);
                }
            }
            SlidesCommand::Listed(listed) => {
                let why = listed.as_ref().err().map(String::as_str);
                if self.slides.says(why)
                    && let Some(why) = why
                {
                    log::say(&format!("the slide show has no pictures: {why}"));
                }
                let pictures = listed.unwrap_or_default();
                let chosen = self.settings().wallpaper.picture.clone();
                self.slides.listed(&pictures, &chosen);
                self.hang(cx);
            }
        }
    }

    fn read_slides(&self, folder: Option<PathBuf>, cx: &mut ModelCx<Desk>) {
        let system = self.places.wallpapers.clone();
        cx.spawn_blocking(
            move || {
                let of = folder.as_deref().unwrap_or(&system).display().to_string();
                let list = slides::list(folder.as_deref(), &system);
                match list {
                    Ok(pictures) if pictures.is_empty() => {
                        Err(format!("{of}: no picture is in it"))
                    }
                    list => list.map_err(|why| format!("{of}: {why}")),
                }
            },
            |listed| DeskCommand::Slides(SlidesCommand::Listed(listed)),
        );
    }
}
