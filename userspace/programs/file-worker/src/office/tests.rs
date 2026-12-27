// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Documents made here of the parts that are read.

use file_work::inside::{Fact, LINES_MAX, Nothing, Part, What};

use super::{is_one, picture, preview, words};
use crate::archives::tests::{Member, zip};
use crate::given::tests::given;
use crate::pictures::tests::png;

fn package(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let members: Vec<Member> =
        parts.iter().map(|&(name, bytes)| Member::new(name, bytes)).collect();
    zip(&members)
}

fn types(kind: &str, main: &str) -> Vec<u8> {
    format!(
        "<Types><Override PartName=\"/{main}\" \
         ContentType=\"application/vnd.openxmlformats-officedocument.{kind}.main+xml\"/></Types>"
    )
    .into_bytes()
}

const CORE: &[u8] = b"<p><dc:title>A &amp; B&nbsp;</dc:title><dc:creator>Ada</dc:creator></p>";

fn docx(body: &str) -> Vec<u8> {
    let types = types("wordprocessingml.document", "word/document.xml");
    let document = format!("<w:document><w:body>{body}</w:body></w:document>");
    package(&[
        ("[Content_Types].xml", &types),
        ("docProps/core.xml", CORE),
        ("docProps/app.xml", b"<p><Pages>3</Pages></p>"),
        ("docProps/thumbnail.png", &png(8, 4, [1, 2, 3])),
        ("word/document.xml", document.as_bytes()),
    ])
}

fn sample() -> Vec<u8> {
    docx(
        "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Head</w:t></w:r></w:p>\
         <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r><w:r><w:t xml:space=\"preserve\"> \
         and </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>&#x3c0;</w:t></w:r><w:r><w:tab/>\
         <w:t>x</w:t></w:r></w:p>",
    )
}

fn workbook() -> Vec<u8> {
    let types = types("spreadsheetml.sheet", "xl/workbook.xml");
    package(&[
        ("[Content_Types].xml", &types),
        ("xl/workbook.xml", b"<w><sheets><sheet name=\"One\" r:id=\"r1\"/></sheets></w>"),
        (
            "xl/_rels/workbook.xml.rels",
            b"<r><Relationship Id=\"r1\" Target=\"worksheets/s.xml\"/></r>",
        ),
        ("xl/sharedStrings.xml", b"<s><si><r><t>na</t></r><r><t>me</t></r></si></s>"),
        (
            "xl/worksheets/s.xml",
            b"<w><row><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\"><f>1+1</f><v>2</v></c></row>\
              <row><c t=\"inlineStr\"><is><t>in</t></is></c></row></w>",
        ),
    ])
}

fn slides() -> Vec<u8> {
    let types = types("presentationml.presentation", "ppt/presentation.xml");
    let slide = b"<s><p:sp><p:nvPr><p:ph type=\"title\"/></p:nvPr><a:p><a:r><a:t>Top</a:t></a:r>\
        </a:p></p:sp><p:sp><a:p><a:r><a:rPr b=\"1\"/><a:t>strong</a:t></a:r></a:p></p:sp></s>";
    package(&[
        ("[Content_Types].xml", &types),
        ("ppt/presentation.xml", b"<p><sldId id=\"256\" r:id=\"r2\"/></p>"),
        (
            "ppt/_rels/presentation.xml.rels",
            b"<r><Relationship Id=\"r2\" Target=\"/ppt/slides/a.xml\"/></r>",
        ),
        ("ppt/slides/a.xml", slide),
    ])
}

fn open_document() -> Vec<u8> {
    open_document_of("text")
}

fn open_document_of(kind: &str) -> Vec<u8> {
    let kind = format!("application/vnd.oasis.opendocument.{kind}");
    let content = b"<d><style:style style:name=\"T1\"><style:text-properties \
        fo:font-style=\"italic\"/></style:style><text:h>Head</text:h><text:p>a<text:s text:c=\"2\"/>\
        <text:span text:style-name=\"T1\">b</text:span></text:p><table:table-row><table:table-cell>\
        <text:p>1</text:p></table:table-cell><table:table-cell/><table:table-cell><text:p>2</text:p>\
        </table:table-cell></table:table-row></d>";
    package(&[
        ("mimetype", kind.as_bytes()),
        ("content.xml", content),
        (
            "meta.xml",
            b"<m><dc:title>T</dc:title><dc:creator>Bo</dc:creator>\
              <meta:document-statistic meta:page-count=\"2\"/></m>",
        ),
        ("Thumbnails/thumbnail.png", &png(2, 2, [0; 3])),
    ])
}

fn book() -> Vec<u8> {
    package(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", b"<c><rootfile full-path=\"o/p.opf\"/></c>"),
        (
            "o/p.opf",
            b"<package><metadata><dc:title>Book</dc:title><meta name=\"cover\" content=\"i\"/>\
              </metadata><manifest><item id=\"c\" href=\"c%201.xhtml\"/>\
              <item id=\"i\" href=\"../cover.png\"/></manifest><spine><itemref idref=\"c\"/>\
              </spine></package>",
        ),
        (
            "o/c 1.xhtml",
            b"<html><head><title>no</title></head><body><h1>One</h1><p>two&nbsp;\n   <em>three</em> \
              <b>four</b>.</p><p>caf&eacute;&mdash;&unheard;no</p></body></html>",
        ),
        ("cover.png", &png(2, 2, [0; 3])),
    ])
}

const RTF: &[u8] = b"{\\rtf1\\ansi{\\fonttbl{\\f0 Font;}}{\\info{\\title T}{\\author Cy}}\
    {\\*\\other no}one {\\b two}\\par\r\n\\'80\\u960?\\tab x\\par}";

/// The first lines of a document and what its parts are.
fn lines(name: &str, bytes: &[u8]) -> (String, Vec<(String, What)>) {
    let text = preview(given(name, bytes), 64).unwrap().preview.text.unwrap();
    let part =
        |part: &Part| (text.text[part.start as usize..part.end as usize].to_owned(), part.what);
    let parts = text.parts.iter().map(part).collect();
    (text.text, parts)
}

fn owned(parts: &[(&str, What)]) -> Vec<(String, What)> {
    parts.iter().map(|&(words, what)| (words.to_owned(), what)).collect()
}

#[test]
fn a_word_document_gives_its_facts_picture_and_text() {
    let look = preview(given("a.docx", &sample()), 64).unwrap();
    let title = Fact::Title("A & B".into());
    assert_eq!(look.preview.facts, [title, Fact::Author("Ada".into()), Fact::Pages(3)]);
    assert_eq!(look.preview.picture.map(|it| (it.width, it.height)), Some((8, 4)));
    let (text, parts) = lines("a.docx", &sample());
    assert_eq!(text, "Head\nbold and π\tx");
    let expected = [("Head", What::Heading), ("bold", What::Strong), ("π", What::Emphasis)];
    assert_eq!(parts, owned(&expected));
    assert_eq!(picture(given("a.docx", &sample()), 4).unwrap().picture.width, 4);
}

#[test]
fn a_sheet_is_cells_in_columns() {
    let (text, parts) = lines("a.xlsx", &workbook());
    assert_eq!(text, "One\nname    2\nin");
    assert_eq!(parts, owned(&[("One", What::Heading)]));
    let open = open_document_of("spreadsheet");
    assert_eq!(lines("a.ods", &open).0, "Head\na  b\n   1    2");
    // Whoever looks for words finds those of the file.
    assert_eq!(words(given("a.ods", &open), 100).unwrap().text, "Head\na  b\n1\t\t2\n");
}

#[test]
fn a_sheet_s_dates_and_truths_are_shown_as_it_shows_them() {
    let types = types("spreadsheetml.sheet", "xl/workbook.xml");
    let file = package(&[
        ("[Content_Types].xml", &types),
        (
            "xl/workbook.xml",
            b"<w><workbookPr date1904=\"1\"/><sheets><sheet name=\"One\" r:id=\"r1\"/></sheets></w>",
        ),
        (
            "xl/_rels/workbook.xml.rels",
            b"<r><Relationship Id=\"r1\" Target=\"s.xml\"/></r>",
        ),
        ("xl/styles.xml", b"<s><cellXfs><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/></cellXfs></s>"),
        (
            "xl/s.xml",
            b"<w><row><c s=\"1\"><v>44918</v></c><c t=\"b\"><v>1</v></c><c t=\"b\"><v>0</v></c>\
              <c t=\"str\" s=\"1\"><v>5</v></c><c t=\"n\"><v>0.30000000000000004</v></c></row></w>",
        ),
    ]);
    assert_eq!(lines("a.xlsx", &file).0, "One\n2026-12-24  TRUE  FALSE  5  0.3");
}

#[test]
fn slides_open_documents_books_and_rtf_give_their_text() {
    let (text, parts) = lines("a.pptx", &slides());
    assert_eq!(text, "Top\nstrong");
    assert_eq!(parts, owned(&[("Top", What::Heading), ("strong", What::Strong)]));
    let (text, parts) = lines("a.odt", &open_document());
    assert_eq!(text, "Head\na  b\n1\t\t2");
    assert_eq!(parts, owned(&[("Head", What::Heading), ("b", What::Emphasis)]));
    let (text, parts) = lines("a.epub", &book());
    assert_eq!(text, "One\ntwo three four.\ncafé—no");
    let expected = [("One", What::Heading), ("three", What::Emphasis), ("four", What::Strong)];
    assert_eq!(parts, owned(&expected));
    assert!(picture(given("a.epub", &book()), 64).is_ok());
    let (text, parts) = lines("a.rtf", RTF);
    assert_eq!(text, "one two\n€π\tx");
    assert_eq!(parts, owned(&[("two", What::Strong)]));
    let look = preview(given("a.rtf", RTF), 64).unwrap();
    assert_eq!(look.preview.facts, [Fact::Title("T".into()), Fact::Author("Cy".into())]);
}

#[test]
fn rtf_s_bytes_are_in_the_code_page_of_their_font_or_file() {
    let rtf = b"{\\rtf1\\ansi\\ansicpg1251\\deff0{\\fonttbl{\\f0 A;}{\\f1\\fcharset128 B;}\
        {\\*\\f2\\fcharset161{\\*\\panose 0}C;}}{\\info{\\title \\'cc\\'e8\\'f0}}\
        \\'cc\\'e8\\'f0 {\\f1 \\'93\\'fa\\'96{\\b }\\'83n\\'83\r\n\\'8d} {\\f2 \\'e1}\\f0  \\'e1\\par\
        \\uc1\\u-10179?\\u-8704?\\u-10179?x\\u-8704?\\u233 e}";
    let text = preview(given("a.rtf", rtf), 64).unwrap();
    assert_eq!(text.preview.facts, [Fact::Title("Мир".into())]);
    // A letter cut in two by a group is lost, as is half of one.
    assert_eq!(text.preview.text.unwrap().text, "Мир 日ハロ α б\n😀xé");
}

#[test]
fn words_and_lines_are_only_so_many() {
    let text = words(given("a.docx", &sample()), 7).unwrap();
    assert_eq!(
        (text.text.as_str(), text.more, text.title.as_deref()),
        ("Head\nbo", true, Some("A & B"))
    );
    let long = docx(&"<w:p><w:r><w:t>x</w:t></w:r></w:p>".repeat(LINES_MAX + 5));
    let shown = preview(given("a.docx", &long), 64).unwrap().preview.text.unwrap();
    assert_eq!((shown.text.lines().count(), shown.more), (LINES_MAX, true));
    assert!(!words(given("a.docx", &long), 1 << 20).unwrap().more);
}

#[test]
fn only_documents_are_taken_for_documents() {
    for plain in [package(&[("a.txt", b"x")]), package(&[("classes.dex", b"x")])] {
        assert!(!is_one(&mut given("a.zip", &plain)));
    }
    assert!(is_one(&mut given("a", &book())));
    let types = types("wordprocessingml.document", "word/document.xml");
    let empty = package(&[("[Content_Types].xml", &types)]);
    assert_eq!(preview(given("a.docx", &empty), 64), Err(Nothing::Damaged));
    assert_eq!(picture(given("a.rtf", RTF), 64), Err(Nothing::Unknown));
}

#[test]
fn deep_nesting_ends_the_reading() {
    let deep = docx(&format!("{}<w:t>x</w:t>", "<w:a>".repeat(300)));
    assert_eq!(preview(given("a.docx", &deep), 64).unwrap().preview.text, None);
    let groups = [b"{\\rtf1".to_vec(), vec![b'{'; 300]].concat();
    assert_eq!(preview(given("a.rtf", &groups), 64), Err(Nothing::TooLarge));
}

#[test]
fn no_cut_and_no_changed_byte_is_more_than_damage() {
    let two_bytes = b"{\\rtf1\\ansicpg932 \\'93\\'fa\\u-10179?\\u-8704?}".to_vec();
    let samples =
        [sample(), workbook(), slides(), open_document(), book(), RTF.to_vec(), two_bytes];
    for whole in samples {
        for at in 0..whole.len() {
            let _ = preview(given("a", &whole[..at]), 16);
            for change in [1, 0x80, 0xff] {
                let mut changed = whole.clone();
                changed[at] ^= change;
                let _ = preview(given("a", &changed), 16);
                let _ = words(given("a", &changed), 100);
            }
        }
    }
}
