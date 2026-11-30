// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The three gates a release's commit passes on GitHub before it is
//! signed (ADRs 0457, 0536 and 0783), as `ob release sign`, `status`,
//! `start` and `rerun` read them: CI, the full run of the update test
//! matrix, and the reproducible workflow's two builds.
//!
//! Each gate is a workflow's runs on the commit, read with `gh api`. A
//! gate passed when any of its runs did; otherwise it is as its newest
//! run is. When a gate looks wrong, its runs are on GitHub's Actions page
//! for the commit, and `gh run list -R dukovo-os/dukovo --commit COMMIT`
//! lists what this module reads.

use std::process::Command;

use serde_json::Value;

use crate::catalog_pr::GITHUB;
use crate::process;
use crate::{Ctx, Result, bail};

/// The name a full run of the update test matrix is given
/// (`.github/workflows/update-matrix.yml`'s `run-name`).
pub(crate) const MATRIX_FULL: &str = "Update matrix, full";

/// One gate: the workflow whose runs it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Workflow {
    /// The gate's name in `ob release status --json`.
    pub name: &'static str,
    /// What a person calls it.
    pub title: &'static str,
    /// Its file in `.github/workflows`.
    pub file: &'static str,
    /// The words `gh workflow run` takes after the file to start it.
    pub inputs: &'static [&'static str],
}

/// The gates, in the order they are shown.
pub(crate) const GATES: [Workflow; 3] = [
    Workflow { name: "ci", title: "CI", file: "ci.yml", inputs: &[] },
    Workflow {
        name: "matrix",
        title: MATRIX_FULL,
        file: "update-matrix.yml",
        inputs: &["-f", "full=true"],
    },
    Workflow {
        name: "reproducible",
        title: "Reproducible build",
        file: "reproducible.yml",
        inputs: &[],
    },
];

/// Where a gate is on a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// No run on the commit.
    Missing,
    Queued,
    Running,
    Passed,
    /// Its newest run finished another way than success: failed, canceled
    /// or timed out.
    Failed,
}

impl State {
    pub(crate) fn word(self) -> &'static str {
        match self {
            State::Missing => "missing",
            State::Queued => "queued",
            State::Running => "running",
            State::Passed => "passed",
            State::Failed => "failed",
        }
    }
}

/// A gate as GitHub has it on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Gate {
    pub workflow: Workflow,
    pub state: State,
    /// The run the state is of: the one that passed, or the newest.
    pub run: Option<u64>,
    pub url: Option<String>,
    pub started: Option<String>,
    pub finished: Option<String>,
    /// A failed run's failed or canceled jobs, by name and address.
    pub failed_jobs: Vec<(String, String)>,
}

/// The gates of `commit`, read from GitHub.
///
/// # Errors
///
/// If `gh` cannot read GitHub.
pub(crate) fn read(ctx: &Ctx, commit: &str) -> Result<Vec<Gate>> {
    GATES.iter().map(|workflow| read_gate(ctx, *workflow, commit)).collect()
}

fn read_gate(ctx: &Ctx, workflow: Workflow, commit: &str) -> Result<Gate> {
    let path = format!(
        "repos/{GITHUB}/actions/workflows/{}/runs?head_sha={commit}&per_page=100",
        workflow.file
    );
    let answer = gh_json(ctx, &path)?;
    let runs: Vec<&Value> = answer["workflow_runs"]
        .as_array()
        .map_or_default(|runs| runs.iter().filter(|run| counts(workflow, run)).collect());
    let mut gate = of_runs(workflow, &runs);
    if gate.state == State::Failed
        && let Some(run) = gate.run
    {
        gate.failed_jobs = failed_jobs(ctx, run)?;
    }
    Ok(gate)
}

/// Whether `run` is one of the gate's: every run of its workflow, but for
/// the update matrix, whose nightly runs are not the full one.
fn counts(workflow: Workflow, run: &Value) -> bool {
    workflow.file != "update-matrix.yml" || run["display_title"] == MATRIX_FULL
}

/// The gate as `runs` make it, GitHub's newest first.
fn of_runs(workflow: Workflow, runs: &[&Value]) -> Gate {
    let passed = runs.iter().find(|run| run["conclusion"] == "success");
    let Some(run) = passed.or(runs.first()) else {
        return Gate {
            workflow,
            state: State::Missing,
            run: None,
            url: None,
            started: None,
            finished: None,
            failed_jobs: Vec::new(),
        };
    };
    let state = match (run["status"].as_str(), run["conclusion"].as_str()) {
        (Some("completed"), Some("success")) => State::Passed,
        (Some("completed"), _) => State::Failed,
        (Some("in_progress"), _) => State::Running,
        _ => State::Queued,
    };
    let text = |key: &str| run[key].as_str().map(str::to_string);
    Gate {
        workflow,
        state,
        run: run["id"].as_u64(),
        url: text("html_url"),
        started: text("run_started_at"),
        finished: (state == State::Passed || state == State::Failed)
            .then(|| text("updated_at"))
            .flatten(),
        failed_jobs: Vec::new(),
    }
}

/// The jobs of `run`'s latest attempt that failed or were canceled, which
/// `gh run rerun --failed` runs again, by name and address.
fn failed_jobs(ctx: &Ctx, run: u64) -> Result<Vec<(String, String)>> {
    let path = format!("repos/{GITHUB}/actions/runs/{run}/jobs?filter=latest&per_page=100");
    let answer = gh_json(ctx, &path)?;
    let jobs = answer["jobs"].as_array().map_or_default(Vec::as_slice);
    Ok(jobs
        .iter()
        .filter(|job| {
            matches!(job["conclusion"].as_str(), Some("failure" | "timed_out" | "cancelled"))
        })
        .filter_map(|job| {
            Some((job["name"].as_str()?.to_string(), job["html_url"].as_str()?.to_string()))
        })
        .collect())
}

/// Starts `workflow` on `branch`, whose tip is the commit to test.
///
/// # Errors
///
/// If `gh` cannot start it.
pub(crate) fn start(ctx: &Ctx, workflow: Workflow, branch: &str) -> Result<()> {
    let mut cmd = Command::new("gh");
    cmd.current_dir(&ctx.root)
        .args(["workflow", "run", workflow.file, "-R", GITHUB, "--ref", branch])
        .args(workflow.inputs);
    process::output(ctx, &mut cmd).map(drop)
}

/// Runs the failed jobs of `run` again.
///
/// # Errors
///
/// If `gh` cannot, as when the run has not finished.
pub(crate) fn rerun(ctx: &Ctx, run: u64) -> Result<()> {
    let mut cmd = Command::new("gh");
    cmd.current_dir(&ctx.root).args(["run", "rerun", &run.to_string(), "--failed", "-R", GITHUB]);
    process::output(ctx, &mut cmd).map(drop)
}

/// The address of `run` on GitHub.
pub(crate) fn run_url(run: u64) -> String {
    format!("https://github.com/{GITHUB}/actions/runs/{run}")
}

/// What `gh api PATH` answers, as JSON.
///
/// # Errors
///
/// If `gh` fails or answers what is not JSON.
pub(crate) fn gh_json(ctx: &Ctx, path: &str) -> Result<Value> {
    let mut cmd = Command::new("gh");
    cmd.current_dir(&ctx.root).args(["api", path]);
    let output = process::output(ctx, &mut cmd)?;
    match serde_json::from_slice(&output.stdout) {
        Ok(answer) => Ok(answer),
        Err(err) => bail!("GitHub's answer to {path} is not JSON: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gate_of(workflow: Workflow, runs: &[Value]) -> Gate {
        let runs: Vec<&Value> = runs.iter().filter(|run| counts(workflow, run)).collect();
        of_runs(workflow, &runs)
    }

    fn run(id: u64, status: &str, conclusion: Option<&str>, title: &str) -> Value {
        json!({
            "id": id,
            "status": status,
            "conclusion": conclusion,
            "display_title": title,
            "html_url": format!("https://github.com/dukovo-os/dukovo/actions/runs/{id}"),
            "run_started_at": "2026-11-30T01:50:00Z",
            "updated_at": "2026-11-30T03:37:00Z",
        })
    }

    #[test]
    fn a_gate_passed_when_any_run_on_the_commit_did_and_is_its_newest_run_otherwise() {
        let [ci, matrix, _] = GATES;
        assert_eq!(gate_of(ci, &[]).state, State::Missing);
        let failed_then_passed = [
            run(3, "completed", Some("failure"), "CI"),
            run(2, "completed", Some("success"), "CI"),
        ];
        let gate = gate_of(ci, &failed_then_passed);
        assert_eq!((gate.state, gate.run), (State::Passed, Some(2)));
        assert_eq!(gate.finished.as_deref(), Some("2026-11-30T03:37:00Z"));
        let canceled = gate_of(ci, &[run(4, "completed", Some("cancelled"), "CI")]);
        assert_eq!((canceled.state, canceled.run), (State::Failed, Some(4)));
        let running = gate_of(ci, &[run(5, "in_progress", None, "CI")]);
        assert_eq!((running.state, running.finished), (State::Running, None));
        assert_eq!(gate_of(ci, &[run(6, "queued", None, "CI")]).state, State::Queued);
        assert_eq!(gate_of(ci, &[run(7, "waiting", None, "CI")]).state, State::Queued);
        // The matrix's nightly runs are not the release's gate.
        let nightly = [run(8, "completed", Some("success"), "Update matrix")];
        assert_eq!(gate_of(matrix, &nightly).state, State::Missing);
        let full = [
            run(8, "completed", Some("success"), "Update matrix"),
            run(9, "in_progress", None, MATRIX_FULL),
        ];
        assert_eq!(
            (gate_of(matrix, &full).state, gate_of(matrix, &full).run),
            (State::Running, Some(9))
        );
    }

    #[test]
    fn the_matrix_is_started_full_and_the_others_as_they_are() {
        let inputs: Vec<&[&str]> = GATES.iter().map(|gate| gate.inputs).collect();
        assert_eq!(inputs, [&[][..], &["-f", "full=true"][..], &[][..]]);
        let names: Vec<&str> = GATES.iter().map(|gate| gate.name).collect();
        assert_eq!(names, ["ci", "matrix", "reproducible"]);
    }
}
