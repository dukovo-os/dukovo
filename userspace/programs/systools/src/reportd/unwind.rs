// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A crash record's stack trace (ADR 0531): its return addresses, found
//! from the program counter, stack pointer and frame pointer the record
//! holds and the copy of the stack it holds, with each program's call
//! frame information (`.eh_frame`) and, where an address has none, the
//! chain of frame pointers; then each address named from the names packed
//! in the file, as the system's own programs have them (ADR 1359), or else
//! from its symbol tables (`.symtab` and `.dynsym`), as far as it has any.
//!
//! Only addresses and names come out: the stack's bytes are read here and
//! nowhere else, and go with the record. The files are read from the
//! disk by the paths the kernel gave, and each is checked to be an ELF
//! file whose segments hold the mapped offsets; a file that changed since
//! the crash gives wrong names at worst, never a wrong read.

use std::collections::HashMap;
use std::fs::File;
use std::sync::Arc;

use function_names::Function;
use gimli::{
    BaseAddresses, CfaRule, EhFrame, EhFrameHdr, EndianSlice, LittleEndian, ParsedEhFrameHdr,
    Register, RegisterRule, UnwindContext, UnwindSection,
};
use object::read::ReadCache;
use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol, SymbolKind};

use super::record::Record;

/// The most frames a trace has.
pub const FRAMES_MAX: usize = 64;
/// The largest file read for its unwinding and names: larger files are
/// named by offset only.
const FILE_MAX: u64 = 1024 * 1024 * 1024;
/// The most bytes read of a section with call frame information: many times
/// that of the largest programs.
const SECTION_MAX: u64 = 256 << 20;
/// The most bytes kept of the names of a file's functions, with their
/// places. A browser with all its symbols has half of it. A file can have a
/// symbol for every 24 of its bytes, all with one long name.
const NAMES_MAX: usize = 256 << 20;
/// How many files are kept read between crashes: each holds its call
/// frame information and its functions' names, megabytes for a large
/// program.
const FILES_KEPT: usize = 4;

/// x86-64's DWARF register numbers.
const RBP: Register = Register(6);
const RSP: Register = Register(7);
const RA: Register = Register(16);

/// A frame of a trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Where it is: the program counter for the first, the return
    /// address for each after.
    pub address: u64,
    /// The file it is in, and where in the file.
    pub file: Option<Place>,
    /// The function it is in, readable, and how far into it.
    pub function: Option<(String, u64)>,
}

/// Where an address is in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The file's path.
    pub path: String,
    /// The address's offset in the file.
    pub offset: u64,
    /// The file's build ID, in hex.
    pub build_id: Option<String>,
}

impl Frame {
    /// The frame as a line: `name+0x4c (path +0x5a2c1c, build 7be9…)`.
    pub fn line(&self) -> String {
        let function = match &self.function {
            Some((name, offset)) => format!("{name}+{offset:#x}"),
            None => format!("{:#x}", self.address),
        };
        match &self.file {
            Some(Place { path, offset, build_id: Some(id) }) => {
                format!("{function} ({path} +{offset:#x}, build {id})")
            }
            Some(Place { path, offset, build_id: None }) => {
                format!("{function} ({path} +{offset:#x})")
            }
            None => function,
        }
    }
}

/// The functions `symbols` name, by address, each once, up to the one whose
/// name would make them more than `most` bytes. A name is made readable only
/// when it is asked for: a few bytes of a symbol can stand for a megabyte of
/// a readable one.
fn functions_of<'a>(
    symbols: impl Iterator<Item = (u64, u64, &'a str)>,
    most: usize,
) -> Vec<Function> {
    let mut kept = 0;
    let functions = symbols
        .take_while(|(_, _, name)| {
            kept += name.len() + size_of::<Function>();
            kept <= most
        })
        .map(|(start, size, name)| (start, size, name.to_string()));
    function_names::sorted(functions.collect())
}

/// An ELF file, read for unwinding and naming.
struct Elf {
    /// Its loadable segments: virtual address, file offset and size in
    /// the file.
    segments: Vec<(u64, u64, u64)>,
    /// `.eh_frame`'s bytes and address, and `.eh_frame_hdr`'s.
    eh_frame: Option<(Vec<u8>, u64)>,
    eh_frame_hdr: Option<(Vec<u8>, u64)>,
    /// `.text`'s address, which call frame information may be relative to.
    text: u64,
    functions: Vec<Function>,
    build_id: Option<String>,
}

impl Elf {
    fn read(file: File) -> Result<Elf, String> {
        let len = file.metadata().map_err(|err| crate::util::strip_os_error(&err))?.len();
        if len > FILE_MAX {
            return Err(format!("larger than {} MiB", FILE_MAX >> 20));
        }
        // Only the parts asked for are read: the headers, two sections and
        // the symbol tables, not the code.
        let data = ReadCache::new(file);
        let elf = object::File::parse(&data).map_err(|err| format!("not an ELF file: {err}"))?;
        if elf.architecture() != object::Architecture::X86_64 {
            return Err("not a program for this machine".into());
        }
        let segments = elf
            .segments()
            .map(|s| {
                let (offset, size) = s.file_range();
                (s.address(), offset, size)
            })
            .collect();
        let section = |name: &str| {
            let section = elf.section_by_name(name).filter(|s| s.size() <= SECTION_MAX)?;
            Some((section.data().ok()?.to_vec(), section.address()))
        };
        let text = elf.section_by_name(".text").map_or(0, |s| s.address());
        let packed = section(function_names::SECTION)
            .and_then(|(bytes, _)| function_names::unpack(&bytes, NAMES_MAX));
        let functions = packed.unwrap_or_else(|| {
            let symbols = elf
                .symbols()
                .chain(elf.dynamic_symbols())
                .filter(|s| s.kind() == SymbolKind::Text && s.address() != 0)
                .filter_map(|s| Some((s.address(), s.size(), s.name().ok()?)));
            functions_of(symbols, NAMES_MAX)
        });
        let build_id = elf.build_id().ok().flatten().map(super::server::hex);
        Ok(Elf {
            segments,
            eh_frame: section(".eh_frame"),
            eh_frame_hdr: section(".eh_frame_hdr"),
            text,
            functions,
            build_id,
        })
    }

    /// The virtual address the file's `offset` is loaded at.
    fn address_of(&self, offset: u64) -> Option<u64> {
        self.segments.iter().find_map(|&(address, at, size)| {
            let within = offset.checked_sub(at).filter(|&within| within < size)?;
            address.checked_add(within)
        })
    }

    /// The function `address` is in, and how far into it.
    fn function(&self, address: u64) -> Option<(String, u64)> {
        let at = self.functions.partition_point(|f| f.0 <= address).checked_sub(1)?;
        let (start, size, name) = &self.functions[at];
        // A symbol of no size covers up to the next one.
        let end = if *size == 0 {
            self.functions.get(at + 1).map_or(u64::MAX, |f| f.0)
        } else {
            start.saturating_add(*size)
        };
        (address < end).then(|| (readable(name), address - start))
    }

    /// How a frame at `address` (in the file's addresses) leads to its
    /// caller; none where the file has no rule for it, or its rule is one
    /// this unwinder does not follow.
    fn rule(&self, address: u64) -> Option<Rule> {
        let (eh_frame, eh_address) = self.eh_frame.as_ref()?;
        let section = EhFrame::new(eh_frame, LittleEndian);
        let mut bases = BaseAddresses::default().set_eh_frame(*eh_address).set_text(self.text);
        let mut context = Box::new(UnwindContext::new());
        let row = match &self.eh_frame_hdr {
            Some((hdr, hdr_address)) => {
                bases = bases.set_eh_frame_hdr(*hdr_address);
                let parsed: ParsedEhFrameHdr<EndianSlice<'_, LittleEndian>> =
                    EhFrameHdr::new(hdr, LittleEndian).parse(&bases, 8).ok()?;
                let table = parsed.table()?;
                table
                    .unwind_info_for_address(
                        &section,
                        &bases,
                        &mut context,
                        address,
                        EhFrame::cie_from_offset,
                    )
                    .ok()?
                    .clone()
            }
            None => section
                .unwind_info_for_address(&bases, &mut context, address, EhFrame::cie_from_offset)
                .ok()?
                .clone(),
        };
        let (from_sp, up) = match row.cfa() {
            CfaRule::RegisterAndOffset { register: RSP, offset } => (true, *offset),
            CfaRule::RegisterAndOffset { register: RBP, offset } => (false, *offset),
            _ => return None,
        };
        let fp = match row.register(RBP) {
            RegisterRule::Undefined | RegisterRule::SameValue => SavedFp::Same,
            RegisterRule::Offset(offset) => SavedFp::At(offset),
            RegisterRule::ValOffset(offset) => SavedFp::Is(offset),
            _ => return None,
        };
        let RegisterRule::Offset(ra) = row.register(RA) else { return None };
        Some(Rule { from_sp, up, fp, ra })
    }
}

/// How a frame leads to its caller, as the file's call frame information
/// has it for a place in its code. It says where in the caller's stack what
/// is needed was saved, so it is the same for every call that is there.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// Whether the caller's stack pointer is told from the stack pointer,
    /// or else from the frame pointer.
    from_sp: bool,
    /// How far above it is.
    up: i64,
    fp: SavedFp,
    /// Where the return address is, from the caller's stack pointer.
    ra: i64,
}

/// Where the caller's frame pointer is.
#[derive(Clone, Copy, Debug)]
enum SavedFp {
    /// In its register still.
    Same,
    /// Saved so far from the caller's stack pointer.
    At(i64),
    /// So far from the caller's stack pointer itself.
    Is(i64),
}

impl Rule {
    /// The caller of a frame with the registers `sp` and `fp`, by the words
    /// of the stack that `word` gives; none where the return address is not
    /// among them. A frame pointer that is not is none, as only some frames
    /// need it.
    pub fn step(&self, sp: u64, fp: u64, word: impl Fn(u64) -> Option<u64>) -> Option<Step> {
        let base = if self.from_sp { sp } else { fp };
        let up = base.checked_add_signed(self.up)?;
        let ra = word(up.checked_add_signed(self.ra)?)?;
        let fp = match self.fp {
            SavedFp::Same => Some(fp),
            SavedFp::At(offset) => up.checked_add_signed(offset).and_then(word),
            SavedFp::Is(offset) => up.checked_add_signed(offset),
        };
        Some(Step { sp: up, fp: fp.unwrap_or(0), ra })
    }
}

/// What one step of the unwinding found: the caller's registers.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub sp: u64,
    pub fp: u64,
    /// Where it goes on, which is the return address.
    pub ra: u64,
}

/// The files read for earlier crashes, kept by path, size and time of
/// change, so that a program that crashes again is not read again, and
/// why the files that could not be read were not, each said once.
#[derive(Default)]
pub struct Files {
    /// A program its reader holds open, by the path its mappings are given:
    /// read once, and never by that path.
    held: Option<(String, Option<Arc<Elf>>)>,
    kept: HashMap<String, (u64, i64, Option<Arc<Elf>>)>,
    problems: Vec<String>,
    told: std::collections::HashSet<String>,
}

impl Files {
    /// None read yet, but `program`, which mappings of `path` are of,
    /// whatever is at that path here.
    ///
    /// # Errors
    ///
    /// Why it cannot be read: a trace then has its frames by its frame
    /// pointers alone, and no address of it.
    pub fn holding(path: String, program: File) -> (Files, Result<(), String>) {
        let (elf, read) = match Elf::read(program) {
            Ok(elf) => (Some(Arc::new(elf)), Ok(())),
            Err(why) => (None, Err(why)),
        };
        (Files { held: Some((path, elf)), ..Files::default() }, read)
    }

    /// The address the file at `path` gives what is at `offset` in it: a
    /// running program's with its load address taken off.
    pub fn address_of(&mut self, path: &str, offset: u64) -> Option<u64> {
        self.get(path)?.address_of(offset)
    }

    /// How a frame at `offset` in the file at `path` leads to its caller.
    pub fn rule(&mut self, path: &str, offset: u64) -> Option<Rule> {
        let elf = self.get(path)?;
        elf.rule(elf.address_of(offset)?)
    }

    /// The addresses of those of `frames`, a crash's, that are in the
    /// program at `path`, in its file's own terms, each as a return address
    /// is: past the instruction it is about. So the first frame's, which is
    /// at the instruction that crashed, has the next byte.
    pub fn addresses(&mut self, frames: &[Frame], path: Option<&str>) -> Vec<u64> {
        let addresses = frames.iter().enumerate().filter_map(|(n, frame)| {
            let place = frame.file.as_ref().filter(|place| Some(place.path.as_str()) == path)?;
            let address = self.address_of(&place.path, place.offset)?;
            address.checked_add(u64::from(n == 0))
        });
        addresses.collect()
    }

    /// Why files were not read, since the last time this was asked: each
    /// path once while reportd runs.
    pub fn problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    fn problem(&mut self, path: &str, why: &str) {
        if self.told.len() < 1024 && self.told.insert(path.to_string()) {
            self.problems.push(format!("{path}: {why}"));
        }
    }

    /// The file at `path`, read, if it is an ELF file for this machine.
    fn get(&mut self, path: &str) -> Option<Arc<Elf>> {
        use std::os::unix::fs::MetadataExt;
        if let Some((held, elf)) = &self.held
            && held == path
        {
            return elf.clone();
        }
        let meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(err) => {
                self.problem(path, &crate::util::strip_os_error(&err));
                return None;
            }
        };
        // A device or a pipe is never read: only a program's own file.
        if !meta.is_file() {
            self.problem(path, "not a regular file");
            return None;
        }
        let key = (meta.len(), meta.mtime());
        if let Some((len, mtime, elf)) = self.kept.get(path)
            && (*len, *mtime) == key
        {
            return elf.clone();
        }
        if self.kept.len() >= FILES_KEPT {
            self.kept.clear();
        }
        let read = File::open(path).map_err(|err| crate::util::strip_os_error(&err));
        let elf = match read.and_then(Elf::read) {
            Ok(elf) => Some(Arc::new(elf)),
            Err(why) => {
                self.problem(path, &why);
                None
            }
        };
        self.kept.insert(path.to_string(), (key.0, key.1, elf.clone()));
        elf
    }
}

/// The trace of `record`'s thread, at most [`FRAMES_MAX`] frames.
pub fn trace(record: &Record, files: &mut Files) -> Vec<Frame> {
    let mut frames = Vec::new();
    let word = |address| record.stack_word(address);
    let (mut pc, mut sp, mut fp) = (record.pc, record.sp, record.fp);
    // A jump or call to an address with nothing there: the caller's
    // return address is the word the call pushed.
    if record.mapping_of(pc).is_none()
        && let Some(ra) = record.stack_word(sp)
        && record.mapping_of(ra).is_some()
    {
        frames.push(name(record, files, pc, false));
        pc = ra;
        sp += 8;
    }
    while frames.len() < FRAMES_MAX {
        let caller = !frames.is_empty();
        frames.push(name(record, files, pc, caller));
        // A return address is past its call: the call is the byte before.
        let lookup = if caller { pc.saturating_sub(1) } else { pc };
        let step = located(record, files, lookup)
            .and_then(|(elf, address)| elf.rule(address)?.step(sp, fp, word))
            .or_else(|| by_frame_pointer(sp, fp, word));
        let Some(step) = step else { break };
        if step.ra == 0 || step.sp <= sp || record.mapping_of(step.ra).is_none() {
            break;
        }
        (pc, sp, fp) = (step.ra, step.sp, step.fp);
    }
    frames
}

/// The step the frame pointer chain gives: the caller's frame pointer
/// at `fp`, the return address above it. A word at `fp` that is not among
/// the stack's is no frame pointer, as code that keeps none has anything in
/// the register: the caller is known all the same, and has none.
pub fn by_frame_pointer(sp: u64, fp: u64, word: impl Fn(u64) -> Option<u64>) -> Option<Step> {
    if fp < sp {
        return None;
    }
    let ra = word(fp.checked_add(8)?)?;
    Some(Step { sp: fp.checked_add(16)?, fp: word(fp).unwrap_or(0), ra })
}

/// The file `address` is in, read, and the address in the file's own
/// addresses.
fn located(record: &Record, files: &mut Files, address: u64) -> Option<(Arc<Elf>, u64)> {
    let mapping = record.mapping_of(address)?;
    let elf = files.get(mapping.path.as_deref()?)?;
    let at = elf.address_of(mapping.offset + (address - mapping.start))?;
    Some((elf, at))
}

/// The frame at `address`: its file, offset and function, as far as they
/// are known. A caller's frame is named by the byte before its return
/// address, which is the call.
fn name(record: &Record, files: &mut Files, address: u64, caller: bool) -> Frame {
    let lookup = if caller { address.saturating_sub(1) } else { address };
    let Some(mapping) = record.mapping_of(lookup) else {
        return Frame { address, file: None, function: None };
    };
    let offset = mapping.offset + (address - mapping.start);
    let elf = mapping.path.as_deref().and_then(|path| files.get(path));
    let function = elf.as_ref().and_then(|elf| {
        let at = elf.address_of(mapping.offset + (lookup - mapping.start))?;
        let (name, into) = elf.function(at)?;
        Some((name, into + u64::from(caller)))
    });
    let file = mapping.path.clone().map(|path| Place {
        path,
        offset,
        build_id: elf.as_ref().and_then(|elf| elf.build_id.clone()),
    });
    Frame { address, file, function }
}

/// A symbol's name made readable: Rust's demangled without its hash, the
/// rest as they are.
fn readable(name: &str) -> String {
    format!("{:#}", rustc_demangle::demangle(name))
}

/// Stacks of this program's own, for tests here and of who else reads
/// one.
#[cfg(test)]
pub mod here {
    use std::fs::File;
    use std::os::unix::fs::FileExt;

    use object::{Object, ObjectSymbol};

    use crate::reportd::record::{Mapping, Record};

    /// The stack here, as the kernel copies one for a refused call: this
    /// program's registers and the memory above its stack pointer.
    #[inline(never)]
    pub fn stack() -> Record {
        let sysapi::process::Registers { pc, sp, fp } = sysapi::process::registers();
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let range = |line: &str| -> (u64, u64) {
            let (start, end) = line.split_once(' ').unwrap().0.split_once('-').unwrap();
            (u64::from_str_radix(start, 16).unwrap(), u64::from_str_radix(end, 16).unwrap())
        };
        let end = maps.lines().map(range).find(|&(start, end)| start <= sp && sp < end).unwrap().1;
        let mut stack = vec![0u8; ((end - sp) as usize).min(16 << 10)];
        File::open("/proc/self/mem").unwrap().read_exact_at(&mut stack, sp).unwrap();
        let mappings = maps
            .lines()
            .filter(|line| line.contains(" r-xp ") && line.contains(" /"))
            .map(|line| {
                let offset = line.split_whitespace().nth(2).unwrap();
                let (start, end) = range(line);
                Mapping {
                    start,
                    end,
                    offset: u64::from_str_radix(offset, 16).unwrap(),
                    path: line.find('/').map(|at| line[at..].to_string()),
                }
            })
            .collect();
        Record { pc, sp, fp, mappings, stack, ..Record::default() }
    }

    /// The name of the function of this program `address` is in, by its
    /// file's addresses.
    pub fn named(address: u64) -> String {
        let bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let elf = object::File::parse(&*bytes).unwrap();
        let symbol = elf
            .symbols()
            .filter(|symbol| {
                symbol.address() < address && symbol.kind() == object::SymbolKind::Text
            })
            .max_by_key(ObjectSymbol::address)
            .unwrap();
        format!("{:#}", rustc_demangle::demangle(symbol.name().unwrap()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::record::{Mapping, Record};
    use super::*;
    use std::os::unix::fs::FileExt;

    /// A record of a thread of a program at `path` mapped at 0x10_0000
    /// from file offset 0, whose stack holds `words` from 0x7000_0000.
    fn record(path: &str, pc: u64, fp: u64, words: &[u64]) -> Record {
        Record {
            dropped: 0,
            signal: 11,
            code: 1,
            address: 0,
            process: 9,
            thread: 9,
            user: 0,
            group: 0,
            ancestors: vec![],
            wall_ns: None,
            thread_name: "t".into(),
            pc,
            sp: 0x7000_0000,
            fp,
            path: Some(path.into()),
            domain: String::new(),
            mappings: vec![Mapping {
                start: 0x10_0000,
                end: 0x20_0000,
                offset: 0,
                path: Some(path.into()),
            }],
            stack: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        }
    }

    #[test]
    fn frame_pointers_give_the_callers_where_there_is_no_file() {
        // fp at 0x7000_0010: [saved fp 0x7000_0030][ra 0x10_2000]; at
        // 0x7000_0030: [saved fp 0][ra 0x10_3000].
        let words = [0, 0, 0x7000_0030, 0x10_2000, 0, 0, 0, 0x10_3000];
        let record = record("/nowhere/program", 0x10_1000, 0x7000_0010, &words);
        let frames = trace(&record, &mut Files::default());
        let addresses: Vec<u64> = frames.iter().map(|f| f.address).collect();
        assert_eq!(addresses, [0x10_1000, 0x10_2000, 0x10_3000]);
        assert_eq!(frames[1].file.as_ref().map(|p| p.offset), Some(0x2000));
        assert_eq!(frames[1].line(), "0x102000 (/nowhere/program +0x2000)");
    }

    #[test]
    fn a_caller_that_keeps_no_frame_pointer_is_found_by_the_frame_pointer_of_what_it_called() {
        // What the caller had in the register is no word of the stack, so a
        // record of a call that is traced leaves it out.
        let word = |address| (address == 24).then_some(0x10_2000);
        let step = by_frame_pointer(8, 16, word).unwrap();
        assert_eq!((step.sp, step.fp, step.ra), (32, 0, 0x10_2000));
        assert!(by_frame_pointer(8, 24, word).is_none());
    }

    #[test]
    fn a_call_to_nothing_starts_from_the_word_it_pushed() {
        let words = [0x10_4000, 0];
        let record = record("/nowhere/program", 0, 0, &words);
        let frames = trace(&record, &mut Files::default());
        assert_eq!(frames[0].address, 0);
        assert_eq!(frames[0].file, None);
        assert_eq!(frames[1].address, 0x10_4000);
    }

    #[test]
    fn a_file_names_no_more_functions_than_fit_and_makes_a_name_readable_when_asked() {
        let symbols = [(16, 8, "_ZN4sync5start17h0123456789abcdefE"), (8, 0, "main"), (16, 0, "x")];
        let functions = functions_of(symbols.into_iter(), NAMES_MAX);
        assert_eq!(functions.iter().map(|f| f.0).collect::<Vec<_>>(), [8, 16]);
        assert_eq!(functions_of(symbols.into_iter(), 100).len(), 1);
        let elf = elf(vec![], functions);
        assert_eq!(elf.function(20), Some(("sync::start".into(), 4)));
        assert_eq!((elf.function(24), elf.function(7)), (None, None));
    }

    #[test]
    fn a_segment_that_ends_past_every_address_gives_none() {
        let elf = elf(vec![(u64::MAX - 1, 0, 16), (0x4000, 0x1000, u64::MAX)], Vec::new());
        assert_eq!(elf.address_of(1), Some(u64::MAX));
        assert_eq!(elf.address_of(2), None);
        assert_eq!(elf.address_of(0x1010), Some(0x4010));
    }

    #[test]
    fn a_section_that_no_program_has_the_size_of_is_not_read() {
        let path = std::env::temp_dir().join(format!("unwind-size-{}", std::process::id()));
        for (size, read) in [(16, true), (SECTION_MAX + 1, false)] {
            let mut how = File::options();
            let file = how.read(true).write(true).create(true).truncate(true).open(&path).unwrap();
            file.write_all_at(&with_section(".eh_frame", size), 0).unwrap();
            file.set_len(0x1000 + size).unwrap();
            assert_eq!(Elf::read(file).unwrap().eh_frame.is_some(), read, "{size}");
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_names_packed_in_a_file_name_its_functions() {
        let function = (0x2000, 16, "_ZN4sync5start17h0123456789abcdefE".to_owned());
        let packed = function_names::pack(vec![function]).unwrap();
        let mut bytes = with_section(function_names::SECTION, packed.len() as u64);
        bytes.extend(packed);
        let path = std::env::temp_dir().join(format!("unwind-names-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let elf = Elf::read(File::open(&path).unwrap()).unwrap();
        assert_eq!(elf.function(0x2004), Some(("sync::start".into(), 4)));
        std::fs::remove_file(&path).unwrap();
    }

    /// A file with `segments` and `functions` and nothing else.
    fn elf(segments: Vec<(u64, u64, u64)>, functions: Vec<Function>) -> Elf {
        Elf { segments, eh_frame: None, eh_frame_hdr: None, text: 0, functions, build_id: None }
    }

    /// The start of an ELF file with the section `name` of `size` bytes at
    /// 0x1000.
    fn with_section(name: &str, size: u64) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x1000];
        let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
        // Of 64 bits, for x86-64, with three section headers at 0x100, of
        // which the second has their names.
        put(0, b"\x7fELF\x02\x01\x01");
        put(16, &[2, 0, 62, 0, 1]);
        put(40, &0x100u64.to_le_bytes());
        put(52, &[64, 0, 56, 0, 0, 0, 64, 0, 3, 0, 1, 0]);
        let names = format!("\0.names\0{name}\0");
        put(0x80, names.as_bytes());
        for (n, name, kind, at, size) in
            [(1, 1u32, 3u32, 0x80u64, names.len() as u64), (2, 8, 1, 0x1000, size)]
        {
            let header = 0x100 + n * 64;
            put(header, &name.to_le_bytes());
            put(header + 4, &kind.to_le_bytes());
            put(header + 24, &at.to_le_bytes());
            put(header + 32, &size.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn the_places_of_a_crash_are_past_the_instructions_they_are_about() {
        let exe = std::env::current_exe().unwrap().to_str().unwrap().to_string();
        let mut files = Files::default();
        let of = |path: &str, offset: u64| Frame {
            address: offset,
            file: Some(Place { path: path.into(), offset, build_id: None }),
            function: None,
        };
        let at = |files: &mut Files, offset: u64| files.address_of(&exe, offset).unwrap();
        let (first, second) = (at(&mut files, 0x40), at(&mut files, 0x80));
        // The first is the instruction that crashed, any other one after a
        // call.
        let frames = [of(&exe, 0x40), of("/nowhere", 0x60), of(&exe, 0x80)];
        assert_eq!(files.addresses(&frames, Some(&exe)), [first + 1, second]);
        assert_eq!(files.addresses(&frames[1..], Some(&exe)), [second]);
        assert_eq!(files.addresses(&frames, None), Vec::<u64>::new());
    }

    #[test]
    fn a_frame_pointer_that_goes_down_ends_the_trace() {
        let words = [0, 0, 0x7000_0000, 0x10_2000];
        let record = record("/nowhere/program", 0x10_1000, 0x7000_0010, &words);
        let frames = trace(&record, &mut Files::default());
        // The second step would not move up the stack.
        assert_eq!(frames.len(), 2);
    }

    /// This test's own program, which the host built with call frame
    /// information and its symbols: a trace from a real stack of it.
    #[inline(never)]
    fn innermost(out: &mut Option<(u64, u64, u64, Vec<u8>)>) {
        let sysapi::process::Registers { pc, sp, fp } = sysapi::process::registers();
        // To 16 KiB up, or the end of the stack's mapping, as Linux has it:
        // a test's thread may have less above it.
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let end = maps
            .lines()
            .filter_map(|line| {
                let (start, end) = line.split_whitespace().next()?.split_once('-')?;
                Some((u64::from_str_radix(start, 16).ok()?, u64::from_str_radix(end, 16).ok()?))
            })
            .find(|&(start, end)| start <= sp && sp < end)
            .map(|(_, end)| end)
            .unwrap();
        let len = (end - sp).min(16 * 1024) as usize;
        // The bytes from this frame's stack pointer up are this thread's
        // stack and its callers' frames, which outlive the copy.
        let mut stack = vec![0u8; len];
        std::fs::File::open("/proc/self/mem").unwrap().read_exact_at(&mut stack, sp).unwrap();
        *out = Some((pc, sp, fp, stack));
    }

    #[inline(never)]
    fn middle(out: &mut Option<(u64, u64, u64, Vec<u8>)>) {
        innermost(out);
        std::hint::black_box(());
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn a_trace_of_this_program_names_its_functions() {
        let mut taken = None;
        middle(&mut taken);
        let (pc, sp, fp, stack) = taken.unwrap();
        let exe = std::fs::read_link("/proc/self/exe").unwrap();
        let exe = exe.to_str().unwrap().to_string();
        // Where the program is mapped, from Linux's own record of it.
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let mappings = maps
            .lines()
            .filter(|l| {
                l.ends_with(&exe) && l.split_whitespace().nth(1).is_some_and(|p| p.contains('x'))
            })
            .map(|l| {
                let mut fields = l.split_whitespace();
                let (start, end) = fields.next().unwrap().split_once('-').unwrap();
                fields.next();
                let offset = u64::from_str_radix(fields.next().unwrap(), 16).unwrap();
                Mapping {
                    start: u64::from_str_radix(start, 16).unwrap(),
                    end: u64::from_str_radix(end, 16).unwrap(),
                    offset,
                    path: Some(exe.clone()),
                }
            })
            .collect();
        let record = Record { pc, sp, fp, mappings, stack, ..record(&exe, 0, 0, &[]) };
        let frames = trace(&record, &mut Files::default());
        let names: Vec<String> =
            frames.iter().filter_map(|f| f.function.as_ref().map(|n| n.0.clone())).collect();
        let at = |part: &str| names.iter().position(|n| n.ends_with(part));
        let (inner, middle) = (at("unwind::tests::innermost"), at("unwind::tests::middle"));
        assert!(inner.is_some() && middle.is_some(), "{names:#?}");
        assert!(inner < middle, "{names:#?}");
        assert!(at("a_trace_of_this_program_names_its_functions").is_some(), "{names:#?}");
        assert!(frames.iter().all(|f| f.file.as_ref().is_none_or(|p| p.path == exe)));
    }
}
