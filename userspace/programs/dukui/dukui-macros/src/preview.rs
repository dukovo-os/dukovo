// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[dukui::preview]`: a function that shows the app, or a part of it, in a
//! state the developer names. The function stays, in debug builds and tests
//! alone, and a test comes beside it, in a module of the function's name:
//! the app's test program is the list of its previews, and runs each.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Error, Expr, Ident, ItemFn, LitStr, Result, ReturnType, Token};

/// What the attribute says.
#[derive(Default)]
struct Said {
    name: Option<LitStr>,
    golden: bool,
    page: bool,
    variants: Option<Expr>,
}

impl Parse for Said {
    fn parse(input: ParseStream<'_>) -> Result<Said> {
        let mut said = Said::default();
        while !input.is_empty() {
            let word: Ident = input.parse()?;
            let twice = || Error::new_spanned(&word, format!("`{word}` is said twice"));
            if word == "golden" {
                if std::mem::replace(&mut said.golden, true) {
                    return Err(twice());
                }
            } else if word == "page" {
                if std::mem::replace(&mut said.page, true) {
                    return Err(twice());
                }
            } else if word == "name" {
                input.parse::<Token![=]>()?;
                let name: LitStr = input.parse()?;
                if name.value().trim().is_empty() {
                    return Err(Error::new_spanned(name, "a preview's name has letters"));
                }
                if said.name.replace(name).is_some() {
                    return Err(twice());
                }
            } else if word == "variants" {
                input.parse::<Token![=]>()?;
                if said.variants.replace(input.parse()?).is_some() {
                    return Err(twice());
                }
            } else {
                return Err(Error::new_spanned(
                    &word,
                    "a preview takes `name = \"..\"`, `golden`, `page` and `variants = Variants::..`",
                ));
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(said)
    }
}

/// The expansion of `#[dukui::preview(attribute)]` on `item`.
pub fn expand(attribute: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let said: Said = syn::parse2(attribute)?;
    let function: ItemFn = syn::parse2(item)?;
    let signature = &function.sig;
    if !signature.inputs.is_empty()
        || !signature.generics.params.is_empty()
        || signature.asyncness.is_some()
        || matches!(signature.output, ReturnType::Default)
    {
        return Err(Error::new_spanned(
            signature.to_token_stream(),
            "a preview is `fn name() -> App`, or gives the component it shows",
        ));
    }
    let name = &signature.ident;
    let shown = said.name.unwrap_or_else(|| LitStr::new(&words(&name.to_string()), name.span()));
    let (golden, page) = (said.golden, said.page);
    let variants = said.variants.map_or_else(
        || quote!(::dukui::testing::Variants::DEFAULT),
        |variants| quote!({ #variants }),
    );
    // The macro is DukUI's own, so that an app that has not turned on its
    // `testing` feature builds, with no test of its previews.
    let test = Ident::new("__preview_test", Span::call_site());
    Ok(quote! {
        #[cfg(any(test, debug_assertions))]
        #[allow(dead_code)]
        #function

        ::dukui::#test! { #name #shown #golden #page #variants }
    })
}

/// A function's name as a person reads it: `long_titles` is "Long titles".
fn words(name: &str) -> String {
    let name = name.strip_prefix("r#").unwrap_or(name);
    let words: Vec<&str> = name.split('_').filter(|word| !word.is_empty()).collect();
    let words = words.join(" ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(attribute: TokenStream, item: TokenStream) -> String {
        expand(attribute, item).unwrap_err().to_string()
    }

    fn item() -> TokenStream {
        quote!(
            fn long_titles() -> App {
                app()
            }
        )
    }

    #[test]
    fn a_preview_keeps_its_function_for_debug_builds_and_has_a_test() {
        let made = expand(quote!(), item()).unwrap().to_string();
        let wanted = quote! {
            #[cfg(any(test, debug_assertions))]
            #[allow(dead_code)]
            fn long_titles() -> App {
                app()
            }
            ::dukui::__preview_test! {
                long_titles "Long titles" false false ::dukui::testing::Variants::DEFAULT
            }
        };
        assert_eq!(made, wanted.to_string());
    }

    #[test]
    fn the_attribute_names_it_and_says_which_pictures_are_kept() {
        let said = quote!(name = "Many", golden, page, variants = Variants::SCHEMES);
        let made = expand(said, item()).unwrap().to_string();
        let end = quote!({ long_titles "Many" true true { Variants::SCHEMES } }).to_string();
        assert!(made.ends_with(&end), "{made}");
    }

    #[test]
    fn a_function_s_name_reads_as_words() {
        for (name, read) in [
            ("a_thousand_notes", "A thousand notes"),
            ("empty", "Empty"),
            ("_nothing__yet_", "Nothing yet"),
            ("r#match", "Match"),
        ] {
            assert_eq!(words(name), read);
        }
    }

    #[test]
    fn what_is_no_preview_is_refused() {
        for item in [
            quote!(
                fn notes(a: u32) -> App {}
            ),
            quote!(
                fn notes() {}
            ),
            quote!(
                async fn notes() -> App {}
            ),
            quote!(
                fn notes<T>() -> App {}
            ),
        ] {
            assert!(refused(quote!(), item).starts_with("a preview is"));
        }
        assert!(refused(quote!(gold), item()).starts_with("a preview takes"));
        assert!(refused(quote!(golden, golden), item()).ends_with("said twice"));
        assert!(refused(quote!(name = " "), item()).contains("has letters"));
    }
}
