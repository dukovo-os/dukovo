// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's macros (sections 9, 25.1 and 25.5 of the design, ADR 1022). An
//! app reaches them through `dukui`, which re-exports each.
//!
//! Each macro checks at compile time what the design says it checks, and
//! says in its error what is wrong and how to fix it: a command's
//! attributes against each other and against the twelve identifiers its
//! `uses` may name, every message it names against the app's English
//! Fluent files (`i18n/en-US/*.ftl`), and every prefix against the names
//! DukUI keeps for itself (`interface/reserved.toml`). The expansion
//! functions take parsed input and return the tokens or the error, so
//! the unit tests check each error's words without compiling an app.

#![forbid(unsafe_code)]

mod arg;
mod commands;
mod common;
mod fluent;
mod queries;
mod reason;
// How a shortcut is written, which the window host reads from the same
// file.
#[path = "../../interface/shortcut.rs"]
mod shortcut;
// The rules for global shortcuts and controller buttons, which the
// commands folder's check in `dukui` applies from the same file.
#[path = "../../dukui/src/folder/keys.rs"]
mod keys;
mod text;

use proc_macro::TokenStream;

/// `#[derive(Commands)]` on an enum of commands (section 9.1).
#[proc_macro_derive(Commands, attributes(commands, command, value, arg))]
pub fn derive_commands(input: TokenStream) -> TokenStream {
    derive(input, commands::derive)
}

/// `#[derive(CommandArg)]` on a value a person, a script or a client can
/// give a command: an enum of plain variants, a record, or a newtype ID
/// (section 9.4).
#[proc_macro_derive(CommandArg)]
pub fn derive_command_arg(input: TokenStream) -> TokenStream {
    derive(input, arg::derive_command_arg)
}

/// `#[derive(QueryValue)]` on what a query answers with (section 9.12).
#[proc_macro_derive(QueryValue)]
pub fn derive_query_value(input: TokenStream) -> TokenStream {
    derive(input, arg::derive_query_value)
}

/// `#[derive(Reason)]` on an error a person may read (section 25.5).
#[proc_macro_derive(Reason, attributes(reason, source))]
pub fn derive_reason(input: TokenStream) -> TokenStream {
    derive(input, reason::derive)
}

/// `#[queries]` on an `impl` block of a model's, a component's or a
/// document type's queries (section 9.12).
#[proc_macro_attribute]
pub fn queries(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(queries::queries(attr.into(), item.into()))
}

/// `#[prompts]` on an `impl` block of the prompts an app offers clients
/// (section 9.13).
#[proc_macro_attribute]
pub fn prompts(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(queries::prompts(attr.into(), item.into()))
}

/// `t!("message-id", name = value, ..)`: a translated message, checked
/// against the app's English Fluent files (section 9.2).
#[proc_macro]
pub fn t(input: TokenStream) -> TokenStream {
    finish(text::t(input.into()))
}

/// `dukui::library!("acme-chat")` at a library crate's root (section 9.15).
#[proc_macro]
pub fn library(input: TokenStream) -> TokenStream {
    finish(text::library(input.into()))
}

fn derive(
    input: TokenStream,
    expand: fn(&syn::DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    finish(syn::parse(input).and_then(|input| expand(&input)))
}

fn finish(expanded: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    expanded.unwrap_or_else(syn::Error::into_compile_error).into()
}
