// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `eject NAME` on sessiond's socket (ADR 1209): only a volume of
//! volumed(8)'s list, which authd(8) then unmounts.

/// Whether `list`, the text of volumed's file, has the volume `name`.
fn has(list: &str, name: &str) -> bool {
    volumes::read(list).is_ok_and(|volumes| volumes.iter().any(|volume| volume.name == name))
}

/// Whether volumed lists the volume `name`.
pub fn is_listed(name: &str) -> bool {
    std::fs::read_to_string(volumes::PATH).is_ok_and(|list| has(&list, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_volume_of_the_list_is_ejected() {
        let list = r#"[{"name":"HOLIDAY","kind":"usb"}]"#;
        assert!(has(list, "HOLIDAY"));
        assert!(!has(list, "DATA"));
        assert!(!has("", "HOLIDAY"));
    }
}
