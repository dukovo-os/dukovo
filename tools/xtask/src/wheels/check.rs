// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a wheel for Dukovo may link (ADR 0913's policy, kept as data in
//! `policy/dukovo_1_0.toml`), checked as a pure function over the facts of
//! each ELF file in the wheel, which [`loaded`] reads from the file itself
//! as the dynamic linker does.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use crate::elf::loaded;

/// The policy of one platform tag, from its file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// The tag of the wheels it is for.
    pub tag: String,
    /// The libraries a file may list as needed besides its wheel's own.
    pub needed: Vec<String>,
    /// Where each library's file is, under `out/`.
    pub libraries: BTreeMap<String, String>,
    /// The symbols each library defines, by its name: read from the files
    /// above by [`Policy::with_exports`], and not part of the file.
    #[serde(skip)]
    pub exports: BTreeMap<String, BTreeSet<String>>,
}

/// The policy of Dukovo 1.x's wheels.
pub const DUKOVO_1_0: &str = include_str!("policy/dukovo_1_0.toml");

impl Policy {
    /// The policy `text` says, without the libraries' symbols.
    ///
    /// # Errors
    ///
    /// If it is not a policy, or lists a library as allowed that it does
    /// not say where to read.
    pub fn parse(text: &str) -> Result<Policy, String> {
        let policy: Policy = toml::from_str(text).map_err(|err| format!("policy: {err}"))?;
        if let Some(name) = policy.needed.iter().find(|name| !policy.libraries.contains_key(*name))
        {
            return Err(format!(
                "policy: {name} may be needed but has no file to read its symbols"
            ));
        }
        Ok(policy)
    }

    /// The policy with the symbols each library defines, `read` giving
    /// them for the path the policy names.
    ///
    /// # Errors
    ///
    /// What `read` says, for the first library it fails on.
    pub fn with_exports(
        mut self,
        mut read: impl FnMut(&str, &str) -> Result<BTreeSet<String>, String>,
    ) -> Result<Policy, String> {
        for (name, path) in &self.libraries {
            self.exports.insert(name.clone(), read(name, path)?);
        }
        Ok(self)
    }
}

/// What python3 exports, for the line of Python a wheel is built for.
#[derive(Debug, Default)]
pub struct PythonExports {
    /// Every symbol the interpreter's program defines for others, of which
    /// a module may use Python's own ([`of_python`]).
    pub all: BTreeSet<String>,
    /// The names of the stable ABI of the version an abi3 wheel is tagged
    /// for (CPython's `Misc/stable_abi.toml`).
    pub stable: BTreeSet<String>,
}

/// What a wheel is, besides its files, to the check.
#[derive(Debug, Default)]
pub struct Subject {
    /// The folders of the wheel's own libraries: `<project>.libs`, at the
    /// top of the wheel.
    pub libs_dirs: Vec<String>,
    /// Whether the wheel is tagged `abi3`.
    pub abi3: bool,
}

/// The facts the check needs of one ELF file of a wheel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElfFacts {
    /// Its path in the wheel.
    pub path: String,
    /// Its `DT_NEEDED` entries.
    pub needed: Vec<String>,
    /// The folders of its `DT_RPATH` and `DT_RUNPATH`, each as written.
    pub run_path: Vec<String>,
    /// The symbols it defines for others to use.
    pub defined: Vec<String>,
    /// The symbols it uses and does not define, and does not say are weak.
    pub undefined: Vec<String>,
    /// Whether it is a program, not a library.
    pub program: bool,
    /// Whether it asks for an executable stack (or says nothing of one).
    pub exec_stack: bool,
    /// Whether a segment of it is both writable and executable.
    pub wx_segment: bool,
    /// Whether it needs the loader to write into its code (`DT_TEXTREL`).
    pub textrel: bool,
}

/// The facts of the ELF file `bytes`, at `path` in its wheel.
///
/// # Errors
///
/// If it is not a shared object for x86-64 that [`loaded::read`] reads
/// whole, or has no dynamic segment.
pub fn facts(path: &str, bytes: &[u8]) -> Result<ElfFacts, String> {
    let file = loaded::read(bytes)?;
    if !file.dynamic {
        return Err("it has no dynamic segment, as a shared library has".into());
    }
    let names = |which: fn(&loaded::Symbol) -> bool| -> Vec<String> {
        let set: BTreeSet<&str> =
            file.symbols.iter().filter(|s| which(s)).map(|s| s.name.as_str()).collect();
        set.into_iter().map(str::to_string).collect()
    };
    Ok(ElfFacts {
        path: path.to_string(),
        defined: names(loaded::Symbol::exported),
        undefined: names(loaded::Symbol::needed),
        needed: file.needed,
        run_path: file.run_path,
        program: file.program,
        exec_stack: file.exec_stack,
        wx_segment: file.wx_segment,
        textrel: file.textrel,
    })
}

/// The symbols that the shared object or program `bytes` defines for
/// others to use: a library's of the policy, or python3's.
///
/// # Errors
///
/// If [`loaded::read`] cannot read it.
pub fn exports(bytes: &[u8]) -> Result<BTreeSet<String>, String> {
    let file = loaded::read(bytes)?;
    Ok(file.symbols.into_iter().filter(loaded::Symbol::exported).map(|s| s.name).collect())
}

/// Whether `symbol` is one of Python's own, which a module may take from
/// the interpreter: its name starts with `Py` or `_Py`. python3 defines
/// thousands of others, those of the libraries linked into it (OpenSSL,
/// zlib, SQLite), which are not Python's to offer.
pub fn of_python(symbol: &str) -> bool {
    symbol.starts_with("Py") || symbol.starts_with("_Py")
}

/// The rule that a file broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// A compiled file whose name is not a shared library's.
    Name,
    /// A compiled file in a folder of the wheel's `.data` that pip does not
    /// install as a package's files.
    Data,
    /// A program, where a shared library belongs.
    Program,
    /// A needed library the policy does not allow.
    Needed,
    /// A run path that is not `$ORIGIN`-relative into the wheel's own
    /// libraries.
    RunPath,
    /// An undefined symbol no library the file may use defines.
    Symbol,
    /// A symbol of the interpreter that is not in the stable ABI, in an
    /// abi3 wheel.
    StableAbi,
    /// An executable stack.
    ExecStack,
    /// A segment that is writable and executable.
    WxSegment,
    /// `DT_TEXTREL`.
    Textrel,
}

impl Rule {
    fn says(self) -> &'static str {
        match self {
            Rule::Name => "is a compiled file whose name does not end in .so",
            Rule::Data => "is a compiled file in a .data folder other than purelib and platlib",
            Rule::Program => "is a program, not a shared library",
            Rule::Needed => "needs a library the platform does not have",
            Rule::RunPath => "has a run path outside the wheel's own libraries",
            Rule::Symbol => "uses a symbol that no library it needs defines",
            Rule::StableAbi => "uses a symbol of Python that is not in the stable ABI",
            Rule::ExecStack => "asks for an executable stack",
            Rule::WxSegment => "has a segment that is writable and executable",
            Rule::Textrel => "needs the loader to write into its code (DT_TEXTREL)",
        }
    }
}

/// A file that breaks a rule, and what in it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breach {
    pub file: String,
    pub rule: Rule,
    /// The library, run path or symbol; empty for a rule about the file.
    pub name: String,
}

impl fmt::Display for Breach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.rule.says())?;
        if self.name.is_empty() { Ok(()) } else { write!(f, ": {}", self.name) }
    }
}

/// Where the file at `path` in a wheel is once pip installs it, as a path
/// under site-packages: where it is in the wheel, but for a file of the
/// wheel's `.data` folder's `purelib` or `platlib`, which go to the top.
/// `None` for a file of the `.data` folder's others (`scripts`, `headers`,
/// `data`), which go elsewhere.
// pip compares the names as they are, and so does this.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn installed_path(path: &str) -> Option<&str> {
    match path.split_once('/') {
        Some((top, rest)) if top.ends_with(".data") => {
            let (folder, rest) = rest.split_once('/')?;
            matches!(folder, "purelib" | "platlib").then_some(rest)
        }
        _ => Some(path),
    }
}

/// Whether `name`, a file's name, is a shared library's: it ends in `.so`,
/// or, in the wheel's own libraries, in `.so` and a version (`.so.1.2`).
// Python and the loader compare the names as they are, and so does this.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn library_name(name: &str, in_own_libraries: bool) -> bool {
    if name.ends_with(".so") {
        return true;
    }
    in_own_libraries
        && name.split_once(".so.").is_some_and(|(stem, version)| {
            !stem.is_empty()
                && version
                    .split('.')
                    .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// The folder a run path entry names for the file at `file`, as installed,
/// or `None` if it is not `$ORIGIN`-relative or leaves site-packages.
fn run_path_folder(file: &str, entry: &str) -> Option<String> {
    let rest = entry.strip_prefix("$ORIGIN").or_else(|| entry.strip_prefix("${ORIGIN}"))?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Whether the folder `folder` is one of the wheel's own libraries', or in
/// one.
fn in_libs(folder: &str, subject: &Subject) -> bool {
    let top = folder.split('/').next().unwrap_or_default();
    subject.libs_dirs.iter().any(|dir| dir == top)
}

/// The breaches of the policy among `files`, the compiled files of one
/// wheel, in the order of the files.
pub fn check_wheel(
    files: &[ElfFacts],
    policy: &Policy,
    python: &PythonExports,
    subject: &Subject,
) -> Vec<Breach> {
    // Where each file is once installed; a file pip puts elsewhere is
    // taken where it is in the wheel, as it breaks a rule anyway.
    let place = |file: &ElfFacts| installed_path(&file.path).unwrap_or(&file.path).to_string();
    let mut breaches = Vec::new();
    for file in files {
        let mut breach = |rule, name: &str| {
            breaches.push(Breach { file: file.path.clone(), rule, name: name.to_string() });
        };
        let here = place(file);
        let (folder, base) = here.rsplit_once('/').unwrap_or(("", &here));
        if !library_name(base, in_libs(folder, subject)) {
            breach(Rule::Name, "");
        }
        if installed_path(&file.path).is_none() {
            breach(Rule::Data, "");
        }
        if file.program {
            breach(Rule::Program, "");
        }
        // The folders its run path reaches in the wheel.
        let mut reached = Vec::new();
        for entry in &file.run_path {
            match run_path_folder(&here, entry) {
                Some(folder) if in_libs(&folder, subject) => reached.push(folder),
                _ => breach(Rule::RunPath, entry),
            }
        }
        // The libraries of the wheel it can load: files of those folders
        // that it names.
        let own = |name: &str| -> Option<&ElfFacts> {
            files.iter().find(|other| {
                let there = place(other);
                let (folder, base) = there.rsplit_once('/').unwrap_or(("", &there));
                base == name && reached.iter().any(|dir| dir == folder)
            })
        };
        let mut libraries: Vec<&BTreeSet<String>> = Vec::new();
        let mut own_defined: Vec<&ElfFacts> = Vec::new();
        for name in &file.needed {
            if policy.needed.contains(name) {
                match policy.exports.get(name) {
                    Some(symbols) => libraries.push(symbols),
                    None => breach(Rule::Needed, name),
                }
            } else if let Some(other) = own(name) {
                own_defined.push(other);
            } else {
                breach(Rule::Needed, name);
            }
        }
        for symbol in &file.undefined {
            let in_library = libraries.iter().any(|symbols| symbols.contains(symbol))
                || own_defined.iter().any(|other| other.defined.contains(symbol));
            let in_python = of_python(symbol)
                && if subject.abi3 {
                    python.stable.contains(symbol)
                } else {
                    python.all.contains(symbol)
                };
            if in_library || in_python {
                continue;
            }
            if subject.abi3 && of_python(symbol) && python.all.contains(symbol) {
                breach(Rule::StableAbi, symbol);
            } else {
                breach(Rule::Symbol, symbol);
            }
        }
        if file.exec_stack {
            breach(Rule::ExecStack, "");
        }
        if file.wx_segment {
            breach(Rule::WxSegment, "");
        }
        if file.textrel {
            breach(Rule::Textrel, "");
        }
    }
    breaches
}

/// The names of the stable ABI of Python `version` (`3.12`) that
/// `Misc/stable_abi.toml` lists: functions and data added by then. The
/// file keeps them in tables named for what they are.
///
/// # Errors
///
/// If the text is not that file's, or a version in it is not one.
pub fn stable_abi(text: &str, version: &str) -> Result<BTreeSet<String>, String> {
    let minor = |version: &str| -> Result<u32, String> {
        let (major, minor) =
            version.split_once('.').ok_or_else(|| format!("`{version}` is no Python version"))?;
        if major != "3" {
            return Err(format!("`{version}` is no Python 3 version"));
        }
        minor.parse().map_err(|_| format!("`{version}` is no Python version"))
    };
    let wanted = minor(version)?;
    let table: toml::Table =
        toml::from_str(text).map_err(|err| format!("stable_abi.toml: {err}"))?;
    let mut names = BTreeSet::new();
    for kind in ["function", "data"] {
        let Some(entries) = table.get(kind).and_then(toml::Value::as_table) else {
            return Err(format!("stable_abi.toml has no [{kind}] tables"));
        };
        for (name, entry) in entries {
            let added = entry
                .get("added")
                .and_then(toml::Value::as_str)
                // Without a version, an entry is of the first stable ABI.
                .map_or(Ok(2), minor)?;
            if added <= wanted {
                names.insert(name.clone());
            }
        }
    }
    Ok(names)
}

/// The `libs` folder name of a distribution: `<name>.libs`, with the
/// name as the wheel's file spells it.
pub fn libs_dirs(project: &str) -> Vec<String> {
    let underscored = project.replace(['-', '.'], "_");
    let mut dirs = vec![format!("{underscored}.libs")];
    if project != underscored {
        dirs.push(format!("{project}.libs"));
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf::loaded::tests::Fixture;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    fn policy() -> Policy {
        let mut policy = Policy::parse(DUKOVO_1_0).unwrap();
        policy.exports.insert("libc.so".into(), set(&["strlen", "malloc", "free"]));
        policy.exports.insert("libc++.so.1".into(), set(&["_Znwm", "__cxa_throw"]));
        policy
    }

    fn python() -> PythonExports {
        PythonExports {
            all: set(&["PyModule_Create2", "PyLong_FromLong", "_PyObject_GC_New"]),
            stable: set(&["PyModule_Create2", "PyLong_FromLong"]),
        }
    }

    fn good() -> ElfFacts {
        ElfFacts {
            path: "m/_x.cpython-315-x86_64-radix.so".into(),
            needed: vec!["libc.so".into()],
            undefined: vec!["strlen".into(), "PyModule_Create2".into()],
            ..ElfFacts::default()
        }
    }

    fn subject() -> Subject {
        Subject { libs_dirs: libs_dirs("m"), abi3: false }
    }

    fn rules(files: &[ElfFacts], subject: &Subject) -> Vec<(Rule, String)> {
        check_wheel(files, &policy(), &python(), subject)
            .into_iter()
            .map(|breach| (breach.rule, breach.name))
            .collect()
    }

    #[test]
    fn the_policy_file_is_a_policy_that_names_a_file_for_each_library() {
        let policy = Policy::parse(DUKOVO_1_0).unwrap();
        assert_eq!(policy.tag, "dukovo_1_0_x86_64");
        assert_eq!(policy.needed, ["libc.so", "libc++.so.1"]);
        assert!(Policy::parse("tag = \"x\"\nneeded = [\"libz.so\"]\n[libraries]\n").is_err());
        assert!(Policy::parse("tag = \"x\"\nneeded = []\nlibraries = {}\nmore = 1\n").is_err());
    }

    #[test]
    fn a_file_that_follows_the_policy_has_no_breach() {
        assert_eq!(rules(&[good()], &subject()), []);
        // C++, with the runtime the system keeps.
        let mut cxx = good();
        cxx.needed.push("libc++.so.1".into());
        cxx.undefined.push("_Znwm".into());
        assert_eq!(rules(&[cxx], &subject()), []);
    }

    #[test]
    fn a_needed_library_the_platform_lacks_is_a_breach() {
        let mut file = good();
        file.needed.push("libz.so.1".into());
        file.needed.push("libgcc_s.so.1".into());
        assert_eq!(
            rules(&[file], &subject()),
            [(Rule::Needed, "libz.so.1".to_string()), (Rule::Needed, "libgcc_s.so.1".to_string())]
        );
    }

    #[test]
    fn a_symbol_in_no_library_it_needs_is_a_breach() {
        let mut file = good();
        file.undefined.extend(["nothere".to_string(), "_Znwm".to_string()]);
        // _Znwm is libc++'s, which the file does not list as needed.
        assert_eq!(
            rules(&[file], &subject()),
            [(Rule::Symbol, "nothere".to_string()), (Rule::Symbol, "_Znwm".to_string())]
        );
        // The interpreter's own, beyond the stable ABI, are fine for a
        // wheel of one version of Python.
        let mut file = good();
        file.undefined.push("_PyObject_GC_New".into());
        assert_eq!(rules(&[file], &subject()), []);
    }

    #[test]
    fn an_abi3_wheel_may_use_the_stable_abi_alone() {
        let mut file = good();
        file.undefined.push("_PyObject_GC_New".into());
        let abi3 = Subject { abi3: true, ..subject() };
        assert_eq!(rules(&[file.clone()], &abi3), [(Rule::StableAbi, "_PyObject_GC_New".into())]);
        file.undefined = vec!["PyLong_FromLong".into(), "made_up".into()];
        assert_eq!(rules(&[file], &abi3), [(Rule::Symbol, "made_up".into())]);
    }

    #[test]
    fn a_run_path_reaches_only_the_wheels_own_libraries() {
        let mut file = good();
        file.path = "m/sub/_x.so".into();
        for (entry, fine) in [
            ("$ORIGIN/../../m.libs", true),
            ("$ORIGIN/../../m.libs/deeper", true),
            ("${ORIGIN}/../../m.libs", true),
            ("/usr/lib", false),
            ("$ORIGIN", false),
            ("$ORIGIN/../../other.libs", false),
            ("$ORIGIN/../../../x/m.libs", false),
            ("$ORIGINAL/m.libs", false),
            ("lib", false),
        ] {
            file.run_path = vec![entry.to_string()];
            let found = rules(&[file.clone()], &subject());
            assert_eq!(found.is_empty(), fine, "{entry}: {found:?}");
        }
    }

    #[test]
    fn a_library_of_the_wheel_counts_when_the_run_path_reaches_it() {
        let mut module = good();
        module.path = "m/_x.so".into();
        module.needed.push("libfoo.so.1".into());
        module.run_path = vec!["$ORIGIN/../m.libs".into()];
        module.undefined.push("foo".into());
        let lib = ElfFacts {
            path: "m.libs/libfoo.so.1".into(),
            needed: vec!["libc.so".into()],
            defined: vec!["foo".into()],
            undefined: vec!["malloc".into()],
            ..ElfFacts::default()
        };
        assert_eq!(rules(&[module.clone(), lib.clone()], &subject()), []);
        // No run path to it, as the loader would not find it.
        module.run_path.clear();
        assert_eq!(
            rules(&[module.clone(), lib.clone()], &subject()),
            [(Rule::Needed, "libfoo.so.1".to_string()), (Rule::Symbol, "foo".to_string())]
        );
        // A library the module needs that the wheel lacks.
        module.run_path = vec!["$ORIGIN/../m.libs".into()];
        module.needed = vec!["libc.so".into(), "libbar.so".into()];
        module.undefined.clear();
        assert_eq!(rules(&[module], &subject()), [(Rule::Needed, "libbar.so".to_string())]);
    }

    #[test]
    fn a_stack_a_segment_and_text_relocations_are_breaches() {
        let mut file = good();
        file.exec_stack = true;
        file.wx_segment = true;
        file.textrel = true;
        assert_eq!(
            rules(&[file], &subject()),
            [
                (Rule::ExecStack, String::new()),
                (Rule::WxSegment, String::new()),
                (Rule::Textrel, String::new())
            ]
        );
    }

    #[test]
    fn a_breach_names_the_file_the_rule_and_the_name() {
        let mut file = good();
        file.needed.push("libz.so.1".into());
        let breach = &check_wheel(&[file], &policy(), &python(), &subject())[0];
        assert_eq!(
            breach.to_string(),
            "m/_x.cpython-315-x86_64-radix.so: needs a library the platform does not have: libz.so.1"
        );
    }

    #[test]
    fn a_symbol_of_the_interpreter_that_is_not_pythons_is_a_breach() {
        // python3 links OpenSSL, zlib and SQLite in, and exports their
        // symbols too: a module that takes them from it is refused.
        let python = PythonExports {
            all: set(&["PyModule_Create2", "_Py_Dealloc", "SSL_new", "deflate", "sqlite3_open"]),
            stable: set(&["PyModule_Create2", "_Py_Dealloc"]),
        };
        let mut file = good();
        file.undefined = ["SSL_new", "deflate", "_Py_Dealloc"].map(String::from).to_vec();
        let found: Vec<(Rule, String)> = check_wheel(&[file], &policy(), &python, &subject())
            .into_iter()
            .map(|breach| (breach.rule, breach.name))
            .collect();
        assert_eq!(found, [(Rule::Symbol, "SSL_new".into()), (Rule::Symbol, "deflate".into())]);
        assert!(of_python("PyLong_FromLong") && of_python("_PyObject_GC_New"));
        assert!(!of_python("SSL_new") && !of_python("py_lower") && !of_python("_Pz"));
    }

    #[test]
    fn a_file_of_the_data_folder_is_where_pip_installs_it() {
        assert_eq!(installed_path("m-1.data/platlib/m/_x.so"), Some("m/_x.so"));
        assert_eq!(
            installed_path("m-1.data/purelib/m.libs/libfoo.so.1"),
            Some("m.libs/libfoo.so.1")
        );
        assert_eq!(installed_path("m-1.data/scripts/tool"), None);
        assert_eq!(installed_path("m-1.data/headers/x.so"), None);
        assert_eq!(installed_path("m/_x.so"), Some("m/_x.so"));
        // Its run path is followed from where it is installed.
        let mut module = good();
        module.path = "m-1.data/platlib/m/_x.so".into();
        module.needed.push("libfoo.so.1".into());
        module.run_path = vec!["$ORIGIN/../m.libs".into()];
        module.undefined.push("foo".into());
        let lib = ElfFacts {
            path: "m-1.data/purelib/m.libs/libfoo.so.1".into(),
            defined: vec!["foo".into()],
            ..ElfFacts::default()
        };
        assert_eq!(rules(&[module, lib], &subject()), []);
        // A compiled file that would be installed as a script or data.
        let mut file = good();
        file.path = "m-1.data/scripts/_x.so".into();
        assert_eq!(rules(&[file.clone()], &subject()), [(Rule::Data, String::new())]);
        file.path = "m-1.data/data/lib/_x.so".into();
        assert_eq!(rules(&[file], &subject()), [(Rule::Data, String::new())]);
    }

    #[test]
    fn a_compiled_file_is_a_shared_library_named_as_one() {
        let mut file = good();
        file.path = "m/_x.cpython-315-x86_64-radix.so.bak".into();
        assert_eq!(rules(&[file.clone()], &subject()), [(Rule::Name, String::new())]);
        file.path = "m/tool".into();
        file.program = true;
        assert_eq!(
            rules(&[file.clone()], &subject()),
            [(Rule::Name, String::new()), (Rule::Program, String::new())]
        );
        // A versioned name only in the wheel's own libraries.
        file.program = false;
        file.path = "m.libs/libfoo.so.1.2".into();
        assert_eq!(rules(&[file.clone()], &subject()), []);
        for path in ["m/libfoo.so.1", "m.libs/libfoo.so.", "m.libs/libfoo.so.1a", "m.libs/.so.1"] {
            file.path = path.into();
            assert_eq!(rules(&[file.clone()], &subject()), [(Rule::Name, String::new())], "{path}");
        }
    }

    #[test]
    fn the_facts_are_read_from_the_file_itself() {
        // No section headers, a symbol whose st_other has another bit set,
        // one of a binding no linker writes, and a needed library whose
        // name readelf printed in brackets.
        let bytes = Fixture::new()
            .needed(b"libc.so]")
            .runpath(b"$ORIGIN/../m.libs")
            .symbol(b"other_bits", 1 << 4 | 2, 0x10, 0)
            .symbol(b"binding_three", 3 << 4 | 2, 0, 0)
            .undefined("PyModule_Create2")
            .defined("PyInit__x")
            .bytes();
        let found = facts("m/_x.so", &bytes).unwrap();
        assert_eq!(found.needed, ["libc.so]"]);
        assert_eq!(found.undefined, ["PyModule_Create2", "binding_three", "other_bits"]);
        assert_eq!(found.defined, ["PyInit__x"]);
        assert_eq!(
            rules(&[found], &subject()),
            [
                (Rule::Needed, "libc.so]".into()),
                (Rule::Symbol, "binding_three".into()),
                (Rule::Symbol, "other_bits".into())
            ]
        );
        assert_eq!(exports(&bytes).unwrap(), set(&["PyInit__x"]));
        // A file the reader refuses, as a run path that hides an entry
        // after a new line.
        let bytes = Fixture::new().runpath(b"$ORIGIN/../m.libs\n\n/usr/lib").bytes();
        assert!(facts("m/_x.so", &bytes).unwrap_err().contains("control character"));
        let bytes = Fixture { machine: 183, ..Fixture::new() }.bytes();
        assert!(facts("m/_x.so", &bytes).unwrap_err().contains("not x86-64"));
    }

    #[test]
    fn the_stable_abi_is_what_the_version_had_added() {
        let text = "\
[function.PyLong_FromLong]
    added = '3.2'
[function.PyType_FromMetaclass]
    added = '3.12'
[function.PyOld]
[function.PyModule_Create2]
    added = '3.2'
    abi_only = true
[data.PyBaseObject_Type]
    added = '3.2'
[data.PyNewer_Type]
    added = '3.14'
[struct.PyObject]
    added = '3.2'
";
        assert_eq!(
            stable_abi(text, "3.12").unwrap(),
            set(&[
                "PyBaseObject_Type",
                "PyLong_FromLong",
                "PyModule_Create2",
                "PyOld",
                "PyType_FromMetaclass"
            ])
        );
        assert!(stable_abi(text, "3.14").unwrap().contains("PyNewer_Type"));
        assert!(stable_abi(text, "four").is_err());
        assert!(stable_abi("[function.x]\nadded = 'y'\n[data.z]\n", "3.12").is_err());
        assert!(stable_abi("[macro.x]\n", "3.12").is_err());
    }

    #[test]
    fn the_libs_folder_is_named_for_the_project() {
        assert_eq!(libs_dirs("numpy"), ["numpy.libs"]);
        assert_eq!(libs_dirs("pydantic-core"), ["pydantic_core.libs", "pydantic-core.libs"]);
    }
}
