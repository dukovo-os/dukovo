// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The code of each place on a page, and the search among them.
//!
//! A place is a call of `shown` or `beside` in a file of `pages/`: a
//! caption, and what stands over it. Those files are built into the program,
//! so the code that a place shows is the code that made it. [`read`] finds
//! the places in the text of a file, and [`place`] the one whose call a page
//! has just made, by its line. When a place shows the code of another, look
//! there.
//!
//! With the code of a place come the functions of its file that it calls and
//! the `let`s of its function that it names, so that it can be read alone.

use std::collections::BTreeSet;
use std::ops::Range;
use std::panic::Location;
use std::sync::LazyLock;

use dukui::prelude::*;
use dukui::rich::RichText;

use crate::window::PageName;

/// The files of the pages.
const FILES: [(PageName, &str, &str); 20] = [
    (PageName::Welcome, "welcome.rs", include_str!("pages/welcome.rs")),
    (PageName::Buttons, "buttons.rs", include_str!("pages/buttons.rs")),
    (PageName::Text, "text.rs", include_str!("pages/text.rs")),
    (PageName::Fields, "fields.rs", include_str!("pages/fields.rs")),
    (PageName::Code, "source.rs", include_str!("pages/source.rs")),
    (PageName::Code, "versions.rs", include_str!("pages/versions.rs")),
    (PageName::Code, "merging.rs", include_str!("pages/merging.rs")),
    (PageName::Reading, "reading.rs", include_str!("pages/reading.rs")),
    (PageName::Choices, "choices.rs", include_str!("pages/choices.rs")),
    (PageName::Sliders, "sliders.rs", include_str!("pages/sliders.rs")),
    (PageName::Display, "display.rs", include_str!("pages/display.rs")),
    (PageName::Numbers, "numbers.rs", include_str!("pages/numbers.rs")),
    (PageName::Charts, "charts.rs", include_str!("pages/charts.rs")),
    (PageName::Lists, "lists.rs", include_str!("pages/lists.rs")),
    (PageName::Files, "files.rs", include_str!("pages/files.rs")),
    (PageName::Containers, "containers.rs", include_str!("pages/containers.rs")),
    (PageName::Bars, "bars.rs", include_str!("pages/bars.rs")),
    (PageName::Drawing, "drawing.rs", include_str!("pages/drawing.rs")),
    (PageName::Games, "games.rs", include_str!("pages/games.rs")),
    (PageName::Work, "work.rs", include_str!("pages/work.rs")),
];

/// The English words of the captions, for the search among pages that are not
/// shown. A translation takes their place where there is one.
const ENGLISH: &str = include_str!("../i18n/en-US/main.ftl");

/// What other kits call some of the controls, by what makes each here: a
/// person who comes from one of them looks for these words. They are names in
/// code more than words of a language, as `range_slider` is.
const ALSO_CALLED: [(&str, &str); 33] = [
    ("address_bar", "location bar path"),
    ("avatar", "profile picture"),
    ("badge", "chip pill counter"),
    ("breadcrumb", "path bar"),
    ("calendar", "date picker datepicker"),
    ("canvas", "custom drawing"),
    ("chart", "graph plot diagram"),
    ("color_well", "color picker"),
    ("combo", "dropdown drop-down select picker combobox"),
    ("combo_field", "autocomplete autosuggest combobox dropdown drop-down"),
    ("command_bar", "toolbar app bar"),
    ("date_field", "date picker datepicker"),
    ("date_range_field", "date picker datepicker"),
    ("dialog", "modal alert message box prompt"),
    ("disclosure", "accordion expander collapse"),
    ("divider", "separator line hr"),
    ("file_field", "file picker upload"),
    ("folder_field", "folder picker"),
    ("font_field", "font picker"),
    ("info_bar", "banner alert notification"),
    ("nav_pane", "sidebar navigation drawer"),
    ("number_field", "spin box spinbox numeric"),
    ("pager", "carousel gallery"),
    ("placeholder_while", "skeleton shimmer"),
    ("popover_button", "flyout dropdown"),
    ("ring", "spinner loading activity indicator throbber"),
    ("segmented", "button group"),
    ("status_page", "empty state"),
    ("stepper", "spin box spinbox"),
    ("switch", "toggle"),
    ("table", "data grid datagrid"),
    ("time_field", "time picker"),
    ("token_field", "tags input chips"),
];

/// Every place of every page, in the pages' order.
pub static PLACES: LazyLock<Vec<Place>> =
    LazyLock::new(|| FILES.iter().flat_map(|(page, _, source)| read(*page, source)).collect());

/// A caption, and what stands over it.
#[derive(Debug)]
pub struct Place {
    pub page: PageName,
    /// The line its call begins in, from 1.
    line: u32,
    /// The message of its caption, which no other place has.
    pub caption: &'static str,
    /// What the call is given to show, and what of the file that needs.
    pub code: String,
    /// What the code calls, in small letters, each before a space.
    calls: String,
}

impl Place {
    /// Its caption in words.
    pub fn words(&self) -> Text {
        let entry = ENGLISH.lines().find(|line| {
            line.strip_prefix(self.caption).is_some_and(|rest| rest.starts_with(" = "))
        });
        Text::message_in(self.caption, entry.unwrap_or_default())
    }

    /// Whether its code calls the function or the macro `name`.
    #[cfg(test)]
    pub fn uses(&self, name: &str) -> bool {
        self.calls.split(' ').any(|call| call == name)
    }

    /// Whether each word of `query` is in its caption, in its page's name, in
    /// the name of something it calls or in what other kits call that.
    fn has(&self, query: &str) -> bool {
        let shown = [self.words(), self.page.title()];
        let shown = shown.map(|text| format::in_words(&text).to_lowercase());
        let called = |name: &str| self.calls.split(' ').any(|call| call == name);
        let elsewhere = ALSO_CALLED.iter().filter(|(name, _)| called(name));
        let elsewhere: Vec<_> = elsewhere.map(|(_, words)| *words).collect();
        let is_in = |word: &str| {
            self.calls.contains(word)
                || elsewhere.iter().any(|words| words.contains(word))
                || shown.iter().any(|words| words.contains(word))
        };
        query.split_whitespace().all(|word| is_in(&word.to_lowercase()))
    }
}

/// What the person looks for in the gallery, and whose code is open.
#[derive(Default)]
pub struct Looked {
    pub query: String,
    open: BTreeSet<String>,
}

#[derive(Commands)]
#[commands(model = Looked, prefix = "look")]
pub enum LookCommand {
    /// Shows only what these words are in.
    #[command(view)]
    For(String),
    /// Shows or hides the code of a place, named by its caption's message.
    #[command(view)]
    Code {
        place: String,
        #[value]
        open: bool,
    },
}

impl Model for Looked {
    type Command = LookCommand;

    fn run(&mut self, command: LookCommand, _cx: &mut ModelCx<Looked>) {
        match command {
            LookCommand::For(query) => self.query = query,
            LookCommand::Code { place, open: true } => _ = self.open.insert(place),
            LookCommand::Code { place, open: false } => _ = self.open.remove(&place),
        }
    }
}

/// The pages that have a place with `query`, and all of them for none.
pub fn pages(query: &str) -> Vec<PageName> {
    let mut pages = PageName::ALL.to_vec();
    if !query.trim().is_empty() {
        let found = |page: &PageName| PLACES.iter().any(|at| at.page == *page && at.has(query));
        pages.retain(found);
    }
    pages
}

/// What is on `page`, by its captions.
pub fn on(page: PageName) -> Text {
    let on_it = PLACES.iter().filter(|place| place.page == page);
    format::list(on_it.map(|place| format::in_words(&place.words())))
}

/// `widget` over its caption, with a link that opens the code of the call
/// `at`. None while the person looks for something else.
pub fn place<C: Commands + Uses<LookCommand>>(
    at: &Location<'_>,
    caption: Text,
    widget: Element<C>,
) -> Option<Element<C>> {
    let looked = Shared::<Looked>::of_app();
    let looked = looked.get();
    let Some(place) = made_by(at) else {
        return Some(col![widget, text(caption).caption()].spacing(Space::Label));
    };
    if !place.has(&looked.query) {
        return None;
    }
    let open = looked.open.contains(place.caption);
    let words = if open { t!("code-hide") } else { t!("code-show") };
    let link = link(LookCommand::Code { place: place.caption.to_owned(), open: !open })
        .words(words)
        .into_element()
        .accessible_name(if open {
            t!("code-hide-of", place = caption.clone())
        } else {
            t!("code-show-of", place = caption.clone())
        })
        .shrink_priority(1);
    let code = open.then(|| {
        let code = RichText::builder().code("rust", place.code.as_str()).build();
        rich_text(&code).accessible_name(t!("code-of", place = caption.clone()))
    });
    // A long caption gets more lines, and the link stays beside it whole.
    Some(col![widget, row![text(caption).caption(), link], code].spacing(Space::Label))
}

/// The place whose call is `at`.
fn made_by(at: &Location<'_>) -> Option<&'static Place> {
    let file = at.file().rsplit(['/', '\\']).next()?;
    let (page, ..) = FILES.iter().find(|(_, name, _)| *name == file)?;
    PLACES.iter().find(|place| place.page == *page && place.line == at.line())
}

/// The places in the file of `page`, whose text is `source`.
fn read(page: PageName, source: &'static str) -> Vec<Place> {
    let words = words(source);
    let functions = functions(source, &words);
    let mut places = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let is_call = matches!(&source[word.clone()], "shown" | "beside")
            && source[word.end..].starts_with('(')
            && (index == 0 || &source[words[index - 1].clone()] != "fn");
        if !is_call {
            continue;
        }
        let given = arguments(source, word.end);
        let caption = given
            .first()
            .and_then(|caption| source[caption.clone()].strip_prefix("t!(\"")?.split('"').next());
        // A function that hands its caption on to `shown` is no place.
        let (Some(caption), Some(widget)) = (caption, given.get(1)) else { continue };
        let code = with_what_it_needs(source, &words, &functions, widget.clone());
        let line = source[..word.start].matches('\n').count() + 1;
        places.push(Place {
            page,
            line: u32::try_from(line).unwrap_or(u32::MAX),
            caption,
            calls: calls(&code),
            code,
        });
    }
    places
}

/// The names that `code` calls, in small letters, each before a space.
fn calls(code: &str) -> String {
    let words = words(code).into_iter();
    let is_called = |rest: &str| rest.starts_with(['(', '!']) || rest.starts_with("::<");
    let called = words.filter(|word| is_called(&code[word.end..]));
    called.map(|word| code[word].to_lowercase() + " ").collect()
}

/// A function or a macro of a file: its name, and where it is written with the comment
/// above it.
struct Function {
    name: Range<usize>,
    whole: Range<usize>,
}

/// What a component always has, which says nothing of one place.
const OF_EVERY_PAGE: [&str; 6] =
    ["view", "run", "default", "command_state", "subscriptions", "shown"];

fn functions(source: &str, words: &[Range<usize>]) -> Vec<Function> {
    let begins = |word: &Range<usize>| matches!(&source[word.clone()], "fn" | "macro_rules");
    // The type `fn(u32)` names no function.
    let is_type = |word: &Range<usize>| source[word.end..].starts_with('(');
    let named = words.windows(2).filter(|pair| begins(&pair[0]) && !is_type(&pair[0]));
    named
        .filter_map(|pair| {
            let body = pair[1].end + source[pair[1].end..].find('{')?;
            let mut start = line_of(source, pair[0].start);
            // Its comment and its attributes stand right above it.
            while let Some(above) = source[..start].strip_suffix('\n') {
                let above = line_of(above, above.len());
                if !source[above..start].trim_start().starts_with(['/', '#']) {
                    break;
                }
                start = above;
            }
            Some(Function { name: pair[1].clone(), whole: start..closes(source, body) })
        })
        .collect()
}

/// The code at `widget`, after the `let`s that it names, before the functions
/// that it calls or hands on, and before what `run` does with its commands
/// where that is more than to keep a value. Each stands once, in the order of
/// the file.
fn with_what_it_needs(
    source: &str,
    words: &[Range<usize>],
    functions: &[Function],
    widget: Range<usize>,
) -> String {
    let around = functions.iter().find(|one| one.whole.contains(&widget.start));
    let lets = around.map_or_else(Vec::new, |one| lets(source, words, one, widget.start));
    let arms = arms(source, words, functions);
    let mut needed = vec![widget.clone()];
    let mut read = 0;
    while let Some(part) = needed.get(read).cloned() {
        read += 1;
        for word in words.iter().filter(|word| part.contains(&word.start)) {
            let (before, name) = (&source[..word.start], &source[word.clone()]);
            let is_field = before.ends_with('.') && !before.ends_with("..");
            let its_own = before.ends_with("self.") || before.ends_with("::");
            let rest = &source[word.end..];
            // Not a closure's own argument, nor what the part itself binds.
            let is_handed_on = before.ends_with(['(', ' '])
                && !before.ends_with("{ ")
                && rest.starts_with([')', ','])
                && !rest.starts_with(")|")
                && !source[part.clone()].contains(&format!("let {name} "));
            let is_called = rest.starts_with(['(', '!']);
            let bound = lets.iter().find(|(names, _)| !is_field && names.contains(&name));
            let found = functions.iter().find(|one| {
                (its_own || !is_field && (is_called || is_handed_on && bound.is_none()))
                    && &source[one.name.clone()] == name
                    && !OF_EVERY_PAGE.contains(&name)
            });
            let arm =
                arms.iter().find(|(command, _)| before.ends_with("Command::") && *command == name);
            let found = found.map(|one| &one.whole).into_iter();
            for whole in
                found.chain(bound.map(|(_, whole)| whole)).chain(arm.map(|(_, whole)| whole))
            {
                if !needed.contains(whole) && !whole.contains(&part.start) {
                    needed.push(whole.clone());
                }
            }
        }
    }
    let needed = needed.split_off(1);
    let is_let = |part: &Range<usize>| lets.iter().any(|(_, whole)| whole == part);
    let (mut before, mut after): (Vec<_>, Vec<_>) = needed.into_iter().partition(is_let);
    before.sort_by_key(|part| part.start);
    after.sort_by_key(|part| part.start);
    let mut code: String = before.into_iter().map(|part| at_margin(source, part) + "\n").collect();
    code.push_str(&at_margin(source, widget));
    let is_arm = |part: &Range<usize>| arms.iter().any(|(_, whole)| whole == part);
    let (arms, functions): (Vec<_>, Vec<_>) = after.into_iter().partition(is_arm);
    for (index, arm) in arms.into_iter().enumerate() {
        code.push_str(if index == 0 { "\n\n// In `run`:\n" } else { "\n" });
        code.push_str(&at_margin(source, arm));
    }
    for function in functions {
        code.push_str("\n\n");
        code.push_str(&at_margin(source, function));
    }
    code
}

/// The arms of `run` that ask the kit for something, such as a note, each
/// with the command that it is of.
fn arms<'a>(
    source: &'a str,
    words: &[Range<usize>],
    functions: &[Function],
) -> Vec<(&'a str, Range<usize>)> {
    let Some(run) = functions.iter().find(|one| &source[one.name.clone()] == "run") else {
        return Vec::new();
    };
    let Some(open) = source[run.whole.clone()].find("match command {") else { return Vec::new() };
    let open = run.whole.start + open + "match command ".len();
    let end = closes(source, open) - 1;
    let words_in = |part: &Range<usize>| {
        let part = part.clone();
        words
            .iter()
            .filter(move |word| part.contains(&word.start))
            .map(|word| &source[word.clone()])
    };
    let (mut arms, mut start) = (Vec::new(), open + 1);
    while let Some(arrow) = source[start..end].find("=>").map(|at| start + at) {
        let body = arrow + 2 + source[arrow + 2..].len() - source[arrow + 2..].trim_start().len();
        let stop = if source[body..].starts_with('{') {
            closes(source, body)
        } else {
            until(source, body, |byte, depth| depth == 0 && matches!(byte, b',' | b'}')) + 1
        };
        let first = start + source[start..].len() - source[start..].trim_start().len();
        if words_in(&(body..stop)).any(|word| word == "cx") {
            let command = words_in(&(first..arrow)).nth(1).unwrap_or_default();
            arms.push((command, first..stop));
        }
        start = stop;
    }
    arms
}

/// The `let`s of `function` before `end`, with the names each binds.
fn lets<'a>(
    source: &'a str,
    words: &[Range<usize>],
    function: &Function,
    end: usize,
) -> Vec<(Vec<&'a str>, Range<usize>)> {
    let mut lets = Vec::new();
    let mut after = function.whole.start;
    for word in words.iter().filter(|word| (function.whole.start..end).contains(&word.start)) {
        // One inside of another's closure belongs to that one.
        if &source[word.clone()] != "let" || word.start < after {
            continue;
        }
        let Some(equals) = source[word.end..end].find('=').map(|at| word.end + at) else {
            continue;
        };
        after = statement(source, word.start);
        let pattern = words.iter().filter(|name| (word.end..equals).contains(&name.start));
        lets.push((pattern.map(|name| &source[name.clone()]).collect(), word.start..after));
    }
    lets
}

/// `part` of `source` with its first line at the margin and the others as far
/// in as they are from it, without the marks by which the handbook quotes it.
fn at_margin(source: &str, part: Range<usize>) -> String {
    let line = &source[line_of(source, part.start)..];
    let margin = line.len() - line.trim_start_matches(' ').len();
    let is_code = |line: &&str| !line.trim_start().starts_with("// ANCHOR");
    let lines = source[part].split('\n').filter(is_code).map(|line| {
        let blank = line.len() - line.trim_start_matches(' ').len();
        &line[blank.min(margin)..]
    });
    let lines: Vec<_> = lines.collect();
    lines.join("\n").trim().to_owned()
}

/// Where the line of `at` begins.
fn line_of(source: &str, at: usize) -> usize {
    source[..at].rfind('\n').map_or(0, |end| end + 1)
}

/// The identifiers and keywords of `source`, without those in texts and
/// comments.
fn words(source: &str) -> Vec<Range<usize>> {
    let bytes = source.as_bytes();
    let is_of_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
    let (mut words, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        if is_of_word(&bytes[at]) {
            let long = bytes[at..].iter().take_while(|byte| is_of_word(byte)).count();
            words.push(at..at + long);
            at += long;
        } else {
            at = after(source, at);
        }
    }
    words
}

/// Where what begins at `at` ends: a text, a letter in quotes or a comment as
/// a whole, and one byte of anything else.
fn after(source: &str, at: usize) -> usize {
    let rest = &source[at..];
    let quoted = |from: usize, quote: char| {
        let mut letters = rest[from..].char_indices();
        while let Some((index, letter)) = letters.next() {
            if letter == '\\' {
                letters.next();
            } else if letter == quote {
                return at + from + index + 1;
            }
        }
        source.len()
    };
    if rest.starts_with("//") {
        at + rest.find('\n').unwrap_or(rest.len())
    } else if rest.starts_with('"') {
        quoted(1, '"')
    } else if rest.starts_with("'\\") || rest.chars().nth(2) == Some('\'') && rest.starts_with('\'')
    {
        quoted(1, '\'')
    } else {
        at + rest.chars().next().map_or(1, char::len_utf8)
    }
}

/// Goes from `at` to where `ends` says so of a letter outside of all
/// brackets that opened on the way, or to the end.
fn until(source: &str, mut at: usize, ends: impl Fn(u8, usize) -> bool) -> usize {
    let mut depth = 0_usize;
    while at < source.len() {
        let byte = source.as_bytes()[at];
        if ends(byte, depth) {
            break;
        }
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at = after(source, at);
    }
    at
}

/// Where the bracket that opens at `open` has closed.
fn closes(source: &str, open: usize) -> usize {
    let inside = open + 1;
    let end = until(source, inside, |byte, depth| depth == 0 && matches!(byte, b')' | b']' | b'}'));
    (end + 1).min(source.len())
}

/// Where the statement that begins at `at` ends, with its semicolon.
fn statement(source: &str, at: usize) -> usize {
    (until(source, at, |byte, depth| depth == 0 && byte == b';') + 1).min(source.len())
}

/// The arguments of the call whose bracket opens at `open`.
fn arguments(source: &str, open: usize) -> Vec<Range<usize>> {
    let (end, mut start) = (closes(source, open) - 1, open + 1);
    let mut arguments = Vec::new();
    while start < end {
        let comma = until(source, start, |byte, depth| depth == 0 && matches!(byte, b',' | b')'));
        let given = &source[start..comma];
        let blank = given.len() - given.trim_start().len();
        if !given.trim().is_empty() {
            arguments.push(start + blank..start + given.trim_end().len());
        }
        start = comma + 1;
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
fn view(&self) -> Element<C> {
    let unused = 1;
    let size = self.wide(")");
    // shown(t!("no"), it)
    col![
        shown(t!("caption-one"), text(t!("a, (b")).width(size)),
        beside(
            t!("caption-two"),
            col![
                rule('('),
            ],
            text(2),
        ),
        shown(title, other),
        shown(t!("caption-drawn"), canvas(bow)),
        shown(t!("caption-told"), button(PageCommand::Tell)),
    ]
}

fn run(&mut self, command: PageCommand, cx: &mut Cx<Page>) {
    match command {
        PageCommand::Keep(it) => self.kept = it,
        PageCommand::Tell => cx.show_note(self.kept),
    }
}

    // ANCHOR: bow
    /// Draws it.
    fn bow(draw: fn(u32)) {
        draw(1);
    }

/// As wide as it is.
fn wide(&self, end: &str) -> f64 {
    // ANCHOR: one
    1.0
}
"#;

    #[test]
    fn a_place_has_its_code_with_the_lets_and_functions_it_needs() {
        let places = read(PageName::Text, SOURCE);
        let captions: Vec<_> = places.iter().map(|place| (place.caption, place.line)).collect();
        assert_eq!(
            captions,
            [("caption-one", 7), ("caption-two", 8), ("caption-drawn", 16), ("caption-told", 17),]
        );
        assert_eq!(
            places[0].code,
            "let size = self.wide(\")\");\n\
             text(t!(\"a, (b\")).width(size)\n\n\
             /// As wide as it is.\n\
             fn wide(&self, end: &str) -> f64 {\n    1.0\n}"
        );
        assert_eq!(places[1].code, "col![\n    rule('('),\n]");
        assert!(places[1].uses("rule") && !places[1].uses("text"));
    }

    #[test]
    fn a_place_has_what_it_hands_on_and_what_its_command_asks_for() {
        let places = read(PageName::Text, SOURCE);
        assert_eq!(
            places[2].code,
            "canvas(bow)\n\n/// Draws it.\nfn bow(draw: fn(u32)) {\n    draw(1);\n}"
        );
        assert_eq!(
            places[3].code,
            "button(PageCommand::Tell)\n\n// In `run`:\n\
             PageCommand::Tell => cx.show_note(self.kept),"
        );
    }

    #[test]
    fn a_control_is_found_by_what_other_kits_call_it() {
        for (query, control) in [
            ("dropdown", "combo"),
            ("Date Picker", "date_field"),
            ("toggle", "switch"),
            ("spinner", "ring"),
            ("modal", "task_dialog"),
            ("skeleton", "placeholder_while"),
        ] {
            let found = |place: &&Place| place.has(query) && place.uses(control);
            assert!(PLACES.iter().any(|place| found(&place)), "{query} finds no {control}");
        }
        for (control, words) in ALSO_CALLED {
            let place = PLACES.iter().find(|place| place.uses(control));
            assert!(place.is_some_and(|place| place.has(words)), "{control} is on no page");
        }
    }
}
