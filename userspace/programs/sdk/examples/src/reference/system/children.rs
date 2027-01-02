// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Programs that have less than the app that starts them, by an app that
//! makes a recipe book of a folder of recipes.

use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

use dukui::child::{Child, Ended, Less, Net, NotStarted, Said, Signal};
use dukui::testing::{AskedChild, PlayedChild, TestChildren};
use dukui::{Access, FileRef};

type Failed = Box<dyn Error + Send + Sync>;

// ANCHOR: Less
/// Packs the recipes in `folder`. The program reads that folder, and has
/// nothing else of the person's or of the app's.
fn pack(folder: &FileRef) -> Less {
    Less::new("/system/commands/tar")
        .args(["-c", "-C"])
        .arg(folder.path().to_string_lossy())
        .arg(".")
        .folder(folder, Access::Read)
        .within(Duration::from_secs(60))
}
// ANCHOR_END: Less

// ANCHOR: Child
// ANCHOR: Said
// ANCHOR: Ended
/// The packed recipes, or what the program said instead.
async fn packed(folder: &FileRef) -> Result<Vec<u8>, Failed> {
    let mut child: Child = pack(folder).start().await?;
    let Said { output, errors } = child.read_to_end().await?;
    match child.wait().await? {
        Ended::Status(0) => Ok(output),
        Ended::OutOfTime => Err("packing took more than a minute".into()),
        Ended::Status(_) | Ended::Signal(_) | Ended::OutOfMemory => {
            Err(String::from_utf8_lossy(&errors).into())
        }
    }
}
// ANCHOR_END: Ended
// ANCHOR_END: Said
// ANCHOR_END: Child

// ANCHOR: NotStarted
/// Starts `less`, or says what to tell the person.
async fn start(less: Less) -> Result<Child, &'static str> {
    less.start().await.map_err(|error| match error {
        NotStarted::Busy => "Too much is going on. Try again in a moment.",
        NotStarted::NotHere => "This works on Dukovo only.",
        _ => "The program did not start.",
    })
}
// ANCHOR_END: NotStarted

// ANCHOR: Net
/// Fetches a picture for a recipe. Only this child has the app's network.
fn fetch(address: &str) -> Less {
    Less::new("/system/commands/curl").args(["-sS", "--", address]).net(Net::AsThisApp)
}
// ANCHOR_END: Net

// ANCHOR: Signal
/// Asks a program that answers a line with a line, and then lets it end by
/// itself. Run it in a thread that may wait.
fn ask(child: &mut Child, question: &str) -> Result<String, Failed> {
    let mut input = child.take_input().ok_or("it was asked before")?;
    let output = child.take_output().ok_or("it was heard before")?;
    writeln!(input, "{question}")?;
    let mut answer = String::new();
    BufReader::new(output).read_line(&mut answer)?;
    child.signal(Signal::End)?;
    Ok(answer.trim_end().to_owned())
}
// ANCHOR_END: Signal

// ANCHOR: TestChildren
// ANCHOR: AskedChild
// ANCHOR: PlayedChild
#[test]
fn packing_gives_the_program_the_recipes_to_read_and_no_network() {
    let mut children = TestChildren::new(|_| Ok(PlayedChild::ends(Ended::Status(0)).output("tar")));
    let recipes = FileRef::at("/recipes");
    let mut child = pack(&recipes).start_blocking().unwrap();
    assert_eq!(child.read_to_end_blocking().unwrap().output, b"tar");

    let asked: AskedChild = children.take_asked().remove(0);
    assert_eq!(asked.folders(), [(recipes.path(), Access::Read)]);
    assert_eq!(asked.net(), Net::None);
}
// ANCHOR_END: PlayedChild
// ANCHOR_END: AskedChild
// ANCHOR_END: TestChildren

fn on_runtime<T>(work: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(work)
}

#[test]
fn packing_gives_the_archive_or_what_went_wrong() {
    let children = TestChildren::new(|_| Ok(PlayedChild::ends(Ended::Status(0)).output("tar")));
    let recipes = FileRef::at("/recipes");
    assert_eq!(on_runtime(packed(&recipes)).unwrap(), b"tar");
    drop(children);
    let said = PlayedChild::ends(Ended::Status(2)).errors("no such folder");
    let children = TestChildren::new(move |_| Ok(said.clone()));
    assert_eq!(on_runtime(packed(&recipes)).unwrap_err().to_string(), "no such folder");
    drop(children);
    let _children = TestChildren::new(|_| Ok(PlayedChild::ends(Ended::OutOfTime)));
    assert!(on_runtime(packed(&recipes)).unwrap_err().to_string().contains("minute"));
}

#[test]
fn a_fetch_has_the_network_and_no_folder() {
    let mut children = TestChildren::new(|_| Err(NotStarted::Busy));
    let words = on_runtime(start(fetch("https://recipes.example.org/plum.png"))).unwrap_err();
    assert!(words.contains("in a moment"));
    let asked = children.take_asked().remove(0);
    assert_eq!((asked.net(), asked.folders().len()), (Net::AsThisApp, 0));
}

#[test]
fn a_program_that_is_asked_answers_and_ends() {
    let _children = TestChildren::new(|_| Ok(PlayedChild::runs().output("two\n")));
    let mut child = Less::new("/system/commands/bc").start_blocking().unwrap();
    assert_eq!(ask(&mut child, "1 + 1").unwrap(), "two");
    assert_eq!(child.wait_blocking().unwrap(), Ended::Signal(15));
}
