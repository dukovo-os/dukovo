// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a derive knows of the app, written where `dukovo` reads it from the
//! built program without running it: the `.dukovo.facts` section, which no
//! run loads, so it costs the app nothing but its few bytes on disk.
//!
//! Each line is a record with tabs between its parts: `dukui` and its
//! version, `command` with the package and the command's ID, `stored` with a
//! model's name and the version of its form, or `offers` with the package,
//! a part of what the app offers AI clients and a hash of how the code
//! declares it. `app_build::facts` reads them.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};

/// The DukUI version of the program the record is in.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The tokens that put `records`, lines without the version's, into the
/// section. `unique` names the module they are in, which nothing else in the
/// scope of the derived type has.
pub(crate) fn section(unique: &str, records: &[String]) -> TokenStream {
    if records.is_empty() {
        return TokenStream::new();
    }
    let mut lines = format!("dukui\t{VERSION}\n");
    records.iter().for_each(|record| lines.push_str(&format!("{record}\n")));
    let bytes: Vec<String> = lines.bytes().map(|byte| byte.to_string()).collect();
    // As numbers, since braces and quotes would mean something in the
    // assembler's template.
    let bytes = Literal::string(&format!(".byte {}", bytes.join(",")));
    let module = format_ident!("__dukui_facts_{unique}");
    quote! {
        // The sections of ELF files, which is what Dukovo runs. A module
        // holds the assembly, as a `const` block takes none.
        #[cfg(all(unix, not(target_vendor = "apple")))]
        #[allow(non_snake_case)]
        mod #module {
            // The module can be an object file of its own, and of a library
            // the linker takes only the files that something asks for: the
            // compiler has it ask for each `#[used]` static. It is empty, so
            // it takes no room in the app.
            #[used]
            static LINKED: [u8; 0] = [];
            ::core::arch::global_asm!(
                ".pushsection .dukovo.facts,\"\",%progbits",
                #bytes,
                ".popsection",
            );
        }
    }
}

/// The record of a command `id` of the package being compiled; none when
/// that is DukUI itself, whose own commands are not the app's.
pub(crate) fn command(package: &str, id: &str) -> Option<String> {
    (package != "dukui").then(|| format!("command\t{package}\t{id}"))
}

/// The record that says how the package being compiled declares `what`, a
/// part of what the app offers AI clients: a hash of `declared`, the tokens
/// that the commands folder is written from. `dukovo` sees by it that the
/// folder is of an older declaration. None in DukUI itself.
pub(crate) fn offers(package: &str, what: &str, declared: &TokenStream) -> Option<String> {
    // FNV-1a: it tells two declarations of one app apart, and nobody gains
    // by two that are taken for the same.
    let hash = declared.to_string().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    (package != "dukui").then(|| format!("offers\t{package}\t{what}\t{hash:016x}"))
}

/// [`section`] with the record of [`offers`] for `what`, which `name` stands
/// for in the code.
pub(crate) fn offered(what: &str, name: &syn::Ident, declared: &TokenStream) -> TokenStream {
    let records: Vec<String> =
        offers(&package(), &format!("{what} {name}"), declared).into_iter().collect();
    section(&format!("{what}_{name}"), &records)
}

/// The package being compiled.
pub(crate) fn package() -> String {
    std::env::var("CARGO_PKG_NAME").unwrap_or_default()
}

/// The record of a model that is stored under `name` in its form `version`.
pub(crate) fn stored(name: &str, version: u32) -> String {
    format!("stored\t{name}\t{version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes_of(records: &[String]) -> String {
        let code = section("test", records).to_string();
        let at = code.find(".byte ").unwrap() + ".byte ".len();
        let numbers = &code[at..at + code[at..].find('"').unwrap()];
        let bytes: Vec<u8> = numbers.split(',').map(|n| n.parse().unwrap()).collect();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn records_are_lines_after_the_versions_in_a_section_no_run_loads() {
        let records = [command("notes", "note.new").unwrap(), stored("prefs", 3)];
        assert_eq!(
            bytes_of(&records),
            format!("dukui\t{VERSION}\ncommand\tnotes\tnote.new\nstored\tprefs\t3\n")
        );
        let code = section("test", &records).to_string();
        assert!(code.contains("mod __dukui_facts_test"), "{code}");
        assert!(code.contains(".dukovo.facts") && code.contains("%progbits"), "{code}");
    }

    #[test]
    fn a_library_keeps_its_records_when_it_is_linked() {
        let code = section("test", &[stored("prefs", 3)]).to_string();
        assert!(code.contains("# [used] static LINKED : [u8 ; 0] = [] ;"), "{code}");
    }

    #[test]
    fn another_declaration_of_what_the_app_offers_has_another_record() {
        let record = |text: &str| {
            let declared: TokenStream = text.parse().unwrap();
            offers("notes", "commands note", &declared).unwrap()
        };
        let one = record("/// Adds a note.\nNew");
        assert!(one.starts_with("offers\tnotes\tcommands note\t"), "{one}");
        assert_eq!(one, record("/// Adds a note.\n  New"));
        assert_ne!(one, record("/// Adds an empty note.\nNew"));
    }

    #[test]
    fn nothing_is_written_of_dukuis_own_commands_or_of_nothing() {
        assert_eq!(command("dukui", "edit.undo"), None);
        assert_eq!(offers("dukui", "commands edit", &TokenStream::new()), None);
        assert!(section("test", &[]).is_empty());
    }
}
