// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The container services' actions (ADR 1150): what a service's container
//! is, its image's known flaws, and planning, making and removing a
//! service that runs one. The reads run `containers --service NAME` (ADR
//! 1156), as an administrator, since the store is the service's; the plan
//! and the changes run `service add` and `service remove` (ADR 1152).
//!
//! A service that is made neither starts nor starts at boot until
//! `service.start` and `service.enable` say so.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::service::{NAME_PATTERN, OWN_COMMANDS};
use super::{Action, Args, Bad, Examples, Field, Runs, Tests};
use crate::containers::rules::is_image_id;
use crate::containers::spec::SPEC_MAX;

/// The area of these actions: the services', as those that start and stop
/// one are.
const AREA: &str = "services";

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::container_service::tests",
    route: "admin-containers",
    same_as_command: "admin-containers",
    browser: "web-console/containers",
    ansible: "web-console/ansible",
};

/// The most characters of a service's name: a resource domain's.
const NAME_MAX: usize = radix_abi::resource_domain::NAME_MAX as usize;

/// What an image's ID matches, as `containers` checks it.
const ID_PATTERN: &str = "^[0-9a-f]{12,64}$";

/// The service the examples name.
const EXAMPLE: &str = "web";

/// The field of a service's name.
const NAME: Field = Field::text("name", "The service's name.", 1, NAME_MAX, Some(NAME_PATTERN));

/// Checks that `name` can be a service's.
fn check_name(name: &str) -> Result<(), Bad> {
    if manifest::service::check_name(name).is_ok() && !OWN_COMMANDS.contains(&name) {
        return Ok(());
    }
    Err(Bad {
        field: "name",
        why: format!(
            "A service's name has 1 to {NAME_MAX} letters, digits, hyphens, underscores and dots, \
             starts with a letter, a digit or an underscore, and is no command of service. \
             Nothing was done."
        ),
    })
}

/// A service.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub name: String,
}

impl Args for Named {
    const FIELDS: &'static [Field] = &[NAME];

    fn check(&self) -> Result<(), Bad> {
        check_name(&self.name)
    }
}

/// `containers --service NAME inspect service-NAME`: the container of a
/// service that runs.
pub struct Show;

impl Action for Show {
    const ID: &'static str = "service.container";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/services/{name}/container";
    const RUNS: Runs = Runs::AsAdministrator;
    const ERRORS: &'static [&'static str] = &["CTR-101", "CTR-102", "CTR-103", "CTR-114"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show a service's container";
    type Args = Named;

    fn argv(args: &Named) -> Vec<String> {
        let container = manifest::service::container_name(&args.name);
        ["containers", "--service", &args.name, "inspect", &container, "--json"]
            .map(String::from)
            .to_vec()
    }

    fn subject(args: &Named) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<Named> {
        Examples {
            good: vec![Named { name: EXAMPLE.into() }],
            bad: vec![json!({ "name": "-web" }), json!({ "name": "check" }), json!({})],
            undo: None,
        }
    }
}

/// A service, and an image of its store.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Checked {
    pub name: String,
    pub id: String,
}

impl Args for Checked {
    const FIELDS: &'static [Field] =
        &[NAME, Field::text("id", "The ID of the container's image.", 12, 64, Some(ID_PATTERN))];

    fn check(&self) -> Result<(), Bad> {
        check_name(&self.name)?;
        if is_image_id(&self.id) {
            return Ok(());
        }
        Err(Bad {
            field: "id",
            why: "An image's ID is 12 to 64 hex digits in small letters. Nothing was done.".into(),
        })
    }
}

/// The command that looks an image of a service's store up in the
/// advisories, with `options`.
fn flaws(args: &Checked, options: &[&str]) -> Vec<String> {
    let words = ["containers", "--service", &args.name, "image", "flaws", &args.id];
    words.iter().chain(options).map(ToString::to_string).collect()
}

/// The arguments the two examples of [`flaws`] take, and those they do not.
fn flaws_examples() -> Examples<Checked> {
    Examples {
        good: vec![Checked { name: EXAMPLE.into(), id: "0123456789ab".into() }],
        bad: vec![json!({ "name": EXAMPLE, "id": "nginx" }), json!({ "name": EXAMPLE })],
        undo: None,
    }
}

/// `containers --service NAME image flaws ID --kept`: the known flaws of a
/// service's image, by the advisories the machine keeps, whatever their
/// age, since a read may not wait for new ones: [`Check`] fetches them.
pub struct Flaws;

impl Action for Flaws {
    const ID: &'static str = "service.container-flaws";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/services/{name}/container/flaws/{id}";
    const RUNS: Runs = Runs::AsAdministrator;
    const ERRORS: &'static [&'static str] = &["CTR-101", "CTR-102", "CTR-103", "CTR-114"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show the known flaws of a service's image";
    type Args = Checked;

    fn argv(args: &Checked) -> Vec<String> {
        flaws(args, &["--kept", "--json"])
    }

    fn subject(args: &Checked) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<Checked> {
        flaws_examples()
    }
}

/// The same command as a task, which fetches the advisories of the image's
/// packages first when the machine has none of them or old ones: up to
/// about 1 GB the first time.
pub struct Check;

impl Action for Check {
    const ID: &'static str = "service.container-check";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/services/{name}/container/check";
    const RUNS: Runs = Runs::AsAdministrator;
    const LONG: bool = true;
    const ERRORS: &'static [&'static str] = &["CTR-101", "CTR-102", "CTR-103", "CTR-114"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Check a service's image for known flaws";
    type Args = Checked;

    fn argv(args: &Checked) -> Vec<String> {
        flaws(args, &["--json"])
    }

    fn subject(args: &Checked) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<Checked> {
        flaws_examples()
    }
}

/// A service to make for a container.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Added {
    pub name: String,
    pub spec: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_outbound: Option<bool>,
}

impl Args for Added {
    const FIELDS: &'static [Field] = &[
        NAME,
        Field::text("spec", "The container, as JSON: see service(8), add.", 2, SPEC_MAX, None),
        Field::flag(
            "no_outbound",
            "Whether the service may not reach the network, not even to fetch its image.",
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_name(&self.name)?;
        crate::service::check_spec(&self.name, &self.spec)
            .map_err(|refused| Bad { field: "spec", why: refused.message })
    }
}

impl Added {
    /// `service add NAME --container --spec JSON` with what it was asked,
    /// and `options`.
    fn command(&self, options: &[&str]) -> Vec<String> {
        let outbound = (self.no_outbound == Some(true)).then_some("--no-outbound");
        ["service", "add", &self.name, "--container", "--spec", &self.spec]
            .into_iter()
            .chain(outbound)
            .chain(options.iter().copied())
            .map(String::from)
            .collect()
    }
}

/// The arguments the two examples of [`Added`] take, and those they do not.
fn added_examples() -> Examples<Added> {
    let spec = r#"{"image":"docker.io/library/nginx:1.29.3"}"#;
    let added = |no_outbound| Added { name: EXAMPLE.into(), spec: spec.into(), no_outbound };
    Examples {
        good: vec![added(None), added(Some(true))],
        bad: vec![
            json!({ "name": EXAMPLE, "spec": "{" }),
            json!({ "name": EXAMPLE, "spec": r#"{"image":"nginx"}"# }),
            json!({ "name": "remove", "spec": spec }),
            json!({ "name": EXAMPLE }),
        ],
        undo: None,
    }
}

/// `service add NAME --container --spec JSON --dry-run`: the file that
/// [`Add`] would write and what it lets the service do, for the page's
/// review. It is an administrator's, as the folders a service may be given
/// are checked as [`Add`] checks them.
pub struct Plan;

impl Action for Plan {
    const ID: &'static str = "service.plan-container";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/services/plan-container";
    const RUNS: Runs = Runs::AsAdministrator;
    /// A spec has up to [`SPEC_MAX`] bytes.
    const POSTS: bool = true;
    const ERRORS: &'static [&'static str] = &["CTR-104", "CTR-106", "CTR-110"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Plan a service that runs a container";
    type Args = Added;

    fn argv(args: &Added) -> Vec<String> {
        args.command(&["--dry-run", "--json"])
    }

    fn subject(args: &Added) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<Added> {
        added_examples()
    }
}

/// `service add NAME --container --spec JSON`: writes the file of a
/// service that runs a container. `service.remove` puts back what its
/// example did.
pub struct Add;

impl Action for Add {
    const ID: &'static str = "service.add-container";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/services/add-container";
    const RUNS: Runs = Runs::AsAdministrator;
    /// The spec has the container's environment in it.
    const PRIVATE: bool = true;
    const CHANGED_FROM_ANSWER: bool = true;
    const ERRORS: &'static [&'static str] = &["CTR-104", "CTR-106", "CTR-110"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Make a service that runs a container";
    type Args = Added;

    fn argv(args: &Added) -> Vec<String> {
        args.command(&["--json"])
    }

    fn subject(args: &Added) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<Added> {
        added_examples()
    }
}

/// A service to remove, and whether what it kept goes too.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Removed {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forget: Option<bool>,
}

impl Args for Removed {
    const FIELDS: &'static [Field] = &[
        NAME,
        Field::flag("forget", "Whether its images and volumes go too, with their data.").optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_name(&self.name)
    }
}

/// `service remove NAME`: stops a service that `service add` made and
/// removes its file.
pub struct Remove;

impl Action for Remove {
    const ID: &'static str = "service.remove";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/services/{name}/remove";
    const RUNS: Runs = Runs::AsAdministrator;
    const CHANGED_FROM_ANSWER: bool = true;
    const ERRORS: &'static [&'static str] = &["CTR-103"];
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Remove a service";
    type Args = Removed;

    fn argv(args: &Removed) -> Vec<String> {
        let mut argv = ["service", "remove", &args.name].map(String::from).to_vec();
        if args.forget == Some(true) {
            argv.push("--forget".into());
        }
        argv.push("--json".into());
        argv
    }

    fn subject(args: &Removed) -> Option<String> {
        Some(args.name.clone())
    }

    fn examples() -> Examples<Removed> {
        Examples {
            good: vec![
                Removed { name: EXAMPLE.into(), forget: None },
                Removed { name: EXAMPLE.into(), forget: Some(true) },
            ],
            bad: vec![json!({ "name": "../web" }), json!({ "name": EXAMPLE, "forget": 1 })],
            undo: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admind::actions::{REGISTRY, Registered, show};

    /// The action `id`.
    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    /// The command `id` runs with `args`, as it is shown.
    fn shown(id: &str, args: serde_json::Value) -> String {
        show::command(&action(id).prepare(args).unwrap())
    }

    /// The least a spec says.
    const SPEC: &str = r#"{"image":"localhost/a"}"#;

    #[test]
    fn each_runs_the_command_of_the_service_s_store_or_file() {
        for (id, args, command) in [
            (
                "service.container",
                json!({ "name": "web" }),
                "elevate containers --service web inspect service-web --json",
            ),
            (
                "service.container-flaws",
                json!({ "name": "web", "id": "0123456789ab" }),
                "elevate containers --service web image flaws 0123456789ab --kept --json",
            ),
            (
                "service.container-check",
                json!({ "name": "web", "id": "0123456789ab" }),
                "elevate containers --service web image flaws 0123456789ab --json",
            ),
            (
                "service.add-container",
                json!({ "name": "web", "spec": SPEC, "no_outbound": true }),
                "elevate service add web --container --spec '{\"image\":\"localhost/a\"}' --no-outbound --json",
            ),
            (
                "service.plan-container",
                json!({ "name": "web", "spec": SPEC, "no_outbound": true }),
                "elevate service add web --container --spec '{\"image\":\"localhost/a\"}' --no-outbound --dry-run --json",
            ),
            (
                "service.plan-container",
                json!({ "name": "web", "spec": SPEC, "no_outbound": false }),
                "elevate service add web --container --spec '{\"image\":\"localhost/a\"}' --dry-run --json",
            ),
            (
                "service.remove",
                json!({ "name": "web", "forget": true }),
                "elevate service remove web --forget --json",
            ),
        ] {
            assert_eq!(shown(id, args), command, "{id}");
        }
    }

    #[test]
    fn a_name_that_service_would_take_for_a_command_is_refused() {
        for name in OWN_COMMANDS {
            assert_eq!(check_name(name).unwrap_err().field, "name", "{name}");
        }
        assert!(check_name("adder").is_ok());
    }

    #[test]
    fn a_wrong_spec_is_refused_under_its_field_before_anything_runs() {
        for id in ["service.plan-container", "service.add-container"] {
            for (spec, words) in [
                (json!({ "image": "localhost/a", "privileged": true }), "privileged"),
                (json!({ "image": "nginx" }), "is a short name"),
                (
                    json!({ "image": "localhost/a", "ports": [{ "host": 0, "container": 80 }] }),
                    "port 0",
                ),
                // What `containers run` takes and a service does not.
                (json!({ "image": "localhost/a", "restart": "always" }), "restart is not taken"),
                (json!({ "image": "localhost/a", "network": "host" }), "network \"host\""),
            ] {
                let args = json!({ "name": "web", "spec": spec.to_string() });
                let refused = action(id).prepare(args).unwrap_err();
                assert_eq!(refused.field, Some("spec"), "{id}");
                assert!(refused.detail.contains(words), "{id}: {}", refused.detail);
            }
        }
    }

    #[test]
    fn a_plan_is_a_read_whose_spec_goes_in_a_body() {
        let plan = action("service.plan-container");
        assert!(plan.posts() && !plan.changes() && !plan.secret_answer());
        assert_eq!(plan.runs(), Runs::AsAdministrator);
        let prepared = plan.prepare(json!({ "name": "web", "spec": SPEC })).unwrap();
        let shown = show::shown(&prepared, "https://nas.example:9090");
        assert_eq!(
            shown["api"],
            r#"curl -sS -X POST -H "Authorization: Bearer $DUKOVO_TOKEN" -H "Content-Type: application/json" -d '{"name":"web","spec":"{\"image\":\"localhost/a\"}"}' https://nas.example:9090/api/1/services/plan-container"#
        );
        assert_eq!(prepared.ansible.changed_when.as_deref(), Some("false"));
        // The dry run is the plan's alone.
        let dry = json!({ "name": "web", "spec": SPEC, "dry_run": true });
        assert!(action("service.add-container").prepare(dry).is_err());
    }
}
