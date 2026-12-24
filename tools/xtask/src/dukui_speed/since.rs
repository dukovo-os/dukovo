// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob bench --dukui --since TAG`: how each budget moved since the release
//! `TAG`, with the reasons given for raising them, and how the lab's numbers
//! did ([`kept`]). It reads the budgets file as git has it at the tag and in
//! each commit since, and as the tree has it, and boots nothing.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::process::Command;

use super::budgets::{Budgets, PATH};
use super::said::Unit;
use super::{kept, verdict};
use crate::{Context, Ctx, Result, process};

/// Prints what moved since `tag`, which also goes to `summary`.
///
/// # Errors
///
/// If git does not know `tag`, it or the tree has no budgets file, or a
/// version of a file cannot be read.
pub fn command(ctx: &Ctx, tag: &str, summary: Option<&str>) -> Result<()> {
    let git = |args: &[&str]| -> Result<String> {
        let mut git = Command::new("git");
        git.current_dir(&ctx.root).args(args);
        Ok(String::from_utf8_lossy(&process::output(ctx, &mut git)?.stdout).into_owned())
    };
    let at = |commit: &str| -> Result<Budgets> {
        let text = git(&["show", &format!("{commit}:{PATH}")])?;
        Budgets::parse(&text).map_err(|why| crate::Error::new(format!("at {commit}: {why}")))
    };
    let then = at(tag).map_err(|why| {
        why.hint(format!("{tag} is to be a release that has {PATH}, fetched into this clone"))
    })?;
    let range = format!("{tag}..HEAD");
    let commits = git(&["log", "--reverse", "--format=%H", &range, "--", PATH])?;
    let mut later = commits.lines().map(at).collect::<Result<Vec<_>>>()?;
    let path = ctx.root.join(PATH);
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    later.push(Budgets::parse(&text).map_err(crate::Error::new)?);
    let mut report = report(tag, &then, &later);
    let folder = format!("{}/", kept::FOLDER);
    let listed = git(&["ls-tree", "--name-only", tag, &folder])?;
    let names = listed.lines().filter_map(|path| path.strip_prefix(&folder).map(String::from));
    let before = kept::files(names, |name| git(&["show", &format!("{tag}:{folder}{name}")]))?;
    report.push_str(&kept::moved(tag, &before, &kept::in_tree(ctx)?));
    if let Some(summary) = summary {
        crate::bench::append(summary, &report)?;
    }
    println!("{report}");
    Ok(())
}

/// The report, in Markdown. `later` holds the file as it was after each
/// change to it since `tag`, the tree's last.
fn report(tag: &str, then: &Budgets, later: &[Budgets]) -> String {
    let mut out = format!("## How DukUI's budgets moved since {tag}\n\n");
    let Some(now) = later.last() else { return out };
    if then.qemu != now.qemu {
        let _ = writeln!(
            out,
            "The counts of {tag} were made by QEMU {}, the tree's by QEMU {}: they compare only \
             roughly.\n",
            then.qemu, now.qemu
        );
    }
    let _ = writeln!(out, "| Row | Number | {tag} | Now | Change |");
    let _ = writeln!(out, "| --- | --- | ---: | ---: | ---: |");
    let count = |count: Option<&u64>| count.map_or_else(|| "-".into(), u64::to_string);
    for (name, row) in &now.rows {
        let Some(before) = then.rows.get(name) else { continue };
        let numbers: BTreeSet<&String> = before.counted.keys().chain(row.counted.keys()).collect();
        for number in numbers {
            let (old, new) = (before.counted.get(number), row.counted.get(number));
            // The file has no units, and only wake-ups are few enough that
            // a share of them says nothing.
            let unit = if number == "wakes" { Unit::Times } else { Unit::Nanoseconds };
            let change = old
                .zip(new)
                .map_or_else(String::new, |(&old, &new)| verdict::change(new, old, unit));
            let _ =
                writeln!(out, "| {name} | {number} | {} | {} | {change} |", count(old), count(new));
        }
    }
    let only = |of: &Budgets, not: &Budgets| {
        let names = of.rows.keys().filter(|name| !not.rows.contains_key(*name));
        names.cloned().collect::<Vec<_>>().join(", ")
    };
    for (what, names) in [("came", only(now, then)), ("went", only(then, now))] {
        if !names.is_empty() {
            let _ = writeln!(out, "\nRows that {what}: {names}.");
        }
    }
    let reasons = reasons(then, later);
    if !reasons.is_empty() {
        let _ = writeln!(out, "\nWhy budgets were raised:\n");
        for (row, why) in reasons {
            let _ = writeln!(out, "- {row}: {why}");
        }
    }
    out
}

/// Each reason a row of the tree's file was given since `then`, the oldest
/// first. A row keeps its last reason when its counts are written again, so
/// one that stands as before is not given again.
fn reasons<'a>(then: &Budgets, later: &'a [Budgets]) -> Vec<(&'a str, &'a str)> {
    let Some(now) = later.last() else { return Vec::new() };
    let mut reasons = Vec::new();
    for name in now.rows.keys() {
        let mut last = then.rows.get(name).and_then(|row| row.why.as_deref());
        for version in later {
            let why = version.rows.get(name).and_then(|row| row.why.as_deref());
            if why.is_some() && why != last {
                last = why;
                reasons.extend(why.map(|why| (name.as_str(), why)));
            }
        }
    }
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budgets(rows: &str) -> Budgets {
        Budgets::parse(&format!("qemu = \"8.2.2\"\n{rows}")).unwrap()
    }

    const THEN: &str = "\
[rows.typing]
why = \"an old reason\"
[rows.typing.counted]
window = 1_000_000
[rows.idle.counted]
wakes = 1
[rows.gone.counted]
window = 5
";

    const NOW: &str = "\
[rows.typing]
why = \"a spell checker\"
[rows.typing.counted]
window = 1_100_000
[rows.idle.counted]
wakes = 0
[rows.hover.counted]
window = 7
";

    #[test]
    fn two_files_say_what_moved_what_came_what_went_and_why() {
        let report = report("v1.0.0", &budgets(THEN), &[budgets(NOW)]);
        for line in [
            "| Row | Number | v1.0.0 | Now | Change |\n",
            "| idle | wakes | 1 | 0 | -1 |\n",
            "| typing | window | 1000000 | 1100000 | +10.0% |\n",
            "\nRows that came: hover.\n",
            "\nRows that went: gone.\n",
            "\n- typing: a spell checker\n",
        ] {
            assert!(report.contains(line), "{line:?} in {report}");
        }
        assert!(!report.contains("an old reason") && !report.contains("QEMU"), "{report}");
    }

    #[test]
    fn each_reason_between_is_given_once() {
        let first = NOW.replace("a spell checker", "a ruler");
        let later = [budgets(&first), budgets(&first), budgets(NOW)];
        assert_eq!(
            reasons(&budgets(THEN), &later),
            [("typing", "a ruler"), ("typing", "a spell checker")]
        );
        assert_eq!(reasons(&budgets(NOW), &[budgets(NOW)]), []);
    }
}
