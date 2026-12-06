// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An image reference in full, as containers/image and Podman read it:
//! `[DOMAIN[:PORT]/]PATH[:TAG][@sha256:DIGEST]`, the grammar of the
//! distribution project's `reference` package.
//!
//! A service file's `container.image` goes through [`check`], so that
//! `service check` refuses a reference Podman would refuse, and a short
//! name, whose resolution can ask a question Spark cannot answer (ADR
//! 0646). The checks are the grammar's alone: whether the registry has
//! the image is Podman's to find out when the service starts.

use alloc::format;
use alloc::string::String;
use core::net::Ipv6Addr;

/// The names of containers/image's transports (`go.podman.io/image/v5`,
/// each transport's `Name`, as `transports/alltransports` registers
/// them, and `ostree`, which it keeps as a stub): Podman reads
/// `NAME:` at the start of an image name as one, so a domain with such a
/// host and a port, `dir:1/x`, is a transport and a path.
const TRANSPORTS: &[&str] = &[
    "atomic",
    "containers-storage",
    "dir",
    "docker",
    "docker-archive",
    "docker-daemon",
    "oci",
    "oci-archive",
    "ostree",
    "sif",
    "tarball",
];

/// The longest path of an image, after its domain: the distribution
/// project's `NameTotalLengthMax`.
const PATH_MAX: usize = 255;

/// The longest tag.
const TAG_MAX: usize = 128;

/// The hex digits of a sha256 digest.
const DIGEST_HEX: usize = 64;

/// Why a reference is refused.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fault {
    /// It names no registry, so it is a short name.
    ShortName,
    /// It names neither a tag nor a digest, which a full reference has:
    /// Podman would take `latest`, a tag that moves.
    NoTag,
    /// It breaks the grammar, in the words of what is wrong.
    Malformed(String),
}

fn malformed(why: impl Into<String>) -> Fault {
    Fault::Malformed(why.into())
}

/// Checks that `reference` is an image reference with a registry.
///
/// # Errors
///
/// [`Fault::ShortName`] when the first part of the reference is not a
/// domain: containers/image takes it for a domain when it holds a `.` or
/// a `:`, is `localhost`, or has an uppercase letter. [`Fault::NoTag`]
/// when it has neither a tag nor a digest. [`Fault::Malformed`] when
/// anything in it breaks the grammar, or when its domain is the name of a
/// transport (`dir:1/x`), which Podman reads as a transport and a path.
pub(super) fn check(reference: &str) -> Result<(), Fault> {
    if reference.is_empty() {
        return Err(malformed("it is empty"));
    }
    let (named, digest) = match reference.split_once('@') {
        Some((named, digest)) => (named, Some(digest)),
        None => (reference, None),
    };
    // A colon after the last slash starts the tag; those before it are a
    // domain's port.
    let slash = named.rfind('/');
    let tag_at = named.rfind(':').filter(|colon| slash.is_none_or(|slash| *colon > slash));
    let (name, tag) = match tag_at {
        Some(colon) => (&named[..colon], Some(&named[colon + 1..])),
        None => (named, None),
    };
    let Some((domain, path)) = name.split_once('/').filter(|(first, _)| is_domain(first)) else {
        return Err(Fault::ShortName);
    };
    check_domain(domain)?;
    check_path(path)?;
    if let Some(tag) = tag {
        check_tag(tag)?;
    }
    match (tag, digest) {
        (None, None) => Err(Fault::NoTag),
        (_, digest) => digest.map_or(Ok(()), check_digest),
    }
}

/// Whether `first`, the part before the first `/`, is taken for a
/// domain.
fn is_domain(first: &str) -> bool {
    first.contains(['.', ':'])
        || first == "localhost"
        || first.bytes().any(|b| b.is_ascii_uppercase())
}

/// A domain: a host name, an IPv4 address or an IPv6 address in
/// brackets, and an optional `:PORT`.
fn check_domain(domain: &str) -> Result<(), Fault> {
    let (host, port) = if let Some(bracketed) = domain.strip_prefix('[') {
        let Some((inside, after)) = bracketed.split_once(']') else {
            return Err(malformed(format!("the domain `{domain}` has a `[` and no `]`")));
        };
        if inside.parse::<Ipv6Addr>().is_err() {
            return Err(malformed(format!("`{inside}` in brackets is not an IPv6 address")));
        }
        let port = match after.strip_prefix(':') {
            Some(port) => Some(port),
            None if after.is_empty() => None,
            None => return Err(malformed(format!("`{after}` follows the `]` of the domain"))),
        };
        (None, port)
    } else {
        match domain.split_once(':') {
            Some((host, port)) => (Some(host), Some(port)),
            None => (Some(domain), None),
        }
    };
    if let Some(host) = host
        && TRANSPORTS.contains(&host)
    {
        return Err(malformed(format!(
            "`{host}:` starts the name of a transport, which Podman reads as one and not as the \
             domain `{domain}`"
        )));
    }
    if let Some(host) = host
        && !host.split('.').all(is_domain_component)
    {
        return Err(malformed(format!(
            "the domain `{host}` is made of parts of letters, digits and `-`, joined by `.`, \
             each starting and ending with a letter or digit"
        )));
    }
    if let Some(port) = port
        && !(port.bytes().all(|b| b.is_ascii_digit()) && matches!(port.parse::<u16>(), Ok(1..)))
    {
        return Err(malformed(format!("the port `{port}` of the domain is from 1 to 65535")));
    }
    Ok(())
}

fn is_domain_component(part: &str) -> bool {
    let bytes = part.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

/// The path after the domain: components of lowercase letters and
/// digits, joined by one `.`, one or two `_`, or any number of `-`,
/// separated by `/`.
fn check_path(path: &str) -> Result<(), Fault> {
    if path.len() > PATH_MAX {
        return Err(malformed(format!("its path is at most {PATH_MAX} characters")));
    }
    match path.split('/').find(|component| !is_path_component(component)) {
        Some(component) => Err(malformed(format!(
            "`{component}` in its path is not a name: lowercase letters and digits, joined by \
             `.`, `_`, `__` or `-`, never at its start or end"
        ))),
        None => Ok(()),
    }
}

fn is_path_component(component: &str) -> bool {
    let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let (Some(first), Some(last)) = (component.chars().next(), component.chars().next_back())
    else {
        return false;
    };
    word(first)
        && word(last)
        && component.split(word).filter(|separator| !separator.is_empty()).all(|separator| {
            matches!(separator, "." | "_" | "__") || separator.bytes().all(|b| b == b'-')
        })
}

/// A tag: a letter, digit or `_`, then up to 127 of those, `.` and `-`.
fn check_tag(tag: &str) -> Result<(), Fault> {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = tag.as_bytes();
    let fits = bytes.first().is_some_and(|b| word(*b))
        && bytes.len() <= TAG_MAX
        && bytes.iter().all(|b| word(*b) || *b == b'.' || *b == b'-');
    if fits {
        Ok(())
    } else {
        Err(malformed(format!(
            "the tag `{tag}` is 1 to {TAG_MAX} letters, digits, `_`, `.` and `-`, starting with a \
             letter, a digit or `_`"
        )))
    }
}

/// A digest: `sha256:` and 64 lowercase hex digits.
fn check_digest(digest: &str) -> Result<(), Fault> {
    let hex = digest.strip_prefix("sha256:");
    let fits = hex.is_some_and(|hex| {
        hex.len() == DIGEST_HEX
            && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    });
    if fits {
        Ok(())
    } else {
        Err(malformed(format!(
            "the digest `{digest}` is `sha256:` and {DIGEST_HEX} lowercase hex digits"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "sha256:6c3c624b58dbbcd3c0dd82b4c53f04194d1247c6eebdaab7c610cf7d66709b3b";

    #[test]
    fn references_in_full_are_taken() {
        // From the distribution project's reference tests.
        for reference in [
            "test.com/repo:1",
            "test:5000/repo:1",
            "test:5000/repo:tag",
            "test.com/repo:tag",
            "sub-dom1.foo.com/bar/baz/quux:1",
            "sub-dom1.foo.com/bar/baz/quux:some-long-tag",
            "b.gcr.io/test.example.com/my-app:test.example.com",
            "xn--n3h.com/myimage:xn--n3h.com",
            "registry.example/a__b/c-d/e.f:1.2_3-4",
            "localhost/foo:1",
            "localhost:5000/foo:tag",
            "[::1]:5000/foo:1",
            "[2001:db8::1]/foo:1",
            "10.0.0.1:5000/foo:1",
            "docker.io/library/nginx:1.29.3",
            "ghcr.io/owner/app@sha256:6c3c624b58dbbcd3c0dd82b4c53f04194d1247c6eebdaab7c610cf7d66709b3b",
            "test:5000/repo:tag@sha256:6c3c624b58dbbcd3c0dd82b4c53f04194d1247c6eebdaab7c610cf7d66709b3b",
        ] {
            assert_eq!(check(reference), Ok(()), "{reference}");
        }
    }

    #[test]
    fn a_reference_without_a_tag_or_a_digest_is_refused() {
        // Podman would take `latest`, a tag that moves.
        for reference in [
            "test.com/repo",
            "test:5000/repo",
            "sub-dom1.foo.com/bar/baz/quux",
            "localhost/foo",
            "[::1]:5000/foo",
            "10.0.0.1:5000/foo",
            "docker.io/library/nginx",
        ] {
            assert_eq!(check(reference), Err(Fault::NoTag), "{reference}");
        }
        // A tag or a digest, alone or together, is enough.
        assert_eq!(check("test.com/repo:1"), Ok(()));
        assert_eq!(check(&format!("test.com/repo@{DIGEST}")), Ok(()));
    }

    #[test]
    fn a_domain_that_is_a_transport_s_name_is_refused() {
        // Podman reads `dir:1/x` as the directory transport and a path.
        let refused = |reference: &str| match check(reference) {
            Err(Fault::Malformed(why)) => why.contains("starts the name of a transport"),
            _ => false,
        };
        for transport in TRANSPORTS {
            assert!(refused(&format!("{transport}:1/x:tag")), "{transport}");
            assert!(refused(&format!("{transport}:65535/a/b@{DIGEST}")), "{transport}");
        }
        for reference in ["docker-archive:1/x", "oci-archive:5/a", "dir:1/x", "docker:5000/x"] {
            assert!(refused(&format!("{reference}:tag")), "{reference}");
        }
        // A registry whose name only starts like one is a registry.
        for reference in ["dir.example:1/x:tag", "docker.io:5000/x:tag", "mydir:1/x:tag"] {
            assert_eq!(check(reference), Ok(()), "{reference}");
        }
    }

    #[test]
    fn a_name_without_a_registry_is_short() {
        for reference in [
            "nginx",
            "nginx:1.29",
            "test.com",
            "test.com:tag",
            "test.com:5000",
            "foo_bar.com:8080",
            "foo/foo_bar.com:8080",
            "library/nginx",
            "owner/app:tag",
            "lowercase:Uppercase",
            "app@sha256:6c3c624b58dbbcd3c0dd82b4c53f04194d1247c6eebdaab7c610cf7d66709b3b",
        ] {
            assert_eq!(check(reference), Err(Fault::ShortName), "{reference}");
        }
        // An uppercase first part is a domain by the grammar's rule, and so
        // not short.
        assert!(!matches!(check("Foo/bar"), Err(Fault::ShortName)));
    }

    #[test]
    fn what_breaks_the_grammar_is_refused() {
        let broken = |reference: &str| matches!(check(reference), Err(Fault::Malformed(_)));
        for reference in [
            "",
            "test.com/repo:",
            "test.com/:tag",
            "test.com/repo:-tag",
            "test.com/repo:.tag",
            "test.com/repo:two:colons",
            "test.com/Uppercase/lowerpath:tag",
            "test:5000/Uppercase/lowerpath:tag",
            "test.com/repo name",
            "test.com//repo",
            "test.com/repo/",
            "test.com/-repo",
            "test.com/repo-",
            "test.com/a..b",
            "test.com/a._b",
            "test.com/a-.b",
            "test.com/a___b",
            "test.com/a/./b",
            "-foo.com/repo",
            "foo-.com/repo",
            "foo..com/repo",
            "foo.com:/repo",
            "foo_bar.com:8080/x",
            "foo.com:0/repo",
            "foo.com:65536/repo",
            "foo.com:80a/repo",
            "foo.com:+80/repo",
            "[::1/repo",
            "[::g]/repo",
            "[::1]x/repo",
            "test.com/repo@sha256:abc",
            "test.com/repo@sha256:6C3C624B58DBBCD3C0DD82B4C53F04194D1247C6EEBDAAB7C610CF7D66709B3B",
            "test.com/repo@md5:6c3c624b58dbbcd3c0dd82b4c53f04194d1247c6eebdaab7c610cf7d66709b3b",
            "test.com/repo@",
            "test.com/repo@@sha256:6c3c624b58dbbcd3c0dd82b4c53f04194d1247c6eebdaab7c610cf7d66709b3b",
        ] {
            assert!(broken(reference), "{reference}");
        }
    }

    #[test]
    fn the_longest_tag_and_path_are_the_limits() {
        let tag = |len: usize| format!("test.com/repo:{}", "a".repeat(len));
        assert_eq!(check(&tag(TAG_MAX)), Ok(()));
        assert!(check(&tag(TAG_MAX + 1)).is_err());
        let path = |len: usize| format!("test.com/{}:1", "a".repeat(len));
        assert_eq!(check(&path(PATH_MAX)), Ok(()));
        assert!(matches!(check(&path(PATH_MAX + 1)), Err(Fault::Malformed(_))));
        assert_eq!(check(&format!("test.com/repo@{DIGEST}")), Ok(()));
    }
}
