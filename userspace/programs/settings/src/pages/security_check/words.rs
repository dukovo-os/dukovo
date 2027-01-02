// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the page says of a point: its name and why it matters by what was
//! looked at, and by the ID of a warning what is wrong and what to do.
//!
//! dukovo-check(8) says what it found in words of its own, which stand beside
//! these as they are. A point that a later version of it looks at has only
//! those.

use dukui::prelude::*;

use crate::checked::Point;

/// What is looked at: where dukovo-check has it, what it is called here, and
/// why it matters.
struct Looked {
    area: &'static str,
    check: &'static str,
    name: fn() -> Text,
    why: fn() -> Text,
}

/// Everything that dukovo-check(8) looks at.
const LOOKED: &[Looked] = &[
    Looked {
        area: "network",
        check: "reachable",
        name: || t!("point-reachable"),
        why: || t!("point-reachable-why"),
    },
    Looked {
        area: "network",
        check: "firewall rules",
        name: || t!("point-rules"),
        why: || t!("point-rules-why"),
    },
    Looked {
        area: "network",
        check: "firewall on",
        name: || t!("point-firewall"),
        why: || t!("point-firewall-why"),
    },
    Looked {
        area: "ssh",
        check: "passwords",
        name: || t!("point-ssh-passwords"),
        why: || t!("point-ssh-passwords-why"),
    },
    Looked {
        area: "ssh",
        check: "who may sign in",
        name: || t!("point-ssh-who"),
        why: || t!("point-ssh-who-why"),
    },
    Looked {
        area: "ssh",
        check: "blocking",
        name: || t!("point-blocking"),
        why: || t!("point-blocking-why"),
    },
    Looked {
        area: "accounts",
        check: "empty passwords",
        name: || t!("point-passwords"),
        why: || t!("point-passwords-why"),
    },
    Looked {
        area: "accounts",
        check: "administrators",
        name: || t!("point-administrators"),
        why: || t!("point-administrators-why"),
    },
    Looked {
        area: "updates",
        check: "waiting",
        name: || t!("point-updates"),
        why: || t!("point-updates-why"),
    },
    Looked {
        area: "updates",
        check: "last check",
        name: || t!("point-update-check"),
        why: || t!("point-update-check-why"),
    },
    Looked {
        area: "time",
        check: "clock",
        name: || t!("point-clock"),
        why: || t!("point-clock-why"),
    },
    Looked {
        area: "services",
        check: "failed",
        name: || t!("point-services"),
        why: || t!("point-services-why"),
    },
    Looked {
        area: "health",
        check: "early warnings",
        name: || t!("point-warnings"),
        why: || t!("point-warnings-why"),
    },
    Looked {
        area: "health",
        check: "hardware",
        name: || t!("point-hardware"),
        why: || t!("point-hardware-why"),
    },
    Looked {
        area: "health",
        check: "processor flaws",
        name: || t!("point-processor"),
        why: || t!("point-processor-why"),
    },
    Looked {
        area: "alerts",
        check: "reach",
        name: || t!("point-alerts"),
        why: || t!("point-alerts-why"),
    },
    Looked {
        area: "backups",
        check: "snapshots",
        name: || t!("point-snapshots"),
        why: || t!("point-snapshots-why"),
    },
];

fn looked(point: &Point) -> Option<&'static Looked> {
    LOOKED.iter().find(|its| its.area == point.area && its.check == point.check)
}

/// What was looked at, whatever was found.
pub(super) fn name(point: &Point) -> Text {
    looked(point).map_or_else(|| Text::data(&point.check), |its| (its.name)())
}

/// Why it matters.
pub(super) fn why(point: &Point) -> Option<Text> {
    looked(point).map(|its| (its.why)())
}

/// What the warning with this ID says is wrong, and what there is to do.
pub(super) fn warning(id: &str) -> Option<(Text, Text)> {
    Some(match id {
        "SEC-101" => (t!("sec-101"), t!("sec-101-do")),
        "SEC-102" => (t!("sec-102"), t!("sec-102-do")),
        "SEC-110" => (t!("sec-110"), t!("sec-110-do")),
        "SEC-111" => (t!("sec-111"), t!("sec-111-do")),
        "SEC-112" => (t!("sec-112"), t!("sec-112-do")),
        "SEC-120" => (t!("sec-120"), t!("sec-120-do")),
        "SEC-121" => (t!("sec-121"), t!("sec-121-do")),
        "SEC-130" => (t!("sec-130"), t!("sec-130-do")),
        "SEC-131" => (t!("sec-131"), t!("sec-131-do")),
        "SEC-140" => (t!("sec-140"), t!("sec-140-do")),
        "SEC-150" => (t!("sec-150"), t!("sec-150-do")),
        "SEC-160" => (t!("sec-160"), t!("sec-160-do")),
        "SEC-170" => (t!("sec-170"), t!("sec-170-do")),
        "SEC-180" => (t!("sec-180"), t!("sec-180-do")),
        _ => return None,
    })
}

/// What is wrong with a point that is not in order, or what it is called if
/// only the check has words for it.
pub(super) fn wrong(point: &Point) -> Text {
    let known = point.id.as_deref().and_then(warning);
    known.map_or_else(|| name(point), |(wrong, _)| wrong)
}

/// What stands under that: why it matters, after the words of the check if
/// there are no others.
pub(super) fn captions(point: &Point) -> impl Iterator<Item = Text> {
    let is_known = point.id.as_deref().and_then(warning).is_some();
    let found = (!is_known).then(|| Text::data(&point.detail));
    found.into_iter().chain(why(point))
}

/// How many parts of the computer are named that are in order.
const NAMED_MOST: usize = 3;

/// What the first parts of the computer are called whose every point is in
/// order, for a sentence that names some of them.
pub(super) fn in_order(points: &[Point], is_in_order: impl Fn(&Point) -> bool) -> Vec<Text> {
    let areas = [
        ("network", t!("points-of-network")),
        ("updates", t!("points-of-updates")),
        ("accounts", t!("points-of-accounts")),
        ("time", t!("points-of-time")),
        ("services", t!("points-of-services")),
        ("backups", t!("points-of-backups")),
    ];
    let holds = |area: &str| {
        let mut of = points.iter().filter(|point| point.area == area).peekable();
        of.peek().is_some() && of.all(&is_in_order)
    };
    let in_order = areas.into_iter().filter(|(area, _)| holds(area));
    in_order.map(|(_, words)| words).take(NAMED_MOST).collect()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    /// The repository's folder.
    fn repository() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."))
    }

    #[test]
    fn every_warning_of_the_check_has_its_words_here() {
        let errors = fs::read_dir(repository().join("docs/errors")).unwrap();
        let names = errors.map(|file| file.unwrap().file_name().into_string().unwrap());
        let ids: Vec<String> = names
            .filter(|name| name.starts_with("SEC-1"))
            .map(|name| name.trim_end_matches(".md").to_owned())
            .collect();
        assert!(ids.len() >= 14, "{ids:?}");
        for id in ids {
            assert!(warning(&id).is_some(), "{id} has no words in Settings");
        }
    }

    #[test]
    fn everything_that_the_check_looks_at_has_its_name_and_why_here() {
        let file = repository().join("userspace/programs/systools/src/check.rs");
        let source = fs::read_to_string(file).unwrap();
        let mut looks = 0;
        for line in source.lines().filter(|line| line.trim().starts_with("Check { area: Area::")) {
            let area = line.split("Area::").nth(1).unwrap().split(',').next().unwrap();
            let check = line.split('"').nth(1).unwrap();
            let its = |one: &&Looked| one.area == area.to_lowercase() && one.check == check;
            assert!(LOOKED.iter().find(its).is_some(), "{area}: {check}");
            looks += 1;
        }
        assert_eq!(looks, LOOKED.len());
    }
}
