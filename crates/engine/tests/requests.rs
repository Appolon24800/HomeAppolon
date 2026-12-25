//! Reading: fresh, stored, stale, and everything a server or a network can do wrong.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use futures::executor::block_on;
use futures::future::join_all;
use model::*;

const MOVIES: &str = "api/v3/movie";

fn single(answer: impl Fn() -> Answer + Send + Sync + 'static) -> (Setup, Fake, ServerId) {
    let fake = Fake::new(move |_| answer());
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    (setup, fake, id)
}

fn failure(answer: impl Fn() -> Answer + Send + Sync + 'static) -> (Error, usize) {
    let (setup, fake, id) = single(answer);
    let error = setup.get(&id, MOVIES, Policy::Fresh).unwrap_err();
    (error, fake.count())
}

#[test]
fn a_fresh_answer_is_not_asked_for_again() {
    let (setup, fake, id) = single(|| ok("[1]"));
    assert_eq!(setup.get(&id, MOVIES, Policy::Stored), Err(Error::NotFound));
    for _ in 0..3 {
        assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    }
    assert_eq!(fake.count(), 1);
    let asked = fake.last();
    assert_eq!(asked.path, "/api/v3/movie");
    assert_eq!(asked.header("x-api-key"), Some(KEY));
    setup.get(&id, MOVIES, Policy::Refresh).unwrap();
    assert_eq!(fake.count(), 2);
    setup.clock.add(Duration::from_secs(61));
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    assert_eq!(fake.count(), 3);
    // Only one connection served them all.
    assert_eq!(fake.lines.load(Ordering::SeqCst), 1);
}

#[test]
fn a_clock_set_back_does_not_keep_an_answer_fresh() {
    let (setup, fake, id) = single(|| ok("[1]"));
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    setup.clock.back(Duration::from_secs(3 * 24 * 3600));
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    assert_eq!(fake.count(), 2);
}

#[test]
fn a_failed_refresh_shows_the_stored_answer() {
    let good = Arc::new(AtomicUsize::new(0));
    let turn = good.clone();
    let (setup, _fake, id) = single(move || match turn.fetch_add(1, Ordering::SeqCst) {
        0 => ok("[1]"),
        _ => answer(500, "{\"message\":\"database is locked\"}"),
    });
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    let (body, stale) = setup.get(&id, MOVIES, Policy::Refresh).unwrap();
    let message = "database is locked".to_owned();
    assert_eq!(
        (body.as_str(), stale),
        (
            "[1]",
            Some(Error::Rejected {
                status: 500,
                message
            })
        )
    );
    // It survives a restart too.
    let setup = setup.restart();
    assert_eq!(
        setup.get(&id, MOVIES, Policy::Stored).unwrap(),
        ("[1]".into(), None)
    );
}

#[test]
fn error_answers() {
    assert_eq!(failure(|| answer(401, "")).0, Error::Unauthorized);
    assert_eq!(failure(|| answer(404, "")), (Error::NotFound, 1));
    let (error, _) = failure(|| answer(403, "<html>nginx</html>"));
    let message = "The server denies access to this".to_owned();
    assert_eq!(
        error,
        Error::Rejected {
            status: 403,
            message
        }
    );
    let list = "[{\"propertyName\":\"Path\",\"errorMessage\":\"Path is taken\"},{\"errorMessage\":\"Two\"}]";
    let (error, _) = failure(move || answer(400, list));
    let message = "Path is taken\nTwo".to_owned();
    assert_eq!(
        error,
        Error::Rejected {
            status: 400,
            message
        }
    );
    // The key never shows, even when the server quotes it.
    let (error, _) = failure(|| answer(400, format!("{{\"message\":\"bad key {KEY}\"}}")));
    assert!(!error.to_string().contains(KEY));
}

#[test]
fn what_may_pass_is_tried_again() {
    assert_eq!(failure(Answer::dropped), (Error::Offline, 3));
    assert_eq!(failure(|| answer(503, "")).1, 3);
    let wait =
        |seconds: &'static str| failure(move || answer(429, "").header("retry-after", seconds));
    assert_eq!(wait("0").1, 3);
    // A long wait is the user's decision.
    assert_eq!(wait("120").1, 1);
}

#[test]
fn broken_bodies_never_replace_good_ones() {
    let turn = AtomicUsize::new(0);
    let bodies = || -> Vec<Answer> {
        vec![
            ok("[1]"),
            ok("[1,2"),
            ok("<!DOCTYPE html><html><body>Login</body></html>"),
            ok(""),
            ok("[1,2,3,4,5,6]").cut(5),
            ok("[1,2,3,4,5,6]").cut(5),
            ok("[1,2,3,4,5,6]").cut(5),
        ]
    };
    let (setup, _fake, id) = single(move || {
        let at = turn.fetch_add(1, Ordering::SeqCst);
        bodies().into_iter().nth(at).unwrap()
    });
    setup.get(&id, MOVIES, Policy::Refresh).unwrap();
    for _ in 0..3 {
        let (body, stale) = setup.get(&id, MOVIES, Policy::Refresh).unwrap();
        assert_eq!(body, "[1]");
        assert!(matches!(stale, Some(Error::Unexpected { .. })), "{stale:?}");
    }
    let (body, stale) = setup.get(&id, MOVIES, Policy::Refresh).unwrap();
    assert_eq!((body.as_str(), stale), ("[1]", Some(Error::Offline)));
}

#[test]
fn harmless_oddities_are_read() {
    let (setup, _fake, id) = single(|| ok("\u{feff} [1]"));
    assert_eq!(
        setup.get(&id, MOVIES, Policy::Fresh).unwrap().0.trim(),
        "[1]"
    );
    let (setup, _fake, id) = single(|| answer(204, ""));
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "null");
    let (setup, _fake, id) = single(|| ok("line \"one\"\nline two"));
    let get = Get::<String>::new(&id, "api/v3/log/file/a.txt").text();
    let text = block_on(setup.client.load(&get, Policy::Fresh)).unwrap();
    assert_eq!(text.value, "line \"one\"\nline two");
}

#[test]
fn packed_answers() {
    use std::io::Write as _;
    let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let text = format!("[{}1]", "1,".repeat(200_000));
    packer.write_all(text.as_bytes()).unwrap();
    let packed = packer.finish().unwrap();
    let short = packed[..packed.len() / 2].to_vec();
    let (setup, fake, id) = single(move || ok(packed.clone()).header("content-encoding", "gzip"));
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, text);
    assert!(
        fake.last()
            .header("accept-encoding")
            .unwrap()
            .contains("gzip")
    );
    let (error, _) = failure(move || ok(short.clone()).header("content-encoding", "gzip"));
    assert_eq!(error, Error::Offline);
}

#[test]
fn an_answer_that_unpacks_without_end_is_refused() {
    use std::io::Write as _;
    let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let block = vec![b' '; 1024 * 1024];
    (0..70).for_each(|_| packer.write_all(&block).unwrap());
    let packed = packer.finish().unwrap();
    let (error, _) = failure(move || ok(packed.clone()).header("content-encoding", "gzip"));
    assert_eq!(error, Error::TooLarge);
}

#[test]
fn a_silent_server_times_out() {
    let phone = Phone::new();
    let fake = Fake::new(|_| ok("[]").after(Duration::from_secs(30)));
    let setup = Setup::with(phone, |options| options.wait = Duration::from_millis(100));
    let id = setup.add(AppType::Radarr, &fake.url());
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh), Err(Error::Timeout));
    assert_eq!(fake.count(), 1);
}

#[test]
fn identical_reads_share_one_request() {
    let (setup, fake, id) = single(|| ok("[1]").after(Duration::from_millis(80)));
    let get = Get::<()>::new(&id, MOVIES).raw;
    let all = (0..20).map(|_| setup.engine.get(get.clone(), Policy::Refresh));
    assert!(block_on(join_all(all)).into_iter().all(|read| read.is_ok()));
    assert_eq!(fake.count(), 1);
    // Another question is not the same.
    let other = Get::<()>::new(&id, MOVIES).query("tmdbId", 1).raw;
    block_on(setup.engine.get(other, Policy::Refresh)).unwrap();
    assert_eq!(fake.count(), 2);
}

#[test]
fn a_server_gets_few_requests_at_once() {
    let busy = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let seen = busy.clone();
    let fake = Fake::new(move |_| {
        let now = seen.0.fetch_add(1, Ordering::SeqCst) + 1;
        seen.1.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(10));
        seen.0.fetch_sub(1, Ordering::SeqCst);
        ok("[]")
    });
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let all = (0..30).map(|at| {
        let get = Get::<()>::new(&id, format!("{MOVIES}/{at}")).raw;
        setup.engine.get(get, Policy::Fresh)
    });
    block_on(join_all(all));
    assert_eq!(fake.count(), 30);
    assert!(busy.1.load(Ordering::SeqCst) <= 6);
}

#[test]
fn a_dropped_read_stops() {
    let (setup, fake, id) = single(|| ok("[1]").after(Duration::from_millis(100)));
    let get = Get::<()>::new(&id, MOVIES).raw;
    let read = setup.engine.get(get, Policy::Fresh);
    until("the request arrives", || fake.count() == 1);
    drop(read);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(setup.get(&id, MOVIES, Policy::Stored), Err(Error::NotFound));
}

#[test]
fn a_server_edited_or_removed_meanwhile_gets_no_old_answer() {
    let (setup, fake, id) = single(|| ok("[1]").after(Duration::from_millis(120)));
    let get = Get::<()>::new(&id, MOVIES).raw;
    let read = setup.engine.get(get.clone(), Policy::Fresh);
    until("the request arrives", || fake.count() == 1);
    let mut edit = draft(AppType::Radarr, "http://127.0.0.1:1");
    edit.id = Some(id.clone());
    block_on(setup.engine.save_server(edit)).unwrap();
    assert_eq!(block_on(read).unwrap_err(), Error::Cancelled);
    assert_eq!(setup.get(&id, MOVIES, Policy::Stored), Err(Error::NotFound));

    let mut edit = draft(AppType::Radarr, &fake.url());
    edit.id = Some(id.clone());
    block_on(setup.engine.save_server(edit)).unwrap();
    let read = setup.engine.get(get, Policy::Fresh);
    until("the request arrives", || fake.count() == 2);
    block_on(setup.engine.delete_server(&id)).unwrap();
    assert_eq!(block_on(read).unwrap_err(), Error::Cancelled);
    assert!(setup.engine.servers().is_empty());
}

#[test]
fn a_rename_keeps_what_is_stored() {
    let (setup, fake, id) = single(|| ok("[1]"));
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    let before = setup.engine.servers()[0].revision;
    let mut edit = draft(AppType::Radarr, &fake.url());
    edit.id = Some(id.clone());
    edit.api_key = Secret::Keep;
    edit.name = "Films".into();
    let after = block_on(setup.engine.save_server(edit)).unwrap();
    assert_eq!((after.name.as_str(), after.revision), ("Films", before));
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    assert_eq!(fake.count(), 1);
}

#[test]
fn the_key_stays_with_its_server() {
    let other = Fake::new(|_| ok("[\"stolen\"]"));
    let place = format!("{}/x", other.url());
    let moved = Arc::new(Mutex::new(place));
    let target = moved.clone();
    let fake = Fake::new(move |asked| match asked.path.as_str() {
        "/arr/api/v3/movie" => answer(302, "").header("location", &target.lock().unwrap()),
        "/arr/api/v3/near" => answer(307, "").header("location", "/arr/api/v3/near2"),
        "/arr/api/v3/near2" => ok("[2]"),
        // The same origin, but no longer the server's own part of it.
        "/arr/api/v3/out" => answer(302, "").header("location", "/other/app"),
        "/other/app" => ok("[3]"),
        _ => answer(404, ""),
    });
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &format!("{}/arr", fake.url()));
    let error = setup.get(&id, MOVIES, Policy::Fresh).unwrap_err();
    assert!(
        matches!(error, Error::Unauthorized | Error::Invalid(_)),
        "{error:?}"
    );
    assert_eq!(other.count(), 0);
    assert_eq!(
        setup.get(&id, "api/v3/near", Policy::Fresh).unwrap().0,
        "[2]"
    );
    assert_eq!(fake.last().header("x-api-key"), Some(KEY));
    setup.get(&id, "api/v3/out", Policy::Fresh).unwrap();
    assert_eq!(fake.last().header("x-api-key"), None);
}

#[test]
fn queries_are_encoded_once() {
    let (setup, fake, id) = single(|| ok("[]"));
    let get = Get::<()>::new(&id, "api/v3/movie/lookup").query("term", "50% é&a=b +c");
    block_on(setup.engine.get(get.raw, Policy::Fresh)).unwrap();
    let path = fake.last().path;
    assert_eq!(path, "/api/v3/movie/lookup?term=50%25+%C3%A9%26a%3Db+%2Bc");
}

#[test]
fn covers_are_cached_and_checked() {
    let image = b"\x89PNG\r\n\x1a\nxx".to_vec();
    let bytes = image.clone();
    let fake = Fake::new(move |asked| match asked.path.as_str() {
        "/api/v3/mediacover/1/poster.jpg?lastWrite=5" => ok(bytes.clone()),
        "/api/v3/mediacover/2/poster.jpg" => ok("<!doctype html>login"),
        _ => answer(404, ""),
    });
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let read = |url: &str| block_on(setup.engine.image(Some(&id), url));
    let cover = "/MediaCover/1/poster.jpg?lastWrite=5";
    for _ in 0..3 {
        assert_eq!(*read(cover).unwrap(), *image);
    }
    assert_eq!(fake.count(), 1);
    // A login page is no image.
    assert_eq!(read("/MediaCover/2/poster.jpg"), Err(Error::Unauthorized));
    let before = fake.count();
    for _ in 0..2 {
        assert_eq!(read("/MediaCover/3/poster.jpg"), Err(Error::NotFound));
    }
    assert_eq!(fake.count(), before + 1);
    // An image from elsewhere comes without the key.
    let away = Fake::new(move |_| ok(b"GIF89a".to_vec()));
    read(&format!("{}/a.gif", away.url())).unwrap();
    assert_eq!(away.last().header("x-api-key"), None);
    let data = "data:image/png;base64,iVBORw0KGgo=";
    assert_eq!(
        *block_on(setup.engine.image(None, data)).unwrap(),
        *b"\x89PNG\r\n\x1a\n"
    );
}

#[test]
fn the_picture_of_an_account_is_asked_for_again_after_a_day() {
    let fake = Fake::new(|_| ok(b"\x89PNG".to_vec()));
    let setup = Setup::new();
    let read = |file: &str| {
        let url = format!("{}/api/users/a/{file}", fake.url());
        block_on(setup.engine.image(None, &url)).unwrap();
    };
    for file in ["profile-picture.png", "icon.png"] {
        read(file);
        read(file);
    }
    assert_eq!(fake.count(), 2);
    setup.clock.add(Duration::from_secs(25 * 3600));
    read("icon.png");
    assert_eq!(fake.count(), 2);
    read("profile-picture.png");
    assert_eq!(fake.count(), 3);
}

#[test]
fn a_disk_without_room_costs_only_the_copy() {
    let (setup, fake, id) = single(|| ok("[1]"));
    // A folder in the place of the database cannot be written.
    for name in ["cache.db", "cache.db-wal", "cache.db-shm"] {
        std::fs::remove_file(setup.phone.engine_file(name)).ok();
    }
    std::fs::create_dir_all(setup.phone.engine_file("cache.db/x")).unwrap();
    let setup = setup.restart();
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    assert_eq!(fake.count(), 2);
}

#[test]
fn a_damaged_database_is_made_anew() {
    let (setup, fake, id) = single(|| ok("[1]"));
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    let phone = setup.stop();
    for name in ["cache.db", "work.db"] {
        for end in ["-wal", "-shm"] {
            std::fs::remove_file(phone.engine_file(&format!("{name}{end}"))).ok();
        }
        std::fs::write(phone.engine_file(name), vec![7; 8192]).unwrap();
    }
    let setup = Setup::on(phone);
    assert_eq!(setup.engine.servers().len(), 1);
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    assert_eq!(fake.count(), 2);
    assert!(setup.phone.engine_file("cache.damaged").exists());
}

#[test]
fn stored_files_hold_no_secret() {
    let (setup, _fake, id) = single(|| ok("{\"password\":\"hunter2hunter2\"}"));
    setup.get(&id, MOVIES, Policy::Fresh).unwrap();
    let phone = setup.stop();
    let mut files = 0;
    for file in std::fs::read_dir(phone.engine_file("")).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        for secret in [KEY, "hunter2hunter2"] {
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|part| part == secret.as_bytes())
            );
        }
        files += 1;
    }
    assert!(files >= 3);
}

#[test]
fn a_server_behind_ipv6() {
    let Ok(probe) = std::net::TcpListener::bind("[::1]:0") else {
        return;
    };
    drop(probe);
    let fake = Fake::at("[::1]:0", None, Box::new(|_| ok("[1]")));
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.address.to_string());
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
}
