// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tidying changes only the space between tokens, and a tidy file is left as
//! it is: shown by rules written out, and held against files made at random.

#![forbid(unsafe_code)]

use std::ops::Range;

use text_checks::{Indent, Kind, NotTidied, Severity, check, one_line, tidy, tidy_selection};
use toml_parser::Source;
use toml_parser::lexer::TokenKind;

fn apply(text: &str, edits: &[(Range<usize>, String)]) -> String {
    assert!(edits.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start), "{edits:?}");
    let mut out = text.to_string();
    for (range, with) in edits.iter().rev() {
        out.replace_range(range.clone(), with);
    }
    out
}

fn tidied(text: &str, kind: Kind) -> String {
    let edits = tidy(text, kind, Indent::Spaces(2)).unwrap_or_else(|no| panic!("{no:?}: {text:?}"));
    apply(text, &edits)
}

#[test]
fn json_is_written_one_item_a_line() {
    let text = "{\"a\":[1.0,1e400,{ },[]],\n\n\n\"b\" : \"x  y\"}\n";
    let tidy =
        "{\n  \"a\": [\n    1.0,\n    1e400,\n    {},\n    []\n  ],\n\n  \"b\": \"x  y\"\n}\n";
    assert_eq!(tidied(text, Kind::Json), tidy);
    let tabs = apply(text, &tidy_with(text, Indent::Tab));
    assert!(tabs.starts_with("{\n\t\"a\": [\n\t\t1.0,"), "{tabs:?}");
}

fn tidy_with(text: &str, indent: Indent) -> Vec<(Range<usize>, String)> {
    tidy(text, Kind::Json, indent).expect("tidied")
}

#[test]
fn comments_keep_their_place() {
    let text = "{ // all of it\r\n \"a\": 1, /* one */\r\n// two\r\n\"b\": 2}";
    let tidy = "{ // all of it\r\n  \"a\": 1, /* one */\r\n  // two\r\n  \"b\": 2\r\n}";
    assert_eq!(tidied(text, Kind::JsonComments), tidy);
    let text = "# top\nname=\"x\"   #  why\n# about a\n  [ a . b ]\nk = 1\n[[c]]\n";
    let tidy = "# top\nname = \"x\" #  why\n\n# about a\n[a.b]\nk = 1\n\n[[c]]\n";
    assert_eq!(tidied(text, Kind::Toml), tidy);
}

#[test]
fn a_long_toml_array_is_written_one_item_a_line() {
    let item = "\"abcdefghij\"";
    let short = format!("a = [{}]\n", [item; 6].join(", "));
    assert_eq!(tidied(&short, Kind::Toml), short);
    let long = format!("a = [ {} ]\n", [item; 8].join(","));
    let tidy = format!("a = [\n{}  {item}\n]\n", format!("  {item},\n").repeat(7));
    assert_eq!(tidied(&long, Kind::Toml), tidy);
    let inline = format!("a = {{k=[{}]}}\n", [item; 8].join(","));
    assert!(!tidied(&inline, Kind::Toml).trim_end().contains('\n'));
}

#[test]
fn toml_keeps_the_space_inside_a_value() {
    let text = "d=1979-05-27 07:32:00Z\ns = '''\n a  b \n'''\nt={x=1,y={}}\n";
    let tidy = "d = 1979-05-27 07:32:00Z\ns = '''\n a  b \n'''\nt = { x = 1, y = {} }\n";
    assert_eq!(tidied(text, Kind::Toml), tidy);
}

#[test]
fn json_goes_on_one_line() {
    let text = "{\n  \"a\": [1, {}],\n  \"b\": /* x */ 2\n}\n";
    let line = apply(text, &one_line(text).expect("one line"));
    assert_eq!(line, "{\"a\": [1, {}], \"b\": /* x */ 2}\n");
    assert!(one_line(&line).expect("one line").is_empty());
    assert_eq!(one_line("[1] // x"), Err(NotTidied::Comment(4..8)));
    assert!(matches!(one_line("[1"), Err(NotTidied::Mistake(_))));
}

#[test]
fn a_file_with_a_mistake_and_other_kinds_are_not_tidied() {
    let indent = Indent::Spaces(2);
    assert!(matches!(tidy("[1 2]", Kind::Json, indent), Err(NotTidied::Mistake(_))));
    assert!(matches!(tidy("[1,]", Kind::Json, indent), Err(NotTidied::Mistake(_))));
    assert!(matches!(tidy("a = 1\na = 2", Kind::Toml, indent), Err(NotTidied::Mistake(_))));
    assert_eq!(tidy("a: 1", Kind::Yaml, indent), Err(NotTidied::Kind));
    assert_eq!(tidy("1", Kind::JsonLines, indent), Err(NotTidied::Kind));
    let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
    assert_eq!(tidy(&deep, Kind::Json, indent), Err(NotTidied::TooDeep));
}

/// `text` with the part between `«` and `»` tidied, or why it is not.
fn selected(marked: &str, kind: Kind) -> Result<String, NotTidied> {
    let start = marked.find('«').expect("a start");
    let end = marked.find('»').expect("an end") - '«'.len_utf8();
    let text = marked.replace(['«', '»'], "");
    let edits = tidy_selection(&text, kind, Indent::Spaces(2), start..end)?;
    assert!(edits.iter().all(|(gap, _)| start <= gap.start && gap.end <= end), "{edits:?}");
    Ok(apply(&text, &edits))
}

#[test]
fn a_selected_value_is_tidied_and_the_rest_left_alone() {
    let json = |text| selected(text, Kind::Json);
    assert_eq!(
        json("{\"a\" : 1,\"b\":« [1,2] »,\"c\" : 2}"),
        Ok("{\"a\" : 1,\"b\": [\n    1,\n    2\n  ] ,\"c\" : 2}".into())
    );
    assert_eq!(json("[ «1»  ]"), Ok("[ 1  ]".into()));
    for part in ["[«1,2»]", "{«\"a\"»:1}", "{«\"a\":1»}", "[«[1]»x", "[[1«]»]", "«»[ 1]"]
    {
        let refused = json(part);
        assert!(refused.is_err(), "{part}: {refused:?}");
    }
    assert_eq!(json("[«[1],2»]"), Err(NotTidied::Selection));
    // A mistake elsewhere may change what the part means.
    assert!(matches!(json("[«[1, 2]» 3]"), Err(NotTidied::Mistake(_))));
    assert_eq!(selected("«a: 1»", Kind::Yaml), Err(NotTidied::Kind));
}

#[test]
fn selected_lines_of_toml_are_tidied_and_the_rest_left_alone() {
    let toml = |text| selected(text, Kind::Toml);
    assert_eq!(toml("a=1\n«b=2\nc=3\n»d=4\n"), Ok("a=1\nb = 2\nc = 3\nd=4\n".into()));
    assert_eq!(toml("a=1\n«[t]\nb=2»\n[u]\nc=3\n"), Ok("a=1\n[t]\nb = 2\n[u]\nc=3\n".into()));
    assert_eq!(toml("a=«[1,{x=1}]»#c\n"), Ok("a=[1, { x = 1 }]#c\n".into()));
    assert_eq!(toml("a=«[\n1]»\n"), Ok("a=[\n  1]\n".into()));
    for part in ["a«=1»\n", "«a=[\n1,»\n2]\n", "a=[\n«1,\n2»\n]\n", "«a»=1\n", "a={«b»=1}\n"]
    {
        assert_eq!(toml(part), Err(NotTidied::Selection), "{part}");
    }
}

#[test]
fn a_file_that_would_grow_without_end_is_not_tidied() {
    let deep = format!("{}{}1{}", "[".repeat(200), "1,".repeat(1 << 18), "]".repeat(200));
    assert_eq!(tidy(&deep, Kind::Json, Indent::Spaces(8)), Err(NotTidied::TooDeep));
}

/// A small random number generator, the same on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }

    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }
}

const SCALARS: &[&str] =
    &["1", "-2.5e3", "true", "false", "\"x y\"", "\"\"", "\"a long string of some words to fill\""];

fn json_value(random: &mut Random, depth: usize, comments: bool, out: &mut String) {
    let gap = |random: &mut Random, out: &mut String| {
        out.push_str(random.one(&["", "", " ", "  ", "\n", "\n\n", "\t"]));
        if comments && random.below(8) == 0 {
            out.push_str(random.one(&["/* c */", "// c\n", "/*\n*/"]));
        }
    };
    gap(random, out);
    match random.below(if depth < 4 { 4 } else { 2 }) {
        kind @ (2 | 3) => {
            out.push(if kind == 2 { '[' } else { '{' });
            for item in 0..random.below(5) {
                if item > 0 {
                    out.push(',');
                }
                if kind == 3 {
                    gap(random, out);
                    out.push_str(&format!("\"k{item}\""));
                    gap(random, out);
                    out.push(':');
                }
                json_value(random, depth + 1, comments, out);
            }
            gap(random, out);
            out.push(if kind == 2 { ']' } else { '}' });
        }
        _ => {
            let scalar = random.one(SCALARS);
            out.push_str(scalar);
        }
    }
    gap(random, out);
}

fn toml_value(random: &mut Random, depth: usize, lines: bool, out: &mut String) {
    let space = |random: &mut Random| random.one(&["", " ", "  "]);
    match random.below(if depth < 3 { 4 } else { 2 }) {
        2 => {
            out.push('[');
            let count = random.below(12);
            for item in 0..count {
                out.push_str(space(random));
                if lines && random.below(6) == 0 {
                    out.push_str(random.one(&["\n", "  # c\n", "\n\n"]));
                }
                toml_value(random, depth + 1, lines, out);
                out.push_str(space(random));
                if item + 1 < count || random.below(4) == 0 {
                    out.push(',');
                }
            }
            out.push_str(space(random));
            out.push(']');
        }
        3 => {
            out.push('{');
            for item in 0..random.below(3) {
                if item > 0 {
                    out.push(',');
                }
                out.push_str(&format!("{}k{item}{}=", space(random), space(random)));
                out.push_str(space(random));
                toml_value(random, depth + 1, false, out);
            }
            out.push_str(space(random));
            out.push('}');
        }
        _ => {
            let scalar = random.one(SCALARS);
            out.push_str(random.one(&[scalar, "1979-05-27 07:32:00", "'''\n  x\n'''"]));
        }
    }
}

fn toml_file(random: &mut Random) -> String {
    let mut out = String::new();
    for line in 0..random.below(12) {
        out.push_str(random.one(&["", "  ", "\n"]));
        match random.below(5) {
            0 => out.push_str(&format!("[ t{line} . u ]")),
            1 => out.push_str(&format!("[[l{}]]", random.below(2))),
            2 => out.push_str("# a comment"),
            _ => {
                out.push_str(&format!("k{line}{}=", random.one(&["", " ", "   ", " . x "])));
                out.push_str(random.one(&["", " ", "  "]));
                toml_value(random, 0, true, &mut out);
                out.push_str(random.one(&["", " ", " # why", "   # why  "]));
            }
        }
        out.push_str(random.one(&["\n", "\n", "  \n", "\n\n\n"]));
    }
    out
}

/// The tokens of `text` that are not space.
fn tokens(text: &str) -> Vec<&str> {
    Source::new(text)
        .lex()
        .filter(|token| !matches!(token.kind(), TokenKind::Whitespace | TokenKind::Newline))
        .map(|token| &text[token.span().start()..token.span().end()])
        .collect()
}

/// JSON's tokens: the text with the space outside strings taken out, and the
/// end of a line kept where a line comment needs it.
fn json_tokens(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let (mut string, mut line, mut block) = (false, false, false);
    while let Some(c) = chars.next() {
        let space = c.is_ascii_whitespace();
        if string {
            string = c != '"';
        } else if line {
            line = c != '\n' && c != '\r';
            if !line {
                out.push('\n');
                continue;
            }
        } else if block {
            if c == '*' && chars.peek() == Some(&'/') {
                block = false;
                out.push(c);
                out.extend(chars.next());
                continue;
            }
        } else if space {
            continue;
        } else {
            string = c == '"';
            line = c == '/' && chars.peek() == Some(&'/');
            block = c == '/' && chars.peek() == Some(&'*');
            if block {
                // So that `/*/` is not taken for a whole comment.
                out.push(c);
                out.extend(chars.next());
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn is_right(text: &str, kind: Kind) -> bool {
    check(text, kind, None, &|| false).listed.iter().all(|f| f.severity != Severity::Mistake)
}

#[test]
fn random_files_keep_their_tokens_and_stay_tidy() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut tidied_toml = 0;
    for round in 0..3000 {
        let kind = [Kind::Json, Kind::JsonComments, Kind::Toml][round % 3];
        let text = if kind == Kind::Toml {
            toml_file(&mut random)
        } else {
            let mut text = String::new();
            json_value(&mut random, 0, kind == Kind::JsonComments, &mut text);
            text
        };
        if !is_right(&text, kind) {
            // A list of tables and a table of one name clash now and then.
            assert_eq!(kind, Kind::Toml, "{text:?}");
            continue;
        }
        let out = tidied(&text, kind);
        assert!(is_right(&out, kind), "{text:?} became {out:?}");
        if kind == Kind::Toml {
            tidied_toml += 1;
            assert_eq!(tokens(&out), tokens(&text), "{text:?} became {out:?}");
        } else {
            assert_eq!(json_tokens(&out), json_tokens(&text), "{text:?} became {out:?}");
            if let Ok(edits) = one_line(&text) {
                let line = apply(&text, &edits);
                assert_eq!(json_tokens(&line), json_tokens(&text), "{text:?} became {line:?}");
                assert!(one_line(&line).expect("one line").is_empty(), "{line:?}");
            }
        }
        let again = tidy(&out, kind, Indent::Spaces(2)).expect("tidied");
        assert_eq!(again, [], "{text:?} became {out:?}");
    }
    assert!(tidied_toml > 500, "{tidied_toml}");
}
