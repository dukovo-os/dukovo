// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(CommandArg)]` and `#[derive(QueryValue)]` (sections 9.4 and
//! 9.12 of the design): the type's shape in the commands folder, serde's
//! two traits under the same names, and for a command argument the
//! choices' messages and the marker trait.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned as _;

use crate::common::{Context, kebab, refuse_kept_message_id};

#[allow(
    clippy::needless_pass_by_value,
    reason = "lib.rs hands a derive its input as `fn(DeriveInput)`"
)]
pub(crate) fn derive_command_arg(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    command_arg(Context::of_crate(), input)
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "lib.rs hands a derive its input as `fn(DeriveInput)`"
)]
pub(crate) fn derive_query_value(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    query_value(input)
}

/// What a derive calls the type it is on, in its errors.
#[derive(Clone, Copy)]
enum Noun {
    Argument,
    QueryValue,
}

impl Noun {
    fn phrase(self) -> &'static str {
        match self {
            Noun::Argument => "a command argument",
            Noun::QueryValue => "a query value",
        }
    }
}

/// The path of the commands folder's model, as an expansion names it.
fn folder() -> TokenStream {
    quote! { ::dukui::__private::folder }
}

fn command_arg(context: &Context, input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    reject_generics(input, Noun::Argument)?;
    let name = &input.ident;
    let folder = folder();
    let (shape, extra) = match &input.data {
        syn::Data::Enum(data) => {
            let (tracking, messages) = require_choices(context, name, data)?;
            let plain = data.variants.iter().map(|variant| (&variant.ident, TokenStream::new()));
            let choices = choices_impl(name, data, &messages);
            (variants_shape(plain), quote! { #tracking #choices })
        }
        syn::Data::Struct(data) => match &data.fields {
            syn::Fields::Named(fields) => {
                let checks = command_arg_checks(fields.named.iter().map(|field| &field.ty));
                let exprs = field_exprs(fields);
                (quote! { #folder::Shape::Fields(::std::vec![#(#exprs),*]) }, checks)
            }
            syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                let inner = &fields.unnamed[0].ty;
                let checks = command_arg_checks(std::iter::once(inner));
                let new_id = new_id_impl(name, inner);
                let inner_type = folder_type_of(inner);
                (quote! { #folder::Shape::Newtype(#inner_type) }, quote! { #checks #new_id })
            }
            syn::Fields::Unnamed(fields) => {
                return Err(syn::Error::new_spanned(
                    fields,
                    format!(
                        "`{name}` is a tuple struct of {} fields, which a command argument \
                         cannot be. Name the fields, or keep one field to make a newtype.",
                        fields.unnamed.len()
                    ),
                ));
            }
            syn::Fields::Unit => {
                return Err(syn::Error::new_spanned(
                    name,
                    format!(
                        "`{name}` has no fields, so a command argument cannot carry a value. \
                         Give it fields, or make it an enum of plain variants."
                    ),
                ));
            }
        },
        syn::Data::Union(data) => {
            return Err(union_error(name, data.union_token.span, Noun::Argument));
        }
    };
    let folder_type = folder_type_impl(name, &shape);
    let serde = serde_impls(name, &input.data);
    Ok(quote! {
        #folder_type
        #serde
        impl ::dukui::CommandArg for #name {}
        #extra
    })
}

fn query_value(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    reject_generics(input, Noun::QueryValue)?;
    let name = &input.ident;
    let folder = folder();
    let shape = match &input.data {
        syn::Data::Struct(data) => match &data.fields {
            syn::Fields::Named(fields) => {
                let fields = field_exprs(fields);
                quote! { #folder::Shape::Fields(::std::vec![#(#fields),*]) }
            }
            syn::Fields::Unnamed(fields) => {
                return Err(syn::Error::new_spanned(
                    fields,
                    format!(
                        "`{name}` is a tuple struct, which a query value cannot be. Name its fields."
                    ),
                ));
            }
            syn::Fields::Unit => {
                return Err(syn::Error::new_spanned(
                    name,
                    format!(
                        "`{name}` has no fields, so a query cannot answer with anything in it. \
                         Give it fields."
                    ),
                ));
            }
        },
        syn::Data::Enum(data) if data.variants.is_empty() => {
            return Err(syn::Error::new_spanned(
                name,
                format!(
                    "`{name}` has no variants, so a query could never answer with one. Give it \
                     its variants."
                ),
            ));
        }
        syn::Data::Enum(data) => {
            let mut variants = Vec::new();
            for variant in &data.variants {
                let fields = match &variant.fields {
                    syn::Fields::Unit => Vec::new(),
                    syn::Fields::Named(fields) => field_exprs(fields),
                    syn::Fields::Unnamed(fields) => {
                        return Err(syn::Error::new_spanned(
                            fields,
                            format!(
                                "`{name}::{}` has unnamed fields, which a query value cannot \
                                 have. Name them.",
                                variant.ident
                            ),
                        ));
                    }
                };
                variants.push((&variant.ident, quote! { #(#fields),* }));
            }
            variants_shape(variants.into_iter())
        }
        syn::Data::Union(data) => {
            return Err(union_error(name, data.union_token.span, Noun::QueryValue));
        }
    };
    let folder_type = folder_type_impl(name, &shape);
    let serde = serde_impls(name, &input.data);
    Ok(quote! { #folder_type #serde })
}

fn reject_generics(input: &syn::DeriveInput, noun: Noun) -> syn::Result<()> {
    if input.generics.params.is_empty() {
        return Ok(());
    }
    Err(syn::Error::new_spanned(
        &input.generics,
        format!(
            "`{}` has generic parameters, which the commands folder cannot name, so it cannot \
             be {}. Write one type for each use.",
            input.ident,
            noun.phrase()
        ),
    ))
}

fn union_error(name: &syn::Ident, span: Span, noun: Noun) -> syn::Error {
    syn::Error::new(
        span,
        format!(
            "`{name}` is a union, which cannot be {}. Use an enum of plain variants or a struct \
             of named fields.",
            noun.phrase()
        ),
    )
}

/// Checks that each variant of the enum is plain and has its Fluent
/// message, and returns the tokens that make the compiler watch the
/// files the messages are in, with each variant's message in the order
/// of the variants: its ID, and its English entry.
fn require_choices(
    context: &Context,
    name: &syn::Ident,
    data: &syn::DataEnum,
) -> syn::Result<(TokenStream, Vec<(String, String)>)> {
    if data.variants.is_empty() {
        return Err(syn::Error::new_spanned(
            name,
            format!(
                "`{name}` has no variants, so a person would have nothing to pick. Give it its \
                 choices."
            ),
        ));
    }
    for variant in &data.variants {
        if !matches!(variant.fields, syn::Fields::Unit) {
            return Err(syn::Error::new_spanned(
                &variant.fields,
                format!(
                    "`{name}::{}` has fields, but the variants of an enum argument are choices a \
                     person picks from. Make it a plain variant, or make `{name}` a struct.",
                    variant.ident
                ),
            ));
        }
    }
    let messages =
        context.messages.as_ref().map_err(|reason| syn::Error::new(name.span(), reason))?;
    let enum_id = kebab(&name.to_string());
    let mut found = Vec::new();
    for variant in &data.variants {
        let variant_id = kebab(&variant.ident.to_string());
        let id = match &context.library {
            Some(library) => format!("{library}-{enum_id}-{variant_id}"),
            None => format!("{enum_id}-{variant_id}"),
        };
        refuse_kept_message_id(&id, variant.ident.span())?;
        let message = messages.require(&id, &in_words(&variant_id), variant.ident.span())?;
        let source = message.source.clone();
        found.push((id, source));
    }
    Ok((messages.tracking(), found))
}

/// The `Choices` impl of an enum of plain variants: the variants in the
/// order they are declared, each read through its one of `messages`, which
/// carries its English entry for a person whose languages the app has no
/// translation for.
fn choices_impl(
    name: &syn::Ident,
    data: &syn::DataEnum,
    messages: &[(String, String)],
) -> TokenStream {
    let variants: Vec<_> = data.variants.iter().map(|variant| &variant.ident).collect();
    let (ids, sources): (Vec<_>, Vec<_>) =
        messages.iter().map(|(id, source)| (id, source)).unzip();
    quote! {
        impl ::dukui::Choices for #name {
            fn all() -> &'static [#name] {
                &[#(#name::#variants),*]
            }

            fn label(&self) -> ::dukui::Text {
                match self {
                    #(#name::#variants => ::dukui::Text::message_in(#ids, #sources),)*
                }
            }
        }
    }
}

/// A kebab-case name as words with a capital: `date-changed` is
/// `Date changed`.
fn in_words(kebab_name: &str) -> String {
    let words = kebab_name.replace('-', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}

/// `Shape::Variants` of the variants, each its identifier and the tokens
/// of its fields.
fn variants_shape<'a>(
    variants: impl Iterator<Item = (&'a syn::Ident, TokenStream)>,
) -> TokenStream {
    let folder = folder();
    let variants = variants.map(|(ident, fields)| {
        let name = kebab(&ident.to_string());
        quote! { #folder::Variant { name: #name.to_owned(), fields: ::std::vec![#fields] } }
    });
    quote! { #folder::Shape::Variants(::std::vec![#(#variants),*]) }
}

/// One `Field` of the folder for each named field, its type named
/// through `FolderType` with the span of the field's type, so a type the
/// folder cannot name is reported there.
fn field_exprs(fields: &syn::FieldsNamed) -> Vec<TokenStream> {
    let folder = folder();
    fields
        .named
        .iter()
        .filter_map(|field| {
            let name = kebab(&field.ident.as_ref()?.to_string());
            let reference = folder_type_of(&field.ty);
            Some(quote! { #folder::Field { name: #name.to_owned(), ty: #reference } })
        })
        .collect()
}

/// The call that names `ty` in the folder, spanned on the type.
fn folder_type_of(ty: &syn::Type) -> TokenStream {
    let folder = folder();
    quote_spanned! { ty.span() => <#ty as #folder::FolderType>::folder_type(types) }
}

/// A check that each type is a `CommandArg`, spanned on the type, so the
/// error points at the field.
fn command_arg_checks<'a>(types: impl Iterator<Item = &'a syn::Type>) -> TokenStream {
    let checks = types.map(|ty| quote_spanned! { ty.span() => let _ = assert_command_arg::<#ty>; });
    quote! {
        const _: () = {
            fn assert_command_arg<T: ::dukui::CommandArg>() {}
            #(#checks)*
        };
    }
}

fn folder_type_impl(name: &syn::Ident, shape: &TokenStream) -> TokenStream {
    let folder = folder();
    let id = kebab(&name.to_string());
    quote! {
        impl #folder::FolderType for #name {
            #[allow(unused_variables, reason = "a plain enum names no type")]
            fn folder_type(types: &mut #folder::Types) -> #folder::TypeRef {
                types.declare::<Self>(#id, |types| #shape)
            }
        }
    }
}

/// `Serialize` and `Deserialize` under the names the commands folder
/// gives: fields and variants in kebab case. serde's own derive writes
/// them, through a copy of the type's shape that names the type as
/// `remote`, so the type derives neither and an app needs no dependency
/// on serde of its own. The copy stands beside the names of the app's
/// types, so its own name is one no app uses.
fn serde_impls(name: &syn::Ident, data: &syn::Data) -> TokenStream {
    let id = kebab(&name.to_string());
    let remote = name.to_string();
    let renamed = |ident: &syn::Ident| {
        let key = kebab(&ident.to_string());
        quote! { #[serde(rename = #key)] }
    };
    let fields = |fields: &syn::Fields| match fields {
        syn::Fields::Named(fields) => {
            let fields = fields.named.iter().filter_map(|field| {
                let (ident, ty) = (field.ident.as_ref()?, &field.ty);
                let rename = renamed(ident);
                Some(quote! { #rename #ident: #ty })
            });
            quote! { { #(#fields),* } }
        }
        syn::Fields::Unnamed(fields) => {
            let types = fields.unnamed.iter().map(|field| &field.ty);
            quote! { (#(#types),*) }
        }
        syn::Fields::Unit => TokenStream::new(),
    };
    let shape = match data {
        syn::Data::Struct(data) => {
            let body = fields(&data.fields);
            let end = matches!(data.fields, syn::Fields::Unnamed(_)).then(|| quote!(;));
            quote! { struct __DukuiShape #body #end }
        }
        syn::Data::Enum(data) => {
            let variants = data.variants.iter().map(|variant| {
                let (ident, body) = (&variant.ident, fields(&variant.fields));
                let rename = renamed(ident);
                quote! { #rename #ident #body }
            });
            quote! { enum __DukuiShape { #(#variants),* } }
        }
        // Both derives refuse a union before this.
        syn::Data::Union(_) => return TokenStream::new(),
    };
    quote! {
        const _: () = {
            #[derive(::dukui::serde::Serialize, ::dukui::serde::Deserialize)]
            #[serde(crate = "::dukui::serde", remote = #remote, rename = #id)]
            #[allow(dead_code, deprecated, reason = "only serde's code reads the copy")]
            #shape

            impl ::dukui::serde::Serialize for #name {
                fn serialize<S: ::dukui::serde::Serializer>(
                    &self,
                    serializer: S,
                ) -> ::core::result::Result<S::Ok, S::Error> {
                    __DukuiShape::serialize(self, serializer)
                }
            }

            impl<'de> ::dukui::serde::Deserialize<'de> for #name {
                fn deserialize<D: ::dukui::serde::Deserializer<'de>>(
                    deserializer: D,
                ) -> ::core::result::Result<Self, D::Error> {
                    __DukuiShape::deserialize(deserializer)
                }
            }
        };
    }
}

/// `impl NewId` for a newtype of `u64` or `u128`, spelled so.
fn new_id_impl(name: &syn::Ident, inner: &syn::Type) -> TokenStream {
    let syn::Type::Path(path) = inner else { return TokenStream::new() };
    if path.qself.is_some() || !(path.path.is_ident("u64") || path.path.is_ident("u128")) {
        return TokenStream::new();
    }
    quote! {
        impl ::dukui::NewId for #name {
            fn from_random(bits: u128) -> Self {
                #name(<#inner as ::dukui::NewId>::from_random(bits))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{command_arg, query_value};
    use crate::common::Context;

    const ORDER: &str = "note-order-title = Title\nnote-order-date-changed = Date changed\n";

    /// The expansion's tokens with every space removed, to look for a
    /// piece of it however the tokens are spaced.
    fn flat(tokens: impl quote::ToTokens) -> String {
        tokens.to_token_stream().to_string().split_whitespace().collect()
    }

    fn arg(ftl: &str, library: Option<&str>, input: &syn::DeriveInput) -> syn::Result<String> {
        command_arg(&Context::for_tests(ftl, library), input).map(flat)
    }

    fn error_of(result: syn::Result<String>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn an_enum_of_plain_variants_is_variants_with_a_message_each() {
        let input = syn::parse_quote! { enum NoteOrder { Title, DateChanged } };
        let tokens = arg(ORDER, None, &input).unwrap();
        assert!(tokens.contains("impl::dukui::CommandArgforNoteOrder{}"));
        assert!(tokens.contains(r#"declare::<Self>("note-order","#));
        assert!(tokens.contains("Shape::Variants"));
        assert!(tokens.contains(r#"name:"title".to_owned()"#));
        assert!(tokens.contains(r#"name:"date-changed".to_owned()"#));
        assert!(tokens.contains(
            r#"NoteOrder::Title=>::dukui::Text::message_in("note-order-title","note-order-title=Title\n")"#
        ));
    }

    #[test]
    fn a_missing_choice_message_names_the_line_to_add() {
        let input: syn::DeriveInput = syn::parse_quote! { enum NoteOrder { Title, DateChanged } };
        let error = error_of(arg("note-order-title = Title\n", None, &input));
        assert_eq!(
            error,
            "`note-order-date-changed` is not in i18n/en-US. Add a line such as \
             `note-order-date-changed = Date changed` to i18n/en-US/main.ftl."
        );
    }

    #[test]
    fn a_library_puts_its_name_before_each_choice() {
        let input: syn::DeriveInput = syn::parse_quote! { enum Order { Title } };
        let error = error_of(arg("order-title = Title\n", Some("acme-chat"), &input));
        assert!(error.starts_with("`acme-chat-order-title` is not in"), "{error}");
        let input: syn::DeriveInput = syn::parse_quote! { enum Order { Title } };
        assert!(arg("acme-chat-order-title = Title\n", Some("acme-chat"), &input).is_ok());
    }

    #[test]
    fn an_enum_variant_with_fields_is_refused() {
        let input = syn::parse_quote! { enum NoteOrder { Title(bool) } };
        assert_eq!(
            error_of(arg(ORDER, None, &input)),
            "`NoteOrder::Title` has fields, but the variants of an enum argument are choices a \
             person picks from. Make it a plain variant, or make `NoteOrder` a struct."
        );
    }

    #[test]
    fn a_record_names_each_field_and_checks_it_is_an_argument() {
        let input = syn::parse_quote! { struct Range { first_note: u64, last_note: Option<u64> } };
        let tokens = arg("", None, &input).unwrap();
        assert!(tokens.contains("Shape::Fields"));
        assert!(tokens.contains(r#"name:"first-note".to_owned()"#));
        assert!(
            tokens.contains("<u64as::dukui::__private::folder::FolderType>::folder_type(types)")
        );
        assert!(tokens.contains("assert_command_arg::<Option<u64>>"));
        assert!(!tokens.contains("NewId"));
    }

    #[test]
    fn a_newtype_of_a_64_bit_integer_is_also_a_new_id() {
        let input = syn::parse_quote! { struct NoteId(u64); };
        let tokens = arg("", None, &input).unwrap();
        assert!(tokens.contains("Shape::Newtype(<u64as"));
        assert!(tokens.contains("impl::dukui::NewIdforNoteId"));
        assert!(tokens.contains("NoteId(<u64as::dukui::NewId>::from_random(bits))"));
        let input = syn::parse_quote! { struct BigId(u128); };
        assert!(arg("", None, &input).unwrap().contains("<u128as::dukui::NewId>"));
    }

    #[test]
    fn a_newtype_of_another_type_is_not_a_new_id() {
        let input = syn::parse_quote! { struct Title(String); };
        let tokens = arg("", None, &input).unwrap();
        assert!(tokens.contains("Shape::Newtype"));
        assert!(!tokens.contains("NewId"));
    }

    #[test]
    fn a_tuple_struct_of_several_fields_is_refused() {
        let input = syn::parse_quote! { struct Pair(u64, u64); };
        assert_eq!(
            error_of(arg("", None, &input)),
            "`Pair` is a tuple struct of 2 fields, which a command argument cannot be. Name the \
             fields, or keep one field to make a newtype."
        );
    }

    #[test]
    fn a_struct_without_fields_is_refused() {
        let input = syn::parse_quote! { struct Marker; };
        assert_eq!(
            error_of(arg("", None, &input)),
            "`Marker` has no fields, so a command argument cannot carry a value. Give it \
             fields, or make it an enum of plain variants."
        );
    }

    #[test]
    fn a_union_is_refused() {
        let input = syn::parse_quote! { union Bits { whole: u64, half: u32 } };
        assert_eq!(
            error_of(arg("", None, &input)),
            "`Bits` is a union, which cannot be a command argument. Use an enum of plain \
             variants or a struct of named fields."
        );
    }

    #[test]
    fn generic_parameters_are_refused() {
        let input = syn::parse_quote! { struct Page<T> { items: Vec<T> } };
        assert_eq!(
            error_of(arg("", None, &input)),
            "`Page` has generic parameters, which the commands folder cannot name, so it cannot \
             be a command argument. Write one type for each use."
        );
    }

    #[test]
    fn a_missing_english_folder_is_reported_on_the_enum() {
        let context = Context { messages: Err("i18n/en-US is missing".into()), library: None };
        let input = syn::parse_quote! { enum NoteOrder { Title } };
        let error = command_arg(&context, &input).unwrap_err();
        assert_eq!(error.to_string(), "i18n/en-US is missing");
    }

    #[test]
    fn a_query_record_is_fields_and_needs_no_message() {
        let input = syn::parse_quote! { struct NoteSummary { id: NoteId, title: String } };
        let tokens = flat(query_value(&input).unwrap());
        assert!(tokens.contains("impl::dukui::__private::folder::FolderTypeforNoteSummary"));
        assert!(tokens.contains(r#"declare::<Self>("note-summary","#));
        assert!(tokens.contains(r#"name:"id".to_owned()"#));
        assert!(!tokens.contains("CommandArg"));
    }

    #[test]
    fn a_query_enum_has_plain_variants_and_variants_with_named_fields() {
        let input = syn::parse_quote! { enum Found { Nothing, Note { id: u64 } } };
        let tokens = flat(query_value(&input).unwrap());
        assert!(tokens.contains(r#"name:"nothing".to_owned(),fields:::std::vec!["#));
        assert!(tokens.contains(r#"name:"note".to_owned()"#));
        assert!(tokens.contains(r#"Field{name:"id".to_owned()"#));
    }

    #[test]
    fn a_query_value_refuses_unnamed_fields_and_generics() {
        let input = syn::parse_quote! { enum Found { Note(u64) } };
        assert_eq!(
            query_value(&input).unwrap_err().to_string(),
            "`Found::Note` has unnamed fields, which a query value cannot have. Name them."
        );
        let input = syn::parse_quote! { struct Pair(u64, u64); };
        assert_eq!(
            query_value(&input).unwrap_err().to_string(),
            "`Pair` is a tuple struct, which a query value cannot be. Name its fields."
        );
        let input = syn::parse_quote! { struct Page<T> { items: Vec<T> } };
        assert!(
            query_value(&input)
                .unwrap_err()
                .to_string()
                .ends_with("cannot be a query value. Write one type for each use.")
        );
    }

    #[test]
    fn serde_s_traits_are_written_under_the_folder_s_names() {
        let input = syn::parse_quote! { struct Range { first_note: u64, r#type: bool } };
        let tokens = arg("", None, &input).unwrap();
        assert!(tokens.contains(r#"remote="Range",rename="range""#));
        assert!(tokens.contains(r#"#[serde(rename="first-note")]first_note:u64"#));
        assert!(tokens.contains(r#"#[serde(rename="type")]r#type:bool"#));
        assert!(tokens.contains("impl::dukui::serde::SerializeforRange"));
        assert!(tokens.contains("impl<'de>::dukui::serde::Deserialize<'de>forRange"));
        let input = syn::parse_quote! { enum Found { NotFound, Note { note_id: u64 } } };
        let tokens = flat(query_value(&input).unwrap());
        assert!(tokens.contains(r#"#[serde(rename="not-found")]NotFound"#));
        assert!(tokens.contains(r#"#[serde(rename="note-id")]note_id:u64"#));
        assert!(tokens.contains("impl::dukui::serde::SerializeforFound"));
    }

    #[test]
    fn an_enum_without_variants_is_refused() {
        let input: syn::DeriveInput = syn::parse_quote! { enum NoteOrder {} };
        let error = error_of(arg("", None, &input));
        assert!(error.starts_with("`NoteOrder` has no variants, so a person would have nothing"));
        let error = query_value(&input).unwrap_err().to_string();
        assert!(error.starts_with("`NoteOrder` has no variants, so a query could never answer"));
    }

    #[test]
    fn a_choice_cannot_take_a_message_id_dukui_keeps() {
        let input: syn::DeriveInput = syn::parse_quote! { enum DukuiMode { Dark } };
        let error = error_of(arg("dukui-mode-dark = Dark\n", None, &input));
        assert!(error.starts_with("`dukui-mode-dark` begins with `dukui-`"), "{error}");
    }
}
