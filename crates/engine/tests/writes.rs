//! Changes: sent, queued, sent again, refused, and never made twice.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use futures::executor::block_on;
use model::*;

/// An address where nothing listens, and that a server can take later.
fn closed() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

fn queued(setup: &Setup) -> Vec<QueuedWrite> {
    setup.engine.queue()
}

#[test]
fn a_change_makes_stored_answers_old() {
    let fake = Fake::new(|asked| match asked.method.as_str() {
        "GET" => ok("[1]"),
        _ => ok("{\"id\":5}"),
    });
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    for path in ["api/v3/movie", "api/v3/moviefile", "api/v3/tag"] {
        setup.get(&id, path, Policy::Fresh).unwrap();
    }
    let mut change = write(&id, Method::Put, "api/v3/movie/5");
    change.body = Some("{\"id\":5}".into());
    let done = setup.write(change).unwrap();
    assert_eq!(done, Outcome::Done(Arc::from(&b"{\"id\":5}"[..])));
    let asked = fake.last();
    assert_eq!(asked.header("content-type"), Some("application/json"));
    assert_eq!(asked.body, b"{\"id\":5}");
    let before = fake.count();
    for path in ["api/v3/movie", "api/v3/moviefile", "api/v3/tag"] {
        setup.get(&id, path, Policy::Fresh).unwrap();
    }
    assert_eq!(fake.count(), before + 2);
}

#[test]
fn a_read_from_before_a_change_does_not_count_as_fresh() {
    let slow = Arc::new(AtomicUsize::new(0));
    let turn = slow.clone();
    let fake = Fake::new(move |asked| match asked.method.as_str() {
        "GET" if turn.fetch_add(1, Ordering::SeqCst) == 0 => {
            ok("[\"old\"]").after(Duration::from_millis(150))
        }
        "GET" => ok("[\"new\"]"),
        _ => ok("{}"),
    });
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let get = Get::<()>::new(&id, "api/v3/movie").raw;
    let old = setup.engine.get(get, Policy::Fresh);
    until("the read is on its way", || {
        slow.load(Ordering::SeqCst) == 1
    });
    setup
        .write(write(&id, Method::Put, "api/v3/movie/1"))
        .unwrap();
    // This one must not join the old request.
    assert_eq!(
        setup.get(&id, "api/v3/movie", Policy::Fresh).unwrap().0,
        "[\"new\"]"
    );
    block_on(old).unwrap();
    assert_eq!(
        setup.get(&id, "api/v3/movie", Policy::Fresh).unwrap().0,
        "[\"new\"]"
    );
}

#[test]
fn offline_changes_wait_and_go_out_in_order() {
    let place = closed();
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &format!("http://{place}"));
    setup.phone.online.store(false, Ordering::SeqCst);
    for number in 1..=3 {
        let change = write(&id, Method::Post, &format!("api/v3/movie/{number}"));
        assert_eq!(setup.write(change).unwrap(), Outcome::Queued);
    }
    let waiting = queued(&setup);
    assert_eq!(waiting.len(), 3);
    assert!(
        waiting
            .iter()
            .all(|change| !change.failed && change.attempts == 0)
    );
    assert_eq!(waiting[0].description, "Change api/v3/movie/1");
    // The process dies and starts again.
    let setup = setup.restart();
    assert_eq!(queued(&setup), waiting);
    let requests = setup.engine.queued_requests();
    let paths: Vec<&str> = requests.iter().map(|write| write.path.as_str()).collect();
    assert_eq!(
        paths,
        ["api/v3/movie/1", "api/v3/movie/2", "api/v3/movie/3"]
    );
    let fake = Fake::at(&place, None, Box::new(|_| ok("{}")));
    setup.phone.online.store(true, Ordering::SeqCst);
    block_on(setup.engine.retry(None)).unwrap();
    let paths: Vec<String> = fake.all().into_iter().map(|asked| asked.path).collect();
    assert_eq!(
        paths,
        ["/api/v3/movie/1", "/api/v3/movie/2", "/api/v3/movie/3"]
    );
    assert!(queued(&setup).is_empty());
    assert!(queued(&setup.restart()).is_empty());
}

#[test]
fn a_new_change_waits_behind_older_ones() {
    let status = Arc::new(AtomicU16::new(503));
    let now = status.clone();
    let fake = Fake::new(move |_| answer(now.load(Ordering::SeqCst), "{}"));
    let setup = Setup::with(Phone::new(), |options| {
        options.pause = Duration::from_secs(60)
    });
    let id = setup.add(AppType::Radarr, &fake.url());
    let send = |name: &str| setup.write(write(&id, Method::Put, name)).unwrap();
    assert_eq!(send("first"), Outcome::Queued);
    assert_eq!(send("second"), Outcome::Queued);
    assert!(!fake.all().iter().any(|asked| asked.path == "/second"));
    status.store(200, Ordering::SeqCst);
    assert!(matches!(send("third"), Outcome::Done(_)));
    let paths: Vec<String> = fake.all().iter().map(|asked| asked.path.clone()).collect();
    assert!(
        paths.ends_with(&["/first".into(), "/second".into(), "/third".into()]),
        "{paths:?}"
    );
    assert!(queued(&setup).is_empty());
}

#[test]
fn two_changes_to_one_item_never_overlap() {
    let busy = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let seen = busy.clone();
    let fake = Fake::new(move |_| {
        let now = seen.0.fetch_add(1, Ordering::SeqCst) + 1;
        seen.1.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(15));
        seen.0.fetch_sub(1, Ordering::SeqCst);
        ok("{}")
    });
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let all = (0..5).map(|_| {
        setup
            .engine
            .write(write(&id, Method::Put, "api/v3/movie/1"))
    });
    let all = block_on(futures::future::join_all(all));
    assert!(all.iter().all(|done| matches!(done, Ok(Outcome::Done(_)))));
    assert_eq!((fake.count(), busy.1.load(Ordering::SeqCst)), (5, 1));
}

#[test]
fn five_failures_put_a_change_up_for_review() {
    let status = Arc::new(AtomicU16::new(503));
    let now = status.clone();
    let fake = Fake::new(move |_| answer(now.load(Ordering::SeqCst), ""));
    let setup = Setup::with(Phone::new(), |options| {
        options.pause = Duration::from_micros(20)
    });
    let id = setup.add(AppType::Radarr, &fake.url());
    assert_eq!(
        setup.write(write(&id, Method::Put, "a")).unwrap(),
        Outcome::Queued
    );
    until("it gives up", || {
        queued(&setup).iter().any(|change| change.failed)
    });
    assert!(setup.engine.queued_requests().is_empty());
    // The first try and five more.
    assert_eq!(fake.count(), 6);
    let failed = &queued(&setup)[0];
    assert_eq!(failed.attempts, 5);
    assert_eq!(
        failed.last_error.as_deref(),
        Some("The server is not ready")
    );
    // It stays there, and sending everything leaves it alone.
    block_on(setup.engine.retry(None)).unwrap();
    assert_eq!(fake.count(), 6);
    status.store(200, Ordering::SeqCst);
    block_on(setup.engine.retry(Some(&failed.id))).unwrap();
    assert!(queued(&setup).is_empty());
}

#[test]
fn a_conflict_while_catching_up_is_shown() {
    for (status, text) in [(404, "Not found on the server"), (409, "Movie exists")] {
        let now = Arc::new(AtomicU16::new(503));
        let served = now.clone();
        let fake = Fake::new(move |asked| match asked.path.as_str() {
            "/bad" => answer(
                served.load(Ordering::SeqCst),
                "{\"message\":\"Movie exists\"}",
            ),
            _ => ok("{}"),
        });
        let setup = Setup::with(Phone::new(), |options| {
            options.pause = Duration::from_secs(60)
        });
        let id = setup.add(AppType::Radarr, &fake.url());
        setup.write(write(&id, Method::Delete, "bad")).unwrap();
        setup.write(write(&id, Method::Delete, "good")).unwrap();
        now.store(status, Ordering::SeqCst);
        assert!(block_on(setup.engine.retry(None)).is_err());
        let left = queued(&setup);
        assert_eq!(left.len(), 1, "the next change went on");
        assert!(left[0].failed);
        assert_eq!(left[0].last_error.as_deref(), Some(text));
        block_on(setup.engine.discard(&left[0].id)).unwrap();
        assert!(queued(&setup).is_empty());
    }
}

#[test]
fn a_change_with_an_unknown_fate_is_not_repeated() {
    let fake = Fake::new(|_| Answer::dropped());
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    assert_eq!(
        setup.write(write(&id, Method::Post, "add")).unwrap(),
        Outcome::Queued
    );
    std::thread::sleep(Duration::from_millis(100));
    block_on(setup.engine.retry(None)).unwrap();
    assert_eq!(fake.count(), 1);
    let left = queued(&setup);
    assert!(left[0].failed);
    assert!(
        left[0]
            .last_error
            .as_deref()
            .unwrap()
            .contains("may already have made this change")
    );
    // Setting a value twice does no harm, so this one is repeated.
    setup.write(write(&id, Method::Put, "set")).unwrap();
    until("it is repeated", || fake.count() >= 3);
}

#[test]
fn a_change_on_its_way_when_the_app_died_is_not_repeated() {
    let setup = Setup::with(Phone::new(), |options| {
        options.pause = Duration::from_secs(60)
    });
    let id = setup.add(AppType::Radarr, &format!("http://{}", closed()));
    setup.write(write(&id, Method::Post, "add")).unwrap();
    setup.write(write(&id, Method::Put, "set")).unwrap();
    let phone = setup.stop();
    phone.online.store(false, Ordering::SeqCst);
    let db = rusqlite::Connection::open(phone.engine_file("work.db")).unwrap();
    db.execute("UPDATE queue SET sending = 1", []).unwrap();
    db.close().unwrap();
    let setup = Setup::on(phone);
    let left = queued(&setup);
    assert_eq!((left[0].failed, left[1].failed), (true, false));
}

#[test]
fn what_only_makes_sense_now_is_not_queued() {
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &format!("http://{}", closed()));
    let mut now = write(&id, Method::Post, "test");
    now.queueable = false;
    assert_eq!(setup.write(now), Err(Error::Offline));
    assert!(queued(&setup).is_empty());
}

#[test]
fn a_refused_change_is_an_error_at_once() {
    let fake = Fake::new(|_| answer(400, "[{\"errorMessage\":\"Invalid path\"}]"));
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let message = "Invalid path".to_owned();
    let error = setup.write(write(&id, Method::Put, "a")).unwrap_err();
    assert_eq!(
        error,
        Error::Rejected {
            status: 400,
            message
        }
    );
    assert!(queued(&setup).is_empty());
    // A login page that answers with success is no success either.
    let page = Fake::new(|_| ok("<!DOCTYPE html><html></html>"));
    let id = setup.add(AppType::Sonarr, &page.url());
    assert_eq!(
        setup.write(write(&id, Method::Put, "a")),
        Err(Error::Unauthorized)
    );
}

#[test]
fn removing_a_server_removes_its_changes() {
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &format!("http://{}", closed()));
    let other = setup.add(AppType::Sonarr, &format!("http://{}", closed()));
    setup.write(write(&id, Method::Put, "a")).unwrap();
    setup.write(write(&other, Method::Put, "b")).unwrap();
    block_on(setup.engine.delete_server(&id)).unwrap();
    assert_eq!(queued(&setup).len(), 1);
    let setup = setup.restart();
    assert_eq!(queued(&setup)[0].server, other);
}

#[test]
fn a_dropped_change_still_arrives() {
    let fake = Fake::new(|_| ok("{}").after(Duration::from_millis(50)));
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    drop(setup.engine.write(write(&id, Method::Put, "a")));
    until("it arrives", || fake.count() == 1);
}

#[test]
fn files_go_out_as_a_form() {
    let fake = Fake::new(|_| answer(204, ""));
    let setup = Setup::new();
    let id = setup.add(AppType::Bazarr, &fake.url());
    let path = setup.phone.folder.join("a.srt");
    std::fs::write(&path, "1\nHello").unwrap();
    let mut change = write(&id, Method::Post, "api/movies/subtitles");
    change.upload = Some(Upload {
        field: "file".into(),
        path,
        file_name: "a \"b\".srt".into(),
    });
    let done = setup.write(change).unwrap();
    assert_eq!(done, Outcome::Done(Arc::from(&b""[..])));
    let asked = fake.last();
    assert!(
        asked
            .header("content-type")
            .unwrap()
            .starts_with("multipart/form-data; boundary=")
    );
    let body = String::from_utf8(asked.body).unwrap();
    assert!(body.contains("name=\"file\"; filename=\"a _b_.srt\""));
    assert!(body.contains("\r\n\r\n1\nHello\r\n--"));
}

#[test]
fn waiting_changes_hold_no_readable_password() {
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &format!("http://{}", closed()));
    let mut change = write(&id, Method::Put, "api/v3/indexer/1");
    change.body = Some("{\"password\":\"hunter2hunter2\"}".into());
    setup.write(change).unwrap();
    let phone = setup.stop();
    let bytes = std::fs::read(phone.engine_file("work.db")).unwrap();
    assert!(!bytes.windows(14).any(|part| part == b"hunter2hunter2"));
}

#[test]
fn events_tell_about_the_queue() {
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &format!("http://{}", closed()));
    let events = Arc::new(Mutex::new(setup.engine.events()));
    setup.write(write(&id, Method::Put, "a")).unwrap();
    until("an event", || {
        let mut events = events.lock().unwrap();
        std::iter::from_fn(|| events.try_recv().ok()).any(|event| event == Event::Queue)
    });
}

#[test]
fn tries_before_their_time_cost_nothing() {
    let fake = Fake::new(|_| answer(503, ""));
    let setup = Setup::with(Phone::new(), |options| {
        options.pause = Duration::from_secs(60)
    });
    let id = setup.add(AppType::Radarr, &fake.url());
    for number in 0..8 {
        setup
            .write(write(&id, Method::Put, &format!("{number}")))
            .unwrap();
    }
    assert!(block_on(setup.engine.retry(None)).is_err());
    let left = queued(&setup);
    assert_eq!(left.len(), 8);
    assert!(
        left.iter()
            .all(|change| !change.failed && change.attempts == 0)
    );
}
