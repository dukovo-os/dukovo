// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The short names of the images people develop in; any other image is
//! named in full.

use crate::containers::rules::check_image;
use crate::util::Fail;

/// The image of a devbox made without `--image`.
pub(super) const DEFAULT: &str = "ubuntu";

const SHORT_NAMES: &[(&str, &str)] = &[
    ("alpine", "docker.io/library/alpine:3.22"),
    ("arch", "quay.io/toolbx/arch-toolbox:latest"),
    ("debian", "docker.io/library/debian:13"),
    ("fedora", "registry.fedoraproject.org/fedora-toolbox:43"),
    ("ubuntu", "quay.io/toolbx/ubuntu-toolbox:24.04"),
];

/// The full reference for `image`, a short name or a full reference.
///
/// # Errors
///
/// CTR-104 for anything else.
pub(super) fn reference(image: &str) -> Result<String, Fail> {
    if let Some((_, full)) = SHORT_NAMES.iter().find(|(short, _)| *short == image) {
        return Ok((*full).to_string());
    }
    check_image(image, false)?;
    Ok(image.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_short_name_stands_for_a_full_reference() {
        assert_eq!(reference("alpine").unwrap(), "docker.io/library/alpine:3.22");
        assert_eq!(reference("arch").unwrap(), "quay.io/toolbx/arch-toolbox:latest");
        assert_eq!(reference("debian").unwrap(), "docker.io/library/debian:13");
        assert_eq!(reference(DEFAULT).unwrap(), "quay.io/toolbx/ubuntu-toolbox:24.04");
        for (_, full) in SHORT_NAMES {
            assert!(check_image(full, false).is_ok(), "{full}");
        }
    }

    #[test]
    fn a_full_reference_is_taken_as_it_is() {
        let full = "localhost/dev:1";
        assert_eq!(reference(full).unwrap(), full);
        assert!(reference("ubuntu:24.04").is_err());
        assert!(reference("--privileged").is_err());
    }
}
