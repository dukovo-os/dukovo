// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client of remote-files against one that is played here.

use std::io::{BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::pin::pin;
use std::task::{Context, Waker};

use file_work::network::{Address, Kept, Kind, State, Typed};

use super::*;
use crate::scratch::{Scratch, next, said};

const KEPT_ONE: &str = r#"{"places":[{"address":{"kind":"smb","host":"nas","folder":["media"]}}]}"#;

fn network(folder: &Scratch) -> Network {
    Network::in_folder(Path::new(&folder.path("")))
}

fn place(state: State) -> Place {
    let address = r#"{"kind":"nfs","host":"attic"}"#;
    let address: Address = serde_json::from_str(address).unwrap();
    let kept = Kept { address, at: None, is_guest: false, has_password: None, name: None };
    Place { state, is_kept: false, ..kept.place().unwrap() }
}

#[test]
fn places_that_are_kept_are_told_of_without_a_server() {
    let folder = Scratch::new();
    folder.write("places.json", KEPT_ONE);
    let network = network(&folder);
    let kept = network.kept.clone();
    let mut news = Following::start("places", move |bell, to| follow::kept(&kept, bell, to));
    let places: Vec<Place> = next(&mut news).places.iter().filter_map(Kept::place).collect();
    assert_eq!(places.len(), 1);
    assert_eq!((&*places[0].path, places[0].state), ("/network/nas/media", State::Waiting));
    folder.write("places.json", r#"{"places":[]}"#);
    assert_eq!(*next(&mut news), KeptList::default());
}

#[test]
fn the_server_says_how_places_stand_and_the_file_when_it_is_gone() {
    let folder = Scratch::new();
    folder.write("places.json", KEPT_ONE);
    let network = network(&folder);
    let listener = UnixListener::bind(&network.socket).unwrap();
    let follows = network.clone();
    let mut news = Following::start("places", move |bell, to| follow::served(&follows, bell, to));
    let (mut stream, _) = listener.accept().unwrap();
    let mut from = BufReader::new(stream.try_clone().unwrap());
    assert_eq!(lines::read::<Ask>(&mut from).unwrap(), Some(Ask::Places));
    lines::write(&mut stream, &Say::Places(vec![place(State::Connected)])).unwrap();
    let places: Arc<[Place]> = next(&mut news);
    assert_eq!((&*places[0].path, places[0].state), ("/network/attic:", State::Connected));
    drop((stream, from));
    assert_eq!(next(&mut news)[0].path, "/network/nas/media");
}

#[test]
fn a_change_of_what_is_kept_leaves_the_others_as_they_stand() {
    let passing = place(State::Connected);
    let list: file_work::network::KeptList = serde_json::from_str(KEPT_ONE).unwrap();
    let kept = list.places[0].place().unwrap();
    let known = [passing.clone(), Place { state: State::Unreachable, ..kept.clone() }];
    let named = Place { name: Some("Films".into()), ..kept.clone() };
    let after = joined(&[named], &known);
    assert_eq!((after[0].name.as_deref(), after[0].state), (Some("Films"), State::Unreachable));
    assert_eq!(after[1], passing);
    // One that is forgotten is gone, and one that is kept now is there once.
    assert_eq!(*joined(&[], &known), *std::slice::from_ref(&passing));
    let now = joined(&[Place { is_kept: true, ..passing.clone() }], &known);
    assert_eq!((now.len(), now[0].is_kept, now[0].state), (1, true, State::Connected));
}

#[test]
fn computers_are_told_of_together_and_without_this_one() {
    let folder = Scratch::new();
    let network = network(&folder);
    let listener = UnixListener::bind(&network.discovery).unwrap();
    let (socket, own) = (network.discovery.clone(), network.own.clone());
    let mut news = Following::start("computers", move |bell, to| {
        follow::computers(&socket, &own, bell, to);
    });
    let (mut stream, _) = listener.accept().unwrap();
    let mut asked = vec![0; file_work::network::WATCH.len()];
    stream.read_exact(&mut asked).unwrap();
    for name in ["nas", "desk", "attic"] {
        let line = format!("service\t{name}\t_smb._tcp\t{name}.local\t445\t10.0.0.7\t\n");
        stream.write_all(line.as_bytes()).unwrap();
    }
    let computers: Arc<[Computer]> = next(&mut news);
    let names: Vec<&str> = computers.iter().map(|computer| &*computer.name).collect();
    assert_eq!(names, ["attic", "nas"]);
    assert_eq!(words::address(&computers[1]).to_string(), "smb://nas");
}

#[test]
fn one_that_says_something_else_all_the_time_holds_up_nobody() {
    let folder = Scratch::new();
    let network = network(&folder);
    let listener = UnixListener::bind(&network.discovery).unwrap();
    let (socket, own) = (network.discovery.clone(), network.own.clone());
    let mut news = Following::start("computers", move |bell, to| {
        follow::computers(&socket, &own, bell, to);
    });
    let (mut stream, _) = listener.accept().unwrap();
    stream.write_all(b"service\tnas\t_smb._tcp\tnas.local\t445\t10.0.0.7\t\n").unwrap();
    let chatters = std::thread::spawn(move || {
        for number in 0.. {
            let line = format!("service\tx\t_smb._tcp\tx.local\t445\t10.0.1.{}\t\n", number % 250);
            if stream.write_all(line.as_bytes()).is_err() {
                return number;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        0
    });
    let computers: Arc<[Computer]> = next(&mut news);
    assert!(computers.iter().any(|computer| &*computer.name == "nas"));
    drop(news);
    assert!(chatters.join().unwrap() > 0, "it never paused");
}

#[test]
fn a_question_that_nobody_waits_for_ends_its_connection() {
    let folder = Scratch::new();
    let network = network(&folder);
    let disconnect = Ask::Disconnect("/network/attic:".into());
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let turned_off = runtime.block_on(network.ask(disconnect.clone()));
    assert_eq!(turned_off, Say::Failed(Why::TurnedOff));
    let listener = UnixListener::bind(&network.socket).unwrap();
    let mut asked = Box::pin(network.ask(disconnect.clone()));
    assert!(pin!(&mut asked).poll(&mut Context::from_waker(Waker::noop())).is_pending());
    let (stream, _) = listener.accept().unwrap();
    let mut from = BufReader::new(stream);
    assert_eq!(lines::read(&mut from).unwrap(), Some(disconnect));
    drop(asked);
    assert_eq!(from.read(&mut [0]).unwrap(), 0);
}

#[test]
fn an_address_says_where_it_leads() {
    let line = |typed: &str| {
        let (words, leads) = words::understood(&Typed::read(typed));
        (said(&words), leads)
    };
    let shares = "The shared folder family on nas, by Windows file sharing";
    assert_eq!(line(r"\\nas\family"), (shares.to_owned(), true));
    assert_eq!(line("sftp://dana@studio").0, "Your files on studio, by SSH");
    assert_eq!(line("nas"), ("The computer nas".to_owned(), true));
    assert!(!line("ftp://nas/a").1 && !line("").1);
}

#[test]
fn the_way_to_a_computer_is_the_one_that_is_easiest_to_use() {
    let computer = |offers: &[Kind]| Computer {
        name: "Studio".into(),
        host: "studio".into(),
        at: None,
        is_windows: false,
        offers: offers.iter().map(|kind| (*kind, None)).collect(),
    };
    assert_eq!(words::address(&computer(&[Kind::Nfs, Kind::Sftp])).kind, Kind::Sftp);
    assert_eq!(words::address(&computer(&[Kind::Nfs, Kind::Smb])).kind, Kind::Smb);
    assert_eq!(said(&words::offers(&computer(&[Kind::Nfs]))), "NFS");
}
