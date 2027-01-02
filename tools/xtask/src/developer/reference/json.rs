// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What rustdoc says of the SDK's crates, in its JSON: the public items
//! with their doc comments, where each is written, and what each doc
//! comment links to. The format changes with the toolchain, which the tree
//! pins, so only the parts the reference needs are read here.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::{Context, Ctx, Error, Result, process, userspace};

/// The format this reads, which `rustdoc` of the pinned toolchain writes.
const FORMAT: u64 = 61;

/// The crate an app uses, and those whose items it gives out as its own.
pub const CRATES: [&str; 9] = [
    "dukui",
    "consent",
    "dukui-actions-protocol",
    "dukui-macros",
    "dukui-platform",
    "dukui-render",
    "dukui-text",
    "dukui-tokens",
    "file-work",
];

/// One crate's items.
#[derive(Deserialize)]
pub struct Crate {
    format_version: u64,
    root: u32,
    index: HashMap<u32, Item>,
    paths: HashMap<u32, Place>,
}

/// Where an item that a crate knows is, by its whole path.
#[derive(Deserialize)]
struct Place {
    path: Vec<String>,
}

#[derive(Deserialize)]
pub struct Item {
    pub name: Option<String>,
    pub span: Option<Span>,
    pub visibility: Value,
    pub docs: Option<String>,
    /// The items its doc comment links to, by the words of the link.
    pub links: BTreeMap<String, u32>,
    /// Its kind and what that kind has.
    inner: BTreeMap<String, Value>,
}

/// Where an item is written: lines and columns count from 1.
#[derive(Deserialize)]
pub struct Span {
    pub filename: String,
    pub begin: (usize, usize),
    pub end: (usize, usize),
}

impl Item {
    pub fn kind(&self) -> &str {
        self.inner.keys().next().map_or("", String::as_str)
    }

    /// What its kind has.
    pub fn inner(&self) -> &Value {
        self.inner.values().next().unwrap_or(&Value::Null)
    }

    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or_default()
    }

    pub fn is_public(&self) -> bool {
        self.visibility == "public"
    }
}

/// The IDs in a list of the JSON.
pub fn ids(list: &Value) -> impl Iterator<Item = u32> {
    list.as_array().into_iter().flatten().filter_map(|id| u32::try_from(id.as_u64()?).ok())
}

/// An item, by the crate it is in and its ID there.
pub type Id = (usize, u32);

/// Every crate of [`CRATES`], in that order.
pub struct Crates(Vec<Crate>);

impl Crates {
    /// Has rustdoc describe the crates, and reads what it says.
    ///
    /// # Errors
    ///
    /// If the crates do not build, or rustdoc writes another format.
    pub fn read(ctx: &Ctx) -> Result<Crates> {
        let mut cmd = userspace::host_cargo_of(ctx, "doc", &CRATES)?;
        // In the variable that the ports' Cargo adds its own flags to: on
        // Dukovo it is the one that builds this.
        let flags = ["-Zunstable-options", "--output-format=json", "--cap-lints=allow"];
        cmd.args(["--no-deps", "--features", "dukui/testing"])
            .env("CARGO_ENCODED_RUSTDOCFLAGS", flags.join("\x1f"));
        process::run(ctx, &mut cmd)?;
        let folder = ctx.target.join("programs-host/doc");
        let read =
            |name: &&str| Crate::read(&folder.join(format!("{}.json", name.replace('-', "_"))));
        CRATES.iter().map(read).collect::<Result<_>>().map(Crates)
    }

    pub fn item(&self, (krate, id): Id) -> Option<&Item> {
        self.0[krate].index.get(&id)
    }

    /// The top module of the crate an app uses.
    pub fn root(&self) -> Id {
        (0, self.0[0].root)
    }

    /// The same item where it is written, when `id` names one that its
    /// crate only knows of.
    pub fn resolve(&self, (krate, id): Id) -> Option<Id> {
        if self.0[krate].index.contains_key(&id) {
            return Some((krate, id));
        }
        let path = &self.0[krate].paths.get(&id)?.path;
        let home = CRATES.iter().position(|name| name.replace('-', "_") == path[0])?;
        let home_index = &self.0[home].index;
        let found = self.0[home]
            .paths
            .iter()
            .find(|(id, place)| place.path == *path && home_index.contains_key(id))
            .map(|(id, _)| *id);
        // A derive has one ID among the paths and another as an item.
        let derive = || {
            let is_it =
                |item: &Item| item.kind() == "proc_macro" && path.last() == item.name.as_ref();
            home_index.iter().find(|(_, item)| is_it(item)).map(|(id, _)| *id)
        };
        Some((home, found.or_else(derive)?))
    }
}

impl Crate {
    fn read(path: &Path) -> Result<Crate> {
        let text = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
        let krate: Crate = serde_json::from_slice(&text)
            .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
        if krate.format_version != FORMAT {
            return Err(Error::new(format!(
                "rustdoc writes format {} and the reference reads {FORMAT}; look at what changed \
                 in rustdoc-json-types and at developer/reference/json.rs",
                krate.format_version
            )));
        }
        Ok(krate)
    }
}
