//! The first start over the Kotlin app. Its own classes wrote the fixtures, see
//! `docs/rust/MIGRATION.md`.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use common::*;
use futures::executor::block_on;
use model::*;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let place = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &place);
        } else {
            std::fs::copy(entry.path(), place).unwrap();
        }
    }
}

/// A phone that ran the Kotlin app until now.
fn old_phone() -> Arc<Phone> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kotlin");
    let phone = Phone::new();
    copy(&fixtures, &phone.folder);
    let log = std::fs::read_to_string(phone.folder.join("arr.db.json")).unwrap();
    let log: Vec<serde_json::Value> = serde_json::from_str(&log).unwrap();
    let db = rusqlite::Connection::open(phone.folder.join("app_arr/arr/arr.db")).unwrap();
    // The phone had not written its journal back yet.
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    for line in log {
        let args = line["args"].as_array().cloned().unwrap_or_default();
        let args = args.into_iter().map(|arg| match arg.as_i64() {
            Some(number) => rusqlite::types::Value::Integer(number),
            None => rusqlite::types::Value::Text(arg.as_str().unwrap().into()),
        });
        let sql = line["sql"].as_str().unwrap();
        db.execute(sql, rusqlite::params_from_iter(args)).unwrap();
    }
    std::mem::forget(db);
    phone
}

fn contents(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with("engine") {
            continue;
        }
        if path.is_dir() {
            all.extend(contents(&path));
        } else if !path.to_string_lossy().ends_with("-shm") {
            all.push((path.clone(), std::fs::read(path).unwrap()));
        }
    }
    all.sort();
    all
}

fn check(setup: &Setup) {
    let engine = &setup.engine;
    let servers = engine.servers();
    let names: Vec<(&str, &str)> = servers
        .iter()
        .map(|server| (server.id.0.as_str(), server.base_url.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("b 2/é%", "http://10.0.0.5:8989"),
            ("s1", "https://home.test/radarr"),
            ("s3", "http://10.0.0.5:8686"),
            ("s4", "http://10.0.0.5:9696"),
            ("s5", "http://10.0.0.5:6767"),
        ]
    );
    let sonarr = &servers[0];
    let link = "homelab://arr/server/b%202%2F%C3%A9%25";
    assert_eq!(engine.server_for_url(link).as_ref(), Some(&sonarr.id));
    assert_eq!(
        (sonarr.app, sonarr.name.as_str()),
        (AppType::Sonarr, "My Sonarr")
    );
    assert_eq!(
        (sonarr.basic_user.as_deref(), sonarr.has_basic_password),
        (Some("me"), true)
    );
    let socks = Proxy::Socks5 {
        host: "proxy.test".into(),
        port: 1080,
        user: Some("pu".into()),
    };
    assert_eq!(sonarr.proxy, Some(socks));
    assert_eq!(
        sonarr.trust,
        Trust::Pinned(format!("abcd{}", "00".repeat(30)))
    );
    assert_eq!(
        (&servers[1].proxy, &servers[1].trust),
        (&None, &Trust::System)
    );
    let channels = NotificationChannels {
        grab: false,
        disk: false,
        ..Default::default()
    };
    assert_eq!(servers[1].notifications, channels);
    assert_eq!(servers[0].notifications, NotificationChannels::default());
    // A direct connection that was chosen is not the same as none chosen.
    assert_eq!(
        (&servers[2].proxy, &servers[2].trust),
        (&Some(Proxy::Direct), &Trust::AcceptAny)
    );
    assert_eq!(servers[3].proxy, Some(Proxy::Orbot));

    let settings = engine.settings();
    assert_eq!(settings.theme, ThemeSource::System);
    let global = Proxy::Http {
        host: "global.test".into(),
        port: 3128,
        user: Some("gu".into()),
    };
    assert_eq!(settings.proxy, global);
    assert!(!settings.notifications);
    let mut favorites = engine.favorites();
    favorites.sort();
    assert_eq!(
        favorites,
        ["https://home.test/radarr", "https://home.test/é"]
    );
    assert_eq!(engine.dashboard().unwrap().title, "Old");
    let accounts = engine.accounts();
    assert_eq!(
        (
            accounts[0].username.as_str(),
            accounts[0].active,
            accounts[0].expired
        ),
        ("ann", true, false)
    );
    assert_eq!(
        (
            accounts[1].username.as_str(),
            accounts[1].active,
            accounts[1].expired
        ),
        ("bob", false, true)
    );

    let queue = engine.queue();
    let ids: Vec<(&str, bool)> = queue.iter().map(|w| (w.id.as_str(), w.failed)).collect();
    assert_eq!(
        ids,
        [("a4", true), ("a1", false), ("a2", false), ("a3", true)]
    );
    assert_eq!(queue[1].description, "Do a1");
}

#[test]
fn everything_is_taken_over_once() {
    let phone = old_phone();
    phone.online.store(false, Ordering::SeqCst);
    let before = contents(&phone.folder);
    let setup = Setup::on(phone.clone());
    check(&setup);
    let setup = setup.restart();
    check(&setup);
    assert_eq!(
        contents(&phone.folder),
        before,
        "the old files stay as they are"
    );
    // What is removed now does not come back.
    block_on(setup.engine.discard("a4")).unwrap();
    block_on(setup.engine.delete_server(&ServerId("s3".into()))).unwrap();
    let setup = setup.restart();
    assert_eq!(
        (setup.engine.queue().len(), setup.engine.servers().len()),
        (3, 4)
    );
    // Not even when the state file is lost and the old files are read again.
    let phone = setup.stop();
    for name in ["state.json", "state.copy"] {
        std::fs::remove_file(phone.engine_file(name)).unwrap();
    }
    let setup = Setup::on(phone);
    assert_eq!(
        (setup.engine.queue().len(), setup.engine.servers().len()),
        (3, 5)
    );
}

#[test]
fn an_interrupted_takeover_starts_again() {
    // Whatever subset of the new files a crash leaves, the next start ends in the same state.
    for kept in [
        &["secrets.key"][..],
        &["secrets.key", "work.db"],
        &["work.db", "secrets.key", "dashboard.yml"],
    ] {
        let phone = old_phone();
        phone.online.store(false, Ordering::SeqCst);
        let phone = Setup::on(phone).stop();
        for entry in std::fs::read_dir(phone.engine_file("")).unwrap() {
            let entry = entry.unwrap();
            if !kept.contains(&entry.file_name().to_str().unwrap()) {
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
        check(&Setup::on(phone));
    }
}

#[test]
fn old_secrets_and_waiting_changes_work() {
    let fake = Fake::new(|_| ok("{}"));
    let via = FakeProxy::http(fake.address, None);
    let phone = old_phone();
    phone.online.store(false, Ordering::SeqCst);
    let setup = Setup::with(phone, |options| options.pause = Duration::from_secs(60));
    // The addresses of the fixtures exist only behind this proxy.
    let mut settings = setup.engine.settings();
    let host = via.address.ip().to_string();
    settings.proxy = Proxy::Http {
        host,
        port: via.address.port(),
        user: None,
    };
    block_on(setup.engine.save_settings(settings, Secret::Keep)).unwrap();
    setup.phone.online.store(true, Ordering::SeqCst);
    block_on(setup.engine.retry(Some("a1"))).unwrap();
    let asked = fake.last();
    // The start of the path that the old app forgot is there now.
    assert_eq!(asked.path, "/api/series?seriesid=1&seriesid=2&profileid=3");
    assert_eq!(asked.header("x-api-key"), Some("key-of-s5-0123456789"));
    let left: Vec<String> = setup.engine.queue().into_iter().map(|w| w.id).collect();
    assert_eq!(left, ["a4", "a2", "a3"]);
    let hidden = setup.engine.queue()[2].last_error.clone().unwrap();
    assert!(hidden.contains("password"));
}

#[test]
fn a_fresh_install_starts_empty() {
    let setup = Setup::new();
    assert!(setup.engine.servers().is_empty() && setup.engine.queue().is_empty());
    assert!(setup.engine.settings().notifications);
    assert_eq!(setup.engine.settings().theme, ThemeSource::Homer);
}

#[test]
fn damaged_old_files_cost_only_themselves() {
    let phone = old_phone();
    phone.online.store(false, Ordering::SeqCst);
    let arr = phone.folder.join("app_arr/arr");
    std::fs::write(
        arr.join("arr.db"),
        "not a database, but long enough to be read as one",
    )
    .unwrap();
    std::fs::remove_file(arr.join("arr.db-wal")).unwrap();
    std::fs::write(
        phone.folder.join("files/datastore/homelab.preferences_pb"),
        [10, 255, 255],
    )
    .unwrap();
    let setup = Setup::on(phone);
    assert_eq!(setup.engine.servers().len(), 5);
    assert!(setup.engine.queue().is_empty() && setup.engine.favorites().is_empty());
    assert_eq!(setup.engine.accounts().len(), 2);
}
