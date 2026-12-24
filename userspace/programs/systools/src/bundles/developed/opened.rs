// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folder an app runs from, as its runner opens it (ADR 1244): the
//! counterpart of `run::open_sealed` and `run::open_program` for a folder
//! that is not sealed.
//!
//! bundled checked the folder as the run began and says the path, the key
//! and the SHA-256 of the list it found. The runner opens the path itself,
//! holds what it opened to the same key and list, and reads every file of it
//! just before the program starts ([`super::folder`]). Whatever another
//! program put at that path since bundled looked is so either the same build
//! or refused, and whatever is put there later is not what the app is given,
//! as its view holds the folder that was opened.
//!
//! The view has the folder read-only at the place an installed app has its
//! own, `~/applications/NAME-dev`, wherever it is on the disk. So an app
//! learns nothing of where it was built, and none works by the path of its
//! developer's folder alone. A command that runs with the person's access
//! has no view, and finds the folder where it is.

use std::ffi::OsString;
use std::fs::File;
use std::io::Seek;
use std::os::fd::OwnedFd;

use dkv::develop::{News, id_of, is_developed};
use manifest::bundle::{Manifest, RunsWith};

use super::folder::{self, Signed};
use crate::bundles::folder::fd_stat;
use crate::bundles::protocol::Found;
use crate::bundles::registry::Place;
use crate::bundles::run::{ARCH, Choice, Chosen, Sealed};
use crate::bundles::sheet;

/// Opens the folder at `from`, which is the one of the app `found`, to be
/// seen in the folder `places` of its person's apps. Its files are not looked
/// at yet: [`open_program`] does that.
///
/// # Errors
///
/// When it is not the build that bundled found.
pub fn open(found: &Found, from: &str, places: &str) -> Result<Sealed, String> {
    let Place::User(uid) = found.place else {
        return Err(format!("{} runs from a folder, which only a person's app does", found.id));
    };
    let folder = folder::open(from).map_err(|e| format!("{from}: {e}"))?;
    let signed = folder::read_signed(&folder, uid).map_err(|why| format!("{from}: {why}"))?;
    let Signed { key, list, mut manifest, listed } = signed;
    if list != found.list || key != found.key {
        return Err(format!("{from}: another build was put there as it started: run it again"));
    }
    if is_developed(&found.id) {
        manifest.id.0 = id_of(&manifest.id.0);
    }
    if manifest.full_id() != found.id {
        return Err(format!("{from}: its manifest is {}'s", manifest.full_id()));
    }
    let path = format!("{places}/{}", found.folder);
    Ok(Sealed { folder, path, manifest, listed, developer: Some(uid) })
}

/// Checks every file of `sealed`, a folder of `uid`'s, and opens the program
/// at `path` in it: a file of theirs that nobody else may change and that
/// may run, with the hash the signed list has.
///
/// # Errors
///
/// For the first file that is not as the list has it.
pub fn open_program(sealed: &Sealed, uid: u32, path: &str) -> Result<OwnedFd, String> {
    let Sealed { folder, manifest, listed, .. } = sealed;
    let named = |why: String| format!("{}: {why}", manifest.full_id());
    folder::check_files(folder, uid, manifest, listed).map_err(named)?;
    let entry = listed.iter().find(|entry| entry.path == path);
    let entry = entry.ok_or_else(|| named(format!("{path}: not in its signed list")))?;
    // Opened again, as the one that runs is not to be one that was put in
    // its place since.
    let read = || {
        let mut file = File::from(folder::open_file(folder, path)?);
        let st = fd_stat(&file)?;
        let size = u64::try_from(st.st_size).unwrap_or(u64::MAX);
        let hash = folder::hash_of(file.try_clone()?.into(), size)?;
        file.rewind()?;
        Ok::<_, std::io::Error>((file, st, hash))
    };
    let (file, st, hash) = read().map_err(|e| named(format!("{path}: {e}")))?;
    folder::check_theirs(&st, uid, path).map_err(named)?;
    let is_program = st.st_mode & libc::S_IFMT == libc::S_IFREG && st.st_mode & 0o111 != 0;
    if !is_program || hash != entry.sha256 {
        return Err(named(format!("{path}: it changed as it was checked")));
    }
    Ok(file.into())
}

/// The service of `manifest` that `choice` names as a command, as a program
/// to run, or with nothing named its first, when it adds no command: with its
/// arguments and environment, in the terminal, until it ends. None when a
/// command or a program is meant.
pub fn service(manifest: &Manifest, choice: &Choice) -> Option<Chosen> {
    let is_command = |name: &str| manifest.commands.iter().any(|command| command.name == *name);
    let service = match choice {
        Choice::Command(name) if is_command(name) => None,
        Choice::Command(name) => manifest.services.iter().find(|s| s.name.0 == *name),
        Choice::First => manifest.services.first().filter(|_| manifest.commands.is_empty()),
        Choice::Launcher { .. } => None,
    }?;
    let program = manifest.programs.get(service.program.0.as_str())?;
    let environment = service.environment.0.iter();
    Some(Chosen {
        program: service.program.to_string(),
        path: program.path.get(&ARCH)?.0.clone(),
        runs_with: RunsWith::Sandbox,
        arg0: service.name.0.clone(),
        arguments: service.arguments.iter().map(OsString::from).collect(),
        environment: environment.map(|(name, value)| format!("{name}={value}")).collect(),
    })
}

/// The news that the app of `manifest` runs.
pub fn started(manifest: &Manifest) -> News {
    News::Started {
        id: manifest.full_id(),
        name: sheet::shown(&manifest.name.0, 60),
        version: manifest.version.0.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;

    use super::super::testing::{self, App, key, own_uid};
    use super::*;

    /// What bundled finds of `app` now.
    fn found(app: &App) -> Found {
        let folder = folder::open(app.path()).unwrap();
        let signed = folder::read_signed(&folder, own_uid()).unwrap();
        Found {
            place: Place::User(own_uid()),
            id: "org.example.notes.dev".into(),
            key: signed.key,
            list: signed.list,
            folder: "notes-dev".into(),
            name: "notes-dev".into(),
            developed: Some(app.path().into()),
        }
    }

    fn opened(found: &Found) -> Result<Sealed, String> {
        open(found, found.developed.as_deref().unwrap(), "/users/alex/applications")
    }

    fn program(sealed: &Sealed) -> Result<OwnedFd, String> {
        open_program(sealed, sealed.developer.unwrap(), "bin/notes")
    }

    /// What the program holds from where it is, which is its start.
    fn text(program: Result<OwnedFd, String>) -> String {
        let mut text = String::new();
        File::from(program.unwrap()).read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn what_bundled_found_is_opened_and_seen_where_apps_are() {
        let app = App::new("opened", &key(1));
        let sealed = opened(&found(&app)).unwrap();
        assert_eq!(sealed.path, "/users/alex/applications/notes-dev");
        assert_eq!(sealed.manifest.full_id(), "org.example.notes.dev");
        assert_eq!(text(program(&sealed)), "#!/bin/sh\n");
    }

    #[test]
    fn a_service_runs_with_its_arguments_by_its_name_or_where_there_is_no_command() {
        let services = r#",
  "services": [{ "name": "syncd", "program": "notes", "arguments": ["--serve"],
                 "environment": { "MODE": "fast" } }]"#;
        let commands = r#",
  "commands": [{ "name": "notes", "program": "notes", "runs_with": "sandbox" }]"#;
        let read = |more: &str| manifest::bundle::from_json(&testing::manifest(more)).unwrap();
        let command = |name: &str| Choice::Command(name.into());
        let only = read(services);
        let chosen = service(&only, &Choice::First).unwrap();
        assert_eq!((chosen.path.as_str(), chosen.arg0.as_str()), ("bin/notes", "syncd"));
        assert_eq!(
            (chosen.arguments, chosen.environment),
            (vec![OsString::from("--serve")], vec!["MODE=fast".to_string()],)
        );
        assert_eq!(service(&only, &command("other")), None);
        let both = read(&format!("{services}{commands}"));
        assert_eq!(service(&both, &Choice::First), None, "its command runs");
        assert_eq!(service(&both, &command("notes")), None);
        assert!(service(&both, &command("syncd")).is_some());
        assert_eq!(service(&read(""), &Choice::First), None);
    }

    #[test]
    fn a_folder_that_was_replaced_since_bundled_looked_is_refused() {
        let app = App::new("replaced", &key(1));
        let mut before = found(&app);
        // The next build, though signed by the same key.
        fs::write(app.at("data/words/list.txt"), "one three\n").unwrap();
        app.sign(&key(1));
        assert!(opened(&before).err().unwrap().contains("another build was put there"));
        // The same list signed by another key.
        before = found(&app);
        before.key = key(2).public();
        assert!(opened(&before).err().unwrap().contains("another build was put there"));
        // Another app altogether, wherever bundled's answer came from.
        before = found(&app);
        before.id = "org.example.mail.dev".into();
        assert!(opened(&before).err().unwrap().contains("its manifest is org.example.notes.dev's"));
        before = found(&app);
        before.place = Place::Everyone;
        assert!(opened(&before).err().unwrap().contains("only a person's app"));
    }

    #[test]
    fn a_folder_put_in_the_place_of_the_one_that_was_opened_is_not_what_runs() {
        let app = App::new("moved", &key(1));
        let sealed = opened(&found(&app)).unwrap();
        let aside = format!("{}-aside", app.path());
        fs::rename(app.path(), &aside).unwrap();
        fs::create_dir_all(app.at("bin")).unwrap();
        fs::write(app.at("bin/notes"), "#!/bin/other\n").unwrap();
        fs::set_permissions(app.at("bin/notes"), Permissions::from_mode(0o755)).unwrap();
        assert_eq!(text(program(&sealed)), "#!/bin/sh\n");
        fs::remove_dir_all(aside).unwrap();
    }

    #[test]
    fn a_file_that_changed_since_the_folder_was_opened_stops_the_start() {
        let app = App::new("changed", &key(1));
        let sealed = opened(&found(&app)).unwrap();
        fs::write(app.at("bin/notes"), "#!/bin/other\n").unwrap();
        let why = program(&sealed).unwrap_err();
        assert!(why.contains("bin/notes: changed since it was signed"), "{why}");
        // Of the account's alone, and no other's.
        let why = open_program(&sealed, own_uid() + 1, "bin/notes").unwrap_err();
        assert!(why.contains("belongs to another account"), "{why}");
        fs::write(app.at("bin/notes"), "#!/bin/sh\n").unwrap();
        fs::write(app.at("bin/more"), "").unwrap();
        assert!(program(&sealed).unwrap_err().contains("bin/more: not in its signed list"));
        fs::remove_file(app.at("bin/more")).unwrap();
        program(&sealed).unwrap();
        let why = open_program(&sealed, own_uid(), "bin/none").unwrap_err();
        assert!(why.contains("bin/none: not in its signed list"), "{why}");
    }
}
