// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The index of a catalog's Python packages that pip reads (ADR 0916).
//!
//! A catalog lists the wheels built for Dukovo in the targets role
//! `python`, signed with the same keys as its targets. Each time bundled
//! reads the catalog, and the role passes every check the client makes of
//! it, it writes the role's wheels as a simple index (PEP 503) in
//! `/system/state/catalogs/NAME/python/simple/`: a page of every project,
//! and one of each project's wheels, whose links point at the catalog's
//! own `python/FILE` with the file's SHA-256, which pip checks what it
//! fetches against. pip on Dukovo reads Dukovo's catalog's index, as a
//! file, beside PyPI, so a wheel reaches it only as the catalog's keys
//! signed it, whoever serves it.
//!
//! The pages are written whole into a new folder, named by their SHA-256,
//! and `simple`, a link, is pointed at it with one rename: pip reads the
//! pages before or after, never part of each. A role that fails a check,
//! or a catalog that delegates none, takes the pages away; a catalog that
//! cannot be read leaves them until the metadata they were written from
//! expires, and bundled, which reads a catalog with pages daily, takes
//! them away then, as it starts and daily.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use dkv::wheels::{self, Wheel};
use tuf::Updater;
use tuf::metadata::{Delegator as _, Targets};

/// Where bundled writes what of each catalog everyone may read: unlike its
/// own state, a folder every program reaches.
pub const PUBLIC: &str = "/system/state/catalogs";

/// The index's folder of a catalog, under its public folder: what pip is
/// given is `python/simple/`.
const PYTHON: &str = "python";
const SIMPLE: &str = "simple";

/// The modes of the index's folders and pages: everyone reads them.
const FOLDER_MODE: u32 = 0o755;
const PAGE_MODE: u32 = 0o644;

/// A catalog's public folder.
#[must_use]
pub fn public_dir(public: &Path, name: &str) -> PathBuf {
    public.join(name)
}

/// What became of the index when a catalog was read.
#[derive(Debug, PartialEq, Eq)]
pub enum Refreshed {
    /// The catalog delegates no Python packages: there is no index.
    None,
    /// The index lists these many wheels; `true` when its pages changed.
    Written(usize, bool),
}

/// Text made safe to stand in an HTML page, in an attribute or not.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Each wheel the `python` role lists, checked as the signer checked it:
/// under a path the delegation gives the role, with custom fields that
/// say what its name does, and a SHA-256. The sources beside the wheels
/// are not offered to pip.
///
/// # Errors
///
/// Names the first target that is not so: the whole role is refused.
pub fn wheels_of(top: &Targets, role: &Targets) -> Result<Vec<Wheel>, String> {
    let delegations = top.delegations.as_ref().ok_or("the targets delegate nothing")?;
    let mut wheels = Vec::new();
    for (path, target) in &role.targets {
        if !delegations.roles_for(path).iter().any(|(name, _)| name == wheels::ROLE) {
            return Err(format!("it lists {path}, which is not delegated to it"));
        }
        let sha256 = target
            .hashes
            .0
            .iter()
            .find_map(|(algorithm, hex)| (algorithm == "sha256").then_some(hex.as_str()));
        if let Some(wheel) = Wheel::of(path, target.custom.as_ref(), sha256)? {
            wheels.push(wheel);
        }
    }
    wheels.sort_by(|a, b| (&a.project, &a.file).cmp(&(&b.project, &b.file)));
    Ok(wheels)
}

/// The index's pages of `wheels`, sorted by project, from the catalog at
/// `url`, which ends in `/`: each page's path in the index, and its text.
#[must_use]
pub fn pages(url: &str, wheels: &[Wheel]) -> Vec<(String, String)> {
    let page = |title: &str, links: &[String]| {
        let mut text = format!(
            "<!DOCTYPE html>\n<html>\n<head>\n<meta name=\"pypi:repository-version\" \
             content=\"1.0\">\n<title>{}</title>\n</head>\n<body>\n",
            escape(title)
        );
        for link in links {
            text.push_str(link);
            text.push_str("<br>\n");
        }
        text.push_str("</body>\n</html>\n");
        text
    };
    let projects: BTreeSet<&str> = wheels.iter().map(|w| w.project.as_str()).collect();
    let mut pages = Vec::new();
    let root: Vec<String> = projects
        .iter()
        .map(|project| format!("<a href=\"{0}/\">{0}</a>", escape(project)))
        .collect();
    pages.push(("index.html".to_string(), page("Dukovo's Python packages", &root)));
    for project in projects {
        let links: Vec<String> = wheels
            .iter()
            .filter(|w| w.project == project)
            .map(|w| {
                let href = format!("{url}{}{}#sha256={}", wheels::PREFIX, w.file, w.sha256);
                let requires = w.requires_python.as_deref().map_or_else(String::new, |r| {
                    format!(" data-requires-python=\"{}\"", escape(r))
                });
                format!("<a href=\"{}\"{requires}>{}</a>", escape(&href), escape(&w.file))
            })
            .collect();
        pages
            .push((format!("{project}/index.html"), page(&format!("Links for {project}"), &links)));
    }
    pages
}

/// Makes the folder `path`, which everyone may read.
fn make_folder(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(FOLDER_MODE)
        .create(path)
        .and_then(|()| fs::set_permissions(path, fs::Permissions::from_mode(FOLDER_MODE)))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes `pages` as the index in `dir`, a catalog's public folder, unless
/// it holds those pages already: into a new folder named by their SHA-256,
/// which the link `python/simple` is then pointed at with one rename; the
/// folders it pointed at before are removed. Gives whether it wrote them.
///
/// # Errors
///
/// If a folder or page cannot be written; the index is then as it was.
pub fn write(dir: &Path, pages: &[(String, String)]) -> Result<bool, String> {
    let mut all = Vec::new();
    for (path, text) in pages {
        all.extend_from_slice(path.as_bytes());
        all.push(0);
        all.extend_from_slice(text.as_bytes());
        all.push(0);
    }
    let sum = dkv::sums::hex(&dkv::sums::sha256(&all));
    let name = format!("{SIMPLE}.{}", &sum[..16]);
    let python = dir.join(PYTHON);
    let link = python.join(SIMPLE);
    if fs::read_link(&link).is_ok_and(|to| to == Path::new(&name)) && python.join(&name).is_dir() {
        return Ok(false);
    }
    if let Some(public) = dir.parent() {
        make_folder(public)?;
    }
    make_folder(dir)?;
    make_folder(&python)?;
    let folder = python.join(&name);
    let _ = fs::remove_dir_all(&folder);
    let written = (|| {
        make_folder(&folder)?;
        for (path, text) in pages {
            let file = folder.join(path);
            if let Some(parent) = file.parent() {
                make_folder(parent)?;
            }
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(PAGE_MODE)
                .open(&file)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            out.write_all(text.as_bytes())
                .and_then(|()| fs::set_permissions(&file, fs::Permissions::from_mode(PAGE_MODE)))
                .map_err(|e| format!("{}: {e}", file.display()))?;
        }
        let new = python.join(format!("{SIMPLE}.new"));
        let _ = fs::remove_file(&new);
        std::os::unix::fs::symlink(&name, &new).map_err(|e| format!("{}: {e}", new.display()))?;
        fs::rename(&new, &link).map_err(|e| format!("{}: {e}", link.display()))
    })();
    if let Err(why) = written {
        let _ = fs::remove_dir_all(&folder);
        return Err(why);
    }
    remove_old(&python, &name);
    Ok(true)
}

/// Removes the folders of pages in `python` other than `kept`.
fn remove_old(python: &Path, kept: &str) {
    for entry in fs::read_dir(python).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&format!("{SIMPLE}.")) && name != kept {
            let path = entry.path();
            if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                let _ = fs::remove_dir_all(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

/// Takes the index in `dir`, a catalog's public folder, away, link first,
/// so that pip finds no page rather than part of one.
pub fn remove(dir: &Path) {
    let python = dir.join(PYTHON);
    let _ = fs::remove_file(python.join(SIMPLE));
    let _ = fs::remove_dir_all(&python);
    let _ = fs::remove_dir(dir);
}

/// Takes away the public folder of every catalog in `public` but those
/// named `kept`, the catalogs that are on: an index is offered only while
/// its catalog is.
pub fn tidy(public: &Path, kept: &[&str]) {
    for entry in fs::read_dir(public).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if !kept.iter().any(|k| *k == name.to_string_lossy()) {
            remove(&entry.path());
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether `dir` holds an index.
#[must_use]
pub fn written(dir: &Path) -> bool {
    dir.join(PYTHON).join(SIMPLE).join("index.html").is_file()
}

/// Writes the index of the catalog at `url`, as `updater`, which has just
/// read it anew, finds its `python` role, into `dir`, its public folder;
/// takes it away when the catalog delegates no such role.
///
/// # Errors
///
/// If the role does not pass the client's checks or [`wheels_of`]: the
/// index is then taken away, as nothing it lists can be vouched for.
pub fn refresh(updater: &mut Updater, url: &str, dir: &Path) -> Result<Refreshed, String> {
    let top = updater.trusted().targets("targets").ok_or("its targets were not read")?;
    if top.signed.role(wheels::ROLE).is_none() {
        remove(dir);
        return Ok(Refreshed::None);
    }
    let top = top.signed.clone();
    let checked = updater
        .role(wheels::ROLE, "targets")
        .map_err(|e| e.to_string())
        .and_then(|role| wheels_of(&top, &role.signed));
    let wheels = match checked {
        Ok(wheels) => wheels,
        Err(why) => {
            remove(dir);
            return Err(why);
        }
    };
    let url = if url.ends_with('/') { url.to_string() } else { format!("{url}/") };
    let changed = write(dir, &pages(&url, &wheels))?;
    Ok(Refreshed::Written(wheels.len(), changed))
}

/// The earliest time, in seconds since 1970, that the metadata the client
/// in `tuf` keeps of a catalog expires, its `python` role among it: when
/// an index written from it is no longer vouched for.
#[must_use]
pub fn kept_expiry(tuf: &Path) -> Option<i64> {
    let expires = |file: &str| -> Option<i64> {
        let bytes = fs::read(tuf.join(file)).ok()?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        tuf::time::parse(value["signed"]["expires"].as_str()?)
    };
    let files = ["root.json", "timestamp.json", "snapshot.json", "targets.json"];
    let python = format!("{}.json", wheels::ROLE);
    files.iter().copied().chain([python.as_str()]).filter_map(expires).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel(project: &str, file: &str, requires: Option<&str>) -> Wheel {
        Wheel {
            file: file.into(),
            project: project.into(),
            version: "1.0".into(),
            requires_python: requires.map(String::from),
            tags: vec!["py3-none-any".into()],
            sha256: "ab".repeat(32),
        }
    }

    #[test]
    fn each_link_names_the_catalogs_file_with_its_sum_and_pythons() {
        let wheels = [
            wheel("a-b", "a_b-1.0-py3-none-any.whl", Some(">=3.9,<4\"><script>")),
            wheel("a-b", "a_b-1.0-cp312-abi3-dukovo_1_0_x86_64.whl", None),
            wheel("c", "c-1.0-py3-none-any.whl", Some(">=3.12")),
        ];
        let pages = pages("https://updates.dukovo.org/catalog/", &wheels);
        let paths: Vec<&str> = pages.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["index.html", "a-b/index.html", "c/index.html"]);
        let root = &pages[0].1;
        assert!(root.contains("<a href=\"a-b/\">a-b</a>"), "{root}");
        assert!(root.contains("<a href=\"c/\">c</a>"), "{root}");
        let a_b = &pages[1].1;
        let sum = "ab".repeat(32);
        assert!(
            a_b.contains(&format!(
                "<a href=\"https://updates.dukovo.org/catalog/python/a_b-1.0-py3-none-any.whl\
                 #sha256={sum}\" data-requires-python=\"&gt;=3.9,&lt;4&quot;&gt;&lt;script&gt;\">\
                 a_b-1.0-py3-none-any.whl</a>"
            )),
            "{a_b}"
        );
        assert!(!a_b.contains("<script>"), "{a_b}");
        let plain = format!("#sha256={sum}\">a_b-1.0-cp312-abi3-dukovo_1_0_x86_64.whl</a>");
        assert!(a_b.contains(&plain), "a link with no Python named has no attribute: {a_b}");
        assert!(pages[2].1.contains("data-requires-python=\"&gt;=3.12\""));
        assert!(a_b.contains("<meta name=\"pypi:repository-version\" content=\"1.0\">"));
        assert_eq!(escape("a&b'c"), "a&amp;b&#39;c");
    }

    /// A catalog's folder in a scratch folder of its own: `write` makes the
    /// folder that holds it readable by everyone, which it may not do to the
    /// system's temporary folder unless it runs as root.
    fn scratch(what: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("python-index-{}-{what}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        base.join("catalog")
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn pages_are_written_whole_by_a_link_and_left_when_the_same() {
        let dir = scratch("write");
        let url = "file:///srv/catalog/";
        let one = pages(url, &[wheel("a", "a-1.0-py3-none-any.whl", None)]);
        assert_eq!(write(&dir, &one), Ok(true));
        let simple = dir.join("python/simple");
        let first = fs::read_link(&simple).unwrap();
        assert!(first.to_string_lossy().starts_with("simple."), "{first:?}");
        assert!(written(&dir));
        assert_eq!(fs::read_to_string(simple.join("a/index.html")).unwrap(), one[1].1);
        for folder in [dir.clone(), dir.join("python"), simple.clone(), simple.join("a")] {
            assert_eq!(mode(&folder), 0o755, "{}", folder.display());
        }
        assert_eq!(mode(&simple.join("index.html")), 0o644);
        assert_eq!(mode(&simple.join("a/index.html")), 0o644);
        // The same pages: nothing is written.
        assert_eq!(write(&dir, &one), Ok(false));
        assert_eq!(fs::read_link(&simple).unwrap(), first);
        // Another project in place of the first: its page is gone with the
        // folder the link pointed at.
        let two = pages(url, &[wheel("b", "b-1.0-py3-none-any.whl", None)]);
        assert_eq!(write(&dir, &two), Ok(true));
        assert_ne!(fs::read_link(&simple).unwrap(), first);
        assert!(!dir.join("python").join(&first).exists(), "the old folder is removed");
        assert!(!simple.join("a/index.html").exists());
        assert!(simple.join("b/index.html").is_file());
        let left: Vec<_> = fs::read_dir(dir.join("python")).unwrap().flatten().collect();
        assert_eq!(left.len(), 2, "the link and the folder it points at");
        remove(&dir);
        assert!(!written(&dir));
        assert!(!dir.exists());
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_written_leaves_the_index_as_it_was() {
        let dir = scratch("unwritable");
        let one = pages("file:///c/", &[wheel("a", "a-1.0-py3-none-any.whl", None)]);
        write(&dir, &one).unwrap();
        let before = fs::read_link(dir.join("python/simple")).unwrap();
        // A page whose path holds a file where a folder must be.
        let bad =
            vec![("index.html".to_string(), String::new()), ("index.html/x".into(), "x".into())];
        assert!(write(&dir, &bad).is_err());
        assert_eq!(fs::read_link(dir.join("python/simple")).unwrap(), before);
        assert!(written(&dir));
        let entries = fs::read_dir(dir.join("python")).unwrap().count();
        assert_eq!(entries, 2, "the failed folder is removed");
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}
