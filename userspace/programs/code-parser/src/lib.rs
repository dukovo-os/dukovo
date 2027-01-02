// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What code-parser(8) does with the texts of one app (ADR 1358): it keeps
//! a tree of each with tree-sitter, brings the tree up to date with each
//! edit, and says of a part of the text what its words are ([`colors`]), of
//! the whole what can be folded ([`folds`]), which lists ([`structure`]) and
//! names ([`names`]) it has, and of a place what is around it ([`around`]).
//!
//! What a person opens may come from anybody, and tree-sitter and its
//! grammars are C. So nothing here has more than the text and a socket to
//! the app, and each part of the work ends: a parse and a look at a tree
//! stop when their time is over, and what they give has the bounds of
//! `dukui_code_protocol`. The memory is bounded from outside, by the domain
//! that coded(8) starts this process in.
//!
//! [`serve::serve`] is where to begin: it hears the app and works, at what
//! a [`session::Session`] holds. What a language is made of is in [`syntax`] and in
//! the files of `grammars/`: a word in the wrong color is wrong there. What
//! its lists and names are is in [`tables`].

#![forbid(unsafe_code)]

mod around;
mod colors;
pub mod document;
mod folds;
mod island;
mod log;
mod names;
pub mod serve;
pub mod session;
mod structure;
pub mod syntax;
mod tables;
#[cfg(test)]
mod testing;
pub mod text;
pub mod walk;
