// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The developer site's pictures: each is an app's `#[dukui::preview]`, as
//! the app's own test program draws it, in dark and in light and at one
//! and at two pixels for a point. The programs are asked as `dukovo
//! preview` asks them (`dukui_host::report`), with Dukovo's fonts and
//! icons, and what they answer is written as lossless WebP.
//!
//! A program that has not changed since is not asked again: its pictures
//! are kept in `target/developer/pictures`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::apps::Program;
use super::page::{Picture, Sharpness};
use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result, image, ports, userspace};

/// The ports whose fonts DukUI writes with.
const FONTS: [&str; 6] = [
    "jetbrains-mono",
    "noto-color-emoji",
    "noto-sans",
    "noto-sans-math",
    "noto-sans-symbols",
    "noto-sans-symbols-2",
];

/// The looks a picture is taken in, with the end of its file's name.
const LOOKS: [(&str, &str, f64); 4] = [
    ("dark", "Dark", 1.0),
    ("dark@2x", "Dark", 2.0),
    ("light", "Light", 1.0),
    ("light@2x", "Light", 2.0),
];

/// A preview that a page shows: the file it is in, from the top of the
/// tree, and its function.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wanted {
    pub file: String,
    pub function: String,
}

impl Wanted {
    /// From the address in a page, `FILE#FUNCTION`.
    pub fn read(address: &str) -> Option<Wanted> {
        let (file, function) = address.split_once('#')?;
        Some(Wanted { file: file.to_string(), function: function.to_string() })
    }

    /// The name of its picture: `examples/widgets/button_picture` and
    /// `notes/step-2/main/library`.
    fn name(&self) -> String {
        let file = self.file.trim_end_matches(".rs").replace("/src/", "/");
        let below =
            ["userspace/programs/sdk/", "docs/developer/learn/", "userspace/programs/dukui/"]
                .iter()
                .find_map(|top| file.strip_prefix(top))
                .unwrap_or(&file);
        format!("{below}/{}", self.function)
    }
}

/// Takes the pictures of `wanted` and gives the file of each and its size,
/// by its address.
///
/// # Errors
///
/// If a program does not have a preview that is asked for, or cannot show
/// it.
pub fn take(
    ctx: &Ctx,
    programs: &[Program],
    wanted: &BTreeSet<Wanted>,
) -> Result<BTreeMap<String, Picture>> {
    let resources = resources(ctx)?;
    let folder = ctx.target.join("developer/pictures");
    let mut pictures = BTreeMap::new();
    let mut left: BTreeSet<&Wanted> = wanted.iter().collect();
    for program in programs {
        let mine: Vec<&Wanted> =
            left.iter().copied().filter(|wanted| is_in(&wanted.file, &program.folder)).collect();
        if mine.is_empty() {
            continue;
        }
        for wanted in &mine {
            left.remove(wanted);
        }
        for (wanted, picture) in of_program(ctx, program, &mine, &resources, &folder)? {
            pictures.insert(format!("{}#{}", wanted.file, wanted.function), picture);
        }
    }
    if let Some(wanted) = left.first() {
        return Err(Error::new(format!(
            "no app of the site has {}, which a page wants a picture from",
            wanted.file
        )));
    }
    Ok(pictures)
}

/// Whether `file` is one of the project in `folder`.
fn is_in(file: &str, folder: &str) -> bool {
    file.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// Copies the files of the pictures that `sharpness` says into the pages'
/// folder `to`.
pub fn copy(
    ctx: &Ctx,
    pictures: &BTreeMap<String, Picture>,
    sharpness: Sharpness,
    to: &Path,
) -> Result<()> {
    let from = ctx.target.join("developer");
    for picture in pictures.values() {
        for look in looks(sharpness) {
            let file = format!("{}.{look}.webp", picture.path);
            process::copy(&from.join(&file), &to.join(&file))?;
        }
    }
    Ok(())
}

/// The ends of the names of a picture's files.
fn looks(sharpness: Sharpness) -> impl Iterator<Item = &'static str> {
    let kept = move |scale: f64| sharpness == Sharpness::OneAndTwo || scale <= 1.0;
    LOOKS.into_iter().filter(move |(_, _, scale)| kept(*scale)).map(|(look, _, _)| look)
}

/// The pictures of one program, taken again if it or what is wanted of it
/// is not as it was.
fn of_program<'a>(
    ctx: &Ctx,
    program: &Program,
    wanted: &[&'a Wanted],
    resources: &Path,
    folder: &Path,
) -> Result<Vec<(&'a Wanted, Picture)>> {
    let listed = listed(ctx, program)?;
    let stamp = format!("{}\n{wanted:?}\n", process::sha256(ctx, &program.file)?);
    let stamps = folder.join(program.folder.replace('/', "-")).with_extension("made-of");
    let fresh = std::fs::read_to_string(&stamps).is_ok_and(|kept| kept == stamp);
    if !fresh {
        step(&format!("Taking {} pictures of {}", wanted.len() * LOOKS.len(), program.folder));
        let taken = ctx.target.join("developer/taken");
        if taken.exists() {
            std::fs::remove_dir_all(&taken).context(|| format!("emptying {}", taken.display()))?;
        }
        process::create_dir(&taken)?;
        let shots = ask(ctx, program, wanted, &listed, resources, &taken)?;
        for result in process::at_once(&shots, |(picture, to)| to_webp(picture, &folder.join(to))) {
            result?;
        }
        std::fs::write(&stamps, stamp).context(|| format!("writing {}", stamps.display()))?;
    }
    wanted
        .iter()
        .map(|wanted| {
            let name = wanted.name();
            let (width, height) = size(&folder.join(format!("{name}.dark.webp")))?;
            Ok((*wanted, Picture { path: format!("pictures/{name}"), width, height }))
        })
        .collect()
}

/// The previews that a program has, by the file the compiler names and the
/// function, with the name of the test that shows each.
fn listed(ctx: &Ctx, program: &Program) -> Result<Vec<(String, String, String)>> {
    let mut cmd = asked(program, "list");
    let out = process::output(ctx, &mut cmd)?;
    Ok(answers(&out.stdout, "dukovo-preview: ")
        .filter_map(|told| {
            let test = told["test"].as_str()?;
            let function = test.trim_end_matches("::dukui_preview").rsplit("::").next()?;
            Some((told["file"].as_str()?.to_string(), function.to_string(), test.to_string()))
        })
        .collect())
}

/// The program, asked about its previews.
fn asked(program: &Program, what: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(&program.file);
    cmd.args(["::dukui_preview", "--nocapture"])
        .current_dir(&program.project)
        .env("DUKUI_PREVIEW", what)
        .env("DUKUI_PREVIEW_PROJECT", &program.project)
        .env("CARGO_MANIFEST_DIR", &program.project);
    cmd
}

/// The answers in what a program wrote, which come after the words of its
/// test harness on a line.
fn answers(out: &[u8], mark: &str) -> impl Iterator<Item = Value> {
    let text = String::from_utf8_lossy(out).into_owned();
    let rows: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line.split_once(mark)?.1).ok())
        .collect();
    rows.into_iter()
}

/// Has the program draw what is wanted into `taken`, and gives each file
/// with the one it is kept in.
fn ask(
    ctx: &Ctx,
    program: &Program,
    wanted: &[&Wanted],
    listed: &[(String, String, String)],
    resources: &Path,
    taken: &Path,
) -> Result<Vec<(PathBuf, String)>> {
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    for wanted in wanted {
        let within = &wanted.file[program.folder.len()..];
        let (_, _, test) = listed
            .iter()
            .find(|(file, function, _)| {
                *function == wanted.function && format!("/{file}").ends_with(within)
            })
            .ok_or_else(|| {
                Error::new(format!(
                    "{} has no `#[dukui::preview]` function `{}`",
                    wanted.file, wanted.function
                ))
            })?;
        names.insert(test, wanted.name());
    }
    let every: Vec<usize> = (0..LOOKS.len()).collect();
    let previews: BTreeMap<&str, &Vec<usize>> = names.keys().map(|test| (*test, &every)).collect();
    let variants: Vec<Value> = LOOKS
        .iter()
        .map(|(name, scheme, scale)| {
            json!({"name": name, "shown": {"scheme": scheme, "scale": scale, "still": true}})
        })
        .collect();
    let ask = json!({
        "out": taken, "variants": variants, "previews": previews,
        "pictures": true, "findings": false,
        "at_once": std::thread::available_parallelism().map_or(1, usize::from),
    });
    let file = taken.join("ask.json");
    std::fs::write(&file, ask.to_string()).context(|| format!("writing {}", file.display()))?;
    let mut cmd = asked(program, &file);
    cmd.env("DUKUI_RESOURCES", resources);
    let out = process::output(ctx, &mut cmd)?;
    let mut shots = Vec::new();
    for told in answers(&out.stdout, "dukovo-answer: ") {
        let Some(told) = told.get("seen") else { continue };
        let test = told["test"].as_str().unwrap_or_default();
        let seen = &told["seen"];
        if let Some(why) = seen["failed"].as_str() {
            return Err(Error::new(format!("{test} of {} cannot be shown: {why}", program.folder)));
        }
        let (Some(name), Some(look), Some(picture)) =
            (names.get(test), seen["variant"].as_str(), seen["picture"].as_str())
        else {
            continue;
        };
        shots.push((taken.join(picture), format!("{name}.{look}.webp")));
    }
    let expected = names.len() * LOOKS.len();
    if shots.len() != expected {
        return Err(Error::new(format!(
            "{} gave {} of {expected} pictures",
            program.folder,
            shots.len()
        )));
    }
    Ok(shots)
}

/// Writes a PNG file as lossless WebP, in about a third of its bytes.
fn to_webp(png: &Path, webp: &Path) -> Result<()> {
    let wrong = |what: String| Error::new(format!("{}: {what}", png.display()));
    let file = std::fs::File::open(png).context(|| format!("opening {}", png.display()))?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|error| wrong(error.to_string()))?;
    let mut pixels = vec![0; reader.output_buffer_size().unwrap_or_default()];
    let info = reader.next_frame(&mut pixels).map_err(|error| wrong(error.to_string()))?;
    let colors = match info.color_type {
        png::ColorType::Rgba => image_webp::ColorType::Rgba8,
        png::ColorType::Rgb => image_webp::ColorType::Rgb8,
        other => return Err(wrong(format!("has colors of the kind {other:?}"))),
    };
    process::create_dir(webp.parent().unwrap_or(webp))?;
    let mut out = Vec::new();
    image_webp::WebPEncoder::new(&mut out)
        .encode(&pixels[..info.buffer_size()], info.width, info.height, colors)
        .map_err(|error| wrong(error.to_string()))?;
    std::fs::write(webp, out).context(|| format!("writing {}", webp.display()))
}

fn size(webp: &Path) -> Result<(u32, u32)> {
    let file = std::fs::File::open(webp).context(|| format!("opening {}", webp.display()))?;
    let decoder = image_webp::WebPDecoder::new(std::io::BufReader::new(file))
        .map_err(|error| Error::new(format!("{}: {error}", webp.display())))?;
    Ok(decoder.dimensions())
}

/// The folder with Dukovo's fonts and icons, as the SDK's package `dev` has
/// them. The fonts come from their ports, whose build is a copy of files.
fn resources(ctx: &Ctx) -> Result<PathBuf> {
    let folder = ctx.target.join("developer/resources");
    if folder.join("fonts/index").is_file() {
        return Ok(folder);
    }
    let sysroot = ctx.target.join("developer/sysroot");
    for (recipe, port) in ports::recipes(ctx)? {
        if !FONTS.contains(&recipe.name.as_str()) {
            continue;
        }
        let source = ports::fetch_source(ctx, &recipe)?
            .ok_or_else(|| Error::new(format!("the port {} has no source", recipe.name)))?;
        let mut cmd = Command::new("sh");
        cmd.arg(port.join("build.sh")).env("PORT_SRC", source).env("SYSROOT", &sysroot);
        process::run(ctx, &mut cmd)?;
    }
    image::copy_tree(&ctx.root.join(userspace::ICONS), &folder.join("icons"))?;
    let fonts = folder.join("fonts");
    image::copy_tree(&sysroot.join("system/resources/fonts"), &fonts)?;
    let index = userspace::font_index_of(&fonts)?;
    std::fs::write(fonts.join("index"), index)
        .context(|| format!("writing the index of {}", fonts.display()))?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_named_after_its_file_and_function() {
        let name = |address: &str| Wanted::read(address).unwrap().name();
        assert_eq!(
            name("userspace/programs/sdk/examples/src/widgets.rs#button_picture"),
            "examples/widgets/button_picture"
        );
        assert_eq!(name("docs/developer/learn/notes/step-2/src/main.rs#a"), "notes/step-2/main/a");
        assert_eq!(Wanted::read("a.rs"), None);
        assert!(is_in("a/b/c.rs", "a/b") && !is_in("a/bc.rs", "a/b"));
    }

    #[test]
    fn pictures_at_two_pixels_for_a_point_can_be_left_out() {
        assert!(looks(Sharpness::One).eq(["dark", "light"]));
        assert_eq!(looks(Sharpness::OneAndTwo).count(), LOOKS.len());
    }

    #[test]
    fn an_answer_is_read_after_the_words_of_the_harness() {
        let out = b"test a ... dukovo-preview: {\"test\":\"a\"}\nok\ndukovo-preview: no\n";
        let answers: Vec<Value> = answers(out, "dukovo-preview: ").collect();
        assert_eq!(answers, [json!({"test": "a"})]);
    }
}
