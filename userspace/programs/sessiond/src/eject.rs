// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `eject NAME` on sessiond's socket (ADR 1209): only a drive of
//! volumed(8)'s list that a person carries, which authd(8) then unmounts.

use file_work::drives::{List, PATH};

/// Whether `list`, the text of volumed's file, has a drive to carry that is
/// called `name`.
fn has(list: &str, name: &str) -> bool {
    List::read(list).is_ok_and(|list| list.carried().any(|drive| drive.called() == name))
}

/// Whether volumed lists the drive `name` as one to carry.
pub fn is_listed(name: &str) -> bool {
    std::fs::read_to_string(PATH).is_ok_and(|list| has(&list, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_person_carries_is_ejected() {
        let drive = |name: &str, kind: &str| {
            format!(
                r#"{{"name":"{name}","device":"sdb1","place":"/volumes/{name}","kind":"{kind}","state":"open","size":1,"whose":"files"}}"#
            )
        };
        let drives = [drive("HOLIDAY", "usb"), drive("DATA", "inside")].join(",");
        let list = &format!(r#"{{"drives":[{drives}]}}"#);
        assert!(has(list, "HOLIDAY"));
        assert!(!has(list, "DATA"));
        assert!(!has(list, "OTHER"));
        assert!(!has("", "HOLIDAY"));
    }
}
