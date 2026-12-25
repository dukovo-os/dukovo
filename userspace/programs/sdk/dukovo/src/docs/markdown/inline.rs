// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands in the text of a page: bold, emphasis, code and links.

/// How deep one lies in the other: bold in a link in emphasis. What is
/// deeper is text.
const DEPTH_MOST: usize = 8;

/// Text of more bytes than any paragraph holds is not looked into: finding
/// the end of what begins in it takes longer the longer it is.
const TEXT_MOST: usize = 16 * 1024;

/// How words of a page stand out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    /// Bold.
    pub is_strong: bool,
    /// Emphasized.
    pub is_emphasis: bool,
    /// Code.
    pub is_code: bool,
}

/// Words that stand out in one way and lead to one place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    /// The words. Lines of the page end where the terminal's do, so there
    /// is no end of line in them.
    pub text: String,
    /// How they stand out.
    pub style: Style,
    /// Where they lead: a page's address from this one, or another site's.
    pub leads_to: Option<String>,
}

/// The spans of `text`.
pub(super) fn spans(text: &str) -> Vec<Span> {
    let mut spans = Spans::default();
    let whole = Span::default();
    if text.len() > TEXT_MOST {
        spans.push(&text.replace('\n', " "), &whole);
    } else {
        spans.read(text, &whole, 0);
    }
    spans.0
}

/// The pictures of `text`, each what it shows and its caption, if it is
/// made of pictures alone.
pub(super) fn pictures(text: &str) -> Option<Vec<(String, Option<String>)>> {
    let mut rest = text.trim();
    let mut pictures = Vec::new();
    while !rest.is_empty() {
        let link = Link::of(rest.strip_prefix('!')?)?;
        pictures.push((link.words.replace('\n', " "), link.title.map(str::to_string)));
        rest = rest[1 + link.length..].trim_start();
    }
    (!pictures.is_empty()).then_some(pictures)
}

#[derive(Default)]
struct Spans(Vec<Span>);

impl Spans {
    /// Adds `text`, which stands out and leads as `like` does.
    fn push(&mut self, text: &str, like: &Span) {
        if text.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some(last) if last.style == like.style && last.leads_to == like.leads_to => {
                last.text.push_str(text);
            }
            _ => self.0.push(Span { text: text.to_string(), ..like.clone() }),
        }
    }

    /// Reads `text`, which lies in `outer`.
    fn read(&mut self, text: &str, outer: &Span, depth: usize) {
        let mut at = 0;
        while let Some(letter) = text[at..].chars().next() {
            let rest = &text[at..];
            let before = text[..at].chars().next_back();
            at += match letter {
                '\n' => {
                    self.push(" ", outer);
                    1
                }
                '\\' => self.escaped(rest, outer),
                '&' => self.entity(rest, outer),
                '`' => self.code(rest, outer),
                '[' | '<' | '!' if depth < DEPTH_MOST => self.link(rest, outer, depth),
                '*' | '_' if depth < DEPTH_MOST => self.stressed(rest, before, outer, depth),
                _ => {
                    self.push(&rest[..letter.len_utf8()], outer);
                    letter.len_utf8()
                }
            };
        }
    }

    /// A letter after `\` that means itself.
    fn escaped(&mut self, rest: &str, outer: &Span) -> usize {
        match rest[1..].chars().next() {
            Some(letter) if letter.is_ascii_punctuation() => {
                self.push(&rest[1..2], outer);
                2
            }
            _ => {
                self.push("\\", outer);
                1
            }
        }
    }

    /// A letter written by its name, as those are that mean something.
    fn entity(&mut self, rest: &str, outer: &Span) -> usize {
        const NAMES: [(&str, &str); 6] = [
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&#39;", "'"),
            ("&nbsp;", " "),
        ];
        let (name, letter) =
            NAMES.into_iter().find(|(name, _)| rest.starts_with(name)).unwrap_or(("&", "&"));
        self.push(letter, outer);
        name.len()
    }

    /// Code, between as many `` ` `` as begin it.
    fn code(&mut self, rest: &str, outer: &Span) -> usize {
        let Some((code, length)) = code_at(rest) else {
            let marks = rest.len() - rest.trim_start_matches('`').len();
            self.push(&rest[..marks], outer);
            return marks;
        };
        let code = code.replace('\n', " ");
        // One space on each side parts the code from a mark in it.
        let inner = code.strip_prefix(' ').and_then(|code| code.strip_suffix(' '));
        let code = inner.filter(|code| !code.trim().is_empty()).unwrap_or(&code);
        let style = Style { is_code: true, ..outer.style };
        self.push(code, &Span { style, ..outer.clone() });
        length
    }

    /// `[words](address)`, `<address>`, or a picture in the text, of which
    /// the description stays.
    fn link(&mut self, rest: &str, outer: &Span, depth: usize) -> usize {
        if let Some((address, _)) = rest.strip_prefix('<').and_then(|rest| rest.split_once('>'))
            && address.contains("://")
            && !address.contains(char::is_whitespace)
        {
            self.push(address, &Span { leads_to: Some(address.to_string()), ..outer.clone() });
            return address.len() + 2;
        }
        let mark = usize::from(rest.starts_with('!'));
        match Link::of(&rest[mark..]) {
            Some(link) if mark == 1 => {
                self.push(&format!("[{}]", link.words.replace('\n', " ")), outer);
                1 + link.length
            }
            Some(link) => {
                let leads_to = Some(link.address.to_string());
                self.read(link.words, &Span { leads_to, ..outer.clone() }, depth + 1);
                link.length
            }
            None => {
                self.push(&rest[..1], outer);
                1
            }
        }
    }

    /// Bold between `**` or `__`, or emphasis between `*` or `_`.
    fn stressed(&mut self, rest: &str, before: Option<char>, outer: &Span, depth: usize) -> usize {
        let mark = ["**", "__", "*", "_"].into_iter().find(|mark| rest.starts_with(mark));
        let mark = mark.unwrap_or_default();
        // `snake_case` is a word.
        let in_a_word = mark.starts_with('_') && before.is_some_and(char::is_alphanumeric);
        let Some(inside) = end_of(&rest[mark.len()..], mark).filter(|_| !in_a_word) else {
            self.push(mark, outer);
            return mark.len();
        };
        let mut style = outer.style;
        if mark.len() == 2 {
            style.is_strong = true;
        } else {
            style.is_emphasis = true;
        }
        self.read(inside, &Span { style, ..outer.clone() }, depth + 1);
        inside.len() + 2 * mark.len()
    }
}

/// The code that `rest` begins with, and the bytes it takes with its marks.
fn code_at(rest: &str) -> Option<(&str, usize)> {
    let marks = rest.len() - rest.trim_start_matches('`').len();
    let mut at = marks;
    while let Some(begin) = rest[at..].find('`').map(|found| at + found) {
        let run = rest[begin..].len() - rest[begin..].trim_start_matches('`').len();
        if run == marks {
            return Some((&rest[marks..begin], begin + marks));
        }
        at = begin + run;
    }
    None
}

/// What stands before the `mark` that ends what `rest` is in.
fn end_of<'a>(rest: &'a str, mark: &str) -> Option<&'a str> {
    if rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut at = 0;
    while let Some(letter) = rest[at..].chars().next() {
        let here = &rest[at..];
        if here.starts_with(mark) && at > 0 && !rest[..at].ends_with(char::is_whitespace) {
            let after = here[mark.len()..].chars().next();
            let is_longer = mark.len() == 1 && here[1..].starts_with(mark);
            let in_a_word = mark.starts_with('_') && after.is_some_and(char::is_alphanumeric);
            if !is_longer && !in_a_word {
                return Some(&rest[..at]);
            }
            // `**` ends no emphasis of one mark.
            at += if is_longer { 2 } else { mark.len() };
            continue;
        }
        at += passed(here, letter);
    }
    None
}

/// The bytes of what `rest` begins with, in which no mark ends anything:
/// code, a letter after `\`, or the letter itself.
fn passed(rest: &str, letter: char) -> usize {
    match letter {
        '`' => code_at(rest).map_or(1, |(_, length)| length),
        '\\' => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        letter => letter.len_utf8(),
    }
}

/// `[words](address "title")`.
struct Link<'a> {
    words: &'a str,
    address: &'a str,
    title: Option<&'a str>,
    /// The bytes it takes.
    length: usize,
}

impl Link<'_> {
    /// The link that `rest` begins with.
    fn of(rest: &str) -> Option<Link<'_>> {
        let words = up_to(rest.strip_prefix('[')?, '[', ']')?;
        let after = &rest[words.len() + 2..];
        let inside = up_to(after.strip_prefix('(')?, '(', ')')?;
        let (address, title) = match inside.trim().split_once(char::is_whitespace) {
            Some((address, title)) => (address, Some(title.trim().trim_matches('"'))),
            None => (inside.trim(), None),
        };
        let address = address.trim_start_matches('<').trim_end_matches('>');
        Some(Link { words, address, title, length: words.len() + inside.len() + 4 })
    }
}

/// What stands in `rest` before the `close` that ends it.
fn up_to(rest: &str, open: char, close: char) -> Option<&str> {
    let (mut at, mut inner) = (0, 0_usize);
    while let Some(letter) = rest[at..].chars().next() {
        if letter == close {
            if inner == 0 {
                return Some(&rest[..at]);
            }
            inner -= 1;
        } else if letter == open {
            inner += 1;
        }
        at += passed(&rest[at..], letter);
    }
    None
}
