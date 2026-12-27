// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is wrong with single characters, in every kind: characters that hide
//! or turn the text around (CVE-2021-42574), lines that end in different
//! ways, and, in settings, spaces that only look like spaces.

use std::ops::Range;

use crate::finding::{EDITS_MAX, Finding, Fix, Report, Severity};
use crate::stop::Stop;
use crate::what::{FixKind, What, code_of};

/// Whether `c` looks like a space and is none that programs read as one.
pub(crate) fn is_odd_space(c: char) -> bool {
    matches!(
        c,
        '\u{b}' | '\u{c}' | '\u{85}' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// Whether `c` is drawn as nothing: Unicode's default ignorable characters,
/// which the controls of the direction of text are among.
fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fff8}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}'
    )
}

/// Whether the letters of `c`'s script join or part by the joiners.
fn joins(c: char) -> bool {
    matches!(
        c,
        // Arabic, Syriac, Thaana and N'Ko.
        '\u{600}'..='\u{8ff}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'
            // The scripts of India and Sri Lanka.
            | '\u{900}'..='\u{dff}'
            // Myanmar, Khmer, Mongolian, and their kin.
            | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{18af}' | '\u{a800}'..='\u{abff}'
            | '\u{10a00}'..='\u{11fff}' | '\u{1e900}'..='\u{1e95f}'
    )
}

/// Whether `c` can be a picture that a joiner builds a larger one from.
fn pictured(c: char) -> bool {
    matches!(
        c,
        '\u{2194}'..='\u{2bff}' | '\u{fe0f}' | '\u{1f000}'..='\u{1faff}'
    )
}

/// Whether the ignorable `c` between `before` and `after` does what it is
/// for, and so hides nothing.
fn belongs(c: char, before: Option<char>, after: Option<char>) -> bool {
    let before_is = |test: fn(char) -> bool| before.is_some_and(test);
    let after_is = |test: fn(char) -> bool| after.is_some_and(test);
    match c {
        // Joiners in emoji and in scripts that need them.
        '\u{200d}' => {
            (before_is(pictured) && after_is(pictured))
                || before_is(joins) && !after_is(|c| c == '\u{200d}')
        }
        '\u{200c}' => before_is(joins) && after_is(joins),
        // Which form of the character before is drawn: of an emoji, a
        // keycap's digit, a mathematical sign or an ideograph, never of a
        // plain letter.
        '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' => before_is(|b| {
            b.is_ascii_digit() || matches!(b, '#' | '*') || (!b.is_ascii() && !is_ignorable(b))
        }),
        '\u{180b}'..='\u{180d}' | '\u{180f}' => before_is(|b| matches!(b, '\u{1800}'..='\u{18af}')),
        // The tags that spell a flag after the black flag.
        '\u{e0020}'..='\u{e007f}' => {
            before_is(|b| matches!(b, '\u{1f3f4}' | '\u{e0020}'..='\u{e007e}'))
        }
        _ => false,
    }
}

/// The first character of `text` that TOML and JSON hold in no form but an
/// escape: a control character other than tab and the ends of lines.
pub(crate) fn first_control(text: &str) -> Option<(usize, char)> {
    let refused = |c: char| (c < ' ' || c == '\u{7f}') && !matches!(c, '\t' | '\n' | '\r');
    text.char_indices().find(|&(_, c)| refused(c))
}

/// Reports the characters of `text` that hide.
pub(crate) fn hidden(text: &str, stop: &Stop<'_>, report: &mut Report) {
    let mut before = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if stop.at(at) {
            return;
        }
        // A byte order mark at the start is the file's own business.
        if is_ignorable(c) && !(at == 0 && c == '\u{feff}') {
            let after = chars.peek().map(|&(_, after)| after);
            if !belongs(c, before, after) {
                let range = at..at + c.len_utf8();
                let fix = Fix::one(FixKind::Remove, range.clone(), "");
                let what = What::Hidden { code: code_of(c) };
                report.add(Finding::advice(range, what).fixed_by(fix));
            }
        }
        before = Some(c);
    }
}

/// Reports the spaces that look like spaces and are none, outside the
/// ranges `quiet` (strings and comments, in the text's order). The severity
/// is what the file's reader makes of one.
pub(crate) fn odd_spaces(
    text: &str,
    quiet: &[Range<usize>],
    severity: Severity,
    stop: &Stop<'_>,
    report: &mut Report,
) {
    let mut quiet = quiet.iter().peekable();
    for (at, c) in text.char_indices() {
        if stop.at(at) {
            return;
        }
        while quiet.next_if(|range| range.end <= at).is_some() {}
        if is_odd_space(c) && quiet.peek().is_none_or(|range| range.start > at) {
            let range = at..at + c.len_utf8();
            let fix = Fix::one(FixKind::PlainSpace, range.clone(), " ");
            let what = What::OddSpace { code: code_of(c) };
            report.add(Finding::new(range, severity, what).fixed_by(fix));
        }
    }
}

/// The endings of lines.
const ENDINGS: [&str; 3] = ["\n", "\r\n", "\r"];

/// Each line ending of `text`: where it is and which of [`ENDINGS`].
fn endings(text: &str) -> impl Iterator<Item = (usize, usize)> {
    let bytes = text.as_bytes();
    (0..bytes.len()).filter_map(move |at| match bytes[at] {
        b'\n' if at > 0 && bytes[at - 1] == b'\r' => None,
        b'\n' => Some((at, 0)),
        b'\r' if bytes.get(at + 1) == Some(&b'\n') => Some((at, 1)),
        b'\r' => Some((at, 2)),
        _ => None,
    })
}

/// The ending most lines of `text` have; a line feed where there is none.
pub(crate) fn main_ending(text: &str) -> &'static str {
    let mut counts = [0usize; 3];
    for (_, ending) in endings(text) {
        counts[ending] += 1;
    }
    let most = (0..3).rev().max_by_key(|&ending| counts[ending]).unwrap_or(0);
    ENDINGS[most]
}

/// Says once for the file that its lines end in different ways.
pub(crate) fn mixed_endings(text: &str, stop: &Stop<'_>, report: &mut Report) {
    if stop.now() {
        return;
    }
    let main = main_ending(text);
    let others = || endings(text).filter(|&(_, ending)| ENDINGS[ending] != main);
    let Some((first, ending)) = others().next() else {
        return;
    };
    let what = What::MixedEndings { count: others().count() };
    let finding = Finding::new(first..first + ENDINGS[ending].len(), Severity::Note, what);
    report.add(with_endings(finding, others(), main));
}

/// `finding` with the fix that writes each of `endings` as `wanted`, if that
/// is no more changes than a fix may make.
fn with_endings(
    finding: Finding,
    endings: impl Iterator<Item = (usize, usize)>,
    wanted: &str,
) -> Finding {
    let edits: Vec<(Range<usize>, String)> = endings
        .take(EDITS_MAX + 1)
        .map(|(at, ending)| (at..at + ENDINGS[ending].len(), wanted.to_string()))
        .collect();
    if edits.len() > EDITS_MAX {
        return finding;
    }
    finding.fixed_by(Fix { what: FixKind::SameEndings, edits })
}

/// Reports carriage returns that stand alone, which TOML refuses anywhere:
/// once for the file, since one program wrote all of them. Says whether
/// there are any.
pub(crate) fn lone_returns(text: &str, report: &mut Report) -> bool {
    let lone = || endings(text).filter(|&(_, ending)| ENDINGS[ending] == "\r");
    let Some((first, _)) = lone().next() else {
        return false;
    };
    let main = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let finding = Finding::mistake(first..first + 1, What::ReturnAlone);
    report.add(with_endings(finding, lone(), main));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, look: fn(&str, &Stop<'_>, &mut Report)) -> Vec<Finding> {
        let stop = Stop::new(&|| false);
        let mut report = Report::default();
        look(text, &stop, &mut report);
        report.finish(text, false).listed
    }

    fn codes(text: &str) -> Vec<String> {
        found(text, hidden)
            .into_iter()
            .map(|finding| match finding.what {
                What::Hidden { code } => code,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn characters_that_turn_text_around_or_take_no_room_are_found() {
        let text = "if admin\u{202e} \u{2066}x\u{2069}\u{200b}y\u{ad}z\u{feff}";
        let expected = ["U+202E", "U+2066", "U+2069", "U+200B", "U+00AD", "U+FEFF"];
        assert_eq!(codes(text), expected);
        assert_eq!(codes("\u{feff}a"), Vec::<String>::new());
        assert_eq!(codes("a\u{200d}b\u{fe0f}"), ["U+200D", "U+FE0F"]);
    }

    #[test]
    fn joiners_in_emoji_and_in_scripts_that_need_them_hide_nothing() {
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        let flag = "\u{1f3f4}\u{e0067}\u{e0062}\u{e007f} \u{1f3f3}\u{fe0f}\u{200d}\u{1f308}";
        let persian = "\u{645}\u{6cc}\u{200c}\u{62e}";
        let hindi = "\u{915}\u{94d}\u{200d}";
        for text in [family, flag, persian, hindi, "1\u{fe0f}\u{20e3}"] {
            assert_eq!(codes(text), Vec::<String>::new(), "{text:?}");
        }
    }

    #[test]
    fn mixed_line_endings_are_one_note_with_every_line_in_its_fix() {
        let findings = found("a\r\nb\nc\r\nd\r", mixed_endings);
        let [finding] = &findings[..] else { panic!("{findings:?}") };
        assert_eq!(finding.severity, Severity::Note);
        assert_eq!(finding.what, What::MixedEndings { count: 2 });
        assert_eq!(finding.range, 4..5);
        let edits = vec![(4..5, "\r\n".to_string()), (9..10, "\r\n".to_string())];
        assert_eq!(finding.fix.as_ref().map(|fix| &fix.edits), Some(&edits));
        assert!(found("a\nb\n", mixed_endings).is_empty());
    }
}
