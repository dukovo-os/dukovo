// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fonts that bundles bring for every program (ADR 1313).
//!
//! bundled opens none of them: the confined unpacker holds each to its index
//! (`dkv::fonts`), and a program that shows text reads them. What is here says
//! where they are. [`link`] keeps a link by the ID of each bundle for everyone
//! that brings fonts in `/applications/.fonts`, which `font_index::folders`
//! lists in every program, and it is made again after each install and
//! removal and at bundled's start, as the links of the commands are.

use std::io;
use std::path::Path;

use font_index::folders::BUNDLES;
use manifest::bundle::Manifest;

use super::{EVERYONE, installed_manifest, open_place, set_root};
use crate::bundles::folder::Dir;
use crate::bundles::names;
use crate::bundles::registry::{Place, Registry};

/// Why the bundle of `manifest` is not installed for `place`: one that brings
/// fonts is for everyone, as each program of the computer reads one list of
/// them.
pub(super) fn refusal(manifest: &Manifest, place: Place) -> Option<String> {
    (manifest.fonts().is_some() && place != Place::Everyone).then(|| {
        format!(
            "not installed: {} brings fonts, which are installed for everyone on the computer: \
             an administrator does that with `elevate bundle install --for-everyone`",
            manifest.id
        )
    })
}

/// Has [`BUNDLES`] hold a link for each bundle of `registry` that brings fonts
/// for everyone, and no other. The folder is made with the first of them.
pub(super) fn link(registry: &Registry) -> Result<(), String> {
    let (places, path) = open_place(Place::Everyone)?;
    let mut wanted = Vec::new();
    for installed in registry.installed.iter().filter(|i| i.place == Place::Everyone) {
        let Ok(manifest) = installed_manifest(registry, Place::Everyone, &installed.id) else {
            continue;
        };
        if let Some(folder) = manifest.fonts() {
            let at = names::entry(&places, &installed.id, &registry.folder_of(&installed.id))
                .map_err(|e| format!("{path}/{}: {e}", installed.id))?;
            wanted.push((installed.id.clone(), format!("{path}/{at}/{folder}")));
        }
    }
    let name = Path::new(BUNDLES).strip_prefix(EVERYONE).map_err(|e| e.to_string())?;
    let failed = |e: std::io::Error| format!("{BUNDLES}: {e}");
    match places.stat_at(name).map_err(failed)? {
        None if wanted.is_empty() => return Ok(()),
        None => {
            places.make(name, 0o755).map_err(failed)?;
            set_root(places.dir_at(name).map_err(failed)?, 0o755).map_err(failed)?;
        }
        Some(st) if st.st_mode & libc::S_IFMT == libc::S_IFDIR && st.st_uid == 0 => {}
        Some(_) => return Err(format!("{BUNDLES} is not bundled's, so it links nothing there")),
    }
    keep_links(&places.dir_at(name).map_err(failed)?, &wanted).map_err(failed)
}

/// Has the folder `links` hold a link for each of `wanted`, a name and where
/// it leads, and nothing else. One that is right already stays, as programs
/// read them at any time.
fn keep_links(links: &Dir, wanted: &[(String, String)]) -> io::Result<()> {
    for name in links.names()? {
        let leads = links.read_link(&name)?;
        let stays =
            wanted.iter().any(|(id, to)| *id == name && leads.as_deref() == Some(to.as_ref()));
        if !stays {
            links.unlink(&name)?;
        }
    }
    for (id, to) in wanted {
        if links.stat_at(id)?.is_none() {
            links.symlink(to, id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
