// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The report's two forms: Markdown for the page of a job's run, and an HTML
//! page with the pictures that differ, which Markdown there cannot show.
//!
//! The names of tests and pictures and what a test wrote come from the code
//! that is tested, which on a pull request is a stranger's. All of it is
//! escaped, and the Markdown is written as HTML where it stands, so that
//! none of it is read as a link or a picture.

use std::fmt::Write as _;

use app_build::Result;

use super::{App, Checked, Ended, Job, Packed, Picture, Step, Tested, package_name};
use crate::outside;
use crate::publish::page::{escaped, held};
use crate::say::{printable, size_in_words};

/// How many findings, failed tests, pictures and permissions are shown, and
/// how many bytes of HTML of what a test wrote. GitHub shows nothing of a
/// step whose report is over a megabyte, which these keep it below.
const FINDINGS_MOST: usize = 50;
const FAILED_MOST: usize = 30;
const PICTURES_MOST: usize = 60;
const ASKS_MOST: usize = 40;
const OUTPUT_MOST: usize = 16 << 10;
/// The longest line, in bytes of HTML.
const LINE_MOST: usize = 500;
/// The biggest picture that is shown.
const PICTURE_MOST: u64 = 8 << 20;

const STYLE: &str = include_str!("pictures.css");

/// What the report says that no command left.
#[derive(Clone, Copy, Debug, Default)]
pub struct Links<'a> {
    /// Where people get the package.
    pub package: Option<&'a str>,
    /// Where they see the pictures.
    pub pictures: Option<&'a str>,
    /// What the size is compared with.
    pub than: Option<&'a str>,
    /// What is in the names of this job's files.
    pub mark: Option<&'a str>,
}

/// How a row of the report stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    Good,
    /// A person should look at it.
    Look,
    Bad,
    /// It did not run.
    Not,
}

impl Stands {
    const fn mark(self) -> &'static str {
        match self {
            Stands::Good => "🟢",
            Stands::Look => "🟠",
            Stands::Bad => "🔴",
            Stands::Not => "⚪",
        }
    }
}

/// A row of the report. Its text is HTML.
struct Row {
    stands: Stands,
    name: &'static str,
    text: String,
    seconds: Option<f64>,
}

fn count_of(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {many}") }
}

/// `8 s`, `1 min 4 s`.
fn time(seconds: f64) -> String {
    // A job ends long before a number of seconds is out of range.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let seconds = seconds.round().max(0.0) as u64;
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
}

/// The row of a command that left nothing.
fn without(name: &'static str, ended: Option<&Ended>) -> Row {
    let (stands, text) = match ended {
        Some(Ended { error: Some(error), .. }) => (Stands::Bad, line(error)),
        Some(_) => (Stands::Not, "Nothing was found".to_string()),
        None => (Stands::Not, "Did not run to its end".to_string()),
    };
    Row { stands, name, text, seconds: ended.map(|ended| ended.seconds) }
}

/// A line of somebody else's words as HTML.
fn line(text: &str) -> String {
    let text = printable(text, LINE_MOST);
    escaped(&text[..fitting(text.chars(), LINE_MOST)])
}

/// How many bytes the first of `letters` have that take no more than `most`
/// as HTML.
fn fitting(letters: impl Iterator<Item = char>, most: usize) -> usize {
    let mut taken = 0;
    let fits = letters.take_while(|letter| {
        taken += escaped(letter.encode_utf8(&mut [0; 4])).len();
        taken <= most
    });
    fits.map(char::len_utf8).sum()
}

fn checked(step: &Step<Checked>) -> Row {
    let ended = step.ended.as_ref();
    let Some(found) = &step.found else { return without("Check", ended) };
    let looked_at = match found.previews {
        0 => String::new(),
        some => format!(" in {}", count_of(some, "preview", "previews")),
    };
    let (stands, text) = match (found.errors.len(), found.advice.len()) {
        (0, 0) => (Stands::Good, format!("Nothing found{looked_at}")),
        (0, advice) => (Stands::Look, format!("{advice} to think about{looked_at}, below")),
        (errors, _) => (Stands::Bad, format!("{errors} to fix, below")),
    };
    Row { stands, name: "Check", text, seconds: ended.map(|ended| ended.seconds) }
}

fn tested(step: &Step<Tested>) -> Vec<Row> {
    let ended = step.ended.as_ref();
    let seconds = ended.map(|ended| ended.seconds);
    let Some(found) = &step.found else { return vec![without("Tests", ended)] };
    let ran = found.passed + found.failed.len();
    let there = match found.on_a_dukovo {
        0 => String::new(),
        some => format!(", {some} of them on a Dukovo"),
    };
    let (stands, text) = match found.failed.len() {
        0 => (Stands::Good, format!("{ran} passed{there}")),
        failed => (Stands::Bad, format!("{failed} of {ran} failed, below")),
    };
    let mut rows = vec![Row { stands, name: "Tests", text, seconds }];
    if found.pictures > 0 || !found.differing.is_empty() {
        let (stands, text) = match found.differing.len() {
            0 => (Stands::Good, format!("{} as they were", found.pictures)),
            1 => (Stands::Look, format!("1 of {} differs, below", found.pictures)),
            some => (Stands::Look, format!("{some} of {} differ, below", found.pictures)),
        };
        rows.push(Row { stands, name: "Pictures", text, seconds: None });
    }
    rows
}

fn packed(step: &Step<Packed>, than: Option<&str>) -> Vec<Row> {
    let Some(found) = &step.found else {
        return vec![without("Package", step.ended.as_ref())];
    };
    let asks = found.asks.iter().take(ASKS_MOST).map(|(name, why)| {
        let why = if why.is_empty() { String::new() } else { format!(", \"{}\"", line(why)) };
        format!("<b>{}</b>{why}", line(name))
    });
    let mut asks = asks.collect::<Vec<_>>().join("; ");
    if let Some(more @ 1..) = found.asks.len().checked_sub(ASKS_MOST) {
        let _ = write!(asks, "; and {more} more, in the log");
    }
    let text = match (found.is_compared, found.asks.len()) {
        (true, 0) => "Asks for nothing more".to_string(),
        (true, 1) => format!("Asks for one thing more: {asks}"),
        (true, some) => format!("Asks for {some} things more: {asks}"),
        (false, 0) => "Asks for nothing".to_string(),
        (false, _) => format!("Asks for {asks}"),
    };
    let size = size_in_words(found.bytes);
    let than = than.map_or_else(|| "the one before".to_string(), line);
    let text_of_size = match found.before {
        Some(before) if size_in_words(found.bytes.abs_diff(before)) != size_in_words(0) => {
            let by = size_in_words(found.bytes.abs_diff(before));
            let way = if found.bytes > before { "more" } else { "less" };
            format!("{size}, {by} {way} than {than}")
        }
        Some(_) => format!("{size}, as {than}"),
        None => size,
    };
    let row = |name, text| Row { stands: Stands::Good, name, text, seconds: None };
    vec![row("Permissions", text), row("Size", text_of_size)]
}

/// The line below the title: how much there is to look at, and what it took.
fn heading(job: &Job, rows: &[Row]) -> String {
    let count = |stands| rows.iter().filter(|row| row.stands == stands).count();
    let mut text = match (count(Stands::Bad), count(Stands::Look)) {
        (0, 0) => "Nothing to look at.".to_string(),
        (0, 1) => "One thing to look at.".to_string(),
        (0, some) => format!("{some} things to look at."),
        (1, _) => "One thing to put right.".to_string(),
        (some, _) => format!("{some} things to put right."),
    };
    let ended = [&job.check.ended, &job.test.ended, &job.pack.ended];
    let took: f64 = ended.into_iter().flatten().map(|ended| ended.seconds).sum();
    let _ = write!(text, " {}", time(took));
    if let Some(found) = job.test.found.as_ref().filter(|found| found.on_a_dukovo > 0) {
        let with = if found.is_fast { "with KVM" } else { "without KVM, which is slow" };
        let _ = write!(text, ", on a machine {with}");
    }
    text + "."
}

/// The report of `job` as Markdown.
pub fn markdown(job: &Job, links: &Links<'_>) -> String {
    let mut rows = tested(&job.test);
    rows.insert(1, checked(&job.check));
    rows.extend(packed(&job.pack, links.than));

    let mut out = format!("<h2>{}", line(&job.app.title()));
    if !job.app.sdk.is_empty() {
        let _ = write!(out, " on Dukovo SDK {}", line(&job.app.sdk));
    }
    out.push_str("</h2>\n\n");
    // Writing to a string does not fail.
    let _ = writeln!(out, "{}\n\n<table>", heading(job, &rows));
    for Row { stands, name, text, seconds } in &rows {
        let took = seconds.map_or_default(time);
        let mark = stands.mark();
        let _ = writeln!(
            out,
            "<tr><td>{mark}</td><td><b>{name}</b></td><td>{text}</td><td>{took}</td></tr>"
        );
    }
    out.push_str("</table>\n");
    if let Some(found) = &job.check.found {
        findings(&mut out, "To fix", &found.errors);
        findings(&mut out, "To think about", &found.advice);
    }
    if let Some(found) = &job.test.found {
        failed(&mut out, found);
        differing(&mut out, found, links.pictures);
    }
    if let (Some(found), Some(at)) = (&job.pack.found, links.package) {
        let file = line(&package_name(found, links.mark));
        let _ = writeln!(
            out,
            "\n<p>📦 <a href=\"{}\"><b>{file}</b></a>, {}<br>To try it: \
             <code>dukovo run {file}</code></p>",
            escaped(at),
            size_in_words(found.bytes)
        );
    }
    out
}

fn findings(out: &mut String, title: &str, findings: &[String]) {
    if findings.is_empty() {
        return;
    }
    let _ = write!(out, "\n<h3>{title}</h3>\n\n<ul>\n");
    for finding in findings.iter().take(FINDINGS_MOST) {
        let _ = writeln!(out, "<li>{}</li>", line(finding));
    }
    out.push_str("</ul>\n");
    if let Some(more @ 1..) = findings.len().checked_sub(FINDINGS_MOST) {
        let _ = writeln!(out, "\nAnd {more} more, in the log.");
    }
}

fn failed(out: &mut String, found: &Tested) {
    if found.failed.is_empty() {
        return;
    }
    out.push_str("\n<h3>What failed</h3>\n");
    for test in found.failed.iter().take(FAILED_MOST) {
        let output = test.output.trim_end();
        let from = output.len() - fitting(output.chars().rev(), OUTPUT_MOST);
        // An element of its own, after an empty line: what is in it is text
        // up to its end, with the empty lines a test wrote.
        let _ = write!(
            out,
            "\n<details><summary><code>{}</code></summary>\n\n<pre>\n{}\n</pre>\n\n</details>\n",
            line(&test.name),
            escaped(&output[from..])
        );
    }
    if let Some(more @ 1..) = found.failed.len().checked_sub(FAILED_MOST) {
        let _ = writeln!(out, "\nAnd {more} more, in the log.");
    }
}

fn differing(out: &mut String, found: &Tested, at: Option<&str>) {
    let Some(first) = found.differing.first() else { return };
    out.push_str("\n<h3>Pictures that differ</h3>\n\n<ul>\n");
    for picture in found.differing.iter().take(PICTURES_MOST) {
        let new = if picture.before.is_none() { ", which is new" } else { "" };
        let _ = writeln!(out, "<li>{}{new}</li>", line(&picture.name));
    }
    // An element, so that a name in it is no Markdown.
    out.push_str("</ul>\n\n<p>");
    if let Some(at) = at {
        let _ =
            write!(out, "<a href=\"{}\"><b>See them beside those before</b></a><br>", escaped(at));
    }
    let _ = writeln!(out, "{}</p>", accept(found.differing.len(), &first.name));
}

/// How to take the pictures if they are right.
fn accept(count: usize, first: &str) -> String {
    let name = if count == 1 { format!(" {}", line(first)) } else { String::new() };
    format!("If it is meant to be so: <code>dukovo test --accept{name}</code> and push.")
}

/// The page with the pictures `differing` of `app`, each beside the one
/// before it.
///
/// # Errors
///
/// If one cannot be read.
pub fn pictures(app: &App, differing: &[Picture]) -> Result<String> {
    let title = format!("{}: pictures that differ", line(&app.title()));
    let mut out = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n<h1>{title}</h1>\n"
    );
    for picture in differing.iter().take(PICTURES_MOST) {
        let _ = writeln!(out, "<section>\n<h2>{}</h2>\n<div>", line(&picture.name));
        let forms = [
            ("Before", picture.before.as_ref()),
            ("Here", Some(&picture.now)),
            ("What differs", picture.differs.as_ref()),
        ];
        for (what, path) in forms {
            let Some(path) = path else { continue };
            let bytes = outside::read_bytes(path, PICTURE_MOST)?;
            let _ = writeln!(
                out,
                "<figure><figcaption>{what}</figcaption><img src=\"{}\" alt=\"\"></figure>",
                held("image/png", &bytes)
            );
        }
        let _ = writeln!(out, "</div>\n<p>{}</p>\n</section>", accept(1, &picture.name));
    }
    if let Some(more @ 1..) = differing.len().checked_sub(PICTURES_MOST) {
        let _ = writeln!(out, "<p>And {more} more.</p>");
    }
    out.push_str("</body>\n</html>\n");
    Ok(out)
}
