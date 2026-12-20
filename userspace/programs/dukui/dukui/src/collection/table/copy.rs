// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Copy puts on the clipboard for rows of a table: plain text with a
//! tab between the cells and a line for each row, and an HTML table, so a
//! spreadsheet takes the rows as they look (section 13.2 of the design).
//!
//! The app makes the rows in its `run` for its Copy command, from the
//! selected rows' keys and the text of each cell it shows, in the order
//! the columns show.

use crate::clipboard::ClipboardData;

/// The rows `rows`, each a list of its cells' text, as the clipboard holds
/// them: plain text with tabs between cells and a line for each row, and
/// an HTML table. A tab or a line break inside a cell becomes a space in
/// the plain text, which would otherwise split the cell.
pub fn table_copy<R, C>(rows: impl IntoIterator<Item = R>) -> ClipboardData
where
    R: IntoIterator<Item = C>,
    C: AsRef<str>,
{
    let mut plain = String::new();
    let mut html = String::from("<table>");
    for row in rows {
        html.push_str("<tr>");
        let mut first = true;
        for cell in row {
            if !first {
                plain.push('\t');
            }
            first = false;
            plain.extend(cell.as_ref().chars().map(|letter| match letter {
                '\t' | '\n' | '\r' => ' ',
                other => other,
            }));
            html.push_str("<td>");
            escape(&mut html, cell.as_ref());
            html.push_str("</td>");
        }
        plain.push('\n');
        html.push_str("</tr>");
    }
    html.push_str("</table>");
    ClipboardData::rich(html, plain)
}

/// Appends `text` to `html` with the characters HTML reads as markup
/// written as references.
fn escape(html: &mut String, text: &str) {
    for letter in text.chars() {
        match letter {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            other => html.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(data: &ClipboardData) -> &str {
        data.as_text().expect("the rows were copied as text")
    }

    fn html(data: &ClipboardData) -> &str {
        data.as_rich().expect("the rows were copied as HTML")
    }

    #[test]
    fn rows_are_lines_of_cells_with_tabs_between_them() {
        let data = table_copy([["a.txt", "30"], ["b.txt", "20"]]);
        assert_eq!(plain(&data), "a.txt\t30\nb.txt\t20\n");
    }

    #[test]
    fn rows_are_also_an_html_table() {
        let data = table_copy([["a.txt", "30"], ["b.txt", "20"]]);
        assert_eq!(
            html(&data),
            "<table><tr><td>a.txt</td><td>30</td></tr><tr><td>b.txt</td><td>20</td></tr></table>"
        );
    }

    #[test]
    fn a_tab_or_a_line_break_in_a_cell_does_not_split_it_in_the_plain_text() {
        let data = table_copy([["one\ttwo\r\nthree"]]);
        assert_eq!(plain(&data), "one two  three\n");
    }

    #[test]
    fn markup_in_a_cell_is_written_as_text_in_the_html() {
        let data = table_copy([["<b>\"R&D\"</b>"]]);
        assert_eq!(
            html(&data),
            "<table><tr><td>&lt;b&gt;&quot;R&amp;D&quot;&lt;/b&gt;</td></tr></table>"
        );
    }

    #[test]
    fn no_rows_are_an_empty_table_and_no_text() {
        let data = table_copy(Vec::<[&str; 0]>::new());
        assert_eq!(html(&data), "<table></table>");
        assert_eq!(plain(&data), "");
    }
}
