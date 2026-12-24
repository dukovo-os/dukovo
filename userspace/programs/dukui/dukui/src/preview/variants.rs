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
use std::time::{Duration, Instant};

use dukui_host::report::{Ask, Finding, Level, Listed, Seen, Told, Variant, stem};
use dukui_render::golden;

use super::stay::Stay;
use super::{named_fonts, shared};
use crate::App;
use crate::inspector::check::Rule;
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
    let mut seen = Seen {
        variant: variant.name.clone(),
        picture: None,
        findings: Vec::new(),
        failed: None,
        opened: Duration::ZERO,
    };
    let shown = AssertUnwindSafe(|| show(ask, preview, variant, make, &mut seen));
    let failed = match panic::catch_unwind(shown) {
        Ok(shown) => shown.err().map(|error| error.to_string()),
        Err(panicked) => Some(why(panicked.as_ref())),
    };
    if failed.is_some() {
        // What was seen on the way there is of no use.
        (seen.picture, seen.findings) = (None, Vec::new());
    }
    Seen { failed, ..seen }
}

/// Opens the preview in `variant` and adds what is seen of it to `seen`.
fn show(
    ask: &Ask,
    preview: &Listed,
    variant: &Variant,
    make: &(dyn Fn() -> App + Sync),
    seen: &mut Seen,
) -> io::Result<()> {
    let stay = Stay::new(None)?;
    let began = Instant::now();
    let app = make();
    let shared = shared(app.image_cache_size());
    let (mut app, restless) = TestApp::preview(app, &variant.shown, shared, stay.home());
    if !app.is_open() {
        return Err(io::Error::other("the app closed its window by itself"));
    }
    // The scene is what the app gives; drawing it is the system's.
    drop(app.scene());
    seen.opened = began.elapsed();
    if ask.pictures {
        let still = app.still(named_fonts().as_deref())?;
        let file = format!("{}-{}.png", stem(&preview.test), variant.name);
        golden::save(&ask.out.join(&file), (still.width, still.height), &still.pixels)?;
        seen.picture = Some(PathBuf::from(file));
    }
    let rests = restless.is_none();
    // Whoever looks at the picture is told that it is one of many.
    seen.findings.extend(restless.map(|why| Finding {
        rule: Rule::Restless.name().to_owned(),
        level: Level::Error,
        what: format!("The window did not come to rest: {why}"),
        short: "it does not come to rest".to_owned(),
        place: None,
        made: None,
    }));
    if ask.findings {
        seen.findings.extend(app.wrong(&variant.shown, rests));
    }
    Ok(())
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
