// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ports: software from elsewhere, built for Radix (ob(1), PORTS; ADR 0069).
//!
//! A port is a directory `ports/<name>/` with:
//!
//! - `recipe.toml`: the port's version, license and home page, the git
//!   commit or the release archive's SHA-256 its source is pinned to (or,
//!   for libraries taken from a distribution's container image, the layers
//!   of the image, each pinned by its digest and size), for a release
//!   archive the project's git repository and the tag of the release
//!   (`[upstream]`), any other sources unpacked into its tree
//!   and crates from crates.io, each pinned by its SHA-256, the ports it
//!   needs built first, and the files it adds to the boot archive;
//! - `patches/*.patch`, applied in name order with `patch -p1`;
//! - `build.sh`, which builds the port in a fresh copy of its patched
//!   source and installs it into the sysroot (`out/sysroot`), or, for a
//!   port of the toolchain, into `out/toolchain`.
//!
//! A port that only a release of its own language builds, as Go's compiler
//! is built by Go, names the oldest release that will do and the release
//! ob downloads when the host has none (`[bootstrap]`). Its build.sh gets
//! the tree of one in `$GOROOT_BOOTSTRAP`: the host's, which the
//! variable of that name points ob at, or the download, which is checked
//! against the size and SHA-256 the recipe pins and unpacked once into
//! `target/ports/sources`.
//!
//! Sources are fetched once into `target/ports`, with git by commit, as
//! release archives by checksum (from their home, or from a mirror when
//! that cannot be reached), as the blobs of an image's layers by digest
//! from its registry, from crates.io by checksum, for a port whose build
//! runs npm, from npm's registry by the SHA-512 its lock pins
//! (crate::npm), and as files by URL and SHA-256 (`[[download]]`, kept
//! under their SHA-256 in `sources/downloads`), and checked to be what
//! the recipe names, so a build uses nothing else. Of a large
//! repository, such as LLVM's, a recipe can name the directories it
//! needs, and only their files are fetched. A port is
//! built again only when something that went into its last build
//! changed: its directory, the toolchain (and Rust's, for a port of
//! rust-src), or a port it needs. Before it is, the files its last build
//! wrote into the sysroot, which ob lists beside its stamp, are removed,
//! as are those of a port that `ports/` no longer has (ADR 0924). The
//! sysroot then holds only what the ports of this tree install: a header
//! that another branch's C library installed, for calls this one does not
//! have, would lead the configure scripts of the ports built after it to
//! use them. Of a build that no list names, as an older ob's, ob cannot
//! tell what it installed, so it stops until `./ob clean` has removed it.
//!
//! The toolchain is the host's Clang and LLD, [`CLANG_MIN`] or later,
//! made to target Radix by the wrapper scripts and Meson cross files ob
//! writes into `out/toolchain`: C for Radix against the C library in the
//! sysroot, linked into static position-independent programs, or, for
//! bundles that ship libraries of their own, into programs and libraries
//! on the shared C library and its dynamic linker (ADR 0071); C++ the same
//! way, on LLVM's libc++ once the llvm-runtimes port has built it; and a
//! CMake toolchain file for ports that build with CMake (ADR 0090).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result};

/// The oldest Clang the toolchain takes: mlibc's C++23 needs Clang 19's
/// concepts, and CI and the build container use 20.
pub const CLANG_MIN: u32 = 20;

/// The prefix of the toolchain's programs: `x86_64-radix-cc` and so on.
pub const TRIPLE: &str = "x86_64-radix";

/// One port's `recipe.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The port's name: its directory's.
    pub name: String,
    pub version: String,
    /// What it is, in a few words.
    pub summary: String,
    /// SPDX license expression of what the port installs.
    pub license: String,
    pub homepage: String,
    /// Ports built before this one.
    #[serde(default)]
    pub depends: Vec<String>,
    /// Whether it installs into the toolchain rather than the sysroot:
    /// what it installs is used to build, and never reaches an image.
    #[serde(default)]
    pub toolchain: bool,
    /// Its source; a port of crates or of extra sources alone has none.
    #[serde(default)]
    pub source: Source,
    /// For a source that is a release archive: where the project keeps
    /// its git repository, which the archive does not say.
    #[serde(default)]
    pub upstream: Option<Upstream>,
    /// The release series the port follows, such as `3.5` for OpenSSL's
    /// long-term release: `ob ports outdated` offers only releases whose
    /// leading numbers are these. Without it, any newer release counts.
    #[serde(default)]
    pub series: Option<String>,
    /// For a port that takes only data from its source, such as locale
    /// tables, and builds none of the project's code: why, in one line.
    /// `ob security scan` does not ask about the project's flaws, which are
    /// in code the port does not build, and lists the port as not asked
    /// about, with this reason.
    #[serde(default)]
    pub data_only: Option<String>,
    /// More sources, unpacked inside the port's source tree.
    #[serde(default)]
    pub extra: Vec<Extra>,
    /// Files downloaded as they are and placed inside the port's source
    /// tree, each pinned by its SHA-256.
    #[serde(default, rename = "download")]
    pub downloads: Vec<Download>,
    /// Crates from crates.io, unpacked inside the port's source tree.
    #[serde(default, rename = "crate")]
    pub crates: Vec<Crate>,
    /// Go modules from Go's module proxy, unpacked inside the port's
    /// source tree.
    #[serde(default, rename = "module")]
    pub modules: Vec<GoModule>,
    /// For a port in Go: the license of a module its programs link that
    /// the module's own files do not state in words `licenses::go_license`
    /// reads, as an SPDX expression by the module's path (the replacing
    /// module's, for one go.mod replaces). The recipe says in a comment
    /// above each line where the license is stated. A path no program
    /// links is an error, so that an entry does not outlive its module.
    #[serde(default, rename = "go-licenses")]
    pub go_licenses: BTreeMap<String, String>,
    /// For a port whose build runs npm: its lock, whose packages ob
    /// fetches and gives the build offline (ADR 0904).
    #[serde(default)]
    pub npm: Option<crate::npm::Npm>,
    /// For a port whose build runs npm: the license of a package its
    /// output holds whose `package.json` names none, as an SPDX expression
    /// by the package's name. The recipe says in a comment above each line
    /// where the license is stated. A name the output does not hold is an
    /// error, so that an entry does not outlive its package.
    #[serde(default, rename = "npm-licenses")]
    pub npm_licenses: BTreeMap<String, String>,
    /// For a bundle of a Python application: the packages its lock pins,
    /// which ob installs into its site-packages (ADR 0934).
    #[serde(default)]
    pub python: Option<crate::python_packages::Python>,
    /// For a port with `[python]`: the license of a distribution whose
    /// metadata names none ob can read, as an SPDX expression by the
    /// project's normalized name. The recipe says in a comment above each
    /// line where the license is stated. A name the bundle does not hold is
    /// an error, so that an entry does not outlive its package.
    #[serde(default, rename = "python-licenses")]
    pub python_licenses: BTreeMap<String, String>,
    /// Files of the sysroot the boot archive holds, as paths beneath it;
    /// one that ends in `/` is a directory, with everything in it.
    #[serde(default)]
    pub image: Vec<String>,
    /// The files of the source that hold its copyright and license
    /// notice, for a source without a LICENSE or COPYING file.
    #[serde(default)]
    pub notices: Vec<String>,
    /// Code from other projects that the port keeps in its own
    /// directory, each a package of its own in the license manifest.
    #[serde(default)]
    pub bundled: Vec<Bundled>,
    /// For a port the catalog carries and the image does not: the bundle
    /// ob packs from what its build.sh installs into `$PORT_BUNDLE`
    /// (ADR 0370).
    #[serde(default)]
    pub bundle: Option<BundleRecipe>,
    /// For a port that only a release of its own language builds, as Go's
    /// compiler is built by Go: the releases that will do, and the one ob
    /// downloads when the host has none.
    #[serde(default)]
    pub bootstrap: Option<Bootstrap>,
    /// Whether it is one of the compilers that run on Dukovo, which take
    /// hours to build: `./ob ports --compilers` builds them, and every
    /// other build of the ports leaves them out ([`PortSet`], ADR 1442).
    /// No image and no port but another compiler needs one.
    #[serde(default)]
    pub compiler: bool,
}

/// The toolchain a port builds itself with, which is not the one it
/// builds: the release of Go that builds Go. ob hands build.sh the tree of
/// one in `$GOROOT_BOOTSTRAP`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bootstrap {
    /// The oldest release that will do, such as `1.24.6`: the host's, which
    /// `$GOROOT_BOOTSTRAP` names, is refused when older.
    pub minimum: String,
    /// The release ob downloads when `$GOROOT_BOOTSTRAP` is not set: the
    /// zip of Go's toolchain module, which the Go proxy serves.
    pub url: String,
    /// The zip's SHA-256, which pins it.
    pub sha256: String,
    /// The zip's size in bytes, which a download is refused beyond.
    pub size: u64,
    /// The folder of the zip that holds the toolchain's tree, with `bin`
    /// and `VERSION` in it.
    pub root: String,
}

/// What a port that is a catalog bundle says of its bundle; the rest of
/// its manifest comes from the recipe (ADR 0370).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleRecipe {
    /// The bundle's ID, reverse DNS of its upstream's home.
    pub id: String,
    /// Its name as people see it.
    pub name: String,
    /// More about it than the recipe's summary says, a paragraph for the
    /// manifest's `description`: what it leaves out, say.
    #[serde(default)]
    pub description: Option<String>,
    /// The folder of the app it packs, for one that is a project of its own
    /// in this repository, made with the SDK (bundle.toml(5), ADR 1320).
    /// Its manifest, its icon and its files come from there, as `dukovo
    /// pack` takes them; build.sh installs the program, and the recipe says
    /// no more of the bundle than its ID, its name, its command and what it
    /// links ([`crate::bundles::project`]).
    #[serde(default)]
    pub app: Option<String>,
    /// The folder of the fonts it brings for every program, such as `fonts`
    /// (manifest.json(5)'s `entries.fonts`, ADR 1313). A bundle of fonts
    /// has nothing else in it, so no command, program or permission.
    #[serde(default)]
    pub fonts: Option<String>,
    /// The commands it gives, each a program `bin/<command>` that runs
    /// as `runs_with` says.
    #[serde(default)]
    pub commands: Vec<String>,
    /// How its commands run (manifest.json(5)'s `runs_with`): with the
    /// access of whoever runs them, as command-line tools do, which the
    /// install sheet says, or in the bundle's sandbox with what its
    /// permissions give, as the desktop's games do (ADR 0950).
    #[serde(default)]
    pub runs_with: RunsWith,
    /// Its commands that run another of its programs by their own name,
    /// each the program's: `valkey-check-aof = "valkey-server"`, say,
    /// whose program tells what to do by the name it is run by.
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
    /// Its programs besides its commands, each `bin/<name>`: those its
    /// services run, say.
    #[serde(default)]
    pub programs: Vec<String>,
    /// The ports whose code its programs carry, linked in, as a C
    /// program carries mlibc's: each goes in its SBOM, with its licenses
    /// and notices, and so does the compiler-rt builtins' code.
    #[serde(default)]
    pub links: Vec<String>,
    /// Its services, each a table of the fields manifest.json(5) gives a
    /// service, written into its manifest as they are.
    #[serde(default)]
    pub services: Vec<toml::Table>,
    /// The permissions it asks for, by name, each a table of
    /// manifest.json(5)'s fields, written into its manifest as they are.
    #[serde(default)]
    pub permissions: toml::Table,
    /// Which of its folders it keeps (manifest.json(5)'s `data`).
    #[serde(default)]
    pub data: Option<toml::Table>,
    /// What its tools' names start with for AI clients (manifest.json(5)'s
    /// `short_name`), when its ID does not say.
    #[serde(default)]
    pub short_name: Option<String>,
    /// Whether what its programs are run with can run code or reach their
    /// data (manifest.json(5)'s `arguments_reach_data`).
    #[serde(default)]
    pub arguments_reach_data: bool,
    /// Its icon, a path in the bundle where its build.sh puts it
    /// (manifest.json(5)'s `icon`).
    #[serde(default)]
    pub icon: Option<String>,
    /// The apps the desktop shows of it, each a table of the fields
    /// manifest.json(5) gives a launcher, written into its manifest as
    /// they are.
    #[serde(default)]
    pub launchers: Vec<toml::Table>,
    /// What it is to AI clients (manifest.json(5)'s `actions`). With it,
    /// the port installs its app's `commands` folder into the bundle, and
    /// its `skills` if it has some; `commands` is read and not shipped.
    #[serde(default)]
    pub actions: Option<dkv::actions::Declared>,
    /// What its programs are written for: `linux` for x86-64 Linux
    /// programs, which its manifest says with version 2's `runtime` (ADR
    /// 0625); none for Dukovo's own.
    #[serde(default)]
    pub runtime: Option<String>,
    /// The major version line it is of, such as `26` (manifest.json(5)'s
    /// `line`): the bundle is `ID@line` beside the ID's other lines, and
    /// each line is a port of its own.
    #[serde(default)]
    pub line: Option<String>,
    /// The files a project chooses its line with, such as `.nvmrc`.
    #[serde(default)]
    pub line_files: Vec<String>,
    /// Where its package manager installs what each person adds
    /// (manifest.json(5)'s `add_ons`), written into its manifest as it is.
    #[serde(default)]
    pub add_ons: Option<toml::Table>,
    /// Its folders of test data, whose ELF files its tests read and never
    /// run, such as the programs for Linux in Go's: packing checks the
    /// libraries of the bundle's other files (ADR 0900).
    #[serde(default, rename = "test-data")]
    pub test_data: Vec<String>,
}

impl BundleRecipe {
    /// What names this bundle among the ports' and the catalog's:
    /// `ID@line` for one of a line, its ID for another.
    pub fn key(&self) -> String {
        match &self.line {
            Some(line) => format!("{}@{line}", self.id),
            None => self.id.clone(),
        }
    }

    /// Whether its programs are Linux programs.
    pub fn is_linux(&self) -> bool {
        self.runtime.as_deref() == Some("linux")
    }
}

/// How a bundle's commands run, as manifest.json(5)'s `runs_with` says.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum RunsWith {
    /// With everything the shell that starts them holds.
    #[default]
    YourAccess,
    /// In the bundle's sandbox, with what its permissions give.
    Sandbox,
}

impl RunsWith {
    /// The word the manifest has for it.
    pub fn word(self) -> &'static str {
        match self {
            RunsWith::YourAccess => "your-access",
            RunsWith::Sandbox => "sandbox",
        }
    }
}

/// Where a source comes from: a git repository and a commit in it, a
/// release archive, or the layers of an image in a registry; none of them
/// for a port of crates or of extra sources alone.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The repository, for a source from git.
    #[serde(default)]
    pub git: String,
    /// The full commit ID, which pins the tree.
    #[serde(default)]
    pub commit: String,
    /// The release or tag the commit is, or for an image the tag it was
    /// pinned from, for people.
    #[serde(default)]
    pub tag: Option<String>,
    /// The directories of the repository the port needs, for a large one
    /// of which it needs only these: only their files are fetched (with a
    /// partial clone, checked out sparsely) and copied into its tree.
    #[serde(default)]
    pub paths: Vec<String>,
    /// A release archive (`.tar.gz`, `.tar.xz` or `.tar.bz2`), for a
    /// project whose releases hold more than its repository does, such as
    /// GNU's, whose archives hold their generated configure scripts.
    #[serde(default)]
    pub url: String,
    /// The archive's SHA-256, which pins it.
    #[serde(default)]
    pub sha256: String,
    /// Other places that serve the same archive, tried in order when
    /// `url` cannot be reached: Ubuntu's source pool keeps upstream's
    /// release archives, unchanged, as `<name>_<version>.orig.tar.*`.
    #[serde(default)]
    pub mirrors: Vec<String>,
    /// Whether the archive is the rust-src component of the pinned Rust
    /// toolchain, whose `library` directory, with the crates it vendors,
    /// is the source. It is fetched, and not taken from the toolchain that
    /// is installed: Rust's bundle for Dukovo has the library as
    /// `ports/rust` patched it, and the port's patches are for the library
    /// as Rust published it.
    #[serde(default, rename = "rust-src")]
    pub rust_src: bool,
    /// For a bundle of Dukovo's own code, which the catalog carries and
    /// the image does not (ADR 0860): the folders and files of this
    /// repository it is built from, as paths from its root. Nothing is
    /// fetched; build.sh builds them where they are. Each counts in the
    /// port's stamp, and a crate of the repository the build links from
    /// anywhere else is an error, so that a change to what is built
    /// builds the port again.
    #[serde(default)]
    pub tree: Vec<String>,
    /// The registry that serves an image, such as `registry-1.docker.io`,
    /// for a source that is the layers of an image.
    #[serde(default)]
    pub registry: String,
    /// The image's repository in it, such as `freedesktopsdk/platform`.
    #[serde(default)]
    pub repository: String,
    /// The image's layers, in the order the image stacks them, each pinned
    /// by the digest of its blob and its size. The manifest that lists them
    /// is not read: a manifest is a tag's to change, and a blob is its own
    /// digest's.
    #[serde(default)]
    pub layers: Vec<Layer>,
    /// The image's config blob, pinned as a layer is, for an image whose
    /// config is wanted as it is (the boot tests' images keep their
    /// entrypoints and environments in it). Fetched with the layers, as
    /// `config.blob`.
    #[serde(default)]
    pub config: Option<Layer>,
}

/// A layer of an image: a blob the registry serves by its digest.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// `sha256:` and the blob's SHA-256, which pins it.
    pub digest: String,
    /// The blob's size in bytes, which a download is refused beyond.
    pub size: u64,
}

impl Layer {
    /// The blob's SHA-256 in lower-case hexadecimal, which is what
    /// `sha256sum` prints; none for a digest that is not one.
    pub fn sha256(&self) -> Option<&str> {
        let hex = self.digest.strip_prefix("sha256:")?;
        is_hex(hex, 64).then_some(hex)
    }
}

impl Source {
    /// Whether the source is the layers of an image.
    pub fn is_image(&self) -> bool {
        !self.layers.is_empty()
    }

    /// Where the source can be downloaded, as an SPDX download location.
    pub fn download(&self) -> String {
        if !self.url.is_empty() {
            return self.url.clone();
        }
        if let Some(layer) = self.layers.first() {
            return format!(
                "https://{}/v2/{}/blobs/{}",
                self.registry, self.repository, layer.digest
            );
        }
        format!("git+{}@{}", self.git, self.commit)
    }

    /// Which release it is, for people: its tag, its commit or its
    /// archive's name.
    pub fn release(&self) -> &str {
        match &self.tag {
            Some(tag) => tag,
            None if !self.url.is_empty() => self.url.rsplit('/').next().unwrap_or(&self.url),
            None => &self.commit,
        }
    }
}

/// The project behind a release archive: its git repository and the tag of
/// the release the archive is, or the reason it has no repository. An
/// archive names no commit, so the daily scan resolves the tag to one to
/// ask OSV by (ADR 0534), and `ob ports outdated` reads the repository's
/// tags for a newer release (ADR 0370). The archive stays what is built.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    /// The project's own repository, over https. A mirror is named only
    /// where the project has no repository of its own to name, and the
    /// recipe says so.
    #[serde(default)]
    pub git: String,
    /// The tag of the release the archive is, which names the recipe's
    /// version.
    #[serde(default)]
    pub tag: String,
    /// Why the project has no public git repository, in one line.
    #[serde(default)]
    pub none: Option<String>,
}

impl Upstream {
    /// The repository and the tag, unless the project has no repository.
    pub fn tagged(&self) -> Option<(&str, &str)> {
        (self.none.is_none() && !self.git.is_empty() && !self.tag.is_empty())
            .then_some((self.git.as_str(), self.tag.as_str()))
    }
}

/// A source unpacked inside a port's tree, such as a Meson subproject.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extra {
    /// Where it goes, relative to the port's source.
    pub path: String,
    pub git: String,
    pub commit: String,
    /// SPDX license expression.
    pub license: String,
}

/// A file downloaded as it is and copied into a port's tree, such as a
/// wheel a browser installs from the port's own server: pinned by its
/// SHA-256, and a component of the port's license manifest.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Download {
    /// The component's name in the license manifest: a Python package's,
    /// say.
    pub name: String,
    pub version: String,
    /// Where it is served from, an https:// URL of the file.
    pub url: String,
    /// The file's SHA-256, which pins it.
    pub sha256: String,
    /// Where it goes, relative to the port's source, as a file.
    pub path: String,
    /// SPDX license expression.
    pub license: String,
    /// Whether the build only runs it, as a tool, and no output holds it:
    /// it is fetched and checked as any other, and left out of the
    /// license manifest, which lists what the output holds.
    #[serde(default, rename = "build-only")]
    pub build_only: bool,
}

/// A crate from crates.io unpacked inside a port's tree: the crates a port
/// of Rust's standard library or of crates patches for Radix.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crate {
    pub name: String,
    pub version: String,
    /// The SHA-256 of its `.crate` file, which Cargo.lock files record too.
    pub sha256: String,
    /// SPDX license expression, as its Cargo.toml gives it.
    pub license: String,
    /// Where it goes, relative to the port's source: `<name>-<version>`
    /// unless given.
    #[serde(default)]
    pub path: Option<String>,
}

impl Crate {
    /// Where it goes in the port's source.
    pub fn path(&self) -> String {
        self.path.clone().unwrap_or_else(|| format!("{}-{}", self.name, self.version))
    }
}

/// A Go module from Go's module proxy unpacked inside a port's tree: the
/// modules the go-modules port patches for Radix (ADR 0600).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct GoModule {
    /// Its path, such as `golang.org/x/sys`.
    pub path: String,
    /// Its version, such as `v0.50.0`.
    pub version: String,
    /// The SHA-256 of the proxy's zip of it, which the proxy never
    /// changes once it has served it.
    pub sha256: String,
    /// SPDX license expression, as its license files say.
    pub license: String,
    /// Whether the patched module takes the place of every version of it
    /// a program selects, not only of this one: for a module that
    /// requires no other, whose code is newer than the versions it
    /// replaces.
    #[serde(default)]
    pub all_versions: bool,
}

impl GoModule {
    /// Where it goes in the port's source, a name of one component:
    /// `golang.org_x_sys@v0.50.0`.
    pub fn dir(&self) -> String {
        format!("{}@{}", self.path.replace('/', "_"), self.version)
    }

    /// Its zip's URL on Go's module proxy.
    pub fn url(&self) -> String {
        go_proxy_url(&self.path, &self.version)
    }
}

/// A module path or version as Go's module proxy and module cache spell
/// it: an upper-case letter is `!` and the letter in lower case, since
/// file systems that ignore case would make two modules one.
fn go_escaped(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        if c.is_ascii_uppercase() {
            out.push('!');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
        out
    })
}

/// The URL of a module's zip on Go's module proxy.
pub fn go_proxy_url(path: &str, version: &str) -> String {
    format!("{GO_PROXY}/{}/@v/{}.zip", go_escaped(path), go_escaped(version))
}

/// Where Go's module cache, [`go_module_cache`], unpacks a module of the
/// proxy: a folder `<escaped path>@<escaped version>`, with the path's
/// parts as folders.
pub fn go_cached_module(ctx: &Ctx, path: &str, version: &str) -> PathBuf {
    go_module_cache(ctx).join(format!("{}@{}", go_escaped(path), go_escaped(version)))
}

/// The list of a port's Go modules that ob writes into its source for its
/// build.sh: a line `PATH VERSION FOLDER all|one` for each.
pub const GO_MODULE_LIST: &str = "modules.list";

/// Go's module proxy, the one place Go for Radix fetches modules from.
pub const GO_PROXY: &str = "https://proxy.golang.org";

/// The port of Go's own toolchain, whose source holds the standard library
/// and runtime every program in Go carries.
pub const GO_PORT: &str = "go";

/// The port of the modules patched for Radix, which programs in Go are
/// built with in place of the proxy's.
pub const GO_MODULES_PORT: &str = "go-modules";

/// A module that programs in Go link, as `go version -m` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedModule {
    /// A module of Go's module proxy, by the path and version of the code
    /// that is linked: the replacement's, where go.mod replaces the module
    /// with another.
    Proxy { path: String, version: String },
    /// A module the go-modules port patched, which takes the place of the
    /// versions of it that the programs name: `folder` is its
    /// [`GoModule::dir`].
    Patched { folder: String, named: BTreeSet<String> },
}

/// A `dep` line of `go version -m`, with the `=>` line after it, if any.
struct GoDep<'a> {
    path: &'a str,
    version: &'a str,
    /// The path and version that take its place; a folder's version is
    /// `(devel)`.
    replacement: Option<(&'a str, &'a str)>,
    line: usize,
}

/// The `dep` lines of what `go version -m` printed. The lines are tab
/// separated and start with a tab: `dep PATH VERSION SUM`, and after a
/// module that is replaced `=> PATH VERSION SUM`, where a replacement by a
/// folder has `(devel)` for its version and no sum. The line that names a
/// program, `path`, `mod` and `build` lines are not modules.
fn go_deps(text: &str) -> Result<Vec<GoDep<'_>>, String> {
    let mut deps: Vec<GoDep> = Vec::new();
    // Whether the line before was a `dep` line, which a `=>` line follows.
    let mut after_dep = false;
    for (n, line) in text.lines().enumerate() {
        let fields: Vec<&str> = line.split('\t').collect();
        let field = |i: usize| fields.get(i).copied().filter(|field| !field.is_empty());
        let kind = if fields[0].is_empty() { field(1) } else { None };
        let line_number = n + 1;
        match kind {
            Some("dep") => {
                let (Some(path), Some(version)) = (field(2), field(3)) else {
                    return Err(format!("line {line_number}: a dep line has no path and version"));
                };
                deps.push(GoDep { path, version, replacement: None, line: line_number });
                after_dep = true;
                continue;
            }
            Some("=>") if after_dep => {
                let (Some(path), Some(version)) = (field(2), field(3)) else {
                    return Err(format!("line {line_number}: a `=>` line has no path and version"));
                };
                deps.last_mut().expect("a dep line came before").replacement =
                    Some((path, version));
            }
            Some("=>") => return Err(format!("line {line_number}: a `=>` line replaces no dep")),
            _ => {}
        }
        after_dep = false;
    }
    Ok(deps)
}

/// The modules that the programs `go version -m` described in `text` link,
/// once each, in the order they are first named. `text` is what a port's
/// build.sh leaves in `$PORT_INFO/modules.txt`.
///
/// # Errors
///
/// A line that is not in the form `go version -m` prints, or a module
/// replaced by a folder that is not one of the go-modules port's: the
/// license of its code cannot be known.
pub fn linked_go_modules(text: &str) -> Result<Vec<LinkedModule>, String> {
    let mut modules: Vec<LinkedModule> = Vec::new();
    for dep in go_deps(text)? {
        match linked_module(&dep)? {
            LinkedModule::Patched { folder, named } => {
                let known = modules.iter_mut().find_map(|have| match have {
                    LinkedModule::Patched { folder: other, named } if *other == folder => {
                        Some(named)
                    }
                    _ => None,
                });
                match known {
                    Some(have) => have.extend(named),
                    None => modules.push(LinkedModule::Patched { folder, named }),
                }
            }
            proxy if !modules.contains(&proxy) => modules.push(proxy),
            _ => {}
        }
    }
    Ok(modules)
}

/// The module whose code a `dep` line links.
fn linked_module(dep: &GoDep) -> Result<LinkedModule, String> {
    let Some((target, version)) = dep.replacement else {
        return Ok(LinkedModule::Proxy { path: dep.path.into(), version: dep.version.into() });
    };
    if let Some(folder) = target.strip_prefix(&format!("./{}/", Toolchain::GO_LINK)) {
        let named = BTreeSet::from([dep.version.to_string()]);
        return Ok(LinkedModule::Patched { folder: folder.into(), named });
    }
    // Go reads a replacement that starts with `.` or `/` as a folder, which
    // no module's path does.
    if target.starts_with(['.', '/']) {
        return Err(format!(
            "line {}: {} {} is replaced by the folder {target}, which is not one of \
             {GO_MODULES_PORT}'s, so its code and license are not known",
            dep.line, dep.path, dep.version
        ));
    }
    Ok(LinkedModule::Proxy { path: target.into(), version: version.into() })
}

/// Code from another project that a port keeps in its own directory, as
/// ports/mlibc keeps musl's in `musl/`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundled {
    pub name: String,
    pub version: String,
    /// SPDX license expression.
    pub license: String,
    pub homepage: String,
    /// The files that hold its copyright and license notice, relative to
    /// the port's directory.
    pub notices: Vec<String>,
}

/// A port that was built: its recipe, its directory, and where its
/// sources are.
pub struct Port {
    pub recipe: Recipe,
    /// `ports/<name>`.
    pub dir: PathBuf,
    /// Its source as fetched, if it has one.
    pub source: Option<PathBuf>,
    /// The extra sources, in the recipe's order.
    pub extras: Vec<PathBuf>,
    /// The crates, unpacked, in the recipe's order.
    pub crates: Vec<PathBuf>,
    /// The Go modules, unpacked, in the recipe's order.
    pub modules: Vec<PathBuf>,
}

/// Reads every recipe in `ports/`, in an order that builds each port
/// after those it needs.
pub fn recipes(ctx: &Ctx) -> Result<Vec<(Recipe, PathBuf)>> {
    let ports = ctx.root.join("ports");
    let mut found = BTreeMap::new();
    let entries = std::fs::read_dir(&ports).context(|| format!("reading {}", ports.display()))?;
    for entry in entries {
        let dir = entry.context(|| format!("reading {}", ports.display()))?.path();
        let file = dir.join("recipe.toml");
        if !file.is_file() {
            continue;
        }
        let text =
            std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
        let recipe: Recipe = toml::from_str(&text)
            .map_err(|err| Error::new(format!("{}: {err}", ctx.display(&file))))?;
        check(ctx, &recipe, &dir)?;
        found.insert(recipe.name.clone(), (recipe, dir));
    }
    // A bundle, or a line of one, is one port's: the catalog and
    // `--next-build` find its port by it.
    let mut bundles: BTreeMap<String, &str> = BTreeMap::new();
    for (name, (recipe, _)) in &found {
        if let Some(bundle) = &recipe.bundle
            && let Some(other) = bundles.insert(bundle.key(), name)
        {
            return Err(Error::new(format!(
                "ports {other} and {name} both pack {}: give each line its own `line`",
                bundle.key()
            )));
        }
    }
    // Each port after those it needs: a depth-first walk.
    let mut order = Vec::new();
    let names: Vec<String> = found.keys().cloned().collect();
    let mut state: BTreeMap<String, bool> = BTreeMap::new();
    for name in &names {
        visit(name, &found, &mut state, &mut order)?;
    }
    Ok(order
        .into_iter()
        .map(|name| found.remove(&name).expect("every name visited was found"))
        .collect())
}

fn visit(
    name: &str,
    found: &BTreeMap<String, (Recipe, PathBuf)>,
    state: &mut BTreeMap<String, bool>,
    order: &mut Vec<String>,
) -> Result<()> {
    match state.get(name) {
        Some(true) => return Ok(()),
        Some(false) => return Err(Error::new(format!("ports: {name} needs itself"))),
        None => {}
    }
    let Some((recipe, _)) = found.get(name) else {
        return Err(Error::new(format!("ports: no port is named {name}")));
    };
    state.insert(name.to_string(), false);
    for dep in &recipe.depends {
        visit(dep, found, state, order)
            .map_err(|err| Error::new(format!("ports: {name} needs {dep}: {err}")))?;
    }
    state.insert(name.to_string(), true);
    order.push(name.to_string());
    Ok(())
}

/// Checks what a recipe says that serde does not.
fn check(ctx: &Ctx, recipe: &Recipe, dir: &Path) -> Result<()> {
    let what = ctx.display(&dir.join("recipe.toml"));
    if dir.file_name().and_then(|n| n.to_str()) != Some(recipe.name.as_str()) {
        return Err(Error::new(format!("{what}: the name must be the directory's")));
    }
    let source = &recipe.source;
    let (git, archive) = (!source.git.is_empty(), !source.url.is_empty());
    let image = source.is_image();
    let tree = !source.tree.is_empty();
    let kinds = usize::from(git) + usize::from(archive) + usize::from(image) + usize::from(tree);
    if kinds > 1 {
        return Err(Error::new(format!(
            "{what}: a source is one of git, url, layers and tree, not more"
        )));
    }
    if let Some(problem) = tree_problem(&ctx.root, recipe) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if let Some(problem) = image_problem(source) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if source.rust_src && !recipe.toolchain {
        return Err(Error::new(format!("{what}: only a toolchain port builds rust-src")));
    }
    if source.rust_src && !archive {
        return Err(Error::new(format!("{what}: rust-src goes with the url of its archive")));
    }
    if kinds == 0
        && recipe.crates.is_empty()
        && recipe.modules.is_empty()
        && recipe.extra.is_empty()
    {
        return Err(Error::new(format!(
            "{what}: a port needs a source: git and commit, url and sha256, an image's layers, \
             tree, crates, Go modules or extra sources"
        )));
    }
    if !git && (!source.commit.is_empty() || (source.tag.is_some() && !image)) {
        return Err(Error::new(format!("{what}: commit and tag go with git")));
    }
    if !archive && (!source.sha256.is_empty() || !source.mirrors.is_empty()) {
        return Err(Error::new(format!("{what}: sha256 and mirrors go with url")));
    }
    if archive && !is_hex(&source.sha256, 64) {
        return Err(Error::new(format!(
            "{what}: `{}` is not a SHA-256 in lower-case hexadecimal",
            source.sha256
        )));
    }
    for url in archive.then_some(&source.url).into_iter().chain(&source.mirrors) {
        if !url.starts_with("https://") || url.ends_with('/') {
            return Err(Error::new(format!("{what}: `{url}` is not an https:// URL of a file")));
        }
    }
    let main = git.then_some(&source.commit);
    for commit in main.into_iter().chain(recipe.extra.iter().map(|e| &e.commit)) {
        if !is_hex(commit, 40) {
            return Err(Error::new(format!("{what}: `{commit}` is not a full commit ID")));
        }
    }
    for krate in &recipe.crates {
        let path = krate.path();
        if !is_hex(&krate.sha256, 64) {
            return Err(Error::new(format!(
                "{what}: crate {} {}: `{}` is not a SHA-256",
                krate.name, krate.version, krate.sha256
            )));
        }
        let plain = |s: &str| {
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
        };
        if !plain(&krate.name) || !plain(&krate.version) || !inside(&path) {
            return Err(Error::new(format!(
                "{what}: crate `{}` `{}` at `{path}` is not a crate's name, version and \
                 a path inside the source",
                krate.name, krate.version
            )));
        }
    }
    if let Some(problem) = modules_problem(recipe) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if let Some(problem) = downloads_problem(recipe) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if let Some(problem) = upstream_problem(recipe) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if let Some(problem) = series_problem(recipe) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if let Some(problem) = data_only_problem(recipe) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if let Some(path) = outside_path(recipe) {
        return Err(Error::new(format!(
            "{what}: `{path}` is not a path inside the tree it is taken from"
        )));
    }
    if let Some(problem) = bootstrap_problem(recipe) {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    let python = crate::python_packages::recipe_problem(
        recipe.python.as_ref(),
        &recipe.python_licenses,
        recipe.bundle.is_some(),
        &recipe.depends,
    );
    if let Some(problem) = python {
        return Err(Error::new(format!("{what}: {problem}")));
    }
    if !dir.join("build.sh").is_file() {
        return Err(Error::new(format!("{what}: the port has no build.sh")));
    }
    if recipe.toolchain && !recipe.image.is_empty() {
        return Err(Error::new(format!("{what}: a toolchain port puts nothing in the image")));
    }
    if let Some(bundle) = &recipe.bundle {
        if recipe.toolchain || !recipe.image.is_empty() {
            return Err(Error::new(format!(
                "{what}: a bundle is the catalog's: it is no toolchain port and puts nothing in \
                 the image"
            )));
        }
        let plain = |s: &str| {
            !s.is_empty()
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && !s.starts_with(['.', '-'])
        };
        // A bundle of libraries alone gives no command, and its manifest
        // still names a program (manifest.json(5)); one of fonts names
        // neither.
        let mut named = bundle.commands.iter().chain(&bundle.programs).peekable();
        if named.peek().is_none() != bundle.fonts.is_some()
            || !named.chain(&bundle.fonts).all(|name| plain(name))
        {
            return Err(Error::new(format!(
                "{what}: a bundle gives commands or programs, or a folder of fonts and neither, \
                 each a name of letters, digits, `-`, `_` and `.`"
            )));
        }
        if bundle.runtime.as_deref().is_some_and(|runtime| runtime != "linux") {
            return Err(Error::new(format!(
                "{what}: a bundle's runtime is \"linux\", or none for Dukovo's programs"
            )));
        }
        if let Some(problem) = crate::bundles::project::problem(&ctx.root, recipe) {
            return Err(Error::new(format!("{what}: {problem}")));
        }
        // The manifest's reader checks the rest of each when the bundle
        // is packed.
        if bundle.line.is_none() && (!bundle.line_files.is_empty() || bundle.add_ons.is_some()) {
            return Err(Error::new(format!("{what}: line_files and add_ons need a line")));
        }
    }
    Ok(())
}

/// What is wrong with the `tree` of a recipe's source, in the repository
/// at `root`: only a bundle's port is built from the tree, and each path
/// names a folder or a file of the repository, by its parts from the
/// root, with no `..` and no root of its own.
fn tree_problem(root: &Path, recipe: &Recipe) -> Option<String> {
    let tree = &recipe.source.tree;
    if tree.is_empty() {
        return None;
    }
    if recipe.bundle.is_none() {
        return Some(
            "only a bundle's port is built from the tree: the image's own programs are built \
             with it"
                .into(),
        );
    }
    tree.iter()
        .find(|path| {
            let inside =
                Path::new(path).components().all(|part| matches!(part, Component::Normal(_)));
            path.is_empty() || !inside || !root.join(path).exists()
        })
        .map(|path| format!("tree names `{path}`, which is no folder or file of this repository"))
}

/// What is wrong with `source` as the layers of an image, if anything: the
/// registry is a host name, the repository a path of the names a registry
/// takes, each layer's digest, and the config blob's, a SHA-256 and its
/// size is not 0, and the tag it was pinned from, which says which image
/// the layers are, is there. Nothing but the layers and their config goes
/// with a registry and a repository.
pub(crate) fn image_problem(source: &Source) -> Option<String> {
    if !source.is_image() {
        if source.config.is_some() {
            return Some("a config blob goes with layers".to_string());
        }
        return (!source.registry.is_empty() || !source.repository.is_empty())
            .then(|| "registry and repository go with layers".to_string());
    }
    let name = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '_', '-'])
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
    };
    let host = !source.registry.is_empty()
        && source.registry.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    if !host {
        return Some(format!("registry `{}` is not a host name", source.registry));
    }
    if !source.repository.split('/').all(name) {
        return Some(format!(
            "repository `{}` is not a repository's name, such as library/alpine",
            source.repository
        ));
    }
    if source.tag.as_deref().is_none_or(str::is_empty) {
        return Some("an image needs its tag, which says which image the layers are".to_string());
    }
    for layer in source.layers.iter().chain(&source.config) {
        if layer.sha256().is_none() {
            return Some(format!(
                "layer `{}` is not `sha256:` and 64 lower-case hexadecimal digits",
                layer.digest
            ));
        }
        if layer.size == 0 {
            return Some(format!("layer {} is 0 bytes: the size pins the blob too", layer.digest));
        }
    }
    None
}

/// What is wrong with `recipe`'s `series`, if anything: it is one or more
/// numbers set apart by dots, and the version the recipe pins is in it.
fn series_problem(recipe: &Recipe) -> Option<String> {
    let series = recipe.series.as_deref()?;
    let numbers: Option<Vec<&str>> = series
        .split('.')
        .map(|part| (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())).then_some(part))
        .collect();
    let Some(numbers) = numbers else {
        return Some(format!("series {series} is not numbers set apart by dots, such as 3.5"));
    };
    let version: Vec<&str> = recipe.version.split(['.', '-', '+']).collect();
    if !version.starts_with(&numbers) {
        return Some(format!(
            "series {series} does not hold the version the recipe pins, {}",
            recipe.version
        ));
    }
    None
}

/// What is wrong with `recipe`'s `data_only`, if anything: its reason is
/// one line, and the port has a source to take the data from.
fn data_only_problem(recipe: &Recipe) -> Option<String> {
    let reason = recipe.data_only.as_deref()?;
    if reason.trim().is_empty() || reason.contains(['\n', '\r']) {
        return Some("data_only needs a reason of one line".to_string());
    }
    if recipe.source.git.is_empty() && recipe.source.url.is_empty() {
        return Some(
            "data_only goes with a source, git or url, that the data comes from".to_string(),
        );
    }
    if !recipe.crates.is_empty() || !recipe.modules.is_empty() {
        return Some("a port that takes only data builds no crates or Go modules".to_string());
    }
    None
}

/// What is wrong with the recipe's `[upstream]`, if anything. A port
/// pinned by a release archive has one: the project's repository and the
/// release's tag, or `none` with the reason there is no repository, so that
/// a missing repository is a decision in the recipe and not an oversight.
/// A port pinned by git has none, as its source is its upstream; a port
/// with no source of its own has none either.
fn upstream_problem(recipe: &Recipe) -> Option<String> {
    let archive = !recipe.source.url.is_empty();
    let Some(upstream) = &recipe.upstream else {
        return archive.then(|| {
            "a port pinned by a release archive needs [upstream]: git and tag, or `none` with \
             the reason the project has no git repository"
                .to_string()
        });
    };
    if !archive {
        return Some(
            "[upstream] goes with a release archive (url): a git source is its own upstream"
                .to_string(),
        );
    }
    let (git, tag) = (upstream.git.as_str(), upstream.tag.as_str());
    if let Some(reason) = &upstream.none {
        if !git.is_empty() || !tag.is_empty() {
            return Some("[upstream] is `none` or names git and tag, not both".to_string());
        }
        if reason.trim().is_empty() || reason.contains(['\n', '\r']) {
            return Some("[upstream] `none` needs a reason of one line".to_string());
        }
        return None;
    }
    if git.is_empty() || tag.is_empty() {
        return Some("[upstream] needs git and tag, or `none` with a reason".to_string());
    }
    let url = git.strip_prefix("https://").unwrap_or_default();
    if url.is_empty() || url.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Some(format!("[upstream] git `{git}` is not an https:// URL of a repository"));
    }
    // The scan passes the tag to `git ls-remote`, which reads it as a pattern.
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.+".contains(c);
    if !tag.chars().all(plain) || tag.starts_with(['-', '.']) {
        return Some(format!(
            "[upstream] tag `{tag}` is not a tag name of letters, digits, `-`, `_`, `.` and `+`"
        ));
    }
    if !tag_names_version(tag, &recipe.version) {
        return Some(format!(
            "[upstream] tag `{tag}` is not the release of version {}: move it with the archive",
            recipe.version
        ));
    }
    None
}

/// Whether `tag` names `version`: the runs of digits and of letters of the
/// version, as `3.7c` is 3, 7 and c, stand together in the tag's, as in
/// `curl-8_23_0` for 8.23.0. Another tag of the project, such as the next
/// release's, does not name it.
fn tag_names_version(tag: &str, version: &str) -> bool {
    let wanted = word_runs(version);
    !wanted.is_empty() && word_runs(tag).windows(wanted.len()).any(|run| run == wanted)
}

/// The runs of digits and the runs of letters in `text`, letters in lower
/// case; anything else ends a run.
fn word_runs(text: &str) -> Vec<String> {
    let mut runs: Vec<String> = Vec::new();
    let mut digits = None;
    for c in text.chars() {
        let kind = c.is_ascii_alphanumeric().then(|| c.is_ascii_digit());
        match kind {
            Some(_) if kind == digits => {
                if let Some(run) = runs.last_mut() {
                    run.push(c.to_ascii_lowercase());
                }
            }
            Some(_) => runs.push(c.to_ascii_lowercase().to_string()),
            None => {}
        }
        digits = kind;
    }
    runs
}

/// What is wrong with the recipe's Go modules, if anything: each is a
/// module path, a version and a SHA-256, and no two go to one place.
fn modules_problem(recipe: &Recipe) -> Option<String> {
    let mut dirs = std::collections::BTreeSet::new();
    for module in &recipe.modules {
        let what = format!("module `{}` `{}`", module.path, module.version);
        // Go's own rules are wider; these are what a path and a version
        // of the proxy's are made of, and keep the place a plain name.
        let path_ok = !module.path.is_empty()
            && module.path.split('/').all(|part| {
                !part.is_empty()
                    && !part.starts_with('.')
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
            });
        let version_ok = module.version.starts_with('v')
            && module.version.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.+".contains(&b));
        if !path_ok || !version_ok {
            return Some(format!("{what} is not a Go module's path and version"));
        }
        if !is_hex(&module.sha256, 64) {
            return Some(format!("{what}: `{}` is not a SHA-256", module.sha256));
        }
        if !dirs.insert(module.dir()) {
            return Some(format!("{what} goes where another module does, {}", module.dir()));
        }
    }
    None
}

/// What is wrong with the recipe's downloads, if anything: each is a
/// name and a version, an https:// URL of a file, a SHA-256 and a place in
/// the source, and no two go to one place.
fn downloads_problem(recipe: &Recipe) -> Option<String> {
    let mut paths = std::collections::BTreeSet::new();
    for download in &recipe.downloads {
        let what = format!("download `{}` `{}`", download.name, download.version);
        let plain = |s: &str| {
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
        };
        if !plain(&download.name) || !plain(&download.version) {
            return Some(format!("{what} is not a name and a version"));
        }
        if !download.url.starts_with("https://") || download.url.ends_with('/') {
            return Some(format!("{what}: `{}` is not an https:// URL of a file", download.url));
        }
        if !is_hex(&download.sha256, 64) {
            return Some(format!(
                "{what}: `{}` is not a SHA-256 in lower-case hexadecimal",
                download.sha256
            ));
        }
        if !inside(&download.path) {
            return Some(format!("{what}: `{}` is not a path inside the source", download.path));
        }
        if !paths.insert(download.path.as_str()) {
            return Some(format!("{what} goes where another download does, {}", download.path));
        }
    }
    None
}

/// What is wrong with the recipe's `[bootstrap]`, if anything: the oldest
/// release is a version, the download is an https:// URL of a zip pinned by
/// its SHA-256 and size, and the tree in the zip is a path inside it.
fn bootstrap_problem(recipe: &Recipe) -> Option<String> {
    let bootstrap = recipe.bootstrap.as_ref()?;
    if dotted_numbers(&bootstrap.minimum).is_none() {
        return Some(format!(
            "[bootstrap] minimum `{}` is not numbers set apart by dots, such as 1.24.6",
            bootstrap.minimum
        ));
    }
    let zip =
        Path::new(&bootstrap.url).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    if !bootstrap.url.starts_with("https://") || !zip {
        return Some(format!(
            "[bootstrap] url `{}` is not an https:// URL of a .zip file",
            bootstrap.url
        ));
    }
    if !is_hex(&bootstrap.sha256, 64) {
        return Some(format!("[bootstrap] sha256 `{}` is not a SHA-256", bootstrap.sha256));
    }
    if bootstrap.size == 0 {
        return Some("[bootstrap] size is the zip's size in bytes, not 0".to_string());
    }
    if !inside(&bootstrap.root) {
        return Some(format!("[bootstrap] root `{}` is not a path inside the zip", bootstrap.root));
    }
    None
}

/// The numbers of a version such as `1.24.6`, set apart by dots.
fn dotted_numbers(text: &str) -> Option<Vec<u64>> {
    text.split('.')
        .map(|part| if part.bytes().all(|b| b.is_ascii_digit()) { part.parse().ok() } else { None })
        .collect()
}

/// Whether `version`, the first line of a Go tree's VERSION file, such as
/// `go1.24.7`, is a release of Go that is `minimum`, such as `1.24.6`, or
/// later; `None` for a version that is no release's, as a tree built from
/// git has, `devel go1.27-...`. A release candidate or beta, such as
/// `go1.25rc1`, comes before the release it leads to.
fn go_release_at_least(version: &str, minimum: &str) -> Option<bool> {
    let rest = version.split_whitespace().next()?.strip_prefix("go")?;
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
    let (numbers, pre_release) = rest.split_at(end);
    let mut found = dotted_numbers(numbers)?;
    let mut wanted = dotted_numbers(minimum)?;
    // go1.25 is go1.25.0.
    let len = found.len().max(wanted.len());
    found.resize(len, 0);
    wanted.resize(len, 0);
    Some(if pre_release.is_empty() { found >= wanted } else { found > wanted })
}

/// The first path `recipe` names that leaves the tree it is taken from:
/// an extra source's place in the source, the source's paths, the
/// sysroot's files for the image (a directory ends in `/`), the notices
/// in the source or in the port's directory, and its npm and Python locks.
fn outside_path(recipe: &Recipe) -> Option<&str> {
    let image = recipe.image.iter().map(|p| p.strip_suffix('/').unwrap_or(p));
    let bundled = recipe.bundled.iter().flat_map(|b| b.notices.iter().map(String::as_str));
    recipe
        .extra
        .iter()
        .map(|e| e.path.as_str())
        .chain(recipe.source.paths.iter().map(String::as_str))
        .chain(image)
        .chain(recipe.notices.iter().map(String::as_str))
        .chain(bundled)
        .chain(recipe.npm.iter().map(|npm| npm.lock.as_str()))
        .chain(recipe.python.iter().map(|python| python.lock.as_str()))
        .find(|path| !inside(path))
}

/// Whether `path` is a relative path that stays inside the directory it
/// is relative to.
fn inside(path: &str) -> bool {
    !path.starts_with('/') && path.split('/').all(|part| !part.is_empty() && part != "..")
}

/// Whether `text` is `len` hexadecimal digits in lower case, as `sha256sum`
/// and git print them: a download is kept under its SHA-256, and a file
/// named with capitals would not be found again.
fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The host programs the toolchain is made of.
pub struct Toolchain {
    /// `out/toolchain`.
    pub dir: PathBuf,
    /// The first line of `clang --version`.
    pub version: String,
    clang: PathBuf,
    resource: PathBuf,
    builtins: PathBuf,
    tools: BTreeMap<&'static str, PathBuf>,
    /// The line of each LLVM tool's `--version` that names its version,
    /// by the tool's name in [`TOOLS`].
    tool_versions: BTreeMap<&'static str, String>,
}

/// The LLVM tools the toolchain wraps, by the name the wrapper gets.
pub const TOOLS: &[(&str, &str)] = &[
    ("ar", "llvm-ar"),
    ("ranlib", "llvm-ranlib"),
    ("nm", "llvm-nm"),
    ("strip", "llvm-strip"),
    ("objcopy", "llvm-objcopy"),
    ("readelf", "llvm-readelf"),
    ("ld", "ld.lld"),
];

/// The first of `clang-N` for N from the newest down to [`CLANG_MIN`], or
/// `clang`, that is on `PATH`.
fn find_newest_clang() -> Option<PathBuf> {
    (CLANG_MIN..CLANG_MIN + 10)
        .rev()
        .find_map(|major| process::find_program(format!("clang-{major}")))
        .or_else(|| process::find_program("clang"))
}

/// The major version in a line of a tool's `--version`: the first word
/// that starts with a digit and holds a dot, as 20 in `Ubuntu clang
/// version 20.1.2 (0ubuntu1)`, `Ubuntu LLD 20.1.2 (compatible with GNU
/// linkers)` and `LLVM version 20.1.2`.
fn major_in(line: &str) -> Option<u32> {
    let word = line
        .split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.'))?;
    word.split('.').next()?.parse().ok()
}

/// The first line of `program --version` that names a version, with that
/// version's major number. LLVM's tools print a line of their own before
/// it in some builds (`LLVM (http://llvm.org/):`).
fn tool_version(program: &Path) -> Option<(String, u32)> {
    let out = Command::new(program).arg("--version").output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| Some((line.trim().to_string(), major_in(line)?)))
}

/// Clang, [`CLANG_MIN`] or later, and the first line of its `--version`.
pub fn find_clang() -> Option<(PathBuf, String)> {
    let clang = find_newest_clang()?;
    let out = Command::new(&clang).arg("--version").output().ok()?;
    let version = String::from_utf8_lossy(&out.stdout).lines().next()?.to_string();
    let clangs = version.contains("clang version");
    (clangs && major_in(&version)? >= CLANG_MIN).then_some((clang, version))
}

/// The LLVM tool `name` of LLVM `major`, Clang's, and its version line:
/// `name-MAJOR` on `PATH`, or else `name` when it is that version. A tool
/// of another LLVM gives other files than CI's from the same sources (LLD
/// 18 writes an 8-byte build ID where LLD 20 writes 20 bytes), so it is
/// never taken.
///
/// # Errors
///
/// Says which tool is missing, or which version `name` is and where.
pub fn find_llvm_tool(name: &str, major: u32) -> std::result::Result<(PathBuf, String), String> {
    llvm_tool_among(name, major, |program| process::find_program(program))
}

/// [`find_llvm_tool`], with `find` for the search of `PATH`.
fn llvm_tool_among(
    name: &str,
    major: u32,
    find: impl Fn(&str) -> Option<PathBuf>,
) -> std::result::Result<(PathBuf, String), String> {
    let candidates = [find(&format!("{name}-{major}")), find(name)];
    let mut other = None;
    for path in candidates.into_iter().flatten() {
        match tool_version(&path) {
            Some((line, found)) if found == major => return Ok((path, line)),
            Some((_, found)) => other = other.or(Some((path, found))),
            None => {}
        }
    }
    Err(match other {
        Some((path, found)) => {
            format!("{name} is LLVM {found}'s ({}), not Clang's LLVM {major}", path.display())
        }
        None => format!("there is no {name}-{major} or {name} of LLVM {major} on PATH"),
    })
}

/// The LLVM tool `name` of the newest Clang's own LLVM, for the builds
/// that need a tool and not the whole toolchain (the kernel's AML
/// interpreter's archive).
pub fn find_clangs_tool(name: &str) -> Option<PathBuf> {
    let (_, version) = find_clang()?;
    find_llvm_tool(name, major_in(&version)?).ok().map(|(path, _)| path)
}

/// The apt line that installs LLD and the LLVM tools of LLVM `major`,
/// the packages CI installs.
pub fn llvm_packages(major: u32) -> String {
    format!("sudo apt install lld-{major} llvm-{major}")
}

/// `clang`'s resource directory, and compiler-rt's x86-64 builtins in it.
pub fn find_builtins(clang: &Path) -> Option<(PathBuf, PathBuf)> {
    let out = Command::new(clang).arg("-print-resource-dir").output().ok()?;
    let resource = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    // Distributions, Dukovo among them, put them in one of these.
    let builtins = [
        "lib/linux/libclang_rt.builtins-x86_64.a",
        "lib/x86_64-pc-linux-gnu/libclang_rt.builtins.a",
        "lib/x86_64-unknown-linux-gnu/libclang_rt.builtins.a",
        "lib/x86_64-redhat-linux-gnu/libclang_rt.builtins.a",
        "lib/x86_64-unknown-radix/libclang_rt.builtins.a",
    ]
    .iter()
    .map(|path| resource.join(path))
    .find(|path| path.is_file())?;
    Some((resource, builtins))
}

/// Finds Clang, LLD and the LLVM tools of Clang's own LLVM, and
/// compiler-rt's builtins.
///
/// # Errors
///
/// If one is missing, or LLD or a tool is another LLVM's than Clang's.
pub fn find_toolchain(ctx: &Ctx) -> Result<Toolchain> {
    let missing = || {
        Error::new(format!(
            "ports need Clang {CLANG_MIN} or later, LLD, compiler-rt and LLVM's tools"
        ))
        .hint("run `./ob doctor` to see what to install")
    };
    let (clang, version) = find_clang().ok_or_else(missing)?;
    let (resource, builtins) = find_builtins(&clang).ok_or_else(missing)?;
    let major = major_in(&version).ok_or_else(missing)?;
    let mut tools = BTreeMap::new();
    let mut tool_versions = BTreeMap::new();
    for (name, program) in TOOLS {
        let (path, line) = find_llvm_tool(program, major).map_err(|why| {
            Error::new(format!("LLD and LLVM's tools must be Clang's LLVM {major}: {why}"))
                .hint(llvm_packages(major))
        })?;
        tools.insert(*name, path);
        tool_versions.insert(*name, line);
    }
    Ok(Toolchain {
        dir: ctx.out.join("toolchain"),
        version,
        clang,
        resource,
        builtins,
        tools,
        tool_versions,
    })
}

impl Toolchain {
    /// The versions of the compiler and the other tools, as text: what a
    /// build that depends on the toolchain is stamped with.
    pub fn identity(&self) -> String {
        let mut text = self.version.clone();
        for (tool, version) in &self.tool_versions {
            text.push_str(&format!("\n{tool}: {version}"));
        }
        text
    }

    /// A toolchain of nothing but its folder, for tests of what reads no
    /// program of it.
    #[cfg(test)]
    pub fn bare(dir: PathBuf) -> Self {
        Self {
            dir,
            version: String::new(),
            clang: PathBuf::new(),
            resource: PathBuf::new(),
            builtins: PathBuf::new(),
            tools: BTreeMap::new(),
            tool_versions: BTreeMap::new(),
        }
    }

    /// What the toolchain is, a line for Clang and one for each LLVM tool
    /// by the program's name: what `toolchain.txt` beside a release
    /// build holds after rustc's line, and what a port's stamp counts.
    pub fn version_lines(&self) -> Vec<String> {
        let mut lines = vec![format!("clang: {}", self.version)];
        for (name, program) in TOOLS {
            if let Some(line) = self.tool_versions.get(name) {
                lines.push(format!("{program}: {line}"));
            }
        }
        lines
    }

    pub fn bin(&self) -> PathBuf {
        self.dir.join("bin")
    }

    /// The C++ headers the C library is built with: libstdc++'s
    /// freestanding ones, from the freestnd-cxx-hdrs port.
    fn cxx_headers(&self) -> PathBuf {
        self.dir.join("include/c++")
    }

    /// The Meson cross file for building the C library itself.
    pub fn libc_cross_file(&self) -> PathBuf {
        self.dir.join("meson/radix-libc.ini")
    }

    /// The Meson cross file for building programs and libraries.
    pub fn cross_file(&self) -> PathBuf {
        self.dir.join("meson/radix.ini")
    }

    /// LLVM's version, `20.1.2` in `Ubuntu clang version 20.1.2 (...)`.
    pub fn llvm_version(&self) -> String {
        self.version
            .split("clang version ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or("NOASSERTION")
            .to_string()
    }

    /// The C compiler wrapper.
    pub fn cc(&self) -> PathBuf {
        self.bin().join(format!("{TRIPLE}-cc"))
    }

    /// The C compiler wrapper by the name that rustc links with it by. Rustc
    /// tells from a linker's name what arguments it takes, and this is one
    /// it knows for a C compiler. Of [`Toolchain::cc`]'s it cannot tell, and
    /// gives it those of the target's own linker: in Rust for Dukovo, which
    /// has the target built in, that is LLD itself (ADR 1442).
    fn rust_linker(&self) -> PathBuf {
        self.bin().join(format!("{TRIPLE}-clang"))
    }

    /// The C++ compiler wrapper.
    pub fn cxx(&self) -> PathBuf {
        self.bin().join(format!("{TRIPLE}-c++"))
    }

    /// Clang itself, for what is not for Radix: GRUB and memtest86+.
    pub fn clang(&self) -> &Path {
        &self.clang
    }

    /// The LLVM tool that [`TOOLS`] names `name`, itself and not the
    /// wrapper for Radix.
    ///
    /// # Panics
    ///
    /// If [`TOOLS`] has no such name.
    pub fn host_tool(&self, name: &str) -> &Path {
        self.tools.get(name).unwrap_or_else(|| panic!("the toolchain has no {name}"))
    }

    /// Clang's C++ driver, beside Clang: clang++-20 for clang-20.
    fn clangxx(&self) -> PathBuf {
        let name = self.clang.file_name().and_then(|n| n.to_str()).unwrap_or("clang");
        self.clang.with_file_name(name.replacen("clang", "clang++", 1))
    }

    /// CMake's files for Radix: the toolchain file, and the platform
    /// files it finds Radix's description in.
    pub fn cmake(&self) -> PathBuf {
        self.dir.join("cmake")
    }

    /// The CMake toolchain file, for `-DCMAKE_TOOLCHAIN_FILE=`.
    pub fn cmake_toolchain_file(&self) -> PathBuf {
        self.cmake().join("radix.cmake")
    }

    /// Cargo for Radix: the wrapper that builds programs on Rust's
    /// standard library.
    pub fn cargo(&self) -> PathBuf {
        self.bin().join(format!("{TRIPLE}-cargo"))
    }

    /// The sysroot of Rust's standard library for Radix, which the
    /// rust-std port builds, with the crates the ports patch for Radix.
    pub fn rust(&self) -> PathBuf {
        self.dir.join("rust")
    }

    /// The library of compiler-rt's helpers that C and C++ programs link.
    pub fn builtins(&self) -> &Path {
        &self.builtins
    }

    /// The `[patch]` configurations of the crates the ports patch for
    /// Radix, one per crate, named `<name>-<version>.toml`.
    pub fn crate_patches(&self) -> PathBuf {
        self.rust().join("patches")
    }

    /// Go for Radix: the wrapper that builds programs in Go (ADR 0600).
    pub fn go(&self) -> PathBuf {
        self.bin().join(format!("{TRIPLE}-go"))
    }

    /// The Go modules the go-modules port patches for Radix, each in a
    /// folder named as [`GoModule::dir`] names it, and their `list`.
    pub fn go_modules(&self) -> PathBuf {
        self.dir.join("go-modules")
    }

    /// The autoconf site file for Radix, and what else configure scripts
    /// need beyond the wrappers.
    pub fn autotools(&self) -> PathBuf {
        self.dir.join("autotools")
    }

    /// Writes the wrapper scripts and cross files into `out/toolchain`.
    pub fn write(&self, ctx: &Ctx) -> Result<()> {
        // Every port's stamp counts every file of these folders, so one
        // that ob no longer writes must not stay in them: the stamps would
        // then depend on what a tree once held, and differ between a new
        // tree and an old one, or a restored cache (ADR 0920).
        for dir in [self.bin(), self.dir.join("meson"), self.autotools(), self.cmake()] {
            if dir.exists() {
                std::fs::remove_dir_all(&dir).context(|| format!("removing {}", dir.display()))?;
            }
        }
        process::create_dir(&self.bin())?;
        process::create_dir(&self.dir.join("meson"))?;
        process::create_dir(&self.autotools())?;
        process::create_dir(&self.cmake().join("Platform"))?;
        let sysroot = ctx.out.join("sysroot");
        let maps = crate::repro::cc_flags(ctx);
        write_script(&self.cc(), &self.compiler_script(&sysroot, &maps, false))?;
        write_script(&self.cxx(), &self.compiler_script(&sysroot, &maps, true))?;
        let linker = self.rust_linker();
        std::os::unix::fs::symlink(format!("{TRIPLE}-cc"), &linker)
            .context(|| format!("linking {}", linker.display()))?;
        let script = |name: &str, path: &Path| {
            format!(
                "#!/bin/sh\n# Written by ob (ob(1), PORTS): the Radix toolchain's {name}.\n\
                 exec '{}' \"$@\"\n",
                path.display()
            )
        };
        for (name, path) in &self.tools {
            write_script(&self.bin().join(format!("{TRIPLE}-{name}")), &script(name, path))?;
        }
        // Meson asks the C library's compiler, which is for no OS, for its
        // linker, and Clang may hand that to the host's GCC, as it does all
        // linking for no OS. GCC takes `-fuse-ld=lld` to mean the first
        // `ld.lld` on PATH: this one, the toolchain's own LLD, rather than
        // whichever the host has, if any (Ubuntu's lld-20 installs only
        // `ld.lld-20`).
        write_script(&self.bin().join("ld.lld"), &script("ld", &self.tools["ld"]))?;
        write_script(&self.cargo(), &self.cargo_script(ctx)?)?;
        write_script(&self.go(), &self.go_script(ctx)?)?;
        // Ports with GNU configure scripts (autoconf's) run them with this.
        write_script(
            &self.bin().join(format!("{TRIPLE}-configure")),
            include_str!("../autotools/configure.sh"),
        )?;
        write_file(
            &self.autotools().join("config.site"),
            include_str!("../autotools/config.site"),
        )?;
        write_file(&self.libc_cross_file(), &self.libc_cross(&sysroot, &maps))?;
        write_file(&self.cross_file(), &self.programs_cross())?;
        self.write_cmake(&sysroot)?;
        Ok(())
    }

    /// The C compiler: Clang for Linux's x86-64 ABI, which is Radix's
    /// (radix-posix(7)), with Linux's own macros taken away and Radix's
    /// given, the sysroot's headers only, and, when it links, the C
    /// library's start files, the C library and compiler-rt's builtins,
    /// without the functions and data it never uses (each is in a section
    /// of its own, as the C library's are, for the linker to drop). It
    /// links a static position-independent program, as system programs
    /// are; with `-dynamic`, which it takes away, a program that the
    /// dynamic linker starts (`/system/libraries/ld.so`), and with `-shared` a
    /// shared library, both on the shared C library, for bundles that ship
    /// libraries of their own (ADR 0071). Linux's target, rather than
    /// none, makes Clang link with LLD itself (for no OS it hands linking
    /// to the host's GCC). It names the checkout and the build directory by
    /// the names of [`crate::repro`] in `__FILE__`, assertions and debug
    /// information, so that a program does not depend on where it was
    /// built (ADR 0535).
    ///
    /// The C++ compiler is the same with Clang's C++ driver, libc++'s
    /// headers before the C library's (as libc++ needs: its own
    /// `<stdlib.h>` and the like wrap the C library's), and, when it
    /// links, libc++, libc++abi and libunwind before the C library (ADR
    /// 0090). `-nostdinc++` leaves out the headers and `-nostdlib++` or
    /// `-nodefaultlibs` the libraries, as libc++'s own build asks.
    fn compiler_script(&self, sysroot: &Path, maps: &[String], cxx: bool) -> String {
        let lib = sysroot.join("system/libraries");
        let (what, clang) =
            if cxx { ("C++ compiler", self.clangxx()) } else { ("C compiler", self.clang.clone()) };
        // What only C++ adds: the arguments that leave out libc++, its
        // headers, and its libraries.
        let (cases, headers, libraries) = if cxx {
            (
                "\t-nostdinc++)\n\t\tcxxinc= ;;\n\
                 \t-nostdlib++ | -nodefaultlibs)\n\t\tcxxlib= ;;\n",
                format!(
                    "[ -n \"$cxxinc\" ] && set -- -isystem '{}/system/include/c++/v1' \"$@\"\n\
                     set -- -nostdinc++ \"$@\"\n",
                    sysroot.display()
                ),
                "-lc++ -lc++abi -lunwind",
            )
        } else {
            ("", String::new(), "")
        };
        let mut s = String::new();
        let _ = write!(
            s,
            r#"#!/bin/sh
# Written by ob (ob(1), PORTS): the Radix toolchain's {what}.
# {version}
link=yes
mode=static
cxxinc=yes
cxxlib=yes
for arg do
	shift
	case $arg in
	-c | -S | -E | -M | -MM | -fsyntax-only | -print-* | -dump* | --version | -v | -'###')
		link= ;;
	-shared)
		mode=shared ;;
	-dynamic)
		mode=dynamic
		continue ;;
	# The target is this script's to choose: the cc crate names Rust's
	# (x86_64-unknown-radix-mlibc), which Clang does not know.
	--target=*)
		continue ;;
{cases}	esac
	set -- "$@" "$arg"
done
set -- -isystem '{sysroot}/system/include' -isystem '{resource}/include' \
	-fPIE -ffunction-sections -fdata-sections {maps}"$@"
{headers}set -- --target=x86_64-unknown-linux-musl \
	-U__linux__ -U__linux -Ulinux -U__gnu_linux__ \
	-D__radix__ -D__dukovo__ \
	--sysroot='{sysroot}' -nostdinc "$@"
if [ -n "$link" ]; then
	# The C library goes in as the program does, whichever way the
	# arguments left the linker (rustc's end with -Bdynamic).
	case $mode in
	static) start='{lib}/Scrt1.o' libc=-Bstatic; set -- -static-pie "$@" ;;
	dynamic) start='{lib}/Scrt1.o' libc=-Bdynamic
		set -- -pie -Wl,--dynamic-linker=/system/libraries/ld.so -Wl,--as-needed "$@" ;;
	shared) start= libc=-Bdynamic; set -- -Wl,--as-needed "$@" ;;
	esac
	[ -n "$cxxlib" ] && cxx='{libraries}' || cxx=
	# Some distributions' Clang asks for the last two by itself.
	set -- -fuse-ld=lld -nostdlib -Wl,-z,max-page-size=4096 -Wl,--gc-sections \
		-Wl,--hash-style=gnu -Wl,--build-id=sha1 \
		${{start:+"$start"}} '{lib}/crti.o' "$@" \
		-L'{lib}' -Wl,$libc $cxx -lc '{builtins}' '{lib}/crtn.o'
fi
exec '{clang}' "$@"
"#,
            version = self.version,
            maps = maps.iter().fold(String::new(), |all, flag| format!("{all}'{flag}' ")),
            sysroot = sysroot.display(),
            resource = self.resource.display(),
            lib = lib.display(),
            builtins = self.builtins.display(),
            clang = clang.display(),
        );
        s
    }

    /// CMake's toolchain file for Radix, and the platform files that
    /// describe it: a Unix whose programs and libraries are built as
    /// Linux's are (Radix's ABI is Linux's, radix-posix(7)), with its
    /// files under `/system` in the sysroot, where nothing of the host's
    /// is looked for.
    fn write_cmake(&self, sysroot: &Path) -> Result<()> {
        let tool = |name: &str| self.bin().join(format!("{TRIPLE}-{name}"));
        let mut text = format!(
            "# Written by ob (ob(1), PORTS): CMake's toolchain file for Radix.\n\
             list(APPEND CMAKE_MODULE_PATH \"{cmake}\")\n\
             set(CMAKE_SYSTEM_NAME Radix)\n\
             set(CMAKE_SYSTEM_PROCESSOR x86_64)\n\
             set(CMAKE_C_COMPILER \"{cc}\")\n\
             set(CMAKE_CXX_COMPILER \"{cxx}\")\n",
            cmake = self.cmake().display(),
            cc = self.cc().display(),
            cxx = self.cxx().display(),
        );
        for name in ["ar", "ranlib", "nm", "strip", "objcopy", "readelf"] {
            let _ =
                writeln!(text, "set(CMAKE_{} \"{}\")", name.to_uppercase(), tool(name).display());
        }
        let _ = write!(
            text,
            "set(CMAKE_SYSROOT \"{sysroot}\")\n\
             set(CMAKE_FIND_ROOT_PATH \"{sysroot}\")\n\
             set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)\n\
             set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)\n\
             set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)\n\
             set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)\n",
            sysroot = sysroot.display(),
        );
        write_file(&self.cmake_toolchain_file(), &text)?;
        // Read before the compilers are checked: what Radix is, and whose
        // compiler and linker settings it takes (CMake 3.28 and later).
        write_file(
            &self.cmake().join("Platform/Radix-Initialize.cmake"),
            "# Written by ob (ob(1), PORTS): Radix, for CMake.\n\
             set(UNIX 1)\n\
             set(CMAKE_EFFECTIVE_SYSTEM_NAME Linux)\n",
        )?;
        write_file(
            &self.cmake().join("Platform/Radix.cmake"),
            "# Written by ob (ob(1), PORTS): Radix, for CMake: Linux's\n\
             # settings, with /system first among the places to look.\n\
             include(Platform/Linux)\n\
             list(PREPEND CMAKE_SYSTEM_PREFIX_PATH /system)\n",
        )
    }

    /// The link to the toolchain's Rust folder that Cargo for Radix makes
    /// in a workspace's folder, and gives the patched crates through.
    pub const RUST_LINK: &str = ".radix-rust";

    /// Cargo for programs on Rust's standard library (ADR 0070), as
    /// `cargo` is used: `x86_64-radix-cargo build --release`. It builds for
    /// the x86_64-unknown-radix target against the rust-std port's
    /// sysroot, with the crates the ports patch for Radix in place of
    /// crates.io's (those the workspace's Cargo.lock names, so Cargo has no
    /// unused patches to warn of; all of them before there is one), given
    /// through a link to the toolchain's Rust folder, `.radix-rust`, in the
    /// workspace's folder, and links with the toolchain's C compiler, which
    /// the cc crate builds C with too. The pinned Rust toolchain builds,
    /// whatever a port's tree pins. Given `--target`, as maturin gives it
    /// the name of this target, it builds for that only, by its file,
    /// which the name stands for; the caller's `CARGO_ENCODED_RUSTFLAGS`
    /// follow its own flags.
    fn cargo_script(&self, ctx: &Ctx) -> Result<String> {
        self.cargo_script_of(ctx, None, &ctx.root.join(crate::userspace::STD_TARGET_FOLDER))
    }

    /// Writes at `path` Cargo for Radix as [`Toolchain::cargo`] is, which
    /// has rustc take the target's description from the folder `targets`.
    ///
    /// # Errors
    ///
    /// If the file cannot be written.
    pub fn write_cargo_with(&self, ctx: &Ctx, targets: &Path, path: &Path) -> Result<()> {
        write_script(path, &self.cargo_script_of(ctx, None, targets)?)
    }

    /// Writes at `path` Cargo for Radix as [`Toolchain::cargo`] is, which
    /// gives Cargo no patched crate but those of `crates`, each a
    /// `<name>-<version>`: `ob app` names the ones an app reaches.
    ///
    /// # Errors
    ///
    /// If the file cannot be written.
    pub fn write_cargo_of(&self, ctx: &Ctx, crates: &[String], path: &Path) -> Result<()> {
        let targets = ctx.root.join(crate::userspace::STD_TARGET_FOLDER);
        write_script(path, &self.cargo_script_of(ctx, Some(crates), &targets)?)
    }

    fn cargo_script_of(
        &self,
        ctx: &Ctx,
        only: Option<&[String]>,
        targets: &Path,
    ) -> Result<String> {
        // Empty for the toolchain's own wrapper, whose text the ports'
        // stamps count.
        let only = only.map_or_else(String::new, |crates| {
            format!(
                "\tcase ' {} ' in\n\t*\" $crate \"*) ;;\n\t*) continue ;;\n\tesac\n",
                crates.join(" ")
            )
        });
        let channel = rust_channel(ctx)?;
        let tool = |name: &str| self.bin().join(format!("{TRIPLE}-{name}"));
        Ok(format!(
            r#"#!/bin/sh
# Written by ob (ob(1), PORTS): Cargo for Radix's programs on Rust's
# standard library.
if [ $# -eq 0 ]; then
	echo "usage: {TRIPLE}-cargo command [argument...]" >&2
	exit 2
fi
command=$1
shift
# The workspace's Cargo.lock: beside --manifest-path, or here or above.
dir=.
take=
for arg do
	[ -n "$take" ] && dir=$(dirname "$arg")
	take=
	case $arg in
	--manifest-path) take=yes ;;
	--manifest-path=*) dir=$(dirname "${{arg#*=}}") ;;
	esac
done
dir=$(cd "$dir" && pwd) || exit
lock=
while [ -z "$lock" ]; do
	if [ -f "$dir/Cargo.lock" ]; then
		lock=$dir/Cargo.lock
	elif [ "$dir" = / ]; then
		break
	fi
	dir=$(dirname "$dir")
done
# The patched crates, which are in the toolchain's Rust folder, are given
# through a link to it in the workspace's folder: Cargo names a crate
# inside the workspace by its path from there, and one outside by its
# whole path, which every name Cargo gives what it builds would then hold
# (ADR 0535).
link=
if [ -n "$lock" ]; then
	link=${{lock%/*}}/{link}
	if [ "$(readlink "$link" 2>/dev/null)" != '{rust}' ]; then
		if [ -e "$link" ] && [ ! -L "$link" ]; then
			link=
		else
			ln -sfn '{rust}' "$link" 2>/dev/null || link=
		fi
	fi
fi
for patch in '{patches}'/*.toml; do
	[ -f "$patch" ] || continue
	crate=${{patch##*/}}
	crate=${{crate%.toml}}
	name=${{crate%-*}}
	if [ -n "$lock" ] && ! grep -qx "name = \"$name\"" "$lock"; then
		continue
	fi
{only}	path=$(sed -n 's/^path = "\(.*\)"$/\1/p' "$patch")
	rest=${{path#'{rust}'/}}
	if [ -n "$link" ] && [ "$rest" != "$path" ] && [ -d "$link/$rest" ]; then
		table=$name-$(printf '%s' "${{crate##*-}}" | tr . _)
		set -- --config "patch.crates-io.$table.package=\"$name\"" \
			--config "patch.crates-io.$table.path=\"$link/$rest\"" "$@"
	else
		set -- --config "$patch" "$@"
	fi
done
# The target: this one, unless the caller gives --target, as maturin does:
# two --target options would build for both. Rust finds its description by
# the name, in RUST_TARGET_PATH, for a compiler that is told unstable
# options are meant.
given=
for arg do
	case $arg in
	--) break ;;
	--target | --target=*) given=yes ;;
	esac
done
case $command in
build | b | check | c | clippy | doc | d | fetch | run | r | rustc | test | t | tree)
	[ -n "$given" ] || set -- --target '{name}' "$@" ;;
esac
export RUST_TARGET_PATH='{targets}'
unset RUSTFLAGS CARGO_BUILD_RUSTFLAGS CARGO_BUILD_TARGET
us=$(printf '\037')
export RUSTUP_TOOLCHAIN='{channel}'
# The caller's own CARGO_ENCODED_RUSTFLAGS follow ours: maturin gives
# -C target-feature=-crt-static for a shared library that way.
export CARGO_ENCODED_RUSTFLAGS='--sysroot={rust}'"$us"-Zunstable-options{remaps}${{CARGO_ENCODED_RUSTFLAGS:+"$us$CARGO_ENCODED_RUSTFLAGS"}}
# rustdoc, which builds the examples in the documentation as tests, needs
# the same standard library and target.
export CARGO_ENCODED_RUSTDOCFLAGS='--sysroot={rust}'"$us"-Zunstable-options${{CARGO_ENCODED_RUSTDOCFLAGS:+"$us$CARGO_ENCODED_RUSTDOCFLAGS"}}
export CARGO_TARGET_X86_64_UNKNOWN_RADIX_LINKER='{linker}'
export CC_x86_64_unknown_radix='{cc}'
export AR_x86_64_unknown_radix='{ar}'
# tree-sitter's own endian.h knows the systems that have one by name, and
# asks this of the others (ADR 1358).
export CFLAGS_x86_64_unknown_radix='-O2 -DHAVE_ENDIAN_H{c_remaps}'
export CARGO_FUTURE_INCOMPAT_REPORT_FREQUENCY=never
exec cargo "$command" "$@"
"#,
            patches = self.crate_patches().display(),
            link = Self::RUST_LINK,
            // The flags are separated by the unit separator, as Cargo reads
            // them from CARGO_ENCODED_RUSTFLAGS.
            remaps = crate::repro::rustc_flags(ctx)
                .iter()
                .fold(String::new(), |all, flag| format!("{all}\"$us\"'{flag}'")),
            c_remaps = crate::repro::crates_cc_flags(ctx)
                .iter()
                .fold(String::new(), |all, flag| format!("{all} {flag}")),
            targets = targets.display(),
            name = crate::userspace::STD_TARGET_NAME,
            rust = self.rust().display(),
            linker = self.rust_linker().display(),
            cc = self.cc().display(),
            ar = tool("ar").display(),
        ))
    }

    /// The link to the toolchain's patched Go modules that Go for Radix
    /// makes in a module's folder, and gives them through.
    pub const GO_LINK: &str = ".radix-go";

    /// Go for programs in Go (ADR 0600), as `go` is used in a module's
    /// folder: `x86_64-radix-go build -o prog ./cmd/prog`. It builds for
    /// GOOS=radix with the toolchain's Go, and gives the program the
    /// modules the go-modules port patches for Radix in place of the
    /// proxy's, those its go.sum names, through a module file of its own
    /// beside go.mod, `.radix-go.mod`: go.mod and its `replace` lines. A
    /// patched module whose code needs a newer Go than go.mod's `go` line
    /// raises it there, with `godebug default=` the old line, so the
    /// program keeps the run-time defaults of the Go it names. Every other
    /// module comes from Go's module proxy, checked against go.sum, which
    /// nothing changes: one go.sum does not name stops the build. With
    /// `--host` first, it builds for the build machine instead, with the
    /// same modules: a generator a program runs as it builds, say. With
    /// `--cgo` first, it builds a Radix program's C code too, with the
    /// toolchain's compilers in their `-dynamic` mode, as ob builds Go's
    /// own cgo tests (ADRs 0357 and 0901); without it, cgo is off.
    fn go_script(&self, ctx: &Ctx) -> Result<String> {
        let go_root = self.dir.join("go");
        let caches = ctx.target.join("go");
        let cc = crate::golang::compiler_command(ctx, &self.dir, "cc")?;
        let cxx = crate::golang::compiler_command(ctx, &self.dir, "c++")?;
        Ok(format!(
            r#"#!/bin/sh
# Written by ob (ob(1), PORTS): Go for Radix's programs.
set -eu
me={TRIPLE}-go
modules='{modules}'
host=
cgo=
while :; do
	case ${{1:-}} in
	--host) host=yes ;;
	--cgo) cgo=yes ;;
	*) break ;;
	esac
	shift
done
if [ -n "$host" ] && [ -n "$cgo" ]; then
	echo "$me: --cgo builds C code for Radix, and --host builds for this machine" >&2
	exit 1
fi
# The module: go.mod here or above.
dir=$(pwd)
until [ -f "$dir/go.mod" ]; do
	if [ "$dir" = / ]; then
		echo "$me: no go.mod in $(pwd) or above" >&2
		exit 1
	fi
	dir=$(dirname "$dir")
done
case $dir in
*[[:space:]]*)
	echo "$me: $dir holds a space, which GOFLAGS cannot" >&2
	exit 1
	;;
esac
# The patched modules are given through a link to them in the module's
# folder, so that the program's build information names them by a path
# from there, whatever the folder is (ADR 0535).
link=$dir/{link}
if [ -e "$link" ] && [ ! -L "$link" ]; then
	echo "$me: $link is in the way" >&2
	exit 1
fi
ln -sfn "$modules" "$link"
sum=$dir/go.sum
[ -f "$sum" ] || sum=/dev/null
# go.sum names a module as `PATH VERSION h1:...` or `PATH VERSION/go.mod
# h1:...`; the list, as `PATH VERSION FOLDER all|one GO`, GO being the
# oldest Go its code builds with. Go compares versions such as 1.22 and
# 1.19.0 number by number.
awk -v list="$modules/list" -v me="$me" '
function older(a, b, x, y, n, m, i) {{
	n = split(a, x, ".")
	m = split(b, y, ".")
	for (i = 1; i <= (n > m ? n : m); i++) {{
		if (x[i] + 0 != y[i] + 0) return x[i] + 0 < y[i] + 0
	}}
	return 0
}}
BEGIN {{
	while ((getline line < list) > 0) {{
		split(line, f, " ")
		count++
		path[count] = f[1]; version[count] = f[2]; folder[count] = f[3]
		every[count] = f[4] == "all"; needs[count] = f[5]
	}}
}}
FILENAME == ARGV[1] {{
	v = $2
	sub(/\/go\.mod$/, "", v)
	named[$1] = 1
	named[$1 " " v] = 1
	next
}}
/^go[ \t]/ {{ go = $2 }}
/^replace[ \t]*\(/ {{ block = 1; lines[++total] = $0; next }}
block && /^[ \t]*\)/ {{ block = 0 }}
block && NF {{ replaced[$1] = 1 }}
$1 == "replace" && !block {{ replaced[$2] = 1 }}
{{ lines[++total] = $0 }}
END {{
	old = go == "" ? "1.16" : go
	top = old
	for (i = 1; i <= count; i++) {{
		if (!(every[i] ? named[path[i]] : named[path[i] " " version[i]])) continue
		if (path[i] in replaced) {{
			print me ": go.mod replaces " path[i] ", which Radix needs patched" > "/dev/stderr"
			exit 1
		}}
		use[i] = 1
		if (older(top, needs[i])) top = needs[i]
	}}
	for (j = 1; j <= total; j++) {{
		if (top != old && lines[j] ~ /^go[ \t]/) print "go " top
		else print lines[j]
	}}
	if (top != old) {{
		if (go == "") print "go " top
		print "godebug default=go" old
	}}
	for (i = 1; i <= count; i++) {{
		if (use[i]) print "replace " path[i] (every[i] ? "" : " " version[i]) " => ./{link}/" folder[i]
	}}
}}' "$sum" "$dir/go.mod" >"$dir/.radix-go.mod"
cp "$sum" "$dir/.radix-go.sum"
unset GOBIN GODEBUG GOEXPERIMENT GOFIPS140 GOINSECURE GONOPROXY GONOSUMDB GOPRIVATE GOVCS
unset GOOS GOARCH GOAMD64
[ -n "$host" ] || export GOOS=radix GOARCH=amd64 GOAMD64=v1
# Go splits CC and CXX into words itself: each compiler's path is in
# quotes of its own inside the value, then its mode.
if [ -n "$cgo" ]; then
	export CGO_ENABLED=1 CC={cc} CXX={cxx}
else
	export CGO_ENABLED=0
fi
export GOROOT='{root}' GOTOOLCHAIN=local GOTELEMETRY=off GOENV=off GOWORK=off
export GOPROXY={proxy} GOSUMDB=off
export GOFLAGS="-mod=readonly -modfile=$dir/.radix-go.mod -trimpath -buildvcs=false -modcacherw"
export GOCACHE='{cache}' GOMODCACHE='{modcache}' GOPATH='{path}'
exec '{root}/bin/go' "$@"
"#,
            modules = self.go_modules().display(),
            link = Self::GO_LINK,
            root = go_root.display(),
            proxy = GO_PROXY,
            cache = caches.join("cache").display(),
            modcache = go_module_cache(ctx).display(),
            path = caches.join("path").display(),
            cc = crate::deploy::quote(&cc),
            cxx = crate::deploy::quote(&cxx),
        ))
    }

    /// The cross file the C library is built with: Clang for no OS, so
    /// that nothing of Linux's (ifuncs, say) leaks in; `unknown-attributes`
    /// as an error makes mlibc's ifunc check fail, as it must there. The
    /// sysroot's headers come after all others, for the kernel's
    /// (`radix/`) only: the C library has its own.
    ///
    /// It is linked for the target that programs are (`compiler_script`):
    /// for no OS, Clang 21 and older hand linking to the host's GCC, and 23
    /// makes no shared library.
    fn libc_cross(&self, sysroot: &Path, maps: &[String]) -> String {
        let clangxx = self.clangxx();
        format!(
            "# Written by ob (ob(1), PORTS): Meson's cross file for the C library.\n\
             [binaries]\n\
             c = ['{clang}', '--target=x86_64-unknown-none-elf', '-nostdinc', '-isystem', '{res}/include']\n\
             cpp = ['{clangxx}', '--target=x86_64-unknown-none-elf', '-nostdinc', '-nostdinc++', \
             '-isystem', '{cxx}', '-isystem', '{res}/include', '-D_GNU_SOURCE']\n\
             ar = '{ar}'\n\
             strip = '{strip}'\n\
             c_ld = 'lld'\n\
             cpp_ld = 'lld'\n\
             \n\
             [built-in options]\n\
             c_args = ['-fPIC', '-ffunction-sections', '-fdata-sections', '-D__radix__', \
             '-D__dukovo__', '-D__unix__', '-idirafter', '{radix}'{maps}]\n\
             cpp_args = ['-fPIC', '-ffunction-sections', '-fdata-sections', \
             '-Werror=unknown-attributes', '-D__radix__', '-D__dukovo__', '-D__unix__', \
             '-idirafter', '{radix}'{maps}]\n\
             c_link_args = ['--target=x86_64-unknown-linux-musl', '-nostdlib', \
             '-Wl,--hash-style=gnu', '-Wl,--build-id=sha1', '{builtins}']\n\
             cpp_link_args = ['--target=x86_64-unknown-linux-musl', '-nostdlib', \
             '-Wl,--hash-style=gnu', '-Wl,--build-id=sha1', '{builtins}']\n\
             \n{host}",
            clang = self.clang.display(),
            clangxx = clangxx.display(),
            res = self.resource.display(),
            cxx = self.cxx_headers().display(),
            ar = self.tools["ar"].display(),
            strip = self.tools["strip"].display(),
            radix = sysroot.join("system/include").display(),
            maps = maps.iter().fold(String::new(), |all, flag| format!("{all}, '{flag}'")),
            builtins = self.builtins.display(),
            host = HOST_MACHINE,
        )
    }

    /// The cross file programs and libraries are built with.
    fn programs_cross(&self) -> String {
        let tool = |name: &str| self.bin().join(format!("{TRIPLE}-{name}"));
        format!(
            "# Written by ob (ob(1), PORTS): Meson's cross file for Radix.\n\
             [binaries]\n\
             c = '{cc}'\n\
             cpp = '{cxx}'\n\
             ar = '{ar}'\n\
             strip = '{strip}'\n\
             nm = '{nm}'\n\
             \n{host}",
            cc = self.cc().display(),
            cxx = self.cxx().display(),
            ar = tool("ar").display(),
            strip = tool("strip").display(),
            nm = tool("nm").display(),
            host = HOST_MACHINE,
        )
    }
}

/// Meson's description of the machine programs run on.
const HOST_MACHINE: &str = "[host_machine]\n\
system = 'radix'\n\
cpu_family = 'x86_64'\n\
cpu = 'x86_64'\n\
endian = 'little'\n";

pub fn write_file(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).context(|| format!("writing {}", path.display()))
}

/// Writes `text` to `path` as an executable file.
///
/// # Errors
///
/// If the file cannot be written.
pub fn write_script(path: &Path, text: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    write_file(path, text)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .context(|| format!("making {} executable", path.display()))
}

/// The ports, built, and the toolchain they were built with.
pub struct Ports {
    pub toolchain: Toolchain,
    /// Every port, each after those it needs.
    pub ports: Vec<Port>,
}

/// The channel of the Rust toolchain the tree pins (`rust-toolchain.toml`),
/// which the wrappers for Radix select through `RUSTUP_TOOLCHAIN`.
///
/// # Errors
///
/// If the file cannot be read or names no channel.
pub fn rust_channel(ctx: &Ctx) -> Result<String> {
    let pin = ctx.root.join("rust-toolchain.toml");
    let text = std::fs::read_to_string(&pin).context(|| format!("reading {}", pin.display()))?;
    text.lines()
        .find_map(|line| line.strip_prefix("channel = "))
        .map(|value| value.trim().trim_matches('"').to_string())
        .ok_or_else(|| Error::new(format!("{} names no channel", ctx.display(&pin))))
}

/// The source of `recipe` as fetched, fetching it if it is not there: none
/// for a port that has no source of its own.
pub fn fetch_source(ctx: &Ctx, recipe: &Recipe) -> Result<Option<PathBuf>> {
    let source = &recipe.source;
    Ok(if !source.url.is_empty() {
        let archive = fetch_archive(ctx, &recipe.name, source)?;
        Some(if source.rust_src { rust_library(&archive)? } else { archive })
    } else if source.is_image() {
        Some(fetch_image(ctx, &recipe.name, source)?)
    } else if !source.git.is_empty() {
        Some(fetch(ctx, &recipe.name, &source.git, &source.commit, &source.paths)?)
    } else {
        None
    })
}

/// The extra source `extra` as fetched, fetching it if it is not there.
pub fn fetch_extra(ctx: &Ctx, extra: &Extra) -> Result<PathBuf> {
    let name = extra.path.rsplit('/').next().unwrap_or(&extra.path);
    fetch(ctx, name, &extra.git, &extra.commit, &[])
}

/// Which of the ports that no image needs a build of the ports takes: every
/// build takes the others. A port that is not taken is not fetched, built,
/// packed or removed, and neither is a port that needs one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortSet {
    /// Those with a `[bundle]`, which are the catalog's, and the ports that
    /// those alone are built with ([`FOR_BUNDLES`]). `./ob ports` takes them,
    /// and so does a boot test that installs bundles.
    pub bundles: bool,
    /// Those with a `[python]`, the bundles of Python applications (ADR
    /// 0934). Their packages come from the wheels in `out/wheels`, which
    /// `./ob wheels` builds on the other ports, so such a port is built
    /// only after both (ADR 0936), as [`build_and_pack_with_wheels`] does:
    /// one whose wheels are not built fails, saying to run `./ob wheels`
    /// first. `./ob ports --no-python-apps` leaves them out.
    pub python_apps: bool,
    /// The compilers that run on Dukovo, which take hours to build (ADR
    /// 1442): `./ob ports --compilers` alone takes them.
    pub compilers: bool,
    /// Of the ports an image does not need, only those of this part of them,
    /// as `./ob ports --part` builds them (ADR 1450).
    pub part: Option<Part>,
}

/// One of several even parts of the ports that no image needs, each built by a
/// machine of its own where every port has to be built: part `number`, from 1,
/// of `of`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    number: usize,
    of: usize,
}

impl std::str::FromStr for Part {
    type Err = Error;

    /// A part as `--part` takes it: `2/3`.
    fn from_str(text: &str) -> Result<Self> {
        let part = text.split_once('/').and_then(|(number, of)| {
            Some(Self { number: number.parse().ok()?, of: of.parse().ok()? })
        });
        match part {
            Some(part) if (1..=part.of).contains(&part.number) => Ok(part),
            _ => Err(Error::new(format!("`{text}` is no part of the ports"))
                .hint("the second of three parts is `2/3`")),
        }
    }
}

impl PortSet {
    /// Without any of them: what Dukovo itself is built with (ADR 1448), and
    /// so what every build of the ports takes that a command makes on its
    /// way to something else.
    pub const IMAGE: Self =
        Self { bundles: false, python_apps: false, compilers: false, part: None };

    /// The bundles that are built on the ports alone.
    pub const BASE: Self = Self { bundles: true, ..Self::IMAGE };
}

/// The ports without a `[bundle]` that only bundles and wheels are built
/// with, which no image needs. One that is missing here is built for an image
/// too, which takes time; one that the image's programs link must not be here.
const FOR_BUNDLES: &[&str] = &[
    "abseil-cpp",
    "freetype",
    "go",
    "go-modules",
    "libedit",
    "libiconv",
    "libjpeg-turbo",
    "libwebp",
    "libxml2",
    "libxslt",
    "libyaml",
    "maturin",
    "re2",
];

/// The minutes that a build takes on CI's runners of each port that no image
/// needs and that takes two or more, rounded, as measured on 2027-01-01. They
/// make the parts of [`Part`] even, and nothing else depends on them: a port
/// that is missing here, or whose time changed, makes one part longer.
const MINUTES: &[(&str, u32)] = &[
    ("caddy", 2),
    ("cmake", 11),
    ("glab", 2),
    ("go", 4),
    ("go-radix", 5),
    ("maturin", 2),
    ("meander", 6),
    ("mosaic", 5),
    ("ollama", 12),
    ("perl", 3),
    ("php", 3),
    ("postgresql", 3),
    ("python", 7),
    ("python3.12", 6),
    ("qemu", 6),
    ("rubble", 5),
    ("suits", 5),
    ("zappers", 5),
];

/// The seconds that every other of them counts for.
const SHORT_PORT: u32 = 20;

/// Builds every port of [`PortSet::IMAGE`] that changed, in order, and
/// returns them: what the commands that build on the ports need, `./ob
/// build` first among them.
pub fn build_all(ctx: &Ctx, rebuild: &[String]) -> Result<Ports> {
    build_ports(ctx, rebuild, false, PortSet::IMAGE)
}

/// Builds every port of `set` that changed, as [`build_all`] does, and
/// packs the bundles of the ports the catalog carries into out/bundles
/// (ADR 0370).
pub fn build_and_pack(ctx: &Ctx, rebuild: &[String], set: PortSet) -> Result<Ports> {
    build_ports(ctx, rebuild, true, set)
}

/// Builds every port that changed and packs the catalog's bundles, the
/// Python applications' too, as `./ob ports` and `./ob catalog sign` do:
/// the other ports, then the wheels on them, each built again only when
/// what it is built from changed, then those ports on the wheels (ADRs
/// 0936 and 1141). Each port `rebuild` names is built again in the step
/// that builds it. `compilers` is whether the compilers are taken too.
pub fn build_and_pack_with_wheels(ctx: &Ctx, rebuild: &[String], compilers: bool) -> Result<Ports> {
    let (first, all) = (
        PortSet { compilers, ..PortSet::BASE },
        PortSet { compilers, python_apps: true, ..PortSet::BASE },
    );
    let apps = left_out(&recipes(ctx)?, PortSet { compilers: true, ..first });
    let (later, now): (Vec<String>, Vec<String>) =
        rebuild.iter().cloned().partition(|name| apps.contains_key(name));
    build_and_pack(ctx, &now, first)?;
    crate::wheels::build_all(ctx, &[])?;
    build_and_pack(ctx, &later, all)
}

fn build_ports(ctx: &Ctx, rebuild: &[String], pack: bool, set: PortSet) -> Result<Ports> {
    let toolchain = find_toolchain(ctx)?;
    toolchain.write(ctx)?;
    let recipes = recipes(ctx)?;
    let left_out = left_out(&recipes, set);
    let again = rebuilt(&recipes, rebuild, &left_out)?;
    if !rebuild.is_empty() {
        let brought: Vec<&str> = again
            .iter()
            .map(String::as_str)
            .filter(|name| !rebuild.iter().any(|r| r == name))
            .collect();
        let named = rebuild.join(", ");
        step(&if brought.is_empty() {
            format!("Building {named} again; no other port needs it")
        } else {
            format!("Building {named} again, with the ports that need it: {}", brought.join(", "))
        });
    }
    let stamps = stamps(ctx, &toolchain, &recipes)?;
    let mut lists = install_lists(ctx)?;
    check_listed(ctx, &lists)?;
    uninstall_gone(ctx, &recipes, &mut lists)?;
    let mut ports = Vec::new();
    if !set.bundles {
        step(&format!(
            "{} of the {} ports are for bundles, and left out: `./ob ports` builds them",
            left_out.len(),
            recipes.len()
        ));
    }
    for (recipe, dir) in recipes {
        if let Some(why) = left_out.get(&recipe.name) {
            if set.bundles {
                step(&format!("Port {} {} is left out: {why}", recipe.name, recipe.version));
            }
            continue;
        }
        let source = fetch_source(ctx, &recipe)?;
        let mut extras = Vec::new();
        for extra in &recipe.extra {
            extras.push(fetch_extra(ctx, extra)?);
        }
        let mut crates = Vec::new();
        for krate in &recipe.crates {
            crates.push(fetch_crate(ctx, krate)?);
        }
        let mut modules = Vec::new();
        for module in &recipe.modules {
            modules.push(fetch_go_module(ctx, module)?);
        }
        // Fetched whether or not the port is built, as the licenses of
        // the files its bundle holds are read from them.
        for download in &recipe.downloads {
            fetch_download(ctx, download)?;
        }
        // Fetched whether or not the port is built, as the licenses of the
        // packages its bundle holds are read from them.
        if let Some(npm) = &recipe.npm {
            let packages = crate::npm::read_lock(&dir.join(&npm.lock))?;
            crate::npm::fetch(ctx, &recipe.name, &packages)?;
        }
        let port = Port { recipe, dir, source, extras, crates, modules };
        let recipe = &port.recipe;
        let stamp = stamps[&recipe.name];
        let stamp_file = stamp_path(ctx, &recipe.name);
        let built = std::fs::read_to_string(&stamp_file).ok() == Some(stamp_line(stamp));
        // A bundle's port is packed from the folder it installed into, and
        // its licenses from the sources of the crates it linked and of the
        // Go modules, in Go's module cache. A cache can bring the stamp
        // back without them: CI's prunes Cargo's registry to the
        // workspace's crates. The crates are fetched again by themselves,
        // in seconds where building the port again takes minutes.
        let installed = crate::bundles::staging(ctx, &recipe.name).is_dir();
        if built && pack && recipe.bundle.is_some() && installed {
            crate::licenses::fetch_crates(ctx, &recipe.name)?;
        }
        let staged = !pack
            || recipe.bundle.is_none()
            || (installed
                && crate::licenses::crates_fetched(ctx, &recipe.name)
                && crate::licenses::go_modules_fetched(ctx, &recipe.name));
        let wheels_changed = recipe.python.is_some()
            && crate::python_packages::wheels_changed(ctx, &info_dir(ctx, &recipe.name));
        if built && staged && !again.contains(&recipe.name) && !wheels_changed {
            step(&format!("Port {} {} is up to date", recipe.name, recipe.version));
        } else {
            build_listed(ctx, &toolchain, &port, stamp, &mut lists)?;
            // A port of Rust's standard library must agree with the C
            // library it calls.
            if recipe.source.rust_src {
                crate::libc_check::check(ctx, &toolchain)?;
            }
            write_file(&stamp_file, &stamp_line(stamp))?;
        }
        ports.push(port);
    }
    let ports = Ports { toolchain, ports };
    if pack {
        crate::bundles::pack_all(ctx, &ports)?;
    }
    Ok(ports)
}

/// Every port's stamp, by name: what `./ob ports` compares with the stamp
/// each port was last built with, to know whether to build it again. A
/// stamp counts nothing a port's build makes, only what ob writes before
/// the first port builds (the toolchain's wrappers and cross files, the
/// system call headers) and the stamps of the ports it needs, so all of
/// them are known before anything is fetched or built.
fn stamps(
    ctx: &Ctx,
    toolchain: &Toolchain,
    recipes: &[(Recipe, PathBuf)],
) -> Result<BTreeMap<String, u64>> {
    let mut stamps = BTreeMap::new();
    for (recipe, dir) in recipes {
        let stamp = inputs_hash(ctx, dir, toolchain, recipe, &stamps)?;
        stamps.insert(recipe.name.clone(), stamp);
    }
    Ok(stamps)
}

/// `./ob ports stamps`: each port's name and the stamp `./ob ports` would
/// build it to, one port a line, without fetching or building anything;
/// of the ports of `set` alone. CI names its cache of the built ports by
/// them (ADR 0920), so that a run whose stamps a cache already holds builds
/// nothing, and its Ports job leaves the Python applications out of both
/// (ADR 0936).
///
/// # Errors
///
/// When the toolchain is missing or a port's files cannot be read.
pub fn print_stamps(ctx: &Ctx, set: PortSet) -> Result<()> {
    let toolchain = find_toolchain(ctx)?;
    toolchain.write(ctx)?;
    for (name, stamp) in taken_stamps(ctx, &toolchain, &recipes(ctx)?, set)? {
        println!("{name} {stamp:016x}");
    }
    Ok(())
}

/// The stamps of the ports of `recipes` that a build of `set` takes, by
/// name: those [`left_out`] does not name.
fn taken_stamps(
    ctx: &Ctx,
    toolchain: &Toolchain,
    recipes: &[(Recipe, PathBuf)],
    set: PortSet,
) -> Result<BTreeMap<String, u64>> {
    let left_out = left_out(recipes, set);
    let mut stamps = stamps(ctx, toolchain, recipes)?;
    stamps.retain(|name, _| !left_out.contains_key(name));
    Ok(stamps)
}

/// The ports of `recipes`, in the order they build, that a build of `set`
/// leaves out, each with why: those `set` does not take, and each that
/// needs one of those, directly or through others.
fn left_out(recipes: &[(Recipe, PathBuf)], set: PortSet) -> BTreeMap<String, String> {
    let parts = set.part.map(|part| (part, parts(recipes, set, part.of)));
    let mut out = BTreeMap::new();
    for (recipe, _) in recipes {
        let why = if recipe.python.is_some() && !set.python_apps {
            "a Python application's, which `./ob ports` builds after the wheels".to_string()
        } else if recipe.compiler && !set.compilers {
            "a compiler's, which takes hours: `./ob ports --compilers` builds it".to_string()
        } else if !set.bundles
            && (recipe.bundle.is_some() || FOR_BUNDLES.contains(&recipe.name.as_str()))
        {
            "for bundles, which no image holds: `./ob ports` builds it".to_string()
        } else if let Some(dep) = recipe.depends.iter().find(|dep| out.contains_key(*dep)) {
            format!("it needs {dep}, which is left out")
        } else if let Some((part, parts)) = &parts
            && let Some(other) = parts.get(&recipe.name)
            && *other != part.number
        {
            format!("in part {other} of {}", part.of)
        } else {
            continue;
        };
        out.insert(recipe.name.clone(), why);
    }
    out
}

/// The ports of `recipes` that a build of all of `set` takes and one for an
/// image does not, each with its part, from 1, of `count` that take about as
/// long as each other. A port is in one part with those it needs, so that no
/// part waits for another: the ports fall into families, and the longest
/// that is left goes to the part with the least to do.
fn parts(recipes: &[(Recipe, PathBuf)], set: PortSet, count: usize) -> BTreeMap<String, usize> {
    let not_taken = left_out(recipes, PortSet { part: None, ..set });
    let others = left_out(recipes, PortSet::IMAGE);
    let mut families: Vec<(u32, BTreeSet<&str>)> = Vec::new();
    for (recipe, _) in recipes {
        let name = recipe.name.as_str();
        if not_taken.contains_key(name) || !others.contains_key(name) {
            continue;
        }
        let minutes = MINUTES.iter().find(|(port, _)| *port == name);
        let mut seconds = minutes.map_or(SHORT_PORT, |(_, minutes)| minutes * 60);
        let mut family = BTreeSet::from([name]);
        families.retain_mut(|(time, ports)| {
            let needed = recipe.depends.iter().any(|dep| ports.contains(dep.as_str()));
            if needed {
                seconds += *time;
                family.append(ports);
            }
            !needed
        });
        families.push((seconds, family));
    }
    families.sort_by(|(a, _), (b, _)| b.cmp(a));
    let mut times = vec![0; count];
    let mut parts = BTreeMap::new();
    for (time, family) in families {
        let shortest = (0..count).min_by_key(|&part| times[part]).unwrap_or(0);
        times[shortest] += time;
        parts.extend(family.iter().map(|&name| (name.to_owned(), shortest + 1)));
    }
    parts
}

/// What [`with_dependents`] gives for `rebuild`, less the ports a build
/// leaves out ([`left_out`]), which `rebuild` must not name.
///
/// # Errors
///
/// If `rebuild` names something that is not a port, or one left out.
fn rebuilt(
    recipes: &[(Recipe, PathBuf)],
    rebuild: &[String],
    left_out: &BTreeMap<String, String>,
) -> Result<BTreeSet<String>> {
    if let Some((name, why)) = rebuild.iter().find_map(|name| left_out.get_key_value(name)) {
        return Err(Error::new(format!("port {name} is left out: {why}")));
    }
    let mut again = with_dependents(recipes, rebuild)?;
    again.retain(|name| !left_out.contains_key(name));
    Ok(again)
}

/// The ports `rebuild` names and every port that needs one of them,
/// directly or through others, from `recipes` in the order they build. A
/// port built again with the same inputs keeps its stamp, which is all the
/// ports that need it count of it, so they are built again with it: built
/// again alone, Rust's standard library left every Rust port linked with
/// the one before.
///
/// # Errors
///
/// If `rebuild` names something that is not a port.
fn with_dependents(recipes: &[(Recipe, PathBuf)], rebuild: &[String]) -> Result<BTreeSet<String>> {
    for name in rebuild {
        if !recipes.iter().any(|(recipe, _)| &recipe.name == name) {
            return Err(Error::new(format!("no port is named {name}"))
                .hint("the ports are the directories of ports/"));
        }
    }
    let mut again: BTreeSet<String> = rebuild.iter().cloned().collect();
    for (recipe, _) in recipes {
        if recipe.depends.iter().any(|dep| again.contains(dep)) {
            again.insert(recipe.name.clone());
        }
    }
    Ok(again)
}

/// The environment variables that name the toolchain's programs for a
/// port's build.sh, and the wrapper each names. A wrapper is named as it
/// is on `PATH`, where the toolchain's folder comes first, and not by
/// where it is: configure records the compiler as it is given, and some
/// programs keep that record (`jq --build-configuration`, `curl-config`),
/// which would then hold where the checkout is (ADR 0535).
const BUILD_TOOLS: [(&str, &str); 7] = [
    ("CC", "cc"),
    ("CXX", "c++"),
    ("AR", "ar"),
    ("RANLIB", "ranlib"),
    ("NM", "nm"),
    ("STRIP", "strip"),
    ("OBJCOPY", "objcopy"),
];

/// The time every port is built at, as `SOURCE_DATE_EPOCH`: 2026-01-01
/// 00:00:00 UTC, whatever the commit. What a port records of its build,
/// a `__DATE__` or a manual page's date, is then the same at every
/// commit, so that a port cached by its stamp at one commit is the port
/// another builds from the same recipe (ADR 0535). It is part of every
/// port's stamp: changing it builds every port again. The programs on
/// Rust's standard library are built at it too
/// ([`crate::userspace::std_cargo`]).
pub const PORT_TIME: &str = "1767225600";

/// What every port's stamp counts of how ob keeps the sysroot: that it
/// lists the files each port's build writes there, under the build's
/// stamp, and removes them before the port is built again
/// ([`build_listed`]). No stamp that an ob without the lists writes, as an
/// older commit's does, is then one that a list names, so its build is
/// never taken for a listed one ([`check_listed`]).
const INSTALL_LISTS: &str = "install lists 1";

/// What went into a port's build: its directory's files, and those of a
/// folder in it that is a link to another's, the toolchain (its version,
/// and the wrappers, cross files and site file ob writes), what the
/// environment ob gives build.sh names the toolchain's programs and how its
/// Rust crates are named, the time it is built at ([`PORT_TIME`]), for a
/// port of rust-src the target's description, that its files in the sysroot
/// are listed ([`INSTALL_LISTS`]), the kernel's system call headers, and
/// the builds of the ports it needs.
fn inputs_hash(
    ctx: &Ctx,
    dir: &Path,
    toolchain: &Toolchain,
    recipe: &Recipe,
    stamps: &BTreeMap<String, u64>,
) -> Result<u64> {
    let mut hasher = DefaultHasher::new();
    let headers = ctx.out.join("sysroot/system/include/radix");
    let (wrappers, cross) = (toolchain.bin(), toolchain.dir.join("meson"));
    let (autotools, cmake) = (toolchain.autotools(), toolchain.cmake());
    for dir in [dir, &wrappers, &cross, &autotools, &cmake, &headers] {
        // The system call headers carry the interface's documentation,
        // which no port compiles: leaving it out means a change to a
        // comment in abi/ does not rebuild every port.
        hash_folder(dir, dir == headers, &mut hasher)?;
    }
    toolchain.version_lines().hash(&mut hasher);
    toolchain.builtins.hash(&mut hasher);
    BUILD_TOOLS.hash(&mut hasher);
    crate::rustc_wrapper::FORMAT.hash(&mut hasher);
    PORT_TIME.hash(&mut hasher);
    INSTALL_LISTS.hash(&mut hasher);
    if recipe.source.rust_src {
        rustc_version(ctx)?.hash(&mut hasher);
        // The target the library is built for: a change to it, such as
        // `dynamic-linking` (ADR 0914), builds the library again.
        let spec = ctx.root.join(crate::userspace::STD_TARGET_SPEC);
        std::fs::read(&spec).context(|| format!("reading {}", spec.display()))?.hash(&mut hasher);
    }
    hash_tree(&ctx.root, &recipe.source.tree, &mut hasher)?;
    for dep in &recipe.depends {
        stamps.get(dep).hash(&mut hasher);
    }
    // What the code that installs a bundle's Python packages decides, and
    // the policy it checks the compiled files by.
    if let Some(python) = &recipe.python {
        crate::python_packages::hash_inputs(ctx, python, &mut hasher)?;
    }
    Ok(hasher.finish())
}

/// Hashes what a recipe's `tree` names of the repository at `root`: each
/// path, and the file's bytes or the folder's files.
fn hash_tree(root: &Path, tree: &[String], hasher: &mut DefaultHasher) -> Result<()> {
    for path in tree {
        path.hash(hasher);
        let path = root.join(path);
        if path.is_dir() {
            hash_folder(&path, false, hasher)?;
        } else {
            std::fs::read(&path).context(|| format!("reading {}", path.display()))?.hash(hasher);
        }
    }
    Ok(())
}

/// The crates of this repository that a port built from the tree linked
/// (`crates.txt`, a `cargo tree --format '{p}|{l}'` listing) and that lie
/// in none of the folders its recipe's `tree` names: a change to one of
/// them would not build the port again. A crate that `ob` patched counts as
/// in the folder of the patches it was made with.
fn outside_tree(ctx: &Ctx, tree: &[String], crates: &str) -> Vec<String> {
    let mut outside = BTreeSet::new();
    for line in crates.lines() {
        // `name vX.Y.Z (/path)|license`: only a path dependency has a path.
        let Some((package, _)) = line.split_once('|') else { continue };
        let Some((_, path)) = package.split_once(" (/") else { continue };
        let Some((path, _)) = path.rsplit_once(')') else { continue };
        let path = PathBuf::from(format!("/{path}"));
        // The crates ports patch for Radix are reached through a link in
        // the workspace that leads to the toolchain: they are the
        // rust-crates port's, which the recipe depends on.
        let real = path.canonicalize().unwrap_or(path);
        let Ok(inside) = real.strip_prefix(&ctx.root) else { continue };
        if real.starts_with(&ctx.out) || real.starts_with(&ctx.target) {
            continue;
        }
        let patched = crate::patched::SETS.iter().find(|set| inside.starts_with(set.dir));
        let inside = patched.map_or(inside, |set| Path::new(set.patches));
        if !tree.iter().any(|folder| inside.starts_with(folder)) {
            outside.insert(inside.display().to_string());
        }
    }
    outside.into_iter().collect()
}

/// Hashes the files of `dir`, each by its path in it and its bytes, or its
/// C source without comments when `code_only`. A folder in it that is a
/// link to another folder, as go-radix's `patches` is the go port's (ADR
/// 0356), counts by where it points and by the files there, so that a
/// change to them builds the port again.
fn hash_folder(dir: &Path, code_only: bool, hasher: &mut DefaultHasher) -> Result<()> {
    let mut files = Vec::new();
    list_files(dir, &mut files)?;
    files.sort();
    for file in &files {
        file.strip_prefix(dir).unwrap_or(file).hash(hasher);
        // list_files lists a link itself: one that leads to a folder is
        // the only kind that is a folder here.
        if file.is_dir() {
            let target =
                std::fs::read_link(file).context(|| format!("reading {}", file.display()))?;
            target.hash(hasher);
            hash_folder(file, code_only, hasher)?;
            continue;
        }
        let bytes = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
        if code_only {
            without_c_comments(&bytes).hash(hasher);
        } else {
            bytes.hash(hasher);
        }
    }
    Ok(())
}

/// C source as the compiler sees it, for hashing: each comment and each run
/// of spaces between tokens becomes one space, or one newline if it spans
/// lines, so that adding or rewording a comment changes nothing. String
/// and character literals are kept whole, so a `/*` inside one is not
/// taken for a comment.
fn without_c_comments(source: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(source.len());
    let mut at = 0;
    while at < source.len() {
        let gap_start = at;
        let mut newline = false;
        // Skip a run of spaces and comments, noting whether it ends a line.
        loop {
            match (source.get(at), source.get(at + 1)) {
                (Some(b'/'), Some(b'*')) => {
                    let end = source[at + 2..].windows(2).position(|pair| pair == b"*/");
                    let next = end.map_or(source.len(), |end| at + 2 + end + 2);
                    newline |= source[at..next].contains(&b'\n');
                    at = next;
                }
                (Some(b'/'), Some(b'/')) => {
                    let end = source[at..].iter().position(|&byte| byte == b'\n');
                    at = end.map_or(source.len(), |end| at + end);
                }
                (Some(&byte), _) if byte.is_ascii_whitespace() => {
                    newline |= byte == b'\n';
                    at += 1;
                }
                _ => break,
            }
        }
        if at > gap_start {
            out.push(if newline { b'\n' } else { b' ' });
            continue;
        }
        let start = at;
        if matches!(source[at], b'"' | b'\'') {
            // The literal runs to the next quote of its kind that no
            // backslash escapes.
            let quote = source[at];
            at += 1;
            while at < source.len() && source[at] != quote {
                at += if source[at] == b'\\' { 2 } else { 1 };
            }
            at = (at + 1).min(source.len());
        } else {
            at += 1;
        }
        out.extend_from_slice(&source[start..at]);
    }
    out
}

pub fn list_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
        let entry = entry.context(|| format!("reading {}", dir.display()))?;
        let path = entry.path();
        // A symbolic link is listed itself, even one to a directory.
        let kind = entry.file_type().context(|| format!("reading {}", path.display()))?;
        if kind.is_dir() {
            list_files(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// What `rustc -vV` of the pinned Rust toolchain says, which tells which
/// it is.
fn rustc_version(ctx: &Ctx) -> Result<String> {
    let mut cmd = Command::new("rustc");
    cmd.current_dir(&ctx.root).arg("-vV");
    Ok(String::from_utf8_lossy(&process::output(ctx, &mut cmd)?.stdout).into_owned())
}

/// The standard library, with the crates it vendors, in the rust-src
/// component that is unpacked in `archive`.
fn rust_library(archive: &Path) -> Result<PathBuf> {
    let library = archive.join("rust-src/lib/rustlib/src/rust/library");
    if !library.join("vendor").is_dir() {
        return Err(Error::new(format!("there is no Rust library in {}", library.display()))
            .hint("the recipe's url must be that of the toolchain's rust-src component"));
    }
    Ok(library)
}

/// Fetches commit `commit` of `git` into `target/ports/sources`, once,
/// and checks that it is that commit; with `paths`, only the files of
/// those directories. Returns where it is.
pub fn fetch(ctx: &Ctx, name: &str, git: &str, commit: &str, paths: &[String]) -> Result<PathBuf> {
    let dir = ctx.target.join("ports/sources").join(format!("{name}-{}", &commit[..12]));
    // The commit object too, which a plain `rev-parse HEAD` does not
    // read: a clone that has lost its objects is fetched again.
    let head = |dir: &Path| -> Option<String> {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(dir).args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
        let out = cmd.output();
        out.ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let git_in = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&dir).args(args);
        cmd
    };
    // Those that ask `git`'s host for something.
    let from_host =
        |args: &[&str]| process::run_patiently(ctx, &mut git_in(args), &process::DOWNLOAD_WAITS);
    // In cone mode, which takes directories, each with what is beneath it.
    let sparse = || {
        let mut cmd = git_in(&["sparse-checkout", "set", "--cone", "--"]);
        cmd.args(paths);
        process::run(ctx, &mut cmd)
    };
    if dir.join(".git").is_dir() && head(&dir).as_deref() == Some(commit) {
        // The recipe may name other directories than it did.
        if !paths.is_empty() {
            sparse()?;
        }
        return Ok(dir);
    }
    step(&format!("Fetching {name} {} from {git}", &commit[..12]));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).context(|| format!("removing {}", dir.display()))?;
    }
    process::create_dir(&dir)?;
    process::run(ctx, &mut git_in(&["init", "--quiet"]))?;
    if paths.is_empty() {
        from_host(&["fetch", "--quiet", "--depth", "1", git, commit])?;
    } else {
        // The commit and its trees only; git fetches the files of `paths`
        // as it checks them out, from the remote it records for that.
        process::run(ctx, &mut git_in(&["remote", "add", "origin", git]))?;
        from_host(&["fetch", "--quiet", "--depth", "1", "--filter=blob:none", "origin", commit])?;
        sparse()?;
    }
    from_host(&["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
    match head(&dir) {
        Some(found) if found == commit => Ok(dir),
        found => Err(Error::new(format!(
            "{git} gave {} for commit {commit}",
            found.unwrap_or_else(|| "nothing".into())
        ))),
    }
}

/// The source of the port `name`, from its release archive, fetched if
/// it is not yet: for builds of it outside Radix, such as `ob bench`'s
/// git for Linux.
pub fn archive_source(ctx: &Ctx, name: &str) -> Result<PathBuf> {
    let Some((recipe, _)) = recipes(ctx)?.into_iter().find(|(recipe, _)| recipe.name == name)
    else {
        return Err(Error::new(format!("there is no port {name}")));
    };
    fetch_archive(ctx, &recipe.name, &recipe.source)
}

/// Fetches a release archive into `target/ports/sources`, once, from its
/// URL or, failing that, from each mirror in turn, checks its SHA-256,
/// and unpacks it there. Returns where it is unpacked: the directory the
/// archive holds, as a release archive holds one, or else the whole.
fn fetch_archive(ctx: &Ctx, name: &str, source: &Source) -> Result<PathBuf> {
    let sources = ctx.target.join("ports/sources");
    let base = format!("{name}-{}", &source.sha256[..12]);
    // Unpacked beside its final place, then moved there, and the files
    // it holds noted beside it: a tree that has lost some since, as a
    // cache's cleanup cut short leaves one, is fetched again.
    let dir = sources.join(&base);
    let files = sources.join(format!("{base}.files"));
    if dir.is_dir() {
        if std::fs::read_to_string(&files).ok() == Some(listing(&dir)?) {
            return Ok(dir);
        }
        step(&format!("{} is not the tree ob unpacked; fetching it again", dir.display()));
        std::fs::remove_dir_all(&dir).context(|| format!("removing {}", dir.display()))?;
    }
    process::create_dir(&sources)?;
    let file = sources.join(format!("{base}.download"));
    let mut failed = Vec::new();
    for url in std::iter::once(&source.url).chain(&source.mirrors) {
        step(&format!("Fetching {name} from {url}"));
        let mut cmd = Command::new("curl");
        cmd.args(process::CURL_DOWNLOAD).arg("-o").arg(&file).arg(url);
        if let Err(err) = process::run(ctx, &mut cmd) {
            failed.push(format!("{url}: {err}"));
            continue;
        }
        let sum = process::sha256(ctx, &file)?;
        if sum == source.sha256 {
            failed.clear();
            break;
        }
        failed.push(format!("{url} has SHA-256 {sum}, not the {} the recipe pins", source.sha256));
    }
    if !failed.is_empty() {
        let _ = std::fs::remove_file(&file);
        return Err(Error::new(format!(
            "no copy of {name}'s source would do: {}",
            failed.join("; ")
        ))
        .hint("add a mirror that serves the same archive to its recipe.toml"));
    }
    let partial = sources.join(format!("{base}.partial"));
    if partial.exists() {
        std::fs::remove_dir_all(&partial).context(|| format!("removing {}", partial.display()))?;
    }
    process::create_dir(&partial)?;
    // tar finds out how the archive is compressed.
    let mut cmd = Command::new("tar");
    cmd.arg("-xf").arg(&file).arg("-C").arg(&partial).arg("--no-same-owner");
    process::run(ctx, &mut cmd)?;
    let entries: Vec<PathBuf> = std::fs::read_dir(&partial)
        .context(|| format!("reading {}", partial.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .collect();
    let top = match entries.as_slice() {
        [one] if one.is_dir() => one.clone(),
        _ => partial.clone(),
    };
    std::fs::rename(&top, &dir).context(|| format!("moving it to {}", dir.display()))?;
    if partial.exists() {
        std::fs::remove_dir_all(&partial).context(|| format!("removing {}", partial.display()))?;
    }
    let _ = std::fs::remove_file(&file);
    write_file(&files, &listing(&dir)?)?;
    Ok(dir)
}

/// Fetches the layers of the image `source` names into
/// `target/ports/sources`, once, each as the blob the registry serves by its
/// digest, `layer-1.blob`, `layer-2.blob` and so on in the order the image
/// stacks them, and its config blob as `config.blob` when the source pins
/// one, and checks each one's size and SHA-256 against the recipe.
/// Returns the folder that holds them. The blobs stay packed: build.sh
/// unpacks the files it keeps, in order, so that the rest of an image's
/// files are never written. A blob is renamed to its name only once it has
/// been checked, so a blob that is there with the pinned size is the one
/// that was checked.
pub(crate) fn fetch_image(ctx: &Ctx, name: &str, source: &Source) -> Result<PathBuf> {
    let first = source.layers.first().and_then(Layer::sha256).unwrap_or_default();
    let dir = ctx.target.join("ports/sources").join(format!("{name}-{}", &first[..12]));
    let blobs: Vec<(PathBuf, &Layer)> = source
        .layers
        .iter()
        .enumerate()
        .map(|(at, layer)| (dir.join(format!("layer-{}.blob", at + 1)), layer))
        .chain(source.config.iter().map(|config| (dir.join("config.blob"), config)))
        .collect();
    let size = |file: &Path| std::fs::metadata(file).ok().map(|meta| meta.len());
    if blobs.iter().all(|(file, layer)| size(file) == Some(layer.size)) {
        return Ok(dir);
    }
    process::create_dir(&dir)?;
    let image = format!(
        "{}/{}:{}",
        source.registry,
        source.repository,
        source.tag.as_deref().unwrap_or_default()
    );
    step(&format!("Fetching the layers of {name}'s image, {image}"));
    let token = registry_token(ctx, source)?;
    // The token goes to curl in a file, so that no message of a failed
    // command shows it.
    let config = dir.join("curl.config");
    let _ = std::fs::remove_file(&config);
    crate::bundles::write_private(
        &config,
        &format!("header = \"Authorization: Bearer {token}\"\n"),
    )?;
    let fetched = blobs
        .iter()
        .filter(|(file, layer)| size(file) != Some(layer.size))
        .try_for_each(|(file, layer)| fetch_layer(ctx, source, &config, file, layer));
    let _ = std::fs::remove_file(&config);
    fetched?;
    Ok(dir)
}

/// Fetches the blob of `layer` from `source`'s registry into `file`, with
/// the request headers `config` holds, and checks its size and SHA-256.
fn fetch_layer(
    ctx: &Ctx,
    source: &Source,
    config: &Path,
    file: &Path,
    layer: &Layer,
) -> Result<()> {
    let url =
        format!("https://{}/v2/{}/blobs/{}", source.registry, source.repository, layer.digest);
    let partial = file.with_extension("partial");
    // The registry sends the blob from a storage service, to which curl
    // does not take the token.
    let mut cmd = Command::new("curl");
    cmd.args(process::CURL_DOWNLOAD)
        .arg("--max-filesize")
        .arg(layer.size.to_string())
        .arg("--config")
        .arg(config)
        .arg("-o")
        .arg(&partial)
        .arg(&url);
    process::run(ctx, &mut cmd)?;
    let got = std::fs::metadata(&partial).ok().map(|meta| meta.len());
    let sum = process::sha256(ctx, &partial)?;
    if got != Some(layer.size) || Some(sum.as_str()) != layer.sha256() {
        let _ = std::fs::remove_file(&partial);
        return Err(Error::new(format!(
            "{url} has SHA-256 {sum} and {} bytes, not the {} and {} the recipe pins; not using it",
            got.unwrap_or(0),
            layer.digest,
            layer.size
        )));
    }
    std::fs::rename(&partial, file).context(|| format!("moving it to {}", file.display()))
}

/// A token that lets anyone pull `source`'s repository from its registry.
/// The registry's `/v2/` answers without one and names, in its challenge,
/// the service that gives tokens ([`bearer_challenge`]); that service gives
/// one for a pull of the repository with no account.
fn registry_token(ctx: &Ctx, source: &Source) -> Result<String> {
    let mut cmd = Command::new("curl");
    cmd.args(["--proto", "=https", "--tlsv1.2", "-sSI", "--retry", "3"])
        .arg(format!("https://{}/v2/", source.registry));
    let answer = process::output(ctx, &mut cmd)?;
    let headers = String::from_utf8_lossy(&answer.stdout);
    let Some((realm, service)) = bearer_challenge(&headers) else {
        return Err(Error::new(format!(
            "{} does not ask for a bearer token at /v2/: ob cannot pull from it",
            source.registry
        )));
    };
    let mut cmd = Command::new("curl");
    cmd.args(process::CURL_DOWNLOAD)
        .arg("--get")
        .args(["--data-urlencode", &format!("service={service}")])
        .args(["--data-urlencode", &format!("scope=repository:{}:pull", source.repository)])
        .arg(&realm);
    let answer = process::output(ctx, &mut cmd)?;
    let body = String::from_utf8_lossy(&answer.stdout);
    serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|reply| {
            ["token", "access_token"].iter().find_map(|key| {
                reply.get(key)?.as_str().filter(|t| !t.is_empty()).map(String::from)
            })
        })
        .ok_or_else(|| Error::new(format!("{realm} gave no token for {}", source.repository)))
}

/// The token service a registry's `WWW-Authenticate: Bearer` challenge
/// names, as (realm, service), from the headers of its answer. The realm
/// is an https:// address, which ob sends the request to.
fn bearer_challenge(headers: &str) -> Option<(String, String)> {
    let line = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("www-authenticate").then_some(value.trim())
    })?;
    let params = line.strip_prefix("Bearer ")?;
    let param = |key: &str| {
        let rest = &params[params.find(&format!("{key}=\""))? + key.len() + 2..];
        Some(rest[..rest.find('"')?].to_string())
    };
    let realm = param("realm").filter(|realm| realm.starts_with("https://"))?;
    Some((realm, param("service")?))
}

/// The files under `dir`, one line each with its size, in order: what
/// ob notes beside a source tree it unpacks, to know the tree whole
/// again before it builds from it.
fn listing(dir: &Path) -> Result<String> {
    let mut files = Vec::new();
    list_files(dir, &mut files)?;
    files.sort();
    let mut text = String::new();
    for file in &files {
        let size = std::fs::symlink_metadata(file)
            .context(|| format!("reading {}", file.display()))?
            .len();
        let _ = writeln!(text, "{size} {}", file.strip_prefix(dir).unwrap_or(file).display());
    }
    Ok(text)
}

/// The tree of the release of Go that builds the port: the host's, which
/// `$GOROOT_BOOTSTRAP` names, if it is set, and else the release the recipe
/// pins, downloaded once.
fn go_bootstrap(ctx: &Ctx, recipe: &Recipe, bootstrap: &Bootstrap) -> Result<PathBuf> {
    match std::env::var_os("GOROOT_BOOTSTRAP").filter(|dir| !dir.is_empty()) {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            host_go(recipe, bootstrap, &dir)?;
            Ok(dir)
        }
        None => fetch_bootstrap(ctx, &recipe.name, bootstrap),
    }
}

/// Checks that `dir`, which `$GOROOT_BOOTSTRAP` names, is the tree of a
/// release of Go that is `bootstrap.minimum` or later.
fn host_go(recipe: &Recipe, bootstrap: &Bootstrap, dir: &Path) -> Result<()> {
    let hint = format!(
        "set GOROOT_BOOTSTRAP to the tree of Go {} or later (`go env GOROOT`), or unset it, and \
         ob downloads the release the recipe pins",
        bootstrap.minimum
    );
    let file = dir.join("VERSION");
    let text = std::fs::read_to_string(&file).map_err(|err| {
        Error::new(format!(
            "GOROOT_BOOTSTRAP is {}, whose VERSION file cannot be read ({err}): it is not the \
             tree of a Go release",
            dir.display()
        ))
        .hint(hint.clone())
    })?;
    let version = text.lines().next().unwrap_or_default();
    match go_release_at_least(version, &bootstrap.minimum) {
        Some(true) => {}
        Some(false) => {
            return Err(Error::new(format!(
                "GOROOT_BOOTSTRAP is {version}, and {} {} builds with Go {} or later",
                recipe.name, recipe.version, bootstrap.minimum
            ))
            .hint(hint));
        }
        None => {
            return Err(Error::new(format!(
                "{} says `{version}`, which is no release of Go",
                file.display()
            ))
            .hint(hint));
        }
    }
    if !dir.join("bin/go").is_file() {
        return Err(Error::new(format!(
            "GOROOT_BOOTSTRAP is {}, which has no bin/go",
            dir.display()
        ))
        .hint(hint));
    }
    Ok(())
}

/// Fetches the release of Go that `bootstrap` pins into
/// `target/ports/sources`, once, checks its size and SHA-256, and unpacks
/// it there. Returns where it is.
fn fetch_bootstrap(ctx: &Ctx, name: &str, bootstrap: &Bootstrap) -> Result<PathBuf> {
    let sources = ctx.target.join("ports/sources");
    let base = format!("{name}-bootstrap-{}", &bootstrap.sha256[..12]);
    // As a release archive is: the files unpacked are noted beside it.
    let dir = sources.join(&base);
    let files = sources.join(format!("{base}.files"));
    if dir.is_dir() {
        if std::fs::read_to_string(&files).ok() == Some(listing(&dir)?) {
            return Ok(dir);
        }
        step(&format!("{} is not the tree ob unpacked; fetching it again", dir.display()));
    }
    process::create_dir(&sources)?;
    let file = sources.join(format!("{base}.download"));
    step(&format!("Fetching the Go release {name} is built with, from {}", bootstrap.url));
    let mut cmd = Command::new("curl");
    cmd.args(process::CURL_DOWNLOAD)
        .arg("--max-filesize")
        .arg(bootstrap.size.to_string())
        .arg("-o")
        .arg(&file)
        .arg(&bootstrap.url);
    process::run(ctx, &mut cmd).map_err(|err| {
        err.hint(format!(
            "set GOROOT_BOOTSTRAP to the tree of Go {} or later to build without the download",
            bootstrap.minimum
        ))
    })?;
    let unpacked = unpack_bootstrap(ctx, bootstrap, &file, &sources.join(&base));
    let _ = std::fs::remove_file(&file);
    let dir = unpacked?;
    write_file(&files, &listing(&dir)?)?;
    Ok(dir)
}

/// Unpacks `file`, the zip downloaded from `bootstrap.url`, to `dir`, if it
/// is the size and SHA-256 the recipe pins: the tree of the release,
/// which the zip holds in a folder of its own, with its programs
/// executable.
fn unpack_bootstrap(ctx: &Ctx, bootstrap: &Bootstrap, file: &Path, dir: &Path) -> Result<PathBuf> {
    let size = std::fs::metadata(file).context(|| format!("reading {}", file.display()))?.len();
    if size != bootstrap.size {
        return Err(Error::new(format!(
            "{} is {size} bytes, not the {} the recipe pins; not using it",
            bootstrap.url, bootstrap.size
        )));
    }
    let sum = process::sha256(ctx, file)?;
    if sum != bootstrap.sha256 {
        return Err(Error::new(format!(
            "{} has SHA-256 {sum}, not the {} the recipe pins; not using it",
            bootstrap.url, bootstrap.sha256
        )));
    }
    // Unpacked beside its final place, then moved there: a directory there
    // is a whole tree.
    let partial = dir.with_extension("partial");
    for old in [dir, &partial] {
        if old.exists() {
            std::fs::remove_dir_all(old).context(|| format!("removing {}", old.display()))?;
        }
    }
    process::create_dir(&partial)?;
    // Python's zipfile writes no path outside the folder it is given.
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-m", "zipfile", "-e"]).arg(file).arg(&partial);
    process::run(ctx, &mut cmd)?;
    let tree = partial.join(&bootstrap.root);
    if !tree.join("bin/go").is_file() || !tree.join("VERSION").is_file() {
        return Err(Error::new(format!(
            "{} holds no {}/bin/go and VERSION",
            bootstrap.url, bootstrap.root
        )));
    }
    make_programs_executable(&tree)?;
    std::fs::rename(&tree, dir).context(|| format!("moving it to {}", dir.display()))?;
    std::fs::remove_dir_all(&partial).context(|| format!("removing {}", partial.display()))?;
    Ok(dir.to_path_buf())
}

/// Makes the files of a Go tree's `bin` and `pkg/tool/*` executable, as the
/// go command does when it unpacks the zip of a toolchain: a zip keeps no
/// modes.
fn make_programs_executable(tree: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tool = tree.join("pkg/tool");
    let mut dirs = vec![tree.join("bin")];
    for entry in std::fs::read_dir(&tool).context(|| format!("reading {}", tool.display()))? {
        let path = entry.context(|| format!("reading {}", tool.display()))?.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    for dir in dirs {
        for entry in std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))? {
            let path = entry.context(|| format!("reading {}", dir.display()))?.path();
            if path.is_file() {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                    .context(|| format!("making {} executable", path.display()))?;
            }
        }
    }
    Ok(())
}

/// Where [`fetch_crate`] unpacks the crate `name` at `version`; a folder
/// there holds the whole crate.
pub fn fetched_crate(ctx: &Ctx, name: &str, version: &str) -> PathBuf {
    ctx.target.join("ports/sources/crates").join(format!("{name}-{version}"))
}

/// Where [`fetch_crate`] notes the files it unpacked for the crate `name`
/// at `version`, beside its folder.
fn fetched_crate_files(ctx: &Ctx, name: &str, version: &str) -> PathBuf {
    ctx.target.join("ports/sources/crates").join(format!("{name}-{version}.files"))
}

/// The folder of the crate `name` at `version`, if [`fetch_crate`]
/// unpacked it there and every file it noted is still there as it was. A
/// cache can bring back part of the folder: CI's Rust cache saves what its
/// cleanup of `target/` could not delete, and a crate that lost its
/// license file must be fetched again rather than read.
pub fn fetched_crate_whole(ctx: &Ctx, name: &str, version: &str) -> Option<PathBuf> {
    let dir = fetched_crate(ctx, name, version);
    let noted = std::fs::read_to_string(fetched_crate_files(ctx, name, version)).ok()?;
    (listing(&dir).ok()? == noted).then_some(dir)
}

/// Fetches a crate from crates.io into `target/ports/sources/crates`,
/// once, checks its SHA-256, and unpacks it there. Returns where it is
/// unpacked: with a `.cargo-checksum.json` that gives its checksum, as
/// Cargo wants of a vendored crate.
pub fn fetch_crate(ctx: &Ctx, krate: &Crate) -> Result<PathBuf> {
    let dir = fetched_crate(ctx, &krate.name, &krate.version);
    let crates = dir.parent().expect("a crate's folder is in the crates' folder").to_path_buf();
    let name = format!("{}-{}", krate.name, krate.version);
    let checksum = format!("{{\"files\":{{}},\"package\":\"{}\"}}", krate.sha256);
    let marker = dir.join(".cargo-checksum.json");
    // As with a release archive, the files unpacked are noted beside it.
    let files = fetched_crate_files(ctx, &krate.name, &krate.version);
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(checksum.as_str())
        && std::fs::read_to_string(&files).ok() == Some(listing(&dir)?)
    {
        return Ok(dir);
    }
    let url = format!("https://static.crates.io/crates/{}/{name}.crate", krate.name);
    step(&format!("Fetching crate {} {} from crates.io", krate.name, krate.version));
    process::create_dir(&crates)?;
    let file = crates.join(format!("{name}.crate"));
    let mut cmd = Command::new("curl");
    cmd.args(process::CURL_DOWNLOAD).arg("-o").arg(&file).arg(&url);
    process::run(ctx, &mut cmd)?;
    let sum = process::sha256(ctx, &file)?;
    if sum != krate.sha256 {
        let _ = std::fs::remove_file(&file);
        return Err(Error::new(format!(
            "{url} has SHA-256 {sum}, not the {} the recipe pins; not using it",
            krate.sha256
        )));
    }
    // Unpacked beside its final place, then moved there: a directory
    // there is a whole crate.
    let partial = crates.join(format!("{name}.partial"));
    for old in [&dir, &partial] {
        if old.exists() {
            std::fs::remove_dir_all(old).context(|| format!("removing {}", old.display()))?;
        }
    }
    process::create_dir(&partial)?;
    let mut cmd = Command::new("tar");
    cmd.arg("-xzf").arg(&file).arg("-C").arg(&partial).arg("--no-same-owner");
    process::run(ctx, &mut cmd)?;
    let unpacked = partial.join(&name);
    if !unpacked.join("Cargo.toml").is_file() {
        return Err(Error::new(format!("{url} holds no {name}/Cargo.toml")));
    }
    write_file(&unpacked.join(".cargo-checksum.json"), &checksum)?;
    std::fs::rename(&unpacked, &dir).context(|| format!("moving it to {}", dir.display()))?;
    std::fs::remove_dir_all(&partial).context(|| format!("removing {}", partial.display()))?;
    let _ = std::fs::remove_file(&file);
    write_file(&files, &listing(&dir)?)?;
    Ok(dir)
}

/// Where [`fetch_download`] keeps the file pinned by `sha256`: named by its
/// SHA-256 alone, so that a file already there, however it came, is the
/// one the recipe pins.
pub fn fetched_download(ctx: &Ctx, sha256: &str) -> PathBuf {
    ctx.target.join("ports/sources/downloads").join(sha256)
}

/// Fetches a file the recipe lists with `[[download]]` into
/// `target/ports/sources/downloads`, once, and checks its SHA-256: a file
/// already there that has it is used without the network. Returns where it
/// is.
pub fn fetch_download(ctx: &Ctx, download: &Download) -> Result<PathBuf> {
    fetch_download_with(ctx, download, |partial| {
        let mut cmd = Command::new("curl");
        cmd.args(process::CURL_DOWNLOAD).arg("-o").arg(partial).arg(&download.url);
        process::run(ctx, &mut cmd)
    })
}

/// [`fetch_download`] with the way the file is got: `get` writes it to the
/// path it is given. A file that does not have the SHA-256 is removed,
/// and so is a cached file that does not have it, which is fetched again.
fn fetch_download_with(
    ctx: &Ctx,
    download: &Download,
    get: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    let file = fetched_download(ctx, &download.sha256);
    if file.is_file() && process::sha256(ctx, &file)? == download.sha256 {
        return Ok(file);
    }
    step(&format!("Fetching {} {} from {}", download.name, download.version, download.url));
    let downloads = file.parent().expect("a download is in the downloads' folder");
    process::create_dir(downloads)?;
    let partial = downloads.join(format!("{}.partial", download.sha256));
    let got = get(&partial);
    let sum = got.and_then(|()| process::sha256(ctx, &partial));
    let sum = sum.inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })?;
    if sum != download.sha256 {
        let _ = std::fs::remove_file(&partial);
        return Err(Error::new(format!(
            "{} has SHA-256 {sum}, not the {} the recipe pins; not using it",
            download.url, download.sha256
        )));
    }
    std::fs::rename(&partial, &file).context(|| format!("moving it to {}", file.display()))?;
    Ok(file)
}

/// Copies each of the recipe's downloads to its path in the source `src`.
/// A folder of the source that is a link, as the unpacked release may have
/// one, would take the copy outside it, so none of the existing parts of a
/// path may be a link.
fn copy_downloads(ctx: &Ctx, recipe: &Recipe, src: &Path) -> Result<()> {
    for download in &recipe.downloads {
        let to = src.join(&download.path);
        let mut at = src.to_path_buf();
        for part in download.path.split('/') {
            at.push(part);
            match std::fs::symlink_metadata(&at) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(Error::new(format!(
                        "download {} goes to {}, which is a link in the source",
                        download.name, download.path
                    )));
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                Err(err) => {
                    return Err(Error::new(format!("reading {}: {err}", at.display())));
                }
            }
        }
        if let Some(parent) = to.parent() {
            process::create_dir(parent)?;
        }
        let from = fetched_download(ctx, &download.sha256);
        std::fs::copy(&from, &to)
            .context(|| format!("copying {} to the source", from.display()))?;
    }
    Ok(())
}

/// Go's module cache for the ports' programs in Go: the modules Go for
/// Radix fetches from Go's module proxy, each checked against the
/// program's go.sum.
pub fn go_module_cache(ctx: &Ctx) -> PathBuf {
    ctx.target.join("ports/sources/go-mod")
}

/// Fetches a Go module's zip from Go's module proxy into
/// `target/ports/sources/go-modules`, once, checks its SHA-256, and
/// unpacks the module there. Returns where it is unpacked. Go's own
/// module cache is not used: what is in it was checked against a go.sum,
/// and these are checked against the recipe.
pub fn fetch_go_module(ctx: &Ctx, module: &GoModule) -> Result<PathBuf> {
    let modules = ctx.target.join("ports/sources/go-modules");
    let name = module.dir();
    let dir = modules.join(&name);
    // The SHA-256 it was unpacked from is noted beside it, as a crate's
    // is in it, and so are the files unpacked.
    let marker = modules.join(format!("{name}.sha256"));
    let files = modules.join(format!("{name}.files"));
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(module.sha256.as_str())
        && std::fs::read_to_string(&files).ok() == Some(listing(&dir)?)
    {
        return Ok(dir);
    }
    let url = module.url();
    step(&format!("Fetching Go module {} {} from Go's module proxy", module.path, module.version));
    process::create_dir(&modules)?;
    let file = modules.join(format!("{name}.zip"));
    let mut cmd = Command::new("curl");
    cmd.args(process::CURL_DOWNLOAD).arg("-o").arg(&file).arg(&url);
    process::run(ctx, &mut cmd)?;
    let sum = process::sha256(ctx, &file)?;
    if sum != module.sha256 {
        let _ = std::fs::remove_file(&file);
        return Err(Error::new(format!(
            "{url} has SHA-256 {sum}, not the {} the recipe pins; not using it",
            module.sha256
        )));
    }
    // Unpacked beside its final place, then moved there: a directory
    // there is a whole module. A module's zip holds it in a folder named
    // `<path>@<version>`, as the proxy spells them.
    let partial = modules.join(format!("{name}.partial"));
    for old in [&dir, &partial] {
        if old.exists() {
            std::fs::remove_dir_all(old).context(|| format!("removing {}", old.display()))?;
        }
    }
    let _ = std::fs::remove_file(&marker);
    process::create_dir(&partial)?;
    // Python's zipfile writes no path outside the folder it is given.
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-m", "zipfile", "-e"]).arg(&file).arg(&partial);
    process::run(ctx, &mut cmd)?;
    let unpacked = partial.join(format!("{}@{}", module.path, module.version));
    if !unpacked.is_dir() {
        return Err(Error::new(format!("{url} holds no {}@{}/", module.path, module.version)));
    }
    std::fs::rename(&unpacked, &dir).context(|| format!("moving it to {}", dir.display()))?;
    std::fs::remove_dir_all(&partial).context(|| format!("removing {}", partial.display()))?;
    let _ = std::fs::remove_file(&file);
    write_file(&files, &listing(&dir)?)?;
    write_file(&marker, &module.sha256)?;
    Ok(dir)
}

/// Copies the tree of `repo`'s checked-out commit, without its `.git`, to
/// `to`; with `paths`, only those directories and files of it.
///
/// Each path is archived as a tree of its own. Asked for paths of a
/// commit, git first fetches every file of the commit that a clone
/// without them ([`fetch`]) lacks: all of a repository of fonts, for a
/// handful of its files. A tree has no time, so its files are given the
/// commit's, as an archive of the commit gives them.
pub fn export(ctx: &Ctx, repo: &Path, to: &Path, paths: &[String]) -> Result<()> {
    process::create_dir(to)?;
    if paths.is_empty() {
        return archive(ctx, repo, to, &["HEAD"]);
    }
    let mut log = Command::new("git");
    log.arg("-C").arg(repo).args(["log", "-1", "--format=%ct", "HEAD"]);
    let committed = process::output(ctx, &mut log)?.stdout;
    let when = format!("--mtime=@{}", String::from_utf8_lossy(&committed).trim());
    for path in paths {
        let (folder, tree) = tree_of(ctx, repo, path.trim_end_matches('/'))?;
        archive(ctx, repo, to, &[&when, &format!("--prefix={folder}"), &tree])?;
    }
    Ok(())
}

/// A tree of `repo` that holds what `path` names in the checked-out
/// commit, and the folder of the commit that tree's entries lie in, with
/// its `/`: a directory's own tree, or for a file a tree made of that
/// file alone, with its mode.
fn tree_of(ctx: &Ctx, repo: &Path, path: &str) -> Result<(String, String)> {
    let mut list = Command::new("git");
    list.arg("-C").arg(repo).args(["ls-tree", "-z", "HEAD", "--", path]);
    let listed = process::output(ctx, &mut list)?.stdout;
    // The entry is `MODE TYPE OBJECT<tab>PATH`, ended by a NUL.
    let entry = String::from_utf8_lossy(&listed);
    let info = entry.split_once('\t').map_or_default(|(info, _)| info);
    let mut words = info.split(' ').skip(1);
    let (Some(kind), Some(object)) = (words.next(), words.next()) else {
        return Err(Error::new(format!("{} has no {path} in its commit", repo.display())));
    };
    if kind == "tree" {
        return Ok((format!("{path}/"), object.to_string()));
    }
    let (folder, name) = match path.rsplit_once('/') {
        Some((folder, name)) => (format!("{folder}/"), name),
        None => (String::new(), path),
    };
    // A file that the clone lacks is fetched when its tree is archived.
    let mut make = Command::new("git");
    make.arg("-C").arg(repo).args(["mktree", "-z", "--missing"]);
    make.stdin(Stdio::piped()).stdout(Stdio::piped());
    if ctx.verbose {
        eprintln!("+ {}", process::render(&make));
    }
    let mut child = make.spawn().context(|| "running git mktree".into())?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    stdin
        .write_all(format!("{info}\t{name}\0").as_bytes())
        .context(|| "writing to git mktree".into())?;
    drop(stdin);
    let made = child.wait_with_output().context(|| "running git mktree".into())?;
    if !made.status.success() {
        return Err(Error::new(format!("making a tree of {path} in {} failed", repo.display())));
    }
    Ok((folder, String::from_utf8_lossy(&made.stdout).trim().to_string()))
}

/// Unpacks into `to` what `git archive` with `asked` gives of `repo`.
fn archive(ctx: &Ctx, repo: &Path, to: &Path, asked: &[&str]) -> Result<()> {
    let mut archive = Command::new("git");
    archive.arg("-C").arg(repo).args(["archive", "--format=tar"]).args(asked);
    archive.stdout(Stdio::piped());
    if ctx.verbose {
        eprintln!("+ {} | tar -x -C {}", process::render(&archive), to.display());
    }
    let mut child = archive.spawn().context(|| "running git archive".into())?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let status = Command::new("tar")
        .arg("-x")
        .arg("-C")
        .arg(to)
        .stdin(stdout)
        .status()
        .context(|| "running tar".into())?;
    let archived = child.wait().context(|| "running git archive".into())?;
    if !status.success() || !archived.success() {
        return Err(Error::new(format!("copying {} to {} failed", repo.display(), to.display())));
    }
    Ok(())
}

/// Copies the directory `from`, with everything in it, to `to`, keeping
/// each file's time: make would otherwise find a release's generated
/// files, such as its configure script, older than what they are made
/// from, and make them again with programs the host need not have.
pub fn copy_tree(ctx: &Ctx, from: &Path, to: &Path) -> Result<()> {
    process::create_dir(to)?;
    let mut cmd = Command::new("cp");
    cmd.arg("-R").arg("-p").arg(from.join(".")).arg(to);
    process::run(ctx, &mut cmd)
}

/// What ob keeps of a port's last build: the stamp it was built at, and
/// the files it wrote into the sysroot, as paths beneath it
/// ([`build_listed`]).
#[derive(Debug, PartialEq, Eq)]
struct InstallList {
    stamp: u64,
    files: BTreeSet<PathBuf>,
}

/// The install list of each port that ob built, by the port's name
/// ([`install_lists`]).
type InstallLists = BTreeMap<String, InstallList>;

/// Where the stamp of the port `name`'s last build is kept.
fn stamp_path(ctx: &Ctx, name: &str) -> PathBuf {
    ctx.out.join("ports").join(format!("{name}.stamp"))
}

/// A stamp as its file holds it, and as an install list's first line.
fn stamp_line(stamp: u64) -> String {
    format!("{stamp:016x}\n")
}

/// Where the install list of the port `name`'s last build is kept, beside
/// its stamp: the build's stamp, then the files it wrote into the sysroot,
/// one path beneath the sysroot a line.
fn install_list_path(ctx: &Ctx, name: &str) -> PathBuf {
    ctx.out.join("ports").join(format!("{name}.files"))
}

/// Every install list in `out/ports`: those of the ports in `ports/`, and
/// of any that ob built before and `ports/` no longer has.
///
/// # Errors
///
/// When a list cannot be read, does not start with a stamp, or names a
/// path that does not stay beneath the sysroot: ob removes what a list
/// names, and a list comes back with a restored cache.
fn install_lists(ctx: &Ctx) -> Result<InstallLists> {
    let dir = ctx.out.join("ports");
    let mut lists = InstallLists::new();
    if !dir.is_dir() {
        return Ok(lists);
    }
    for entry in std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))? {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        let name = path.file_name().and_then(OsStr::to_str).and_then(|n| n.strip_suffix(".files"));
        let Some(name) = name else { continue };
        let text = std::fs::read(&path).context(|| format!("reading {}", path.display()))?;
        let mut lines = text.split(|&byte| byte == b'\n');
        let stamp = lines
            .next()
            .and_then(|line| std::str::from_utf8(line).ok())
            .and_then(|line| u64::from_str_radix(line, 16).ok());
        let Some(stamp) = stamp else {
            return Err(Error::new(format!("{} does not start with a stamp", path.display()))
                .hint("run `./ob clean`, and build again"));
        };
        let mut files = BTreeSet::new();
        for line in lines.filter(|line| !line.is_empty()) {
            let file = PathBuf::from(OsStr::from_bytes(line));
            if !file.components().all(|part| matches!(part, Component::Normal(_))) {
                return Err(Error::new(format!(
                    "{} lists {}, which is not a path beneath the sysroot",
                    path.display(),
                    file.display()
                ))
                .hint("run `./ob clean`, and build again"));
            }
            files.insert(file);
        }
        lists.insert(name.to_owned(), InstallList { stamp, files });
    }
    Ok(lists)
}

/// Checks that each port with a stamp in `out/ports` has the install list
/// of the build at that stamp. A stamp that no list names is that of a
/// build an ob without the lists made, as an older commit's does
/// ([`INSTALL_LISTS`]), and ob cannot tell which files in the sysroot that
/// build installed, nor remove them.
///
/// # Errors
///
/// When a stamp cannot be read, or is not the one its port's list names.
fn check_listed(ctx: &Ctx, lists: &InstallLists) -> Result<()> {
    let dir = ctx.out.join("ports");
    if !dir.is_dir() {
        return Ok(());
    }
    let mut unlisted = BTreeSet::new();
    for entry in std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))? {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        let name = path.file_name().and_then(OsStr::to_str).and_then(|n| n.strip_suffix(".stamp"));
        let Some(name) = name else { continue };
        let stamp =
            std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
        if lists.get(name).is_none_or(|list| stamp_line(list.stamp) != stamp) {
            unlisted.insert(name.to_owned());
        }
    }
    let Some(first) = unlisted.first() else {
        return Ok(());
    };
    Err(Error::new(format!(
        "out/sysroot holds builds of ports that ob did not list, as {first}'s, so it cannot remove \
         their files (ADR 0924)"
    ))
    .hint("an older ob, which does not list builds, built them; run `./ob clean`, and build again"))
}

/// Builds `port` as [`build`] does, after removing what its last build
/// installed ([`uninstall`]), and lists the files this build writes into
/// the sysroot under its `stamp`, whether it succeeds or not, so that the
/// next build of the port removes them in turn.
fn build_listed(
    ctx: &Ctx,
    toolchain: &Toolchain,
    port: &Port,
    stamp: u64,
    lists: &mut InstallLists,
) -> Result<()> {
    let name = &port.recipe.name;
    uninstall(ctx, name, lists)?;
    let sysroot = ctx.out.join("sysroot");
    process::create_dir(&sysroot)?;
    process::create_dir(&ctx.out.join("ports"))?;
    // The list is written with no files as the build starts: the files the
    // build writes are those whose inodes change after its inode did.
    let list = install_list_path(ctx, name);
    write_file(&list, &stamp_line(stamp))?;
    let meta = std::fs::metadata(&list).context(|| format!("reading {}", list.display()))?;
    let started = (meta.ctime(), meta.ctime_nsec());
    let built = build(ctx, toolchain, port);
    let listed = changed_since(&sysroot, started).and_then(|files| {
        let mut text = stamp_line(stamp).into_bytes();
        for file in &files {
            text.extend_from_slice(file.as_os_str().as_bytes());
            text.push(b'\n');
        }
        std::fs::write(&list, text).context(|| format!("writing {}", list.display()))?;
        lists.insert(name.clone(), InstallList { stamp, files });
        Ok(())
    });
    built.and(listed)
}

/// The files beneath `sysroot` whose inodes changed at `since` or later,
/// as paths beneath it: those that a build started then made, wrote over
/// or changed the mode of. Only the kernel sets the time an inode changed;
/// a file's modification time is often its source's, which install
/// programs copy, as Meson's does.
fn changed_since(sysroot: &Path, since: (i64, i64)) -> Result<BTreeSet<PathBuf>> {
    let mut files = Vec::new();
    list_files(sysroot, &mut files)?;
    let mut changed = BTreeSet::new();
    for file in &files {
        let meta =
            std::fs::symlink_metadata(file).context(|| format!("reading {}", file.display()))?;
        if (meta.ctime(), meta.ctime_nsec()) >= since {
            changed.insert(file.strip_prefix(sysroot).unwrap_or(file).to_path_buf());
        }
    }
    Ok(changed)
}

/// The files of `name`'s install list that no other port's list holds. A
/// file that two ports' builds wrote, as an index each adds its entries
/// to, is the other's as well, and stays for it.
fn own_files(name: &str, lists: &InstallLists) -> Vec<PathBuf> {
    let Some(list) = lists.get(name) else {
        return Vec::new();
    };
    list.files
        .iter()
        .filter(|file| {
            !lists.iter().any(|(other, list)| other != name && list.files.contains(*file))
        })
        .cloned()
        .collect()
}

/// Removes what the port `name`'s last build installed: first its stamp,
/// so that a build cut short after this is never taken for one that is up
/// to date, then its own files in the sysroot ([`own_files`]), with the
/// folders that leaves empty, and its install list.
fn uninstall(ctx: &Ctx, name: &str, lists: &mut InstallLists) -> Result<()> {
    remove_if_there(&stamp_path(ctx, name))?;
    let sysroot = ctx.out.join("sysroot");
    for file in own_files(name, lists) {
        let path = sysroot.join(file);
        remove_if_there(&path)?;
        for folder in path.ancestors().skip(1).take_while(|folder| *folder != sysroot) {
            match std::fs::remove_dir(folder) {
                Ok(()) => {}
                // A folder that is gone already may be in one left empty.
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) if err.kind() == std::io::ErrorKind::DirectoryNotEmpty => break,
                Err(err) => {
                    return Err(Error::new(format!("removing {}: {err}", folder.display())));
                }
            }
        }
    }
    lists.remove(name);
    remove_if_there(&install_list_path(ctx, name))
}

/// Uninstalls each port that ob built before and `recipes` no longer has,
/// as one that only another branch has, if it installed files no other
/// port did: it then loses its stamp too, and is built again if it comes
/// back. One that installed none, as a bundle's port, keeps its build.
fn uninstall_gone(
    ctx: &Ctx,
    recipes: &[(Recipe, PathBuf)],
    lists: &mut InstallLists,
) -> Result<()> {
    let gone: Vec<String> = lists
        .keys()
        .filter(|name| !recipes.iter().any(|(recipe, _)| recipe.name == **name))
        .cloned()
        .collect();
    for name in gone {
        if !own_files(&name, lists).is_empty() {
            step(&format!("Removing the files of port {name}, which ports/ no longer has"));
            uninstall(ctx, &name, lists)?;
        }
    }
    Ok(())
}

/// Removes the file `path`, if it is there.
fn remove_if_there(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            Err(Error::new(format!("removing {}: {err}", path.display())))
        }
        _ => Ok(()),
    }
}

/// Where port `name` is built: its sources in `src`, its build in `build`,
/// under `target/ports/work`. A tool that uses what a port builds for this
/// machine (`ob boot speech` runs eSpeak NG's) looks there.
pub fn work_dir(ctx: &Ctx, name: &str) -> PathBuf {
    ctx.target.join("ports/work").join(name)
}

/// Whether a port builds from the programs' workspace, whose manifest its
/// tree lists. Cargo then reads every `[patch.crates-io]` path of the
/// workspace, so the crates it patches must be in place
/// ([`crate::patched::PROGRAMS`]) even for a program that links none.
fn builds_the_programs_workspace(recipe: &Recipe) -> bool {
    recipe.source.tree.iter().any(|path| path == crate::userspace::STD_MANIFEST)
}

/// Builds one port: a fresh copy of its sources with its patches applied,
/// then its build.sh.
fn build(ctx: &Ctx, toolchain: &Toolchain, port: &Port) -> Result<()> {
    let (recipe, dir) = (&port.recipe, port.dir.as_path());
    step(&format!("Building port {} {}", recipe.name, recipe.version));
    if builds_the_programs_workspace(recipe) {
        crate::patched::ensure(ctx, &crate::patched::PROGRAMS)?;
    }
    let work = work_dir(ctx, &recipe.name);
    if work.exists() {
        std::fs::remove_dir_all(&work).context(|| format!("removing {}", work.display()))?;
    }
    let src = work.join("src");
    let build_dir = work.join("build");
    match &port.source {
        Some(source) if recipe.source.git.is_empty() => copy_tree(ctx, source, &src)?,
        Some(source) => export(ctx, source, &src, &recipe.source.paths)?,
        None => process::create_dir(&src)?,
    }
    for (extra, source) in recipe.extra.iter().zip(&port.extras) {
        export(ctx, source, &src.join(&extra.path), &[])?;
    }
    for (krate, source) in recipe.crates.iter().zip(&port.crates) {
        copy_tree(ctx, source, &src.join(krate.path()))?;
    }
    for (module, source) in recipe.modules.iter().zip(&port.modules) {
        copy_tree(ctx, source, &src.join(module.dir()))?;
    }
    copy_downloads(ctx, recipe, &src)?;
    apply_patches(ctx, dir, &src)?;
    if crate::doctor::on_dukovo() {
        answer_config_guess(&src)?;
    }
    // The lock, at the top of the patched source, and an npm cache that
    // holds every package of it, for an `npm ci` without the network.
    let mut npm_env = Vec::new();
    if let Some(npm) = &recipe.npm {
        crate::npm::check_node(&recipe.name)?;
        let lock = dir.join(&npm.lock);
        std::fs::copy(&lock, src.join(crate::npm::LOCK_NAME))
            .context(|| format!("copying {} to the source", lock.display()))?;
        let packages = crate::npm::read_lock(&lock)?;
        let tarballs = crate::npm::fetch(ctx, &recipe.name, &packages)?;
        let cache = work.join("npm-cache");
        crate::npm::fill_cache(ctx, &cache, &tarballs)?;
        npm_env = crate::npm::build_env(&cache);
    }
    if !recipe.modules.is_empty() {
        // Each module's path, version, folder, and whether it takes the
        // place of every version, for build.sh to install them by.
        let mut list = String::new();
        for m in &recipe.modules {
            let versions = if m.all_versions { "all" } else { "one" };
            let _ = writeln!(list, "{} {} {} {versions}", m.path, m.version, m.dir());
        }
        write_file(&src.join(GO_MODULE_LIST), &list)?;
    }
    process::create_dir(&build_dir)?;
    let info = info_dir(ctx, &recipe.name);
    if info.exists() {
        std::fs::remove_dir_all(&info).context(|| format!("removing {}", info.display()))?;
    }
    process::create_dir(&info)?;
    let bundle = crate::bundles::staging(ctx, &recipe.name);
    if bundle.exists() {
        std::fs::remove_dir_all(&bundle).context(|| format!("removing {}", bundle.display()))?;
    }
    if recipe.bundle.is_some() {
        process::create_dir(&bundle)?;
    }
    // The Python packages of an application are installed before build.sh
    // runs, which may add to them.
    let mut python_env = Vec::new();
    if let Some(python) = &recipe.python {
        python_env =
            crate::python_packages::prepare(ctx, recipe, python, dir, &src, &bundle, &info)?;
    }
    let sysroot = ctx.out.join("sysroot");
    process::create_dir(&sysroot)?;
    let jobs = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![toolchain.bin()];
    paths.extend(std::env::split_paths(&path));
    let mut cmd = Command::new("sh");
    if let Some(bootstrap) = &recipe.bootstrap {
        cmd.env("GOROOT_BOOTSTRAP", go_bootstrap(ctx, recipe, bootstrap)?);
    }
    cmd.arg(dir.join("build.sh"))
        .current_dir(&work)
        .env(
            "PATH",
            std::env::join_paths(paths)
                .map_err(|err| Error::new(format!("building PATH: {err}")))?,
        )
        .env("PORT_DIR", dir)
        .env("PORT_SRC", &src)
        .env("PORT_BUILD", &build_dir)
        .env("PORT_INFO", &info)
        .env("PORT_BUNDLE", &bundle)
        .env("SYSROOT", &sysroot)
        .env("TOOLCHAIN", &toolchain.dir)
        // compiler-rt's library of helpers, for a compiler that links
        // programs for Radix itself.
        .env("BUILTINS", toolchain.builtins())
        .env("CARGO_RADIX", toolchain.cargo())
        .env("GO_RADIX", toolchain.go())
        .env("RUST_TARGET", crate::userspace::STD_TARGET_NAME)
        .env("RUST_TARGET_PATH", ctx.root.join(crate::userspace::STD_TARGET_FOLDER))
        .env("PREFIX", "/system")
        .env("JOBS", jobs.to_string())
        .env("HOST", TRIPLE)
        .envs(BUILD_TOOLS.map(|(variable, name)| (variable, format!("{TRIPLE}-{name}"))))
        .env("CFLAGS", "-O2")
        .env("CXXFLAGS", "-O2")
        .env("CROSS_FILE", toolchain.cross_file())
        .env("CMAKE_TOOLCHAIN_FILE", toolchain.cmake_toolchain_file())
        .env("LIBC_CROSS_FILE", toolchain.libc_cross_file())
        // The host's settings must not reach a build for Radix.
        .env_remove("CPPFLAGS")
        .env_remove("LDFLAGS")
        .env_remove("PKG_CONFIG_PATH")
        .env("PKG_CONFIG_LIBDIR", sysroot.join("system/libraries/pkgconfig"))
        .env("PKG_CONFIG_SYSROOT_DIR", &sysroot)
        .env("SOURCE_DATE_EPOCH", PORT_TIME)
        // The host's language must not reach a build either: uutils'
        // uucore, for one, builds in the translations of LANG's.
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        // What a recipe that sets compiler flags itself, and does not use
        // the toolchain's wrappers, adds to them so that what it builds
        // does not record where it was built (ADR 0535): the flags for
        // Rust's compiler, as Cargo's CARGO_ENCODED_RUSTFLAGS has them,
        // separated by the unit separator.
        .env("REMAP_RUSTFLAGS", crate::repro::rustc_flags(ctx).join("\x1f"))
        .envs(npm_env)
        .envs(python_env);
    // A port's crates and the crates ports patch for Radix are path
    // dependencies outside its workspace, whose identity Cargo would take
    // from where the checkout is (ADR 0535).
    crate::rustc_wrapper::configure(ctx, &mut cmd);
    process::run(ctx, &mut cmd)
        .map_err(|err| Error::new(format!("port {}: {err}", recipe.name)))?;
    if !recipe.source.tree.is_empty() {
        let list = info.join("crates.txt");
        let crates =
            std::fs::read_to_string(&list).context(|| format!("reading {}", list.display()))?;
        let outside = outside_tree(ctx, &recipe.source.tree, &crates);
        if !outside.is_empty() {
            return Err(Error::new(format!(
                "port {}: its build links {}, which the recipe's tree does not name",
                recipe.name,
                outside.join(", ")
            )));
        }
    }
    if let Some(spec) = &recipe.bundle {
        for command in &spec.commands {
            if !bundle.join("bin").join(command).is_file() {
                return Err(Error::new(format!(
                    "port {}: build.sh installed no bin/{command} in $PORT_BUNDLE",
                    recipe.name
                )));
            }
        }
    }
    if let Some(python) = &recipe.python {
        crate::python_packages::finish(ctx, recipe, python, &bundle, &info)?;
    }
    // The packages of npm's that reach the output are listed, so that
    // their licenses are known.
    if recipe.npm.is_some() && !info.join(crate::npm::SHIPPED_LIST).is_file() {
        return Err(Error::new(format!(
            "port {}: build.sh wrote no $PORT_INFO/{}, the npm packages its output holds",
            recipe.name,
            crate::npm::SHIPPED_LIST
        )));
    }
    // Nothing a recipe or build.sh says goes in the image may be missing.
    for file in &image_list(ctx, recipe)? {
        let path = sysroot.join(file);
        let there = if file.ends_with('/') { path.is_dir() } else { path.is_file() };
        if !there {
            return Err(Error::new(format!(
                "port {}: build.sh installed no {file} in the sysroot",
                recipe.name
            )));
        }
    }
    Ok(())
}

/// Applies the patches of the port in `dir` to its source `src`, in name
/// order.
pub fn apply_patches(ctx: &Ctx, dir: &Path, src: &Path) -> Result<()> {
    let patches = dir.join("patches");
    if patches.is_dir() {
        apply_patch_files(ctx, &patch_files(&patches)?, src)?;
    }
    Ok(())
}

/// The `.patch` files directly in `folder`, in name order.
pub fn patch_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut list: Vec<PathBuf> = std::fs::read_dir(folder)
        .context(|| format!("reading {}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "patch"))
        .collect();
    list.sort();
    Ok(list)
}

/// Applies each of `files` to the source `src`, in the order given.
pub fn apply_patch_files(ctx: &Ctx, files: &[PathBuf], src: &Path) -> Result<()> {
    for patch in files {
        let mut cmd = Command::new("patch");
        cmd.args(["-p1", "--batch", "--forward", "--quiet", "-d"]).arg(src).arg("-i").arg(patch);
        process::run(ctx, &mut cmd)?;
    }
    Ok(())
}

/// What each `config.guess` of a port's source is on Dukovo: GNU's script
/// that names the computer it runs on gives up there, and with it every
/// configure script and `CMakeLists.txt` that asks it, as ncurses's does
/// for the `tic` it runs while it builds. It says what it says on Linux,
/// whose interface Dukovo's C library follows (radix-posix(7)): a name
/// each `config.sub` knows, and the same build as there.
/// `x86_64-radix-configure` names the build machine without it on Dukovo.
const CONFIG_GUESS: &str = "#!/bin/sh\n\
    # Written by ob on Dukovo, which config.guess does not know (ob(1), PORTS).\n\
    echo x86_64-pc-linux-gnu\n";

/// Puts [`CONFIG_GUESS`] in the place of every `config.guess` under `src`,
/// SQLite's `autosetup-config.guess` among them.
fn answer_config_guess(src: &Path) -> Result<()> {
    let mut folders = vec![src.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let reading = || format!("reading {}", folder.display());
        for entry in std::fs::read_dir(&folder).context(reading)? {
            let entry = entry.context(reading)?;
            let (path, kind) = (entry.path(), entry.file_type().context(reading)?);
            let guess = entry.file_name().as_encoded_bytes().ends_with(b"config.guess");
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() && guess {
                // Made anew, as a source may be for reading only.
                std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
                write_script(&path, CONFIG_GUESS)?;
            }
        }
    }
    Ok(())
}

/// Where a port's build.sh leaves what ob needs to know of the build
/// (`$PORT_INFO`): `image`, the files it installed for the image beyond
/// those the recipe names, one path beneath the sysroot a line, such as
/// manual pages; and for a port in Rust, the crates it linked
/// (`crates.txt`, as `cargo tree --format '{p}|{l}'` lists them) and its
/// `Cargo.lock`, for the license manifest.
pub fn info_dir(ctx: &Ctx, name: &str) -> PathBuf {
    ctx.out.join("ports").join(name)
}

/// The modules the programs of the port `name` link, from the
/// `modules.txt` its build.sh left in its info folder: what `go version
/// -m` printed for each program it installed. None for a port that left
/// none, as a port that is not in Go.
pub fn go_modules_linked(ctx: &Ctx, name: &str) -> Result<Option<Vec<LinkedModule>>> {
    let file = info_dir(ctx, name).join("modules.txt");
    if !file.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    linked_go_modules(&text)
        .map(Some)
        .map_err(|err| Error::new(format!("{}: {err}", file.display())))
}

/// What of the sysroot a port puts in the image: what its recipe names,
/// then what its build.sh listed in `$PORT_INFO/image`.
fn image_list(ctx: &Ctx, recipe: &Recipe) -> Result<Vec<String>> {
    let mut list = recipe.image.clone();
    let listed = info_dir(ctx, &recipe.name).join("image");
    if listed.is_file() {
        let text =
            std::fs::read_to_string(&listed).context(|| format!("reading {}", listed.display()))?;
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if line.starts_with('/') || line.split('/').any(|part| part == "..") {
                return Err(Error::new(format!(
                    "port {}: `{line}` in {} is not a path beneath the sysroot",
                    recipe.name,
                    listed.display()
                )));
            }
            list.push(line.to_string());
        }
    }
    Ok(list)
}

/// The files of `recipe`'s image in `sysroot`, as (path in the image,
/// path on the host) pairs, in name order.
pub fn image_files(ctx: &Ctx, recipe: &Recipe, sysroot: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    for file in &image_list(ctx, recipe)? {
        let path = sysroot.join(file);
        if !file.ends_with('/') {
            files.push((file.clone(), path));
            continue;
        }
        let mut found = Vec::new();
        list_files(&path, &mut found)?;
        found.sort();
        for host in found {
            let inside = host.strip_prefix(sysroot).unwrap_or(&host);
            files.push((inside.to_string_lossy().into_owned(), host));
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a build for an image leaves out puts no file into the image, and
    /// is needed by nothing that the build takes.
    #[test]
    fn a_build_for_an_image_leaves_out_what_only_bundles_need() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut all: BTreeMap<String, (Recipe, bool)> = BTreeMap::new();
        for dir in std::fs::read_dir(root.join("ports")).unwrap() {
            let dir = dir.unwrap().path();
            let Ok(text) = std::fs::read_to_string(dir.join("recipe.toml")) else { continue };
            let recipe: Recipe = toml::from_str(&text).unwrap();
            // A port lists its files in its recipe, or its build does.
            let build = std::fs::read_to_string(dir.join("build.sh")).unwrap_or_default();
            let in_image = !recipe.image.is_empty() || build.contains("$PORT_INFO/image");
            all.insert(recipe.name.clone(), (recipe, in_image));
        }
        let left_out = |recipe: &Recipe| {
            recipe.bundle.is_some()
                || recipe.compiler
                || FOR_BUNDLES.contains(&recipe.name.as_str())
        };
        for name in FOR_BUNDLES {
            assert!(all[*name].0.bundle.is_none(), "{name} is a bundle, and left out as one");
        }
        for (name, (recipe, in_image)) in &all {
            if left_out(recipe) {
                assert!(!in_image, "{name} has files in the image");
                continue;
            }
            for needed in &recipe.depends {
                assert!(!left_out(&all[needed].0), "{name} needs {needed}, which is left out");
            }
        }
    }

    #[test]
    fn ports_are_built_at_the_start_of_2026() {
        // 56 years from 1970, 14 of them leap years, in seconds.
        let days = 56 * 365 + 14;
        assert_eq!(PORT_TIME.parse::<u64>().unwrap(), days * 86_400);
    }

    #[test]
    fn a_folder_linked_from_a_port_counts_by_its_files() {
        let root = std::env::temp_dir().join(format!("ob-linked-patches-{}", std::process::id()));
        let (go, radix) = (root.join("go"), root.join("go-radix"));
        std::fs::create_dir_all(go.join("patches")).unwrap();
        std::fs::create_dir_all(&radix).unwrap();
        std::fs::write(go.join("patches/0001-a.patch"), "one\n").unwrap();
        std::fs::write(radix.join("recipe.toml"), "name = \"go-radix\"\n").unwrap();
        std::os::unix::fs::symlink("../go/patches", radix.join("patches")).unwrap();
        let hash = |dir: &Path| {
            let mut hasher = DefaultHasher::new();
            hash_folder(dir, false, &mut hasher).unwrap();
            hasher.finish()
        };
        let before = hash(&radix);
        assert_eq!(hash(&radix), before);
        // A patch changed, or one added, in the linked folder is a change
        // to the port that links it.
        std::fs::write(go.join("patches/0001-a.patch"), "two\n").unwrap();
        let changed = hash(&radix);
        assert_ne!(changed, before);
        std::fs::write(go.join("patches/0002-b.patch"), "three\n").unwrap();
        assert_ne!(hash(&radix), changed);
        // A link to a file still counts by the link itself, as before.
        std::fs::remove_file(go.join("patches/0002-b.patch")).unwrap();
        std::fs::write(go.join("patches/0001-a.patch"), "one\n").unwrap();
        assert_eq!(hash(&radix), before);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_stamp_changes_with_the_ports_it_needs_and_no_others() {
        let root = scratch("stamps");
        let ctx = test_ctx(&root);
        let toolchain = Toolchain::bare(root.join("out/toolchain"));
        for dir in [toolchain.bin(), toolchain.dir.join("meson"), toolchain.autotools()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::create_dir_all(toolchain.cmake()).unwrap();
        std::fs::create_dir_all(root.join("out/sysroot/system/include/radix")).unwrap();
        let recipe = |name: &str, depends: &str| -> (Recipe, PathBuf) {
            let text = format!(
                "name = \"{name}\"\nversion = \"1\"\nsummary = \"{name}\"\nlicense = \"MIT\"\n\
                 homepage = \"https://x\"\ndepends = [{depends}]\n[source]\n\
                 git = \"https://x/{name}.git\"\n\
                 commit = \"0123456789012345678901234567890123456789\"\n"
            );
            let dir = root.join("ports").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("recipe.toml"), &text).unwrap();
            (toml::from_str(&text).unwrap(), dir)
        };
        // In build order: each port after those it needs.
        let recipes = [recipe("libc", ""), recipe("zlib", "\"libc\""), recipe("tzdata", "")];
        let before = stamps(&ctx, &toolchain, &recipes).unwrap();
        assert_eq!(before.len(), 3);
        assert_eq!(stamps(&ctx, &toolchain, &recipes).unwrap(), before);
        std::fs::write(root.join("ports/libc/build.sh"), "make\n").unwrap();
        let after = stamps(&ctx, &toolchain, &recipes).unwrap();
        assert_ne!(after["libc"], before["libc"]);
        assert_ne!(after["zlib"], before["zlib"], "zlib needs libc");
        assert_eq!(after["tzdata"], before["tzdata"], "tzdata needs nothing that changed");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_port_that_is_not_taken_is_left_out_of_the_stamps_and_the_build() {
        let root = scratch("port-set");
        let ctx = test_ctx(&root);
        let toolchain = Toolchain::bare(root.join("out/toolchain"));
        for dir in [toolchain.bin(), toolchain.dir.join("meson"), toolchain.autotools()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::create_dir_all(toolchain.cmake()).unwrap();
        std::fs::create_dir_all(root.join("out/sysroot/system/include/radix")).unwrap();
        // The line's build requirements, which an application's stamp holds.
        std::fs::create_dir_all(root.join("wheels")).unwrap();
        std::fs::write(root.join("wheels/build-requirements-3.12.txt"), "pip==1\n").unwrap();
        let recipe = |name: &str, depends: &str, extra: &str| -> (Recipe, PathBuf) {
            let text = format!(
                "name = \"{name}\"\nversion = \"1\"\nsummary = \"{name}\"\nlicense = \"MIT\"\n\
                 homepage = \"https://x\"\ndepends = [{depends}]\n[source]\n\
                 git = \"https://x/{name}.git\"\n\
                 commit = \"0123456789012345678901234567890123456789\"\n{extra}"
            );
            let dir = root.join("ports").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("recipe.toml"), &text).unwrap();
            (toml::from_str(&text).unwrap(), dir)
        };
        let compiler = |name: &str, depends: &str| {
            let (mut recipe, dir) = recipe(name, depends, "");
            recipe.compiler = true;
            (recipe, dir)
        };
        let app = "[python]\nline = \"3.12\"\nlock = \"requirements.lock\"\n";
        let bundle = "[bundle]\nid = \"org.x.pager\"\nname = \"pager\"\ncommands = [\"pager\"]\n";
        // In build order: the application after its Python, a plugin of it
        // after the application, a compiler with a port that needs it, a port
        // that needs neither, a bundle with it, and a port for bundles alone.
        let recipes = [
            recipe("libc", "", ""),
            recipe("python3.12", "\"libc\"", ""),
            recipe("webui", "\"python3.12\"", app),
            recipe("webui-plugin", "\"webui\"", ""),
            compiler("clang", "\"libc\""),
            recipe("clang-tidy", "\"clang\"", ""),
            recipe("zlib", "\"libc\"", ""),
            recipe("pager", "\"zlib\"", bundle),
            recipe("go", "", ""),
        ];
        let everything = PortSet { bundles: true, python_apps: true, compilers: true, part: None };
        let apps = PortSet { compilers: false, ..everything };
        let names = |set| left_out(&recipes, set).into_keys().collect::<Vec<_>>();
        assert!(names(everything).is_empty());
        assert_eq!(names(apps), ["clang", "clang-tidy"]);
        assert_eq!(names(PortSet { compilers: true, ..PortSet::BASE }), ["webui", "webui-plugin"]);
        assert_eq!(names(PortSet::BASE), ["clang", "clang-tidy", "webui", "webui-plugin"]);
        assert_eq!(
            names(PortSet::IMAGE),
            ["clang", "clang-tidy", "go", "pager", "webui", "webui-plugin"]
        );
        let all = taken_stamps(&ctx, &toolchain, &recipes, everything).unwrap();
        assert_eq!(all, stamps(&ctx, &toolchain, &recipes).unwrap());
        let taken = taken_stamps(&ctx, &toolchain, &recipes, PortSet::BASE).unwrap();
        assert_eq!(taken.keys().collect::<Vec<_>>(), ["go", "libc", "pager", "python3.12", "zlib"]);
        // The ports both lists hold have the same stamps in each, so that the
        // ports built without the others are those a build with them
        // finds up to date.
        for (name, stamp) in &taken {
            assert_eq!(all[name], *stamp, "{name}");
        }
        // What the build takes again: a change to the Python the
        // application needs builds it again only when it is not left out,
        // and no port can be asked for by name when it is.
        let again = |rebuild: &str, set| {
            rebuilt(&recipes, &[rebuild.to_string()], &left_out(&recipes, set))
                .map(|again| again.into_iter().collect::<Vec<_>>())
        };
        assert_eq!(again("python3.12", apps).unwrap(), ["python3.12", "webui", "webui-plugin"]);
        assert_eq!(again("python3.12", PortSet::BASE).unwrap(), ["python3.12"]);
        assert_eq!(again("webui", apps).unwrap(), ["webui", "webui-plugin"]);
        let refused = |rebuild: &str, set, why: &str| {
            let err = again(rebuild, set).unwrap_err().to_string();
            assert!(
                err.contains(&format!("port {rebuild} is left out")) && err.contains(why),
                "{err}"
            );
        };
        refused("webui", PortSet::BASE, "after the wheels");
        refused("clang", apps, "./ob ports --compilers");
        refused("clang-tidy", apps, "needs clang");
        refused("pager", PortSet::IMAGE, "no image holds");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// CI builds each part of the bundles' ports on a machine of its own (ADR
    /// 1450): every port is in one part, no part needs a port of another, and
    /// none takes much longer than its share.
    #[test]
    fn the_parts_of_the_ports_hold_each_once_and_take_about_as_long() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let recipes = recipes(&test_ctx(&root)).unwrap();
        let image = left_out(&recipes, PortSet::IMAGE);
        let base = left_out(&recipes, PortSet::BASE);
        let workflow = std::fs::read_to_string(root.join(".github/workflows/ports.yml")).unwrap();
        let matrix = workflow.lines().find_map(|line| line.trim().strip_prefix("part: [")).unwrap();
        let count = matrix.trim_end_matches(']').split(',').count();
        let mut taken = BTreeMap::new();
        let mut times = Vec::new();
        for number in 1..=count {
            let part = Part { number, of: count };
            let out = left_out(&recipes, PortSet { part: Some(part), ..PortSet::BASE });
            let mut seconds = 0;
            for (recipe, _) in &recipes {
                let name = recipe.name.as_str();
                if out.contains_key(name) {
                    continue;
                }
                for dep in &recipe.depends {
                    assert!(!out.contains_key(dep), "{name} is in part {number}, {dep} is not");
                }
                if image.contains_key(name) {
                    assert_eq!(taken.insert(name, number), None, "{name} is in two parts");
                    let minutes = MINUTES.iter().find(|(port, _)| *port == name);
                    seconds += minutes.map_or(SHORT_PORT, |(_, minutes)| minutes * 60);
                }
            }
            times.push(seconds);
        }
        for name in image.keys() {
            assert_eq!(taken.contains_key(name.as_str()), !base.contains_key(name), "{name}");
        }
        for (name, _) in MINUTES {
            assert!(taken.contains_key(name), "MINUTES has {name}, which is in no part");
        }
        let share = times.iter().sum::<u32>() / u32::try_from(count).unwrap();
        for time in &times {
            assert!(*time <= share + share / 4, "the parts take {times:?} seconds");
        }
    }

    #[test]
    fn a_part_is_read_as_its_number_of_how_many() {
        assert_eq!("2/3".parse::<Part>().unwrap(), Part { number: 2, of: 3 });
        for wrong in ["", "2", "0/3", "4/3", "1/0", "a/3", "1/3/5", "-1/3"] {
            assert!(wrong.parse::<Part>().is_err(), "{wrong}");
        }
    }

    /// Whether `name` matches `pattern`, whose `*` stands for any run of
    /// characters, as a path of actions/cache does within a folder.
    fn glob_matches(pattern: &str, name: &str) -> bool {
        match pattern.split_once('*') {
            None => pattern == name,
            Some((head, rest)) => name.strip_prefix(head).is_some_and(|tail| {
                (0..=tail.len())
                    .any(|at| tail.is_char_boundary(at) && glob_matches(rest, &tail[at..]))
            }),
        }
    }

    /// CI builds the ports of Python applications in ci.yml's wheels job
    /// alone, after the wheels, and keeps each with them in that job's cache,
    /// which the boot job restores with the same paths and key, as a cache
    /// is found only by both (ADR 0936). A change to such a port runs the
    /// job and names another cache. Every other job that builds the ports
    /// builds no wheels, and leaves them out.
    #[test]
    fn ci_builds_the_python_applications_in_the_wheels_job_alone() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        // The wheels job's step that restores and saves the cache, and the
        // boot job's that restores it.
        let steps: Vec<(Vec<&str>, &str)> = ci
            .split("- name: Restore the wheels\n")
            .skip(1)
            .map(|step| {
                let paths = step.split("path: |\n").nth(1).unwrap_or_default();
                let paths = paths
                    .lines()
                    .map(str::trim)
                    .take_while(|line| {
                        !line.is_empty() && !line.starts_with('#') && !line.contains(':')
                    })
                    .collect();
                let key = step.lines().map(str::trim).find(|line| line.starts_with("key: "));
                (paths, key.unwrap_or_default())
            })
            .collect();
        assert_eq!(steps.len(), 2, "ci.yml has a step to restore the wheels in two jobs");
        assert_eq!(steps[0], steps[1], "the wheels job saves the cache the boot job restores");
        let (paths, key) = &steps[0];
        assert!(paths.contains(&"out/wheels"), "{paths:?}");
        let scope = ci.lines().find(|line| line.contains("echo \"wheels=$(needs '")).unwrap();
        let scoped = scope.split("ports/(").nth(1).unwrap().split(")/").next().unwrap();
        let ctx = test_ctx(&root);
        let recipes = recipes(&ctx).unwrap();
        for (recipe, _) in recipes.iter().filter(|(recipe, _)| recipe.python.is_some()) {
            let name = &recipe.name;
            for path in [format!("out/ports/{name}.stamp"), format!("out/ports/{name}.files")] {
                assert!(paths.contains(&path.as_str()), "the wheels' cache lacks {path}");
            }
            assert!(paths.contains(&format!("out/ports/{name}").as_str()), "{name}'s folder");
            if let Some(bundle) = &recipe.bundle {
                let file = format!("{}-{}.{}", bundle.id, recipe.version, dkv::EXTENSION);
                assert!(
                    paths.iter().any(|path| path
                        .strip_prefix("out/bundles/")
                        .is_some_and(|pattern| glob_matches(pattern, &file))),
                    "the wheels' cache lacks out/bundles/{file}"
                );
            }
            assert!(key.contains(&format!("'ports/{name}/**'")), "the key does not name {name}");
            assert!(scoped.split('|').any(|port| port == name), "{name} does not run the job");
        }
        // Every `./ob ports` that builds, or prints the stamps, in a workflow
        // or an action leaves the applications out, but the wheels job's.
        let mut files = Vec::new();
        for folder in [".github/workflows", ".github/actions"] {
            list_files(&root.join(folder), &mut files).unwrap();
        }
        let mut building = Vec::new();
        for file in files.iter().filter(|file| file.extension().is_some_and(|e| e == "yml")) {
            let text = std::fs::read_to_string(file).unwrap();
            for line in text.lines().map(str::trim) {
                let line = line.strip_prefix("run: ").unwrap_or(line);
                let Some(command) = line.strip_prefix("./ob ") else { continue };
                let mut words = command.split_whitespace().skip_while(|w| w.starts_with("--"));
                if words.next() != Some("ports") {
                    continue;
                }
                let words: Vec<&str> = words.collect();
                if matches!(words.first(), Some(&("outdated" | "audit"))) {
                    continue;
                }
                if !["--no-python-apps", "--image", "--part"].iter().any(|o| words.contains(o)) {
                    building.push(format!("{}: {line}", file.display()));
                }
            }
        }
        assert_eq!(building.len(), 1, "{building:?}");
        assert!(building[0].contains("ci.yml: ./ob ports"), "{building:?}");
    }

    /// The compilers that run on Dukovo are the pinned toolchain's version
    /// (ADR 1442): ports/rust's source is that nightly's own, and the bundle's
    /// version names its day. So is the library that ports/rust-std builds.
    #[test]
    fn the_rust_that_runs_on_dukovo_is_the_pinned_toolchain() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pin = std::fs::read_to_string(root.join("rust-toolchain.toml")).unwrap();
        let pin: toml::Table = pin.parse().unwrap();
        let day = pin["toolchain"]["channel"].as_str().unwrap();
        let day = day.strip_prefix("nightly-").expect("the toolchain is a nightly");

        let read = |port: &str, archive: &str| {
            let recipe = root.join("ports").join(port).join("recipe.toml");
            let recipe: toml::Table = std::fs::read_to_string(recipe).unwrap().parse().unwrap();
            assert_eq!(
                recipe["source"]["url"].as_str().unwrap(),
                format!("https://static.rust-lang.org/dist/{day}/{archive}"),
                "ports/{port} has another day's source than rust-toolchain.toml"
            );
            recipe
        };
        read("rust-std", "rust-src-nightly.tar.xz");
        let recipe = read("rust", "rustc-nightly-src.tar.xz");
        let version = recipe["version"].as_str().unwrap();
        let suffix = format!("-nightly.{}", day.replace('-', ""));
        assert!(version.ends_with(&suffix), "{version} does not end in {suffix}");
    }

    #[test]
    fn header_hash_ignores_comments_but_not_code() {
        let strip = |text: &str| without_c_comments(text.as_bytes());
        let header = "struct s {\n    /*\n     * Old words.\n     */\n    int a; // why\n};\n";
        let reworded = "struct s {\n    /* New words,\n       on two lines. */\n    int a;\n};\n";
        let uncommented = "struct s {\n    int a;\n};\n";
        assert_eq!(strip(header), strip(reworded));
        assert_eq!(strip(header), strip(uncommented));
        assert_ne!(strip(header), strip("struct s {\n    long a;\n};\n"));
        // A comment marker inside a literal is part of the literal.
        assert_ne!(strip("char *p = \"/* a */\";"), strip("char *p = \"/* b */\";"));
        assert_eq!(strip("#define A 1 /* one */\n#define B 2"), strip("#define A 1\n#define B 2"));
    }

    #[test]
    fn reads_the_major_version_of_clang_lld_and_llvms_tools() {
        assert_eq!(major_in("Ubuntu clang version 20.1.2 (0ubuntu1~24.04.3)"), Some(20));
        assert_eq!(major_in("clang version 21.0.0git"), Some(21));
        assert_eq!(major_in("Ubuntu LLD 18.1.3 (compatible with GNU linkers)"), Some(18));
        assert_eq!(major_in("  Ubuntu LLVM version 20.1.2"), Some(20));
        assert_eq!(major_in("LLVM (http://llvm.org/):"), None);
    }

    /// Stand-ins for LLVM tools in `dir`, each printing `version` as its
    /// `--version` does, and a search of `dir` alone for them.
    fn fake_tools(dir: &Path, tools: &[(&str, &str)]) -> impl Fn(&str) -> Option<PathBuf> {
        std::fs::create_dir_all(dir).unwrap();
        for (name, version) in tools {
            let script = format!("#!/bin/sh\necho 'LLVM (http://llvm.org/):'\necho '{version}'\n");
            crate::process::write_test_program(&dir.join(name), &script);
        }
        let dir = dir.to_path_buf();
        move |name| Some(dir.join(name)).filter(|path| path.is_file())
    }

    #[test]
    fn an_lld_of_another_llvm_than_clangs_is_refused() {
        let dir = std::env::temp_dir().join(format!("ob-llvm-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let find = fake_tools(
            &dir,
            &[
                ("ld.lld-18", "Ubuntu LLD 18.1.3 (compatible with GNU linkers)"),
                ("ld.lld", "Ubuntu LLD 18.1.3 (compatible with GNU linkers)"),
                ("llvm-ar", "  Ubuntu LLVM version 20.1.2"),
                ("llvm-nm-20", "  Ubuntu LLVM version 20.1.2"),
                ("llvm-nm", "  Ubuntu LLVM version 18.1.3"),
            ],
        );
        let lld = llvm_tool_among("ld.lld", 20, &find);
        let ar = llvm_tool_among("llvm-ar", 20, &find);
        let nm = llvm_tool_among("llvm-nm", 20, &find);
        let strip = llvm_tool_among("llvm-strip", 20, &find);
        let _ = std::fs::remove_dir_all(&dir);
        let refused = lld.unwrap_err();
        assert!(refused.starts_with("ld.lld is LLVM 18's ("), "{refused}");
        assert!(refused.ends_with("), not Clang's LLVM 20"), "{refused}");
        assert_eq!(ar.unwrap(), (dir.join("llvm-ar"), "Ubuntu LLVM version 20.1.2".into()));
        assert_eq!(nm.unwrap().0, dir.join("llvm-nm-20"));
        assert_eq!(
            strip.unwrap_err(),
            "there is no llvm-strip-20 or llvm-strip of LLVM 20 on PATH"
        );
        assert_eq!(llvm_packages(20), "sudo apt install lld-20 llvm-20");
    }

    #[test]
    fn a_port_built_again_builds_again_every_port_that_needs_it() {
        let recipe = |name: &str, depends: &str| {
            let text = format!(
                "name = \"{name}\"\nversion = \"1\"\nsummary = \"s\"\nlicense = \"MIT\"\n\
                 homepage = \"https://example.org\"\ndepends = [{depends}]\n[source]\n"
            );
            (toml::from_str::<Recipe>(&text).unwrap(), PathBuf::new())
        };
        let recipes = [
            recipe("mlibc", ""),
            recipe("rust-std", "\"mlibc\""),
            recipe("rust-crates", "\"rust-std\""),
            recipe("zlib", "\"mlibc\""),
            recipe("rustls-ffi", "\"rust-crates\""),
            recipe("curl", "\"mlibc\", \"rustls-ffi\", \"zlib\""),
            recipe("git", "\"mlibc\", \"zlib\", \"curl\""),
            recipe("uutils-coreutils", "\"rust-crates\""),
            recipe("lua", "\"mlibc\""),
        ];
        let again = with_dependents(&recipes, &["rust-std".into()]).unwrap();
        let again: Vec<&str> = again.iter().map(String::as_str).collect();
        assert_eq!(
            again,
            ["curl", "git", "rust-crates", "rust-std", "rustls-ffi", "uutils-coreutils"]
        );
        assert_eq!(with_dependents(&recipes, &["lua".into()]).unwrap().len(), 1);
        assert!(with_dependents(&recipes, &[]).unwrap().is_empty());
        let refused = with_dependents(&recipes, &["kernel".into()]).unwrap_err();
        assert!(refused.to_string().contains("no port is named kernel"), "{refused}");
    }

    #[test]
    fn recipes_parse() {
        let text = r#"
            name = "lua"
            version = "5.4.7"
            summary = "the Lua interpreter"
            license = "MIT"
            homepage = "https://www.lua.org"
            depends = ["mlibc"]
            image = ["system/commands/lua"]
            [source]
            git = "https://github.com/lua/lua.git"
            commit = "0123456789012345678901234567890123456789"
            tag = "v5.4.7"
        "#;
        let recipe: Recipe = toml::from_str(text).unwrap();
        assert_eq!(recipe.depends, ["mlibc"]);
        assert!(!recipe.toolchain);
        assert!(toml::from_str::<Recipe>(&text.replace("summary", "sumary")).is_err());
        let bundled = format!(
            "{text}\n[[bundled]]\nname = \"musl\"\nversion = \"1.2.5\"\nlicense = \"MIT\"\n\
             homepage = \"https://musl.libc.org\"\nnotices = [\"musl/COPYRIGHT\"]\n"
        );
        let recipe: Recipe = toml::from_str(&bundled).unwrap();
        assert_eq!(recipe.bundled[0].notices, ["musl/COPYRIGHT"]);
        assert_eq!(outside_path(&recipe), None);
    }

    #[test]
    fn named_paths_stay_inside() {
        let text = r#"
            name = "x"
            version = "1"
            summary = "x"
            license = "MIT"
            homepage = "https://x"
            image = ["system/commands/x", "system/resources/x/"]
            [source]
            git = "https://x/x.git"
            commit = "0123456789012345678901234567890123456789"
        "#;
        let recipe: Recipe = toml::from_str(text).unwrap();
        assert_eq!(outside_path(&recipe), None);
        for (from, to) in [
            ("\"system/commands/x\"", "\"/etc/x\""),
            ("\"system/commands/x\"", "\"system/../../x\""),
            ("image = [", "notices = [\"../COPYING\"]\nimage = ["),
            (
                "[source]",
                "[[extra]]\npath = \"/tmp/x\"\ngit = \"https://y\"\ncommit = \"0123456789012345678901234567890123456789\"\nlicense = \"MIT\"\n[source]",
            ),
            ("commit = ", "paths = [\"a/../../b\"]\ncommit = "),
        ] {
            let recipe: Recipe = toml::from_str(&text.replacen(from, to, 1)).unwrap();
            assert!(outside_path(&recipe).is_some(), "{to}");
        }
    }

    /// A port that is only extra sources, as sqlite-cli is (linenoise and
    /// the shell the sqlite port generates), needs no source of its own;
    /// one with no source of any kind is refused.
    #[test]
    fn a_port_of_extra_sources_alone_needs_no_source() {
        let text = r#"
            name = "x"
            version = "1"
            summary = "x"
            license = "MIT"
            homepage = "https://x"
            [[extra]]
            path = "y"
            git = "https://y/y.git"
            commit = "0123456789012345678901234567890123456789"
            license = "MIT"
        "#;
        let root =
            std::env::temp_dir().join(format!("ob-extra-sources-port-{}", std::process::id()));
        let dir = root.join("ports/x");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("build.sh"), "#!/bin/sh\n").unwrap();
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let recipe: Recipe = toml::from_str(text).unwrap();
        let checked = check(&ctx, &recipe, &dir);
        let bare: Recipe = toml::from_str(&text[..text.find("[[extra]]").unwrap()]).unwrap();
        let refused = check(&ctx, &bare, &dir);
        std::fs::remove_dir_all(&root).unwrap();
        checked.unwrap();
        let err = refused.unwrap_err().to_string();
        assert!(err.contains("a port needs a source"), "{err}");
    }

    /// A recipe with the downloads `tables` gives, after its source.
    fn with_downloads(tables: &str) -> Recipe {
        toml::from_str(&format!(
            "name = \"x\"\nversion = \"1\"\nsummary = \"x\"\nlicense = \"MIT\"\n\
             homepage = \"https://x\"\n{tables}"
        ))
        .unwrap()
    }

    #[test]
    fn a_download_is_a_name_a_url_a_checksum_and_a_place() {
        let sum = "0123456789abcdef".repeat(4);
        let table = |name: &str, url: &str, sha256: &str, path: &str| {
            format!(
                "[[download]]\nname = \"{name}\"\nversion = \"1.0\"\nlicense = \"MIT\"\n\
                 url = \"{url}\"\nsha256 = \"{sha256}\"\npath = \"{path}\"\n"
            )
        };
        let good = table("a", "https://x/a.whl", &sum, "static/a.whl");
        assert_eq!(downloads_problem(&with_downloads(&good)), None);
        for (bad, says) in [
            (table("a b", "https://x/a.whl", &sum, "a"), "not a name and a version"),
            (table("a", "http://x/a.whl", &sum, "a"), "not an https:// URL"),
            (table("a", "https://x/", &sum, "a"), "not an https:// URL"),
            (table("a", "https://x/a.whl", "abc", "a"), "not a SHA-256"),
            (table("a", "https://x/a.whl", &sum, "/etc/a"), "not a path inside the source"),
            (table("a", "https://x/a.whl", &sum, "../a"), "not a path inside the source"),
            (format!("{good}{good}"), "goes where another download does"),
        ] {
            let problem = downloads_problem(&with_downloads(&bad)).unwrap();
            assert!(problem.contains(says), "{problem}");
        }
    }

    /// A file in the downloads' folder named by its SHA-256 is the
    /// download, with no network: the URL here names no host.
    #[test]
    fn a_download_already_fetched_is_used_as_it_is() {
        let root = std::env::temp_dir().join(format!("ob-download-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let seed = root.join("seed");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&seed, "a wheel\n").unwrap();
        let sum = process::sha256(&ctx, &seed).unwrap();
        let recipe = with_downloads(&format!(
            "[[download]]\nname = \"a\"\nversion = \"1\"\nlicense = \"MIT\"\n\
             url = \"https://invalid.invalid/a.whl\"\nsha256 = \"{sum}\"\npath = \"a.whl\"\n"
        ));
        let held = fetched_download(&ctx, &sum);
        std::fs::create_dir_all(held.parent().unwrap()).unwrap();
        std::fs::rename(&seed, &held).unwrap();
        let found = fetch_download(&ctx, &recipe.downloads[0]);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.unwrap(), held);
    }

    /// On Dukovo each `config.guess` of a source answers as on Linux,
    /// wherever it lies and although it was for reading only; no other
    /// file changes.
    #[test]
    fn config_guess_has_an_answer_on_dukovo() {
        use std::os::unix::fs::PermissionsExt;
        let src = std::env::temp_dir().join(format!("ob-config-guess-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&src);
        let guesses = [src.join("config.guess"), src.join("build/aux/autosetup-config.guess")];
        std::fs::create_dir_all(src.join("build/aux")).unwrap();
        for guess in &guesses {
            std::fs::write(guess, "exit 1\n").unwrap();
            std::fs::set_permissions(guess, std::fs::Permissions::from_mode(0o444)).unwrap();
        }
        std::fs::write(src.join("build/aux/config.sub"), "theirs\n").unwrap();
        answer_config_guess(&src).unwrap();
        for guess in &guesses {
            let said = Command::new("sh").arg(guess).output().unwrap();
            assert!(said.status.success());
            assert_eq!(std::fs::metadata(guess).unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(said.stdout, b"x86_64-pc-linux-gnu\n");
        }
        assert_eq!(std::fs::read(src.join("build/aux/config.sub")).unwrap(), b"theirs\n");
        std::fs::remove_dir_all(&src).unwrap();
    }

    /// A context whose folders are in a new folder of the temporary one.
    fn download_ctx(name: &str) -> Ctx {
        let root = std::env::temp_dir().join(format!("ob-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    /// The SHA-256 of `bytes`, and a recipe with a download of that file.
    fn download_of(ctx: &Ctx, bytes: &[u8], path: &str) -> Recipe {
        let seed = ctx.root.join("seed");
        std::fs::write(&seed, bytes).unwrap();
        let sum = process::sha256(ctx, &seed).unwrap();
        with_downloads(&format!(
            "[[download]]\nname = \"a\"\nversion = \"1\"\nlicense = \"MIT\"\n\
             url = \"https://invalid.invalid/a.whl\"\nsha256 = \"{sum}\"\npath = \"{path}\"\n"
        ))
    }

    #[test]
    fn a_checksum_with_capitals_is_refused_for_archives_and_downloads() {
        let upper = "0123456789ABCDEF".repeat(4);
        let table = format!(
            "[[download]]\nname = \"a\"\nversion = \"1\"\nlicense = \"MIT\"\n\
             url = \"https://x/a.whl\"\nsha256 = \"{upper}\"\npath = \"a\"\n"
        );
        let problem = downloads_problem(&with_downloads(&table)).unwrap();
        assert!(problem.contains("lower-case"), "{problem}");
        assert!(is_hex(&upper.to_ascii_lowercase(), 64) && !is_hex(&upper, 64));

        let ctx = download_ctx("upper-archive");
        let dir = ctx.root.join("ports/x");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("build.sh"), "#!/bin/sh\n").unwrap();
        let archive = format!("[source]\nurl = \"https://x/x-1.tar.gz\"\nsha256 = \"{upper}\"\n");
        let err = check(&ctx, &with_downloads(&archive), &dir).unwrap_err().to_string();
        std::fs::remove_dir_all(&ctx.root).unwrap();
        assert!(err.contains("lower-case"), "{err}");
    }

    #[test]
    fn a_download_with_the_wrong_checksum_leaves_nothing_in_the_cache() {
        let ctx = download_ctx("download-wrong");
        let recipe = download_of(&ctx, b"the pinned file", "a.whl");
        let got = fetch_download_with(&ctx, &recipe.downloads[0], |partial| {
            std::fs::write(partial, b"another file").map_err(|e| Error::new(e.to_string()))
        });
        let held = fetched_download(&ctx, &recipe.downloads[0].sha256);
        let partial = held.with_file_name(format!("{}.partial", recipe.downloads[0].sha256));
        let (cached, left) = (held.exists(), partial.exists());
        std::fs::remove_dir_all(&ctx.root).unwrap();
        let err = got.unwrap_err().to_string();
        assert!(err.contains("not the") && err.contains("the recipe pins"), "{err}");
        assert!(!cached && !left);
    }

    #[test]
    fn a_cached_download_that_is_corrupt_is_fetched_again() {
        let ctx = download_ctx("download-corrupt");
        let recipe = download_of(&ctx, b"the pinned file", "a.whl");
        let held = fetched_download(&ctx, &recipe.downloads[0].sha256);
        std::fs::create_dir_all(held.parent().unwrap()).unwrap();
        std::fs::write(&held, b"cut short").unwrap();
        let mut fetched = 0;
        let got = fetch_download_with(&ctx, &recipe.downloads[0], |partial| {
            fetched += 1;
            std::fs::write(partial, b"the pinned file").map_err(|e| Error::new(e.to_string()))
        });
        let text = std::fs::read(&held).unwrap();
        std::fs::remove_dir_all(&ctx.root).unwrap();
        assert_eq!(got.unwrap(), held);
        assert_eq!((fetched, text.as_slice()), (1, b"the pinned file".as_slice()));
    }

    #[test]
    fn downloads_are_copied_into_nested_paths_and_never_through_a_link() {
        let ctx = download_ctx("download-copy");
        let recipe = download_of(&ctx, b"wheel bytes", "static/pyodide/a.whl");
        let held = fetched_download(&ctx, &recipe.downloads[0].sha256);
        std::fs::create_dir_all(held.parent().unwrap()).unwrap();
        std::fs::write(&held, b"wheel bytes").unwrap();

        let src = ctx.root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        copy_downloads(&ctx, &recipe, &src).unwrap();
        let copied = std::fs::read(src.join("static/pyodide/a.whl")).unwrap();
        assert_eq!(copied, b"wheel bytes");

        // A folder of the source that is a link to somewhere else.
        let src = ctx.root.join("linked");
        let outside = ctx.root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&src).unwrap();
        std::os::unix::fs::symlink(&outside, src.join("static")).unwrap();
        let err = copy_downloads(&ctx, &recipe, &src).unwrap_err().to_string();
        let escaped = outside.join("pyodide").exists();
        std::fs::remove_dir_all(&ctx.root).unwrap();
        assert!(err.contains("is a link in the source"), "{err}");
        assert!(!escaped);
    }

    #[test]
    fn archive_sources() {
        let text = r#"
            name = "grep"
            version = "3.12"
            summary = "GNU grep"
            license = "GPL-3.0-or-later"
            homepage = "https://www.gnu.org/software/grep/"
            [source]
            url = "https://ftp.gnu.org/gnu/grep/grep-3.12.tar.xz"
            sha256 = "2649b27c0e90e632eadcd757be06c6e9a4f48d941de51e7c0f83ff76408a07b9"
            mirrors = ["https://archive.ubuntu.com/ubuntu/pool/main/g/grep/grep_3.12.orig.tar.xz"]
        "#;
        let recipe: Recipe = toml::from_str(text).unwrap();
        assert_eq!(recipe.source.download(), "https://ftp.gnu.org/gnu/grep/grep-3.12.tar.xz");
        assert_eq!(recipe.source.release(), "grep-3.12.tar.xz");
        assert_eq!(recipe.source.mirrors.len(), 1);
        let git =
            Source { git: "https://x/y.git".into(), commit: "ab".into(), ..Source::default() };
        assert_eq!(git.download(), "git+https://x/y.git@ab");
        assert_eq!(git.release(), "ab");
    }

    /// A recipe for a bundle built from the repository's own `tree`.
    fn tree_recipe(tree: &str) -> Recipe {
        let text = format!(
            "name = \"x\"\nversion = \"1.0.0\"\nsummary = \"x\"\nlicense = \"MIT\"\n\
             homepage = \"https://x\"\n[source]\ntree = {tree}\n\
             [bundle]\nid = \"org.x.x\"\nname = \"X\"\ncommands = [\"x\"]\n"
        );
        toml::from_str(&text).unwrap()
    }

    #[test]
    fn a_port_of_the_programs_workspace_has_its_patched_crates_made_first() {
        let meander = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ports/meander/recipe.toml"),
        )
        .unwrap();
        assert!(builds_the_programs_workspace(&toml::from_str(&meander).unwrap()));
        let other = tree_recipe(r#"["userspace/programs/meander", "userspace/Cargo.toml"]"#);
        assert!(!builds_the_programs_workspace(&other));
        assert!(!builds_the_programs_workspace(&curl_recipe(CURL_UPSTREAM)));
    }

    #[test]
    fn a_tree_names_folders_and_files_of_the_repository_for_a_bundle() {
        let root = scratch("tree-check");
        std::fs::create_dir_all(root.join("programs/x/src")).unwrap();
        std::fs::write(root.join("programs/Cargo.lock"), "").unwrap();
        let good = tree_recipe(r#"["programs/x", "programs/Cargo.lock"]"#);
        assert_eq!(tree_problem(&root, &good), None);
        // No tree is no problem, whatever the port.
        assert_eq!(tree_problem(&root, &curl_recipe(CURL_UPSTREAM)), None);
        // The image's own programs are not ports.
        let mut image = tree_recipe(r#"["programs/x"]"#);
        image.bundle = None;
        assert!(tree_problem(&root, &image).unwrap().contains("only a bundle's port"));
        for path in ["programs/y", "/etc", "programs/../programs/x", "./programs/x", ""] {
            let problem = tree_problem(&root, &tree_recipe(&format!("[\"programs/x\", {path:?}]")))
                .unwrap_or_else(|| panic!("`{path}` was not refused"));
            assert!(problem.contains(&format!("`{path}`")), "{problem}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_change_under_a_tree_changes_its_hash() {
        let root = scratch("tree-hash");
        std::fs::create_dir_all(root.join("programs/x/src")).unwrap();
        std::fs::write(root.join("programs/x/src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("programs/Cargo.lock"), "one").unwrap();
        std::fs::write(root.join("programs/other"), "one").unwrap();
        let tree = ["programs/x".to_string(), "programs/Cargo.lock".to_string()];
        let hash = || {
            let mut hasher = DefaultHasher::new();
            hash_tree(&root, &tree, &mut hasher).unwrap();
            hasher.finish()
        };
        let first = hash();
        assert_eq!(hash(), first);
        // What the tree does not name does not count.
        std::fs::write(root.join("programs/other"), "two").unwrap();
        assert_eq!(hash(), first);
        std::fs::write(root.join("programs/Cargo.lock"), "two").unwrap();
        let second = hash();
        assert_ne!(second, first);
        std::fs::write(root.join("programs/x/src/main.rs"), "fn main() { }").unwrap();
        let third = hash();
        assert_ne!(third, second);
        std::fs::write(root.join("programs/x/src/more.rs"), "").unwrap();
        assert_ne!(hash(), third);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_crate_of_the_repository_outside_the_tree_is_found() {
        let root = scratch("tree-outside");
        let ctx = test_ctx(&root);
        for folder in ["programs/x", "programs/near", "kernel/abi", "out/toolchain/libc", "far"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let at = |folder: &str| root.join(folder).display().to_string();
        let crates = format!(
            "x v1.0.0 ({})|MIT\nnear v0.1.0 ({})|MIT\nradix-abi v0.1.0 ({})|MIT\n\
             libc v0.2.0 ({})|MIT\nserde v1.0.0|MIT OR Apache-2.0\nnear v0.1.0 ({})|MIT (*)\n\
             elsewhere v1.0.0 (/nowhere/of/this/repository)|MIT\n",
            at("programs/x"),
            at("programs/near"),
            at("kernel/abi"),
            at("out/toolchain/libc"),
            at("programs/near"),
        );
        let tree = |paths: &[&str]| paths.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(
            outside_tree(&ctx, &tree(&["programs/x"]), &crates),
            ["kernel/abi", "programs/near"]
        );
        assert!(outside_tree(&ctx, &tree(&["programs", "kernel/abi"]), &crates).is_empty());
        // A folder whose name only starts like the tree's is not in it.
        assert_eq!(
            outside_tree(&ctx, &tree(&["programs/x", "kernel"]), &crates),
            ["programs/near"]
        );
        // A crate ob patched comes with the folder of its patches.
        let set = &crate::patched::PROGRAMS;
        let patched = format!("{}/usvg-0.50.0", set.dir);
        std::fs::create_dir_all(root.join(&patched)).unwrap();
        let crates = format!("usvg v0.50.0 ({})|MIT\n", at(&patched));
        assert_eq!(outside_tree(&ctx, &tree(&["programs"]), &crates), [set.patches]);
        assert!(outside_tree(&ctx, &tree(&[set.patches]), &crates).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The folder of the project that `recipe` packs.
    fn project(recipe: &Recipe) -> Option<&str> {
        recipe.bundle.as_ref()?.app.as_deref()
    }

    /// Each bundle built from this repository's tree (ADR 0860) and its
    /// program say one version: the bundle's is the recipe's, and the
    /// program's `--version` its crate's.
    #[test]
    fn each_bundle_from_the_tree_and_its_crate_have_one_version() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |file: &Path| std::fs::read_to_string(file).unwrap();
        let mut checked = Vec::new();
        for port in std::fs::read_dir(root.join("ports")).unwrap() {
            let recipe_file = port.unwrap().path().join("recipe.toml");
            if !recipe_file.exists() {
                continue;
            }
            let recipe: Recipe = toml::from_str(&read(&recipe_file)).unwrap();
            let Some(program) = project(&recipe) else { continue };
            let manifest: toml::Table =
                toml::from_str(&read(&root.join(program).join("Cargo.toml"))).unwrap();
            let version = manifest["package"]["version"].as_str();
            assert_eq!(version, Some(recipe.version.as_str()), "the versions of {}", recipe.name);
            checked.push(recipe.name);
        }
        checked.sort();
        assert!(checked.contains(&"meander".to_owned()), "only {checked:?} were checked");
    }

    /// Adds to `found` the folder of each crate of this repository that the
    /// crate in `folder` links, and of those that they link, by the `path`s
    /// of their `Cargo.toml` files. What only a feature brings is left out:
    /// `outside_tree` sees it once the port is built.
    fn linked(folder: &Path, found: &mut BTreeSet<PathBuf>) {
        let text = std::fs::read_to_string(folder.join("Cargo.toml")).unwrap();
        let manifest: toml::Table = toml::from_str(&text).unwrap();
        let targets = manifest.get("target").and_then(toml::Value::as_table);
        let targets = targets.into_iter().flat_map(toml::Table::values);
        let tables = targets.filter_map(|target| target.get("dependencies"));
        for table in tables.chain(manifest.get("dependencies")) {
            for dependency in table.as_table().unwrap().values() {
                let path = dependency.get("path").and_then(toml::Value::as_str);
                let optional = dependency.get("optional").and_then(toml::Value::as_bool);
                let (Some(path), None | Some(false)) = (path, optional) else { continue };
                let linked_folder = folder.join(path).canonicalize().unwrap();
                if found.insert(linked_folder.clone()) {
                    linked(&linked_folder, found);
                }
            }
        }
    }

    #[test]
    fn a_recipe_names_each_crate_of_the_tree_that_its_program_links() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let mut checked = 0;
        for port in std::fs::read_dir(root.join("ports")).unwrap() {
            let Ok(text) = std::fs::read_to_string(port.unwrap().path().join("recipe.toml")) else {
                continue;
            };
            let recipe: Recipe = toml::from_str(&text).unwrap();
            if project(&recipe).is_none() {
                continue;
            }
            // A project names DukUI by its version, and the tree's is what
            // it is built with here.
            let mut crates = BTreeSet::new();
            linked(&root.join("userspace/programs/dukui/dukui"), &mut crates);
            let unnamed: Vec<_> = crates
                .iter()
                .map(|folder| folder.strip_prefix(&root).unwrap())
                .filter(|folder| !recipe.source.tree.iter().any(|named| folder.starts_with(named)))
                .collect();
            assert!(unnamed.is_empty(), "the tree of {} does not name {unnamed:?}", recipe.name);
            checked += 1;
        }
        assert!(checked >= 5, "only {checked} were checked");
    }

    /// A recipe for curl 8.23.0, pinned by a release archive, with `rest`
    /// after its `[source]` table.
    fn curl_recipe(rest: &str) -> Recipe {
        let text = format!(
            "name = \"curl\"\nversion = \"8.23.0\"\nsummary = \"curl\"\nlicense = \"curl\"\n\
             homepage = \"https://curl.se\"\n[source]\nurl = \"https://example.org/curl.tar.xz\"\n\
             sha256 = \"{}\"\n{rest}\n",
            "ab".repeat(32)
        );
        toml::from_str(&text).unwrap()
    }

    const CURL_UPSTREAM: &str = "[upstream]\ngit = \"https://github.com/curl/curl.git\"\n\
                                 tag = \"curl-8_23_0\"";

    #[test]
    fn an_archive_port_names_its_upstream_by_git_and_tag_or_says_there_is_none() {
        let recipe = curl_recipe(CURL_UPSTREAM);
        assert_eq!(upstream_problem(&recipe), None);
        let upstream = recipe.upstream.unwrap();
        assert_eq!(upstream.tagged(), Some(("https://github.com/curl/curl.git", "curl-8_23_0")));
        assert_eq!(upstream.none, None);

        let none = curl_recipe("[upstream]\nnone = \"curl keeps no repository\"");
        assert_eq!(upstream_problem(&none), None);
        let upstream = none.upstream.unwrap();
        assert_eq!(upstream.tagged(), None);
        assert_eq!(upstream.none.as_deref(), Some("curl keeps no repository"));
        // A key the table does not have is a mistake, not ignored.
        let unknown = "name = \"x\"\nversion = \"1\"\nsummary = \"x\"\nlicense = \"MIT\"\n\
                       homepage = \"https://x\"\n[upstream]\nrepo = \"https://x\"\n";
        assert!(toml::from_str::<Recipe>(unknown).is_err());
    }

    #[test]
    fn the_check_refuses_each_wrong_shape_of_upstream() {
        let wrong = [
            // An archive with no [upstream] at all, and with an empty one.
            ("", "needs [upstream]"),
            ("[upstream]", "needs git and tag"),
            // Half of git and tag.
            ("[upstream]\ngit = \"https://github.com/curl/curl.git\"", "needs git and tag"),
            ("[upstream]\ntag = \"curl-8_23_0\"", "needs git and tag"),
            // A repository that is not an https:// URL.
            (
                "[upstream]\ngit = \"git://github.com/curl/curl.git\"\ntag = \"curl-8_23_0\"",
                "not an https:// URL",
            ),
            (
                "[upstream]\ngit = \"git@github.com:curl/curl.git\"\ntag = \"curl-8_23_0\"",
                "not an https:// URL",
            ),
            ("[upstream]\ngit = \"https://\"\ntag = \"curl-8_23_0\"", "not an https:// URL"),
            (
                "[upstream]\ngit = \"https://x.org/a b.git\"\ntag = \"curl-8_23_0\"",
                "not an https:// URL",
            ),
            // A tag that `git ls-remote` would read as a pattern or an option.
            ("[upstream]\ngit = \"https://x.org/c.git\"\ntag = \"curl-8_23_*\"", "not a tag name"),
            ("[upstream]\ngit = \"https://x.org/c.git\"\ntag = \"curl 8.23.0\"", "not a tag name"),
            ("[upstream]\ngit = \"https://x.org/c.git\"\ntag = \"-8.23.0\"", "not a tag name"),
            // The tag of another release than the archive's.
            (
                "[upstream]\ngit = \"https://x.org/c.git\"\ntag = \"curl-8_22_0\"",
                "not the release of version 8.23.0",
            ),
            // None with a repository, and none with no reason.
            ("[upstream]\nnone = \"no repository\"\ngit = \"https://x.org/c.git\"", "not both"),
            ("[upstream]\nnone = \"no repository\"\ntag = \"curl-8_23_0\"", "not both"),
            ("[upstream]\nnone = \"\"", "needs a reason of one line"),
            ("[upstream]\nnone = \"  \"", "needs a reason of one line"),
            ("[upstream]\nnone = \"one line\\nand another\"", "needs a reason of one line"),
        ];
        for (rest, expected) in wrong {
            let problem = upstream_problem(&curl_recipe(rest))
                .unwrap_or_else(|| panic!("`{rest}` was not refused"));
            assert!(problem.contains(expected), "`{rest}` gave `{problem}`, not `{expected}`");
        }
    }

    #[test]
    fn a_series_is_numbers_that_hold_the_version() {
        let with = |series: &str| {
            let mut recipe = curl_recipe(CURL_UPSTREAM);
            recipe.series = Some(series.to_string());
            recipe
        };
        assert_eq!(series_problem(&curl_recipe(CURL_UPSTREAM)), None);
        assert_eq!(series_problem(&with("8")), None);
        assert_eq!(series_problem(&with("8.23")), None);
        assert_eq!(series_problem(&with("8.23.0")), None);
        for (series, expected) in [
            ("8.22", "does not hold the version"),
            ("8.2", "does not hold the version"),
            ("9", "does not hold the version"),
            ("8.x", "not numbers"),
            ("8..23", "not numbers"),
            ("", "not numbers"),
            ("v8", "not numbers"),
        ] {
            let problem = series_problem(&with(series))
                .unwrap_or_else(|| panic!("`{series}` was not refused"));
            assert!(problem.contains(expected), "`{series}` gave `{problem}`, not `{expected}`");
        }
    }

    #[test]
    fn a_port_that_takes_only_data_says_why_and_has_a_source_and_no_crates() {
        let with = |data_only: &str, rest: &str| -> Recipe {
            toml::from_str(&format!(
                "name = \"locales\"\nversion = \"2.42\"\nsummary = \"s\"\nlicense = \"MIT\"\n\
                 homepage = \"https://example.org\"\ndata_only = \"{data_only}\"\n{rest}\n"
            ))
            .unwrap()
        };
        let git = "[source]\ngit = \"https://example.org/glibc.git\"\n\
                   commit = \"0123456789012345678901234567890123456789\"";
        assert_eq!(data_only_problem(&with("only the locale sources", git)), None);
        assert_eq!(data_only_problem(&curl_recipe(CURL_UPSTREAM)), None);
        for (data_only, rest, expected) in [
            ("", git, "a reason of one line"),
            (" ", git, "a reason of one line"),
            ("two\\nlines", git, "a reason of one line"),
            ("tables", "", "goes with a source"),
            (
                "tables",
                &format!(
                    "{git}\n[[crate]]\nname = \"x\"\nversion = \"1\"\nsha256 = \"ab\"\nlicense = \"MIT\""
                ),
                "builds no crates",
            ),
        ] {
            let problem = data_only_problem(&with(data_only, rest))
                .unwrap_or_else(|| panic!("`{data_only}` with `{rest}` was not refused"));
            assert!(problem.contains(expected), "`{problem}`, not `{expected}`");
        }
    }

    #[test]
    fn only_a_port_pinned_by_an_archive_has_an_upstream() {
        let git = r#"
            name = "lua"
            version = "5.4.7"
            summary = "Lua"
            license = "MIT"
            homepage = "https://www.lua.org"
            [source]
            git = "https://github.com/lua/lua.git"
            commit = "0123456789012345678901234567890123456789"
            tag = "v5.4.7"
        "#;
        assert_eq!(upstream_problem(&toml::from_str(git).unwrap()), None);
        for table in [CURL_UPSTREAM, "[upstream]\nnone = \"no repository\""] {
            let with = format!("{git}\n{table}\n");
            let problem = upstream_problem(&toml::from_str(&with).unwrap()).unwrap();
            assert!(problem.contains("goes with a release archive"), "{problem}");
        }
        // A port of rust-src, of crates or of extra sources has none either.
        let crates = "name = \"c\"\nversion = \"1\"\nsummary = \"c\"\nlicense = \"MIT\"\n\
                      homepage = \"https://c\"\n";
        assert_eq!(upstream_problem(&toml::from_str(crates).unwrap()), None);
        let with = format!("{crates}\n{CURL_UPSTREAM}\n");
        assert!(upstream_problem(&toml::from_str(&with).unwrap()).is_some());
    }

    #[test]
    fn a_tag_names_the_version_it_is_the_release_of() {
        for (tag, version) in [
            ("curl-8_23_0", "8.23.0"),
            ("FILE5_47", "5.47"),
            ("v2.55.0", "2.55.0"),
            ("26.02", "26.02"),
            ("3.7c", "3.7c"),
            ("release-2.1.13-stable", "2.1.13"),
            ("v668", "668"),
            ("openssl-3.5.4", "3.5.4"),
        ] {
            assert!(tag_names_version(tag, version), "{tag} is {version}");
        }
        for (tag, version) in [
            // The next release, a longer number and a release candidate.
            ("curl-8_22_0", "8.23.0"),
            ("v2.80", "2.8"),
            ("v2.55.01", "2.55.0"),
            ("3.7b", "3.7c"),
            ("3.7", "3.7c"),
            ("v5.8", "5.8.4"),
            // No digits or letters in the version gives nothing to name.
            ("v1", ""),
            ("v1", "..."),
        ] {
            assert!(!tag_names_version(tag, version), "{tag} is not {version}");
        }
    }

    /// The recipes of the repository itself pass the check, and every port
    /// pinned by an archive says where its project's repository is, or why
    /// it has none.
    #[test]
    fn every_port_of_the_repository_has_the_upstream_it_needs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: crate::config::Config::default(),
            verbose: false,
        };
        let recipes = recipes(&ctx).unwrap();
        let archives: Vec<&Recipe> =
            recipes.iter().map(|(recipe, _)| recipe).filter(|r| !r.source.url.is_empty()).collect();
        assert!(archives.len() >= 26, "{} ports are pinned by an archive", archives.len());
        for recipe in &archives {
            assert!(recipe.upstream.is_some(), "{} has no [upstream]", recipe.name);
        }
        let named = archives.iter().filter_map(|r| r.upstream.as_ref()?.tagged()).count();
        assert!(named > archives.len() / 2, "only {named} of {} name a repository", archives.len());
    }

    #[test]
    fn a_tree_that_lost_files_is_not_listed_as_whole() {
        let dir = std::env::temp_dir().join(format!("ob-listing-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("CPP/Windows")).unwrap();
        std::fs::write(dir.join("CPP/Windows/System.cpp"), "int x;\n").unwrap();
        std::fs::write(dir.join("README"), "").unwrap();
        std::os::unix::fs::symlink("README", dir.join("readme")).unwrap();
        let whole = listing(&dir).unwrap();
        assert_eq!(whole, "7 CPP/Windows/System.cpp\n0 README\n6 readme\n");
        std::fs::write(dir.join("CPP/Windows/System.cpp"), "int\n").unwrap();
        assert_ne!(listing(&dir).unwrap(), whole);
        std::fs::write(dir.join("CPP/Windows/System.cpp"), "int y;\n").unwrap();
        assert_eq!(listing(&dir).unwrap(), whole);
        std::fs::remove_dir_all(dir.join("CPP")).unwrap();
        let cut = listing(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(cut.unwrap(), "0 README\n6 readme\n");
    }

    /// A recipe for Go 1.27.4 with `bootstrap` for its `[bootstrap]` table.
    fn go_recipe(bootstrap: &str) -> Recipe {
        let text = format!(
            "name = \"go\"\nversion = \"1.27.4\"\nsummary = \"Go\"\nlicense = \"BSD-3-Clause\"\n\
             homepage = \"https://go.dev\"\ntoolchain = true\n[source]\n\
             git = \"https://github.com/golang/go.git\"\n\
             commit = \"7b2881024c95a11ddb86663a616340aa3a88b67f\"\n[bootstrap]\n{bootstrap}\n"
        );
        toml::from_str(&text).unwrap()
    }

    const GO_BOOTSTRAP: &str = "minimum = \"1.24.6\"\n\
        url = \"https://proxy.golang.org/golang.org/toolchain/@v/v0.0.1-go1.27.4.linux-amd64.zip\"\n\
        sha256 = \"7ecd542f86ccbbb5017de33ac529872bc48c71f4edb658d63a18d2206f482b9b\"\n\
        size = 75846323\n\
        root = \"golang.org/toolchain@v0.0.1-go1.27.4.linux-amd64\"";

    #[test]
    fn a_bootstrap_is_a_pinned_download_and_the_oldest_release_that_will_do() {
        let recipe = go_recipe(GO_BOOTSTRAP);
        assert_eq!(bootstrap_problem(&recipe), None);
        let bootstrap = recipe.bootstrap.unwrap();
        assert_eq!(bootstrap.minimum, "1.24.6");
        assert_eq!(bootstrap.size, 75_846_323);
        // A recipe without one has none; a key the table does not have is
        // a mistake.
        assert!(bootstrap_problem(&curl_recipe(CURL_UPSTREAM)).is_none());
        assert!(
            toml::from_str::<Recipe>(&format!(
                "name = \"x\"\nversion = \"1\"\nsummary = \"x\"\nlicense = \"MIT\"\n\
             homepage = \"https://x\"\n[bootstrap]\n{GO_BOOTSTRAP}\nmirror = \"https://y\"\n"
            ))
            .is_err()
        );
    }

    #[test]
    fn the_check_refuses_each_wrong_shape_of_bootstrap() {
        let sha = "7ecd542f86ccbbb5017de33ac529872bc48c71f4edb658d63a18d2206f482b9b";
        for (from, to, expected) in [
            ("minimum = \"1.24.6\"", "minimum = \"1.24.x\"", "not numbers set apart by dots"),
            ("minimum = \"1.24.6\"", "minimum = \"go1.24.6\"", "not numbers set apart by dots"),
            ("minimum = \"1.24.6\"", "minimum = \"\"", "not numbers set apart by dots"),
            ("minimum = \"1.24.6\"", "minimum = \"1..6\"", "not numbers set apart by dots"),
            ("https://proxy", "http://proxy", "not an https:// URL of a .zip file"),
            (".zip\"", ".tar.gz\"", "not an https:// URL of a .zip file"),
            (sha, &sha[..63], "not a SHA-256"),
            (sha, &sha.replace('7', "g"), "not a SHA-256"),
            ("size = 75846323", "size = 0", "not 0"),
            ("root = \"golang.org", "root = \"/golang.org", "not a path inside the zip"),
            ("root = \"golang.org", "root = \"../golang.org", "not a path inside the zip"),
            ("amd64\"\n", "amd64/\"\n", "not a path inside the zip"),
        ] {
            let text = format!("{GO_BOOTSTRAP}\n");
            assert!(text.contains(from), "{from}");
            let problem = bootstrap_problem(&go_recipe(&text.replacen(from, to, 1)))
                .unwrap_or_else(|| panic!("`{to}` was not refused"));
            assert!(problem.contains(expected), "`{to}` gave `{problem}`, not `{expected}`");
        }
    }

    #[test]
    fn a_go_release_is_compared_with_the_oldest_that_will_do() {
        for (version, minimum, at_least) in [
            ("go1.24.6", "1.24.6", true),
            ("go1.24.7", "1.24.6", true),
            ("go1.27.4", "1.24.6", true),
            ("go1.25", "1.24.6", true),
            ("go1.30.0", "1.24.6", true),
            ("go2.0", "1.24.6", true),
            ("go1.24.5", "1.24.6", false),
            ("go1.24", "1.24.6", false),
            ("go1.22.12", "1.24.6", false),
            ("go1.9.9", "1.24.6", false),
            // go1.25 is go1.25.0.
            ("go1.25", "1.25.0", true),
            ("go1.25.0", "1.25", true),
            // A candidate comes before its release, and after the last
            // release of the series before it.
            ("go1.25rc1", "1.25", false),
            ("go1.25rc1", "1.24.6", true),
            ("go1.25beta2", "1.25.0", false),
            // What a VERSION file's first line may carry after the release.
            ("go1.24.7 X:nocoverageredesign", "1.24.6", true),
            ("go1.24.6 X:nocoverageredesign", "1.24.6", true),
        ] {
            assert_eq!(
                go_release_at_least(version, minimum),
                Some(at_least),
                "{version} against {minimum}"
            );
        }
        for version in ["", "devel go1.27-abc123", "1.24.7", "go", "gox", "go.1", "go1..2", "go-1"]
        {
            assert_eq!(go_release_at_least(version, "1.24.6"), None, "`{version}`");
        }
    }

    /// A folder under the temporary folder, empty.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ob-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A source's named directories are copied whole and its named
    /// files alone, with the commit's time, and nothing beside them; a
    /// source that names none is copied whole.
    #[test]
    fn an_export_of_named_paths_holds_them_alone_at_the_commits_time() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("export-paths");
        let repo = dir.join("repo");
        for (file, text) in [("fonts/ttf/a.ttf", "a"), ("fonts/otf/b.otf", "b"), ("OFL.txt", "c")] {
            std::fs::create_dir_all(repo.join(file).parent().unwrap()).unwrap();
            std::fs::write(repo.join(file), text).unwrap();
        }
        let git = |args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.arg("-C").arg(&repo).args(["-c", "user.name=ob", "-c", "user.email=ob@localhost"]);
            cmd.args(args).env("GIT_COMMITTER_DATE", "1700000000 +0000");
            assert!(cmd.output().unwrap().status.success(), "git {args:?}");
        };
        git(&["init", "--quiet"]);
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "fonts"]);
        let ctx = Ctx {
            out: dir.join("out"),
            target: dir.join("target"),
            root: dir.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let some = dir.join("some");
        export(&ctx, &repo, &some, &["fonts/ttf".to_string()]).unwrap();
        let font = some.join("fonts/ttf/a.ttf");
        assert_eq!(std::fs::read_to_string(&font).unwrap(), "a");
        assert_eq!(std::fs::metadata(&font).unwrap().mtime(), 1_700_000_000);
        assert!(!some.join("fonts/otf").exists() && !some.join("OFL.txt").exists());
        // A path may name a file, at the top or in a folder: it alone
        // is copied, with the commit's time.
        let files = dir.join("files");
        export(&ctx, &repo, &files, &["OFL.txt".to_string(), "fonts/otf/b.otf".to_string()])
            .unwrap();
        for (file, text) in [("OFL.txt", "c"), ("fonts/otf/b.otf", "b")] {
            assert_eq!(std::fs::read_to_string(files.join(file)).unwrap(), text, "{file}");
            assert_eq!(std::fs::metadata(files.join(file)).unwrap().mtime(), 1_700_000_000);
        }
        assert!(!files.join("fonts/ttf").exists());
        let none = export(&ctx, &repo, &dir.join("none"), &["fonts/woff".to_string()]);
        assert!(none.unwrap_err().to_string().contains("has no fonts/woff"));
        let all = dir.join("all");
        export(&ctx, &repo, &all, &[]).unwrap();
        for file in ["fonts/ttf/a.ttf", "fonts/otf/b.otf", "OFL.txt"] {
            assert_eq!(std::fs::metadata(all.join(file)).unwrap().mtime(), 1_700_000_000, "{file}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_hosts_go_is_taken_when_it_is_a_release_that_will_do() {
        let recipe = go_recipe(GO_BOOTSTRAP);
        let bootstrap = recipe.bootstrap.as_ref().unwrap();
        let host = scratch("host-go");
        let refused = |dir: &Path| host_go(&recipe, bootstrap, dir).unwrap_err().to_string();
        // Nothing there; a tree with no VERSION.
        assert!(refused(&host).contains("whose VERSION file cannot be read"));
        std::fs::create_dir_all(host.join("bin")).unwrap();
        std::fs::write(host.join("bin/go"), "").unwrap();
        assert!(refused(&host).contains("whose VERSION file cannot be read"));
        // Too old, not a release, and a release that will do.
        std::fs::write(host.join("VERSION"), "go1.22.1\ntime 2024-03-05T00:00:00Z\n").unwrap();
        let old = refused(&host);
        assert!(old.contains("is go1.22.1, and go 1.27.4 builds with Go 1.24.6 or later"), "{old}");
        std::fs::write(host.join("VERSION"), "devel go1.27-abc\n").unwrap();
        assert!(refused(&host).contains("is no release of Go"));
        std::fs::write(host.join("VERSION"), "go1.24.7\ntime 2025-08-27T15:49:40Z\n").unwrap();
        host_go(&recipe, bootstrap, &host).unwrap();
        // A release with no go command in it.
        std::fs::remove_file(host.join("bin/go")).unwrap();
        assert!(refused(&host).contains("has no bin/go"));
        std::fs::remove_dir_all(&host).unwrap();
    }

    /// A zip as Go's toolchain module has, small: `root` holds a tree with
    /// a VERSION file, programs in `bin` and `pkg/tool/linux_amd64`, and a
    /// source file; its modes are those of a file made here, not
    /// executable. Returns its path, and a [`Bootstrap`] that pins it.
    fn fake_toolchain_zip(dir: &Path, root: &str) -> (PathBuf, Bootstrap) {
        let tree = dir.join("tree").join(root);
        for (file, text) in [
            ("VERSION", "go1.99.0\n"),
            ("bin/go", "#!/bin/sh\n"),
            ("bin/gofmt", "#!/bin/sh\n"),
            ("pkg/tool/linux_amd64/compile", "compile"),
            ("pkg/tool/linux_amd64/link", "link"),
            ("src/fmt/print.go", "package fmt\n"),
        ] {
            std::fs::create_dir_all(tree.join(file).parent().unwrap()).unwrap();
            std::fs::write(tree.join(file), text).unwrap();
        }
        let zip = dir.join("toolchain.zip");
        let top = root.split('/').next().unwrap();
        let made = Command::new("python3")
            .args(["-I", "-m", "zipfile", "-c"])
            .arg(&zip)
            .arg(top)
            .current_dir(dir.join("tree"))
            .status()
            .unwrap();
        assert!(made.success());
        let ctx = test_ctx(dir);
        let bootstrap = Bootstrap {
            minimum: "1.24.6".into(),
            url: "https://example.org/toolchain.zip".into(),
            sha256: process::sha256(&ctx, &zip).unwrap(),
            size: std::fs::metadata(&zip).unwrap().len(),
            root: root.into(),
        };
        (zip, bootstrap)
    }

    /// A toolchain of nothing but its folder, for the scripts it writes.
    fn bare_toolchain(root: &Path) -> Toolchain {
        Toolchain::bare(root.join("out/toolchain"))
    }

    /// Go for Radix in `root`, over a Go that prints how it was run, with
    /// three patched modules: x/sys for every version, two of go-isatty.
    fn go_for_radix(root: &Path) -> Toolchain {
        let toolchain = bare_toolchain(root);
        let bin = toolchain.dir.join("go/bin");
        std::fs::create_dir_all(&bin).unwrap();
        crate::process::write_test_program(
            &bin.join("go"),
            "#!/bin/sh\necho \"GOFLAGS=$GOFLAGS\"\necho \"GOOS=$GOOS GOPROXY=$GOPROXY \
             GOSUMDB=$GOSUMDB GOTOOLCHAIN=$GOTOOLCHAIN\"\necho \"CGO_ENABLED=$CGO_ENABLED \
             CC=${CC:-} CXX=${CXX:-}\"\necho \"args=$*\"\n",
        );
        std::fs::create_dir_all(toolchain.go_modules()).unwrap();
        std::fs::write(
            toolchain.go_modules().join("list"),
            "golang.org/x/sys v0.50.0 golang.org_x_sys@v0.50.0 all 1.22\n\
             github.com/mattn/go-isatty v0.0.20 github.com_mattn_go-isatty@v0.0.20 one 1.15\n\
             github.com/mattn/go-isatty v0.0.24 github.com_mattn_go-isatty@v0.0.24 one 1.15\n",
        )
        .unwrap();
        std::fs::create_dir_all(toolchain.bin()).unwrap();
        write_script(&toolchain.go(), &toolchain.go_script(&test_ctx(root)).unwrap()).unwrap();
        toolchain
    }

    #[test]
    fn cargo_for_one_app_gives_only_the_patched_crates_it_names() {
        let root = scratch("radix-cargo-of");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("rust-toolchain.toml"), "channel = \"nightly\"\n").unwrap();
        std::fs::write(root.join("Cargo.lock"), "name = \"getrandom\"\nname = \"libc\"\n").unwrap();
        crate::process::write_test_program(&root.join("bin/cargo"), "#!/bin/sh\necho \"$*\"\n");
        let toolchain = bare_toolchain(&root);
        std::fs::create_dir_all(toolchain.crate_patches()).unwrap();
        for crate_ in ["getrandom-0.3.4", "getrandom-0.4.3", "libc-0.2.191"] {
            let patch = toolchain.crate_patches().join(format!("{crate_}.toml"));
            std::fs::write(patch, "").unwrap();
        }
        let script = root.join("cargo");
        let only = ["getrandom-0.4.3".to_string(), "libc-0.2.191".to_string()];
        toolchain.write_cargo_of(&test_ctx(&root), &only, &script).unwrap();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![root.join("bin")];
        paths.extend(std::env::split_paths(&path));
        let out = Command::new("sh")
            .arg(&script)
            .arg("build")
            .current_dir(&root)
            .env("PATH", std::env::join_paths(paths).unwrap())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            said.contains("getrandom-0.4.3.toml") && said.contains("libc-0.2.191.toml"),
            "{said}"
        );
        assert!(!said.contains("getrandom-0.3.4"), "{said}");
        // The toolchain's own wrapper names every version of a locked name,
        // and a filter is all that sets the two apart.
        let ctx = test_ctx(&root);
        let whole = toolchain.cargo_script(&ctx).unwrap();
        let filtered = toolchain
            .cargo_script_of(&ctx, Some(&only), &ctx.root.join(crate::userspace::STD_TARGET_FOLDER))
            .unwrap();
        assert!(!whole.contains("*) continue"), "{whole}");
        // Rustc knows a C compiler by its name, and by this one alone of
        // the two the wrapper has.
        assert!(whole.contains("_RADIX_LINKER='") && whole.contains("/x86_64-radix-clang'\n"));
        assert_eq!(filtered.lines().count(), whole.lines().count() + 4);
    }

    /// A program's module in `root`/app with `go_mod` and `go_sum`, and a
    /// folder in it to run from.
    fn go_program(root: &Path, go_mod: &str, go_sum: &str) -> PathBuf {
        let app = root.join("app");
        std::fs::create_dir_all(app.join("cmd/app")).unwrap();
        std::fs::write(app.join("go.mod"), go_mod).unwrap();
        std::fs::write(app.join("go.sum"), go_sum).unwrap();
        app
    }

    const APP_GO_SUM: &str = "github.com/mattn/go-isatty v0.0.20 h1:one=\n\
        github.com/mattn/go-isatty v0.0.20/go.mod h1:two=\n\
        golang.org/x/sys v0.30.0/go.mod h1:three=\n";

    #[test]
    fn go_for_radix_gives_a_program_the_patched_modules_its_go_sum_names() {
        let root = scratch("radix-go");
        let toolchain = go_for_radix(&root);
        let go_mod = "module example.com/app\n\ngo 1.19\n\nrequire (\n\
                      \tgithub.com/mattn/go-isatty v0.0.20\n\tgolang.org/x/sys v0.30.0\n)\n";
        let app = go_program(&root, go_mod, APP_GO_SUM);
        let out = Command::new("sh")
            .arg(toolchain.go())
            .args(["build", "./cmd/app"])
            .current_dir(app.join("cmd/app"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // x/sys at any version, go-isatty at the one go.sum names; the
        // patched modules need Go 1.22, so the line is raised and the
        // program keeps Go 1.19's run-time defaults.
        assert_eq!(
            std::fs::read_to_string(app.join(".radix-go.mod")).unwrap(),
            "module example.com/app\n\ngo 1.22\n\nrequire (\n\
             \tgithub.com/mattn/go-isatty v0.0.20\n\tgolang.org/x/sys v0.30.0\n)\n\
             godebug default=go1.19\n\
             replace golang.org/x/sys => ./.radix-go/golang.org_x_sys@v0.50.0\n\
             replace github.com/mattn/go-isatty v0.0.20 => \
             ./.radix-go/github.com_mattn_go-isatty@v0.0.20\n"
        );
        assert_eq!(std::fs::read_to_string(app.join(".radix-go.sum")).unwrap(), APP_GO_SUM);
        assert_eq!(std::fs::read_link(app.join(".radix-go")).unwrap(), toolchain.go_modules());
        let printed = String::from_utf8_lossy(&out.stdout);
        let modfile = app.join(".radix-go.mod");
        assert!(
            printed.contains(&format!(
                "GOFLAGS=-mod=readonly -modfile={} -trimpath -buildvcs=false -modcacherw\n",
                modfile.display()
            )),
            "{printed}"
        );
        assert!(
            printed.contains(
                "GOOS=radix GOPROXY=https://proxy.golang.org GOSUMDB=off GOTOOLCHAIN=local\n"
            ),
            "{printed}"
        );
        assert!(printed.contains("args=build ./cmd/app\n"), "{printed}");
        // For the build machine, with the same modules.
        let out = Command::new("sh")
            .arg(toolchain.go())
            .args(["--host", "run", "./gen"])
            .current_dir(&app)
            .env("GOOS", "plan9")
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&out.stdout);
        assert!(printed.contains("GOOS= GOPROXY=https://proxy.golang.org"), "{printed}");
        assert!(printed.contains(&format!("-modfile={}", modfile.display())), "{printed}");
        assert!(printed.contains("args=run ./gen\n"), "{printed}");
        // go.mod itself is as it was.
        assert_eq!(std::fs::read_to_string(app.join("go.mod")).unwrap(), go_mod);
    }

    #[test]
    fn go_for_radix_builds_c_code_with_the_dynamic_compilers_only_when_asked() {
        let root = scratch("radix-go-cgo");
        let toolchain = go_for_radix(&root);
        let app = go_program(&root, "module example.com/app\n\ngo 1.26.0\n", "");
        let run = |args: &[&str]| {
            Command::new("sh").arg(toolchain.go()).args(args).current_dir(&app).output().unwrap()
        };
        let bin = toolchain.bin();
        let out = run(&["--cgo", "build", "."]);
        let printed = String::from_utf8_lossy(&out.stdout);
        assert!(
            printed.contains(&format!(
                "CGO_ENABLED=1 CC='{}/x86_64-radix-cc' -dynamic CXX='{}/x86_64-radix-c++' \
                 -dynamic\n",
                bin.display(),
                bin.display()
            )),
            "{printed}"
        );
        assert!(printed.contains("GOOS=radix "), "{printed}");
        assert!(printed.contains("args=build .\n"), "{printed}");
        let printed = String::from_utf8_lossy(&run(&["build", "."]).stdout).into_owned();
        assert!(printed.contains("CGO_ENABLED=0 "), "{printed}");
        let out = run(&["--host", "--cgo", "build", "."]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("--cgo builds C code for Radix"));
    }

    #[test]
    fn go_for_radix_keeps_a_go_line_newer_than_the_patched_modules_need() {
        let root = scratch("radix-go-newer");
        let toolchain = go_for_radix(&root);
        let go_mod = "module example.com/app\n\ngo 1.26.0\n";
        let app = go_program(&root, go_mod, "golang.org/x/sys v0.48.0 h1:four=\n");
        let out = Command::new("sh").arg(toolchain.go()).arg("version").current_dir(&app).output();
        assert!(out.unwrap().status.success());
        assert_eq!(
            std::fs::read_to_string(app.join(".radix-go.mod")).unwrap(),
            "module example.com/app\n\ngo 1.26.0\n\
             replace golang.org/x/sys => ./.radix-go/golang.org_x_sys@v0.50.0\n"
        );
    }

    #[test]
    fn go_for_radix_refuses_a_program_that_replaces_a_patched_module() {
        for replace in [
            "replace github.com/mattn/go-isatty => github.com/someone/isatty v1.0.0\n",
            "replace (\n\tgithub.com/mattn/go-isatty v0.0.20 => ../isatty\n)\n",
        ] {
            let root = scratch("radix-go-replaced");
            let toolchain = go_for_radix(&root);
            let go_mod = format!("module example.com/app\n\ngo 1.24\n\n{replace}");
            let app = go_program(&root, &go_mod, APP_GO_SUM);
            let out =
                Command::new("sh").arg(toolchain.go()).arg("build").current_dir(&app).output();
            let out = out.unwrap();
            assert!(!out.status.success(), "{replace}");
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(
                said.contains(
                    "x86_64-radix-go: go.mod replaces github.com/mattn/go-isatty, which Radix \
                     needs patched"
                ),
                "{said}"
            );
            assert!(out.stdout.is_empty(), "Go ran: {}", String::from_utf8_lossy(&out.stdout));
        }
    }

    #[test]
    fn a_go_modules_proxy_url_spells_capitals_as_the_proxy_does() {
        let module = |path: &str, version: &str| GoModule {
            path: path.into(),
            version: version.into(),
            sha256: "0".repeat(64),
            license: "MIT".into(),
            all_versions: false,
        };
        let bloom = module("github.com/AndreasBriese/bbloom", "v0.0.0-20190825152654-46b345b51c96");
        assert_eq!(
            bloom.url(),
            "https://proxy.golang.org/github.com/!andreas!briese/bbloom/@v/\
             v0.0.0-20190825152654-46b345b51c96.zip"
        );
        assert_eq!(
            bloom.dir(),
            "github.com_AndreasBriese_bbloom@v0.0.0-20190825152654-46b345b51c96"
        );
        let recipe = |modules: Vec<GoModule>| Recipe { modules, ..go_recipe(GO_BOOTSTRAP) };
        assert_eq!(modules_problem(&recipe(vec![module("golang.org/x/sys", "v0.50.0")])), None);
        for (path, version) in [
            ("", "v1.0.0"),
            ("a//b", "v1.0.0"),
            ("a/../b", "v1.0.0"),
            ("a b", "v1"),
            ("a", "1.0.0"),
        ] {
            let problem = modules_problem(&recipe(vec![module(path, version)])).unwrap();
            assert!(problem.contains("is not a Go module's path and version"), "{problem}");
        }
        let twice = recipe(vec![module("a/b", "v1.0.0"), module("a_b", "v1.0.0")]);
        assert!(modules_problem(&twice).unwrap().contains("goes where another module does"));
        let mut unsure = module("a/b", "v1.0.0");
        unsure.sha256 = "abc".into();
        assert!(modules_problem(&recipe(vec![unsure])).unwrap().contains("is not a SHA-256"));
    }

    /// What `go version -m` printed for micro, trimmed: a module from the
    /// proxy, one the go-modules port patched, one replaced by another of
    /// the proxy's, and the lines that are no module.
    const MICRO_MODULES: &str = "/out/bundle/bin/micro: go1.27.4\n\
        \tpath\tgithub.com/zyedidia/micro/v2/cmd/micro\n\
        \tmod\tgithub.com/zyedidia/micro/v2\t(devel)\t\n\
        \tdep\tgithub.com/blang/semver\tv3.5.1+incompatible\th1:cQNTCjp1=\n\
        \tdep\tgithub.com/creack/pty\tv1.1.18\n\
        \t=>\t./.radix-go/github.com_creack_pty@v1.1.18\t(devel)\t\n\
        \t\n\
        \tdep\tgithub.com/kballard/go-shellquote\tv0.0.0-20180428030007-95032a82bc51\n\
        \t=>\tgithub.com/micro-editor/go-shellquote\tv0.0.0-20250101105543-feb6c39314f5\th1:D7BP=\n\
        \tdep\tgolang.org/x/sys\tv0.30.0\n\
        \t=>\t./.radix-go/golang.org_x_sys@v0.50.0\t(devel)\t\n\
        \t\n\
        \tbuild\t-buildmode=exe\n\
        \tbuild\tCGO_ENABLED=0\n";

    fn proxy(path: &str, version: &str) -> LinkedModule {
        LinkedModule::Proxy { path: path.into(), version: version.into() }
    }

    fn patched(folder: &str, named: &[&str]) -> LinkedModule {
        LinkedModule::Patched {
            folder: folder.into(),
            named: named.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn a_module_a_go_program_links_is_the_proxys_or_a_patched_one_or_the_one_that_replaces_it() {
        assert_eq!(
            linked_go_modules(MICRO_MODULES).unwrap(),
            [
                proxy("github.com/blang/semver", "v3.5.1+incompatible"),
                patched("github.com_creack_pty@v1.1.18", &["v1.1.18"]),
                // The code is the replacing module's, not the one go.mod names.
                proxy(
                    "github.com/micro-editor/go-shellquote",
                    "v0.0.0-20250101105543-feb6c39314f5"
                ),
                patched("golang.org_x_sys@v0.50.0", &["v0.30.0"]),
            ]
        );
        // No program, no module.
        assert!(linked_go_modules("").unwrap().is_empty());
        assert!(linked_go_modules("/bin/x: go1.27.4\n\tpath\texample.com/x\n").unwrap().is_empty());
    }

    #[test]
    fn a_module_two_programs_link_is_listed_once_and_a_patched_one_names_each_version() {
        let text = format!(
            "{MICRO_MODULES}/out/bundle/bin/other: go1.27.4\n\
             \tpath\texample.com/other\n\
             \tdep\tgithub.com/blang/semver\tv3.5.1+incompatible\th1:cQNTCjp1=\n\
             \tdep\tgithub.com/blang/semver\tv4.0.0\th1:other=\n\
             \tdep\tgolang.org/x/sys\tv0.35.0\n\
             \t=>\t./.radix-go/golang.org_x_sys@v0.50.0\t(devel)\t\n\
             \tdep\tgolang.org/x/sys\tv0.30.0\n\
             \t=>\t./.radix-go/golang.org_x_sys@v0.50.0\t(devel)\t\n"
        );
        assert_eq!(
            linked_go_modules(&text).unwrap(),
            [
                proxy("github.com/blang/semver", "v3.5.1+incompatible"),
                patched("github.com_creack_pty@v1.1.18", &["v1.1.18"]),
                proxy(
                    "github.com/micro-editor/go-shellquote",
                    "v0.0.0-20250101105543-feb6c39314f5"
                ),
                patched("golang.org_x_sys@v0.50.0", &["v0.30.0", "v0.35.0"]),
                proxy("github.com/blang/semver", "v4.0.0"),
            ]
        );
    }

    #[test]
    fn a_modules_file_that_go_did_not_print_or_names_an_unknown_folder_is_refused() {
        for (text, expected) in [
            ("\tdep\tgithub.com/a/b\n", "line 1: a dep line has no path and version"),
            ("\tpath\tx\n\tdep\t\tv1.0.0\n", "line 2: a dep line has no path and version"),
            ("\tdep\ta/b\tv1.0.0\n\t=>\tc/d\n", "line 2: a `=>` line has no path and version"),
            ("\t=>\tc/d\tv1.0.0\n", "line 1: a `=>` line replaces no dep"),
            (
                "\tdep\ta/b\tv1.0.0\n\tbuild\tx=y\n\t=>\tc/d\tv1.0.0\n",
                "line 3: a `=>` line replaces no dep",
            ),
            (
                "\tdep\ta/b\tv1.0.0\n\t=>\t./vendor/b\t(devel)\t\n",
                "line 1: a/b v1.0.0 is replaced by the folder ./vendor/b, which is not one of go-modules's",
            ),
            ("\tdep\ta/b\tv1.0.0\n\t=>\t/src/b\t(devel)\t\n", "is replaced by the folder /src/b"),
        ] {
            let err = linked_go_modules(text).unwrap_err();
            assert!(err.contains(expected), "`{err}` does not say `{expected}`");
        }
    }

    #[test]
    fn a_port_lists_its_modules_in_its_info_folder_or_has_none() {
        let root = scratch("go-linked");
        let ctx = test_ctx(&root);
        assert_eq!(go_modules_linked(&ctx, "micro").unwrap(), None);
        let info = info_dir(&ctx, "micro");
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("modules.txt"), MICRO_MODULES).unwrap();
        assert_eq!(go_modules_linked(&ctx, "micro").unwrap().unwrap().len(), 4);
        std::fs::write(info.join("modules.txt"), "\tdep\ta/b\n").unwrap();
        let err = go_modules_linked(&ctx, "micro").unwrap_err().to_string();
        assert!(err.contains("modules.txt: line 1: a dep line has no path and version"), "{err}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_module_is_in_the_cache_by_its_escaped_path_and_version() {
        let ctx = test_ctx(Path::new("/src"));
        assert_eq!(
            go_cached_module(
                &ctx,
                "github.com/AndreasBriese/bbloom",
                "v0.0.0-20190825152654-46b345b51c96"
            ),
            Path::new(
                "/src/target/ports/sources/go-mod/github.com/!andreas!briese/bbloom@\
                 v0.0.0-20190825152654-46b345b51c96"
            )
        );
        assert_eq!(
            go_cached_module(&ctx, "github.com/blang/semver", "v3.5.1+incompatible"),
            Path::new(
                "/src/target/ports/sources/go-mod/github.com/blang/semver@v3.5.1+incompatible"
            )
        );
        assert_eq!(
            go_proxy_url("github.com/Masterminds/semver/v3", "v3.2.0"),
            "https://proxy.golang.org/github.com/!masterminds/semver/v3/@v/v3.2.0.zip"
        );
    }

    fn test_ctx(root: &Path) -> Ctx {
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.to_path_buf(),
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    #[test]
    fn a_toolchain_zip_is_unpacked_with_its_programs_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("go-zip");
        let root = "golang.org/toolchain@v0.0.1-go1.99.0.linux-amd64";
        let (zip, bootstrap) = fake_toolchain_zip(&dir, root);
        let ctx = test_ctx(&dir);
        let into = dir.join("sources/go-bootstrap-abc");
        let tree = unpack_bootstrap(&ctx, &bootstrap, &zip, &into).unwrap();
        assert_eq!(tree, into);
        assert_eq!(std::fs::read_to_string(tree.join("VERSION")).unwrap(), "go1.99.0\n");
        let executable =
            |file: &str| tree.join(file).metadata().unwrap().permissions().mode() & 0o777;
        for program in
            ["bin/go", "bin/gofmt", "pkg/tool/linux_amd64/compile", "pkg/tool/linux_amd64/link"]
        {
            assert_eq!(executable(program), 0o755, "{program}");
        }
        // What is not a program is not made one, and nothing is left of the
        // unpacking beside the tree.
        assert_eq!(executable("src/fmt/print.go") & 0o111, 0);
        assert_eq!(executable("VERSION") & 0o111, 0);
        assert!(!dir.join("sources/go-bootstrap-abc.partial").exists());
        // Unpacked again over the old tree, it is the same.
        std::fs::write(tree.join("stray"), "").unwrap();
        let again = unpack_bootstrap(&ctx, &bootstrap, &zip, &into).unwrap();
        assert!(!again.join("stray").exists());
        assert_eq!(listing(&again).unwrap(), listing(&tree).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_toolchain_zip_of_another_size_or_hash_or_layout_is_refused() {
        let dir = scratch("go-zip-refused");
        let root = "golang.org/toolchain@v0.0.1-go1.99.0.linux-amd64";
        let (zip, bootstrap) = fake_toolchain_zip(&dir, root);
        let ctx = test_ctx(&dir);
        let into = dir.join("sources/go-bootstrap-abc");
        let refused = |pinned: &Bootstrap| {
            let err = unpack_bootstrap(&ctx, pinned, &zip, &into).unwrap_err().to_string();
            assert!(!into.exists(), "{err}: a tree was left");
            err
        };
        let size = Bootstrap { size: bootstrap.size + 1, ..clone_of(&bootstrap) };
        let err = refused(&size);
        assert!(
            err.contains(&format!("is {} bytes, not the {}", bootstrap.size, size.size)),
            "{err}"
        );
        let hash = Bootstrap { sha256: "ab".repeat(32), ..clone_of(&bootstrap) };
        let err = refused(&hash);
        assert!(err.contains("has SHA-256 ") && err.contains(&"ab".repeat(32)), "{err}");
        assert!(err.contains("the recipe pins; not using it"), "{err}");
        // The zip is what the recipe pins, but holds no tree where it says.
        let elsewhere =
            Bootstrap { root: "golang.org/toolchain@other".into(), ..clone_of(&bootstrap) };
        let err = refused(&elsewhere);
        assert!(err.contains("holds no golang.org/toolchain@other/bin/go and VERSION"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn clone_of(bootstrap: &Bootstrap) -> Bootstrap {
        Bootstrap {
            minimum: bootstrap.minimum.clone(),
            url: bootstrap.url.clone(),
            sha256: bootstrap.sha256.clone(),
            size: bootstrap.size,
            root: bootstrap.root.clone(),
        }
    }

    #[test]
    fn an_unpacked_toolchain_is_not_fetched_again() {
        let dir = scratch("go-zip-cached");
        let ctx = test_ctx(&dir);
        let recipe = go_recipe(GO_BOOTSTRAP);
        let bootstrap = recipe.bootstrap.unwrap();
        // As fetch_bootstrap leaves it: the tree, and the files it holds
        // noted beside it. No download is attempted for it: this test has
        // no network, and a download would fail it.
        let sources = ctx.target.join("ports/sources");
        let tree = sources.join(format!("go-bootstrap-{}", &bootstrap.sha256[..12]));
        std::fs::create_dir_all(tree.join("bin")).unwrap();
        std::fs::write(tree.join("bin/go"), "go").unwrap();
        write_file(
            &sources.join(format!("go-bootstrap-{}.files", &bootstrap.sha256[..12])),
            &listing(&tree).unwrap(),
        )
        .unwrap();
        assert_eq!(fetch_bootstrap(&ctx, "go", &bootstrap).unwrap(), tree);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The layers of an image, as a recipe writes them.
    const IMAGE: &str = r#"
        registry = "registry-1.docker.io"
        repository = "freedesktopsdk/platform"
        tag = "25.08-x86_64"
        [[layers]]
        digest = "sha256:c941ef6db317ca33564e5ab2bdb75667a55db876648fd65953e4614d7dd60868"
        size = 22603712
        [[layers]]
        digest = "sha256:4cce114f478cab3a53fe95cb9cb9ff945518127d954502cb69015670f428fc82"
        size = 220796320
    "#;

    #[test]
    fn an_images_layers_are_pinned_by_registry_repository_digest_and_size() {
        let image: Source = toml::from_str(IMAGE).unwrap();
        assert!(image.is_image());
        assert_eq!(image_problem(&image), None);
        assert_eq!(
            image.download(),
            "https://registry-1.docker.io/v2/freedesktopsdk/platform/blobs/\
             sha256:c941ef6db317ca33564e5ab2bdb75667a55db876648fd65953e4614d7dd60868"
        );
        assert_eq!(image.release(), "25.08-x86_64");
        for (from, to, wanted) in [
            ("registry-1.docker.io", "", "is not a host name"),
            ("registry-1.docker.io", "docker.io/../x", "is not a host name"),
            ("registry-1.docker.io", "-x", "is not a host name"),
            ("freedesktopsdk/platform", "", "is not a repository's name"),
            ("freedesktopsdk/platform", "a//b", "is not a repository's name"),
            ("freedesktopsdk/platform", "a/../b", "is not a repository's name"),
            ("freedesktopsdk/platform", "A/b", "is not a repository's name"),
            ("tag = \"25.08-x86_64\"\n", "", "needs its tag"),
            ("sha256:c941", "md5:c941", "is not `sha256:`"),
            (
                "sha256:4cce114f478cab3a53fe95cb9cb9ff945518127d954502cb69015670f428fc82",
                "sha256:4CCE114F478CAB3A53FE95CB9CB9FF945518127D954502CB69015670F428FC82",
                "lower-case",
            ),
            ("size = 22603712", "size = 0", "is 0 bytes"),
        ] {
            let text = IMAGE.replacen(from, to, 1);
            let broken: Source = toml::from_str(&text).unwrap();
            let problem = image_problem(&broken).unwrap_or_default();
            assert!(problem.contains(wanted), "{from} -> {to}: {problem}");
        }
        // A registry and a repository name layers to fetch from them.
        let bare: Source = toml::from_str("registry = \"registry-1.docker.io\"").unwrap();
        assert!(!bare.is_image());
        assert!(image_problem(&bare).unwrap().contains("go with layers"));
        assert_eq!(image_problem(&Source::default()), None);
    }

    #[test]
    fn a_source_is_one_kind_and_an_image_has_no_commit() {
        let recipe = |source: &str| {
            let text = format!(
                "name = \"base\"\nversion = \"1.0.0\"\nsummary = \"s\"\nlicense = \"MIT\"\n\
                 homepage = \"https://example.org\"\n[source]\n{source}"
            );
            toml::from_str::<Recipe>(&text).unwrap()
        };
        let dir = scratch("image-recipe").join("base");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("build.sh"), "").unwrap();
        let ctx = test_ctx(&dir);
        let checked = |source: &str| check(&ctx, &recipe(source), &dir).map_err(|e| e.to_string());
        let layers = IMAGE.replace("[[layers]]", "[[source.layers]]");
        // The layers are a source of their own, and no other goes with them.
        assert_eq!(checked(&layers).err(), None::<String>);
        let with_url = format!("url = \"https://example.org/a.tar.xz\"\n{layers}");
        assert!(checked(&with_url).unwrap_err().contains("one of git, url, layers and tree"));
        let with_commit = format!("commit = \"{}\"\n{layers}", "0".repeat(40));
        assert!(checked(&with_commit).unwrap_err().contains("commit and tag go with git"));
        // rust-src says what is in an archive, and is no source by itself.
        assert!(checked("rust-src = true").unwrap_err().contains("only a toolchain port"));
        let library = Recipe { toolchain: true, ..recipe("rust-src = true") };
        let problem = check(&ctx, &library, &dir).unwrap_err().to_string();
        assert!(problem.contains("rust-src goes with the url"), "{problem}");
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_registrys_challenge_names_its_token_service() {
        let docker = "HTTP/2 401 \r\ncontent-type: application/json\r\n\
                      www-authenticate: Bearer realm=\"https://auth.docker.io/token\",\
                      service=\"registry.docker.io\"\r\n\r\n";
        assert_eq!(
            bearer_challenge(docker),
            Some(("https://auth.docker.io/token".into(), "registry.docker.io".into()))
        );
        // Header names are not case-sensitive, and the order of the fields
        // is the registry's.
        let other = "WWW-Authenticate: Bearer service=\"ghcr.io\",realm=\"https://ghcr.io/token\"";
        assert_eq!(
            bearer_challenge(other),
            Some(("https://ghcr.io/token".into(), "ghcr.io".into()))
        );
        for refused in [
            "HTTP/2 200 \r\n",
            "www-authenticate: Basic realm=\"registry\"",
            "www-authenticate: Bearer realm=\"http://auth.example/token\",service=\"s\"",
            "www-authenticate: Bearer realm=\"https://auth.example/token\"",
        ] {
            assert_eq!(bearer_challenge(refused), None, "{refused}");
        }
    }

    #[test]
    fn layers_that_are_there_whole_are_not_fetched_again() {
        let dir = scratch("image-cached");
        let ctx = test_ctx(&dir);
        let image: Source = toml::from_str(IMAGE).unwrap();
        // As fetch_image leaves them, but for their size: a layer is
        // taken for the blob that was checked when it has the pinned size.
        // No download is attempted for them: this test has no network, and
        // a download would fail it.
        let folder = ctx.target.join("ports/sources/base-c941ef6db317");
        std::fs::create_dir_all(&folder).unwrap();
        for (at, layer) in image.layers.iter().enumerate() {
            let file =
                std::fs::File::create(folder.join(format!("layer-{}.blob", at + 1))).unwrap();
            file.set_len(layer.size).unwrap();
        }
        assert_eq!(fetch_image(&ctx, "base", &image).unwrap(), folder);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Writes `text` to `path` beneath `root`, making its folders.
    fn put(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn listed(paths: &[&str]) -> BTreeSet<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    /// The install list of a build at `stamp` that wrote `paths`.
    fn list(stamp: u64, paths: &[&str]) -> InstallList {
        InstallList { stamp, files: listed(paths) }
    }

    #[test]
    fn a_build_lists_the_files_it_made_wrote_over_or_linked() {
        let dir = scratch("changed-since");
        let sysroot = dir.join("sysroot");
        put(&sysroot, "system/include/stdio.h", "old\n");
        put(&sysroot, "system/include/sys/timerfd.h", "old\n");
        // Long enough for the kernel's coarse clock, which inodes' change
        // times come from, to move on.
        std::thread::sleep(std::time::Duration::from_millis(50));
        put(&dir, "mark", "");
        let meta = std::fs::metadata(dir.join("mark")).unwrap();
        let started = (meta.ctime(), meta.ctime_nsec());
        put(&sysroot, "system/include/sys/epoll.h", "new\n");
        // An install program that copies the source's time still changes
        // the inode.
        let over = sysroot.join("system/include/sys/timerfd.h");
        let before = std::fs::metadata(&over).unwrap().modified().unwrap();
        std::fs::write(&over, "new\n").unwrap();
        std::fs::File::options().write(true).open(&over).unwrap().set_modified(before).unwrap();
        std::os::unix::fs::symlink("epoll.h", sysroot.join("system/include/sys/poll.h")).unwrap();
        assert_eq!(
            changed_since(&sysroot, started).unwrap(),
            listed(&[
                "system/include/sys/epoll.h",
                "system/include/sys/poll.h",
                "system/include/sys/timerfd.h"
            ])
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_port_built_again_leaves_nothing_of_its_last_build_in_the_sysroot() {
        let dir = scratch("build-listed");
        let ctx = test_ctx(&dir);
        let toolchain = Toolchain::bare(ctx.out.join("toolchain"));
        let sysroot = ctx.out.join("sysroot");
        let recipe: Recipe = toml::from_str(
            r#"
            name = "mlibc"
            version = "1"
            summary = "a C library"
            license = "MIT"
            homepage = "https://example.org"
        "#,
        )
        .unwrap();
        let port = Port {
            recipe,
            dir: dir.join("ports/mlibc"),
            source: None,
            extras: Vec::new(),
            crates: Vec::new(),
            modules: Vec::new(),
        };
        let install = |headers: &[&str], last: &str| {
            let mut script = String::from("mkdir -p \"$SYSROOT/system/include/sys\"\n");
            for header in headers {
                let _ = writeln!(script, ": > \"$SYSROOT/system/include/{header}\"");
            }
            put(&port.dir, "build.sh", &(script + last));
        };
        let mut lists = InstallLists::new();
        // One branch's C library has timerfd, and the next does not.
        install(&["stdio.h", "sys/timerfd.h"], "");
        build_listed(&ctx, &toolchain, &port, 1, &mut lists).unwrap();
        assert_eq!(
            lists["mlibc"],
            list(1, &["system/include/stdio.h", "system/include/sys/timerfd.h"])
        );
        put(&ctx.out, "ports/mlibc.stamp", &stamp_line(1));
        install(&["stdio.h"], "");
        build_listed(&ctx, &toolchain, &port, 2, &mut lists).unwrap();
        assert!(!sysroot.join("system/include/sys/timerfd.h").exists());
        assert!(!ctx.out.join("ports/mlibc.stamp").exists());
        assert_eq!(lists["mlibc"], list(2, &["system/include/stdio.h"]));
        assert_eq!(
            std::fs::read_to_string(ctx.out.join("ports/mlibc.files")).unwrap(),
            "0000000000000002\nsystem/include/stdio.h\n"
        );
        // A build that fails lists what it wrote before it failed, which the
        // next build removes in turn.
        install(&["half.h"], "exit 1\n");
        assert!(build_listed(&ctx, &toolchain, &port, 3, &mut lists).is_err());
        assert!(!sysroot.join("system/include/stdio.h").exists());
        assert_eq!(lists["mlibc"], list(3, &["system/include/half.h"]));
        assert_eq!(install_lists(&ctx).unwrap(), lists);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_port_built_again_loses_the_files_it_alone_installed() {
        let dir = scratch("uninstall");
        let ctx = test_ctx(&dir);
        let sysroot = ctx.out.join("sysroot");
        for file in [
            "system/include/stdio.h",
            "system/include/sys/eventfd.h",
            "system/include/sys/timerfd.h",
            "system/share/info/dir",
            "system/commands/grep",
        ] {
            put(&sysroot, file, "");
        }
        put(&ctx.out, "ports/mlibc.stamp", &stamp_line(1));
        put(&ctx.out, "ports/mlibc.files", &stamp_line(1));
        let mut lists = InstallLists::new();
        lists.insert(
            "mlibc".into(),
            list(
                1,
                &[
                    "system/include/sys/eventfd.h",
                    "system/include/sys/timerfd.h",
                    "system/share/info/dir",
                ],
            ),
        );
        lists.insert("grep".into(), list(2, &["system/commands/grep", "system/share/info/dir"]));
        uninstall(&ctx, "mlibc", &mut lists).unwrap();
        assert!(!sysroot.join("system/include/sys").exists());
        assert!(sysroot.join("system/include/stdio.h").is_file());
        // grep's build wrote the index too, and is not built again.
        assert!(sysroot.join("system/share/info/dir").is_file());
        assert!(!ctx.out.join("ports/mlibc.stamp").exists());
        assert!(!ctx.out.join("ports/mlibc.files").exists());
        assert_eq!(lists.keys().collect::<Vec<_>>(), ["grep"]);
        assert!(sysroot.join("system/commands/grep").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_port_gone_from_ports_loses_its_build_only_if_it_installed_files() {
        let dir = scratch("uninstall-gone");
        let ctx = test_ctx(&dir);
        let sysroot = ctx.out.join("sysroot");
        put(&sysroot, "system/commands/ipmitool", "");
        for port in ["ipmitool", "node-24", "grep"] {
            put(&ctx.out, &format!("ports/{port}.stamp"), &stamp_line(1));
        }
        let mut lists = InstallLists::new();
        lists.insert("ipmitool".into(), list(1, &["system/commands/ipmitool"]));
        // A bundle's port installs into its bundle's folder, not the sysroot.
        lists.insert("node-24".into(), list(1, &[]));
        lists.insert("grep".into(), list(1, &["system/commands/grep"]));
        let grep: Recipe = toml::from_str(
            r#"
            name = "grep"
            version = "3.12"
            summary = "GNU grep"
            license = "GPL-3.0-or-later"
            homepage = "https://www.gnu.org/software/grep/"
        "#,
        )
        .unwrap();
        uninstall_gone(&ctx, &[(grep, dir.join("ports/grep"))], &mut lists).unwrap();
        assert!(!sysroot.join("system/commands/ipmitool").exists());
        assert!(!ctx.out.join("ports/ipmitool.stamp").exists());
        assert!(ctx.out.join("ports/node-24.stamp").exists());
        assert!(ctx.out.join("ports/grep.stamp").exists());
        assert_eq!(lists.keys().collect::<Vec<_>>(), ["grep", "node-24"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn install_lists_are_read_back_and_none_may_leave_the_sysroot() {
        let dir = scratch("install-lists");
        let ctx = test_ctx(&dir);
        assert!(install_lists(&ctx).unwrap().is_empty());
        put(
            &ctx.out,
            "ports/mlibc.files",
            "0123456789abcdef\nsystem/include/stdio.h\nsystem/libraries/libc.a\n",
        );
        put(&ctx.out, "ports/mlibc.stamp", "0123456789abcdef\n");
        put(&ctx.out, "ports/mlibc/image", "");
        put(&ctx.out, "ports/node-24.files", "00000000000000ff\n");
        let lists = install_lists(&ctx).unwrap();
        assert_eq!(
            lists["mlibc"],
            list(0x0123_4567_89ab_cdef, &["system/include/stdio.h", "system/libraries/libc.a"])
        );
        assert_eq!(lists["node-24"], list(0xff, &[]));
        assert_eq!(lists.len(), 2);
        for path in ["../../etc/passwd", "/etc/passwd", "system/../../etc/passwd"] {
            put(&ctx.out, "ports/bad.files", &format!("0000000000000001\n{path}\n"));
            let err = install_lists(&ctx).unwrap_err();
            assert!(err.to_string().contains("not a path beneath the sysroot"), "{err}");
        }
        for text in ["", "system/include/stdio.h\n"] {
            put(&ctx.out, "ports/bad.files", text);
            let err = install_lists(&ctx).unwrap_err();
            assert!(err.to_string().contains("does not start with a stamp"), "{err}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_build_that_no_install_list_names_stops_the_ports_until_a_clean() {
        let dir = scratch("check-listed");
        let ctx = test_ctx(&dir);
        let mut lists = InstallLists::new();
        check_listed(&ctx, &lists).unwrap();
        // A build that failed has a list and no stamp.
        put(&ctx.out, "ports/mlibc.stamp", &stamp_line(1));
        lists.insert("mlibc".into(), list(1, &["system/include/stdio.h"]));
        lists.insert("zlib".into(), list(2, &[]));
        check_listed(&ctx, &lists).unwrap();
        // An ob from before the lists left a stamp and no list, and an older
        // commit's ob wrote a stamp over a listed build's.
        put(&ctx.out, "ports/grep.stamp", &stamp_line(3));
        put(&ctx.out, "ports/mlibc.stamp", &stamp_line(4));
        let err = check_listed(&ctx, &lists).unwrap_err();
        assert!(err.to_string().contains("as grep's"), "{err}");
        assert!(err.hint.unwrap().contains("./ob clean"));
        std::fs::remove_file(ctx.out.join("ports/grep.stamp")).unwrap();
        let err = check_listed(&ctx, &lists).unwrap_err();
        assert!(err.to_string().contains("as mlibc's"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
