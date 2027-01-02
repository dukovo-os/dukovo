// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::cli;
use crate::commands::COMMANDS;
use crate::home::Home;
use crate::say::{Form, Say};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BUNDLE: &str = "id = \"org.example.counter\"\nname = \"Counter\"\n\
                      icon = \"accessories-calculator\"\nsdk = \"1.1\"\n";

/// A project with the files `files`, besides a `Cargo.toml` and
/// `bundle.toml`.
fn project(name: &str, bundle: &str, files: &[(&str, &str)]) -> Scratch {
    let folder = std::env::temp_dir().join(format!("dukovo-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let cargo = "[package]\nname = \"counter\"\nversion = \"0.2.0\"\nedition = \"2024\"\n";
    for (path, text) in [("Cargo.toml", cargo), ("bundle.toml", bundle)].iter().chain(files) {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    Scratch(folder)
}

fn rules(findings: &[Finding]) -> Vec<(&str, Level)> {
    findings.iter().map(|finding| (&*finding.rule, finding.level)).collect()
}

#[test]
fn a_project_with_nothing_wrong_has_no_findings() {
    let folder = project("clean", BUNDLE, &[("i18n/en-US/main.ftl", "app-name = Counter\n")]);
    let read = of_project(&folder.0).unwrap();
    assert_eq!(read.findings, []);
    assert!(read.project.is_some() && read.manifest.is_some());
}

#[test]
fn a_key_that_is_not_one_is_at_its_line_and_fix_writes_the_near_one() {
    let bundle = BUNDLE.replace("name = ", "nmae = ");
    let folder = project("typo", &bundle, &[]);
    let read = of_project(&folder.0).unwrap();
    assert_eq!(rules(&read.findings), [("bundle", Level::Error)]);
    let finding = &read.findings[0];
    assert_eq!(finding.place.as_ref().unwrap().line, 2);
    assert_eq!(finding.fix.as_deref(), Some("Did you mean `name`?"));
    let told = std::cell::RefCell::new(Vec::new());
    let say = |edit: &Edit| told.borrow_mut().push((edit.from.clone(), edit.to.clone()));
    assert_eq!(apply(&folder.0, &read.findings, &say).unwrap(), 1);
    assert_eq!(told.into_inner(), [("nmae".to_string(), "name".to_string())]);
    assert_eq!(of_project(&folder.0).unwrap().findings, []);
}

#[test]
fn a_literal_shown_as_data_is_advice_and_data_alone_is_not() {
    let main = "fn view() {\n    text(format!(\"Count: {}\", 1));\n    Text::data(\"{x}\");\n    \
                // Text::data(\"Words\")\n    Text::data(name);\n}\n\
                #[cfg(test)]\nmod tests {\n    Text::data(\"Words\");\n}\n";
    let folder = project("words", BUNDLE, &[("src/main.rs", main)]);
    let read = of_project(&folder.0).unwrap();
    assert_eq!(rules(&read.findings), [("words", Level::Advice)]);
    let place = read.findings[0].place.as_ref().unwrap();
    assert_eq!((place.line, read.findings[0].column), (2, Some(5)));
    assert_eq!(place.file, "src/main.rs");
}

#[test]
fn a_chart_without_words_is_advice_at_its_line() {
    let main = "fn view() {\n    let a = chart![line(x)]\n        .height(h);\n    \
                let b = chart![line(y)].height(h).describe(t!(\"b\"));\n    \
                let c = chart![line(z)];\n    c\n        .describe(t!(\"c\"));\n    \
                let d = chart![line(d)];\n    card(d.height(h)\n  .describe(t!(\"d\")));\n    \
                chart![line(w)]\n        // The unit.\n        .describe(t!(\"e\"));\n}\n";
    let folder = project("charts", BUNDLE, &[("src/main.rs", main)]);
    let read = of_project(&folder.0).unwrap();
    assert_eq!(rules(&read.findings), [("chart-words", Level::Advice)]);
    let place = read.findings[0].place.as_ref().unwrap();
    assert_eq!((place.line, read.findings[0].column), (2, Some(13)));
}

#[test]
fn a_command_that_loses_something_asks_or_can_be_undone() {
    let commands = "prefix = \"note\"\n[commands.delete]\nflags = [\"destructive\"]\n\
                    [commands.clear]\nflags = [\"destructive\"]\n\
                    [commands.wipe]\nflags = [\"destructive\", \"confirm\"]\n";
    let words = "note-delete = Delete\nnote-clear = Clear\n    .undo = Clear\nnote-wipe = Wipe\n";
    let folder = project(
        "destructive",
        BUNDLE,
        &[("commands/note.toml", commands), ("i18n/en-US/main.ftl", words)],
    );
    let read = of_project(&folder.0).unwrap();
    let told: Vec<&Finding> =
        read.findings.iter().filter(|finding| finding.rule == "destructive").collect();
    assert_eq!(told.len(), 1, "{:?}", read.findings);
    assert!(told[0].message.starts_with("`note.delete`"), "{}", told[0].message);
    let place = told[0].place.as_ref().unwrap();
    assert_eq!((place.file.as_str(), place.line), ("commands/note.toml", 2));
}

#[test]
fn a_translation_that_asks_for_more_than_english_is_an_error_and_a_missing_one_advice() {
    let folder = project(
        "languages",
        BUNDLE,
        &[
            ("i18n/en-US/main.ftl", "hello = Hi { $name }\nbye = Bye\n"),
            ("i18n/de-DE/main.ftl", "hello = Hallo { $who }\n"),
        ],
    );
    let read = of_project(&folder.0).unwrap();
    assert_eq!(rules(&read.findings), [("words", Level::Error), ("words", Level::Advice)]);
    assert!(read.findings[0].message.contains("`who`"), "{:?}", read.findings[0]);
    assert!(read.findings[1].message.contains("`bye`"), "{:?}", read.findings[1]);
}

#[test]
fn two_messages_with_one_key_are_told_and_are_an_error_where_they_differ() {
    let words = "save = Save\n# Beside a number\ntiles = tiles\nsave = Keep\ntiles = tiles\n";
    let folder = project("one-key", BUNDLE, &[("i18n/en-US/main.ftl", words)]);
    let read = of_project(&folder.0).unwrap();
    assert_eq!(rules(&read.findings), [("words", Level::Error), ("words", Level::Advice)]);
    let line = |at: usize| read.findings[at].place.as_ref().unwrap().line;
    assert_eq!((line(0), line(1)), (4, 5));
    let told = &read.findings[0].message;
    assert!(told.contains("`save` is another than the one at i18n/en-US/main.ftl:1"), "{told}");
}

#[test]
fn a_permission_the_code_uses_and_bundle_toml_does_not_ask_is_an_error_at_its_line() {
    let main = "fn run(cx: Cx) {\n    cx.notify(Note::new());\n}\n";
    let folder = project("notify", BUNDLE, &[("src/main.rs", main)]);
    let script = folder.0.join("program");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    let read = of_project(&folder.0).unwrap();
    let found = of_program(&read, Some(&script), None).unwrap();
    assert_eq!(rules(&found), [("permissions", Level::Error)]);
    assert_eq!(
        found[0].message,
        "the code shows notifications, and bundle.toml does not ask for them"
    );
    let place = found[0].place.as_ref().unwrap();
    assert_eq!((place.line, found[0].code.as_deref()), (2, Some("cx.notify(Note::new());")));
    assert!(found[0].fix.as_ref().unwrap().contains("dukovo permissions add notifications"));

    let bundle = format!("{BUNDLE}[permissions]\nnotifications = \"Reminds you.\"\n");
    std::fs::write(folder.0.join("bundle.toml"), bundle).unwrap();
    let read = of_project(&folder.0).unwrap();
    assert_eq!(of_program(&read, Some(&script), None).unwrap(), []);
}

#[test]
fn an_app_with_web_pages_says_so_in_bundle_toml() {
    let main = "fn new() {\n    WebPage::open(WebSource::url(\"https://example.org\"));\n}\n";
    let folder = project("web", BUNDLE, &[("src/main.rs", main)]);
    let script = folder.0.join("program");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    let read = of_project(&folder.0).unwrap();
    let found = of_program(&read, Some(&script), None).unwrap();
    assert_eq!(rules(&found), [("web-pages", Level::Error)]);
    assert_eq!(found[0].place.as_ref().unwrap().line, 2);
    let fix = found[0].fix.as_ref().unwrap().lines().last().unwrap().to_owned();

    std::fs::write(folder.0.join("bundle.toml"), format!("{BUNDLE}{fix}\n")).unwrap();
    let read = of_project(&folder.0).unwrap();
    assert_eq!(of_program(&read, Some(&script), None).unwrap(), []);
}

#[test]
fn an_apps_own_pages_go_into_its_bundle() {
    let main = "fn new() {\n    WebPage::open(WebSource::asset(\"index.html\"));\n}\n";
    let bundle =
        format!("{BUNDLE}uses = [{{ interface = \"dukovo.web/1\", need = \"required\" }}]\n");
    let folder = project("own-pages", &bundle, &[("src/main.rs", main)]);
    let script = folder.0.join("program");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    let read = of_project(&folder.0).unwrap();
    let found = of_program(&read, Some(&script), None).unwrap();
    assert_eq!(rules(&found), [("web-folder", Level::Error)]);
    assert_eq!(found[0].place.as_ref().unwrap().line, 2);

    std::fs::create_dir(folder.0.join("web")).unwrap();
    std::fs::write(folder.0.join("web/index.html"), "<p>One</p>").unwrap();
    let whole = format!("{bundle}[files]\nfolders = [\"web\"]\n");
    std::fs::write(folder.0.join("bundle.toml"), whole).unwrap();
    let read = of_project(&folder.0).unwrap();
    assert_eq!(of_program(&read, Some(&script), None).unwrap(), []);
}

#[test]
fn what_a_program_with_names_uses_is_what_its_names_say() {
    let folder = project("named", BUNDLE, &[("src/main.rs", "a.notify(1);\n")]);
    let project = Project::read(&folder.0).unwrap();
    let sources = sources(&folder.0).unwrap();
    let mut facts = Facts { named: true, ..Facts::default() };
    let mut found = Vec::new();
    permissions(&project, &facts, &sources, &mut found);
    assert_eq!(found, [], "a `notify` of the app's own is no notification");
    facts.uses.insert(Use::NetworkListen);
    permissions(&project, &facts, &sources, &mut found);
    assert_eq!(rules(&found), [("permissions", Level::Error)]);
    assert_eq!(found[0].place, None, "a library's use has no line in the app");
}

fn manifest(version: &str, list: &str) -> String {
    format!("{{\"version\": \"{version}\", \"actions\": {{\"list\": [{list}]}}}}")
}

fn command(id: &str, properties: &str, required: &str) -> String {
    format!(
        "{{\"id\": \"{id}\", \"input_schema\": {{\"type\": \"object\", \
         \"properties\": {{{properties}}}, \"required\": [{required}]}}}}"
    )
}

#[test]
fn a_command_that_is_gone_or_takes_something_else_needs_a_new_major_version() {
    let before = manifest(
        "1.2.0",
        &[
            command("a", "\"x\": {\"type\": \"string\", \"description\": \"d\"}", ""),
            command("b", "\"x\": {\"type\": \"string\"}", ""),
            command("c", "", ""),
            command("d", "", ""),
        ]
        .join(","),
    );
    let now = [
        command("a", "\"x\": {\"type\": \"string\", \"description\": \"other words\"}", ""),
        command("b", "\"x\": {\"type\": \"integer\"}", ""),
        command("d", "\"y\": {\"type\": \"string\"}", "\"y\""),
        command("e", "", ""),
    ]
    .join(",");
    let mut found = Vec::new();
    taken_away(&before, &manifest("1.3.0", &now), &mut found);
    let messages: Vec<&str> = found.iter().map(|finding| finding.message.as_str()).collect();
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(messages[0].contains("`b`") && messages[0].contains("something else as `x`"));
    assert!(messages[1].contains("`c`") && messages[1].contains("is gone"));
    assert!(messages[2].contains("`d`") && messages[2].contains("needs `y`"));
    found.clear();
    taken_away(&before, &manifest("2.0.0", &now), &mut found);
    assert_eq!(found, []);
}

#[test]
fn fix_changes_the_word_that_is_wrong_and_no_other() {
    let place = |text: &str, line, column, from: &str| {
        let at = At { line, column };
        let edit = Edit { file: bundle::FILE.into(), at, from: from.into(), to: "X".into() };
        place_of(text, &edit)
    };
    // A person's own words before the key, the last part of a dotted key, and
    // a value, whose place is its key's.
    let words = "# nead\nx = { why = \"a nead of it\", nead = \"optional\" }\n";
    let key = words.rfind("nead").unwrap();
    let column = words.lines().nth(1).unwrap().rfind("nead").unwrap() + 1;
    assert_eq!(place(words, 2, column, "nead"), Some(key..key + 4));
    assert_eq!(place("network.outbond = \"w\"\n", 1, 9, "network.outbond"), Some(0..15));
    assert_eq!(place("kind = \"in\" # in\n", 1, 1, "in"), Some(8..10));
    assert_eq!(place("names = 1\n", 1, 1, "name"), None, "a part of a word is no word");
    assert_eq!(place("a = 1\n", 7, 1, "a"), None);
}

#[test]
fn what_is_cut_of_many_findings_is_never_an_error() {
    let advice = || Finding::new(Level::Advice, "words", "advice");
    let mut findings: Vec<Finding> = (0..2 * FINDINGS_MAX).map(|_| advice()).collect();
    findings.push(Finding::new(Level::Error, "words", "error"));
    cut(&mut findings);
    assert_eq!((findings.len(), errors(&findings)), (FINDINGS_MAX, 1));
}

#[test]
fn what_the_packing_would_refuse_is_an_error_at_its_place() {
    let bundle = BUNDLE.replace("accessories-calculator", "icon.png");
    let bundle = format!("{bundle}[files]\nfolders = [\"art\"]\n");
    let folder = project("files", &bundle, &[("icon.png", "no picture")]);
    let found = || of_project(&folder.0).unwrap().findings;
    let findings = found();
    assert_eq!(rules(&findings), [("files", Level::Error)]);
    assert_eq!(findings[0].message, "icon.png: it is no PNG picture");
    std::fs::write(folder.0.join("icon.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
    let findings = found();
    assert_eq!(rules(&findings), [("files", Level::Error)]);
    let place = findings[0].place.as_ref().unwrap();
    assert_eq!((place.file.as_str(), place.line), (bundle::FILE, 6), "{}", findings[0].message);
    std::fs::create_dir(folder.0.join("art")).unwrap();
    assert_eq!(found(), []);

    // An icon by name is looked for once the SDK is here.
    std::fs::write(folder.0.join(bundle::FILE), BUNDLE).unwrap();
    let project = of_project(&folder.0).unwrap().project.unwrap();
    let finding = of_icon(&project, &folder.0).unwrap();
    assert_eq!((&*finding.rule, finding.place.unwrap().line), ("icon", 3));
    std::fs::write(folder.0.join("accessories-calculator.svg"), "<svg/>").unwrap();
    assert_eq!(of_icon(&project, &folder.0), None);
}

#[test]
fn what_is_no_font_in_a_bundle_of_fonts_is_an_error_for_each_file() {
    let bundle = "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\n\
                  sdk = \"1.1\"\n[fonts]\nfolder = \"fonts\"\n";
    let files = [("fonts/Cut.ttf", "OTTO"), ("fonts/Web.woff", "wOFF"), ("fonts/OFL.txt", "OFL")];
    let project = project("fonts", bundle, &files);
    let mut findings = of_project(&project.0).unwrap().findings;
    findings.sort_by(|a, b| a.message.cmp(&b.message));
    assert_eq!(rules(&findings), [("fonts", Level::Error); 2], "{findings:?}");
    assert!(findings[0].message.starts_with("fonts/Cut.ttf: it is no font"), "{findings:?}");
    assert!(findings[1].message.starts_with("fonts/Web.woff: "), "{findings:?}");
}

#[test]
fn an_error_of_a_project_is_where_a_person_can_mend_it() {
    let folder = project("places", BUNDLE, &[]);
    let found = |path: &str, text: &str| {
        std::fs::write(folder.0.join(path), text).unwrap();
        let findings = of_project(&folder.0).unwrap().findings;
        let first = &findings[0];
        let place = first.place.clone().unwrap();
        (first.rule.to_string(), place.file, place.line, first.column, first.code.clone().unwrap())
    };
    let cargo = "[package]\nname = \"counter\"\nversion = \"0.2.0\"\nhomepage = \"http://a.org\"\n";
    let expected = (
        "manifest".to_string(),
        "Cargo.toml".into(),
        4,
        Some(1),
        "homepage = \"http://a.org\"".into(),
    );
    assert_eq!(found("Cargo.toml", cargo), expected);
    let expected =
        ("project".to_string(), "Cargo.toml".into(), 2, Some(16), "name = \"counter".into());
    assert_eq!(found("Cargo.toml", "[package]\nname = \"counter\nversion = \"1.0.0\"\n"), expected);
    std::fs::write(folder.0.join("Cargo.toml"), cargo.replace("http:", "https:")).unwrap();
    let no_sdk = BUNDLE.replace("sdk = \"1.1\"\n", "");
    let expected = (
        "bundle".to_string(),
        "bundle.toml".into(),
        1,
        Some(1),
        "id = \"org.example.counter\"".into(),
    );
    assert_eq!(found("bundle.toml", &no_sdk), expected);
    let findings = of_project(&folder.0).unwrap().findings;
    assert!(findings[0].fix.as_ref().unwrap().contains("sdk = \""), "{findings:?}");
}

#[test]
fn a_version_beside_cargos_is_advice_as_nothing_reads_it() {
    let folder = project("version", &format!("{BUNDLE}version = \"9.0.0\"\n"), &[]);
    let findings = of_project(&folder.0).unwrap().findings;
    assert_eq!(rules(&findings), [("project", Level::Advice)]);
    assert_eq!(findings[0].place.as_ref().unwrap().line, 5);
}

#[test]
fn fix_takes_away_the_line_of_a_version_that_nothing_reads() {
    let bundle = BUNDLE.replace("icon =", "version = \"9.0.0\"\nicon =");
    let folder = project("version-line", &bundle, &[]);
    let findings = of_project(&folder.0).unwrap().findings;
    assert_eq!(apply(&folder.0, &findings, &|_| ()).unwrap(), 1);
    assert_eq!(std::fs::read_to_string(folder.0.join("bundle.toml")).unwrap(), BUNDLE);

    let crlf = |text: &str| text.replace('\n', "\r\n");
    let folder = project("version-crlf", &crlf(&bundle), &[]);
    let findings = of_project(&folder.0).unwrap().findings;
    assert_eq!(apply(&folder.0, &findings, &|_| ()).unwrap(), 1);
    assert_eq!(std::fs::read_to_string(folder.0.join("bundle.toml")).unwrap(), crlf(BUNDLE));

    let no_edit = |name: &str, line: &str, why: &str| {
        let folder = project(name, &BUNDLE.replace("icon =", &format!("{line}\nicon =")), &[]);
        let findings = of_project(&folder.0).unwrap().findings;
        assert_eq!((findings.len(), &findings[0].edit), (1, &None), "{why}");
    };
    no_edit("version-word", "version = \"9.0.0\" # as the web site", "the comment is somebody's");
    no_edit("version-long", "version = \"\"\"\n9.0.0\"\"\"", "the rest of it would stay");
}

#[cfg(unix)]
#[test]
fn fix_changes_no_file_through_a_link_and_leaves_the_link() {
    let shared = BUNDLE.replace("name = ", "nmae = ");
    let folder = project("link", "", &[("shared.toml", &shared)]);
    let path = folder.0.join("bundle.toml");
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("shared.toml", &path).unwrap();
    let findings = of_project(&folder.0).unwrap().findings;
    assert!(findings[0].edit.is_some());
    assert_eq!(apply(&folder.0, &findings, &|_| panic!("it is said")).unwrap(), 0);
    assert!(path.is_symlink());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), shared);
}

#[test]
fn fix_makes_no_key_that_is_there_already() {
    let folder = project("twice", &format!("{BUNDLE}nmae = \"Clock\"\n"), &[]);
    let findings = of_project(&folder.0).unwrap().findings;
    assert_eq!(rules(&findings), [("bundle", Level::Error)]);
    assert_eq!(findings[0].fix.as_deref(), Some("Did you mean `name`?"));
    assert_eq!(findings[0].edit, None);
}

#[test]
fn a_finding_is_shown_without_what_would_steer_the_terminal() {
    let folder = project("steer", BUNDLE, &[]);
    let env = Env {
        say: crate::say::Say::uncolored(crate::say::Form::Lines),
        home: crate::home::Home::in_folder(&folder.0),
        here: folder.0.clone(),
        package: None,
        confined: None,
    };
    let place = Place::new(&Path::new("src").join("a\x1b[2J.rs"), 3);
    let finding = Finding::new(Level::Advice, "words", "it says \x07")
        .at(place)
        .fixed_by("Take it away:\n\x1b]0;b");
    let wanted = "advice[words]: it says  \n  src/a [2J.rs:3\n  Take it away:\n   ]0;b";
    assert_eq!(shown(&env, &finding), wanted);
}

#[test]
fn a_damaged_fluent_file_is_said_once_at_its_line() {
    let words = "app-name = Counter\n\n= x\n";
    let folder = project("fluent", BUNDLE, &[("i18n/en-US/main.ftl", words)]);
    let findings = of_project(&folder.0).unwrap().findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    let place = findings[0].place.as_ref().unwrap();
    assert_eq!((place.file.as_str(), place.line), ("i18n/en-US/main.ftl", 3));
}

#[test]
fn commands_that_nothing_answers_are_an_error_in_every_kind_but_an_app() {
    let group = "prefix = \"counter\"\n\n[commands.add]\ndescription = \"Counts.\"\n";
    let of = |kind: &str, files: &[(&str, &str)]| {
        let bundle = format!("{BUNDLE}kind = \"{kind}\"\n");
        let folder = project(&format!("answers-{kind}-{}", files.len()), &bundle, files);
        let findings = of_project(&folder.0).unwrap().findings;
        findings.into_iter().find(|finding| finding.rule == "unanswered")
    };
    let commands = [("commands/counter.toml", group)];
    assert_eq!(of("app", &commands), None);
    for kind in ["command", "service", "files"] {
        assert_eq!(of(kind, &[]), None, "{kind}");
        let finding = of(kind, &commands).unwrap();
        assert_eq!(finding.level, Level::Error);
        assert!(finding.message.ends_with(&format!("the kind `{kind}`")), "{finding:?}");
        assert_eq!(finding.place.unwrap().file, "commands/counter.toml");
    }
}

#[test]
fn a_shortcut_used_twice_is_advice_and_a_prefix_used_twice_an_error() {
    let group = |prefix: &str, command: &str| {
        format!(
            "prefix = \"{prefix}\"\n\n[commands.{command}]\ndescription = \"Counts.\"\n\
             shortcut = [\"Ctrl+J\"]\n"
        )
    };
    let of = |name: &str, file: &str, second: &str| {
        let files = [("commands/counter.toml", group("counter", "one")), (file, second.into())];
        let files: Vec<_> = files.iter().map(|(path, text)| (*path, text.as_str())).collect();
        let folder = project(name, BUNDLE, &files);
        of_project(&folder.0).unwrap().findings
    };
    let has = |findings: &[Finding], rule: &str, level: Level| {
        assert!(rules(findings).contains(&(rule, level)), "{findings:?}");
    };
    has(
        &of("shortcut", "commands/note.toml", &group("note", "two")),
        "shortcut-shared",
        Level::Advice,
    );
    has(
        &of("prefix", "commands/other.toml", &group("counter", "two")),
        "folder-file",
        Level::Error,
    );
}

#[test]
fn a_message_has_no_control_characters_of_what_it_names() {
    let finding = Finding::new(Level::Error, "files", "a\x1b[31m\nb");
    assert_eq!(finding.message, "a [31m b");
}

#[test]
fn sarif_names_a_file_by_its_uri_in_the_repository() {
    assert_eq!(uri("src/main.rs"), "src/main.rs");
    assert_eq!(uri("my app/ä#1%.rs"), "my%20app/%C3%A4%231%25.rs");
    let folder = project("repository", BUNDLE, &[(".git/HEAD", ""), ("apps/a/bundle.toml", "")]);
    assert_eq!(in_repository(&folder.0.join("apps/a")), "apps/a/");
    assert_eq!(in_repository(&folder.0), "");
    assert_eq!(within("apps/a/", "src/main.rs"), "apps/a/src/main.rs");
    assert_eq!(within("apps/a/", "../../widgets/src/lib.rs"), "widgets/src/lib.rs");
}

#[test]
fn what_a_preview_shows_says_where_in_sarif_and_to_a_program() {
    let mut finding = Finding::new(Level::Error, "contrast", "the words are faint");
    finding.shows = Some(Shows {
        previews: vec!["Empty".into()],
        variants: vec!["light".into()],
        words: "Seen in \"Empty\", in light.".into(),
    });
    let object = finding.object();
    assert_eq!((&object["previews"], &object["variants"]), (&json!(["Empty"]), &json!(["light"])));
    let log = sarif(&[finding], "");
    let text = &log["runs"][0]["results"][0]["message"]["text"];
    assert_eq!(text, "the words are faint. Seen in \"Empty\", in light.");
}

#[test]
fn a_check_without_errors_says_in_how_many_previews() {
    assert_eq!(outcome(0, 14), "nothing found in 14 previews");
    assert_eq!(outcome(2, 1), "no errors in 1 preview, 2 to think about");
    assert_eq!(outcome(0, 0), "nothing found");
}

#[test]
fn sarif_names_each_rule_file_and_line() {
    let mut finding = Finding::new(Level::Advice, "words", "untranslated")
        .at(Place::new(&Path::new("src").join("main.rs"), 3));
    finding.column = Some(7);
    let log = sarif(&[finding, Finding::new(Level::Error, "manifest", "no name")], "a/");
    assert_eq!(log["version"], "2.1.0");
    let results = &log["runs"][0]["results"];
    assert_eq!(results[0]["level"], "note");
    let location = &results[0]["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], "a/src/main.rs");
    assert_eq!(location["region"], json!({ "startLine": 3, "startColumn": 7 }));
    assert_eq!(results[1]["level"], "error");
    // A code host takes no result that is nowhere.
    let location = &results[1]["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], "a/bundle.toml");
    assert_eq!(location["region"], json!({ "startLine": 1 }));
    assert_eq!(log["runs"][0]["columnKind"], "unicodeCodePoints");
    assert_eq!(log["runs"][0]["tool"]["driver"]["rules"][0]["id"], "manifest");
}

#[test]
fn a_check_that_ends_early_writes_what_it_found_over_the_last_ones_sarif() {
    let folder = project("sarif-early", BUNDLE, &[("found.sarif", "the last one's")]);
    // No text, which keeps the project from being read at all.
    std::fs::write(folder.0.join("bundle.toml"), b"\xff").unwrap();
    let env = Env {
        say: Say::uncolored(Form::Quiet),
        home: Home::in_folder(&folder.0),
        here: folder.0.clone(),
        package: None,
        confined: None,
    };
    let line = ["check", "--sarif", "found.sarif"].map(String::from);
    let given = cli::read(COMMANDS, &line).unwrap().1;
    assert!(check(&env, &given).is_err());
    let log = std::fs::read_to_string(folder.0.join("found.sarif")).unwrap();
    let log: Value = serde_json::from_str(&log).unwrap();
    assert_eq!(log["runs"][0]["results"], json!([]));
}

#[test]
fn a_command_of_the_code_that_the_folder_lacks_is_advice_and_a_private_one_there_is_not() {
    let commands = "prefix = \"counter\"\n[commands.reset]\nprivate = true\n";
    let old = "prefix = \"old\"\n[commands.go]\n";
    let files = [("commands/counter.toml", commands), ("commands/old.toml", old)];
    let folder = project("recorded", BUNDLE, &files);
    let project = Project::read(&folder.0).unwrap();
    let mut facts = Facts::default();
    facts.commands.insert(("counter".into(), "counter.reset".into()));
    facts.commands.insert(("counter".into(), "counter.add".into()));
    facts.commands.insert(("library".into(), "chat.send".into()));
    let mut found = Vec::new();
    recorded(&project, &facts, &mut found).unwrap();
    assert_eq!(rules(&found), [("commands-folder", Level::Advice)]);
    assert!(found[0].message.contains("`counter.add`"), "{:?}", found[0]);

    // DukUI's program says all it declares, and what is there beside that is
    // of commands that were taken away.
    facts.dukui = Some("1.0.0".into());
    let part = ("counter".to_string(), "commands counter".to_string());
    facts.offers.insert(part, "0f".into());
    let mut found = Vec::new();
    recorded(&project, &facts, &mut found).unwrap();
    assert_eq!(
        rules(&found),
        [("commands-folder", Level::Advice), ("commands-folder", Level::Error)]
    );
    assert_eq!(found[1].place.as_ref().unwrap().file, "commands/old.toml");
}

#[test]
fn commands_of_another_package_of_the_workspace_are_said_to_be_offered_to_nobody() {
    let core = "[package]\nname = \"counter-core\"\n";
    let folder = project(
        "library",
        BUNDLE,
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"core\"]\n[package]\nname = \"counter\"\n\
           version = \"0.2.0\"\nedition = \"2024\"\n",
            ),
            ("core/Cargo.toml", core),
        ],
    );
    let read = of_project(&folder.0).unwrap();
    let mut facts = Facts::default();
    for (package, id) in [("counter-core", "note.add"), ("counter-core", "note.go"), ("kit", "a.b")]
    {
        facts.commands.insert((package.into(), id.into()));
    }
    let mut findings = Vec::new();
    recorded(read.project.as_ref().unwrap(), &facts, &mut findings).unwrap();
    assert_eq!(rules(&findings), [("commands-folder", Level::Advice)]);
    assert!(findings[0].message.contains("counter-core"), "{}", findings[0].message);
}

#[test]
fn a_folder_that_is_not_as_the_packed_program_keeps_it_from_being_packed() {
    let note = "format = 1\nprefix = \"note\"\n[commands.add]\n[commands.gone]\n\
                [internal.load]\n";
    let folder = project("packed", BUNDLE, &[("commands/note.toml", note)]);
    let read = of_project(&folder.0).unwrap();
    let mut facts = Facts { dukui: Some("1".into()), ..Facts::default() };
    for id in ["note.add", "note.extra"] {
        facts.commands.insert(("counter".into(), id.into()));
    }
    let findings = unlike_packed(read.project.as_ref().unwrap(), &facts).unwrap();
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(findings[0].message.contains("`note.gone`"), "{}", findings[0].message);
    assert!(findings[1].message.contains("`note.extra`"), "{}", findings[1].message);
}

/// A command of the folder whose description is longer than one may be.
fn too_long() -> String {
    let long = "Adds a note. ".repeat(200);
    format!("format = 1\nprefix = \"note\"\n\n[commands.add]\ndescription = \"{long}\"\n")
}

#[test]
fn an_error_of_the_commands_folder_alone_is_mended_from_the_code_before_it_stops() {
    let folder = project("mend", BUNDLE, &[("commands/note.toml", &too_long())]);
    let env = Env {
        say: crate::say::Say::uncolored(crate::say::Form::Quiet),
        home: crate::home::Home::in_folder(&folder.0),
        here: folder.0.clone(),
        package: None,
        confined: None,
    };
    let mut read = of_project(&folder.0).unwrap();
    assert!(read.is_of_folder_alone(), "{:?}", read.findings);
    pack::stop_before_build(&env, &read, pack::For::Run, true).unwrap();
    let why = pack::stop_before_build(&env, &read, pack::For::Run, false).unwrap_err();
    assert!(why.hint.unwrap().contains("dukovo test"));

    let short = too_long().replace(&"Adds a note. ".repeat(200), "Adds a note.");
    pack::read_again(&folder.0, &mut read, |_| {
        std::fs::write(folder.0.join("commands/note.toml"), short).unwrap();
        Ok(true)
    })
    .unwrap();
    assert_eq!(errors(&read.findings), 0, "{:?}", read.findings);

    std::fs::write(folder.0.join("commands/note.toml"), too_long()).unwrap();
    std::fs::write(folder.0.join("bundle.toml"), format!("{BUNDLE}icno = 1\n")).unwrap();
    let read = of_project(&folder.0).unwrap();
    assert!(!read.is_of_folder_alone(), "another error stops at once");
}
