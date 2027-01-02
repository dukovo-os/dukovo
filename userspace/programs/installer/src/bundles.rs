// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bundles that come with the system (comes-with.toml(5), ADR 1407),
//! handed to the new one: their files, which the medium has beside the
//! release, are copied to where the new system's bundled(8) installs them
//! from at its first start. bundled checks each against the key that the
//! signed system lists, so they are copied as they are. What cannot be
//! copied does not fail the install: the new system gets that bundle from
//! its catalog.

use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use manifest::comes_with::{self, ARRIVING, ON_MEDIUM};
use system_release::list::Release;

use crate::answers::{Answers, Profile};
use crate::copy;
use crate::log::Log;

/// How much room a bundle takes while it is installed, by the size of its
/// file: the file, a copy, and what is in it.
const ROOM: u64 = 5;

/// The files on the medium that the new system gets.
#[derive(Debug, Default)]
pub struct Coming {
    files: Vec<(String, PathBuf, u64)>,
    /// What the medium lacks, for the log.
    missing: Vec<String>,
}

impl Coming {
    /// The bundles that `answers` asks for by its edition, of those that
    /// `release` comes with, in the folder beside its repository `repo`. The
    /// list is the release's, as the live system that installs it has none.
    ///
    /// # Errors
    ///
    /// If the release's list does not read.
    pub fn find(answers: &Answers, release: &Release, repo: &Path) -> Result<Coming, String> {
        let Some(text) = copy::read(repo, release, comes_with::FILE)? else {
            return Ok(Coming::default());
        };
        let wrong = |why: String| format!("{}: {why}", comes_with::FILE);
        let text = String::from_utf8(text).map_err(|err| wrong(err.to_string()))?;
        let list = comes_with::from_toml(&text).map_err(|err| wrong(err.to_string()))?;
        let folder = repo.with_file_name(ON_MEDIUM);
        let desktop = answers.profile == Profile::Desktop;
        let mut coming = Coming::default();
        for bundle in list.bundles.iter().filter(|bundle| bundle.with.has(desktop)) {
            let file = folder.join(bundle.file());
            match fs::metadata(&file) {
                Ok(meta) if meta.is_file() => {
                    coming.files.push((bundle.file(), file, meta.len()));
                }
                _ => coming.missing.push(bundle.id.clone()),
            }
        }
        Ok(coming)
    }

    /// The bytes to copy.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|(_, _, size)| size).sum()
    }

    /// The room that installing them needs on the root.
    #[must_use]
    pub fn room(&self) -> u64 {
        self.bytes() * ROOM
    }

    /// Copies the files into `state`, the new system's. `progress` is given
    /// the bytes copied so far.
    ///
    /// # Errors
    ///
    /// If their folder there cannot be made.
    pub fn copy(
        &self,
        state: &Path,
        log: &mut Log,
        progress: &mut dyn FnMut(&mut Log, u64),
    ) -> Result<(), String> {
        for id in &self.missing {
            log.note(&format!(
                "{id} is not on the install medium: the new system gets it from its catalog"
            ));
        }
        if self.files.is_empty() {
            return Ok(());
        }
        let to = state.join(ARRIVING);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&to)
            .map_err(|err| format!("making {}: {err}", to.display()))?;
        let mut done = 0;
        for (name, from, size) in &self.files {
            let to = to.join(name);
            let copied = copy_file(from, &to, &mut |bytes| progress(log, done + bytes));
            done += size;
            match copied {
                Ok(bytes) => log.note(&format!("copied {name}, {} MiB", bytes >> 20)),
                Err(why) => {
                    let _ = fs::remove_file(&to);
                    log.note(&format!(
                        "{name} was not copied: {why}: the new system gets it from its catalog"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Copies `from` to `to`, a piece at a time: a medium may be
/// larger than the memory. Its bytes.
fn copy_file(from: &Path, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<u64, String> {
    let mut input = File::open(from).map_err(|err| format!("reading it: {err}"))?;
    let mut output = File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(to)
        .map_err(|err| format!("writing it: {err}"))?;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut done = 0;
    loop {
        let n = input.read(&mut buffer).map_err(|err| format!("reading it: {err}"))?;
        if n == 0 {
            return Ok(done);
        }
        output.write_all(&buffer[..n]).map_err(|err| format!("writing it: {err}"))?;
        done += n as u64;
        progress(done);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use ring::digest::{SHA256, digest};
    use system_release::list::hex;

    use super::*;
    use crate::answers::tests::EXAMPLE;

    const LIST: &str = "comes_with_version = 1\n\
        [[bundle]]\nid = \"org.example.browser\"\nkey = \"k\"\ncatalog = \"dukovo\"\nwith = \"desktop\"\n\
        [[bundle]]\nid = \"org.example.engine\"\nkey = \"k\"\ncatalog = \"dukovo\"\nwith = \"every\"\n";

    /// A medium with the browser's file alone, and a release that has `list`.
    fn medium(name: &str, list: &str) -> (PathBuf, Release) {
        let dir = std::env::temp_dir().join(format!("coming-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bundles")).unwrap();
        fs::create_dir_all(dir.join("release/files")).unwrap();
        fs::write(dir.join("bundles/org.example.browser.dkv"), vec![7u8; 300_000]).unwrap();
        let sha256 = hex(digest(&SHA256, list.as_bytes()).as_ref());
        fs::write(dir.join("release/files").join(&sha256), list).unwrap();
        let release = format!(
            r#"{{"format":1,"version":"0.14.0","commit":"c","toolchain":"t","built":"2026-11-06T00:00:00Z",
            "updates_from":"0.14.0","files":[
            {{"path":"resources","kind":"directory","mode":"0755"}},
            {{"path":"resources/bundled","kind":"directory","mode":"0755"}},
            {{"path":"{}","kind":"file","mode":"0644","size":{},"sha256":"{sha256}"}}]}}"#,
            comes_with::FILE,
            list.len()
        );
        (dir, Release::parse(release.as_bytes()).unwrap())
    }

    fn answers(profile: Profile) -> Answers {
        let mut answers = Answers::parse(EXAMPLE.as_bytes()).unwrap();
        answers.profile = profile;
        answers
    }

    #[test]
    fn a_desktop_gets_its_files_and_the_log_says_what_is_missing() {
        let (dir, release) = medium("desktop", LIST);
        let find =
            |profile| Coming::find(&answers(profile), &release, &dir.join("release")).unwrap();
        assert_eq!(find(Profile::Server).bytes(), 0);
        let coming = find(Profile::Desktop);
        assert_eq!((coming.bytes(), coming.room()), (300_000, 1_500_000));
        assert_eq!(coming.missing, ["org.example.engine"]);
        let mut seen = Vec::new();
        let mut log = Log::create(&dir.join("install.log"), false).unwrap();
        coming.copy(&dir.join("state"), &mut log, &mut |_, done| seen.push(done)).unwrap();
        let said = fs::read_to_string(dir.join("install.log")).unwrap();
        assert!(said.contains("org.example.engine is not on the install medium"), "{said}");
        assert_eq!(seen.last(), Some(&300_000));
        let arrived = dir.join("state").join(ARRIVING).join("org.example.browser.dkv");
        assert_eq!(fs::read(&arrived).unwrap(), vec![7u8; 300_000]);
        assert_eq!(fs::metadata(&arrived).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_release_that_comes_with_nothing_has_no_list() {
        let (dir, mut release) = medium("none", LIST);
        release.files.pop();
        let found = Coming::find(&answers(Profile::Desktop), &release, &dir.join("release"));
        assert_eq!(found.unwrap().room(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_list_that_is_wrong_or_damaged_fails() {
        let (dir, release) = medium("wrong", "bundle = 1");
        let find = || Coming::find(&answers(Profile::Desktop), &release, &dir.join("release"));
        assert!(find().unwrap_err().contains("comes-with.toml"));
        let (sha256, _) = release.files[2].file().unwrap();
        fs::write(dir.join("release/files").join(sha256), "bundle = 2").unwrap();
        assert!(find().unwrap_err().contains("the stick is damaged"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
