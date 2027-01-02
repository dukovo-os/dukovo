// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a window is, as the page in it reads it: an app of Installed apps, a
//! kind of Permissions. Each window has its own, so that two on one page show
//! each what the person went to there; the settings themselves are the
//! [`Store`](crate::store::Store)'s, which every window has in common.
//!
//! The page goes elsewhere on itself by [`Go::Its`], and the window by
//! [`Go::To`]. Each reads what the other said, so that Back leads through the
//! places of a page too.

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands};

/// Where a window is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Place {
    page: &'static str,
    its: Option<String>,
    goes: u64,
}

impl Place {
    /// What of the page `page` is to show, if the window is there: none for
    /// all of it.
    pub(crate) fn on(&self, page: &str) -> Option<Option<&str>> {
        (self.page == page).then_some(self.its.as_deref())
    }

    /// How often the window went anywhere: a page that is told to show what it
    /// shows already goes to the row that was named with it once more.
    pub(crate) fn goes(&self) -> u64 {
        self.goes
    }
}

/// Goes somewhere.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Go {
    /// To the page with this ID, and to this of it.
    To(&'static str, Option<String>),
    /// To this of the page that shows.
    Its(Option<String>),
}

impl Commands for Go {
    fn id(&self) -> &'static str {
        match self {
            Go::To(..) => "place.to",
            Go::Its(_) => "place.its",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for Go {
    type Model = Place;
}

impl Model for Place {
    type Command = Go;

    fn run(&mut self, command: Go, _cx: &mut ModelCx<Place>) {
        self.goes += 1;
        match command {
            Go::To(page, its) => (self.page, self.its) = (page, its),
            Go::Its(its) => self.its = its,
        }
    }
}
