// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bundles that come with the system (comes-with.toml(5), ADR 1407), as
//! an image carries them: their list goes into the system, which the
//! release's signatures cover, and their files beside the release on the
//! install medium. `image.comes_with` of dukovo.toml(5) names the folder that
//! both are taken from.

use std::path::{Path, PathBuf};

use manifest::comes_with::{self as list, ComesWith};

use crate::{Context as _, Ctx, Error, Result, process};

/// A folder with the list, `comes-with.toml`, and each bundle's file.
#[derive(Debug)]
pub struct Folder {
    path: PathBuf,
    text: String,
    list: ComesWith,
}

/// The list's name in the folder.
const LIST: &str = "comes-with.toml";

impl Folder {
    /// The one that dukovo.toml names, if it names one.
    pub fn configured(ctx: &Ctx) -> Result<Option<Folder>> {
        let named = &ctx.config.image.comes_with;
        if named.is_empty() { Ok(None) } else { Folder::open(&ctx.root.join(named)).map(Some) }
    }

    /// The one at `path`, checked: each file is there, whole, and the bundle
    /// that the list says, signed by the key it names.
    pub fn open(path: &Path) -> Result<Folder> {
        let file = path.join(LIST);
        let text =
            std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
        let list = list::from_toml(&text)
            .map_err(|err| Error::new(format!("{}: {err}", file.display())))?;
        for bundle in &list.bundles {
            let file = path.join(bundle.file());
            let failed = |why: String| Error::new(format!("{}: {why}", file.display()));
            let archive = std::fs::File::open(&file).map_err(|err| failed(err.to_string()))?;
            let found = dkv::signed::check_archive(&archive).map_err(failed)?;
            if found.manifest.full_id() != bundle.id {
                return Err(failed(format!("it is {}", found.manifest.full_id())));
            }
            if found.key.encoded() != bundle.key {
                return Err(failed(format!(
                    "it is signed by key {}, not the one listed",
                    found.key.encoded()
                )));
            }
        }
        Ok(Folder { path: path.to_path_buf(), text, list })
    }

    /// Makes one at `path`, a new folder, of `bundles`: each its ID, its file,
    /// the key that signs it, and what else its entry says. The boot tests'
    /// install medium has one.
    pub fn make(path: &Path, key: &str, bundles: &[(&str, &Path, &str)]) -> Result<Folder> {
        crate::image::fresh_dir(path)?;
        let mut text = format!("comes_with_version = {}\n", list::VERSION);
        for (id, file, more) in bundles {
            text += &format!("\n[[bundle]]\nid = \"{id}\"\nkey = \"{key}\"\n{more}\n");
            process::copy(file, &path.join(format!("{id}.dkv")))?;
        }
        let file = path.join(LIST);
        std::fs::write(&file, text).context(|| format!("writing {}", file.display()))?;
        Folder::open(path)
    }

    /// Puts the list into `system`, a system's slot, dated `time`.
    pub fn put_list(&self, system: &Path, time: u64) -> Result<()> {
        let to = system.join(list::FILE);
        process::create_dir(to.parent().expect("the list is in a folder"))?;
        crate::image::write_dated(&to, self.text.as_bytes(), 0o644, time)
    }

    /// Puts the bundles' files into a folder of their own in `medium`, beside
    /// the release.
    pub fn put_files(&self, medium: &Path) -> Result<()> {
        let to = medium.join(list::ON_MEDIUM);
        process::create_dir(&to)?;
        for bundle in &self.list.bundles {
            process::copy(&self.path.join(bundle.file()), &to.join(bundle.file()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use dkv::minisign::SecretKey;

    use super::*;

    /// A new folder of this test's.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("comes-with-{name}-{}", std::process::id()));
        crate::image::fresh_dir(&dir).unwrap();
        dir
    }

    /// A bundle of the ID org.example.tea, packed, signed by `key`.
    fn tea(dir: &Path, key: &SecretKey) -> PathBuf {
        let folder = dir.join("tea");
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        std::fs::write(folder.join("bin/tea"), "#!/bin/sh\n").unwrap();
        crate::image::set_mode(&folder.join("bin/tea"), 0o755).unwrap();
        let manifest = manifest::bundle::template("org.example.tea", "tea", "Tests", "MIT");
        std::fs::write(folder.join("manifest.json"), manifest).unwrap();
        dkv::signed::sign_folder(&folder, key, 0, "2026-01-01T00:00:00Z").unwrap();
        let file = dir.join("tea.dkv");
        dkv::signed::pack(&folder, std::fs::File::create(&file).unwrap()).unwrap();
        file
    }

    #[test]
    fn the_list_and_the_files_go_where_the_installer_looks() {
        let dir = scratch("files");
        let key = SecretKey::generate(&[7; 40]).unwrap();
        let signed_by = key.public().encoded();
        let more = "catalog = \"dukovo\"\nwith = \"every\"";
        let bundles = [("org.example.tea", &*tea(&dir, &key), more)];
        let folder = Folder::make(&dir.join("folder"), &signed_by, &bundles).unwrap();
        folder.put_list(&dir.join("system"), 0).unwrap();
        let text = std::fs::read_to_string(dir.join("system").join(list::FILE)).unwrap();
        assert_eq!(list::from_toml(&text).unwrap().bundles[0].key, signed_by);
        folder.put_files(&dir.join("medium")).unwrap();
        assert!(dir.join("medium/bundles/org.example.tea.dkv").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_is_not_the_listed_bundle_is_refused() {
        let dir = scratch("refused");
        let key = SecretKey::generate(&[7; 40]).unwrap();
        let other = SecretKey::generate(&[9; 40]).unwrap().public().encoded();
        let file = tea(&dir, &key);
        let more = "catalog = \"dukovo\"\nwith = \"every\"";
        let made = |id: &str, key: &str| {
            Folder::make(&dir.join("folder"), key, &[(id, &*file, more)]).unwrap_err().to_string()
        };
        assert!(made("org.example.tea", &other).contains("not the one listed"));
        let key = key.public().encoded();
        assert!(made("org.example.coffee", &key).contains("it is org.example.tea"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
