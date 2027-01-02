// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(Stored)]` (sections 8.8 and 21.1 of the design): the fields a
//! value keeps between runs, each under its name in kebab case, with the
//! version of the type and the function that brings an older one forward.
//!
//! The derive writes each field's own serde calls and leaves the rest to
//! `dukui::stored`, which is the same for every type.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};

use crate::common::{is_kebab, kebab, site};
use crate::facts;

/// The key that the version is under, which no field may have.
const VERSION_KEY: &str = "stored-version";

pub(crate) fn derive(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let fields = named_fields(input)?;
    let options = Options::read(&input.attrs)?;
    let fields = fields.iter().map(Field::read).collect::<syn::Result<Vec<_>>>()?;
    refuse_shared_keys(name, &fields)?;

    let version = options.version()?;
    let older = options.older(name)?;
    let kept: Vec<_> = fields.iter().filter(|field| !field.skip).collect();
    let count = kept.len();
    let start = start(&fields);
    let write = kept.iter().map(|Field { ident, key, ty, .. }| {
        quote_spanned! { site(&ty)=>
            __private::serde::ser::SerializeStruct::serialize_field(fields, #key, &self.#ident)?;
        }
    });
    let read = kept.iter().map(|Field { ident, key, ty, .. }| {
        quote_spanned! { site(&ty)=>
            #key => __private::next_in_place(map, &mut self.#ident)?,
        }
    });
    let stored_as = options.name.as_ref().map_or_else(|| name.to_string(), syn::LitStr::value);
    let facts = facts::section(&format!("stored_{name}"), &[facts::stored(&stored_as, version)]);
    let sound = options.check.as_ref().map(|check| {
        quote_spanned! { site(check)=>
            fn is_sound(&self) -> bool {
                let check: fn(&Self) -> bool = #check;
                check(self)
            }
        }
    });
    let file = options.file(name)?;

    Ok(quote! {
        const _: () = {
            use ::dukui::__private::stored as __private;

            impl __private::Fields for #name {
                const VERSION: u32 = #version;
                const COUNT: usize = #count;

                fn start() -> Self {
                    #start
                }

                fn write<S: __private::serde::ser::SerializeStruct>(
                    &self,
                    fields: &mut S,
                ) -> ::core::result::Result<(), S::Error> {
                    #(#write)*
                    ::core::result::Result::Ok(())
                }

                #[allow(unreachable_code, reason = "a type may have no field that is stored")]
                fn read<'de, M: __private::serde::de::MapAccess<'de>>(
                    &mut self,
                    key: &str,
                    map: &mut M,
                ) -> ::core::result::Result<bool, M::Error> {
                    match key {
                        #(#read)*
                        _ => return ::core::result::Result::Ok(false),
                    }
                    ::core::result::Result::Ok(true)
                }

                #sound

                fn older(
                    version: u32,
                    fields: __private::Table,
                ) -> ::core::result::Result<Self, ::std::string::String> {
                    #older
                }
            }

            impl __private::serde::Serialize for #name {
                fn serialize<S: __private::serde::Serializer>(
                    &self,
                    serializer: S,
                ) -> ::core::result::Result<S::Ok, S::Error> {
                    __private::serialize(self, serializer)
                }
            }

            impl<'de> __private::serde::Deserialize<'de> for #name {
                fn deserialize<D: __private::serde::Deserializer<'de>>(
                    deserializer: D,
                ) -> ::core::result::Result<Self, D::Error> {
                    __private::deserialize(deserializer)
                }
            }

            impl ::dukui::Stored for #name {}
            #file
        };
        #facts
    })
}

/// The fields of the struct the derive is on.
fn named_fields(
    input: &syn::DeriveInput,
) -> syn::Result<&syn::punctuated::Punctuated<syn::Field, syn::Token![,]>> {
    let name = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            format!(
                "`{name}` has generic parameters, which a stored type cannot have: its file is \
                 read before anything says what they are"
            ),
        ));
    }
    match &input.data {
        syn::Data::Struct(syn::DataStruct { fields: syn::Fields::Named(fields), .. }) => {
            Ok(&fields.named)
        }
        syn::Data::Enum(_) => Err(syn::Error::new_spanned(
            name,
            format!(
                "`{name}` is an enum, which a stored type's field can hold but a stored type \
                 cannot be. Derive `QueryValue` on it instead, and hold it in a struct."
            ),
        )),
        _ => Err(syn::Error::new_spanned(
            name,
            format!(
                "`{name}` has no named fields. A stored type is a struct whose fields have \
                 names, which are what its file calls them."
            ),
        )),
    }
}

/// What `#[stored(..)]` on the type says.
#[derive(Default)]
struct Options {
    name: Option<syn::LitStr>,
    version: Option<syn::LitInt>,
    migrate: Option<syn::Expr>,
    check: Option<syn::Expr>,
    at_most: Option<syn::Expr>,
    yesterday: Option<syn::Path>,
}

impl Options {
    fn read(attrs: &[syn::Attribute]) -> syn::Result<Options> {
        let mut options = Options::default();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("stored")) {
            attr.parse_nested_meta(|meta| {
                let path = &meta.path;
                if path.is_ident("name") {
                    let name: syn::LitStr = meta.value()?.parse()?;
                    if !is_kebab(&name.value()) {
                        return Err(syn::Error::new(
                            name.span(),
                            format!(
                                "`{}` is not a name for a stored file: it is lowercase words \
                                 joined by hyphens, such as `{}`, without `.toml`",
                                name.value(),
                                suggested(&name.value())
                            ),
                        ));
                    }
                    set(&mut options.name, name, &meta)
                } else if path.is_ident("version") {
                    set(&mut options.version, meta.value()?.parse()?, &meta)
                } else if path.is_ident("migrate") {
                    set(&mut options.migrate, meta.value()?.parse()?, &meta)
                } else if path.is_ident("check") {
                    set(&mut options.check, meta.value()?.parse()?, &meta)
                } else if path.is_ident("at_most") {
                    set(&mut options.at_most, meta.value()?.parse()?, &meta)
                } else if path.is_ident("yesterday") {
                    set(&mut options.yesterday, path.clone(), &meta)
                } else {
                    Err(meta.error(
                        "a stored type takes `name = \"..\"`, `at_most = ..`, `yesterday`, \
                         `check = ..`, `version = ..` and `migrate = ..` here, and `skip` or \
                         `default` on a field",
                    ))
                }
            })?;
        }
        Ok(options)
    }

    /// The type's version, which is 1 unless it says another.
    fn version(&self) -> syn::Result<u32> {
        let Some(version) = &self.version else { return Ok(1) };
        match version.base10_parse() {
            Ok(0) => Err(syn::Error::new_spanned(version, "a stored type's versions begin at 1")),
            parsed => parsed,
        }
    }

    /// The type's file, if it has one of its own.
    fn file(&self, name: &syn::Ident) -> syn::Result<Option<TokenStream>> {
        let Some(file) = &self.name else {
            let without = |what: &dyn quote::ToTokens, said: &str| {
                let why = format!(
                    "`{said}` is about the file of `{name}`, which has none of its own: add \
                     `name = \"..\"`"
                );
                Err(syn::Error::new_spanned(what, why))
            };
            return match (&self.at_most, &self.yesterday) {
                (Some(at_most), _) => without(at_most, "at_most"),
                (None, Some(yesterday)) => without(yesterday, "yesterday"),
                (None, None) => Ok(None),
            };
        };
        let at_most = self.at_most.as_ref().map(|most| {
            quote_spanned! { site(most)=> const AT_MOST: u64 = #most; }
        });
        let yesterday = self.yesterday.as_ref().map(|_| quote! { const YESTERDAY: bool = true; });
        Ok(Some(quote! {
            impl ::dukui::StoredFile for #name {
                const NAME: &'static str = #file;
                #at_most
                #yesterday

                fn __rest(
                    fields: __private::Table,
                ) -> ::core::option::Option<__private::Rest> {
                    // Which of the two it is, a call by reference finds.
                    #[allow(unused_imports, reason = "a type is one of the two")]
                    use __private::{Independent as _, Together as _};
                    (&__private::Probe::<#name>::new()).rest(fields)
                }

                fn __hold(&mut self) -> ::std::vec::Vec<&'static str> {
                    #[allow(unused_imports, reason = "a type is one of the two")]
                    use __private::{Independent as _, Together as _};
                    (&__private::Probe::<#name>::new()).hold(self)
                }
            }
        }))
    }

    /// The body of `Fields::older`.
    fn older(&self, name: &syn::Ident) -> syn::Result<TokenStream> {
        match (&self.migrate, self.version()? > 1) {
            (Some(migrate), true) => Ok(quote_spanned! { site(&migrate)=>
                __private::migrate(version, fields, #migrate)
            }),
            (None, false) => Ok(quote! {
                let _ = (version, fields);
                ::core::result::Result::Err(::std::string::String::from(
                    "a stored value's versions begin at 1",
                ))
            }),
            (Some(migrate), false) => Err(syn::Error::new_spanned(
                migrate,
                format!(
                    "`migrate` brings a file of an older version forward, and `{name}` is at \
                     version 1: add `version = 2`"
                ),
            )),
            (None, true) => Err(syn::Error::new_spanned(
                &self.version,
                format!(
                    "a `{name}` of an older version needs a way forward: add \
                     `migrate = {name}::from_v1`, a function from the older type to this one. A \
                     field that was only added needs no new version."
                ),
            )),
        }
    }
}

/// Sets what an attribute says, which it says once.
fn set<T>(slot: &mut Option<T>, value: T, meta: &syn::meta::ParseNestedMeta) -> syn::Result<()> {
    if slot.replace(value).is_some() {
        return Err(meta.error("this is given twice"));
    }
    Ok(())
}

/// A name for a file that is like `given`.
fn suggested(given: &str) -> String {
    let suggested = kebab(given.trim_end_matches(".toml"));
    if is_kebab(&suggested) { suggested } else { "prefs".to_owned() }
}

struct Field<'a> {
    ident: &'a syn::Ident,
    ty: &'a syn::Type,
    /// The field's name in the file.
    key: String,
    /// Whether the file does not have it.
    skip: bool,
    /// Whether a file without it gives it its own type's default.
    default: bool,
}

impl Field<'_> {
    fn read(field: &syn::Field) -> syn::Result<Field<'_>> {
        let Some(ident) = &field.ident else {
            return Err(syn::Error::new_spanned(field, "a stored field has a name"));
        };
        let (mut skip, mut default) = (false, false);
        for attr in field.attrs.iter().filter(|attr| attr.path().is_ident("stored")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("skip") {
                    skip = true;
                } else if meta.path.is_ident("default") {
                    default = true;
                } else {
                    return Err(meta.error(
                        "a stored type's field takes `skip`, which leaves it out of the file, or \
                         `default`, which fills it from its own type's `Default` when a file \
                         lacks it",
                    ));
                }
                Ok(())
            })?;
        }
        Ok(Field { ident, ty: &field.ty, key: kebab(&ident.to_string()), skip, default })
    }
}

/// Refuses two fields whose names are one key in the file, and one that is
/// the version's.
fn refuse_shared_keys(name: &syn::Ident, fields: &[Field<'_>]) -> syn::Result<()> {
    let mut keys = std::collections::BTreeMap::new();
    for field in fields.iter().filter(|field| !field.skip) {
        if field.key == VERSION_KEY {
            return Err(syn::Error::new_spanned(
                field.ident,
                format!(
                    "`{VERSION_KEY}` in a file is the version of its type, so no field of \
                     `{name}` is named `{}`",
                    field.ident
                ),
            ));
        }
        if let Some(other) = keys.insert(&field.key, field.ident) {
            return Err(syn::Error::new_spanned(
                field.ident,
                format!("`{}` and `{other}` are both `{}` in a file", field.ident, field.key),
            ));
        }
    }
    Ok(())
}

/// The body of `Fields::start`: the type's `Default`, with the fields that
/// ask for it at their own.
fn start(fields: &[Field<'_>]) -> TokenStream {
    let whole = quote! { <Self as ::core::default::Default>::default() };
    let own: Vec<_> = fields.iter().filter(|field| field.default).collect();
    if own.is_empty() {
        return whole;
    }
    let value = format_ident!("value");
    let own = own.iter().map(|Field { ident, ty, .. }| {
        quote_spanned! { site(&ty)=> #value.#ident = ::core::default::Default::default(); }
    });
    quote! {
        let mut #value = #whole;
        #(#own)*
        #value
    }
}

#[cfg(test)]
mod tests {
    use super::derive;

    fn flat(tokens: impl quote::ToTokens) -> String {
        tokens.to_token_stream().to_string().split_whitespace().collect()
    }

    fn expanded(input: &syn::DeriveInput) -> String {
        flat(derive(input).expect("the type derives `Stored`"))
    }

    fn error_of(input: &syn::DeriveInput) -> String {
        derive(input).unwrap_err().to_string()
    }

    #[test]
    fn each_field_is_under_its_name_in_kebab_case() {
        let code = expanded(&syn::parse_quote! {
            struct Prefs { show_dates: bool, r#type: u8, #[stored(skip)] open: bool }
        });
        assert!(code.contains(r#"serialize_field(fields,"show-dates",&self.show_dates)?;"#));
        assert!(code.contains(r#""type"=>__private::next_in_place(map,&mutself.r#type)?"#));
        assert!(code.contains("constCOUNT:usize=2usize;"));
        assert!(!code.contains(r#""open""#));
        assert!(!code.contains("StoredFile"));
    }

    #[test]
    fn the_file_and_the_version_come_from_the_attribute() {
        let code = expanded(&syn::parse_quote! {
            #[stored(name = "prefs", version = 3, migrate = Prefs::from_v2)]
            struct Prefs { sort: Sort }
        });
        assert!(code.contains(r#"constNAME:&'staticstr="prefs";"#));
        assert!(code.contains("constVERSION:u32=3u32;"));
        assert!(code.contains("__private::migrate(version,fields,Prefs::from_v2)"));
    }

    #[test]
    fn what_the_file_is_held_to_comes_from_the_attribute() {
        let code = expanded(&syn::parse_quote! {
            #[stored(name = "results", at_most = 256 << 10, yesterday, check = Results::is_sound)]
            struct Results { best: Vec<u32> }
        });
        assert!(code.contains("constAT_MOST:u64=256<<10;constYESTERDAY:bool=true;"), "{code}");
        assert!(code.contains("letcheck:fn(&Self)->bool=Results::is_sound;check(self)"), "{code}");
        for asked in ["at_most", "yesterday"] {
            let path: syn::Path = syn::parse_str(asked).unwrap();
            let asked_for: syn::DeriveInput = match asked {
                "at_most" => syn::parse_quote! { #[stored(#path = 9)] struct Page { at: u8 } },
                _ => syn::parse_quote! { #[stored(#path)] struct Page { at: u8 } },
            };
            let error = error_of(&asked_for);
            assert!(error.contains(&format!("`{asked}` is about the file of `Page`")), "{error}");
        }
    }

    #[test]
    fn a_field_may_start_at_its_own_default() {
        let code = expanded(&syn::parse_quote! {
            struct Prefs { size: u16, #[stored(default)] sort: Sort }
        });
        assert!(code.contains("value.sort=::core::default::Default::default();"));
        assert!(!code.contains("value.size="));
    }

    #[test]
    fn a_name_that_is_no_file_name_is_refused_with_one_that_is() {
        let error = error_of(&syn::parse_quote! {
            #[stored(name = "MyPrefs.toml")]
            struct Prefs { size: u16 }
        });
        assert!(error.contains("such as `my-prefs`, without `.toml`"), "{error}");
        let error = error_of(&syn::parse_quote! {
            #[stored(name = "../../prefs")]
            struct Prefs { size: u16 }
        });
        assert!(error.contains("is not a name for a stored file"), "{error}");
    }

    #[test]
    fn a_version_and_its_way_forward_come_together() {
        let error = error_of(&syn::parse_quote! {
            #[stored(version = 2)]
            struct Prefs { size: u16 }
        });
        assert!(error.contains("add `migrate = Prefs::from_v1`"), "{error}");
        let error = error_of(&syn::parse_quote! {
            #[stored(migrate = Prefs::from_v1)]
            struct Prefs { size: u16 }
        });
        assert!(error.contains("add `version = 2`"), "{error}");
        let error = error_of(&syn::parse_quote! {
            #[stored(version = 0)]
            struct Prefs { size: u16 }
        });
        assert!(error.contains("begin at 1"), "{error}");
    }

    #[test]
    fn two_fields_never_share_a_key() {
        let error = error_of(&syn::parse_quote! {
            struct Prefs { show_dates: bool, show__dates: bool }
        });
        assert!(error.contains("are both `show-dates` in a file"), "{error}");
        let error = error_of(&syn::parse_quote! {
            struct Prefs { stored_version: u32 }
        });
        assert!(error.contains("is the version of its type"), "{error}");
    }

    #[test]
    fn a_type_without_named_fields_is_refused() {
        let error = error_of(&syn::parse_quote! { enum Sort { Name, Date } });
        assert!(error.contains("Derive `QueryValue` on it"), "{error}");
        let error = error_of(&syn::parse_quote! { struct Prefs(u16); });
        assert!(error.contains("has no named fields"), "{error}");
        let error = error_of(&syn::parse_quote! { struct Prefs<T> { value: T } });
        assert!(error.contains("generic parameters"), "{error}");
    }

    #[test]
    fn an_attribute_that_is_not_known_or_given_twice_is_refused() {
        let error = error_of(&syn::parse_quote! {
            #[stored(file = "prefs")]
            struct Prefs { size: u16 }
        });
        assert!(error.contains("a stored type takes `name"), "{error}");
        let error = error_of(&syn::parse_quote! {
            struct Prefs { #[stored(rename = "size")] text_size: u16 }
        });
        assert!(error.contains("takes `skip`"), "{error}");
        let error = error_of(&syn::parse_quote! {
            #[stored(name = "prefs")]
            #[stored(name = "settings")]
            struct Prefs { size: u16 }
        });
        assert!(error.contains("given twice"), "{error}");
    }
}
