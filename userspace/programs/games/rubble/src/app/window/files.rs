// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's own walls as the window has them: into the builder and out of
//! it, copied, taken out, and read from files.

use super::*;
use crate::kept::shelf::MOST;

/// The person's own walls.
impl Rubble {
    /// Shows `wall` in the builder.
    pub(super) fn build(&mut self, id: Option<String>, wall: Wall, cx: &mut Cx<Rubble>) {
        self.put_away(cx);
        let builder = Builder::new(id, wall);
        builder.holds_on(cx);
        self.builder = Some(Part::new(builder));
        self.show_builder(cx);
    }

    /// Plays the wall in the builder, which is neither kept nor counted.
    pub(super) fn try_it(&mut self, cx: &mut Cx<Rubble>) {
        let Some(builder) = &self.builder else { return };
        let wall = Box::new(builder.draft.wall().clone());
        let choice = Choice::Wall { wall, speed: self.preferences.get().speed };
        let help = self.preferences.get().help;
        match Game::new(choice, help, cx.random()) {
            Ok(game) => {
                self.hint = Hint::Brief;
                self.put_on_table(Kept { game: Arc::new(game), wall: None }, cx);
                if let Some(played) = &mut self.played {
                    (played.is_trial, self.trial) = (true, self.games);
                }
            }
            Err(error) => cx.fail(Text::data(&error.to_string())),
        }
    }

    /// Puts `wall` among the person's own, under an ID that is none of those
    /// just `given`.
    pub(super) fn add(&mut self, wall: Wall, given: &[String], cx: &mut Cx<Rubble>) -> String {
        let id = self.shelf.get().free_id(wall.name(), given);
        let wall = Some(Arc::new(wall));
        cx.send(&self.shelf, ShelfCommand::Put { id: id.clone(), wall });
        self.walls_chosen.select(id.clone());
        id
    }

    pub(super) fn copy(&mut self, cx: &mut Cx<Rubble>) {
        let Some(wall) = self.wall_at_hand() else { return };
        let copied = cx.words(&t!("copy-of", name = Text::data(wall.name())));
        let mut draft = crate::walls::Draft::new(Wall::clone(&wall));
        draft.rename(&copied);
        let wall = draft.wall().clone();
        let id = self.add(wall.clone(), &[], cx);
        if self.builder.is_some() {
            self.build(Some(id), wall, cx);
        }
    }

    pub(super) fn take_out(&mut self, cx: &mut Cx<Rubble>) {
        let Some(id) = self.walls_chosen.first().cloned() else { return };
        self.walls_chosen.clear();
        cx.send(&self.shelf, ShelfCommand::RemoveWall(id));
    }

    /// Reads `files` in a task, but for those of the person's own walls: a
    /// card that is let go where it was taken up is no new wall.
    pub(super) fn read(&mut self, mut files: Vec<FileRef>, cx: &mut Cx<Rubble>) {
        files.retain(|file| !self.shelf.get().keeps(file));
        if files.is_empty() {
            return;
        }
        let work = move || {
            // One more than there can be, so that the person hears of it.
            let files = files.iter().take(MOST + 1);
            let read: Vec<ReadFile> = files.map(|file| (file.name(), read_one(file))).collect();
            Carried::new(read)
        };
        cx.spawn_blocking(work, AppCommand::WereRead);
    }

    /// Takes the files that came, once the person's own walls are here: a
    /// file can open the app, and another window can have the games.
    pub(super) fn take_files(&mut self, cx: &mut Cx<Rubble>) {
        if self.came.is_empty() || !self.shelf.get().is_here() {
            return;
        }
        let mut room = self.shelf.get().room();
        let mut taken: Vec<String> = Vec::new();
        for (file, wall) in std::mem::take(&mut self.came) {
            let why = match wall {
                Ok(wall) if room > 0 => {
                    room -= 1;
                    let id = self.add(wall, &taken, cx);
                    taken.push(id);
                    continue;
                }
                Ok(_) => Why::Full,
                Err(why) => why,
            };
            self.trouble.get_or_insert(Trouble { file, why });
        }
        let waits = |played: &Played| !played.is_trial && !played.has_begun();
        if self.played.as_ref().is_some_and(waits) {
            // The walls are to be seen, and there is no game to keep.
            self.leave(cx);
        }
        self.pause();
        if !taken.is_empty() {
            cx.send(&self.preferences, PreferencesCommand::Mode(Mode::Walls));
            cx.show_note(t!("walls-taken", count = taken.len()));
        }
    }
}

/// The wall in a stranger's `file`, which isn't read at all if it is too
/// large for one.
fn read_one(file: &FileRef) -> Result<Wall, Why> {
    let about = file.metadata_blocking().map_err(Why::Unread)?;
    if about.size() > MOST_BYTES as u64 {
        return Err(Why::TooLarge);
    }
    read(&file.read_blocking().map_err(Why::Unread)?).map_err(Why::Wrong)
}
