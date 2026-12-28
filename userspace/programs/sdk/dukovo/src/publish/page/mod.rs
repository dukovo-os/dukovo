// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page people get an app from (drawing 30 of Phase 24's design): what
//! it is, what it looks like, what it may do, what is new, and one button.
//!
//! It is one HTML file. It has no script, takes nothing from elsewhere and
//! is light or dark as the reader has it. What it says comes from the
//! bundle that the button hands over, so that it cannot promise less than
//! the app asks for, and from the feed. The words between are `page.md`'s,
//! or the first paragraph of the README, and the pictures those of the
//! previews marked `page`.

use std::fmt::Write as _;
use std::path::Path;

use app_build::project::Project;
use app_build::{Error, Result};
use bundle_feed::Version;
use dkv::base64;
use dkv::minisign::PublicKey;
use dkv::zip::Archive;
use manifest::bundle::permissions::{self, YOUR_ACCESS};
use manifest::bundle::{Manifest, from_json};

use super::INSTALLED_FROM;
use crate::say::size_in_words;
use crate::{key, outside, times};

mod pictures;
pub mod store;
mod taken;
mod words;

pub use pictures::PICTURES;
pub(crate) use pictures::size_of;
pub use taken::take;
pub use words::escaped;

/// The page's file.
pub const FILE: &str = "index.html";
/// The biggest page that is read again.
pub const MOST: u64 = 32 << 20;
/// The file of the project with the words of its page.
const WORDS: &str = "page.md";
const README: &str = "README.md";
/// The line by which a page is known as one that `dukovo` wrote.
const GENERATOR: &str = "<meta name=\"generator\" content=\"dukovo publish\">";
/// The most of either that is read.
const WORDS_MOST: u64 = 256 << 10;
/// The biggest icon a bundle has.
const ICON_MOST: u64 = 1 << 20;
/// How many versions are listed.
const LISTED_MOST: usize = 100;
/// How many characters of the key are shown, as an install shows them.
const KEY_SHOWN: usize = 16;

const STYLE: &str = include_str!("page.css");
/// Nothing but what stands in the page is fetched or run, whatever a word
/// in it may be.
const POLICY: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; \
                      base-uri 'none'; form-action 'none'";

/// The parts of a page that a withdrawal or a renewal takes over from the
/// one there is, since the project may be another by then.
const KEPT: [&str; 2] = ["pictures", "about"];

macro_rules! icon {
    ($name:literal) => {
        include_str!(concat!("../../../../../dukui/dukui-render/icons/", $name, ".svg"))
    };
}

/// The icons beside what the app may do, each with its class.
const ICONS: [(&str, &str); 5] = [
    ("ok", icon!("dialog-success")),
    ("net", icon!("network-workgroup")),
    ("files", icon!("folder")),
    ("info", icon!("dialog-information")),
    ("no", icon!("dialog-blocked")),
];

/// What a page is made of.
pub struct Page<'a> {
    /// The project.
    pub project: &'a Project,
    /// Its address, with a `/` at its end.
    pub address: &'a str,
    /// The key that signs the app.
    pub key: &'a PublicKey,
    /// The version people get, with its file.
    pub newest: Option<(&'a Version, &'a [u8])>,
    /// Every version, the newest first.
    pub versions: &'a [Version],
    /// Whether they are test versions.
    pub is_test: bool,
}

/// What of the bundle a page shows.
struct Bundle {
    manifest: Manifest,
    /// Its icon as an address that holds it.
    icon: Option<String>,
}

impl Bundle {
    fn read(package: &[u8]) -> std::result::Result<Bundle, String> {
        let archive = Archive::read(package)?;
        let small = |path: &str, most: u64| {
            let entry = archive.file(path).ok_or_else(|| format!("it has no {path}"))?;
            archive.read_small(entry, most)
        };
        let text = small(dkv::MANIFEST, dkv::signed::MANIFEST_MAX)?;
        let text = String::from_utf8(text).map_err(|why| why.to_string())?;
        let manifest = from_json(&text).map_err(|errors| {
            errors.first().map_or_else(String::new, |error| error.message.clone())
        })?;
        let icon = match &manifest.icon {
            Some(path) => {
                let bytes = small(&path.0, ICON_MOST)?;
                let kind =
                    if bytes.starts_with(b"\x89PNG") { "image/png" } else { "image/svg+xml" };
                Some(held(kind, &bytes))
            }
            None => None,
        };
        Ok(Bundle { manifest, icon })
    }
}

/// An address that holds `bytes`, which are of `kind`.
pub fn held(kind: &str, bytes: &[u8]) -> String {
    format!("data:{kind};base64,{}", base64::encode(bytes))
}

/// Whether `dukovo` wrote the page `html`, and may write the next one in its
/// place.
#[must_use]
pub fn is_ours(html: &str) -> bool {
    html.lines().any(|line| line == GENERATOR)
}

impl Page<'_> {
    /// The page's HTML. `pictures` is the folder of its pictures; without it
    /// they are taken from `old`, the page there is, with its words.
    ///
    /// # Errors
    ///
    /// If the bundle or a file of the project does not read.
    pub fn html(&self, pictures: Option<&Path>, old: Option<&str>) -> Result<String> {
        let bundle = match self.newest {
            Some((version, package)) => Some(
                Bundle::read(package)
                    .map_err(|why| Error::new(format!("{}: {why}", version.path)))?,
            ),
            None => None,
        };
        let app = &self.project.bundle;
        let manifest = bundle.as_ref().map(|bundle| &bundle.manifest);
        let name = manifest.map_or(app.name.as_str(), |manifest| &manifest.name.0);
        let summary = match manifest {
            Some(manifest) => manifest.summary.0.as_str(),
            None => app.summary.as_deref().unwrap_or_default(),
        };
        let kept = match pictures {
            Some(folder) => [pictures::html(folder, name)?, about(&self.project.folder, summary)?],
            None => KEPT.map(|part| old.and_then(|old| part_of(old, part)).unwrap_or_default()),
        };

        let icon = bundle.as_ref().and_then(|bundle| bundle.icon.as_deref());
        let mut out =
            String::from("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
        let (name_text, summary_text) = (escaped(name), escaped(summary));
        // Writing to a string does not fail.
        let _ = writeln!(out, "<meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">");
        let _ = writeln!(out, "{GENERATOR}");
        out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
        let _ = writeln!(out, "<title>{name_text} for Dukovo</title>");
        let _ = writeln!(out, "<meta name=\"description\" content=\"{summary_text}\">");
        if let Some(icon) = icon {
            let _ = writeln!(out, "<link rel=\"icon\" href=\"{icon}\">");
        }
        let _ = writeln!(out, "<style>\n{STYLE}{}</style>\n</head>\n<body>", icons());
        if self.is_test {
            out.push_str(
                "<p class=\"test\"><strong>Test versions.</strong> They are for a few people to \
                 try, and may be broken. <a href=\"../\">The app's own page</a> has the version \
                 for everybody.</p>\n",
            );
        }
        self.header(&mut out, icon, &name_text, &summary_text, manifest);
        for (part, html) in KEPT.iter().zip(&kept) {
            let _ = writeln!(out, "<!--{part}-->{html}<!--/{part}-->");
        }
        out.push_str("<main>\n");
        if let Some(manifest) = manifest {
            may(&mut out, manifest);
        }
        out.push_str("<div>\n");
        self.news(&mut out);
        self.shown_key(&mut out);
        out.push_str("</div>\n</main>\n");
        self.footer(&mut out, manifest);
        out.push_str("</body>\n</html>\n");
        Ok(out)
    }

    /// The name of the file the button hands over.
    fn file(&self) -> String {
        format!("{}.{}", self.project.program(), dkv::EXTENSION)
    }

    fn header(
        &self,
        out: &mut String,
        icon: Option<&str>,
        name: &str,
        summary: &str,
        manifest: Option<&Manifest>,
    ) {
        out.push_str("<header>\n");
        if let Some(icon) = icon {
            let _ = writeln!(out, "<img src=\"{icon}\" alt=\"\">");
        }
        let by = manifest.map_or_default(|manifest| {
            let publisher = escaped(&manifest.publisher.name.0);
            format!(" By {}.", publisher.trim_end_matches('.'))
        });
        let summary = summary.trim_end();
        let ends = summary.is_empty() || summary.ends_with(['.', '!', '?', '…']);
        let stop = if ends { "" } else { "." };
        let _ =
            writeln!(out, "<div class=\"what\"><h1>{name}</h1>\n<p>{summary}{stop}{by}</p></div>");
        match self.newest {
            Some((version, package)) => {
                let _ = writeln!(
                    out,
                    "<div class=\"get\"><a href=\"{}\" download>Get it for Dukovo</a>\n\
                     <p class=\"small\">{} · {}</p></div>",
                    escaped(&self.file()),
                    escaped(&version.version),
                    size_in_words(package.len() as u64)
                );
            }
            None => out.push_str("<p>There is no version to get now.</p>\n"),
        }
        out.push_str("</header>\n");
    }

    /// What is new, and every version.
    fn news(&self, out: &mut String) {
        if let Some((version, _)) = self.newest {
            let _ = writeln!(out, "<section>\n<h2>New in {}</h2>", escaped(&version.version));
            match &version.notes {
                Some(notes) => out.push_str(&words::html(notes)),
                None if self.versions.len() == 1 => {
                    out.push_str("<p>This is its first version.</p>\n");
                }
                None => out.push_str("<p>Its developer says nothing of what is new.</p>\n"),
            }
        } else {
            out.push_str("<section>\n<h2>Versions</h2>\n");
        }
        out.push_str("<details>\n<summary>All versions</summary>\n<ul>\n");
        for version in self.versions.iter().take(LISTED_MOST) {
            let day = version.published.map(|when| times::day(when.unsigned_abs()));
            let day = day.map_or_default(|day| format!(", {}", escaped(&day)));
            let _ = write!(out, "<li><strong>{}</strong>{day}", escaped(&version.version));
            if let Some(why) = &version.withdrawn {
                let _ = write!(out, "<p>Withdrawn: {}</p>", escaped(why));
            } else if let Some(notes) = &version.notes {
                out.push_str(&words::html(notes));
            }
            out.push_str("</li>\n");
        }
        out.push_str("</ul>\n");
        if let Some(more) = self.versions.len().checked_sub(LISTED_MOST).filter(|more| *more > 0) {
            let _ = writeln!(out, "<p>And {more} older ones.</p>");
        }
        out.push_str("</details>\n</section>\n");
    }

    /// What a person compares before the install.
    fn shown_key(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "<section>\n<h2>Is it the real one?</h2>\n<p>Dukovo shows this key before it \
             installs:<br><span class=\"key\">{}</span></p>\n</section>",
            escaped(&key::in_groups(&self.key.encoded(), KEY_SHOWN))
        );
    }

    fn footer(&self, out: &mut String, manifest: Option<&Manifest>) {
        out.push_str("<footer>\n");
        if self.newest.is_some() && self.address.starts_with(INSTALLED_FROM) {
            let line = format!("bundle install {}{}", self.address, self.file());
            let _ = writeln!(out, "<p>In a terminal: <code>{}</code></p>", escaped(&line));
        }
        if let Some(manifest) = manifest {
            let mut links = Vec::new();
            links.extend(manifest.homepage.as_ref().map(|url| ("Web site", url.0.clone())));
            links.extend(manifest.source.as_ref().map(|url| ("Source", url.0.clone())));
            links.extend(manifest.support.as_ref().map(|to| ("Report a problem", address(&to.0))));
            out.push_str("<p>");
            for (words, url) in links {
                let _ = write!(out, "<a href=\"{}\" rel=\"nofollow\">{words}</a>", escaped(&url));
            }
            if !manifest.license.0.starts_with("LicenseRef-") {
                let _ = write!(out, "License: {}", escaped(&manifest.license.0));
            }
            out.push_str("</p>\n");
        }
        out.push_str("</footer>\n");
    }
}

/// The address `to`, a site's or one of mail, leads to.
fn address(to: &str) -> String {
    if to.contains("://") || to.starts_with("mailto:") { to.into() } else { format!("mailto:{to}") }
}

/// The part `name` of the page `old`, which this program wrote: nobody's
/// words can hold what it ends with, since they are escaped.
fn part_of(old: &str, name: &str) -> Option<String> {
    let (_, rest) = old.split_once(&format!("<!--{name}-->"))?;
    Some(rest.split_once(&format!("<!--/{name}-->"))?.0.to_string())
}

/// The words of the page: those of `page.md`, or the first paragraph of the
/// README, unless it says no more than the summary beside the name.
fn about(folder: &Path, summary: &str) -> Result<String> {
    let html = match outside::read_if_there(&folder.join(WORDS), WORDS_MOST)? {
        Some(text) => words::html(&text),
        None => {
            let readme = outside::read_if_there(&folder.join(README), WORDS_MOST)?;
            let said = readme.as_deref().and_then(words::first_paragraph);
            let plain = |text: &str| text.trim_end_matches('.').trim().to_lowercase();
            said.filter(|(_, text)| plain(text) != plain(summary)).map_or_default(|(html, _)| html)
        }
    };
    let html = html.trim();
    Ok(if html.is_empty() {
        String::new()
    } else {
        format!("<div class=\"about\">\n{html}\n</div>")
    })
}

/// The styles that show each icon.
fn icons() -> String {
    let mut out = String::new();
    for (class, svg) in ICONS {
        // Without the lines above the picture, which a browser has no use for.
        let svg = svg.find("<svg").map_or(svg, |at| &svg[at..]);
        let _ = writeln!(
            out,
            ".may .{class}{{background-image:url({})}}",
            held("image/svg+xml", svg.trim_end().as_bytes())
        );
    }
    out
}

/// What the app of `manifest` may do, with its developer's reasons, and what
/// it cannot.
fn may(out: &mut String, manifest: &Manifest) {
    out.push_str("<section>\n<h2>What it may do</h2>\n<ul class=\"may\">\n");
    if manifest.programs.is_empty() {
        out.push_str(
            "<li class=\"ok\">Nothing by itself: it holds files for other apps, and no \
             program.</li>\n</ul>\n</section>\n",
        );
        return;
    }
    out.push_str("<li class=\"ok\">Keep its own data and settings.</li>\n");
    let (mut reaches_files, mut reaches_all) = (false, false);
    for (name, request) in manifest.permissions.iter() {
        // Every app that is not a command has windows.
        if name == "display" {
            continue;
        }
        reaches_files |= name.starts_with("files.");
        reaches_all |= name == YOUR_ACCESS;
        let phrase = match permissions::find(name) {
            Some(found) => permissions::phrase(found, Some(request), &permissions::words(request)),
            None => name.to_string(),
        };
        let mut letters = phrase.chars();
        let first = letters.next().map_or_default(|first| first.to_uppercase().to_string());
        let why = request.why.as_ref().map_or_default(|why| format!(" \"{}\"", why.0));
        let class = match name.split('.').next() {
            Some("network") => "net",
            Some("files") => "files",
            _ => "info",
        };
        let line = format!("{first}{}.{why}", letters.as_str());
        let _ = writeln!(out, "<li class=\"{class}\">{}</li>", escaped(&line));
    }
    if !reaches_files && !reaches_all {
        out.push_str("<li class=\"no\">It cannot see your files, unless you hand it one.</li>\n");
    }
    out.push_str("</ul>\n</section>\n");
}

#[cfg(test)]
mod tests;
