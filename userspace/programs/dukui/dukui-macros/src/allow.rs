// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[dukui::allow(contrast, reason = "..")]`: a rule of `dukovo check`'s
//! that a function, or the elements it makes, may break, and why. The function stays
//! as it is: `dukovo check` reads the attribute from the source.

use proc_macro2::{Span, TokenStream};
use syn::ext::IdentExt as _;
use syn::parse::{Parse, ParseStream};
use syn::{Error, Ident, ItemFn, LitStr, Result, Token};

/// The rules by their names in dukovo-check(7): those a preview is held to,
/// which are `Rule` in DukUI's `inspector/check.rs`, where a test allows
/// each, and `unrecorded`, for which `dukovo check` reads the code.
const RULES: [&str; 13] = [
    "nameless",
    "contrast",
    "cut-words",
    "out-of-reach",
    "small-target",
    "overlap",
    "names",
    "labels",
    "drags",
    "gestures",
    "refused",
    "restless",
    "unrecorded",
];

/// What the attribute is to look like.
const FORM: &str = "write the rule and why it may be broken here: \
                    `#[dukui::allow(contrast, reason = \"..\")]`";

/// What the attribute says, which is only looked at.
struct Said;

impl Parse for Said {
    fn parse(input: ParseStream<'_>) -> Result<Said> {
        let form = |span: Span| Error::new(span, FORM);
        let (rule, span) = rule(input).map_err(|error| form(error.span()))?;
        if !RULES.contains(&&*rule) {
            let known = RULES.join(", ");
            return Err(Error::new(span, format!("`{rule}` is no rule; the rules are {known}")));
        }
        input.parse::<Token![,]>().map_err(|error| form(error.span()))?;
        let word: Ident = input.parse().map_err(|error: Error| form(error.span()))?;
        if word != "reason" {
            return Err(form(word.span()));
        }
        input.parse::<Token![=]>().map_err(|error| form(error.span()))?;
        let reason: LitStr = input.parse().map_err(|error: Error| form(error.span()))?;
        if reason.value().trim().is_empty() {
            return Err(Error::new_spanned(reason, "say why the rule may be broken here"));
        }
        input.parse::<Option<Token![,]>>()?;
        if input.is_empty() { Ok(Said) } else { Err(form(input.span())) }
    }
}

/// A rule's name, words with `-` between them, and where it begins.
fn rule(input: ParseStream<'_>) -> Result<(String, Span)> {
    let first = input.call(Ident::parse_any)?;
    let (mut rule, span) = (first.to_string(), first.span());
    while input.parse::<Option<Token![-]>>()?.is_some() {
        rule = format!("{rule}-{}", input.call(Ident::parse_any)?);
    }
    Ok((rule, span))
}

/// The expansion of `#[dukui::allow(attribute)]` on `item`, which is `item`.
pub fn expand(attribute: TokenStream, item: TokenStream) -> Result<TokenStream> {
    syn::parse2::<Said>(attribute)?;
    match syn::parse2::<ItemFn>(item.clone()) {
        Ok(_) => Ok(item),
        Err(error) => {
            let what = "a rule is allowed on the function that makes the elements";
            Err(Error::new(error.span(), what))
        }
    }
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::*;

    fn refused(attribute: TokenStream) -> String {
        expand(
            attribute,
            quote!(
                fn a() {}
            ),
        )
        .unwrap_err()
        .to_string()
    }

    #[test]
    fn a_rule_allowed_with_a_reason_leaves_the_function_as_it_is() {
        let method = quote! {
            /// Its words.
            pub fn view(&self, cx: &Context<Self>) -> impl View { text("a") }
        };
        for said in [
            quote!(contrast, reason = "the ink is the brand's"),
            quote!(cut - words, reason = "the whole path is in the tooltip",),
            quote!(unrecorded, reason = "the time is only logged"),
        ] {
            assert_eq!(expand(said, method.clone()).unwrap().to_string(), method.to_string());
        }
    }

    #[test]
    fn a_rule_is_not_allowed_without_a_reason() {
        for said in [
            quote!(),
            quote!(contrast),
            quote!(contrast,),
            quote!(contrast, "why"),
            quote!(contrast, because = "why"),
            quote!(contrast, overlap, reason = "why"),
            quote!(contrast, reason = why),
            quote!(contrast, reason = "why", overlap),
        ] {
            assert_eq!(refused(said), FORM);
        }
        assert_eq!(refused(quote!(contrast, reason = " ")), "say why the rule may be broken here");
    }

    #[test]
    fn an_unknown_rule_is_refused_with_those_there_are() {
        let said = refused(quote!(cut_words, reason = "why"));
        assert!(said.starts_with("`cut_words` is no rule") && said.contains("cut-words"), "{said}");
        assert!(refused(quote!(dead_code)).starts_with("`dead_code` is no rule"));
    }

    #[test]
    fn only_a_function_allows_a_rule() {
        let said = quote!(contrast, reason = "why");
        for item in [
            quote!(
                struct A;
            ),
            quote!(
                fn a();
            ),
            quote!(impl A {}),
        ] {
            let error = expand(said.clone(), item).unwrap_err().to_string();
            assert_eq!(error, "a rule is allowed on the function that makes the elements");
        }
    }
}
