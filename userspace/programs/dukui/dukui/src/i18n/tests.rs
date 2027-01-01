// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the translations: the fallback order, a half-done
//! translation, a change of language, the files a bundle ships, and the
//! check of a translation against the English.

use std::path::Path;

use super::{Catalog, Translations, check_folder, direction_of};
use crate::Text;
use crate::window_tree::env::Direction;

/// Bidi isolation marks around each placed argument.
fn plain(words: &str) -> String {
    words.replace(['\u{2068}', '\u{2069}'], "")
}

fn english_text() -> Text {
    Text::message_in(
        "note-count",
        "note-count = { $count ->\n    [one] One note\n   *[other] { $count } notes\n}\n",
    )
    .arg("count", 3)
}

fn greeting() -> Text {
    Text::message_in("note-hello", "note-hello = Hello, { $name }\n").arg("name", "Ana")
}

fn catalog() -> Catalog {
    let mut catalog = Catalog::new();
    catalog.add("de", "note-hello = Hallo, { $name }\nnote-count = { $count ->\n    [one] Eine Notiz\n   *[other] { $count } Notizen\n}\n");
    catalog.add("fr", "note-hello = Bonjour, { $name }\n");
    catalog
}

#[test]
fn english_is_what_the_message_carries() {
    let translations = Translations::english();
    assert_eq!(plain(&translations.format(&english_text())), "3 notes");
    assert_eq!(greeting().in_english(), "Hello, \u{2068}Ana\u{2069}");
}

#[test]
fn an_argument_is_isolated_for_direction() {
    let words = Translations::english().format(&greeting());
    assert!(words.contains("\u{2068}Ana\u{2069}"), "{words:?}");
}

#[test]
fn the_texts_a_message_is_filled_in_with_are_found_where_a_language_has_them() {
    let copying = |name: &str| {
        let to = Text::message_in("note-on", "note-on = { $what } on { $drive }\n");
        let to = to.arg("what", "media").arg("drive", "nas");
        Text::message_in("note-copy", "note-copy = Copying { $count } of { $name } to { $to }\n")
            .arg("count", 14)
            .arg("name", name)
            .arg("to", to)
    };
    let mut catalog = Catalog::new();
    catalog.add("de", "note-copy = Nach { $to }: { $count } aus { $name }\n");
    let names = |languages: &[&str], text: &Text| {
        let translations = Translations::new(languages, &catalog);
        let shown = translations.format(text);
        let found = translations.filled_in(text, &shown);
        found.into_iter().map(|range| plain(&shown[range])).collect::<Vec<_>>()
    };
    assert_eq!(names(&["en-US"], &copying("Pictures")), ["Pictures", "media on nas"]);
    assert_eq!(names(&["de"], &copying("Pictures")), ["media on nas", "Pictures"]);
    // A name can look like a number, and hold the marks itself.
    assert_eq!(names(&["de"], &copying("2026")), ["media on nas", "2026"]);
    assert_eq!(names(&["en-US"], &copying("a\u{2069}b")).last().unwrap(), "media on nas");
    assert_eq!(names(&["de"], &Text::verbatim("\u{2068}14\u{2069}")), [""; 0]);
}

#[test]
fn a_language_the_catalog_has_is_used() {
    let translations = Translations::new(&["de"], &catalog());
    assert_eq!(plain(&translations.format(&greeting())), "Hallo, Ana");
    assert_eq!(plain(&translations.format(&english_text())), "3 Notizen");
}

#[test]
fn a_message_falls_back_through_the_languages_in_order() {
    // French has the greeting only; German has both.
    let translations = Translations::new(&["fr", "de"], &catalog());
    assert_eq!(plain(&translations.format(&greeting())), "Bonjour, Ana");
    assert_eq!(
        plain(&translations.format(&english_text())),
        "3 Notizen",
        "the count is missing in French, so the next language has it"
    );
    let reversed = Translations::new(&["de", "fr"], &catalog());
    assert_eq!(plain(&reversed.format(&greeting())), "Hallo, Ana");
}

#[test]
fn a_half_done_translation_shows_english_only_where_it_is_missing() {
    let translations = Translations::new(&["fr"], &catalog());
    assert_eq!(plain(&translations.format(&greeting())), "Bonjour, Ana");
    assert_eq!(plain(&translations.format(&english_text())), "3 notes");
}

#[test]
fn an_embedded_english_formats_the_terms_and_messages_it_carries() {
    let welcome = Text::message_in(
        "note-welcome",
        "note-welcome = Welcome to { -app }. { note-tip }\n-app = Notes\nnote-tip = Pin { $name }\n",
    )
    .arg("name", "Plans");
    assert_eq!(plain(&welcome.in_english()), "Welcome to Notes. Pin Plans");
}

#[test]
fn a_translation_reads_the_english_terms_it_does_not_define() {
    let mut catalog = Catalog::new();
    catalog.add("en-US", "-app = Notes\n-maker = Dukovo\n");
    catalog.add("de", "-maker = Dukovo-Leute\nnote-about = Über { -app } von { -maker }\n");
    let about = Text::message_in(
        "note-about",
        "note-about = About { -app } by { -maker }\n-app = Notes\n-maker = Dukovo\n",
    );
    let translations = Translations::new(&["de"], &catalog);
    assert_eq!(translations.format(&about), "Über Notes von Dukovo-Leute");
}

#[test]
fn number_formats_and_selects_as_fluent_defines_it() {
    let count = Text::message_in(
        "note-count",
        "note-count = { NUMBER($count, minimumFractionDigits: 1) } { NUMBER($count) ->\n    \
         [one] note\n   *[other] notes\n}\n",
    );
    assert_eq!(plain(&Translations::english().format(&count.clone().arg("count", 1))), "1.0 note");
    assert_eq!(plain(&Translations::english().format(&count.arg("count", 3))), "3.0 notes");
}

#[test]
fn a_plural_is_found_for_a_number_with_more_digits_than_fit_in_64_bits() {
    let text = Text::message_in(
        "size",
        "size = { NUMBER($n, minimumFractionDigits: 60) ->\n    \
         [one] one\n   *[other] other\n}\n    \
         .endless = { NUMBER($n, minimumFractionDigits: 99999999999999999999) ->\n    \
         [one] one\n   *[other] other\n}\n    \
         .written = { 1.00000000000000000000000000000000 ->\n    \
         [one] one\n   *[other] other\n}\n",
    );
    let english = Translations::english();
    for value in [1.0, 0.5] {
        let text = text.clone().arg("n", value);
        // English has its form for one of a whole 1 with no digit after it.
        assert_eq!(english.format(&text), "other");
        assert_eq!(english.attribute(&text, "endless").as_deref(), Some("other"));
        assert_eq!(english.attribute(&text, "written").as_deref(), Some("other"));
    }
}

#[test]
fn a_message_with_too_many_parts_in_a_choice_by_a_literal_gives_way_to_english() {
    let parts = "{ $n }".repeat(101);
    for literal in ["1", "\"one\"", "{ 1 }", "{ \"one\" }"] {
        let mut catalog = Catalog::new();
        catalog.add("de", format!("m = {{ {literal} ->\n   *[other] {parts}\n}}\n"));
        let translations = Translations::new(&["de"], &catalog);
        let text = Text::message_in("m", "m = English\n").arg("n", 1);
        assert_eq!(translations.format(&text), "English", "{literal}");
    }
}

#[test]
fn a_number_has_no_more_digits_than_a_hundred_after_the_separator() {
    let shown = |options: &str, value: f64| {
        let mut catalog = Catalog::new();
        catalog.add("en-US", format!("m = {{ NUMBER($n, {options}) }}\n"));
        plain(&Translations::new(&["en-US"], &catalog).format(&Text::message("m").arg("n", value)))
    };
    let hundred = format!("1.{}", "0".repeat(100));
    let endless = "minimumFractionDigits: 99999999999999999999";
    assert_eq!(shown(endless, 1.0), hundred);
    // What ICU4X does not format, Fluent writes by itself.
    assert_eq!(shown(&format!("{endless}, minimumSignificantDigits: 3"), 1.0), hundred);
    assert_eq!(shown(&format!("{endless}, style: \"currency\""), 1.0), hundred);
    assert_eq!(shown(endless, f64::NAN), "NaN");
    assert_eq!(shown("maximumFractionDigits: 99999999999999999999", 1.5), "1.5");
    let before = "minimumIntegerDigits: 99999999999999999999, useGrouping: \"false\"";
    assert_eq!(shown(before, 1.0), format!("{}1", "0".repeat(20)));
}

#[test]
fn a_language_the_catalog_lacks_reads_english() {
    let translations = Translations::new(&["ja", "en-US"], &catalog());
    assert_eq!(plain(&translations.format(&greeting())), "Hello, Ana");
}

#[test]
fn a_regional_language_finds_its_base_language() {
    let translations = Translations::new(&["de-AT"], &catalog());
    assert_eq!(plain(&translations.format(&greeting())), "Hallo, Ana");
}

#[test]
fn a_kept_text_follows_a_change_of_language() {
    let kept = greeting();
    let german = Translations::new(&["de"], &catalog());
    let french = Translations::new(&["fr"], &catalog());
    assert_eq!(plain(&german.format(&kept)), "Hallo, Ana");
    assert_eq!(plain(&french.format(&kept)), "Bonjour, Ana");
    assert_eq!(plain(&Translations::english().format(&kept)), "Hello, Ana");
}

#[test]
fn a_translation_that_cannot_take_the_arguments_gives_way_to_english() {
    let mut catalog = Catalog::new();
    catalog.add("de", "note-hello = Hallo, { $nam }\n");
    let translations = Translations::new(&["de"], &catalog);
    assert_eq!(plain(&translations.format(&greeting())), "Hello, Ana");
}

#[test]
fn the_apps_message_wins_over_a_librarys_in_every_language() {
    let mut catalog = Catalog::new();
    catalog.add_library("de", "acme-chat-send = Senden\nacme-chat-empty = Nichts\n");
    catalog.add("de", "acme-chat-send = Abschicken\n");
    let translations = Translations::new(&["de"], &catalog);
    let send = Text::message_in("acme-chat-send", "acme-chat-send = Send\n");
    let empty = Text::message_in("acme-chat-empty", "acme-chat-empty = Nothing\n");
    assert_eq!(translations.format(&send), "Abschicken");
    assert_eq!(translations.format(&empty), "Nichts");
}

#[test]
fn an_attribute_falls_back_by_itself() {
    let mut catalog = Catalog::new();
    catalog.add("de", "note-save = Sichern\n    .tooltip = Die Notiz sichern\n");
    let save = Text::message_in(
        "note-save",
        "note-save = Save\n    .tooltip = Save the note\n    .keywords = write, store\n",
    );
    let translations = Translations::new(&["de"], &catalog);
    assert_eq!(translations.format(&save), "Sichern");
    assert_eq!(translations.attribute(&save, "tooltip").as_deref(), Some("Die Notiz sichern"));
    assert_eq!(translations.attribute(&save, "keywords").as_deref(), Some("write, store"));
    assert_eq!(translations.attribute(&save, "undo"), None);
}

#[test]
fn dukui_s_own_messages_are_built_in() {
    let refused = Text::message("dukui-refused-undeclared").arg("identifier", "network");
    assert_eq!(
        refused.in_english(),
        "This chain did not declare \u{2068}network\u{2069}, which a command in it uses."
    );
    assert_eq!(Text::message("dukui-no-answer").in_english(), "No answer came.");
}

#[test]
fn data_and_unknown_messages_are_shown_as_they_are() {
    let translations = Translations::new(&["de"], &catalog());
    assert_eq!(translations.format(&Text::data("Plans")), "Plans");
    assert_eq!(translations.format(&Text::verbatim("Dukovo")), "Dukovo");
    assert_eq!(translations.format(&Text::message("nobody-wrote-this")), "nobody-wrote-this");
}

#[test]
fn the_first_language_sets_the_direction() {
    use crate::window_tree::env::Direction;
    assert_eq!(Translations::new(&["ar", "en"], &catalog()).direction(), Direction::RightToLeft);
    assert_eq!(Translations::new(&["de"], &catalog()).direction(), Direction::LeftToRight);
    assert_eq!(Translations::english().direction(), Direction::LeftToRight);
}

#[test]
fn a_bundle_is_read_from_its_folders() {
    let root = std::env::temp_dir().join(format!("dukui-i18n-bundle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(&root, "i18n/de/main.ftl", "note-hello = Hallo, { $name }\n");
    write(&root, "i18n/not-a-language-x/main.ftl", "note-hello = Nope\n");
    write(&root, "libraries/acme-chat/i18n/de/main.ftl", "acme-chat-empty = Nichts\n");
    let translations = Translations::new(&["de"], &Catalog::read(&root));
    assert_eq!(plain(&translations.format(&greeting())), "Hallo, Ana");
    let empty = Text::message_in("acme-chat-empty", "acme-chat-empty = Nothing\n");
    assert_eq!(translations.format(&empty), "Nichts");
    let _ = std::fs::remove_dir_all(&root);
}

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A crate folder with `en-US` messages and one translation `de`.
fn crate_with(english: &str, german: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "dukui-i18n-check-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    write(&root, "i18n/en-US/main.ftl", english);
    write(&root, "i18n/de/main.ftl", german);
    root
}

const ENGLISH: &str = "note-hello = Hello, { $name }\n    .tooltip = Greets { $name }\nnote-count = { $count ->\n    [one] One note\n   *[other] { $count } notes\n}\n";

fn problems(german: &str) -> Vec<String> {
    check_problems(ENGLISH, german)
}

/// The check's problems for a crate with `english` and the translation
/// `german`.
fn check_problems(english: &str, german: &str) -> Vec<String> {
    let root = crate_with(english, german);
    let result = check_folder(&root);
    let _ = std::fs::remove_dir_all(&root);
    result.err().unwrap_or_default()
}

#[test]
fn a_faithful_translation_passes() {
    let german = "note-hello = Hallo, { $name }\n    .tooltip = Grüßt { $name }\nnote-count = { $count ->\n    [one] Eine Notiz\n   *[other] { $count } Notizen\n}\n";
    assert_eq!(problems(german), Vec::<String>::new());
}

#[test]
fn a_message_the_english_no_longer_has_fails() {
    let found = problems("note-bye = Tschüss\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`note-bye` is not in the English messages any more"), "{found:?}");
    assert!(found[0].starts_with("de/main.ftl:"), "{found:?}");
    let attribute = problems("note-hello = Hallo, { $name }\n    .undo = Zurück\n");
    assert!(attribute.iter().any(|line| line.contains("`note-hello.undo` is not in the English")));
}

#[test]
fn arguments_that_differ_fail() {
    let found = problems("note-hello = Hallo, { $nam }\n");
    assert!(
        found.iter().any(|line| line.contains("uses $nam where the English uses $name")),
        "{found:?}"
    );
    let none = problems("note-hello = Hallo\n");
    assert!(none.iter().any(|line| line.contains("uses no arguments where")), "{none:?}");
}

#[test]
fn a_broken_plural_fails() {
    let typo = problems("note-count = { $count ->\n    [one] Eine\n   *[othr] { $count }\n}\n");
    assert!(
        typo.iter().any(|line| line.contains("`[othr]`, which is no plural category")),
        "{typo:?}"
    );
    assert!(typo.iter().any(|line| line.contains("needs `*[other]` as its default")), "{typo:?}");
    let wrong_default =
        problems("note-count = { $count ->\n   *[one] Eine\n    [other] { $count }\n}\n");
    assert!(
        wrong_default.iter().any(|line| line.contains("needs `*[other]`")),
        "{wrong_default:?}"
    );
}

#[test]
fn a_translation_may_place_terms_and_messages() {
    let english = "-app = Notes\nnote-hello = Hello, { $name }\nnote-welcome = { note-hello }. \
                   Welcome to { -app }.\n";
    let own_term = "-app = Notizen\nnote-hello = Hallo, { $name }\nnote-welcome = { note-hello }. \
                    Willkommen bei { -app }.\n";
    let english_term = "note-hello = Hallo, { $name }\nnote-welcome = { note-hello }. \
                        Willkommen bei { -app }.\n";
    let inlined = "note-hello = Hallo, { $name }\nnote-welcome = Hallo, { $name }. Willkommen.\n";
    for german in [own_term, english_term, inlined] {
        assert_eq!(check_problems(english, german), Vec::<String>::new(), "{german}");
    }
    let missing = check_problems(english, "note-welcome = { note-hallo }.\n");
    assert!(
        missing.iter().any(|line| line.contains("`note-welcome` cannot be formatted with 0")),
        "{missing:?}"
    );
}

#[test]
fn a_select_on_another_word_than_a_count_is_no_plural() {
    let english = "note-shared = { $gender ->\n    [masculine] He shared it\n    \
                   [feminine] She shared it\n   *[other] They shared it\n}\n";
    let german = "note-shared = { $gender ->\n    [masculine] Er hat es geteilt\n    \
                  [feminine] Sie hat es geteilt\n   *[other] Geteilt\n}\n";
    assert_eq!(check_problems(english, german), Vec::<String>::new());
    let by_term = "-app = Notes\n    .gender = feminine\nnote-saved = { -app.gender ->\n    \
                   [feminine] She saved it\n   *[other] It saved it\n}\n";
    assert_eq!(check_problems(by_term, by_term), Vec::<String>::new());
}

#[test]
fn a_select_on_number_is_a_plural_whatever_its_keys() {
    let english = "note-count = { NUMBER($count) ->\n    [one] One note\n   *[other] Notes\n}\n";
    let typo = check_problems(
        english,
        "note-count = { NUMBER($count) ->\n    [onee] Eine\n   *[other] Notizen\n}\n",
    );
    assert!(
        typo.iter().any(|line| line.contains("`[onee]`, which is no plural category")),
        "{typo:?}"
    );
    let faithful = "note-count = { NUMBER($count) ->\n    [one] Eine\n   *[other] Notizen\n}\n";
    assert_eq!(check_problems(english, faithful), Vec::<String>::new());
}

#[test]
fn a_mark_that_is_not_closed_in_its_own_words_fails() {
    let english = "erase = This erases <b>all</b> of it.\n";
    assert_eq!(check_problems(english, "erase = Das <i>löscht</i> alles.\n"), Vec::<String>::new());
    for wrong in ["Das löscht <b>alles.", "Das löscht alles</b>.", "<b>Das <i>löscht</b> alles</i>"]
    {
        let found = check_problems(english, &format!("erase = {wrong}\n"));
        assert!(found.iter().any(|line| line.contains("other half")), "{wrong}: {found:?}");
    }
    let across = "erase = <b>Das löscht { $n ->\n    [one] eine</b>\n   *[other] alle\n}\n";
    assert!(!check_problems("erase = It erases { $n }\n", across).is_empty());
}

#[test]
fn a_translation_without_the_marks_of_the_english_fails() {
    let english = "erase = This erases <b>all</b> of it.\n    .title = Erase\n";
    let found = check_problems(english, "erase = Das löscht alles.\n    .title = Löschen\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`erase` marks none"), "{found:?}");
    // One that says the words through another message has its marks.
    let placed = "erase = Das löscht { all }.\nall = <b>alles</b>\n";
    let english = "erase = This erases { all }.\nall = <b>all of it</b>\n";
    assert_eq!(check_problems(english, placed), Vec::<String>::new());
}

#[test]
fn two_messages_with_one_key_are_told_with_their_lines() {
    let found = problems("note-new = New note\nother = Other\n\n# Lower\nnote-new = Make one\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("line 1 and 5, has another `note-new`"), "{found:?}");
    // One said twice alike hides nothing.
    let alike = check_problems("tiles = tiles\n# Beside a number\ntiles = tiles\n", "");
    assert_eq!(alike, Vec::<String>::new());
}

#[test]
fn a_file_that_is_not_fluent_fails() {
    let found = problems("note-hello = { \n");
    assert!(found.iter().any(|line| line.contains("is not valid Fluent")), "{found:?}");
}

#[test]
fn an_escape_cut_off_by_a_letter_of_any_length_fails_and_keeps_the_other_messages() {
    for letter in ["g", "é", "€", "👍"] {
        let file = format!("cut = {{ \"\\u00{letter}\" }}\nnote-hello = Hallo, {{ $name }}\n");
        let found = problems(&file);
        assert!(found.iter().any(|line| line.contains("is not valid Fluent")), "{found:?}");
        let mut catalog = Catalog::new();
        catalog.add("de", file);
        let translations = Translations::new(&["de"], &catalog);
        let hello = Text::message("note-hello").arg("name", "Ada");
        assert_eq!(translations.format(&hello), "Hallo, \u{2068}Ada\u{2069}");
    }
}

#[test]
fn a_folder_that_is_no_language_fails() {
    let root = crate_with(ENGLISH, "");
    write(&root, "i18n/not_a_language/main.ftl", "x = y\n");
    let found = check_folder(&root).unwrap_err();
    let _ = std::fs::remove_dir_all(&root);
    assert!(found.iter().any(|line| line.contains("is not a language")), "{found:?}");
}

#[test]
fn dukui_s_own_messages_pass_the_check() {
    super::check().unwrap_or_else(|problems| panic!("{}", problems.join("\n")));
}

#[test]
fn every_message_of_dukui_begins_with_its_prefix() {
    let ftl =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n/en-US/dukui.ftl"))
            .unwrap();
    let resource = fluent_syntax::parser::parse(ftl.as_str()).unwrap();
    let mut count = 0;
    for entry in resource.body {
        if let fluent_syntax::ast::Entry::Message(message) = entry {
            assert!(message.id.name.starts_with("dukui-"), "{}", message.id.name);
            count += 1;
        }
    }
    assert!(count >= 5);
}

#[test]
fn a_language_reads_its_script_s_way() {
    for tag in ["ar", "ar-EG", "he-IL", "fa", "ur-PK", "pa-Arab", "ar-XB"] {
        assert_eq!(direction_of(tag), Direction::RightToLeft, "{tag}");
    }
    for tag in ["en-US", "de", "ku", "az-Latn", "sr-Cyrl", "", "zz"] {
        assert_eq!(direction_of(tag), Direction::LeftToRight, "{tag}");
    }
    assert_eq!(direction_of("ks-Deva"), Direction::LeftToRight, "a script named wins");
}

#[test]
fn a_region_that_changes_a_language_s_script_changes_its_way() {
    for tag in ["pa-PK", "az-IR", "uz-AF", "uz_af", "kk-CN", "man-GN"] {
        assert_eq!(direction_of(tag), Direction::RightToLeft, "{tag}");
    }
    for tag in ["pa", "pa-IN", "az", "az-AZ", "uz-UZ", "sd-IN", "ug-KZ"] {
        assert_eq!(direction_of(tag), Direction::LeftToRight, "{tag}");
    }
    assert_eq!(direction_of("sd-PK"), Direction::RightToLeft);
    assert_eq!(direction_of("pa-Guru-PK"), Direction::LeftToRight, "a script named wins");
    assert_eq!(Translations::new(&["pa-PK"], &Catalog::new()).direction(), Direction::RightToLeft);
}
