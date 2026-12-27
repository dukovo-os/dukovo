// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `snap set`, which changes how many snapshots are kept: `hourly`, `daily`
//! and `weekly` of snap.toml(5), written with [`settings_edit`] so that the
//! comments and the order of the file stay. The service reads the file at
//! its next round.

use std::fs;
use std::path::Path;

use file_versions::{Rule, SETTINGS, Settings};
use toml_edit::DocumentMut;

use super::keep::MOST;
use crate::args::{Arg, Args};
use crate::settings_edit::{self, Changed};
use crate::util::{self, Fail, fail, usage};

/// A count of a rule.
type Count = fn(&mut Rule) -> &mut usize;

/// The counts by their names in snap.toml, which are also the options'.
const COUNTS: [(&str, Count); 3] = [
    ("hourly", |rule| &mut rule.hourly),
    ("daily", |rule| &mut rule.daily),
    ("weekly", |rule| &mut rule.weekly),
];

/// The rule that the options of `args` make of `now`.
fn wanted(args: &mut Args, now: Rule) -> Result<Rule, Fail> {
    let (mut after, mut most) = (now, MOST);
    let mut given = false;
    while let Some(arg) = args.next()? {
        let count = match &arg {
            Arg::Long(long) => COUNTS.iter().find(|(name, _)| *name == long),
            _ => None,
        };
        let Some((name, of)) = count else { return Err(args.unknown(&arg)) };
        let (number, most) = (args.number::<usize>()?, *of(&mut most));
        if number > most {
            return Err(usage(format!("--{name} takes 0 to {most}, not {number}")));
        }
        *of(&mut after) = number;
        given = true;
    }
    if !given {
        return Err(usage("snap set needs what to change: --hourly, --daily or --weekly".into()));
    }
    Ok(after)
}

/// Each count that `after` has other than `now`, by its name.
fn changes(mut now: Rule, mut after: Rule) -> Vec<(&'static str, usize)> {
    COUNTS
        .iter()
        .filter_map(|(name, of)| {
            let count = *of(&mut after);
            (*of(&mut now) != count).then_some((*name, count))
        })
        .collect()
}

/// Writes `changes` into `document`.
fn edit(document: &mut DocumentMut, changes: &[(&'static str, usize)]) -> Result<(), String> {
    for &(name, count) in changes {
        let count = i64::try_from(count).unwrap_or(i64::MAX);
        settings_edit::set_integer(document.as_table_mut(), name, count);
    }
    // What is written is what the service reads, or nothing is written.
    Settings::parse(&document.to_string()).map(|_| ())
}

/// `snap set`: changes the counts given.
pub(super) fn main(args: &mut Args) -> Result<i32, Fail> {
    let now = super::settings()?.rule;
    let changes = changes(now, wanted(args, now)?);
    if changes.is_empty() {
        println!("snap: nothing to change");
        return Ok(0);
    }
    let path = Path::new(SETTINGS);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|why| util::failed(&folder.display(), why))?;
    }
    settings_edit::change(path, 0o644, |document| edit(document, &changes)).map_err(
        |why| match why {
            Changed::Edit { error, .. } => fail(error),
            other => fail(other.to_string()),
        },
    )?;
    for (name, count) in changes {
        println!("snap: settings changed: {name} = {count}");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Rule = Rule { hourly: 24, daily: 7, weekly: 4 };

    fn asked(words: &[&str]) -> Result<Rule, String> {
        let mut args = Args::new("snap", words.iter().map(Into::into).collect());
        wanted(&mut args, NOW).map_err(|fail| fail.message)
    }

    #[test]
    fn each_count_is_set_by_its_name_and_the_others_stay() {
        assert_eq!(asked(&["--hourly", "48"]), Ok(Rule { hourly: 48, ..NOW }));
        let both = asked(&["--hourly=0", "--weekly", "8"]).unwrap();
        assert_eq!(both, Rule { hourly: 0, daily: 7, weekly: 8 });
        assert_eq!(changes(NOW, both), [("hourly", 0), ("weekly", 8)]);
        assert!(changes(NOW, NOW).is_empty());
    }

    #[test]
    fn nothing_and_too_many_are_refused() {
        assert_eq!(
            asked(&[]).unwrap_err(),
            "snap set needs what to change: --hourly, --daily or --weekly"
        );
        assert_eq!(asked(&["--hourly", "169"]).unwrap_err(), "--hourly takes 0 to 168, not 169");
        assert!(asked(&["--hourly", "-1"]).is_err() && asked(&["--monthly", "1"]).is_err());
        assert!(asked(&["/users"]).is_err());
    }

    #[test]
    fn the_file_keeps_its_comments_and_one_without_hourly_gets_it() {
        let old = "# Mine.\nplaces = [\"/users\"]\ndaily = 7 # a week\nweekly = 4\n";
        let new =
            settings_edit::edited(old, |document| edit(document, &[("hourly", 48), ("daily", 9)]));
        let new = new.ok().flatten().unwrap();
        assert!(new.starts_with("# Mine.\nplaces = [\"/users\"]\ndaily = 9 # a week\n"), "{new}");
        let set = Settings::parse(&new).unwrap();
        assert_eq!(set.rule, Rule { hourly: 48, daily: 9, weekly: 4 });
    }
}
