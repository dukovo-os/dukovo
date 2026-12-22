// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! containers(1)'s images (ADR 1156): `images`, `image flaws`, `image
//! remove`, `image prune`, `pull`, `search`, `trust` and `usage`, from
//! Podman's `images`, `image`, `pull`, `search`, `system df` and `volume`
//! commands. `image flaws` is hull's (`hull image flaws`).

use std::collections::BTreeMap;
use std::process::{Child, Command, Stdio};

use serde::{Deserialize, Serialize};

use super::output::{self, Change, nullable, podman_rows};
use super::podman::{Podman, Store};
use crate::hull::assemble::HULL;
use crate::util::{self, Fail, fail};

/// hull's exit status for an image with known flaws.
const FLAWED: i32 = 3;

/// A row of `images --format json`: one for each name of an image.
#[derive(Deserialize)]
struct Row {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Names", default, deserialize_with = "nullable")]
    names: Vec<String>,
    #[serde(rename = "Size", default)]
    size: u64,
    #[serde(rename = "CreatedAt", default)]
    created_at: String,
    #[serde(rename = "Containers", default)]
    containers: u64,
}

/// One image.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Image {
    pub id: String,
    pub names: Vec<String>,
    pub size: u64,
    pub created: String,
    pub containers: u64,
    /// Never filled in: `image flaws` checks an image.
    pub flaws: Option<()>,
}

/// The images of `rows`, each once with all its names.
fn images_of(rows: Vec<Row>) -> Vec<Image> {
    let mut images: Vec<Image> = Vec::new();
    let mut at = BTreeMap::new();
    for row in rows {
        let index = *at.entry(row.id.clone()).or_insert_with(|| {
            images.push(Image {
                id: row.id.clone(),
                names: Vec::new(),
                size: row.size,
                created: row.created_at.clone(),
                containers: row.containers,
                flaws: None,
            });
            images.len() - 1
        });
        let names = &mut images[index].names;
        for name in row.names {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    images
}

fn all_images(podman: &Podman) -> Result<Vec<Image>, Fail> {
    Ok(images_of(podman_rows(podman, "image list", &["images", "--format", "json"])?))
}

/// The first 12 digits of an ID, as tables show one.
fn short(id: &str) -> String {
    id.chars().take(12).collect()
}

/// `containers images`.
pub fn images(podman: &Podman, json: bool) -> Result<(), Fail> {
    let images = all_images(podman)?;
    output::answer(json, &images, || {
        let rows: Vec<Vec<String>> = images
            .iter()
            .map(|image| {
                vec![short(&image.id), image.names.join(", "), util::human(image.size, true)]
            })
            .collect();
        output::table(&["ID", "NAMES", "SIZE"], &rows)
    })
}

/// `containers image flaws ID`: hull's check of the image in the store,
/// its answer on the standard output. With `kept` it reads the list of
/// known flaws that is kept here, and never fetches one.
pub fn flaws(podman: &Podman, id: &str, kept: bool, json: bool) -> Result<(), Fail> {
    // Podman says CTR-103 for an image that is not there; hull has no ID.
    podman.output(&["image", "inspect", "--format", "{{.Id}}", id])?;
    let output = Command::new(HULL)
        .args(flaws_words(podman.store(), id, kept, json))
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(Child::wait_with_output)
        .map_err(|error| fail(format!("cannot run hull: {error} (CTR-114)")))?;
    let said = String::from_utf8_lossy(&output.stderr);
    // Flaws found are an answer of this command, not its failure.
    if !matches!(output.status.code(), Some(0 | FLAWED)) {
        return Err(hull_failure(&said));
    }
    // What hull says beside its answer: a list it could not fetch anew.
    eprint!("{said}");
    Ok(())
}

/// Hull's arguments for the check of the image `id` of `store`.
fn flaws_words<'a>(store: &'a Store, id: &'a str, kept: bool, json: bool) -> Vec<&'a str> {
    let mut words = vec!["image", "flaws"];
    if let Store::Service { name, .. } = store {
        words.extend(["--service", name]);
    }
    words.extend(kept.then_some("--kept"));
    words.extend(json.then_some("--json"));
    words.push(id);
    words
}

/// The failure for hull's error output `said`: its last line, which names
/// hull and has no CTR ID.
fn hull_failure(said: &str) -> Fail {
    let line = said.lines().map(str::trim).rfind(|line| !line.is_empty());
    let line = line.unwrap_or("hull failed and said nothing");
    fail(format!("{} (CTR-114)", line.strip_prefix("hull: ").unwrap_or(line)))
}

/// `containers image remove ID`.
pub fn remove(podman: &Podman, id: &str, force: bool, json: bool) -> Result<(), Fail> {
    let mut args = vec!["image", "rm"];
    if force {
        args.push("--force");
    }
    args.push(id);
    podman.output(&args)?;
    Change::new(true).print(json, &format!("removed image {}", short(id)))
}

/// Whether a prune's output names anything it removed.
fn removed_any(output: &[u8]) -> bool {
    !output.iter().all(u8::is_ascii_whitespace)
}

/// `containers image prune`.
pub fn prune(podman: &Podman, all: bool, json: bool) -> Result<(), Fail> {
    let mut args = vec!["image", "prune", "--force"];
    if all {
        args.push("--all");
    }
    let changed = removed_any(&podman.output(&args)?);
    let said = if changed { "removed unused images" } else { "no image to remove" };
    Change::new(changed).print(json, said)
}

/// The ID of the image `reference` names here, if it is here.
fn image_id(podman: &Podman, reference: &str) -> Option<Vec<u8>> {
    podman.output(&["image", "inspect", "--format", "{{.Id}}", reference]).ok()
}

/// `containers pull REFERENCE`.
pub fn pull(podman: &Podman, reference: &str, json: bool) -> Result<(), Fail> {
    let before = image_id(podman, reference);
    podman.output(&["pull", "--quiet", reference])?;
    let changed = before.is_none() || before != image_id(podman, reference);
    let said = if changed { "pulled" } else { "already up to date:" };
    Change::new(changed).print(json, &format!("{said} {reference}"))
}

/// A row of `search --format json`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[derive(Default)]
struct Found {
    index: String,
    name: String,
    description: String,
    stars: u64,
    official: String,
}

/// A registry's answer to `search`.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Hit {
    pub name: String,
    pub index: String,
    pub description: String,
    pub stars: u64,
    pub official: bool,
}

fn hit(found: Found) -> Hit {
    Hit {
        name: found.name,
        index: found.index,
        description: found.description,
        stars: found.stars,
        official: !found.official.is_empty(),
    }
}

/// `containers search TERM`.
pub fn search(podman: &Podman, term: &str, json: bool) -> Result<(), Fail> {
    let found: Vec<Found> =
        podman_rows(podman, "search", &["search", "--format", "json", "--", term])?;
    let hits: Vec<Hit> = found.into_iter().map(hit).collect();
    output::answer(json, &hits, || {
        let rows: Vec<Vec<String>> = hits
            .iter()
            .map(|hit| vec![hit.name.clone(), hit.stars.to_string(), hit.description.clone()])
            .collect();
        output::table(&["NAME", "STARS", "DESCRIPTION"], &rows)
    })
}

/// A rule of `image trust show --json`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Policy {
    transport: String,
    name: String,
    repo_name: String,
    #[serde(deserialize_with = "nullable")]
    keys: Vec<String>,
    #[serde(rename = "type")]
    kind: String,
    gpg_id: String,
}

/// A rule of the signature policy.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Rule {
    pub transport: String,
    pub scope: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub keys: Vec<String>,
}

fn rule(policy: Policy) -> Rule {
    let scope = if policy.repo_name.is_empty() { policy.name } else { policy.repo_name };
    let mut keys = policy.keys;
    if !policy.gpg_id.is_empty() {
        keys.push(policy.gpg_id);
    }
    Rule { transport: policy.transport, scope, kind: policy.kind, keys }
}

/// `containers trust`.
pub fn trust(podman: &Podman, json: bool) -> Result<(), Fail> {
    let policies: Vec<Policy> =
        podman_rows(podman, "trust policy", &["image", "trust", "show", "--json"])?;
    let rules: Vec<Rule> = policies.into_iter().map(rule).collect();
    output::answer(json, &rules, || {
        let rows: Vec<Vec<String>> = rules
            .iter()
            .map(|rule| vec![rule.transport.clone(), rule.scope.clone(), rule.kind.clone()])
            .collect();
        output::table(&["TRANSPORT", "SCOPE", "TYPE"], &rows)
    })
}

/// A row of `system df --format json`.
#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Summary {
    #[serde(rename = "Type")]
    kind: String,
    total: u64,
    active: u64,
    raw_size: u64,
    raw_reclaimable: u64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Total {
    #[serde(rename = "type")]
    pub kind: String,
    pub total: u64,
    pub active: u64,
    pub size: u64,
    pub reclaimable: u64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct VolumeUse {
    pub name: String,
    pub size: u64,
    /// The containers that have it.
    pub containers: u64,
}

#[derive(Serialize)]
struct Disk {
    totals: Vec<Total>,
    images: Vec<Image>,
    volumes: Vec<VolumeUse>,
}

/// The bytes of a size as Podman's `system df -v` writes it: a decimal
/// number and `B`, `kB`, `MB`, `GB` or `TB`, each a thousand of the one
/// before.
fn human_bytes(text: &str) -> Option<u64> {
    let unit = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(unit);
    let scale: f64 = match unit {
        "B" => 1.0,
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    let number: f64 = number.parse().ok()?;
    // Rounded and not negative, so it fits.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (number >= 0.0).then(|| (number * scale).round() as u64)
}

/// The volumes of `system df -v`, whose JSON form gives no volume's size:
/// the rows of its `Local Volumes` table, `NAME LINKS SIZE`.
fn volume_uses(verbose: &str) -> Vec<VolumeUse> {
    verbose
        .lines()
        .skip_while(|line| !line.starts_with("Local Volumes space usage"))
        .skip_while(|line| !line.starts_with("VOLUME NAME"))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some(VolumeUse {
                name: fields.next()?.to_string(),
                containers: fields.next()?.parse().ok()?,
                size: human_bytes(fields.next()?)?,
            })
        })
        .collect()
}

fn total(summary: Summary) -> Total {
    Total {
        kind: summary.kind,
        total: summary.total,
        active: summary.active,
        size: summary.raw_size,
        reclaimable: summary.raw_reclaimable,
    }
}

/// `containers usage`: the disk that the store takes.
pub fn usage(podman: &Podman, json: bool) -> Result<(), Fail> {
    let summaries: Vec<Summary> =
        podman_rows(podman, "disk use", &["system", "df", "--format", "json"])?;
    let verbose = podman.output(&["system", "df", "--verbose"])?;
    let disk = Disk {
        totals: summaries.into_iter().map(total).collect(),
        images: all_images(podman)?,
        volumes: volume_uses(&String::from_utf8_lossy(&verbose)),
    };
    output::answer(json, &disk, || {
        let rows: Vec<Vec<String>> = disk
            .totals
            .iter()
            .map(|total| {
                vec![
                    total.kind.clone(),
                    total.total.to_string(),
                    util::human(total.size, true),
                    util::human(total.reclaimable, true),
                ]
            })
            .collect();
        output::table(&["TYPE", "TOTAL", "SIZE", "RECLAIMABLE"], &rows)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_listed_once_with_all_its_names() {
        let rows: Vec<Row> = output::rows(
            "image list",
            br#"[
                {"Id": "a1", "Names": ["docker.io/library/alpine:3.22", "localhost/a:1"], "Size": 8, "CreatedAt": "2026-01-01T00:00:00Z", "Containers": 1, "repository": "docker.io/library/alpine", "tag": "3.22"},
                {"Id": "a1", "Names": ["docker.io/library/alpine:3.22", "localhost/a:1"], "Size": 8, "Containers": 1},
                {"Id": "b2", "Names": null, "Size": 9}
            ]"#,
        )
        .unwrap();
        let images = images_of(rows);
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].names, ["docker.io/library/alpine:3.22", "localhost/a:1"]);
        assert!(images[1].names.is_empty());
        assert!(serde_json::to_string(&images[0]).unwrap().contains(r#""flaws":null"#));
    }

    #[test]
    fn hull_is_asked_for_the_kept_list_and_its_refusal_gets_an_id() {
        let web = Store::Service { name: "web".into(), account: None };
        assert_eq!(
            flaws_words(&web, "a1", true, true),
            ["image", "flaws", "--service", "web", "--kept", "--json", "a1"]
        );
        assert_eq!(flaws_words(&Store::Own, "a1", false, false), ["image", "flaws", "a1"]);
        let refused = hull_failure("hull: a note\nhull: no list of known flaws is kept\n\n");
        assert_eq!(refused.message, "no list of known flaws is kept (CTR-114)");
        assert_eq!(hull_failure("").message, "hull failed and said nothing (CTR-114)");
    }

    #[test]
    fn a_search_and_a_policy_are_shaped() {
        let found: Vec<Found> = output::rows(
            "search",
            br#"[{"Index": "docker.io", "Name": "docker.io/library/alpine", "Description": "d", "Stars": 5, "Official": "[OK]", "Automated": "", "Tag": ""}]"#,
        )
        .unwrap();
        let hit = hit(found.into_iter().next().unwrap());
        assert!(hit.official && hit.stars == 5);
        let policies: Vec<Policy> = output::rows(
            "trust",
            br#"[{"transport": "all", "name": "* (default)", "repo_name": "default", "type": "accept"}, {"transport": "repository", "name": "r.io", "type": "signed", "keys": null, "gpg_id": "K"}]"#,
        )
        .unwrap();
        let rules: Vec<Rule> = policies.into_iter().map(rule).collect();
        assert_eq!(rules[0].scope, "default");
        assert_eq!(
            (rules[1].scope.as_str(), rules[1].keys.as_slice()),
            ("r.io", &["K".to_string()][..])
        );
    }

    #[test]
    fn disk_use_reads_the_summary_and_the_volume_table() {
        let summaries: Vec<Summary> = output::rows(
            "disk use",
            br#"[{"Type": "Images", "Total": 2, "Active": 1, "RawSize": 900, "RawReclaimable": 400, "TotalCount": 2, "Size": "900B", "Reclaimable": "400B (44%)"}]"#,
        )
        .unwrap();
        let total = total(summaries.into_iter().next().unwrap());
        assert_eq!((total.size, total.reclaimable, total.total), (900, 400, 2));
        let verbose = "Images space usage:\n\nREPOSITORY  TAG\nx  y\n\nLocal Volumes space usage:\n\nVOLUME NAME  LINKS  SIZE\ncvol         1      12.5MB\nempty        0      0B\n";
        let volumes = volume_uses(verbose);
        assert_eq!(volumes.len(), 2);
        assert_eq!(
            (volumes[0].name.as_str(), volumes[0].size, volumes[0].containers),
            ("cvol", 12_500_000, 1)
        );
        assert_eq!(volumes[1].size, 0);
        assert_eq!(human_bytes("1.2kB"), Some(1200));
        assert_eq!(human_bytes("x"), None);
    }

    #[test]
    fn a_prune_that_names_nothing_changed_nothing() {
        assert!(!removed_any(b"\n"));
        assert!(removed_any(b"0123\n"));
    }
}
