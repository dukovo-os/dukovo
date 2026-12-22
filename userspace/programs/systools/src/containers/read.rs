// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! containers(1)'s reads of containers (ADR 1156): `list`, `inspect`,
//! `env`, `stats` and `processes`, from Podman's `ps`, `container
//! inspect`, `stats` and `top`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::output::{self, nullable, podman_rows};
use super::podman::{Podman, Store};
use super::record::{Inspected, Listed};
use crate::util::{self, Fail, fail};

/// The columns `processes` asks Podman's `top` for. The command comes
/// last, as it alone holds spaces.
const COLUMNS: [&str; 6] = ["pid", "user", "pcpu", "rss", "etime", "args"];

/// Whether the store is the machine's: root's own, whose containers name
/// who asked for them.
fn machine(podman: &Podman) -> bool {
    *podman.store() == Store::Own && util::own_user() == 0
}

/// `container inspect` of `containers`, names or IDs.
///
/// # Errors
///
/// CTR-103 for one there is no container for.
pub fn inspect_all(podman: &Podman, containers: &[String]) -> Result<Vec<Inspected>, Fail> {
    if containers.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec!["container", "inspect"];
    args.extend(containers.iter().map(String::as_str));
    podman_rows(podman, "inspect", &args)
}

/// `container inspect` of `container`.
///
/// # Errors
///
/// CTR-103 if there is none.
pub fn inspect_one(podman: &Podman, container: &str) -> Result<Inspected, Fail> {
    inspect_all(podman, &[container.to_string()])?
        .pop()
        .ok_or_else(|| fail(format!("there is no container called {container} (CTR-103)")))
}

/// A row of `ps --all --pod --format json`: the ID, and the pod's name,
/// which inspect does not give.
#[derive(Deserialize)]
struct Row {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Pod", default)]
    pod: String,
    #[serde(rename = "PodName", default)]
    pod_name: String,
}

/// The IDs of every container, and the pods' names by ID.
fn ids(podman: &Podman) -> Result<(Vec<String>, BTreeMap<String, String>), Fail> {
    let rows: Vec<Row> =
        podman_rows(podman, "container list", &["ps", "--all", "--pod", "--format", "json"])?;
    let pods = rows
        .iter()
        .filter(|row| !row.pod.is_empty())
        .map(|row| (row.pod.clone(), row.pod_name.clone()))
        .collect();
    Ok((rows.into_iter().map(|row| row.id).collect(), pods))
}

/// Every container, and the pods' names by ID.
///
/// # Errors
///
/// Podman's failure.
pub fn inspect_store(podman: &Podman) -> Result<(Vec<Inspected>, BTreeMap<String, String>), Fail> {
    let read = || {
        let (found, pods) = ids(podman)?;
        Ok::<_, Fail>((inspect_all(podman, &found)?, pods))
    };
    // A container removed between the two reads fails the inspect, so
    // both are read once more.
    read().or_else(|_| read())
}

/// Every container as `list` shows it.
fn every(podman: &Podman) -> Result<Vec<Listed>, Fail> {
    let (inspected, pods) = inspect_store(podman)?;
    let machine = machine(podman);
    Ok(inspected.iter().map(|container| container.listed(&pods, machine)).collect())
}

/// The pods' names by ID, for one container's `inspect`.
fn pods_of(podman: &Podman, inspected: &Inspected) -> Result<BTreeMap<String, String>, Fail> {
    if inspected.pod.is_empty() { Ok(BTreeMap::new()) } else { Ok(ids(podman)?.1) }
}

/// A published port as the tables show it.
fn ports_text(listed: &Listed) -> String {
    let ports: Vec<String> = listed
        .ports
        .iter()
        .map(|port| format!("{}->{}/{}", port.host, port.container, port.protocol))
        .collect();
    ports.join(", ")
}

/// `containers list`.
pub fn list(podman: &Podman, json: bool) -> Result<(), Fail> {
    let containers = every(podman)?;
    output::answer(json, &containers, || {
        let rows: Vec<Vec<String>> = containers
            .iter()
            .map(|one| {
                vec![one.name.clone(), one.image.clone(), one.state.clone(), ports_text(one)]
            })
            .collect();
        output::table(&["NAME", "IMAGE", "STATE", "PORTS"], &rows)
    })
}

/// `containers inspect NAME`.
pub fn inspect(podman: &Podman, container: &str, json: bool) -> Result<(), Fail> {
    let inspected = inspect_one(podman, container)?;
    let detail = inspected.detail(&pods_of(podman, &inspected)?, machine(podman));
    output::answer(json, &detail, || {
        let listed = &detail.listed;
        [
            format!("name: {}", listed.name),
            format!("id: {}", listed.id),
            format!("image: {}", listed.image),
            format!("state: {}", listed.state),
            format!("command: {}", detail.command.join(" ")),
            format!("ports: {}", ports_text(listed)),
            format!("networks: {}", listed.networks.join(", ")),
            format!("restart: {}", detail.restart),
        ]
        .join("\n")
    })
}

/// `containers env NAME`: the values that `list` and `inspect` leave out.
pub fn env(podman: &Podman, container: &str, json: bool) -> Result<(), Fail> {
    let variables = inspect_one(podman, container)?.environment();
    output::answer(json, &variables, || {
        let lines: Vec<String> = variables
            .iter()
            .map(|variable| {
                let value = variable.value.as_deref().unwrap_or("(secret)");
                format!("{}={value}", variable.name)
            })
            .collect();
        lines.join("\n")
    })
}

/// Podman's figures for one container (`define.ContainerStats`).
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[derive(Default)]
struct Figures {
    #[serde(rename = "ContainerID")]
    container_id: String,
    #[serde(rename = "CPU")]
    cpu: f64,
    mem_usage: u64,
    mem_limit: u64,
    #[serde(deserialize_with = "nullable")]
    network: BTreeMap<String, Traffic>,
    block_input: u64,
    block_output: u64,
    #[serde(rename = "PIDs")]
    pids: u64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Traffic {
    rx_bytes: u64,
    tx_bytes: u64,
}

/// One container's row of `stats`.
#[derive(Debug, PartialEq, Serialize)]
pub struct Usage {
    pub id: String,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    pub memory_limit: u64,
    pub net_in: u64,
    pub net_out: u64,
    pub block_read: u64,
    pub block_write: u64,
    pub processes: u64,
    pub processes_limit: Option<i64>,
}

/// The figures of each line of `stats`' output, one JSON object a line.
fn figures(text: &[u8]) -> Result<Vec<Figures>, Fail> {
    text.split(|&byte| byte == b'\n')
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .map(|line| output::parse("stats", line))
        .collect()
}

/// The row for `figures`, with the processes limit `limit`.
fn usage_row(figures: Figures, limit: Option<i64>) -> Usage {
    Usage {
        id: figures.container_id,
        cpu_percent: figures.cpu,
        memory_bytes: figures.mem_usage,
        memory_limit: figures.mem_limit,
        net_in: figures.network.values().map(|traffic| traffic.rx_bytes).sum(),
        net_out: figures.network.values().map(|traffic| traffic.tx_bytes).sum(),
        block_read: figures.block_input,
        block_write: figures.block_output,
        processes: figures.pids,
        processes_limit: limit,
    }
}

/// The use of `container`, or of every running container.
pub fn usage(podman: &Podman, container: Option<&str>) -> Result<Vec<Usage>, Fail> {
    // `--format json` rounds each figure to a human size; the template
    // gives Podman's own numbers. `--no-reset` keeps it from clearing
    // the screen.
    let mut args =
        vec!["stats", "--no-stream", "--no-reset", "--format", "{{json .ContainerStats}}"];
    args.extend(container);
    let figures = figures(&podman.output(&args)?)?;
    let found: Vec<String> = figures.iter().map(|one| one.container_id.clone()).collect();
    // A container removed since `stats` fails the inspect, and the rows
    // then go without their limits.
    let limits: BTreeMap<String, i64> = inspect_all(podman, &found)
        .unwrap_or_default()
        .into_iter()
        .filter(|one| one.host_config.pids_limit > 0)
        .map(|one| (one.id, one.host_config.pids_limit))
        .collect();
    Ok(figures
        .into_iter()
        .map(|one| {
            let limit = limits.get(&one.container_id).copied();
            usage_row(one, limit)
        })
        .collect())
}

/// `containers stats`.
pub fn stats(podman: &Podman, json: bool) -> Result<(), Fail> {
    let rows = usage(podman, None)?;
    output::answer(json, &rows, || {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| {
                vec![
                    row.id.chars().take(12).collect(),
                    format!("{:.1}", row.cpu_percent),
                    util::human(row.memory_bytes, false),
                    row.processes.to_string(),
                ]
            })
            .collect();
        output::table(&["ID", "CPU%", "MEMORY", "PIDS"], &rows)
    })
}

/// One row of `processes`.
#[derive(Debug, PartialEq, Serialize)]
pub struct Process {
    pub pid: u64,
    pub user: String,
    /// Percent of a processor.
    pub cpu: f64,
    /// Bytes resident.
    pub memory: u64,
    pub elapsed: String,
    pub command: String,
}

/// The processes of `table`, Podman's `top` of [`COLUMNS`] with a row of
/// headings, its columns parted by spaces.
fn process_rows(table: &str) -> Vec<Process> {
    table.lines().skip(1).filter_map(process_row).collect()
}

fn process_row(line: &str) -> Option<Process> {
    let mut rest = line.trim_start();
    let mut field = || {
        let (word, after) = rest.split_once(char::is_whitespace)?;
        rest = after.trim_start();
        Some(word)
    };
    let pid = field()?.parse().ok()?;
    let user = field()?.to_string();
    let cpu = field()?.parse().unwrap_or(0.0);
    let kib: u64 = field()?.parse().unwrap_or(0);
    let elapsed = field()?.to_string();
    let command = rest.trim_end().to_string();
    Some(Process { pid, user, cpu, memory: kib.saturating_mul(1024), elapsed, command })
}

/// `containers processes NAME`.
pub fn processes(podman: &Podman, container: &str, json: bool) -> Result<(), Fail> {
    let mut args = vec!["container", "top", container];
    args.extend(COLUMNS);
    let text = podman.output(&args)?;
    let text = String::from_utf8_lossy(&text);
    let rows = process_rows(&text);
    output::answer(json, &rows, || text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_are_podmans_numbers() {
        let text = br#"{"ContainerID":"0123","Name":"web","CPU":0.5,"MemUsage":1048576,"MemLimit":8589934592,"Network":{"eth0":{"RxBytes":10,"TxBytes":20},"eth1":{"RxBytes":1,"TxBytes":2}},"BlockInput":3,"BlockOutput":4,"PIDs":2}
{"ContainerID":"4567","Network":null}
"#;
        let rows: Vec<Usage> =
            figures(text).unwrap().into_iter().map(|one| usage_row(one, Some(64))).collect();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].net_in, rows[0].net_out, rows[0].processes), (11, 22, 2));
        assert_eq!((rows[0].memory_bytes, rows[0].processes_limit), (1_048_576, Some(64)));
        assert_eq!((rows[1].net_in, rows[1].processes), (0, 0));
    }

    #[test]
    fn a_process_table_keeps_the_commands_spaces() {
        let table = "PID         USER        %CPU        RSS         ELAPSED     COMMAND\n\
                     1           root        0.000       1536        2m3.5s      sh -c trap exit TERM\n\
                     7           root        0.100       512         1s          sleep 1\n";
        let rows = process_rows(table);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].command, "sh -c trap exit TERM");
        assert_eq!((rows[0].memory, rows[0].elapsed.as_str()), (1_572_864, "2m3.5s"));
        assert_eq!((rows[1].pid, rows[1].user.as_str()), (7, "root"));
    }
}
