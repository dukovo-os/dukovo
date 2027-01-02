// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The theme file's app tables, held to the spec, and the compact form,
//! held to what an app may be given.

use toml::{Table, Value as Toml};

use crate::compact::{FILE_MOST, FIRST_LINE, Refusal};
use crate::contrast::ratio;
use crate::spec::{NamedColor, SPECS, Token};
use crate::value::{Color, Kind, Value};
use crate::{BUILT_IN, Resolved};

/// The three schemes' names as the theme file has them for the tables
/// laid over the dark one.
const SCHEMES: [(&str, Option<&str>); 3] =
    [("dark", None), ("light", Some("light")), ("high contrast", Some("high-contrast"))];

/// The tokens of the built-in theme's scheme `table`, `None` for dark.
fn scheme(table: Option<&str>) -> Resolved {
    crate::built_in_scheme(table)
}

fn color(resolved: &Resolved, name: &str) -> Color {
    resolved.color_named(name).unwrap_or_else(|| panic!("no color {name}"))
}

#[test]
fn the_public_tokens_are_the_first_of_the_table_in_their_order() {
    for token in Token::ALL {
        assert_eq!(SPECS[token.place()].name, token.name());
        assert_eq!(SPECS[token.place()].kind, Kind::Color);
    }
    assert_eq!(SPECS[Token::ALL.len()].name, "button.fill.1");
}

#[test]
fn every_name_is_there_once() {
    let mut names: Vec<&str> = SPECS.iter().map(|spec| spec.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), SPECS.len());
    assert!(SPECS.iter().all(|spec| crate::spec::is_name(spec.name)));
}

#[test]
fn every_token_has_a_value_in_each_of_the_three_schemes() {
    // `from_table` takes a table with a value for each token alone.
    for (name, table) in SCHEMES {
        let resolved = scheme(table);
        for (spec, value) in SPECS.iter().zip(resolved.values()) {
            assert_eq!(value.kind(), spec.kind, "{} in {name}", spec.name);
        }
        assert!(resolved.later().is_empty());
    }
    assert_eq!(scheme(None), *Resolved::built_in());
}

#[test]
fn the_schemes_differ_where_the_spec_does() {
    let (dark, light, high) = (scheme(None), scheme(Some("light")), scheme(Some("high-contrast")));
    assert_eq!(dark.color(Token::Text), Color::rgb(0xE8, 0xF0, 0xFA));
    assert_eq!(light.color(Token::Text), Color::rgb(0x1B, 0x1F, 0x24));
    assert_eq!(high.color(Token::Text), Color::rgb(0xFF, 0xFF, 0xFF));
    assert_eq!(high.color(Token::Background), Color::rgb(0, 0, 0));
    assert_eq!(dark.size_named("high-contrast.line"), Some(0));
    assert_eq!(high.size_named("high-contrast.line"), Some(1));
    // What the schemes do not differ in is the dark scheme's.
    assert_eq!(light.size_named("corner.window"), Some(7));
    assert_eq!(high.duration_named("motion.medium"), Some(160));
    assert_eq!(light.get("font.ui"), dark.get("font.ui"));
    let Some(Value::Shadow(layers)) = high.get("elevation.dialog") else { panic!("no shadow") };
    assert!(layers.is_empty());
}

#[test]
fn each_built_in_scheme_is_its_table_laid_over_the_dark_one() {
    assert_eq!(Resolved::built_in(), &scheme(None));
    assert_eq!(Resolved::built_in_light().color(Token::Text), Color::rgb(0x1B, 0x1F, 0x24));
    assert_eq!(Resolved::built_in_high_contrast().color(Token::Background), Color::rgb(0, 0, 0));
    assert_eq!(Resolved::built_in_light().get("font.ui"), Resolved::built_in().get("font.ui"));
}

#[test]
fn the_foundations_are_the_specs() {
    let built = Resolved::built_in();
    let sizes = [
        ("space.tight", 3),
        ("space.label", 5),
        ("space.related", 7),
        ("space.unrelated", 11),
        ("space.margin", 11),
        ("space.section", 16),
        ("space.indent", 18),
        ("corner.field", 2),
        ("corner.button", 3),
        ("corner.balloon", 4),
        ("corner.menu", 5),
        ("corner.window", 7),
        ("control-size.height", 24),
        ("control-size.button-width", 75),
        ("control-size.row", 17),
        ("control-size.progress", 15),
    ];
    for (name, size) in sizes {
        assert_eq!(built.size_named(name), Some(size), "{name}");
    }
    let times = [("motion.short", 100), ("motion.medium", 160), ("motion.long", 240)];
    for (name, ms) in times {
        assert_eq!(built.duration_named(name), Some(ms), "{name}");
    }
    assert_eq!(built.get("motion.ease"), Some(&Value::Ease([0.2, 0.0, 0.0, 1.0])));
    let ui = ["Noto Sans", "Open Sans", "system-ui", "sans-serif"].map(str::to_owned).to_vec();
    assert_eq!(built.get("font.ui"), Some(&Value::Families(ui)));
}

#[test]
fn the_compact_form_is_read_back_as_it_was_written() {
    for (name, table) in SCHEMES {
        let resolved = scheme(table);
        let written = resolved.write();
        assert!(written.starts_with(&format!("{FIRST_LINE}\ntext #")), "{name}");
        assert_eq!(written.lines().count(), SPECS.len() + 1);
        assert_eq!(Resolved::read(written.as_bytes()).unwrap(), resolved, "{name}");
    }
}

#[test]
fn the_compact_form_has_the_values_of_the_spec() {
    let written = scheme(Some("light")).write();
    for line in [
        "text #1B1F24FF",
        "button.fill.1 #FDFEFFFF",
        "space.margin 11px",
        "motion.long 240ms",
        "motion.ease ease(0.2 0 0 1)",
        "font.mono \"JetBrains Mono, Noto Sans Mono, ui-monospace, monospace\"",
        "elevation.dialog shadow(0 2 6 0 #1428461F; 0 14 34 0 #14284624)",
    ] {
        assert!(written.lines().any(|written| written == line), "{line}\n{written}");
    }
    let high = scheme(Some("high-contrast")).write();
    assert!(high.lines().any(|line| line == "elevation.dialog shadow()"));
}

#[test]
fn a_name_of_a_later_version_is_kept_and_written_again_after_the_rest() {
    let mut file = scheme(None).write();
    file.push_str("glow.color #112233FF\nglow.radius 9px\n");
    let read = Resolved::read(file.as_bytes()).unwrap();
    assert_eq!(read.get("glow.radius"), Some(&Value::Size(9)));
    assert_eq!(read.color_named("glow.color"), Some(Color::rgb(0x11, 0x22, 0x33)));
    assert_eq!(read.later().len(), 2);
    assert_eq!(read.write(), file);
}

#[test]
fn a_token_the_file_lacks_has_the_built_in_value() {
    let only_the_line = format!("{FIRST_LINE}\n");
    assert_eq!(Resolved::read(only_the_line.as_bytes()).unwrap(), *Resolved::built_in());
    let file = format!("{FIRST_LINE}\nlink #010203FF\nspace.label 6px");
    let read = Resolved::read(file.as_bytes()).unwrap();
    assert_eq!(read.color(Token::Link), Color::rgb(1, 2, 3));
    assert_eq!(read.size_named("space.label"), Some(6));
    assert_eq!(read.color(Token::Text), Resolved::built_in().color(Token::Text));
}

/// The refusal of `file`, which must be one.
fn refused(file: &str) -> Refusal {
    Resolved::read(file.as_bytes()).expect_err(file)
}

/// `FIRST_LINE` and then `lines`.
fn file(lines: &str) -> String {
    format!("{FIRST_LINE}\n{lines}")
}

#[test]
fn a_file_over_64_kib_is_refused() {
    let mut text = scheme(None).write();
    while text.len() <= FILE_MOST {
        text.push_str("later.size 1px\n");
    }
    assert_eq!(Resolved::read(text.as_bytes()), Err(Refusal::TooLarge(text.len())));
    let bytes = vec![b'x'; FILE_MOST + 1];
    assert_eq!(Resolved::read(&bytes), Err(Refusal::TooLarge(FILE_MOST + 1)));
}

#[test]
fn a_file_of_just_64_kib_is_read() {
    let mut text = file("");
    let mut number = 0;
    while FILE_MOST - text.len() > 69 {
        number += 1;
        text.push_str(&format!("l{number:05} 1px\n"));
    }
    // The last name is as long as the room that is left lets it be.
    let name = "z".repeat(FILE_MOST - text.len() - " 1px\n".len());
    text.push_str(&format!("{name} 1px\n"));
    assert_eq!(text.len(), FILE_MOST);
    let read = Resolved::read(text.as_bytes()).unwrap();
    assert_eq!(read.later().len(), number + 1);
}

#[test]
fn a_file_that_is_not_text_is_refused() {
    let mut bytes = file("text #010203FF\n").into_bytes();
    bytes.push(0xFF);
    assert_eq!(Resolved::read(&bytes), Err(Refusal::NotText));
}

#[test]
fn a_wrong_first_line_is_refused() {
    for text in
        ["", "\n", "dukovo-tokens 2\n", "dukovo-tokens\n", "dukovo-tokens 1 \n", "text #010203FF\n"]
    {
        assert_eq!(refused(text), Refusal::FirstLine, "{text:?}");
    }
    assert_eq!(refused(&format!("{FIRST_LINE}\r\n")), Refusal::FirstLine);
}

#[test]
fn a_value_of_a_kind_this_version_does_not_know_is_refused() {
    for line in
        ["text rgb(1 2 3)", "text 12em", "text", "text ", "glow.size wide", "glow.size 1.5px"]
    {
        let Refusal::Line(2, why) = refused(&file(line)) else { panic!("{line}") };
        assert!(!why.is_empty(), "{line}");
    }
    let unknown = refused(&file("text hsl(1 2 3)"));
    assert!(unknown.to_string().contains("kind this version does not know"), "{unknown}");
}

#[test]
fn a_line_that_is_no_token_is_refused_with_its_number() {
    let bad = [
        "Text #010203FF",
        " text #010203FF",
        "text  #010203FF",
        "text #010203",
        "text #01020GFF",
        "text 12px",
        "space.tight #010203FF",
        "space.tight 99999px",
        "motion.short -1ms",
        "motion.short 20000ms",
        "motion.ease ease(2 0 0 1)",
        "motion.ease ease(0 0 1)",
        "motion.ease ease(0 0 NaN 1)",
        "font.ui \"\"",
        "font.ui \"a, \"",
        "font.ui \"a;b\"",
        "elevation.dialog shadow(0 2 6 #00000080)",
        "elevation.dialog shadow(0 2 -6 0 #00000080)",
        "elevation.dialog shadow(0 9999 6 0 #00000080)",
        "",
    ];
    for line in bad {
        let text = file(&format!("text #010203FF\n{line}\n"));
        let Refusal::Line(3, _) = refused(&text) else { panic!("{line:?}: {:?}", refused(&text)) };
    }
}

#[test]
fn a_name_given_twice_is_refused() {
    assert!(matches!(refused(&file("text #010203FF\ntext #040506FF\n")), Refusal::Line(3, _)));
    assert!(matches!(refused(&file("glow.size 1px\nglow.size 2px\n")), Refusal::Line(3, _)));
}

#[test]
fn a_shadow_with_too_many_layers_is_refused() {
    let layer = "0 1 2 0 #00000080";
    let layers = [layer; crate::value::LAYERS_MOST + 1].join("; ");
    assert!(matches!(
        refused(&file(&format!("elevation.dialog shadow({layers})\n"))),
        Refusal::Line(2, _)
    ));
}

/// What a theme file's table says of the key `key` of the app table
/// when it is `value`, over the built-in table.
fn taken(key: &str, value: &str) -> Result<Resolved, crate::Refused> {
    let file: Table = BUILT_IN.parse().unwrap();
    let mut app = file["app"].as_table().unwrap().clone();
    let over: Table = format!("{key} = {value}").parse().unwrap();
    crate::lay(&mut app, &over);
    Resolved::from_table(&app)
}

#[test]
fn a_key_of_the_app_table_that_is_wrong_is_named() {
    let refused = taken("button.fill.9", "\"#FFFFFF\"").unwrap_err();
    assert_eq!(refused.key, "button.fill.9");
    assert!(refused.why.contains("not an app token"), "{}", refused.why);
    for (key, value) in [
        ("text", "\"red\""),
        ("text", "12"),
        ("space.tight", "\"3px\""),
        ("space.tight", "-1"),
        ("space.tight", "99999"),
        ("motion.short", "1.5"),
        ("motion.ease", "[0.2, 0.0, 0.0]"),
        ("motion.ease", "[0.2, 0.0, 5.0, 1.0]"),
        ("font.ui", "\"Noto Sans\""),
        ("font.ui", "[]"),
        ("font.ui", "[\"a,b\"]"),
        ("elevation.dialog", "[{ dx = 0 }]"),
        ("elevation.dialog", "[{ dx = 0, dy = 1, blur = 2, spread = 0, color = \"#0000\" }]"),
    ] {
        let refused = taken(key, value).expect_err(value);
        assert_eq!(refused.key, key, "{value}");
    }
    assert!(taken("text", "\"#010203\"").is_ok());
    assert!(taken("text", "\"#01020380\"").is_ok());
}

#[test]
fn a_table_that_lacks_a_token_is_refused_by_its_name() {
    let mut app = Table::new();
    app.insert("text".into(), Toml::String("#010203".into()));
    let refused = Resolved::from_table(&app).unwrap_err();
    assert_eq!((refused.key.as_str(), refused.why.as_str()), ("muted", "is missing"));
}

/// A pair of a text and the ground it is drawn on, and how much
/// contrast WCAG 2.2 asks of it.
struct Pair {
    text: &'static str,
    ground: &'static str,
    least: f64,
}

/// The least contrast of body text (success criterion 1.4.3).
const BODY: f64 = 4.5;

/// The least of large text, which a heading or a display number is, and
/// of a focus ring and an accent (success criteria 1.4.3 and 1.4.11).
const LARGE: f64 = 3.0;

/// The twelve named colors, which are drawn beside text and as marks on
/// any ground.
const LABEL_NAMES: [&str; 12] = [
    "label.1", "label.2", "label.3", "label.4", "label.5", "label.6", "label.7", "label.8",
    "label.9", "label.10", "label.11", "label.12",
];

/// The colors of a chart's series, which are lines and marks on any ground.
const SERIES_NAMES: [&str; 8] = [
    "series.1", "series.2", "series.3", "series.4", "series.5", "series.6", "series.7", "series.8",
];

/// The grounds a page of an app is drawn on.
const GROUNDS: [&str; 4] = ["background", "page", "pane", "area"];

/// The fill of the chosen part of a segmented choice.
const CHOSEN: [&str; 4] =
    ["segment.chosen.1", "segment.chosen.2", "segment.chosen.3", "segment.chosen.4"];

/// Every text and ground pair of the spec. The grounds of a control
/// are the ones the widgets draw its label on; in high contrast a
/// pressed button and a selected item draw black on their yellow
/// (`.dk-hc .sel` of the spec's CSS), which is `on-accent`.
fn pairs(high_contrast: bool) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let texts =
        ["text", "muted", "instruction", "category", "link", "link-hover", "ok", "warn", "bad"];
    for text in texts {
        for ground in GROUNDS {
            pairs.push(Pair { text, ground, least: BODY });
        }
    }
    for ground in GROUNDS {
        pairs.push(Pair { text: "focus", ground, least: LARGE });
        pairs.push(Pair { text: "merge.one-edge", ground, least: LARGE });
        pairs.push(Pair { text: "merge.other-edge", ground, least: LARGE });
        pairs.push(Pair { text: "accent", ground, least: LARGE });
    }
    for (text, ground) in
        [("ok", "ok-soft"), ("warn", "warn-soft"), ("bad", "bad-soft"), ("on-accent", "accent")]
    {
        pairs.push(Pair { text, ground, least: BODY });
    }
    pairs.push(Pair { text: "badge.text", ground: "badge.fill", least: BODY });
    pairs.push(Pair { text: "text", ground: "chip.fill", least: BODY });
    let selected = if high_contrast { "on-accent" } else { "text" };
    pairs.push(Pair { text: selected, ground: "selection", least: BODY });
    for ground in GROUNDS {
        pairs.push(Pair { text: "slider.fill.2", ground, least: LARGE });
        pairs.push(Pair { text: "chip.border", ground, least: LARGE });
        for text in LABEL_NAMES.into_iter().chain(SERIES_NAMES) {
            pairs.push(Pair { text, ground, least: LARGE });
        }
    }
    // Code in all of its colors is read on the lines of two versions, and
    // plain text on the words that changed in them.
    for ground in ["version.added", "version.removed", "version.moved", "merge.one", "merge.other"]
    {
        for text in ["text", "muted", "category", "link", "ok", "warn", "bad"] {
            pairs.push(Pair { text, ground, least: BODY });
        }
    }
    let on_words = if high_contrast { "on-accent" } else { "text" };
    for ground in
        ["version.added-words", "version.removed-words", "merge.one-words", "merge.other-words"]
    {
        pairs.push(Pair { text: on_words, ground, least: BODY });
    }
    let plain = [
        "button.fill.1",
        "button.fill.2",
        "button.fill.3",
        "button.fill.4",
        "button.hover.1",
        "button.hover.2",
        "button.hover.3",
        "button.hover.4",
        "item.hover.1",
        "item.hover.2",
        "tooltip.fill.1",
        "tooltip.fill.2",
        "command-bar.1",
        "command-bar.2",
    ];
    let marked = [
        "button.pressed.1",
        "button.pressed.2",
        "button.pressed.3",
        "button.pressed.4",
        "item.selected.1",
        "item.selected.2",
    ];
    for ground in plain {
        pairs.push(Pair { text: "text", ground, least: BODY });
    }
    for ground in CHOSEN {
        pairs.push(Pair { text: "segment.chosen.text", ground, least: BODY });
    }
    for ground in marked {
        let text = if high_contrast { "on-accent" } else { "text" };
        pairs.push(Pair { text, ground, least: BODY });
    }
    pairs
}

#[test]
fn every_text_and_ground_pair_meets_wcag_in_every_scheme() {
    let mut failed = Vec::new();
    for (name, table) in SCHEMES {
        let resolved = scheme(table);
        for pair in pairs(table == Some("high-contrast")) {
            let ratio = ratio(color(&resolved, pair.text), color(&resolved, pair.ground));
            if ratio < pair.least {
                let Pair { text, ground, least } = pair;
                failed.push(format!("{name}: {text} on {ground} is {ratio:.2}:1, not {least}:1"));
            }
        }
    }
    assert!(failed.is_empty(), "pairs below WCAG 2.2:\n{}", failed.join("\n"));
}

/// What differs between two pictures is painted over the new one, which shows
/// at three tenths of its strength over the page, whatever its color is.
#[test]
fn what_differs_shows_over_a_quiet_picture_of_any_color() {
    for (name, table) in SCHEMES {
        let resolved = scheme(table);
        let (differs, page) = (color(&resolved, "picture.differs"), color(&resolved, "background"));
        for picture in [[0, 0, 0], [255, 255, 255], [255, 0, 255], [255, 32, 200], [0, 255, 0]] {
            let [red, green, blue] = picture;
            let quiet =
                |of: u8, under: u8| (f64::from(of) * 0.3 + f64::from(under) * 0.7).round() as u8;
            let quiet = Color {
                red: quiet(red, page.red),
                green: quiet(green, page.green),
                blue: quiet(blue, page.blue),
                alpha: 255,
            };
            let ratio = ratio(differs, quiet);
            assert!(ratio >= LARGE, "{name}: over {picture:?} it is {ratio:.2}:1");
        }
    }
}

/// In the light scheme a dark line around the chosen part tells it, as it does
/// for a pressed button.
#[test]
fn the_chosen_part_of_a_choice_stands_out_from_the_parts_beside_it() {
    for table in [None, Some("high-contrast")] {
        let resolved = scheme(table);
        for chosen in CHOSEN {
            for beside in ["button.fill.1", "button.fill.2", "button.fill.3", "button.fill.4"] {
                let ratio = ratio(color(&resolved, chosen), color(&resolved, beside));
                assert!(ratio >= LARGE, "{table:?}: {chosen} on {beside} is {ratio:.2}:1");
            }
        }
    }
    let light = scheme(Some("light"));
    let line = color(&light, "segment.chosen.border");
    assert!(ratio(line, color(&light, "button.fill.3")) >= LARGE);
}

#[test]
fn contrast_is_wcags_relative_luminance_ratio() {
    let (black, white) = (Color::rgb(0, 0, 0), Color::rgb(255, 255, 255));
    assert!((ratio(black, white) - 21.0).abs() < 1e-9);
    assert!((ratio(white, black) - 21.0).abs() < 1e-9);
    assert!((ratio(white, white) - 1.0).abs() < 1e-9);
    // The WCAG's own example: #777777 on white is 4.48:1, just short.
    let grey = Color::rgb(0x77, 0x77, 0x77);
    assert!((ratio(grey, white) - 4.48).abs() < 0.005);
}

#[test]
fn the_twelve_named_colors_are_tokens_of_every_scheme() {
    for (name, table) in SCHEMES {
        let resolved = scheme(table);
        for named in NamedColor::ALL {
            let label = Token::Label(named);
            assert_eq!(label.name(), format!("label.{}", named.number()), "{name}");
            assert_eq!(resolved.color(label), color(&resolved, label.name()), "{name}");
        }
    }
}

#[test]
fn the_named_colors_keep_their_hues_and_are_shifted_where_a_ground_needs_it() {
    let (dark, light) = (scheme(None), scheme(Some("light")));
    assert_eq!(dark.color(Token::Label(NamedColor::Red)), Color::rgb(0xE5, 0x48, 0x4D));
    assert_ne!(
        dark.color(Token::Label(NamedColor::Yellow)),
        light.color(Token::Label(NamedColor::Yellow)),
        "yellow darkens in light"
    );
}

#[test]
fn the_named_colors_are_numbered_1_to_12_and_no_other_number_is_one() {
    let numbers: Vec<u8> = NamedColor::ALL.iter().map(|named| named.number()).collect();
    assert_eq!(numbers, (1..=12).collect::<Vec<u8>>());
    assert_eq!(NamedColor::from_number(3), Some(NamedColor::Yellow));
    assert_eq!(NamedColor::from_number(12), Some(NamedColor::Gray));
    for outside in [0, 13, u8::MAX] {
        assert_eq!(NamedColor::from_number(outside), None, "{outside}");
    }
    assert_eq!(Token::Label(NamedColor::Gray).name(), "label.12");
}

#[test]
fn a_series_past_the_eighth_takes_the_colors_from_the_first_again() {
    let names: Vec<&str> = (1..=8).map(|number| Token::Series(number).name()).collect();
    assert_eq!(names, SERIES_NAMES);
    assert_eq!(Token::Series(9).name(), "series.1");
    assert_eq!(Token::Series(0).name(), "series.1", "there is no series 0");
    assert_eq!(Token::Series(u8::MAX).name(), "series.7");
}

#[test]
fn a_charts_colors_stay_apart_in_the_dark_and_the_light_scheme_and_are_three_in_high_contrast() {
    for (name, table) in SCHEMES {
        let resolved = scheme(table);
        let mut colors: Vec<Color> =
            (1..=8).map(|number| resolved.color(Token::Series(number))).collect();
        assert_eq!(colors[0], colors[if table == Some("high-contrast") { 3 } else { 0 }], "{name}");
        colors.sort_by_key(|color| (color.red, color.green, color.blue));
        colors.dedup();
        let apart = if table == Some("high-contrast") { 3 } else { 8 };
        assert_eq!(colors.len(), apart, "{name}: the shapes and dashes tell the rest apart");
    }
}
