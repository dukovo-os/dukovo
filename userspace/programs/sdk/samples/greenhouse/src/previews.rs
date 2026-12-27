//! Each page as a person sees it, for `dukovo preview` and `dukovo check`.
//! The rows are those of `previews/`: change a number there, save, and the
//! preview shows it.

use super::*;

#[dukui::preview(page)]
fn the_days() -> App {
    greenhouse(House::found(), Place::Days)
}

#[dukui::preview(page)]
fn the_beds() -> App {
    greenhouse(House::found(), Place::Beds)
}

#[dukui::preview]
fn no_beds() -> App {
    let house = House {
        beds: Vec::new(),
        ..House::found()
    };
    greenhouse(house, Place::Beds)
}

#[dukui::preview(page)]
fn the_settings() -> App {
    greenhouse(House::found(), Place::Settings)
}

#[dukui::preview]
fn the_help() -> App {
    greenhouse(House::found(), Place::Help)
}
