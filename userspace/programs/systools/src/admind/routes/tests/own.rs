// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person runs in their own session from the console (ADR 1150):
//! whose places it takes, whether it changed anything, and who reads it
//! afterwards. The actions are the tests' ([`OWN`]).

use super::*;
use crate::admind::actions::tests::own::OWN;
use crate::admind::run::{Place, Pool};
use crate::admind::tasks::OWN_WAITING_MAX;

fn own_world(what: &str) -> World {
    let world = world(what);
    world.console.shared.actions.set(OWN);
    world
}

/// A request as a script makes it with `token`: no cookie, no origin.
fn with_token(req: Req, token: &str) -> Req {
    req.with("origin", None).with("authorization", Some(&format!("Bearer {token}")))
}

async fn unlock(world: &World, session: &Session) {
    let body = json!({ "kind": "password", "password": "right" });
    let done = send(world, post("/api/1/unlock", &body).by(session)).await;
    assert_eq!(done.status, 200, "{}", done.body);
}

/// Has `session` start its own long change in mode `mode`, and gives the
/// task's number.
async fn start(world: &World, session: &Session, mode: u32) -> i64 {
    let asked = post("/api/1/own/long", &json!({ "seconds": mode })).by(session);
    let answered = send(world, asked).await;
    assert_eq!(answered.status, 202, "{}", answered.body);
    answered.json()["task"].as_i64().unwrap()
}

/// The task `id` once it has ended, as `session` reads it.
async fn ended(world: &World, session: &Session, id: i64) -> Value {
    for _ in 0..500 {
        let now = send(world, get(&format!("/api/1/tasks/{id}")).by(session)).await;
        assert_eq!(now.status, 200, "{}", now.body);
        let now = now.json();
        if !["waiting", "running"].contains(&now["state"].as_str().unwrap()) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the task {id} did not end in 5 seconds");
}

/// The numbers of the rows `list`, `/api/1/tasks` or `/api/1/changes`,
/// gives `session` under `key`.
async fn listed(world: &World, session: &Session, list: &str, key: &str) -> Vec<i64> {
    let answered = send(world, get(list).by(session)).await;
    assert_eq!(answered.status, 200, "{}", answered.body);
    answered.json()[key].as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect()
}

/// What authd was asked with `verb`.
fn asked(world: &World, verb: &str) -> Vec<String> {
    let start = format!("{verb} ");
    world.console.authd.lines().into_iter().filter(|line| line.starts_with(&start)).collect()
}

#[test]
fn a_person_s_change_runs_as_them_from_a_locked_session_and_says_what_it_changed() {
    run(async {
        let world = own_world("own-change");
        let dave = sign_in(&world, "dave").await;
        for (name, changed) in [("web", true), ("steady", false)] {
            let path = format!("/api/1/own/{name}/set");
            let done = send(&world, post(&path, &json!({})).by(&dave)).await;
            assert_eq!(done.status, 200, "{}", done.body);
            assert_eq!(done.json()["changed"], changed, "{name}: {}", done.body);
        }
        let own = asked(&world, "run");
        assert_eq!(own.len(), 2);
        assert!(own[0].starts_with("run session ") && own[0].ends_with(" -- lab-own web --json"));
        // Nothing of it was the worker's, nor an administrator's.
        assert!(asked(&world, "elevate").is_empty());
        assert!(called(&world).iter().all(|(method, _)| method != "run"));
        // A check cannot tell what the command only says once it ran.
        let body = json!({ "action": "own.set", "args": { "name": "steady" } });
        let checked = send(&world, post("/api/1/check", &body).by(&dave)).await;
        assert_eq!(checked.json(), json!({ "changed": null, "now": null }));
        assert_eq!(asked(&world, "run").len(), 2);
    });
}

#[test]
fn a_token_runs_its_owner_s_change_by_its_own_right() {
    run(async {
        let world = own_world("own-token");
        let post_it = || post("/api/1/own/web/set", &json!({}));
        let done = send(&world, with_token(post_it(), TOKEN_ALL)).await;
        assert_eq!((done.status, done.json()["changed"].clone()), (200, json!(true)));
        let hex = accounts::request::hex(TOKEN_ALL.as_bytes());
        assert_eq!(
            asked(&world, "run"),
            [format!("run token {hex} containers -- lab-own web --json")]
        );
        for token in [TOKEN_READ, TOKEN_OTHER] {
            let refused = send(&world, with_token(post_it(), token)).await;
            assert_eq!((refused.status, refused.error().as_str()), (403, "ADM-124"));
        }
    });
}

#[test]
fn a_private_task_and_its_row_are_read_by_their_person_and_administrators_alone() {
    run(async {
        let world = own_world("own-private");
        let dave = sign_in(&world, "dave").await;
        let carol = sign_in(&world, "carol").await;
        let chase = sign_in(&world, "chase").await;
        let task = start(&world, &dave, 1).await;
        let done = ended(&world, &dave, task).await;
        assert_eq!((done["state"].as_str(), done["who"].as_str()), (Some("done"), Some("dave")));
        // Its command's last line was no JSON that says it changed nothing.
        assert_eq!(done["changed"], true);
        let rows = listed(&world, &dave, "/api/1/changes", "changes").await;
        assert_eq!(rows.len(), 1);
        for reader in [&dave, &chase] {
            assert_eq!(listed(&world, reader, "/api/1/tasks", "tasks").await, [task]);
            assert_eq!(listed(&world, reader, "/api/1/changes", "changes").await, rows);
            let row = send(&world, get(&format!("/api/1/changes/{}", rows[0])).by(reader)).await;
            assert_eq!(row.json()["action"], "own.long");
        }
        assert!(listed(&world, &carol, "/api/1/tasks", "tasks").await.is_empty());
        assert!(listed(&world, &carol, "/api/1/changes", "changes").await.is_empty());
        for path in [format!("/api/1/tasks/{task}"), format!("/api/1/changes/{}", rows[0])] {
            let hidden = send(&world, get(&path).by(&carol)).await;
            assert_eq!((hidden.status, hidden.error().as_str()), (404, "ADM-127"), "{path}");
        }
        // A private change of an administrator's is not everyone's either.
        unlock(&world, &chase).await;
        let machine = send(&world, post("/api/1/own/web/private", &json!({})).by(&chase)).await;
        assert_eq!(machine.status, 200, "{}", machine.body);
        assert_eq!(listed(&world, &chase, "/api/1/changes", "changes").await.len(), 2);
        assert_eq!(listed(&world, &dave, "/api/1/changes", "changes").await, rows);
        assert!(listed(&world, &carol, "/api/1/changes", "changes").await.is_empty());
        // The rows that are not theirs do not use up a list's room.
        let one = "/api/1/changes?limit=1";
        assert_eq!(listed(&world, &dave, one, "changes").await, rows);
        // An action the console no longer has may have been a private one.
        world.console.shared.actions.set(&[]);
        assert!(listed(&world, &carol, "/api/1/tasks", "tasks").await.is_empty());
        assert_eq!(listed(&world, &dave, "/api/1/tasks", "tasks").await, [task]);
    });
}

#[test]
fn only_its_person_s_and_administrators_tabs_are_told_of_a_private_task() {
    run(async {
        let world = own_world("own-events");
        let dave = sign_in(&world, "dave").await;
        let mut tabs = Vec::new();
        for name in ["carol", "dave", "chase"] {
            let session = if name == "dave" {
                Session { cookie: dave.cookie.clone(), csrf: dave.csrf.clone() }
            } else {
                sign_in(&world, name).await
            };
            let request = build(get("/api/1/events").by(&session));
            let Ok(response) =
                handle(Rc::clone(&world.console.shared), PEER.parse().unwrap(), request).await;
            tabs.push((name, response.into_body()));
        }
        let task = start(&world, &dave, 1).await;
        ended(&world, &dave, task).await;
        for (name, mut body) in tabs {
            let mut told = String::new();
            // Every tab is told that a row of the journal ended, which
            // names no one, and that comes after the task's events.
            while !told.contains("event: change\n") {
                let frame = tokio::time::timeout(Duration::from_secs(5), body.frame());
                let bytes = frame.await.expect("an event").unwrap().unwrap().into_data().unwrap();
                told.push_str(&String::from_utf8(bytes.to_vec()).unwrap());
            }
            assert_eq!(told.contains("event: task\n"), name != "carol", "{name}: {told}");
            assert!(!told.contains("lab-steps"), "{name}: {told}");
        }
    });
}

#[test]
fn a_person_s_places_are_their_own_and_leave_the_administrators_theirs() {
    run(async {
        let world = own_world("own-places");
        let dave = sign_in(&world, "dave").await;
        let carol = sign_in(&world, "carol").await;
        let chase = sign_in(&world, "chase").await;
        unlock(&world, &chase).await;
        let shared = &*world.console.shared;
        let pool = Pool::Person("dave".into());
        let mut held: Vec<Place<'_>> =
            (0..8).map(|_| Place::take(shared, &pool).unwrap()).collect();
        assert!(Place::take(shared, &pool).is_none());
        // Dave's next waits; carol's and the administrator's do not.
        let refused = send(&world, post("/api/1/own/web/set", &json!({})).by(&dave)).await;
        assert_eq!((refused.status, refused.error().as_str()), (429, "ADM-105"));
        for (session, path) in [(&carol, "/api/1/own/web/set"), (&chase, "/api/1/own/web/private")]
        {
            let done = send(&world, post(path, &json!({})).by(session)).await;
            assert_eq!(done.status, 200, "{path}: {}", done.body);
        }
        // His tasks wait for his places, 16 at most, and no one else's
        // wait behind them.
        let mut waiting = Vec::new();
        for _ in 0..OWN_WAITING_MAX {
            waiting.push(start(&world, &dave, 1).await);
        }
        assert_eq!(shared.tasks.waiting(&pool), OWN_WAITING_MAX);
        assert_eq!(shared.tasks.waiting(&Pool::Administrators), 0);
        let asked = post("/api/1/own/long", &json!({ "seconds": 1 }));
        let full = send(&world, asked.by(&dave)).await;
        assert_eq!((full.status, full.error().as_str()), (429, "ADM-105"));
        let other = start(&world, &carol, 1).await;
        assert_eq!(ended(&world, &carol, other).await["state"], "done");
        // A place given back runs them all, in their order.
        drop(held.pop());
        for id in waiting {
            assert_eq!(ended(&world, &dave, id).await["state"], "done");
        }
        drop(held);
        assert!(shared.places.all_given_back());
    });
}
