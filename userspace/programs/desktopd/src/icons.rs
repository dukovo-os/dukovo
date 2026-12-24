// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps' icons, drawn once at each size they show at.
//!
//! An icon comes from the system's folder or from bundled, and is drawn
//! away from the panels' thread. Until it is there, and where there is
//! none or it cannot be drawn, the plain program's shows.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dukui::image::Image;
use dukui::style::Color;
use dukui_render::icon::SYSTEM_ICONS;

use crate::apps::{App, Apps, fetch_icon, read_icon};

/// The color a button glows in whose icon has none of its own.
const PLAIN_GLOW: Color = Color::rgb8(120, 200, 255);

/// How far apart a pixel's channels are, of 255, for its color to count.
const COLORED: u8 = 48;

/// A size that icons show at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// On the taskbar and in lists.
    Bar,
    /// On a tile of the Super menu.
    Tile,
    /// Beside an app's details.
    Large,
    /// On the desktop, at this many points.
    Desktop(u16),
}

impl Side {
    /// How wide and high it is, in points.
    #[must_use]
    pub const fn points(self) -> f64 {
        match self {
            Side::Bar => 26.0,
            Side::Tile => 34.0,
            Side::Large => 72.0,
            Side::Desktop(points) => points as f64,
        }
    }
}

/// An app's icon at one size.
#[derive(Clone, Debug)]
pub struct Icon {
    /// The picture.
    pub image: Image,
    /// The color that most of it has, for the light around it.
    pub glow: Color,
}

/// Where an icon's file is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum File {
    System(PathBuf),
    Bundle { id: String, file: String },
}

impl File {
    fn of(app: &App) -> Option<File> {
        let launcher = &app.launcher;
        if launcher.icon.is_empty() {
            return None;
        }
        Some(if app.own.is_some() && !launcher.icon.starts_with('/') {
            File::System(Path::new(SYSTEM_ICONS).join(format!("{}.svg", launcher.icon)))
        } else if app.elevates() {
            File::System(launcher.icon.clone().into())
        } else {
            File::Bundle { id: launcher.id.clone(), file: launcher.icon.clone() }
        })
    }

    fn read(&self, bundled: &Path) -> io::Result<Vec<u8>> {
        match self {
            File::System(path) => read_icon(path),
            File::Bundle { id, file } => fetch_icon(bundled, id, file),
        }
    }
}

/// Icons to be drawn, which [`Work::draw`] does on any thread.
#[derive(Debug)]
pub struct Work {
    bundled: PathBuf,
    scale: f64,
    wanted: Vec<(String, File, Vec<Side>)>,
}

/// The icons that a piece of work drew.
#[derive(Clone, Debug)]
pub struct Made {
    scale: f64,
    icons: Arc<[(String, Side, Icon)]>,
    /// Why one could not be drawn, in words for the system log.
    pub failed: Vec<String>,
}

impl PartialEq for Made {
    fn eq(&self, other: &Made) -> bool {
        Arc::ptr_eq(&self.icons, &other.icons)
    }
}

impl Work {
    /// Draws them.
    #[must_use]
    pub fn draw(self) -> Made {
        let mut icons = Vec::new();
        let mut failed = Vec::new();
        for (id, file, sides) in self.wanted {
            let drawn = file.read(&self.bundled).and_then(|bytes| {
                let draw = |side| draw(&bytes, side, self.scale).map(|icon| (side, icon));
                sides.into_iter().map(draw).collect::<io::Result<Vec<_>>>()
            });
            match drawn {
                Ok(drawn) => {
                    icons.extend(drawn.into_iter().map(|(side, icon)| (id.clone(), side, icon)));
                }
                Err(why) => failed.push(format!("the icon of {id} is not shown: {why}")),
            }
        }
        Made { scale: self.scale, icons: icons.into(), failed }
    }
}

fn draw(bytes: &[u8], side: Side, scale: f64) -> io::Result<Icon> {
    let pixels = (side.points() * scale).ceil().clamp(1.0, 1024.0) as u16;
    let image = Image::decode_within(bytes, pixels, pixels).map_err(io::Error::other)?;
    // The first frame that shows it has nothing left to convert.
    image.prepare();
    let glow = glow(image.drawn_pixels());
    Ok(Icon { image, glow })
}

/// The mean of the pixels that have a color, made as light as a light is.
fn glow(pixels: &[u8]) -> Color {
    let mut sum = [0_u64; 3];
    for pixel in pixels.as_chunks::<4>().0 {
        let channels = [pixel[0], pixel[1], pixel[2]];
        let (least, most) =
            channels.iter().fold((u8::MAX, 0), |(least, most), &c| (least.min(c), most.max(c)));
        if most - least >= COLORED {
            for (sum, channel) in sum.iter_mut().zip(channels) {
                *sum += u64::from(channel);
            }
        }
    }
    let most = sum.iter().copied().max().unwrap_or(0);
    if most == 0 {
        return PLAIN_GLOW;
    }
    let [red, green, blue] = sum.map(|channel| (channel as f64 / most as f64) as f32);
    // Pure hues are lifted, so that the light is one and not a stain.
    Color::mix(Color::srgb(red, green, blue), Color::rgb8(255, 255, 255), 0.2)
}

/// The icons there are.
#[derive(Debug, Default)]
pub struct Icons {
    /// Whether the icons of bundles are left out.
    plain: bool,
    /// How many pixels a point has where most are needed.
    scale: f64,
    /// Each app's file, and what was drawn from it.
    held: HashMap<String, Held>,
}

#[derive(Debug)]
struct Held {
    file: File,
    drawn: HashMap<Side, Icon>,
}

impl Icons {
    /// Icons without those of bundles.
    #[must_use]
    pub fn plain() -> Icons {
        Icons { plain: true, ..Icons::default() }
    }

    /// Takes in the list `apps`, of which those named in `updated` have a
    /// new version, for screens with `scale` pixels to a point, and says
    /// what is to be drawn now, reading from bundled at `bundled`.
    pub fn list(
        &mut self,
        apps: &Apps,
        updated: &[String],
        scale: f64,
        bundled: &Path,
    ) -> Option<Work> {
        let other = self.scale != scale;
        self.scale = scale;
        let before = std::mem::take(&mut self.held);
        let mut before: HashMap<String, Held> =
            before.into_iter().filter(|(id, _)| !updated.contains(id)).collect();
        let mut wanted = Vec::new();
        for app in apps.all() {
            let id = &app.launcher.id;
            let left_out = |file: &File| self.plain && matches!(file, File::Bundle { .. });
            let Some(file) = File::of(app).filter(|file| !left_out(file)) else { continue };
            let held = before.remove(id).filter(|held| held.file == file);
            if held.is_none() || other {
                // What was drawn at another scale shows until it is anew.
                let mut sides = vec![Side::Bar, Side::Tile];
                let others = held.iter().flat_map(|held| held.drawn.keys().copied());
                sides.extend(others.filter(|side| !matches!(side, Side::Bar | Side::Tile)));
                wanted.push((id.clone(), file.clone(), sides));
            }
            let held = held.unwrap_or_else(|| Held { file, drawn: HashMap::new() });
            self.held.insert(id.clone(), held);
        }
        self.work(wanted, bundled)
    }

    /// What is to be drawn for `id` to show large, if it was not yet.
    #[must_use]
    pub fn enlarge(&self, id: &str, bundled: &Path) -> Option<Work> {
        let held = self.held.get(id).filter(|held| !held.drawn.contains_key(&Side::Large))?;
        self.work(vec![(id.to_owned(), held.file.clone(), vec![Side::Large])], bundled)
    }

    fn work(&self, wanted: Vec<(String, File, Vec<Side>)>, bundled: &Path) -> Option<Work> {
        let work = Work { bundled: bundled.to_owned(), scale: self.scale, wanted };
        (!work.wanted.is_empty()).then_some(work)
    }

    /// What is to be drawn for the apps `ids` to stand on the desktop at
    /// `side`, if it was not yet.
    #[must_use]
    pub fn stand(&self, ids: &[String], side: Side, bundled: &Path) -> Option<Work> {
        let wanted = ids.iter().filter_map(|id| {
            let held = self.held.get(id).filter(|held| !held.drawn.contains_key(&side))?;
            Some((id.clone(), held.file.clone(), vec![side]))
        });
        self.work(wanted.collect(), bundled)
    }

    /// Takes in what was drawn. What was drawn for a scale that is no more
    /// is dropped: the icons are being drawn again.
    pub fn made(&mut self, made: &Made) {
        if made.scale != self.scale {
            return;
        }
        for (id, side, icon) in &*made.icons {
            if let Some(held) = self.held.get_mut(id) {
                // The desktop has one size at a time.
                if matches!(side, Side::Desktop(_)) {
                    held.drawn.retain(|other, _| !matches!(other, Side::Desktop(_)));
                }
                held.drawn.insert(*side, icon.clone());
            }
        }
    }

    /// The icon of the app `id` at `side`, or at a size near it while that
    /// is being drawn.
    #[must_use]
    pub fn get(&self, id: &str, side: Side) -> Option<&Icon> {
        let drawn = &self.held.get(id)?.drawn;
        [side, Side::Large, Side::Tile, Side::Bar].iter().find_map(|side| drawn.get(side))
    }

    /// The color the button of the app `id` glows in.
    #[must_use]
    pub fn glow(&self, id: Option<&str>) -> Color {
        id.and_then(|id| self.get(id, Side::Bar)).map_or(PLAIN_GLOW, |icon| icon.glow)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use launchers::{Launcher, System};

    use super::*;
    use crate::text::Language;

    #[test]
    fn an_own_launchers_icon_is_a_picture_or_one_of_the_systems_set() {
        let icons = [("", None), ("backup", Some("/system/resources/icons/backup.svg"))];
        for (icon, path) in icons.into_iter().chain([("/u/me.png", Some("/u/me.png"))]) {
            let own = launchers::own::Own {
                file: "a".into(),
                name: "A".into(),
                icon: icon.into(),
                ..launchers::own::Own::default()
            };
            let apps = Apps::join(&[], &[], &[own], &Language::new("en"));
            let file = File::of(apps.get("own/a").unwrap());
            assert_eq!(file, path.map(|path| File::System(path.into())), "{icon}");
        }
    }

    #[test]
    fn plain_icons_leave_out_those_of_bundles() {
        let launcher = |id: &str| Launcher {
            id: id.into(),
            name: id.into(),
            icon: "/nonexistent/icon.svg".into(),
            ..Launcher::default()
        };
        let system = System {
            launcher: launcher("terminal"),
            program: "/system/commands/terminal".into(),
            arguments: Vec::new(),
            task_arguments: BTreeMap::new(),
            pages: Vec::new(),
        };
        let apps = Apps::join(&[launcher("a.b/main")], &[system], &[], &Language::new("en"));
        // Neither file is there, so what could not be drawn is what was tried.
        let tried = |mut icons: Icons| {
            let work = icons.list(&apps, &[], 1.0, Path::new("/nonexistent/socket")).unwrap();
            let failed = work.draw().failed;
            ["terminal", "a.b/main"].map(|id| failed.iter().any(|why| why.contains(id)))
        };
        assert_eq!(tried(Icons::default()), [true, true]);
        assert_eq!(tried(Icons::plain()), [true, false]);
    }
}
