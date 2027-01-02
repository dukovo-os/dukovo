// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every macro shares: the crate it expands in (its Fluent messages
//! and its library name), the names DukUI keeps for itself, the twelve
//! identifiers a `uses` may name, and the rules for prefixes and IDs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use heck::{ToKebabCase, ToShoutySnakeCase};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use serde::Deserialize;
use syn::spanned::Spanned;

use crate::fluent::Messages;

/// Where code about `part` of the macro's input stands. An error points at
/// that part, but the names in the code are the macro's own: a type that a
/// `macro_rules!` macro was given does not see them from where it was
/// written.
pub(crate) fn site(part: &impl Spanned) -> Span {
    part.span().resolved_at(Span::call_site())
}

/// The crate a macro expands in: what its English Fluent files hold, and
/// the name `dukui::library!` gives it, if it is a library.
pub(crate) struct Context {
    /// The messages of `i18n/en-US/*.ftl`, or why they could not be read.
    pub messages: Result<Messages, String>,
    /// The library's name, when the crate's root calls `dukui::library!`.
    pub library: Option<String>,
}

/// What a derive makes of a type whose words may be missing. The code is
/// there without them, so that the compiler tells of the words alone and
/// not of everything that needs the type's traits besides.
#[derive(Debug)]
pub(crate) struct Derived {
    pub code: TokenStream,
    /// What is wrong with its words, all of it.
    pub faults: Vec<syn::Error>,
}

impl Derived {
    /// The code with its faults as the compiler tells them.
    pub fn told(self) -> TokenStream {
        let Derived { code, faults } = self;
        let faults = faults.iter().map(syn::Error::to_compile_error);
        quote!(#code #(#faults)*)
    }

    /// The code, or the first fault.
    #[cfg(test)]
    pub fn whole(self) -> syn::Result<TokenStream> {
        self.faults.into_iter().next().map_or(Ok(self.code), Err)
    }
}

impl Context {
    /// The crate being compiled, read once for each crate and again when
    /// its English files or its root change: a macro runs once for each
    /// use, and a process that serves macros to an editor stays loaded
    /// across crates and edits.
    pub fn of_crate() -> &'static Context {
        static CONTEXTS: Mutex<BTreeMap<PathBuf, (Stamp, &'static Context)>> =
            Mutex::new(BTreeMap::new());
        let root = std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(PathBuf::new, PathBuf::from);
        let stamp = stamp(&root);
        let mut contexts = CONTEXTS.lock().unwrap_or_else(PoisonError::into_inner);
        match contexts.get(&root) {
            Some((read, context)) if *read == stamp => context,
            _ => {
                // Kept for the life of the process: one for each crate,
                // and one more for each edit an editor's macro server sees.
                let context: &'static Context = Box::leak(Box::new(Context {
                    messages: Messages::load(&root),
                    library: library_name(&root),
                }));
                contexts.insert(root, (stamp, context));
                context
            }
        }
    }

    /// A crate whose English file is `ftl`, for the unit tests.
    #[cfg(test)]
    pub fn for_tests(ftl: &str, library: Option<&str>) -> Context {
        Context {
            messages: Messages::parse_files(vec![(
                PathBuf::from("i18n/en-US/main.ftl"),
                ftl.into(),
            )]),
            library: library.map(str::to_owned),
        }
    }

    /// The prefix of a group whose enum is `name` and whose
    /// `#[commands(prefix = ..)]` is `given`: the given one as it is, or
    /// the enum's name without `Command`, in kebab case, behind the
    /// library's name in a library. It is checked against the names DukUI
    /// keeps and the library's rule.
    pub fn prefix(
        &self,
        name: &str,
        given: Option<(&str, Span)>,
        span: Span,
    ) -> syn::Result<String> {
        let (prefix, span) = match given {
            Some((given, span)) => (given.to_owned(), span),
            None => {
                let base =
                    name.strip_suffix("Command").filter(|base| !base.is_empty()).unwrap_or(name);
                match &self.library {
                    Some(library) => (format!("{library}-{}", base.to_kebab_case()), span),
                    None => (base.to_kebab_case(), span),
                }
            }
        };
        self.check_prefix(&prefix, span)?;
        Ok(prefix)
    }

    /// Refuses a prefix that is not kebab case, that DukUI keeps for
    /// itself, or that does not begin with the library's name in a
    /// library.
    pub fn check_prefix(&self, prefix: &str, span: Span) -> syn::Result<()> {
        if !is_kebab(prefix) {
            return Err(syn::Error::new(
                span,
                format!(
                    "`{prefix}` is not a prefix: a prefix is lowercase words joined by hyphens, \
                     such as `{}`",
                    prefix.to_kebab_case()
                ),
            ));
        }
        if reserved().is_reserved_prefix(prefix) {
            return Err(syn::Error::new(
                span,
                format!(
                    "`{prefix}` is a command group DukUI keeps for itself (dukui-reserved(7)). \
                     Choose another prefix, such as `my-{prefix}`."
                ),
            ));
        }
        if let Some(library) = &self.library
            && !prefix.starts_with(&format!("{library}-"))
        {
            return Err(syn::Error::new(
                span,
                format!(
                    "`{prefix}` does not begin with `{library}-`: the library `{library}` names \
                     its groups and messages with its own name first, so they never clash with \
                     an app's"
                ),
            ));
        }
        Ok(())
    }
}

/// Whether `name` is lowercase ASCII words of letters and digits joined by
/// single hyphens, starting with a letter.
pub(crate) fn is_kebab(name: &str) -> bool {
    name.split('-').all(|word| {
        word.chars()
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
            && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    }) && name.starts_with(|c: char| c.is_ascii_lowercase())
}

/// A Rust name in kebab case, as IDs, Fluent IDs and the folder's names
/// spell it: `SetPinned` is `set-pinned`, and `NoteID` and `NoteId` are
/// both `note-id`. A raw identifier loses its `r#`.
pub(crate) fn kebab(name: &str) -> String {
    name.trim_start_matches("r#").to_kebab_case()
}

/// A Rust name in upper snake case, as a query's typed handle is named.
pub(crate) fn upper_snake(name: &str) -> String {
    name.trim_start_matches("r#").to_shouty_snake_case()
}

/// The doc comment of an item, as one description: lines that wrap a
/// paragraph are joined with spaces, and paragraphs are kept apart by a
/// blank line.
pub(crate) fn doc_text(attrs: &[syn::Attribute]) -> Option<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current = String::new();
    for attr in attrs {
        let syn::Meta::NameValue(meta) = &attr.meta else { continue };
        if !meta.path.is_ident("doc") {
            continue;
        }
        let syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(line), .. }) = &meta.value else {
            continue;
        };
        let line = line.value();
        let line = line.trim();
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(line);
        }
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }
    (!paragraphs.is_empty()).then(|| paragraphs.join("\n\n"))
}

/// The identifiers a command's or a query's `uses` may name (section 9.1),
/// in the table's order: the first seven send data out of the app.
pub(crate) const USES: [&str; 12] = [
    "network.outbound",
    "network.local",
    "share",
    "print",
    "mail.send",
    "messages.send",
    "link.open",
    "device.camera",
    "device.microphone",
    "location",
    "screen.capture",
    "system.elevate",
];

/// How many of [`USES`], from the first, send data out of the app.
pub(crate) const SENDING: usize = 7;

/// Checks one identifier of a `uses`, and refuses any other with the list
/// of those it may name.
pub(crate) fn check_uses(identifier: &syn::LitStr) -> syn::Result<String> {
    let value = identifier.value();
    if USES.contains(&value.as_str()) {
        return Ok(value);
    }
    Err(syn::Error::new(
        identifier.span(),
        format!(
            "`{value}` is not an app permission `uses` can name. It names these: {}",
            USES.map(|known| format!("`{known}`")).join(", ")
        ),
    ))
}

/// When each file a [`Context`] reads was last changed: the English
/// `.ftl` files and the crate's root, by path.
type Stamp = Vec<(PathBuf, Option<std::time::SystemTime>)>;

fn stamp(root: &Path) -> Stamp {
    let modified = |path: PathBuf| {
        let time = std::fs::metadata(&path).and_then(|metadata| metadata.modified()).ok();
        (path, time)
    };
    let mut files: Stamp = std::fs::read_dir(root.join("i18n/en-US"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "ftl"))
        .map(modified)
        .collect();
    files.push(modified(root.join("src/lib.rs")));
    files.sort();
    files
}

/// One identifier of a `uses`: a string such as `"network.outbound"`, or
/// the constant Rust may write for it, such as `uses::NETWORK_OUTBOUND`
/// (section 9.1).
pub(crate) struct UsesItem {
    pub identifier: String,
    pub span: Span,
    /// The constant as written, which the expansion names so that the
    /// compiler checks it exists.
    pub constant: Option<syn::Path>,
}

/// Reads the identifiers inside `uses(..)`, and refuses any that is not
/// one of [`USES`].
pub(crate) fn parse_uses(input: syn::parse::ParseStream<'_>) -> syn::Result<Vec<UsesItem>> {
    let items = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated(input)?;
    items
        .into_iter()
        .map(|item| match item {
            syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(string), .. }) => Ok(UsesItem {
                identifier: check_uses(&string)?,
                span: string.span(),
                constant: None,
            }),
            syn::Expr::Path(syn::ExprPath { path, qself: None, .. }) => {
                let last = path.segments.last().map(|segment| segment.ident.to_string());
                let identifier = USES
                    .iter()
                    .find(|known| last.as_deref() == Some(upper_snake(known).as_str()))
                    .ok_or_else(|| {
                        syn::Error::new_spanned(
                            &path,
                            format!(
                                "this is not one of `dukui::command::uses`' constants. `uses` \
                                 names these: {}",
                                USES.map(|known| format!("`{}`", upper_snake(known))).join(", ")
                            ),
                        )
                    })?;
                Ok(UsesItem {
                    identifier: (*identifier).to_owned(),
                    span: path.span(),
                    constant: Some(path),
                })
            }
            other => Err(syn::Error::new_spanned(
                other,
                "`uses` takes app permissions such as `\"network.outbound\"` or \
                 `uses::NETWORK_OUTBOUND`",
            )),
        })
        .collect()
}

/// Refuses a message ID that begins with `dukui-`, which DukUI keeps for
/// its own messages (dukui-reserved(7)).
pub(crate) fn refuse_kept_message_id(id: &str, span: Span) -> syn::Result<()> {
    let kept = reserved().message_ids.as_str();
    if id.starts_with(kept) {
        return Err(syn::Error::new(
            span,
            format!(
                "`{id}` begins with `{kept}`, which DukUI keeps for its own messages \
                 (dukui-reserved(7)). Choose another ID, such as `my-{}`.",
                id.trim_start_matches(kept)
            ),
        ));
    }
    Ok(())
}

/// The names DukUI keeps for itself, from `interface/reserved.toml`, which
/// the runtime and the commands folder's check read too.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct Reserved {
    pub prefixes: Vec<String>,
    pub message_ids: String,
    /// The standard commands' names, by group.
    pub standard: BTreeMap<String, Vec<String>>,
}

impl Reserved {
    pub fn is_reserved_prefix(&self, prefix: &str) -> bool {
        self.prefixes.iter().any(|kept| kept == prefix)
            || prefix.starts_with(self.message_ids.as_str())
    }

    /// The ID of the standard command `name` (`edit.delete` for `Delete`),
    /// if there is one.
    pub fn standard_id(&self, name: &str) -> Option<String> {
        self.standard.iter().find_map(|(group, names)| {
            names.iter().any(|known| known == name).then(|| format!("{group}.{}", kebab(name)))
        })
    }
}

/// The names DukUI keeps, read when the macros were built.
pub(crate) fn reserved() -> &'static Reserved {
    static RESERVED: OnceLock<Reserved> = OnceLock::new();
    RESERVED.get_or_init(|| {
        toml::from_str(include_str!("../../interface/reserved.toml"))
            .expect("interface/reserved.toml is read by a unit test, so it parses")
    })
}

/// The names of the system's icons, from the set's index, which the build
/// reads as it reads `interface/reserved.toml`.
pub(crate) fn icon_names() -> &'static BTreeSet<String> {
    #[derive(Deserialize)]
    struct Index {
        icon: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        name: String,
    }
    static NAMES: OnceLock<BTreeSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let index: Index = toml::from_str(include_str!("../../dukui-render/icons/index.toml"))
            .expect("the icon index is read by a unit test, so it parses");
        index.icon.into_iter().map(|entry| entry.name).collect()
    })
}

/// Refuses an icon name that the system's set does not have, and offers the
/// names that contain it, if any do.
pub(crate) fn refuse_unknown_icon(name: &syn::LitStr) -> syn::Result<()> {
    let wanted = name.value();
    if icon_names().contains(&wanted) {
        return Ok(());
    }
    let near: Vec<String> = icon_names()
        .iter()
        .filter(|known| !wanted.is_empty() && known.contains(&wanted))
        .take(3)
        .map(|known| format!("`{known}`"))
        .collect();
    let offer =
        if near.is_empty() { String::new() } else { format!(" Did you mean {}?", near.join(", ")) };
    Err(syn::Error::new(
        name.span(),
        format!(
            "`{wanted}` is not an icon of the system set, which \
             userspace/programs/dukui/dukui-render/icons/index.toml lists.{offer}"
        ),
    ))
}

/// The name a crate's root gives itself with `dukui::library!("..")`, if it
/// does. A macro sees only the item it is on, so it reads the root file;
/// `library!` itself checks that it is called there.
fn library_name(root: &Path) -> Option<String> {
    let source = std::fs::read_to_string(root.join("src/lib.rs")).ok()?;
    let file = syn::parse_file(&source).ok()?;
    file.items.iter().find_map(|item| {
        let syn::Item::Macro(call) = item else { return None };
        let last = call.mac.path.segments.last()?;
        if last.ident != "library" {
            return None;
        }
        call.mac.parse_body::<syn::LitStr>().ok().map(|name| name.value())
    })
}

#[cfg(test)]
mod tests {
    use super::{Context, doc_text, icon_names, is_kebab, kebab, reserved};
    use proc_macro2::Span;

    #[test]
    fn the_icon_index_parses_and_names_the_set() {
        assert_eq!(icon_names().len(), 199);
        assert!(icon_names().contains("go-previous"));
        assert!(icon_names().iter().all(|name| is_kebab(name) || name.contains('+')));
    }

    #[test]
    fn names_read_in_kebab_case() {
        assert_eq!(kebab("SetPinned"), "set-pinned");
        assert_eq!(kebab("NoteID"), "note-id");
        assert_eq!(kebab("NoteId"), "note-id");
        assert_eq!(kebab("r#type"), "type");
        assert!(is_kebab("acme-chat-message"));
        assert!(!is_kebab("Note") && !is_kebab("note_text") && !is_kebab("-note"));
        assert!(!is_kebab("note--text") && !is_kebab("2note"));
    }

    #[test]
    fn the_reserved_file_parses_and_names_the_standard_commands() {
        assert!(reserved().is_reserved_prefix("media"));
        assert!(reserved().is_reserved_prefix("dukui-chat"));
        assert!(!reserved().is_reserved_prefix("player"));
        assert_eq!(reserved().standard_id("Delete").as_deref(), Some("edit.delete"));
        assert_eq!(
            reserved().standard_id("EmojiAndSymbols").as_deref(),
            Some("edit.emoji-and-symbols")
        );
        assert_eq!(reserved().standard_id("Remove"), None);
    }

    #[test]
    fn a_prefix_defaults_to_the_enum_name_and_a_library_name() {
        let app = Context::for_tests("", None);
        assert_eq!(app.prefix("NoteCommand", None, Span::call_site()).unwrap(), "note");
        assert_eq!(
            app.prefix("NotesPrefsCommand", None, Span::call_site()).unwrap(),
            "notes-prefs"
        );
        let library = Context::for_tests("", Some("acme-chat"));
        assert_eq!(
            library.prefix("MessageCommand", None, Span::call_site()).unwrap(),
            "acme-chat-message"
        );
    }

    #[test]
    fn a_prefix_dukui_keeps_or_outside_the_library_is_refused() {
        let app = Context::for_tests("", None);
        let error = app.prefix("MediaCommand", None, Span::call_site()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "`media` is a command group DukUI keeps for itself (dukui-reserved(7)). Choose \
             another prefix, such as `my-media`."
        );
        let library = Context::for_tests("", Some("acme-chat"));
        let error = library.prefix("X", Some(("chat", Span::call_site())), Span::call_site());
        assert!(
            error.unwrap_err().to_string().starts_with("`chat` does not begin with `acme-chat-`")
        );
    }

    #[test]
    fn a_doc_comment_is_one_description() {
        let attrs: Vec<syn::Attribute> = vec![
            syn::parse_quote!(#[doc = " Pins a note,"]),
            syn::parse_quote!(#[doc = " or unpins it."]),
            syn::parse_quote!(#[doc = ""]),
            syn::parse_quote!(#[doc = " Undo puts it back."]),
        ];
        assert_eq!(doc_text(&attrs).unwrap(), "Pins a note, or unpins it.\n\nUndo puts it back.");
        assert_eq!(doc_text(&[]), None);
    }
}
