// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the derives write of the value encoding (section 27.5 of the
//! design): how an app's own type, and a command's arguments, are handed to
//! serde under the names the commands folder gives them.
//!
//! Each field goes through `dukui`'s `Value`, not through serde's own
//! traits, since the standard types' serde has another form for a 64-bit
//! integer, a float and a duration. Reading goes through a struct or an enum
//! that serde's derive reads, declared inside the function that reads it, so
//! none of its names is seen by the app.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};

use crate::common::{kebab, site};

/// A field of a record, of a variant or of a command.
pub(crate) struct Field<'a> {
    /// Its name in the commands folder.
    pub(crate) name: String,
    /// The field in the app's type, as an expression that makes the type
    /// names it.
    pub(crate) member: syn::Member,
    pub(crate) ty: &'a syn::Type,
}

/// The fields of `fields`, under their names in the commands folder.
fn named(fields: &syn::FieldsNamed) -> Vec<Field<'_>> {
    let named = fields.named.iter().filter_map(|field| {
        let ident = field.ident.clone()?;
        Some(Field { name: kebab(&ident.to_string()), member: ident.into(), ty: &field.ty })
    });
    named.collect()
}

/// The name that holds the field `index`, where a pattern binds it and where
/// it is read.
pub(crate) fn binding(index: usize) -> syn::Ident {
    format_ident!("f{index}")
}

/// The pattern `path { member: f0, .. }`, which binds each of `fields`. It
/// fits a tuple variant as well (`Order { 0: f0 }`).
pub(crate) fn pattern(path: &TokenStream, fields: &[Field<'_>]) -> TokenStream {
    let bound = fields.iter().enumerate().map(|(index, Field { member, .. })| {
        let binding = binding(index);
        quote!(#member: #binding)
    });
    quote!(#path { #(#bound),* })
}

/// Writes `fields`, bound by [`pattern`], as the record `name`.
pub(crate) fn write_record(name: &str, fields: &[Field<'_>]) -> TokenStream {
    let length = fields.len();
    let write = write_fields(&quote!(SerializeStruct), fields);
    quote! {
        let mut record = ::dukui::serde::Serializer::serialize_struct(to, #name, #length)?;
        #write
    }
}

/// Writes each of `fields` into `record`, and ends it, through `access`,
/// serde's trait for a record or for a variant with fields.
fn write_fields(access: &TokenStream, fields: &[Field<'_>]) -> TokenStream {
    let written = fields.iter().enumerate().map(|(index, Field { name, ty, .. })| {
        let binding = binding(index);
        quote_spanned! {site(&ty)=>
            ::dukui::serde::ser::#access::serialize_field(
                &mut record,
                #name,
                &::dukui::__private::Out(#binding),
            )?;
        }
    });
    quote! {
        #(#written)*
        ::dukui::serde::ser::#access::end(record)
    }
}

/// Reads the record `name` of `fields` from `from`, and makes `path` of it.
pub(crate) fn read_record(name: &str, path: &TokenStream, fields: &[Field<'_>]) -> TokenStream {
    let declared = declared(fields);
    let made = made(path, fields);
    let read = pattern(&quote!(__Read), fields_by_binding(fields).as_slice());
    quote! {
        #[derive(::dukui::serde::Deserialize)]
        #[serde(crate = "::dukui::serde", rename = #name)]
        struct __Read { #declared }
        <__Read as ::dukui::serde::Deserialize>::deserialize(from).map(|#read| #made)
    }
}

/// `fields`, as members of the struct or variant that [`declared`] declares.
fn fields_by_binding<'a>(fields: &[Field<'a>]) -> Vec<Field<'a>> {
    let by_binding = fields.iter().enumerate().map(|(index, field)| Field {
        name: field.name.clone(),
        member: binding(index).into(),
        ty: field.ty,
    });
    by_binding.collect()
}

/// The fields that serde's derive reads, in a struct or a variant.
fn declared(fields: &[Field<'_>]) -> TokenStream {
    let fields = fields.iter().enumerate().map(|(index, Field { name, ty, .. })| {
        let binding = binding(index);
        quote_spanned!(site(&ty)=> #[serde(rename = #name)] #binding: ::dukui::__private::In<#ty>)
    });
    quote!(#(#fields),*)
}

/// The expression that makes `path` of the fields that were read.
fn made(path: &TokenStream, fields: &[Field<'_>]) -> TokenStream {
    let members = fields.iter().enumerate().map(|(index, Field { member, .. })| {
        let binding = binding(index);
        quote!(#member: #binding.0)
    });
    quote!(#path { #(#members),* })
}

/// Whether one of `fields`, bound by [`pattern`], holds NaN.
pub(crate) fn holds_nan(fields: &[Field<'_>]) -> TokenStream {
    if fields.is_empty() {
        return quote!(false);
    }
    let each = fields.iter().enumerate().map(|(index, Field { ty, .. })| {
        let binding = binding(index);
        quote_spanned!(site(&ty)=> ::dukui::__private::Value::holds_nan(#binding))
    });
    quote!(#(#each)||*)
}

/// `Value`, `Serialize` and `Deserialize` for the type `name`, which a
/// derive found to be a newtype, a record of named fields, or an enum whose
/// variants have named fields or none.
pub(crate) fn impls(name: &syn::Ident, data: &syn::Data) -> TokenStream {
    let id = kebab(&name.to_string());
    let (write, read, holds_nan) = match data {
        syn::Data::Struct(data) => match &data.fields {
            syn::Fields::Named(fields) => record(name, &id, &named(fields)),
            _ => newtype(name, &id),
        },
        syn::Data::Enum(data) => variants(name, &id, data),
        // The derives refuse a union before this.
        syn::Data::Union(_) => return TokenStream::new(),
    };
    quote! {
        impl ::dukui::__private::Value for #name {
            fn write<S: ::dukui::serde::Serializer>(
                &self,
                to: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                #write
            }

            fn read<'de, D: ::dukui::serde::Deserializer<'de>>(
                from: D,
            ) -> ::core::result::Result<Self, D::Error> {
                #read
            }

            fn holds_nan(&self) -> bool {
                #holds_nan
            }
        }

        impl ::dukui::serde::Serialize for #name {
            fn serialize<S: ::dukui::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                ::dukui::__private::Value::write(self, serializer)
            }
        }

        impl<'de> ::dukui::serde::Deserialize<'de> for #name {
            fn deserialize<D: ::dukui::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                ::dukui::__private::Value::read(deserializer)
            }
        }
    }
}

/// How each type is written, read and looked through for NaN.
type Bodies = (TokenStream, TokenStream, TokenStream);

fn newtype(name: &syn::Ident, id: &str) -> Bodies {
    (
        quote! {
            ::dukui::serde::Serializer::serialize_newtype_struct(
                to,
                #id,
                &::dukui::__private::Out(&self.0),
            )
        },
        quote!(::dukui::__private::read_newtype(#id, from).map(#name)),
        quote!(::dukui::__private::Value::holds_nan(&self.0)),
    )
}

fn record(name: &syn::Ident, id: &str, fields: &[Field<'_>]) -> Bodies {
    let path = quote!(#name);
    let pattern = pattern(&path, fields);
    let (write, nan) = (write_record(id, fields), holds_nan(fields));
    (
        quote! { let #pattern = self; #write },
        read_record(id, &path, fields),
        quote! { let #pattern = self; #nan },
    )
}

fn variants(name: &syn::Ident, id: &str, data: &syn::DataEnum) -> Bodies {
    let (mut writes, mut declares, mut makes, mut nans) = (vec![], vec![], vec![], vec![]);
    for (index, variant) in (0_u32..).zip(&data.variants) {
        let ident = &variant.ident;
        let key = kebab(&ident.to_string());
        let path = quote!(#name::#ident);
        let syn::Fields::Named(fields) = &variant.fields else {
            writes.push(quote! {
                #path => ::dukui::serde::Serializer::serialize_unit_variant(to, #id, #index, #key)
            });
            declares.push(quote!(#[serde(rename = #key)] #ident));
            makes.push(quote!(__Read::#ident => #path));
            continue;
        };
        let fields = named(fields);
        let length = fields.len();
        let pattern_of_type = pattern(&path, &fields);
        let write = write_fields(&quote!(SerializeStructVariant), &fields);
        writes.push(quote! {
            #pattern_of_type => {
                let mut record = ::dukui::serde::Serializer::serialize_struct_variant(
                    to, #id, #index, #key, #length,
                )?;
                #write
            }
        });
        let declared = declared(&fields);
        declares.push(quote!(#[serde(rename = #key)] #ident { #declared }));
        let read = pattern(&quote!(__Read::#ident), &fields_by_binding(&fields));
        let made = made(&path, &fields);
        makes.push(quote!(#read => #made));
        let nan = holds_nan(&fields);
        nans.push(quote!(#pattern_of_type => #nan));
    }
    let rest = (nans.len() < data.variants.len()).then(|| quote!(_ => false));
    (
        quote!(match self { #(#writes),* }),
        quote! {
            #[derive(::dukui::serde::Deserialize)]
            #[serde(crate = "::dukui::serde", rename = #id)]
            enum __Read { #(#declares),* }
            ::core::result::Result::Ok(
                match <__Read as ::dukui::serde::Deserialize>::deserialize(from)? {
                    #(#makes),*
                },
            )
        },
        quote!(match self { #(#nans,)* #rest }),
    )
}
