// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(Settings)]` (section 8.8 of the design): a model that is a set
//! of plain settings, with one command for each field that sets it.
//!
//! The derive writes the group as an enum that derives `Commands`, so every
//! rule of a command's attributes, messages and IDs is that derive's, and
//! the `impl Model`, whose `run` sets the field. `#[setting(..)]` takes a
//! command's attributes and `undo`; the field's value is stored by
//! `#[derive(Stored)]`, which the type derives beside this one.

use heck::ToUpperCamelCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::punctuated::Punctuated;

use crate::common::{kebab, site};

/// The command attributes a setting cannot have, each with why.
const REFUSED: [(&str, &str); 2] = [
    ("returns", "a setting's command answers with nothing"),
    ("long", "a setting's command starts no task"),
];

pub(crate) fn derive(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let fields = named_fields(input)?;
    let prefix = read_prefix(&input.attrs)?;
    let settings = fields.iter().map(Setting::read).collect::<syn::Result<Vec<_>>>()?;

    let group = format_ident!("{name}Command");
    let vis = &input.vis;
    let group_doc = format!("The commands that set the settings of [`{name}`].");
    let prefix = prefix.map(|prefix| quote! { prefix = #prefix, });
    let variants = settings.iter().map(Setting::variant);
    let arms = settings.iter().map(|setting| setting.run_arm(&group));
    // An enum without variants has no reference to match but through `*`.
    let run = if settings.is_empty() {
        quote! { let _ = cx; match command {} }
    } else {
        quote! { match command { #(#arms)* } }
    };
    let kept = kept_in_a_file(&input.attrs)?;
    // Only a file can hold what the commands refuse.
    let ranged = settings.iter().filter(|setting| kept.is_some() && setting.has_range());
    let holds = ranged.map(|setting| setting.hold(&group)).collect::<Vec<_>>();
    let hold = (!holds.is_empty()).then(|| {
        quote! {
            fn __hold_to_ranges(&mut self) -> ::std::vec::Vec<&'static str> {
                let mut out = ::std::vec::Vec::new();
                #(#holds)*
                out
            }
        }
    });
    let file = kept.map(|checked| {
        quote! {
            impl ::dukui::__private::folder::SettingsFile for #name {
                const CHECKED: bool = #checked;
            }
        }
    });
    let unused = (!settings.iter().any(|setting| setting.undo)).then(|| quote! { let _ = cx; });
    let unused = (!settings.is_empty()).then_some(unused).flatten();

    Ok(quote! {
        #[doc = #group_doc]
        #[derive(::dukui::Commands)]
        #[commands(#prefix model = #name)]
        #vis enum #group {
            #(#variants)*
        }

        #file

        impl ::dukui::Model for #name {
            type Command = #group;

            #hold

            fn run(&mut self, command: #group, cx: &mut ::dukui::ModelCx<#name>) {
                #unused
                #run
            }

            fn command_state(&self, command: &#group) -> ::dukui::CommandState {
                if ::dukui::Commands::in_range(command) {
                    ::dukui::CommandState::available()
                } else {
                    ::dukui::CommandState::unavailable(::dukui::Text::message(
                        "dukui-refused-out-of-range",
                    ))
                }
            }
        }
    })
}

/// The fields of the struct the derive is on.
fn named_fields(input: &syn::DeriveInput) -> syn::Result<&Punctuated<syn::Field, syn::Token![,]>> {
    let name = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            format!("`{name}` has generic parameters, which a settings model cannot have"),
        ));
    }
    match &input.data {
        syn::Data::Struct(syn::DataStruct { fields: syn::Fields::Named(fields), .. }) => {
            Ok(&fields.named)
        }
        _ => Err(syn::Error::new_spanned(
            name,
            format!(
                "`{name}` is not a struct with named fields, which a settings model is: each \
                 field is a setting, and has a command named after it"
            ),
        )),
    }
}

/// Whether the `#[stored(..)]` of the type names a file for it, and then
/// whether it has a `check` as well. What it says is `#[derive(Stored)]`'s to
/// hold right.
fn kept_in_a_file(attrs: &[syn::Attribute]) -> syn::Result<Option<bool>> {
    let (mut named, mut checked) = (false, false);
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("stored")) {
        let items =
            attr.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)?;
        named |= items.iter().any(|item| item.path().is_ident("name"));
        checked |= items.iter().any(|item| item.path().is_ident("check"));
    }
    Ok(named.then_some(checked))
}

/// The `prefix` of `#[settings(..)]`, if it names one.
fn read_prefix(attrs: &[syn::Attribute]) -> syn::Result<Option<syn::LitStr>> {
    let mut prefix = None;
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("settings")) {
        attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("prefix") {
                return Err(meta.error("a settings model takes `prefix = \"..\"` here"));
            }
            if prefix.replace(meta.value()?.parse()?).is_some() {
                return Err(meta.error("this is given twice"));
            }
            Ok(())
        })?;
    }
    Ok(prefix)
}

struct Setting<'a> {
    ident: &'a syn::Ident,
    ty: &'a syn::Type,
    /// The variant of the field's command.
    variant: syn::Ident,
    /// The field's doc comment.
    docs: Vec<&'a syn::Attribute>,
    /// The command attributes of its `#[setting(..)]`, as written.
    command: Vec<syn::Meta>,
    /// Whether a change is an undo step.
    undo: bool,
}

impl Setting<'_> {
    fn read(field: &syn::Field) -> syn::Result<Setting<'_>> {
        let Some(ident) = &field.ident else {
            return Err(syn::Error::new_spanned(field, "a setting has a name"));
        };
        let plain = ident.to_string();
        let plain = plain.strip_prefix("r#").unwrap_or(&plain);
        let variant = format_ident!("{}", plain.to_upper_camel_case(), span = ident.span());
        // The command's ID and message are named from the variant, which
        // must give the field's name back.
        if kebab(&variant.to_string()) != kebab(plain) {
            return Err(syn::Error::new_spanned(
                ident,
                format!(
                    "`{plain}` would make a command named `{}`, which is not the field's name. \
                     Name the field `{}`.",
                    kebab(&variant.to_string()),
                    kebab(&variant.to_string()).replace('-', "_")
                ),
            ));
        }
        let mut command = Vec::new();
        let mut undo = false;
        for attr in field.attrs.iter().filter(|attr| attr.path().is_ident("setting")) {
            let items =
                attr.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)?;
            for item in items {
                if item.path().is_ident("undo") {
                    if !matches!(item, syn::Meta::Path(_)) {
                        return Err(syn::Error::new_spanned(item, "`undo` takes no value"));
                    }
                    undo = true;
                    continue;
                }
                if let Some((name, why)) =
                    REFUSED.iter().find(|(name, _)| item.path().is_ident(name))
                {
                    return Err(syn::Error::new_spanned(
                        &item,
                        format!("{why}, so `{name}` does not fit `{plain}`"),
                    ));
                }
                command.push(item);
            }
        }
        if undo && command.iter().any(|item| item.path().is_ident("view")) {
            return Err(syn::Error::new_spanned(
                ident,
                format!(
                    "`{plain}` is `view`, which records no undo step, so `undo` does not fit it. \
                     Remove `undo`, or `view`."
                ),
            ));
        }
        let docs = field.attrs.iter().filter(|attr| attr.path().is_ident("doc")).collect();
        Ok(Setting { ident, ty: &field.ty, variant, docs, command, undo })
    }

    /// The field's variant, with its doc comment or one that names it, and
    /// its command attributes.
    fn variant(&self) -> TokenStream {
        let Setting { ty, variant, docs, command, .. } = self;
        let docs = if docs.is_empty() {
            let words = kebab(&variant.to_string()).replace('-', " ");
            let line = format!("Sets the setting \"{words}\".");
            quote! { #[doc = #line] }
        } else {
            quote! { #(#docs)* }
        };
        quote_spanned! { site(&variant)=>
            #docs
            #(#[command(#command)])*
            #variant(#ty),
        }
    }

    fn has_range(&self) -> bool {
        self.command.iter().any(|item| item.path().is_ident("range"))
    }

    /// Puts the field back to its default if its command would refuse what it
    /// holds.
    fn hold(&self, group: &syn::Ident) -> TokenStream {
        let Setting { ident, ty, variant, .. } = self;
        let key = kebab(ident.to_string().trim_start_matches("r#"));
        quote_spanned! { site(&ty)=>
            let command = #group::#variant(::core::clone::Clone::clone(&self.#ident));
            if !::dukui::Commands::in_range(&command) {
                self.#ident = <Self as ::core::default::Default>::default().#ident;
                out.push(#key);
            }
        }
    }

    fn run_arm(&self, group: &syn::Ident) -> TokenStream {
        let Setting { ident, ty, variant, undo, .. } = self;
        if *undo {
            quote_spanned! { site(&ty)=>
                #group::#variant(value) => {
                    let before = ::core::mem::replace(&mut self.#ident, value);
                    cx.undo(#group::#variant(before));
                }
            }
        } else {
            quote_spanned! { site(&ty)=> #group::#variant(value) => self.#ident = value, }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::derive;

    fn flat(tokens: impl quote::ToTokens) -> String {
        tokens.to_token_stream().to_string().split_whitespace().collect()
    }

    fn expanded(input: &syn::DeriveInput) -> String {
        flat(derive(input).expect("the type derives `Settings`"))
    }

    fn error_of(input: &syn::DeriveInput) -> String {
        derive(input).unwrap_err().to_string()
    }

    #[test]
    fn a_stored_type_with_a_range_holds_what_was_read_to_it() {
        let code = expanded(&syn::parse_quote! {
            #[stored(name = "prefs")]
            struct Prefs {
                #[setting(range = 8..=72)]
                font_size: u16,
                bold: bool,
            }
        });
        assert!(code.contains("fn__hold_to_ranges(&mutself)"), "{code}");
        assert!(code.contains("out.push(\"font-size\")"), "{code}");
        assert!(!code.contains("out.push(\"bold\")"), "{code}");
        let unkept = expanded(&syn::parse_quote! {
            struct Prefs { #[setting(range = 8..=72)] font_size: u16 }
        });
        assert!(!unkept.contains("__hold_to_ranges"), "{unkept}");
    }

    #[test]
    fn each_field_is_a_command_of_the_model_with_the_field_as_its_value() {
        let code = expanded(&syn::parse_quote! {
            #[settings(prefix = "prefs")]
            pub struct WritePrefs {
                /// Whether long lines wrap.
                wrap_lines: bool,
                font_size: u16,
            }
        });
        assert!(code.contains("#[derive(::dukui::Commands)]"), "{code}");
        assert!(code.contains(r#"#[commands(prefix="prefs",model=WritePrefs)]"#));
        assert!(code.contains("pubenumWritePrefsCommand{"));
        assert!(
            code.contains(r#"#[doc=r"Whetherlonglineswrap."]WrapLines(bool),"#)
                || code.contains(r#"Whetherlonglineswrap."]WrapLines(bool),"#)
        );
        assert!(code.contains(r#"#[doc="Setsthesetting\"fontsize\"."]FontSize(u16),"#));
        assert!(code.contains("WritePrefsCommand::WrapLines(value)=>self.wrap_lines=value,"));
        assert!(!code.contains("cx.undo"));
        assert!(code.contains("Commands::in_range(command)"));
    }

    #[test]
    fn a_setting_takes_a_command_s_attributes_and_undo() {
        let code = expanded(&syn::parse_quote! {
            struct Page {
                #[setting(range = 8..=72, shortcut = "Ctrl+1", undo)]
                width: u16,
                #[setting(bind("Ctrl+2", Order::Title))]
                order: Order,
            }
        });
        assert!(code.contains("#[command(range=8..=72)]"), "{code}");
        assert!(code.contains(r#"#[command(shortcut="Ctrl+1")]Width(u16),"#));
        assert!(code.contains(r#"#[command(bind("Ctrl+2",Order::Title))]Order(Order),"#));
        assert!(code.contains("letbefore=::core::mem::replace(&mutself.width,value);"));
        assert!(code.contains("cx.undo(PageCommand::Width(before));"));
        assert!(code.contains("#[commands(model=Page)]"));
    }

    #[test]
    fn a_model_with_a_file_says_so_and_whether_it_checks_its_values() {
        let code = expanded(&syn::parse_quote! {
            #[stored(name = "prefs", check = Page::is_sound)]
            struct Page { width: u16 }
        });
        assert!(code.contains("SettingsFileforPage{constCHECKED:bool=true;}"), "{code}");
        let code = expanded(&syn::parse_quote! {
            #[stored(version = 2, migrate = Page::from_v1)]
            struct Page { width: u16 }
        });
        assert!(!code.contains("SettingsFile"), "{code}");
    }

    #[test]
    fn what_no_setting_can_be_is_refused() {
        let error = error_of(&syn::parse_quote! { struct P { #[setting(returns = u8)] a: u8 } });
        assert!(error.contains("`returns` does not fit `a`"), "{error}");
        let error = error_of(&syn::parse_quote! { struct P { #[setting(undo = true)] a: u8 } });
        assert!(error.contains("`undo` takes no value"), "{error}");
        let error = error_of(&syn::parse_quote! { struct P { #[setting(undo, view)] a: u8 } });
        assert!(error.contains("records no undo step"), "{error}");
        let error = error_of(&syn::parse_quote! { struct P { tab_2_width: u8 } });
        assert!(error.contains("Name the field `tab2_width`"), "{error}");
        let error = error_of(&syn::parse_quote! { enum P { A } });
        assert!(error.contains("is not a struct with named fields"), "{error}");
        let error = error_of(&syn::parse_quote! { struct P<T> { a: T } });
        assert!(error.contains("generic parameters"), "{error}");
        let error = error_of(&syn::parse_quote! { #[settings(name = "p")] struct P { a: u8 } });
        assert!(error.contains("takes `prefix"), "{error}");
    }
}
