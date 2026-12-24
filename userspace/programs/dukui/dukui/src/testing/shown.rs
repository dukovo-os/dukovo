// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A preview that stands still in a [`TestApp`], shown with what
//! `dukovo preview` or `dukovo check` asks for: its picture, in its frame.
//! What is wrong with it is in `testing/drawn.rs`.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dukui_host::shown::{Clock, Shown};
use dukui_host::{Drawn, Still};
use dukui_render::golden;
use dukui_render::tiles::{CallingThread, Renderer};

use super::{Direction, TestApp};
use crate::window_tree::env::Shared;
use crate::{App, DateTime};

/// How long a preview may take to come to rest.
const REST_MOST: Duration = Duration::from_secs(5);

impl TestApp {
    /// `app` shown with `shown` and at rest, with what `shared` has, and
    /// `home` as the folder its choosers begin in; and what still went on in
    /// it after five seconds, if it does not come to rest. A task that only
    /// waits, such as for a server, leaves it at rest.
    ///
    /// # Panics
    ///
    /// When the app panics.
    pub(crate) fn preview(
        app: App,
        shown: &Shown,
        shared: Shared,
        home: PathBuf,
    ) -> (TestApp, Option<String>) {
        let mut test = TestApp::new(app);
        test.settle_most = REST_MOST;
        test.idle = Some(0);
        test.look = shown.look();
        test.scale = shown.scale;
        test.shared = Some(shared);
        test.clock.set(match &shown.clock {
            Clock::Now => DateTime::now(),
            Clock::From(instant) => match instant.parse() {
                Ok(instant) => instant,
                Err(error) => panic!("{instant} is no time: {error}"),
            },
        });
        let with = shown.clone();
        test.ready = Some(Box::new(move |host| {
            host.runtime_mut().keep_choosers_within(home);
            crate::preview::allow(host, &with);
        }));
        test.direction = shown.right_to_left.map(|right_to_left| {
            if right_to_left { Direction::RightToLeft } else { Direction::LeftToRight }
        });
        test.start();
        match shown.size {
            Some(size) => test.size = (size.width, size.height),
            // It stays as large as the app opened it.
            None => {
                let size = test.engine().host.shown().size();
                test.size = (size.width, size.height);
            }
        }
        test.give_look();
        let restless = test.settle_and_play_out(REST_MOST).err();
        (test, restless)
    }

    /// Whether the app still runs, with its window open.
    pub(crate) fn is_open(&self) -> bool {
        let host = &self.engine().host;
        host.is_running() && !host.is_leaving()
    }

    /// The window in its frame over the wallpaper, with what it opened over
    /// itself, its title in the fonts below `fonts`.
    ///
    /// # Errors
    ///
    /// When it has no picture, as one that is too large.
    pub(crate) fn still(&mut self, fonts: Option<&Path>) -> io::Result<Still> {
        // A list's rows are in the picture, where the render thread would
        // composite them from layers of their own.
        self.engine_mut().host.draw_flat(true);
        let (scene, size) = self.scene();
        let host = &self.engine().host;
        let surfaces = host.shown().surface_scenes();
        let title = host.platform().title(host.shown().window()).unwrap_or_default().to_owned();
        let renderer = Renderer::new();
        let window = golden::draw(&scene, size.0, size.1, &renderer, &CallingThread);
        #[expect(clippy::cast_possible_truncation, reason = "a place in a picture")]
        let pixel = |logical: f64| (logical * scene.scale()).round() as i32;
        let over: Vec<_> = surfaces
            .iter()
            .map(|(scene, place)| {
                let (width, height) = (place.width(), place.height());
                let picture = golden::draw(scene, width, height, &renderer, &CallingThread);
                (picture, (pixel(place.left()), pixel(place.top())))
            })
            .collect();
        let over: Vec<_> = over.iter().map(|(picture, at)| (drawn(picture), *at)).collect();
        Still::framed(&title, drawn(&window), &over, (&self.look, self.scale), fonts)
    }
}

fn drawn(picture: &golden::Picture) -> Drawn<'_> {
    let (width, height) = (picture.width.into(), picture.height.into());
    Drawn { width, height, pixels: &picture.data }
}
