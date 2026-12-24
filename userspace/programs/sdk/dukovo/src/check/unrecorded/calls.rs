// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each function of a Rust file calls itself. What a closure or an
//! `async` block calls is left out, as it runs later and mostly elsewhere,
//! in a task or a thread, unless the closure is given to a method that is
//! known to run it at once.
//!
//! The file is read by its tokens, those in the brackets of a macro too, and
//! no type is known. So what is found is surely called, and more may be.

use proc_macro2::{Delimiter, Group, Spacing, TokenStream, TokenTree};

use super::super::allowed::is_in_a_type;

/// The methods of iterators, options and results that run a closure at once.
const RUN_AT_ONCE: [&str; 13] = [
    "and_then",
    "filter",
    "filter_map",
    "flat_map",
    "for_each",
    "get_or_insert_with",
    "map",
    "map_or",
    "map_or_else",
    "or_else",
    "or_insert_with",
    "then",
    "unwrap_or_else",
];

/// What gives its work to a task, as every name does that begins with
/// `spawn`.
const RUN_APART: [&str; 2] = ["run_apart", "stream"];

/// The words that a closure may follow. After another it is a sign between
/// two values.
const BEFORE_A_CLOSURE: [&str; 9] =
    ["async", "break", "else", "if", "in", "match", "move", "return", "while"];

/// What is called in a function, by the path the code writes. A method of
/// `self` is `Self::name`; one of another value is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Call {
    pub(super) path: Vec<String>,
    /// Its line and its column, both from 1.
    pub(super) line: usize,
    pub(super) column: usize,
}

/// A function with a body that is not `async`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Function {
    pub(super) name: String,
    /// The type or the trait that it is of.
    pub(super) of: Option<String>,
    /// The trait whose `impl` it is in.
    pub(super) by: Option<String>,
    /// One of its arguments is DukUI's `Cx` or `ModelCx`.
    pub(super) takes_cx: bool,
    pub(super) calls: Vec<Call>,
}

/// A Rust file, without its tests and previews.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Code {
    pub(super) functions: Vec<Function>,
    /// The names that a `use` gives, each with the path it is of.
    pub(super) uses: Vec<(String, Vec<String>)>,
    /// The paths of which a `use` takes everything.
    pub(super) globs: Vec<Vec<String>>,
    /// The modules in files of their own that only tests have.
    pub(super) tests: Vec<String>,
}

/// What becomes of the closures in some code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closures {
    /// They run at once, but for those in further brackets.
    Run,
    /// They run later, but for those that a method below runs at once.
    Wait,
    /// All of them run elsewhere, whatever they are given to: the code is
    /// given to a task or a thread, and may be a future or a stream.
    Leave,
}

impl Closures {
    /// What becomes of those that `name` is given in code of this.
    fn given_to(self, name: &str) -> Closures {
        if self == Closures::Leave || name.starts_with("spawn") || RUN_APART.contains(&name) {
            Closures::Leave
        } else if RUN_AT_ONCE.contains(&name) {
            Closures::Run
        } else {
            Closures::Wait
        }
    }

    /// What becomes of those in brackets that no name is before.
    fn in_brackets(self) -> Closures {
        if self == Closures::Leave { self } else { Closures::Wait }
    }
}

/// A part of the file that is still to be read. The parts are kept in a list
/// and not in calls, so that no depth of brackets takes all of the stack.
enum Part {
    /// Items: those of a module, or of an `impl` or a trait.
    Items { tokens: TokenStream, of: Option<String>, by: Option<String> },
    /// Something of the body of the function `function`, by its place.
    Body { tokens: TokenStream, function: usize, closures: Closures },
    /// What a `use` has after `path`.
    Use { tokens: Vec<TokenTree>, path: Vec<String> },
}

/// Reads `text`, a file of Rust. One that is no Rust has nothing: the build
/// says so.
pub(super) fn read(text: &str) -> Code {
    let mut reader = Reader::default();
    let tokens = text.parse().unwrap_or_default();
    reader.pending.push(Part::Items { tokens, of: None, by: None });
    while let Some(part) = reader.pending.pop() {
        match part {
            Part::Items { tokens, of, by } => reader.items(&listed(tokens), &of, &by),
            Part::Body { tokens, function, closures } => {
                reader.body(&listed(tokens), function, closures);
            }
            Part::Use { tokens, path } => reader.uses(&tokens, &path),
        }
    }
    // The reader keeps each text for the lines of its tokens.
    proc_macro2::extra::invalidate_current_thread_spans();
    reader.code
}

fn listed(tokens: TokenStream) -> Vec<TokenTree> {
    tokens.into_iter().collect()
}

fn is_sign(token: Option<&TokenTree>, sign: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == sign)
}

/// Whether the signs `first` and `second` are at `at`, with nothing between.
fn are_signs(tokens: &[TokenTree], at: usize, [first, second]: [char; 2]) -> bool {
    matches!(tokens.get(at), Some(TokenTree::Punct(punct))
        if punct.as_char() == first && punct.spacing() == Spacing::Joint)
        && is_sign(tokens.get(at + 1), second)
}

fn is_word(token: Option<&TokenTree>, word: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if ident == word)
}

fn word(token: Option<&TokenTree>) -> Option<String> {
    match token {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    }
}

fn group(token: Option<&TokenTree>, delimiter: Delimiter) -> Option<&Group> {
    match token {
        Some(TokenTree::Group(group)) if group.delimiter() == delimiter => Some(group),
        _ => None,
    }
}

/// The place after the `<..>` that begins at `at`, or `at` if none does.
fn after_generics(tokens: &[TokenTree], at: usize) -> usize {
    let mut depth = 0_usize;
    let mut next = at;
    while let Some(token) = tokens.get(next) {
        if are_signs(tokens, next, ['-', '>']) {
            next += 1;
        } else if is_sign(Some(token), '<') {
            depth += 1;
        } else if is_sign(Some(token), '>') {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 {
            return if next == at { at } else { next + 1 };
        }
        next += 1;
    }
    next
}

/// The path that begins at `at`, without what is in `<..>`, and the place
/// after it.
fn path(tokens: &[TokenTree], at: usize) -> (Vec<String>, usize) {
    let mut path: Vec<String> = word(tokens.get(at)).into_iter().collect();
    let mut next = at + 1;
    while are_signs(tokens, next, [':', ':']) {
        if let Some(part) = word(tokens.get(next + 2)) {
            path.push(part);
            next += 3;
        } else if is_sign(tokens.get(next + 2), '<') {
            next = after_generics(tokens, next + 2);
        } else {
            break;
        }
    }
    (path, next)
}

/// The place of the braces that are the body of the item at `at`, if it has
/// one before its end.
fn body(tokens: &[TokenTree], at: usize) -> Option<(usize, &Group)> {
    for (place, token) in tokens.iter().enumerate().skip(at) {
        if is_sign(Some(token), ';') {
            return None;
        }
        if let Some(group) = group(Some(token), Delimiter::Brace)
            && !is_in_a_type(tokens.get(place + 1))
        {
            return Some((place, group));
        }
    }
    None
}

/// The trait and the type of an `impl` whose words before its body are
/// `head`, each by its last name.
fn head(head: &[TokenTree]) -> (Option<String>, Option<String>) {
    let (mut by, mut of) = (None, None);
    let mut at = after_generics(head, 0);
    while let Some(token) = head.get(at) {
        match token {
            TokenTree::Ident(word) if word == "where" => break,
            TokenTree::Ident(word) if word == "for" => by = of.take(),
            TokenTree::Ident(word) => of = Some(word.to_string()),
            TokenTree::Punct(sign) if sign.as_char() == '<' => {
                at = after_generics(head, at);
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    (by, of)
}

/// Whether what the attribute with `tokens` between its brackets stands on is
/// a test or a preview, or is there for tests alone.
fn is_for_tests(tokens: TokenStream) -> bool {
    let tokens = listed(tokens);
    let (name, next) = path(&tokens, 0);
    match name.last().map(String::as_str) {
        Some("test" | "preview") => true,
        Some("cfg") => {
            let mut pending: Vec<_> = tokens.into_iter().skip(next).collect();
            while let Some(token) = pending.pop() {
                match token {
                    TokenTree::Ident(word) if word == "test" => return true,
                    TokenTree::Group(group) => {
                        let mut inside = listed(group.stream());
                        while let Some(at) = inside.iter().position(|t| is_word(Some(t), "not")) {
                            inside.drain(at..inside.len().min(at + 2));
                        }
                        pending.extend(inside);
                    }
                    _ => {}
                }
            }
            false
        }
        _ => false,
    }
}

/// Whether the `|` at `at` stands between two values, or two patterns, and
/// begins no closure.
fn is_between(tokens: &[TokenTree], at: usize) -> bool {
    match at.checked_sub(1).map(|before| &tokens[before]) {
        None => false,
        Some(TokenTree::Ident(word)) => !BEFORE_A_CLOSURE.iter().any(|before| word == before),
        Some(TokenTree::Punct(sign)) => match sign.as_char() {
            '?' => true,
            '>' => at < 2 || !are_signs(tokens, at - 2, ['=', '>']),
            _ => false,
        },
        Some(TokenTree::Literal(_) | TokenTree::Group(_)) => true,
    }
}

/// The place after the arguments of the closure that begins at `at`.
fn after_arguments(tokens: &[TokenTree], at: usize) -> usize {
    let rest = tokens.iter().skip(at + 1);
    rest.take_while(|token| !is_sign(Some(token), '|')).count() + at + 2
}

/// The place after what a closure does, which begins at `at`.
fn after_closure(tokens: &[TokenTree], at: usize) -> usize {
    if are_signs(tokens, at, ['-', '>']) {
        // One that says what it gives has braces.
        return body(tokens, at).map_or(tokens.len(), |(place, _)| place + 1);
    }
    let mut next = at;
    while let Some(token) = tokens.get(next) {
        if is_sign(Some(token), ',') || is_sign(Some(token), ';') {
            break;
        }
        let is_path = are_signs(tokens, next, [':', ':']) && is_sign(tokens.get(next + 2), '<');
        next = if is_path { after_generics(tokens, next + 2) } else { next + 1 };
    }
    next
}

#[derive(Default)]
struct Reader {
    code: Code,
    pending: Vec<Part>,
}

impl Reader {
    /// Reads `tokens`, items of `of`, in the `impl` of the trait `by`.
    fn items(&mut self, tokens: &[TokenTree], of: &Option<String>, by: &Option<String>) {
        let mut at = 0;
        // An attribute of the item says that it is for tests.
        let mut for_tests = false;
        while let Some(token) = tokens.get(at) {
            let name = word(Some(token)).unwrap_or_default();
            let end = |place: Option<(usize, &Group)>| place.map_or(at + 1, |(place, _)| place + 1);
            at = match name.as_str() {
                "mod" if is_sign(tokens.get(at + 2), ';') => {
                    if for_tests {
                        self.code.tests.extend(word(tokens.get(at + 1)));
                    }
                    at + 2
                }
                "mod" | "impl" | "trait" => {
                    let body = body(tokens, at);
                    if let Some((place, body)) = body.filter(|_| !for_tests) {
                        let (by, of) = match name.as_str() {
                            "impl" => head(&tokens[at + 1..place]),
                            "trait" => (None, word(tokens.get(at + 1))),
                            _ => (None, None),
                        };
                        self.pending.push(Part::Items { tokens: body.stream(), of, by });
                    }
                    for_tests = false;
                    end(body)
                }
                "fn" => {
                    let after = self.function(tokens, at, (of, by), for_tests);
                    for_tests = false;
                    after
                }
                "use" => self.take_use(tokens, at),
                _ => {
                    if is_sign(Some(token), '#') {
                        let is_inner = is_sign(tokens.get(at + 1), '!');
                        let place = at + 1 + usize::from(is_inner);
                        if let Some(group) = group(tokens.get(place), Delimiter::Bracket) {
                            let is_for_tests = is_for_tests(group.stream());
                            if is_for_tests && is_inner {
                                return;
                            }
                            for_tests |= is_for_tests;
                            at = place + 1;
                            continue;
                        }
                    }
                    let braces = group(Some(token), Delimiter::Brace);
                    if braces.is_some() || is_sign(Some(token), ';') {
                        for_tests = false;
                    }
                    at + 1
                }
            };
        }
    }

    /// Reads the function whose `fn` is at `at`, unless it is `passed`, and
    /// gives the place after it.
    fn function(
        &mut self,
        tokens: &[TokenTree],
        at: usize,
        (of, by): (&Option<String>, &Option<String>),
        passed: bool,
    ) -> usize {
        // The type of a function has no name.
        let Some(name) = word(tokens.get(at + 1)) else { return at + 1 };
        let given = after_generics(tokens, at + 2);
        let Some(arguments) = group(tokens.get(given), Delimiter::Parenthesis) else {
            return given;
        };
        let Some((place, body)) = body(tokens, given) else { return given + 1 };
        let is_before = |token: &&TokenTree| match token {
            TokenTree::Ident(word) => word != "pub",
            TokenTree::Literal(_) => true,
            TokenTree::Punct(_) | TokenTree::Group(_) => false,
        };
        let mut before = tokens[..at].iter().rev().take_while(is_before);
        if passed || before.any(|token| is_word(Some(token), "async")) {
            return place + 1;
        }
        let takes_cx = arguments
            .stream()
            .into_iter()
            .any(|token| is_word(Some(&token), "Cx") || is_word(Some(&token), "ModelCx"));
        let function = self.code.functions.len();
        let (of, by) = (of.clone(), by.clone());
        self.code.functions.push(Function { name, of, by, takes_cx, calls: Vec::new() });
        let tokens = body.stream();
        self.pending.push(Part::Body { tokens, function, closures: Closures::Wait });
        place + 1
    }

    /// Reads `tokens`, a part of what `function` does.
    fn body(&mut self, tokens: &[TokenTree], function: usize, closures: Closures) {
        let mut at = 0;
        while let Some(token) = tokens.get(at) {
            at = match token {
                TokenTree::Group(group) => {
                    let (tokens, closures) = (group.stream(), closures.in_brackets());
                    self.pending.push(Part::Body { tokens, function, closures });
                    at + 1
                }
                TokenTree::Punct(sign) if sign.as_char() == '|' => {
                    if is_between(tokens, at) {
                        at + 1 + usize::from(are_signs(tokens, at, ['|', '|']))
                    } else if closures == Closures::Run {
                        after_arguments(tokens, at)
                    } else {
                        after_closure(tokens, after_arguments(tokens, at))
                    }
                }
                TokenTree::Ident(word) if word == "async" => {
                    let block = at + 1 + usize::from(is_word(tokens.get(at + 1), "move"));
                    let is_block = group(tokens.get(block), Delimiter::Brace).is_some();
                    if is_block { block + 1 } else { at + 1 }
                }
                TokenTree::Ident(word) if word == "fn" => {
                    self.function(tokens, at, (&None, &None), false)
                }
                TokenTree::Ident(word) if word == "use" => self.take_use(tokens, at),
                TokenTree::Ident(_) => self.name(tokens, at, function, closures),
                TokenTree::Punct(_) | TokenTree::Literal(_) => at + 1,
            };
        }
    }

    /// Reads the name at `at`, which `function` may call, and gives the place
    /// after it and what it is given.
    fn name(
        &mut self,
        tokens: &[TokenTree],
        at: usize,
        function: usize,
        closures: Closures,
    ) -> usize {
        let (mut path, mut next) = path(tokens, at);
        let given = group(tokens.get(next), Delimiter::Parenthesis);
        if let (Some(given), Some(name)) = (given, path.last()) {
            let (tokens, closures) = (given.stream(), closures.given_to(name));
            self.pending.push(Part::Body { tokens, function, closures });
            next += 1;
        }
        let is_after = |back: usize, sign| at >= back && is_sign(tokens.get(at - back), sign);
        // Two dots are a range, or the rest of a value.
        let is_called = if is_after(1, '.') && !is_after(2, '.') {
            path.insert(0, "Self".into());
            let is_own = at >= 2 && is_word(tokens.get(at - 2), "self") && !is_after(3, '.');
            given.is_some() && is_own
        } else {
            // A function given by its name runs as a closure does.
            let is_all = (at == 0 || is_after(1, ','))
                && tokens.get(next).is_none_or(|token| is_sign(Some(token), ','));
            given.is_some() || closures == Closures::Run && is_all
        };
        if is_called {
            let start = tokens[at].span().start();
            let call = Call { path, line: start.line, column: start.column + 1 };
            self.code.functions[function].calls.push(call);
        }
        next
    }

    /// Takes the `use` at `at`, and gives the place after it.
    fn take_use(&mut self, tokens: &[TokenTree], at: usize) -> usize {
        let rest = &tokens[at + 1..];
        // A type says so which lifetimes it has.
        if is_sign(rest.first(), '<') {
            return at + 1;
        }
        let end = rest.iter().position(|token| is_sign(Some(token), ';')).unwrap_or(rest.len());
        self.pending.push(Part::Use { tokens: rest[..end].to_vec(), path: Vec::new() });
        at + 1 + end
    }

    /// Reads `tokens`, what a `use` has after `path`.
    fn uses(&mut self, tokens: &[TokenTree], path: &[String]) {
        for branch in tokens.split(|token| is_sign(Some(token), ',')) {
            let mut path = path.to_vec();
            let mut name = None;
            for (at, token) in branch.iter().enumerate() {
                match token {
                    TokenTree::Ident(word) if word == "as" => {
                        name = self::word(branch.get(at + 1));
                        break;
                    }
                    // `time::{self}` is `time`.
                    TokenTree::Ident(word) if word == "self" && !path.is_empty() => {}
                    TokenTree::Ident(word) => path.push(word.to_string()),
                    TokenTree::Group(group) => {
                        let path = std::mem::take(&mut path);
                        self.pending.push(Part::Use { tokens: listed(group.stream()), path });
                    }
                    TokenTree::Punct(sign) if sign.as_char() == '*' => {
                        self.code.globs.push(std::mem::take(&mut path));
                    }
                    TokenTree::Punct(_) | TokenTree::Literal(_) => {}
                }
            }
            if let Some(name) = name.or_else(|| path.last().cloned()).filter(|_| !path.is_empty()) {
                self.code.uses.push((name, path));
            }
        }
    }
}
