// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The packages a `Cargo.lock` reaches from one of its packages.
//!
//! Cargo warns of each `[patch]` it is given and does not use, so an app is
//! given only the patched crates that its dependencies reach. The lock
//! says which those are. It does not tell a package's development
//! dependencies from the rest, so both count.

use std::collections::{BTreeMap, BTreeSet};

/// One package a lock names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Whether it comes from a registry, and not from a folder.
    pub from_registry: bool,
}

/// The packages `lock`, the text of a `Cargo.lock`, reaches from its
/// packages named `root`, those included.
///
/// # Errors
///
/// If the text is no lock, or names no package `root`.
pub fn reached(lock: &str, root: &str) -> Result<BTreeSet<Package>, String> {
    let mut by_name: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for entry in entries(lock)? {
        by_name.entry(entry.package.name.clone()).or_default().push(entry);
    }
    let mut pending: Vec<(&str, Option<&str>)> = vec![(root, None)];
    let mut found = BTreeSet::new();
    while let Some((name, version)) = pending.pop() {
        let Some(entries) = by_name.get(name) else {
            return Err(format!("it names no package `{name}`"));
        };
        for Entry { package, needs } in entries {
            if version.is_some_and(|wanted| wanted != package.version)
                || !found.insert(package.clone())
            {
                continue;
            }
            // A dependency is its name, with the version where the name
            // alone is not enough, and then the source where both are not.
            for need in needs {
                let mut words = need.split(' ');
                pending.push((words.next().unwrap_or_default(), words.next()));
            }
        }
    }
    Ok(found)
}

/// Every package `lock`, the text of a `Cargo.lock`, names.
///
/// # Errors
///
/// If the text is no lock.
pub fn all(lock: &str) -> Result<BTreeSet<Package>, String> {
    Ok(entries(lock)?.into_iter().map(|entry| entry.package).collect())
}

/// A package in a lock, and what it needs, as the lock writes it.
struct Entry {
    package: Package,
    needs: Vec<String>,
}

fn entries(lock: &str) -> Result<Vec<Entry>, String> {
    let table: toml::Table = lock.parse().map_err(|why| format!("it is no lock: {why}"))?;
    let entries = table.get("package").and_then(toml::Value::as_array).into_iter().flatten();
    entries
        .map(|entry| {
            let text = |key: &str| entry.get(key).and_then(toml::Value::as_str);
            let (Some(name), Some(version)) = (text("name"), text("version")) else {
                return Err("it has a package without a name or a version".to_owned());
            };
            let from_registry =
                text("source").is_some_and(|source| source.starts_with("registry+"));
            let needs = entry.get("dependencies").and_then(toml::Value::as_array);
            let needs = needs.into_iter().flatten().filter_map(toml::Value::as_str);
            Ok(Entry {
                package: Package { name: name.into(), version: version.into(), from_registry },
                needs: needs.map(str::to_owned).collect(),
            })
        })
        .collect()
}

/// `lock`, the text of a `Cargo.lock`, without the packages `names` names.
/// Cargo resolves again what a lock does not hold.
///
/// # Errors
///
/// If the text is no lock.
pub fn without(lock: &str, names: &BTreeSet<String>) -> Result<String, String> {
    let mut table: toml::Table = lock.parse().map_err(|why| format!("it is no lock: {why}"))?;
    if let Some(packages) = table.get_mut("package").and_then(toml::Value::as_array_mut) {
        packages.retain(|package| {
            let name = package.get("name").and_then(toml::Value::as_str);
            !name.is_some_and(|name| names.contains(name))
        });
    }
    Ok(table.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"
version = 4

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["ui"]

[[package]]
name = "ui"
version = "1.0.0"
dependencies = [
 "paint",
 "random 0.3.4",
]

[[package]]
name = "paint"
version = "0.5.0"

[[package]]
name = "random"
version = "0.2.1"
source = "registry+https://example.org/index"

[[package]]
name = "random"
version = "0.3.4"
source = "registry+https://example.org/index"
dependencies = ["app"]

[[package]]
name = "server"
version = "0.7.0"
dependencies = ["paint"]
"#;

    fn said(root: &str) -> Vec<(String, String, bool)> {
        let found = reached(LOCK, root).unwrap();
        found.into_iter().map(|p| (p.name, p.version, p.from_registry)).collect()
    }

    #[test]
    fn a_walk_takes_what_the_root_needs_and_the_version_it_names() {
        let owned = |name: &str, version: &str, registry| (name.into(), version.into(), registry);
        assert_eq!(
            said("ui"),
            [
                owned("app", "0.1.0", false),
                owned("paint", "0.5.0", false),
                owned("random", "0.3.4", true),
                owned("ui", "1.0.0", false),
            ]
        );
        assert_eq!(said("paint"), [owned("paint", "0.5.0", false)]);
        assert_eq!(all(LOCK).unwrap().len(), 6);
    }

    #[test]
    fn a_lock_without_a_crate_holds_the_others_as_they_were() {
        let names = BTreeSet::from(["random".to_string()]);
        let less = without(LOCK, &names).unwrap();
        assert!(!less.contains("name = \"random\""), "{less}");
        assert!(less.contains("version = 4"), "{less}");
        assert_eq!(reached(&less, "server").unwrap(), reached(LOCK, "server").unwrap());
        assert!(without("[[package", &names).is_err());
    }

    #[test]
    fn a_root_the_lock_does_not_name_and_a_file_that_is_no_lock_are_refused() {
        assert!(reached(LOCK, "none").unwrap_err().contains("`none`"));
        assert!(reached("[[package", "ui").is_err() && all("[[package").is_err());
        assert!(reached("[[package]]\nname = \"a\"\n", "a").is_err());
    }
}
