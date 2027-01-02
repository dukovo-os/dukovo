// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person does in a chooser beside going through the files. What
//! they chose is looked at on the disk first, apart from the window: docd
//! takes real paths, and a file with the name of a new one is asked about.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dukui::format;
use dukui::prelude::*;
use file_kit::list::Item;
use file_kit::names::Name;
use file_kit::naming;
use file_kit::places::Where;
use file_kit::work::{Failure, words};
use file_work::apps::{How, NotInPlace, Refused};
use file_work::plan::Seen;
use file_work::said::Why;
use file_work::{join, names, split};

use super::{Chooser, Foot, OnChoosing};
use crate::commands::AtlasCommand;
use crate::pane::{Left, Sight};
use crate::window::Atlas;

/// How many names are tried until one is free.
const TRIES: usize = 1000;

/// What is where the choice leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// These are the real paths, and nothing is in the way.
    Free(Vec<String>),
    /// A folder has the name that was typed, at this path.
    Folder(String),
    /// A file has it.
    Taken(Taken),
    /// A link has it that leads nowhere: the file would come where it leads.
    Link(String),
    /// It cannot be looked at, for this reason.
    Trouble(String),
}

/// The file that has the name to save under.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    /// Its real path.
    pub path: String,
    /// Its name.
    pub name: String,
    /// A path beside it that is free, if one was found.
    pub beside: Option<String>,
    /// When it was changed.
    pub changed: Option<DateTime>,
    /// The file as it was then: docd replaces no other.
    pub seen: Seen,
}

fn says(said: OnChoosing) -> AtlasCommand {
    AtlasCommand::Choosing(said)
}

impl Atlas {
    /// Something was said in the chooser.
    pub(crate) fn chooses(&mut self, said: OnChoosing, cx: &mut Cx<Atlas>) {
        let Some(chooser) = self.chooser.as_deref_mut() else { return };
        match said {
            OnChoosing::Shows(at) | OnChoosing::Kind(at) => {
                chooser.turn_to(at as usize);
                let only = chooser.only();
                self.halves_mut().iter_mut().for_each(|pane| pane.show_only(&only, cx));
            }
            OnChoosing::Name(text) if matches!(&text[..], "/" | "~") => {
                // A path begins so, and no name does.
                chooser.name.clear();
                self.write_address(text, cx);
            }
            OnChoosing::Name(text) => chooser.named(text),
            OnChoosing::Accept(_) => self.accept(cx),
            OnChoosing::Cancel | OnChoosing::Back if matches!(chooser.foot, Foot::Replace(_)) => {
                chooser.foot = Foot::Buttons;
                cx.focus(super::view::NAME);
            }
            OnChoosing::Cancel | OnChoosing::Back | OnChoosing::Gone => cx.close_window(),
            OnChoosing::Replace => {
                if let Foot::Replace(taken) = &chooser.foot {
                    let (path, seen) = (taken.path.clone(), taken.seen);
                    self.give(vec![path], Some(seen), cx);
                }
            }
            OnChoosing::KeepBoth(path) => self.give(vec![path], None, cx),
            // On a slow drive the person may be at something else by now.
            OnChoosing::Found(choice, found) if choice == chooser.choice => self.found(found, cx),
            OnChoosing::Found(..) => {}
            OnChoosing::Taken(_, Ok(())) => cx.close_window(),
            OnChoosing::Taken(choice, Err(why)) => {
                chooser.foot = Foot::Buttons;
                let is_another =
                    matches!(why, Failure::App(Refused::Failed(Why::Taken | Why::Changed)));
                if is_another && chooser.saves() && choice == chooser.choice {
                    // The file came, or was changed, while the person looked:
                    // they are asked about the one that is there now.
                    self.accept(cx);
                } else if let Failure::App(Refused::InPlace(why)) = why
                    && is_of_the_folder(why)
                    && choice == chooser.choice
                {
                    chooser.kept = Some(why);
                } else {
                    self.trouble = Some(words::refused(&why, self.common.get().places()));
                }
            }
            OnChoosing::May(of, may) => {
                if self.folder_to_give().is_some_and(|folder| folder == of)
                    && let Some(chooser) = self.chooser.as_deref_mut()
                {
                    chooser.kept = may.err();
                }
            }
            OnChoosing::Along(of, along) => {
                if self.chosen_paths() == of
                    && let Some(chooser) = self.chooser.as_deref_mut()
                {
                    chooser.along = along;
                }
            }
            OnChoosing::Heard => {}
        }
    }

    /// Other files were chosen in the list.
    pub(crate) fn chose_others(&mut self, cx: &mut Cx<Atlas>) {
        if self.chooser.is_none() {
            return;
        }
        self.trouble = None;
        let chosen = self.used().chosen_items();
        let chooser = self.chooser.as_deref_mut().filter(|chooser| chooser.saves());
        if let (Some(chooser), [file]) = (chooser, &chosen[..])
            && !file.is_folder()
        {
            chooser.named(file.name.to_string());
        }
        self.follow_choice(cx);
    }

    /// What is at the foot is about the files that are chosen now and the
    /// folder they are in, however those came to be others.
    pub(crate) fn follow_choice(&mut self, cx: &mut Cx<Atlas>) {
        let Some(chooser) = self.chooser.as_deref() else { return };
        let pane = self.used();
        let (place, keys) = (pane.place(), pane.chosen().keys());
        if chooser.about.0 == *place && chooser.about.1 == keys {
            return;
        }
        let about = (place.clone(), keys);
        let is_files = pane.chosen_items().iter().all(|item| !item.is_folder());
        let Some(chooser) = self.chooser.as_deref_mut() else { return };
        chooser.about = about;
        chooser.along.clear();
        chooser.kept = None;
        chooser.thinks_again();
        if chooser.how == How::FolderInPlace {
            self.ask_may(cx);
        } else if is_files && !chooser.saves() {
            self.ask_along(cx);
        }
    }

    /// Goes to the folder of the files at `paths`, which another program had
    /// and were dropped here, and has them chosen there. They stay where they
    /// are.
    pub(crate) fn go_to_files(&mut self, paths: &[String], cx: &mut Cx<Atlas>) {
        let takes_one = self.chooser.as_deref().is_none_or(Chooser::takes_one);
        let Some((folder, _)) = paths.first().and_then(|path| split(path)) else { return };
        let here = paths.iter().filter_map(|path| split(path)).filter(|(of, _)| *of == folder);
        let most = if takes_one { 1 } else { paths.len() };
        let chosen: Vec<Name> = here.take(most).map(|(_, name)| name.into()).collect();
        let sight = chosen.first().cloned().map(Sight::Anywhere);
        self.use_goes(Where::Folder(folder.to_owned()), Left { chosen, sight }, cx);
    }

    /// The file `item` at `path` was opened in the window of its preview,
    /// under which the person may have gone elsewhere since.
    pub(crate) fn open_previewed(&mut self, item: &Item, path: String, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let folder = pane.path().unwrap_or("/");
        if pane.get(&item.key).is_some_and(|here| here.path(folder) == path) {
            self.open_in_chooser(&[Arc::clone(&item.key)], cx);
        } else {
            self.go_to_files(&[path], cx);
        }
    }

    /// Asks docd what goes along with the files that are chosen, if the
    /// program sees nothing else.
    fn ask_along(&self, cx: &mut Cx<Atlas>) {
        let Some(chooser) = self.chooser.as_deref().filter(|chooser| chooser.app.is_some()) else {
            return;
        };
        let (number, paths) = (chooser.number, self.chosen_paths());
        if paths.is_empty() {
            return;
        }
        let docd = self.common.get().docd().clone();
        let ask = async move { (docd.along(number, paths.clone()).await, paths) };
        cx.spawn(ask, |(along, paths)| says(OnChoosing::Along(paths, along.unwrap_or_default())))
            .replacing("choosing.along");
    }

    /// Asks docd whether the program may work in the folder that it would get,
    /// so that the person reads why not before they press anything.
    pub(crate) fn ask_may(&self, cx: &mut Cx<Atlas>) {
        let chooser = self.chooser.as_deref().filter(|chooser| chooser.how == How::FolderInPlace);
        let (Some(chooser), Some(folder)) = (chooser, self.folder_to_give()) else { return };
        let (number, docd) = (chooser.number, self.common.get().docd().clone());
        let ask = async move { (docd.may_choose(number, folder.clone()).await, folder) };
        cx.spawn(ask, |(may, folder)| {
            let kept = match may {
                Err(Failure::App(Refused::InPlace(why))) if is_of_the_folder(why) => Err(why),
                // What else there is to say is said once the person chose.
                _ => Ok(()),
            };
            says(OnChoosing::May(folder, kept))
        })
        .replacing("choosing.may");
    }

    /// The rows `keys` were opened: a folder is gone into, and files are the
    /// choice.
    pub(crate) fn open_in_chooser(&mut self, keys: &[Name], cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let folder = pane.path().unwrap_or("/");
        let items: Vec<_> = keys.iter().filter_map(|key| pane.get(key)).collect();
        if let [item] = items[..]
            && item.is_folder()
        {
            let to = Where::Folder(item.path(folder));
            self.use_goes(to, Left::default(), cx);
            return;
        }
        let is_files = !items.is_empty() && items.iter().all(|item| !item.is_folder());
        if is_files {
            let keys = keys.to_vec();
            self.halves_mut().used_mut().chosen_mut().select_keys(keys);
            self.chose_others(cx);
            self.accept(cx);
        }
    }

    /// Why the button that takes the choice does nothing now.
    pub(crate) fn cannot_accept(&self) -> Option<Text> {
        let chooser = self.chooser.as_deref()?;
        if chooser.foot == Foot::Sent {
            return Some(match chooser.how {
                How::FolderInPlace => t!("atlas-chooser-looks-through"),
                _ => t!("atlas-chooser-on-its-way"),
            });
        }
        if let Some(why) = chooser.kept {
            return Some(words::not_in_place(why));
        }
        let pane = self.used();
        match &chooser.how {
            How::Folder | How::FolderToRead | How::FolderInPlace => {
                self.folder_to_give().is_none().then(|| t!("atlas-chooser-no-folder"))
            }
            How::One | How::Many => {
                let chosen = pane.chosen_items();
                if chosen.is_empty() || pane.rows().is_none() {
                    return Some(t!("atlas-chooser-nothing"));
                }
                let has_folder = chosen.iter().any(|item| item.is_folder());
                (has_folder && chosen.len() > 1).then(|| t!("atlas-chooser-files-alone"))
            }
            How::Save(_) => {
                let Where::Folder(path) = pane.place() else {
                    return Some(t!("atlas-chooser-no-folder"));
                };
                let common = self.common.get();
                if pane.rows().is_some_and(|rows| rows.has_rows() && !rows.may().change) {
                    let folder = common.places().words(path);
                    return Some(t!("atlas-chooser-not-here", folder = folder));
                }
                let rules = common.names_at(path);
                naming::wrong(&chooser.full_name(), rules)
            }
        }
    }

    /// The folder that the program gets: the one that is chosen, or else the
    /// one shown.
    pub(super) fn folder_to_give(&self) -> Option<String> {
        let pane = self.used();
        let chosen = pane.chosen_items().into_iter().find(|item| item.is_folder());
        match pane.place() {
            Where::Folder(shown) => {
                Some(chosen.map_or_else(|| shown.clone(), |item| item.path(shown)))
            }
            Where::Search(_) | Where::Recent | Where::Shared => chosen.map(|item| item.path("/")),
            _ => None,
        }
    }

    /// The person is done: looks at what they chose, unless it is a folder
    /// among files, which is gone into.
    fn accept(&mut self, cx: &mut Cx<Atlas>) {
        if self.cannot_accept().is_some() {
            return;
        }
        let Some(chooser) = self.chooser.as_deref_mut() else { return };
        chooser.choice += 1;
        let choice = chooser.choice;
        let Some(chooser) = self.chooser.as_deref() else { return };
        let look: Box<dyn FnOnce() -> Found + Send> = match &chooser.how {
            How::Folder | How::FolderToRead => {
                let Some(folder) = self.folder_to_give() else { return };
                Box::new(move || files(&[folder]))
            }
            // docd says that a link is one, so the path goes there as it is.
            How::FolderInPlace => {
                let Some(folder) = self.folder_to_give() else { return };
                self.give(vec![folder], None, cx);
                return;
            }
            How::One | How::Many => {
                let chosen = self.used().chosen_items();
                if let [folder] = &chosen[..]
                    && folder.is_folder()
                {
                    let folder = folder.key.clone();
                    self.open_in_chooser(&[folder], cx);
                    return;
                }
                let paths = self.chosen_paths();
                Box::new(move || files(&paths))
            }
            How::Save(_) => {
                let Some(folder) = self.used().path().map(str::to_owned) else { return };
                let name = chooser.full_name();
                Box::new(move || new_file(&folder, name))
            }
        };
        let found = move |found| says(OnChoosing::Found(choice, found));
        cx.spawn_blocking(look, found).replacing("choosing.look");
    }

    fn found(&mut self, found: Found, cx: &mut Cx<Atlas>) {
        let Some(chooser) = self.chooser.as_deref_mut() else { return };
        match found {
            Found::Free(paths) => self.give(paths, None, cx),
            Found::Folder(path) => {
                if let How::Save(name) = &chooser.how {
                    chooser.name.clone_from(name);
                }
                self.use_goes(Where::Folder(path), Left::default(), cx);
            }
            Found::Taken(taken) => {
                chooser.foot = Foot::Replace(taken);
                // A second press of Enter replaces nothing.
                cx.focus(super::view::ANOTHER);
            }
            Found::Link(name) => {
                let name = format::file_name(&name).into_owned();
                self.trouble = Some(t!("atlas-chooser-link", name = name));
            }
            Found::Trouble(why) => self.trouble = Some(t!("atlas-chooser-trouble", why = why)),
        }
    }

    /// Tells docd that the person chose what is at `paths`, in place of the
    /// file `over`.
    fn give(&mut self, paths: Vec<String>, over: Option<Seen>, cx: &mut Cx<Atlas>) {
        let docd = self.common.get().docd().clone();
        let Some(chooser) = self.chooser.as_deref_mut() else { return };
        chooser.foot = Foot::Sent;
        let (number, choice) = (chooser.number, chooser.choice);
        cx.spawn(async move { docd.chosen(number, paths, over).await }, move |taken| {
            says(OnChoosing::Taken(choice, taken))
        });
    }
}

/// Whether `why` says what the folder is, so that another has to be chosen.
/// The rest may be otherwise at the next press.
fn is_of_the_folder(why: NotInPlace) -> bool {
    !matches!(why, NotInPlace::Moved | NotInPlace::Failed)
}

/// The real paths of the files or folders at `paths`.
fn files(paths: &[String]) -> Found {
    match paths.iter().map(|path| real(Path::new(path))).collect() {
        Ok(paths) => Found::Free(paths),
        Err(why) => Found::Trouble(why.to_string()),
    }
}

/// What is in the folder at `folder` under the name `name`.
fn new_file(folder: &str, name: String) -> Found {
    let looked = real(Path::new(folder)).and_then(|folder| {
        let path = join(&folder, &name);
        let is = match std::fs::metadata(&path) {
            Ok(is) => is,
            Err(why) if why.kind() == io::ErrorKind::NotFound => {
                return Ok(match std::fs::symlink_metadata(&path) {
                    Ok(_) => Found::Link(name),
                    Err(_) => Found::Free(vec![path]),
                });
            }
            Err(why) => return Err(why),
        };
        if is.is_dir() {
            return Ok(Found::Folder(path));
        }
        Ok(Found::Taken(Taken {
            beside: beside(&path),
            changed: is.modified().ok().map(DateTime::from),
            seen: Seen::from(&is),
            path: real(Path::new(&path))?,
            name,
        }))
    });
    looked.unwrap_or_else(|why| Found::Trouble(why.to_string()))
}

/// A path that is free, for a file that would have the one at `path`.
fn beside(path: &str) -> Option<String> {
    let (folder, name) = split(path).unwrap_or(("/", path));
    let tried = std::iter::successors(Some(names::next(name, false)), |name| {
        Some(names::next(name, false))
    });
    let mut paths = tried.take(TRIES).map(|name| join(folder, &name));
    paths.find(|path| std::fs::symlink_metadata(path).is_err())
}

fn real(path: &Path) -> io::Result<String> {
    let real: PathBuf = path.canonicalize()?;
    real.into_os_string().into_string().map_err(|_| io::ErrorKind::InvalidFilename.into())
}
