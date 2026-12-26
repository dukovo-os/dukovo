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

mod allow;
mod arg;
mod commands;
mod common;
mod facts;
mod fluent;
mod kept;
mod machine_test;
mod preview;
mod queries;
mod reason;
mod settings;
// How a shortcut is written, which the window host reads from the same
// file.
#[path = "../../interface/shortcut.rs"]
mod shortcut;
// The rules for global shortcuts and controller buttons, which the
// commands folder's check in `dukui` applies from the same file.
#[path = "../../dukui/src/folder/keys.rs"]
mod keys;
mod stored;
mod text;
mod value;

use proc_macro::TokenStream;

/// Makes an enum the commands of a component or a model (section 9.1).
#[proc_macro_derive(Commands, attributes(commands, command, value, arg))]
pub fn derive_commands(input: TokenStream) -> TokenStream {
    derive(input, commands::derive)
}

/// Makes a type a value that a person, a script or a client can give a
/// command: an enum of plain variants, a record, or a newtype ID (section
/// 9.4).
///
/// It writes serde's `Serialize` and `Deserialize` too, with each field
/// and variant under its name in kebab case, so the type can be a field
/// of a stored model. It therefore derives neither of serde's traits and
/// takes no `#[serde(..)]` attribute: deriving them as well is refused as
/// "conflicting implementations".
#[proc_macro_derive(CommandArg)]
pub fn derive_command_arg(input: TokenStream) -> TokenStream {
    derive(input, arg::derive_command_arg)
}

/// Makes a type what a query answers with (section 9.12).
///
/// It writes serde's `Serialize` and `Deserialize` too, as
/// `#[derive(CommandArg)]` does, so the type derives neither.
#[proc_macro_derive(QueryValue)]
pub fn derive_query_value(input: TokenStream) -> TokenStream {
    derive(input, arg::derive_query_value)
}

/// Gives an error the sentence a person reads of it (section 25.5).
#[proc_macro_derive(Reason, attributes(reason, source))]
pub fn derive_reason(input: TokenStream) -> TokenStream {
    derive(input, reason::derive)
}

/// Makes a type a value that DukUI keeps between runs (sections 8.8 and
/// 21.1).
#[proc_macro_derive(Stored, attributes(stored))]
pub fn derive_stored(input: TokenStream) -> TokenStream {
    derive(input, stored::derive)
}

/// Makes a model of a set of plain settings (section 8.8): one command for each field, named after it, that sets
/// it, and the `impl Model`. The type derives `Stored` too, and each field
/// is a `CommandArg`.
///
/// `#[settings(prefix = "..")]` names the commands' prefix, and
/// `#[setting(..)]` on a field takes a command's attributes, such as
/// `range`, `shortcut` and `bind`, and `undo`, which makes a change an undo
/// step.
#[proc_macro_derive(Settings, attributes(settings, setting))]
pub fn derive_settings(input: TokenStream) -> TokenStream {
    derive(input, settings::derive)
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

/// `#[dukui::test(machine)]` on a test that wants a real Dukovo: `cargo
/// test` ignores it, and `dukovo test` runs it on a test machine, where its
/// argument, a `dukui::testing::MachineApp`, drives the app.
#[proc_macro_attribute]
pub fn test(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(machine_test::expand(attr.into(), item.into()))
}

/// `#[dukui::preview]` on a function that shows the app, or one component of
/// it, in a state you name: it returns an [`App`] or the component, made
/// with sample data as a test makes one. `dukovo preview` lists it and
/// shows it alive, in every theme, size and language, and `cargo test`
/// checks that it opens.
///
/// ```ignore
/// #[dukui::preview(golden, variants = Variants::SCHEMES)]
/// fn long_titles() -> App {
///     app().model(Library::of(sample::LONG_TITLES))
/// }
/// ```
///
/// - `name = ".."` is what the list calls it: without it, the function's
///   name as words.
/// - `golden` keeps its pictures in `tests/pictures/`, and a test fails
///   when it looks otherwise.
/// - `page` puts its picture on the page of the app that `dukovo publish`
///   makes, in the order of the code.
/// - `variants` are the looks whose pictures are kept, `dukui::testing`'s
///   `Variants`: the usual one alone without it.
///
/// It is compiled in debug builds and tests alone, and in no app that is
/// packed.
///
/// [`App`]: ../dukui/struct.App.html
#[proc_macro_attribute]
pub fn preview(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(preview::expand(attr.into(), item.into()))
}

/// `#[dukui::allow(contrast, reason = "..")]` on a function lets the
/// elements that are made in it break one rule of `dukovo check`'s, and
/// says why. dukovo-check(7) lists the rules.
///
/// ```ignore
/// /// The app's name as its logo has it.
/// #[dukui::allow(contrast, reason = "the name is in the title of the window too")]
/// fn logo() -> Element<NotesCommand> {
///     text(Text::data("notes")).opacity(0.6)
/// }
/// ```
///
/// On a function with `#[dukui::preview]` it is also for what is wrong with
/// the whole window: `refused` and `restless`. `unrecorded` is for what the
/// function calls. It changes nothing in the app, and several rules take a
/// line each. `dukovo check` says when a line lets nothing through any more.
#[proc_macro_attribute]
pub fn allow(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(allow::expand(attr.into(), item.into()))
}

/// Makes a translated message, checked against the app's English Fluent
/// files (section 9.2): `t!("message-id", name = value, ..)`.
#[proc_macro]
pub fn t(input: TokenStream) -> TokenStream {
    finish(text::t(input.into()))
}

/// Names a library crate, so that its messages never clash with an app's:
/// `dukui::library!("acme-chat")` at the crate's root (section 9.15).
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
