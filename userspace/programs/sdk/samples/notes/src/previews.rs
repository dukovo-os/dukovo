//! The window in the states a person sees it in, for `dukovo preview` and
//! `dukovo check`.

use super::*;

/// The window with these `notes`, the first the oldest, as it is once they
/// were read.
fn holding(notes: &[&str]) -> Notes {
    let notes: BTreeMap<u32, String> = (1..).zip(notes.iter().map(|&note| note.into())).collect();
    Notes {
        last: notes.keys().last().copied().unwrap_or(0),
        notes,
        loaded: true,
        ..Notes::default()
    }
}

const NOTES: [&str; 4] = [
    "Shopping\nmilk\neggs\na lemon",
    "Everything that has to be done before we can leave for the coast on Friday\nThe car",
    "",
    "Call the bakery",
];

#[dukui::preview]
fn no_notes() -> Notes {
    holding(&[])
}

#[dukui::preview(page)]
fn some_notes() -> Notes {
    holding(&NOTES)
}

#[dukui::preview(page)]
fn a_note_is_open() -> Notes {
    let mut notes = holding(&NOTES);
    notes.selection.select(1);
    notes
}

#[dukui::preview]
fn a_full_disk_and_a_note_that_is_no_text() -> Notes {
    let error = Some("no space left on the device".into());
    Notes {
        error,
        unread: 1,
        ..holding(&NOTES)
    }
}
