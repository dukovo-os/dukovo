// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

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
    findings.iter().map(|finding| (finding.rule, finding.level)).collect()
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
    assert_eq!(apply(&folder.0, &read.findings).unwrap(), 1);
    assert_eq!(of_project(&folder.0).unwrap().findings, []);
}

#[test]
fn a_literal_shown_as_data_is_advice_and_data_alone_is_not() {
    let main = "fn view() {\n    text(format!(\"Count: {}\", 1));\n    Text::data(\"{x}\");\n    \
                // Text::data(\"Words\")\n    Text::data(name);\n}\n";
    let folder = project("words", BUNDLE, &[("src/main.rs", main)]);
    let read = of_project(&folder.0).unwrap();
    assert_eq!(rules(&read.findings), [("words", Level::Advice)]);
    let place = read.findings[0].place.as_ref().unwrap();
    assert_eq!((place.line, place.column), (2, Some(5)));
    assert_eq!(place.file, Path::new("src").join("main.rs"));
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
        "the code shows notifications, and bundle.toml does not ask for it"
    );
    let place = found[0].place.as_ref().unwrap();
    assert_eq!((place.line, place.code.as_deref()), (2, Some("cx.notify(Note::new());")));
    assert!(found[0].fix.as_ref().unwrap().contains("dukovo permissions add notifications"));

    let bundle = format!("{BUNDLE}[permissions]\nnotifications = \"Reminds you.\"\n");
    std::fs::write(folder.0.join("bundle.toml"), bundle).unwrap();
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
fn sarif_names_each_rule_file_and_line() {
    let finding = Finding::new(Level::Advice, "words", "untranslated").at(Place {
        file: Path::new("src").join("main.rs"),
        line: 3,
        column: Some(7),
        code: None,
    });
    let log = sarif(&[finding, Finding::new(Level::Error, "manifest", "no name")]);
    assert_eq!(log["version"], "2.1.0");
    let results = &log["runs"][0]["results"];
    assert_eq!(results[0]["level"], "note");
    let location = &results[0]["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], "src/main.rs");
    assert_eq!(location["region"], json!({ "startLine": 3, "startColumn": 7 }));
    assert_eq!(results[1]["level"], "error");
    assert!(results[1].get("locations").is_none());
    assert_eq!(log["runs"][0]["tool"]["driver"]["rules"][0]["id"], "manifest");
}

#[test]
fn a_command_of_the_code_that_the_folder_lacks_is_advice_and_a_private_one_there_is_not() {
    let commands = "prefix = \"counter\"\n[commands.reset]\nprivate = true\n";
    let folder = project("recorded", BUNDLE, &[("commands/counter.toml", commands)]);
    let project = Project::read(&folder.0).unwrap();
    let mut facts = Facts::default();
    facts.commands.insert(("counter".into(), "counter.reset".into()));
    facts.commands.insert(("counter".into(), "counter.add".into()));
    facts.commands.insert(("library".into(), "chat.send".into()));
    let mut found = Vec::new();
    recorded(&project, &facts, &mut found).unwrap();
    assert_eq!(rules(&found), [("commands", Level::Advice)]);
    assert!(found[0].message.contains("`counter.add`"), "{:?}", found[0]);
}
