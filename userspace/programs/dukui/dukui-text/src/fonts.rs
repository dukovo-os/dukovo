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
//! Fontique's own scan of the system's fonts is off; the index is the
//! source. An index that is missing, damaged or of a newer version gives
//! way to font-index's own scan of the fonts folder, and the app's log
//! says once why ([`Fonts::index_problem`]); a scan that fails too leaves
//! no fonts, and the line says that. A file that cannot be read is skipped
//! from then on and its family's next best face is used: when text shows
//! in the wrong font, look for a face of the index whose file is gone.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dukui_render::glyph::Font;
use font_index::{Face, Index, IndexError, Style};
use fontique::{Blob, Collection, CollectionOptions, SourceCache};
use icu_properties::props::Script;
use icu_properties::{CodePointMapData, PropertyNamesShort};
use parley::FontContext;

use crate::style::{MONO_FAMILY, Options, TextStyle, UI_FAMILY};

/// A font file's bytes, shared by fontique and the glyph cache.
type Data = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// The scripts whose fallback font follows the language: Chinese,
/// Japanese and Korean share Han characters but draw them differently.
const HAN_SCRIPTS: [[u8; 4]; 5] = [*b"Hani", *b"Hira", *b"Kana", *b"Hang", *b"Bopo"];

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
    /// The folder the index's file paths are relative to.
    folder: PathBuf,
    /// The system's faces in the index's order, then an app's in the
    /// order of its calls of `Fonts::add`.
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
    /// One of an app's own, which no other style falls back to.
    app: bool,
}

struct File {
    source: Source,
    read: Read,
}

enum Source {
    /// A path relative to the fonts folder.
    Path(PathBuf),
    /// Bytes already in memory: an app's font, or a test's.
    Bytes(Data),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Read {
    Not,
    Done,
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
}

impl Family {
    /// Whether the family has the letters of every script in `text`.
    #[must_use]
    pub fn writes(&self, text: &str) -> bool {
        scripts(text).iter().all(|script| self.scripts.contains(script))
    }
}

impl Fonts {
    /// The system's fonts, from the index at [`font_index::PATH`], each
    /// file read the first time text needs it, as
    /// [`Fonts::from_index_file`] reads them.
    #[must_use]
    pub fn system() -> Fonts {
        Fonts::from_index_file(Path::new(font_index::PATH))
    }

    /// The fonts of the index file at `path`, whose files are relative to
    /// the folder it is in. An index that is missing, damaged or of another
    /// version gives way to a scan of that folder, and one that fails too
    /// to no fonts; [`Fonts::index_problem`] says which, for the log.
    #[must_use]
    pub fn from_index_file(path: &Path) -> Fonts {
        let folder = path.parent().unwrap_or(Path::new("/"));
        let refused = match fs::read(path) {
            Ok(bytes) => match Index::read(&bytes) {
                Ok(index) => return Fonts::from_index(&index, folder),
                Err(refused) => refused,
            },
            Err(error) => IndexError::Io(path.to_path_buf(), error),
        };
        let (index, scan) = match Index::scan(folder) {
            Ok(index) => (index, None),
            Err(error) => (Index::default(), Some(error)),
        };
        let problem = IndexProblem { index: refused, folder: folder.to_path_buf(), scan };
        Fonts::new(folder, &index, Some(problem), |face| Source::Path(face.file.clone()))
    }

    /// The faces of `index`, whose files are relative to `folder`.
    #[must_use]
    pub fn from_index(index: &Index, folder: &Path) -> Fonts {
        Fonts::new(folder, index, None, |face| Source::Path(face.file.clone()))
    }

    /// Why the font index went unused when these fonts were read from it,
    /// and what stood in for it; none when the index was read, and for
    /// fonts made any other way. The app's log says it once, at the start.
    #[must_use]
    pub fn index_problem(&self) -> Option<&IndexProblem> {
        self.shared.problem.as_ref()
    }

    /// Noto Sans with what plain English is written in (the printable ASCII
    /// letters, those of words such as “café”, the marks ‘ ’ “ ” ‹ › – — … · •
    /// × ÷ ± − ° ² ▸ © ® ™, the fractions ¼ ½ ¾ ⅒, the signs £ € ¢ and the
    /// narrow spaces), Noto Sans Arabic with the Arabic letters and digits, and
    /// JetBrains Mono with ASCII, three combining marks and the ellipsis,
    /// built into the program, so text lays out the same on every machine.
    ///
    /// # Panics
    ///
    /// If the fonts built in do not read, which this crate's tests rule
    /// out.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn for_tests() -> Fonts {
        const FONTS: [(&str, &[u8]); 3] = [
            (
                "NotoSans-Ascii.ttf",
                include_bytes!("../../dukui-render/testdata/NotoSans-Ascii.ttf"),
            ),
            ("NotoSansArabic-Subset.ttf", include_bytes!("../testdata/NotoSansArabic-Subset.ttf")),
            ("JetBrainsMono-Subset.ttf", include_bytes!("../testdata/JetBrainsMono-Subset.ttf")),
        ];
        let faces = FONTS
            .iter()
            .flat_map(|(name, bytes)| {
                font_index::describe(bytes, Path::new(name)).expect("the test fonts read")
            })
            .collect();
        Fonts::new(Path::new(""), &Index::new(faces), None, |face| {
            let (_, bytes) = FONTS
                .iter()
                .find(|(name, _)| face.file == Path::new(name))
                .expect("each face is in a font built in");
            Source::Bytes(Arc::new(*bytes))
        })
    }

    fn new(
        folder: &Path,
        index: &Index,
        problem: Option<IndexProblem>,
        source: impl Fn(&Face) -> Source,
    ) -> Fonts {
        let mut state = State {
            folder: folder.to_path_buf(),
            faces: Vec::with_capacity(index.faces().len()),
            files: Vec::new(),
            collection: Collection::new(CollectionOptions { shared: true, system_fonts: false }),
            painted: HashMap::new(),
            leaning: HashMap::new(),
        };
        let mut files: HashMap<&Path, usize> = HashMap::new();
        for face in index.faces() {
            let file = *files.entry(&face.file).or_insert_with(|| {
                state.files.push(File { source: source(face), read: Read::Not });
                state.files.len() - 1
            });
            state.faces.push(Entry { face: face.clone(), file, app: false });
        }
        let shared = Shared { state: Mutex::new(state), generation: AtomicU64::new(0), problem };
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
            state.faces.push(Entry { face, file, app: true });
        }
        self.shared.generation.fetch_add(1, Ordering::Relaxed);
        families
    }

    /// The families there are, the system's and an app's own, each once, in
    /// the order of their first faces.
    #[must_use]
    pub fn families(&self) -> Vec<Family> {
        let state = self.state();
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut families: Vec<Family> = Vec::new();
        for entry in state.faces.iter().filter(|entry| !state.failed(entry)) {
            let face = &entry.face;
            let place = *places.entry(&face.family).or_insert_with(|| {
                families.push(Family { name: face.family.as_str().into(), scripts: Vec::new() });
                families.len() - 1
            });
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
                    let first = state.faces.iter().find(|entry| !state.failed(entry))?;
                    state.best(&first.face.family, weight)
                },
            )
        });
        let Some(primary) = primary else {
            return Stack::default();
        };
        let mut families = vec![Arc::<str>::from(&*state.faces[primary].face.family)];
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
                }
            }
        }
        let mut mono = None;
        if !options.parts.mono.is_empty() {
            let face = state.read_best(|state| state.best(MONO_FAMILY, weight));
            mono = face.map(|face| Arc::<str>::from(&*state.faces[face].face.family));
        }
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
        Stack { families, mono }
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
    /// The family of what is set as code, for a text that has some.
    pub(crate) mono: Option<Arc<str>>,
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

    /// Reads `file` and registers its faces, once; false if it cannot be
    /// read.
    fn read(&mut self, file: usize) -> bool {
        match self.files[file].read {
            Read::Done => return true,
            Read::Failed => return false,
            Read::Not => {}
        }
        let data: Option<Data> = match &self.files[file].source {
            Source::Path(path) => {
                fs::read(self.folder.join(path)).ok().map(|bytes| Arc::new(bytes) as Data)
            }
            Source::Bytes(data) => Some(Arc::clone(data)),
        };
        let Some(data) = data else {
            self.files[file].read = Read::Failed;
            return false;
        };
        let blob = Blob::new(Arc::clone(&data));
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
        self.files[file].read = Read::Done;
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
    /// then one that shares the most leading words with the primary
    /// family's name (Noto Sans Arabic for Noto Sans), then the first by
    /// name.
    fn fallback(
        &self,
        script: [u8; 4],
        han: Option<&str>,
        primary: usize,
        weight: u16,
    ) -> Option<usize> {
        let primary = &self.faces[primary].face.family;
        let rank = |family: &str| {
            let variant = han.is_some_and(|han| family.split(' ').any(|word| word == han));
            let shared =
                family.split(' ').zip(primary.split(' ')).take_while(|(a, b)| a == b).count();
            (std::cmp::Reverse(variant), std::cmp::Reverse(shared))
        };
        let family = self
            .faces
            .iter()
            .filter(|entry| {
                !entry.app && !self.failed(entry) && entry.face.scripts.contains(&script)
            })
            .map(|entry| &*entry.face.family)
            .min_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)))?;
        self.best(family, weight)
    }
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

/// The variant of the Han characters for `language`, as font names carry
/// it, or, with no language, the one the text's kana or hangul point to.
fn han_variant(language: Option<&str>, scripts: &[[u8; 4]]) -> &'static str {
    if let Some(language) = language {
        let lower = language.to_ascii_lowercase();
        let mut parts = lower.split(['-', '_']);
        let rest: Vec<&str> = parts.clone().skip(1).collect();
        match parts.next() {
            Some("ja") => return "JP",
            Some("ko") => return "KR",
            Some("zh") if rest.iter().any(|part| matches!(*part, "hk" | "mo")) => return "HK",
            Some("zh") if rest.iter().any(|part| matches!(*part, "hant" | "tw")) => return "TC",
            Some("zh") => return "SC",
            _ => {}
        }
    }
    if scripts.iter().any(|script| matches!(script, b"Hira" | b"Kana")) {
        "JP"
    } else if scripts.contains(b"Hang") {
        "KR"
    } else if scripts.contains(b"Bopo") {
        "TC"
    } else {
        "SC"
    }
}

#[cfg(test)]
mod tests;
