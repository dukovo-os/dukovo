// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The faces text is set in: those the system's font index lists and those
//! an app adds, each file read into memory the first time text needs a
//! face in it (sections 14.7 and 37).
//!
//! Before a text is laid out, [`Fonts::prepare`] picks the faces it needs
//! from the index alone: the style's family first, then for each script of
//! the text that family's face does not cover, a fallback family chosen by
//! script and language. It reads their files and registers them with
//! fontique, and hands Parley the families in that order. A face is chosen
//! by CSS's font matching, as fontique matches, so fontique picks the same
//! face among those registered whichever other texts registered others
//! first: a layout depends on its text, style and the index, never on the
//! order texts came in.
//!
//! What is of no script (`crate::signs`) and the faces so far lack is taken
//! from a face that the index lists for symbols, and an emoji from one for
//! emoji (ADR 1314). These are tried after all others, but an emoji that a face of
//! letters has too, such as ❤ or a digit on a key, has an order of its own
//! ([`Among`]). What no face has is drawn as the box of the text's own.
//!
//! Fontique's own scan of the system's fonts is off; the index is the
//! source. An index that is missing, damaged or of a newer version gives
//! way to font-index's own scan of the fonts folder, and the app's log
//! says once why ([`Fonts::index_problem`]); a scan that fails too leaves
//! no fonts, and the line says that. A file that cannot be read, or that is
//! no longer the font the index lists, is skipped from then on and its
//! family's next best face is used: when text shows in the wrong font, look
//! for a face of the index whose file is gone.
//!
//! The image's folder is the first of the folders that
//! `font_index::folders` gives, and those of installed bundles follow it.
//! A family that two of them have is the earlier one's, and a script that
//! several families write is set in one of the earliest folder; a face for
//! symbols comes last, as those of mathematics have Arabic letters that never
//! join. A bundle's folder without a good index is left out, never scanned, and the log says
//! so ([`Fonts::left_out`]).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dukui_render::glyph::Font;
use font_index::folders::INDEX;
use font_index::more::{HAN_SCRIPTS, han_variant};
use font_index::{EMOJI, Face, Index, IndexError, SYMBOLS, Style};
use fontique::{Blob, Collection, CollectionOptions, SourceCache};
use icu_properties::props::Script;
use icu_properties::{CodePointMapData, PropertyNamesShort};
use parley::FontContext;

use crate::signs::Signs;
use crate::style::{MONO_FAMILY, Options, TextStyle, UI_FAMILY};

/// The most families for symbols, and for emoji, that are looked through for
/// a sign: each may be a large file to read.
const SIGN_FAMILIES_MAX: usize = 8;

/// The most stretches of a text with an order of families of their own, which
/// cost Parley more the more there are. An emoji after them is drawn by the
/// first family that has it.
const STRETCHES_MAX: usize = 512;

/// A font file's bytes, shared by fontique and the glyph cache.
type Data = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// The fonts text is set in: the system's, from its font index, and an
/// app's own. Clones share one set, and a face read for one is read for
/// all.
#[derive(Clone)]
pub struct Fonts {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    /// Counts the calls of `Fonts::add`, so layouts kept from before one
    /// are not used after it: a style may name a family that was missing.
    generation: AtomicU64,
    problem: Option<IndexProblem>,
    left_out: Vec<LeftOut>,
}

/// A folder of a bundle's fonts that is not used, for the app's log.
#[derive(Debug)]
pub struct LeftOut {
    /// The folder.
    pub folder: PathBuf,
    /// Why its index is not used.
    pub why: IndexError,
}

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the fonts in {} are left out: {}", self.folder.display(), self.why)
    }
}

/// Why the system's font index went unused, for the app's log: the index
/// could not be read or was refused, and the scan of the fonts folder that
/// stood in for it either gave the fonts or failed too.
#[derive(Debug)]
pub struct IndexProblem {
    /// Why the index went unused: it is missing, damaged, or of another
    /// version.
    pub index: IndexError,
    /// The fonts folder that was scanned in the index's place.
    pub folder: PathBuf,
    /// Why the scan failed, when it did, which leaves no fonts.
    pub scan: Option<IndexError>,
}

impl fmt::Display for IndexProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { index, folder, scan } = self;
        let folder = folder.display();
        match scan {
            None => write!(f, "{index}; the fonts in {folder} were scanned in its place"),
            Some(scan) => write!(
                f,
                "{index}; the fonts in {folder} could not be scanned in its place either \
                 ({scan}), so no text is drawn"
            ),
        }
    }
}

struct State {
    /// The system's faces, by the folders they are in and each index's
    /// order, then an app's in the order of its calls of `Fonts::add`.
    faces: Vec<Entry>,
    files: Vec<File>,
    collection: Collection,
    /// The glyph cache's font for each face read, by the blob fontique
    /// holds its file in and its number there.
    painted: HashMap<(u64, u32), Painted>,
    /// Those whose letters lean, for a family that has no italics.
    leaning: HashMap<(u64, u32), Painted>,
}

struct Entry {
    face: Face,
    /// Its file, in `State::files`.
    file: usize,
    /// The number of its folder: the image's is 0.
    folder: usize,
    /// One of an app's own, which no other style falls back to.
    app: bool,
}

impl Entry {
    /// Whether it writes no script, and is taken for signs of a text alone.
    fn is_for_signs_alone(&self) -> bool {
        !self.face.scripts.is_empty()
            && self.face.scripts.iter().all(|script| [EMOJI, SYMBOLS].contains(script))
    }
}

struct File {
    source: Source,
    read: Read,
}

enum Source {
    /// The file's whole path.
    Path(PathBuf),
    /// Bytes already in memory: an app's font, or a test's.
    Bytes(Data),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Read {
    Not,
    /// Into fontique's blob of this number.
    Done(u64),
    Failed,
}

/// A face as the renderer draws it.
#[derive(Clone)]
pub(crate) struct Painted {
    pub(crate) font: Font,
    pub(crate) family: Arc<str>,
    pub(crate) monospace: bool,
}

/// A family of a set of fonts, for a list that a person picks one from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    /// Its name, for [`TextStyle::font`].
    pub name: Arc<str>,
    /// The scripts that its faces write, as ISO 15924 tags, in the index's
    /// order.
    pub scripts: Vec<[u8; 4]>,
    /// The weight of each of its faces and whether it is italic or oblique,
    /// each pair once, the lightest first and the upright before the
    /// slanted.
    pub faces: Vec<(u16, bool)>,
}

impl Family {
    /// Whether the family has the letters of every script in `text`.
    #[must_use]
    pub fn writes(&self, text: &str) -> bool {
        scripts(text).iter().all(|script| self.scripts.contains(script))
    }
}

impl Fonts {
    /// The system's fonts: those of the image, and those that installed
    /// bundles bring, in the order `font_index::folders` gives. Each file
    /// is read the first time text needs it.
    #[must_use]
    pub fn system() -> Fonts {
        Fonts::from_folders(&font_index::folders::folders())
    }

    /// The fonts of the index file at `path`, whose files are relative to
    /// the folder it is in. An index that is missing, damaged or of another
    /// version gives way to a scan of that folder, and one that fails too
    /// to no fonts; [`Fonts::index_problem`] says which, for the log.
    #[must_use]
    pub fn from_index_file(path: &Path) -> Fonts {
        let folder = path.parent().unwrap_or(Path::new("/"));
        let (index, problem) = index_or_scan(path, folder);
        Fonts::new(&[(folder, index)], (problem, Vec::new()), Source::Path)
    }

    /// The fonts of `folders`, each with its own index, the first taken as
    /// [`Fonts::from_index_file`] takes one. A later folder adds no face to
    /// a family that an earlier one has, and is left out when its index does
    /// not read ([`Fonts::left_out`]).
    #[must_use]
    pub fn from_folders(folders: &[PathBuf]) -> Fonts {
        let Some((first, later)) = folders.split_first() else {
            return Fonts::new(&[], (None, Vec::new()), Source::Path);
        };
        let (index, problem) = index_or_scan(&first.join(INDEX), first);
        let mut indexes = vec![(first.as_path(), index)];
        let mut left_out = Vec::new();
        for folder in later {
            match read_index(&folder.join(INDEX)) {
                Ok(index) => indexes.push((folder, index)),
                Err(why) => left_out.push(LeftOut { folder: folder.clone(), why }),
            }
        }
        Fonts::new(&indexes, (problem, left_out), Source::Path)
    }

    /// The faces of `index`, whose files are relative to `folder`.
    #[must_use]
    pub fn from_index(index: &Index, folder: &Path) -> Fonts {
        Fonts::new(&[(folder, index.clone())], (None, Vec::new()), Source::Path)
    }

    /// Why the font index went unused when these fonts were read from it,
    /// and what stood in for it; none when the index was read, and for
    /// fonts made any other way. The app's log says it once, at the start.
    #[must_use]
    pub fn index_problem(&self) -> Option<&IndexProblem> {
        self.shared.problem.as_ref()
    }

    /// The folders of bundles' fonts whose index does not read, for the
    /// app's log.
    #[must_use]
    pub fn left_out(&self) -> &[LeftOut] {
        &self.shared.left_out
    }

    /// Noto Sans with what plain English is written in (the printable ASCII
    /// letters, those of words such as “café”, the marks ‘ ’ “ ” ‹ › – — … · •
    /// × ÷ ± − ° ² ▸ © ® ™, the fractions ¼ ½ ¾ ⅒, the signs £ € ¢ and the
    /// narrow spaces), Noto Sans Arabic with the Arabic letters and digits,
    /// JetBrains Mono with ASCII, three combining marks and the ellipsis, Noto
    /// Color Emoji with 😀 😂 😍 👍 👋 🎉 🔥 🚀 ❤ 🌈 ☺ 👩 👨 👧, one color of skin,
    /// the flags of Germany and Japan and the keys 1 to 3 and #, and Noto Sans
    /// Math with the common arrows, signs and shapes, built into the program,
    /// so text lays out the same on every machine.
    ///
    /// # Panics
    ///
    /// If the fonts built in do not read, which this crate's tests rule
    /// out.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn for_tests() -> Fonts {
        const FONTS: [(&str, &[u8]); 5] = [
            (
                "NotoSans-Ascii.ttf",
                include_bytes!("../../dukui-render/testdata/NotoSans-Ascii.ttf"),
            ),
            ("NotoSansArabic-Subset.ttf", include_bytes!("../testdata/NotoSansArabic-Subset.ttf")),
            ("JetBrainsMono-Subset.ttf", include_bytes!("../testdata/JetBrainsMono-Subset.ttf")),
            ("NotoColorEmoji-Subset.ttf", include_bytes!("../testdata/NotoColorEmoji-Subset.ttf")),
            ("NotoSansMath-Subset.ttf", include_bytes!("../testdata/NotoSansMath-Subset.ttf")),
        ];
        let faces = FONTS
            .iter()
            .flat_map(|(name, bytes)| {
                font_index::describe(bytes, Path::new(name)).expect("the test fonts read")
            })
            .collect();
        Fonts::new(&[(Path::new(""), Index::new(faces))], (None, Vec::new()), |file| {
            let (_, bytes) = FONTS
                .iter()
                .find(|(name, _)| file == Path::new(name))
                .expect("each face is in a font built in");
            Source::Bytes(Arc::new(*bytes))
        })
    }

    /// The faces of `indexes`, each with the folder its files are in, whose
    /// bytes `source` gives by their whole paths.
    fn new(
        indexes: &[(&Path, Index)],
        (problem, left_out): (Option<IndexProblem>, Vec<LeftOut>),
        source: impl Fn(PathBuf) -> Source,
    ) -> Fonts {
        let mut state = State {
            faces: Vec::with_capacity(indexes.iter().map(|(_, index)| index.faces().len()).sum()),
            files: Vec::new(),
            collection: Collection::new(CollectionOptions { shared: true, system_fonts: false }),
            painted: HashMap::new(),
            leaning: HashMap::new(),
        };
        let mut earlier: HashSet<String> = HashSet::new();
        for (number, (folder, index)) in indexes.iter().enumerate() {
            let mut files: HashMap<&Path, usize> = HashMap::new();
            let mut own: HashSet<String> = HashSet::new();
            for face in index.faces() {
                let family = face.family.to_ascii_lowercase();
                if earlier.contains(&family) {
                    continue;
                }
                own.insert(family);
                let file = *files.entry(&face.file).or_insert_with(|| {
                    let source = source(folder.join(&face.file));
                    state.files.push(File { source, read: Read::Not });
                    state.files.len() - 1
                });
                state.faces.push(Entry { face: face.clone(), file, folder: number, app: false });
            }
            earlier.extend(own);
        }
        let shared =
            Shared { state: Mutex::new(state), generation: AtomicU64::new(0), problem, left_out };
        Fonts { shared: Arc::new(shared) }
    }

    /// Adds an app's own fonts, the faces of the font file or collection in
    /// `bytes`, and gives their families' names, for [`TextStyle::font`].
    /// Bytes that hold no font add nothing and name no family. A face whose
    /// family has the name of a system family joins that family.
    pub fn add(&self, bytes: Arc<[u8]>) -> Vec<String> {
        let Ok(faces) = font_index::describe(&bytes, Path::new("added")) else {
            return Vec::new();
        };
        let mut families: Vec<String> = Vec::new();
        let mut state = self.state();
        state.files.push(File { source: Source::Bytes(Arc::new(bytes)), read: Read::Not });
        let file = state.files.len() - 1;
        for face in faces {
            if !families.contains(&face.family) {
                families.push(face.family.clone());
            }
            state.faces.push(Entry { face, file, folder: 0, app: true });
        }
        self.shared.generation.fetch_add(1, Ordering::Relaxed);
        families
    }

    /// The families there are, the system's and an app's own, each once, in
    /// the order of their first faces. One for emoji or symbols alone is not
    /// among them, as no text is written in it.
    #[must_use]
    pub fn families(&self) -> Vec<Family> {
        let state = self.state();
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut families: Vec<Family> = Vec::new();
        let listed = |entry: &&Entry| !state.failed(entry) && !entry.is_for_signs_alone();
        for entry in state.faces.iter().filter(listed) {
            let face = &entry.face;
            let place = *places.entry(&face.family).or_insert_with(|| {
                let name = face.family.as_str().into();
                families.push(Family { name, scripts: Vec::new(), faces: Vec::new() });
                families.len() - 1
            });
            let of = (face.weight, face.style != Style::Normal);
            if let Err(at) = families[place].faces.binary_search(&of) {
                families[place].faces.insert(at, of);
            }
            for script in &face.scripts {
                if !families[place].scripts.contains(script) {
                    families[place].scripts.push(*script);
                }
            }
        }
        families
    }

    /// Whether there is a family called `name`, letter for letter.
    #[must_use]
    pub fn has_family(&self, name: &str) -> bool {
        let state = self.state();
        state.faces.iter().any(|entry| entry.face.family == name && !state.failed(entry))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // The state stays whole if a holder panicked: each change to it is
        // one push or one assignment.
        self.shared.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Relaxed)
    }

    /// A font context for one shaping thread, sharing the faces read.
    pub(crate) fn context(&self) -> FontContext {
        FontContext {
            collection: self.state().collection.clone(),
            source_cache: SourceCache::default(),
        }
    }

    /// Reads the faces `text` in `style` with `options` needs, and gives the families
    /// Parley tries, in order: the style's, then one for each script of the
    /// text it does not cover. A family the fonts lack gives way to Noto
    /// Sans, and that to the index's first.
    pub(crate) fn prepare(&self, text: &str, style: &TextStyle, options: &Options) -> Stack {
        let mut state = self.state();
        let weight = style.weight_value();
        let primary = state.read_best(|state| {
            state.best(style.family(), weight).or_else(|| state.best(UI_FAMILY, weight)).or_else(
                || {
                    let writes =
                        |entry: &&Entry| !state.failed(entry) && !entry.is_for_signs_alone();
                    let first = state.faces.iter().find(writes)?;
                    state.best(&first.face.family, weight)
                },
            )
        });
        let Some(primary) = primary else {
            return Stack::default();
        };
        let mut families = vec![Arc::<str>::from(&*state.faces[primary].face.family)];
        let mut faces = vec![primary];
        let scripts = scripts(text);
        for &script in &scripts {
            if state.faces[primary].face.scripts.contains(&script) {
                continue;
            }
            let han = HAN_SCRIPTS
                .contains(&script)
                .then(|| han_variant(options.language.as_deref(), &scripts));
            let fallback = state.read_best(|state| state.fallback(script, han, primary, weight));
            if let Some(face) = fallback {
                let family = &*state.faces[face].face.family;
                if !families.iter().any(|known| &**known == family) {
                    families.push(family.into());
                    faces.push(face);
                }
            }
        }
        let mut mono = None;
        if !options.parts.mono.is_empty() {
            let face = state.read_best(|state| state.best(MONO_FAMILY, weight));
            mono = face.map(|face| Arc::<str>::from(&*state.faces[face].face.family));
            faces.extend(face);
        }
        let for_signs = state.for_signs(text, &faces, weight);
        families.extend(for_signs.symbols);
        let emoji = families.len()..families.len() + for_signs.emoji.len();
        families.extend(for_signs.emoji);
        let own = std::iter::once(weight);
        let weights = own.chain(options.weights.iter().map(|(_, weight)| weight.value()));
        for weight in weights {
            for family in families.iter().chain(&mono) {
                state.read_best(|state| state.best(family, weight));
                if !options.parts.slanted.is_empty() {
                    state.read_best(|state| state.best_slanted(family, weight));
                }
            }
        }
        Stack { families, emoji, stretches: for_signs.stretches, mono }
    }

    /// The renderer's font for the face fontique holds in blob `blob` at
    /// `index`.
    /// A face that is to lean has a font of its own, made when it is first
    /// asked for.
    pub(crate) fn painted(&self, faces: &[((u64, u32), bool)]) -> Vec<Option<Painted>> {
        let mut state = self.state();
        let leaning = |state: &mut State, face: &(u64, u32)| {
            let upright = state.painted.get(face)?;
            let leaning = Painted { font: upright.font.slanted(), ..upright.clone() };
            Some(state.leaning.entry(*face).or_insert(leaning).clone())
        };
        let painted = |(face, leans): &((u64, u32), bool)| {
            if !leans {
                return state.painted.get(face).cloned();
            }
            state.leaning.get(face).cloned().or_else(|| leaning(&mut state, face))
        };
        faces.iter().map(painted).collect()
    }
}

/// The families a layout's text is set in, in the order Parley tries them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stack {
    pub(crate) families: Vec<Arc<str>>,
    /// Which of them are for emoji: the last, if any.
    pub(crate) emoji: Range<usize>,
    /// The stretches of the text that try the families otherwise.
    pub(crate) stretches: Vec<(Range<usize>, Among)>,
    /// The family of what is set as code, for a text that has some.
    pub(crate) mono: Option<Arc<str>>,
}

/// The order in which a stretch of a text tries its families.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Among {
    /// Those for emoji first: an emoji whose first character a face of letters
    /// or symbols has as well.
    EmojiFirst,
    /// None for emoji: one that they lack, though they have a part of it, such
    /// as its skin's color.
    NoEmoji,
}

/// What the signs of a text are set in besides the faces of its letters.
#[derive(Default)]
struct ForSigns {
    symbols: Vec<Arc<str>>,
    emoji: Vec<Arc<str>>,
    stretches: Vec<(Range<usize>, Among)>,
}

impl State {
    fn failed(&self, entry: &Entry) -> bool {
        self.files[entry.file].read == Read::Failed
    }

    /// The face `choose` names, its file read; another, if that file
    /// cannot be read.
    fn read_best(&mut self, choose: impl Fn(&State) -> Option<usize>) -> Option<usize> {
        loop {
            let face = choose(self)?;
            if self.read(self.faces[face].file) {
                return Some(face);
            }
        }
    }

    /// Whether `blob` has faces, and each is of a family that is listed for
    /// `file`, as the collection reads their names. It takes another of a
    /// font's names than the index in some cases, and a bundle's file may
    /// have a face besides those listed that calls itself what the image's
    /// family is called: either would have the desktop's own words set in it.
    fn is_as_listed(&self, file: usize, blob: &Blob<u8>) -> bool {
        let mut apart = Collection::new(CollectionOptions { shared: false, system_fonts: false });
        let families = apart.register_fonts(blob.clone(), None);
        let listed: Vec<&str> = self
            .faces
            .iter()
            .filter(|entry| entry.file == file)
            .map(|entry| &*entry.face.family)
            .collect();
        !families.is_empty()
            && families.iter().all(|(family, _)| {
                apart.family_name(*family).is_some_and(|name| listed.contains(&name))
            })
    }

    /// Reads `file` and registers its faces, once; false if it cannot be
    /// read, or holds faces of other families than the index lists.
    fn read(&mut self, file: usize) -> bool {
        match self.files[file].read {
            Read::Done(_) => return true,
            Read::Failed => return false,
            Read::Not => {}
        }
        let data: Option<Data> = match &self.files[file].source {
            Source::Path(path) => fs::read(path).ok().map(|bytes| Arc::new(bytes) as Data),
            Source::Bytes(data) => Some(Arc::clone(data)),
        };
        let Some(data) = data else {
            self.files[file].read = Read::Failed;
            return false;
        };
        // A face of a family the index does not list it for would join that
        // family and take its text.
        let mut listed = self.faces.iter().filter(|entry| entry.file == file);
        if !listed.all(|entry| font_index::holds((*data).as_ref(), &entry.face)) {
            self.files[file].read = Read::Failed;
            return false;
        }
        let blob = Blob::new(Arc::clone(&data));
        if !self.is_as_listed(file, &blob) {
            self.files[file].read = Read::Failed;
            return false;
        }
        self.collection.register_fonts(blob.clone(), None);
        for entry in self.faces.iter().filter(|entry| entry.file == file) {
            // The index checked the face reads; a file that differs from
            // the one indexed leaves its glyphs undrawn rather than stop
            // the program.
            if let Ok(font) = Font::new(Arc::clone(&data), entry.face.index) {
                let painted = Painted {
                    font,
                    family: entry.face.family.as_str().into(),
                    monospace: entry.face.monospace,
                };
                self.painted.insert((blob.id(), entry.face.index), painted);
            }
        }
        self.files[file].read = Read::Done(blob.id());
        true
    }

    /// The face of `family` that text of `weight` is set in.
    fn best(&self, family: &str, weight: u16) -> Option<usize> {
        let upright = [Style::Normal, Style::Oblique, Style::Italic];
        matching(&self.faces, self.of_family(family), weight, upright)
    }

    /// The face of `family` that slanted text of `weight` is set in.
    fn best_slanted(&self, family: &str, weight: u16) -> Option<usize> {
        let slanted = [Style::Italic, Style::Oblique, Style::Normal];
        matching(&self.faces, self.of_family(family), weight, slanted)
    }

    /// The faces of `family` that can be read.
    fn of_family(&self, family: &str) -> Vec<usize> {
        let of = |&at: &usize| {
            let entry = &self.faces[at];
            entry.face.family.eq_ignore_ascii_case(family) && !self.failed(entry)
        };
        (0..self.faces.len()).filter(of).collect()
    }

    /// The face of the system family that sets `script` in place of the
    /// face `primary`: one whose name carries the language's variant of
    /// Chinese, Japanese and Korean (`JP`, `KR`, `SC`, `TC`, `HK`) first,
    /// then one that is not for symbols, then one of the earliest folder, then
    /// one that shares the most leading words with the primary family's name
    /// (Noto Sans Arabic for Noto Sans), then the first by name.
    fn fallback(
        &self,
        script: [u8; 4],
        han: Option<&str>,
        primary: usize,
        weight: u16,
    ) -> Option<usize> {
        let primary = &self.faces[primary].face.family;
        // A face for symbols has letters of scripts that it cannot write with,
        // as those of mathematics have Arabic ones that never join.
        let rank = |&(folder, family, signs): &(usize, &str, bool)| {
            let variant = han.is_some_and(|han| family.split(' ').any(|word| word == han));
            let shared = shared_words(family, primary);
            (Reverse(variant), signs, folder, Reverse(shared))
        };
        let (_, family, _) = self
            .faces
            .iter()
            .filter(|entry| {
                !entry.app && !self.failed(entry) && entry.face.scripts.contains(&script)
            })
            .map(|entry| (entry.folder, &*entry.face.family, entry.face.scripts.contains(&SYMBOLS)))
            .min_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.1.cmp(b.1)))?;
        self.best(family, weight)
    }

    /// The families that draw the signs of `text` which `faces`, those of its
    /// letters, lack, and the stretches that try them in another order. The
    /// same text has the same ones whatever was set before it.
    fn for_signs(&mut self, text: &str, faces: &[usize], weight: u16) -> ForSigns {
        let signs = Signs::of(text);
        let first = |at: &Range<usize>| text[at.clone()].chars().next();
        let in_faces = |state: &State, c| faces.iter().any(|&face| state.draws(face, c));
        let mut missing = signs.plain;
        missing.retain(|&sign| !in_faces(self, sign));
        if missing.is_empty() && signs.emoji.is_empty() {
            return ForSigns::default();
        }
        let emoji = self.families_for(EMOJI, faces[0]);
        let mut in_emoji = BTreeSet::new();
        // The first characters of the emoji, and whether a family has them.
        let mut pictures: BTreeMap<char, bool> = BTreeMap::new();
        for c in signs.emoji.iter().filter_map(first) {
            pictures.entry(c).or_insert_with(|| {
                let family = self.having(&emoji, c, weight);
                in_emoji.extend(family);
                if family.is_none() && !in_faces(self, c) {
                    missing.insert(c);
                }
                family.is_some()
            });
        }
        let mut symbols = Vec::new();
        let mut in_symbols = BTreeSet::new();
        if !missing.is_empty() {
            symbols = self.families_for(SYMBOLS, faces[0]);
        }
        for sign in missing {
            match self.having(&symbols, sign, weight) {
                Some(family) => _ = in_symbols.insert(family),
                // In colors rather than as a box.
                None => in_emoji.extend(self.having(&emoji, sign, weight)),
            }
        }
        // In the order they were looked through, so that each sign is drawn by
        // the first that has it.
        let taken = |families: &[Arc<str>], of: BTreeSet<usize>| {
            of.into_iter().map(|at| Arc::clone(&families[at])).collect::<Vec<_>>()
        };
        let (symbols, emoji) = (taken(&symbols, in_symbols), taken(&emoji, in_emoji));
        let mut stretches: Vec<(Range<usize>, Among)> = Vec::new();
        for at in signs.emoji.into_iter().filter(|_| !emoji.is_empty()) {
            let Some(c) = first(&at) else { continue };
            let among = match pictures[&c] {
                true if in_faces(self, c) || self.having(&symbols, c, weight).is_some() => {
                    Among::EmojiFirst
                }
                false if at.len() > c.len_utf8() => Among::NoEmoji,
                _ => continue,
            };
            if let Some((last, same)) = stretches.last_mut()
                && last.end == at.start
                && *same == among
            {
                last.end = at.end;
            } else if stretches.len() < STRETCHES_MAX {
                stretches.push((at, among));
            } else {
                break;
            }
        }
        ForSigns { symbols, emoji, stretches }
    }

    /// The place in `families` of the first whose face for `weight` has a glyph
    /// for `character`. The files of those before it are read as well.
    fn having(&mut self, families: &[Arc<str>], character: char, weight: u16) -> Option<usize> {
        families.iter().position(|family| {
            let face = self.read_best(|state| state.best(family, weight));
            face.is_some_and(|face| self.draws(face, character))
        })
    }

    /// Whether the face `face`, whose file was read, has a glyph for
    /// `character`.
    fn draws(&self, face: usize, character: char) -> bool {
        let entry = &self.faces[face];
        let Read::Done(blob) = self.files[entry.file].read else { return false };
        let painted = self.painted.get(&(blob, entry.face.index));
        painted.is_some_and(|painted| painted.font.has(character))
    }

    /// The families of the system that the index lists for `signs`, in the
    /// order they are looked through beside the face `primary`: the earliest
    /// folder's, then those that are monospaced where it is, and not where it is not,
    /// then those that share the most leading words with its name, then by
    /// name.
    fn families_for(&self, signs: [u8; 4], primary: usize) -> Vec<Arc<str>> {
        let primary = &self.faces[primary].face;
        let mut families: Vec<_> = self
            .faces
            .iter()
            .filter(|entry| {
                !entry.app && !self.failed(entry) && entry.face.scripts.contains(&signs)
            })
            .map(|entry| {
                let shared = shared_words(&entry.face.family, &primary.family);
                let monospace = entry.face.monospace != primary.monospace;
                (entry.folder, monospace, Reverse(shared), &*entry.face.family)
            })
            .collect();
        families.sort_unstable();
        families.dedup();
        families.into_iter().take(SIGN_FAMILIES_MAX).map(|(.., family)| family.into()).collect()
    }
}

/// How many words `a` and `b` have in common at their start.
fn shared_words(a: &str, b: &str) -> usize {
    a.split(' ').zip(b.split(' ')).take_while(|(a, b)| a == b).count()
}

/// The index in the file at `path`.
fn read_index(path: &Path) -> Result<Index, IndexError> {
    let bytes = fs::read(path).map_err(|error| IndexError::Io(path.to_path_buf(), error))?;
    Index::read(&bytes)
}

/// The index in the file at `path`, or else one of a scan of `folder`, with
/// why.
fn index_or_scan(path: &Path, folder: &Path) -> (Index, Option<IndexProblem>) {
    let refused = match read_index(path) {
        Ok(index) => return (index, None),
        Err(refused) => refused,
    };
    let (index, scan) = match Index::scan(folder) {
        Ok(index) => (index, None),
        Err(error) => (Index::default(), Some(error)),
    };
    (index, Some(IndexProblem { index: refused, folder: folder.to_path_buf(), scan }))
}

/// CSS's font matching (CSS Fonts 4, section 5.2) among `candidates` for
/// normal width and the first of `styles` there is at `weight`, step for step as fontique's
/// `match_font` does it, so both choose the same face. Faces alike in all
/// three go by the index's order.
fn matching(
    faces: &[Entry],
    mut candidates: Vec<usize>,
    weight: u16,
    styles: [Style; 3],
) -> Option<usize> {
    let face = |at: usize| &faces[at].face;
    // fontique's widths: usWidthClass as a percentage of normal.
    let percent = |at: usize| match face(at).width {
        0..=1 => 50,
        2 => 62,
        3 => 75,
        4 => 87,
        5 => 100,
        6 => 112,
        7 => 125,
        8 => 150,
        _ => 200,
    };
    let widths = || candidates.iter().map(|&at| percent(at));
    let width = if widths().any(|width| width == 100) {
        100
    } else {
        widths().filter(|&width| width < 100).max().or_else(|| widths().min())?
    };
    candidates.retain(|&at| percent(at) == width);
    let style =
        styles.into_iter().find(|&style| candidates.iter().any(|&at| face(at).style == style))?;
    candidates.retain(|&at| face(at).style == style);
    let weights = || candidates.iter().map(|&at| face(at).weight);
    let chosen = if weights().any(|found| found == weight) {
        Some(weight)
    } else if (400..=500).contains(&weight) {
        weights()
            .filter(|&found| found > weight && found <= 500)
            .min()
            .or_else(|| weights().filter(|&found| found < weight).max())
            .or_else(|| weights().filter(|&found| found > 500).min())
    } else if weight < 400 {
        weights()
            .filter(|&found| found < weight)
            .max()
            .or_else(|| weights().filter(|&found| found > weight).min())
    } else {
        weights()
            .filter(|&found| found > weight)
            .min()
            .or_else(|| weights().filter(|&found| found < weight).max())
    }?;
    candidates.into_iter().find(|&at| face(at).weight == chosen)
}

/// The scripts of `text`'s letters, as ISO 15924 tags, in the order they
/// first appear; characters every script shares (spaces, digits, marks)
/// take their neighbors' font and are left out.
#[must_use]
pub fn scripts(text: &str) -> Vec<[u8; 4]> {
    let of = CodePointMapData::<Script>::new();
    let names = PropertyNamesShort::<Script>::new();
    let mut found: Vec<[u8; 4]> = Vec::new();
    let mut last = Script::Common;
    for character in text.chars() {
        let script = of.get(character);
        if script == last || matches!(script, Script::Common | Script::Inherited | Script::Unknown)
        {
            continue;
        }
        last = script;
        let Some(&[a, b, c, d]) = names.get(script).map(str::as_bytes) else {
            continue;
        };
        if !found.contains(&[a, b, c, d]) {
            found.push([a, b, c, d]);
        }
    }
    found
}

#[cfg(test)]
mod tests;
