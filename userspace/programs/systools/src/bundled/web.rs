// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A permission allowed from the web console (ADR 1430), for servers
//! without a screen: what the question says, and the yes.
//!
//! Both are root's to ask, for an account it names: authd(8) starts the
//! programs that do, once it checked the person. [`words`] is all that the
//! page shows of the app, so that nobody reads a name or a phrase that
//! bundled did not find itself. [`give`] keeps a yes only for the version
//! whose words were read, and only when authd says that a person proved
//! this very yes, so that a script of root's gives nothing by asking
//! (ADR 0493).
//!
//! What a first run of the app may ask ([`super::ask`]) may be allowed
//! here, and nothing else, and the same grant is kept.

use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

use accounts::console::Console;
use manifest::bundle::permissions::{self, Permission, Tier};
use manifest::bundle::{Manifest, Request as Asked};
use serde::Serialize;

use super::{Connection, NAME_SHOWN, Shared, account, asked_of, now, record, shown_words};
use crate::bundles::grants::{self, Grant, Said};
use crate::bundles::protocol::Answer;
use crate::bundles::registry::{Installed, Place};
use crate::bundles::run::asks_a_person;
use crate::bundles::sheet;
use crate::sys;

/// What the question says, as one JSON document.
#[derive(Serialize)]
struct Words<'a> {
    id: &'a str,
    /// What the app calls itself.
    name: String,
    version: &'a str,
    permission: &'a str,
    /// What it asks to do, after "asks to:".
    asks_to: String,
    /// Whether the permission is asked with a warning.
    warning: bool,
    /// The catalog it came from, or nothing for one installed from a file.
    catalog: Option<String>,
    /// Who publishes it, where a catalog vouches for that (ADR 0592): what
    /// an app from a file says of its publisher is its own word alone.
    publisher: Option<String>,
    /// The key that signed it, as bundled recorded it.
    key: String,
    /// Whether it is installed for this account alone, which any program
    /// of the account's can do, and not for everyone.
    own: bool,
    /// The SHA-256 of its signed list, which the yes names.
    list: &'a str,
    /// What the account said before: `allow` or `never`, or nothing.
    said: Option<&'static str>,
    /// Since when, in seconds since 1970.
    since: Option<u64>,
}

/// A permission of an installed app that a person may be asked about.
struct Question {
    /// The account it is asked of.
    uid: u32,
    installed: Installed,
    manifest: Manifest,
    permission: &'static Permission,
    request: Asked,
}

/// What `uid` may be asked of `permission` for the app `id` that they run.
///
/// # Errors
///
/// When the asker is not root, the app is not installed or runs from a
/// folder, which is asked about as it runs (ADR 1244), or it does not ask
/// whoever runs it for the permission.
fn question(
    shared: &Shared,
    asker: u32,
    uid: u32,
    id: &str,
    permission: &str,
) -> Result<Question, String> {
    if asker != 0 {
        return Err("only authd, which runs as root, asks for the web console".into());
    }
    if shared.lock().developed(uid, id).is_some() {
        return Err(format!("{id} runs from a folder: it asks as it runs"));
    }
    let (installed, manifest) = super::with_manifest(shared, uid, id)?;
    let permission = askable(permission)?;
    let request = asked_of(&manifest, permission.name)
        .ok_or_else(|| format!("{id} does not ask for {}", permission.name))?;
    if !asks_a_person(&manifest, permission.name) {
        return Err(format!(
            "{} is for the services of {id}, which an administrator sets up",
            permission.name
        ));
    }
    Ok(Question { uid, installed, manifest, permission, request })
}

/// The permission `name`, if an app that first uses it asks the person.
fn askable(name: &str) -> Result<&'static Permission, String> {
    let found = permissions::find(name).ok_or("no such permission")?;
    if !matches!(found.tier, Tier::FirstUse | Tier::Warning) {
        return Err(format!("{name} is not asked: it is given {}", found.tier.words()));
    }
    grants::givable(found).map_err(|why| format!("{name}, {why}"))?;
    Ok(found)
}

/// `permission-words`: what the question whether `id` may have
/// `permission` says to the account `uid`, and what they said before.
///
/// # Errors
///
/// As [`question`].
pub(super) fn words(
    shared: &Shared,
    connection: &mut Connection,
    asker: u32,
    (uid, id, permission): (u32, &str, &str),
) -> Result<String, String> {
    let question = question(shared, asker, uid, id, permission)?;
    let catalog = {
        let registry = shared.lock();
        registry.catalog_bound(question.installed.place, id).map(|bound| bound.catalog.clone())
    };
    let before = shared.grants().of(uid, id, &question.installed.key);
    let document = crate::json::line(&question.words(catalog, &before)).map_err(|f| f.message)?;
    connection.send(&Answer::Document(document)).map_err(|e| format!("{e}"))?;
    Ok("the question's words".into())
}

impl Question {
    /// Its words, for an app from `catalog`, if it came from one, of which
    /// the account said `before`.
    fn words(&self, catalog: Option<String>, before: &[Grant]) -> Words<'_> {
        let asked = grants::words(&self.request);
        let said = before.iter().find(|grant| {
            // A yes to less than it asks for now is asked about again.
            grant.permission == self.permission.name
                && match grant.said {
                    Said::Allow => grants::covers(&grant.given, &asked),
                    Said::Never => grants::covers(&grant.asked, &asked),
                }
        });
        let asks_to = if self.uid == 0 && self.permission.name == grants::YOUR_ACCESS {
            "run with everything root can reach, without a sandbox".into()
        } else {
            grants::phrase(self.permission, Some(&self.request), &asked)
        };
        let publisher =
            catalog.is_some().then(|| sheet::shown(&self.manifest.publisher.name.0, NAME_SHOWN));
        Words {
            id: &self.installed.id,
            name: sheet::shown(&self.manifest.name.0, NAME_SHOWN),
            version: &self.installed.version,
            permission: self.permission.name,
            asks_to,
            warning: self.permission.tier == Tier::Warning,
            catalog,
            publisher,
            key: self.installed.key.encoded(),
            own: matches!(self.installed.place, Place::User(_)),
            list: &self.installed.list,
            said: said.map(|grant| grant.said.word()),
            since: said.map(|grant| grant.since),
        }
    }
}

/// `permission-give`: keeps the yes of the account `uid` to `permission`
/// for `id`, as the version whose list has the SHA-256 `list` asks for it.
///
/// # Errors
///
/// As [`question`]; when another version is installed than the one asked
/// about; when no person proved this yes in the web console.
pub(super) fn give(
    shared: &Shared,
    connection: &Connection,
    asker: u32,
    (uid, id, permission): (u32, &str, &str),
    list: &str,
) -> Result<String, String> {
    let Question { installed, permission: found, request, .. } =
        question(shared, asker, uid, id, permission)?;
    if installed.list != list {
        return Err(format!("{id} changed since you were asked: read the question again"));
    }
    let person = proved(&connection.stream, uid, id, permission, list)?;
    let asked = grants::words(&request);
    let shown = shown_words(&asked);
    let grant = Grant {
        permission: found.name.into(),
        said: Said::Allow,
        since: now(),
        given: asked.clone(),
        asked,
    };
    record(shared, uid, id, installed.key, grant)?;
    let whose = account(uid).map_or_else(|_| format!("user {uid}"), |user| user.name);
    audit!(
        "{person} allowed {id} {permission}{shown} for {whose}, from now on, in the web console"
    );
    Ok(format!("allowed {id} {permission}{shown}"))
}

/// The person who proved, in the web console, the yes that the process at
/// the other end of `stream` says, as authd has it.
///
/// # Errors
///
/// When none did, or authd does not answer.
fn proved(
    stream: &UnixStream,
    uid: u32,
    id: &str,
    permission: &str,
    list: &str,
) -> Result<String, String> {
    use accounts::request::{Answer, Request};
    let state = radix_abi::file::socket_state(&sys::SYS, sys::slot_of(stream.as_raw_fd()))
        .map_err(|_| "the program that asks is gone")?;
    let asked = Console::PermissionProven {
        process: state.peer,
        uid,
        id: id.into(),
        permission: permission.into(),
        list: list.into(),
    };
    match crate::account::ask(&Request::Console(asked)).map_err(|fail| fail.message)? {
        Answer::Done(person) => Ok(person),
        Answer::Refused(why) => Err(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundles::developed::Developed;
    use crate::bundles::minisign::PublicKey;

    /// Podman as `place` has it, whose command runs with your access.
    fn podman(place: Place) -> Question {
        let manifest = manifest::bundle::from_json(
            r#"{"manifest_version": 2, "id": "io.podman.podman", "name": "Podman",
                "summary": "Runs containers", "version": "5.7",
                "publisher": {"name": "The Podman project"},
                "license": "Apache-2.0", "requires_os": "1.0", "architectures": ["x86_64"],
                "programs": {"podman": {"path": {"x86_64": "bin/podman"}}},
                "commands": [{"name": "podman", "program": "podman",
                              "runs_with": "your-access"}]}"#,
        )
        .unwrap();
        let key =
            PublicKey::decode("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3").unwrap();
        let installed = Installed {
            place,
            id: "io.podman.podman".into(),
            version: "5.7".into(),
            key,
            when: 1,
            list: "ab".repeat(32),
        };
        let request = asked_of(&manifest, grants::YOUR_ACCESS).unwrap();
        let permission = askable(grants::YOUR_ACCESS).unwrap();
        Question { uid: 1000, installed, manifest, permission, request }
    }

    fn grant(permission: &str, said: Said) -> Grant {
        Grant {
            permission: permission.into(),
            said,
            since: 7,
            given: Vec::new(),
            asked: Vec::new(),
        }
    }

    #[test]
    fn the_words_are_what_bundled_recorded() {
        let everyones = podman(Place::Everyone);
        let words = everyones.words(Some("dukovo".into()), &[]);
        assert_eq!((words.id, words.list), ("io.podman.podman", "ab".repeat(32).as_str()));
        assert_eq!((words.name.as_str(), words.version), ("Podman", "5.7"));
        assert_eq!(words.asks_to, "run with everything you can reach, without a sandbox");
        assert!(words.warning && !words.own);
        assert_eq!((words.catalog.as_deref(), words.said), (Some("dukovo"), None));
        assert_eq!(words.publisher.as_deref(), Some("The Podman project"));
        let machines = Question { uid: 0, ..podman(Place::Everyone) };
        let asks_to = machines.words(None, &[]).asks_to;
        assert_eq!(asks_to, "run with everything root can reach, without a sandbox");
        // One that a program of the person's could have installed says so.
        let own = podman(Place::User(1000));
        let words = own.words(None, &[]);
        assert!(words.own && words.catalog.is_none() && words.publisher.is_none());
        assert_eq!(words.key, own.installed.key.encoded());
    }

    #[test]
    fn what_was_said_before_is_of_the_same_permission() {
        let podman = podman(Place::Everyone);
        let said = |before: &[Grant]| podman.words(None, before).said;
        assert_eq!(said(&[grant(grants::YOUR_ACCESS, Said::Allow)]), Some("allow"));
        assert_eq!(said(&[grant(grants::YOUR_ACCESS, Said::Never)]), Some("never"));
        assert_eq!(said(&[grant("network.listen", Said::Allow)]), None);
    }

    #[test]
    fn only_root_asks_and_only_of_an_app_that_is_there() {
        let shared = Shared::empty();
        let ask = |asker| {
            question(&shared, asker, 1000, "io.podman.podman", grants::YOUR_ACCESS).err().unwrap()
        };
        assert!(ask(1000).contains("only authd"), "{}", ask(1000));
        assert!(ask(0).contains("not installed"), "{}", ask(0));
        // One that runs from a folder asks as it runs, and has no signed
        // list that could not change under a yes.
        let id = "io.podman.podman.dev";
        let Question { installed, .. } = podman(Place::User(1000));
        let app = Installed { id: id.into(), ..installed };
        let folder = Developed { app, path: "/users/alex/podman".into() };
        shared.lock().developing.record(folder).unwrap();
        let refused = question(&shared, 0, 1000, id, grants::YOUR_ACCESS).err().unwrap();
        assert!(refused.contains("runs from a folder"), "{refused}");
    }

    #[test]
    fn what_no_first_run_asks_is_not_asked_here() {
        for permission in permissions::LIST {
            let asked = matches!(permission.tier, Tier::FirstUse | Tier::Warning);
            let givable = grants::givable(permission).is_ok();
            assert_eq!(askable(permission.name).is_ok(), asked && givable, "{}", permission.name);
        }
        assert!(askable("everything").is_err());
    }
}
