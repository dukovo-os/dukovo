// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::time::Duration;

use super::*;

/// The lines of an app's `src/main.rs`: a preview, a function that lets a
/// rule through, and one that does not.
const MAIN: &str = "#[dukui::preview]
fn empty() -> App { app() }

#[dukui::allow(contrast, reason = \"the logo\")]
fn logo() -> Label {
    label(NAME)
}

fn bar() -> Bar {
    button(t!(\"new\"))
}
";
/// The line of [`MAIN`] with the logo's words.
const LOGO: u32 = 6;
/// The line of [`MAIN`] with the button.
const BUTTON: u32 = 10;

/// A workspace at the root of nowhere, whose app is in `notes/`.
fn files(folder: &Path) -> Files<'_> {
    let source = Source { file: Path::new("src").join("main.rs"), text: MAIN.into() };
    Files::new(folder, folder.parent().unwrap(), vec![source])
}

fn folder() -> PathBuf {
    std::env::temp_dir().join("dukovo-previews-nowhere").join("notes")
}

fn wrong(rule: &str, level: report::Level, made: Option<(&str, u32)>) -> report::Finding {
    let made = made.map(|(file, line)| (file.split('/').collect(), line));
    let (what, short) = (format!("a {rule} mistake"), "a mistake".into());
    report::Finding { rule: rule.into(), level, what, short, place: None, made }
}

fn error(rule: &str, line: u32) -> report::Finding {
    wrong(rule, report::Level::Error, Some(("notes/src/main.rs", line)))
}

/// What the preview `name` answers when `findings` has what is wrong in some
/// variants, and `failed` why it does not show in some.
fn answer(name: &str, findings: &[(&str, report::Finding)], failed: &[(&str, &str)]) -> Answer {
    let seen = looks(&BTreeSet::new()).into_iter().map(|look| {
        let variant = look.variant.name;
        let of = findings.iter().filter(|(of, _)| *of == variant);
        let why = failed.iter().find(|(of, _)| *of == variant);
        Seen {
            picture: None,
            findings: of.map(|(_, finding)| finding.clone()).collect(),
            failed: why.map(|(_, why)| (*why).to_string()),
            variant,
            opened: Duration::from_millis(12),
        }
    });
    let preview = Listed {
        test: format!("{name}::dukui_preview"),
        name: name.into(),
        file: ["notes", "src", "main.rs"].iter().collect(),
        line: 1,
        golden: false,
    };
    Answer { preview, seen: seen.collect() }
}

/// What is found, but for the logo's rule, which most of these do not show.
fn found_of(answers: &[Answer]) -> Vec<Finding> {
    let mut found = found(&mut files(&folder()), &looks(&BTreeSet::new()), answers);
    found.retain(|finding| finding.rule != "unused-allow");
    found
}

#[test]
fn the_same_line_is_one_finding_that_names_its_previews_and_variants() {
    let button = || error("cut-words", BUTTON);
    let answers = [
        answer("Empty", &[("text-200", button()), ("narrow", button())], &[]),
        answer("Many", &[("narrow", button()), ("narrow", button())], &[]),
    ];
    let [finding] = &found_of(&answers)[..] else { panic!("one line, one finding") };
    assert_eq!((&*finding.rule, finding.level), ("cut-words", Level::Error));
    assert_eq!(finding.place, Some(Place { file: "src/main.rs".into(), line: BUTTON }));
    assert_eq!(finding.code.as_deref(), Some("button(t!(\"new\"))"));
    let shows = finding.shows.as_ref().unwrap();
    assert_eq!(shows.previews, ["Empty", "Many"]);
    assert_eq!(shows.variants, ["text-200", "narrow"]);
    let words = "Seen 2 times in \"Empty\" and \"Many\", with text at 200 percent and 400 points \
                 wide.";
    assert_eq!(shows.words, words);
}

#[test]
fn two_rules_and_two_lines_are_findings_of_their_own_by_their_places() {
    let answers = [answer(
        "Empty",
        &[
            ("dark", error("overlap", BUTTON)),
            ("dark", error("contrast", BUTTON)),
            ("dark", error("overlap", LOGO)),
        ],
        &[],
    )];
    let found = found_of(&answers);
    let found: Vec<_> = found.iter().map(|f| (f.place.as_ref().unwrap().line, &*f.rule)).collect();
    assert_eq!(found, [(LOGO, "overlap"), (BUTTON, "contrast"), (BUTTON, "overlap")]);
}

#[test]
fn a_finding_that_is_an_error_in_one_variant_is_one_and_says_that_one() {
    let advice = wrong("contrast", report::Level::Advice, Some(("notes/src/main.rs", BUTTON)));
    let worst =
        report::Finding { what: "it is as good as gone".into(), ..error("contrast", BUTTON) };
    let answers =
        [answer("Empty", &[("dark", advice.clone()), ("light", worst), ("narrow", advice)], &[])];
    let [finding] = &found_of(&answers)[..] else { panic!("one line, one finding") };
    assert_eq!((finding.level, &*finding.message), (Level::Error, "it is as good as gone"));
}

#[test]
fn what_is_wrong_everywhere_says_so() {
    let looks = looks(&BTreeSet::new());
    let all: Vec<_> =
        looks.iter().map(|look| (&*look.variant.name, error("nameless", BUTTON))).collect();
    let answers = ["A", "B", "C", "D", "E"].map(|name| answer(name, &all, &[]));
    let found = found_of(&answers);
    let words = &found[0].shows.as_ref().unwrap().words;
    assert_eq!(words, "Seen in \"A\", \"B\", \"C\" and 2 more previews, in every variant.");
}

#[test]
fn a_rule_is_let_through_where_its_function_allows_it_and_nowhere_else() {
    let all = |answers: &[Answer]| {
        let found = found(&mut files(&folder()), &looks(&BTreeSet::new()), answers);
        found
            .iter()
            .map(|f| (f.place.as_ref().unwrap().line, f.rule.to_string()))
            .collect::<Vec<_>>()
    };
    let logo = [("light", error("contrast", LOGO)), ("dark", error("contrast", BUTTON))];
    let of_button = (BUTTON, "contrast".to_string());
    assert_eq!(all(&[answer("Empty", &logo, &[])]), [of_button]);
    // It is worth a word once nothing breaks the rule there, which nobody
    // knows of a preview that does not show.
    assert_eq!(all(&[answer("Empty", &[], &[])]), [(4, "unused-allow".to_string())]);
    let ended = all(&[answer("Empty", &[], &[("dark", "it ended")])]);
    assert_eq!(ended, [(1, "previews".to_string())]);
}

#[test]
fn what_no_line_of_the_app_made_is_at_its_preview() {
    let of_window = wrong("restless", report::Level::Error, None);
    let of_library = wrong("overlap", report::Level::Error, Some(("/registry/x/src/lib.rs", 9)));
    let answers = [answer(
        "Empty",
        &[("dark", of_window.clone()), ("light", of_window), ("dark", of_library)],
        &[],
    )];
    let found = found_of(&answers);
    let found: Vec<_> = found.iter().map(|f| (&*f.rule, f.place.clone().unwrap())).collect();
    let preview = Place { file: "src/main.rs".into(), line: 1 };
    assert_eq!(found, [("overlap", preview.clone()), ("restless", preview)]);
}

#[test]
fn a_preview_in_no_file_of_the_developers_is_told_all_the_same() {
    let mut answer = answer("Empty", &[], &[("narrow", "it panicked")]);
    answer.preview.file = "/elsewhere/previews.rs".into();
    let [finding] = &found_of(&[answer])[..] else { panic!("it cannot be shown") };
    assert_eq!((&*finding.rule, &finding.place), (PREVIEWS, &None));
    assert_eq!(finding.shows.as_ref().unwrap().words, "Seen in \"Empty\", 400 points wide.");
}

#[test]
fn a_module_that_a_path_leads_to_is_the_file_it_is() {
    let of_logo = wrong("contrast", report::Level::Error, Some(("notes/src/ui/../main.rs", LOGO)));
    let answers = [answer("Empty", &[("dark", of_logo)], &[])];
    let found = found(&mut files(&folder()), &looks(&BTreeSet::new()), &answers);
    assert_eq!(found, [], "it is allowed there, and the line that does so is of use");
    let outside = Path::new("notes/../../other/src/lib.rs");
    assert!(files(&folder()).named(outside).is_none());
}

#[test]
fn a_finding_begins_with_the_preview_and_the_variant_that_it_tells_of() {
    let advice = wrong("cut-words", report::Level::Advice, Some(("notes/src/main.rs", BUTTON)));
    let answers = [
        answer("Empty", &[("dark", advice.clone()), ("light", advice.clone())], &[]),
        answer("Many", &[("dark", advice), ("text-200", error("cut-words", BUTTON))], &[]),
    ];
    let found = found_of(&answers);
    let shows = found[0].shows.as_ref().unwrap();
    assert_eq!(shows.previews, ["Many", "Empty"]);
    assert_eq!(shows.variants, ["text-200", "dark", "light"]);
}

#[test]
fn a_preview_that_ends_the_program_is_one_finding_whatever_that_wrote() {
    let ends = |thread: u32| {
        format!("it ended the program, which wrote last:\nthread 'Empty' ({thread}) has overflowed")
    };
    let (one, other) = (ends(11), ends(12));
    let answers = [answer("Empty", &[], &[("dark", &*one), ("light", &*other)])];
    let found = found_of(&answers);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].message.contains("thread 'Empty' (11)"), "{found:?}");
}

#[test]
fn an_exception_in_code_the_previews_may_lack_is_not_said_to_be_idle() {
    let folder = folder();
    let allows = "#[dukui::allow(overlap, reason = \"a badge\")]\nfn badge() {}\n";
    let idle = |before: &str| {
        let text = format!("{before}{allows}");
        let source = Source { file: Path::new("src").join("main.rs"), text };
        let mut files = Files::new(&folder, &folder, vec![source]);
        found(&mut files, &looks(&BTreeSet::new()), &[answer("Empty", &[], &[])]).len()
    };
    assert_eq!((idle(""), idle("#[cfg(target_os = \"radix\")]\n")), (1, 0));
}

#[test]
fn a_preview_in_two_programs_is_one_with_a_name_that_can_be_told() {
    let listed = |name: &str, line: u32| Listed { line, ..answer(name, &[], &[]).preview };
    let mut known = Known::new();
    let long = "x".repeat(NAME_MOST + 1);
    let mut library = vec![listed("a\x1b[2J", 1), listed(&long, 5), listed(&long, 5)];
    add_known(&mut library, &mut known);
    let names: Vec<_> = library.iter().map(|one| &*one.name).collect();
    assert_eq!(names, ["a [2J", &long[1..]]);
    let mut program = vec![listed(&long, 5), listed(&long, 9)];
    add_known(&mut program, &mut known);
    assert_eq!(program.iter().map(|one| one.line).collect::<Vec<_>>(), [9]);
}

#[test]
fn what_keeps_the_previews_from_being_built_is_at_its_place_in_the_developers_files() {
    let folder = folder();
    let workspace = folder.parent().unwrap().to_path_buf();
    let problem = |file: Option<PathBuf>| Problem {
        level: Matters::Error,
        code: None,
        message: "no `x` here".into(),
        file,
        line: 3,
        column: 5,
        text: "    x()".into(),
        marked: (4, 5),
        rendered: String::new(),
    };
    let of = |file: Option<PathBuf>| of_build(&folder, &workspace, &problem(file));
    let found = of(Some(workspace.join("widgets").join("lib.rs")));
    let place = Place { file: "../widgets/lib.rs".into(), line: 3 };
    assert_eq!(
        (found.place, found.column, found.code.as_deref()),
        (Some(place), Some(5), Some("x()"))
    );
    let elsewhere = std::env::temp_dir().join("registry").join("lib.rs");
    let found = of(Some(elsewhere.clone()));
    let wanted = format!("the previews do not build: {}:3: no `x` here", elsewhere.display());
    assert_eq!((found.message, found.place), (wanted, None));
    assert_eq!(of(None).message, "the previews do not build: no `x` here");
}

#[test]
fn an_app_that_ends_only_when_it_is_refused_breaks_that_rule() {
    let found = found_of(&[answer("Empty", &[], &[("refused", "src/net.rs:3: no network")])]);
    assert_eq!(&*found[0].rule, "refused");
    assert!(found[0].message.ends_with("asks for: src/net.rs:3: no network"), "{:?}", found[0]);

    let ended = [("dark", "it panicked"), ("refused", "it panicked")];
    let found = found_of(&[answer("Empty", &[], &ended)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].message, "the preview \"Empty\" cannot be shown: it panicked");
}

#[test]
fn a_file_of_another_package_of_the_workspace_is_reached_from_the_app() {
    let root = std::env::temp_dir().join(format!("dukovo-previews-{}", std::process::id()));
    let (app, library) = (root.join("notes"), root.join("widgets").join("src"));
    std::fs::create_dir_all(&library).unwrap();
    let text = "pub fn badge() -> Badge {\n    badge(3)\n}\n";
    std::fs::write(library.join("lib.rs"), text).unwrap();
    let made = wrong("overlap", report::Level::Error, Some(("widgets/src/lib.rs", 2)));
    let answers = [answer("Empty", &[("dark", made)], &[])];
    let found = found(&mut files(&app), &looks(&BTreeSet::new()), &answers);
    let _ = std::fs::remove_dir_all(&root);
    let place = found[0].place.clone().unwrap();
    assert_eq!((&*place.file, place.line), ("../widgets/src/lib.rs", 2));
    assert_eq!(found[0].code.as_deref(), Some("badge(3)"));
}

#[test]
fn each_language_is_a_variant_and_the_names_differ() {
    let languages = ["de-DE", "ar-EG"].map(String::from).into();
    let looks = looks(&languages);
    let names: BTreeSet<_> = looks.iter().map(|look| &*look.variant.name).collect();
    assert_eq!(names.len(), looks.len());
    let german = looks.iter().find(|look| look.variant.name == "de-DE").unwrap();
    assert_eq!((&*german.words, &*german.variant.shown.language), ("in de-DE", "de-DE"));
}

#[test]
fn a_preview_opens_in_the_shortest_time_it_took_and_one_that_fails_has_none() {
    let mut answer = answer("Empty", &[], &[]);
    for (seen, ms) in answer.seen.iter_mut().zip([90, 31, 44, 60, 70, 80, 99, 40]) {
        seen.opened = Duration::from_millis(ms);
    }
    let (test, taken) = opening(&answer).unwrap();
    assert_eq!((&*test, &*taken.name, taken.ms), ("Empty::dukui_preview", "Empty", 31));
    answer.seen[3].failed = Some("it ended".into());
    assert_eq!(opening(&answer), None);
}
