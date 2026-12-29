// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[queries]` and `#[prompts]` (sections 9.12 and 9.13 of the design):
//! an `impl` block whose methods are a model's, a component's or a
//! document type's queries or prompts.
//!
//! The block is written back as it is, without DukUI's attributes
//! (`#[query(..)]`, `#[prompt(..)]`, `#[arg(choices = ..)]`). Beside it
//! go the typed handle of each query, as a constant of the owner, and the
//! impl of `Queries`, `Prompts`, `DocumentQueries` or `DocumentPrompts`
//! that builds each schema for the commands folder. The folder's test
//! checks what these macros cannot see: the Fluent messages, which need
//! the owner's prefix. A failure here is a compile error naming the
//! method, so the unit tests check each error's words.

use heck::ToKebabCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Attribute, FnArg, ImplItem, ImplItemFn, ItemImpl, LitStr, Pat, ReturnType, Type};

use crate::common::{Context, doc_text, is_kebab, kebab, parse_uses, upper_snake};
use crate::facts;
use crate::fluent::Messages;

pub(crate) fn queries(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    with_record(Kind::Query, attr, item)
}

pub(crate) fn prompts(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    with_record(Kind::Prompt, attr, item)
}

/// The block expanded, with the record of how it stands ([`facts::offers`]).
fn with_record(kind: Kind, attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let declared = item.clone();
    let code = expand(kind, Context::of_crate(), attr, item)?;
    let block: ItemImpl = syn::parse2(declared.clone())?;
    let owner = match &*block.self_ty {
        Type::Path(path) => path.path.segments.last().map(|segment| &segment.ident),
        _ => None,
    };
    let facts = owner.map(|owner| facts::offered(kind.block(), owner, &declared));
    Ok(quote!(#code #facts))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Query,
    Prompt,
}

impl Kind {
    /// What one method of the block is called.
    fn word(self) -> &'static str {
        match self {
            Kind::Query => "query",
            Kind::Prompt => "prompt",
        }
    }

    /// The block's attribute.
    fn block(self) -> &'static str {
        match self {
            Kind::Query => "queries",
            Kind::Prompt => "prompts",
        }
    }
}

/// How a query answers, read from the return type as written.
struct Answer {
    /// The return type without `Later`: what the typed handle names.
    handle: Type,
    /// The type the folder's `returns` names: the handle's without `Result`.
    folder: Type,
    /// Whether the method returns `Later<..>`.
    later: bool,
}

struct Argument {
    name: syn::Ident,
    ty: Type,
    /// The query that lists the argument's values, by its method's name.
    choices: Option<syn::Ident>,
    /// Its doc comment.
    doc: Option<String>,
}

struct Method {
    name: syn::Ident,
    /// The name in the folder: the method's in kebab case, or the one
    /// `id = ".."` fixes.
    folder_name: String,
    description: String,
    arguments: Vec<Argument>,
    answer: Option<Answer>,
    uses: Vec<String>,
    /// The `uses` written as `dukui::command::uses` constants.
    constants: Vec<syn::Path>,
    flags: Vec<&'static str>,
    /// Whether a prompt returns a `Result`.
    fallible: bool,
}

fn expand(
    kind: Kind,
    ctx: &Context,
    attr: TokenStream,
    item: TokenStream,
) -> syn::Result<TokenStream> {
    let mut block: ItemImpl = syn::parse2(item)?;
    if let Some((_, path, _)) = &block.trait_ {
        return Err(syn::Error::new_spanned(
            path,
            format!("`#[{}]` goes on an `impl` block of a type, not on a trait's", kind.block()),
        ));
    }
    if !block.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &block.generics,
            format!(
                "a `#[{}]` block cannot have generic parameters: a client names its owner's {} \
                 by one ID each, whatever the types",
                kind.block(),
                kind.block()
            ),
        ));
    }
    let document = read_block_attribute(kind, attr)?;
    let mut methods = Vec::new();
    for item in &mut block.items {
        let ImplItem::Fn(function) = item else {
            return Err(syn::Error::new_spanned(
                &*item,
                format!(
                    "a `#[{}]` block holds only {}, which are methods: move this to another \
                     `impl` block",
                    kind.block(),
                    kind.block()
                ),
            ));
        };
        methods.push(read_method(kind, function, document.is_some())?);
    }
    let mut seen: Vec<&Method> = Vec::new();
    for method in &methods {
        if let Some(first) = seen.iter().find(|first| first.folder_name == method.folder_name) {
            return Err(syn::Error::new(
                method.name.span(),
                format!(
                    "`{}` and `{}` are both the {} `{}`: name one with \
                     `#[{}(id = \"..\")]`",
                    first.name,
                    method.name,
                    kind.word(),
                    method.folder_name,
                    kind.word()
                ),
            ));
        }
        seen.push(method);
    }
    let owner = (*block.self_ty).clone();
    let prefix = match &document {
        Some(given) => document_prefix(ctx, &owner, given.as_ref())?,
        None => quote!(<#owner as ::dukui::__private::folder::OwnerPrefix>::PREFIX),
    };
    let is_document = document.is_some();
    // Clients reach these methods through the folder and a handle, never by a
    // call in the app's Rust, so a method nothing else calls is not dead.
    block.attrs.push(syn::parse_quote!(#[allow(dead_code)]));
    let handles = if kind == Kind::Query {
        let handles = methods.iter().map(|method| handle(&owner, &prefix, method, is_document));
        quote! { impl #owner { #(#handles)* } }
    } else {
        TokenStream::new()
    };
    let by_name = (!is_document).then(|| by_name(kind, &prefix, &methods));
    let words = Words { kind, prefix: &prefix, messages: ctx.messages.as_ref().ok() };
    let schemas = schema_impl(&words, &owner, &methods, is_document, by_name.as_ref());
    // A `uses` constant is named, so the compiler checks it exists.
    let constants: Vec<&syn::Path> = methods.iter().flat_map(|method| &method.constants).collect();
    let constants = (!constants.is_empty()).then(|| {
        quote! {
            const _: () = { #(let _: &str = #constants;)* };
        }
    });
    Ok(quote! { #block #handles #schemas #constants })
}

/// Reads `#[queries(document, prefix = "..")]`: `None` for a model's or a
/// component's block, and for a document's block `Some` of the prefix it
/// names, if it names one.
fn read_block_attribute(kind: Kind, attr: TokenStream) -> syn::Result<Option<Option<LitStr>>> {
    let mut document = false;
    let mut prefix = None;
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("document") {
            document = true;
        } else if meta.path.is_ident("prefix") {
            prefix = Some(meta.value()?.parse::<LitStr>()?);
        } else {
            return Err(meta.error(format!(
                "`#[{}]` takes `document`, for a document type's block, and with it \
                 `prefix = \"..\"`",
                kind.block()
            )));
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, attr)?;
    if let (false, Some(prefix)) = (document, &prefix) {
        return Err(syn::Error::new(
            prefix.span(),
            format!(
                "`prefix` belongs to a document type's block, `#[{}(document, prefix = \"..\")]`: \
                 a model's and a component's {} take the prefix of their command group",
                kind.block(),
                kind.block()
            ),
        ));
    }
    Ok(document.then_some(prefix))
}

/// The prefix a document type's queries take: the one its block names, or
/// the type's name in kebab case.
fn document_prefix(
    ctx: &Context,
    owner: &Type,
    given: Option<&LitStr>,
) -> syn::Result<TokenStream> {
    let Type::Path(path) = owner else {
        return Err(syn::Error::new_spanned(
            owner,
            "a document block goes on the `impl` of a named type",
        ));
    };
    let name = path.path.segments.last().map_or_default(|segment| segment.ident.to_string());
    let prefix = match given {
        Some(given) => ctx.prefix(&name, Some((&given.value(), given.span())), given.span())?,
        None => ctx.prefix(&name, None, owner.span())?,
    };
    Ok(quote!(#prefix))
}

fn read_method(kind: Kind, function: &mut ImplItemFn, document: bool) -> syn::Result<Method> {
    let name = function.sig.ident.clone();
    let word = kind.word();
    if !function.sig.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &function.sig.generics,
            format!(
                "{word} `{name}` cannot have generic parameters: a client calls it by one ID, with \
                 arguments of one type each"
            ),
        ));
    }
    let Some(description) = doc_text(&function.attrs) else {
        let reason = match kind {
            Kind::Query => "what a client reads as the query's description: say what it returns",
            Kind::Prompt => "the prompt's description for developers: say what it asks for",
        };
        return Err(syn::Error::new(
            name.span(),
            format!("{word} `{name}` has no doc comment. It is {reason}."),
        ));
    };
    if function.sig.asyncness.is_some() {
        return Err(syn::Error::new(
            name.span(),
            match kind {
                Kind::Query => format!(
                    "query `{name}` is `async`. A query answers at once, or returns `Later<T>` \
                     made with `Later::spawn(async move {{ .. }})`."
                ),
                Kind::Prompt => format!("prompt `{name}` is `async`. A prompt answers at once."),
            },
        ));
    }
    match function.sig.receiver() {
        Some(receiver) if receiver.reference.is_some() && receiver.mutability.is_none() => {}
        Some(receiver) if receiver.mutability.is_some() => {
            let reason = match kind {
                Kind::Query => "a query cannot change anything",
                Kind::Prompt => "a prompt only reads",
            };
            return Err(syn::Error::new_spanned(
                receiver,
                format!("{word} `{name}` takes `&mut self`, but {reason}. Take `&self`."),
            ));
        }
        _ => {
            return Err(syn::Error::new(
                name.span(),
                format!("{word} `{name}` must take `&self`, and nothing else of its own"),
            ));
        }
    }
    let options = read_options(kind, &mut function.attrs)?;
    let mut arguments = Vec::new();
    for input in &mut function.sig.inputs {
        if let FnArg::Typed(typed) = input {
            arguments.push(read_argument(kind, &name, typed)?);
        }
    }
    let mut fallible = false;
    let answer = match kind {
        Kind::Query => Some(read_answer(&name, &function.sig.output)?),
        Kind::Prompt => {
            fallible = check_prompt_return(&name, &function.sig.output)?;
            None
        }
    };
    let folder_name = match &options.id {
        Some(id) => {
            if !is_kebab(&id.value()) {
                return Err(syn::Error::new(
                    id.span(),
                    format!(
                        "`{}` is not a name: a {word}'s name is lowercase words joined by \
                         hyphens, such as `{}`",
                        id.value(),
                        id.value().to_kebab_case()
                    ),
                ));
            }
            id.value()
        }
        None => kebab(&name.to_string()),
    };
    let mut flags = Vec::new();
    for (named, flag) in [
        (options.sensitive || document, "sensitive"),
        (options.private, "private"),
        (options.local, "local"),
    ] {
        if named {
            flags.push(flag);
        }
    }
    Ok(Method {
        name,
        folder_name,
        description,
        arguments,
        answer,
        uses: options.uses,
        constants: options.constants,
        flags,
        fallible,
    })
}

#[derive(Default)]
struct Options {
    sensitive: bool,
    private: bool,
    local: bool,
    id: Option<LitStr>,
    uses: Vec<String>,
    /// The `uses` written as `dukui::command::uses` constants.
    constants: Vec<syn::Path>,
}

/// Reads and removes the method's `#[query(..)]` or `#[prompt(..)]`.
fn read_options(kind: Kind, attrs: &mut Vec<Attribute>) -> syn::Result<Options> {
    let mut options = Options::default();
    let mut result = Ok(());
    attrs.retain(|attr| {
        if !attr.path().is_ident(kind.word()) {
            return true;
        }
        if result.is_ok() && !matches!(attr.meta, syn::Meta::Path(_)) {
            result = attr.parse_nested_meta(|meta| read_option(kind, &mut options, &meta));
        }
        false
    });
    result.map(|()| options)
}

fn read_option(
    kind: Kind,
    options: &mut Options,
    meta: &syn::meta::ParseNestedMeta,
) -> syn::Result<()> {
    let path = &meta.path;
    if path.is_ident("id") {
        options.id = Some(meta.value()?.parse()?);
    } else if kind == Kind::Query && path.is_ident("sensitive") {
        options.sensitive = true;
    } else if kind == Kind::Query && path.is_ident("private") {
        options.private = true;
    } else if kind == Kind::Query && path.is_ident("local") {
        options.local = true;
    } else if kind == Kind::Query && path.is_ident("uses") {
        let content;
        syn::parenthesized!(content in meta.input);
        for item in parse_uses(&content)? {
            options.uses.push(item.identifier);
            options.constants.extend(item.constant);
        }
    } else {
        let name = path.get_ident().map_or_default(ToString::to_string);
        return Err(meta.error(match kind {
            Kind::Query => format!(
                "`{name}` is not a query attribute. A query takes `sensitive`, `private`, \
                 `local`, `id = \"..\"` and `uses(..)`."
            ),
            Kind::Prompt => {
                format!("`{name}` is not a prompt attribute. A prompt takes only `id = \"..\"`.")
            }
        }));
    }
    Ok(())
}

/// Reads one parameter and removes its `#[arg(choices = ..)]` and its doc
/// comment, which a parameter cannot have once the block is plain Rust.
fn read_argument(
    kind: Kind,
    method: &syn::Ident,
    typed: &mut syn::PatType,
) -> syn::Result<Argument> {
    let Pat::Ident(pattern) = &*typed.pat else {
        return Err(syn::Error::new_spanned(
            &typed.pat,
            format!(
                "{} `{method}` takes its arguments by name: write `note: NoteId`, not a pattern",
                kind.word()
            ),
        ));
    };
    let name = pattern.ident.clone();
    let mut choices = None;
    let mut result = Ok(());
    let doc = doc_text(&typed.attrs);
    typed.attrs.retain(|attr| {
        if !attr.path().is_ident("arg") {
            return !attr.path().is_ident("doc");
        }
        if result.is_ok() {
            result = attr.parse_nested_meta(|meta| {
                if !meta.path.is_ident("choices") {
                    return Err(meta.error(format!(
                        "`#[arg(..)]` on `{name}` takes only `choices = query`, the query that \
                         lists the values it may take"
                    )));
                }
                choices = Some(meta.value()?.parse::<syn::Ident>()?);
                Ok(())
            });
        }
        false
    });
    result?;
    Ok(Argument { name, ty: (*typed.ty).clone(), choices, doc })
}

/// The last segment of a path type, when it is `name<..>`.
fn generic_arguments<'a>(ty: &'a Type, name: &str) -> Option<Vec<&'a Type>> {
    let Type::Path(path) = ty else { return None };
    let segment = path.path.segments.last()?;
    if segment.ident != name {
        return None;
    }
    let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    arguments
        .args
        .iter()
        .map(|argument| match argument {
            syn::GenericArgument::Type(ty) => Some(ty),
            _ => None,
        })
        .collect()
}

fn is_named(ty: &Type, name: &str) -> bool {
    matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|last| last.ident == name))
}

/// Splits `Result<T, Text>` into `T`, and refuses an error that is not a
/// `Text`.
fn split_result<'a>(
    method: &syn::Ident,
    word: &str,
    ty: &'a Type,
) -> syn::Result<Option<&'a Type>> {
    let Some(parts) = generic_arguments(ty, "Result") else {
        return Ok(None);
    };
    match parts.as_slice() {
        [ok, error] if is_named(error, "Text") => Ok(Some(ok)),
        _ => Err(syn::Error::new_spanned(
            ty,
            format!(
                "{word} `{method}` returns a `Result` whose error is not a `Text`: the client \
                 reads the error, so return `Result<T, Text>`"
            ),
        )),
    }
}

fn read_answer(method: &syn::Ident, output: &ReturnType) -> syn::Result<Answer> {
    let written: Type = match output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, ty) => (**ty).clone(),
    };
    let (handle, later) = match generic_arguments(&written, "Later").as_deref() {
        Some([inner]) => ((*inner).clone(), true),
        Some(_) => {
            return Err(syn::Error::new_spanned(
                &written,
                format!(
                    "query `{method}` returns `Later` of something other than one type: write `Later<T>`"
                ),
            ));
        }
        None => (written.clone(), false),
    };
    let folder =
        split_result(method, "query", &handle)?.map_or_else(|| handle.clone(), Type::clone);
    Ok(Answer { handle, folder, later })
}

/// Whether the prompt returns a `Result`.
fn check_prompt_return(method: &syn::Ident, output: &ReturnType) -> syn::Result<bool> {
    let refused = || {
        syn::Error::new(
            method.span(),
            format!("prompt `{method}` must return `Prompt`, or `Result<Prompt, Text>`"),
        )
    };
    let ReturnType::Type(_, ty) = output else { return Err(refused()) };
    let split = split_result(method, "prompt", ty)?;
    let prompt = split.unwrap_or(ty);
    if is_named(prompt, "Prompt") { Ok(split.is_some()) } else { Err(refused()) }
}

/// The type or pattern of a method's arguments as the handle takes them:
/// none is `()`, one is itself, several a tuple. A document's first is
/// its `DocumentId`.
fn grouped(parts: &[TokenStream]) -> TokenStream {
    match parts {
        [] => quote!(()),
        [one] => quote!(#one),
        many => quote!((#(#many),*)),
    }
}

fn handle(owner: &Type, prefix: &TokenStream, method: &Method, document: bool) -> TokenStream {
    let Some(answer) = &method.answer else { return TokenStream::new() };
    let mut types: Vec<TokenStream> = Vec::new();
    let mut patterns: Vec<TokenStream> = Vec::new();
    let mut calls = Vec::new();
    if document {
        types.push(quote!(::dukui::DocumentId));
        patterns.push(quote!(_));
    }
    for (index, argument) in method.arguments.iter().enumerate() {
        let ty = &argument.ty;
        let local = format_ident!("argument_{index}");
        types.push(quote!(#ty));
        patterns.push(quote!(#local));
        calls.push(local);
    }
    let arguments = grouped(&types);
    let pattern = grouped(&patterns);
    let answered = &answer.handle;
    let function = &method.name;
    let call = quote!(owner.#function(#(#calls),*));
    let ask = if answer.later {
        quote!(.map(|owner| #call))
    } else {
        quote!(.map(|owner| ::dukui::Later::ready(#call)))
    };
    let constant = format_ident!("{}", upper_snake(&method.name.to_string()));
    let name = &method.folder_name;
    let doc = format!("The typed handle of the query `{name}`.");
    quote! {
        #[doc = #doc]
        pub const #constant: ::dukui::Query<#arguments, #answered> = ::dukui::Query::new(
            #name,
            #prefix,
            ::std::any::TypeId::of::<#owner>,
            |owner: &dyn ::std::any::Any, #pattern: #arguments| {
                owner.downcast_ref::<#owner>() #ask
            },
        );
    }
}

/// How a model's or a component's queries and prompts are asked by name,
/// with a client's arguments. A document's are asked so once documents
/// have instances.
fn by_name(kind: Kind, prefix: &TokenStream, methods: &[Method]) -> TokenStream {
    let private = quote!(::dukui::__private);
    let arms = methods.iter().map(|method| {
        let name = &method.folder_name;
        let names: Vec<String> =
            method.arguments.iter().map(|argument| kebab(&argument.name.to_string())).collect();
        let locals: Vec<_> =
            (0..names.len()).map(|index| format_ident!("argument_{index}")).collect();
        let reads =
            method.arguments.iter().zip(&names).zip(&locals).map(|((argument, name), local)| {
                let ty = &argument.ty;
                quote!(let #local: #ty = #private::read_argument(arguments, #name)?;)
            });
        let function = &method.name;
        let call = quote!(owner.#function(#(#locals),*));
        let made = match &method.answer {
            Some(answer) => {
                let later = if answer.later { call } else { quote!(::dukui::Later::ready(#call)) };
                if generic_arguments(&answer.handle, "Result").is_some() {
                    quote!(::core::result::Result::Ok(#private::answer_result(#later)))
                } else {
                    quote!(::core::result::Result::Ok(#private::answer(#later)))
                }
            }
            None if method.fallible => {
                quote!(#call.map_err(|why| why.in_english()))
            }
            None => quote!(::core::result::Result::Ok(#call)),
        };
        quote! {
            #name => (|| {
                #private::only_arguments(arguments, &[#(#names),*])?;
                #(#reads)*
                #made
            })(),
        }
    });
    let (prefix_of, ask, made) = match kind {
        Kind::Query => (quote!(query_prefix), quote!(query_ask), quote!(#private::Answer)),
        Kind::Prompt => (quote!(prompt_prefix), quote!(prompt_build), quote!(::dukui::Prompt)),
    };
    quote! {
        fn #prefix_of() -> &'static str {
            #prefix
        }

        fn #ask(
            owner: &Self,
            name: &str,
            arguments: &#private::Map<::std::string::String, #private::Json>,
        ) -> ::core::option::Option<::core::result::Result<#made, ::std::string::String>> {
            ::core::option::Option::Some(match name {
                #(#arms)*
                _ => return ::core::option::Option::None,
            })
        }
    }
}

/// What the messages of a block's queries or prompts are written from.
struct Words<'a> {
    kind: Kind,
    /// The owner's prefix, as the tokens that give it.
    prefix: &'a TokenStream,
    messages: Option<&'a Messages>,
}

impl Words<'_> {
    /// The message of the method `name` with its English entry. A model's
    /// prefix is not known here, so each message goes in whose ID ends as
    /// the method's does, and the program takes the one of its prefix.
    fn entry(&self, name: &str) -> TokenStream {
        let (kind, prefix) = (self.kind.word(), self.prefix);
        let ending = format!("-{kind}-{name}");
        let written = self.messages.into_iter().flat_map(|messages| messages.ending(&ending));
        let written = written.map(|(id, message)| {
            let english = &message.source;
            quote!((#id, #english))
        });
        quote! { ::dukui::__private::folder::Entry::among(&[#(#written),*], #prefix, #kind, #name) }
    }

    /// Has the compiler watch the files the messages are in.
    fn tracking(&self) -> TokenStream {
        self.messages.map_or_else(TokenStream::new, Messages::tracking)
    }
}

fn schema_impl(
    words: &Words<'_>,
    owner: &Type,
    methods: &[Method],
    document: bool,
    by_name: Option<&TokenStream>,
) -> TokenStream {
    let folder = quote!(::dukui::__private::folder);
    let schemas = methods.iter().map(|method| {
        let name = &method.folder_name;
        let message = words.entry(name);
        let description = &method.description;
        let mut arguments = Vec::new();
        if document {
            arguments.push(argument_schema("document", &quote!(::dukui::DocumentId), None, None));
        }
        for argument in &method.arguments {
            let ty = &argument.ty;
            let choices = argument.choices.as_ref().map(|query| choices_name(owner, query));
            arguments.push(argument_schema(
                &kebab(&argument.name.to_string()),
                &quote!(#ty),
                choices,
                argument.doc.as_deref(),
            ));
        }
        let assertions = method.arguments.iter().map(|argument| {
            let ty = &argument.ty;
            quote!(const _: fn() = || { fn takes_command_arg<T: ::dukui::CommandArg>() {} takes_command_arg::<#ty>(); };)
        });
        match &method.answer {
            Some(answer) => {
                let returns = &answer.folder;
                let uses = &method.uses;
                let flags = &method.flags;
                quote! {{
                    #(#assertions)*
                    #folder::QuerySchema {
                        name: #name.to_owned(),
                        description: #description.to_owned(),
                        args: ::std::vec![#(#arguments),*],
                        returns: <#returns as #folder::FolderType>::folder_type(types),
                        uses: ::std::vec![#(#uses),*],
                        flags: ::std::vec![#(#flags),*],
                        message: #message,
                    }
                }}
            }
            None => quote! {{
                #(#assertions)*
                #folder::PromptSchema {
                    name: #name.to_owned(),
                    description: #description.to_owned(),
                    args: ::std::vec![#(#arguments),*],
                    message: #message,
                }
            }},
        }
    });
    let (tr, function, schema) = match (words.kind, document) {
        (Kind::Query, false) => (quote!(Queries), quote!(query_schemas), quote!(QuerySchema)),
        (Kind::Query, true) => {
            (quote!(DocumentQueries), quote!(query_schemas), quote!(QuerySchema))
        }
        (Kind::Prompt, false) => (quote!(Prompts), quote!(prompt_schemas), quote!(PromptSchema)),
        (Kind::Prompt, true) => {
            (quote!(DocumentPrompts), quote!(prompt_schemas), quote!(PromptSchema))
        }
    };
    let tracking = words.tracking();
    quote! {
        #tracking
        impl ::dukui::__private::#tr for #owner {
            fn #function(types: &mut #folder::Types) -> ::std::vec::Vec<#folder::#schema> {
                ::std::vec![#(#schemas),*]
            }

            #by_name
        }
    }
}

/// The folder name of `query`, one of `owner`'s queries, read from its
/// handle, so the compiler checks the query exists and its `id = ".."` is
/// followed.
pub(crate) fn choices_name(owner: &Type, query: &syn::Ident) -> TokenStream {
    let handle = format_ident!("{}", upper_snake(&query.to_string()), span = query.span());
    quote!(<#owner>::#handle.name().to_owned())
}

fn argument_schema(
    name: &str,
    ty: &TokenStream,
    choices: Option<TokenStream>,
    description: Option<&str>,
) -> TokenStream {
    let folder = quote!(::dukui::__private::folder);
    let optional = |value: Option<TokenStream>| match value {
        Some(value) => quote!(::std::option::Option::Some(#value)),
        None => quote!(::std::option::Option::None),
    };
    let choices = optional(choices);
    let description = optional(description.map(|text| quote!(#text.to_owned())));
    quote! {
        #folder::ArgSchema {
            name: #name.to_owned(),
            ty: <#ty as #folder::FolderType>::folder_type(types),
            choices: #choices,
            description: #description,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, expand};
    use crate::common::Context;
    use quote::quote;

    fn queries(
        attr: proc_macro2::TokenStream,
        item: proc_macro2::TokenStream,
    ) -> Result<String, String> {
        run(Kind::Query, attr, item)
    }

    fn prompts(item: proc_macro2::TokenStream) -> Result<String, String> {
        run(Kind::Prompt, quote!(), item)
    }

    fn run(
        kind: Kind,
        attr: proc_macro2::TokenStream,
        item: proc_macro2::TokenStream,
    ) -> Result<String, String> {
        let ctx = Context::for_tests("", None);
        expand(kind, &ctx, attr, item)
            .map(|tokens| tokens.to_string())
            .map_err(|error| error.to_string())
    }

    fn squash(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn a_query_gets_a_handle_and_a_schema() {
        let out = queries(
            quote!(),
            quote! {
                impl Library {
                    /// Every note.
                    fn notes(&self) -> Vec<NoteSummary> { Vec::new() }

                    /// The text of one note.
                    #[query(sensitive, uses("network.outbound"))]
                    fn text(
                        &self,
                        /// The note to read.
                        note: NoteId,
                        #[arg(choices = recent_notes)] other_note: NoteId,
                    ) -> Result<String, Text> { todo!() }
                }
            },
        )
        .unwrap();
        let out = squash(&out);
        assert!(!out.contains("query(") && !out.contains("arg(choices"), "{out}");
        assert!(out.contains("fntext(&self,note:NoteId,other_note:NoteId,)"), "{out}");
        for expected in [
            "description:::std::option::Option::Some(\"Thenotetoread.\".to_owned())",
            "pubconstNOTES:::dukui::Query<(),Vec<NoteSummary>>",
            "pubconstTEXT:::dukui::Query<(NoteId,NoteId),Result<String,Text>>",
            "<Libraryas::dukui::__private::folder::OwnerPrefix>::PREFIX",
            "impl::dukui::__private::QueriesforLibrary",
            "name:\"other-note\".to_owned()",
            "choices:::std::option::Option::Some(<Library>::RECENT_NOTES.name().to_owned())",
            "returns:<Stringas::dukui::__private::folder::FolderType>",
            "flags:::std::vec![\"sensitive\"]",
            "uses:::std::vec![\"network.outbound\"]",
        ] {
            assert!(out.contains(expected), "{expected} missing from {out}");
        }
    }

    #[test]
    fn a_later_answer_is_the_handles_type_and_the_methods_own_value() {
        let out = squash(
            &queries(
                quote!(),
                quote! {
                    impl Mail {
                        /// A message's body.
                        fn body(&self, message: MessageId) -> Later<Result<String, Text>> { todo!() }
                    }
                },
            )
            .unwrap(),
        );
        assert!(out.contains("Query<MessageId,Result<String,Text>>"), "{out}");
        assert!(out.contains(".map(|owner|owner.body(argument_0))"), "{out}");
        assert!(out.contains("returns:<Stringas"), "{out}");
    }

    #[test]
    fn a_document_block_adds_the_document_and_marks_each_query_sensitive() {
        let out = squash(
            &queries(
                quote!(document),
                quote! {
                    impl Markdown {
                        /// The source.
                        fn source(&self) -> String { todo!() }

                        /// A line.
                        #[query(id = "line-text")]
                        fn line(&self, number: u32) -> String { todo!() }
                    }
                },
            )
            .unwrap(),
        );
        for expected in [
            "pubconstSOURCE:::dukui::Query<::dukui::DocumentId,String>",
            "pubconstLINE:::dukui::Query<(::dukui::DocumentId,u32),String>",
            "\"markdown\"",
            "impl::dukui::__private::DocumentQueriesforMarkdown",
            "name:\"document\".to_owned()",
            "\"line-text\"",
            "flags:::std::vec![\"sensitive\"]",
        ] {
            assert!(out.contains(expected), "{expected} missing from {out}");
        }
        assert!(!out.contains("OwnerPrefix"), "{out}");
    }

    #[test]
    fn a_document_block_may_name_its_prefix() {
        let out = queries(
            quote!(document, prefix = "md"),
            quote! { impl Markdown { /// The source.
            fn source(&self) -> String { todo!() } } },
        )
        .unwrap();
        assert!(out.contains("\"md\""), "{out}");
    }

    #[test]
    fn a_prompt_gets_a_schema_and_no_handle() {
        let out = squash(
            &prompts(quote! {
                impl Library {
                    /// Asks for a summary.
                    fn summarize_note(&self, note: NoteId) -> Prompt { Prompt::new() }
                }
            })
            .unwrap(),
        );
        assert!(out.contains("impl::dukui::__private::PromptsforLibrary"), "{out}");
        assert!(out.contains("name:\"summarize-note\".to_owned()"), "{out}");
        assert!(!out.contains("pubconst"), "{out}");
    }

    #[test]
    fn an_owner_is_asked_by_name_and_a_document_type_is_not() {
        let block = quote! {
            impl Library {
                /// One note's text.
                fn note_text(&self, note: NoteId) -> Result<String, Text> { todo!() }
            }
        };
        let out = squash(&queries(quote!(), block.clone()).unwrap());
        for expected in [
            "fnquery_ask(",
            "\"note-text\"=>",
            "only_arguments(arguments,&[\"note\"])?",
            "letargument_0:NoteId=::dukui::__private::read_argument(arguments,\"note\")?;",
            "answer_result(::dukui::Later::ready(owner.note_text(argument_0)))",
        ] {
            assert!(out.contains(expected), "{expected} missing from {out}");
        }
        let prompt = quote! {
            impl Library {
                /// Asks for a summary.
                fn summary(&self) -> Result<Prompt, Text> { todo!() }
            }
        };
        let out = squash(&prompts(prompt).unwrap());
        assert!(out.contains("fnprompt_build(") && out.contains("why.in_english()"), "{out}");
        let out = squash(&queries(quote!(document), block).unwrap());
        assert!(!out.contains("query_ask"), "{out}");
    }

    fn query_error(method: &proc_macro2::TokenStream) -> String {
        queries(quote!(), quote!(impl Library { #method })).unwrap_err()
    }

    #[test]
    fn a_query_without_a_doc_comment_is_refused() {
        assert_eq!(
            query_error(&quote!(
                fn notes(&self) -> u32 {
                    0
                }
            )),
            "query `notes` has no doc comment. It is what a client reads as the query's \
             description: say what it returns."
        );
    }

    #[test]
    fn a_prompt_without_a_doc_comment_is_refused() {
        assert_eq!(
            prompts(quote!(impl Library { fn plan(&self) -> Prompt { todo!() } })).unwrap_err(),
            "prompt `plan` has no doc comment. It is the prompt's description for developers: \
             say what it asks for."
        );
    }

    #[test]
    fn a_query_that_changes_things_is_refused() {
        assert_eq!(
            query_error(&quote!(
                /// Pins.
                fn pin(&mut self) {}
            )),
            "query `pin` takes `&mut self`, but a query cannot change anything. Take `&self`."
        );
        assert_eq!(
            query_error(&quote!(
                /// Pins.
                fn pin() {}
            )),
            "query `pin` must take `&self`, and nothing else of its own"
        );
    }

    #[test]
    fn an_async_query_is_pointed_to_later() {
        assert_eq!(
            query_error(&quote!(
                /// Body.
                async fn body(&self) -> u32 {
                    0
                }
            )),
            "query `body` is `async`. A query answers at once, or returns `Later<T>` made with \
             `Later::spawn(async move { .. })`."
        );
    }

    #[test]
    fn an_error_a_client_cannot_read_is_refused() {
        assert_eq!(
            query_error(&quote!(
                /// Text.
                fn text(&self) -> Result<String, StoreError> {
                    todo!()
                }
            )),
            "query `text` returns a `Result` whose error is not a `Text`: the client reads the \
             error, so return `Result<T, Text>`"
        );
    }

    #[test]
    fn a_prompt_must_return_a_prompt() {
        assert_eq!(
            prompts(quote!(impl Library { /// Plan.
                fn plan(&self) -> String { todo!() } }))
            .unwrap_err(),
            "prompt `plan` must return `Prompt`, or `Result<Prompt, Text>`"
        );
        assert!(
            prompts(quote!(impl Library { /// Plan.
                fn plan(&self) -> Result<Prompt, Text> { todo!() } }))
            .is_ok()
        );
    }

    #[test]
    fn an_unknown_attribute_or_use_is_refused() {
        assert_eq!(
            query_error(&quote!(
                /// Notes.
                #[query(hidden)]
                fn notes(&self) {}
            )),
            "`hidden` is not a query attribute. A query takes `sensitive`, `private`, `local`, \
             `id = \"..\"` and `uses(..)`."
        );
        assert_eq!(
            prompts(quote!(impl Library { /// Plan.
                #[prompt(sensitive)]
                fn plan(&self) -> Prompt { todo!() } }))
            .unwrap_err(),
            "`sensitive` is not a prompt attribute. A prompt takes only `id = \"..\"`."
        );
        assert!(
            query_error(&quote!(
                /// Notes.
                #[query(uses("teleport"))]
                fn notes(&self) {}
            ))
            .starts_with("`teleport` is not an app permission `uses` can name.")
        );
        assert_eq!(
            query_error(&quote!(
                /// Notes.
                fn notes(&self, #[arg(sort = by)] order: u32) {}
            )),
            "`#[arg(..)]` on `order` takes only `choices = query`, the query that lists the values \
             it may take"
        );
    }

    #[test]
    fn a_name_must_be_kebab_case_and_unique() {
        assert_eq!(
            query_error(&quote!(
                /// Notes.
                #[query(id = "All_Notes")]
                fn notes(&self) {}
            )),
            "`All_Notes` is not a name: a query's name is lowercase words joined by hyphens, \
             such as `all-notes`"
        );
        assert_eq!(
            query_error(&quote!(
                /// A.
                fn all_notes(&self) {}
                /// B.
                #[query(id = "all-notes")]
                fn every_note(&self) {}
            )),
            "`all_notes` and `every_note` are both the query `all-notes`: name one with \
             `#[query(id = \"..\")]`"
        );
    }

    #[test]
    fn a_block_holds_only_methods_and_a_prefix_only_with_document() {
        assert!(
            query_error(&quote!(
                const LIMIT: u32 = 3;
            ))
            .starts_with("a `#[queries]` block holds only queries, which are methods")
        );
        assert!(
            queries(quote!(prefix = "md"), quote!(impl Markdown {}))
                .unwrap_err()
                .starts_with("`prefix` belongs to a document type's block")
        );
        assert_eq!(
            queries(quote!(sorted), quote!(impl Markdown {})).unwrap_err(),
            "`#[queries]` takes `document`, for a document type's block, and with it \
             `prefix = \"..\"`"
        );
        assert_eq!(
            queries(quote!(), quote!(impl Named for Markdown {})).unwrap_err(),
            "`#[queries]` goes on an `impl` block of a type, not on a trait's"
        );
    }

    #[test]
    fn a_document_prefix_dukui_keeps_is_refused() {
        let error =
            queries(quote!(document, prefix = "media"), quote!(impl Markdown {})).unwrap_err();
        assert!(error.starts_with("`media` is a command group DukUI keeps for itself"), "{error}");
    }

    #[test]
    fn generic_queries_are_refused() {
        let error = queries(
            quote!(),
            quote!(
                impl<T> Library<T> {
                    /// Notes.
                    fn notes(&self) -> Vec<String> {
                        Vec::new()
                    }
                }
            ),
        )
        .unwrap_err();
        assert!(
            error.starts_with("a `#[queries]` block cannot have generic parameters"),
            "{error}"
        );
        let error = query_error(&quote!(
            /// Notes.
            fn notes<T>(&self) -> Vec<String> {
                Vec::new()
            }
        ));
        assert!(error.starts_with("query `notes` cannot have generic parameters"), "{error}");
    }

    #[test]
    fn uses_takes_the_constants_and_names_them_for_the_compiler() {
        let out = queries(
            quote!(),
            quote!(impl Library { /// Notes.
                #[query(uses(uses::NETWORK_LOCAL))]
                fn notes(&self) -> Vec<String> { Vec::new() } }),
        )
        .unwrap();
        let out = out.replace(' ', "");
        assert!(out.contains("let_:&str=uses::NETWORK_LOCAL;"), "{out}");
        assert!(out.contains("uses:::std::vec![\"network.local\"]"), "{out}");
    }
}
