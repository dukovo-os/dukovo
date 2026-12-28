// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is written down of a job that runs for longer than a moment, so
//! that it can go on after a crash or a power cut: a file each in the
//! person's home, which goes when the job ends.
//!
//! A record is lines: what a person sees of the job, all that it is to do,
//! as a job reads it, and then a [`Note`] at a time while it runs. Only
//! ever is something added at its end, so that a power cut leaves at worst
//! a last line that is cut short, which counts for nothing.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use file_work::ask::Doing;
use file_work::lines::{self, LINE_MAX, grouped};
use file_work::plan::{Item, Moment, Plan, Step, VERSION, Word};
use file_work::said::Progress;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::jobs::Order;
use crate::report::report;

/// The first line of a record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// What it does.
    pub doing: Doing,
    /// Whether it takes something back, or does it again.
    pub way: Way,
    /// Whether an administrator allowed it.
    pub administrator: bool,
    /// Whether it reads its copies back.
    pub check: bool,
    /// When it began.
    pub began: Moment,
    /// How far it was when this was written.
    pub progress: Progress,
}

/// Which way a job goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    /// It does something new.
    New,
    /// It undoes something.
    Undo,
    /// It does something again that was undone.
    Redo,
}

/// What is added to a record while the job runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Note {
    /// It is so far.
    At(Progress),
    /// The copy of the item `path` got the name `to`.
    Named {
        /// The item.
        path: String,
        /// What its copy is called, or the archive that it is in.
        to: String,
        /// The sum of an item that was packed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sum: Option<u64>,
    },
    /// It did this.
    Did(Vec<Step>),
}

/// A job that is read back from its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// What it is to do, so that it goes on where it was.
    pub order: Order,
    /// What it did before.
    pub steps: Vec<Step>,
}

/// Writes an order as a job reads it.
///
/// # Errors
///
/// What writing to `to` fails with.
pub fn write_order(to: &mut impl Write, order: &Order) -> io::Result<()> {
    lines::write(to, &order.plan)?;
    let size = |item: &Item| {
        let more = [&item.to, &item.entry].into_iter().flatten().map(String::len);
        200 + item.path.len() + more.sum::<usize>()
    };
    for items in grouped(order.items.clone(), size) {
        lines::write(to, &Word::Items(items))?;
    }
    for steps in grouped(order.steps.clone(), Step::size) {
        lines::write(to, &Word::Steps(steps))?;
    }
    lines::write(to, &Word::Begin)
}

/// The records of a person.
#[derive(Debug)]
pub struct Records {
    folder: PathBuf,
}

impl Records {
    /// Those in `folder`, which is made if it is not there.
    ///
    /// # Errors
    ///
    /// What making it fails with.
    pub fn open(folder: &Path) -> io::Result<Records> {
        DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        Ok(Records { folder: folder.to_owned() })
    }

    fn path(&self, job: u64) -> PathBuf {
        self.folder.join(job.to_string())
    }

    /// Begins the record of a job, and has it on the disk.
    ///
    /// # Errors
    ///
    /// What writing it fails with. Then there is none.
    pub fn begin(&self, job: u64, record: &Record, order: &Order) -> io::Result<()> {
        let mut new = OpenOptions::new();
        // One that is there could not be read, and may yet be.
        let file = new.write(true).create_new(true).mode(0o600).open(self.path(job))?;
        let write = |file: File| {
            let mut to = BufWriter::new(file);
            lines::write(&mut to, record)?;
            write_order(&mut to, order)?;
            to.into_inner()?.sync_all()?;
            File::open(&self.folder)?.sync_all()
        };
        write(file).inspect_err(|_: &io::Error| self.forget(job))
    }

    /// Adds to the record of a job.
    ///
    /// # Errors
    ///
    /// What writing to it fails with, as when it has none.
    pub fn add(&self, job: u64, note: &Note) -> io::Result<()> {
        let mut file = OpenOptions::new().append(true).open(self.path(job))?;
        let steps = |steps: &Vec<Step>| grouped(steps.clone(), Step::size);
        match note {
            Note::Did(did) => {
                for did in steps(did) {
                    lines::write(&mut file, &Note::Did(did))?;
                }
            }
            note => lines::write(&mut file, note)?,
        }
        if matches!(note, Note::At(_)) {
            // Now and then what was added is worth a wait.
            file.sync_data()?;
        }
        Ok(())
    }

    /// Takes the record of a job away, if it has one.
    pub fn forget(&self, job: u64) {
        // It is not there for a job that was over soon. One that cannot be
        // taken away is offered to go on, and then finds all of it done.
        let _ = fs::remove_file(self.path(job));
    }

    /// Every job that has a record, with how far it was. What was cut short as
    /// it was begun is taken away. One that the disk does not give stays for
    /// the next time.
    ///
    /// # Errors
    ///
    /// What reading the folder fails with.
    pub fn all(&self) -> io::Result<Vec<(u64, Record)>> {
        let mut all = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let name = entry?.file_name();
            let Some(job) = name.to_str().and_then(|name| name.parse().ok()) else { continue };
            match self.summary(job) {
                Ok(record) => all.push((job, record)),
                Err(why) if why.kind() == io::ErrorKind::InvalidData => self.forget(job),
                Err(why) => report(&format!("the record of job {job}: {why}")),
            }
        }
        all.sort_unstable_by_key(|(job, _)| *job);
        Ok(all)
    }

    /// The highest number that a record has, one that cannot be read too: no
    /// new job is to get it.
    ///
    /// # Errors
    ///
    /// What reading the folder fails with.
    pub fn last(&self) -> io::Result<u64> {
        let mut last = 0;
        for entry in fs::read_dir(&self.folder)? {
            let job = entry?.file_name().to_str().and_then(|name| name.parse().ok());
            last = last.max(job.unwrap_or(0));
        }
        Ok(last)
    }

    fn summary(&self, job: u64) -> io::Result<Record> {
        let mut from = Whole::open(&self.path(job))?;
        let mut record: Record = from.first()?;
        // Of a plan of another version the person hears too: it left files
        // half copied, though this docd cannot go on with it.
        let _: serde_json::Value = from.first()?;
        // A plan may have a million items, and only that it is whole counts
        // here.
        while from.line()?.ok_or_else(cut_short)? != b"\"begin\"\n" {}
        while let Some(note) = from.read()? {
            if let Note::At(progress) = note {
                record.progress = progress;
            }
        }
        Ok(record)
    }

    /// Reads all of a record back, for the job to go on.
    ///
    /// # Errors
    ///
    /// What reading it fails with, or `ErrorKind::InvalidData` when it is no
    /// record.
    pub fn load(&self, job: u64) -> io::Result<Loaded> {
        let mut from = Whole::open(&self.path(job))?;
        let record: Record = from.first()?;
        let plan: Plan = from.first()?;
        check(&plan)?;
        let client = record.doing.client;
        let mut order = Order { plan, items: Vec::new(), steps: Vec::new(), client };
        order.plan.going_on = true;
        loop {
            match from.read()?.ok_or_else(cut_short)? {
                Word::Items(items) => order.items.extend(items),
                Word::Steps(steps) => order.steps.extend(steps),
                Word::Begin => break,
                _ => return Err(cut_short()),
            }
        }
        let mut steps = Vec::new();
        while let Some(note) = from.read()? {
            match note {
                Note::At(_) => {}
                Note::Named { path, to, sum } => order.named(&path, &to, sum),
                Note::Did(did) => steps.extend(did),
            }
        }
        // More is added behind the last whole line.
        OpenOptions::new().write(true).open(self.path(job))?.set_len(from.whole)?;
        Ok(Loaded { order, steps })
    }
}

/// Whether this docd has the words of `plan`: an update may have come since.
fn check(plan: &Plan) -> io::Result<()> {
    if plan.version == VERSION {
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "a plan of another version"))
}

fn cut_short() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the record of a job is cut short")
}

/// The whole lines of a file.
struct Whole {
    from: BufReader<File>,
    /// How many bytes they have so far.
    whole: u64,
}

impl Whole {
    fn open(path: &Path) -> io::Result<Whole> {
        Ok(Whole { from: BufReader::new(File::open(path)?), whole: 0 })
    }

    /// The next line; none at the end, or where one is cut short.
    fn line(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut line = Vec::new();
        io::Read::take(&mut self.from, LINE_MAX as u64).read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Ok(None);
        }
        self.whole += line.len() as u64;
        Ok(Some(line))
    }

    /// What the next line says; none at the end, or where one says nothing:
    /// after a power cut a file may hold zeros where its last bytes were to
    /// be.
    fn read<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let whole = self.whole;
        let Some(line) = self.line()? else { return Ok(None) };
        let said = serde_json::from_slice(&line).ok();
        if said.is_none() {
            self.whole = whole;
        }
        Ok(said)
    }

    fn first<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        self.read()?.ok_or_else(cut_short)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;

    use file_work::plan::{Act, Item, Moment, Person, Plan, Seen, Step};
    use file_work::said::Progress;

    use super::{Loaded, Note, Record, Records, Way};
    use crate::jobs::{Order, doing};

    /// A folder that goes with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder = std::env::temp_dir().join(format!("docd-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn order(items: usize) -> Order {
        let person = Person { uid: 1000, home: "/users/dana".into() };
        let item = |at| Item { free: true, ..Item::going(format!("/a/{at}"), format!("/b/{at}")) };
        let items = (0..items).map(item).collect();
        Order { plan: Plan::new(Act::Copy, person), items, steps: Vec::new(), client: None }
    }

    fn record(order: &Order) -> Record {
        Record {
            doing: doing(3, order),
            way: Way::New,
            administrator: false,
            check: false,
            began: Moment(5, 0),
            progress: Progress::default(),
        }
    }

    fn made(path: &str) -> Step {
        let then = Moment(1, 0);
        let seen = Seen { dev: 1, ino: 2, folder: false, size: 1, modified: then, changed: then };
        Step::Made { path: path.into(), seen }
    }

    #[test]
    fn a_job_is_read_back_as_far_as_it_was_written() {
        let folder = Folder::new("whole");
        let records = Records::open(&folder.0).unwrap();
        let order = order(5_000);
        records.begin(3, &record(&order), &order).unwrap();
        let named = Note::Named { path: "/a/1".into(), to: "/b/1 (2)".into(), sum: None };
        records.add(3, &named).unwrap();
        records.add(3, &Note::Did(vec![made("/b/0")])).unwrap();
        let at = Progress { done: 7, of: 5_000, ..Progress::default() };
        records.add(3, &Note::At(at.clone())).unwrap();
        let mut file = OpenOptions::new().append(true).open(folder.0.join("3")).unwrap();
        file.write_all(b"{\"did\":[{\"made\"").unwrap();

        let all = records.all().unwrap();
        assert_eq!(all, [(3, Record { progress: at, ..record(&order) })]);
        let Loaded { order: goes_on, steps } = records.load(3).unwrap();
        assert!(goes_on.plan.going_on);
        assert_eq!(goes_on.items.len(), 5_000);
        assert_eq!(goes_on.items[1], Item::going("/a/1", "/b/1 (2)"));
        assert_eq!(goes_on.items[2], order.items[2]);
        assert_eq!(steps, [made("/b/0")]);

        records.add(3, &Note::Did(vec![made("/b/9")])).unwrap();
        assert_eq!(records.load(3).unwrap().steps, [made("/b/0"), made("/b/9")]);
        records.forget(3);
        assert_eq!(records.all().unwrap(), []);
        assert!(records.add(3, &named).is_err());
    }

    #[test]
    fn a_record_that_cannot_be_read_to_its_end_stays() {
        let folder = Folder::new("others");
        let records = Records::open(&folder.0).unwrap();
        let mut order = order(3);
        order.plan.version += 1;
        records.begin(5, &record(&order), &order).unwrap();
        // The person sees it cut off, though this docd cannot go on with it.
        assert_eq!(records.all().unwrap(), [(5, record(&order))]);
        assert!(records.load(5).is_err());
        // One that the disk does not give counts for nothing this time.
        fs::create_dir(folder.0.join("6")).unwrap();
        assert_eq!(records.all().unwrap().len(), 1);
        assert!(folder.0.join("5").exists() && folder.0.join("6").exists());
        // Nor is it written over.
        fs::write(folder.0.join("7"), "kept").unwrap();
        assert!(records.begin(7, &record(&order), &order).is_err());
        assert_eq!(fs::read(folder.0.join("7")).unwrap(), b"kept");
        assert_eq!(records.last().unwrap(), 7);
    }

    #[test]
    fn a_job_that_goes_on_says_for_which_client_it_is() {
        let folder = Folder::new("client");
        let records = Records::open(&folder.0).unwrap();
        for client in [None, Some("Helper".to_owned())] {
            let order = Order { client: client.clone(), ..order(1) };
            records.begin(6, &record(&order), &order).unwrap();
            assert_eq!(records.load(6).unwrap().order.client, client);
            records.forget(6);
        }
    }

    #[test]
    fn a_record_that_was_cut_short_as_it_was_begun_is_none() {
        let folder = Folder::new("cut");
        let records = Records::open(&folder.0).unwrap();
        let order = order(3);
        records.begin(4, &record(&order), &order).unwrap();
        let path = folder.0.join("4");
        let bytes = fs::read(&path).unwrap();
        for len in [0, 10, bytes.len() / 2, bytes.len() - 1] {
            fs::write(&path, &bytes[..len]).unwrap();
            assert!(records.load(4).is_err());
            assert_eq!(records.all().unwrap(), [], "{len}");
            assert!(!path.exists());
        }
    }
}
