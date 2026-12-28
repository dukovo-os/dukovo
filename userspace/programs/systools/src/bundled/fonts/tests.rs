// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::path::PathBuf;

use super::*;

fn manifest(fonts: bool) -> Manifest {
    let entries = if fonts { r#"{"fonts": {"folder": "fonts"}}"# } else { "{}" };
    let text = format!(
        r#"{{"manifest_version": 2, "id": "org.example.fonts", "name": "Fonts",
            "summary": "Fonts.", "version": "1.0.0", "publisher": {{"name": "P"}},
            "license": "OFL-1.1", "requires_os": "1.0", "architectures": ["x86_64"],
            "programs": {{}}, "entries": {entries}}}"#
    );
    manifest::bundle::from_json(&text).unwrap()
}

#[test]
fn fonts_are_installed_for_everyone_and_not_for_one_person() {
    let why = refusal(&manifest(true), Place::User(1000)).unwrap();
    assert!(why.contains("org.example.fonts") && why.contains("--for-everyone"), "{why}");
    assert_eq!(refusal(&manifest(true), Place::Everyone), None);
    assert_eq!(refusal(&manifest(false), Place::User(1000)), None);
}

#[test]
fn there_is_a_link_for_each_bundle_of_fonts_and_nothing_else() {
    let path: PathBuf = std::env::temp_dir().join(format!("bundled-fonts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir(&path).unwrap();
    let links = Dir::open(path.to_str().unwrap()).unwrap();
    let to = |id: &str, folder: &str| (id.to_string(), folder.to_string());
    let (one, two) = (
        to("org.example.fonts", "/applications/fonts/fonts"),
        to("org.example.more", "/applications/more/fonts"),
    );
    keep_links(&links, &[one.clone(), two.clone()]).unwrap();
    let found = font_index::folders::of_bundles(&path);
    assert_eq!(found, [PathBuf::from(&one.1), PathBuf::from(&two.1)]);
    let made = links.stat_at(&one.0).unwrap().unwrap().st_ino;

    // One bundle went, one has another folder now, and somebody left a file.
    fs::write(path.join("stray"), "x").unwrap();
    let moved = to("org.example.more", "/applications/more-2/fonts");
    keep_links(&links, &[one.clone(), moved.clone()]).unwrap();
    let found = font_index::folders::of_bundles(&path);
    assert_eq!(found, [PathBuf::from(&one.1), PathBuf::from(&moved.1)]);
    assert_eq!(links.stat_at(&one.0).unwrap().unwrap().st_ino, made, "it was right already");
    keep_links(&links, &[]).unwrap();
    assert_eq!(links.names().unwrap().len(), 0);
    fs::remove_dir_all(&path).unwrap();
}
