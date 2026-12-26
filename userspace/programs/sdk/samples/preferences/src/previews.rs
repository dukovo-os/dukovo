//! The app in the states a person sees it in, for `dukovo preview` and
//! `dukovo check`.

use super::*;

/// The app with `glasses` counted.
fn counted(glasses: u32) -> App {
    app().window(move || Water {
        glasses,
        ..Water::new()
    })
}

#[dukui::preview]
fn no_glasses() -> App {
    counted(0)
}

#[dukui::preview(page)]
fn half_of_the_goal() -> App {
    counted(4)
}

#[dukui::preview]
fn more_than_the_goal() -> App {
    counted(12)
}

#[dukui::preview(page)]
fn the_preferences() -> App {
    app().window(PrefsWindow::new)
}
