// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where in an app's program a refused call was made: the return addresses
//! on the stack the trace copied, found as reports of crashes find them
//! (`reportd::unwind`, ADR 0531).
//!
//! The work is done here, in the runner, outside the sandbox: the app
//! never holds what is needed for it, and pays only for the copy of its
//! stack. The stack is the app's own memory and can hold anything, so it
//! is read as a crashed program's is, with every address looked up and
//! every step checked to go up the stack.
//!
//! Of the files the app has mapped to run, the program is read, which the
//! runner holds open, and the system's own ([`SYSTEM`]). A path in any other
//! folder is the app's word: in its view another file may be there than in
//! the runner's, or one that the app wrote to be read here.

use std::fs::File;

use dkv::develop::FRAMES_MOST;

use crate::reportd::record::{Mapping, Record};
use crate::reportd::unwind::{self, Files};

/// The folder of the system's files, which an app's view has as they are and
/// cannot change: the C library is in it.
const SYSTEM: &str = "/system/";

/// The program an app runs.
pub(super) struct Program {
    /// Its path in the sandbox's view.
    path: String,
    /// The end of any path it is opened by: its path in its bundle, after
    /// a slash.
    tail: String,
    /// The program itself, until it is read for its first refusal.
    file: Option<File>,
    files: Files,
}

/// What a refused call's stack says.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Caller {
    /// The return addresses in the program, innermost first, as addresses
    /// of its file.
    pub(super) frames: Vec<u64>,
    /// The functions the call went through, as far as the program and its
    /// libraries name them: the C library is a part of most programs.
    pub(super) through: Vec<String>,
}

impl Program {
    /// The program open as `file`, whose path in the view is `path`, in
    /// the bundle's folder `folder`.
    pub(super) fn new(path: &str, folder: &str, file: File) -> Program {
        let tail = path.strip_prefix(folder).unwrap_or(path).to_string();
        Program { path: path.into(), tail, file: Some(file), files: Files::default() }
    }

    /// What `caller`, the last part of a record of the trace, says: nothing
    /// for a record without one, or one that does not read.
    pub(super) fn caller(&mut self, caller: &[u8]) -> Caller {
        if caller.is_empty() {
            return Caller::default();
        }
        let Ok(mut record) = Record::of_caller(caller) else { return Caller::default() };
        if let Some(file) = self.file.take() {
            let (files, read) = Files::holding(self.path.clone(), file);
            self.files = files;
            if let Err(why) = read {
                eprintln!("bundle: {}: no places in the code: {why}", self.path);
            }
        }
        name_files(&mut record.mappings, &self.path, &self.tail);
        let mut found = Caller::default();
        for frame in unwind::trace(&record, &mut self.files) {
            if let Some(place) = frame.file.filter(|place| place.path == self.path) {
                found.frames.extend(self.files.address_of(&place.path, place.offset));
            }
            found.through.extend(frame.function.map(|(name, _)| name));
        }
        found.frames.truncate(FRAMES_MOST);
        found
    }
}

/// Gives each of `mappings`, a process's, the path of a file that may be
/// read for it, or none: the program's own, `path`, whose every path ends in
/// `tail`, and those of the system's files.
pub(in crate::bundles) fn name_files(mappings: &mut [Mapping], path: &str, tail: &str) {
    // The kernel names a file by the path it was opened by, which for the
    // program is one of the runner's own, and none when it is long.
    for mapping in mappings {
        if mapping.path.as_ref().is_none_or(|path| path.ends_with(tail)) {
            mapping.path = Some(path.to_string());
        }
        mapping.path.take_if(|named| named != path && !named.starts_with(SYSTEM));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reportd::record::encode_caller;
    use crate::reportd::unwind::here;

    #[inline(never)]
    fn caller_of_it() -> Record {
        let record = here::stack();
        assert!(!record.stack.is_empty());
        record
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn a_recorded_stack_gives_the_programs_own_addresses_innermost_first() {
        let mut record = caller_of_it();
        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_str().unwrap();
        let name = exe.rsplit('/').next().unwrap();
        let folder = "/users/alex/applications/notes-dev";
        let path = format!("{folder}/{name}");
        let mut program = Program::new(&path, folder, File::open(exe).unwrap());
        // The program is known by the end of its path, and by none at all,
        // wherever it lies outside the sandbox.
        for cut in [false, true] {
            if cut {
                let own = record.mappings.iter_mut();
                own.filter(|m| m.path.as_deref() == Some(exe)).for_each(|m| m.path = None);
            }
            let found = program.caller(&encode_caller(&record));
            let names: Vec<String> =
                found.frames.iter().take(3).map(|&at| here::named(at)).collect();
            assert!(names[0].ends_with("here::stack"), "{names:?}");
            assert!(names[1].ends_with("caller_of_it"), "{names:?}");
            assert!(names[2].contains("a_recorded_stack"), "{names:?}");
            assert!(found.frames.len() <= FRAMES_MOST);
            assert!(found.through[1].ends_with("caller_of_it"), "{:?}", found.through);
        }
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn a_file_the_app_names_is_not_opened() {
        // This program's functions have names where it lies, and that is no
        // folder of the system's.
        let record = caller_of_it();
        let mut program = Program::new("/a/program", "/a", File::open("/dev/null").unwrap());
        assert_eq!(program.caller(&encode_caller(&record)), Caller::default());
        let mut files = Files::default();
        assert!(unwind::trace(&record, &mut files).iter().any(|frame| frame.function.is_some()));
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn a_stack_that_holds_anything_gives_no_more_than_it_can() {
        // The C library stands for the program: this one takes long to read.
        let mut record = caller_of_it();
        let library = record
            .mappings
            .iter_mut()
            .find(|m| m.path.as_deref().is_some_and(|path| path.contains("/libc.so")));
        let library = library.unwrap();
        record.pc = library.start + 0x100;
        let file = File::open(library.path.take().unwrap()).unwrap();
        let mut program = Program::new("/a/program", "/a", file);
        assert_eq!(program.caller(&[]), Caller::default());
        assert_eq!(program.caller(&[7; 40]), Caller::default());
        // Every word leads back to one place in the program.
        let pc = record.pc.to_le_bytes();
        record.stack.as_chunks_mut::<8>().0.fill(pc);
        let frames = program.caller(&encode_caller(&record)).frames;
        assert!((1..=FRAMES_MOST).contains(&frames.len()), "{}", frames.len());
        // The registers lead nowhere.
        record.sp = u64::MAX - 7;
        record.fp = u64::MAX;
        assert!(program.caller(&encode_caller(&record)).frames.len() <= 1);
    }
}
