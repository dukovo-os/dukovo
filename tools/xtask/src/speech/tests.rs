// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use boot_manager::speech::adpcm::Decoder;

use super::*;

/// The repository's top.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ob-speech-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A copy of the tree's manifest and clips, which a test may damage.
fn copy_of_the_tree(name: &str) -> PathBuf {
    let (from, to) = (root(), scratch(name));
    std::fs::create_dir_all(to.join(CLIPS)).unwrap();
    std::fs::copy(from.join(MANIFEST), to.join(MANIFEST)).unwrap();
    for entry in std::fs::read_dir(from.join(CLIPS)).unwrap() {
        let name = entry.unwrap().file_name();
        std::fs::copy(from.join(CLIPS).join(&name), to.join(CLIPS).join(&name)).unwrap();
    }
    to
}

fn entry(index: usize, text: &str) -> Entry {
    Entry {
        index,
        text: text.to_string(),
        file: file_name(index),
        samples: 2,
        predictor: 0,
        step: 0,
        sha256: String::new(),
    }
}

fn entries(texts: &[&str]) -> Vec<Entry> {
    texts.iter().enumerate().map(|(index, text)| entry(index, text)).collect()
}

fn refusal(clips: &[Entry], vocabulary: &[&str]) -> String {
    same_texts(clips, vocabulary).unwrap_err().to_string()
}

#[test]
fn the_trees_recordings_are_the_vocabularys() {
    check(&root()).unwrap();
}

#[test]
fn a_text_added_removed_changed_or_moved_is_named() {
    let clips = entries(&["one", "two", "three"]);
    same_texts(&clips, &["one", "two", "three"]).unwrap();
    let added = refusal(&clips, &["one", "two", "three", "four"]);
    assert!(added.contains("\"four\"") && added.contains("entry 3") && added.contains("added"));
    let removed = refusal(&clips, &["one", "two"]);
    assert!(removed.contains("\"three\"") && removed.contains("no longer has"), "{removed}");
    let changed = refusal(&clips, &["one", "2", "three"]);
    assert!(changed.contains("\"2\"") && changed.contains("\"two\""), "{changed}");
    let moved = refusal(&clips, &["one", "three", "two"]);
    assert!(moved.contains("\"three\"") && moved.contains("moved"), "{moved}");
    let inserted = refusal(&clips, &["zero", "one", "two", "three"]);
    assert!(inserted.contains("\"zero\""), "{inserted}");
    let mut renumbered = clips.clone();
    renumbered[1].index = 5;
    assert!(refusal(&renumbered, &["one", "two", "three"]).contains("numbers entry 1"));
    for why in [added, removed, changed, moved, inserted] {
        assert!(why.contains("./ob boot speech"), "{why}");
    }
}

#[test]
fn a_copy_of_the_tree_passes_and_each_damage_to_it_fails_naming_the_entry() {
    let dir = copy_of_the_tree("damage");
    check(&dir).unwrap();
    let first = std::fs::read_dir(dir.join(CLIPS)).unwrap().count();
    assert_eq!(first, VOCABULARY.len());
    // A clip's bytes changed.
    let file = dir.join(CLIPS).join(file_name(3));
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&file, &bytes).unwrap();
    let why = check(&dir).unwrap_err().to_string();
    assert!(why.contains("0003.ima") && why.contains(VOCABULARY[3]), "{why}");
    assert!(why.contains("./ob boot speech"), "{why}");
    // A clip gone.
    std::fs::remove_file(&file).unwrap();
    let why = check(&dir).unwrap_err().to_string();
    assert!(why.contains("0003.ima") && why.contains("./ob boot speech"), "{why}");
    std::fs::write(&file, std::fs::read(root().join(CLIPS).join(file_name(3))).unwrap()).unwrap();
    check(&dir).unwrap();
    // A file no entry names.
    std::fs::write(dir.join(CLIPS).join("9999.ima"), b"x").unwrap();
    let why = check(&dir).unwrap_err().to_string();
    assert!(why.contains("9999.ima") && why.contains("no entry"), "{why}");
    std::fs::remove_file(dir.join(CLIPS).join("9999.ima")).unwrap();
    // A text of the manifest changed.
    let manifest = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
    let text = format!("text = {:?}", VOCABULARY[7]);
    assert!(manifest.contains(&text));
    std::fs::write(dir.join(MANIFEST), manifest.replacen(&text, "text = \"other\"", 1)).unwrap();
    let why = check(&dir).unwrap_err().to_string();
    assert!(why.contains(VOCABULARY[7]) && why.contains("other"), "{why}");
    // A manifest that is not one.
    std::fs::write(dir.join(MANIFEST), "clip = 3").unwrap();
    assert!(check(&dir).unwrap_err().to_string().contains("cannot be read"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn silence_is_cut_from_both_ends_and_only_there() {
    let threshold = i16::try_from(SILENCE).unwrap();
    let samples = [0, threshold, -threshold, 40, 0, -50, threshold + 1, 0, 0];
    assert_eq!(trimmed(&samples), [40, 0, -50, threshold + 1]);
    assert_eq!(trimmed(&[0, 0, 5, -5, threshold]), &[] as &[i16]);
    assert_eq!(trimmed(&[]), &[] as &[i16]);
    assert_eq!(trimmed(&[i16::MIN]), [i16::MIN]);
}

#[test]
fn one_gain_puts_the_loudest_sample_of_all_at_minus_6_dbfs() {
    let clips = vec![vec![100, -2000, 300], vec![8000, -8100, 50]];
    let gain = gain_for(&clips);
    let loudest =
        clips.iter().flat_map(|clip| louder(clip, gain)).map(i16::unsigned_abs).max().unwrap();
    assert_eq!(loudest, LOUDEST.unsigned_abs());
    // -6 dBFS is 0.5012 of full scale.
    let ratio = f64::from(LOUDEST) / f64::from(i16::MAX);
    assert!((20.0 * ratio.log10() + 6.0).abs() < 0.001, "{ratio}");
    // The quieter clip keeps its proportions: the same gain for each.
    assert_eq!(louder(&clips[0], gain)[1], (-2000.0 * gain).round() as i16);
    assert_eq!(louder(&[], gain), Vec::<i16>::new());
}

#[test]
fn speech_from_the_synthesizer_is_read_as_mono_16_bit_samples_at_the_clips_rate() {
    let samples = [5i16, -6, 7];
    let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    let mut file = wav::header(data::RATE, 1, 3).to_vec();
    file.extend_from_slice(&bytes);
    assert_eq!(samples_of(&file).unwrap(), samples);
    // A file whose header runs past its end, as eSpeak NG streams one.
    file[40..44].copy_from_slice(&0x7fff_f000u32.to_le_bytes());
    assert_eq!(samples_of(&file).unwrap(), samples);
    let mut stereo = wav::header(data::RATE, 2, 1).to_vec();
    stereo.extend_from_slice(&bytes[..4]);
    assert!(samples_of(&stereo).unwrap_err().contains("not 22050 Hz mono"));
    let mut slow = wav::header(16_000, 1, 3).to_vec();
    slow.extend_from_slice(&bytes);
    assert!(samples_of(&slow).unwrap_err().contains("16000 Hz"));
    assert!(samples_of(b"not a wav file").is_err());
}

#[test]
fn the_manifest_reads_back_what_it_says() {
    let loud: Vec<i16> = (0..50).map(|n| (n * 300 % 4000) as i16).collect();
    let clips = [("one", adpcm::encode(&loud)), ("it's \"two\"", adpcm::encode(&loud[..9]))];
    let text = manifest_text("eSpeak NG 1.53.0", 1.25, &clips);
    let manifest: Manifest = toml::from_str(&text).unwrap();
    assert_eq!(manifest.engine, "eSpeak NG 1.53.0");
    assert_eq!((manifest.voice.as_str(), manifest.rate, manifest.pitch), ("en", 175, 50));
    assert_eq!((manifest.sample_rate, manifest.silence, manifest.loudest), (22_050, 32, 16_423));
    assert!((manifest.gain - 1.25).abs() < f64::EPSILON);
    assert_eq!(manifest.clip.len(), 2);
    let second = &manifest.clip[1];
    assert_eq!(
        (second.index, second.text.as_str(), second.file.as_str()),
        (1, "it's \"two\"", "0001.ima")
    );
    assert_eq!(
        (second.samples, second.predictor, second.step),
        (9, clips[1].1.predictor, clips[1].1.index)
    );
    let mut digest = Sha256::default();
    digest.update(&clips[1].1.bytes);
    assert_eq!(second.sha256, hash::to_hex(&digest.finish()));
}

#[test]
fn synthesizer_not_built_says_which_command_builds_it() {
    let dir = scratch("no-engine");
    let why = engine_in(&dir).err().unwrap();
    let said = format!("{why} {}", why.hint.as_deref().unwrap_or(""));
    assert!(said.contains("./ob ports") && said.contains("OB_ESPEAK_HOST"), "{said}");
    assert!(said.contains(&dir.display().to_string()), "{said}");
    let ctx = Ctx {
        root: dir.clone(),
        out: dir.join("out"),
        target: dir.join("target"),
        config: crate::config::Config::default(),
        verbose: false,
    };
    assert_eq!(host_folder(&ctx, None), dir.join("target/ports/work/espeak-ng/build/host"));
    assert_eq!(host_folder(&ctx, Some("/elsewhere".into())), Path::new("/elsewhere"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn each_clip_decodes_to_its_sample_count_and_is_loud_enough() {
    let manifest = read_manifest(&root()).unwrap();
    assert_eq!(manifest.clip.len(), VOCABULARY.len());
    let (mut quietest, mut loudest) = (f64::MAX, 0u16);
    for clip in &manifest.clip {
        let bytes = std::fs::read(root().join(CLIPS).join(&clip.file)).unwrap();
        let heard: Vec<i16> =
            Decoder::new(clip.predictor, clip.step, &bytes, clip.samples).collect();
        assert_eq!(heard.len(), clip.samples, "{}", clip.text);
        let squares: f64 = heard.iter().map(|sample| f64::from(*sample).powi(2)).sum();
        let rms = (squares / heard.len() as f64).sqrt();
        assert!(rms > 300.0, "{:?} is nearly silent: {rms}", clip.text);
        quietest = quietest.min(rms);
        loudest = loudest.max(heard.iter().map(|sample| sample.unsigned_abs()).max().unwrap());
    }
    // One gain for all: the loudest sample of the decoded clips is within
    // the coding's error of -6 dBFS.
    let target = LOUDEST.unsigned_abs();
    assert!(loudest.abs_diff(target) < target / 20, "{loudest} against {target}");
    assert!(quietest > 300.0);
}

#[test]
fn the_joined_file_has_every_clip_as_recorded() {
    let ctx = Ctx {
        root: root(),
        out: root().join("out"),
        target: root().join("target"),
        config: crate::config::Config::default(),
        verbose: false,
    };
    let joined = join(&ctx).unwrap();
    let speech = data::parse(&joined.bytes).unwrap();
    assert!(data::check(&joined.bytes, &joined.hash));
    let manifest = read_manifest(&root()).unwrap();
    for (index, clip) in manifest.clip.iter().enumerate() {
        let bytes = std::fs::read(root().join(CLIPS).join(&clip.file)).unwrap();
        let wanted: Vec<i16> =
            Decoder::new(clip.predictor, clip.step, &bytes, clip.samples).collect();
        let said = boot_manager::speech::transcribe::transcribe(VOCABULARY[index]);
        let boot_manager::speech::transcribe::Said::Word(heard) = said[0] else {
            panic!("{:?} says no clip of its own", clip.text);
        };
        assert_eq!(heard.index(), index, "{:?}", clip.text);
        assert_eq!(speech.clip(heard).collect::<Vec<_>>(), wanted, "{:?}", clip.text);
    }
}
