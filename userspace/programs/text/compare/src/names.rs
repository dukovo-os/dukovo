// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What no comparison of lines can see: a merge without an open place in
//! which one side uses a name that the other took away, or in which both added
//! the same name.
//!
//! The names come from a grammar, which another process reads. The findings
//! are precise before they are complete: where a name could be another one of
//! the same spelling, nothing is said.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::merge::Side;

/// The names in one file of one version, each as it is written where it is
/// used: `near` for `List::near`. What stands in comments and strings is no
/// name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// The names it defines, in the file's order. Names that hold in a part of
    /// the file alone, such as arguments, belong here too: a name that is
    /// defined anywhere is never said to be gone.
    pub defined: Vec<Defined>,
    /// The names it uses, each with its bytes. What could be a use or not is
    /// one: a name that its own side still uses is not said to be gone either.
    pub used: Vec<(String, Range<usize>)>,
}

/// A place that gives something its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defined {
    /// The name.
    pub name: String,
    /// What it belongs to, as the type of a method and the section of a key;
    /// empty for the file itself. Two of the same name in it are one too many.
    /// `None` where there may be several, as of an argument.
    pub within: Option<String>,
    /// Its bytes.
    pub at: Range<usize>,
}

/// Something in the result that the person should look at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// A name is used that one side renamed or removed, by the other side and
    /// where it was not used before.
    Gone {
        /// The name.
        name: String,
        /// What it is called now, if it was renamed.
        renamed: Option<String>,
        /// The side that took it away.
        by: Side,
        /// The number of the file of the result that uses it.
        file: usize,
        /// Where that file uses it.
        uses: Vec<Range<usize>>,
    },
    /// Both sides added a name to the same file.
    DefinedTwice {
        /// The name.
        name: String,
        /// The number of the file of the result.
        file: usize,
        /// The two definitions there.
        at: [Range<usize>; 2],
    },
}

/// Looks through the names of a merge's result for those the two sides do not
/// agree on, by file and then by name.
///
/// File `n` of each of the four is the same file. A version that does not have
/// it has one without names there.
#[must_use]
pub fn names_after(
    base: &[Names],
    one: &[Names],
    other: &[Names],
    result: &[Names],
) -> Vec<Finding> {
    let [base, one, other, result] = [base, one, other, result].map(Version::of);
    let mut findings = Vec::new();
    for (file, names) in result.files.iter().enumerate() {
        for (name, uses) in by_name(&names.used) {
            let sides = [(Side::One, &one, &other), (Side::Other, &other, &one)];
            let gone = sides.into_iter().find(|(_, took, uses)| {
                // A name that holds in a part of the file alone, as of an
                // argument, goes with that part: a use elsewhere means another.
                base.defines_once(name)
                    // Else the side means another one by it, as from a library.
                    && uses.defines(name)
                    && !took.defines(name)
                    && !result.defines(name)
                    // A name that its own side still uses is another one too.
                    && !took.uses(name)
                    && uses.uses_in(file, name) > base.uses_in(file, name)
            });
            if let Some((by, took, _)) = gone {
                let renamed = renamed(&base, took, name);
                findings.push(Finding::Gone { name: name.into(), renamed, by, file, uses });
            }
        }
        let mut places: BTreeMap<Full<'_>, Vec<Range<usize>>> = BTreeMap::new();
        for defined in &names.defined {
            if let Some(full) = full(defined) {
                places.entry(full).or_default().push(defined.at.clone());
            }
        }
        for (full, definitions) in places {
            let times = |version: &Version<'_>| version.times_defined(file, full);
            if let ([first, second], 0, 1, 1) =
                (&definitions[..], times(&base), times(&one), times(&other))
            {
                let at = [first.clone(), second.clone()];
                findings.push(Finding::DefinedTwice { name: full.0.into(), file, at });
            }
        }
    }
    findings
}

/// A name and what it belongs to.
type Full<'a> = (&'a str, &'a str);

/// None for a name that there may be several of.
fn full(defined: &Defined) -> Option<Full<'_>> {
    Some((&defined.name, defined.within.as_deref()?))
}

fn by_name(names: &[(String, Range<usize>)]) -> BTreeMap<&str, Vec<Range<usize>>> {
    let mut places: BTreeMap<&str, Vec<Range<usize>>> = BTreeMap::new();
    for (name, place) in names {
        places.entry(name).or_default().push(place.clone());
    }
    places
}

/// How often each file of a version defines and uses each name.
struct Version<'a> {
    files: &'a [Names],
    defined: BTreeMap<&'a str, BTreeMap<usize, usize>>,
    used: BTreeMap<&'a str, BTreeMap<usize, usize>>,
    /// Those of which there may be one.
    full: BTreeMap<(usize, Full<'a>), usize>,
    /// The same names, in whatever file and of whatever they are.
    once: BTreeSet<&'a str>,
}

impl<'a> Version<'a> {
    fn of(files: &'a [Names]) -> Self {
        let [mut defined, mut used] = [(); 2].map(|()| BTreeMap::new());
        let mut full_names = BTreeMap::new();
        let mut once = BTreeSet::new();
        let count = |counts: &mut BTreeMap<&'a str, BTreeMap<usize, usize>>, name, file| {
            *counts.entry(name).or_default().entry(file).or_insert(0) += 1;
        };
        for (file, names) in files.iter().enumerate() {
            for name in &names.defined {
                count(&mut defined, &name.name, file);
                if let Some(full) = full(name) {
                    *full_names.entry((file, full)).or_insert(0) += 1;
                    once.insert(full.0);
                }
            }
            for (name, _) in &names.used {
                count(&mut used, name, file);
            }
        }
        Self { files, defined, used, full: full_names, once }
    }

    fn defines(&self, name: &str) -> bool {
        self.defined.contains_key(name)
    }

    /// Whether a name is one of which there may be one, in what it belongs to.
    fn defines_once(&self, name: &str) -> bool {
        self.once.contains(name)
    }

    fn uses(&self, name: &str) -> bool {
        self.used.contains_key(name)
    }

    fn times_defined(&self, file: usize, full: Full<'_>) -> usize {
        self.full.get(&(file, full)).copied().unwrap_or(0)
    }

    fn uses_in(&self, file: usize, name: &str) -> usize {
        self.used.get(name).and_then(|files| files.get(&file)).copied().unwrap_or(0)
    }
}

/// What a side calls `name` now: the one name it put between the same two
/// names in the file, where `name` alone stood before, if it is used in every
/// file that used `name`. Else the side removed one and added another.
fn renamed<'a>(base: &Version<'a>, side: &Version<'a>, name: &str) -> Option<String> {
    let files = base.defined.get(name)?;
    let (&file, &times) = files.first_key_value()?;
    if files.len() > 1 || times > 1 {
        return None;
    }
    // Arguments have the same few names all over a file, and say nothing of
    // the place.
    let names = |version: &Version<'a>| -> Option<Vec<Full<'a>>> {
        Some(version.files.get(file)?.defined.iter().filter_map(full).collect())
    };
    let (before, after) = (names(base)?, names(side)?);
    let at = before.iter().position(|(other, _)| *other == name)?;
    let is_new = |(name, _): &&Full<'a>| !base.defines(name);
    let above = at.checked_sub(1).map(|above| before[above]);
    let start = match above {
        Some(above) => after.iter().position(|name| *name == above)? + 1,
        None => 0,
    };
    let between: Vec<&Full<'a>> = after[start..].iter().take_while(is_new).collect();
    // Of the name below its name alone counts: it may belong to what is renamed.
    let below = after.get(start + between.len()).map(|(below, _)| below);
    let is_used_for_it = |now: &str| {
        let files = base.used.get(name).into_iter().flat_map(BTreeMap::keys);
        files.into_iter().all(|file| side.uses_in(*file, now) > 0)
    };
    match between[..] {
        [(now, within)]
            if below == before.get(at + 1).map(|(below, _)| below) && *within == before[at].1 =>
        {
            is_used_for_it(now).then(|| (*now).to_string())
        }
        _ => None,
    }
}
