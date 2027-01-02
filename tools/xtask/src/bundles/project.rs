// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's bundle of an app that is a project of its own in this
//! repository, made with the SDK (ADR 1320): `app` of a recipe's
//! `[bundle]` names its folder.
//!
//! Everything of such a bundle but the program comes from the project,
//! through the code `dukovo pack` makes one with ([`app_build::stage`]), so
//! that the catalog's holds what a developer's own would: the manifest,
//! the icon, the words, the skills and the files. The recipe says which
//! project, what goes into the program and how it is licensed; what both
//! say is held to be the same ([`problem`]).

use std::path::Path;

use app_build::project::{Defaults, Project};
use app_build::stage::{Stage, stage};

use super::sentence;
use crate::ports::{BundleRecipe, Port, Recipe, RunsWith};
use crate::{Context, Ctx, Result, userspace};

/// Who publishes a bundle whose own files don't say.
const PUBLISHER: &str = "Dukovo catalog";
/// The one crate of this repository that a project names: what else of it
/// an app is made of comes with it.
const DUKUI: &str = "dukui";
/// Where the crates of this repository's programs are.
const CRATES: [&str; 2] = ["userspace/programs", "userspace/programs/dukui"];
/// The tables of a `Cargo.toml` that name crates.
const DEPENDENCIES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// What is wrong with the project that the bundle of `recipe` is made from,
/// in the repository at `root`, if it has one.
pub(crate) fn problem(root: &Path, recipe: &Recipe) -> Option<String> {
    let spec = recipe.bundle.as_ref()?;
    let folder = spec.app.as_ref()?;
    if !recipe.source.tree.contains(folder) {
        return Some(format!("its tree does not name {folder}, the app"));
    }
    let project = match Project::read(&root.join(folder)) {
        Ok(project) => project,
        Err(why) => return Some(format!("{folder}: {why}")),
    };
    let version = match project.version() {
        Ok(version) => version,
        Err(why) => return Some(format!("{folder}: {why}")),
    };
    for (what, theirs, own) in [
        ("ID", project.bundle.id.as_str(), &spec.id),
        ("name", &project.bundle.name, &spec.name),
        ("version", version, &recipe.version),
    ] {
        if theirs != own {
            return Some(format!("its {what} is `{own}`, and that of {folder} is `{theirs}`"));
        }
    }
    if spec.commands != [project.program()] {
        return Some(format!("its one command is `{}`, as {folder} says", project.program()));
    }
    if says_more(spec) {
        return Some(format!(
            "a bundle with `app` says its id, its name, its command and what it links; the rest \
             is in {folder}/bundle.toml"
        ));
    }
    let manifest = root.join(folder).join("Cargo.toml");
    let named = std::fs::read_to_string(&manifest).map_err(|why| why.to_string());
    match named.and_then(|text| text.parse().map_err(|why: toml::de::Error| why.to_string())) {
        Ok(table) => own_crate(root, &table).map(|why| format!("{folder}/Cargo.toml {why}")),
        Err(why) => Some(format!("{folder}/Cargo.toml: {why}")),
    }
}

/// Whether `spec` says of the bundle what its project does.
fn says_more(spec: &BundleRecipe) -> bool {
    spec.description.is_some()
        || spec.runs_with != RunsWith::default()
        || !spec.aliases.is_empty()
        || !spec.programs.is_empty()
        || spec.fonts.is_some()
        || !spec.services.is_empty()
        || !spec.permissions.is_empty()
        || spec.data.is_some()
        || spec.short_name.is_some()
        || spec.arguments_reach_data
        || spec.icon.is_some()
        || !spec.launchers.is_empty()
        || spec.actions.is_some()
        || spec.runtime.is_some()
        || spec.line.is_some()
}

/// What the project's `Cargo.toml` names that a developer outside this
/// repository could not: a crate by its path or its git address, one of
/// this repository that is not published for itself, or another crate in the
/// place of a published one.
fn own_crate(root: &Path, manifest: &toml::Table) -> Option<String> {
    if let Some(key) = ["patch", "replace"].into_iter().find(|key| manifest.contains_key(*key)) {
        return Some(format!("has a [{key}] table, which a project of its own does without"));
    }
    let targets = manifest.get("target").and_then(toml::Value::as_table);
    let targets = targets.into_iter().flat_map(toml::Table::values);
    let places = targets.filter_map(toml::Value::as_table).chain([manifest]);
    let tables = places.flat_map(|place| DEPENDENCIES.iter().filter_map(|key| place.get(*key)));
    tables.filter_map(toml::Value::as_table).flatten().find_map(|(key, krate)| {
        let says = |word: &str| krate.get(word).and_then(toml::Value::as_str);
        if let Some(word) = ["path", "git"].into_iter().find(|word| says(word).is_some()) {
            return Some(format!("names {key} by a {word}, not by its version"));
        }
        let name = says("package").unwrap_or(key);
        let ours = CRATES.iter().any(|crates| root.join(crates).join(name).is_dir());
        (ours && name != DUKUI)
            .then(|| format!("names {name}, a crate of this repository that comes with DukUI"))
    })
}

/// Makes the folder `folder` of the bundle of `port` at `version` from its
/// project `app` and from what its build.sh installed into `built`: the
/// program, and what the project does not have, such as manual pages. Gives
/// the text of its manifest.
///
/// # Errors
///
/// If the app breaks a rule of the bundle build, or a file cannot be read or
/// written.
pub(super) fn make(
    ctx: &Ctx,
    port: &Port,
    app: &str,
    (built, folder): (&Path, &Path),
    version: &str,
) -> Result<String> {
    let recipe = &port.recipe;
    let mut project = Project::read(&ctx.root.join(app))?;
    // The next build of a version has a number of its own (ADR 0595).
    if let Some(cargo) = &mut project.cargo {
        cargo.version = version.to_string();
    }
    let defaults = Defaults {
        publisher: PUBLISHER.into(),
        license: recipe.license.clone(),
        summary: Some(sentence(&recipe.summary)),
    };
    let what = Stage {
        project: &project,
        program: Some(&built.join("bin").join(project.program())),
        icons: &ctx.root.join(userspace::ICONS),
        defaults: &defaults,
        // The SBOM and the licenses are ob's, as every bundle's.
        licenses: None,
    };
    let manifest = stage(&what, folder, &|finding| eprintln!("{finding}"))?;
    let installed = std::fs::read_dir(built).context(|| format!("reading {}", built.display()))?;
    for entry in installed {
        let entry = entry.context(|| format!("reading {}", built.display()))?;
        if entry.file_name() != "bin" {
            crate::ports::copy_tree(ctx, &entry.path(), &folder.join(entry.file_name()))?;
        }
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const GAMES: [&str; 5] = ["meander", "mosaic", "rubble", "suits", "zappers"];

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn recipe_of(port: &str) -> Recipe {
        let file = root().join("ports").join(port).join("recipe.toml");
        toml::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    }

    #[test]
    fn each_game_is_packed_from_its_project_as_a_developer_packs_it() {
        for game in GAMES {
            let recipe = recipe_of(game);
            assert_eq!(problem(&root(), &recipe), None, "{game}");
            // Their recipes and scripts differ in the game alone.
            let first = root().join("ports/meander");
            let script = |port: &Path| std::fs::read(port.join("build.sh")).unwrap();
            assert_eq!(script(&root().join("ports").join(game)), script(&first), "{game}");
            let others = |name: &str, tree: &[String]| {
                let own = format!("userspace/programs/games/{name}");
                tree.iter().filter(|path| **path != own).cloned().collect::<Vec<_>>()
            };
            let of_the_first = recipe_of("meander").source.tree;
            assert_eq!(others(game, &recipe.source.tree), others("meander", &of_the_first));

            let folder = root().join(recipe.bundle.unwrap().app.unwrap());
            let project = Project::read(&folder).unwrap();
            let defaults =
                Defaults { publisher: PUBLISHER.into(), license: recipe.license, summary: None };
            let text = app_build::stage::manifest(&project, &defaults, None, &|finding| {
                eprintln!("{game}: {finding}");
            });
            let manifest = dkv::signed::parse_manifest(text.unwrap().as_bytes()).unwrap();
            let launchers = manifest.launchers();
            let [launcher] = launchers.as_slice() else { panic!("{launchers:?}") };
            assert!(!launcher.keywords.is_empty(), "{game}");
            assert!(manifest.permissions.get("display").is_some(), "{game}");
            assert!(manifest.actions.is_some(), "{game} offers its commands");
            assert_eq!(manifest.terminal, game == "meander");
        }
    }

    /// The version ports patch of a crate is the one a game's lock has, or
    /// Cargo would build the game for Dukovo with the crate as it was
    /// published.
    #[test]
    fn each_games_lock_has_the_crates_that_are_patched_for_dukovo() {
        let version = |text: &str| semver_of(text).expect("a version of three numbers");
        let patched: Vec<(String, (u64, u64, u64))> = {
            let recipe = recipe_of("rust-crates");
            recipe
                .crates
                .iter()
                .map(|krate| (krate.name.clone(), version(&krate.version)))
                .collect()
        };
        assert!(patched.iter().any(|(name, _)| name == "tokio"));
        for game in GAMES {
            let lock = root().join("userspace/programs/games").join(game).join("Cargo.lock");
            let lock: toml::Table = std::fs::read_to_string(lock).unwrap().parse().unwrap();
            for krate in lock["package"].as_array().unwrap() {
                let name = krate["name"].as_str().unwrap();
                let Some(locked) = semver_of(krate["version"].as_str().unwrap()) else { continue };
                let same_line = |other: &(u64, u64, u64)| match locked {
                    (0, minor, _) => (other.0, other.1) == (0, minor),
                    (major, ..) => other.0 == major,
                };
                let mut lines = patched.iter().filter(|(n, v)| n == name && same_line(v));
                let Some((_, patched)) = lines.next() else { continue };
                assert_eq!(
                    locked, *patched,
                    "{game}: `cargo update {name} --precise` brings {name} to the patched version"
                );
            }
        }
    }

    /// A lock that DukUI has outgrown is refused by the port's build, an hour
    /// into CI: here it is told by what each crate's `Cargo.toml` names.
    #[test]
    fn each_games_lock_has_what_the_trees_crates_need() {
        let folder_of = |name: &str| {
            let mut folders = CRATES.iter().map(|place| root().join(place).join(name));
            folders.find(|folder| folder.join("Cargo.toml").exists())
        };
        let mut looked_at = 0;
        for game in GAMES {
            let lock = root().join("userspace/programs/games").join(game).join("Cargo.lock");
            let lock: toml::Table = std::fs::read_to_string(lock).unwrap().parse().unwrap();
            for krate in lock["package"].as_array().unwrap() {
                let name = krate["name"].as_str().unwrap();
                // The game itself is in no such folder, and what comes from
                // crates.io has a source.
                let ours = krate.get("source").is_none().then(|| folder_of(name)).flatten();
                let Some(folder) = ours else { continue };
                let manifest = std::fs::read_to_string(folder.join("Cargo.toml")).unwrap();
                let (always, all) = needs_of(&manifest.parse().unwrap());
                let held = krate.get("dependencies").and_then(toml::Value::as_array);
                let held: BTreeSet<&str> = held
                    .into_iter()
                    .flatten()
                    .filter_map(|need| need.as_str()?.split(' ').next())
                    .collect();
                let missing = always.iter().find(|need| !held.contains(need.as_str()));
                let left_over = held.iter().find(|need| !all.contains(**need));
                assert!(
                    missing.is_none() && left_over.is_none(),
                    "{game}'s Cargo.lock is behind {name} (it lacks {missing:?}, and has \
                     {left_over:?} left over): `cargo metadata` in its folder brings it along"
                );
                looked_at += 1;
            }
        }
        assert!(looked_at > GAMES.len(), "no lock has a crate of the tree");
    }

    /// The crates that a `Cargo.toml` needs in every build, and all it names.
    fn needs_of(manifest: &toml::Table) -> (BTreeSet<String>, BTreeSet<String>) {
        let targets = manifest.get("target").and_then(toml::Value::as_table);
        let tables = targets.into_iter().flat_map(|targets| targets.values());
        let tables = tables.filter_map(toml::Value::as_table).chain([manifest]);
        let (mut always, mut all) = (BTreeSet::new(), BTreeSet::new());
        for table in tables {
            for needs in ["dependencies", "build-dependencies"] {
                let needs = table.get(needs).and_then(toml::Value::as_table);
                for (name, need) in needs.into_iter().flatten() {
                    let name = need.get("package").and_then(toml::Value::as_str).unwrap_or(name);
                    if need.get("optional").and_then(toml::Value::as_bool) != Some(true) {
                        always.insert(name.to_owned());
                    }
                    all.insert(name.to_owned());
                }
            }
        }
        (always, all)
    }

    /// The crates that `ob` patches and DukUI is not built on: windowd's,
    /// nukesh's and those of the programs that share folders.
    const NOT_DUKUI: [&str; 3] = ["reedline", "smb2", "smithay"];

    /// In the tree the games are built with the crates that `ob` patches, as
    /// DukUI's own tests are.
    #[test]
    fn the_games_are_given_every_crate_of_dukui_that_ob_patches() {
        let set = &crate::patched::PROGRAMS;
        let config = root().join("userspace/programs/games/.cargo/config.toml");
        let config: toml::Table = std::fs::read_to_string(config).unwrap().parse().unwrap();
        let given = config["patch"]["crates-io"].as_table().unwrap();
        let list = std::fs::read_to_string(root().join(set.list)).unwrap();
        let list: toml::Table = list.parse().unwrap();
        let mut wanted = vec![("dukui".to_string(), "../dukui/dukui".to_string())];
        for krate in list["crate"].as_array().unwrap() {
            let word = |key: &str| krate[key].as_str().unwrap();
            if !NOT_DUKUI.contains(&word("name")) {
                let folder = format!("../patched/{}-{}", word("name"), word("version"));
                wanted.push((word("name").to_string(), folder));
            }
        }
        wanted.sort();
        let given: Vec<(String, String)> = given
            .iter()
            .map(|(name, krate)| (name.clone(), krate["path"].as_str().unwrap().to_string()))
            .collect();
        assert_eq!(given, wanted);
    }

    fn semver_of(text: &str) -> Option<(u64, u64, u64)> {
        let mut numbers = text.split(['.', '+', '-']).map(|part| part.parse().ok());
        Some((numbers.next()??, numbers.next()??, numbers.next()??))
    }

    #[test]
    fn a_project_names_no_crate_that_only_this_repository_has() {
        let wrong = |text: &str| own_crate(&root(), &text.parse().unwrap());
        for fine in [
            "[dependencies]\ndukui = \"1.0\"\nserde = { version = \"1\", features = [\"std\"] }\n",
            "[dev-dependencies]\ndukui = { version = \"1.0\", features = [\"testing\"] }\n",
        ] {
            assert_eq!(wrong(fine), None, "{fine}");
        }
        for (text, said) in [
            ("[dependencies]\ndukui = { path = \"../dukui\" }\n", "dukui by a path"),
            ("[build-dependencies]\nx = { git = \"https://x.org/x\" }\n", "x by a git"),
            ("[target.'cfg(unix)'.dependencies]\nx = { path = \"x\" }\n", "x by a path"),
            ("[dependencies]\nsysapi = \"1.0\"\n", "names sysapi"),
            ("[dev-dependencies]\nt = { package = \"dukui-tokens\", version = \"1\" }\n", "tokens"),
            ("[patch.crates-io]\ndukui = { path = \"../dukui\" }\n", "a [patch] table"),
        ] {
            let why = wrong(text).unwrap_or_else(|| panic!("{text} was taken"));
            assert!(why.contains(said), "{text}: {why}");
        }
    }

    #[test]
    fn a_recipe_says_what_its_project_says_and_no_more() {
        let refused = |change: &dyn Fn(&mut Recipe)| {
            let mut recipe = recipe_of("suits");
            change(&mut recipe);
            problem(&root(), &recipe).expect("it was taken")
        };
        fn spec(recipe: &mut Recipe) -> &mut BundleRecipe {
            recipe.bundle.as_mut().unwrap()
        }
        assert!(refused(&|recipe| recipe.version = "9.0.0".into()).contains("its version is"));
        assert!(refused(&|recipe| spec(recipe).name = "Suits".into()).contains("its name is"));
        assert!(refused(&|recipe| spec(recipe).id = "org.x.suits".into()).contains("its ID is"));
        assert!(refused(&|recipe| spec(recipe).commands.clear()).contains("command is `suits`"));
        assert!(refused(&|recipe| spec(recipe).icon = Some("a.svg".into())).contains("the rest"));
        assert!(refused(&|recipe| recipe.source.tree.clear()).contains("does not name"));
        let gone = refused(&|recipe| {
            recipe.source.tree.push("nowhere".into());
            spec(recipe).app = Some("nowhere".into());
        });
        assert!(gone.contains("nowhere"), "{gone}");
    }
}
