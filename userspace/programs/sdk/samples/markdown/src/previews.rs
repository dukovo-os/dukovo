//! The window in the states a person sees it in, for `dukovo preview` and
//! `dukovo check`.

use super::*;

#[dukui::preview]
fn a_new_page() -> Editor {
    Editor::new(Doc::new(Page::default()))
}

#[dukui::preview]
fn the_text_alone() -> Editor {
    Editor {
        shows_page: false,
        ..trip()
    }
}
