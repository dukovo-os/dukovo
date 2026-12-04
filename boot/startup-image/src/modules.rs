// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `.modules` section: the kernel and the modules a startup image loads,
//! each named by the SHA-256 of its file (ADR 0961).
//!
//! The text is one line for the kernel, which comes first, and at most 8 lines
//! for modules, loaded in order:
//!
//! ```text
//! kernel <sha256> <name>
//! module <word> <sha256> <name>
//! ```
//!
//! `<word>` is what the kernel finds a module by on its Multiboot2 command
//! line (`bootfs`, `usertests`, `microcode`). The hash always comes from here,
//! so the stub can read the file from a path the boot manager's request names
//! (Rescue's archive is not beside its image) and still check it. `ob`
//! writes the section; the stub reads it, and a rule it breaks is refused at
//! both ends, with the number of the line.
//!
//! The format is a promise of the system (dukovo-start(5)).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::hash;

/// Most `module` lines a `.modules` section holds.
pub const MAX_MODULES: usize = 8;

/// Longest module word, in bytes.
pub const MAX_WORD_LEN: usize = 16;

/// Longest file name, in bytes.
pub const MAX_NAME_LEN: usize = 128;

/// A file a startup image names: its hash, and its path relative to the
/// folder the image is in, `/`-separated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRef {
    /// SHA-256 of the file.
    pub sha256: [u8; 32],
    /// The file's path.
    pub name: String,
}

/// A module the kernel finds by `word`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// What the kernel finds the module by.
    pub word: String,
    /// The module's file.
    pub file: FileRef,
}

/// The contents of `.modules`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modules {
    /// The kernel.
    pub kernel: FileRef,
    /// The modules, in the order they are loaded.
    pub modules: Vec<Module>,
}

/// Why `.modules` could not be read or written. Line numbers count from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModulesError {
    /// The section is not UTF-8 text.
    NotUtf8,
    /// There is no `kernel` line.
    NoKernel,
    /// The first line is a `module` line: the kernel comes first.
    KernelNotFirst,
    /// A second `kernel` line.
    TwoKernels,
    /// More than [`MAX_MODULES`] `module` lines.
    TooManyModules,
    /// A line that is empty, starts with another word or has the wrong number
    /// of fields.
    BadLine(usize),
    /// A hash that is not 64 lowercase hex digits.
    BadHash(usize),
    /// A word that is not 1 to 16 characters of `a` to `z`, `0` to `9` and
    /// `-`.
    BadWord(usize),
    /// A name that is empty, longer than 128 bytes, begins with `/`, or has a
    /// part that is empty, `.` or `..` or holds a character other than
    /// `A` to `Z`, `a` to `z`, `0` to `9`, `.`, `_` and `-`.
    BadName(usize),
}

impl fmt::Display for ModulesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModulesError::NotUtf8 => f.write_str(".modules is not UTF-8 text"),
            ModulesError::NoKernel => f.write_str(".modules has no kernel line"),
            ModulesError::KernelNotFirst => {
                f.write_str(".modules does not start with its kernel line")
            }
            ModulesError::TwoKernels => f.write_str(".modules has two kernel lines"),
            ModulesError::TooManyModules => {
                write!(f, ".modules has more than {MAX_MODULES} modules")
            }
            ModulesError::BadLine(line) => {
                write!(f, ".modules line {line} is not a kernel or module line")
            }
            ModulesError::BadHash(line) => {
                write!(f, ".modules line {line} has a hash that is not 64 lowercase hex digits")
            }
            ModulesError::BadWord(line) => write!(
                f,
                ".modules line {line} has a word that is not 1 to {MAX_WORD_LEN} of a-z, 0-9 and -"
            ),
            ModulesError::BadName(line) => write!(
                f,
                ".modules line {line} has a file name that is not a relative path of at most \
                 {MAX_NAME_LEN} bytes in A-Z, a-z, 0-9, . _ - with no empty, . or .. part"
            ),
        }
    }
}

impl core::error::Error for ModulesError {}

fn valid_word(word: &str) -> bool {
    (1..=MAX_WORD_LEN).contains(&word.len())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn valid_name(name: &str) -> bool {
    let valid_part = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    name.len() <= MAX_NAME_LEN && name.split('/').all(valid_part)
}

/// Reads the bytes of a `.modules` section.
///
/// # Errors
///
/// [`ModulesError`] for the first rule the text breaks.
pub fn parse(bytes: &[u8]) -> Result<Modules, ModulesError> {
    let text = core::str::from_utf8(bytes).map_err(|_| ModulesError::NotUtf8)?;
    let mut kernel = None;
    let mut modules = Vec::new();
    for (index, line) in text.split_terminator('\n').enumerate() {
        let number = index + 1;
        let fields: Vec<&str> = line.split(' ').collect();
        match (fields.as_slice(), index) {
            (["kernel", hash, name], 0) => kernel = Some(file_ref(hash, name, number)?),
            (["kernel", ..], 0) => return Err(ModulesError::BadLine(number)),
            (["kernel", ..], _) => return Err(ModulesError::TwoKernels),
            (["module", ..], 0) => return Err(ModulesError::KernelNotFirst),
            (["module", word, hash, name], _) => {
                if modules.len() == MAX_MODULES {
                    return Err(ModulesError::TooManyModules);
                }
                if !valid_word(word) {
                    return Err(ModulesError::BadWord(number));
                }
                modules.push(Module { word: (*word).into(), file: file_ref(hash, name, number)? });
            }
            _ => return Err(ModulesError::BadLine(number)),
        }
    }
    Ok(Modules { kernel: kernel.ok_or(ModulesError::NoKernel)?, modules })
}

fn file_ref(hash: &str, name: &str, line: usize) -> Result<FileRef, ModulesError> {
    let sha256 = hash::from_hex(hash).ok_or(ModulesError::BadHash(line))?;
    if !valid_name(name) {
        return Err(ModulesError::BadName(line));
    }
    Ok(FileRef { sha256, name: name.into() })
}

/// The text of a `.modules` section for `modules`.
///
/// # Errors
///
/// [`ModulesError`] for the rule `modules` breaks: more than [`MAX_MODULES`]
/// modules, a word or a name [`parse`] would refuse.
pub fn write(modules: &Modules) -> Result<String, ModulesError> {
    if modules.modules.len() > MAX_MODULES {
        return Err(ModulesError::TooManyModules);
    }
    if !valid_name(&modules.kernel.name) {
        return Err(ModulesError::BadName(1));
    }
    let mut text =
        format!("kernel {} {}\n", hash::to_hex(&modules.kernel.sha256), modules.kernel.name);
    for (index, module) in modules.modules.iter().enumerate() {
        let line = index + 2;
        if !valid_word(&module.word) {
            return Err(ModulesError::BadWord(line));
        }
        if !valid_name(&module.file.name) {
            return Err(ModulesError::BadName(line));
        }
        text.push_str(&format!(
            "module {} {} {}\n",
            module.word,
            hash::to_hex(&module.file.sha256),
            module.file.name
        ));
    }
    Ok(text)
}

/// Why [`with_hash`] could not name a module anew.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameError {
    /// The image is not an unsigned PE file with a `.modules` section.
    Pe(crate::pe::PeError),
    /// Its `.modules` breaks a rule of the format.
    Modules(ModulesError),
    /// Its `.modules` has no module of the word.
    NoModule,
}

impl fmt::Display for RenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameError::Pe(error) => error.fmt(f),
            RenameError::Modules(error) => error.fmt(f),
            RenameError::NoModule => f.write_str(".modules names no module of that word"),
        }
    }
}

impl core::error::Error for RenameError {}

/// `image`, an unsigned startup image, naming the file of its module
/// `word` by `sha256`: `.modules` is written again with only that hash
/// changed, which keeps its length, so nothing else in the image moves.
/// `ob release sign` names Rescue's archive so (ADR 0966): the archive
/// holds the boot manager, whose signature changes its hash.
///
/// # Errors
///
/// [`RenameError`] when the image is signed, has no `.modules` or no
/// module of `word`, or its `.modules` breaks a rule of the format.
pub fn with_hash(image: &[u8], word: &str, sha256: &[u8; 32]) -> Result<Vec<u8>, RenameError> {
    use crate::pe::{self, Layout};
    let sections = pe::sections(image, Layout::File).map_err(RenameError::Pe)?;
    let section = sections
        .get(".modules")
        .ok_or(RenameError::Pe(pe::PeError::Damaged("the image has no .modules section")))?;
    let mut modules = parse(section.data).map_err(RenameError::Modules)?;
    let module = modules
        .modules
        .iter_mut()
        .find(|module| module.word == word)
        .ok_or(RenameError::NoModule)?;
    module.file.sha256 = *sha256;
    let text = write(&modules).map_err(RenameError::Modules)?;
    pe::with_section_bytes(image, ".modules", text.as_bytes()).map_err(RenameError::Pe)
}

#[cfg(test)]
mod tests;
