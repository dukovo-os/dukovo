// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan of a signing (ADR 0594): what a batch would change in the
//! catalog's targets, written down to be read before anything is signed,
//! and its digest, which the signing is then held to. What is signed is
//! listed again when it is signed; a digest that differs from the one read
//! means the list moved, and nothing is signed.
//!
//! A plan that signs the catalog's Python packages (ADR 0916) is of
//! [`FORMAT_PYTHON`] and lists them in a `python` object of its own; any
//! other is of [`FORMAT`], as before there were any, so that a reader of
//! that format alone refuses a plan with wheels rather than show it
//! without them.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::python::Python;
use crate::{Changes, Repo, keys, write};

/// The plan file's format, and that of what its digest is over.
pub const FORMAT: u64 = 1;

/// The format of a plan that signs the `python` role too.
pub const FORMAT_PYTHON: u64 = 2;

/// What a plan signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Bundles added or taken out, and publishers marked verified.
    Sign,
    /// The targets again with no bundle read: their expiry renewed, with
    /// any publishers marked verified.
    Renew,
    /// A version withdrawn (ADR 0593).
    Withdraw,
}

impl Action {
    /// Its word in a plan.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Action::Sign => "sign",
            Action::Renew => "renew",
            Action::Withdraw => "withdraw",
        }
    }
}

/// A batch to sign, as listed before it is.
#[derive(Debug)]
pub struct Plan {
    /// What it signs.
    pub action: Action,
    /// The version of the targets it is signed after: 0 for none.
    pub after: u64,
    /// What it changes.
    pub changes: Changes,
    /// The bytes it is signed after.
    pub followed: Followed,
}

/// The SHA-256, in hex, of the metadata a plan is signed after, as it
/// was when the plan was made: a signing held to the plan's digest signs
/// nothing if either file is other bytes by then, though its version is
/// the same.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Followed {
    /// `targets.json`'s, if there is one.
    pub targets: Option<String>,
    /// `python.json`'s, if there is one.
    pub python: Option<String>,
}

impl Plan {
    /// Its format: [`FORMAT_PYTHON`] when it signs the `python` role,
    /// [`FORMAT`] otherwise.
    #[must_use]
    pub fn format(&self) -> u64 {
        if self.changes.python.signs() { FORMAT_PYTHON } else { FORMAT }
    }

    /// The SHA-256, in lower-case hex, of what signing the plan writes into
    /// the targets: the action, the targets version it follows, each path
    /// added as it is listed (length, hashes, ID, version, name and
    /// publisher mark), the paths taken out and newly marked verified, and
    /// each withdrawal's kind and reason. Taken over canonical JSON, whose
    /// object keys are sorted, so that it does not hang on the order a map
    /// keeps.
    ///
    /// It leaves out what the clock gives at the moment of signing, a
    /// withdrawal's `since` and the targets' expiry, so that a plan listed
    /// again a minute later has the same digest; and the bundles packed
    /// again, which sign nothing.
    ///
    /// It covers the SHA-256 of the `targets.json` it follows, and a plan
    /// that signs the `python` role covers the role too: the version and
    /// the SHA-256 of the `python.json` it follows, each path added as it
    /// is listed, the paths taken out, and whether it is signed again as
    /// it is.
    ///
    /// # Errors
    ///
    /// Only if a listed value is a number that is not an integer, which
    /// no target has.
    pub fn digest(&self) -> Result<String, String> {
        let changes = &self.changes;
        let added: Map<String, Value> =
            changes.added.iter().map(|(path, info)| (path.clone(), info.clone())).collect();
        let withdrawn: Map<String, Value> = changes
            .withdrawn
            .iter()
            .map(|(path, w)| (path.clone(), json!({ "kind": w["kind"], "reason": w["reason"] })))
            .collect();
        let sorted = |paths: &[String]| {
            let mut paths = paths.to_vec();
            paths.sort();
            paths
        };
        let mut value = json!({
            "format": self.format(),
            "action": self.action.word(),
            "after": self.after,
            "after_sha256": self.followed.targets,
            "added": added,
            "removed": sorted(&changes.removed),
            "verified": sorted(&changes.verified),
            "withdrawn": withdrawn,
        });
        let python = &changes.python;
        if python.signs() {
            let added: Map<String, Value> =
                python.added.iter().map(|(path, info)| (path.clone(), info.clone())).collect();
            value["python"] = json!({
                "after": python.after,
                "after_sha256": self.followed.python,
                "added": added,
                "removed": sorted(&python.removed),
                "renew": python.renew,
            });
        }
        let bytes = tuf::json::canonical(&value).map_err(|e| e.to_string())?;
        Ok(crate::sha256_of_data(&bytes))
    }
}

impl Repo {
    /// The plan of signing `changes` as `action` after the targets signed
    /// now.
    ///
    /// # Errors
    ///
    /// If the targets cannot be read.
    pub fn plan(&self, action: Action, changes: Changes) -> Result<Plan, String> {
        let targets = self.targets()?;
        let after = targets.as_ref().map_or(0, |targets| targets.signed.version);
        let followed = Followed {
            targets: targets.map(|targets| crate::sha256_of_data(&targets.bytes)),
            python: self.python()?.map(|python| crate::sha256_of_data(&python.bytes)),
        };
        Ok(Plan { action, after, changes, followed })
    }

    /// The plan as a person reads it, and as Dukovo Ops shows it: the
    /// targets version it follows and the one it makes, with the expiry
    /// signing now would give over `days`; the keys in `keys/` that the
    /// root names for targets; each change with its bundle's ID and
    /// version, a version's next build with the build it replaces, its
    /// files that differ and its reason (ADR 0595); the bundles packed
    /// again, which stay as signed, with their files and the next build
    /// that would publish them; and the digest that signing is held to.
    /// A plan that signs the `python` role lists it as `python`: the
    /// role's version it follows and the one it makes, each wheel or sdist
    /// added, taken out or built again, and whether it is renewed.
    ///
    /// # Errors
    ///
    /// If the targets, the root or the keys cannot be read.
    pub fn plan_json(&self, plan: &Plan, days: i64) -> Result<Value, String> {
        let listed = self.targets()?.map_or_default(|t| t.signed.signed.targets);
        let field = |path: &str, key: &str| {
            listed
                .get(path)
                .and_then(|t| t.custom.as_ref()?.get(key).cloned())
                .unwrap_or(Value::Null)
        };
        let named = |path: &String| json!({ "path": path, "id": field(path, "id"), "version": field(path, "version") });
        let ids: BTreeSet<String> = listed
            .keys()
            .filter_map(|path| field(path, "id").as_str().map(str::to_string))
            .collect();
        let changes = &plan.changes;
        let added: Vec<Value> = changes
            .added
            .iter()
            .map(|(path, info)| {
                let custom = &info["custom"];
                let mut entry = json!({
                    "path": path,
                    "id": custom["id"],
                    "name": custom["name"],
                    "version": custom["version"],
                    "length": info["length"],
                    "sha256": info["hashes"]["sha256"],
                    "verified": custom["owner"] == "verified",
                    "change": if custom["id"].as_str().is_some_and(|id| ids.contains(id)) {
                        "update"
                    } else {
                        "new"
                    },
                });
                if let Some(rebuild) = changes.rebuilds.get(path) {
                    entry["change"] = "rebuild".into();
                    entry["replaces"] = rebuild.replaces.clone().into();
                    entry["files"] = rebuild.files.json();
                    entry["reason"] = custom["rebuild"]["reason"].clone();
                }
                entry
            })
            .collect();
        let withdrawn: Vec<Value> = changes
            .withdrawn
            .iter()
            .map(|(path, w)| {
                let mut entry = named(path);
                entry["kind"] = w["kind"].clone();
                entry["reason"] = w["reason"].clone();
                entry
            })
            .collect();
        let rebuilt: Vec<Value> = changes
            .rebuilt
            .iter()
            .map(|r| {
                json!({
                    "path": r.path,
                    "id": r.id,
                    "version": r.version,
                    "files": r.files.json(),
                    "next": r.next,
                })
            })
            .collect();
        let signers: Vec<Value> = match self.root()? {
            Some(root) => {
                let ids =
                    &root.signed.signed.roles.get("targets").map_or_default(|r| r.keyids.clone());
                keys::read_all(&self.keys_dir())?
                    .iter()
                    .filter(|key| ids.contains(&key.key.id()))
                    .map(|key| json!({ "name": key.name, "serial": key.yubikey }))
                    .collect()
            }
            None => Vec::new(),
        };
        let mut value = json!({
            "format": plan.format(),
            "action": plan.action.word(),
            "targets": {
                "after": plan.after,
                "version": plan.after + 1,
                "expires": tuf::repo::expires_in(days),
            },
            "signers": signers,
            "added": added,
            "removed": changes.removed.iter().map(named).collect::<Vec<_>>(),
            "verified": changes.verified.iter().map(named).collect::<Vec<_>>(),
            "withdrawn": withdrawn,
            "rebuilt": rebuilt,
            "digest": plan.digest()?,
        });
        if changes.python.signs() {
            value["python"] = self.python_json(&changes.python, days)?;
        }
        Ok(value)
    }

    /// The `python` object of a plan that signs the role.
    fn python_json(&self, python: &Python, days: i64) -> Result<Value, String> {
        let listed = self.python()?.map_or_default(|p| p.signed.signed.targets);
        let projects: BTreeSet<String> = listed
            .values()
            .filter_map(|t| Some(t.custom.as_ref()?.get("project")?.as_str()?.to_string()))
            .collect();
        let field = |path: &str, key: &str| {
            listed
                .get(path)
                .and_then(|t| t.custom.as_ref()?.get(key).cloned())
                .unwrap_or(Value::Null)
        };
        let added: Vec<Value> = python
            .added
            .iter()
            .map(|(path, info)| {
                let custom = &info["custom"];
                let known = custom["project"].as_str().is_some_and(|p| projects.contains(p));
                json!({
                    "path": path,
                    "project": custom["project"],
                    "version": custom["version"],
                    "tags": custom.get("tags").cloned().unwrap_or_else(|| json!([])),
                    "requires_python": custom["requires_python"],
                    "length": info["length"],
                    "sha256": info["hashes"]["sha256"],
                    "change": if known { "update" } else { "new" },
                    "source": path.starts_with(dkv::wheels::SOURCES),
                })
            })
            .collect();
        let removed: Vec<Value> = python
            .removed
            .iter()
            .map(|path| {
                json!({
                    "path": path,
                    "project": field(path, "project"),
                    "version": field(path, "version"),
                })
            })
            .collect();
        let rebuilt: Vec<Value> = python
            .rebuilt
            .iter()
            .map(|r| {
                json!({
                    "path": r.path,
                    "signed_sha256": r.signed_sha256,
                    "taken_out": r.taken_out,
                    "built_sha256": r.built_sha256,
                })
            })
            .collect();
        Ok(json!({
            "after": python.after,
            "version": python.after + 1,
            "expires": tuf::repo::expires_in(crate::python::days(days)),
            "added": added,
            "removed": removed,
            "rebuilt": rebuilt,
            "renew": python.renew,
        }))
    }

    /// Writes [`Repo::plan_json`] to `file`, whole or not at all, and gives
    /// what it wrote.
    ///
    /// # Errors
    ///
    /// If the plan cannot be made or `file` cannot be written.
    pub fn write_plan(&self, plan: &Plan, days: i64, file: &Path) -> Result<Value, String> {
        let value = self.plan_json(plan, days)?;
        let mut text = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
        text.push(b'\n');
        write(file, &text)?;
        Ok(value)
    }
}
