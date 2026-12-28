// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reads a file back, for tests: its pages and their text, the tree of what
//! each part is, and its fonts.
//!
//! It reads the files this crate writes, whose objects stand one after
//! another in the open, and panics on anything it does not know: a test
//! wants to hear of that. It is not a reader for files from elsewhere.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

/// A value of a file.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(f64),
    Name(String),
    Text(Vec<u8>),
    Array(Vec<Value>),
    Dict(Dict),
    Ref(u32),
    /// A word that is none of these: an operator, `true` or `null`.
    Word(String),
}

type Dict = BTreeMap<String, Value>;

/// A file that was read.
#[derive(Debug)]
pub struct Pdf {
    objects: BTreeMap<u32, (Value, Vec<u8>)>,
    pages: Vec<u32>,
}

/// A font a file holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Font {
    /// Its name, which begins with six letters and a plus sign when the file
    /// holds a part of the font.
    pub name: String,
    /// How many bytes the file holds of it, unpacked.
    pub bytes: usize,
}

/// The text of a page, and of each of its marked stretches.
#[derive(Default)]
struct Told {
    lines: Vec<String>,
    marked: HashMap<i64, String>,
    artifacts: Vec<(String, String)>,
    /// How many outlines are filled and pictures drawn.
    filled: usize,
    pictures: usize,
    /// Whether a color that is no gray was asked for.
    colored: bool,
}

impl Pdf {
    /// The file `bytes`.
    ///
    /// # Panics
    ///
    /// If it is not a file as this crate writes them.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Pdf {
        let mut objects = BTreeMap::new();
        let mut at = 0;
        while let Some(found) = find(&bytes[at..], b" 0 obj") {
            let end = at + found;
            let start =
                bytes[..end].iter().rposition(|byte| !byte.is_ascii_digit()).unwrap_or(0) + 1;
            let number = std::str::from_utf8(&bytes[start..end]).unwrap().parse().unwrap();
            let mut words = Words { bytes, at: end + 6 };
            let value = words.value().expect("an object has a value");
            let stream = words.stream(&value);
            at = words.at;
            objects.insert(number, (value, stream));
        }
        let mut pdf = Pdf { objects, pages: Vec::new() };
        let root = pdf.kind("Catalog").expect("a file has a catalog");
        let mut pages = Vec::new();
        pdf.gather(root["Pages"].reference(), &mut pages);
        pdf.pages = pages;
        pdf
    }

    /// How many pages it has.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// How wide and how high the page `page` is, in points.
    ///
    /// # Panics
    ///
    /// When there is no such page.
    #[must_use]
    pub fn size(&self, page: usize) -> (f64, f64) {
        let Value::Array(sides) = &self.dict(self.pages[page])["MediaBox"] else {
            panic!("a page has a size")
        };
        (sides[2].number(), sides[3].number())
    }

    /// The lines of text of the page `page`, in the order they are drawn.
    #[must_use]
    pub fn lines(&self, page: usize) -> Vec<String> {
        self.told(page).lines
    }

    /// How many outlines the page `page` fills, and how many pictures it
    /// draws.
    #[must_use]
    pub fn drawn(&self, page: usize) -> (usize, usize) {
        let told = self.told(page);
        (told.filled, told.pictures)
    }

    /// Whether the page `page` has no color.
    #[must_use]
    pub fn gray(&self, page: usize) -> bool {
        !self.told(page).colored
    }

    /// The headings that a reader lists beside the pages, in order.
    #[must_use]
    pub fn headings(&self) -> Vec<String> {
        let mut headings = Vec::new();
        let root = self.kind("Catalog").and_then(|catalog| catalog.get("Outlines"));
        if let Some(root) = root {
            self.list(self.follow(root).dict().get("First"), &mut headings);
        }
        headings
    }

    fn list(&self, first: Option<&Value>, headings: &mut Vec<String>) {
        let mut next = first;
        while let Some(heading) = next.map(|heading| self.follow(heading).dict()) {
            headings.push(heading["Title"].text());
            self.list(heading.get("First"), headings);
            next = heading.get("Next");
        }
    }

    /// What of the page `page` is not read aloud: its kind, and its text.
    #[must_use]
    pub fn artifacts(&self, page: usize) -> Vec<(String, String)> {
        self.told(page).artifacts
    }

    /// Its title.
    #[must_use]
    pub fn title(&self) -> Option<String> {
        let titled = |(value, _): &(Value, Vec<u8>)| match value {
            Value::Dict(dict) if dict.contains_key("Creator") => dict.get("Title").map(Value::text),
            _ => None,
        };
        self.objects.values().find_map(titled)
    }

    /// The language it says it is in.
    #[must_use]
    pub fn language(&self) -> Option<String> {
        self.kind("Catalog")?.get("Lang").map(Value::text)
    }

    /// The tree of what its parts are: a line for each, moved in under what
    /// it lies in, with its text or its description.
    #[must_use]
    pub fn tree(&self) -> String {
        let texts: HashMap<u32, Told> =
            self.pages.iter().enumerate().map(|(at, page)| (*page, self.told(at))).collect();
        let mut tree = String::new();
        if let Some(root) = self.kind("StructTreeRoot") {
            self.branch(&root["K"], None, 0, &texts, &mut tree);
        }
        tree
    }

    /// The fonts it holds, by name.
    #[must_use]
    pub fn fonts(&self) -> Vec<Font> {
        let mut fonts: Vec<Font> = self
            .objects
            .values()
            .filter_map(|(value, _)| {
                let Value::Dict(dict) = value else { return None };
                let file = ["FontFile2", "FontFile3"].iter().find_map(|key| dict.get(*key))?;
                let name = dict["FontName"].name().to_owned();
                Some(Font { name, bytes: self.objects[&file.reference()].1.len() })
            })
            .collect();
        fonts.sort_by(|one, other| one.name.cmp(&other.name));
        fonts
    }

    fn kind(&self, kind: &str) -> Option<&Dict> {
        self.objects.values().find_map(|(value, _)| match value {
            Value::Dict(dict) if dict.get("Type") == Some(&Value::Name(kind.into())) => Some(dict),
            _ => None,
        })
    }

    fn dict(&self, number: u32) -> &Dict {
        match &self.objects[&number].0 {
            Value::Dict(dict) => dict,
            other => panic!("object {number} is {other:?}"),
        }
    }

    /// `value`, or what it refers to.
    fn follow<'a>(&'a self, value: &'a Value) -> &'a Value {
        match value {
            Value::Ref(number) => &self.objects[number].0,
            value => value,
        }
    }

    fn gather(&self, at: u32, pages: &mut Vec<u32>) {
        let node = self.dict(at);
        match node.get("Kids") {
            Some(Value::Array(kids)) => {
                kids.iter().for_each(|kid| self.gather(kid.reference(), pages));
            }
            _ => pages.push(at),
        }
    }

    fn branch(
        &self,
        value: &Value,
        page: Option<u32>,
        deep: usize,
        texts: &HashMap<u32, Told>,
        tree: &mut String,
    ) {
        match self.follow(value) {
            Value::Array(all) => {
                all.iter().for_each(|one| self.branch(one, page, deep, texts, tree));
            }
            Value::Number(mark) => {
                let page = page.expect("a stretch is on a page");
                if let Some(text) = texts[&page].marked.get(&(*mark as i64)) {
                    tree.truncate(tree.trim_end_matches('\n').len());
                    writeln!(tree, " {text}").unwrap();
                }
            }
            Value::Dict(node) => {
                let page = node.get("Pg").map(Value::reference).or(page);
                if let Some(mark) = node.get("MCID") {
                    return self.branch(mark, page, deep, texts, tree);
                }
                let shows = node.get("Alt").map(|shows| format!(" [{}]", shows.text()));
                let name = node["S"].name();
                // The document itself is not a part of it.
                let deep = if name == "Document" {
                    deep
                } else {
                    writeln!(tree, "{:1$}{name}{2}", "", deep * 2, shows.unwrap_or_default())
                        .unwrap();
                    deep + 1
                };
                if let Some(children) = node.get("K") {
                    self.branch(children, page, deep, texts, tree);
                }
            }
            other => panic!("a branch is {other:?}"),
        }
    }

    fn told(&self, page: usize) -> Told {
        let page = self.dict(self.pages[page]);
        let mut told = Told::default();
        let resources = self.follow(&page["Resources"]);
        if let Some(contents) = page.get("Contents") {
            let stream = &self.objects[&contents.reference()].1;
            self.run(stream, resources, &mut Marks::default(), &mut told);
        }
        told
    }

    /// Follows what `stream` draws, as far as its text goes.
    fn run(&self, stream: &[u8], resources: &Value, marks: &mut Marks, told: &mut Told) {
        let mut words = Words { bytes: stream, at: 0 };
        let mut before: Vec<Value> = Vec::new();
        let mut letters: HashMap<u16, String> = HashMap::new();
        // A font of drawn glyphs has codes of one byte, any other of two.
        let mut wide = 2;
        let named = |kind: &str, name: &Value| {
            let kind = self.follow(&resources.dict()[kind]).dict();
            kind[name.name()].clone()
        };
        while let Some(value) = words.value() {
            let Value::Word(word) = &value else {
                before.push(value);
                continue;
            };
            match word.as_str() {
                "BDC" | "BMC" => {
                    let properties = before.get(1).map(|value| match value {
                        Value::Name(_) => self.follow(&named("Properties", value)).clone(),
                        value => value.clone(),
                    });
                    marks.begin(before[0].name(), properties.as_ref());
                }
                "EMC" => marks.end(told),
                "BT" => told.lines.push(String::new()),
                "Tf" => {
                    let font = named("Font", &before[0]);
                    let drawn = Some(&Value::Name("Type3".into()));
                    wide = if self.follow(&font).dict().get("Subtype") == drawn { 1 } else { 2 };
                    letters = self.letters(&font);
                }
                "Tj" | "TJ" => {
                    let mut text = String::new();
                    let parts = match &before[0] {
                        Value::Array(parts) => &parts[..],
                        one => std::slice::from_ref(one),
                    };
                    for part in parts {
                        let Value::Text(codes) = part else { continue };
                        for code in codes.chunks_exact(wide) {
                            let code = Value::Text(code.to_vec()).code();
                            text.push_str(letters.get(&code).map_or("", String::as_str));
                        }
                    }
                    marks.say(&text, told);
                }
                "f" | "F" | "f*" => told.filled += 1,
                "rg" => {
                    let same = before.windows(2).all(|two| two[0] == two[1]);
                    told.colored |= !same;
                }
                "Do" => {
                    let Value::Ref(number) = named("XObject", &before[0]) else {
                        panic!("{before:?}")
                    };
                    let (object, inner) = &self.objects[&number];
                    if object.dict().get("Subtype") == Some(&Value::Name("Image".into())) {
                        told.pictures += 1;
                        marks.say("", told);
                        let gray = |pixel: &[u8; 3]| pixel[0] == pixel[1] && pixel[1] == pixel[2];
                        told.colored |= !inner.as_chunks::<3>().0.iter().all(gray);
                    } else {
                        let none = Value::Dict(Dict::new());
                        let resources = object.dict().get("Resources").unwrap_or(&none);
                        self.run(inner, self.follow(resources), marks, told);
                    }
                }
                _ => {}
            }
            before.clear();
        }
    }

    /// The letters each code of `font` stands for.
    fn letters(&self, font: &Value) -> HashMap<u16, String> {
        let mut letters = HashMap::new();
        let Some(map) = self.follow(font).dict().get("ToUnicode") else { return letters };
        let stream = &self.objects[&map.reference()].1;
        let mut words = Words { bytes: stream, at: 0 };
        let mut before: Vec<Value> = Vec::new();
        while let Some(value) = words.value() {
            match &value {
                Value::Word(word) if word == "endbfchar" => {
                    for pair in before.as_chunks::<2>().0 {
                        letters.insert(pair[0].code(), utf16(&pair[1]));
                    }
                }
                Value::Word(word) if word == "endbfrange" => {
                    for three in before.as_chunks::<3>().0 {
                        let first = utf16(&three[2]).chars().next().map_or(0, u32::from);
                        for (step, code) in (three[0].code()..=three[1].code()).enumerate() {
                            let letter = char::from_u32(first + step as u32).unwrap_or(' ');
                            letters.insert(code, letter.to_string());
                        }
                    }
                }
                Value::Word(_) => {}
                _ => {
                    before.push(value);
                    continue;
                }
            }
            before.clear();
        }
        letters
    }
}

/// The marked stretches being read.
#[derive(Default)]
struct Marks {
    open: Vec<Mark>,
}

struct Mark {
    number: Option<i64>,
    artifact: Option<(String, String)>,
    /// The text it says it stands for, until it is taken.
    says: Option<String>,
    quiet: bool,
}

impl Marks {
    fn begin(&mut self, tag: &str, properties: Option<&Value>) {
        let of = |key: &str| match properties {
            Some(Value::Dict(dict)) => dict.get(key),
            _ => None,
        };
        let says = of("ActualText").map(Value::text);
        let artifact = (tag == "Artifact").then(|| {
            let kind = of("Subtype").or(of("Type")).map_or("", Value::name);
            (kind.to_owned(), String::new())
        });
        let number = of("MCID").map(|number| number.number() as i64);
        self.open.push(Mark { number, artifact, quiet: says.is_some(), says });
    }

    fn end(&mut self, told: &mut Told) {
        let mark = self.open.pop().expect("a stretch ends after it begins");
        if let Some(artifact) = mark.artifact {
            told.artifacts.push(artifact);
        }
    }

    fn say(&mut self, text: &str, told: &mut Told) {
        let quiet = self.open.iter_mut().rev().find(|mark| mark.quiet);
        let text = match quiet {
            Some(mark) => mark.says.take().unwrap_or_default(),
            None => text.to_owned(),
        };
        if let Some(line) = told.lines.last_mut() {
            line.push_str(&text);
        }
        for mark in self.open.iter_mut().rev() {
            if let Some((_, all)) = &mut mark.artifact {
                all.push_str(&text);
            } else if let Some(number) = mark.number {
                told.marked.entry(number).or_default().push_str(&text);
            }
        }
    }
}

impl Value {
    fn number(&self) -> f64 {
        let Value::Number(number) = self else { panic!("{self:?} is no number") };
        *number
    }

    fn name(&self) -> &str {
        let Value::Name(name) = self else { panic!("{self:?} is no name") };
        name
    }

    fn dict(&self) -> &Dict {
        let Value::Dict(dict) = self else { panic!("{self:?} is no dictionary") };
        dict
    }

    fn reference(&self) -> u32 {
        let Value::Ref(number) = self else { panic!("{self:?} refers to nothing") };
        *number
    }

    fn code(&self) -> u16 {
        let Value::Text(bytes) = self else { panic!("{self:?} is no code") };
        bytes.iter().fold(0, |code, byte| code << 8 | u16::from(*byte))
    }

    fn text(&self) -> String {
        let Value::Text(bytes) = self else { panic!("{self:?} is no text") };
        match bytes.strip_prefix(b"\xfe\xff") {
            Some(wide) => utf16(&Value::Text(wide.to_vec())),
            None => String::from_utf8_lossy(bytes).into_owned(),
        }
    }
}

fn utf16(value: &Value) -> String {
    let Value::Text(bytes) = value else { panic!("{value:?} is no text") };
    let units: Vec<u16> =
        bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
    String::from_utf16_lossy(&units)
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|window| window == what)
}

/// The values of a file or of a page's stream, one after another.
struct Words<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Words<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while let Some(byte) = self.peek() {
            if byte == b'%' {
                while self.peek().is_some_and(|byte| byte != b'\n') {
                    self.at += 1;
                }
            } else if byte.is_ascii_whitespace() || byte == 0 {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    fn value(&mut self) -> Option<Value> {
        self.skip_space();
        let value = match self.peek()? {
            b'/' => {
                self.at += 1;
                Value::Name(self.word())
            }
            b'(' => self.literal(),
            b'<' if self.bytes.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                let mut dict = Dict::new();
                while let Some(key) = self.until(b'>') {
                    let value = self.value().expect("a key has a value");
                    dict.insert(key.name().to_owned(), value);
                }
                self.at += 1;
                Value::Dict(dict)
            }
            b'<' => self.hex(),
            b'[' => {
                self.at += 1;
                let mut all = Vec::new();
                while let Some(value) = self.until(b']') {
                    all.push(value);
                }
                Value::Array(all)
            }
            _ => {
                let word = self.word();
                match word.parse() {
                    Ok(number) => self.reference(number),
                    Err(_) => Value::Word(word),
                }
            }
        };
        Some(value)
    }

    /// The next value, or none at `end`, which it goes past.
    fn until(&mut self, end: u8) -> Option<Value> {
        self.skip_space();
        if self.peek() == Some(end) {
            self.at += 1;
            return None;
        }
        self.value()
    }

    /// `number`, or the object it names when it stands before `0 R`.
    fn reference(&mut self, number: f64) -> Value {
        if self.bytes[self.at..].starts_with(b" 0 R") {
            self.at += 4;
            return Value::Ref(number as u32);
        }
        Value::Number(number)
    }

    fn word(&mut self) -> String {
        let ends = |byte: u8| byte.is_ascii_whitespace() || b"/()<>[]%".contains(&byte);
        let start = self.at;
        while self.peek().is_some_and(|byte| !ends(byte)) {
            self.at += 1;
        }
        assert!(self.at > start, "a word of nothing at {start}");
        String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned()
    }

    fn hex(&mut self) -> Value {
        self.at += 1;
        let end = self.at + find(&self.bytes[self.at..], b">").expect("a text ends");
        let digits: Vec<u8> = self.bytes[self.at..end]
            .iter()
            .filter_map(|digit| char::from(*digit).to_digit(16))
            .map(|digit| digit as u8)
            .collect();
        self.at = end + 1;
        Value::Text(digits.chunks(2).map(|two| two[0] << 4 | two.get(1).unwrap_or(&0)).collect())
    }

    fn literal(&mut self) -> Value {
        self.at += 1;
        let (mut text, mut deep) = (Vec::new(), 1);
        while let Some(byte) = self.peek() {
            self.at += 1;
            match byte {
                b'(' => deep += 1,
                b')' => deep -= 1,
                b'\\' => {
                    text.push(self.escaped());
                    continue;
                }
                _ => {}
            }
            if deep == 0 {
                break;
            }
            text.push(byte);
        }
        Value::Text(text)
    }

    fn escaped(&mut self) -> u8 {
        let byte = self.peek().expect("something is escaped");
        self.at += 1;
        match byte {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'b' => 8,
            b'f' => 12,
            b'0'..=b'7' => {
                let mut code = u32::from(byte - b'0');
                for _ in 0..2 {
                    let Some(digit @ b'0'..=b'7') = self.peek() else { break };
                    code = code * 8 + u32::from(digit - b'0');
                    self.at += 1;
                }
                code as u8
            }
            byte => byte,
        }
    }

    /// The stream after `value`, unpacked, or nothing.
    fn stream(&mut self, value: &Value) -> Vec<u8> {
        self.skip_space();
        let (true, Value::Dict(dict)) = (self.bytes[self.at..].starts_with(b"stream"), value)
        else {
            return Vec::new();
        };
        let start = self.at + find(&self.bytes[self.at..], b"\n").expect("a stream begins") + 1;
        let end = start + dict["Length"].number() as usize;
        self.at = end;
        let packed = &self.bytes[start..end];
        match dict.get("Filter") {
            Some(_) => miniz_oxide::inflate::decompress_to_vec_zlib(packed).expect("it unpacks"),
            None => packed.to_vec(),
        }
    }
}
