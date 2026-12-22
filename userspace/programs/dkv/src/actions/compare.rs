// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folder against that of the app's last release.
//!
//! A command's ID and its arguments are in the person's key bindings and
//! scripts, and in what clients have learned, so they are part of the app's
//! interface: a release that takes one away, or takes less than the last
//! one did, says so by its version.
//!
//! The last release's folder is `commands/.released`: a copy of its files,
//! and the file `version` with the version it was. `ob app --released`
//! writes it, and it is kept in the source tree with the rest of the folder.

use std::collections::BTreeSet;
use std::path::Path;

use manifest::bundle::actions::ActionKind;

use super::folder::{Argument, Entry, Folder, Group, Shape, Type};
use super::offered::Offered;
use super::schema::{Schemas, range};
use super::{Finding, Findings};

/// The folder of the last release's files, in the commands folder.
pub const RELEASED: &str = ".released";
/// The file in it that holds that release's version.
pub const RELEASED_VERSION: &str = "version";

/// The last release: its version and its folder.
#[derive(Debug, Default)]
pub(super) struct Released {
    pub version: String,
    pub folder: Folder,
}

impl Released {
    /// Reads the last release's folder in `commands`, if the app has had
    /// one.
    ///
    /// # Errors
    ///
    /// Why a file of it cannot be read from the disk.
    pub fn read(
        commands: &Path,
        shown: &str,
        findings: &mut Findings,
    ) -> Result<Option<Released>, String> {
        let dir = commands.join(RELEASED);
        if !dir.exists() {
            return Ok(None);
        }
        let folder = Folder::read(&dir, &format!("{shown}/{RELEASED}"), findings)?;
        let path = dir.join(RELEASED_VERSION);
        let version = std::fs::read_to_string(&path)
            .map_err(|err| format!("{} cannot be read: {err}", path.display()))?;
        Ok(Some(Released { version: version.trim().to_owned(), folder }))
    }

    /// The prefixes of its groups.
    pub fn prefixes(&self) -> BTreeSet<&str> {
        self.folder.groups.iter().map(|group| group.prefix.as_str()).collect()
    }
}

/// Refuses what `version` of the app takes away from the last release,
/// unless its major version is another: `offered` is what the app offers
/// now, whose types `schemas` has.
pub(super) fn compare(
    released: &Released,
    version: &str,
    offered: &[Offered<'_>],
    schemas: Schemas<'_>,
    findings: &mut Findings,
) {
    if breaking_allowed(&released.version, version) {
        return;
    }
    let before = Schemas { types: &released.folder.types };
    for group in &released.folder.groups {
        for (kind, name, entry) in public(group) {
            let id = format!("{}.{name}", group.prefix);
            let found = offered.iter().find(|action| action.id == id && action.kind == kind);
            let Some(found) = found else {
                findings.push(Finding::refuses(
                    "command-removed",
                    format!(
                        "Version {} of the app had the {kind} {id}, which key bindings, scripts \
                         and clients name, and this one does not. Put it back, with `id = \
                         \"{name}\"` if its name in the code is another, or raise the major \
                         version.",
                        released.version
                    ),
                ));
                continue;
            };
            for change in changes((entry, before), (found.entry, schemas)) {
                findings.push(Finding::refuses(
                    "command-changed",
                    format!(
                        "{id} {change} than in version {} of the app, so what sends it stops \
                         working. Keep its arguments and give what is different to another \
                         command, or raise the major version.",
                        released.version
                    ),
                ));
            }
        }
    }
}

/// What of a group a client or a script could name.
fn public(group: &Group) -> impl Iterator<Item = (ActionKind, &str, &Entry)> {
    [
        (ActionKind::Command, &group.commands),
        (ActionKind::Query, &group.queries),
        (ActionKind::Prompt, &group.prompts),
    ]
    .into_iter()
    .flat_map(|(kind, entries)| entries.iter().map(move |(name, entry)| (kind, name, entry)))
    .filter(|(_, _, entry)| !entry.has("private"))
    .map(|(kind, name, entry)| (kind, name.as_str(), entry))
}

/// Whether `version` may take away what `released` had: its major version
/// is another, or its minor one while the major is 0, which Semantic
/// Versioning promises nothing for.
pub(super) fn breaking_allowed(released: &str, version: &str) -> bool {
    let parts = |version: &str| {
        let mut numbers = version.split(['.', '-', '+']).map(|part| part.parse::<u64>().ok());
        (numbers.next().flatten(), numbers.next().flatten())
    };
    let (before, now) = (parts(released), parts(version));
    before.0 != now.0 || before.0 == Some(0) && before.1 != now.1
}

/// Each way in which `now` takes less than `before`, as the middle of a
/// sentence: "has a smaller range" than before.
fn changes(before: (&Entry, Schemas<'_>), now: (&Entry, Schemas<'_>)) -> Vec<String> {
    let mut found = Vec::new();
    for arg in &before.0.args {
        match now.0.args.iter().find(|other| other.name == arg.name) {
            None => found.push(format!("takes fewer arguments, without `{}`,", arg.name)),
            Some(other) if !takes(&other.ty, now.1, &arg.ty, before.1, &mut BTreeSet::new()) => {
                found.push(format!("has another type for the argument `{}`", arg.name));
            }
            Some(_) => {}
        }
    }
    let had = |arg: &&Argument| before.0.args.iter().any(|other| other.name == arg.name);
    for arg in now.0.args.iter().filter(|arg| !had(arg) && !is_option(&arg.ty)) {
        found.push(format!("needs one more argument, `{}`,", arg.name));
    }
    let ends =
        |entry: &Entry| range(entry).and_then(|(low, high)| Some((low.as_f64()?, high.as_f64()?)));
    if let Some(now) = ends(now.0)
        && ends(before.0).is_none_or(|before| now.0 > before.0 || now.1 < before.1)
    {
        found.push("has a smaller range".to_owned());
    }
    found
}

fn is_option(ty: &Type) -> bool {
    matches!(ty, Type::Of(kind, _) if kind == "option")
}

/// Whether `now` takes every value that `before` did. Types go by what
/// they are made of, so a type may have another name. `met` holds the pairs
/// being compared, for a type that holds itself.
fn takes(
    now: &Type,
    here: Schemas<'_>,
    before: &Type,
    there: Schemas<'_>,
    met: &mut BTreeSet<(String, String)>,
) -> bool {
    match (now, before) {
        (Type::Named(a), Type::Named(b)) => match (here.types.get(a), there.types.get(b)) {
            (None, None) => a == b,
            (Some(now), Some(before)) => {
                !met.insert((a.clone(), b.clone())) || shape_takes(now, here, before, there, met)
            }
            _ => false,
        },
        (Type::Of(a, Some(x)), Type::Of(b, Some(y))) if a == b => takes(x, here, y, there, met),
        (Type::Of(kind, Some(inner)), other) if kind == "option" => {
            takes(inner, here, other, there, met)
        }
        (Type::Tuple(a), Type::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| takes(x, here, y, there, met))
        }
        _ => false,
    }
}

fn shape_takes(
    now: &Shape,
    here: Schemas<'_>,
    before: &Shape,
    there: Schemas<'_>,
    met: &mut BTreeSet<(String, String)>,
) -> bool {
    match (now, before) {
        (Shape::Newtype(a), Shape::Newtype(b)) => takes(a, here, b, there, met),
        (Shape::Fields(a), Shape::Fields(b)) => fields_take(a, here, b, there, met),
        (Shape::Variants(a), Shape::Variants(b)) => b.iter().all(|variant| {
            a.iter()
                .find(|other| other.name == variant.name)
                .is_some_and(|other| fields_take(&other.fields, here, &variant.fields, there, met))
        }),
        _ => false,
    }
}

fn fields_take(
    now: &[Argument],
    here: Schemas<'_>,
    before: &[Argument],
    there: Schemas<'_>,
    met: &mut BTreeSet<(String, String)>,
) -> bool {
    let kept = before.iter().all(|field| {
        now.iter()
            .find(|other| other.name == field.name)
            .is_some_and(|other| takes(&other.ty, here, &field.ty, there, met))
    });
    let had = |field: &&Argument| before.iter().any(|other| other.name == field.name);
    kept && now.iter().filter(|field| !had(field)).all(|field| is_option(&field.ty))
}
