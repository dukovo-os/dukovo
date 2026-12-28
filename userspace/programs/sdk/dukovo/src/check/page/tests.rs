// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::{Level, look};
use crate::outside::Scratch;

/// A PNG's beginning, which says its size.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes
}

/// A project whose page is whole.
fn whole(name: &str) -> Scratch {
    let project = Scratch::new(name);
    project.write("page/page.toml", "categories = [\"office\"]\nwords = [\"notes\"]\n");
    project.write("page/en/about.md", "Keeps notes. [More](https://example.org)\n");
    project.write("page/en/new.md", "* Faster\n");
    project.write("page/de/about.md", "Hält Notizen.\n");
    project.write("page/de/new.md", "* Schneller\n");
    std::fs::create_dir_all(project.0.join("page/pictures")).unwrap();
    for mode in ["light", "dark"] {
        let path = project.0.join(format!("page/pictures/list-{mode}.png"));
        std::fs::write(path, png(1200, 800)).unwrap();
    }
    project
}

/// What is said, each as its level, message and fix.
fn said(project: &Scratch) -> Vec<(Level, String)> {
    let mut findings = Vec::new();
    look(&project.0, &mut findings).unwrap();
    assert!(findings.iter().all(|f| f.rule == "page" && f.fix.is_some()), "{findings:?}");
    findings.into_iter().map(|f| (f.level, f.message)).collect()
}

fn has(project: &Scratch, level: Level, words: &str) {
    let said = said(project);
    assert!(said.iter().any(|(l, m)| *l == level && m.contains(words)), "{words}: {said:?}");
}

#[test]
fn a_whole_page_and_no_page_have_nothing_to_say() {
    assert_eq!(said(&Scratch::new("page-none")), []);
    assert_eq!(said(&whole("page-whole")), []);
}

#[test]
fn what_is_missing_is_said() {
    let project = Scratch::new("page-empty");
    std::fs::create_dir_all(project.0.join("page")).unwrap();
    has(&project, Level::Error, "page.toml: it is not there");
    has(&project, Level::Error, "no English text");
    has(&project, Level::Advice, "no pictures");
    let project = whole("page-missing");
    std::fs::remove_file(project.0.join("page/de/about.md")).unwrap();
    std::fs::remove_file(project.0.join("page/en/new.md")).unwrap();
    std::fs::remove_file(project.0.join("page/pictures/list-dark.png")).unwrap();
    project.write("page/page.toml", "categories = [\"office\"]\n");
    has(&project, Level::Error, "page/de/about.md: it is not there");
    has(&project, Level::Advice, "page/en/new.md: it is not there");
    has(&project, Level::Error, "it has no dark one");
    has(&project, Level::Advice, "no words");
}

#[test]
fn a_text_has_no_pictures_html_or_other_links() {
    for (text, words) in [
        ("![me](https://example.org/a.png)", "no pictures"),
        ("Hi <img src=x>", "no HTML"),
        ("<script>a()</script>", "no HTML"),
        ("[a](http://example.org)", "is not https"),
        ("[a](javascript:alert(1))", "is not https"),
        ("<mailto:a@example.org>", "is not https"),
        ("[a](../x)", "is not https"),
        ("  \n", "it is empty"),
        ("Never sends \u{202e}atad\n", "'\\u{202e}', which nobody sees"),
        (&"a".repeat(5000), "more than 4000 letters"),
        (&"a".repeat(20_000), "larger than"),
    ] {
        let project = whole("page-text");
        project.write("page/en/about.md", text);
        has(&project, Level::Error, words);
    }
}

#[test]
fn what_a_text_may_not_have_is_said_once_with_its_line() {
    let project = whole("page-lines");
    project.write("page/en/about.md", "Keeps notes.\r\n\r\n\tTidy 👩‍💻\n\n<b>a</b>\n<i>b</i>\n");
    let mut findings = Vec::new();
    look(&project.0, &mut findings).unwrap();
    let said: Vec<_> =
        findings.iter().map(|f| (f.place.as_ref().unwrap().line, &f.message)).collect();
    assert_eq!(said, [(5, &"page/en/about.md: a text has no HTML".to_string())]);
}

#[test]
fn categories_words_and_pictures_have_their_bounds() {
    for (toml, words) in [
        ("categories = []", "one or 2 categories"),
        ("categories = [\"office\", \"media\", \"games\"]", "one or 2 categories"),
        ("categories = [\"best\"]", "no category"),
        ("categories = [\"tools\", \"tools\"]", "a category twice"),
        ("categories = [\"tools\"]\nwords = [\"a\\u202eb\"]", "that nobody sees"),
        ("categories = [\"tools\"]\nrank = 1", "page.toml"),
        ("categories = [\"tools\"]\nwords = [\"\"]", "empty or longer"),
        (
            "categories = [\"tools\"]\nwords = [\"a\",\"b\",\"c\",\"d\",\"e\",\"f\",\"g\",\"h\",\"i\",\"j\",\"k\"]",
            "more than 10",
        ),
    ] {
        let project = whole("page-toml");
        project.write("page/page.toml", toml);
        has(&project, Level::Error, words);
    }
    for (bytes, words) in [
        (png(100, 800), "100 by 800"),
        (png(1200, 5000), "by 5000"),
        (png(1200, 100_000), "not a PNG"),
        (b"<svg/>".to_vec(), "not a PNG"),
        (vec![0; 3 << 20], "larger than"),
        (png(1000, 800), "not as large"),
    ] {
        let project = whole("page-picture");
        std::fs::write(project.0.join("page/pictures/list-dark.png"), bytes).unwrap();
        has(&project, Level::Error, words);
    }
    let project = whole("page-stray");
    project.write("page/pictures/notes.txt", "");
    project.write("page/en/more.md", "x");
    project.write("page/script.js", "x");
    has(&project, Level::Error, "notes.txt: it is not NAME-light.png");
    has(&project, Level::Error, "en/more.md: the page has no such file");
    has(&project, Level::Error, "script.js: the page has no such file");
}

#[test]
#[cfg(unix)]
fn a_link_is_not_followed() {
    let project = whole("page-link");
    let about = project.0.join("page/en/about.md");
    std::fs::remove_file(&about).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", &about).unwrap();
    has(&project, Level::Error, "it is a link");
    let project = Scratch::new("page-link-folder");
    std::os::unix::fs::symlink("/etc", project.0.join("page")).unwrap();
    has(&project, Level::Error, "not a folder");
}
