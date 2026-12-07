// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A recipe of `ob wheels` (ADR 0915): `wheels/<project>/recipe.toml`,
//! one per project of PyPI, with its patches beside it as a port has.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;

/// What builds a project, which the recipe names and `pyproject.toml`
/// must say too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    Setuptools,
    MesonPython,
    Maturin,
    ScikitBuildCore,
    Hatchling,
    FlitCore,
    PoetryCore,
}

impl Backend {
    /// The backend that `pyproject.toml`'s `build-backend` names.
    pub fn named(build_backend: &str) -> Option<Backend> {
        // A module path may be followed by an object: `a.b:c`.
        let module = build_backend.split(':').next().unwrap_or_default().trim();
        Some(match module {
            "setuptools.build_meta" => Backend::Setuptools,
            "mesonpy" => Backend::MesonPython,
            "maturin" => Backend::Maturin,
            "scikit_build_core.build" => Backend::ScikitBuildCore,
            "hatchling.build" => Backend::Hatchling,
            "flit_core.buildapi" => Backend::FlitCore,
            "poetry.core.masonry.api" => Backend::PoetryCore,
            _ => return None,
        })
    }
}

/// Where the project's sdist is.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The sdist's address, on files.pythonhosted.org.
    pub url: String,
    pub sha256: String,
    /// When the sdist was published, in seconds since 1970: the date that
    /// `SOURCE_DATE_EPOCH` gives the build, so that a wheel is the same
    /// file whenever it is built.
    pub epoch: u64,
}

/// Another version of the recipe's project, built from its own sdist with
/// everything else of the recipe: a project that a set of pinned versions
/// needs at a version other than the newest, as Open WebUI's lock names
/// pydantic-core 2.46.4 where the recipe builds 2.50.5.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Also {
    pub version: String,
    /// The lines of Python this version is built for. With neither this nor
    /// `abi3`, the recipe's own are taken.
    #[serde(default)]
    pub pythons: Vec<String>,
    /// The line that builds this version once for the stable ABI.
    #[serde(default)]
    pub abi3: Option<String>,
    pub source: Source,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The project's normalized name (PEP 503): the folder's too.
    pub name: String,
    pub version: String,
    /// SPDX license expression.
    pub license: String,
    /// The text of each `LicenseRef-` license of the expression, which the
    /// SBOM carries as the license's text.
    #[serde(default)]
    pub license_texts: BTreeMap<String, String>,
    pub homepage: String,
    pub source: Source,
    pub backend: Backend,
    /// The backend the sdist keeps in its own tree (`backend-path` in its
    /// `pyproject.toml`, and `build-backend` naming a module of it), which
    /// only calls setuptools' after it has set a few things up: its
    /// `build-backend`, for a recipe whose `backend` is `setuptools`. A
    /// name the sdist does not give is refused, so that no other project is
    /// built by a backend that was not looked at.
    #[serde(default)]
    pub in_tree_backend: Option<String>,
    /// The lines of Python the project is built for, one wheel each.
    #[serde(default)]
    pub pythons: Vec<String>,
    /// For a project that builds once for the stable ABI: the oldest line
    /// of Python the wheel runs on, which builds it.
    #[serde(default)]
    pub abi3: Option<String>,
    /// For a project of Python alone, whose wheel is `py3-none-any` and holds
    /// no compiled file: one that a compiled project needs to run, as cffi
    /// needs pycparser. It is built once, with the first of its lines.
    #[serde(default)]
    pub pure: bool,
    /// The ports whose static libraries it links.
    #[serde(default)]
    pub links: Vec<String>,
    /// Settings of the build, as environment variables. A name that ob sets
    /// for the build itself is refused ([`reserved`]), except the flags,
    /// which follow ob's: `CFLAGS`, `CXXFLAGS` and `LDFLAGS`.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Settings for the backend, each as `python -m build` takes it after
    /// `-C`: `setup-args=-Dallow-noblas=true` gives meson-python's Meson
    /// that option.
    #[serde(default)]
    pub config_settings: Vec<String>,
    /// For a project in Rust whose `Cargo.lock` is not at the top of the
    /// sdist: the folder that has it (`src/_bcrypt`), where its crates are
    /// fetched from.
    #[serde(default = "top")]
    pub crates: String,
    /// Modules the boot test imports.
    pub imports: Vec<String>,
    /// A line of Python that must hold after the imports, in the boot
    /// test.
    #[serde(default)]
    pub smoke: Option<String>,
    /// Further versions of the project, each its own wheel for each of its
    /// lines. [`Recipe::versions`] gives each as a recipe of its own.
    #[serde(default)]
    pub also: Vec<Also>,
}

/// The sdist's top folder, where a package in Rust has its `Cargo.lock`.
fn top() -> String {
    ".".to_string()
}

/// The lines of Python the wheels build for, as the python ports' series.
pub const LINES: &[&str] = &["3.12", "3.15"];

/// Whether `version` is written with the characters of PEP 440's versions
/// alone (letters, digits, `.`, `+`, `!`, `-` and `_`), starts and ends with
/// a letter or a digit, and has no `..`. It is part of the names of the
/// build's files and folders, so it may not lead out of them.
fn version_text(version: &str) -> bool {
    let alphanumeric = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    alphanumeric(version.chars().next())
        && alphanumeric(version.chars().last())
        && !version.contains("..")
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '!' | '-' | '_'))
}

/// Whether the build sets `name` itself, so that a recipe's `env` may not:
/// what makes it the same build everywhere (the search path, the clock,
/// the language, the home folder), what names Dukovo and its toolchain
/// (the compilers, the tools, the target's Python and Rust settings) and
/// what pip and Cargo would take from the build machine. A recipe's own
/// settings, and the flags that follow ob's (`CFLAGS`, `CXXFLAGS`,
/// `LDFLAGS`), are not reserved.
pub fn reserved(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "PATH",
        "HOME",
        "TMPDIR",
        "LANG",
        "TZ",
        "SOURCE_DATE_EPOCH",
        "CC",
        "CXX",
        "CPP",
        "LD",
        "AR",
        "NM",
        "STRIP",
        "RANLIB",
        "READELF",
        "OBJCOPY",
        "LDSHARED",
        "LDCXXSHARED",
    ];
    const PREFIXES: &[&str] = &[
        "DUKOVO_",
        "_PYTHON_",
        "PYO3_",
        "CARGO",
        "RUST",
        "MATURIN_",
        "PYTHON",
        "PIP_",
        "PKG_CONFIG",
        "LC_",
        "LD_",
        "MESON",
        "CMAKE_",
        "CC_",
        "CXX_",
        "AR_",
    ];
    NAMES.contains(&name) || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// What a project's name looks like once normalized.
fn normalized(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether an sdist's address and SHA-256 can be right.
fn source_is_right(source: &Source) -> Result<(), String> {
    let hex = |sum: &str| sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex(&source.sha256) || source.sha256.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err("source.sha256 is not 64 lowercase hexadecimal digits".into());
    }
    if !source.url.starts_with("https://files.pythonhosted.org/") {
        return Err("source.url is not on https://files.pythonhosted.org/".into());
    }
    Ok(())
}

/// Whether the lines a recipe (or one of its versions) names are lines the
/// ports build, each once, and either `pythons` or `abi3`.
fn lines_are_right(
    pythons: &[String],
    abi3: Option<&String>,
    pure: bool,
    links: &[String],
) -> Result<(), String> {
    match (abi3, pythons.is_empty()) {
        (Some(_), false) => return Err("a recipe has pythons or abi3, not both".into()),
        (None, true) => return Err("a recipe needs pythons, or abi3".into()),
        _ => {}
    }
    if pure && (abi3.is_some() || !links.is_empty()) {
        return Err("a pure Python recipe has no abi3 and links no port".into());
    }
    for line in pythons.iter().chain(abi3) {
        if !LINES.contains(&line.as_str()) {
            return Err(format!("`{line}` is no line of Python the ports build ({LINES:?})"));
        }
    }
    let seen: BTreeSet<&String> = pythons.iter().collect();
    if seen.len() != pythons.len() {
        return Err("pythons names a line twice".into());
    }
    Ok(())
}

impl Recipe {
    /// The recipe in `text`, for the project in the folder `folder`.
    ///
    /// # Errors
    ///
    /// If it is not a recipe, or one that cannot build a wheel: a name that
    /// is not the folder's, an sdist whose address or SHA-256 cannot be
    /// right, lines of Python no port builds, or modules that are not
    /// named.
    pub fn parse(text: &str, folder: &str) -> Result<Recipe, String> {
        let recipe: Recipe = toml::from_str(text).map_err(|err| err.to_string())?;
        if !normalized(&recipe.name) || recipe.name != folder {
            return Err(format!(
                "name `{}` is not the project's normalized name, which is its folder's, `{folder}`",
                recipe.name
            ));
        }
        source_is_right(&recipe.source)?;
        lines_are_right(&recipe.pythons, recipe.abi3.as_ref(), recipe.pure, &recipe.links)?;
        let mut versions = BTreeSet::from([recipe.version.as_str()]);
        for also in &recipe.also {
            if !versions.insert(also.version.as_str()) {
                return Err(format!("version {} is named twice", also.version));
            }
            if !version_text(&also.version) {
                return Err(format!(
                    "also version `{}` is not written as PEP 440 writes versions",
                    also.version
                ));
            }
            source_is_right(&also.source)?;
            if !also.pythons.is_empty() || also.abi3.is_some() {
                if recipe.pure {
                    return Err("a pure Python recipe's other versions take its lines".into());
                }
                lines_are_right(&also.pythons, also.abi3.as_ref(), false, &recipe.links)?;
            }
        }
        if let Some(name) = recipe.env.keys().find(|name| reserved(name)) {
            return Err(format!(
                "env sets {name}, which the build sets itself (only CFLAGS, CXXFLAGS and \
                 LDFLAGS, which follow the build's, and names of the project's own may be set)"
            ));
        }
        if recipe.config_settings.iter().any(|setting| !setting.contains('=')) {
            return Err("config_settings are `name=value`, as python -m build takes them".into());
        }
        let crates = Path::new(&recipe.crates);
        if crates.is_absolute()
            || crates.components().any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err("crates is a folder inside the sdist".into());
        }
        if recipe.crates != "." && recipe.backend != Backend::Maturin {
            return Err("crates is for a package in Rust, which maturin builds".into());
        }
        if recipe.imports.is_empty() {
            return Err("imports names no module for the boot test".into());
        }
        if recipe.license.trim().is_empty() {
            return Err("license cannot be empty".into());
        }
        for id in
            recipe.license.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
        {
            if id.starts_with("LicenseRef-") && !recipe.license_texts.contains_key(id) {
                return Err(format!("license names {id}, and license_texts has no text for it"));
            }
        }
        if recipe.in_tree_backend.is_some() && recipe.backend != Backend::Setuptools {
            return Err("in_tree_backend is for a recipe whose backend is setuptools".into());
        }
        if !version_text(&recipe.version) {
            return Err(format!(
                "version `{}` is not written as PEP 440 writes versions",
                recipe.version
            ));
        }
        if recipe.smoke.as_deref().is_some_and(|line| line.contains('\n')) {
            return Err("smoke is one line".into());
        }
        Ok(recipe)
    }

    /// Reads the recipe in `dir`.
    ///
    /// # Errors
    ///
    /// If the file is missing or [`Recipe::parse`] refuses it.
    pub fn read(dir: &Path) -> Result<Recipe, String> {
        let file = dir.join("recipe.toml");
        let text = std::fs::read_to_string(&file)
            .map_err(|err| format!("reading {}: {err}", file.display()))?;
        let folder = dir.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        Recipe::parse(&text, folder).map_err(|err| format!("{}: {err}", file.display()))
    }

    /// The recipe as one recipe for each version it builds: itself, then each
    /// of its `also` versions with that version's sdist and lines (the
    /// recipe's own when it names none) and everything else the same.
    pub fn versions(&self) -> Vec<Recipe> {
        let mut found = vec![Recipe { also: Vec::new(), ..self.clone() }];
        for also in &self.also {
            let own_lines = !also.pythons.is_empty() || also.abi3.is_some();
            found.push(Recipe {
                version: also.version.clone(),
                source: also.source.clone(),
                pythons: if own_lines { also.pythons.clone() } else { self.pythons.clone() },
                abi3: if own_lines { also.abi3.clone() } else { self.abi3.clone() },
                also: Vec::new(),
                ..self.clone()
            });
        }
        found
    }

    /// The lines of Python it is built with: its own, or the one that
    /// builds an abi3 wheel.
    pub fn built_with(&self) -> Vec<&str> {
        match &self.abi3 {
            Some(line) => vec![line.as_str()],
            // One wheel of Python alone serves every line.
            None if self.pure => self.pythons.iter().take(1).map(String::as_str).collect(),
            None => self.pythons.iter().map(String::as_str).collect(),
        }
    }
}

/// The tag of a wheel of Python alone.
pub const PURE_TAG: &str = "py3-none-any";

/// The wheel tag of a build: `cp312-cp312-dukovo_1_0_x86_64`, or
/// `cp312-abi3-` for the stable ABI of that line, or [`PURE_TAG`].
pub fn wheel_tag(line: &str, abi3: bool, pure: bool, platform: &str) -> Result<String, String> {
    if pure {
        return Ok(PURE_TAG.to_string());
    }
    let (major, minor) =
        line.split_once('.').ok_or_else(|| format!("`{line}` is not a line of Python"))?;
    if major != "3" || minor.is_empty() || !minor.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("`{line}` is not a line of Python 3"));
    }
    let python = format!("cp3{minor}");
    let abi = if abi3 { "abi3".to_string() } else { python.clone() };
    Ok(format!("{python}-{abi}-{platform}"))
}

/// A project's name and version as a wheel's file name and its
/// `.dist-info` folder write them (PEP 427): the name with its dashes and
/// dots as underscores, and the version with its dashes as underscores.
fn escaped(name: &str, version: &str) -> String {
    let name: String = name.chars().map(|c| if matches!(c, '-' | '.') { '_' } else { c }).collect();
    format!("{name}-{}", version.replace('-', "_"))
}

/// The file name of a wheel (PEP 427): the escaped name and version, and
/// the tag.
pub fn wheel_file(name: &str, version: &str, tag: &str) -> String {
    format!("{}-{tag}.whl", escaped(name, version))
}

/// The `.dist-info` folder of a wheel: the escaped name and version.
pub fn dist_info(name: &str, version: &str) -> String {
    format!("{}.dist-info", escaped(name, version))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "2e9ad7dd851bf45fab9f75cbff4cb493fee9979e8d8c7c9c3ee119022518edd6";

    fn text(extra: &str) -> String {
        format!(
            "name = \"markupsafe\"\nversion = \"3.0.4\"\nlicense = \"BSD-3-Clause\"\n\
             homepage = \"https://palletsprojects.com\"\nbackend = \"setuptools\"\n\
             pythons = [\"3.12\", \"3.15\"]\nimports = [\"markupsafe\"]\n{extra}\n\
             [source]\nurl = \"https://files.pythonhosted.org/packages/x/markupsafe-3.0.4.tar.gz\"\n\
             sha256 = \"{SUM}\"\nepoch = 1759000000\n"
        )
    }

    fn parse(text: &str) -> Result<Recipe, String> {
        Recipe::parse(text, "markupsafe")
    }

    #[test]
    fn a_license_that_is_no_spdx_license_needs_its_text() {
        let with = |license: &str, extra: &str| {
            parse(
                &text(extra)
                    .replace("license = \"BSD-3-Clause\"", &format!("license = \"{license}\"")),
            )
        };
        assert!(with("LGPL-3.0-or-later AND LicenseRef-x", "").is_err());
        let texts = "license_texts = { \"LicenseRef-x\" = \"Its text.\" }";
        assert!(with("LGPL-3.0-or-later AND LicenseRef-x", texts).is_ok());
    }

    #[test]
    fn a_recipe_parses() {
        let recipe =
            parse(&text("links = [\"libffi\"]\nenv = { A = \"1\" }\nsmoke = \"1 == 1\"")).unwrap();
        assert_eq!(recipe.backend, Backend::Setuptools);
        assert_eq!(recipe.built_with(), ["3.12", "3.15"]);
        assert_eq!(recipe.links, ["libffi"]);
        assert_eq!(recipe.env["A"], "1");
        assert_eq!(recipe.source.epoch, 1_759_000_000);
    }

    #[test]
    fn what_cannot_build_a_wheel_is_refused() {
        let bad = |from: &str, to: &str, why: &str| {
            let err = parse(&text("").replace(from, to)).unwrap_err();
            assert!(err.contains(why), "{err}");
        };
        bad("backend = \"setuptools\"", "backend = \"cmake\"", "unknown variant");
        bad("name = \"markupsafe\"", "name = \"MarkupSafe\"", "normalized name");
        bad(SUM, &SUM[1..], "64 lowercase");
        bad(SUM, &SUM.to_uppercase(), "64 lowercase");
        bad("https://files.pythonhosted.org/", "http://example.org/", "pythonhosted");
        bad("pythons = [\"3.12\", \"3.15\"]", "pythons = [\"3.11\"]", "no line of Python");
        bad("pythons = [\"3.12\", \"3.15\"]", "pythons = [\"3.12\", \"3.12\"]", "twice");
        bad("pythons = [\"3.12\", \"3.15\"]", "", "pythons, or abi3");
        bad("pythons = [\"3.12\", \"3.15\"]", "pythons = [\"3.15\"]\nabi3 = \"3.12\"", "not both");
        bad("imports = [\"markupsafe\"]", "imports = []", "imports");
        bad("pythons = [\"3.12\", \"3.15\"]", "pythons = [\"3.12\", \"3.15\", \"3.12\"]", "twice");
        for version in ["", "../3.0.4", "3.0.4/x", "3..0", ".3", "3.0.", "3.0 4", "3.0\\n4", "-1"] {
            bad("version = \"3.0.4\"", &format!("version = \"{version}\""), "PEP 440");
        }
        for name in ["PATH", "SOURCE_DATE_EPOCH", "CC", "PIP_NO_INDEX", "DUKOVO_CROSS", "PYO3_X"] {
            let err = parse(&text(&format!("env = {{ {name} = \"x\" }}"))).unwrap_err();
            assert!(err.contains(name), "{err}");
        }
        for name in ["CARGO_HOME", "_PYTHON_HOST_PLATFORM", "PYTHONHASHSEED", "LANG", "TZ", "HOME"]
        {
            assert!(parse(&text(&format!("env = {{ {name} = \"x\" }}"))).is_err(), "{name}");
        }
        assert!(
            parse(&text("env = { CFLAGS = \"-O3\", LDFLAGS = \"-lm\", NPY_X = \"1\" }")).is_ok()
        );
        assert!(parse(&text("config_settings = [\"setup-args=-Dx=1\"]")).is_ok());
        assert!(parse(&text("config_settings = [\"setup-args\"]")).is_err());
        assert!(parse(&text("smoke = \"a\\nb\"")).is_err());
        assert!(parse(&text("crates = \"src/_x\"")).unwrap_err().contains("maturin"));
        let rust = |extra: &str| text(extra).replace("\"setuptools\"", "\"maturin\"");
        assert_eq!(parse(&rust("crates = \"src/_x\"")).unwrap().crates, "src/_x");
        assert_eq!(parse(&rust("")).unwrap().crates, ".");
        assert!(parse(&rust("crates = \"../x\"")).is_err());
        assert!(parse(&rust("crates = \"/x\"")).is_err());
        assert!(parse(&text("colour = \"red\"")).is_err());
        assert!(Recipe::parse(&text(""), "other").is_err());
        assert!(parse(&text("pure = true\nlinks = [\"libffi\"]")).is_err());
        assert!(parse(&text("pure = true")).unwrap().pure);
        let abi3 = text("").replace("pythons = [\"3.12\", \"3.15\"]", "abi3 = \"3.12\"");
        assert_eq!(parse(&abi3).unwrap().built_with(), ["3.12"]);
    }

    #[test]
    fn other_versions_of_a_project_are_recipes_of_their_own() {
        let also = |lines: &str| {
            format!(
                "[[also]]\nversion = \"3.0.3\"\n{lines}\nsource = {{ url = \
                 \"https://files.pythonhosted.org/packages/y/markupsafe-3.0.3.tar.gz\", \
                 sha256 = \"{}\", epoch = 1758000000 }}\n",
                "a".repeat(64)
            )
        };
        // The recipe's own `[source]` table follows the keys that come first,
        // so the other versions go after the sdist's table.
        let with = |lines: &str| format!("{}\n{}", text(""), also(lines));
        let recipe = parse(&with("pythons = [\"3.12\"]")).unwrap();
        let all = recipe.versions();
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].version.as_str(), all[0].built_with()), ("3.0.4", vec!["3.12", "3.15"]));
        assert_eq!((all[1].version.as_str(), all[1].built_with()), ("3.0.3", vec!["3.12"]));
        assert!(all[1].source.url.ends_with("markupsafe-3.0.3.tar.gz"));
        assert_eq!(all[1].source.epoch, 1_758_000_000);
        assert_eq!(all[1].name, "markupsafe");
        assert!(all.iter().all(|one| one.also.is_empty()));
        // With no lines of its own a version takes the recipe's.
        assert_eq!(parse(&with("")).unwrap().versions()[1].built_with(), ["3.12", "3.15"]);
        let stable = parse(&with("abi3 = \"3.15\"")).unwrap().versions();
        assert_eq!(stable[1].built_with(), ["3.15"]);
        assert!(stable[1].abi3.is_some() && stable[0].abi3.is_none());
        // A recipe with none is its own only version.
        assert_eq!(parse(&text("")).unwrap().versions().len(), 1);
    }

    #[test]
    fn what_cannot_be_another_version_is_refused() {
        let also = |version: &str, sum: &str, extra: &str| {
            format!(
                "{}\n[[also]]\nversion = \"{version}\"\n{extra}\nsource = {{ url = \
                 \"https://files.pythonhosted.org/x.tar.gz\", sha256 = \"{sum}\", \
                 epoch = 1 }}\n",
                text("")
            )
        };
        let sum = "a".repeat(64);
        assert!(parse(&also("3.0.3", &sum, "")).is_ok());
        let err = parse(&also("3.0.4", &sum, "")).unwrap_err();
        assert!(err.contains("named twice"), "{err}");
        let twice = format!(
            "{}\n[[also]]\nversion = \"3.0.3\"\nsource = {{ url = \
            \"https://files.pythonhosted.org/x.tar.gz\", sha256 = \"{sum}\", epoch = 1 }}\n",
            also("3.0.3", &sum, "")
        );
        assert!(parse(&twice).unwrap_err().contains("named twice"));
        let err = parse(&also("../3", &sum, "")).unwrap_err();
        assert!(err.contains("PEP 440"), "{err}");
        let err = parse(&also("3.0.3", &sum[1..], "")).unwrap_err();
        assert!(err.contains("64 lowercase"), "{err}");
        let err = parse(&also("3.0.3", &sum, "pythons = [\"3.11\"]")).unwrap_err();
        assert!(err.contains("no line of Python"), "{err}");
        let err = parse(&also("3.0.3", &sum, "pythons = [\"3.12\"]\nabi3 = \"3.12\"")).unwrap_err();
        assert!(err.contains("not both"), "{err}");
        assert!(parse(&also("3.0.3", &sum, "colour = \"red\"")).is_err());
        let pure = text("pure = true");
        let pure = format!(
            "{pure}\n[[also]]\nversion = \"3.0.3\"\npythons = [\"3.12\"]\n\
            source = {{ url = \"https://files.pythonhosted.org/x.tar.gz\", sha256 = \"{sum}\", epoch = 1 }}\n"
        );
        assert!(parse(&pure).unwrap_err().contains("pure"));
    }

    #[test]
    fn the_backend_is_the_one_pyproject_names() {
        for (name, backend) in [
            ("setuptools.build_meta", Backend::Setuptools),
            ("mesonpy", Backend::MesonPython),
            ("maturin", Backend::Maturin),
            ("scikit_build_core.build", Backend::ScikitBuildCore),
            ("hatchling.build", Backend::Hatchling),
            ("flit_core.buildapi", Backend::FlitCore),
        ] {
            assert_eq!(Backend::named(name), Some(backend));
        }
        assert_eq!(Backend::named("pdm.backend"), None);
        // The backends that sdists keep in their own trees are named by the
        // recipes that build them, never by this list.
        assert_eq!(Backend::named("backend"), None);
        assert_eq!(Backend::named("cython_backend"), None);
    }

    #[test]
    fn wheels_are_named_and_tagged_for_dukovo() {
        let platform = "dukovo_1_0_x86_64";
        assert_eq!(
            wheel_tag("3.12", false, false, platform).unwrap(),
            "cp312-cp312-dukovo_1_0_x86_64"
        );
        assert_eq!(
            wheel_tag("3.15", false, false, platform).unwrap(),
            "cp315-cp315-dukovo_1_0_x86_64"
        );
        assert_eq!(
            wheel_tag("3.12", true, false, platform).unwrap(),
            "cp312-abi3-dukovo_1_0_x86_64"
        );
        assert!(wheel_tag("3", false, false, platform).is_err());
        assert!(wheel_tag("2.7", false, false, platform).is_err());
        assert_eq!(wheel_tag("3.15", false, true, platform).unwrap(), "py3-none-any");
        assert_eq!(
            wheel_file("pydantic-core", "2.4.0", "cp312-abi3-dukovo_1_0_x86_64"),
            "pydantic_core-2.4.0-cp312-abi3-dukovo_1_0_x86_64.whl"
        );
        assert_eq!(dist_info("pydantic-core", "2.4.0"), "pydantic_core-2.4.0.dist-info");
        for version in ["3.0.4", "1!2.0", "1.0+local.7", "2.0rc1", "1.0.post1_x"] {
            let recipe = parse(&text("").replace("3.0.4", version)).unwrap();
            assert_eq!(recipe.version, version);
        }
    }
}
