// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Numbers as sheets show them.

use super::{Shown, Styles, by_code};

/// Styles 1 to 7: a date, a date with its time, a time, a percentage, one of
/// its own, a span of hours and a number.
const STYLES: &[u8] = b"<s><numFmts><numFmt numFmtId=\"164\" formatCode=\"0.0%\"/></numFmts>\
    <cellStyleXfs><xf numFmtId=\"9\"/></cellStyleXfs><cellXfs><xf numFmtId=\"0\"/>\
    <xf numFmtId=\"14\"/><xf numFmtId=\"22\"/><xf numFmtId=\"21\"/><xf numFmtId=\"10\"/>\
    <xf numFmtId=\"164\"/><xf numFmtId=\"46\"/><xf numFmtId=\"4\"/></cellXfs></s>";

fn shows(styles: &Styles, value: &str, style: u32, shown: &str) {
    let found = styles.show(value, Some(&style.to_string()));
    assert_eq!(found.as_deref(), Some(shown), "{value} as {style}");
}

#[test]
fn a_number_is_shown_by_its_cell_s_style() {
    let styles = Styles::read(STYLES);
    shows(&styles, "46380", 1, "2026-12-24");
    shows(&styles, "46380.586805555555", 2, "2026-12-24 14:05");
    shows(&styles, "0.58690972222", 3, "14:05:09");
    shows(&styles, "0.1234", 4, "12.34%");
    shows(&styles, "0.1234", 5, "12.3%");
    shows(&styles, "1.5", 6, "36:00:00");
    shows(&styles, "1234.5", 7, "1234.5");
    shows(&styles, "0.30000000000000004", 0, "0.3");
    shows(&styles, "-0", 0, "0");
    shows(&styles, "1.0000000000000000E+300", 0, "1E+300");
    shows(&styles, "2.5e-12", 0, "2.5E-12");
    shows(&styles, "12345678901234567", 0, "12345678901234600");
    // A day no sheet has, and a style the workbook does not have.
    shows(&styles, "-1", 1, "-1");
    shows(&styles, "3000000", 1, "3000000");
    shows(&styles, "7", 99, "7");
    for value in ["", "a", "NaN", "inf", "1e999"] {
        assert_eq!(styles.show(value, Some("1")), None, "{value}");
    }
    assert_eq!(styles.show("5", None).as_deref(), Some("5"));
}

#[test]
fn days_are_counted_from_1900_or_1904() {
    let mut styles = Styles::read(STYLES);
    let days = [
        ("1", "1900-01-01"),
        ("59", "1900-02-28"),
        ("60", "1900-02-29"),
        ("61", "1900-03-01"),
        ("2958465", "9999-12-31"),
    ];
    for (day, date) in days {
        shows(&styles, day, 1, date);
    }
    styles.from_1904 = true;
    shows(&styles, "0", 1, "1904-01-01");
    shows(&styles, "44918", 1, "2026-12-24");
}

#[test]
fn a_format_s_code_says_what_its_number_is() {
    let codes = [
        ("General", Shown::Plain),
        ("#,##0.00;[Red]-#,##0.00", Shown::Plain),
        ("0\" days\"", Shown::Plain),
        ("0.00E+00", Shown::Plain),
        ("d\\ mmmm\\ yyyy", Shown::Date),
        ("mmm", Shown::Date),
        ("[$-409]m/d/yy h:mm AM/PM;@", Shown::DateAndTime),
        ("h:mm", Shown::Time),
        ("mm:ss.0", Shown::Time),
        ("[h]:mm", Shown::Span),
        ("0.000%", Shown::Percent(3)),
        ("0\\%", Shown::Plain),
        ("\"", Shown::Plain),
        ("[", Shown::Plain),
    ];
    for (code, shown) in codes {
        assert_eq!(by_code(code), shown, "{code}");
    }
}
