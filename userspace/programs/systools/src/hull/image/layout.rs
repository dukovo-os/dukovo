// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reads an OCI image layout (image-layout.md): `oci-layout`,
//! `index.json`, then the manifest of the image asked for, and its
//! config, from `blobs/sha256`. Docker v2 manifests and manifest lists
//! in a layout are read the same way. Every blob read is checked against
//! the digest and size its descriptor gives.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::Error;
use super::compress::{self, Compression};
use super::digest::{self, Hashing};

/// The most bytes of `index.json`, a manifest or a config that hull
/// reads; real ones are a few kilobytes.
const JSON_MAX: u64 = 8 << 20;

/// The annotation that names an image in a layout's index.
const REF_NAME: &str = "org.opencontainers.image.ref.name";

/// The most indexes inside indexes hull follows to reach a manifest.
const INDEX_DEPTH: usize = 4;

const OCI_INDEX: &str = "application/vnd.oci.image.index.v1+json";
const DOCKER_LIST: &str = "application/vnd.docker.distribution.manifest.list.v2+json";
const OCI_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
const DOCKER_MANIFEST: &str = "application/vnd.docker.distribution.manifest.v2+json";
const OCI_CONFIG: &str = "application/vnd.oci.image.config.v1+json";
const DOCKER_CONFIG: &str = "application/vnd.docker.container.image.v1+json";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    media_type: String,
    digest: String,
    size: u64,
    platform: Option<Platform>,
    #[serde(default)]
    annotations: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct Platform {
    architecture: String,
    os: String,
}

#[derive(Debug, Deserialize)]
struct Index {
    manifests: Vec<Descriptor>,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    config: Descriptor,
    layers: Vec<Descriptor>,
}

#[derive(Debug, Deserialize)]
struct Config {
    architecture: String,
    os: String,
    rootfs: RootFs,
}

#[derive(Debug, Deserialize)]
struct RootFs {
    #[serde(rename = "type")]
    kind: String,
    diff_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LayoutFile {
    #[serde(rename = "imageLayoutVersion")]
    version: String,
}

/// One layer of an image: where its blob is, and what to check of it.
#[derive(Debug)]
pub(crate) struct Layer {
    pub blob: PathBuf,
    /// The blob's digest, over the compressed bytes.
    pub digest: String,
    pub size: u64,
    pub compression: Compression,
    /// The digest of the uncompressed tar, from the config.
    pub diff_id: String,
}

/// The layers of one image, bottom first.
#[derive(Debug)]
pub(crate) struct Image {
    pub layers: Vec<Layer>,
}

fn bad(message: impl Into<String>) -> Error {
    Error::Bad(message.into())
}

fn blob_path(layout: &Path, digest: &str) -> Result<PathBuf, Error> {
    let hex = digest::hex_of(digest)
        .ok_or_else(|| bad(format!("{digest} is not a sha256 digest, the only kind hull reads")))?;
    Ok(layout.join("blobs/sha256").join(hex))
}

/// Reads the image `tag` names in `layout`, or its only image if `tag` is
/// `None`, for linux/amd64.
///
/// # Errors
///
/// Fails when the layout is missing a file, a blob's digest or size is
/// wrong, a media type is not one hull reads, or the image is for another
/// system or processor.
pub(crate) fn read(layout: &Path, tag: Option<&str>) -> Result<Image, Error> {
    let version: LayoutFile = parse(&read_file(&layout.join("oci-layout"))?, "oci-layout")?;
    if !version.version.starts_with("1.") {
        return Err(bad(format!(
            "{}: image layout version {} is not one hull reads",
            layout.display(),
            version.version
        )));
    }
    let index: Index = parse(&read_file(&layout.join("index.json"))?, "index.json")?;
    let mut descriptor = select(index, tag, layout)?;
    for _ in 0..INDEX_DEPTH {
        let blob = read_blob(layout, &descriptor)?;
        match descriptor.media_type.as_str() {
            OCI_INDEX | DOCKER_LIST => {
                descriptor = for_this_machine(parse(&blob, &descriptor.digest)?)?;
            }
            OCI_MANIFEST | DOCKER_MANIFEST => {
                return image_of(layout, parse(&blob, &descriptor.digest)?);
            }
            other => return Err(bad(format!("{other} is not a manifest or an index"))),
        }
    }
    Err(bad("the image index nests too deep"))
}

/// The one image of `index` that `tag` names, or the only one.
fn select(index: Index, tag: Option<&str>, layout: &Path) -> Result<Descriptor, Error> {
    let names: Vec<String> =
        index.manifests.iter().filter_map(|d| d.annotations.get(REF_NAME).cloned()).collect();
    let mut manifests = index.manifests;
    let Some(tag) = tag else {
        return match manifests.len() {
            0 => Err(bad(format!("{}: the layout holds no image", layout.display()))),
            1 => Ok(manifests.remove(0)),
            _ => Err(bad(format!(
                "{}: the layout holds {} images; name one as LAYOUT:TAG, one of {}",
                layout.display(),
                manifests.len(),
                names.join(", ")
            ))),
        };
    };
    // A tool that names an image `registry/name:tag` is still found by its tag.
    let suffix = format!(":{tag}");
    let named = |d: &Descriptor, matches: &dyn Fn(&str) -> bool| {
        d.annotations.get(REF_NAME).is_some_and(|name| matches(name))
    };
    let at = manifests
        .iter()
        .position(|d| named(d, &|name| name == tag))
        .or_else(|| manifests.iter().position(|d| named(d, &|name| name.ends_with(&suffix))));
    match at {
        Some(at) => Ok(manifests.remove(at)),
        None => Err(bad(format!(
            "{}: no image tagged {tag}; the layout has {}",
            layout.display(),
            if names.is_empty() { "no tags".to_string() } else { names.join(", ") }
        ))),
    }
}

/// The entry of an index for linux/amd64.
fn for_this_machine(index: Index) -> Result<Descriptor, Error> {
    index
        .manifests
        .into_iter()
        .find(|d| d.platform.as_ref().is_some_and(|p| p.os == "linux" && p.architecture == "amd64"))
        .ok_or_else(|| bad("the image has no manifest for linux/amd64"))
}

fn image_of(layout: &Path, manifest: Manifest) -> Result<Image, Error> {
    if manifest.config.media_type != OCI_CONFIG && manifest.config.media_type != DOCKER_CONFIG {
        return Err(bad(format!("{} is not an image config", manifest.config.media_type)));
    }
    let config: Config = parse(&read_blob(layout, &manifest.config)?, &manifest.config.digest)?;
    if config.os != "linux" || config.architecture != "amd64" {
        return Err(bad(format!(
            "the image is for {}/{}, and hull runs linux/amd64",
            config.os, config.architecture
        )));
    }
    if config.rootfs.kind != "layers" || config.rootfs.diff_ids.len() != manifest.layers.len() {
        return Err(bad("the image's config does not list a diff id for each layer"));
    }
    let mut layers = Vec::new();
    for (layer, diff_id) in manifest.layers.into_iter().zip(config.rootfs.diff_ids) {
        let compression = compress::of_media_type(&layer.media_type).ok_or_else(|| {
            bad(format!("{} is not a layer media type hull reads", layer.media_type))
        })?;
        if digest::hex_of(&diff_id).is_none() {
            return Err(bad(format!("{diff_id} is not a sha256 diff id")));
        }
        layers.push(Layer {
            blob: blob_path(layout, &layer.digest)?,
            digest: layer.digest,
            size: layer.size,
            compression,
            diff_id,
        });
    }
    Ok(Image { layers })
}

fn parse<T: for<'a> Deserialize<'a>>(bytes: &[u8], what: &str) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|why| bad(format!("{what}: {why}")))
}

fn read_file(path: &Path) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(JSON_MAX).read_to_end(&mut bytes))
        .map_err(|why| Error::io(path.display(), why))?;
    Ok(bytes)
}

/// The bytes of a manifest, index or config blob, once its size and
/// digest are right.
fn read_blob(layout: &Path, descriptor: &Descriptor) -> Result<Vec<u8>, Error> {
    let path = blob_path(layout, &descriptor.digest)?;
    if descriptor.size > JSON_MAX {
        return Err(bad(format!("{}: too large for a manifest or config", descriptor.digest)));
    }
    let bytes = read_file(&path)?;
    if bytes.len() as u64 != descriptor.size {
        return Err(bad(format!(
            "{}: {} bytes, but the manifest says {}",
            path.display(),
            bytes.len(),
            descriptor.size
        )));
    }
    if digest::of(&bytes) != descriptor.digest {
        return Err(bad(format!("{}: its digest is not {}", path.display(), descriptor.digest)));
    }
    Ok(bytes)
}

/// Checks that the layer blob has the digest and size the manifest gives.
///
/// # Errors
///
/// Fails when the file cannot be read or either does not match.
pub(crate) fn verify(layer: &Layer) -> Result<(), Error> {
    let file = File::open(&layer.blob).map_err(|why| Error::io(layer.blob.display(), why))?;
    let (found, size) = Hashing::new(io::BufReader::new(file))
        .finish()
        .map_err(|why| Error::io(layer.blob.display(), why))?;
    if size != layer.size {
        return Err(bad(format!(
            "{}: {size} bytes, but the manifest says {}",
            layer.blob.display(),
            layer.size
        )));
    }
    if found != layer.digest {
        return Err(bad(format!("{}: its digest is not {}", layer.blob.display(), layer.digest)));
    }
    Ok(())
}
