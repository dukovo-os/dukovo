// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fmt::Write;

use file_inside::check;
use file_work::inside::{Colored, LINES_MAX, Nothing, PARTS_MAX, TEXT_MAX, What};

use super::{is_one, languages, plain, preview, words};
use crate::given::tests::given;

fn shown(name: &str, text: &str) -> Colored {
    let look = preview(given(name, text.as_bytes())).unwrap();
    assert!(check::preview(&look.preview, 256), "{name}");
    look.preview.text.unwrap()
}

/// The parts of a text called `name`, each as `what:words`.
fn parts(name: &str, text: &str) -> Vec<String> {
    let colored = shown(name, text);
    let mut said = Vec::new();
    for part in &colored.parts {
        let words = &colored.text[part.start as usize..part.end as usize];
        said.push(format!("{:?}:{words}", part.what));
    }
    said
}

#[test]
fn code_has_the_colors_of_its_language() {
    let rust = "#[derive(Debug)]\nfn at<'a>(x: &'a str) -> u32 {\n    // no \"text\"\n    \
                print!(\"a \\\" {x}\", 'q', '\\n', 0x1f..10); x.match_(1.5e-3)\n}\n";
    assert_eq!(
        parts("a.rs", rust),
        [
            "Directive:#[derive(Debug)]",
            "Keyword:fn",
            "Type:str",
            "Type:u32",
            "Comment:// no \"text\"",
            "Function:print",
            "Text:\"a \\\" {x}\"",
            "Text:'q'",
            "Text:'\\n'",
            "Number:0x1f",
            "Number:10",
            "Function:match_",
            "Number:1.5e-3",
        ]
    );
    let c = "#include <a.h>\nstatic int MAX = NULL; /* a\nb */ char *s = \"http://x\"; s.type;";
    assert_eq!(
        parts("a.c", c),
        [
            "Directive:#include",
            "Keyword:static",
            "Type:int",
            "Number:NULL",
            "Comment:/* a\nb */",
            "Type:char",
            "Text:\"http://x\"",
        ]
    );
    let python = "@cached\ndef at(self):\n    '''Two\n    lines'''\n    return None # so\n";
    assert_eq!(
        parts("a.py", python),
        [
            "Directive:@cached",
            "Keyword:def",
            "Function:at",
            "Number:self",
            "Text:'''Two\n    lines'''",
            "Keyword:return",
            "Number:None",
            "Comment:# so",
        ]
    );
    let shell = "#!/bin/sh\nif test -n \"$A\"; then echo set $# ${B} $1; fi # C#\n";
    assert_eq!(
        parts("run", shell),
        [
            "Comment:#!/bin/sh",
            "Keyword:if",
            "Function:test",
            "Text:\"$A\"",
            "Keyword:then",
            "Function:echo",
            "Name:$#",
            "Name:${B}",
            "Name:$1",
            "Keyword:fi",
            "Comment:# C#",
        ]
    );
    let sql = "SELECT count(*) FROM t -- all\nWHERE a = 'x';";
    assert_eq!(
        parts("a.sql", sql),
        [
            "Keyword:SELECT",
            "Function:count",
            "Keyword:FROM",
            "Comment:-- all",
            "Keyword:WHERE",
            "Text:'x'"
        ]
    );
    let batch = "@echo off\r\nrem so\r\nif exist %USERPROFILE% cd %1\r\n";
    assert_eq!(
        parts("a.BAT", batch),
        [
            "Function:echo",
            "Comment:rem so",
            "Keyword:if",
            "Keyword:exist",
            "Name:%USERPROFILE%",
            "Name:%1",
        ]
    );
    let styles = "a:hover, .b { font-size: 12px; color: #ff0080; } /* c */ @media print {}";
    assert_eq!(
        parts("a.css", styles),
        [
            "Name:font-size",
            "Number:12px",
            "Name:color",
            "Number:#ff0080",
            "Comment:/* c */",
            "Directive:@media"
        ]
    );
}

#[test]
fn pages_have_tags_scripts_and_styles() {
    let page = "<!DOCTYPE html><a href=\"x\" id=b>1 &lt; 2</a><!-- c --><script>if (a<b) f()</SCRIPT><br/>";
    assert_eq!(
        parts("a.html", page),
        [
            "Directive:<!DOCTYPE html>",
            "Keyword:a",
            "Name:href",
            "Text:\"x\"",
            "Name:id",
            "Text:b",
            "Number:&lt;",
            "Keyword:a",
            "Comment:<!-- c -->",
            "Keyword:script",
            "Keyword:if",
            "Function:f",
            "Keyword:SCRIPT",
            "Keyword:br",
        ]
    );
}

#[test]
fn settings_have_names_and_values() {
    let toml =
        "[package] # a\nname = \"b\"\nedition.workspace = true\nx = { version = \"1\", n = 5 }\n";
    assert_eq!(
        parts("Cargo.toml", toml),
        [
            "Heading:[package]",
            "Comment:# a",
            "Name:name",
            "Text:\"b\"",
            "Name:edition.workspace",
            "Number:true",
            "Name:x",
            "Name:version",
            "Text:\"1\"",
            "Name:n",
            "Number:5",
        ]
    );
    let yaml =
        "on:\n  - push: 2026-12-24 # c\nrun: |\n  a: b\n\n  c\nurl: http://x\nname: true it's 5\n";
    assert_eq!(
        parts("a.yml", yaml),
        [
            "Name:on",
            "Name:push",
            "Number:2026-12-24",
            "Comment:# c",
            "Name:run",
            "Text:a: b",
            "Text:c",
            "Name:url",
            "Name:name",
        ]
    );
    let json = "{\"a\": [1, -2.5, true, \"b\"], c: null}";
    assert_eq!(
        parts("a.json", json),
        [
            "Name:\"a\"",
            "Number:1",
            "Number:2.5",
            "Number:true",
            "Text:\"b\"",
            "Name:c",
            "Number:null"
        ]
    );
}

#[test]
fn a_list_of_changes_shows_what_came_and_went() {
    let changes = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1 @@\n same\n--- gone\n+come\n";
    assert_eq!(
        parts("a.patch", changes),
        [
            "Heading:diff --git a/x b/x",
            "Heading:--- a/x",
            "Heading:+++ b/x",
            "Directive:@@ -1,2 +1 @@",
            "Removed:--- gone",
            "Added:+come",
        ]
    );
}

#[test]
fn markdown_is_shown_as_it_is_meant() {
    let text = "---\nx: y\n---\n# A *title*\n\nSome **strong** `code`\nand [a link](http://x).\n\n\
                1. one\n2. two\n   - three\n     more\n\n> said\n\n```sh\na\n\n  b\n```\n\n\
                | a | b |\n|---|---|\n| | 2 |\n\n<p align=center>In <b>tags</b></p>\n<!--\nnot\n-->\n\n\
                - [x] done\n\n| | |\n|---|---|\n| 3 | |\n\n> [!TIP]\n> so\n";
    let colored = shown("README.md", text);
    assert_eq!(
        colored.text,
        "A title\n\nSome strong code and a link.\n\n1. one\n2. two\n    \u{2022} three more\n\n\
         \u{2502} said\n\na\n\n  b\n\na\tb\n\t2\n\nIn tags\n\n\u{2022} [x] done\n\n3\n\n\
         \u{2502} TIP\n\n\u{2502} so"
    );
    let strong = colored.parts.iter().find(|part| part.what == What::Strong).unwrap();
    assert_eq!(&colored.text[strong.start as usize..strong.end as usize], "strong");
    assert!(!colored.code);
    let words = words(given("README.md", text.as_bytes()), 20).unwrap();
    assert_eq!((words.text.as_str(), words.more), ("A title\n\nSome strong", true));
    assert_eq!(words.title.as_deref(), Some("A title"));
}

#[test]
fn the_words_of_a_page_are_those_a_person_reads() {
    let page = "<html><head><title>A &amp; B\n</title><style>p{}</style></head><body><h1>One</h1>\n\
                <p>Two <b>three</b>\n  four&nbsp;&eacute;<script>x<y</script><!-- no --></p>é";
    let words = words(given("a.htm", page.as_bytes()), 1000).unwrap();
    assert_eq!(words.text, "One\nTwo three four\u{a0}é\né");
    assert_eq!((words.title.as_deref(), words.more), (Some("A & B"), false));
}

#[test]
fn a_long_text_is_cut_at_a_line_or_a_letter() {
    let mut lines = String::new();
    for line in 0..LINES_MAX + 5 {
        let _ = writeln!(lines, "{line}");
    }
    let colored = shown("a.txt", &lines);
    assert_eq!(colored.text.lines().count(), LINES_MAX);
    assert!(colored.more && !colored.code && colored.parts.is_empty());
    let exact = lines.lines().take(LINES_MAX).fold(String::new(), |all, line| all + line + "\n");
    assert!(!shown("a.txt", &exact).more);
    let colored = shown("a.log", &"ß".repeat(TEXT_MAX));
    assert!(colored.more && colored.code && colored.text.len() == TEXT_MAX);
    // No more parts than there may be, in what minified code is.
    let colored = shown("a.js", &"a(1);".repeat(TEXT_MAX / 5));
    assert_eq!(colored.parts.len(), PARTS_MAX);
    let words = words(given("a.txt", "aßa".as_bytes()), 2).unwrap();
    assert_eq!((words.text.as_str(), words.more), ("a", true));
}

#[test]
fn what_a_terminal_reads_is_left_out() {
    assert_eq!(plain("a\r\nb\rc\n"), "a\nb\nc\n");
    assert_eq!(plain("\u{1b}[1;31mred\u{1b}[0m \u{1b}7x\u{7f}"), "red 7x");
    assert_eq!(plain("N\u{8}NA\u{8}A\n\u{8}b"), "NA\nb");
}

#[test]
fn what_has_nothing_to_show_says_so() {
    assert!(!is_one(&mut given("a.txt", b"")));
    assert_eq!(preview(given("a.txt", b"\n \n")).map(|_| ()), Err(Nothing::Unknown));
    assert_eq!(preview(given("a.txt", b"a\0b")).map(|_| ()), Err(Nothing::Unknown));
}

#[test]
fn the_source_of_a_page_is_no_text() {
    for start in ["%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n", "%!PS-Adobe-3.0\nshowpage\n"]
    {
        assert!(!is_one(&mut given("receipt.pdf", start.as_bytes())), "{start}");
    }
    assert!(is_one(&mut given("a.txt", b"% of all")));
}

#[test]
fn a_language_is_known_by_name_ending_or_first_line() {
    let ending = |name, text| languages::of(name, text).map(|language| language.endings[0]);
    assert_eq!(ending("Makefile", ""), Some("mk"));
    assert_eq!(ending("a.RS", ""), Some("rs"));
    assert_eq!(ending("tool", "#!/usr/bin/env -S python3.13 -I\n"), Some("py"));
    assert_eq!(ending("page", "<?xml version='1.0'?>"), Some("html"));
    assert_eq!(ending("notes", "a"), None);
}

/// Every language goes through every other's text, and through halves of
/// them, without coming to a halt or cutting a letter in two.
#[test]
fn no_text_is_too_odd() {
    let mut odd: Vec<String> = Vec::new();
    for language in languages::LANGUAGES {
        for mark in language.texts.iter().chain(language.long_remarks) {
            odd.push(format!("{0}é\\{1}é{0}\\", mark.start, mark.end));
            odd.push(format!("é{0}{0}é{1}", mark.start, mark.end));
        }
        odd.extend(language.remarks.iter().map(|mark| format!("é{mark}é\n{mark}")));
        odd.push(format!("{0}é {0}{{é {1}é\n{0}\n{1}", language.sigils, language.directives));
    }
    odd.extend(
        [
            "#[é",
            "#![",
            "<é",
            "</",
            "<!--é",
            "&é;",
            "'\\é",
            "'é'",
            "@é",
            "$",
            "$é",
            "${é",
            "%%",
            "- - é",
            "é:",
            "é=",
            "\"é",
            "é: |",
            "[é",
            "--- é",
            "<a é=é>é<script>é",
            "<![CDATA[é",
            "é: é= é",
            "a: {é",
            "-",
            "|",
            ">",
        ]
        .map(str::to_owned),
    );
    let whole = odd.join("\n") + &odd.concat();
    for language in languages::LANGUAGES {
        let name = format!("a.{}", language.endings[0]);
        for text in odd.iter().chain([&whole]) {
            if let Ok(look) = preview(given(&name, text.as_bytes())) {
                assert!(check::preview(&look.preview, 256), "{name}: {text}");
            }
            let _ = words(given(&name, text.as_bytes()), 100).unwrap();
        }
    }
}
