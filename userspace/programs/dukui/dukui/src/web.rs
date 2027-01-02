// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Web content in an app: a page of its own bundle, one of a site it names,
//! or HTML it was given, as a letter's (section 22.9 of the design).
//!
//! The pages run in the system's web engine, in processes that have fewer
//! rights than the app itself. A [`WebSource`] says what a page may do, a
//! [`WebPage`] holds it, and [`web_view`] shows it.

mod clip;
mod command;
mod dragging;
pub(crate) mod engine;
mod error;
mod files;
mod input;
mod link;
mod menu;
pub(crate) mod news;
mod page;
mod painting;
mod person;
mod picture;
mod questions;
mod source;
#[cfg(any(test, feature = "testing"))]
pub(crate) mod stand_in;
mod store;
mod surface;
mod tree;
mod view;

pub use command::{Inside, WebCommand};
pub use error::WebError;
pub(crate) use link::{PageCall, PageCaller};
pub use page::{Find, PageState, WebPage};
pub use source::{RemotePictures, WebSource};
pub use store::{Clearing, WebStore};
pub(crate) use view::of_page;
#[cfg(test)]
mod bridge_tests;
#[cfg(test)]
mod view_tests;

pub use view::{Navigation, WebView, web_view};
