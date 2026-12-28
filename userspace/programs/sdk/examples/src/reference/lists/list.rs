// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list, by a playlist whose songs are selected, moved and searched.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{MarkKind, Visible};

use crate::reference::roles;
use crate::shown;

#[derive(Clone, PartialEq)]
struct Song {
    id: u32,
    title: &'static str,
}

struct Playlist {
    songs: Vec<Song>,
    selected: Selection<u32>,
    playing: Option<u32>,
    /// The song that is still on its way.
    coming: Option<u32>,
    covers_wanted: Keys<u32>,
}

impl Default for Playlist {
    fn default() -> Playlist {
        let titles = ["Blue Hour", "Low Tide", "Paper Boats", "Northern Line", "Late Harvest"];
        let songs = (1..).zip(titles).map(|(id, title)| Song { id, title }).collect();
        let mut selected = Selection::default();
        selected.select(2);
        Playlist { songs, selected, playing: None, coming: None, covers_wanted: Keys::new() }
    }
}

#[derive(Commands)]
enum SongCommand {
    /// Plays a song.
    Play(u32),
    /// Stops the download of a song.
    Stop(u32),
    /// Selects songs.
    #[command(internal)]
    Select(SelectionChange<u32>),
    /// Moves songs.
    #[command(internal)]
    Move(Move<u32>),
    /// Loads the covers of the songs in view.
    #[command(internal)]
    Show(Visible<u32>),
}

impl Playlist {
    fn songs(&self) -> &[Song] {
        &self.songs
    }

    fn row(&self, song: &Song) -> Element<SongCommand> {
        row![text(Text::data(song.title))].padding(Space::Related)
    }

    // ANCHOR: RowState
    /// A song that is still on its way says so, and has a button to stop it.
    fn state(&self, song: &Song) -> RowState<SongCommand> {
        if self.coming == Some(song.id) {
            RowState::busy(t!("song-coming")).button(t!("song-stop"), SongCommand::Stop(song.id))
        } else {
            RowState::plain()
        }
    }
    // ANCHOR_END: RowState

    // ANCHOR: MarkKind
    /// Marks the song that plays on the scroll bar, by its title.
    fn marks(&self) -> Vec<ScrollMark<SongCommand>> {
        let playing = self.songs.iter().filter(|song| Some(song.id) == self.playing);
        let mark =
            |song: &Song| ScrollMark::at_key(song.id, MarkKind::Label(Text::data(song.title)));
        playing.map(mark).collect()
    }
    // ANCHOR_END: MarkKind

    // ANCHOR: Move
    // ANCHOR: Place
    fn move_songs(&mut self, moved: Move<u32>) {
        let (taken, mut songs): (Vec<Song>, Vec<Song>) =
            self.songs.drain(..).partition(|song| moved.keys.contains(&song.id));
        let at = match moved.to {
            Place::Before(id) => songs.iter().position(|song| song.id == id),
            _ => None,
        };
        let at = at.unwrap_or(songs.len());
        songs.splice(at..at, taken);
        self.songs = songs;
    }
    // ANCHOR_END: Place
    // ANCHOR_END: Move

    // ANCHOR: Visible
    /// Wants the covers of the songs in sight, and of those coming next.
    fn want_covers(&mut self, visible: &Visible<u32>) {
        self.covers_wanted = visible.keys().iter().chain(visible.ahead().iter()).copied().collect();
    }
    // ANCHOR_END: Visible
}

impl Component for Playlist {
    type Command = SongCommand;

    fn view(&self) -> Element<SongCommand> {
        // ANCHOR: list
        // ANCHOR: Selection
        list(Self::songs, Self::row)
            .key_by(|song: &Song| song.id)
            .selection(&self.selected, SongCommand::Select)
            // ANCHOR_END: Selection
            .on_activate(SongCommand::Play)
            // ANCHOR_END: list
            .reorder(SongCommand::Move)
            .on_visible(SongCommand::Show)
            .marks(Self::marks)
            .row_state(Self::state)
            .accessible_name(t!("song-songs"))
    }

    fn run(&mut self, command: SongCommand, _cx: &mut Cx<Self>) {
        match command {
            SongCommand::Play(id) => self.playing = Some(id),
            SongCommand::Stop(_) => self.coming = None,
            // ANCHOR: SelectionChange
            SongCommand::Select(change) => self.selected.apply(change),
            // ANCHOR_END: SelectionChange
            SongCommand::Move(moved) => self.move_songs(moved),
            SongCommand::Show(visible) => self.want_covers(&visible),
        }
    }
}

#[dukui::preview]
fn list_picture() -> App {
    shown(Playlist::default, 260.0, 190.0)
}

#[dukui::preview]
fn selection_picture() -> App {
    list_picture()
}

#[test]
fn a_click_selects_one_song() {
    let mut app = TestApp::showing(Playlist::default());
    app.click(Role::ListItem, "Paper Boats");
    assert!(app.find(Role::ListItem, "Paper Boats").is_selected());
    assert!(!app.find(Role::ListItem, "Low Tide").is_selected());
}

#[test]
fn a_download_is_stopped_at_its_song() {
    let mut app = TestApp::showing(Playlist { coming: Some(3), ..Playlist::default() });
    assert!(app.find(Role::ListItem, "Paper Boats").is_busy());
    app.press("Tab Enter");
    assert!(!app.find(Role::ListItem, "Paper Boats").is_busy());
}

#[test]
fn the_songs_are_read_as_a_list() {
    let mut app = TestApp::new(list_picture());
    roles::hold(&mut app, &[("list", Role::List, "Songs")]);
}
