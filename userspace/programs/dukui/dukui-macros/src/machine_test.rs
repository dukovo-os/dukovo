// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[dukui::test(machine)]`: a test that wants a real Dukovo. It becomes a
//! module of the function's name, holding the function and a test of the
//! name `on_a_dukovo`, which `cargo test` ignores and `dukovo test` runs on
//! a test machine. `dukovo test` knows such a test by that name.

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{Error, FnArg, ItemFn, Result, ReturnType};

/// The expansion of `#[dukui::test(attribute)]` on `item`.
pub fn expand(attribute: TokenStream, item: TokenStream) -> Result<TokenStream> {
    if attribute.to_string() != "machine" {
        return Err(Error::new_spanned(
            attribute,
            "write `#[dukui::test(machine)]` for a test that wants a real Dukovo, or `#[test]` \
             for one that runs on your computer",
        ));
    }
    let mut function: ItemFn = syn::parse2(item)?;
    let signature = &function.sig;
    let takes_the_app =
        matches!(signature.inputs.first(), Some(FnArg::Typed(_))) && signature.inputs.len() == 1;
    if !takes_the_app
        || !signature.generics.params.is_empty()
        || signature.asyncness.is_some()
        || !matches!(signature.output, ReturnType::Default)
    {
        return Err(Error::new_spanned(
            signature.to_token_stream(),
            "a test on a Dukovo is `fn name(app: &mut dukui::testing::MachineApp)`",
        ));
    }
    // What says how the test ends, such as `should_panic`, is the test's
    // own; a doc comment stays with the function.
    let (kept, moved): (Vec<_>, Vec<_>) =
        function.attrs.drain(..).partition(|attribute| attribute.path().is_ident("doc"));
    function.attrs = kept;
    let name = &function.sig.ident;
    Ok(quote! {
        mod #name {
            use super::*;

            #function

            #[test]
            #[ignore = "needs a Dukovo: `dukovo test` runs it"]
            #(#moved)*
            fn on_a_dukovo() {
                ::dukui::testing::on_machine(#name);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(attribute: TokenStream, item: TokenStream) -> String {
        expand(attribute, item).unwrap_err().to_string()
    }

    #[test]
    fn a_test_becomes_a_module_whose_test_is_ignored_and_keeps_how_it_ends() {
        let item = quote! {
            #[should_panic]
            fn counts(app: &mut MachineApp) {}
        };
        let made = expand(quote!(machine), item).unwrap().to_string();
        let wanted = quote! {
            mod counts {
                use super::*;
                fn counts(app: &mut MachineApp) {}
                #[test]
                #[ignore = "needs a Dukovo: `dukovo test` runs it"]
                #[should_panic]
                fn on_a_dukovo() {
                    ::dukui::testing::on_machine(counts);
                }
            }
        };
        assert_eq!(made, wanted.to_string());
    }

    #[test]
    fn only_machine_is_known_and_the_function_takes_the_app() {
        let item = quote!(
            fn counts(app: &mut MachineApp) {}
        );
        assert!(refused(quote!(), item.clone()).starts_with("write `#[dukui::test(machine)]`"));
        assert!(refused(quote!(lab), item).starts_with("write"));
        for item in [
            quote!(
                fn counts() {}
            ),
            quote!(
                fn counts(a: u32, b: u32) {}
            ),
            quote!(
                async fn counts(app: &mut MachineApp) {}
            ),
            quote!(
                fn counts(app: &mut MachineApp) -> Result<(), ()> {}
            ),
        ] {
            assert!(refused(quote!(machine), item).starts_with("a test on a Dukovo is"));
        }
    }
}
