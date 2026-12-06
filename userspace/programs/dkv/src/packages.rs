// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The packages an image holds, as its distribution's databases list them
//! (ADR 0647): Alpine's `lib/apk/db/installed`, Debian's and Ubuntu's
//! `var/lib/dpkg/status` and the files of `var/lib/dpkg/status.d/`
//! (distroless images), and the release `etc/os-release` names. These
//! read the text of each; `hull image flaws` opens the files.
//!
//! OSV names a package of Alpine by its origin, the `o:` of the database,
//! which is the package its source builds (`libcurl` is `curl`'s), and a
//! package of Debian or Ubuntu by its source package. So each [`Package`]
//! carries the name and version OSV is asked about as well as its own.

/// A package an image has installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// Its own name.
    pub name: String,
    /// Its own version.
    pub version: String,
    /// The package OSV's advisories name for it.
    pub source: String,
    /// That package's version.
    pub source_version: String,
}

/// Which database an image's distribution keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Alpine's `lib/apk/db/installed`.
    Apk,
    /// Debian's and Ubuntu's `var/lib/dpkg/status`.
    Dpkg,
}

/// The distribution and release of an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Its package database.
    pub family: Family,
    /// OSV's name for it: `Alpine:v3.22`, `Debian:13`, `Ubuntu:24.04`.
    pub ecosystem: String,
}

/// The value of `key` in the text of `etc/os-release`, without the quotes
/// the file may put around it.
fn os_release_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let value = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))
        .next_back()?
        .trim();
    let unquoted = [('"', '"'), ('\'', '\'')]
        .iter()
        .find_map(|&(open, close)| value.strip_prefix(open)?.strip_suffix(close))
        .unwrap_or(value);
    Some(unquoted)
}

/// The release the text of `etc/os-release` names.
///
/// # Errors
///
/// If the distribution is none of Alpine, Debian and Ubuntu, or the file
/// does not say which release it is.
pub fn release(os_release: &str) -> Result<Release, String> {
    let id = os_release_value(os_release, "ID").unwrap_or_default();
    let version = os_release_value(os_release, "VERSION_ID").filter(|v| !v.is_empty());
    let (family, name) = match id {
        "alpine" => (Family::Apk, "Alpine"),
        "debian" => (Family::Dpkg, "Debian"),
        "ubuntu" => (Family::Dpkg, "Ubuntu"),
        "" => return Err("its os-release has no ID".into()),
        other => {
            return Err(format!(
                "{other}: hull reads the packages of Alpine, Debian and Ubuntu images only"
            ));
        }
    };
    let Some(version) = version else {
        return Err(format!(
            "its os-release gives no VERSION_ID, so the {name} release is unknown"
        ));
    };
    let ecosystem = match family {
        // 3.22.1 and 3.23.0_alpha20251110 are of the release v3.22 and v3.23.
        Family::Apk => {
            let mut parts = version.split('.');
            let major = parts.next().unwrap_or_default();
            let minor = parts.next().unwrap_or_default();
            format!("{name}:v{major}.{minor}")
        }
        Family::Dpkg => format!("{name}:{version}"),
    };
    Ok(Release { family, ecosystem })
}

/// The packages in the text of `lib/apk/db/installed`: stanzas of
/// `X:value` lines, a blank line between them. `P:` is the name, `V:` the
/// version and `o:` the origin, which a package that is its own origin
/// leaves out.
#[must_use]
pub fn apk_installed(text: &str) -> Vec<Package> {
    text.split("\n\n").filter_map(apk_stanza).collect()
}

fn apk_stanza(stanza: &str) -> Option<Package> {
    let field = |key: &str| {
        stanza.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(':')).map(str::trim)
    };
    let name = field("P")?;
    let version = field("V")?;
    let source = field("o").filter(|o| !o.is_empty()).unwrap_or(name);
    Some(Package {
        name: name.into(),
        version: version.into(),
        source: source.into(),
        source_version: version.into(),
    })
}

/// The packages in the text of one dpkg status file whose `Status` says
/// they are installed. A package built from a source package of another
/// name or version says so in `Source:`, as `glibc (2.41-12)`.
#[must_use]
pub fn dpkg_status(text: &str) -> Vec<Package> {
    text.split("\n\n").filter_map(dpkg_stanza).collect()
}

fn dpkg_stanza(stanza: &str) -> Option<Package> {
    // A line that starts with a space or tab goes on from the one before.
    let field = |key: &str| {
        stanza
            .lines()
            .filter(|line| !line.starts_with([' ', '\t']))
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .map(str::trim)
    };
    // `Status: want flag status`, and only status `installed` is a package
    // whose files are there.
    if field("Status")?.split_whitespace().nth(2) != Some("installed") {
        return None;
    }
    let name = field("Package")?;
    let version = field("Version")?;
    let (source, source_version) = match field("Source") {
        Some(source) => match source.split_once(' ') {
            Some((source, rest)) => {
                let own = rest.trim().strip_prefix('(').and_then(|r| r.strip_suffix(')'));
                (source, own.map_or(version, str::trim))
            }
            None => (source, version),
        },
        None => (name, version),
    };
    Some(Package {
        name: name.into(),
        version: version.into(),
        source: source.into(),
        source_version: source_version.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_comes_from_the_distribution_and_its_version() {
        let alpine = "NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.22.1\nPRETTY_NAME=\"x\"\n";
        let release = |text| release(text).unwrap();
        assert_eq!(release(alpine).ecosystem, "Alpine:v3.22");
        assert_eq!(release(alpine).family, Family::Apk);
        let edge = "ID=alpine\nVERSION_ID=3.23.0_alpha20251110\n";
        assert_eq!(release(edge).ecosystem, "Alpine:v3.23");
        let debian = "PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nVERSION_ID=\"13\"\nID=debian\n";
        assert_eq!(release(debian).ecosystem, "Debian:13");
        assert_eq!(release(debian).family, Family::Dpkg);
        let ubuntu = "ID=ubuntu\nID_LIKE=debian\nVERSION_ID='24.04'\n";
        assert_eq!(release(ubuntu).ecosystem, "Ubuntu:24.04");
    }

    #[test]
    fn a_release_that_cannot_be_named_is_refused_with_the_reason() {
        let refused = |text| release(text).unwrap_err();
        assert!(refused("ID=fedora\nVERSION_ID=42\n").starts_with("fedora: "));
        assert!(refused("ID=debian\n").contains("VERSION_ID"));
        assert!(refused("ID=debian\nVERSION_ID=\n").contains("VERSION_ID"));
        assert!(refused("NAME=x\n").contains("no ID"));
    }

    // The shape of an Alpine 3.22 database: `o:` is left out where a
    // package is its own origin, and a package of `curl`'s has its origin.
    const APK: &str = "C:Q1abc=\nP:libcurl\nV:8.14.1-r1\nA:x86_64\no:curl\nT:The multiprotocol file transfer library\n\nC:Q1def=\nP:busybox\nV:1.37.0-r18\nA:x86_64\n\nP:no-version\n\n";

    #[test]
    fn apk_packages_are_asked_about_by_their_origin() {
        let packages = apk_installed(APK);
        assert_eq!(packages.len(), 2);
        assert_eq!(packages[0].name, "libcurl");
        assert_eq!(packages[0].source, "curl");
        assert_eq!(packages[0].source_version, "8.14.1-r1");
        assert_eq!(packages[1].name, "busybox");
        assert_eq!(packages[1].source, "busybox");
    }

    // The shape of /var/lib/dpkg/status: a description's lines go on with
    // a space, and a removed package stays with its configuration files.
    const DPKG: &str = "Package: libc6\nStatus: install ok installed\nPriority: optional\nSection: libs\nSource: glibc (2.41-12)\nVersion: 2.41-12+b1\nDescription: GNU C Library\n The GNU C Library.\n Package: not a field\n\nPackage: bash\nStatus: install ok installed\nVersion: 5.2.37-2\n\nPackage: gone\nStatus: deinstall ok config-files\nVersion: 1.0-1\n\nPackage: half\nStatus: install ok half-configured\nVersion: 1.0-1\n\nPackage: libssl3t64\nStatus: install ok installed\nSource: openssl\nVersion: 3.5.1-1\n";

    #[test]
    fn dpkg_packages_are_asked_about_by_their_source_and_its_version() {
        let packages = dpkg_status(DPKG);
        let names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["libc6", "bash", "libssl3t64"]);
        assert_eq!(
            (packages[0].source.as_str(), packages[0].source_version.as_str()),
            ("glibc", "2.41-12")
        );
        assert_eq!(packages[0].version, "2.41-12+b1");
        assert_eq!(
            (packages[1].source.as_str(), packages[1].source_version.as_str()),
            ("bash", "5.2.37-2")
        );
        assert_eq!(
            (packages[2].source.as_str(), packages[2].source_version.as_str()),
            ("openssl", "3.5.1-1")
        );
    }

    #[test]
    fn a_distroless_status_file_holds_one_package() {
        let one = "Package: base-files\nVersion: 12.4+deb12u11\nStatus: install ok installed\nArchitecture: amd64\n";
        let packages = dpkg_status(one);
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].source, "base-files");
    }
}
