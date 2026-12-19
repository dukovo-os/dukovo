// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `t!` and `dukui::library!` (sections 9.2 and 9.15 of the design).
//!
//! `t!` checks a message against the crate's English file before the
//! crate builds, so a missing message or argument is a compile error and
//! never a blank on the screen. `library!` records the crate's name; the
//! name itself is found by `common::Context`, which reads the root file,
//! so the expansion only has to leave a constant a test can read.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Expr, Ident, LitStr, Token};

use crate::common::{Context, is_kebab, kebab, refuse_kept_message_id, reserved};

/// `t!("message-id", name = value, ..)`.
struct Call {
    id: LitStr,
    args: Vec<(Ident, Expr)>,
}

impl Parse for Call {
    fn parse(input: ParseStream) -> syn::Result<Call> {
        let id: LitStr = input.parse()?;
        let mut args = Vec::new();
        while !input.is_empty() {
            input.parse::<Token![,]>()?;
            if input.is_empty() {
                break;
            }
            let name: Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            args.push((name, input.parse()?));
        }
        Ok(Call { id, args })
    }
}

pub(crate) fn t(input: TokenStream) -> syn::Result<TokenStream> {
    expand_t(Context::of_crate(), input)
}

pub(crate) fn library(input: TokenStream) -> syn::Result<TokenStream> {
    expand_library(Context::of_crate(), input)
}

fn expand_t(context: &Context, input: TokenStream) -> syn::Result<TokenStream> {
    let call: Call = syn::parse2(input)?;
    let id = call.id.value();
    let span = call.id.span();
    let messages = context.messages.as_ref().map_err(|reason| syn::Error::new(span, reason))?;

    if let Some(library) = &context.library
        && !id.starts_with(&format!("{library}-"))
    {
        return Err(syn::Error::new(
            span,
            format!(
                "`{id}` does not begin with `{library}-`: the library `{library}` names its \
                 messages with its own name first, so they never clash with an app's"
            ),
        ));
    }
    refuse_kept_message_id(&id, span)?;

    let message = messages.require(&id, "Words a person reads", span)?;
    let Some(used) = &message.value else {
        return Err(syn::Error::new(
            span,
            format!(
                "`{id}` has no value in the English file, only attributes, and `t!` shows the \
                 value. Add the words after `{id} =`."
            ),
        ));
    };

    let named: Vec<(String, &Ident, &Expr)> =
        call.args.iter().map(|(name, value)| (kebab(&name.to_string()), name, value)).collect();
    for (index, (variable, name, _)) in named.iter().enumerate() {
        if named[..index].iter().any(|(earlier, ..)| earlier == variable) {
            return Err(syn::Error::new(
                name.span(),
                format!("`t!(\"{id}\")` is given the argument `{variable}` twice."),
            ));
        }
    }
    if let Some(missing) =
        used.iter().find(|variable| !named.iter().any(|(name, ..)| name == *variable))
    {
        return Err(syn::Error::new(
            span,
            format!(
                "`t!(\"{id}\")` is missing the argument `{missing}`, which the English message uses."
            ),
        ));
    }
    if let Some((variable, name, _)) = named.iter().find(|(variable, ..)| !used.contains(variable))
    {
        return Err(syn::Error::new(
            name.span(),
            format!(
                "`t!(\"{id}\")` is given the argument `{variable}`, which the English message \
                 does not use. Remove it, or place `{{ ${variable} }}` in the message."
            ),
        ));
    }

    let tracking = messages.tracking();
    let source = &message.source;
    let args = named.iter().map(|(variable, _, value)| {
        quote! { .arg(#variable, ::dukui::__private::TextArg::into_arg(#value)) }
    });
    Ok(quote! {{
        #tracking
        ::dukui::Text::message_in(#id, #source) #(#args)*
    }})
}

fn expand_library(context: &Context, input: TokenStream) -> syn::Result<TokenStream> {
    let name: LitStr = syn::parse2(input)?;
    let value = name.value();
    let span = name.span();
    if !is_kebab(&value) {
        return Err(syn::Error::new(
            span,
            format!(
                "`{value}` is not a library name: a name is lowercase words joined by hyphens, \
                 such as `{}`",
                kebab(&value)
            ),
        ));
    }
    if reserved().is_reserved_prefix(&value) {
        return Err(syn::Error::new(
            span,
            format!(
                "`{value}` is a name DukUI keeps for itself (dukui-reserved(7)). Choose another \
                 name, such as `my-{value}`."
            ),
        ));
    }
    if context.library.as_deref() != Some(value.as_str()) {
        return Err(syn::Error::new(
            Span::call_site(),
            "`dukui::library!` goes at the top level of the crate's src/lib.rs, where the \
             library's name is read from. Move it there, outside any module or function.",
        ));
    }
    Ok(quote! {
        /// The library's name, as `dukui::library!` gave it.
        #[doc(hidden)]
        pub const __DUKUI_LIBRARY: &str = #value;
    })
}

#[cfg(test)]
mod tests {
    use super::{expand_library, expand_t};
    use crate::common::Context;
    use quote::quote;

    const ENGLISH: &str = "notes-count = { $count ->\n    [one] One note\n   *[other] { $count } notes\n}\n\
        note-failed = Could not save: { $reason }\nnote-card =\n    .card = Card\nacme-chat-empty = Nothing yet\n";

    fn t_error(context: &Context, input: proc_macro2::TokenStream) -> String {
        expand_t(context, input).unwrap_err().to_string()
    }

    #[test]
    fn a_message_with_its_arguments_expands_to_a_text() {
        let context = Context::for_tests(ENGLISH, None);
        let tokens = expand_t(&context, quote!("notes-count", count = n)).unwrap().to_string();
        assert!(tokens.contains(":: dukui :: Text :: message_in (\"notes-count\" , \"notes-count"));
        assert!(
            tokens.contains(". arg (\"count\" , :: dukui :: __private :: TextArg :: into_arg (n))")
        );
    }

    #[test]
    fn the_english_entry_travels_with_the_id() {
        let context = Context::for_tests(ENGLISH, None);
        let tokens = expand_t(&context, quote!("notes-count", count = n)).unwrap().to_string();
        assert!(tokens.contains("[one] One note"), "{tokens}");
        assert!(tokens.contains("*[other] { $count } notes"), "{tokens}");
    }

    #[test]
    fn the_english_brings_the_terms_and_messages_it_refers_to() {
        let context = Context::for_tests(
            "-app = Notes\nnote-failed = Could not save: { $reason }\n\
             note-welcome = Welcome to { -app }. { note-failed }\n",
            None,
        );
        let tokens =
            expand_t(&context, quote!("note-welcome", reason = error)).unwrap().to_string();
        assert!(tokens.contains("-app = Notes"), "{tokens}");
        assert!(tokens.contains("note-failed = Could not save: { $reason }"), "{tokens}");
        let missing = t_error(&context, quote!("note-welcome"));
        assert!(missing.contains("is missing the argument `reason`"), "{missing}");
    }

    #[test]
    fn a_reference_the_english_does_not_define_stops_the_build() {
        let context = Context::for_tests("note-about = About { -app }\n", None);
        assert_eq!(
            t_error(&context, quote!("note-about")),
            "i18n/en-US/main.ftl: `note-about` refers to `{ -app }`, which no English file \
             defines. Define it in an English file, or take the reference out."
        );
    }

    #[test]
    fn an_argument_is_named_in_kebab_case() {
        let context = Context::for_tests("note-count = { $notes-count }\n", None);
        let tokens = expand_t(&context, quote!("note-count", notes_count = 3)).unwrap().to_string();
        assert!(tokens.contains("\"notes-count\""));
    }

    #[test]
    fn a_message_that_is_not_in_the_file_says_the_line_to_add() {
        let context = Context::for_tests(ENGLISH, None);
        assert_eq!(
            t_error(&context, quote!("counter-increment")),
            "`counter-increment` is not in i18n/en-US. Add a line such as `counter-increment = \
             Words a person reads` to i18n/en-US/main.ftl."
        );
    }

    #[test]
    fn a_missing_argument_is_named() {
        let context = Context::for_tests(ENGLISH, None);
        assert_eq!(
            t_error(&context, quote!("notes-count")),
            "`t!(\"notes-count\")` is missing the argument `count`, which the English message uses."
        );
    }

    #[test]
    fn an_argument_the_message_does_not_use_is_refused() {
        let context = Context::for_tests(ENGLISH, None);
        let error = t_error(&context, quote!("notes-count", count = 2, extra = 1));
        assert!(error.starts_with("`t!(\"notes-count\")` is given the argument `extra`, which"));
    }

    #[test]
    fn an_argument_given_twice_is_refused() {
        let context = Context::for_tests(ENGLISH, None);
        let error = t_error(&context, quote!("notes-count", count = 2, count = 3));
        assert_eq!(error, "`t!(\"notes-count\")` is given the argument `count` twice.");
    }

    #[test]
    fn a_message_with_only_attributes_has_no_value_to_show() {
        let context = Context::for_tests(ENGLISH, None);
        assert!(t_error(&context, quote!("note-card")).starts_with("`note-card` has no value"));
    }

    #[test]
    fn a_message_id_dukui_keeps_is_refused_in_an_app() {
        let context = Context::for_tests("dukui-no-answer = No answer\n", None);
        let error = t_error(&context, quote!("dukui-no-answer"));
        assert!(error.starts_with("`dukui-no-answer` begins with `dukui-`, which DukUI keeps"));
    }

    #[test]
    fn a_library_message_must_begin_with_the_library_name() {
        let context = Context::for_tests(ENGLISH, Some("acme-chat"));
        let error = t_error(&context, quote!("note-card"));
        assert!(error.starts_with("`note-card` does not begin with `acme-chat-`"));
        assert!(expand_t(&context, quote!("acme-chat-empty")).is_ok());
    }

    #[test]
    fn a_crate_without_english_messages_says_why() {
        let context = Context { messages: Err("i18n/en-US is missing".into()), library: None };
        assert_eq!(t_error(&context, quote!("any-id")), "i18n/en-US is missing");
    }

    #[test]
    fn a_library_name_at_the_root_expands_to_a_constant() {
        let context = Context::for_tests("", Some("acme-chat"));
        let tokens = expand_library(&context, quote!("acme-chat")).unwrap().to_string();
        assert!(tokens.contains("pub const __DUKUI_LIBRARY : & str = \"acme-chat\""));
    }

    #[test]
    fn a_library_name_that_is_not_kebab_case_is_refused() {
        let context = Context::for_tests("", Some("AcmeChat"));
        let error = expand_library(&context, quote!("AcmeChat")).unwrap_err().to_string();
        assert!(error.starts_with("`AcmeChat` is not a library name"));
        assert!(error.ends_with("such as `acme-chat`"));
    }

    #[test]
    fn a_library_name_dukui_keeps_is_refused() {
        for name in ["media", "dukui-chat"] {
            let context = Context::for_tests("", Some(name));
            let error = expand_library(&context, quote!(#name)).unwrap_err().to_string();
            assert!(error.contains("a name DukUI keeps for itself"), "{name}: {error}");
        }
    }

    #[test]
    fn a_library_call_outside_the_root_is_refused() {
        for context in [Context::for_tests("", None), Context::for_tests("", Some("other-chat"))] {
            let error = expand_library(&context, quote!("acme-chat")).unwrap_err().to_string();
            assert!(
                error.starts_with(
                    "`dukui::library!` goes at the top level of the crate's src/lib.rs"
                )
            );
        }
    }
}
