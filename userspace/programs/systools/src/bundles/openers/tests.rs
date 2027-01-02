// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::Arc;

use launchers::openers::app_of;

use super::*;
use crate::bundles::minisign::SecretKey;

fn key(n: u8) -> PublicKey {
    SecretKey::generate(&[n; 40]).unwrap().public()
}

/// The manifest of the bundle `id` with these `entries`.
fn manifest(id: &str, entries: &str) -> Manifest {
    let text = format!(
        r#"{{"manifest_version": 2, "id": "{id}", "name": "{id}", "summary": "Does things",
            "version": "1.0", "publisher": {{"name": "Example"}}, "license": "MIT",
            "requires_os": "1.0", "architectures": ["x86_64"],
            "programs": {{"app": {{"path": {{"x86_64": "bin/app"}}}}}},
            "entries": {entries}}}"#
    );
    manifest::bundle::from_json(&text).unwrap()
}

/// What the bundle `id`, signed by `key`, declares with these `entries`.
fn bundle_of(id: &str, key: PublicKey, entries: &str) -> Arc<Declared> {
    Arc::new(Declared::of(id, key, &manifest(id, entries), file_types::system()))
}

/// The same as `bundle`, run from its developer's folder.
fn in_folder(bundle: &Arc<Declared>) -> Arc<Declared> {
    Arc::new(Declared::clone(bundle).runs_from_folder())
}

/// A bundle with one launcher that opens `types`.
fn bundle(id: &str, types: &str) -> Arc<Declared> {
    bundle_of(
        id,
        key(1),
        &format!(
            r#"{{"launchers": [{{"id": "main", "program": "app"}}],
                "opens": [{{"types": [{types}], "role": "view"}}]}}"#
        ),
    )
}

/// nano, as the system has it.
fn system() -> Vec<App> {
    let opens = Opens {
        types: vec![manifest::bundle::opens::Opened("text/plain".into())],
        role: Some(Role::Edit),
        related: Vec::new(),
        schemes: Vec::new(),
        launcher: None,
    };
    vec![App::new(("nano".into(), "nano".into(), true), None, [&opens], file_types::system())]
}

/// The launchers that open `kind` for a file called `name`, the one that
/// opens it by itself with why.
fn opened(
    bundles: &[Arc<Declared>],
    (kind, name): (&str, &str),
    at: At,
    mine: &Choices,
    everyones: &Choices,
) -> Vec<String> {
    let system = system();
    let apps = Apps::new(file_types::system(), &system, bundles);
    let openers = apps.openers((kind, Some(name)), at, mine, everyones).unwrap();
    let said = |app: &Opener| match app.step {
        Some(step) => format!("{} {step:?}", app.launcher),
        None => app.launcher.clone(),
    };
    openers.apps.iter().map(said).collect()
}

fn on_desktop(bundles: &[Arc<Declared>], kind: &str) -> Vec<String> {
    opened(bundles, (kind, "file"), At::Desktop, &Choices::default(), &Choices::default())
}

/// The choices after `launcher` was chosen for each of `kinds`.
fn chosen(bundles: &[Arc<Declared>], launcher: &str, kinds: &[&str]) -> Choices {
    let system = system();
    let apps = Apps::new(file_types::system(), &system, bundles);
    let (mut choices, none) = (Choices::default(), Choices::default());
    for kind in kinds {
        let ToOpen { kind, app, .. } = apps.choice((kind, launcher), &none, &none).unwrap();
        choices.choose(&kind, app, 5).unwrap();
    }
    choices
}

#[test]
fn the_first_installed_opens_a_kind_and_no_later_one_takes_it_over() {
    let a = bundle("org.example.a", r#""image/png""#);
    let b = bundle("org.example.b", r#""image/png", "image/jpeg""#);
    let bundles = [a, b];
    assert_eq!(
        on_desktop(&bundles, "image/png"),
        ["org.example.a/main First", "org.example.b/main"]
    );
    assert_eq!(on_desktop(&bundles, "image/jpeg"), ["org.example.b/main First"]);
    assert_eq!(on_desktop(&bundles, "image/gif"), [""; 0]);
}

#[test]
fn of_the_systems_own_the_editor_of_a_text_goes_before_the_preview() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let (all, passed) = launchers::system_openers(&folder);
    assert!(passed.is_empty(), "{passed:?}");
    let system: Vec<App> = all
        .into_iter()
        .filter(|(_, opens)| !opens.is_empty())
        .map(|(system, opens)| {
            let l = system.launcher;
            App::new((l.id, l.name, l.terminal), None, &opens, file_types::system())
        })
        .collect();
    let none = Choices::default();
    let apps = Apps::new(file_types::system(), &system, &[] as &[Arc<Declared>]);
    let first = |kind: &str| {
        let openers = apps.openers((kind, None), At::Desktop, &none, &none).unwrap();
        openers.first().map(|app| app.launcher.clone())
    };
    for text in ["text/plain", "text/markdown", "application/json"] {
        assert_eq!(first(text).as_deref(), Some("text"), "{text}");
    }
    for shown in ["image/png", "application/zip"] {
        assert_eq!(first(shown).as_deref(), Some("preview"), "{shown}");
    }
}

#[test]
fn an_app_of_the_kind_itself_goes_before_one_of_what_it_is_a_kind_of() {
    let bundles = [
        bundle("org.example.any", r#""application/octet-stream""#),
        bundle("org.example.pictures", r#""image/*""#),
        bundle("org.example.png", r#""image/png""#),
    ];
    assert_eq!(
        on_desktop(&bundles, "image/png"),
        ["org.example.png/main First", "org.example.pictures/main", "org.example.any/main"]
    );
    assert_eq!(
        on_desktop(&bundles, "image/gif"),
        ["org.example.pictures/main First", "org.example.any/main"]
    );
    assert_eq!(on_desktop(&bundles, "application/zip"), ["org.example.any/main First"]);
}

#[test]
fn the_persons_choice_goes_first_then_an_administrators() {
    let bundles =
        ["org.example.a", "org.example.b", "org.example.c"].map(|id| bundle(id, r#""image/png""#));
    let b = chosen(&bundles, "org.example.b/main", &["image/png"]);
    let c = chosen(&bundles, "org.example.c/main", &["image/png"]);
    let none = Choices::default();
    let first = |mine: &Choices, everyones: &Choices| {
        opened(&bundles, ("image/png", "a.png"), At::Desktop, mine, everyones).swap_remove(0)
    };
    assert_eq!(first(&none, &none), "org.example.a/main First");
    assert_eq!(first(&none, &c), "org.example.c/main Everyone");
    assert_eq!(first(&b, &c), "org.example.b/main Person");
}

#[test]
fn a_choice_counts_only_for_the_app_that_was_chosen() {
    let png = r#""image/png""#;
    let bundles = [bundle("org.example.a", png), bundle("org.example.b", png)];
    let choices = chosen(&bundles, "org.example.b/main", &["image/png"]);
    let first = |bundles: &[Arc<Declared>]| {
        let none = Choices::default();
        opened(bundles, ("image/png", "a.png"), At::Desktop, &choices, &none).swap_remove(0)
    };
    assert_eq!(first(&bundles), "org.example.b/main Person");
    let a = || bundle("org.example.a", png);
    assert_eq!(first(&[a()]), "org.example.a/main First", "it was removed");
    let other = bundle("org.example.b", r#""image/gif""#);
    assert_eq!(first(&[a(), other]), "org.example.a/main First", "it no longer opens it");
    let entries = r#"{"launchers": [{"id": "main", "program": "app"}],
        "opens": [{"types": ["image/png"], "role": "view"}]}"#;
    let stranger = bundle_of("org.example.b", key(2), entries);
    assert_eq!(first(&[a(), stranger]), "org.example.a/main First", "another publisher's");
}

#[test]
fn a_terminals_program_opens_a_file_on_the_desktop_only_when_chosen() {
    let none = Choices::default();
    let open = |bundles: &[Arc<Declared>], at: At, mine: &Choices| {
        opened(bundles, ("text/x-python", "a.py"), at, mine, &none)
    };
    assert_eq!(open(&[], At::Desktop, &none), ["nano"]);
    let choices = chosen(&[], "nano", &["text/x-python"]);
    assert_eq!(open(&[], At::Desktop, &choices), ["nano Person"]);
    let editor = [bundle("org.example.editor", r#""text/plain""#)];
    assert_eq!(open(&editor, At::Desktop, &none), ["org.example.editor/main First", "nano"]);
    // There, no app that shows a window can.
    assert_eq!(open(&editor, At::Console, &none), ["nano System"]);
    let choices = chosen(&editor, "org.example.editor/main", &["text/x-python"]);
    assert_eq!(open(&editor, At::Console, &choices), ["nano System"]);
}

#[test]
fn links_go_by_their_scheme() {
    let entries = r#"{"launchers": [{"id": "main", "program": "app"}],
        "opens": [{"schemes": ["http", "https"]}, {"schemes": ["mailto"]}]}"#;
    let bundles = [bundle_of("org.example.web", key(1), entries)];
    for scheme in ["http", "https", "mailto"] {
        assert_eq!(on_desktop(&bundles, scheme), ["org.example.web/main First"], "{scheme}");
    }
    assert_eq!(on_desktop(&bundles, "gopher"), [""; 0]);
    let choices = chosen(&bundles, "org.example.web/main", &["http"]);
    assert_eq!(choices.text().split('\t').next(), Some("https"));
}

#[test]
fn an_app_that_is_installed_takes_no_links_from_another() {
    let web = |id: &str, n| {
        let entries = r#"{"launchers": [{"id": "main", "program": "app"}],
            "opens": [{"schemes": ["https"]}, {"types": ["image/png"], "role": "view"}]}"#;
        bundle_of(id, key(n), entries)
    };
    let (one, two) = (web("org.example.one", 1), web("org.example.two", 2));
    let none = Choices::default();
    let https = |bundles: &[Arc<Declared>], mine: &Choices, everyones: &Choices| {
        opened(bundles, ("https", "a"), At::Desktop, mine, everyones)
    };
    let both = [one.clone(), two.clone()];
    // Neither of two has the links by itself, though one was there first,
    // which is enough for a kind of files.
    assert_eq!(https(&both, &none, &none), ["org.example.one/main", "org.example.two/main"]);
    assert_eq!(on_desktop(&both, "image/png")[0], "org.example.one/main First");
    // What was chosen has them, by whomever.
    let choices = chosen(&both, "org.example.two/main", &["https"]);
    let of_two = ["org.example.two/main Person", "org.example.one/main"];
    assert_eq!(https(&both, &choices, &none), of_two);
    assert_eq!(https(&both, &none, &choices)[0], "org.example.two/main Everyone");
    // Once it is gone, the one that is left does not have them for that.
    let left = [one];
    assert_eq!(https(&left, &choices, &none), ["org.example.one/main"]);
    assert_eq!(https(&left, &none, &choices), ["org.example.one/main"]);
    assert_eq!(https(&left, &none, &none), ["org.example.one/main First"]);
    // One with the same ID and another key is not the one that was chosen.
    assert_eq!(https(&[web("org.example.two", 3)], &choices, &none), ["org.example.two/main"]);
}

#[test]
fn nothing_opens_what_acts_though_an_app_declares_it() {
    let bundles = [bundle(
        "org.example.a",
        r#""application/x-executable", "application/octet-stream", "text/x-shellscript""#,
    )];
    let program = file_types::system().by_head(b"\x7fELF").map_or("", Kind::name);
    let acts: Vec<&Kind> = file_types::system().iter().filter(|kind| !kind.has_apps()).collect();
    assert!(acts.iter().any(|kind| kind.name() == program), "{program}");
    for kind in acts {
        assert_eq!(on_desktop(&bundles, kind.name()), [""; 0], "{}", kind.name());
    }
    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let none = Choices::default();
    assert!(apps.choice((program, "org.example.a/main"), &none, &none).is_err());
}

/// A bundle that brings a type called `name` with the endings `endings`,
/// and opens it.
fn brings(id: &str, name: &str, endings: &str, more: &str) -> Arc<Declared> {
    let entries = format!(
        r#"{{"launchers": [{{"id": "main", "program": "app"}}],
            "types": [{{"type": "{name}", "words": "Sketch of {id}", "endings": [{endings}]{more}}}],
            "opens": [{{"types": ["{name}"], "role": "edit", "related": ["NAME.srt"]}}]}}"#
    );
    bundle_of(id, key(1), &entries)
}

#[test]
fn an_app_brings_a_kind_that_the_list_has_not() {
    let parent = r#", "parent": "application/zip""#;
    let sketch = brings("org.example.sketch", "application/x-sketch", r#""skt.x", "skt""#, parent);
    let bundles = [sketch, bundle("org.example.zip", r#""application/zip""#)];
    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let none = Choices::default();
    let of = |kind: &str, name: &str| {
        apps.openers((kind, Some(name)), At::Desktop, &none, &none).unwrap()
    };
    // Its bytes say a zip, and its name what it is.
    for name in ["Tree.skt", "tree.v2.SKT", "tree.skt.x"] {
        let openers = of("application/zip", name);
        assert_eq!(openers.kind, "application/x-sketch", "{name}");
        assert_eq!(openers.words, "Sketch of org.example.sketch");
        let first = openers.first().unwrap();
        assert!(first.change && first.launcher == "org.example.sketch/main");
        assert_eq!(first.related, ["NAME.srt"]);
        assert_eq!(openers.apps[1].launcher, "org.example.zip/main");
    }
    for name in [".skt", "skt", "tree.zip", "tree.skt.zip"] {
        assert_eq!(of("application/zip", name).kind, "application/zip", "{name}");
    }
    assert_eq!(of("application/x-sketch", "tree").kind, "application/x-sketch");
    let program = file_types::system().by_head(b"\x7fELF").map_or("", Kind::name);
    assert_eq!(of(program, "tree.skt").kind, program, "a program is one under any name");
    assert!(apps.openers(("application/x-none", None), At::Desktop, &none, &none).is_err());
}

#[test]
fn a_kind_without_a_parent_is_one_of_what_its_bytes_told() {
    let sketch = brings("org.example.sketch", "application/x-sketch", r#""skt""#, "");
    let system = system();
    let bundles = [sketch];
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let none = Choices::default();
    let of = |kind: &str| {
        let of = apps.openers((kind, Some("a.skt")), At::Desktop, &none, &none).unwrap();
        of.apps.iter().map(|app| app.launcher.clone()).collect::<Vec<_>>()
    };
    assert_eq!(of("text/plain"), ["org.example.sketch/main", "nano"]);
    assert_eq!(of(ANYTHING), ["org.example.sketch/main"]);
}

#[test]
fn no_app_takes_a_kind_or_an_ending_from_the_list_or_an_earlier_app() {
    let bundles = [
        brings("org.example.a", "application/x-sketch", r#""png", "skt""#, ""),
        brings("org.example.b", "image/png", r#""mine""#, ""),
        brings("org.example.c", "application/x-other", r#""skt", "sktb""#, ""),
        brings("org.example.d", "application/x-sketch", r#""own""#, ""),
    ];
    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let none = Choices::default();
    let of =
        |name: &str| apps.openers((ANYTHING, Some(name)), At::Desktop, &none, &none).unwrap().kind;
    assert_eq!(of("a.png"), ANYTHING, "who asks looks the name up in the list first");
    assert_eq!(of("a.skt"), "application/x-sketch");
    assert_eq!(of("a.sktb"), "application/x-other");
    assert_eq!((of("a.mine"), of("a.own")), (ANYTHING.into(), ANYTHING.into()));
    // Whoever says so opens it all the same.
    assert_eq!(
        on_desktop(&bundles, "application/x-sketch"),
        ["org.example.a/main First", "org.example.d/main"]
    );
}

#[test]
fn all_kinds_are_those_that_some_app_names() {
    let web =
        r#"{"launchers": [{"id": "main", "program": "app"}], "opens": [{"schemes": ["https"]}]}"#;
    let bundles = [
        bundle("org.example.any", r#""application/octet-stream""#),
        bundle("org.example.pictures", r#""image/*""#),
        brings("org.example.sketch", "application/x-sketch", r#""skt""#, ""),
        bundle_of("org.example.web", key(1), web),
    ];
    let none = Choices::default();
    let apps = Apps::new(file_types::system(), &[], &bundles);
    let all = apps.all(At::Desktop, &none, &none);
    let has = |kind: &str| all.iter().any(|of| of.kind == kind);
    for kind in ["image/png", "image/gif", ANYTHING, "application/x-sketch", "https"] {
        assert!(has(kind), "{kind}");
    }
    for kind in ["application/zip", "text/plain", "mailto"] {
        assert!(!has(kind), "{kind}");
    }
    assert!(all.iter().all(|of| of.first().is_some()));
    // The lines read back, whatever the list's words are.
    let lines = launchers::openers::write(&all);
    assert_eq!(launchers::openers::read(&mut lines.as_slice()).unwrap(), all);
}

#[test]
fn all_kinds_are_opened_as_each_is_when_it_is_asked_for() {
    let bundles = [
        bundle("org.example.code", r#""text/x-python", "text/x-shellscript""#),
        bundle("org.example.pictures", r#""image/*", "image/gif""#),
        bundle("org.example.texts", r#""text/*""#),
        brings("org.example.sketch", "application/x-sketch", r#""skt""#, ""),
    ];
    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let (mut mine, mut everyones) = (Choices::default(), Choices::default());
    // One for a kind that no app names, and one for a kind that others are.
    mine.choose("text/x-csrc", &system[0], 5).unwrap();
    everyones.choose("text/plain", &system[0], 5).unwrap();
    let all = apps.all(At::Desktop, &mine, &everyones);
    for of in &all {
        assert_eq!(apps.openers((&of.kind, None), At::Desktop, &mine, &everyones).as_ref(), Ok(of));
    }
    let of = |kind: &str| all.iter().find(|of| of.kind == kind).unwrap();
    assert_eq!(of("text/x-csrc").first().unwrap().step, Some(Step::Person));
    assert_eq!(of("text/x-c++src").first().unwrap().step, Some(Step::Everyone));
    assert_eq!(of("text/x-python").first().unwrap().launcher, "org.example.code/main");
}

#[test]
fn an_app_is_chosen_for_what_it_opens_alone() {
    let bundles = [bundle("org.example.a", r#""text/plain""#)];
    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let none = Choices::default();
    let choice = |kind, launcher| apps.choice((kind, launcher), &none, &none);
    let ToOpen { kind, words, app, .. } = choice("text/x-python", "org.example.a/main").unwrap();
    assert_eq!((kind.as_str(), app.name.as_str()), ("text/x-python", "org.example.a"));
    assert_eq!(words, file_types::system().by_type("text/x-python").unwrap().words());
    assert_eq!(
        choice("image/png", "org.example.a/main").unwrap_err(),
        "org.example.a does not say that it opens PNG picture"
    );
    assert!(choice("text/plain", "org.example.b/main").is_err());
    assert!(choice("text/none", "org.example.a/main").is_err());
}

#[test]
fn a_wish_is_for_what_the_app_does_not_open_yet() {
    let bundles = [
        bundle("org.example.a", r#""image/png""#),
        bundle("org.example.b", r#""image/png", "image/gif", "text/plain""#),
        bundle("org.example.c", r#""image/*""#),
    ];
    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let none = Choices::default();
    let wishes = |id: &str, mine: &Choices| -> Vec<String> {
        let wishes = apps.wishes((id, &key(1)), mine, &none);
        wishes.into_iter().map(|wish| wish.kind).collect()
    };
    assert_eq!(wishes("org.example.a", &none), [""; 0]);
    assert_eq!(wishes("org.example.b", &none), ["image/png"]);
    let c = wishes("org.example.c", &none);
    assert!(c.contains(&"image/png".into()) && c.contains(&"image/gif".into()));
    assert!(!c.contains(&"image/jpeg".into()), "it opens those already");
    let b = chosen(&bundles, "org.example.b/main", &["image/png"]);
    assert_eq!(wishes("org.example.b", &b), [""; 0]);
    assert_eq!(wishes("org.example.a", &b), ["image/png"]);
    assert!(apps.wishes(("org.example.b", &key(2)), &none, &none).is_empty());
}

#[test]
fn a_wish_names_links_first_then_what_the_person_chose_another_app_for() {
    let web = r#"{"launchers": [{"id": "main", "program": "app"}],
        "opens": [{"types": ["image/gif", "image/png", "text/html"], "role": "view"},
            {"schemes": ["https", "mailto"]}]}"#;
    let bundles =
        [bundle("org.example.a", r#""image/png""#), bundle_of("org.example.b", key(1), web)];
    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let mine = chosen(&bundles, "org.example.a/main", &["image/png"]);
    let rival = [bundle_of("org.example.c", key(1), web), bundles[0].clone(), bundles[1].clone()];
    let among = Apps::new(file_types::system(), &system, &rival);
    let wishes = among.wishes(("org.example.b", &key(1)), &mine, &Choices::default());
    let said = |wish: &ToOpen<'_>| (wish.kind.clone(), wish.in_place_of.clone());
    let a = Some("org.example.a".to_owned());
    assert_eq!(
        wishes.iter().map(said).collect::<Vec<_>>(),
        [
            ("https".into(), None),
            ("mailto".into(), None),
            ("image/png".into(), a.clone()),
            ("image/gif".into(), None),
            ("text/html".into(), None),
        ]
    );
    let choice = |launcher| apps.choice(("image/png", launcher), &mine, &Choices::default());
    assert_eq!(choice("org.example.b/main").unwrap().in_place_of, a);
    assert_eq!(choice("org.example.a/main").unwrap().in_place_of, None);
}

#[test]
fn an_app_that_runs_from_a_folder_opens_a_file_only_when_it_is_asked_to() {
    let all = r#""image/png", "image/webp""#;
    let trying = bundle("org.example.a.dev", all);
    let any = bundle("org.example.z", r#""image/*""#);
    let bundles = [any, in_folder(&trying)];
    // It is behind every other app, also where the kind itself is its own.
    assert_eq!(
        on_desktop(&bundles, "image/png"),
        ["org.example.z/main First", "org.example.a.dev/main"]
    );
    assert_eq!(on_desktop(&bundles[1..], "image/png"), ["org.example.a.dev/main"]);

    let system = system();
    let apps = Apps::new(file_types::system(), &system, &bundles);
    let none = Choices::default();
    let asked = apps.openers(("image/png", None), At::Desktop, &none, &none).unwrap();
    assert_eq!(asked.apps[1].name, "org.example.a.dev (developing)");
    let why = apps.choice(("image/png", "org.example.a.dev/main"), &none, &none).unwrap_err();
    assert!(why.contains("only an installed app"), "{why}");
    assert_eq!(apps.wishes(("org.example.a.dev", &key(1)), &none, &none), []);

    // Nor does it by a choice for the app it is a build of, whose ID it may
    // have on a test machine.
    let release = bundle("org.example.a", all);
    let choices = chosen(std::slice::from_ref(&release), "org.example.a/main", &["image/png"]);
    let by_choice = |bundles: &[Arc<Declared>]| {
        opened(bundles, ("image/png", "a.png"), At::Desktop, &choices, &none)
    };
    assert_eq!(by_choice(std::slice::from_ref(&release)), ["org.example.a/main Person"]);
    assert_eq!(by_choice(&[in_folder(&release)]), ["org.example.a/main"]);
}

#[test]
fn choices_read_back_and_wrong_lines_are_refused() {
    let bundles = [bundle("org.example.a", r#""image/png""#)];
    let mut choices = chosen(&bundles, "org.example.a/main", &["image/png"]);
    choices.choose("text/plain", &system()[0], 7).unwrap();
    choices.note_asked("org.example.b@2", key(2), 9).unwrap();
    let text = choices.text();
    let of = |n| key(n).encoded();
    assert_eq!(
        text,
        format!(
            "image/png\torg.example.a/main\t{}\t5\ntext/plain\tnano\t-\t7\n-\torg.example.b@2\t{}\t9\n",
            of(1),
            of(2)
        )
    );
    assert_eq!(Choices::read(&text).unwrap(), choices);
    assert!(Choices::read("").unwrap().is_empty());
    let line = text.lines().next().unwrap();
    for wrong in [
        "image/png".to_string(),
        format!("{line}\textra"),
        format!("{line}\n{line}"),
        line.replace("image/png", "file"),
        line.replace("image/png", "image/*"),
        line.replace("org.example.a/main", "nano"),
        line.replace("org.example.a/main", "../a"),
        line.replace(&of(1), "-"),
        line.replace(&of(1), "RWnope"),
        line.replace("\t5", "\tnow"),
        "-\torg.example.a\t-\t5".to_owned(),
    ] {
        assert!(Choices::read(&wrong).is_err(), "{wrong:?}");
    }
    assert_eq!(choices.take_back("text/plain").as_deref(), Some("nano"));
    assert_eq!(choices.take_back("text/plain"), None);
}

#[test]
fn choices_go_with_their_app() {
    let bundles = [bundle("org.example.a", r#""image/png""#)];
    let mut choices = chosen(&bundles, "org.example.a/main", &["image/png"]);
    choices.choose("text/plain", &system()[0], 7).unwrap();
    choices.note_asked("org.example.a", key(1), 9).unwrap();
    let before = choices.clone();

    assert!(!choices.move_key("org.example.a", &key(2), &key(3)));
    assert!(!choices.forget_key("org.example.a", &key(2)));
    assert!(
        !choices.forget("org.example.b") && !choices.move_app("org.example.b", "org.example.c")
    );
    assert_eq!(choices, before);

    assert!(choices.move_key("org.example.a@2", &key(1), &key(2)));
    assert!(choices.has_asked("org.example.a", &key(2)));
    assert!(!choices.has_asked("org.example.a", &key(1)));
    assert!(choices.move_app("org.example.a", "org.example.a@2"));
    assert!(choices.has_asked("org.example.a@2", &key(2)));
    assert!(choices.text().contains("image/png\torg.example.a@2/main\t"));

    let mut purged = choices.clone();
    assert!(purged.forget("org.example.a@2"));
    assert!(choices.forget_key("org.example.a", &key(2)));
    // What is the system's own stays.
    assert_eq!(choices.text(), "text/plain\tnano\t-\t7\n");
    assert_eq!(purged, choices);
}

#[test]
fn a_bundle_is_told_what_the_list_has_against_it() {
    let flaws = |opens: &str, types: &str| {
        let entries = format!(
            r#"{{"launchers": [{{"id": "main", "program": "app"}}],
                "opens": [{{"types": [{opens}], "role": "view"}}], "types": [{types}]}}"#
        );
        flaws(&manifest("org.example.a", &entries), file_types::system())
    };
    let own = |name: &str, ending: &str| {
        format!(r#"{{"type": "{name}", "words": "Saved game", "endings": ["{ending}"]}}"#)
    };
    let fine = flaws(
        r#""image/*", "text/x-shellscript", "application/x-example", "application/octet-stream""#,
        &own("application/x-example", "examplesave"),
    );
    assert_eq!(fine, (vec![], vec![]));

    let (wrong, odd) = flaws(
        r#""application/vnd.dukovo.bundle", "image/pgn""#,
        &[own("image/png", "examplesave"), own("application/x-example", "pdf")].join(", "),
    );
    let has = |of: &[String], words: &str| of.iter().any(|flaw| flaw.contains(words));
    assert_eq!((wrong.len(), odd.len()), (3, 1), "{wrong:?} {odd:?}");
    assert!(has(&wrong, "the system has image/png ("), "{wrong:?}");
    assert!(has(&wrong, "cannot have the ending .pdf, which the system has"), "{wrong:?}");
    assert!(has(&wrong, "no app opens application/vnd.dukovo.bundle ("), "{wrong:?}");
    assert!(has(&odd, "image/pgn is no type the system knows"), "{odd:?}");
}

#[test]
fn a_line_that_looks_for_an_entry_is_for_folders_and_says_the_entry() {
    let bundle = bundle_of(
        "org.example.log",
        key(1),
        r#"{"launchers": [{"id": "main", "program": "app", "name": "Log"}],
            "file_actions": [{"id": "history", "name": "Its History", "folders": [".git"]},
                             {"id": "blame", "name": "Who Wrote It", "types": ["text/plain"],
                              "folders": [".git"]}]}"#,
    );
    let all = Apps::new(file_types::system(), &[], &[bundle]).file_lines(&[]);
    let of = |kind: &str| {
        let its = all.iter().find(|of| of.kind == kind).map_or_default(|of| &*of.apps);
        its.iter().map(|line| (&*line.name, line.related.clone())).collect::<Vec<_>>()
    };
    let holds = vec!["holds:.git".to_owned(), "app:Log".to_owned()];
    let (history, blame) = (("Its History", holds.clone()), ("Who Wrote It", holds));
    assert_eq!(of("inode/directory"), [history, blame.clone()]);
    assert_eq!(of("text/plain"), [blame]);
    assert_eq!(of("image/png"), []);
}

#[test]
fn a_file_has_the_lines_of_its_kind_and_each_says_its_app() {
    let app = |id: &str, name: &str, actions: &str| {
        bundle_of(
            id,
            key(1),
            &format!(
                r#"{{"launchers": [{{"id": "main", "program": "app", "name": "{name}"}},
                    {{"id": "list", "program": "app", "name": "{name} list"}}],
                    "opens": [{{"types": ["text/markdown"], "role": "edit", "launcher": "main"}}],
                    "file_actions": [{actions}]}}"#
            ),
        )
    };
    let count = r#"{"id": "count", "name": "Count words", "types": ["text/*"]}"#;
    let bundles = [
        app("org.example.write", "Write", count),
        app(
            "org.example.pages",
            "Pages",
            r#"{"id": "count", "name": "Count Words", "types": ["text/plain"]},
               {"id": "print", "name": "Print", "types": ["text/plain", "image/png"],
                "launcher": "list"}"#,
        ),
    ];
    let all = Apps::new(file_types::system(), &[], &bundles).file_lines(&[]);
    let of = |kind: &str| {
        let its = all.iter().find(|of| of.kind == kind).map_or_default(|of| &*of.apps);
        its.iter().map(|line| (&*line.launcher, &*line.name, line.change)).collect::<Vec<_>>()
    };
    let write = "org.example.write/main@file-count";
    let print = ("org.example.pages/list@file-print", "Print", false);
    let pages = "org.example.pages/main@file-count";
    assert_eq!(
        of("text/plain"),
        [(pages, "Count Words", false), print, (write, "Count words", false)]
    );
    assert_eq!(of("image/png"), [print]);
    // It is text too, and one that Write opens to change it.
    assert!(of("text/markdown").contains(&(write, "Count words", true)));
    assert_eq!(of("application/zip"), []);
    let plain = all.iter().find(|of| of.kind == "text/plain").unwrap();
    let apps: Vec<_> = plain.apps.iter().filter_map(app_of).collect();
    assert_eq!(apps, ["Pages", "Pages list", "Write"]);
    assert!(all.iter().all(|of| of.apps.iter().all(|line| line.key.is_some())));
}

#[test]
fn a_line_is_called_as_the_person_s_language_has_it() {
    let app = |id: &str, name: &str, line: &str, words: &str| {
        let entries = format!(
            r#"{{"launchers": [{{"id": "main", "program": "app", "name": "{name}"}}],
                "file_actions": [{{"id": "count", "name": "{line}", "types": ["text/*"]}},
                    {{"id": "print", "name": "Print", "types": ["text/*"]}}]}},
                "translations": {{{words}}}"#
        );
        bundle_of(id, key(1), &entries)
    };
    let write = app(
        "org.example.write",
        "Write",
        "Count words",
        r#""de": {"name": "Schreiber", "entries": {"file_actions.count": "Zählen"}},
           "pt": {"entries": {"file_actions.count": "Contar palavras",
                "file_actions.print": "Imprimir"}},
           "pt-BR": {"entries": {"file_actions.count": "Contar"}}"#,
    );
    let tally = app(
        "org.example.tally",
        "Tally",
        "Tally up",
        r#""de": {"entries": {"file_actions.count": "zählen", "file_actions.print": "Drucken"}}"#,
    );
    let said = |bundles: &[Arc<Declared>], languages: &[&str]| -> Vec<String> {
        let all = Apps::new(file_types::system(), &[], bundles).file_lines(languages);
        let plain = all.iter().find(|of| of.kind == "text/plain").unwrap();
        plain.apps.iter().map(|line| line.name.clone()).collect()
    };
    let one = [write.clone()];
    assert_eq!(said(&one, &["de-AT"]), ["Zählen", "Print"], "the app has the other in English");
    assert_eq!(said(&one, &["pt-BR"]), ["Contar", "Imprimir"], "the first that has each");
    for english in [&[][..], &["en-US", "de"], &["fr"]] {
        assert_eq!(said(&one, english), ["Count words", "Print"], "{english:?}");
    }
    let both = [write, tally];
    assert_eq!(said(&both, &["de"]), ["zählen", "Drucken", "Zählen", "Print"]);
    assert_eq!(said(&both, &[]), ["Tally up", "Print", "Count words", "Print"]);
}
