// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob boot speech`: the boot menu's recorded voice (design 4.1), and the
//! `speech.dat` the build joins from it.
//!
//! The boot manager cannot run a synthesizer, and a release's three builds
//! must agree byte for byte, so the recordings are made here, by hand, and
//! kept in the tree: `boot/speech/clips/NNNN.ima`, the IMA ADPCM bytes of
//! entry NNNN of [`boot_manager::speech::vocabulary::VOCABULARY`], and
//! `boot/speech/clips.toml`, which names each entry's text, file, sample
//! count, start predictor and step and SHA-256, and the eSpeak NG, voice and
//! rate that spoke them.
//!
//! [`record`] speaks each entry with the eSpeak NG that the `espeak-ng`
//! port builds for this machine, in the voice and at the rate readerd(8)
//! uses (`Settings::default` of systools' `reader.rs`: voice `en`, 175
//! words a minute, pitch 50), as 22,050 Hz mono; cuts the silence eSpeak
//! adds from each end; gives every clip one gain, so that the loudest
//! sample of all is at -6 dBFS; and writes only the files that change.
//! [`check`] fails, naming the entry, when the vocabulary and the manifest
//! differ or a file is not the one the manifest hashes; a unit test runs
//! it on the tree. [`join`] makes `speech.dat` of the manifest, after the
//! same check, for `boot::build`.
//!
//! If `ob boot speech` cannot find eSpeak NG, build the port with
//! `./ob ports`, or set `OB_ESPEAK_HOST` to the port's build for this
//! machine, the folder `target/ports/work/espeak-ng/build/host` of a
//! checkout that has built it.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use audio::wav::{self, Encoding};
use boot_manager::speech::adpcm::{self, Encoded};
use boot_manager::speech::data;
use boot_manager::speech::vocabulary::VOCABULARY;
use serde::Deserialize;
use startup_image::hash::{self, Sha256};

use crate::process::step;
use crate::{Args, Context, Ctx, Error, Result, bail};

/// The folder of the recordings, from the repository's top.
pub const CLIPS: &str = "boot/speech/clips";

/// The manifest, from the repository's top.
pub const MANIFEST: &str = "boot/speech/clips.toml";

/// The port that builds the synthesizer.
const PORT: &str = "espeak-ng";

/// The environment variable that names the port's build for this machine.
const HOST_VARIABLE: &str = "OB_ESPEAK_HOST";

/// readerd's default voice, rate and pitch.
const VOICE: &str = "en";
const RATE: u32 = 175;
const PITCH: u32 = 50;

/// The loudest sample of a clip's silence: a sample this size or less
/// (0.1 % of full scale, -60 dBFS) is cut from each end of a clip. eSpeak
/// NG writes exact zeros there, then fades its sounds below it.
const SILENCE: u16 = 32;

/// The loudest sample of all, once the gain is applied: -6 dBFS, which is
/// 32767 times 10 to the power of -6/20.
const LOUDEST: i16 = 16_423;

/// What to say when the manifest and the vocabulary or the files disagree.
const AGAIN: &str = "run `./ob boot speech` to record them again";

/// `ob boot speech [--check]`.
///
/// # Errors
///
/// When the command is not that one, eSpeak NG is not built, a recording
/// fails, or, with `--check`, the recordings are not the vocabulary's.
pub fn command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    match args.positional().as_deref() {
        Some("speech") => {
            let only_check = args.flag("--check");
            args.finish()?;
            if only_check { check(&ctx.root) } else { record(ctx) }
        }
        Some(other) => bail!("`./ob boot` has no `{other}`; see `./ob help boot`"),
        None => bail!("`./ob boot` needs a command, `speech`; see `./ob help boot`"),
    }
}

/// The synthesizer of this machine: the program and the folder that holds
/// its `espeak-ng-data`.
struct Engine {
    program: PathBuf,
    data: PathBuf,
}

/// Where the port's build for this machine is: the folder `named`, which is
/// `OB_ESPEAK_HOST`, or the one `build.sh` makes under the port's work
/// folder.
fn host_folder(ctx: &Ctx, named: Option<std::ffi::OsString>) -> PathBuf {
    match named {
        Some(folder) => PathBuf::from(folder),
        None => crate::ports::work_dir(ctx, PORT).join("build/host"),
    }
}

/// The synthesizer in the folder `folder`.
fn engine_in(folder: &Path) -> Result<Engine> {
    let engine = Engine { program: folder.join("src/espeak-ng"), data: folder.to_path_buf() };
    if !engine.program.is_file() || !engine.data.join("espeak-ng-data").is_dir() {
        return Err(Error::new(format!(
            "eSpeak NG is not built for this machine: there is no {} with {}/espeak-ng-data",
            engine.program.display(),
            folder.display()
        ))
        .hint(format!(
            "run `./ob ports`, which builds the {PORT} port, or set {HOST_VARIABLE} to its build \
             for this machine (a checkout's target/ports/work/{PORT}/build/host)"
        )));
    }
    Ok(engine)
}

/// The version of the port the recordings are made with, from its recipe.
fn port_version(ctx: &Ctx) -> Result<String> {
    let path = ctx.root.join("ports").join(PORT).join("recipe.toml");
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    let recipe: toml::Table =
        text.parse().map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
    let version = recipe.get("version").and_then(toml::Value::as_str);
    version
        .map(String::from)
        .ok_or_else(|| Error::new(format!("{} has no version", path.display())))
}

/// What the program says it is: it must be the recipe's release, or the
/// recordings would be made with another voice than the manifest names.
fn check_engine_version(engine: &Engine, version: &str) -> Result<()> {
    let output = Command::new(&engine.program)
        .arg("--version")
        .env("ESPEAK_DATA_PATH", &engine.data)
        .output()
        .context(|| format!("running {}", engine.program.display()))?;
    let said = String::from_utf8_lossy(&output.stdout);
    let release = version.split(['~', '+']).next().unwrap_or(version);
    if !said.contains(release) {
        bail!(
            "{} is not the eSpeak NG {version} that the {PORT} port pins: it says {:?}",
            engine.program.display(),
            said.lines().next().unwrap_or("")
        );
    }
    Ok(())
}

/// What eSpeak NG says for `text`: 22,050 Hz mono samples.
fn speak(engine: &Engine, text: &str) -> Result<Vec<i16>> {
    let mut child = Command::new(&engine.program)
        .args(["--stdout", "--stdin", "-v", VOICE, "-s", &RATE.to_string()])
        .args(["-p", &PITCH.to_string()])
        .env("ESPEAK_DATA_PATH", &engine.data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context(|| format!("running {}", engine.program.display()))?;
    // A text is a few lines, which the pipe takes whole before eSpeak NG
    // reads any.
    let mut input = child.stdin.take().expect("the child's stdin is piped");
    input.write_all(text.as_bytes()).context(|| format!("giving {text:?} to eSpeak NG"))?;
    drop(input);
    let output =
        child.wait_with_output().context(|| format!("waiting for eSpeak NG on {text:?}"))?;
    if !output.status.success() {
        bail!(
            "eSpeak NG failed on {text:?} ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    samples_of(&output.stdout).map_err(|why| Error::new(format!("eSpeak NG on {text:?}: {why}")))
}

/// The samples of a WAV file that is 16-bit mono at the clips' rate.
fn samples_of(file: &[u8]) -> Result<Vec<i16>, String> {
    let wav = wav::parse(file).map_err(|why| why.to_string())?;
    if wav.rate != data::RATE || wav.channels != 1 || wav.encoding != Encoding::S16 {
        return Err(format!(
            "the speech is {} Hz, {} channels, {:?}, not {} Hz mono 16-bit",
            wav.rate,
            wav.channels,
            wav.encoding,
            data::RATE
        ));
    }
    Ok(audio::convert::from_bytes(wav.data))
}

/// `samples` without the silence at each end.
fn trimmed(samples: &[i16]) -> &[i16] {
    let sounding = |sample: &i16| sample.unsigned_abs() > SILENCE;
    match (samples.iter().position(sounding), samples.iter().rposition(sounding)) {
        (Some(first), Some(last)) => &samples[first..=last],
        _ => &[],
    }
}

/// The gain that puts the loudest sample of `clips` at [`LOUDEST`].
fn gain_for(clips: &[Vec<i16>]) -> f64 {
    let loudest = clips.iter().flatten().map(|sample| sample.unsigned_abs()).max().unwrap_or(1);
    f64::from(LOUDEST) / f64::from(loudest.max(1))
}

/// `samples` at `gain`.
fn louder(samples: &[i16], gain: f64) -> Vec<i16> {
    let scaled = |sample: &i16| (f64::from(*sample) * gain).round();
    // The gain puts the loudest sample at LOUDEST, inside `i16`.
    samples.iter().map(|sample| scaled(sample) as i16).collect()
}

/// One clip of the manifest.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    index: usize,
    text: String,
    file: String,
    samples: usize,
    predictor: i16,
    step: u8,
    sha256: String,
}

/// The manifest: how the clips were made, then each clip.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    engine: String,
    voice: String,
    rate: u32,
    pitch: u32,
    sample_rate: u32,
    silence: u16,
    loudest: i16,
    gain: f64,
    clip: Vec<Entry>,
}

/// The file name of entry `index`.
fn file_name(index: usize) -> String {
    format!("{index:04}.ima")
}

/// The manifest's text for clips made by `engine`, at `gain`.
fn manifest_text(engine: &str, gain: f64, clips: &[(&str, Encoded)]) -> String {
    let quoted = |text: &str| toml::Value::String(text.to_string()).to_string();
    let mut out = String::from(
        "# The boot menu's recorded voice, made by `./ob boot speech` (design 4.1 of release\n\
         # 1.2 step 1c). Entry `index` of the vocabulary is the file `clips/<index>.ima`: IMA\n\
         # ADPCM, 4 bits a sample, the low nibble first, from the start `predictor` and\n\
         # `step`. Do not edit it: change the vocabulary in\n\
         # boot/manager/src/speech/vocabulary.rs and record again.\n\n",
    );
    out.push_str(&format!(
        "engine = {}\nvoice = {}\nrate = {RATE}\npitch = {PITCH}\nsample_rate = {}\n",
        quoted(engine),
        quoted(VOICE),
        data::RATE
    ));
    out.push_str(&format!("silence = {SILENCE}\nloudest = {LOUDEST}\ngain = {gain:?}\n"));
    for (index, (text, clip)) in clips.iter().enumerate() {
        let mut digest = Sha256::default();
        digest.update(&clip.bytes);
        out.push_str(&format!(
            "\n[[clip]]\nindex = {index}\ntext = {}\nfile = {}\nsamples = {}\npredictor = {}\n\
             step = {}\nsha256 = \"{}\"\n",
            quoted(text),
            quoted(&file_name(index)),
            clip.samples,
            clip.predictor,
            clip.index,
            hash::to_hex(&digest.finish())
        ));
    }
    out
}

/// Writes `bytes` to `path` unless it holds them already; says whether
/// it wrote.
fn write_changed(path: &Path, bytes: &[u8]) -> Result<bool> {
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(false);
    }
    std::fs::write(path, bytes).context(|| format!("writing {}", path.display()))?;
    Ok(true)
}

/// Records every entry of the vocabulary, and writes what changed.
fn record(ctx: &Ctx) -> Result<()> {
    let engine = engine_in(&host_folder(ctx, std::env::var_os(HOST_VARIABLE)))?;
    let version = port_version(ctx)?;
    check_engine_version(&engine, &version)?;
    step(&format!(
        "Speaking {} texts with eSpeak NG {version}, voice {VOICE}, {RATE} words a minute",
        VOCABULARY.len()
    ));
    let mut spoken = Vec::new();
    for text in VOCABULARY {
        let clip = trimmed(&speak(&engine, text)?).to_vec();
        if clip.is_empty() {
            bail!("eSpeak NG said nothing for {text:?}");
        }
        spoken.push(clip);
    }
    let gain = gain_for(&spoken);
    let clips: Vec<(&str, Encoded)> = VOCABULARY
        .iter()
        .zip(&spoken)
        .map(|(text, clip)| (*text, adpcm::encode(&louder(clip, gain))))
        .collect();
    let folder = ctx.root.join(CLIPS);
    crate::process::create_dir(&folder)?;
    let mut written = 0;
    for (index, (_, clip)) in clips.iter().enumerate() {
        written += usize::from(write_changed(&folder.join(file_name(index)), &clip.bytes)?);
    }
    let named: BTreeSet<String> = (0..clips.len()).map(file_name).collect();
    let mut removed = 0;
    for entry in std::fs::read_dir(&folder).context(|| format!("listing {}", folder.display()))? {
        let path = entry.context(|| format!("listing {}", folder.display()))?.path();
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        if path.extension().is_some_and(|extension| extension == "ima")
            && name.is_some_and(|name| !named.contains(&name))
        {
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
            removed += 1;
        }
    }
    let manifest = manifest_text(&format!("eSpeak NG {version}"), gain, &clips);
    let manifest_changed = write_changed(&ctx.root.join(MANIFEST), manifest.as_bytes())?;
    let total: usize = clips.iter().map(|(_, clip)| clip.bytes.len()).sum();
    step(&format!(
        "{} clips, {} KiB: wrote {written}, removed {removed}, {} {MANIFEST}",
        clips.len(),
        total / 1024,
        if manifest_changed { "wrote" } else { "kept" }
    ));
    Ok(())
}

/// The manifest of the checkout at `root`.
fn read_manifest(root: &Path) -> Result<Manifest> {
    let path = root.join(MANIFEST);
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).map_err(|why| {
        Error::new(format!("{MANIFEST} cannot be read ({}): {AGAIN}", why.message()))
    })
}

/// Fails, naming the first entry, when `clips` are not the entries of
/// `vocabulary`, in order.
fn same_texts(clips: &[Entry], vocabulary: &[&str]) -> Result<()> {
    for (index, text) in vocabulary.iter().enumerate() {
        let Some(clip) = clips.get(index) else {
            bail!("{MANIFEST} has no clip for entry {index}, {text:?}, which was added: {AGAIN}");
        };
        if clip.text == *text && clip.index == index {
            continue;
        }
        if clip.text == *text {
            bail!("{MANIFEST} numbers entry {index}, {text:?}, as {}: {AGAIN}", clip.index);
        }
        if let Some(there) = clips.iter().find(|clip| clip.text == *text) {
            bail!(
                "{text:?} is entry {index} of the vocabulary and entry {} of {MANIFEST}, so it \
                 was moved: {AGAIN}",
                there.index
            );
        }
        bail!(
            "entry {index} of the vocabulary is {text:?} and {MANIFEST} has {:?} there, so it \
             was added or changed: {AGAIN}",
            clip.text
        );
    }
    if let Some(extra) = clips.get(vocabulary.len()) {
        bail!(
            "{MANIFEST} has {:?} as entry {}, which the vocabulary no longer has: {AGAIN}",
            extra.text,
            extra.index
        );
    }
    Ok(())
}

/// Fails when a file of the clips' folder is not what the manifest says of
/// entry `clip`.
fn same_file(folder: &Path, clip: &Entry) -> Result<()> {
    let path = folder.join(&clip.file);
    let shown = format!("{CLIPS}/{}", clip.file);
    let bytes = std::fs::read(&path).map_err(|why| {
        Error::new(format!("{shown}, the clip of {:?}: {why}: {AGAIN}", clip.text))
    })?;
    let mut digest = Sha256::default();
    digest.update(&bytes);
    if hash::to_hex(&digest.finish()) != clip.sha256 {
        bail!("{shown}, the clip of {:?}, is not the file {MANIFEST} hashes: {AGAIN}", clip.text);
    }
    if bytes.len() != clip.samples.div_ceil(2) || clip.step > adpcm::MAX_INDEX {
        bail!(
            "{shown}, the clip of {:?}, does not hold the {} samples it says: {AGAIN}",
            clip.text,
            clip.samples
        );
    }
    if clip.file != file_name(clip.index) {
        bail!("{MANIFEST} names {} for entry {}, {:?}: {AGAIN}", clip.file, clip.index, clip.text);
    }
    Ok(())
}

/// Checks that the vocabulary, the manifest and the clips of the checkout
/// at `root` agree.
///
/// # Errors
///
/// When a text was added, removed, changed or moved, a clip is missing,
/// is not the file the manifest hashes, or a file is there that no entry
/// names; the message names the entry and says to run `./ob boot speech`.
pub fn check(root: &Path) -> Result<()> {
    step("Checking the boot menu's recordings against the vocabulary");
    let manifest = read_manifest(root)?;
    if manifest.sample_rate != data::RATE {
        bail!("{MANIFEST} says {} Hz, not {} Hz: {AGAIN}", manifest.sample_rate, data::RATE);
    }
    // How the clips were made is part of what they are: a change to the
    // voice, the rate, the trim or the loudness is a change to every clip.
    let made = (manifest.voice.as_str(), manifest.rate, manifest.pitch);
    if made != (VOICE, RATE, PITCH) || manifest.silence != SILENCE || manifest.loudest != LOUDEST {
        bail!("{MANIFEST} was made with other settings than the ones `ob` records with: {AGAIN}");
    }
    if manifest.engine.is_empty() || !manifest.gain.is_finite() || manifest.gain <= 0.0 {
        bail!("{MANIFEST} does not say how loud the clips were made or with what: {AGAIN}");
    }
    same_texts(&manifest.clip, VOCABULARY)?;
    let folder = root.join(CLIPS);
    for clip in &manifest.clip {
        same_file(&folder, clip)?;
    }
    let named: BTreeSet<&str> = manifest.clip.iter().map(|clip| clip.file.as_str()).collect();
    for entry in std::fs::read_dir(&folder).context(|| format!("listing {}", folder.display()))? {
        let name = entry.context(|| format!("listing {}", folder.display()))?.file_name();
        if !named.contains(name.to_string_lossy().as_ref()) {
            bail!("{CLIPS}/{} is named by no entry of {MANIFEST}: {AGAIN}", name.to_string_lossy());
        }
    }
    Ok(())
}

/// `speech.dat`, joined from the checkout's clips.
pub struct Joined {
    /// The file's bytes.
    pub bytes: Vec<u8>,
    /// Their SHA-256, which names the file and is built into the manager.
    pub hash: [u8; 32],
}

/// Joins `speech.dat` from the clips, in the vocabulary's order, after
/// [`check`]: a build never joins clips that do not match.
///
/// # Errors
///
/// When the check fails, or a file cannot be read or joined.
pub fn join(ctx: &Ctx) -> Result<Joined> {
    check(&ctx.root)?;
    let manifest = read_manifest(&ctx.root)?;
    let mut clips = Vec::new();
    for clip in &manifest.clip {
        let path = ctx.root.join(CLIPS).join(&clip.file);
        let bytes = std::fs::read(&path).context(|| format!("reading {}", path.display()))?;
        clips.push(Encoded {
            predictor: clip.predictor,
            index: clip.step,
            samples: clip.samples,
            bytes,
        });
    }
    let bytes = data::write(&clips)
        .map_err(|why| Error::new(format!("joining the boot menu's recordings: {why:?}")))?;
    let mut digest = Sha256::default();
    digest.update(&bytes);
    Ok(Joined { bytes, hash: digest.finish() })
}

#[cfg(test)]
mod tests;
