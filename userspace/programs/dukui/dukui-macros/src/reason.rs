// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(Reason)]` (section 25.5 of the design): an error's sentence
//! for the person from a Fluent ID on each variant, and its `Display`
//! and `Error` for developers.

use std::collections::BTreeSet;

use proc_macro2::{Span, TokenStream};
use quote::quote;

use crate::common::{Context, kebab, refuse_kept_message_id};
use crate::fluent::Messages;

#[allow(
    clippy::needless_pass_by_value,
    reason = "lib.rs hands a derive its input as `fn(DeriveInput)`"
)]
pub(crate) fn derive(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    expand(Context::of_crate(), input)
}

/// One variant of an enum, or the struct itself: the message it says and
/// what the message takes from it.
struct Case {
    /// How a pattern names it: `Self::NoAccess`, or `Self` for a struct.
    path: TokenStream,
    id: String,
    shape: Shape,
}

enum Shape {
    Unit,
    /// Named fields: those that are message arguments, and the source.
    Named {
        arguments: Vec<Argument>,
        source: Option<syn::Ident>,
    },
    /// A tuple whose only field is the source.
    Source,
}

struct Argument {
    /// The field.
    field: syn::Ident,
    /// What a pattern binds it to: never the field's own name, which could
    /// hide the formatter `f` or another name the expansion uses.
    binding: syn::Ident,
    name: String,
}

impl Case {
    fn source(&self) -> bool {
        matches!(self.shape, Shape::Source | Shape::Named { source: Some(_), .. })
    }

    /// The pattern that binds the arguments and, when asked, the source.
    fn pattern(&self, arguments: bool, source: bool) -> TokenStream {
        let path = &self.path;
        match &self.shape {
            Shape::Unit => quote! { #path },
            Shape::Source if source => quote! { #path(source) },
            Shape::Source => quote! { #path(..) },
            Shape::Named { arguments: found, source: field } => {
                let bound = found
                    .iter()
                    .filter(|_| arguments)
                    .map(|Argument { field, binding, .. }| quote!(#field: #binding));
                let field = field
                    .iter()
                    .filter(|_| source)
                    .map(|field| quote!(#field: field_source))
                    .collect::<Vec<_>>();
                quote! { #path { #(#bound,)* #(#field,)* .. } }
            }
        }
    }

    /// The bound source, as a pattern binds it.
    fn source_binding(&self) -> Option<syn::Ident> {
        match &self.shape {
            Shape::Unit => None,
            Shape::Source => Some(syn::Ident::new("source", Span::call_site())),
            Shape::Named { source, .. } => {
                source.as_ref().map(|_| syn::Ident::new("field_source", Span::call_site()))
            }
        }
    }

    fn arguments(&self) -> &[Argument] {
        match &self.shape {
            Shape::Named { arguments, .. } => arguments,
            Shape::Unit | Shape::Source => &[],
        }
    }
}

fn expand(context: &Context, input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let cases = match &input.data {
        syn::Data::Enum(data) => data
            .variants
            .iter()
            .map(|variant| {
                let ident = &variant.ident;
                case(
                    context,
                    &format!("{name}::{ident}"),
                    quote! { Self::#ident },
                    &variant.attrs,
                    &variant.fields,
                    variant,
                )
            })
            .collect::<syn::Result<Vec<_>>>()?,
        syn::Data::Struct(data) => {
            vec![case(
                context,
                &name.to_string(),
                quote! { Self },
                &input.attrs,
                &data.fields,
                name,
            )?]
        }
        syn::Data::Union(data) => {
            return Err(syn::Error::new(
                data.union_token.span,
                format!(
                    "`{name}` is a union, which cannot be a `Reason`. Use an enum or a struct."
                ),
            ));
        }
    };
    let tracking =
        context.messages.as_ref().map_or_else(|_| TokenStream::new(), Messages::tracking);
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();

    let reasons = cases.iter().map(|case| {
        let pattern = case.pattern(true, false);
        let id = &case.id;
        let arguments = case.arguments().iter().map(|Argument { binding, name, .. }| {
            quote! { .arg(#name, ::dukui::__private::TextArg::into_arg(#binding)) }
        });
        let source = context.messages.as_ref().ok().and_then(|messages| messages.get(id));
        match source {
            Some(message) => {
                let source = &message.source;
                quote! { #pattern => ::dukui::Text::message_in(#id, #source) #(#arguments)* }
            }
            None => quote! { #pattern => ::dukui::Text::message(#id) #(#arguments)* },
        }
    });
    let displays = cases.iter().map(|case| {
        let pattern = case.pattern(true, true);
        let fields: Vec<String> =
            case.arguments().iter().map(|argument| format!("{}: {{:?}}", argument.name)).collect();
        let mut format = case.id.clone();
        if !fields.is_empty() {
            format.push_str(&format!(" ({})", fields.join(", ")));
        }
        if case.source() {
            format.push_str(": {}");
        }
        let values = case.arguments().iter().map(|argument| &argument.binding);
        let source = case.source_binding();
        quote! { #pattern => ::std::write!(f, #format, #(#values,)* #source) }
    });
    let sources = cases.iter().filter(|case| case.source()).map(|case| {
        let pattern = case.pattern(false, true);
        let source = case.source_binding();
        quote! { #pattern => ::std::option::Option::Some(#source as &(dyn ::std::error::Error + 'static)) }
    });
    let any_source = cases.iter().any(Case::source);
    let source_fn = any_source.then(|| {
        quote! {
            fn source(&self) -> ::std::option::Option<&(dyn ::std::error::Error + 'static)> {
                match self {
                    #(#sources,)*
                    _ => ::std::option::Option::None,
                }
            }
        }
    });
    // An enum with no variants has nothing to match; `*self` is never read.
    let (reason_match, display_match) = if cases.is_empty() {
        (quote! { match *self {} }, quote! { match *self {} })
    } else {
        (quote! { match self { #(#reasons,)* } }, quote! { match self { #(#displays,)* } })
    };
    Ok(quote! {
        impl #impl_generics ::dukui::Reason for #name #type_generics #where_clause {
            fn reason(&self) -> ::dukui::Text {
                #reason_match
            }
        }

        impl #impl_generics ::std::fmt::Display for #name #type_generics #where_clause {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                #display_match
            }
        }

        impl #impl_generics ::std::error::Error for #name #type_generics #where_clause {
            #source_fn
        }

        #tracking
    })
}

/// Reads one variant's or the struct's `#[reason]` and fields, and checks
/// the message against the English file.
fn case(
    context: &Context,
    name: &str,
    path: TokenStream,
    attrs: &[syn::Attribute],
    fields: &syn::Fields,
    owner: &impl quote::ToTokens,
) -> syn::Result<Case> {
    let id = reason_id(name, attrs, owner)?;
    let shape = shape(name, fields)?;
    let case = Case { path, id: id.value(), shape };
    check_message(context, name, &id, &case)?;
    Ok(case)
}

fn reason_id(
    name: &str,
    attrs: &[syn::Attribute],
    owner: &impl quote::ToTokens,
) -> syn::Result<syn::LitStr> {
    let Some(attr) = attrs.iter().find(|attr| attr.path().is_ident("reason")) else {
        return Err(syn::Error::new_spanned(
            owner,
            format!(
                "`{name}` has no `#[reason(\"message-id\")]`. Add one that names the message \
                 that says what went wrong."
            ),
        ));
    };
    attr.parse_args::<syn::LitStr>().map_err(|_| {
        syn::Error::new_spanned(
            attr,
            "`#[reason(..)]` takes the message's ID as a string, such as \
             `#[reason(\"note-error-disk-full\")]`",
        )
    })
}

fn shape(name: &str, fields: &syn::Fields) -> syn::Result<Shape> {
    let is_source =
        |field: &syn::Field| field.attrs.iter().any(|attr| attr.path().is_ident("source"));
    match fields {
        syn::Fields::Unit => Ok(Shape::Unit),
        syn::Fields::Unnamed(fields) if fields.unnamed.is_empty() => Ok(Shape::Unit),
        syn::Fields::Unnamed(fields) => match fields.unnamed.first() {
            Some(field) if fields.unnamed.len() == 1 && is_source(field) => Ok(Shape::Source),
            _ => Err(syn::Error::new_spanned(
                fields,
                format!(
                    "`{name}` has an unnamed field that is not its `#[source]`. A message \
                     argument needs a name: name the field, or mark it `#[source]` if it is \
                     the error's cause."
                ),
            )),
        },
        syn::Fields::Named(fields) => {
            let mut arguments = Vec::new();
            let mut source = None;
            for field in &fields.named {
                let Some(ident) = &field.ident else { continue };
                if !is_source(field) {
                    arguments.push(Argument {
                        field: ident.clone(),
                        binding: quote::format_ident!("field_{}", ident),
                        name: kebab(&ident.to_string()),
                    });
                } else if source.replace(ident.clone()).is_some() {
                    return Err(syn::Error::new_spanned(
                        field,
                        format!("`{name}` has more than one `#[source]`. An error has one cause."),
                    ));
                }
            }
            Ok(Shape::Named { arguments, source })
        }
    }
}

/// Checks the message's ID against the library's rule and the English
/// file: it exists, has a value, and takes only the fields' names.
fn check_message(context: &Context, name: &str, id: &syn::LitStr, case: &Case) -> syn::Result<()> {
    let value = &case.id;
    refuse_kept_message_id(value, id.span())?;
    if let Some(library) = &context.library
        && !value.starts_with(&format!("{library}-"))
    {
        return Err(syn::Error::new(
            id.span(),
            format!(
                "`{value}` does not begin with `{library}-`: the library `{library}` names its \
                 messages with its own name first, so they never clash with an app's"
            ),
        ));
    }
    let messages =
        context.messages.as_ref().map_err(|reason| syn::Error::new(id.span(), reason))?;
    let message = messages.require(value, "What went wrong, in a sentence.", id.span())?;
    if message.value.is_none() {
        return Err(syn::Error::new(
            id.span(),
            format!(
                "`{value}` has no value, only attributes. Give it one, such as `{value} = What \
                 went wrong, in a sentence.`"
            ),
        ));
    }
    let known: BTreeSet<&str> = case.arguments().iter().map(|a| a.name.as_str()).collect();
    for variable in message.variables() {
        if known.contains(variable) {
            continue;
        }
        let source = match &case.shape {
            Shape::Named { source: Some(source), .. } => Some(kebab(&source.to_string())),
            _ => None,
        };
        let why = if source.as_deref() == Some(variable) {
            format!("which `{name}` keeps as its `#[source]`, not as an argument")
        } else {
            format!("which `{name}` does not have")
        };
        return Err(syn::Error::new(
            id.span(),
            format!("`{value}` uses `${variable}`, {why}. Add the field, or change the message."),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::expand;
    use crate::common::Context;

    const MESSAGES: &str = "note-error-disk-full = The disk is full.\n\
        note-error-no-access = Notes is not allowed to write to { $folder }.\n\
        note-error-unreadable = The note's file is damaged.\n\
        note-error-only-attribute =\n    .card = Nothing\n";

    fn flat(tokens: impl quote::ToTokens) -> String {
        tokens.to_token_stream().to_string().split_whitespace().collect()
    }

    fn reason(ftl: &str, library: Option<&str>, input: &syn::DeriveInput) -> syn::Result<String> {
        expand(&Context::for_tests(ftl, library), input).map(flat)
    }

    fn error_of(ftl: &str, input: &syn::DeriveInput) -> String {
        reason(ftl, None, input).unwrap_err().to_string()
    }

    #[test]
    fn each_variant_says_its_message_with_its_fields_as_arguments() {
        let input: syn::DeriveInput = syn::parse_quote! {
            enum StoreError {
                #[reason("note-error-disk-full")]
                DiskFull,
                #[reason("note-error-no-access")]
                NoAccess { folder: String },
                #[reason("note-error-unreadable")]
                Unreadable(#[source] std::io::Error),
            }
        };
        let tokens = reason(MESSAGES, None, &input).unwrap();
        assert!(
            tokens.contains(r#"Self::DiskFull=>::dukui::Text::message_in("note-error-disk-full","note-error-disk-full=Thediskisfull.\n"),"#)
        );
        assert!(tokens.contains(
            r#"Self::NoAccess{folder:field_folder,..}=>::dukui::Text::message_in("note-error-no-access","note-error-no-access=Notesisnotallowedtowriteto{$folder}.\n").arg("folder",::dukui::__private::TextArg::into_arg(field_folder))"#
        ));
        assert!(
            tokens.contains(
                r#"Self::Unreadable(..)=>::dukui::Text::message_in("note-error-unreadable","note-error-unreadable=Thenote'sfileisdamaged.\n")"#
            )
        );
    }

    #[test]
    fn display_gives_the_id_the_fields_and_the_source_to_developers() {
        let input: syn::DeriveInput = syn::parse_quote! {
            enum StoreError {
                #[reason("note-error-no-access")]
                NoAccess { folder: String },
                #[reason("note-error-unreadable")]
                Unreadable(#[source] std::io::Error),
            }
        };
        let tokens = reason(MESSAGES, None, &input).unwrap();
        assert!(
            tokens
                .contains(r#"::std::write!(f,"note-error-no-access(folder:{:?})",field_folder,)"#)
        );
        assert!(tokens.contains(r#"::std::write!(f,"note-error-unreadable:{}",source)"#));
    }

    #[test]
    fn the_source_is_returned_by_the_error_trait() {
        let input: syn::DeriveInput = syn::parse_quote! {
            enum StoreError {
                #[reason("note-error-disk-full")]
                DiskFull,
                #[reason("note-error-unreadable")]
                Unreadable(#[source] std::io::Error),
            }
        };
        let tokens = reason(MESSAGES, None, &input).unwrap();
        assert!(tokens.contains("fnsource(&self)"));
        assert!(tokens.contains("Self::Unreadable(source)=>::std::option::Option::Some(sourceas&(dyn::std::error::Error+'static))"));
        let input: syn::DeriveInput =
            syn::parse_quote! { enum E { #[reason("note-error-disk-full")] DiskFull } };
        assert!(!reason(MESSAGES, None, &input).unwrap().contains("fnsource"));
    }

    #[test]
    fn a_struct_takes_its_reason_from_the_struct() {
        let input: syn::DeriveInput = syn::parse_quote! {
            #[reason("note-error-no-access")]
            struct NoAccess { folder: String }
        };
        let tokens = reason(MESSAGES, None, &input).unwrap();
        assert!(tokens.contains(
            r#"Self{folder:field_folder,..}=>::dukui::Text::message_in("note-error-no-access","note-error-no-access=Notesisnotallowedtowriteto{$folder}.\n")"#
        ));
    }

    #[test]
    fn a_message_that_is_not_in_the_english_file_names_the_line_to_add() {
        let input: syn::DeriveInput =
            syn::parse_quote! { enum E { #[reason("note-error-gone")] Gone } };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`note-error-gone` is not in i18n/en-US. Add a line such as `note-error-gone = What \
             went wrong, in a sentence.` to i18n/en-US/main.ftl."
        );
    }

    #[test]
    fn a_message_with_only_attributes_is_refused() {
        let input: syn::DeriveInput =
            syn::parse_quote! { enum E { #[reason("note-error-only-attribute")] Gone } };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`note-error-only-attribute` has no value, only attributes. Give it one, such as \
             `note-error-only-attribute = What went wrong, in a sentence.`"
        );
    }

    #[test]
    fn a_variable_the_variant_does_not_have_is_refused() {
        let input: syn::DeriveInput = syn::parse_quote! {
            enum StoreError { #[reason("note-error-no-access")] NoAccess }
        };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`note-error-no-access` uses `$folder`, which `StoreError::NoAccess` does not have. \
             Add the field, or change the message."
        );
    }

    #[test]
    fn a_variable_that_names_the_source_is_refused() {
        let input: syn::DeriveInput = syn::parse_quote! {
            enum StoreError {
                #[reason("note-error-no-access")]
                NoAccess { #[source] folder: std::io::Error },
            }
        };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`note-error-no-access` uses `$folder`, which `StoreError::NoAccess` keeps as its \
             `#[source]`, not as an argument. Add the field, or change the message."
        );
    }

    #[test]
    fn a_variant_without_a_reason_is_refused() {
        let input: syn::DeriveInput = syn::parse_quote! { enum E { Gone } };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`E::Gone` has no `#[reason(\"message-id\")]`. Add one that names the message that \
             says what went wrong."
        );
    }

    #[test]
    fn a_reason_that_is_not_a_string_is_refused() {
        let input: syn::DeriveInput = syn::parse_quote! { enum E { #[reason(gone)] Gone } };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`#[reason(..)]` takes the message's ID as a string, such as \
             `#[reason(\"note-error-disk-full\")]`"
        );
    }

    #[test]
    fn an_unnamed_field_that_is_not_the_source_is_refused() {
        let input: syn::DeriveInput =
            syn::parse_quote! { enum E { #[reason("note-error-disk-full")] Full(u64) } };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`E::Full` has an unnamed field that is not its `#[source]`. A message argument \
             needs a name: name the field, or mark it `#[source]` if it is the error's cause."
        );
    }

    #[test]
    fn two_sources_are_refused() {
        let input: syn::DeriveInput = syn::parse_quote! {
            enum E {
                #[reason("note-error-disk-full")]
                Full { #[source] first: std::io::Error, #[source] second: std::io::Error },
            }
        };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`E::Full` has more than one `#[source]`. An error has one cause."
        );
    }

    #[test]
    fn a_union_is_refused() {
        let input: syn::DeriveInput = syn::parse_quote! { union Bits { whole: u64 } };
        assert_eq!(
            error_of(MESSAGES, &input),
            "`Bits` is a union, which cannot be a `Reason`. Use an enum or a struct."
        );
    }

    #[test]
    fn a_library_keeps_its_messages_behind_its_name() {
        let input: syn::DeriveInput =
            syn::parse_quote! { enum E { #[reason("note-error-disk-full")] Full } };
        let error = reason(MESSAGES, Some("acme-chat"), &input).unwrap_err().to_string();
        assert_eq!(
            error,
            "`note-error-disk-full` does not begin with `acme-chat-`: the library `acme-chat` \
             names its messages with its own name first, so they never clash with an app's"
        );
        let input: syn::DeriveInput =
            syn::parse_quote! { enum E { #[reason("acme-chat-full")] Full } };
        assert!(reason("acme-chat-full = Full.\n", Some("acme-chat"), &input).is_ok());
    }

    #[test]
    fn a_reason_cannot_take_a_message_id_dukui_keeps() {
        let input: syn::DeriveInput = syn::parse_quote! { enum E { #[reason("dukui-full")] Full } };
        let error = reason("dukui-full = Full.\n", None, &input).unwrap_err().to_string();
        assert!(error.starts_with("`dukui-full` begins with `dukui-`"), "{error}");
    }

    #[test]
    fn a_field_named_like_the_formatter_does_not_hide_it() {
        let input: syn::DeriveInput = syn::parse_quote! {
            enum E { #[reason("note-error-no-access")] NoAccess { folder: String, f: u8 } }
        };
        let tokens = reason(MESSAGES, None, &input).unwrap();
        assert!(tokens.contains("f:field_f"), "{tokens}");
    }
}
