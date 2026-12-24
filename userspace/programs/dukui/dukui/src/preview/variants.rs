// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A preview beside itself in other themes, languages and sizes: each
//! variant is an app of its own on a thread of its own, shown by a
//! `TestApp` until it rests.

use std::any::Any;
use std::cell::RefCell;
use std::io::{self, Write as _};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Mutex, Once, PoisonError};
use std::thread;

use dukui_host::report::{Ask, Finding, Level, Listed, Seen, Told, Variant, stem};
use dukui_render::golden;

use super::stay::Stay;
use super::{named_fonts, shared};
use crate::App;
use crate::testing::TestApp;

/// The stack of a variant's thread, as large as a program's first.
const STACK: usize = 8 << 20;

/// Shows the preview in the variants `ask` has for it, and tells of each as
/// it begins and once it was seen.
///
/// # Errors
///
/// When a thread does not start. A variant that cannot be shown says why in
/// what was seen of it.
pub(super) fn answer(
    ask: &Ask,
    preview: &Listed,
    make: &(dyn Fn() -> App + Sync),
) -> io::Result<()> {
    let Some(places) = ask.previews.get(&preview.test) else { return Ok(()) };
    let waiting = Mutex::new(places.iter().filter_map(|place| ask.variants.get(*place)));
    let work = || {
        loop {
            // The lock is not held while a variant is shown.
            let next = waiting.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some(variant) = next else { return Ok(()) };
            let test = || preview.test.clone();
            tell(&Told::Begins { test: test(), variant: variant.name.clone() })?;
            tell(&Told::Seen { test: test(), seen: see(ask, preview, variant, make) })?;
        }
    };
    thread::scope(|scope| {
        let threads: Vec<_> = (0..ask.at_once.clamp(1, places.len().max(1)))
            .map(|_| {
                let named = thread::Builder::new().name(preview.name.clone()).stack_size(STACK);
                named.spawn_scoped(scope, work)
            })
            .collect::<io::Result<_>>()?;
        threads.into_iter().try_for_each(|thread| match thread.join() {
            Ok(told) => told,
            Err(panicked) => panic::resume_unwind(panicked),
        })
    })
}

/// Writes the line of `told`, whole, whatever the app writes beside it.
fn tell(told: &Told) -> io::Result<()> {
    writeln!(io::stdout().lock(), "{}", told.line()?)
}

/// Shows the preview in `variant`.
fn see(ask: &Ask, preview: &Listed, variant: &Variant, make: &(dyn Fn() -> App + Sync)) -> Seen {
    listen_for_panics();
    let shown = AssertUnwindSafe(|| show(ask, preview, variant, make));
    let (picture, findings, failed) = match panic::catch_unwind(shown) {
        Ok(Ok((picture, findings))) => (picture, findings, None),
        Ok(Err(error)) => (None, Vec::new(), Some(error.to_string())),
        Err(panicked) => (None, Vec::new(), Some(why(panicked.as_ref()))),
    };
    Seen { variant: variant.name.clone(), picture, findings, failed }
}

fn show(
    ask: &Ask,
    preview: &Listed,
    variant: &Variant,
    make: &(dyn Fn() -> App + Sync),
) -> io::Result<(Option<PathBuf>, Vec<Finding>)> {
    let stay = Stay::new()?;
    let app = make();
    let shared = shared(app.image_cache_size());
    let mut app = TestApp::preview(app, &variant.shown, shared, stay.home());
    let mut picture = None;
    if ask.pictures {
        let still = app.still(named_fonts().as_deref())?;
        let file = format!("{}-{}.png", stem(&preview.test), variant.name);
        golden::save(&ask.out.join(&file), (still.width, still.height), &still.pixels)?;
        picture = Some(PathBuf::from(file));
    }
    let wrong = if ask.findings { app.wrong() } else { Vec::new() };
    let findings = wrong.into_iter().map(|what| Finding {
        rule: "reader".to_owned(),
        level: Level::Error,
        short: what.clone(),
        what,
        place: None,
    });
    Ok((picture, findings.collect()))
}

thread_local! {
    /// Where the last panic of this thread was.
    static WHERE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Has each panic say where it was, which its payload does not.
fn listen_for_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let place = info.location().map(|at| format!("{}:{}", at.file(), at.line()));
            WHERE.set(place);
            before(info);
        }));
    });
}

/// What the panic of this thread that left `panicked` said, and where.
fn why(panicked: &(dyn Any + Send)) -> String {
    let said = panicked
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panicked.downcast_ref::<&str>().copied())
        .unwrap_or("it panicked");
    match WHERE.take() {
        Some(place) => format!("{place}: {said}"),
        None => said.to_owned(),
    }
}
