// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(Commands)]` (sections 9.1 to 9.5, 9.11, 9.14 and 10.1 of the
//! design): an enum of commands made a command group.
//!
//! The derive reads the group's `#[commands(..)]` and each variant's
//! `#[command(..)]`, refuses the attributes that mean nothing together
//! (9.1's table), checks every message the group needs against the app's
//! English file, and writes `Clone`, `Debug`, `PartialEq`, `Commands`
//! (each command's ID and attributes), `SetsValue` for value controls,
//! `ModelCommands` and the owner's prefix when the group names its owner,
//! `Uses` for each model group its views may show, and the test that
//! compares the group with its file in the commands folder.

use std::collections::{BTreeMap, BTreeSet};

use heck::{ToSnakeCase, ToTitleCase};
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, Fields, Ident, LitStr, Path, Token, Type};

use crate::common::{
    Context, Derived, SENDING, USES, doc_text, is_kebab, kebab, parse_uses, refuse_unknown_icon,
    reserved, site,
};
use crate::facts;
use crate::fluent::{Message, Messages};
use crate::kept;
use crate::keys;
use crate::queries::choices_name;
use crate::shortcut::{Key, Modifiers, Shortcut, parse_sequence};
use crate::value;

pub(crate) fn derive(input: &syn::DeriveInput) -> syn::Result<TokenStream> {
    let context = Context::of_crate();
    let code = expand(input, context)?.told();
    let records =
        Group::read(input, context)?.records(&facts::package(), context.messages.as_ref().ok());
    let facts = facts::section(&format!("commands_{}", input.ident), &records);
    Ok(quote!(#code #facts))
}

fn expand(input: &syn::DeriveInput, context: &Context) -> syn::Result<Derived> {
    let group = Group::read(input, context)?;
    group.check()?;
    let faults = group.check_messages(context);
    let messages = context.messages.as_ref().ok();
    let tracking = messages.map_or_else(TokenStream::new, Messages::tracking);
    Ok(Derived { code: group.write(&tracking, messages), faults })
}

/// Who runs a group's commands, as `#[commands(..)]` names it.
#[derive(Clone, Copy, PartialEq)]
enum OwnerKind {
    Model,
    Component,
}

struct Group {
    name: Ident,
    prefix: String,
    owner: Option<(OwnerKind, Type)>,
    uses: Vec<Path>,
    commands: Vec<Command>,
}

struct Command {
    variant: Ident,
    shape: Shape,
    fields: Vec<Field>,
    /// Which field is the value, if the command sets one.
    value: Option<usize>,
    doc: Option<String>,
    attrs: Attrs,
    /// The command's name in its ID and its file, after the prefix.
    name: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Unit,
    Tuple,
    Named,
}

struct Field {
    /// The field's name, or its index in a tuple variant.
    member: syn::Member,
    ty: Type,
    /// Its argument's name, in kebab case.
    arg: String,
    /// The owner's query that lists the field's values.
    choices: Option<Ident>,
    /// Its doc comment.
    doc: Option<String>,
}

/// A variant's `#[command(..)]` attributes, each with where it was
/// written, so an error can point at it.
#[derive(Default)]
struct Attrs {
    /// The attributes that take no value, by name.
    flags: BTreeMap<&'static str, Span>,
    returns: Option<Type>,
    standard: Option<Ident>,
    icon: Option<LitStr>,
    shortcuts: Vec<LitStr>,
    global_shortcut: Option<LitStr>,
    gamepad: Vec<LitStr>,
    binds: Vec<(LitStr, Expr)>,
    range: Option<syn::ExprRange>,
    uses: Vec<(String, Span)>,
    /// The `uses` written as `dukui::command::uses` constants.
    uses_constants: Vec<Path>,
    id: Option<LitStr>,
    arg: Option<LitStr>,
}

/// The `#[command(..)]` attributes that take no value, in the order the
/// commands folder writes their flags, with each flag's name there.
const FLAGS: [(&str, &str); 11] = [
    ("destructive", "destructive"),
    ("confirm", "confirm"),
    ("always_ask", "always-ask"),
    ("view", "view"),
    ("local", "local"),
    ("long", "long"),
    ("not_scriptable", "not-scriptable"),
    ("no_merge", "no-merge"),
    ("bridge", "bridge"),
    ("while_locked", "while-locked"),
    ("internal", "internal"),
];

impl Attrs {
    fn has(&self, flag: &str) -> bool {
        self.flags.contains_key(flag)
    }

    /// Where an attribute was written, by its name, for the refusals that
    /// pair it with another; `None` when the variant does not carry it.
    fn span_of(&self, name: &str) -> Option<Span> {
        match name {
            "returns" => self.returns.as_ref().map(Spanned::span),
            "standard" => self.standard.as_ref().map(Ident::span),
            "icon" => self.icon.as_ref().map(LitStr::span),
            "shortcut" => self.shortcuts.first().map(LitStr::span),
            "global_shortcut" => self.global_shortcut.as_ref().map(LitStr::span),
            "gamepad" => self.gamepad.first().map(LitStr::span),
            "bind" => self.binds.first().map(|(keys, _)| keys.span()),
            "range" => self.range.as_ref().map(Spanned::span),
            "uses" => self.uses.first().map(|(_, at)| *at),
            flag => self.flags.get(flag).copied(),
        }
    }

    fn read(attrs: &[syn::Attribute]) -> syn::Result<Attrs> {
        let mut read = Attrs::default();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("command")) {
            attr.parse_nested_meta(|meta| read.item(&meta))?;
        }
        Ok(read)
    }

    fn item(&mut self, meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
        let path = &meta.path;
        if let Some((flag, _)) = FLAGS.iter().find(|(flag, _)| path.is_ident(flag)) {
            self.flags.insert(flag, path.span());
        } else if path.is_ident("returns") {
            self.returns = Some(meta.value()?.parse()?);
        } else if path.is_ident("standard") {
            self.standard = Some(meta.value()?.parse()?);
        } else if path.is_ident("icon") {
            self.icon = Some(meta.value()?.parse()?);
        } else if path.is_ident("shortcut") {
            self.shortcuts.extend(one_or_list(meta)?);
        } else if path.is_ident("global_shortcut") {
            self.global_shortcut = Some(meta.value()?.parse()?);
        } else if path.is_ident("gamepad") {
            self.gamepad.extend(one_or_list(meta)?);
        } else if path.is_ident("bind") {
            let content;
            syn::parenthesized!(content in meta.input);
            let keys: LitStr = content.parse()?;
            content.parse::<Token![,]>()?;
            self.binds.push((keys, content.parse()?));
        } else if path.is_ident("range") {
            match meta.value()?.parse()? {
                Expr::Range(range) => self.range = Some(range),
                other => {
                    return Err(syn::Error::new(
                        other.span(),
                        "`range` takes a range of numbers, such as `range = 0.0..=1.0`",
                    ));
                }
            }
        } else if path.is_ident("uses") {
            let content;
            syn::parenthesized!(content in meta.input);
            for item in parse_uses(&content)? {
                self.uses.push((item.identifier, item.span));
                self.uses_constants.extend(item.constant);
            }
        } else if path.is_ident("id") {
            self.id = Some(meta.value()?.parse()?);
        } else if path.is_ident("arg") {
            self.arg = Some(meta.value()?.parse()?);
        } else {
            return Err(meta.error(format!(
                "`{}` is not a command attribute. A command takes {}, `returns`, `standard`, \
                 `icon`, `shortcut`, `global_shortcut`, `gamepad`, `bind`, `range`, `uses`, \
                 `id` and `arg` (section 9.1 of the design)",
                quote!(#path).to_string().replace(' ', ""),
                FLAGS.map(|(flag, _)| format!("`{flag}`")).join(", ")
            )));
        }
        Ok(())
    }
}

/// `"Ctrl+S"` or `["Ctrl+S", "F12"]`.
fn one_or_list(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Vec<LitStr>> {
    let value = meta.value()?;
    if value.peek(syn::token::Bracket) {
        let content;
        syn::bracketed!(content in value);
        Ok(Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?.into_iter().collect())
    } else {
        Ok(vec![value.parse()?])
    }
}

fn error(span: Span, message: impl std::fmt::Display) -> syn::Error {
    syn::Error::new(span, message)
}

impl Group {
    fn read(input: &syn::DeriveInput, context: &Context) -> syn::Result<Group> {
        let syn::Data::Enum(data) = &input.data else {
            return Err(error(
                input.ident.span(),
                format!("`{}` is not an enum: a command group is an enum of commands", input.ident),
            ));
        };
        if !input.generics.params.is_empty() {
            return Err(error(
                input.generics.span(),
                format!(
                    "`{}` has generic parameters, which a command group cannot have",
                    input.ident
                ),
            ));
        }
        let mut given_prefix = None;
        let mut owner = None;
        let mut uses = Vec::new();
        for attr in input.attrs.iter().filter(|attr| attr.path().is_ident("commands")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("prefix") {
                    let prefix: LitStr = meta.value()?.parse()?;
                    given_prefix = Some((prefix.value(), prefix.span()));
                } else if meta.path.is_ident("model") {
                    owner = Some((OwnerKind::Model, meta.value()?.parse()?));
                } else if meta.path.is_ident("component") {
                    owner = Some((OwnerKind::Component, meta.value()?.parse()?));
                } else if meta.path.is_ident("uses") {
                    let content;
                    syn::parenthesized!(content in meta.input);
                    uses.extend(Punctuated::<Path, Token![,]>::parse_terminated(&content)?);
                } else {
                    return Err(meta
                        .error("a command group takes `prefix`, `model`, `component` and `uses`"));
                }
                Ok(())
            })?;
        }
        let name = input.ident.clone();
        let prefix = context.prefix(
            &name.to_string(),
            given_prefix.as_ref().map(|(prefix, span)| (prefix.as_str(), *span)),
            name.span(),
        )?;
        let commands = data
            .variants
            .iter()
            .map(|variant| Command::read(&name, variant))
            .collect::<syn::Result<Vec<_>>>()?;
        Ok(Group { name, prefix, owner, uses, commands })
    }

    fn is_model(&self) -> bool {
        matches!(self.owner, Some((OwnerKind::Model, _)))
    }

    /// The derive's refusals that need no message: 9.1's table of
    /// attributes that mean nothing together, and what makes IDs or
    /// shortcuts clash.
    fn check(&self) -> syn::Result<()> {
        let mut names: BTreeMap<&str, &Ident> = BTreeMap::new();
        let mut taken = Taken::default();
        for command in &self.commands {
            command.check(self)?;
            if let Some(earlier) = names.insert(&command.name, &command.variant) {
                return Err(error(
                    command.variant.span(),
                    format!(
                        "`{}::{}` and `{}::{earlier}` both have the ID `{}.{}`. Give one another \
                         name with `#[command(id = \"..\")]`.",
                        self.name, command.variant, self.name, self.prefix, command.name
                    ),
                ));
            }
            taken.add(&self.name, command)?;
        }
        Ok(())
    }
}

/// The keys the commands of one enum have taken so far, to refuse a
/// second command that wants the same.
#[derive(Default)]
struct Taken<'a> {
    /// Each shortcut that is one chord, in one spelling.
    chords: BTreeMap<String, &'a Ident>,
    /// The first chord of each shortcut that is a sequence.
    openings: BTreeMap<String, &'a Ident>,
    /// Each controller binding, in one spelling.
    buttons: BTreeMap<String, &'a Ident>,
}

impl<'a> Taken<'a> {
    /// Reads `command`'s shortcuts and controller buttons, refuses one
    /// that does not read, and one that clashes with an earlier command's.
    fn add(&mut self, group: &Ident, command: &'a Command) -> syn::Result<()> {
        let attrs = &command.attrs;
        let ordinary = attrs.shortcuts.iter().chain(attrs.binds.iter().map(|(keys, _)| keys));
        for written in ordinary {
            let read =
                parse_sequence(&written.value()).map_err(|why| error(written.span(), why))?;
            self.add_shortcut(group, command, written, &read)?;
        }
        if let Some(written) = &attrs.global_shortcut {
            let read = keys::global_shortcut(&written.value())
                .map_err(|why| error(written.span(), why))?;
            self.add_shortcut(group, command, written, &[read])?;
        }
        for written in &attrs.gamepad {
            let read = keys::gamepad(&written.value()).map_err(|why| error(written.span(), why))?;
            if let Some(earlier) = self.buttons.insert(read, &command.variant) {
                return Err(error(
                    written.span(),
                    format!(
                        "Gamepad binding `{}` is used by both `{group}::{earlier}` and \
                         `{group}::{}`.",
                        written.value(),
                        command.variant
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Takes `read`, which `written` spells, for `command`. A sequence
    /// whose first chord is another command's whole shortcut is refused as
    /// well as an equal one: the first chord would run that command before
    /// the second could come.
    fn add_shortcut(
        &mut self,
        group: &Ident,
        command: &'a Command,
        written: &LitStr,
        read: &[Shortcut],
    ) -> syn::Result<()> {
        let variant = &command.variant;
        let shortcut = written.value();
        let opening = spelled(&read[0]);
        let whole = read.iter().map(spelled).collect::<Vec<_>>().join(" ");
        let refuse = |message: String| error(written.span(), message);
        if let Some(earlier) = self.chords.insert(whole, variant) {
            return Err(refuse(format!(
                "Shortcut `{shortcut}` is used by both `{group}::{earlier}` and `{group}::{variant}`."
            )));
        }
        if read.len() == 1 {
            if let Some(earlier) = self.openings.get(&opening) {
                return Err(refuse(format!(
                    "Shortcut `{shortcut}` of `{group}::{variant}` is also the first chord of a \
                     sequence of `{group}::{earlier}`, which could then never be pressed. Give one \
                     of them another key."
                )));
            }
        } else {
            if let Some(earlier) = self.chords.get(&opening) {
                return Err(refuse(format!(
                    "Shortcut `{shortcut}` of `{group}::{variant}` begins with `{}`, which is the \
                     whole shortcut of `{group}::{earlier}`: it would run before the second chord \
                     was pressed. Give one of them another key.",
                    shortcut.split_whitespace().next().unwrap_or_default()
                )));
            }
            self.openings.insert(opening, variant);
        }
        Ok(())
    }
}

impl Command {
    fn read(group: &Ident, variant: &syn::Variant) -> syn::Result<Command> {
        let attrs = Attrs::read(&variant.attrs)?;
        let name = match &attrs.id {
            Some(id) if !is_kebab(&id.value()) => {
                return Err(error(
                    id.span(),
                    format!(
                        "`{}` is not an ID: it is lowercase words joined by hyphens",
                        id.value()
                    ),
                ));
            }
            Some(id) => id.value(),
            None => {
                let name = kebab(&variant.ident.to_string());
                if !is_kebab(&name) {
                    return Err(error(
                        variant.ident.span(),
                        format!(
                            "`{}` makes the ID `{name}`, which is not lowercase ASCII words \
                             joined by hyphens, as every language's IDs are. Give it one with \
                             `#[command(id = \"..\")]`.",
                            variant.ident
                        ),
                    ));
                }
                name
            }
        };
        let (shape, members) = match &variant.fields {
            Fields::Unit => (Shape::Unit, Punctuated::new()),
            Fields::Unnamed(fields) => (Shape::Tuple, fields.unnamed.clone()),
            Fields::Named(fields) => (Shape::Named, fields.named.clone()),
        };
        let internal = attrs.has("internal");
        if shape == Shape::Tuple && members.len() > 1 && !internal {
            return Err(error(
                variant.ident.span(),
                format!(
                    "`{group}::{}` has several unnamed fields, but a command's arguments have \
                     names. Name its fields, or mark it `#[command(internal)]`.",
                    variant.ident
                ),
            ));
        }
        if let Some(arg) = &attrs.arg
            && !(shape == Shape::Tuple && members.len() == 1)
        {
            return Err(error(
                arg.span(),
                format!(
                    "`arg` names the one field of a tuple variant, and `{group}::{}` has none",
                    variant.ident
                ),
            ));
        }
        let mut fields = Vec::new();
        let mut value = None;
        for (index, field) in members.iter().enumerate() {
            let marked = field.attrs.iter().find(|attr| attr.path().is_ident("value"));
            if let Some(marked) = marked {
                if shape == Shape::Tuple && members.len() == 1 {
                    return Err(error(
                        marked.span(),
                        "the one field of a tuple variant is its value already; remove `#[value]`",
                    ));
                }
                if value.replace(index).is_some() {
                    return Err(error(
                        marked.span(),
                        format!(
                            "`{group}::{}` marks two fields `#[value]`; a command sets one",
                            variant.ident
                        ),
                    ));
                }
            }
            fields.push(Field::read(field, index, shape, members.len(), attrs.arg.as_ref())?);
        }
        if shape == Shape::Tuple && members.len() == 1 {
            value = Some(0);
        }
        let mut command = Command {
            variant: variant.ident.clone(),
            shape,
            fields,
            value,
            doc: doc_text(&variant.attrs),
            attrs,
            name,
        };
        command.check_secret(group)?;
        // Only the person gives a secret, so nothing else is offered the
        // command, whether or not it says so itself.
        if !internal && command.has_secret() {
            command.attrs.flags.entry("not_scriptable").or_insert(variant.ident.span());
        }
        Ok(command)
    }

    /// Whether it carries a `Secret`, by itself or inside another type.
    fn has_secret(&self) -> bool {
        self.fields.iter().any(|field| holds_secret(&field.ty))
    }

    /// Whether it has no form outside the app: an internal command, and one
    /// that carries a `Secret`.
    fn stays_inside(&self) -> bool {
        self.attrs.has("internal") || self.has_secret()
    }

    /// The rules for a command that a person reaches and that carries a
    /// `Secret`: the field holds it alone, so that a password field can fill
    /// it, and nothing sends the command but what the person does in the
    /// window.
    fn check_secret(&self, group: &Ident) -> syn::Result<()> {
        if self.attrs.has("internal") || !self.has_secret() {
            return Ok(());
        }
        let label = self.label(group);
        let nested = |field: &&Field| holds_secret(&field.ty) && !is_secret(&field.ty);
        if let Some(field) = self.fields.iter().find(nested) {
            return Err(error(
                field.ty.span(),
                format!(
                    "`{label}` holds a `Secret` inside another type. Give the secret a field of \
                     its own, whose empty `Secret` says that nothing was typed."
                ),
            ));
        }
        for (name, why) in [
            ("always_ask", "no script or client can call it, so there is no call to ask about"),
            ("bridge", "a page may ask only for what a client could"),
            ("while_locked", "what is typed at a locked machine goes to the lock screen alone"),
            ("bind", "a key would send a secret that is written in the program"),
        ] {
            if let Some(span) = self.attrs.span_of(name) {
                return Err(error(
                    span,
                    format!(
                        "`{label}` carries a `Secret`, which only the person gives, by typing it. \
                         Remove `{name}`: {why}."
                    ),
                ));
            }
        }
        if let Some(query) = self
            .fields
            .iter()
            .filter(|field| holds_secret(&field.ty))
            .find_map(|field| field.choices.as_ref())
        {
            return Err(error(
                query.span(),
                format!("`choices = {query}` would list the secrets that `{label}` can carry"),
            ));
        }
        Ok(())
    }

    fn label(&self, group: &Ident) -> String {
        format!("{group}::{}", self.variant)
    }

    /// 9.1's table of attributes that mean nothing together, and the
    /// other rules a command's attributes and fields must follow.
    fn check(&self, group: &Group) -> syn::Result<()> {
        let label = self.label(&group.name);
        let attrs = &self.attrs;
        if attrs.has("internal") {
            const NEVER: [&str; 15] = [
                "shortcut",
                "global_shortcut",
                "gamepad",
                "bind",
                "standard",
                "icon",
                "view",
                "destructive",
                "confirm",
                "always_ask",
                "returns",
                "long",
                "bridge",
                "not_scriptable",
                "while_locked",
            ];
            for name in NEVER {
                if let Some(span) = attrs.span_of(name) {
                    let effect =
                        if ["shortcut", "global_shortcut", "gamepad", "bind"].contains(&name) {
                            "would never run it"
                        } else {
                            "would mean nothing"
                        };
                    return Err(error(
                        span,
                        format!(
                            "`{}` is internal, so `{name}` {effect}. Remove `{name}`, or `internal`.",
                            self.variant
                        ),
                    ));
                }
            }
        } else if self.doc.is_none() {
            return Err(error(
                self.variant.span(),
                format!(
                    "`{label}` has no doc comment, which is its description for clients and \
                     developers. Add one that says what it does."
                ),
            ));
        }
        let variant = &self.variant;
        refuse_pair(
            attrs,
            ("view", &["destructive", "confirm", "no_merge"]),
            variant,
            "changes only what the window shows, records no undo step and keeps nothing",
        )?;
        refuse_pair(
            attrs,
            ("standard", &["shortcut", "gamepad", "icon"]),
            variant,
            "handles a standard command, whose shortcut, controller binding and icon are the \
             system's",
        )?;
        refuse_pair(
            attrs,
            ("always_ask", &["not_scriptable"]),
            variant,
            "is asked about at every script's or client's call, and no script or client can \
             call a `not_scriptable` command",
        )?;
        refuse_pair(
            attrs,
            ("bridge", &["not_scriptable"]),
            variant,
            "may be sent by a page, which is checked as a client is",
        )?;
        refuse_pair(
            attrs,
            ("while_locked", &["destructive", "confirm", "always_ask"]),
            variant,
            "can be pressed by anyone at a locked machine, so it may not lose data or ask the \
             person",
        )?;
        if attrs.has("while_locked")
            && let Some(identifier) = self.uses().into_iter().next()
        {
            // A standard Share or Print carries its identifier unwritten.
            let span = attrs
                .uses
                .iter()
                .find(|(name, _)| *name == identifier)
                .map(|(_, span)| *span)
                .or_else(|| attrs.span_of("standard"))
                .unwrap_or_else(|| self.variant.span());
            let reach = if USES[..SENDING].contains(&identifier.as_str()) {
                "sends data out of the app"
            } else {
                "reaches a sensor or asks for rights"
            };
            return Err(error(
                span,
                format!(
                    "`{}` uses `{identifier}`, which {reach}, so it cannot be `while_locked`: \
                     anyone at a locked machine can press it. It waits for the unlock instead.",
                    self.variant
                ),
            ));
        }
        if let Some(span) = attrs.span_of("global_shortcut") {
            if !group.is_model() {
                return Err(error(
                    span,
                    format!(
                        "`{label}` is not a model's command, and a global shortcut works while \
                         another app is in front, where no window can offer it. Put it among a \
                         model's commands."
                    ),
                ));
            }
            let only_bool = self.fields.is_empty()
                || (self.fields.len() == 1 && self.value == Some(0) && is_bool(&self.fields[0].ty));
            if !only_bool {
                return Err(error(
                    span,
                    format!(
                        "`{label}` takes arguments, and a global shortcut works while another app \
                         is in front, where nothing can give them. Give it no fields, or only a \
                         `bool` value."
                    ),
                ));
            }
        }
        if self.value.is_none() {
            for name in ["bind", "range", "no_merge"] {
                if let Some(span) = attrs.span_of(name) {
                    return Err(error(
                        span,
                        format!(
                            "`{label}` sets no value, so `{name}` has nothing to act on. Mark the \
                             field it sets with `#[value]`, or remove `{name}`."
                        ),
                    ));
                }
            }
        }
        if let Some(standard) = &attrs.standard
            && reserved().standard_id(&standard.to_string()).is_none()
        {
            return Err(error(
                standard.span(),
                format!(
                    "`{standard}` is not one of DukUI's standard commands, which \
                     dukui-reserved(7) lists"
                ),
            ));
        }
        if group.owner.is_none()
            && let Some(query) = self.fields.iter().find_map(|field| field.choices.as_ref())
        {
            return Err(error(
                query.span(),
                format!(
                    "`choices = {query}` names a query of the group's owner, and `{}` names no \
                     owner. Add `#[commands(model = ..)]` or `#[commands(component = ..)]`.",
                    group.name
                ),
            ));
        }
        if attrs.has("bridge")
            && let Some((ty, kind)) = self.fields.iter().find_map(|field| person_only(&field.ty))
        {
            return Err(error(
                ty.span(),
                format!(
                    "`#[command(bridge)]` cannot go on `{label}`, which carries a `{kind}` that \
                     only the person can give. A page may ask only for what a client could."
                ),
            ));
        }
        if let Some(name) = &attrs.icon {
            refuse_unknown_icon(name)?;
        }
        Ok(())
    }

    /// The command's uses, with what a standard Share or Print carries
    /// without writing it.
    fn uses(&self) -> Vec<String> {
        let mut uses: Vec<String> = self.attrs.uses.iter().map(|(name, _)| name.clone()).collect();
        let carried = match self.attrs.standard.as_ref().map(ToString::to_string).as_deref() {
            Some("Share") => Some("share"),
            Some("Print") => Some("print"),
            _ => None,
        };
        if let Some(carried) = carried
            && !uses.iter().any(|name| name == carried)
        {
            uses.push(carried.to_owned());
        }
        uses
    }
}

/// Refuses the attribute `first` beside any of `others`, saying why:
/// what `first` makes the command.
fn refuse_pair(
    attrs: &Attrs,
    (first, others): (&str, &[&str]),
    variant: &Ident,
    why: &str,
) -> syn::Result<()> {
    if attrs.span_of(first).is_none() {
        return Ok(());
    }
    for other in others {
        if let Some(span) = attrs.span_of(other) {
            return Err(error(
                span,
                format!(
                    "`{variant}` is `{first}`: it {why}, so `{other}` does not fit it. Remove \
                     `{other}`, or `{first}`."
                ),
            ));
        }
    }
    Ok(())
}

/// `shortcut` in one spelling, the same for any two shortcuts of the
/// same keys: its modifiers in one order, then its key.
fn spelled(shortcut: &Shortcut) -> String {
    let Modifiers { control, alt, shift, logo } = shortcut.modifiers;
    let held = [(control, "ctrl"), (alt, "alt"), (shift, "shift"), (logo, "super")];
    let mut parts: Vec<String> =
        held.iter().filter(|(holds, _)| *holds).map(|(_, name)| (*name).to_owned()).collect();
    parts.push(match shortcut.key {
        Key::Named(named) => format!("{named:?}"),
        Key::Character(character) => character.to_string(),
    });
    parts.join("+")
}

/// Whether a type is a list a message may count with `$<arg>-count`:
/// `Keys`, a `Vec` or a set, an array or a slice, spelled by name.
fn is_list(ty: &Type) -> bool {
    match ty {
        Type::Path(path) => path.path.segments.last().is_some_and(|last| {
            ["Keys", "Vec", "VecDeque", "BTreeSet", "HashSet"]
                .contains(&last.ident.to_string().as_str())
        }),
        Type::Array(_) | Type::Slice(_) => true,
        Type::Reference(reference) => is_list(&reference.elem),
        Type::Paren(paren) => is_list(&paren.elem),
        Type::Group(group) => is_list(&group.elem),
        _ => false,
    }
}

/// Whether a type is spelled `bool`.
fn is_bool(ty: &Type) -> bool {
    matches!(ty, Type::Path(path) if path.qself.is_none() && path.path.is_ident("bool"))
}

/// The first value only the person can give in `ty`, wherever it is
/// held (`Option<FileRef>`, `Vec<Secret>`, `(Edit, u8)`), with its kind, as
/// its name spells it, for an error that says which. A type under another
/// name is refused all the same, by the `BridgeArg` bound of each field.
fn person_only(ty: &Type) -> Option<(&Type, &'static str)> {
    let mut inside = Vec::new();
    collect_types(ty, &mut inside);
    inside.into_iter().find_map(|ty| {
        let Type::Path(path) = ty else { return None };
        let last = path.path.segments.last()?.ident.to_string();
        ["Secret", "FileRef", "Edit", "RichEdit"]
            .into_iter()
            .find(|kind| *kind == last)
            .map(|kind| (ty, kind))
    })
}

/// Whether a type is spelled `Secret`. An app that spells it otherwise is
/// refused all the same: a command that a person reaches carries only
/// `CommandArg`s, and a `Secret` is none.
fn is_secret(ty: &Type) -> bool {
    match ty {
        Type::Path(path) => path.path.segments.last().is_some_and(|last| last.ident == "Secret"),
        Type::Paren(paren) => is_secret(&paren.elem),
        Type::Group(group) => is_secret(&group.elem),
        _ => false,
    }
}

/// Whether a type is a `Secret` or holds one (`Option<Secret>`).
fn holds_secret(ty: &Type) -> bool {
    let mut inside = Vec::new();
    collect_types(ty, &mut inside);
    inside.into_iter().any(is_secret)
}

impl Field {
    fn read(
        field: &syn::Field,
        index: usize,
        shape: Shape,
        count: usize,
        arg: Option<&LitStr>,
    ) -> syn::Result<Field> {
        let member = match &field.ident {
            Some(ident) => syn::Member::Named(ident.clone()),
            None => syn::Member::Unnamed(syn::Index::from(index)),
        };
        let arg = match (&field.ident, shape, count) {
            (Some(ident), _, _) => kebab(&ident.to_string()),
            (None, Shape::Tuple, 1) => arg.map_or_else(|| "value".to_owned(), LitStr::value),
            (None, _, _) => index.to_string(),
        };
        let mut choices = None;
        for attr in field.attrs.iter().filter(|attr| attr.path().is_ident("arg")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("choices") {
                    choices = Some(meta.value()?.parse::<Ident>()?);
                    Ok(())
                } else {
                    Err(meta.error("a command's field takes `#[arg(choices = query)]`"))
                }
            })?;
        }
        Ok(Field { member, ty: field.ty.clone(), arg, choices, doc: doc_text(&field.attrs) })
    }

    /// The binding a pattern gives this field: never the field's own name,
    /// which would make `field: field` patterns the compiler warns about.
    /// It carries the span of the field's type, so an error about the
    /// field's value points at the field.
    fn binding(&self) -> Ident {
        let span = self.ty.span();
        match &self.member {
            syn::Member::Named(ident) => format_ident!("field_{}", ident, span = span),
            syn::Member::Unnamed(index) => format_ident!("field_{}", index.index, span = span),
        }
    }
}

impl Group {
    /// Checks each command's Fluent message (section 9.2): a label for
    /// every command a person reaches that is not a standard one, `.confirm`
    /// for a confirmed command, `.title` for a label that uses arguments,
    /// variables that are the command's arguments, and an internal
    /// command's message holding `.undo` alone.
    ///
    /// It gives all that is wrong, one error for a command at most.
    fn check_messages(&self, context: &Context) -> Vec<syn::Error> {
        let needed = self
            .commands
            .iter()
            .any(|command| !command.attrs.has("internal") && command.attrs.standard.is_none());
        let messages = match &context.messages {
            Ok(messages) => messages,
            Err(missing) if needed => return vec![error(self.name.span(), missing)],
            Err(_) => return Vec::new(),
        };
        let faults = self.commands.iter().map(|command| self.check_words(command, messages));
        faults.filter_map(Result::err).collect()
    }

    fn check_words(&self, command: &Command, messages: &Messages) -> syn::Result<()> {
        let (id, span) = (self.message_id(command), command.variant.span());
        let message = if command.attrs.has("internal") || command.attrs.standard.is_some() {
            messages.get(&id)
        } else {
            Some(messages.require(&id, &sentence(&command.variant), span)?)
        };
        match message {
            Some(message) => self.check_message(command, &id, message, messages),
            None if command.attrs.has("confirm") => Err(missing_confirm(messages, &id, span)),
            None => Ok(()),
        }
    }

    /// The Fluent ID of the command's message: it follows the variant's
    /// name, so an `id` that keeps an earlier name leaves it alone.
    fn message_id(&self, command: &Command) -> String {
        format!("{}-{}", self.prefix, kebab(&command.variant.to_string()))
    }

    fn check_message(
        &self,
        command: &Command,
        id: &str,
        message: &Message,
        messages: &Messages,
    ) -> syn::Result<()> {
        let span = command.variant.span();
        let label = command.label(&self.name);
        if command.attrs.has("internal") {
            let only_undo = message.value.is_none()
                && message.attributes.keys().all(|attribute| attribute == "undo");
            if !only_undo {
                return Err(error(
                    span,
                    format!(
                        "`{id}` is the message of `{label}`, which is internal: no person sees \
                         it, so its message holds `.undo` alone, to name an undo step it begins"
                    ),
                ));
            }
        }
        if command.attrs.has("confirm") && !message.attributes.contains_key("confirm") {
            return Err(missing_confirm(messages, id, span));
        }
        let arguments: BTreeSet<String> = command
            .fields
            .iter()
            .flat_map(|field| {
                let count = is_list(&field.ty).then(|| format!("{}-count", field.arg));
                std::iter::once(field.arg.clone()).chain(count)
            })
            .collect();
        if let Some(unknown) =
            message.variables().into_iter().find(|name| !arguments.contains(*name))
        {
            let names: Vec<String> =
                command.fields.iter().map(|field| format!("`{}`", field.arg)).collect();
            let has = if names.is_empty() {
                "It has no arguments.".to_owned()
            } else {
                format!("Its arguments are {}.", names.join(", "))
            };
            return Err(error(
                span,
                format!("`{id}` uses `${unknown}`, which `{label}` does not have. {has}"),
            ));
        }
        if let Some(secret) = command
            .fields
            .iter()
            .filter(|field| holds_secret(&field.ty))
            .find(|field| message.variables().into_iter().any(|name| *name == field.arg))
        {
            return Err(error(
                span,
                format!(
                    "`{id}` uses `${}`, which is a `Secret` of `{label}`: no text shows one",
                    secret.arg
                ),
            ));
        }
        let label_uses_arguments = message.value.as_ref().is_some_and(|names| !names.is_empty());
        if label_uses_arguments && !message.attributes.contains_key("title") {
            return Err(error(
                span,
                format!(
                    "The label of `{id}` uses the command's arguments, so it needs a `.title`: \
                     the command's name where its arguments are not at hand, such as \
                     `.title = {}`.",
                    sentence(&command.variant)
                ),
            ));
        }
        Ok(())
    }
}

fn missing_confirm(messages: &Messages, id: &str, span: Span) -> syn::Error {
    error(
        span,
        format!(
            "`{id}` is `confirm`, so its message needs a `.confirm` attribute, the question DukUI \
             asks. Add it in {}.",
            messages.first_file()
        ),
    )
}

/// A variant's name as a sentence-case label, for the line an error
/// suggests: `SaveAgain` reads "Save again".
fn sentence(variant: &Ident) -> String {
    let words = variant.to_string().to_title_case().to_lowercase();
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// `match self` over `arms`, or `match *self {}` for an enum without
/// commands, whose reference the compiler does not see as empty.
fn match_self(arms: &[TokenStream]) -> TokenStream {
    if arms.is_empty() { quote!(match *self {}) } else { quote!(match self { #(#arms,)* }) }
}

impl Group {
    /// The lines of the program's facts that say what commands the group
    /// has, and how it declares them. An internal one is for the app alone.
    fn records(&self, package: &str, messages: Option<&Messages>) -> Vec<String> {
        let what = format!("commands {}", self.prefix);
        let offers = facts::offers(package, &what, &self.write_folder_test(messages));
        let commands = self.commands.iter().filter(|command| !command.attrs.has("internal"));
        let commands = commands.filter_map(|command| {
            facts::command(package, &format!("{}.{}", self.prefix, command.name))
        });
        offers.into_iter().chain(commands).collect()
    }

    fn write(&self, tracking: &TokenStream, messages: Option<&Messages>) -> TokenStream {
        let name = &self.name;
        let prefix = &self.prefix;
        let clone = self.write_clone();
        let debug = self.write_debug();
        let partial_eq = self.write_partial_eq();
        let commands = self.write_commands(messages);
        let sets_value = self.write_sets_value();
        let owner = self.write_owner();
        let uses = self.write_uses();
        let checks = self.write_type_checks();
        let folder_test = self.write_folder_test(messages);
        quote! {
            #tracking
            #clone
            #debug
            #partial_eq
            #commands
            #sets_value
            #owner
            #uses
            #checks
            impl ::dukui::__private::folder::GroupPrefix for #name {
                const PREFIX: &'static str = #prefix;
            }
            #folder_test
        }
    }

    /// A pattern that binds each field of `command` by its binding name.
    fn pattern(&self, command: &Command, rename: impl Fn(&Field) -> Ident) -> TokenStream {
        let name = &self.name;
        let variant = &command.variant;
        let bindings = command.fields.iter().map(&rename);
        match command.shape {
            Shape::Unit => quote!(#name::#variant),
            Shape::Tuple => quote!(#name::#variant(#(#bindings),*)),
            Shape::Named => {
                let members = command.fields.iter().map(|field| &field.member);
                quote!(#name::#variant { #(#members: #bindings),* })
            }
        }
    }

    fn write_clone(&self) -> TokenStream {
        let name = &self.name;
        let arms = self.commands.iter().map(|command| {
            let pattern = self.pattern(command, Field::binding);
            let cloned = self.pattern(command, Field::binding);
            // Each field goes through `CommandField`, spanned on its type,
            // so a field that is not `Clone` gets the one error at the field.
            let clones = command.fields.iter().map(|field| {
                let binding = field.binding();
                quote_spanned!(site(&field.ty)=>
                    let #binding = ::dukui::__private::clone_field(#binding);
                )
            });
            quote!(#pattern => { #(#clones)* #cloned })
        });
        let arms: Vec<TokenStream> = arms.collect();
        let body = match_self(&arms);
        quote! {
            impl ::core::clone::Clone for #name {
                fn clone(&self) -> #name {
                    #body
                }
            }
        }
    }

    fn write_debug(&self) -> TokenStream {
        let name = &self.name;
        let arms = self.commands.iter().map(|command| {
            let pattern = self.pattern(command, Field::binding);
            let variant = command.variant.to_string();
            let bindings: Vec<TokenStream> = command
                .fields
                .iter()
                .map(|field| {
                    let binding = field.binding();
                    quote_spanned!(site(&field.ty)=> ::dukui::__private::debug_field(#binding))
                })
                .collect();
            match command.shape {
                Shape::Unit => quote!(#pattern => f.write_str(#variant)),
                Shape::Tuple => {
                    quote!(#pattern => f.debug_tuple(#variant)#(.field(#bindings))*.finish())
                }
                Shape::Named => {
                    let names = command.fields.iter().map(|field| match &field.member {
                        syn::Member::Named(ident) => ident.to_string(),
                        syn::Member::Unnamed(index) => index.index.to_string(),
                    });
                    quote!(#pattern => f.debug_struct(#variant)#(.field(#names, #bindings))*.finish())
                }
            }
        });
        let arms: Vec<TokenStream> = arms.collect();
        let body = match_self(&arms);
        quote! {
            impl ::core::fmt::Debug for #name {
                fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    #body
                }
            }
        }
    }

    fn write_partial_eq(&self) -> TokenStream {
        let name = &self.name;
        let arms = self.commands.iter().map(|command| {
            let side = |side: &str, field: &Field| {
                format_ident!("{side}_{}", field.binding(), span = field.ty.span())
            };
            let left = self.pattern(command, |field| side("left", field));
            let right = self.pattern(command, |field| side("right", field));
            let same = command.fields.iter().map(|field| {
                let left = side("left", field);
                let right = side("right", field);
                quote_spanned!(site(&field.ty)=> && ::dukui::__private::eq_field(#left, #right))
            });
            quote!((#left, #right) => true #(#same)*)
        });
        let others = (self.commands.len() > 1).then(|| quote!(_ => false,));
        // An enum without commands has no value to compare.
        let body = if self.commands.is_empty() {
            quote!(match *self {})
        } else {
            quote!(match (self, other) { #(#arms,)* #others })
        };
        quote! {
            impl ::core::cmp::PartialEq for #name {
                fn eq(&self, other: &#name) -> bool {
                    #body
                }
            }
        }
    }

    /// The `message` method: each command's Fluent message with its
    /// English entry and the arguments that can be shown as text, so a
    /// label is formatted where it is read, in the person's language.
    fn write_messages(&self, messages: Option<&Messages>) -> TokenStream {
        let Some(messages) = messages else {
            return TokenStream::new();
        };
        let arms: Vec<TokenStream> = self
            .commands
            .iter()
            .filter_map(|command| {
                let id = format!("{}-{}", self.prefix, kebab(&command.variant.to_string()));
                let message = messages.get(&id)?;
                let source = &message.source;
                let pattern = self.pattern(command, Field::binding);
                let args = command.fields.iter().map(|field| {
                    let (binding, arg) = (field.binding(), &field.arg);
                    quote! {
                        // Each reference asks for one kind of argument.
                        #[allow(clippy::needless_borrow)]
                        {
                            use ::dukui::__private::{Named as _, Readable as _, Unreadable as _};
                            if let ::core::option::Option::Some(value) =
                                (&&&::dukui::__private::Probe(#binding)).probe()
                            {
                                text = text.arg(#arg, value);
                            }
                        }
                    }
                });
                Some(quote! {
                    #pattern => {
                        let mut text = ::dukui::Text::message_in(#id, #source);
                        #(#args)*
                        ::core::option::Option::Some(text)
                    }
                })
            })
            .collect();
        if arms.is_empty() {
            return TokenStream::new();
        }
        let rest =
            (arms.len() < self.commands.len()).then(|| quote!(_ => ::core::option::Option::None,));
        quote! {
            fn message(&self) -> ::core::option::Option<::dukui::Text> {
                match self { #(#arms)* #rest }
            }
        }
    }

    /// The `choice` method: what each command's value reads as when it is
    /// one of an enum's choices, for a command whose label does not say
    /// it already, as a label that uses arguments does.
    fn write_choice(&self, messages: Option<&Messages>) -> TokenStream {
        let arms: Vec<TokenStream> = self
            .commands
            .iter()
            .filter(|command| !command.attrs.has("internal"))
            .filter_map(|command| {
                let value = command.fields[command.value?].binding();
                let message = messages.and_then(|messages| messages.get(&self.message_id(command)));
                let said = message
                    .and_then(|message| message.value.as_ref())
                    .is_some_and(|variables| !variables.is_empty());
                if said {
                    return None;
                }
                let pattern = self.pattern(command, Field::binding);
                Some(quote! {
                    #pattern => {
                        use ::dukui::__private::{Chosen as _, Unchosen as _};
                        (&::dukui::__private::Probe(#value)).choice()
                    }
                })
            })
            .collect();
        if arms.is_empty() {
            return TokenStream::new();
        }
        let rest =
            (arms.len() < self.commands.len()).then(|| quote!(_ => ::core::option::Option::None,));
        quote! {
            fn choice(&self) -> ::core::option::Option<::dukui::Text> {
                #[allow(unused_variables)]
                match self { #(#arms)* #rest }
            }
        }
    }

    fn write_commands(&self, messages: Option<&Messages>) -> TokenStream {
        let message = self.write_messages(messages);
        let choice = self.write_choice(messages);
        let name = &self.name;
        let ids = self.commands.iter().map(|command| {
            let pattern = self.pattern(command, |_| format_ident!("_"));
            let id = format!("{}.{}", self.prefix, command.name);
            quote!(#pattern => #id)
        });
        let attributes = self.commands.iter().map(|command| {
            let pattern = self.pattern(command, |_| format_ident!("_"));
            let calls = command_attribute_calls(command);
            quote!(#pattern => ::dukui::Attributes::new()#(#calls)*)
        });
        let (ids, attributes) = if self.commands.is_empty() {
            (quote!(match *self {}), quote!(match *self {}))
        } else {
            (quote!(match self { #(#ids,)* }), quote!(match self { #(#attributes,)* }))
        };
        let in_range = self.write_in_range();
        let value_range = self.write_value_range();
        let args = self.write_args();
        let has_args = self.write_has_args();
        let kept = self.write_kept();
        let keyed = self.write_keyed();
        let asked = self.write_asked();
        let same_but_value = self.write_same_but_value();
        quote! {
            impl ::dukui::Commands for #name {
                fn id(&self) -> &'static str {
                    #ids
                }

                fn attributes(&self) -> ::dukui::Attributes {
                    #attributes
                }

                #message
                #choice
                #in_range
                #value_range
                #args
                #has_args
                #kept
                #keyed

                #asked
                #same_but_value
            }
        }
    }

    /// `Commands::keyed`: each command a person's key can reach with
    /// nothing to take its arguments from (section 9.9). A command with no
    /// fields is whole when it has shortcuts or handles a standard command,
    /// whose keys the keymap gives. A `bind` is whole when the value is
    /// the command's only field, and otherwise changes the value of the
    /// nearest offer of the command.
    fn write_keyed(&self) -> TokenStream {
        let name = &self.name;
        let mut entries = Vec::new();
        for command in self.commands.iter().filter(|command| !command.attrs.has("internal")) {
            let attrs = &command.attrs;
            if command.fields.is_empty()
                && (!attrs.shortcuts.is_empty() || attrs.standard.is_some())
            {
                let keys = &attrs.shortcuts;
                let whole = self.construct(command, &[]);
                entries.push(quote! {
                    ::dukui::__private::Keyed {
                        keys: &[#(#keys),*],
                        make: ::dukui::__private::KeyedMake::Whole(#whole),
                    }
                });
            }
            let id = format!("{}.{}", self.prefix, command.name);
            for (keys, value) in &attrs.binds {
                let make = match command.value {
                    Some(0) if command.fields.len() == 1 => {
                        let whole = self.construct(command, &[(0, value)]);
                        quote!(::dukui::__private::KeyedMake::Whole(#whole))
                    }
                    _ => {
                        // The value's type is the field's, so a bare `3` is a `u8` where the
                        // field is one, and not the `i32` that `with_value` would see.
                        let ty = command.value.map(|index| &command.fields[index].ty);
                        quote! {
                            ::dukui::__private::KeyedMake::Rebind {
                                id: #id,
                                rebind: |command: #name| {
                                    let value: #ty = #value;
                                    ::dukui::SetsValue::with_value(command, value)
                                },
                            }
                        }
                    }
                };
                entries.push(quote!(::dukui::__private::Keyed { keys: &[#keys], make: #make }));
            }
        }
        if entries.is_empty() {
            return TokenStream::new();
        }
        quote! {
            fn keyed() -> ::std::vec::Vec<::dukui::__private::Keyed<#name>> {
                ::std::vec![#(#entries),*]
            }
        }
    }

    /// The commands whose one field a query lists, which the command palette offers with each value.
    fn write_asked(&self) -> TokenStream {
        let Some((_, owner)) = &self.owner else { return TokenStream::new() };
        let folder = quote!(::dukui::__private::folder);
        let entries: Vec<TokenStream> = self
            .commands
            .iter()
            .filter(|command| !command.attrs.has("internal"))
            .filter_map(|command| {
                let [field] = command.fields.as_slice() else { return None };
                let query = choices_name(owner, field.choices.as_ref()?);
                let id = format!("{}.{}", self.prefix, command.name);
                let (arg, ty) = (&field.arg, &field.ty);
                Some(quote! {
                    ::dukui::__private::Asked {
                        id: #id,
                        arg: #arg,
                        query: #query,
                        kind: <#ty as #folder::FolderType>::folder_type,
                    }
                })
            })
            .collect();
        if entries.is_empty() {
            return TokenStream::new();
        }
        quote! {
            fn asked() -> ::std::vec::Vec<::dukui::__private::Asked> {
                ::std::vec![#(#entries),*]
            }
        }
    }

    /// The expression that makes `command` with `given` fields, by their
    /// index; the command has no others.
    fn construct(&self, command: &Command, given: &[(usize, &Expr)]) -> TokenStream {
        let name = &self.name;
        let variant = &command.variant;
        let values = given.iter().map(|(_, value)| value);
        match command.shape {
            Shape::Unit => quote!(#name::#variant),
            Shape::Tuple => quote!(#name::#variant(#(#values),*)),
            Shape::Named => {
                let members = given.iter().map(|(index, _)| &command.fields[*index].member);
                quote!(#name::#variant { #(#members: #values),* })
            }
        }
    }

    /// The fields of `command`, for the parts that `value.rs` writes.
    fn values(command: &Command) -> Vec<value::Field<'_>> {
        let fields = command.fields.iter().map(|field| value::Field {
            name: field.arg.clone(),
            member: field.member.clone(),
            ty: &field.ty,
        });
        fields.collect()
    }

    /// `Commands::in_range`: a command with a `range` holds its value to it,
    /// one that a person, a script or a client can send holds no NaN, and
    /// any other is always in range.
    fn write_in_range(&self) -> TokenStream {
        let name = &self.name;
        let checked: Vec<TokenStream> = self
            .commands
            .iter()
            .filter_map(|command| {
                let variant = &command.variant;
                let range = command.attrs.range.as_ref().zip(command.value);
                if command.attrs.has("internal") {
                    // Its other fields may be of any type.
                    let (range, index) = range?;
                    let member = &command.fields[index].member;
                    return Some(quote! {
                        #name::#variant { #member: value, .. } =>
                            ::dukui::__private::in_range(value, #range)
                    });
                }
                if command.fields.is_empty() {
                    return None;
                }
                if command.has_secret() {
                    // A text holds no NaN, so its other fields alone may.
                    let fields: Vec<value::Field<'_>> = Group::values(command)
                        .into_iter()
                        .filter(|field| !holds_secret(field.ty))
                        .collect();
                    let nan = value::holds_nan(&fields);
                    let bound = fields.iter().enumerate().map(|(index, field)| {
                        let (member, binding) = (&field.member, value::binding(index));
                        quote!(#member: #binding,)
                    });
                    return Some(quote!(#name::#variant { #(#bound)* .. } => !(#nan)));
                }
                let fields = Group::values(command);
                let pattern = value::pattern(&quote!(#name::#variant), &fields);
                let nan = value::holds_nan(&fields);
                let range = range.map(|(range, index)| {
                    let value = value::binding(index);
                    quote!(&& ::dukui::__private::in_range(#value, #range))
                });
                Some(quote!(#pattern => !(#nan) #range))
            })
            .collect();
        if checked.is_empty() {
            return TokenStream::new();
        }
        let rest = (checked.len() < self.commands.len()).then(|| quote!(_ => true,));
        quote! {
            fn in_range(&self) -> bool {
                match self { #(#checked,)* #rest }
            }
        }
    }

    /// `Commands::write_args` and `Commands::read_args`: the arguments of
    /// each command that is not internal, as a record (section 27.5). One
    /// that carries a `Secret` has none to give, and whoever hands it some is
    /// told that the person types it.
    fn write_args(&self) -> TokenStream {
        let name = &self.name;
        let public = || self.commands.iter().filter(|command| !command.stays_inside());
        if self.commands.iter().all(|command| command.attrs.has("internal")) {
            return TokenStream::new();
        }
        let writes = public().map(|command| {
            let variant = &command.variant;
            let fields = Group::values(command);
            let pattern = value::pattern(&quote!(#name::#variant), &fields);
            let write = value::write_record(&command.name, &fields);
            quote!(#pattern => { #write })
        });
        let reads = public().map(|command| {
            let variant = &command.variant;
            let id = format!("{}.{}", self.prefix, command.name);
            let path = quote!(#name::#variant);
            let read = value::read_record(&command.name, &path, &Group::values(command));
            quote!(#id => { #read })
        });
        let typed = self
            .commands
            .iter()
            .filter(|command| command.has_secret() && !command.attrs.has("internal"));
        let typed = typed.map(|command| {
            let id = format!("{}.{}", self.prefix, command.name);
            quote!(#id => ::dukui::__private::typed_by_the_person(),)
        });
        let rest = (public().count() < self.commands.len()).then(|| {
            quote! {
                _ => ::dukui::__private::no_args(self),
            }
        });
        quote! {
            fn write_args<S: ::dukui::serde::Serializer>(
                &self,
                to: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                match self { #(#writes)* #rest }
            }

            fn read_args<'de, D: ::dukui::serde::Deserializer<'de>>(
                id: &str,
                from: D,
            ) -> ::core::option::Option<::core::result::Result<Self, D::Error>> {
                ::core::option::Option::Some(match id {
                    #(#reads)*
                    #(#typed)*
                    _ => return ::core::option::Option::None,
                })
            }
        }
    }

    /// `Commands::has_args` for a group with a command that has no fields:
    /// whether this one has any.
    fn write_has_args(&self) -> TokenStream {
        let bare: Vec<TokenStream> = self
            .commands
            .iter()
            .filter(|command| command.fields.is_empty())
            .map(|command| self.pattern(command, Field::binding))
            .collect();
        if bare.is_empty() {
            return TokenStream::new();
        }
        quote! {
            fn has_args(&self) -> bool {
                !::core::matches!(self, #(#bare)|*)
            }
        }
    }

    /// `Commands::write_down` and `Commands::read_down`: how a recording
    /// keeps what the commands carry that have no form outside the app
    /// (section 24.4), a `Secret` as an empty one.
    fn write_kept(&self) -> TokenStream {
        let internal: Vec<kept::Internal<'_>> = self
            .commands
            .iter()
            .filter(|command| command.stays_inside())
            .map(|command| kept::Internal {
                id: format!("{}.{}", self.prefix, command.name),
                pattern: self.pattern(command, Field::binding),
                fields: command
                    .fields
                    .iter()
                    .map(|field| (field.arg.as_str(), field.binding(), &field.ty))
                    .collect(),
            })
            .collect();
        kept::methods(&internal)
    }

    /// `Commands::value_range` for a group with a `range`: the range of
    /// each command that has one, and none for the others.
    fn write_value_range(&self) -> TokenStream {
        let ranged: Vec<TokenStream> = self
            .commands
            .iter()
            .filter_map(|command| {
                let (range, index) = (command.attrs.range.as_ref()?, command.value?);
                let ty = &command.fields[index].ty;
                let pattern = self.pattern(command, |_| format_ident!("_"));
                Some(quote! {
                    #pattern => ::core::option::Option::Some(
                        ::dukui::__private::float_range::<#ty>(#range)
                    )
                })
            })
            .collect();
        if ranged.is_empty() {
            return TokenStream::new();
        }
        let rest = (ranged.len() < self.commands.len())
            .then(|| quote!(_ => ::core::option::Option::None,));
        quote! {
            fn value_range(&self) -> ::core::option::Option<::core::ops::RangeInclusive<f64>> {
                match self { #(#ranged,)* #rest }
            }
        }
    }

    /// `Commands::same_but_value`: two commands of one variant with a
    /// value field, equal in every other field, which undo merges.
    fn write_same_but_value(&self) -> TokenStream {
        let arms: Vec<TokenStream> = self
            .commands
            .iter()
            .filter_map(|command| {
                let index = command.value?;
                let one = self.pattern(command, |field| format_ident!("{}_one", field.binding()));
                let other =
                    self.pattern(command, |field| format_ident!("{}_other", field.binding()));
                let equal = command.fields.iter().enumerate().filter(|(at, _)| *at != index).map(
                    |(_, field)| {
                        let (one, other) = (
                            format_ident!("{}_one", field.binding()),
                            format_ident!("{}_other", field.binding()),
                        );
                        quote!(#one == #other)
                    },
                );
                Some(quote!((#one, #other) => true #(&& #equal)*))
            })
            .collect();
        if arms.is_empty() {
            return TokenStream::new();
        }
        quote! {
            fn same_but_value(&self, other: &Self) -> bool {
                #[allow(unused_variables)]
                match (self, other) { #(#arms,)* _ => false }
            }
        }
    }

    fn write_sets_value(&self) -> TokenStream {
        let name = &self.name;
        let arms = self.commands.iter().map(|command| {
            let label = command.label(name);
            let Some(index) = command.value else {
                let pattern = self.pattern(command, |_| format_ident!("_"));
                return quote!(command @ #pattern => {
                    ::dukui::__private::no_value_field(#label);
                    command
                });
            };
            let pattern = self.pattern(command, Field::binding);
            let old = command.fields[index].binding();
            let filled = self.pattern(command, |field| {
                if field.binding() == old { format_ident!("filled") } else { field.binding() }
            });
            quote!(#pattern => match ::dukui::__private::fill_value(value, #label) {
                ::core::option::Option::Some(filled) => #filled,
                ::core::option::Option::None => #pattern,
            })
        });
        let empty = self.commands.is_empty().then(|| quote!(_ => match self {}));
        quote! {
            impl<__DukuiValue: 'static> ::dukui::SetsValue<__DukuiValue> for #name {
                fn with_value(self, value: __DukuiValue) -> #name {
                    match self { #(#arms,)* #empty }
                }
            }
        }
    }

    fn write_owner(&self) -> TokenStream {
        let name = &self.name;
        let prefix = &self.prefix;
        let Some((kind, owner)) = &self.owner else { return TokenStream::new() };
        let model = (*kind == OwnerKind::Model).then(|| {
            quote! {
                impl ::dukui::ModelCommands for #name {
                    type Model = #owner;
                }
            }
        });
        quote! {
            #model
            impl ::dukui::__private::folder::OwnerPrefix for #owner {
                const PREFIX: &'static str = #prefix;
            }
        }
    }

    /// `Uses` for the standard commands, which any view may show, and for each
    /// group a component's views may show, a model's or that of a component
    /// that holds this one. On a model's
    /// group, `uses` names the first window's group, which only the
    /// commands folder records.
    fn write_uses(&self) -> TokenStream {
        if self.is_model() {
            return TokenStream::new();
        }
        let name = &self.name;
        let impls = self.uses.iter().map(|used| {
            quote_spanned! {site(&used)=>
                impl ::dukui::Uses<#used> for #name {
                    fn route() -> ::dukui::__private::Route {
                        use ::dukui::__private::{OfHolder as _, OfModel as _};
                        (&&::dukui::__private::Used::<#used>::NAMED).route()
                    }
                }
            }
        });
        quote! {
            #(#impls)*
            impl ::dukui::Uses<::dukui::Standard> for #name {
                fn route() -> ::dukui::__private::Route {
                    ::dukui::__private::Route::Standard
                }
            }
        }
    }

    /// The checks the compiler makes with the fields' types: a command a
    /// person reaches carries only `CommandArg`s, a range bounds a number
    /// with bounds of its type, an answer is a type the folder can name,
    /// and a `uses` constant exists.
    fn write_type_checks(&self) -> TokenStream {
        let mut checks = Vec::new();
        for command in &self.commands {
            // An internal command's fields meet `CommandField` in the
            // `Clone`, `Debug` and `PartialEq` impls.
            if !command.attrs.has("internal") {
                for field in &command.fields {
                    let ty = &field.ty;
                    if is_secret(ty) {
                        // An app's own type of that name would go unsaid.
                        checks.push(quote_spanned!(site(&ty)=>
                            let _: fn(#ty) -> ::dukui::Secret = |secret| secret;
                        ));
                        continue;
                    }
                    checks.push(quote_spanned!(site(&ty)=> command_arg::<#ty>();));
                    if command.attrs.has("bridge") {
                        checks.push(quote_spanned!(site(&ty)=> bridge_arg::<#ty>();));
                    }
                }
            }
            for constant in &command.attrs.uses_constants {
                checks.push(quote_spanned!(site(&constant)=> let _: &str = #constant;));
            }
            if let (Some(range), Some(index)) = (&command.attrs.range, command.value) {
                let ty = &command.fields[index].ty;
                checks.push(quote_spanned!(site(&ty)=> number::<#ty>();));
                checks.push(quote_spanned!(site(&range)=> bounds::<#ty>(#range);));
            }
            if let Some(returns) = &command.attrs.returns {
                checks.push(quote_spanned!(site(&returns)=> answer::<#returns>();));
            }
        }
        if checks.is_empty() {
            return TokenStream::new();
        }
        quote! {
            const _: () = {
                fn command_arg<T: ::dukui::CommandArg>() {}
                fn bridge_arg<T: ::dukui::__private::BridgeArg>() {}
                fn number<T: ::dukui::__private::Number>() {}
                fn bounds<T>(_: impl ::core::ops::RangeBounds<T>) {}
                fn answer<T: ::dukui::__private::folder::FolderType + 'static>() {}
                #[allow(dead_code)]
                fn checks() { #(#checks)* }
            };
        }
    }

    /// The test that compares the group, with what its owner declares,
    /// with its file in the commands folder (section 9.11).
    fn write_folder_test(&self, messages: Option<&Messages>) -> TokenStream {
        let name = &self.name;
        let prefix = &self.prefix;
        let test = format_ident!("commands_folder_holds_{}", name.to_string().to_snake_case());
        let folder = quote!(::dukui::__private::folder);
        let owner = self.owner.as_ref().map(|(_, owner)| owner);
        let commands = self.commands.iter().map(|command| {
            let id = self.message_id(command);
            let message = messages.and_then(|messages| messages.get(&id));
            command_schema(command, owner, &folder, (&id, message))
        });
        let uses =
            self.uses.iter().map(|used| quote!(<#used as #folder::GroupPrefix>::PREFIX.to_owned()));
        let (owner, declared) = match &self.owner {
            None => (quote!(::core::option::Option::None), quote!(::core::option::Option::None)),
            Some((OwnerKind::Model, owner)) => (
                quote!(::core::option::Option::Some(#folder::Owner::Model)),
                quote!(::core::option::Option::Some(::dukui::__private::model_declared::<#owner>(&mut types))),
            ),
            Some((OwnerKind::Component, owner)) => (
                quote!(::core::option::Option::Some(#folder::Owner::Component)),
                quote!(::core::option::Option::Some(::dukui::__private::component_declared::<#owner>(&mut types))),
            ),
        };
        let stored = match &self.owner {
            Some((OwnerKind::Model, owner)) => {
                quote_spanned!(site(&owner)=> (&#folder::Probe::<#owner>::new()).stored())
            }
            _ => quote!(::core::option::Option::None),
        };
        let probes = match &self.owner {
            Some((_, owner)) => self.write_probes(owner),
            None => {
                quote!(let undeclared: ::std::vec::Vec<::std::string::String> = ::std::vec::Vec::new();)
            }
        };
        quote! {
            #[cfg(test)]
            #[test]
            fn #test() {
                #[allow(unused_imports)]
                use #folder::{KeepsNoSettings as _, KeptSettings as _, Typed as _, Untyped as _};
                #[allow(unused_mut)]
                let mut types = #folder::Types::default();
                let commands = ::std::vec![#(#commands),*];
                let declared: ::core::option::Option<::dukui::__private::Declared> = #declared;
                #probes
                let (queries, prompts) = match declared {
                    ::core::option::Option::Some(declared) => (
                        declared.queries.unwrap_or_default(),
                        declared.prompts.unwrap_or_default(),
                    ),
                    ::core::option::Option::None => (::std::vec::Vec::new(), ::std::vec::Vec::new()),
                };
                #folder::check_group(
                    ::core::env!("CARGO_MANIFEST_DIR"),
                    &#folder::GroupSchema {
                        prefix: #prefix.to_owned(),
                        owner: #owner,
                        uses: ::std::vec![#(#uses),*],
                        commands,
                        queries,
                        prompts,
                        stored: #stored,
                        types,
                        undeclared,
                    },
                    #folder::is_of_a_test(
                        ::core::module_path!(),
                        ::core::option_env!("CARGO_TARGET_TMPDIR"),
                    ),
                );
            }
        }
    }

    /// What the owner offers that its `declare` must list (section 9.14):
    /// names for any type its commands carry, its queries, its prompts.
    fn write_probes(&self, owner: &Type) -> TokenStream {
        let folder = quote!(::dukui::__private::folder);
        let mut carried: Vec<&Type> = Vec::new();
        for field in self.commands.iter().flat_map(|command| &command.fields) {
            collect_types(&field.ty, &mut carried);
        }
        let mut seen = BTreeSet::new();
        carried.retain(|ty| seen.insert(quote!(#ty).to_string()));
        let names = carried.iter().map(|ty| {
            let shown = quote!(#ty).to_string().replace(' ', "");
            quote! {
                if (&#folder::Offers::<#owner, #ty>::new()).names()
                    && !declared.as_ref().is_some_and(|declared| {
                        declared.names.contains(&::core::any::TypeId::of::<#ty>())
                    })
                {
                    undeclared.push(::std::format!("d.names::<{}>()", #shown));
                }
            }
        });
        quote! {
            let mut undeclared: ::std::vec::Vec<::std::string::String> = ::std::vec::Vec::new();
            {
                #[allow(unused_imports)]
                use #folder::{
                    NotOffered as _, Offered as _, PromptsNotOffered as _, PromptsOffered as _,
                    QueriesNotOffered as _, QueriesOffered as _,
                };
                #(#names)*
                if (&#folder::Offers::<#owner>::new()).queries()
                    && declared.as_ref().is_some_and(|declared| declared.queries.is_none())
                {
                    undeclared.push("d.queries()".to_owned());
                }
                if (&#folder::Offers::<#owner>::new()).prompts()
                    && declared.as_ref().is_some_and(|declared| declared.prompts.is_none())
                {
                    undeclared.push("d.prompts()".to_owned());
                }
            }
        }
    }
}

/// `ty` and the types inside it that are named by a path, such as
/// `NoteId` in `Keys<NoteId>`: the types an owner may give names for.
fn collect_types<'a>(ty: &'a Type, into: &mut Vec<&'a Type>) {
    match ty {
        Type::Path(path) => {
            if !path.path.is_ident("str") {
                into.push(ty);
            }
            for segment in &path.path.segments {
                if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
                    for argument in &arguments.args {
                        if let syn::GenericArgument::Type(inner) = argument {
                            collect_types(inner, into);
                        }
                    }
                }
            }
        }
        Type::Tuple(tuple) => tuple.elems.iter().for_each(|inner| collect_types(inner, into)),
        Type::Array(array) => collect_types(&array.elem, into),
        Type::Slice(slice) => collect_types(&slice.elem, into),
        Type::Reference(reference) => collect_types(&reference.elem, into),
        Type::Paren(paren) => collect_types(&paren.elem, into),
        Type::Group(group) => collect_types(&group.elem, into),
        _ => {}
    }
}

/// The calls on `Attributes::new()` that say what a command's attributes
/// say of it.
fn command_attribute_calls(command: &Command) -> Vec<TokenStream> {
    let attrs = &command.attrs;
    let mut calls: Vec<TokenStream> = FLAGS
        .iter()
        .filter(|(flag, _)| attrs.has(flag))
        .map(|(flag, _)| {
            let method = format_ident!("{}", flag);
            quote!(.#method())
        })
        .collect();
    if command.has_secret() {
        calls.push(quote!(.secret()));
    }
    let uses = command.uses();
    if !uses.is_empty() {
        calls.push(quote!(.uses(&[#(#uses),*])));
    }
    if !attrs.shortcuts.is_empty() {
        let shortcuts = &attrs.shortcuts;
        calls.push(quote!(.shortcuts(&[#(#shortcuts),*])));
    }
    if let Some(global) = &attrs.global_shortcut {
        calls.push(quote!(.global_shortcut(#global)));
    }
    if !attrs.gamepad.is_empty() {
        let buttons = &attrs.gamepad;
        calls.push(quote!(.gamepad(&[#(#buttons),*])));
    }
    if let Some(icon) = &attrs.icon {
        calls.push(quote!(.icon(#icon)));
    }
    if let Some(returns) = &attrs.returns {
        calls.push(quote!(.returns::<#returns>()));
    }
    if let Some(standard) = &attrs.standard
        && let Some(id) = reserved().standard_id(&standard.to_string())
    {
        calls.push(quote!(.standard(#id)));
    }
    calls
}

/// The `CommandSchema` of one command, as the folder test builds it.
/// `message` is the Fluent ID of its message, and the message if there is
/// one.
fn command_schema(
    command: &Command,
    owner: Option<&Type>,
    folder: &TokenStream,
    message: (&str, Option<&Message>),
) -> TokenStream {
    let internal = command.attrs.has("internal");
    let name = &command.name;
    let description = written(command.doc.as_deref().filter(|_| !internal));
    let args = command.fields.iter().map(|field| {
        let arg = &field.arg;
        let ty = &field.ty;
        let folder_type = if internal {
            quote!((&#folder::Probe::<#ty>::new()).folder_type(&mut types))
        } else {
            quote!(<#ty as #folder::FolderType>::folder_type(&mut types))
        };
        let choices = match (&field.choices, owner) {
            (Some(query), Some(owner)) => {
                let name = choices_name(owner, query);
                quote!(::core::option::Option::Some(#name))
            }
            _ => quote!(::core::option::Option::None),
        };
        let description = written(field.doc.as_deref().filter(|_| !internal));
        quote! {
            #folder::ArgSchema {
                name: #arg.to_owned(),
                ty: #folder_type,
                choices: #choices,
                description: #description,
            }
        }
    });
    let value = match command.value {
        Some(index) => {
            let arg = &command.fields[index].arg;
            quote!(::core::option::Option::Some(#arg.to_owned()))
        }
        None => quote!(::core::option::Option::None),
    };
    let returns = match &command.attrs.returns {
        Some(ty) => {
            quote!(::core::option::Option::Some(<#ty as #folder::FolderType>::folder_type(&mut types)))
        }
        None => quote!(::core::option::Option::None),
    };
    let uses = command.uses();
    let flags = FLAGS
        .iter()
        .filter(|(flag, _)| *flag != "internal" && command.attrs.has(flag))
        .map(|(_, written)| *written);
    let optional = |text: Option<String>| written(text.as_deref());
    let attrs = &command.attrs;
    let standard = optional(attrs.standard.as_ref().map(ToString::to_string));
    let icon = optional(attrs.icon.as_ref().map(LitStr::value));
    let global_shortcut = optional(attrs.global_shortcut.as_ref().map(LitStr::value));
    let range =
        optional(attrs.range.as_ref().map(|range| quote!(#range).to_string().replace(' ', "")));
    let id = optional(attrs.id.as_ref().map(LitStr::value));
    let (message_id, message) = message;
    let renamed = command.name != kebab(&command.variant.to_string());
    let message_id = written(renamed.then_some(message_id));
    let card = card_schema(message.filter(|_| !internal), folder);
    let shortcuts = attrs.shortcuts.iter().map(LitStr::value);
    let gamepad = attrs.gamepad.iter().map(LitStr::value);
    let binds = attrs.binds.iter().map(|(keys, value)| {
        // `bind` without a value field was refused before this.
        let ty = command.value.map(|index| &command.fields[index].ty);
        quote!(#folder::Bind::of::<#ty>(#keys, &#value))
    });
    quote! {
        #folder::CommandSchema {
            name: #name.to_owned(),
            internal: #internal,
            description: #description,
            args: ::std::vec![#(#args),*],
            value: #value,
            returns: #returns,
            uses: ::std::vec![#(#uses),*],
            flags: ::std::vec![#(#flags),*],
            standard: #standard,
            icon: #icon,
            shortcuts: ::std::vec![#(#shortcuts.to_owned()),*],
            global_shortcut: #global_shortcut,
            gamepad: ::std::vec![#(#gamepad.to_owned()),*],
            binds: ::std::vec![#(#binds),*],
            range: #range,
            id: #id,
            message: #message_id,
            card: #card,
        }
    }
}

/// An `Option<String>` of the generated code.
fn written(text: Option<&str>) -> TokenStream {
    match text {
        Some(text) => quote!(::core::option::Option::Some(#text.to_owned())),
        None => quote!(::core::option::Option::None),
    }
}

/// The `Card` of a message that has a `.card`: the arguments its text
/// places, and those its selects choose on.
fn card_schema(message: Option<&Message>, folder: &TokenStream) -> TokenStream {
    let used = message
        .and_then(|message| Some((message.placed.get("card")?, message.attributes.get("card")?)));
    let Some((placed, all)) = used else { return quote!(::core::option::Option::None) };
    let chosen_on = all.difference(placed);
    let placed = placed.iter();
    quote! {
        ::core::option::Option::Some(#folder::Card {
            placed: ::std::vec![#(#placed),*],
            chosen_on: ::std::vec![#(#chosen_on),*],
        })
    }
}

#[cfg(test)]
mod tests;
