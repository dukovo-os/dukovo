// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `#[derive(Commands)]` writes of the recordings (section 24.4 of the
//! design): how the fields of each internal command are kept in one, and
//! read back.
//!
//! What a field's type has to be kept by is known to the compiler alone,
//! which picks it (`dukui`'s `recording/kept.rs`). Here the type's name is
//! looked into as far as it says what holds what, so that a list, an answer
//! that may be an error, or a value in a `Carried` is kept by what is inside.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::{GenericArgument, PathArguments, Type};

use crate::common::site;

/// A type that holds others, by its name.
enum Holder<'a> {
    Maybe(&'a Type),
    /// What it holds when all went well, and otherwise, if its name says.
    Answer(&'a Type, Option<&'a Type>),
    List(&'a Type),
    /// One value, that the function at this path makes it of.
    One(&'a Type, TokenStream),
    Carried(&'a Type),
    Tuple(Vec<&'a Type>),
}

impl Holder<'_> {
    /// How `ty` holds what it does, when its name says.
    fn of(ty: &Type) -> Option<Holder<'_>> {
        let path = match ty {
            Type::Paren(inside) => return Holder::of(&inside.elem),
            Type::Group(inside) => return Holder::of(&inside.elem),
            Type::Tuple(tuple) if !tuple.elems.is_empty() => {
                return Some(Holder::Tuple(tuple.elems.iter().collect()));
            }
            Type::Path(path) if path.qself.is_none() => &path.path,
            _ => return None,
        };
        let last = path.segments.last()?;
        let PathArguments::AngleBracketed(arguments) = &last.arguments else { return None };
        let types: Option<Vec<&Type>> = arguments
            .args
            .iter()
            .map(|argument| match argument {
                GenericArgument::Type(ty) => Some(ty),
                _ => None,
            })
            .collect();
        let types = types?;
        match (last.ident.to_string().as_str(), types.as_slice()) {
            ("Option", [inside]) => Some(Holder::Maybe(inside)),
            ("Result", [good]) => Some(Holder::Answer(good, None)),
            ("Result", [good, bad]) => Some(Holder::Answer(good, Some(bad))),
            // Bytes have a form of their own.
            ("Vec", [inside]) if !is_byte(inside) => Some(Holder::List(inside)),
            ("Box", [inside]) if is_sized(inside) => {
                Some(Holder::One(inside, quote!(::std::boxed::Box::new)))
            }
            ("Arc", [inside]) if is_sized(inside) => {
                Some(Holder::One(inside, quote!(::std::sync::Arc::new)))
            }
            ("Carried", [inside]) => Some(Holder::Carried(inside)),
            _ => None,
        }
    }
}

fn is_byte(ty: &Type) -> bool {
    matches!(ty, Type::Path(path) if path.qself.is_none() && path.path.is_ident("u8"))
}

/// Whether a value of `ty` can be made and handed on by itself.
fn is_sized(ty: &Type) -> bool {
    match ty {
        Type::TraitObject(_) | Type::Slice(_) => false,
        Type::Path(path) => !path.path.is_ident("str"),
        _ => true,
    }
}

/// The form of `value`, a reference to a `ty`: a `Result<Json, Unkept>`.
fn keep(ty: &Type, value: &TokenStream) -> TokenStream {
    let kept = quote!(::dukui::__private::kept);
    let json = quote!(::dukui::__private::Json);
    let one = quote!(one);
    match Holder::of(ty) {
        Some(Holder::Maybe(inside)) => {
            let inside = keep(inside, &one);
            quote!(match #value {
                ::core::option::Option::Some(one) => #kept::alone(#inside),
                ::core::option::Option::None => ::core::result::Result::Ok(#json::Null),
            })
        }
        Some(Holder::Answer(good, bad)) => {
            let good = keep(good, &one);
            let bad = match bad {
                Some(bad) => keep(bad, &one),
                None => leaf(&one, ty),
            };
            quote!(match #value {
                ::core::result::Result::Ok(one) => #kept::under("Ok", #good),
                ::core::result::Result::Err(one) => #kept::under("Err", #bad),
            })
        }
        Some(Holder::List(inside)) => {
            let inside = keep(inside, &one);
            quote!(
                (#value).iter()
                    .map(|one| #inside)
                    .collect::<::core::result::Result<::std::vec::Vec<#json>, #kept::Unkept>>()
                    .map(#json::Array)
            )
        }
        Some(Holder::One(inside, _)) => {
            let inside = keep(inside, &one);
            quote!({
                let one = &**#value;
                #inside
            })
        }
        Some(Holder::Carried(inside)) => {
            let inside = keep(inside, &one);
            quote!(#kept::carried((#value).look(|one| #inside)))
        }
        Some(Holder::Tuple(parts)) => {
            let names: Vec<_> = (0..parts.len()).map(|at| format_ident!("part{at}")).collect();
            let parts = parts.iter().zip(&names).map(|(part, name)| keep(part, &quote!(#name)));
            quote!({
                let (#(#names,)*) = #value;
                [#(#parts),*]
                    .into_iter()
                    .collect::<::core::result::Result<::std::vec::Vec<#json>, #kept::Unkept>>()
                    .map(#json::Array)
            })
        }
        None => leaf(value, ty),
    }
}

/// The form of `value`, which is written where `ty` is.
fn leaf(value: &TokenStream, ty: &Type) -> TokenStream {
    quote_spanned!(site(&ty)=> (&&&&::dukui::__private::kept::Keep(#value)).kept())
}

/// The `ty` that `from`, a `&Json`, is the form of: an `Option` of it.
fn back(ty: &Type, from: &TokenStream) -> TokenStream {
    let kept = quote!(::dukui::__private::kept);
    let one = quote!(one);
    match Holder::of(ty) {
        Some(Holder::Maybe(inside)) => {
            let inside = back(inside, &one);
            quote!(#kept::maybe(#from, |one| #inside))
        }
        Some(Holder::Answer(good, bad)) => {
            let good = back(good, &one);
            let bad = match bad {
                Some(bad) => back(bad, &one),
                None => leaf_back(&quote!(<#ty as #kept::Fallible>::Bad), ty, &one),
            };
            quote!(#kept::answer(#from, |one| #good, |one| #bad))
        }
        Some(Holder::List(inside)) => {
            let inside = back(inside, &one);
            quote!(#kept::list(#from, |one| #inside))
        }
        Some(Holder::One(inside, make)) => {
            let inside = back(inside, from);
            quote!((#inside).map(#make))
        }
        Some(Holder::Carried(inside)) => {
            let inside = back(inside, from);
            quote!((#inside).map(::dukui::Carried::new))
        }
        Some(Holder::Tuple(parts)) => {
            let parts = parts.iter().enumerate().map(|(at, part)| {
                let part = back(part, &one);
                quote!((#from).get(#at).and_then(|one| #part))
            });
            // A `?` in a closure of its own ends that one alone.
            quote!((|| ::core::option::Option::Some((#(#parts?,)*)))())
        }
        None => leaf_back(&quote!(#ty), ty, from),
    }
}

/// The value of the type `made` that `from` is the form of, written where
/// `ty` is.
fn leaf_back(made: &TokenStream, ty: &Type, from: &TokenStream) -> TokenStream {
    quote_spanned!(site(&ty)=>
        (&&&&::dukui::__private::kept::Back::<#made>::new()).read(#from)
    )
}

/// An internal command, for [`methods`].
pub(crate) struct Internal<'a> {
    pub(crate) id: String,
    /// The pattern that binds its fields by the names below, which is the
    /// expression that makes it too.
    pub(crate) pattern: TokenStream,
    /// Each field's name in the recording, the name that binds it, and its
    /// type.
    pub(crate) fields: Vec<(&'a str, syn::Ident, &'a Type)>,
}

/// `Commands::write_down` and `Commands::read_down` of a group whose
/// internal commands are `internal`: the methods' own answer is for the
/// others.
pub(crate) fn methods(internal: &[Internal<'_>]) -> TokenStream {
    if internal.is_empty() {
        return TokenStream::new();
    }
    let kept = quote!(::dukui::__private::kept);
    let json = quote!(::dukui::__private::Json);
    let writes = internal.iter().map(|Internal { pattern, fields, .. }| {
        if fields.is_empty() {
            return quote!(#pattern => ::core::result::Result::Ok(#json::Null),);
        }
        let written = fields.iter().map(|(name, binding, ty)| {
            let form = keep(ty, &quote!(#binding));
            quote!((#name, #form))
        });
        quote!(#pattern => #kept::record([#(#written),*]),)
    });
    let reads = internal.iter().map(|Internal { id, pattern, fields }| {
        let read = fields.iter().map(|(name, binding, ty)| {
            let value = back(ty, &quote!(one));
            quote!(let #binding = #kept::field(from, #name, |one| #value)?;)
        });
        quote!(#id => {
            #(#read)*
            ::core::result::Result::Ok(#pattern)
        })
    });
    quote! {
        #[cfg(debug_assertions)]
        fn write_down(&self) -> ::core::result::Result<#json, #kept::Unkept> {
            #[allow(unused_imports)]
            use #kept::{ByNothing as _, ByOwn as _, BySerde as _, ByValue as _};
            #[allow(unreachable_patterns)]
            match self {
                #(#writes)*
                _ => #kept::by_arguments(self),
            }
        }

        #[cfg(debug_assertions)]
        fn read_down(id: &str, from: &#json) -> ::core::result::Result<Self, #kept::Unfit> {
            #[allow(unused_imports)]
            use #kept::{NothingBack as _, OwnBack as _, SerdeBack as _, ValueBack as _};
            match id {
                #(#reads)*
                _ => #kept::from_arguments(id, from),
            }
        }
    }
}
