// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo preview --page`: the app's page as the Store shows it, from the
//! folder `page/`, as one page of HTML for the developer's browser. Each
//! language stands twice, in light and in dark.
//!
//! What stands on it is what `dukovo check` let through
//! (`check/page.rs`): the page is not made while the check finds an error.
//! The sizes to fetch and on the disk, ratings and what the catalog measures
//! are not here, as nobody knows them yet.

use std::fmt::Write as _;
use std::path::Path;

use app_build::project::Project;
use app_build::{Context as _, Error, Result};
use manifest::bundle::Manifest;

use super::{held, may, words};
use crate::Env;
use crate::check;
use crate::docs::open;
use crate::outside;
use crate::say::Tone;
use crate::work;

/// The most bytes read of the icon, of a text and of a picture: what the
/// check allows of them, or more.
const ICON_MOST: u64 = 1 << 20;
const TEXT_MOST: u64 = 16 << 10;
const PICTURE_MOST: u64 = 2 << 20;

const STYLE: &str = "\
body { margin: 0; font: 15px/1.5 system-ui, sans-serif; background: #777; }
h2 { margin: 24px 24px 0; font-size: 14px; color: #fff; }
.store { margin: 8px 24px; padding: 24px; border-radius: 8px; max-width: 1100px; }
.light { background: #f5f7fa; color: #16202c; }
.dark { background: #101a29; color: #e8edf4; }
header { display: flex; gap: 16px; align-items: center; }
header img { width: 90px; height: 90px; }
header h1 { margin: 0; }
header p { margin: 0; }
.install { margin-left: auto; padding: 8px 32px; border: 1px solid #4c8fd6; border-radius: 4px; }
.pictures { display: flex; gap: 16px; overflow-x: auto; margin: 16px 0; }
.pictures img { height: 275px; border-radius: 4px; }
.columns { display: grid; grid-template-columns: 1fr 300px; gap: 16px; }
h3 { color: #3b82d0; margin: 16px 0 4px; font-size: 16px; }
.about h1, .about h2 { font-size: 15px; margin: 8px 0; color: inherit; }
dt { opacity: .7; float: left; clear: left; width: 110px; }
dd { margin-left: 110px; }
ul.may { padding-left: 18px; }
a { color: #3b82d0; }
";

/// Writes the page of the app at hand and opens it in the browser.
///
/// # Errors
///
/// If the check finds an error, there is no folder `page/`, or the page
/// cannot be written. A browser that does not open is not one: the address
/// is said.
pub fn show(env: &Env) -> Result<()> {
    let folder = work::app_folder(env)?;
    let read = check::of_project(&folder)?;
    crate::pack::stop_on_errors(env, &read.findings, crate::pack::For::Run)?;
    let Some(project) = &read.project else {
        return Err(Error::new("the project cannot be read"));
    };
    if !project.folder.join("page").is_dir() {
        return Err(Error::new("the app has no folder page/")
            .hint("Make page/page.toml and page/en/about.md: dukovo.1 says what goes there."));
    }
    let of_page: Vec<_> =
        read.findings.iter().filter(|finding| finding.rule == "page").cloned().collect();
    check::print(env, &of_page);
    let manifest = read.manifest.as_deref().and_then(|text| manifest::bundle::from_json(text).ok());
    let out = project.folder.join("target").join("dukovo").join("store.html");
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).context(|| format!("making {}", parent.display()))?;
    }
    outside::replace(&out, html(project, manifest.as_ref())?.as_bytes())?;
    let address = open::address(&out);
    env.say.news(Tone::Good, "page", &address, &[]);
    if env.confined.is_none() && !env.say.is_json() {
        // The address is said above for a computer without a browser.
        if let Err(why) = open::open(&address) {
            env.say.lines(&why.message);
        }
    }
    Ok(())
}

/// The text of `path`, if it is there.
fn text(path: &Path) -> Result<Option<String>> {
    outside::read_if_there(path, TEXT_MOST)
}

/// The page of `project`, whose manifest says what it may do.
fn html(project: &Project, manifest: Option<&Manifest>) -> Result<String> {
    let page = project.folder.join("page");
    let read = |why: std::io::Error| Error::new(format!("reading {}: {why}", page.display()));
    let mut languages = Vec::new();
    for entry in std::fs::read_dir(&page).map_err(read)? {
        let entry = entry.map_err(read)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != "pictures" && entry.file_type().map_err(read)?.is_dir() {
            languages.push(name);
        }
    }
    // English first, as it fills what another lacks.
    languages.sort_by_key(|name| (name != "en", name.clone()));
    let mut out = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\n\
         <title>Store preview</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n",
        super::POLICY
    );
    for language in &languages {
        for theme in ["light", "dark"] {
            let language_text = words::escaped(language);
            // Writing to a string does not fail.
            let _ = writeln!(out, "<h2>{language_text}, {theme}</h2>");
            let _ = writeln!(out, "<div class=\"store {theme}\" lang=\"{language_text}\">");
            header(&mut out, project, manifest)?;
            pictures(&mut out, &page, theme)?;
            out.push_str("<div class=\"columns\">\n<div>\n");
            for (file, heading) in [("about.md", "About"), ("new.md", "What's new")] {
                if let Some(said) = text(&page.join(language).join(file))? {
                    let said = words::html(&said);
                    let _ = writeln!(out, "<h3>{heading}</h3>\n<div class=\"about\">{said}</div>");
                }
            }
            if let Some(manifest) = manifest {
                may(&mut out, manifest);
            }
            out.push_str("</div>\n");
            facts(&mut out, project, manifest, &languages)?;
            out.push_str("</div>\n</div>\n");
        }
    }
    out.push_str("</body>\n</html>\n");
    Ok(out)
}

fn header(out: &mut String, project: &Project, manifest: Option<&Manifest>) -> Result<()> {
    out.push_str("<header>\n");
    if let Some(file) = project.bundle.icon_file() {
        let is_svg = Path::new(file).extension().is_some_and(|end| end.eq_ignore_ascii_case("svg"));
        let kind = if is_svg { "image/svg+xml" } else { "image/png" };
        let bytes = outside::read_bytes(&project.folder.join(file), ICON_MOST)?;
        let _ = writeln!(out, "<img src=\"{}\" alt=\"\">", held(kind, &bytes));
    }
    let name = manifest.map_or(project.bundle.name.as_str(), |manifest| &manifest.name.0);
    let summary = manifest.map_or_default(|manifest| manifest.summary.0.as_str());
    let publisher = manifest.map_or_default(|manifest| manifest.publisher.name.0.as_str());
    let _ = writeln!(
        out,
        "<div><h1>{}</h1>\n<p>{} · {}</p></div>\n<span class=\"install\">Install</span>\n</header>",
        words::escaped(name),
        words::escaped(summary),
        words::escaped(publisher)
    );
    Ok(())
}

/// The pictures of `theme`, in the order of their names.
fn pictures(out: &mut String, page: &Path, theme: &str) -> Result<()> {
    let Ok(listed) = std::fs::read_dir(page.join("pictures")) else { return Ok(()) };
    let end = format!("-{theme}.png");
    let mut names: Vec<_> = listed
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(&end))
        .collect();
    names.sort();
    out.push_str("<div class=\"pictures\">\n");
    for name in names {
        let bytes = outside::read_bytes(&page.join("pictures").join(&name), PICTURE_MOST)?;
        let _ = writeln!(out, "<img src=\"{}\" alt=\"\">", held("image/png", &bytes));
    }
    out.push_str("</div>\n");
    Ok(())
}

/// The narrow column.
fn facts(
    out: &mut String,
    project: &Project,
    manifest: Option<&Manifest>,
    languages: &[String],
) -> Result<()> {
    out.push_str("<div>\n<h3>Facts</h3>\n<dl>\n");
    let mut fact = |name: &str, value: &str| {
        let _ = writeln!(out, "<dt>{name}</dt><dd>{}</dd>", words::escaped(value));
    };
    fact("Version", project.version()?);
    fact("Languages", &languages.join(", "));
    if let Some(manifest) = manifest {
        fact("License", &manifest.license.0);
    }
    let about = text(&project.folder.join("page").join("page.toml"))?.unwrap_or_default();
    let about: toml::Table = about.parse().unwrap_or_default();
    for (key, name) in [("categories", "Category"), ("words", "Found by")] {
        let listed = about.get(key).and_then(|value| value.as_array());
        let listed: Vec<_> =
            listed.into_iter().flatten().filter_map(|word| word.as_str()).collect();
        if !listed.is_empty() {
            fact(name, &listed.join(", "));
        }
    }
    out.push_str("</dl>\n</div>\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use app_build::bundle::Bundle;
    use app_build::project::Project;

    use super::html;
    use crate::outside::Scratch;

    #[test]
    fn each_language_stands_in_light_and_in_dark_with_its_own_pictures() {
        let scratch = Scratch::new("store-page");
        let toml = "id = \"org.example.notes\"\nname = \"<Notes>\"\nkind = \"files\"\n\
                    version = \"1.2.0\"\nsdk = \"1.0\"\n";
        scratch.write("bundle.toml", toml);
        scratch.write("page/page.toml", "categories = [\"office\"]\n");
        scratch.write("page/en/about.md", "Keeps <b>notes</b>.\n");
        scratch.write("page/de/about.md", "Hält Notizen.\n");
        scratch.write("page/pictures/a-light.png", "light picture");
        scratch.write("page/pictures/a-dark.png", "dark picture");
        let project = Project::of(&scratch.0, Bundle::parse(toml).unwrap()).unwrap();
        let page = html(&project, None).unwrap();
        for part in ["en, light", "en, dark", "de, light", "de, dark", "Hält Notizen.", "office"] {
            assert!(page.contains(part), "{part}: {page}");
        }
        assert!(page.find("en, light").unwrap() < page.find("de, light").unwrap());
        assert!(!page.contains("<b>") && !page.contains("<Notes>"), "{page}");
        let light = &page[page.find("en, light").unwrap()..page.find("en, dark").unwrap()];
        assert!(light.contains(&super::held("image/png", b"light picture")));
        assert!(!light.contains(&super::held("image/png", b"dark picture")));
    }
}
