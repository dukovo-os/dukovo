// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `secureboot` says when the firmware is not in setup mode: the
//! menus of the common makers that put it there (ADR 0967). `enroll`
//! prints [`setup_mode_help`] when it refuses, and `status` points to it.

/// Each maker's menu to the firmware's setup mode, as its own menus name
/// the steps: where to go, then what to choose.
const MAKERS: [(&str, &str); 3] = [
    ("Dell", "Secure Boot, Expert Key Management, Delete PK (\"Delete All Keys\" is not needed)"),
    ("Lenovo", "Security, Secure Boot, Reset to Setup Mode"),
    ("HP", "Advanced, Secure Boot Configuration, Clear Secure Boot Keys"),
];

/// How to put the firmware in setup mode, in a paragraph and a table of
/// the makers' menus, and that a machine may be installed with Secure
/// Boot off.
#[must_use]
pub fn setup_mode_help() -> String {
    let mut text = String::from(
        "The firmware must be in setup mode, in which it holds no platform key. Open its setup \
         menu at power-on and clear the platform key:\n",
    );
    for (maker, menu) in MAKERS {
        text.push_str(&format!("  {maker}: {menu}\n"));
    }
    text.push_str(
        "Other makers name the step \"Delete PK\", \"Clear Secure Boot keys\" or \"Setup mode\"; \
         the firmware's own help says which.\nInstalling and running Dukovo with Secure Boot off \
         is fine: the system starts the same, and only the firmware's check of what it starts \
         and the kernel's lockdown are missing.\n",
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_maker_has_its_menu_and_secure_boot_off_is_said_to_be_fine() {
        let help = setup_mode_help();
        for maker in ["Dell", "Lenovo", "HP"] {
            assert!(help.contains(&format!("  {maker}: ")), "{help}");
        }
        assert!(help.contains("Reset to Setup Mode") && help.contains("Delete PK"));
        assert!(help.contains("Clear Secure Boot Keys"));
        assert!(help.contains("with Secure Boot off is fine"));
    }
}
