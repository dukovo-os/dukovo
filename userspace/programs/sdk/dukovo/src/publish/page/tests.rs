// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::PathBuf;

use app_build::stage;
use dkv::minisign::SecretKey;

use super::pictures::Picture;
use super::*;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Scratch {
    /// A folder with the project of an app whose `bundle.toml` ends with
    /// `more`.
    fn new(name: &str, more: &str) -> Scratch {
        let folder = format!("dukovo-page-{name}-{}", std::process::id());
        let scratch = Scratch(std::env::temp_dir().join(folder));
        let _ = std::fs::remove_dir_all(&scratch.0);
        scratch.write(
            "Cargo.toml",
            "[package]\nname = \"notes\"\nversion = \"1.3.0\"\n\
                       edition = \"2024\"\nlicense = \"MIT\"\nauthors = [\"Alex\"]\n",
        );
        scratch.write("src/main.rs", "fn main() {}\n");
        scratch.write("icon.svg", ICON);
        scratch.write(
            "bundle.toml",
            format!(
                "id = \"org.example.notes\"\nname = \"Notes\"\n\
                 summary = \"Write it down, find it again\"\npublisher = \"Alex\"\n\
                 icon = \"icon.svg\"\nsdk = \"1.0\"\n{more}"
            ),
        );
        scratch
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn project(&self) -> Project {
        Project::read(&self.0).unwrap()
    }

    /// The bundle of the project, with a program that does nothing.
    fn package(&self) -> Vec<u8> {
        let project = self.project();
        let manifest = stage::manifest(&project, &crate::check::defaults(), None, &|_| {}).unwrap();
        self.write("made/manifest.json", manifest);
        self.write("made/bin/notes", "#!/bin/sh\n");
        self.write(
            &format!("made/{}", project.icon_path().unwrap()),
            std::fs::read(self.0.join("icon.svg")).unwrap(),
        );
        let file = self.0.join("notes.dkv");
        let made = self.0.join("made");
        crate::pack::sign_and_pack(&made, &project.bundle, &key(), &file).unwrap();
        std::fs::read(file).unwrap()
    }

    /// The page with `versions`, the first of which people get.
    fn page(&self, versions: &[Version], pictures: Option<&Path>, old: Option<&str>) -> String {
        let (project, package) = (self.project(), self.package());
        let page = Page {
            project: &project,
            address: "https://alex.example.org/notes/",
            key: &key().public(),
            newest: versions.first().map(|newest| (newest, package.as_slice())),
            versions,
            is_test: false,
        };
        page.html(pictures, old).unwrap()
    }
}

const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\"/>\n";

fn key() -> SecretKey {
    SecretKey::generate(&[7; 40]).unwrap()
}

fn version(number: &str, notes: Option<&str>) -> Version {
    Version {
        path: format!("org.example.notes-{number}.dkv"),
        id: "org.example.notes".into(),
        version: number.into(),
        length: 1,
        sha256: String::new(),
        published: Some(1_798_082_869),
        notes: notes.map(str::to_string),
        withdrawn: None,
    }
}

/// The first bytes of a PNG picture of `width` by `height`.
fn png(width: u32, height: u32) -> Vec<u8> {
    let head = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    [head.as_slice(), &width.to_be_bytes(), &height.to_be_bytes()].concat()
}

const ASKS: &str = "[permissions]\n\"network.outbound\" = \"Syncs your notes with your own server.\"\n\
                    notifications = \"Reminds you of a note on its day.\"\n";

#[test]
fn it_says_what_the_bundle_asks_for_and_how_to_get_it() {
    let scratch = Scratch::new("says", ASKS);
    scratch.write("README.md", "# Notes\n\nNotes that are *yours*.\n\nMore.\n");
    let versions = [version("1.3.0", Some("A note can have a day.")), version("1.2.1", None)];
    let page = scratch.page(&versions, Some(&scratch.0), None);
    for wanted in [
        "<h1>Notes</h1>\n<p>Write it down, find it again. By Alex.</p>",
        "<a href=\"notes.dkv\" download>Get it for Dukovo</a>",
        "Keep its own data and settings.",
        "\"Syncs your notes with your own server.\"",
        "\"Reminds you of a note on its day.\"",
        "It cannot see your files, unless you hand it one.",
        "<h2>New in 1.3.0</h2>\n<p>A note can have a day.</p>",
        "<p>Notes that are <em>yours</em>.</p>",
        "bundle install https://alex.example.org/notes/notes.dkv",
        "<strong>1.2.1</strong>, ",
        "License: MIT",
    ] {
        let wanted = wanted.replace('"', if wanted.starts_with('"') { "&quot;" } else { "\"" });
        assert!(page.contains(&wanted), "{wanted} is not in {page}");
    }
    assert!(!page.contains("More."), "the README's first paragraph alone");
    let shown = key::in_groups(&key().public().encoded(), KEY_SHOWN);
    assert_eq!(shown.len(), 19);
    assert!(page.contains(&format!("<span class=\"key\">{shown}</span>")));
}

#[test]
fn nothing_that_is_in_it_runs_or_leads_elsewhere() {
    let scratch = Scratch::new("hostile", "");
    let bad = "<script>alert(1)</script><img src=x onerror=alert(1)>";
    scratch.write(
        "page.md",
        format!("{bad}\n\n[a](javascript:alert(1)) ![b](https://example.org/b.png)\n<!--/about-->"),
    );
    let folder = scratch.0.join("page");
    std::fs::create_dir_all(&folder).unwrap();
    scratch.write("page/1.png", png(2400, 1500));
    pictures::list(&folder, &[Picture { file: "1.png".into(), name: bad.into() }]).unwrap();
    let mut withdrawn = version("1.2.0", None);
    withdrawn.withdrawn = Some(bad.into());
    let page = scratch.page(&[version("1.3.0", Some(bad)), withdrawn], Some(&folder), None);
    for refused in
        ["<script", "<img src=x", "javascript:", "example.org/b.png", "<!--/about--></p>"]
    {
        assert!(!page.contains(refused), "{refused} is in {page}");
    }
    assert_eq!(page.matches("<!--/about-->").count(), 1);
    assert!(page.contains("content=\"default-src 'none'; img-src data:;"));
    // Every picture is in the page itself.
    for source in page.split("src=\"").skip(1) {
        assert!(source.starts_with("data:image/"), "{}", &source[..40]);
    }
}

#[test]
fn a_withdrawal_keeps_the_pictures_and_words_of_the_page_there_was() {
    let scratch = Scratch::new("kept", "");
    scratch.write("page.md", "The first words.\n");
    let folder = scratch.0.join("page");
    std::fs::create_dir_all(&folder).unwrap();
    scratch.write("page/1.png", png(2400, 1500));
    pictures::list(&folder, &[Picture { file: "1.png".into(), name: "A list".into() }]).unwrap();
    let old = scratch.page(&[version("1.3.0", None)], Some(&folder), None);
    assert!(old.contains("width=\"2400\" height=\"1500\" style=\"--width:1200px;--shape:1.600\" alt=\"Notes: A list\""), "{old}");

    // The project went on meanwhile, and none of that is out.
    scratch.write("page.md", "The next words.\n");
    let new = scratch.page(&[version("1.2.0", None)], None, Some(&old));
    assert!(new.contains("The first words.") && !new.contains("The next words."), "{new}");
    assert!(new.contains("alt=\"Notes: A list\""), "{new}");
    let none = scratch.page(&[], None, Some(&new));
    assert!(none.contains("There is no version to get now."), "{none}");
}

#[test]
fn a_picture_is_held_to_what_a_page_takes_when_it_is_taken() {
    let scratch = Scratch::new("taken", "");
    let heavy = [png(400, 300), vec![0; 2 << 20]].concat();
    scratch.write("page/1.png", png(2400, 1500));
    scratch.write("page/2.png", &heavy);
    scratch.write("page/3.png", png(9000, 10));
    let folder = scratch.0.join("page");
    let check = |files: &[&str]| {
        let named = |file: &&str| Picture { file: (*file).into(), name: format!("Of {file}") };
        let pictures: Vec<_> = files.iter().map(named).collect();
        pictures::check(&folder, &pictures).map_err(|error| error.message)
    };
    assert_eq!(check(&["1.png"]), Ok(()));
    for file in ["2.png", "3.png"] {
        let why = check(&["1.png", file]).unwrap_err();
        assert!(why.contains(&format!("the preview \"Of {file}\"")), "{why}");
    }
    // A page shows no fifth one.
    assert_eq!(check(&["1.png", "1.png", "1.png", "1.png", "2.png"]), Ok(()));
}

#[test]
fn a_list_of_pictures_from_another_job_names_pictures_beside_it_alone() {
    let scratch = Scratch::new("pictures", "");
    scratch.write("secret.png", png(1, 1));
    scratch.write("page/text.png", "no picture");
    scratch.write("page/wide.png", png(9000, 10));
    let folder = scratch.0.join("page");
    let list = |file: &str| {
        pictures::list(&folder, &[Picture { file: file.into(), name: "A".into() }]).unwrap();
        pictures::html(&folder, "Notes").map_err(|error| error.message)
    };
    assert!(list("../secret.png").unwrap_err().contains("is no file's name"));
    assert!(list("text.png").unwrap_err().ends_with("is no PNG picture"));
    assert!(list("wide.png").unwrap_err().ends_with("is no PNG picture"));
    assert!(list("none.png").is_err());
    std::fs::remove_file(folder.join("pictures.json")).unwrap();
    assert_eq!(pictures::html(&folder, "Notes").unwrap(), "", "an app may have none");
}
