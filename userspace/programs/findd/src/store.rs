// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The index on the drive: one SQLite database with every file and folder
//! that can be found, and the words inside files.
//!
//! A thing is known by its number, which stays when it is renamed or
//! moved: a folder that moves is one row that changes, whatever is in it.
//! The words are an FTS5 table that keeps for each word only the numbers
//! of the files that have it, neither their text nor where in it the word
//! is. That is enough to find them, small, and nothing to read a letter
//! out of.
//!
//! One connection writes ([`Store::open`]), and each program that asks has
//! one that reads ([`Store::open_to_read`]). The database has SQLite's
//! rollback journal, not WAL, whose index every reader writes too: a
//! reader waits for a write to end, which takes a few milliseconds.
//!
//! All of it can be made again from the files. So a database that is
//! damaged, or of another version, is not mended but thrown away.

use std::cell::Cell;
use std::fmt::Write;
use std::path::Path;
use std::time::Duration;
use std::{fs, io};

use file_work::is_in;
use finding::class::Class;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Row, params};

/// The version of the tables and of what is taken into them,
/// `PRAGMA user_version`. An index of version 1 may hold what is behind
/// links.
const VERSION: i64 = 2;

/// How long one connection waits for another.
const BUSY: Duration = Duration::from_secs(5);

const TABLES: &str = "
    CREATE TABLE things (
        -- Never that of a thing that is gone, whose watch, words and rank
        -- may still be known somewhere.
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        -- The folder it is in; 0 for a folder that is looked in from the
        -- top, whose name is its whole path.
        folder INTEGER NOT NULL,
        name TEXT NOT NULL,
        class INTEGER NOT NULL,
        ino INTEGER NOT NULL,
        size INTEGER NOT NULL,
        -- When it was changed, in nanoseconds from 1970.
        changed INTEGER NOT NULL,
        -- When anything about it was changed, who may read it included.
        touched INTEGER NOT NULL,
        -- Of a folder: its `changed` when all its names were last taken.
        listed INTEGER NOT NULL DEFAULT 0,
        inside INTEGER NOT NULL DEFAULT 0
    ) STRICT;
    CREATE UNIQUE INDEX things_by_name ON things (folder, name);
    CREATE INDEX things_by_ino ON things (ino);
    CREATE INDEX things_that_wait ON things (changed) WHERE inside = 1;
    CREATE TABLE about (key TEXT PRIMARY KEY, value INTEGER NOT NULL) STRICT, WITHOUT ROWID;
    -- The words come folded and cut already, with spaces between them: of
    -- letters outside ASCII this tokenizer changes nothing.
    CREATE VIRTUAL TABLE words USING fts5 (
        word, content='', contentless_delete=1, detail=none, tokenize='ascii'
    );
";

/// What went wrong with the database.
pub type Error = rusqlite::Error;
/// What the database gives.
pub type Result<T> = rusqlite::Result<T>;

/// The number of a thing.
pub type Id = u32;

/// What is known of the inside of a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Inside {
    /// There is nothing to read in it.
    #[default]
    Nothing = 0,
    /// It waits to be read.
    Waits = 1,
    /// Its words are in the index.
    Read = 2,
    /// It could not be read, and is not tried again until it changes.
    Unreadable = 3,
}

impl Inside {
    const ALL: [Inside; 4] = [Inside::Nothing, Inside::Waits, Inside::Read, Inside::Unreadable];
}

/// What a file or folder is, as the drive says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// What it is for.
    pub class: Class,
    /// Its number on the drive, which stays when it is renamed.
    pub ino: u64,
    /// Its size; 0 for a folder.
    pub size: u64,
    /// When it was changed, in nanoseconds from 1970.
    pub changed: i64,
    /// When anything about it was changed, who may read it included; 0 for a
    /// folder.
    pub touched: i64,
}

/// A file or folder of the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    /// Its number.
    pub id: Id,
    /// The number of the folder it is in, or 0.
    pub folder: Id,
    /// Its name, or its path where `folder` is 0.
    pub name: String,
    /// What it was when it was last looked at.
    pub seen: Seen,
    /// Of a folder, when all in it was last looked at.
    pub listed: i64,
    /// What is known of its inside.
    pub inside: Inside,
}

/// The columns of a [`Thing`], in the order [`thing`] reads them.
const COLUMNS: &str = "id, folder, name, class, ino, size, changed, touched, listed, inside";

fn thing(row: &Row<'_>) -> Result<Thing> {
    let class: u8 = row.get(3)?;
    let inside: u8 = row.get(9)?;
    let ino: i64 = row.get(4)?;
    let size: i64 = row.get(5)?;
    let damaged = |column| Error::IntegralValueOutOfRange(column, 0);
    Ok(Thing {
        id: row.get(0)?,
        folder: row.get(1)?,
        name: row.get(2)?,
        seen: Seen {
            class: Class::WORDS.get(usize::from(class)).ok_or_else(|| damaged(3))?.0,
            ino: ino.cast_unsigned(),
            size: size.cast_unsigned(),
            changed: row.get(6)?,
            touched: row.get(7)?,
        },
        listed: row.get(8)?,
        inside: *Inside::ALL.get(usize::from(inside)).ok_or_else(|| damaged(9))?,
    })
}

/// How many things there are, by what is known of their insides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// All of them.
    pub names: u64,
    /// Those whose words are in the index.
    pub read: u64,
    /// Those that wait to be read.
    pub waiting: u64,
}

impl Counts {
    /// Notes that one more or less file has this known of its inside.
    fn has(&mut self, inside: Inside, more: bool) {
        let count = match inside {
            Inside::Read => &mut self.read,
            Inside::Waits => &mut self.waiting,
            Inside::Nothing | Inside::Unreadable => return,
        };
        *count = if more { *count + 1 } else { *count - 1 };
    }
}

/// The index.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    /// Kept up by whoever writes: counting them all takes too long to do
    /// each time.
    counts: Cell<Counts>,
}

/// Whether `error` says that the database is damaged, and not only that
/// something could not be done.
#[must_use]
pub fn is_damage(error: &Error) -> bool {
    match error {
        Error::SqliteFailure(why, _) => {
            matches!(why.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        }
        Error::IntegralValueOutOfRange(..)
        | Error::InvalidColumnType(..)
        | Error::FromSqlConversionFailure(..)
        | Error::Utf8Error(..) => true,
        _ => false,
    }
}

/// Whether `error` says that the drive is full.
#[must_use]
pub fn is_full(error: &Error) -> bool {
    matches!(error, Error::SqliteFailure(why, _) if why.code == ErrorCode::DiskFull)
}

/// Whether `error` says that another connection kept this one waiting for
/// too long. What was to be done can be tried again.
#[must_use]
pub fn is_busy(error: &Error) -> bool {
    matches!(error, Error::SqliteFailure(why, _) if why.code == ErrorCode::DatabaseBusy)
}

/// Takes the database at `path` away.
///
/// # Errors
///
/// When it is there and cannot be.
pub fn throw_away(path: &Path) -> io::Result<()> {
    let mut journal = path.as_os_str().to_owned();
    journal.push("-journal");
    for file in [path, Path::new(&journal)] {
        match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

impl Store {
    /// Opens the index at `path` to read and write it, and makes an empty
    /// one where there is none. None where there is one of another
    /// version, or something else.
    ///
    /// # Errors
    ///
    /// What SQLite says, for which [`is_damage`] is asked.
    pub fn open(path: &Path) -> Result<Option<Store>> {
        let store =
            Store::with(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?;
        let conn = &store.conn;
        // The journal is kept and emptied, which costs less than making it
        // anew each time.
        conn.pragma_update(None, "journal_mode", "TRUNCATE")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version == VERSION {
            store.counts.set(store.count()?);
            return Ok(Some(store));
        }
        let tables: i64 =
            conn.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
        if version != 0 || tables != 0 {
            return Ok(None);
        }
        conn.execute_batch("BEGIN IMMEDIATE")?;
        conn.execute_batch(TABLES)?;
        conn.pragma_update(None, "user_version", VERSION)?;
        conn.execute_batch("COMMIT")?;
        Ok(Some(store))
    }

    /// Opens the index at `path` only to read it.
    ///
    /// # Errors
    ///
    /// What SQLite says, also when there is none.
    pub fn open_to_read(path: &Path) -> Result<Store> {
        Store::with(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    }

    fn with(path: &Path, flags: OpenFlags) -> Result<Store> {
        // Each connection stays on one thread at a time, and a link is no
        // database of findd's.
        let flags = flags | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let conn = Connection::open_with_flags(path, flags)?;
        conn.busy_timeout(BUSY)?;
        // In KiB, where it is less than 0.
        conn.pragma_update(None, "cache_size", -2_000)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        // A long change stays in memory until it is written down, or it
        // would lock out all readers from the middle on.
        conn.pragma_update(None, "cache_spill", false)?;
        conn.set_prepared_statement_cache_capacity(24);
        Ok(Store { conn, counts: Cell::default() })
    }

    /// Begins a change of several steps, which [`Store::commit`] ends.
    ///
    /// # Errors
    ///
    /// What SQLite says.
    pub fn begin(&self) -> Result<()> {
        self.conn.execute_batch("BEGIN IMMEDIATE")
    }

    /// Leaves all as it was before [`Store::begin`].
    pub fn undo(&self) {
        // SQLite did it already where the drive is full.
        let _ = self.conn.execute_batch("ROLLBACK");
    }

    /// Whether a change is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.conn.is_autocommit()
    }

    /// Writes down all that was changed since [`Store::begin`].
    ///
    /// # Errors
    ///
    /// What SQLite says. The change stays open where that [`is_busy`].
    pub fn commit(&self) -> Result<()> {
        self.conn.execute_batch("COMMIT")
    }

    /// Gives back the memory that is not needed while nothing happens.
    ///
    /// # Errors
    ///
    /// What SQLite says.
    pub fn rest(&self) -> Result<()> {
        self.conn.flush_prepared_statement_cache();
        self.conn.release_memory()
    }

    fn one(&self, condition: &str, values: impl rusqlite::Params) -> Result<Option<Thing>> {
        let sql = format!("SELECT {COLUMNS} FROM things WHERE {condition}");
        self.conn.prepare_cached(&sql)?.query_row(values, thing).optional()
    }

    fn several(&self, condition: &str, values: impl rusqlite::Params) -> Result<Vec<Thing>> {
        let sql = format!("SELECT {COLUMNS} FROM things WHERE {condition}");
        self.conn.prepare_cached(&sql)?.query_map(values, thing)?.collect()
    }

    /// The thing of this number.
    ///
    /// # Errors
    ///
    /// What SQLite says, as for all that follow.
    pub fn thing(&self, id: Id) -> Result<Option<Thing>> {
        self.one("id = ?1", [id])
    }

    /// What has this name in `folder`.
    pub fn named(&self, folder: Id, name: &str) -> Result<Option<Thing>> {
        self.one("folder = ?1 AND name = ?2", params![folder, name])
    }

    /// All that is in `folder`; the folders at the top for 0.
    pub fn in_folder(&self, folder: Id) -> Result<Vec<Thing>> {
        self.several("folder = ?1", [folder])
    }

    /// The numbers of the folders in `folder`.
    pub fn folders_in(&self, folder: Id) -> Result<Vec<Id>> {
        let sql = "SELECT id FROM things WHERE folder = ?1 AND class = 0";
        self.conn.prepare_cached(sql)?.query_map([folder], |row| row.get(0))?.collect()
    }

    /// All with this number on their drive.
    pub fn with_ino(&self, ino: u64) -> Result<Vec<Thing>> {
        self.several("ino = ?1", [ino.cast_signed()])
    }

    /// Whether `id` is the folder `above`, or is somewhere in it.
    pub fn is_in(&self, id: Id, above: Id) -> Result<bool> {
        let mut at = id;
        while at != above {
            let sql = "SELECT folder FROM things WHERE id = ?1";
            let mut folder = self.conn.prepare_cached(sql)?;
            let Some(folder) = folder.query_row([at], |row| row.get(0)).optional()? else {
                return Ok(false);
            };
            at = folder;
        }
        Ok(true)
    }

    /// The path of `thing`; none for one whose folder is not there.
    pub fn path(&self, thing: &Thing) -> Result<Option<String>> {
        let mut parts = vec![thing.name.clone()];
        let mut folder = thing.folder;
        while folder != 0 {
            let sql = "SELECT folder, name FROM things WHERE id = ?1";
            let mut above = self.conn.prepare_cached(sql)?;
            let above =
                above.query_row([folder], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
            let Some((next, name)) = above else { return Ok(None) };
            folder = next;
            parts.push(name);
        }
        parts.reverse();
        Ok(Some(parts.join("/")))
    }

    /// What is at `path`.
    pub fn at(&self, path: &str) -> Result<Option<Thing>> {
        let tops = self.in_folder(0)?;
        let Some(top) = tops.into_iter().find(|top| is_in(path, &top.name)) else {
            return Ok(None);
        };
        let below = path[top.name.len()..].to_owned();
        let mut thing = top;
        for name in below.split('/').filter(|name| !name.is_empty()) {
            match self.named(thing.id, name)? {
                Some(next) => thing = next,
                None => return Ok(None),
            }
        }
        Ok(Some(thing))
    }

    /// Adds what was seen under this name in `folder`.
    pub fn add(&self, folder: Id, name: &str, seen: &Seen, inside: Inside) -> Result<Id> {
        let sql = "INSERT INTO things (folder, name, class, ino, size, changed, touched, inside)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
        self.conn.prepare_cached(sql)?.execute(params![
            folder,
            name,
            seen.class as i64,
            seen.ino.cast_signed(),
            seen.size.cast_signed(),
            seen.changed,
            seen.touched,
            inside as i64,
        ])?;
        self.recount(|counts| {
            counts.names += 1;
            counts.has(inside, true);
        });
        let id = self.conn.last_insert_rowid();
        Id::try_from(id).map_err(|_| Error::IntegralValueOutOfRange(0, id))
    }

    fn recount(&self, change: impl FnOnce(&mut Counts)) {
        let mut counts = self.counts.get();
        change(&mut counts);
        self.counts.set(counts);
    }

    /// Writes down all that `thing` is now, of whose inside `was` known.
    pub fn change(&self, thing: &Thing, was: Inside) -> Result<()> {
        let sql = "UPDATE things SET folder = ?2, name = ?3, class = ?4, ino = ?5, size = ?6,
            changed = ?7, touched = ?8, listed = ?9, inside = ?10 WHERE id = ?1";
        let Thing { id, folder, name, seen, listed, inside } = thing;
        self.conn.prepare_cached(sql)?.execute(params![
            id,
            folder,
            name,
            seen.class as i64,
            seen.ino.cast_signed(),
            seen.size.cast_signed(),
            seen.changed,
            seen.touched,
            listed,
            *inside as i64,
        ])?;
        self.recount(|counts| {
            counts.has(was, false);
            counts.has(*inside, true);
        });
        Ok(())
    }

    /// Notes that all in the folder `id` was looked at when it had last
    /// changed at `changed`.
    pub fn listed(&self, id: Id, changed: i64) -> Result<()> {
        let sql = "UPDATE things SET listed = ?2 WHERE id = ?1";
        self.conn.prepare_cached(sql)?.execute(params![id, changed])?;
        Ok(())
    }

    /// Takes the thing `id` away, with all that is in it. Returns their
    /// numbers.
    pub fn remove(&self, id: Id) -> Result<Vec<Id>> {
        let Some(first) = self.thing(id)? else { return Ok(Vec::new()) };
        let mut look = vec![(id, first.inside)];
        let mut gone = Vec::new();
        while let Some((id, inside)) = look.pop() {
            for below in self.in_folder(id)? {
                look.push((below.id, below.inside));
            }
            self.forget_words(id)?;
            self.conn.prepare_cached("DELETE FROM things WHERE id = ?1")?.execute([id])?;
            self.recount(|counts| {
                counts.names -= 1;
                counts.has(inside, false);
            });
            gone.push(id);
        }
        Ok(gone)
    }

    /// Of the files that wait to be read, the one changed last that was not
    /// changed in the `quiet` time before `now`, both in nanoseconds, the
    /// latter from 1970. A file may say that it was changed after now.
    pub fn next_to_read(&self, now: i64, quiet: i64) -> Result<Option<Thing>> {
        let sql = "inside = 1 AND changed NOT BETWEEN ?1 AND ?2 ORDER BY changed DESC LIMIT 1";
        self.one(sql, [now - quiet, now])
    }

    /// Notes what reading `thing` came to: its words, all with a space
    /// between each two, or that it could not be read.
    pub fn read(&self, thing: &Thing, words: Option<&str>) -> Result<()> {
        self.forget_words(thing.id)?;
        let inside = match words {
            Some(words) => {
                let sql = "INSERT INTO words (rowid, word) VALUES (?1, ?2)";
                self.conn.prepare_cached(sql)?.execute(params![thing.id, words])?;
                Inside::Read
            }
            None => Inside::Unreadable,
        };
        let sql = "UPDATE things SET inside = ?2 WHERE id = ?1";
        self.conn.prepare_cached(sql)?.execute(params![thing.id, inside as i64])?;
        self.recount(|counts| {
            counts.has(thing.inside, false);
            counts.has(inside, true);
        });
        Ok(())
    }

    /// Takes the words of the file `id` away, if it has any.
    pub fn forget_words(&self, id: Id) -> Result<()> {
        // Whoever changes what a file is says that it waits, so it is the
        // table of words itself that is asked.
        self.conn.prepare_cached("DELETE FROM words WHERE rowid = ?1")?.execute([id])?;
        Ok(())
    }

    /// Takes the words away that files which wait to be read had before,
    /// for where they are not read.
    pub fn forget_stale_words(&self) -> Result<()> {
        let sql = "DELETE FROM words WHERE rowid IN (SELECT id FROM things WHERE inside = 1)";
        self.conn.prepare_cached(sql)?.execute([])?;
        Ok(())
    }

    /// Takes the words of all files away: each waits to be read again.
    pub fn forget_all_words(&self) -> Result<()> {
        self.conn.execute("INSERT INTO words (words) VALUES ('delete-all')", [])?;
        self.conn.execute("UPDATE things SET inside = 1 WHERE inside > 1", [])?;
        self.counts.set(self.count()?);
        Ok(())
    }

    /// Gives `each` the files that have words with each of `parts`, all
    /// folded; the last may be only the beginning of a word, if it
    /// `goes_on`.
    pub fn with_words(
        &self,
        parts: &[String],
        goes_on: bool,
        mut each: impl FnMut(Id),
    ) -> Result<()> {
        let mut query = String::new();
        for part in parts {
            // Parts are letters and digits, and hold no quote.
            let _ = write!(query, "\"{part}\" ");
        }
        if goes_on {
            query.truncate(query.trim_end().len());
            query.push('*');
        }
        let mut found = self.conn.prepare_cached("SELECT rowid FROM words WHERE words MATCH ?1")?;
        let mut rows = found.query([query])?;
        while let Some(row) = rows.next()? {
            each(row.get(0)?);
        }
        Ok(())
    }

    /// Gives `each` every thing, in the order of their numbers.
    pub fn each(&self, mut each: impl FnMut(&Thing)) -> Result<()> {
        let mut all = self.conn.prepare(&format!("SELECT {COLUMNS} FROM things"))?;
        let mut rows = all.query([])?;
        while let Some(row) = rows.next()? {
            each(&thing(row)?);
        }
        Ok(())
    }

    /// What was noted under `key`.
    pub fn about(&self, key: &str) -> Result<Option<i64>> {
        let sql = "SELECT value FROM about WHERE key = ?1";
        self.conn.query_row(sql, [key], |row| row.get(0)).optional()
    }

    /// Notes `value` under `key`; none takes it away.
    pub fn set_about(&self, key: &str, value: Option<i64>) -> Result<()> {
        match value {
            Some(value) => {
                let sql = "INSERT OR REPLACE INTO about (key, value) VALUES (?1, ?2)";
                self.conn.execute(sql, params![key, value])?
            }
            None => self.conn.execute("DELETE FROM about WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    /// How many things there are, as the one who writes knows it.
    #[must_use]
    pub fn counts(&self) -> Counts {
        self.counts.get()
    }

    /// Counts the things.
    fn count(&self) -> Result<Counts> {
        let mut counts = Counts::default();
        let mut all = self.conn.prepare("SELECT inside, count(*) FROM things GROUP BY inside")?;
        let mut rows = all.query([])?;
        while let Some(row) = rows.next()? {
            let (inside, count): (u8, i64) = (row.get(0)?, row.get(1)?);
            let count = count.cast_unsigned();
            counts.names += count;
            match Inside::ALL.get(usize::from(inside)) {
                Some(Inside::Read) => counts.read = count,
                Some(Inside::Waits) => counts.waiting = count,
                _ => {}
            }
        }
        Ok(counts)
    }

    /// How many bytes the database has on the drive.
    pub fn bytes(&self) -> Result<u64> {
        Ok((self.number("page_count")? * self.number("page_size")?).cast_unsigned())
    }

    /// How many of them hold something. What was taken away leaves room that
    /// is used again before the database grows.
    pub fn used(&self) -> Result<u64> {
        let pages = self.number("page_count")? - self.number("freelist_count")?;
        Ok((pages * self.number("page_size")?).cast_unsigned())
    }

    fn number(&self, name: &str) -> Result<i64> {
        self.conn.pragma_query_value(None, name, |row| row.get(0))
    }
}

#[cfg(test)]
mod tests;
